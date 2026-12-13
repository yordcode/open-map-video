#[test]
#[ignore = "requires GPU and FFmpeg"]
fn light_sweep_respects_the_region_mask_and_exports_the_cut() {
    use crate::{
        geo::{View, to_lonlat},
        project::{Aspect, Camera, CameraStop, Ease, ExitFx, Layer, Region, RegionFx},
    };
    let camera = Camera {
        center: [96.16, 16.78],
        zoom: 13.,
        bearing: 0.,
        pitch: 0.,
    };
    let view = View::new(&camera, [320., 320.], false);
    let ring = |points: &[[f32; 2]]| {
        points
            .iter()
            .map(|&point| to_lonlat(view.unproject(point).unwrap()))
            .collect()
    };
    let mut region = Region::new(
        "Light sweep".into(),
        ring(&[
            [72., 64.],
            [248., 64.],
            [248., 255.],
            [160., 255.],
            [160., 185.],
            [72., 185.],
        ]),
    );
    region.holes.push(ring(&[
        [120., 110.],
        [120., 155.],
        [180., 155.],
        [180., 110.],
    ]));
    region.fill = [22, 32, 47, 255];
    region.border_width = 0.;
    region.effect = RegionFx::LightSweep;
    region.exit = ExitFx::None;
    region.end = 1.6;
    region.controls.sweep_angle = 180.;
    region.controls.sweep_width = 22.;
    region.controls.sweep_seconds = 1.;
    region.controls.sweep_brightness = 1.;
    region.controls.light_sweep = Some(
        serde_json::from_value(serde_json::json!({
            "delay": 0.3, "colour": [20,240,174,255], "ease": "Linear", "repeat": false, "count": 1
        }))
        .unwrap(),
    );

    let mut project = Project {
        duration: 1.6,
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
    project.background.color = [15, 18, 26, 255];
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
    let delayed = frame(&mut gpu, &project, 0.2);
    let over_hole = frame(&mut gpu, &project, 0.7);
    let over_notch = frame(&mut gpu, &project, 1.05);
    assert!(green(&over_hole, 99, 137) > green(&delayed, 99, 137) + 100);
    assert_eq!(green(&over_hole, 148, 137), green(&delayed, 148, 137));
    assert!(green(&over_notch, 205, 216) > green(&delayed, 205, 216) + 100);
    assert_eq!(green(&over_notch, 100, 216), green(&delayed, 100, 216));
    assert_eq!(delayed, frame(&mut gpu, &project, 1.4));

    let mut split = project.clone();
    assert!(crate::timeline::split_layer(&mut split, 0, 0.7));
    assert_eq!(over_hole, frame(&mut gpu, &split, 0.7));
    assert_eq!(over_notch, frame(&mut gpu, &split, 1.05));

    let output = dir.path().join("sweep.webm");
    run(&split, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let pixels = decoded_rgba(&output);
    let stride = 320 * 320 * 4;
    assert_eq!(pixels.len(), 32 * stride);
    for (index, x, y, reference) in [
        (4, 99, 137, delayed),
        (14, 99, 137, over_hole),
        (21, 205, 216, over_notch),
    ] {
        let encoded = &pixels[index * stride..(index + 1) * stride];
        assert!(green(encoded, x, y).abs_diff(green(&reference, x, y)) < 28);
    }
}
