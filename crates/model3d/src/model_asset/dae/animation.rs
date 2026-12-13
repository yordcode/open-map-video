//! Convert selected-scene COLLADA transform channels to portable glTF tracks.
use super::{
    Document, Ids, Xml, child, children, fixed, morph, name, number, reference, required, text,
};
use crate::model_animation::{MAX_KEYS as KEYS, MAX_OUTPUT_ROWS};
use crate::model_morph::weight_valid;
use anyhow::{Context, Result, bail, ensure};
use glam::{DMat4, DQuat, DVec3};
use roxmltree::NodeId;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

const CHANNELS: usize = 2048;
const CLIPS: usize = 64;
const SECONDS: f64 = 86400.0;

pub(super) fn convert<'a, 'input>(
    root: Xml<'a, 'input>,
    ids: &Ids<'a, 'input>,
    targets: &HashMap<NodeId, Vec<usize>>,
    morphs: &morph::Animations,
    nodes: &mut [Value],
    document: &mut Document,
) -> Result<Vec<Value>> {
    let mut output = Vec::new();
    let mut budget = Budget::default();
    let lists: Vec<_> = children(root, "library_animation_clips")
        .flat_map(|library| children(library, "animation_clip"))
        .take(CLIPS + 1)
        .collect();
    ensure!(
        lists.len() <= CLIPS,
        "COLLADA exceeds animation clip budget"
    );
    if lists.is_empty() {
        let animation =
            children(root, "library_animations").flat_map(|library| library.descendants());
        if let Some(clip) = write_clip(
            "Animation",
            animation,
            [None, None],
            ids,
            targets,
            morphs,
            nodes,
            document,
            &mut budget,
        )? {
            output.push(clip);
        }
    } else {
        for clip in lists {
            let sources = children(clip, "instance_animation")
                .map(|node| reference(ids, required(node, "url")?, "animation"))
                .collect::<Result<Vec<_>>>()?;
            let interval = [
                clip.attribute("start").map(str::parse).transpose()?,
                clip.attribute("end").map(str::parse).transpose()?,
            ];
            if let Some(clip) = write_clip(
                name(clip),
                sources.into_iter().flat_map(|node| node.descendants()),
                interval,
                ids,
                targets,
                morphs,
                nodes,
                document,
                &mut budget,
            )? {
                output.push(clip);
            }
        }
    }
    Ok(output)
}

#[derive(Default)]
struct Budget {
    read: usize,
    written: usize,
    output_rows: usize,
    channels: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Move,
    Rotate,
    Scale,
    Matrix,
}

impl Kind {
    fn from_node(node: Xml<'_, '_>) -> Option<Self> {
        match node.tag_name().name() {
            "translate" => Some(Self::Move),
            "rotate" => Some(Self::Rotate),
            "scale" => Some(Self::Scale),
            "matrix" => Some(Self::Matrix),
            _ => None,
        }
    }
    fn width(self) -> usize {
        match self {
            Self::Move | Self::Scale => 3,
            Self::Rotate => 4,
            Self::Matrix => 16,
        }
    }
}

struct Group<'a, 'input> {
    transform: Xml<'a, 'input>,
    kind: Kind,
    tracks: Vec<Track>,
}

