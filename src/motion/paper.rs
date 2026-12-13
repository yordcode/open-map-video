//! Projected paper folds and twists, with source coordinates for clipping and picking.
use super::{
    press::LensAxis,
    sections::{Facet, Piece},
    *,
};
use egui::{Color32, Mesh, Shape};
use std::f32::consts::{FRAC_PI_2, TAU};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Popup {
    pub folds: u8,
    pub depth: f32,
    pub shadow: f32,
    pub creases: bool,
}

impl Default for Popup {
    fn default() -> Self {
        Self {
            folds: 2,
            depth: 1.,
            shadow: 0.55,
            creases: true,
        }
    }
}

impl Popup {
    pub(super) fn normalize(&mut self) {
        self.folds = self.folds.clamp(1, 12);
        self.depth = bounded(self.depth, 0., 2., 1.);
        self.shadow = bounded(self.shadow, 0., 1., 0.55);
    }

    pub(super) fn pieces(self, bounds: Rect, time: f32) -> Vec<Piece> {
        let count = self.folds.max(1);
        let height = bounds.height() / f32::from(count);
        let foot = bounds.center_bottom();
        let mut pieces = Vec::new();
        let mut rise = 0.;
        let mut depth = 0.;
        for i in 0..count {
            let start = 0.58 * f32::from(i) / f32::from(count);
            let progress = ((time - start) / (1. - start)).clamp(0., 1.);
            let (flat, vertical) = ((1. - progress) * FRAC_PI_2).sin_cos();
            let row_rise = height * (0.12 + 0.88 * vertical);
            let row_depth = height * flat;
            let row = |u: f32| {
                let paper_z = depth + row_depth * u;
                let scale = (1. + 0.6 * self.depth * paper_z / bounds.height()).recip();
                let y = foot.y - (rise + row_rise * u) * scale;
                let centre = egui::pos2(foot.x + 0.16 * self.depth * paper_z * scale, y);
                let side = Vec2::X * (bounds.width() * 0.5 * scale);
                [centre - side, centre + side]
            };
            let source = |u: f32| {
                let y = foot.y - height * (f32::from(i) + u);
                [egui::pos2(bounds.left(), y), egui::pos2(bounds.right(), y)]
            };
            let light = 0.50 + vertical * 0.50;
            let crease = if self.creases { 0.30 * flat } else { 0. };
            let samples = [
                (0., light - crease),
                (0.09, light),
                (0.91, light),
                (1., light - crease),
            ];
            for pair in samples.windows(2) {
                let [(a, la), (b, lb)] = [pair[0], pair[1]];
                band(&mut pieces, source(a), source(b), row(a), row(b), [la, lb]);
            }
            rise += row_rise;
            depth += row_depth;
        }
        pieces
    }

