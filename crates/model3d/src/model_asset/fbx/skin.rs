//! Convert FBX control-point weights and bind poses to portable glTF skins.
use super::{Document, matrix};
use crate::model_skin::{MAX_JOINTS, MAX_SETS, VertexInfluences};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::collections::HashSet;

pub(super) struct Skin<'a> {
    deformer: &'a ufbx::SkinDeformer,
    fallback: Option<&'a ufbx::Node>,
    pub(super) sets: usize,
}

impl<'a> Skin<'a> {
    pub(super) fn read(mesh: &'a ufbx::Mesh) -> Result<Option<Self>> {
        let Some(deformer) = mesh.skin_deformers.first() else {
            return Ok(None);
        };
        ensure!(
            mesh.skin_deformers.len() == 1,
            "Multiple FBX skins on one mesh are unsupported"
        );
        ensure!(
            deformer.vertices.len() == mesh.num_vertices && !deformer.clusters.is_empty(),
            "Invalid FBX skin vertex or joint count"
        );
        ensure!(
            deformer
                .vertices
                .iter()
                .all(|vertex| vertex.dq_weight == 0.0),
            "FBX dual-quaternion skinning cannot be converted to linear weights"
        );
        let mut needs_fallback = false;
        let mut most = 0usize;
        for vertex in &deformer.vertices {
            let weights = weights(deformer, vertex)?;
            let mut count = 0;
            for weight in weights {
                ensure!(
                    weight.weight.is_finite() && weight.weight >= 0.0,
                    "Invalid FBX skin weight"
                );
                count += usize::from(weight.weight > 0.0);
            }
            if count == 0 {
                needs_fallback = true;
            }
            most = most.max(count);
        }
        let fallback = if needs_fallback {
            // This is also the mesh transform used by ufbx for unweighted control points.
            Some(
                mesh.element
                    .instances
                    .first()
                    .context("FBX skin has no mesh instance")?
                    .as_ref(),
            )
        } else {
            None
        };
        ensure!(
            deformer.clusters.len() + usize::from(fallback.is_some()) <= MAX_JOINTS,
            "FBX skin exceeds joint budget"
        );
        ensure!(
            most <= MAX_SETS * 4,
            "FBX vertex exceeds sixteen joint influences"
        );
        Ok(Some(Self {
            deformer,
            fallback,
            sets: most.max(1).div_ceil(4),
        }))
    }

    pub(super) fn rows(&self, vertex: usize) -> Result<[VertexInfluences; MAX_SETS]> {
        let vertex = self
            .deformer
            .vertices
            .get(vertex)
            .context("Missing FBX skin control point")?;
        let weights = weights(self.deformer, vertex)?;
        let mut output = [([0; 4], [0.0; 4]); MAX_SETS];
        let sum = weights.iter().map(|weight| weight.weight).sum::<f64>();
        ensure!(sum.is_finite(), "FBX skin weight sum is nonfinite");
        if sum == 0.0 {
            ensure!(
                self.fallback.is_some(),
                "Unweighted FBX vertex has no fallback transform"
            );
            output[0].0[0] = self.deformer.clusters.len() as u16;
            output[0].1[0] = 1.0;
        } else {
            for (i, weight) in weights
                .iter()
                .filter(|weight| weight.weight > 0.0)
                .enumerate()
            {
                ensure!(
                    (weight.cluster_index as usize) < self.deformer.clusters.len(),
                    "Unknown FBX skin cluster"
                );
                output[i / 4].0[i % 4] = weight.cluster_index as u16;
                output[i / 4].1[i % 4] = (weight.weight / sum) as f32;
            }
        }
        Ok(output)
    }

    pub(super) fn linked_nodes(&self) -> impl Iterator<Item = &'a ufbx::Node> + '_ {
        (&self.deformer.clusters)
            .into_iter()
            .filter_map(|cluster| cluster.bone_node.as_deref())
            .chain(self.fallback)
    }

    pub(super) fn write(
        &self,
        document: &mut Document,
        nodes: &mut Vec<Value>,
        index: &[Option<usize>],
    ) -> Result<usize> {
        let mut joints = Vec::new();
        let mut matrices = Vec::new();
        let mut seen = HashSet::new();
        let target = |node: &ufbx::Node| {
            index[node.element.typed_id as usize].context("Missing FBX joint in the retained scene")
        };
        for cluster in &self.deformer.clusters {
            let bone = target(
                cluster
                    .bone_node
                    .as_deref()
                    .context("FBX skin cluster has no bone")?,
            )?;
            // Distinct clusters may share a bone but have different bind matrices.
            let joint = if seen.insert(bone) {
                bone
            } else {
                alias(nodes, bone)?
            };
            joints.push(joint);
            matrices.push(matrix(cluster.geometry_to_bone)?);
        }
        if let Some(fallback) = self.fallback {
            joints.push(alias(nodes, target(fallback)?)?);
            matrices.push(glam::Mat4::IDENTITY.to_cols_array());
        }
        document.skin(&joints, &matrices)
    }
}

fn weights<'a>(
    deformer: &'a ufbx::SkinDeformer,
    vertex: &ufbx::SkinVertex,
) -> Result<&'a [ufbx::SkinWeight]> {
    let start = vertex.weight_begin as usize;
    deformer
        .weights
        .get(start..start + vertex.num_weights as usize)
        .context("Invalid FBX control-point weight range")
}

fn alias(nodes: &mut Vec<Value>, parent: usize) -> Result<usize> {
    let index = nodes.len();
    ensure!(
        index < super::animation::NODE_LIMIT,
        "FBX skin exceeds node budget"
    );
    let parent = nodes[parent].as_object_mut().unwrap();
    parent
        .entry("children")
        .or_insert_with(|| json!([]))
        .as_array_mut()
        .unwrap()
        .push(json!(index));
    nodes.push(json!({"name":"Skin joint"}));
    Ok(index)
}
