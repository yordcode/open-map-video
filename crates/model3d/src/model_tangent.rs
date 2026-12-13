//! Bounded flat-normal and per-corner MikkTSpace preparation.
use crate::model_asset::Vertex;
use anyhow::{Context, Result, ensure};
use glam::DVec3;
use std::collections::BTreeMap;
fn bits<const N: usize>(value: [f32; N]) -> [u32; N] {
    value.map(|v| if v == 0. { 0 } else { v.to_bits() })
}
pub(crate) fn fallback(normal: [f32; 3]) -> [f32; 4] {
    let n = DVec3::from_array(normal.map(f64::from));
    let axis = if n.x.abs() < 0.9 { DVec3::X } else { DVec3::Y };
    let t = (axis - n * axis.dot(n)).normalize();
    [t.x as f32, t.y as f32, t.z as f32, 1.]
}
fn canonical(t: [f32; 4], normal: [f32; 3]) -> Result<[f32; 4]> {
    ensure!(
        t.iter().all(|v| v.is_finite()) && t[3].abs() == 1.,
        "Invalid tangent direction or handedness"
    );
    let n = DVec3::from_array(normal.map(f64::from));
    let direction = DVec3::new(t[0] as f64, t[1] as f64, t[2] as f64);
    let direction = (direction - n * direction.dot(n))
        .try_normalize()
        .context("Tangent is parallel to normal or zero")?;
    Ok([
        direction.x as f32,
        direction.y as f32,
        direction.z as f32,
        t[3],
    ])
}
struct Input<'a> {
    vertices: &'a [Vertex],
    indices: &'a [u32],
    output: Vec<Option<[f32; 4]>>,
}
impl bevy_mikktspace::Geometry for Input<'_> {
    fn num_faces(&self) -> usize {
        self.indices.len() / 3
    }
    fn num_vertices_of_face(&self, _: usize) -> usize {
        3
    }
    fn position(&self, face: usize, corner: usize) -> [f32; 3] {
        self.vertices[self.indices[face * 3 + corner] as usize].position
    }
    fn normal(&self, face: usize, corner: usize) -> [f32; 3] {
        self.vertices[self.indices[face * 3 + corner] as usize].normal
    }
    fn tex_coord(&self, face: usize, corner: usize) -> [f32; 2] {
        self.vertices[self.indices[face * 3 + corner] as usize].normal_uv
    }
    fn set_tangent(
        &mut self,
        value: Option<bevy_mikktspace::TangentSpace>,
        face: usize,
        corner: usize,
    ) {
        self.output[face * 3 + corner] = value.map(|v| v.tangent_encoded());
    }
}
pub(crate) fn prepare(
    mut vertices: Vec<Vertex>,
    mut indices: Vec<u32>,
    flat: bool,
    authored: Option<Vec<[f32; 4]>>,
    normal_mapped: bool,
    limit: usize,
    tangent_work: &mut usize,
) -> Result<(Vec<Vertex>, Vec<u32>)> {
    ensure!(
        indices.len().is_multiple_of(3) && indices.iter().all(|i| (*i as usize) < vertices.len()),
        "Invalid tangent geometry or runtime vertex budget"
    );
    let generated = normal_mapped && (flat || authored.is_none());
    if generated {
        let triangles = indices.len() / 3;
        ensure!(
            triangles <= 200_000usize.saturating_sub(*tangent_work),
            "Generated tangent work exceeds 200000 triangles"
        );
        *tangent_work += triangles;
    }
    if flat {
        let mut split = Vec::new();
        let mut remap = BTreeMap::new();
        let mut new_indices = Vec::with_capacity(indices.len());
        for face in indices.as_chunks::<3>().0 {
            let [a, b, c] =
                face.map(|i| DVec3::from_array(vertices[i as usize].position.map(f64::from)));
            let normal = (b - a)
                .cross(c - a)
                .try_normalize()
                .unwrap_or(DVec3::Y)
                .as_vec3()
                .to_array();
            for &index in face {
                let key = (index, bits(normal));
                let next = if let Some(&next) = remap.get(&key) {
                    next
                } else {
                    ensure!(
                        split.len() < limit,
                        "Flat-normal runtime vertex budget exceeded"
                    );
                    let next = split.len() as u32;
                    let mut v = vertices[index as usize].clone();
                    v.normal = normal;
                    split.push(v);
                    remap.insert(key, next);
                    next
                };
                new_indices.push(next);
            }
        }
        vertices = split;
        indices = new_indices;
    }
    if !normal_mapped {
        ensure!(vertices.len() <= limit, "Runtime vertex budget exceeded");
        for vertex in &mut vertices {
            vertex.tangent = fallback(vertex.normal);
        }
        return Ok((vertices, indices));
    }
    if !flat && let Some(authored) = authored {
        ensure!(vertices.len() <= limit, "Runtime vertex budget exceeded");
        ensure!(
            authored.len() == vertices.len(),
            "Tangent count differs from vertices"
        );
        for face in indices.as_chunks::<3>().0 {
            ensure!(
                face.iter()
                    .all(|&i| authored[i as usize][3] == authored[face[0] as usize][3]),
                "Mixed tangent handedness within a triangle"
            );
        }
        for (v, tangent) in vertices.iter_mut().zip(authored) {
            v.tangent = canonical(tangent, v.normal)?;
        }
        return Ok((vertices, indices));
    }
    let mut input = Input {
        vertices: &vertices,
        indices: &indices,
        output: vec![None; indices.len()],
    };
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        bevy_mikktspace::generate_tangents(&mut input)
    }))
    .map_err(|_| anyhow::anyhow!("Tangent generation failed"))?
    .context("Generate MikkTSpace tangents")?;
    let output = input.output;
    let mut split = Vec::new();
    let mut remap = BTreeMap::new();
    let mut new_indices = Vec::with_capacity(indices.len());
    for (&index, tangent) in indices.iter().zip(output) {
        let old = &vertices[index as usize];
        let tangent = if let Some(value) = tangent {
            canonical(value, old.normal).context("Invalid generated tangent")?
        } else {
            fallback(old.normal)
        };
        let key = (index, bits(tangent));
        let next = if let Some(&next) = remap.get(&key) {
            next
        } else {
            ensure!(
                split.len() < limit,
                "Tangent runtime vertex budget exceeded"
            );
            let next = split.len() as u32;
            let mut v = old.clone();
            v.tangent = tangent;
            split.push(v);
            remap.insert(key, next);
            next
        };
        new_indices.push(next);
    }
    Ok((split, new_indices))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn mesh() -> Vec<Vertex> {
        [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.], [-1., 0., 0.]]
            .into_iter()
            .zip([[0., 0.], [1., 0.], [0., 1.], [1., 0.]])
            .map(|(position, normal_uv)| Vertex {
                position,
                normal_uv,
                uv: [0.; 2],
                map_uvs: [[0.; 2]; 3],
                normal: [0., 0., 1.],
                tangent: [1., 0., 0., 1.],
                color: [1.; 4],
            })
            .collect()
    }
    #[test]
    fn mirrored_mikk_corners_split_shared_vertices_without_averaging_frames() {
        let (vertices, indices) = prepare(
            mesh(),
            vec![0, 1, 2, 0, 2, 3],
            false,
            None,
            true,
            12,
            &mut 0,
        )
        .unwrap();
        assert_eq!(vertices.len(), 6);
        assert_ne!(indices[0], indices[3]);
        assert_ne!(indices[2], indices[4]);
        for (face, (x, w)) in [(1., 1.), (-1., -1.)].into_iter().enumerate() {
            for index in &indices[face * 3..face * 3 + 3] {
                let tangent = vertices[*index as usize].tangent;
                assert!((tangent[0] - x).abs() < 1e-5, "{tangent:?}");
                assert_eq!(tangent[3], w);
            }
        }
        let again = prepare(
            mesh(),
            vec![0, 1, 2, 0, 2, 3],
            false,
            None,
            true,
            12,
            &mut 0,
        )
        .unwrap();
        assert_eq!((vertices, indices), again);
    }
    #[test]
    fn authored_frames_are_kept_and_ignored_without_normals() {
        let authored = vec![[1., 0., 0., -1.]; 4];
        let (vertices, _) = prepare(
            mesh(),
            vec![0, 1, 2, 0, 2, 3],
            false,
            Some(authored),
            true,
            12,
            &mut 0,
        )
        .unwrap();
        assert!(vertices.iter().all(|v| v.tangent == [1., 0., 0., -1.]));
        let (vertices, indices) = prepare(
            mesh(),
            vec![0, 1, 2, 0, 2, 3],
            true,
            Some(vec![[0.; 4]; 4]),
            true,
            12,
            &mut 0,
        )
        .unwrap();
        assert_eq!(vertices[indices[0] as usize].tangent[3], 1.);
        assert_eq!(vertices[indices[3] as usize].tangent[3], -1.);
        for bad in [[1., 0., 0., 0.], [0., 0., 1., 1.], [f32::NAN, 0., 0., 1.]] {
            assert!(
                prepare(
                    mesh(),
                    vec![0, 1, 2],
                    false,
                    Some(vec![bad; 4]),
                    true,
                    12,
                    &mut 0
                )
                .is_err()
            );
        }
    }
    #[test]
    fn degenerate_corners_and_work_vertex_budgets_are_explicit() {
        let mut vertices = mesh();
        for vertex in &mut vertices {
            vertex.normal_uv = [0.; 2];
        }
        let (vertices, _) =
            prepare(vertices, vec![0, 1, 2], false, None, true, 12, &mut 0).unwrap();
        assert!(
            vertices
                .iter()
                .all(|v| v.tangent.iter().all(|c| c.is_finite()))
        );
        assert!(
            prepare(mesh(), vec![0, 1, 2], false, None, true, 12, &mut 200_000)
                .err()
                .unwrap()
                .to_string()
                .contains("200000")
        );
        assert!(prepare(mesh(), vec![0, 1, 2, 0, 2, 3], false, None, true, 4, &mut 0).is_err());
        assert!(prepare(mesh(), vec![0, 1, 9], false, None, true, 12, &mut 0).is_err());
        assert!(
            prepare(
                mesh(),
                vec![0, 1, 2],
                false,
                Some(vec![[1., 0., 0., 1.]; 4]),
                true,
                3,
                &mut 0
            )
            .is_err()
        );
    }
}
