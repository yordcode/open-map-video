#[test]
#[ignore = "requires GPU and FFmpeg"]
fn keyed_media_pose_matches_picking_and_encoded_frames_after_a_cut() {
    use crate::keyframes::Keyframe;
    use crate::project::{Aspect, Ease, Layer};

    let mut image = crate::model_attachment::tests::image_layer([30, 225, 110, 255]);
    let Layer::Overlay { media, end, .. } = &mut image else {
        panic!()
    };
    media.screen = true;
    media.pos = [0.25, 0.35];
    media.width = 0.25;
    media.height = 0.15;
    media.callout_frame.visible = true;
    media.callout_frame.color = [255, 90, 70];
    media.callout_frame.width = 8.;
    media.callout_frame.leader = crate::media::LeaderStyle::MovingDashes;
    media.exit = crate::media::Exit::Wipe;
    *end = 3.;
    let mut project = Project {
        layers: vec![image],
        duration: 3.,
        auto_duration: false,
        export: ExportSettings {
            aspect: Aspect::Square,
            format: Format::WebM,
            ..es_mp4(720, 24)
        },
        ..Default::default()
    };
    project.background.map = false;
    project.background.color = [10, 20, 35, 255];
    project.meta_mut(0).timing = Some(crate::timing::ClipTiming {
        entrance: 0.5,
        hold: 1.5,
        exit: 1.0,
        ..Default::default()
    });
    let tracks = &mut project.meta_mut(0).media_motion;
    for (track, start, end) in [
        (&mut tracks.frame_x, 0.25, 0.75),
        (&mut tracks.frame_y, 0.35, 0.55),
        (&mut tracks.frame_width, 0.25, 0.50),
        (&mut tracks.frame_height, 0.15, 0.25),
        (&mut tracks.rotation, 0., 50.),
        (&mut tracks.opacity, 0.5, 1.),
    ] {
        track.insert(Keyframe {
            time: 0.,
            value: start,
            ease: Ease::Linear,
        });
        track.insert(Keyframe {
            time: 2.,
            value: end,
            ease: Ease::Linear,
        });
    }
    let mut reference = project.clone();
    reference.meta_mut(0).media_motion = Default::default();
    let Layer::Overlay {
        media,
        rotation,
        opacity,
        ..
    } = &mut reference.layers[0]
    else {
        panic!()
    };
    media.pos = [0.5, 0.45];
    media.width = 0.375;
    media.height = 0.2;
    *rotation = 25.;
    *opacity = 0.75;

    let dir = tempfile::tempdir().unwrap();
    let tiles = TileCache::without_workers(dir.path().join("tiles"));
    let rs = test_rs();
    let cancel = AtomicBool::new(false);
    let size = project.export.size();
    let mut gpu = Gpu::new(&rs, size, &project);
    let render =
        |gpu: &mut Gpu, p: &Project| render_frame(gpu, p, 1., 24, 1, &tiles, &cancel).unwrap().0;
    let expected = render(&mut gpu, &reference);
    let actual = render(&mut gpu, &project);
    let color = actual
        .as_chunks::<4>()
        .0
        .iter()
        .any(|pixel| pixel[1] > 140 && pixel[0] < 45);
    assert!(color);
    let frame_ink = |[r, g, b, _]: [u8; 4]| r > 125 && g < 105 && b < 105;
    assert!(
        actual
            .as_chunks::<4>()
            .0
            .iter()
            .any(|&pixel| frame_ink(pixel))
    );
    assert!(
        actual
            .as_chunks::<4>()
            .0
            .iter()
            .enumerate()
            .any(|(i, &pixel)| {
                i / size[0] as usize > (size[1] as f32 * 0.7) as usize && frame_ink(pixel)
            })
    );
    let mean = |a: &[u8], b: &[u8]| {
        assert_eq!(a.len(), b.len());
        a.iter()
            .zip(b)
            .map(|(a, b)| f64::from(a.abs_diff(*b)))
            .sum::<f64>()
            / a.len() as f64
    };
    assert!(mean(&actual, &expected) < 0.01);

    let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(720., 720.));
    let view = crate::geo::View::new(
        &crate::project::Camera {
            center: [0., 0.],
            zoom: 8.,
            pitch: 0.,
            bearing: 0.,
        },
        [720., 720.],
        false,
    );
    let posed = crate::media_motion::pose(&project, 0, 1.).unwrap();
    let at = rect.lerp_inside([0.5, 0.45]);
    assert!(scene::overlay_hit(&view, rect, &posed, at));
    assert!(!scene::overlay_hit(&view, rect, &project.layers[0], at));
    let uv = scene::media_uv_at(&view, rect, &posed, at).unwrap();
    assert!((uv[0] - 0.5).abs() < 1e-4 && (uv[1] - 0.5).abs() < 1e-4);

    let exit_time = 2.875;
    let render_exit = |gpu: &mut Gpu, p: &Project| {
        render_frame(gpu, p, exit_time, 24, 1, &tiles, &cancel)
            .unwrap()
            .0
    };
    let exit_frame = render_exit(&mut gpu, &project);
    let mut holding = project.clone();
    holding.meta_mut(0).timing.as_mut().unwrap().animate_out = false;
    let green = |frame: &[u8]| {
        frame
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[1] > p[0].saturating_add(35) && p[1] > p[2].saturating_add(20))
            .count()
    };
    let (remaining, full) = (green(&exit_frame), green(&render_exit(&mut gpu, &holding)));
    assert!(
        remaining > full / 5 && remaining < full / 2,
        "wipe retains {remaining} of {full} pixels"
    );

    assert!(crate::timeline::split_layer(&mut project, 0, 0.7));
    let path = dir.path().join("media-keys.omv");
    crate::project::save(&project, &path).unwrap();
    let project = crate::project::load(&path).unwrap();
    assert!(render(&mut gpu, &project) == actual);
    assert!(render_exit(&mut gpu, &project) == exit_frame);
    let output = dir.path().join("media-keys.webm");
    run(&project, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let decoded = crate::video::decode_frame(&output, 1., 720, &cancel).unwrap();
    assert!(mean(&actual, decoded.as_raw()) < 2.);
    let decoded_exit = crate::video::decode_frame(&output, exit_time, 720, &cancel).unwrap();
    assert!(mean(&exit_frame, decoded_exit.as_raw()) < 2.);
}

