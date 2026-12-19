use symphonia::core::audio::Channels;

const PHASE_STEPS: usize = 256;
const PHASE_STEPS_F32: f32 = 256.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct ChannelLayout {
    positions: u64,
    channels: usize,
}

impl ChannelLayout {
    pub(crate) fn from_channels(channels: &Channels) -> Self {
        let positions = match channels {
            Channels::Positioned(position) => position.bits(),
            _ => 0,
        };
        Self {
            positions,
            channels: channels.count(),
        }
    }

    pub(crate) const fn from_count(count: usize) -> Self {
        let positions = match count {
            1 => 1 << 2,
            2 => (1 << 0) | (1 << 1),
            3 => (1 << 0) | (1 << 1) | (1 << 2),
            4 => (1 << 0) | (1 << 1) | (1 << 4) | (1 << 5),
            5 => (1 << 0) | (1 << 1) | (1 << 2) | (1 << 4) | (1 << 5),
            6 => (1 << 0) | (1 << 1) | (1 << 2) | (1 << 3) | (1 << 4) | (1 << 5),
            _ => 0,
        };
        Self {
            positions,
            channels: if count == 0 { 1 } else { count },
        }
    }

    pub(crate) const fn count(self) -> usize {
        self.channels
    }
}

#[derive(Debug, Clone)]
pub(crate) struct AudioConverter {
    in_channels: usize,
    in_rate: u32,
    out_channels: usize,
    out_rate: u32,
    layout: ChannelLayout,
    history: Vec<f32>,
    first_frame: Vec<f32>,
    last_frame: Vec<f32>,
    pushed: u64,
    half: usize,
    next_pos: f64,
    step: f64,
    phase_table: Vec<f32>,
    frame_scratch: Vec<f32>,
    sum_scratch: Vec<f32>,
}

impl AudioConverter {
    #[cfg(test)]
    #[must_use]
    pub(crate) fn new(
        in_channels: usize,
        in_rate: u32,
        out_channels: usize,
        out_rate: u32,
    ) -> Self {
        Self::with_layout(
            ChannelLayout::from_count(in_channels),
            in_rate,
            out_channels,
            out_rate,
        )
    }

    #[must_use]
    pub(crate) fn with_layout(
        layout: ChannelLayout,
        in_rate: u32,
        out_channels: usize,
        out_rate: u32,
    ) -> Self {
        let in_channels = layout.count().max(1);
        let out_channels = out_channels.max(1);
        let safe_in_rate = in_rate.max(1);
        let safe_out_rate = out_rate.max(1);
        let ratio = u64::from(safe_in_rate).div_ceil(u64::from(safe_out_rate));
        let half = usize::try_from(ratio).unwrap_or(1).saturating_mul(8).max(8);
        let cap = half * 2;
        let cutoff = rate_ratio(safe_out_rate, safe_in_rate).min(1.0);
        let phase_table = if safe_in_rate == safe_out_rate {
            Vec::new()
        } else {
            build_phase_table(half, cutoff)
        };
        Self {
            in_channels,
            in_rate: safe_in_rate,
            out_channels,
            out_rate: safe_out_rate,
            layout,
            history: vec![0.0; cap * out_channels],
            first_frame: vec![0.0; out_channels],
            last_frame: vec![0.0; out_channels],
            pushed: 0,
            half,
            next_pos: 0.0,
            step: f64::from(safe_in_rate) / f64::from(safe_out_rate),
            phase_table,
            frame_scratch: vec![0.0; out_channels],
            sum_scratch: vec![0.0; out_channels],
        }
    }

    pub(crate) fn reset(&mut self) {
        self.history.fill(0.0);
        self.first_frame.fill(0.0);
        self.last_frame.fill(0.0);
        self.pushed = 0;
        self.next_pos = 0.0;
    }

