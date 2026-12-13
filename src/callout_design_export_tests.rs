#[test]
#[ignore = "requires GPU and FFmpeg"]
fn callout_signage_styles_keep_logo_width_and_third_line_in_webm() {
    use crate::project::{Aspect, CALLOUTS, Layer};
    use base64::Engine as _;

    const SIDE: usize = 400;
    const FPS: u32 = 20;
    let families = [
        "SaleSign",
        "PlaceLabel",
        "HairlineLabel",
        "IntroLogo",
        "LeaderLabel",
    ];
    let logo = image::RgbaImage::from_fn(48, 20, |x, y| {
        if (3..45).contains(&x) && (4..16).contains(&y) {
            image::Rgba([245, 40, 185, 255])
        } else {
            image::Rgba([0, 0, 0, 0])
        }
    });
    let mut png = std::io::Cursor::new(Vec::new());
    logo.write_to(&mut png, image::ImageFormat::Png).unwrap();
    let logo = base64::engine::general_purpose::STANDARD.encode(png.into_inner());
    let mut project = Project {
        duration: families.len() as f32 * 1.6,
        auto_duration: false,
        export: ExportSettings {
            aspect: Aspect::Square,
            format: Format::WebM,
            ..es_mp4(SIDE as u32, FPS)
        },
        ..Default::default()
    };
    project.background.map = false;
    project.background.color = [18, 26, 36, 255];
    for (i, family) in families.iter().enumerate() {
        let style = serde_json::from_value(serde_json::json!(family)).unwrap();
        let preset = CALLOUTS
            .iter()
            .find(|preset| preset.style == style)
            .unwrap();
        let mut layer = Layer::new_callout_from(preset, [96.2, 16.8]);
        if let Layer::Callout {
            screen_anchor,
            offset,
            size,
            title,
            text,
            chip,
            photo,
            ..
        } = &mut layer
        {
            *screen_anchor = Some([0.27, 0.72]);
            *offset = [220., -190.];
            *size = 46.;
            *title = "Riverside".into();
            *text = "Yangon heritage walk".into();
            *chip = "Myanmar".into();
            if *family == "IntroLogo" {
                *photo = logo.as_str().into();
            }
        }
        let start = i as f32 * 1.6;
        crate::timeline::set_span(&mut layer, start, start + 1.6);
        project.layers.push(layer);
    }

    let dir = tempfile::tempdir().unwrap();
    let tiles = TileCache::without_workers(dir.path().join("tiles"));
    let rs = test_rs();
    let cancel = AtomicBool::new(false);
    let mut gpu = Gpu::new(&rs, [SIDE as u32; 2], &project);
    let render = |gpu: &mut Gpu, project: &Project, t| {
        render_frame(gpu, project, t, FPS, 1, &tiles, &cancel)
            .unwrap()
            .0
    };
    let diff = |a: &[u8], b: &[u8]| {
        a.iter()
            .zip(b)
            .map(|(a, b)| u64::from(a.abs_diff(*b)))
            .sum::<u64>()
    };
    let mut references = Vec::new();
    for (i, name) in families.iter().enumerate() {
        let frame = render(&mut gpu, &project, i as f32 * 1.6 + 0.95);
        assert!(
            references
                .iter()
                .all(|old: &Vec<u8>| diff(&frame, old) > 90_000),
            "{name} repeats another layout"
        );
        assert!(
            gpu.tex
                .title_hits
                .iter()
                .any(|(index, rect)| *index == i && rect.width() > 70. && rect.height() > 26.)
        );
        references.push(frame);
    }
    let mut place = serde_json::to_value(&project.layers[1]).unwrap();
    place["pointer_side"] = serde_json::json!("Top");
    project.layers[1] = serde_json::from_value(place).unwrap();
    let rerouted = render(&mut gpu, &project, 2.55);
    assert!(diff(&references[1], &rerouted) > 14_000);
    references[1] = rerouted;

    let logo_coverage = |pixels: &[u8]| {
        pixels
            .as_chunks::<4>()
            .0
            .iter()
            .enumerate()
            .filter(|(_, p)| p[0] > 180 && p[1] < 100 && p[2] > 130)
            .map(|(i, _)| Pos2::new((i % SIDE) as f32, (i / SIDE) as f32))
            .collect::<Vec<_>>()
    };
    let logo_points = logo_coverage(&references[3]);
    assert!(logo_points.len() > 80);
    let logo_rect = Rect::from_points(&logo_points);
    assert!(logo_rect.width() > logo_rect.height() * 2.6);

    let mut edited = project.clone();
    let mut sign = serde_json::to_value(&edited.layers[0]).unwrap();
    sign["sign_width"] = serde_json::json!(490.);
    edited.layers[0] = serde_json::from_value(sign).unwrap();
    let _ = render(&mut gpu, &project, 0.95);
    let baseline = gpu.tex.title_hits[0].1;
    let edited_pixels = render(&mut gpu, &edited, 0.95);
    assert!(gpu.tex.title_hits[0].1.width() > baseline.width() + 40.);
    if let Layer::Callout { chip, .. } = &mut edited.layers[0] {
        chip.clear();
    }
    let without_chip = render(&mut gpu, &edited, 0.95);
    assert!(diff(&edited_pixels, &without_chip) > 25_000);
    if let Layer::Callout { border, speed, .. } = &mut edited.layers[0] {
        *border = 8.;
        *speed = 1.4;
    }
    let configured = render(&mut gpu, &edited, 0.95);
    assert!(diff(&without_chip, &configured) > 10_000);
    let mut faster = edited.clone();
    if let Layer::Callout { speed, .. } = &mut faster.layers[0] {
        *speed = 0.7;
    }
    assert!(
        diff(
            &render(&mut gpu, &edited, 0.24),
            &render(&mut gpu, &faster, 0.24)
        ) > 25_000
    );
    project.layers[0] = edited.layers[0].clone();
    references[0] = configured;
    assert!(crate::timeline::split_layer(&mut project, 0, 0.68));
    assert!(render(&mut gpu, &project, 0.95) == references[0]);

    let file = dir.path().join("callout-signs.omv");
    crate::project::save(&project, &file).unwrap();
    let mut reopened = crate::project::load(&file).unwrap();
    reopened.export = project.export;
    assert!(render(&mut gpu, &reopened, 0.95) == references[0]);
    assert!(render(&mut gpu, &reopened, 5.75) == references[3]);
    let output = dir.path().join("callout-signs.webm");
    run(&reopened, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let pixels = decoded_rgba(&output);
    let stride = SIDE * SIDE * 4;
    for (i, preview) in references.iter().enumerate() {
        let index = i * 32 + 19;
        let decoded = &pixels[index * stride..(index + 1) * stride];
        assert!(
            diff(preview, decoded) < stride as u64 * 3,
            "{}",
            families[i]
        );
    }
}

#[test]
#[ignore = "requires GPU and FFmpeg"]
fn basic_bubble_box_and_fixed_pointer_survive_pin_cut_and_webm() {
    use crate::project::{Aspect, CALLOUTS, CalloutAnim, CalloutStyle, Layer, Leader};

    const SIDE: usize = 400;
    const FPS: u32 = 20;
    let mut bubble = Layer::new_callout_from(
        CALLOUTS
            .iter()
            .find(|preset| preset.style == CalloutStyle::Bubble)
            .unwrap(),
        [96.2, 16.8],
    );
    if let Layer::Callout {
        screen_anchor,
        offset,
        title,
        text,
        rotation,
        anim,
        end,
        ..
    } = &mut bubble
    {
        *screen_anchor = Some([0.3, 0.72]);
        *offset = [155., -230.];
        *title = "Yangon".into();
        *text = "Riverside walk".into();
        *rotation = 10.;
        *anim = CalloutAnim::None;
        *end = 1.55;
    }
    let mut project = Project {
        layers: vec![bubble],
        duration: 1.55,
        auto_duration: false,
        export: ExportSettings {
            aspect: Aspect::Square,
            format: Format::WebM,
            ..es_mp4(SIDE as u32, FPS)
        },
        ..Default::default()
    };
    project.background.map = false;
    project.background.color = [16, 24, 35, 255];
    let dir = tempfile::tempdir().unwrap();
    let tiles = TileCache::without_workers(dir.path().join("tiles"));
    let rs = test_rs();
    let cancel = AtomicBool::new(false);
    let mut gpu = Gpu::new(&rs, [SIDE as u32; 2], &project);
    let render = |gpu: &mut Gpu, project: &Project, t| {
        render_frame(gpu, project, t, FPS, 1, &tiles, &cancel)
            .unwrap()
            .0
    };
    let diff = |a: &[u8], b: &[u8]| {
        a.iter()
            .zip(b)
            .map(|(a, b)| u64::from(a.abs_diff(*b)))
            .sum::<u64>()
    };
    let mut saved = serde_json::to_value(&project.layers[0]).unwrap();
    let _ = render(&mut gpu, &project, 0.9);
    let legacy = gpu.tex.title_hits[0].1;

    saved["box_width"] = serde_json::json!(375.);
    project.layers[0] = serde_json::from_value(saved.clone()).unwrap();
    let _ = render(&mut gpu, &project, 0.9);
    assert!(gpu.tex.title_hits[0].1.width() > legacy.width() + 35.);
    let wide = gpu.tex.title_hits[0].1;

    saved["box_detail"] = serde_json::json!("Myanmar");
    project.layers[0] = serde_json::from_value(saved.clone()).unwrap();
    let automatic = render(&mut gpu, &project, 0.9);
    let detailed = gpu.tex.title_hits[0].1;
    assert!(detailed.height() > wide.height() + 5.);

    saved["pointer_side"] = serde_json::json!("Left");
    project.layers[0] = serde_json::from_value(saved).unwrap();
    let fixed = render(&mut gpu, &project, 0.9);
    assert!(diff(&automatic, &fixed) > 16_000);
    assert_eq!(gpu.tex.title_hits[0].1, detailed);
    assert!(crate::timeline::split_layer(&mut project, 0, 0.53));
    let file = dir.path().join("fixed-bubble.omv");
    crate::project::save(&project, &file).unwrap();
    let mut reopened = crate::project::load(&file).unwrap();
    reopened.export = project.export;
    assert!(render(&mut gpu, &reopened, 0.9) == fixed);

    let Layer::Callout { leader, .. } = &mut reopened.layers[1] else {
        unreachable!()
    };
    *leader = Leader::None;
    let without_pointer = render(&mut gpu, &reopened, 0.9);
    assert!(diff(&fixed, &without_pointer) > 16_000);
    assert_eq!(gpu.tex.title_hits[0].1, detailed);
    let output = dir.path().join("bubble-without-pointer.webm");
    run(&reopened, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let decoded = decoded_rgba(&output);
    let stride = SIDE * SIDE * 4;
    assert!(diff(&without_pointer, &decoded[18 * stride..19 * stride]) < stride as u64 * 3);
}

#[test]
#[ignore = "requires GPU and FFmpeg"]
fn keyed_callout_matches_baked_poses_on_screen_and_on_a_model() {
    use crate::keyframes::Keyframe;
    use crate::model_attachment::{Attachment, Orientation, Settings, Source};
    use crate::project::{
        Aspect, CALLOUTS, CalloutAnim, CalloutStyle, Camera, CameraStop, Ease, Layer,
    };

    const SIDE: usize = 400;
    const FPS: u32 = 20;
    let mut label = Layer::new_callout_from(
        CALLOUTS
            .iter()
            .find(|preset| preset.style == CalloutStyle::PlaceLabel)
            .unwrap(),
        [96.2, 16.8],
    );
    if let Layer::Callout {
        screen_anchor,
        anim,
        end,
        ..
    } = &mut label
    {
        *screen_anchor = Some([0.34, 0.82]);
        *anim = CalloutAnim::None;
        *end = 2.;
    }
    let mut project = Project {
        layers: vec![label],
        duration: 2.,
        auto_duration: false,
        export: ExportSettings {
            aspect: Aspect::Square,
            format: Format::WebM,
            ..es_mp4(SIDE as u32, FPS)
        },
        ..Default::default()
    };
    project.background.map = false;
    project.background.color = [16, 24, 35, 255];
    let tracks = &mut project.meta_mut(0).transform;
    for (track, start, end) in [
        (&mut tracks.x, 60., 220.),
        (&mut tracks.y, -160., -280.),
        (&mut tracks.size, 25., 61.),
        (&mut tracks.rotation, 350., 20.),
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
    let baked_pose = |project: &Project| {
        let mut copy = project.clone();
        copy.meta_mut(0).transform = Default::default();
        if let Layer::Callout {
            offset,
            size,
            rotation,
            ..
        } = &mut copy.layers[0]
        {
            *offset = [140., -220.];
            *size = 43.;
            *rotation = 5.;
        }
        copy
    };
    let dir = tempfile::tempdir().unwrap();
    let tiles = TileCache::without_workers(dir.path().join("tiles"));
    let rs = test_rs();
    let cancel = AtomicBool::new(false);
    let mut gpu = Gpu::new(&rs, [SIDE as u32; 2], &project);
    let frame = |gpu: &mut Gpu, p: &Project, time| {
        render_frame(gpu, p, time, FPS, 1, &tiles, &cancel)
            .unwrap()
            .0
    };
    let mid = frame(&mut gpu, &project, 1.);
    let hit = gpu.tex.title_hits[0].1;
    assert!(mid == frame(&mut gpu, &baked_pose(&project), 1.));
    assert!(frame(&mut gpu, &project, 0.35) != mid);
    let early = gpu.tex.title_hits[0].1;
    assert!(early.center().distance(hit.center()) > 10.);

    let mut mounted = project.clone();
    let camera = Camera {
        center: [96.2, 16.8],
        zoom: 14.,
        bearing: 0.,
        pitch: 26.,
    };
    mounted.globe = false;
    mounted.stops = vec![CameraStop {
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
    let mount = glam::DMat4::from_rotation_x(-std::f64::consts::FRAC_PI_2);
    mounted.meta_mut(0).model_attachment = Some(Attachment {
        source: Source::Frozen {
            anchor: camera.center,
            frame: mount.to_cols_array(),
        },
        settings: Settings {
            orientation: Orientation::Fixed,
            size: [7200., 1300.],
            ..Default::default()
        },
    });
    crate::model_attachment::fit_content(&mut mounted, 0, 1.).unwrap();
    let model_frame = frame(&mut gpu, &mounted, 1.);
    assert!(model_frame == frame(&mut gpu, &baked_pose(&mounted), 1.));
    assert!(model_frame != frame(&mut gpu, &mounted, 0.35));
    assert!(gpu.tex.models.attachment_quad(mounted.meta(0).id).is_some());

    assert!(crate::timeline::split_layer(&mut project, 0, 0.76));
    let path = dir.path().join("callout-keys.omv");
    crate::project::save(&project, &path).unwrap();
    let mut loaded = crate::project::load(&path).unwrap();
    loaded.export = project.export;
    assert!(frame(&mut gpu, &loaded, 1.) == mid);

    let output = dir.path().join("callout-transform.webm");
    run(&loaded, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let pixels = decoded_rgba(&output);
    let stride = SIDE * SIDE * 4;
    let frame = &pixels[FPS as usize * stride..(FPS as usize + 1) * stride];
    let avg = frame
        .iter()
        .zip(&mid)
        .map(|(a, b)| u64::from(a.abs_diff(*b)))
        .sum::<u64>() as f32
        / stride as f32;
    assert!(avg < 3.);
}
