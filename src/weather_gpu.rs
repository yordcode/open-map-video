//! Textured weather meshes with a per-fragment globe depth test.
use crate::{geo::View, globe_region::GlobeClip, weather::Frame};
use eframe::egui_wgpu::{
    self,
    wgpu::{self, util::DeviceExt},
};
use egui::{Color32, ColorImage, PaintCallbackInfo, Pos2, Rect, Shape};
use glam::DVec4;
use openmapvideo_model3d::model_surface::Occluder;
use std::{
    cell::{OnceCell, RefCell},
    collections::HashMap,
    sync::{Arc, OnceLock},
};

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct Vertex {
    pub clip: [f32; 4],
    planet_or_margin: [f32; 3],
    pub uv: [f32; 2],
    pub rgba: [f32; 4],
}
impl Vertex {
    pub(crate) fn at_clip(view: &View, clip: DVec4, uv: Pos2, tint: Color32) -> Self {
        Self {
            clip: clip.as_vec4().to_array(),
            planet_or_margin: if view.is_spherical_globe() {
                view.planet_position(clip).as_vec3().to_array()
            } else {
                [1., 0., 0.]
            },
            uv: [uv.x, uv.y],
            rgba: tint.to_array().map(|v| f32::from(v) / 255.),
        }
    }

    pub(crate) fn with_morph_height(mut self, view: &View, required: f64, altitude: f64) -> Self {
        if view.is_morphed_globe() {
            self.planet_or_margin[0] = (altitude - required).clamp(-6_378_137., 6_378_137.) as f32;
        }
        self
    }

    /// A screen-facing vertex at the depth of its authored world position.
    pub(crate) fn billboard(
        view: &View,
        rect: Rect,
        pos: Pos2,
        anchor: DVec4,
        uv: Pos2,
        tint: Color32,
    ) -> Self {
        let x = f64::from(pos.x - rect.min.x) / f64::from(rect.width());
        let y = f64::from(pos.y - rect.min.y) / f64::from(rect.height());
        let clip = DVec4::new(
            (2. * x - 1.) * anchor.w,
            (1. - 2. * y) * anchor.w,
            anchor.z,
            anchor.w,
        );
        Self::at_clip(view, clip, uv, tint)
    }
}

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
pub(crate) enum Atlas {
    Cloud,
    Fire,
    Solid,
}
pub(crate) fn white() -> &'static ColorImage {
    static WHITE: OnceLock<ColorImage> = OnceLock::new();
    WHITE.get_or_init(|| ColorImage::filled([1, 1], Color32::WHITE))
}

pub(crate) fn format(frame: &Frame<'_, '_>) -> Option<wgpu::TextureFormat> {
    frame
        .format
        .filter(|_| frame.view.globe_factor() > 0. || frame.depth.has_relief(frame.view))
}

#[derive(Default)]
pub(crate) struct WeatherMesh {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
}

impl WeatherMesh {
    /// Expand a line in screen pixels while keeping each endpoint's
    /// homogeneous depth and interpolated height above the transition cap.
    pub(crate) fn segment(
        &mut self,
        view: &View,
        rect: Rect,
        clips: [DVec4; 2],
        margins: [f64; 2],
        width: f32,
        tint: Color32,
    ) {
        let [a, b] = clips;
        let [start, end] = margins.map(|v| v.clamp(-6_378_137., 6_378_137.));
        if start < 0. && end < 0. {
            return;
        }
        let Some(ts) = crate::weather::clip_interval(a, b) else {
            return;
        };
        let [edge_a, edge_b] = ts.map(|t| a.lerp(b, t));
        let [Some(pa), Some(pb)] = [edge_a, edge_b].map(|p| view.clip_to_screen(p)) else {
            return;
        };
        let [pa, pb] = [pa, pb].map(|p| Pos2::from(p) + rect.min.to_vec2());
        let side = (pb - pa).normalized().rot90() * width * 0.5;
        let first = self.vertices.len() as u32;
        self.vertices.extend(
            [
                (pa - side, edge_a, ts[0]),
                (pb - side, edge_b, ts[1]),
                (pb + side, edge_b, ts[1]),
                (pa + side, edge_a, ts[0]),
            ]
            .map(|(pos, clip, t)| {
                Vertex::billboard(view, rect, pos, clip, Pos2::ZERO, tint).with_morph_height(
                    view,
                    0.,
                    start + (end - start) * t,
                )
            }),
        );
        self.indices
            .extend([first, first + 1, first + 2, first, first + 2, first + 3]);
    }
}
#[derive(Default)]
struct Resources {
    atlases: HashMap<Atlas, wgpu::TextureView>,
    sampler: Option<wgpu::Sampler>,
    pipelines: HashMap<(wgpu::TextureFormat, bool), wgpu::RenderPipeline>,
    depth_pipeline: Option<wgpu::RenderPipeline>,
    depth_geometry: Option<DepthGeometry>,
}
fn pipeline(
    device: &wgpu::Device,
    format: wgpu::TextureFormat,
    morph: bool,
) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Weather above the globe"),
        source: wgpu::ShaderSource::Wgsl(include_str!("weather_gpu.wgsl").into()),
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Weather above the globe"),
        layout: None,
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs"),
            compilation_options: Default::default(),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: size_of::<Vertex>() as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &wgpu::vertex_attr_array![0=>Float32x4, 1=>Float32x3, 2=>Float32x2, 3=>Float32x4],
            })],
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some(match (morph, format.is_srgb()) {
                (false, false) => "fs_gamma",
                (false, true) => "fs_linear",
                (true, false) => "fs_morph_gamma",
                (true, true) => "fs_morph_linear",
            }),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}
