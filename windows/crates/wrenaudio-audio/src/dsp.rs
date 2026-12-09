use crate::AudioError;
use nnnoiseless::DenoiseState;

const DENOISE_FRAME: usize = DenoiseState::FRAME_SIZE;
const GATE_HOLD: usize = 10_560;

pub struct MicProcessor {
    gain: f32,
    threshold: f32,
    gate: f32,
    rms_squared: f32,
    peak: f32,
    high_pass: [f64; 2],
    hold: usize,
    denoise: Option<Box<DenoiseState<'static>>>,
    staged: [f32; DENOISE_FRAME],
    clean: [f32; DENOISE_FRAME],
    cursor: usize,
}

impl MicProcessor {
    pub fn new(gain_db: f32, noise_gate_db: f32, enabled: bool) -> Self {
        let mut processor = Self {
            gain: 1.0,
            threshold: 0.0,
            gate: 1.0,
            rms_squared: 0.0,
            peak: 0.0,
            high_pass: [0.0; 2],
            hold: 0,
            denoise: None,
            staged: [0.0; DENOISE_FRAME],
            clean: [0.0; DENOISE_FRAME],
            cursor: 0,
        };
        processor.configure(gain_db, noise_gate_db, enabled);
        processor
    }

    pub fn configure(&mut self, gain_db: f32, gate_db: f32, enabled: bool) {
        let gain_db = if gain_db.is_finite() {
            gain_db.clamp(-12.0, 24.0)
        } else {
            0.0
        };
        let gate_db = if gate_db.is_finite() {
            gate_db.clamp(-100.0, 0.0)
        } else {
            -55.0
        };
        self.gain = 10.0_f32.powf(gain_db / 20.0);
        let gate_enabled = gate_db > -80.0;
        if gate_enabled != (self.threshold > 0.0) {
            self.rms_squared = 0.0;
            self.hold = 0;
            self.gate = if gate_enabled { 0.0 } else { 1.0 };
        }
        self.threshold = if gate_enabled {
            10.0_f32.powf(gate_db / 20.0).powi(2)
        } else {
            0.0
        };
        if enabled != self.denoise.is_some() {
            self.denoise = enabled.then(DenoiseState::new);
            self.cursor = 0;
            self.clean.fill(0.0);
        }
    }

    pub fn process(&mut self, pcm: &mut [i16]) {
        self.peak = 0.0;
        const HALF_FRAME: usize = DENOISE_FRAME / 2;
        if self.denoise.is_some() && pcm.len() == DENOISE_FRAME {
            // The native RNNoise block needs no staging delay. Discard a partial
            // block if the caller switched from short frames.
            self.cursor = 0;
            for (index, &sample) in pcm.iter().enumerate() {
                self.staged[index] = self.filter(sample);
            }
            if let Some(denoise) = &mut self.denoise {
                denoise.process_frame(&mut self.clean, &self.staged);
            }
            for (index, sample) in pcm.iter_mut().enumerate() {
                *sample = self.finish(self.clean[index]);
            }
            self.clean.fill(0.0);
            return;
        }
        if self.denoise.is_some() && pcm.len() == HALF_FRAME {
            // The second half completes the block in time to emit its first half.
            if !matches!(self.cursor, 0 | HALF_FRAME) {
                self.cursor = 0;
                self.clean.fill(0.0);
            }
            let start = self.cursor;
            for (index, &sample) in pcm.iter().enumerate() {
                self.staged[start + index] = self.filter(sample);
            }
            self.cursor += HALF_FRAME;
            let output_start = if self.cursor == DENOISE_FRAME {
                if let Some(denoise) = &mut self.denoise {
                    denoise.process_frame(&mut self.clean, &self.staged);
                }
                self.cursor = 0;
                0
            } else {
                HALF_FRAME
            };
            for (index, sample) in pcm.iter_mut().enumerate() {
                *sample = self.finish(self.clean[output_start + index]);
            }
            return;
        }
        for sample in pcm {
            let filtered = self.filter(*sample);
            let input = if let Some(denoise) = &mut self.denoise {
                let delayed = self.clean[self.cursor];
                self.staged[self.cursor] = filtered;
                self.cursor += 1;
                if self.cursor == DENOISE_FRAME {
                    denoise.process_frame(&mut self.clean, &self.staged);
                    self.cursor = 0;
                }
                delayed
            } else {
                filtered
            };
            *sample = self.finish(input);
        }
    }

