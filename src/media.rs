//! Image placement and source-space masks; video frames use the same preparation path.
use crate::{project::OverlayAnim, timing::ClipTiming};
use egui::{Pos2, Rect, Vec2};
use serde::{Deserialize, Serialize};
use std::{
    hash::{Hash, Hasher},
    sync::Arc,
};

pub(crate) const ENTRANCE_SECONDS: f32 = 0.8;
pub(crate) const EXIT_SECONDS: f32 = 0.3;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) enum Exit {
    #[default]
    Fade,
    Shrink,
    Wipe,
    Cut,
}

impl Exit {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

pub(crate) struct Animation {
    pub scale: f32,
    pub alpha: f32,
    pub reveal: f32,
}

pub(crate) fn active_timing(entrance: OverlayAnim, exit: Exit, timing: &ClipTiming) -> ClipTiming {
    ClipTiming {
        entrance: if entrance == OverlayAnim::Cut {
            0.0
        } else {
            timing.entrance
        },
        animate_out: timing.animate_out && exit != Exit::Cut,
        ..timing.clone()
    }
}

pub(crate) fn animation(
    entrance: OverlayAnim,
    exit: Exit,
    [start, end]: [f32; 2],
    time: f32,
    timing: Option<&ClipTiming>,
) -> Animation {
    let (intro, outro) = if let Some(timing) = timing {
        let sample = active_timing(entrance, exit, timing).sample(start, end, time, 1.0);
        (sample.intro, sample.alpha)
    } else {
        (
            ((time - start) / ENTRANCE_SECONDS).clamp(0.0, 1.0),
            ((end - time) / EXIT_SECONDS).clamp(0.0, 1.0),
        )
    };
    let arrive = 1.0 - (1.0 - intro).powi(3);
    let (mut scale, alpha_in, mut reveal) = match entrance {
        OverlayAnim::Fade => (1.0, intro, 1.0),
        OverlayAnim::Grow => (0.6 + 0.4 * arrive, intro, 1.0),
        OverlayAnim::Wipe => (1.0, (intro * 4.0).min(1.0), arrive),
        OverlayAnim::Cut => (1.0, 1.0, 1.0),
    };
    let alpha_out = match exit {
        Exit::Fade => outro,
        Exit::Shrink => {
            scale *= 0.6 + 0.4 * (1.0 - (1.0 - outro).powi(3));
            outro
        }
        Exit::Wipe => {
            reveal = reveal.min(1.0 - (1.0 - outro).powi(3));
            (outro * 4.0).min(1.0)
        }
        Exit::Cut => 1.0,
    };
    Animation {
        scale,
        alpha: alpha_in.min(alpha_out),
        reveal,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Fit {
    #[default]
    Stretch,
    Contain,
    Cover,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ColorKey {
    pub color: [u8; 3],
    pub tolerance: f32,
    pub softness: f32,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) enum LeaderStyle {
    #[default]
    Off,
    Solid,
    MovingDashes,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct CalloutFrame {
    pub visible: bool,
    pub color: [u8; 3],
    pub width: f32,
    pub leader: LeaderStyle,
    pub screen_anchor: [f32; 2],
    pub map_anchor: Option<[f64; 2]>,
}

impl Default for CalloutFrame {
    fn default() -> Self {
        Self {
            visible: false,
            color: [255; 3],
            width: 3.0,
            leader: LeaderStyle::Off,
            screen_anchor: [0.5, 0.85],
            map_anchor: None,
        }
    }
}

impl CalloutFrame {
    pub(crate) fn enabled(&self) -> bool {
        self.visible || self.leader != LeaderStyle::Off
    }

    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MediaStyle {
    pub warp: crate::warp::Warp,
    #[serde(skip_serializing_if = "CalloutFrame::is_default")]
    pub(crate) callout_frame: CalloutFrame,
    #[serde(skip_serializing_if = "Exit::is_default")]
    pub(crate) exit: Exit,
    pub fit: Fit,
    pub video: Option<crate::video::VideoClip>,
    pub screen: bool,
    pub pos: [f32; 2],
    pub width: f32,
    pub height: f32,
    pub crop: [f32; 4],
    pub key: Option<ColorKey>,
    pub mask: Vec<[f32; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) person_matte: Option<std::sync::Arc<str>>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(crate) video_people_matte: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) prepared_people_matte:
        Option<std::sync::Arc<crate::person_matte::sequence::Sequence>>,
    pub invert: bool,
    /// Feather distance in source pixels, after crop; independent of output resolution.
    pub feather: f32,
}
impl Default for MediaStyle {
    fn default() -> Self {
        Self {
            warp: Default::default(),
            callout_frame: Default::default(),
            exit: Default::default(),
            fit: Fit::default(),
            video: None,
            screen: false,
            pos: [0.5, 0.5],
            width: 0.5,
            height: 0.5,
            crop: [0.0, 0.0, 1.0, 1.0],
            key: None,
            mask: vec![],
            person_matte: None,
            video_people_matte: false,
            prepared_people_matte: None,
            invert: false,
            feather: 0.0,
        }
    }
}
impl MediaStyle {
    pub fn normalize(&mut self) {
        self.warp.normalize();
        if let Some(video) = &mut self.video {
            video.normalize();
            self.person_matte = None;
        } else {
            self.video_people_matte = false;
            self.prepared_people_matte = None;
        }
        let fix = |v: &mut f32, lo: f32, hi: f32, d: f32| {
            *v = if v.is_finite() { v.clamp(lo, hi) } else { d }
        };
        for v in &mut self.pos {
            fix(v, -2.0, 3.0, 0.5);
        }
        fix(&mut self.width, 0.01, 4.0, 0.5);
        fix(&mut self.height, 0.01, 4.0, 0.5);
        fix(&mut self.feather, 0.0, 200.0, 0.0);
        fix(&mut self.callout_frame.width, 0.5, 40.0, 3.0);
        for (v, default) in self.callout_frame.screen_anchor.iter_mut().zip([0.5, 0.85]) {
            fix(v, -2.0, 3.0, default);
        }
        self.callout_frame.map_anchor = self
            .callout_frame
            .map_anchor
            .filter(|anchor| anchor.iter().all(|v| v.is_finite()))
            .map(|[lon, lat]| {
                [
                    ((lon + 180.0).rem_euclid(360.0)) - 180.0,
                    lat.clamp(-85.0, 85.0),
                ]
            });
        for (i, v) in self.crop.iter_mut().enumerate() {
            fix(v, 0.0, 1.0, if i < 2 { 0.0 } else { 1.0 });
        }
        self.crop[0] = self.crop[0].min(0.99);
        self.crop[1] = self.crop[1].min(0.99);
        self.crop[2] = self.crop[2].max(self.crop[0] + 0.01);
        self.crop[3] = self.crop[3].max(self.crop[1] + 0.01);
        self.mask.truncate(256);
        for point in &mut self.mask {
            for v in point {
                fix(v, 0.0, 1.0, 0.5);
            }
        }
        if let Some(key) = &mut self.key {
            fix(&mut key.tolerance, 0.0, 1.0, 0.1);
            fix(&mut key.softness, 0.0, 1.0, 0.1);
        }
    }
    /// Visible quad and texture range after contain/cover; aspect is source height / width after crop.
    pub fn screen_base_geometry(
        &self,
        rect: Rect,
        rotation: f32,
        scale: f32,
        aspect: f32,
    ) -> ([Pos2; 4], Rect) {
        let mut display = self.clone();
        let mut uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        let box_aspect = rect.height() * self.height / (rect.width() * self.width);
        if self.fit == Fit::Contain {
            if aspect < box_aspect {
                display.height = self.width * rect.width() / rect.height() * aspect;
            } else {
                display.width = self.height * rect.height() / rect.width() / aspect;
            }
        } else if self.fit == Fit::Cover {
            if aspect < box_aspect {
                let width = aspect / box_aspect;
                uv.min.x = (1.0 - width) / 2.0;
                uv.max.x = 1.0 - uv.min.x;
            } else {
                let height = box_aspect / aspect;
                uv.min.y = (1.0 - height) / 2.0;
                uv.max.y = 1.0 - uv.min.y;
            }
        }
        (display.screen_corners(rect, rotation, scale), uv)
    }
    pub fn screen_geometry(
        &self,
        rect: Rect,
        rotation: f32,
        scale: f32,
        aspect: f32,
    ) -> ([Pos2; 4], Rect) {
        let ([tl, tr, _, bl], uv) = self.screen_base_geometry(rect, rotation, scale, aspect);
        (
            self.warp
                .corners
                .map(|p| tl + (tr - tl) * p[0] + (bl - tl) * p[1]),
            uv,
        )
    }
    pub fn screen_corners(&self, rect: Rect, rotation: f32, scale: f32) -> [Pos2; 4] {
        let center = rect.min + rect.size() * Vec2::from(self.pos);
        let half = rect.size() * Vec2::new(self.width, self.height) * scale / 2.0;
        let (sin, cos) = rotation.to_radians().sin_cos();
        [
            Vec2::new(-half.x, -half.y),
            Vec2::new(half.x, -half.y),
            half,
            Vec2::new(-half.x, half.y),
        ]
        .map(|v| center + Vec2::new(v.x * cos - v.y * sin, v.x * sin + v.y * cos))
    }
}

pub(crate) fn effect_icon(p: &egui::Painter, r: Rect, entrance: OverlayAnim, exit: Exit,
    t: f32, ink: egui::Color32, leaving: bool) {
    let cut = entrance == OverlayAnim::Cut && exit == Exit::Cut;
    if cut && t < 1. && ((t < 0.5) != leaving) { return; }
    let time = if t == 1. { 1. } else if leaving {
        2. - (1. - t) * EXIT_SECONDS
    } else {
        t * ENTRANCE_SECONDS
    };
    let fx = animation(entrance, exit, [0., 2.], time, None);
    let frame = Rect::from_center_size(r.center(), r.size() * fx.scale);
    let mut clip = frame;
    clip.max.x = frame.left() + frame.width() * fx.reveal;
    crate::inspector::image_symbol(&p.with_clip_rect(clip.intersect(p.clip_rect())),
        frame, ink.gamma_multiply(fx.alpha));
}

pub(crate) fn callout_inspector(ui: &mut egui::Ui, style: &mut MediaStyle, center: [f64; 2]) {
    let frame = &mut style.callout_frame;
    ui.collapsing("Callout frame and leader", |ui| {
        ui.checkbox(&mut frame.visible, "Show frame");
        crate::inspector::named_grid(ui, &mut frame.leader, &[
            (LeaderStyle::Off, "No leader"), (LeaderStyle::Solid, "Solid"),
            (LeaderStyle::MovingDashes, "Moving dashes"),
        ], |p, r, style, _, t, _, ink| {
            let start = r.left_bottom();
            let end = r.right_top();
            p.circle_filled(start, 2., ink);
            p.circle_stroke(end, 2., (1.4, ink));
            match style {
                LeaderStyle::Off => (),
                LeaderStyle::Solid => { p.line_segment([start, end], (1.5, ink)); }
                LeaderStyle::MovingDashes => {
                    for i in -1..5 {
                        let x = (i as f32 + (t * 2.).fract()) / 5.;
                        if x + 0.12 > 0. {
                            p.line_segment([start.lerp(end, x.max(0.)), start.lerp(end, (x + 0.12).min(1.))], (1.5, ink));
                        }
                    }
                }
            }
        });
        if frame.enabled() {
            ui.horizontal(|ui| {
                ui.label("Colour");
                crate::theme::colour_button_srgb(ui, &mut frame.color);
            });
            ui.add(
                egui::DragValue::new(&mut frame.width)
                    .range(0.5..=40.0)
                    .speed(0.2)
                    .prefix("Stroke ")
                    .suffix(" px"),
            );
        }
        if frame.leader == LeaderStyle::Off || !crate::inspector::advanced(ui) {
            return;
        }
        if style.screen {
            for (value, label) in frame
                .screen_anchor
                .iter_mut()
                .zip(["Anchor X ", "Anchor Y "])
            {
                let mut percent = *value * 100.0;
                if ui
                    .add(
                        egui::DragValue::new(&mut percent)
                            .range(-200.0..=300.0)
                            .speed(0.1)
                            .prefix(label)
                            .suffix("%"),
                    )
                    .changed()
                {
                    *value = percent / 100.0;
                }
            }
        } else {
            let [mut lon, mut lat] = frame
                .map_anchor
                .unwrap_or([center[0], (center[1] - 0.1).clamp(-85.0, 85.0)]);
            let longitude = ui.add(
                egui::DragValue::new(&mut lon)
                    .range(-180.0..=180.0)
                    .speed(0.0001)
                    .prefix("Anchor longitude ")
                    .fixed_decimals(5),
            );
            let latitude = ui.add(
                egui::DragValue::new(&mut lat)
                    .range(-85.0..=85.0)
                    .speed(0.0001)
                    .prefix("Anchor latitude ")
                    .fixed_decimals(5),
            );
            if longitude.changed() || latitude.changed() {
                frame.map_anchor = Some([lon, lat]);
            }
        }
    });
}
pub fn prepare(image: image::RgbaImage, style: &MediaStyle) -> image::RgbaImage {
    let mut style = style.clone();
    style.normalize();
    let (w, h) = image.dimensions();
    if w == 0 || h == 0 {
        return image;
    }
    let x = ((style.crop[0] * w as f32).floor() as u32).min(w - 1);
    let y = ((style.crop[1] * h as f32).floor() as u32).min(h - 1);
    let right = ((style.crop[2] * w as f32).ceil() as u32).clamp(x + 1, w);
    let bottom = ((style.crop[3] * h as f32).ceil() as u32).clamp(y + 1, h);
    let mut out = image::imageops::crop_imm(&image, x, y, right - x, bottom - y).to_image();
    let people = style
        .person_matte
        .as_deref()
        .and_then(crate::person_matte::read)
        .map(|mask| image::imageops::resize(&mask, w, h, image::imageops::FilterType::Triangle));
    let size = Vec2::new(out.width() as f32, out.height() as f32);
    let polygon: Vec<_> = style
        .mask
        .iter()
        .map(|p| Pos2::new(p[0] * size.x, p[1] * size.y))
        .collect();
    for (column, row, pixel) in out.enumerate_pixels_mut() {
        let mut alpha = people.as_ref().map_or(1.0, |mask| {
            f32::from(mask.get_pixel(x + column, y + row)[0]) / 255.0
        });
        if let Some(key) = &style.key {
            let distance = pixel.0[..3]
                .iter()
                .zip(key.color)
                .map(|(a, b)| (*a as f32 - b as f32).powi(2))
                .sum::<f32>()
                .sqrt()
                / (255.0 * 3.0f32.sqrt());
            alpha *= if key.softness <= 0.0 {
                (distance > key.tolerance) as u8 as f32
            } else {
                ((distance - key.tolerance) / key.softness).clamp(0.0, 1.0)
            };
        }
        if polygon.len() >= 3 {
            let point = Pos2::new(column as f32 + 0.5, row as f32 + 0.5);
            let inside = crate::region::inside(&polygon, point);
            let mask = if style.feather > 0.0 {
                let distance = polygon
                    .iter()
                    .zip(polygon.iter().cycle().skip(1))
                    .take(polygon.len())
                    .map(|(a, b)| {
                        let ab = *b - *a;
                        let t = if ab.length_sq() > 0.0 {
                            ((point - *a).dot(ab) / ab.length_sq()).clamp(0.0, 1.0)
                        } else {
                            0.0
                        };
                        point.distance(*a + ab * t)
                    })
                    .fold(f32::INFINITY, f32::min);
                (0.5 + (if inside { distance } else { -distance }) / style.feather).clamp(0.0, 1.0)
            } else {
                inside as u8 as f32
            };
            alpha *= if style.invert { 1.0 - mask } else { mask };
        }
        pixel[3] = (pixel[3] as f32 * alpha).round() as u8;
    }
    out
}
pub(crate) enum ColorSample<'a> {
    Image(&'a str),
    Video(Option<(String, Arc<image::RgbaImage>)>),
}

#[derive(Clone)]
struct ColorSamplePreview {
    key: u64,
    pixels: Arc<image::RgbaImage>,
    texture: egui::TextureHandle,
}

impl ColorSample<'_> {
    fn preview(&self, ui: &egui::Ui) -> Option<ColorSamplePreview> {
        use base64::Engine as _;

        let mut hash = std::collections::hash_map::DefaultHasher::new();
        std::mem::discriminant(self).hash(&mut hash);
        match self {
            Self::Image(source) if !source.is_empty() => source.hash(&mut hash),
            Self::Video(Some((key, _))) => key.hash(&mut hash),
            _ => return None,
        }
        let key = hash.finish();
        let id = egui::Id::unique("media color sample preview");
        if let Some(cached) = ui.data_mut(|data| data.get_temp::<ColorSamplePreview>(id))
            && cached.key == key
        {
            return Some(cached);
        }
        let (pixels, video) = match self {
            Self::Image(source) => {
                let bytes = base64::engine::general_purpose::STANDARD
                    .decode(source)
                    .ok()?;
                (
                    Arc::new(image::load_from_memory(&bytes).ok()?.into_rgba8()),
                    false,
                )
            }
            Self::Video(frame) => (frame.as_ref()?.1.clone(), true),
        };
        let scale = (320.0 / pixels.width().max(pixels.height()) as f32).min(1.0);
        let mut thumbnail = image::imageops::resize(
            pixels.as_ref(),
            (pixels.width() as f32 * scale).round().max(1.0) as u32,
            (pixels.height() as f32 * scale).round().max(1.0) as u32,
            image::imageops::FilterType::Nearest,
        );
        if video {
            // The decoder retains RGB under the automatic people matte.
            for pixel in thumbnail.pixels_mut() {
                pixel[3] = 255;
            }
        }
        let texture = ui.ctx().load_texture(
            "Media color sample",
            egui::ColorImage::from_rgba_unmultiplied(
                [thumbnail.width() as usize, thumbnail.height() as usize],
                thumbnail.as_raw(),
            ),
            egui::TextureOptions::NEAREST,
        );
        let preview = ColorSamplePreview {
            key,
            pixels: Arc::new(thumbnail),
            texture,
        };
        ui.data_mut(|data| data.insert_temp(id, preview.clone()));
        Some(preview)
    }
}

#[derive(Clone)]
struct MaskDraft {
    crop: [f32; 4],
    source: u64,
    vertices: Vec<[f32; 2]>,
}

impl MaskDraft {
    fn can_finish(&self) -> bool {
        let area = self
            .vertices
            .iter()
            .zip(self.vertices.iter().cycle().skip(1))
            .map(|([ax, ay], [bx, by])| ax * by - ay * bx)
            .sum::<f32>();
        self.vertices.len() >= 3 && area.abs() > 1e-6
    }
}

fn draw_mask(
    ui: &mut egui::Ui,
    style: &mut MediaStyle,
    layer_id: crate::tracking::LayerId,
    source: &ColorSample<'_>,
) {
    let id = egui::Id::unique((layer_id.0, "polygon mask draft"));
    let mut draft = ui.data_mut(|data| data.get_temp::<MaskDraft>(id));
    let opened = draft.is_none() && ui.button("Draw polygon on source").clicked();
    if !opened && draft.is_none() {
        return;
    }
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    match source {
        ColorSample::Image(png) => png.hash(&mut hash),
        ColorSample::Video(_) => style
            .video
            .as_ref()
            .map(|video| &video.path)
            .hash(&mut hash),
    }
    let source_key = hash.finish();
    if opened {
        draft = Some(MaskDraft {
            crop: style.crop,
            source: source_key,
            vertices: Vec::new(),
        });
    }
    let Some(mut draft) = draft else { return };
    if draft.crop != style.crop || draft.source != source_key {
        ui.data_mut(|data| data.remove::<MaskDraft>(id));
        return;
    }
    if let Some(preview) = source.preview(ui) {
        let [left, top, right, bottom] = draft.crop;
        let uv = Rect::from_min_max(Pos2::new(left, top), Pos2::new(right, bottom));
        let size = preview.texture.size_vec2() * uv.size();
        let size = size * (ui.available_width() / size.x).min(1.0);
        let response = ui
            .add(
                egui::Image::new((preview.texture.id(), size))
                    .uv(uv)
                    .sense(egui::Sense::click()),
            )
            .on_hover_cursor(egui::CursorIcon::Crosshair);
        let rect = response.rect;
        if response.clicked()
            && draft.vertices.len() < 256
            && rect.is_positive()
            && let Some(point) = response.interact_pointer_pos()
        {
            let uv = ((point - rect.min) / rect.size()).clamp(Vec2::ZERO, Vec2::splat(1.0));
            if draft.vertices.last() != Some(&[uv.x, uv.y]) {
                draft.vertices.push([uv.x, uv.y]);
            }
        }
        let points: Vec<_> = draft
            .vertices
            .iter()
            .map(|[x, y]| rect.min + rect.size() * Vec2::new(*x, *y))
            .collect();
        if points.len() >= 2 {
            ui.painter().add(egui::Shape::line(
                points.clone(),
                egui::Stroke::new(2.0, egui::Color32::WHITE),
            ));
        }
        for point in points {
            ui.painter().circle_filled(point, 3.0, egui::Color32::WHITE);
        }
    } else {
        ui.weak("Source frame unavailable.");
    }
    let mut done = false;
    ui.horizontal(|ui| {
        if ui
            .add_enabled(
                !draft.vertices.is_empty(),
                egui::Button::new("Remove last point"),
            )
            .clicked()
        {
            draft.vertices.pop();
        }
        if ui
            .add_enabled(draft.can_finish(), egui::Button::new("Finish mask"))
            .clicked()
        {
            style.mask.clone_from(&draft.vertices);
            done = true;
        }
        if ui.button("Cancel").clicked() {
            done = true;
        }
    });
    ui.data_mut(|data| {
        if done {
            data.remove::<MaskDraft>(id);
        } else {
            data.insert_temp(id, draft);
        }
    });
}

fn sample_color(pixels: &image::RgbaImage, rect: Rect, pos: Pos2) -> Option<[u8; 3]> {
    if !rect.contains(pos) || !rect.is_positive() {
        return None;
    }
    let uv = (pos - rect.min) / rect.size();
    let x = ((uv.x * pixels.width() as f32) as u32).min(pixels.width().checked_sub(1)?);
    let y = ((uv.y * pixels.height() as f32) as u32).min(pixels.height().checked_sub(1)?);
    let [r, g, b, _] = pixels.get_pixel(x, y).0;
    Some([r, g, b])
}

pub(crate) fn inspector(
    ui: &mut egui::Ui,
    style: &mut MediaStyle,
    aspect: f32,
    frame: [u32; 2],
    physical: bool,
    (tracks, time, seek): (&mut crate::media_motion::Tracks, f32, &mut Option<f32>),
    (layer_id, color_sample): (crate::tracking::LayerId, ColorSample<'_>),
) {
    if !physical {
        ui.checkbox(&mut style.screen, "Fix media to screen");
    }
    if style.screen || physical {
        crate::inspector::named_grid(ui, &mut style.fit, &[
            (Fit::Stretch, "Stretch"), (Fit::Contain, "Fit"), (Fit::Cover, "Fill"),
        ], |p, r, fit, _, _, grey, ink| {
            p.rect_stroke(r, 2., (1., grey), egui::StrokeKind::Inside);
            let size = match fit {
                Fit::Stretch => r.size(),
                Fit::Contain => Vec2::new(r.width(), r.height() * 0.6),
                Fit::Cover => Vec2::new(r.width() / 0.6, r.height()),
            };
            crate::inspector::image_symbol(&p.with_clip_rect(r.intersect(p.clip_rect())),
                Rect::from_center_size(r.center(), size), ink);
        });
    }
    if style.screen && !physical {
        use crate::inspector::property_value;
        use crate::media_motion::{FRAME_POSITION, FRAME_SIZE};
        if crate::inspector::advanced(ui) {
            property_value(
                ui,
                "Horizontal %",
                &mut style.pos[0],
                &mut tracks.frame_x,
                time,
                (FRAME_POSITION, 100., false),
                seek,
            );
            property_value(
                ui,
                "Vertical %",
                &mut style.pos[1],
                &mut tracks.frame_y,
                time,
                (FRAME_POSITION, 100., false),
                seek,
            );
        }
        property_value(
            ui,
            "Frame width %",
            &mut style.width,
            &mut tracks.frame_width,
            time,
            (FRAME_SIZE, 100., false),
            seek,
        );
        property_value(
            ui,
            "Frame height %",
            &mut style.height,
            &mut tracks.frame_height,
            time,
            (FRAME_SIZE, 100., false),
            seek,
        );
        if ui.button("Match source aspect").clicked() {
            let size = Vec2::new(frame[0] as f32, frame[1] as f32);
            let height = tracks.frame_width.sample(time, style.width) * size.x / size.y
                * aspect
                * (style.crop[3] - style.crop[1])
                / (style.crop[2] - style.crop[0]);
            tracks.frame_height.edit(
                time,
                height.clamp(*FRAME_SIZE.start(), *FRAME_SIZE.end()),
                &mut style.height,
            );
        }
    }
    if crate::inspector::advanced(ui) {
        crate::warp::inspector(ui, &mut style.warp);
    }
    ui.collapsing("Crop and masks", |ui| {
        for (i, label) in ["Left", "Top", "Right", "Bottom"].into_iter().enumerate() {
            crate::theme::labeled(ui, label, |ui| {
                ui.add(egui::Slider::new(&mut style.crop[i], 0.0..=1.0))
            });
        }
        let mut keyed = style.key.is_some();
        if ui.checkbox(&mut keyed, "Colour key").changed() {
            style.key = keyed.then_some(ColorKey {
                color: [0, 255, 0],
                tolerance: 0.1,
                softness: 0.1,
            });
        }
        if let Some(key) = &mut style.key {
            crate::theme::colour_button_srgb(ui, &mut key.color);
            crate::theme::labeled(ui, "Tolerance", |ui| {
                ui.add(egui::Slider::new(&mut key.tolerance, 0.0..=1.0))
            });
            crate::theme::labeled(ui, "Softness", |ui| {
                ui.add(egui::Slider::new(&mut key.softness, 0.0..=1.0))
            });
            ui.collapsing("Sample source colour", |ui| {
                let Some(preview) = color_sample.preview(ui) else {
                    ui.weak("Source frame unavailable.");
                    return;
                };
                let size = preview.texture.size_vec2();
                let size = size * (ui.available_width() / size.x).min(1.0);
                let response = ui
                    .add(egui::Image::new((preview.texture.id(), size)).sense(egui::Sense::click()))
                    .on_hover_cursor(egui::CursorIcon::Crosshair);
                if response.clicked()
                    && let Some(pos) = response.interact_pointer_pos()
                    && let Some(color) = sample_color(&preview.pixels, response.rect, pos)
                {
                    key.color = color;
                }
            });
        }
        draw_mask(ui, style, layer_id, &color_sample);
        if style.mask.is_empty() && ui.button("Add polygon mask").clicked() {
            style.mask = vec![[0.1, 0.1], [0.9, 0.1], [0.9, 0.9], [0.1, 0.9]];
        }
        if !style.mask.is_empty() {
            ui.checkbox(&mut style.invert, "Invert polygon");
            crate::theme::labeled(ui, "Edge softness", |ui| {
                ui.add(egui::Slider::new(&mut style.feather, 0.0..=200.0))
            });
            if crate::inspector::advanced(ui) {
                let mut remove = None;
                for (i, p) in style.mask.iter_mut().enumerate() {
                    ui.push_id(i, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(format!("{}", i + 1));
                            ui.add(
                                egui::DragValue::new(&mut p[0])
                                    .speed(0.005)
                                    .range(0.0..=1.0),
                            );
                            ui.add(
                                egui::DragValue::new(&mut p[1])
                                    .speed(0.005)
                                    .range(0.0..=1.0),
                            );
                            if ui
                                .small_button(crate::theme::icon::X)
                                .on_hover_text("Remove")
                                .clicked()
                            {
                                remove = Some(i);
                            }
                        });
                    });
                }
                if let Some(i) = remove {
                    style.mask.remove(i);
                }
                if style.mask.len() < 256 && ui.button("Add vertex").clicked() {
                    style.mask.push([0.5, 0.5]);
                }
            }
            if ui.button("Remove polygon mask").clicked() {
                style.mask.clear();
            }
        }
    });
    style.normalize();
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sampled_source_color_keys_the_visible_pixel_without_changing_other_colors() {
        let green = image::Rgba([10, 220, 32, 255]);
        let red = image::Rgba([220, 40, 70, 255]);
        let mut source = image::RgbaImage::from_pixel(2, 1, green);
        source.put_pixel(1, 0, red);
        let rect = Rect::from_min_size(Pos2::new(30.0, 40.0), Vec2::new(100.0, 50.0));
        let color = sample_color(&source, rect, Pos2::new(40.0, 55.0)).unwrap();
        assert_eq!(color, [10, 220, 32]);
        assert_eq!(sample_color(&source, rect, rect.max), Some([220, 40, 70]));
        assert_eq!(sample_color(&source, rect, Pos2::ZERO), None);

        let style = MediaStyle {
            key: Some(ColorKey {
                color,
                tolerance: 0.08,
                softness: 0.1,
            }),
            ..Default::default()
        };
        let keyed = prepare(source, &style);
        assert_eq!(keyed.get_pixel(0, 0)[3], 0);
        assert_eq!(*keyed.get_pixel(1, 0), red);
    }

    #[test]
    fn legacy_transition_samples_and_fitted_media_cuts() {
        for entrance in [OverlayAnim::Fade, OverlayAnim::Grow, OverlayAnim::Wipe] {
            for time in [0.0, 0.1, 0.4, 0.79, 1.0, 2.9, 3.0] {
                let intro = (time / ENTRANCE_SECONDS).clamp(0.0, 1.0);
                let eased = 1.0 - (1.0 - intro).powi(3);
                let (scale, alpha, reveal) = match entrance {
                    OverlayAnim::Fade => (1.0, intro, 1.0),
                    OverlayAnim::Grow => (0.6 + 0.4 * eased, intro, 1.0),
                    OverlayAnim::Wipe => (1.0, (intro * 4.0).min(1.0), eased),
                    OverlayAnim::Cut => unreachable!(),
                };
                let expected = (
                    scale,
                    alpha.min(((3.0 - time) / EXIT_SECONDS).clamp(0.0, 1.0)),
                    reveal,
                );
                let actual = animation(entrance, Exit::Fade, [0.0, 3.0], time, None);
                assert_eq!((actual.scale, actual.alpha, actual.reveal), expected);
            }
        }

        let timing = ClipTiming {
            entrance: 2.0,
            hold: 1.0,
            exit: 1.0,
            ..Default::default()
        };
        let a = animation(OverlayAnim::Cut, Exit::Wipe, [0.0, 4.0], 3.0, Some(&timing));
        let b = animation(OverlayAnim::Cut, Exit::Wipe, [0.0, 8.0], 6.0, Some(&timing));
        assert_eq!(a.reveal, 0.875);
        assert_eq!(a.reveal, b.reveal);
        assert_eq!(a.alpha, 1.0);
        let hold_timing = ClipTiming {
            animate_out: false,
            ..timing
        };
        let held = animation(
            OverlayAnim::Cut,
            Exit::Shrink,
            [0.0, 4.0],
            3.9,
            Some(&hold_timing),
        );
        assert_eq!((held.scale, held.alpha, held.reveal), (1.0, 1.0, 1.0));
        assert_eq!(
            active_timing(OverlayAnim::Cut, Exit::Cut, &hold_timing).duration(1.0),
            1.0
        );
    }
    #[test]
    fn contain_and_cover_preserve_source_aspect() {
        let frame = Rect::from_min_size(Pos2::ZERO, egui::vec2(800.0, 600.0));
        let mut style = MediaStyle {
            screen: true,
            width: 0.5,
            height: 0.5,
            fit: Fit::Contain,
            ..Default::default()
        };
        let (quad, uv) = style.screen_geometry(frame, 0.0, 1.0, 0.5);
        assert_eq!(quad[0], egui::pos2(200.0, 200.0));
        assert_eq!(quad[2], egui::pos2(600.0, 400.0));
        assert_eq!(uv, Rect::from_min_max(Pos2::ZERO, egui::pos2(1.0, 1.0)));
        style.fit = Fit::Cover;
        let (quad, uv) = style.screen_geometry(frame, 0.0, 1.0, 0.5);
        assert_eq!(quad[0], egui::pos2(200.0, 150.0));
        assert!((uv.left() - 1.0 / 6.0).abs() < 1e-5);
        assert!((uv.right() - 5.0 / 6.0).abs() < 1e-5);
    }
    #[test]
    fn mask_uv_roundtrips_through_rotated_fit_and_map() {
        use crate::{
            geo::View,
            project::{Camera, Layer},
        };
        let rect = Rect::from_min_size(egui::pos2(20.0, 30.0), egui::vec2(800.0, 600.0));
        let view = View::new(
            &Camera {
                center: [0.0, 0.0],
                zoom: 8.0,
                bearing: 25.0,
                pitch: 30.0,
            },
            [800.0, 600.0],
            false,
        );
        let mut layer = Layer::new_overlay([0.0, 0.0], String::new(), 0.5, "Mask".into(), 10.0);
        for screen in [true, false] {
            if let Layer::Overlay {
                media, rotation, ..
            } = &mut layer
            {
                media.screen = screen;
                media.fit = Fit::Cover;
                media.warp.corners = [[0.1, 0.0], [0.9, 0.1], [1.1, 1.0], [-0.1, 0.8]];
                *rotation = 37.0;
            }
            let uv = [0.3, 0.6];
            let point = crate::scene::media_point(&view, rect, &layer, uv).unwrap();
            let inverse = crate::scene::media_uv_at(&view, rect, &layer, point).unwrap();
            assert!(
                (uv[0] - inverse[0]).abs() < 1e-4 && (uv[1] - inverse[1]).abs() < 1e-4,
                "{screen}: {inverse:?}"
            );
        }
    }

    #[test]
    fn old_overlays_default_to_map_and_new_settings_roundtrip() {
        let layer = crate::project::Layer::new_overlay(
            [0.0, 0.0],
            String::new(),
            1.0,
            "Image".into(),
            10.0,
        );
        let mut json = serde_json::to_value(layer).unwrap();
        json.as_object_mut().unwrap().remove("media");
        let old: crate::project::Layer = serde_json::from_value(json).unwrap();
        let crate::project::Layer::Overlay { media, .. } = old else {
            panic!()
        };
        assert!(!media.screen);
        assert_eq!(media.crop, [0.0, 0.0, 1.0, 1.0]);
        let style = MediaStyle {
            screen: true,
            mask: vec![[0.0, 0.0], [1.0, 0.0], [0.5, 1.0]],
            ..Default::default()
        };
        let copy: MediaStyle =
            serde_json::from_str(&serde_json::to_string(&style).unwrap()).unwrap();
        assert_eq!(style, copy);
    }

    #[test]
    fn crop_and_key_preserve_foreground() {
        let image = image::RgbaImage::from_fn(4, 2, |x, _| {
            if x < 2 {
                image::Rgba([0, 255, 0, 255])
            } else {
                image::Rgba([255, 0, 0, 255])
            }
        });
        let style = MediaStyle {
            crop: [0.25, 0.0, 1.0, 1.0],
            key: Some(ColorKey {
                color: [0, 255, 0],
                tolerance: 0.05,
                softness: 0.1,
            }),
            ..Default::default()
        };
        let out = prepare(image, &style);
        assert_eq!(out.dimensions(), (3, 2));
        assert_eq!(out.get_pixel(0, 0)[3], 0);
        assert_eq!(out.get_pixel(2, 0)[3], 255);
    }
    #[test]
    fn polygon_inversion_and_feather_use_source_pixels() {
        let image = image::RgbaImage::from_pixel(100, 100, image::Rgba([255; 4]));
        let mut style = MediaStyle {
            mask: vec![[0.25, 0.25], [0.75, 0.25], [0.75, 0.75], [0.25, 0.75]],
            feather: 10.0,
            ..Default::default()
        };
        let out = prepare(image.clone(), &style);
        assert_eq!(out.get_pixel(50, 50)[3], 255);
        assert_eq!(out.get_pixel(0, 0)[3], 0);
        assert!((1..255).contains(&out.get_pixel(26, 50)[3]));
        style.invert = true;
        let out = prepare(image, &style);
        assert_eq!(out.get_pixel(50, 50)[3], 0);
        assert_eq!(out.get_pixel(0, 0)[3], 255);
    }
    #[test]
    fn rotated_screen_quad_uses_frame_coordinates() {
        let style = MediaStyle {
            screen: true,
            pos: [0.5, 0.5],
            width: 0.5,
            height: 0.25,
            ..Default::default()
        };
        let rect = egui::Rect::from_min_size(egui::pos2(20.0, 30.0), egui::vec2(800.0, 600.0));
        let q = style.screen_corners(rect, 90.0, 1.0);
        assert!((q[0].distance(q[1]) - 400.0).abs() < 0.01);
        assert_eq!((q[0] + q[2].to_vec2()) / 2.0, rect.center());
    }
}
