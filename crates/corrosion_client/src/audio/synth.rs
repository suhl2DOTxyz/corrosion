//! Tiny offline synthesiser: every sound effect in the game is generated
//! from noise, oscillators, filters and envelopes at startup, then encoded
//! as 16-bit WAV in memory. No audio files are needed, so a missing asset can
//! never break the game, and every sound is original.

use std::f32::consts::TAU;

use corrosion_shared::rng::Pcg32;

pub const RATE: u32 = 44_100;

/// A mono buffer of samples in -1..1.
#[derive(Clone, Debug, Default)]
pub struct Buf(pub Vec<f32>);

impl Buf {
    pub fn silence(seconds: f32) -> Self {
        Self(vec![0.0; (seconds * RATE as f32) as usize])
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn duration(&self) -> f32 {
        self.0.len() as f32 / RATE as f32
    }

    /// Mixes `other` into self starting at `at` seconds, scaled by `gain`.
    pub fn mix(&mut self, other: &Buf, at: f32, gain: f32) {
        let start = (at * RATE as f32) as usize;
        if self.0.len() < start + other.0.len() {
            self.0.resize(start + other.0.len(), 0.0);
        }
        for (i, s) in other.0.iter().enumerate() {
            self.0[start + i] += s * gain;
        }
    }

    pub fn gain(mut self, g: f32) -> Self {
        for s in &mut self.0 {
            *s *= g;
        }
        self
    }

    /// Scales so the loudest sample has magnitude `peak`.
    pub fn normalize(mut self, peak: f32) -> Self {
        let m = self.0.iter().fold(0.0f32, |a, s| a.max(s.abs()));
        if m > 1e-6 {
            for s in &mut self.0 {
                *s *= peak / m;
            }
        }
        self
    }

    /// Multiplies by an envelope function of time in seconds.
    pub fn envelope(mut self, f: impl Fn(f32) -> f32) -> Self {
        for (i, s) in self.0.iter_mut().enumerate() {
            *s *= f(i as f32 / RATE as f32);
        }
        self
    }

    /// One-pole low-pass; `cutoff` may vary over time (Hz).
    pub fn lowpass(mut self, cutoff: impl Fn(f32) -> f32) -> Self {
        let mut y = 0.0;
        for (i, s) in self.0.iter_mut().enumerate() {
            let c = cutoff(i as f32 / RATE as f32).clamp(10.0, RATE as f32 * 0.45);
            let a = 1.0 - (-TAU * c / RATE as f32).exp();
            y += a * (*s - y);
            *s = y;
        }
        self
    }

    /// One-pole high-pass.
    pub fn highpass(mut self, cutoff: f32) -> Self {
        let a = 1.0 - (-TAU * cutoff / RATE as f32).exp();
        let mut low = 0.0;
        for s in &mut self.0 {
            low += a * (*s - low);
            *s -= low;
        }
        self
    }

    /// Resonant band-pass (biquad, constant 0 dB peak); centre may vary over time.
    pub fn bandpass(mut self, centre: impl Fn(f32) -> f32, q: f32) -> Self {
        let (mut x1, mut x2, mut y1, mut y2) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
        for (i, s) in self.0.iter_mut().enumerate() {
            let f = centre(i as f32 / RATE as f32).clamp(20.0, RATE as f32 * 0.45);
            let w = TAU * f / RATE as f32;
            let alpha = w.sin() / (2.0 * q);
            let b0 = alpha;
            let b2 = -alpha;
            let a0 = 1.0 + alpha;
            let a1 = -2.0 * w.cos();
            let a2 = 1.0 - alpha;
            let x = *s;
            let y = (b0 * x + b2 * x2 - a1 * y1 - a2 * y2) / a0;
            x2 = x1;
            x1 = x;
            y2 = y1;
            y1 = y;
            *s = y;
        }
        self
    }

    /// Makes a loop seamless by cross-fading the last `fade` seconds into the start.
    pub fn make_loop(mut self, fade: f32) -> Self {
        let n = ((fade * RATE as f32) as usize).min(self.0.len() / 2);
        let len = self.0.len() - n;
        for i in 0..n {
            let t = i as f32 / n as f32;
            self.0[i] = self.0[i] * t + self.0[len + i] * (1.0 - t);
        }
        self.0.truncate(len);
        self
    }

    /// Encodes as a 16-bit mono PCM WAV file.
    pub fn to_wav(&self) -> Vec<u8> {
        let data_len = (self.0.len() * 2) as u32;
        let mut out = Vec::with_capacity(44 + data_len as usize);
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(36 + data_len).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes()); // PCM
        out.extend_from_slice(&1u16.to_le_bytes()); // mono
        out.extend_from_slice(&RATE.to_le_bytes());
        out.extend_from_slice(&(RATE * 2).to_le_bytes());
        out.extend_from_slice(&2u16.to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&data_len.to_le_bytes());
        for s in &self.0 {
            out.extend_from_slice(&((s.clamp(-1.0, 1.0) * 32_767.0) as i16).to_le_bytes());
        }
        out
    }
}

