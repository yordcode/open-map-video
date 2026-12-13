#[test]
#[ignore = "requires GPU and FFmpeg"]
fn model_follows_footage_in_preview_selection_and_encoded_video() {
    use crate::project::{Camera, CameraStop, Ease, Layer};
    use crate::tracking::{Pose, Sample};
    let (mut project, dir) = crate::motion_analysis::tests::footage_fixture();
    let camera = Camera {
        center: [0., 0.],
        zoom: 16.,
        bearing: 0.,
        pitch: 0.,
    };
    project.stops = vec![CameraStop {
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
    }];
    project.background.map = false;
    project.export = ExportSettings {
        format: Format::WebM,
        ..es_mp4(320, 10)
    };
    if let Layer::Overlay { media, .. } = &mut project.layers[0] {
        media.screen = true;
        media.width = 0.8;
        media.height = 0.8;
        media.fit = crate::media::Fit::Stretch;
    }
    // Square physical output makes a square footage plane isotropic. Use a mesh
    // with a directional silhouette so an incorrect yaw changes the image.
    project.export.aspect = crate::project::Aspect::Square;
    if let Layer::Overlay { aspect, .. } = &mut project.layers[0] {
        *aspect = 1.;
    }
    let mut model = crate::model3d::fixture_color([0., 1., 0., 1.]);
    model.rotation = [-90., 0., 0.];
    model.meters_per_unit = 75.;
    model.end = 1.;
    project.insert_layer(1, Layer::Model(model), Default::default());
    project.insert_layer(
        2,
        crate::model_attachment::tests::image_layer([255, 0, 160, 255]),
        Default::default(),
    );
    crate::model_attachment::attach(&mut project, 2, 1, 0.).unwrap();
    let child = project.meta_mut(2).model_attachment.as_mut().unwrap();
    child.settings.size = [85., 48.];
    child.settings.offset = [35., 8., 25.];
    let id = project.meta(0).id;
    let track = &mut project.tracking.tracks[0];
    track.corrections = vec![
        Sample {
            time: 0.,
            pose: Pose::default(),
            ..Default::default()
        },
        Sample {
            time: 0.8,
            pose: Pose {
                center: [0.66, 0.5],
                scale: 1.5,
                rotation: 30.,
            },
            ..Default::default()
        },
    ];
    track.intervals = vec![[0., 0.8]];
    let track = track.id.clone();
    let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(320., 320.));
    let view = crate::geo::View::new(&camera, rect.size().into(), false);
    assert!(crate::tracking::attach_text(
        &mut project,
        1,
        id,
        track,
        0.,
        &view,
        rect
    ));
    let rs = test_rs();
    let tiles = TileCache::without_workers(std::env::temp_dir());
    let cancel = AtomicBool::new(false);
    let mut gpu = Gpu::new(&rs, [320, 320], &project);
    let mut baked_gpu = Gpu::new(&rs, [320, 320], &project);
    let render =
        |gpu: &mut Gpu, p: &Project, t| render_frame(gpu, p, t, 10, 1, &tiles, &cancel).unwrap().0;
    let mut reference = project.clone();
    reference.meta_mut(1).attachment = None;
    let mut last = vec![];
    for time in [0.8, 0.4, 0.8] {
        let k = time / 0.8;
        let center = crate::geo::to_lonlat(
            view.unproject([320. * (0.5 + 0.16 * 0.8 * k), 160.])
                .unwrap(),
        );
        let Layer::Model(m) = &mut reference.layers[1] else {
            unreachable!()
        };
        m.anchor = center;
        m.rotation[1] = -30. * k;
        m.meters_per_unit = 75. * 1.5f64.powf(k as f64);
        let frame = render(&mut gpu, &project, time);
        let expected = render(&mut baked_gpu, &reference, time);
        let mean = frame
            .iter()
            .zip(&expected)
            .map(|(a, b)| a.abs_diff(*b) as u64)
            .sum::<u64>() as f64
            / frame.len() as f64;
        assert!(
            mean < 0.15,
            "independently baked model and child differ by {mean}"
        );
        let mut hits = [false; 2];
        for y in (40..280).step_by(2) {
            for x in (40..280).step_by(2) {
                let i = (y * 320 + x) * 4;
                let index = if frame[i + 1] > 180 && frame[i] < 20 && frame[i + 2] < 20 {
                    1
                } else if frame[i].saturating_sub(frame[i + 1]) > 70
                    && frame[i + 2].saturating_sub(frame[i + 1]) > 35
                {
                    2
                } else {
                    continue;
                };
                if !hits[index - 1] {
                    let q = crate::model3d::pointer_query(
                        rect,
                        egui::pos2(x as f32 + 0.5, y as f32 + 0.5),
                        1.,
                    )
                    .unwrap();
                    if gpu
                        .tex
                        .models
                        .nearest_content(&project, time, camera, &view, rect, q, None)
                        .unwrap()
                        .is_some_and(|p| p.index == index)
                    {
                        hits[index - 1] = true;
                    }
                }
            }
        }
        assert_eq!(
            hits,
            [true, true],
            "model and panel must both be visible and pickable"
        );
        if time == 0.8 {
            if last.is_empty() {
                last = frame;
            } else {
                assert_eq!(last, frame);
            }
        }
    }
    // A time outside the saved track hides both model and dependent panel.
    reference.meta_mut(1).hidden = true;
    assert_eq!(
        render(&mut gpu, &project, 0.9),
        render(&mut baked_gpu, &reference, 0.9)
    );
    let output = dir.join("tracked-model.webm");
    run(&project, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    assert_eq!(count_frames(&output), 10);
    let decoded = crate::video::decode_frame(&output, 0.8, 640, &cancel).unwrap();
    assert_eq!(decoded.dimensions(), (320, 320));
    let mean = decoded
        .as_raw()
        .iter()
        .zip(&last)
        .map(|(a, b)| a.abs_diff(*b) as u64)
        .sum::<u64>() as f64
        / last.len() as f64;
    assert!(
        mean < 4.,
        "decoded tracked model differs from preview by {mean}"
    );
    image::save_buffer(
        std::env::temp_dir().join("omv-tracked-model.png"),
        &last,
        320,
        320,
        image::ColorType::Rgba8,
    )
    .unwrap();
    std::fs::remove_dir_all(dir).unwrap();
}
