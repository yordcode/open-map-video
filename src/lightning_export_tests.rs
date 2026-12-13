#[test]
#[ignore = "requires GPU and FFmpeg"]
fn lightning_clip_flash_branches_and_encoded_double_strike() {
    use crate::lightning::Lightning;
    use crate::project::{Camera, CameraStop, Ease, Layer, Region};
    let camera = Camera {
        center: [0., 0.],
        zoom: 16.,
        pitch: 42.,
        bearing: 15.,
    };
    let mut p = Project {
        duration: 1.,
        ..Default::default()
    };
    p.background.map = false;
    p.stops.push(CameraStop {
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
    });
    p.export = ExportSettings {
        format: Format::WebM,
        aspect: Aspect::Square,
        ..es_mp4(320, 24)
    };
    let mut r = Region::new(
        "Storm".into(),
        vec![
            [-0.008, -0.007],
            [0.008, -0.007],
            [0.008, 0.007],
            [-0.008, 0.007],
        ],
    );
    r.holes.push(vec![
        [-0.002, -0.002],
        [0.002, -0.002],
        [0.002, 0.002],
        [-0.002, 0.002],
    ]);
    let l = Lightning {
        seed: 218,
        interval: 2.4,
        height: 530.,
        width: 5.5,
        softness: 0.12,
        flash: 0.58,
        flash_color: [76, 133, 255],
        color: [251, 213, 250],
        ..Default::default()
    };
    let tick = |t: f32| (24. * t).ceil() / 24.;
    let peak = l.test_time(0., [0., 1.], 0.).unwrap();
    let first = tick(peak);
    let second = tick(peak + 0.175);
    let quiet = peak + 0.13;
    r.end = 1.;
    r.lightning = Some(Box::new(l));
    p.insert_layer(0, Layer::Region(r), Default::default());
    let rs = test_rs();
    let tiles = TileCache::without_workers(std::env::temp_dir());
    let cancel = AtomicBool::new(false);
    let render = |gpu: &mut Gpu, p: &Project, t, fps| {
        render_frame(gpu, p, t, fps, 1, &tiles, &cancel).unwrap().0
    };
    let mut gpu = Gpu::new(&rs, [320, 320], &p);
    let mut hidden = p.clone();
    hidden.meta_mut(0).hidden = true;
    let bg = render(&mut gpu, &hidden, first, 24);
    let diff = |a: &[u8], b: &[u8]| {
        a.iter()
            .zip(b)
            .map(|(a, b)| a.abs_diff(*b) as u64)
            .sum::<u64>()
    };
    let edit = |source: &Project, f: fn(&mut Lightning)| {
        let mut changed = source.clone();
        let Layer::Region(r) = &mut changed.layers[0] else {
            panic!()
        };
        f(r.lightning.as_mut().unwrap());
        changed
    };
    let flash = edit(&p, |l| l.bolt = false);
    let bolt = edit(&p, |l| l.flash = 0.);
    let combined = render(&mut gpu, &p, first, 24);
    let light = render(&mut gpu, &flash, first, 24);
    let branch = render(&mut gpu, &bolt, first, 24);
    let echo = render(&mut gpu, &p, second, 24);
    assert!(diff(&bg, &combined) > 250000 && diff(&bg, &echo) > 120000);
    assert!(
        diff(&combined, &light) > 2500 && diff(&bg, &branch) > 2500,
        "the bolt must contribute visible pixels"
    );
    assert_eq!(bg, render(&mut gpu, &p, quiet, 24));
    assert_eq!(combined, render(&mut gpu, &p, first, 48));
    assert_eq!(
        bg,
        render(&mut gpu, &edit(&p, |l| l.double = false), second, 24)
    );
    assert_eq!(
        combined,
        render(&mut gpu, &edit(&p, |l| l.double = false), first, 24)
    );
    assert_eq!(
        bg,
        render(&mut gpu, &edit(&p, |l| l.brightness = 0.), first, 24)
    );
    assert_eq!(
        bg,
        render(&mut gpu, &edit(&p, |l| l.opacity = 0.), first, 24)
    );
    for camera in [
        camera,
        Camera {
            bearing: 58.,
            center: [0.0007, -0.001],
            ..camera
        },
    ] {
        let mut moved = flash.clone();
        moved.stops[0].cam = camera;
        let frame = render(&mut gpu, &moved, first, 24);
        let view = crate::geo::View::new(&camera, [320., 320.], false);
        for (ll, lit) in [
            ([0., 0.], false),
            ([0.005, 0.003], true),
            ([0.009, 0.001], false),
        ] {
            let [x, y] = view.project(crate::geo::to_world(ll)).unwrap();
            let i = (y as usize * 320 + x as usize) * 4;
            if lit {
                assert!(frame[i + 2] > bg[i + 2] + 16);
            } else {
                assert_eq!(&frame[i..i + 3], &bg[i..i + 3]);
            }
        }
    }
    let dim = render(&mut gpu, &edit(&flash, |l| l.opacity = 0.25), first, 24);
    let faded = render(&mut gpu, &edit(&flash, |l| l.fade_in = 2.), first, 24);
    assert!(diff(&bg, &dim) > 10000 && diff(&bg, &dim) < diff(&bg, &light) / 2);
    assert!(diff(&bg, &faded) > 5000 && diff(&bg, &faded) < diff(&bg, &dim));
    let mut over_photo = p.clone();
    let mut photo = crate::model_attachment::tests::image_layer([24, 64, 27, 255]);
    let Layer::Overlay { media, .. } = &mut photo else {
        unreachable!()
    };
    media.screen = true;
    media.width = 1.;
    media.height = 1.;
    media.fit = crate::media::Fit::Stretch;
    over_photo.insert_layer(1, photo, Default::default());
    over_photo.meta_mut(1).animation_span = Some([-2., 8.]);
    let above = render(&mut gpu, &over_photo, first, 24);
    let Layer::Region(region) = &mut over_photo.layers[0] else {
        unreachable!()
    };
    region.float = false;
    let below = render(&mut gpu, &over_photo, first, 24);
    over_photo.meta_mut(0).hidden = true;
    assert_eq!(below, render(&mut gpu, &over_photo, first, 24));
    assert!(diff(&above, &below) > 100000);
    let mut split = p.clone();
    assert!(crate::timeline::split_layer(&mut split, 0, quiet));
    let split: Project = serde_json::from_str(&serde_json::to_string(&split).unwrap()).unwrap();
    assert_eq!(echo, render(&mut gpu, &split, second, 30));
    let mut trimmed = split.clone();
    assert!(crate::timeline::trim_before(&mut trimmed, quiet));
    assert!(diff(&echo, &render(&mut gpu, &trimmed, second - quiet, 48)) < 100);
    let mut hd = Gpu::new(&rs, [640, 640], &p);
    let big = render(&mut hd, &p, first, 48);
    let down = image::imageops::resize(
        &image::RgbaImage::from_raw(640, 640, big.clone()).unwrap(),
        320,
        320,
        image::imageops::FilterType::Triangle,
    );
    assert!((diff(&combined, down.as_raw()) as f64) / (combined.len() as f64) < 2.);
    image::save_buffer(
        std::env::temp_dir().join("omv-lightning.png"),
        &big,
        640,
        640,
        image::ColorType::Rgba8,
    )
    .unwrap();
    // Alter bolt dimensions, colour and seed separately from the flash.
    for variation in [
        edit(&bolt, |l| l.height *= 0.3),
        edit(&bolt, |l| l.width *= 2.),
        edit(&bolt, |l| l.color = [60, 255, 60]),
        edit(&bolt, |l| l.seed += 1),
    ] {
        assert!(diff(&branch, &render(&mut gpu, &variation, first, 24)) > 800);
    }
    // An optional outline persists between strikes.
    assert!(
        diff(
            &bg,
            &render(&mut gpu, &edit(&p, |l| l.outline = true), quiet, 24)
        ) > 800
    );
    let output = std::env::temp_dir().join(format!("omv-lightning-{}.webm", std::process::id()));
    run(&split, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    assert_eq!(count_frames(&output), 24);
    let frames = decoded_rgba(&output);
    let stride = 320 * 320 * 4;
    assert_eq!(frames.len(), stride * 24);
    for (t, want) in [
        (first, &combined),
        (second, &echo),
        ((quiet * 24.).round() / 24., &bg),
    ] {
        // WebM stores millisecond presentation times, so inspect the export frame by index.
        let index = (t * 24.).round() as usize;
        let decoded = &frames[index * stride..(index + 1) * stride];
        assert!(
            (diff(decoded, want) as f64) / (want.len() as f64) < 2.5,
            "encoded frame at {t}"
        );
        if t == first || t == second {
            assert!(diff(decoded, want) < diff(decoded, &bg) / 3);
        }
    }
    let repeat = output.with_extension("repeat.webm");
    run(&split, &repeat, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    assert!(frames == decoded_rgba(&repeat), "decoded exports differ");
    std::fs::remove_file(repeat).unwrap();
    let mut inspector = Gpu::new(&rs, [390, 900], &p);
    let mut app = crate::app::App::with_tiles(
        &inspector.ctx,
        TileCache::without_workers(std::env::temp_dir()),
    );
    app.project = p.clone();
    app.sel = crate::timeline::Selection::Layer(0);
    let controls = inspector
        .render(|painter, rect, _| {
            let mut root = egui::Ui::new(
                painter.ctx().clone(),
                egui::Id::unique("lightning-controls"),
                egui::UiBuilder::new().max_rect(rect),
            );
            egui::CentralPanel::default()
                .show(&mut root, |ui| crate::inspector::show(ui, &mut app));
        })
        .unwrap();
    assert_eq!(app.project, p);
    image::save_buffer(
        std::env::temp_dir().join("omv-lightning-controls.png"),
        &controls,
        390,
        900,
        image::ColorType::Rgba8,
    )
    .unwrap();
    std::fs::remove_file(output).unwrap();
}
