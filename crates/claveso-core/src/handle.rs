//! Synchronous core runtime handle encapsulating Tokio internally.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock, mpsc};
use std::time::Duration;

use tokio::sync::{mpsc as tokio_mpsc, watch};

use crate::actor::CoreActor;
use crate::config::CoreConfig;
use crate::ports::{PlatformAdapters, WakeupCallback};
use crate::storage::LocalStore;
use crate::{AppSnapshot, Command, CoreError, Event, RequestId};

const COMMAND_CHANNEL_CAPACITY: usize = 256;
const EVENT_CHANNEL_CAPACITY: usize = 256;

/// Entry point for starting an isolated `claveso-core` instance.
#[derive(Debug)]
pub struct Core;

impl Core {
    /// Starts the encapsulated Tokio runtime and returns a synchronous [`CoreHandle`].
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Storage`] or [`CoreError::RuntimeInit`] if initialization fails.
    pub fn start(config: CoreConfig, adapters: PlatformAdapters) -> Result<CoreHandle, CoreError> {
        let store = LocalStore::open(&config.data_dir, &config.cache_dir)?;
        Self::start_with_store(config, adapters, store)
    }

    /// Starts an isolated instance backed by an in-memory SQLite store for tests.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Storage`] or [`CoreError::RuntimeInit`] if initialization fails.
    pub fn start_in_memory(
        config: CoreConfig,
        adapters: PlatformAdapters,
    ) -> Result<CoreHandle, CoreError> {
        let store = LocalStore::open_in_memory(&config.cache_dir)?;
        Self::start_with_store(config, adapters, store)
    }

    fn start_with_store(
        config: CoreConfig,
        adapters: PlatformAdapters,
        store: LocalStore,
    ) -> Result<CoreHandle, CoreError> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("claveso-core")
            .enable_all()
            .build()
            .map_err(|err| CoreError::RuntimeInit(err.to_string()))?;

        let (profiles, active_profile_id) = store.list_profiles()?;
        let pending_history_count = store.pending_history_count(active_profile_id.as_ref())?;

        let mut initial = AppSnapshot {
            profiles: Arc::new(profiles),
            active_profile_id,
            pending_history_count,
            ..AppSnapshot::default()
        };
        initial.playback.audio_quality = config.audio_quality.clone();
        initial.playback.replay_gain_mode = config.replay_gain_mode;
        initial.playback.preamp_db = config.preamp_db;

        let shared = Arc::new(SharedState {
            snapshot: RwLock::new(Arc::new(initial)),
            subscribers: Mutex::new(Vec::new()),
            on_wake: adapters.on_wake.clone(),
        });

        let (cmd_tx, cmd_rx) = tokio_mpsc::channel(COMMAND_CHANNEL_CAPACITY);
        let (shutdown_tx, shutdown_rx) = watch::channel(false);

        CoreActor::spawn(
            &runtime,
            config,
            adapters,
            store,
            Arc::clone(&shared),
            cmd_rx,
            shutdown_rx,
        );

        Ok(CoreHandle {
            inner: Arc::new(CoreInner {
                runtime: Mutex::new(Some(runtime)),
                cmd_tx,
                shutdown_tx,
                next_request_id: AtomicU64::new(1),
                shared,
            }),
        })
    }
}

/// Cloneable, thread-safe synchronous handle to a running `claveso-core` instance.
#[derive(Clone)]
pub struct CoreHandle {
    inner: Arc<CoreInner>,
}

impl std::fmt::Debug for CoreHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CoreHandle").finish_non_exhaustive()
    }
}

impl CoreHandle {
    /// Dispatches `command` without blocking and returns its correlation [`RequestId`].
    #[must_use]
    pub fn dispatch(&self, command: Command) -> RequestId {
        let request_id = RequestId(self.inner.next_request_id.fetch_add(1, Ordering::Relaxed));
        match self.inner.cmd_tx.try_send(Envelope {
            request_id,
            command,
        }) {
            Ok(()) => {}
            Err(tokio_mpsc::error::TrySendError::Full(_)) => {
                self.inner.shared.emit(&Event::Error {
                    request_id: Some(request_id),
                    error: CoreError::Overloaded,
                });
            }
            Err(tokio_mpsc::error::TrySendError::Closed(_)) => {
                self.inner.shared.emit(&Event::Error {
                    request_id: Some(request_id),
                    error: CoreError::Shutdown,
                });
            }
        }
        request_id
    }