fn upload(device: &wgpu::Device, queue: &wgpu::Queue, atlas: &ColorImage) -> wgpu::TextureView {
    let bytes: Vec<_> = atlas.pixels.iter().flat_map(|c| c.to_array()).collect();
    device
        .create_texture_with_data(
            queue,
            &wgpu::TextureDescriptor {
                label: Some("Weather atlas"),
                size: wgpu::Extent3d {
                    width: atlas.size[0] as u32,
                    height: atlas.size[1] as u32,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &bytes,
        )
        .create_view(&Default::default())
}
struct Buffers {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    bind: wgpu::BindGroup,
}
struct WeatherDraw {
    mesh: WeatherMesh,
    atlas: Atlas,
    image: &'static ColorImage,
    format: wgpu::TextureFormat,
    eye: [f32; 4],
    depth: Option<Arc<DepthSurface>>,
    buffers: OnceLock<Buffers>,
}
impl egui_wgpu::CallbackTrait for WeatherDraw {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        screen: &egui_wgpu::ScreenDescriptor,
        encoder: &mut wgpu::CommandEncoder,
        resources: &mut egui_wgpu::CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        let resources = resources
            .entry::<Resources>()
            .or_insert_with(Resources::default);
        let pipeline = resources
            .pipelines
            .entry((self.format, self.depth.is_some()))
            .or_insert_with(|| pipeline(device, self.format, self.depth.is_some()));
        let atlas = resources
            .atlases
            .entry(self.atlas)
            .or_insert_with(|| upload(device, queue, self.image));
        let sampler = resources.sampler.get_or_insert_with(|| {
            device.create_sampler(&wgpu::SamplerDescriptor {
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            })
        });
        let (viewport_origin, depth) = if let Some(surface) = &self.depth {
            let viewport = egui::epaint::ViewportInPixels::from_points(
                &surface.rect,
                screen.pixels_per_point,
                screen.size_in_pixels,
            );
            if viewport.width_px <= 0 || viewport.height_px <= 0 {
                return vec![];
            }
            let target = surface.target.get_or_init(|| {
                let pipeline = resources
                    .depth_pipeline
                    .get_or_insert_with(|| depth_pipeline(device));
                if !surface.mesh.indices.is_empty()
                    && resources
                        .depth_geometry
                        .as_ref()
                        .is_none_or(|geometry| !Arc::ptr_eq(&geometry.mesh, &surface.mesh))
                {
                    resources.depth_geometry =
                        Some(DepthGeometry::new(device, surface.mesh.clone()));
                }
                surface.rasterize(
                    device,
                    encoder,
                    pipeline,
                    resources.depth_geometry.as_ref(),
                    viewport.width_px as u32,
                    viewport.height_px as u32,
                )
            });
            (
                [viewport.left_px as f32, viewport.top_px as f32, 0., 0.],
                Some(target),
            )
        } else {
            ([0.; 4], None)
        };
        self.buffers.get_or_init(|| {
            let buffer = |contents: &[u8], usage| {
                device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("Weather frame"),
                    contents,
                    usage,
                })
            };
            let uniform = buffer(
                bytemuck::cast_slice(&[self.eye, viewport_origin]),
                wgpu::BufferUsages::UNIFORM,
            );
            let mut entries = vec![
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(atlas),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
            ];
            if let Some(depth) = depth {
                entries.push(wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(depth),
                });
            }
            let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Weather frame"),
                layout: &pipeline.get_bind_group_layout(0),
                entries: &entries,
            });
            Buffers {
                vertices: buffer(
                    bytemuck::cast_slice(&self.mesh.vertices),
                    wgpu::BufferUsages::VERTEX,
                ),
                indices: buffer(
                    bytemuck::cast_slice(&self.mesh.indices),
                    wgpu::BufferUsages::INDEX,
                ),
                bind,
            }
        });
        vec![]
    }
    fn paint(
        &self,
        _: PaintCallbackInfo,
        pass: &mut wgpu::RenderPass<'static>,
        resources: &egui_wgpu::CallbackResources,
    ) {
        let (Some(buffers), Some(resources)) = (self.buffers.get(), resources.get::<Resources>())
        else {
            return;
        };
        pass.set_pipeline(&resources.pipelines[&(self.format, self.depth.is_some())]);
        pass.set_bind_group(0, &buffers.bind, &[]);
        pass.set_vertex_buffer(0, buffers.vertices.slice(..));
        pass.set_index_buffer(buffers.indices.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(0..self.mesh.indices.len() as u32, 0, 0..1);
    }
}
pub(crate) fn paint(
    frame: &Frame<'_, '_>,
    format: wgpu::TextureFormat,
    atlas: Atlas,
    image: &'static ColorImage,
    mesh: WeatherMesh,
) -> Result<(), &'static str> {
    if !mesh.indices.is_empty() {
        let spherical = frame.view.is_spherical_globe();
        let depth = if spherical && !frame.depth.has_relief(frame.view) {
            None
        } else {
            Some(frame.depth.get(frame)?)
        };
        frame
            .painter
            .add(Shape::Callback(egui_wgpu::Callback::new_paint_callback(
                frame.rect,
                WeatherDraw {
                    mesh,
                    atlas,
                    image,
                    format,
                    eye: frame
                        .view
                        .planet_eye()
                        .as_vec3()
                        .extend(f32::from(spherical))
                        .to_array(),
                    depth,
                    buffers: OnceLock::new(),
                },
            )));
    }
    Ok(())
}

