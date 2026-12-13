#[test]
#[ignore = "requires GPU and FFmpeg"]
fn regional_flags_marker_shells_and_nameplates_export_together() {
    use crate::marker_badge::{Finish, Label, ShapeKind};
    use crate::project::{Aspect, Layer};

    const SIDE: usize = 420;
    const FPS: u32 = 10;
    let marker = |at, icon: &str, label: &str| {
        let mut layer = Layer::new_marker([100.5, 13.75], label.into(), [20, 75, 130, 255], 0.);
        if let Layer::Marker {
            screen_anchor,
            icon: key,
            size,
            label_size,
            border,
            end,
            ..
        } = &mut layer
        {
            *screen_anchor = Some(at);
            *key = icon.into();
            *size = 200.;
            *label_size = 32.;
            *border = 0.;
            *end = Some(1.);
        }
        layer
    };
    let mut project = Project {
        layers: vec![
            marker([0.23, 0.26], crate::regional_flags::MYANMAR, ""),
            marker([0.48, 0.49], crate::regional_flags::THAILAND, "Thailand"),
            marker([0.26, 0.76], "svg:dam", "Dam"),
        ],
        duration: 1.,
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
    project.background.color = [11, 16, 25, 255];
    if let Layer::Marker { badge, .. } = &mut project.layers[1] {
        badge.shape = ShapeKind::Diamond;
        badge.finish = Finish::Metal;
        badge.accent = [236, 160, 38, 255];
        badge.label = Label::Nameplate;
        badge.label_fill = [209, 38, 152, 255];
        badge.label_ink = [255, 243, 198, 255];
    }
    if let Layer::Marker { badge, .. } = &mut project.layers[2] {
        badge.shape = ShapeKind::Rounded;
        badge.finish = Finish::Glass;
        badge.ink = [57, 242, 104, 255];
        badge.label = Label::Pill;
    }
    let dir = tempfile::tempdir().unwrap();
    let tiles = TileCache::without_workers(dir.path().join("tiles"));
    let rs = test_rs();
    let cancel = AtomicBool::new(false);
    let mut gpu = Gpu::new(&rs, [SIDE as u32; 2], &project);
    let frame = |gpu: &mut Gpu, p: &Project| {
        render_frame(gpu, p, 0.5, FPS, 1, &tiles, &cancel)
            .unwrap()
            .0
    };
    let actual = frame(&mut gpu, &project);
    let pixel = |rgba: &[u8], x: usize, y: usize| -> [u8; 3] {
        rgba[(y * SIDE + x) * 4..][..3].try_into().unwrap()
    };
    let verify_flags = |rgba: &[u8], tolerance: u8| {
        let samples = [
            ([69, 92], [255, 205, 0]),
            ([69, 108], [67, 176, 42]),
            ([69, 128], [238, 39, 55]),
            ([96, 110], [255; 3]),
            ([191, 195], [165, 25, 49]),
            ([191, 199], [244, 245, 248]),
            ([191, 205], [45, 42, 74]),
        ];
        for ([x, y], expected) in samples {
            let actual = pixel(rgba, x, y);
            assert!(
                actual
                    .iter()
                    .zip(expected)
                    .all(|(a, b)| a.abs_diff(b) <= tolerance),
                "flag at ({x}, {y}): expected {expected:?}, got {actual:?}"
            );
        }
    };
    verify_flags(&actual, 3);
    let counts = |rgba: &[u8]| {
        let pixels = rgba.as_chunks::<4>().0;
        let plate = pixels
            .iter()
            .filter(|p| p[0] > 145 && p[1] < 95 && p[2] > 100)
            .count();
        let tinted_svg = pixels[SIDE * 285..]
            .iter()
            .filter(|p| p[1] > 160 && p[1].saturating_sub(p[0]) > 90)
            .count();
        (plate, tinted_svg)
    };
    let (plate, tint) = counts(&actual);
    assert!(plate > 180 && tint > 60, "{plate}, {tint}");

    let mut variants = Vec::new();
    for (shape, finish) in [
        (ShapeKind::Circle, Finish::Solid),
        (ShapeKind::Hexagon, Finish::Glass),
        (ShapeKind::Shield, Finish::Inset),
        (ShapeKind::Diamond, Finish::Metal),
        (ShapeKind::Octagon, Finish::Inset),
        (ShapeKind::Teardrop, Finish::Glass),
    ] {
        let mut edited = project.clone();
        if let Layer::Marker { badge, .. } = &mut edited.layers[1] {
            badge.shape = shape;
            badge.finish = finish;
            badge.label = Label::Text;
        }
        let painted = frame(&mut gpu, &edited);
        assert_eq!(counts(&painted).0, 0);
        assert!(variants.iter().all(|previous| *previous != painted));
        variants.push(painted);
    }

    assert!(crate::timeline::split_layer(&mut project, 1, 0.4));
    let path = dir.path().join("flag-badges.omv");
    crate::project::save(&project, &path).unwrap();
    let mut reopened = crate::project::load(&path).unwrap();
    reopened.export = project.export;
    assert!(frame(&mut gpu, &reopened) == actual);
    let output = dir.path().join("flag-badges.webm");
    run(&reopened, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let decoded = decoded_rgba(&output);
    let stride = SIDE * SIDE * 4;
    let encoded = &decoded[5 * stride..6 * stride];
    verify_flags(encoded, 24);
    let (encoded_plate, encoded_tint) = counts(encoded);
    assert!(encoded_plate.abs_diff(plate) * 3 < plate);
    assert!(encoded_tint.abs_diff(tint) * 3 < tint);
}
