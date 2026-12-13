//! Stable local canvases for existing title, TextFX and callout compositions.
use super::*;
use egui::{Pos2, Rect, vec2};
use openmapvideo_model3d::model_panel::{TextureSnapshots, VectorFrame};
use std::{
    collections::HashMap,
    hash::{Hash, Hasher},
};
pub(super) const REFERENCE: [f32; 2] = [1920., 1080.];
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Layout {
    pub bounds: [f32; 4],
    /// Sampled source screen position; future keys are relative local movement.
    pub origin: [f32; 2],
    pub position_keys: bool,
}
impl Layout {
    pub fn valid(&self) -> bool {
        self.bounds
            .iter()
            .all(|v| v.is_finite() && v.abs() <= 16384.)
            && self
                .origin
                .iter()
                .all(|v| v.is_finite() && v.abs() <= 1000.)
            && (0.01..=8192.).contains(&(self.bounds[2] - self.bounds[0]))
            && (0.01..=8192.).contains(&(self.bounds[3] - self.bounds[1]))
    }
    pub fn rect(&self) -> Rect {
        Rect::from_min_max(
            egui::pos2(self.bounds[0], self.bounds[1]),
            egui::pos2(self.bounds[2], self.bounds[3]),
        )
    }
    fn raster(&self) -> ([u32; 2], f32) {
        let size = self.rect().size();
        let target = (1024. / size.max_elem()).min(4.);
        let ppp = 2f32.powf(target.log2().floor());
        (
            [
                (size.x * ppp).ceil().max(1.) as u32,
                (size.y * ppp).ceil().max(1.) as u32,
            ],
            ppp,
        )
    }
}
pub fn supported(layer: &Layer) -> bool {
    matches!(
        layer,
        Layer::Title { .. } | Layer::TextFx { .. } | Layer::Callout { .. }
    )
}
fn validate(layer: &Layer) -> Result<()> {
    let count = match layer {
        Layer::Title { text, .. } | Layer::TextFx { text, .. } => text.chars().count(),
        Layer::Callout {
            title,
            text,
            chip,
            box_detail,
            icon,
            ..
        } => {
            title.chars().count()
                + text.chars().count()
                + chip.chars().count()
                + box_detail.chars().count()
                + icon.chars().count()
        }
        _ => anyhow::bail!("Unsupported styled attachment"),
    };
    ensure!(count <= 10000, "Attachment text exceeds 10000 characters");
    Ok(())
}
fn origin(layer: &Layer) -> ([f32; 2], bool) {
    match layer {
        Layer::Title { pos, anchor, .. } | Layer::TextFx { pos, anchor, .. } => {
            (*pos, anchor.is_none())
        }
        _ => ([0.5, 0.5], false),
    }
}
pub(super) fn prepared(
    project: &Project,
    index: usize,
    time: f32,
    layout: &Layout,
) -> Result<Layer> {
    ensure!(
        layout.valid() && time.is_finite(),
        "Invalid attachment layout/time"
    );
    let layer = project.layers.get(index).context("Missing styled layer")?;
    validate(layer)?;
    let meta = project.meta(index);
    let mut layer = meta.transform.evaluate(layer, time);
    if let Some([start, end]) = meta.animation_span {
        crate::timeline::set_span(&mut layer, start, end);
    }
    if let Layer::Title {
        origin_top_left, ..
    } = &mut layer
    {
        *origin_top_left = false;
    }
    match &mut layer {
        Layer::Title { pos, anchor, .. } | Layer::TextFx { pos, anchor, .. } => {
            *anchor = None;
            *pos = if layout.position_keys {
                [
                    0.5 + pos[0] - layout.origin[0],
                    0.5 + pos[1] - layout.origin[1],
                ]
            } else {
                [0.5, 0.5]
            };
        }
        Layer::Callout { screen_anchor, .. } => *screen_anchor = Some([0.5, 0.5]),
        _ => unreachable!(),
    }
    Ok(layer)
}
fn input(rect: Rect, ppp: f32) -> egui::RawInput {
    let mut input = egui::RawInput {
        screen_rect: Some(rect),
        max_texture_side: Some(4096),
        ..Default::default()
    };
    input
        .viewports
        .get_mut(&egui::ViewportId::ROOT)
        .unwrap()
        .native_pixels_per_point = Some(ppp);
    input
}
struct Photo {
    source: String,
    handle: egui::TextureHandle,
}
#[derive(Default)]
pub(super) struct Styled {
    ctx: Option<egui::Context>,
    fonts: Vec<(String, u16)>,
    photos: HashMap<u64, Photo>,
    motion_photos: crate::motion::photo::Cache,
    snapshots: TextureSnapshots,
}
impl Styled {
    fn context(&mut self, project: &Project) -> egui::Context {
        let fonts = crate::fonts::used(project);
        let new = self.ctx.is_none();
        let ctx = self.ctx.get_or_insert_with(egui::Context::default).clone();
        if new || self.fonts != fonts {
            ctx.set_fonts(crate::fonts::definitions(&fonts));
            self.fonts = fonts;
        }
        ctx.set_zoom_factor(1.);
        ctx
    }
    fn photo(&mut self, ctx: &egui::Context, layer: &Layer) -> Result<Option<egui::TextureHandle>> {
        use base64::Engine as _;
        let Layer::Callout { photo, .. } = layer else {
            return Ok(None);
        };
        if photo.is_empty() {
            return Ok(None);
        }
        ensure!(
            photo.len() <= 16 * 1024 * 1024,
            "Callout photo exceeds encoded attachment limit"
        );
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        photo.hash(&mut hash);
        let key = hash.finish();
        if let Some(entry) = self.photos.get(&key)
            && *entry.source == **photo
        {
            return Ok(Some(entry.handle.clone()));
        }
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(photo.as_bytes())
            .context("Invalid attachment photo")?;
        let mut reader =
            image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format()?;
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(2048);
        limits.max_image_height = Some(2048);
        limits.max_alloc = Some(32 * 1024 * 1024);
        reader.limits(limits);
        let image = reader
            .decode()
            .context("Cannot decode attachment photo within 2048-pixel limit")?
            .to_rgba8();
        let color = egui::ColorImage::from_rgba_unmultiplied(
            [image.width() as usize, image.height() as usize],
            image.as_raw(),
        );
        if self.photos.len() >= 4
            && let Some(old) = self.photos.keys().next().copied()
        {
            self.photos.remove(&old);
        }
        let handle = ctx.load_texture(
            format!("attachment-photo-{key:x}"),
            color,
            egui::TextureOptions::LINEAR,
        );
        self.photos.insert(
            key,
            Photo {
                source: photo.to_string(),
                handle: handle.clone(),
            },
        );
        Ok(Some(handle))
    }
    pub fn measure(&mut self, project: &Project, index: usize, time: f32) -> Result<Layout> {
        let result = self.measure_inner(project, index, time);
        if result.is_err() {
            *self = Self::default();
        }
        result
    }
    fn measure_inner(&mut self, project: &Project, index: usize, time: f32) -> Result<Layout> {
        ensure!(time.is_finite(), "Invalid attachment layout time");
        let source = project.layers.get(index).context("Missing styled layer")?;
        validate(source)?;
        let evaluated = project.meta(index).transform.evaluate(source, time);
        let (origin, position_keys) = origin(&evaluated);
        let mut layout = Layout {
            bounds: [0., 0., 1., 1.],
            origin,
            position_keys,
        };
        let (s, e) = crate::timeline::span(source, project.duration);
        let [s, e] = project.meta(index).animation_span.unwrap_or([s, e]);
        let mut layers = Vec::new();
        for step in 0..=8 {
            let t = s + (e - s) * (step as f32 / 8.);
            layers.push((prepared(project, index, t, &layout)?, t, false));
        }
        let mut full = prepared(project, index, time, &layout)?;
        crate::timeline::set_span(&mut full, 0., 1000.);
        match &mut full {
            Layer::Title { anim, .. } => *anim = crate::project::TextAnim::None,
            Layer::Callout { anim, loop_fx, .. } => {
                *anim = crate::project::CalloutAnim::None;
                *loop_fx = false;
            }
            _ => {}
        }
        layers.push((full.clone(), 1., true));
        if let Layer::TextFx {
            count: Some(counter),
            ..
        }
        | Layer::Title {
            count: Some(counter),
            ..
        } = &full
        {
            for value in [counter.from, counter.to] {
                let mut variant = full.clone();
                if let Layer::TextFx { count: Some(c), .. } | Layer::Title { count: Some(c), .. } =
                    &mut variant
                {
                    c.from = value;
                    c.to = value;
                }
                layers.push((variant, 1., true));
            }
        }
        let ctx = self.context(project);
        let photo = self.photo(&ctx, source)?;
        let photo = photo.as_ref().map(|h| (h.id(), h.size_vec2()));
        let rect = Rect::from_min_size(Pos2::ZERO, REFERENCE.into());
        let view = crate::geo::View::new(
            &crate::project::Camera {
                center: [0., 0.],
                zoom: 2.,
                pitch: 0.,
                bearing: 0.,
            },
            REFERENCE,
            false,
        );
        let timing = crate::timing::ClipTiming {
            fit: false,
            entrance: 0.,
            hold: 1.,
            exit: 0.,
            animate_out: false,
        };
        let mut output = ctx.run_pass(input(rect, 1.), |ctx| {
            let painter = ctx
                .layer_painter(egui::LayerId::background())
                .with_clip_rect(Rect::from_min_max(
                    egui::pos2(-16384., -16384.),
                    egui::pos2(16384., 16384.),
                ));
            for (layer, t, full) in &layers {
                crate::scene::paint_styled_layer(
                    &painter,
                    &view,
                    rect,
                    *t,
                    layer,
                    if *full {
                        Some(&timing)
                    } else {
                        project.meta.get(index).and_then(|m| m.timing.as_ref())
                    },
                    photo,
                );
            }
        });
        let mut bounds = Rect::NOTHING;
        for shape in &output.shapes {
            let b = shape
                .shape
                .visual_bounding_rect()
                .intersect(shape.clip_rect);
            if b.is_finite() && b.is_positive() {
                bounds |= b;
            }
        }
        let update = self
            .snapshots
            .frame([1, 1], Vec::new(), &output.textures_delta);
        output.textures_delta.clear();
        update?;
        if !bounds.is_positive() {
            bounds = Rect::from_center_size(rect.center(), vec2(32., 32.));
        }
        bounds = bounds.expand(4.);
        layout.bounds = [bounds.min.x, bounds.min.y, bounds.max.x, bounds.max.y];
        ensure!(
            layout.valid(),
            "Styled attachment bounds exceed 8192 pixels; reduce text size or movement"
        );
        Ok(layout)
    }
    pub fn frame(
        &mut self,
        project: &Project,
        index: usize,
        time: f32,
        layout: &Layout,
    ) -> Result<Arc<VectorFrame>> {
        let result = self.frame_inner(project, index, time, layout);
        if result.is_ok() {
            return result;
        }
        // Reclaim accumulated glyph sizes before reporting a bounded content failure.
        *self = Self::default();
        let result = self.frame_inner(project, index, time, layout);
        if result.is_err() {
            *self = Self::default();
        }
        result
    }
    fn frame_inner(
        &mut self,
        project: &Project,
        index: usize,
        time: f32,
        layout: &Layout,
    ) -> Result<Arc<VectorFrame>> {
        let layer = prepared(project, index, time, layout)?;
        let (_, ppp) = layout.raster();
        let ctx = self.context(project);
        let photo = self.photo(&ctx, &layer)?;
        let photo = photo.as_ref().map(|h| (h.id(), h.size_vec2()));
        let rect = Rect::from_min_size(Pos2::ZERO, REFERENCE.into());
        let view = crate::geo::View::new(
            &crate::project::Camera {
                center: [0., 0.],
                zoom: 2.,
                pitch: 0.,
                bearing: 0.,
            },
            REFERENCE,
            false,
        );
        let meta = project.meta.get(index);
        let motion = meta.map_or_else(Default::default, |m| {
            m.styled_motion(&layer, project.duration, time)
        });
        let matte = match (&layer, photo) {
            (Layer::Callout { photo: source, .. }, Some((id, _))) if motion.needs_photo_maps() => {
                self.motion_photos.for_photo(
                    &ctx,
                    id,
                    source,
                    motion.needs_plates(),
                    motion.needs_edges(),
                )
            }
            _ => None,
        };
        let mut failed = false;
        let mut output = ctx.run_pass(input(rect, ppp), |ctx| {
            let painter = ctx
                .layer_painter(egui::LayerId::background())
                .with_clip_rect(layout.rect());
            failed = motion
                .paint(&painter, layout.rect(), None, matte, |p| {
                    crate::scene::paint_styled_layer(
                        p,
                        &view,
                        rect,
                        time,
                        &layer,
                        meta.and_then(|m| m.timing.as_ref()),
                        photo,
                    )
                })
                .failed;
        });
        ensure!(!failed, "Motion reveal exceeded its geometry budget");
        let ppp = output.pixels_per_point;
        let size = [
            (layout.rect().width() * ppp).ceil().max(1.) as u32,
            (layout.rect().height() * ppp).ceil().max(1.) as u32,
        ];
        let jobs = ctx.tessellate(std::mem::take(&mut output.shapes), ppp);
        let mut mapped = Vec::new();
        for mut job in jobs {
            let clip = job.clip_rect.intersect(layout.rect());
            if !clip.is_positive() {
                continue;
            }
            job.clip_rect = Rect::from_min_max(
                Pos2::ZERO + (clip.min - layout.rect().min) * ppp,
                Pos2::ZERO + (clip.max - layout.rect().min) * ppp,
            );
            if let egui::epaint::Primitive::Mesh(mesh) = &mut job.primitive {
                for v in &mut mesh.vertices {
                    v.pos = Pos2::ZERO + (v.pos - layout.rect().min) * ppp;
                }
            }
            mapped.push(job);
        }
        let result = self.snapshots.frame(size, mapped, &output.textures_delta);
        output.textures_delta.clear();
        Ok(Arc::new(result?))
    }
}
#[cfg(test)]
#[path = "model_attachment_text_tests.rs"]
mod tests;
