#[test]
#[ignore = "requires GPU and FFmpeg"]
fn sparks_keep_their_colour_and_timing_through_a_webm_split() {
    use crate::{
        geo::{View, to_lonlat},
        project::{Aspect, Camera, CameraStop, Ease, ExitFx, Layer, Region, RegionFx},
    };

    let camera = Camera {
        center: [100.5, 13.75],
        zoom: 13.,
        bearing: 0.,
        pitch: 0.,
    };
    let view = View::new(&camera, [320., 320.], false);
    let outer = [[124., 124.], [196., 124.], [196., 196.], [124., 196.]]
        .into_iter()
        .map(|point| to_lonlat(view.unproject(point).unwrap()))
        .collect();
    let mut region = Region::new("Sparks".into(), outer);
    region.effect = RegionFx::Sparks;
    region.exit = ExitFx::None;
    region.end = 1.2;
    region.border_width = 0.;
    region.fill = [23, 43, 52, 255];
    let mut controls = serde_json::json!({
        "spark_count": 128, "spark_reach": 3.5, "spark_spread": 0., "spark_speed": 1.25,
        "spark_brightness": 2.5, "spark_trail": 32., "spark_size": 15., "spark_rise": true,
        "sparks": {
            "delay": 0.2, "seconds": 0.15, "seed": 184, "colour": [35, 250, 190, 255]
        }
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
    let delayed = frame(&mut gpu, &project, 0.1);
    let edge = frame(&mut gpu, &project, 0.65);
    let mut area_project = project.clone();
    let Layer::Region(area) = &mut area_project.layers[0] else {
        unreachable!()
    };
    controls["spark_area"] = serde_json::json!(true);
    area.controls = serde_json::from_value(controls).unwrap();
    let area = frame(&mut gpu, &area_project, 0.65);
    assert_ne!(edge, area);
    let bright = (85..120)
        .flat_map(|y| (125..195).map(move |x| (y * 320 + x) * 4 + 1))
        .max_by_key(|&index| edge[index])
        .unwrap();
    assert!(edge[bright] > delayed[bright] + 140);

    assert!(crate::timeline::split_layer(&mut project, 0, 0.5));
    assert_eq!(edge, frame(&mut gpu, &project, 0.65));
    let output = dir.path().join("sparks.webm");
    run(&project, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let pixels = decoded_rgba(&output);
    let stride = 320 * 320 * 4;
    assert_eq!(pixels.len(), 24 * stride);
    assert!(pixels[13 * stride + bright].abs_diff(edge[bright]) < 40);
    assert!(pixels[2 * stride + bright].abs_diff(delayed[bright]) < 20);
}
