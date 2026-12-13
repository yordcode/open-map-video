#[test]
#[ignore = "requires GPU and FFmpeg"]
fn fire_cluster_settings_zoom_seek_and_encoded_cut() {
    use crate::{
        fire::Fire,
        project::{Aspect, Camera, CameraStop, Ease, Layer, Region},
    };
    let mut p = Project {
        duration: 1.,
        ..Default::default()
    };
    p.background.map = false;
    p.background.color = [45, 63, 79, 255];
    p.export = ExportSettings {
        aspect: Aspect::Square,
        format: Format::WebM,
        ..es_mp4(320, 24)
    };
    let mut r = Region::new(
        "Fire".into(),
        vec![
            [-0.007, -0.007],
            [0.007, -0.007],
            [0.007, 0.007],
            [-0.007, 0.007],
        ],
    );
    r.holes.push(vec![
        [-0.0014, -0.0014],
        [0.0014, -0.0014],
        [0.0014, 0.0014],
        [-0.0014, 0.0014],
    ]);
    let seed = 870;
    let anchor = crate::weather::Field::new(&r, seed).unwrap().sites[0].anchor;
    r.start = 0.;
    r.end = 1.;
    r.fire = Some(Box::new(Fire {
        seed,
        height: 230.,
        clusters: 18,
        fade_in: 0.,
        fade_out: 0.,
        ..Default::default()
    }));
    p.insert_layer(0, Layer::Region(r), Default::default());
    p.stops.push(CameraStop {
        t: 0.,
        hold: 0.,
        ease: Ease::Linear,
        cam: Camera {
            center: [0., 0.],
            zoom: 16.,
            bearing: 16.,
            pitch: 36.,
        },
        style: None,
        labels: None,
        dim: 0.,
        transition: Default::default(),
        zoom_delay: 0.,
        zoom_dur: None, camera_phase: None,
    });
    let rs = test_rs();
    let tiles = TileCache::without_workers(std::env::temp_dir());
    let cancel = AtomicBool::new(false);
    let render = |gpu: &mut Gpu, p: &Project, t, fps| {
        render_frame(gpu, p, t, fps, 1, &tiles, &cancel).unwrap().0
    };
    let edit = |p: &Project, change: fn(&mut Fire)| {
        let mut p = p.clone();
        let Layer::Region(r) = &mut p.layers[0] else {
            panic!()
        };
        change(r.fire.as_mut().unwrap());
        p
    };
    let error = |a: &[u8], b: &[u8]| {
        a.iter()
            .zip(b)
            .map(|(a, b)| a.abs_diff(*b) as u64)
            .sum::<u64>()
    };
    let mut gpu = Gpu::new(&rs, [320, 320], &p);
    let first = render(&mut gpu, &p, 0.25, 24);
    let late = render(&mut gpu, &p, 0.75, 24);
    assert!(first == render(&mut gpu, &p, 0.25, 60));
    assert!(error(&first, &late) > 10000);
    let mut empty = p.clone();
    empty.meta_mut(0).hidden = true;
    let bg = render(&mut gpu, &empty, 0.25, 24);
    assert!(bg == render(&mut gpu, &edit(&p, |s| s.intensity = 0.), 0.25, 24));
    let stopped = edit(&p, |s| s.speed = 0.);
    assert!(render(&mut gpu, &stopped, 0., 24) == render(&mut gpu, &stopped, 0.75, 24));
    for (label, changed) in [
        ("intensity", edit(&p, |s| s.intensity = 0.25)),
        ("count", edit(&p, |s| s.clusters = 5)),
        ("width", edit(&p, |s| s.width = 0.35)),
        ("size", edit(&p, |s| s.height *= 0.5)),
        ("wind", edit(&p, |s| s.wind = 1.2)),
        ("bearing", edit(&p, |s| s.bearing = 270.)),
        ("speed", edit(&p, |s| s.speed = 0.4)),
        ("embers", edit(&p, |s| s.embers = 0.)),
        ("core", edit(&p, |s| s.core = [0, 230, 255])),
        ("fade", edit(&p, |s| s.fade_in = 2.)),
        ("opacity", edit(&p, |s| s.opacity = 0.4)),
        ("soft edge", edit(&p, |s| s.softness = 1.)),
        ("seed", edit(&p, |s| s.seed += 1)),
        ("outline", edit(&p, |s| s.outline = true)),
    ] {
        assert!(
            error(&first, &render(&mut gpu, &changed, 0.25, 24)) > 500,
            "{label}"
        );
    }

    let mut single = edit(&p, |s| {
        s.clusters = 1;
        s.screen_size = true;
        s.screen_height = 160.;
    });
    single.stops[0].cam.center = anchor;
    let mut zoom = single.clone();
    zoom.stops[0].cam.zoom += 1.;
    assert!(render(&mut gpu, &single, 0.25, 24) == render(&mut gpu, &zoom, 0.25, 24));
    let physical = edit(&single, |s| s.screen_size = false);
    let physical_zoom = edit(&zoom, |s| s.screen_size = false);
    let area = |img: &[u8]| {
        img.as_chunks::<4>()
            .0
            .iter()
            .zip(bg.as_chunks::<4>().0)
            .filter(|(a, b)| a[0].abs_diff(b[0]) > 12)
            .count()
    };
    let a = area(&render(&mut gpu, &physical, 0.25, 24));
    let b = area(&render(&mut gpu, &physical_zoom, 0.25, 24));
    assert!(
        a > 20 && b as f32 / a as f32 > 3.6 && (b as f32 / a as f32) < 4.4,
        "physical zoom area {a} -> {b}"
    );
    let mut split = p.clone();
    assert!(crate::timeline::split_layer(&mut split, 0, 0.5));
    let split: Project = serde_json::from_str(&serde_json::to_string(&split).unwrap()).unwrap();
    assert!(late == render(&mut gpu, &split, 0.75, 60));
    let mut cut = split.clone();
    assert!(crate::timeline::trim_before(&mut cut, 0.5));
    assert!(late == render(&mut gpu, &cut, 0.25, 24));
    let mut hd = Gpu::new(&rs, [640, 640], &p);
    let large = render(&mut hd, &p, 0.25, 24);
    let small = image::imageops::resize(
        &image::RgbaImage::from_raw(640, 640, large.clone()).unwrap(),
        320,
        320,
        image::imageops::FilterType::Triangle,
    );
    assert!((error(&first, small.as_raw()) as f64) / (first.len() as f64) < 2.);
    image::save_buffer(
        std::env::temp_dir().join("omv-fire.png"),
        &large,
        640,
        640,
        image::ColorType::Rgba8,
    )
    .unwrap();
    let output = std::env::temp_dir().join(format!("omv-fire-{}.webm", std::process::id()));
    run(&split, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    assert_eq!(count_frames(&output), 24);
    for (t, want) in [(0.25, &first), (0.75, &late)] {
        let decoded = crate::video::decode_frame(&output, t + 0.00001, 320, &cancel).unwrap();
        assert!((error(decoded.as_raw(), want) as f64) / (want.len() as f64) < 2.);
        assert!(error(decoded.as_raw(), want) < error(decoded.as_raw(), &bg) / 2);
    }
    let repeat = output.with_extension("repeat.webm");
    run(&split, &repeat, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let decoded = decoded_rgba(&output);
    assert_eq!(decoded.len(), 320 * 320 * 4 * 24);
    assert!(decoded == decoded_rgba(&repeat));
    std::fs::remove_file(output).unwrap();
    std::fs::remove_file(repeat).unwrap();

    let mut worst = edit(&p, |s| {
        s.intensity = 1.;
        s.clusters = 128;
        s.embers = 1.;
        s.outline = true;
    });
    let Layer::Region(r) = &mut worst.layers[0] else {
        panic!()
    };
    r.holes.clear();
    r.points = (0..2048)
        .map(|i| {
            let (a, b) = (std::f64::consts::TAU * i as f64 / 2048.).sin_cos();
            [a * 0.006, b * 0.006]
        })
        .collect();
    let mut big = Gpu::new(&rs, [1920, 1080], &worst);
    let mut samples = Vec::new();
    for tick in 0..13 {
        let start = std::time::Instant::now();
        std::hint::black_box(render(&mut big, &worst, tick as f32 / 60., 60));
        let elapsed = start.elapsed();
        if tick == 0 {
            println!("1080p fire cold with GPU readback {elapsed:?}");
        } else {
            samples.push(elapsed);
        }
    }
    samples.sort();
    println!(
        "1080p fire 12 warm frames with readback median {:?}, max {:?}",
        (samples[5] + samples[6]) / 2,
        samples[11]
    );
}

#[test]
#[ignore = "requires GPU and FFmpeg"]
fn fire_and_tornado_sprites_keep_their_visible_height_above_the_globe() {
    use crate::{
        fire::Fire,
        geo::{View, to_world},
        project::{Camera, CameraStop, Ease, Layer, Region},
        tornado::{Mode, Tornado},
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
            ..es_mp4(1080, 10)
        },
        ..Default::default()
    };
    p.background.map = false;
    p.background.color = [18, 22, 28, 255];
    let area = |name: &str, south, north| {
        Region::new(
            name.into(),
            vec![[74.4, south], [75.8, south], [75.8, north], [74.4, north]],
        )
    };
    let mut fire = area("Fire above the horizon", 3., 8.);
    fire.fire = Some(Box::new(Fire {
        seed: 23,
        height: 100_000.,
        clusters: 26,
        intensity: 1.,
        opacity: 1.,
        core: [255, 132, 51],
        wind: 0.,
        fade_in: 0.,
        fade_out: 0.,
        ..Default::default()
    }));
    fire.end = 1.;
    let mut vortex = area("Vortex above the horizon", -9., -5.);
    vortex.tornado = Some(Box::new(Tornado {
        mode: Mode::Funnel,
        height: 150_000.,
        radius: 82_000.,
        intensity: 1.,
        density: 1.,
        color: [78, 153, 255],
        dust: [65, 125, 239],
        opacity: 1.,
        fade_in: 0.,
        fade_out: 0.,
        ..Default::default()
    }));
    vortex.end = 1.;
    let size = p.export.size();
    let view = View::new(&camera, size.map(|n| n as f32), true);
    assert!(
        fire.points
            .iter()
            .chain(&vortex.points)
            .all(|&p| view.project(to_world(p)).is_none())
    );
    p.insert_layer(0, Layer::Region(fire), Default::default());
    p.insert_layer(1, Layer::Region(vortex), Default::default());

    let (center, radius) = view.globe_disc().unwrap();
    let check = |pixels: &[u8]| {
        let (mut warm, mut blue, mut inside) = (0, 0, 0);
        for (i, [r, g, b, _]) in pixels.as_chunks::<4>().0.iter().copied().enumerate() {
            let x = (i % size[0] as usize) as f32 + 0.5 - center[0];
            let y = (i / size[0] as usize) as f32 + 0.5 - center[1];
            if x < radius - 30. || y.abs() > 100. {
                continue;
            }
            let dist = x.hypot(y);
            let fire = r > 75 && r.saturating_sub(b) > 38;
            let vortex = b > 62 && b.saturating_sub(r) > 30 && g > r;
            if dist > radius + 0.9 {
                warm += usize::from(fire && y < -8.);
                blue += usize::from(vortex && y > 8.);
            }
            if dist < radius - 5. && (fire || vortex) {
                inside += 1;
            }
        }
        assert!(warm >= 12, "visible fire pixels {warm}");
        assert!(blue >= 12, "visible vortex pixels {blue}");
        assert_eq!(inside, 0, "Earth hides low portions of the sprites");
    };

    let dir = tempfile::tempdir().unwrap();
    let rs = test_rs();
    let tiles = TileCache::without_workers(dir.path().join("tiles"));
    let cancel = AtomicBool::new(false);
    let mut gpu = Gpu::new(&rs, size, &p);
    let frame = render_frame(&mut gpu, &p, 0.5, 10, 1, &tiles, &cancel)
        .unwrap()
        .0;
    if let Some(path) = std::env::var_os("OMV_SPHERICAL_FIRE_FIXTURE") {
        image::save_buffer(path, &frame, size[0], size[1], image::ColorType::Rgba8).unwrap();
    }
    check(&frame);
    let mut with_far_side = p.clone();
    for layer in &p.layers {
        let Layer::Region(mut hidden) = layer.clone() else {
            unreachable!()
        };
        for point in &mut hidden.points {
            point[0] += 25.;
        }
        with_far_side.insert_layer(
            with_far_side.layers.len(),
            Layer::Region(hidden),
            Default::default(),
        );
    }
    let with_hidden = render_frame(&mut gpu, &with_far_side, 0.5, 10, 1, &tiles, &cancel)
        .unwrap()
        .0;
    assert!(
        with_hidden == frame,
        "far-side fire and tornado are fully hidden"
    );
    let output = dir.path().join("spherical-fire.webm");
    run(&p, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let encoded = decoded_rgba(&output);
    let len = frame.len();
    assert_eq!(encoded.len(), 10 * len);
    check(&encoded[5 * len..6 * len]);
}
