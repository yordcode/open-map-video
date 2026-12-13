#[test]
#[ignore = "requires GPU and FFmpeg"]
fn neon_outline_reveal_and_trail_survive_cuts_and_webm() {
    use crate::{
        geo::{View, to_lonlat},
        project::{Aspect, Camera, CameraStop, Ease, ExitFx, Layer, Region, RegionFx},
    };
    let bounds = [320., 320.];
    let camera = Camera {
        center: [100.5, 13.75],
        zoom: 13.,
        bearing: 0.,
        pitch: 0.,
    };
    let view = View::new(&camera, bounds, false);
    let map_ring = |points: &[[f32; 2]]| {
        points
            .iter()
            .map(|&point| to_lonlat(view.unproject(point).unwrap()))
            .collect()
    };
    let mut region = Region::new(
        "Neon region".into(),
        map_ring(&[
            [72., 64.],
            [248., 64.],
            [248., 248.],
            [164., 248.],
            [164., 186.],
            [72., 186.],
        ]),
    );
    region.holes.push(map_ring(&[
        [110., 110.],
        [110., 155.],
        [143., 155.],
        [143., 110.],
    ]));
    region.fill = [0; 4];
    region.border_width = 0.;
    region.neon_color = Some([14, 255, 190, 255]);
    region.effect = RegionFx::NeonOutline;
    region.exit = ExitFx::None;
    region.end = 2.4;
    region.controls.neon_outline = Some(
        serde_json::from_value(serde_json::json!({
            "delay": 0.3, "seconds": 0.8, "width": 10.0, "ease": "Linear",
            "trail": true, "seconds_per_lap": 1.0, "trail_length": 0.2
        }))
        .unwrap(),
    );
    let mut project = Project {
        duration: 2.4,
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
            ..es_mp4(320, 10)
        },
        ..Default::default()
    };
    project.background.map = false;
    project.background.color = [17, 23, 31, 255];
    project.ensure_ids();
    let dir = tempfile::tempdir().unwrap();
    let rs = test_rs();
    let tiles = TileCache::without_workers(dir.path().join("tiles"));
    let cancel = AtomicBool::new(false);
    let mut gpu = Gpu::new(&rs, [320, 320], &project);
    let frame = |gpu: &mut Gpu, project: &Project, t| {
        render_frame(gpu, project, t, 10, 1, &tiles, &cancel)
            .unwrap()
            .0
    };
    let green = |pixels: &[u8], x: usize, y: usize| {
        (y - 2..=y + 2)
            .map(|row| pixels[(row * 320 + x) * 4 + 1])
            .max()
            .unwrap()
    };
    let delay = frame(&mut gpu, &project, 0.2);
    let drawing = frame(&mut gpu, &project, 0.7);
    let trail = frame(&mut gpu, &project, 1.3);
    let next = frame(&mut gpu, &project, 1.6);
    assert!(green(&drawing, 122, 64) > green(&delay, 122, 64) + 60);
    assert_eq!(green(&drawing, 214, 248), green(&delay, 214, 248));
    assert!(green(&trail, 214, 248) > green(&delay, 214, 248) + 60);
    assert_eq!(green(&trail, 125, 130), green(&delay, 125, 130));
    assert_ne!(trail, next);

    let mut split = project.clone();
    assert!(crate::timeline::split_layer(&mut split, 0, 1.3));
    assert_eq!(trail, frame(&mut gpu, &split, 1.3));
    assert_eq!(next, frame(&mut gpu, &split, 1.6));

    let output = dir.path().join("neon.webm");
    run(&split, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let pixels = decoded_rgba(&output);
    let stride = 320 * 320 * 4;
    assert_eq!(pixels.len(), 24 * stride);
    for (index, x, y, reference) in [
        (2, 122, 64, delay),
        (7, 122, 64, drawing),
        (13, 214, 248, trail),
    ] {
        let encoded = &pixels[index * stride..(index + 1) * stride];
        assert!(green(encoded, x, y).abs_diff(green(&reference, x, y)) < 32);
    }
}
