//! Piecewise-linear masks. Clipping the original vertices retains glyph and photo UVs.
use super::*;
use crate::surface_clip::ClipSet;
use egui::{Color32, Mesh, pos2};
use std::f32::consts::TAU;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ink {
    pub origin: [f32; 2],
    pub seed: u32,
    pub irregularity: f32,
    pub tint: [u8; 3],
}
impl Default for Ink {
    fn default() -> Self {
        Self {
            origin: [0.5; 2],
            seed: 3,
            irregularity: 0.7,
            tint: [46, 76, 166],
        }
    }
}
impl Ink {
    pub(super) fn normalize(&mut self) {
        self.origin = self.origin.map(|v| bounded(v, 0., 1., 0.5));
        self.irregularity = bounded(self.irregularity, 0., 1., 0.7);
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SaberMode {
    #[default]
    Auto,
    Draw,
    Loop,
    Retract,
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Saber {
    pub mode: SaberMode,
    pub angle: f32,
    pub width: f32,
    pub tint: [u8; 3],
}
impl Default for Saber {
    fn default() -> Self {
        Self {
            mode: SaberMode::Auto,
            angle: 12.,
            width: 0.09,
            tint: [32, 196, 255],
        }
    }
}
impl Saber {
    pub(super) fn normalize(&mut self) {
        self.width = bounded(self.width, 0.01, 0.30, 0.09);
        self.angle = bounded(self.angle, -180., 180., 12.);
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Hologram {
    pub lines: u8,
    pub tint: [u8; 3],
}

impl Default for Hologram {
    fn default() -> Self {
        Self {
            lines: 16,
            tint: [65, 212, 250],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Pattern {
    Ink(Ink, f32),
    Saber(Saber, f32),
    Gate(sections::Gate, f32),
    Burn(burn::Settings, f32, bool),
    Hologram(Hologram, f32),
}

const SECTORS: usize = 40;
const BURN_STRIPS: usize = 40;
enum Coordinate {
    Radial {
        origin: Pos2,
        size: Vec2,
        rays: Box<[Vec2; SECTORS]>,
    },
    Linear {
        dir: Vec2,
        min: f32,
        span: f32,
    },
    Ragged {
        origin: Pos2,
        axis: Vec2,
        span: f32,
        cross: f32,
        offsets: Box<[f32; BURN_STRIPS + 1]>,
    },
}
pub struct Field {
    coord: Coordinate,
    pattern: Pattern,
    clip: Option<ClipSet>,
    pub(super) extent: Rect,
}
fn cross(a: Vec2, b: Vec2) -> f32 {
    a.x * b.y - a.y * b.x
}
fn radial(
    cells: &mut Vec<Vec<Pos2>>,
    bounds: Rect,
    origin: Pos2,
    rays: Box<[Vec2; SECTORS]>,
    levels: &[f32],
    fill_origin: bool,
) -> Coordinate {
    if levels.last().copied().unwrap_or_default() * bounds.width().max(bounds.height()) >= 0.05 {
        for i in 0..SECTORS {
            let a = rays[i] * bounds.size();
            let b = rays[(i + 1) % SECTORS] * bounds.size();
            if fill_origin {
                cells.push(vec![origin, origin + a * levels[0], origin + b * levels[0]]);
            }
            for band in levels.windows(2) {
                let (lo, hi) = (band[0], band[1]);
                cells.push(vec![
                    origin + a * lo,
                    origin + a * hi,
                    origin + b * hi,
                    origin + b * lo,
                ]);
            }
        }
    }
    Coordinate::Radial {
        origin,
        size: bounds.size(),
        rays,
    }
}
impl Field {
    pub(super) fn new(pattern: Pattern, b: Rect) -> Self {
        // Subpixel rims at large canvas coordinates can collapse to coincident vertices.
        let pattern = match pattern {
            Pattern::Gate(mut g, t) if g.rim * t * b.width().min(b.height()) < 0.02 => {
                g.rim = 0.;
                Pattern::Gate(g, t)
            }
            value => value,
        };
        let mut cells = Vec::new();
        let coord = match pattern {
            Pattern::Hologram(settings, phase) => {
                let subdivisions = u32::from(settings.lines.clamp(4, 32)) * 2;
                let mut levels: Vec<_> = (0..=subdivisions)
                    .map(|row| row as f32 / subdivisions as f32)
                    .collect();
                levels.extend([phase - 0.12, phase, phase + 0.12].map(|y| y.clamp(0., 1.)));
                levels.sort_by(f32::total_cmp);
                levels.dedup_by(|a, other| (*a - *other).abs() * b.height() < 0.002);
                for row in levels.windows(2) {
                    let y = |value| b.top() + b.height() * value;
                    cells.push(vec![
                        pos2(b.left(), y(row[0])),
                        pos2(b.right(), y(row[0])),
                        pos2(b.right(), y(row[1])),
                        pos2(b.left(), y(row[1])),
                    ]);
                }
                Coordinate::Linear {
                    dir: Vec2::Y,
                    min: b.top(),
                    span: b.height(),
                }
            }
            Pattern::Ink(ink, t) => {
                let origin = b.min + Vec2::from(ink.origin) * b.size();
                let far = Vec2::new(
                    ink.origin[0].max(1. - ink.origin[0]),
                    ink.origin[1].max(1. - ink.origin[1]),
                )
                .length();
                let phase = (ink.seed.wrapping_mul(2654435761) as f64 * TAU as f64
                    / u32::MAX as f64) as f32;
                let rays = Box::new(std::array::from_fn(|i| {
                    let a = TAU * i as f32 / SECTORS as f32;
                    let noise = (3. * a + phase).sin() * 0.21
                        + (7. * a - 2. * phase).sin() * 0.13
                        + (11. * a + phase).sin() * 0.07;
                    Vec2::angled(a) * far * 1.006 * (1. + ink.irregularity * (1. - t) * noise)
                }));
                let front = t / 0.90;
                let levels = [front * 0.90, front * 0.95, front];
                radial(&mut cells, b, origin, rays, &levels, true)
            }
            Pattern::Gate(g, t) => {
                let origin = b.center() - g.direction.vector() * b.size() * (0.5 * (1. - t));
                let rays = Box::new(std::array::from_fn(|i| {
                    let ray = Vec2::angled(TAU * i as f32 / SECTORS as f32);
                    ray * g.radius(ray)
                }));
                let outer = t / (1. - g.rim);
                let levels = [t, outer * (1. - g.rim * 0.35), outer];
                radial(
                    &mut cells,
                    b,
                    origin,
                    rays,
                    if g.rim == 0. { &levels[..1] } else { &levels },
                    true,
                )
            }
            Pattern::Burn(s, t, exit) => {
                let bands = s.bands(t, exit);
                if let Some(axis) = s.origin.axis() {
                    let perp = axis.rot90();
                    let span = b.size().dot(axis).abs();
                    let cross = b.size().dot(perp).abs();
                    let origin = b.center() - (axis * span + perp * cross) * 0.5;
                    let offsets = Box::new(std::array::from_fn(|i| {
                        s.noise(TAU * i as f32 / BURN_STRIPS as f32)
                    }));
                    let point = |i: usize, distance: f32| {
                        origin
                            + perp * (cross * i as f32 / BURN_STRIPS as f32)
                            + axis * (span * (distance + offsets[i]))
                    };
                    for i in 0..BURN_STRIPS {
                        for &[a, z] in bands.array_windows() {
                            cells.push(vec![
                                point(i, a),
                                point(i, z),
                                point(i + 1, z),
                                point(i + 1, a),
                            ]);
                        }
                    }
                    Coordinate::Ragged {
                        origin,
                        axis,
                        span,
                        cross,
                        offsets,
                    }
                } else {
                    let (origin, radius) = if s.origin == burn::Origin::Centre {
                        (b.center(), std::f32::consts::FRAC_1_SQRT_2)
                    } else {
                        (b.min, 2.0_f32.sqrt())
                    };
                    let rays = Box::new(std::array::from_fn(|i| {
                        let a = TAU * i as f32 / SECTORS as f32;
                        Vec2::angled(a) * radius * (1. + s.noise(a))
                    }));
                    let mut levels = Vec::new();
                    let minimum = 0.02 / b.width().min(b.height()).max(0.02);
                    for level in bands {
                        if level - levels.last().copied().unwrap_or(0.) >= minimum {
                            levels.push(level);
                        }
                    }
                    radial(
                        &mut cells,
                        b,
                        origin,
                        rays,
                        &levels,
                        !exit || bands[0] <= 0.,
                    )
                }
            }
            Pattern::Saber(s, t) => {
                let dir = Vec2::angled(s.angle.to_radians());
                let perp = dir.rot90();
                let corners = [b.min, b.right_top(), b.max, b.left_bottom()];
                let range = |d: Vec2| {
                    let values = corners.map(|p| d.dot(p.to_vec2()));
                    (
                        values.into_iter().fold(f32::INFINITY, f32::min),
                        values.into_iter().fold(f32::NEG_INFINITY, f32::max),
                    )
                };
                let (min, max) = range(dir);
                let (low, high) = range(perp);
                let span = max - min;
                let edge = t * (1. + 2. * s.width) - s.width;
                let mut levels = vec![
                    0.,
                    edge - s.width,
                    edge - s.width * 0.23,
                    edge - s.width * 0.09,
                    edge,
                ];
                if s.mode == SaberMode::Loop {
                    levels.extend([edge + s.width * 0.35, 1.]);
                }
                for pair in levels.windows(2) {
                    let (lo, hi) = (pair[0].clamp(0., 1.), pair[1].clamp(0., 1.));
                    if hi <= lo {
                        continue;
                    }
                    let point = |u, v| Pos2::ZERO + dir * (min + span * u) + perp * v;
                    cells.push(vec![
                        point(lo, low),
                        point(hi, low),
                        point(hi, high),
                        point(lo, high),
                    ]);
                }
                Coordinate::Linear { dir, min, span }
            }
        };
        let extent = cells
            .iter()
            .fold(Rect::NOTHING, |r, c| r.union(Rect::from_points(c)))
            .intersect(b);
        Self {
            coord,
            pattern,
            extent,
            clip: ClipSet::new(cells),
        }
    }
    fn coordinate(&self, p: Pos2) -> f32 {
        match &self.coord {
            Coordinate::Radial { origin, size, rays } => {
                let v = (p - *origin) / *size;
                let i = ((v.angle().rem_euclid(TAU) / TAU * SECTORS as f32) as usize) % SECTORS;
                let (a, b) = (rays[i], rays[(i + 1) % SECTORS]);
                cross(v, b - a) / cross(a, b)
            }
            Coordinate::Linear { dir, min, span } => (dir.dot(p.to_vec2()) - min) / span,
            Coordinate::Ragged {
                origin,
                axis,
                span,
                cross,
                offsets,
            } => {
                let d = p - *origin;
                let v = (d.dot(axis.rot90()) / cross).clamp(0., 1.) * BURN_STRIPS as f32;
                let i = (v as usize).min(BURN_STRIPS - 1);
                let offset = egui::lerp(offsets[i]..=offsets[i + 1], v - i as f32);
                d.dot(*axis) / span - offset
            }
        }
    }
    // Coverage, tinted light, white core. All three are linear within each clipped band.
    fn weights(&self, p: Pos2) -> [f32; 3] {
        let r = self.coordinate(p);
        match self.pattern {
            Pattern::Hologram(settings, phase) => {
                let stripe = 1.
                    - (2. * (r * f32::from(settings.lines.clamp(4, 32))).rem_euclid(2.) - 1.).abs();
                let shine = (1. - (r - phase).abs() / 0.12).max(0.);
                let amount = 1. - phase;
                [
                    (phase * 4.).min(1.) * (1. - amount * (0.18 + 0.42 * (1. - stripe))),
                    amount * (0.55 + 0.30 * stripe),
                    amount * 0.15 * shine,
                ]
            }
            Pattern::Burn(s, t, exit) => {
                let d = s.front(t) - r;
                s.weights(if exit { -d } else { d })
            }
            Pattern::Gate(g, t) => {
                if g.rim == 0. {
                    return [f32::from(r <= t), 0., 0.];
                }
                let outer = t / (1. - g.rim);
                let x = ((r - t) / (outer - t)).clamp(0., 1.);
                [(1. - x) / 0.35_f32, (x / 0.65).clamp(0., 1.), 0.].map(|v| v.clamp(0., 1.))
            }
            Pattern::Ink(_, t) => {
                let x = (r / (t / 0.90) - 0.90) / 0.05;
                [(2. - x).clamp(0., 1.), x.clamp(0., 1.) * 0.85, 0.]
            }
            Pattern::Saber(s, t) => {
                let d = (t * (1. + 2. * s.width) - s.width - r) / s.width;
                let looped = s.mode == SaberMode::Loop;
                let coverage = if looped { 1. } else { (d / 0.09).clamp(0., 1.) };
                let light = if d >= 0. {
                    ((1. - d) / 0.77).clamp(0., 1.)
                } else if looped {
                    (1. + d / 0.35).clamp(0., 1.)
                } else {
                    0.
                };
                let white = if d >= 0. {
                    ((0.23 - d) / 0.14).clamp(0., 1.)
                } else {
                    light
                };
                [coverage, (light - white).max(0.), white]
            }
        }
    }
    pub fn coverage(&self, p: Pos2) -> f32 {
        self.weights(p)[0]
    }
    pub(super) fn apply(
        &mut self,
        p: &Painter,
        from: ShapeIdx,
        photos: &[photo::Textures],
    ) -> bool {
        let Some(clip) = self.clip.take() else {
            p.ctx().graphics_mut(|g| {
                let list = g.entry(p.layer_id());
                for i in from.0..list.next_idx().0 {
                    list.reset_shape(ShapeIdx(i));
                }
            });
            return false;
        };
        let tint = match self.pattern {
            Pattern::Gate(s, _) => s.tint,
            Pattern::Ink(s, _) => s.tint,
            Pattern::Saber(s, _) => s.tint,
            Pattern::Burn(s, _, _) => s.flame.tint(),
            Pattern::Hologram(s, _) => s.tint,
        };
        clip.apply_shaded(p, from, |mesh| {
            let matte = photos.iter().copied().find(|m| m.source == mesh.texture_id);
            shade_mesh(mesh, matte, |pos| (self.weights(pos), tint))
        })
    }
}

pub(super) fn shade_mesh(
    mesh: &mut Mesh,
    matte: Option<photo::Textures>,
    sample: impl Fn(Pos2) -> ([f32; 3], [u8; 3]),
) -> Option<Mesh> {
    // Solids and glyphs already use the alpha atlas. Recolor them in their
    // original primitive so overlapping shapes keep their paint order.
    if matte.is_none() {
        for v in &mut mesh.vertices {
            let ([coverage, t, w], tint) = sample(v.pos);
            let [r, g, b, a] = v.color.to_array();
            let channel = |c: u8, h: u8| {
                (coverage
                    * (f32::from(c) * (1. - t - w).max(0.)
                        + f32::from(a) * (f32::from(h) * t / 255. + w)))
                    .round() as u8
            };
            v.color = Color32::from_rgba_premultiplied(
                channel(r, tint[0]),
                channel(g, tint[1]),
                channel(b, tint[2]),
                (f32::from(a) * coverage).round() as u8,
            );
        }
        return None;
    }
    let mut overlay = mesh.clone();
    if let Some(m) = matte {
        overlay.texture_id = m.alpha.unwrap_or_default();
    }
    let mut lit = false;
    for (v, glow) in mesh.vertices.iter_mut().zip(&mut overlay.vertices) {
        let ([coverage, t, w], tint) = sample(v.pos);
        let [r, g, b, a] = v.color.to_array();
        let base = coverage * (1. - t - w).max(0.);
        v.color = Color32::from_rgba_premultiplied(
            (r as f32 * base).round() as u8,
            (g as f32 * base).round() as u8,
            (b as f32 * base).round() as u8,
            (a as f32 * coverage).round() as u8,
        );
        let [r, g, b] =
            tint.map(|c| ((c as f32 * t + 255. * w) * (a as f32 / 255.) * coverage).round() as u8);
        glow.color = Color32::from_rgba_premultiplied(r, g, b, 0);
        lit |= r > 0 || g > 0 || b > 0;
        if matte.is_some_and(|m| m.alpha.is_none()) {
            glow.uv = pos2(0., 0.);
        }
    }
    lit.then_some(overlay)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn subpixel_fronts_remain_valid_on_long_thin_layers() {
        let rect = Rect::from_min_size(pos2(2100., 480.), egui::vec2(610., 15.));
        for i in 1..150 {
            let t = (i as f32 / 150.).powi(3);
            for pattern in [
                Pattern::Ink(Ink::default(), t),
                Pattern::Saber(Saber::default(), t),
                Pattern::Gate(sections::Gate::default(), t),
                Pattern::Gate(
                    sections::Gate {
                        aperture: sections::Aperture::Diamond,
                        rim: 0.00001,
                        ..Default::default()
                    },
                    t,
                ),
                Pattern::Gate(
                    sections::Gate {
                        aperture: sections::Aperture::Box,
                        ..Default::default()
                    },
                    t,
                ),
            ] {
                let field = Field::new(pattern, rect);
                assert!(field.clip.is_some(), "{pattern:?} at {t}");
            }
        }
    }
}
