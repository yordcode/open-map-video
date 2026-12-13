//! Directional reveals in the selected graphic's coordinate system.
use super::press::LensAxis;
use super::*;
use crate::surface_clip::ClipSet;
use std::f32::consts::FRAC_PI_2;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Direction {
    #[default]
    Right,
    Left,
    Down,
    Up,
}
impl Direction {
    pub(super) const ALL: [(Self, &'static str); 4] = [
        (Self::Right, "Left to right"),
        (Self::Left, "Right to left"),
        (Self::Down, "Top to bottom"),
        (Self::Up, "Bottom to top"),
    ];
    pub(super) fn vector(self) -> Vec2 {
        match self {
            Self::Right => Vec2::X,
            Self::Left => -Vec2::X,
            Self::Down => Vec2::Y,
            Self::Up => -Vec2::Y,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Domino {
    pub count: u8,
    pub direction: Direction,
    pub stagger: f32,
    pub depth: f32,
}
impl Default for Domino {
    fn default() -> Self {
        Self {
            count: 8,
            direction: Direction::Right,
            stagger: 0.72,
            depth: 0.55,
        }
    }
}
impl Domino {
    pub(super) fn normalize(&mut self) {
        self.count = self.count.clamp(2, 32);
        self.stagger = bounded(self.stagger, 0., 0.95, 0.72);
        self.depth = bounded(self.depth, 0., 1.5, 0.55);
    }
    pub(super) fn panels(self, r: Rect, t: f32) -> Vec<Panel> {
        let axis = self.direction.vector();
        let span = r.size().dot(axis).abs();
        let origin = r.center() - axis * (span * 0.5);
        let count = f32::from(self.count);
        let mut panels = Vec::new();
        for i in 0..self.count {
            let start = self.stagger * f32::from(i) / (count - 1.);
            let phase = ((t - start) / (1. - self.stagger)).clamp(0., 1.);
            if phase <= 0. {
                break;
            }
            let (sin, cos) = ((1. - phase) * FRAC_PI_2).sin_cos();
            if cos <= 1e-6 {
                continue;
            }
            let hinge = origin + axis * (span * f32::from(i) / count);
            let end = origin + axis * (span * f32::from(i + 1) / count);
            let mut source = r;
            if axis.x != 0. {
                source.min.x = hinge.x.min(end.x);
                source.max.x = hinge.x.max(end.x);
            } else {
                source.min.y = hinge.y.min(end.y);
                source.max.y = hinge.y.max(end.y);
            }
            if !source.is_positive() {
                continue;
            }
            panels.push(Panel {
                source,
                axis,
                hinge,
                width: cos,
                shear: sin * self.depth,
                cross: 1.,
                offset: Vec2::ZERO,
                light: 0.45 + 0.55 * cos,
            });
        }
        panels
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ribbon {
    pub axis: LensAxis,
    pub reverse: bool,
    pub waves: f32,
    pub curve: f32,
    pub distance: f32,
    pub sheen: f32,
}
impl Default for Ribbon {
    fn default() -> Self {
        Self {
            axis: LensAxis::Horizontal,
            reverse: false,
            waves: 1.6,
            curve: 0.75,
            distance: 1.,
            sheen: 0.8,
        }
    }
}
impl Ribbon {
    pub(super) fn normalize(&mut self) {
        self.waves = bounded(self.waves, 0.25, 4., 1.6);
        self.curve = bounded(self.curve, 0., 1.5, 0.75);
        self.distance = bounded(self.distance, 0., 3., 1.);
        self.sheen = bounded(self.sheen, 0., 1.5, 0.8);
    }

    pub(super) fn panels(self, r: Rect, t: f32) -> Vec<Panel> {
        const STRIPS: usize = 32;
        let axis = match self.axis {
            LensAxis::Horizontal => Vec2::X,
            LensAxis::Vertical => Vec2::Y,
        };
        let axis = if self.reverse { -axis } else { axis };
        let cross_axis = axis.rot90();
        let span = r.size().dot(axis).abs();
        let height = r.size().dot(cross_axis).abs();
        let curl = (1. - t).powi(2);
        let origin = r.center() - axis * (span * 0.5);
        let length = 1. - 0.55 * curl;
        let cross = 1. - 0.85 * curl;
        let fly = -axis * (span * curl * self.distance);
        let phase = |u: f32| std::f32::consts::TAU * (self.waves * u - 1.1 * t);
        let wave = |u| phase(u).sin() * height * 0.55 * curl * self.curve;
        (0..STRIPS)
            .map(|i| {
                let a = i as f32 / STRIPS as f32;
                let b = (i + 1) as f32 / STRIPS as f32;
                let hinge = origin + axis * (span * a);
                let end = origin + axis * (span * b);
                let mut source = r;
                if axis.x != 0. {
                    source.min.x = hinge.x.min(end.x);
                    source.max.x = hinge.x.max(end.x);
                } else {
                    source.min.y = hinge.y.min(end.y);
                    source.max.y = hinge.y.max(end.y);
                }
                Panel {
                    source,
                    axis,
                    hinge,
                    width: length,
                    cross,
                    shear: (wave(b) - wave(a)) / (span / STRIPS as f32),
                    offset: fly + cross_axis * wave(a) + axis * ((a - 0.5) * span * (length - 1.)),
                    light: (1. - curl * self.sheen * (1. - phase((a + b) * 0.5).cos()) * 0.28)
                        .max(0.2),
                }
            })
            .collect()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum WavePin {
    #[default]
    None,
    Leading,
    Trailing,
}
impl WavePin {
    pub(super) const ALL: [(Self, &'static str); 3] = [
        (Self::None, "No pin"),
        (Self::Leading, "Leading edge"),
        (Self::Trailing, "Trailing edge"),
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Wave {
    pub axis: LensAxis,
    pub amplitude: f32,
    pub wavelength: f32,
    pub speed: f32,
    pub layers: u8,
    pub pin: WavePin,
}
impl Default for Wave {
    fn default() -> Self {
        Self {
            axis: LensAxis::Horizontal,
            amplitude: 0.12,
            wavelength: 0.45,
            speed: 1.,
            layers: 2,
            pin: WavePin::None,
        }
    }
}
impl Wave {
    pub(super) fn normalize(&mut self) {
        self.amplitude = bounded(self.amplitude, 0., 0.45, 0.12);
        self.wavelength = bounded(self.wavelength, 0.18, 1.5, 0.45);
        self.speed = bounded(self.speed, 0., 3., 1.);
        self.layers = self.layers.clamp(1, 4);
    }

    pub(super) fn panels(self, r: Rect, t: f32) -> Vec<Panel> {
        let axis = match self.axis {
            LensAxis::Horizontal => Vec2::X,
            LensAxis::Vertical => Vec2::Y,
        };
        let across = axis.rot90();
        let span = r.size().dot(axis);
        let height = r.size().dot(across).abs();
        let origin = r.center() - axis * span * 0.5;
        let envelope = (1. - t).powi(2) * height * self.amplitude;
        let last = f32::from(self.layers.saturating_sub(1));
        let strips = ((1. + 0.52 * last) / self.wavelength * 10.).ceil() as usize;
        let strips = strips.clamp(24, 144);
        let wave = |u: f32| {
            let pin = match self.pin {
                WavePin::None => 1.,
                WavePin::Leading => u,
                WavePin::Trailing => 1. - u,
            };
            let mut delta = 0.;
            let mut total = 0.;
            for i in 0..self.layers {
                let i = f32::from(i);
                let weight = 1. / (1. + 1.8 * i);
                let phase = std::f32::consts::TAU
                    * (u * (1. + 0.52 * i) / self.wavelength - t * self.speed * (1. + 0.15 * i))
                    + 1.65 * i;
                delta += phase.sin() * weight;
                total += weight;
            }
            envelope * pin * (delta / total)
        };
        let cuts: Vec<_> = (0..=strips)
            .map(|i| {
                let u = i as f32 / strips as f32;
                (origin + axis * (u * span), wave(u))
            })
            .collect();
        cuts.windows(2)
            .map(|pair| {
                let [(hinge, from), (end, to)] = [pair[0], pair[1]];
                let mut source = r;
                if axis.x > 0. {
                    source.min.x = hinge.x;
                    source.max.x = end.x;
                } else {
                    source.min.y = hinge.y;
                    source.max.y = end.y;
                }
                Panel {
                    source,
                    axis,
                    hinge,
                    width: 1.,
                    cross: 1.,
                    shear: (to - from) / (end - hinge).dot(axis),
                    offset: across * from,
                    light: 1.,
                }
            })
            .collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Bend {
    pub direction: Direction,
    pub strength: f32,
}

impl Default for Bend {
    fn default() -> Self {
        Self {
            direction: Direction::Right,
            strength: 1.,
        }
    }
}

impl Bend {
    pub(super) fn normalize(&mut self) {
        self.strength = bounded(self.strength, 0., 2., 1.);
    }

    pub(super) fn bend(self, t: f32) -> f32 {
        let pulse = |start: f32, end: f32| {
            let phase = ((t - start) / (end - start)).clamp(0.0_f32, 1.);
            (phase * std::f32::consts::PI).sin().max(0.)
        };
        (pulse(0.25, 0.73) - 0.40 * pulse(0.73, 1.)) * self.strength
    }

    pub(super) fn panels(self, r: Rect, t: f32) -> Vec<Panel> {
        const STRIPS: usize = 24;
        let travel = self.direction.vector();
        let axis = travel.rot90();
        let span = r.size().dot(axis.abs());
        let length = r.size().dot(travel.abs());
        let origin = r.center() - axis * span * 0.5;
        let amount = self.bend(t) * length.min(span * 1.8) * 0.32;
        let point = |i| {
            let u = i as f32 / STRIPS as f32;
            (origin + axis * (span * u), amount * (2. * u - 1.).powi(2))
        };
        (0..STRIPS)
            .map(|i| {
                let (hinge, from) = point(i);
                let (end, to) = point(i + 1);
                let mut source = r;
                if axis.x != 0. {
                    source.min.x = hinge.x.min(end.x);
                    source.max.x = hinge.x.max(end.x);
                } else {
                    source.min.y = hinge.y.min(end.y);
                    source.max.y = hinge.y.max(end.y);
                }
                Panel {
                    source,
                    axis,
                    hinge,
                    width: 1.,
                    cross: 1.,
                    shear: (from - to) / (end - hinge).dot(axis),
                    offset: travel * from,
                    light: 1.,
                }
            })
            .collect()
    }
}

pub(super) struct Panel {
    pub(super) source: Rect,
    axis: Vec2,
    hinge: Pos2,
    width: f32,
    shear: f32,
    cross: f32,
    offset: Vec2,
    light: f32,
}
impl Panel {
    pub(super) fn project(&self, p: Pos2) -> Pos2 {
        let u = (p - self.hinge).dot(self.axis);
        let cross = self.axis.rot90();
        let v = (p - self.hinge).dot(cross);
        self.hinge
            + self.offset
            + self.axis * (u * self.width)
            + cross * (v * self.cross + u * self.shear)
    }
    pub(super) fn unproject(&self, p: Pos2) -> Pos2 {
        let delta = p - self.hinge - self.offset;
        let u = delta.dot(self.axis) / self.width;
        let cross = self.axis.rot90();
        let v = (delta.dot(cross) - u * self.shear) / self.cross;
        self.hinge + self.axis * u + cross * v
    }
    fn hit_bounds(&self, source: Rect) -> Rect {
        let r = self.source.intersect(source);
        if !r.is_positive() {
            return Rect::NOTHING;
        }
        Rect::from_points(&[r.min, r.right_top(), r.max, r.left_bottom()].map(|p| self.project(p)))
    }
}

pub(super) struct Facet {
    pub source: [Pos2; 3],
    pub target: [Pos2; 3],
    pub light: [f32; 3],
}

fn barycentric(triangle: [Pos2; 3], point: Pos2) -> Option<[f32; 3]> {
    let ab = triangle[1] - triangle[0];
    let ac = triangle[2] - triangle[0];
    let ap = point - triangle[0];
    let area = ab.x * ac.y - ab.y * ac.x;
    if area.abs() <= 1e-7 {
        return None;
    }
    let u = (ap.x * ac.y - ap.y * ac.x) / area;
    let v = (ab.x * ap.y - ab.y * ap.x) / area;
    Some([1. - u - v, u, v])
}

fn interpolate(triangle: [Pos2; 3], weights: [f32; 3]) -> Pos2 {
    triangle[0]
        + (triangle[1] - triangle[0]) * weights[1]
        + (triangle[2] - triangle[0]) * weights[2]
}

pub(super) enum Piece {
    Strip(Panel),
    Facet(Facet),
    Tile { source: Rect, target: Rect },
}
fn map_rect(source: Rect, target: Rect, p: Pos2) -> Pos2 {
    target.min + (p - source.min) / source.size() * target.size()
}

impl Piece {
    pub(super) fn polygon(&self) -> Vec<Pos2> {
        match self {
            Self::Strip(panel) => {
                let r = panel.source;
                vec![r.min, r.right_top(), r.max, r.left_bottom()]
            }
            Self::Facet(facet) => facet.source.to_vec(),
            Self::Tile { source, .. } => {
                vec![
                    source.min,
                    source.right_top(),
                    source.max,
                    source.left_bottom(),
                ]
            }
        }
    }
    pub(super) fn project(&self, p: Pos2) -> (Pos2, f32) {
        match self {
            Self::Strip(panel) => (panel.project(p), panel.light),
            Self::Facet(facet) => {
                let w = barycentric(facet.source, p).unwrap_or([1., 0., 0.]);
                let light = w.into_iter().zip(facet.light).map(|(w, l)| w * l).sum();
                (interpolate(facet.target, w), light)
            }
            Self::Tile { source, target } => (map_rect(*source, *target, p), 1.),
        }
    }
    fn project_anchor(&self, p: Pos2) -> Option<Pos2> {
        match self {
            Self::Strip(panel) => panel.source.contains(p).then(|| panel.project(p)),
            Self::Facet(facet) => {
                let w = barycentric(facet.source, p)?;
                w.iter()
                    .all(|v| *v >= -1e-5)
                    .then(|| interpolate(facet.target, w))
            }
            Self::Tile { source, target } => {
                source.contains(p).then(|| map_rect(*source, *target, p))
            }
        }
    }
    fn unproject(&self, p: Pos2) -> Option<Pos2> {
        match self {
            Self::Strip(panel) => {
                let q = panel.unproject(p);
                panel.source.contains(q).then_some(q)
            }
            Self::Facet(facet) => {
                let w = barycentric(facet.target, p)?;
                w.iter()
                    .all(|v| *v >= -1e-5)
                    .then(|| interpolate(facet.source, w))
            }
            Self::Tile { source, target } => {
                target.contains(p).then(|| map_rect(*target, *source, p))
            }
        }
    }
    fn hit_bounds(&self, source: Rect) -> Rect {
        match self {
            Self::Strip(panel) => panel.hit_bounds(source),
            Self::Facet(facet) => {
                if Rect::from_points(&facet.source)
                    .intersect(source)
                    .is_positive()
                {
                    Rect::from_points(&facet.target)
                } else {
                    Rect::NOTHING
                }
            }
            Self::Tile {
                source: tile,
                target,
            } => {
                let r = tile.intersect(source);
                if r.is_positive() {
                    Rect::from_min_max(
                        map_rect(*tile, *target, r.min),
                        map_rect(*tile, *target, r.max),
                    )
                } else {
                    Rect::NOTHING
                }
            }
        }
    }
}

pub struct Fold {
    pieces: Vec<Piece>,
    source: Rect,
    masks: Vec<HitMask>,
}
impl Fold {
    pub(super) fn contains(&self, p: Pos2) -> bool {
        self.pieces
            .iter()
            .filter_map(|piece| piece.unproject(p))
            .any(|q| self.source.contains(q) && self.masks.iter().all(|m| m.contains(q)))
    }
}
pub(super) fn apply(
    p: &Painter,
    from: ShapeIdx,
    outer: Rect,
    pieces: Vec<Piece>,
    hit: &mut Hit,
) -> bool {
    let polygons = pieces.iter().map(Piece::polygon).collect();
    let Some(clip) = ClipSet::new(polygons) else {
        return false;
    };
    if !clip.apply_mapped(p, from, outer, |i, v| {
        let (pos, light) = pieces[i].project(v.pos);
        v.pos = pos;
        // A turning panel darkens with its angle while its source alpha stays intact.
        let [r, g, b, a] = v.color.to_array();
        let [r, g, b] = [r, g, b].map(|c| (f32::from(c) * light.clamp(0., 1.)).round() as u8);
        v.color = egui::Color32::from_rgba_premultiplied(r, g, b, a);
    }) {
        return false;
    }
    update_hit(pieces, outer, hit);
    true
}

pub(super) fn update_hit(pieces: Vec<Piece>, outer: Rect, hit: &mut Hit) {
    hit.anchor = hit
        .anchor
        .and_then(|a| pieces.iter().find_map(|piece| piece.project_anchor(a)))
        .filter(|a| outer.contains(*a));
    if let Some(source) = hit.bounds {
        let b = pieces
            .iter()
            .map(|panel| panel.hit_bounds(source))
            .fold(Rect::NOTHING, Rect::union)
            .intersect(outer);
        hit.bounds = b.is_positive().then_some(b);
        let masks = std::mem::take(&mut hit.masks);
        hit.masks.push(HitMask::Fold(Fold {
            pieces,
            source,
            masks,
        }));
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Aperture {
    #[default]
    Oval,
    Diamond,
    Box,
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Gate {
    pub aperture: Aperture,
    pub direction: Direction,
    pub rim: f32,
    pub tint: [u8; 3],
}
impl Default for Gate {
    fn default() -> Self {
        Self {
            aperture: Aperture::Oval,
            direction: Direction::Right,
            rim: 0.23,
            tint: [18, 26, 40],
        }
    }
}
impl Gate {
    pub(super) fn radius(self, ray: Vec2) -> f32 {
        match self.aperture {
            Aperture::Oval => std::f32::consts::FRAC_1_SQRT_2 * 1.004,
            Aperture::Diamond => 1. / (ray.x.abs() + ray.y.abs()),
            Aperture::Box => 0.5 / ray.x.abs().max(ray.y.abs()),
        }
    }
}

#[cfg(test)]
mod page_tests {
    use super::*;

    #[test]
    fn page_corner_overlap_keeps_inverse_picking_and_the_unturned_side() {
        let bounds = Rect::from_min_size(egui::pos2(40., 35.), egui::vec2(180., 90.));
        let settings = page::Settings {
            origin: page::Origin::TopRight,
            angle: 14,
            ..Default::default()
        };
        let [front, back] = settings.planes(bounds, 0.5);
        let flat = bounds.left_bottom() + egui::vec2(8., -8.);
        let curl = bounds.right_top() + egui::vec2(-8., 8.);
        let base = front.iter().find_map(|p| p.project_anchor(flat)).unwrap();
        assert!(base.distance(flat) < 1e-3);
        let folded = back.iter().find_map(|p| p.project_anchor(curl)).unwrap();
        assert!(folded.distance(curl) > 30.);
        assert!(
            back.iter()
                .filter_map(|p| p.unproject(folded))
                .any(|q| q.distance(curl) < 1e-3)
        );
        let mut hit = Hit {
            bounds: Some(bounds),
            anchor: Some(curl),
            failed: false,
            masks: vec![],
        };
        let canvas = bounds.expand(100.);
        update_hit(front.into_iter().chain(back).collect(), canvas, &mut hit);
        assert!(hit.anchor.unwrap().distance(folded) < 1e-3);
        assert!(hit.masks.iter().all(|mask| mask.contains(folded)));
        assert!(!hit.masks.iter().all(|mask| mask.contains(curl)));
    }
}
