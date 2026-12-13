//! The optional Neon outline reveal and perimeter trail.
use crate::{
    anim::ease,
    project::{Ease, Region},
    region::{arc, world},
    scene::rgba,
};
use egui::{Painter, Pos2, Shape, Slider, Stroke, Ui};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Settings {
    delay: f32,
    seconds: f32,
    width: f32,
    ease: Ease,
    trail: bool,
    repeat: bool,
    laps: u32,
    seconds_per_lap: f32,
    trail_length: f32,
    pub(crate) offset: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            delay: 0.,
            seconds: 1.2,
            width: 3.,
            ease: Ease::InOut,
            trail: true,
            repeat: true,
            laps: 1,
            seconds_per_lap: 2.8,
            trail_length: 0.17,
            offset: 0.,
        }
    }
}

impl Settings {
    pub(crate) fn normalize(&mut self) {
        let defaults = Self::default();
        for (value, lo, hi, fallback) in [
            (&mut self.delay, 0., 60., defaults.delay),
            (&mut self.seconds, 0., 30., defaults.seconds),
            (&mut self.width, 0.1, 40., defaults.width),
            (
                &mut self.seconds_per_lap,
                0.1,
                60.,
                defaults.seconds_per_lap,
            ),
            (&mut self.trail_length, 0.01, 1., defaults.trail_length),
        ] {
            *value = if value.is_finite() {
                value.clamp(lo, hi)
            } else {
                fallback
            };
        }
        self.laps = self.laps.clamp(1, 30);
        if !self.offset.is_finite() || self.offset < 0. {
            self.offset = 0.;
        }
    }

    pub(crate) fn entrance(&self) -> f32 {
        (self.delay + self.seconds - self.offset).max(0.)
    }

    pub(crate) fn inspector(&mut self, ui: &mut Ui) {
        crate::theme::labeled(ui, "Draw delay (s)", |ui| {
            ui.add(Slider::new(&mut self.delay, 0. ..=60.))
        });
        crate::theme::labeled(ui, "Draw time (s)", |ui| {
            ui.add(Slider::new(&mut self.seconds, 0. ..=30.))
        });
        crate::theme::labeled(ui, "Neon width", |ui| {
            ui.add(Slider::new(&mut self.width, 0.1..=40.))
        });
        if crate::inspector::advanced(ui) {
            crate::theme::labeled(ui, "Draw easing", |ui| {
                egui::ComboBox::from_id_salt("Draw easing")
                    .selected_text(ease_label(self.ease))
                    .show_ui(ui, |ui| {
                        for value in [Ease::Linear, Ease::InOut, Ease::Out, Ease::Cinematic] {
                            ui.selectable_value(&mut self.ease, value, ease_label(value));
                        }
                    })
                    .response
            });
        }
        crate::inspector::named_grid(ui, &mut self.trail, &[(false, "Off"), (true, "Moving trail")], |p, r, _, k, t, g, b| crate::inspector::circle_demo(p, r, k, t, g, b));
        if self.trail {
            ui.checkbox(&mut self.repeat, "Loop trail");
            if !self.repeat {
                crate::theme::labeled(ui, "Trail laps", |ui| {
                    ui.add(Slider::new(&mut self.laps, 1..=30))
                });
            }
            crate::theme::labeled(ui, "Seconds per lap", |ui| {
                ui.add(Slider::new(&mut self.seconds_per_lap, 0.1..=60.))
            });
            crate::theme::labeled(ui, "Trail length", |ui| {
                ui.add(Slider::new(&mut self.trail_length, 0.01..=1.))
            });
        }
        self.normalize();
    }

    fn bands(&self, elapsed: f32, limit: f32) -> [Band; 3] {
        let age = elapsed + self.offset - self.delay;
        let draw = if age < 0. {
            0.
        } else if self.seconds == 0. {
            1.
        } else {
            ease(self.ease, age / self.seconds)
        };
        let extent = draw.min(limit);
        let mut bands = [Band::new(0., extent, 0.64), Band::EMPTY, Band::EMPTY];
        let turns = (age - self.seconds) / self.seconds_per_lap;
        if self.trail && turns > 0. && (self.repeat || turns < self.laps as f32) {
            let head = turns.fract();
            let tail = head - self.trail_length;
            bands[1] = Band::new(tail.max(0.), head.min(extent), 1.);
            if tail < 0. && turns >= 1. {
                bands[2] = Band::new(1. + tail, extent, 1.);
            }
        }
        bands
    }