#[allow(clippy::too_many_arguments)]
fn write_clip<'a, 'input>(
    name: &str,
    source: impl Iterator<Item = Xml<'a, 'input>>,
    interval: [Option<f64>; 2],
    ids: &Ids<'a, 'input>,
    targets: &HashMap<NodeId, Vec<usize>>,
    morphs: &morph::Animations,
    nodes: &mut [Value],
    document: &mut Document,
    budget: &mut Budget,
) -> Result<Option<Value>> {
    let mut index = HashMap::new();
    let mut groups: Vec<Group<'a, 'input>> = Vec::new();
    let mut weight_index = HashMap::new();
    let mut weight_groups: Vec<(NodeId, Vec<Track>)> = Vec::new();
    let mut seen = HashSet::new();
    for channel in source.filter(|node| node.has_tag_name("channel")) {
        if !seen.insert(channel.id()) {
            continue;
        }
        let Some((transform, member)) = resolve(ids, required(channel, "target")?) else {
            continue;
        };
        let weight_targets = morphs.addresses(transform.id(), member)?;
        if !weight_targets.is_empty() {
            let sampler = reference(ids, required(channel, "source")?, "sampler")?;
            for (source, offset, width) in weight_targets {
                let track = Track::read(ids, sampler, offset, width, budget)?;
                let group = *weight_index.entry(source).or_insert_with(|| {
                    weight_groups.push((source, Vec::new()));
                    weight_groups.len() - 1
                });
                ensure!(
                    !weight_groups[group]
                        .1
                        .iter()
                        .any(|other| track.overlaps(other)),
                    "Conflicting COLLADA morph weight channels"
                );
                weight_groups[group].1.push(track);
            }
            continue;
        }
        let Some(kind) = Kind::from_node(transform) else {
            continue;
        };
        if !targets.contains_key(&transform.id()) {
            continue;
        }
        let offset = component(kind, member)?;
        let width = if offset.is_some() { 1 } else { kind.width() };
        let sampler = reference(ids, required(channel, "source")?, "sampler")?;
        let track = Track::read(ids, sampler, offset.unwrap_or(0), width, budget)?;
        ensure!(
            kind != Kind::Matrix || track.tangents.is_none(),
            "COLLADA Bézier matrix animation is unsupported"
        );
        let group = *index.entry(transform.id()).or_insert_with(|| {
            groups.push(Group {
                transform,
                kind,
                tracks: Vec::new(),
            });
            groups.len() - 1
        });
        ensure!(
            !groups[group]
                .tracks
                .iter()
                .any(|other| track.overlaps(other)),
            "Conflicting COLLADA channels on one transform"
        );
        groups[group].tracks.push(track);
    }
    if groups.is_empty() && weight_groups.is_empty() {
        return Ok(None);
    }
    let times = || {
        groups
            .iter()
            .flat_map(|group| &group.tracks)
            .chain(weight_groups.iter().flat_map(|(_, tracks)| tracks))
            .flat_map(|track| track.times.iter().copied())
    };
    let start = interval[0].unwrap_or_else(|| times().fold(f64::INFINITY, f64::min));
    let end = interval[1].unwrap_or_else(|| times().fold(f64::NEG_INFINITY, f64::max));
    ensure!(
        start.is_finite() && end.is_finite() && end >= start && end - start <= SECONDS,
        "Invalid COLLADA clip interval"
    );

    let mut writer = ClipWriter {
        document,
        budget,
        channels: Vec::new(),
        samplers: Vec::new(),
    };
    for group in groups {
        let targets = &targets[&group.transform.id()];
        let (times, poses, step) = group.bake([start, end])?;
        let rest = group.rest()?;
        for &target in targets {
            let node = nodes[target].as_object_mut().unwrap();
            node.remove("matrix");
            node.insert("translation".into(), json!(rest.position));
            node.insert("rotation".into(), json!(rest.orientation));
            node.insert("scale".into(), json!(rest.scale));
        }
        if matches!(group.kind, Kind::Move | Kind::Matrix) {
            writer.write(
                targets,
                "translation",
                "VEC3",
                &times,
                poses.iter().map(|pose| pose.position),
                step,
            )?;
        }
        if matches!(group.kind, Kind::Rotate | Kind::Matrix) {
            writer.write(
                targets,
                "rotation",
                "VEC4",
                &times,
                poses.iter().map(|pose| pose.orientation),
                step,
            )?;
        }
        if matches!(group.kind, Kind::Scale | Kind::Matrix) {
            writer.write(
                targets,
                "scale",
                "VEC3",
                &times,
                poses.iter().map(|pose| pose.scale),
                step,
            )?;
        }
    }
    for (source, tracks) in weight_groups {
        let group = morphs.source(source);
        let (knots, step) = sample_knots(&tracks, [start, end], false)?;
        let width = group.defaults.len();
        writer.reserve(&group.nodes, knots.len(), width)?;
        let mut values = Vec::with_capacity(knots.len() * width);
        let mut times = Vec::with_capacity(knots.len());
        for (time, _, source) in knots {
            times.push(time);
            let start = values.len();
            values.extend_from_slice(&group.defaults);
            for track in &tracks {
                let segment = track.segment(source);
                for component in 0..track.width {
                    let value = track.sample_component(source, segment, component)? as f32;
                    ensure!(weight_valid(value), "Invalid COLLADA animated morph weight");
                    values[start + track.offset + component] = value;
                }
            }
        }
        let (input, output) = writer
            .document
            .weight_animation_accessors(&times, &values)?;
        writer.sampler(&group.nodes, "weights", input, output, step);
    }
    Ok(Some(
        json!({"name":name,"channels":writer.channels,"samplers":writer.samplers}),
    ))
}

