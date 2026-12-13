#[test]
#[ignore = "requires GPU and FFmpeg"]
fn marker_zoom_out_scales_the_whole_nameplate_and_survives_export() {
    use crate::{
        marker_badge::{Finish, Label, ShapeKind},
        project::{Aspect, Camera, CameraStop, Ease, Layer, MarkerAnim, MarkerExit},
    };
    let size = [720, 720];
    let fps = 24;
    let mut project = Project {
        duration: 2.0,
        globe: false,
        stops: vec![CameraStop {
            t: 0.,
            hold: 0.,
            ease: Ease::Linear,
            cam: Camera {
                center: [96.16, 16.78],
                zoom: 12.,
                bearing: 10.,
                pitch: 32.,
            },
            style: None,
            labels: None,
            dim: 0.,
            transition: Default::default(),
            zoom_delay: 0.,
            zoom_dur: None, camera_phase: None,
        }],
        export: ExportSettings {
            aspect: Aspect::Square,
            format: Format::WebM,
            ..es_mp4(size[0], fps)
        },
        ..Default::default()
    };
    project.background.map = false;
    project.background.color = [19, 27, 36, 255];
    let mut pin = Layer::new_marker(
        [96.16, 16.78],
        "Yangon Market".into(),
        [245, 48, 19, 255],
        0.,
    );
    if let Layer::Marker {
        size,
        end,
        fade_out,
        exit,
        rotation,
        flat,
        anim,
        badge,
        ..
    } = &mut pin
    {
        *size = 116.;
        *end = Some(2.);
        *fade_out = 1.;
        *exit = Some(MarkerExit::ZoomOut);
        *rotation = 22.;
        *flat = true;
        *anim = MarkerAnim::Pulse;
        badge.label = Label::Nameplate;
        badge.shape = ShapeKind::Shield;
        badge.finish = Finish::Inset;
    }
    project.insert_layer(0, pin, Default::default());
    let dir = tempfile::tempdir().unwrap();
    let tiles = TileCache::without_workers(dir.path().join("tiles"));
    let cancel = AtomicBool::new(false);
    let rs = test_rs();
    let mut gpu = Gpu::new(&rs, size, &project);
    let render = |gpu: &mut Gpu, project: &Project, t| {
        render_frame(gpu, project, t, fps, 1, &tiles, &cancel)
            .unwrap()
            .0
    };
    let halfway = render(&mut gpu, &project, 1.5);
    let mut baked = project.clone();
    if let Layer::Marker { exit, scale, .. } = &mut baked.layers[0] {
        *exit = Some(MarkerExit::None);
        *scale = 0.5;
    }
    assert_eq!(render(&mut gpu, &baked, 1.5), halfway);
    if let Layer::Marker { scale, .. } = &mut baked.layers[0] {
        *scale = 1.;
    }
    let full = render(&mut gpu, &baked, 1.5);
    let pixels_mask = |image: &[u8]| {
        image
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[0] > 140 && p[0].saturating_sub(p[1]) > 85)
            .count()
    };
    assert!(pixels_mask(&halfway) > 120);
    assert!(pixels_mask(&halfway) < pixels_mask(&full) / 2);
    assert_eq!(pixels_mask(&render(&mut gpu, &project, 2.)), 0);

    assert!(crate::timeline::split_layer(&mut project, 0, 1.2));
    let saved = dir.path().join("pin-zoom.omv.json");
    crate::project::save(&project, &saved).unwrap();
    let mut project = crate::project::load(&saved).unwrap();
    assert_eq!(render(&mut gpu, &project, 1.5), halfway);

    // Measure the solid badge across decoded frames independently of pulse-ring phase.
    for layer in &mut project.layers {
        if let Layer::Marker { anim, .. } = layer {
            *anim = MarkerAnim::None;
        }
    }
    let output = dir.path().join("pin-zoom.webm");
    assert!(
        run(&project, &output, &rs, &tiles, &AtomicU32::new(0), &cancel)
            .unwrap()
            .is_empty()
    );
    let decoded = decoded_rgba(&output);
    let stride = (size[0] * size[1] * 4) as usize;
    let decoded_area = |index: usize| pixels_mask(&decoded[index * stride..(index + 1) * stride]);
    let (full, halfway, near_end) = (decoded_area(24), decoded_area(36), decoded_area(45));
    assert!(full > 400, "Full marker has only {full} encoded pixels");
    let fraction = halfway as f32 / full as f32;
    assert!(
        (0.17..0.35).contains(&fraction),
        "Half-scale area fraction {fraction}"
    );
    assert!(
        near_end < halfway / 5,
        "Marker remains visible near the end"
    );
}
