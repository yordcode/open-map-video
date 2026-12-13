//! Encoder-ordered rasterization of immutable egui meshes into content textures.
use crate::model_panel::VectorFrame;
use anyhow::{Context, Result};
use egui_wgpu::wgpu::{self, util::DeviceExt};
use std::{collections::BTreeMap, sync::Arc};
struct Input {
    image: Arc<egui::ColorImage>,
    options: egui::TextureOptions,
    bind: wgpu::BindGroup,
}
pub(crate) struct Raster {
    layout: wgpu::BindGroupLayout,
    mesh: wgpu::RenderPipeline,
    convert: wgpu::RenderPipeline,
    downsample: wgpu::RenderPipeline,
    scratch: wgpu::Texture,
    inputs: BTreeMap<egui::TextureId, Input>,
    uploads: usize,
}
fn texture(device: &wgpu::Device, size: [u32; 2]) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("vector gamma raster"),
        size: wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    })
}
impl Raster {
    pub fn new(device: &wgpu::Device, size: [u32; 2]) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("vector source"),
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
        let shader=device.create_shader_module(wgpu::ShaderModuleDescriptor {label:Some("vector content raster"),source:wgpu::ShaderSource::Wgsl(r#"
@group(0) @binding(0) var image:texture_2d<f32>;
@group(0) @binding(1) var image_sampler:sampler;
struct Out {@builtin(position) position:vec4<f32>,@location(0) uv:vec2<f32>,@location(1) color:vec4<f32>};
@vertex fn mesh_vs(@location(0) position:vec2<f32>,@location(1) uv:vec2<f32>,@location(2) color:vec4<f32>)->Out {var out:Out;out.position=vec4<f32>(position,0.,1.);out.uv=uv;out.color=color;return out;}
@vertex fn quad_vs(@builtin(vertex_index) index:u32)->Out {let vertices=array<vec2<f32>,3>(vec2<f32>(-1.,-1.),vec2<f32>(3.,-1.),vec2<f32>(-1.,3.));let p=vertices[index];var out:Out;out.position=vec4<f32>(p,0.,1.);out.uv=vec2<f32>((p.x+1.)/2.,(1.-p.y)/2.);out.color=vec4<f32>(1.);return out;}
@fragment fn mesh_fs(in:Out)->@location(0) vec4<f32> {return in.color*textureSample(image,image_sampler,in.uv);}
@fragment fn convert_fs(in:Out)->@location(0) vec4<f32> {let c=textureSample(image,image_sampler,in.uv);let s=min(c.rgb,vec3<f32>(c.a))/max(c.a,0.000001);let linear=select(s/12.92,pow((s+0.055)/1.055,vec3<f32>(2.4)),s>vec3<f32>(0.04045));return vec4<f32>(linear*c.a,c.a);}
@fragment fn downsample_fs(in:Out)->@location(0) vec4<f32> {return textureSample(image,image_sampler,in.uv);}
"#.into())});
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let attributes = [
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x2,
                offset: 0,
                shader_location: 0,
            },
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x2,
                offset: 8,
                shader_location: 1,
            },
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Unorm8x4,
                offset: 16,
                shader_location: 2,
            },
        ];
        let buffers = [Some(wgpu::VertexBufferLayout {
            array_stride: 20,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &attributes,
        })];
        let make = |mesh: bool, fragment: &str| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("vector content"),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(if mesh { "mesh_vs" } else { "quad_vs" }),
                    compilation_options: Default::default(),
                    buffers: if mesh { &buffers } else { &[] },
                },
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fragment),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: if mesh {
                            wgpu::TextureFormat::Rgba8Unorm
                        } else {
                            wgpu::TextureFormat::Rgba8UnormSrgb
                        },
                        blend: if mesh {
                            Some(wgpu::BlendState {
                                color: wgpu::BlendComponent {
                                    src_factor: wgpu::BlendFactor::One,
                                    dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                                    operation: wgpu::BlendOperation::Add,
                                },
                                alpha: wgpu::BlendComponent {
                                    src_factor: wgpu::BlendFactor::OneMinusDstAlpha,
                                    dst_factor: wgpu::BlendFactor::One,
                                    operation: wgpu::BlendOperation::Add,
                                },
                            })
                        } else {
                            None
                        },
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        Self {
            layout,
            mesh: make(true, "mesh_fs"),
            convert: make(false, "convert_fs"),
            downsample: make(false, "downsample_fs"),
            scratch: texture(device, size),
            inputs: BTreeMap::new(),
            uploads: 0,
        }
    }
    fn bind(
        &self,
        device: &wgpu::Device,
        view: &wgpu::TextureView,
        options: egui::TextureOptions,
    ) -> wgpu::BindGroup {
        let filter = |f| match f {
            egui::TextureFilter::Nearest => wgpu::FilterMode::Nearest,
            egui::TextureFilter::Linear => wgpu::FilterMode::Linear,
        };
        let wrap = match options.wrap_mode {
            egui::TextureWrapMode::ClampToEdge => wgpu::AddressMode::ClampToEdge,
            egui::TextureWrapMode::Repeat => wgpu::AddressMode::Repeat,
            egui::TextureWrapMode::MirroredRepeat => wgpu::AddressMode::MirrorRepeat,
        };
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("vector texture sampler"),
            address_mode_u: wrap,
            address_mode_v: wrap,
            mag_filter: filter(options.magnification),
            min_filter: filter(options.minification),
            ..Default::default()
        });
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("vector texture"),
            layout: &self.layout,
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
        })
    }
    pub fn uploads(&self) -> usize {
        self.uploads
    }
    pub fn record(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        frame: &VectorFrame,
        target: &wgpu::Texture,
    ) -> Result<()> {
        frame.validate()?;
        anyhow::ensure!(
            target.width() == frame.size[0] && target.height() == frame.size[1],
            "Vector target extent mismatch"
        );
        if self.scratch.width() != frame.size[0] || self.scratch.height() != frame.size[1] {
            self.scratch = texture(device, frame.size);
        }
        self.inputs.retain(|id, _| frame.textures.contains_key(id));
        for (id, input) in &frame.textures {
            if self.inputs.get(id).is_some_and(|old| {
                Arc::ptr_eq(&old.image, &input.image) && old.options == input.options
            }) {
                continue;
            }
            let size = input.image.size.map(|v| v as u32);
            let image = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("vector immutable source"),
                size: wgpu::Extent3d {
                    width: size[0],
                    height: size[1],
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            let rgba = input
                .image
                .pixels
                .iter()
                .flat_map(|c| c.to_array())
                .collect::<Vec<_>>();
            let levels = vec![crate::model_gpu_texture::Mip {
                size,
                rgba: rgba.into(),
            }];
            for upload in crate::model_gpu_texture::stage_levels(device, &image, levels) {
                upload.record(encoder);
            }
            let bind = self.bind(
                device,
                &image.create_view(&Default::default()),
                input.options,
            );
            self.inputs.insert(
                *id,
                Input {
                    image: input.image.clone(),
                    options: input.options,
                    bind,
                },
            );
            self.uploads += 1;
        }
        let mut vertices = Vec::new();
        let mut indices = Vec::new();
        let mut draws = Vec::new();
        let mut base = 0u32;
        for job in frame.jobs.iter() {
            let egui::epaint::Primitive::Mesh(mesh) = &job.primitive else {
                anyhow::bail!("Nested vector callback");
            };
            let start = (indices.len() / 4) as u32;
            for v in &mesh.vertices {
                for x in [
                    2. * v.pos.x / frame.size[0] as f32 - 1.,
                    1. - 2. * v.pos.y / frame.size[1] as f32,
                    v.uv.x,
                    v.uv.y,
                ] {
                    vertices.extend(x.to_le_bytes());
                }
                vertices.extend(v.color.to_array());
            }
            for i in &mesh.indices {
                indices.extend((i + base).to_le_bytes());
            }
            base += mesh.vertices.len() as u32;
            let min = job.clip_rect.min;
            let max = job.clip_rect.max;
            let [w, h] = frame.size;
            let x = min.x.round().clamp(0., w as f32) as u32;
            let y = min.y.round().clamp(0., h as f32) as u32;
            let right = max.x.round().clamp(x as f32, w as f32) as u32;
            let bottom = max.y.round().clamp(y as f32, h as f32) as u32;
            draws.push((
                mesh.texture_id,
                start..(indices.len() / 4) as u32,
                [x, y, right - x, bottom - y],
            ));
        }
        let buffers = if indices.is_empty() {
            None
        } else {
            Some((
                device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("vector draw-owned vertices"),
                    contents: &vertices,
                    usage: wgpu::BufferUsages::VERTEX,
                }),
                device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("vector draw-owned indices"),
                    contents: &indices,
                    usage: wgpu::BufferUsages::INDEX,
                }),
            ))
        };
        let scratch = self.scratch.create_view(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("vector gamma composition"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &scratch,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            if let Some((vertex, index)) = &buffers {
                pass.set_pipeline(&self.mesh);
                pass.set_vertex_buffer(0, vertex.slice(..));
                pass.set_index_buffer(index.slice(..), wgpu::IndexFormat::Uint32);
                for (id, range, [x, y, w, h]) in draws {
                    if w == 0 || h == 0 || range.is_empty() {
                        continue;
                    }
                    pass.set_scissor_rect(x, y, w, h);
                    pass.set_bind_group(
                        0,
                        &self
                            .inputs
                            .get(&id)
                            .context("Missing vector GPU texture")?
                            .bind,
                        &[],
                    );
                    pass.draw_indexed(range, 0, 0..1);
                }
            }
        }
        for level in 0..target.mip_level_count() {
            let source = if level == 0 {
                scratch.clone()
            } else {
                target.create_view(&wgpu::TextureViewDescriptor {
                    base_mip_level: level - 1,
                    mip_level_count: Some(1),
                    ..Default::default()
                })
            };
            let output = target.create_view(&wgpu::TextureViewDescriptor {
                base_mip_level: level,
                mip_level_count: Some(1),
                ..Default::default()
            });
            let bind = self.bind(device, &source, egui::TextureOptions::LINEAR);
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("vector linear premultiplied mip"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &output,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(if level == 0 {
                &self.convert
            } else {
                &self.downsample
            });
            pass.set_bind_group(0, &bind, &[]);
            pass.draw(0..3, 0..1);
        }
        Ok(())
    }
}