    fn filter(&mut self, sample: i16) -> f32 {
        // 80 Hz Butterworth at 48 kHz, transposed direct form II.
        let x = f64::from(sample);
        let y = 0.992_622_542_756 * x + self.high_pass[0];
        self.high_pass[0] = -1.985_245_085_512 * x + 1.985_190_657_896 * y + self.high_pass[1];
        self.high_pass[1] = 0.992_622_542_756 * x - 0.985_299_513_128 * y;
        y.clamp(-32768.0, 32767.0) as f32
    }

    fn finish(&mut self, sample: f32) -> i16 {
        let input = sample / 32768.0;
        if self.threshold > 0.0 {
            self.rms_squared += 0.004 * (input * input - self.rms_squared);
            let threshold = if self.hold > 0 {
                self.threshold * 0.6
            } else {
                self.threshold
            };
            if self.rms_squared >= threshold {
                self.hold = GATE_HOLD;
            }
            if self.hold > 0 {
                self.hold -= 1;
                self.gate += (1.0 - self.gate) * 0.0052;
            } else {
                self.gate *= 1.0 - 0.000_174;
            }
        }
        let driven = input * self.gain * self.gate;
        let output = if driven.abs() > 0.8 {
            driven.signum() * (0.8 + 0.2 * ((driven.abs() - 0.8) * 5.0).tanh())
        } else {
            driven
        };
        self.peak = self.peak.max(output.abs());
        float_to_i16(output)
    }

    pub fn peak_level(&self) -> f32 {
        self.peak
    }
}

/// Continuous eight-tap Lanczos resampling with four frames of lookahead.
pub struct SincResampler {
    nominal_step: f64,
    drift_ratio: f64,
    channels: usize,
    phase: f64,
    pending: Vec<f32>,
}

impl SincResampler {
    pub fn new(from_hz: u32, to_hz: u32, channels: u16) -> Result<Self, AudioError> {
        if from_hz == 0 || to_hz == 0 || channels == 0 {
            return Err(AudioError::InvalidFormat(
                "zero sample rate/channel count".into(),
            ));
        }
        Ok(Self {
            nominal_step: f64::from(from_hz) / f64::from(to_hz),
            drift_ratio: 1.0,
            channels: usize::from(channels),
            phase: 0.0,
            pending: Vec::new(),
        })
    }

    /// Multiply the number of input frames advanced per output frame.
    pub fn set_drift_ratio(&mut self, ratio: f64) {
        self.drift_ratio = if ratio.is_finite() {
            ratio.clamp(0.97, 1.03)
        } else {
            1.0
        };
    }

    pub fn process_f32(&mut self, pcm: &[f32]) -> Result<Vec<f32>, AudioError> {
        if !pcm.chunks_exact(self.channels).remainder().is_empty() {
            return Err(AudioError::InvalidFormat(
                "partial interleaved frame".into(),
            ));
        }
        self.pending.extend_from_slice(pcm);
        let frames = self.pending.len() / self.channels;
        let step = self.nominal_step * self.drift_ratio;
        let cutoff = (1.0 / step).min(1.0);
        let end = frames.saturating_sub(4);
        let capacity = (((end as f64 - self.phase) / step).ceil().max(0.0) as usize)
            .saturating_mul(self.channels);
        let mut out = Vec::with_capacity(capacity);
        while self.phase < end as f64 {
            let centre = self.phase as usize;
            let fraction = self.phase - centre as f64;
            let weights: [f64; 8] = std::array::from_fn(|tap| {
                let offset = tap as f64 - 3.0 - fraction;
                sinc(cutoff * offset) * sinc(offset / 4.0)
            });
            let norm: f64 = weights.iter().sum();
            for channel in 0..self.channels {
                let value: f64 = weights
                    .iter()
                    .enumerate()
                    .map(|(tap, weight)| {
                        let frame = (centre + tap).saturating_sub(3);
                        f64::from(self.pending[frame * self.channels + channel]) * weight
                    })
                    .sum();
                out.push((value / norm) as f32);
            }
            self.phase += step;
        }
        let consumed = (self.phase as usize).saturating_sub(3).min(end);
        self.pending.drain(..consumed * self.channels);
        self.phase -= consumed as f64;
        Ok(out)
    }
}

