#[test]
#[ignore = "requires GPU and FFmpeg"]
fn ocean_waves_respect_scanned_coast_holes_and_encoded_clock() {
    use crate::{
        project::{Aspect, Camera, CameraStop, Ease, Layer, Region},
        water::{Grid, Mask, ocean::Ocean},
    };
    let mut p = Project {
        duration: 1.,
        ..Default::default()
    };
    p.background.map = false;
    p.background.color = [27, 73, 91, 255];
    p.export = ExportSettings {
        aspect: Aspect::Square,
        format: Format::WebM,
        ..es_mp4(320, 24)
    };
    let square = |x: f64, y: f64, r: f64| {
        vec![
            [x - r, y - r],
            [x + r, y - r],
            [x + r, y + r],
            [x - r, y + r],
        ]
    };
    let mut r = Region::new("Coast".into(), square(0., 0., 0.0062));
    r.holes = vec![square(-0.002, 0., 0.00075)];
    let grid = Grid::for_region(&r).unwrap();
    let [w, h] = grid.size;
    let wet = (0..w * h)
        .map(|i| {
            let [x, y] = crate::geo::to_lonlat(grid.center(i % w, i / w));
            x < 0.001 + 0.0007 * (y * 850.).sin() && (x + 0.003).hypot(y - 0.002) > 0.00065
        })
        .collect::<Vec<_>>();
    r.ocean = Some(Box::new(Ocean {
        seed: 20,
        gap: 108.,
        speed: 79.,
        thickness: 0.18,
        fade_in: 0.,
        fade_out: 0.,
        mask: Some(std::sync::Arc::new(
            Mask::encode(grid, &wet, 13, "fixture".into()).unwrap(),
        )),
        ..Default::default()
    }));
    r.end = 1.;
    p.insert_layer(0, Layer::Region(r), Default::default());
    let camera = Camera {
        center: [0., 0.],
        zoom: 16.4,
        bearing: 12.,
        pitch: 32.,
    };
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
    let rs = test_rs();
    let tiles = TileCache::without_workers(std::env::temp_dir());
    let cancel = AtomicBool::new(false);
    let draw = |g: &mut Gpu, p: &Project, t, fps| {
        render_frame(g, p, t, fps, 1, &tiles, &cancel).unwrap().0
    };
    let edit = |p: &Project, f: fn(&mut Ocean)| {
        let mut p = p.clone();
        let Layer::Region(r) = &mut p.layers[0] else {
            panic!()
        };
        f(r.ocean.as_mut().unwrap());
        p
    };
    let error = |a: &[u8], b: &[u8]| {
        a.iter()
            .zip(b)
            .map(|(a, b)| a.abs_diff(*b) as u64)
            .sum::<u64>()
    };
    let mut gpu = Gpu::new(&rs, [320, 320], &p);
    let early = draw(&mut gpu, &p, 0.25, 24);
    let late = draw(&mut gpu, &p, 0.75, 24);
    let bg = draw(&mut gpu, &edit(&p, |s| s.opacity = 0.), 0.25, 24);
    assert!(early == draw(&mut gpu, &p, 0.25, 60));
    assert!(error(&early, &late) > 20000);
    let view = crate::geo::View::new(&camera, [320., 320.], false);
    let patch = |ll, radius: i32| {
        let q = view.project(crate::geo::to_world(ll)).unwrap();
        let mut d = 0;
        for y in -radius..=radius {
            for x in -radius..=radius {
                let i = ((q[1].round() as i32 + y) * 320 + q[0].round() as i32 + x) as usize * 4;
                d += error(&early[i..i + 4], &bg[i..i + 4]);
            }
        }
        d
    };
    for ll in [[0.004, 0.], [-0.002, 0.], [-0.003, 0.002]] {
        assert_eq!(patch(ll, 2), 0, "dry land or hole {ll:?}");
    }
    assert!(patch([-0.004, -0.0025], 8) > 800);
    let manual = edit(&p, |s| s.automatic = false);
    assert!(error(&early, &draw(&mut gpu, &manual, 0.25, 24)) > 25000);
    assert!(
        error(
            &draw(&mut gpu, &manual, 0.25, 24),
            &draw(&mut gpu, &edit(&manual, |s| s.bearing += 90.), 0.25, 24)
        ) > 25000
    );
    for (name, v) in [
        ("edge", edit(&p, |s| s.softness = 1.)),
        ("gap", edit(&p, |s| s.gap *= 0.5)),
        ("width", edit(&p, |s| s.thickness = 0.5)),
        ("foam", edit(&p, |s| s.foam = 0.)),
        ("curve", edit(&p, |s| s.curve = 0.)),
        ("chop", edit(&p, |s| s.chop = 1.)),
        ("colour", edit(&p, |s| s.color = [200, 80, 10])),
        ("seed", edit(&p, |s| s.seed += 10)),
        ("fade", edit(&p, |s| s.fade_in = 2.)),
        ("speed", edit(&p, |s| s.speed = 0.)),
    ] {
        assert!(
            error(&early, &draw(&mut gpu, &v, 0.25, 24)) > 1500,
            "{name}"
        );
    }
    let still = edit(&p, |s| s.speed = 0.);
    assert!(draw(&mut gpu, &still, 0.25, 24) == draw(&mut gpu, &still, 0.75, 24));
    let tint = edit(&p, |s| {
        s.color = [230, 60, 20];
        s.opacity = 1.;
    });
    let mut stacked = p.clone();
    stacked.insert_layer(1, tint.layers[0].clone(), Default::default());
    let front = draw(&mut gpu, &stacked, 0.25, 24);
    stacked.swap_layers(0, 1);
    assert!(error(&front, &draw(&mut gpu, &stacked, 0.25, 24)) > 20000);
    stacked.meta_mut(0).hidden = true;
    assert!(early == draw(&mut gpu, &stacked, 0.25, 24));
    let mut split = p.clone();
    assert!(crate::timeline::split_layer(&mut split, 0, 0.5));
    let split: Project = serde_json::from_str(&serde_json::to_string(&split).unwrap()).unwrap();
    assert!(late == draw(&mut gpu, &split, 0.75, 48));
    let mut cut = split.clone();
    assert!(crate::timeline::trim_before(&mut cut, 0.5));
    assert!(late == draw(&mut gpu, &cut, 0.25, 24));
    let mut hd = Gpu::new(&rs, [640, 640], &p);
    let big = draw(&mut hd, &p, 0.25, 24);
    let small = image::imageops::resize(
        &image::RgbaImage::from_raw(640, 640, big.clone()).unwrap(),
        320,
        320,
        image::imageops::FilterType::Triangle,
    );
    assert!((error(&early, small.as_raw()) as f64) / (early.len() as f64) < 3.5);
    image::save_buffer(
        std::env::temp_dir().join("omv-ocean-waves.png"),
        &big,
        640,
        640,
        image::ColorType::Rgba8,
    )
    .unwrap();
    let output = std::env::temp_dir().join(format!("omv-ocean-{}.webm", std::process::id()));
    let repeat = output.with_extension("repeat.webm");
    for path in [&output, &repeat] {
        run(&split, path, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    }
    assert_eq!(count_frames(&output), 24);
    let bytes = decoded_rgba(&output);
    assert_eq!(bytes.len(), 24 * 320 * 320 * 4);
    assert!(bytes == decoded_rgba(&repeat));
    for (t, want) in [(0.25, &early), (0.75, &late)] {
        let decoded = crate::video::decode_frame(&output, t + 0.00001, 320, &cancel).unwrap();
        assert!((error(decoded.as_raw(), want) as f64) / (want.len() as f64) < 2.5);
        assert!(error(decoded.as_raw(), want) < error(decoded.as_raw(), &bg) / 2);
    }
    std::fs::remove_file(output).unwrap();
    std::fs::remove_file(repeat).unwrap();
    let mut large = Gpu::new(&rs, [1920, 1080], &p);
    let mut warm = vec![];
    for i in 0..13 {
        let start = std::time::Instant::now();
        std::hint::black_box(draw(&mut large, &p, i as f32 / 60., 60));
        let dt = start.elapsed();
        if i == 0 {
            println!("1080p ocean first frame with readback {dt:?}");
        } else {
            warm.push(dt);
        }
    }
    warm.sort_unstable();
    println!(
        "1080p ocean 12 warm frames median {:?}, maximum {:?}",
        (warm[5] + warm[6]) / 2,
        warm[11]
    );
}

#[test]
#[ignore = "requires GPU and FFmpeg"]
fn river_downstream_zoom_sun_and_encoded_clock() {
    use crate::{
        project::{Aspect, Camera, CameraStop, Ease, Layer, Region},
        water::{Grid, Mask, river::River},
    };
    let mut p = Project {
        duration: 1.,
        ..Default::default()
    };
    p.background.map = false;
    p.background.color = [39, 54, 57, 255];
    p.export = ExportSettings {
        aspect: Aspect::Square,
        format: Format::WebM,
        ..es_mp4(320, 24)
    };
    let mut r = Region::new(
        "River".into(),
        vec![
            [-0.007, -0.005],
            [0.007, -0.005],
            [0.007, 0.005],
            [-0.007, 0.005],
        ],
    );
    let grid = Grid::for_region(&r).unwrap();
    let [w, h] = grid.size;
    let wet = (0..w * h)
        .map(|i| {
            let [x, y] = crate::geo::to_lonlat(grid.center(i % w, i / w));
            (y - 0.0017 * (650. * x).sin()).abs() < 0.00125
        })
        .collect::<Vec<_>>();
    r.river = Some(Box::new(River {
        spacing: 93.,
        speed: 64.,
        seed: 725,
        fade_in: 0.,
        fade_out: 0.,
        mask: Some(std::sync::Arc::new(
            Mask::encode(grid, &wet, 14, "fixture".into()).unwrap(),
        )),
        ..Default::default()
    }));
    r.end = 1.;
    p.insert_layer(0, Layer::Region(r), Default::default());
    let camera = Camera {
        center: [0., 0.],
        zoom: 16.6,
        pitch: 25.,
        bearing: 0.,
    };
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
    let rs = test_rs();
    let tiles = TileCache::without_workers(std::env::temp_dir());
    let cancel = AtomicBool::new(false);
    let draw = |g: &mut Gpu, p: &Project, t, fps| {
        render_frame(g, p, t, fps, 1, &tiles, &cancel).unwrap().0
    };
    let edit = |p: &Project, f: fn(&mut River)| {
        let mut p = p.clone();
        let Layer::Region(r) = &mut p.layers[0] else {
            panic!()
        };
        f(r.river.as_mut().unwrap());
        p
    };
    let error = |a: &[u8], b: &[u8]| {
        a.iter()
            .zip(b)
            .map(|(a, b)| a.abs_diff(*b) as u64)
            .sum::<u64>()
    };
    let mut gpu = Gpu::new(&rs, [320, 320], &p);
    let early = draw(&mut gpu, &p, 0.25, 24);
    let late = draw(&mut gpu, &p, 0.75, 24);
    assert!(early == draw(&mut gpu, &p, 0.25, 60));
    let off = edit(&p, |s| s.opacity = 0.);
    let bg = draw(&mut gpu, &off, 0.25, 24);
    let invisible = edit(&p, |s| {
        s.show_water = false;
        s.show_ripples = false;
        s.show_streaks = false;
        s.show_reflection = false;
        s.show_glitter = false;
    });
    assert!(bg == draw(&mut gpu, &invisible, 0.25, 24));
    let view = crate::geo::View::new(&camera, [320., 320.], false);
    for ll in [[0., 0.0035], [0.002, -0.002]] {
        let px = view.project(crate::geo::to_world(ll)).unwrap();
        let i = (px[1].round() as usize * 320 + px[0].round() as usize) * 4;
        assert_eq!(&early[i..i + 4], &bg[i..i + 4]);
    }
    for (label, variant) in [
        ("edge", edit(&p, |s| s.softness = 1.)),
        ("outlet", edit(&p, |s| s.bearing = 270.)),
        ("reverse", edit(&p, |s| s.reverse = true)),
        ("speed", edit(&p, |s| s.speed = 0.)),
        ("spacing", edit(&p, |s| s.spacing *= 1.8)),
        ("ripples", edit(&p, |s| s.show_ripples = false)),
        ("streaks", edit(&p, |s| s.show_streaks = false)),
        ("reflection", edit(&p, |s| s.show_reflection = false)),
        ("glitter", edit(&p, |s| s.show_glitter = false)),
        ("water", edit(&p, |s| s.show_water = false)),
        ("turbulence", edit(&p, |s| s.turbulence = 1.)),
        ("meander", edit(&p, |s| s.meander = 1.)),
        ("seed", edit(&p, |s| s.seed += 1)),
        ("sun tint", edit(&p, |s| s.sun = [79, 25, 210])),
        ("water tint", edit(&p, |s| s.water = [14, 75, 39])),
        ("crest tint", edit(&p, |s| s.crest = [201, 25, 81])),
        ("fade", edit(&p, |s| s.fade_in = 2.)),
    ] {
        assert!(
            error(&early, &draw(&mut gpu, &variant, 0.25, 24)) > 500,
            "{label}"
        );
    }
    let reverse = edit(&p, |s| s.reverse = true);
    assert!(draw(&mut gpu, &p, 0., 24) == draw(&mut gpu, &reverse, 0., 24));
    let frozen = edit(&p, |s| s.speed = 0.);
    assert!(draw(&mut gpu, &frozen, 0.25, 24) == draw(&mut gpu, &frozen, 0.75, 60));
    let mut evening = p.clone();
    evening.sun.azimuth += 110.;
    evening.sun.elevation = 12.;
    assert!(error(&early, &draw(&mut gpu, &evening, 0.25, 24)) > 10000);
    let mut split = p.clone();
    assert!(crate::timeline::split_layer(&mut split, 0, 0.5));
    let split: Project = serde_json::from_str(&serde_json::to_string(&split).unwrap()).unwrap();
    assert!(late == draw(&mut gpu, &split, 0.75, 60));
    let mut cut = split.clone();
    assert!(crate::timeline::trim_before(&mut cut, 0.5));
    assert!(late == draw(&mut gpu, &cut, 0.25, 24));
    let mut big = Gpu::new(&rs, [640, 640], &p);
    let rgba = draw(&mut big, &p, 0.25, 24);
    let small = image::imageops::resize(
        &image::RgbaImage::from_raw(640, 640, rgba.clone()).unwrap(),
        320,
        320,
        image::imageops::FilterType::Triangle,
    );
    assert!((error(&early, small.as_raw()) as f64) / (early.len() as f64) < 3.);
    image::save_buffer(
        std::env::temp_dir().join("omv-river.png"),
        &rgba,
        640,
        640,
        image::ColorType::Rgba8,
    )
    .unwrap();

    let mut straight = edit(&p, |s| {
        s.mask = None;
        s.speed = 50.;
        s.spacing = 100.;
        s.show_water = false;
        s.show_reflection = false;
        s.show_glitter = false;
        s.show_streaks = false;
        s.turbulence = 0.;
        s.meander = 0.;
        s.ripples = 1.;
        s.opacity = 1.;
    });
    straight.stops[0].cam.pitch = 0.;
    let Layer::Region(r) = &mut straight.layers[0] else {
        panic!()
    };
    r.points = vec![
        [-0.008, -0.001],
        [0.008, -0.001],
        [0.008, 0.001],
        [-0.008, 0.001],
    ];
    let a = draw(&mut gpu, &straight, 0., 24);
    let b = draw(&mut gpu, &straight, 0.5, 24);
    let sample_view = crate::geo::View::new(&straight.stops[0].cam, [320., 320.], false);
    let delta = (sample_view
        .project(crate::geo::to_world([
            25. / 6_378_137. * 180. / std::f64::consts::PI,
            0.,
        ]))
        .unwrap()[0]
        - 160.)
        .round() as i32;
    let shifted = |b: &[u8], offset: i32| {
        let mut error = 0;
        for y in 154..166 {
            for x in 115..195 {
                let p = (y * 320 + x) * 4;
                let q = (y * 320 + x + offset) * 4;
                error += a[p as usize].abs_diff(b[q as usize]) as u64;
            }
        }
        error
    };
    assert!(delta > 3 && shifted(&b, delta) < shifted(&b, 0) / 2);
    let backward = draw(&mut gpu, &edit(&straight, |s| s.reverse = true), 0.5, 24);
    assert!(shifted(&backward, -delta) < shifted(&backward, 0) / 2);

    let output = std::env::temp_dir().join(format!("omv-river-{}.webm", std::process::id()));
    let repeat = output.with_extension("repeat.webm");
    for out in [&output, &repeat] {
        run(&split, out, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    }
    assert_eq!(count_frames(&output), 24);
    let decoded = decoded_rgba(&output);
    assert_eq!(decoded.len(), 24 * 320 * 320 * 4);
    assert!(decoded == decoded_rgba(&repeat));
    for (t, want) in [(0.25, &early), (0.75, &late)] {
        let frame = crate::video::decode_frame(&output, t + 0.00001, 320, &cancel).unwrap();
        assert!((error(frame.as_raw(), want) as f64) / (want.len() as f64) < 2.5);
        assert!(error(frame.as_raw(), want) < error(frame.as_raw(), &bg) / 2);
    }
    std::fs::remove_file(output).unwrap();
    std::fs::remove_file(repeat).unwrap();

    let mut connected = edit(&p, |s| {
        s.follow_branches = true;
        s.bearing = 180.;
    });
    let Layer::Region(r) = &mut connected.layers[0] else {
        panic!();
    };
    let branched = (0..w * h)
        .map(|i| {
            let [x, y] = crate::geo::to_lonlat(grid.center(i % w, i / w));
            (y.abs() < 0.0008 && x.abs() < 0.006)
                || (x.abs() < 0.0008 && (-0.0045..=0.).contains(&y))
        })
        .collect::<Vec<_>>();
    r.river.as_mut().unwrap().mask = Some(std::sync::Arc::new(
        Mask::encode(grid, &branched, 14, "branched fixture".into()).unwrap(),
    ));
    let connected_frame = draw(&mut gpu, &connected, 0.25, 24);
    let other_outlet = edit(&connected, |s| s.bearing = 90.);
    assert!(error(&connected_frame, &draw(&mut gpu, &other_outlet, 0.25, 24)) > 500);
    let reverse_flow = edit(&connected, |s| s.reverse = true);
    assert!(error(&connected_frame, &draw(&mut gpu, &reverse_flow, 0.25, 24)) > 500);
    let dir = tempfile::tempdir().unwrap();
    let saved = dir.path().join("tributaries.omv.json");
    crate::project::save(&connected, &saved).unwrap();
    let reopened = crate::project::load(&saved).unwrap();
    assert!(connected_frame == draw(&mut gpu, &reopened, 0.25, 60));
    let export = dir.path().join("tributaries.webm");
    run(&reopened, &export, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    assert_eq!(count_frames(&export), 24);
    let frame = crate::video::decode_frame(&export, 0.25001, 320, &cancel).unwrap();
    let error = error(frame.as_raw(), &connected_frame) as f64 / connected_frame.len() as f64;
    assert!(error < 2.5);

    let mut hd = Gpu::new(&rs, [1920, 1080], &p);
    let mut timings = Vec::new();
    for i in 0..13 {
        let start = std::time::Instant::now();
        std::hint::black_box(draw(&mut hd, &p, i as f32 / 60., 60));
        let dt = start.elapsed();
        if i == 0 {
            println!("1080p river cold {dt:?}");
        } else {
            timings.push(dt);
        }
    }
    timings.sort_unstable();
    println!(
        "1080p river 12 warm frames with readback median {:?}, maximum {:?}",
        (timings[5] + timings[6]) / 2,
        timings[11]
    );
}

#[test]
#[ignore = "requires GPU"]
fn water_shaders_stop_at_the_spherical_horizon() {
    use crate::{
        geo::View,
        project::{Camera, CameraStop, Layer, Region},
        water::{ocean::Ocean, river::River},
    };
    let camera = Camera {
        center: [98., 16.],
        zoom: 2.8,
        pitch: 0.,
        bearing: 0.,
    };
    let size = [960, 540];
    let view = View::new(&camera, size.map(|axis| axis as f32), true);
    assert!(view.is_spherical_globe());
    let ([cx, cy], radius) = view.globe_disc().unwrap();
    let limb = (cx - radius).floor() as usize;
    assert!(limb >= 12 && limb + 24 < size[0] as usize);
    let mut project = Project {
        duration: 1.,
        globe: true,
        stops: vec![CameraStop {
            cam: camera,
            t: 0.,
            hold: 0.,
            ease: crate::project::Ease::Linear,
            style: None,
            labels: None,
            dim: 0.,
            transition: Default::default(),
            zoom_delay: 0.,
            zoom_dur: None, camera_phase: None,
        }],
        ..Default::default()
    };
    project.background.map = false;
    let mut region = Region::new(
        "Andaman water test".into(),
        vec![[8., -20.], [92., -20.], [92., 48.], [8., 48.]],
    );
    region.end = 1.;
    let rs = test_rs();
    let tiles = TileCache::without_workers(Default::default());
    let cancel = AtomicBool::new(false);
    let mut gpu = Gpu::new(&rs, size, &project);
    let bg = render_frame(&mut gpu, &project, 0.5, 24, 1, &tiles, &cancel)
        .unwrap()
        .0;
    for river in [false, true] {
        let mut region = region.clone();
        if river {
            region.river = Some(Box::new(River {
                fade_in: 0.,
                fade_out: 0.,
                ..Default::default()
            }));
        } else {
            region.ocean = Some(Box::new(Ocean {
                fade_in: 0.,
                fade_out: 0.,
                ..Default::default()
            }));
        }
        let mut with_water = project.clone();
        with_water.insert_layer(0, Layer::Region(region), Default::default());
        let pixels = render_frame(&mut gpu, &with_water, 0.5, 24, 1, &tiles, &cancel)
            .unwrap()
            .0;
        let width = size[0] as usize;
        let differs = |x: usize, y: usize| {
            let offset = (y * width + x) * 4;
            pixels[offset..offset + 4] != bg[offset..offset + 4]
        };
        let rows = cy as usize - 8..cy as usize + 8;
        let outside = rows
            .clone()
            .any(|y| (limb - 8..limb - 2).any(|x| differs(x, y)));
        let inside = rows
            .flat_map(|y| (limb + 4..limb + 24).map(move |x| (x, y)))
            .filter(|&(x, y)| differs(x, y))
            .count();
        assert!(!outside, "river={river}: shaded beyond the limb");
        assert!(
            inside > 30,
            "river={river}: missing visible water ({inside} pixels)"
        );
    }
}

#[test]
#[ignore = "requires GPU and FFmpeg"]
fn bundled_yangon_coast_mask_reopens_and_exports_offline() {
    verify_bundled_water_export("ရန်ကုန်", [95.6, 15.3], [96.9, 17.0], None);
}

#[test]
#[ignore = "requires GPU and FFmpeg"]
fn bundled_inland_river_masks_reopen_and_export_offline() {
    for (name, [lon, lat]) in [
        ("မန္တလေး", [96.03417, 22.025555]),
        ("เชียงราย", [100.174124, 20.272768]),
    ] {
        verify_bundled_water_export(
            name,
            [lon - 0.015, lat - 0.015],
            [lon + 0.015, lat + 0.015],
            Some(120.),
        );
    }
}

fn verify_bundled_water_export(
    name: &str,
    [left, bottom]: crate::geo::LonLat,
    [right, top]: crate::geo::LonLat,
    width: Option<f32>,
) {
    use crate::project::{Aspect, CameraStop, Ease, Layer, Region};
    use crate::water::{Grid, ocean::Ocean, river::River};

    let dir = tempfile::tempdir().unwrap();
    let cancel = AtomicBool::new(false);
    let outline = vec![[left, bottom], [right, bottom], [right, top], [left, top]];
    let mut region = Region::new(name.into(), outline.clone());
    let grid = Grid::for_region(&region).unwrap();
    let mask = std::sync::Arc::new(crate::regional_atlas::water_mask(grid, width, &cancel).unwrap());
    if let Some(width) = width {
        region.river = Some(Box::new(River {
            mask: Some(mask.clone()),
            bundled_width: width,
            follow_branches: true,
            fade_in: 0.,
            fade_out: 0.,
            ..Default::default()
        }));
    } else {
        region.ocean = Some(Box::new(Ocean {
            mask: Some(mask.clone()),
            fade_in: 0.,
            fade_out: 0.,
            ..Default::default()
        }));
    }
    region.end = 1.;
    let mut project = Project {
        duration: 1.,
        globe: false,
        layers: vec![Layer::Region(region)],
        stops: vec![CameraStop {
            cam: crate::geo::fit_bounds(&outline, [720., 720.], 0.1),
            t: 0.,
            hold: 0.,
            ease: Ease::Linear,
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
            ..es_mp4(720, 24)
        },
        ..Default::default()
    };
    project.background.map = false;
    project.background.color = [27, 73, 91, 255];
    let file = dir.path().join(format!("{name}.omv"));
    crate::project::save(&project, &file).unwrap();
    let reopened = crate::project::load(&file).unwrap();
    assert_eq!(reopened.export, project.export);
    let Layer::Region(region) = &reopened.layers[0] else { panic!("expected water region") };
    assert_eq!(region.water_mask().unwrap().as_deref(), Some(mask.as_ref()));

    let rs = test_rs();
    let tiles = TileCache::without_workers(dir.path().into());
    let mut gpu = Gpu::new(&rs, reopened.export.size(), &reopened);
    let (reference, _) = render_frame(&mut gpu, &reopened, 0.5, 24, 1, &tiles, &cancel).unwrap();
    let mut blank = reopened.clone();
    blank.layers.clear();
    blank.meta.clear();
    let (background, _) = render_frame(&mut gpu, &blank, 0.5, 24, 1, &tiles, &cancel).unwrap();
    assert!(reference.as_chunks::<4>().0.iter().zip(background.as_chunks::<4>().0)
        .filter(|(a, b)| a != b).count() > 100);

    let movie = dir.path().join(format!("{name}.webm"));
    run(&reopened, &movie, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let decoded = decoded_rgba(&movie);
    let stride = reference.len();
    assert_eq!(decoded.len(), 24 * stride);
    let error: usize = decoded[12 * stride..13 * stride].iter().zip(&reference)
        .map(|(actual, expected)| usize::from(actual.abs_diff(*expected))).sum();
    assert!(error < 4 * stride, "encoded frame differs from reference: {error}");
}
