//! Convert FBX blend channels and in-between shapes into glTF morph targets.
use super::Budget;
use crate::model_asset::mesh::{Mesh, MorphTarget};
use crate::model_morph::{MAX_DELTA_ROWS, MAX_TARGETS, weight_valid};
use anyhow::{Result, ensure};
use std::collections::{BTreeMap, HashMap};
use ufbx::BakedKeyFlags;

pub(super) struct BlendShapes<'a> {
    channels: Vec<&'a ufbx::BlendChannel>,
    rows: usize,
}

impl<'a> BlendShapes<'a> {
    pub(super) fn read(mesh: &'a ufbx::Mesh) -> Result<Option<Self>> {
        let mut channels = Vec::new();
        let mut count = 0;
        let mut rows = 0;
        for deformer in &mesh.blend_deformers {
            for channel in &deformer.channels {
                if channel.keyframes.is_empty() {
                    continue;
                }
                count += channel.keyframes.len();
                ensure!(count <= MAX_TARGETS, "FBX blend shape count exceeds budget");
                for key in &channel.keyframes {
                    let shape = &key.shape;
                    ensure!(
                        key.target_weight.is_finite()
                            && weight_valid(key.effective_weight as f32)
                            && shape.offset_vertices.len() == shape.position_offsets.len()
                            && (shape.normal_offsets.is_empty()
                                || shape.normal_offsets.len() == shape.position_offsets.len())
                            && shape
                                .offset_vertices
                                .iter()
                                .all(|&index| (index as usize) < mesh.num_vertices),
                        "Invalid FBX blend shape"
                    );
                    rows += 1 + usize::from(
                        !shape.normal_offsets.is_empty() && mesh.vertex_normal.exists,
                    );
                }
                channels.push(channel);
            }
        }
        Ok((count != 0).then_some(Self { channels, rows }))
    }

