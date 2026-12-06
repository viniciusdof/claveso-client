#[derive(Debug, Clone)]
pub(crate) struct AudioConverter {
    in_channels: usize,
    in_rate: u32,
    out_channels: usize,
    out_rate: u32,
    history: Vec<[f32; 4]>,
    history_filled: usize,
    phase: f64,
    step: f64,
    frame_scratch: Vec<f32>,
}

impl AudioConverter {
    #[must_use]
    pub(crate) fn new(
        in_channels: usize,
        in_rate: u32,
        out_channels: usize,
        out_rate: u32,
    ) -> Self {
        let safe_in_ch = in_channels.max(1);
        let safe_out_ch = out_channels.max(1);
        let safe_in_rate = in_rate.max(1);
        let safe_out_rate = out_rate.max(1);
        Self {
            in_channels: safe_in_ch,
            in_rate: safe_in_rate,
            out_channels: safe_out_ch,
            out_rate: safe_out_rate,
            history: vec![[0.0; 4]; safe_out_ch],
            history_filled: 0,
            phase: 0.0,
            step: f64::from(safe_in_rate) / f64::from(safe_out_rate),
            frame_scratch: vec![0.0; safe_out_ch],
        }
    }

    pub(crate) fn reset(&mut self) {
        self.history.fill([0.0; 4]);
        self.history_filled = 0;
        self.phase = 0.0;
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
                mix_frame(frame, self.out_channels, &mut self.frame_scratch);
                output.extend_from_slice(&self.frame_scratch);
            }
            return;
        }

        for frame in input.chunks_exact(self.in_channels) {
            mix_frame(frame, self.out_channels, &mut self.frame_scratch);
            self.push_history_frame();
            while self.phase < 1.0 {
                #[allow(
                    clippy::cast_possible_truncation,
                    reason = "phase is bounded in [0.0, 1.0)"
                )]
                let t = self.phase as f32;
                for ch in &self.history {
                    output.push(catmull_rom(ch[0], ch[1], ch[2], ch[3], t));
                }
                self.phase += self.step;
            }
            self.phase -= 1.0;
        }
    }

    #[must_use]
    pub(crate) const fn matches_input(&self, in_channels: usize, in_rate: u32) -> bool {
        self.in_channels == in_channels && self.in_rate == in_rate
    }

    fn push_history_frame(&mut self) {
        if self.history_filled == 0 {
            for (ch, &sample) in self.history.iter_mut().zip(&self.frame_scratch) {
                *ch = [sample; 4];
            }
            self.history_filled = 4;
            return;
        }
        for (ch, &sample) in self.history.iter_mut().zip(&self.frame_scratch) {
            ch[0] = ch[1];
            ch[1] = ch[2];
            ch[2] = ch[3];
            ch[3] = sample;
        }
    }
}

#[must_use]
#[inline]
pub(crate) fn apply_gain_and_clamp(sample: f32, gain: f32) -> f32 {
    let scaled = sample * gain;
    if scaled.is_finite() {
        scaled.clamp(-1.0, 1.0)
    } else {
        0.0
    }
}

fn mix_frame(input: &[f32], out_channels: usize, dst: &mut [f32]) {
    let in_channels = input.len();
    if in_channels == out_channels {
        dst.copy_from_slice(input);
        return;
    }
    match (in_channels, out_channels) {
        (1, 2) => {
            dst[0] = input[0];
            dst[1] = input[0];
        }
        (2, 1) => {
            dst[0] = f32::midpoint(input[0], input[1]);
        }
        (ch, 2) if ch >= 3 => {
            let center = input.get(2).copied().unwrap_or(0.0) * 0.707_106_77;
            let surround_l = input.get(4).copied().unwrap_or(0.0) * 0.5;
            let surround_r = input.get(5).copied().unwrap_or(0.0) * 0.5;
            let norm = 1.0 / (1.0 + 0.707_106_77 + 0.5);
            dst[0] = ((input[0] + center + surround_l) * norm).clamp(-1.0, 1.0);
            dst[1] = ((input[1] + center + surround_r) * norm).clamp(-1.0, 1.0);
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

#[inline]
fn catmull_rom(y0: f32, y1: f32, y2: f32, y3: f32, t: f32) -> f32 {
    let t2 = t * t;
    let t3 = t2 * t;
    0.5 * ((2.0 * y1)
        + (-y0 + y2) * t
        + (2.0 * y0 - 5.0 * y1 + 4.0 * y2 - y3) * t2
        + (-y0 + 3.0 * y1 - 3.0 * y2 + y3) * t3)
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
    fn resamples_44100_to_48000_with_expected_frame_count_and_dc_preservation() {
        let mut conv = AudioConverter::new(2, 44_100, 2, 48_000);
        let input = vec![0.4_f32; 4_410 * 2];
        let mut out = Vec::new();
        conv.process(&input, &mut out);

        let out_frames = out.len() / 2;
        assert!(
            (4_790..=4_810).contains(&out_frames),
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
        let out_frames = out.len() / 2;
        assert!(
            (4_790..=4_810).contains(&out_frames),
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
    fn apply_gain_clamps_peaks_and_sanitizes_nan() {
        assert!((apply_gain_and_clamp(0.5, 0.5) - 0.25).abs() < f32::EPSILON);
        assert!((apply_gain_and_clamp(0.9, 2.0) - 1.0).abs() < f32::EPSILON);
        assert!((apply_gain_and_clamp(-0.9, 2.0) + 1.0).abs() < f32::EPSILON);
        assert!((apply_gain_and_clamp(f32::NAN, 1.0)).abs() < f32::EPSILON);
    }
}
