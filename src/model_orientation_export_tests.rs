#[test]
#[ignore = "requires GPU and FFmpeg"]
fn z_up_models_keep_roof_attachments_shadows_and_fireworks_aligned_in_export() {
    use crate::model_attachment::tests::{image_layer, reference_plane_material};
    use crate::model3d::UpAxis;
    use crate::project::{Aspect, Camera, CameraStop, Ease, Layer};

    let points = [
        [-120., 45., 0.],
        [120., 45., 0.],
        [120., 230., 0.],
        [-120., 230., 0.],
    ];
    let color = [0.08, 0.64, 0.22, 1.];
    let mut model = reference_plane_material(points.map(|[x, y, z]| [x, -z, y]), color, "OPAQUE");
    model.up_axis = UpAxis::Z;
    model.rotation[1] = 25.;
    model.shadows.contact = true;
    let mut baked = reference_plane_material(points, color, "OPAQUE");
    baked.rotation = model.rotation;
    baked.shadows = model.shadows;
    let camera = Camera {
        center: [0., 0.],
        zoom: 17.,
        pitch: 40.,
        bearing: 0.,
    };
    let mut project = Project {
        layers: vec![Layer::Model(model), image_layer([240, 25, 80, 255])],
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
            ..es_mp4(720, 24)
        },
        ..Default::default()
    };
    project.background.map = false;
    crate::model_attachment::attach(&mut project, 1, 0, 0.75).unwrap();
    let settings = &mut project
        .meta_mut(1)
        .model_attachment
        .as_mut()
        .unwrap()
        .settings;
    settings.size = [90., 45.];
    settings.offset = [8., 30., 15.];
    project.meta_mut(0).model_motion.fireworks = Some(crate::model_fireworks::Settings {
        duration: 2.,
        height: 85.,
        volleys: 1,
        ..Default::default()
    });
    let mut reference = project.clone();
    reference.layers[0] = Layer::Model(baked.clone());
    let crate::model_attachment::Source::Model { digest, .. } = &mut reference
        .meta_mut(1)
        .model_attachment
        .as_mut()
        .unwrap()
        .source
    else {
        unreachable!()
    };
    *digest = baked.asset.digest;

    let dir = tempfile::tempdir().unwrap();
    let rs = test_rs();
    let tiles = TileCache::without_workers(dir.path().join("tiles"));
    let cancel = AtomicBool::new(false);
    let size = project.export.size();
    let mut gpu = Gpu::new(&rs, size, &project);
    let time = 1.25;
    let render = |gpu: &mut Gpu, p: &Project| {
        render_frame(gpu, p, time, 24, 1, &tiles, &cancel)
            .unwrap()
            .0
    };
    let corrected = render(&mut gpu, &project);
    let expected = render(&mut gpu, &reference);
    assert!(
        corrected
            .as_chunks::<4>()
            .0
            .iter()
            .any(|[r, g, b, _]| *r > 195 && *g < 50 && *b > 45)
    );
    let mean = |a: &[u8], b: &[u8]| {
        assert_eq!(a.len(), b.len());
        a.iter()
            .zip(b)
            .map(|(a, b)| f64::from(a.abs_diff(*b)))
            .sum::<f64>()
            / a.len() as f64
    };
    assert!(mean(&corrected, &expected) < 0.1);
    let path = dir.path().join("orientation.omv");
    crate::project::save(&project, &path).unwrap();
    let project = crate::project::load(&path).unwrap();
    assert!(matches!(&project.layers[0], Layer::Model(model) if model.up_axis == UpAxis::Z));
    assert!(render(&mut gpu, &project) == corrected);
    let output = dir.path().join("orientation.webm");
    run(&project, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let decoded = crate::video::decode_frame(&output, time, 720, &cancel).unwrap();
    assert!(mean(&corrected, decoded.as_raw()) < 2.);
}
