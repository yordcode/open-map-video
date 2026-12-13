//! A viewport-owned egui callback for resident model depth rendering.
use crate::{model_asset::Model, model_effect, model_render::Scene};
use anyhow::{Context, Result, ensure};
use egui_wgpu::wgpu;
use glam::Mat4;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
};
struct Composite {
    pipeline: wgpu::RenderPipeline,
    bind: wgpu::BindGroup,
    format: wgpu::TextureFormat,
}
impl Composite {
    fn new(device: &wgpu::Device, view: &wgpu::TextureView, format: wgpu::TextureFormat) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("model composite"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor::default());
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
            ],
        });
        let shader=device.create_shader_module(wgpu::ShaderModuleDescriptor{label:Some("model composite"),source:wgpu::ShaderSource::Wgsl(r#"
@group(0) @binding(0) var image:texture_2d<f32>; @group(0) @binding(1) var image_sampler:sampler;
struct Out { @builtin(position) position:vec4<f32>, @location(0) uv:vec2<f32> };
@vertex fn vs(@builtin(vertex_index) index:u32)->Out { let vertices=array<vec2<f32>,3>(vec2<f32>(-1.,-1.),vec2<f32>(3.,-1.),vec2<f32>(-1.,3.)); let p=vertices[index]; var out:Out; out.position=vec4<f32>(p,0.,1.);out.uv=vec2<f32>((p.x+1.)/2.,(1.-p.y)/2.);return out; }
@fragment fn fs(in:Out)->@location(0) vec4<f32> {let c=textureSample(image,image_sampler,in.uv);let straight=max(c.rgb/max(c.a,0.000001),vec3<f32>(0.));let rgb=select(straight*12.92,1.055*pow(straight,vec3<f32>(1./2.4))-0.055,straight>vec3<f32>(0.0031308));return vec4<f32>(rgb*c.a,c.a);}
@fragment fn fs_linear(in:Out)->@location(0) vec4<f32> {return textureSample(image,image_sampler,in.uv);}
"#.into())});
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("model composite"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some(if format.is_srgb() { "fs_linear" } else { "fs" }),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            multiview_mask: None,
            cache: None,
        });
        Self {
            pipeline,
            bind,
            format,
        }
    }
}
/// A draw-owned clip/time snapshot. Keep a distinct ModelView per viewport/device.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AnimationRequest {
    pub clip: usize,
    pub time: f64,
}
struct Prepared {
    scene: Scene,
    composite: Composite,
}
struct CachedPose {
    request: AnimationRequest,
    pose: Arc<crate::model_asset::Pose>,
}
/// Keep one view per viewport and GPU device. Model data and geometry remain resident across frames.
pub struct ModelView {
    model: Arc<Model>,
    panel: bool,
    vector: bool,
    pose_cache: Mutex<Option<CachedPose>>,
    prepared: Mutex<Option<Prepared>>,
    error: Mutex<Option<String>>,
    uploads: AtomicUsize,
    targets: AtomicUsize,
}
impl ModelView {
    pub fn new(model: Arc<Model>) -> Self {
        Self {
            model,
            panel: false,
            vector: false,
            pose_cache: Mutex::new(None),
            prepared: Mutex::new(None),
            error: Mutex::new(None),
            uploads: AtomicUsize::new(0),
            targets: AtomicUsize::new(0),
        }
    }
    /// Unlit unit XY plane centered at the origin, with its front facing +Z.
    pub fn new_panel(double_sided: bool) -> Result<Self> {
        let mut view = Self::new(Arc::new(crate::model_panel::model(double_sided)?));
        view.panel = true;
        Ok(view)
    }
    /// Unit content plane accepting immutable egui mesh/texture snapshots.
    pub fn new_vector_panel(double_sided: bool) -> Result<Self> {
        let mut view = Self::new_panel(double_sided)?;
        view.vector = true;
        Ok(view)
    }
    /// Unit vector panel with the material sampled through one unit of depth.
    pub fn new_vector_relief_panel(double_sided: bool) -> Result<Self> {
        let mut view = Self::new(Arc::new(crate::model_panel::relief_model(double_sided)?));
        view.panel = true;
        view.vector = true;
        Ok(view)
    }
    /// Sample the prepared material, including all rendered glyphs, masks and mip levels.
    pub fn panel_material_view(&self) -> Option<wgpu::TextureView> {
        if !self.panel || self.error().is_some() {
            return None;
        }
        self.prepared
            .lock()
            .unwrap()
            .as_ref()?
            .scene
            .panel_material_view()
            .ok()
    }
    pub fn vector_texture_uploads(&self) -> usize {
        self.prepared
            .lock()
            .unwrap()
            .as_ref()
            .map_or(0, |p| p.scene.vector_texture_uploads())
    }
    pub fn image_updates(&self) -> usize {
        self.prepared
            .lock()
            .unwrap()
            .as_ref()
            .map_or(0, |prepared| prepared.scene.image_updates())
    }
    pub fn content_allocations(&self) -> usize {
        self.prepared
            .lock()
            .unwrap()
            .as_ref()
            .map_or(0, |prepared| prepared.scene.content_allocations())
    }
    pub fn animation_clips(&self) -> Option<&[crate::model_animation::Clip]> {
        self.model
            .animations
            .as_ref()
            .map(|animation| animation.clips())
    }
    fn pose(
        &self,
        request: Option<AnimationRequest>,
    ) -> Result<Option<Arc<crate::model_asset::Pose>>> {
        match (self.model.animations.is_some(), request) {
            (false, None) => Ok(None),
            (false, Some(_)) => anyhow::bail!("Static model cannot accept an animation request"),
            (true, None) => anyhow::bail!("Animated model requires an explicit clip/time request"),
            (true, Some(request)) => {
                let mut cache = self.pose_cache.lock().unwrap();
                if let Some(cached) = cache.as_ref().filter(|cached| cached.request == request) {
                    return Ok(Some(cached.pose.clone()));
                }
                let pose = Arc::new(self.model.animated_pose(request.clip, request.time)?);
                *cache = Some(CachedPose {
                    request,
                    pose: pose.clone(),
                });
                Ok(Some(pose))
            }
        }
    }
    pub fn sampled_bounds(&self, request: Option<AnimationRequest>) -> Result<[glam::Vec3; 2]> {
        Ok(self
            .pose(request)?
            .map_or(self.model.bounds, |pose| pose.bounds))
    }
    pub fn pick_surface(
        &self,
        camera: Mat4,
        query: crate::model_surface_query::Query,
        request: Option<AnimationRequest>,
    ) -> Result<Option<crate::model_surface_query::Hit>> {
        ensure!(
            !self.panel,
            "Content panels are not model attachment surfaces"
        );
        let pose = self.pose(request)?;
        crate::model_surface_query::raycast(
            &self.model,
            pose.as_ref()
                .map_or(self.model.instances.as_slice(), |pose| &pose.instances),
            camera,
            query,
        )
    }
    pub fn surface_point(
        &self,
        anchor: &crate::model_surface_query::Anchor,
        request: Option<AnimationRequest>,
    ) -> Result<crate::model_surface_query::Point> {
        ensure!(
            !self.panel,
            "Content panels are not model attachment surfaces"
        );
        let pose = self.pose(request)?;
        crate::model_surface_query::sample(
            &self.model,
            pose.as_ref()
                .map_or(self.model.instances.as_slice(), |pose| &pose.instances),
            anchor,
        )
    }
    pub fn surface_points(
        &self,
        anchors: &[crate::model_surface_query::Anchor],
        request: Option<AnimationRequest>,
    ) -> Result<Vec<crate::model_surface_query::Point>> {
        ensure!(
            !self.panel,
            "Content panels are not model attachment surfaces"
        );
        let pose = self.pose(request)?;
        crate::model_surface_query::sample_ring_points(
            &self.model,
            pose.as_ref()
                .map_or(self.model.instances.as_slice(), |pose| &pose.instances),
            anchors,
        )
    }
    pub fn surface_outline(
        &self,
        anchors: &[crate::model_surface_query::Anchor],
        request: Option<AnimationRequest>,
    ) -> Result<crate::model_surface_query::SurfaceOutline> {
        ensure!(
            !self.panel,
            "Content panels are not model attachment surfaces"
        );
        let pose = self.pose(request)?;
        crate::model_surface_query::sample_outline(
            &self.model,
            pose.as_ref()
                .map_or(self.model.instances.as_slice(), |pose| &pose.instances),
            anchors,
        )
    }
    pub fn surface_region_mask(
        &self,
        anchors: &[crate::model_surface_query::Anchor],
        request: Option<AnimationRequest>,
        size: [u32; 2],
    ) -> Result<(crate::model_surface_query::SurfaceOutline, Vec<u8>)> {
        ensure!(
            !self.panel,
            "Content panels are not model attachment surfaces"
        );
        let pose = self.pose(request)?;
        crate::model_surface_query::region_mask(
            &self.model,
            pose.as_ref()
                .map_or(self.model.instances.as_slice(), |pose| &pose.instances),
            anchors,
            size,
        )
    }
    pub fn geometry_updates(&self) -> usize {
        self.prepared
            .lock()
            .unwrap()
            .as_ref()
            .map_or(0, |state| state.scene.geometry_updates())
    }
    pub fn error(&self) -> Option<String> {
        self.error.lock().unwrap().clone()
    }
    pub fn geometry_uploads(&self) -> usize {
        self.uploads.load(Ordering::Relaxed)
    }
    pub fn target_allocations(&self) -> usize {
        self.targets.load(Ordering::Relaxed)
    }
    pub fn blend_sorts(&self) -> usize {
        self.prepared
            .lock()
            .unwrap()
            .as_ref()
            .map_or(0, |state| state.scene.blend_sorts())
    }
    pub fn texture_uploads(&self) -> usize {
        self.prepared
            .lock()
            .unwrap()
            .as_ref()
            .map_or(0, |prepared| prepared.scene.texture_uploads())
    }
    pub fn surface_uploads(&self) -> usize {
        self.prepared
            .lock()
            .unwrap()
            .as_ref()
            .map_or(0, |prepared| prepared.scene.surface_uploads())
    }
    pub fn paint(
        self: &Arc<Self>,
        rect: egui::Rect,
        camera: Mat4,
        format: wgpu::TextureFormat,
    ) -> egui::Shape {
        Self::paint_group(rect, vec![(self.clone(), camera)], format)
    }
    /// One viewport callback composites models sharing one depth buffer.
    pub fn paint_group(
        rect: egui::Rect,
        views: Vec<(Arc<Self>, Mat4)>,
        format: wgpu::TextureFormat,
    ) -> egui::Shape {
        Self::paint_group_with_surface(rect, views, format, None)
    }
    pub fn paint_group_with_surface(
        rect: egui::Rect,
        views: Vec<(Arc<Self>, Mat4)>,
        format: wgpu::TextureFormat,
        surface: Option<Arc<crate::model_surface::Occluder>>,
    ) -> egui::Shape {
        Self::paint_lit_group_with_surface(
            rect,
            views
                .into_iter()
                .map(|(view, camera)| (view, camera, crate::model_light::Light::default()))
                .collect(),
            format,
            surface,
        )
    }
    pub fn paint_lit_group_with_surface(
        rect: egui::Rect,
        views: Vec<(Arc<Self>, Mat4, crate::model_light::Light)>,
        format: wgpu::TextureFormat,
        surface: Option<Arc<crate::model_surface::Occluder>>,
    ) -> egui::Shape {
        Self::paint_animated_lit_group_with_surface(
            rect,
            views
                .into_iter()
                .map(|(view, camera, light)| (view, camera, light, None))
                .collect(),
            format,
            surface,
        )
    }
    pub fn paint_animated_lit_group_with_surface(
        rect: egui::Rect,
        draws: Vec<(
            Arc<Self>,
            Mat4,
            crate::model_light::Light,
            Option<AnimationRequest>,
        )>,
        format: wgpu::TextureFormat,
        surface: Option<Arc<crate::model_surface::Occluder>>,
    ) -> egui::Shape {
        Self::paint_shadowed_group(
            rect,
            draws
                .into_iter()
                .map(|(view, camera, light, request)| {
                    (view, camera, light, request, Default::default())
                })
                .collect(),
            format,
            surface,
        )
    }
    pub fn shadow_allocations(&self) -> usize {
        self.prepared
            .lock()
            .unwrap()
            .as_ref()
            .map_or(0, |prepared| prepared.scene.shadow_allocations())
    }
    pub fn paint_shadowed_group(
        rect: egui::Rect,
        draws: Vec<ShadowDraw>,
        format: wgpu::TextureFormat,
        surface: Option<Arc<crate::model_surface::Occluder>>,
    ) -> egui::Shape {
        Self::paint_content_group(
            rect,
            draws
                .into_iter()
                .map(|(view, camera, light, animation, shadow)| ContentDraw {
                    view,
                    camera,
                    light,
                    animation,
                    shadow,
                    image: None,
                    vector: None,
                    opacity: 1.,
                })
                .collect(),
            format,
            surface,
        )
    }
    /// Panels and models share opaque depth and transparent ordering; the first view owns the viewport.
    pub fn paint_content_group(
        rect: egui::Rect,
        draws: Vec<ContentDraw>,
        format: wgpu::TextureFormat,
        surface: Option<Arc<crate::model_surface::Occluder>>,
    ) -> egui::Shape {
        Self::paint_content_group_with_effects(rect, draws, format, surface, Vec::new())
    }

