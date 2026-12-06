//! Offset calibration's math: how long the click track runs, and what the hit errors say the
//! offset should be. The client draws the calibration screens around it.

use std::collections::BTreeMap;

/// Clicks before the first note, so the pulse is established before you have to hit.
pub const COUNT_IN_BEATS: u32 = 8;
pub const BPM_RANGE: (f64, f64) = (60.0, 240.0);

/// About 30 seconds of notes at any tempo (at least 24), after the count-in.
pub fn total_beats(beat_ms: f64) -> u32 {
    COUNT_IN_BEATS + ((30_000.0 / beat_ms).ceil() as u32).max(24)
}
/// Hits needed before a result is trusted.
pub const MIN_HITS: usize = 16;

pub const PHRASE_BEATS: u32 = 4;
pub const MEASURE_BEATS: usize = 40;
const MEASURE_MIN_HITS: usize = 24;
const MAX_MARGIN_MS: f64 = 4.0;
const WARMUP_HITS: usize = 4;

#[derive(Default)]
pub struct Measurement {
    warmup: usize,
    last_warmup_beat: Option<i64>,
    first_beat: Option<i64>,
    hits: BTreeMap<i64, Option<(f64, f64)>>,
}

impl Measurement {
    /// One sample per beat. A second press invalidates that beat even if gameplay ignored it.
    pub fn press(&mut self, beat: i64, sample: Option<(f64, f64)>) {
        if self.warmup < WARMUP_HITS {
            if sample.is_some() && self.last_warmup_beat.is_none_or(|last| beat > last) {
                self.last_warmup_beat = Some(beat);
                self.warmup += 1;
                if self.warmup == WARMUP_HITS {
                    self.first_beat = Some(beat + 1);
                }
            }
            return;
        }
        if self.first_beat.is_some_and(|first| beat >= first) {
            self.hits
                .entry(beat)
                .and_modify(|hit| *hit = None)
                .or_insert(sample);
            self.hits
                .retain(|&at, _| at >= beat - MEASURE_BEATS as i64 - 1);
        }
    }

    pub fn warmup_remaining(&self) -> usize {
        WARMUP_HITS - self.warmup
    }

    pub fn clean_hits(&self, through: i64) -> usize {
        self.samples(through).count()
    }

    fn samples(&self, through: i64) -> impl Iterator<Item = (f64, f64)> + '_ {
        self.hits
            .range(through - MEASURE_BEATS as i64 + 1..=through)
            .filter_map(|(_, &hit)| hit)
    }

    /// Count complete beats, including missed and doubled beats, in the latest phrase window.
    pub fn window(&self, through: i64, play_offset: f64) -> (usize, usize, Option<Estimate>) {
        let Some(first) = self.first_beat.filter(|&first| through >= first) else {
            return (0, 0, None);
        };
        let from = first.max(through - MEASURE_BEATS as i64 + 1);
        let beats = (through - from + 1) as usize;
        let errors: Vec<_> = self
            .samples(through)
            .map(|(error, offset)| error + offset - play_offset)
            .collect();
        let estimate = estimate(&errors, play_offset).filter(|estimate| {
            estimate.hits >= MEASURE_MIN_HITS
                && estimate.hits * 4 >= beats * 3
                && estimate.ur <= 240.0
                && estimate.margin_ms <= MAX_MARGIN_MS
        });
        (beats, errors.len(), estimate)
    }
}

#[derive(Clone, Copy)]
pub struct Estimate {
    pub hits: usize,
    /// Robust average error: positive means you hit late.
    pub error_ms: f64,
    /// Consistency, as osu! unstable rate (10x standard deviation).
    pub ur: f64,
    /// 95% confidence half-width of `error_ms`: 1.96 * sigma / sqrt(hits).
    pub margin_ms: f64,
    pub suggested_offset: f64,
}

