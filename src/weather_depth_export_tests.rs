#[test]
#[ignore = "requires GPU"]
fn weather_respects_morphed_map_depth_and_spherical_relief() {
    use crate::{
        geo::{View, to_world},
        project::Camera,
        weather::Frame,
        weather_gpu::{self, Atlas, Vertex, WeatherMesh},
    };
    let p = Project::default();
    let rs = test_rs();
    let size = [1000, 580];
    let mut gpu = Gpu::new(&rs, size, &p);
    for (zoom, relief) in [(4.18, false), (4.35, false), (3.5, false), (3.5, true)] {
        let camera = Camera {
            center: [0., 0.],
            zoom,
            pitch: 0.,
            bearing: 0.,
        };
        let view = View::new(&camera, [960., 540.], true);
        let spherical = view.is_spherical_globe();
        assert_eq!(spherical, zoom == 3.5);
        let (_, cap) = view.globe_cap();
        let points = [
            ([-8., 2.], -0.001, egui::Color32::GREEN),
            ([8., 2.], if spherical { -0.001 } else { 0.001 }, egui::Color32::RED),
            ([cap.to_degrees() + 8., 0.], 0.001, egui::Color32::BLUE),
        ];
        let rect = Rect::from_min_size(egui::pos2(13., 19.), egui::vec2(960., 540.));
        let samples = points.map(|(world, dz, color)| {
            let mut clip = view.globe_contour_clip(to_world(world));
            let pos = Pos2::from(view.clip_to_screen(clip).unwrap()) + rect.min.to_vec2();
            clip.z += dz * clip.w;
            (pos, clip, color)
        });
        let samples = if spherical { &samples[..2] } else { &samples[..] };
        let mut depth = weather_gpu::SceneDepth::default();
        if relief {
            let (_, clip, _) = samples[1];
            let vertices = [[-0.06, -0.06], [0.06, -0.06], [0.06, 0.06], [-0.06, 0.06]]
                .map(|[x, y]| {
                    (clip + glam::DVec4::new(x, y, -0.001, 0.) * clip.w)
                        .as_vec4()
                        .to_array()
                })
                .to_vec();
            depth.set_painted_map(Some((view.clone(), openmapvideo_model3d::model_surface::Occluder {
                vertices,
                indices: vec![0, 1, 2, 0, 2, 3],
            })));
        }
        let pixels = gpu
            .render(|painter, _, tex| {
                painter.rect_filled(rect, 0., egui::Color32::BLACK);
                let globe = std::cell::OnceCell::new();
                let frame = Frame {
                    painter,
                    view: &view,
                    rect,
                    clock: [0., 1.],
                    time: 0.,
                    sun: Default::default(),
                    format: tex.model_format,
                    globe: &globe,
                    depth: &depth,
                };
                if let Some(format) = weather_gpu::format(&frame) {
                    for &(at, clip, tint) in samples {
                        let vertices = [[-12., -12.], [12., -12.], [12., 12.], [-12., 12.]]
                            .map(|offset| {
                                Vertex::billboard(
                                    &view,
                                    rect,
                                    at + egui::Vec2::from(offset),
                                    clip,
                                    Pos2::ZERO,
                                    tint,
                                )
                            })
                            .to_vec();
                        weather_gpu::paint(
                            &frame,
                            format,
                            Atlas::Solid,
                            weather_gpu::white(),
                            WeatherMesh {
                                vertices,
                                indices: vec![0, 1, 2, 0, 2, 3],
                            },
                        )
                        .unwrap();
                    }
                }
            })
            .unwrap();
        for (i, &(at, _, color)) in samples.iter().enumerate() {
            let offset = (at.y as usize * size[0] as usize + at.x as usize) * 4;
            let expected = if i == 1 && (!spherical || relief) { egui::Color32::BLACK } else { color };
            assert_eq!(
                &pixels[offset..offset + 4],
                &expected.to_array(),
                "sample {i} at zoom {zoom}, relief {relief}"
            );
        }
    }
}

