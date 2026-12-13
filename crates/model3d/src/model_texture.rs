//! Validated used PNG/JPEG images and glTF sampler metadata.
use anyhow::{Context, Result, ensure};
use std::{collections::BTreeMap, path::Path, sync::Arc};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Quality {
    #[default]
    Full,
    Balanced,
    Light,
}

impl Quality {
    pub fn is_full(&self) -> bool {
        *self == Self::Full
    }

    pub fn extent(self, size: [u32; 2]) -> [u32; 2] {
        let limit = match self {
            Self::Full => return size,
            Self::Balanced => 2048,
            Self::Light => 1024,
        };
        let long = size[0].max(size[1]);
        if long <= limit {
            return size;
        }
        size.map(|axis| {
            ((u64::from(axis) * u64::from(limit) + u64::from(long / 2)) / u64::from(long)).max(1)
                as u32
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    pub encoded: Arc<[u8]>,
    pub rgba: Arc<[u8]>,
    pub size: [u32; 2],
    pub mime: &'static str,
}
impl Image {
    /// Storage for the complete RGBA8 mip chain, including narrow and non-power-of-two images.
    pub fn mip_bytes(&self) -> usize {
        self.mip_bytes_for(Quality::Full)
    }

    pub(crate) fn mip_bytes_for(&self, quality: Quality) -> usize {
        let [mut width, mut height] = quality.extent(self.size);
        let mut bytes = 0usize;
        loop {
            bytes = bytes.saturating_add(
                (width as usize)
                    .saturating_mul(height as usize)
                    .saturating_mul(4),
            );
            if width <= 1 && height <= 1 {
                return bytes;
            }
            width = (width / 2).max(1);
            height = (height / 2).max(1);
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct Texture {
    pub image: usize,
    pub wrap_s: gltf::texture::WrappingMode,
    pub wrap_t: gltf::texture::WrappingMode,
    pub mag: gltf::texture::MagFilter,
    pub min: gltf::texture::MinFilter,
}
#[derive(Clone, Copy, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct Coordinates {
    tex_coord: Option<u32>,
    offset: [f32; 2],
    scale: [f32; 2],
    rotation: f32,
}
impl Default for Coordinates {
    fn default() -> Self {
        Self {
            tex_coord: None,
            offset: [0.; 2],
            scale: [1.; 2],
            rotation: 0.,
        }
    }
}
impl Coordinates {
    pub fn info(info: &gltf::texture::Info<'_>) -> Result<Self> {
        ensure!(
            info.extensions().is_none_or(|e| e.is_empty()),
            "Unsupported texture coordinate extension"
        );
        let mut value = Self {
            tex_coord: Some(info.tex_coord()),
            ..Default::default()
        };
        if let Some(transform) = info.texture_transform() {
            value = Self {
                tex_coord: Some(transform.tex_coord().unwrap_or(info.tex_coord())),
                offset: transform.offset(),
                scale: transform.scale(),
                rotation: transform.rotation(),
            };
        }
        Ok(value)
    }
    pub fn normal(info: &gltf::material::NormalTexture<'_>) -> Result<Self> {
        ensure!(
            info.extensions()
                .is_none_or(|e| e.keys().all(|k| k == "KHR_texture_transform")),
            "Unsupported normal texture extension"
        );
        let mut value = if let Some(transform) = info.extension_value("KHR_texture_transform") {
            serde_json::from_value(transform.clone()).context("Invalid normal UV transform")?
        } else {
            Self::default()
        };
        value.tex_coord = Some(value.tex_coord.unwrap_or(info.tex_coord()));
        Ok(value)
    }
    pub fn occlusion(info: &gltf::material::OcclusionTexture<'_>) -> Result<Self> {
        ensure!(
            info.extensions()
                .is_none_or(|e| e.keys().all(|k| k == "KHR_texture_transform")),
            "Unsupported occlusion texture extension"
        );
        let mut value = if let Some(transform) = info.extension_value("KHR_texture_transform") {
            serde_json::from_value(transform.clone()).context("Invalid occlusion UV transform")?
        } else {
            Self::default()
        };
        value.tex_coord = Some(value.tex_coord.unwrap_or(info.tex_coord()));
        Ok(value)
    }
    pub fn set(self) -> u32 {
        self.tex_coord.unwrap_or(0)
    }
    pub fn apply(self, mut uv: Vec<[f32; 2]>, count: usize) -> Result<Vec<[f32; 2]>> {
        ensure!(
            self.offset
                .iter()
                .chain(&self.scale)
                .chain(std::iter::once(&self.rotation))
                .all(|v| v.is_finite()),
            "Invalid texture transform"
        );
        ensure!(
            uv.len() == count && uv.iter().flatten().all(|v| v.is_finite()),
            "Invalid texture coordinates"
        );
        if self.offset == [0.; 2] && self.scale == [1.; 2] && self.rotation == 0. {
            return Ok(uv);
        }
        let (sin, cos) = (self.rotation as f64).sin_cos();
        for point in &mut uv {
            let x = point[0] as f64 * self.scale[0] as f64;
            let y = point[1] as f64 * self.scale[1] as f64;
            *point = [
                (self.offset[0] as f64 + cos * x - sin * y) as f32,
                (self.offset[1] as f64 + sin * x + cos * y) as f32,
            ];
            ensure!(
                point.iter().all(|v| v.is_finite()),
                "Nonfinite transformed texture coordinates"
            );
        }
        Ok(uv)
    }
}
pub(crate) struct Loader<'a> {
    root: Option<&'a Path>,
    buffers: &'a [Vec<u8>],
    bytes: usize,
    pixels: u64,
    pub images: BTreeMap<usize, Image>,
    pub textures: BTreeMap<usize, Texture>,
}
impl<'a> Loader<'a> {
    pub fn new(root: Option<&'a Path>, buffers: &'a [Vec<u8>], bytes: usize) -> Self {
        Self {
            root,
            buffers,
            bytes,
            pixels: 0,
            images: BTreeMap::new(),
            textures: BTreeMap::new(),
        }
    }
    pub fn load(&mut self, texture: gltf::Texture<'_>) -> Result<usize> {
        let index = texture.index();
        if self.textures.contains_key(&index) {
            return Ok(index);
        }
        ensure!(self.textures.len() < 64, "Model exceeds 64 used textures");
        ensure!(
            texture.extensions().is_none_or(|e| e.is_empty()),
            "Texture extensions are not yet supported"
        );
        let source = texture.source();
        let image_index = source.index();
        if !self.images.contains_key(&image_index) {
            ensure!(self.images.len() < 32, "Model exceeds 32 used images");
            ensure!(
                source.extensions().is_none_or(|e| e.is_empty()),
                "Image extensions are not yet supported"
            );
            let (encoded, mime) = match source.source() {
                gltf::image::Source::View { view, mime_type } => {
                    let bytes = self
                        .buffers
                        .get(view.buffer().index())
                        .and_then(|b| b.get(view.offset()..view.offset() + view.length()))
                        .context("Invalid image view")?;
                    (bytes.to_vec(), Some(mime_type))
                }
                gltf::image::Source::Uri { uri, mime_type } => {
                    let mime = if uri.starts_with("data:") {
                        Some(
                            uri.strip_prefix("data:")
                                .unwrap()
                                .split([';', ','])
                                .next()
                                .unwrap(),
                        )
                    } else {
                        mime_type
                    };
                    ensure!(
                        mime_type
                            .is_none_or(|declared| mime.is_none_or(|header| declared == header)),
                        "Declared image MIME differs from data URI"
                    );
                    (crate::model_asset::resource(uri, self.root)?, mime)
                }
            };
            self.bytes = self
                .bytes
                .checked_add(encoded.len())
                .context("Texture bytes overflow")?;
            ensure!(
                encoded.len() <= 64 * 1024 * 1024 && self.bytes <= 128 * 1024 * 1024,
                "Model image resources exceed byte budget"
            );
            let format = image::guess_format(&encoded).context("Unrecognized model image")?;
            let expected = match format {
                image::ImageFormat::Png => "image/png",
                image::ImageFormat::Jpeg => "image/jpeg",
                _ => anyhow::bail!("Only PNG/JPEG model images are supported"),
            };
            ensure!(
                mime.is_none_or(|value| value == expected),
                "Model image MIME does not match its data"
            );
            let reader = image::ImageReader::with_format(std::io::Cursor::new(&encoded), format);
            let (width, height) = reader
                .into_dimensions()
                .context("Read model image dimensions")?;
            ensure!(
                width > 0 && height > 0 && width <= 4096 && height <= 4096,
                "Model image dimensions exceed 4096"
            );
            self.pixels = self
                .pixels
                .checked_add(width as u64 * height as u64)
                .context("Texture pixel overflow")?;
            ensure!(
                self.pixels <= 16 * 1024 * 1024,
                "Model images exceed 16 megapixels"
            );
            let mut limits = image::Limits::default();
            limits.max_image_width = Some(4096);
            limits.max_image_height = Some(4096);
            limits.max_alloc = Some(64 * 1024 * 1024);
            let mut reader =
                image::ImageReader::with_format(std::io::Cursor::new(&encoded), format);
            reader.limits(limits);
            let rgba = reader
                .decode()
                .context("Decode model image")?
                .into_rgba8()
                .into_raw();
            self.images.insert(
                image_index,
                Image {
                    encoded: encoded.into(),
                    rgba: rgba.into(),
                    size: [width, height],
                    mime: expected,
                },
            );
        }
        let sampler = texture.sampler();
        ensure!(
            sampler.extensions().is_none_or(|e| e.is_empty()),
            "Sampler extensions are not yet supported"
        );
        self.textures.insert(
            index,
            Texture {
                image: image_index,
                wrap_s: sampler.wrap_s(),
                wrap_t: sampler.wrap_t(),
                mag: sampler
                    .mag_filter()
                    .unwrap_or(gltf::texture::MagFilter::Linear),
                min: sampler
                    .min_filter()
                    .unwrap_or(gltf::texture::MinFilter::LinearMipmapLinear),
            },
        );
        Ok(index)
    }
}
/// Typed optional fields erase JSON null; reject malformed transform objects before parsing.
pub(crate) fn validate_transform_json(bytes: &[u8]) -> Result<()> {
    let glb;
    let json = if bytes.starts_with(b"glTF") {
        glb = gltf::binary::Glb::from_slice(bytes).context("Invalid GLB")?;
        glb.json.as_ref()
    } else {
        bytes
    };
    let value: serde_json::Value = serde_json::from_slice(json).context("Invalid model JSON")?;
    if let Some(materials) = value.get("materials").and_then(serde_json::Value::as_array) {
        for material in materials {
            if let Some(unlit) = material.pointer("/extensions/KHR_materials_unlit") {
                ensure!(
                    unlit.is_object(),
                    "Unlit material extension must be an object"
                );
            }
            for path in [
                "/pbrMetallicRoughness/baseColorTexture",
                "/pbrMetallicRoughness/metallicRoughnessTexture",
                "/occlusionTexture",
                "/emissiveTexture",
                "/normalTexture",
            ] {
                if let Some(transform) =
                    material.pointer(&format!("{path}/extensions/KHR_texture_transform"))
                {
                    ensure!(transform.is_object(), "Texture transform must be an object");
                    if let Some(set) = transform.get("texCoord") {
                        ensure!(
                            set.as_u64().is_some_and(|n| n <= u32::MAX as u64),
                            "Texture transform texCoord must be an unsigned integer"
                        );
                    }
                }
            }
        }
    }
    Ok(())
}
/// Retain used resources and embed external/data images while preserving existing BIN image views.
pub(crate) fn pack_resources(
    json: &mut serde_json::Value,
    binary: &mut Vec<u8>,
    model: &crate::model_asset::Model,
) -> Result<()> {
    use serde_json::{Value, json};
    let rows = |key: &str| {
        json.get(key)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    };
    let old_images = rows("images");
    let old_textures = rows("textures");
    let old_samplers = rows("samplers");
    let mut images = Vec::new();
    let mut image_remap = BTreeMap::new();
    for (&old, image) in &model.images {
        let mut row = old_images.get(old).context("Missing source image")?.clone();
        if row.get("bufferView").is_none() {
            ensure!(
                binary
                    .len()
                    .checked_add(image.encoded.len())
                    .is_some_and(|size| size <= 64 * 1024 * 1024),
                "Packed image exceeds model budget"
            );
            let offset = binary.len();
            binary.extend_from_slice(&image.encoded);
            while !binary.len().is_multiple_of(4) {
                binary.push(0);
            }
            let views = json
                .get_mut("bufferViews")
                .and_then(Value::as_array_mut)
                .context("Missing buffer views")?;
            row["bufferView"] = json!(views.len());
            views.push(json!({"buffer":0,"byteOffset":offset,"byteLength":image.encoded.len()}));
        }
        let object = row.as_object_mut().context("Image is not an object")?;
        object.remove("uri");
        object.insert("mimeType".into(), json!(image.mime));
        image_remap.insert(old, images.len());
        images.push(row);
    }
    let used_samplers = model
        .textures
        .keys()
        .filter_map(|index| {
            old_textures
                .get(*index)
                .and_then(|t| t.get("sampler"))
                .and_then(Value::as_u64)
                .map(|v| v as usize)
        })
        .collect::<std::collections::BTreeSet<_>>();
    let mut samplers = Vec::new();
    let mut sampler_remap = BTreeMap::new();
    for old in used_samplers {
        sampler_remap.insert(old, samplers.len());
        samplers.push(
            old_samplers
                .get(old)
                .context("Missing source sampler")?
                .clone(),
        );
    }
    let mut textures = Vec::new();
    let mut texture_remap = BTreeMap::new();
    for (&old, texture) in &model.textures {
        let mut row = old_textures
            .get(old)
            .context("Missing source texture")?
            .clone();
        row["source"] = json!(
            image_remap
                .get(&texture.image)
                .context("Missing image remap")?
        );
        if let Some(sampler) = row.get("sampler").and_then(Value::as_u64) {
            row["sampler"] = json!(
                sampler_remap
                    .get(&(sampler as usize))
                    .context("Missing sampler remap")?
            );
        }
        texture_remap.insert(old, textures.len());
        textures.push(row);
    }
    if let Some(materials) = json.get_mut("materials").and_then(Value::as_array_mut) {
        for material in materials {
            for path in [
                "/pbrMetallicRoughness/baseColorTexture",
                "/pbrMetallicRoughness/metallicRoughnessTexture",
                "/occlusionTexture",
                "/emissiveTexture",
                "/normalTexture",
            ] {
                if let Some(info) = material.pointer_mut(path) {
                    let old = info
                        .get("index")
                        .and_then(Value::as_u64)
                        .context("Missing texture index")? as usize;
                    info["index"] =
                        json!(texture_remap.get(&old).context("Missing texture remap")?);
                    // gltf-json serializes an absent override as null; the extension schema requires omission.
                    if let Some(transform) = info
                        .pointer_mut("/extensions/KHR_texture_transform")
                        .and_then(Value::as_object_mut)
                        && transform.get("texCoord").is_some_and(Value::is_null)
                    {
                        transform.remove("texCoord");
                    }
                }
            }
        }
    }
    let root = json
        .as_object_mut()
        .context("Model root is not an object")?;
    for (key, rows) in [
        ("images", images),
        ("textures", textures),
        ("samplers", samplers),
    ] {
        if rows.is_empty() {
            root.remove(key);
        } else {
            root.insert(key.into(), Value::Array(rows));
        }
    }
    Ok(())
}
#[cfg(test)]
pub(crate) fn fixture() -> (serde_json::Value, Vec<u8>) {
    use base64::Engine as _;
    let (mut json, mut bytes) = crate::model_asset::tests::fixture();
    while !bytes.len().is_multiple_of(4) {
        bytes.push(0);
    }
    let offset = bytes.len();
    for uv in [[0f32, 0.], [1., 0.], [0.5, 1.]] {
        for value in uv {
            bytes.extend(value.to_le_bytes());
        }
    }
    json["buffers"][0]["byteLength"] = serde_json::json!(bytes.len());
    json["bufferViews"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({"buffer":0,"byteOffset":offset,"byteLength":24}));
    json["accessors"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({"bufferView":2,"componentType":5126,"count":3,"type":"VEC2"}));
    json["meshes"][0]["primitives"][0]["attributes"]["TEXCOORD_0"] = serde_json::json!(2);
    json["meshes"][0]["primitives"][0]["material"] = serde_json::json!(0);
    let rgba = image::RgbaImage::from_raw(
        2,
        2,
        vec![
            255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 0, 255,
        ],
    )
    .unwrap();
    let mut png = std::io::Cursor::new(Vec::new());
    rgba.write_to(&mut png, image::ImageFormat::Png).unwrap();
    json["images"] = serde_json::json!([{"uri":format!("data:image/png;base64,{}",base64::engine::general_purpose::STANDARD.encode(png.into_inner()))}]);
    json["textures"] = serde_json::json!([{"source":0,"sampler":0}]);
    json["samplers"] =
        serde_json::json!([{"wrapS":33071,"wrapT":33648,"magFilter":9728,"minFilter":9987}]);
    json["materials"] =
        serde_json::json!([{"pbrMetallicRoughness":{"baseColorTexture":{"index":0}}}]);
    (json, bytes)
}
#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine as _;
    use serde_json::json;
    fn load(json: serde_json::Value, bytes: Vec<u8>) -> Result<crate::model_asset::Model> {
        crate::model_asset::load_bytes(&crate::model_asset::tests::glb(json, bytes), None)
    }
    #[test]
    fn normal_texture_uses_generated_tangents_and_retains_portable_metadata() {
        let (mut json, bytes) = super::fixture();
        json["materials"][0]["normalTexture"] = json!({"index":0,"scale":0.5});
        let model = load(json, bytes).unwrap();
        let part = &model.meshes[0][0];
        assert_eq!(part.normal_texture, Some(0));
        assert_eq!(part.normal_scale, 0.5);
        assert_eq!(part.vertices[1].normal_uv, [1., 0.]);
        for v in &part.vertices {
            assert!((v.tangent[0] - 1.).abs() < 1e-5);
            assert!(v.tangent[1].abs() < 1e-5);
            assert_eq!(v.tangent[3], 1.);
        }
        assert_eq!(
            model.meshes,
            crate::model_asset::load_bytes(&crate::model_asset::pack(&model).unwrap(), None)
                .unwrap()
                .meshes
        );
    }
    #[test]
    fn authored_normal_frames_uv_transforms_scales_and_invalid_values_are_handled() {
        let (mut json, mut bytes) = super::fixture();
        let n_view = json["bufferViews"].as_array().unwrap().len();
        let n_accessor = json["accessors"].as_array().unwrap().len();
        let offset = bytes.len();
        for _ in 0..3 {
            for v in [0f32, 0., 1.] {
                bytes.extend(v.to_le_bytes());
            }
        }
        json["bufferViews"]
            .as_array_mut()
            .unwrap()
            .push(json!({"buffer":0,"byteOffset":offset,"byteLength":36}));
        json["accessors"]
            .as_array_mut()
            .unwrap()
            .push(json!({"bufferView":n_view,"componentType":5126,"count":3,"type":"VEC3"}));
        json["meshes"][0]["primitives"][0]["attributes"]["NORMAL"] = json!(n_accessor);
        let t_view = n_view + 1;
        let t_accessor = n_accessor + 1;
        let t_offset = bytes.len();
        for _ in 0..3 {
            for v in [1f32, 0., 0., -1.] {
                bytes.extend(v.to_le_bytes());
            }
        }
        json["bufferViews"]
            .as_array_mut()
            .unwrap()
            .push(json!({"buffer":0,"byteOffset":t_offset,"byteLength":48}));
        json["accessors"]
            .as_array_mut()
            .unwrap()
            .push(json!({"bufferView":t_view,"componentType":5126,"count":3,"type":"VEC4"}));
        json["meshes"][0]["primitives"][0]["attributes"]["TANGENT"] = json!(t_accessor);
        json["buffers"][0]["byteLength"] = json!(bytes.len());
        json["meshes"][0]["primitives"][0]["attributes"]["TEXCOORD_1"] = json!(2);
        json["materials"][0]["normalTexture"] = json!({"index":0,"scale":-0.5,"extensions":{"KHR_texture_transform":{"texCoord":1,"offset":[1,0],"scale":[-1,1]}}});
        let model = load(json.clone(), bytes.clone()).unwrap();
        let part = &model.meshes[0][0];
        assert_eq!(part.normal_scale, -0.5);
        assert_eq!(part.vertices[1].normal_uv, [0., 0.]);
        assert!(part.vertices.iter().all(|v| v.tangent == [1., 0., 0., -1.]));
        assert_eq!(
            model.meshes,
            crate::model_asset::load_bytes(&crate::model_asset::pack(&model).unwrap(), None)
                .unwrap()
                .meshes
        );
        let mut bad = bytes.clone();
        bad[t_offset + 12..t_offset + 16].copy_from_slice(&0f32.to_le_bytes());
        assert!(load(json.clone(), bad).is_err());
        for scale in [0., -2., f32::MAX] {
            json["materials"][0]["normalTexture"]["scale"] = json!(scale);
            assert!(load(json.clone(), bytes.clone()).is_ok());
        }
        for bad in [
            json!(null),
            json!({"texCoord":null}),
            json!({"rotation":"bad"}),
            json!({"scale":[1e100,0]}),
        ] {
            let mut invalid = json.clone();
            invalid["materials"][0]["normalTexture"]["extensions"] =
                json!({"KHR_texture_transform":bad});
            assert!(load(invalid, bytes.clone()).is_err());
        }
        let mut invalid = json.clone();
        invalid["materials"][0]["normalTexture"]["extensions"] = json!({"UNKNOWN_normal_input":{}});
        assert!(load(invalid, bytes.clone()).is_err());
        let mut ignored = bytes;
        ignored[t_offset + 12..t_offset + 16].copy_from_slice(&0f32.to_le_bytes());
        json["meshes"][0]["primitives"][0]["attributes"]
            .as_object_mut()
            .unwrap()
            .remove("NORMAL");
        assert!(
            load(json, ignored).is_ok(),
            "authored tangents must be ignored when normals are absent"
        );
    }
    #[test]
    fn material_map_inputs_keep_independent_uvs_and_portable_resources() {
        let (mut json, bytes) = super::fixture();
        json["materials"][0]["pbrMetallicRoughness"]["metallicRoughnessTexture"] =
            json!({"index":0,"extensions":{"KHR_texture_transform":{"offset":[0.25,0.5]}}});
        json["materials"][0]["occlusionTexture"] = json!({"index":0,"strength":0.4,"extensions":{"KHR_texture_transform":{"scale":[0,0],"offset":[0.75,0.25]}}});
        json["materials"][0]["emissiveTexture"] = json!({"index":0,"extensions":{"KHR_texture_transform":{"scale":[-1,1],"offset":[1,0]}}});
        json["materials"][0]["emissiveFactor"] = json!([1, 1, 1]);
        let model = load(json, bytes).unwrap();
        let part = &model.meshes[0][0];
        assert_eq!(part.maps, [Some(0); 3]);
        assert_eq!(part.occlusion_strength, 0.4);
        assert_eq!(
            part.vertices[1].map_uvs,
            [[1.25, 0.5], [0.75, 0.25], [0., 0.]]
        );
        assert_eq!(model.images.len(), 1);
        assert_eq!(model.textures.len(), 1);
        let packed = crate::model_asset::pack(&model).unwrap();
        let loaded = crate::model_asset::load_bytes(&packed, None).unwrap();
        assert_eq!(model.meshes, loaded.meshes);
        assert_eq!(packed, crate::model_asset::pack(&loaded).unwrap());
    }
    #[test]
    fn additional_map_uvs_strengths_and_transform_metadata_are_validated() {
        for path in [
            "/pbrMetallicRoughness/metallicRoughnessTexture",
            "/occlusionTexture",
            "/emissiveTexture",
        ] {
            let (mut json, bytes) = super::fixture();
            if path.contains("metallicRoughness") {
                json["materials"][0]["pbrMetallicRoughness"]["metallicRoughnessTexture"] =
                    json!({"index":0,"texCoord":1});
            } else {
                json["materials"][0][path.trim_start_matches('/')] =
                    json!({"index":0,"texCoord":1});
            }
            assert!(load(json.clone(), bytes.clone()).is_err());
            json["meshes"][0]["primitives"][0]["attributes"]["TEXCOORD_1"] = json!(2);
            assert!(load(json.clone(), bytes.clone()).is_ok());
            for bad in [
                json!(null),
                json!({"texCoord":null}),
                json!({"scale":[1e100,1]}),
                json!({"rotation":"bad"}),
            ] {
                let mut variant = json.clone();
                variant["materials"][0].pointer_mut(path).unwrap()["extensions"] =
                    json!({"KHR_texture_transform":bad});
                assert!(
                    load(variant, bytes.clone()).is_err(),
                    "{path} accepted bad transform {bad}"
                );
            }
            let mut variant = json.clone();
            variant["materials"][0].pointer_mut(path).unwrap()["extensions"] =
                json!({"UNKNOWN_map_input":{}});
            assert!(load(variant, bytes.clone()).is_err());
        }
        let (mut json, bytes) = super::fixture();
        for strength in [-0.1, 1.1, 1e100] {
            json["materials"][0]["occlusionTexture"] = json!({"index":0,"strength":strength});
            assert!(load(json.clone(), bytes.clone()).is_err());
        }
        json["materials"][0]
            .as_object_mut()
            .unwrap()
            .remove("occlusionTexture");
        json["materials"][0]["normalTexture"] = json!({"index":0,"scale":1e100});
        assert!(load(json, bytes).is_err());
    }
    #[test]
    fn texture_transforms_select_uvs_apply_in_order_and_survive_packing() {
        let (mut json, bytes) = super::fixture();
        json["extensionsUsed"] = json!(["KHR_texture_transform"]);
        json["extensionsRequired"] = json!(["KHR_texture_transform"]);
        let attributes = &mut json["meshes"][0]["primitives"][0]["attributes"];
        let accessor = attributes
            .as_object_mut()
            .unwrap()
            .remove("TEXCOORD_0")
            .unwrap();
        attributes["TEXCOORD_1"] = accessor;
        json["materials"][0]["pbrMetallicRoughness"]["baseColorTexture"]["extensions"] = json!({"KHR_texture_transform":{"offset":[0.5,0.25],"scale":[2,3],"rotation":std::f64::consts::FRAC_PI_2,"texCoord":1}});
        let model = load(json, bytes).unwrap();
        let expected = [[0.5, 0.25], [0.5, 2.25], [-2.5, 1.25]];
        for (vertex, uv) in model.meshes[0][0].vertices.iter().zip(expected) {
            for axis in 0..2 {
                assert!(
                    (vertex.uv[axis] - uv[axis]).abs() < 1e-6,
                    "{:?} vs {uv:?}",
                    vertex.uv
                );
            }
        }
        let packed = crate::model_asset::pack(&model).unwrap();
        let loaded = crate::model_asset::load_bytes(&packed, None).unwrap();
        assert_eq!(loaded.meshes, model.meshes);
        assert_eq!(
            loaded.document.extensions_required().collect::<Vec<_>>(),
            vec!["KHR_texture_transform"]
        );
        assert_eq!(crate::model_asset::pack(&loaded).unwrap(), packed);
    }
    #[test]
    fn texture_transform_defaults_uv_selection_and_degenerate_scales() {
        let (mut json, bytes) = super::fixture();
        let original = load(json.clone(), bytes.clone()).unwrap();
        json["materials"][0]["pbrMetallicRoughness"]["baseColorTexture"]["extensions"] =
            json!({"KHR_texture_transform":{}});
        assert_eq!(
            load(json.clone(), bytes.clone()).unwrap().meshes,
            original.meshes
        );
        let info = &mut json["materials"][0]["pbrMetallicRoughness"]["baseColorTexture"];
        info["texCoord"] = json!(1);
        info["extensions"]["KHR_texture_transform"] =
            json!({"texCoord":0,"offset":[1,1],"scale":[-1,-1]});
        let mirrored = load(json.clone(), bytes.clone()).unwrap();
        assert_eq!(
            mirrored.meshes[0][0]
                .vertices
                .iter()
                .map(|v| v.uv)
                .collect::<Vec<_>>(),
            vec![[1., 1.], [0., 1.], [0.5, 0.]]
        );
        json["materials"][0]["pbrMetallicRoughness"]["baseColorTexture"]["extensions"]["KHR_texture_transform"] =
            json!({"texCoord":0,"scale":[0,0],"offset":[0.25,0.75]});
        assert!(
            load(json.clone(), bytes.clone()).unwrap().meshes[0][0]
                .vertices
                .iter()
                .all(|v| v.uv == [0.25, 0.75])
        );
        let attributes = &mut json["meshes"][0]["primitives"][0]["attributes"];
        let uv = attributes
            .as_object_mut()
            .unwrap()
            .remove("TEXCOORD_0")
            .unwrap();
        attributes["TEXCOORD_1"] = uv;
        json["materials"][0]["pbrMetallicRoughness"]["baseColorTexture"]["extensions"]["KHR_texture_transform"] =
            json!({"offset":[0.25,0.5]});
        assert_eq!(
            load(json, bytes).unwrap().meshes[0][0].vertices[1].uv,
            [1.25, 0.5]
        );
    }
    #[test]
    fn texture_transform_invalid_inputs_and_unsupported_extensions_fail() {
        let (mut json, mut bytes) = super::fixture();
        for bad in [
            json!({"offset":[0]}),
            json!({"scale":[1,2,3]}),
            json!({"rotation":"one"}),
            json!({"texCoord":-1}),
            json!({"texCoord":0.5}),
            json!({"texCoord":null}),
            json!({"texCoord":9}),
            json!({"scale":[1e100,1]}),
            json!({"rotation":1e100}),
            json!({"offset":[1e100,0]}),
            json!(null),
        ] {
            json["materials"][0]["pbrMetallicRoughness"]["baseColorTexture"]["extensions"] =
                json!({"KHR_texture_transform":bad});
            assert!(load(json.clone(), bytes.clone()).is_err(), "accepted {bad}");
        }
        json["materials"][0]["pbrMetallicRoughness"]["baseColorTexture"]["extensions"] =
            json!({"KHR_texture_transform":{"scale":[4,1]}});
        bytes[44..48].copy_from_slice(&f32::MAX.to_le_bytes());
        let error = load(json.clone(), bytes.clone()).err().unwrap();
        assert!(
            error.to_string().contains("Nonfinite transformed"),
            "{error:#}"
        );
        json["materials"][0]["pbrMetallicRoughness"]["baseColorTexture"]["extensions"] =
            json!({"KHR_texture_transform":{},"UNKNOWN_texture_input":{}});
        assert!(load(json.clone(), bytes.clone()).is_err());
        json["extensionsRequired"] = json!(["KHR_materials_transmission"]);
        assert!(load(json, bytes).is_err());
    }
    #[test]
    fn primitives_can_share_a_texture_with_independent_uv_transforms() {
        let (mut json, bytes) = super::fixture();
        let mut material = json["materials"][0].clone();
        material["pbrMetallicRoughness"]["baseColorTexture"]["extensions"] =
            json!({"KHR_texture_transform":{"offset":[0.25,0.5]}});
        json["materials"].as_array_mut().unwrap().push(material);
        let mut primitive = json["meshes"][0]["primitives"][0].clone();
        primitive["material"] = json!(1);
        json["meshes"][0]["primitives"]
            .as_array_mut()
            .unwrap()
            .push(primitive);
        let model = load(json, bytes).unwrap();
        assert_eq!(model.textures.len(), 1);
        assert_eq!(model.images.len(), 1);
        assert_eq!(model.meshes[0][0].vertices[1].uv, [1., 0.]);
        assert_eq!(model.meshes[0][1].vertices[1].uv, [1.25, 0.5]);
        assert_eq!(
            model.meshes,
            crate::model_asset::load_bytes(&crate::model_asset::pack(&model).unwrap(), None)
                .unwrap()
                .meshes
        );
    }
    #[test]
    fn image_mime_must_agree_with_both_data_uri_and_declared_type() {
        let (mut json, bytes) = super::fixture();
        json["images"][0]["mimeType"] = json!("image/jpeg");
        assert!(load(json, bytes).is_err());
    }
    #[test]
    fn uv_sets_jpeg_and_invalid_texture_inputs_are_explicit() {
        let (mut json, bytes) = super::fixture();
        let uv = json["meshes"][0]["primitives"][0]["attributes"]
            .as_object_mut()
            .unwrap()
            .remove("TEXCOORD_0")
            .unwrap();
        json["meshes"][0]["primitives"][0]["attributes"]["TEXCOORD_1"] = uv;
        json["materials"][0]["pbrMetallicRoughness"]["baseColorTexture"]["texCoord"] = json!(1);
        assert_eq!(
            load(json.clone(), bytes.clone()).unwrap().meshes[0][0].vertices[1].uv,
            [1., 0.]
        );
        json["meshes"][0]["primitives"][0]["attributes"]
            .as_object_mut()
            .unwrap()
            .remove("TEXCOORD_1");
        assert!(load(json, bytes.clone()).is_err());
        let (mut json, mut data) = super::fixture();
        data[44..48].copy_from_slice(&f32::NAN.to_le_bytes());
        assert!(load(json.clone(), data).is_err());
        json["materials"][0]["pbrMetallicRoughness"]["baseColorTexture"]["extensions"] =
            json!({"UNKNOWN_texture_transform":{"offset":[0.2,0.3]}});
        assert!(load(json, bytes.clone()).is_err());
        let (mut json, _) = super::fixture();
        let rgb = image::RgbImage::from_pixel(2, 2, image::Rgb([200, 40, 20]));
        let mut jpeg = std::io::Cursor::new(Vec::new());
        rgb.write_to(&mut jpeg, image::ImageFormat::Jpeg).unwrap();
        json["images"][0]["uri"] = json!(format!(
            "data:image/jpeg;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(jpeg.into_inner())
        ));
        let model = load(json, bytes).unwrap();
        assert_eq!(model.images[&0].mime, "image/jpeg");
        assert_eq!(model.images[&0].size, [2, 2]);
        assert!(model.images[&0].rgba[0] > 180);
    }
    #[test]
    fn local_images_pack_with_remapped_resources_and_no_source_directory() {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let root = std::env::temp_dir().join(format!(
            "omv-texture-pack-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&root).unwrap();
        let (mut json, bytes) = super::fixture();
        let uri = json["images"][0]["uri"].as_str().unwrap();
        let png = base64::engine::general_purpose::STANDARD
            .decode(uri.split_once(',').unwrap().1)
            .unwrap();
        std::fs::write(root.join("color map.png"), &png).unwrap();
        std::fs::write(root.join("mesh.bin"), bytes).unwrap();
        json["buffers"][0]["uri"] = json!("mesh.bin");
        json["images"][0]["uri"] = json!("color%20map.png");
        json["images"]
            .as_array_mut()
            .unwrap()
            .insert(0, json!({"uri":"unused-missing.png"}));
        json["textures"][0]["source"] = json!(1);
        json["textures"][0]["sampler"] = json!(1);
        json["samplers"]
            .as_array_mut()
            .unwrap()
            .insert(0, json!({}));
        json["textures"]
            .as_array_mut()
            .unwrap()
            .insert(0, json!({"source":0}));
        json["materials"][0]["pbrMetallicRoughness"]["baseColorTexture"]["index"] = json!(1);
        json["materials"][0]["pbrMetallicRoughness"]["metallicRoughnessTexture"] =
            json!({"index":1});
        json["materials"][0]["occlusionTexture"] =
            json!({"index":1,"extensions":{"KHR_texture_transform":{"offset":[0.25,0.5]}}});
        json["materials"][0]["emissiveTexture"] = json!({"index":1});
        std::fs::write(root.join("model.gltf"), serde_json::to_vec(&json).unwrap()).unwrap();
        let (asset, model) = crate::model_asset::Asset::import(&root.join("model.gltf")).unwrap();
        std::fs::remove_dir_all(&root).unwrap();
        let loaded = asset.load().unwrap();
        assert_eq!(model.images, loaded.images);
        assert_eq!(model.textures, loaded.textures);
        assert_eq!(loaded.images[&0].encoded.as_ref(), png);
        assert_eq!(loaded.meshes[0][0].maps, [Some(0); 3]);
        assert_eq!(loaded.meshes[0][0].vertices[0].map_uvs[1], [0.25, 0.5]);
        assert_eq!(loaded.document.images().len(), 1);
        assert_eq!(loaded.document.textures().len(), 1);
        assert_eq!(loaded.document.samplers().len(), 1);
        assert!(
            loaded
                .document
                .images()
                .all(|image| matches!(image.source(), gltf::image::Source::View { .. }))
        );
        let first = crate::model_asset::pack(&loaded).unwrap();
        let again = crate::model_asset::load_bytes(&first, None).unwrap();
        assert_eq!(
            first,
            crate::model_asset::pack(&again).unwrap(),
            "GLB image views must not append another encoded copy on each save"
        );
    }
    #[test]
    fn image_resources_stay_local_and_image_counts_are_bounded() {
        let root =
            std::env::temp_dir().join(format!("omv-texture-boundary-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let (mut json, bytes) = super::fixture();
        let outside =
            std::env::temp_dir().join(format!("omv-texture-outside-{}.png", std::process::id()));
        let png = base64::engine::general_purpose::STANDARD
            .decode(
                json["images"][0]["uri"]
                    .as_str()
                    .unwrap()
                    .split_once(',')
                    .unwrap()
                    .1,
            )
            .unwrap();
        std::fs::write(&outside, &png).unwrap();
        json["images"][0]["uri"] = json!(format!(
            "../{}",
            outside.file_name().unwrap().to_str().unwrap()
        ));
        assert!(
            crate::model_asset::load_bytes(
                &crate::model_asset::tests::glb(json.clone(), bytes.clone()),
                Some(&root)
            )
            .is_err()
        );
        json["images"][0]["uri"] = json!("https://example.com/image.png");
        assert!(
            crate::model_asset::load_bytes(
                &crate::model_asset::tests::glb(json, bytes.clone()),
                Some(&root)
            )
            .is_err()
        );
        std::fs::remove_file(outside).unwrap();
        std::fs::remove_dir_all(root).unwrap();
        let (mut json, _) = super::fixture();
        let original = json["materials"][0].clone();
        let primitive = json["meshes"][0]["primitives"][0].clone();
        json["textures"] = json!((0..65).map(|_| json!({"source":0})).collect::<Vec<_>>());
        json["materials"] = json!(
            (0..65)
                .map(|index| {
                    let mut material = original.clone();
                    material["pbrMetallicRoughness"]["baseColorTexture"]["index"] = json!(index);
                    material
                })
                .collect::<Vec<_>>()
        );
        json["meshes"][0]["primitives"] = json!(
            (0..65)
                .map(|index| {
                    let mut p = primitive.clone();
                    p["material"] = json!(index);
                    p
                })
                .collect::<Vec<_>>()
        );
        assert!(load(json.clone(), bytes.clone()).is_err());
        json["meshes"][0]["primitives"]
            .as_array_mut()
            .unwrap()
            .pop();
        assert_eq!(load(json, bytes).unwrap().textures.len(), 64);
    }
    #[test]
    fn shared_images_are_reused_and_the_33rd_image_is_rejected() {
        let (mut json, bytes) = super::fixture();
        let image = json["images"][0].clone();
        let material = json["materials"][0].clone();
        let primitive = json["meshes"][0]["primitives"][0].clone();
        json["images"] = json!(vec![image; 33]);
        json["textures"] = json!(
            (0..33)
                .map(|index| json!({"source":index}))
                .collect::<Vec<_>>()
        );
        json["materials"] = json!(
            (0..33)
                .map(|index| {
                    let mut m = material.clone();
                    m["pbrMetallicRoughness"]["baseColorTexture"]["index"] = json!(index);
                    m
                })
                .collect::<Vec<_>>()
        );
        json["meshes"][0]["primitives"] = json!(
            (0..33)
                .map(|index| {
                    let mut p = primitive.clone();
                    p["material"] = json!(index);
                    p
                })
                .collect::<Vec<_>>()
        );
        assert!(
            load(json.clone(), bytes.clone())
                .err()
                .unwrap()
                .to_string()
                .contains("32 used images")
        );
        json["meshes"][0]["primitives"]
            .as_array_mut()
            .unwrap()
            .pop();
        assert_eq!(load(json, bytes).unwrap().images.len(), 32);
    }
    #[test]
    fn image_dimensions_and_total_decode_budgets_are_checked_before_decode() {
        let (mut json, bytes) = super::fixture();
        let wide = image::RgbaImage::new(4097, 1);
        let mut png = std::io::Cursor::new(Vec::new());
        wide.write_to(&mut png, image::ImageFormat::Png).unwrap();
        json["images"][0]["uri"] = json!(format!(
            "data:image/png;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(png.into_inner())
        ));
        assert!(
            load(json, bytes.clone())
                .err()
                .unwrap()
                .to_string()
                .contains("4096")
        );
        let (json, _) = super::fixture();
        let glb = crate::model_asset::tests::glb(json, bytes.clone());
        let document = gltf::Gltf::from_slice(&glb).unwrap().document;
        let buffers = vec![bytes];
        let mut loader = Loader::new(None, &buffers, 128 * 1024 * 1024);
        assert!(loader.load(document.textures().next().unwrap()).is_err());
        let mut loader = Loader::new(None, &buffers, 0);
        loader.pixels = 16 * 1024 * 1024 - 2;
        assert!(
            loader
                .load(document.textures().next().unwrap())
                .err()
                .unwrap()
                .to_string()
                .contains("megapixels")
        );
    }
    #[test]
    fn base_color_images_and_uvs_survive_canonical_reload() {
        let (json, bytes) = super::fixture();
        let model =
            crate::model_asset::load_bytes(&crate::model_asset::tests::glb(json, bytes), None)
                .unwrap();
        assert_eq!(model.images.len(), 1);
        assert_eq!(model.textures.len(), 1);
        let image = &model.images[&0];
        assert_eq!(image.size, [2, 2]);
        assert_eq!(&image.rgba[..4], &[255, 0, 0, 255]);
        assert_eq!(model.meshes[0][0].vertices[0].uv, [0., 0.]);
        assert_eq!(model.meshes[0][0].texture, Some(0));
        let packed = crate::model_asset::pack(&model).unwrap();
        let loaded = crate::model_asset::load_bytes(&packed, None).unwrap();
        assert_eq!(model.meshes, loaded.meshes);
        assert_eq!(model.images, loaded.images);
        assert_eq!(model.textures, loaded.textures);
    }
}
