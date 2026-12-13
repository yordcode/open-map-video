#[test]
#[ignore = "requires GPU and FFmpeg"]
fn model_surface_ripple_and_sweep_follow_mesh_through_cut_and_webm() {
    use crate::project::{Aspect, Camera, CameraStop, Ease, Layer};
    let folder = tempfile::tempdir().unwrap();
    let anchor = [96.16, 16.78];
    let mut model = crate::model3d::fixture_color([0.2, 0.17, 0.12, 1.]);
    model.anchor = anchor;
    model.end = 2.;
    model.meters_per_unit = 300.;
    let mut project = Project {
        duration: 2.,
        layers: vec![Layer::Model(model)],
        stops: vec![CameraStop {
            t: 0.,
            hold: 0.,
            ease: Ease::Linear,
            cam: Camera {
                center: anchor,
                zoom: 16.,
                pitch: 36.,
                bearing: 20.,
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
    project.background.color = [18, 22, 26, 255];
    let rs = test_rs();
    let cache = TileCache::without_workers(folder.path().join("tiles"));
    let cancel = AtomicBool::new(false);
    let mut gpu = Gpu::new(&rs, [720, 720], &project);
    let render = |gpu: &mut Gpu, project: &Project| {
        render_frame(gpu, project, 1., 24, 1, &cache, &cancel)
            .unwrap()
            .0
    };
    let bare = render(&mut gpu, &project);
    let ripple = serde_json::json!({"band":{"duration":2.,"width":0.12,"color":[24,65,255],"brightness":1.2},"rings":3});
    let sweep = serde_json::json!({"band":{"duration":2.,"width":0.16,"color":[255,132,20],"brightness":0.65},"direction":32.});
    project.meta_mut(0).model_motion.surface_effects =
        serde_json::from_value(serde_json::json!({"ripple":ripple})).unwrap();
    let only_ripple = render(&mut gpu, &project);
    project.meta_mut(0).model_motion.surface_effects =
        serde_json::from_value(serde_json::json!({"sweep":sweep})).unwrap();
    let only_sweep = render(&mut gpu, &project);
    project.meta_mut(0).model_motion.surface_effects =
        serde_json::from_value(serde_json::json!({"ripple":ripple,"sweep":sweep})).unwrap();
    let preview = render(&mut gpu, &project);
    let changes = |a: &[u8], b: &[u8]| {
        a.as_chunks::<4>()
            .0
            .iter()
            .zip(b.as_chunks::<4>().0)
            .filter(|(a, b)| a != b)
            .count()
    };
    assert!(changes(&bare, &only_ripple) > 500);
    assert!(changes(&bare, &only_sweep) > 500);
    assert!(changes(&preview, &only_ripple) > 500);
    assert!(changes(&preview, &only_sweep) > 500);
    let bare_pixels = bare.as_chunks::<4>().0;
    assert!(
        bare_pixels
            .iter()
            .zip(preview.as_chunks::<4>().0)
            .all(|(pixel, fx)| pixel != &bare_pixels[0] || pixel == fx)
    );
    let blue = |rgba: &[u8]| {
        rgba.as_chunks::<4>()
            .0
            .iter()
            .filter(|rgb| rgb[2] > 100 && rgb[2].saturating_sub(rgb[0]) > 40)
            .count()
    };
    assert!(blue(&preview) > 100);
    assert!(crate::timeline::split_layer(&mut project, 0, 0.6));
    let saved = folder.path().join("surface-bands.omv.json");
    crate::project::save(&project, &saved).unwrap();
    let reopened = crate::project::load(&saved).unwrap();
    assert!(preview == render(&mut gpu, &reopened));
    let output = folder.path().join("surface-bands.webm");
    assert!(
        run(&reopened, &output, &rs, &cache, &AtomicU32::new(0), &cancel)
            .unwrap()
            .is_empty()
    );
    let encoded = decoded_rgba(&output);
    let stride = 720 * 720 * 4;
    assert!(blue(&encoded[24 * stride..25 * stride]).abs_diff(blue(&preview)) < blue(&preview) / 8);
}
