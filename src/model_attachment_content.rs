//! Prepared image/video frames and resident depth-tested content planes.
use super::*;
struct Panel {
    view: Arc<ModelView>,
    double_sided: bool,
    local: DMat4,
    pick_opacity: f32,
    key: Option<u64>,
    frame: Option<Arc<openmapvideo_model3d::model_panel::Frame>>,
    vector: Option<Arc<openmapvideo_model3d::model_panel::VectorFrame>>,
    vector_mode: bool,
    relief: bool,
    target_pixels: usize,
    quad: Option<[egui::Pos2; 4]>,
    active: bool,
}
impl Panel {
    fn bytes(&self) -> usize {
        self.frame.as_ref().map_or(0, |f| f.rgba.len())
            + self
                .vector
                .as_ref()
                .map_or(0, |f| f.byte_cost().unwrap_or(64 * 1024 * 1024 + 1))
    }
}
struct Ready {
    image: Option<Arc<openmapvideo_model3d::model_panel::Frame>>,
    vector: Option<Arc<openmapvideo_model3d::model_panel::VectorFrame>>,
    key: u64,
    matrix: DMat4,
    local: DMat4,
    opacity: f32,
    relief: bool,
}
#[derive(Default)]
pub(crate) struct ContentCache {
    panels: std::collections::HashMap<LayerId, Panel>,
    styled: text::Styled,
    map_layouts: std::collections::HashMap<LayerId, (u64, text::Layout)>,
}
impl ContentCache {
    pub fn prune(&mut self, project: &Project, time: f32) {
        for panel in self.panels.values_mut() {
            panel.quad = None;
            panel.active = false;
        }
        self.map_layouts.retain(|id, _| {
            project.meta.iter().enumerate().any(|(index, meta)| {
                meta.id == *id && crate::map_text::active(project, index).is_some()
            })
        });
        self.panels.retain(|id, _| {
            project.meta.iter().enumerate().any(|(i, m)| {
                m.id == *id
                    && (m.model_attachment.is_some()
                        || crate::map_text::active(project, i).is_some())
                    && !m.hidden
                    && project.layers.get(i).is_some_and(|l| {
                        let (s, e) = crate::timeline::span(l, project.duration);
                        time >= s && time <= e && (time < e || e >= project.duration)
                    })
            })
        });
    }
    pub fn quad(&self, id: LayerId) -> Option<[egui::Pos2; 4]> {
        let panel = self.panels.get(&id)?;
        if panel.view.error().is_some() {
            return None;
        }
        panel.quad
    }
    pub(crate) fn pick_draw(
        &self,
        id: LayerId,
        index: usize,
        matrix: DMat4,
        query: openmapvideo_model3d::model_surface_query::Query,
    ) -> Option<crate::model3d::PanelDraw> {
        let panel = self.panels.get(&id)?;
        if !panel.active || panel.pick_opacity <= 0. {
            return None;
        }
        let matrix = (matrix * panel.local).as_mat4();
        // Homogeneous half-space tests remain conservative across the near plane.
        // Give raster edges one pixel of slack and let the GPU decide coverage.
        let back = if panel.relief { -1. } else { 0. };
        let corners = [0., back].into_iter().flat_map(|z| {
            [[-0.5, -0.5], [0.5, -0.5], [0.5, 0.5], [-0.5, 0.5]]
                .map(|[x, y]| matrix * glam::Vec4::new(x, y, z, 1.))
        });
        for axis in 0..2 {
            let center = query.ndc[axis] as f32;
            let margin = 2. / query.size[axis] as f32;
            if corners.clone().all(|p| p[axis] < (center - margin) * p.w)
                || corners.clone().all(|p| p[axis] > (center + margin) * p.w)
            {
                return None;
            }
        }
        Some(crate::model3d::PanelDraw {
            index,
            matrix,
            texture: panel.view.panel_material_view()?,
            double_sided: panel.double_sided,
            opacity: panel.pick_opacity,
            relief: panel.relief,
        })
    }
    pub fn pixels(&self) -> usize {
        self.panels.values().map(|p| p.target_pixels).sum()
    }
    pub fn error(&self) -> Option<String> {
        self.panels
            .values()
            .filter(|p| p.active)
            .find_map(|p| p.view.error())
    }
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        project: &Project,
        index: usize,
        time: f32,
        placement: Evaluated,
        view: &crate::geo::View,
        video: &crate::video::Cache,
        rect: egui::Rect,
        pixels: usize,
        occupied: usize,
    ) -> Result<Option<openmapvideo_model3d::model_canvas::ContentDraw>> {
        use base64::Engine as _;
        use std::hash::{Hash, Hasher};
        let meta = project.meta(index);
        let attachment = meta
            .model_attachment
            .as_ref()
            .context("Missing attachment")?;
        if project.layers.get(index).is_some_and(text::supported) {
            let layout = attachment
                .settings
                .layout
                .as_ref()
                .context("Fit content to create a saved text layout")?;
            let camera = view
                .model_to_clip(placement.anchor)
                .context("Attachment anchor is outside the map")?;
            return self
                .draw_text(
                    project,
                    index,
                    time,
                    layout,
                    camera * placement.plane,
                    attachment.settings.double_sided,
                    false,
                    placement.opacity,
                    rect,
                    pixels,
                    occupied,
                )
                .map(Some);
        }
        if let Some(Layer::Region(r)) = project.layers.get(index)
            && let Some(patch) = &r.surface
        {
            // A reflected node reverses the UV winding. Mirror both texture and
            // geometry so the authored front face keeps the correct culling.
            let mirror = placement.plane.determinant() < 0.;
            let local = if mirror {
                DMat4::from_scale(DVec3::new(-1., 1., 1.))
            } else {
                DMat4::IDENTITY
            };
            let key = patch.content_key(r.fill, mirror);
            let previous = self.panels.get(&meta.id);
            ensure!(
                previous.is_some() || self.panels.len() < 32,
                "Model viewport exceeds 32 content planes"
            );
            ensure!(
                occupied
                    .saturating_add(
                        self.pixels()
                            .saturating_sub(previous.map_or(0, |p| p.target_pixels))
                    )
                    .saturating_add(pixels)
                    <= 32 * 1024 * 1024,
                "Model/attachment depth targets exceed 32 megapixels"
            );
            let frame = if let Some(panel) = previous
                && panel.key == Some(key)
                && let Some(frame) = &panel.frame
            {
                frame.clone()
            } else {
                Arc::new(patch.frame(r.fill, mirror)?)
            };
            let other_bytes = self
                .panels
                .iter()
                .filter(|(id, _)| **id != meta.id)
                .map(|(_, p)| p.bytes())
                .sum::<usize>();
            ensure!(
                frame.rgba.len() <= (64usize * 1024 * 1024).saturating_sub(other_bytes),
                "Attachment frames exceed 64 MiB"
            );
            let camera = view
                .model_to_clip(placement.anchor)
                .context("Region is outside the map")?;
            return Ok(Some(self.publish(
                meta.id,
                attachment.settings.double_sided,
                Ready {
                    image: Some(frame),
                    vector: None,
                    key,
                    matrix: camera * placement.plane * local,
                    local,
                    opacity: placement.opacity,
                    relief: false,
                },
                rect,
                pixels,
            )?));
        }
        let Some(Layer::Overlay {
            media,
            png_base64,
            start,
            end,
            opacity,
            rotation,
            anim,
            ..
        }) = project.layers.get(index)
        else {
            anyhow::bail!("Unsupported attachment content");
        };
        let clock = meta.animation_span.unwrap_or([*start, *end]);
        let crate::media::Animation {
            scale,
            alpha,
            reveal,
        } = crate::media::animation(*anim, media.exit, clock, time, meta.timing.as_ref());
        let (rotation, opacity) = meta.media_motion.orientation(time, *rotation, *opacity);
        let opacity = placement.opacity * opacity * alpha;
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        let source = if let Some(clip) = &media.video {
            let Some((key, image)) = video.frame(
                &clip.path,
                clip.source_time(*start, time),
                media.video_people_matte,
                media.prepared_people_matte.as_deref(),
            ) else {
                return Ok(None);
            };
            key.hash(&mut hash);
            Some(image)
        } else {
            png_base64.hash(&mut hash);
            None
        };
        serde_json::to_vec(&(
            &media.crop,
            &media.key,
            &media.mask,
            &media.person_matte,
            media.invert,
            media.feather,
            media.fit,
            &media.warp,
        ))?
        .hash(&mut hash);
        (reveal as f64).to_bits().hash(&mut hash);
        if media.fit != crate::media::Fit::Stretch {
            attachment.settings.size.map(f64::to_bits).hash(&mut hash);
        }
        let key = hash.finish();
        let previous = self.panels.get(&meta.id);
        let old_pixels = previous.map_or(0, |p| p.target_pixels);
        ensure!(
            occupied
                .saturating_add(self.pixels().saturating_sub(old_pixels))
                .saturating_add(pixels)
                <= 32 * 1024 * 1024,
            "Model/attachment depth targets exceed 32 megapixels"
        );
        ensure!(
            previous.is_some() || self.panels.len() < 32,
            "Model viewport exceeds 32 content planes"
        );
        let frame = if let Some(panel) = previous
            && !panel.vector_mode
            && panel.key == Some(key)
        {
            panel.frame.clone().unwrap()
        } else {
            let image = if let Some(image) = source {
                (*image).clone()
            } else {
                ensure!(
                    png_base64.len() <= 96 * 1024 * 1024,
                    "Attachment image exceeds encoded budget"
                );
                let bytes = base64::engine::general_purpose::STANDARD
                    .decode(png_base64.as_bytes())
                    .context("Invalid attachment image")?;
                let mut reader =
                    image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format()?;
                let mut limits = image::Limits::default();
                limits.max_image_width = Some(4096);
                limits.max_image_height = Some(4096);
                limits.max_alloc = Some(64 * 1024 * 1024);
                reader.limits(limits);
                reader
                    .decode()
                    .context("Cannot decode attachment image within 4096-pixel/64-MiB limits")?
                    .to_rgba8()
            };
            let image = crate::media::prepare(image, media);
            let image = raster_content(image, media, attachment.settings.size, reveal)?;
            let size = [image.width(), image.height()];
            let rgba: Arc<[u8]> = image.into_raw().into();
            let occupied = self
                .panels
                .iter()
                .filter(|(id, _)| **id != meta.id)
                .map(|(_, p)| p.bytes())
                .sum::<usize>();
            ensure!(
                rgba.len() <= (64usize * 1024 * 1024).saturating_sub(occupied),
                "Attachment frames exceed 64 MiB"
            );
            Arc::new(openmapvideo_model3d::model_panel::Frame { size, rgba })
        };
        let camera = view
            .model_to_clip(placement.anchor)
            .context("Attachment anchor is outside the map")?;
        // Layer entrance and rotation stay on the existing Overlay clock; physical keys are additive.
        let local = DMat4::from_rotation_z((rotation as f64).to_radians())
            * DMat4::from_scale(DVec3::new(scale as f64, scale as f64, 1.));
        Ok(Some(self.publish(
            meta.id,
            attachment.settings.double_sided,
            Ready {
                image: Some(frame),
                vector: None,
                key,
                matrix: camera * placement.plane * local,
                local,
                opacity,
                relief: false,
            },
            rect,
            pixels,
        )?))
    }
    fn publish(
        &mut self,
        id: LayerId,
        double_sided: bool,
        ready: Ready,
        rect: egui::Rect,
        pixels: usize,
    ) -> Result<openmapvideo_model3d::model_canvas::ContentDraw> {
        let vector_mode = ready.vector.is_some();
        let replace = self.panels.get(&id).is_none_or(|p| {
            p.double_sided != double_sided
                || p.vector_mode != vector_mode
                || p.relief != ready.relief
        });
        if replace {
            self.panels.insert(
                id,
                Panel {
                    view: Arc::new(if ready.relief {
                        ModelView::new_vector_relief_panel(double_sided)?
                    } else if vector_mode {
                        ModelView::new_vector_panel(double_sided)?
                    } else {
                        ModelView::new_panel(double_sided)?
                    }),
                    double_sided,
                    key: None,
                    local: DMat4::IDENTITY,
                    pick_opacity: 0.,
                    frame: None,
                    vector: None,
                    vector_mode,
                    relief: ready.relief,
                    target_pixels: 0,
                    quad: None,
                    active: false,
                },
            );
        }
        let panel = self.panels.get_mut(&id).unwrap();
        panel.key = Some(ready.key);
        panel.frame = ready.image.clone();
        panel.vector = ready.vector.clone();
        panel.target_pixels = pixels;
        panel.active = true;
        panel.local = ready.local;
        panel.pick_opacity = ready.opacity;
        panel.quad = None;
        let corners = [[-0.5, 0.5], [0.5, 0.5], [0.5, -0.5], [-0.5, -0.5]]
            .map(|[x, y]| ready.matrix * DVec3::new(x, y, 0.).extend(1.));
        if ready.opacity > 0.
            && corners
                .iter()
                .all(|c| c.is_finite() && c.w > 0. && c.z >= 0. && c.z <= c.w)
        {
            panel.quad = Some(corners.map(|c| {
                rect.min
                    + egui::vec2(
                        ((c.x / c.w + 1.) * 0.5) as f32 * rect.width(),
                        ((1. - c.y / c.w) * 0.5) as f32 * rect.height(),
                    )
            }));
        }
        Ok(openmapvideo_model3d::model_canvas::ContentDraw {
            view: panel.view.clone(),
            camera: ready.matrix.as_mat4(),
            light: Default::default(),
            animation: None,
            shadow: Default::default(),
            image: ready.image,
            vector: ready.vector,
            opacity: ready.opacity,
        })
    }
    fn map_matrix(
        view: &crate::geo::View,
        anchor: crate::geo::LonLat,
        placement: crate::map_text::Placement,
        layout: &text::Layout,
    ) -> Option<DMat4> {
        placement.matrix(
            view,
            anchor,
            layout.rect(),
            egui::pos2(text::REFERENCE[0] * 0.5, text::REFERENCE[1] * 0.5),
        )
    }

    pub fn map_text_matrix(
        &self,
        project: &Project,
        index: usize,
        view: &crate::geo::View,
    ) -> Option<DMat4> {
        let (anchor, placement) = crate::map_text::active(project, index)?;
        let (_, layout) = self.map_layouts.get(&project.meta.get(index)?.id)?;
        Self::map_matrix(view, anchor, placement, layout)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_map_text(
        &mut self,
        project: &Project,
        index: usize,
        time: f32,
        view: &crate::geo::View,
        rect: egui::Rect,
        pixels: usize,
        occupied: usize,
    ) -> Result<Option<openmapvideo_model3d::model_canvas::ContentDraw>> {
        use std::hash::{Hash, Hasher};

        let Some((anchor, placement)) = crate::map_text::active(project, index) else {
            return Ok(None);
        };
        let (start, end) = crate::timeline::span(&project.layers[index], project.duration);
        if time < start || time > end || (time == end && end < project.duration) {
            return Ok(None);
        }
        let meta = project.meta(index);
        let mut layer = project.layers[index].clone();
        if let Layer::Title {
            anchor, map_text, ..
        }
        | Layer::TextFx {
            anchor, map_text, ..
        } = &mut layer
        {
            *anchor = None;
            *map_text = None;
        }
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        serde_json::to_vec(&(
            layer,
            &meta.transform,
            meta.animation_span,
            &meta.timing,
            &meta.motion,
            crate::fonts::used(project),
        ))?
        .hash(&mut hash);
        let key = hash.finish();
        let layout = if let Some((old, layout)) = self.map_layouts.get(&meta.id)
            && *old == key
        {
            layout.clone()
        } else {
            let origin = meta.animation_span.map_or(start, |[origin, _]| origin);
            let layout = self.styled.measure(project, index, origin)?;
            self.map_layouts.insert(meta.id, (key, layout.clone()));
            layout
        };
        let Some(matrix) = Self::map_matrix(view, anchor, placement, &layout) else {
            return Ok(None);
        };
        self.draw_text(
            project,
            index,
            time,
            &layout,
            matrix,
            true,
            placement.relief(),
            1.,
            rect,
            pixels,
            occupied,
        )
        .map(Some)
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_text(
        &mut self,
        project: &Project,
        index: usize,
        time: f32,
        layout: &text::Layout,
        matrix: DMat4,
        double_sided: bool,
        relief: bool,
        opacity: f32,
        rect: egui::Rect,
        pixels: usize,
        occupied: usize,
    ) -> Result<openmapvideo_model3d::model_canvas::ContentDraw> {
        use std::hash::{Hash, Hasher};
        let meta = project.meta(index);
        let old = self.panels.get(&meta.id);
        let old_pixels = old.map_or(0, |p| p.target_pixels);
        ensure!(
            occupied
                .saturating_add(self.pixels().saturating_sub(old_pixels))
                .saturating_add(pixels)
                <= 32 * 1024 * 1024,
            "Model/attachment depth targets exceed 32 megapixels"
        );
        ensure!(
            old.is_some() || self.panels.len() < 32,
            "Model viewport exceeds 32 content planes"
        );
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        serde_json::to_vec(&(
            &project.layers[index],
            &meta.transform,
            meta.animation_span,
            &meta.timing,
            &meta.motion,
            layout,
            time.to_bits(),
            crate::fonts::used(project),
        ))?
        .hash(&mut hash);
        let key = hash.finish();
        let frame = if let Some(old) = old
            && old.vector_mode
            && old.key == Some(key)
        {
            old.vector.clone().unwrap()
        } else {
            self.styled.frame(project, index, time, layout)?
        };
        let bytes = self
            .panels
            .iter()
            .filter(|(id, _)| **id != meta.id)
            .map(|(_, p)| p.bytes())
            .sum::<usize>();
        ensure!(
            frame.byte_cost()? <= (64usize * 1024 * 1024).saturating_sub(bytes),
            "Attachment frames exceed 64 MiB"
        );
        let visible=frame.jobs.iter().any(|job|matches!(&job.primitive,egui::epaint::Primitive::Mesh(mesh) if !mesh.indices.is_empty() && mesh.vertices.iter().any(|v|v.color.a()>0)));
        self.publish(
            meta.id,
            double_sided,
            Ready {
                image: None,
                vector: Some(frame),
                key,
                matrix,
                local: DMat4::IDENTITY,
                opacity: if visible { opacity } else { 0. },
                relief,
            },
            rect,
            pixels,
        )
    }
    #[cfg(test)]
    pub fn stats(&self) -> (usize, usize, usize) {
        (
            self.panels.len(),
            self.panels
                .values()
                .map(|p| p.view.geometry_uploads())
                .sum(),
            self.panels.values().map(|p| p.view.image_updates()).sum(),
        )
    }
}
/// Bake crop/mask, fit, perspective warp and wipe into a bounded content texture.
pub(super) fn raster_content(
    image: image::RgbaImage,
    media: &crate::media::MediaStyle,
    size: [f64; 2],
    reveal: f32,
) -> Result<image::RgbaImage> {
    ensure!(
        image.width() > 0 && image.height() > 0,
        "Empty attachment image"
    );
    if media.fit == crate::media::Fit::Stretch
        && media.warp.corners == crate::warp::UNIT
        && reveal >= 1.
    {
        return Ok(image);
    }
    let source_aspect = image.height() as f64 / image.width() as f64;
    let aspect = size[1] / size[0];
    let (width, height) = if media.fit == crate::media::Fit::Stretch {
        (image.width(), image.height())
    } else {
        let width = (image.width() as f64).max(image.height() as f64 / aspect);
        let height = width * aspect;
        let k = (4096. / width.max(height)).min(1.);
        (
            (width * k).round().max(1.) as u32,
            (height * k).round().max(1.) as u32,
        )
    };
    ensure!(
        width <= 4096 && height <= 4096,
        "Attachment content exceeds image dimensions"
    );
    let projection = crate::warp::Projection::new(media.warp.corners.map(|v| v.map(|x| x as f64)))
        .context("Invalid attachment perspective warp")?;
    let (sx, sy) = match media.fit {
        crate::media::Fit::Stretch => (1., 1.),
        crate::media::Fit::Contain => {
            if source_aspect < aspect {
                (1., source_aspect / aspect)
            } else {
                (aspect / source_aspect, 1.)
            }
        }
        crate::media::Fit::Cover => {
            if source_aspect < aspect {
                (aspect / source_aspect, 1.)
            } else {
                (1., source_aspect / aspect)
            }
        }
    };
    let mut output = image::RgbaImage::new(width, height);
    for (x, y, pixel) in output.enumerate_pixels_mut() {
        let Some([u, v]) = projection.inverse([
            (x as f64 + 0.5) / width as f64,
            (y as f64 + 0.5) / height as f64,
        ]) else {
            continue;
        };
        if !(0.0..=reveal as f64).contains(&u) || !(0.0..=1.0).contains(&v) {
            continue;
        }
        let (u, v) = ((u - 0.5) / sx + 0.5, (v - 0.5) / sy + 0.5);
        if !(0.0..=1.0).contains(&u) || !(0.0..=1.0).contains(&v) {
            continue;
        }
        let (px, py) = (
            u * image.width() as f64 - 0.5,
            v * image.height() as f64 - 0.5,
        );
        let (x0, y0) = (px.floor(), py.floor());
        let (fx, fy) = (px - x0, py - y0);
        let samples = [
            (x0, y0, (1. - fx) * (1. - fy)),
            (x0 + 1., y0, fx * (1. - fy)),
            (x0, y0 + 1., (1. - fx) * fy),
            (x0 + 1., y0 + 1., fx * fy),
        ];
        let mut rgba = [0.; 4];
        for (x, y, k) in samples {
            let color = image.get_pixel(
                x.clamp(0., image.width() as f64 - 1.) as u32,
                y.clamp(0., image.height() as f64 - 1.) as u32,
            );
            for c in 0..4 {
                rgba[c] += color[c] as f64 * k;
            }
        }
        *pixel = image::Rgba(rgba.map(|v| v.round() as u8));
    }
    Ok(output)
}
