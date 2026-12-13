//! Preserve the FBX scene hierarchy and bake its takes into glTF tracks.
use super::{
    Document, SceneInstance, blend::BlendShapes, matrix, parser_allocator, skin::Skin, vec3,
};
use crate::model_animation::{MAX_KEYS, MAX_OUTPUT_ROWS};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::collections::HashMap;

const CLIP_LIMIT: usize = 64;
pub(super) const NODE_LIMIT: usize = 8192;
const CHANNEL_LIMIT: usize = 2048;
const SECONDS_LIMIT: f64 = 86400.0;

pub(super) fn finish(
    mut document: Document,
    scene: &ufbx::Scene,
    instances: Vec<SceneInstance<'_>>,
    meshes: Vec<Value>,
    skins: &[Skin<'_>],
    blends: &[BlendShapes<'_>],
) -> Result<Vec<u8>> {
    if skins.is_empty()
        && !scene
            .anim_stacks
            .iter()
            .any(|stack| !stack.layers.is_empty())
    {
        return static_scene(document, instances, meshes);
    }
    ensure!(
        scene.anim_stacks.len() <= CLIP_LIMIT,
        "FBX exceeds {CLIP_LIMIT} animation takes"
    );
    // Keep mesh ancestors, including unit conversion and FBX geometry/inheritance helpers.
    let mut retained = vec![false; scene.nodes.len()];
    for instance in instances
        .iter()
        .map(|instance| instance.node)
        .chain(skins.iter().flat_map(Skin::linked_nodes))
    {
        let mut next = Some(instance);
        while let Some(node) = next {
            let id = node.element.typed_id as usize;
            if std::mem::replace(&mut retained[id], true) {
                break;
            }
            next = node.parent.as_deref();
        }
    }
    let mut index = vec![None; retained.len()];
    let mut nodes = Vec::new();
    for node in &scene.nodes {
        let id = node.element.typed_id as usize;
        if retained[id] {
            ensure!(
                nodes.len() < NODE_LIMIT,
                "FBX animation exceeds node budget"
            );
            index[id] = Some(nodes.len());
            let transform = node.local_transform;
            nodes.push(json!({
                "name": node.element.name.as_ref(),
                "translation": vec3(transform.translation),
                "rotation": rotation(transform.rotation)?,
                "scale": vec3(transform.scale),
            }));
        }
    }
    let mut roots = Vec::new();
    for node in &scene.nodes {
        let Some(target) = index[node.element.typed_id as usize] else {
            continue;
        };
        if node.parent.is_none() {
            roots.push(target);
        }
        let children: Vec<_> = (&node.children)
            .into_iter()
            .filter_map(|child| index[child.element.typed_id as usize])
            .collect();
        if !children.is_empty() {
            nodes[target]["children"] = json!(children);
        }
    }
    let skins = skins
        .iter()
        .map(|skin| skin.write(&mut document, &mut nodes, &index))
        .collect::<Result<Vec<_>>>()?;
    let mut blend_nodes = vec![Vec::new(); blends.len()];
    for instance in &instances {
        let node =
            index[instance.node.element.typed_id as usize].context("Missing FBX instance node")?;
        nodes[node]["mesh"] = json!(instance.mesh);
        if let Some(skin) = instance.skin {
            nodes[node]["skin"] = json!(skins[skin]);
        }
        if let Some(blend) = instance.blend {
            blend_nodes[blend].push(node);
        }
    }
    let mut budget = Budget::default();
    let mut animations = Vec::new();
    for stack in &scene.anim_stacks {
        if stack.layers.is_empty() {
            continue;
        }
        ensure!(
            stack.time_begin.is_finite()
                && stack.time_end.is_finite()
                && stack.time_end - stack.time_begin <= SECONDS_LIMIT,
            "FBX take duration exceeds budget"
        );
        let bake = ufbx::bake_anim(
            scene,
            &stack.anim,
            ufbx::BakeOpts {
                temp_allocator: parser_allocator(),
                result_allocator: parser_allocator(),
                resample_rate: 60.0,
                minimum_sample_rate: 59.0,
                key_reduction_enabled: true,
                key_reduction_rotation: true,
                ..Default::default()
            },
        )
        .map_err(|error| anyhow::anyhow!("Bake FBX take {}: {error:?}", stack.element.name))?;
        let (start, end) = if stack.time_end > stack.time_begin {
            (stack.time_begin, stack.time_end)
        } else {
            (bake.key_time_min, bake.key_time_max)
        };
        if end <= start {
            continue;
        }
        ensure!(
            start.is_finite() && end.is_finite() && end - start <= SECONDS_LIMIT,
            "FBX take duration exceeds budget"
        );
        let mut clip = Clip::default();
        for source in &bake.nodes {
            let Some(target) = index.get(source.typed_id as usize).copied().flatten() else {
                continue;
            };
            let mut writer = TrackWriter {
                document: &mut document,
                clip: &mut clip,
                budget: &mut budget,
                interval: [start, end],
                target,
            };
            let translations = source.translation_keys.as_ref();
            writer.track(
                "translation",
                "VEC3",
                translations.iter().map(|key| key.time),
                |time| Ok(vec3(ufbx::evaluate_baked_vec3(translations, time))),
            )?;
            let rotations = source.rotation_keys.as_ref();
            writer.track(
                "rotation",
                "VEC4",
                rotations.iter().map(|key| key.time),
                |time| rotation(ufbx::evaluate_baked_quat(rotations, time)),
            )?;
            let scales = source.scale_keys.as_ref();
            writer.track("scale", "VEC3", scales.iter().map(|key| key.time), |time| {
                Ok(vec3(ufbx::evaluate_baked_vec3(scales, time)))
            })?;
        }
        if !blends.is_empty() {
            let weights: HashMap<_, _> = bake
                .elements
                .iter()
                .filter_map(|element| {
                    element
                        .props
                        .iter()
                        .find(|prop| prop.name.as_ref() == "DeformPercent")
                        .map(|prop| (element.element_id, prop.keys.as_ref()))
                })
                .collect();
            for (blend, targets) in blends.iter().zip(&blend_nodes) {
                if targets.is_empty() {
                    continue;
                }
                let remaining = ((MAX_KEYS - budget.keys) / targets.len())
                    .min((MAX_OUTPUT_ROWS - budget.output) / (targets.len() * blend.count()));
                let Some((times, values)) = blend.samples(&weights, [start, end], remaining)?
                else {
                    continue;
                };
                ensure!(
                    targets.len() <= CHANNEL_LIMIT - budget.channels,
                    "FBX morph animation exceeds channel budget"
                );
                budget.keys += times.len() * targets.len();
                budget.output += values.len() * targets.len();
                budget.channels += targets.len();
                let (input, output) = document.weight_animation_accessors(&times, &values)?;
                let sampler = clip.samplers.len();
                clip.samplers
                    .push(json!({"input":input,"output":output,"interpolation":"LINEAR"}));
                clip.channels.extend(targets.iter().map(
                    |target| json!({"sampler":sampler,"target":{"node":target,"path":"weights"}}),
                ));
            }
        }
        if !clip.channels.is_empty() {
            animations.push(json!({
                "name": stack.element.name.as_ref(), "channels": clip.channels, "samplers": clip.samplers,
            }));
        }
    }
    if animations.is_empty() && skins.is_empty() {
        return static_scene(document, instances, meshes);
    }
    document.finish_scene(nodes, meshes, roots, animations)
}

fn static_scene(
    document: Document,
    instances: Vec<SceneInstance<'_>>,
    meshes: Vec<Value>,
) -> Result<Vec<u8>> {
    let nodes = instances.into_iter().map(|SceneInstance { node, mesh, .. }| {
        Ok(json!({"name": node.element.name.as_ref(), "mesh": mesh, "matrix": matrix(node.geometry_to_world)?}))
    }).collect::<Result<_>>()?;
    document.finish(nodes, meshes)
}

fn rotation(q: ufbx::Quat) -> Result<[f32; 4]> {
    let value = glam::DQuat::from_xyzw(q.x, q.y, q.z, q.w);
    ensure!(
        value.is_finite() && value.length_squared() > 1e-12,
        "Invalid FBX rotation"
    );
    Ok(value.normalize().to_array().map(|axis| axis as f32))
}

#[derive(Default)]
struct Budget {
    keys: usize,
    channels: usize,
    output: usize,
}

#[derive(Default)]
struct Clip {
    channels: Vec<Value>,
    samplers: Vec<Value>,
}

struct TrackWriter<'a> {
    document: &'a mut Document,
    clip: &'a mut Clip,
    budget: &'a mut Budget,
    interval: [f64; 2],
    target: usize,
}

impl TrackWriter<'_> {
    fn track<const WIDTH: usize>(
        &mut self,
        path: &str,
        kind: &str,
        keys: impl ExactSizeIterator<Item = f64>,
        sample: impl Fn(f64) -> Result<[f32; WIDTH]>,
    ) -> Result<()> {
        if keys.len() == 0 {
            return Ok(());
        }
        ensure!(
            keys.len() <= MAX_KEYS && self.budget.channels < CHANNEL_LIMIT,
            "FBX animation exceeds track budget"
        );
        let [start, end] = self.interval;
        let mut times = Vec::new();
        let mut values = Vec::new();
        let all = std::iter::once(start)
            .chain(keys.filter(|time| *time > start && *time < end))
            .chain([end]);
        for time in all {
            let seconds = (time - start) as f32;
            let value = sample(time)?;
            // glTF float accessors can merge subframe keys at the same representable time.
            if times.last() == Some(&seconds) {
                *values.last_mut().unwrap() = value;
                continue;
            }
            ensure!(
                times.last().is_none_or(|last| *last < seconds),
                "Unordered FBX animation keys"
            );
            ensure!(
                self.budget.keys < MAX_KEYS && self.budget.output < MAX_OUTPUT_ROWS,
                "FBX animation exceeds key budget"
            );
            self.budget.keys += 1;
            self.budget.output += 1;
            times.push(seconds);
            values.push(value);
        }
        self.budget.channels += 1;
        let (input, output) = self.document.animation_accessors(&times, &values, kind)?;
        let sampler = self.clip.samplers.len();
        self.clip
            .samplers
            .push(json!({"input": input, "output": output, "interpolation": "LINEAR"}));
        self.clip
            .channels
            .push(json!({"sampler": sampler, "target": {"node": self.target, "path": path}}));
        Ok(())
    }
}
