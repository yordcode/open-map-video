//! Deterministic rising particles within a region's visible fill.
use crate::{
    project::Region,
    region::{FillFrame, inside, whiten},
    region_particles::Appearance,
    scene::rgba,
};
use egui::{Painter, Pos2, Rect, Slider, Ui};
use serde::{Deserialize, Serialize};
use std::f32::consts::{PI, TAU};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Settings {
    #[serde(flatten)]
    pub(crate) appearance: Appearance,
    height: f32,
    sway: f32,
    brightness: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            appearance: Appearance::default(),
            height: 96.,
            sway: 8.,
            brightness: 1.,
        }
    }
}

impl Settings {
    pub(crate) fn from_delay(delay: f32) -> Self {
        Self {
            appearance: Appearance::from_delay(delay),
            ..Self::default()
        }
    }

    pub(crate) fn normalize(&mut self) {
        self.appearance.normalize();
        let defaults = Self::default();
        for (value, lower, upper, fallback) in [
            (&mut self.height, 0., 500., defaults.height),
            (&mut self.sway, 0., 240., defaults.sway),
            (&mut self.brightness, 0., 1., defaults.brightness),
        ] {
            *value = if value.is_finite() {
                value.clamp(lower, upper)
            } else {
                fallback
            };
        }
    }

    pub(crate) fn inspector(&mut self, ui: &mut Ui, border: [u8; 4]) {
        crate::theme::labeled(ui, "Rise height", |ui| {
            ui.add(Slider::new(&mut self.height, 0. ..=500.))
        });
        crate::theme::labeled(ui, "Sideways sway", |ui| {
            ui.add(Slider::new(&mut self.sway, 0. ..=240.))
        });
        crate::theme::labeled(ui, "Brightness", |ui| {
            ui.add(Slider::new(&mut self.brightness, 0. ..=1.))
        });
        self.appearance
            .inspector(ui, whiten(border, 0.5), "Use border colour");
    }

    pub(crate) fn paint(&self, painter: &Painter, region: &Region, frame: FillFrame<'_>) {
        let Some((age, fade)) = self.appearance.sample(frame.elapsed) else {
            return;
        };
        let controls = &region.controls;
        if frame.scale <= 0. || controls.mote_count == 0 {
            return;
        }
        let alpha = frame.alpha * fade * self.brightness;
        let colour = self.appearance.colour(whiten(region.border, 0.5));
        if alpha <= 0. || colour[3] == 0 {
            return;
        }
        let bounds = Rect::from_points(frame.outer);
        let height = bounds.height().min(self.height * frame.scale);
        let sway = self.sway * frame.scale;
        let edges: Vec<[Pos2; 2]> = std::iter::once(frame.outer)
            .chain(frame.holes.iter().map(Vec::as_slice))
            .flat_map(|ring| {
                ring.iter()
                    .copied()
                    .zip(ring.iter().copied().cycle().skip(1))
                    .map(|(a, b)| [a, b])
            })
            .collect();
        let feather = painter.ctx().pixels_per_point().recip();
        for index in 0..controls.mote_count {
            let noise = |channel| self.appearance.noise(index, channel);
            let movement = age * controls.mote_speed * (0.18 + 0.24 * noise(3));
            let cycle = (noise(2) + movement).rem_euclid(1.);
            let p = Pos2::new(
                bounds.left() + bounds.width() * noise(1) + sway * (TAU * (cycle + noise(4))).sin(),
                bounds.bottom() - (bounds.height() - height) * noise(5) - height * cycle,
            );
            if !frame.rect.contains(p)
                || !inside(frame.outer, p)
                || frame.holes.iter().any(|hole| inside(hole, p))
            {
                continue;
            }
            let colour = rgba(colour, alpha * (PI * cycle).sin());
            if colour == egui::Color32::TRANSPARENT {
                continue;
            }
            let radius = (1.2 + 2. * noise(6)) * frame.scale * controls.mote_size;
            // Shrink particles at the edge so they cannot spill into excluded areas.
            let clearance = crate::region_feather::distance(p, &edges) - feather;
            if clearance > 0. {
                painter.circle_filled(p, radius.min(clearance), colour);
            }
        }
    }
}