    pub(crate) fn process(&mut self, input: &[f32], output: &mut Vec<f32>) {
        if input.is_empty() {
            return;
        }
        if self.in_channels == self.out_channels && self.in_rate == self.out_rate {
            output.extend_from_slice(input);
            return;
        }

        if self.in_rate == self.out_rate {
            for frame in input.chunks_exact(self.in_channels) {
                mix_frame(
                    frame,
                    self.layout,
                    self.out_channels,
                    &mut self.frame_scratch,
                );
                output.extend_from_slice(&self.frame_scratch);
            }
            return;
        }

        for frame in input.chunks_exact(self.in_channels) {
            mix_frame(
                frame,
                self.layout,
                self.out_channels,
                &mut self.frame_scratch,
            );
            self.push_frame();
            self.drain_ready(output);
        }
    }

    pub(crate) fn finish(&mut self, output: &mut Vec<f32>) {
        if self.in_rate == self.out_rate {
            return;
        }
        let total = frames_f64(self.pushed);
        while self.next_pos < total {
            self.emit(output);
            self.next_pos += self.step;
        }
    }

    #[must_use]
    pub(crate) fn matches_input(&self, layout: ChannelLayout, in_rate: u32) -> bool {
        self.layout == layout && self.in_rate == in_rate
    }

    const fn cap(&self) -> usize {
        self.half * 2
    }

    fn push_frame(&mut self) {
        let channels = self.out_channels;
        if self.pushed == 0 {
            self.first_frame.copy_from_slice(&self.frame_scratch);
        }
        self.last_frame.copy_from_slice(&self.frame_scratch);
        let slot = frame_slot(self.pushed, u64::try_from(self.cap()).unwrap_or(1));
        let base = slot * channels;
        self.history[base..base + channels].copy_from_slice(&self.frame_scratch);
        self.pushed += 1;
    }

    fn drain_ready(&mut self, output: &mut Vec<f32>) {
        let latest = self.pushed - 1;
        let half = u64::try_from(self.half).unwrap_or(u64::MAX);
        loop {
            let floor = floor_frame(self.next_pos);
            if floor.saturating_add(half) > latest {
                break;
            }
            self.emit(output);
            self.next_pos += self.step;
        }
    }

    fn emit(&mut self, output: &mut Vec<f32>) {
        let pos = self.next_pos;
        let floor = floor_frame(pos);
        let frac = fraction_f32(pos, floor);
        let scaled = frac * PHASE_STEPS_F32;
        let lo = phase_index(scaled);
        let hi = lo + 1;
        let blend = scaled - index_f32(lo);
        let cap = self.cap();
        let half = i64::try_from(self.half).unwrap_or(i64::MAX);
        let base = i64::try_from(floor)
            .unwrap_or(i64::MAX)
            .saturating_sub(half)
            .saturating_add(1);
        let channels = self.out_channels;
        let pushed = self.pushed;
        let cap_u64 = u64::try_from(cap).unwrap_or(1);
        let row_lo = lo * cap;
        let row_hi = hi * cap;
        self.sum_scratch.fill(0.0);
        for tap in 0..cap {
            let weight_lo = self.phase_table[row_lo + tap];
            let weight_hi = self.phase_table[row_hi + tap];
            let weight = weight_lo + (weight_hi - weight_lo) * blend;
            if weight == 0.0 {
                continue;
            }
            let offset = i64::try_from(tap).unwrap_or(i64::MAX);
            let k = base.saturating_add(offset);
            if k < 0 {
                for (ch, sum) in self.sum_scratch.iter_mut().enumerate() {
                    *sum += self.first_frame[ch] * weight;
                }
                continue;
            }
            let index = u64::try_from(k).unwrap_or(u64::MAX);
            if index >= pushed {
                for (ch, sum) in self.sum_scratch.iter_mut().enumerate() {
                    *sum += self.last_frame[ch] * weight;
                }
                continue;
            }
            let slot = frame_slot(index, cap_u64);
            let sample_base = slot * channels;
            for (ch, sum) in self.sum_scratch.iter_mut().enumerate() {
                *sum += self.history[sample_base + ch] * weight;
            }
        }
        output.extend_from_slice(&self.sum_scratch);
    }
}

