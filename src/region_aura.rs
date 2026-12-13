//! Screen-space Aura sampled from the authored outline of the whole region.
use crate::region;
use crate::surface_clip::{ClipSet, Grid};
use egui::{
    Color32, Mesh, Painter, Pos2, Rect, Shape, Stroke,
    epaint::{Vertex, WHITE_UV},
};
use i_overlay::{
    core::{fill_rule::FillRule, overlay_rule::OverlayRule},
    float::single::SingleFloatOverlay,
};
use serde::{Deserialize, Serialize};

const GRID_SIDE: usize = 128;
const MAX_EDGE_REFERENCES: usize = 2_000_000;
const MAX_GLOW_VERTICES: usize = 600_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
enum Curve {
    #[default]
    Smooth,
    EaseOut,
    EaseInOut,
    Linear,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Settings {
    pub(crate) seconds: f32,
    pub(crate) delay: f32,
    reach: f32,
    colour: [u8; 4],
    brightness: f32,
    breathing: f32,
    speed: f32,
    inward: f32,
    crisp: f32,
    curve: Curve,
    #[serde(skip_serializing_if = "is_zero")]
    pub(crate) offset: f32,
}

fn is_zero(value: &f32) -> bool {
    *value == 0.
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            seconds: 0.9,
            delay: 0.,
            reach: 55.,
            colour: [245, 185, 66, 255],
            brightness: 1.,
            breathing: 0.3,
            speed: 1.,
            inward: 0.14,
            crisp: 1.,
            curve: Curve::Smooth,
            offset: 0.,
        }
    }
}

impl Settings {
    pub(crate) fn normalize(&mut self) {
        let defaults = Self::default();
        for (value, max, fallback) in [
            (&mut self.seconds, 30., defaults.seconds),
            (&mut self.delay, 60., defaults.delay),
            (&mut self.reach, 240., defaults.reach),
            (&mut self.brightness, 4., defaults.brightness),
            (&mut self.breathing, 1., defaults.breathing),
            (&mut self.speed, 10., defaults.speed),
            (&mut self.inward, 1., defaults.inward),
            (&mut self.crisp, 4., defaults.crisp),
        ] {
            *value = if value.is_finite() {
                value.clamp(0., max)
            } else {
                fallback
            };
        }
        if !self.offset.is_finite() || self.offset < 0. {
            self.offset = 0.;
        }
    }

    pub(crate) fn entrance(&self) -> f32 {
        (self.delay + self.seconds - self.offset).max(0.)
    }

    fn sample(&self, elapsed: f32) -> (f32, f32) {
        use crate::project::Ease;
        let age = elapsed + self.offset - self.delay;
        if age < 0. {
            return (0., 1.);
        }
        let x = if self.seconds == 0. {
            1.
        } else {
            (age / self.seconds).min(1.)
        };
        let fade = match self.curve {
            Curve::Smooth => x * x * (3. - 2. * x),
            Curve::EaseOut => crate::anim::ease(Ease::Out, x),
            Curve::EaseInOut => crate::anim::ease(Ease::InOut, x),
            Curve::Linear => x,
        };
        let breath =
            1. - self.breathing * (0.5 - 0.5 * (age * self.speed * std::f32::consts::TAU).cos());
        (fade * self.brightness * breath, breath)
    }

