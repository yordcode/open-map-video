//! Registration plates and an axis-aligned anamorphic lens for one graphic.
use super::*;
use egui::{Color32, Mesh, Shape, TextureHandle, epaint::Primitive};
use std::f32::consts::FRAC_PI_2;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Source {
    #[default]
    Auto,
    Silhouette,
    Process,
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Registration {
    pub source: Source,
    pub spread: f32,
    pub angle: f32,
}
impl Default for Registration {
    fn default() -> Self {
        Self {
            source: Source::Auto,
            spread: 0.65,
            angle: -22.5,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum LensAxis {
    #[default]
    Horizontal,
    Vertical,
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Lens {
    pub axis: LensAxis,
    pub stretch: f32,
    pub squeeze: f32,
}
impl Default for Lens {
    fn default() -> Self {
        Self {
            axis: LensAxis::Horizontal,
            stretch: 0.5,
            squeeze: 0.6,
        }
    }
}
impl Lens {
    pub(super) fn scale(self, visible: f32) -> Vec2 {
        let long = 1. + self.stretch * (1. - visible).powi(2);
        let short = visible.powf(1. + 2. * self.squeeze);
        match self.axis {
            LensAxis::Horizontal => egui::vec2(long, short),
            LensAxis::Vertical => egui::vec2(short, long),
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Impression {
    shift: Vec2,
    strength: f32,
    pub(super) source: Source,
}
impl Impression {
    pub(super) fn sample(s: Registration, visible: f32) -> Self {
        Self {
            shift: Vec2::angled(s.angle.to_radians()) * s.spread * (1. - visible),
            strength: (1.6 * (1. - visible)).min(1.),
            source: s.source,
        }
    }
    pub(super) fn combine(self, other: Self) -> Self {
        Self {
            shift: self.shift + other.shift,
            strength: self.strength.max(other.strength),
            source: if self.strength >= other.strength {
                self.source
            } else {
                other.source
            },
        }
    }
}

/// Conventional maximum black generation. A neutral swatch uses only the key plate.
pub(super) fn ink_coverage(rgb: [u8; 3]) -> [u8; 4] {
    let max = rgb.into_iter().max().unwrap_or(0);
    if max == 0 {
        return [0, 0, 0, 255];
    }
    let [c, m, y] =
        rgb.map(|n| ((u32::from(max - n) * 255 + u32::from(max) / 2) / u32::from(max)) as u8);
    [c, m, y, 255 - max]
}

pub(super) fn photo_textures(ctx: &egui::Context, image: &image::RgbaImage) -> [TextureHandle; 4] {
    let (w, h) = image.dimensions();
    let separated: Vec<[u8; 4]> = image
        .pixels()
        .map(|p| {
            ink_coverage([p[0], p[1], p[2]])
                .map(|ink| ((u32::from(ink) * u32::from(p[3]) + 127) / 255) as u8)
        })
        .collect();
    std::array::from_fn(|i| {
        let plane = image::GrayImage::from_fn(w, h, |x, y| {
            image::Luma([separated[(y * w + x) as usize][i]])
        });
        let longest = w.max(h);
        let max_px = crate::import::PHOTO_PX;
        let plane = if longest > max_px {
            image::imageops::resize(
                &plane,
                (u64::from(w) * u64::from(max_px) / u64::from(longest)).max(1) as u32,
                (u64::from(h) * u64::from(max_px) / u64::from(longest)).max(1) as u32,
                image::imageops::FilterType::Triangle,
            )
        } else {
            plane
        };
        let size = [plane.width() as usize, plane.height() as usize];
        let pixels = plane
            .into_raw()
            .into_iter()
            .map(|a| Color32::from_rgba_premultiplied(a, a, a, a))
            .collect();
        ctx.load_texture(
            format!("registration-plate-{i}"),
            egui::ColorImage::new(size, pixels),
            egui::TextureOptions::LINEAR,
        )
    })
}

pub(super) struct Projection {
    centre: Pos2,
    scale: Vec2,
    offsets: [Vec2; 4],
    press: Option<Impression>,
}
impl Projection {
    pub(super) fn new(bounds: Rect, scale: Vec2, press: Option<Impression>) -> Self {
        let separation = press.map_or(Vec2::ZERO, |v| {
            v.shift * bounds.width().min(bounds.height())
        });
        let offsets = std::array::from_fn(|i| {
            egui::emath::Rot2::from_angle(i as f32 * FRAC_PI_2) * separation * scale
        });
        Self {
            centre: bounds.center(),
            scale,
            offsets,
            press,
        }
    }
    pub(super) fn point(&self, p: Pos2) -> Pos2 {
        self.centre + (p - self.centre) * self.scale
    }
    fn rect(&self, r: Rect) -> Rect {
        Rect::from_min_max(self.point(r.min), self.point(r.max))
    }
    pub(super) fn hit_boxes(&self, r: Rect) -> [Rect; 5] {
        let centre = self.rect(r);
        let [c, m, y, k] = self.offsets.map(|offset| centre.translate(offset));
        [centre, c, m, y, k]
    }
    /// Keep the four impressions in plate order. Each source primitive retains its texture and clip.
    pub(super) fn paint(&self, p: &Painter, from: ShapeIdx, photos: &[photo::Textures]) -> bool {
        let ctx = p.ctx();
        let mut tess = egui::epaint::Tessellator::new(
            ctx.pixels_per_point(),
            ctx.tessellation_options(|o| *o),
            ctx.fonts(|f| f.font_image_size()),
            vec![],
        );
        let outside = p.clip_rect();
        ctx.graphics_mut(|g| {
            let list = g.entry(p.layer_id());
            let end = list.next_idx();
            let mut jobs = Vec::new();
            let mut count = 0usize;
            let originals = list.all_entries().skip(from.0).cloned().collect::<Vec<_>>();
            for i in from.0..end.0 {
                list.reset_shape(ShapeIdx(i));
            }
            for mut shape in originals {
                let local_clip = (shape.clip_rect != outside).then_some(shape.clip_rect);
                shape.clip_rect = Rect::EVERYTHING;
                for job in tess.tessellate_shapes(vec![shape]) {
                    let Primitive::Mesh(mut mesh) = job.primitive else {
                        return false;
                    };
                    if mesh.indices.is_empty() {
                        continue;
                    }
                    count += mesh.vertices.len() * if self.press.is_some() { 5 } else { 1 };
                    if count > crate::surface_clip::MAX_VERTICES {
                        return false;
                    }
                    for v in &mut mesh.vertices {
                        v.pos = self.point(v.pos);
                    }
                    jobs.push((local_clip.map(|r| self.rect(r)), mesh));
                }
            }
            let clip = |r: Option<Rect>, offset: Vec2| {
                r.map_or(outside, |r| r.translate(offset).intersect(outside))
            };
            if let Some(press) = self.press {
                for (i, offset) in self.offsets.iter().copied().enumerate() {
                    for (r, mesh) in &jobs {
                        if let Some(mut ink) = imprint(
                            mesh,
                            i,
                            press,
                            photos.iter().copied().find(|m| m.source == mesh.texture_id),
                        ) {
                            ink.translate(offset);
                            list.add(clip(*r, offset), Shape::mesh(ink));
                        }
                    }
                }
            }
            for (r, mut mesh) in jobs {
                if let Some(press) = self.press {
                    let amount = 1. - 0.75 * press.strength;
                    for v in &mut mesh.vertices {
                        v.color = v.color.gamma_multiply(amount);
                    }
                }
                list.add(clip(r, Vec2::ZERO), Shape::mesh(mesh));
            }
            true
        })
    }
}
fn imprint(
    source: &Mesh,
    index: usize,
    press: Impression,
    photo: Option<photo::Textures>,
) -> Option<Mesh> {
    const INKS: [[u8; 3]; 4] = [[0, 176, 221], [232, 26, 128], [255, 216, 0], [22, 20, 27]];
    let process =
        press.source == Source::Process || (photo.is_some() && press.source == Source::Auto);
    let mut mesh = source.clone();
    let texture = photo.map(|p| {
        if process {
            p.plates.map(|ids| ids[index])
        } else {
            p.alpha
        }
    });
    if let Some(id) = texture {
        mesh.texture_id = id.unwrap_or_default();
    }
    let mut visible = false;
    for v in &mut mesh.vertices {
        let a = v.color.a();
        let density = if process && photo.is_none() {
            let [r, g, b, _] = v.color.to_srgba_unmultiplied();
            ink_coverage([r, g, b])[index]
        } else {
            255
        };
        let strength = press.strength * if index == 3 { 0.66 } else { 0.88 };
        let alpha = (f32::from(a) * f32::from(density) / 255. * strength).round() as u8;
        visible |= alpha != 0;
        let [r, g, b] = INKS[index];
        v.color = Color32::from_rgba_unmultiplied(r, g, b, alpha);
        if texture == Some(None) {
            v.uv = egui::epaint::WHITE_UV;
        }
    }
    visible.then_some(mesh)
}
