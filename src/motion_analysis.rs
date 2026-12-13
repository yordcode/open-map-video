//! Bounded footage-time analysis and transactional publication of reusable planar tracks.
use crate::motion_estimator::Homography;
use crate::project::{Layer, Project};
use crate::tracking::{Binding, LayerId, Pose, Sample, SharedAnchor, Track, TrackId};
use anyhow::{Context, bail};
use image::GrayImage;
use serde::{Deserialize, Serialize};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU32, Ordering},
};
use std::time::{Duration, Instant};
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub start: f32,
    pub end: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seed: Option<f32>,
    pub fps: u32,
    pub region: [f32; 4],
    pub max_side: u32,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            start: 0.0,
            end: 5.0,
            seed: None,
            fps: 10,
            region: [0.2, 0.2, 0.8, 0.8],
            max_side: 320,
        }
    }
}
impl Settings {
    fn seed_time(&self) -> f32 {
        self.seed.unwrap_or(self.start)
    }

    fn validate(&self) -> anyhow::Result<()> {
        if !self.start.is_finite()
            || !self.end.is_finite()
            || self.start < 0.0
            || self.end - self.start < 0.001
            || self.end > 86400.0
            || self.end - self.start > 120.0
            || !(self.start..=self.end).contains(&self.seed_time())
            || !(1..=30).contains(&self.fps)
            || ![320, 640].contains(&self.max_side)
            || !self
                .region
                .iter()
                .all(|v| v.is_finite() && (0.0..=1.0).contains(v))
            || self.region[0] >= self.region[2]
            || self.region[1] >= self.region[3]
        {
            bail!(
                "Use a valid footage range up to 120 seconds, 1–30 samples/s and a nonempty region"
            );
        }
        if ((self.end - self.start) * self.fps as f32).ceil() as usize + 1 > 1200 {
            bail!(
                "Analysis is limited to 1200 sampled frames; shorten the range or reduce samples/s"
            );
        }
        Ok(())
    }
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Report {
    pub decoded_frames: u32,
    pub lost_frames: u32,
    pub minimum_inliers: u32,
    pub first_lost: Option<f32>,
}
struct Data {
    samples: Vec<Sample>,
    intervals: Vec<[f32; 2]>,
    report: Report,
}
fn times(track: &Track, config: &Settings) -> anyhow::Result<Vec<f32>> {
    config.validate()?;
    let count = ((config.end - config.start) * config.fps as f32).ceil() as usize;
    let mut times: Vec<f32> = (0..=count)
        .map(|i| (config.start + i as f32 / config.fps as f32).min(config.end))
        .collect();
    let anchors: Vec<_> = track
        .corrections
        .iter()
        .filter(|sample| sample.time >= config.start && sample.time <= config.end)
        .take(1201)
        .map(|sample| sample.time)
        .collect();
    if anchors.len() > 1200 {
        bail!("Manual anchors exceed 1200 frames");
    }
    times.extend(anchors);
    times.sort_by(f32::total_cmp);
    times.dedup_by(|a, b| (*a - *b).abs() < 1e-5);
    let seed = config.seed_time();
    times.retain(|&time| (time - seed).abs() >= 1e-5);
    times.insert(times.partition_point(|&time| time < seed), seed);
    if times.len() > 1200 {
        bail!("Sample grid and manual anchors exceed 1200 frames");
    }
    Ok(times)
}
fn anchor(track: &Track, time: f32) -> Option<Pose> {
    track
        .corrections
        .iter()
        .rev()
        .find(|sample| (sample.time - time).abs() < 1e-4)
        .map(|sample| sample.pose)
}
struct Active {
    previous: GrayImage,
    base: Pose,
    plane: crate::tracking_plane::Plane,
    map: Homography,
    region: [f32; 4],
    confidence: f32,
}
fn region(map: &Homography, roi: [f32; 4]) -> Option<[f32; 4]> {
    let mut bounds = [1.0f32, 1.0, 0.0, 0.0];
    for point in [
        [roi[0], roi[1]],
        [roi[2], roi[1]],
        [roi[2], roi[3]],
        [roi[0], roi[3]],
    ] {
        let p = map.project([point[0] as f64, point[1] as f64])?;
        bounds[0] = bounds[0].min(p[0] as f32);
        bounds[1] = bounds[1].min(p[1] as f32);
        bounds[2] = bounds[2].max(p[0] as f32);
        bounds[3] = bounds[3].max(p[1] as f32);
    }
    for value in &mut bounds {
        *value = value.clamp(0.0, 1.0);
    }
    (bounds[2] > bounds[0] && bounds[3] > bounds[1]).then_some(bounds)
}
fn analyze_with(
    track: &Track,
    config: &Settings,
    aspect: f32,
    cancel: &AtomicBool,
    progress: &AtomicU32,
    mut decode: impl FnMut(f32) -> anyhow::Result<GrayImage>,
) -> anyhow::Result<Data> {
    if !aspect.is_finite() || aspect <= 0.0 {
        bail!("Video has no valid source aspect ratio");
    }
    let ticks = times(track, config)?;
    let seed = config.seed_time();
    let seed_index = ticks.partition_point(|&time| time < seed);
    let began = Instant::now();
    let mut seed_frame = None;
    let mut decode = |time| {
        if time == seed && seed_index > 0 {
            if let Some(image) = &seed_frame {
                return Ok(GrayImage::clone(image));
            }
            let image = decode(time)?;
            seed_frame = Some(image.clone());
            Ok(image)
        } else {
            decode(time)
        }
    };
    let mut forward = analyze_direction(
        track,
        config,
        aspect,
        cancel,
        &ticks[seed_index..],
        &mut decode,
        |completed| {
            progress.store((completed * 1000 / ticks.len()) as u32, Ordering::Relaxed);
        },
        began,
    )?;
    if seed_index > 0 {
        let reverse_ticks = ticks[..=seed_index]
            .iter()
            .rev()
            .copied()
            .collect::<Vec<_>>();
        let mut backward = analyze_direction(
            track,
            config,
            aspect,
            cancel,
            &reverse_ticks,
            &mut decode,
            |completed| {
                progress.store(
                    ((ticks.len() - seed_index + completed.saturating_sub(1)) * 1000 / ticks.len())
                        as u32,
                    Ordering::Relaxed,
                );
            },
            began,
        )?;
        backward.samples.reverse();
        backward.samples.pop();
        backward.samples.append(&mut forward.samples);
        backward.intervals.reverse();
        for interval in &mut backward.intervals {
            interval.swap(0, 1);
        }
        if let (Some(last), Some(first)) =
            (backward.intervals.last_mut(), forward.intervals.first_mut())
            && last[1] == first[0]
        {
            first[0] = last[0];
            backward.intervals.pop();
        }
        backward.intervals.append(&mut forward.intervals);
        backward.report.decoded_frames += forward.report.decoded_frames - 1;
        backward.report.lost_frames += forward.report.lost_frames;
        backward.report.minimum_inliers = backward
            .report
            .minimum_inliers
            .min(forward.report.minimum_inliers);
        backward.report.first_lost = backward
            .report
            .first_lost
            .into_iter()
            .chain(forward.report.first_lost)
            .min_by(f32::total_cmp);
        forward = backward;
    }
    if forward.report.minimum_inliers == u32::MAX {
        forward.report.minimum_inliers = 0;
    }
    progress.store(1000, Ordering::Relaxed);
    Ok(forward)
}

#[allow(clippy::too_many_arguments)]
fn analyze_direction(
    track: &Track,
    config: &Settings,
    aspect: f32,
    cancel: &AtomicBool,
    ticks: &[f32],
    decode: &mut impl FnMut(f32) -> anyhow::Result<GrayImage>,
    mut progress: impl FnMut(usize),
    began: Instant,
) -> anyhow::Result<Data> {
    let initial = anchor(track, config.seed_time())
        .context("Add a manual key at the analysis anchor to start tracking")?;
    let mut data = Data {
        samples: vec![],
        intervals: vec![],
        report: Report {
            minimum_inliers: u32::MAX,
            ..Default::default()
        },
    };
    let mut active: Option<Active> = None;
    for (i, &time) in ticks.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            bail!("Motion analysis cancelled");
        }
        if began.elapsed() > Duration::from_secs(300) {
            bail!("Motion analysis exceeded five minutes; shorten the range");
        }
        progress(i);
        if let Some(pose) = anchor(track, time) {
            let image = decode(time)?;
            data.report.decoded_frames += 1;
            if image.width() < 48
                || image.height() < 48
                || image.width() > config.max_side
                || image.height() > config.max_side
            {
                bail!(
                    "Tracking needs decoded dimensions between 48 and the selected analysis size"
                );
            }
            if active.is_some() {
                data.intervals.last_mut().unwrap()[1] = time;
            } else {
                data.intervals.push([time, time]);
            }
            let dx = pose.center[0] - initial.center[0];
            let dy = pose.center[1] - initial.center[1];
            let plane = track
                .corrections
                .iter()
                .rev()
                .find(|s| (s.time - time).abs() < 1e-4)
                .and_then(|s| s.plane)
                .or_else(|| crate::tracking_plane::Plane::from_pose(pose, aspect))
                .filter(|p| p.valid())
                .context("Manual anchor has no valid source plane")?;
            active = Some(Active {
                previous: image,
                base: pose,
                plane,
                map: Homography::identity(),
                region: [
                    config.region[0] + dx,
                    config.region[1] + dy,
                    config.region[2] + dx,
                    config.region[3] + dy,
                ],
                confidence: 1.0,
            });
            data.samples.push(Sample {
                time,
                pose,
                confidence: 1.0,
                plane: Some(plane),
            });
            continue;
        }
        let mut lost = true;
        if let Some(state) = &mut active {
            let image = decode(time)?;
            data.report.decoded_frames += 1;
            if image.dimensions() != state.previous.dimensions() {
                bail!("Video dimensions changed during motion analysis");
            }
            if let Some(roi) = region(&state.map, state.region)
                && let Some(step) =
                    crate::motion_estimator::estimate(&state.previous, &image, roi, cancel)
                && let Some(map) = state.map.then(&step.map)
                && let Some(pose) = map.mapped_pose(state.base, [image.width(), image.height()])
                && let Some(plane) = map.mapped_plane(state.plane)
            {
                state.confidence = state.confidence.min(step.confidence);
                data.samples.push(Sample {
                    time,
                    pose,
                    confidence: state.confidence,
                    plane: Some(plane),
                });
                data.intervals.last_mut().unwrap()[1] = time;
                data.report.minimum_inliers = data.report.minimum_inliers.min(step.inliers as u32);
                state.previous = image;
                state.map = map;
                lost = false;
            }
        }
        if lost {
            active = None;
            data.report.lost_frames += 1;
            data.report.first_lost =
                Some(data.report.first_lost.map_or(time, |first| first.min(time)));
        }
    }
    if cancel.load(Ordering::Relaxed) {
        bail!("Motion analysis cancelled");
    }
    Ok(data)
}
pub struct Completed {
    snapshot: Track,
    source: crate::video::VideoClip,
    config: Settings,
    proof: crate::media_source::Verification,
    data: Data,
    independent: Option<Independent>,
}

