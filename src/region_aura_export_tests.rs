#[test]
#[ignore = "requires GPU and FFmpeg"]
fn aura_bands_respect_multipart_holes_cuts_and_decoded_webm() {
    use crate::geo::{View, to_lonlat};
    use crate::project::{
        Aspect, Camera, CameraStop, Ease, ExitFx, Layer, PolygonPart, Region, RegionFx,
    };
    use serde_json::{Value, json};
    let camera = Camera {
        center: [0., 0.],
        zoom: 9.,
        bearing: 0.,
        pitch: 0.,
    };
    let view = View::new(&camera, [720., 720.], false);
    let ring = |points: &[[f32; 2]]| {
        points
            .iter()
            .map(|&p| to_lonlat(view.unproject(p).unwrap()))
            .collect()
    };
    let mut region = Region::new(
        "Aura".into(),
        ring(&[
            [125., 160.],
            [485., 160.],
            [485., 520.],
            [327., 520.],
            [327., 374.],
            [230., 374.],
            [230., 520.],
            [125., 520.],
        ]),
    );
    region.holes.push(ring(&[
        [224., 240.],
        [329., 240.],
        [329., 324.],
        [224., 324.],
    ]));
    region.parts.push(PolygonPart {
        points: ring(&[[518., 221.], [638., 221.], [638., 370.], [518., 370.]]),
        holes: vec![],
    });
    region.end = 2.5;
    region.effect = RegionFx::Aura;
    region.exit = ExitFx::None;
    region.fill = [61, 76, 96, 255];
    region.border_width = 0.;
    let settings =
        json!({"seconds":0.75,"delay":0.5,"reach":82.,"inward":0.8,"crisp":1.,"breathing":0.55});
    region.controls.aura = Some(serde_json::from_value(settings.clone()).unwrap());
    let mut project = Project {
        duration: 2.5,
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
            ..es_mp4(720, 24)
        },
        ..Default::default()
    };
    project.background.map = false;
    project.background.color = [26, 39, 53, 255];
    project.ensure_ids();
    let variant = |key: &str, value: Value| {
        let mut edited = project.clone();
        let Layer::Region(region) = &mut edited.layers[0] else {
            unreachable!()
        };
        let mut params = settings.clone();
        params[key] = value;
        region.controls.aura = Some(serde_json::from_value(params).unwrap());
        edited
    };
    let dir = tempfile::tempdir().unwrap();
    let project_path = dir.path().join("aura.omv.json");
    crate::project::save(&project, &project_path).unwrap();
    let rebuilt = crate::project::load(&project_path).unwrap();
    let rs = test_rs();
    let tiles = TileCache::without_workers(dir.path().join("tiles"));
    let cancel = AtomicBool::new(false);
    let mut gpu = Gpu::new(&rs, [720, 720], &project);
    let render =
        |gpu: &mut Gpu, p: &Project, t| render_frame(gpu, p, t, 24, 1, &tiles, &cancel).unwrap().0;
    let before = render(&mut gpu, &project, 0.25);
    let rising = render(&mut gpu, &project, 0.75);
    let bright = render(&mut gpu, &project, 1.5);
    let inward_off = render(&mut gpu, &variant("inward", json!(0.)), 1.5);
    let crisp_off = render(&mut gpu, &variant("crisp", json!(0.)), 1.5);
    let red = |frame: &[u8], x: usize, y: usize| frame[(y * 720 + x) * 4];
    for (x, y) in [(108, 250), (270, 248), (237, 440), (497, 270), (643, 298)] {
        let off = red(&before, x, y);
        assert!(
            red(&bright, x, y) > off + 8,
            "missing outside glow at {x},{y}"
        );
        assert_eq!(red(&inward_off, x, y), red(&bright, x, y));
    }
    for (x, y) in [(134, 250), (215, 263), (477, 260), (524, 270)] {
        assert!(
            red(&bright, x, y) > red(&before, x, y) + 12,
            "missing inward glow at {x},{y}"
        );
        assert_eq!(red(&inward_off, x, y), red(&before, x, y));
    }
    assert_eq!(red(&bright, 90, 85), red(&before, 90, 85));
    assert!(red(&bright, 125, 250) > red(&crisp_off, 125, 250));
    assert_ne!(
        bright,
        render(
            &mut gpu,
            &variant("colour", json!([56, 189, 248, 255])),
            1.5
        )
    );
    assert_ne!(
        rising,
        render(&mut gpu, &variant("curve", json!("EaseOut")), 0.75)
    );
    let breathing_down = render(&mut gpu, &project, 2.);
    assert!(red(&bright, 108, 250) > red(&breathing_down, 108, 250));
    assert_ne!(
        breathing_down,
        render(&mut gpu, &variant("speed", json!(0.)), 2.)
    );
    assert_ne!(bright, render(&mut gpu, &variant("reach", json!(20.)), 1.5));
    assert_eq!(bright, render(&mut gpu, &project, 1.5));

    let mut cut = rebuilt.clone();
    assert!(crate::timeline::split_layer(&mut cut, 0, 1.));
    for t in [1., 1.5, 2.] {
        assert_eq!(render(&mut gpu, &project, t), render(&mut gpu, &cut, t));
    }
    let file = dir.path().join("aura.webm");
    run(&cut, &file, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let decoded = decoded_rgba(&file);
    let stride = 720 * 720 * 4;
    assert_eq!(decoded.len(), 60 * stride);
    for (index, frame) in [(6, before), (18, rising), (36, bright.clone())] {
        let encoded = &decoded[index * stride..(index + 1) * stride];
        let delta = encoded
            .iter()
            .zip(frame)
            .map(|(a, b)| u64::from(a.abs_diff(b)))
            .sum::<u64>();
        assert!(
            delta < (3 * stride) as u64,
            "encoded appearance at frame {index}"
        );
    }
    if let Some(path) = std::env::var_os("OMV_REGION_AURA_FIXTURE") {
        image::save_buffer(path, &bright, 720, 720, image::ColorType::Rgba8).unwrap();
    }
}
