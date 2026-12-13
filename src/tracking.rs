//! Saved footage-space motion. Analysis samples and manual corrections remain separate.
use serde::{Deserialize, Serialize};
fn key(prefix: &str) -> String {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let time = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    format!(
        "{prefix}-{time:x}-{:x}-{:x}",
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    )
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct LayerId(pub u64);
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct AssetId(pub String);
impl AssetId {
    pub fn new() -> Self {
        Self(key("asset"))
    }
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TrackId(pub String);
impl TrackId {
    pub fn new() -> Self {
        Self(key("track"))
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Pose {
    pub center: [f32; 2],
    pub scale: f32,
    pub rotation: f32,
}
impl Default for Pose {
    fn default() -> Self {
        Self {
            center: [0.5, 0.5],
            scale: 1.0,
            rotation: 0.0,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sample {
    pub time: f32,
    pub pose: Pose,
    pub confidence: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plane: Option<crate::tracking_plane::Plane>,
}
impl Default for Sample {
    fn default() -> Self {
        Self {
            time: 0.0,
            pose: Pose::default(),
            confidence: 1.0,
            plane: None,
        }
    }
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Track {
    pub id: TrackId,
    pub asset: AssetId,
    pub name: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(crate) object_anchor: bool,
    pub samples: Vec<Sample>,
    pub analysis_fingerprint: Option<crate::media_source::Fingerprint>,
    pub analysis_settings: Option<crate::motion_analysis::Settings>,
    pub analysis_report: Option<crate::motion_analysis::Report>,
    pub corrections: Vec<Sample>,
    /// Inclusive footage-time intervals; empty means no valid estimates. Manual keys override their own frames.
    pub intervals: Vec<[f32; 2]>,
}
fn clean_samples(samples: &mut Vec<Sample>) {
    samples.retain(|s| {
        s.plane.is_none_or(|plane| plane.valid())
            && s.time.is_finite()
            && (0.0..=86400.0).contains(&s.time)
            && s.pose.center.iter().all(|v| v.is_finite())
            && s.pose.scale.is_finite()
            && s.pose.scale > 0.0
            && s.pose.rotation.is_finite()
    });
    for s in samples.iter_mut() {
        for v in &mut s.pose.center {
            *v = v.clamp(-10.0, 10.0);
        }
        s.pose.scale = s.pose.scale.clamp(0.001, 1000.0);
        s.pose.rotation = s.pose.rotation.rem_euclid(360.0);
        s.confidence = if s.confidence.is_finite() {
            s.confidence.clamp(0.0, 1.0)
        } else {
            0.0
        };
    }
    samples.sort_by(|a, b| a.time.total_cmp(&b.time));
    let mut unique: Vec<Sample> = vec![];
    for sample in std::mem::take(samples) {
        if let Some(last) = unique.last_mut()
            && last.time == sample.time
        {
            *last = sample;
        } else {
            unique.push(sample);
        }
    }
    *samples = unique;
}
impl Track {
    pub fn normalize(&mut self) {
        if let Some(fingerprint) = &mut self.analysis_fingerprint
            && !fingerprint.normalize()
        {
            self.analysis_fingerprint = None;
            self.analysis_report = None;
        }
        clean_samples(&mut self.samples);
        clean_samples(&mut self.corrections);
        for key in &mut self.corrections {
            key.confidence = 1.0;
        }
        self.intervals.retain(|r| {
            r[0].is_finite() && r[1].is_finite() && r[0] >= 0.0 && r[1] >= r[0] && r[1] <= 86400.0
        });
        self.intervals.sort_by(|a, b| a[0].total_cmp(&b[0]));
        let mut merged: Vec<[f32; 2]> = vec![];
        for range in std::mem::take(&mut self.intervals) {
            if let Some(last) = merged.last_mut()
                && range[0] <= last[1]
            {
                last[1] = last[1].max(range[1]);
            } else {
                merged.push(range);
            }
        }
        self.intervals = merged;
    }
    #[cfg(test)]
    pub fn correct(&mut self, time: f32, pose: Pose) {
        self.correct_pose(time, pose, None, 1.0);
    }

    fn correct_pose(
        &mut self,
        time: f32,
        pose: Pose,
        sampled: Option<Sample>,
        aspect: f32,
    ) -> bool {
        let plane = if let Some(Sample {
            pose: before,
            plane: Some(plane),
            ..
        }) = sampled
        {
            let Some(adjusted) = plane.adjusted_pose(before, pose, aspect) else {
                return false;
            };
            Some(adjusted)
        } else {
            None
        };
        self.corrections.push(Sample {
            time,
            pose,
            confidence: 1.0,
            plane,
        });
        clean_samples(&mut self.corrections);
        for sample in &mut self.corrections {
            sample.confidence = 1.0;
        }
        true
    }
    pub fn replace_analysis(&mut self, samples: Vec<Sample>, intervals: Vec<[f32; 2]>) {
        self.samples = samples;
        self.analysis_fingerprint = None;
        self.analysis_report = None;
        self.intervals = intervals;
        self.normalize();
    }
    #[cfg(test)]
    pub fn sample(&self, time: f32) -> Option<Sample> {
        self.sample_with(time, true, 1.0, false)
    }
    pub fn sample_on(
        &self,
        video: &crate::video::VideoClip,
        time: f32,
        aspect: f32,
    ) -> Option<Sample> {
        if self.asset != video.asset_id {
            return None;
        }
        self.sample_with(
            time,
            video.estimates_match(self.analysis_fingerprint.as_ref()),
            aspect,
            false,
        )
    }
    /// Perspective consumers fail closed on collapsed map interpolation; rigid followers keep their pose.
    pub fn projective_on(
        &self,
        video: &crate::video::VideoClip,
        time: f32,
        aspect: f32,
    ) -> Option<Sample> {
        if self.asset != video.asset_id {
            return None;
        }
        self.sample_with(
            time,
            video.estimates_match(self.analysis_fingerprint.as_ref()),
            aspect,
            true,
        )
    }
    fn sample_with(
        &self,
        time: f32,
        estimated: bool,
        aspect: f32,
        projective: bool,
    ) -> Option<Sample> {
        if !time.is_finite() || time < 0.0 {
            return None;
        }
        if let Ok(index) = self
            .corrections
            .binary_search_by(|s| s.time.total_cmp(&time))
        {
            return self.corrections.get(index).copied();
        }
        let range = *self
            .intervals
            .iter()
            .find(|range| time >= range[0] && time <= range[1])?;
        self.sample_in_range(time, estimated, aspect, projective, range)
    }
    fn sample_in_range(
        &self,
        time: f32,
        estimated: bool,
        aspect: f32,
        projective: bool,
        range: [f32; 2],
    ) -> Option<Sample> {
        let neighbors = |keys: &[Sample]| {
            let index = keys.partition_point(|key| key.time <= time);
            let prev = index
                .checked_sub(1)
                .and_then(|i| keys.get(i))
                .filter(|key| key.time >= range[0])
                .copied();
            let next = keys.get(index).filter(|key| key.time <= range[1]).copied();
            (prev, next)
        };
        let (a, b) = neighbors(if estimated { &self.samples } else { &[] });
        let (c, d) = neighbors(&self.corrections);
        let prev = match (a, c) {
            (Some(a), Some(c)) => Some(if c.time >= a.time { c } else { a }),
            (a, c) => c.or(a),
        };
        let next = match (b, d) {
            (Some(b), Some(d)) => Some(if d.time <= b.time { d } else { b }),
            (b, d) => d.or(b),
        };
        let (a, b) = match (prev, next) {
            (Some(a), Some(b)) => (a, b),
            (Some(a), None) => (a, a),
            (None, Some(b)) => (b, b),
            _ => return None,
        };
        let k = if b.time > a.time {
            ((time - a.time) / (b.time - a.time)).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let lerp = |a: f32, b: f32| a + (b - a) * k;
        let angle = (b.pose.rotation - a.pose.rotation + 180.0).rem_euclid(360.0) - 180.0;
        let plane = if a.plane.is_some() || b.plane.is_some() {
            let affine = |s: Sample| {
                s.plane
                    .or_else(|| crate::tracking_plane::Plane::from_pose(s.pose, aspect))
            };
            // A collapsed projective interpolation has no guessed affine substitute.
            let plane = affine(a)
                .zip(affine(b))
                .and_then(|(a, b)| a.interpolate(b, k));
            if projective && plane.is_none() {
                return None;
            }
            plane
        } else {
            None
        };
        Some(Sample {
            time,
            pose: Pose {
                center: [
                    lerp(a.pose.center[0], b.pose.center[0]),
                    lerp(a.pose.center[1], b.pose.center[1]),
                ],
                scale: lerp(a.pose.scale.ln(), b.pose.scale.ln()).exp(),
                rotation: (a.pose.rotation + angle * k).rem_euclid(360.0),
            },
            confidence: lerp(a.confidence, b.confidence),
            plane,
        })
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Binding {
    pub owner: LayerId,
    /// Additional timeline segments created by splitting this owner; duplicates are independent.
    pub segments: Vec<LayerId>,
    /// Screen-normalized frame at attachment; scale is source-width in frame-height units.
    pub reference: Option<Pose>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model_reference: Option<crate::model_follow::Reference>,
    pub track: TrackId,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) shared_anchor: Option<SharedAnchor>,
    pub offset: [f32; 2],
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) anchor_keys: Vec<AnchorKey>,
    pub follow_scale: bool,
    pub follow_rotation: bool,
    pub min_confidence: f32,
}
impl Default for Binding {
    fn default() -> Self {
        Self {
            owner: LayerId::default(),
            segments: vec![],
            reference: None,
            model_reference: None,
            track: TrackId::default(),
            shared_anchor: None,
            offset: [0.0, 0.0],
            anchor_keys: Vec::new(),
            follow_scale: true,
            follow_rotation: true,
            min_confidence: 0.4,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct SharedAnchor {
    pub track: TrackId,
    pub offset: [f32; 2],
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub anchor_keys: Vec<AnchorKey>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct AnchorKey {
    time: f32,
    delta: [f32; 2],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pose: Option<Pose>,
}

fn normalize_anchor_keys(keys: &mut Vec<AnchorKey>) {
    keys.retain(|key| {
        (0.0..=86400.0).contains(&key.time)
            && key.delta.iter().all(|v| v.is_finite() && v.abs() <= 10.0)
            && key.pose.is_none_or(|pose| {
                pose.center.iter().all(|v| v.is_finite() && v.abs() <= 32.0)
                    && pose.scale.is_finite()
                    && pose.scale > 0.0
                    && pose.rotation.is_finite()
            })
    });
    keys.sort_by(|a, b| a.time.total_cmp(&b.time));
    keys.dedup_by(|a, b| (a.time - b.time).abs() < 1e-5);
    keys.truncate(256);
}

impl Binding {
    fn recovery_pose(&self, time: f32) -> Option<Pose> {
        let keys = &self.anchor_keys;
        let i = keys.partition_point(|key| key.time < time);
        if let Some(key) = keys.get(i).filter(|key| (key.time - time).abs() < 0.0001) {
            return key.pose;
        }
        let a = keys.get(i.checked_sub(1)?)?;
        if (a.time - time).abs() < 0.0001 {
            return a.pose;
        }
        let b = keys.get(i)?;
        let (from, to) = (a.pose?, b.pose?);
        let k = (time - a.time) / (b.time - a.time);
        let lerp = |a, b| a + (b - a) * k;
        Some(Pose {
            center: std::array::from_fn(|axis| lerp(from.center[axis], to.center[axis])),
            scale: lerp(from.scale, to.scale),
            rotation: from.rotation
                + k * ((to.rotation - from.rotation + 180.0).rem_euclid(360.0) - 180.0),
        })
    }
    fn anchor_delta(&self, time: f32) -> [f32; 2] {
        let keys = &self.anchor_keys;
        if keys.is_empty() {
            return [0.0; 2];
        }
        let i = keys.partition_point(|k| k.time <= time);
        let a = keys[i.saturating_sub(1)];
        let b = keys[i.min(keys.len() - 1)];
        let k = if a.time == b.time {
            0.0
        } else {
            (time - a.time) / (b.time - a.time)
        };
        std::array::from_fn(|axis| a.delta[axis] + (b.delta[axis] - a.delta[axis]) * k)
    }
    pub fn contains_owner(&self, id: LayerId) -> bool {
        self.owner == id || self.segments.contains(&id)
    }
    pub(crate) fn track_ids(&self) -> impl Iterator<Item = &TrackId> {
        std::iter::once(&self.track).chain(self.shared_anchor.iter().map(|anchor| &anchor.track))
    }
    pub fn normalize(&mut self) {
        normalize_anchor_keys(&mut self.anchor_keys);
        if let Some(shared) = &mut self.shared_anchor {
            normalize_anchor_keys(&mut shared.anchor_keys);
        }
        if self.reference.is_some_and(|p| {
            !p.center.iter().all(|v| v.is_finite())
                || !p.scale.is_finite()
                || p.scale <= 0.0
                || !p.rotation.is_finite()
        }) {
            self.reference = None;
        }
        let mut seen = std::collections::HashSet::from([self.owner]);
        self.segments.retain(|id| id.0 != 0 && seen.insert(*id));
        for v in &mut self.offset {
            *v = if v.is_finite() {
                v.clamp(-10.0, 10.0)
            } else {
                0.0
            };
        }
        if self.shared_anchor.as_ref().is_some_and(|shared| {
            shared.track == self.track
                || shared.track.0.is_empty()
                || !shared
                    .offset
                    .iter()
                    .all(|v| v.is_finite() && v.abs() <= 10.0)
        }) {
            self.shared_anchor = None;
        }
        self.min_confidence = if self.min_confidence.is_finite() {
            self.min_confidence.clamp(0.0, 1.0)
        } else {
            0.4
        };
    }
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Store {
    pub tracks: Vec<Track>,
}
impl Store {
    pub fn normalize(&mut self) {
        let mut used = std::collections::HashSet::new();
        self.tracks.retain(|track| !track.asset.0.is_empty());
        for track in &mut self.tracks {
            track.normalize();
            if track.id.0.is_empty() || used.contains(&track.id) {
                track.id = TrackId::new();
            }
            used.insert(track.id.clone());
        }
    }
    pub fn insert(&mut self, mut track: Track) -> anyhow::Result<TrackId> {
        if track.asset.0.is_empty() {
            anyhow::bail!("Track needs a video asset identity");
        }
        track.normalize();
        if track.id.0.is_empty() || self.get(&track.id).is_some() {
            track.id = TrackId::new();
        }
        let id = track.id.clone();
        self.tracks.push(track);
        Ok(id)
    }
    pub fn get(&self, id: &TrackId) -> Option<&Track> {
        self.tracks.iter().find(|track| &track.id == id)
    }
}
/// Manual source-space keys. Automatic analysis writes estimates without replacing these corrections.
pub fn inspector(
    ui: &mut egui::Ui,
    project: &mut crate::project::Project,
    index: usize,
    time: f32,
) -> Option<f32> {
    let (video, start, end, aspect) = match project.layers.get(index) {
        Some(crate::project::Layer::Overlay {
            media,
            start,
            end,
            aspect,
            ..
        }) => {
            let video = media.video.as_ref()?.clone();
            (video, *start, *end, *aspect)
        }
        _ => return None,
    };
    let source_time = video.source_time(start, time);
    let mut asset = video.asset_id.clone();
    let mut jump = None;
    let mut remove = None;
    crate::theme::section(ui, "Manual motion tracks");
    if ui.button("Create manual track at center").clicked() {
        project.ensure_ids();
        if let crate::project::Layer::Overlay { media, .. } = &project.layers[index] {
            asset = media.video.as_ref().unwrap().asset_id.clone();
        }
        let name = format!("Motion track {}", project.tracking.tracks.len() + 1);
        let _ = project.tracking.insert(Track {
            asset: asset.clone(),
            name,
            corrections: vec![Sample {
                time: source_time,
                ..Default::default()
            }],
            intervals: vec![[0.0, video.duration]],
            ..Default::default()
        });
    }
    for track in project
        .tracking
        .tracks
        .iter_mut()
        .filter(|track| track.asset == asset)
    {
        let id = track.id.clone();
        let label = if track.name.is_empty() {
            "Motion track"
        } else {
            &track.name
        };
        egui::CollapsingHeader::new(label)
            .id_salt(&id.0)
            .default_open(true)
            .show(ui, |ui| {
                ui.text_edit_singleline(&mut track.name);
                ui.label(format!("Footage {source_time:.3} s"));
                let sampled = track.sample_on(&video, source_time, aspect);
                if !track.samples.is_empty()
                    && !video.estimates_match(track.analysis_fingerprint.as_ref())
                {
                    ui.colored_label(
                        egui::Color32::LIGHT_RED,
                        "Estimated motion is unverified; only manual keys are active.",
                    );
                    if track.analysis_fingerprint.as_ref() == video.fingerprint.as_ref()
                        && video.fingerprint.is_some()
                        && ui.button("Retry source verification").clicked()
                        && let crate::project::Layer::Overlay { media, .. } =
                            &mut project.layers[index]
                        && let Some(video) = &mut media.video
                    {
                        video.verification_failed = None;
                    }
                }
                let mut pose = sampled.map(|s| s.pose).unwrap_or_default();
                pose.rotation = (pose.rotation + 180.0).rem_euclid(360.0) - 180.0;
                if let Some(sample) = sampled {
                    ui.label(format!("Confidence {:.0}%", sample.confidence * 100.0));
                } else {
                    ui.weak("No motion sample");
                }
                let mut changed = false;
                if crate::inspector::advanced(ui) {
                    changed |= crate::theme::labeled(ui, "Footage X", |ui| {
                        ui.add(egui::Slider::new(&mut pose.center[0], 0.0..=1.0))
                    })
                    .changed();
                    changed |= crate::theme::labeled(ui, "Footage Y", |ui| {
                        ui.add(egui::Slider::new(&mut pose.center[1], 0.0..=1.0))
                    })
                    .changed();
                    changed |= crate::theme::labeled(ui, "Scale", |ui| {
                        ui.add(egui::Slider::new(&mut pose.scale, 0.01..=10.0).logarithmic(true))
                    })
                    .changed();
                    changed |= crate::theme::labeled(ui, "Rotation °", |ui| {
                        ui.add(egui::Slider::new(&mut pose.rotation, -180.0..=180.0))
                    })
                    .changed();
                }
                if (changed || ui.button("Set tracking point").clicked())
                    && !track.correct_pose(source_time, pose, sampled, aspect)
                {
                    ui.colored_label(
                        egui::Color32::LIGHT_RED,
                        "Could not update the footage plane.",
                    );
                }
                if ui
                    .add_enabled(
                        track
                            .corrections
                            .iter()
                            .any(|key| (key.time - source_time).abs() < 1e-5),
                        egui::Button::new("Remove tracking point"),
                    )
                    .clicked()
                {
                    track
                        .corrections
                        .retain(|key| (key.time - source_time).abs() >= 1e-5);
                }
                if ui
                    .add_enabled(
                        !track.samples.is_empty(),
                        egui::Button::new("Clear estimated motion"),
                    )
                    .clicked()
                {
                    track.replace_analysis(vec![], track.intervals.clone());
                }
                if crate::inspector::advanced(ui) {
                    ui.label(format!(
                        "Estimated samples: {} | Manual keys: {}",
                        track.samples.len(),
                        track.corrections.len()
                    ));
                    for key in track.corrections.iter().take(200) {
                        let scene_time = video.scene_time(start, end, key.time);
                        if ui
                            .add_enabled(
                                scene_time.is_some(),
                                egui::Button::new(format!("Go to {:.3} s in footage", key.time)),
                            )
                            .clicked()
                        {
                            jump = scene_time;
                        }
                    }
                }
                let mut intervals_changed = false;
                if crate::inspector::advanced(ui) {
                    ui.collapsing("Valid footage intervals", |ui| {
                        let mut remove = None;
                        for (i, range) in track.intervals.iter_mut().enumerate() {
                            ui.push_id(i, |ui| {
                                ui.horizontal(|ui| {
                                    intervals_changed |= ui
                                        .add(
                                            egui::DragValue::new(&mut range[0])
                                                .speed(0.05)
                                                .range(0.0..=video.duration)
                                                .prefix("From "),
                                        )
                                        .changed();
                                    intervals_changed |= ui
                                        .add(
                                            egui::DragValue::new(&mut range[1])
                                                .speed(0.05)
                                                .range(0.0..=video.duration)
                                                .prefix("To "),
                                        )
                                        .changed();
                                    if ui
                                        .small_button(crate::theme::icon::X)
                                        .on_hover_text("Remove")
                                        .clicked()
                                    {
                                        remove = Some(i);
                                    }
                                });
                            });
                        }
                        if let Some(i) = remove {
                            track.intervals.remove(i);
                            intervals_changed = true;
                        }
                        if ui.button("Add source interval").clicked() {
                            track.intervals.push([0.0, video.duration]);
                            intervals_changed = true;
                        }
                    });
                }
                let followers = project
                    .meta
                    .iter()
                    .filter(|meta| {
                        meta.attachment
                            .as_ref()
                            .is_some_and(|binding| binding.track_ids().any(|track| track == &id))
                    })
                    .count();
                if ui
                    .add_enabled(followers == 0, egui::Button::new("Delete motion track"))
                    .on_hover_text("Detach followers before deleting a shared track")
                    .clicked()
                {
                    remove = Some(id);
                }
                if intervals_changed {
                    track.normalize();
                }
            });
    }
    if let Some(id) = remove {
        project.tracking.tracks.retain(|track| track.id != id);
    }
    jump
}

/// Resolve only explicitly linked, visible segments. Half-open spans select the right clip at a cut.
pub fn resolve(
    project: &crate::project::Project,
    binding: &Binding,
    time: f32,
) -> Option<(usize, Sample)> {
    resolve_with(project, binding, time, false)
}
pub fn resolve_projective(
    project: &crate::project::Project,
    binding: &Binding,
    time: f32,
) -> Option<(usize, Sample)> {
    resolve_with(project, binding, time, true)
}
/// Resolve the visible owning clip and original footage clock without inventing a motion sample.
pub fn source_at(
    project: &crate::project::Project,
    binding: &Binding,
    time: f32,
) -> Option<(usize, f32)> {
    if !time.is_finite() {
        return None;
    }
    let track = project.tracking.get(&binding.track)?;
    for id in std::iter::once(&binding.owner).chain(&binding.segments) {
        let Some(index) = project.meta.iter().position(|m| m.id == *id) else {
            continue;
        };
        if project.hidden(index)
            || project
                .meta
                .get(index)
                .is_some_and(|m| m.model_attachment.is_some())
        {
            continue;
        }
        let Some(crate::project::Layer::Overlay {
            media, start, end, ..
        }) = project.layers.get(index)
        else {
            continue;
        };
        if time < *start || time > *end || (time == *end && *end < project.duration) {
            continue;
        }
        let video = media.video.as_ref()?;
        if video.asset_id == track.asset {
            return Some((index, video.source_time(*start, time)));
        }
    }
    None
}
fn resolve_with(
    project: &crate::project::Project,
    binding: &Binding,
    time: f32,
    projective: bool,
) -> Option<(usize, Sample)> {
    let (index, time) = source_at(project, binding, time)?;
    let track = project.tracking.get(&binding.track)?;
    let crate::project::Layer::Overlay { media, aspect, .. } = &project.layers[index] else {
        return None;
    };
    let video = media.video.as_ref()?;
    if !projective
        && let Some(pose) = binding
            .anchor_keys
            .iter()
            .find(|key| (key.time - time).abs() < 0.0001)
            .and_then(|key| key.pose)
    {
        return Some((
            index,
            Sample {
                time,
                pose,
                ..Default::default()
            },
        ));
    }
    let sample = if projective {
        track.projective_on(video, time, *aspect)
    } else {
        track.sample_on(video, time, *aspect)
    }
    .filter(|sample| sample.confidence >= binding.min_confidence);
    let mut sample = match sample {
        Some(sample) => sample,
        None if !projective => {
            return Some((
                index,
                Sample {
                    time,
                    pose: binding.recovery_pose(time)?,
                    ..Default::default()
                },
            ));
        }
        None => return None,
    };
    if !projective {
        let delta = binding.anchor_delta(time);
        for (center, shift) in sample.pose.center.iter_mut().zip(delta) {
            *center += shift;
        }
    }
    Some((index, sample))
}

pub(crate) fn fix_anchor(
    project: &mut crate::project::Project,
    index: usize,
    time: f32,
    view: &crate::geo::View,
    rect: egui::Rect,
    point: egui::Pos2,
) -> Option<()> {
    if project.locked(index) || project.hidden(index) {
        return None;
    }
    let mut binding = project.meta(index).attachment?;
    let (owner, stamp) = source_at(project, &binding, time)?;
    let source = crate::media_motion::pose(project, owner, time)?;
    let crate::project::Layer::Overlay { media, aspect, .. } = source.as_ref() else {
        return None;
    };
    let uv = crate::scene::media_uv_at(view, rect, source.as_ref(), point)?;
    if !uv.iter().all(|v| (0.0..=1.0).contains(v)) {
        return None;
    }
    let track = project.tracking.get(&binding.track)?;
    let sampled = track
        .sample_on(media.video.as_ref()?, stamp, *aspect)
        .filter(|sample| sample.confidence >= binding.min_confidence);
    let mut pose = sampled
        .map(|sample| sample.pose)
        .or_else(|| binding.recovery_pose(stamp))
        .or_else(|| {
            track
                .corrections
                .iter()
                .min_by(|a, b| (a.time - stamp).abs().total_cmp(&(b.time - stamp).abs()))
                .map(|sample| sample.pose)
        })
        .unwrap_or_default();
    let center = offset_center(pose, binding.offset, *aspect);
    let shift: [f32; 2] = std::array::from_fn(|i| {
        media.crop[i] + uv[i] * (media.crop[i + 2] - media.crop[i]) - center[i]
    });
    for (center, shift) in pose.center.iter_mut().zip(shift) {
        *center += shift;
    }
    let delta = sampled.map_or_else(|| binding.anchor_delta(stamp), |_| shift);
    binding
        .anchor_keys
        .retain(|key| (key.time - stamp).abs() >= 1e-5);
    if binding.anchor_keys.len() >= 256 {
        return None;
    }
    binding.anchor_keys.push(AnchorKey {
        time: stamp,
        delta,
        pose: Some(pose),
    });
    binding.normalize();
    project.meta_mut(index).attachment = Some(binding);
    Some(())
}
/// Map original footage pose through crop, fit, quad warp and screen/map placement.
/// The local tangent also carries source-plane scale and rotation into the follower.
pub fn screen_pose(
    view: &crate::geo::View,
    rect: egui::Rect,
    layer: &crate::project::Layer,
    pose: Pose,
    offset: [f32; 2],
) -> Option<Pose> {
    let crate::project::Layer::Overlay { media, aspect, .. } = layer else {
        return None;
    };
    if rect.height() <= 0.0 || rect.width() <= 0.0 || !aspect.is_finite() || *aspect <= 0.0 {
        return None;
    }
    let (sin, cos) = pose.rotation.to_radians().sin_cos();
    let center = offset_center(pose, offset, *aspect);
    let point = |uv: [f32; 2]| {
        crate::scene::media_point(
            view,
            rect,
            layer,
            [
                (uv[0] - media.crop[0]) / (media.crop[2] - media.crop[0]),
                (uv[1] - media.crop[1]) / (media.crop[3] - media.crop[1]),
            ],
        )
    };
    let at = point(center)?;
    let delta = [cos * 0.0005, sin / aspect * 0.0005];
    let tangent = point([center[0] + delta[0], center[1] + delta[1]])?
        - point([center[0] - delta[0], center[1] - delta[1]])?;
    let scale = tangent.length() * 1000.0 / rect.height() * pose.scale;
    if !scale.is_finite() || scale <= 0.000001 {
        return None;
    }
    Some(Pose {
        center: [
            (at.x - rect.left()) / rect.width(),
            (at.y - rect.top()) / rect.height(),
        ],
        scale,
        rotation: tangent.y.atan2(tangent.x).to_degrees(),
    })
}

pub(crate) fn offset_center(pose: Pose, offset: [f32; 2], aspect: f32) -> [f32; 2] {
    let (sin, cos) = pose.rotation.to_radians().sin_cos();
    [
        pose.center[0] + pose.scale * (offset[0] * cos - offset[1] * aspect * sin),
        pose.center[1] + pose.scale * (offset[0] * sin / aspect + offset[1] * cos),
    ]
}
/// Shared preview/export evaluation. Lost/low-confidence tracks hide followers instead of inventing motion.
pub fn render_text(
    project: &crate::project::Project,
    index: usize,
    time: f32,
    view: &crate::geo::View,
    rect: egui::Rect,
) -> Option<crate::project::Layer> {
    let mut layer = project.render_text_layer(index, time)?;
    let meta = project.meta(index);
    let Some(binding) = &meta.attachment else {
        if let Some(path) = &meta.model_motion.path {
            crate::map_object_path::apply_marker(&mut layer, path, time, view);
        }
        return Some(layer);
    };
    let reference = binding.reference?;
    if !reference.scale.is_finite()
        || reference.scale <= 0.000001
        || !reference.rotation.is_finite()
        || !reference.center.iter().all(|v| v.is_finite())
    {
        return None;
    }
    let (owner, sample) = resolve(project, binding, time)?;
    let pose = screen_pose(
        view,
        rect,
        crate::media_motion::pose(project, owner, time)?.as_ref(),
        sample.pose,
        binding.offset,
    )?;
    if let crate::project::Layer::TextFx {
        pos,
        size,
        rotation,
        anchor,
        ..
    }
    | crate::project::Layer::Title {
        pos,
        size,
        rotation,
        anchor,
        ..
    } = &mut layer
    {
        *anchor = None;
        pos[0] += pose.center[0] - reference.center[0];
        pos[1] += pose.center[1] - reference.center[1];
        if binding.follow_scale {
            *size *= pose.scale / reference.scale;
        }
        if binding.follow_rotation {
            *rotation += (pose.rotation - reference.rotation + 180.0).rem_euclid(360.0) - 180.0;
        }
        if !pos.iter().all(|v| v.is_finite()) || !size.is_finite() || !rotation.is_finite() {
            return None;
        }
    }
    if let crate::project::Layer::Chart {
        pos,
        scale,
        rotation,
        ..
    }
    | crate::project::Layer::Marker {
        screen_anchor: Some(pos),
        scale,
        rotation,
        ..
    }
    | crate::project::Layer::Callout {
        screen_anchor: Some(pos),
        scale,
        rotation,
        ..
    } = &mut layer
    {
        pos[0] += pose.center[0] - reference.center[0];
        pos[1] += pose.center[1] - reference.center[1];
        if binding.follow_scale {
            *scale *= pose.scale / reference.scale;
        }
        if binding.follow_rotation {
            *rotation += (pose.rotation - reference.rotation + 180.0).rem_euclid(360.0) - 180.0;
        }
        if !pos.iter().all(|v| v.is_finite()) || !scale.is_finite() || !rotation.is_finite() {
            return None;
        }
    }
    if let crate::project::Layer::Arrow {
        screen: Some(points),
        scale,
        rotation,
        ..
    } = &mut layer
    {
        for point in points.iter_mut() {
            point[0] += pose.center[0] - reference.center[0];
            point[1] += pose.center[1] - reference.center[1];
        }
        if binding.follow_scale {
            *scale *= pose.scale / reference.scale;
        }
        if binding.follow_rotation {
            *rotation += (pose.rotation - reference.rotation + 180.0).rem_euclid(360.0) - 180.0;
        }
        if !points.iter().flatten().all(|v| v.is_finite())
            || !scale.is_finite()
            || !rotation.is_finite()
        {
            return None;
        }
    }
    if let crate::project::Layer::Route {
        screen: Some(points),
        scale,
        rotation,
        ..
    } = &mut layer
    {
        for point in points.iter_mut() {
            point[0] += (pose.center[0] - reference.center[0]) as f64;
            point[1] += (pose.center[1] - reference.center[1]) as f64;
        }
        if binding.follow_scale {
            *scale *= pose.scale / reference.scale;
        }
        if binding.follow_rotation {
            *rotation += (pose.rotation - reference.rotation + 180.0).rem_euclid(360.0) - 180.0;
        }
        if crate::scene::frame_route_center(points).is_none()
            || !scale.is_finite()
            || !rotation.is_finite()
        {
            return None;
        }
    }
    Some(layer)
}

/// Inspector controls share the surrounding inspector's single undo transaction.
pub fn binding_inspector(ui: &mut egui::Ui, app: &mut crate::app::App, index: usize) {
    if app.project.meta(index).model_attachment.is_some() {
        return;
    }
    if !matches!(
        app.project.layers.get(index),
        Some(
            crate::project::Layer::TextFx { .. }
                | crate::project::Layer::Title { .. }
                | crate::project::Layer::Chart { .. }
                | crate::project::Layer::Callout { .. }
                | crate::project::Layer::Arrow { .. }
                | crate::project::Layer::Marker { .. }
                | crate::project::Layer::Model(_)
                | crate::project::Layer::Route { .. }
        )
    ) {
        return;
    }
    let is_model = matches!(
        app.project.layers.get(index),
        Some(crate::project::Layer::Model(_))
    );
    if app.project.locked(index) {
        return;
    }
    let rect = app.map_rect;
    if rect.width() <= 0.0
        || rect.height() <= 0.0
        || !rect.width().is_finite()
        || !rect.height().is_finite()
    {
        return;
    }
    let view = app.view(rect);
    let time = app.playhead;
    let error_id = egui::Id::unique(("tracking-binding-error", app.project.meta(index).id.0));
    if let Some(mut binding) = app.project.meta(index).attachment {
        crate::theme::section(ui, "Motion attachment");
        let name = app
            .project
            .tracking
            .get(&binding.track)
            .map_or("Missing track", |track| track.name.as_str());
        ui.label(name);
        let resolved = resolve(&app.project, &binding, time);
        if let Some((source, sample)) = resolved {
            ui.weak(format!(
                "{} | Footage {:.3} s | {:.0}%",
                crate::timeline::display_name(&app.project, source),
                sample.time,
                sample.confidence * 100.0
            ));
        } else {
            ui.colored_label(
                egui::Color32::LIGHT_RED,
                "Follower hidden: no visible source or valid motion at this time.",
            );
        }
        let mut changed = ui
            .checkbox(&mut binding.follow_scale, "Follow scale")
            .changed();
        changed |= ui
            .checkbox(&mut binding.follow_rotation, "Follow rotation")
            .changed();
        if crate::inspector::advanced(ui) {
            ui.label("Minimum confidence");
            changed |= crate::theme::slider(
                ui,
                egui::Slider::new(&mut binding.min_confidence, 0.0..=1.0),
            )
            .changed();
            ui.horizontal(|ui| {
                ui.label("Footage offset");
                changed |= ui
                    .add(
                        egui::DragValue::new(&mut binding.offset[0])
                            .speed(0.001)
                            .range(-10.0..=10.0)
                            .prefix("X "),
                    )
                    .changed();
                changed |= ui
                    .add(
                        egui::DragValue::new(&mut binding.offset[1])
                            .speed(0.001)
                            .range(-10.0..=10.0)
                            .prefix("Y "),
                    )
                    .changed();
            });
        }
        if changed {
            binding.normalize();
            app.project.meta_mut(index).attachment = Some(binding.clone());
        }
        let ready = app.motion_job.is_none() && app.source_relink.is_none();
        if ui
            .add_enabled(
                ready && source_at(&app.project, &binding, time).is_some(),
                egui::Button::new("Fix anchor on canvas"),
            )
            .clicked()
        {
            app.begin_anchor_fix(index);
        }
        if !binding.anchor_keys.is_empty() && ui.button("Clear anchor corrections").clicked() {
            app.project
                .meta_mut(index)
                .attachment
                .as_mut()
                .unwrap()
                .anchor_keys
                .clear();
        }
        if ui
            .add_enabled(
                ready && resolved.is_some(),
                egui::Button::new("Track this anchor independently"),
            )
            .clicked()
        {
            let result = crate::motion_analysis::Job::start_independent(&app.project, index, time);
            start_analysis(app, result);
        }
        let source = source_at(&app.project, &binding, time).map(|(i, _)| app.project.meta(i).id);
        let settings = app
            .project
            .tracking
            .get(&binding.track)
            .and_then(|track| track.analysis_settings.clone());
        if let (Some(owner), Some(settings)) = (source, settings)
            && ui
                .add_enabled(ready, egui::Button::new("Re-analyze attached track"))
                .clicked()
        {
            let result = crate::motion_analysis::Job::start(
                &app.project,
                owner,
                binding.track.clone(),
                settings,
            );
            start_analysis(app, result);
        }
        if binding.shared_anchor.is_some()
            && ui
                .add_enabled(ready, egui::Button::new("Return to shared track"))
                .clicked()
            && !return_to_shared(&mut app.project, index)
        {
            app.status = "The shared track is unavailable.".into();
        }
        let can_freeze = can_freeze(&app.project, index, time, &view, rect);
        let freeze_help = if is_model {
            "Keep the current model placement and remove its path, spin and transform keys. Embedded clips and brightness keys keep playing."
        } else {
            "Keep the current position, size and rotation. Text effects keep animating."
        };
        if ui
            .add_enabled(can_freeze, egui::Button::new("Detach and freeze transform"))
            .on_hover_text(freeze_help)
            .on_disabled_hover_text("Move to a valid tracked frame to freeze the transform.")
            .clicked()
        {
            detach_text(&mut app.project, index, time, &view, rect);
        }
    } else {
        let mut choices = vec![];
        for (source, layer) in app.project.layers.iter().enumerate() {
            if let crate::project::Layer::Overlay {
                media, start, end, ..
            } = layer
                && let Some(video) = &media.video
            {
                for track in app
                    .project
                    .tracking
                    .tracks
                    .iter()
                    .filter(|track| track.asset == video.asset_id)
                {
                    choices.push((
                        app.project.meta(source).id,
                        track.id.clone(),
                        format!(
                            "{} ({start:.1}–{end:.1}s) | {}",
                            crate::timeline::display_name(&app.project, source),
                            track.name
                        ),
                    ));
                }
            }
        }
        if choices.is_empty() {
            return;
        }
        crate::theme::section(ui, "Motion attachment");
        let selected_id =
            egui::Id::unique(("tracking-binding-choice", app.project.meta(index).id.0));
        let saved = ui.data(|data| data.get_temp::<(LayerId, TrackId)>(selected_id));
        let mut selected = saved
            .filter(|saved| {
                choices
                    .iter()
                    .any(|(owner, track, _)| saved == &(*owner, track.clone()))
            })
            .unwrap_or_else(|| (choices[0].0, choices[0].1.clone()));
        let label = choices
            .iter()
            .find(|(owner, track, _)| selected == (*owner, track.clone()))
            .map(|(_, _, label)| label.as_str())
            .unwrap_or("Choose a track");
        egui::ComboBox::from_id_salt("tracking-owner")
            .selected_text(label)
            .show_ui(ui, |ui| {
                for (owner, track, label) in &choices {
                    ui.selectable_value(&mut selected, (*owner, track.clone()), label);
                }
            });
        ui.data_mut(|data| data.insert_temp(selected_id, selected.clone()));
        let pinned = matches!(
            &app.project.layers[index],
            crate::project::Layer::TextFx {
                anchor: Some(_),
                ..
            } | crate::project::Layer::Title {
                anchor: Some(_),
                ..
            } | crate::project::Layer::Callout {
                screen_anchor: None,
                ..
            } | crate::project::Layer::Arrow { screen: None, .. }
                | crate::project::Layer::Marker {
                    screen_anchor: None,
                    ..
                }
                | crate::project::Layer::Route { screen: None, .. }
        );
        let valid = !pinned
            && app.project.render_text_layer(index, time).is_some()
            && resolve(
                &app.project,
                &Binding {
                    owner: selected.0,
                    track: selected.1.clone(),
                    ..Default::default()
                },
                time,
            )
            .is_some();
        if ui
            .add_enabled(valid, egui::Button::new("Attach, keep placement"))
            .on_disabled_hover_text(if pinned {
                "Unpin from the map to attach to footage."
            } else {
                "Choose a frame where the layer and tracking are both active."
            })
            .clicked()
        {
            if attach_text(
                &mut app.project,
                index,
                selected.0,
                selected.1,
                time,
                &view,
                rect,
            ) {
                ui.data_mut(|data| data.remove::<String>(error_id));
            } else {
                ui.data_mut(|data| {
                    data.insert_temp(
                        error_id,
                        "The layer position cannot be mapped onto this source plane.".to_string(),
                    )
                });
            }
        }
    }
    if let Some(error) = ui.data(|data| data.get_temp::<String>(error_id)) {
        ui.colored_label(ui.visuals().error_fg_color, error);
    }
}

fn start_analysis(app: &mut crate::app::App, result: anyhow::Result<crate::motion_analysis::Job>) {
    match result {
        Ok(job) => {
            app.motion_job = Some(job);
            app.playing = false;
        }
        Err(error) => app.status = error.to_string(),
    }
}

fn return_to_shared(project: &mut crate::project::Project, index: usize) -> bool {
    let Some(mut binding) = project.meta(index).attachment else {
        return false;
    };
    let Some(shared) = binding.shared_anchor.take() else {
        return false;
    };
    let Some(track) = project.tracking.get(&binding.track) else {
        return false;
    };
    if project.locked(index)
        || !project
            .tracking
            .get(&shared.track)
            .is_some_and(|source| source.asset == track.asset)
    {
        return false;
    }
    binding.track = shared.track;
    binding.offset = shared.offset;
    binding.anchor_keys = shared.anchor_keys;
    project.meta_mut(index).attachment = Some(binding);
    true
}

/// Attach without a visual jump; position keys remain additive to footage motion.
pub fn attach_text(
    project: &mut crate::project::Project,
    index: usize,
    owner: LayerId,
    track: TrackId,
    time: f32,
    view: &crate::geo::View,
    rect: egui::Rect,
) -> bool {
    if project.locked(index) || project.meta(index).model_attachment.is_some() {
        return false;
    }
    let model = if matches!(
        project.layers.get(index),
        Some(crate::project::Layer::Model(_))
    ) {
        let Ok(Some(model)) = crate::model_motion::evaluated(project, index, time) else {
            return false;
        };
        Some(model)
    } else {
        None
    };
    let pos = match project.render_text_layer(index, time) {
        Some(
            crate::project::Layer::TextFx {
                pos, anchor: None, ..
            }
            | crate::project::Layer::Title {
                pos, anchor: None, ..
            }
            | crate::project::Layer::Chart { pos, .. }
            | crate::project::Layer::Marker {
                screen_anchor: Some(pos),
                ..
            }
            | crate::project::Layer::Callout {
                screen_anchor: Some(pos),
                ..
            },
        ) => pos,
        Some(crate::project::Layer::Arrow {
            screen: Some([a, b]),
            ..
        }) => [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5],
        Some(crate::project::Layer::Route {
            screen: Some(points),
            ..
        }) => {
            let Some(center) = crate::scene::frame_route_center(&points) else {
                return false;
            };
            center
        }
        Some(crate::project::Layer::Model(_)) => {
            let Some(p) = model
                .as_ref()
                .and_then(|m| crate::model_follow::pivot(view, m.anchor, m.elevation))
            else {
                return false;
            };
            p.as_vec2().to_array()
        }
        _ => return false,
    };
    if project.meta(index).id == owner || project.meta(index).attachment.is_some() {
        return false;
    }
    let mut binding = Binding {
        owner,
        track,
        ..Default::default()
    };
    let Some((source, sample)) = resolve(project, &binding, time) else {
        return false;
    };
    let Some(source_pose) = crate::media_motion::pose(project, source, time) else {
        return false;
    };
    let source_layer = source_pose.as_ref();
    let crate::project::Layer::Overlay { media, aspect, .. } = source_layer else {
        return false;
    };
    let at = rect.min + egui::vec2(pos[0] * rect.width(), pos[1] * rect.height());
    let Some(uv) = crate::scene::media_uv_at(view, rect, source_layer, at) else {
        return false;
    };
    let delta = [
        media.crop[0] + uv[0] * (media.crop[2] - media.crop[0]) - sample.pose.center[0],
        media.crop[1] + uv[1] * (media.crop[3] - media.crop[1]) - sample.pose.center[1],
    ];
    let (sin, cos) = sample.pose.rotation.to_radians().sin_cos();
    binding.offset = [
        (delta[0] * cos + delta[1] * aspect * sin) / sample.pose.scale,
        (-delta[0] * sin / aspect + delta[1] * cos) / sample.pose.scale,
    ];
    if !binding
        .offset
        .iter()
        .all(|v| v.is_finite() && v.abs() <= 10.0)
    {
        return false;
    }
    let Some(pose) = screen_pose(view, rect, source_layer, sample.pose, binding.offset) else {
        return false;
    };
    binding.reference = Some(pose);
    if let Some(model) = model {
        let Some(reference) = crate::model_follow::reference(&model, view, pose) else {
            return false;
        };
        binding.model_reference = Some(reference);
    }
    project.meta_mut(index).attachment = Some(binding);
    true
}

pub(crate) fn can_freeze(
    project: &crate::project::Project,
    index: usize,
    time: f32,
    view: &crate::geo::View,
    rect: egui::Rect,
) -> bool {
    if matches!(
        project.layers.get(index),
        Some(crate::project::Layer::Model(_))
    ) {
        return crate::model_follow::evaluated(project, index, time, view)
            .ok()
            .flatten()
            .is_some();
    }
    render_text(project, index, time, view, rect).is_some()
}

/// Freeze only the evaluated transform; preserve text, effect timing and original visibility span.
pub fn detach_text(
    project: &mut crate::project::Project,
    index: usize,
    time: f32,
    view: &crate::geo::View,
    rect: egui::Rect,
) -> bool {
    if project.meta(index).attachment.is_none() {
        return false;
    }
    if matches!(
        project.layers.get(index),
        Some(crate::project::Layer::Model(_))
    ) {
        return crate::model_follow::freeze(project, index, time, view);
    }
    if matches!(project.layers.get(index),Some(crate::project::Layer::Region(r)) if r.footage.is_some())
    {
        let Some(r) = crate::footage_region::frozen(project, index, time, view, rect) else {
            return false;
        };
        project.layers[index] = crate::project::Layer::Region(r);
        project.meta_mut(index).attachment = None;
        return true;
    }
    let Some(evaluated) = render_text(project, index, time, view, rect) else {
        return false;
    };
    if let crate::project::Layer::Route {
        screen,
        scale,
        rotation,
        ..
    } = &evaluated
    {
        let Some(crate::project::Layer::Route {
            screen: p,
            scale: s,
            rotation: r,
            ..
        }) = project.layers.get_mut(index)
        else {
            return false;
        };
        (*p, *s, *r) = (screen.clone(), *scale, *rotation);
        project.meta_mut(index).attachment = None;
        return true;
    }
    if let crate::project::Layer::Arrow {
        screen,
        scale,
        rotation,
        ..
    } = &evaluated
    {
        let Some(crate::project::Layer::Arrow {
            screen: p,
            scale: s,
            rotation: r,
            ..
        }) = project.layers.get_mut(index)
        else {
            return false;
        };
        (*p, *s, *r) = (*screen, *scale, *rotation);
        project.meta_mut(index).attachment = None;
        return true;
    }
    if let crate::project::Layer::Callout {
        screen_anchor,
        scale,
        rotation,
        ..
    }
    | crate::project::Layer::Marker {
        screen_anchor,
        scale,
        rotation,
        ..
    } = &evaluated
    {
        let Some(
            crate::project::Layer::Callout {
                screen_anchor: p,
                scale: s,
                rotation: r,
                ..
            }
            | crate::project::Layer::Marker {
                screen_anchor: p,
                scale: s,
                rotation: r,
                ..
            },
        ) = project.layers.get_mut(index)
        else {
            return false;
        };
        (*p, *s, *r) = (*screen_anchor, *scale, *rotation);
        if let (
            crate::project::Layer::Callout { offset, size, .. },
            crate::project::Layer::Callout {
                offset: sampled_offset,
                size: sampled_size,
                ..
            },
        ) = (&mut project.layers[index], &evaluated)
        {
            (*offset, *size) = (*sampled_offset, *sampled_size);
        }
        let marker = if let (
            crate::project::Layer::Marker { size, .. },
            crate::project::Layer::Marker {
                size: sampled_size, ..
            },
        ) = (&mut project.layers[index], &evaluated)
        {
            *size = *sampled_size;
            true
        } else {
            false
        };
        let meta = project.meta_mut(index);
        meta.attachment = None;
        if marker {
            meta.transform.size.keys.clear();
            meta.transform.rotation.keys.clear();
        } else {
            meta.transform = Default::default();
        }
        return true;
    }
    if let crate::project::Layer::Chart {
        pos,
        scale,
        rotation,
        ..
    } = &evaluated
    {
        let Some(crate::project::Layer::Chart {
            pos: p,
            scale: s,
            rotation: r,
            ..
        }) = project.layers.get_mut(index)
        else {
            return false;
        };
        (*p, *s, *r) = (*pos, *scale, *rotation);
        let meta = project.meta_mut(index);
        meta.attachment = None;
        meta.transform = Default::default();
        return true;
    }
    let Some(
        crate::project::Layer::TextFx {
            pos,
            size,
            rotation,
            anchor,
            ..
        }
        | crate::project::Layer::Title {
            pos,
            size,
            rotation,
            anchor,
            ..
        },
    ) = Some(evaluated)
    else {
        return false;
    };
    let Some(
        crate::project::Layer::TextFx {
            pos: p,
            size: s,
            rotation: r,
            anchor: a,
            ..
        }
        | crate::project::Layer::Title {
            pos: p,
            size: s,
            rotation: r,
            anchor: a,
            ..
        },
    ) = project.layers.get_mut(index)
    else {
        return false;
    };
    (*p, *s, *r, *a) = (pos, size, rotation, anchor);
    let meta = project.meta_mut(index);
    meta.attachment = None;
    meta.transform = Default::default();
    true
}
pub fn followers(project: &crate::project::Project, owner: LayerId) -> Vec<usize> {
    project
        .meta
        .iter()
        .enumerate()
        .filter_map(|(index, meta)| {
            (meta
                .attachment
                .as_ref()
                .is_some_and(|binding| binding.contains_owner(owner))
                || meta
                    .model_attachment
                    .as_ref()
                    .is_some_and(|attachment| attachment.contains_parent(owner)))
            .then_some(index)
        })
        .collect()
}
#[derive(Clone, Copy)]
pub enum DeleteMode {
    KeepSegments,
    Freeze,
    DeleteFollowers,
}
/// Apply deletion as a transaction. Missing poses never partially detach a set of followers.
pub fn delete_owner(
    project: &mut crate::project::Project,
    owner: LayerId,
    mode: DeleteMode,
    time: f32,
    view: &crate::geo::View,
    rect: egui::Rect,
) -> bool {
    let Some(index) = project.meta.iter().position(|meta| meta.id == owner) else {
        return false;
    };
    let affected = followers(project, owner);
    let mut copy = project.clone();
    match mode {
        DeleteMode::Freeze => {
            for &follower in &affected {
                if copy.meta(follower).model_attachment.is_some() {
                    if crate::model_attachment::detach(&mut copy, follower, time, view).is_err() {
                        return false;
                    }
                } else if !detach_text(&mut copy, follower, time, view, rect) {
                    return false;
                }
            }
            copy.remove_layer(index);
        }
        DeleteMode::KeepSegments => {
            let ids: Vec<_> = affected.iter().map(|&index| copy.meta(index).id).collect();
            for &follower in &affected {
                if let Some(attachment) = copy.meta(follower).model_attachment
                    && !attachment.remaining_parent(&copy, owner)
                {
                    return false;
                }
            }
            copy.remove_layer(index);
            if ids.iter().any(|id| {
                !copy.meta.iter().any(|meta| {
                    meta.id == *id && (meta.attachment.is_some() || meta.model_attachment.is_some())
                })
            }) {
                return false;
            }
        }
        DeleteMode::DeleteFollowers => {
            // A footage follower can itself own model panels or surface regions.
            // Collect the dependency closure before removing any stable IDs.
            let mut indices = vec![index];
            let mut seen = std::collections::HashSet::from([index]);
            let mut next = 0;
            while next < indices.len() {
                let id = project.meta[indices[next]].id;
                for child in followers(project, id) {
                    if seen.insert(child) {
                        indices.push(child);
                    }
                }
                next += 1;
            }
            indices.sort_unstable();
            for i in indices.into_iter().rev() {
                copy.remove_layer(i);
            }
        }
    }
    *project = copy;
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    fn bound_project() -> (crate::project::Project, LayerId, TrackId) {
        use crate::project::{Layer, Project};
        let mut owner = Layer::new_overlay([0.0, 0.0], String::new(), 1.0, "Footage".into(), 10.0);
        if let Layer::Overlay { media, .. } = &mut owner {
            media.video = Some(crate::video::VideoClip {
                path: "clip.mp4".into(),
                duration: 8.0,
                ..Default::default()
            });
        }
        let mut project = Project {
            layers: vec![owner, Layer::new_title("Follower".into(), [0.5, 0.5], 0.0)],
            ..Default::default()
        };
        project.ensure_ids();
        let owner = project.meta(0).id;
        let asset = match &project.layers[0] {
            Layer::Overlay { media, .. } => media.video.as_ref().unwrap().asset_id.clone(),
            _ => unreachable!(),
        };
        let track = project
            .tracking
            .insert(Track {
                asset,
                corrections: vec![Sample {
                    time: 2.0,
                    pose: Pose {
                        center: [0.2, 0.7],
                        ..Default::default()
                    },
                    ..Default::default()
                }],
                intervals: vec![[0.0, 8.0]],
                ..Default::default()
            })
            .unwrap();
        project.meta_mut(1).attachment = Some(Binding {
            owner,
            track: track.clone(),
            ..Default::default()
        });
        (project, owner, track)
    }
    #[test]
    fn split_owners_keep_explicit_segments_without_adopting_duplicates() {
        let (mut project, owner, _) = bound_project();
        assert!(crate::timeline::split_layer(&mut project, 0, 3.0));
        let right = project.meta(1).id;
        let binding = project.meta(2).attachment.unwrap();
        assert_eq!(binding.owner, owner);
        assert_eq!(binding.segments, vec![right]);
        crate::timeline::duplicate(&mut project, crate::timeline::Selection::Layer(1));
        let duplicate = project.meta(2).id;
        assert!(
            !project
                .meta(3)
                .attachment
                .as_ref()
                .unwrap()
                .contains_owner(duplicate)
        );
        assert!(crate::timeline::split_layer(&mut project, 1, 4.0));
        let last = project.meta(2).id;
        assert_eq!(
            project.meta(4).attachment.as_ref().unwrap().segments,
            vec![right, last]
        );
        project.remove_layer(0);
        let binding = project.meta(3).attachment.unwrap();
        assert_eq!(binding.owner, right);
        assert_eq!(binding.segments, vec![last]);
        project.validate_attachments();
        assert!(project.meta(3).attachment.is_some());
    }
    #[test]
    fn trim_before_promotes_surviving_owner_segment() {
        let (mut project, _, track) = bound_project();
        assert!(crate::timeline::split_layer(&mut project, 0, 3.0));
        let right = project.meta(1).id;
        assert!(crate::timeline::trim_before(&mut project, 3.0));
        project.validate_attachments();
        let binding = project.meta(1).attachment.unwrap();
        assert_eq!(binding.owner, right);
        assert_eq!(binding.track, track);
        assert!(binding.segments.is_empty());
        let json = serde_json::to_string(&project).unwrap();
        let mut restored: crate::project::Project = serde_json::from_str(&json).unwrap();
        restored.validate_attachments();
        assert_eq!(restored.meta(1).attachment, Some(binding));
    }

    fn follower_fixture() -> (crate::project::Project, egui::Rect, crate::geo::View) {
        let (mut project, _, _) = bound_project();
        project.layers[1] =
            crate::project::Layer::new_text_fx(&crate::project::TEXT_FX[0], [0.3, 0.4]);
        if let crate::project::Layer::Overlay { media, aspect, .. } = &mut project.layers[0] {
            media.screen = true;
            media.width = 0.8;
            media.height = 0.8;
            *aspect = 0.5;
        }
        let rect = egui::Rect::from_min_size(egui::pos2(20.0, 30.0), egui::vec2(800.0, 400.0));
        let view = crate::geo::View::new(
            &crate::project::Camera {
                center: [0.0, 0.0],
                zoom: 2.0,
                bearing: 0.0,
                pitch: 0.0,
            },
            rect.size().into(),
            false,
        );
        let binding = project.meta(1).attachment.unwrap();
        let (_, sample) = resolve(&project, &binding, 2.0).unwrap();
        let reference =
            screen_pose(&view, rect, &project.layers[0], sample.pose, [0.0, 0.0]).unwrap();
        project.meta_mut(1).attachment.as_mut().unwrap().reference = Some(reference);
        (project, rect, view)
    }
    #[test]
    fn collapsed_perspective_hides_plane_but_preserves_rigid_pose_sampling() {
        use crate::tracking_plane::Plane;
        let a = Pose::default();
        let b = Pose {
            rotation: 180.0,
            ..Default::default()
        };
        let track = Track {
            samples: vec![
                Sample {
                    plane: Some(Plane::from_pose(a, 1.0).unwrap()),
                    ..Default::default()
                },
                Sample {
                    time: 1.0,
                    pose: b,
                    plane: Some(Plane::from_pose(b, 1.0).unwrap()),
                    ..Default::default()
                },
            ],
            intervals: vec![[0.0, 1.0]],
            ..Default::default()
        };
        assert!(track.sample_with(0.5, true, 1.0, true).is_none());
        let rigid = track.sample_with(0.5, true, 1.0, false).unwrap();
        assert!(rigid.plane.is_none());
        assert!((rigid.pose.rotation - 270.0).abs() < 0.001);
    }

    #[test]
    fn samples_keep_perspective_interpolation_manual_precedence_and_validation() {
        use crate::tracking_plane::Plane;
        let perspective = Plane::from_matrix(glam::DMat3::from_cols_array(&[
            1.0, 0.0, 0.2, 0.0, 1.0, 0.1, 0.1, 0.05, 1.0,
        ]))
        .unwrap();
        let mut track = Track {
            samples: vec![Sample {
                time: 1.0,
                plane: Some(perspective),
                ..Default::default()
            }],
            corrections: vec![Sample::default()],
            intervals: vec![[0.0, 1.0]],
            ..Default::default()
        };
        let sample = track.sample_with(0.5, true, 0.5, true).unwrap();
        let p = sample.plane.unwrap().project([0.5, 0.4]).unwrap();
        assert!((p[0] - 0.55 / 1.07).abs() < 1e-9 && (p[1] - 0.425 / 1.07).abs() < 1e-9);
        assert!(
            track
                .sample_with(0.0, true, 0.5, true)
                .unwrap()
                .plane
                .is_none()
        );
        assert!(
            track
                .sample_with(0.5, false, 0.5, true)
                .unwrap()
                .plane
                .is_none(),
            "untrusted estimates cannot leak perspective into manual keys"
        );
        let loaded: Track = serde_json::from_str(&serde_json::to_string(&track).unwrap()).unwrap();
        assert_eq!(loaded, track);
        track.intervals = vec![[0.0, 0.25], [0.75, 1.0]];
        assert!(track.sample_with(0.5, true, 0.5, true).is_none());
        track.samples[0].plane = Some(
            serde_json::from_value(serde_json::json!([
                0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0
            ]))
            .unwrap(),
        );
        track.normalize();
        assert!(track.samples.is_empty());
        let legacy: Sample = serde_json::from_str("{}").unwrap();
        assert!(legacy.plane.is_none());
    }

    #[test]
    fn tracked_route_vertex_edits_remove_follow_translation_and_hold_other_vertices() {
        use crate::project::Layer;
        let (mut project, rect, view) = follower_fixture();
        project.layers[1] = Layer::new_route(vec![[0., 0.], [1., 1.]], false);
        if let Layer::Route {
            screen,
            scale,
            rotation,
            ..
        } = &mut project.layers[1]
        {
            *screen = Some(vec![[0.2, 0.3], [0.3, 0.5], [0.5, 0.2]]);
            *scale = 1.7;
            *rotation = 37.;
        }
        project.meta_mut(1).attachment = None;
        let owner = project.meta(0).id;
        let track = project.tracking.tracks[0].id.clone();
        assert!(attach_text(&mut project, 1, owner, track, 2., &view, rect));
        project.tracking.tracks[0].correct(
            4.,
            Pose {
                center: [0.4, 0.7],
                scale: 2.,
                rotation: 90.,
            },
        );
        let original = project.clone();
        let before = crate::frame_route::points(&project, 1, 4., &view, rect).unwrap();
        let target = before[1] + egui::vec2(35., -25.);
        assert!(crate::frame_route::edit(
            &mut project,
            1,
            4.,
            &view,
            rect,
            crate::frame_route::Edit::Move(1, target)
        ));
        let after = crate::frame_route::points(&project, 1, 4., &view, rect).unwrap();
        assert!(after[1].distance(target) < 0.02);
        assert!(after[0].distance(before[0]) < 0.02 && after[2].distance(before[2]) < 0.02);
        assert_eq!(project.tracking, original.tracking);
        assert_eq!(project.meta(1).attachment, original.meta(1).attachment);
        let loaded: crate::project::Project =
            serde_json::from_str(&serde_json::to_string(&project).unwrap()).unwrap();
        for (a, b) in after
            .iter()
            .zip(crate::frame_route::points(&loaded, 1, 4., &view, rect).unwrap())
        {
            assert!(a.distance(b) < 0.02);
        }
        project.tracking.tracks[0].intervals = vec![[0., 2.5]];
        assert!(crate::frame_route::points(&project, 1, 5., &view, rect).is_none());
    }

    #[test]
    fn route_attachment_preserves_line_and_freezes_motion() {
        use crate::project::Layer;
        let (mut project, rect, view) = follower_fixture();
        project.layers[1] = Layer::new_route(vec![[0., 0.], [1., 1.]], false);
        if let Layer::Route { screen, .. } = &mut project.layers[1] {
            *screen = Some(vec![[0.2, 0.3], [0.3, 0.5], [0.4, 0.3]]);
        }
        project.meta_mut(1).attachment = None;
        let owner = project.meta(0).id;
        let track = project.tracking.tracks[0].id.clone();
        let original = project.layers[1].clone();
        assert!(attach_text(&mut project, 1, owner, track, 2., &view, rect));
        assert_eq!(render_text(&project, 1, 2., &view, rect), Some(original));
        project.tracking.tracks[0].correct(
            4.,
            Pose {
                center: [0.4, 0.7],
                scale: 2.,
                rotation: 90.,
            },
        );
        let binding = project.meta_mut(1).attachment.as_mut().unwrap();
        binding.offset = [0., 0.];
        binding.reference = Some(Pose {
            center: [0.26, 0.66],
            scale: 1.6,
            rotation: 0.,
        });
        let transform = &mut project.meta_mut(1).transform;
        for (track, value) in [(&mut transform.size, 16.), (&mut transform.opacity, 0.5)] {
            track.insert(crate::keyframes::Keyframe {
                time: 4.0,
                value,
                ease: crate::project::Ease::Linear,
            });
        }
        let moved = render_text(&project, 1, 4., &view, rect).unwrap();
        let Layer::Route {
            screen: Some(points),
            scale,
            rotation,
            width,
            ..
        } = &moved
        else {
            panic!()
        };
        assert!((points[0][0] - 0.36).abs() < 0.001);
        assert!((*scale - 2.).abs() < 0.001 && (*rotation - 90.).abs() < 0.01);
        assert_eq!(*width, 16.);
        let mut loaded: crate::project::Project =
            serde_json::from_str(&serde_json::to_string(&project).unwrap()).unwrap();
        loaded.validate_attachments();
        assert!(detach_text(&mut loaded, 1, 4., &view, rect));
        assert_eq!(
            render_text(&loaded, 1, 4., &view, rect),
            Some(moved.clone())
        );
        assert_eq!(loaded.meta(1).opacity_at(4.), 0.5);
        let original = project.clone();
        let mut history = crate::timeline::History::default();
        assert!(delete_owner(
            &mut project,
            owner,
            DeleteMode::Freeze,
            4.,
            &view,
            rect
        ));
        assert_eq!(project.layers.len(), 1);
        assert_eq!(render_text(&project, 0, 4., &view, rect), Some(moved));
        history.commit(original.clone());
        assert!(history.undo(&mut project));
        assert_eq!(project, original);
        let binding = project.meta_mut(1).attachment.as_mut().unwrap();
        binding.follow_scale = false;
        binding.follow_rotation = false;
        let Layer::Route {
            scale, rotation, ..
        } = render_text(&project, 1, 4., &view, rect).unwrap()
        else {
            panic!()
        };
        assert_eq!((scale, rotation), (1., 0.));
        project.tracking.tracks[0].intervals = vec![[0., 2.5]];
        assert!(render_text(&project, 1, 5., &view, rect).is_none());
    }

    #[test]
    fn marker_attachment_preserves_composition_and_freezes_motion() {
        use crate::project::Layer;
        let (mut project, rect, view) = follower_fixture();
        project.layers[1] = Layer::new_marker([0., 0.], "Tracked".into(), [255; 4], 0.0);
        if let Layer::Marker { screen_anchor, .. } = &mut project.layers[1] {
            *screen_anchor = Some([0.3, 0.4]);
        }
        project.meta_mut(1).attachment = None;
        let owner = project.meta(0).id;
        let track = project.tracking.tracks[0].id.clone();
        let original = project.layers[1].clone();
        assert!(attach_text(&mut project, 1, owner, track, 2., &view, rect));
        assert_eq!(render_text(&project, 1, 2., &view, rect), Some(original));
        project.tracking.tracks[0].correct(
            4.,
            Pose {
                center: [0.4, 0.7],
                scale: 2.,
                rotation: 90.,
            },
        );
        let binding = project.meta_mut(1).attachment.as_mut().unwrap();
        binding.offset = [0., 0.];
        binding.reference = Some(Pose {
            center: [0.26, 0.66],
            scale: 1.6,
            rotation: 0.,
        });
        let transform = &mut project.meta_mut(1).transform;
        for (track, value) in [
            (&mut transform.size, 50.),
            (&mut transform.rotation, 20.),
            (&mut transform.opacity, 0.5),
        ] {
            track.insert(crate::keyframes::Keyframe {
                time: 4.0,
                value,
                ease: crate::project::Ease::Linear,
            });
        }
        let moved = render_text(&project, 1, 4., &view, rect).unwrap();
        let Layer::Marker {
            screen_anchor: Some(at),
            scale,
            rotation,
            size,
            ..
        } = &moved
        else {
            panic!()
        };
        assert!((at[0] - 0.46).abs() < 0.001 && (at[1] - 0.4).abs() < 0.001);
        assert!((*scale - 2.).abs() < 0.001 && (*rotation - 110.).abs() < 0.01);
        assert_eq!(*size, 50.);
        let mut loaded: crate::project::Project =
            serde_json::from_str(&serde_json::to_string(&project).unwrap()).unwrap();
        loaded.validate_attachments();
        assert!(detach_text(&mut loaded, 1, 4., &view, rect));
        assert_eq!(loaded.layers[1], moved);
        assert_eq!(loaded.meta(1).opacity_at(4.), 0.5);
        assert_eq!(
            render_text(&loaded, 1, 4., &view, rect),
            Some(moved.clone())
        );
        let original = project.clone();
        let mut history = crate::timeline::History::default();
        assert!(delete_owner(
            &mut project,
            owner,
            DeleteMode::Freeze,
            4.,
            &view,
            rect
        ));
        assert_eq!(project.layers, vec![moved]);
        assert!(project.meta(0).attachment.is_none());
        history.commit(original.clone());
        assert!(history.undo(&mut project));
        assert_eq!(project, original);
        let binding = project.meta_mut(1).attachment.as_mut().unwrap();
        binding.follow_scale = false;
        binding.follow_rotation = false;
        let Layer::Marker {
            scale, rotation, ..
        } = render_text(&project, 1, 4., &view, rect).unwrap()
        else {
            panic!()
        };
        assert_eq!((scale, rotation), (1., 20.));
        project.tracking.tracks[0].intervals = vec![[0., 2.5]];
        assert!(render_text(&project, 1, 5., &view, rect).is_none());
    }

    #[test]
    fn arrow_attachment_preserves_endpoints_and_freezes_motion() {
        use crate::project::Layer;
        let (mut project, rect, view) = follower_fixture();
        project.layers[1] = Layer::new_arrow([0.0, 0.0], [1.0, 1.0]);
        if let Layer::Arrow { screen, .. } = &mut project.layers[1] {
            *screen = Some([[0.2, 0.4], [0.4, 0.4]]);
        }
        project.meta_mut(1).attachment = None;
        let owner = project.meta(0).id;
        let track = project.tracking.tracks[0].id.clone();
        let original = project.layers[1].clone();
        assert!(attach_text(&mut project, 1, owner, track, 2.0, &view, rect));
        assert_eq!(render_text(&project, 1, 2.0, &view, rect), Some(original));
        project.tracking.tracks[0].correct(
            4.0,
            Pose {
                center: [0.4, 0.7],
                scale: 2.0,
                rotation: 90.0,
            },
        );
        let binding = project.meta_mut(1).attachment.as_mut().unwrap();
        binding.offset = [0.0, 0.0];
        binding.reference = Some(Pose {
            center: [0.26, 0.66],
            scale: 1.6,
            rotation: 0.0,
        });
        let moved = render_text(&project, 1, 4.0, &view, rect).unwrap();
        let Layer::Arrow {
            screen: Some(points),
            scale,
            rotation,
            width,
            ..
        } = &moved
        else {
            panic!()
        };
        assert!((points[0][0] - 0.36).abs() < 0.001 && (points[1][0] - 0.56).abs() < 0.001);
        assert!((*scale - 2.0).abs() < 0.001 && (*rotation - 90.0).abs() < 0.01);
        assert_eq!(*width, 5.0);
        let (a, b) = crate::scene::arrow_layer_ends(&moved, &view, rect).unwrap();
        // 160px base horizontal arrow becomes 320px vertical, centered at (.46,.4).
        assert!((a.x - (rect.left() + 368.0)).abs() < 0.1 && (b.x - a.x).abs() < 0.1);
        assert!((b.y - a.y - 320.0).abs() < 0.1);
        let mut loaded: crate::project::Project =
            serde_json::from_str(&serde_json::to_string(&project).unwrap()).unwrap();
        loaded.validate_attachments();
        assert!(detach_text(&mut loaded, 1, 4.0, &view, rect));
        assert_eq!(loaded.layers[1], moved);
        project.tracking.tracks[0].intervals = vec![[0.0, 2.5]];
        assert!(render_text(&project, 1, 3.0, &view, rect).is_none());
    }

    #[test]
    fn callout_follower_keeps_screen_placement_and_detaches_with_leader_transform() {
        use crate::project::{CALLOUTS, Layer};
        let (mut project, rect, view) = follower_fixture();
        project.layers[1] = Layer::new_callout_from(&CALLOUTS[0], [0.0, 0.0]);
        if let Layer::Callout { screen_anchor, .. } = &mut project.layers[1] {
            *screen_anchor = Some([0.3, 0.4]);
        }
        project.meta_mut(1).attachment = None;
        let owner = project.meta(0).id;
        let track = project.tracking.tracks[0].id.clone();
        let original = project.layers[1].clone();
        assert!(attach_text(&mut project, 1, owner, track, 2.0, &view, rect));
        assert_eq!(render_text(&project, 1, 2.0, &view, rect), Some(original));
        project.tracking.tracks[0].correct(
            4.0,
            Pose {
                center: [0.4, 0.7],
                scale: 2.0,
                rotation: 90.0,
            },
        );
        let binding = project.meta_mut(1).attachment.as_mut().unwrap();
        binding.offset = [0.0, 0.0];
        binding.reference = Some(Pose {
            center: [0.26, 0.66],
            scale: 1.6,
            rotation: 0.0,
        });
        let keys = &mut project.meta_mut(1).transform;
        for (track, start, end) in [
            (&mut keys.x, -80., 80.),
            (&mut keys.size, 28., 60.),
            (&mut keys.rotation, 5., 20.),
        ] {
            track.insert(crate::keyframes::Keyframe {
                time: 2.,
                value: start,
                ease: crate::project::Ease::Linear,
            });
            track.insert(crate::keyframes::Keyframe {
                time: 4.,
                value: end,
                ease: crate::project::Ease::Linear,
            });
        }
        let moved = render_text(&project, 1, 4.0, &view, rect).unwrap();
        let Layer::Callout {
            screen_anchor: Some(at),
            scale,
            rotation,
            offset,
            size,
            ..
        } = &moved
        else {
            panic!()
        };
        assert!((at[0] - 0.46).abs() < 0.001 && (at[1] - 0.4).abs() < 0.001);
        assert!((*scale - 2.0).abs() < 0.001 && (*rotation - 110.0).abs() < 0.01);
        assert_eq!((*offset, *size), ([80., -90.], 60.));
        let mut loaded: crate::project::Project =
            serde_json::from_str(&serde_json::to_string(&project).unwrap()).unwrap();
        loaded.validate_attachments();
        assert!(detach_text(&mut loaded, 1, 4.0, &view, rect));
        assert_eq!(loaded.layers[1], moved);
        project.tracking.tracks[0].intervals = vec![[0.0, 2.5]];
        assert!(render_text(&project, 1, 3.0, &view, rect).is_none());
    }

    #[test]
    fn chart_follower_preserves_layout_and_freezes_full_transform() {
        use crate::project::Layer;
        let (mut project, rect, view) = follower_fixture();
        project.layers[1] = Layer::new_chart([0.3, 0.4], [0.4, 0.3]);
        project.meta_mut(1).attachment = None;
        let owner = project.meta(0).id;
        let track = project.tracking.tracks[0].id.clone();
        assert!(attach_text(&mut project, 1, owner, track, 2.0, &view, rect));
        let before = project.layers[1].clone();
        assert_eq!(render_text(&project, 1, 2.0, &view, rect), Some(before));
        project.tracking.tracks[0].correct(
            4.0,
            Pose {
                center: [0.4, 0.7],
                scale: 2.0,
                rotation: 90.0,
            },
        );
        // Zero local offset isolates a source-center translation of .16 frame width.
        let binding = project.meta_mut(1).attachment.as_mut().unwrap();
        binding.offset = [0.0, 0.0];
        binding.reference = Some(Pose {
            center: [0.26, 0.66],
            scale: 1.6,
            rotation: 0.0,
        });
        let moved = render_text(&project, 1, 4.0, &view, rect).unwrap();
        let Layer::Chart {
            pos,
            size,
            scale,
            rotation,
            font,
            ..
        } = &moved
        else {
            panic!()
        };
        assert!((pos[0] - 0.46).abs() < 0.001 && (pos[1] - 0.4).abs() < 0.001);
        assert_eq!(*size, [0.4, 0.3]);
        assert_eq!(*font, 22.0);
        assert!((*scale - 2.0).abs() < 0.001 && (*rotation - 90.0).abs() < 0.01);
        let mut restored: crate::project::Project =
            serde_json::from_str(&serde_json::to_string(&project).unwrap()).unwrap();
        restored.validate_attachments();
        assert_eq!(
            render_text(&restored, 1, 4.0, &view, rect),
            Some(moved.clone())
        );
        assert!(detach_text(&mut restored, 1, 4.0, &view, rect));
        assert_eq!(restored.layers[1], moved);
        let mut history = crate::timeline::History::default();
        let original = project.clone();
        assert!(delete_owner(
            &mut project,
            owner,
            DeleteMode::Freeze,
            4.0,
            &view,
            rect
        ));
        assert_eq!(project.layers, vec![moved]);
        assert!(project.meta(0).attachment.is_none());
        history.commit(original.clone());
        assert!(history.undo(&mut project));
        assert_eq!(project, original);
        let binding = project.meta_mut(1).attachment.as_mut().unwrap();
        binding.follow_scale = false;
        binding.follow_rotation = false;
        let Layer::Chart {
            scale, rotation, ..
        } = render_text(&project, 1, 4.0, &view, rect).unwrap()
        else {
            panic!()
        };
        assert_eq!(scale, 1.0);
        assert_eq!(rotation, 0.0);
        project.tracking.tracks[0].intervals = vec![[0.0, 2.5]];
        assert!(render_text(&project, 1, 3.0, &view, rect).is_none());
    }

    #[test]
    fn legacy_plain_title_rotation_defaults_and_pinning_blocks_attachment() {
        use crate::project::Layer;
        let mut value =
            serde_json::to_value(Layer::new_title("Old title".into(), [0.3, 0.4], 0.0)).unwrap();
        value.as_object_mut().unwrap().remove("rotation");
        let Layer::Title { rotation, .. } = serde_json::from_value::<Layer>(value).unwrap() else {
            panic!()
        };
        assert_eq!(rotation, 0.0);
        let (mut project, rect, view) = follower_fixture();
        project.layers[1] = Layer::new_title("Pinned".into(), [0.3, 0.4], 0.0);
        if let Layer::Title { anchor, .. } = &mut project.layers[1] {
            *anchor = Some([0.0, 0.0]);
        }
        project.meta_mut(1).attachment = None;
        let before = project.clone();
        let owner = project.meta(0).id;
        let track = project.tracking.tracks[0].id.clone();
        assert!(!attach_text(
            &mut project,
            1,
            owner,
            track,
            2.0,
            &view,
            rect
        ));
        assert_eq!(project, before);
    }

    #[test]
    fn plain_title_attachment_keeps_placement_follows_and_freezes() {
        use crate::project::Layer;
        let (mut project, rect, view) = follower_fixture();
        project.layers[1] = Layer::new_title("Plain title".into(), [0.3, 0.4], 0.0);
        project.meta_mut(1).attachment = None;
        let owner = project.meta(0).id;
        let track = project.tracking.tracks[0].id.clone();
        assert!(attach_text(&mut project, 1, owner, track, 2.0, &view, rect));
        let Layer::Title {
            pos,
            size,
            rotation,
            ..
        } = render_text(&project, 1, 2.0, &view, rect).unwrap()
        else {
            panic!()
        };
        assert_eq!(pos, [0.3, 0.4]);
        assert_eq!(size, 56.0);
        assert!(rotation.abs() < 0.001);
        project.tracking.tracks[0].correct(
            3.0,
            Pose {
                center: [0.2, 0.7],
                scale: 2.0,
                rotation: 90.0,
            },
        );
        let moved = render_text(&project, 1, 3.0, &view, rect).unwrap();
        let Layer::Title { size, rotation, .. } = &moved else {
            panic!()
        };
        assert!((*size - 112.0).abs() < 0.01);
        assert!((*rotation - 90.0).abs() < 0.01);
        let saved = serde_json::to_string(&project).unwrap();
        let mut restored: crate::project::Project = serde_json::from_str(&saved).unwrap();
        restored.validate_attachments();
        assert_eq!(
            render_text(&restored, 1, 3.0, &view, rect),
            Some(moved.clone())
        );
        assert!(detach_text(&mut restored, 1, 3.0, &view, rect));
        assert_eq!(restored.layers[1], moved);
        assert!(restored.meta(1).attachment.is_none());
        project.tracking.tracks[0].intervals = vec![[0.0, 2.5]];
        assert!(render_text(&project, 1, 3.5, &view, rect).is_none());
        assert!(render_text(&restored, 1, 3.5, &view, rect).is_some());
    }

    #[test]
    fn follower_resolves_split_and_rate_clock_and_hides_gaps() {
        let (mut project, rect, view) = follower_fixture();
        assert!(crate::timeline::split_layer(&mut project, 0, 3.0));
        let binding = project.meta(2).attachment.unwrap();
        assert_eq!(resolve(&project, &binding, 3.0).unwrap().0, 1);
        if let crate::project::Layer::Overlay { media, .. } = &mut project.layers[1] {
            media.video.as_mut().unwrap().speed = 2.0;
        }
        assert!((resolve(&project, &binding, 3.5).unwrap().1.time - 4.0).abs() < 0.0001);
        project.meta_mut(1).hidden = true;
        assert!(render_text(&project, 2, 3.5, &view, rect).is_none());
        project.meta_mut(1).hidden = false;
        project.tracking.tracks[0].intervals = vec![[0.0, 2.5]];
        assert!(render_text(&project, 2, 3.5, &view, rect).is_none());
    }
    #[test]
    fn follower_transform_is_shared_resolution_independent_and_preserves_base() {
        use crate::project::Layer;
        let (mut project, rect, view) = follower_fixture();
        let before = project.clone();
        let Layer::TextFx {
            pos,
            size,
            rotation,
            ..
        } = render_text(&project, 1, 2.0, &view, rect).unwrap()
        else {
            panic!()
        };
        assert_eq!(pos, [0.3, 0.4]);
        assert!((size - 120.0).abs() < 0.01);
        assert!(rotation.abs() < 0.01);
        assert_eq!(project, before);
        project.tracking.tracks[0].correct(
            4.0,
            Pose {
                center: [0.4, 0.7],
                scale: 2.0,
                rotation: 90.0,
            },
        );
        let Layer::TextFx {
            pos,
            size,
            rotation,
            ..
        } = render_text(&project, 1, 4.0, &view, rect).unwrap()
        else {
            panic!()
        };
        assert!((pos[0] - 0.46).abs() < 0.001);
        assert!((pos[1] - 0.4).abs() < 0.001);
        assert!((size - 240.0).abs() < 0.1);
        assert!((rotation - 90.0).abs() < 0.1);
        let large = egui::Rect::from_min_size(egui::Pos2::ZERO, rect.size() * 2.0);
        let large_view = crate::geo::View::new(
            &crate::project::Camera {
                center: [0.0, 0.0],
                zoom: 2.0,
                bearing: 0.0,
                pitch: 0.0,
            },
            large.size().into(),
            false,
        );
        let Layer::TextFx {
            pos: b,
            size: bs,
            rotation: br,
            ..
        } = render_text(&project, 1, 4.0, &large_view, large).unwrap()
        else {
            panic!()
        };
        assert!((pos[0] - b[0]).abs() < 0.001);
        assert!((size - bs).abs() < 0.1);
        assert!((rotation - br).abs() < 0.1);
        project.tracking.tracks[0].samples = vec![Sample {
            time: 3.0,
            confidence: 0.1,
            ..Default::default()
        }];
        // Untagged estimates cannot suppress or blend into independently valid manual keys.
        let manual = render_text(&project, 1, 3.0, &view, rect).unwrap();
        project.tracking.tracks[0].samples.clear();
        assert_eq!(render_text(&project, 1, 3.0, &view, rect), Some(manual));
    }

    #[test]
    fn corrupt_reference_does_not_render_infinite_geometry() {
        let (mut project, rect, view) = follower_fixture();
        project
            .meta_mut(1)
            .attachment
            .as_mut()
            .unwrap()
            .reference
            .as_mut()
            .unwrap()
            .scale = 0.0;
        assert!(render_text(&project, 1, 2.0, &view, rect).is_none());
    }
    #[test]
    fn local_offset_and_follow_flags_use_source_geometry() {
        use crate::project::Layer;
        let (mut project, rect, view) = follower_fixture();
        project.tracking.tracks[0].correct(
            4.0,
            Pose {
                center: [0.4, 0.7],
                scale: 2.0,
                rotation: 90.0,
            },
        );
        let binding = project.meta_mut(1).attachment.as_mut().unwrap();
        binding.follow_scale = false;
        binding.follow_rotation = false;
        binding.offset = [0.1, 0.0];
        let Layer::TextFx {
            pos,
            size,
            rotation,
            ..
        } = render_text(&project, 1, 4.0, &view, rect).unwrap()
        else {
            panic!()
        };
        assert!((pos[0] - 0.46).abs() < 0.001);
        assert!((pos[1] - 0.72).abs() < 0.001);
        assert_eq!(size, 120.0);
        assert_eq!(rotation, 0.0);
    }

    #[test]
    fn attach_keeps_placement_keys_and_detach_freezes_only_transform() {
        use crate::project::Layer;
        let (mut project, rect, view) = follower_fixture();
        let binding = project.meta(1).attachment.unwrap();
        project.meta_mut(1).attachment = None;
        project
            .meta_mut(1)
            .transform
            .x
            .insert(crate::keyframes::Keyframe {
                time: 2.0,
                value: 0.35,
                ease: crate::project::Ease::Linear,
            });
        let keys = project.meta(1).transform.clone();
        assert!(attach_text(
            &mut project,
            1,
            binding.owner,
            binding.track,
            2.0,
            &view,
            rect
        ));
        let Layer::TextFx { pos, .. } = render_text(&project, 1, 2.0, &view, rect).unwrap() else {
            panic!()
        };
        assert!((pos[0] - 0.35).abs() < 0.0001);
        assert!((pos[1] - 0.4).abs() < 0.0001);
        assert_eq!(project.meta(1).transform, keys);
        project.tracking.tracks[0].correct(
            4.0,
            Pose {
                center: [0.4, 0.7],
                scale: 2.0,
                rotation: 90.0,
            },
        );
        let expected = render_text(&project, 1, 4.0, &view, rect).unwrap();
        let before = project.clone();
        let mut history = crate::timeline::History::default();
        assert!(detach_text(&mut project, 1, 4.0, &view, rect));
        history.commit(before.clone());
        assert!(project.meta(1).attachment.is_none());
        assert_eq!(project.meta(1).transform, Default::default());
        assert_eq!(project.render_text_layer(1, 4.0), Some(expected));
        assert!(history.undo(&mut project));
        assert_eq!(project, before);
    }
    #[test]
    fn owner_delete_choices_are_atomic_and_undoable() {
        let (mut project, rect, view) = follower_fixture();
        let owner = project.meta(0).id;
        let before = project.clone();
        assert!(!delete_owner(
            &mut project,
            owner,
            DeleteMode::KeepSegments,
            2.0,
            &view,
            rect
        ));
        assert_eq!(project, before);
        let mut history = crate::timeline::History::default();
        let expected = render_text(&project, 1, 2.0, &view, rect).unwrap();
        assert!(delete_owner(
            &mut project,
            owner,
            DeleteMode::Freeze,
            2.0,
            &view,
            rect
        ));
        history.commit(before.clone());
        assert_eq!(project.layers.len(), 1);
        assert!(project.meta(0).attachment.is_none());
        assert_eq!(project.render_text_layer(0, 2.0), Some(expected));
        assert_eq!(project.tracking.tracks.len(), 1);
        assert!(history.undo(&mut project));
        assert_eq!(project, before);
        assert!(delete_owner(
            &mut project,
            owner,
            DeleteMode::DeleteFollowers,
            2.0,
            &view,
            rect
        ));
        assert!(project.layers.is_empty());
        project = before;
        project.tracking.tracks[0].intervals.clear();
        project.tracking.tracks[0].corrections.clear();
        let before = project.clone();
        assert!(!delete_owner(
            &mut project,
            owner,
            DeleteMode::Freeze,
            2.0,
            &view,
            rect
        ));
        assert_eq!(project, before);
    }
    #[test]
    fn delete_can_preserve_other_segments_and_ui_requests_a_choice() {
        let (mut project, rect, view) = follower_fixture();
        let before = project.clone();
        let mut selection = crate::timeline::Selection::Layer(0);
        let mut history = crate::timeline::History::default();
        assert!(matches!(
            crate::timeline::request_delete(&mut project, &mut selection, &mut history),
            Some(crate::timeline::Request::DeleteOwner(_))
        ));
        assert_eq!(project, before);
        assert_eq!(selection, crate::timeline::Selection::Layer(0));
        let owner = project.meta(0).id;
        assert!(crate::timeline::split_layer(&mut project, 0, 3.0));
        let survivor = project.meta(1).id;
        assert!(delete_owner(
            &mut project,
            owner,
            DeleteMode::KeepSegments,
            2.0,
            &view,
            rect
        ));
        assert_eq!(project.meta(1).attachment.as_ref().unwrap().owner, survivor);
    }

    #[test]
    fn trimming_cannot_silently_orphan_a_surviving_follower() {
        let (mut project, _, _) = follower_fixture();
        crate::timeline::set_span(&mut project.layers[0], 0.0, 1.0);
        let before = project.clone();
        assert!(!crate::timeline::trim_before(&mut project, 2.0));
        assert_eq!(project, before);
    }

    #[test]
    fn attach_keeps_placement_on_cropped_perspective_screen_and_map_planes() {
        use crate::project::Layer;
        for screen in [true, false] {
            let (mut project, rect, view) = follower_fixture();
            let binding = project.meta(1).attachment.unwrap();
            project.meta_mut(1).attachment = None;
            if let Layer::Overlay {
                media,
                rotation,
                width_km,
                ..
            } = &mut project.layers[0]
            {
                media.screen = screen;
                media.crop = [0.1, 0.2, 0.9, 0.8];
                media.fit = crate::media::Fit::Cover;
                media.warp.corners = [[0.1, 0.1], [0.9, 0.0], [1.0, 0.95], [0.0, 0.8]];
                *rotation = 22.0;
                *width_km = 5000.0;
            }
            let at = crate::scene::media_point(
                &view,
                rect,
                &project.layers[0],
                [(0.45 - 0.1) / 0.8, (0.55 - 0.2) / 0.6],
            )
            .unwrap();
            let expected = [
                (at.x - rect.left()) / rect.width(),
                (at.y - rect.top()) / rect.height(),
            ];
            if let Layer::TextFx { pos, .. } = &mut project.layers[1] {
                *pos = expected;
            }
            project.tracking.tracks[0].correct(
                2.0,
                Pose {
                    center: [0.2, 0.7],
                    scale: 1.4,
                    rotation: 40.0,
                },
            );
            assert!(attach_text(
                &mut project,
                1,
                binding.owner,
                binding.track,
                2.0,
                &view,
                rect
            ));
            let Layer::TextFx { pos, .. } = render_text(&project, 1, 2.0, &view, rect).unwrap()
            else {
                panic!()
            };
            assert!(
                (pos[0] - expected[0]).abs() < 0.001 && (pos[1] - expected[1]).abs() < 0.001,
                "screen={screen}: {pos:?} vs {expected:?}"
            );
        }
    }

    #[test]
    fn estimated_samples_require_current_source_proof_but_manual_keys_remain() {
        let path = std::env::temp_dir().join(AssetId::new().0);
        std::fs::write(&path, b"abc").unwrap();
        let fingerprint = crate::media_source::Fingerprint::read(
            &path,
            &std::sync::atomic::AtomicBool::new(false),
        )
        .unwrap();
        let mut video = crate::video::VideoClip {
            path: path.clone(),
            fingerprint: Some(fingerprint.clone()),
            ..Default::default()
        };
        let mut track = Track {
            analysis_fingerprint: Some(fingerprint),
            samples: vec![
                Sample {
                    pose: Pose {
                        center: [0.1, 0.5],
                        ..Default::default()
                    },
                    ..Default::default()
                },
                Sample {
                    time: 1.0,
                    pose: Pose {
                        center: [0.9, 0.5],
                        ..Default::default()
                    },
                    ..Default::default()
                },
            ],
            intervals: vec![[0.0, 1.0]],
            ..Default::default()
        };
        assert!(track.sample_on(&video, 0.25, 1.0).is_none());
        video.verification = Some(
            crate::media_source::Verification::read(
                &path,
                &std::sync::atomic::AtomicBool::new(false),
            )
            .unwrap(),
        );
        assert!((track.sample_on(&video, 0.25, 1.0).unwrap().pose.center[0] - 0.3).abs() < 0.0001);
        let saved: crate::video::VideoClip =
            serde_json::from_str(&serde_json::to_string(&video).unwrap()).unwrap();
        assert_eq!(saved, video);
        assert!(track.sample_on(&saved, 0.25, 1.0).is_none());
        track.correct(
            0.5,
            Pose {
                center: [0.6, 0.5],
                ..Default::default()
            },
        );
        crate::media_source::replace_test_footage(&path);
        assert_eq!(
            track.sample_on(&video, 0.25, 1.0).unwrap().pose.center,
            [0.6, 0.5]
        );
        assert!(track.sample_on(&video, 0.5, 1.0).is_some());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn empty_intervals_do_not_invent_valid_motion() {
        let track = Track {
            asset: AssetId::new(),
            samples: vec![
                Sample::default(),
                Sample {
                    time: 1.0,
                    ..Default::default()
                },
            ],
            corrections: vec![Sample {
                time: 2.0,
                ..Default::default()
            }],
            ..Default::default()
        };
        assert!(track.sample(0.5).is_none());
        assert!(track.sample(2.0).is_some());
    }

    #[test]
    fn persisted_bindings_survive_reorder_and_owner_deletion_retains_tracks() {
        let (mut project, owner, track) = bound_project();
        project.swap_layers(0, 1);
        let file = std::env::temp_dir().join(format!("{}.omv.json", key("tracking-test")));
        crate::project::save(&project, &file).unwrap();
        let mut loaded = crate::project::load(&file).unwrap();
        std::fs::remove_file(file).unwrap();
        assert_eq!(loaded.meta(0).attachment.as_ref().unwrap().owner, owner);
        assert_eq!(
            loaded
                .tracking
                .get(&track)
                .unwrap()
                .sample(2.0)
                .unwrap()
                .pose
                .center,
            [0.2, 0.7]
        );
        loaded.remove_layer(1);
        assert!(loaded.meta(0).attachment.is_none());
        assert!(loaded.tracking.get(&track).is_some());
    }
    #[test]
    fn duplicates_share_tracks_and_foreign_paste_drops_invalid_binding() {
        let (mut project, owner, track) = bound_project();
        let mut clipboard = crate::timeline::Clipboard::default();
        clipboard.copy(&project, crate::timeline::Selection::Layer(1));
        crate::timeline::duplicate(&mut project, crate::timeline::Selection::Layer(1));
        assert_eq!(project.tracking.tracks.len(), 1);
        assert_eq!(project.meta(2).attachment.as_ref().unwrap().track, track);
        assert_eq!(project.meta(2).attachment.as_ref().unwrap().owner, owner);
        assert_ne!(project.meta(1).id, project.meta(2).id);
        let mut foreign = crate::project::Project::default();
        clipboard.paste(&mut foreign, 0.0);
        assert!(foreign.meta(0).attachment.is_none());
    }

    #[test]
    fn sampling_uses_shortest_rotation_log_scale_and_valid_intervals() {
        let mut track = Track {
            asset: AssetId::new(),
            intervals: vec![[0.0, 1.0], [2.0, 3.0]],
            samples: vec![
                Sample {
                    time: 0.0,
                    pose: Pose {
                        rotation: 350.0,
                        scale: 1.0,
                        ..Default::default()
                    },
                    ..Default::default()
                },
                Sample {
                    time: 1.0,
                    pose: Pose {
                        rotation: 10.0,
                        scale: 4.0,
                        center: [0.8, 0.6],
                    },
                    ..Default::default()
                },
                Sample {
                    time: 2.0,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        track.normalize();
        let sample = track.sample(0.5).unwrap();
        assert!((sample.pose.scale - 2.0).abs() < 1e-5);
        assert!(sample.pose.rotation.abs() < 1e-4);
        assert!(track.sample(1.5).is_none());
        assert!(track.sample(-1.0).is_none());
    }
    #[test]
    fn manual_pose_edits_transform_the_saved_projective_plane() {
        use crate::tracking_plane::Plane;
        let aspect = 2.0;
        let projective = Plane::from_matrix(glam::DMat3::from_cols_array(&[
            1.0, 0.0, 0.25, 0.0, 1.0, 0.10, 0.05, 0.02, 1.0,
        ]))
        .unwrap();
        let pose = Pose {
            center: projective
                .project([0.5, 0.5])
                .unwrap()
                .map(|axis| axis as f32),
            ..Default::default()
        };
        let sampled = Sample {
            time: 1.0,
            pose,
            plane: Some(projective),
            confidence: 0.4,
        };
        let mut track = Track::default();
        assert!(track.correct_pose(1.0, pose, Some(sampled), aspect));
        assert_eq!(track.corrections[0].plane, Some(projective));

        let after = Pose {
            center: [0.6, 0.4],
            scale: 1.5,
            rotation: 90.0,
        };
        assert!(track.correct_pose(1.0, after, Some(sampled), aspect));
        let key = track.corrections[0];
        assert_eq!(track.corrections.len(), 1);
        assert_eq!(key.confidence, 1.0);
        let edited = key.plane.unwrap();
        for canonical in [[0.5, 0.5], [0.2, 0.4], [0.8, 0.75]] {
            let p = projective.project(canonical).unwrap();
            let dx = p[0] - f64::from(pose.center[0]);
            let dy = p[1] - f64::from(pose.center[1]);
            let expected = [0.6 - 1.5 * dy * 2.0, 0.4 + 1.5 * dx / 2.0];
            let result = edited.project(canonical).unwrap();
            assert!(
                result
                    .into_iter()
                    .zip(expected)
                    .all(|(a, b)| (a - b).abs() < 1e-6)
            );
        }
        assert_ne!(Some(edited), Plane::from_pose(after, aspect));
        track.replace_analysis(vec![sampled], vec![[0.0, 2.0]]);
        let reopened: Track = serde_json::from_slice(&serde_json::to_vec(&track).unwrap()).unwrap();
        assert_eq!(reopened.sample(1.0), Some(key));
        assert!(!track.correct_pose(
            1.0,
            Pose {
                scale: 0.0,
                ..after
            },
            Some(key),
            aspect
        ));
        assert_eq!(track.corrections, vec![key]);
    }

    #[test]
    fn corrections_survive_reanalysis_and_serde() {
        let mut track = Track {
            asset: AssetId::new(),
            intervals: vec![[0.0, 4.0]],
            samples: vec![Sample::default()],
            analysis_report: Some(crate::motion_analysis::Report {
                first_lost: Some(1.0),
                ..Default::default()
            }),
            ..Default::default()
        };
        track.correct(
            2.0,
            Pose {
                center: [0.2, 0.7],
                ..Default::default()
            },
        );
        track.replace_analysis(
            vec![Sample {
                time: 2.0,
                pose: Pose {
                    center: [0.9, 0.9],
                    ..Default::default()
                },
                confidence: 0.3,
                plane: None,
            }],
            vec![[0.0, 4.0]],
        );
        assert!(track.analysis_report.is_none());
        let copy: Track = serde_json::from_str(&serde_json::to_string(&track).unwrap()).unwrap();
        let sample = copy.sample(2.0).unwrap();
        assert_eq!(sample.pose.center, [0.2, 0.7]);
        assert_eq!(sample.confidence, 1.0);
    }
    #[test]
    fn identities_survive_reorder_but_copies_get_new_ids() {
        use crate::project::{Layer, Project};
        let mut project = Project {
            layers: vec![
                Layer::new_title("First".into(), [0.5, 0.5], 0.0),
                Layer::new_title("Second".into(), [0.5, 0.5], 0.0),
            ],
            ..Default::default()
        };
        project.ensure_ids();
        let first = project.meta(0).id;
        let second = project.meta(1).id;
        project.swap_layers(0, 1);
        assert_eq!(project.meta(0).id, second);
        assert_eq!(project.meta(1).id, first);
        crate::timeline::duplicate(&mut project, crate::timeline::Selection::Layer(1));
        let copied = project.meta(2).id;
        assert_ne!(copied, first);
        project.remove_layer(2);
        project.insert_layer(
            2,
            Layer::new_title("New".into(), [0.5, 0.5], 0.0),
            Default::default(),
        );
        assert_ne!(project.meta(2).id, copied);
    }
    #[test]
    fn missing_and_duplicate_legacy_layer_ids_migrate_once() {
        use crate::project::{Layer, Project};
        let mut project = Project {
            layers: vec![
                Layer::new_title("A".into(), [0.5, 0.5], 0.0),
                Layer::new_title("B".into(), [0.5, 0.5], 0.0),
            ],
            ..Default::default()
        };
        project.meta.resize(2, Default::default());
        project.meta[0].id = LayerId(7);
        project.meta[1].id = LayerId(7);
        project.ensure_ids();
        assert_eq!(project.meta(0).id, LayerId(7));
        assert_ne!(project.meta(1).id, LayerId(7));
        let ids = project.meta.iter().map(|meta| meta.id).collect::<Vec<_>>();
        project.ensure_ids();
        assert_eq!(
            ids,
            project.meta.iter().map(|meta| meta.id).collect::<Vec<_>>()
        );
    }
}

#[path = "tracking_spans.rs"]
mod spans;
pub(crate) use spans::visible_spans;
