//! Read one layer ID on an editor click using the prepared panel materials.
use anyhow::{Result, ensure};
use eframe::egui_wgpu::wgpu::{self, util::DeviceExt};
use openmapvideo_model3d::model_surface_query::Query;
use std::{sync::OnceLock, time::Duration};

pub(crate) struct PanelDraw {
    pub index: usize,
    pub matrix: glam::Mat4,
    pub texture: wgpu::TextureView,
    pub double_sided: bool,
    pub opacity: f32,
    pub relief: bool,
}
pub(super) struct Picker {
    device: wgpu::Device,
    queue: wgpu::Queue,
    resources: OnceLock<Resources>,
}
struct Resources {
    pipeline: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
    target: wgpu::Texture,
    depth: wgpu::TextureView,
}
impl Resources {
    fn new(device: &wgpu::Device) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Attachment pick"),
            source: wgpu::ShaderSource::Wgsl(include_str!("model_panel_pick.wgsl").into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Attachment pick"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::R32Uint,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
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
        });
        let texture = |format, usage| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some("Single pick pixel"),
                size: wgpu::Extent3d {
                    width: 1,
                    height: 1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
        };
        let target = texture(
            wgpu::TextureFormat::R32Uint,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        );
        let depth = texture(
            wgpu::TextureFormat::Depth32Float,
            wgpu::TextureUsages::RENDER_ATTACHMENT,
        )
        .create_view(&Default::default());
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        Self {
            pipeline,
            sampler,
            target,
            depth,
        }
    }
}
impl Picker {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        Self {
            device: device.clone(),
            queue: queue.clone(),
            resources: OnceLock::new(),
        }
    }
    pub fn hit(&self, query: Query, depth: f32, draws: &[PanelDraw]) -> Result<Option<usize>> {
        ensure!(draws.len() <= 32, "Too many attachment planes");
        let r = self.resources.get_or_init(|| Resources::new(&self.device));
        let layout = r.pipeline.get_bind_group_layout(0);
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let target = r.target.create_view(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Pick visible attachment"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &r.depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(depth),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            pass.set_pipeline(&r.pipeline);
            for draw in draws.iter().rev() {
                let mut data = Vec::with_capacity(96);
                for f in draw
                    .matrix
                    .to_cols_array()
                    .into_iter()
                    .chain(query.ndc.map(|n| n as f32))
                    .chain(query.size.map(|n| n as f32))
                {
                    data.extend(f.to_le_bytes());
                }
                let id = u32::try_from(draw.index + 1)?;
                data.extend(id.to_le_bytes());
                data.extend(u32::from(draw.double_sided).to_le_bytes());
                data.extend(draw.opacity.to_le_bytes());
                let steps = if draw.relief {
                    openmapvideo_model3d::model_panel::RELIEF_STEPS
                } else {
                    0
                };
                data.extend(steps.to_le_bytes());
                let uniform = self
                    .device
                    .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("Panel pick transform"),
                        contents: &data,
                        usage: wgpu::BufferUsages::UNIFORM,
                    });
                let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    layout: &layout,
                    label: None,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: uniform.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::TextureView(&draw.texture),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: wgpu::BindingResource::Sampler(&r.sampler),
                        },
                    ],
                });
                pass.set_bind_group(0, &group, &[]);
                pass.draw(0..6, 0..steps + 1);
            }
        }
        let result = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Pick result"),
            size: 4,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            r.target.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &result,
                layout: Default::default(),
            },
            r.target.size(),
        );
        let submission = self.queue.submit([encoder.finish()]);
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        result
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |status| {
                let _ = tx.send(status);
            });
        self.device.poll(wgpu::PollType::Wait {
            submission_index: Some(submission),
            timeout: Some(Duration::from_millis(250)),
        })?;
        rx.try_recv()??;
        let id = u32::from_le_bytes(result.slice(..).get_mapped_range()?[..4].try_into()?);
        result.unmap();
        Ok(id.checked_sub(1).map(|i| i as usize))
    }
}
