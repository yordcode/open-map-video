#[test]
#[ignore = "requires GPU and FFmpeg"]
fn globe_region_exports_the_visible_area_and_preserves_the_hole() {
    use crate::geo::{View, to_world};
    use crate::project::{Camera, CameraStop, Ease, Layer, Placement, Region, RegionFx};

    let camera = Camera {
        center: [0., 0.],
        zoom: 3.5,
        bearing: 0.,
        pitch: 0.,
    };
    let mut region = Region::new(
        "Overlap".into(),
        vec![[16., -30.], [118., -30.], [118., 30.], [16., 30.]],
    );
    region
        .holes
        .push(vec![[28., -12.], [45., -12.], [45., 12.], [28., 12.]]);
    region.fill = [228, 53, 38, 255];
    region.border = [25, 242, 36, 255];
    region.border_width = 14.;
    region.effect = RegionFx::FadeIn;
    region.effect_dur = 0.;
    region.start = 0.;
    region.end = 1.;
    let mut project = Project {
        duration: 0.5,
        globe: true,
        layers: vec![Layer::Region(region.clone())],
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
            format: Format::WebM,
            ..es_mp4(360, 8)
        },
        ..Default::default()
    };
    project.background.map = false;
    project.background.color = [75, 88, 103, 255];
    project.ensure_ids();
    let size = project.export.size();
    let view = View::new(&camera, size.map(|n| n as f32), true);
    let fixtures = tempfile::tempdir().unwrap();
    let tiles = TileCache::without_workers(fixtures.path().join("tiles"));
    let rs = test_rs();
    let mut gpu = Gpu::new(&rs, size, &project);
    let cancel = AtomicBool::new(false);
    let frame = |gpu: &mut Gpu, project: &Project| {
        render_frame(gpu, project, 0.125, 8, 1, &tiles, &cancel)
            .unwrap()
            .0
    };
    let filled = frame(&mut gpu, &project);
    let center = |point| view.project(to_world(point)).unwrap();
    let (disc, radius) = view.globe_disc().unwrap();
    let sky = [disc[0] + radius + 4., disc[1]];
    let pixel = |image: &[u8], point: [f32; 2]| {
        let offset = (point[1].round() as usize * size[0] as usize + point[0].round() as usize) * 4;
        [image[offset], image[offset + 1], image[offset + 2]]
    };
    let assert_visible_geometry = |image: &[u8]| {
        for point in [[55., 0.], [69., 0.]] {
            let [r, g, _] = pixel(image, center(point));
            assert!(r > 185 && g < 95, "{point:?} {r}, {g}");
        }
        for point in [center([36., 0.]), sky] {
            let [r, g, b] = pixel(image, point);
            assert!(
                r.abs_diff(75) < 13 && g.abs_diff(88) < 13 && b.abs_diff(103) < 13,
                "{point:?} {r}, {g}, {b}"
            );
        }
    };
    assert_visible_geometry(&filled);

    let path = fixtures.path().join("horizon.webm");
    run(&project, &path, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let encoded = decoded_rgba(&path);
    let stride = filled.len();
    assert_eq!(encoded.len(), 4 * stride);
    assert_visible_geometry(&encoded[stride..2 * stride]);

    region.placement = Placement::Only;
    region.fill[3] = 0;
    region.border[3] = 0;
    project.layers[0] = Layer::Region(region);
    let masked = frame(&mut gpu, &project);
    assert_eq!(pixel(&masked, center([55., 0.])), [75, 88, 103]);
    for point in [center([36., 0.]), sky] {
        assert!(pixel(&masked, point)[2] < 65);
    }

    if let Some(path) = std::env::var_os("OMV_GLOBE_REGION_FIXTURE") {
        image::save_buffer(path, &filled, size[0], size[1], image::ColorType::Rgba8).unwrap();
    }
}
