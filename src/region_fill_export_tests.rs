#[test]
#[ignore = "requires GPU and FFmpeg"]
fn centre_fill_keeps_its_outline_and_clips_the_leading_glow_in_webm() {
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
        "Fill from centre".into(),
        ring([[100., 100.], [220., 100.], [220., 220.], [100., 220.]]),
    );
    region.holes = vec![ring([
        [198., 152.],
        [198., 168.],
        [211., 168.],
        [211., 152.],
    ])];
    region.effect = RegionFx::FillFromCentre;
    region.fill_clipped = true;
    region.effect_dur = 0.8;
    region.exit = ExitFx::None;
    region.end = 1.2;
    region.border_width = 5.;
    region.fill = [23, 43, 52, 255];
    region.controls = serde_json::from_value(serde_json::json!({
        "delay": 0.2, "ease": "Linear",
        "centre_fill": { "glow_colour": [35, 250, 190, 255], "glow_width": 55., "glow_opacity": 0.95 }
    }))
    .unwrap();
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
    let waiting = frame(&mut gpu, &project, 0.1);
    let front = frame(&mut gpu, &project, 0.7);
    let filled = frame(&mut gpu, &project, 1.1);
    let green = |pixels: &[u8], x: usize, y: usize| pixels[(y * 320 + x) * 4 + 1];
    assert!(green(&waiting, 100, 160) > 100);
    assert_eq!(green(&front, 100, 160), green(&waiting, 100, 160));
    assert_eq!(green(&front, 204, 160), green(&waiting, 204, 160));
    assert!(green(&front, 208, 146) > green(&filled, 208, 146) + 80);
    assert!(green(&filled, 160, 160) > green(&waiting, 160, 160));

    let mut keyed_border = project.clone();
    for (time, value) in [(0.2, 4.), (1.2, 12.)] {
        keyed_border.meta_mut(0).transform.size.insert(crate::keyframes::Keyframe {
            time,
            value,
            ease: Ease::Linear,
        });
    }
    let mut wider_border = project.clone();
    let Layer::Region(r) = &mut wider_border.layers[0] else { unreachable!() };
    r.border_width = 8.;
    let keyed = frame(&mut gpu, &keyed_border, 0.7);
    assert!(keyed != front);
    assert!(keyed == frame(&mut gpu, &wider_border, 0.7));

    for (time, value) in [(0.1, 1.0), (1.1, 0.0)] {
        project
            .meta_mut(0)
            .transform
            .opacity
            .insert(crate::keyframes::Keyframe {
                time,
                value,
                ease: Ease::Linear,
            });
    }
    let project_path = dir.path().join("region.omv");
    crate::project::save(&project, &project_path).unwrap();
    let mut reopened = crate::project::load(&project_path).unwrap();
    // Keep the test-only size and frame rate after the loader normalizes export presets.
    reopened.export = project.export;
    let mut project = reopened;
    assert_eq!(waiting, frame(&mut gpu, &project, 0.1));
    let faded_front = frame(&mut gpu, &project, 0.7);
    let faded_fill = frame(&mut gpu, &project, 1.1);
    assert!(green(&faded_front, 208, 146) < green(&front, 208, 146));
    assert!(green(&faded_front, 208, 146) > green(&faded_fill, 208, 146));
    let mut hidden = project.clone();
    hidden.meta_mut(0).hidden = true;
    assert_eq!(faded_fill, frame(&mut gpu, &hidden, 1.1));

    assert!(crate::timeline::split_layer(&mut project, 0, 0.5));
    assert_eq!(faded_front, frame(&mut gpu, &project, 0.7));
    let output = dir.path().join("centre-fill.webm");
    run(&project, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let pixels = decoded_rgba(&output);
    let stride = 320 * 320 * 4;
    assert_eq!(pixels.len(), 24 * stride);
    for (index, reference) in [(2, waiting), (14, faded_front), (22, faded_fill)] {
        let encoded = &pixels[index * stride..(index + 1) * stride];
        for (x, y) in [(208, 146), (204, 160)] {
            assert!(green(encoded, x, y).abs_diff(green(&reference, x, y)) < 35);
        }
    }
}
