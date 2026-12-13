//! Physical placement of a model following a saved footage track.

use crate::{
    geo::{View, to_lonlat},
    model3d::Layer,
    project::{Layer as ProjectLayer, Project},
    tracking::{Binding, Pose},
};
use glam::{DMat2, DVec2, DVec3, DVec4};
use serde::{Deserialize, Serialize};

/// Physical reference for the screen-space footage sample saved at attachment.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Reference {
    anchor: [f64; 2],
    elevation: f64,
    meters: f64,
    yaw: f64,
}

fn wrap(degrees: f64) -> f64 {
    (degrees + 180.).rem_euclid(360.) - 180.
}

fn clip_pivot(view: &View, anchor: [f64; 2], elevation: f64) -> Option<DVec4> {
    let clip = view.model_to_clip(anchor)? * DVec3::new(0., elevation, 0.).extend(1.);
    (clip.is_finite() && clip.w > 0. && (0.0..=clip.w).contains(&clip.z)).then_some(clip)
}

pub(crate) fn pivot(view: &View, anchor: [f64; 2], elevation: f64) -> Option<DVec2> {
    let c = clip_pivot(view, anchor, elevation)?;
    Some(DVec2::new(0.5 + 0.5 * c.x / c.w, 0.5 - 0.5 * c.y / c.w))
}

fn solve(matrix: DMat2, rhs: DVec2) -> Option<DVec2> {
    let det = matrix.determinant();
    let scale = matrix.x_axis.length() * matrix.y_axis.length();
    if !det.is_finite() || det.abs() <= scale * f64::EPSILON * 32. {
        return None;
    }
    let value = matrix.inverse() * rhs;
    value.is_finite().then_some(value)
}

/// Recover the geographic anchor whose elevated origin lands on this video pixel.
/// A ground intersection is a good seed except near a globe limb or the raised horizon.
fn anchor_at(view: &View, target: DVec2, reference: Reference) -> Option<[f64; 2]> {
    let [w, h] = view.viewport_size();
    let ground = view
        .unproject([(target.x * w as f64) as f32, (target.y * h as f64) as f32])
        .map(to_lonlat);
    [ground, Some(reference.anchor)]
        .into_iter()
        .flatten()
        .find_map(|mut ll| {
            for _ in 0..12 {
                let current = pivot(view, ll, reference.elevation)?;
                let error = target - current;
                if error.length() < 1e-9 {
                    return Some(ll);
                }
                let d = 1e-5;
                let dy = if ll[1] > 85. { -d } else { d };
                let x = (pivot(view, [ll[0] + d, ll[1]], reference.elevation)? - current) / d;
                let y = (pivot(view, [ll[0], ll[1] + dy], reference.elevation)? - current) / dy;
                let step = solve(DMat2::from_cols(x, y), error)?;
                if !step.is_finite() {
                    return None;
                }
                // A bounded step avoids jumping across the globe at a near-tangent view.
                let step = step / ((step.abs().max_element() / 15.).max(1.));
                ll = [wrap(ll[0] + step.x), ll[1] + step.y];
            }
            (pivot(view, ll, reference.elevation)?.distance(target) < 1e-8).then_some(ll)
        })
}

/// Convert the footage's horizontal tangent to local east/south metres, including
/// camera bearing, pitch, perspective, latitude and the displayed map projection.
fn tangent(view: &View, anchor: [f64; 2], elevation: f64, pose: Pose) -> Option<(f64, f64)> {
    let m = view.model_to_clip(anchor)?;
    let c = clip_pivot(view, anchor, elevation)?;
    let [w, h] = view.viewport_size();
    let derivative = |axis: DVec4| {
        DVec2::new(
            (axis.x * c.w - c.x * axis.w) * f64::from(w / h),
            -(axis.y * c.w - c.y * axis.w),
        ) * (0.5 / (c.w * c.w))
    };
    let jacobian = DMat2::from_cols(derivative(m.x_axis), derivative(m.z_axis));
    let angle = f64::from(pose.rotation).to_radians();
    let physical = solve(
        jacobian,
        DVec2::new(angle.cos(), angle.sin()) * f64::from(pose.scale),
    )?;
    let length = physical.length();
    (physical.is_finite() && length > 1e-12)
        .then(|| (length, (-physical.y).atan2(physical.x).to_degrees()))
}

