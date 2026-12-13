#[test]
#[ignore = "requires GPU and FFmpeg"]
fn geographic_marker_path_matches_baked_heading_cut_and_webm() {
    use crate::project::{Aspect, Camera, CameraStop, Ease, Layer, MarkerAnim};
    use base64::Engine as _;

    const SIDE: usize = 360;
    const FPS: u32 = 20;
    let camera = Camera {
        center: [100.5, 13.75],
        zoom: 15.,
        pitch: 0.,
        bearing: 0.,
    };
    let mut marker = Layer::new_marker([100.48, 13.75], String::new(), [248, 44, 33, 255], 0.);
    let icon = image::RgbaImage::from_fn(48, 50, |x, y| {
        let on = (y < 25 && x.abs_diff(24) <= y) || ((17..=31).contains(&x) && y < 46);
        image::Rgba(if on { [248, 44, 33, 255] } else { [0, 0, 0, 0] })
    });
    let mut bytes = std::io::Cursor::new(Vec::new());
    icon.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
    if let Layer::Marker {
        size,
        custom,
        anim,
        end,
        ..
    } = &mut marker
    {
        *size = 150.;
        *custom = base64::engine::general_purpose::STANDARD.encode(bytes.into_inner());
        *anim = MarkerAnim::None;
        *end = Some(2.);
    }
    let mut project = Project {
        layers: vec![marker],
        duration: 2.,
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
        export: ExportSettings {
            aspect: Aspect::Square,
            format: Format::WebM,
            ..es_mp4(SIDE as u32, FPS)
        },
        ..Default::default()
    };
    project.background.map = false;
    project.background.color = [14, 23, 32, 255];
    let mut path =
        crate::motion_path::Path::new(vec![[100.49, 13.75], [100.51, 13.75]], 0., 2.).unwrap();
    path.auto_rotate = true;
    project.meta_mut(0).model_motion.path = Some(path);
    let mut baked = project.clone();
    baked.meta_mut(0).model_motion.path = None;
    if let Layer::Marker { pos, rotation, .. } = &mut baked.layers[0] {
        *pos = camera.center;
        *rotation = 90.;
    }
    let dir = tempfile::tempdir().unwrap();
    let tiles = TileCache::without_workers(dir.path().join("tiles"));
    let rs = test_rs();
    let cancel = AtomicBool::new(false);
    let mut gpu = Gpu::new(&rs, [SIDE as u32; 2], &project);
    let frame =
        |gpu: &mut Gpu, p: &Project, t| render_frame(gpu, p, t, FPS, 1, &tiles, &cancel).unwrap().0;
    let reference = frame(&mut gpu, &baked, 1.);
    let actual = frame(&mut gpu, &project, 1.);
    assert!(
        reference == actual,
        "The sampled marker should face east at the path midpoint"
    );
    assert!(frame(&mut gpu, &project, 0.55) != actual);
    assert!(crate::timeline::split_layer(&mut project, 0, 0.83));

    let path = dir.path().join("marker-path.omv");
    crate::project::save(&project, &path).unwrap();
    let mut loaded = crate::project::load(&path).unwrap();
    loaded.export = project.export;
    assert!(frame(&mut gpu, &loaded, 1.) == actual);
    let output = dir.path().join("marker-path.webm");
    run(&loaded, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let decoded = decoded_rgba(&output);
    let stride = SIDE * SIDE * 4;
    let encoded = &decoded[FPS as usize * stride..(FPS as usize + 1) * stride];
    let red_bounds = |image: &[u8]| {
        let points = image
            .as_chunks::<4>()
            .0
            .iter()
            .enumerate()
            .filter(|(_, p)| p[0] > 150 && p[0].saturating_sub(p[1]) > 85)
            .map(|(i, _)| Pos2::new((i % SIDE) as f32, (i / SIDE) as f32))
            .collect::<Vec<_>>();
        assert!(points.len() > 180);
        Rect::from_points(&points)
    };
    let preview = red_bounds(&actual);
    let video = red_bounds(encoded);
    assert!(preview.min.distance(video.min) < 3. && preview.max.distance(video.max) < 3.);
}
