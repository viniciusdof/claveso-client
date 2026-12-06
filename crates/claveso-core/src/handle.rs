//! Synchronous core runtime handle encapsulating Tokio internally.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock, mpsc};
use std::time::Duration;

use tokio::sync::{mpsc as tokio_mpsc, watch};
use tracing::{debug, info};

use crate::config::CoreConfig;
use crate::ports::{PlatformAdapters, WakeupCallback};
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
    /// Returns [`CoreError::RuntimeInit`] if the internal runtime cannot be created.
    pub fn start(config: CoreConfig, adapters: PlatformAdapters) -> Result<CoreHandle, CoreError> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("claveso-core")
            .enable_all()
            .build()
            .map_err(|err| CoreError::RuntimeInit(err.to_string()))?;

        let mut initial = AppSnapshot::default();
        initial.playback.audio_quality = config.audio_quality;
        initial.playback.replay_gain_mode = config.replay_gain_mode;
        initial.playback.preamp_db = config.preamp_db;

        let shared = Arc::new(SharedState {
            snapshot: RwLock::new(Arc::new(initial)),
            subscribers: Mutex::new(Vec::new()),
            on_wake: adapters.on_wake,
        });

        let (cmd_tx, cmd_rx) = tokio_mpsc::channel(COMMAND_CHANNEL_CAPACITY);
        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        let actor_state = Arc::clone(&shared);
        let player_mode = config.player_mode;
        let device_name = config.device_name;
        let audio = adapters.audio;

        runtime.spawn(async move {
            info!(player_mode, device_name, "claveso-core actor started");
            run_actor(cmd_rx, shutdown_rx, actor_state, audio).await;
            info!("claveso-core actor stopped");
        });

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
        self.inner.shared.snapshot.read().map_or_else(
            |poisoned| Arc::clone(&poisoned.into_inner()),
            |guard| Arc::clone(&guard),
        )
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

struct SharedState {
    snapshot: RwLock<Arc<AppSnapshot>>,
    subscribers: Mutex<Vec<mpsc::SyncSender<Event>>>,
    on_wake: Option<WakeupCallback>,
}

impl SharedState {
    fn update_snapshot(&self, mutate: impl FnOnce(&mut AppSnapshot)) {
        if let Ok(mut guard) = self.snapshot.write() {
            let mut next = (**guard).clone();
            mutate(&mut next);
            *guard = Arc::new(next);
        }
        self.emit(&Event::StateChanged);
    }

    fn emit(&self, event: &Event) {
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

struct Envelope {
    request_id: RequestId,
    command: Command,
}

async fn run_actor(
    mut cmd_rx: tokio_mpsc::Receiver<Envelope>,
    mut shutdown_rx: watch::Receiver<bool>,
    shared: Arc<SharedState>,
    audio: Arc<dyn crate::AudioBackend>,
) {
    loop {
        tokio::select! {
            biased;
            changed = shutdown_rx.changed() => {
                if changed.is_err() || *shutdown_rx.borrow() {
                    break;
                }
            }
            envelope = cmd_rx.recv() => {
                let Some(Envelope { request_id, command }) = envelope else {
                    break;
                };
                debug!(?request_id, ?command, "dispatching command");
                handle_command(request_id, command, &shared);
            }
        }
    }
    let _ = audio.stop();
}

fn handle_command(request_id: RequestId, command: Command, shared: &SharedState) {
    match command {
        Command::SetAudioQuality { quality } => {
            shared.update_snapshot(|snapshot| {
                snapshot.playback.audio_quality = quality;
            });
        }
        Command::SetReplayGain { mode, preamp_db } => {
            if !preamp_db.is_finite() {
                shared.emit(&Event::Error {
                    request_id: Some(request_id),
                    error: CoreError::InvalidConfig("preamp_db must be finite".to_owned()),
                });
                return;
            }
            shared.update_snapshot(|snapshot| {
                snapshot.playback.replay_gain_mode = mode;
                snapshot.playback.preamp_db = preamp_db;
            });
        }
        _ => {
            shared.emit(&Event::Error {
                request_id: Some(request_id),
                error: CoreError::AuthRequired,
            });
        }
    }
}
