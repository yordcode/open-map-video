#[test]
#[ignore = "requires GPU and FFmpeg"]
fn clouds_seek_shadow_flash_and_encoded_weather_frames() {
    use crate::clouds::{Clouds, Form};
    use crate::lightning::Lightning;
    use crate::project::{Aspect, Camera, CameraStop, Ease, Layer, Region};
    let camera = Camera {
        center: [0., 0.],
        zoom: 16.,
        pitch: 36.,
        bearing: 11.,
    };
    let mut project = Project {
        duration: 1.,
        ..Default::default()
    };
    project.background.map = false;
    project.background.color = [66, 106, 91, 255];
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
        aspect: Aspect::Square,
        format: Format::WebM,
        ..es_mp4(320, 24)
    };
    let mut r = Region::new(
        "Clouds".into(),
        vec![
            [-0.008, -0.008],
            [0.008, -0.008],
            [0.008, 0.008],
            [-0.008, 0.008],
        ],
    );
    r.holes = vec![vec![
        [-0.0016, -0.0016],
        [0.0016, -0.0016],
        [0.0016, 0.0016],
        [-0.0016, 0.0016],
    ]];
    let settings = Clouds {
        seed: 124,
        form: Form::Cumulus,
        count: 27,
        altitude: 130.,
        size: 470.,
        speed: 95.,
        direction: 90.,
        density: 0.94,
        color: [226, 231, 242],
        flashes: 1.,
        interval: 2.,
        fade_in: 0.,
        fade_out: 0.,
        ..Default::default()
    };
    r.clouds = Some(Box::new(settings.clone()));
    r.end = 1.;
    project.insert_layer(0, Layer::Region(r), Default::default());
    project.sun.azimuth = 55.;
    project.sun.elevation = 48.;
    let rs = test_rs();
    let tiles = TileCache::without_workers(std::env::temp_dir());
    let cancel = AtomicBool::new(false);
    let render = |gpu: &mut Gpu, p: &Project, t, fps| {
        render_frame(gpu, p, t, fps, 1, &tiles, &cancel).unwrap().0
    };
    let edit = |p: &Project, f: fn(&mut Clouds)| {
        let mut p = p.clone();
        let Layer::Region(r) = &mut p.layers[0] else {
            panic!()
        };
        f(r.clouds.as_mut().unwrap());
        p
    };
    let diff = |a: &[u8], b: &[u8]| {
        a.iter()
            .zip(b)
            .map(|(a, b)| a.abs_diff(*b) as u64)
            .sum::<u64>()
    };
    let mut gpu = Gpu::new(&rs, [320, 320], &project);
    let mut hidden = project.clone();
    hidden.meta_mut(0).hidden = true;
    let bg = render(&mut gpu, &hidden, 0.5, 24);
    let l = Lightning {
        seed: settings.seed,
        interval: settings.interval,
        ..Default::default()
    };
    let peak = l.test_time(0., [0., 1.], 0.).unwrap();
    let tick = |t: f32| (24. * t).ceil() / 24.;
    let first = tick(peak);
    let echo = tick(peak + 0.175);
    let before = render(&mut gpu, &project, first, 24);
    let after = render(&mut gpu, &project, echo, 24);
    let unlit = edit(&project, |c| c.flashes = 0.);
    assert!(diff(&bg, &before) > 180000);
    assert!(
        diff(&before, &render(&mut gpu, &unlit, first, 24)) > 500,
        "first flash"
    );
    assert!(
        diff(&after, &render(&mut gpu, &unlit, echo, 24)) > 200,
        "echo"
    );
    assert_eq!(before, render(&mut gpu, &project, first, 48));
    let quiet = peak + 0.13;
    assert_eq!(
        render(&mut gpu, &project, quiet, 24),
        render(&mut gpu, &unlit, quiet, 48)
    );
    assert_eq!(
        bg,
        render(&mut gpu, &edit(&project, |c| c.opacity = 0.), first, 24)
    );
    assert_eq!(
        bg,
        render(&mut gpu, &edit(&project, |c| c.density = 0.), first, 24)
    );
    for changed in [
        edit(&unlit, |c| c.count = 4),
        edit(&unlit, |c| c.size = 75.),
        edit(&unlit, |c| c.speed = 0.),
        edit(&unlit, |c| c.direction = 200.),
        edit(&unlit, |c| c.altitude = 0.),
        edit(&unlit, |c| c.color = [200, 70, 75]),
        edit(&unlit, |c| c.shadow = 0.),
        edit(&unlit, |c| c.form = Form::Wisps),
        edit(&unlit, |c| c.softness = 1.),
    ] {
        assert!(
            diff(
                &render(&mut gpu, &changed, 0.7, 24),
                &render(&mut gpu, &unlit, 0.7, 24)
            ) > 500
        );
    }
    let body = edit(&unlit, |c| {
        c.shadow = 0.;
        c.speed = 0.;
    });
    assert_eq!(
        render(&mut gpu, &body, 0.1, 24),
        render(&mut gpu, &body, 0.6, 48)
    );
    let mut top = body.clone();
    top.stops[0].cam.pitch = 0.;
    let top = edit(&top, |c| c.altitude = 0.);
    let pixels = render(&mut gpu, &top, 0.5, 24);
    let i = (160 * 320 + 160) * 4;
    assert_eq!(pixels[i..i + 3], bg[i..i + 3], "center of hole");
    let mut moved = project.clone();
    moved.stops[0].cam.bearing += 46.;
    moved.stops[0].cam.center = [0.001, -0.0005];
    assert!(diff(&before, &render(&mut gpu, &moved, first, 24)) > 100000);
    let mut reverse = project.clone();
    reverse.sun.azimuth += 180.;
    let reverse_pixels = render(&mut gpu, &reverse, first, 24);
    assert!(diff(&reverse_pixels, &before) > 20000);
    let no_shadow = edit(&project, |c| c.shadow = 0.);
    let reverse_no_shadow = edit(&reverse, |c| c.shadow = 0.);
    assert_eq!(
        render(&mut gpu, &reverse_no_shadow, first, 24),
        render(&mut gpu, &no_shadow, first, 24)
    );
    let mut split = project.clone();
    assert!(crate::timeline::split_layer(&mut split, 0, quiet));
    let split: Project = serde_json::from_str(&serde_json::to_string(&split).unwrap()).unwrap();
    assert_eq!(after, render(&mut gpu, &split, echo, 48));
    let mut cut = split.clone();
    assert!(crate::timeline::trim_before(&mut cut, quiet));
    let shifted = render(&mut gpu, &cut, echo - quiet, 24);
    assert!(diff(&after, &shifted) < 300);
    let mut hd = Gpu::new(&rs, [640, 640], &project);
    let big = render(&mut hd, &project, first, 48);
    let small = image::imageops::resize(
        &image::RgbaImage::from_raw(640, 640, big.clone()).unwrap(),
        320,
        320,
        image::imageops::FilterType::Triangle,
    );
    assert!((diff(&before, small.as_raw()) as f64) / (before.len() as f64) < 2.);
    image::save_buffer(
        std::env::temp_dir().join("omv-clouds.png"),
        &big,
        640,
        640,
        image::ColorType::Rgba8,
    )
    .unwrap();
    let output = std::env::temp_dir().join(format!("omv-clouds-{}.webm", std::process::id()));
    run(&split, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    assert_eq!(count_frames(&output), 24);
    for (t, expected) in [(first, &before), (echo, &after)] {
        let decoded = crate::video::decode_frame(&output, t + 0.00001, 320, &cancel).unwrap();
        let error = diff(decoded.as_raw(), expected);
        assert!((error as f64) / (expected.len() as f64) < 2.3);
        assert!(error < diff(decoded.as_raw(), &bg) / 2);
    }
    std::fs::remove_file(output).unwrap();
    let mut inspector = Gpu::new(&rs, [390, 900], &project);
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
                egui::Id::unique("cloud-controls"),
                egui::UiBuilder::new().max_rect(rect),
            );
            egui::CentralPanel::default()
                .show(&mut root, |ui| crate::inspector::show(ui, &mut app));
        })
        .unwrap();
    assert_eq!(app.project, project);
    image::save_buffer(
        std::env::temp_dir().join("omv-cloud-controls.png"),
        &controls,
        390,
        900,
        image::ColorType::Rgba8,
    )
    .unwrap();
}

