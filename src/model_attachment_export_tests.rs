#[test]
#[ignore = "requires GPU and FFmpeg"]
fn model_attachment_image_uses_physical_plane_preview_reload_and_encoded_output() {
    use crate::project::{Camera, CameraStop, Ease, Layer};
    let mut model = crate::model3d::fixture();
    model.end = 8.;
    let camera = Camera {
        center: [0., 0.],
        zoom: 17.,
        pitch: 45.,
        bearing: 0.,
    };
    let mut project = Project {
        layers: vec![
            Layer::Model(model),
            crate::model_attachment::tests::image_layer([0, 255, 0, 255]),
        ],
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
        ..Default::default()
    };
    project.background.map = false;
    project.ensure_ids();
    crate::model_attachment::attach(&mut project, 1, 0, 1.).unwrap();
    let a = project.meta_mut(1).model_attachment.as_mut().unwrap();
    a.settings.orientation = crate::model_attachment::Orientation::Fixed;
    a.settings.size = [100., 60.];
    a.settings.offset = [0., 40., 20.];
    let rs = test_rs();
    let tiles = TileCache::without_workers(std::env::temp_dir());
    let cancel = AtomicBool::new(false);
    let mut gpu = Gpu::new(&rs, [640, 480], &project);
    let render = |gpu: &mut Gpu, p: &Project, time| {
        render_frame(gpu, p, time, 10, 1, &tiles, &cancel)
            .unwrap()
            .0
    };
    let first = render(&mut gpu, &project, 1.);
    assert!(
        first
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[1] > 240 && p[0] < 10 && p[2] < 10)
            .count()
            > 100,
        "physical attachment missing"
    );
    let mut overlap = project.clone();
    let Layer::Overlay { media, .. } = &mut overlap.layers[1] else {
        panic!()
    };
    media.fit = crate::media::Fit::Stretch;
    media.mask = vec![[0., 0.], [0.48, 0.], [0.48, 1.], [0., 1.]];
    // Put a larger blue surface behind the green masked image, and a small
    // magenta face in front. Choose interior samples from the actual GPU colors.
    let make_face = |x: f32, y: f32, w: f32, h: f32, z: f32, color| {
        Layer::Model(crate::model_attachment::tests::reference_plane_material(
            [
                [x - w, y - h, z],
                [x + w, y - h, z],
                [x + w, y + h, z],
                [x - w, y + h, z],
            ],
            color,
            "OPAQUE",
        ))
    };
    overlap
        .layers
        .push(make_face(0., 240., 95., 85., -10., [0., 0., 1., 1.]));
    overlap
        .layers
        .push(make_face(-21., 245., 10., 14., 32., [1., 0., 1., 1.]));
    overlap.ensure_ids();
    let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(640., 480.));
    let view = crate::geo::View::new(&camera, [640., 480.], false);
    let check = |gpu: &mut Gpu, project: &Project, visible_indices: [usize; 3]| {
        let frame = render(gpu, project, 1.);
        let quad = gpu
            .tex
            .models
            .attachment_quad(project.meta(visible_indices[0]).id)
            .unwrap();
        let bounds = Rect::from_points(&quad);
        let mut found = [0; 3];
        for y in bounds.top().ceil() as usize + 1..bounds.bottom() as usize {
            for x in bounds.left().ceil() as usize + 1..bounds.right() as usize {
                let color = |x: usize, y: usize| {
                    let start = (y * 640 + x) * 4;
                    &frame[start..start + 3]
                };
                let label = match color(x, y) {
                    [0, 255, 0] => 0,
                    [0, 0, 255] => 1,
                    [255, 0, 255] => 2,
                    _ => continue,
                };
                if found[label] >= 3
                    || ![(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)]
                        .into_iter()
                        .all(|(xx, yy)| color(xx, yy) == color(x, y))
                {
                    continue;
                }
                let p = egui::pos2(x as f32 + 0.5, y as f32 + 0.5);
                let result = gpu
                    .tex
                    .models
                    .content_at(project, 1., camera, &view, rect, p)
                    .unwrap();
                assert_eq!(
                    result,
                    Some(visible_indices[label]),
                    "pixel {p:?} color {:?}",
                    color(x, y)
                );
                if found[label] == 0 {
                    assert_eq!(
                        crate::app::App::select_rendered_pixel(
                            project,
                            &mut gpu.tex,
                            camera,
                            rect,
                            p
                        ),
                        crate::timeline::Selection::Layer(visible_indices[label])
                    );
                }
                found[label] += 1;
            }
        }
        assert_eq!(found, [3, 3, 3]);
    };
    let mut pick_gpu = Gpu::new(&rs, [640, 480], &overlap);
    check(&mut pick_gpu, &overlap, [1, 2, 3]);
    overlap.swap_layers(1, 3);
    check(&mut pick_gpu, &overlap, [3, 2, 1]);
    let mut reference = project.clone();
    reference.layers.pop();
    reference.meta.pop();
    reference.layers.push(Layer::Model(
        crate::model_attachment::tests::reference_plane(
            [
                [-50., 210., 20.],
                [50., 210., 20.],
                [50., 270., 20.],
                [-50., 270., 20.],
            ],
            [0., 1., 0., 1.],
        ),
    ));
    reference.ensure_ids();
    let mut other = Gpu::new(&rs, [640, 480], &reference);
    let expected = render(&mut other, &reference, 1.);
    let error: u64 = first
        .iter()
        .zip(&expected)
        .map(|(a, b)| a.abs_diff(*b) as u64)
        .sum();
    assert!(
        (error as f64) / (first.len() as f64) < 0.15,
        "baked physical plane mismatch"
    );
    let loaded: Project = serde_json::from_slice(&serde_json::to_vec(&project).unwrap()).unwrap();
    assert_eq!(first, render(&mut gpu, &loaded, 1.));
    assert_eq!(first, render(&mut gpu, &project, 1.));
    assert_eq!(gpu.tex.models.panel_stats(), (1, 1, 1));
    let mut frozen = project.clone();
    crate::model_attachment::detach(
        &mut frozen,
        1,
        1.,
        &crate::geo::View::new(&camera, [640., 480.], false),
    )
    .unwrap();
    assert_eq!(first, render(&mut gpu, &frozen, 1.));
    frozen.remove_layer(0);
    let alone = render(&mut gpu, &frozen, 1.);
    assert!(
        alone
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[1] > 240 && p[0] < 10)
            .count()
            > 100
    );
    let mut split = project.clone();
    assert!(crate::timeline::split_layer(&mut split, 0, 2.));
    assert!(crate::timeline::split_layer(&mut split, 2, 2.));
    assert_eq!(render(&mut gpu, &project, 3.), render(&mut gpu, &split, 3.));
    let mut stale = project.clone();
    let Layer::Model(model) = &mut stale.layers[0] else {
        panic!()
    };
    model.asset = crate::model3d::fixture_color([0., 0., 1., 1.]).asset;
    assert!(render_frame(&mut gpu, &stale, 1., 10, 1, &tiles, &cancel).is_err());
    assert_eq!(first, render(&mut gpu, &project, 1.));
    let mut encoded = project.clone();
    encoded.duration = 1.2;
    encoded.export = ExportSettings {
        format: Format::WebM,
        ..es_mp4(320, 10)
    };
    let path = std::env::temp_dir().join(format!("omv-attachment-{}.webm", std::process::id()));
    run(&encoded, &path, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    assert_eq!(count_frames(&path), 12);
    let frame = crate::video::decode_frame(&path, 0.8, 640, &cancel).unwrap();
    let mut target = Gpu::new(&rs, encoded.export.size(), &encoded);
    let preview = render(&mut target, &encoded, 0.8);
    let mean = preview
        .iter()
        .zip(frame.as_raw())
        .map(|(a, b)| a.abs_diff(*b) as u64)
        .sum::<u64>() as f64
        / preview.len() as f64;
    assert!(mean < 2., "encoded error {mean}");
    assert!(
        frame
            .pixels()
            .filter(|p| p[1] > 180 && p[0] < 60 && p[2] < 60)
            .count()
            > 20
    );
    image::save_buffer(
        std::env::temp_dir().join("omv_attachment_editor.png"),
        &first,
        640,
        480,
        image::ColorType::Rgba8,
    )
    .unwrap();
    std::fs::remove_file(path).unwrap();
    let mut controls = Gpu::new(&rs, [440, 1500], &project);
    let mut app = crate::app::App::with_tiles(
        &controls.ctx,
        TileCache::without_workers(std::env::temp_dir()),
    );
    app.project = project;
    app.sel = crate::timeline::Selection::Layer(1);
    app.playhead = 1.;
    let before = app.project.clone();
    let pixels = controls
        .render(|p, rect, _| {
            let mut root = egui::Ui::new(
                p.ctx().clone(),
                egui::Id::unique("model-attachment-controls"),
                egui::UiBuilder::new().max_rect(rect),
            );
            egui::CentralPanel::default()
                .show(&mut root, |ui| crate::inspector::show(ui, &mut app));
        })
        .unwrap();
    assert_eq!(before, app.project);
    image::save_buffer(
        std::env::temp_dir().join("omv_attachment_controls.png"),
        &pixels,
        440,
        1500,
        image::ColorType::Rgba8,
    )
    .unwrap();
}
#[test]
#[ignore = "requires GPU and FFmpeg"]
fn model_attachment_video_follows_pose_keys_seek_cuts_and_audio_in_encoded_output() {
    use crate::project::{Camera, CameraStop, Ease, Layer};
    let source =
        std::env::temp_dir().join(format!("omv-attachment-source-{}.mkv", std::process::id()));
    assert!(
        Command::new(ffmpeg_path())
            .args([
                "-v",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-protocol_whitelist", "file,pipe,fd", "-i",
                "color=lime:s=160x80:r=10:d=1",
                "-f",
                "lavfi",
                "-protocol_whitelist", "file,pipe,fd", "-i",
                "color=blue:s=160x80:r=10:d=1",
                "-f",
                "lavfi",
                "-protocol_whitelist", "file,pipe,fd", "-i",
                "sine=frequency=440:duration=2",
                "-filter_complex",
                "[0:v][1:v]concat=n=2:v=1:a=0[v]",
                "-map",
                "[v]",
                "-map",
                "2:a",
                "-c:a",
                "pcm_s16le",
                "-c:v",
                "ffv1"
            ])
            .arg(&source)
            .status()
            .unwrap()
            .success()
    );
    let imported = crate::video::import(&source, &AtomicBool::new(false)).unwrap();
    let mut child = crate::model_attachment::tests::image_layer([0, 255, 0, 255]);
    if let Layer::Overlay { media, .. } = &mut child {
        media.video = Some(imported.clip);
        let video = media.video.as_mut().unwrap();
        video.trim = 0.25;
        video.muted = false;
    }
    let camera = Camera {
        center: [0., 0.],
        zoom: 17.,
        pitch: 45.,
        bearing: 0.,
    };
    let mut model = crate::model3d::fixture_embedded(None);
    model.end = 8.;
    let mut project = Project {
        layers: vec![Layer::Model(model), child],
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
        ..Default::default()
    };
    project.background.map = false;
    project.ensure_ids();
    crate::model_attachment::attach(&mut project, 1, 0, 1.).unwrap();
    let settings = &mut project
        .meta_mut(1)
        .model_attachment
        .as_mut()
        .unwrap()
        .settings;
    settings.orientation = crate::model_attachment::Orientation::Fixed;
    settings.size = [100., 60.];
    settings.offset = [0., 40., 20.];
    settings.rotation_keys.insert(0., 0., Ease::Linear);
    settings.rotation_keys.insert(2., 90., Ease::Linear);
    settings.opacity_keys.insert(0., 0.25, Ease::Linear);
    settings.opacity_keys.insert(2., 0.75, Ease::Linear);
    let rs = test_rs();
    let tiles = TileCache::without_workers(std::env::temp_dir());
    let cancel = AtomicBool::new(false);
    let mut gpu = Gpu::new(&rs, [640, 480], &project);
    let mut other = Gpu::new(&rs, [640, 480], &project);
    let render = |gpu: &mut Gpu, p: &Project, time| {
        render_frame(gpu, p, time, 10, 1, &tiles, &cancel)
            .unwrap()
            .0
    };
    let mut keyed = project.clone();
    let Layer::Overlay { media, .. } = &mut keyed.layers[1] else {
        panic!()
    };
    media.key = Some(crate::media::ColorKey {
        color: [0, 255, 0],
        tolerance: 0.15,
        softness: 0.,
    });
    let mut pick_gpu = Gpu::new(&rs, [640, 480], &keyed);
    for (time, visible) in [(0.5, false), (1.2, true), (0.5, false)] {
        let frame = render(&mut pick_gpu, &keyed, time);
        let quad = pick_gpu
            .tex
            .models
            .attachment_quad(keyed.meta(1).id)
            .unwrap();
        let mid = Rect::from_points(&quad).center();
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(640., 480.));
        let view = crate::geo::View::new(&camera, [640., 480.], false);
        assert_eq!(
            pick_gpu
                .tex
                .models
                .content_at(&keyed, time, camera, &view, rect, mid)
                .unwrap()
                == Some(1),
            visible
        );
        let i = (mid.y as usize * 640 + mid.x as usize) * 4;
        assert_eq!(
            frame[i + 2] > 100 && frame[i + 2] > frame[i].saturating_add(40),
            visible
        );
    }
    let mut seen = Vec::new();
    for time in [0.9f32, 1.5, 0.9] {
        let actual = render(&mut gpu, &project, time);
        let source_image = crate::video::decode_frame(&source, time + 0.25, 2048, &cancel).unwrap();
        let color = source_image.get_pixel(80, 40);
        let srgb = |x: u8| {
            let v = x as f32 / 255.;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        let angle = (time as f64 * 45.).to_radians();
        let (sin, cos) = angle.sin_cos();
        let points = [[-50., -30.], [50., -30.], [50., 30.], [-50., 30.]].map(|[x, y]| {
            [
                (150. * time as f64 + x * cos - y * sin) as f32,
                (240. + x * sin + y * cos) as f32,
                20.,
            ]
        });
        let mut reference = project.clone();
        reference.layers.pop();
        reference.meta.pop();
        let Layer::Model(model) = &mut reference.layers[0] else {
            panic!()
        };
        model.asset = crate::model3d::fixture_embedded(Some((0, time as f64))).asset;
        reference.layers.push(Layer::Model(
            crate::model_attachment::tests::reference_plane(
                points,
                [
                    srgb(color[0]),
                    srgb(color[1]),
                    srgb(color[2]),
                    0.25 + time * 0.25,
                ],
            ),
        ));
        reference.ensure_ids();
        let expected = render(&mut other, &reference, time);
        let mean = actual
            .iter()
            .zip(&expected)
            .map(|(a, b)| a.abs_diff(*b) as u64)
            .sum::<u64>() as f64
            / actual.len() as f64;
        assert!(mean < 0.2, "video/baked pose {time}: {mean}");
        seen.push(actual);
    }
    assert_eq!(seen[0], seen[2]);
    assert_ne!(seen[0], seen[1]);
    let mut timed = project.clone();
    let Layer::Overlay { media, .. } = &mut timed.layers[1] else {
        panic!()
    };
    media.exit = crate::media::Exit::Wipe;
    let meta = timed.meta_mut(1);
    meta.animation_span = Some([0., 1.625]);
    meta.timing = Some(crate::timing::ClipTiming {
        fit: false,
        exit: 1.0,
        ..Default::default()
    });
    let count_blue = |frame: &[u8]| {
        frame
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[2] > 100 && p[2] > p[0].saturating_add(40))
            .count()
    };
    let (wiped, full) = (
        count_blue(&render(&mut pick_gpu, &timed, 1.5)),
        count_blue(&seen[1]),
    );
    assert!(
        wiped > full / 5 && wiped < full / 2,
        "mounted wipe retains {wiped} of {full} pixels"
    );
    let stats = gpu.tex.models.panel_stats();
    assert_eq!(stats, (1, 1, 3));
    assert_eq!(seen[0], render(&mut gpu, &project, 0.9));
    assert_eq!(stats, gpu.tex.models.panel_stats());
    let mut split = project.clone();
    assert!(crate::timeline::split_layer(&mut split, 0, 1.));
    assert!(crate::timeline::split_layer(&mut split, 2, 1.));
    assert_eq!(seen[1], render(&mut gpu, &split, 1.5));
    assert_eq!(
        project.playback_audio().iter().map(|a| a.used).sum::<f32>(),
        split.playback_audio().iter().map(|a| a.used).sum::<f32>()
    );
    let mut encoded = project.clone();
    encoded.duration = 1.8;
    encoded.export = ExportSettings {
        format: Format::WebM,
        ..es_mp4(320, 10)
    };
    let output =
        std::env::temp_dir().join(format!("omv-attachment-video-{}.webm", std::process::id()));
    run(&encoded, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    assert_eq!(count_frames(&output), 18);
    assert!(
        Command::new(ffmpeg_path())
            .args(["-v", "error", "-protocol_whitelist", "file,pipe,fd", "-i"])
            .arg(&output)
            .args(["-map", "0:a:0", "-f", "null", "-"])
            .status()
            .unwrap()
            .success()
    );
    let mut target = Gpu::new(&rs, encoded.export.size(), &encoded);
    for time in [0.9, 1.5] {
        let decoded = crate::video::decode_frame(&output, time, 640, &cancel).unwrap();
        let preview = render(&mut target, &encoded, time);
        let mean = preview
            .iter()
            .zip(decoded.as_raw())
            .map(|(a, b)| a.abs_diff(*b) as u64)
            .sum::<u64>() as f64
            / preview.len() as f64;
        assert!(mean < 2., "encoded video attachment {time}: {mean}");
    }
    image::save_buffer(
        std::env::temp_dir().join("omv_attachment_video_editor.png"),
        &seen[1],
        640,
        480,
        image::ColorType::Rgba8,
    )
    .unwrap();
    std::fs::remove_file(output).unwrap();
    std::fs::remove_file(source).unwrap();
}