struct Independent {
    target: LayerId,
    source: LayerId,
    previous: Track,
    before: Binding,
    after: Binding,
}

impl Completed {
    pub fn summary(&self) -> String {
        format!(
            "Motion analysis saved: {} samples, {} valid intervals, {} lost sample times.",
            self.data.samples.len(),
            self.data.intervals.len(),
            self.data.report.lost_frames
        )
    }
    pub fn apply(&self, project: &mut Project) -> bool {
        if !self.proof.is_current(&self.source.path) {
            return false;
        }
        let valid_source = |layer: &Layer| matches!(layer, Layer::Overlay {media,..} if media.video.as_ref().is_some_and(|video|video.asset_id==self.source.asset_id && video.path==self.source.path && (video.fingerprint==self.source.fingerprint || video.fingerprint.as_ref()==Some(self.proof.fingerprint()))));
        if !project.layers.iter().any(valid_source) {
            return false;
        }
        let target = if let Some(independent) = &self.independent {
            let Some(index) = project
                .meta
                .iter()
                .position(|meta| meta.id == independent.target)
            else {
                return false;
            };
            if project.locked(index)
                || project.hidden(index)
                || project.meta(index).attachment.as_ref() != Some(&independent.before)
                || project.tracking.get(&independent.previous.id) != Some(&independent.previous)
                || project.tracking.get(&self.snapshot.id).is_some()
                || independent_range(
                    project,
                    index,
                    &independent.before,
                    &self.source.asset_id,
                    self.config.seed_time(),
                ) != [self.config.start, self.config.end]
                || !project.layers.iter().enumerate().any(|(i, layer)| {
                    project.meta(i).id == independent.source && valid_source(layer)
                })
            {
                return false;
            }
            Some(index)
        } else {
            if project.tracking.get(&self.snapshot.id) != Some(&self.snapshot) {
                return false;
            }
            None
        };
        let mut track = self.snapshot.clone();
        track.replace_analysis(self.data.samples.clone(), self.data.intervals.clone());
        track.analysis_fingerprint = Some(self.proof.fingerprint().clone());
        track.analysis_settings = Some(self.config.clone());
        track.analysis_report = Some(self.data.report.clone());
        if let (Some(index), Some(independent)) = (target, &self.independent) {
            project.tracking.tracks.push(track);
            project.meta_mut(index).attachment = Some(independent.after.clone());
        } else if let Some(stored) = project
            .tracking
            .tracks
            .iter_mut()
            .find(|track| track.id == self.snapshot.id)
        {
            *stored = track;
        }
        for layer in &mut project.layers {
            if let crate::project::Layer::Overlay { media, .. } = layer
                && let Some(video) = &mut media.video
                && video.asset_id == self.source.asset_id
                && video.path == self.source.path
            {
                video.fingerprint = Some(self.proof.fingerprint().clone());
                video.verification = Some(self.proof.clone());
                video.verification_failed = None;
            }
        }
        true
    }
}
pub struct Job {
    pub track: TrackId,
    pub asset: crate::tracking::AssetId,
    pub progress: Arc<AtomicU32>,
    cancel: Arc<AtomicBool>,
    abandoned: bool,
    work: Option<std::thread::JoinHandle<anyhow::Result<Completed>>>,
}
impl Job {
    pub fn start(
        project: &Project,
        owner: LayerId,
        id: TrackId,
        config: Settings,
    ) -> anyhow::Result<Self> {
        let index = project
            .meta
            .iter()
            .position(|meta| meta.id == owner)
            .context("Missing analysis source")?;
        let (source, aspect) = match project.layers.get(index) {
            Some(crate::project::Layer::Overlay { media, aspect, .. }) => {
                (media.video.clone(), *aspect)
            }
            _ => (None, 0.0),
        };
        let source = source.context("Analysis source must be a video")?;
        let snapshot = project
            .tracking
            .get(&id)
            .context("Missing motion track")?
            .clone();
        Self::spawn(source, snapshot, aspect, config, None)
    }

