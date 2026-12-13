//! glTF joint palettes and linear-blend skinning in selected-scene space.
use anyhow::{Context, Result, ensure};
use glam::{Mat3, Mat4, Vec3};
use gltf::{
    Accessor,
    accessor::{DataType, Dimensions},
};
use std::{collections::HashSet, sync::Arc};

pub(crate) const MAX_JOINTS: usize = 1024;
pub(crate) const MAX_SETS: usize = 4;
pub(crate) const MAX_SKINS: usize = 256;
pub(crate) const MAX_INFLUENCE_ROWS: usize = 2_000_000;

#[derive(Debug, PartialEq)]
pub(crate) struct Skin(Vec<(usize, Mat4)>);

impl Skin {
    pub fn joint_count(&self) -> usize {
        self.0.len()
    }

    pub fn palette(&self, world: impl Fn(usize) -> Option<Mat4>) -> Result<Vec<Mat4>> {
        self.0
            .iter()
            .map(|&(joint, inverse)| {
                let value = world(joint)
                    .context("Skin joint is missing from the selected scene")?
                    * inverse;
                ensure!(affine(value), "Invalid skin joint transform");
                Ok(value)
            })
            .collect()
    }
}

fn affine(value: Mat4) -> bool {
    value.is_finite()
        && value.x_axis.w == 0.
        && value.y_axis.w == 0.
        && value.z_axis.w == 0.
        && value.w_axis.w == 1.
        && value.to_cols_array().iter().all(|v| v.abs() <= 1e12)
}

pub(crate) fn read(document: &gltf::Document, buffers: &[Vec<u8>]) -> Result<Vec<Arc<Skin>>> {
    ensure!(
        document.skins().len() <= MAX_SKINS,
        "Skin count exceeds budget"
    );
    document
        .skins()
        .map(|skin| {
            let count = skin.joints().len();
            ensure!(
                (1..=MAX_JOINTS).contains(&count),
                "Invalid skin joint count"
            );
            let mut used = HashSet::with_capacity(count);
            let joints = skin.joints().map(|joint| joint.index()).collect::<Vec<_>>();
            ensure!(
                joints.iter().all(|joint| used.insert(*joint)),
                "Duplicate joint in skin"
            );
            let matrices = if let Some(accessor) = skin.inverse_bind_matrices() {
                ensure!(
                    valid(&accessor, Dimensions::Mat4, &[DataType::F32], false)
                        && accessor.count() >= count,
                    "Invalid inverse bind matrix accessor"
                );
                let reader = skin.reader(|buffer| buffers.get(buffer.index()).map(Vec::as_slice));
                reader
                    .read_inverse_bind_matrices()
                    .context("Missing inverse bind matrices")?
                    .take(count)
                    .map(|m| Mat4::from_cols_array_2d(&m))
                    .collect()
            } else {
                vec![Mat4::IDENTITY; count]
            };
            ensure!(
                matrices.len() == count && matrices.iter().copied().all(affine),
                "Invalid inverse bind matrices"
            );
            Ok(Arc::new(Skin(joints.into_iter().zip(matrices).collect())))
        })
        .collect()
}

fn valid(accessor: &Accessor<'_>, shape: Dimensions, types: &[DataType], normalized: bool) -> bool {
    accessor.dimensions() == shape
        && types.contains(&accessor.data_type())
        && accessor.normalized() == normalized
}

pub(crate) type VertexInfluences = ([u16; 4], [f32; 4]);

pub(crate) struct Influences(Vec<Vec<VertexInfluences>>);

