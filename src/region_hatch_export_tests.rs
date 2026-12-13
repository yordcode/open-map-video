#[test]
#[ignore = "requires GPU and FFmpeg"]
fn moving_hatch_clips_bars_and_glow_to_the_region_in_webm() {
    use crate::{
        geo::{View, to_lonlat},
        project::{Aspect, Camera, CameraStop, Ease, ExitFx, Layer, Region, RegionFx},
    };

    let camera = Camera {
        center: [100.5, 13.75],
        zoom: 13.,
        bearing: 0.,
        pitch: 0.,
    };
    let view = View::new(&camera, [320., 320.], false);
    let ring = |points: [[f32; 2]; 4]| {
        points
            .into_iter()
            .map(|point| to_lonlat(view.unproject(point).unwrap()))
            .collect()
    };
    let outer = ring([[108., 108.], [212., 108.], [212., 212.], [108., 212.]]);
    let mut region = Region::new("Moving hatch".into(), outer);
    region.holes = vec![ring([
        [148., 145.],
        [148., 178.],
        [176., 178.],
        [176., 145.],
    ])];
    region.effect = RegionFx::MovingHatch;
    region.exit = ExitFx::None;
    region.end = 1.2;
    region.border_width = 0.;
    region.fill = [23, 43, 52, 255];
    region.controls = serde_json::from_value(serde_json::json!({
        "hatch_angle": 0., "hatch_speed": 120., "hatch_gap": 36.,
        "moving_hatch": {
            "mode": "Bars", "delay": 0.2, "seconds": 0.15, "bar_width": 48.,
            "colour": [35, 250, 190, 255], "opacity": 0.95, "glow": 0.8
        }
    }))
    .unwrap();
    let mut project = Project {
        duration: 1.2,
        globe: false,
        stops: vec![CameraStop {
            t: 0.,
            hold: 0.,
            ease: Ease::Linear,
            cam: camera,
            style: None,
            labels: None,
            dim: 0.,
            transition: Default::default(),
            zoom_delay: 0.,
            zoom_dur: None, camera_phase: None,
        }],
        layers: vec![Layer::Region(region)],
        export: ExportSettings {
            aspect: Aspect::Square,
            format: Format::WebM,
            ..es_mp4(320, 20)
        },
        ..Default::default()
    };
    project.background.map = false;
    project.background.color = [16, 19, 24, 255];
    project.ensure_ids();
    let dir = tempfile::tempdir().unwrap();
    let rs = test_rs();
    let tiles = TileCache::without_workers(dir.path().join("tiles"));
    let cancel = AtomicBool::new(false);
    let mut gpu = Gpu::new(&rs, [320, 320], &project);
    let frame = |gpu: &mut Gpu, project: &Project, t| {
        render_frame(gpu, project, t, 20, 1, &tiles, &cancel)
            .unwrap()
            .0
    };
    let green = |pixels: &[u8], x: usize, y: usize| pixels[(y * 320 + x) * 4 + 1];
    let delayed = frame(&mut gpu, &project, 0.1);
    let bars = frame(&mut gpu, &project, 0.65);
    let moved = frame(&mut gpu, &project, 0.95);
    assert!(green(&bars, 128, 158) > green(&delayed, 128, 158) + 100);
    for (x, y) in [(162, 158), (100, 158)] {
        assert_eq!(green(&delayed, x, y), green(&bars, x, y));
    }
    assert_eq!(green(&delayed, 128, 158), green(&moved, 128, 158));

    let mut lines = project.clone();
    let Layer::Region(region) = &mut lines.layers[0] else {
        unreachable!()
    };
    region.controls = serde_json::from_value(serde_json::json!({
        "hatch_angle": 0., "hatch_width": 1.5, "hatch_gap": 25.5, "hatch_speed": 0.,
        "moving_hatch": { "mode": "Lines", "colour": [35, 250, 190, 255], "opacity": 1. }
    }))
    .unwrap();
    let thin = frame(&mut gpu, &lines, 0.65);
    for y in [159, 160] {
        assert!(green(&thin, 128, y) > green(&delayed, 128, y) + 10);
    }

    let boundary = frame(&mut gpu, &project, 0.5);
    assert!(crate::timeline::split_layer(&mut project, 0, 0.5));
    assert_eq!(boundary, frame(&mut gpu, &project, 0.5));
    assert_eq!(bars, frame(&mut gpu, &project, 0.65));
    let output = dir.path().join("moving-hatch.webm");
    run(&project, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let pixels = decoded_rgba(&output);
    let stride = 320 * 320 * 4;
    assert_eq!(pixels.len(), 24 * stride);
    for (index, reference) in [(2, delayed), (13, bars), (19, moved)] {
        let encoded = &pixels[index * stride..(index + 1) * stride];
        for x in [128, 162] {
            assert!(green(encoded, x, 158).abs_diff(green(&reference, x, 158)) < 35);
        }
    }
}
