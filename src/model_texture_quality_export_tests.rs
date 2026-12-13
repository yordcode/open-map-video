#[test]
#[ignore = "requires GPU and FFmpeg"]
fn model_texture_quality_reuses_capped_materials_and_survives_export() {
    use crate::project::{Aspect, Camera, CameraStop, Ease, Layer};
    use openmapvideo_model3d::model_texture::Quality;

    let model = crate::model3d::fixture_large_texture();
    let asset = model.asset.clone();
    let camera = Camera {
        center: [0., 0.],
        zoom: 17.,
        pitch: 45.,
        bearing: 0.,
    };
    let mut project = Project {
        layers: vec![Layer::Model(model)],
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
        duration: 1.,
        auto_duration: false,
        export: ExportSettings {
            aspect: Aspect::Square,
            format: Format::WebM,
            ..es_mp4(720, 24)
        },
        ..Default::default()
    };
    project.background.map = false;
    let dir = tempfile::tempdir().unwrap();
    let rs = test_rs();
    let size = project.export.size();
    let tiles = TileCache::without_workers(dir.path().join("tiles"));
    let cancel = AtomicBool::new(false);
    let mut gpu = Gpu::new(&rs, size, &project);
    let render = |gpu: &mut Gpu, project: &Project| {
        render_frame(gpu, project, 0.25, 24, 1, &tiles, &cancel)
            .unwrap()
            .0
    };
    let layer = |p: &Project| match &p.layers[0] {
        Layer::Model(model) => model.clone(),
        _ => unreachable!(),
    };
    let mut previous_cost = usize::MAX;
    let mut previous_view = None;
    for quality in [Quality::Full, Quality::Balanced, Quality::Light] {
        let Layer::Model(layer) = &mut project.layers[0] else {
            unreachable!()
        };
        layer.texture_quality = quality;
        let layer = layer.clone();
        let pixels = render(&mut gpu, &project);
        let view = gpu.tex.models.resident(0, &layer).unwrap();
        let cost = gpu.tex.models.resident_cost(0);
        assert!(cost < previous_cost);
        if let Some(previous) = &previous_view {
            assert!(!Arc::ptr_eq(previous, &view));
        }
        previous_view = Some(view.clone());
        previous_cost = cost;
        assert!(
            pixels
                .as_chunks::<4>()
                .0
                .iter()
                .any(|[r, g, b, _]| *g > 140 && *r < 70 && *b < 110)
        );
        let mut moved = project.clone();
        moved.stops[0].cam.bearing += 20.;
        assert!(pixels != render(&mut gpu, &moved));
        assert!(Arc::ptr_eq(
            &view,
            &gpu.tex.models.resident(0, &layer).unwrap()
        ));
        assert_eq!(view.texture_uploads(), 2);
    }
    let preview = render(&mut gpu, &project);
    let path = dir.path().join("model-quality.omv");
    crate::project::save(&project, &path).unwrap();
    let project = crate::project::load(&path).unwrap();
    assert_eq!(layer(&project).texture_quality, Quality::Light);
    assert_eq!(layer(&project).asset, asset);
    assert!(preview == render(&mut gpu, &project));
    let output = dir.path().join("model-quality.webm");
    run(&project, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let decoded = crate::video::decode_frame(&output, 0.25, 720, &cancel).unwrap();
    let mean = preview
        .iter()
        .zip(decoded.as_raw())
        .map(|(a, b)| f64::from(a.abs_diff(*b)))
        .sum::<f64>()
        / preview.len() as f64;
    assert!(mean < 2., "mean channel error {mean}");
}
