#[test]
#[ignore = "requires GPU and FFmpeg"]
fn pinned_textfx_perspective_survives_a_split_and_matches_webm() {
    use crate::project::{Aspect, Camera, CameraStop, Ease, Layer, TEXT_FX, TextFxStyle};

    const SIDE: usize = 720;
    const FPS: u32 = 24;
    let camera = Camera {
        center: [96.2, 16.8],
        zoom: 13.,
        bearing: 0.,
        pitch: 0.,
    };
    let preset = TEXT_FX
        .iter()
        .find(|preset| preset.style == TextFxStyle::Ticker)
        .unwrap();
    let mut layer = Layer::new_text_fx(preset, [0.25, 0.25]);
    let Layer::TextFx {
        anchor,
        text,
        color,
        accent,
        end,
        ..
    } = &mut layer
    else {
        unreachable!()
    };
    *anchor = Some(camera.center);
    *text = "MAP".into();
    *color = [240, 240, 240, 255];
    *accent = [36, 245, 170, 255];
    *end = 1.25;
    let mut project = Project {
        duration: 1.25,
        auto_duration: false,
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
        layers: vec![layer],
        export: ExportSettings {
            aspect: Aspect::Square,
            format: Format::WebM,
            ..es_mp4(SIDE as u32, FPS)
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
    let mut gpu = Gpu::new(&rs, [SIDE as u32; 2], &project);
    let frame = |gpu: &mut Gpu, project: &Project, t| {
        render_frame(gpu, project, t, FPS, 1, &tiles, &cancel)
            .unwrap()
            .0
    };
    let bounds = |pixels: &[u8]| {
        let points = pixels
            .as_chunks::<4>()
            .0
            .iter()
            .enumerate()
            .filter(|(_, pixel)| pixel[1] >= 125 && pixel[1].saturating_sub(pixel[0]) >= 55)
            .map(|(index, _)| egui::pos2((index % SIDE) as f32, (index / SIDE) as f32))
            .collect::<Vec<_>>();
        assert!(!points.is_empty());
        Rect::from_points(&points)
    };
    let flat = frame(&mut gpu, &project, 0.75);
    assert!((bounds(&flat).center().x - SIDE as f32 * 0.5).abs() < 1.);
    let Layer::TextFx { warp, .. } = &mut project.layers[0] else {
        unreachable!()
    };
    *warp = Some(crate::warp::Warp {
        corners: [[0.33, 0.13], [1.33, 0.25], [1.39, 0.9], [0.39, 1.02]],
        locked: [true, false, false, false],
    });
    let skewed = frame(&mut gpu, &project, 0.75);
    let moved = bounds(&skewed);
    assert!(moved.center().x > bounds(&flat).center().x + 55.);
    assert!(
        skewed != frame(&mut gpu, &project, 0.26),
        "The ticker entrance should differ from its settled frame"
    );

    assert!(crate::timeline::split_layer(&mut project, 0, 0.5));
    let path = dir.path().join("text-overlay.omv.json");
    crate::project::save(&project, &path).unwrap();
    let loaded = crate::project::load(&path).unwrap();
    assert!(
        skewed == frame(&mut gpu, &loaded, 0.75),
        "Reloading the cut changed the rendered frame"
    );
    let output = dir.path().join("text-perspective.webm");
    run(&loaded, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let pixels = decoded_rgba(&output);
    let stride = SIDE * SIDE * 4;
    assert_eq!(pixels.len(), 30 * stride);
    let encoded = bounds(&pixels[18 * stride..19 * stride]);
    assert!(encoded.min.distance(moved.min) < 4. && encoded.max.distance(moved.max) < 4.);
}

#[test]
#[ignore = "requires GPU and FFmpeg"]
fn curved_textfx_bends_subtitle_and_ticker_band_before_warp_and_webm() {
    use crate::project::{Aspect, Layer, TEXT_FX, TextFxStyle};

    const SIDE: usize = 480;
    const FPS: u32 = 20;
    let preset = TEXT_FX
        .iter()
        .find(|p| p.style == TextFxStyle::Ticker)
        .unwrap();
    let mut title = Layer::new_text_fx(preset, [0.5, 0.45]);
    if let Layer::TextFx {
        text,
        color,
        accent,
        size,
        curve,
        end,
        ..
    } = &mut title
    {
        *text = "BANGKOK\nMYANMAR AND THAILAND".into();
        *color = [246, 72, 85, 255];
        *accent = [28, 232, 140, 255];
        *size = 123.;
        *curve = 0.85;
        *end = 1.6;
    }
    let mut original = serde_json::to_value(&title).unwrap();
    original.as_object_mut().unwrap().remove("full_curve");
    let legacy = serde_json::from_value(original.clone()).unwrap();
    let mut project = Project {
        layers: vec![legacy],
        duration: 1.6,
        auto_duration: false,
        export: ExportSettings {
            aspect: Aspect::Square,
            format: Format::WebM,
            ..es_mp4(SIDE as u32, FPS)
        },
        ..Default::default()
    };
    project.background.map = false;
    project.background.color = [12, 19, 28, 255];
    project.ensure_ids();
    let dir = tempfile::tempdir().unwrap();
    let tiles = TileCache::without_workers(dir.path().join("tiles"));
    let rs = test_rs();
    let cancel = AtomicBool::new(false);
    let mut gpu = Gpu::new(&rs, [SIDE as u32; 2], &project);
    let frame = |gpu: &mut Gpu, project: &Project| {
        render_frame(gpu, project, 1., FPS, 1, &tiles, &cancel)
            .unwrap()
            .0
    };

    let rows = |image: &[u8], x: usize, width: usize, cyan: bool| {
        let mut hits = Vec::new();
        for (idx, p) in image.as_chunks::<4>().0.iter().enumerate() {
            let column = idx % SIDE;
            let color = if cyan {
                p[1] >= 135 && p[1].saturating_sub(p[0]) > 85
            } else {
                p[0] >= 172 && p[0].abs_diff(p[1]) < 30 && p[0].abs_diff(p[2]) < 30
            };
            if column.abs_diff(x) <= width && color {
                hits.push(idx / SIDE);
            }
        }
        assert!(!hits.is_empty(), "No matched pixels around column {x}");
        hits.sort_unstable();
        hits[hits.len() / 2]
    };
    let legacy = frame(&mut gpu, &project);
    let (_, legacy_hit) = gpu.tex.title_hits[0];
    original["full_curve"] = serde_json::json!(true);
    project.layers[0] = serde_json::from_value(original.clone()).unwrap();
    let arched = frame(&mut gpu, &project);
    let middle = SIDE / 2;
    for (sample, width, cyan, displacement) in
        [(middle - 110, 4, true, 24), (middle - 87, 12, false, 13)]
    {
        assert!(
            rows(&arched, sample, width, cyan) > rows(&legacy, sample, width, cyan) + displacement
        );
        assert!(rows(&arched, middle, 11, cyan).abs_diff(rows(&legacy, middle, 11, cyan)) < 6);
    }
    let picked = |x, y| {
        gpu.tex
            .title_hit(0, Pos2::new(x as f32 + 0.5, y as f32 + 0.5))
    };
    let outside_flat = arched
        .as_chunks::<4>()
        .0
        .iter()
        .enumerate()
        .any(|(index, p)| {
            let x = index % SIDE;
            let y = index / SIDE;
            let subtitle = p[0] >= 172 && p[0].abs_diff(p[1]) < 30 && p[0].abs_diff(p[2]) < 30;
            subtitle
                && x.abs_diff(middle) < 130
                && y < SIDE * 3 / 4
                && !legacy_hit.contains(Pos2::new(x as f32 + 0.5, y as f32 + 0.5))
                && picked(x, y)
        });
    assert!(
        outside_flat,
        "The curved subtitle must be selectable beyond the legacy hit bounds"
    );
    original["curve"] = serde_json::json!(-0.85);
    project.layers[0] = serde_json::from_value(original.clone()).unwrap();
    assert!(
        rows(&frame(&mut gpu, &project), middle - 87, 12, false) + 13
            < rows(&legacy, middle - 87, 12, false)
    );

    original["curve"] = serde_json::json!(0.85);
    original["warp"] =
        serde_json::json!({ "corners": [[0.06, 0.03], [0.99, 0.09], [1.1, 0.94], [0.12, 1.0]] });
    project.layers[0] = serde_json::from_value(original).unwrap();
    let warped = frame(&mut gpu, &project);
    assert!(warped != arched);
    assert!(crate::timeline::split_layer(&mut project, 0, 0.72));
    let file = dir.path().join("curved-ticker.omv");
    crate::project::save(&project, &file).unwrap();
    let mut reopened = crate::project::load(&file).unwrap();
    reopened.export = project.export;
    assert!(frame(&mut gpu, &reopened) == warped);

    let output = dir.path().join("curved-ticker.webm");
    run(&reopened, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let pixels = decoded_rgba(&output);
    let stride = SIDE * SIDE * 4;
    let encoded = &pixels[FPS as usize * stride..(FPS as usize + 1) * stride];
    for cyan in [false, true] {
        assert!(
            rows(encoded, middle + 40, 16, cyan).abs_diff(rows(&warped, middle + 40, 16, cyan)) < 4
        );
    }
}

#[test]
#[ignore = "requires GPU and FFmpeg"]
fn new_textfx_families_animate_and_match_saved_webm() {
    use crate::project::{Aspect, Layer, TextFxStyle};

    const SIDE: usize = 320;
    const FPS: u32 = 20;
    let families = [
        ("Warm brass", TextFxStyle::BrushedMetal),
        ("Red velvet marquee", TextFxStyle::Marquee),
        ("Blue risograph", TextFxStyle::OffsetPrint),
        ("Blue harbour pennant", TextFxStyle::Pennant),
        ("Indigo timetable", TextFxStyle::SplitFlap),
    ];
    let mut project = Project {
        duration: families.len() as f32 * 1.5,
        auto_duration: false,
        export: ExportSettings {
            aspect: Aspect::Square,
            format: Format::WebM,
            ..es_mp4(SIDE as u32, FPS)
        },
        ..Default::default()
    };
    project.background.map = false;
    project.background.color = [10, 16, 28, 255];
    for (i, (name, style)) in families.iter().enumerate() {
        let entries = crate::textfx_catalog::entries(name, Some(*style));
        assert_eq!(entries.len(), 1);
        let mut layer = entries[0].layer();
        if let Layer::TextFx { text, .. } = &mut layer {
            *text = "BANGKOK\nMYANMAR · THAILAND".into();
        }
        let start = i as f32 * 1.5;
        crate::timeline::set_span(&mut layer, start, start + 1.5);
        project.layers.push(layer);
    }

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("textfx-families.omv");
    crate::project::save(&project, &path).unwrap();
    let mut reopened = crate::project::load(&path).unwrap();
    reopened.export = project.export;
    let tiles = TileCache::without_workers(dir.path().join("tiles"));
    let rs = test_rs();
    let cancel = AtomicBool::new(false);
    let mut gpu = Gpu::new(&rs, [SIDE as u32; 2], &project);
    let frame = |gpu: &mut Gpu, project: &Project, t| {
        render_frame(gpu, project, t, FPS, 1, &tiles, &cancel)
            .unwrap()
            .0
    };
    let center_pixels = |pixels: Vec<u8>| pixels[55 * SIDE * 4..255 * SIDE * 4].to_vec();
    let difference = |a: &[u8], b: &[u8]| {
        a.iter()
            .zip(b)
            .map(|(a, b)| u64::from(a.abs_diff(*b)))
            .sum::<u64>()
    };
    let mut blank = project.clone();
    blank.layers.clear();
    let background = center_pixels(frame(&mut gpu, &blank, 0.));
    let mut references = Vec::new();
    for (i, (name, _)) in families.iter().enumerate() {
        let t = i as f32 * 1.5;
        let preview = center_pixels(frame(&mut gpu, &project, t + 0.95));
        assert!(
            difference(&preview, &background) > 65_000,
            "{name} drew too little"
        );
        assert!(
            difference(
                &preview,
                &center_pixels(frame(&mut gpu, &project, t + 0.12))
            ) > 18_000,
            "{name} has no entrance"
        );
        assert!(
            references
                .iter()
                .all(|other: &Vec<u8>| difference(&preview, other) > 50_000),
            "{name} repeats another preset"
        );
        assert!(
            preview == center_pixels(frame(&mut gpu, &reopened, t + 0.95)),
            "{name} changed after saving"
        );
        references.push(preview);
    }

    let output = dir.path().join("textfx-families.webm");
    run(&reopened, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let pixels = decoded_rgba(&output);
    let stride = SIDE * SIDE * 4;
    assert_eq!(pixels.len(), families.len() * 30 * stride);
    for (i, preview) in references.iter().enumerate() {
        let index = i * 30 + 19;
        let decoded = center_pixels(pixels[index * stride..(index + 1) * stride].to_vec());
        assert!(
            difference(preview, &decoded) < preview.len() as u64 * 4,
            "{} differs in WebM",
            families[i].0
        );
    }
}
