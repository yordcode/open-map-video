//! Portable model layers shared by the editor and export renderer.
use eframe::{egui, egui_wgpu::wgpu};
use glam::{DMat4, DVec3};
#[path = "model_panel_pick.rs"]
mod panel_pick;
#[path = "model3d_pick.rs"]
mod picking;
#[path = "model3d_sun.rs"]
mod sunlight;
pub(crate) use panel_pick::PanelDraw;
pub(crate) use picking::pointer_query;
#[cfg(test)]
pub(crate) use sunlight::Preset;
pub use sunlight::Sun;
fn unit_brightness() -> f32 {
    1.
}
use openmapvideo_model3d::{
    model_asset::{Asset, Model},
    model_canvas::ModelView,
    model_texture::Quality,
};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, sync::Arc};
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Shading {
    #[default]
    Diffuse,
    MetallicRoughness,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum UpAxis {
    #[default]
    Y,
    Z,
}

impl UpAxis {
    fn is_default(&self) -> bool {
        *self == Self::Y
    }

    fn to_upright(self) -> DMat4 {
        match self {
            Self::Y => DMat4::IDENTITY,
            Self::Z => DMat4::from_cols(
                DVec3::X.extend(0.),
                (-DVec3::Z).extend(0.),
                DVec3::Y.extend(0.),
                glam::DVec4::W,
            ),
        }
    }

    pub(crate) fn asset_vector(self, upright: DVec3) -> DVec3 {
        self.to_upright().transpose().transform_vector3(upright)
    }

    pub(crate) fn roof(self, bounds: [glam::Vec3; 2]) -> DVec3 {
        let [min, max] = bounds.map(|v| v.as_dvec3());
        let mut point = (min + max) * 0.5;
        match self {
            Self::Y => point.y = max.y,
            Self::Z => point.z = max.z,
        }
        point
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct PhysicalPlacement {
    pub axis_scale: [f64; 3],
    pub offset: [f64; 2],
}

impl Default for PhysicalPlacement {
    fn default() -> Self {
        Self {
            axis_scale: [1.; 3],
            offset: [0.; 2],
        }
    }
}

impl PhysicalPlacement {
    pub const SCALE: std::ops::RangeInclusive<f64> = 0.001..=1000.;
    pub const OFFSET: std::ops::RangeInclusive<f64> = -100000. ..=100000.;

    fn is_default(&self) -> bool {
        *self == Self::default()
    }

    fn valid(self) -> bool {
        self.axis_scale
            .iter()
            .all(|value| Self::SCALE.contains(value))
            && self.offset.iter().all(|value| Self::OFFSET.contains(value))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Layer {
    pub asset: Asset,
    pub anchor: [f64; 2],
    pub elevation: f64,
    pub meters_per_unit: f64,
    pub rotation: [f32; 3],
    #[serde(default, skip_serializing_if = "UpAxis::is_default")]
    pub up_axis: UpAxis,
    #[serde(default, skip_serializing_if = "PhysicalPlacement::is_default")]
    pub(crate) physical_placement: PhysicalPlacement,
    #[serde(default = "unit_brightness")]
    pub brightness: f32,
    #[serde(default, skip_serializing_if = "Quality::is_full")]
    pub texture_quality: Quality,
    #[serde(
        default,
        skip_serializing_if = "crate::model_shadows::Settings::is_default"
    )]
    pub shadows: crate::model_shadows::Settings,
    pub start: f32,
    pub end: f32,
}
impl Layer {
    pub(crate) fn at_anchor(
        asset: Asset,
        model: &Model,
        anchor: [f64; 2],
        view: &crate::geo::View,
        rect: egui::Rect,
    ) -> Self {
        let diagonal = f64::from((model.bounds[1] - model.bounds[0]).length().max(0.0001));
        let meters_per_unit = view
            .model_to_clip(anchor)
            .map(|matrix| {
                let a = matrix * DVec3::ZERO.extend(1.0);
                let b = matrix * DVec3::X.extend(1.0);
                let dx = (b.x / b.w - a.x / a.w) * f64::from(rect.width()) * 0.5;
                let dy = (b.y / b.w - a.y / a.w) * f64::from(rect.height()) * 0.5;
                (120.0 / dx.hypot(dy).max(1e-8) / diagonal).clamp(0.0001, 1_000_000.0)
            })
            .unwrap_or(1.0);
        Self {
            asset,
            anchor,
            meters_per_unit,
            elevation: 0.0,
            rotation: [0.0; 3],
            up_axis: Default::default(),
            physical_placement: Default::default(),
            brightness: 1.0,
            texture_quality: Default::default(),
            shadows: Default::default(),
            start: 0.0,
            end: 5.0,
        }
    }

    pub(crate) fn load_model(&self) -> anyhow::Result<Model> {
        let mut model = self.asset.load_animated()?;
        model.texture_quality = self.texture_quality;
        Ok(model)
    }

    pub fn valid(&self) -> bool {
        self.anchor.iter().all(|v| v.is_finite())
            && self.anchor[1].abs() <= 85.0511
            && self.elevation.is_finite()
            && self.elevation.abs() <= 100000.
            && self.meters_per_unit.is_finite()
            && (0.0001..=1000000.).contains(&self.meters_per_unit)
            && self.rotation.iter().all(|v| v.is_finite())
            && self.physical_placement.valid()
            && self.brightness.is_finite()
            && (0.0..=4.0).contains(&self.brightness)
            && self.shadows.valid()
            && self.start.is_finite()
            && self.end.is_finite()
            && self.start >= 0.
            && self.end > self.start
    }
    pub fn matrix(&self, view: &crate::geo::View) -> Option<DMat4> {
        if !self.valid() {
            return None;
        }
        Some(view.model_to_clip(self.anchor)? * self.placement())
    }
    pub(crate) fn placement(&self) -> DMat4 {
        let [x, y, z] = self.rotation.map(|v| (v as f64).to_radians());
        let [east, north] = self.physical_placement.offset;
        DMat4::from_translation(DVec3::new(east, self.elevation, -north))
            * DMat4::from_rotation_y(y)
            * DMat4::from_rotation_x(x)
            * DMat4::from_rotation_z(z)
            * DMat4::from_scale(
                DVec3::from_array(self.physical_placement.axis_scale) * self.meters_per_unit,
            )
            * self.up_axis.to_upright()
    }

    pub(crate) fn upright_extent(&self, bounds: [glam::Vec3; 2]) -> DVec3 {
        self.up_axis
            .to_upright()
            .transform_vector3((bounds[1] - bounds[0]).as_dvec3())
            .abs()
    }

    pub(crate) fn physical_controls(
        &mut self,
        ui: &mut egui::Ui,
        pose: Option<([glam::Vec3; 2], f64)>,
    ) {
        if crate::inspector::advanced(ui) {
            for (label, offset) in ["East offset", "North offset"]
                .into_iter()
                .zip(&mut self.physical_placement.offset)
            {
                crate::theme::labeled(ui, label, |ui| {
                    ui.add(
                        egui::DragValue::new(offset)
                            .range(PhysicalPlacement::OFFSET)
                            .speed(0.5)
                            .suffix(" m"),
                    )
                });
            }
        }
        if let Some((bounds, meters_per_unit)) = pose {
            let meters = self.upright_extent(bounds) * meters_per_unit;
            for (axis, label) in ["Width", "Height", "Depth"].into_iter().enumerate() {
                let length = meters[axis];
                ui.horizontal(|ui| {
                    ui.label(label);
                    if length > 1e-8 {
                        let factor = &mut self.physical_placement.axis_scale[axis];
                        let mut value = *factor * length;
                        let range = (length * PhysicalPlacement::SCALE.start())
                            ..=(length * PhysicalPlacement::SCALE.end());
                        if ui
                            .add(
                                egui::DragValue::new(&mut value)
                                    .range(range)
                                    .speed(0.2)
                                    .suffix(" m"),
                            )
                            .changed()
                        {
                            *factor = (value / length).clamp(
                                *PhysicalPlacement::SCALE.start(),
                                *PhysicalPlacement::SCALE.end(),
                            );
                        }
                    } else {
                        ui.weak("0 m");
                    }
                });
            }
        }
    }
}
struct Surface {
    camera: crate::project::Camera,
    size: [f32; 2],
    globe: bool,
    mesh: Arc<openmapvideo_model3d::model_surface::Occluder>,
}
struct Entry {
    digest: String,
    encoded: Arc<String>,
    texture_quality: Quality,
    cost: usize,
    target_pixels: usize,
    bounds: Option<[glam::Vec3; 2]>,
    view: Result<Arc<ModelView>, String>,
}
#[derive(Clone, Copy, Default)]
struct FrameAnimation {
    playback: crate::model_playback::Playback,
    origin: f32,
    fireworks: Option<crate::model_fireworks::Settings>,
    surface_effects: crate::model_surface_fx::Settings,
}
#[derive(Default)]
pub struct Cache {
    entries: HashMap<u64, Entry>,
    active: Vec<u64>,
    pending: Vec<openmapvideo_model3d::model_canvas::ContentDraw>,
    panels: crate::model_attachment::ContentCache,
    sun: Sun,
    picker: Option<panel_pick::Picker>,
    pick_ppp: f32,
    frame_time: f32,
    playback: HashMap<u64, FrameAnimation>,
    effect_vertices: Vec<openmapvideo_model3d::model_effect::Vertex>,
    surface: Option<Surface>,
}
impl Cache {
    pub(crate) fn enable_picking(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        self.picker
            .get_or_insert_with(|| panel_pick::Picker::new(device, queue));
    }
    pub fn prune(&mut self, project: &crate::project::Project, time: f32) {
        self.sun = project.sun;
        self.panels.prune(project, time);
        self.frame_time = time;
        self.playback = project
            .layers
            .iter()
            .enumerate()
            .filter_map(|(index, layer)| {
                let crate::project::Layer::Model(model) = layer else {
                    return None;
                };
                let meta = project.meta.get(index);
                Some((
                    index as u64,
                    FrameAnimation {
                        playback: meta
                            .map_or_else(Default::default, |meta| meta.model_motion.playback),
                        origin: meta
                            .and_then(|meta| meta.animation_span)
                            .map_or(model.start, |span| span[0]),
                        fireworks: meta.and_then(|meta| meta.model_motion.fireworks),
                        surface_effects: meta.map_or_else(Default::default, |meta| {
                            meta.model_motion.surface_effects
                        }),
                    },
                ))
            })
            .collect();
        self.active.clear();
        self.pending.clear();
        self.effect_vertices.clear();
        self.entries.retain(|id, _| {
            project.layers.iter().enumerate().any(|(index, l)| {
                matches!(l,crate::project::Layer::Model(m) if time>=m.start && time<=m.end)
                    && !project.hidden(index)
                    && index as u64 == *id
            })
        });
    }
    pub fn paint(
        &mut self,
        id: u64,
        painter: &egui::Painter,
        rect: egui::Rect,
        view: &crate::geo::View,
        layer: &Layer,
        format: Option<wgpu::TextureFormat>,
    ) -> Result<(), String> {
        let matrix = layer.matrix(view);
        if !layer.valid() {
            return Err("Invalid model placement".into());
        }
        let Some(matrix) = matrix else {
            return Ok(());
        };
        let mut light = self.sun.light(layer).map_err(|e| e.to_string())?;
        self.pick_ppp = painter.ctx().pixels_per_point();
        let ppp = f64::from(self.pick_ppp);
        let pixels = (rect.width() as f64 * ppp).ceil() * (rect.height() as f64 * ppp).ceil();
        let occupied_pixels = self
            .entries
            .iter()
            .filter(|(key, _)| **key != id)
            .map(|(_, entry)| entry.target_pixels)
            .sum::<usize>()
            + self.panels.pixels();
        // Include retained targets after a failed draw, even when its shadow is now disabled.
        if !pixels.is_finite()
            || pixels <= 0.
            || (pixels + occupied_pixels as f64) * 9. > 288. * 1024. * 1024.
        {
            return Err("Model depth/shadow targets exceed 32 megapixels (288 MiB)".into());
        }
        format.ok_or_else(|| "Model preview requires the wgpu renderer".to_string())?;
        let replace = self.entries.get(&id).is_none_or(|entry| {
            entry.encoded != layer.asset.glb
                || entry.digest != layer.asset.digest
                || entry.texture_quality != layer.texture_quality
        });
        if replace {
            let occupied = self
                .entries
                .iter()
                .filter(|(key, _)| **key != id)
                .map(|(_, entry)| entry.cost)
                .sum::<usize>();
            if !self.entries.contains_key(&id) && self.entries.len() >= 8 {
                return Err("Model viewport exceeds 8 resident layers".into());
            }
            let mut cost = 0;
            let mut bounds = None;
            let model = layer
                .load_model()
                .and_then(|model| {
                    let mesh_bytes = model
                        .meshes
                        .iter()
                        .flatten()
                        .map(|primitive| {
                            primitive.vertices.len()
                                * std::mem::size_of::<openmapvideo_model3d::model_asset::Vertex>()
                                + primitive.indices.len() * 4
                        })
                        .sum::<usize>();
                    let gpu_bytes = model
                        .instances
                        .iter()
                        .map(|instance| {
                            model.meshes[instance.mesh]
                                .iter()
                                .map(|primitive| {
                                    primitive.vertices.len() * 132 + primitive.indices.len() * 4
                                })
                                .sum::<usize>()
                        })
                        .sum::<usize>();
                    let blend_cpu = model
                        .instances
                        .iter()
                        .map(|instance| {
                            model.meshes[instance.mesh]
                                .iter()
                                .filter(|primitive| {
                                    primitive.alpha
                                        == openmapvideo_model3d::model_asset::AlphaMode::Blend
                                })
                                .map(|primitive| {
                                    primitive.indices.len() / 3
                                        * openmapvideo_model3d::model_render::BLENDED_TRIANGLE_BYTES
                                })
                                .sum::<usize>()
                        })
                        .sum::<usize>();
                    let index_bytes = model
                        .instances
                        .iter()
                        .map(|instance| {
                            model.meshes[instance.mesh]
                                .iter()
                                .map(|part| part.indices.len() * 4)
                                .sum::<usize>()
                        })
                        .sum::<usize>();
                    let animation_reserve = if model.animations.is_some() {
                        model.instances.len()
                            * std::mem::size_of::<openmapvideo_model3d::model_asset::Instance>()
                            * 2
                            + gpu_bytes.saturating_mul(2)
                            + index_bytes
                            + blend_cpu
                    } else {
                        0
                    };
                    let gpu_images = model.gpu_image_bytes()?;
                    cost = animation_reserve
                        + model.instances.len()
                            * std::mem::size_of::<openmapvideo_model3d::model_asset::Instance>()
                        + model
                            .animations
                            .as_ref()
                            .map_or(0, |animation| animation.decoded_bytes())
                        + model.deformation_decoded_bytes()
                        + gpu_images
                        + layer.asset.glb.len()
                        + model.buffers.iter().map(Vec::len).sum::<usize>()
                        + mesh_bytes
                        + gpu_bytes
                        + blend_cpu
                        + model
                            .images
                            .values()
                            .map(|image| image.encoded.len() + image.rgba.len())
                            .sum::<usize>();
                    anyhow::ensure!(
                        cost <= (256usize * 1024 * 1024).saturating_sub(occupied),
                        "Resident model geometry exceeds 256 MiB"
                    );
                    bounds = Some(model.bounds);
                    Ok(Arc::new(ModelView::new(Arc::new(model))))
                })
                .map_err(|error| format!("Model {}: {error:#}", layer.asset.name));
            if cost > (256usize * 1024 * 1024).saturating_sub(occupied) {
                self.entries.remove(&id);
                return Err(format!(
                    "Model {}: Resident model geometry exceeds 256 MiB",
                    layer.asset.name
                ));
            }
            if model.is_err() {
                cost = 0;
            }
            self.entries.insert(
                id,
                Entry {
                    digest: layer.asset.digest.clone(),
                    encoded: layer.asset.glb.clone(),
                    texture_quality: layer.texture_quality,
                    cost,
                    target_pixels: 0,
                    bounds,
                    view: model,
                },
            );
        }
        let model = self.entries[&id].view.as_ref().map_err(Clone::clone)?;
        let animation = self.playback.get(&id).copied().unwrap_or(FrameAnimation {
            origin: layer.start,
            ..Default::default()
        });
        let request = if let Some(clips) = model.animation_clips() {
            let settings = animation.playback;
            let clip = clips.get(settings.clip).ok_or_else(|| {
                format!(
                    "Missing embedded animation clip {}",
                    settings.clip.saturating_add(1)
                )
            })?;
            Some(settings.request(self.frame_time, animation.origin, clip.duration)?)
        } else {
            None
        };
        let bounds = model
            .sampled_bounds(request)
            .map_err(|error| error.to_string())?;
        light.surface = animation.surface_effects.frame(
            bounds,
            self.frame_time - animation.origin,
            layer.up_axis,
        );
        let shadow = crate::model_shadows::request(layer, self.sun, view, bounds)
            .map_err(|error| format!("Model {} shadows: {error:#}", layer.asset.name))?;
        if let Some(fireworks) = animation.fireworks {
            crate::model_fireworks::append(
                &mut self.effect_vertices,
                view,
                layer,
                bounds,
                fireworks,
                animation.origin,
                self.frame_time,
            );
        }
        self.pending
            .push(openmapvideo_model3d::model_canvas::ContentDraw {
                view: model.clone(),
                camera: matrix.as_mat4(),
                light,
                animation: request,
                shadow,
                image: None,
                vector: None,
                opacity: 1.,
            });
        self.entries.get_mut(&id).unwrap().bounds = Some(bounds);
        self.entries.get_mut(&id).unwrap().target_pixels = pixels as usize;
        self.active.push(id);
        Ok(())
    }
    pub fn attachment_quad(&self, id: crate::tracking::LayerId) -> Option<[egui::Pos2; 4]> {
        self.panels.quad(id)
    }
    pub fn attachment_evaluated(
        &self,
        project: &crate::project::Project,
        index: usize,
        time: f32,
        view: &crate::geo::View,
    ) -> anyhow::Result<Option<crate::model_attachment::Evaluated>> {
        crate::model_attachment::evaluate_with(project, index, time, view, |i, layer| {
            self.resident(i, layer)
        })
    }
    pub(crate) fn resident(&self, index: usize, layer: &Layer) -> anyhow::Result<Arc<ModelView>> {
        let entry = self
            .entries
            .get(&(index as u64))
            .ok_or_else(|| anyhow::anyhow!("Parent model is not ready in this viewport"))?;
        anyhow::ensure!(
            entry.digest == layer.asset.digest && entry.encoded == layer.asset.glb,
            "Parent model asset changed"
        );
        entry
            .view
            .as_ref()
            .map(Arc::clone)
            .map_err(|e| anyhow::anyhow!("{e}"))
    }
    pub fn paint_attachments(
        &mut self,
        project: &crate::project::Project,
        time: f32,
        painter: &egui::Painter,
        rect: egui::Rect,
        view: &crate::geo::View,
        video: &crate::video::Cache,
    ) -> Result<(), String> {
        let ppp = painter.ctx().pixels_per_point() as f64;
        let occupied = self.entries.values().map(|entry| entry.target_pixels).sum();
        for (index, meta) in project.meta.iter().take(project.layers.len()).enumerate() {
            let has_map_text = crate::map_text::active(project, index).is_some();
            if meta.model_attachment.is_none() && !has_map_text {
                continue;
            }
            let pixels = if self.pending.is_empty() {
                ((rect.width() as f64 * ppp).ceil() * (rect.height() as f64 * ppp).ceil()) as usize
            } else {
                1
            };
            let draw = if meta.model_attachment.is_some() {
                let Some(evaluated) = self
                    .attachment_evaluated(project, index, time, view)
                    .map_err(|error| format!("Model attachment {}: {error:#}", index + 1))?
                else {
                    continue;
                };
                self.panels
                    .draw(
                        project, index, time, evaluated, view, video, rect, pixels, occupied,
                    )
                    .map_err(|error| format!("Model attachment {}: {error:#}", index + 1))?
            } else {
                self.panels
                    .draw_map_text(project, index, time, view, rect, pixels, occupied)
                    .map_err(|error| format!("Map text {}: {error:#}", index + 1))?
            };
            if let Some(draw) = draw {
                self.pending.push(draw);
            }
        }
        Ok(())
    }
    #[cfg(test)]
    pub fn panel_stats(&self) -> (usize, usize, usize) {
        self.panels.stats()
    }
    pub fn finish(
        &mut self,
        painter: &egui::Painter,
        rect: egui::Rect,
        format: Option<wgpu::TextureFormat>,
        ground: Option<(crate::project::Camera, bool)>,
        ground_mesh: impl FnOnce() -> Result<
            Arc<openmapvideo_model3d::model_surface::Occluder>,
            &'static str,
        >,
    ) -> Result<(), String> {
        self.pick_ppp = painter.ctx().pixels_per_point();
        if self.pending.is_empty() {
            return Ok(());
        }
        let format =
            format.ok_or_else(|| "Model attachments require the wgpu renderer".to_string())?;
        let surface = if let Some((camera, globe)) = ground {
            let mesh = ground_mesh().map_err(|error| format!("Map depth: {error}"))?;
            self.surface = Some(Surface {
                camera,
                size: rect.size().into(),
                globe,
                mesh: mesh.clone(),
            });
            Some(mesh)
        } else {
            self.surface = None;
            None
        };
        painter.add(ModelView::paint_content_group_with_effects(
            rect,
            std::mem::take(&mut self.pending),
            format,
            surface,
            std::mem::take(&mut self.effect_vertices),
        ));
        Ok(())
    }
    #[cfg(test)]
    pub fn shadow_allocations(&self) -> usize {
        self.entries
            .values()
            .filter_map(|entry| entry.view.as_ref().ok())
            .map(|view| view.shadow_allocations())
            .sum()
    }
    #[cfg(test)]
    pub fn view_identity(&self, index: usize) -> Option<usize> {
        self.entries
            .get(&(index as u64))?
            .view
            .as_ref()
            .ok()
            .map(|view| Arc::as_ptr(view) as usize)
    }
    #[cfg(test)]
    pub fn surface_handle(&self) -> Option<Arc<openmapvideo_model3d::model_surface::Occluder>> {
        self.surface.as_ref().map(|surface| surface.mesh.clone())
    }
    #[cfg(test)]
    pub fn surface_identity(&self) -> Option<usize> {
        self.surface
            .as_ref()
            .map(|surface| Arc::as_ptr(&surface.mesh) as usize)
    }
    #[cfg(test)]
    pub fn blend_sorts(&self) -> usize {
        self.entries
            .values()
            .filter_map(|entry| entry.view.as_ref().ok())
            .map(|view| view.blend_sorts())
            .sum()
    }
    #[cfg(test)]
    pub fn texture_uploads(&self) -> usize {
        self.entries
            .values()
            .filter_map(|entry| entry.view.as_ref().ok())
            .map(|view| view.texture_uploads())
            .sum()
    }
    #[cfg(test)]
    pub fn resident_cost(&self, index: usize) -> usize {
        self.entries[&(index as u64)].cost
    }
    #[cfg(test)]
    pub fn surface_uploads(&self) -> usize {
        self.entries
            .values()
            .filter_map(|entry| entry.view.as_ref().ok())
            .map(|view| view.surface_uploads())
            .sum()
    }
    #[cfg(test)]
    pub fn hit_rect(
        &self,
        index: usize,
        rect: egui::Rect,
        view: &crate::geo::View,
        layer: &Layer,
    ) -> Option<egui::Rect> {
        let bounds = self.entries.get(&(index as u64))?.bounds?;
        hit_bounds(bounds, rect, view, layer)
    }
    pub fn hit_rect_project(
        &self,
        project: &crate::project::Project,
        index: usize,
        time: f32,
        rect: egui::Rect,
        view: &crate::geo::View,
        layer: &Layer,
    ) -> Option<egui::Rect> {
        let bounds = self.pose_bounds(project, index, time, layer)?;
        hit_bounds(bounds, rect, view, layer)
    }
    pub(crate) fn pose_bounds(
        &self,
        project: &crate::project::Project,
        index: usize,
        time: f32,
        layer: &Layer,
    ) -> Option<[glam::Vec3; 2]> {
        let model = self.resident(index, layer).ok()?;
        let request = if let Some(clips) = model.animation_clips() {
            let meta = project.meta.get(index);
            let settings = meta.map_or_else(Default::default, |meta| meta.model_motion.playback);
            let origin = meta
                .and_then(|meta| meta.animation_span)
                .map_or(layer.start, |span| span[0]);
            let clip = clips.get(settings.clip)?;
            Some(settings.request(time, origin, clip.duration).ok()?)
        } else {
            None
        };
        model.sampled_bounds(request).ok()
    }
    pub fn invalidate(&mut self, index: usize) {
        self.entries.remove(&(index as u64));
    }
    pub fn clip_info(
        &self,
        index: usize,
        asset: &Asset,
    ) -> Option<Vec<crate::model_playback::ClipInfo>> {
        let entry = self.entries.get(&(index as u64))?;
        if entry.digest != asset.digest || entry.encoded != asset.glb {
            return None;
        }
        let view = entry.view.as_ref().ok()?;
        Some(
            view.animation_clips()
                .map_or_else(Vec::new, crate::model_playback::clip_info),
        )
    }
    #[cfg(test)]
    pub fn stats(&self) -> (usize, usize) {
        (
            self.entries.len(),
            self.entries
                .values()
                .filter_map(|entry| entry.view.as_ref().ok())
                .map(|view| view.geometry_uploads())
                .sum(),
        )
    }
    pub fn error(&self) -> Option<String> {
        self.panels.error().or_else(|| {
            self.active.iter().find_map(|key| {
                self.entries
                    .get(key)
                    .and_then(|entry| entry.view.as_ref().ok())
                    .and_then(|view| view.error())
            })
        })
    }
}
/// Use the map renderer's subdivisions, diagonal order, world copies and horizon policy.
fn hit_bounds(
    bounds: [glam::Vec3; 2],
    rect: egui::Rect,
    view: &crate::geo::View,
    layer: &Layer,
) -> Option<egui::Rect> {
    let matrix = layer.matrix(view)?;
    let mut points = Vec::with_capacity(8);
    for corner in 0..8 {
        let p = DVec3::new(
            bounds[corner & 1].x as f64,
            bounds[(corner >> 1) & 1].y as f64,
            bounds[(corner >> 2) & 1].z as f64,
        );
        let clip = matrix * p.extend(1.);
        if clip.w <= 1e-6 || clip.z / clip.w > 1. {
            return None;
        }
        points.push(egui::pos2(
            rect.min.x + ((clip.x / clip.w + 1.) * 0.5) as f32 * rect.width(),
            rect.min.y + ((1. - clip.y / clip.w) * 0.5) as f32 * rect.height(),
        ));
    }
    let bounds = egui::Rect::from_points(&points).intersect(rect);
    bounds.is_positive().then_some(bounds)
}

pub(crate) mod archive;
pub(crate) mod library;

pub(crate) const IMPORT_EXTENSIONS: [&str; 10] = [
    "glb", "gltf", "obj", "stl", "ply", "fbx", "dae", "zip", "7z", "rar",
];

pub struct ImportJob {
    result: std::sync::mpsc::Receiver<anyhow::Result<(Asset, Model)>>,
}
impl ImportJob {
    pub fn start(path: std::path::PathBuf) -> Self {
        Self::spawn(move || Asset::import_animated(&path))
    }
    pub(crate) fn preset(preset: openmapvideo_model3d::model_asset::catalog::Preset) -> Self {
        Self::spawn(move || preset.load())
    }

    fn spawn(load: impl FnOnce() -> anyhow::Result<(Asset, Model)> + Send + 'static) -> Self {
        let (tx, result) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let value = std::panic::catch_unwind(std::panic::AssertUnwindSafe(load))
                .unwrap_or_else(|_| Err(anyhow::anyhow!("Model import worker failed")));
            let _ = tx.send(value);
        });
        Self { result }
    }
    pub fn poll(&mut self) -> Option<anyhow::Result<(Asset, Model)>> {
        match self.result.try_recv() {
            Ok(value) => Some(value),
            Err(std::sync::mpsc::TryRecvError::Empty) => None,
            Err(_) => Some(Err(anyhow::anyhow!("Model import worker stopped"))),
        }
    }
}
#[cfg(test)]
pub(crate) fn fixture_embedded(baked: Option<(usize, f64)>) -> Layer {
    use base64::Engine as _;
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let mut layer = fixture_normal_map(false);
    let model = layer.asset.load().unwrap();
    let mut json = serde_json::to_value(model.document.clone().into_json()).unwrap();
    let mut bin = model.buffers[0].clone();
    json["nodes"] = serde_json::json!([{"mesh":0}]);
    json["scenes"][0]["nodes"] = serde_json::json!([0]);
    if let Some((clip, time)) = baked {
        json["nodes"][0]["translation"] = if clip == 0 {
            serde_json::json!([1.5 * time, 0., 0.])
        } else {
            serde_json::json!([0., time, 0.])
        };
    } else {
        while !bin.len().is_multiple_of(4) {
            bin.push(0);
        }
        let append = |json: &mut serde_json::Value,
                      bin: &mut Vec<u8>,
                      values: &[f32],
                      kind: &str,
                      count| {
            let offset = bin.len();
            for value in values {
                bin.extend(value.to_le_bytes());
            }
            let view = json["bufferViews"].as_array().unwrap().len();
            let accessor = json["accessors"].as_array().unwrap().len();
            json["bufferViews"].as_array_mut().unwrap().push(
                serde_json::json!({"buffer":0,"byteOffset":offset,"byteLength":values.len()*4}),
            );
            json["accessors"].as_array_mut().unwrap().push(serde_json::json!({"bufferView":view,"componentType":5126,"count":count,"type":kind}));
            accessor
        };
        let input = append(&mut json, &mut bin, &[0., 2.], "SCALAR", 2);
        json["accessors"][input]["min"] = serde_json::json!([0.]);
        json["accessors"][input]["max"] = serde_json::json!([2.]);
        let travel = append(&mut json, &mut bin, &[0., 0., 0., 3., 0., 0.], "VEC3", 2);
        let lift = append(&mut json, &mut bin, &[0., 0., 0., 0., 2., 0.], "VEC3", 2);
        json["animations"] = serde_json::json!([{"name":"Travel","samplers":[{"input":input,"output":travel,"interpolation":"LINEAR"}],"channels":[{"sampler":0,"target":{"node":0,"path":"translation"}}]},{"name":"Lift","samplers":[{"input":input,"output":lift,"interpolation":"LINEAR"}],"channels":[{"sampler":0,"target":{"node":0,"path":"translation"}}]}]);
    }
    json["buffers"][0] = serde_json::json!({"byteLength":bin.len(),"uri":format!("data:application/octet-stream;base64,{}",base64::engine::general_purpose::STANDARD.encode(&bin))});
    let path = std::env::temp_dir().join(format!(
        "omv-embedded-{}-{}.gltf",
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    std::fs::write(&path, serde_json::to_vec(&json).unwrap()).unwrap();
    layer.asset = Asset::import_animated(&path).unwrap().0;
    std::fs::remove_file(path).unwrap();
    layer
}
#[cfg(test)]
pub(crate) fn fixture() -> Layer {
    fixture_color([1., 0., 0., 1.])
}
#[cfg(test)]
pub(crate) fn fixture_color(color: [f32; 4]) -> Layer {
    fixture_material(color, true)
}
#[cfg(test)]
pub(crate) fn fixture_material(color: [f32; 4], double_sided: bool) -> Layer {
    fixture_material_mode(color, double_sided, false)
}
#[cfg(test)]
pub(crate) fn fixture_blended(color: [f32; 4]) -> Layer {
    fixture_material_mode(color, true, true)
}
#[cfg(test)]
fn fixture_material_mode(color: [f32; 4], double_sided: bool, blended: bool) -> Layer {
    use base64::Engine as _;
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let mut bytes = Vec::new();
    for value in [-1f32, 0., 0., 1., 0., 0., 0., 2., 0.] {
        bytes.extend(value.to_le_bytes());
    }
    for index in [0u16, 1, 2] {
        bytes.extend(index.to_le_bytes());
    }
    let mut data = serde_json::json!({"asset":{"version":"2.0"},"buffers":[{"byteLength":bytes.len(),"uri":format!("data:application/octet-stream;base64,{}",base64::engine::general_purpose::STANDARD.encode(bytes))}],"bufferViews":[{"buffer":0,"byteOffset":0,"byteLength":36},{"buffer":0,"byteOffset":36,"byteLength":6}],"accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[-1,0,0],"max":[1,2,0]},{"bufferView":1,"componentType":5123,"count":3,"type":"SCALAR"}],"materials":[{"doubleSided":double_sided,"pbrMetallicRoughness":{"baseColorFactor":color}}],"meshes":[{"primitives":[{"attributes":{"POSITION":0},"indices":1,"material":0}]}],"nodes":[{"mesh":0}],"scenes":[{"nodes":[0]}],"scene":0});
    if blended {
        data["materials"][0]["alphaMode"] = serde_json::json!("BLEND");
    }
    let path = std::env::temp_dir().join(format!(
        "omv-model-{}-{}.gltf",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::write(&path, serde_json::to_vec(&data).unwrap()).unwrap();
    let (asset, _) = Asset::import(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    Layer {
        asset,
        anchor: [0., 0.],
        elevation: 0.,
        meters_per_unit: 100.,
        rotation: [0.; 3],
        up_axis: Default::default(),
        physical_placement: Default::default(),
        brightness: 1.,
        texture_quality: Default::default(),
        shadows: Default::default(),
        start: 0.,
        end: 5.,
    }
}
#[cfg(test)]
pub(crate) fn fixture_textured() -> Layer {
    fixture_textured_material(false, None)
}
#[cfg(test)]
pub(crate) fn fixture_cutout() -> Layer {
    fixture_textured_material(true, None)
}
#[cfg(test)]
pub(crate) fn fixture_large_texture() -> Layer {
    let image = image::RgbaImage::from_fn(3072, 12, |x, y| {
        let color = match x {
            0..=999 => [240, 28, 44],
            1000..=1999 => [22, 222, 70],
            _ => [34, 55, 240],
        };
        image::Rgba([
            color[0],
            color[1],
            color[2],
            if x < 1000 && y < 6 { 0 } else { 255 },
        ])
    });
    fixture_textured_material(true, Some(image))
}
#[cfg(test)]
pub(crate) fn fixture_texture_transform(baked: bool) -> Layer {
    use base64::Engine as _;
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let mut layer = fixture_textured();
    let model = layer.asset.load().unwrap();
    let mut json = serde_json::to_value(model.document.clone().into_json()).unwrap();
    let mut bytes = model.buffers[0].clone();
    let accessor = json["meshes"][0]["primitives"][0]["attributes"]
        .as_object_mut()
        .unwrap()
        .remove("TEXCOORD_0")
        .unwrap();
    json["meshes"][0]["primitives"][0]["attributes"]["TEXCOORD_1"] = accessor.clone();
    if baked {
        let accessor = &json["accessors"][accessor.as_u64().unwrap() as usize];
        let view = &json["bufferViews"][accessor["bufferView"].as_u64().unwrap() as usize];
        let offset = (view["byteOffset"].as_u64().unwrap_or(0)
            + accessor["byteOffset"].as_u64().unwrap_or(0)) as usize;
        for (i, uv) in [[1f32, 0.], [1., 1.], [0., 0.5]].into_iter().enumerate() {
            for axis in 0..2 {
                bytes[offset + i * 8 + axis * 4..offset + i * 8 + axis * 4 + 4]
                    .copy_from_slice(&uv[axis].to_le_bytes());
            }
        }
        json["materials"][0]["pbrMetallicRoughness"]["baseColorTexture"]["texCoord"] =
            serde_json::json!(1);
    } else {
        json["extensionsUsed"] = serde_json::json!(["KHR_texture_transform"]);
        json["extensionsRequired"] = serde_json::json!(["KHR_texture_transform"]);
        json["materials"][0]["pbrMetallicRoughness"]["baseColorTexture"]["extensions"] = serde_json::json!({"KHR_texture_transform":{"texCoord":1,"offset":[1,0],"rotation":std::f64::consts::FRAC_PI_2}});
    }
    json["buffers"][0] = serde_json::json!({"byteLength":bytes.len(),"uri":format!("data:application/octet-stream;base64,{}",base64::engine::general_purpose::STANDARD.encode(bytes))});
    let path = std::env::temp_dir().join(format!(
        "omv-model-uv-{}-{}.gltf",
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    std::fs::write(&path, serde_json::to_vec(&json).unwrap()).unwrap();
    layer.asset = Asset::import(&path).unwrap().0;
    std::fs::remove_file(path).unwrap();
    layer
}
#[cfg(test)]
pub(crate) fn fixture_pbr(metallic: f32, roughness: f32, emissive: [f32; 3]) -> Layer {
    use base64::Engine as _;
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let mut layer = fixture_color([0.65, 0.3, 0.08, 1.]);
    let model = layer.asset.load().unwrap();
    let mut json = serde_json::to_value(model.document.clone().into_json()).unwrap();
    json["materials"][0]["pbrMetallicRoughness"]["metallicFactor"] = serde_json::json!(metallic);
    json["materials"][0]["pbrMetallicRoughness"]["roughnessFactor"] = serde_json::json!(roughness);
    json["materials"][0]["emissiveFactor"] = serde_json::json!(emissive);
    json["buffers"][0] = serde_json::json!({"byteLength":model.buffers[0].len(),"uri":format!("data:application/octet-stream;base64,{}",base64::engine::general_purpose::STANDARD.encode(&model.buffers[0]))});
    let path = std::env::temp_dir().join(format!(
        "omv-pbr-{}-{}.gltf",
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    std::fs::write(&path, serde_json::to_vec(&json).unwrap()).unwrap();
    layer.asset = Asset::import(&path).unwrap().0;
    std::fs::remove_file(path).unwrap();
    layer
}
#[cfg(test)]
pub(crate) fn fixture_material_maps(baked: bool) -> Layer {
    use base64::Engine as _;
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let mut layer = fixture_textured();
    let model = layer.asset.load().unwrap();
    let mut json = serde_json::to_value(model.document.clone().into_json()).unwrap();
    let material = &mut json["materials"][0];
    material["pbrMetallicRoughness"]["baseColorFactor"] = serde_json::json!([0.5, 0.5, 0.5, 1]);
    material["pbrMetallicRoughness"]["roughnessFactor"] = serde_json::json!(0.9);
    if baked {
        material["pbrMetallicRoughness"]["metallicFactor"] = serde_json::json!(0);
        material["emissiveFactor"] = serde_json::json!([0.2, 0, 0]);
    } else {
        material["pbrMetallicRoughness"]["metallicFactor"] = serde_json::json!(0.8);
        material["emissiveFactor"] = serde_json::json!([0.2, 0.2, 0.2]);
        material["pbrMetallicRoughness"]["metallicRoughnessTexture"] = serde_json::json!({"index":0,"texCoord":1,"extensions":{"KHR_texture_transform":{"scale":[0,0],"offset":[0.75,0.75]}}});
        material["occlusionTexture"] = serde_json::json!({"index":0,"strength":0.4,"extensions":{"KHR_texture_transform":{"scale":[0,0],"offset":[0.25,0.75]}}});
        material["emissiveTexture"] = serde_json::json!({"index":0,"extensions":{"KHR_texture_transform":{"scale":[0,0],"offset":[0.25,0.25]}}});
        let uv = json["meshes"][0]["primitives"][0]["attributes"]["TEXCOORD_0"].clone();
        json["meshes"][0]["primitives"][0]["attributes"]["TEXCOORD_1"] = uv;
    }
    json["buffers"][0] = serde_json::json!({"byteLength":model.buffers[0].len(),"uri":format!("data:application/octet-stream;base64,{}",base64::engine::general_purpose::STANDARD.encode(&model.buffers[0]))});
    let path = std::env::temp_dir().join(format!(
        "omv-maps-{}-{}.gltf",
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    std::fs::write(&path, serde_json::to_vec(&json).unwrap()).unwrap();
    layer.asset = Asset::import(&path).unwrap().0;
    std::fs::remove_file(path).unwrap();
    layer
}
#[cfg(test)]
pub(crate) fn fixture_normal_map(baked: bool) -> Layer {
    use base64::Engine as _;
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let mut layer = fixture_color([0.5, 0.5, 0.5, 1.]);
    let model = layer.asset.load().unwrap();
    let mut json = serde_json::to_value(model.document.clone().into_json()).unwrap();
    let mut bytes = model.buffers[0].clone();
    let view = json["bufferViews"].as_array().unwrap().len();
    let accessor = json["accessors"].as_array().unwrap().len();
    let offset = bytes.len();
    if baked {
        let normal = glam::Vec3::new(1., 1. / 255., 1.).normalize();
        for _ in 0..3 {
            for value in normal.to_array() {
                bytes.extend(value.to_le_bytes());
            }
        }
        json["bufferViews"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({"buffer":0,"byteOffset":offset,"byteLength":36}));
        json["accessors"].as_array_mut().unwrap().push(
            serde_json::json!({"bufferView":view,"componentType":5126,"count":3,"type":"VEC3"}),
        );
        json["meshes"][0]["primitives"][0]["attributes"]["NORMAL"] = serde_json::json!(accessor);
    } else {
        for uv in [[0f32, 0.], [1., 0.], [0.5, 1.]] {
            for value in uv {
                bytes.extend(value.to_le_bytes());
            }
        }
        json["bufferViews"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({"buffer":0,"byteOffset":offset,"byteLength":24}));
        json["accessors"].as_array_mut().unwrap().push(
            serde_json::json!({"bufferView":view,"componentType":5126,"count":3,"type":"VEC2"}),
        );
        json["meshes"][0]["primitives"][0]["attributes"]["TEXCOORD_0"] =
            serde_json::json!(accessor);
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(1, 1, image::Rgba([255, 128, 255, 0]))
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        json["images"] = serde_json::json!([{"uri":format!("data:image/png;base64,{}",base64::engine::general_purpose::STANDARD.encode(png.into_inner()))}]);
        json["textures"] = serde_json::json!([{"source":0}]);
        json["materials"][0]["normalTexture"] = serde_json::json!({"index":0});
    }
    json["materials"][0]["pbrMetallicRoughness"]["metallicFactor"] = serde_json::json!(0);
    json["materials"][0]["pbrMetallicRoughness"]["roughnessFactor"] = serde_json::json!(1);
    json["buffers"][0] = serde_json::json!({"byteLength":bytes.len(),"uri":format!("data:application/octet-stream;base64,{}",base64::engine::general_purpose::STANDARD.encode(bytes))});
    let path = std::env::temp_dir().join(format!(
        "omv-normal-{}-{}.gltf",
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    std::fs::write(&path, serde_json::to_vec(&json).unwrap()).unwrap();
    layer.asset = Asset::import(&path).unwrap().0;
    std::fs::remove_file(path).unwrap();
    layer
}
#[cfg(test)]
fn fixture_textured_material(masked: bool, image: Option<image::RgbaImage>) -> Layer {
    use base64::Engine as _;
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let mut layer = fixture_material([1.; 4], true);
    let geometry = layer.asset.load().unwrap();
    let mut json = serde_json::to_value(geometry.document.clone().into_json()).unwrap();
    let mut buffer = geometry.buffers[0].clone();
    let offset = buffer.len();
    for uv in [0f32, 0., 1., 0., 0.5, 1.] {
        buffer.extend(uv.to_le_bytes());
    }
    let view = json["bufferViews"].as_array().unwrap().len();
    let accessor = json["accessors"].as_array().unwrap().len();
    json["bufferViews"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({"buffer":0,"byteOffset":offset,"byteLength":24}));
    json["accessors"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({"bufferView":view,"componentType":5126,"count":3,"type":"VEC2"}));
    json["meshes"][0]["primitives"][0]["attributes"]["TEXCOORD_0"] = serde_json::json!(accessor);
    json["materials"][0]["pbrMetallicRoughness"]["baseColorTexture"] =
        serde_json::json!({"index":0});
    let mut png = std::io::Cursor::new(Vec::new());
    image
        .unwrap_or_else(|| {
            image::RgbaImage::from_raw(
                2,
                2,
                vec![
                    255,
                    0,
                    0,
                    if masked { 0 } else { 255 },
                    0,
                    255,
                    0,
                    255,
                    0,
                    0,
                    255,
                    if masked { 128 } else { 255 },
                    255,
                    255,
                    0,
                    255,
                ],
            )
            .unwrap()
        })
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    json["images"] = serde_json::json!([{"uri":format!("data:image/png;base64,{}",base64::engine::general_purpose::STANDARD.encode(png.into_inner()))}]);
    json["textures"] = serde_json::json!([{"source":0}]);
    if masked {
        json["materials"][0]["alphaMode"] = serde_json::json!("MASK");
        json["textures"][0]["sampler"] = serde_json::json!(0);
        json["samplers"] =
            serde_json::json!([{"magFilter":9728,"minFilter":9987,"wrapS":33071,"wrapT":33071}]);
    }

    json["buffers"][0] = serde_json::json!({"byteLength":buffer.len(),"uri":format!("data:application/octet-stream;base64,{}",base64::engine::general_purpose::STANDARD.encode(buffer))});

    let path = std::env::temp_dir().join(format!(
        "omv-textured-{}-{}.gltf",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::write(&path, serde_json::to_vec(&json).unwrap()).unwrap();
    let (asset, _) = Asset::import(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    layer.asset = asset;
    layer
}
#[cfg(test)]
mod tests {
    #[test]
    fn physical_placement_uses_upright_dimensions_and_map_relative_offsets() {
        use super::{DVec3, UpAxis};
        let mut model = super::fixture();
        assert!(
            serde_json::to_value(&model)
                .unwrap()
                .get("physical_placement")
                .is_none()
        );
        model.up_axis = UpAxis::Z;
        model.meters_per_unit = 2.;
        model.elevation = 7.;
        model.physical_placement.axis_scale = [0.5, 2., 3.];
        model.physical_placement.offset = [15., 22.];
        let bounds = [glam::Vec3::ZERO, glam::vec3(10., 20., 30.)];
        assert_eq!(model.upright_extent(bounds), DVec3::new(10., 30., 20.));
        assert_eq!(
            model
                .placement()
                .transform_point3(DVec3::new(10., 20., 30.)),
            DVec3::new(25., 127., -142.)
        );
        let copy: super::Layer =
            serde_json::from_slice(&serde_json::to_vec(&model).unwrap()).unwrap();
        assert_eq!(copy, model);
        model.physical_placement.axis_scale[0] = 0.;
        assert!(!model.valid());
    }
    include!("model_obj_import_tests.rs");
    include!("model_mesh_import_tests.rs");
    use crate::{
        geo::View,
        project::{Layer, Project},
    };
    #[test]
    fn transform_motion_samples_precision_angles_and_spin_without_changing_assets() {
        let model = super::fixture();
        let mut project = crate::project::Project {
            layers: vec![crate::project::Layer::Model(model.clone())],
            ..Default::default()
        };
        project.ensure_ids();
        let motion = &mut project.meta[0].model_motion;
        motion
            .longitude
            .insert(0., 179., crate::project::Ease::Linear);
        motion
            .longitude
            .insert(2., -179., crate::project::Ease::Linear);
        motion
            .elevation
            .insert(0., 0., crate::project::Ease::Linear);
        motion
            .elevation
            .insert(2., 60., crate::project::Ease::Linear);
        motion.rotation[1].insert(0., 340., crate::project::Ease::Linear);
        motion.rotation[1].insert(2., 20., crate::project::Ease::Linear);
        motion.spin.enabled = true;
        motion.spin.seconds = 8.;
        let pose = crate::model_motion::evaluated(&project, 0, 1.)
            .unwrap()
            .unwrap();
        assert!((pose.anchor[0].abs() - 180.).abs() < 1e-10);
        assert_eq!(pose.elevation, 30.);
        assert!((pose.rotation[1] - 45.).abs() < 1e-5);
        assert_eq!(pose.asset, model.asset);
        assert_eq!(project.layers[0], crate::project::Layer::Model(model));
    }
    #[test]
    fn sun_bearings_rotation_and_legacy_defaults_are_stable() {
        let mut sun = super::Sun {
            enabled: true,
            elevation: 0.,
            azimuth: 0.,
            ..Default::default()
        };
        let mut layer = super::fixture();
        assert!((sun.light(&layer).unwrap().direction - glam::Vec3::NEG_Z).length() < 1e-5);
        sun.azimuth = 90.;
        assert!((sun.light(&layer).unwrap().direction - glam::Vec3::X).length() < 1e-5);
        sun.elevation = 90.;
        assert!((sun.light(&layer).unwrap().direction - glam::Vec3::Y).length() < 1e-5);
        sun.elevation = 0.;
        layer.rotation[1] = 90.;
        assert!((sun.light(&layer).unwrap().direction - glam::Vec3::Z).length() < 1e-5);
        let mut old = serde_json::to_value(&layer).unwrap();
        old.as_object_mut().unwrap().remove("brightness");
        let legacy: super::Layer = serde_json::from_value(old).unwrap();
        assert_eq!(legacy.brightness, 1.);
        let mut project = crate::project::Project {
            sun,
            ..Default::default()
        };
        assert_eq!(
            project,
            serde_json::from_str(&serde_json::to_string(&project).unwrap()).unwrap()
        );
        let mut old = serde_json::to_value(&project).unwrap();
        old.as_object_mut().unwrap().remove("sun");
        assert!(
            !serde_json::from_value::<crate::project::Project>(old)
                .unwrap()
                .sun
                .enabled
        );
        let mut old_sun = serde_json::to_value(sun).unwrap();
        old_sun.as_object_mut().unwrap().remove("shading");
        assert_eq!(
            serde_json::from_value::<super::Sun>(old_sun)
                .unwrap()
                .shading,
            super::Shading::Diffuse
        );
        sun.shading = super::Shading::MetallicRoughness;
        assert!(sun.light(&layer).unwrap().pbr);
        sun.enabled = false;
        assert!(!sun.light(&layer).unwrap().pbr);
        let before = project.clone();
        let mut history = crate::timeline::History::default();
        project.sun.azimuth = 270.;
        history.commit(before.clone());
        assert!(history.undo(&mut project));
        assert_eq!(before, project);
        assert!(history.redo(&mut project));
        assert_eq!(project.sun.azimuth, 270.);
        sun.strength = f32::NAN;
        assert!(sun.light(&layer).is_err());
        layer.brightness = -1.;
        assert!(!layer.valid());
    }
    #[test]
    fn render_failure_does_not_replace_clip_metadata() {
        let asset = super::fixture_embedded(None).asset;
        let mut cache = super::Cache::default();
        cache.entries.insert(
            0,
            super::Entry {
                digest: asset.digest.clone(),
                encoded: asset.glb.clone(),
                texture_quality: Default::default(),
                cost: 0,
                target_pixels: 0,
                bounds: None,
                view: Err("Model viewport memory budget exceeded".into()),
            },
        );
        assert!(cache.clip_info(0, &asset).is_none());
    }
    #[test]
    fn target_budget_includes_retained_views_after_a_failed_draw() {
        use eframe::egui_wgpu::wgpu;
        let layer = super::fixture();
        let mut project = crate::project::Project {
            layers: vec![crate::project::Layer::Model(layer.clone()); 3],
            ..Default::default()
        };
        project.ensure_ids();
        let ctx = egui::Context::default();
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(4096., 4096.));
        let small = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(2048., 2048.));
        let view = View::new(
            &crate::project::Camera {
                center: [0., 0.],
                zoom: 16.,
                pitch: 45.,
                bearing: 0.,
            },
            [4096., 4096.],
            false,
        );
        let mut cache = super::Cache::default();
        let mut out = ctx.run_pass(
            egui::RawInput {
                screen_rect: Some(rect),
                ..Default::default()
            },
            |ctx| {
                let painter = ctx.layer_painter(egui::LayerId::background());
                cache.prune(&project, 1.);
                for id in 0..2 {
                    cache
                        .paint(
                            id,
                            &painter,
                            rect,
                            &view,
                            &layer,
                            Some(wgpu::TextureFormat::Rgba8Unorm),
                        )
                        .unwrap();
                }
                cache.prune(&project, 1.);
                let mut invalid = layer.clone();
                invalid.shadows.length = 9.;
                assert!(
                    cache
                        .paint(
                            0,
                            &painter,
                            rect,
                            &view,
                            &invalid,
                            Some(wgpu::TextureFormat::Rgba8Unorm)
                        )
                        .is_err()
                );
                assert!(
                    cache
                        .paint(
                            2,
                            &painter,
                            small,
                            &view,
                            &layer,
                            Some(wgpu::TextureFormat::Rgba8Unorm)
                        )
                        .unwrap_err()
                        .contains("megapixels")
                );
            },
        );
        out.textures_delta.clear();
    }
    #[test]
    fn viewport_cache_limits_fail_explicitly_and_prune_hidden_models() {
        let model = super::fixture();
        let cam = crate::project::Camera {
            center: [0., 0.],
            zoom: 16.,
            pitch: 30.,
            bearing: 0.,
        };
        let view = View::new(&cam, [640., 480.], false);
        let ctx = eframe::egui::Context::default();
        let rect = eframe::egui::Rect::from_min_size(
            eframe::egui::Pos2::ZERO,
            eframe::egui::vec2(640., 480.),
        );
        let mut cache = super::Cache::default();
        let mut out = ctx.run_pass(
            eframe::egui::RawInput {
                screen_rect: Some(rect),
                ..Default::default()
            },
            |ctx| {
                let painter = ctx.layer_painter(eframe::egui::LayerId::background());
                assert!(
                    cache
                        .paint(0, &painter, rect, &view, &model, None)
                        .unwrap_err()
                        .contains("wgpu")
                );
                let huge = eframe::egui::Rect::from_min_size(
                    eframe::egui::Pos2::ZERO,
                    eframe::egui::vec2(8192., 8192.),
                );
                assert!(
                    cache
                        .paint(
                            0,
                            &painter,
                            huge,
                            &view,
                            &model,
                            Some(eframe::egui_wgpu::wgpu::TextureFormat::Rgba8Unorm)
                        )
                        .unwrap_err()
                        .contains("megapixels")
                );
                for id in 0..8 {
                    cache
                        .paint(
                            id,
                            &painter,
                            rect,
                            &view,
                            &model,
                            Some(eframe::egui_wgpu::wgpu::TextureFormat::Rgba8Unorm),
                        )
                        .unwrap();
                }
                assert!(
                    cache
                        .paint(
                            8,
                            &painter,
                            rect,
                            &view,
                            &model,
                            Some(eframe::egui_wgpu::wgpu::TextureFormat::Rgba8Unorm)
                        )
                        .unwrap_err()
                        .contains("8 resident")
                );
            },
        );
        out.textures_delta.clear();
        assert_eq!(cache.stats(), (8, 0));
        let hit = cache.hit_rect(0, rect, &view, &model).unwrap();
        assert!(hit.width() > 1. && hit.height() > 1.);
        let mut project = Project {
            layers: vec![Layer::Model(model); 8],
            ..Default::default()
        };
        project.meta_mut(0).hidden = true;
        cache.prune(&project, 1.);
        assert_eq!(cache.stats(), (7, 0));
        cache.prune(&project, 6.);
        assert_eq!(cache.stats(), (0, 0));
    }
    #[test]
    fn geometry_budget_failure_recovers_when_other_layers_are_removed() {
        let model = super::fixture();
        let cam = crate::project::Camera {
            center: [0., 0.],
            zoom: 16.,
            pitch: 30.,
            bearing: 0.,
        };
        let view = View::new(&cam, [640., 480.], false);
        let ctx = eframe::egui::Context::default();
        let rect = eframe::egui::Rect::from_min_size(
            eframe::egui::Pos2::ZERO,
            eframe::egui::vec2(640., 480.),
        );
        let mut cache = super::Cache::default();
        let mut out = ctx.run_pass(
            eframe::egui::RawInput {
                screen_rect: Some(rect),
                ..Default::default()
            },
            |ctx| {
                let painter = ctx.layer_painter(eframe::egui::LayerId::background());
                let format = Some(eframe::egui_wgpu::wgpu::TextureFormat::Rgba8Unorm);
                cache
                    .paint(0, &painter, rect, &view, &model, format)
                    .unwrap();
                cache.entries.get_mut(&0).unwrap().cost = 256 * 1024 * 1024;
                assert!(
                    cache
                        .paint(1, &painter, rect, &view, &model, format)
                        .unwrap_err()
                        .contains("256 MiB")
                );
                cache.entries.remove(&0);
                cache
                    .paint(1, &painter, rect, &view, &model, format)
                    .unwrap();
            },
        );
        out.textures_delta.clear();
    }
    #[test]
    fn import_worker_returns_portable_geometry_or_an_error() {
        use base64::Engine as _;
        let model = super::fixture();
        let path = std::env::temp_dir().join(format!("omv-worker-{}.glb", std::process::id()));
        std::fs::write(
            &path,
            base64::engine::general_purpose::STANDARD
                .decode(&*model.asset.glb)
                .unwrap(),
        )
        .unwrap();
        let wait = |job: &mut super::ImportJob| {
            let start = std::time::Instant::now();
            loop {
                if let Some(value) = job.poll() {
                    break value;
                }
                assert!(start.elapsed() < std::time::Duration::from_secs(5));
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        };
        let mut job = super::ImportJob::start(path.clone());
        let (asset, geometry) = wait(&mut job).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(geometry.meshes, asset.load().unwrap().meshes);
        assert!(wait(&mut super::ImportJob::start(path)).is_err());
        let textured = super::fixture_textured();
        let path =
            std::env::temp_dir().join(format!("omv-worker-texture-{}.glb", std::process::id()));
        std::fs::write(
            &path,
            base64::engine::general_purpose::STANDARD
                .decode(&*textured.asset.glb)
                .unwrap(),
        )
        .unwrap();
        let result = wait(&mut super::ImportJob::start(path.clone()));
        std::fs::remove_file(path).unwrap();
        assert!(
            result.is_ok(),
            "editor import should accept validated base-color textures"
        );
        let masked = super::fixture_cutout();
        let path = std::env::temp_dir().join(format!("omv-worker-mask-{}.glb", std::process::id()));
        std::fs::write(
            &path,
            base64::engine::general_purpose::STANDARD
                .decode(&*masked.asset.glb)
                .unwrap(),
        )
        .unwrap();
        let result = wait(&mut super::ImportJob::start(path.clone())).unwrap();
        std::fs::remove_file(path).unwrap();
        assert_eq!(
            result.1.meshes[0][0].alpha,
            openmapvideo_model3d::model_asset::AlphaMode::Mask { cutoff: 0.5 }
        );
        let blended = super::fixture_blended([1., 0., 0., 0.5]);
        let path =
            std::env::temp_dir().join(format!("omv-worker-blend-{}.glb", std::process::id()));
        std::fs::write(
            &path,
            base64::engine::general_purpose::STANDARD
                .decode(&*blended.asset.glb)
                .unwrap(),
        )
        .unwrap();
        let (asset, geometry) = wait(&mut super::ImportJob::start(path.clone())).unwrap();
        std::fs::remove_file(path).unwrap();
        assert_eq!(
            geometry.meshes[0][0].alpha,
            openmapvideo_model3d::model_asset::AlphaMode::Blend
        );
        assert_eq!(geometry.meshes, asset.load().unwrap().meshes);
        let transformed = super::fixture_texture_transform(false);
        let path = std::env::temp_dir().join(format!("omv-worker-uv-{}.glb", std::process::id()));
        std::fs::write(
            &path,
            base64::engine::general_purpose::STANDARD
                .decode(&*transformed.asset.glb)
                .unwrap(),
        )
        .unwrap();
        let (asset, geometry) = wait(&mut super::ImportJob::start(path.clone())).unwrap();
        std::fs::remove_file(path).unwrap();
        assert_eq!(geometry.meshes, asset.load().unwrap().meshes);
        assert!((geometry.meshes[0][0].vertices[1].uv[1] - 1.).abs() < 1e-6);
        let mapped = super::fixture_material_maps(false);
        let path = std::env::temp_dir().join(format!("omv-worker-maps-{}.glb", std::process::id()));
        std::fs::write(
            &path,
            base64::engine::general_purpose::STANDARD
                .decode(&*mapped.asset.glb)
                .unwrap(),
        )
        .unwrap();
        let (asset, model) = wait(&mut super::ImportJob::start(path.clone())).unwrap();
        std::fs::remove_file(path).unwrap();
        let normal = super::fixture_normal_map(false);
        let normal_path =
            std::env::temp_dir().join(format!("omv-worker-normal-{}.glb", std::process::id()));
        std::fs::write(
            &normal_path,
            base64::engine::general_purpose::STANDARD
                .decode(&*normal.asset.glb)
                .unwrap(),
        )
        .unwrap();
        let (normal_asset, normal_model) =
            wait(&mut super::ImportJob::start(normal_path.clone())).unwrap();
        std::fs::remove_file(normal_path).unwrap();
        assert_eq!(normal_model.meshes[0][0].normal_texture, Some(0));
        assert_eq!(normal_model.meshes, normal_asset.load().unwrap().meshes);
        assert_eq!(model.meshes[0][0].maps, [Some(0); 3]);
        assert_eq!(model.images.len(), 1);
        assert_eq!(model.meshes, asset.load().unwrap().meshes);
    }
    #[test]
    fn model_layer_roundtrips_timing_and_physical_transform() {
        let model = super::fixture();
        let mut project = Project::default();
        project.insert_layer(0, Layer::Model(model.clone()), Default::default());
        let decoded: Project =
            serde_json::from_str(&serde_json::to_string(&project).unwrap()).unwrap();
        assert_eq!(project, decoded);
        let path =
            std::env::temp_dir().join(format!("omv-model-project-{}.json", std::process::id()));
        crate::project::save(&project, &path).unwrap();
        let loaded = crate::project::load(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        assert_eq!(project, loaded);
        let mut duplicate = loaded.clone();
        crate::timeline::duplicate(&mut duplicate, crate::timeline::Selection::Layer(0));
        assert_eq!(duplicate.layers.len(), 2);
        let Layer::Model(copy) = &duplicate.layers[1] else {
            panic!()
        };
        let Layer::Model(original) = &duplicate.layers[0] else {
            panic!()
        };
        assert!(std::sync::Arc::ptr_eq(&copy.asset.glb, &original.asset.glb));
        assert!(crate::timeline::trim_before(&mut duplicate, 1.));
        assert_eq!(crate::timeline::span(&duplicate.layers[0], 12.), (0., 4.));

        assert_eq!(crate::timeline::span(&decoded.layers[0], 12.), (0., 5.));
        assert_eq!(crate::project::content_end(&decoded), Some(5.));
        let mut copy = decoded.layers[0].clone();
        crate::timeline::set_span(&mut copy, 2., 7.);
        assert_eq!(crate::timeline::span(&copy, 12.), (2., 7.));
        let cam = crate::project::Camera {
            center: model.anchor,
            zoom: 16.,
            pitch: 45.,
            bearing: 20.,
        };
        let view = View::new(&cam, [800., 600.], false);
        let m = model.matrix(&view).unwrap();
        assert!(m.is_finite());
        let mut moved = model.clone();
        moved.elevation = 100.;
        assert!(!m.abs_diff_eq(moved.matrix(&view).unwrap(), 1e-6));
        moved = model.clone();
        moved.rotation = [20., 30., 40.];
        assert!(!m.abs_diff_eq(moved.matrix(&view).unwrap(), 1e-6));
        moved.meters_per_unit = 0.;
        assert!(moved.matrix(&view).is_none());
    }
}
