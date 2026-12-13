//! An original synthesized sound bank and sample-clock mixer for motion cues.
use super::{
    Cue, Effect,
    impact::{CONTACT, Ground},
};
use crate::{
    audio::sample_index,
    project::{AudioClip, Project},
};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    io::{BufWriter, Seek, SeekFrom, Write},
    sync::{
        Arc, LazyLock,
        atomic::{AtomicBool, Ordering},
    },
};

const RATE: u32 = 48_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Sound {
    #[default]
    Auto,
    Whoosh,
    Tap,
    Thud,
}
impl Sound {
    pub(super) const ALL: [(Self, &'static str); 4] = [
        (Self::Auto, "Match preset"),
        (Self::Whoosh, "Whoosh"),
        (Self::Tap, "Tap"),
        (Self::Thud, "Thud"),
    ];
    fn tone(self, cue: &Cue) -> Tone {
        match self {
            Self::Whoosh => Tone::Whoosh,
            Self::Tap => Tone::Tap,
            Self::Thud => Tone::Soil,
            Self::Auto => match cue.effect {
                Effect::Impact => match cue.impact.ground {
                    Ground::Concrete => Tone::Concrete,
                    Ground::Soil => Tone::Soil,
                    Ground::Metal => Tone::Metal,
                    Ground::Wood => Tone::Wood,
                },
                Effect::Fade | Effect::Zoom => Tone::Tap,
                Effect::Polarized | Effect::GlassShatter | Effect::MagicTrail => Tone::Bell,
                Effect::PopupPaper => Tone::Wood,
                Effect::MaterialSweep => Tone::Metal,
                Effect::Dimension | Effect::MagneticSnap | Effect::ColourShards => Tone::Tap,
                _ => Tone::Whoosh,
            },
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tone {
    Whoosh,
    Tap,
    Soil,
    Concrete,
    Wood,
    Metal,
    Bell,
}
impl Tone {
    fn frames(self) -> usize {
        match self {
            Self::Whoosh => 16_800,
            Self::Tap => 6_720,
            Self::Soil => 15_360,
            Self::Concrete => 17_280,
            Self::Wood => 12_000,
            Self::Metal => 24_000,
            Self::Bell => 26_400,
        }
    }
    fn synth(self) -> Vec<f32> {
        let mut rng = 0x11aef23u32;
        let mut low = 0.;
        let mut previous = 0.;
        let n = self.frames();
        (0..n)
            .map(|i| {
                let t = i as f32 / RATE as f32;
                let phase = i as f32 / n as f32;
                rng = rng.wrapping_mul(1664525).wrapping_add(1013904223);
                let white = (rng >> 8) as f32 / 8388608. - 1.;
                low += (white - low) * (0.055 + 0.18 * phase);
                let high = white - previous;
                previous = white;
                let sin = |hz: f32| (std::f32::consts::TAU * hz * t).sin();
                let env = |decay: f32| (-t * decay).exp();
                let value = match self {
                    Self::Bell => {
                        (0.47 * sin(1046.5) + 0.24 * sin(2099.) + 0.1 * sin(3131.)) * env(9.)
                    }
                    Self::Tap => (0.6 * sin(825.) + 0.21 * sin(1460.)) * env(55.),
                    Self::Whoosh => low * 2.1 * (std::f32::consts::PI * phase).sin().powi(2),
                    Self::Soil => (0.84 * sin(62.) + 0.63 * low) * env(22.),
                    Self::Concrete => {
                        0.62 * sin(91.) * env(22.) + (high * 0.27 + low * 0.8) * env(36.)
                    }
                    Self::Wood => (0.62 * sin(168.) + 0.27 * sin(379.) + 0.2 * white) * env(28.),
                    Self::Metal => {
                        (0.34 * sin(432.) + 0.26 * sin(709.) + 0.21 * sin(1236.)) * env(12.)
                            + 0.18 * high * env(100.)
                    }
                };
                value * (i as f32 / 28.).min(1.) * ((n - 1 - i) as f32 / 240.).min(1.)
            })
            .collect()
    }
}
static BANK: LazyLock<[Vec<f32>; 7]> = LazyLock::new(|| {
    [
        Tone::Whoosh,
        Tone::Tap,
        Tone::Soil,
        Tone::Concrete,
        Tone::Wood,
        Tone::Metal,
        Tone::Bell,
    ]
    .map(Tone::synth)
});

#[derive(Clone, Debug, PartialEq)]
struct Event {
    first: usize,
    end: usize,
    offset: usize,
    tone: Tone,
    gain: f32,
}
#[derive(Clone, Default, PartialEq)]
pub struct Schedule {
    events: Arc<[Event]>,
    end: usize,
}
impl Schedule {
    pub fn from_project(p: &Project) -> Self {
        let mut events = Vec::new();
        for (i, (layer, meta)) in p.layers.iter().zip(&p.meta).enumerate() {
            if meta.hidden || !super::Motion::eligible(layer) {
                continue;
            }
            let click = match layer {
                crate::project::Layer::Template { content, .. } => match content.variant {
                    crate::templates::Variant::Subscribe => content
                        .subscription()
                        .filter(|c| c.sound && c.volume > 0.)
                        .map(|c| {
                            (
                                crate::templates::subscribe::CLICK,
                                c.volume,
                                c.bell.then_some(crate::templates::subscribe::BELL),
                            )
                        }),
                    crate::templates::Variant::Website => content
                        .website
                        .as_ref()
                        .filter(|b| b.sound && b.volume > 0.)
                        .map(|b| (crate::templates::website::CLICK, b.volume, None)),
                    crate::templates::Variant::Facebook => content
                        .facebook
                        .as_ref()
                        .filter(|p| p.sound && p.volume > 0.)
                        .map(|p| (crate::templates::facebook::CLICK, p.volume, None)),
                    crate::templates::Variant::Follow => content
                        .follow
                        .as_ref()
                        .filter(|f| f.sound && f.volume > 0.)
                        .map(|f| (crate::templates::follow::CLICK, f.volume, None)),
                    _ => None,
                },
                _ => None,
            };
            if click.is_none()
                && ![meta.motion.entrance.as_ref(), meta.motion.exit.as_ref()]
                    .into_iter()
                    .flatten()
                    .any(|c| c.sound.is_some() && c.volume > 0.)
            {
                continue;
            }
            let (s, e) = crate::timeline::span(layer, p.duration);
            let clock = meta.animation_span.unwrap_or([s, e]);
            let spans = if let Some(binding) = &meta.attachment {
                crate::tracking::visible_spans(p, binding, [s, e])
            } else {
                crate::model_attachment::content_spans(p, i)
            };
            let mut append = |seconds: f32, tone: Tone, gain: f32| {
                // Preserve a ringing tail when a cut moves its onset before scene zero.
                let at = (f64::from(seconds) * RATE as f64).round() as i64;
                for &[from, to] in &spans {
                    let first = at.max(sample_index(from) as i64);
                    let end = at
                        .saturating_add(tone.frames() as i64)
                        .min(sample_index(to.min(p.duration)) as i64);
                    if end > first {
                        events.push(Event {
                            first: first as usize,
                            end: end as usize,
                            offset: (first - at) as usize,
                            tone,
                            gain,
                        });
                    }
                }
            };
            if let Some((press, volume, bell)) = click {
                append(egui::lerp(clock[0]..=clock[1], press), Tone::Tap, volume);
                if let Some(ring) = bell {
                    append(egui::lerp(clock[0]..=clock[1], ring), Tone::Bell, volume);
                }
            }
            for w in meta.motion.windows(clock).into_iter().flatten() {
                let cue = w.cue;
                let Some(sound) = cue.sound else {
                    continue;
                };
                if w.duration <= 0. || cue.volume <= 0. {
                    continue;
                }
                let tone = sound.tone(cue);
                let period = w.duration / f32::from(cue.cycles.max(1));
                let phase = if cue.effect == Effect::Impact {
                    CONTACT
                } else {
                    0.
                };
                let gain = cue.volume
                    * if cue.effect == Effect::Impact {
                        cue.impact.force.sqrt().min(1.4)
                    } else {
                        1.
                    };
                for cycle in 0..cue.cycles {
                    append(w.start + (f32::from(cycle) + phase) * period, tone, gain);
                }
            }
        }
        events.sort_by_key(|e| (e.first, e.end, e.offset, e.tone as u8));
        // Simultaneous copies of the same waveform add linearly. Render that voice once.
        events.dedup_by(|next, prev| {
            let same = next.first == prev.first
                && next.end == prev.end
                && next.offset == prev.offset
                && next.tone == prev.tone;
            if same {
                prev.gain += next.gain;
            }
            same
        });
        let end = events.iter().map(|e| e.end).max().unwrap_or(0);
        Self {
            events: events.into(),
            end,
        }
    }
    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }
    pub fn stream(&self, time: f32) -> Stream {
        Stream::new(self, sample_index(time))
    }
    /// A seekable private float WAV gives FFmpeg one extra input regardless of cue count.
    pub fn export_stem(
        &self,
        cancel: &AtomicBool,
    ) -> Result<Option<(tempfile::TempPath, AudioClip)>> {
        if self.is_empty() {
            return Ok(None);
        }
        let mut file = tempfile::Builder::new()
            .suffix(".wav")
            .tempfile()
            .context("Creating motion audio track")?;
        let bytes = u32::try_from(
            self.end
                .checked_mul(8)
                .context("Motion audio duration overflow")?,
        )?;
        let riff_size = bytes
            .checked_add(36)
            .context("Motion audio exceeds WAV size")?;
        let mut w = BufWriter::new(file.as_file_mut());
        w.write_all(b"RIFF")?;
        w.write_all(&riff_size.to_le_bytes())?;
        w.write_all(b"WAVEfmt ")?;
        w.write_all(&16u32.to_le_bytes())?;
        w.write_all(&3u16.to_le_bytes())?;
        w.write_all(&2u16.to_le_bytes())?;
        w.write_all(&RATE.to_le_bytes())?;
        w.write_all(&(RATE * 8).to_le_bytes())?;
        w.write_all(&8u16.to_le_bytes())?;
        w.write_all(&32u16.to_le_bytes())?;
        w.write_all(b"data")?;
        w.write_all(&bytes.to_le_bytes())?;
        let mut stream = Stream::new(self, 0);
        let mut buf = Vec::with_capacity(4096 * 8);
        while stream.frame < self.end {
            if cancel.load(Ordering::Relaxed) {
                return Err(crate::export::Cancelled.into());
            }
            if stream.active.is_empty()
                && let Some(next) = self.events.get(stream.next_event)
                && next.first > stream.frame
            {
                w.seek(SeekFrom::Current(((next.first - stream.frame) * 8) as i64))?;
                stream.frame = next.first;
            }
            buf.clear();
            for _ in 0..4096.min(self.end - stream.frame) {
                let sample = stream.next_frame().to_le_bytes();
                buf.extend_from_slice(&sample);
                buf.extend_from_slice(&sample);
            }
            w.write_all(&buf)?;
        }
        w.flush()?;
        drop(w);
        let path = file.into_temp_path();
        let clip = AudioClip {
            path: path.to_path_buf(),
            asset_ref: None,
            start: 0.,
            volume: 1.,
            length: self.end as f32 / RATE as f32,
            speed: 1.,
            name: "Motion sounds".into(),
            trim: 0.,
            used: 0.,
            fade_in: 0.,
            fade_out: 0.,
            track: 0,
        };
        Ok(Some((path, clip)))
    }
}

pub struct Stream {
    schedule: Schedule,
    frame: usize,
    next_event: usize,
    active: Vec<usize>,
    right: Option<f32>,
}
impl Stream {
    fn new(schedule: &Schedule, frame: usize) -> Self {
        if !schedule.is_empty() {
            LazyLock::force(&BANK);
        }
        let next_event = schedule.events.partition_point(|e| e.first < frame);
        let active = schedule.events[..next_event]
            .iter()
            .enumerate()
            .filter(|(_, e)| e.end > frame)
            .map(|(i, _)| i)
            .collect();
        Self {
            schedule: schedule.clone(),
            frame,
            next_event,
            active,
            right: None,
        }
    }
    fn next_frame(&mut self) -> f32 {
        let events = &self.schedule.events;
        self.active.retain(|&i| events[i].end > self.frame);
        while self.next_event < events.len() && events[self.next_event].first <= self.frame {
            self.active.push(self.next_event);
            self.next_event += 1;
        }
        let sample = self
            .active
            .iter()
            .map(|&i| {
                let e = &events[i];
                BANK[e.tone as usize][e.offset + (self.frame - e.first)] * e.gain
            })
            .sum();
        self.frame += 1;
        sample
    }
}
impl Iterator for Stream {
    type Item = f32;
    fn next(&mut self) -> Option<f32> {
        if let Some(right) = self.right.take() {
            return Some(right);
        }
        if self.frame >= self.schedule.end {
            return None;
        }
        let v = self.next_frame();
        self.right = Some(v);
        Some(v)
    }
}
impl rodio::Source for Stream {
    fn current_span_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> rodio::ChannelCount {
        std::num::NonZero::new(2).unwrap()
    }
    fn sample_rate(&self) -> rodio::SampleRate {
        std::num::NonZero::new(RATE).unwrap()
    }
    fn total_duration(&self) -> Option<std::time::Duration> {
        None
    }
}