    pub fn paint_content_group_with_effects(
        rect: egui::Rect,
        draws: Vec<ContentDraw>,
        format: wgpu::TextureFormat,
        surface: Option<Arc<crate::model_surface::Occluder>>,
        effects: Vec<model_effect::Vertex>,
    ) -> egui::Shape {
        let mut shadows = Vec::with_capacity(draws.len());
        let mut images = Vec::with_capacity(draws.len());
        let mut vectors = Vec::with_capacity(draws.len());
        let mut opacities = Vec::with_capacity(draws.len());
        let (views, requests) = draws
            .into_iter()
            .map(
                |ContentDraw {
                     view,
                     camera,
                     light,
                     animation: request,
                     shadow,
                     image,
                     vector,
                     opacity,
                 }| {
                    shadows.push(shadow);
                    images.push(image);
                    vectors.push(vector);
                    opacities.push(opacity);
                    ((view, camera, light), request)
                },
            )
            .unzip();
        egui::Shape::Callback(egui_wgpu::Callback::new_paint_callback(
            rect,
            Callback {
                views,
                requests,
                shadows,
                images,
                vectors,
                opacities,
                rect,
                format,
                surface,
                effects,
            },
        ))
    }
}
pub struct ContentDraw {
    pub view: Arc<ModelView>,
    pub camera: Mat4,
    pub light: crate::model_light::Light,
    pub animation: Option<AnimationRequest>,
    pub shadow: crate::model_shadow::GroundShadow,
    /// Required for an image panel; forbidden for vector and regular model views.
    pub image: Option<Arc<crate::model_panel::Frame>>,
    /// Required for a vector panel; forbidden for image and regular model views.
    pub vector: Option<Arc<crate::model_panel::VectorFrame>>,
    /// Panel opacity in 0..=1; regular model views require 1.
    pub opacity: f32,
}
pub type ShadowDraw = (
    Arc<ModelView>,
    Mat4,
    crate::model_light::Light,
    Option<AnimationRequest>,
    crate::model_shadow::GroundShadow,
);
struct Callback {
    images: Vec<Option<Arc<crate::model_panel::Frame>>>,
    vectors: Vec<Option<Arc<crate::model_panel::VectorFrame>>>,
    opacities: Vec<f32>,
    requests: Vec<Option<AnimationRequest>>,
    shadows: Vec<crate::model_shadow::GroundShadow>,
    surface: Option<Arc<crate::model_surface::Occluder>>,
    effects: Vec<model_effect::Vertex>,
    views: Vec<(Arc<ModelView>, Mat4, crate::model_light::Light)>,
    rect: egui::Rect,
    format: wgpu::TextureFormat,
}
impl Callback {
    fn prepare_scene(
        &self,
        device: &wgpu::Device,
        screen: &egui_wgpu::ScreenDescriptor,
        encoder: &mut wgpu::CommandEncoder,
        effects: Option<&model_effect::Pipeline>,
    ) -> Result<()> {
        ensure!(
            self.rect.is_positive()
                && screen.pixels_per_point.is_finite()
                && screen.pixels_per_point > 0.
                && !self.views.is_empty()
                && self.views.iter().filter(|(view, _, _)| !view.panel).count() <= 8
                && self.views.iter().filter(|(view, _, _)| view.panel).count() <= 32
                && self
                    .views
                    .iter()
                    .all(|(_, camera, light)| camera.is_finite() && light.valid()),
            "Invalid model viewport/camera"
        );
        ensure!(
            matches!(
                self.format,
                wgpu::TextureFormat::Rgba8Unorm
                    | wgpu::TextureFormat::Rgba8UnormSrgb
                    | wgpu::TextureFormat::Bgra8Unorm
                    | wgpu::TextureFormat::Bgra8UnormSrgb
            ),
            "Unsupported model composite format"
        );
        let size = [
            (self.rect.width() * screen.pixels_per_point).ceil() as u32,
            (self.rect.height() * screen.pixels_per_point).ceil() as u32,
        ];
        ensure!(
            size[0] > 0 && size[1] > 0 && size[0] <= 4096 && size[1] <= 4096,
            "Invalid model target extent"
        );
        ensure!(
            self.views.len() == self.requests.len()
                && self.views.len() == self.shadows.len()
                && self.views.len() == self.images.len()
                && self.views.len() == self.vectors.len()
                && self.views.len() == self.opacities.len(),
            "Animation request count mismatch"
        );
        for shadow in &self.shadows {
            shadow.validate()?;
        }
        let mut image_bytes = 0usize;
        for (index, (view, _, _)) in self.views.iter().enumerate() {
            let opacity = self.opacities[index];
            ensure!(
                opacity.is_finite() && (0.0..=1.0).contains(&opacity),
                "Invalid content opacity"
            );
            self.views[index]
                .2
                .frame_with_opacity(self.views[index].1, opacity)?;
            if view.panel {
                ensure!(
                    self.requests[index].is_none() && self.shadows[index] == Default::default(),
                    "Content panel cannot animate a model clip or cast shadows"
                );
                let bytes = if view.vector {
                    ensure!(
                        self.images[index].is_none(),
                        "Vector panel cannot accept an image frame"
                    );
                    let frame = self.vectors[index]
                        .as_ref()
                        .context("Vector panel needs a vector frame")?;
                    frame.validate()?;
                    frame.byte_cost()?
                } else {
                    ensure!(
                        self.vectors[index].is_none(),
                        "Image panel cannot accept a vector frame"
                    );
                    let frame = self.images[index]
                        .as_ref()
                        .context("Content panel needs an image frame")?;
                    frame.validate()?;
                    frame.rgba.len()
                };
                image_bytes = image_bytes
                    .checked_add(bytes)
                    .context("Content image budget overflow")?;
                ensure!(
                    image_bytes <= 64 * 1024 * 1024,
                    "Content group images exceed 64 MiB"
                );
            } else {
                ensure!(
                    self.images[index].is_none() && self.vectors[index].is_none() && opacity == 1.,
                    "Model view cannot accept panel image or opacity settings"
                );
            }
        }
        for (index, (view, _, _)) in self.views.iter().enumerate() {
            ensure!(
                !self.views[..index]
                    .iter()
                    .any(|(other, _, _)| Arc::ptr_eq(view, other)),
                "A model view may appear only once per depth group"
            );
        }
        // Validate every pose before advancing any member of the depth group.
        let poses = self
            .views
            .iter()
            .zip(&self.requests)
            .map(|((view, _, _), request)| view.pose(*request))
            .collect::<Result<Vec<_>>>()?;
        for (index, ((view, _, _), pose)) in self.views.iter().zip(poses).enumerate() {
            let mut state = view.prepared.lock().unwrap();
            if state.is_none() {
                let scene = if view.vector {
                    Scene::new_vector_panel(
                        device,
                        encoder,
                        view.model.clone(),
                        self.vectors[index].as_ref().unwrap().clone(),
                        if index == 0 { size } else { [1, 1] },
                    )?
                } else if view.panel {
                    Scene::new_panel(
                        device,
                        view.model.clone(),
                        self.images[index].as_ref().unwrap().clone(),
                        if index == 0 { size } else { [1, 1] },
                    )?
                } else if let Some(pose) = pose {
                    Scene::new_animated_with_pose(device, view.model.clone(), size, pose)?
                } else {
                    Scene::new(device, &view.model, size)?
                };
                let composite = Composite::new(device, scene.color_view(), self.format);
                *state = Some(Prepared { scene, composite });
                view.uploads.fetch_add(1, Ordering::Relaxed);
                view.targets.fetch_add(1, Ordering::Relaxed);
            } else if view.vector {
                state.as_mut().unwrap().scene.update_vector(
                    device,
                    encoder,
                    self.vectors[index].as_ref().unwrap().clone(),
                )?;
            } else if view.panel {
                state.as_mut().unwrap().scene.update_panel(
                    device,
                    encoder,
                    self.images[index].as_ref().unwrap().clone(),
                )?;
            } else if let Some(pose) = pose {
                state
                    .as_mut()
                    .unwrap()
                    .scene
                    .update_pose(device, encoder, pose)?;
            }
            let prepared = state.as_mut().unwrap();
            let resized = prepared.scene.resize(
                device,
                if view.panel && index != 0 {
                    [1, 1]
                } else {
                    size
                },
            )?;
            if resized || prepared.composite.format != self.format {
                prepared.composite =
                    Composite::new(device, prepared.scene.color_view(), self.format);
            }
            if resized {
                view.targets.fetch_add(1, Ordering::Relaxed);
            }
        }
        let states = self
            .views
            .iter()
            .map(|(view, _, _)| view.prepared.lock().unwrap())
            .collect::<Vec<_>>();
        let scenes = states
            .iter()
            .zip(&self.views)
            .map(|(state, (_, camera, _))| (&state.as_ref().unwrap().scene, *camera))
            .collect::<Vec<_>>();
        let target = scenes[0].0;
        if let Some(surface) = &self.surface {
            target.record_occluder(device, encoder, surface.clone())?;
        }
        let shadows = self.shadows.iter().any(|shadow| shadow.active());
        if shadows {
            if self.surface.is_none() {
                target.clear_ground(encoder);
            }
            for ((scene, _), request) in scenes.iter().zip(&self.shadows) {
                scene.record_shadow(device, encoder, *request, target)?;
            }
        }
        for (index, (scene, camera)) in scenes.iter().enumerate() {
            scene.record_into_opacity(
                device,
                encoder,
                *camera,
                self.views[index].2,
                self.opacities[index],
                target,
                if index == 0 && self.surface.is_none() && !shadows {
                    Some(wgpu::Color::TRANSPARENT)
                } else {
                    None
                },
            )?;
        }
        if let Some(effects) = effects {
            effects.record(device, encoder, target, &self.effects)?;
        }
        Scene::record_blended(device, encoder, &scenes, target)?;
        Ok(())
    }
}
impl egui_wgpu::CallbackTrait for Callback {
    fn prepare(
        &self,
        device: &wgpu::Device,
        _queue: &wgpu::Queue,
        screen: &egui_wgpu::ScreenDescriptor,
        encoder: &mut wgpu::CommandEncoder,
        resources: &mut egui_wgpu::CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        let effects = if self.effects.is_empty() {
            None
        } else {
            if resources.get::<model_effect::Pipeline>().is_none() {
                resources.insert(model_effect::Pipeline::new(device));
            }
            resources.get::<model_effect::Pipeline>()
        };
        let result = self.prepare_scene(device, screen, encoder, effects);
        let error = result.err().map(|e| e.to_string());
        for (view, _, _) in &self.views {
            *view.error.lock().unwrap() = error.clone();
        }
        vec![]
    }
    fn paint(
        &self,
        _info: egui::PaintCallbackInfo,
        pass: &mut wgpu::RenderPass<'static>,
        _resources: &egui_wgpu::CallbackResources,
    ) {
        let Some((view, _, _)) = self.views.first() else {
            return;
        };
        if view.error().is_some() {
            return;
        }
        let prepared = view.prepared.lock().unwrap();
        if let Some(prepared) = prepared.as_ref() {
            pass.set_pipeline(&prepared.composite.pipeline);
            pass.set_bind_group(0, &prepared.composite.bind, &[]);
            pass.draw(0..3, 0..1);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use egui_wgpu::wgpu;
    use glam::Vec3;
    use std::sync::Arc;
    struct Capture {
        device: wgpu::Device,
        queue: wgpu::Queue,
        ctx: egui::Context,
        renderer: egui_wgpu::Renderer,
        format: wgpu::TextureFormat,
        ppp: f32,
    }
    impl Capture {
        fn new() -> Self {
            let instance =
                wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
            let adapter =
                pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
            let (device, queue) =
                pollster::block_on(adapter.request_device(&Default::default())).unwrap();
            let renderer = egui_wgpu::Renderer::new(
                &device,
                wgpu::TextureFormat::Rgba8Unorm,
                Default::default(),
            );
            Self {
                device,
                queue,
                ctx: egui::Context::default(),
                renderer,
                format: wgpu::TextureFormat::Rgba8Unorm,
                ppp: 1.0,
            }
        }
        fn change_format(&mut self, format: wgpu::TextureFormat) {
            self.format = format;
            self.renderer = egui_wgpu::Renderer::new(&self.device, format, Default::default());
            self.ctx = egui::Context::default();
            self.ctx.set_pixels_per_point(self.ppp);
        }
        fn frame(
            &mut self,
            view: &Arc<ModelView>,
            rect: egui::Rect,
            camera: glam::Mat4,
        ) -> Vec<u8> {
            self.frame_shape(rect, view.paint(rect, camera, self.format))
        }
        fn frame_shape(&mut self, rect: egui::Rect, shape: egui::Shape) -> Vec<u8> {
            let screen = egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(256. / self.ppp, 256. / self.ppp),
            );
            let mut output = self.ctx.run_pass(
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ctx| {
                    let p = ctx.layer_painter(egui::LayerId::background());
                    p.rect_filled(screen, 0., egui::Color32::from_rgb(20, 40, 80));
                    let clip =
                        egui::Rect::from_min_max(rect.min, egui::pos2(rect.center().x, rect.max.y));
                    p.with_clip_rect(clip).add(shape.clone());
                    p.rect_filled(
                        egui::Rect::from_min_max(
                            egui::pos2(116. / self.ppp, 116. / self.ppp),
                            egui::pos2(140. / self.ppp, 140. / self.ppp),
                        ),
                        0.,
                        egui::Color32::from_rgb(255, 0, 255),
                    );
                },
            );
            for (id, changes) in &output.textures_delta.set {
                for delta in changes {
                    self.renderer
                        .update_texture(&self.device, &self.queue, *id, delta);
                }
            }
            let free = output.textures_delta.free.clone();
            output.textures_delta.clear();
            let shapes = self.ctx.tessellate(output.shapes, self.ppp);
            let target = self.device.create_texture(&wgpu::TextureDescriptor {
                label: None,
                size: wgpu::Extent3d {
                    width: 256,
                    height: 256,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: self.format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let texture_view = target.create_view(&Default::default());
            let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: 256 * 256 * 4,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            let mut encoder = self.device.create_command_encoder(&Default::default());
            let screen = egui_wgpu::ScreenDescriptor {
                size_in_pixels: [256, 256],
                pixels_per_point: self.ppp,
            };
            let extra = self.renderer.update_buffers(
                &self.device,
                &self.queue,
                &mut encoder,
                &shapes,
                &screen,
            );
            {
                let mut pass = encoder
                    .begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: None,
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &texture_view,
                            depth_slice: None,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        ..Default::default()
                    })
                    .forget_lifetime();
                self.renderer.render(&mut pass, &shapes, &screen);
            }
            encoder.copy_texture_to_buffer(
                wgpu::TexelCopyTextureInfo {
                    texture: &target,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::TexelCopyBufferInfo {
                    buffer: &buffer,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(1024),
                        rows_per_image: Some(256),
                    },
                },
                wgpu::Extent3d {
                    width: 256,
                    height: 256,
                    depth_or_array_layers: 1,
                },
            );
            self.queue
                .submit(extra.into_iter().chain([encoder.finish()]));
            let (tx, rx) = std::sync::mpsc::channel();
            buffer.slice(..).map_async(wgpu::MapMode::Read, move |v| {
                tx.send(v).unwrap();
            });
            self.device
                .poll(wgpu::PollType::wait_indefinitely())
                .unwrap();
            rx.recv().unwrap().unwrap();
            let mut pixels = buffer.slice(..).get_mapped_range().unwrap().to_vec();
            buffer.unmap();
            if matches!(
                self.format,
                wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
            ) {
                for pixel in pixels.as_chunks_mut::<4>().0 {
                    pixel.swap(0, 2);
                }
            }
            for id in &free {
                self.renderer.free_texture(id);
            }
            pixels
        }
    }
    #[test]
    #[ignore = "requires GPU"]
    fn grouped_callback_suppresses_failed_groups_and_recovers_without_uploading() {
        let (mut json, bytes) = crate::model_asset::tests::fixture();
        json["nodes"] = serde_json::json!([{"mesh":0}]);
        json["scenes"][0]["nodes"] = serde_json::json!([0]);
        let model = Arc::new(
            crate::model_asset::load_bytes(&crate::model_asset::tests::glb(json, bytes), None)
                .unwrap(),
        );
        let a = Arc::new(ModelView::new(model.clone()));
        let b = Arc::new(ModelView::new(model));
        let mut gpu = Capture::new();
        let rect = egui::Rect::from_min_max(egui::pos2(32., 32.), egui::pos2(224., 224.));
        let camera =
            crate::model_render::view_projection(Vec3::new(0., 0., 4.), Vec3::ZERO, 1., 0.1, 10.)
                .unwrap();
        let good = gpu.frame_shape(
            rect,
            ModelView::paint_group(
                rect,
                vec![
                    (a.clone(), camera),
                    (
                        b.clone(),
                        camera * Mat4::from_translation(Vec3::new(0., 0., -0.5)),
                    ),
                ],
                gpu.format,
            ),
        );
        assert!(a.error().is_none() && b.error().is_none());
        let bad = gpu.frame_shape(
            rect,
            ModelView::paint_group(
                rect,
                vec![
                    (a.clone(), camera),
                    (b.clone(), Mat4::from_cols_array(&[f32::NAN; 16])),
                ],
                gpu.format,
            ),
        );
        assert!(a.error().is_some() && b.error().is_some());
        let at = (150 * 256 + 100) * 4;
        assert_eq!(&bad[at..at + 3], &[20, 40, 80]);
        let recovered = gpu.frame_shape(
            rect,
            ModelView::paint_group(
                rect,
                vec![
                    (a.clone(), camera),
                    (
                        b.clone(),
                        camera * Mat4::from_translation(Vec3::new(0., 0., -0.5)),
                    ),
                ],
                gpu.format,
            ),
        );
        assert!(good == recovered);
        assert!(a.error().is_none() && b.error().is_none());
        assert_eq!((a.geometry_uploads(), b.geometry_uploads()), (1, 1));
        let duplicate = gpu.frame_shape(
            rect,
            ModelView::paint_group(
                rect,
                vec![(a.clone(), camera), (a.clone(), camera)],
                gpu.format,
            ),
        );
        assert!(a.error().unwrap().contains("only once"));
        assert_eq!(&duplicate[at..at + 3], &[20, 40, 80]);
        let final_frame = gpu.frame_shape(
            rect,
            ModelView::paint_group(
                rect,
                vec![
                    (a.clone(), camera),
                    (
                        b.clone(),
                        camera * Mat4::from_translation(Vec3::new(0., 0., -0.5)),
                    ),
                ],
                gpu.format,
            ),
        );
        assert!(good == final_frame);
        assert_eq!((a.geometry_uploads(), b.geometry_uploads()), (1, 1));
    }
    #[test]
    #[ignore = "requires GPU"]
    fn surface_depth_is_cached_empty_safe_and_failure_suppresses_models() {
        use crate::model_surface::Occluder;
        let (mut json, bytes) = crate::model_asset::tests::fixture();
        json["nodes"] = serde_json::json!([{"mesh":0}]);
        json["scenes"][0]["nodes"] = serde_json::json!([0]);
        let model = Arc::new(
            crate::model_asset::load_bytes(&crate::model_asset::tests::glb(json, bytes), None)
                .unwrap(),
        );
        let view = Arc::new(ModelView::new(model));
        let mut gpu = Capture::new();
        let rect = egui::Rect::from_min_max(egui::pos2(32., 32.), egui::pos2(224., 224.));
        let camera =
            crate::model_render::view_projection(Vec3::new(0., 0., 4.), Vec3::ZERO, 1., 0.1, 10.)
                .unwrap();
        let baseline = gpu.frame(&view, rect, camera);
        let surface = Arc::new(Occluder {
            vertices: vec![
                [-1., -1., 0.2, 1.],
                [1., -1., 0.2, 1.],
                [-1., 1., 0.2, 1.],
                [1., 1., 0.2, 1.],
            ],
            indices: vec![0, 1, 2, 1, 3, 2],
        });
        let occluded = gpu.frame_shape(
            rect,
            ModelView::paint_group_with_surface(
                rect,
                vec![(view.clone(), camera)],
                gpu.format,
                Some(surface.clone()),
            ),
        );
        assert!(view.error().is_none());
        let at = (150 * 256 + 100) * 4;
        assert_eq!(&occluded[at..at + 3], &[20, 40, 80]);
        assert!(baseline != occluded);
        assert_eq!(view.surface_uploads(), 1);
        let repeated = gpu.frame_shape(
            rect,
            ModelView::paint_group_with_surface(
                rect,
                vec![(view.clone(), camera)],
                gpu.format,
                Some(surface.clone()),
            ),
        );
        assert!(repeated == occluded);
        assert_eq!(view.surface_uploads(), 1);
        let empty = gpu.frame_shape(
            rect,
            ModelView::paint_group_with_surface(
                rect,
                vec![(view.clone(), camera)],
                gpu.format,
                Some(Arc::new(Occluder::default())),
            ),
        );
        assert!(empty == baseline);
        assert!(view.error().is_none());
        let malformed = Arc::new(Occluder {
            vertices: vec![[f32::NAN, 0., 0.2, 1.]; 3],
            indices: vec![0, 1, 2],
        });
        let invalid = gpu.frame_shape(
            rect,
            ModelView::paint_group_with_surface(
                rect,
                vec![(view.clone(), camera)],
                gpu.format,
                Some(malformed),
            ),
        );
        assert!(view.error().is_some());
        assert_eq!(&invalid[at..at + 3], &[20, 40, 80]);
        let recovered = gpu.frame_shape(
            rect,
            ModelView::paint_group_with_surface(
                rect,
                vec![(view.clone(), camera)],
                gpu.format,
                Some(surface),
            ),
        );
        assert!(recovered == occluded);
        assert!(view.error().is_none());
        assert_eq!(view.geometry_uploads(), 1);
    }
    #[test]
    #[ignore = "requires GPU"]
    fn textured_callback_reuses_uploads_across_camera_resize_and_format_changes() {
        let (mut json, bytes) = crate::model_texture::fixture();
        json["nodes"] = serde_json::json!([{"mesh":0}]);
        json["scenes"][0]["nodes"] = serde_json::json!([0]);
        let model = Arc::new(
            crate::model_asset::load_bytes(&crate::model_asset::tests::glb(json, bytes), None)
                .unwrap(),
        );
        let view = Arc::new(ModelView::new(model));
        let mut gpu = Capture::new();
        let rect = egui::Rect::from_min_max(egui::pos2(32., 32.), egui::pos2(224., 224.));
        let camera =
            crate::model_render::view_projection(Vec3::new(0., 0., 4.), Vec3::ZERO, 1., 0.1, 10.)
                .unwrap();
        let first = gpu.frame(&view, rect, camera);
        assert!(view.error().is_none());
        assert_eq!(view.texture_uploads(), 2);
        assert_eq!(view.geometry_uploads(), 1);
        let camera =
            crate::model_render::view_projection(Vec3::new(1., 0.5, 4.), Vec3::ZERO, 1., 0.1, 10.)
                .unwrap();
        let moved = gpu.frame(&view, rect, camera);
        assert!(first != moved);
        let rect = egui::Rect::from_min_max(egui::pos2(48., 48.), egui::pos2(208., 208.));
        let baseline = gpu.frame(&view, rect, camera);
        assert_eq!(view.texture_uploads(), 2);
        assert_eq!(view.target_allocations(), 2);
        for format in [
            wgpu::TextureFormat::Rgba8UnormSrgb,
            wgpu::TextureFormat::Bgra8Unorm,
            wgpu::TextureFormat::Bgra8UnormSrgb,
        ] {
            gpu.change_format(format);
            let pixels = gpu.frame(&view, rect, camera);
            assert!(
                baseline
                    .iter()
                    .zip(&pixels)
                    .all(|(a, b)| a.abs_diff(*b) <= 2)
            );
            assert_eq!(view.texture_uploads(), 2);
            assert_eq!(view.geometry_uploads(), 1);
        }
        gpu.ppp = 2.;
        gpu.ctx.set_pixels_per_point(2.);
        let logical = egui::Rect::from_min_max(rect.min / 2., rect.max / 2.);
        let hidpi = gpu.frame(&view, logical, camera);
        assert!(
            baseline
                .iter()
                .zip(&hidpi)
                .all(|(a, b)| a.abs_diff(*b) <= 2)
        );
        assert_eq!(view.texture_uploads(), 2);
        assert_eq!(view.target_allocations(), 2);
    }
    #[test]
    #[ignore = "requires GPU"]
    fn transparent_callback_respects_target_color_contract_and_reuses_sorting() {
        let (mut json, bytes) = crate::model_asset::tests::fixture();
        json["nodes"] = serde_json::json!([{"mesh":0}]);
        json["scenes"][0]["nodes"] = serde_json::json!([0]);
        json["materials"] = serde_json::json!([{"alphaMode":"BLEND","pbrMetallicRoughness":{"baseColorFactor":[1,0,0,0.5]}}]);
        json["meshes"][0]["primitives"][0]["material"] = serde_json::json!(0);
        let model = Arc::new(
            crate::model_asset::load_bytes(&crate::model_asset::tests::glb(json, bytes), None)
                .unwrap(),
        );
        let view = Arc::new(ModelView::new(model));
        let mut gpu = Capture::new();
        let rect = egui::Rect::from_min_max(egui::pos2(32., 32.), egui::pos2(224., 224.));
        let camera =
            crate::model_render::view_projection(Vec3::new(0., 0., 4.), Vec3::ZERO, 1., 0.1, 10.)
                .unwrap();
        for (format, expected) in [
            (wgpu::TextureFormat::Rgba8Unorm, [138u8, 20, 40]),
            (wgpu::TextureFormat::Rgba8UnormSrgb, [189, 26, 56]),
            (wgpu::TextureFormat::Bgra8Unorm, [138, 20, 40]),
            (wgpu::TextureFormat::Bgra8UnormSrgb, [189, 26, 56]),
        ] {
            gpu.change_format(format);
            let pixels = gpu.frame(&view, rect, camera);
            let pixel = &pixels[(150 * 256 + 100) * 4..(150 * 256 + 100) * 4 + 3];
            assert!(
                pixel.iter().zip(expected).all(|(a, b)| a.abs_diff(b) <= 2),
                "{format:?}: {pixel:?}"
            );
            assert_eq!(view.blend_sorts(), 1);
            assert_eq!(view.geometry_uploads(), 1);
            assert_eq!(view.texture_uploads(), 1);
        }
    }
    #[test]
    #[ignore = "requires GPU"]
    fn callback_preserves_background_scissor_overlays_and_resident_geometry() {
        let (mut json, bytes) = crate::model_asset::tests::fixture();
        json["nodes"] = serde_json::json!([{"mesh":0}]);
        json["scenes"][0]["nodes"] = serde_json::json!([0]);
        json["materials"] =
            serde_json::json!([{"pbrMetallicRoughness":{"baseColorFactor":[0.1,0.8,1,1]}}]);
        json["meshes"][0]["primitives"][0]["material"] = serde_json::json!(0);
        let model = Arc::new(
            crate::model_asset::load_bytes(&crate::model_asset::tests::glb(json, bytes), None)
                .unwrap(),
        );
        let view = Arc::new(ModelView::new(model));
        let mut gpu = Capture::new();
        let rect = egui::Rect::from_min_max(egui::pos2(32., 32.), egui::pos2(224., 224.));
        let camera =
            crate::model_render::view_projection(Vec3::new(0., 0., 4.), Vec3::ZERO, 1., 0.1, 10.)
                .unwrap();
        let first = gpu.frame(&view, rect, camera);
        assert!(view.error().is_none());
        let pixel = |x: usize, y: usize| &first[(y * 256 + x) * 4..(y * 256 + x) * 4 + 3];
        assert_eq!(pixel(40, 40), [20, 40, 80]);
        assert_eq!(pixel(150, 150), [20, 40, 80]);
        assert_eq!(pixel(128, 128), [255, 0, 255]);
        assert!(pixel(100, 150)[2] > 240 && pixel(100, 150)[1] > 200);
        assert_eq!(view.geometry_uploads(), 1);
        let camera =
            crate::model_render::view_projection(Vec3::new(1.5, 0.5, 4.), Vec3::ZERO, 1., 0.1, 10.)
                .unwrap();
        let second = gpu.frame(&view, rect, camera);
        assert!(first.iter().zip(&second).filter(|(a, b)| a != b).count() > 100);
        assert_eq!(view.geometry_uploads(), 1);
        let resized = egui::Rect::from_min_max(egui::pos2(48., 48.), egui::pos2(208., 208.));
        let third = gpu.frame(&view, resized, camera);
        assert!(view.error().is_none());
        assert_eq!(view.geometry_uploads(), 1);
        assert_eq!(view.target_allocations(), 2);
        let invalid = gpu.frame(&view, resized, glam::Mat4::from_cols_array(&[f32::NAN; 16]));
        assert!(view.error().is_some());
        let i = (150 * 256 + 100) * 4;
        assert_eq!(&invalid[i..i + 3], &[20, 40, 80]);
        let recovered = gpu.frame(&view, resized, camera);
        assert!(view.error().is_none());
        assert_eq!(recovered, third);
        gpu.change_format(wgpu::TextureFormat::Rgba8UnormSrgb);
        let srgb = gpu.frame(&view, resized, camera);
        assert!(view.error().is_none());
        assert!(
            third.iter().zip(&srgb).all(|(a, b)| a.abs_diff(*b) <= 2),
            "sRGB destination changes encoded colors"
        );
        assert_eq!(view.geometry_uploads(), 1);
        assert_eq!(view.target_allocations(), 2);
        for format in [
            wgpu::TextureFormat::Bgra8Unorm,
            wgpu::TextureFormat::Bgra8UnormSrgb,
        ] {
            gpu.change_format(format);
            let native = gpu.frame(&view, resized, camera);
            assert!(view.error().is_none());
            assert!(
                third.iter().zip(&native).all(|(a, b)| a.abs_diff(*b) <= 2),
                "BGRA destination changes encoded colors"
            );
            assert_eq!(view.geometry_uploads(), 1);
            assert_eq!(view.target_allocations(), 2);
        }
        gpu.ppp = 2.0;
        gpu.ctx.set_pixels_per_point(2.0);
        let logical = egui::Rect::from_min_max(resized.min / 2.0, resized.max / 2.0);
        let hidpi = gpu.frame(&view, logical, camera);
        assert!(view.error().is_none());
        assert!(
            srgb.iter().zip(&hidpi).all(|(a, b)| a.abs_diff(*b) <= 2),
            "DPI changes physical pixels"
        );
        assert_eq!(view.geometry_uploads(), 1);
        assert_eq!(view.target_allocations(), 2);
        image::save_buffer(
            std::env::temp_dir().join("omv_model_egui.png"),
            &third,
            256,
            256,
            image::ColorType::Rgba8,
        )
        .unwrap();
    }
    include!("model_animation_canvas_tests.rs");
    include!("model_shadow_canvas_tests.rs");
    include!("model_surface_query_canvas_tests.rs");
    include!("model_panel_canvas_tests.rs");
    include!("model_vector_canvas_tests.rs");
}
