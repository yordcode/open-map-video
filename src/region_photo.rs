//! Bounded photo/fill flattening before a region's shared feather mask.
use base64::Engine as _;
use eframe::egui::{self, Color32, ColorImage, Mesh, Pos2, TextureHandle, TextureOptions, Vec2};
use egui::epaint::Vertex;
use serde::{Deserialize, Serialize};
use std::{
    collections::VecDeque,
    hash::{Hash, Hasher},
    sync::Arc,
};
const MAX_PIXELS: usize = 32 * 1024 * 1024;
const MAX_ENTRIES: usize = 8;

mod globe;
pub(crate) use globe::Patch;

/// A photo footprint in the region's coordinate space, independent of its outline edits.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Placement {
    pub corners: [[f64; 2]; 4],
    aspect: f64,
}

impl Placement {
    pub(crate) fn frame(region: &crate::project::Region, source_aspect: f64) -> Option<Self> {
        let mut points = region.polygons().flat_map(|(outer, _)| outer.iter());
        let first = *points.next()?;
        let (min, max) = points.fold((first, first), |(min, max), point| {
            (
                std::array::from_fn(|i| min[i].min(point[i])),
                std::array::from_fn(|i| max[i].max(point[i])),
            )
        });
        let placement = Self {
            corners: [min, [max[0], min[1]], max, [min[0], max[1]]],
            aspect: (max[0] - min[0]) * source_aspect / (max[1] - min[1]),
        };
        placement.valid().then_some(placement)
    }

    pub(crate) fn valid(self) -> bool {
        (0.0001..=10_000.).contains(&self.aspect)
            && self.corners.iter().flatten().all(|v| v.abs() <= 10_000.)
            && crate::warp::Projection::new(self.corners).is_some()
    }

    pub(crate) fn aspect(self) -> f64 {
        self.aspect
    }

    pub(crate) fn transform(
        mut self,
        mut map: impl FnMut([f64; 2]) -> Option<[f64; 2]>,
    ) -> Option<Self> {
        for corner in &mut self.corners {
            *corner = map(*corner)?;
        }
        crate::warp::Projection::new(self.corners).map(|_| self)
    }

    pub(crate) fn styled(mut self, mut style: impl FnMut(&mut [Pos2])) -> Self {
        let mut quad = self.corners.map(|p| Pos2::new(p[0] as f32, p[1] as f32));
        style(&mut quad);
        self.corners = quad.map(|p| [p.x as f64, p.y as f64]);
        self
    }
}

pub(crate) enum Mapping {
    Quad(Placement),
    Patch(Arc<Patch>),
}

impl Mapping {
    pub fn for_region(region: &crate::project::Region) -> Option<Self> {
        region.footage?;
        region.footage_photo.map(Self::Quad).or_else(|| {
            region
                .footage_photo_patch
                .as_ref()
                .map(|patch| Self::Patch(Arc::clone(patch)))
        })
    }

    pub fn style(&mut self, style: impl FnMut(&mut [Pos2])) {
        match self {
            Self::Quad(photo) => *photo = photo.styled(style),
            Self::Patch(patch) => Arc::make_mut(patch).style(style),
        }
    }

    pub fn coverage(&self) -> Vec<Vec<[f64; 2]>> {
        match self {
            Self::Quad(photo) => vec![photo.corners.to_vec()],
            Self::Patch(patch) => patch.coverage(),
        }
    }

    pub fn place(&self, mesh: Mesh, image_size: Vec2) -> Option<Mesh> {
        match self {
            Self::Quad(photo) => place(mesh, *photo, image_size),
            Self::Patch(patch) => patch.place(mesh, image_size),
        }
    }
}

fn cover_uv(uv: [f64; 2], aspect: f64, image: Vec2) -> Pos2 {
    let ratio = f64::from(image.x) / f64::from(image.y);
    let visible = [(aspect / ratio).min(1.0), (ratio / aspect).min(1.0)];
    let cropped = std::array::from_fn::<_, 2, _>(|i| {
        (0.5 + (uv[i].clamp(0.0, 1.0) - 0.5) * visible[i]) as f32
    });
    Pos2::from(cropped)
}

