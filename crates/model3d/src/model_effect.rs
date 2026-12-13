//! Depth-tested, translucent geometry for effects attached to a model scene.
use crate::model_render::Scene;
use anyhow::{Result, ensure};
use egui_wgpu::wgpu::{self, util::DeviceExt};

pub const MAX_VERTICES: usize = 65_536;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Vertex {
    pub clip: [f32; 4],
    /// Straight linear color.
    pub rgba: [f32; 4],
    pub side: f32,
}

pub(crate) struct Pipeline(wgpu::RenderPipeline);

impl Pipeline {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("model effect shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("model_effect.wgsl").into()),
        });
        Self(device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("model effect streaks"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: 36,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0=>Float32x4, 1=>Float32x4, 2=>Float32],
                })],
            },
            primitive: Default::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8UnormSrgb,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        }))
    }

    pub(crate) fn record(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        scene: &Scene,
        vertices: &[Vertex],
    ) -> Result<()> {
        ensure!(
            !vertices.is_empty()
                && vertices.len().is_multiple_of(3)
                && vertices.len() <= MAX_VERTICES,
            "Model effect geometry exceeds its budget"
        );
        let mut bytes = Vec::with_capacity(vertices.len() * 36);
        for vertex in vertices {
            for value in vertex
                .clip
                .into_iter()
                .chain(vertex.rgba)
                .chain([vertex.side])
            {
                ensure!(value.is_finite(), "Invalid model effect vertex");
                bytes.extend(value.to_le_bytes());
            }
        }
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("model effect vertices"),
            contents: &bytes,
            usage: wgpu::BufferUsages::VERTEX,
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("model effects in opaque scene depth"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: scene.color_view(),
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: scene.depth_view(),
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        pass.set_pipeline(&self.0);
        pass.set_vertex_buffer(0, buffer.slice(..));
        pass.draw(0..vertices.len() as u32, 0..1);
        Ok(())
    }
}