impl Influences {
    pub fn read(
        primitive: &gltf::Primitive<'_>,
        buffers: &[Vec<u8>],
        vertices: usize,
        budget: &mut usize,
    ) -> Result<Option<Self>> {
        let mut sets = [false; MAX_SETS];
        for (semantic, _) in primitive.attributes() {
            if let gltf::Semantic::Joints(set) | gltf::Semantic::Weights(set) = semantic {
                *sets
                    .get_mut(set as usize)
                    .context("Skin weight set count exceeds budget")? = true;
            }
        }
        let count = sets.into_iter().take_while(|&set| set).count();
        ensure!(
            sets[count..].iter().all(|&set| !set),
            "Skin weight sets must be consecutive"
        );
        if count == 0 {
            return Ok(None);
        }
        *budget = budget
            .checked_sub(vertices * count)
            .context("Skin influence data exceeds budget")?;
        let reader = primitive.reader(|buffer| buffers.get(buffer.index()).map(Vec::as_slice));
        let mut data = Vec::with_capacity(count);
        for set in 0..count as u32 {
            let joints = primitive
                .get(&gltf::Semantic::Joints(set))
                .context("Missing skin joint set")?;
            let weights = primitive
                .get(&gltf::Semantic::Weights(set))
                .context("Missing skin weight set")?;
            ensure!(
                valid(
                    &joints,
                    Dimensions::Vec4,
                    &[DataType::U8, DataType::U16],
                    false
                ) && (valid(&weights, Dimensions::Vec4, &[DataType::F32], false)
                    || valid(
                        &weights,
                        Dimensions::Vec4,
                        &[DataType::U8, DataType::U16],
                        true
                    )),
                "Invalid skin joint or weight accessor"
            );
            let joints = reader
                .read_joints(set)
                .context("Unreadable skin joint set")?
                .into_u16();
            let weights = reader
                .read_weights(set)
                .context("Unreadable skin weight set")?
                .into_f32();
            ensure!(
                joints.len() == vertices && weights.len() == vertices,
                "Invalid skin attribute count"
            );
            data.push(joints.zip(weights).collect::<Vec<_>>());
        }
        // Normalize quantized or rounded weights once. A zero-sum vertex has no bind pose.
        for i in 0..vertices {
            let mut written = 0;
            let mut unique = [0u16; MAX_SETS * 4];
            let mut sum = 0f32;
            for (joints, weights) in data.iter().map(|set| &set[i]) {
                for (&joint, &weight) in joints.iter().zip(weights) {
                    ensure!(
                        weight.is_finite() && (0. ..=1.).contains(&weight),
                        "Invalid skin vertex weight"
                    );
                    if weight > 0. {
                        ensure!(
                            !unique[..written].contains(&joint),
                            "Duplicate nonzero joint weight"
                        );
                        unique[written] = joint;
                        written += 1;
                        sum += weight;
                    }
                }
            }
            ensure!(sum >= 1e-8, "Skin vertex weights have zero total");
            for set in &mut data {
                for weight in &mut set[i].1 {
                    *weight /= sum;
                }
            }
        }
        Ok(Some(Self(data)))
    }

    pub fn bytes(&self) -> usize {
        self.influence_rows() * std::mem::size_of::<VertexInfluences>()
    }

    pub fn influence_rows(&self) -> usize {
        self.0.iter().map(Vec::len).sum()
    }

    pub fn validate_joints(&self, count: usize) -> Result<()> {
        ensure!(
            self.0
                .iter()
                .flatten()
                .all(|(joints, _)| joints.iter().all(|&joint| usize::from(joint) < count)),
            "Vertex references a joint outside its skin"
        );
        Ok(())
    }

    pub fn deform(
        &self,
        i: usize,
        palette: &[Mat4],
        position: Vec3,
        normal: Vec3,
        tangent: Vec3,
    ) -> (Vec3, Vec3, Vec3, f32) {
        let mut blend = Mat4::ZERO;
        for set in &self.0 {
            let (joints, weights) = set[i];
            for (joint, weight) in joints.into_iter().zip(weights) {
                if weight > 0. {
                    blend += palette[usize::from(joint)] * weight;
                }
            }
        }
        let basis = Mat3::from_mat4(blend);
        let det = basis.determinant();
        // Opposing joints can collapse a vertex even though all joint transforms are valid.
        let transformed_normal = if det.is_finite() && det.abs() > 1e-12 {
            basis.inverse().transpose() * normal
        } else {
            basis * normal
        };
        let transformed_tangent = basis * tangent;
        (
            (blend * position.extend(1.)).truncate(),
            transformed_normal.normalize_or(normal),
            transformed_tangent.normalize_or(tangent),
            if det < 0. { -1. } else { 1. },
        )
    }
}
