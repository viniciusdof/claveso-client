//! Peak-protected `ReplayGain` 2.0 gain computation.

use claveso_sdk::protocol::ReplayGain;

use crate::config::ReplayGainMode;

const MAX_LINEAR_GAIN: f64 = 16.0;

/// Computes a peak-protected linear `ReplayGain` 2.0 multiplier.
#[must_use]
#[expect(
    clippy::cast_possible_truncation,
    reason = "clamped finite f64 gain fits cleanly in f32"
)]
pub(crate) fn compute_replay_gain_linear(
    mode: ReplayGainMode,
    preamp_db: f64,
    rg: Option<ReplayGain>,
) -> f32 {
    if mode == ReplayGainMode::Off {
        return 1.0;
    }
    let Some(rg) = rg else {
        return 1.0;
    };
    let (gain_db, peak) = match mode {
        ReplayGainMode::Off => return 1.0,
        ReplayGainMode::Track => (rg.track_gain_db, rg.track_peak),
        ReplayGainMode::Album => (
            rg.album_gain_db.unwrap_or(rg.track_gain_db),
            rg.album_peak.or(rg.track_peak),
        ),
    };
    let effective_db = if preamp_db.is_finite() {
        gain_db + preamp_db
    } else {
        gain_db
    };
    if !effective_db.is_finite() {
        return 1.0;
    }
    let mut linear = 10_f64.powf(effective_db / 20.0);
    if let Some(peak) = peak.filter(|peak| peak.is_finite() && *peak > 0.0) {
        linear = linear.min(1.0 / peak);
    }
    linear.clamp(0.0, MAX_LINEAR_GAIN) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replay_gain_applies_peak_limiting_and_album_fallback() {
        let loud = ReplayGain {
            track_gain_db: 6.0,
            track_peak: Some(0.8),
            album_gain_db: None,
            album_peak: None,
        };
        let gain = compute_replay_gain_linear(ReplayGainMode::Track, 0.0, Some(loud));
        assert!(
            (gain - 1.25).abs() < 1e-4,
            "positive gain must not clip peak"
        );

        let album_fallback = compute_replay_gain_linear(ReplayGainMode::Album, 0.0, Some(loud));
        assert!((album_fallback - 1.25).abs() < 1e-4);

        let unmeasured = ReplayGain {
            track_gain_db: 6.0,
            track_peak: None,
            album_gain_db: None,
            album_peak: None,
        };
        let gain = compute_replay_gain_linear(ReplayGainMode::Track, 0.0, Some(unmeasured));
        assert!(
            (gain - 1.9953).abs() < 1e-3,
            "an unknown peak cannot cap the gain: {gain}"
        );

        assert!(
            (compute_replay_gain_linear(ReplayGainMode::Off, 6.0, Some(loud)) - 1.0).abs()
                < f32::EPSILON
        );
    }
}
