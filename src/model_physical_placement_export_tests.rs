#[test]
#[ignore = "requires GPU and FFmpeg"]
fn physical_model_placement_matches_baked_geometry_lighting_and_roof_attachment() {
    use crate::model_attachment::tests::{image_layer, reference_lit_plane};
    use crate::project::{Aspect, Camera, CameraStop, Ease, Layer};

    let points = [
        [-80., 45., -15.],
        [80., 45., -15.],
        [80., 170., 42.],
        [-80., 170., 42.],
    ];
    let color = [0.17, 0.58, 0.37, 1.];
    let mut model = reference_lit_plane(points, color);
    model.physical_placement.axis_scale = [1.35, 0.75, 1.8];
    model.physical_placement.offset = [26., 48.];
    model.elevation = 11.;
    model.shadows.contact = true;
    let baked_points = points.map(|point| {
        model
            .placement()
            .transform_point3(glam::Vec3::from_array(point).as_dvec3())
            .as_vec3()
            .to_array()
    });
    let mut baked = reference_lit_plane(baked_points, color);
    baked.shadows = model.shadows;
    let camera = Camera {
        center: [0., 0.],
        zoom: 17.,
        pitch: 38.,
        bearing: 0.,
    };
    let mut project = Project {
        layers: vec![Layer::Model(model), image_layer([240, 30, 65, 255])],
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
    project.sun = crate::model3d::Sun {
        enabled: true,
        azimuth: 180.,
        elevation: 70.,
        strength: 1.,
        ambient: 0.18,
        ..Default::default()
    };
    crate::model_attachment::attach(&mut project, 1, 0, 0.25).unwrap();
    let attachment = project.meta_mut(1).model_attachment.as_mut().unwrap();
    attachment.settings.size = [80., 40.];
    attachment.settings.offset = [0., 30., 15.];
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
    let time = 1.;
    let render = |gpu: &mut Gpu, p: &Project| {
        render_frame(gpu, p, time, 24, 1, &tiles, &cancel)
            .unwrap()
            .0
    };
    let mean = |a: &[u8], b: &[u8]| {
        assert_eq!(a.len(), b.len());
        a.iter()
            .zip(b)
            .map(|(a, b)| f64::from(a.abs_diff(*b)))
            .sum::<f64>()
            / a.len() as f64
    };
    let actual = render(&mut gpu, &project);
    let expected = render(&mut gpu, &reference);
    let (model_pixels, model_color_error) = expected
        .as_chunks::<4>()
        .0
        .iter()
        .zip(actual.as_chunks::<4>().0)
        .filter(|([r, g, b, _], _)| *g > 100 && *g > *r && *g > *b)
        .fold((0, 0), |(count, error), (reference, result)| {
            let diff: usize = reference
                .iter()
                .zip(result)
                .map(|(a, b)| usize::from(a.abs_diff(*b)))
                .sum();
            (count + 1, error + diff)
        });
    assert!(
        model_pixels > 200 && model_color_error < model_pixels * 8,
        "{model_pixels} lit model pixels, color error {model_color_error}"
    );
    assert!(
        actual
            .as_chunks::<4>()
            .0
            .iter()
            .any(|[r, g, _, _]| *r > 200 && *g < 65)
    );
    let placement_error = mean(&actual, &expected);
    assert!(
        placement_error < 0.1,
        "mean placement error {placement_error}"
    );
    let mut pbr = project.clone();
    pbr.sun.shading = crate::model3d::Shading::MetallicRoughness;
    reference.sun.shading = pbr.sun.shading;
    let actual_pbr = render(&mut gpu, &pbr);
    let expected_pbr = render(&mut gpu, &reference);
    assert!(actual_pbr != actual);
    let pbr_error = mean(&actual_pbr, &expected_pbr);
    assert!(pbr_error < 0.1, "mean PBR placement error {pbr_error}");
    let path = dir.path().join("physical-placement.omv");
    crate::project::save(&project, &path).unwrap();
    let loaded = crate::project::load(&path).unwrap();
    assert!(render(&mut gpu, &loaded) == actual);
    let output = dir.path().join("physical-placement.webm");
    run(&loaded, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let decoded = crate::video::decode_frame(&output, time, 720, &cancel).unwrap();
    assert!(mean(&actual, decoded.as_raw()) < 2.);
}
