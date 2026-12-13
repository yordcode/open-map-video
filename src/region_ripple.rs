//! Optional styling and timing for expanding region rings.
use crate::{
    project::Region,
    region::{scale_about, stroke_path},
    scene::rgba,
};
use egui::{Painter, Pos2, Slider, Stroke, Ui};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
enum RingShape {
    #[default]
    Outline,
    Circle,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Settings {
    shape: RingShape,
    delay: f32,
    colour: Option<[u8; 4]>,
    width: f32,
    opacity: f32,
    fade: f32,
    glow: f32,
    pub(crate) offset: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            shape: RingShape::Outline,
            delay: 0.,
            colour: None,
            width: 2.5,
            opacity: 0.72,
            fade: 1.,
            glow: 0.25,
            offset: 0.,
        }
    }
}

impl Settings {
    pub(crate) fn from_delay(delay: f32) -> Self {
        Self {
            delay,
            ..Self::default()
        }
    }

    pub(crate) fn entrance(&self, seconds_per_cycle: f32) -> f32 {
        (self.delay + seconds_per_cycle - self.offset).max(0.)
    }

    pub(crate) fn normalize(&mut self) {
        let defaults = Self::default();
        for (value, lo, hi, fallback) in [
            (&mut self.delay, 0., 60., defaults.delay),
            (&mut self.width, 0.1, 32., defaults.width),
            (&mut self.opacity, 0., 1., defaults.opacity),
            (&mut self.fade, 0., 1., defaults.fade),
            (&mut self.glow, 0., 1., defaults.glow),
        ] {
            *value = if value.is_finite() {
                value.clamp(lo, hi)
            } else {
                fallback
            };
        }
        if !self.offset.is_finite() || self.offset < 0. {
            self.offset = 0.;
        }
    }

    pub(crate) fn inspector(&mut self, ui: &mut Ui, border: [u8; 4]) {
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.shape, RingShape::Outline, "Region outline");
            ui.selectable_value(&mut self.shape, RingShape::Circle, "Circle");
        });
        crate::theme::labeled(ui, "Ripple delay (s)", |ui| {
            ui.add(Slider::new(&mut self.delay, 0. ..=60.))
        });
        crate::theme::labeled(ui, "Ring width", |ui| {
            ui.add(Slider::new(&mut self.width, 0.1..=32.))
        });
        crate::theme::labeled(ui, "Ring opacity", |ui| {
            ui.add(Slider::new(&mut self.opacity, 0. ..=1.))
        });
        crate::theme::labeled(ui, "Fade as rings expand", |ui| {
            ui.add(Slider::new(&mut self.fade, 0. ..=1.))
        });
        crate::theme::labeled(ui, "Glow strength", |ui| {
            ui.add(Slider::new(&mut self.glow, 0. ..=1.))
        });
        ui.horizontal(|ui| {
            let mut colour = self.colour.unwrap_or(border);
            ui.label("Ring colour");
            if crate::theme::colour_button_srgba_unmultiplied(ui, &mut colour).changed() {
                self.colour = Some(colour);
            }
            if self.colour.is_some() && ui.button("Use border colour").clicked() {
                self.colour = None;
            }
        });
    }

    pub(crate) fn paint(&self, painter: &Painter, region: &Region, frame: Frame<'_>) {
        let age = frame.elapsed + self.offset - self.delay;
        if age < 0. || region.effect_dur <= 0. || self.opacity <= 0. || frame.alpha <= 0. {
            return;
        }
        let controls = &region.controls;
        let cycles = age * controls.ripple_speed / region.effect_dur;
        if !cycles.is_finite() {
            return;
        }
        let colour = self.colour.unwrap_or(region.border);
        let width = self.width * frame.scale;
        let radius = if self.shape == RingShape::Circle {
            frame
                .outer
                .iter()
                .map(|p| p.distance(frame.centre))
                .fold(0., f32::max)
        } else {
            0.
        };
        for index in 0..controls.ripple_count {
            let turn = cycles - index as f32 / controls.ripple_count as f32;
            if turn < 0. {
                continue;
            }
            let phase = turn.fract();
            let expansion = 1. + controls.ripple_reach * phase;
            let alpha = self.opacity * frame.alpha * (1. - self.fade * phase);
            let strokes = [
                Stroke::new(width * 3., rgba(colour, alpha * self.glow * 0.35)),
                Stroke::new(width, rgba(colour, alpha)),
            ];
            match self.shape {
                RingShape::Outline => {
                    for path in frame.paths {
                        let ring = scale_about(path, frame.centre, expansion);
                        for stroke in strokes {
                            stroke_path(painter, &ring, 1., stroke, false, frame.scale);
                        }
                    }
                }
                RingShape::Circle => {
                    for stroke in strokes.into_iter().filter(|stroke| !stroke.is_empty()) {
                        painter.circle_stroke(frame.centre, radius * expansion, stroke);
                    }
                }
            }
        }
    }
}

pub(crate) struct Frame<'a> {
    pub outer: &'a [Pos2],
    pub paths: &'a [Vec<Pos2>],
    pub centre: Pos2,
    pub elapsed: f32,
    pub scale: f32,
    pub alpha: f32,
}
