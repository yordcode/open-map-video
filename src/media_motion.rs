//! Absolute-time property tracks for image and video overlays.
use crate::{
    keyframes::ScalarTrack,
    model_motion::Track,
    project::{Layer, Project},
};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;

pub(crate) const FRAME_POSITION: std::ops::RangeInclusive<f32> = -2.0..=3.0;
pub(crate) const FRAME_SIZE: std::ops::RangeInclusive<f32> = 0.01..=4.0;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Tracks {
    pub frame_x: ScalarTrack,
    pub frame_y: ScalarTrack,
    pub frame_width: ScalarTrack,
    pub frame_height: ScalarTrack,
    pub longitude: Track,
    pub latitude: Track,
    pub map_width: ScalarTrack,
    pub rotation: ScalarTrack,
    pub opacity: ScalarTrack,
}

impl Tracks {
    pub fn is_empty(&self) -> bool {
        self.scalars()
            .into_iter()
            .all(|track| track.keys.is_empty())
            && self.longitude.keys.is_empty()
            && self.latitude.keys.is_empty()
    }

    fn scalars(&self) -> [&ScalarTrack; 7] {
        [
            &self.frame_x,
            &self.frame_y,
            &self.frame_width,
            &self.frame_height,
            &self.map_width,
            &self.rotation,
            &self.opacity,
        ]
    }

    fn scalars_mut(&mut self) -> [&mut ScalarTrack; 7] {
        [
            &mut self.frame_x,
            &mut self.frame_y,
            &mut self.frame_width,
            &mut self.frame_height,
            &mut self.map_width,
            &mut self.rotation,
            &mut self.opacity,
        ]
    }

    pub fn normalize(&mut self) {
        for (track, range) in self.scalars_mut().into_iter().zip([
            FRAME_POSITION,
            FRAME_POSITION,
            FRAME_SIZE,
            FRAME_SIZE,
            0.01..=f32::MAX,
            -36000.0..=36000.0,
            0.0..=1.0,
        ]) {
            track.normalize();
            for key in &mut track.keys {
                key.value = key.value.clamp(*range.start(), *range.end());
            }
        }
        self.longitude.normalize();
        self.latitude.normalize();
        for key in &mut self.latitude.keys {
            key.value = key.value.clamp(-85.0, 85.0);
        }
    }

    pub fn times(&self, screen: bool, path_pinned: bool) -> Vec<f32> {
        let mut times: Vec<_> = self
            .rotation
            .keys
            .iter()
            .chain(&self.opacity.keys)
            .map(|key| key.time)
            .collect();
        if screen {
            for track in [
                &self.frame_x,
                &self.frame_y,
                &self.frame_width,
                &self.frame_height,
            ] {
                times.extend(track.keys.iter().map(|key| key.time));
            }
        } else {
            times.extend(self.map_width.keys.iter().map(|key| key.time));
            if !path_pinned {
                times.extend(
                    self.longitude
                        .keys
                        .iter()
                        .chain(&self.latitude.keys)
                        .map(|key| key.time),
                );
            }
        }
        times.sort_by(f32::total_cmp);
        times.dedup();
        times
    }

    pub fn shift(&mut self, delta: f32) {
        for track in self.scalars_mut() {
            track.shift(delta);
        }
        for key in self
            .longitude
            .keys
            .iter_mut()
            .chain(&mut self.latitude.keys)
        {
            key.time += delta;
        }
    }

    pub(crate) fn orientation(&self, time: f32, rotation: f32, opacity: f32) -> (f32, f32) {
        (
            self.rotation.sample_angle(time, rotation),
            self.opacity.sample(time, opacity),
        )
    }

    pub(crate) fn resize(&mut self, time: f32, width: f32, initial: &Layer, current: &mut Layer) {
        let Layer::Overlay {
            media, width_km, ..
        } = current
        else {
            return;
        };
        if !media.screen {
            self.map_width.edit(time, width.max(0.01), width_km);
        } else if let Layer::Overlay { media: old, .. } = initial {
            let width = width.clamp(*FRAME_SIZE.start(), *FRAME_SIZE.end());
            let height =
                (width * old.height / old.width).clamp(*FRAME_SIZE.start(), *FRAME_SIZE.end());
            self.frame_width.edit(time, width, &mut media.width);
            self.frame_height.edit(time, height, &mut media.height);
        }
    }

