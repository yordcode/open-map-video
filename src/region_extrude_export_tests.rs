#[test]
#[ignore = "requires GPU and FFmpeg"]
fn solid_country_extrusion_matches_its_lift_and_shape_glow_in_webm() {
    use crate::{
        geo::{View, to_lonlat},
        project::{Aspect, Camera, CameraStop, Ease, ExitFx, Layer, Region, RegionFx},
    };

    let camera = Camera {
        center: [96.2, 16.8],
        zoom: 13.,
        bearing: 0.,
        pitch: 0.,
    };
    let view = View::new(&camera, [320., 320.], false);
    let ring = |points: [[f32; 2]; 4]| {
        points
            .into_iter()
            .map(|point| to_lonlat(view.unproject(point).unwrap()))
            .collect()
    };
    let mut region = Region::new(
        "Solid country extrusion".into(),
        ring([[112., 108.], [208., 108.], [208., 218.], [112., 218.]]),
    );
    region.holes = vec![ring([
        [138., 125.],
        [138., 195.],
        [182., 195.],
        [182., 125.],
    ])];
    region.effect = RegionFx::Extrude;
    region.effect_dur = 0.5;
    region.exit = ExitFx::None;
    region.end = 1.2;
    region.border_width = 0.;
    region.fill = [52, 73, 190, 85];
    let mut controls = serde_json::json!({
        "height": 108., "delay": 0.2, "ease": "Linear",
        "extrusion": { "solid_country": true, "glow_colour": [35, 250, 190, 255], "glow_reach": 50., "glow_opacity": 1. }
    });
    region.controls = serde_json::from_value(controls.clone()).unwrap();
    let mut project = Project {
        duration: 1.2,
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
    let channel = |pixels: &[u8], x: usize, y: usize, ch: usize| pixels[(y * 320 + x) * 4 + ch];
    let waiting = frame(&mut gpu, &project, 0.1);
    let lifting = frame(&mut gpu, &project, 0.55);
    let solid = frame(&mut gpu, &project, 0.8);
    assert!(channel(&solid, 159, 72, 1) > channel(&waiting, 159, 72, 1) + 30);
    assert_eq!(channel(&solid, 160, 145, 2), channel(&waiting, 160, 145, 2));
    let mut translucent = project.clone();
    let Layer::Region(region) = &mut translucent.layers[0] else {
        unreachable!()
    };
    controls["extrusion"]["solid_country"] = serde_json::json!(false);
    region.controls = serde_json::from_value(controls).unwrap();
    let translucent = frame(&mut gpu, &translucent, 0.8);
    assert!(channel(&solid, 128, 103, 2) > channel(&translucent, 128, 103, 2) + 70);

    assert!(crate::timeline::split_layer(&mut project, 0, 0.5));
    assert_eq!(lifting, frame(&mut gpu, &project, 0.55));
    let output = dir.path().join("solid-country-extrusion.webm");
    run(&project, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let pixels = decoded_rgba(&output);
    let stride = 320 * 320 * 4;
    assert_eq!(pixels.len(), 24 * stride);
    for (index, reference) in [(2, waiting), (11, lifting), (16, solid)] {
        let encoded = &pixels[index * stride..(index + 1) * stride];
        for (x, y, ch) in [(159, 72, 1), (128, 103, 2)] {
            assert!(channel(encoded, x, y, ch).abs_diff(channel(&reference, x, y, ch)) < 35);
        }
    }
}