#[test]
#[ignore = "requires GPU"]
fn attachment_picking_respects_panel_order_backfaces_and_displayed_ground() {
    use crate::model_attachment::{Attachment, Orientation, Settings, Source};
    use crate::project::{Camera, CameraStop, Ease, Layer};
    let camera = Camera {
        center: [0., 0.],
        zoom: 17.,
        pitch: 0.,
        bearing: 0.,
    };
    let mut project = Project {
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
        layers: vec![
            crate::model_attachment::tests::image_layer([0, 255, 0, 255]),
            crate::model_attachment::tests::image_layer([0, 0, 255, 255]),
        ],
        ..Default::default()
    };
    project.background.map = false;
    project.ensure_ids();
    let source = |height, face_angle| Source::Frozen {
        anchor: [0., 0.],
        frame: (glam::DMat4::from_translation(glam::DVec3::Y * height)
            * glam::DMat4::from_rotation_x(face_angle))
        .to_cols_array(),
    };
    for i in 0..2 {
        project.meta_mut(i).model_attachment = Some(Attachment {
            source: source(150. - 100. * i as f64, -std::f64::consts::FRAC_PI_2),
            settings: Settings {
                size: [400., 240.],
                orientation: Orientation::Fixed,
                double_sided: false,
                ..Default::default()
            },
        });
    }
    if let Layer::Overlay { media, .. } = &mut project.layers[0] {
        media.fit = crate::media::Fit::Stretch;
        media.mask = vec![[0., 0.], [0.5, 0.], [0.5, 1.], [0., 1.]];
    }
    let rs = test_rs();
    let tiles = TileCache::without_workers(std::env::temp_dir());
    let mut gpu = Gpu::new(&rs, [640, 480], &project);
    let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(640., 480.));
    let view = crate::geo::View::new(&camera, [640., 480.], false);
    let left = egui::pos2(300.5, 240.5);
    let right = egui::pos2(340.5, 240.5);
    let check = |gpu: &mut Gpu, p: &Project, expected: [Option<(usize, usize)>; 2]| {
        let pixels = gpu
            .render(|pt, r, tex| {
                scene::paint(pt, r, p, 1., Some(camera), &tiles, tex);
            })
            .unwrap();
        for (point, target) in [left, right].into_iter().zip(expected) {
            let i = (point.y as usize * 640 + point.x as usize) * 4;
            let hit = gpu
                .tex
                .models
                .content_at(p, 1., camera, &view, rect, point)
                .unwrap();
            assert_eq!(hit, target.map(|(idx, _)| idx), "point {point:?}");
            if let Some((_, channel)) = target {
                assert_eq!(pixels[i + channel], 255);
                assert_eq!(pixels[i + (channel + 1) % 3], 0);
            } else {
                assert!(
                    pixels[i + 1] < 255 && pixels[i + 2] < 255,
                    "hidden panel visible"
                );
            }
        }
    };
    check(&mut gpu, &project, [Some((0, 1)), Some((1, 2))]);
    let q = crate::model3d::pointer_query(rect, left, 1.).unwrap();
    let behind = gpu
        .tex
        .models
        .nearest_content(&project, 1., camera, &view, rect, q, Some(0))
        .unwrap()
        .unwrap();
    assert_eq!(
        behind.index, 1,
        "placement excludes only the panel being edited"
    );
    project.swap_layers(0, 1);
    check(&mut gpu, &project, [Some((1, 1)), Some((0, 2))]);
    project
        .meta_mut(1)
        .model_attachment
        .as_mut()
        .unwrap()
        .source = source(150., std::f64::consts::FRAC_PI_2);
    check(&mut gpu, &project, [Some((0, 2)), Some((0, 2))]);
    project
        .meta_mut(1)
        .model_attachment
        .as_mut()
        .unwrap()
        .settings
        .double_sided = true;
    check(&mut gpu, &project, [Some((1, 1)), Some((0, 2))]);
    project
        .meta_mut(1)
        .model_attachment
        .as_mut()
        .unwrap()
        .settings
        .opacity = 0.;
    project
        .meta_mut(0)
        .model_attachment
        .as_mut()
        .unwrap()
        .source = source(-100., -std::f64::consts::FRAC_PI_2);
    project.background.map = true;
    check(&mut gpu, &project, [None, None]);
    project.background.map = false;
    check(&mut gpu, &project, [Some((0, 2)), Some((0, 2))]);
}