/// Median first, then the mean of hits within 60 ms of it, so stray early/late taps don't skew
/// the result.
pub fn estimate(errors: &[f64], current_offset: f64) -> Option<Estimate> {
    if errors.is_empty() {
        return None;
    }
    let mut sorted = errors.to_vec();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let median = sorted[sorted.len() / 2];
    let kept: Vec<f64> = errors
        .iter()
        .copied()
        .filter(|e| (e - median).abs() <= 60.0)
        .collect();
    let mean = kept.iter().sum::<f64>() / kept.len() as f64;
    let var = kept.iter().map(|e| (e - mean).powi(2)).sum::<f64>() / kept.len() as f64;
    Some(Estimate {
        hits: kept.len(),
        error_ms: mean,
        ur: var.sqrt() * 10.0,
        margin_ms: 1.96 * var.sqrt() / (kept.len() as f64).sqrt(),
        // Hitting late by e ms means the audio reaches you e ms later than assumed.
        suggested_offset: (current_offset + mean).round(),
    })
}

/// With no note to tell centre from rim by, any drum key is a hit: the rims (the outer keys of
/// `Config::keys`) count as the centre next to them.
pub fn centre_key(key: usize) -> usize {
    match key {
        0 => 1,
        3 => 2,
        k => k,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measurement_normalizes_the_offset_at_each_hit_and_rejects_double_taps() {
        let mut measurement = Measurement::default();
        assert_eq!(measurement.warmup_remaining(), 4);
        for beat in 0..4 {
            measurement.press(beat, Some((90.0, 0.0)));
            assert_eq!(measurement.warmup_remaining(), (3 - beat) as usize);
            measurement.press(beat, None);
            assert_eq!(measurement.warmup_remaining(), (3 - beat) as usize);
            assert_eq!(measurement.clean_hits(beat), 0);
        }
        for beat in 4..28 {
            let offset = if beat % 2 == 0 { -15.0 } else { -5.0 };
            measurement.press(beat, Some((2.5 - offset, offset)));
            assert_eq!(measurement.clean_hits(beat), (beat - 3) as usize);
        }
        let (beats, hits, estimate) = measurement.window(27, -8.0);
        assert_eq!((beats, hits), (24, 24));
        assert_eq!(estimate.unwrap().error_ms, 10.5);
        measurement.press(27, None);
        assert_eq!(measurement.clean_hits(27), 23);
        assert_eq!(measurement.window(27, -8.0).1, 23);
        assert!(measurement.window(27, -8.0).2.is_none());
    }

    #[test]
    fn measurement_can_recover_from_misses_and_inconsistent_blocks() {
        let mut measurement = Measurement::default();
        for beat in 0..4 {
            measurement.press(beat, Some((0.0, 0.0)));
        }
        for beat in 4..22 {
            let error = if beat % 2 == 0 { 38.0 } else { -38.0 };
            measurement.press(beat, Some((error, 0.0)));
        }
        assert!(measurement.window(27, 0.0).2.is_none());
        for beat in 28..68 {
            measurement.press(beat, Some((3.0, 0.0)));
        }
        let (beats, hits, estimate) = measurement.window(67, 0.0);
        assert_eq!((beats, hits, estimate.unwrap().error_ms), (40, 40, 3.0));
    }

    #[test]
    fn measurement_requires_a_confidence_margin_of_at_most_four_ms() {
        for (jitter, accepted) in [(12.0, true), (15.0, false)] {
            let mut measurement = Measurement::default();
            for beat in 0..44 {
                let error = if beat % 2 == 0 { jitter } else { -jitter };
                measurement.press(beat, Some((error, 0.0)));
            }
            let (beats, hits, estimate) = measurement.window(43, 0.0);
            assert_eq!((beats, hits), (40, 40));
            assert_eq!(estimate.is_some(), accepted);
        }
    }

    #[test]
    fn estimate_ignores_stray_hits() {
        let mut errors = vec![12.0; 20];
        errors.extend([8.0, 16.0, 180.0, -140.0]);
        let e = estimate(&errors, 20.0).unwrap();
        assert_eq!(e.hits, 22);
        assert!((e.error_ms - 12.0).abs() < 1e-9);
        assert_eq!(e.suggested_offset, 32.0);
    }
}