    pub(crate) fn start_independent(
        project: &Project,
        index: usize,
        time: f32,
    ) -> anyhow::Result<Self> {
        let meta = project.meta(index);
        let before = meta
            .attachment
            .context("Attach the layer to footage first")?;
        if meta.locked || meta.hidden || project.render_text_layer(index, time).is_none() {
            bail!("Move to a visible frame of the unlocked follower");
        }
        let (owner, sample) = crate::tracking::resolve(project, &before, time)
            .context("Move to a frame with valid motion before tracking independently")?;
        let Layer::Overlay { media, aspect, .. } = &project.layers[owner] else {
            bail!("The tracking source must be a video");
        };
        let source = media
            .video
            .clone()
            .context("The tracking source must be a video")?;
        let previous = project
            .tracking
            .get(&before.track)
            .context("Missing shared track")?
            .clone();
        let center = crate::tracking::offset_center(sample.pose, before.offset, *aspect);
        if !center.iter().all(|v| (0.0..=1.0).contains(v)) {
            bail!("Move the attachment anchor inside the footage before tracking it independently");
        }
        let mut after = before.clone();
        after.track = TrackId::new();
        after.shared_anchor.get_or_insert_with(|| SharedAnchor {
            track: before.track.clone(),
            offset: before.offset,
            anchor_keys: before.anchor_keys.clone(),
        });
        after.anchor_keys.clear();
        after.offset = [0.0, 0.0];
        let track = Track {
            id: after.track.clone(),
            asset: source.asset_id.clone(),
            name: format!("{} anchor", crate::timeline::display_name(project, index)),
            object_anchor: true,
            corrections: vec![Sample {
                time: sample.time,
                pose: Pose {
                    center,
                    ..sample.pose
                },
                ..Default::default()
            }],
            ..Default::default()
        };
        let [start, end] =
            independent_range(project, index, &before, &source.asset_id, sample.time);
        let config = Settings {
            start,
            end,
            seed: Some(sample.time),
            region: centered_region(center, 0.16),
            ..Default::default()
        };
        let independent = Independent {
            target: meta.id,
            source: project.meta(owner).id,
            previous,
            before,
            after,
        };
        Self::spawn(source, track, *aspect, config, Some(independent))
    }