fn resolve<'a, 'input>(
    ids: &Ids<'a, 'input>,
    address: &'a str,
) -> Option<(Xml<'a, 'input>, &'a str)> {
    let Some((root, path)) = address.split_once('/') else {
        if let Some(&node) = ids.get(address) {
            return Some((node, ""));
        }
        let (id, member) = address.split_at(address.find('(')?);
        return ids.get(id).copied().map(|node| (node, member));
    };
    let mut node = *ids.get(root)?;
    let mut parts = path.split('/').peekable();
    while let Some(part) = parts.next() {
        let find = |sid| {
            node.children().find(|child| {
                child.attribute("sid") == Some(sid) || child.attribute("id") == Some(sid)
            })
        };
        let (next, member) = if let Some(exact) = find(part) {
            (exact, "")
        } else {
            let i = part.find('(').or_else(|| part.rfind('.'))?;
            let (sid, member) = part.split_at(i);
            (find(sid)?, member)
        };
        node = next;
        if parts.peek().is_none() {
            return Some((node, member));
        }
        if node.has_tag_name("instance_node") {
            node = reference(ids, node.attribute("url")?, "node").ok()?;
        }
    }
    None
}

fn component(kind: Kind, member: &str) -> Result<Option<usize>> {
    if member.is_empty() {
        return Ok(None);
    }
    let component = match member.to_ascii_uppercase().as_str() {
        ".X" if kind != Kind::Matrix => 0,
        ".Y" if kind != Kind::Matrix => 1,
        ".Z" if kind != Kind::Matrix => 2,
        ".ANGLE" if kind == Kind::Rotate => 3,
        _ => {
            let indices = member
                .strip_prefix('(')
                .and_then(|s| s.strip_suffix(')'))
                .context("Unsupported COLLADA transform target")?;
            if let Some((row, column)) = indices.split_once(")(") {
                let row: usize = row.parse()?;
                let column: usize = column.parse()?;
                ensure!(
                    kind == Kind::Matrix && row < 4 && column < 4,
                    "Invalid COLLADA matrix index"
                );
                row * 4 + column
            } else {
                indices.parse()?
            }
        }
    };
    ensure!(
        component < kind.width(),
        "Invalid COLLADA transform component"
    );
    Ok(Some(component))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Curve {
    Linear,
    Step,
    Bezier,
}

struct Tangents {
    incoming: Vec<f64>,
    outgoing: Vec<f64>,
}

struct Track {
    offset: usize,
    width: usize,
    times: Vec<f64>,
    values: Vec<f64>,
    curves: Vec<Curve>,
    tangents: Option<Tangents>,
}

impl Track {
    fn read(
        ids: &Ids<'_, '_>,
        sampler: Xml<'_, '_>,
        offset: usize,
        width: usize,
        budget: &mut Budget,
    ) -> Result<Self> {
        let input = |semantic| -> Result<Option<_>> {
            children(sampler, "input")
                .find(|node| node.attribute("semantic") == Some(semantic))
                .map(|node| reference(ids, required(node, "source")?, "source"))
                .transpose()
        };
        let times = data::<f64>(
            ids,
            input("INPUT")?.context("Missing COLLADA animation input")?,
            "float_array",
            1,
        )?;
        ensure!(
            !times.is_empty()
                && times.iter().all(|t| t.is_finite())
                && times.windows(2).all(|pair| pair[0] < pair[1]),
            "Invalid COLLADA animation timestamps"
        );
        budget.read += times.len();
        ensure!(
            budget.read <= KEYS,
            "COLLADA animation exceeds source key budget"
        );
        let values = data::<f64>(
            ids,
            input("OUTPUT")?.context("Missing COLLADA animation output")?,
            "float_array",
            width,
        )?;
        ensure!(
            values.len() == times.len() * width && values.iter().all(|v| v.is_finite()),
            "Invalid COLLADA animation output"
        );
        let curves = if let Some(source) = input("INTERPOLATION")? {
            let names = data::<String>(ids, source, "Name_array", 1)?;
            ensure!(
                names.len() == times.len(),
                "Invalid COLLADA interpolation count"
            );
            names
                .iter()
                .map(|name| match name.as_str() {
                    "STEP" => Ok(Curve::Step),
                    "LINEAR" => Ok(Curve::Linear),
                    "BEZIER" => Ok(Curve::Bezier),
                    _ => bail!("Unsupported COLLADA interpolation {name}"),
                })
                .collect::<Result<_>>()?
        } else {
            vec![Curve::Linear; times.len()]
        };
        let tangents = if curves.contains(&Curve::Bezier) {
            let read = |semantic| -> Result<Vec<f64>> {
                let source = input(semantic)?.context("Missing COLLADA Bézier tangents")?;
                let data = data::<f64>(ids, source, "float_array", width * 2)?;
                ensure!(
                    data.len() == times.len() * width * 2 && data.iter().all(|v| v.is_finite()),
                    "Invalid COLLADA Bézier tangents"
                );
                Ok(data)
            };
            Some(Tangents {
                incoming: read("IN_TANGENT")?,
                outgoing: read("OUT_TANGENT")?,
            })
        } else {
            None
        };
        Ok(Self {
            offset,
            width,
            times,
            values,
            curves,
            tangents,
        })
    }

    fn overlaps(&self, other: &Self) -> bool {
        self.offset < other.offset + other.width && other.offset < self.offset + self.width
    }

    fn segment(&self, time: f64) -> (usize, usize, f64) {
        let i = self.times.partition_point(|key| *key <= time);
        let left = i.saturating_sub(1);
        if i == 0 || i == self.times.len() || self.curves[left] == Curve::Step {
            return (left, left, 0.0);
        }
        (
            left,
            i,
            (time - self.times[left]) / (self.times[i] - self.times[left]),
        )
    }

    fn value(&self, index: usize) -> &[f64] {
        &self.values[index * self.width..(index + 1) * self.width]
    }

    fn sample_component(
        &self,
        time: f64,
        (a, b, phase): (usize, usize, f64),
        component: usize,
    ) -> Result<f64> {
        let from = self.value(a)[component];
        let to = self.value(b)[component];
        if a == b || self.curves[a] != Curve::Bezier {
            return Ok(from * (1.0 - phase) + to * phase);
        }
        let tangents = self
            .tangents
            .as_ref()
            .context("Missing COLLADA Bézier tangents")?;
        let out = (a * self.width + component) * 2;
        let next = (b * self.width + component) * 2;
        let x = [
            self.times[a],
            tangents.outgoing[out],
            tangents.incoming[next],
            self.times[b],
        ];
        let y = [
            from,
            tangents.outgoing[out + 1],
            tangents.incoming[next + 1],
            to,
        ];
        ensure!(
            (x[0]..=x[3]).contains(&x[1]) && (x[0]..=x[3]).contains(&x[2]),
            "Invalid COLLADA Bézier time handle"
        );
        let (mut left, mut right) = (0.0, 1.0);
        for _ in 0..32 {
            let middle = (left + right) * 0.5;
            if cubic(x, middle) < time {
                left = middle;
            } else {
                right = middle;
            }
        }
        Ok(cubic(y, (left + right) * 0.5))
    }
}

fn cubic([a, b, c, d]: [f64; 4], t: f64) -> f64 {
    let s = 1.0 - t;
    s * s * s * a + 3.0 * t * s * s * b + 3.0 * t * t * s * c + t * t * t * d
}

fn data<'a, 'input, T: std::str::FromStr>(
    ids: &Ids<'a, 'input>,
    source: Xml<'a, 'input>,
    tag: &str,
    width: usize,
) -> Result<Vec<T>> {
    let accessor = child(source, "technique_common")
        .and_then(|node| child(node, "accessor"))
        .context("Missing COLLADA animation accessor")?;
    // Some COLLADA exporters omit the fragment marker in array accessors.
    let uri = required(accessor, "source")?;
    let array = ids
        .get(uri.strip_prefix('#').unwrap_or(uri))
        .copied()
        .filter(|array| array.has_tag_name(tag))
        .with_context(|| format!("Missing COLLADA {tag} reference {uri}"))?;
    let offset = number(accessor, "offset", 0)?;
    let stride = number(accessor, "stride", 1)?;
    let count = number(accessor, "count", 0)?;
    let declared = number(array, "count", 0)?;
    ensure!(
        (width..=64).contains(&stride) && count <= KEYS && declared <= KEYS * 64 && count > 0,
        "Invalid COLLADA animation accessor"
    );
    ensure!(
        offset
            .saturating_add((count - 1) * stride)
            .saturating_add(width)
            <= declared,
        "COLLADA animation accessor runs past its array"
    );
    let mut output = Vec::with_capacity(count * width);
    let mut tokens = text(array).split_ascii_whitespace().skip(offset);
    for row in 0..count {
        for _ in 0..width {
            output.push(
                tokens
                    .next()
                    .context("Truncated COLLADA animation array")?
                    .parse()
                    .ok()
                    .context("Invalid COLLADA animation value")?,
            );
        }
        if row + 1 < count {
            for _ in width..stride {
                tokens.next();
            }
        }
    }
    Ok(output)
}

#[derive(Clone, Copy)]
struct Pose {
    position: [f32; 3],
    orientation: [f32; 4],
    scale: [f32; 3],
}

impl Pose {
    fn trs(position: DVec3, orientation: DQuat, scale: DVec3) -> Self {
        Self {
            position: position.as_vec3().to_array(),
            orientation: orientation.as_quat().to_array(),
            scale: scale.as_vec3().to_array(),
        }
    }

    fn matrix(values: &[f64]) -> Result<Self> {
        let matrix = DMat4::from_cols_array(values.try_into()?).transpose();
        ensure!(
            matrix.is_finite()
                && matrix.row(3).abs_diff_eq(glam::DVec4::W, 1e-9)
                && matrix.determinant().abs() > 1e-15,
            "Invalid COLLADA animated matrix"
        );
        let (scale, rotation, translation) = matrix.to_scale_rotation_translation();
        ensure!(
            matrix.abs_diff_eq(
                DMat4::from_scale_rotation_translation(scale, rotation, translation),
                1e-6
            ),
            "COLLADA animated matrix contains shear"
        );
        Ok(Self::trs(translation, rotation, scale))
    }

    fn mix(self, next: Self, phase: f64) -> Self {
        let fraction = phase as f32;
        let position = glam::Vec3::from(self.position)
            .lerp(next.position.into(), fraction)
            .to_array();
        let scale = glam::Vec3::from(self.scale)
            .lerp(next.scale.into(), fraction)
            .to_array();
        let orientation = glam::Quat::from_array(self.orientation)
            .slerp(glam::Quat::from_array(next.orientation), fraction)
            .to_array();
        Self {
            position,
            orientation,
            scale,
        }
    }
}

impl Group<'_, '_> {
    fn base(&self) -> Result<[f64; 16]> {
        if self.kind == Kind::Matrix {
            return fixed(self.transform);
        }
        let mut values = [0.0; 16];
        if self.kind == Kind::Rotate {
            values[..4].copy_from_slice(&fixed::<4>(self.transform)?);
        } else {
            values[..3].copy_from_slice(&fixed::<3>(self.transform)?);
        }
        Ok(values)
    }

    fn pose(&self, values: &[f64; 16]) -> Result<Pose> {
        let xyz = DVec3::from_slice(values);
        Ok(match self.kind {
            Kind::Move => Pose::trs(xyz, DQuat::IDENTITY, DVec3::ONE),
            Kind::Scale => Pose::trs(DVec3::ZERO, DQuat::IDENTITY, xyz),
            Kind::Rotate => Pose::trs(
                DVec3::ZERO,
                DQuat::from_axis_angle(
                    xyz.try_normalize().context("Zero COLLADA rotation axis")?,
                    values[3].to_radians(),
                ),
                DVec3::ONE,
            ),
            Kind::Matrix => return Pose::matrix(values),
        })
    }

    fn rest(&self) -> Result<Pose> {
        self.pose(&self.base()?)
    }

    fn sample(&self, time: f64, mut values: [f64; 16]) -> Result<Pose> {
        if self.kind == Kind::Matrix && self.tracks[0].width == 16 {
            let track = &self.tracks[0];
            let (a, b, dt) = track.segment(time);
            return Ok(Pose::matrix(track.value(a))?.mix(Pose::matrix(track.value(b))?, dt));
        }
        for track in &self.tracks {
            let segment = track.segment(time);
            for i in 0..track.width {
                values[track.offset + i] = track.sample_component(time, segment, i)?;
            }
        }
        self.pose(&values)
    }

    fn bake(&self, interval: [f64; 2]) -> Result<(Vec<f32>, Vec<Pose>, bool)> {
        let (knots, all_step) = sample_knots(&self.tracks, interval, self.kind == Kind::Rotate)?;
        let rest = self.base()?;
        let poses = knots
            .iter()
            .map(|&(_, _, source)| self.sample(source, rest))
            .collect::<Result<_>>()?;
        Ok((
            knots.into_iter().map(|knot| knot.0).collect(),
            poses,
            all_step,
        ))
    }
}
type Knot = (f32, u8, f64);

fn sample_knots(
    tracks: &[Track],
    [start, end]: [f64; 2],
    rotate: bool,
) -> Result<(Vec<Knot>, bool)> {
    let all_step = tracks.iter().all(|track| {
        track
            .curves
            .iter()
            .take(track.times.len() - 1)
            .all(|curve| *curve == Curve::Step)
    });
    let mut knots = vec![(0.0_f32, 3, start), ((end - start) as f32, 3, end)];
    for track in tracks {
        for (i, &time) in track.times.iter().enumerate() {
            if time <= start || time > end {
                continue;
            }
            let t = (time - start) as f32;
            knots.push((t, 2, time));
            if !all_step && i > 0 && track.curves[i - 1] == Curve::Step && t > 0.0 {
                // Bridge a mixed step at the closest earlier glTF time.
                knots.push((t.next_down(), 1, time.next_down()));
            }
        }
    }
    if (rotate && !all_step) || tracks.iter().any(|track| track.tangents.is_some()) {
        let steps = ((end - start) * 60.0).ceil() as usize;
        ensure!(
            steps <= KEYS.saturating_sub(knots.len()),
            "COLLADA animation exceeds sampling budget"
        );
        knots.extend((1..steps).map(|i| {
            let elapsed = i as f64 * (end - start) / steps as f64;
            (elapsed as f32, 0, start + elapsed)
        }));
    }
    if rotate {
        // Keep rapid full turns even when two source keys fall in one output frame.
        for track in tracks {
            if !(track.offset..track.offset + track.width).contains(&3) {
                continue;
            }
            let angle = 3 - track.offset;
            for (i, pair) in track.times.windows(2).enumerate() {
                if track.curves[i] != Curve::Linear {
                    continue;
                }
                let from = pair[0].max(start);
                let to = pair[1].min(end);
                if to <= from {
                    continue;
                }
                let amount = (track.value(i + 1)[angle] - track.value(i)[angle]).abs();
                let steps = (amount * (to - from) / (pair[1] - pair[0]) / 90.0).ceil() as usize;
                ensure!(
                    steps <= KEYS.saturating_sub(knots.len()),
                    "COLLADA rotation exceeds sampling budget"
                );
                knots.extend((1..steps).map(|j| {
                    let source = from + (to - from) * j as f64 / steps as f64;
                    ((source - start) as f32, 0, source)
                }));
            }
        }
    }
    // Sample authored knots at source precision and only quantize the output clock.
    knots.sort_by(|a, b| {
        a.0.total_cmp(&b.0)
            .then_with(|| b.1.cmp(&a.1))
            .then_with(|| b.2.total_cmp(&a.2))
    });
    knots.dedup_by_key(|knot| knot.0.to_bits());
    Ok((knots, all_step))
}

struct ClipWriter<'a> {
    document: &'a mut Document,
    budget: &'a mut Budget,
    channels: Vec<Value>,
    samplers: Vec<Value>,
}

