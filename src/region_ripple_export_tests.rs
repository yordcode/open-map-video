#[test]
#[ignore = "requires GPU and FFmpeg"]
fn ripple_shape_and_timing_survive_a_cut_and_webm() {
    use crate::{
        geo::{View, to_lonlat},
        project::{Aspect, Camera, CameraStop, Ease, ExitFx, Layer, Region, RegionFx},
    };
    use serde_json::json;

    let camera = Camera {
        center: [100.5, 13.75],
        zoom: 13.,
        bearing: 0.,
        pitch: 0.,
    };
    let view = View::new(&camera, [320., 320.], false);
    let points = [[124., 124.], [196., 124.], [196., 196.], [124., 196.]]
        .into_iter()
        .map(|point| to_lonlat(view.unproject(point).unwrap()))
        .collect();
    let mut region = Region::new("Ripple".into(), points);
    region.effect = RegionFx::RippleOut;
    region.effect_dur = 1.;
    region.exit = ExitFx::None;
    region.end = 1.6;
    region.border_width = 0.;
    region.fill = [23, 43, 52, 255];
    region.controls.ripple_count = 1;
    region.controls.ripple_reach = 1.;
    let settings = json!({
        "shape": "Circle", "delay": 0.2, "colour": [50,250,180,255],
        "width": 11.0, "opacity": 0.9, "fade": 0.35, "glow": 0.35
    });
    region.controls.ripple = Some(serde_json::from_value(settings.clone()).unwrap());
    let mut project = Project {
        duration: 1.6,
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
        layers: vec![Layer::Region(region)],
        export: ExportSettings {
            aspect: Aspect::Square,
            format: Format::WebM,
            ..es_mp4(320, 20)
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
    let mut gpu = Gpu::new(&rs, [320, 320], &project);
    let frame = |gpu: &mut Gpu, project: &Project, t| {
        render_frame(gpu, project, t, 20, 1, &tiles, &cancel)
            .unwrap()
            .0
    };
    let green = |pixels: &[u8], x: usize, y: usize| pixels[(y * 320 + x) * 4 + 1];
    let delay = frame(&mut gpu, &project, 0.1);
    let circle = frame(&mut gpu, &project, 0.65);
    assert!(green(&circle, 234, 160) > green(&delay, 234, 160) + 90);
    assert_eq!(green(&delay, 160, 160), green(&circle, 160, 160));
    let mut outline = project.clone();
    let Layer::Region(region) = &mut outline.layers[0] else {
        unreachable!()
    };
    let mut outline_settings = settings;
    outline_settings["shape"] = json!("Outline");
    region.controls.ripple = Some(serde_json::from_value(outline_settings).unwrap());
    let outline = frame(&mut gpu, &outline, 0.65);
    assert!(green(&outline, 212, 160) > green(&delay, 212, 160) + 90);
    assert_eq!(green(&outline, 234, 160), green(&delay, 234, 160));

    let mut split = project.clone();
    assert!(crate::timeline::split_layer(&mut split, 0, 0.5));
    assert_eq!(circle, frame(&mut gpu, &split, 0.65));
    let output = dir.path().join("ripple.webm");
    run(&split, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let pixels = decoded_rgba(&output);
    let stride = 320 * 320 * 4;
    assert_eq!(pixels.len(), 32 * stride);
    for (index, reference) in [(2, delay), (13, circle)] {
        let encoded = &pixels[index * stride..(index + 1) * stride];
        assert!(green(encoded, 234, 160).abs_diff(green(&reference, 234, 160)) < 40);
    }
}
