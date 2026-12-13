#[test]
#[ignore = "requires GPU and FFmpeg"]
fn title_entrances_and_exit_are_preserved_in_encoded_frames_after_a_cut() {
    use crate::project::{Aspect, Camera, CameraStop, Ease, Layer};
    use crate::timing::ClipTiming;

    let mut title = Layer::new_title("BANGKOK".into(), [0.5, 0.5], 0.);
    if let Layer::Title {
        size, color, end, ..
    } = &mut title
    {
        *size = 138.;
        *color = [25, 240, 190, 255];
        *end = 2.;
    }
    let mut project = Project {
        layers: vec![title],
        duration: 2.,
        auto_duration: false,
        export: ExportSettings {
            aspect: Aspect::Square,
            format: Format::WebM,
            ..es_mp4(320, 20)
        },
        ..Default::default()
    };
    project.background.map = false;
    project.background.color = [12, 18, 24, 255];
    project.meta_mut(0).timing = Some(ClipTiming {
        fit: true,
        entrance: 1.,
        hold: 0.5,
        exit: 0.5,
        animate_out: false,
    });
    let dir = tempfile::tempdir().unwrap();
    let tiles = TileCache::without_workers(dir.path().join("tiles"));
    let rs = test_rs();
    let cancel = AtomicBool::new(false);
    let mut gpu = Gpu::new(&rs, [320, 320], &project);
    let set_anim = |project: &mut Project, animation| {
        let mut layer = serde_json::to_value(&project.layers[0]).unwrap();
        layer["anim"] = serde_json::json!(animation);
        project.layers[0] = serde_json::from_value(layer).unwrap();
    };
    let frame = |gpu: &mut Gpu, project: &Project, t| {
        render_frame(gpu, project, t, 20, 1, &tiles, &cancel)
            .unwrap()
            .0
    };
    fn coverage(rgba: &[u8]) -> (Rect, usize) {
        let mut bounds = Rect::NOTHING;
        let mut count = 0;
        for (i, p) in rgba.as_chunks::<4>().0.iter().enumerate() {
            if p[1] > 120 && p[1].saturating_sub(p[0]) > 70 {
                bounds.extend_with(Pos2::new((i % 320) as f32, (i / 320) as f32));
                count += 1;
            }
        }
        (bounds, count)
    }
    set_anim(&mut project, "Slide");
    let early = coverage(&frame(&mut gpu, &project, 0.25)).0;
    let full = coverage(&frame(&mut gpu, &project, 1.5)).0;
    assert!(early.is_positive() && early.center().x + 7. < full.center().x);
    assert!((early.center().y - full.center().y).abs() < 2.);

    set_anim(&mut project, "WaterFill");
    let partial = frame(&mut gpu, &project, 0.6);
    let (wet, partial_count) = coverage(&partial);
    let (full, full_count) = coverage(&frame(&mut gpu, &project, 1.5));
    assert!(partial_count > full_count / 4 && partial_count < full_count * 3 / 4);
    assert!(wet.top() > full.top() + 5. && (wet.bottom() - full.bottom()).abs() < 3.);
    assert_eq!(coverage(&frame(&mut gpu, &project, 1.95)).1, full_count);

    let mut fade = project.clone();
    fade.meta_mut(0).timing.as_mut().unwrap().animate_out = true;
    assert!(coverage(&frame(&mut gpu, &fade, 1.95)).1 < full_count / 4);

    let mut trimmed = project.clone();
    assert!(crate::timeline::trim_before(&mut trimmed, 0.25));
    assert!(frame(&mut gpu, &trimmed, 0.35) == partial);

    let camera = Camera {
        center: [100.5, 13.75],
        zoom: 14.,
        pitch: 24.,
        bearing: 0.,
    };
    let mut projected = project.clone();
    projected.globe = false;
    projected.stops = vec![CameraStop {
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
    let mut ground = serde_json::to_value(&projected.layers[0]).unwrap();
    ground["anchor"] = serde_json::json!(camera.center);
    ground["map_text"] = serde_json::json!({ "mode": "Ground", "zoom": camera.zoom });
    ground["warp"] =
        serde_json::json!({ "corners": [[0.1, 0.05], [1., 0.], [1.05, 0.95], [0., 1.]] });
    projected.layers[0] = serde_json::from_value(ground).unwrap();
    let check_projected = |gpu: &mut Gpu, project: &Project| {
        let early = coverage(&frame(gpu, project, 0.6)).1;
        let full = coverage(&frame(gpu, project, 1.5)).1;
        assert!(
            early > 70 && early < full * 3 / 4,
            "{early} wet, {full} full"
        );
        assert_eq!(coverage(&frame(gpu, project, 1.95)).1, full);
    };
    check_projected(&mut gpu, &projected);

    let check_opacity = |gpu: &mut Gpu, project: &Project| {
        let green = |pixels: &[u8]| -> u64 {
            pixels
                .as_chunks::<4>()
                .0
                .iter()
                .map(|pixel| u64::from(pixel[1]))
                .sum()
        };
        let visible = green(&frame(gpu, project, 1.5));
        let mut fading = project.clone();
        for (time, value) in [(1.0, 0.8), (2.0, 0.0)] {
            fading
                .meta_mut(0)
                .transform
                .opacity
                .insert(crate::keyframes::Keyframe {
                    time,
                    value,
                    ease: Ease::Linear,
                });
        }
        let faded = green(&frame(gpu, &fading, 1.5));
        let mut background = fading.clone();
        background.meta_mut(0).hidden = true;
        let empty = green(&frame(gpu, &background, 1.5));
        assert!(
            empty < faded && faded < visible,
            "{empty} background, {faded} faded, {visible} visible"
        );
        assert_eq!(frame(gpu, &fading, 2.0), frame(gpu, &background, 2.0));
    };
    check_opacity(&mut gpu, &project);
    check_opacity(&mut gpu, &projected);

    use crate::model_attachment::{Attachment, Orientation, Settings, Source};
    let mount = glam::DMat4::from_rotation_x(-std::f64::consts::FRAC_PI_2);
    projected.meta_mut(0).model_attachment = Some(Attachment {
        source: Source::Frozen {
            anchor: camera.center,
            frame: mount.to_cols_array(),
        },
        settings: Settings {
            orientation: Orientation::Fixed,
            size: [7200., 1200.],
            ..Default::default()
        },
    });
    crate::model_attachment::fit_content(&mut projected, 0, 0.).unwrap();
    check_projected(&mut gpu, &projected);
    check_opacity(&mut gpu, &projected);

    for (time, value) in [(1.2, 1.0), (1.9, 0.0)] {
        project
            .meta_mut(0)
            .transform
            .opacity
            .insert(crate::keyframes::Keyframe {
                time,
                value,
                ease: Ease::Linear,
            });
    }
    assert!(crate::timeline::split_layer(&mut project, 0, 0.6));
    assert!(frame(&mut gpu, &project, 0.6) == partial);
    let file = dir.path().join("title-animation.omv");
    crate::project::save(&project, &file).unwrap();
    let mut reopened = crate::project::load(&file).unwrap();
    reopened.export = project.export;
    assert!(frame(&mut gpu, &reopened, 0.6) == partial);

    let output = dir.path().join("water-fill.webm");
    run(&reopened, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let encoded = decoded_rgba(&output);
    let stride = 320 * 320 * 4;
    let (decoded, count) = coverage(&encoded[12 * stride..13 * stride]);
    assert!(decoded.center().distance(wet.center()) < 3.);
    assert!(count.abs_diff(partial_count) < full_count / 8);
    let title_signal = |frame: usize| -> u64 {
        encoded[frame * stride..(frame + 1) * stride]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|pixel| u64::from(pixel[1].saturating_sub(pixel[0]).saturating_sub(35)))
            .sum()
    };
    let (full, fading) = (title_signal(24), title_signal(33));
    assert!(full > fading && fading > 0);
    assert!(title_signal(39) < fading / 20);
}
