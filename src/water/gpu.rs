use super::ocean::{Ocean, Surface};
use crate::weather::{self, Frame};
use eframe::egui_wgpu::{
    self,
    wgpu::{self, util::DeviceExt},
};
use std::{
    collections::HashMap,
    sync::{Arc, OnceLock},
};

struct Pipeline {
    pipeline: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
}
impl Pipeline {
    fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Water waves"),
            source: wgpu::ShaderSource::Wgsl(include_str!("waves.wgsl").into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Water waves"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: 24,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0=>Float32x4,1=>Float32x2],
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some(if format.is_srgb() {
                    "fs_linear"
                } else {
                    "fs_gamma"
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
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Self { pipeline, sampler }
    }
}
#[derive(Default)]
struct Pipelines(HashMap<wgpu::TextureFormat, Pipeline>);
struct Buffers {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    bind: wgpu::BindGroup,
}
struct Waves {
    surface: Arc<Surface>,
    format: wgpu::TextureFormat,
    settings: [[f32; 4]; 9],
    vertices: Vec<[f32; 6]>,
    indices: Vec<u32>,
    buffers: OnceLock<Buffers>,
}
impl egui_wgpu::CallbackTrait for Waves {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        _: &egui_wgpu::ScreenDescriptor,
        _: &mut wgpu::CommandEncoder,
        resources: &mut egui_wgpu::CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        let cache = resources
            .entry::<Pipelines>()
            .or_insert_with(Pipelines::default);
        let pipeline = cache
            .0
            .entry(self.format)
            .or_insert_with(|| Pipeline::new(device, self.format));
        self.buffers.get_or_init(|| {
            let surface = &self.surface;
            let upload = |size: [usize; 2], pixels: &[u8]| {
                device
                    .create_texture_with_data(
                        queue,
                        &wgpu::TextureDescriptor {
                            label: Some("Water coverage and shore distance"),
                            size: wgpu::Extent3d {
                                width: size[0] as u32,
                                height: size[1] as u32,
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
                        pixels,
                    )
                    .create_view(&Default::default())
            };
            let texture = surface
                .texture
                .get_or_init(|| upload(surface.grid.size, &surface.pixels));
            let flow = surface.flow_texture.get_or_init(|| match &surface.flow {
                Some(f) => upload(f.size, &f.pixels),
                None => upload([1, 1], &[0, 0, 128, 0]),
            });
            let buffer = |contents: &[u8], usage| {
                device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("Wave frame"),
                    contents,
                    usage,
                })
            };
            let params = buffer(
                bytemuck::cast_slice(&self.settings),
                wgpu::BufferUsages::UNIFORM,
            );
            let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Water frame"),
                layout: &pipeline.pipeline.get_bind_group_layout(0),
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(texture),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&pipeline.sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: params.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(flow),
                    },
                ],
            });
            Buffers {
                vertices: buffer(
                    bytemuck::cast_slice(&self.vertices),
                    wgpu::BufferUsages::VERTEX,
                ),
                indices: buffer(
                    bytemuck::cast_slice(&self.indices),
                    wgpu::BufferUsages::INDEX,
                ),
                bind,
            }
        });
        vec![]
    }
    fn paint(
        &self,
        _: egui::PaintCallbackInfo,
        pass: &mut wgpu::RenderPass<'static>,
        resources: &egui_wgpu::CallbackResources,
    ) {
        let (Some(buffers), Some(pipelines)) = (self.buffers.get(), resources.get::<Pipelines>())
        else {
            return;
        };
        pass.set_pipeline(&pipelines.0[&self.format].pipeline);
        pass.set_bind_group(0, &buffers.bind, &[]);
        pass.set_vertex_buffer(0, buffers.vertices.slice(..));
        pass.set_index_buffer(buffers.indices.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(0..self.indices.len() as u32, 0, 0..1);
    }
}
pub fn waves(
    frame: &Frame<'_, '_>,
    format: wgpu::TextureFormat,
    surface: Arc<Surface>,
    s: &Ocean,
    t: f32,
    alpha: f32,
) {
    let (east, north) = s.bearing.to_radians().sin_cos();
    let [r, g, b] = s.color.map(|c| c as f32 / 255.);
    let mut settings = [[0.; 4]; 9];
    settings[..5].copy_from_slice(&[
        [
            surface.physical[0],
            surface.physical[1],
            s.gap,
            t * s.speed / s.gap,
        ],
        [s.thickness, s.curve, s.chop, s.foam],
        [
            east,
            -north,
            (s.automatic && surface.shore) as u8 as f32,
            surface.shore as u8 as f32,
        ],
        [r, g, b, alpha],
        std::array::from_fn(|i| weather::unit(s.seed, i, 93) as f32 * std::f32::consts::TAU),
    ]);
    settings[8][1] = s.softness;
    draw(frame, format, surface, settings);
}
pub(super) fn draw(
    frame: &Frame,
    format: wgpu::TextureFormat,
    surface: Arc<Surface>,
    settings: [[f32; 4]; 9],
) {
    let (vertices, indices) = surface.mesh(frame.view);
    if indices.is_empty() {
        return;
    }
    frame.painter.add(egui::Shape::Callback(
        egui_wgpu::Callback::new_paint_callback(
            frame.rect,
            Waves {
                surface,
                format,
                settings,
                vertices,
                indices,
                buffers: Default::default(),
            },
        ),
    ));
}
