//! Procedural surface wear in the artwork's original coordinate system.
use super::{snap::noise, *};
use crate::surface_clip::{ClipSet, Grid, project_stack};
use egui::{Color32, Mesh, TextureId, epaint::WHITE_UV};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Material {
    #[default]
    Stone,
    Metal,
    Wood,
    Paint,
}
impl Material {
    pub(super) const ALL: [(Self, &'static str); 4] = [
        (Self::Stone, "Concrete / stone"),
        (Self::Metal, "Metal"),
        (Self::Wood, "Wood"),
        (Self::Paint, "Paint / text / logo"),
    ];
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Origin {
    #[default]
    Base,
    Edges,
    Top,
    Even,
}
impl Origin {
    pub(super) const ALL: [(Self, &'static str); 4] = [
        (Self::Base, "The base (damp rising)"),
        (Self::Edges, "Edges and joints"),
        (Self::Top, "The top down"),
        (Self::Even, "Evenly spread"),
    ];
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Moss {
    #[default]
    Natural,
    Deep,
    Yellow,
    Brown,
    Teal,
}
impl Moss {
    pub(super) const ALL: [(Self, &'static str); 5] = [
        (Self::Natural, "Natural (mixed tones)"),
        (Self::Deep, "Deep green"),
        (Self::Yellow, "Yellow-green"),
        (Self::Brown, "Mossy brown"),
        (Self::Teal, "Teal"),
    ];
    fn tint(self, mix: f32) -> [f32; 3] {
        let rgb = match self {
            Self::Natural => [56. + 72. * mix, 84. + 61. * mix, 42. + 24. * mix],
            Self::Deep => [40., 102., 56.],
            Self::Yellow => [135., 155., 50.],
            Self::Brown => [114., 93., 54.],
            Self::Teal => [37., 125., 123.],
        };
        rgb.map(|v| v / 255.)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub material: Material,
    pub origin: Origin,
    pub palette: Moss,
    pub level: f32,
    pub moss: f32,
    pub damp: f32,
    pub fade: f32,
    pub cracks: f32,
    pub flakes: f32,
    pub rust: f32,
    pub crumbs: bool,
    pub crack_width: f32,
    pub crack_depth: f32,
    pub detail: f32,
    pub seed: u16,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            material: Material::Stone,
            origin: Origin::Base,
            palette: Moss::Natural,
            level: 0.7,
            moss: 1.,
            damp: 1.,
            fade: 1.,
            cracks: 1.,
            flakes: 1.,
            rust: 1.,
            crumbs: true,
            crack_width: 1.,
            crack_depth: 1.,
            detail: 1.,
            seed: 3,
        }
    }
}
impl Settings {
    pub(super) fn strengths(&mut self) -> [(&'static str, &mut f32); 6] {
        [
            ("Moss density", &mut self.moss),
            ("Damp and grime", &mut self.damp),
            ("Fading and loss of sheen", &mut self.fade),
            ("Crack density", &mut self.cracks),
            ("Flaking and chipped edges", &mut self.flakes),
            ("Corrosion and rust", &mut self.rust),
        ]
    }
    pub(super) fn normalize(&mut self) {
        self.level = bounded(self.level, 0., 1., 0.7);
        for (_, v) in self.strengths() {
            *v = bounded(*v, 0., 2., 1.);
        }
        self.crack_width = bounded(self.crack_width, 0.25, 2., 1.);
        self.crack_depth = bounded(self.crack_depth, 0., 2., 1.);
        self.detail = bounded(self.detail, 0.5, 2., 1.);
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Surface {
    pub settings: Settings,
    pub level: f32,
    pub time: f32,
}
#[derive(Clone, Copy, Debug)]
struct Wear {
    base: f32,
    tint: [f32; 3],
    opacity: f32,
    edge: f32,
    moss: [f32; 3],
}

fn lattice(x: i32, y: i32, seed: u16, channel: u32) -> f32 {
    let key = (x as u32).wrapping_mul(0x6b43_2139)
        ^ (y as u32).wrapping_mul(0x95b4_5d25)
        ^ (u32::from(seed).wrapping_mul(0x85eb_ca6b));
    noise(key, channel)
}
fn texture(uv: Vec2, scale: Vec2, seed: u16, channel: u32) -> f32 {
    let p = uv * scale;
    let x = p.x.floor() as i32;
    let y = p.y.floor() as i32;
    let u = p.x - x as f32;
    let v = p.y - y as f32;
    let sm = |t| t * t * (3. - 2. * t);
    let a = lattice(x, y, seed, channel);
    let b = lattice(x + 1, y, seed, channel);
    let c = lattice(x, y + 1, seed, channel);
    let d = lattice(x + 1, y + 1, seed, channel);
    egui::lerp(egui::lerp(a..=b, sm(u))..=egui::lerp(c..=d, sm(u)), sm(v))
}

fn vein(p: Vec2, seed: u16) -> f32 {
    let ix = p.x.floor() as i32;
    let iy = p.y.floor() as i32;
    let mut first = f32::INFINITY;
    let mut second = f32::INFINITY;
    for y in iy - 1..=iy + 1 {
        for x in ix - 1..=ix + 1 {
            let site = egui::vec2(
                x as f32 + 0.15 + 0.70 * lattice(x, y, seed, 4),
                y as f32 + 0.15 + 0.70 * lattice(x, y, seed, 5),
            );
            let d = (site - p).length_sq();
            if d < first {
                second = first;
                first = d;
            } else {
                second = second.min(d);
            }
        }
    }
    (second.sqrt() - first.sqrt()).max(0.)
}

fn step(from: f32, to: f32, value: f32) -> f32 {
    ((value - from) / (to - from)).clamp(0., 1.)
}

impl Surface {
    fn field(self, uv: Vec2) -> Wear {
        let s = self.settings;
        let edge = uv.x.min(1. - uv.x).min(uv.y).min(1. - uv.y);
        let origin = match s.origin {
            Origin::Base => 1. - uv.y,
            Origin::Top => uv.y,
            Origin::Edges => (edge * 2.4).min(1.),
            Origin::Even => 0.30,
        };
        let low = texture(uv, Vec2::splat(7. / s.detail), s.seed, 1);
        let fine = texture(uv, Vec2::splat(49. / s.detail), s.seed, 2);
        let progress =
            self.level * (0.38 + 0.62 * (1. - origin)) + (low - 0.5) * (self.level * 0.39);
        let wet = step(0.11, 0.60, progress) * s.damp * (0.22 + 0.78 * low) * 0.50;
        let age = step(0., 0.64, progress) * s.fade * 0.46;
        let density = (3.8 + 2.6 * s.cracks) / s.detail;
        let grain = if s.material == Material::Wood {
            egui::vec2(2.8, 0.39)
        } else {
            Vec2::splat(1.)
        };
        let cuts = vein(
            uv * density * grain + Vec2::splat((fine - 0.5) * 0.27),
            s.seed,
        );
        let crack = (1. - step(0.012, 0.035 + s.crack_width * 0.104, cuts))
            * step(0.18, 0.58, progress)
            * s.cracks.min(1.)
            * s.crack_depth
            * 0.58;
        let moss = step(0.24, 0.73, progress) * step(0.36, 0.70, low * 0.72 + fine * 0.28) * s.moss;
        let flake =
            step(0.35, 0.88, progress) * s.flakes * step(0.50, 0.84, 0.6 * fine + 0.4 * low);
        let oxide = step(0.20, 0.72, progress) * (low * fine) * s.rust;
        let sand = texture(uv, Vec2::splat(31. / s.detail), s.seed, 3);

        let (substrate, coating, tint_strength, corrosion) = match s.material {
            Material::Stone => ([0.58, 0.53, 0.46], [0.65, 0.64, 0.59], flake, oxide * 0.26),
            Material::Metal => (
                [0.60, 0.22, 0.095],
                [0.64, 0.65, 0.67],
                flake * 0.8,
                oxide * 1.55,
            ),
            Material::Wood => ([0.32, 0.22, 0.14], [0.69, 0.65, 0.53], flake, oxide * 0.29),
            Material::Paint => (
                [0.64, 0.54, 0.44],
                [0.69, 0.62, 0.56],
                flake * 1.24,
                oxide * 0.24,
            ),
        };
        let moss_colour = s.palette.tint(fine);
        let grain = if s.material == Material::Wood {
            texture(uv, egui::vec2(44., 4.) / s.detail, s.seed, 6)
        } else {
            sand
        };
        let surface = (tint_strength + corrosion + moss * 0.88 + age * 0.43).min(0.87);
        let base = (1. - (wet + crack) * 0.91).clamp(0.10, 1.) * (1. - surface) * (1. - age * 0.21);
        let tint = std::array::from_fn(|i| {
            let mixed = (substrate[i] * (tint_strength + corrosion) * (0.62 + 0.38 * grain)
                + moss_colour[i] * moss * 0.68
                + coating[i] * age * 0.33)
                * (1. - crack.min(0.93));
            mixed.clamp(0., 1. - base)
        });
        let erosion = flake * (0.23 + 0.77 * (1. - edge * 9.).clamp(0., 1.));
        Wear {
            base,
            tint,
            opacity: (1. - erosion.min(0.85)).clamp(0., 1.),
            edge: (moss * 0.75 + flake * 0.40).clamp(0., 0.72),
            moss: moss_colour,
        }
    }

    pub(super) fn paint(
        self,
        p: &Painter,
        from: ShapeIdx,
        bounds: Rect,
        photos: &[photo::Textures],
    ) -> bool {
        let cols = (52. / self.settings.detail).round().clamp(26., 100.) as usize;
        let rows = ((cols as f32 * (bounds.height() / bounds.width()).sqrt()).round() as usize)
            .clamp(20, 100);
        let grid = Grid { bounds, cols, rows };
        let Some(clip) = ClipSet::grid(grid) else {
            return false;
        };
        let fields: Vec<_> = (0..=rows)
            .flat_map(|y| {
                (0..=cols).map(move |x| {
                    self.field(egui::vec2(x as f32 / cols as f32, y as f32 / rows as f32))
                })
            })
            .collect();
        let field = |pos: Pos2| {
            let uv = (pos - bounds.min) / bounds.size();
            let gx = uv.x.clamp(0., 1.) * cols as f32;
            let gy = uv.y.clamp(0., 1.) * rows as f32;
            let x = (gx as usize).min(cols - 1);
            let y = (gy as usize).min(rows - 1);
            let [a, b, c, d] = [
                fields[y * (cols + 1) + x],
                fields[y * (cols + 1) + x + 1],
                fields[(y + 1) * (cols + 1) + x],
                fields[(y + 1) * (cols + 1) + x + 1],
            ];
            let u = gx - x as f32;
            let v = gy - y as f32;
            let lerp = |a, b, c, d| egui::lerp(egui::lerp(a..=b, u)..=egui::lerp(c..=d, u), v);
            Wear {
                base: lerp(a.base, b.base, c.base, d.base),
                tint: std::array::from_fn(|i| lerp(a.tint[i], b.tint[i], c.tint[i], d.tint[i])),
                opacity: lerp(a.opacity, b.opacity, c.opacity, d.opacity),
                edge: lerp(a.edge, b.edge, c.edge, d.edge),
                moss: std::array::from_fn(|i| lerp(a.moss[i], b.moss[i], c.moss[i], d.moss[i])),
            }
        };
        let rim = Rect::from_min_max(
            bounds.left_bottom() - Vec2::Y * bounds.height() * 0.16,
            bounds.right_bottom(),
        );
        let crumbs = (self.settings.crumbs && self.level > 0.30 && self.settings.flakes > 0.)
            .then(|| {
                ClipSet::grid(Grid {
                    bounds: rim,
                    cols: 24,
                    rows: 2,
                })
            })
            .flatten();
        let outer = p.clip_rect();
        let atlas = sweep::font_edges(p.ctx());
        project_stack(p, from, outer, |mesh, limit, output| {
            let matte = photos.iter().find(|m| m.source == mesh.texture_id);
            let glyphs = mesh.texture_id == TextureId::default()
                && mesh.vertices.iter().any(|v| v.uv != WHITE_UV);
            let edge = matte.and_then(|m| m.edge).or(glyphs.then_some(atlas));
            let mut layer = Vec::new();
            let mut rim_ink = Vec::new();
            let copies = 1 + usize::from(matte.is_some()) + usize::from(edge.is_some());
            let main = clip.clip_map(mesh, limit / copies, |_, v| {
                let wear = field(v.pos);
                let [r, g, b, a] = v.color.to_array();
                let alpha = f32::from(a) * wear.opacity;
                let tint = wear.tint.map(|c| c * alpha);
                if let Some(m) = matte {
                    let mut colour = *v;
                    if m.alpha.is_none() {
                        colour.uv = WHITE_UV;
                    }
                    let [r, g, b] = tint.map(|c| c.round() as u8);
                    colour.color = Color32::from_rgba_premultiplied(r, g, b, 0);
                    layer.push(colour);
                }
                if edge.is_some() {
                    let mut edge_ink = *v;
                    let a = (alpha * wear.edge).round() as u8;
                    let [r, g, b] = wear.moss.map(|c| (c * 255.).round() as u8);
                    edge_ink.color = Color32::from_rgba_unmultiplied(r, g, b, a);
                    rim_ink.push(edge_ink);
                }
                let [r, g, b] = [r, g, b].map(|c| f32::from(c) * wear.base * wear.opacity);
                let add = if matte.is_some() { [0.; 3] } else { tint };
                v.color = Color32::from_rgba_premultiplied(
                    (r + add[0]).round() as u8,
                    (g + add[1]).round() as u8,
                    (b + add[2]).round() as u8,
                    alpha.round() as u8,
                );
            })?;
            let indices = main.indices.clone();
            let used = main.vertices.len() * copies;
            output[0].push(main);
            if let Some(m) = matte {
                output[0].push(Mesh {
                    vertices: layer,
                    texture_id: m.alpha.unwrap_or_default(),
                    indices: indices.clone(),
                });
            }
            if let Some(edge) = edge {
                output[0].push(Mesh {
                    vertices: rim_ink,
                    texture_id: edge,
                    indices: indices.clone(),
                });
            }
            if let Some(crumbs) = &crumbs {
                output[1].push(crumbs.clip_map(mesh, limit - used, |i, v| {
                    let key = i as u32 + u32::from(self.settings.seed) * 103;
                    let t = (self.time.max(0.) * (0.50 + 0.55 * noise(key, 41)) + noise(key, 42))
                        .fract();
                    let start = field(v.pos);
                    let center = rim.left_top()
                        + egui::vec2(
                            rim.width() * ((i % 24) as f32 + 0.5) / 24.,
                            rim.height() * ((i / 24) as f32 + 0.5) / 2.,
                        );
                    let fall = egui::vec2(
                        (noise(key, 43) - 0.5) * bounds.height() * 0.56 * t,
                        bounds.height() * t * t * 0.96,
                    );
                    v.pos = center + (v.pos - center) * (0.20 + 0.30 * noise(key, 44)) + fall;
                    let opacity = start.edge
                        * step(0.30, 0.85, self.level)
                        * self.settings.flakes
                        * (1. - t)
                        * step(0., 0.10, t);
                    v.color = v.color.gamma_multiply(opacity.clamp(0., 1.));
                })?);
            }
            Some(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wear_origin_material_and_seed_change_a_repeatable_field() {
        let mut surface = Surface {
            settings: Settings::default(),
            level: 0.9,
            time: 0.,
        };
        let top = egui::vec2(0.5, 0.13);
        let band = |surface: Surface, y| {
            (1..20)
                .map(|i| {
                    let w = surface.field(egui::vec2(i as f32 / 20., y));
                    1. - w.base + w.edge
                })
                .sum::<f32>()
        };
        assert!(band(surface, 0.87) > band(surface, 0.13));
        surface.settings.origin = Origin::Top;
        assert!(band(surface, 0.13) > band(surface, 0.87));
        let mark = surface.field(top);
        surface.time = 29.;
        assert_eq!(mark.tint, surface.field(top).tint);
        surface.settings.seed = 23;
        assert_ne!(mark.base, surface.field(top).base);
        let materials = Material::ALL.map(|(material, _)| {
            surface.settings.material = material;
            surface.field(top).tint
        });
        for (i, a) in materials.iter().enumerate() {
            assert!(!materials[..i].contains(a));
        }
    }
}
