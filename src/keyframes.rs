//! Scalar property animation evaluated from absolute scene time.
use crate::project::{Ease, Layer};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Keyframe {
    pub time: f32,
    pub value: f32,
    pub ease: Ease,
}

#[derive(Clone, Default, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct ScalarTrack {
    pub keys: Vec<Keyframe>,
}

impl ScalarTrack {
    fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    pub fn insert(&mut self, key: Keyframe) {
        if !key.time.is_finite() || !key.value.is_finite() {
            return;
        }
        self.keys.retain(|k| (k.time - key.time).abs() > 1e-5);
        self.keys.push(key);
        self.normalize();
    }
    fn pair(&self, time: f32) -> Option<(Keyframe, Keyframe, f32)> {
        let first = *self.keys.first()?;
        let last = *self.keys.last()?;
        if time <= first.time {
            return Some((first, first, 0.0));
        }
        if time >= last.time {
            return Some((last, last, 0.0));
        }
        let right = self.keys.partition_point(|key| key.time <= time);
        let (a, b) = (self.keys[right - 1], self.keys[right]);
        Some((
            a,
            b,
            crate::anim::ease(a.ease, (time - a.time) / (b.time - a.time)),
        ))
    }
    pub fn sample(&self, time: f32, fallback: f32) -> f32 {
        if !time.is_finite() {
            return fallback;
        }
        self.pair(time)
            .map_or(fallback, |(a, b, k)| a.value + (b.value - a.value) * k)
    }
    pub fn sample_angle(&self, time: f32, fallback: f32) -> f32 {
        if !time.is_finite() {
            return fallback;
        }
        self.pair(time).map_or(fallback, |(a, b, k)| {
            (a.value + ((b.value - a.value + 180.0).rem_euclid(360.0) - 180.0) * k)
                .rem_euclid(360.0)
        })
    }
    pub fn normalize(&mut self) {
        self.keys
            .retain(|k| k.time.is_finite() && k.value.is_finite());
        self.keys.sort_by(|a, b| a.time.total_cmp(&b.time));
        self.keys.dedup_by(|a, b| (a.time - b.time).abs() < 1e-5);
    }
    pub fn edit(&mut self, time: f32, value: f32, base: &mut f32) {
        if self.keys.is_empty() {
            *base = value;
        } else {
            let ease = self
                .keys
                .iter()
                .rev()
                .find(|key| key.time <= time)
                .map_or(Ease::Linear, |key| key.ease);
            self.insert(Keyframe { time, value, ease });
        }
    }
    pub fn shift(&mut self, delta: f32) {
        for key in &mut self.keys {
            key.time += delta;
        }
    }
}

pub(crate) const CALLOUT_SIZE: [f32; 2] = [10., 160.];
pub(crate) const CALLOUT_OFFSET: [f32; 2] = [-2400., 2400.];
pub(crate) const TITLE_SIZE: [f32; 2] = [10., 320.];
pub(crate) const CHART_SCALE: [f32; 2] = [0.1, 4.0];
pub(crate) const MARKER_SIZE: [f32; 2] = [12., 120.];
pub(crate) const ROUTE_WIDTH: [f32; 2] = [1., 24.];
pub(crate) const ARROW_WIDTH: [f32; 2] = [1., 20.];
pub(crate) const REGION_BORDER_WIDTH: [f32; 2] = [0., 12.];

fn transform_limits(layer: &Layer) -> ([f32; 2], [f32; 2]) {
    match layer {
        Layer::Callout { .. } => (CALLOUT_SIZE, CALLOUT_OFFSET),
        Layer::Title { .. } => (TITLE_SIZE, [0., 1.]),
        Layer::Chart { .. } => (CHART_SCALE, [0., 1.]),
        Layer::Marker { .. } => (MARKER_SIZE, [0., 1.]),
        Layer::Route { .. } => (ROUTE_WIDTH, [0., 1.]),
        Layer::Arrow { .. } => (ARROW_WIDTH, [0., 1.]),
        Layer::Region(_) => (REGION_BORDER_WIDTH, [0., 1.]),
        _ => ([12., 300.], [0., 1.]),
    }
}

#[derive(Clone, Default, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct TransformTracks {
    pub size: ScalarTrack,
    pub x: ScalarTrack,
    pub y: ScalarTrack,
    pub rotation: ScalarTrack,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub opacity_base: Option<f32>,
    #[serde(skip_serializing_if = "ScalarTrack::is_empty")]
    pub opacity: ScalarTrack,
    /// card templates: width as a multiple of their natural width (none = 1); see `templates::stretch_x`
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stretch: Option<f32>,
}
impl TransformTracks {
    pub fn normalize(&mut self, layer: &Layer) {
        let (size, position) = transform_limits(layer);
        self.normalize_ranges(size, position);
    }

