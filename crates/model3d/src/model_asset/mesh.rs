//! Portable GLB assembly shared by mesh importers.
use super::{FILE_LIMIT, encode_glb};
use crate::model_skin::VertexInfluences;
use anyhow::{Context, Result, bail, ensure};
use glam::{DVec2, DVec3};
use image::{ImageDecoder, ImageFormat};
use serde_json::{Value, json};
use std::{collections::HashMap, io::Cursor};

pub(super) const VERTEX_LIMIT: usize = 1_000_000;
pub(super) const INDEX_LIMIT: usize = 3_000_000;

#[derive(Default)]
pub(super) struct Mesh {
    pub positions: Vec<f32>,
    pub normals: Vec<f32>,
    pub texcoords: Vec<f32>,
    pub colors: Vec<f32>,
    pub indices: Vec<u32>,
    pub faces: Vec<u32>,
    /// Hole ring offsets into each face's corner list, indexed by face ordinal.
    pub holes: HashMap<usize, Vec<usize>>,
    pub influences: Vec<Vec<VertexInfluences>>,
    pub morph_targets: Vec<MorphTarget>,
}

#[derive(Default)]
pub(super) struct MorphTarget {
    pub positions: Vec<[f32; 3]>,
    pub normals: Option<Vec<[f32; 3]>>,
}

pub(super) fn encode_single(name: &str, mesh: Mesh) -> Result<Vec<u8>> {
    let mut document = Document::default();
    let vertex_count = mesh.positions.len() / 3;
    let transparent = mesh.colors.len() == 4 * vertex_count
        && mesh
            .colors
            .as_chunks::<4>()
            .0
            .iter()
            .any(|rgba| rgba[3] < 1.);
    let color = if mesh.colors.is_empty() { 0.78 } else { 1. };
    document.materials.push(json!({
        "pbrMetallicRoughness":{"baseColorFactor":[color,color,color,1.],"metallicFactor":0.,"roughnessFactor":0.85},
        "doubleSided":true,
        "alphaMode":if transparent {"BLEND"} else {"OPAQUE"}
    }));
    let primitive = document.primitive(mesh, 0)?;
    document.finish(
        vec![json!({"mesh":0,"name":name})],
        vec![json!({"primitives":[primitive]})],
    )
}

#[derive(Default)]
pub(super) struct Document {
    binary: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
    pub(super) materials: Vec<Value>,
    pub(super) images: Vec<Value>,
    skins: Vec<Value>,
    textures: HashMap<String, (usize, bool)>,
}

impl Document {
    pub(super) fn texture(
        &mut self,
        key: &str,
        load: impl FnOnce() -> Result<Vec<u8>>,
    ) -> Result<(usize, bool)> {
        if let Some(&cached) = self.textures.get(key) {
            return Ok(cached);
        }
        let bytes = load()?;
        let (mime, transparent) = match image::guess_format(&bytes)? {
            ImageFormat::Png => (
                "image/png",
                image::codecs::png::PngDecoder::new(Cursor::new(&bytes))?
                    .color_type()
                    .has_alpha(),
            ),
            ImageFormat::Jpeg => ("image/jpeg", false),
            _ => bail!("Model textures must be PNG or JPEG"),
        };
        let view = self.view(bytes.len(), bytes.into_iter())?;
        let index = self.images.len();
        self.images.push(json!({"bufferView":view,"mimeType":mime}));
        self.textures.insert(key.to_owned(), (index, transparent));
        Ok((index, transparent))
    }

    pub(super) fn view(&mut self, length: usize, bytes: impl Iterator<Item = u8>) -> Result<usize> {
        let offset = self.binary.len();
        ensure!(
            offset + length.next_multiple_of(4) <= FILE_LIMIT,
            "Mesh conversion exceeds the GLB budget"
        );
        self.binary.extend(bytes);
        self.binary.resize(self.binary.len().next_multiple_of(4), 0);
        let index = self.views.len();
        self.views
            .push(json!({"buffer":0,"byteOffset":offset,"byteLength":length}));
        Ok(index)
    }

    fn attribute(
        &mut self,
        values: &[f32],
        count: usize,
        kind: &str,
        width: usize,
    ) -> Result<usize> {
        ensure!(
            values.len() == count * width && values.iter().all(|value| value.is_finite()),
            "Invalid {kind} vertex data"
        );
        let view = self.view(
            values.len() * 4,
            values.iter().flat_map(|v| v.to_le_bytes()),
        )?;
        let index = self.accessors.len();
        self.accessors
            .push(json!({"bufferView":view,"componentType":5126,"count":count,"type":kind}));
        Ok(index)
    }