    pub(crate) fn inspector(&mut self, ui: &mut egui::Ui) {
        use egui::Slider;
        crate::theme::labeled(ui, "Fade-in time (s)", |ui| {
            ui.add(Slider::new(&mut self.seconds, 0.0..=30.))
        });
        crate::theme::labeled(ui, "Delay before glowing (s)", |ui| {
            ui.add(Slider::new(&mut self.delay, 0.0..=60.))
        });
        crate::theme::labeled(ui, "Glow reach", |ui| {
            ui.add(Slider::new(&mut self.reach, 0.0..=240.))
        });
        ui.label("Glow colour");
        crate::inspector::colour_with_swatches(
            ui,
            "aura_glow",
            &mut self.colour,
            &crate::project::SWATCHES,
        );
        crate::theme::labeled(ui, "Brightness", |ui| {
            ui.add(Slider::new(&mut self.brightness, 0.0..=4.))
        });
        crate::theme::labeled(ui, "Breathing", |ui| {
            ui.add(Slider::new(&mut self.breathing, 0.0..=1.))
        });
        crate::theme::labeled(ui, "Breathing speed", |ui| {
            ui.add(Slider::new(&mut self.speed, 0.0..=10.))
        });
        crate::theme::labeled(ui, "Inward spill", |ui| {
            ui.add(Slider::new(&mut self.inward, 0.0..=1.))
        });
        crate::theme::labeled(ui, "Crisp edge line", |ui| {
            ui.add(Slider::new(&mut self.crisp, 0.0..=4.))
        });
        if crate::inspector::advanced(ui) {
            ui.label("Fade-in easing");
            crate::inspector::named_grid(
                ui,
                &mut self.curve,
                &[
                    (Curve::Smooth, "Smooth"),
                    (Curve::EaseOut, "Fast, then easing in"),
                    (Curve::EaseInOut, "Slow at both ends"),
                    (Curve::Linear, "Constant"),
                ],
                |p, r, _, k, t, g, b| crate::inspector::ease_demo(p, r, k, t, g, b),
            );
        }
        self.normalize();
    }

    pub(crate) fn paint(&self, painter: &Painter, rect: Rect, elapsed: f32, geometry: &Geometry) {
        let (strength, breath) = self.sample(elapsed);
        let strength = strength * geometry.visibility;
        if strength <= 0. || geometry.parts.is_empty() {
            return;
        }
        let scale = rect.height() / 1080.;
        if self.reach > 0.
            && let Some(mesh) = glow(rect, self, geometry, strength, breath)
        {
            painter.add(Shape::mesh(mesh));
        }
        let line = Stroke::new(
            1.6 * scale * self.crisp,
            crate::scene::rgba(self.colour, strength),
        );
        if !line.is_empty() {
            for path in geometry
                .parts
                .iter()
                .flat_map(|part| part.outlines.iter().flatten())
            {
                region::stroke_path(painter, path, geometry.fraction, line, false, scale);
            }
        }
    }
}

pub(crate) struct Part {
    pub outer: Vec<Pos2>,
    pub holes: Vec<Vec<Pos2>>,
    pub outlines: Vec<Vec<Vec<Pos2>>>,
}

#[derive(Default)]
pub(crate) struct Geometry {
    pub parts: Vec<Part>,
    pub visibility: f32,
    pub fraction: f32,
    pub labels: Vec<(Rect, f32)>,
}

struct Edge {
    a: Pos2,
    b: Pos2,
    reach: f32,
}

impl Edge {
    fn distance_fraction(&self, p: Pos2) -> f32 {
        let v = self.b - self.a;
        let along = ((p - self.a).dot(v) / v.length_sq()).clamp(0., 1.);
        p.distance(self.a + v * along) / self.reach
    }
}

pub(crate) fn paint_static_halo(
    painter: &Painter,
    rect: Rect,
    geometry: &Geometry,
    colour: [u8; 4],
    reach: f32,
    strength: f32,
) {
    let settings = Settings {
        colour,
        reach,
        inward: 0.,
        ..Default::default()
    };
    if let Some(mesh) = glow(rect, &settings, geometry, strength, 1.)
        && !mesh.indices.is_empty()
    {
        painter.add(Shape::mesh(mesh));
    }
}

