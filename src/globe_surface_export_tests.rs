#[test]
#[ignore = "requires GPU and FFmpeg"]
fn globe_surfaces_keep_source_colors_at_the_horizon_in_webm() {
    use crate::geo::{View, to_world};
    use crate::project::{Camera, CameraStop, Ease, Layer, OverlayAnim, Region};
    use crate::water::ocean::Ocean;

    let fixtures = tempfile::tempdir().unwrap();
    let source = fixtures.path().join("color-chart.mkv");
    assert!(Command::new(ffmpeg_path())
        .args(["-v", "error", "-f", "lavfi", "-protocol_whitelist", "file,pipe,fd", "-i",
            "color=red:s=160x120:r=10:d=2,drawbox=x=60:y=0:w=39:h=120:color=yellow:t=fill,drawbox=x=99:y=0:w=61:h=120:color=lime:t=fill",
            "-c:v","ffv1"])
        .arg(&source).status().unwrap().success());

    let camera = Camera {
        center: [0., 0.],
        zoom: 4.,
        pitch: 0.,
        bearing: 0.,
    };
    let mut video = Layer::new_overlay(
        [66., 16.],
        String::new(),
        0.75,
        "Footage at the horizon".into(),
        4400.,
    );
    if let Layer::Overlay {
        media,
        opacity,
        anim,
        end,
        ..
    } = &mut video
    {
        *opacity = 1.;
        *anim = OverlayAnim::Fade;
        *end = 2.;
        media.video = Some(crate::video::VideoClip {
            path: source,
            duration: 2.,
            ..Default::default()
        });
        media.warp.corners = [[0.02, 0.06], [0.95, 0.], [1., 0.95], [0., 1.]];
    }
    let mut ocean = Region::new(
        "Water at the horizon".into(),
        vec![[42., -30.], [106., -30.], [106., -8.], [42., -8.]],
    );
    ocean.ocean = Some(Box::new(Ocean {
        opacity: 1.,
        color: [12, 92, 244],
        fade_in: 0.,
        fade_out: 0.,
        ..Default::default()
    }));
    ocean.end = 2.;
    let mut project = Project {
        duration: 1.25,
        globe: true,
        layers: vec![video, Layer::Region(ocean)],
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
            format: Format::WebM,
            ..es_mp4(540, 8)
        },
        ..Default::default()
    };
    project.background.map = false;
    project.background.color = [25, 26, 29, 255];
    project.ensure_ids();

    let rs = test_rs();
    let tiles = TileCache::without_workers(fixtures.path().join("tiles"));
    let cancel = AtomicBool::new(false);
    let size = project.export.size();
    let view = View::new(&camera, size.map(|n| n as f32), true);
    let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(size[0] as f32, size[1] as f32));
    let (center, radius) = view.globe_disc().unwrap();
    let surface = |uv| {
        crate::scene::media_point(&view, rect, &project.layers[0], uv)
            .unwrap()
            .into()
    };
    let right = |y: f32| center[0] + (radius * radius - (y - center[1]).powi(2)).sqrt();
    let shore_y = view.project(to_world([68., -17.])).unwrap()[1];
    let video_y = view.project(to_world([67., 16.])).unwrap()[1];
    let fringe = [right(video_y) - 2., video_y];
    let fringe_uv = crate::scene::media_uv_at(
        &view,
        rect,
        &project.layers[0],
        Pos2::from(fringe.map(|coordinate| coordinate.round() + 0.5)),
    )
    .unwrap();
    assert!((0.39..0.60).contains(&fringe_uv[0]), "{fringe_uv:?}");

    let check = |frame: &[u8]| {
        let rgb = |[x, y]: [f32; 2]| {
            let i = ((y.round() as usize) * size[0] as usize + x.round() as usize) * 4;
            [frame[i], frame[i + 1], frame[i + 2]]
        };
        let [r, g, b] = rgb(surface([0.2, 0.5]));
        assert!(r > 180 && g < 75 && b < 75, "red strip {r} {g} {b}");
        let [r, g, b] = rgb(surface([0.47, 0.5]));
        assert!(r > 180 && g > 165 && b < 90, "yellow strip {r} {g} {b}");
        let [r, g, b] = rgb(fringe);
        assert!(
            g > 150 && r > 160 && b < 90,
            "footage at the edge {r} {g} {b}"
        );
        // The last few pixels straddle tessellated edges and chroma samples.
        // Require a blue majority right at the limb, including the decoded clip.
        let water = [1., 2., 3.].map(|d| rgb([right(shore_y) - d, shore_y]));
        assert!(water.iter().filter(|[r, _, b]| b.saturating_sub(*r) > 24).count() >= 2,
            "water at the edge {water:?}");
        for y in [video_y, shore_y] {
            let [r, g, b] = rgb([right(y) + 5., y]);
            assert!(
                r.abs_diff(25) < 12 && g.abs_diff(26) < 12 && b.abs_diff(29) < 12,
                "outside the globe {r} {g} {b}"
            );
        }
    };
    let mut gpu = Gpu::new(&rs, size, &project);
    let rendered = render_frame(&mut gpu, &project, 1., 8, 1, &tiles, &cancel)
        .unwrap()
        .0;
    check(&rendered);
    let output = fixtures.path().join("surfaces.webm");
    run(&project, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let decoded = decoded_rgba(&output);
    let stride = rendered.len();
    assert_eq!(decoded.len(), 10 * stride);
    check(&decoded[8 * stride..9 * stride]);

    if let Some(path) = std::env::var_os("OMV_GLOBE_SURFACE_FIXTURE") {
        image::save_buffer(path, &rendered, size[0], size[1], image::ColorType::Rgba8).unwrap();
    }
}

