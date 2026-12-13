fn await_snapshot(job: &SnapshotJob, timeout: Duration) -> anyhow::Result<snapshot::Outcome> {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(result) = job.poll() {
            return result;
        }
        assert!(Instant::now() < deadline, "Snapshot job did not complete");
        std::thread::sleep(Duration::from_millis(15));
    }
}

#[test]
#[ignore = "requires GPU and FFmpeg"]
fn movie_export_preserves_existing_destination_on_failure_and_cancel() {
    let folder = tempfile::tempdir().unwrap();
    let out = folder.path().join("ภาพ รန်ကုန်.webm");
    std::fs::write(&out, b"previous export").unwrap();
    let mut project = Project {
        duration: 1.0,
        export: ExportSettings {
            format: Format::WebM,
            ..es_mp4(240, 10)
        },
        ..Default::default()
    };
    project.background.map = false;
    let mut layer = crate::project::Layer::new_overlay(
        crate::app::START.center,
        String::new(),
        1.0,
        "Missing source".into(),
        2.0,
    );
    let crate::project::Layer::Overlay {
        media, start, end, ..
    } = &mut layer
    else {
        unreachable!()
    };
    *start = 0.5;
    *end = 1.0;
    media.video = Some(crate::video::VideoClip {
        path: folder.path().join("missing.mkv"),
        ..Default::default()
    });
    project.layers.push(layer);
    let rs = test_rs();
    let tile_dir = folder.path().join("tiles");
    let cache = TileCache::without_workers(tile_dir.clone());
    let progress = AtomicU32::new(0);
    let cancel = AtomicBool::new(false);
    let error = run(&project, &out, &rs, &cache, &progress, &cancel).unwrap_err();
    assert!(format!("{error:#}").contains("missing.mkv"));
    assert!(progress.load(Ordering::Relaxed) > 0);
    assert_eq!(std::fs::read(&out).unwrap(), b"previous export");
    assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 1);

    project.layers.clear();
    project.background.map = true;
    let cancelling = std::sync::Arc::new(AtomicBool::new(false));
    let target = out.clone();
    let worker_cancel = cancelling.clone();
    let work = std::thread::spawn(move || {
        run(
            &project,
            &target,
            &rs,
            &cache,
            &AtomicU32::new(0),
            &worker_cancel,
        )
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    while std::fs::read_dir(folder.path()).unwrap().count() < 2 {
        assert!(Instant::now() < deadline, "Encoder never started");
        std::thread::sleep(Duration::from_millis(15));
    }
    assert_eq!(std::fs::read(&out).unwrap(), b"previous export");
    cancelling.store(true, Ordering::Relaxed);
    assert!(work.join().unwrap().unwrap_err().is::<Cancelled>());
    assert_eq!(std::fs::read(&out).unwrap(), b"previous export");
    assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 1);
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "requires macOS Vision, GPU, FFmpeg and OMV_PERSON_FIXTURE pointing to the portrait PNG"]
fn video_people_mask_tracks_source_time_in_preview_png_and_movie() {
    let dir = tempfile::tempdir().unwrap();
    let portrait = std::env::var_os("OMV_PERSON_FIXTURE").expect("PNG portrait fixture");
    let portrait = image::open(portrait).unwrap().into_rgba8();
    assert_eq!(portrait.dimensions(), (512, 512));
    let blank = image::RgbaImage::from_pixel(512, 512, image::Rgba([22, 37, 61, 255]));
    for (i, frame) in [&portrait, &portrait, &blank, &blank]
        .into_iter()
        .enumerate()
    {
        frame
            .save(dir.path().join(format!("frame{i}.bmp")))
            .unwrap();
    }
    let source = dir.path().join("ภาพ รန်ကုန်.mkv");
    assert!(
        Command::new(ffmpeg_path())
            .args(["-v", "error", "-framerate", "2", "-protocol_whitelist", "file,pipe,fd", "-i"])
            .arg(dir.path().join("frame%d.bmp"))
            .args([
                "-f",
                "lavfi",
                "-protocol_whitelist", "file,pipe,fd", "-i",
                "sine=frequency=440:duration=2",
                "-vf",
                "settb=1/1000,setpts='if(eq(N,0),0,if(eq(N,1),350,if(eq(N,2),1100,1650)))'",
                "-fps_mode",
                "passthrough",
                "-enc_time_base",
                "1:1000",
                "-c:v",
                "ffv1",
                "-c:a",
                "pcm_s16le"
            ])
            .arg(&source)
            .status()
            .unwrap()
            .success()
    );

    let mut layer = crate::project::Layer::new_overlay(
        crate::app::START.center,
        String::new(),
        1.0,
        "People".into(),
        2.0,
    );
    let crate::project::Layer::Overlay {
        media,
        end,
        opacity,
        ..
    } = &mut layer
    else {
        unreachable!()
    };
    *end = 1.7;
    *opacity = 1.0;
    media.screen = true;
    media.width = 1.0;
    media.height = 1.0;
    media.video = Some(crate::video::VideoClip {
        path: source.clone(),
        duration: 1.7,
        has_audio: true,
        muted: false,
        ..Default::default()
    });
    media.video_people_matte = true;
    let mut project = Project {
        duration: 1.7,
        layers: vec![layer],
        export: ExportSettings {
            format: Format::WebM,
            ..es_mp4(240, 4)
        },
        ..Default::default()
    };
    project.background.map = false;
    project.background.color = [24, 70, 39, 255];
    let time = 0.75;
    let mut preview = crate::video::Cache::default();
    let deadline = Instant::now() + Duration::from_secs(20);
    while preview.prepare(&project, time) {
        assert!(Instant::now() < deadline, "Video people mask timed out");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(preview.error.is_none(), "{:?}", preview.error);
    let (_, frame) = preview
        .frame(&source, time, true, None)
        .expect("Masked preview frame");
    assert!(frame.get_pixel(220, 110)[3] > 225);
    assert!(frame.get_pixel(10, 10)[3] < 10);
    assert!(preview.frame(&source, time, false, None).is_none());

    let rs = test_rs();
    let [width, height] = project.export.size();
    let tile_dir = dir.path().join("tiles");
    let cache = TileCache::without_workers(tile_dir.clone());
    let mut gpu = Gpu::new(&rs, [width, height], &project);
    let cancel = AtomicBool::new(false);
    let screenshot = |gpu: &mut Gpu, time| {
        render_frame(gpu, &project, time, 4, 1, &cache, &cancel)
            .unwrap()
            .0
    };
    let masked = screenshot(&mut gpu, time);
    let blank = screenshot(&mut gpu, 1.25);
    let sample = ((height * 110 / 512 * width + width * 220 / 512) * 4) as usize;
    assert_ne!(masked[sample..sample + 4], blank[sample..sample + 4]);
    assert_eq!(blank[sample..sample + 4], [24, 70, 39, 255]);
    assert_eq!(screenshot(&mut gpu, time), masked);

    let out = dir.path().join("people.png");
    let job = start_snapshot(project.clone(), time, out.clone(), rs.clone(), move || {
        TileCache::without_workers(tile_dir)
    })
    .unwrap();
    assert!(
        !await_snapshot(&job, Duration::from_secs(20))
            .unwrap()
            .incomplete_tiles
    );
    assert!(image::open(out).unwrap().into_rgba8().into_raw() == masked);

    let movie = dir.path().join("people.webm");
    run(&project, &movie, &rs, &cache, &AtomicU32::new(0), &cancel).unwrap();
    let pixels_at = |time| {
        let decoded = crate::video::decode_frame(&movie, time, 256, &cancel).unwrap();
        *decoded.get_pixel(decoded.width() * 220 / 512, decoded.height() * 110 / 512)
    };
    // WebM may offset video PTS slightly to accommodate Opus pre-roll.
    let present = pixels_at(time + 0.08);
    let absent = pixels_at(1.35);
    assert!(
        present[0] > 80 && absent[0].abs_diff(24) < 8 && absent[1].abs_diff(70) < 8,
        "{present:?} {absent:?}"
    );
    assert!(
        Command::new(ffmpeg_path())
            .args(["-v", "error", "-protocol_whitelist", "file,pipe,fd", "-i"])
            .arg(&movie)
            .args(["-map", "0:a:0", "-f", "null", "-"])
            .status()
            .unwrap()
            .success()
    );

    assert_eq!(
        crate::video::presentation_times(&source, 10, None, &cancel).unwrap(),
        [0, 350_000, 1_100_000, 1_650_000]
    );
    assert_eq!(
        crate::video::presentation_times(&source, 3, Some([200_000, 1_200_000]), &cancel)
            .unwrap(),
        [200_000, 350_000, 1_100_000]
    );
    let progress = AtomicU32::new(0);
    let (sequence, _) =
        crate::person_matte::sequence::prepare(&source, Some([0.2, 1.67]), &cancel, &progress).unwrap();
    assert_eq!(progress.load(Ordering::Relaxed), 100);
    let crate::project::Layer::Overlay { media, .. } = &mut project.layers[0] else {
        unreachable!()
    };
    media.prepared_people_matte = Some(sequence);
    let bundle = dir.path().join("bundle/กรุงเทพฯ.omv.json");
    crate::assets::bundle(&project, &bundle).unwrap();
    std::fs::rename(dir.path().join("bundle"), dir.path().join("moved")).unwrap();
    std::fs::remove_file(source).unwrap();
    let mut moved = crate::project::load(&dir.path().join("moved/กรุงเทพฯ.omv.json")).unwrap();
    moved.export = project.export;
    let crate::project::Layer::Overlay { media, .. } = &moved.layers[0] else {
        unreachable!()
    };
    let prepared = media.prepared_people_matte.as_deref().unwrap();
    let path = &media.video.as_ref().unwrap().path;
    let mut portable = crate::video::Cache::default();
    for (at, visible) in [
        (1.67, false),
        (1.25, false),
        (1.099_9, true),
        (1.1, false),
        (0.75, true),
    ] {
        portable.ensure(&moved, at, &cancel).unwrap();
        let (_, frame) = portable.frame(path, at, true, Some(prepared)).unwrap();
        assert_eq!(frame.get_pixel(220, 110)[3] > 210, visible, "{at}");
    }
    let mut gpu = Gpu::new(&rs, [width, height], &moved);
    let (pixels, _) = render_frame(&mut gpu, &moved, time, 4, 1, &cache, &cancel).unwrap();
    assert_ne!(pixels[sample..sample + 4], blank[sample..sample + 4]);
}

#[test]
#[ignore = "requires a GPU adapter"]
fn worker_snapshot_matches_the_frozen_export_frame_and_replaces_atomically() {
    let folder = tempfile::tempdir().unwrap();
    let mut project = Project {
        export: es_mp4(240, 20),
        layers: vec![crate::project::Layer::new_title(
            "Bangkok".into(),
            [0.5, 0.5],
            0.25,
        )],
        ..Default::default()
    };
    project.background.map = false;
    project.background.color = [43, 72, 91, 255];
    let output = folder.path().join("ဘန်ကောက်.png");
    std::fs::write(&output, b"existing image").unwrap();
    let time = 1.5;
    let renderer = test_rs();
    let size = project.export.size();
    let tile_dir = folder.path().join("tiles");
    let reference_cache = TileCache::without_workers(tile_dir.clone());
    let mut reference_gpu = Gpu::new(&renderer, size, &project);
    let (expected, loaded) = render_frame(
        &mut reference_gpu,
        &project,
        time,
        20,
        1,
        &reference_cache,
        &AtomicBool::new(false),
    )
    .unwrap();
    assert!(loaded);

    let job = start_snapshot(project.clone(), time, output.clone(), renderer, move || {
        TileCache::without_workers(tile_dir)
    })
    .unwrap();
    // The editable state may change while the snapshot renders.
    project.background.color = [193, 71, 46, 255];
    project.layers.clear();
    let result = await_snapshot(&job, Duration::from_secs(8)).unwrap();
    assert_eq!(result.path, output);
    assert!(!result.incomplete_tiles);
    let png = image::open(&result.path).unwrap().into_rgba8();
    assert_eq!([png.width(), png.height()], size);
    assert!(
        png.into_raw() == expected,
        "The saved PNG should match the captured frame"
    );
    assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 1);
}