#[test]
#[ignore = "requires GPU"]
fn combined_weather_1080p_cold_and_warm_frames() {
    use crate::clouds::{Clouds, Form};
    use crate::lightning::Lightning;
    use crate::project::{Camera, CameraStop, Layer, Region};
    use crate::rain::Rain;
    let mut project = Project {
        duration: 1.,
        ..Default::default()
    };
    project.background.map = false;
    project.background.color = [66, 106, 91, 255];
    project.stops.push(CameraStop {
        t: 0.,
        hold: 0.,
        ease: crate::project::Ease::Linear,
        cam: Camera {
            center: [0., 0.],
            zoom: 16.,
            pitch: 26.,
            bearing: 11.,
        },
        style: None,
        labels: None,
        dim: 0.,
        transition: Default::default(),
        zoom_delay: 0.,
        zoom_dur: None, camera_phase: None,
    });
    let mut area = Region::new(
        "Weather test".into(),
        (0..2048)
            .map(|i| {
                let (s, c) = (i as f64 * std::f64::consts::TAU / 2048.).sin_cos();
                [c * 0.008, s * 0.008]
            })
            .collect(),
    );
    area.end = 1.;
    let mut rain = area.clone();
    rain.rain = Some(Box::new(Rain {
        seed: 323,
        intensity: 1.,
        height: 240.,
        haze: 0.2,
        outline: true,
        fade_in: 0.,
        fade_out: 0.,
        ..Default::default()
    }));
    let mut lightning = area.clone();
    let strike = Lightning {
        seed: 124,
        interval: 1.,
        height: 480.,
        flash: 0.55,
        outline: true,
        fade_in: 0.,
        fade_out: 0.,
        ..Default::default()
    };
    let peak = strike.test_time(0., [0., 1.], 0.).unwrap();
    lightning.lightning = Some(Box::new(strike));
    area.clouds = Some(Box::new(Clouds {
        seed: 124,
        form: Form::Storm,
        count: 96,
        altitude: 180.,
        size: 300.,
        speed: 35.,
        shadow: 0.7,
        flashes: 1.,
        interval: 1.,
        outline: true,
        fade_in: 0.,
        fade_out: 0.,
        ..Default::default()
    }));
    for region in [rain, area, lightning] {
        project.insert_layer(
            project.layers.len(),
            Layer::Region(region),
            Default::default(),
        );
    }
    let rs = test_rs();
    let tiles = TileCache::without_workers(std::env::temp_dir());
    let cancel = AtomicBool::new(false);
    let mut gpu = Gpu::new(&rs, [1920, 1080], &project);
    let mut render = |p: &Project, t| {
        render_frame(&mut gpu, p, t, 60, 1, &tiles, &cancel)
            .unwrap()
            .0
    };
    let start = std::time::Instant::now();
    let first = render(&project, peak);
    let cold = start.elapsed();
    let mut warm = Vec::new();
    for i in 1..=12 {
        let start = std::time::Instant::now();
        std::hint::black_box(render(&project, peak + i as f32 * 0.001));
        warm.push(start.elapsed());
    }
    warm.sort_unstable();
    println!(
        "Combined 1080p weather with GPU readback: cold {cold:?}, 12 warm frames median {:?}, maximum {:?}",
        (warm[5] + warm[6]) / 2,
        warm[11]
    );
    assert!(first == render(&project, peak));
    for layer in 0..3 {
        let mut hidden = project.clone();
        hidden.meta_mut(layer).hidden = true;
        let frame = render(&hidden, peak);
        let changed = first
            .as_chunks::<4>()
            .0
            .iter()
            .zip(frame.as_chunks::<4>().0)
            .filter(|(a, b)| a != b)
            .count();
        assert!(
            changed > 1000,
            "layer {layer} changed only {changed} pixels"
        );
    }
    image::save_buffer(
        std::env::temp_dir().join("omv-combined-weather.png"),
        &first,
        1920,
        1080,
        image::ColorType::Rgba8,
    )
    .unwrap();
}

