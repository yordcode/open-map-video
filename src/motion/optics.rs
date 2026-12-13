//! Textured weave tiles and a moving radial magnifier.
use super::{
    sections::{Direction, Facet, Piece},
    *,
};
use egui::{Color32, Shape, Stroke};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Weave {
    pub threads: u8,
    pub travel: f32,
}
impl Default for Weave {
    fn default() -> Self {
        Self {
            threads: 8,
            travel: 1.,
        }
    }
}
impl Weave {
    pub(super) fn normalize(&mut self) {
        self.threads = self.threads.clamp(2, 20);
        self.travel = bounded(self.travel, 0., 2., 1.);
    }

    pub(super) fn pieces(self, r: Rect, time: f32) -> Vec<Piece> {
        let n = usize::from(self.threads.clamp(2, 20));
        let cell = r.size() / n as f32;
        let tighten = ((time - 0.62) / 0.38).clamp(0., 1.);
        let mut pieces = Vec::with_capacity(2 * n * n);
        for y in 0..n {
            for x in 0..n {
                let horizontal = (x + y) % 2 == 0;
                let (thread, axis) = if horizontal {
                    (y, Vec2::X)
                } else {
                    (x, Vec2::Y)
                };
                let reversed = thread % 2 == 1;
                // Every swatch on a thread travels together through the weave.
                let start = 0.48 * thread as f32 / n as f32 + if horizontal { 0. } else { 0.09 };
                let placed = ((time - start) / (0.65 - start)).clamp(0., 1.);
                if placed <= 0. {
                    continue;
                }
                let axis = if reversed { -axis } else { axis };
                let offset =
                    -axis * r.size().dot(axis).abs() * (0.68 * self.travel * (1. - placed).powi(2));
                let breadth = (0.48 + 0.52 * tighten) * (0.35 + 0.65 * placed);
                let source = Rect::from_min_max(
                    r.min + cell * egui::vec2(x as f32, y as f32),
                    r.min + cell * egui::vec2((x + 1) as f32, (y + 1) as f32),
                );
                let scale = if horizontal {
                    egui::vec2(1., breadth)
                } else {
                    egui::vec2(breadth, 1.)
                };
                let center = source.center();
                let light = 1. - (1. - tighten) * if horizontal { 0.06 } else { 0.24 };
                add_cell(
                    &mut pieces,
                    source,
                    |p| center + (p - center) * scale + offset,
                    light,
                );
            }
        }
        pieces
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LensPass {
    pub direction: Direction,
    pub magnification: f32,
    pub size: f32,
    pub bob: f32,
    pub rim: bool,
}
impl Default for LensPass {
    fn default() -> Self {
        Self {
            direction: Direction::Right,
            magnification: 1.9,
            size: 0.55,
            bob: 0.35,
            rim: true,
        }
    }
}
impl LensPass {
    pub(super) fn normalize(&mut self) {
        self.magnification = bounded(self.magnification, 1., 3.5, 1.9);
        self.size = bounded(self.size, 0.1, 1.2, 0.55);
        self.bob = bounded(self.bob, 0., 1., 0.35);
    }

    pub(super) fn frame(self, bounds: Rect, time: f32) -> Magnifier {
        let axis = self.direction.vector();
        let radius = (bounds.width().min(bounds.height()) * self.size).max(0.001);
        let margin = radius + 2.;
        let travel = bounds.size().dot(axis).abs() * 0.5 + margin;
        let bob = (std::f32::consts::TAU * time).sin() * self.bob * radius;
        Magnifier {
            center: bounds.center() + axis * ((2. * time - 1.) * travel) + axis.rot90() * bob,
            radius,
            strength: self.magnification - 1.,
            rim: self.rim,
        }
    }
}

pub(super) struct Magnifier {
    center: Pos2,
    radius: f32,
    strength: f32,
    rim: bool,
}
impl Magnifier {
    fn project(&self, p: Pos2) -> Pos2 {
        let offset = p - self.center;
        let distance = offset.length() / self.radius;
        let weight = (1. - distance).max(0.).powi(2);
        // At the rim both the position and its slope join the undistorted artwork.
        p + offset * (self.strength * weight)
    }

    pub(super) fn pieces(&self, bounds: Rect) -> Vec<Piece> {
        const GRID: usize = 14;
        let breaks = |min: f32, max: f32, center: f32| {
            let start = (center - self.radius).max(min);
            let end = (center + self.radius).min(max);
            let mut points = vec![min];
            if end > start {
                points.extend((0..=GRID).map(|i| start + (end - start) * i as f32 / GRID as f32));
            }
            points.push(max);
            points.dedup_by(|a, b| (*a - *b).abs() < 0.00001);
            points
        };
        let x = breaks(bounds.left(), bounds.right(), self.center.x);
        let y = breaks(bounds.top(), bounds.bottom(), self.center.y);
        let mut pieces = Vec::new();
        for yy in y.windows(2) {
            for xx in x.windows(2) {
                let r = Rect::from_min_max(egui::pos2(xx[0], yy[0]), egui::pos2(xx[1], yy[1]));
                add_cell(&mut pieces, r, |p| self.project(p), 1.);
            }
        }
        pieces
    }

    pub(super) fn overlay(&self) -> impl Iterator<Item = Shape> {
        let rim = Shape::circle_stroke(
            self.center,
            self.radius,
            Stroke::new(1.35, Color32::from_rgba_unmultiplied(148, 220, 246, 158)),
        );
        let arc = (0..=14)
            .map(|i| self.center + self.radius * Vec2::angled(-2.78 + 1.06 * i as f32 / 14.))
            .collect();
        let highlight = Shape::line(
            arc,
            Stroke::new(2.1, Color32::from_rgba_unmultiplied(235, 250, 255, 218)),
        );
        [rim, highlight].into_iter().filter(|_| self.rim)
    }
}

pub(super) fn flip_pieces(bounds: Rect, axis: super::press::LensAxis, visible: f32) -> Vec<Piece> {
    const STRIPS: usize = 8;
    let direction = match axis {
        super::press::LensAxis::Horizontal => Vec2::X,
        super::press::LensAxis::Vertical => Vec2::Y,
    };
    let cross = direction.rot90();
    let index = usize::from(axis == super::press::LensAxis::Vertical);
    let span = bounds.size()[index];
    let (sin, cos) = ((1. - visible) * std::f32::consts::FRAC_PI_2).sin_cos();
    let center = bounds.center();
    let project = |point: Pos2| {
        let offset = point - center;
        let along = offset.dot(direction);
        let perspective = 1. - 0.55 * sin * along / span;
        center + (direction * (along * cos) + cross * offset.dot(cross)) / perspective
    };
    let mut pieces = Vec::with_capacity(STRIPS * 2);
    for strip in 0..STRIPS {
        let mut source = bounds;
        source.min[index] += span * strip as f32 / STRIPS as f32;
        source.max[index] = bounds.min[index] + span * (strip + 1) as f32 / STRIPS as f32;
        add_cell(&mut pieces, source, project, 0.55 + 0.45 * cos);
    }
    pieces
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Glitch {
    pub strength: f32,
    pub bands: u8,
    pub seed: u16,
}

impl Default for Glitch {
    fn default() -> Self {
        Self {
            strength: 0.75,
            bands: 9,
            seed: 3,
        }
    }
}

impl Glitch {
    pub(super) fn normalize(&mut self) {
        self.strength = bounded(self.strength, 0., 1., Self::default().strength);
        self.bands = self.bands.clamp(2, 24);
    }

    pub(super) fn pieces(self, bounds: Rect, visible: f32) -> Vec<Piece> {
        let bands = u32::from(self.bands.clamp(2, 24));
        let phase = (visible * 12.) as u32;
        let seed = u32::from(self.seed) * 16 + phase;
        let amplitude = bounds.width() * self.strength * (1. - visible) * 0.4;
        let y = |band| bounds.top() + bounds.height() * (band as f32 / bands as f32);
        (0..bands)
            .map(|band| {
                let source = Rect::from_min_max(
                    egui::pos2(bounds.left(), y(band)),
                    egui::pos2(bounds.right(), y(band + 1)),
                );
                let jump = 2. * crate::region::rnd(band, seed) - 1.;
                Piece::Tile {
                    source,
                    target: source.translate(egui::vec2(jump * amplitude, 0.)),
                }
            })
            .collect()
    }
}

fn add_cell(pieces: &mut Vec<Piece>, source: Rect, project: impl Fn(Pos2) -> Pos2, light: f32) {
    let corners = [
        source.min,
        source.right_top(),
        source.max,
        source.left_bottom(),
    ];
    for indices in [[0, 1, 3], [1, 2, 3]] {
        let source = indices.map(|i| corners[i]);
        pieces.push(Piece::Facet(Facet {
            source,
            target: source.map(&project),
            light: [light; 3],
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn magnifier_expands_the_center_and_joins_the_identity_at_its_rim() {
        let bounds = Rect::from_min_size(egui::pos2(15., 21.), egui::vec2(160., 86.));
        for direction in [
            Direction::Right,
            Direction::Left,
            Direction::Up,
            Direction::Down,
        ] {
            let settings = LensPass {
                direction,
                magnification: 3.5,
                ..Default::default()
            };
            let early = settings.frame(bounds, 0.25);
            let later = settings.frame(bounds, 0.75);
            assert!((later.center - early.center).dot(direction.vector()) > 0.);
            let effect = settings.frame(bounds, 0.5);
            let radius = effect.radius;
            let center = effect.center;
            let inside = center + Vec2::X * radius * 0.24;
            assert!(effect.project(inside).distance(center) > inside.distance(center));
            let outside = center + Vec2::X * radius * 1.1;
            assert_eq!(effect.project(outside), outside);
            let mut previous = 0.;
            for i in 1..=100 {
                let p = center + Vec2::X * radius * (i as f32 / 100.);
                let distance = effect.project(p).distance(center);
                assert!(distance > previous);
                previous = distance;
            }
            assert!((previous - radius).abs() < 0.0001);
        }
    }

    #[test]
    fn weave_travels_in_two_directions_and_solves_to_the_source_grid() {
        let r = Rect::from_min_size(egui::pos2(30., 20.), egui::vec2(176., 80.));
        let weave = Weave::default();
        let facets = |time| {
            weave.pieces(r, time).into_iter().map(|p| match p {
                Piece::Facet(f) => f,
                _ => panic!(),
            })
        };
        let early: Vec<_> = facets(0.36).collect();
        assert!(early.len() < 2 * 8 * 8 && early.len() > 8);
        assert!(
            early
                .iter()
                .any(|f| (f.target[0].x - f.source[0].x).abs() > 10.)
        );
        assert!(
            early
                .iter()
                .any(|f| (f.target[0].y - f.source[0].y).abs() > 10.)
        );
        let complete: Vec<_> = facets(1.).collect();
        assert_eq!(complete.len(), 2 * 8 * 8);
        assert!(complete.iter().all(|f| {
            f.source
                .iter()
                .zip(f.target)
                .all(|(a, b)| a.distance(b) < 1e-4)
        }));
    }
}
