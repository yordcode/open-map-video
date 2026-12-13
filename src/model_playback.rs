//! Saved model animation clocks and bounded asynchronous clip metadata.
use openmapvideo_model3d::{model_asset::Asset, model_canvas::AnimationRequest};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Weak};
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Playback {
    pub clip: usize,
    pub playing: bool,
    pub speed: f32,
    pub repeat: bool,
    pub offset: f32,
}
impl Default for Playback {
    fn default() -> Self {
        Self {
            clip: 0,
            playing: true,
            speed: 1.,
            repeat: true,
            offset: 0.,
        }
    }
}
impl Playback {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
    pub fn normalize(&mut self) {
        if !self.speed.is_finite() {
            self.speed = 1.;
        }
        self.speed = self.speed.clamp(0.01, 100.);
        if !self.offset.is_finite() {
            self.offset = 0.;
        }
        self.offset = self.offset.clamp(0., 86400.);
    }
    pub fn request(
        self,
        time: f32,
        origin: f32,
        duration: f32,
    ) -> Result<AnimationRequest, String> {
        if !time.is_finite()
            || !origin.is_finite()
            || !self.speed.is_finite()
            || !(0.01..=100.).contains(&self.speed)
            || !self.offset.is_finite()
            || !(0.0..=86400.).contains(&self.offset)
            || !duration.is_finite()
            || !(0.0..=86400.).contains(&duration)
        {
            return Err("Invalid embedded animation playback settings".into());
        }
        let elapsed = if self.playing {
            ((time as f64 - origin as f64).max(0.)) * self.speed as f64
        } else {
            0.
        };
        let t = self.offset as f64 + elapsed;
        let time = if duration == 0. {
            0.
        } else if self.playing && self.repeat {
            t.rem_euclid(duration as f64)
        } else {
            t.min(duration as f64)
        };
        Ok(AnimationRequest {
            clip: self.clip,
            time,
        })
    }
    pub fn controls(&mut self, ui: &mut egui::Ui, info: &InfoState) {
        if matches!(info, InfoState::Ready(clips) if clips.is_empty()) {
            return;
        }
        crate::theme::section(ui, "Embedded animation");
        match info {
            InfoState::Loading => {
                ui.weak("Reading animation clips…");
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(80));
            }
            InfoState::Error(_) => {
                ui.weak("Clip details are unavailable.");
            }
            InfoState::Ready(clips) => {
                let label = clips
                    .get(self.clip)
                    .map(|clip| clip.name.clone())
                    .unwrap_or_else(|| format!("Missing clip {}", self.clip.saturating_add(1)));
                egui::ComboBox::from_id_salt("embedded-clip")
                    .selected_text(label)
                    .show_ui(ui, |ui| {
                        for (index, clip) in clips.iter().enumerate() {
                            ui.selectable_value(
                                &mut self.clip,
                                index,
                                format!("{}: {} ({:.2}s)", index + 1, clip.name, clip.duration),
                            );
                        }
                    });
            }
        }
        ui.checkbox(&mut self.playing, "Play embedded animation");
        ui.add(
            egui::DragValue::new(&mut self.speed)
                .range(0.01..=100.0)
                .clamp_existing_to_range(false)
                .speed(0.05)
                .suffix("× speed"),
        );
        ui.add_enabled_ui(self.playing, |ui| {
            ui.checkbox(&mut self.repeat, "Repeat embedded animation");
        });
        ui.add(
            egui::DragValue::new(&mut self.offset)
                .range(0.0..=86400.0)
                .clamp_existing_to_range(false)
                .speed(0.1)
                .suffix(" s source offset"),
        );
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct ClipInfo {
    pub name: String,
    pub duration: f32,
}
pub fn clip_info(clips: &[openmapvideo_model3d::model_animation::Clip]) -> Vec<ClipInfo> {
    clips
        .iter()
        .enumerate()
        .map(|(index, clip)| ClipInfo {
            name: if clip.name.trim().is_empty() {
                format!("Animation {}", index + 1)
            } else {
                clip.name.chars().take(256).collect()
            },
            duration: clip.duration,
        })
        .collect()
}
#[derive(Clone, Debug)]
pub enum InfoState {
    Loading,
    Ready(Vec<ClipInfo>),
    Error(String),
}
#[derive(Clone)]
struct Key {
    digest: String,
    source: Weak<String>,
}
impl Key {
    fn new(asset: &Asset) -> Self {
        Self {
            digest: asset.digest.clone(),
            source: Arc::downgrade(&asset.glb),
        }
    }
    fn matches(&self, asset: &Asset) -> bool {
        self.digest == asset.digest && Weak::ptr_eq(&self.source, &Arc::downgrade(&asset.glb))
    }
}
struct InfoJob {
    key: Key,
    result: std::sync::mpsc::Receiver<Result<Vec<ClipInfo>, String>>,
}
#[derive(Default)]
pub struct InfoCache {
    entries: std::collections::VecDeque<(Key, Result<Vec<ClipInfo>, String>)>,
    job: Option<InfoJob>,
}
impl InfoCache {
    pub fn lookup(&mut self, asset: &Asset) -> InfoState {
        let ready = self
            .job
            .as_ref()
            .and_then(|job| match job.result.try_recv() {
                Ok(value) => Some(value),
                Err(std::sync::mpsc::TryRecvError::Empty) => None,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    Some(Err("Model clip reader stopped".into()))
                }
            });
        if let Some(value) = ready {
            let key = self.job.take().unwrap().key;
            self.store(key, value);
        }
        if let Some((_, result)) = self.entries.iter().find(|(key, _)| key.matches(asset)) {
            return match result {
                Ok(clips) => InfoState::Ready(clips.clone()),
                Err(error) => InfoState::Error(error.clone()),
            };
        }
        if self.job.is_none() {
            let key = Key::new(asset);
            let copy = asset.clone();
            let (tx, result) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let value = std::panic::catch_unwind(|| {
                    copy.load_animated().map(|model| {
                        model
                            .animations
                            .as_ref()
                            .map_or_else(Vec::new, |animation| clip_info(animation.clips()))
                    })
                })
                .unwrap_or_else(|_| Err(anyhow::anyhow!("Model clip reader failed")))
                .map_err(|error| format!("{error:#}"));
                let _ = tx.send(value);
            });
            self.job = Some(InfoJob { key, result });
        }
        InfoState::Loading
    }
    pub fn seed(&mut self, asset: &Asset, value: Result<Vec<ClipInfo>, String>) {
        self.store(Key::new(asset), value);
    }
    fn store(&mut self, key: Key, value: Result<Vec<ClipInfo>, String>) {
        self.entries.retain(|(entry, _)| {
            entry.source.strong_count() > 0
                && !(entry.digest == key.digest && Weak::ptr_eq(&entry.source, &key.source))
        });
        if self.entries.len() >= 8 {
            self.entries.pop_front();
        }
        self.entries.push_back((key, value));
    }
    pub fn retry(&mut self, asset: &Asset) {
        self.entries.retain(|(key, _)| !key.matches(asset));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn await_info(cache: &mut InfoCache, asset: &Asset) -> InfoState {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        loop {
            let info = cache.lookup(asset);
            if !matches!(info, InfoState::Loading) {
                return info;
            }
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
    #[test]
    fn completed_metadata_replaces_an_existing_result_for_the_same_source() {
        let asset = crate::model3d::fixture_embedded(None).asset;
        let mut cache = InfoCache::default();
        cache.seed(&asset, Err("Old result".into()));
        let (tx, result) = std::sync::mpsc::channel();
        cache.job = Some(InfoJob {
            key: Key::new(&asset),
            result,
        });
        tx.send(Ok(vec![ClipInfo {
            name: "Travel".into(),
            duration: 2.,
        }]))
        .unwrap();
        assert!(matches!(cache.lookup(&asset), InfoState::Ready(_)));
        assert_eq!(cache.entries.len(), 1);
    }
    #[test]
    fn metadata_worker_rejects_stale_bytes_and_keeps_only_weak_sources() {
        use base64::Engine as _;
        let asset = crate::model3d::fixture_embedded(None).asset;
        let weak = Arc::downgrade(&asset.glb);
        let mut cache = InfoCache::default();
        assert!(matches!(cache.lookup(&asset), InfoState::Loading));
        let InfoState::Ready(clips) = await_info(&mut cache, &asset) else {
            panic!()
        };
        assert_eq!(
            clips.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(),
            ["Travel", "Lift"]
        );
        let mut changed = asset.clone();
        let mut bytes = base64::engine::general_purpose::STANDARD
            .decode(&*changed.glb)
            .unwrap();
        *bytes.last_mut().unwrap() ^= 1;
        changed.glb = base64::engine::general_purpose::STANDARD
            .encode(bytes)
            .into();
        assert!(matches!(cache.lookup(&changed), InfoState::Loading));
        let InfoState::Error(error) = await_info(&mut cache, &changed) else {
            panic!()
        };
        assert!(error.contains("digest"));
        cache.retry(&changed);
        assert!(matches!(cache.lookup(&changed), InfoState::Loading));
        let _ = await_info(&mut cache, &changed);
        drop(asset);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(1);
        while weak.strong_count() > 0 && std::time::Instant::now() < deadline {
            std::thread::yield_now();
        }
        assert_eq!(weak.strong_count(), 0);
    }
    #[test]
    fn animated_import_worker_keeps_portable_clips_and_checks_digest() {
        use base64::Engine as _;
        let layer = crate::model3d::fixture_embedded(None);
        let path =
            std::env::temp_dir().join(format!("omv-worker-animation-{}.glb", std::process::id()));
        std::fs::write(
            &path,
            base64::engine::general_purpose::STANDARD
                .decode(&*layer.asset.glb)
                .unwrap(),
        )
        .unwrap();
        let mut job = crate::model3d::ImportJob::start(path.clone());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        let (asset, model) = loop {
            if let Some(result) = job.poll() {
                break result.unwrap();
            }
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        std::fs::remove_file(path).unwrap();
        assert_eq!(model.animations.as_ref().unwrap().clips().len(), 2);
        assert!(asset.load().is_err());
        assert_eq!(
            model.animated_pose(0, 1.).unwrap(),
            asset.load_animated().unwrap().animated_pose(0, 1.).unwrap()
        );
        let mut wrong = asset;
        wrong.digest = "0".repeat(64);
        assert!(wrong.load_animated().is_err());
    }
    #[test]
    fn playback_controls_do_not_edit_loading_empty_error_or_missing_clip_states() {
        let ctx = egui::Context::default();
        let mut playback = Playback {
            clip: 99,
            speed: 200.,
            offset: 90000.,
            ..Default::default()
        };
        for info in [
            InfoState::Loading,
            InfoState::Ready(Vec::new()),
            InfoState::Error("Test failure".into()),
            InfoState::Ready(vec![ClipInfo {
                name: "Travel".into(),
                duration: 2.,
            }]),
        ] {
            let before = playback;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(440., 1400.),
                    )),
                    ..Default::default()
                },
                |ui| playback.controls(ui, &info),
            );
            output.textures_delta.clear();
            assert_eq!(playback, before);
        }
    }
    #[test]
    fn playback_clocks_hold_loop_offset_speed_and_validate_defaults() {
        let mut p = Playback::default();
        assert_eq!(p.request(5., 3., 2.).unwrap().time, 0.);
        p.repeat = false;
        assert_eq!(p.request(5., 3., 2.).unwrap().time, 2.);
        p.speed = 2.;
        p.offset = 0.25;
        assert_eq!(p.request(3.5, 3., 2.).unwrap().time, 1.25);
        p.playing = false;
        assert_eq!(p.request(99., 3., 2.).unwrap().time, 0.25);
        p.offset = 2.;
        p.repeat = true;
        assert_eq!(p.request(99., 3., 2.).unwrap().time, 2.);
        p.offset = 0.25;
        p.repeat = true;
        p.playing = true;
        assert_eq!(p.request(4.5, 3., 2.).unwrap().time, 1.25);
        assert_eq!(p.request(4., 3., 0.).unwrap().time, 0.);
        p.speed = f32::NAN;
        assert!(p.request(1., 0., 2.).is_err());
        p.normalize();
        assert_eq!(p.speed, 1.);
        let legacy: crate::project::LayerMeta = serde_json::from_str("{}").unwrap();
        assert_eq!(legacy.model_motion.playback, Playback::default());
        assert!(legacy.model_motion.is_default());
    }
    #[test]
    fn split_trim_duplicate_and_reload_preserve_embedded_clock() {
        let mut project = crate::project::Project {
            layers: vec![crate::project::Layer::Model(crate::model3d::fixture())],
            ..Default::default()
        };
        project.ensure_ids();
        project.meta[0].model_motion.playback.speed = 1.5;
        project.meta[0].model_motion.playback.offset = 0.2;
        let original = project.clone();
        let request = |p: &crate::project::Project, i, t| {
            let crate::project::Layer::Model(model) = &p.layers[i] else {
                panic!()
            };
            let meta = p.meta(i);
            meta.model_motion
                .playback
                .request(t, meta.animation_span.map_or(model.start, |s| s[0]), 2.)
                .unwrap()
        };
        assert!(crate::timeline::split_layer(&mut project, 0, 1.));
        assert_eq!(request(&original, 0, 2.), request(&project, 1, 2.));
        let mut trimmed = original.clone();
        assert!(crate::timeline::trim_before(&mut trimmed, 1.));
        assert_eq!(request(&original, 0, 2.), request(&trimmed, 0, 1.));
        let mut duplicate = original.clone();
        crate::timeline::duplicate(&mut duplicate, crate::timeline::Selection::Layer(0));
        assert_eq!(request(&original, 0, 2.), request(&duplicate, 1, 2.5));
        let loaded: crate::project::Project =
            serde_json::from_str(&serde_json::to_string(&trimmed).unwrap()).unwrap();
        assert_eq!(request(&trimmed, 0, 1.), request(&loaded, 0, 1.));
    }
}