#[test]
#[ignore = "requires GPU and FFmpeg"]
fn cloud_atlas_is_visible_above_the_globe_when_its_ground_is_hidden() {
    use crate::{
        clouds::{Clouds, Form},
        geo::{View, to_world},
        project::{Camera, CameraStop, Ease, Layer, Region},
    };
    let camera = Camera {
        center: [0., 0.],
        zoom: 4.,
        pitch: 0.,
        bearing: 0.,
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
            ..es_mp4(720, 10)
        },
        ..Default::default()
    };
    p.background.map = false;
    p.background.color = [18, 23, 29, 255];
    let mut r = Region::new(
        "Clouds above the horizon".into(),
        vec![[74.4, -5.], [76.5, -5.], [76.5, 5.], [74.4, 5.]],
    );
    r.clouds = Some(Box::new(Clouds {
        form: Form::Cumulus,
        size: 200_000.,
        altitude: 100_000.,
        count: 48,
        seed: 312,
        speed: 0.,
        softness: 0.,
        density: 1.,
        shadow: 0.,
        fade_in: 0.,
        fade_out: 0.,
        ..Default::default()
    }));
    r.end = 1.;
    let size = p.export.size();
    let view = View::new(&camera, size.map(|v| v as f32), true);
    assert!(
        r.points
            .iter()
            .all(|&ll| view.project(to_world(ll)).is_none())
    );
    p.insert_layer(0, Layer::Region(r), Default::default());

    let rs = test_rs();
    let dir = tempfile::tempdir().unwrap();
    let tiles = TileCache::without_workers(dir.path().join("tiles"));
    let cancel = AtomicBool::new(false);
    let (center, radius) = view.globe_disc().unwrap();
    let check = |data: &[u8]| {
        let mut raised = 0;
        let mut leaked = 0;
        for (i, pixel) in data.as_chunks::<4>().0.iter().enumerate() {
            let x = (i % size[0] as usize) as f32 + 0.5 - center[0];
            let y = (i / size[0] as usize) as f32 + 0.5 - center[1];
            if x < radius - 14. || y.abs() > 35. || pixel[0] < 65 {
                continue;
            }
            if x.hypot(y) > radius + 0.6 {
                raised += 1;
            }
            if x.hypot(y) < radius - 2. {
                leaked += 1;
            }
        }
        assert!(raised >= 20, "visible pixels above the limb: {raised}");
        assert_eq!(leaked, 0, "the sphere hides the low parts of the clouds");
    };
    let mut gpu = Gpu::new(&rs, size, &p);
    let pixels = render_frame(&mut gpu, &p, 0.5, 10, 1, &tiles, &cancel)
        .unwrap()
        .0;
    if let Some(path) = std::env::var_os("OMV_CLOUD_HORIZON_FIXTURE") {
        image::save_buffer(path, &pixels, size[0], size[1], image::ColorType::Rgba8).unwrap();
    }
    check(&pixels);
    let mut farther = p.clone();
    let Layer::Region(near) = &p.layers[0] else {
        panic!()
    };
    let mut far = near.clone();
    far.name = "Clouds fully behind the globe".into();
    for ll in &mut far.points {
        ll[0] += 25.;
    }
    farther.insert_layer(1, Layer::Region(far), Default::default());
    assert_eq!(
        pixels,
        render_frame(&mut gpu, &farther, 0.5, 10, 1, &tiles, &cancel)
            .unwrap()
            .0
    );

    let output = dir.path().join("cloud-horizon.webm");
    run(&p, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let decoded = decoded_rgba(&output);
    assert_eq!(decoded.len(), 10 * pixels.len());
    check(&decoded[5 * pixels.len()..6 * pixels.len()]);

    let mut shadow = p.clone();
    shadow.background.color = [91, 112, 134, 255];
    shadow.sun.azimuth = 90.;
    shadow.sun.elevation = 5.;
    shadow.sun.shadow_stretch = 1.;
    let Layer::Region(r) = &mut shadow.layers[0] else {
        panic!()
    };
    r.clouds.as_mut().unwrap().shadow = 1.;
    let mut reverse = shadow.clone();
    reverse.sun.azimuth += 180.;
    let mut unshadowed = shadow.clone();
    let Layer::Region(r) = &mut unshadowed.layers[0] else {
        panic!()
    };
    r.clouds.as_mut().unwrap().shadow = 0.;
    let draw = |gpu: &mut Gpu, project| {
        render_frame(gpu, project, 0.5, 10, 1, &tiles, &cancel)
            .unwrap()
            .0
    };
    assert_eq!(
        draw(&mut gpu, &reverse),
        draw(&mut gpu, &unshadowed),
        "shadow on the hidden side"
    );
    let check_shadow = |frame: &[u8], allowed_sky: f32| {
        let (mut dark, mut outside) = (0, 0);
        for (i, pixel) in frame.as_chunks::<4>().0.iter().enumerate() {
            let x = (i % size[0] as usize) as f32 + 0.5 - center[0];
            let y = (i / size[0] as usize) as f32 + 0.5 - center[1];
            if x < radius - 22. || y.abs() > 35. || pixel[0] > 73 {
                continue;
            }
            if x.hypot(y) <= radius + allowed_sky {
                dark += 1;
            } else {
                outside += 1;
            }
        }
        assert!(dark >= 15, "shadow pixels on the near side: {dark}");
        assert_eq!(outside, 0, "shadow pixels in the sky");
    };
    let shadowed = draw(&mut gpu, &shadow);
    check_shadow(&shadowed, 0.2);
    let output = dir.path().join("cloud-shadow.webm");
    run(&shadow, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let decoded = decoded_rgba(&output);
    assert_eq!(decoded.len(), 10 * pixels.len());
    check_shadow(&decoded[5 * pixels.len()..6 * pixels.len()], 2.);
}
