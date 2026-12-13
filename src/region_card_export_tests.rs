#[test]
#[ignore = "requires GPU and FFmpeg"]
fn portrait_data_card_fits_and_keeps_its_entrance_in_webm() {
    use crate::{
        geo::{View, to_lonlat},
        project::{Aspect, Camera, CameraStop, Ease, ExitFx, Layer, Region, RegionFx},
        region_card::CardPlacement,
    };
    let camera = Camera {
        center: [96.16, 16.78],
        zoom: 13.,
        bearing: 0.,
        pitch: 0.,
    };
    let export = ExportSettings {
        aspect: Aspect::Portrait,
        format: Format::WebM,
        ..es_mp4(320, 10)
    };
    let [width, height] = export.size();
    let view = View::new(&camera, [width as f32, height as f32], false);
    let points = [[78., 210.], [242., 210.], [242., 363.], [78., 363.]]
        .into_iter()
        .map(|point| to_lonlat(view.unproject(point).unwrap()))
        .collect();
    let mut region = Region::new("Yangon River".into(), points);
    region.effect = RegionFx::DataCard;
    region.exit = ExitFx::None;
    region.end = 1.6;
    region.border_width = 0.;
    region.fill = [40, 101, 88, 255];
    region.card.placement = CardPlacement::TopLeft;
    region.card.title = "Yangon River crossings and communities along both banks".into();
    region.card.subtitle = "Downtown Yangon and Dala".into();
    region.card.scale = 3.;
    region.card.light = true;
    region.card.leader = false;
    region.card.dot = false;
    region.card.accent = false;
    region.card.timing = Some(
        serde_json::from_value(serde_json::json!({
            "delay": 0.4, "seconds": 0.6, "ease": "Linear"
        }))
        .unwrap(),
    );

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
        export,
        ..Default::default()
    };
    project.background.map = false;
    project.background.color = [15, 18, 26, 255];
    project.ensure_ids();
    let dir = tempfile::tempdir().unwrap();
    let rs = test_rs();
    let tiles = TileCache::without_workers(dir.path().join("tiles"));
    let cancel = AtomicBool::new(false);
    let mut gpu = Gpu::new(&rs, [width, height], &project);
    let frame = |gpu: &mut Gpu, project: &Project, t| {
        render_frame(gpu, project, t, 10, 1, &tiles, &cancel)
            .unwrap()
            .0
    };
    let before = frame(&mut gpu, &project, 0.2);
    let fading = frame(&mut gpu, &project, 0.7);
    let visible = frame(&mut gpu, &project, 1.2);
    let red = |pixels: &[u8], x: usize, y: usize| pixels[(y * width as usize + x) * 4];
    assert!(red(&visible, 13, 25) > red(&fading, 13, 25) + 40);
    assert!(red(&fading, 13, 25) > red(&before, 13, 25) + 40);
    assert_eq!(red(&before, 160, 285), red(&visible, 160, 285));

    let mut split = project.clone();
    assert!(crate::timeline::split_layer(&mut split, 0, 0.7));
    assert_eq!(fading, frame(&mut gpu, &split, 0.7));
    assert_eq!(visible, frame(&mut gpu, &split, 1.2));
    let output = dir.path().join("card.webm");
    run(&split, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let decoded = decoded_rgba(&output);
    let stride = (width * height * 4) as usize;
    assert_eq!(decoded.len(), 16 * stride);
    for (index, reference) in [(2, before), (7, fading), (12, visible)] {
        let encoded = &decoded[index * stride..(index + 1) * stride];
        assert!(red(encoded, 13, 25).abs_diff(red(&reference, 13, 25)) < 30);
    }
}