    pub(crate) fn normalize_ranges(&mut self, size: [f32; 2], position: [f32; 2]) {
        for (track, [min, max]) in [
            (&mut self.size, size),
            (&mut self.x, position),
            (&mut self.y, position),
        ] {
            track.normalize();
            for key in &mut track.keys {
                key.value = key.value.clamp(min, max);
            }
        }
        self.rotation.normalize();
        self.opacity_base = self
            .opacity_base
            .filter(|value| value.is_finite())
            .map(|value| value.clamp(0.0, 1.0))
            .filter(|value| *value != 1.0);
        self.opacity.normalize();
        for key in &mut self.opacity.keys {
            key.value = key.value.clamp(0.0, 1.0);
        }
    }

    pub(crate) fn opacity_at(&self, time: f32) -> f32 {
        self.opacity
            .sample(time, self.opacity_base.unwrap_or(1.0))
            .clamp(0.0, 1.0)
    }

    pub(crate) fn region_border_width_at(&self, time: f32, base: f32) -> f32 {
        if self.size.keys.is_empty() {
            return base;
        }
        let [min, max] = REGION_BORDER_WIDTH;
        self.size.sample(time, base).clamp(min, max)
    }
    pub fn shift(&mut self, delta: f32) {
        self.size.shift(delta);
        self.x.shift(delta);
        self.y.shift(delta);
        self.rotation.shift(delta);
        self.opacity.shift(delta);
    }
    pub fn times(&self) -> Vec<f32> {
        let mut times: Vec<_> = self
            .size
            .keys
            .iter()
            .chain(&self.x.keys)
            .chain(&self.y.keys)
            .chain(&self.rotation.keys)
            .chain(&self.opacity.keys)
            .map(|k| k.time)
            .collect();
        times.sort_by(f32::total_cmp);
        times.dedup();
        times
    }
    pub fn evaluate(&self, layer: &Layer, time: f32) -> Layer {
        let mut copy = layer.clone();
        let (size_range, xy_range) = transform_limits(layer);
        let (size, xy, rotation) = match &mut copy {
            Layer::Title {
                size,
                pos,
                rotation,
                ..
            }
            | Layer::TextFx {
                size,
                pos,
                rotation,
                ..
            } => (size, pos, rotation),
            Layer::Callout {
                size,
                offset,
                rotation,
                ..
            } => (size, offset, rotation),
            Layer::Chart {
                scale,
                pos,
                rotation,
                ..
            } => (scale, pos, rotation),
            Layer::Marker { size, rotation, .. } => {
                if !self.size.keys.is_empty() {
                    *size = self
                        .size
                        .sample(time, *size)
                        .clamp(size_range[0], size_range[1]);
                }
                *rotation = self.rotation.sample_angle(time, *rotation);
                return copy;
            }
            Layer::Route { width, .. } | Layer::Arrow { width, .. } => {
                if !self.size.keys.is_empty() {
                    *width = self
                        .size
                        .sample(time, *width)
                        .clamp(size_range[0], size_range[1]);
                }
                return copy;
            }
            _ => return copy,
        };
        let [x, y] = xy;
        for (base, track, [min, max]) in [
            (size, &self.size, size_range),
            (x, &self.x, xy_range),
            (y, &self.y, xy_range),
        ] {
            if !track.keys.is_empty() {
                *base = track.sample(time, *base).clamp(min, max);
            }
        }
        *rotation = self.rotation.sample_angle(time, *rotation);
        copy
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn key(time: f32, value: f32) -> Keyframe {
        Keyframe {
            time,
            value,
            ease: Ease::Linear,
        }
    }
    #[test]
    fn empty_tracks_preserve_legacy_text_outside_frame_and_large_size() {
        for mut layer in [
            Layer::new_title("Title".into(), [-0.2, 1.2], 0.0),
            Layer::new_text_fx(&crate::project::TEXT_FX[0], [-0.2, 1.2]),
        ] {
            if let Layer::Title { size, .. } | Layer::TextFx { size, .. } = &mut layer {
                *size = 350.0;
            }
            assert_eq!(TransformTracks::default().evaluate(&layer, 2.0), layer);
        }
    }

    #[test]
    fn chart_transform_keys_preserve_layout_and_survive_save() {
        use crate::project::Project;
        let chart = Layer::new_chart([0.2, 0.4], [0.5, 0.6]);
        let mut project = Project {
            layers: vec![chart],
            ..Default::default()
        };
        let tracks = &mut project.meta_mut(0).transform;
        for (track, start, end) in [
            (&mut tracks.x, 0.2, 0.8),
            (&mut tracks.y, 0.4, 0.6),
            (&mut tracks.size, 1., 2.),
            (&mut tracks.rotation, 350., 10.),
        ] {
            track.insert(key(0., start));
            track.insert(key(2., end));
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("เชียงใหม่.omv");
        crate::project::save(&project, &path).unwrap();
        let project = crate::project::load(&path).unwrap();
        let Some(Layer::Chart {
            pos,
            size,
            scale,
            rotation,
            ..
        }) = project.render_text_layer(0, 1.)
        else {
            panic!("expected a sampled chart");
        };
        assert_eq!(
            (pos, size, scale, rotation),
            ([0.5, 0.5], [0.5, 0.6], 1.5, 0.)
        );
    }

    #[test]
    fn title_keys_keep_their_pose_after_save_split_and_trim() {
        use crate::{project::Project, timeline};

        let mut project = Project::default();
        project
            .layers
            .push(Layer::new_title("Yangon".into(), [0.25, 0.625], 0.0));
        timeline::set_span(&mut project.layers[0], 0., 5.);
        let tracks = &mut project.meta_mut(0).transform;
        for (track, start, end) in [
            (&mut tracks.x, 0.25, 0.75),
            (&mut tracks.y, 0.625, 0.125),
            (&mut tracks.size, 24., 320.),
            (&mut tracks.rotation, 350., 10.),
            (&mut tracks.opacity, 1.0, 0.0),
        ] {
            track.insert(key(0., start));
            track.insert(key(4., end));
        }
        let pose = |project: &Project, index, time| {
            let Some(Layer::Title {
                pos,
                size,
                rotation,
                ..
            }) = project.render_text_layer(index, time)
            else {
                panic!("Missing sampled title");
            };
            (pos, size, rotation)
        };
        assert_eq!(pose(&project, 0, 2.), ([0.5, 0.375], 172., 0.));
        assert_eq!(project.meta(0).transform.opacity_at(2.), 0.5);
        let original = pose(&project, 0, 3.);
        let opacity = project.meta(0).transform.opacity_at(3.);
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("keyed-title.omv");
        crate::project::save(&project, &path).unwrap();
        let mut project = crate::project::load(&path).unwrap();
        assert_eq!(pose(&project, 0, 4.), ([0.75, 0.125], 320., 10.));
        assert_eq!(project.meta(0).transform.opacity_at(4.), 0.0);
        let (left, right) = timeline::split(&project, 0, 2.).unwrap();
        project.layers[0] = left;
        project.insert_layer(1, right, project.meta(0));
        assert_eq!(pose(&project, 1, 3.), original);
        assert_eq!(project.meta(1).transform.opacity_at(3.), opacity);
        assert!(timeline::trim_before(&mut project, 1.));
        assert_eq!(pose(&project, 1, 2.), original);
        assert_eq!(project.meta(1).transform.opacity_at(2.), opacity);
    }

    #[test]
    fn edits_keyed_value_without_overwriting_base() {
        let mut t = ScalarTrack::default();
        let mut base = 10.0;
        t.edit(0.0, 20.0, &mut base);
        assert_eq!(base, 20.0);
        t.insert(key(0.0, 20.0));
        t.insert(key(2.0, 40.0));
        t.edit(1.0, 35.0, &mut base);
        assert_eq!(base, 20.0);
        assert_eq!(t.sample(1.0, base), 35.0);
        assert_eq!(t.sample(2.0, base), 40.0);
    }

    #[test]
    fn metadata_survives_duplicate_reorder_split_and_trim() {
        use crate::{
            project::{Layer, LayerMeta, Project, TEXT_FX},
            timeline::{self, Selection},
        };
        let mut p = Project::default();
        p.layers.push(Layer::new_text_fx(&TEXT_FX[0], [0.5, 0.5]));
        p.meta_mut(0).transform.x.insert(key(0.0, 0.2));
        p.meta_mut(0).transform.x.insert(key(4.0, 0.6));
        timeline::duplicate(&mut p, Selection::Layer(0));
        assert!((p.meta(1).transform.x.sample(2.5, 0.0) - 0.4).abs() < 0.0001);
        p.meta_mut(1).transform.x.insert(key(2.5, 0.9));
        assert!((p.meta(0).transform.x.sample(2.0, 0.0) - 0.4).abs() < 0.0001);
        p.swap_layers(0, 1);
        assert_eq!(p.meta(0).transform.x.sample(2.5, 0.0), 0.9);
        p.remove_layer(0);
        let (a, b) = timeline::split(&p, 0, 2.0).unwrap();
        p.layers[0] = a;
        p.insert_layer(1, b, LayerMeta { ..p.meta(0) });
        assert!((p.meta(1).transform.x.sample(3.0, 0.0) - 0.5).abs() < 0.0001);
        assert!(timeline::trim_before(&mut p, 1.0));
        assert!((p.meta(0).transform.x.sample(0.0, 0.0) - 0.3).abs() < 0.0001);
        let copy: Project = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
        assert_eq!(copy.meta, p.meta);
    }

    #[test]
    fn samples_sorted_keys_and_clamps_outside() {
        let mut t = ScalarTrack::default();
        assert_eq!(t.sample(2.0, 7.0), 7.0);
        t.insert(key(4.0, 30.0));
        t.insert(key(0.0, 10.0));
        assert_eq!(t.sample(-1.0, 0.0), 10.0);
        assert_eq!(t.sample(2.0, 0.0), 20.0);
        assert_eq!(t.sample(6.0, 0.0), 30.0);
    }
    #[test]
    fn callout_offsets_and_size_keep_their_units_through_reload_split_and_trim() {
        use crate::project::{CALLOUTS, Layer, Project};
        let mut project = Project::default();
        project
            .layers
            .push(Layer::new_callout_from(&CALLOUTS[0], [96.2, 16.8]));
        let tracks = &mut project.meta_mut(0).transform;
        for (track, start, end) in [
            (&mut tracks.x, -120., 280.),
            (&mut tracks.y, -300., -100.),
            (&mut tracks.size, 20., 80.),
            (&mut tracks.rotation, 350., 10.),
        ] {
            track.insert(key(0., start));
            track.insert(key(4., end));
        }

        let file = tempfile::tempdir().unwrap();
        let path = file.path().join("keyed-callout.omv");
        crate::project::save(&project, &path).unwrap();
        let mut project = crate::project::load(&path).unwrap();
        let pose = |index, t, p: &Project| {
            let Some(Layer::Callout {
                offset,
                size,
                rotation,
                screen_anchor,
                pos,
                ..
            }) = p.render_text_layer(index, t)
            else {
                panic!("Missing sampled callout");
            };
            assert_eq!(pos, [96.2, 16.8]);
            assert!(screen_anchor.is_none());
            (offset, size, rotation)
        };
        assert_eq!(pose(0, 2., &project), ([80., -200.], 50., 0.));
        assert!(crate::timeline::split_layer(&mut project, 0, 2.));
        assert_eq!(pose(1, 2., &project), ([80., -200.], 50., 0.));
        assert!(crate::timeline::trim_before(&mut project, 1.));
        assert_eq!(pose(1, 1., &project), ([80., -200.], 50., 0.));
    }

    #[test]
    fn same_time_replaces_instead_of_adding() {
        let mut t = ScalarTrack::default();
        t.insert(key(1.0, 2.0));
        t.insert(key(1.0, 9.0));
        assert_eq!(t.keys.len(), 1);
        assert_eq!(t.sample(1.0, 0.0), 9.0);
    }
    #[test]
    fn angle_takes_short_path() {
        let mut t = ScalarTrack::default();
        t.insert(key(0.0, 350.0));
        t.insert(key(2.0, 10.0));
        assert!(t.sample_angle(1.0, 99.0).abs() < 0.001);
    }
    #[test]
    fn invalid_keys_are_removed_but_negative_times_survive_trim() {
        let mut t = ScalarTrack {
            keys: vec![
                key(f32::NAN, 1.0),
                key(1.0, f32::INFINITY),
                key(2.0, 30.0),
                key(-2.0, 10.0),
            ],
        };
        t.normalize();
        assert_eq!(t.keys.len(), 2);
        assert_eq!(t.sample(0.0, 0.0), 20.0);
    }
    #[test]
    fn outgoing_ease_controls_segment() {
        let mut t = ScalarTrack::default();
        t.insert(Keyframe {
            time: 0.0,
            value: 0.0,
            ease: Ease::Out,
        });
        t.insert(key(4.0, 100.0));
        assert!((t.sample(2.0, 0.0) - 87.5).abs() < 0.001);
    }
}
