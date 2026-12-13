use super::RATE;
use std::f32::consts::{PI, TAU};

#[derive(Clone, Copy)]
pub(super) enum Voice {
    Sweep(f32, f32, f32, f32),
    Strike(f32, f32, f32, f32),
    Melody(&'static [f32], f32, f32),
    Texture(f32, f32, f32, f32),
    Pulse(f32, f32, f32),
    /// Strike times, resonance, noise level, and decay rate.
    Foley(&'static [f32], f32, f32, f32),
    /// Start and end frequencies, mechanical harmonics, and irregularity.
    Motor(f32, f32, f32, f32),
    /// Syllable times, low and high frequencies, and syllable length.
    Call(&'static [f32], f32, f32, f32),
    /// Movement rates, texture brightness, and strength of the bursts.
    Rustle(f32, f32, f32, f32),
    /// Partial frequencies, rise time, release rate, and initial pitch offset.
    Chord(&'static [f32], f32, f32, f32),
    /// Pitches, strike spacing, brightness and decay for an original mallet phrase.
    Mallet(&'static [f32], f32, f32, f32),
}

pub(super) struct Processor {
    voice: Voice,
    frames: usize,
    rng: u32,
    slow: f32,
    band: f32,
    oscillator: f32,
}

impl Processor {
    pub fn new(voice: Voice, frames: usize) -> Self {
        Self {
            voice,
            frames,
            rng: 0x851c_8fc7,
            slow: 0.,
            band: 0.,
            oscillator: 0.,
        }
    }

    pub fn sample(&mut self, index: usize) -> [i16; 2] {
        let t = index as f32 / RATE as f32;
        let phase = index as f32 / self.frames as f32;
        let sin = |hz: f32| (TAU * hz * t).sin();
        let decay = |rate: f32| (-t * rate).exp();
        self.rng = self.rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let noise = (self.rng >> 8) as f32 / 8_388_608. - 1.;
        self.slow += (noise - self.slow) * 0.012;
        self.band += (noise - self.band) * 0.14;

        let (signal, pan) = match self.voice {
            Voice::Sweep(from, to, airflow, skew) => {
                let hz = from + (to - from) * phase.powf(skew);
                self.oscillator = (self.oscillator + hz / RATE as f32).fract();
                let tone = (TAU * self.oscillator).sin();
                let envelope = (PI * phase.powf(skew)).sin().powi(2);
                let air = self.band + (noise - self.band) * 0.14;
                (
                    (tone * (1. - airflow) * 0.65 + air * airflow * 1.9) * envelope,
                    (phase - 0.5) * 0.44,
                )
            }
            Voice::Strike(hz, ring, grit, release) => {
                let body = 0.69 * sin(hz) + 0.27 * sin(hz * ring) + 0.09 * sin(hz * ring * 1.68);
                let transient = (self.band * 0.85 + noise * 0.28) * grit * decay(release * 2.4);
                (body * decay(release) + transient, -0.07)
            }
            Voice::Melody(notes, spacing, release) => {
                let mut signal = 0.;
                for (i, hz) in notes.iter().copied().enumerate() {
                    let local = t - i as f32 * spacing;
                    if local < 0. || hz <= 0. {
                        continue;
                    }
                    let part = (TAU * hz * local).sin() + (TAU * hz * 2.007 * local).sin() * 0.24;
                    signal += part * (-local * release).exp() * (local * 200.).min(1.) * 0.68;
                }
                (signal, sin(1.1) * 0.16)
            }
            Voice::Texture(body, hiss, rate, depth) => {
                let swell = (sin(rate) * 0.5 + 0.5) * depth + (1. - depth);
                let low = self.slow * 2.8 + sin(body) * 0.18;
                let air = self.band * 1.1 + (noise - self.band) * 0.06;
                (
                    (low * (1. - hiss) + air * hiss) * swell,
                    sin(rate * 0.67) * 0.26,
                )
            }
            Voice::Pulse(hz, pace, buzz) => {
                let step = (t * pace).fract();
                let wave = sin(hz) * 0.75 + sin(hz * 2.) * buzz * 0.36 + self.band * buzz * 0.55;
                let gate = (step * 28.).min(1.) * (-step * 4.4).exp();
                (wave * gate, sin(pace * 0.25) * 0.20)
            }
            Voice::Foley(hits, pitch, grit, release) => {
                let mut signal = 0.;
                for (i, onset) in hits.iter().copied().enumerate() {
                    let local = t - onset;
                    if local < 0. || local * release > 8. {
                        continue;
                    }
                    let pitch = pitch * (1. + (i % 3) as f32 * 0.06);
                    let body = (TAU * pitch * local).sin() * 0.64
                        + (TAU * pitch * 2.34 * local).sin() * 0.15;
                    let surface = (self.band + noise * 0.33) * grit * (-local * release).exp();
                    let level = [1., 0.76, 0.90, 0.64][i % 4];
                    signal += (body + surface)
                        * (-local * release).exp()
                        * (local * 950.).min(1.)
                        * level;
                }
                (signal, sin(1.7) * 0.18)
            }
            Voice::Motor(low, high, harmonics, wobble) => {
                let pitch =
                    low + (high - low) * (0.5 - 0.5 * (PI * phase).cos()) + sin(7.3) * wobble;
                self.oscillator = (self.oscillator + pitch / RATE as f32).fract();
                let phase_angle = TAU * self.oscillator;
                let mechanical = phase_angle.sin() * 0.42
                    + (phase_angle * 2.).sin() * 0.23
                    + (phase_angle * 3.).sin() * harmonics * 0.21
                    + (phase_angle * 6.).sin() * harmonics * 0.11;
                let swell = 0.64 + 0.36 * sin(4.3);
                (
                    (mechanical + self.band * 0.3 * harmonics) * swell,
                    (phase - 0.5) * 0.32,
                )
            }
            Voice::Call(starts, low, high, length) => {
                let mut signal = 0.;
                for (i, onset) in starts.iter().copied().enumerate() {
                    let p = (t - onset) / length;
                    if !(0. ..1.).contains(&p) {
                        continue;
                    }
                    let pitch_scale = 1. + (i % 3) as f32 * 0.065;
                    let slide = low * p + (high - low) * p * p * 0.5;
                    let angle = TAU * length * slide * pitch_scale + (TAU * p * 7.).sin() * 0.32;
                    let breath = angle.sin() * 0.58 + (angle * 2.).sin() * 0.08 + self.band * 0.16;
                    signal += breath * (PI * p).sin().powf(1.5);
                }
                (signal, 0.17 + sin(0.62) * 0.19)
            }
            Voice::Rustle(a, b, brightness, strength) => {
                let movement = (sin(a) * 0.58 + sin(b) * 0.42).abs().powi(3);
                let air = self.band * 1.32 + (noise - self.band) * brightness * 0.24;
                let ground = self.slow * (1. - brightness) * 4.10;
                let swell = 0.2 + movement * strength;
                ((air + ground) * swell, sin(b * 0.76) * 0.29)
            }
            Voice::Chord(notes, attack, release, bend) => {
                let signal = notes
                    .iter()
                    .copied()
                    .enumerate()
                    .map(|(i, note)| {
                        let local = (t - i as f32 * 0.024).max(0.);
                        let pitch = TAU * note * (local + bend * (1. - (-local * 7.).exp()) / 7.);
                        let envelope = (local / attack).min(1.) * (-local * release).exp();
                        (pitch.sin() + (pitch * 2.004).sin() * 0.22) * envelope
                    })
                    .sum::<f32>()
                    / notes.len() as f32;
                (signal, sin(0.88) * 0.13)
            }
            Voice::Mallet(notes, spacing, brightness, release) => {
                let mut signal = 0.;
                let mut stereo = 0.;
                for (index, hz) in notes.iter().copied().enumerate() {
                    let age = t - index as f32 * spacing;
                    if age < 0. {
                        break;
                    }
                    let phase = TAU * hz * age;
                    let body = 0.75 * phase.sin() * (-age * release).exp();
                    let upper = (0.22 * (phase * 3.98).sin() + 0.12 * (phase * 9.03).sin())
                        * (-age * release * 2.7).exp();
                    let knock = noise * 0.14 * (-age * 150.).exp();
                    let hit = (body + brightness * upper + knock) * (age * 650.).min(1.);
                    signal += hit;
                    stereo += hit.abs() * ((index as f32 / (notes.len() - 1) as f32) - 0.5);
                }
                (signal, (stereo * 0.55).clamp(-0.35, 0.35))
            }
        };
        // Brief edge ramps keep the effects free of discontinuities when inserted on a timeline.
        let fade = (index as f32 / (RATE as f32 * 0.006)).min(1.)
            * ((self.frames - 1 - index) as f32 / (RATE as f32 * 0.028)).min(1.);
        let gain = signal * 0.64 * fade;
        let gain = match self.voice {
            // Keep the original recipes byte compatible.
            Voice::Sweep(..)
            | Voice::Strike(..)
            | Voice::Melody(..)
            | Voice::Texture(..)
            | Voice::Pulse(..) => gain.clamp(-0.86, 0.86),
            _ => {
                let stereo = 1. + pan.abs();
                let peak = gain.abs() * stereo;
                let excess = (peak - 0.70).max(0.);
                let limited = peak.min(0.70) + 0.16 * excess / (0.16 + excess);
                gain.signum() * limited / stereo
            }
        };
        [
            (gain * (1. - pan) * i16::MAX as f32) as i16,
            (gain * (1. + pan) * i16::MAX as f32) as i16,
        ]
    }
}