#[test]
#[ignore = "requires GPU and FFmpeg"]
fn model_region_window_matches_moving_preview_pick_and_encoded_video() {
    use crate::project::{Ease, Layer};
    let (mut app, _, _) = crate::app::surface_region::tests::authored_window();
    let rs = test_rs();
    let mut inspector = Gpu::new(&rs, [400, 580], &app.project);
    let before = app.project.clone();
    let pixels = inspector
        .render(|p, rect, _| {
            let mut ui = egui::Ui::new(
                p.ctx().clone(),
                egui::Id::unique("surface-region-control-test"),
                egui::UiBuilder::new().max_rect(rect),
            );
            egui::CentralPanel::default().show(&mut ui, |ui| crate::inspector::show(ui, &mut app));
        })
        .unwrap();
    assert_eq!(app.project, before);
    image::save_buffer(
        std::env::temp_dir().join("omv-model-region-controls.png"),
        &pixels,
        400,
        580,
        image::ColorType::Rgba8,
    )
    .unwrap();
    let mut project = app.project;
    let camera = project.stops[0].cam;
    let Layer::Region(r) = &mut project.layers[1] else {
        unreachable!()
    };
    r.fill = [0, 255, 0, 255];
    project.duration = 1.;
    project.export = ExportSettings {
        format: Format::WebM,
        ..es_mp4(320, 10)
    };
    let motion = &mut project.meta_mut(0).model_motion;
    motion.longitude.insert(0., 0., Ease::Linear);
    motion.longitude.insert(1., 0.0006, Ease::Linear);
    motion.rotation[1].insert(0., 0., Ease::Linear);
    motion.rotation[1].insert(1., 45., Ease::Linear);

    let tiles = TileCache::without_workers(std::env::temp_dir());
    let cancel = AtomicBool::new(false);
    let size = project.export.size();
    let mut gpu = Gpu::new(&rs, size, &project);
    let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(size[0] as f32, size[1] as f32));
    let view = crate::geo::View::new(&camera, [rect.width(), rect.height()], false);
    let mut previous = vec![];
    let mut preview = vec![];
    for time in [0.1, 0.8, 0.1] {
        let rgba = render_frame(&mut gpu, &project, time, 10, 1, &tiles, &cancel)
            .unwrap()
            .0;
        if time == 0.8 {
            preview = rgba.clone();
        }
        let model = crate::model_motion::evaluated(&project, 0, time)
            .unwrap()
            .unwrap();
        let matrix = model.matrix(&view).unwrap();
        for (xz, index) in [
            ([0., 0.], None),
            ([45., 0.], Some(1)),
            ([-40., -40.], Some(1)),
            ([73., 0.], Some(0)),
        ] {
            let p = matrix.project_point3(glam::DVec3::new(xz[0], 0., xz[1]));
            let pixel = rect.center()
                + egui::vec2(
                    p.x as f32 * rect.width() / 2.,
                    -p.y as f32 * rect.height() / 2.,
                );
            let offset = (pixel.y as usize * size[0] as usize + pixel.x as usize) * 4;
            let rgb = &rgba[offset..offset + 3];
            let green = rgb[1] > 220 && rgb[0] < 30 && rgb[2] < 30;
            assert_eq!(green, index == Some(1), "at {xz:?}, {time}s, RGB {rgb:?}");
            let query = crate::model3d::pointer_query(rect, pixel, 1.).unwrap();
            let picked = gpu
                .tex
                .models
                .nearest_content(&project, time, camera, &view, rect, query, None)
                .unwrap();
            assert_eq!(picked.map(|p| p.index), index);
        }
        if time == 0.1 {
            if previous.is_empty() {
                previous = rgba;
            } else {
                assert_eq!(rgba, previous);
            }
        }
    }
    assert_ne!(previous, preview);
    let path = std::env::temp_dir().join(format!("omv-window-model-{}.webm", std::process::id()));
    run(&project, &path, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    assert_eq!(count_frames(&path), 10);
    let decoded = crate::video::decode_frame(&path, 0.8, 1024, &cancel).unwrap();
    assert_eq!([decoded.width(), decoded.height()], size);
    let error = preview
        .iter()
        .zip(decoded.as_raw())
        .map(|(a, b)| a.abs_diff(*b) as u64)
        .sum::<u64>() as f64
        / preview.len() as f64;
    assert!(
        error < 2.,
        "preview/WebM mean absolute channel error {error}"
    );
    image::save_buffer(
        std::env::temp_dir().join("omv-model-region-window.png"),
        &preview,
        size[0],
        size[1],
        image::ColorType::Rgba8,
    )
    .unwrap();
    std::fs::remove_file(path).unwrap();
    let Layer::Model(m) = &mut project.layers[0] else {
        unreachable!()
    };
    m.rotation[0] = 180.;
    let render = |gpu: &mut Gpu, project: &Project| {
        render_frame(gpu, project, 0.1, 10, 1, &tiles, &cancel)
            .unwrap()
            .0
    };
    // Isolate face culling by freezing the back-facing region and removing its
    // opaque parent, which otherwise correctly hides a mark on the far side.
    crate::model_attachment::detach(&mut project, 1, 0.1, &view).unwrap();
    project.remove_layer(0);
    let hidden = render(&mut gpu, &project);
    let green = |rgba: &[u8]| {
        rgba.as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[1] > 220 && p[0] < 30 && p[2] < 30)
            .count()
    };
    assert_eq!(green(&hidden), 0);
    let attachment = project.meta_mut(0).model_attachment.as_mut().unwrap();
    let crate::model_attachment::Source::FrozenRegion { plane, .. } = &mut attachment.source else {
        unreachable!()
    };
    // Reversing one UV axis must keep the geometric back face hidden.
    for value in &mut plane[..3] {
        *value = -*value;
    }
    assert_eq!(green(&render(&mut gpu, &project)), 0);
    project
        .meta_mut(0)
        .model_attachment
        .as_mut()
        .unwrap()
        .settings
        .double_sided = true;
    assert!(green(&render(&mut gpu, &project)) > 100);
}