#[test]
#[ignore = "requires a GPU adapter"]
fn cancelling_a_worker_snapshot_preserves_the_previous_file() {
    let folder = tempfile::tempdir().unwrap();
    let existing = folder.path().join("snapshot.png");
    std::fs::write(&existing, b"keep this file").unwrap();
    let renderer = test_rs();
    let project = Project {
        export: es_mp4(240, 20),
        ..Default::default()
    };
    let cache_dir = folder.path().join("tiles");
    let (entered, ready) = std::sync::mpsc::channel();
    let job = start_snapshot(project, 1., existing.clone(), renderer, move || {
        let cache = TileCache::without_workers(cache_dir);
        entered.send(()).unwrap();
        cache
    })
    .unwrap();
    ready.recv_timeout(Duration::from_secs(3)).unwrap();
    // No workers serve tiles, so the job remains active until cancelled or timed out.
    std::thread::sleep(Duration::from_millis(330));
    assert!(job.poll().is_none());
    job.cancel();
    let error = await_snapshot(&job, Duration::from_secs(3)).unwrap_err();
    assert!(error.is::<Cancelled>(), "{error:#}");
    assert_eq!(std::fs::read(existing).unwrap(), b"keep this file");
    assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 1);
}

#[test]
#[ignore = "requires a GPU adapter"]
fn snapshot_warns_when_required_tiles_fail() {
    let folder = tempfile::tempdir().unwrap();
    let out = folder.path().join("fallback.png");
    let tile_dir = folder.path().join("tiles");
    let project = Project {
        export: es_mp4(240, 20),
        ..Default::default()
    };
    let time = 1.;
    let renderer = test_rs();
    let tiles = TileCache::without_workers(tile_dir.clone());
    let mut gpu = Gpu::new(&renderer, project.export.size(), &project);
    let wanted = gpu.probe(|painter, rect, textures| {
        scene::paint(painter, rect, &project, time, None, &tiles, textures)
    });
    assert!(!wanted.is_empty(), "fixture must request tiles");
    let job = start_snapshot(project, time, out.clone(), renderer, move || {
        let cache = TileCache::without_workers(tile_dir);
        for key in wanted {
            cache.insert_failed(key);
        }
        cache
    })
    .unwrap();
    let result = await_snapshot(&job, Duration::from_secs(5)).unwrap();
    assert!(result.incomplete_tiles);
    assert!(image::open(out).is_ok());
}

