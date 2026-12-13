#[test]
#[ignore = "requires GPU and FFmpeg"]
fn pinned_text_places_ground_and_standing_planes_before_webm_export() {
    use crate::project::{Aspect, Camera, CameraStop, Ease, Layer, TextAnim};

    let camera = Camera {
        center: [96.2, 16.8],
        zoom: 14.,
        bearing: 20.,
        pitch: 42.,
    };
    let mut title = Layer::new_title("Yangon".into(), [0.5, 0.5], 0.);
    let Layer::Title {
        anchor,
        color,
        anim,
        size,
        end,
        ..
    } = &mut title
    else {
        unreachable!()
    };
    *anchor = Some(camera.center);
    *color = [55, 245, 204, 255];
    *size = 154.;
    *anim = TextAnim::Fade;
    *end = 1.2;
    let mut project = Project {
        duration: 1.2,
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
        layers: vec![title],
        export: ExportSettings {
            aspect: Aspect::Square,
            format: Format::WebM,
            ..es_mp4(320, 20)
        },
        ..Default::default()
    };
    project.labels = false;
    project.background.map = true;
    project.background.color = [15, 20, 28, 255];
    project.ensure_ids();
    let dir = tempfile::tempdir().unwrap();
    let tiles = TileCache::without_workers(dir.path().join("tiles"));
    let view = crate::geo::View::new(&camera, [320., 320.], false);
    let tile = std::sync::Arc::new(egui::ColorImage::filled(
        [16, 16],
        egui::Color32::from_rgb(15, 20, 28),
    ));
    for id in view.visible_tiles(project.style.max_zoom()) {
        tiles.insert_ready(
            TileKey {
                url: project.style.url(),
                id,
            },
            tile.clone(),
        );
    }
    let rs = test_rs();
    let cancel = AtomicBool::new(false);
    let mut gpu = Gpu::new(&rs, [320, 320], &project);
    let is_cyan = |pixel: &[u8; 4]| pixel[1] > 115 && pixel[1].saturating_sub(pixel[0]) > 65;
    let point = |i| Pos2::new((i % 320) as f32 + 0.5, (i / 320) as f32 + 0.5);
    let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(320., 320.));
    let cyan_bounds = |pixels: &[u8]| {
        let points = pixels
            .as_chunks::<4>()
            .0
            .iter()
            .enumerate()
            .filter(|(_, pixel)| is_cyan(pixel))
            .map(|(index, _)| point(index))
            .collect::<Vec<_>>();
        assert!(!points.is_empty(), "No visible label");
        Rect::from_points(&points)
    };
    let frame = |gpu: &mut Gpu, project: &Project, t| {
        render_frame(gpu, project, t, 20, 1, &tiles, &cancel)
            .unwrap()
            .0
    };
    let billboard = cyan_bounds(&frame(&mut gpu, &project, 0.8));
    let mut saved = serde_json::to_value(&project.layers[0]).unwrap();
    saved["map_text"] = serde_json::json!({ "mode": "Ground", "zoom": 14., "heading": 10. });
    project.layers[0] = serde_json::from_value(saved.clone()).unwrap();
    let ground = cyan_bounds(&frame(&mut gpu, &project, 0.8));
    assert!(
        ground.height() < billboard.height() * 0.9,
        "{ground:?} and {billboard:?}"
    );
    saved["map_text"] =
        serde_json::json!({ "mode": "Standing", "zoom": 14., "heading": 10., "tilt": 12. });
    project.layers[0] = serde_json::from_value(saved.clone()).unwrap();
    let flat = frame(&mut gpu, &project, 0.8);
    let standing = cyan_bounds(&flat);
    assert!(standing.bottom() <= ground.center().y + 3.);
    assert!(standing.top() + 10. < ground.top());

    saved["map_text"]["thickness"] = serde_json::json!(700.);
    project.layers[0] = serde_json::from_value(saved).unwrap();
    let relief = frame(&mut gpu, &project, 0.8);
    let side: Vec<_> = relief
        .as_chunks::<4>()
        .0
        .iter()
        .zip(flat.as_chunks::<4>().0)
        .enumerate()
        .filter(|(_, (raised, flat))| is_cyan(raised) && flat[1] < 40)
        .map(|(index, _)| point(index))
        .collect();
    assert!(
        side.len() > 30,
        "Only {} new pixels in the relief",
        side.len()
    );
    let hit = |gpu: &Gpu, p| {
        gpu.tex
            .models
            .content_at(&project, 0.8, camera, &view, rect, p)
            .unwrap()
    };
    assert!(
        side.iter()
            .step_by(5)
            .take(24)
            .any(|&p| hit(&gpu, p) == Some(0))
    );
    assert_eq!(hit(&gpu, Pos2::new(20.5, 20.5)), None);

    let expected = cyan_bounds(&relief);
    let file = dir.path().join("standing-text.omv");
    crate::project::save(&project, &file).unwrap();
    let mut reopened = crate::project::load(&file).unwrap();
    reopened.export = project.export;
    assert!(crate::timeline::split_layer(&mut reopened, 0, 0.6));
    assert!(
        !frame(&mut gpu, &reopened, 0.8)
            .iter()
            .zip(&relief)
            .any(|(a, b)| a.abs_diff(*b) > 1)
    );
    assert!(
        !frame(&mut gpu, &reopened, 0.6)
            .iter()
            .zip(frame(&mut gpu, &project, 0.6))
            .any(|(a, b)| a.abs_diff(b) > 1)
    );

    let output = dir.path().join("standing-text.webm");
    run(&reopened, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let pixels = decoded_rgba(&output);
    let stride = 320 * 320 * 4;
    assert_eq!(pixels.len(), 24 * stride);
    let encoded = cyan_bounds(&pixels[16 * stride..17 * stride]);
    assert!(encoded.center().distance(expected.center()) < 4.);
}