    pub(super) fn shadow(self, bounds: Rect, time: f32) -> Option<Shape> {
        let remaining = 1. - time;
        let opacity = (125. * self.shadow * remaining.sqrt() * (time * 12.).min(1.)) as u8;
        if opacity == 0 {
            return None;
        }
        let length = bounds.height() * (0.055 + 0.52 * self.depth * remaining);
        let center = bounds.center_bottom() + egui::vec2(length * 0.35, length * 0.44);
        let radii = egui::vec2(bounds.width() * (0.42 + 0.14 * remaining), length * 0.55);
        let mut mesh = Mesh::default();
        mesh.colored_vertex(center, Color32::from_black_alpha(opacity));
        for i in 0..=24 {
            let point = center + Vec2::angled(TAU * i as f32 / 24.) * radii;
            mesh.colored_vertex(point, Color32::TRANSPARENT);
            if i > 0 {
                mesh.add_triangle(0, i, i + 1);
            }
        }
        Some(Shape::mesh(mesh))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Twist {
    pub axis: LensAxis,
    pub reverse: bool,
    pub turns: f32,
    pub shrink: f32,
    pub darkness: f32,
}

impl Default for Twist {
    fn default() -> Self {
        Self {
            axis: LensAxis::Horizontal,
            reverse: false,
            turns: 1.25,
            shrink: 0.16,
            darkness: 1.,
        }
    }
}

impl Twist {
    pub(super) fn normalize(&mut self) {
        self.turns = bounded(self.turns, 0., 3., 1.25);
        self.shrink = bounded(self.shrink, 0., 0.8, 0.16);
        self.darkness = bounded(self.darkness, 0., 1., 1.);
    }

    pub(super) fn pieces(self, bounds: Rect, time: f32) -> Vec<Piece> {
        const STEPS: usize = 48;
        let axis = match self.axis {
            LensAxis::Horizontal => Vec2::X,
            LensAxis::Vertical => Vec2::Y,
        };
        let axis = if self.reverse { -axis } else { axis };
        let normal = axis.rot90();
        let half = bounds.size().dot(normal).abs() * 0.5;
        let span = bounds.size().dot(axis).abs();
        let center = bounds.center();
        let scale = 1. - self.shrink * (1. - time);
        let source = |u: f32| {
            let at = center + axis * ((u - 0.5) * span);
            [at - normal * half, at + normal * half]
        };
        let target = |u: f32, cross: f32| {
            let at = center + axis * ((u - 0.5) * span * scale);
            [
                at - normal * (half * cross * scale),
                at + normal * (half * cross * scale),
            ]
        };
        let cross = |u: f32| {
            let local = ((time - 0.60 * u) / 0.40).clamp(0., 1.);
            (TAU * self.turns * u * (1. - local)).cos()
        };
        let light = |c: f32| 0.68 + 0.32 * c.abs() - self.darkness * 0.44 * (-c).max(0.);
        let mut pieces = Vec::new();
        for i in 0..STEPS {
            let a = i as f32 / STEPS as f32;
            let b = (i + 1) as f32 / STEPS as f32;
            let ca = cross(a);
            let cb = cross(b);
            let mut emit = |u, v, c, d| {
                band(
                    &mut pieces,
                    source(u),
                    source(v),
                    target(u, c),
                    target(v, d),
                    [light(c), light(d)],
                );
            };
            // Split at the edge-on point so a band cannot fold across itself in screen space.
            if ca * cb < 0. {
                let edge = a + (b - a) * ca / (ca - cb);
                emit(a, edge, ca, 0.);
                emit(edge, b, 0., cb);
            } else {
                emit(a, b, ca, cb);
            }
        }
        pieces
    }
}

fn band(
    pieces: &mut Vec<Piece>,
    a: [Pos2; 2],
    b: [Pos2; 2],
    c: [Pos2; 2],
    d: [Pos2; 2],
    [front, back]: [f32; 2],
) {
    for (source, target, light) in [
        ([a[0], a[1], b[0]], [c[0], c[1], d[0]], [front, front, back]),
        ([a[1], b[1], b[0]], [c[1], d[1], d[0]], [front, back, back]),
    ] {
        let x = target[1] - target[0];
        let y = target[2] - target[0];
        if (x.x * y.y - x.y * y.x).abs() > 1e-7 {
            pieces.push(Piece::Facet(Facet {
                source,
                target,
                light,
            }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paper_keeps_its_foot_fixed_and_rises_as_the_shadow_shortens() {
        let bounds = Rect::from_min_size(egui::pos2(30., 20.), egui::vec2(180., 90.));
        let paper = Popup::default();
        let mut top = bounds.bottom();
        let mut shadow = f32::INFINITY;
        for time in [0.2, 0.5, 0.85] {
            let mut next_top = bounds.bottom();
            let mut foot_count = 0;
            for piece in paper.pieces(bounds, time) {
                let Piece::Facet(facet) = piece else { panic!() };
                for (source, target) in facet.source.into_iter().zip(facet.target) {
                    next_top = next_top.min(target.y);
                    if source.y == bounds.bottom() {
                        assert_eq!(source, target);
                        foot_count += 1;
                    }
                }
            }
            assert!(foot_count > 0 && next_top < top);
            top = next_top;
            let next_shadow = paper
                .shadow(bounds, time)
                .unwrap()
                .visual_bounding_rect()
                .height();
            assert!(next_shadow < shadow);
            shadow = next_shadow;
        }
        assert!(paper.shadow(bounds, 1.).is_none());
    }

    #[test]
    fn twist_flips_some_faces_and_keeps_its_first_end_open() {
        let rect = Rect::from_min_size(egui::pos2(40., 12.), egui::vec2(180., 75.));
        let twist = Twist {
            shrink: 0.,
            ..Default::default()
        };
        let facets = |reverse| {
            Twist { reverse, ..twist }
                .pieces(rect, 0.28)
                .into_iter()
                .map(|piece| match piece {
                    Piece::Facet(facet) => facet,
                    _ => panic!(),
                })
        };
        for (reverse, edge) in [(false, rect.left()), (true, rect.right())] {
            let facets = facets(reverse).collect::<Vec<_>>();
            assert!(facets.iter().any(|f| f.light.iter().any(|l| *l < 0.62)));
            let mut edge_points = 0;
            for facet in &facets {
                for (source, target) in facet.source.into_iter().zip(facet.target) {
                    if (source.x - edge).abs() < 0.001 {
                        assert!(source.distance(target) < 0.001);
                        edge_points += 1;
                    }
                }
            }
            assert!(edge_points >= 2);
        }
    }
}