#[test]
#[ignore = "requires a GPU adapter"]
fn saved_people_matte_updates_preview_and_png_without_regenerating() {
    use base64::Engine as _;
    let dir = tempfile::tempdir().unwrap();
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(16, 16, image::Rgba([210, 60, 90, 255]))
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let source = base64::engine::general_purpose::STANDARD.encode(png.into_inner());
    let mut layer = crate::project::Layer::new_overlay(
        crate::app::START.center,
        source,
        1.0,
        "People".into(),
        3.0,
    );
    let crate::project::Layer::Overlay { media, opacity, .. } = &mut layer else {
        unreachable!()
    };
    media.screen = true;
    *opacity = 1.0;
    let mut project = Project {
        export: es_mp4(720, 24),
        layers: vec![layer],
        ..Default::default()
    };
    project.background.map = false;
    project.background.color = [23, 53, 93, 255];
    let rs = test_rs();
    let [width, height] = project.export.size();
    let tile_dir = dir.path().join("tiles");
    let cache = TileCache::without_workers(tile_dir.clone());
    let mut gpu = Gpu::new(&rs, [width, height], &project);
    let render = |gpu: &mut Gpu, project: &Project| {
        gpu.render(|painter, rect, textures| {
            scene::paint(painter, rect, project, 1.0, None, &cache, textures);
        })
        .unwrap()
    };
    let original = render(&mut gpu, &project);
    let matte =
        image::GrayImage::from_fn(16, 16, |x, _| image::Luma([if x < 8 { 255 } else { 0 }]));
    let crate::project::Layer::Overlay { media, .. } = &mut project.layers[0] else {
        unreachable!()
    };
    media.person_matte = Some(crate::person_matte::encode(&matte).unwrap());
    let file = dir.path().join("ภาพ รန်ကုန်.omv.json");
    crate::project::save(&project, &file).unwrap();
    let reopened = crate::project::load(&file).unwrap();
    assert_eq!(reopened.export.size(), [width, height]);
    let masked = render(&mut gpu, &reopened);
    let left = ((height / 2 * width + width * 3 / 8) * 4) as usize;
    let right = ((height / 2 * width + width * 5 / 8) * 4) as usize;
    assert_eq!(original[left..left + 4], masked[left..left + 4]);
    assert!(masked[left] > 190 && original[right] > 190);
    assert!(masked[right] < 40 && masked[right + 2] > 75);
    let out = dir.path().join("people.png");
    let job = start_snapshot(reopened, 1.0, out.clone(), rs, move || {
        TileCache::without_workers(tile_dir)
    })
    .unwrap();
    assert!(
        !await_snapshot(&job, Duration::from_secs(6))
            .unwrap()
            .incomplete_tiles
    );
    let snapshot = image::open(out).unwrap().into_rgba8().into_raw();
    assert_eq!(snapshot[left..left + 4], masked[left..left + 4]);
    assert_eq!(snapshot[right..right + 4], masked[right..right + 4]);
    let stride = width as usize * 4;
    let x = width as usize / 4 * 4;
    let y = height as usize / 4;
    for row in y..3 * y {
        let start = row * stride + x;
        assert!(
            snapshot[start..start + 2 * x]
                .iter()
                .zip(&masked[start..start + 2 * x])
                .all(|(&a, &b)| a.abs_diff(b) <= 2),
            "Overlay and surrounding background differ on row {row}"
        );
    }
}

