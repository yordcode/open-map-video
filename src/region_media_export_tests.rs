#[test]
#[ignore = "requires GPU and FFmpeg"]
fn area_side_video_follows_its_map_region_and_matches_the_encoded_clip() {
    use crate::project::{Aspect, Camera, CameraStop, Ease, Layer, Region};

    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source.mkv");
    let status = ffmpeg_command(ffmpeg_path())
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-protocol_whitelist", "file,pipe,fd", "-i",
            "color=red:s=64x48:r=10:d=1",
            "-f",
            "lavfi",
            "-protocol_whitelist", "file,pipe,fd", "-i",
            "color=blue:s=64x48:r=10:d=1",
            "-filter_complex",
            "[0:v][1:v]concat=n=2:v=1:a=0",
            "-c:v",
            "ffv1",
        ])
        .arg(&source)
        .status()
        .unwrap();
    assert!(status.success());
    let cancel = AtomicBool::new(false);
    let video = crate::video::import(&source, &cancel).unwrap();
    let mut region = Region::new(
        "Chiang Mai".into(),
        vec![
            [98.75, 18.55],
            [99.25, 18.55],
            [99.25, 19.05],
            [98.75, 19.05],
        ],
    );
    region.end = 2.;
    region.exit = crate::project::ExitFx::None;
    let mut card = crate::region_media::Card::default();
    card.replace(video.clip);
    region.video_card = Some(Box::new(card));
    let camera = Camera {
        center: [99., 18.8],
        zoom: 7.,
        pitch: 0.,
        bearing: 0.,
    };
    let mut project = Project {
        layers: vec![Layer::Region(region)],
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
            ..es_mp4(320, 24)
        },
        duration: 2.,
        auto_duration: false,
        ..Default::default()
    };
    project.background.map = false;
    project.background.color = [15, 20, 25, 255];
    let rs = test_rs();
    let tiles = TileCache::without_workers(dir.path().join("tiles"));
    let size = project.export.size();
    let mut gpu = Gpu::new(&rs, size, &project);
    let render = |gpu: &mut Gpu, p: &Project, time| {
        render_frame(gpu, p, time, 24, 1, &tiles, &cancel)
            .unwrap()
            .0
    };
    let pixels = |buffer: &[u8], channel: usize| {
        let mut bounds = Rect::NOTHING;
        for (i, rgba) in buffer.as_chunks::<4>().0.iter().enumerate() {
            if rgba[channel] > 195 && rgba[(channel + 2) % 4] < 45 && rgba[1] < 45 {
                bounds.extend_with(Pos2::new(
                    (i % size[0] as usize) as f32,
                    (i / size[0] as usize) as f32,
                ));
            }
        }
        bounds
    };
    let early = render(&mut gpu, &project, 0.5);
    let late = render(&mut gpu, &project, 1.5);
    let blue = pixels(&late, 2);
    assert!(blue.is_positive() && blue.left() > size[0] as f32 * 0.5);
    assert_eq!(pixels(&early, 0), blue);

    let mut moved = project.clone();
    moved.stops[0].cam.center[0] += 0.5;
    let shifted = pixels(&render(&mut gpu, &moved, 1.5), 2);
    let expected_pan = 0.5 / 360. * (256. * 128.) * size[1] as f32 / 1080.;
    assert!((blue.left() - shifted.left() - expected_pan).abs() < 1.);
    assert!(crate::timeline::split_layer(&mut project, 0, 0.7));
    let path = dir.path().join("region.omv");
    crate::project::save(&project, &path).unwrap();
    let project = crate::project::load(&path).unwrap();
    assert_eq!(pixels(&render(&mut gpu, &project, 1.5), 2), blue);
    let output = dir.path().join("region.webm");
    run(&project, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    assert_eq!(count_frames(&output), 48);
    let decoded_early = crate::video::decode_frame(&output, 0.5, size[0], &cancel).unwrap();
    assert!(
        pixels(decoded_early.as_raw(), 0)
            .center()
            .distance(blue.center())
            < 2.
    );
    let decoded = crate::video::decode_frame(&output, 1.5, size[0], &cancel).unwrap();
    assert!(pixels(decoded.as_raw(), 2).center().distance(blue.center()) < 2.);
}

#[test]
#[ignore = "requires GPU"]
fn photo_moves_from_the_region_fill_to_the_side_without_requesting_hidden_video() {
    use crate::footage_region::Space;
    use crate::project::{Layer, Region, RegionFx};
    use crate::region_media::{Card, Layout, Side};

    let Layer::Overlay { png_base64, .. } =
        crate::model_attachment::tests::image_layer([30, 220, 145, 255])
    else {
        panic!()
    };
    let mut region = Region::new(
        "Photo".into(),
        vec![[0.35, 0.35], [0.65, 0.35], [0.65, 0.65], [0.35, 0.65]],
    );
    region.footage = Some(Space::Screen);
    region.effect = RegionFx::FadeIn;
    region.effect_dur = 0.;
    region.fill = [110, 70, 30, 255];
    region.image = png_base64;
    let mut project = Project {
        layers: vec![Layer::Region(region)],
        ..Default::default()
    };
    project.background.map = false;
    let dir = tempfile::tempdir().unwrap();
    let rs = test_rs();
    let tiles = TileCache::without_workers(dir.path().join("tiles"));
    let mut gpu = Gpu::new(&rs, [320, 320], &project);
    let cancel = AtomicBool::new(false);
    let render =
        |gpu: &mut Gpu, p: &Project| render_frame(gpu, p, 1., 24, 1, &tiles, &cancel).unwrap().0;
    let inside = render(&mut gpu, &project);
    let Layer::Region(region) = &mut project.layers[0] else {
        panic!()
    };
    region.photo_card = Some(Layout {
        side: Side::Left,
        ..Default::default()
    });
    let mut video = Card::default();
    video.replace(crate::video::VideoClip {
        path: dir.path().join("missing.mkv"),
        duration: 5.,
        ..Default::default()
    });
    region.video_card = Some(Box::new(video));
    let photo = |image: &[u8], x: usize| {
        let index = (160 * 320 + x) * 4;
        image[index + 1] > 180 && image[index] < 70
    };
    assert!(photo(&inside, 160) && !photo(&inside, 70));
    let beside = render(&mut gpu, &project);
    assert!(!photo(&beside, 160) && photo(&beside, 70));
    let path = dir.path().join("photo.omv");
    crate::project::save(&project, &path).unwrap();
    let loaded = crate::project::load(&path).unwrap();
    assert!(render(&mut gpu, &loaded) == beside);
}
