//! Waveform sampling shared by every frontend.

/// Reduces `peaks` (0 to 255, evenly spread over a track) to `count` bars, each the highest peak in its span.
#[must_use]
pub fn bars(peaks: &[u8], count: usize) -> Vec<u8> {
    if peaks.is_empty() || count == 0 {
        return Vec::new();
    }
    (0..count)
        .map(|index| {
            let start = index * peaks.len() / count;
            let end = ((index + 1) * peaks.len() / count).max(start + 1);
            peaks[start..end].iter().copied().max().unwrap_or(0)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bars_keep_the_highest_peak_of_each_span() {
        assert_eq!(bars(&[0, 200, 100, 255], 2), [200, 255]);
        assert_eq!(bars(&[10, 20, 30], 3), [10, 20, 30]);
        assert_eq!(bars(&[10, 20], 4), [10, 10, 20, 20]);
        assert_eq!(bars(&[], 4), Vec::<u8>::new());
        assert_eq!(bars(&[1, 2, 3], 0), Vec::<u8>::new());
    }

    #[test]
    fn every_thousand_peak_waveform_gives_one_value_per_bar() {
        let peaks: Vec<u8> = (0..1000)
            .map(|i| u8::try_from(i % 256).unwrap_or(0))
            .collect();
        let reduced = bars(&peaks, 48);
        assert_eq!(reduced.len(), 48);
        assert!(reduced.iter().any(|&peak| peak > 200));
    }
}
