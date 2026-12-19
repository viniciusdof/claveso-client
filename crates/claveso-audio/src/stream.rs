use std::collections::VecDeque;
use std::io::{self, Read, Seek, SeekFrom};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::thread;
use std::time::Duration;

use claveso_core::{AudioStreamReader, StreamCancelHook};
use symphonia::core::io::MediaSource;

const MAX_SEEKABLE_BUFFER_BYTES: usize = 64 * 1024 * 1024;
pub(crate) const DEFAULT_READAHEAD_BYTES: usize = 8 * 1024 * 1024;
const MAX_RING_BYTES: usize = 2 * 1024 * 1024;
const STALL_REPORT_AFTER: Duration = Duration::from_millis(250);

pub(crate) type StallHook = Box<dyn Fn() + Send + Sync>;

#[derive(Clone)]
pub(crate) struct StreamCancelHandle {
    shared: Arc<StreamShared>,
}

impl StreamCancelHandle {
    pub(crate) fn cancel(&self) {
        self.shared.cancel(true);
    }

    pub(crate) fn is_cancelled(&self) -> bool {
        self.shared
            .state
            .lock()
            .is_ok_and(|state| state.cancel_requested)
    }

    pub(crate) fn set_on_stall(&self, hook: StallHook) {
        let _ = self.shared.on_stall.set(hook);
    }
}

struct StreamShared {
    state: Mutex<StreamState>,
    condvar: Condvar,
    on_stall: OnceLock<StallHook>,
    on_cancel: Option<StreamCancelHook>,
}

impl StreamShared {
    fn cancel(&self, requested: bool) {
        if let Ok(mut state) = self.state.lock() {
            state.cancelled = true;
            state.cancel_requested |= requested;
        }
        self.condvar.notify_all();
        if let Some(hook) = &self.on_cancel {
            hook();
        }
    }
}

enum BufferStorage {
    Seekable {
        data: Vec<u8>,
        read_pos: usize,
        want_until: usize,
    },
    Ring {
        queue: VecDeque<u8>,
        max_bytes: usize,
    },
}

