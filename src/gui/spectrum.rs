//! Bars of the spectrum analyzer.

use crate::audio::tap::{SampleTap, WINDOW};

pub const BARS: usize = 19;
/// Height of the analyzer, in skin pixels
pub const LEVELS: f32 = 16.0;

/// How fast bars and peaks go down, in levels per second
const BAR_FALL: f32 = 40.0;
const PEAK_FALL: f32 = 10.0;
/// Range of loudness shown, in dB
const FLOOR_DB: f32 = -66.0;
const CEILING_DB: f32 = -18.0;

#[derive(Default)]
pub struct Spectrum {
    pub bars: [f32; BARS],
    pub peaks: [f32; BARS],
}

impl Spectrum {
    /// Advance the animation. Without `tap` the bars fall to zero.
    pub fn update(&mut self, tap: Option<&SampleTap>, elapsed: f32) {
        let target = tap.map_or([0.0; BARS], |tap| {
            let (samples, rate) = tap.latest();
            levels(&samples, rate)
        });
        for ((bar, peak), target) in self.bars.iter_mut().zip(&mut self.peaks).zip(target) {
            *bar = target.max(*bar - BAR_FALL * elapsed);
            *peak = bar.max(*peak - PEAK_FALL * elapsed);
        }
    }

    pub fn is_still(&self) -> bool {
        self.peaks.iter().all(|peak| *peak <= 0.0)
    }
}

/// Center frequency of a bar, from 60 Hz to 16 kHz
fn frequency(bar: usize) -> f32 {
    60.0 * (16000.0f32 / 60.0).powf(bar as f32 / (BARS - 1) as f32)
}

/// Level of each bar (0 to 16) with the Goertzel algorithm, enough for so few frequencies
fn levels(samples: &[f32], rate: u32) -> [f32; BARS] {
    let windowed: Vec<f32> = samples.iter().enumerate().map(|(i, sample)| {
        let phase = std::f32::consts::TAU * i as f32 / WINDOW as f32;
        sample * (0.5 - 0.5 * phase.cos())
    }).collect();
    std::array::from_fn(|bar| {
        // Three points per bar, so that the high ones do not miss narrow sounds
        let amplitude = [0.88, 1.0, 1.12].into_iter()
            .map(|ratio| frequency(bar) * ratio)
            .filter(|frequency| *frequency < rate as f32 / 2.0)
            .map(|frequency| amplitude(&windowed, frequency / rate as f32))
            .fold(0.0, f32::max);
        // Music has less energy in the treble: raise it 1.5 dB per bar
        let db = 20.0 * amplitude.max(1e-6).log10() + bar as f32 * 1.5;
        ((db - FLOOR_DB) / (CEILING_DB - FLOOR_DB)).clamp(0.0, 1.0) * LEVELS
    })
}

fn amplitude(samples: &[f32], frequency: f32) -> f32 {
    let coefficient = 2.0 * (std::f32::consts::TAU * frequency).cos();
    let (mut previous, mut before) = (0.0f32, 0.0f32);
    for sample in samples {
        let current = sample + coefficient * previous - before;
        before = previous;
        previous = current;
    }
    let power = previous * previous + before * before - coefficient * previous * before;
    // The Hann window halves the amplitude
    power.max(0.0).sqrt() * 4.0 / samples.len().max(1) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tone_raises_its_own_bar() {
        let bar = 9;
        let samples: Vec<f32> = (0..WINDOW)
            .map(|i| 0.1 * (std::f32::consts::TAU * frequency(bar) * i as f32 / 44100.0).sin()).collect();
        let levels = levels(&samples, 44100);
        let loudest = (0..BARS).max_by(|a, b| levels[*a].total_cmp(&levels[*b])).unwrap();
        assert_eq!(loudest, bar);
        assert!(levels[bar + 4] < levels[bar] / 2.0, "{levels:?}");
    }

    #[test]
    fn silence_makes_everything_fall() {
        let mut spectrum = Spectrum { bars: [16.0; BARS], peaks: [16.0; BARS] };
        spectrum.update(Some(&SampleTap::default()), 0.1);
        assert!(spectrum.bars[0] < 16.0 && spectrum.peaks[0] < 16.0 && !spectrum.is_still());
        spectrum.update(None, 10.0);
        assert!(spectrum.is_still());
    }
}
