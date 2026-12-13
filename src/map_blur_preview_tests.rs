use crate::{
    anim::camera_at,
    geo::View,
    project::{Camera, CameraStop, Ease, MotionBlur},
};

#[test]
#[ignore = "requires GPU"]
fn playback_blurs_the_moving_map_and_leaves_the_pin_sharp() {
    let first = Camera {
        center: [96.05, 16.77],
        zoom: 11.,
        bearing: 0.,
        pitch: 0.,
    };
    let stop = |t, cam| CameraStop {
        t,
        cam,
        hold: 0.,
        ease: Ease::Linear,
        style: None,
        labels: None,
        dim: 0.,
        transition: Default::default(),
        zoom_delay: 0.,
        zoom_dur: None, camera_phase: None,
    };
    let mut p = Project {
        motion_blur: MotionBlur::Strong,
        globe: false,
        labels: false,
        stops: vec![
            stop(0., first),
            stop(
                1.,
                Camera {
                    center: [97.65, 16.77],
                    ..first
                },
            ),
        ],
        ..Default::default()
    };
    let time = 0.5;
    let size = [640, 360];
    let camera = camera_at(&p.stops, time, first);
    let mut pin =
        crate::project::Layer::new_marker(camera.center, String::new(), [25, 238, 51, 255], 0.);
    if let crate::project::Layer::Marker { size, border, .. } = &mut pin {
        *size = 96.;
        *border = 0.;
    }
    p.layers.push(pin);
    let cache = TileCache::without_workers(std::env::temp_dir());
    let side = 256;
    let mut tile = ColorImage::filled([side, side], Color32::BLACK);
    for y in 0..side {
        for x in 0..side {
            if x % 32 >= 16 {
                tile.pixels[y * side + x] = Color32::WHITE;
            }
        }
    }
    let tile = Arc::new(tile);
    let mut all_times = blur_times(time, p.export.output_fps(), 16);
    all_times.extend(blur_times(time, p.export.output_fps(), 5));
    all_times.extend([time, 1.5]);
    for t in all_times {
        let view = View::new(
            &camera_at(&p.stops, t, first),
            size.map(|n| n as f32),
            false,
        );
        for id in view.visible_tiles(p.style.max_zoom()) {
            cache.insert_ready(
                TileKey {
                    url: p.style.url(),
                    id,
                },
                tile.clone(),
            );
        }
    }
    let mut g = Gpu::new(&test_rs(), size, &p);
    let sharp = g
        .render(|painter, rect, tex| {
            scene::paint(painter, rect, &p, time, Some(camera), &cache, tex);
        })
        .unwrap();
    let blurred = g
        .render(|painter, rect, tex| {
            let needed = scene::paint_playback(painter, rect, &p, time, camera, &cache, tex);
            assert!(!needed.is_empty());
            assert!(!cache.has_incomplete(&needed));
        })
        .unwrap();
    let (exported, complete) = render_frame(
        &mut g,
        &p,
        time,
        p.export.output_fps(),
        p.motion_blur.samples(),
        &cache,
        &AtomicBool::new(false),
    )
    .unwrap();
    assert!(complete);
    let grey = |pixel: &[u8]| (20..235).contains(&pixel[0]) && pixel[0] == pixel[1];
    let strip = 24 * size[0] as usize * 4;
    let halfway = |image: &[u8]| {
        image[..strip]
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|pixel| grey(*pixel))
            .count()
    };
    let (preview_edge, export_edge, sharp_edge) =
        (halfway(&blurred), halfway(&exported), halfway(&sharp));
    assert!(
        preview_edge > sharp_edge + 2500 && export_edge > sharp_edge + 2500,
        "map edge coverage: preview {preview_edge}, export {export_edge}, sharp {sharp_edge}",
    );
    let mut solid_pin = 0;
    for (i, px) in sharp.as_chunks::<4>().0.iter().enumerate() {
        if px[1] >= 230 && px[0] < 50 && px[2] < 70 {
            solid_pin += 1;
            assert_eq!(&blurred[i * 4..i * 4 + 4], px);
            assert_eq!(&exported[i * 4..i * 4 + 4], px);
        }
    }
    assert!(solid_pin > 12, "Only {solid_pin} opaque pin pixels");
    let still = p.stops[1].cam;
    let still_sharp = g
        .render(|pt, r, tex| {
            scene::paint(pt, r, &p, 1.5, Some(still), &cache, tex);
        })
        .unwrap();
    let still_preview = g
        .render(|pt, r, tex| {
            scene::paint_playback(pt, r, &p, 1.5, still, &cache, tex);
        })
        .unwrap();
    assert_eq!(still_preview, still_sharp);
}
