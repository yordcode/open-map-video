//! Explicit ground-shadow requests and resident silhouette masks.
use anyhow::{Result, ensure};
use glam::{Mat4, Vec4};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cast {
    pub matrix: Mat4,
    /// Model-space plane coefficients; nonnegative height casts onto the ground.
    pub height: Vec4,
    pub strength: f32,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Contact {
    /// Unit XZ ellipse to clip space.
    pub matrix: Mat4,
    pub strength: f32,
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GroundShadow {
    pub cast: Option<Cast>,
    pub contact: Option<Contact>,
}
fn valid_projection(matrix: Mat4, contact: bool) -> bool {
    if !matrix.is_finite() || matrix.to_cols_array().iter().any(|v| v.abs() > 1e12) {
        return false;
    }
    let m = matrix.as_dmat4();
    let x = m.x_axis * m.w_axis.w - m.w_axis * m.x_axis.w;
    let y = m.y_axis * m.w_axis.w - m.w_axis * m.y_axis.w;
    let z = m.z_axis * m.w_axis.w - m.w_axis * m.z_axis.w;
    let area = |a: glam::DVec4, b: glam::DVec4| {
        let value = a.x * b.y - a.y * b.x;
        value.is_finite() && value != 0.
    };
    area(x, z) || (!contact && (area(x, y) || area(y, z)))
}
impl GroundShadow {
    pub fn validate(self) -> Result<()> {
        if let Some(cast) = self.cast {
            ensure!(
                valid_projection(cast.matrix, false)
                    && cast.height.is_finite()
                    && cast.height.to_array().iter().all(|v| v.abs() <= 1e12)
                    && cast.height.truncate().length_squared() > 0.
                    && cast.strength.is_finite()
                    && (0.0..=1.0).contains(&cast.strength),
                "Invalid ground cast-shadow request"
            );
        }
        if let Some(contact) = self.contact {
            ensure!(
                valid_projection(contact.matrix, true)
                    && contact.strength.is_finite()
                    && (0.0..=1.0).contains(&contact.strength),
                "Invalid ground contact-shadow request"
            );
        }
        Ok(())
    }
    pub(crate) fn active(self) -> bool {
        self.cast.is_some_and(|cast| cast.strength > 0.)
            || self.contact.is_some_and(|contact| contact.strength > 0.)
    }
}
use egui_wgpu::wgpu::{self, util::DeviceExt};
struct Mask {
    view: wgpu::TextureView,
    bind: wgpu::BindGroup,
    size: [u32; 2],
}
impl Mask {
    fn new(device: &wgpu::Device, layout: &wgpu::BindGroupLayout, size: [u32; 2]) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("ground shadow mask"),
            size: wgpu::Extent3d {
                width: size[0],
                height: size[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ground shadow composite texture"),
            layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&view),
            }],
        });
        Self { view, bind, size }
    }
}
pub(crate) struct Pass {
    mask: Mask,
    frame_layout: wgpu::BindGroupLayout,
    mask_layout: wgpu::BindGroupLayout,
    cast: wgpu::RenderPipeline,
    contact: wgpu::RenderPipeline,
    composite: wgpu::RenderPipeline,
    pub allocations: usize,
}
impl Pass {
    pub fn new(device: &wgpu::Device, materials: &wgpu::BindGroupLayout, size: [u32; 2]) -> Self {
        let frame_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ground shadow request"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("ground shadow silhouette"),
            source: wgpu::ShaderSource::Wgsl(include_str!("model_shadow.wgsl").into()),
        });
        let cast_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&frame_layout), Some(materials)],
            immediate_size: 0,
        });
        let contact_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&frame_layout)],
            immediate_size: 0,
        });
        let buffers = [Some(crate::model_render::vertex_layout())];
        let make = |contact: bool| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(if contact {
                    "ground contact mask"
                } else {
                    "ground cast mask"
                }),
                layout: Some(if contact {
                    &contact_layout
                } else {
                    &cast_layout
                }),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(if contact { "contact_vs" } else { "cast_vs" }),
                    buffers: if contact { &[] } else { &buffers },
                    compilation_options: Default::default(),
                },
                primitive: wgpu::PrimitiveState {
                    cull_mode: None,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(false),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: Default::default(),
                    bias: wgpu::DepthBiasState {
                        constant: -2,
                        slope_scale: -1.,
                        clamp: 0.,
                    },
                }),
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(if contact { "contact_fs" } else { "cast_fs" }),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: wgpu::TextureFormat::R8Unorm,
                        blend: Some(wgpu::BlendState {
                            color: wgpu::BlendComponent {
                                src_factor: wgpu::BlendFactor::One,
                                dst_factor: wgpu::BlendFactor::One,
                                operation: wgpu::BlendOperation::Max,
                            },
                            alpha: wgpu::BlendComponent {
                                src_factor: wgpu::BlendFactor::One,
                                dst_factor: wgpu::BlendFactor::One,
                                operation: wgpu::BlendOperation::Max,
                            },
                        }),
                        write_mask: wgpu::ColorWrites::RED,
                    })],
                    compilation_options: Default::default(),
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let cast = make(false);
        let contact = make(true);
        let mask_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ground shadow mask layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            }],
        });
        let composite_shader=device.create_shader_module(wgpu::ShaderModuleDescriptor{label:Some("ground shadow composite"),source:wgpu::ShaderSource::Wgsl("@group(0) @binding(0) var mask:texture_2d<f32>; @vertex fn vs(@builtin(vertex_index) i:u32)->@builtin(position) vec4<f32>{let p=array<vec2<f32>,3>(vec2<f32>(-1.,-1.),vec2<f32>(3.,-1.),vec2<f32>(-1.,3.));return vec4<f32>(p[i],0.,1.);} @fragment fn fs(@builtin(position) p:vec4<f32>)->@location(0) vec4<f32>{return vec4<f32>(0.,0.,0.,textureLoad(mask,vec2<i32>(p.xy),0).r);}".into())});
        let composite_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&mask_layout)],
            immediate_size: 0,
        });
        let composite = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("ground shadow premultiplied composite"),
            layout: Some(&composite_layout),
            vertex: wgpu::VertexState {
                module: &composite_shader,
                entry_point: Some("vs"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &composite_shader,
                entry_point: Some("fs"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8UnormSrgb,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            multiview_mask: None,
            cache: None,
        });
        let mask = Mask::new(device, &mask_layout, size);
        Self {
            mask,
            frame_layout,
            mask_layout,
            cast,
            contact,
            composite,
            allocations: 1,
        }
    }
    pub fn resize(&mut self, device: &wgpu::Device, size: [u32; 2]) {
        if self.mask.size != size {
            self.mask = Mask::new(device, &self.mask_layout, size);
            self.allocations += 1;
        }
    }
    fn bind(
        &self,
        device: &wgpu::Device,
        matrix: Mat4,
        height: Vec4,
        strength: f32,
    ) -> wgpu::BindGroup {
        let data = matrix
            .to_cols_array()
            .into_iter()
            .chain(height.to_array())
            .chain([strength, 0., 0., 0.])
            .flat_map(f32::to_le_bytes)
            .collect::<Vec<_>>();
        // Each recorded pass owns its immutable frame snapshot, including multi-frame submissions.
        let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("ground shadow frame"),
            contents: &data,
            usage: wgpu::BufferUsages::UNIFORM,
        });
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.frame_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            }],
        })
    }
    #[allow(clippy::too_many_arguments)]
    pub fn record(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        request: GroundShadow,
        vertex: &wgpu::Buffer,
        index: &wgpu::Buffer,
        draws: &[crate::model_render::Draw],
        materials: &crate::model_gpu_texture::Materials,
        color: &wgpu::TextureView,
        depth: &wgpu::TextureView,
    ) {
        let cast = request
            .cast
            .filter(|c| c.strength > 0.)
            .map(|c| self.bind(device, c.matrix, c.height, c.strength));
        let contact = request
            .contact
            .filter(|c| c.strength > 0.)
            .map(|c| self.bind(device, c.matrix, Vec4::ZERO, c.strength));
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("ground shadow mask"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.mask.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            if let Some(bind) = cast.as_ref() {
                pass.set_pipeline(&self.cast);
                pass.set_bind_group(0, bind, &[]);
                pass.set_vertex_buffer(0, vertex.slice(..));
                pass.set_index_buffer(index.slice(..), wgpu::IndexFormat::Uint32);
                for draw in draws {
                    pass.set_bind_group(1, &materials.bindings[&draw.texture], &[]);
                    pass.draw_indexed(draw.indices.clone(), 0, 0..1);
                }
            }
            if let Some(bind) = contact.as_ref() {
                pass.set_pipeline(&self.contact);
                pass.set_bind_group(0, bind, &[]);
                pass.draw(0..6, 0..1);
            }
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("ground shadow composite"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: color,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&self.composite);
        pass.set_bind_group(0, &self.mask.bind, &[]);
        pass.draw(0..3, 0..1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cast_projection_accepts_rotated_model_axes_while_contact_requires_xz_area() {
        let matrix = Mat4::from_cols(Vec4::X, Vec4::Y, Vec4::ZERO, Vec4::new(0., 0., 0.5, 1.));
        assert!(
            GroundShadow {
                cast: Some(Cast {
                    matrix,
                    height: Vec4::Y,
                    strength: 0.5
                }),
                contact: None
            }
            .validate()
            .is_ok()
        );
        assert!(
            GroundShadow {
                cast: None,
                contact: Some(Contact {
                    matrix,
                    strength: 0.5
                })
            }
            .validate()
            .is_err()
        );
    }
    #[test]
    fn ground_requests_reject_invalid_parameters_and_degenerate_projections() {
        let matrix = glam::Mat4::from_cols(
            glam::Vec4::X,
            glam::Vec4::ZERO,
            glam::Vec4::Y,
            glam::Vec4::new(0., 0., 0.5, 1.),
        );
        let cast = Cast {
            matrix,
            height: glam::Vec4::Y,
            strength: 0.5,
        };
        let contact = Contact {
            matrix,
            strength: 0.4,
        };
        let request = GroundShadow {
            cast: Some(cast),
            contact: Some(contact),
        };
        assert!(request.validate().is_ok());
        assert!(GroundShadow::default().validate().is_ok());
        for strength in [-0.1, 1.1, f32::NAN, f32::INFINITY] {
            assert!(
                GroundShadow {
                    cast: Some(Cast { strength, ..cast }),
                    contact: None
                }
                .validate()
                .is_err()
            );
            assert!(
                GroundShadow {
                    cast: None,
                    contact: Some(Contact {
                        strength,
                        ..contact
                    })
                }
                .validate()
                .is_err()
            );
        }
        for matrix in [
            glam::Mat4::ZERO,
            glam::Mat4::from_cols_array(&[f32::NAN; 16]),
            glam::Mat4::from_scale(glam::Vec3::splat(1e13)),
        ] {
            assert!(
                GroundShadow {
                    cast: Some(Cast { matrix, ..cast }),
                    contact: None
                }
                .validate()
                .is_err()
            );
            assert!(
                GroundShadow {
                    cast: None,
                    contact: Some(Contact { matrix, ..contact })
                }
                .validate()
                .is_err()
            );
        }
        assert!(
            GroundShadow {
                cast: Some(Cast {
                    height: glam::Vec4::splat(f32::INFINITY),
                    ..cast
                }),
                contact: None
            }
            .validate()
            .is_err()
        );
    }
}
