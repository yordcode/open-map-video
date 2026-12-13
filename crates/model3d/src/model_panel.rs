//! Draw-owned image frames for parented model content.
use anyhow::{Result, ensure};
use std::sync::Arc;
#[derive(Clone, Debug)]
pub struct Frame {
    pub size: [u32; 2],
    /// Straight-alpha sRGB RGBA8, shared immutably with this draw request.
    pub rgba: Arc<[u8]>,
}
impl Frame {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.size.iter().all(|v| *v > 0 && *v <= 4096),
            "Panel image extent exceeds 4096 pixels or is empty"
        );
        ensure!(
            self.rgba.len() == self.size[0] as usize * self.size[1] as usize * 4,
            "Panel RGBA byte count does not match extent"
        );
        Ok(())
    }
    pub(crate) fn image(&self) -> crate::model_texture::Image {
        crate::model_texture::Image {
            size: self.size,
            rgba: self.rgba.clone(),
            encoded: Arc::from([]),
            mime: "image/raw",
        }
    }
}
/// Immutable egui output; coordinates and clips are in physical raster pixels.
#[derive(Clone, Debug)]
pub struct VectorTexture {
    pub image: Arc<egui::ColorImage>,
    pub options: egui::TextureOptions,
}
#[derive(Clone)]
pub struct VectorFrame {
    pub size: [u32; 2],
    pub jobs: Arc<[egui::ClippedPrimitive]>,
    pub textures: std::collections::BTreeMap<egui::TextureId, VectorTexture>,
}
impl VectorFrame {
    /// Includes source images/meshes, the gamma scratch target and sRGB output mip pyramid.
    pub fn byte_cost(&self) -> Result<usize> {
        ensure!(
            self.size.iter().all(|v| *v > 0 && *v <= 4096),
            "Invalid vector content extent"
        );
        let mut pixels = 0usize;
        let mut size = self.size;
        loop {
            pixels = pixels
                .checked_add(size[0] as usize * size[1] as usize)
                .ok_or_else(|| anyhow::anyhow!("Vector image budget overflow"))?;
            if size == [1, 1] || size.contains(&0) {
                break;
            }
            size = size.map(|v| (v / 2).max(1));
        }
        let mut bytes = pixels
            .checked_mul(4)
            .and_then(|v| v.checked_add(self.size[0] as usize * self.size[1] as usize * 4))
            .ok_or_else(|| anyhow::anyhow!("Vector image budget overflow"))?;
        for texture in self.textures.values() {
            bytes = bytes
                .checked_add(texture.image.pixels.len() * 4)
                .ok_or_else(|| anyhow::anyhow!("Vector source image budget overflow"))?;
        }
        for job in self.jobs.iter() {
            if let egui::epaint::Primitive::Mesh(mesh) = &job.primitive {
                bytes = bytes
                    .checked_add(mesh.vertices.len() * 20 + mesh.indices.len() * 4)
                    .ok_or_else(|| anyhow::anyhow!("Vector mesh budget overflow"))?;
            }
        }
        Ok(bytes)
    }
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.size.iter().all(|v| *v > 0 && *v <= 4096),
            "Invalid vector content extent"
        );
        ensure!(
            self.jobs.len() <= 16384 && self.textures.len() <= 32,
            "Vector content exceeds draw/texture count"
        );
        let premultiplied = |c: egui::Color32| c.r() <= c.a() && c.g() <= c.a() && c.b() <= c.a();
        for texture in self.textures.values() {
            let image = &texture.image;
            ensure!(
                image.size.iter().all(|v| *v > 0 && *v <= 4096)
                    && image.pixels.len() == image.size[0] * image.size[1],
                "Invalid vector source texture"
            );
            ensure!(
                image.pixels.iter().copied().all(premultiplied),
                "Vector textures require premultiplied alpha without additive colors"
            );
        }
        let mut vertices = 0usize;
        let mut indices = 0usize;
        for job in self.jobs.iter() {
            ensure!(
                job.clip_rect.min.is_finite() && job.clip_rect.max.is_finite(),
                "Invalid vector clip"
            );
            let egui::epaint::Primitive::Mesh(mesh) = &job.primitive else {
                anyhow::bail!("Callbacks cannot be nested in model content");
            };
            ensure!(
                self.textures.contains_key(&mesh.texture_id),
                "Missing vector mesh texture"
            );
            vertices = vertices
                .checked_add(mesh.vertices.len())
                .ok_or_else(|| anyhow::anyhow!("Vector vertex budget overflow"))?;
            indices = indices
                .checked_add(mesh.indices.len())
                .ok_or_else(|| anyhow::anyhow!("Vector index budget overflow"))?;
            ensure!(
                vertices <= 1_000_000
                    && indices <= 3_000_000
                    && mesh.indices.len().is_multiple_of(3),
                "Vector geometry exceeds budget"
            );
            ensure!(
                mesh.indices
                    .iter()
                    .all(|i| (*i as usize) < mesh.vertices.len()),
                "Invalid vector mesh index"
            );
            ensure!(
                mesh.vertices.iter().all(|v| v.pos.is_finite()
                    && v.uv.is_finite()
                    && v.pos.x.abs() <= 1e6
                    && v.pos.y.abs() <= 1e6
                    && v.uv.x.abs() <= 1e6
                    && v.uv.y.abs() <= 1e6
                    // egui represents additive light with RGB and zero alpha.
                    && (v.color.a() == 0 || premultiplied(v.color))),
                "Invalid vector vertex/color"
            );
        }
        ensure!(
            self.byte_cost()? <= 64 * 1024 * 1024,
            "Vector content resources exceed 64 MiB"
        );
        Ok(())
    }
}
/// Applies egui texture deltas while older draw-owned frames retain their original pixels.
#[derive(Default)]
pub struct TextureSnapshots {
    images: std::collections::BTreeMap<egui::TextureId, VectorTexture>,
}
impl TextureSnapshots {
    pub fn frame(
        &mut self,
        size: [u32; 2],
        jobs: Vec<egui::ClippedPrimitive>,
        delta: &egui::TexturesDelta,
    ) -> Result<VectorFrame> {
        use anyhow::Context;
        let mut images = self.images.clone();
        let used = jobs
            .iter()
            .filter_map(|job| {
                if let egui::epaint::Primitive::Mesh(mesh) = &job.primitive {
                    Some(mesh.texture_id)
                } else {
                    None
                }
            })
            .collect::<std::collections::BTreeSet<_>>();
        for id in &delta.free {
            if !used.contains(id) {
                images.remove(id);
            }
        }
        ensure!(
            delta.set.len() <= 32,
            "Vector texture update count exceeds budget"
        );
        for (id, changes) in &delta.set {
            for change in changes {
                let egui::ImageData::Color(image) = &change.image;
                ensure!(
                    image.size.iter().all(|v| *v > 0 && *v <= 4096)
                        && image.pixels.len() == image.size[0] * image.size[1],
                    "Invalid vector texture delta"
                );
                if let Some([x, y]) = change.pos {
                    let old = images
                        .get_mut(id)
                        .context("Partial update without a vector source image")?;
                    ensure!(
                        x.checked_add(image.size[0])
                            .is_some_and(|v| v <= old.image.size[0])
                            && y.checked_add(image.size[1])
                                .is_some_and(|v| v <= old.image.size[1]),
                        "Vector source update exceeds its image"
                    );
                    let target = Arc::make_mut(&mut old.image);
                    let width = target.size[0];
                    for row in 0..image.size[1] {
                        let from = row * image.size[0];
                        let to = (y + row) * width + x;
                        target.pixels[to..to + image.size[0]]
                            .copy_from_slice(&image.pixels[from..from + image.size[0]]);
                    }
                    old.options = change.options;
                } else {
                    images.insert(
                        *id,
                        VectorTexture {
                            image: image.clone(),
                            options: change.options,
                        },
                    );
                }
                ensure!(
                    images.len() <= 32
                        && images
                            .values()
                            .map(|v| v.image.pixels.len() * 4)
                            .sum::<usize>()
                            <= 64 * 1024 * 1024,
                    "Vector source cache exceeds budget"
                );
            }
        }
        let mut textures = std::collections::BTreeMap::new();
        for job in &jobs {
            if let egui::epaint::Primitive::Mesh(mesh) = &job.primitive {
                textures.entry(mesh.texture_id).or_insert(
                    images
                        .get(&mesh.texture_id)
                        .context("Missing vector texture snapshot")?
                        .clone(),
                );
            }
        }
        let frame = VectorFrame {
            size,
            jobs: jobs.into(),
            textures,
        };
        frame.validate()?;
        for id in &delta.free {
            images.remove(id);
        }
        ensure!(
            images.len() <= 32
                && images
                    .values()
                    .map(|v| v.image.pixels.len() * 4)
                    .sum::<usize>()
                    <= 64 * 1024 * 1024,
            "Vector source cache exceeds budget"
        );
        self.images = images;
        Ok(frame)
    }
}
pub(crate) fn model(double_sided: bool) -> Result<crate::model_asset::Model> {
    use base64::Engine as _;
    let mut bin = Vec::new();
    for p in [
        [-0.5f32, 0.5, 0.],
        [0.5, 0.5, 0.],
        [0.5, -0.5, 0.],
        [-0.5, -0.5, 0.],
    ] {
        for x in p {
            bin.extend(x.to_le_bytes());
        }
    }
    for p in [[0f32, 0.], [1., 0.], [1., 1.], [0., 1.]] {
        for x in p {
            bin.extend(x.to_le_bytes());
        }
    }
    for i in [0u16, 2, 1, 0, 3, 2] {
        bin.extend(i.to_le_bytes());
    }
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_raw(1, 1, vec![255; 4])
        .unwrap()
        .write_to(&mut png, image::ImageFormat::Png)?;
    let json = serde_json::json!({"asset":{"version":"2.0"},"extensionsUsed":["KHR_materials_unlit"],"buffers":[{"byteLength":bin.len(),"uri":format!("data:application/octet-stream;base64,{}",base64::engine::general_purpose::STANDARD.encode(bin))}],"bufferViews":[{"buffer":0,"byteOffset":0,"byteLength":48},{"buffer":0,"byteOffset":48,"byteLength":32},{"buffer":0,"byteOffset":80,"byteLength":12}],"accessors":[{"bufferView":0,"componentType":5126,"count":4,"type":"VEC3","min":[-0.5,-0.5,0],"max":[0.5,0.5,0]},{"bufferView":1,"componentType":5126,"count":4,"type":"VEC2"},{"bufferView":2,"componentType":5123,"count":6,"type":"SCALAR"}],"images":[{"uri":format!("data:image/png;base64,{}",base64::engine::general_purpose::STANDARD.encode(png.into_inner()))}],"textures":[{"source":0,"sampler":0}],"samplers":[{"wrapS":33071,"wrapT":33071,"magFilter":9729,"minFilter":9987}],"materials":[{"doubleSided":double_sided,"alphaMode":"BLEND","extensions":{"KHR_materials_unlit":{}},"pbrMetallicRoughness":{"baseColorTexture":{"index":0}}}],"meshes":[{"primitives":[{"attributes":{"POSITION":0,"TEXCOORD_0":1},"indices":2,"material":0}]}],"nodes":[{"mesh":0}],"scenes":[{"nodes":[0]}],"scene":0});
    crate::model_asset::load_bytes(&serde_json::to_vec(&json)?, None)
}
pub const RELIEF_STEPS: u32 = 16;