    fn spawn(
        source: crate::video::VideoClip,
        snapshot: Track,
        aspect: f32,
        config: Settings,
        independent: Option<Independent>,
    ) -> anyhow::Result<Self> {
        config.validate()?;
        if snapshot.asset != source.asset_id
            || config.end > source.duration
            || anchor(&snapshot, config.seed_time()).is_none()
        {
            bail!("Choose this track's video range and add a manual key at its analysis anchor");
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        let progress = Arc::new(AtomicU32::new(0));
        let meter = progress.clone();
        let asset = source.asset_id.clone();
        let id = snapshot.id.clone();
        let work = std::thread::Builder::new().name("footage motion analysis".into()).spawn(move || {
            let proof = if source.estimates_match(source.fingerprint.as_ref()) {
                source.verification.clone().unwrap()
            } else {
                crate::media_source::Verification::read(&source.path, &flag)?
            };
            if source
                .fingerprint
                .as_ref()
                .is_some_and(|fingerprint| fingerprint != proof.fingerprint())
            {
                bail!(
                    "Video differs from its saved source identity; motion analysis was not published"
                );
            }
            let mut effective = config.clone();
            effective.end = effective.end.min((source.duration - 0.0001).max(0.0));
            let data = analyze_with(&snapshot, &effective, aspect, &flag, &meter, |time| {
                Ok(image::DynamicImage::ImageRgba8(crate::video::decode_frame(
                    &source.path,
                    time,
                    config.max_side,
                    &flag,
                )?)
                .into_luma8())
            })?;
            if config.seed.is_some() && data.samples.len() <= 1 {
                bail!("Could not follow this anchor. Choose a point on a textured object.");
            }
            if !proof.is_current(&source.path) {
                bail!("Source changed during motion analysis");
            }
            Ok(Completed {
                snapshot,
                source,
                config,
                proof,
                data,
                independent,
            })
        })?;
        Ok(Self {
            track: id,
            asset,
            progress,
            cancel,
            abandoned: false,
            work: Some(work),
        })
    }
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
    pub fn abandon(&mut self) {
        self.abandoned = true;
        self.cancel();
    }
    pub fn is_abandoned(&self) -> bool {
        self.abandoned
    }
    pub fn poll(&mut self) -> Option<anyhow::Result<Completed>> {
        if !self.work.as_ref().is_some_and(|work| work.is_finished()) {
            return None;
        }
        let result = self
            .work
            .take()?
            .join()
            .unwrap_or_else(|_| Err(anyhow::anyhow!("Motion analysis worker stopped")));
        Some(if self.cancel.load(Ordering::Relaxed) {
            Err(anyhow::anyhow!("Motion analysis cancelled"))
        } else {
            result
        })
    }
}

fn independent_range(
    project: &Project,
    index: usize,
    binding: &Binding,
    asset: &crate::tracking::AssetId,
    seed: f32,
) -> [f32; 2] {
    let (start, end) = crate::timeline::span(&project.layers[index], project.duration);
    let [first, last] = project
        .layers
        .iter()
        .enumerate()
        .filter_map(|(i, layer)| {
            let Layer::Overlay {
                media,
                start: source_start,
                end: source_end,
                ..
            } = layer
            else {
                return None;
            };
            let video = media.video.as_ref()?;
            if project.hidden(i)
                || !binding.contains_owner(project.meta(i).id)
                || &video.asset_id != asset
            {
                return None;
            }
            let first = start.max(*source_start);
            let last = end.min(*source_end);
            (first < last).then(|| {
                [
                    video.source_time(*source_start, first),
                    video.source_time(*source_start, last),
                ]
            })
        })
        .fold([seed, seed], |[first, last], [a, b]| {
            [first.min(a), last.max(b)]
        });
    [first.max(seed - 55.0), last.min(seed + 55.0)]
}

fn centered_region([x, y]: [f32; 2], radius: f32) -> [f32; 4] {
    [
        (x - radius).max(0.0),
        (y - radius).max(0.0),
        (x + radius).min(1.0),
        (y + radius).min(1.0),
    ]
}
impl Drop for Job {
    fn drop(&mut self) {
        self.cancel();
    }
}

/// Saved settings and source-time controls; edits use the surrounding inspector undo transaction.
pub fn inspector(ui: &mut egui::Ui, app: &mut crate::app::App, index: usize) {
    let Some(crate::project::Layer::Overlay {
        media, start, end, ..
    }) = app.project.layers.get(index)
    else {
        return;
    };
    let Some(video) = &media.video else {
        return;
    };
    let video = video.clone();
    let (start, end) = (*start, end.min(app.project.duration));
    let source_time = video.source_time(start, app.playhead);
    let owner = app.project.meta(index).id;
    let choices: Vec<_> = app
        .project
        .tracking
        .tracks
        .iter()
        .filter(|track| track.asset == video.asset_id)
        .filter(|track| !track.corrections.is_empty())
        .map(|track| (track.id.clone(), track.name.clone()))
        .collect();
    if choices.is_empty() {
        return;
    }
    crate::theme::section(ui, "Planar motion analysis | experimental");
    let choice_id = egui::Id::unique(("analysis-track", owner.0));
    let selected = ui.data(|data| data.get_temp::<TrackId>(choice_id));
    let mut selected = selected
        .filter(|id| choices.iter().any(|(track, _)| track == id))
        .unwrap_or_else(|| choices[0].0.clone());
    let busy = app.motion_job.is_some();
    ui.add_enabled_ui(!busy, |ui| {
        let label = choices
            .iter()
            .find(|(id, _)| id == &selected)
            .map(|(_, name)| name.as_str())
            .unwrap_or("Track");
        egui::ComboBox::from_id_salt("analysis-track-choice")
            .selected_text(label)
            .show_ui(ui, |ui| {
                for (id, name) in &choices {
                    ui.selectable_value(&mut selected, id.clone(), name);
                }
            });
    });
    ui.data_mut(|data| data.insert_temp(choice_id, selected.clone()));
    let track = app.project.tracking.get(&selected).unwrap().clone();
    let Some(seed) = track
        .corrections
        .iter()
        .rev()
        .find(|sample| sample.time <= source_time)
        .or(track.corrections.first())
    else {
        return;
    };
    let mut config = track.analysis_settings.clone().unwrap_or_else(|| Settings {
        start: seed.time,
        end: (seed.time + 5.0).min(video.duration),
        region: centered_region(seed.pose.center, 0.2),
        ..Default::default()
    });
    let mut changed = false;
    if crate::inspector::advanced(ui) {
        ui.add_enabled_ui(!busy && !app.project.locked(index), |ui| {
            let old = config.seed_time();
            let mut chosen = old;
            if config.seed.is_some() {
                changed |= ui
                    .add(
                        egui::DragValue::new(&mut config.start)
                            .speed(0.05)
                            .range(0.0..=old)
                            .prefix("Start footage (s) "),
                    )
                    .changed();
            }
            egui::ComboBox::from_id_salt("analysis-anchor")
                .selected_text(format!("Analysis anchor {old:.3} s"))
                .show_ui(ui, |ui| {
                    for sample in &track.corrections {
                        ui.selectable_value(
                            &mut chosen,
                            sample.time,
                            format!("Footage {:.3} s", sample.time),
                        );
                    }
                });
            if chosen != old {
                changed = true;
                if config.seed.is_some() {
                    config.seed = Some(chosen);
                    config.start = config.start.min(chosen);
                } else {
                    config.start = chosen;
                }
                if config.end <= chosen {
                    config.end = (chosen + 5.0).min(video.duration);
                }
            }
            changed |= ui
                .add(
                    egui::DragValue::new(&mut config.end)
                        .speed(0.05)
                        .range(0.0..=video.duration)
                        .prefix("End footage (s) "),
                )
                .changed();
            changed |= crate::theme::labeled(ui, "Samples/s", |ui| {
                ui.add(egui::Slider::new(&mut config.fps, 1..=30).clamping(egui::SliderClamping::Edits))
            })
            .changed();
            egui::ComboBox::from_id_salt("analysis-size")
                .selected_text(format!("{} px analysis", config.max_side))
                .show_ui(ui, |ui| {
                    changed |= ui
                        .selectable_value(&mut config.max_side, 320, "320 px | faster")
                        .changed();
                    changed |= ui
                        .selectable_value(&mut config.max_side, 640, "640 px | finer")
                        .changed();
                });
            ui.label("Region in original footage (0–1)");
            for (a, b, label_a, label_b) in [(0, 2, "X min ", "X max "), (1, 3, "Y min ", "Y max ")] {
                ui.horizontal(|ui| {
                    changed |= ui
                        .add(
                            egui::DragValue::new(&mut config.region[a])
                                .speed(0.005)
                                .range(0.0..=1.0)
                                .prefix(label_a),
                        )
                        .changed();
                    changed |= ui
                        .add(
                            egui::DragValue::new(&mut config.region[b])
                                .speed(0.005)
                                .range(0.0..=1.0)
                                .prefix(label_b),
                        )
                        .changed();
                });
            }
            if ui.button("Centre region on anchor").clicked()
                && let Some(pose) = anchor(&track, config.seed_time())
            {
                config.region =
                    centered_region(pose.center, if config.seed.is_some() { 0.16 } else { 0.2 });
                changed = true;
            }
        });
    }
    ui.data_mut(|data| {
        data.insert_temp(
            egui::Id::unique(("analysis-region", owner.0)),
            config.clone(),
        )
    });
    if changed
        && let Some(track) = app
            .project
            .tracking
            .tracks
            .iter_mut()
            .find(|track| track.id == selected)
    {
        track.analysis_settings = Some(config.clone());
    }
    let error_id = egui::Id::unique(("analysis-error", owner.0));
    if ui
        .add_enabled(
            !busy && app.source_relink.is_none() && !app.project.locked(index),
            egui::Button::new("Analyze footage motion"),
        )
        .clicked()
    {
        match Job::start(&app.project, owner, selected, config) {
            Ok(job) => {
                app.motion_job = Some(job);
                app.playing = false;
                ui.data_mut(|data| data.remove::<String>(error_id));
            }
            Err(error) => {
                ui.data_mut(|data| data.insert_temp(error_id, error.to_string()));
            }
        }
    }
    if let Some(error) = ui.data(|data| data.get_temp::<String>(error_id)) {
        ui.colored_label(ui.visuals().error_fg_color, error);
    }
    if let Some(report) = &track.analysis_report {
        ui.label(format!(
            "Decoded frames: {} | Fewest matched points: {}",
            report.decoded_frames, report.minimum_inliers
        ));
        if let Some(time) = report.first_lost {
            ui.weak(format!("First lost motion: {time:.3} s"));
            let seek = video.scene_time(start, end, time);
            let button = ui.add_enabled(
                !busy && seek.is_some(),
                egui::Button::new("Go to first lost frame"),
            );
            let button = if seek.is_none() {
                button.on_disabled_hover_text("This footage time is outside the selected clip.")
            } else {
                button
            };
            if button.clicked()
                && let Some(time) = seek
            {
                app.playhead = time;
                app.playing = false;
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use image::{GrayImage, Luma};
    fn texture() -> GrayImage {
        let mut state = 0x781a3721u32;
        let image = GrayImage::from_fn(192, 144, |_, _| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            Luma([(state >> 24) as u8])
        });
        image::imageops::blur(&image, 0.8)
    }
    fn frame(base: &GrayImage, index: usize) -> GrayImage {
        GrayImage::from_fn(192, 144, |x, y| {
            if x >= index as u32 * 2 {
                *base.get_pixel(x - index as u32 * 2, y)
            } else {
                Luma([0])
            }
        })
    }
    fn track() -> crate::tracking::Track {
        crate::tracking::Track {
            asset: crate::tracking::AssetId::new(),
            corrections: vec![
                crate::tracking::Sample {
                    pose: crate::tracking::Pose {
                        center: [0.4, 0.5],
                        ..Default::default()
                    },
                    ..Default::default()
                },
                crate::tracking::Sample {
                    time: 0.6,
                    pose: crate::tracking::Pose {
                        center: [0.4 + 12.0 / 192.0, 0.5],
                        ..Default::default()
                    },
                    ..Default::default()
                },
            ],
            ..Default::default()
        }
    }
    fn settings() -> Settings {
        Settings {
            start: 0.0,
            end: 0.9,
            fps: 10,
            region: [0.2, 0.2, 0.8, 0.8],
            ..Default::default()
        }
    }
    #[test]
    fn analysis_saves_known_projective_vertex_motion() {
        let base = texture();
        let mut original = track();
        original.corrections = vec![Sample {
            pose: Pose {
                center: [0.4, 0.5],
                ..Default::default()
            },
            ..Default::default()
        }];
        let config = Settings {
            end: 0.3,
            ..settings()
        };
        let data = analyze_with(
            &original,
            &config,
            0.75,
            &AtomicBool::new(false),
            &AtomicU32::new(0),
            |time| {
                let t = time as f64 / 0.3;
                let matrix = glam::DMat3::from_cols_array(&[
                    1.0,
                    0.0,
                    0.04 * t,
                    0.0,
                    1.0,
                    -0.02 * t,
                    0.02 * t,
                    0.01 * t,
                    1.0,
                ]);
                let inverse = matrix.inverse();
                Ok(GrayImage::from_fn(192, 144, |x, y| {
                    let q = inverse * glam::DVec3::new(x as f64 / 192.0, y as f64 / 144.0, 1.0);
                    let (sx, sy) = (q.x / q.z * 192.0, q.y / q.z * 144.0);
                    if !(0.0..191.0).contains(&sx) || !(0.0..143.0).contains(&sy) {
                        return Luma([0]);
                    }
                    let (ix, iy) = (sx.floor() as u32, sy.floor() as u32);
                    let (fx, fy) = (sx.fract(), sy.fract());
                    let value = base.get_pixel(ix, iy)[0] as f64 * (1.0 - fx) * (1.0 - fy)
                        + base.get_pixel(ix + 1, iy)[0] as f64 * fx * (1.0 - fy)
                        + base.get_pixel(ix, iy + 1)[0] as f64 * (1.0 - fx) * fy
                        + base.get_pixel(ix + 1, iy + 1)[0] as f64 * fx * fy;
                    Luma([value.round() as u8])
                }))
            },
        )
        .unwrap();
        assert_eq!(
            data.samples.len(),
            4,
            "analysis lost known mild perspective"
        );
        let saved = serde_json::to_string(&data.samples).unwrap();
        let samples: Vec<Sample> = serde_json::from_str(&saved).unwrap();
        for sample in samples {
            let plane = sample
                .plane
                .expect("full perspective must survive analysis and JSON");
            let t = sample.time as f64 / 0.3;
            for [x, y] in [[0.3, 0.3], [0.7, 0.3], [0.7, 0.7], [0.3, 0.7]] {
                let p = plane.project([x, y]).unwrap();
                let x = x - 0.1;
                let denominator = 1.0 + 0.04 * t * x - 0.02 * t * y;
                let error = ((p[0] - (x + 0.02 * t) / denominator) * 192.0)
                    .hypot((p[1] - (y + 0.01 * t) / denominator) * 144.0);
                assert!(error < 1.5, "vertex error {error}px at {}", sample.time);
            }
        }
    }

    #[test]
    fn source_time_sampling_reanchors_after_loss_without_bridging_gap() {
        let base = texture();
        let original = track();
        let progress = std::sync::atomic::AtomicU32::new(0);
        let data = analyze_with(
            &original,
            &settings(),
            0.75,
            &AtomicBool::new(false),
            &progress,
            |time| {
                let index = (time * 10.0).round() as usize;
                Ok(if [4, 5].contains(&index) {
                    GrayImage::from_pixel(192, 144, Luma([0]))
                } else {
                    frame(&base, index)
                })
            },
        )
        .unwrap();
        assert_eq!(data.intervals.len(), 2);
        assert!(data.intervals[0][1] <= 0.3001 && data.intervals[1][0] >= 0.5999);
        assert!(
            !data
                .samples
                .iter()
                .any(|sample| sample.time > 0.3001 && sample.time < 0.5999)
        );
        for sample in &data.samples {
            assert!(
                (sample.pose.center[0] - (0.4 + sample.time * 20.0 / 192.0)).abs() * 192.0 < 1.5
            );
        }
        assert!(data.report.lost_frames >= 1);
        assert!(data.report.minimum_inliers >= 8);
        assert_eq!(progress.load(Ordering::Relaxed), 1000);
    }

    #[test]
    fn an_interior_anchor_tracks_both_directions_and_counts_each_frame_once() {
        let base = texture();
        let config = Settings {
            seed: Some(0.5),
            region: [0.26, 0.30, 0.62, 0.70],
            ..settings()
        };
        let mut track = track();
        track.corrections = vec![Sample {
            time: 0.5,
            pose: Pose {
                center: [0.45, 0.5],
                ..Default::default()
            },
            ..Default::default()
        }];
        let mut decoded = Vec::new();
        let data = analyze_with(
            &track,
            &config,
            0.75,
            &AtomicBool::new(false),
            &AtomicU32::new(0),
            |time| {
                let index = (time * 10.0).round() as usize;
                decoded.push(index);
                Ok(if [2, 8].contains(&index) {
                    GrayImage::new(192, 144)
                } else {
                    frame(&base, index)
                })
            },
        )
        .unwrap();
        assert_eq!(decoded, [5, 6, 7, 8, 4, 3, 2]);
        assert_eq!(data.report.decoded_frames, 7);
        assert_eq!(data.report.lost_frames, 5);
        assert_eq!(data.report.first_lost, Some(0.0));
        assert_eq!(data.intervals, [[0.3, 0.7]]);
        assert_eq!(data.samples.len(), 5);
        for sample in data.samples {
            let expected = 0.45 + (sample.time - 0.5) * 20.0 / 192.0;
            assert!(
                (sample.pose.center[0] - expected).abs() * 192.0 < 1.25,
                "{sample:?}"
            );
        }
    }
    #[test]
    fn viewing_out_of_frame_motion_does_not_add_manual_keys() {
        let mut motion = track();
        motion.correct(
            0.5,
            Pose {
                center: [1.3, -0.2],
                scale: 20.0,
                rotation: 12.0,
            },
        );
        let mut owner = crate::project::Layer::new_overlay(
            [0.0, 0.0],
            String::new(),
            0.75,
            "Motion".into(),
            10.0,
        );
        if let crate::project::Layer::Overlay { media, .. } = &mut owner {
            media.video = Some(crate::video::VideoClip {
                asset_id: motion.asset.clone(),
                duration: 1.0,
                ..Default::default()
            });
        }
        let mut project = crate::project::Project {
            layers: vec![owner],
            ..Default::default()
        };
        project.ensure_ids();
        project.tracking.insert(motion).unwrap();
        let before = project.clone();
        let ctx = egui::Context::default();
        ctx.run_ui(Default::default(), |ui| {
            crate::tracking::inspector(ui, &mut project, 0, 0.5);
        })
        .textures_delta
        .clear();
        assert_eq!(project, before);
    }

    #[test]
    fn first_lost_frame_button_seeks_trimmed_retimed_footage_without_editing() {
        use crate::{app::App, project::Layer, tiles::TileCache, video::VideoClip};
        let ctx = egui::Context::default();
        let cache = tempfile::tempdir().unwrap();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(cache.path().into()));
        let mut motion = track();
        motion.analysis_report = Some(Report {
            first_lost: Some(4.0),
            ..Default::default()
        });
        let mut layer = Layer::new_overlay([0., 0.], String::new(), 0.75, "Video".into(), 20.);
        if let Layer::Overlay {
            media, start, end, ..
        } = &mut layer
        {
            *start = 10.;
            *end = 12.;
            media.video = Some(VideoClip {
                asset_id: motion.asset.clone(),
                duration: 8.,
                trim: 2.,
                used: 4.,
                speed: 2.,
                ..Default::default()
            });
        }
        app.project.layers = vec![layer];
        app.project.duration = 20.;
        app.project.ensure_ids();
        app.project.tracking.insert(motion).unwrap();
        app.playhead = 10.;
        app.playing = true;
        let original = app.project.clone();
        let frame = |app: &mut App, events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(900., 900.),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| inspector(ui, app, 0),
            );
            output.textures_delta.clear();
            output
        };
        fn button_text(shape: &egui::Shape) -> Option<egui::Pos2> {
            match shape {
                egui::Shape::Text(text) if text.galley.job.text == "Go to first lost frame" => {
                    Some(text.pos + egui::vec2(8., 6.))
                }
                egui::Shape::Vec(shapes) => shapes.iter().find_map(button_text),
                _ => None,
            }
        }
        let pos = frame(&mut app, vec![])
            .shapes
            .iter()
            .find_map(|item| button_text(&item.shape))
            .expect("missing tracking recovery button");
        let pointer = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(
            &mut app,
            vec![egui::Event::PointerMoved(pos), pointer(true)],
        );
        frame(&mut app, vec![pointer(false)]);
        assert_eq!(app.playhead, 11.);
        assert!(!app.playing);
        assert_eq!(app.project, original);
    }