pub(crate) fn reference(model: &Layer, view: &View, pose: Pose) -> Option<Reference> {
    let (meters, yaw) = tangent(view, model.anchor, model.elevation, pose)?;
    Some(Reference {
        anchor: model.anchor,
        elevation: model.elevation,
        meters,
        yaw,
    })
}

fn tracked_origin(
    project: &Project,
    binding: &Binding,
    time: f32,
    view: &View,
    reference: Reference,
) -> Option<(Pose, [f64; 2])> {
    let pose = footage_pose(project, binding, time, view)?;
    let anchor = anchor_at(
        view,
        DVec2::from_array(pose.center.map(f64::from)),
        reference,
    )?;
    Some((pose, anchor))
}

/// Map path handles between their authored geography and their displayed tracked position.
pub(crate) fn path_offset(
    project: &Project,
    index: usize,
    time: f32,
    view: &View,
) -> Option<DVec2> {
    let Some(binding) = project.meta.get(index)?.attachment.as_ref() else {
        return Some(DVec2::ZERO);
    };
    let reference = binding.model_reference?;
    let (_, anchor) = tracked_origin(project, binding, time, view, reference)?;
    Some(DVec2::new(
        wrap(anchor[0] - reference.anchor[0]),
        anchor[1] - reference.anchor[1],
    ))
}
/// Evaluate authored motion first, then the physical correction from the footage.
pub(crate) fn evaluated(
    project: &Project,
    index: usize,
    time: f32,
    view: &View,
) -> Result<Option<Layer>, String> {
    let Some(mut model) = crate::model_motion::evaluated(project, index, time)? else {
        return Ok(None);
    };
    let Some(binding) = project.meta.get(index).and_then(|m| m.attachment.as_ref()) else {
        return Ok(Some(model));
    };
    let reference = binding
        .model_reference
        .ok_or("Missing physical model tracking reference")?;
    if !reference.meters.is_finite()
        || reference.meters <= 0.
        || !reference.yaw.is_finite()
        || !reference.anchor.iter().all(|v| v.is_finite())
        || reference.anchor[1].abs() > 85.0511
        || !reference.elevation.is_finite()
        || reference.elevation.abs() > 100000.
    {
        return Err("Invalid physical model tracking reference".into());
    }
    let Some((pose, anchor)) = tracked_origin(project, binding, time, view, reference) else {
        return Ok(None);
    };
    model.anchor = [
        wrap(anchor[0] + wrap(model.anchor[0] - reference.anchor[0])),
        anchor[1] + model.anchor[1] - reference.anchor[1],
    ];
    if binding.follow_scale || binding.follow_rotation {
        let Some((meters, yaw)) = tangent(view, anchor, reference.elevation, pose) else {
            return Ok(None);
        };
        if binding.follow_scale {
            model.meters_per_unit *= meters / reference.meters;
        }
        if binding.follow_rotation {
            model.rotation[1] =
                (model.rotation[1] as f64 + wrap(yaw - reference.yaw)).rem_euclid(360.) as f32;
        }
    }
    if !model.valid() {
        return Err("Tracked model placement exceeds supported bounds".into());
    }
    Ok(Some(model))
}

fn footage_pose(project: &Project, binding: &Binding, time: f32, view: &View) -> Option<Pose> {
    let (owner, sample) = crate::tracking::resolve(project, binding, time)?;
    let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, view.viewport_size().into());
    crate::tracking::screen_pose(
        view,
        rect,
        crate::media_motion::pose(project, owner, time)?.as_ref(),
        sample.pose,
        binding.offset,
    )
}

