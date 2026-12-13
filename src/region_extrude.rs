//! Opaque raised regions and a glow following their projected faces.
use crate::{
    project::{Region, RegionFx},
    region::FillFrame,
    region_aura::{self, Geometry, Part},
};
use egui::{Painter, Pos2, Slider, Ui, Vec2};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Settings {
    pub(crate) solid_country: bool,
    glow_colour: Option<[u8; 4]>,
    glow_reach: f32,
    glow_opacity: f32,
    pub(crate) offset: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            solid_country: false,
            glow_colour: None,
            glow_reach: 25.,
            glow_opacity: 0.,
            offset: 0.,
        }
    }
}

pub(crate) fn active(region: &Region) -> Option<&Settings> {
    region
        .controls
        .extrusion
        .as_ref()
        .filter(|_| region.effect == RegionFx::Extrude)
}

impl Settings {
    pub(crate) fn normalize(&mut self) {
        self.glow_reach = if self.glow_reach.is_finite() {
            self.glow_reach.clamp(0., 180.)
        } else {
            Self::default().glow_reach
        };
        self.glow_opacity = if self.glow_opacity.is_finite() {
            self.glow_opacity.clamp(0., 1.)
        } else {
            0.
        };
        if !self.offset.is_finite() || self.offset < 0. {
            self.offset = 0.;
        }
    }

    pub(crate) fn entrance(&self, region: &Region) -> f32 {
        (region.controls.delay + region.effect_dur - self.offset).max(0.)
    }

    pub(crate) fn timeline(&self, region: &Region, elapsed: f32) -> (f32, f32) {
        let age = elapsed + self.offset - region.controls.delay;
        let progress = if region.effect_dur > 0. {
            (age / region.effect_dur).clamp(0., 1.)
        } else if age >= 0. {
            1.
        } else {
            0.
        };
        (age, progress)
    }

    pub(crate) fn inspector(&mut self, ui: &mut Ui, border: [u8; 4]) {
        ui.checkbox(&mut self.solid_country, "Solid country")
            .on_hover_text("Make the raised surface and walls opaque.");
        crate::theme::labeled(ui, "Shape glow reach", |ui| {
            ui.add(Slider::new(&mut self.glow_reach, 0. ..=180.))
        });
        crate::theme::labeled(ui, "Shape glow opacity", |ui| {
            ui.add(Slider::new(&mut self.glow_opacity, 0. ..=1.))
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Shape glow colour");
            let mut colour = self.glow_colour.unwrap_or(border);
            if crate::theme::colour_button_srgba_unmultiplied(ui, &mut colour).changed() {
                self.glow_colour = Some(colour);
            }
            if self.glow_colour.is_some() && ui.button("Use border colour").clicked() {
                self.glow_colour = None;
            }
        });
        self.normalize();
    }

    pub(crate) fn paint_glow(
        &self,
        painter: &Painter,
        region: &Region,
        frame: FillFrame<'_>,
        outlines: &[Vec<Vec<Pos2>>],
        lift: f32,
    ) {
        let alpha = self.glow_opacity * frame.alpha;
        let colour = self.glow_colour.unwrap_or(region.border);
        if alpha <= 0. || self.glow_reach <= 0. || colour[3] == 0 {
            return;
        }
        let up = Vec2::new(0., -lift);
        let raised = |path: &[Pos2]| path.iter().map(|point| *point + up).collect::<Vec<_>>();
        let top = Part {
            outer: raised(frame.outer),
            holes: frame.holes.iter().map(|hole| raised(hole)).collect(),
            outlines: outlines
                .iter()
                .map(|paths| paths.iter().map(|path| raised(path)).collect())
                .collect(),
        };
        let mut geometry = Geometry {
            parts: vec![top],
            ..Default::default()
        };
        if lift > 0. {
            for path in outlines.iter().flatten() {
                for edge in path.windows(2) {
                    let (a, b) = (edge[0], edge[1]);
                    if (a.x - b.x).abs() <= f32::EPSILON {
                        continue;
                    }
                    geometry.parts.push(Part {
                        outer: vec![a, b, b + up, a + up],
                        holes: vec![],
                        outlines: vec![vec![vec![a, b, b + up, a + up, a]]],
                    });
                }
            }
        }
        region_aura::paint_static_halo(
            painter,
            frame.rect,
            &geometry,
            colour,
            self.glow_reach,
            alpha,
        );
    }
}
