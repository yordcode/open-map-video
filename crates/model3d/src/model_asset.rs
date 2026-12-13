//! Validated model data for the depth-rendering prototype.
pub mod catalog;
mod dae;
mod fbx;
mod mesh;
mod obj;
mod ply;
mod stl;

use anyhow::{Context, Result, ensure};
use base64::Engine as _;
use glam::{Mat4, Vec3};
use std::{
    collections::HashSet,
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    sync::Arc,
};
const FILE_LIMIT: usize = 64 * 1024 * 1024;
const JSON_LIMIT: usize = 8 * 1024 * 1024;
const RESOURCE_LIMIT: usize = 128 * 1024 * 1024;
#[derive(Clone, Debug, PartialEq)]
pub struct Vertex {
    pub position: [f32; 3],
    pub uv: [f32; 2],
    /// Metallic/roughness, occlusion and emissive UVs.
    pub map_uvs: [[f32; 2]; 3],
    pub normal: [f32; 3],
    pub normal_uv: [f32; 2],
    pub tangent: [f32; 4],
    pub color: [f32; 4],
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AlphaMode {
    Opaque,
    Mask { cutoff: f32 },
    Blend,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Primitive {
    pub unlit: bool,
    pub metallic: f32,
    pub roughness: f32,
    pub emissive: [f32; 3],
    pub alpha: AlphaMode,
    pub double_sided: bool,
    pub texture: Option<usize>,
    /// Metallic/roughness, occlusion and emissive texture indices.
    pub maps: [Option<usize>; 3],
    pub occlusion_strength: f32,
    pub normal_texture: Option<usize>,
    pub normal_scale: f32,
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct MaterialKey(pub [Option<usize>; 5]);
impl From<Option<usize>> for MaterialKey {
    fn from(base: Option<usize>) -> Self {
        Self([base, None, None, None, None])
    }
}
impl Primitive {
    pub(crate) fn material_key(&self) -> MaterialKey {
        MaterialKey([
            self.texture,
            self.maps[0],
            self.maps[1],
            self.maps[2],
            self.normal_texture,
        ])
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct Instance {
    pub node: usize,
    pub mesh: usize,
    pub world: Mat4,
    pub(crate) weights: Vec<f32>,
    skin: Option<Arc<crate::model_skin::Skin>>,
    pub(crate) palette: Vec<Mat4>,
    deformed: Option<Arc<[Primitive]>>,
}
impl Instance {
    pub(crate) fn apply_node_pose(
        &mut self,
        transform: Mat4,
        worlds: impl Fn(usize) -> Option<Mat4>,
    ) -> Result<()> {
        if let Some(skin) = &self.skin {
            self.palette = skin.palette(worlds)?;
            // The joint palette already produces selected-scene coordinates.
            // glTF ignores the skinned mesh node's transform for its geometry.
            self.world = Mat4::IDENTITY;
        } else {
            let determinant = transform.determinant();
            ensure!(
                transform.is_finite()
                    && determinant.is_finite()
                    && determinant.abs() > 1e-12
                    && transform.w_axis.truncate().abs().max_element() <= 1e12,
                "Invalid or singular mesh transform"
            );
            self.world = transform;
        }
        Ok(())
    }

    pub(crate) fn geometry<'a>(&'a self, meshes: &'a [Vec<Primitive>]) -> Option<&'a [Primitive]> {
        self.deformed
            .as_deref()
            .or_else(|| meshes.get(self.mesh).map(Vec::as_slice))
    }

    fn deform(
        &mut self,
        meshes: &[Vec<Primitive>],
        inputs: &[Vec<crate::model_morph::Input>],
        tangent_work: &mut usize,
    ) -> Result<()> {
        self.deformed = None;
        if self.palette.is_empty() && self.weights.iter().all(|&weight| weight == 0.) {
            return Ok(());
        }
        let primitives = &meshes[self.mesh];
        let parts = inputs[self.mesh]
            .iter()
            .zip(primitives)
            .map(|(input, base)| {
                let (vertices, indices) =
                    input.geometry(&self.weights, &self.palette, 1_000_000, tangent_work)?;
                Ok(Primitive {
                    vertices,
                    indices,
                    ..base.clone()
                })
            })
            .collect::<Result<Vec<_>>>()?;
        self.deformed = Some(parts.into());
        Ok(())
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct Pose {
    pub instances: Vec<Instance>,
    pub bounds: [Vec3; 2],
}
pub struct Model {
    pub animations: Option<crate::model_animation::Animations>,
    pub meshes: Vec<Vec<Primitive>>,
    pub instances: Vec<Instance>,
    pub bounds: [Vec3; 2],
    pub document: gltf::Document,
    pub buffers: Vec<Vec<u8>>,
    pub images: std::collections::BTreeMap<usize, crate::model_texture::Image>,
    pub textures: std::collections::BTreeMap<usize, crate::model_texture::Texture>,
    pub texture_quality: crate::model_texture::Quality,
    morph: Vec<Vec<crate::model_morph::Input>>,
}
impl Model {
    /// Sample node transforms, joint palettes and morph weights in clip seconds.
    pub fn animated_pose(&self, clip: usize, time: f64) -> Result<Pose> {
        ensure!(
            self.instances.len() <= 4096,
            "Animated instance budget exceeded"
        );
        let mut instances = self
            .animations
            .as_ref()
            .context("Model has no embedded animations")?
            .sample(clip, time, &self.instances)?;
        let mut bounds = [Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)];
        let mut vertices = 0usize;
        let mut tangent_work = 0;
        for (instance, original) in instances.iter_mut().zip(&self.instances) {
            if instance.weights != original.weights || instance.palette != original.palette {
                instance.deform(&self.meshes, &self.morph, &mut tangent_work)?;
            }
            for primitive in instance
                .geometry(&self.meshes)
                .context("Invalid animated mesh instance")?
            {
                vertices = vertices
                    .checked_add(primitive.vertices.len())
                    .context("Animated vertex count overflow")?;
                ensure!(vertices <= 4_000_000, "Animated vertex work exceeds budget");
                for vertex in &primitive.vertices {
                    let point = instance.world.transform_point3(Vec3::from(vertex.position));
                    ensure!(
                        point.is_finite() && point.abs().max_element() <= 1e12,
                        "Animated vertex exceeds supported range"
                    );
                    bounds[0] = bounds[0].min(point);
                    bounds[1] = bounds[1].max(point);
                }
            }
        }
        ensure!(
            bounds.iter().all(|bound| bound.is_finite()),
            "Animated model has no geometry"
        );
        Ok(Pose { instances, bounds })
    }

    pub fn deformation_decoded_bytes(&self) -> usize {
        let source = self
            .morph
            .iter()
            .flatten()
            .map(crate::model_morph::Input::bytes)
            .sum::<usize>();
        let poses = self
            .instances
            .iter()
            .filter(|instance| !instance.weights.is_empty() || !instance.palette.is_empty())
            .map(|instance| {
                self.meshes[instance.mesh]
                    .iter()
                    .map(|p| p.vertices.len() * std::mem::size_of::<Vertex>() + p.indices.len() * 4)
                    .sum::<usize>()
                    + instance.palette.len() * std::mem::size_of::<Mat4>()
            })
            .sum::<usize>();
        // Reserve defaults plus two sampled geometry snapshots.
        source + poses * if self.animations.is_some() { 3 } else { 1 }
    }

    pub(crate) fn image_roles(&self) -> Result<std::collections::BTreeSet<(usize, bool)>> {
        let mut roles = std::collections::BTreeSet::new();
        for part in self.meshes.iter().flatten() {
            for (slot, index) in part.material_key().0.into_iter().enumerate() {
                if let Some(index) = index {
                    let texture = self
                        .textures
                        .get(&index)
                        .context("Missing material texture")?;
                    ensure!(
                        self.images.contains_key(&texture.image),
                        "Missing material image"
                    );
                    roles.insert((texture.image, slot == 0 || slot == 3));
                }
            }
        }
        Ok(roles)
    }
    pub fn gpu_image_bytes(&self) -> Result<usize> {
        Ok(self
            .image_roles()?
            .iter()
            .map(|(image, _)| self.images[image].mip_bytes_for(self.texture_quality))
            .sum())
    }
}
/// Immutable encoded geometry is shared across project/history clones.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Asset {
    pub name: String,
    pub digest: String,
    // Weak metadata identities must not retain the encoded payload allocation.
    pub glb: std::sync::Arc<String>,
}
impl Asset {
    pub fn import(path: &Path) -> Result<(Self, Model)> {
        Self::import_impl(path, false)
    }
    pub fn import_animated(path: &Path) -> Result<(Self, Model)> {
        Self::import_impl(path, true)
    }
    fn import_impl(path: &Path, animated: bool) -> Result<(Self, Model)> {
        let extension = path.extension().and_then(|extension| extension.to_str());
        let bytes = match extension.map(str::to_ascii_lowercase).as_deref() {
            Some("obj") => obj::convert(path)?,
            Some("stl") => stl::convert(path)?,
            Some("ply") => ply::convert(path)?,
            Some("fbx") => fbx::convert(path)?,
            Some("dae") => dae::convert(path)?,
            _ => {
                let original = if animated {
                    load_animated(path)?
                } else {
                    load(path)?
                };
                pack(&original)?
            }
        };
        let name = path
            .file_name()
            .context("Model has no filename")?
            .to_string_lossy()
            .into_owned();
        Self::from_glb(name, bytes, animated)
    }

    fn from_glb(name: String, bytes: Vec<u8>, animated: bool) -> Result<(Self, Model)> {
        let model = if animated {
            load_animated_bytes(&bytes, None)
        } else {
            load_bytes(&bytes, None)
        }
        .context("Validate portable model")?;
        let asset = Self {
            name,
            digest: digest(&bytes),
            glb: base64::engine::general_purpose::STANDARD
                .encode(bytes)
                .into(),
        };
        Ok((asset, model))
    }
    pub fn load(&self) -> Result<Model> {
        self.load_impl(false)
    }
    pub fn load_animated(&self) -> Result<Model> {
        self.load_impl(true)
    }
    fn load_impl(&self, animated: bool) -> Result<Model> {
        ensure!(
            self.glb.len() <= FILE_LIMIT.div_ceil(3) * 4,
            "Encoded model exceeds budget"
        );
        ensure!(
            self.digest.len() == 64 && self.digest.bytes().all(|b| b.is_ascii_hexdigit()),
            "Invalid model digest"
        );
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(self.glb.as_bytes())
            .context("Decode model asset")?;
        ensure!(
            bytes.len() <= FILE_LIMIT && bytes.starts_with(b"glTF"),
            "Embedded model must be a bounded GLB"
        );
        ensure!(
            digest(&bytes) == self.digest,
            "Model digest does not match its contents"
        );
        if animated {
            load_animated_bytes(&bytes, None)
        } else {
            load_bytes(&bytes, None)
        }
    }
}
fn digest(bytes: &[u8]) -> String {
    use sha2::Digest as _;
    sha2::Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
/// Consolidate the validated source document into a GLB with no external resources.
pub fn pack(model: &Model) -> Result<Vec<u8>> {
    let mut binary = vec![];
    let mut offsets = vec![];
    for buffer in model.document.buffers() {
        let bytes = model
            .buffers
            .get(buffer.index())
            .context("Missing source buffer")?;
        ensure!(buffer.length() <= bytes.len(), "Truncated source buffer");
        let size = binary
            .len()
            .checked_add(buffer.length())
            .context("Packed buffer overflow")?;
        ensure!(size <= FILE_LIMIT, "Packed model exceeds budget");
        offsets.push(binary.len());
        binary.extend_from_slice(&bytes[..buffer.length()]);
        while !binary.len().is_multiple_of(4) {
            binary.push(0);
        }
    }
    let mut json = serde_json::to_value(model.document.clone().into_json())?;
    json["buffers"] = serde_json::json!([{"byteLength":binary.len()}]);
    for view in model.document.views() {
        let offset = offsets
            .get(view.buffer().index())
            .context("Missing buffer offset")?
            .checked_add(view.offset())
            .context("Packed view overflow")?;
        let row = json
            .get_mut("bufferViews")
            .and_then(|v| v.as_array_mut())
            .and_then(|v| v.get_mut(view.index()))
            .context("Missing source buffer view")?;
        row["buffer"] = serde_json::json!(0);
        row["byteOffset"] = serde_json::json!(offset);
    }
    let used = model
        .document
        .meshes()
        .flat_map(|m| {
            m.primitives()
                .filter_map(|p| p.material().index())
                .collect::<Vec<_>>()
        })
        .collect::<std::collections::BTreeSet<_>>();
    let materials = json
        .get("materials")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let mut kept = vec![];
    let mut remap = std::collections::BTreeMap::new();
    for old in used {
        remap.insert(old, kept.len());
        kept.push(
            materials
                .get(old)
                .context("Missing source material")?
                .clone(),
        );
    }
    if let Some(meshes) = json.get_mut("meshes").and_then(|v| v.as_array_mut()) {
        for mesh in meshes {
            if let Some(parts) = mesh.get_mut("primitives").and_then(|v| v.as_array_mut()) {
                for primitive in parts {
                    if let Some(old) = primitive.get("material").and_then(|v| v.as_u64()) {
                        let index = remap
                            .get(&(old as usize))
                            .context("Missing material remap")?;
                        primitive["material"] = serde_json::json!(index);
                    }
                }
            }
        }
    }
    let root = json
        .as_object_mut()
        .context("Model root is not an object")?;
    if kept.is_empty() {
        root.remove("materials");
    } else {
        root.insert("materials".into(), serde_json::Value::Array(kept));
    }
    crate::model_texture::pack_resources(&mut json, &mut binary, model)?;
    json["buffers"][0]["byteLength"] = serde_json::json!(binary.len());
    encode_glb(&json, binary)
}

fn encode_glb(document: &serde_json::Value, binary: Vec<u8>) -> Result<Vec<u8>> {
    let mut json = serde_json::to_vec(document)?;
    ensure!(json.len() <= JSON_LIMIT, "Packed model JSON exceeds budget");
    while !json.len().is_multiple_of(4) {
        json.push(b' ');
    }
    let length = 28usize
        .checked_add(json.len())
        .and_then(|v| v.checked_add(binary.len()))
        .context("Packed GLB overflow")?;
    ensure!(length <= FILE_LIMIT, "Packed GLB exceeds budget");
    let mut bytes = Vec::with_capacity(length);
    for word in [
        0x46546c67u32,
        2,
        length as u32,
        json.len() as u32,
        0x4e4f534a,
    ] {
        bytes.extend(word.to_le_bytes());
    }
    bytes.extend(json);
    bytes.extend((binary.len() as u32).to_le_bytes());
    bytes.extend(0x004e4942u32.to_le_bytes());
    bytes.extend(binary);
    Ok(bytes)
}
fn read_limited(path: &Path) -> Result<Vec<u8>> {
    let file = File::open(path).with_context(|| format!("Open {}", path.display()))?;
    ensure!(
        file.metadata()?.len() <= FILE_LIMIT as u64,
        "Resource exceeds 64 MiB"
    );
    let mut bytes = vec![];
    file.take((FILE_LIMIT + 1) as u64).read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= FILE_LIMIT, "Resource grew beyond 64 MiB");
    Ok(bytes)
}
fn decoded_path(uri: &str) -> Result<PathBuf> {
    ensure!(
        !uri.contains([':', '?', '#', '\\']),
        "Only relative local resource URIs are supported"
    );
    let input = uri.as_bytes();
    let mut output = vec![];
    let mut i = 0;
    while i < input.len() {
        if input[i] == b'%' {
            ensure!(i + 2 < input.len(), "Truncated URI escape");
            let hex = std::str::from_utf8(&input[i + 1..i + 3])?;
            output.push(u8::from_str_radix(hex, 16).context("Invalid URI escape")?);
            i += 3;
        } else {
            output.push(input[i]);
            i += 1;
        }
    }
    let path = PathBuf::from(String::from_utf8(output)?);
    ensure!(
        !path.is_absolute() && !path.to_string_lossy().contains([':', '\\']),
        "Absolute resource path is not allowed"
    );
    Ok(path)
}
pub(crate) fn resource(uri: &str, root: Option<&Path>) -> Result<Vec<u8>> {
    if uri.starts_with("data:") {
        let (header, data) = uri.split_once(',').context("Malformed data URI")?;
        ensure!(
            header.ends_with(";base64"),
            "Data buffers must be base64 encoded"
        );
        ensure!(
            data.len() <= FILE_LIMIT * 4 / 3 + 8,
            "Embedded resource exceeds budget"
        );
        let bytes = base64::engine::general_purpose::STANDARD.decode(data)?;
        ensure!(
            bytes.len() <= FILE_LIMIT,
            "Embedded resource exceeds budget"
        );
        return Ok(bytes);
    }
    let root = root
        .context("External resources require an asset directory")?
        .canonicalize()?;
    let path = root
        .join(decoded_path(uri)?)
        .canonicalize()
        .context("Missing model resource")?;
    ensure!(
        path.starts_with(&root),
        "Resource escapes the asset directory"
    );
    read_limited(&path)
}
pub fn load(path: &Path) -> Result<Model> {
    let path = path.canonicalize()?;
    load_bytes(&read_limited(&path)?, path.parent())
}
pub fn load_bytes(bytes: &[u8], root: Option<&Path>) -> Result<Model> {
    load_bytes_impl(bytes, root, false)
}
/// Opt in to validated animation data; static Scene rendering remains guarded.
pub fn load_animated_bytes(bytes: &[u8], root: Option<&Path>) -> Result<Model> {
    load_bytes_impl(bytes, root, true)
}
pub fn load_animated(path: &Path) -> Result<Model> {
    let path = path.canonicalize().context("Resolve animated model path")?;
    load_animated_bytes(&read_limited(&path)?, path.parent())
}
fn load_bytes_impl(bytes: &[u8], root: Option<&Path>, allow_animation: bool) -> Result<Model> {
    ensure!(bytes.len() <= FILE_LIMIT, "Model file exceeds 64 MiB");
    let json_size = if bytes.starts_with(b"glTF") {
        ensure!(bytes.len() >= 20, "Truncated GLB header");
        u32::from_le_bytes(bytes[12..16].try_into()?) as usize
    } else {
        bytes.len()
    };
    ensure!(json_size <= JSON_LIMIT, "Model JSON exceeds 8 MiB");
    crate::model_texture::validate_transform_json(bytes)?;
    if allow_animation {
        crate::model_animation::validate_json(bytes)?;
    }
    let gltf = gltf::Gltf::from_slice(bytes).context("Invalid glTF 2 document")?;
    let document = gltf.document;
    ensure!(
        document
            .extensions_required()
            .all(|name| matches!(name, "KHR_texture_transform" | "KHR_materials_unlit")),
        "Required glTF extension is not supported"
    );
    ensure!(
        allow_animation || document.animations().next().is_none(),
        "Embedded animation is not yet supported by this static prototype"
    );
    ensure!(
        document.nodes().len() <= 8192 && document.meshes().len() <= 2048,
        "Scene exceeds node/mesh budget"
    );
    let mut buffers = vec![];
    let mut total = 0usize;
    for buffer in document.buffers() {
        let data = match buffer.source() {
            gltf::buffer::Source::Bin => {
                gltf.blob.as_ref().context("Missing GLB BIN chunk")?.clone()
            }
            gltf::buffer::Source::Uri(uri) => resource(uri, root)?,
        };
        ensure!(
            buffer.length() <= data.len(),
            "Truncated buffer {}",
            buffer.index()
        );
        total = total
            .checked_add(data.len())
            .context("Resource byte overflow")?;
        ensure!(total <= RESOURCE_LIMIT, "Resource budget exceeds 128 MiB");
        buffers.push(data);
    }
    for view in document.views() {
        let end = view
            .offset()
            .checked_add(view.length())
            .context("Buffer view overflow")?;
        ensure!(
            end <= buffers[view.buffer().index()].len() && end <= view.buffer().length(),
            "Buffer view exceeds resource"
        );
    }
    crate::model_accessor::validate(&document, &buffers)?;
    let animations = crate::model_animation::read(&document, &buffers)?;
    let skins = crate::model_skin::read(&document, &buffers)?;
    let skinned_meshes = document
        .nodes()
        .filter(|node| node.skin().is_some())
        .filter_map(|node| node.mesh().map(|mesh| mesh.index()))
        .collect::<HashSet<_>>();
    let mut textures = crate::model_texture::Loader::new(root, &buffers, total);
    let mut meshes = vec![];
    let mut morph = vec![];
    let mut morph_budget = crate::model_morph::MAX_DELTA_ROWS;
    let mut influence_budget = crate::model_skin::MAX_INFLUENCE_ROWS;
    let mut vertices = 0usize;
    let mut runtime_vertices = 0usize;
    let mut tangent_work = 0usize;
    let mut indices_total = 0usize;
    let mut primitives = 0;
    for mesh in document.meshes() {
        let mut parts = vec![];
        let mut inputs = vec![];
        let targets = crate::model_morph::target_count(&mesh);
        let skinned = skinned_meshes.contains(&mesh.index());
        if let Some(weights) = mesh.weights() {
            ensure!(
                weights.len() == targets
                    && weights
                        .iter()
                        .copied()
                        .all(crate::model_morph::weight_valid),
                "Invalid mesh morph weights"
            );
        }
        for primitive in mesh.primitives() {
            primitives += 1;
            ensure!(primitives <= 4096, "Primitive budget exceeded");
            ensure!(
                primitive.mode() == gltf::mesh::Mode::Triangles,
                "Only triangle primitives are supported"
            );
            let material = primitive.material();
            let alpha = match material.alpha_mode() {
                gltf::material::AlphaMode::Opaque => AlphaMode::Opaque,
                gltf::material::AlphaMode::Mask => {
                    let cutoff = material.alpha_cutoff().unwrap_or(0.5);
                    ensure!(
                        cutoff.is_finite() && cutoff >= 0.,
                        "Invalid model alpha cutoff"
                    );
                    AlphaMode::Mask { cutoff }
                }
                gltf::material::AlphaMode::Blend => AlphaMode::Blend,
            };
            ensure!(
                material
                    .extensions()
                    .is_none_or(|e| e.keys().all(|key| key == "KHR_materials_unlit")),
                "Material extensions are not yet supported"
            );
            let pbr = material.pbr_metallic_roughness();
            let metallic = pbr.metallic_factor();
            let roughness = pbr.roughness_factor();
            let emissive = material.emissive_factor();
            ensure!(
                [metallic, roughness]
                    .iter()
                    .chain(&emissive)
                    .all(|v| v.is_finite() && (0.0..=1.0).contains(v)),
                "Invalid metallic/roughness/emissive factor"
            );
            let normal_scale = material.normal_texture().map_or(1., |v| v.scale());
            ensure!(normal_scale.is_finite(), "Invalid normal texture scale");
            let occlusion_strength = material.occlusion_texture().map_or(1., |v| v.strength());
            ensure!(
                occlusion_strength.is_finite() && (0.0..=1.0).contains(&occlusion_strength),
                "Invalid occlusion strength"
            );
            let position = primitive
                .get(&gltf::Semantic::Positions)
                .context("Mesh has no POSITION accessor")?;
            ensure!(
                position.count() <= 1_000_000usize.saturating_sub(vertices),
                "Vertex budget exceeded before decoding"
            );
            for (_, attribute) in primitive.attributes() {
                ensure!(
                    attribute.count() == position.count(),
                    "Attribute count differs from POSITION"
                );
            }
            if let Some(index) = primitive.indices() {
                ensure!(
                    index.count() <= 3_000_000usize.saturating_sub(indices_total),
                    "Index budget exceeded before decoding"
                );
            }
            let reader = primitive.reader(|b| Some(buffers[b.index()].as_slice()));
            let positions = reader
                .read_positions()
                .context("Mesh has no readable POSITION")?
                .collect::<Vec<_>>();
            vertices = vertices
                .checked_add(positions.len())
                .context("Vertex count overflow")?;
            ensure!(vertices <= 1_000_000, "Vertex budget exceeded");
            ensure!(
                positions
                    .iter()
                    .flatten()
                    .all(|v| v.is_finite() && v.abs() <= 1e6),
                "Nonfinite or excessive vertex coordinate"
            );
            use crate::model_texture::Coordinates;
            let read_uv = |coordinates: Coordinates| -> Result<Vec<[f32; 2]>> {
                let uv = reader
                    .read_tex_coords(coordinates.set())
                    .with_context(|| {
                        format!("Material texture needs TEXCOORD_{}", coordinates.set())
                    })?
                    .into_f32()
                    .collect::<Vec<_>>();
                coordinates.apply(uv, positions.len())
            };
            let (texture, uvs) = if let Some(info) = pbr.base_color_texture() {
                (
                    Some(textures.load(info.texture())?),
                    Some(read_uv(Coordinates::info(&info)?)?),
                )
            } else {
                (None, None)
            };
            let mut maps = [None; 3];
            let mut map_uvs: [Option<Vec<[f32; 2]>>; 3] = [None, None, None];
            if let Some(info) = pbr.metallic_roughness_texture() {
                maps[0] = Some(textures.load(info.texture())?);
                map_uvs[0] = Some(read_uv(Coordinates::info(&info)?)?);
            }
            if let Some(info) = material.occlusion_texture() {
                maps[1] = Some(textures.load(info.texture())?);
                map_uvs[1] = Some(read_uv(Coordinates::occlusion(&info)?)?);
            }
            if let Some(info) = material.emissive_texture() {
                maps[2] = Some(textures.load(info.texture())?);
                map_uvs[2] = Some(read_uv(Coordinates::info(&info)?)?);
            }
            let (normal_texture, normal_uvs) = if let Some(info) = material.normal_texture() {
                (
                    Some(textures.load(info.texture())?),
                    Some(read_uv(Coordinates::normal(&info)?)?),
                )
            } else {
                (None, None)
            };
            let indices = reader
                .read_indices()
                .map(|i| i.into_u32().collect::<Vec<_>>())
                .unwrap_or_else(|| (0..positions.len() as u32).collect());
            ensure!(
                indices.len().is_multiple_of(3) && !indices.is_empty(),
                "Invalid triangle index count"
            );
            indices_total += indices.len();
            ensure!(
                indices_total <= 3_000_000
                    && indices.iter().all(|i| (*i as usize) < positions.len()),
                "Index exceeds vertex range or budget"
            );
            let normals = reader.read_normals().map(|n| n.collect::<Vec<_>>());
            if let Some(n) = &normals {
                ensure!(
                    n.len() == positions.len() && n.iter().flatten().all(|v| v.is_finite()),
                    "Invalid normal accessor"
                );
            }
            let colors = reader
                .read_colors(0)
                .map(|c| c.into_rgba_f32().collect::<Vec<_>>());
            if let Some(c) = &colors {
                ensure!(
                    c.len() == positions.len()
                        && c.iter()
                            .flatten()
                            .all(|v| v.is_finite() && (0.0..=1.0).contains(v)),
                    "Invalid color accessor"
                );
            }
            let flat = normals.is_none();
            let tangents = if !flat && normal_texture.is_some() {
                reader.read_tangents().map(|v| v.collect::<Vec<_>>())
            } else {
                None
            };
            let factor = pbr.base_color_factor();
            ensure!(
                factor
                    .iter()
                    .all(|v| v.is_finite() && (0.0..=1.0).contains(v)),
                "Invalid material color"
            );
            let vertices = positions
                .into_iter()
                .enumerate()
                .map(|(i, position)| {
                    let normal = normals
                        .as_ref()
                        .map(|n| Vec3::from(n[i]))
                        .unwrap_or(Vec3::Y)
                        .normalize_or(Vec3::Y)
                        .to_array();
                    let color = std::array::from_fn(|axis| {
                        factor[axis] * colors.as_ref().map_or(1.0, |c| c[i][axis])
                    });
                    Vertex {
                        position,
                        uv: uvs.as_ref().map_or([0.; 2], |uv| uv[i]),
                        map_uvs: std::array::from_fn(|map| {
                            map_uvs[map].as_ref().map_or([0.; 2], |uv| uv[i])
                        }),
                        normal,
                        normal_uv: normal_uvs.as_ref().map_or([0.; 2], |uv| uv[i]),
                        tangent: [1., 0., 0., 1.],
                        color,
                    }
                })
                .collect();
            let limit = 1_000_000usize.saturating_sub(runtime_vertices);
            let deltas = crate::model_morph::read(
                &primitive,
                &buffers,
                position.count(),
                targets,
                &mut morph_budget,
            )?;
            let (vertices, indices) = if targets == 0 && !skinned {
                crate::model_tangent::prepare(
                    vertices,
                    indices,
                    flat,
                    tangents,
                    normal_texture.is_some(),
                    limit,
                    &mut tangent_work,
                )?
            } else {
                let input = crate::model_morph::Input {
                    vertices,
                    indices,
                    flat,
                    tangents,
                    normal_mapped: normal_texture.is_some(),
                    targets: deltas,
                    skin: if skinned {
                        crate::model_skin::Influences::read(
                            &primitive,
                            &buffers,
                            position.count(),
                            &mut influence_budget,
                        )?
                    } else {
                        None
                    },
                };
                ensure!(
                    !skinned || input.skin.is_some(),
                    "Skinned primitive has no vertex influences"
                );
                let geometry = input.geometry(&vec![0.; targets], &[], limit, &mut tangent_work)?;
                inputs.push(input);
                geometry
            };
            runtime_vertices += vertices.len();
            parts.push(Primitive {
                normal_texture,
                normal_scale,
                maps,
                occlusion_strength,
                unlit: material.unlit(),
                metallic,
                roughness,
                emissive,
                alpha,
                double_sided: material.double_sided(),
                texture,
                vertices,
                indices,
            });
        }
        meshes.push(parts);
        morph.push(inputs);
    }
    fn visit(
        node: gltf::Node<'_>,
        parent: Mat4,
        depth: usize,
        worlds: &mut [Option<Mat4>],
        instances: &mut Vec<Instance>,
        skins: &[Arc<crate::model_skin::Skin>],
    ) -> Result<()> {
        ensure!(
            depth <= 128 && worlds[node.index()].is_none(),
            "Cyclic/reused node or excessive hierarchy depth"
        );
        ensure!(
            node.skin().is_none() || node.mesh().is_some(),
            "Skin requires a mesh"
        );
        let local = Mat4::from_cols_array_2d(&node.transform().matrix());
        ensure!(
            local.x_axis.w == 0.
                && local.y_axis.w == 0.
                && local.z_axis.w == 0.
                && local.w_axis.w == 1.,
            "Non-affine node matrix is not supported"
        );
        let world = parent * local;
        ensure!(world.is_finite(), "Invalid node transform");
        worlds[node.index()] = Some(world);
        if let Some(mesh) = node.mesh() {
            ensure!(instances.len() < 4096, "Instance budget exceeded");
            instances.push(Instance {
                node: node.index(),
                mesh: mesh.index(),
                world,
                weights: crate::model_morph::defaults(&node)?,
                skin: node.skin().map(|skin| Arc::clone(&skins[skin.index()])),
                palette: vec![],
                deformed: None,
            });
        }
        for child in node.children() {
            visit(child, world, depth + 1, worlds, instances, skins)?;
        }
        Ok(())
    }
    let mut instances = vec![];
    let mut worlds = vec![None; document.nodes().len()];
    if let Some(scene) = document
        .default_scene()
        .or_else(|| document.scenes().next())
    {
        for node in scene.nodes() {
            visit(node, Mat4::IDENTITY, 0, &mut worlds, &mut instances, &skins)?;
        }
    } else {
        let children = document
            .nodes()
            .flat_map(|n| n.children().map(|c| c.index()).collect::<Vec<_>>())
            .collect::<HashSet<_>>();
        for node in document.nodes().filter(|n| !children.contains(&n.index())) {
            visit(node, Mat4::IDENTITY, 0, &mut worlds, &mut instances, &skins)?;
        }
    }
    ensure!(
        !instances.is_empty(),
        "No visible mesh instances in the selected scene"
    );
    let mut bounds = [Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)];
    let mut draw_vertices = 0usize;
    let mut blend_triangles = 0usize;
    let mut morph_work = 0usize;
    let mut skin_work = 0usize;
    let mut palette_budget = 131_072usize;
    let mut tangent_work = 0usize;
    for instance in &mut instances {
        if let Some(skin) = &instance.skin {
            palette_budget = palette_budget
                .checked_sub(skin.joint_count())
                .context("Instanced joint palettes exceed budget")?;
        }
        instance.apply_node_pose(instance.world, |joint| worlds.get(joint).copied().flatten())?;
        for primitive in &meshes[instance.mesh] {
            if primitive.alpha == AlphaMode::Blend {
                blend_triangles = blend_triangles
                    .checked_add(primitive.indices.len() / 3)
                    .context("Blended work overflow")?;
                ensure!(
                    blend_triangles <= 200_000,
                    "Instanced blended work exceeds 200000 triangles"
                );
            }

            draw_vertices += primitive.vertices.len();
            ensure!(
                draw_vertices <= 4_000_000,
                "Instanced vertex work exceeds budget"
            );
        }
        for input in &morph[instance.mesh] {
            morph_work += input.vertices.len() * input.targets.len();
            ensure!(
                morph_work <= 8_000_000,
                "Instanced morph work exceeds budget"
            );
            if !instance.palette.is_empty() {
                let influences = input.skin.as_ref().context("Missing skin influences")?;
                influences.validate_joints(instance.palette.len())?;
                skin_work += influences.influence_rows();
                ensure!(skin_work <= 8_000_000, "Instanced skin work exceeds budget");
            }
        }
        instance.deform(&meshes, &morph, &mut tangent_work)?;
        for primitive in instance
            .geometry(&meshes)
            .context("Missing model geometry")?
        {
            for vertex in &primitive.vertices {
                let p = instance.world.transform_point3(Vec3::from(vertex.position));
                ensure!(
                    p.is_finite() && p.abs().max_element() <= 1e12,
                    "Transformed vertex exceeds supported range"
                );
                bounds[0] = bounds[0].min(p);
                bounds[1] = bounds[1].max(p);
            }
        }
    }
    ensure!(
        bounds[0].is_finite() && bounds[1].is_finite(),
        "No visible triangle geometry"
    );
    let images = textures.images;
    let textures = textures.textures;
    Ok(Model {
        animations,
        meshes,
        instances,
        bounds,
        document,
        buffers,
        images,
        textures,
        texture_quality: Default::default(),
        morph,
    })
}
#[cfg(test)]
#[path = "model_skin_tests.rs"]
mod skin_tests;
#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::json;
    pub fn fixture() -> (serde_json::Value, Vec<u8>) {
        let mut bytes = vec![];
        for p in [[-1f32, -1., 0.], [1., -1., 0.], [0., 1., 0.]] {
            for x in p {
                bytes.extend(x.to_le_bytes());
            }
        }
        for i in [0u16, 1, 2] {
            bytes.extend(i.to_le_bytes());
        }
        let value = json!({"asset":{"version":"2.0"},"buffers":[{"byteLength":bytes.len()}],"bufferViews":[{"buffer":0,"byteOffset":0,"byteLength":36},{"buffer":0,"byteOffset":36,"byteLength":6}],"accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[-1,-1,0],"max":[1,1,0]},{"bufferView":1,"componentType":5123,"count":3,"type":"SCALAR"}],"meshes":[{"primitives":[{"attributes":{"POSITION":0},"indices":1}]}],"nodes":[{"translation":[2,0,0],"children":[1]},{"mesh":0,"translation":[0,3,0]},{"mesh":0,"translation":[-2,0,0]}],"scenes":[{"nodes":[0,2]}],"scene":0});
        (value, bytes)
    }
    pub fn glb(mut json: serde_json::Value, mut bin: Vec<u8>) -> Vec<u8> {
        json["buffers"][0].as_object_mut().unwrap().remove("uri");
        let mut json = serde_json::to_vec(&json).unwrap();
        while !json.len().is_multiple_of(4) {
            json.push(b' ');
        }
        while !bin.len().is_multiple_of(4) {
            bin.push(0);
        }
        let mut out = vec![];
        for x in [
            0x46546c67u32,
            2,
            (12 + 8 + json.len() + 8 + bin.len()) as u32,
            json.len() as u32,
            0x4e4f534a,
        ] {
            out.extend(x.to_le_bytes());
        }
        out.extend(json);
        out.extend((bin.len() as u32).to_le_bytes());
        out.extend(0x004e4942u32.to_le_bytes());
        out.extend(bin);
        out
    }
    #[test]
    fn cutout_mode_cutoff_and_alpha_survive_portable_packing() {
        let (mut json, bytes) = fixture();
        json["materials"] =
            json!([{"alphaMode":"MASK","pbrMetallicRoughness":{"baseColorFactor":[1,1,1,0.5]}}]);
        json["meshes"][0]["primitives"][0]["material"] = json!(0);
        let model = load_bytes(&glb(json.clone(), bytes.clone()), None).unwrap();
        assert_eq!(model.meshes[0][0].alpha, AlphaMode::Mask { cutoff: 0.5 });
        assert_eq!(model.meshes[0][0].vertices[0].color[3], 0.5);
        let loaded = load_bytes(&pack(&model).unwrap(), None).unwrap();
        assert_eq!(model.meshes, loaded.meshes);
        for cutoff in [0., 0.7, 1.1] {
            json["materials"][0]["alphaCutoff"] = json!(cutoff);
            assert_eq!(
                load_bytes(&glb(json.clone(), bytes.clone()), None)
                    .unwrap()
                    .meshes[0][0]
                    .alpha,
                AlphaMode::Mask { cutoff }
            );
        }
        json["materials"][0]["alphaCutoff"] = json!(-0.1);
        assert!(load_bytes(&glb(json.clone(), bytes.clone()), None).is_err());
        json["materials"][0]["alphaCutoff"] = json!(0.5);
        json["materials"][0]["alphaMode"] = json!("BLEND");
        assert_eq!(
            load_bytes(&glb(json, bytes), None).unwrap().meshes[0][0].alpha,
            AlphaMode::Blend
        );
    }
    #[test]
    fn blended_instance_budget_and_portable_alpha_are_preserved() {
        let (mut json, mut bytes) = fixture();
        json["materials"] =
            json!([{"alphaMode":"BLEND","pbrMetallicRoughness":{"baseColorFactor":[1,1,1,0.25]}}]);
        json["meshes"][0]["primitives"][0]["material"] = json!(0);
        let model = load_bytes(&glb(json.clone(), bytes.clone()), None).unwrap();
        assert_eq!(model.meshes[0][0].alpha, AlphaMode::Blend);
        assert_eq!(model.meshes[0][0].vertices[0].color[3], 0.25);
        assert_eq!(
            model.meshes,
            load_bytes(&pack(&model).unwrap(), None).unwrap().meshes
        );
        // Two scene instances share one mesh. Count rendered triangles, not source triangles.
        bytes.truncate(36);
        for _ in 0..100_001 {
            for index in [0u16, 1, 2] {
                bytes.extend(index.to_le_bytes());
            }
        }
        json["buffers"][0]["byteLength"] = json!(bytes.len());
        json["bufferViews"][1]["byteLength"] = json!(100_001 * 6);
        json["accessors"][1]["count"] = json!(100_001 * 3);
        let error = load_bytes(&glb(json.clone(), bytes.clone()), None)
            .err()
            .unwrap();
        assert!(error.to_string().contains("200000 triangles"), "{error:#}");
        bytes.truncate(bytes.len() - 6);
        json["buffers"][0]["byteLength"] = json!(bytes.len());
        json["bufferViews"][1]["byteLength"] = json!(100_000 * 6);
        json["accessors"][1]["count"] = json!(100_000 * 3);
        assert!(load_bytes(&glb(json, bytes), None).is_ok());
    }
    #[test]
    fn cutout_effective_alpha_includes_loaded_vertex_color_and_factor() {
        let (mut json, mut bytes) = fixture();
        while !bytes.len().is_multiple_of(4) {
            bytes.push(0);
        }
        let offset = bytes.len();
        for _ in 0..3 {
            for value in [1f32, 1., 1., 0.25] {
                bytes.extend(value.to_le_bytes());
            }
        }
        json["buffers"][0]["byteLength"] = json!(bytes.len());
        json["bufferViews"]
            .as_array_mut()
            .unwrap()
            .push(json!({"buffer":0,"byteOffset":offset,"byteLength":48}));
        json["accessors"]
            .as_array_mut()
            .unwrap()
            .push(json!({"bufferView":2,"componentType":5126,"count":3,"type":"VEC4"}));
        json["meshes"][0]["primitives"][0]["attributes"]["COLOR_0"] = json!(2);
        json["meshes"][0]["primitives"][0]["material"] = json!(0);
        json["materials"] =
            json!([{"alphaMode":"MASK","pbrMetallicRoughness":{"baseColorFactor":[1,1,1,0.5]}}]);
        let model = load_bytes(&glb(json.clone(), bytes.clone()), None).unwrap();
        assert_eq!(model.meshes[0][0].vertices[0].color, [1., 1., 1., 0.125]);
        assert_eq!(
            model.meshes,
            load_bytes(&pack(&model).unwrap(), None).unwrap().meshes
        );
        json["materials"][0]["alphaCutoff"] = json!(1e39);
        assert!(load_bytes(&glb(json, bytes), None).is_err());
    }
    #[test]
    fn missing_normals_create_flat_faces_instead_of_smoothing_shared_vertices() {
        let (mut json, _) = fixture();
        let mut bytes = Vec::new();
        for p in [[0f32, 0., 0.], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]] {
            for value in p {
                bytes.extend(value.to_le_bytes());
            }
        }
        for i in [0u16, 1, 2, 0, 3, 1] {
            bytes.extend(i.to_le_bytes());
        }
        json["buffers"][0]["byteLength"] = json!(bytes.len());
        json["bufferViews"][0]["byteLength"] = json!(48);
        json["bufferViews"][1]["byteOffset"] = json!(48);
        json["bufferViews"][1]["byteLength"] = json!(12);
        json["accessors"][0]["count"] = json!(4);
        json["accessors"][0]["min"] = json!([0, 0, 0]);
        json["accessors"][0]["max"] = json!([1, 1, 1]);
        json["accessors"][1]["count"] = json!(6);
        let model = load_bytes(&glb(json, bytes), None).unwrap();
        let part = &model.meshes[0][0];
        assert_eq!(part.vertices.len(), 6);
        for (face, normal) in [[0., 0., 1.], [0., 1., 0.]].into_iter().enumerate() {
            for index in &part.indices[face * 3..face * 3 + 3] {
                assert_eq!(part.vertices[*index as usize].normal, normal);
            }
        }
        assert_eq!(
            model.meshes,
            load_bytes(&pack(&model).unwrap(), None).unwrap().meshes
        );
    }
    #[test]
    fn material_factors_defaults_values_and_portable_pack_are_preserved() {
        let (mut json, bytes) = fixture();
        let model = load_bytes(&glb(json.clone(), bytes.clone()), None).unwrap();
        assert_eq!(model.meshes[0][0].metallic, 1.);
        assert_eq!(model.meshes[0][0].roughness, 1.);
        assert_eq!(model.meshes[0][0].emissive, [0.; 3]);
        json["materials"] = json!([{"pbrMetallicRoughness":{"metallicFactor":0.25,"roughnessFactor":0.6},"emissiveFactor":[0.1,0.2,0.3]}]);
        json["meshes"][0]["primitives"][0]["material"] = json!(0);
        let model = load_bytes(&glb(json.clone(), bytes.clone()), None).unwrap();
        assert_eq!(model.meshes[0][0].metallic, 0.25);
        assert_eq!(model.meshes[0][0].roughness, 0.6);
        assert_eq!(model.meshes[0][0].emissive, [0.1, 0.2, 0.3]);
        assert_eq!(
            model.meshes,
            load_bytes(&pack(&model).unwrap(), None).unwrap().meshes
        );
        for field in ["metallicFactor", "roughnessFactor"] {
            for bad in [-0.1, 1.1, 1e100] {
                let mut bad_json = json.clone();
                bad_json["materials"][0]["pbrMetallicRoughness"][field] = json!(bad);
                assert!(load_bytes(&glb(bad_json, bytes.clone()), None).is_err());
            }
        }
        for bad in [-0.1, 1.1, 1e100] {
            let mut bad_json = json.clone();
            bad_json["materials"][0]["emissiveFactor"] = json!([bad, 0, 0]);
            assert!(load_bytes(&glb(bad_json, bytes.clone()), None).is_err());
        }
    }
    #[test]
    fn unlit_material_flags_survive_portable_packing() {
        let (mut json, bytes) = fixture();
        json["materials"] = json!([{"extensions":{"KHR_materials_unlit":{}}}]);
        json["extensionsUsed"] = json!(["KHR_materials_unlit"]);
        json["extensionsRequired"] = json!(["KHR_materials_unlit"]);
        json["meshes"][0]["primitives"][0]["material"] = json!(0);
        let model = load_bytes(&glb(json.clone(), bytes.clone()), None).unwrap();
        assert!(model.meshes[0][0].unlit);
        assert_eq!(
            model.meshes,
            load_bytes(&pack(&model).unwrap(), None).unwrap().meshes
        );
        json["materials"][0]["extensions"]["KHR_materials_unlit"] = json!(null);
        assert!(load_bytes(&glb(json, bytes), None).is_err());
    }
    #[test]
    fn material_face_flags_survive_packing_and_projective_nodes_are_rejected() {
        let (mut json, bytes) = fixture();
        json["materials"] = json!([{"doubleSided":true}]);
        json["meshes"][0]["primitives"][0]["material"] = json!(0);
        let model = load_bytes(&glb(json.clone(), bytes.clone()), None).unwrap();
        assert!(model.meshes[0][0].double_sided);
        let packed = load_bytes(&pack(&model).unwrap(), None).unwrap();
        assert_eq!(model.meshes, packed.meshes);
        json["materials"][0]["doubleSided"] = json!(false);
        assert!(
            !load_bytes(&glb(json.clone(), bytes.clone()), None)
                .unwrap()
                .meshes[0][0]
                .double_sided
        );
        json["nodes"] = json!([{"mesh":0,"matrix":[1,0,0,0.1,0,1,0,0,0,0,1,0,0,0,0,1]}]);
        json["scenes"][0]["nodes"] = json!([0]);
        assert!(load_bytes(&glb(json.clone(), bytes.clone()), None).is_err());
        json["nodes"][0]["matrix"][3] = json!(0.0000001);
        assert!(load_bytes(&glb(json, bytes), None).is_err());
    }
    #[test]
    fn used_material_map_missing_image_is_rejected() {
        let (mut json, mut bytes) = fixture();
        bytes.resize(44, 0);
        for value in [0f32, 0., 1., 0., 0.5, 1.] {
            bytes.extend(value.to_le_bytes());
        }
        json["buffers"][0]["byteLength"] = json!(bytes.len());
        json["bufferViews"]
            .as_array_mut()
            .unwrap()
            .push(json!({"buffer":0,"byteOffset":44,"byteLength":24}));
        json["accessors"]
            .as_array_mut()
            .unwrap()
            .push(json!({"bufferView":2,"componentType":5126,"count":3,"type":"VEC2"}));
        json["meshes"][0]["primitives"][0]["attributes"]["TEXCOORD_0"] = json!(2);
        json["images"] = json!([{"uri":"pixels.png"}]);
        json["textures"] = json!([{"source":0}]);
        json["materials"] = json!([{"occlusionTexture":{"index":0}}]);
        json["meshes"][0]["primitives"][0]["material"] = json!(0);
        assert!(load_bytes(&glb(json, bytes), None).is_err());
    }

    #[test]
    fn canonical_glb_consolidates_buffers_and_prunes_unused_texture_resources() {
        let (mut json, bytes) = fixture();
        json["buffers"] = json!([{"byteLength":36,"uri":format!("data:application/octet-stream;base64,{}",base64::engine::general_purpose::STANDARD.encode(&bytes[..36]))},{"byteLength":6,"uri":format!("data:application/octet-stream;base64,{}",base64::engine::general_purpose::STANDARD.encode(&bytes[36..]))}]);
        json["bufferViews"][1]["buffer"] = json!(1);
        json["bufferViews"][1]["byteOffset"] = json!(0);
        json["images"] = json!([{"uri":"unused.png"}]);
        json["textures"] = json!([{"source":0}]);
        json["materials"] = json!([{"pbrMetallicRoughness":{"baseColorTexture":{"index":0}}},{"pbrMetallicRoughness":{"baseColorFactor":[0.2,0.4,0.6,1]}}]);
        json["meshes"][0]["primitives"][0]["material"] = json!(1);
        let original = load_bytes(&serde_json::to_vec(&json).unwrap(), None).unwrap();
        let bytes = pack(&original).unwrap();
        let loaded = load_bytes(&bytes, None).unwrap();
        assert_eq!(loaded.document.buffers().len(), 1);
        assert_eq!(loaded.document.materials().len(), 1);
        assert_eq!(loaded.document.images().len(), 0);
        assert_eq!(original.meshes, loaded.meshes);
        assert_eq!(original.instances, loaded.instances);
        assert_eq!(original.bounds, loaded.bounds);
    }

    #[test]
    fn portable_asset_reloads_after_source_removal_and_checks_digest() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("omv-model-pack-{stamp}"));
        std::fs::create_dir_all(&root).unwrap();
        let (mut json, bytes) = fixture();
        json["buffers"][0]["uri"] = json!("mesh.bin");
        std::fs::write(root.join("mesh.bin"), &bytes).unwrap();
        let path = root.join("scene.gltf");
        std::fs::write(&path, serde_json::to_vec(&json).unwrap()).unwrap();
        let (asset, original) = Asset::import(&path).unwrap();
        assert!(std::sync::Arc::ptr_eq(&asset.glb, &asset.clone().glb));
        let encoded = serde_json::to_string(&asset).unwrap();
        std::fs::remove_dir_all(&root).unwrap();
        let mut asset: Asset = serde_json::from_str(&encoded).unwrap();
        let loaded = asset.load().unwrap();
        assert_eq!(asset.name, "scene.gltf");
        assert_eq!(original.bounds, loaded.bounds);
        assert_eq!(original.meshes[0][0].indices, loaded.meshes[0][0].indices);
        assert_eq!(original.instances[0].world, loaded.instances[0].world);
        assert!(
            loaded
                .document
                .buffers()
                .all(|b| matches!(b.source(), gltf::buffer::Source::Bin))
        );
        asset.digest = "0".repeat(64);
        assert!(asset.load().is_err());
        asset.glb = String::from("bad model").into();
        assert!(asset.load().is_err());
    }

    #[test]
    fn resources_are_bounded_to_the_asset_directory() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let temp = std::env::temp_dir().join(format!("omv-model-resources-{stamp}"));
        let root = temp.join("asset");
        std::fs::create_dir_all(&root).unwrap();
        let (mut json, bytes) = fixture();
        std::fs::write(root.join("mesh data.bin"), &bytes).unwrap();
        std::fs::write(temp.join("outside.bin"), &bytes).unwrap();
        json["buffers"][0]["uri"] = json!("mesh%20data.bin");
        assert!(load_bytes(&serde_json::to_vec(&json).unwrap(), Some(&root)).is_ok());
        for uri in [
            "../outside.bin",
            "%2e%2e/outside.bin",
            "https://example.invalid/mesh.bin",
            "/outside.bin",
            "C:%5cmesh.bin",
            "missing.bin",
            "broken%zz.bin",
        ] {
            json["buffers"][0]["uri"] = json!(uri);
            assert!(
                load_bytes(&serde_json::to_vec(&json).unwrap(), Some(&root)).is_err(),
                "{uri}"
            );
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(temp.join("outside.bin"), root.join("link.bin")).unwrap();
            json["buffers"][0]["uri"] = json!("link.bin");
            assert!(load_bytes(&serde_json::to_vec(&json).unwrap(), Some(&root)).is_err());
        }
        std::fs::remove_dir_all(temp).unwrap();
    }
    #[test]
    fn malformed_ranges_cycles_and_nonfinite_geometry_are_rejected() {
        let (original, bytes) = fixture();
        let mut short = original.clone();
        short["buffers"][0]["byteLength"] = json!(40);
        assert!(load_bytes(&glb(short, bytes.clone()), None).is_err());
        let mut json = original.clone();
        json["nodes"][1]["children"] = json!([0]);
        assert!(load_bytes(&glb(json, bytes.clone()), None).is_err());
        let mut json = original.clone();
        json["accessors"][0]["count"] = json!(u32::MAX);
        assert!(load_bytes(&glb(json, bytes.clone()), None).is_err());
        let mut json = original.clone();
        json["accessors"][0]["byteOffset"] = json!(16);
        assert!(load_bytes(&glb(json, bytes.clone()), None).is_err());
        let mut nan = bytes.clone();
        nan[..4].copy_from_slice(&f32::NAN.to_le_bytes());
        assert!(load_bytes(&glb(original.clone(), nan), None).is_err());
        let mut json = original;
        json["nodes"][0]["scale"] = json!([0, 1, 1]);
        assert!(load_bytes(&glb(json, bytes), None).is_err());
    }

    #[test]
    fn glb_preserves_indexed_mesh_and_separate_world_instances() {
        let (json, bin) = fixture();
        let model = load_bytes(&glb(json, bin), None).unwrap();
        assert_eq!(model.meshes.len(), 1);
        assert_eq!(model.meshes[0][0].indices, vec![0, 1, 2]);
        assert_eq!(model.instances.len(), 2);
        assert_eq!(
            model.instances[0].world.transform_point3(glam::Vec3::ZERO),
            glam::vec3(2., 3., 0.)
        );
        assert_eq!(
            model.instances[1].world.transform_point3(glam::Vec3::ZERO),
            glam::vec3(-2., 0., 0.)
        );
    }
    #[test]
    fn embedded_json_rejects_indices_and_truncated_buffers() {
        let (mut json, mut bin) = fixture();
        json["buffers"][0]["uri"] = json!(format!(
            "data:application/octet-stream;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(&bin)
        ));
        assert!(load_bytes(&serde_json::to_vec(&json).unwrap(), None).is_ok());
        bin[36..38].copy_from_slice(&99u16.to_le_bytes());
        assert!(load_bytes(&glb(json.clone(), bin.clone()), None).is_err());
        bin.truncate(20);
        assert!(load_bytes(&glb(json, bin), None).is_err());
    }
}