    pub(super) fn defaults(&self) -> impl Iterator<Item = f32> + '_ {
        self.channels
            .iter()
            .flat_map(|channel| channel.keyframes.iter())
            .map(|key| key.effective_weight as f32)
    }

    pub(super) fn count(&self) -> usize {
        self.channels
            .iter()
            .map(|channel| channel.keyframes.len())
            .sum()
    }

    pub(super) fn targets(&self, normals: bool) -> Vec<MorphTarget> {
        self.channels
            .iter()
            .flat_map(|channel| channel.keyframes.iter())
            .map(|key| MorphTarget {
                normals: (normals && !key.shape.normal_offsets.is_empty()).then(Vec::new),
                ..Default::default()
            })
            .collect()
    }

    pub(super) fn push_deltas(
        &self,
        mesh: &mut Mesh,
        point: usize,
        budget: &mut Budget,
    ) -> Result<()> {
        budget.morph_rows += self.rows;
        ensure!(
            budget.morph_rows <= MAX_DELTA_ROWS,
            "FBX morph delta budget exceeded"
        );
        for (target, key) in mesh.morph_targets.iter_mut().zip(
            self.channels
                .iter()
                .flat_map(|channel| channel.keyframes.iter()),
        ) {
            let shape = &key.shape;
            let offset = ufbx::get_blend_shape_offset_index(shape, point) as usize;
            let weight = shape.offset_weights.get(offset).copied().unwrap_or(1.0);
            let weighted = |values: &[ufbx::Vec3]| {
                values.get(offset).map_or([0.; 3], |value| {
                    [
                        (value.x * weight) as f32,
                        (value.y * weight) as f32,
                        (value.z * weight) as f32,
                    ]
                })
            };
            target.positions.push(weighted(&shape.position_offsets));
            if let Some(normals) = &mut target.normals {
                normals.push(weighted(&shape.normal_offsets));
            }
        }
        Ok(())
    }

    pub(super) fn samples(
        &self,
        properties: &HashMap<u32, &[ufbx::BakedVec3]>,
        interval: [f64; 2],
        limit: usize,
    ) -> Result<Option<(Vec<f32>, Vec<f32>)>> {
        let channels: Vec<_> = self
            .channels
            .iter()
            .map(|channel| {
                (
                    *channel,
                    properties
                        .get(&channel.element.element_id)
                        .copied()
                        .filter(|keys| !keys.is_empty()),
                )
            })
            .collect();
        if channels.iter().all(|(_, keys)| keys.is_none()) {
            return Ok(None);
        }
        let [start, end] = interval;
        let mut times = BTreeMap::<u32, f64>::new();
        let mut add = |time: f64| -> Result<()> {
            // Clip-local seconds are nonnegative. Float bits sort in time order.
            let seconds = ((time - start) as f32).to_bits();
            times
                .entry(seconds)
                .and_modify(|last| *last = last.max(time))
                .or_insert(time);
            ensure!(
                times.len() <= limit,
                "FBX morph animation exceeds key budget"
            );
            Ok(())
        };
        add(start)?;
        add(end)?;
        for (channel, keys) in channels
            .iter()
            .filter_map(|&(channel, keys)| Some((channel, keys?)))
        {
            for key in keys {
                if key.time > start && key.time < end {
                    add(key.time)?;
                }
            }
            for pair in keys.windows(2) {
                let [a, b] = [&pair[0], &pair[1]];
                if a.flags.has_any(BakedKeyFlags::STEP_LEFT)
                    || b.flags.has_any(BakedKeyFlags::STEP_RIGHT)
                {
                    continue;
                }
                let from = a.value.x * 0.01;
                let to = b.value.x * 0.01;
                // Split linear curve segments wherever the active shapes change.
                for threshold in
                    std::iter::once(0.0).chain(channel.keyframes.iter().map(|k| k.target_weight))
                {
                    if threshold > from.min(to) && threshold < from.max(to) {
                        let time = a.time + (b.time - a.time) * (threshold - from) / (to - from);
                        if time > start && time < end {
                            add(time)?;
                        }
                    }
                }
            }
        }
        let mut values = Vec::with_capacity(times.len() * self.count());
        for &time in times.values() {
            for &(channel, keys) in &channels {
                if let Some(keys) = keys {
                    let weight = ufbx::evaluate_baked_vec3(keys, time).x * 0.01;
                    let end = values.len() + channel.keyframes.len();
                    let start = values.len();
                    values.resize(end, 0.);
                    coefficients(&channel.keyframes, weight, &mut values[start..]);
                } else {
                    values.extend(
                        channel
                            .keyframes
                            .iter()
                            .map(|key| key.effective_weight as f32),
                    );
                }
            }
        }
        ensure!(
            values.iter().copied().all(weight_valid),
            "Invalid FBX morph animation weight"
        );
        Ok(Some((
            times.into_keys().map(f32::from_bits).collect(),
            values,
        )))
    }
}

fn coefficients(keys: &[ufbx::BlendKeyframe], weight: f64, output: &mut [f32]) {
    let split = keys.partition_point(|key| key.target_weight < 0.0);
    let (first, end, forward) = if weight > 0.0 {
        (split, keys.len(), true)
    } else {
        (0, split, false)
    };
    let mut previous = None;
    let mut next = None;
    for offset in 0..end - first {
        let index = if forward {
            first + offset
        } else {
            end - 1 - offset
        };
        previous = next;
        next = Some(index);
        let target = keys[index].target_weight;
        if (forward && target > weight) || (!forward && target < weight) {
            break;
        }
    }
    let a = previous.map_or(0.0, |index| keys[index].target_weight);
    let b = next.map_or(0.0, |index| keys[index].target_weight);
    if a != b {
        let fraction = (weight - a) / (b - a);
        if let Some(index) = previous {
            output[index] = (1.0 - fraction) as f32;
        }
        if let Some(index) = next {
            output[index] = fraction as f32;
        }
    }
}
