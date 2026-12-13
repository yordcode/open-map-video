#[test]
#[ignore = "requires GPU and FFmpeg"]
fn raised_region_blocks_preserve_holes_photo_and_encoded_clock() {
    use crate::geo::{View, to_lonlat};
    use crate::project::{
        Aspect, Camera, CameraStop, Ease, ExitFx, Layer, PolygonPart, Region, RegionFx,
    };
    use base64::Engine as _;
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
    let mut tiered = Region::new(
        "Stacked outlines".into(),
        ring(&[
            [90., 295.],
            [300., 295.],
            [300., 365.],
            [225., 365.],
            [225., 480.],
            [90., 480.],
        ]),
    );
    tiered.holes.push(ring(&[
        [130., 330.],
        [190., 330.],
        [190., 420.],
        [130., 420.],
    ]));
    tiered.parts.push(PolygonPart {
        points: ring(&[[100., 600.], [220., 600.], [220., 660.], [100., 660.]]),
        holes: vec![],
    });
    tiered.end = 2.;
    tiered.exit = ExitFx::None;
    tiered.border_width = 0.;
    tiered.effect = RegionFx::Block;
    tiered.controls.outline_block = Some(
        serde_json::from_value(serde_json::json!({
            "motion":{"height":120.,"delay":0.5,"seconds":1.,"curve":"Linear"},
            "tiers":5,"flare":0.,"top":[230,45,35,255],"top_fill":1.,"shadow":0.,"running_light":1.
        }))
        .unwrap(),
    );
    let mut solid = Region::new(
        "Photo-backed block".into(),
        ring(&[[420., 290.], [615., 290.], [615., 470.], [420., 470.]]),
    );
    solid.holes.push(ring(&[
        [480., 320.],
        [550., 320.],
        [550., 430.],
        [480., 430.],
    ]));
    solid.end = 2.;
    solid.exit = ExitFx::None;
    solid.border_width = 0.;
    solid.effect = RegionFx::ImageBlock;
    solid.controls.image_block = Some(
        serde_json::from_value(serde_json::json!({
            "motion":{"height":105.,"delay":0.5,"seconds":1.,"curve":"Linear"},
            "color":[230,158,45,255],"opacity":1.,"wall_shade":0.5,"shadow":0.5
        }))
        .unwrap(),
    );
    let mut image = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(16, 16, image::Rgba([12, 78, 244, 255]))
        .write_to(&mut image, image::ImageFormat::Png)
        .unwrap();
    solid.image = base64::engine::general_purpose::STANDARD.encode(image.into_inner()).into();
    let mut project = Project {
        duration: 2.,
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
        layers: vec![Layer::Region(tiered), Layer::Region(solid)],
        export: ExportSettings {
            aspect: Aspect::Square,
            format: Format::WebM,
            ..es_mp4(720, 24)
        },
        ..Default::default()
    };
    project.background.map = false;
    project.background.color = [65, 82, 96, 255];
    project.ensure_ids();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("blocks.omv.json");
    crate::project::save(&project, &path).unwrap();
    let rebuilt = crate::project::load(&path).unwrap();
    let rs = test_rs();
    let tiles = TileCache::without_workers(dir.path().join("tiles"));
    let cancel = AtomicBool::new(false);
    let mut gpu = Gpu::new(&rs, [720, 720], &project);
    let render =
        |gpu: &mut Gpu, p: &Project, t| render_frame(gpu, p, t, 24, 1, &tiles, &cancel).unwrap().0;
    let file = dir.path().join("blocks.webm");
    run(&rebuilt, &file, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let decoded = decoded_rgba(&file);
    let stride = 720 * 720 * 4;
    assert_eq!(decoded.len(), 48 * stride);
    let rgb = |frame: &[u8], x: usize, y: usize| {
        let i = (y * 720 + x) * 4;
        [frame[i], frame[i + 1], frame[i + 2]]
    };
    for index in [6, 18, 39] {
        let t = index as f32 / 24.;
        let frame = render(&mut gpu, &project, t);
        assert_eq!(frame, render(&mut gpu, &rebuilt, t));
        let encoded = &decoded[index * stride..(index + 1) * stride];
        let delta = frame
            .iter()
            .zip(encoded)
            .map(|(a, b)| u64::from(a.abs_diff(*b)))
            .sum::<u64>();
        assert!(delta < (3 * stride) as u64, "encoded appearance at {t}");
        if index < 39 {
            assert_eq!(
                rgb(&frame, 110, 226),
                [65, 82, 96],
                "raised before clock at {t}"
            );
            let middle = rgb(&frame, 110, 282);
            if index == 6 {
                assert_eq!(middle, [65, 82, 96]);
            } else {
                assert!(middle[0] > 180 && middle[1] < 80, "{middle:?}");
            }
        } else {
            for [x, y] in [[110, 226], [125, 540]] {
                let [r, g, b] = rgb(&frame, x, y);
                assert!(r > 180 && g < 80 && b < 80, "top at {x},{y}: {r} {g} {b}");
            }
            assert_eq!(rgb(&frame, 160, 285), [65, 82, 96], "outline hole");
            assert_eq!(rgb(&frame, 510, 348), [65, 82, 96], "photo hole");
            let [r, g, b] = rgb(&frame, 445, 237);
            assert!(r < 35 && g > 55 && b > 200, "top photo {r} {g} {b}");
            let [r, g, b] = rgb(&frame, 445, 448);
            assert!(r > g && g > b && r > 100, "near wall {r} {g} {b}");
            if let Some(path) = std::env::var_os("OMV_REGION_BLOCK_FIXTURE") {
                image::save_buffer(path, &frame, 720, 720, image::ColorType::Rgba8).unwrap();
            }
        }
    }
}