impl ClipWriter<'_> {
    fn reserve(&mut self, nodes: &[usize], keys: usize, rows: usize) -> Result<()> {
        let keys = keys * nodes.len();
        self.budget.channels += nodes.len();
        self.budget.written += keys;
        self.budget.output_rows += keys * rows;
        ensure!(
            self.budget.channels <= CHANNELS
                && self.budget.written <= KEYS
                && self.budget.output_rows <= MAX_OUTPUT_ROWS,
            "COLLADA animation exceeds output budget"
        );
        Ok(())
    }

    fn write<const WIDTH: usize>(
        &mut self,
        nodes: &[usize],
        path: &str,
        kind: &str,
        times: &[f32],
        values: impl Iterator<Item = [f32; WIDTH]>,
        step: bool,
    ) -> Result<()> {
        self.reserve(nodes, times.len(), 1)?;
        let (input, output) =
            self.document
                .animation_accessors(times, &values.collect::<Vec<_>>(), kind)?;
        self.sampler(nodes, path, input, output, step);
        Ok(())
    }

    fn sampler(&mut self, nodes: &[usize], path: &str, input: usize, output: usize, step: bool) {
        let index = self.samplers.len();
        self.samplers.push(
            json!({"input":input,"output":output,"interpolation":if step {"STEP"} else {"LINEAR"}}),
        );
        self.channels.extend(
            nodes
                .iter()
                .map(|node| json!({"sampler":index,"target":{"node":node,"path":path}})),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bezier_time_handles_produce_nonlinear_component_motion() {
        let track = Track {
            offset: 0,
            width: 1,
            times: vec![0., 1.],
            values: vec![0., 1.],
            curves: vec![Curve::Bezier, Curve::Linear],
            tangents: Some(Tangents {
                incoming: vec![0., 0., 0.8, 0.],
                outgoing: vec![0.2, 0., 1., 1.],
            }),
        };
        let value = track.sample_component(0.5, track.segment(0.5), 0).unwrap();
        assert!((value - 0.125).abs() < 1e-8);
    }
}