    pub(super) fn animation_accessors<const WIDTH: usize>(
        &mut self,
        times: &[f32],
        values: &[[f32; WIDTH]],
        kind: &str,
    ) -> Result<(usize, usize)> {
        ensure!(
            !times.is_empty() && times.len() == values.len(),
            "Invalid animation samples"
        );
        let input = self.animation_times(times)?;
        let output = self.attribute(values.as_flattened(), times.len(), kind, WIDTH)?;
        Ok((input, output))
    }

    pub(super) fn weight_animation_accessors(
        &mut self,
        times: &[f32],
        weights: &[f32],
    ) -> Result<(usize, usize)> {
        let input = self.animation_times(times)?;
        let output = self.attribute(weights, weights.len(), "SCALAR", 1)?;
        Ok((input, output))
    }

    fn animation_times(&mut self, times: &[f32]) -> Result<usize> {
        let first = times.first().context("Missing animation samples")?;
        let input = self.attribute(times, times.len(), "SCALAR", 1)?;
        self.accessors[input]["min"] = json!([first]);
        self.accessors[input]["max"] = json!([times[times.len() - 1]]);
        Ok(input)
    }

    fn positions(&mut self, positions: &[[f32; 3]], count: usize) -> Result<usize> {
        let accessor = self.attribute(positions.as_flattened(), count, "VEC3", 3)?;
        let mut bounds = [positions[0]; 2];
        for point in positions {
            for (axis, value) in point.iter().enumerate() {
                bounds[0][axis] = bounds[0][axis].min(*value);
                bounds[1][axis] = bounds[1][axis].max(*value);
            }
        }
        self.accessors[accessor]["min"] = json!(bounds[0]);
        self.accessors[accessor]["max"] = json!(bounds[1]);
        Ok(accessor)
    }

    pub(super) fn skin(&mut self, joints: &[usize], matrices: &[[f32; 16]]) -> Result<usize> {
        ensure!(joints.len() == matrices.len(), "Invalid mesh skin");
        ensure!(
            self.skins.len() < crate::model_skin::MAX_SKINS,
            "Skin count exceeds budget"
        );
        let matrices = self.attribute(matrices.as_flattened(), joints.len(), "MAT4", 16)?;
        let index = self.skins.len();
        self.skins
            .push(json!({"joints":joints,"inverseBindMatrices":matrices}));
        Ok(index)
    }

    pub(super) fn primitive(&mut self, mesh: Mesh, material: usize) -> Result<Value> {
        let count = mesh.positions.len() / 3;
        ensure!(count <= VERTEX_LIMIT, "Mesh vertex budget exceeded");
        let (positions, remaining) = mesh.positions.as_chunks::<3>();
        ensure!(
            !positions.is_empty() && remaining.is_empty(),
            "Invalid mesh vertex coordinates"
        );
        let position = self.positions(positions, count)?;
        let mut attributes = json!({"POSITION":position});
        if !mesh.normals.is_empty() {
            attributes["NORMAL"] = json!(self.attribute(&mesh.normals, count, "VEC3", 3)?);
        }
        if !mesh.texcoords.is_empty() {
            attributes["TEXCOORD_0"] = json!(self.attribute(&mesh.texcoords, count, "VEC2", 2)?);
        }
        if !mesh.colors.is_empty() {
            let (kind, width) = if mesh.colors.len() == count * 4 {
                ("VEC4", 4)
            } else {
                ("VEC3", 3)
            };
            attributes["COLOR_0"] = json!(self.attribute(&mesh.colors, count, kind, width)?);
        }
        for (set, influence) in mesh.influences.iter().enumerate() {
            ensure!(influence.len() == count, "Invalid mesh influence count");
            let joints = self.view(
                count * 8,
                influence
                    .iter()
                    .flat_map(|row| row.0)
                    .flat_map(u16::to_le_bytes),
            )?;
            let accessor = self.accessors.len();
            self.accessors.push(
                json!({"bufferView":joints,"componentType":5123,"count":count,"type":"VEC4"}),
            );
            attributes[format!("JOINTS_{set}")] = json!(accessor);
            let weights = influence.iter().flat_map(|row| row.1).collect::<Vec<_>>();
            attributes[format!("WEIGHTS_{set}")] =
                json!(self.attribute(&weights, count, "VEC4", 4)?);
        }
        let mut primitive = json!({"attributes":attributes,"material":material,"mode":4});
        if !mesh.morph_targets.is_empty() {
            let targets = mesh
                .morph_targets
                .iter()
                .map(|target| {
                    let mut accessors =
                        json!({"POSITION":self.positions(&target.positions, count)?});
                    if let Some(normals) = &target.normals {
                        accessors["NORMAL"] =
                            json!(self.attribute(normals.as_flattened(), count, "VEC3", 3)?);
                    }
                    Ok(accessors)
                })
                .collect::<Result<Vec<_>>>()?;
            primitive["targets"] = json!(targets);
        }
        if mesh.indices.is_empty() {
            ensure!(
                mesh.faces.is_empty() && count.is_multiple_of(3),
                "Invalid non-indexed triangle mesh"
            );
            return Ok(primitive);
        }
        let triangles = triangulate(&mesh.indices, &mesh.faces, &mesh.holes, positions)?;
        let view = self.view(
            triangles.len() * 4,
            triangles.iter().flat_map(|index| index.to_le_bytes()),
        )?;
        let accessor = self.accessors.len();
        self.accessors.push(
            json!({"bufferView":view,"componentType":5125,"count":triangles.len(),"type":"SCALAR"}),
        );
        primitive["indices"] = json!(accessor);
        Ok(primitive)
    }

