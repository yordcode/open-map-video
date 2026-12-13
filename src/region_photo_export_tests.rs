#[test]
#[ignore = "requires GPU and FFmpeg"]
fn footage_photo_follows_perspective_and_freezes_across_a_portable_export() {
    use crate::project::{Aspect, ExitFx, Layer, LayerMeta, Region, RegionFx};
    use crate::tracking::{Binding, Sample};
    use crate::tracking_plane::Plane;
    use base64::Engine as _;

    let (mut project, dir) = crate::motion_analysis::tests::footage_fixture();
    const SIDE: usize = 720;
    project.export = ExportSettings {
        aspect: Aspect::Square,
        format: Format::WebM,
        ..es_mp4(SIDE as u32, 24)
    };
    project.background.map = false;
    project.background.color = [19, 27, 37, 255];
    if let Layer::Overlay { media, opacity, .. } = &mut project.layers[0] {
        media.screen = true;
        media.width = 1.;
        media.height = 1.;
        media.fit = crate::media::Fit::Stretch;
        *opacity = 0.;
    }
    let perspective = Plane::from_matrix(glam::DMat3::from_cols_array(&[
        0.7, 0.47, 0.18, -0.42, 0.65, -0.15, 0.39, 0.01, 1.,
    ]))
    .unwrap();
    let track = &mut project.tracking.tracks[0];
    track.corrections = vec![
        Sample::default(),
        Sample {
            time: 0.75,
            plane: Some(perspective),
            ..Default::default()
        },
    ];
    track.intervals = vec![[0., 1.]];
    let binding = Binding {
        owner: project.meta(0).id,
        track: project.tracking.tracks[0].id.clone(),
        ..Default::default()
    };
    let colors = [
        [220, 25, 30, 255],
        [28, 209, 42, 255],
        [30, 51, 225, 255],
        [235, 195, 26, 255],
    ];
    let pattern = image::RgbaImage::from_fn(128, 96, |x, y| {
        image::Rgba(colors[usize::from(x >= 64) + 2 * usize::from(y >= 48)])
    });
    let mut png = std::io::Cursor::new(Vec::new());
    pattern.write_to(&mut png, image::ImageFormat::Png).unwrap();
    let mut region = Region::new(
        "Tracked photo".into(),
        vec![[0.18, 0.18], [0.78, 0.18], [0.78, 0.78], [0.18, 0.78]],
    );
    region.footage = Some(crate::footage_region::Space::Track);
    region.holes = vec![vec![[0.42, 0.42], [0.52, 0.42], [0.52, 0.52], [0.42, 0.52]]];
    region.image = base64::engine::general_purpose::STANDARD.encode(png.into_inner()).into();
    region.fill = [161, 73, 173, 255];
    region.border_width = 0.;
    region.effect = RegionFx::FadeIn;
    region.effect_dur = 0.02;
    region.footage_feather = 10.;
    region.exit = ExitFx::None;
    region.end = 1.;
    project.insert_layer(
        1,
        Layer::Region(region),
        LayerMeta {
            attachment: Some(binding),
            ..Default::default()
        },
    );
    let aspect = crate::footage_region::photo_aspect(&project, 1, 0.75).unwrap();
    if let Layer::Region(region) = &mut project.layers[1] {
        region.footage_photo = crate::region_photo::Placement::frame(region, aspect);
        assert!(region.footage_photo.is_some());
        // A later outline edit extends beyond the photo without moving it.
        region.points[1][0] = 0.91;
        region.points[2][0] = 0.91;
    }

    let rs = test_rs();
    let tiles = TileCache::without_workers(dir.join("tiles"));
    let cancel = AtomicBool::new(false);
    let size = project.export.size();
    assert_eq!(size, [SIDE as u32; 2]);
    let mut gpu = Gpu::new(&rs, size, &project);
    let render = |gpu: &mut Gpu, project: &Project, time| {
        render_frame(gpu, project, time, 24, 1, &tiles, &cancel)
            .unwrap()
            .0
    };
    let expected_point = |[x, y]: [f64; 2]| {
        let scale = 1. + 0.18 * x - 0.15 * y;
        [
            ((0.7 * x - 0.42 * y + 0.39) / scale * SIDE as f64) as usize,
            ((0.47 * x + 0.65 * y + 0.01) / scale * SIDE as f64) as usize,
        ]
    };
    let check_pixels = |pixels: &[u8], tolerance| {
        let samples = [
            ([0.30, 0.30], colors[0]),
            ([0.65, 0.30], colors[1]),
            ([0.30, 0.65], colors[2]),
            ([0.66, 0.66], colors[3]),
            ([0.47, 0.47], [19, 27, 37, 255]),
            ([0.855, 0.52], [161, 73, 173, 255]),
        ];
        for (point, expected) in samples {
            let [x, y] = expected_point(point);
            let actual = &pixels[(y * SIDE + x) * 4..(y * SIDE + x + 1) * 4];
            assert!(
                actual
                    .iter()
                    .zip(expected)
                    .all(|(a, b)| a.abs_diff(b) <= tolerance),
                "{point:?} at {x},{y}: {actual:?} vs {expected:?}"
            );
        }
    };

    let frame = render(&mut gpu, &project, 0.75);
    check_pixels(&frame, 4);
    let camera = crate::anim::camera_at(&project.stops, 0.75, crate::scene::FALLBACK_CAM);
    let rect = Rect::from_min_size(Pos2::ZERO, egui::Vec2::splat(SIDE as f32));
    let view = crate::geo::View::new(&camera, [SIDE as f32; 2], project.globe);
    let mut detached = project.clone();
    let frozen = crate::footage_region::frozen(&project, 1, 0.75, &view, rect).unwrap();
    detached.layers[1] = Layer::Region(frozen);
    detached.meta_mut(1).attachment = None;
    assert_eq!(frame, render(&mut gpu, &detached, 0.75));
    assert!(crate::timeline::split_layer(&mut project, 1, 0.375));
    let path = dir.join("tracked-photo.omv");
    crate::project::save(&project, &path).unwrap();
    let reopened = crate::project::load(&path).unwrap();
    assert_eq!(frame, render(&mut gpu, &reopened, 0.75));
    let output = dir.join("tracked-photo.webm");
    run(&reopened, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let decoded = decoded_rgba(&output);
    let stride = SIDE * SIDE * 4;
    assert_eq!(decoded.len(), 24 * stride);
    check_pixels(&decoded[18 * stride..19 * stride], 14);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
#[ignore = "requires GPU and FFmpeg"]
fn footage_photo_keeps_original_crop_at_the_globe_horizon() {
    use crate::project::{
        Aspect, Camera, CameraStop, Ease, ExitFx, Layer, LayerMeta, Region, RegionFx,
    };
    use crate::tracking::{Binding, Sample};
    use base64::Engine as _;

    let (mut project, dir) = crate::motion_analysis::tests::footage_fixture();
    const SIDE: usize = 720;
    project.export = ExportSettings {
        aspect: Aspect::Square,
        format: Format::WebM,
        ..es_mp4(SIDE as u32, 24)
    };
    project.globe = true;
    project.background.map = false;
    project.background.color = [22, 26, 32, 255];
    let camera = Camera {
        center: [34., 16.],
        zoom: 4.,
        bearing: 0.,
        pitch: 0.,
    };
    project.stops = vec![CameraStop {
        t: 0.0,
        hold: 0.0,
        ease: Ease::Linear,
        cam: camera,
        style: None,
        labels: None,
        dim: 0.0,
        transition: Default::default(),
        zoom_delay: 0.0,
        zoom_dur: None, camera_phase: None,
    }];
    if let Layer::Overlay {
        media,
        opacity,
        center,
        width_km,
        ..
    } = &mut project.layers[0]
    {
        media.screen = false;
        *opacity = 0.0;
        *center = [98., 16.];
        *width_km = 5000.0;
    }
    let track = &mut project.tracking.tracks[0];
    track.corrections = vec![
        Sample::default(),
        Sample {
            time: 1.0,
            ..Default::default()
        },
    ];
    track.intervals = vec![[0.0, 1.0]];
    let binding = Binding {
        owner: project.meta(0).id,
        track: project.tracking.tracks[0].id.clone(),
        ..Default::default()
    };

    let image = image::RgbaImage::from_fn(128, 128, |x, _| {
        image::Rgba(match x {
            0..49 => [12, 222, 54, 236],
            49..91 => [22, 58, 234, 236],
            _ => [250, 221, 21, 236],
        })
    });
    let mut png = std::io::Cursor::new(Vec::new());
    image.write_to(&mut png, image::ImageFormat::Png).unwrap();
    let mut region = Region::new(
        "Across the horizon".into(),
        vec![[0.17, 0.19], [0.97, 0.19], [0.97, 0.81], [0.17, 0.81]],
    );
    region.footage = Some(crate::footage_region::Space::Track);
    region.image = base64::engine::general_purpose::STANDARD.encode(png.into_inner()).into();
    region.fill = [193, 45, 43, 224];
    region.border_width = 0.0;
    region.footage_feather = 8.0;
    region.effect = RegionFx::FadeIn;
    region.effect_dur = 0.0;
    region.exit = ExitFx::None;
    region.end = 1.0;
    project.insert_layer(
        1,
        Layer::Region(region),
        LayerMeta {
            attachment: Some(binding),
            ..Default::default()
        },
    );
    let time = 0.5;
    let aspect = crate::footage_region::photo_aspect(&project, 1, time).unwrap();
    if let Layer::Region(region) = &mut project.layers[1] {
        region.footage_photo = crate::region_photo::Placement::frame(region, aspect);
        region.points[0][0] = 0.07;
        region.points[3][0] = 0.07;
        region.holes = vec![vec![[0.32, 0.45], [0.41, 0.45], [0.41, 0.62], [0.32, 0.62]]];
    }

    let rs = test_rs();
    let tiles = TileCache::without_workers(dir.join("tiles"));
    let cancel = AtomicBool::new(false);
    let size = project.export.size();
    let mut gpu = Gpu::new(&rs, size, &project);
    let view = crate::geo::View::new(&camera, size.map(|n| n as f32), true);
    let rect = Rect::from_min_size(Pos2::ZERO, egui::Vec2::splat(SIDE as f32));
    assert!(crate::scene::media_point(&view, rect, &project.layers[0], [0.97, 0.19]).is_none());
    let projected = crate::footage_region::projected(&project, 1, time, &view, rect).unwrap();
    assert!(projected.footage_photo.is_none());
    assert!(
        !projected
            .footage_photo_patch
            .as_ref()
            .unwrap()
            .coverage()
            .is_empty()
    );
    let check = |frame: &[u8]| {
        let pixel = |u, v| {
            let p = crate::scene::media_point(&view, rect, &project.layers[0], [u, v]).unwrap();
            let i = (p.y.floor() as usize * SIDE + p.x.floor() as usize) * 4;
            [frame[i], frame[i + 1], frame[i + 2]]
        };
        let green = pixel(0.28, 0.34);
        let blue = pixel(0.55, 0.49);
        let hole = pixel(0.36, 0.53);
        let outside_photo = pixel(0.12, 0.48);
        assert!(green[1] > 150 && green[0] < 90, "{green:?}");
        assert!(blue[2] > 150 && blue[0] < 90, "{blue:?}");
        assert!(
            hole.into_iter()
                .zip([22u8, 26, 32])
                .all(|(a, b)| a.abs_diff(b) <= 10),
            "{hole:?}"
        );
        assert!(
            outside_photo[0] > 135 && outside_photo[1] < 85,
            "{outside_photo:?}"
        );
    };
    let render = |gpu: &mut Gpu, project: &Project| {
        render_frame(gpu, project, time, 24, 1, &tiles, &cancel)
            .unwrap()
            .0
    };
    let frame = render(&mut gpu, &project);
    check(&frame);
    let frozen = crate::footage_region::frozen(&project, 1, time, &view, rect).unwrap();
    let mut detached = project.clone();
    detached.layers[1] = Layer::Region(frozen);
    detached.meta_mut(1).attachment = None;
    assert!(
        frame == render(&mut gpu, &detached),
        "The camera cut changed when the photo was detached"
    );
    let saved = dir.join("globe-photo.omv");
    crate::project::save(&detached, &saved).unwrap();
    let reopened = crate::project::load(&saved).unwrap();
    assert!(
        frame == render(&mut gpu, &reopened),
        "The camera cut changed after reopening the detached photo"
    );
    let output = dir.join("globe-photo.webm");
    run(&reopened, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let decoded = decoded_rgba(&output);
    let stride = SIDE * SIDE * 4;
    assert_eq!(decoded.len(), 24 * stride);
    check(&decoded[12 * stride..13 * stride]);
    std::fs::remove_dir_all(dir).unwrap();
}