#[derive(Default)]
pub(crate) struct SceneDepth {
    mesh: RefCell<Option<(View, Arc<Occluder>)>>,
    painted: Option<(View, Arc<Occluder>)>,
    // A preview frame can be dropped after callback preparation and before queue submission.
    surface: OnceCell<Result<Arc<DepthSurface>, &'static str>>,
}
impl SceneDepth {
    pub(crate) fn begin_frame(&mut self) {
        self.surface.take();
    }

    pub(crate) fn set_painted_map(&mut self, mesh: Option<(View, Occluder)>) {
        if let (Some((view, mesh)), Some((previous_view, previous))) = (&mesh, &self.painted)
            && view == previous_view
            && mesh.vertices == previous.vertices
            && mesh.indices == previous.indices
        {
            return;
        }
        self.painted = mesh.map(|(view, mesh)| (view, Arc::new(mesh)));
    }

    pub(crate) fn has_relief(&self, view: &View) -> bool {
        self.painted
            .as_ref()
            .is_some_and(|(painted, _)| painted == view)
    }

    pub(crate) fn mesh_for_view<'a, 'view: 'a>(
        &self,
        view: &View,
        globe: impl FnOnce() -> Option<&'a GlobeClip<'view>>,
    ) -> Result<Arc<Occluder>, &'static str> {
        if let Some((painted_view, mesh)) = &self.painted
            && painted_view == view
        {
            return Ok(mesh.clone());
        }
        let mut cached = self.mesh.borrow_mut();
        if let Some((cached_view, mesh)) = &*cached
            && cached_view == view
        {
            return Ok(mesh.clone());
        }
        let mesh = Arc::new(
            crate::map_depth::surface_mesh_with_clip(view, globe())
                .map_err(|_| "Cannot build map depth surface")?,
        );
        *cached = Some((view.clone(), mesh.clone()));
        Ok(mesh)
    }

    fn get(&self, frame: &Frame<'_, '_>) -> Result<Arc<DepthSurface>, &'static str> {
        self.surface
            .get_or_init(|| {
                Ok(Arc::new(DepthSurface {
                    mesh: self.mesh_for_view(frame.view, || frame.globe_clip())?,
                    rect: frame.rect,
                    target: OnceLock::new(),
                }))
            })
            .clone()
    }
}