    #[test]
    fn settings_bounds_and_missing_seed_fail_before_decode() {
        let original = track();
        let mut config = settings();
        let calls = std::cell::Cell::new(0);
        config.end = 130.0;
        assert!(
            analyze_with(
                &original,
                &config,
                0.75,
                &AtomicBool::new(false),
                &AtomicU32::new(0),
                |_| {
                    calls.set(calls.get() + 1);
                    Ok(texture())
                }
            )
            .is_err()
        );
        assert_eq!(calls.get(), 0);
        config = settings();
        config.start = 0.15;
        assert!(
            analyze_with(
                &original,
                &config,
                0.75,
                &AtomicBool::new(false),
                &AtomicU32::new(0),
                |_| {
                    calls.set(calls.get() + 1);
                    Ok(texture())
                }
            )
            .is_err()
        );
        assert_eq!(calls.get(), 0);
        assert!(
            analyze_with(
                &original,
                &settings(),
                0.75,
                &AtomicBool::new(true),
                &AtomicU32::new(0),
                |_| Ok(texture())
            )
            .is_err()
        );
    }
    pub(crate) fn footage_fixture() -> (crate::project::Project, std::path::PathBuf) {
        use crate::project::{Layer, Project};
        let dir = std::env::temp_dir().join(format!(
            "omv-analysis-{}",
            crate::tracking::AssetId::new().0
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let base = texture();
        for index in 0..10 {
            frame(&base, index)
                .save(dir.join(format!("frame{index:02}.bmp")))
                .unwrap();
        }
        let path = dir.join("source.mkv");
        assert!(
            std::process::Command::new(crate::export::ffmpeg_path())
                .args(["-v", "error", "-y", "-framerate", "10", "-protocol_whitelist", "file,pipe,fd", "-i"])
                .arg(dir.join("frame%02d.bmp"))
                .args(["-c:v", "ffv1"])
                .arg(&path)
                .status()
                .unwrap()
                .success()
        );
        let mut owner = Layer::new_overlay([0.0, 0.0], String::new(), 0.75, "Footage".into(), 10.0);
        let original = track();
        if let Layer::Overlay { media, .. } = &mut owner {
            media.video = Some(crate::video::VideoClip {
                path,
                duration: 1.0,
                asset_id: original.asset.clone(),
                ..Default::default()
            });
        }
        let mut project = Project {
            layers: vec![owner],
            ..Default::default()
        };
        project.ensure_ids();
        project.tracking.insert(original.clone()).unwrap();
        project.tracking.tracks[0].analysis_settings = Some(settings());
        project.duration = 1.0;
        project.auto_duration = false;
        if let crate::project::Layer::Overlay { end, .. } = &mut project.layers[0] {
            *end = 1.0;
        }
        (project, dir)
    }

    #[test]
    #[ignore = "requires FFmpeg"]
    fn independent_anchor_inspector_tracks_one_follower_and_commits_one_undo_step() {
        use crate::{app::App, geo::View, tiles::TileCache, tracking};
        use egui::{Event, Pos2, RawInput, Rect, Shape, vec2};
        let (mut project, dir) = footage_fixture();
        if let Layer::Overlay { media, .. } = &mut project.layers[0] {
            media.screen = true;
            media.width = 1.0;
            media.height = 1.0;
            media.fit = crate::media::Fit::Stretch;
        }
        let track = &mut project.tracking.tracks[0];
        track.corrections.truncate(1);
        track.intervals = vec![[0.0, 1.0]];
        let shared = track.clone();
        let owner = project.meta(0).id;
        let seed = 0.5;
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0));
        let camera = crate::scene::FALLBACK_CAM;
        let view = View::new(&camera, rect.size().into(), false);
        for (name, position) in [("Follower", [0.52, 0.53]), ("Camera follower", [0.6, 0.41])] {
            let index = project.layers.len();
            project.insert_layer(
                index,
                Layer::new_title(name.into(), position, 200.0),
                Default::default(),
            );
            assert!(tracking::attach_text(
                &mut project,
                index,
                owner,
                shared.id.clone(),
                seed,
                &view,
                rect
            ));
        }
        let render = |project: &Project, index, time| {
            let Layer::Title { pos, .. } =
                tracking::render_text(project, index, time, &view, rect).unwrap()
            else {
                panic!("expected a title");
            };
            pos
        };
        let before = project.clone();
        let ctx = egui::Context::default();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(dir.join("tiles")));
        app.project = project;
        app.map_rect = rect;
        app.canvas_rect = app.map_rect;
        app.playhead = seed;
        app.playing = true;
        let inspector_frame = |app: &mut App, events| {
            let mut output = ctx.run_ui(
                RawInput {
                    screen_rect: Some(rect),
                    events,
                    ..Default::default()
                },
                |ui| tracking::binding_inspector(ui, app, 1),
            );
            output.textures_delta.clear();
            output
        };
        fn button_text(shape: &Shape) -> Option<Pos2> {
            match shape {
                Shape::Text(text) if text.galley.job.text == "Track this anchor independently" => {
                    Some(text.pos + vec2(8.0, 6.0))
                }
                Shape::Vec(shapes) => shapes.iter().find_map(button_text),
                _ => None,
            }
        }
        let position = inspector_frame(&mut app, vec![])
            .shapes
            .iter()
            .find_map(|item| button_text(&item.shape))
            .unwrap();
        let pointer = |pressed| Event::PointerButton {
            pos: position,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        inspector_frame(&mut app, vec![Event::PointerMoved(position), pointer(true)]);
        inspector_frame(&mut app, vec![pointer(false)]);
        assert!(app.motion_job.is_some());
        assert!(!app.playing);
        assert_eq!(app.project, before);
        let wait = |app: &mut App| {
            let deadline = Instant::now() + Duration::from_secs(30);
            while app.motion_job.is_some() {
                app.poll_motion_analysis(&ctx);
                assert!(Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        wait(&mut app);
        assert_eq!(app.project.tracking.tracks.len(), 2, "{}", app.status);
        assert_eq!(&app.project.tracking.tracks[0], &shared);
        assert_eq!(app.project.meta(2).attachment, before.meta(2).attachment);
        assert_eq!(render(&app.project, 1, seed), render(&before, 1, seed));
        for time in [0.1, 0.8] {
            let old = render(&before, 1, time);
            let independent = render(&app.project, 1, time);
            assert!((independent[0] - (old[0] + (time - seed) * 20.0 / 192.0)).abs() * 192.0 < 1.5);
            assert_eq!(render(&app.project, 2, time), render(&before, 2, time));
        }
        let file = dir.join("independent.omv");
        crate::project::save(&app.project, &file).unwrap();
        let mut reopened = crate::project::load(&file).unwrap();
        crate::media_source::verify_estimated_sources(&mut reopened, &AtomicBool::new(false))
            .unwrap();
        assert_eq!(render(&reopened, 1, 0.8), render(&app.project, 1, 0.8));
        let binding = reopened.meta(1).attachment.unwrap();
        assert_eq!(binding.shared_anchor.unwrap().track, shared.id);
        assert!(app.history.undo(&mut app.project));
        assert_eq!(app.project, before);

        app.motion_job = Some(Job::start_independent(&app.project, 1, seed).unwrap());
        app.project.meta_mut(1).attachment.as_mut().unwrap().offset[1] += 0.01;
        let edited = app.project.clone();
        wait(&mut app);
        assert_eq!(app.project, edited);
        assert!(app.status.contains("discarded"));
        let cancelled = Job::start_independent(&app.project, 1, seed).unwrap();
        cancelled.cancel();
        app.motion_job = Some(cancelled);
        wait(&mut app);
        assert_eq!(app.project, edited);
        assert!(app.status.contains("cancelled"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    #[ignore = "requires FFmpeg and OMV_TRACKED_FOOTAGE_PROJECT pointing to a saved regional follower fixture"]
    fn independent_follower_keeps_the_shared_track_on_real_footage() {
        use crate::{app::App, media_source::Verification, project::Layer, tiles::TileCache};

        let file = std::env::var_os("OMV_TRACKED_FOOTAGE_PROJECT").expect("Set the fixture path");
        let mut project = crate::project::load(&std::path::PathBuf::from(file)).unwrap();
        let Layer::Overlay { media, .. } = &mut project.layers[0] else {
            panic!("Expected a video source")
        };
        let video = media.video.as_mut().unwrap();
        video.verification =
            Some(Verification::read(&video.path, &AtomicBool::new(false)).unwrap());
        let before = project.clone();
        let shared = before.meta(1).attachment.unwrap();
        let seed = 1.5;
        let expected = crate::tracking::resolve(&before, &shared, seed).unwrap().1;

        let ctx = egui::Context::default();
        let scratch = tempfile::tempdir().unwrap();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(scratch.path().into()));
        app.project = project;
        app.motion_job = Some(Job::start_independent(&app.project, 1, seed).unwrap());
        let deadline = Instant::now() + Duration::from_secs(30);
        while app.motion_job.is_some() {
            app.poll_motion_analysis(&ctx);
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
        let binding = app.project.meta(1).attachment.unwrap();
        let track = app.project.tracking.get(&binding.track).expect(&app.status);
        assert!(
            track.object_anchor && track.id != shared.track,
            "{}",
            app.status
        );
        assert_eq!(
            app.project.tracking.get(&shared.track),
            before.tracking.get(&shared.track)
        );
        assert!(track.samples.iter().any(|sample| sample.time < seed));
        assert!(track.samples.iter().any(|sample| sample.time > seed));
        let actual = crate::tracking::resolve(&app.project, &binding, seed)
            .unwrap()
            .1;
        assert_eq!(actual.pose.center, expected.pose.center);
        assert!(app.history.undo(&mut app.project));
        assert_eq!(app.project, before);
    }

    #[test]
    #[ignore = "requires FFmpeg"]
    fn footage_worker_saves_reusable_motion_and_rejects_stale_publication() {
        use crate::project::Project;
        let (mut project, dir) = footage_fixture();
        let owner = project.meta(0).id;
        let id = project.tracking.tracks[0].id.clone();
        let original = project.tracking.tracks[0].clone();
        // Keep a generated manual-only project for native acceptance of the Analyze control.
        let fixture_path = std::env::temp_dir().join("openmapvideo-tracking-fixture.mkv");
        if let crate::project::Layer::Overlay { media, .. } = &project.layers[0] {
            std::fs::copy(&media.video.as_ref().unwrap().path, &fixture_path).unwrap();
        }
        let mut native_fixture = project.clone();
        native_fixture.duration = 1.0;
        native_fixture.auto_duration = false;
        if let crate::project::Layer::Overlay {
            media,
            opacity,
            end,
            ..
        } = &mut native_fixture.layers[0]
        {
            *end = 1.0;
            *opacity = 1.0;
            media.screen = true;
            media.width = 0.8;
            media.height = 0.8;
            media.fit = crate::media::Fit::Contain;
            media.video.as_mut().unwrap().path = fixture_path;
        }
        crate::project::save(
            &native_fixture,
            &std::env::temp_dir().join("openmapvideo-tracking-fixture.omv.json"),
        )
        .unwrap();
        let unpublished = project.clone();
        let mut job = Job::start(&project, owner, id, settings()).unwrap();
        let start = std::time::Instant::now();
        let completed = loop {
            if let Some(result) = job.poll() {
                break result.unwrap();
            }
            assert!(start.elapsed() < std::time::Duration::from_secs(30));
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        let mut stale = project.clone();
        stale.tracking.tracks[0].correct(0.2, crate::tracking::Pose::default());
        let before = stale.clone();
        assert!(!completed.apply(&mut stale));
        assert_eq!(stale, before);
        assert!(completed.apply(&mut project));
        assert_eq!(project.tracking.tracks[0].corrections, original.corrections);
        assert!(project.tracking.tracks[0].samples.len() >= 9);
        for sample in &project.tracking.tracks[0].samples {
            assert!(
                (sample.pose.center[0] - (0.4 + sample.time * 20.0 / 192.0)).abs() * 192.0 < 1.5
            );
        }
        let mut cancelled = Job::start(
            &unpublished,
            owner,
            unpublished.tracking.tracks[0].id.clone(),
            settings(),
        )
        .unwrap();
        cancelled.cancel();
        loop {
            if let Some(result) = cancelled.poll() {
                assert!(result.is_err());
                break;
            }
            assert!(start.elapsed() < std::time::Duration::from_secs(30));
            std::thread::sleep(std::time::Duration::from_millis(5));
        }

        assert!(project.tracking.tracks[0].analysis_fingerprint.is_some());
        let saved: Project =
            serde_json::from_str(&serde_json::to_string(&project).unwrap()).unwrap();
        assert_eq!(saved, project);
        let crate::project::Layer::Overlay { media, .. } = &project.layers[0] else {
            panic!()
        };
        use std::io::Write as _;
        std::fs::OpenOptions::new()
            .append(true)
            .open(&media.video.as_ref().unwrap().path)
            .unwrap()
            .write_all(b"changed")
            .unwrap();
        let mut stale_source = unpublished;
        let before = stale_source.clone();
        assert!(!completed.apply(&mut stale_source));
        assert_eq!(stale_source, before);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