    pub(super) fn finish(self, nodes: Vec<Value>, parts: Vec<Value>) -> Result<Vec<u8>> {
        let roots = (0..nodes.len()).collect();
        self.finish_scene(nodes, parts, roots, Vec::new())
    }

    pub(super) fn finish_scene(
        self,
        nodes: Vec<Value>,
        parts: Vec<Value>,
        roots: Vec<usize>,
        animations: Vec<Value>,
    ) -> Result<Vec<u8>> {
        let mut root = json!({
            "asset":{"version":"2.0"},
            "scene":0, "scenes":[{"nodes":roots}],
            "nodes":nodes, "meshes":parts, "materials":self.materials,
            "buffers":[{"byteLength":self.binary.len()}],
            "bufferViews":self.views, "accessors":self.accessors,
        });
        if !animations.is_empty() {
            root["animations"] = json!(animations);
        }
        if !self.skins.is_empty() {
            root["skins"] = json!(self.skins);
        }
        if !self.images.is_empty() {
            root["images"] = json!(self.images);
            root["textures"] = json!(
                (0..self.images.len())
                    .map(|source| json!({"source":source}))
                    .collect::<Vec<_>>()
            );
        }
        encode_glb(&root, self.binary)
    }
}

fn triangulate(
    indices: &[u32],
    faces: &[u32],
    holes: &HashMap<usize, Vec<usize>>,
    positions: &[[f32; 3]],
) -> Result<Vec<u32>> {
    ensure!(
        indices
            .iter()
            .all(|&index| (index as usize) < positions.len()),
        "Invalid mesh index"
    );
    if faces.is_empty() {
        ensure!(
            indices.len().is_multiple_of(3),
            "Invalid mesh triangle data"
        );
        return Ok(indices.to_vec());
    }
    let mut offset = 0;
    let mut output = Vec::new();
    for (index, &corners) in faces.iter().enumerate() {
        let face = indices
            .get(offset..offset + corners as usize)
            .context("Invalid mesh face data")?;
        offset += corners as usize;
        if face.len() == 3 {
            output.extend_from_slice(face);
            continue;
        }
        ensure!((4..=2048).contains(&face.len()), "Invalid mesh polygon");
        let holes = holes.get(&index).map_or(&[][..], Vec::as_slice);
        let exterior = &face[..holes.first().copied().unwrap_or(face.len())];
        let origin = DVec3::from(positions[exterior[0] as usize].map(f64::from));
        let at = |i: u32| DVec3::from(positions[i as usize].map(f64::from)) - origin;
        let normal = exterior
            .iter()
            .zip(exterior.iter().cycle().skip(1))
            .fold(DVec3::ZERO, |sum, (&a, &b)| sum + at(a).cross(at(b)));
        let axis = normal.abs().max_position();
        ensure!(normal[axis].abs() > 1e-12, "Degenerate mesh polygon");
        let projected: Vec<[f64; 2]> = face
            .iter()
            .map(|&index| {
                let point = at(index);
                [point[(axis + 1) % 3], point[(axis + 2) % 3]]
            })
            .collect();
        let area = if holes.is_empty() {
            None
        } else {
            Some(hole_area(&projected, holes)?)
        };
        let triangulated = earcutr::earcut(projected.as_flattened(), holes, 2)
            .context("Triangulate mesh polygon")?;
        ensure!(!triangulated.is_empty(), "No triangles in mesh polygon");
        let mut filled = 0.0;
        for &[a, b, c] in triangulated.as_chunks::<3>().0 {
            let at = |i: usize| DVec2::from_array(projected[i]);
            let cross = (at(b) - at(a)).perp_dot(at(c) - at(a));
            filled += cross.abs() * 0.5;
            output.push(face[a]);
            if cross * normal[axis] < 0. {
                output.extend([face[c], face[b]]);
            } else {
                output.extend([face[b], face[c]]);
            }
        }
        if let Some(area) = area {
            ensure!(
                (filled - area).abs() <= area * 1e-8,
                "Mesh triangles do not match polygon hole area"
            );
        }
    }
    ensure!(
        offset == indices.len() && output.len() <= INDEX_LIMIT,
        "Invalid mesh polygon index budget"
    );
    Ok(output)
}

