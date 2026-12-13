//! Fixed-outline centre reveal with a glow along its expanding front.
use crate::{
    anim::ease,
    project::{Region, RegionFx},
    region::{FillFrame, REVEAL_SIDES, circle_points, triangulate_with_holes},
    scene::rgba,
    surface_clip::{ClipSet, MAX_VERTICES},
};
use egui::{
    Color32, Mesh, Painter, Pos2, Shape, Slider, Ui, Vec2,
    epaint::{Vertex, WHITE_UV},
};
use serde::{Deserialize, Serialize};
use std::f32::consts::{PI, TAU};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Settings {
    glow_colour: Option<[u8; 4]>,
    glow_width: f32,
    glow_opacity: f32,
    pub(crate) offset: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            glow_colour: None,
            glow_width: 14.,
            glow_opacity: 0.6,
            offset: 0.,
        }
    }
}

pub(crate) fn active(region: &Region) -> Option<&Settings> {
    region
        .controls
        .centre_fill
        .as_ref()
        .filter(|_| region.effect == RegionFx::FillFromCentre && region.fill_clipped)
}

impl Settings {
    pub(crate) fn normalize(&mut self) {
        let defaults = Self::default();
        self.glow_width = if self.glow_width.is_finite() {
            self.glow_width.clamp(1., 160.)
        } else {
            defaults.glow_width
        };
        self.glow_opacity = if self.glow_opacity.is_finite() {
            self.glow_opacity.clamp(0., 1.)
        } else {
            defaults.glow_opacity
        };
        if !self.offset.is_finite() || self.offset < 0. {
            self.offset = 0.;
        }
    }

    pub(crate) fn entrance(&self, region: &Region) -> f32 {
        (region.controls.delay + region.effect_dur - self.offset).max(0.)
    }

    pub(crate) fn progress(&self, region: &Region, elapsed: f32) -> f32 {
        let age = elapsed + self.offset - region.controls.delay;
        if region.effect_dur <= 0. {
            return if age >= 0. { 1. } else { 0. };
        }
        ease(region.controls.ease, age / region.effect_dur)
    }

    pub(crate) fn inspector(&mut self, ui: &mut Ui, border: [u8; 4]) {
        crate::theme::labeled(ui, "Leading glow width", |ui| {
            ui.add(Slider::new(&mut self.glow_width, 1. ..=160.))
        });
        crate::theme::labeled(ui, "Leading glow opacity", |ui| {
            ui.add(Slider::new(&mut self.glow_opacity, 0. ..=1.))
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Leading glow colour");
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

    pub(crate) fn paint(
        &self,
        painter: &Painter,
        region: &Region,
        frame: FillFrame<'_>,
        centre: Pos2,
        radius: f32,
    ) {
        let alpha = self.glow_opacity * frame.alpha;
        let colour = self.glow_colour.unwrap_or(region.border);
        if radius <= 0. || frame.scale <= 0. || alpha <= 0. || colour[3] == 0 {
            return;
        }
        let inner = (radius - self.glow_width * frame.scale).max(0.);
        let outer_ring = circle_points(centre, centre + Vec2::X * radius, REVEAL_SIDES);
        let inner_ring = circle_points(centre, centre + Vec2::X * inner, REVEAL_SIDES);
        let wedges = (0..REVEAL_SIDES)
            .map(|index| {
                let next = (index + 1) % REVEAL_SIDES;
                if inner > 0. {
                    vec![
                        inner_ring[index],
                        outer_ring[index],
                        outer_ring[next],
                        inner_ring[next],
                    ]
                } else {
                    vec![centre, outer_ring[index], outer_ring[next]]
                }
            })
            .collect();
        let Some(clip) = ClipSet::new(wedges) else {
            return;
        };
        let (positions, indices) = triangulate_with_holes(frame.outer, frame.holes);
        let mesh = Mesh {
            vertices: positions
                .into_iter()
                .map(|pos| Vertex {
                    pos,
                    uv: WHITE_UV,
                    color: Color32::WHITE,
                })
                .collect(),
            indices,
            ..Default::default()
        };
        let cosine = (PI / REVEAL_SIDES as f32).cos();
        let start = inner * cosine;
        let width = (radius - inner) * cosine;
        let light = clip.clip_map(&mesh, MAX_VERTICES, |index, sample| {
            let normal = Vec2::angled(TAU * (index as f32 + 0.5) / REVEAL_SIDES as f32);
            let distance = (sample.pos - centre).dot(normal);
            let strength = ((distance - start) / width).clamp(0., 1.);
            sample.color = rgba(colour, alpha * strength);
        });
        if let Some(light) = light
            && !light.indices.is_empty()
        {
            painter.add(Shape::mesh(light));
        }
    }
}