#[test]
#[ignore = "requires GPU and FFmpeg"]
fn raised_weather_crosses_the_morphed_horizon_in_preview_and_export() {
    use crate::{
        clouds::Clouds,
        fire::Fire,
        geo::{View, to_world},
        lightning::Lightning,
        project::{Camera, CameraStop, Ease, Layer, Region},
        rain::Rain,
        tornado::{Mode, Tornado},
    };
    let camera = Camera {
        center: [170., 0.],
        zoom: 4.35,
        pitch: 0.,
        bearing: 0.,
    };
    let mut p = Project {
        duration: 1.,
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
            ..es_mp4(1080, 24)
        },
        ..Default::default()
    };
    let size = p.export.size();
    let view = View::new(&camera, size.map(|n| n as f32), true);
    let (center, cap) = view.globe_cap();
    let limb = center[0] + cap.to_degrees();
    let area = |name: &str, lat: f64| {
        let west = limb + 1.1;
        let east = limb + 2.6;
        let mut region = Region::new(
            name.into(),
            vec![
                [west, lat - 1.7],
                [east, lat - 1.7],
                [east, lat + 1.7],
                [west, lat + 1.7],
            ],
        );
        region.end = 1.;
        assert!(
            region
                .points
                .iter()
                .all(|&ll| view.project(to_world(ll)).is_none())
        );
        region
    };
    let mut rain = area("Rain", 16.);
    rain.rain = Some(Box::new(Rain {
        seed: 323,
        height: 100_000.,
        intensity: 1.,
        length: 0.6,
        width: 8.,
        slant: 0.,
        depth: 0.,
        color: [40, 245, 255],
        softness: 0.,
        opacity: 1.,
        haze: 0.,
        fade_in: 0.,
        fade_out: 0.,
        ..Default::default()
    }));
    let mut lightning = area("Lightning", 8.);
    let strike = Lightning {
        seed: 218,
        height: 100_000.,
        width: 8.,
        brightness: 2.,
        color: [255, 245, 40],
        double: false,
        flash: 0.,
        fade_in: 0.,
        fade_out: 0.,
        ..Default::default()
    };
    let tick = (strike.test_time(0., [0., 1.], 0.).unwrap() * 24.).ceil() as usize;
    lightning.lightning = Some(Box::new(strike));
    let mut fire = area("Fire", 0.);
    fire.fire = Some(Box::new(Fire {
        seed: 23,
        height: 100_000.,
        clusters: 26,
        core: [255, 113, 50],
        wind: 0.,
        opacity: 1.,
        fade_in: 0.,
        fade_out: 0.,
        ..Default::default()
    }));
    let mut tornado = area("Tornado", -8.);
    tornado.tornado = Some(Box::new(Tornado {
        mode: Mode::Funnel,
        height: 150_000.,
        radius: 60_000.,
        density: 1.,
        intensity: 1.,
        color: [62, 150, 255],
        dust: [62, 150, 255],
        opacity: 1.,
        fade_in: 0.,
        fade_out: 0.,
        ..Default::default()
    }));
    let mut cloud = area("Clouds", -16.);
    cloud.clouds = Some(Box::new(Clouds {
        altitude: 100_000.,
        size: 140_000.,
        seed: 124,
        count: 26,
        color: [247, 100, 249],
        speed: 0.,
        density: 1.,
        shadow: 0.,
        softness: 0.,
        opacity: 1.,
        fade_in: 0.,
        fade_out: 0.,
        ..Default::default()
    }));
    for region in [rain, lightning, fire, tornado, cloud] {
        p.insert_layer(p.layers.len(), Layer::Region(region), Default::default());
    }
    let dir = tempfile::tempdir().unwrap();
    let tiles = TileCache::without_workers(dir.path().join("tiles"));
    let gray = Arc::new(egui::ColorImage::filled(
        [2, 2],
        egui::Color32::from_gray(42),
    ));
    for id in view.visible_tiles(p.style.max_zoom()) {
        tiles.insert_ready(
            crate::tiles::TileKey {
                url: p.style.url(),
                id,
            },
            gray.clone(),
        );
    }
    let rs = test_rs();
    let cancel = AtomicBool::new(false);
    let mut gpu = Gpu::new(&rs, size, &p);
    let mut render = |p: &Project| {
        render_frame(&mut gpu, p, tick as f32 / 24., 24, 1, &tiles, &cancel)
            .unwrap()
            .0
    };
    let frame = render(&p);
    if let Some(path) = std::env::var_os("OMV_MORPHED_WEATHER_FIXTURE") {
        image::save_buffer(path, &frame, size[0], size[1], image::ColorType::Rgba8).unwrap();
    }
    let mut witnesses = Vec::new();
    for i in 0..p.layers.len() {
        let mut hidden = p.clone();
        hidden.meta_mut(i).hidden = true;
        let without = render(&hidden);
        let changed: Vec<_> = frame
            .as_chunks::<4>()
            .0
            .iter()
            .zip(without.as_chunks::<4>().0)
            .enumerate()
            .filter(|(_, (a, b))| a[..3].iter().zip(&b[..3]).any(|(a, b)| a.abs_diff(*b) > 55))
            .map(|(i, _)| i)
            .collect();
        assert!(
            changed.len() >= 12,
            "weather layer {i} has only {} visible pixels",
            changed.len()
        );
        witnesses.push(changed);
    }
    let mut far = p.clone();
    for layer in &mut far.layers {
        if let Layer::Region(region) = layer {
            for point in &mut region.points {
                point[0] += 28.;
            }
        }
    }
    let mut empty = p.clone();
    for i in 0..empty.layers.len() {
        empty.meta_mut(i).hidden = true;
    }
    let background = render(&empty);
    assert!(
        render(&far) == background,
        "effects on the far side stay hidden"
    );
    let output = dir.path().join("morphed-weather.webm");
    run(&p, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let encoded = decoded_rgba(&output);
    assert_eq!(encoded.len(), 24 * frame.len());
    let pixels = encoded[tick * frame.len()..(tick + 1) * frame.len()]
        .as_chunks::<4>()
        .0;
    let bg = background.as_chunks::<4>().0;
    for (layer, points) in witnesses.iter().enumerate() {
        let shape = points
            .iter()
            .filter(|&&i| {
                pixels[i][..3]
                    .iter()
                    .zip(&bg[i][..3])
                    .any(|(a, b)| a.abs_diff(*b) > 27)
            })
            .count();
        assert!(
            shape * 2 > points.len(),
            "decoded weather layer {layer}: {shape}/{} pixels",
            points.len()
        );
    }
}
