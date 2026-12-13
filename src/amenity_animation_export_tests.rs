#[test]
#[ignore = "requires GPU and FFmpeg"]
fn regional_object_keeps_its_artwork_and_path_through_export() {
    for (key, expected_name, center) in [
        ("draw:tuk-tuk", "Tuk-tuk", [100.5, 13.75]),
        ("draw:rice-farmer", "Rice farmer", [100.5, 13.75]),
        ("draw:bagan-gateway", "Bagan brick gateway", [94.86, 21.17]),
        ("draw:baht-coins", "Baht coins", [100.5, 13.75]),
        ("draw:flood-warning", "Flood warning", [100.5, 13.75]),
    ] {
        check_regional_object_export(key, expected_name, center);
    }
}

fn check_regional_object_export(key: &str, expected_name: &str, center: [f64; 2]) {
    use crate::project::{Aspect, Camera, CameraStop, Ease, Layer};

    let camera = Camera {
        center,
        zoom: 14.,
        pitch: 0.,
        bearing: 0.,
    };
    let mut project = Project {
        globe: false,
        duration: 2.,
        auto_duration: false,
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
            aspect: Aspect::Square,
            format: Format::WebM,
            ..es_mp4(360, 24)
        },
        ..Default::default()
    };
    project.background.map = false;
    project.background.color = [16, 24, 31, 255];
    let [lon, lat] = center;
    let start = [lon - 0.01, lat];
    let end = [lon + 0.01, lat];
    let (object, meta) = crate::map_objects::fixture_object(key).layer(start, 0.);
    project.insert_layer(0, object, meta);
    let mut path = crate::motion_path::Path::new(vec![start, end], 0., 2.).unwrap();
    path.auto_rotate = true;
    assert!(crate::map_object_path::install(&mut project, 0, path));
    let mut baked = project.clone();
    baked.meta_mut(0).model_motion.path = None;
    let Layer::Marker { pos, rotation, .. } = &mut baked.layers[0] else {
        panic!()
    };
    *pos = camera.center;
    *rotation = 90.;
    let dir = tempfile::tempdir().unwrap();
    let tiles = TileCache::without_workers(dir.path().join("tiles"));
    let cancel = AtomicBool::new(false);
    let rs = test_rs();
    let mut gpu = Gpu::new(&rs, project.export.size(), &project);
    let render = |gpu: &mut Gpu, p: &Project, time| {
        render_frame(gpu, p, time, 24, 1, &tiles, &cancel)
            .unwrap()
            .0
    };
    let actual = render(&mut gpu, &project, 1.);
    assert!(
        actual
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[0] > 160 && p[1] > 160 && p[2] > 160)
            .count()
            > 50
    );
    assert!(actual == render(&mut gpu, &baked, 1.));
    assert!(actual != render(&mut gpu, &project, 0.5));
    assert!(crate::timeline::split_layer(&mut project, 0, 0.65));
    let path = dir.path().join("object.omv");
    crate::project::save(&project, &path).unwrap();
    let mut loaded = crate::project::load(&path).unwrap();
    loaded.export = project.export;
    assert_eq!(loaded.meta(1).name, expected_name);
    assert!(actual == render(&mut gpu, &loaded, 1.));
    let output = dir.path().join("object.webm");
    run(&loaded, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let decoded = decoded_rgba(&output);
    let stride = actual.len();
    let decoded = &decoded[24 * stride..25 * stride];
    let bright_bounds = |rgba: &[u8]| {
        let points: Vec<_> = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .enumerate()
            .filter_map(|(i, p)| {
                let (x, y) = (i % 360, i / 360);
                ((140..220).contains(&x)
                    && (140..220).contains(&y)
                    && p[0] > 160
                    && p[1] > 160
                    && p[2] > 160)
                    .then(|| Pos2::new(x as f32, y as f32))
            })
            .collect();
        assert!(points.len() > 50);
        Rect::from_points(&points)
    };
    let before = bright_bounds(&actual);
    let after = bright_bounds(decoded);
    let mean = actual
        .iter()
        .zip(decoded)
        .map(|(a, b)| u64::from(a.abs_diff(*b)))
        .sum::<u64>() as f64
        / actual.len() as f64;
    assert!(
        before.min.distance(after.min) < 2. && before.max.distance(after.max) < 2.,
        "decoded artwork moved: {before:?} vs {after:?}, mean channel error {mean}"
    );
    assert!(mean < 3.0, "decoded mean channel error: {mean}");
}

