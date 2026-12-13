#[test]
#[ignore = "requires GPU and FFmpeg"]
fn obj_model_survives_reopening_and_webm_without_source_files() {
    use crate::project::{Aspect, Camera, CameraStop, Ease, Layer};
    use openmapvideo_model3d::model_asset::Asset;

    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("pavilion.obj");
    let material = dir.path().join("pavilion.mtl");
    std::fs::write(&material, "newmtl red\nKd 0.95 0.10 0.03\n").unwrap();
    std::fs::write(
        &source,
        "mtllib pavilion.mtl
o Pavilion
v -1 0 -1
v 1 0 -1
v 1 0 1
v -1 0 1
v 0 2 0
usemtl red
f 1 2 3 4
f 2 1 5
f 3 2 5
f 4 3 5
f 1 4 5
",
    )
    .unwrap();
    let (direct, _) = Asset::import_animated(&source).unwrap();
    let path = dir.path().join("pavilion.zip");
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    for (name, input) in [
        ("scene/pavilion.obj", &source),
        ("scene/pavilion.mtl", &material),
    ] {
        zip.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        std::io::copy(&mut std::fs::File::open(input).unwrap(), &mut zip).unwrap();
    }
    zip.finish().unwrap();
    use crate::model3d::archive::{Action, Picker};
    let ctx = egui::Context::default();
    let mut picker = Picker::start(path.clone(), ctx.clone()).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let choice = loop {
        let mut action = None;
        let mut frame = ctx.run_ui(Default::default(), |_| action = picker.show(&ctx));
        frame.textures_delta.clear();
        if let Some(Action::Import(choice)) = action {
            break choice;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "ZIP chooser did not open"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    let mut job = picker.import(choice).unwrap();
    let asset = loop {
        if let Some(result) = job.poll() {
            break result.unwrap().0;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "ZIP import did not finish"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    assert_eq!(asset, direct);
    std::fs::remove_file(path).unwrap();
    let anchor = [96.16, 16.78];
    let model = crate::model3d::Layer {
        asset,
        anchor,
        elevation: 0.,
        meters_per_unit: 160.,
        rotation: [0.; 3],
        brightness: 1.,
        texture_quality: Default::default(),
        up_axis: Default::default(),
        physical_placement: Default::default(),
        shadows: Default::default(),
        start: 0.,
        end: 1.,
    };
    let mut project = Project {
        duration: 1.,
        layers: vec![Layer::Model(model)],
        stops: vec![CameraStop {
            t: 0.,
            hold: 0.,
            ease: Ease::Linear,
            cam: Camera {
                center: anchor,
                zoom: 16.,
                pitch: 35.,
                bearing: 10.,
            },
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
    project.background.color = [22, 28, 40, 255];
    let saved = dir.path().join("pavilion.omv.json");
    crate::project::save(&project, &saved).unwrap();
    std::fs::remove_file(source).unwrap();
    std::fs::remove_file(material).unwrap();
    let reopened = crate::project::load(&saved).unwrap();
    assert_eq!(reopened.layers, project.layers);

    let rs = test_rs();
    let cache = TileCache::without_workers(dir.path().join("tiles"));
    let cancel = AtomicBool::new(false);
    let mut gpu = Gpu::new(&rs, [720, 720], &reopened);
    let pixels = render_frame(&mut gpu, &reopened, 0.5, 24, 1, &cache, &cancel)
        .unwrap()
        .0;
    let red = |pixels: &[u8]| {
        pixels
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[0] > 100 && p[0].saturating_sub(p[1]) > 40)
            .count()
    };
    let area = red(&pixels);
    assert!(area > 1000, "Imported model was not visible");
    let output = dir.path().join("pavilion.webm");
    assert!(
        run(&reopened, &output, &rs, &cache, &AtomicU32::new(0), &cancel)
            .unwrap()
            .is_empty()
    );
    let decoded = decoded_rgba(&output);
    let stride = 720 * 720 * 4;
    let encoded = red(&decoded[12 * stride..13 * stride]);
    assert!(encoded.abs_diff(area) < area / 10);
}