fn hole_area(points: &[[f64; 2]], holes: &[usize]) -> Result<f64> {
    let points: Vec<_> = points.iter().copied().map(DVec2::from_array).collect();
    let bounds: Vec<_> = std::iter::once(0)
        .chain(holes.iter().copied())
        .chain([points.len()])
        .collect();
    let rings: Vec<_> = bounds
        .windows(2)
        .map(|range| &points[range[0]..range[1]])
        .collect();
    let magnitude = points
        .iter()
        .map(|point| point.abs().max_element())
        .fold(0.0_f64, f64::max);
    let epsilon = magnitude * magnitude * 1e-12;
    let mut edges = Vec::with_capacity(points.len());
    let mut area = 0.0;
    for (ring_index, ring) in rings.iter().enumerate() {
        let mut twice_area = 0.0;
        for (index, (&a, &b)) in ring.iter().zip(ring.iter().cycle().skip(1)).enumerate() {
            ensure!(a != b, "Mesh polygon ring has a zero-length edge");
            edges.push((ring_index, index, ring.len(), [a, b]));
            twice_area += a.perp_dot(b);
        }
        ensure!(twice_area.abs() > epsilon, "Degenerate mesh polygon ring");
        area += twice_area.abs() * if ring_index == 0 { 0.5 } else { -0.5 };
    }
    for (i, (ring, index, length, edge)) in edges.iter().copied().enumerate() {
        for &(other_ring, other_index, _, other) in &edges[i + 1..] {
            if ring == other_ring
                && (other_index == index + 1 || (index == 0 && other_index + 1 == length))
            {
                continue;
            }
            ensure!(
                !segments_intersect(edge, other, epsilon),
                "Mesh polygon rings intersect"
            );
        }
    }
    for (i, hole) in rings.iter().enumerate().skip(1) {
        ensure!(
            inside_ring(hole[0], rings[0]),
            "Mesh polygon hole lies outside its exterior"
        );
        for other in &rings[1..i] {
            ensure!(
                !inside_ring(hole[0], other) && !inside_ring(other[0], hole),
                "Mesh polygon holes overlap"
            );
        }
    }
    ensure!(area > epsilon, "Mesh holes consume the entire polygon");
    Ok(area)
}

fn inside_ring(point: DVec2, ring: &[DVec2]) -> bool {
    ring.iter()
        .zip(ring.iter().cycle().skip(1))
        .fold(false, |inside, (&a, &b)| {
            if (a.y > point.y) != (b.y > point.y)
                && point.x < a.x + (b.x - a.x) * (point.y - a.y) / (b.y - a.y)
            {
                !inside
            } else {
                inside
            }
        })
}

fn segments_intersect([a, b]: [DVec2; 2], [c, d]: [DVec2; 2], epsilon: f64) -> bool {
    if a.max(b).cmplt(c.min(d)).any() || c.max(d).cmplt(a.min(b)).any() {
        return false;
    }
    let side = |a: DVec2, b: DVec2, p: DVec2| {
        let cross = (b - a).perp_dot(p - a);
        if cross.abs() <= epsilon {
            0.0
        } else {
            cross.signum()
        }
    };
    side(a, b, c) * side(a, b, d) <= 0.0 && side(c, d, a) * side(c, d, b) <= 0.0
}
