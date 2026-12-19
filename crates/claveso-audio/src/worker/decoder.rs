use std::collections::VecDeque;
use std::sync::mpsc::{self, Receiver, Sender, SyncSender, TryRecvError, TrySendError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use claveso_core::protocol::Id;
use tracing::warn;

use super::Step;
use crate::decode::{DecodedSpec, SeekOutcome, TrackDecoder};
use crate::output::OutputConfig;
use crate::stream::StreamCancelHandle;
use crate::track::{ActiveTrack, Decoded, OpenedSource, PendingSource};

const RETRY: Duration = Duration::from_millis(2);

pub(crate) enum DecodeCommand {
    Load {
        source: PendingSource,
        epoch: u64,
    },
    Start {
        epoch: u64,
        output: OutputConfig,
    },
    Prepare {
        source: PendingSource,
        epoch: u64,
    },
    Seek {
        epoch: u64,
        track_id: Id,
        position_ms: u64,
    },
    SetGain {
        epoch: u64,
        track_id: Id,
        gain: f32,
    },
    Stop,
}

pub(crate) enum DecodeEvent {
    Opened {
        epoch: u64,
        track_id: Id,
        start_ms: u64,
        spec: DecodedSpec,
    },
    OpenFailed {
        epoch: u64,
        track_id: Id,
        cancelled: bool,
        message: String,
    },
    Pcm {
        epoch: u64,
        samples: Vec<f32>,
    },
    Eof {
        epoch: u64,
    },
    TrackSwitched {
        epoch: u64,
        track_id: Id,
        start_ms: u64,
        cancel: StreamCancelHandle,
    },
    Sought {
        epoch: u64,
        track_id: Id,
        actual_ms: u64,
    },
    ReloadRequired {
        epoch: u64,
        track_id: Id,
        position_ms: u64,
    },
    SeekFailed {
        epoch: u64,
        track_id: Id,
        cancelled: bool,
        message: String,
    },
    TrackError {
        epoch: u64,
        track_id: Id,
        cancelled: bool,
        message: String,
    },
}

impl DecodeEvent {
    pub(crate) fn epoch(&self) -> u64 {
        match self {
            Self::Opened { epoch, .. }
            | Self::OpenFailed { epoch, .. }
            | Self::Pcm { epoch, .. }
            | Self::Eof { epoch }
            | Self::TrackSwitched { epoch, .. }
            | Self::Sought { epoch, .. }
            | Self::ReloadRequired { epoch, .. }
            | Self::SeekFailed { epoch, .. }
            | Self::TrackError { epoch, .. } => *epoch,
        }
    }
}

pub(crate) enum DecodePoll {
    Event(DecodeEvent),
    Empty,
    Gone,
}

pub(crate) struct DecodeLink {
    commands: Option<Sender<DecodeCommand>>,
    recycle: SyncSender<Vec<f32>>,
    events: Receiver<DecodeEvent>,
    thread: Option<JoinHandle<()>>,
}

impl DecodeLink {
    pub(crate) fn spawn() -> Self {
        let (mut link, decoder) = Self::connect();
        link.thread = thread::Builder::new()
            .name("claveso-audio-decoder".to_owned())
            .spawn(move || decoder.run())
            .ok();
        link
    }

    pub(crate) fn connect() -> (Self, Decoder) {
        let (commands, command_rx) = mpsc::channel();
        let (event_tx, events) = mpsc::sync_channel(2);
        let (recycle, recycled) = mpsc::sync_channel(2);
        let link = Self {
            commands: Some(commands),
            recycle,
            events,
            thread: None,
        };
        (link, Decoder::new(command_rx, event_tx, recycled))
    }

    pub(crate) fn load(&self, source: PendingSource, epoch: u64) {
        self.send(DecodeCommand::Load { source, epoch });
    }

    pub(crate) fn start(&self, epoch: u64, output: OutputConfig) {
        self.send(DecodeCommand::Start { epoch, output });
    }

    pub(crate) fn prepare(&self, source: PendingSource, epoch: u64) {
        self.send(DecodeCommand::Prepare { source, epoch });
    }

    pub(crate) fn seek(&self, epoch: u64, track_id: Id, position_ms: u64) {
        self.send(DecodeCommand::Seek {
            epoch,
            track_id,
            position_ms,
        });
    }

    pub(crate) fn set_gain(&self, epoch: u64, track_id: Id, gain: f32) {
        self.send(DecodeCommand::SetGain {
            epoch,
            track_id,
            gain,
        });
    }

    pub(crate) fn stop(&self) {
        self.send(DecodeCommand::Stop);
    }

    pub(crate) fn poll(&self) -> DecodePoll {
        match self.events.try_recv() {
            Ok(event) => DecodePoll::Event(event),
            Err(TryRecvError::Empty) => DecodePoll::Empty,
            Err(TryRecvError::Disconnected) => DecodePoll::Gone,
        }
    }

    pub(crate) fn recycle(&self, buffer: Vec<f32>) {
        let _ = self.recycle.try_send(buffer);
    }

    fn send(&self, command: DecodeCommand) {
        if let Some(commands) = &self.commands {
            let _ = commands.send(command);
        }
    }
}

impl Drop for DecodeLink {
    fn drop(&mut self) {
        self.commands = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

pub(crate) struct Decoder {
    commands: Receiver<DecodeCommand>,
    events: SyncSender<DecodeEvent>,
    recycled: Receiver<Vec<f32>>,
    free: Vec<Vec<f32>>,
    source: Option<TrackDecoder>,
    opened: Option<OpenedSource>,
    active: Option<ActiveTrack>,
    prepared: Option<PendingSource>,
    output: Option<OutputConfig>,
    epoch: u64,
    queue: VecDeque<DecodeEvent>,
}

impl Decoder {
    fn new(
        commands: Receiver<DecodeCommand>,
        events: SyncSender<DecodeEvent>,
        recycled: Receiver<Vec<f32>>,
    ) -> Self {
        Self {
            commands,
            events,
            recycled,
            free: Vec::new(),
            source: None,
            opened: None,
            active: None,
            prepared: None,
            output: None,
            epoch: 0,
            queue: VecDeque::new(),
        }
    }

    fn run(mut self) {
        loop {
            match self.step() {
                Step::Worked => {}
                Step::Idle if self.active.is_none() && self.queue.is_empty() => {
                    match self.commands.recv() {
                        Ok(command) => self.handle(command),
                        Err(_) => return,
                    }
                }
                Step::Idle => thread::sleep(RETRY),
                Step::Stopped => return,
            }
        }
    }

    pub(crate) fn step(&mut self) -> Step {
        while let Ok(mut buffer) = self.recycled.try_recv() {
            buffer.clear();
            if self.free.len() < 2 {
                self.free.push(buffer);
            }
        }
        while let Ok(command) = self.commands.try_recv() {
            self.handle(command);
        }
        if self.queue.is_empty() && self.active.is_some() {
            self.decode_one();
        }
        let Some(event) = self.queue.pop_front() else {
            return Step::Idle;
        };
        match self.events.try_send(event) {
            Ok(()) => Step::Worked,
            Err(TrySendError::Full(event)) => {
                self.queue.push_front(event);
                Step::Idle
            }
            Err(TrySendError::Disconnected(_)) => Step::Stopped,
        }
    }

    fn handle(&mut self, command: DecodeCommand) {
        match command {
            DecodeCommand::Load { source, epoch } => self.load(source, epoch),
            DecodeCommand::Start { epoch, output } => self.start(epoch, output),
            DecodeCommand::Prepare { source, epoch } => {
                if epoch == self.epoch {
                    self.prepared = Some(source);
                }
            }
            DecodeCommand::Seek {
                epoch,
                track_id,
                position_ms,
            } => self.seek(epoch, track_id, position_ms),
            DecodeCommand::SetGain {
                epoch,
                track_id,
                gain,
            } => {
                if epoch == self.epoch {
                    if let Some(active) = self.active.as_mut().filter(|a| a.track_id == track_id) {
                        active.gain = gain;
                    }
                    if let Some(prepared) = self
                        .prepared
                        .as_mut()
                        .filter(|source| source.track_id == track_id)
                    {
                        prepared.gain = gain;
                    }
                }
            }
            DecodeCommand::Stop => {
                self.active = None;
                self.opened = None;
                self.source = None;
                self.prepared = None;
                self.output = None;
                self.queue.clear();
            }
        }
    }

    fn load(&mut self, source: PendingSource, epoch: u64) {
        self.active = None;
        self.opened = None;
        self.source = None;
        self.prepared = None;
        self.output = None;
        self.queue.clear();
        self.epoch = epoch;

        let (decoder, opened) = source.open_decoder();
        let track_id = opened.track_id;
        match decoder {
            Ok(decoder) => {
                let spec = decoder.spec();
                let start_ms = opened.start_ms;
                self.source = Some(decoder);
                self.opened = Some(opened);
                self.queue.push_back(DecodeEvent::Opened {
                    epoch,
                    track_id,
                    start_ms,
                    spec,
                });
            }
            Err(err) => {
                if !opened.cancel.is_cancelled() {
                    warn!(%track_id, error = %err, "failed to open audio stream");
                }
                self.queue.push_back(DecodeEvent::OpenFailed {
                    epoch,
                    track_id,
                    cancelled: opened.cancel.is_cancelled(),
                    message: err.to_string(),
                });
            }
        }
    }

    fn start(&mut self, epoch: u64, output: OutputConfig) {
        if epoch != self.epoch {
            return;
        }
        let (Some(decoder), Some(opened)) = (self.source.take(), self.opened.take()) else {
            return;
        };
        self.output = Some(output);
        self.active = Some(ActiveTrack::new(decoder, opened, output));
    }

    fn seek(&mut self, epoch: u64, track_id: Id, position_ms: u64) {
        if epoch != self.epoch {
            return;
        }
        let Some(active) = self.active.as_mut().filter(|a| a.track_id == track_id) else {
            self.queue.push_back(DecodeEvent::ReloadRequired {
                epoch,
                track_id,
                position_ms,
            });
            return;
        };
        match active.decoder.seek(position_ms) {
            Ok(SeekOutcome::Sought(actual_ms)) => {
                active.converter.reset();
                self.queue.push_back(DecodeEvent::Sought {
                    epoch,
                    track_id,
                    actual_ms,
                });
            }
            Ok(SeekOutcome::ReloadRequired) => {
                self.queue.push_back(DecodeEvent::ReloadRequired {
                    epoch,
                    track_id,
                    position_ms,
                });
            }
            Err(err) => {
                let cancelled = active.cancel.is_cancelled();
                if !cancelled {
                    warn!(%track_id, position_ms, error = %err, "local audio seek failed");
                }
                self.queue.push_back(DecodeEvent::SeekFailed {
                    epoch,
                    track_id,
                    cancelled,
                    message: err.to_string(),
                });
            }
        }
    }

    fn promote(&mut self) {
        let Some(prepared) = self.prepared.take() else {
            return;
        };
        let Some(output) = self.output else {
            prepared.cancel.cancel();
            return;
        };
        let track_id = prepared.track_id;
        let (decoder, opened) = prepared.open_decoder();
        match decoder {
            Ok(decoder) => {
                let start_ms = opened.start_ms;
                let active = ActiveTrack::new(decoder, opened, output);
                self.queue.push_back(DecodeEvent::TrackSwitched {
                    epoch: self.epoch,
                    track_id,
                    start_ms,
                    cancel: active.cancel.clone(),
                });
                self.active = Some(active);
            }
            Err(err) => {
                if !opened.cancel.is_cancelled() {
                    warn!(%track_id, error = %err, "failed to open prefetched track");
                }
                opened.cancel.cancel();
            }
        }
    }

    fn decode_one(&mut self) {
        let Some(active) = self.active.as_mut() else {
            return;
        };
        let track_id = active.track_id;
        let Some(output) = self.output else {
            return;
        };
        let epoch = self.epoch;
        let mut pcm = self
            .free
            .pop()
            .unwrap_or_else(|| Vec::with_capacity(16_384));
        match active.decode_into(output, &mut pcm) {
            Ok(Decoded::Pcm) => {
                self.queue.push_back(DecodeEvent::Pcm {
                    epoch,
                    samples: pcm,
                });
            }
            Ok(Decoded::Eof) => {
                let cancelled = active.cancel.is_cancelled();
                self.active = None;
                if !cancelled {
                    self.queue.push_back(DecodeEvent::Eof { epoch });
                    self.promote();
                }
            }
            Err(err) => {
                let cancelled = active.cancel.is_cancelled();
                self.active = None;
                if !cancelled {
                    warn!(%track_id, error = %err, "audio decode failed");
                    self.queue.push_back(DecodeEvent::TrackError {
                        epoch,
                        track_id,
                        cancelled,
                        message: err.to_string(),
                    });
                }
            }
        }
    }
}