    pub(crate) fn paint(
        &self,
        painter: &Painter,
        rings: &[Vec<Vec<Pos2>>],
        region: &Region,
        sample: Sample,
    ) {
        let bands = self.bands(sample.elapsed, sample.extent);
        if bands[0].end <= 0. || region.neon_brightness <= 0. {
            return;
        }
        let width = self.width * sample.scale;
        let colour = region.neon_color.unwrap_or(region.border);
        for ring in rings {
            let lengths = ring
                .iter()
                .map(|path| {
                    path.windows(2)
                        .map(|edge| edge[0].distance(edge[1]))
                        .sum::<f32>()
                })
                .collect::<Vec<_>>();
            let total = lengths.iter().sum::<f32>();
            if total <= 0. || !total.is_finite() {
                continue;
            }
            let mut offset = 0.;
            for (path, length) in ring.iter().zip(lengths) {
                if length <= 0. {
                    continue;
                }
                let coordinates = world(path);
                for band in bands {
                    let from = ((band.start * total - offset) / length).max(0.);
                    let to = ((band.end * total - offset) / length).min(1.);
                    if from >= to {
                        continue;
                    }
                    let segment = arc(&coordinates, f64::from(from), f64::from(to));
                    for (factor, opacity) in [(5., 0.10), (3., 0.25), (1., 0.85)] {
                        let alpha = (band.strength * opacity * region.neon_brightness).min(1.);
                        let stroke =
                            Stroke::new(width * factor, rgba(colour, alpha * sample.alpha));
                        painter.add(Shape::line(segment.clone(), stroke));
                    }
                }
                offset += length;
            }
        }
    }
}

pub(crate) struct Sample {
    pub elapsed: f32,
    pub extent: f32,
    pub scale: f32,
    pub alpha: f32,
}

#[derive(Clone, Copy)]
struct Band {
    start: f32,
    end: f32,
    strength: f32,
}
impl Band {
    const EMPTY: Self = Self::new(0., 0., 0.);
    const fn new(start: f32, end: f32, strength: f32) -> Self {
        Self {
            start,
            end,
            strength,
        }
    }
}

fn ease_label(curve: Ease) -> &'static str {
    match curve {
        Ease::Linear => "Linear",
        Ease::InOut => "Ease in/out",
        Ease::Out => "Ease out",
        Ease::Cinematic => "Cinematic",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Context, Rect, pos2, vec2};

    #[test]
    fn finite_trail_stops_and_loop_wraps() {
        let mut settings = Settings {
            seconds: 0.,
            seconds_per_lap: 1.,
            trail_length: 0.25,
            repeat: false,
            laps: 2,
            ..Default::default()
        };
        let [_, head, tail] = settings.bands(1.125, 1.);
        assert_eq!(
            (head.start, head.end, tail.start, tail.end),
            (0., 0.125, 0.875, 1.)
        );
        assert_eq!(settings.bands(2.5, 1.)[1].end, 0.);
        settings.repeat = true;
        assert_eq!(settings.bands(2.5, 1.)[1].end, 0.5);
    }

    #[test]
    fn neon_paints_authored_fragments_without_connecting_the_gap() {
        let settings = Settings {
            seconds: 0.,
            ..Default::default()
        };
        let rings = [vec![
            vec![pos2(20., 30.), pos2(50., 30.)],
            vec![pos2(80., 30.), pos2(115., 30.)],
        ]];
        let region = Region::new("Clipped".into(), vec![]);
        let context = Context::default();
        let mut output = context.run_ui(Default::default(), |ui| {
            let painter = ui.painter_at(Rect::from_min_size(Pos2::ZERO, vec2(140., 100.)));
            settings.paint(
                &painter,
                &rings,
                &region,
                Sample {
                    elapsed: 0.5,
                    extent: 1.,
                    scale: 1.,
                    alpha: 1.,
                },
            );
        });
        output.textures_delta.clear();
        let paths = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                Shape::Path(path) => Some(path),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert!(paths.len() >= 6);
        assert!(paths.iter().all(|path| {
            path.points.iter().all(|point| point.x <= 50.)
                || path.points.iter().all(|point| point.x >= 80.)
        }));
    }
}