#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    reason = "filter tap and phase indices are tiny compared with f32 precision"
)]
fn build_phase_table(half: usize, cutoff: f32) -> Vec<f32> {
    let cap = half * 2;
    let half_f = half as f32;
    let mut table = vec![0.0_f32; (PHASE_STEPS + 1) * cap];
    for phase in 0..=PHASE_STEPS {
        let t = phase as f32 / PHASE_STEPS_F32;
        let pos = (half - 1) as f32 + t;
        let mut sum = 0.0_f32;
        for (tap, weight) in table[phase * cap..(phase + 1) * cap].iter_mut().enumerate() {
            let x = pos - tap as f32;
            let value = if x.abs() < half_f {
                let h = if x.abs() < 1e-6 {
                    cutoff
                } else {
                    let arg = std::f32::consts::PI * cutoff * x;
                    arg.sin() / (std::f32::consts::PI * x)
                };
                let window = f32::midpoint(1.0, (std::f32::consts::PI * x / half_f).cos());
                h * window
            } else {
                0.0
            };
            *weight = value;
            sum += value;
        }
        if sum != 0.0 {
            for weight in &mut table[phase * cap..(phase + 1) * cap] {
                *weight /= sum;
            }
        }
    }
    table
}

fn frame_slot(frame: u64, cap: u64) -> usize {
    usize::try_from(frame % cap).unwrap_or(0)
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "playback positions are non-negative and bounded by decoded frame counts"
)]
fn floor_frame(pos: f64) -> u64 {
    pos.floor() as u64
}

#[allow(
    clippy::cast_precision_loss,
    reason = "sample frame counts stay exact in f64 for any real track"
)]
fn frames_f64(frames: u64) -> f64 {
    frames as f64
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    reason = "fractional phase is bounded in [0, 1)"
)]
fn fraction_f32(pos: f64, floor: u64) -> f32 {
    (pos - floor as f64) as f32
}

#[allow(
    clippy::cast_precision_loss,
    reason = "fractional phase is bounded in [0, 1)"
)]
fn index_f32(index: usize) -> f32 {
    index as f32
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "scaled phase is non-negative and bounded by PHASE_STEPS"
)]
fn phase_index(scaled: f32) -> usize {
    (scaled as usize).min(PHASE_STEPS - 1)
}

#[allow(
    clippy::cast_precision_loss,
    reason = "sample rates fit exactly in f32 for filter coefficients"
)]
fn rate_ratio(numerator: u32, denominator: u32) -> f32 {
    numerator as f32 / denominator as f32
}

fn mix_frame(input: &[f32], layout: ChannelLayout, out_channels: usize, dst: &mut [f32]) {
    let in_channels = input.len();
    if in_channels == out_channels {
        dst.copy_from_slice(input);
        return;
    }
    if in_channels == 1 && out_channels > 1 {
        dst.fill(0.0);
        dst[0] = input[0];
        dst[1] = input[0];
        return;
    }
    match (in_channels, out_channels) {
        (2, 1) => {
            dst[0] = f32::midpoint(input[0], input[1]);
        }
        (ch, 2) if ch >= 3 => {
            let positions = if layout.positions != 0 {
                layout.positions
            } else {
                ChannelLayout::from_count(ch).positions
            };
            if let Some((left, right)) = downmix_stereo(input, positions) {
                dst[0] = left;
                dst[1] = right;
                return;
            }
            for (idx, out) in dst.iter_mut().enumerate() {
                *out = input.get(idx).copied().unwrap_or(0.0);
            }
        }
        (_, 1) => {
            let sum: f32 = input.iter().copied().sum();
            #[allow(
                clippy::cast_precision_loss,
                reason = "channel count is at most a few dozen"
            )]
            let denom = in_channels as f32;
            dst[0] = sum / denom;
        }
        _ => {
            for (idx, out) in dst.iter_mut().enumerate() {
                *out = input.get(idx).copied().unwrap_or(0.0);
            }
        }
    }
}