struct StreamState {
    storage: BufferStorage,
    eof: bool,
    cancelled: bool,
    cancel_requested: bool,
    error: Option<String>,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct StreamConfig {
    pub(crate) seekable: usize,
    pub(crate) readahead: usize,
    pub(crate) ring: usize,
    pub(crate) stall_after: Duration,
}

impl Default for StreamConfig {
    fn default() -> Self {
        Self {
            seekable: MAX_SEEKABLE_BUFFER_BYTES,
            readahead: DEFAULT_READAHEAD_BYTES,
            ring: MAX_RING_BYTES,
            stall_after: STALL_REPORT_AFTER,
        }
    }
}

pub(crate) struct ProgressiveMediaSource {
    shared: Arc<StreamShared>,
    seekable: bool,
    byte_len: Option<u64>,
    pos: u64,
    stall_after: Duration,
}

impl ProgressiveMediaSource {
    pub(crate) fn spawn_with_config(
        mut reader: Box<dyn AudioStreamReader>,
        content_length: Option<u64>,
        config: StreamConfig,
    ) -> (Self, StreamCancelHandle) {
        let StreamConfig {
            seekable: max_seekable_bytes,
            readahead: max_readahead_bytes,
            ring: max_ring_bytes,
            stall_after,
        } = config;
        let seekable = content_length
            .and_then(|len| usize::try_from(len).ok())
            .is_some_and(|len| len <= max_seekable_bytes);
        let on_cancel = reader.cancel_hook();

        let storage = if seekable {
            let initial_cap = content_length
                .and_then(|len| usize::try_from(len).ok())
                .map_or(0, |len| len.min(256 * 1024));
            BufferStorage::Seekable {
                data: Vec::with_capacity(initial_cap),
                read_pos: 0,
                want_until: max_readahead_bytes,
            }
        } else {
            BufferStorage::Ring {
                queue: VecDeque::with_capacity(max_ring_bytes.min(256 * 1024)),
                max_bytes: max_ring_bytes,
            }
        };

        let shared = Arc::new(StreamShared {
            state: Mutex::new(StreamState {
                storage,
                eof: false,
                cancelled: false,
                cancel_requested: false,
                error: None,
            }),
            condvar: Condvar::new(),
            on_stall: OnceLock::new(),
            on_cancel,
        });

        let bg_shared = Arc::clone(&shared);
        if let Err(err) = thread::Builder::new()
            .name("claveso-audio-reader".to_owned())
            .spawn(move || {
                run_reader_loop(
                    &mut *reader,
                    &bg_shared,
                    max_seekable_bytes,
                    max_readahead_bytes,
                );
            })
            && let Ok(mut state) = shared.state.lock()
        {
            state.error = Some(format!("failed to spawn audio reader thread: {err}"));
            shared.condvar.notify_all();
        }

        let cancel = StreamCancelHandle {
            shared: Arc::clone(&shared),
        };
        let source = Self {
            shared,
            seekable,
            byte_len: content_length,
            pos: 0,
            stall_after,
        };
        (source, cancel)
    }
}

impl Drop for ProgressiveMediaSource {
    fn drop(&mut self) {
        self.shared.cancel(false);
    }
}

fn run_reader_loop(
    reader: &mut dyn AudioStreamReader,
    shared: &StreamShared,
    max_seekable_bytes: usize,
    max_readahead_bytes: usize,
) {
    loop {
        {
            let Ok(mut state) = shared.state.lock() else {
                return;
            };
            while !state.cancelled && should_pause_reader(&state.storage, max_readahead_bytes) {
                let Ok(next_state) = shared.condvar.wait(state) else {
                    return;
                };
                state = next_state;
            }
            if state.cancelled {
                return;
            }
        }

        match reader.next_chunk() {
            Ok(Some(chunk)) => {
                if chunk.is_empty() {
                    continue;
                }
                let Ok(mut state) = shared.state.lock() else {
                    return;
                };
                if state.cancelled {
                    return;
                }
                match &mut state.storage {
                    BufferStorage::Seekable { data, .. } => {
                        if data.len().saturating_add(chunk.len()) > max_seekable_bytes {
                            state.error =
                                Some("audio stream exceeded seekable buffer limit".to_owned());
                            shared.condvar.notify_all();
                            return;
                        }
                        data.extend_from_slice(&chunk);
                    }
                    BufferStorage::Ring { queue, .. } => {
                        queue.extend(chunk.as_ref());
                    }
                }
                shared.condvar.notify_all();
            }
            Ok(None) => {
                if let Ok(mut state) = shared.state.lock() {
                    state.eof = true;
                    shared.condvar.notify_all();
                }
                return;
            }
            Err(err) => {
                if let Ok(mut state) = shared.state.lock() {
                    state.error = Some(err.to_string());
                    shared.condvar.notify_all();
                }
                return;
            }
        }
    }
}

fn should_pause_reader(storage: &BufferStorage, max_readahead_bytes: usize) -> bool {
    match storage {
        BufferStorage::Seekable {
            data,
            read_pos,
            want_until,
        } => {
            let lead_limit = read_pos
                .saturating_add(max_readahead_bytes)
                .max(*want_until);
            data.len() >= lead_limit
        }
        BufferStorage::Ring { queue, max_bytes } => queue.len() >= *max_bytes,
    }
}

impl Read for ProgressiveMediaSource {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let mut state = self
            .shared
            .state
            .lock()
            .map_err(|_| io::Error::other("audio stream lock poisoned"))?;