/// Sample the same glyph mask through the depth of a unit relief.
pub(crate) fn relief_model(double_sided: bool) -> Result<crate::model_asset::Model> {
    let mut model = model(double_sided)?;
    let panel = &mut model.meshes[0][0];
    let front = panel.vertices.clone();
    let triangles = panel.indices.clone();
    for step in 1..=RELIEF_STEPS {
        let offset = panel.vertices.len() as u32;
        panel
            .vertices
            .extend(front.iter().cloned().map(|mut vertex| {
                vertex.position[2] = -(step as f32) / RELIEF_STEPS as f32;
                for channel in &mut vertex.color[..3] {
                    *channel *= 0.52;
                }
                vertex
            }));
        panel
            .indices
            .extend(triangles.iter().map(|index| offset + index));
    }
    model.bounds[0].z = -1.;
    Ok(model)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn panel_frame_and_unit_geometry_are_bounded() {
        let frame = Frame {
            size: [2, 1],
            rgba: std::sync::Arc::from([255u8; 8]),
        };
        assert!(frame.validate().is_ok());
        for size in [[0, 1], [1, 0], [4097, 1], [4096, 4096]] {
            assert!(
                Frame {
                    size,
                    rgba: frame.rgba.clone()
                }
                .validate()
                .is_err()
            );
        }
        assert!(
            Frame {
                size: [4096, 1],
                rgba: Arc::from(vec![255; 4096 * 4])
            }
            .validate()
            .is_ok()
        );
        let model = model(false).unwrap();
        assert!(model.animations.is_none());
        assert_eq!(model.instances.len(), 1);
        assert_eq!(model.meshes[0][0].vertices.len(), 4);
        assert_eq!(model.meshes[0][0].indices.len(), 6);
        assert!(model.meshes[0][0].unlit);
        assert_eq!(
            model.meshes[0][0].alpha,
            crate::model_asset::AlphaMode::Blend
        );
        assert!(!model.meshes[0][0].double_sided);
        assert_eq!(
            model.bounds,
            [glam::vec3(-0.5, -0.5, 0.), glam::vec3(0.5, 0.5, 0.)]
        );
    }
}

#[cfg(test)]
#[path = "model_vector_tests.rs"]
mod vector_tests;