#[test]
#[ignore = "requires GPU and FFmpeg"]
fn amenity_strokes_draw_and_freeze_through_edits_and_webm() {
    use crate::amenity_animation::{Entrance, Motion, Style};
    use crate::project::{Aspect, Layer, MarkerAnim};

    const SIDE: usize = 360;
    const FPS: u32 = 20;
    let mut marker = Layer::new_marker([100.5, 13.75], String::new(), [200, 18, 80, 255], 0.);
    if let Layer::Marker {
        icon,
        size,
        anim,
        end,
        screen_anchor,
        ..
    } = &mut marker
    {
        *icon = "draw:tuk-tuk".into();
        *size = 185.;
        *anim = MarkerAnim::None;
        *end = Some(2.);
        *screen_anchor = Some([0.5, 0.5]);
    }
    let mut project = Project {
        layers: vec![marker],
        duration: 2.,
        auto_duration: false,
        globe: false,
        export: ExportSettings {
            aspect: Aspect::Square,
            format: Format::WebM,
            ..es_mp4(SIDE as u32, FPS)
        },
        ..Default::default()
    };
    project.background.map = false;
    project.background.color = [14, 23, 32, 255];
    let style = Style {
        line: [30, 255, 60, 255],
        accent: [255, 205, 45, 255],
        badge: false,
        delay: 0.1,
        duration: 1.,
        width: 2.5,
        motion: Motion::Still,
        ..Default::default()
    };
    project.meta_mut(0).amenity_animation = Some(style);
    let dir = tempfile::tempdir().unwrap();
    let tiles = TileCache::without_workers(dir.path().join("tiles"));
    let rs = test_rs();
    let cancel = AtomicBool::new(false);
    let mut gpu = Gpu::new(&rs, [SIDE as u32; 2], &project);
    let frame = |gpu: &mut Gpu, p: &Project, time| {
        render_frame(gpu, p, time, FPS, 1, &tiles, &cancel)
            .unwrap()
            .0
    };
    let counts = |rgba: &[u8]| {
        let pixels = rgba.as_chunks::<4>().0.iter();
        let outlines = pixels
            .clone()
            .filter(|p| p[1] > 135 && p[1].saturating_sub(p[0]) > 75)
            .count();
        let accents = pixels
            .filter(|p| p[0] > 165 && p[1] > 125 && p[2] < 95)
            .count();
        (outlines, accents)
    };
    assert_eq!(counts(&frame(&mut gpu, &project, 0.05)), (0, 0));
    let halfway = frame(&mut gpu, &project, 0.55);
    let full = frame(&mut gpu, &project, 1.2);
    let (half_lines, half_accents) = counts(&halfway);
    let (full_lines, full_accents) = counts(&full);
    assert!(
        half_lines > 30 && full_lines * 2 > half_lines * 3,
        "outline pixels at partial and full reveal: {half_lines}, {full_lines}"
    );
    assert_eq!(half_accents, 0);
    assert!(full_accents > 20);

    project.meta_mut(0).amenity_animation = Some(Style {
        entrance: Entrance::Instant,
        ..style
    });
    assert!(frame(&mut gpu, &project, 0.2) == full);
    project.meta_mut(0).amenity_animation = Some(Style { speed: 2., ..style });
    assert_eq!(
        counts(&frame(&mut gpu, &project, 0.65)),
        (full_lines, full_accents)
    );
    project.meta_mut(0).amenity_animation = Some(Style {
        freeze: Some(0.55),
        ..style
    });
    assert!(frame(&mut gpu, &project, 1.5) == halfway);

    project.meta_mut(0).amenity_animation = Some(style);
    assert!(crate::timeline::split_layer(&mut project, 0, 0.35));
    assert!(frame(&mut gpu, &project, 0.55) == halfway);
    let mut trimmed = project.clone();
    assert!(crate::timeline::trim_before(&mut trimmed, 0.25));
    assert!(frame(&mut gpu, &trimmed, 0.30) == halfway);

    let mut map = project.clone();
    map.stops.push(crate::project::CameraStop {
        t: 0.,
        hold: 0.,
        ease: crate::project::Ease::Linear,
        cam: crate::project::Camera {
            center: [100.5, 13.75],
            zoom: 15.,
            pitch: 55.,
            bearing: 21.,
        },
        style: None,
        labels: None,
        dim: 0.,
        transition: Default::default(),
        zoom_delay: 0.,
        zoom_dur: None, camera_phase: None,
    });
    if let Layer::Marker { screen_anchor, .. } = &mut map.layers[1] {
        *screen_anchor = None;
    }
    let upright = frame(&mut gpu, &map, 1.2);
    if let Layer::Marker { flat, .. } = &mut map.layers[1] {
        *flat = true;
    }
    let flat = frame(&mut gpu, &map, 1.2);
    assert!(counts(&upright).0 > 80 && counts(&flat).0 > 35);
    assert!(flat != upright);

    let path = dir.path().join("drawing.omv");
    crate::project::save(&project, &path).unwrap();
    let mut loaded = crate::project::load(&path).unwrap();
    loaded.export = project.export;
    assert!(frame(&mut gpu, &loaded, 0.55) == halfway);
    assert!(frame(&mut gpu, &loaded, 1.2) == full);
    let output = dir.path().join("drawing.webm");
    run(&loaded, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let decoded = decoded_rgba(&output);
    let stride = SIDE * SIDE * 4;
    let (lines, accent) = counts(&decoded[24 * stride..25 * stride]);
    assert!(lines.abs_diff(full_lines) * 3 < full_lines);
    assert!(accent.abs_diff(full_accents) * 2 < full_accents);
    let (lines, accent) = counts(&decoded[11 * stride..12 * stride]);
    assert!(lines.abs_diff(half_lines) * 3 < half_lines);
    assert!(accent < full_accents / 6);
}