        loop {
            if state.cancelled {
                return Err(io::Error::new(
                    io::ErrorKind::ConnectionAborted,
                    "audio stream cancelled",
                ));
            }

            let read_n = match &mut state.storage {
                BufferStorage::Seekable {
                    data,
                    read_pos,
                    want_until,
                } => {
                    let pos = usize::try_from(self.pos).unwrap_or(usize::MAX);
                    if pos < data.len() {
                        let available = &data[pos..];
                        let n = available.len().min(buf.len());
                        buf[..n].copy_from_slice(&available[..n]);
                        self.pos = self.pos.saturating_add(n as u64);
                        *read_pos = usize::try_from(self.pos).unwrap_or(usize::MAX);
                        *want_until = (*want_until).max(*read_pos);
                        Some(n)
                    } else {
                        *want_until = (*want_until).max(pos.saturating_add(buf.len()));
                        None
                    }
                }
                BufferStorage::Ring { queue, .. } => {
                    if queue.is_empty() {
                        None
                    } else {
                        let n = Read::read(queue, buf)?;
                        self.pos = self.pos.saturating_add(n as u64);
                        Some(n)
                    }
                }
            };

            if let Some(n) = read_n {
                self.shared.condvar.notify_all();
                return Ok(n);
            }

            if let Some(err) = &state.error {
                return Err(io::Error::other(err.clone()));
            }
            if state.eof {
                return Ok(0);
            }
            self.shared.condvar.notify_all();
            let (next, wait) = self
                .shared
                .condvar
                .wait_timeout(state, self.stall_after)
                .map_err(|_| io::Error::other("audio stream lock poisoned"))?;
            state = next;
            if wait.timed_out()
                && let Some(on_stall) = self.shared.on_stall.get()
            {
                drop(state);
                on_stall();
                state = self
                    .shared
                    .state
                    .lock()
                    .map_err(|_| io::Error::other("audio stream lock poisoned"))?;
            }
        }
    }
}

impl Seek for ProgressiveMediaSource {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        if !self.seekable {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "live stream is not seekable",
            ));
        }

        let target: i128 = match pos {
            SeekFrom::Start(offset) => i128::from(offset),
            SeekFrom::Current(delta) => i128::from(self.pos) + i128::from(delta),
            SeekFrom::End(delta) => {
                let total = self.byte_len.ok_or_else(|| {
                    io::Error::new(io::ErrorKind::Unsupported, "unknown stream byte length")
                })?;
                i128::from(total) + i128::from(delta)
            }
        };
        if target < 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "cannot seek before start of stream",
            ));
        }
        let target_u64 = u64::try_from(target)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "seek offset overflow"))?;
        let clamped = self.byte_len.map_or(target_u64, |len| target_u64.min(len));
        self.pos = clamped;

        if let Ok(mut state) = self.shared.state.lock() {
            if let BufferStorage::Seekable {
                read_pos,
                want_until,
                ..
            } = &mut state.storage
            {
                let pos_usize = usize::try_from(clamped).unwrap_or(usize::MAX);
                *read_pos = pos_usize;
                *want_until = (*want_until).max(pos_usize);
            }
            self.shared.condvar.notify_all();
        }

        Ok(self.pos)
    }
}

impl MediaSource for ProgressiveMediaSource {
    fn is_seekable(&self) -> bool {
        self.seekable
    }

    fn byte_len(&self) -> Option<u64> {
        self.byte_len
    }
}

#[cfg(test)]
mod tests {
    use bytes::Bytes;
    use claveso_core::CoreError;

    use super::*;

    fn limits(seekable: usize, readahead: usize, ring: usize) -> StreamConfig {
        StreamConfig {
            seekable,
            readahead,
            ring,
            ..StreamConfig::default()
        }
    }

    struct SliceReader {
        chunks: VecDeque<Bytes>,
    }

    impl AudioStreamReader for SliceReader {
        fn next_chunk(&mut self) -> Result<Option<Bytes>, CoreError> {
            Ok(self.chunks.pop_front())
        }
    }