#[test]
#[ignore = "requires a GPU adapter"]
fn shared_media_cache_reuses_multiple_processed_overlays_and_matches_snapshot() {
    use base64::Engine as _;
    let dir = tempfile::tempdir().unwrap();
    let mut project = Project {
        export: es_mp4(240, 20),
        ..Default::default()
    };
    project.background.map = false;
    let colors = [
        [215, 51, 69],
        [33, 140, 204],
        [148, 174, 66],
        [136, 64, 205],
        [225, 141, 67],
        [57, 171, 137],
        [218, 90, 145],
        [102, 120, 178],
    ];
    let positions = colors
        .iter()
        .enumerate()
        .map(|(index, _)| {
            [
                0.125 + (index % 4) as f32 * 0.25,
                0.3 + (index / 4) as f32 * 0.4,
            ]
        })
        .collect::<Vec<_>>();
    for (index, (&[r, g, b], &pos)) in colors.iter().zip(&positions).enumerate() {
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(8, 8, image::Rgba([r, g, b, 255]))
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        let encoded = base64::engine::general_purpose::STANDARD.encode(png.into_inner());
        let mut layer = crate::project::Layer::new_overlay(
            crate::app::START.center,
            encoded,
            1.0,
            format!("Overlay {index}"),
            3.0,
        );
        let crate::project::Layer::Overlay { media, opacity, .. } = &mut layer else {
            unreachable!()
        };
        media.screen = true;
        media.pos = pos;
        media.width = 0.13;
        media.height = 0.18;
        if index > 0 {
            media.crop[0] = 0.125;
        }
        *opacity = 1.0;
        project.layers.push(layer);
    }
    let rs = test_rs();
    let tile_dir = dir.path().join("tiles");
    let cache = TileCache::without_workers(tile_dir.clone());
    let size = project.export.size();
    let mut gpu = Gpu::new(&rs, size, &project);
    let mut paint = |painter: &Painter, rect: Rect, textures: &mut TileTextures| {
        scene::paint(painter, rect, &project, 1.0, None, &cache, textures);
    };
    let pixels = gpu.render(&mut paint).unwrap();
    assert!(gpu.render(&mut paint).unwrap() == pixels);
    for (pos, color) in positions.into_iter().zip(colors) {
        let x = (pos[0] * size[0] as f32) as u32;
        let y = (pos[1] * size[1] as f32) as u32;
        let offset = ((y * size[0] + x) * 4) as usize;
        assert!(
            pixels[offset..offset + 3]
                .iter()
                .zip(color)
                .all(|(&actual, expected)| actual.abs_diff(expected) < 4)
        );
    }
    let out = dir.path().join("overlay-cache.png");
    let job = start_snapshot(project, 1.0, out.clone(), rs, move || {
        TileCache::without_workers(tile_dir)
    })
    .unwrap();
    assert!(
        !await_snapshot(&job, Duration::from_secs(6))
            .unwrap()
            .incomplete_tiles
    );
    assert!(image::open(out).unwrap().into_rgba8().into_raw() == pixels);
}