fn glow(
    rect: Rect,
    settings: &Settings,
    geometry: &Geometry,
    strength: f32,
    breath: f32,
) -> Option<Mesh> {
    let reach = settings.reach * rect.height() / 1080. * (0.75 + 0.25 * breath);
    let mut bounds = Rect::NOTHING;
    let mut edges = Vec::new();
    let mut outlines = Vec::new();
    for part in &geometry.parts {
        let area = Rect::from_points(&part.outer);
        let radius = reach.min(area.width().min(area.height()) * 0.22);
        if !radius.is_finite() || radius <= 0. {
            continue;
        }
        for pair in part
            .outlines
            .iter()
            .flatten()
            .flat_map(|path| path.windows(2))
        {
            let [a, b] = [pair[0], pair[1]];
            let influence = Rect::from_two_pos(a, b).expand(radius).intersect(rect);
            if a.distance_sq(b) > 1e-8 && influence.is_positive() {
                bounds = bounds.union(influence);
                edges.push(Edge {
                    a,
                    b,
                    reach: radius,
                });
            }
        }
        for (index, ring) in std::iter::once(&part.outer).chain(&part.holes).enumerate() {
            let mut ring = region::world(ring);
            let signed_area: f64 = ring
                .iter()
                .zip(ring.iter().cycle().skip(1))
                .map(|(a, b)| a[0] * b[1] - a[1] * b[0])
                .sum();
            if (signed_area > 0.) != (index == 0) {
                ring.reverse();
            }
            outlines.push(ring);
        }
    }
    if edges.is_empty() {
        return None;
    }
    let step = (reach / 5.)
        .max(1.)
        .max(bounds.width().max(bounds.height()) / GRID_SIDE as f32);
    let divisions = |length: f32| ((length / step).ceil() as usize).clamp(1, GRID_SIDE);
    let grid = Grid {
        bounds,
        cols: divisions(bounds.width()),
        rows: divisions(bounds.height()),
    };
    let candidates = index_edges(grid, &edges)?;
    let clip = ClipSet::grid(grid)?;
    let frame = region::world(&[
        bounds.min,
        bounds.right_top(),
        bounds.max,
        bounds.left_bottom(),
    ]);
    let mut output = Mesh::default();
    for (rule, opacity) in [
        (OverlayRule::Difference, 1.),
        (OverlayRule::Intersect, settings.inward),
    ] {
        if opacity <= 0. {
            continue;
        }
        let mut surface = Mesh::default();
        for part in frame.overlay_as::<i64>(&outlines, rule, FillRule::NonZero) {
            let mut rings = part.into_iter().map(|ring| {
                ring.into_iter()
                    .map(|[x, y]| Pos2::new(x as f32, y as f32))
                    .collect::<Vec<_>>()
            });
            if let Some(outer) = rings.next() {
                let (points, indices) =
                    region::triangulate_with_holes(&outer, &rings.collect::<Vec<_>>());
                let base = surface.vertices.len() as u32;
                surface
                    .indices
                    .extend(indices.into_iter().map(|index| base + index));
                surface
                    .vertices
                    .extend(points.into_iter().map(|pos| Vertex {
                        pos,
                        uv: WHITE_UV,
                        color: Color32::WHITE,
                    }));
            }
        }
        let mesh = clip.clip_map(
            &surface,
            MAX_GLOW_VERTICES.saturating_sub(output.vertices.len()),
            |cell, v| {
                let falloff = candidates[cell]
                    .iter()
                    .map(|&i| edges[i].distance_fraction(v.pos))
                    .fold(1., f32::min);
                v.color = crate::scene::rgba(
                    settings.colour,
                    strength * opacity * 0.68 * (1. - falloff).powi(2),
                );
            },
        )?;
        output.append(mesh);
    }
    Some(output)
}

fn index_edges(grid: Grid, edges: &[Edge]) -> Option<Vec<Vec<usize>>> {
    let mut cells = vec![vec![]; grid.cols * grid.rows];
    let mut count = 0;
    let cell_index = |value: f32, origin: f32, extent: f32, n: usize| {
        (((value - origin) / extent * n as f32).floor() as usize).min(n - 1)
    };
    for (index, edge) in edges.iter().enumerate() {
        let influence = Rect::from_two_pos(edge.a, edge.b).expand(edge.reach);
        let row_at = |y| cell_index(y, grid.bounds.top(), grid.bounds.height(), grid.rows);
        let col_at = |x| cell_index(x, grid.bounds.left(), grid.bounds.width(), grid.cols);
        for row in row_at(influence.top())..=row_at(influence.bottom()) {
            let stripe = grid.cell(row * grid.cols);
            let dy = edge.b.y - edge.a.y;
            let x_span = if dy.abs() < 1e-6 {
                [edge.a.x, edge.b.x]
            } else {
                [stripe.top() - edge.reach, stripe.bottom() + edge.reach]
                    .map(|y| edge.a.x + (edge.b.x - edge.a.x) * ((y - edge.a.y) / dy).clamp(0., 1.))
            };
            let left = col_at(x_span[0].min(x_span[1]) - edge.reach);
            let right = col_at(x_span[0].max(x_span[1]) + edge.reach);
            count += right - left + 1;
            if count > MAX_EDGE_REFERENCES {
                return None;
            }
            for col in left..=right {
                cells[row * grid.cols + col].push(index);
            }
        }
    }
    Some(cells)
}
