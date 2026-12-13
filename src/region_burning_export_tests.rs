#[test]
#[ignore = "requires GPU and FFmpeg"]
fn burning_edge_ignition_smoke_embers_and_firelight_match_decoded_webm() {
    use crate::geo::{View, to_lonlat};
    use crate::project::{Aspect, Camera, CameraStop, Ease, ExitFx, Layer, Region, RegionFx};
    use serde_json::{Value, json};
    let camera = Camera {
        center: [0., 0.],
        zoom: 9.,
        bearing: 0.,
        pitch: 0.,
    };
    let view = View::new(&camera, [720., 720.], false);
    let ring = |points: &[[f32; 2]]| {
        points
            .iter()
            .map(|&p| to_lonlat(view.unproject(p).unwrap()))
            .collect()
    };
    let mut region = Region::new(
        "Burning Edge".into(),
        ring(&[[120., 330.], [610., 330.], [610., 570.], [120., 570.]]),
    );
    region.holes.push(ring(&[
        [300., 400.],
        [420., 400.],
        [420., 500.],
        [300., 500.],
    ]));
    region.end = 3.;
    region.effect = RegionFx::BurningEdge;
    region.exit = ExitFx::None;
    region.fill = [67, 81, 97, 255];
    region.border_width = 0.;
    let settings = json!({
        "delay":0.5,"seconds":2.,"height":102.,"density":1.3,
        "smoke":0.8,"embers":0.9,"brightness":1.,"wind":19.
    });
    region.controls.burning_edge = Some(serde_json::from_value(settings.clone()).unwrap());
    let mut project = Project {
        duration: 3.,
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
            ..es_mp4(720, 24)
        },
        ..Default::default()
    };
    project.background.map = false;
    project.background.color = [41, 57, 72, 255];
    project.ensure_ids();
    let variant = |key: &str, value: Value| {
        let mut edited = project.clone();
        let Layer::Region(region) = &mut edited.layers[0] else {
            unreachable!()
        };
        let mut params = settings.clone();
        params[key] = value;
        region.controls.burning_edge = Some(serde_json::from_value(params).unwrap());
        edited
    };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("burning.omv.json");
    crate::project::save(&project, &path).unwrap();
    let rebuilt = crate::project::load(&path).unwrap();
    let rs = test_rs();
    let tiles = TileCache::without_workers(dir.path().join("tiles"));
    let cancel = AtomicBool::new(false);
    let mut gpu = Gpu::new(&rs, [720, 720], &project);
    let render =
        |gpu: &mut Gpu, p: &Project, t| render_frame(gpu, p, t, 24, 1, &tiles, &cancel).unwrap().0;
    let before = render(&mut gpu, &project, 0.25);
    let spread = render(&mut gpu, &project, 1.);
    let full = render(&mut gpu, &project, 2.75);
    let rgb = |frame: &[u8], x: usize, y: usize| {
        let i = (y * 720 + x) * 4;
        [frame[i], frame[i + 1], frame[i + 2]]
    };
    let warm = |frame: &[u8], x: std::ops::Range<usize>, y: std::ops::Range<usize>| {
        y.flat_map(|row| x.clone().map(move |col| rgb(frame, col, row)))
            .filter(|&[r, g, b]| r > 115 && g > 45 && r > b.saturating_add(35))
            .count()
    };
    assert_eq!(warm(&before, 110..620, 255..585), 0);
    assert!(warm(&spread, 125..430, 265..331) > 180);
    assert_eq!(warm(&spread, 190..565, 520..575), 0);
    assert!(warm(&full, 190..565, 520..575) > 180);
    let whole = render(&mut gpu, &variant("ignition", json!("WholeEdge")), 1.);
    assert!(warm(&whole, 190..565, 520..575) > 30);
    assert_ne!(full, render(&mut gpu, &variant("smoke", json!(0.)), 2.75));
    assert_ne!(full, render(&mut gpu, &variant("embers", json!(0.)), 2.75));
    let no_light = render(&mut gpu, &variant("firelight", json!(false)), 2.75);
    assert_ne!(full, no_light);
    for [x, y] in [[117, 340], [615, 480], [325, 445], [615, 335], [280, 310]] {
        assert_eq!(
            rgb(&full, x, y),
            rgb(&no_light, x, y),
            "firelight spilled at {x},{y}"
        );
    }
    let mut cut = project.clone();
    assert!(crate::timeline::split_layer(&mut cut, 0, 1.25));
    for t in [1.25, 2., 2.75] {
        assert_eq!(render(&mut gpu, &project, t), render(&mut gpu, &cut, t));
    }
    assert_eq!(spread, render(&mut gpu, &project, 1.));
    let file = dir.path().join("burning.webm");
    run(&rebuilt, &file, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let decoded = decoded_rgba(&file);
    let stride = 720 * 720 * 4;
    assert_eq!(decoded.len(), 72 * stride);
    for (index, frame) in [(6, before), (24, spread), (66, full.clone())] {
        let encoded = &decoded[index * stride..(index + 1) * stride];
        let delta = frame
            .iter()
            .zip(encoded)
            .map(|(a, b)| u64::from(a.abs_diff(*b)))
            .sum::<u64>();
        assert!(
            delta < (3 * stride) as u64,
            "encoded appearance at frame {index}"
        );
    }
    if let Some(path) = std::env::var_os("OMV_REGION_BURNING_FIXTURE") {
        image::save_buffer(path, &full, 720, 720, image::ColorType::Rgba8).unwrap();
    }
}