struct DepthSurface {
    mesh: Arc<Occluder>,
    rect: Rect,
    target: OnceLock<wgpu::TextureView>,
}

struct DepthGeometry {
    mesh: Arc<Occluder>,
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
}

impl DepthGeometry {
    fn new(device: &wgpu::Device, mesh: Arc<Occluder>) -> Self {
        let vertices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Weather depth vertices"),
            contents: bytemuck::cast_slice(&mesh.vertices),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let indices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Weather depth indices"),
            contents: bytemuck::cast_slice(&mesh.indices),
            usage: wgpu::BufferUsages::INDEX,
        });
        Self {
            mesh,
            vertices,
            indices,
        }
    }
}

fn depth_pipeline(device: &wgpu::Device) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Weather map depth"),
        source: wgpu::ShaderSource::Wgsl(
            "@vertex fn vs(@location(0) clip: vec4<f32>) -> @builtin(position) vec4<f32> { return clip; }".into(),
        ),
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Weather map depth"),
        layout: None,
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs"),
            compilation_options: Default::default(),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: size_of::<[f32; 4]>() as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &wgpu::vertex_attr_array![0=>Float32x4],
            })],
        },
        fragment: None,
        primitive: Default::default(),
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Less),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}

impl DepthSurface {
    fn rasterize(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        pipeline: &wgpu::RenderPipeline,
        geometry: Option<&DepthGeometry>,
        width: u32,
        height: u32,
    ) -> wgpu::TextureView {
        let target = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("Weather map depth"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Depth32Float,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&Default::default());
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Weather map depth"),
            color_attachments: &[],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &target,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        if let Some(geometry) = geometry.filter(|item| Arc::ptr_eq(&item.mesh, &self.mesh)) {
            pass.set_pipeline(pipeline);
            pass.set_vertex_buffer(0, geometry.vertices.slice(..));
            pass.set_index_buffer(geometry.indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..self.mesh.indices.len() as u32, 0, 0..1);
        }
        drop(pass);
        target
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn depth_geometry_is_reused_only_for_the_same_projection() {
        let mut cache = SceneDepth::default();
        let camera = crate::project::Camera {
            center: [99., 16.],
            zoom: 4.35,
            pitch: 15.,
            bearing: 25.,
        };
        let context = egui::Context::default();
        let painter = context.layer_painter(egui::LayerId::background());
        let depth = |cache: &SceneDepth, camera, size: [f32; 2], origin| {
            cache
                .get(&Frame {
                    painter: &painter,
                    view: &View::new(&camera, size, true),
                    rect: Rect::from_min_size(origin, size.into()),
                    clock: [0., 2.],
                    time: 0.,
                    sun: Default::default(),
                    format: None,
                    globe: &OnceCell::new(),
                    depth: cache,
                })
                .unwrap()
        };
        let size = [640., 360.];
        let first = depth(&cache, camera, size, Pos2::ZERO);
        assert!(Arc::ptr_eq(
            &first,
            &depth(&cache, camera, size, Pos2::ZERO)
        ));
        cache.begin_frame();
        let shifted = depth(&cache, camera, size, Pos2::new(25., 10.));
        assert!(!Arc::ptr_eq(&first, &shifted));
        assert!(Arc::ptr_eq(&first.mesh, &shifted.mesh));
        assert_eq!(shifted.rect.min, Pos2::new(25., 10.));
        cache.begin_frame();
        let zoomed = depth(
            &cache,
            crate::project::Camera {
                zoom: 4.42,
                ..camera
            },
            size,
            Pos2::ZERO,
        );
        assert!(!Arc::ptr_eq(&first.mesh, &zoomed.mesh));
        cache.begin_frame();
        let resized = depth(&cache, camera, [800., 450.], Pos2::ZERO);
        assert!(!Arc::ptr_eq(&first.mesh, &resized.mesh));
    }
}
