//! Geographic motion paths for map-pinned markers and media.
use crate::{
    geo::View,
    motion_path::Path,
    project::{Layer, Project},
};
use egui::Rect;
use glam::DVec4;

pub(crate) fn eligible(project: &Project, index: usize) -> bool {
    let pinned = match project.layers.get(index) {
        Some(Layer::Marker {
            screen_anchor: None,
            ..
        }) => true,
        Some(Layer::Overlay { media, .. }) => !media.screen,
        _ => false,
    };
    pinned
        && project
            .meta
            .get(index)
            .is_none_or(|meta| meta.attachment.is_none() && meta.model_attachment.is_none())
}

pub(crate) fn active(project: &Project, index: usize) -> Option<&Path> {
    if !eligible(project, index) {
        return None;
    }
    project.meta.get(index)?.model_motion.path.as_ref()
}

pub(crate) fn ground_pose(path: &Path, time: f32) -> Option<([f64; 2], f32)> {
    let (position, yaw) = path.sample(time).ok()?;
    Some((position, if path.auto_rotate { -yaw } else { 0.0 }))
}

pub(crate) fn install(project: &mut Project, index: usize, path: Path) -> bool {
    if !eligible(project, index) || project.locked(index) || project.hidden(index) || !path.valid()
    {
        return false;
    }
    if let Layer::Marker { appear, end, .. } = &mut project.layers[index]
        && end.is_none()
    {
        *end = Some(project.duration.max(*appear + 0.1));
    }
    project.meta_mut(index).model_motion.path = Some(path);
    true
}

/// The derivative of the projected tangent in screen pixels, measured from screen north.
fn billboard_heading(view: &View, anchor: [f64; 2], yaw: f32) -> Option<f32> {
    let camera = view.model_to_clip(anchor)?;
    let (sin, cos) = (-f64::from(yaw)).to_radians().sin_cos();
    let tangent = camera * DVec4::new(sin, 0., -cos, 0.);
    let origin = camera.w_axis;
    let size = view.viewport_size();
    let dx = (tangent.x * origin.w - origin.x * tangent.w) * f64::from(size[0]);
    let dy = (tangent.y * origin.w - origin.y * tangent.w) * f64::from(size[1]);
    (dx.is_finite() && dy.is_finite() && dx.hypot(dy) > 1e-15)
        .then(|| dx.atan2(dy).to_degrees() as f32)
}

pub(crate) fn apply_marker(layer: &mut Layer, path: &Path, time: f32, view: &View) {
    let Layer::Marker {
        pos,
        screen_anchor: None,
        flat,
        rotation,
        ..
    } = layer
    else {
        return;
    };
    let Ok((anchor, yaw)) = path.sample(time) else {
        return;
    };
    *pos = anchor;
    if path.auto_rotate {
        // Flat artwork rotates in the local ground plane, while a billboard rotates on the display.
        let heading = if *flat {
            -yaw
        } else {
            billboard_heading(view, anchor, yaw).unwrap_or(-yaw)
        };
        *rotation = (*rotation + heading).rem_euclid(360.);
    }
}

