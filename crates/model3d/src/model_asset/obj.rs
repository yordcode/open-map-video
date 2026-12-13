//! Convert a bounded Wavefront mesh and its local materials to portable GLB.
use super::{
    mesh::{Document, INDEX_LIMIT, Mesh, VERTEX_LIMIT},
    read_limited,
};
use anyhow::{Context, Result, ensure};
use serde_json::json;
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    io::Cursor,
    path::{Path, PathBuf},
};

const PART_LIMIT: usize = 4096;
const MATERIAL_BYTES: usize = 4 * 1024 * 1024;

pub(super) fn convert(path: &Path) -> Result<Vec<u8>> {
    let path = path.canonicalize()?;
    let root = path.parent().context("OBJ has no asset directory")?;
    let bytes = read_limited(&path)?;
    let text = std::str::from_utf8(&bytes).context("OBJ must be text")?;
    validate_indices(text)?;
    let error = RefCell::new(None);
    let remaining = Cell::new(MATERIAL_BYTES);
    let options = tobj::LoadOptions {
        single_index: true,
        ignore_lines: true,
        ignore_points: true,
        ..Default::default()
    };
    let loaded = tobj::load_obj_buf(&mut Cursor::new(bytes), &options, |requested| {
        read_materials(root, requested, &remaining).map_err(|failure| {
            error.borrow_mut().get_or_insert(failure);
            tobj::LoadError::OpenFileFailed
        })
    });
    if let Some(error) = error.into_inner() {
        return Err(error);
    }
    let (meshes, materials) = loaded.context("Read Wavefront OBJ")?;
    let materials = materials.context("Read Wavefront MTL")?;
    let mut document = Document::default();
    let mut nodes = Vec::new();
    let mut parts = Vec::new();
    let mut material_ids = HashMap::new();
    let mut vertex_count = 0;
    for part in meshes {
        let mesh = part.mesh;
        if mesh.indices.is_empty() {
            continue;
        }
        let count = mesh.positions.len() / 3;
        vertex_count += count;
        ensure!(
            vertex_count <= VERTEX_LIMIT,
            "OBJ vertex expansion exceeds its budget"
        );
        ensure!(parts.len() < PART_LIMIT, "OBJ mesh budget exceeded");
        let colored = !mesh.vertex_color.is_empty();
        let material = if let Some(&id) = material_ids.get(&(mesh.material_id, colored)) {
            id
        } else {
            let material = mesh.material_id.and_then(|index| materials.get(index));
            let id = document.material(material, colored)?;
            material_ids.insert((mesh.material_id, colored), id);
            id
        };
        let mut texcoords = mesh.texcoords;
        for coords in texcoords.as_chunks_mut::<2>().0 {
            coords[1] = 1. - coords[1];
        }
        let primitive = document.primitive(
            Mesh {
                positions: mesh.positions,
                normals: mesh.normals,
                texcoords,
                colors: mesh
                    .vertex_color
                    .into_iter()
                    .map(|color| color.clamp(0., 1.))
                    .collect(),
                indices: mesh.indices,
                faces: mesh.face_arities,
                ..Default::default()
            },
            material,
        )?;
        nodes.push(json!({"mesh":parts.len(),"name":part.name}));
        parts.push(json!({"name":part.name,"primitives":[primitive]}));
    }
    ensure!(!parts.is_empty(), "OBJ contains no polygon faces");
    document.finish(nodes, parts)
}

fn validate_indices(text: &str) -> Result<()> {
    let mut points = [0; 3];
    let mut indices = 0;
    for line in text.lines() {
        let mut words = line
            .split('#')
            .next()
            .unwrap_or("")
            .split_ascii_whitespace();
        let slot = match words.next() {
            Some("v") => 0,
            Some("vt") => 1,
            Some("vn") => 2,
            Some("f") => {
                let mut corners = 0usize;
                for word in words {
                    corners += 1;
                    ensure!(corners <= 2048, "OBJ face has too many corners");
                    for (axis, index) in word.split('/').enumerate() {
                        ensure!(axis < 3, "Invalid OBJ face");
                        if index.is_empty() && axis > 0 {
                            continue;
                        }
                        let index: i64 = index.parse().context("Invalid OBJ face index")?;
                        ensure!(
                            index != 0
                                && index.unsigned_abs() <= VERTEX_LIMIT as u64
                                && (index > 0 || index.unsigned_abs() <= points[axis] as u64),
                            "OBJ face index is out of range"
                        );
                    }
                }
                indices += corners.saturating_sub(2) * 3;
                ensure!(indices <= INDEX_LIMIT, "OBJ index budget exceeded");
                continue;
            }
            _ => continue,
        };
        points[slot] += 1;
        ensure!(
            points[slot] <= VERTEX_LIMIT,
            "OBJ vertex data exceeds its budget"
        );
    }
    Ok(())
}