fn downmix_stereo(input: &[f32], positions: u64) -> Option<(f32, f32)> {
    const WEIGHTS: [(u64, f32, f32); 10] = [
        (1 << 0, 1.0, 0.0),
        (1 << 1, 0.0, 1.0),
        (1 << 2, 0.707_106_77, 0.707_106_77),
        (1 << 4, 0.5, 0.0),
        (1 << 5, 0.0, 0.5),
        (1 << 6, 0.707_106_77, 0.0),
        (1 << 7, 0.0, 0.707_106_77),
        (1 << 8, 0.5, 0.5),
        (1 << 9, 0.5, 0.0),
        (1 << 10, 0.0, 0.5),
    ];
    let mut left = 0.0_f32;
    let mut right = 0.0_f32;
    let mut left_weight = 0.0_f32;
    let mut right_weight = 0.0_f32;
    for (bit, wl, wr) in WEIGHTS {
        if positions & bit == 0 {
            continue;
        }
        let index = usize::try_from((positions & (bit - 1)).count_ones()).unwrap_or(0);
        let Some(&sample) = input.get(index) else {
            continue;
        };
        if wl > 0.0 {
            left += sample * wl;
            left_weight += wl;
        }
        if wr > 0.0 {
            right += sample * wr;
            right_weight += wr;
        }
    }
    if left_weight == 0.0 || right_weight == 0.0 {
        return None;
    }
    Some((
        (left / left_weight).clamp(-1.0, 1.0),
        (right / right_weight).clamp(-1.0, 1.0),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passthrough_copies_samples_unchanged() {
        let mut conv = AudioConverter::new(2, 48_000, 2, 48_000);
        let input = [0.25_f32, -0.5, 0.75, -0.125];
        let mut out = Vec::new();
        conv.process(&input, &mut out);
        assert_eq!(out, input);
    }

    #[test]
    fn mono_to_stereo_duplicates_channel() {
        let mut conv = AudioConverter::new(1, 48_000, 2, 48_000);
        let mut out = Vec::new();
        conv.process(&[0.5, -0.25], &mut out);
        assert_eq!(out, [0.5, 0.5, -0.25, -0.25]);
    }

    #[test]
    fn mono_to_surround_output_fills_front_pair() {
        let mut conv = AudioConverter::new(1, 48_000, 6, 48_000);
        let mut out = Vec::new();
        conv.process(&[0.5], &mut out);
        assert_eq!(out, [0.5, 0.5, 0.0, 0.0, 0.0, 0.0]);
    }

    #[test]
    fn quad_downmix_uses_rear_pair_not_center() {
        let layout = ChannelLayout::from_count(4);
        let mut conv = AudioConverter::with_layout(layout, 48_000, 2, 48_000);
        let mut out = Vec::new();
        conv.process(&[1.0, 0.0, 0.0, 1.0], &mut out);
        assert_eq!(out.len(), 2);
        assert!((out[0] - 2.0 / 3.0).abs() < 1e-4, "{out:?}");
        assert!((out[1] - 1.0 / 3.0).abs() < 1e-4, "{out:?}");
    }

    #[test]
    fn resamples_44100_to_48000_with_expected_frame_count_and_dc_preservation() {
        let mut conv = AudioConverter::new(2, 44_100, 2, 48_000);
        let input = vec![0.4_f32; 4_410 * 2];
        let mut out = Vec::new();
        conv.process(&input, &mut out);
        conv.finish(&mut out);

        let out_frames = out.len() / 2;
        assert!(
            (4_798..=4_802).contains(&out_frames),
            "expected ~4800 frames, got {out_frames}"
        );
        for &sample in &out {
            assert!((sample - 0.4).abs() < 1e-4, "DC drift: {sample}");
        }
    }

    #[test]
    fn resamples_96000_to_48000_and_normalizes_surround_downmix() {
        let mut down = AudioConverter::new(2, 96_000, 2, 48_000);
        let input = vec![0.6_f32; 9_600 * 2];
        let mut out = Vec::new();
        down.process(&input, &mut out);
        down.finish(&mut out);
        let out_frames = out.len() / 2;
        assert!(
            (4_798..=4_802).contains(&out_frames),
            "expected ~4800 frames, got {out_frames}"
        );
        for &sample in &out {
            assert!(
                (sample - 0.6).abs() < 1e-4,
                "downsampled DC drift: {sample}"
            );
        }

        let mut surround = AudioConverter::new(6, 48_000, 2, 48_000);
        let mut stereo = Vec::new();
        surround.process(&[1.0, 0.5, 1.0, 0.0, 1.0, 0.5], &mut stereo);
        assert_eq!(stereo.len(), 2);
        assert!((stereo[0] - 1.0).abs() < 1e-4);
        assert!(stereo[1] < 0.9 && stereo[1] > 0.5);
    }

    #[test]
    fn finish_emits_the_tail_of_resampled_audio() {
        let mut conv = AudioConverter::new(2, 44_100, 2, 48_000);
        let frames = 100;
        let mut input = vec![0.0_f32; frames * 2];
        for frame in frames - 8..frames {
            input[frame * 2] = 1.0;
            input[frame * 2 + 1] = 1.0;
        }
        let mut out = Vec::new();
        conv.process(&input, &mut out);
        let before = out.len();
        conv.finish(&mut out);
        assert!(out.len() > before);
        let tail = &out[out.len() - 2..];
        assert!(
            tail.iter().all(|sample| *sample > 0.9),
            "expected the final frames to contain the track tail, got {tail:?}"
        );
    }

    #[test]
    fn resampled_constants_keep_their_values_at_boundaries() {
        let mut first = AudioConverter::new(2, 44_100, 2, 48_000);
        let mut first_out = Vec::new();
        first.process(&[0.5_f32; 441 * 2], &mut first_out);
        first.finish(&mut first_out);
        assert!(first_out.iter().all(|sample| (*sample - 0.5).abs() < 1e-4));

        let mut second = AudioConverter::new(2, 44_100, 2, 48_000);
        let mut second_out = Vec::new();
        second.process(&[-0.5_f32; 441 * 2], &mut second_out);
        second.finish(&mut second_out);
        assert!(second_out.iter().all(|sample| (*sample + 0.5).abs() < 1e-4));
        assert!((first_out[first_out.len() - 1] - 0.5).abs() < 1e-4);
        assert!((second_out[0] + 0.5).abs() < 1e-4);
    }

    #[test]
    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        reason = "test tone samples and RMS divisor fit comfortably in f32"
    )]
    fn downsampling_attenuates_frequencies_above_output_nyquist() {
        let input_rate = 96_000_u32;
        let frequency = 40_000.0_f64;
        let frames = 9_600_usize;
        let mut input = Vec::with_capacity(frames * 2);
        for n in 0..frames {
            let sample = (2.0 * std::f64::consts::PI * frequency * n as f64 / f64::from(input_rate))
                .sin() as f32;
            input.extend_from_slice(&[sample, sample]);
        }
        let mut conv = AudioConverter::new(2, input_rate, 2, 48_000);
        let mut out = Vec::new();
        conv.process(&input, &mut out);
        conv.finish(&mut out);
        let steady = &out[400..out.len() - 400];
        let energy: f32 = steady.iter().map(|sample| sample * sample).sum();
        let rms = (energy / steady.len() as f32).sqrt();
        assert!(rms < 0.05, "alias leaked through: rms={rms}");
    }
}
