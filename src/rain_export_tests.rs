#[test]
#[ignore = "requires GPU and FFmpeg"]
fn rain_preview_seek_layers_resolution_and_encoded_frames() {
    use crate::project::{Camera, CameraStop, Ease, Layer, Region};
    use crate::rain::Rain;
    let camera = Camera {
        center: [0., 0.],
        zoom: 16.,
        bearing: 0.,
        pitch: 24.,
    };
    let mut project = Project {
        duration: 1.,
        ..Default::default()
    };
    project.background.map = false;
    project.stops.push(CameraStop {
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
    project.export = ExportSettings {
        format: Format::WebM,
        aspect: Aspect::Square,
        ..es_mp4(320, 10)
    };
    let mut area = Region::new(
        "Rain".into(),
        vec![
            [-0.008, -0.008],
            [0.008, -0.008],
            [0.008, 0.008],
            [-0.008, 0.008],
        ],
    );
    area.holes = vec![vec![
        [-0.002, -0.002],
        [-0.002, 0.002],
        [0.002, 0.002],
        [0.002, -0.002],
    ]];
    area.rain = Some(Box::new(Rain {
        seed: 93,
        height: 210.,
        haze: 0.2,
        core: 0.,
        depth: 0.2,
        width: 2.8,
        length: 0.28,
        wind: 55.,
        intensity: 1.,
        fade_in: 0.2,
        fade_out: 0.2,
        ..Default::default()
    }));
    area.end = 1.;
    project.insert_layer(0, Layer::Region(area), Default::default());
    let rs = test_rs();
    let tiles = TileCache::without_workers(std::env::temp_dir());
    let cancel = AtomicBool::new(false);
    let render = |gpu: &mut Gpu, p: &Project, t, fps| {
        render_frame(gpu, p, t, fps, 1, &tiles, &cancel).unwrap().0
    };
    let mut hidden = project.clone();
    hidden.meta_mut(0).hidden = true;
    let mut gpu = Gpu::new(&rs, [320, 320], &project);
    let bg = render(&mut gpu, &hidden, 0.4, 10);
    let diff = |a: &[u8], b: &[u8]| {
        a.iter()
            .zip(b)
            .map(|(a, b)| a.abs_diff(*b) as u64)
            .sum::<u64>()
    };
    let before = render(&mut gpu, &project, 0.4, 10);
    let next = render(&mut gpu, &project, 0.5, 10);
    assert!(diff(&before, &next) > 20000);
    assert_eq!(before, render(&mut gpu, &project, 0.4, 30));
    assert_eq!(bg, render(&mut gpu, &project, 0., 10));
    assert_eq!(bg, render(&mut gpu, &project, 1., 10));
    assert!(diff(&bg, &render(&mut gpu, &project, 0.03, 10)) < diff(&bg, &before) / 2);
    let mut split = project.clone();
    assert!(crate::timeline::split_layer(&mut split, 0, 0.4));
    assert_eq!(before, render(&mut gpu, &split, 0.4, 10));
    let reopened: Project = serde_json::from_str(&serde_json::to_string(&split).unwrap()).unwrap();
    assert_eq!(next, render(&mut gpu, &reopened, 0.5, 10));
    let mut large = Gpu::new(&rs, [640, 640], &project);
    let big = render(&mut large, &project, 0.4, 30);
    for (pixels, size) in [(&before, 320usize), (&big, 640)] {
        let pixel = |x: usize, y: usize| &pixels[(y * size + x) * 4..(y * size + x) * 4 + 3];
        assert_eq!(pixel(size / 2, size / 2), &bg[..3], "hole must be clear");
        assert_eq!(pixel(2, 2), &bg[..3], "outside must be clear");
        assert!(
            pixels
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|p| p[2] > 120)
                .count()
                > size
        );
    }
    let down = image::imageops::resize(
        &image::RgbaImage::from_raw(640, 640, big.clone()).unwrap(),
        320,
        320,
        image::imageops::FilterType::Triangle,
    );
    assert!((diff(&before, down.as_raw()) as f64) / (before.len() as f64) < 3.);
    image::save_buffer(
        std::env::temp_dir().join("omv-rain.png"),
        &big,
        640,
        640,
        image::ColorType::Rgba8,
    )
    .unwrap();
    let mut moved = project.clone();
    moved.stops[0].cam = Camera {
        center: [0.002, 0.001],
        bearing: 51.,
        pitch: 34.,
        ..camera
    };
    let moved_pixels = render(&mut gpu, &moved, 0.4, 10);
    let v = crate::geo::View::new(&moved.stops[0].cam, [320., 320.], false);
    for (point, inside) in [([0., 0.], false), ([0.005, 0.004], true)] {
        let [x, y] = v.project(crate::geo::to_world(point)).unwrap();
        let i = (y as usize * 320 + x as usize) * 4;
        if inside {
            assert!(moved_pixels[i + 2] > bg[i + 2] + 10);
        } else {
            assert_eq!(&moved_pixels[i..i + 4], &bg[i..i + 4]);
        }
    }
    assert!(diff(&moved_pixels, &before) > 100000);
    let mut haze_check = project.clone();
    let Layer::Region(region) = &mut haze_check.layers[0] else {
        panic!()
    };
    let settings = region.rain.as_mut().unwrap();
    settings.intensity = 0.;
    settings.haze = 0.7;
    let feathered = render(&mut gpu, &haze_check, 0.4, 10);
    let Layer::Region(region) = &mut haze_check.layers[0] else {
        panic!()
    };
    region.rain.as_mut().unwrap().softness = 0.;
    let hard = render(&mut gpu, &haze_check, 0.4, 10);
    assert!(diff(&feathered, &hard) > 10000);
    let Layer::Region(region) = &mut haze_check.layers[0] else {
        panic!()
    };
    region.rain.as_mut().unwrap().opacity = 0.;
    assert_eq!(bg, render(&mut gpu, &haze_check, 0.4, 10));
    let mut inspector = Gpu::new(&rs, [390, 1100], &project);
    let mut app = crate::app::App::with_tiles(
        &inspector.ctx,
        TileCache::without_workers(std::env::temp_dir()),
    );
    app.project = project.clone();
    app.sel = crate::timeline::Selection::Layer(0);
    let controls = inspector
        .render(|p, rect, _| {
            let mut root = egui::Ui::new(
                p.ctx().clone(),
                egui::Id::unique("rain-controls"),
                egui::UiBuilder::new().max_rect(rect),
            );
            egui::CentralPanel::default()
                .show(&mut root, |ui| crate::inspector::show(ui, &mut app));
        })
        .unwrap();
    assert_eq!(project, app.project);
    image::save_buffer(
        std::env::temp_dir().join("omv-rain-controls.png"),
        &controls,
        390,
        1100,
        image::ColorType::Rgba8,
    )
    .unwrap();
    let mut cover = project.clone();
    let mut block = Region::new(
        "Cover".into(),
        vec![
            [-0.018, -0.018],
            [0.018, -0.018],
            [0.018, 0.018],
            [-0.018, 0.018],
        ],
    );
    block.fill = [120, 5, 16, 255];
    block.effect_dur = 0.;
    block.end = 2.;
    cover.insert_layer(1, Layer::Region(block), Default::default());
    let covered = render(&mut gpu, &cover, 0.4, 10);
    cover.meta_mut(0).hidden = true;
    assert_eq!(covered, render(&mut gpu, &cover, 0.4, 10));
    cover.meta_mut(0).hidden = false;
    cover.swap_layers(0, 1);
    assert!(diff(&covered, &render(&mut gpu, &cover, 0.4, 10)) > 100000);
    let output = std::env::temp_dir().join(format!("omv-rain-{}.webm", std::process::id()));
    run(&project, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    assert_eq!(count_frames(&output), 10);
    let decoded = crate::video::decode_frame(&output, 0.4, 640, &cancel).unwrap();
    assert_eq!(decoded.dimensions(), (320, 320));
    assert!((diff(&before, decoded.as_raw()) as f64) / (before.len() as f64) < 4.);
    assert!(diff(decoded.as_raw(), &before) < diff(decoded.as_raw(), &next));
    std::fs::remove_file(output).unwrap();

    let mut full = project.clone();
    let Layer::Region(region) = &mut full.layers[0] else {
        panic!()
    };
    region.holes.clear();
    region.points = (0..2048)
        .map(|i| {
            let (s, c) = (i as f64 * std::f64::consts::TAU / 2048.).sin_cos();
            [c * 0.008, s * 0.008]
        })
        .collect();
    region.rain.as_mut().unwrap().outline = true;
    let mut hd = Gpu::new(&rs, [1920, 1080], &full);
    let mut times = vec![];
    for n in 0..13 {
        let start = std::time::Instant::now();
        std::hint::black_box(render(&mut hd, &full, 0.4 + n as f32 / 60., 60));
        let elapsed = start.elapsed();
        if n == 0 {
            println!(
                "First 1080p rain frame, including field and texture preparation and GPU readback: {elapsed:?}"
            );
        } else {
            times.push(elapsed);
        }
    }
    times.sort();
    println!(
        "12 cached 1080p rain frames, including render and GPU readback: median {:?}, max {:?}",
        times[6], times[11]
    );
}

#[test]
#[ignore = "requires GPU and FFmpeg"]
fn weather_haze_and_ground_flash_clip_at_the_globe_horizon_in_webm() {
    use crate::{
        geo::{View, to_world},
        lightning::Lightning,
        project::{Camera, CameraStop, Ease, Layer, Region},
        rain::Rain,
    };
    let camera = Camera {
        center: [0., 0.],
        zoom: 4.,
        bearing: 0.,
        pitch: 0.,
    };
    let mut r = Region::new(
        "Storm at the horizon".into(),
        vec![[18., -27.], [105., -27.], [105., 27.], [18., 27.]],
    );
    r.holes
        .push(vec![[31., -7.], [43., -7.], [43., 7.], [31., 7.]]);
    r.end = 1.;
    let mut rain = r.clone();
    rain.rain = Some(Box::new(Rain {
        intensity: 0.,
        opacity: 1.,
        haze: 0.62,
        color: [32, 140, 248],
        softness: 0.28,
        outline: true,
        fade_in: 0.,
        fade_out: 0.,
        ..Default::default()
    }));
    let lightning = Lightning {
        seed: 218,
        opacity: 1.,
        brightness: 2.,
        flash: 1.,
        flash_color: [250, 42, 38],
        softness: 0.28,
        bolt: false,
        double: false,
        fade_in: 0.,
        fade_out: 0.,
        ..Default::default()
    };
    let tick = (lightning.test_time(0., [0., 1.], 0.).unwrap() * 24.).ceil() as usize;
    r.lightning = Some(Box::new(lightning));
    let mut p = Project {
        duration: 1.,
        globe: true,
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
        export: ExportSettings {
            format: Format::WebM,
            ..es_mp4(540, 24)
        },
        ..Default::default()
    };
    let bg = [24, 27, 31];
    p.background.map = false;
    p.background.color = [bg[0], bg[1], bg[2], 255];
    p.insert_layer(0, Layer::Region(rain), Default::default());
    p.insert_layer(1, Layer::Region(r), Default::default());

    let dir = tempfile::tempdir().unwrap();
    let rs = test_rs();
    let tiles = TileCache::without_workers(dir.path().join("tiles"));
    let cancel = AtomicBool::new(false);
    let size = p.export.size();
    let view = View::new(&camera, size.map(|n| n as f32), true);
    let (center, radius) = view.globe_disc().unwrap();
    let point = |location| view.project(to_world(location)).unwrap();
    let rim = [center[0] + radius - 2., center[1]];
    let pixel = |frame: &[u8], [x, y]: [f32; 2]| {
        let start = (y.round() as usize * size[0] as usize + x.round() as usize) * 4;
        [frame[start], frame[start + 1], frame[start + 2]]
    };
    let check = |frame: &[u8], flash: bool| {
        let interior = pixel(frame, point([53., 0.]));
        let at_limb = pixel(frame, rim);
        if flash {
            assert!(
                interior[0] > 130 && at_limb[0] > 130 && at_limb[0] > at_limb[2],
                "flash {interior:?} {at_limb:?}"
            );
        } else {
            assert!(
                interior[2] > 125 && at_limb[2] > 125 && at_limb[2] < 225,
                "haze at the limb {interior:?} {at_limb:?}"
            );
            let authored_edge = pixel(frame, point([20., 0.]));
            assert!(
                authored_edge[2] + 20 < interior[2],
                "authored edge feathers {authored_edge:?}"
            );
        }
        for location in [point([36., 0.]), [center[0] + radius + 4., center[1]]] {
            let actual = pixel(frame, location);
            assert!(
                actual.iter().zip(bg).all(|(a, b)| a.abs_diff(b) < 14),
                "clear area {actual:?}"
            );
        }
    };

    let mut gpu = Gpu::new(&rs, size, &p);
    let render = |gpu: &mut Gpu, t| render_frame(gpu, &p, t, 24, 1, &tiles, &cancel).unwrap().0;
    let quiet = render(&mut gpu, 0.75);
    let flash = render(&mut gpu, tick as f32 / 24.);
    check(&quiet, false);
    check(&flash, true);

    let output = dir.path().join("weather-horizon.webm");
    run(&p, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let decoded = decoded_rgba(&output);
    let frames = decoded.chunks_exact(flash.len()).collect::<Vec<_>>();
    assert_eq!(frames.len(), 24);
    check(frames[18], false);
    check(frames[tick], true);
    if let Some(path) = std::env::var_os("OMV_WEATHER_HORIZON_FIXTURE") {
        image::save_buffer(path, &quiet, size[0], size[1], image::ColorType::Rgba8).unwrap();
    }
}

#[test]
#[ignore = "requires GPU and FFmpeg"]
fn raised_rain_and_lightning_show_only_the_visible_streaks_above_the_globe() {
    use crate::{
        geo::{View, to_world},
        lightning::Lightning,
        project::{Camera, CameraStop, Ease, Layer, Region},
        rain::Rain,
    };

    let camera = Camera {
        center: [0., 0.],
        zoom: 4.,
        bearing: 0.,
        pitch: 0.,
    };
    let mut p = Project {
        duration: 1.,
        globe: true,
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
        export: ExportSettings {
            format: Format::WebM,
            ..es_mp4(720, 24)
        },
        ..Default::default()
    };
    p.background.map = false;
    p.background.color = [21, 24, 27, 255];
    let area = |name: &str, south, north| {
        Region::new(
            name.into(),
            vec![[74.8, south], [75.4, south], [75.4, north], [74.8, north]],
        )
    };
    let mut rain = area("Rain above the limb", -9., -4.);
    rain.end = 1.;
    rain.rain = Some(Box::new(Rain {
        height: 100_000.,
        intensity: 0.4,
        width: 5.,
        length: 0.55,
        color: [29, 93, 250],
        core: 0.,
        depth: 0.,
        slant: 0.,
        haze: 0.,
        softness: 0.,
        opacity: 1.,
        splashes: false,
        outline: false,
        fade_in: 0.,
        fade_out: 0.,
        ..Default::default()
    }));
    let mut bolt = area("Bolt above the limb", 4., 8.);
    bolt.end = 1.;
    let lightning = Lightning {
        seed: 218,
        height: 100_000.,
        width: 6.,
        brightness: 1.8,
        color: [245, 71, 43],
        flash: 0.,
        fade_in: 0.,
        fade_out: 0.,
        double: false,
        ..Default::default()
    };
    let strike = (lightning.test_time(0., [0., 1.], 0.).unwrap() * 24.).ceil() as usize;
    bolt.lightning = Some(Box::new(lightning));
    let size = p.export.size();
    let view = View::new(&camera, size.map(|n| n as f32), true);
    assert!(
        rain.points
            .iter()
            .chain(&bolt.points)
            .all(|&p| view.project(to_world(p)).is_none())
    );
    p.insert_layer(0, Layer::Region(rain), Default::default());
    p.insert_layer(1, Layer::Region(bolt), Default::default());

    let (center, radius) = view.globe_disc().unwrap();
    let check = |frame: &[u8], active: bool| {
        let (mut blue, mut red, mut leaked) = (0, 0, 0);
        for (i, [r, g, b, _]) in frame.as_chunks::<4>().0.iter().copied().enumerate() {
            let x = (i % size[0] as usize) as f32 + 0.5 - center[0];
            let y = (i / size[0] as usize) as f32 + 0.5 - center[1];
            if x < radius - 35. || y.abs() > 80. {
                continue;
            }
            let dist = x.hypot(y);
            let is_red = r > 110 && r.saturating_sub(b) > 55;
            let is_blue = b > 125 && b.saturating_sub(r.max(g)) > 65;
            if dist > radius + 1. {
                red += usize::from(is_red && y < -5.);
                blue += usize::from(is_blue && y > 5.);
            }
            if dist < radius - 6. && (is_red || is_blue) {
                leaked += 1;
            }
        }
        assert!(blue >= 10, "blue rain above the horizon: {blue}");
        assert_eq!(red >= 5, active, "red bolt above the horizon: {red}");
        assert_eq!(
            leaked, 0,
            "the near side of the globe occludes the lower streaks"
        );
    };

    let dir = tempfile::tempdir().unwrap();
    let rs = test_rs();
    let tiles = TileCache::without_workers(dir.path().join("tiles"));
    let cancel = AtomicBool::new(false);
    let mut gpu = Gpu::new(&rs, size, &p);
    let render = |gpu: &mut Gpu, frame| {
        render_frame(gpu, &p, frame as f32 / 24., 24, 1, &tiles, &cancel)
            .unwrap()
            .0
    };
    let quiet = render(&mut gpu, 18);
    let storm = render(&mut gpu, strike);
    if let Some(path) = std::env::var_os("OMV_RAISED_WEATHER_FIXTURE") {
        image::save_buffer(path, &storm, size[0], size[1], image::ColorType::Rgba8).unwrap();
    }
    check(&quiet, false);
    check(&storm, true);
    let output = dir.path().join("raised-weather.webm");
    run(&p, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let decoded = decoded_rgba(&output);
    let n = storm.len();
    assert_eq!(decoded.len(), 24 * n);
    check(&decoded[18 * n..19 * n], false);
    check(&decoded[strike * n..(strike + 1) * n], true);
}