pub(crate) fn place(mesh: Mesh, placement: Placement, image_size: Vec2) -> Option<Mesh> {
    let projection = crate::warp::Projection::new(placement.corners)?;
    let quad = placement
        .corners
        .map(|p| Pos2::new(p[0] as f32, p[1] as f32));
    let region = crate::surface_clip::ClipSet::new(vec![quad.to_vec()])?;
    let mesh = region.clip_map(&mesh, 131_072, |_, _| {})?;
    let uv = |point: Pos2| {
        let source = projection.inverse([point.x as f64, point.y as f64])?;
        Some(cover_uv(source, placement.aspect, image_size))
    };
    let mut output = Mesh::with_texture(mesh.texture_id);
    for triangle in mesh.indices.as_chunks::<3>().0 {
        let mut vertices = triangle.map(|i| mesh.vertices[i as usize]);
        for vertex in &mut vertices {
            vertex.uv = uv(vertex.pos)?;
        }
        subdivide(&mut output, vertices, &uv, image_size, 0)?;
    }
    Some(output)
}

fn subdivide(
    mesh: &mut Mesh,
    vertices: [Vertex; 3],
    uv: &impl Fn(Pos2) -> Option<Pos2>,
    image_size: Vec2,
    depth: u8,
) -> Option<()> {
    let [a, b, c] = vertices;
    let mut midpoints = [a; 3];
    let mut error = 0.0_f32;
    for ((left, right), mid) in [(a, b), (b, c), (c, a)].into_iter().zip(&mut midpoints) {
        mid.pos = left.pos.lerp(right.pos, 0.5);
        mid.uv = uv(mid.pos)?;
        let delta = (mid.uv - left.uv.lerp(right.uv, 0.5)) * image_size;
        error = error.max(delta.length());
    }
    if depth < 5 && error > 0.75 {
        let [ab, bc, ca] = midpoints;
        for triangle in [[a, ab, ca], [ab, b, bc], [ca, bc, c], [ab, bc, ca]] {
            subdivide(mesh, triangle, uv, image_size, depth + 1)?;
        }
    } else {
        const MAX_VERTICES: usize = 131_072;
        if mesh.vertices.len() + 3 > MAX_VERTICES {
            return None;
        }
        let base = mesh.vertices.len() as u32;
        mesh.vertices.extend(vertices);
        mesh.indices.extend([base, base + 1, base + 2]);
    }
    Some(())
}

