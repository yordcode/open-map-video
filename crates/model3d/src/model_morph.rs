use crate::model_asset::Vertex;
use anyhow::{Context, Result, ensure};
use glam::Vec3;

pub(crate) const MAX_TARGETS: usize = 32;
pub(crate) const MAX_DELTA_ROWS: usize = 2_000_000;
const MAX_WEIGHT: f32 = 1e6;

pub(crate) fn weight_valid(value: f32) -> bool {
    value.is_finite() && value.abs() <= MAX_WEIGHT
}

pub(crate) fn target_count(mesh: &gltf::Mesh<'_>) -> usize {
    mesh.primitives()
        .next()
        .map_or(0, |part| part.morph_targets().len())
}

pub(crate) fn defaults(node: &gltf::Node<'_>) -> Result<Vec<f32>> {
    let Some(mesh) = node.mesh() else {
        ensure!(node.weights().is_none(), "Morph weights require a mesh");
        return Ok(vec![]);
    };
    let count = target_count(&mesh);
    ensure!(count <= MAX_TARGETS, "Morph target count exceeds budget");
    let weights = node.weights().or_else(|| mesh.weights());
    if let Some(weights) = weights {
        ensure!(
            weights.len() == count && weights.iter().copied().all(weight_valid),
            "Invalid default morph weights"
        );
        Ok(weights.to_vec())
    } else {
        Ok(vec![0.; count])
    }
}

type Deltas = [Option<Vec<[f32; 3]>>; 3];

pub(crate) struct Input {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    pub flat: bool,
    pub tangents: Option<Vec<[f32; 4]>>,
    pub normal_mapped: bool,
    pub targets: Vec<Deltas>,
    pub skin: Option<crate::model_skin::Influences>,
}

pub(crate) fn read(
    primitive: &gltf::Primitive<'_>,
    buffers: &[Vec<u8>],
    count: usize,
    targets: usize,
    budget: &mut usize,
) -> Result<Vec<Deltas>> {
    ensure!(
        targets <= MAX_TARGETS && primitive.morph_targets().len() == targets,
        "Morph target count differs across mesh primitives or exceeds budget"
    );
    for target in primitive.morph_targets() {
        let fields = [target.positions(), target.normals(), target.tangents()];
        ensure!(fields.iter().any(Option::is_some), "Empty morph target");
        for accessor in fields.into_iter().flatten() {
            ensure!(
                accessor.count() == count
                    && accessor.data_type() == gltf::accessor::DataType::F32
                    && accessor.dimensions() == gltf::accessor::Dimensions::Vec3
                    && !accessor.normalized(),
                "Morph delta accessor must match the base vertex count and contain float VEC3 values"
            );
            *budget = budget
                .checked_sub(count)
                .context("Morph delta budget exceeded")?;
        }
    }
    let reader = primitive.reader(|buffer| buffers.get(buffer.index()).map(Vec::as_slice));
    reader
        .read_morph_targets()
        .zip(primitive.morph_targets())
        .map(|((p, n, t), target)| {
            let fields: Deltas = [
                p.map(Iterator::collect),
                n.map(Iterator::collect),
                t.map(Iterator::collect),
            ];
            let present = [
                target.positions().is_some(),
                target.normals().is_some(),
                target.tangents().is_some(),
            ];
            for (values, present) in fields.iter().zip(present) {
                ensure!(
                    values.is_some() == present
                        && values.as_ref().is_none_or(|v| v.len() == count
                            && v.iter().flatten().all(|v| v.is_finite() && v.abs() <= 1e6)),
                    "Invalid morph vertex deltas"
                );
            }
            Ok(fields)
        })
        .collect()
}

impl Input {
    pub(crate) fn bytes(&self) -> usize {
        self.vertices.len() * std::mem::size_of::<Vertex>()
            + self.indices.len() * 4
            + self.tangents.as_ref().map_or(0, |t| t.len() * 16)
            + self
                .skin
                .as_ref()
                .map_or(0, crate::model_skin::Influences::bytes)
            + self
                .targets
                .iter()
                .flatten()
                .flatten()
                .map(|d| d.len() * 12)
                .sum::<usize>()
    }

