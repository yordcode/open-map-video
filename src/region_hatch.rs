//! Animated stripes clipped to the region, including its holes.
use crate::{
    anim::{ease, ease_label},
    project::{Ease, Region},
    region::{FillFrame, triangulate_with_holes},
    scene::rgba,
};
use egui::{Color32, Mesh, Painter, Pos2, Rect, Shape, Slider, Ui, Vec2};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
enum Mode {
    Bars,
    #[default]
    Lines,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Settings {
    mode: Mode,
    delay: f32,
    seconds: f32,
    ease: Ease,
    bar_width: f32,
    colour: Option<[u8; 4]>,
    opacity: f32,
    glow: f32,
    pub(crate) offset: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            mode: Mode::Lines,
            delay: 0.,
            seconds: 0.3,
            ease: Ease::InOut,
            bar_width: 12.,
            colour: None,
            opacity: 0.6,
            glow: 0.,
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

    pub(crate) fn entrance(&self) -> f32 {
        (self.delay + self.seconds - self.offset).max(0.)
    }

    pub(crate) fn normalize(&mut self) {
        let defaults = Self::default();
        for (value, lower, upper, fallback) in [
            (&mut self.delay, 0., 60., defaults.delay),
            (&mut self.seconds, 0., 60., defaults.seconds),
            (&mut self.bar_width, 1., 100., defaults.bar_width),
            (&mut self.opacity, 0., 1., defaults.opacity),
            (&mut self.glow, 0., 1., defaults.glow),
        ] {
            *value = if value.is_finite() {
                value.clamp(lower, upper)
            } else {
                fallback
            };
        }
        if !self.offset.is_finite() || self.offset < 0. {
            self.offset = 0.;
        }
    }

    pub(crate) fn inspector(&mut self, ui: &mut Ui, border: [u8; 4], line_width: &mut f32) {
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.mode, Mode::Lines, "Lines");
            ui.selectable_value(&mut self.mode, Mode::Bars, "Bars");
        });
        match self.mode {
            Mode::Bars => crate::theme::labeled(ui, "Bar width", |ui| {
                ui.add(Slider::new(&mut self.bar_width, 1. ..=100.))
            }),
            Mode::Lines => crate::theme::labeled(ui, "Line width", |ui| {
                ui.add(Slider::new(line_width, 0.25..=30.))
            }),
        };
        crate::theme::labeled(ui, "Hatch delay (s)", |ui| {
            ui.add(Slider::new(&mut self.delay, 0. ..=60.))
        });
        crate::theme::labeled(ui, "Hatch fade-in (s)", |ui| {
            ui.add(Slider::new(&mut self.seconds, 0. ..=60.))
        });
        if crate::inspector::advanced(ui) {
            crate::theme::labeled(ui, "Hatch easing", |ui| {
                egui::ComboBox::from_id_salt("Hatch easing")
                    .selected_text(ease_label(self.ease))
                    .show_ui(ui, |ui| {
                        for value in [Ease::Linear, Ease::InOut, Ease::Out, Ease::Cinematic] {
                            ui.selectable_value(&mut self.ease, value, ease_label(value));
                        }
                    })
                    .response
            });
        }
        crate::theme::labeled(ui, "Hatch opacity", |ui| {
            ui.add(Slider::new(&mut self.opacity, 0. ..=1.))
        });
        crate::theme::labeled(ui, "Hatch glow", |ui| {
            ui.add(Slider::new(&mut self.glow, 0. ..=1.))
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Hatch colour");
            let mut colour = self.colour.unwrap_or(border);
            if crate::theme::colour_button_srgba_unmultiplied(ui, &mut colour).changed() {
                self.colour = Some(colour);
            }
            if self.colour.is_some() && ui.button("Use border colour").clicked() {
                self.colour = None;
            }
        });
    }

    pub(crate) fn paint(&self, painter: &Painter, region: &Region, frame: FillFrame<'_>) {
        let age = frame.elapsed + self.offset - self.delay;
        if age < 0. {
            return;
        }
        let appearance = if self.seconds > 0. {
            ease(self.ease, age / self.seconds)
        } else {
            1.
        };
        let alpha = self.opacity * frame.alpha * appearance;
        let colour = self.colour.unwrap_or(region.border);
        if rgba(colour, alpha) == Color32::TRANSPARENT || frame.scale <= 0. {
            return;
        }
        let controls = &region.controls;
        let width = match self.mode {
            Mode::Bars => self.bar_width,
            Mode::Lines => controls.hatch_width,
        };
        let half = width * frame.scale * 0.5;
        let pitch = (width + controls.hatch_gap) * frame.scale;
        let travel =
            (age * controls.hatch_speed).rem_euclid(width + controls.hatch_gap) * frame.scale;
        let normal = Vec2::angled(controls.hatch_angle.to_radians()).rot90();
        let distance = |point: Pos2| normal.dot(point - frame.rect.min);
        let pixel = painter.ctx().pixels_per_point().recip();
        let visible = frame.rect.expand(half + 5. * frame.scale + pixel);
        let (low, high) = bounds(
            [
                visible.left_top(),
                visible.right_top(),
                visible.right_bottom(),
                visible.left_bottom(),
            ]
            .map(distance),
        );
        let (vertices, indices) = triangulate_with_holes(frame.outer, frame.holes);
        let distances: Vec<_> = vertices.iter().copied().map(distance).collect();
        // A one-pixel coverage ramp keeps narrow lines visible at preview scale.
        let inner = (half - 0.5 * pixel).abs();
        let outer = half + 0.5 * pixel;
        let core = rgba(colour, alpha * (2. * half / pixel).min(1.));
        let clear = Color32::TRANSPARENT;
        let wide_glow = rgba(colour, alpha * self.glow * 0.18);
        let near_glow = rgba(colour, alpha * self.glow * 0.32);
        let wide = half + 5. * frame.scale;
        let near = half + 2.5 * frame.scale;
        let bands = [
            (-wide, wide, wide_glow, wide_glow),
            (-near, near, near_glow, near_glow),
            (-outer, -inner, clear, core),
            (-inner, inner, core, core),
            (inner, outer, core, clear),
        ];
        let mut meshes = std::array::from_fn::<Mesh, 5, _>(|_| Mesh::default());
        for triangle in indices.as_chunks::<3>().0 {
            let points = triangle.map(|index| vertices[index as usize]);
            if !Rect::from_points(&points).intersects(visible) {
                continue;
            }
            let projected = triangle.map(|index| distances[index as usize]);
            let (min, max) = bounds(projected);
            let samples = std::array::from_fn::<_, 3, _>(|i| Sample {
                position: points[i],
                distance: projected[i],
            });
            for (mesh, (from, to, from_colour, to_colour)) in meshes.iter_mut().zip(bands) {
                if to <= from || (from_colour == clear && to_colour == clear) {
                    continue;
                }
                let first = ((min.max(low) - travel - to) / pitch).ceil() as i32;
                let last = ((max.min(high) - travel - from) / pitch).floor() as i32;
                for index in first..=last {
                    if mesh.vertices.len() + 5 > crate::surface_clip::MAX_VERTICES {
                        break;
                    }
                    let centre = index as f32 * pitch + travel;
                    let lower = centre + from;
                    let upper = centre + to;
                    let mut above = [Sample::default(); 5];
                    let mut strip = [Sample::default(); 5];
                    let count = clip(&samples, lower, 1., &mut above);
                    let count = clip(&above[..count], upper, -1., &mut strip);
                    if count >= 3 {
                        let start = mesh.vertices.len() as u32;
                        for sample in &strip[..count] {
                            let fraction = ((sample.distance - lower) / (to - from)).clamp(0., 1.);
                            let colour = from_colour.lerp_to_gamma(to_colour, fraction);
                            mesh.colored_vertex(sample.position, colour);
                        }
                        for index in 1..count as u32 - 1 {
                            mesh.add_triangle(start, start + index, start + index + 1);
                        }
                    }
                }
            }
        }
        for mesh in meshes {
            if !mesh.indices.is_empty() {
                painter.add(Shape::mesh(mesh));
            }
        }
    }
}

fn bounds<const N: usize>(values: [f32; N]) -> (f32, f32) {
    values
        .into_iter()
        .fold((f32::INFINITY, f32::NEG_INFINITY), |(low, high), value| {
            (low.min(value), high.max(value))
        })
}

#[derive(Clone, Copy, Default)]
struct Sample {
    position: Pos2,
    distance: f32,
}

// Clip a convex polygon against one side of a stripe. Each cut adds at most one vertex.
fn clip(input: &[Sample], edge: f32, sign: f32, output: &mut [Sample; 5]) -> usize {
    let mut count = 0;
    for (&a, &b) in input.iter().zip(input.iter().cycle().skip(1)) {
        let (da, db) = (sign * (a.distance - edge), sign * (b.distance - edge));
        if da >= 0. {
            output[count] = a;
            count += 1;
        }
        if (da > 0. && db < 0.) || (da < 0. && db > 0.) {
            output[count] = Sample {
                position: a.position.lerp(b.position, da / (da - db)),
                distance: edge,
            };
            count += 1;
        }
    }
    count
}
