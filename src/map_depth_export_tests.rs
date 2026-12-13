#[test]
#[ignore = "requires GPU and FFmpeg"]
fn morphed_map_tiles_reach_the_visible_cap_in_export() {
    use crate::{
        geo::{View, to_world},
        project::{Camera, CameraStop, Ease},
        tiles::TileKey,
    };
    let camera = Camera {
        center: [170., 0.],
        zoom: 4.35,
        pitch: 0.,
        bearing: 0.,
    };
    let p = Project {
        duration: 0.4,
        globe: true,
        labels: false,
        stops: vec![CameraStop {
            cam: camera,
            t: 0.,
            hold: 0.,
            ease: Ease::Linear,
            style: None,
            labels: None,
            dim: 0.,
            transition: Default::default(),
            zoom_delay: 0.,
            zoom_dur: None, camera_phase: None,
        }],
        export: ExportSettings {
            format: Format::WebM,
            ..es_mp4(1080, 10)
        },
        ..Default::default()
    };
    let size = p.export.size();
    let view = View::new(&camera, size.map(|n| n as f32), true);
    let dir = tempfile::tempdir().unwrap();
    let tiles = TileCache::without_workers(dir.path().join("tiles"));
    let ids = view.visible_tiles(p.style.max_zoom());
    let pixels = (0..32 * 32)
        .map(|i| egui::Color32::from_rgb(35 + (i % 32) as u8 * 5, 186, 53))
        .collect();
    let image = Arc::new(egui::ColorImage::new([32, 32], pixels));
    for &id in &ids {
        tiles.insert_ready(
            TileKey {
                url: p.style.url(),
                id,
            },
            image.clone(),
        );
    }
    let (center, angle) = view.globe_cap();
    let check = |pixels: &[u8], encoded: bool| {
        // YUV 4:2:0 shares chroma across neighboring pixels at this hard edge.
        let offsets = if encoded { [-1.5, 1.7] } else { [-0.6, 0.8] };
        for lat in [-1.5, 0.2, 1.5] {
            for offset in offsets {
                let world = to_world([center[0] + angle.to_degrees() + offset, lat]);
                let at = view.clip_to_screen(view.globe_contour_clip(world)).unwrap();
                assert!(at[0] < size[0] as f32 && at[1] < size[1] as f32);
                let index = (at[1] as usize * size[0] as usize + at[0] as usize) * 4;
                let [r, g, b, _]: [u8; 4] = pixels[index..index + 4].try_into().unwrap();
                if offset < 0. {
                    assert!(g > 140 && b < 90, "tile colour at {at:?}: {r}, {g}, {b}");
                    let uv = ids
                        .iter()
                        .find_map(|tile| {
                            let n = f64::from(1_u32 << tile.z);
                            let u = world[0].rem_euclid(1.) * n - f64::from(tile.x);
                            let v = world[1] * n - f64::from(tile.y);
                            ((0. ..1.).contains(&u) && (0. ..1.).contains(&v)).then_some(u)
                        })
                        .unwrap();
                    let expected = 35. + 5. * (uv * 32. - 0.5).clamp(0., 31.);
                    let tolerance = if encoded { 18. } else { 10. };
                    assert!(
                        (f64::from(r) - expected).abs() < tolerance,
                        "wrapped tile UV"
                    );
                } else {
                    // past the cap is the space colour (light or dark), never the green, low-blue tile
                    assert!(b > 120, "tile leaks past the cap at {at:?}: {r}, {g}, {b}");
                }
            }
        }
    };
    let rs = test_rs();
    let cancel = AtomicBool::new(false);
    let mut gpu = Gpu::new(&rs, size, &p);
    let frame = render_frame(&mut gpu, &p, 0.1, 10, 1, &tiles, &cancel)
        .unwrap()
        .0;
    check(&frame, false);
    if let Some(path) = std::env::var_os("OMV_MORPHED_MAP_FIXTURE") {
        image::save_buffer(path, &frame, size[0], size[1], image::ColorType::Rgba8).unwrap();
    }
    let output = dir.path().join("morphed-map.webm");
    run(&p, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let decoded = decoded_rgba(&output);
    let len = frame.len();
    assert_eq!(decoded.len(), len * 4);
    check(&decoded[len..2 * len], true);
}
