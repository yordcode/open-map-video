//! A moving material band with artwork-colour, specular and sketch passes.
use super::*;
use crate::surface_clip::ClipSet;
use egui::{Color32, ColorImage, Mesh, TextureHandle, TextureId, epaint::WHITE_UV};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Direction {
    #[default]
    Right,
    Left,
    Down,
    Up,
    DiagonalDown,
    DiagonalUp,
}
impl Direction {
    pub(super) const ALL: [(Self, &'static str); 6] = [
        (Self::Right, "Left to right"),
        (Self::Left, "Right to left"),
        (Self::Down, "Top to bottom"),
        (Self::Up, "Bottom to top"),
        (Self::DiagonalDown, "Diagonal down"),
        (Self::DiagonalUp, "Diagonal up"),
    ];
    fn vector(self) -> Vec2 {
        match self {
            Self::Right => Vec2::X,
            Self::Left => -Vec2::X,
            Self::Down => Vec2::Y,
            Self::Up => -Vec2::Y,
            Self::DiagonalDown => egui::vec2(1., 1.).normalized(),
            Self::DiagonalUp => egui::vec2(1., -1.).normalized(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Material {
    #[default]
    Metal,
    Glass,
    Gold,
    Neutral,
}
impl Material {
    pub(super) const ALL: [(Self, &'static str); 4] = [
        (Self::Metal, "Metal"),
        (Self::Glass, "Glass"),
        (Self::Gold, "Gold"),
        (Self::Neutral, "Neutral white sheen"),
    ];
    fn style(self) -> ([u8; 3], f32) {
        match self {
            Self::Metal => ([144, 186, 224], 0.36),
            Self::Glass => ([95, 240, 251], 0.48),
            Self::Gold => ([232, 168, 44], 0.35),
            Self::Neutral => ([255, 255, 255], 0.16),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Sketch {
    #[default]
    Blueprint,
    White,
    Graphite,
    Green,
}
impl Sketch {
    pub(super) const ALL: [(Self, &'static str); 4] = [
        (Self::Blueprint, "Blueprint blue"),
        (Self::White, "White"),
        (Self::Graphite, "Graphite"),
        (Self::Green, "Green"),
    ];
    fn color(self) -> [u8; 3] {
        match self {
            Self::Blueprint => [90, 172, 251],
            Self::White => [240, 246, 255],
            Self::Graphite => [107, 115, 126],
            Self::Green => [102, 233, 166],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sweep {
    pub direction: Direction,
    pub material: Material,
    pub width: f32,
    pub sketch: Sketch,
}
impl Default for Sweep {
    fn default() -> Self {
        Self {
            direction: Direction::Right,
            material: Material::Metal,
            width: 0.22,
            sketch: Sketch::Blueprint,
        }
    }
}
impl Sweep {
    pub(super) fn normalize(&mut self) {
        self.width = bounded(self.width, 0.06, 0.65, 0.22);
    }

    pub(super) fn paint(
        self,
        p: &Painter,
        from: ShapeIdx,
        rect: Rect,
        phase: f32,
        photos: &[photo::Textures],
    ) -> bool {
        const GRID: usize = 16;
        let grid = (0..GRID)
            .flat_map(|y| {
                (0..GRID).map(move |x| {
                    let pt = |x, y| {
                        rect.min
                            + rect.size()
                                * egui::vec2(x as f32 / GRID as f32, y as f32 / GRID as f32)
                    };
                    vec![pt(x, y), pt(x + 1, y), pt(x + 1, y + 1), pt(x, y + 1)]
                })
            })
            .collect();
        let Some(clip) = ClipSet::new(grid) else {
            return false;
        };
        let atlas = font_edges(p.ctx());
        let axis = self.direction.vector();
        let span = rect.size().dot(axis.abs());
        let front = -0.5 * self.width + (1. + self.width) * phase;
        let sample = |p: Pos2| {
            let u = (p - rect.center()).dot(axis) / span + 0.5;
            let stage = ((u - front) / self.width + 0.5).clamp(0., 1.);
            let band = (4. * stage * (1. - stage)).powi(2);
            [(1. - stage) * (1. - band), band, stage * (1. - band)]
        };
        clip.apply_layers(p, from, |mesh| {
            let matte = photos.iter().copied().find(|m| m.source == mesh.texture_id);
            self.shade(mesh, matte, atlas, sample)
        })
    }

    fn shade(
        self,
        mesh: &mut Mesh,
        matte: Option<photo::Textures>,
        font_edges: TextureId,
        sample: impl Fn(Pos2) -> [f32; 3],
    ) -> Vec<Mesh> {
        let mut glint = mesh.clone();
        let mut lines = mesh.clone();
        let white_mask = matte.is_some_and(|m| m.alpha.is_none());
        let mut has_glint = false;
        let mut has_lines = false;
        let (metal, base_strength) = self.material.style();
        let sketch_color = self.sketch.color();
        if let Some(m) = matte {
            glint.texture_id = m.alpha.unwrap_or_default();
            lines.texture_id = m.edge.unwrap_or(glint.texture_id);
        } else if mesh.texture_id == TextureId::default() {
            lines.texture_id = font_edges;
        }
        for ((v, glow), line) in mesh
            .vertices
            .iter_mut()
            .zip(&mut glint.vertices)
            .zip(&mut lines.vertices)
        {
            let [real, band, sketch] = sample(v.pos);
            let c = v.color.to_array();
            let base = real + band * base_strength;
            let alpha = f32::from(c[3]);
            v.color = Color32::from_rgba_premultiplied(
                (f32::from(c[0]) * base).round() as u8,
                (f32::from(c[1]) * base).round() as u8,
                (f32::from(c[2]) * base).round() as u8,
                (alpha * (real + band)).round() as u8,
            );
            let shine = band * alpha / 255. * (1. - base_strength);
            let [r, g, b] = metal.map(|c| (f32::from(c) * shine).round() as u8);
            glow.color = Color32::from_rgba_premultiplied(r, g, b, 0);
            if white_mask {
                glow.uv = WHITE_UV;
                if matte.is_some_and(|m| m.edge.is_none()) {
                    line.uv = WHITE_UV;
                }
            }
            let solid = matte.is_none() && v.uv == WHITE_UV;
            let line_weight = if solid {
                // Solid paths have no texture edge. Draw ink hatching within their geometry.
                let line = ((v.pos.x + v.pos.y) / 18.).fract().abs();
                0.10 + 0.46 * (1. - (line - 0.42).abs() * 5.).max(0.)
            } else {
                0.94
            };
            let a = (alpha * sketch * line_weight).round() as u8;
            let [r, green, b] = sketch_color;
            line.color = Color32::from_rgba_unmultiplied(r, green, b, a);
            has_lines |= a != 0;
            has_glint |= shine > 0.;
        }
        [has_glint.then_some(glint), has_lines.then_some(lines)]
            .into_iter()
            .flatten()
            .collect()
    }
}

pub(super) fn edge_image(size: [usize; 2], step: usize, alpha: impl Fn(usize) -> u8) -> ColorImage {
    let [w, h] = size;
    let pixel = |x: isize, y: isize| {
        if x < 0 || y < 0 || x as usize >= w || y as usize >= h {
            0
        } else {
            alpha(y as usize * w + x as usize)
        }
    };
    let d = step as isize;
    let pixels = (0..w * h)
        .map(|i| {
            let x = (i % w) as isize;
            let y = (i / w) as isize;
            let neighbor = [
                pixel(x - d, y),
                pixel(x + d, y),
                pixel(x, y - d),
                pixel(x, y + d),
            ]
            .into_iter()
            .min()
            .unwrap_or(0);
            let a = alpha(i).saturating_sub(neighbor);
            Color32::from_rgba_premultiplied(a, a, a, a)
        })
        .collect();
    ColorImage::new(size, pixels)
}

struct FontEdges {
    source: ColorImage,
    mask: TextureHandle,
}

pub(super) fn font_edges(ctx: &egui::Context) -> TextureId {
    let id = egui::Id::unique("material-sweep-font-edges");
    let previous = ctx.data(|data| data.get_temp::<Arc<FontEdges>>(id));
    let source = ctx.fonts(|f| f.image());
    if let Some(previous) = previous
        && previous.source == source
    {
        return previous.mask.id();
    }
    let image = edge_image(source.size, 1, |i| source.pixels[i].a());
    let mask = ctx.load_texture(
        "material-sweep-font-edges",
        image,
        egui::TextureOptions::LINEAR,
    );
    let texture = mask.id();
    ctx.data_mut(|data| data.insert_temp(id, Arc::new(FontEdges { source, mask })));
    texture
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sketch_contours_follow_both_sides_of_a_transparent_hole() {
        let mask = edge_image([9, 9], 1, |i| {
            let (x, y) = (i % 9, i / 9);
            if (1..8).contains(&x) && (1..8).contains(&y) && (x, y) != (4, 4) {
                180
            } else {
                0
            }
        });
        let alpha = |x: usize, y: usize| mask.pixels[y * 9 + x].a();
        assert_eq!(alpha(4, 4), 0);
        assert_eq!(alpha(4, 3), 180);
        assert_eq!(alpha(1, 4), 180);
        assert_eq!(alpha(2, 6), 0);
        assert_eq!(alpha(0, 4), 0);
    }
}