    #[test]
    fn seekable_stream_reads_and_seeks_forward_and_backward() -> io::Result<()> {
        let data = b"0123456789abcdef";
        let reader = Box::new(SliceReader {
            chunks: VecDeque::from(vec![
                Bytes::copy_from_slice(&data[..6]),
                Bytes::copy_from_slice(&data[6..12]),
                Bytes::copy_from_slice(&data[12..]),
            ]),
        });
        let (mut src, _cancel) = ProgressiveMediaSource::spawn_with_config(
            reader,
            Some(data.len() as u64),
            StreamConfig::default(),
        );
        assert!(src.is_seekable());
        assert_eq!(src.byte_len(), Some(16));

        let mut buf = [0u8; 4];
        src.seek(SeekFrom::Start(10))?;
        src.read_exact(&mut buf)?;
        assert_eq!(&buf, b"abcd");

        src.seek(SeekFrom::Start(2))?;
        src.read_exact(&mut buf)?;
        assert_eq!(&buf, b"2345");

        src.seek(SeekFrom::End(-4))?;
        src.read_exact(&mut buf)?;
        assert_eq!(&buf, b"cdef");
        Ok(())
    }

    #[test]
    fn non_seekable_ring_stream_enforces_unseekable_and_streams_all_bytes() -> io::Result<()> {
        let reader = Box::new(SliceReader {
            chunks: VecDeque::from(vec![
                Bytes::from_static(b"hello "),
                Bytes::from_static(b"world"),
            ]),
        });
        let (mut src, _cancel) =
            ProgressiveMediaSource::spawn_with_config(reader, None, limits(32, 8, 4));
        assert!(!src.is_seekable());
        assert!(src.seek(SeekFrom::Start(0)).is_err());

        let mut out = Vec::new();
        src.read_to_end(&mut out)?;
        assert_eq!(out, b"hello world");
        Ok(())
    }

    #[test]
    fn seekable_stream_errors_if_body_exceeds_max_buffer() {
        let reader = Box::new(SliceReader {
            chunks: VecDeque::from(vec![Bytes::from(vec![7_u8; 64])]),
        });
        let (mut src, _cancel) =
            ProgressiveMediaSource::spawn_with_config(reader, Some(16), limits(32, 16, 16));
        let mut out = Vec::new();
        assert!(src.read_to_end(&mut out).is_err());
    }

    struct HookReader {
        release: Arc<std::sync::atomic::AtomicBool>,
        dropped: Arc<std::sync::atomic::AtomicBool>,
    }

    impl AudioStreamReader for HookReader {
        fn next_chunk(&mut self) -> Result<Option<Bytes>, CoreError> {
            while !self.release.load(std::sync::atomic::Ordering::Acquire) {
                thread::sleep(Duration::from_millis(1));
            }
            Ok(None)
        }

        fn cancel_hook(&self) -> Option<StreamCancelHook> {
            let release = Arc::clone(&self.release);
            Some(Arc::new(move || {
                release.store(true, std::sync::atomic::Ordering::Release);
            }))
        }
    }

    impl Drop for HookReader {
        fn drop(&mut self) {
            self.dropped
                .store(true, std::sync::atomic::Ordering::Release);
        }
    }

    #[test]
    fn cancelling_closes_a_stalled_transport_through_the_reader_hook() {
        let release = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let dropped = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (source, cancel) = ProgressiveMediaSource::spawn_with_config(
            Box::new(HookReader {
                release: Arc::clone(&release),
                dropped: Arc::clone(&dropped),
            }),
            None,
            StreamConfig::default(),
        );
        thread::sleep(Duration::from_millis(20));
        assert!(!dropped.load(std::sync::atomic::Ordering::Acquire));

        cancel.cancel();
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        while std::time::Instant::now() < deadline
            && !dropped.load(std::sync::atomic::Ordering::Acquire)
        {
            thread::sleep(Duration::from_millis(2));
        }
        assert!(
            dropped.load(std::sync::atomic::Ordering::Acquire),
            "the reader thread must exit once the cancel hook closes the transport"
        );
        drop(source);
    }
}
