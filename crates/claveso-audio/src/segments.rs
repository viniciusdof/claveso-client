use std::collections::VecDeque;
use std::time::{Duration, Instant};

use claveso_core::protocol::Id;

use crate::output::OutputConfig;

const POSITION_EMIT_INTERVAL: Duration = Duration::from_millis(200);
const POSITION_MIN_STEP_MS: u64 = 250;

pub(crate) struct TrackSegment {
    pub(crate) track_id: Id,
    pub(crate) start_sample: u64,
    pub(crate) end_sample: Option<u64>,
    pub(crate) start_ms: u64,
    pub(crate) promoted_from_prefetch: bool,
}

impl TrackSegment {
    pub(crate) const fn new(
        track_id: Id,
        start_sample: u64,
        start_ms: u64,
        promoted_from_prefetch: bool,
    ) -> Self {
        Self {
            track_id,
            start_sample,
            end_sample: None,
            start_ms,
            promoted_from_prefetch,
        }
    }

    pub(crate) fn position_ms(&self, consumed: u64, config: OutputConfig) -> u64 {
        let elapsed = consumed.saturating_sub(self.start_sample);
        self.start_ms.saturating_add(config.samples_to_ms(elapsed))
    }
}

pub(crate) fn pop_ended(segments: &mut VecDeque<TrackSegment>, consumed: u64) -> Vec<Id> {
    let mut ended = Vec::new();
    while let Some(front) = segments.front() {
        match front.end_sample {
            Some(end_sample) if consumed >= end_sample => {
                ended.push(front.track_id);
                segments.pop_front();
            }
            _ => break,
        }
    }
    ended
}

pub(crate) fn close_last(segments: &mut VecDeque<TrackSegment>, produced: u64) {
    if let Some(last) = segments.back_mut()
        && last.end_sample.is_none()
    {
        last.end_sample = Some(produced);
    }
}

pub(crate) fn heard_position(
    segments: &VecDeque<TrackSegment>,
    consumed: u64,
    config: OutputConfig,
) -> Option<(Id, u64)> {
    segments
        .front()
        .map(|seg| (seg.track_id, seg.position_ms(consumed, config)))
}

pub(crate) fn adoption_candidate(segments: &VecDeque<TrackSegment>) -> Option<Id> {
    segments
        .front()
        .filter(|seg| seg.promoted_from_prefetch)
        .map(|seg| seg.track_id)
}

pub(crate) struct PositionReporter {
    last: Option<(Id, u64)>,
    last_emit: Instant,
}

impl PositionReporter {
    pub(crate) const fn new(now: Instant) -> Self {
        Self {
            last: None,
            last_emit: now,
        }
    }

    pub(crate) fn due(&mut self, track_id: Id, position_ms: u64, now: Instant) -> bool {
        let due = match self.last {
            Some((prev_id, prev_ms)) if prev_id == track_id => {
                position_ms.abs_diff(prev_ms) >= POSITION_MIN_STEP_MS
                    && now.saturating_duration_since(self.last_emit) >= POSITION_EMIT_INTERVAL
            }
            _ => true,
        };
        if due {
            self.mark(track_id, position_ms, now);
        }
        due
    }

    pub(crate) const fn mark(&mut self, track_id: Id, position_ms: u64, now: Instant) {
        self.last = Some((track_id, position_ms));
        self.last_emit = now;
    }

    pub(crate) const fn reset(&mut self) {
        self.last = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STEREO_48K: OutputConfig = OutputConfig {
        sample_rate: 48_000,
        channels: 2,
    };

    fn gapless_pair() -> VecDeque<TrackSegment> {
        let mut first = TrackSegment::new(Id::from(1), 0, 1_000, false);
        first.end_sample = Some(96_000);
        VecDeque::from([first, TrackSegment::new(Id::from(2), 96_000, 0, true)])
    }

    #[test]
    fn segments_end_only_once_their_last_sample_is_heard() {
        let mut segments = gapless_pair();
        assert_eq!(pop_ended(&mut segments, 95_999), Vec::new());
        assert_eq!(adoption_candidate(&segments), None);

        assert_eq!(pop_ended(&mut segments, 96_000), vec![Id::from(1)]);
        assert_eq!(adoption_candidate(&segments), Some(Id::from(2)));
        assert_eq!(pop_ended(&mut segments, u64::MAX), Vec::new());

        close_last(&mut segments, 120_000);
        assert_eq!(pop_ended(&mut segments, 120_000), vec![Id::from(2)]);
        assert!(segments.is_empty());
    }

    #[test]
    fn heard_position_counts_from_the_segment_start() {
        let segments = gapless_pair();
        assert_eq!(
            heard_position(&segments, 48_000, STEREO_48K),
            Some((Id::from(1), 1_500))
        );
        assert_eq!(heard_position(&VecDeque::new(), 48_000, STEREO_48K), None);
    }

    #[test]
    fn reporter_throttles_within_a_track_but_not_across_tracks() {
        let start = Instant::now();
        let mut reporter = PositionReporter::new(start);
        assert!(reporter.due(Id::from(1), 0, start));
        assert!(!reporter.due(Id::from(1), 1_000, start));
        let later = start + POSITION_EMIT_INTERVAL;
        assert!(!reporter.due(Id::from(1), 100, later));
        assert!(reporter.due(Id::from(1), 1_000, later));
        assert!(reporter.due(Id::from(2), 0, later));
        reporter.reset();
        assert!(reporter.due(Id::from(2), 0, later));
    }
}
