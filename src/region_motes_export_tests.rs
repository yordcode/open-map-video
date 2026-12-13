#[test]
#[ignore = "requires GPU and FFmpeg"]
fn rising_motes_keep_holes_clear_and_export_at_the_preview_clock() {
    use crate::{
        geo::{View, to_lonlat},
        project::{Aspect, Camera, CameraStop, Ease, ExitFx, Layer, Region, RegionFx},
    };

    let camera = Camera {
        center: [96.2, 16.8],
        zoom: 13.,
        bearing: 0.,
        pitch: 0.,
    };
    let view = View::new(&camera, [320., 320.], false);
    let ring = |points: &[[f32; 2]]| {
        points
            .iter()
            .map(|point| to_lonlat(view.unproject(*point).unwrap()))
            .collect()
    };
    let mut region = Region::new(
        "Rising motes".into(),
        ring(&[
            [100., 100.],
            [220., 100.],
            [220., 220.],
            [188., 220.],
            [188., 170.],
            [164., 170.],
            [164., 220.],
            [100., 220.],
        ]),
    );
    region.holes = vec![ring(&[
        [130., 130.],
        [130., 155.],
        [151., 155.],
        [151., 130.],
    ])];
    region.effect = RegionFx::RisingMotes;
    region.exit = ExitFx::None;
    region.end = 1.2;
    region.border_width = 0.;
    region.fill = [23, 43, 52, 255];
    region.controls = serde_json::from_value(serde_json::json!({
        "mote_count": 180, "mote_size": 7.5, "mote_speed": 2.5,
        "rising_motes": {
            "delay": 0.2, "seconds": 0.15, "height": 115., "sway": 12.,
            "seed": 184, "colour": [35, 250, 190, 255], "brightness": 0.95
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
    let delayed = frame(&mut gpu, &project, 0.1);
    let active = frame(&mut gpu, &project, 0.65);
    let later = frame(&mut gpu, &project, 0.95);
    assert_ne!(active, later);
    let brightest = active
        .as_chunks::<4>()
        .0
        .iter()
        .enumerate()
        .max_by_key(|(_, pixel)| pixel[1])
        .map(|(index, _)| index * 4 + 1)
        .unwrap();
    assert!(active[brightest] > delayed[brightest] + 140);
    for (xs, ys) in [(131..150, 131..154), (165..187, 171..219)] {
        for y in ys {
            for x in xs.clone() {
                let pixel = (y * 320 + x) * 4 + 1;
                assert_eq!(active[pixel], delayed[pixel]);
            }
        }
    }

    assert!(crate::timeline::split_layer(&mut project, 0, 0.5));
    assert_eq!(active, frame(&mut gpu, &project, 0.65));
    let output = dir.path().join("rising-motes.webm");
    run(&project, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let pixels = decoded_rgba(&output);
    let stride = 320 * 320 * 4;
    assert_eq!(pixels.len(), 24 * stride);
    assert!(pixels[13 * stride + brightest].abs_diff(active[brightest]) < 40);
    assert!(pixels[2 * stride + brightest].abs_diff(delayed[brightest]) < 20);
}