    pub(crate) fn geometry(
        &self,
        weights: &[f32],
        palette: &[glam::Mat4],
        limit: usize,
        tangent_work: &mut usize,
    ) -> Result<(Vec<Vertex>, Vec<u32>)> {
        ensure!(
            self.targets.len() == weights.len()
                && weights.iter().copied().all(weight_valid)
                && self.indices.len() <= limit,
            "Morph geometry exceeds budget or has invalid weights"
        );
        let mut vertices = self.vertices.clone();
        let mut tangents = self.tangents.clone();
        let skin = if palette.is_empty() {
            None
        } else {
            Some(
                self.skin
                    .as_ref()
                    .context("Skinned primitive has no vertex influences")?,
            )
        };
        let mut handedness = skin
            .filter(|_| tangents.is_some())
            .map(|_| Vec::with_capacity(vertices.len()));
        for (i, vertex) in vertices.iter_mut().enumerate() {
            let mut position = Vec3::from(vertex.position);
            let mut normal = Vec3::from(vertex.normal);
            let mut tangent = tangents
                .as_ref()
                .map_or(Vec3::ZERO, |t| Vec3::from_slice(&t[i]));
            for ([p, n, t], &weight) in self.targets.iter().zip(weights) {
                if weight == 0. {
                    continue;
                }
                if let Some(p) = p {
                    position += Vec3::from(p[i]) * weight;
                }
                if let Some(n) = n {
                    normal += Vec3::from(n[i]) * weight;
                }
                if let Some(t) = t {
                    tangent += Vec3::from(t[i]) * weight;
                }
            }
            if let Some(skin) = skin {
                let (p, n, t, sign) = skin.deform(i, palette, position, normal, tangent);
                (position, normal, tangent) = (p, n, t);
                if let Some(handedness) = &mut handedness {
                    handedness.push(sign);
                }
            }
            ensure!(
                position.is_finite() && position.abs().max_element() <= 1e12,
                "Deformed vertex exceeds supported range"
            );
            vertex.position = position.to_array();
            vertex.normal = normal.normalize_or(Vec3::from(vertex.normal)).to_array();
            if let Some(tangents) = &mut tangents {
                tangents[i][..3].copy_from_slice(&tangent.to_array());
            }
        }
        let (vertices, indices) = crate::model_tangent::prepare(
            vertices,
            self.indices.clone(),
            self.flat,
            tangents,
            self.normal_mapped,
            limit,
            tangent_work,
        )?;
        // Tangent and flat-normal seams may split differently in another pose.
        // A vertex per corner keeps the resident index buffer and triangle IDs fixed.
        let corners = indices
            .iter()
            .zip(&self.indices)
            .map(|(&i, &original)| {
                let mut vertex = vertices[i as usize].clone();
                if let Some(handedness) = &handedness {
                    vertex.tangent[3] *= handedness[original as usize];
                }
                vertex
            })
            .collect();
        Ok((corners, (0..indices.len() as u32).collect()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offsets_position_normal_and_tangent_before_preparing_triangles() {
        let vertices = [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]].map(|position| Vertex {
            position,
            normal: [0., 0., 1.],
            tangent: [1., 0., 0., -1.],
            uv: [0.; 2],
            map_uvs: [[0.; 2]; 3],
            normal_uv: [0.; 2],
            color: [1.; 4],
        });
        let input = Input {
            vertices: vertices.to_vec(),
            indices: vec![0, 1, 2],
            flat: false,
            normal_mapped: true,
            tangents: Some(vec![[1., 0., 0., -1.]; 3]),
            targets: vec![[
                Some(vec![[0., 0., 1.]; 3]),
                Some(vec![[0., 2., 0.]; 3]),
                Some(vec![[0., 2., 0.]; 3]),
            ]],
            skin: None,
        };
        let (vertices, indices) = input.geometry(&[0.5], &[], 3, &mut 0).unwrap();
        assert_eq!(indices, [0, 1, 2]);
        assert_eq!(vertices[0].position, [0., 0., 0.5]);
        assert!(
            Vec3::from(vertices[0].normal).abs_diff_eq(Vec3::new(0., 1., 1.).normalize(), 1e-6)
        );
        assert!(
            Vec3::from_slice(&vertices[0].tangent)
                .abs_diff_eq(Vec3::new(1., 0.5, -0.5).normalize(), 1e-6)
        );
        assert_eq!(vertices[0].tangent[3], -1.);
    }
}