fn sinc(x: f64) -> f64 {
    if x == 0.0 {
        1.0
    } else {
        let radians = std::f64::consts::PI * x;
        radians.sin() / radians
    }
}

pub(crate) fn float_to_i16(value: f32) -> i16 {
    (value.clamp(-1.0, 1.0) * 32768.0).round() as i16
}

/// Stateful linear interpolation for interleaved samples, retaining the boundary frame.
pub struct LinearResampler {
    from_hz: u32,
    to_hz: u32,
    channels: usize,
    phase: u64,
    pending: Vec<f32>,
}

impl LinearResampler {
    pub fn new(from_hz: u32, to_hz: u32, channels: u16) -> Result<Self, AudioError> {
        if from_hz == 0 || to_hz == 0 || channels == 0 {
            return Err(AudioError::InvalidFormat(
                "zero sample rate/channel count".into(),
            ));
        }
        Ok(Self {
            from_hz,
            to_hz,
            channels: usize::from(channels),
            phase: 0,
            pending: Vec::new(),
        })
    }

    pub fn process_f32(&mut self, pcm: &[f32]) -> Result<Vec<f32>, AudioError> {
        if !pcm.chunks_exact(self.channels).remainder().is_empty() {
            return Err(AudioError::InvalidFormat(
                "partial interleaved frame".into(),
            ));
        }
        if self.from_hz == self.to_hz {
            return Ok(pcm.to_vec());
        }
        self.pending.extend(pcm);
        let n = self.pending.len() / self.channels;
        if n == 0 {
            return Ok(Vec::new());
        }
        let rate = u64::from(self.to_hz);
        let mut out = Vec::new();
        while self.phase / rate < (n - 1) as u64 {
            let frame = (self.phase / rate) as usize * self.channels;
            let fraction = (self.phase % rate) as f32 / self.to_hz as f32;
            for ch in 0..self.channels {
                let a = self.pending[frame + ch];
                let b = self.pending[frame + self.channels + ch];
                out.push(a + (b - a) * fraction);
            }
            self.phase += u64::from(self.from_hz);
        }
        let consumed = (self.phase / rate).min((n - 1) as u64);
        self.pending.drain(..consumed as usize * self.channels);
        self.phase -= consumed * rate;
        Ok(out)
    }