    pub(crate) fn move_screen(&mut self, time: f32, pos: &mut [f32; 2], delta: egui::Vec2) {
        for ((track, base), offset) in [&mut self.frame_x, &mut self.frame_y]
            .into_iter()
            .zip(pos)
            .zip([delta.x, delta.y])
        {
            let value = (track.sample(time, *base) + offset)
                .clamp(*FRAME_POSITION.start(), *FRAME_POSITION.end());
            track.edit(time, value, base);
        }
    }

    pub(crate) fn move_map(&mut self, time: f32, center: &mut [f64; 2], delta: [f64; 2]) {
        let lon = self.longitude.sample(time, center[0], true) + delta[0];
        let lat = self.latitude.sample(time, center[1], false) + delta[1];
        if !self.longitude.can_edit(time) || !self.latitude.can_edit(time) {
            return;
        }
        self.longitude
            .edit(time, (lon + 180.).rem_euclid(360.) - 180., &mut center[0]);
        self.latitude
            .edit(time, lat.clamp(-85., 85.), &mut center[1]);
    }

    fn pose<'a>(
        &self,
        layer: &'a Layer,
        time: f32,
        path: Option<&crate::motion_path::Path>,
    ) -> Cow<'a, Layer> {
        let Layer::Overlay {
            media,
            center,
            aspect,
            width_km,
            rotation,
            opacity,
            anim,
            start,
            end,
            ..
        } = layer
        else {
            return Cow::Borrowed(layer);
        };
        let path_pose = path.and_then(|path| crate::map_object_path::ground_pose(path, time));
        if self.is_empty() && path_pose.is_none() {
            return Cow::Borrowed(layer);
        }
        let mut media = media.clone();
        let mut center = *center;
        let mut width = *width_km;
        if media.screen {
            media.pos[0] = self.frame_x.sample(time, media.pos[0]);
            media.pos[1] = self.frame_y.sample(time, media.pos[1]);
            media.width = self.frame_width.sample(time, media.width);
            media.height = self.frame_height.sample(time, media.height);
        } else {
            if let Some((position, _)) = path_pose {
                center = position;
            } else {
                if !self.longitude.keys.is_empty() {
                    center[0] = (self.longitude.sample(time, center[0], true) + 180.)
                        .rem_euclid(360.)
                        - 180.;
                }
                center[1] = self.latitude.sample(time, center[1], false);
            }
            width = self.map_width.sample(time, width);
        }
        let (rotation, opacity) = self.orientation(time, *rotation, *opacity);
        let rotation = path_pose.map_or(rotation, |(_, heading)| {
            (rotation + heading).rem_euclid(360.0)
        });
        // Geometry consumers don't need the embedded image or the layer's display name.
        Cow::Owned(Layer::Overlay {
            media,
            center,
            width_km: width,
            aspect: *aspect,
            rotation,
            opacity,
            anim: *anim,
            start: *start,
            end: *end,
            name: String::new(),
            png_base64: Default::default(),
        })
    }
}