#[test]
#[ignore = "requires a GPU adapter"]
fn cache_only_map_renders_cached_tiles_in_preview_and_png_export() {
    assert_cached_map_preview_and_snapshot(false, false);
}

#[test]
#[ignore = "requires a GPU adapter"]
fn cache_only_map_projects_ancestor_imagery_in_flat_and_globe_views() {
    for globe in [false, true] {
        assert_cached_map_preview_and_snapshot(globe, true);
    }
}

fn assert_cached_map_preview_and_snapshot(globe: bool, fallback: bool) {
    let folder = tempfile::tempdir().unwrap();
    let tile_dir = folder.path().join("tiles");
    let mut project = Project {
        export: es_mp4(240, 20),
        globe,
        labels: false,
        style: crate::project::MapStyle::Satellite,
        ..Default::default()
    };
    project.stops.push(crate::project::CameraStop {
        t: 0.,
        hold: 0.,
        cam: crate::app::START,
        ease: crate::project::Ease::Linear,
        style: None,
        labels: None,
        dim: 0.,
        transition: Default::default(),
        zoom_delay: 0.,
        zoom_dur: None, camera_phase: None,
    });
    let renderer = test_rs();
    let mut gpu = Gpu::new(&renderer, project.export.size(), &project);
    let fixture = TileCache::without_workers(tile_dir.clone());
    let keys = gpu.probe(|painter, rect, textures| {
        scene::paint(painter, rect, &project, 1., None, &fixture, textures)
    });
    assert!(!keys.is_empty());
    let green = image::Rgb([15, 135, 75]);
    if fallback {
        assert!(
            keys.iter()
                .all(|key| key.url == keys[0].url && key.id.z > 0)
        );
        let root = crate::geo::TileId { z: 0, x: 0, y: 0 };
        let path = crate::tiles::disk_path(&tile_dir, keys[0].url, root);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let center = crate::geo::to_world(crate::app::START.center);
        image::RgbImage::from_fn(256, 256, |x, y| {
            let dx = (f64::from(x) / 256. - center[0]).abs();
            let dy = (f64::from(y) / 256. - center[1]).abs();
            if dx < 0.06 && dy < 0.04 {
                green
            } else {
                image::Rgb([199, 54, 89])
            }
        })
        .save(path)
        .unwrap();
    } else {
        for key in &keys {
            let path = crate::tiles::disk_path(&tile_dir, key.url, key.id);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            image::RgbImage::from_pixel(16, 16, green)
                .save(path)
                .unwrap();
        }
    }
    let cache = TileCache::with_mode(
        tile_dir.clone(),
        Box::new(|| {}),
        crate::tiles::Mode::CacheOnly,
    );
    assert!(cache.wait(&keys, Duration::from_secs(4)));
    assert_eq!(cache.has_incomplete(&keys), fallback);
    let pixels = gpu
        .render(|painter, rect, textures| {
            scene::paint(painter, rect, &project, 1., None, &cache, textures);
        })
        .unwrap();
    assert!(
        pixels
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|pixel| pixel[1] > 115 && pixel[0] < 35)
            .count()
            > 1_000
    );
    let [width, height] = project.export.size();
    let center = ((height / 2 * width + width / 2) * 4) as usize;
    assert!(pixels[center + 1] > 115 && pixels[center] < 35);
    let path = folder.path().join("cache-only.png");
    let job = start_snapshot(project, 1., path.clone(), renderer, move || {
        TileCache::with_mode(tile_dir, Box::new(|| {}), crate::tiles::Mode::CacheOnly)
    })
    .unwrap();
    let outcome = await_snapshot(&job, Duration::from_secs(6)).unwrap();
    assert_eq!(outcome.incomplete_tiles, fallback);
    let encoded = image::open(path).unwrap().into_rgba8().into_raw();
    assert!(encoded == pixels);
}

