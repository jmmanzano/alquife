//! Copy of the samples being played, for the spectrum analyzer.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;

/// Samples analyzed at once: about 23 ms at 44.1 kHz
pub const WINDOW: usize = 1024;

#[derive(Debug)]
pub struct SampleTap {
    /// Mono ring buffer and the position of its oldest sample
    ring: Mutex<(Vec<f32>, usize)>,
    sample_rate: AtomicU32,
}

impl Default for SampleTap {
    fn default() -> Self {
        Self { ring: Mutex::new((vec![0.0; WINDOW], 0)), sample_rate: AtomicU32::new(44100) }
    }
}

impl SampleTap {
    pub fn reset(&self, sample_rate: u32) {
        self.sample_rate.store(sample_rate, Ordering::Relaxed);
        if let Ok(mut ring) = self.ring.lock() {
            ring.0.fill(0.0);
        }
    }

    /// Called by the sound card: never waits, a skipped block is not noticeable
    pub fn push(&self, samples: &[f32], channels: usize) {
        let Ok(mut ring) = self.ring.try_lock() else { return };
        let channels = channels.max(1);
        let (buffer, position) = &mut *ring;
        let skipped = (samples.len() / channels).saturating_sub(WINDOW) * channels;
        for frame in samples[skipped..].chunks_exact(channels) {
            buffer[*position] = frame.iter().sum::<f32>() / channels as f32;
            *position = (*position + 1) % WINDOW;
        }
    }

    /// Latest samples, oldest first, and their sample rate
    #[cfg_attr(not(feature = "gui"), allow(dead_code))]
    pub fn latest(&self) -> (Vec<f32>, u32) {
        let samples = self.ring.lock().map(|ring| {
            let (buffer, position) = &*ring;
            [&buffer[*position..], &buffer[..*position]].concat()
        });
        (samples.unwrap_or_else(|_| vec![0.0; WINDOW]), self.sample_rate.load(Ordering::Relaxed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_latest_samples_in_order_and_mixed_to_mono() {
        let tap = SampleTap::default();
        let stereo: Vec<f32> = (0..WINDOW + 10).flat_map(|i| [i as f32, i as f32 + 2.0]).collect();
        tap.push(&stereo, 2);
        tap.push(&[5000.0, 5000.0], 2);
        let (samples, _) = tap.latest();
        assert_eq!(samples.len(), WINDOW);
        assert_eq!(samples[0], 12.0);
        assert_eq!(samples[WINDOW - 2..], [WINDOW as f32 + 10.0, 5000.0]);
    }
}
