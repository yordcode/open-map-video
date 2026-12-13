//! Validated absolute-time animation of glTF transforms and morph weights.
use crate::model_asset::Instance;
use anyhow::{Context, Result, bail, ensure};
use glam::{Mat4, Quat, Vec3};
pub(crate) const MAX_KEYS: usize = 100_000;
pub(crate) const MAX_OUTPUT_ROWS: usize = 300_000;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Property {
    Translation,
    Rotation,
    Scale,
    Weight(usize),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Interpolation {
    Step,
    Linear,
    CubicSpline,
}
#[derive(Clone, Copy, Debug)]
struct Trs {
    translation: Vec3,
    rotation: Quat,
    scale: Vec3,
}
#[derive(Clone, Debug)]
struct Node {
    parent: Option<usize>,
    local: Mat4,
    trs: Option<Trs>,
}
#[derive(Clone, Debug)]
struct Channel {
    node: usize,
    property: Property,
    interpolation: Interpolation,
    times: Vec<f32>,
    values: Vec<[f32; 4]>,
}
#[derive(Clone, Debug)]
pub struct Clip {
    pub name: String,
    pub duration: f32,
    channels: Vec<Channel>,
}
#[derive(Clone, Debug)]
pub struct Animations {
    clips: Vec<Clip>,
    nodes: Vec<Node>,
    order: Vec<usize>,
}
fn quaternion(value: [f32; 4]) -> Result<Quat> {
    ensure!(
        value.iter().all(|v| v.is_finite()),
        "Nonfinite animation quaternion"
    );
    let norm = value
        .iter()
        .map(|v| (*v as f64).powi(2))
        .sum::<f64>()
        .sqrt();
    ensure!(
        norm.is_finite() && norm > 1e-12,
        "Zero animation quaternion"
    );
    Ok(Quat::from_array(value.map(|v| (v as f64 / norm) as f32)))
}
impl Channel {
    fn key(&self, index: usize) -> [f32; 4] {
        self.values[if self.interpolation == Interpolation::CubicSpline {
            index * 3 + 1
        } else {
            index
        }]
    }
    fn sample(&self, time: f64) -> Result<[f32; 4]> {
        let first = self.times[0] as f64;
        let last = *self.times.last().unwrap() as f64;
        let mut value = if time <= first {
            self.key(0)
        } else if time >= last {
            self.key(self.times.len() - 1)
        } else {
            let right = self.times.partition_point(|t| *t as f64 <= time);
            let left = right - 1;
            let duration = self.times[right] as f64 - self.times[left] as f64;
            let t = (time - self.times[left] as f64) / duration;
            let a = self.key(left);
            let b = self.key(right);
            match self.interpolation {
                Interpolation::Step => a,
                Interpolation::Linear if self.property == Property::Rotation => {
                    quaternion(a)?.slerp(quaternion(b)?, t as f32).to_array()
                }
                Interpolation::Linear => std::array::from_fn(|axis| {
                    ((1. - t) * a[axis] as f64 + t * b[axis] as f64) as f32
                }),
                Interpolation::CubicSpline => {
                    let out_tangent = self.values[left * 3 + 2];
                    let in_tangent = self.values[right * 3];
                    let t2 = t * t;
                    let t3 = t2 * t;
                    std::array::from_fn(|axis| {
                        ((2. * t3 - 3. * t2 + 1.) * a[axis] as f64
                            + (t3 - 2. * t2 + t) * duration * out_tangent[axis] as f64
                            + (-2. * t3 + 3. * t2) * b[axis] as f64
                            + (t3 - t2) * duration * in_tangent[axis] as f64)
                            as f32
                    })
                }
            }
        };
        ensure!(
            value.iter().all(|v| v.is_finite()),
            "Animation interpolation overflow"
        );
        if self.property == Property::Rotation {
            value = quaternion(value)?.to_array();
        }
        Ok(value)
    }
}
impl Animations {
    pub fn clips(&self) -> &[Clip] {
        &self.clips
    }

    pub fn decoded_bytes(&self) -> usize {
        self.nodes.capacity() * std::mem::size_of::<Node>()
            + self.order.capacity() * std::mem::size_of::<usize>()
            + self.clips.capacity() * std::mem::size_of::<Clip>()
            + self
                .clips
                .iter()
                .map(|clip| {
                    clip.name.capacity()
                        + clip.channels.capacity() * std::mem::size_of::<Channel>()
                        + clip
                            .channels
                            .iter()
                            .map(|channel| {
                                channel.times.capacity() * 4 + channel.values.capacity() * 16
                            })
                            .sum::<usize>()
                })
                .sum::<usize>()
    }
    /// Sample selected-scene instances at an absolute clip time; endpoints hold.
    pub fn sample(&self, clip: usize, time: f64, instances: &[Instance]) -> Result<Vec<Instance>> {
        ensure!(time.is_finite(), "Nonfinite animation time");
        ensure!(instances.len() <= 4096, "Animated instance budget exceeded");
        let clip = self.clips.get(clip).context("Missing animation clip")?;
        let mut local = self.nodes.iter().map(|node| node.local).collect::<Vec<_>>();
        let mut transforms = self.nodes.iter().map(|node| node.trs).collect::<Vec<_>>();
        let mut changed = vec![false; self.nodes.len()];
        let mut weights = vec![Vec::<(usize, f32)>::new(); self.nodes.len()];
        for channel in &clip.channels {
            let value = channel.sample(time)?;
            if let Property::Weight(index) = channel.property {
                ensure!(
                    crate::model_morph::weight_valid(value[0]),
                    "Animated morph weight exceeds budget"
                );
                weights[channel.node].push((index, value[0]));
                continue;
            }
            let trs = transforms[channel.node]
                .as_mut()
                .context("Animation targets a matrix node")?;
            match channel.property {
                Property::Translation => trs.translation = Vec3::from_slice(&value),
                Property::Scale => trs.scale = Vec3::from_slice(&value),
                Property::Rotation => trs.rotation = quaternion(value)?,
                Property::Weight(_) => unreachable!(),
            };
            changed[channel.node] = true;
        }
        for (i, trs) in transforms.iter().enumerate() {
            if changed[i] {
                let trs = trs.context("Missing animated TRS")?;
                local[i] =
                    Mat4::from_scale_rotation_translation(trs.scale, trs.rotation, trs.translation);
            }
        }
        let mut worlds = vec![Mat4::IDENTITY; self.nodes.len()];
        for &i in &self.order {
            worlds[i] = self.nodes[i]
                .parent
                .map_or(local[i], |parent| worlds[parent] * local[i]);
            ensure!(
                worlds[i].is_finite(),
                "Animated hierarchy transform overflow"
            );
        }
        instances
            .iter()
            .map(|instance| {
                let world = *worlds
                    .get(instance.node)
                    .context("Invalid animated instance node")?;
                let mut posed = instance.clone();
                posed.apply_node_pose(world, |joint| worlds.get(joint).copied())?;
                for &(index, weight) in &weights[instance.node] {
                    *posed
                        .weights
                        .get_mut(index)
                        .context("Missing morph target")? = weight;
                }
                Ok(posed)
            })
            .collect()
    }
}
fn order(nodes: &[Node]) -> Result<Vec<usize>> {
    fn visit(
        index: usize,
        nodes: &[Node],
        state: &mut [u8],
        order: &mut Vec<usize>,
        depth: usize,
    ) -> Result<()> {
        ensure!(depth <= 128, "Animation hierarchy exceeds depth 128");
        match state[index] {
            2 => return Ok(()),
            1 => bail!("Cyclic animation node hierarchy"),
            _ => {}
        }
        state[index] = 1;
        if let Some(parent) = nodes[index].parent {
            visit(parent, nodes, state, order, depth + 1)?;
        }
        state[index] = 2;
        order.push(index);
        Ok(())
    }
    let mut output = Vec::with_capacity(nodes.len());
    let mut state = vec![0; nodes.len()];
    for i in 0..nodes.len() {
        visit(i, nodes, &mut state, &mut output, 0)?;
    }
    let mut depths = vec![0usize; nodes.len()];
    for &i in &output {
        depths[i] = nodes[i].parent.map_or(0, |parent| depths[parent] + 1);
        ensure!(depths[i] <= 128, "Animation hierarchy exceeds depth 128");
    }
    Ok(output)
}
pub(crate) fn validate_json(bytes: &[u8]) -> Result<()> {
    let json = if bytes.starts_with(b"glTF") {
        let size = u32::from_le_bytes(
            bytes
                .get(12..16)
                .context("Truncated GLB JSON header")?
                .try_into()?,
        ) as usize;
        bytes
            .get(
                20..20usize
                    .checked_add(size)
                    .context("Animation JSON size overflow")?,
            )
            .context("Truncated animation JSON")?
    } else {
        bytes
    };
    let raw: serde_json::Value = serde_json::from_slice(json)?;
    let no_extensions = |value: &serde_json::Value| {
        value
            .get("extensions")
            .is_none_or(|v| v.as_object().is_some_and(|v| v.is_empty()))
    };
    if let Some(animations) = raw.get("animations").and_then(|v| v.as_array()) {
        ensure!(animations.len() <= 64, "Animation exceeds 64 clip budget");
        for animation in animations {
            ensure!(no_extensions(animation), "Unsupported animation extension");
            for field in ["channels", "samplers"] {
                if let Some(rows) = animation.get(field).and_then(|v| v.as_array()) {
                    for row in rows {
                        ensure!(
                            no_extensions(row) && row.get("target").is_none_or(no_extensions),
                            "Unsupported animation channel/sampler extension"
                        );
                    }
                }
            }
        }
    }
    Ok(())
}
/// Called only after the common loader validates all accessor byte ranges.
pub(crate) fn read(document: &gltf::Document, buffers: &[Vec<u8>]) -> Result<Option<Animations>> {
    if document.animations().len() == 0 {
        return Ok(None);
    }
    ensure!(
        document.animations().len() <= 64,
        "Animation exceeds 64 clip budget"
    );
    ensure!(
        document.nodes().len() <= 8192,
        "Animation exceeds node budget"
    );
    let mut nodes = Vec::with_capacity(document.nodes().len());
    for node in document.nodes() {
        let transform = node.transform();
        let local = Mat4::from_cols_array_2d(&transform.clone().matrix());
        ensure!(
            local.is_finite()
                && local.x_axis.w == 0.
                && local.y_axis.w == 0.
                && local.z_axis.w == 0.
                && local.w_axis.w == 1.,
            "Invalid animation node matrix"
        );
        let trs = match transform {
            gltf::scene::Transform::Matrix { .. } => None,
            gltf::scene::Transform::Decomposed {
                translation,
                rotation,
                scale,
            } => {
                ensure!(
                    translation.iter().chain(&scale).all(|v| v.is_finite()),
                    "Invalid node TRS"
                );
                Some(Trs {
                    translation: Vec3::from(translation),
                    rotation: {
                        let norm = rotation.iter().map(|v| (*v as f64).powi(2)).sum::<f64>();
                        ensure!(
                            (norm - 1.).abs() <= 0.01,
                            "Node quaternion must have unit length"
                        );
                        quaternion(rotation)?
                    },
                    scale: Vec3::from(scale),
                })
            }
        };
        nodes.push(Node {
            parent: None,
            local,
            trs,
        });
    }
    for node in document.nodes() {
        for child in node.children() {
            ensure!(
                nodes[child.index()].parent.replace(node.index()).is_none(),
                "Animation node has multiple parents"
            );
        }
    }
    let order = order(&nodes)?;
    let mut clips = Vec::new();
    let mut keys_total = 0usize;
    let mut output_total = 0usize;
    let mut channels_total = 0usize;
    for animation in document.animations() {
        let mut channels = Vec::new();
        let mut used = std::collections::HashSet::new();
        let mut duration = 0f32;
        for channel in animation.channels() {
            channels_total += 1;
            ensure!(
                channels_total <= 2048,
                "Animation exceeds 2048 channel budget"
            );
            let target = channel.target();
            let node = target.node().index();
            let property = match target.property() {
                gltf::animation::Property::Translation => Property::Translation,
                gltf::animation::Property::Rotation => Property::Rotation,
                gltf::animation::Property::Scale => Property::Scale,
                gltf::animation::Property::MorphTargetWeights => Property::Weight(0),
            };
            let width = if matches!(property, Property::Weight(_)) {
                let weights = crate::model_morph::defaults(&target.node())?;
                ensure!(
                    !weights.is_empty(),
                    "Weight animation requires morph targets"
                );
                weights.len()
            } else {
                ensure!(
                    nodes[node].trs.is_some(),
                    "TRS animation cannot target a node with a matrix transform"
                );
                1
            };
            ensure!(
                used.insert((node, property)),
                "Duplicate animation node/property channel"
            );
            let sampler = channel.sampler();
            let input = sampler.input();
            let output = sampler.output();
            let interpolation = match sampler.interpolation() {
                gltf::animation::Interpolation::Step => Interpolation::Step,
                gltf::animation::Interpolation::Linear => Interpolation::Linear,
                gltf::animation::Interpolation::CubicSpline => Interpolation::CubicSpline,
            };
            ensure!(
                input.data_type() == gltf::accessor::DataType::F32
                    && input.dimensions() == gltf::accessor::Dimensions::Scalar
                    && !input.normalized(),
                "Animation input must be unnormalized float scalar"
            );
            ensure!(
                output.data_type() == gltf::accessor::DataType::F32
                    && output.dimensions()
                        == match property {
                            Property::Rotation => gltf::accessor::Dimensions::Vec4,
                            Property::Weight(_) => gltf::accessor::Dimensions::Scalar,
                            _ => gltf::accessor::Dimensions::Vec3,
                        }
                    && !output.normalized(),
                "Animation output must match its float target property"
            );
            let multiplier = if interpolation == Interpolation::CubicSpline {
                3
            } else {
                1
            };
            ensure!(
                input.count() > 0
                    && (interpolation != Interpolation::CubicSpline || input.count() >= 2)
                    && output.count() == input.count().saturating_mul(multiplier * width),
                "Animation input/output count mismatch"
            );
            keys_total = keys_total
                .checked_add(input.count())
                .context("Animation key count overflow")?;
            output_total = output_total
                .checked_add(output.count())
                .context("Animation output count overflow")?;
            ensure!(
                keys_total <= MAX_KEYS && output_total <= MAX_OUTPUT_ROWS,
                "Animation key data exceeds budget"
            );
            let reader = channel.reader(|buffer| buffers.get(buffer.index()).map(Vec::as_slice));
            let times = reader
                .read_inputs()
                .context("Missing animation times")?
                .collect::<Vec<_>>();
            ensure!(
                times.len() == input.count()
                    && times
                        .iter()
                        .all(|t| t.is_finite() && (0.0..=86400.0).contains(t))
                    && times.windows(2).all(|w| w[1] > w[0]),
                "Animation times must be finite, ordered and within 86400 seconds"
            );
            let values = match reader.read_outputs().context("Missing animation values")? {
                gltf::animation::util::ReadOutputs::MorphTargetWeights(values)
                    if matches!(property, Property::Weight(_)) =>
                {
                    let values = values.into_f32().collect::<Vec<_>>();
                    ensure!(
                        values.len() == output.count()
                            && values.iter().copied().all(crate::model_morph::weight_valid),
                        "Invalid morph animation weights"
                    );
                    duration = duration.max(*times.last().unwrap());
                    for index in 0..width {
                        channels.push(Channel {
                            node,
                            property: Property::Weight(index),
                            interpolation,
                            times: times.clone(),
                            values: values
                                .chunks_exact(width)
                                .map(|v| [v[index], 0., 0., 0.])
                                .collect(),
                        });
                    }
                    continue;
                }
                gltf::animation::util::ReadOutputs::Translations(values)
                    if property == Property::Translation =>
                {
                    values.map(|v| [v[0], v[1], v[2], 0.]).collect::<Vec<_>>()
                }
                gltf::animation::util::ReadOutputs::Scales(values)
                    if property == Property::Scale =>
                {
                    values.map(|v| [v[0], v[1], v[2], 0.]).collect::<Vec<_>>()
                }
                gltf::animation::util::ReadOutputs::Rotations(values)
                    if property == Property::Rotation =>
                {
                    values.into_f32().collect::<Vec<_>>()
                }
                _ => bail!("Animation values do not match target property"),
            };
            ensure!(
                values.len() == output.count()
                    && values
                        .iter()
                        .flatten()
                        .all(|v| v.is_finite() && v.abs() <= 1e12),
                "Invalid or excessive animation values"
            );
            if property == Property::Rotation {
                for key in 0..times.len() {
                    let value = values[if multiplier == 3 { key * 3 + 1 } else { key }];
                    let norm = value.iter().map(|v| (*v as f64).powi(2)).sum::<f64>();
                    ensure!(
                        (norm - 1.).abs() <= 0.01,
                        "Animation quaternion key must have unit length"
                    );
                }
            }
            duration = duration.max(*times.last().unwrap());
            channels.push(Channel {
                node,
                property,
                interpolation,
                times,
                values,
            });
        }
        ensure!(!channels.is_empty(), "Animation has no channels");
        clips.push(Clip {
            name: animation
                .name()
                .map(str::to_owned)
                .unwrap_or_else(|| format!("Animation {}", animation.index() + 1)),
            duration,
            channels,
        });
    }
    Ok(Some(Animations {
        clips,
        nodes,
        order,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model_asset::{
        self,
        tests::{fixture, glb},
    };
    use glam::{Mat4, Vec3};
    fn morph_fixture(interpolation: &str, samples: &[f32]) -> (serde_json::Value, Vec<u8>) {
        let (mut json, mut bin) = fixture();
        bin.resize(44, 0);
        let mut append = |values: &[f32], dimensions: &str, count| {
            let offset = bin.len();
            for value in values {
                bin.extend(value.to_le_bytes());
            }
            let views = json["bufferViews"].as_array_mut().unwrap();
            let view = views.len();
            views.push(
                serde_json::json!({"buffer":0,"byteOffset":offset,"byteLength":values.len()*4}),
            );
            let accessors = json["accessors"].as_array_mut().unwrap();
            let index = accessors.len();
            accessors.push(serde_json::json!({"bufferView":view,"componentType":5126,"count":count,"type":dimensions}));
            index
        };
        let delta = append(&[0., 0., 0., 2., 0., 0., 0., 0., 0.], "VEC3", 3);
        let lift = append(&[0., 0., 0., 0., 0., 2., 0., 0., 0.], "VEC3", 3);
        let times = append(&[0., 2.], "SCALAR", 2);
        let weights = append(samples, "SCALAR", samples.len());
        let translation = append(&[-2., 0., 0., -2., 1., 0.], "VEC3", 2);
        json["accessors"][delta]["min"] = serde_json::json!([0., 0., 0.]);
        json["accessors"][delta]["max"] = serde_json::json!([2., 0., 0.]);
        json["accessors"][lift]["min"] = serde_json::json!([0., 0., 0.]);
        json["accessors"][lift]["max"] = serde_json::json!([0., 0., 2.]);
        json["accessors"][times]["min"] = serde_json::json!([0.]);
        json["accessors"][times]["max"] = serde_json::json!([2.]);
        json["buffers"][0]["byteLength"] = serde_json::json!(bin.len());
        json["meshes"][0]["primitives"][0]["targets"] =
            serde_json::json!([{"POSITION":delta},{"POSITION":lift}]);
        json["meshes"][0]["weights"] = serde_json::json!([0.25, 0.2]);
        json["nodes"][2]["weights"] = serde_json::json!([0.75, 0.]);
        json["animations"] = serde_json::json!([{
            "samplers":[{"input":times,"output":weights,"interpolation":interpolation},{"input":times,"output":translation}],
            "channels":[{"sampler":0,"target":{"node":1,"path":"weights"}},{"sampler":1,"target":{"node":2,"path":"translation"}}]
        }]);
        (json, bin)
    }

    #[test]
    fn morph_weights_change_shared_mesh_instances_and_sampled_bounds() {
        let (json, bin) = morph_fixture("LINEAR", &[0., 0.5, 1., -0.25]);
        let model = model_asset::load_animated_bytes(&glb(json, bin), None).unwrap();
        let anchor = |node| crate::model_surface_query::Anchor {
            node,
            mesh: 0,
            primitive: 0,
            triangle: 0,
            weights: [0., 1., 0.],
            side: Default::default(),
        };
        let point = |instances, node| {
            crate::model_surface_query::sample(&model, instances, &anchor(node))
                .unwrap()
                .position
        };
        assert_eq!(point(&model.instances, 1).x, 3.5);
        assert_eq!(point(&model.instances, 2).x, 0.5);
        let halfway = model.animated_pose(0, 1.).unwrap();
        assert_eq!(halfway.bounds[1].x, 4.);
        assert_eq!(point(&halfway.instances, 1).x, 4.);
        assert_eq!(point(&halfway.instances, 1).z, 0.25);
        assert_eq!(point(&halfway.instances, 2).x, 0.5);
        assert_eq!(point(&halfway.instances, 2).y, -0.5);
        assert_eq!(model.animated_pose(0, 2.).unwrap().bounds[1].x, 5.);
        let start = model.animated_pose(0, 0.).unwrap();
        assert_eq!(start.bounds[1].x, 3.);
        use crate::model_surface_query::{Query, raycast};
        let camera = Mat4::from_cols_array_2d(&[
            [1. / 3., 0., 0., 0.],
            [0., 1. / 3., 0., 0.],
            [0., 0., -0.1, 0.],
            [-1., -1., 0.5, 1.],
        ]);
        let query = Query {
            ndc: [3.45 / 3. - 1., 2.1 / 3. - 1.],
            size: [320, 320],
        };
        assert!(
            raycast(&model, &start.instances, camera, query)
                .unwrap()
                .is_none()
        );
        let hit = raycast(&model, &halfway.instances, camera, query)
            .unwrap()
            .unwrap();
        assert_eq!(
            (hit.anchor.node, hit.anchor.primitive, hit.anchor.triangle),
            (1, 0, 0)
        );
        assert_eq!(
            crate::model_surface_query::sample(&model, &halfway.instances, &hit.anchor).unwrap(),
            hit.point
        );
        let packed =
            model_asset::load_animated_bytes(&model_asset::pack(&model).unwrap(), None).unwrap();
        assert_eq!(packed.animated_pose(0, 1.).unwrap(), halfway);
    }

    #[test]
    fn morph_weight_channels_decode_step_and_interleaved_cubic_tangents() {
        let (json, bin) = morph_fixture("STEP", &[0., 0.5, 1., -0.25]);
        let model = model_asset::load_animated_bytes(&glb(json, bin), None).unwrap();
        assert_eq!(
            model.animated_pose(0, 1.).unwrap().instances[0].weights,
            [0., 0.5]
        );
        let (json, bin) = morph_fixture(
            "CUBICSPLINE",
            &[0., 0., 0., 0.5, 2., 0., 0., 1., 1., -0.25, 0., 0.],
        );
        let model = model_asset::load_animated_bytes(&glb(json, bin), None).unwrap();
        assert_eq!(
            model.animated_pose(0, 1.).unwrap().instances[0].weights,
            [1., -0.125]
        );

        let (json, bin) = morph_fixture("LINEAR", &[0., 1.]);
        let error = model_asset::load_animated_bytes(&glb(json, bin), None)
            .err()
            .unwrap();
        assert!(error.to_string().contains("count mismatch"), "{error:#}");
        let (mut json, bin) = morph_fixture("LINEAR", &[0., 0.5, 1., -0.25]);
        json["accessors"][2]["count"] = serde_json::json!(2);
        let error = model_asset::load_animated_bytes(&glb(json, bin), None)
            .err()
            .unwrap();
        assert!(error.to_string().contains("base vertex count"), "{error:#}");
    }

    fn sparse_morph_fixture(base: bool, component: u32) -> (serde_json::Value, Vec<u8>, usize) {
        let (mut json, mut bin) = morph_fixture("LINEAR", &[0., 0.5, 1., -0.25]);
        let mut append = |bytes: &[u8]| {
            while !bin.len().is_multiple_of(4) {
                bin.push(0);
            }
            let offset = bin.len();
            let views = json["bufferViews"].as_array_mut().unwrap();
            let view = views.len();
            views
                .push(serde_json::json!({"buffer":0,"byteOffset":offset,"byteLength":bytes.len()}));
            bin.extend_from_slice(bytes);
            (view, offset)
        };
        let width = match component {
            5121 => 1,
            5123 => 2,
            5125 => 4,
            _ => unreachable!(),
        };
        let prefix = if base { 4 } else { 0 };
        let indices: Vec<_> = (0..prefix)
            .map(|_| 255)
            .chain(
                [0u32, 1]
                    .into_iter()
                    .flat_map(|index| index.to_le_bytes().into_iter().take(width)),
            )
            .collect();
        let deltas: Vec<_> = (0..prefix)
            .map(|_| 255)
            .chain(
                [0f32, 0., 0., 2., 0., 0.]
                    .into_iter()
                    .flat_map(f32::to_le_bytes),
            )
            .collect();
        let (index_view, offset) = append(&indices);
        let (value_view, _) = append(&deltas);
        if base {
            let base_rows: Vec<_> = [3f32, 0., 0., 99., 4., 0., 0., 99., 0., 0., 0.]
                .into_iter()
                .flat_map(f32::to_le_bytes)
                .collect();
            let (base_view, _) = append(&base_rows);
            json["bufferViews"][base_view]["byteStride"] = serde_json::json!(16);
            json["accessors"][2]["bufferView"] = serde_json::json!(base_view);
        } else {
            json["accessors"][2]
                .as_object_mut()
                .unwrap()
                .remove("bufferView");
        }
        json["accessors"][2]["sparse"] = serde_json::json!({
            "count":2,
            "indices":{"bufferView":index_view,"componentType":component,"byteOffset":prefix},
            "values":{"bufferView":value_view,"byteOffset":prefix}
        });
        json["buffers"][0]["byteLength"] = serde_json::json!(bin.len());
        (json, bin, offset)
    }

    #[test]
    fn sparse_morph_targets_match_dense_geometry_and_survive_glb_packing() {
        let (dense, bin) = morph_fixture("LINEAR", &[0., 0.5, 1., -0.25]);
        let dense = model_asset::load_animated_bytes(&glb(dense, bin), None).unwrap();
        for component in [5121, 5123, 5125] {
            for base in [false, true] {
                let (json, bin, _) = sparse_morph_fixture(base, component);
                let model = model_asset::load_animated_bytes(&glb(json, bin), None).unwrap();
                let packed =
                    model_asset::load_animated_bytes(&model_asset::pack(&model).unwrap(), None)
                        .unwrap();
                for time in [0., 0.75, 2.] {
                    let expected = dense.animated_pose(0, time).unwrap();
                    assert_eq!(model.animated_pose(0, time).unwrap(), expected);
                    assert_eq!(packed.animated_pose(0, time).unwrap(), expected);
                }
            }
        }
    }

    #[test]
    fn sparse_mesh_indices_and_animation_outputs_match_dense_readers() {
        let (mut json, mut bin) = morph_fixture("LINEAR", &[0., 0.5, 1., -0.25]);
        let dense =
            model_asset::load_animated_bytes(&glb(json.clone(), bin.clone()), None).unwrap();
        let output = json["animations"][0]["samplers"][0]["output"]
            .as_u64()
            .unwrap() as usize;
        for (accessor, override_indices, data) in [
            (1, vec![1, 2], vec![1, 0, 2, 0]),
            (
                output,
                vec![1, 2, 3],
                [0.5f32, 1., -0.25]
                    .into_iter()
                    .flat_map(f32::to_le_bytes)
                    .collect(),
            ),
        ] {
            let mut view = |data: &[u8]| {
                while !bin.len().is_multiple_of(4) {
                    bin.push(0);
                }
                let offset = bin.len();
                bin.extend_from_slice(data);
                let views = json["bufferViews"].as_array_mut().unwrap();
                let index = views.len();
                views.push(
                    serde_json::json!({"buffer":0,"byteOffset":offset,"byteLength":data.len()}),
                );
                index
            };
            let indices = view(&override_indices);
            let values = view(&data);
            let fields = json["accessors"][accessor].as_object_mut().unwrap();
            fields.remove("bufferView");
            fields.insert(
                "sparse".into(),
                serde_json::json!({
                    "count":override_indices.len(),
                    "indices":{"bufferView":indices,"componentType":5121},
                    "values":{"bufferView":values},
                }),
            );
        }
        json["buffers"][0]["byteLength"] = serde_json::json!(bin.len());
        let sparse = model_asset::load_animated_bytes(&glb(json, bin), None).unwrap();
        assert_eq!(sparse.meshes, dense.meshes);
        assert_eq!(
            sparse.animated_pose(0, 1.).unwrap(),
            dense.animated_pose(0, 1.).unwrap()
        );
    }

    #[test]
    fn sparse_accessor_malformed_counts_ranges_and_indices_are_rejected() {
        for case in [
            "zero count",
            "over count",
            "duplicate",
            "descending",
            "index out of range",
            "index range",
            "value range",
            "index stride",
            "value target",
            "index alignment",
            "value alignment",
            "no-base offset",
        ] {
            let (mut json, mut bin, offset) = sparse_morph_fixture(false, 5123);
            let accessor = &mut json["accessors"][2];
            let indices = accessor["sparse"]["indices"]["bufferView"]
                .as_u64()
                .unwrap() as usize;
            let values = accessor["sparse"]["values"]["bufferView"].as_u64().unwrap() as usize;
            match case {
                "zero count" => accessor["sparse"]["count"] = serde_json::json!(0),
                "over count" => accessor["sparse"]["count"] = serde_json::json!(4),
                "duplicate" => bin[offset + 2] = 0,
                "descending" => {
                    bin[offset] = 1;
                    bin[offset + 2] = 0;
                }
                "index out of range" => bin[offset + 2] = 3,
                "index range" => json["bufferViews"][indices]["byteLength"] = serde_json::json!(2),
                "value range" => json["bufferViews"][values]["byteLength"] = serde_json::json!(12),
                "index stride" => json["bufferViews"][indices]["byteStride"] = serde_json::json!(4),
                "value target" => json["bufferViews"][values]["target"] = serde_json::json!(34962),
                "index alignment" => {
                    json["bufferViews"][indices]["byteOffset"] = serde_json::json!(offset + 1)
                }
                "value alignment" => {
                    accessor["sparse"]["values"]["byteOffset"] = serde_json::json!(1)
                }
                "no-base offset" => accessor["byteOffset"] = serde_json::json!(4),
                _ => unreachable!(),
            }
            assert!(
                model_asset::load_animated_bytes(&glb(json, bin), None).is_err(),
                "{case}"
            );
        }
    }

    fn animated() -> Vec<u8> {
        let (mut json, mut bin) = fixture();
        while !bin.len().is_multiple_of(4) {
            bin.push(0);
        }
        let times = bin.len();
        for x in [0f32, 2.] {
            bin.extend(x.to_le_bytes());
        }
        let values = bin.len();
        for v in [[0f32, 0., 0.], [4., 0., 0.]] {
            for x in v {
                bin.extend(x.to_le_bytes());
            }
        }
        json["bufferViews"].as_array_mut().unwrap().extend([
            serde_json::json!({"buffer":0,"byteOffset":times,"byteLength":8}),
            serde_json::json!({"buffer":0,"byteOffset":values,"byteLength":24}),
        ]);
        json["accessors"].as_array_mut().unwrap().extend([serde_json::json!({"bufferView":2,"componentType":5126,"count":2,"type":"SCALAR","min":[0.],"max":[2.]}),serde_json::json!({"bufferView":3,"componentType":5126,"count":2,"type":"VEC3"})]);
        json["buffers"][0]["byteLength"] = serde_json::json!(bin.len());
        json["animations"] = serde_json::json!([{"name":"Travel","samplers":[{"input":2,"output":3,"interpolation":"LINEAR"}],"channels":[{"sampler":0,"target":{"node":0,"path":"translation"}}]}]);
        glb(json, bin)
    }
    fn source(
        property: &str,
        interpolation: &str,
        times: &[f32],
        values: &[[f32; 4]],
    ) -> (serde_json::Value, Vec<u8>) {
        let (mut json, mut bin) = fixture();
        while !bin.len().is_multiple_of(4) {
            bin.push(0);
        }
        let input = bin.len();
        for t in times {
            bin.extend(t.to_le_bytes());
        }
        let output = bin.len();
        let dimensions = if property == "rotation" { 4 } else { 3 };
        for value in values {
            for x in &value[..dimensions] {
                bin.extend(x.to_le_bytes());
            }
        }
        json["bufferViews"].as_array_mut().unwrap().extend([serde_json::json!({"buffer":0,"byteOffset":input,"byteLength":times.len()*4}),serde_json::json!({"buffer":0,"byteOffset":output,"byteLength":values.len()*dimensions*4})]);
        json["accessors"].as_array_mut().unwrap().extend([serde_json::json!({"bufferView":2,"componentType":5126,"count":times.len(),"type":"SCALAR","min":[0.],"max":[2.]}),serde_json::json!({"bufferView":3,"componentType":5126,"count":values.len(),"type":if dimensions==4{"VEC4"}else{"VEC3"}})]);
        json["buffers"][0]["byteLength"] = serde_json::json!(bin.len());
        json["animations"] = serde_json::json!([{"samplers":[{"input":2,"output":3,"interpolation":interpolation}],"channels":[{"sampler":0,"target":{"node":0,"path":property}}]}]);
        (json, bin)
    }
    fn channel(property: Property, interpolation: Interpolation, values: Vec<[f32; 4]>) -> Channel {
        Channel {
            node: 0,
            property,
            interpolation,
            times: vec![0., 2.],
            values,
        }
    }
    #[test]
    fn interpolation_matches_independent_step_linear_and_hermite_references() {
        let mut translation = channel(
            Property::Translation,
            Interpolation::Step,
            vec![[0.; 4], [4., 2., 1., 0.]],
        );
        assert_eq!(translation.sample(1.999).unwrap(), [0.; 4]);
        assert_eq!(translation.sample(2.).unwrap(), [4., 2., 1., 0.]);
        translation.interpolation = Interpolation::Linear;
        assert_eq!(translation.sample(0.5).unwrap(), [1., 0.5, 0.25, 0.]);
        let scale = channel(
            Property::Scale,
            Interpolation::Linear,
            vec![[1., 1., 1., 0.], [3., 5., 7., 0.]],
        );
        assert_eq!(scale.sample(1.).unwrap(), [2., 3., 4., 0.]);
        let cubic = channel(
            Property::Translation,
            Interpolation::CubicSpline,
            vec![
                [0.; 4],
                [0.; 4],
                [1., 0., 0., 0.],
                [0.; 4],
                [2., 0., 0., 0.],
                [0.; 4],
            ],
        );
        assert_eq!(cubic.sample(1.).unwrap(), [1.25, 0., 0., 0.]);
        assert_eq!(cubic.sample(-1.).unwrap(), [0.; 4]);
        assert_eq!(cubic.sample(3.).unwrap(), [2., 0., 0., 0.]);
    }
    #[test]
    fn quaternion_linear_uses_short_arc_and_cubic_normalizes_without_sign_flip() {
        let rotation = channel(
            Property::Rotation,
            Interpolation::Linear,
            vec![[0., 0., 0., 1.], [0., 1., 0., 0.]],
        );
        let q = Quat::from_array(rotation.sample(1.).unwrap());
        assert!(
            q.dot(Quat::from_rotation_y(std::f32::consts::FRAC_PI_2))
                .abs()
                > 0.99999
        );
        let antipodal = channel(
            Property::Rotation,
            Interpolation::Linear,
            vec![[0., 0., 0., 1.], [0., 0., 0., -1.]],
        );
        assert!(
            Quat::from_array(antipodal.sample(1.).unwrap())
                .dot(Quat::IDENTITY)
                .abs()
                > 0.99999
        );
        let end = Quat::from_rotation_y(std::f32::consts::FRAC_PI_2).to_array();
        let cubic = channel(
            Property::Rotation,
            Interpolation::CubicSpline,
            vec![[0.; 4], [0., 0., 0., 1.], [0.; 4], [0.; 4], end, [0.; 4]],
        );
        let actual = Quat::from_array(cubic.sample(0.5).unwrap());
        let expected =
            Quat::from_array([0., end[1] * 0.15625, 0., 0.84375 + end[3] * 0.15625]).normalize();
        assert!(actual.dot(expected).abs() > 0.99999);
        assert!((actual.length() - 1.).abs() < 1e-6);
        let invalid = channel(
            Property::Rotation,
            Interpolation::CubicSpline,
            vec![
                [0.; 4],
                [0., 0., 0., 1.],
                [0.; 4],
                [0.; 4],
                [0., 0., 0., -1.],
                [0.; 4],
            ],
        );
        assert!(invalid.sample(1.).is_err());
    }
    #[test]
    fn loader_validates_channels_times_values_and_unsupported_deformation() {
        let (base, bin) = source(
            "translation",
            "LINEAR",
            &[0., 2.],
            &[[0.; 4], [4., 0., 0., 0.]],
        );
        for invalid in [
            "matrix",
            "duplicate",
            "extension",
            "weights",
            "count",
            "type",
            "interpolation",
            "cycle",
            "parents",
            "skin",
        ] {
            let mut json = base.clone();
            match invalid {
                "matrix" => {
                    json["nodes"][0]
                        .as_object_mut()
                        .unwrap()
                        .remove("translation");
                    json["nodes"][0]["matrix"] = serde_json::json!([
                        1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.
                    ]);
                }
                "duplicate" => {
                    let channel = json["animations"][0]["channels"][0].clone();
                    json["animations"][0]["channels"]
                        .as_array_mut()
                        .unwrap()
                        .push(channel);
                }
                "extension" => {
                    json["animations"][0]["channels"][0]["extensions"] =
                        serde_json::json!({"EXT_unknown_animation":{}})
                }
                "weights" => {
                    json["animations"][0]["channels"][0]["target"]["path"] =
                        serde_json::json!("weights")
                }
                "count" => json["accessors"][3]["count"] = serde_json::json!(1),
                "type" => json["accessors"][2]["normalized"] = serde_json::json!(true),
                "interpolation" => {
                    json["animations"][0]["samplers"][0]["interpolation"] =
                        serde_json::json!("BEZIER")
                }
                "cycle" => json["nodes"][1]["children"] = serde_json::json!([0]),
                "parents" => json["nodes"][2]["children"] = serde_json::json!([1]),
                "skin" => {
                    json["nodes"][1]["skin"] = serde_json::json!(0);
                    json["skins"] = serde_json::json!([{ "joints":[1]}]);
                }
                _ => unreachable!(),
            };
            assert!(
                model_asset::load_animated_bytes(&glb(json, bin.clone()), None).is_err(),
                "{invalid}"
            );
        }
        let offset = base["bufferViews"][2]["byteOffset"].as_u64().unwrap() as usize;
        for times in [
            [-1f32, 2.],
            [0., 0.],
            [2., 0.],
            [0., f32::NAN],
            [0., 86401.],
        ] {
            let mut bytes = bin.clone();
            for (i, t) in times.into_iter().enumerate() {
                bytes[offset + i * 4..offset + (i + 1) * 4].copy_from_slice(&t.to_le_bytes());
            }
            assert!(model_asset::load_animated_bytes(&glb(base.clone(), bytes), None).is_err());
        }
        let output_offset = base["bufferViews"][3]["byteOffset"].as_u64().unwrap() as usize;
        for value in [f32::NAN, f32::INFINITY, 1e13] {
            let mut bytes = bin.clone();
            bytes[output_offset..output_offset + 4].copy_from_slice(&value.to_le_bytes());
            assert!(model_asset::load_animated_bytes(&glb(base.clone(), bytes), None).is_err());
        }
        let (json, bin) = source(
            "rotation",
            "LINEAR",
            &[0., 2.],
            &[[0., 0., 0., 0.], [0., 0., 0., 1.]],
        );
        assert!(model_asset::load_animated_bytes(&glb(json, bin), None).is_err());
        let (json, bin) = source("translation", "CUBICSPLINE", &[0., 2.], &[[0.; 4]; 2]);
        assert!(model_asset::load_animated_bytes(&glb(json, bin), None).is_err());
    }
    #[test]
    fn animation_budgets_are_checked_before_channel_allocation() {
        let (base, bin) = source(
            "translation",
            "LINEAR",
            &[0., 2.],
            &[[0.; 4], [1., 0., 0., 0.]],
        );
        let mut clips = base.clone();
        clips["animations"] = serde_json::json!(vec![clips["animations"][0].clone(); 65]);
        let error = model_asset::load_animated_bytes(&glb(clips, bin.clone()), None)
            .err()
            .unwrap()
            .to_string();
        assert!(error.contains("64 clip"), "{error}");
        let times = (0..100001).map(|i| i as f32 * 0.1).collect::<Vec<_>>();
        let (json, bin) = source("translation", "LINEAR", &times, &vec![[0.; 4]; 100001]);
        let error = model_asset::load_animated_bytes(&glb(json, bin), None)
            .err()
            .unwrap()
            .to_string();
        assert!(error.contains("budget"), "{error}");
        let (mut json, bin) = source(
            "translation",
            "LINEAR",
            &[0., 2.],
            &[[0.; 4], [1., 0., 0., 0.]],
        );
        while json["nodes"].as_array().unwrap().len() < 43 {
            json["nodes"]
                .as_array_mut()
                .unwrap()
                .push(serde_json::json!({}));
        }
        let mut clip = json["animations"][0].clone();
        clip["channels"]=serde_json::json!((0..43).map(|node|serde_json::json!({"sampler":0,"target":{"node":node,"path":"translation"}})).collect::<Vec<_>>());
        json["animations"] = serde_json::json!(vec![clip; 48]);
        let error = model_asset::load_animated_bytes(&glb(json, bin), None)
            .err()
            .unwrap()
            .to_string();
        assert!(error.contains("2048"), "{error}");
        let mut nodes = vec![
            Node {
                parent: None,
                local: Mat4::IDENTITY,
                trs: None
            };
            130
        ];
        for (i, node) in nodes.iter_mut().enumerate().skip(1) {
            node.parent = Some(i - 1);
        }
        assert!(order(&nodes).is_err());
        nodes.truncate(129);
        assert_eq!(order(&nodes).unwrap().len(), 129);
    }
    #[test]
    fn parsed_rotation_scale_clips_and_seek_preserve_default_hierarchy() {
        for property in ["rotation", "scale"] {
            let values = if property == "rotation" {
                [[0., 0., 0., 1.], [0., 1., 0., 0.]]
            } else {
                [[1., 1., 1., 0.], [3., 5., 7., 0.]]
            };
            let (json, bin) = source(property, "LINEAR", &[0., 2.], &values);
            let model = model_asset::load_animated_bytes(&glb(json, bin), None).unwrap();
            let animation = model.animations.as_ref().unwrap();
            let pose = animation.sample(0, 1., &model.instances).unwrap();
            let expected = if property == "rotation" {
                Vec3::new(2., 3., -1.)
            } else {
                Vec3::new(4., 9., 0.)
            };
            assert!((pose[0].world.transform_point3(Vec3::X) - expected).length() < 1e-5);
            let _ = animation.sample(0, 0.1, &model.instances).unwrap();
            assert_eq!(pose, animation.sample(0, 1., &model.instances).unwrap());
            assert!(animation.sample(99, 1., &model.instances).is_err());
            assert!(animation.sample(0, f64::NAN, &model.instances).is_err());
            assert!(animation.decoded_bytes() > 0);
            assert!(
                animation
                    .sample(0, 1., &vec![model.instances[0].clone(); 4097])
                    .is_err()
            );
        }
        let (mut json, bin) = source(
            "translation",
            "LINEAR",
            &[0., 2.],
            &[[0.; 4], [4., 0., 0., 0.]],
        );
        let mut clip = json["animations"][0].clone();
        clip["channels"][0]["target"]["node"] = serde_json::json!(1);
        json["animations"].as_array_mut().unwrap().push(clip);
        let model = model_asset::load_animated_bytes(&glb(json, bin), None).unwrap();
        let animation = model.animations.as_ref().unwrap();
        assert_eq!(animation.clips().len(), 2);
        let parent = animation.sample(0, 1., &model.instances).unwrap();
        let child = animation.sample(1, 1., &model.instances).unwrap();
        assert_eq!(
            parent[0].world.transform_point3(Vec3::ZERO),
            Vec3::new(2., 3., 0.)
        );
        assert_eq!(
            child[0].world.transform_point3(Vec3::ZERO),
            Vec3::new(4., 0., 0.)
        );
        assert_eq!(parent[1], child[1]);
        let (mut json, bin) = source(
            "translation",
            "LINEAR",
            &[0., 2.],
            &[[0.; 4], [4., 0., 0., 0.]],
        );
        json["nodes"][0]
            .as_object_mut()
            .unwrap()
            .remove("translation");
        json["nodes"][0]["matrix"] = serde_json::json!([
            1., 0., 0., 0., 1., 1., 0., 0., 0., 0., 1., 0., 2., 0., 0., 1.
        ]);
        json["animations"][0]["channels"][0]["target"]["node"] = serde_json::json!(1);
        let model = model_asset::load_animated_bytes(&glb(json, bin), None).unwrap();
        let pose = model.animated_pose(0, 1.).unwrap();
        assert_eq!(
            pose.instances[0].world.transform_point3(Vec3::Y),
            Vec3::new(5., 1., 0.)
        );
        let (json, bin) = source(
            "scale",
            "LINEAR",
            &[0., 2.],
            &[[1., 1., 1., 0.], [-1., -1., -1., 0.]],
        );
        let model = model_asset::load_animated_bytes(&glb(json, bin), None).unwrap();
        assert!(
            model
                .animations
                .as_ref()
                .unwrap()
                .sample(0, 1., &model.instances)
                .is_err()
        );
    }
    #[test]
    fn animated_pose_bounds_match_selected_mesh_geometry() {
        let model = model_asset::load_animated_bytes(&animated(), None).unwrap();
        let pose = model.animated_pose(0, 2.).unwrap();
        assert_eq!(
            pose.bounds,
            [Vec3::new(-3., -1., 0.), Vec3::new(5., 4., 0.)]
        );
        assert_eq!(pose.instances[0].node, 1);
    }
    #[test]
    fn external_animation_buffers_survive_source_deletion_and_static_import_stays_guarded() {
        let (mut json, bin) = source(
            "translation",
            "LINEAR",
            &[0., 2.],
            &[[0.; 4], [4., 0., 0., 0.]],
        );
        json["buffers"][0]["uri"] = serde_json::json!("motion.bin");
        let dir =
            std::env::temp_dir().join(format!("omv-animation-portable-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let source = dir.join("motion.gltf");
        std::fs::write(dir.join("motion.bin"), bin).unwrap();
        std::fs::write(&source, serde_json::to_vec(&json).unwrap()).unwrap();
        assert!(model_asset::Asset::import(&source).is_err());
        let model = model_asset::load_animated(&source).unwrap();
        let expected = model.animated_pose(0, 1.).unwrap();
        let packed = model_asset::pack(&model).unwrap();
        std::fs::remove_dir_all(dir).unwrap();
        let loaded = model_asset::load_animated_bytes(&packed, None).unwrap();
        assert_eq!(expected, loaded.animated_pose(0, 1.).unwrap());
    }
    #[test]
    #[ignore = "requires GPU"]
    fn static_renderer_rejects_an_unsampled_animated_asset() {
        let model = model_asset::load_animated_bytes(&animated(), None).unwrap();
        let instance = egui_wgpu::wgpu::Instance::new(
            egui_wgpu::wgpu::InstanceDescriptor::new_without_display_handle(),
        );
        let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
        let (device, _) = pollster::block_on(adapter.request_device(&Default::default())).unwrap();
        let error = crate::model_render::Scene::new(&device, &model, [64, 64])
            .err()
            .unwrap();
        assert!(error.to_string().contains("sampled resident geometry"));
    }
    #[test]
    fn animated_loader_samples_parent_translation_and_portable_reload() {
        let bytes = animated();
        assert!(model_asset::load_bytes(&bytes, None).is_err());
        let model = model_asset::load_animated_bytes(&bytes, None).unwrap();
        let animation = model.animations.as_ref().unwrap();
        assert_eq!(animation.clips.len(), 1);
        assert_eq!(animation.clips[0].name, "Travel");
        assert_eq!(animation.clips[0].duration, 2.);
        let pose = animation.sample(0, 1., &model.instances).unwrap();
        assert_eq!(pose.len(), 2);
        assert!(
            (pose[0].world.transform_point3(Vec3::ZERO) - Vec3::new(2., 3., 0.)).length() < 1e-6
        );
        assert_eq!(pose[1].world, model.instances[1].world);
        let begin = animation.sample(0, -10., &model.instances).unwrap();
        assert_eq!(
            begin[0].world,
            Mat4::from_translation(Vec3::new(0., 3., 0.))
        );
        let end = animation.sample(0, 99., &model.instances).unwrap();
        assert_eq!(end[0].world, Mat4::from_translation(Vec3::new(4., 3., 0.)));
        let packed = model_asset::pack(&model).unwrap();
        let loaded = model_asset::load_animated_bytes(&packed, None).unwrap();
        assert_eq!(
            pose,
            loaded
                .animations
                .as_ref()
                .unwrap()
                .sample(0, 1., &loaded.instances)
                .unwrap()
        );
        assert_eq!(packed, model_asset::pack(&loaded).unwrap());
    }
}