#[derive(Clone, Default)]
struct Cache {
    sources: VecDeque<(u64, Arc<ColorImage>)>,
    frames: VecDeque<(Key, TextureHandle, usize)>,
}
#[derive(Clone, Copy, PartialEq, Eq)]
struct Key {
    source: u64,
    fill: Color32,
    tint: Color32,
}
fn cache_id() -> egui::Id {
    egui::Id::unique("region-photo-composites")
}
fn over(photo: Color32, fill: Color32, tint: Color32) -> Color32 {
    let a = photo.to_array();
    let t = tint.to_array();
    let f = fill.to_array();
    let p: [f32; 4] = std::array::from_fn(|i| a[i] as f32 * t[i] as f32 / 255.);
    let result: [u8; 4] = std::array::from_fn(|i| {
        (p[i] + f[i] as f32 * (1. - p[3] / 255.))
            .round()
            .clamp(0., 255.) as u8
    });
    Color32::from_rgba_premultiplied(result[0], result[1], result[2], result[3])
}
fn trim(cache: &mut Cache) {
    while cache.sources.len() > MAX_ENTRIES
        || cache
            .sources
            .iter()
            .map(|(_, s)| s.pixels.len())
            .sum::<usize>()
            > MAX_PIXELS
    {
        cache.sources.pop_front();
    }
    while cache.frames.len() > MAX_ENTRIES
        || cache.frames.iter().map(|(_, _, n)| n).sum::<usize>() > MAX_PIXELS
    {
        cache.frames.pop_front();
    }
}
fn source_hash(encoded: &str) -> u64 {
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    encoded.hash(&mut hash);
    hash.finish()
}
pub fn size(ctx: &egui::Context, encoded: &str) -> Option<[usize; 2]> {
    Some(source_pixels(ctx, encoded, source_hash(encoded))?.size)
}
fn source_pixels(ctx: &egui::Context, encoded: &str, source: u64) -> Option<Arc<ColorImage>> {
    let pixels = ctx.data_mut(|d| {
        let cache = d.get_temp_mut_or_default::<Cache>(cache_id());
        let i = cache.sources.iter().position(|(k, _)| *k == source)?;
        let entry = cache.sources.remove(i)?;
        let pixels = entry.1.clone();
        cache.sources.push_back(entry);
        Some(pixels)
    });
    if let Some(pixels) = pixels {
        Some(pixels)
    } else {
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .ok()?;
        let reader = image::ImageReader::new(std::io::Cursor::new(&bytes))
            .with_guessed_format()
            .ok()?;
        let (w, h) = reader.into_dimensions().ok()?;
        if w == 0 || h == 0 || (w as u64) * (h as u64) > MAX_PIXELS as u64 {
            return None;
        }
        let image = image::load_from_memory(&bytes).ok()?.to_rgba8();
        let pixels = Arc::new(ColorImage::from_rgba_unmultiplied(
            [w as usize, h as usize],
            image.as_raw(),
        ));
        ctx.data_mut(|d| {
            let cache = d.get_temp_mut_or_default::<Cache>(cache_id());
            cache.sources.push_back((source, pixels.clone()));
            trim(cache);
        });
        Some(pixels)
    }
}
pub fn texture(
    ctx: &egui::Context,
    encoded: &str,
    fill: Color32,
    tint: Color32,
) -> Option<TextureHandle> {
    let source = source_hash(encoded);
    let key = Key { source, fill, tint };
    if let Some(hit) = ctx.data_mut(|d| {
        let cache = d.get_temp_mut_or_default::<Cache>(cache_id());
        let i = cache.frames.iter().position(|(k, _, _)| *k == key)?;
        let entry = cache.frames.remove(i)?;
        let handle = entry.1.clone();
        cache.frames.push_back(entry);
        Some(handle)
    }) {
        return Some(hit);
    }
    let pixels = source_pixels(ctx, encoded, source)?;
    let image = ColorImage {
        size: pixels.size,
        source_size: pixels.source_size,
        pixels: pixels.pixels.iter().map(|p| over(*p, fill, tint)).collect(),
    };
    let texture = ctx.load_texture(
        format!("region-composite-{source:x}"),
        image,
        TextureOptions::LINEAR,
    );
    ctx.data_mut(|d| {
        let cache = d.get_temp_mut_or_default::<Cache>(cache_id());
        cache
            .frames
            .push_back((key, texture.clone(), pixels.pixels.len()));
        trim(cache);
    });
    Some(texture)
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projective_photo_clips_to_its_footprint_and_centers_the_cover_crop() {
        use crate::project::Region;
        let region = Region::new("Photo".into(), vec![[0., 0.], [1., 0.], [1., 1.], [0., 1.]]);
        let placement = Placement::frame(&region, 1.).unwrap();
        let quad = [[40., 20.], [260., 55.], [225., 225.], [12., 184.]];
        let projection = crate::warp::Projection::new(quad).unwrap();
        let placement = placement.transform(|p| projection.project(p)).unwrap();
        let mesh = Mesh {
            indices: vec![0, 1, 2, 0, 2, 3],
            vertices: [[0., 0.], [320., 0.], [320., 240.], [0., 240.]]
                .map(|p| Vertex {
                    pos: p.into(),
                    uv: Pos2::ZERO,
                    color: Color32::WHITE,
                })
                .to_vec(),
            ..Default::default()
        };
        let mapped = place(mesh, placement, Vec2::new(512., 256.)).unwrap();
        assert!(mapped.indices.len() > 6);
        for vertex in mapped.vertices {
            let [x, y] = projection
                .inverse([f64::from(vertex.pos.x), f64::from(vertex.pos.y)])
                .unwrap();
            assert!((-1e-6..=1. + 1e-6).contains(&x) && (-1e-6..=1. + 1e-6).contains(&y));
            assert!((f64::from(vertex.uv.x) - (0.25 + 0.5 * x)).abs() < 1e-6);
            assert!((f64::from(vertex.uv.y) - y).abs() < 1e-6);
        }
    }
    #[test]
    fn over_preserves_alpha_and_opaque_photo_hides_fill() {
        assert_eq!(
            over(Color32::BLUE, Color32::RED, Color32::WHITE),
            Color32::BLUE
        );
        assert_eq!(
            over(Color32::TRANSPARENT, Color32::RED, Color32::WHITE),
            Color32::RED
        );
        let value = over(
            Color32::from_rgba_premultiplied(0, 0, 128, 128),
            Color32::RED,
            Color32::WHITE,
        );
        assert_eq!(value.to_array(), [127, 0, 128, 255]);
        assert_eq!(
            over(
                Color32::BLUE,
                Color32::TRANSPARENT,
                Color32::from_rgba_premultiplied(128, 128, 128, 128)
            )
            .to_array(),
            [0, 0, 128, 128]
        );
    }
    #[test]
    fn oversized_photo_header_is_rejected_before_raster_decode() {
        // A valid 8192-square header with a deliberately short IDAT; dimensions alone exceed the budget.
        let encoded = "iVBORw0KGgoAAAANSUhEUgAAIAAAACAACAYAAAByqspZAAAADUlEQVR4nGNgYPj/HwADAgH/5ncLrgAAAABJRU5ErkJggg==";
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .unwrap();
        let dimensions = image::ImageReader::new(std::io::Cursor::new(&bytes))
            .with_guessed_format()
            .unwrap()
            .into_dimensions()
            .unwrap();
        assert_eq!(dimensions, (8192, 8192));
        let ctx = egui::Context::default();
        assert!(size(&ctx, encoded).is_none());
        assert!(texture(&ctx, encoded, Color32::RED, Color32::WHITE).is_none());
        ctx.data(|d| {
            let cache = d.get_temp::<Cache>(cache_id()).unwrap();
            assert!(cache.sources.is_empty() && cache.frames.is_empty());
        });
    }

    #[test]
    fn cache_bounds_raster_metadata_and_keeps_recent_frame() {
        let ctx = egui::Context::default();
        let handle = ctx.load_texture(
            "budget fixture",
            ColorImage::filled([1, 1], Color32::BLUE),
            TextureOptions::LINEAR,
        );
        let mut cache = Cache::default();
        for source in 0..3 {
            cache.frames.push_back((
                Key {
                    source,
                    fill: Color32::RED,
                    tint: Color32::WHITE,
                },
                handle.clone(),
                MAX_PIXELS / 2,
            ));
        }
        trim(&mut cache);
        assert_eq!(cache.frames.len(), 2);
        assert_eq!(cache.frames.front().unwrap().0.source, 1);
        for source in 0..10 {
            cache
                .sources
                .push_back((source, Arc::new(ColorImage::filled([1, 1], Color32::BLUE))));
        }
        trim(&mut cache);
        assert_eq!(cache.sources.len(), MAX_ENTRIES);
        assert_eq!(cache.sources.front().unwrap().0, 2);
    }

    #[test]
    fn cache_reuses_colors_separates_regions_and_evicts() {
        let mut png = std::io::Cursor::new(vec![]);
        image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            4,
            4,
            image::Rgba([0, 0, 255, 128]),
        ))
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
        let encoded = base64::engine::general_purpose::STANDARD.encode(png.into_inner());
        let ctx = egui::Context::default();
        let first = texture(&ctx, &encoded, Color32::RED, Color32::WHITE).unwrap();
        assert_eq!(
            first.id(),
            texture(&ctx, &encoded, Color32::RED, Color32::WHITE)
                .unwrap()
                .id()
        );
        assert_eq!(size(&ctx, &encoded), Some([4, 4]));
        assert_ne!(
            first.id(),
            texture(&ctx, &encoded, Color32::GREEN, Color32::WHITE)
                .unwrap()
                .id()
        );
        for i in 0..20 {
            let _ = texture(&ctx, &encoded, Color32::from_rgb(i, 0, 0), Color32::WHITE).unwrap();
        }
        ctx.data(|d| {
            let cache = d.get_temp::<Cache>(cache_id()).unwrap();
            assert_eq!(cache.frames.len(), MAX_ENTRIES);
            assert_eq!(cache.sources.len(), 1);
        });
        assert!(texture(&ctx, "bad image", Color32::RED, Color32::WHITE).is_none());
    }
}
