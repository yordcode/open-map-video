//! Read COLLADA bind matrices and control-point influences.
use super::accessor::{Accessor, input};
use super::{Ids, Xml, child, children, fixed, matrix_values, number, required, text};
use crate::model_skin::{MAX_INFLUENCE_ROWS, MAX_JOINTS, MAX_SETS, VertexInfluences};
use anyhow::{Context, Result, ensure};
use glam::{DMat4, DVec4};
use roxmltree::NodeId;
use std::{collections::HashMap, str::FromStr};

const PACKED_LIMIT: usize = 8_000_000;
const POINT_LIMIT: usize = crate::model_asset::mesh::VERTEX_LIMIT;

pub(super) struct Skin<'a, 'input> {
    pub id: NodeId,
    pub source: Xml<'a, 'input>,
    pub joints: Vec<&'a str>,
    pub names_are_ids: bool,
    pub bind_matrices: Vec<[f32; 16]>,
    pub weights: Weights,
}

impl<'a, 'input> Skin<'a, 'input> {
    pub(super) fn read(controller: Xml<'a, 'input>, ids: &Ids<'a, 'input>) -> Result<Self> {
        let skin = child(controller, "skin").context("Unsupported COLLADA controller")?;
        let source = ids
            .get(super::local_id(required(skin, "source")?)?)
            .copied()
            .filter(|source| source.has_tag_name("geometry") || source.has_tag_name("controller"))
            .context("Missing COLLADA skin source")?;
        let bind_shape = match child(skin, "bind_shape_matrix") {
            Some(node) => affine(&fixed::<16>(node)?)?,
            None => DMat4::IDENTITY,
        };
        let joints = child(skin, "joints").context("COLLADA skin lacks joints")?;
        let (_, joint_source) = input(joints, "JOINT", ids)?;
        let name_data = Accessor::read(joint_source, ids, 1, MAX_JOINTS)?;
        let names_are_ids = name_data.array.has_tag_name("IDREF_array");
        let joint_names = name_data.names()?;
        let by_name: HashMap<_, _> = joint_names
            .iter()
            .enumerate()
            .map(|(index, &name)| (name, index as u16))
            .collect();
        ensure!(
            by_name.len() == joint_names.len(),
            "Duplicate COLLADA skin joint name"
        );
        let (_, matrix_source) = input(joints, "INV_BIND_MATRIX", ids)?;
        let matrices = Accessor::read(matrix_source, ids, 16, MAX_JOINTS)?;
        ensure!(
            matrices.array.has_tag_name("float_array") && matrices.count == joint_names.len(),
            "COLLADA inverse bind matrices must match the skin joints"
        );
        let bind_matrices = matrices
            .values(16, parse::<f64>)?
            .as_chunks::<16>()
            .0
            .iter()
            .map(|values| matrix_values(affine(values)? * bind_shape))
            .collect::<Result<Vec<_>>>()?;
        let weights = Weights::read(skin, ids, &by_name)?;
        let mut bind_matrices = bind_matrices;
        if weights.fallback {
            ensure!(
                bind_matrices.len() < MAX_JOINTS,
                "COLLADA skin exceeds joint budget"
            );
            bind_matrices.push(matrix_values(bind_shape)?);
        }
        Ok(Self {
            id: controller.id(),
            source,
            joints: joint_names,
            names_are_ids,
            bind_matrices,
            weights,
        })
    }

    pub(super) fn has_bind_shape_joint(&self) -> bool {
        self.weights.fallback
    }
}

pub(super) struct Weights {
    pub sets: usize,
    ends: Vec<usize>,
    influences: Vec<(u16, f32)>,
    fallback: bool,
}