#[test]
#[ignore = "requires a GPU adapter"]
fn cold_offline_satellite_snapshot_matches_preview() {
    let folder = tempfile::tempdir().unwrap();
    let project = Project {
        style: crate::project::MapStyle::Satellite,
        labels: true,
        export: es_mp4(360, 20),
        stops: vec![crate::project::CameraStop {
            t: 0., hold: 0., cam: crate::app::START, ease: crate::project::Ease::Linear,
            style: None, labels: None, dim: 0., transition: Default::default(),
            zoom_delay: 0., zoom_dur: None, camera_phase: None,
        }],
        ..Default::default()
    };
    let renderer = test_rs();
    let mut gpu = Gpu::new(&renderer, project.export.size(), &project);
    let cache = TileCache::without_workers(folder.path().into());
    cache.set_mode(crate::tiles::Mode::Auto);
    let keys = gpu.probe(|painter, rect, textures| {
        scene::paint(painter, rect, &project, 0., None, &cache, textures)
    });
    for key in keys {
        if key.url.starts_with("bundled:") {
            cache.insert_ready(key, std::sync::Arc::new(crate::regional_atlas::render(key).unwrap()));
        } else {
            assert_eq!(key.url, project.style.url());
            cache.insert_failed(key);
        }
    }
    let pixels = gpu.render(|painter, rect, textures| {
        scene::paint(painter, rect, &project, 0., None, &cache, textures);
    }).unwrap();
    let colours: std::collections::HashSet<_> = pixels.chunks_exact(4).collect();
    assert!(colours.len() > 2000, "expected real satellite imagery");
    let path = folder.path().join("offline.png");
    let job = start_snapshot(project, 0., path.clone(), renderer, move || cache).unwrap();
    await_snapshot(&job, Duration::from_secs(10)).unwrap();
    assert!(image::open(path).unwrap().into_rgba8().into_raw() == pixels);
}