#[test]
#[ignore = "requires GPU and FFmpeg"]
fn tracked_globe_region_preserves_authored_edges_through_export_and_detach() {
    use crate::{
        geo::View,
        project::{Camera, CameraStop, Ease, Layer, LayerMeta, Region, RegionFx},
        tracking::{Binding, Pose, Sample, Track},
    };

    let camera = Camera {
        center: [0., 0.],
        zoom: 4.,
        bearing: 0.,
        pitch: 0.,
    };
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source.mkv");
    assert!(
        Command::new(ffmpeg_path())
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-protocol_whitelist", "file,pipe,fd", "-i",
                "color=white:s=160x120:r=10:d=2",
                "-c:v",
                "ffv1"
            ])
            .arg(&source)
            .status()
            .unwrap()
            .success()
    );
    let mut project = Project {
        duration: 1.25,
        globe: true,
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
            format: Format::WebM,
            ..es_mp4(540, 8)
        },
        ..Default::default()
    };
    project.background.map = false;
    project.background.color = [24, 27, 31, 255];
    let video = crate::video::VideoClip {
        path: source,
        asset_id: crate::tracking::AssetId::new(),
        duration: 2.,
        ..Default::default()
    };
    let track = project
        .tracking
        .insert(Track {
            asset: video.asset_id.clone(),
            corrections: vec![
                Sample::default(),
                Sample {
                    time: 1.,
                    pose: Pose {
                        center: [0.54, 0.5],
                        ..Default::default()
                    },
                    ..Default::default()
                },
            ],
            intervals: vec![[0., 2.]],
            ..Default::default()
        })
        .unwrap();
    let mut owner = Layer::new_overlay([68., 0.], String::new(), 0.75, "Map footage".into(), 5000.);
    if let Layer::Overlay {
        media,
        opacity,
        end,
        ..
    } = &mut owner
    {
        media.screen = false;
        media.video = Some(video);
        *opacity = 0.;
        *end = 2.;
    }
    project.insert_layer(0, owner, Default::default());
    let mut r = Region::new(
        "Tracked edge".into(),
        vec![[0.13, 0.12], [0.9, 0.12], [0.9, 0.88], [0.13, 0.88]],
    );
    r.holes.push(vec![
        [0.205, 0.37],
        [0.29, 0.37],
        [0.29, 0.63],
        [0.205, 0.63],
    ]);
    r.footage = Some(crate::footage_region::Space::Track);
    r.effect = RegionFx::FadeIn;
    r.effect_dur = 0.;
    r.end = 2.;
    r.fill = [232, 46, 31, 255];
    r.border = [48, 246, 48, 255];
    r.border_width = 4.;
    r.footage_feather = 10.;
    project.insert_layer(
        1,
        Layer::Region(r),
        LayerMeta {
            attachment: Some(Binding {
                owner: project.meta(0).id,
                track,
                ..Default::default()
            }),
            ..Default::default()
        },
    );

    let rs = test_rs();
    let tiles = TileCache::without_workers(dir.path().join("tiles"));
    let cancel = AtomicBool::new(false);
    let size = project.export.size();
    let view = View::new(&camera, size.map(|n| n as f32), true);
    let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(size[0] as f32, size[1] as f32));
    let (center, radius) = view.globe_disc().unwrap();
    let point = |uv| {
        let p = scene::media_point(&view, rect, &project.layers[0], uv).unwrap();
        [p.x, p.y]
    };
    let rgb = |frame: &[u8], [x, y]: [f32; 2]| {
        let offset = (y.round() as usize * size[0] as usize + x.round() as usize) * 4;
        [frame[offset], frame[offset + 1], frame[offset + 2]]
    };
    let check = |frame: &[u8]| {
        let [r, g, b] = rgb(frame, [center[0] + radius - 2., center[1]]);
        assert!(
            r > 190 && g < 80 && b < 70,
            "the synthetic edge must retain opaque red {r} {g} {b}"
        );
        for p in [point([0.285, 0.5]), [center[0] + radius + 4., center[1]]] {
            let [r, g, b] = rgb(frame, p);
            assert!(
                r.abs_diff(24) < 13 && g.abs_diff(27) < 13 && b.abs_diff(31) < 13,
                "{p:?}: {r} {g} {b}"
            );
        }
        let [r, g, _] = rgb(frame, point([0.17, 0.5]));
        assert!(g > 145 && r < 120, "authored border {r} {g}");
    };

    let mut gpu = Gpu::new(&rs, size, &project);
    let render = |gpu: &mut Gpu, p: &Project, time| {
        render_frame(gpu, p, time, 8, 1, &tiles, &cancel).unwrap().0
    };
    let first = render(&mut gpu, &project, 0.);
    let moving = render(&mut gpu, &project, 1.);
    if let Some(path) = std::env::var_os("OMV_TRACKED_HORIZON_FIXTURE") {
        image::save_buffer(path, &moving, size[0], size[1], image::ColorType::Rgba8).unwrap();
    }
    assert_ne!(first, moving);
    check(&moving);

    let path = dir.path().join("tracked-horizon.webm");
    run(&project, &path, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let decoded = decoded_rgba(&path);
    let stride = moving.len();
    assert_eq!(decoded.len(), 10 * stride);
    check(&decoded[8 * stride..9 * stride]);

    let mut detached = project.clone();
    assert!(crate::tracking::detach_text(
        &mut detached,
        1,
        1.,
        &view,
        rect
    ));
    detached.remove_layer(0);
    let snapshot = dir.path().join("frozen.omv.json");
    crate::project::save(&detached, &snapshot).unwrap();
    let loaded = crate::project::load(&snapshot).unwrap();
    assert_eq!(loaded.layers, detached.layers);
    let frozen = render(&mut gpu, &loaded, 1.);
    check(&frozen);
    let error: usize = frozen
        .iter()
        .zip(&moving)
        .map(|(a, b)| usize::from(a.abs_diff(*b)))
        .sum();
    assert!(error < moving.len() / 20, "frozen geometry drift {error}");
}