impl Weights {
    fn read<'a, 'input>(
        skin: Xml<'a, 'input>,
        ids: &Ids<'a, 'input>,
        joints: &HashMap<&str, u16>,
    ) -> Result<Self> {
        let vertex_weights =
            child(skin, "vertex_weights").context("COLLADA skin lacks vertex weights")?;
        let (joint_offset, joint_source) = input(vertex_weights, "JOINT", ids)?;
        let (weight_offset, weight_source) = input(vertex_weights, "WEIGHT", ids)?;
        let width = children(vertex_weights, "input").try_fold(0, |width, input| {
            let offset = number(input, "offset", 0)?;
            ensure!(offset < 32, "Invalid COLLADA vertex weight offset");
            Ok::<_, anyhow::Error>(width.max(offset + 1))
        })?;
        let names = Accessor::read(joint_source, ids, 1, MAX_JOINTS)?.names()?;
        let remap = names
            .iter()
            .map(|name| {
                joints
                    .get(name)
                    .copied()
                    .context("Unknown COLLADA vertex weight joint")
            })
            .collect::<Result<Vec<_>>>()?;
        let weights = Accessor::read(weight_source, ids, 1, PACKED_LIMIT)?;
        ensure!(
            weights.array.has_tag_name("float_array"),
            "Invalid COLLADA weight array"
        );
        let weights = weights.values(1, parse::<f64>)?;
        let count = number(vertex_weights, "count", 0)?;
        ensure!(
            (1..=POINT_LIMIT).contains(&count),
            "Invalid COLLADA vertex weight count"
        );
        let counts =
            child(vertex_weights, "vcount").context("Missing COLLADA vertex weight counts")?;
        let packed = child(vertex_weights, "v").context("Missing COLLADA vertex weight indices")?;
        let mut counts = text(counts).split_ascii_whitespace();
        let mut packed = text(packed).split_ascii_whitespace();
        let mut ends = Vec::with_capacity(count + 1);
        ends.push(0);
        let mut influences = Vec::new();
        let mut fallback = false;
        let mut largest = 1;
        let mut total = 0usize;
        for _ in 0..count {
            let length: usize = parse(counts.next())?;
            total = total.saturating_add(length.saturating_mul(width));
            ensure!(
                total <= PACKED_LIMIT,
                "COLLADA vertex weight indices exceed budget"
            );
            let mut merged = [(0u16, 0.0f64); MAX_SETS * 4];
            let mut size = 0;
            for _ in 0..length {
                let (mut joint, mut weight) = (0, 0);
                for column in 0..width {
                    let value: i32 = parse(packed.next())?;
                    if column == joint_offset {
                        joint = value;
                    }
                    if column == weight_offset {
                        weight = value;
                    }
                }
                let joint = if joint == -1 {
                    joints.len() as u16
                } else {
                    *remap
                        .get(joint as usize)
                        .context("Invalid COLLADA joint index")?
                };
                let weight = *weights
                    .get(weight as usize)
                    .context("Invalid COLLADA weight index")?;
                ensure!(
                    weight.is_finite() && weight >= 0.,
                    "Invalid COLLADA skin weight"
                );
                if weight == 0. {
                    continue;
                }
                if let Some((_, sum)) = merged[..size].iter_mut().find(|(index, _)| *index == joint)
                {
                    *sum += weight;
                } else {
                    ensure!(
                        size < merged.len(),
                        "COLLADA vertex exceeds sixteen joint influences"
                    );
                    merged[size] = (joint, weight);
                    size += 1;
                }
            }
            if size == 0 {
                merged[0] = (joints.len() as u16, 1.);
                size = 1;
            }
            ensure!(
                influences.len() + size <= MAX_INFLUENCE_ROWS,
                "COLLADA control-point influences exceed budget"
            );
            let sum: f64 = merged[..size].iter().map(|(_, weight)| weight).sum();
            ensure!(sum.is_finite(), "Nonfinite COLLADA skin weight sum");
            for &(joint, weight) in &merged[..size] {
                fallback |= usize::from(joint) == joints.len();
                influences.push((joint, (weight / sum) as f32));
            }
            largest = largest.max(size);
            ends.push(influences.len());
        }
        ensure!(
            counts.next().is_none() && packed.next().is_none(),
            "COLLADA skin weight counts differ from data"
        );
        Ok(Self {
            sets: largest.div_ceil(4),
            ends,
            influences,
            fallback,
        })
    }

    pub(super) fn len(&self) -> usize {
        self.ends.len() - 1
    }

    pub(super) fn rows(&self, point: usize) -> Result<[VertexInfluences; MAX_SETS]> {
        let range = self
            .ends
            .get(point..point + 2)
            .context("Missing COLLADA control-point weights")?;
        let mut rows = [([0; 4], [0.; 4]); MAX_SETS];
        for (i, &(joint, weight)) in self.influences[range[0]..range[1]].iter().enumerate() {
            rows[i / 4].0[i % 4] = joint;
            rows[i / 4].1[i % 4] = weight;
        }
        Ok(rows)
    }
}

fn parse<T: FromStr>(token: Option<&str>) -> Result<T> {
    token
        .context("Truncated COLLADA skin data")?
        .parse()
        .ok()
        .context("Invalid COLLADA skin value")
}

fn affine(values: &[f64; 16]) -> Result<DMat4> {
    let matrix = DMat4::from_cols_array(values).transpose();
    ensure!(
        matrix.is_finite() && matrix.row(3) == DVec4::W,
        "Invalid COLLADA bind matrix"
    );
    Ok(matrix)
}
