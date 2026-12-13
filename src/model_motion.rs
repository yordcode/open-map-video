//! Saved model property keys and spin sampled from absolute scene time.
use crate::{
    model3d::Layer,
    project::{Ease, Layer as ProjectLayer, Project},
};
use serde::{Deserialize, Serialize};
const MAX_KEYS: usize = 1024;
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Key {
    pub time: f32,
    pub value: f64,
    pub ease: Ease,
}
#[derive(Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Track {
    pub keys: Vec<Key>,
}
fn wrap(value: f64) -> f64 {
    (value + 180.).rem_euclid(360.) - 180.
}
impl Track {
    pub(crate) fn can_edit(&self, time: f32) -> bool {
        self.keys.len() < MAX_KEYS || self.keys.iter().any(|key| (key.time - time).abs() < 1e-5)
    }

    pub fn insert(&mut self, time: f32, value: f64, ease: Ease) -> bool {
        if !time.is_finite() || !value.is_finite() {
            return false;
        }
        let existing = self.keys.iter().any(|k| (k.time - time).abs() < 1e-5);
        if !existing && self.keys.len() >= MAX_KEYS {
            return false;
        }
        self.keys.retain(|k| (k.time - time).abs() >= 1e-5);
        self.keys.push(Key { time, value, ease });
        self.normalize();
        true
    }
    pub(crate) fn normalize(&mut self) {
        if self.keys.len() > MAX_KEYS {
            return;
        }
        self.keys
            .retain(|k| k.time.is_finite() && k.value.is_finite());
        self.keys.sort_by(|a, b| a.time.total_cmp(&b.time));
        self.keys.dedup_by(|a, b| (a.time - b.time).abs() < 1e-5);
    }
    pub fn sample(&self, time: f32, base: f64, angle: bool) -> f64 {
        if self.keys.is_empty() || !time.is_finite() {
            return base;
        }
        let first = self.keys[0];
        let last = *self.keys.last().unwrap();
        let value = if time <= first.time {
            first.value
        } else if time >= last.time {
            last.value
        } else {
            let right = self.keys.partition_point(|k| k.time <= time);
            let a = self.keys[right - 1];
            let b = self.keys[right];
            let k = crate::anim::ease(a.ease, (time - a.time) / (b.time - a.time)) as f64;
            if angle {
                let start = a.value.rem_euclid(360.);
                start + wrap(b.value.rem_euclid(360.) - start) * k
            } else {
                a.value + (b.value - a.value) * k
            }
        };
        if angle { value.rem_euclid(360.) } else { value }
    }
    pub(crate) fn edit(&mut self, time: f32, value: f64, base: &mut f64) -> bool {
        if !value.is_finite() {
            return false;
        }
        if self.keys.is_empty() {
            *base = value;
            true
        } else {
            let ease = self
                .keys
                .iter()
                .rev()
                .find(|k| k.time <= time)
                .map_or(Ease::Linear, |k| k.ease);
            self.insert(time, value, ease)
        }
    }
    pub(crate) fn valid(&self) -> bool {
        self.keys.len() <= MAX_KEYS
            && self
                .keys
                .iter()
                .all(|k| k.time.is_finite() && k.value.is_finite())
            && self.keys.windows(2).all(|w| w[1].time > w[0].time)
    }
}
#[derive(Clone, Copy, Default, Debug, PartialEq, Serialize, Deserialize)]
pub enum Axis {
    Pitch,
    #[default]
    Yaw,
    Roll,
}
impl Axis {
    fn index(self) -> usize {
        match self {
            Self::Pitch => 0,
            Self::Yaw => 1,
            Self::Roll => 2,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Spin {
    pub enabled: bool,
    pub axis: Axis,
    pub seconds: f32,
    pub reverse: bool,
}
impl Default for Spin {
    fn default() -> Self {
        Self {
            enabled: false,
            axis: Axis::Yaw,
            seconds: 10.,
            reverse: false,
        }
    }
}
impl Spin {
    fn angle(&self, time: f32, start: f32) -> f64 {
        if !self.enabled {
            return 0.;
        }
        let angle =
            (((time as f64 - start as f64).max(0.) / self.seconds as f64) * 360.).rem_euclid(360.);
        if self.reverse { -angle } else { angle }
    }
}
#[derive(Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Motion {
    pub longitude: Track,
    pub latitude: Track,
    pub elevation: Track,
    pub scale: Track,
    pub rotation: [Track; 3],
    pub brightness: Track,
    pub spin: Spin,
    #[serde(skip_serializing_if = "crate::model_playback::Playback::is_default")]
    pub playback: crate::model_playback::Playback,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<crate::motion_path::Path>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fireworks: Option<crate::model_fireworks::Settings>,
    #[serde(skip_serializing_if = "crate::model_surface_fx::Settings::is_default")]
    pub surface_effects: crate::model_surface_fx::Settings,
}
impl Motion {
    pub fn is_default(&self) -> bool {
        self.tracks().into_iter().all(|t| t.keys.is_empty())
            && self.spin == Spin::default()
            && self.path.is_none()
            && self.playback.is_default()
            && self.fireworks.is_none()
            && self.surface_effects.is_default()
    }
    fn tracks(&self) -> [&Track; 8] {
        [
            &self.longitude,
            &self.latitude,
            &self.elevation,
            &self.scale,
            &self.rotation[0],
            &self.rotation[1],
            &self.rotation[2],
            &self.brightness,
        ]
    }
    fn tracks_mut(&mut self) -> [&mut Track; 8] {
        let [x, y, z] = &mut self.rotation;
        [
            &mut self.longitude,
            &mut self.latitude,
            &mut self.elevation,
            &mut self.scale,
            x,
            y,
            z,
            &mut self.brightness,
        ]
    }
    pub fn normalize(&mut self) {
        self.playback.normalize();
        self.surface_effects.normalize();
        if let Some(fireworks) = &mut self.fireworks {
            fireworks.normalize();
        }
        for (index, track) in self.tracks_mut().into_iter().enumerate() {
            track.normalize();
            if track.keys.len() > MAX_KEYS {
                continue;
            }
            for key in &mut track.keys {
                key.value = match index {
                    0 => wrap(key.value),
                    1 => key.value.clamp(-85.0511, 85.0511),
                    2 => key.value.clamp(-100000., 100000.),
                    3 => key.value.clamp(0.0001, 1000000.),
                    7 => key.value.clamp(0., 4.),
                    _ => key.value.rem_euclid(360.),
                };
            }
        }
        if !self.spin.seconds.is_finite() {
            self.spin.seconds = 10.;
        }
        self.spin.seconds = self.spin.seconds.clamp(0.05, 600.);
    }
    pub fn shift(&mut self, delta: f32) {
        if let Some(path) = &mut self.path {
            path.shift(delta);
        }
        for track in self.tracks_mut() {
            for key in &mut track.keys {
                key.time += delta;
            }
        }
    }
    pub fn times(&self) -> Vec<f32> {
        let mut times = self
            .tracks()
            .into_iter()
            .flat_map(|t| t.keys.iter().map(|k| k.time))
            .filter(|t| t.is_finite())
            .collect::<Vec<_>>();
        if let Some(path) = &self.path {
            times.extend(path.progress.keys.iter().map(|k| k.time));
        }
        times.sort_by(f32::total_cmp);
        times.dedup_by(|a, b| (*a - *b).abs() < 1e-5);
        times
    }
    fn valid(&self) -> bool {
        self.spin.seconds.is_finite()
            && (0.05..=600.).contains(&self.spin.seconds)
            && self.tracks().into_iter().all(Track::valid)
            && self
                .latitude
                .keys
                .iter()
                .all(|k| (-85.0511..=85.0511).contains(&k.value))
            && self
                .elevation
                .keys
                .iter()
                .all(|k| (-100000.0..=100000.0).contains(&k.value))
            && self
                .scale
                .keys
                .iter()
                .all(|k| (0.0001..=1000000.).contains(&k.value))
            && self
                .brightness
                .keys
                .iter()
                .all(|k| (0.0..=4.0).contains(&k.value))
    }
    pub fn sample(&self, base: &Layer, time: f32, start: f32) -> Result<Layer, String> {
        if !self.valid() || !time.is_finite() {
            return Err("Invalid model motion or more than 1024 keys per property".into());
        }
        let mut pose = base.clone();
        if !self.longitude.keys.is_empty() {
            pose.anchor[0] = wrap(self.longitude.sample(time, base.anchor[0], true));
        }
        pose.anchor[1] = self.latitude.sample(time, base.anchor[1], false);
        pose.elevation = self.elevation.sample(time, base.elevation, false);
        pose.meters_per_unit = self.scale.sample(time, base.meters_per_unit, false);
        pose.brightness = self.brightness.sample(time, base.brightness as f64, false) as f32;
        for axis in 0..3 {
            pose.rotation[axis] =
                self.rotation[axis].sample(time, base.rotation[axis] as f64, true) as f32;
        }
        if self.spin.enabled {
            let axis = self.spin.axis.index();
            pose.rotation[axis] =
                (pose.rotation[axis] as f64 + self.spin.angle(time, start)).rem_euclid(360.) as f32;
        }
        if let Some(path) = &self.path {
            let (anchor, yaw) = path.sample(time)?;
            pose.anchor = anchor;
            if path.auto_rotate {
                pose.rotation[1] = (pose.rotation[1] + yaw).rem_euclid(360.);
            }
        }
        if !pose.valid() {
            return Err("Invalid animated model placement".into());
        }
        Ok(pose)
    }
}
pub fn evaluated(project: &Project, index: usize, time: f32) -> Result<Option<Layer>, String> {
    let Some(ProjectLayer::Model(model)) = project.layers.get(index) else {
        return Ok(None);
    };
    if project.hidden(index)
        || time < model.start
        || time > model.end
        || (time == model.end && model.end < project.duration)
    {
        return Ok(None);
    }
    if let Some(meta) = project.meta.get(index) {
        meta.model_motion
            .sample(
                model,
                time,
                meta.animation_span.map_or(model.start, |s| s[0]),
            )
            .map(Some)
    } else {
        if model.valid() {
            Ok(Some(model.clone()))
        } else {
            Err("Invalid model placement".into())
        }
    }
}

pub(crate) fn face_camera(
    project: &mut Project,
    index: usize,
    time: f32,
    view: &crate::geo::View,
    bearing: f32,
) -> Result<(), String> {
    if project.locked(index) {
        return Err("The model layer is locked.".into());
    }
    let pose = crate::model_follow::evaluated(project, index, time, view)?
        .ok_or("Move the playhead to a visible model frame.")?;
    let eye = view
        .local_model_eye(pose.anchor)
        .ok_or("The model is outside the visible map.")?
        - pose.placement().w_axis.truncate();
    // Model path heading and this action both use -Z as the upright forward axis.
    let desired = if eye.x.hypot(eye.z) <= 1e-5 {
        180. - f64::from(bearing)
    } else {
        (-eye.x).atan2(-eye.z).to_degrees()
    };
    let pitch = f64::from(pose.rotation[0]).to_radians().cos();
    if pitch.abs() < 1e-5 {
        return Err("Adjust the pitch so the model has a horizontal heading.".into());
    }
    let heading = f64::from(pose.rotation[1]) + if pitch < 0. { 180. } else { 0. };
    let delta = wrap(desired - heading);
    if delta.abs() < 1e-5 {
        return Ok(());
    }
    let mut motion = project.meta(index).model_motion;
    let ProjectLayer::Model(model) = &mut project.layers[index] else {
        unreachable!()
    };
    if !motion.turn_yaw(model, time, delta) {
        return Err("The yaw track has reached its key limit.".into());
    }
    project.meta_mut(index).model_motion = motion;
    Ok(())
}
pub fn move_anchor(project: &mut Project, index: usize, time: f32, delta: [f64; 2]) -> bool {
    if project.meta(index).model_motion.path.is_some()
        || project.locked(index)
        || !delta.iter().all(|v| v.is_finite())
    {
        return false;
    }
    let Ok(Some(pose)) = evaluated(project, index, time) else {
        return false;
    };
    let mut motion = project.meta(index).model_motion;
    let Some(ProjectLayer::Model(model)) = project.layers.get_mut(index) else {
        return false;
    };
    let longitude = wrap(pose.anchor[0] + wrap(delta[0]));
    let latitude = (pose.anchor[1] + delta[1]).clamp(-85.0511, 85.0511);
    if (motion.longitude.keys.len() >= MAX_KEYS
        && !motion
            .longitude
            .keys
            .iter()
            .any(|k| (k.time - time).abs() < 1e-5))
        || (motion.latitude.keys.len() >= MAX_KEYS
            && !motion
                .latitude
                .keys
                .iter()
                .any(|k| (k.time - time).abs() < 1e-5))
    {
        return false;
    }
    motion.longitude.edit(time, longitude, &mut model.anchor[0]);
    motion.latitude.edit(time, latitude, &mut model.anchor[1]);
    project.meta_mut(index).model_motion = motion;
    true
}
pub fn freeze_path(project: &mut Project, index: usize, time: f32) -> bool {
    if project.locked(index) || project.meta(index).model_motion.path.is_none() {
        return false;
    }
    let Ok(Some(pose)) = evaluated(project, index, time) else {
        return false;
    };
    let Some(ProjectLayer::Model(model)) = project.layers.get_mut(index) else {
        return false;
    };
    model.anchor = pose.anchor;
    model.rotation = pose.rotation;
    let motion = &mut project.meta_mut(index).model_motion;
    motion.path = None;
    motion.longitude = Track::default();
    motion.latitude = Track::default();
    motion.rotation = Default::default();
    motion.spin = Spin::default();
    true
}
pub(crate) fn property(
    ui: &mut egui::Ui,
    label: &str,
    base: &mut f64,
    track: &mut Track,
    time: f32,
    format: (std::ops::RangeInclusive<f64>, f64, bool),
    seek: &mut Option<f32>,
) {
    let (range, speed, angle) = format;
    ui.push_id(label, |ui| {
        let sample = track.sample(time, *base, angle);
        let mut value = if angle { wrap(sample) } else { sample };
        let current = track.keys.iter().position(|k| (k.time - time).abs() < 1e-5);
        let can_edit = track.keys.len() < MAX_KEYS || current.is_some();
        let mut ease = current.map_or(Ease::Linear, |i| track.keys[i].ease);
        ui.horizontal(|ui| {
            crate::theme::label_column(ui, label);
            if ui
                .add_enabled(
                    can_edit,
                    egui::DragValue::new(&mut value).range(range).speed(speed),
                )
                .changed()
            {
                if track.keys.is_empty() {
                    *base = value;
                } else {
                    track.insert(time, value, ease);
                }
            }
            if crate::inspector::advanced(ui) {
                let previous = track
                    .keys
                    .iter()
                    .rev()
                    .find(|k| k.time < time - 1e-5)
                    .map(|k| k.time);
                let next = track
                    .keys
                    .iter()
                    .find(|k| k.time > time + 1e-5)
                    .map(|k| k.time);
                match crate::theme::key_nav(
                    ui,
                    previous.is_some(),
                    current.is_some(),
                    can_edit,
                    next.is_some(),
                ) {
                    Some(-1) => *seek = previous,
                    Some(1) => *seek = next,
                    Some(_) => {
                        if let Some(index) = current {
                            track.keys.remove(index);
                            if track.keys.is_empty() {
                                *base = sample;
                            }
                        } else {
                            track.insert(time, sample, ease);
                        }
                    }
                    None => {}
                }
            }
        });
        if crate::inspector::advanced(ui) {
            if let Some(index) = track.keys.iter().position(|k| (k.time - time).abs() < 1e-5) {
                crate::inspector::ease_cards(ui, &mut ease);
                track.keys[index].ease = ease;
            }
        }
    });
}
impl Motion {
    fn turn_yaw(&mut self, model: &mut Layer, time: f32, delta: f64) -> bool {
        let track = &mut self.rotation[Axis::Yaw.index()];
        let mut base = f64::from(model.rotation[1]);
        let value = wrap(track.sample(time, base, true) + delta);
        if !time.is_finite() || !track.edit(time, value, &mut base) {
            return false;
        }
        model.rotation[1] = base as f32;
        true
    }

    pub fn controls(
        &mut self,
        ui: &mut egui::Ui,
        model: &mut Layer,
        time: f32,
        duration: f32,
        seek: &mut Option<f32>,
    ) {
        ui.weak("3D model");
        ui.label(&model.asset.name);
        crate::inspector::span(ui, &mut model.start, &mut model.end, duration);
        if self.tracks().iter().any(|t| t.keys.len() > MAX_KEYS) {
            ui.colored_label(
                egui::Color32::LIGHT_RED,
                "Model motion exceeds 1024 keys per property.",
            );
            if ui.button("Clear model keys").clicked() {
                for track in self.tracks_mut() {
                    track.keys.clear();
                }
            }
            return;
        }
        if let Some(path) = &mut self.path {
            path.controls(ui, time, seek);
        }
        if crate::inspector::advanced(ui) {
            crate::theme::section(ui, "Map placement");
            ui.add_enabled_ui(self.path.is_none(), |ui| {
                property(
                    ui,
                    "Longitude",
                    &mut model.anchor[0],
                    &mut self.longitude,
                    time,
                    (-180.0..=180.0, 0.0001, true),
                    seek,
                );
                property(
                    ui,
                    "Latitude",
                    &mut model.anchor[1],
                    &mut self.latitude,
                    time,
                    (-85.0511..=85.0511, 0.0001, false),
                    seek,
                );
            });
        }
        property(
            ui,
            "Elevation (m)",
            &mut model.elevation,
            &mut self.elevation,
            time,
            (-100000.0..=100000.0, 1., false),
            seek,
        );
        property(
            ui,
            "Metres per unit",
            &mut model.meters_per_unit,
            &mut self.scale,
            time,
            (0.0001..=1000000.0, 0.1, false),
            seek,
        );
        if crate::inspector::advanced(ui) {
            crate::theme::section(ui, "Rotation before spin");
            for (axis, label) in ["Pitch X", "Yaw Y", "Roll Z"].into_iter().enumerate() {
                let mut value = model.rotation[axis] as f64;
                property(
                    ui,
                    label,
                    &mut value,
                    &mut self.rotation[axis],
                    time,
                    (-36000.0..=36000.0, 1., true),
                    seek,
                );
                model.rotation[axis] = value as f32;
            }
        }
        let yaw = &self.rotation[Axis::Yaw.index()];
        let can_turn =
            yaw.keys.len() < MAX_KEYS || yaw.keys.iter().any(|key| (key.time - time).abs() < 1e-5);
        ui.horizontal(|ui| {
            for (label, delta) in [("Turn left 90°", 90.), ("Turn right 90°", -90.)] {
                if ui.add_enabled(can_turn, egui::Button::new(label)).clicked() {
                    self.turn_yaw(model, time, delta);
                }
            }
        });
        let mut brightness = model.brightness as f64;
        property(
            ui,
            "Brightness",
            &mut brightness,
            &mut self.brightness,
            time,
            (0.0..=4.0, 0.01, false),
            seek,
        );
        model.brightness = brightness as f32;
        crate::inspector::card_grid(ui, &mut self.spin.enabled, &[(false, "Off"), (true, "Spin")], |p, r, _, k, t, g, b| crate::inspector::circle_demo(p, r, k, t, g, b));
        ui.add_enabled_ui(self.spin.enabled, |ui| {
            ui.horizontal(|ui| {
                for (axis, label) in [
                    (Axis::Pitch, "Pitch X"),
                    (Axis::Yaw, "Yaw Y"),
                    (Axis::Roll, "Roll Z"),
                ] {
                    ui.selectable_value(&mut self.spin.axis, axis, label);
                }
            });
            ui.add(
                egui::DragValue::new(&mut self.spin.seconds)
                    .range(0.05..=600.0)
                    .speed(0.1)
                    .suffix(" s per turn"),
            );
            ui.checkbox(&mut self.spin.reverse, "Reverse spin");
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn project() -> Project {
        let mut project = Project {
            layers: vec![ProjectLayer::Model(crate::model3d::fixture())],
            ..Default::default()
        };
        project.ensure_ids();
        project
    }
    fn pose(project: &Project, index: usize, time: f32) -> ([f64; 2], f64, f64, [f32; 3], f32) {
        let p = evaluated(project, index, time).unwrap().unwrap();
        (
            p.anchor,
            p.elevation,
            p.meters_per_unit,
            p.rotation,
            p.brightness,
        )
    }

    #[test]
    fn quarter_turns_preserve_yaw_keys_and_face_camera_accounts_for_path_and_spin() {
        let mut project = project();
        let mut motion = project.meta(0).model_motion;
        let ProjectLayer::Model(base) = &mut project.layers[0] else {
            panic!()
        };
        assert!(motion.turn_yaw(base, 1., 90.));
        assert_eq!(base.rotation[1], 90.);
        motion.rotation[1].insert(0., 10., Ease::InOut);
        motion.rotation[1].insert(3., 10., Ease::Out);
        assert!(motion.turn_yaw(base, 1., -90.));
        assert_eq!(base.rotation[1], 90.);
        assert_eq!(
            motion.rotation[1].keys[1],
            Key {
                time: 1.,
                value: -80.,
                ease: Ease::InOut
            }
        );
        let mut path =
            crate::motion_path::Path::new(vec![[-0.002, 0.], [0.002, 0.]], 0., 4.).unwrap();
        path.auto_rotate = true;
        motion.path = Some(path);
        motion.spin.enabled = true;
        motion.spin.seconds = 6.;
        project.meta_mut(0).model_motion = motion;
        let camera = crate::project::Camera {
            center: [0.0004, 0.0001],
            zoom: 17.,
            bearing: 65.,
            pitch: 38.,
        };
        let view = crate::geo::View::new(&camera, [800., 600.], false);
        face_camera(&mut project, 0, 1., &view, camera.bearing).unwrap();
        let faced = evaluated(&project, 0, 1.).unwrap().unwrap();
        let eye = view.local_model_eye(faced.anchor).unwrap();
        let toward = glam::DVec2::new(eye.x, eye.z).normalize();
        let forward = faced.placement().transform_vector3(-glam::DVec3::Z);
        assert!(toward.dot(glam::DVec2::new(forward.x, forward.z).normalize()) > 0.999999);
        assert_eq!(
            project.meta(0).model_motion.rotation[1].keys[1].ease,
            Ease::InOut
        );
        assert_eq!(project.meta(0).model_motion.rotation[1].keys[2].value, 10.);
        project.meta_mut(0).locked = true;
        let before = project.clone();
        assert!(face_camera(&mut project, 0, 2., &view, camera.bearing).is_err());
        assert_eq!(project, before);
    }
    #[test]
    fn saved_path_controls_pose_clocks_and_static_conversion() {
        let mut p = project();
        let mut path =
            crate::motion_path::Path::new(vec![[179., 0.], [-179., 0.], [-179., 1.]], 0., 4.)
                .unwrap();
        path.auto_rotate = true;
        p.meta[0].model_motion.path = Some(path);
        let a = evaluated(&p, 0, 1.).unwrap().unwrap();
        assert!(a.anchor[0] > 179. || a.anchor[0] < -179.);
        assert!((a.rotation[1] - 270.).abs() < 1e-3);
        let mut split = p.clone();
        assert!(crate::timeline::split_layer(&mut split, 0, 2.));
        assert_eq!(pose(&p, 0, 3.), pose(&split, 1, 3.));
        let mut trim = p.clone();
        assert!(crate::timeline::trim_before(&mut trim, 1.));
        assert_eq!(pose(&p, 0, 3.), pose(&trim, 0, 2.));
        let mut duplicate = p.clone();
        crate::timeline::duplicate(&mut duplicate, crate::timeline::Selection::Layer(0));
        assert_eq!(pose(&p, 0, 1.), pose(&duplicate, 1, 1.5));
        let before = p.clone();
        assert!(!move_anchor(&mut p, 0, 1., [1., 0.]));
        assert_eq!(p, before);
        let expected = evaluated(&p, 0, 1.).unwrap().unwrap();
        let mut history = crate::timeline::History::default();
        history.commit(p.clone());
        assert!(freeze_path(&mut p, 0, 1.));
        let got = evaluated(&p, 0, 2.).unwrap().unwrap();
        assert_eq!(got.anchor, expected.anchor);
        assert_eq!(got.rotation, expected.rotation);
        assert!(p.meta[0].model_motion.path.is_none());
        assert!(history.undo(&mut p));
        assert_eq!(p, before);
        p.meta[0].locked = true;
        assert!(!freeze_path(&mut p, 0, 1.));
    }
    #[test]
    fn property_key_buttons_preserve_value_and_disabled_controls_are_read_only() {
        fn diamond(shape: &egui::Shape) -> Option<egui::Pos2> {
            match shape {
                egui::Shape::Text(t) if t.galley.job.text == crate::theme::icon::DIAMOND => {
                    Some(t.pos + egui::vec2(4., 5.))
                }
                egui::Shape::Vec(shapes) => shapes.iter().find_map(diamond),
                _ => None,
            }
        }
        let ctx = egui::Context::default();
        crate::inspector::enable_advanced_for_test(&ctx);
        let mut track = Track::default();
        let mut base = 7.;
        let render = |events, enabled, track: &mut Track, base: &mut f64| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(500., 150.),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    ui.add_enabled_ui(enabled, |ui| {
                        property(
                            ui,
                            "Elevation",
                            base,
                            track,
                            1.,
                            (-1000.0..=1000.0, 1., false),
                            &mut None,
                        )
                    });
                },
            );
            output.textures_delta.clear();
            output
                .shapes
                .iter()
                .find_map(|s| diamond(&s.shape))
                .expect("key button rendered")
        };
        let click = |point, pressed| egui::Event::PointerButton {
            pos: point,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        let point = render(vec![], true, &mut track, &mut base);
        render(
            vec![egui::Event::PointerMoved(point), click(point, true)],
            true,
            &mut track,
            &mut base,
        );
        render(vec![click(point, false)], true, &mut track, &mut base);
        assert_eq!(track.keys.len(), 1);
        assert_eq!(track.keys[0].value, 7.);
        track.keys[0].value = 19.;
        let point = render(vec![], false, &mut track, &mut base);
        render(
            vec![egui::Event::PointerMoved(point), click(point, true)],
            false,
            &mut track,
            &mut base,
        );
        render(vec![click(point, false)], false, &mut track, &mut base);
        assert_eq!(track.keys.len(), 1);
        assert_eq!(base, 7.);
        let point = render(vec![], true, &mut track, &mut base);
        render(
            vec![egui::Event::PointerMoved(point), click(point, true)],
            true,
            &mut track,
            &mut base,
        );
        render(vec![click(point, false)], true, &mut track, &mut base);
        assert!(track.keys.is_empty());
        assert_eq!(base, 19.);
    }
    #[test]
    fn double_precision_tracks_hold_ease_and_wrap_angles() {
        let mut track = Track::default();
        let start = 12.123456789012;
        let end = start + 2e-9;
        assert!(track.insert(0., start, Ease::Linear));
        assert!(track.insert(2., end, Ease::Linear));
        assert!((track.sample(1., 0., false) - (start + 1e-9)).abs() < 1e-13);
        assert_eq!(track.sample(-1., 0., false), start);
        assert_eq!(track.sample(4., 0., false), end);
        track.keys[0].ease = Ease::Out;
        let expected = start + (end - start) * crate::anim::ease(Ease::Out, 0.5) as f64;
        assert!((track.sample(1., 0., false) - expected).abs() < 1e-13);
        let mut angle = Track::default();
        angle.insert(0., 350., Ease::Linear);
        angle.insert(2., 10., Ease::Linear);
        assert!(angle.sample(1., 0., true).abs() < 1e-10);
        let mut base = 1.;
        assert!(track.edit(1., start + 4e-9, &mut base));
        assert_eq!(base, 1.);
        assert_eq!(track.keys.len(), 3);
        assert!((track.sample(1., 0., false) - (start + 4e-9)).abs() < 1e-13);
    }
    #[test]
    fn model_split_trim_duplicate_move_reload_and_undo_keep_motion_clocks() {
        let mut original = project();
        let ProjectLayer::Model(model) = &mut original.layers[0] else {
            panic!()
        };
        model.start = 1.;
        model.end = 9.;
        let motion = &mut original.meta[0].model_motion;
        motion.spin.enabled = true;
        motion.spin.seconds = 8.;
        motion.elevation.insert(1., 10., Ease::Linear);
        motion.elevation.insert(9., 90., Ease::Linear);
        motion.rotation[1].insert(1., 350., Ease::Linear);
        motion.rotation[1].insert(9., 10., Ease::Linear);
        let mut split = original.clone();
        assert!(crate::timeline::split_layer(&mut split, 0, 4.));
        assert_eq!(pose(&original, 0, 3.), pose(&split, 0, 3.));
        assert_eq!(pose(&original, 0, 5.), pose(&split, 1, 5.));
        assert!(evaluated(&split, 0, 4.).unwrap().is_none());
        assert_eq!(pose(&original, 0, 4.), pose(&split, 1, 4.));
        let mut trimmed = original.clone();
        assert!(crate::timeline::trim_before(&mut trimmed, 3.));
        assert_eq!(pose(&original, 0, 5.), pose(&trimmed, 0, 2.));
        assert_eq!(trimmed.meta[0].animation_span, Some([-2., 6.]));
        let mut duplicate = original.clone();
        crate::timeline::duplicate(&mut duplicate, crate::timeline::Selection::Layer(0));
        assert_eq!(pose(&original, 0, 3.), pose(&duplicate, 1, 3.5));
        let before = duplicate.clone();
        let mut history = crate::timeline::History::default();
        crate::timeline::set_span(&mut duplicate.layers[1], 2.5, 10.5);
        duplicate.meta[1].shift_time(1.);
        assert_eq!(pose(&original, 0, 3.), pose(&duplicate, 1, 4.5));
        history.commit(before.clone());
        assert!(history.undo(&mut duplicate));
        assert_eq!(duplicate, before);
        assert!(history.redo(&mut duplicate));
        let decoded: Project =
            serde_json::from_str(&serde_json::to_string(&trimmed).unwrap()).unwrap();
        assert_eq!(trimmed, decoded);
        assert_eq!(pose(&trimmed, 0, 2.), pose(&decoded, 0, 2.));
    }
    #[test]
    fn spin_axes_direction_and_legacy_metadata_have_identity_defaults() {
        let mut project = project();
        let base = pose(&project, 0, 1.);
        assert!(project.meta[0].model_motion.is_default());
        let json = serde_json::to_value(&project).unwrap();
        assert!(json["meta"][0].get("model_motion").is_none());
        let decoded: Project = serde_json::from_value(json).unwrap();
        assert_eq!(base, pose(&decoded, 0, 1.));
        for axis in [Axis::Pitch, Axis::Yaw, Axis::Roll] {
            let spin = &mut project.meta[0].model_motion.spin;
            spin.enabled = true;
            spin.axis = axis;
            spin.seconds = 4.;
            spin.reverse = false;
            let a = evaluated(&project, 0, 1.).unwrap().unwrap();
            assert_eq!(a.rotation[axis.index()], 90.);
            project.meta[0].model_motion.spin.reverse = true;
            assert_eq!(
                evaluated(&project, 0, 1.).unwrap().unwrap().rotation[axis.index()],
                270.
            );
            project.meta[0].model_motion = Motion::default();
        }
    }
    #[test]
    fn keyed_drag_edits_current_placement_and_obeys_locks_and_limits() {
        let mut project = project();
        for time in [0., 4.] {
            project.meta[0]
                .model_motion
                .longitude
                .insert(time, 0.002, Ease::Linear);
            project.meta[0]
                .model_motion
                .latitude
                .insert(time, 0.001, Ease::Linear);
        }
        let before = project.clone();
        assert!(move_anchor(&mut project, 0, 2., [0.0005, -0.00025]));
        let current = evaluated(&project, 0, 2.).unwrap().unwrap();
        assert!((current.anchor[0] - 0.0025).abs() < 1e-12);
        assert!((current.anchor[1] - 0.00075).abs() < 1e-12);
        assert_eq!(pose(&project, 0, 0.), pose(&before, 0, 0.));
        let ProjectLayer::Model(base) = &project.layers[0] else {
            panic!()
        };
        assert_eq!(base.anchor, [0., 0.]);
        project.meta[0].locked = true;
        let locked = project.clone();
        assert!(!move_anchor(&mut project, 0, 2., [1., 1.]));
        assert_eq!(project, locked);
        let mut track = Track::default();
        for index in 0..MAX_KEYS {
            assert!(track.insert(index as f32, 0., Ease::Linear));
        }
        assert!(!track.insert(2000., 0., Ease::Linear));
        assert!(track.insert(0., 1., Ease::Linear));
        track.keys.push(Key {
            time: 2000.,
            value: 0.,
            ease: Ease::Linear,
        });
        project.meta[0].model_motion.longitude = track;
        project.meta[0].model_motion.normalize();
        assert_eq!(
            project.meta[0].model_motion.longitude.keys.len(),
            MAX_KEYS + 1
        );
        assert!(evaluated(&project, 0, 1.).is_err());
    }
}