pub(crate) fn freeze(
    project: &mut Project,
    index: usize,
    time: f32,
    view: &View,
    rect: Rect,
) -> bool {
    let Some(path) = active(project, index) else {
        return false;
    };
    if project.locked(index) || project.hidden(index) {
        return false;
    }
    let (start, end) = crate::timeline::span(&project.layers[index], project.duration);
    if !time.is_finite() || time < start || time > end || (time == end && end < project.duration) {
        return false;
    }
    if matches!(project.layers[index], Layer::Overlay { .. }) {
        let Some((center, heading)) = ground_pose(path, time) else {
            return false;
        };
        let Layer::Overlay {
            center: position,
            rotation,
            ..
        } = &mut project.layers[index]
        else {
            unreachable!()
        };
        *position = center;
        *rotation = (*rotation + heading).rem_euclid(360.0);
        let meta = project.meta_mut(index);
        meta.media_motion.longitude.keys.clear();
        meta.media_motion.latitude.keys.clear();
        for key in &mut meta.media_motion.rotation.keys {
            key.value = (key.value + heading).rem_euclid(360.0);
        }
        meta.model_motion.path = None;
        return true;
    }
    if !path.valid() {
        return false;
    }
    let Some(Layer::Marker {
        pos: sampled_pos,
        rotation: sampled_rotation,
        ..
    }) = crate::tracking::render_text(project, index, time, view, rect)
    else {
        return false;
    };
    let Layer::Marker { pos, rotation, .. } = &mut project.layers[index] else {
        return false;
    };
    let base_rotation = *rotation;
    (*pos, *rotation) = (sampled_pos, sampled_rotation);
    let meta = project.meta_mut(index);
    let track = &mut meta.transform.rotation;
    let offset = sampled_rotation - track.sample_angle(time, base_rotation);
    for key in &mut track.keys {
        key.value = (key.value + offset).rem_euclid(360.);
    }
    meta.model_motion.path = None;
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::Camera;
    use egui::{Pos2, vec2};

    #[test]
    fn media_paths_override_location_keys_and_freeze_without_removing_other_keys() {
        let mut project = Project {
            layers: vec![crate::model_attachment::tests::image_layer([
                30, 225, 110, 255,
            ])],
            ..Default::default()
        };
        let mut path = Path::new(vec![[100.49, 13.75], [100.51, 13.75]], 0., 4.).unwrap();
        path.auto_rotate = true;
        assert!(path.progress.insert(2., 0.75, crate::project::Ease::Linear));
        assert!(install(&mut project, 0, path));
        let tracks = &mut project.meta_mut(0).media_motion;
        assert!(
            tracks
                .longitude
                .insert(2., 95., crate::project::Ease::Linear)
        );
        tracks.rotation.insert(crate::keyframes::Keyframe {
            time: 2.,
            value: 20.,
            ease: crate::project::Ease::Linear,
        });
        tracks.map_width.insert(crate::keyframes::Keyframe {
            time: 2.,
            value: 1.2,
            ease: crate::project::Ease::Linear,
        });
        let sample = |project: &Project, index, time| {
            let pose = crate::media_motion::pose(project, index, time).unwrap();
            let Layer::Overlay {
                center,
                rotation,
                width_km,
                ..
            } = pose.as_ref()
            else {
                panic!()
            };
            (*center, *rotation, *width_km)
        };
        let before = sample(&project, 0, 2.);
        assert!((before.0[0] - 100.505).abs() < 1e-8);
        assert_eq!((before.1, before.2), (110., 1.2));
        let Layer::Overlay { media, .. } = &mut project.layers[0] else {
            panic!()
        };
        media.screen = true;
        assert!(active(&project, 0).is_none());
        let Layer::Overlay { media, .. } = &mut project.layers[0] else {
            panic!()
        };
        media.screen = false;
        assert_eq!(sample(&project, 0, 2.), before);
        assert!(crate::timeline::split_layer(&mut project, 0, 1.));
        assert!(crate::timeline::trim_before(&mut project, 0.5));
        assert_eq!(sample(&project, 1, 1.5), before);
        let size = vec2(640., 480.);
        let rect = Rect::from_min_size(Pos2::ZERO, size);
        let camera = Camera {
            center: [100.5, 13.75],
            zoom: 14.,
            pitch: 0.,
            bearing: 0.,
        };
        let view = View::new(&camera, size.into(), false);
        assert!(!freeze(&mut project, 0, 1.5, &view, rect));
        assert!(freeze(&mut project, 1, 1.5, &view, rect));
        assert!(active(&project, 1).is_none());
        assert_eq!(sample(&project, 1, 3.), before);
        let tracks = &project.meta[1].media_motion;
        assert!(tracks.longitude.keys.is_empty());
        assert_eq!(tracks.rotation.keys.len(), 1);
        assert_eq!(tracks.map_width.keys.len(), 1);
    }

    #[test]
    fn a_marker_path_waits_repeats_and_freezes_the_sampled_pose() {
        let mut project = Project {
            layers: vec![Layer::new_marker(
                [100.49, 13.75],
                "Bangkok".into(),
                [255; 4],
                0.,
            )],
            ..Default::default()
        };
        let mut path = Path::new(vec![[100.49, 13.75], [100.51, 13.75]], 0., 4.).unwrap();
        path.speed = 2.;
        path.repeat = true;
        path.wait = 1.;
        path.auto_rotate = true;
        assert!(install(&mut project, 0, path));
        let size = vec2(640., 480.);
        let rect = Rect::from_min_size(Pos2::ZERO, size);
        let view = View::new(
            &Camera {
                center: [100.5, 13.75],
                zoom: 14.,
                bearing: 90.,
                pitch: 0.,
            },
            size.into(),
            false,
        );
        let sample = |p: &Project, index, time| {
            let Some(Layer::Marker { pos, rotation, .. }) =
                crate::tracking::render_text(p, index, time, &view, rect)
            else {
                panic!("Missing sampled marker");
            };
            (pos, rotation)
        };
        assert!((sample(&project, 0, 2.8).0[0] - 100.51).abs() < 1e-8);
        let repeated = sample(&project, 0, 3.5);
        assert!((repeated.0[0] - 100.495).abs() < 1e-8);
        assert!(((repeated.1 + 180.).rem_euclid(360.) - 180.).abs() < 0.001);
        assert!(crate::timeline::split_layer(&mut project, 0, 3.));
        assert_eq!(sample(&project, 1, 3.5), repeated);
        assert!(crate::timeline::trim_before(&mut project, 1.));
        assert_eq!(sample(&project, 1, 2.5), repeated);
        let mut keyed = project.clone();
        let track = &mut keyed
            .meta_mut(1)
            .model_motion
            .path
            .as_mut()
            .unwrap()
            .progress;
        assert!(track.insert(2.5, 0.75, crate::project::Ease::Linear));
        if let Layer::Marker { flat, .. } = &mut keyed.layers[1] {
            *flat = true;
        }
        let (position, heading) = sample(&keyed, 1, 2.5);
        assert!((position[0] - 100.505).abs() < 1e-8);
        assert!((heading - 90.).abs() < 0.001);
        keyed
            .meta_mut(1)
            .transform
            .rotation
            .insert(crate::keyframes::Keyframe {
                time: 2.5,
                value: 20.,
                ease: crate::project::Ease::Linear,
            });
        let keyed_pose = sample(&keyed, 1, 2.5);
        assert!(freeze(&mut keyed, 1, 2.5, &view, rect));
        assert_eq!(sample(&keyed, 1, 2.5), keyed_pose);
        assert!(freeze(&mut project, 1, 2.5, &view, rect));
        assert!(project.meta(1).model_motion.path.is_none());
        assert_eq!(sample(&project, 1, 3.8), repeated);
    }
}