pub(crate) fn pose(project: &Project, index: usize, time: f32) -> Option<Cow<'_, Layer>> {
    let layer = project.layers.get(index)?;
    Some(
        project
            .meta
            .get(index)
            .map_or(Cow::Borrowed(layer), |meta| {
                meta.media_motion
                    .pose(layer, time, crate::map_object_path::active(project, index))
            }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{keyframes::Keyframe, project::Ease};

    fn key(time: f32, value: f32) -> Keyframe {
        Keyframe {
            time,
            value,
            ease: Ease::Linear,
        }
    }

    #[test]
    fn media_track_keeps_large_content_borrowed_and_follows_timeline_edits() {
        let mut project = Project {
            layers: vec![crate::model_attachment::tests::image_layer([
                12, 210, 90, 255,
            ])],
            ..Default::default()
        };
        let Layer::Overlay { media, .. } = &mut project.layers[0] else {
            panic!()
        };
        media.screen = true;
        assert!(matches!(pose(&project, 0, 1.).unwrap(), Cow::Borrowed(_)));
        let tracks = &mut project.meta_mut(0).media_motion;
        tracks.frame_x.insert(key(0., 0.25));
        tracks.frame_x.insert(key(4., 0.75));
        tracks.frame_width.insert(key(0., 0.375));
        tracks.frame_width.insert(key(4., 0.625));
        tracks.rotation.insert(key(0., 350.));
        tracks.rotation.insert(key(4., 10.));
        tracks.opacity.insert(key(0., 1.));
        tracks.opacity.insert(key(4., 0.5));
        let midpoint = pose(&project, 0, 2.).unwrap();
        let Layer::Overlay {
            media,
            png_base64,
            rotation,
            opacity,
            ..
        } = midpoint.as_ref()
        else {
            panic!()
        };
        assert_eq!(
            (media.pos[0], media.width, *rotation, *opacity),
            (0.5, 0.5, 0., 0.75)
        );
        assert!(png_base64.is_empty());

        let values = |p: &Project, i, time| match pose(p, i, time).unwrap().as_ref() {
            Layer::Overlay {
                media,
                rotation,
                opacity,
                ..
            } => (media.pos, media.width, *rotation, *opacity),
            _ => panic!(),
        };
        let later = values(&project, 0, 3.);
        assert!(crate::timeline::split_layer(&mut project, 0, 2.));
        assert_eq!(values(&project, 1, 3.), later);
        assert!(crate::timeline::trim_before(&mut project, 1.));
        assert_eq!(values(&project, 1, 2.), later);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("animated-image.omv");
        crate::project::save(&project, &path).unwrap();
        let project = crate::project::load(&path).unwrap();
        assert_eq!(values(&project, 1, 2.), later);
        assert!(
            matches!(&project.layers[1], Layer::Overlay { png_base64, .. } if !png_base64.is_empty())
        );
    }

    #[test]
    fn keyed_source_pose_moves_footage_followers_and_surface_clip() {
        let (mut project, rect, view) = crate::footage_region::tests::fixture();
        let before = crate::footage_region::projected(&project, 1, 1., &view, rect).unwrap();
        let bounds = crate::footage_region::clip_shapes(&project, 1, 1., &view, rect).unwrap();
        project
            .meta_mut(0)
            .media_motion
            .frame_x
            .insert(key(1., 0.625));
        let after = crate::footage_region::projected(&project, 1, 1., &view, rect).unwrap();
        let after_bounds =
            crate::footage_region::clip_shapes(&project, 1, 1., &view, rect).unwrap();
        let shift = rect.width() * 0.125;
        assert!((after.points[0][0] - before.points[0][0] - f64::from(shift)).abs() < 0.001);
        assert!((after_bounds[0][0].x - bounds[0][0].x - shift).abs() < 0.001);
    }

    #[test]
    fn geographic_media_takes_the_short_way_across_the_dateline() {
        let mut project = Project::default();
        project.layers.push(Layer::new_overlay(
            [170., 15.],
            String::new(),
            1.,
            "Image".into(),
            5.,
        ));
        let tracks = &mut project.meta_mut(0).media_motion;
        tracks.longitude.insert(0., 179., Ease::Linear);
        tracks.longitude.insert(2., -179., Ease::Linear);
        tracks.latitude.insert(0., 16., Ease::Linear);
        tracks.latitude.insert(2., 18., Ease::Linear);
        tracks.map_width.insert(key(0., 4.));
        tracks.map_width.insert(key(2., 10.));
        let pose = pose(&project, 0, 1.).unwrap();
        let Layer::Overlay {
            center, width_km, ..
        } = pose.as_ref()
        else {
            panic!()
        };
        assert_eq!((*center, *width_km), ([-180., 17.], 7.));
    }
}