fn local_path(name: &Path) -> Result<PathBuf> {
    let name = name.to_str().context("Invalid OBJ resource name")?;
    ensure!(
        !name.contains([':', '\0']),
        "Only local OBJ resources are supported"
    );
    let path = PathBuf::from(name.replace('\\', "/"));
    ensure!(!path.has_root(), "OBJ resources must use relative paths");
    Ok(path)
}

fn inside(root: &Path, path: &Path) -> Result<PathBuf> {
    let path = path
        .canonicalize()
        .with_context(|| format!("Missing OBJ resource {}", path.display()))?;
    ensure!(
        path.starts_with(root) && path.is_file(),
        "OBJ resource escapes the asset directory or is not a file"
    );
    Ok(path)
}

fn read_materials(
    root: &Path,
    requested: &Path,
    remaining: &Cell<usize>,
) -> Result<(Vec<tobj::Material>, HashMap<String, usize>)> {
    let path = inside(root, &root.join(local_path(requested)?))?;
    ensure!(
        path.metadata()?.len() <= remaining.get() as u64,
        "OBJ material files exceed 4 MiB"
    );
    let bytes = read_limited(&path)?;
    remaining.set(
        remaining
            .get()
            .checked_sub(bytes.len())
            .context("OBJ material files exceed 4 MiB")?,
    );
    let (mut materials, names) =
        tobj::load_mtl_buf(&mut Cursor::new(bytes)).context("Read Wavefront MTL")?;
    let directory = path.parent().context("Missing MTL directory")?;
    for material in &mut materials {
        if let Some(texture) = &mut material.diffuse_texture {
            let file = inside(root, &directory.join(local_path(Path::new(texture))?))?;
            *texture = file
                .to_str()
                .context("Invalid texture path encoding")?
                .to_owned();
        }
    }
    Ok((materials, names))
}

impl Document {
    fn material(&mut self, source: Option<&tobj::Material>, colored: bool) -> Result<usize> {
        let (mut diffuse, mut emissive, mut opacity, mut gloss) =
            ([0.78; 3], [0.; 3], 1.0_f32, 0.0_f32);
        let mut texture = None;
        let mut has_alpha = false;
        let mut name = "OBJ material";
        if let Some(source) = source {
            name = &source.name;
            diffuse = source.diffuse.unwrap_or([1.; 3]).map(|c| c.clamp(0., 1.));
            emissive = source.emissive.unwrap_or([0.; 3]).map(|c| c.clamp(0., 1.));
            opacity = source.dissolve.unwrap_or(1.).clamp(0., 1.);
            gloss = source.shininess.unwrap_or(0.).max(0.);
            if let Some(path) = &source.diffuse_texture {
                let (index, transparent) = self.texture(path, || read_limited(Path::new(path)))?;
                texture = Some(index);
                has_alpha = transparent;
            }
        } else if colored {
            diffuse = [1.; 3];
        }
        ensure!(
            diffuse
                .iter()
                .chain([&opacity, &gloss])
                .all(|v| v.is_finite()),
            "Invalid OBJ material factor"
        );
        let mut pbr = json!({
            "baseColorFactor":[diffuse[0],diffuse[1],diffuse[2],opacity],
            "metallicFactor":0., "roughnessFactor":(2. / (gloss + 2.)).sqrt().clamp(0.15, 1.)
        });
        if let Some(index) = texture {
            pbr["baseColorTexture"] = json!({"index":index});
        }
        let index = self.materials.len();
        self.materials.push(json!({
            "name":name, "pbrMetallicRoughness":pbr,"emissiveFactor":emissive,
            "alphaMode": if opacity < 1. || has_alpha { "BLEND" } else { "OPAQUE" },
        }));
        Ok(index)
    }
}