/// White noise.
pub fn noise(seconds: f32, rng: &mut Pcg32) -> Buf {
    Buf((0..(seconds * RATE as f32) as usize).map(|_| rng.next_f32() * 2.0 - 1.0).collect())
}

/// Brown-ish (integrated) noise: rumbly, good for wind, waves and fire.
pub fn brown(seconds: f32, rng: &mut Pcg32) -> Buf {
    let mut y = 0.0f32;
    Buf((0..(seconds * RATE as f32) as usize)
        .map(|_| {
            y = (y + (rng.next_f32() * 2.0 - 1.0) * 0.02) * 0.998;
            y * 12.0
        })
        .collect())
}

/// Sine with a time-varying frequency (Hz).
pub fn tone(seconds: f32, freq: impl Fn(f32) -> f32) -> Buf {
    let mut phase = 0.0f32;
    Buf((0..(seconds * RATE as f32) as usize)
        .map(|i| {
            let t = i as f32 / RATE as f32;
            phase = (phase + freq(t) / RATE as f32).fract();
            (phase * TAU).sin()
        })
        .collect())
}

/// Sawtooth with time-varying frequency (rich harmonics for creaks and growls).
pub fn saw(seconds: f32, freq: impl Fn(f32) -> f32) -> Buf {
    let mut phase = 0.0f32;
    Buf((0..(seconds * RATE as f32) as usize)
        .map(|i| {
            let t = i as f32 / RATE as f32;
            phase = (phase + freq(t) / RATE as f32).fract();
            phase * 2.0 - 1.0
        })
        .collect())
}

/// Percussive envelope: linear attack then exponential decay.
pub fn perc(attack: f32, decay: f32) -> impl Fn(f32) -> f32 {
    move |t| if t < attack { t / attack } else { (-(t - attack) / decay).exp() }
}

/// Smooth bell envelope over `len` seconds.
pub fn bell(len: f32) -> impl Fn(f32) -> f32 {
    move |t| {
        let x = (t / len).clamp(0.0, 1.0);
        (x * std::f32::consts::PI).sin().powi(2)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wav_header_is_valid() {
        let b = tone(0.1, |_| 440.0);
        let w = b.to_wav();
        assert_eq!(&w[0..4], b"RIFF");
        assert_eq!(&w[8..12], b"WAVE");
        assert_eq!(w.len(), 44 + b.len() * 2);
        assert_eq!(u32::from_le_bytes(w[24..28].try_into().unwrap()), RATE);
    }

    #[test]
    fn filters_attenuate_out_of_band_energy() {
        let mut rng = Pcg32::new(1);
        let n = noise(1.0, &mut rng);
        let energy = |b: &Buf| b.0.iter().map(|s| s * s).sum::<f32>();
        let low = n.clone().lowpass(|_| 200.0);
        assert!(energy(&low) < energy(&n) * 0.2);
        let high = n.clone().highpass(5000.0);
        assert!(energy(&high) < energy(&n) * 0.9);
        let band = n.clone().bandpass(|_| 1000.0, 4.0);
        assert!(energy(&band) < energy(&n) * 0.3);
    }

    #[test]
    fn loops_are_seamless() {
        let mut rng = Pcg32::new(2);
        let l = brown(2.0, &mut rng).make_loop(0.3);
        let first = l.0[0];
        let last = *l.0.last().unwrap();
        assert!((first - last).abs() < 0.05, "jump of {} at the loop point", (first - last).abs());
    }

    #[test]
    fn normalize_hits_target_peak() {
        let b = tone(0.2, |_| 300.0).gain(0.1).normalize(0.8);
        let peak = b.0.iter().fold(0.0f32, |a, s| a.max(s.abs()));
        assert!((peak - 0.8).abs() < 1e-3);
    }
}