/// Freeze the current physical transform, preserving the model's embedded clip,
/// material animation, brightness, and shadow settings.
pub(crate) fn freeze(project: &mut Project, index: usize, time: f32, view: &View) -> bool {
    if project.locked(index) {
        return false;
    }
    let Ok(Some(pose)) = evaluated(project, index, time, view) else {
        return false;
    };
    let Some(ProjectLayer::Model(model)) = project.layers.get_mut(index) else {
        return false;
    };
    model.anchor = pose.anchor;
    model.elevation = pose.elevation;
    model.meters_per_unit = pose.meters_per_unit;
    model.rotation = pose.rotation;
    let meta = project.meta_mut(index);
    meta.attachment = None;
    let motion = &mut meta.model_motion;
    motion.longitude = Default::default();
    motion.latitude = Default::default();
    motion.elevation = Default::default();
    motion.scale = Default::default();
    motion.rotation = Default::default();
    motion.spin = Default::default();
    motion.path = None;
    true
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::project::{Camera, Layer, Project};
    use crate::tracking::{Pose, Sample, Track};
    use egui::{Rect, pos2, vec2};

    pub(crate) fn fixture() -> (Project, Camera, Rect) {
        let camera = Camera {
            center: [12., 18.],
            zoom: 16.,
            pitch: 0.,
            bearing: 0.,
        };
        let rect = Rect::from_min_size(pos2(21., 43.), vec2(640., 480.));
        let mut owner =
            Layer::new_overlay(camera.center, String::new(), 3. / 4., "Video".into(), 2.);
        if let Layer::Overlay {
            media, start, end, ..
        } = &mut owner
        {
            media.screen = true;
            media.pos = [0.5, 0.5];
            media.width = 0.8;
            media.height = 0.8;
            media.video = Some(crate::video::VideoClip {
                path: "test.mp4".into(),
                duration: 8.,
                ..Default::default()
            });
            *start = 0.;
            *end = 8.;
        }
        let mut model = crate::model3d::fixture();
        model.anchor = camera.center;
        model.elevation = 7.;
        model.end = 8.;
        let mut p = Project {
            layers: vec![owner, Layer::Model(model)],
            ..Default::default()
        };
        p.ensure_ids();
        let Layer::Overlay { media, .. } = &p.layers[0] else {
            unreachable!()
        };
        p.tracking
            .insert(Track {
                asset: media.video.as_ref().unwrap().asset_id.clone(),
                corrections: vec![
                    Sample {
                        time: 0.,
                        pose: Pose {
                            center: [0.5, 0.5],
                            ..Default::default()
                        },
                        ..Default::default()
                    },
                    Sample {
                        time: 2.,
                        pose: Pose {
                            center: [0.6, 0.4],
                            scale: 1.5,
                            rotation: 30.,
                        },
                        ..Default::default()
                    },
                ],
                intervals: vec![[0., 4.]],
                ..Default::default()
            })
            .unwrap();
        (p, camera, rect)
    }
    #[test]
    fn tracked_model_keeps_placement_and_follows_known_footage_motion() {
        let (mut p, camera, rect) = fixture();
        let view = crate::geo::View::new(&camera, rect.size().into(), false);
        let (owner, track) = (p.meta(0).id, p.tracking.tracks[0].id.clone());
        assert!(
            crate::tracking::attach_text(&mut p, 1, owner, track, 0., &view, rect),
            "model could not attach"
        );
        let bind = evaluated(&p, 1, 0., &view).unwrap().unwrap();
        assert!((bind.anchor[0] - camera.center[0]).abs() < 1e-8);
        assert!((bind.anchor[1] - camera.center[1]).abs() < 1e-8);
        let current = evaluated(&p, 1, 2., &view).unwrap().unwrap();
        let center = pivot(&view, current.anchor, current.elevation).unwrap();
        assert!(
            (center - glam::DVec2::new(0.58, 0.42)).length() < 1e-5,
            "{center:?}"
        );
        assert!((current.meters_per_unit / bind.meters_per_unit - 1.5).abs() < 0.002);
        assert!(wrap(current.rotation[1] as f64 + 30.).abs() < 0.05);
        assert!(evaluated(&p, 1, 6., &view).unwrap().is_none());
    }
    #[test]
    fn camera_changes_globe_dateline_and_elevated_pivot_reproject_at_export_size() {
        for (zoom, globe, elevation) in [(15., false, 225.), (5., true, 2200.), (3.5, true, 5000.)]
        {
            let (mut p, mut camera, rect) = fixture();
            camera.center = [179.9998, 48.];
            camera.pitch = 43.;
            camera.zoom = zoom;
            camera.bearing = 29.;
            let Layer::Model(m) = &mut p.layers[1] else {
                unreachable!()
            };
            m.anchor = camera.center;
            m.elevation = elevation;
            let view = View::new(&camera, rect.size().into(), globe);
            let original = crate::model_motion::evaluated(&p, 1, 0.).unwrap().unwrap();
            let (owner, track) = (p.meta(0).id, p.tracking.tracks[0].id.clone());
            assert!(crate::tracking::attach_text(
                &mut p, 1, owner, track, 0., &view, rect
            ));
            let bound = evaluated(&p, 1, 0., &view).unwrap().unwrap();
            assert!(wrap(bound.anchor[0] - original.anchor[0]).abs() < 0.0001);
            assert!((bound.anchor[1] - original.anchor[1]).abs() < 0.0001);
            let binding = p.meta(1).attachment.unwrap();
            // Align a reference model axis to the footage tangent so the physical
            // placement result can be measured using only projected model geometry.
            let reference = binding.model_reference.unwrap();
            let Layer::Model(m) = &mut p.layers[1] else {
                unreachable!()
            };
            m.rotation[1] = reference.yaw as f32;
            m.meters_per_unit = reference.meters * 0.001;
            camera.bearing = -17.;
            camera.pitch = 32.;
            camera.center[0] = -179.99;
            for factor in [1., 2.] {
                let size = rect.size() * factor;
                let view = View::new(&camera, size.into(), globe);
                let tracked = evaluated(&p, 1, 2., &view).unwrap().unwrap();
                let at = pivot(&view, tracked.anchor, tracked.elevation).unwrap();
                let expected = footage_pose(&p, &binding, 2., &view).unwrap().center;
                assert!((at - DVec2::from_array(expected.map(f64::from))).length() < 1e-6);
                // An independent one-metre +X step gives the projected rotation and scale.
                let matrix = tracked.matrix(&view).unwrap();
                let pixel = |v: DVec3| {
                    let ndc = matrix.project_point3(v);
                    DVec2::new(ndc.x * size.x as f64, -ndc.y * size.y as f64) * 0.5
                };
                let v = pixel(DVec3::X * 1e-4) - pixel(DVec3::ZERO);
                let orientation = v.y.atan2(v.x).to_degrees();
                let pose = footage_pose(&p, &binding, 2., &view).unwrap();
                assert!(wrap(orientation - pose.rotation as f64).abs() < 0.02);
                let measured = v.length() / 1e-4 / size.y as f64;
                assert!((measured / (pose.scale as f64 * 0.001) - 1.).abs() < 0.002);
            }
        }
    }

    #[test]
    fn tracked_model_flags_keys_split_loss_freeze_and_nested_deletion() {
        let (mut p, camera, rect) = fixture();
        let view = View::new(&camera, rect.size().into(), false);
        let (owner, track) = (p.meta(0).id, p.tracking.tracks[0].id.clone());
        let meta = p.meta_mut(1);
        meta.model_motion
            .elevation
            .insert(0., 7., crate::project::Ease::Linear);
        meta.model_motion
            .elevation
            .insert(2., 17., crate::project::Ease::Linear);
        meta.model_motion
            .brightness
            .insert(2., 0.6, crate::project::Ease::Linear);
        assert!(crate::tracking::attach_text(
            &mut p, 1, owner, track, 0., &view, rect
        ));
        let binding = p.meta_mut(1).attachment.as_mut().unwrap();
        binding.follow_scale = false;
        binding.follow_rotation = false;
        let at = evaluated(&p, 1, 2., &view).unwrap().unwrap();
        assert_eq!(at.elevation, 17.);
        assert_eq!(at.rotation, [0.; 3]);
        assert_eq!(at.meters_per_unit, 100.);
        p.insert_layer(
            2,
            crate::model_attachment::tests::image_layer([0, 200, 0, 255]),
            Default::default(),
        );
        crate::model_attachment::attach(&mut p, 2, 1, 1.).unwrap();
        assert!(
            crate::model_attachment::evaluate(&p, 2, 6., &view)
                .unwrap()
                .is_none()
        );
        let mut split = p.clone();
        assert!(crate::timeline::split_layer(&mut split, 0, 1.));
        assert_eq!(evaluated(&split, 2, 2., &view).unwrap().unwrap(), at);
        let json = serde_json::to_vec(&split).unwrap();
        let reload: Project = serde_json::from_slice(&json).unwrap();
        assert_eq!(evaluated(&reload, 2, 2., &view).unwrap().unwrap(), at);
        let mut frozen = p.clone();
        assert!(!crate::tracking::delete_owner(
            &mut frozen,
            owner,
            crate::tracking::DeleteMode::Freeze,
            6.,
            &view,
            rect
        ));
        assert_eq!(frozen, p);
        assert!(crate::tracking::delete_owner(
            &mut frozen,
            owner,
            crate::tracking::DeleteMode::Freeze,
            2.,
            &view,
            rect
        ));
        assert_eq!(frozen.layers.len(), 2);
        let baked = evaluated(&frozen, 0, 2., &view).unwrap().unwrap();
        assert_eq!(baked, at);
        assert_eq!(
            frozen.meta(0).model_motion.brightness,
            p.meta(1).model_motion.brightness
        );
        assert!(
            crate::model_attachment::evaluate(&frozen, 1, 2., &view)
                .unwrap()
                .is_some()
        );
        assert!(crate::tracking::delete_owner(
            &mut p,
            owner,
            crate::tracking::DeleteMode::DeleteFollowers,
            2.,
            &view,
            rect
        ));
        assert!(p.layers.is_empty());
    }

    #[test]
    fn child_audio_follows_track_intervals_retimed_segments_and_visibility() {
        let (mut p, camera, rect) = fixture();
        let view = View::new(&camera, rect.size().into(), false);
        let (owner, track) = (p.meta(0).id, p.tracking.tracks[0].id.clone());
        p.tracking.tracks[0].intervals = vec![[0., 0.5], [1.5, 2.5]];
        assert!(crate::tracking::attach_text(
            &mut p, 1, owner, track, 0., &view, rect
        ));
        p.insert_layer(
            2,
            crate::model_attachment::tests::image_layer([0, 200, 0, 255]),
            Default::default(),
        );
        let Layer::Overlay {
            media, start, end, ..
        } = &mut p.layers[2]
        else {
            unreachable!()
        };
        media.video = Some(crate::video::VideoClip {
            path: "child.mkv".into(),
            duration: 8.,
            has_audio: true,
            muted: false,
            ..Default::default()
        });
        *start = 0.;
        *end = 7.;
        crate::model_attachment::attach(&mut p, 2, 1, 0.).unwrap();
        let Layer::Overlay { media, .. } = &mut p.layers[0] else {
            unreachable!()
        };
        media.video.as_mut().unwrap().speed = 2.;
        let actual = |p: &Project| {
            p.playback_audio()
                .iter()
                .map(|clip| [clip.start, clip.trim, clip.used])
                .collect::<Vec<_>>()
        };
        assert_eq!(actual(&p), vec![[0., 0., 0.25], [0.75, 0.75, 0.5]]);
        assert!(crate::timeline::split_layer(&mut p, 0, 1.));
        assert_eq!(actual(&p), vec![[0., 0., 0.25], [0.75, 0.75, 0.5]]);
        p.meta_mut(1).hidden = true;
        let last = actual(&p);
        assert_eq!(last.len(), 2);
        assert!((last[1][2] - 0.25).abs() < 1e-4);
    }
    #[test]
    fn verified_confidence_threshold_controls_child_sound_and_model_together() {
        let (mut p, camera, rect) = fixture();
        let view = View::new(&camera, rect.size().into(), false);
        let path = std::env::temp_dir().join(format!(
            "omv-model-follow-confidence-{}",
            std::process::id()
        ));
        std::fs::write(&path, b"generated source identity").unwrap();
        let proof = crate::media_source::Verification::read(
            &path,
            &std::sync::atomic::AtomicBool::new(false),
        )
        .unwrap();
        let Layer::Overlay { media, .. } = &mut p.layers[0] else {
            unreachable!()
        };
        let clip = media.video.as_mut().unwrap();
        clip.path = path.clone();
        clip.fingerprint = Some(proof.fingerprint().clone());
        clip.verification = Some(proof.clone());
        let track = &mut p.tracking.tracks[0];
        track.corrections.clear();
        track.samples = vec![
            Sample {
                confidence: 1.,
                ..Default::default()
            },
            Sample {
                time: 2.,
                confidence: 0.,
                ..Default::default()
            },
            Sample {
                time: 4.,
                confidence: 1.,
                ..Default::default()
            },
        ];
        track.analysis_fingerprint = Some(proof.fingerprint().clone());
        let tid = track.id.clone();
        let owner = p.meta(0).id;
        assert!(crate::tracking::attach_text(
            &mut p, 1, owner, tid, 0., &view, rect
        ));
        let binding = p.meta_mut(1).attachment.as_mut().unwrap();
        binding.min_confidence = 0.5;
        let binding = binding.clone();
        assert_eq!(
            crate::tracking::visible_spans(&p, &binding, [0., 4.]),
            vec![[0., 1.], [3., 4.]]
        );
        for (t, visible) in [(0.9, true), (1.1, false), (2.9, false), (3.1, true)] {
            assert_eq!(evaluated(&p, 1, t, &view).unwrap().is_some(), visible);
        }
        std::fs::write(&path, b"changed source").unwrap();
        assert!(evaluated(&p, 1, 0., &view).unwrap().is_none());
        assert!(crate::tracking::visible_spans(&p, &binding, [0., 4.]).is_empty());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn tracked_path_grips_roundtrip_to_authored_geography() {
        let (mut p, camera, rect) = fixture();
        let view = View::new(&camera, rect.size().into(), false);
        let a = camera.center;
        let b = [a[0] + 0.001, a[1] + 0.001];
        let (owner, track) = (p.meta(0).id, p.tracking.tracks[0].id.clone());
        p.meta_mut(1).model_motion.path =
            Some(crate::motion_path::Path::new(vec![a, b], 0., 4.).unwrap());
        assert!(crate::tracking::attach_text(
            &mut p, 1, owner, track, 0., &view, rect
        ));
        let grip = crate::model_path_edit::grips(&p, 1, 2., &view, rect)
            .into_iter()
            .find(|(g, _)| matches!(g, crate::model_path_edit::Grip::Anchor(0)))
            .unwrap()
            .1;
        let world = to_lonlat(view.unproject((grip - rect.min).into()).unwrap());
        assert!(world[0] > a[0] + 0.0001);
        let raw = crate::model_path_edit::authored_point(&p, 1, 2., &view, world).unwrap();
        assert!(wrap(raw[0] - a[0]).abs() < 1e-7 && (raw[1] - a[1]).abs() < 1e-7);
    }
}