    pub fn process_i16(&mut self, pcm: &[i16]) -> Result<Vec<i16>, AudioError> {
        let floats: Vec<_> = pcm.iter().map(|&s| f32::from(s) / 32768.0).collect();
        Ok(self
            .process_f32(&floats)?
            .into_iter()
            .map(float_to_i16)
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gain_gate_and_limiting() {
        let mut processor = MicProcessor::new(6.0, -80.0, false);
        let mut quiet = [1000; 240];
        processor.process(&mut quiet);
        assert!((quiet[0] - 1981).abs() <= 1);
        assert!(quiet[239].abs() < quiet[0].abs());
        processor.configure(24.0, -80.0, false);
        let mut loud = [15000; 240];
        processor.process(&mut loud);
        assert!(processor.peak_level() <= 1.0 && processor.peak_level() > 0.9);
        let mut gated = MicProcessor::new(0.0, -40.0, false);
        let mut noise = [10; 240];
        gated.process(&mut noise);
        assert_eq!(noise, [0; 240]);
        for _ in 0..480 {
            gated.finish(9000.0);
        }
        assert!(gated.gate > 0.9);
        // Clear the envelope to isolate the hold and release timing.
        gated.rms_squared = 0.0;
        for _ in 0..GATE_HOLD - 1 {
            gated.finish(0.0);
        }
        assert_eq!(gated.hold, 0);
        assert!(gated.gate > 0.99);
        for _ in 0..5760 {
            gated.finish(0.0);
        }
        assert!((0.35..0.39).contains(&gated.gate));
        gated.configure(0.0, -80.0, false);
        assert_eq!(gated.finish(10.0), 10);
    }

    #[test]
    fn denoise_short_frames_match_full_frames_with_one_staging_block() {
        let mut full = MicProcessor::new(0.0, -55.0, true);
        let mut short = MicProcessor::new(0.0, -55.0, true);
        let mut tail = [0; DENOISE_FRAME / 2];
        for frame in 0..6 {
            let mut input: [i16; DENOISE_FRAME] = std::array::from_fn(|i| {
                (10_000.0 * ((frame * DENOISE_FRAME + i) as f32 * 0.05).sin()) as i16
            });
            let mut staged = input;
            full.process(&mut input);
            for half in staged.as_chunks_mut::<{ DENOISE_FRAME / 2 }>().0 {
                short.process(half);
            }
            let (first, second) = staged.split_at(DENOISE_FRAME / 2);
            assert_eq!(first, tail.as_slice());
            assert_eq!(second, &input[..DENOISE_FRAME / 2]);
            tail.copy_from_slice(&input[DENOISE_FRAME / 2..]);
        }
        short.configure(0.0, -55.0, false);
        short.configure(0.0, -55.0, true);
        let mut partial = [9000; 240];
        short.process(&mut partial);
        assert_eq!(partial, [0; 240]);
    }

    #[test]
    fn interpolation_is_continuous_across_chunks() {
        let mut converter = LinearResampler::new(24_000, 48_000, 2).unwrap();
        assert!(converter.process_i16(&[0, 0]).unwrap().is_empty());
        assert_eq!(
            converter.process_i16(&[1000, -1000]).unwrap(),
            [0, 0, 500, -500]
        );
        assert_eq!(
            converter.process_i16(&[2000, -2000]).unwrap(),
            [1000, -1000, 1500, -1500]
        );
    }

    #[test]
    fn sinc_preserves_dc_and_chunk_boundaries_in_both_directions() {
        for (from, to) in [(44_100, 48_000), (48_000, 44_100)] {
            let pcm = vec![0.375; from as usize / 10];
            let expected = SincResampler::new(from, to, 1)
                .unwrap()
                .process_f32(&pcm)
                .unwrap();
            let mut converter = SincResampler::new(from, to, 1).unwrap();
            let mut chunked = Vec::new();
            for chunk in pcm.chunks(137) {
                chunked.extend(converter.process_f32(chunk).unwrap());
            }
            assert_eq!(expected, chunked);
            assert!(expected.len().abs_diff(to as usize / 10) <= 5);
            assert!(expected.iter().all(|&sample| sample == 0.375));
        }
    }

    #[test]
    fn sinc_drift_updates_preserve_phase() {
        let mut converter = SincResampler::new(48_000, 48_000, 1).unwrap();
        let mut previous = 0.0_f32;
        for (block, ratio) in [1.0, 1.005, 0.995].into_iter().enumerate() {
            converter.set_drift_ratio(ratio);
            let input: [f32; 480] =
                std::array::from_fn(|i| ((block * 480 + i) as f32 * 0.05).sin());
            let out = converter.process_f32(&input).unwrap();
            assert!(out.len().abs_diff(480) <= 5);
            for sample in out {
                assert!((sample - previous).abs() < 0.075);
                previous = sample;
            }
        }
    }
}
