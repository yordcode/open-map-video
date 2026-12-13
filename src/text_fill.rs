//! Directional colour on foreground glyphs, before perspective and motion.
use crate::scene::map_composition_meshes;
use egui::{Color32, Painter, Pos2, Vec2, emath::Rot2, layers::ShapeIdx};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Gradient {
    enabled: bool,
    start: [u8; 4],
    end: [u8; 4],
    angle: f32,
}

impl Default for Gradient {
    fn default() -> Self {
        Self {
            enabled: true,
            start: [255; 4],
            end: [82, 157, 255, 255],
            angle: 0.,
        }
    }
}

impl Gradient {
    pub(crate) fn normalize(&mut self) {
        self.angle = if self.angle.is_finite() {
            self.angle.clamp(-180., 180.)
        } else {
            0.
        };
    }

    pub(crate) fn frame(&self, centre: Pos2, rotation: Rot2, size: Vec2) -> Option<Frame> {
        if !self.enabled || !size.is_finite() || !centre.is_finite() {
            return None;
        }
        let direction = Vec2::angled(self.angle.to_radians());
        let extent = direction.abs().dot(size).max(1.);
        Some(Frame {
            centre,
            axis: (rotation * direction) / extent,
            start: color(self.start),
            end: color(self.end),
        })
    }
}

pub(crate) struct Frame {
    centre: Pos2,
    axis: Vec2,
    start: Color32,
    end: Color32,
}

impl Frame {
    pub(crate) fn paint(&self, painter: &Painter, first: ShapeIdx) {
        map_composition_meshes(painter, first, false, |mut mesh| {
            for vertex in &mut mesh.vertices {
                let t = (0.5 + self.axis.dot(vertex.pos - self.centre)).clamp(0., 1.);
                let coverage = f32::from(vertex.color.a()) / 255.;
                vertex.color = self
                    .start
                    .lerp_to_gamma(self.end, t)
                    .gamma_multiply(coverage);
            }
            mesh
        });
    }
}

fn color([r, g, b, a]: [u8; 4]) -> Color32 {
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

const PALETTES: [(&str, [u8; 4], [u8; 4]); 10] = [
    ("Sunset", [255, 210, 106, 255], [238, 82, 95, 255]),
    ("Ocean", [112, 245, 229, 255], [61, 138, 255, 255]),
    ("Forest", [205, 240, 145, 255], [42, 161, 104, 255]),
    ("Gold", [255, 245, 191, 255], [195, 133, 50, 255]),
    ("Rose", [255, 211, 226, 255], [218, 74, 145, 255]),
    ("Lavender", [233, 218, 255, 255], [145, 103, 231, 255]),
    ("Citrus", [255, 245, 129, 255], [237, 147, 45, 255]),
    ("Ice", [245, 251, 255, 255], [130, 212, 238, 255]),
    ("Dusk", [243, 171, 154, 255], [117, 98, 202, 255]),
    ("Slate", [230, 236, 248, 255], [105, 126, 157, 255]),
];

pub(crate) fn inspector(
    ui: &mut egui::Ui,
    solid: [u8; 4],
    gradient: &mut Option<Gradient>,
) -> bool {
    let enabled = gradient.as_ref().is_some_and(|fill| fill.enabled);
    let mut use_gradient = enabled;
    if crate::inspector::named_grid(
        ui, &mut use_gradient, &[(false, "Solid"), (true, "Gradient")],
        |p, r, gradient, _, _, _, ink| {
            for k in 0..12 {
                let x = k as f32 / 12.;
                let strip = egui::Rect::from_min_max(
                    r.lerp_inside(egui::vec2(x, 0.16)),
                    r.lerp_inside(egui::vec2(x + 1. / 12., 0.84)),
                );
                p.rect_filled(strip, 0., ink.gamma_multiply(if gradient { 0.2 + 0.8 * x } else { 1. }));
            }
        },
    ) {
        if use_gradient {
            let start = [solid[0], solid[1], solid[2], 255];
            gradient.get_or_insert_with(|| Gradient { start, ..Default::default() }).enabled = true;
        } else if let Some(fill) = gradient {
            fill.enabled = false;
        }
    }
    let Some(fill) = gradient.as_mut().filter(|fill| fill.enabled) else {
        return false;
    };
    let current = PALETTES
        .iter()
        .find(|(_, start, end)| *start == fill.start && *end == fill.end)
        .map_or("Custom", |(name, _, _)| *name);
    crate::theme::labeled(ui, "Gradient palette", |ui| {
        egui::ComboBox::from_id_salt("Gradient palette")
            .selected_text(current)
            .show_ui(ui, |ui| {
                for (name, start, end) in PALETTES {
                    if ui.selectable_label(name == current, name).clicked() {
                        fill.start = start;
                        fill.end = end;
                    }
                }
            })
            .response
    });
    ui.horizontal_wrapped(|ui| {
        ui.label("Start");
        crate::theme::colour_button_srgba_unmultiplied(ui, &mut fill.start);
        ui.label("End");
        crate::theme::colour_button_srgba_unmultiplied(ui, &mut fill.end);
    });
    crate::theme::labeled(ui, "Gradient angle °", |ui| {
        ui.add(egui::Slider::new(&mut fill.angle, -180. ..=180.))
    });
    fill.normalize();
    true
}