#[test]
#[ignore = "requires GPU and FFmpeg"]
fn geographic_video_path_matches_baked_pose_and_encoded_cut() {
    use crate::project::{Aspect, Camera, CameraStop, Ease, Layer, OverlayAnim};

    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("path-source.mkv");
    assert!(
        Command::new(ffmpeg_path())
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-protocol_whitelist", "file,pipe,fd", "-i",
                "color=lime:s=96x48:r=24:d=1",
                "-f",
                "lavfi",
                "-protocol_whitelist", "file,pipe,fd", "-i",
                "color=blue:s=96x48:r=24:d=1",
                "-filter_complex",
                "[0:v][1:v]concat=n=2:v=1:a=0[v]",
                "-map",
                "[v]",
                "-c:v",
                "ffv1",
            ])
            .arg(&source)
            .status()
            .unwrap()
            .success()
    );
    let cancel = AtomicBool::new(false);
    let clip = crate::video::import(&source, &cancel).unwrap().clip;
    let center = [100.5, 13.75];
    let camera = Camera {
        center,
        zoom: 14.5,
        pitch: 17.,
        bearing: 24.,
    };
    let mut layer = Layer::new_overlay([100.49, 13.75], String::new(), 0.5, "Video".into(), 1.25);
    let Layer::Overlay {
        media,
        anim,
        end,
        opacity,
        ..
    } = &mut layer
    else {
        panic!()
    };
    media.video = Some(clip);
    *anim = OverlayAnim::Cut;
    *end = 2.;
    *opacity = 1.;
    let mut project = Project {
        layers: vec![layer],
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
            ..es_mp4(360, 24)
        },
        ..Default::default()
    };
    project.background.map = false;
    project.background.color = [14, 23, 32, 255];
    let mut path =
        crate::motion_path::Path::new(vec![[100.49, 13.75], [100.51, 13.75]], 0., 2.).unwrap();
    path.auto_rotate = true;
    assert!(crate::map_object_path::install(&mut project, 0, path));
    let mut baked = project.clone();
    baked.meta_mut(0).model_motion.path = None;
    let Layer::Overlay {
        center: position,
        rotation,
        ..
    } = &mut baked.layers[0]
    else {
        panic!()
    };
    *position = [100.5025, center[1]];
    *rotation = 90.;
    let tiles = TileCache::without_workers(dir.path().join("tiles"));
    let rs = test_rs();
    let mut gpu = Gpu::new(&rs, project.export.size(), &project);
    let render = |gpu: &mut Gpu, project: &Project, at| {
        render_frame(gpu, project, at, 24, 1, &tiles, &cancel)
            .unwrap()
            .0
    };
    let actual = render(&mut gpu, &project, 1.25);
    let blue = |frame: &[u8]| {
        frame
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|pixel| pixel[2] > 130 && pixel[1] < 55)
            .count()
    };
    assert!(blue(&actual) > 150);
    assert_eq!(blue(&render(&mut gpu, &project, 0.5)), 0);
    assert!(actual == render(&mut gpu, &baked, 1.25));
    assert!(crate::timeline::split_layer(&mut project, 0, 0.8));
    let path = dir.path().join("video-path.omv");
    crate::project::save(&project, &path).unwrap();
    let mut loaded = crate::project::load(&path).unwrap();
    loaded.export = project.export;
    assert!(actual == render(&mut gpu, &loaded, 1.25));
    let output = dir.path().join("video-path.webm");
    run(&loaded, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let frame = crate::video::decode_frame(&output, 1.25, 360, &cancel).unwrap();
    let mean = actual
        .iter()
        .zip(frame.as_raw())
        .map(|(a, b)| f64::from(a.abs_diff(*b)))
        .sum::<f64>()
        / actual.len() as f64;
    assert!(mean < 2.0);
}
