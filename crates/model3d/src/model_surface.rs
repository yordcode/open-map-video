//! Clip-space depth occluders supplied by the host map renderer.
use anyhow::{Result, ensure};
use egui_wgpu::wgpu::{self, util::DeviceExt};
use std::sync::Arc;
#[derive(Debug, Default)]
pub struct Occluder {
    pub vertices: Vec<[f32; 4]>,
    pub indices: Vec<u32>,
}
impl Occluder {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.vertices.len() <= 1_000_000
                && self.indices.len() <= 6_000_000
                && self.indices.len().is_multiple_of(3),
            "Map depth geometry exceeds budget or is not triangles"
        );
        ensure!(
            self.vertices
                .iter()
                .all(|p| p.iter().all(|v| v.is_finite()) && p[3] > 1e-6),
            "Invalid map depth clip vertex"
        );
        ensure!(
            self.indices
                .iter()
                .all(|i| (*i as usize) < self.vertices.len()),
            "Invalid map depth index"
        );
        Ok(())
    }
}
pub(crate) struct DepthPass {
    pub mesh: Arc<Occluder>,
    pub uploads: usize,
    pipeline: wgpu::RenderPipeline,
    vertex: wgpu::Buffer,
    index: wgpu::Buffer,
}
impl DepthPass {
    fn buffers(device: &wgpu::Device, mesh: &Occluder) -> (wgpu::Buffer, wgpu::Buffer) {
        let mut vertices = mesh
            .vertices
            .iter()
            .flatten()
            .flat_map(|v| v.to_le_bytes())
            .collect::<Vec<_>>();
        let mut indices = mesh
            .indices
            .iter()
            .flat_map(|i| i.to_le_bytes())
            .collect::<Vec<_>>();
        if vertices.is_empty() {
            vertices.resize(16, 0);
        }
        if indices.is_empty() {
            indices.resize(4, 0);
        }
        let vertex = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("map depth clip vertices"),
            contents: &vertices,
            usage: wgpu::BufferUsages::VERTEX,
        });
        let index = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("map depth indices"),
            contents: &indices,
            usage: wgpu::BufferUsages::INDEX,
        });
        (vertex, index)
    }
    pub fn new(device: &wgpu::Device, mesh: Arc<Occluder>) -> Result<Self> {
        mesh.validate()?;
        let shader=device.create_shader_module(wgpu::ShaderModuleDescriptor {label:Some("map surface depth"),source:wgpu::ShaderSource::Wgsl("@vertex fn vs(@location(0) clip:vec4<f32>)->@builtin(position) vec4<f32>{return clip;} @fragment fn fs()->@location(0) vec4<f32>{return vec4<f32>(0.0);}".into())});
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("map depth without color"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: 16,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0=>Float32x4],
                })],
                compilation_options: Default::default(),
            },
            primitive: wgpu::PrimitiveState {
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8UnormSrgb,
                    blend: None,
                    write_mask: wgpu::ColorWrites::empty(),
                })],
                compilation_options: Default::default(),
            }),
            multiview_mask: None,
            cache: None,
        });
        let (vertex, index) = Self::buffers(device, &mesh);
        Ok(Self {
            mesh,
            uploads: 1,
            pipeline,
            vertex,
            index,
        })
    }
    pub fn update(&mut self, device: &wgpu::Device, mesh: Arc<Occluder>) -> Result<()> {
        if !Arc::ptr_eq(&self.mesh, &mesh) {
            mesh.validate()?;
            (self.vertex, self.index) = Self::buffers(device, &mesh);
            self.mesh = mesh;
            self.uploads += 1;
        }
        Ok(())
    }
    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        pass.set_pipeline(&self.pipeline);
        pass.set_vertex_buffer(0, self.vertex.slice(..));
        pass.set_index_buffer(self.index.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(0..self.mesh.indices.len() as u32, 0, 0..1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clip_occluders_reject_invalid_geometry_and_work_budgets() {
        let mut mesh = Occluder {
            vertices: vec![[0., 0., 0.5, 1.]; 3],
            indices: vec![0, 1, 2],
        };
        assert!(mesh.validate().is_ok());
        mesh.indices[2] = 3;
        assert!(mesh.validate().is_err());
        mesh.indices[2] = 2;
        mesh.indices.push(0);
        assert!(mesh.validate().is_err());
        mesh.indices.pop();
        mesh.vertices[0][0] = f32::NAN;
        assert!(mesh.validate().is_err());
        mesh.vertices[0] = [0., 0., 0.5, 0.];
        assert!(mesh.validate().is_err());
        let large = Occluder {
            vertices: vec![[0., 0., 0.5, 1.]; 1_000_001],
            indices: vec![],
        };
        assert!(large.validate().is_err());
    }
}