    /// Returns the latest immutable [`AppSnapshot`].
    #[must_use]
    pub fn snapshot(&self) -> Arc<AppSnapshot> {
        self.inner.shared.snapshot_arc()
    }

    /// Subscribes to asynchronous [`Event`] notifications.
    #[must_use]
    pub fn subscribe(&self) -> EventSubscription {
        let (tx, rx) = mpsc::sync_channel(EVENT_CHANNEL_CAPACITY);
        if let Ok(mut subscribers) = self.inner.shared.subscribers.lock() {
            subscribers.push(tx);
        }
        EventSubscription { rx }
    }

    /// Shuts down the actor and stops the encapsulated Tokio runtime.
    pub fn shutdown(&self) {
        self.inner.shutdown();
    }
}

/// Synchronous receiver for [`Event`] values emitted by `claveso-core`.
#[derive(Debug)]
pub struct EventSubscription {
    rx: mpsc::Receiver<Event>,
}

impl EventSubscription {
    /// Returns the next buffered event without blocking.
    #[must_use]
    pub fn try_recv(&self) -> Option<Event> {
        self.rx.try_recv().ok()
    }

    /// Waits up to `timeout` for the next event.
    #[must_use]
    pub fn recv_timeout(&self, timeout: Duration) -> Option<Event> {
        self.rx.recv_timeout(timeout).ok()
    }
}

struct CoreInner {
    runtime: Mutex<Option<tokio::runtime::Runtime>>,
    cmd_tx: tokio_mpsc::Sender<Envelope>,
    shutdown_tx: watch::Sender<bool>,
    next_request_id: AtomicU64,
    shared: Arc<SharedState>,
}

impl CoreInner {
    fn shutdown(&self) {
        let _ = self.shutdown_tx.send(true);
        if let Ok(mut guard) = self.runtime.lock()
            && let Some(runtime) = guard.take()
        {
            // Dropping a Tokio runtime synchronously from a Tokio thread panics.
            if tokio::runtime::Handle::try_current().is_ok() {
                runtime.shutdown_background();
            } else {
                runtime.shutdown_timeout(Duration::from_secs(2));
            }
        }
    }
}

impl Drop for CoreInner {
    fn drop(&mut self) {
        self.shutdown();
    }
}

pub(crate) struct SharedState {
    snapshot: RwLock<Arc<AppSnapshot>>,
    subscribers: Mutex<Vec<mpsc::SyncSender<Event>>>,
    on_wake: Option<WakeupCallback>,
}

impl SharedState {
    pub(crate) fn snapshot_arc(&self) -> Arc<AppSnapshot> {
        self.snapshot.read().map_or_else(
            |poisoned| Arc::clone(&poisoned.into_inner()),
            |guard| Arc::clone(&guard),
        )
    }

    pub(crate) fn update_snapshot(&self, mutate: impl FnOnce(&mut AppSnapshot)) {
        if let Ok(mut guard) = self.snapshot.write() {
            let mut next = (**guard).clone();
            mutate(&mut next);
            *guard = Arc::new(next);
        }
        self.emit(&Event::StateChanged);
    }

    pub(crate) fn emit(&self, event: &Event) {
        if let Ok(mut subscribers) = self.subscribers.lock() {
            subscribers.retain(|tx| match tx.try_send(event.clone()) {
                Ok(()) | Err(mpsc::TrySendError::Full(_)) => true,
                Err(mpsc::TrySendError::Disconnected(_)) => false,
            });
        }
        if let Some(on_wake) = &self.on_wake {
            on_wake();
        }
    }
}

pub(crate) struct Envelope {
    pub(crate) request_id: RequestId,
    pub(crate) command: Command,
}
