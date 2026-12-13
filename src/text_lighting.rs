//! Optional depth, outlines and tinted effects drawn behind foreground glyphs.
use crate::scene::map_composition_meshes;
use egui::{Color32, Mesh, Painter, Shape, Slider, Ui, Vec2, emath::Rot2, layers::ShapeIdx, vec2};
use serde::{Deserialize, Serialize};
use std::f32::consts::TAU;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Lighting {
    depth: f32,
    direction: f32,
    side: [u8; 4],
    outline: Option<Halo>,
    glow: Option<Halo>,
    shadow: Option<Shadow>,
}

impl Default for Lighting {
    fn default() -> Self {
        Self {
            depth: 0.,
            direction: 45.,
            side: [49, 64, 98, 255],
            outline: None,
            glow: None,
            shadow: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Halo {
    radius: f32,
    colour: [u8; 4],
}

impl Default for Halo {
    fn default() -> Self {
        Self {
            radius: 15.,
            colour: [80, 177, 255, 220],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Shadow {
    offset: [f32; 2],
    radius: f32,
    colour: [u8; 4],
}

impl Default for Shadow {
    fn default() -> Self {
        Self {
            offset: [8., 10.],
            radius: 8.,
            colour: [0, 0, 0, 185],
        }
    }
}

impl Lighting {
    /// A preset look: an optional glow and an optional drop shadow, nothing else.
    pub(crate) fn preset(glow: Option<[u8; 4]>, shadow: Option<[u8; 4]>) -> Option<Self> {
        (glow.is_some() || shadow.is_some()).then(|| Self {
            glow: glow.map(|colour| Halo {
                radius: 14.,
                colour,
            }),
            shadow: shadow.map(|colour| Shadow {
                offset: [5., 6.],
                radius: 0.,
                colour,
            }),
            ..Self::default()
        })
    }
}

fn clamp(value: &mut f32, range: std::ops::RangeInclusive<f32>, default: f32) {
    *value = if value.is_finite() {
        value.clamp(*range.start(), *range.end())
    } else {
        default
    };
}

impl Lighting {
    pub(crate) fn normalize(&mut self) {
        clamp(&mut self.depth, 0. ..=72., 0.);
        clamp(&mut self.direction, -180. ..=180., 45.);
        if let Some(outline) = &mut self.outline {
            clamp(&mut outline.radius, 0. ..=16., 3.);
        }
        if let Some(glow) = &mut self.glow {
            clamp(&mut glow.radius, 0. ..=60., 15.);
        }
        if let Some(shadow) = &mut self.shadow {
            clamp(&mut shadow.offset[0], -120. ..=120., 8.);
            clamp(&mut shadow.offset[1], -120. ..=120., 10.);
            clamp(&mut shadow.radius, 0. ..=60., 8.);
        }
    }

    pub(crate) fn replaces_default_shadow(&self) -> bool {
        self.shadow.is_some()
    }

    pub(crate) fn margin(&self) -> f32 {
        self.depth
            .max(self.outline.as_ref().map_or(0., |outline| outline.radius))
            .max(self.glow.as_ref().map_or(0., |glow| glow.radius))
            .max(self.shadow.as_ref().map_or(0., |shadow| {
                Vec2::from(shadow.offset).length() + shadow.radius
            }))
    }

    pub(crate) fn active(&self) -> bool {
        (self.depth > 0. && self.side[3] > 0)
            || self
                .outline
                .as_ref()
                .is_some_and(|effect| effect.radius > 0. && effect.colour[3] > 0)
            || self
                .glow
                .as_ref()
                .is_some_and(|effect| effect.radius > 0. && effect.colour[3] > 0)
            || self
                .shadow
                .as_ref()
                .is_some_and(|effect| effect.colour[3] > 0)
    }

    pub(crate) fn paint(
        &self,
        painter: &Painter,
        first: ShapeIdx,
        behind: ShapeIdx,
        rotation: Rot2,
        scale: f32,
    ) {
        if scale <= 0. {
            return;
        }
        const MAX_EFFECT_VERTICES: usize = 360_000;
        let mut glyphs = Mesh::default();
        let mut cannot_combine = false;
        map_composition_meshes(painter, first, false, |mesh| {
            if !cannot_combine && !mesh.indices.is_empty() {
                if glyphs.indices.is_empty() {
                    glyphs.texture_id = mesh.texture_id;
                }
                if glyphs.texture_id == mesh.texture_id
                    && glyphs.vertices.len() + mesh.vertices.len() <= MAX_EFFECT_VERTICES
                {
                    glyphs.append_ref(&mesh);
                } else {
                    cannot_combine = true;
                }
            }
            mesh
        });
        if cannot_combine || glyphs.vertices.is_empty() {
            return;
        }

        let mut passes = vec![];
        if let Some(shadow) = &self.shadow {
            let offset = rotation * vec2(shadow.offset[0], shadow.offset[1]) * scale;
            blur_passes(&mut passes, offset, shadow.radius * scale, shadow.colour);
        }
        if let Some(glow) = &self.glow
            && glow.radius > 0.
        {
            blur_passes(&mut passes, Vec2::ZERO, glow.radius * scale, glow.colour);
        }
        if self.depth > 0. && self.side[3] > 0 {
            let extent = self.depth * scale;
            let dir = rotation * Vec2::angled(self.direction.to_radians());
            let steps = (extent.ceil() as u32).clamp(1, 64);
            let tint = colour(self.side);
            for step in (1..=steps).rev() {
                passes.push((dir * (extent * step as f32 / steps as f32), tint));
            }
        }
        if let Some(outline) = &self.outline
            && outline.radius > 0.
            && outline.colour[3] > 0
        {
            let steps = (outline.radius * scale * 2.).ceil().clamp(8., 32.) as u32;
            let tint = colour(outline.colour);
            for step in 0..steps {
                let angle = TAU * step as f32 / steps as f32;
                passes.push((Vec2::angled(angle) * outline.radius * scale, tint));
            }
        }
        if passes.is_empty() {
            return;
        }
        let budget = (MAX_EFFECT_VERTICES / glyphs.vertices.len()).min(passes.len());
        let mut output = Mesh::with_texture(glyphs.texture_id);
        for index in 0..budget {
            let (offset, tint) = passes[index * passes.len() / budget];
            let start = output.vertices.len() as u32;
            output
                .indices
                .extend(glyphs.indices.iter().map(|index| start + index));
            output
                .vertices
                .extend(glyphs.vertices.iter().map(|vertex| egui::epaint::Vertex {
                    pos: vertex.pos + offset,
                    color: tint.gamma_multiply(f32::from(vertex.color.a()) / 255.),
                    ..*vertex
                }));
        }
        if !output.indices.is_empty() {
            painter.set(behind, Shape::mesh(output));
        }
    }
}

fn colour([r, g, b, a]: [u8; 4]) -> Color32 {
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

fn blur_passes(passes: &mut Vec<(Vec2, Color32)>, offset: Vec2, radius: f32, rgba: [u8; 4]) {
    if rgba[3] == 0 {
        return;
    }
    if radius <= 0.5 {
        passes.push((offset, colour(rgba)));
        return;
    }
    let samples = (radius * 1.5).ceil().clamp(8., 32.) as u32;
    let opacity = f32::from(rgba[3]) / 255.;
    let shadow = Color32::from_rgb(rgba[0], rgba[1], rgba[2]);
    for step in 0..samples {
        let distance = (step as f32 / samples as f32).sqrt();
        let falloff = 1. - 0.65 * distance;
        let alpha = (1. - (1. - 0.96 * opacity).powf(2. / samples as f32)) * falloff;
        let jitter = Vec2::angled(step as f32 * 2.399_963) * radius * distance;
        passes.push((offset + jitter, shadow.gamma_multiply(alpha)));
    }
}

pub(crate) fn inspector(ui: &mut Ui, effects: &mut Option<Lighting>, preset_has_shading: bool) {
    ui.collapsing("Depth and lighting", |ui| {
        let mut current = effects.clone().unwrap_or_default();
        crate::theme::labeled(ui, "Extrusion depth", |ui| {
            ui.add(Slider::new(&mut current.depth, 0. ..=72.))
        });
        if current.depth > 0. {
            crate::theme::labeled(ui, "Extrusion direction °", |ui| {
                ui.add(Slider::new(&mut current.direction, -180. ..=180.))
            });
            colour_edit(ui, "Side colour", &mut current.side);
        }
        if preset_has_shading {
            halo_ui(
                ui,
                "Outline",
                &mut current.outline,
                16.,
                Halo {
                    radius: 3.,
                    colour: [0, 0, 0, 255],
                },
            );
        }
        halo_ui(ui, "Neon glow", &mut current.glow, 60., Halo::default());
        let label = if preset_has_shading {
            "Extra shadow"
        } else {
            "Custom shadow"
        };
        let mut on = current.shadow.is_some();
        if ui.checkbox(&mut on, label).changed() {
            current.shadow = on.then(Shadow::default);
        }
        if let Some(shadow) = &mut current.shadow {
            crate::theme::labeled(ui, "Horizontal offset", |ui| {
                ui.add(Slider::new(&mut shadow.offset[0], -120. ..=120.))
            });
            crate::theme::labeled(ui, "Vertical offset", |ui| {
                ui.add(Slider::new(&mut shadow.offset[1], -120. ..=120.))
            });
            crate::theme::labeled(ui, "Softness", |ui| {
                ui.add(Slider::new(&mut shadow.radius, 0. ..=60.))
            });
            colour_edit(ui, "Shadow colour", &mut shadow.colour);
        }
        current.normalize();
        *effects = (current != Lighting::default()).then_some(current);
    });
}

fn halo_ui(ui: &mut Ui, label: &str, halo: &mut Option<Halo>, limit: f32, default: Halo) {
    let mut on = halo.is_some();
    if ui.checkbox(&mut on, label).changed() {
        *halo = on.then_some(default);
    }
    if let Some(halo) = halo {
        crate::theme::labeled(ui, format!("{label} reach"), |ui| {
            ui.add(Slider::new(&mut halo.radius, 0. ..=limit))
        });
        colour_edit(ui, &format!("{label} colour"), &mut halo.colour);
    }
}

fn colour_edit(ui: &mut Ui, label: &str, colour: &mut [u8; 4]) {
    ui.horizontal_wrapped(|ui| {
        ui.label(label);
        crate::theme::colour_button_srgba_unmultiplied(ui, colour);
    });
}
