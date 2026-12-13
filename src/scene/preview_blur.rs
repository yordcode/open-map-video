use crate::{
    anim::{blur_times, camera_at},
    project::{Camera, MotionBlur, Project},
};

pub(super) fn cameras(project: &Project, time: f32, camera: Camera) -> Vec<Camera> {
    let count = match project.motion_blur {
        MotionBlur::Off => return Vec::new(),
        MotionBlur::Light => 2,
        MotionBlur::Moderate => 3,
        MotionBlur::Strong => 5,
    };
    if !project.background.map
        || project.stops.len() < 2
        || camera_at(&project.stops, time, camera) != camera
    {
        return Vec::new();
    }
    let samples: Vec<_> = blur_times(time, project.export.output_fps(), count)
        .into_iter()
        .map(|sample| camera_at(&project.stops, sample, camera))
        .collect();
    if samples.iter().all(|sample| *sample == samples[0]) {
        return Vec::new();
    }
    samples
}

/// Composite equal-weight samples with source-over, keeping any existing map below
/// them at its intended opacity during transitions.
pub(super) fn sample_opacity(opacity: f32, index: usize, samples: usize) -> f32 {
    opacity / (samples as f32 - opacity * (samples - index - 1) as f32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::{CameraStop, Ease};

    fn stop(time: f32, longitude: f64, hold: f32) -> CameraStop {
        CameraStop {
            t: time,
            hold,
            ease: Ease::Linear,
            cam: Camera {
                center: [longitude, 16.77],
                zoom: 13.,
                bearing: 0.,
                pitch: 0.,
            },
            style: None,
            labels: None,
            dim: 0.,
            transition: Default::default(),
            zoom_delay: 0.,
            zoom_dur: None,
            camera_phase: None,
        }
    }

    #[test]
    fn exposure_uses_export_shutter_and_leaves_manual_and_held_cameras_sharp() {
        let mut project = Project {
            stops: vec![stop(0., 96.1, 0.5), stop(2., 96.2, 0.)],
            ..Default::default()
        };
        project.background.map = true;
        project.export.fps = 24;
        let fallback = project.stops[0].cam;
        let camera = camera_at(&project.stops, 1., fallback);
        let first = camera_at(&project.stops, 1. - 0.25 / 24., fallback);
        let last = camera_at(&project.stops, 1. + 0.25 / 24., fallback);
        for (mode, count) in [
            (MotionBlur::Light, 2),
            (MotionBlur::Moderate, 3),
            (MotionBlur::Strong, 5),
        ] {
            project.motion_blur = mode;
            let views = cameras(&project, 1., camera);
            assert_eq!(views.len(), count);
            assert_eq!(views[0], first);
            assert_eq!(views[count - 1], last);
        }
        project.export.format = crate::project::Format::Gif;
        project.export.fps = 60;
        assert_eq!(
            cameras(&project, 1., camera)[0],
            camera_at(&project.stops, 1. - 0.25 / 30., fallback)
        );
        assert!(cameras(&project, 0.25, fallback).is_empty());
        assert!(cameras(&project, 3., project.stops[1].cam).is_empty());
        assert!(cameras(&project, 1., fallback).is_empty());
        project.background.map = false;
        assert!(cameras(&project, 1., camera).is_empty());
        project.background.map = true;
        project.motion_blur = MotionBlur::Off;
        assert!(cameras(&project, 1., camera).is_empty());
    }

    #[test]
    fn every_sample_contributes_the_same_weight_even_during_a_dissolve() {
        for opacity in [0., 0.3, 0.8, 1.] {
            for count in [1, 2, 3, 5] {
                let mut below = 1.;
                for index in (0..count).rev() {
                    let alpha = sample_opacity(opacity, index, count);
                    assert!((alpha * below - opacity / count as f32).abs() < 1e-6);
                    below *= 1. - alpha;
                }
                assert!((below - (1. - opacity)).abs() < 1e-6);
            }
        }
    }
}
