#[test]
#[ignore = "requires GPU and FFmpeg"]
fn editor_model_shadows_match_ground_geometry_animated_cuts_and_encoded_frames() {
    use crate::project::{Camera, CameraStop, Ease, Layer};
    let mut model = crate::model3d::fixture_embedded(None);
    model.shadows.cast = true;
    model.shadows.cast_strength = 0.5;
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
        sun: crate::model3d::Sun {
            azimuth: 0.,
            elevation: 45.,
            ..Default::default()
        },
        ..Default::default()
    };
    project.background.map = false;
    project.ensure_ids();
    let rs = test_rs();
    let tiles = TileCache::without_workers(std::env::temp_dir());
    let cancel = AtomicBool::new(false);
    let mut gpu = Gpu::new(&rs, [640, 480], &project);
    let mut reference = Gpu::new(&rs, [640, 480], &project);
    let render = |gpu: &mut Gpu, p: &Project, time| {
        render_frame(gpu, p, time, 10, 1, &tiles, &cancel)
            .unwrap()
            .0
    };
    let baked = |source: &Project, time: f32, lift: f32| {
        let mut p = source.clone();
        let Layer::Model(model) = &mut p.layers[0] else {
            panic!()
        };
        model.asset =
            crate::model3d::fixture_embedded(Some((if lift > 0. { 1 } else { 0 }, time as f64)))
                .asset;
        model.shadows = Default::default();
        let shift = if lift > 0. { 0. } else { 150. * time };
        // Known north sun at 45 degrees: ground displacement equals height toward south.
        let mut ground = crate::model_shadows::fixture_ground(
            [
                [-100. + shift, 0., 100. * lift],
                [100. + shift, 0., 100. * lift],
                [shift, 0., 200. + 100. * lift],
            ],
            0.5,
        );
        if p.background.map {
            ground.elevation = 0.1;
        }
        p.layers.push(Layer::Model(ground));
        p.ensure_ids();
        p
    };
    let mut frames = Vec::new();
    let mut identity = None;
    for time in [0.2, 0.8, 1.2] {
        let actual = render(&mut gpu, &project, time);
        let expected = render(&mut reference, &baked(&project, time, 0.), time);
        let error: u64 = actual
            .iter()
            .zip(&expected)
            .map(|(a, b)| a.abs_diff(*b) as u64)
            .sum();
        assert!(
            (error as f64) / (actual.len() as f64) < 0.2,
            "ground reference {time}"
        );
        if let Some(identity) = identity {
            assert_eq!(gpu.tex.models.view_identity(0), Some(identity));
        } else {
            identity = gpu.tex.models.view_identity(0);
        }
        frames.push(actual);
    }
    assert_ne!(frames[0], frames[1]);
    assert_eq!(gpu.tex.models.stats(), (1, 1));
    assert_eq!(gpu.tex.models.shadow_allocations(), 1);
    assert_eq!(gpu.tex.models.texture_uploads(), 2);
    let probe = |size: [u32; 2], time: f32| {
        let view = crate::geo::View::new(&camera, [size[0] as f32, size[1] as f32], false);
        let clip = view.model_to_clip([0., 0.]).unwrap()
            * glam::DVec3::new(150. * time as f64, 0., 90.).extend(1.);
        (((1. - clip.y / clip.w) * size[1] as f64 / 2.) as usize * size[0] as usize
            + ((clip.x / clip.w + 1.) * size[0] as f64 / 2.) as usize)
            * 4
    };
    let mut bare = project.clone();
    let Layer::Model(model) = &mut bare.layers[0] else {
        panic!()
    };
    model.shadows.cast = false;
    let no_shadow = render(&mut reference, &bare, 0.8);
    let sample = probe([640, 480], 0.8);
    assert!(
        (frames[1][sample + 2] as i16) + 3 < no_shadow[sample + 2] as i16,
        "shadow must darken known ground"
    );
    let path = std::env::temp_dir().join(format!("omv-shadow-project-{}.json", std::process::id()));
    crate::project::save(&project, &path).unwrap();
    let loaded = crate::project::load(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    assert_eq!(frames[1], render(&mut gpu, &loaded, 0.8));
    let mut split = project.clone();
    assert!(crate::timeline::split_layer(&mut split, 0, 0.5));
    assert_eq!(frames[1], render(&mut gpu, &split, 0.8));
    let mut trim = project.clone();
    assert!(crate::timeline::trim_before(&mut trim, 0.5));
    assert_eq!(frames[1], render(&mut gpu, &trim, 0.3));
    let mut lifted = project.clone();
    lifted.meta[0].model_motion.playback.clip = 1;
    let actual = render(&mut gpu, &lifted, 0.8);
    let expected = render(&mut reference, &baked(&lifted, 0.8, 0.8), 0.8);
    let error: u64 = actual
        .iter()
        .zip(expected)
        .map(|(a, b)| a.abs_diff(b) as u64)
        .sum();
    assert!(
        (error as f64) / (actual.len() as f64) < 0.2,
        "lifted animation shadow"
    );
    let mut map = project.clone();
    map.background.map = true;
    let actual = render(&mut gpu, &map, 0.8);
    let expected = render(&mut reference, &baked(&map, 0.8, 0.), 0.8);
    let error: u64 = actual
        .iter()
        .zip(expected)
        .map(|(a, b)| a.abs_diff(b) as u64)
        .sum();
    assert!(
        (error as f64) / (actual.len() as f64) < 0.25,
        "map shadow reference"
    );
    let mut combined = project.clone();
    let motion = &mut combined.meta[0].model_motion;
    motion.rotation[1].insert(0., 15., Ease::Linear);
    motion.rotation[1].insert(2., 75., Ease::Linear);
    motion.scale.insert(0., 100., Ease::Linear);
    motion.scale.insert(2., 140., Ease::Linear);
    motion.elevation.insert(0., 0., Ease::Linear);
    motion.elevation.insert(2., 40., Ease::Linear);
    motion.spin.enabled = true;
    motion.spin.seconds = 12.;
    let mut path =
        crate::motion_path::Path::new(vec![[-0.0005, 0.], [0.0005, 0.]], 0., 2.).unwrap();
    path.auto_rotate = false;
    motion.path = Some(path);
    let actual = render(&mut gpu, &combined, 1.);
    let mut known = project.clone();
    let mut body = crate::model3d::fixture_embedded(Some((0, 1.)));
    body.meters_per_unit = 120.;
    body.elevation = 20.;
    body.rotation[1] = 75.;
    let (s, c) = 75_f32.to_radians().sin_cos();
    let ground = crate::model_shadows::fixture_ground(
        [
            [60. * c, 0., 20. - 60. * s],
            [300. * c, 0., 20. - 300. * s],
            [180. * c, 0., 260. - 180. * s],
        ],
        0.5,
    );
    known.layers = vec![Layer::Model(body), Layer::Model(ground)];
    known.meta.clear();
    known.ensure_ids();
    let expected = render(&mut reference, &known, 1.);
    let error: u64 = actual
        .iter()
        .zip(expected)
        .map(|(a, b)| a.abs_diff(b) as u64)
        .sum();
    assert!(
        (error as f64) / (actual.len() as f64) < 0.2,
        "combined property/path/spin shadow"
    );
    project.duration = 1.5;
    project.export = ExportSettings {
        format: Format::WebM,
        ..es_mp4(320, 10)
    };
    let output = std::env::temp_dir().join(format!("omv-shadow-model-{}.webm", std::process::id()));
    run(&project, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    assert_eq!(count_frames(&output), 15);
    let mut target = Gpu::new(&rs, project.export.size(), &project);
    for time in [0.2, 0.8, 1.2] {
        let expected = render(&mut target, &project, time);
        let decoded = crate::video::decode_frame(&output, time, 640, &cancel).unwrap();
        let p = probe(project.export.size(), time);
        assert!(decoded.as_raw()[p + 2].abs_diff(expected[p + 2]) < 12);
        let error: u64 = expected
            .iter()
            .zip(decoded.as_raw())
            .map(|(a, b)| a.abs_diff(*b) as u64)
            .sum();
        assert!((error as f64) / (expected.len() as f64) < 2.);
    }
    image::save_buffer(
        std::env::temp_dir().join("omv_editor_model_shadow.png"),
        &frames[1],
        640,
        480,
        image::ColorType::Rgba8,
    )
    .unwrap();
}

#[test]
#[ignore = "requires GPU and FFmpeg"]
fn editor_contact_and_material_shadows_have_expected_pixels_and_controls() {
    use crate::project::{Camera, CameraStop, Ease, Layer};
    let camera = Camera {
        center: [0., 0.],
        zoom: 17.,
        pitch: 45.,
        bearing: 0.,
    };
    let mut model = crate::model3d::fixture_cutout();
    model.shadows.cast = true;
    model.shadows.cast_strength = 0.8;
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
        sun: crate::model3d::Sun {
            azimuth: 0.,
            elevation: 45.,
            ..Default::default()
        },
        ..Default::default()
    };
    project.background.map = false;
    project.ensure_ids();
    let rs = test_rs();
    let tiles = TileCache::without_workers(std::env::temp_dir());
    let cancel = AtomicBool::new(false);
    let mut gpu = Gpu::new(&rs, [640, 480], &project);
    let render =
        |gpu: &mut Gpu, p: &Project| render_frame(gpu, p, 1., 10, 1, &tiles, &cancel).unwrap().0;
    let probe = |x: f64, z: f64| {
        let view = crate::geo::View::new(&camera, [640., 480.], false);
        let p = view.model_to_clip([0., 0.]).unwrap() * glam::DVec3::new(x, 0., z).extend(1.);
        (((1. - p.y / p.w) * 240.) as usize * 640 + ((p.x / p.w + 1.) * 320.) as usize) * 4
    };
    let mut bare = project.clone();
    let Layer::Model(model) = &mut bare.layers[0] else {
        panic!()
    };
    model.shadows.cast = false;
    let background = render(&mut gpu, &bare);
    let cutout = render(&mut gpu, &project);
    let hole = probe(-50., 50.);
    let kept = probe(50., 50.);
    assert_eq!(&cutout[hole..hole + 3], &background[hole..hole + 3]);
    assert!(cutout[kept + 2] + 3 < background[kept + 2]);
    let mut opaque = project.clone();
    let Layer::Model(model) = &mut opaque.layers[0] else {
        panic!()
    };
    model.asset = crate::model3d::fixture_textured().asset;
    let solid = render(&mut gpu, &opaque);
    assert!(solid[hole + 2] + 3 < background[hole + 2]);
    let mut blended = opaque.clone();
    let Layer::Model(model) = &mut blended.layers[0] else {
        panic!()
    };
    model.asset = crate::model3d::fixture_blended([1., 1., 1., 0.5]).asset;
    let partial = render(&mut gpu, &blended);
    assert!(partial[kept + 2] > solid[kept + 2]);
    assert!(partial[kept + 2] < background[kept + 2]);
    let far = probe(0., 300.);
    let mut stretched = opaque.clone();
    stretched.sun.shadow_stretch = 2.;
    let Layer::Model(model) = &mut stretched.layers[0] else {
        panic!()
    };
    model.shadows.length = 2.;
    let long = render(&mut gpu, &stretched);
    assert!(long[far + 2] + 3 < solid[far + 2]);
    let mut contact = project.clone();
    let Layer::Model(model) = &mut contact.layers[0] else {
        panic!()
    };
    *model = crate::model3d::fixture_color([1., 1., 1., 1.]);
    model.rotation[0] = 45.;
    model.shadows.contact = true;
    model.shadows.contact_strength = 0.8;
    let soft = render(&mut gpu, &contact);
    let identity = gpu.tex.models.view_identity(0);
    let z = 50_f64.sqrt() * 10.;
    let center = probe(0., z);
    let edge = probe(80., z);
    assert!(soft[center + 2] < soft[edge + 2]);
    assert!(soft[edge + 2] < background[edge + 2]);
    let mut raised = contact.clone();
    let Layer::Model(model) = &mut raised.layers[0] else {
        panic!()
    };
    model.elevation = 50.;
    let faded = render(&mut gpu, &raised);
    assert!(faded[center + 2] > soft[center + 2]);
    assert_eq!(gpu.tex.models.view_identity(0), identity);
    assert_eq!(gpu.tex.models.shadow_allocations(), 1);
    let mut large = contact.clone();
    let Layer::Model(model) = &mut large.layers[0] else {
        panic!()
    };
    model.shadows.contact_size = 2.;
    let wide = render(&mut gpu, &large);
    let outside = probe(170., z);
    assert!(wide[outside + 2] < soft[outside + 2]);
    assert_eq!(gpu.tex.models.stats(), (1, 1));
    let mut invalid = contact.clone();
    invalid.sun.shadow_stretch = f32::NAN;
    assert!(render_frame(&mut gpu, &invalid, 1., 10, 1, &tiles, &cancel).is_err());
    assert_eq!(soft, render(&mut gpu, &contact));
    image::save_buffer(
        std::env::temp_dir().join("omv_editor_contact_shadow.png"),
        &soft,
        640,
        480,
        image::ColorType::Rgba8,
    )
    .unwrap();
    image::save_buffer(
        std::env::temp_dir().join("omv_editor_cutout_shadow.png"),
        &cutout,
        640,
        480,
        image::ColorType::Rgba8,
    )
    .unwrap();
    let mut controls = Gpu::new(&rs, [440, 1800], &project);
    controls
        .ctx
        .all_styles_mut(|style| style.animation_time = 0.);
    let mut app = crate::app::App::with_tiles(
        &controls.ctx,
        TileCache::without_workers(std::env::temp_dir()),
    );
    app.project = project.clone();
    app.sel = crate::timeline::Selection::Layer(0);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while !matches!(
        app.model_clip_state(0),
        crate::model_playback::InfoState::Ready(_)
    ) {
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let before = app.project.clone();
    let mut expanded = false;
    let mut pixels = Vec::new();
    for _ in 0..3 {
        pixels = controls
            .render(|p, r, _| {
                let mut root = egui::Ui::new(
                    p.ctx().clone(),
                    egui::Id::unique("model-shadow-controls"),
                    egui::UiBuilder::new().max_rect(r),
                );
                egui::CentralPanel::default().show(&mut root, |ui| {
                    let response = app.project.sun.inspector(ui);
                    expanded = response.body_response.is_some();
                    let mut state =
                        egui::collapsing_header::CollapsingState::load_with_default_open(
                            ui.ctx(),
                            response.header_response.id,
                            true,
                        );
                    state.set_open(true);
                    state.store(ui.ctx());
                    ui.separator();
                    crate::inspector::show(ui, &mut app);
                });
            })
            .unwrap();
    }
    assert!(expanded);
    assert_eq!(before, app.project);
    image::save_buffer(
        std::env::temp_dir().join("omv_editor_shadow_controls.png"),
        &pixels,
        440,
        1800,
        image::ColorType::Rgba8,
    )
    .unwrap();
}
