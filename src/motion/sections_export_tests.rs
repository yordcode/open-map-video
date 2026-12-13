#[test]
#[ignore = "requires GPU and FFmpeg"]
fn domino_and_gate_match_scrubs_cuts_siblings_and_decoded_webm() {
    use crate::motion::{Cue, Curve, Effect};
    use crate::project::{Aspect, Layer, TextAnim};
    let mut p = Project {
        duration: 2.,
        ..Default::default()
    };
    p.background.map = false;
    p.background.color = [14, 20, 28, 255];
    p.export = ExportSettings {
        aspect: Aspect::Square,
        format: Format::WebM,
        ..es_mp4(320, 16)
    };
    let mut title = Layer::new_title("DOMINO".into(), [0.5, 0.56], 0.);
    if let Layer::Title {
        size,
        anim,
        end,
        color,
        ..
    } = &mut title
    {
        *size = 170.;
        *anim = TextAnim::None;
        *end = 2.;
        *color = [242, 202, 94, 255];
    }
    p.insert_layer(0, title, Default::default());
    p.insert_layer(
        1,
        Layer::new_title("Fixed".into(), [0.5, 0.12], 0.),
        Default::default(),
    );
    let rs = test_rs();
    let mut gpu = Gpu::new(&rs, [320, 320], &p);
    let tiles = TileCache::without_workers(std::env::temp_dir());
    let cancel = AtomicBool::new(false);
    let render =
        |g: &mut Gpu, p: &Project, t| render_frame(g, p, t, 16, 1, &tiles, &cancel).unwrap().0;
    let mut hidden = p.clone();
    hidden.meta_mut(0).hidden = true;
    let original = p.clone();
    let cue = |effect| Cue {
        effect,
        curve: Curve::Linear,
        duration: 1.,
        ..Default::default()
    };
    let m = &mut p.meta_mut(0).motion;
    m.entrance = Some(cue(Effect::Domino));
    m.exit = Some(cue(Effect::Gate));
    let mut cut = p.clone();
    assert!(crate::timeline::split_layer(&mut cut, 0, 0.25));
    let cut: Project = serde_json::from_slice(&serde_json::to_vec(&cut).unwrap()).unwrap();
    let mut trim = cut.clone();
    assert!(crate::timeline::trim_before(&mut trim, 0.25));
    let full = render(&mut gpu, &original, 1.);
    assert!(full == render(&mut gpu, &p, 1.));
    for (name, t) in [("domino", 0.5), ("gate", 1.5)] {
        let frame = render(&mut gpu, &p, t);
        let blank = render(&mut gpu, &hidden, t);
        let mut seen = 0;
        let mut removed = 0;
        let mut displaced = 0;
        for y in 90..270 {
            for x in 0..320 {
                let j = (320 * y + x) * 4;
                let changed = |a: &[u8]| (0..3).any(|k| a[j + k].abs_diff(blank[j + k]) > 8);
                match (changed(&full), changed(&frame)) {
                    (true, true) => seen += 1,
                    (true, false) => removed += 1,
                    // The tinted gate rim can lift a faint antialiased glyph edge
                    // above the visibility threshold. Only blank pixels are outside.
                    (false, true) if name == "gate" => {
                        assert_ne!(&full[j..j + 3], &blank[j..j + 3], "gate leaked at {x},{y}");
                    }
                    (false, true) => displaced += 1,
                    _ => {}
                }
            }
        }
        assert!(
            seen > 65 && removed > 65,
            "{name} kept {seen} and hid {removed}"
        );
        if name == "domino" {
            assert!(
                displaced > 25,
                "sections should tip beyond their resting glyph edges"
            );
        }
        assert_eq!(frame[..90 * 320 * 4], blank[..90 * 320 * 4]);
        assert!(frame == render(&mut gpu, &cut, t));
        assert!(frame[90 * 320 * 4..] == render(&mut gpu, &trim, t - 0.25)[90 * 320 * 4..]);
        assert!(frame == render(&mut gpu, &p, t));
        image::save_buffer(
            std::env::temp_dir().join(format!("omv-motion-{name}.png")),
            &frame,
            320,
            320,
            image::ColorType::Rgba8,
        )
        .unwrap();
    }
    for effect in [Effect::Domino, Effect::Gate] {
        let mut entrance = original.clone();
        entrance.meta_mut(0).motion.entrance = Some(cue(effect));
        let mut exit = original.clone();
        // End the exit cue before the title’s independent tail fade.
        exit.meta_mut(0).motion.exit = Some(Cue {
            offset: Some(0.5),
            ..cue(effect)
        });
        for t in [0.125, 0.375, 0.625, 0.875] {
            let forward = render(&mut gpu, &entrance, t);
            let backwards = render(&mut gpu, &exit, 1.5 - t);
            assert!(
                forward[90 * 320 * 4..] == backwards[90 * 320 * 4..],
                "{effect:?} mirrored time {t}"
            );
        }
        let repeat = entrance.meta_mut(0).motion.entrance.as_mut().unwrap();
        repeat.cycles = 2;
        repeat.duration = 0.5;
        let cycle = render(&mut gpu, &entrance, 0.1875);
        assert!(cycle[90 * 320 * 4..] == render(&mut gpu, &entrance, 0.6875)[90 * 320 * 4..]);
    }
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("domino-gate.webm");
    run(&p, &path, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let decoded = decoded_rgba(&path);
    let stride = 320 * 320 * 4;
    assert_eq!(decoded.len(), 32 * stride);
    for i in [3, 6, 8, 12, 16, 20, 24, 27, 30] {
        let expected = render(&mut gpu, &p, i as f32 / 16.);
        let blank = render(&mut gpu, &hidden, i as f32 / 16.);
        let actual = &decoded[i * stride..(i + 1) * stride];
        let mut sum = 0u64;
        let mut n = 0;
        for j in 90 * 320..270 * 320 {
            let k = j * 4;
            if (0..3).any(|c| {
                expected[k + c].abs_diff(blank[k + c]) > 18
                    || actual[k + c].abs_diff(blank[k + c]) > 18
            }) {
                for c in 0..3 {
                    sum += u64::from(expected[k + c].abs_diff(actual[k + c]));
                    n += 1;
                }
            }
        }
        if n > 0 {
            assert!(sum < 30 * n, "frame {i}: {sum} / {n}");
        }
    }
}

#[test]
#[ignore = "requires GPU"]
fn folded_photo_and_gate_preserve_alpha_uv_local_scissors_and_picking() {
    use crate::motion::{Cue, Curve, Effect, Motion, photo::Cache, sections::Aperture};
    use base64::Engine as _;
    use egui::{Color32, Pos2, Rect, pos2, vec2};
    let img = image::RgbaImage::from_fn(160, 80, |x, y| {
        image::Rgba([
            if x < 40 { 190 } else { 28 },
            if x < 40 { 35 } else { 206 },
            48,
            if (34..41).contains(&y) {
                0
            } else if y < 34 {
                128
            } else {
                255
            },
        ])
    });
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(img.clone())
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
    let encoded = base64::engine::general_purpose::STANDARD.encode(bytes.into_inner());
    let rs = test_rs();
    let mut gpu = Gpu::new(&rs, [200, 140], &Project::default());
    let photo = gpu.ctx.load_texture(
        "domino uv swatches",
        egui::ColorImage::from_rgba_unmultiplied([160, 80], img.as_raw()),
        egui::TextureOptions::LINEAR,
    );
    let mut maps = Cache::default();
    let matte = maps.for_photo(&gpu.ctx, photo.id(), &encoded, false, true);
    let rect = Rect::from_min_size(pos2(20., 30.), vec2(160., 80.));
    let mut cue = Cue {
        effect: Effect::Domino,
        curve: Curve::Linear,
        duration: 1.,
        ..Default::default()
    };
    cue.domino.count = 4;
    cue.domino.stagger = 0.75;
    cue.domino.depth = 0.55;
    let mut render = |cue: &Cue, t, bg, clip: Rect| {
        let mut picked = Vec::new();
        let f = gpu
            .render(|p, v, _| {
                p.rect_filled(v, 0., bg);
                let h = Motion {
                    entrance: Some(cue.clone()),
                    exit: None,
                }
                .sample([0., 1.], t)
                .paint(p, v, Some(rect.right_center()), matte, |p| {
                    p.with_clip_rect(clip).image(
                        photo.id(),
                        rect,
                        Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                        Color32::WHITE,
                    );
                    Some(rect)
                });
                assert!(!h.failed);
                picked = [pos2(70., 65.), pos2(95., 70.), pos2(173., 100.)]
                    .map(|q| {
                        h.bounds.is_some_and(|b| b.contains(q))
                            && h.masks.iter().all(|m| m.contains(q))
                    })
                    .to_vec();
            })
            .unwrap();
        (f, picked)
    };
    let at = |f: &[u8], x: usize, y: usize| {
        <[u8; 3]>::try_from(&f[(200 * y + x) * 4..(200 * y + x) * 4 + 3]).unwrap()
    };
    // The second 40-pixel section is halfway through a quarter turn.
    let (dark, picked) = render(&cue, 0.375, Color32::BLACK, rect);
    let (light, _) = render(&cue, 0.375, Color32::WHITE, rect);
    assert_eq!(picked, vec![true, false, false]);
    assert_eq!(at(&dark, 33, 89), [190, 35, 48]);
    assert_eq!(at(&dark, 74, 59), [0; 3]);
    assert_eq!(at(&light, 74, 59), [255; 3]);
    let solid = at(&dark, 74, 76);
    assert!(
        solid[1].abs_diff(173) < 4 && solid == at(&light, 74, 76),
        "fold shading {solid:?}"
    );
    assert!((120..=133).contains(&at(&light, 74, 47)[1].abs_diff(at(&dark, 74, 47)[1])));
    let (cropped, _) = render(
        &cue,
        0.375,
        Color32::WHITE,
        Rect::from_min_max(pos2(20., 30.), pos2(180., 83.)),
    );
    assert_eq!(at(&cropped, 74, 84), [255; 3]);
    assert!(at(&cropped, 74, 72)[1] < 240);
    cue.effect = Effect::Gate;
    cue.gate.aperture = Aperture::Diamond;
    cue.gate.rim = 0.25;
    cue.gate.tint = [241, 35, 180];
    let (dark, picked) = render(&cue, 0.5, Color32::BLACK, rect);
    let (light, _) = render(&cue, 0.5, Color32::WHITE, rect);
    assert_eq!(picked, vec![true, true, false]);
    assert_eq!(at(&dark, 72, 67), [0; 3]);
    assert_eq!(at(&light, 72, 67), [255; 3]);
    assert_eq!(at(&light, 132, 96), [255; 3]);
    assert_eq!(at(&dark, 63, 84), [28, 206, 48]);
    let rim = at(&dark, 133, 83);
    assert!(rim[0] > rim[1] && rim[2] > 85, "silhouette rim {rim:?}");
    assert!((120..=133).contains(&at(&light, 66, 48)[1].abs_diff(at(&dark, 66, 48)[1])));

    cue.effect = Effect::Polarized;
    let (dark, _) = render(&cue, 0.42, Color32::BLACK, rect);
    let (light, _) = render(&cue, 0.42, Color32::WHITE, rect);
    assert_eq!(at(&dark, 72, 67), [0; 3]);
    assert_eq!(at(&light, 72, 67), [255; 3]);
    assert_ne!(at(&dark, 35, 89), at(&dark, 145, 89));
    let mut no_glass = cue.clone();
    no_glass.polarized.glass = false;
    assert_ne!(dark, render(&no_glass, 0.42, Color32::BLACK, rect).0);

    cue.effect = Effect::Ribbon;
    cue.ribbon.distance = 0.15;
    let (ribbon, _) = render(&cue, 0.48, Color32::BLACK, rect);
    assert!(
        ribbon
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[0] > 20 || p[1] > 20)
            .count()
            > 500
    );
    let mut alternate = cue.clone();
    alternate.ribbon.axis = crate::motion::press::LensAxis::Vertical;
    alternate.ribbon.reverse = true;
    assert_ne!(ribbon, render(&alternate, 0.48, Color32::BLACK, rect).0);

    cue.effect = Effect::PopupPaper;
    cue.paper.folds = 1;
    cue.paper.depth = 0.;
    cue.paper.shadow = 0.;
    let (dark, _) = render(&cue, 0.5, Color32::BLACK, rect);
    let (light, _) = render(&cue, 0.5, Color32::WHITE, rect);
    assert_eq!(at(&dark, 72, 78), [0; 3]);
    assert_eq!(at(&light, 72, 78), [255; 3]);
    assert!(at(&dark, 72, 94)[1] > 120);
    assert!(at(&dark, 72, 48)[1] < 10);
    cue.effect = Effect::Twist;
    let (dark, _) = render(&cue, 0.8, Color32::BLACK, rect);
    let (light, _) = render(&cue, 0.8, Color32::WHITE, rect);
    assert_eq!(at(&dark, 72, 67), [0; 3]);
    assert_eq!(at(&light, 72, 67), [255; 3]);
    assert!(at(&dark, 72, 98)[1] > 130);

    cue.effect = Effect::Weave;
    cue.weave.travel = 0.;
    let (dark, _) = render(&cue, 0.8, Color32::BLACK, rect);
    let (light, _) = render(&cue, 0.8, Color32::WHITE, rect);
    // A thread's transparent source gap and the adjacent empty weave gap.
    for x in [61, 70] {
        assert_eq!(at(&dark, x, 65), [0; 3]);
        assert_eq!(at(&light, x, 65), [255; 3]);
    }
    assert!(at(&dark, 70, 95)[1] > 130);
    cue.effect = Effect::LensPass;
    cue.lens_pass.rim = false;
    let (dark, _) = render(&cue, 0.5, Color32::BLACK, rect);
    let (light, _) = render(&cue, 0.5, Color32::WHITE, rect);
    assert_eq!(at(&dark, 72, 67), [0; 3]);
    assert_eq!(at(&light, 72, 67), [255; 3]);
    assert!(at(&dark, 72, 91)[1] > 130);
    let (resting, _) = render(&cue, 1., Color32::BLACK, rect);
    assert_ne!(at(&dark, 101, 72), at(&resting, 101, 72));

    cue.effect = Effect::Zipper;
    cue.zipper.hardware = false;
    let (dark, _) = render(&cue, 0.5, Color32::BLACK, rect);
    let (light, _) = render(&cue, 0.5, Color32::WHITE, rect);
    assert_eq!(at(&dark, 62, 67), [0; 3]);
    assert_eq!(at(&light, 62, 67), [255; 3]);
    assert_eq!(at(&dark, 62, 90), [28, 206, 48]);
    assert_eq!(at(&dark, 156, 90), [0; 3]);
    cue.zipper.hardware = true;
    cue.zipper.color = crate::motion::zipper::Finish::Copper;
    assert!(dark != render(&cue, 0.5, Color32::BLACK, rect).0);

    cue.effect = Effect::MaterialSweep;
    let (dark, _) = render(&cue, 0.48, Color32::BLACK, rect);
    let (light, _) = render(&cue, 0.48, Color32::WHITE, rect);
    assert_eq!(at(&dark, 36, 90), [190, 35, 48]);
    assert_eq!(at(&dark, 96, 67), [0; 3]);
    assert_eq!(at(&light, 96, 67), [255; 3]);
    assert_eq!(
        at(&dark, 145, 90),
        [0; 3],
        "only photo edges are traced ahead of the sweep"
    );
    assert!(
        at(&dark, 145, 71)[2] > 70,
        "the sketch follows the photo's transparent hole"
    );
}

#[test]
#[ignore = "requires GPU and FFmpeg"]
fn zipper_and_sweep_render_the_same_frames_after_split_and_export() {
    use crate::motion::{Cue, Curve, Effect};
    use crate::project::{Aspect, Layer, TextAnim};
    let mut p = Project {
        duration: 2.,
        export: ExportSettings {
            format: Format::WebM,
            aspect: Aspect::Square,
            ..es_mp4(320, 16)
        },
        ..Default::default()
    };
    p.background.map = false;
    p.background.color = [18, 27, 42, 255];
    let mut title = Layer::new_title("FINISH".into(), [0.50, 0.52], 0.);
    if let Layer::Title {
        size,
        anim,
        end,
        color,
        ..
    } = &mut title
    {
        *size = 192.;
        *anim = TextAnim::None;
        *end = 2.;
        *color = [232, 206, 138, 255];
    }
    p.insert_layer(0, title, Default::default());
    let original = p.clone();
    let cue = |effect| Cue {
        effect,
        duration: 0.9375,
        curve: Curve::Linear,
        ..Default::default()
    };
    p.meta_mut(0).motion.entrance = Some(cue(Effect::Zipper));
    p.meta_mut(0).motion.exit = Some(cue(Effect::MaterialSweep));
    let mut cut = p.clone();
    assert!(crate::timeline::split_layer(&mut cut, 0, 0.25));
    let cut: Project = serde_json::from_slice(&serde_json::to_vec(&cut).unwrap()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let tiles = TileCache::without_workers(dir.path().join("tiles"));
    let rs = test_rs();
    let mut gpu = Gpu::new(&rs, [320, 320], &p);
    let cancel = AtomicBool::new(false);
    let mut render = |p: &Project, t| {
        render_frame(&mut gpu, p, t, 16, 1, &tiles, &cancel)
            .unwrap()
            .0
    };
    let still = render(&original, 1.);
    assert!(still == render(&p, 1.));
    let frames = [7, 24].map(|tick| {
        let time = tick as f32 / 16.;
        let pixels = render(&p, time);
        assert!(pixels == render(&cut, time));
        assert!(pixels == render(&p, time));
        let changed = pixels
            .as_chunks::<4>()
            .0
            .iter()
            .zip(still.as_chunks::<4>().0)
            .filter(|(a, b)| a[0].abs_diff(b[0]) > 33 || a[2].abs_diff(b[2]) > 33)
            .count();
        assert!(changed > 100);
        (tick, pixels)
    });
    let mut no_hardware = p.clone();
    no_hardware
        .meta_mut(0)
        .motion
        .entrance
        .as_mut()
        .unwrap()
        .zipper
        .hardware = false;
    assert!(frames[0].1 != render(&no_hardware, 7. / 16.));
    let mut gold = p.clone();
    gold.meta_mut(0)
        .motion
        .exit
        .as_mut()
        .unwrap()
        .sweep
        .material = crate::motion::sweep::Material::Gold;
    assert!(frames[1].1 != render(&gold, 24. / 16.));
    let output = dir.path().join("zip-sweep.webm");
    run(&cut, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let decoded = decoded_rgba(&output);
    assert_eq!(decoded.len(), 32 * still.len());
    for (tick, want) in frames {
        let actual = &decoded[tick * want.len()..(tick + 1) * want.len()];
        let (total, count) = want
            .as_chunks::<4>()
            .0
            .iter()
            .zip(actual.as_chunks::<4>().0)
            .filter(|(p, _)| p[0] > 46 || p[2] > 66)
            .fold((0u64, 0), |(sum, n), (a, b)| {
                (
                    sum + a[..3]
                        .iter()
                        .zip(&b[..3])
                        .map(|(a, b)| u64::from(a.abs_diff(*b)))
                        .sum::<u64>(),
                    n + 3,
                )
            });
        assert!(
            count > 150 && total < 28 * count,
            "motion frame {tick}: {total} / {count}"
        );
        if let Some(dir) = std::env::var_os("OMV_MOTION_FIXTURE_DIR") {
            image::save_buffer(
                std::path::Path::new(&dir).join(format!("zip-sweep-{tick}.png")),
                &want,
                320,
                320,
                image::ColorType::Rgba8,
            )
            .unwrap();
        }
    }
}

#[test]
#[ignore = "requires GPU and FFmpeg"]
fn weave_and_lens_pass_preserve_transitions_after_cut_and_encoding() {
    use crate::motion::{Cue, Curve, Effect};
    use crate::project::{Aspect, Layer, TextAnim};
    let mut p = Project {
        duration: 2.,
        export: ExportSettings {
            format: Format::WebM,
            aspect: Aspect::Square,
            ..es_mp4(320, 16)
        },
        ..Default::default()
    };
    p.background.map = false;
    p.background.color = [25, 34, 47, 255];
    let mut title = Layer::new_title("WOVEN".into(), [0.52, 0.52], 0.);
    if let Layer::Title {
        size,
        anim,
        end,
        color,
        ..
    } = &mut title
    {
        *size = 184.;
        *anim = TextAnim::None;
        *end = 2.;
        *color = [255, 220, 124, 255];
    }
    p.insert_layer(0, title, Default::default());
    let original = p.clone();
    let cue = |effect| Cue {
        effect,
        duration: 0.9375,
        curve: Curve::Linear,
        ..Default::default()
    };
    p.meta_mut(0).motion.entrance = Some(cue(Effect::Weave));
    p.meta_mut(0).motion.exit = Some(cue(Effect::LensPass));
    let mut cut = p.clone();
    assert!(crate::timeline::split_layer(&mut cut, 0, 0.25));
    let cut: Project = serde_json::from_slice(&serde_json::to_vec(&cut).unwrap()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let tiles = TileCache::without_workers(dir.path().join("tiles"));
    let rs = test_rs();
    let mut gpu = Gpu::new(&rs, [320, 320], &p);
    let cancel = AtomicBool::new(false);
    let mut render = |p: &Project, t| {
        render_frame(&mut gpu, p, t, 16, 1, &tiles, &cancel)
            .unwrap()
            .0
    };
    let still = render(&original, 1.);
    assert!(still == render(&p, 1.));
    let frames = [8, 24].map(|tick| {
        let time = tick as f32 / 16.;
        let pixels = render(&p, time);
        assert!(pixels == render(&cut, time));
        assert!(pixels == render(&p, time));
        let changed = pixels
            .as_chunks::<4>()
            .0
            .iter()
            .zip(still.as_chunks::<4>().0)
            .filter(|(a, b)| a[0].abs_diff(b[0]) > 33 || a[2].abs_diff(b[2]) > 33)
            .count();
        assert!(changed > 100);
        (tick, pixels)
    });
    let effects = [(Effect::Weave, 8), (Effect::LensPass, 24)];
    for (slot, (effect, tick)) in effects.into_iter().enumerate() {
        let mut variant = p.clone();
        let motion = &mut variant.meta_mut(0).motion;
        match effect {
            Effect::Weave => motion.entrance.as_mut().unwrap().weave.threads = 14,
            Effect::LensPass => motion.exit.as_mut().unwrap().lens_pass.rim = false,
            _ => unreachable!(),
        }
        assert!(frames[slot].1 != render(&variant, tick as f32 / 16.));
    }
    let output = dir.path().join("weave-lens.webm");
    run(&cut, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let decoded = decoded_rgba(&output);
    assert_eq!(decoded.len(), 32 * still.len());
    for (tick, want) in frames {
        let actual = &decoded[tick * want.len()..(tick + 1) * want.len()];
        let (total, count) = want
            .as_chunks::<4>()
            .0
            .iter()
            .zip(actual.as_chunks::<4>().0)
            .filter(|(p, _)| p[0] > 45 || p[2] > 65)
            .fold((0u64, 0), |(sum, n), (a, b)| {
                (
                    sum + a[..3]
                        .iter()
                        .zip(&b[..3])
                        .map(|(a, b)| u64::from(a.abs_diff(*b)))
                        .sum::<u64>(),
                    n + 3,
                )
            });
        assert!(
            count > 150 && total < 28 * count,
            "motion frame {tick}: {total} / {count}"
        );
        if let Some(dir) = std::env::var_os("OMV_MOTION_FIXTURE_DIR") {
            image::save_buffer(
                std::path::Path::new(&dir).join(format!("weave-lens-{tick}.png")),
                &want,
                320,
                320,
                image::ColorType::Rgba8,
            )
            .unwrap();
        }
    }
}

#[test]
#[ignore = "requires GPU and FFmpeg"]
fn paper_and_twist_export_the_same_folded_frames_after_split() {
    use crate::motion::{Cue, Curve, Effect};
    use crate::project::{Aspect, Layer, TextAnim};
    let mut p = Project {
        duration: 2.,
        export: ExportSettings {
            format: Format::WebM,
            aspect: Aspect::Square,
            ..es_mp4(320, 16)
        },
        ..Default::default()
    };
    p.background.map = false;
    p.background.color = [82, 100, 120, 255];
    let mut title = Layer::new_title("PAPER".into(), [0.51, 0.52], 0.);
    if let Layer::Title {
        size,
        anim,
        end,
        color,
        ..
    } = &mut title
    {
        *size = 195.;
        *anim = TextAnim::None;
        *end = 2.;
        *color = [245, 214, 152, 255];
    }
    p.insert_layer(0, title, Default::default());
    let original = p.clone();
    let cue = |effect| Cue {
        effect,
        duration: 0.9375,
        curve: Curve::Linear,
        ..Default::default()
    };
    p.meta_mut(0).motion.entrance = Some(cue(Effect::PopupPaper));
    p.meta_mut(0).motion.exit = Some(cue(Effect::Twist));
    let mut cut = p.clone();
    assert!(crate::timeline::split_layer(&mut cut, 0, 0.25));
    let cut: Project = serde_json::from_slice(&serde_json::to_vec(&cut).unwrap()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let tiles = TileCache::without_workers(dir.path().join("tiles"));
    let rs = test_rs();
    let mut gpu = Gpu::new(&rs, [320, 320], &p);
    let cancel = AtomicBool::new(false);
    let mut render = |p: &Project, t| {
        render_frame(&mut gpu, p, t, 16, 1, &tiles, &cancel)
            .unwrap()
            .0
    };
    let still = render(&original, 1.);
    assert!(still == render(&p, 1.));
    let frames = [7, 25].map(|frame| {
        let t = frame as f32 / 16.;
        let pixels = render(&p, t);
        assert!(pixels == render(&cut, t));
        assert!(pixels == render(&p, t));
        assert!(pixels != still);
        let sign = |p: &[u8]| p[0] > p[2].saturating_add(20);
        let visible = pixels
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| sign(*p))
            .count();
        assert!(visible > 70, "frame {frame}: {visible} art pixels");
        (frame, pixels)
    });
    let no_shadow = {
        let mut alt = p.clone();
        alt.meta_mut(0)
            .motion
            .entrance
            .as_mut()
            .unwrap()
            .paper
            .shadow = 0.;
        render(&alt, 7. / 16.)
    };
    let darkened = frames[0]
        .1
        .as_chunks::<4>()
        .0
        .iter()
        .zip(no_shadow.as_chunks::<4>().0)
        .filter(|(a, b)| a[2].saturating_add(5) < b[2])
        .count();
    assert!(darkened > 100);
    let mut no_creases = p.clone();
    no_creases
        .meta_mut(0)
        .motion
        .entrance
        .as_mut()
        .unwrap()
        .paper
        .creases = false;
    assert!(frames[0].1 != render(&no_creases, 7. / 16.));
    let mut light_back = p.clone();
    light_back
        .meta_mut(0)
        .motion
        .exit
        .as_mut()
        .unwrap()
        .twist
        .darkness = 0.;
    assert!(frames[1].1 != render(&light_back, 25. / 16.));
    let output = dir.path().join("paper-twist.webm");
    run(&cut, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let decoded = decoded_rgba(&output);
    assert_eq!(decoded.len(), 32 * still.len());
    for (frame, want) in frames {
        let actual = &decoded[frame * want.len()..(frame + 1) * want.len()];
        let (total, count) = want
            .as_chunks::<4>()
            .0
            .iter()
            .zip(actual.as_chunks::<4>().0)
            .filter(|(p, _)| p[0] > p[2].saturating_add(20))
            .fold((0u64, 0), |(sum, n), (a, b)| {
                (
                    sum + a[..3]
                        .iter()
                        .zip(&b[..3])
                        .map(|(a, b)| u64::from(a.abs_diff(*b)))
                        .sum::<u64>(),
                    n + 3,
                )
            });
        assert!(total < 25 * count, "fold frame {frame}: {total} / {count}");
        if let Some(dir) = std::env::var_os("OMV_MOTION_FIXTURE_DIR") {
            image::save_buffer(
                std::path::Path::new(&dir).join(format!("paper-twist-{frame}.png")),
                &want,
                320,
                320,
                image::ColorType::Rgba8,
            )
            .unwrap();
        }
    }
}

#[test]
#[ignore = "requires GPU and FFmpeg"]
fn polarized_and_ribbon_retain_clock_and_match_encoded_frames() {
    use crate::motion::{Cue, Curve, Effect};
    use crate::project::{Aspect, Layer, TextAnim};
    let mut p = Project {
        duration: 2.,
        export: ExportSettings {
            format: Format::WebM,
            aspect: Aspect::Square,
            ..es_mp4(320, 16)
        },
        ..Default::default()
    };
    p.background.map = false;
    p.background.color = [12, 17, 24, 255];
    let mut title = Layer::new_title("Rainbows".into(), [0.52, 0.52], 0.);
    if let Layer::Title {
        size,
        anim,
        end,
        color,
        ..
    } = &mut title
    {
        *size = 155.;
        *anim = TextAnim::None;
        *end = 2.;
        *color = [235, 228, 194, 255];
    }
    p.insert_layer(0, title, Default::default());
    let original = p.clone();
    let cue = |effect| Cue {
        effect,
        duration: 0.875,
        curve: Curve::Linear,
        ..Default::default()
    };
    p.meta_mut(0).motion.entrance = Some(cue(Effect::Polarized));
    p.meta_mut(0).motion.exit = Some(cue(Effect::Ribbon));
    let mut cut = p.clone();
    assert!(crate::timeline::split_layer(&mut cut, 0, 0.25));
    let cut: Project = serde_json::from_slice(&serde_json::to_vec(&cut).unwrap()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let tiles = TileCache::without_workers(dir.path().join("tiles"));
    let rs = test_rs();
    let mut gpu = Gpu::new(&rs, [320, 320], &p);
    let cancel = AtomicBool::new(false);
    let mut render = |p, t| {
        render_frame(&mut gpu, p, t, 16, 1, &tiles, &cancel)
            .unwrap()
            .0
    };
    let still = render(&original, 1.);
    assert!(still == render(&p, 1.));
    let frames = [7, 25].map(|tick| {
        let t = tick as f32 / 16.;
        let image = render(&p, t);
        assert!(image == render(&cut, t));
        assert!(image == render(&p, t));
        assert!(image != still);
        let drawn = image
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[0] > 28 || p[1] > 29 || p[2] > 32)
            .count();
        assert!(drawn > 40);
        (tick, image)
    });
    assert_eq!(render(&p, 0.), {
        let mut hidden = p.clone();
        hidden.meta_mut(0).hidden = true;
        render(&hidden, 0.)
    });
    let output = dir.path().join("polarized-ribbon.webm");
    run(&cut, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let decoded = decoded_rgba(&output);
    assert_eq!(decoded.len(), 32 * still.len());
    for (tick, want) in frames {
        let actual = &decoded[tick * want.len()..(tick + 1) * want.len()];
        let (total, count) = want
            .as_chunks::<4>()
            .0
            .iter()
            .zip(actual.as_chunks::<4>().0)
            .filter(|(p, _)| p[0] > 28 || p[1] > 29 || p[2] > 32)
            .fold((0u64, 0), |(sum, n), (a, b)| {
                (
                    sum + a[..3]
                        .iter()
                        .zip(&b[..3])
                        .map(|(a, b)| u64::from(a.abs_diff(*b)))
                        .sum::<u64>(),
                    n + 3,
                )
            });
        assert!(total < 26 * count, "motion frame {tick}: {total} / {count}");
        if let Some(dir) = std::env::var_os("OMV_MOTION_FIXTURE_DIR") {
            image::save_buffer(
                std::path::Path::new(&dir).join(format!("optical-ribbon-{tick}.png")),
                &want,
                320,
                320,
                image::ColorType::Rgba8,
            )
            .unwrap();
        }
    }
}

#[test]
#[ignore = "requires GPU and FFmpeg"]
fn dimension_and_snap_render_the_same_frames_after_split_and_export() {
    use crate::motion::{Cue, Curve, Effect};
    use crate::project::{Aspect, Layer, TextAnim};
    let mut p = Project {
        duration: 2.,
        export: ExportSettings {
            format: Format::WebM,
            aspect: Aspect::Square,
            ..es_mp4(320, 16)
        },
        ..Default::default()
    };
    p.background.map = false;
    p.background.color = [18, 27, 42, 255];
    let mut title = Layer::new_title("SNAP".into(), [0.50, 0.52], 0.);
    if let Layer::Title {
        size,
        anim,
        end,
        color,
        ..
    } = &mut title
    {
        *size = 192.;
        *anim = TextAnim::None;
        *end = 2.;
        *color = [232, 206, 138, 255];
    }
    p.insert_layer(0, title, Default::default());
    let original = p.clone();
    let cue = |effect| Cue {
        effect,
        duration: 0.9375,
        curve: Curve::Linear,
        ..Default::default()
    };
    p.meta_mut(0).motion.entrance = Some(cue(Effect::Dimension));
    p.meta_mut(0).motion.exit = Some(cue(Effect::MagneticSnap));
    let dimension = &mut p.meta_mut(0).motion.entrance.as_mut().unwrap().dimension;
    dimension.width = "12.5 m".into();
    dimension.height = "4 m".into();
    let mut cut = p.clone();
    assert!(crate::timeline::split_layer(&mut cut, 0, 0.25));
    let cut: Project = serde_json::from_slice(&serde_json::to_vec(&cut).unwrap()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let tiles = TileCache::without_workers(dir.path().join("tiles"));
    let rs = test_rs();
    let mut gpu = Gpu::new(&rs, [320, 320], &p);
    let cancel = AtomicBool::new(false);
    let mut render = |p: &Project, t| {
        render_frame(&mut gpu, p, t, 16, 1, &tiles, &cancel)
            .unwrap()
            .0
    };
    let still = render(&original, 1.);
    assert!(still == render(&p, 1.));
    let frames = [3, 29].map(|tick| {
        let time = tick as f32 / 16.;
        let pixels = render(&p, time);
        assert!(pixels == render(&cut, time));
        assert!(pixels == render(&p, time));
        let changed = pixels
            .as_chunks::<4>()
            .0
            .iter()
            .zip(still.as_chunks::<4>().0)
            .filter(|(a, b)| a[0].abs_diff(b[0]) > 33 || a[2].abs_diff(b[2]) > 33)
            .count();
        assert!(changed > 100);
        (tick, pixels)
    });
    let cyan = |pixel: &[u8; 4]| pixel[2] > 140 && pixel[1] > 140 && pixel[0] < 135;
    assert!(
        frames[0]
            .1
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| cyan(p))
            .count()
            > 12
    );
    let mut settings = p.clone();
    let dimension = &mut settings
        .meta_mut(0)
        .motion
        .entrance
        .as_mut()
        .unwrap()
        .dimension;
    dimension.color = crate::motion::dimension::MeasureColor::Purple;
    dimension.corners = false;
    dimension.width = "27 m".into();
    assert!(frames[0].1 != render(&settings, 3. / 16.));
    let snap = &mut settings.meta_mut(0).motion.exit.as_mut().unwrap().snap;
    snap.offset = 2.;
    snap.max_parts = 1;
    assert!(frames[1].1 != render(&settings, 29. / 16.));
    let output = dir.path().join("dimension-snap.webm");
    run(&cut, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let decoded = decoded_rgba(&output);
    assert_eq!(decoded.len(), 32 * still.len());
    for (tick, want) in frames {
        let actual = &decoded[tick * want.len()..(tick + 1) * want.len()];
        let (total, count) = want
            .as_chunks::<4>()
            .0
            .iter()
            .zip(actual.as_chunks::<4>().0)
            .filter(|(p, _)| p[0] > 46 || p[2] > 66)
            .fold((0u64, 0), |(sum, n), (a, b)| {
                (
                    sum + a[..3]
                        .iter()
                        .zip(&b[..3])
                        .map(|(a, b)| u64::from(a.abs_diff(*b)))
                        .sum::<u64>(),
                    n + 3,
                )
            });
        assert!(
            count > 150 && total < 28 * count,
            "motion frame {tick}: {total} / {count}"
        );
        if let Some(dir) = std::env::var_os("OMV_MOTION_FIXTURE_DIR") {
            image::save_buffer(
                std::path::Path::new(&dir).join(format!("dimension-snap-{tick}.png")),
                &want,
                320,
                320,
                image::ColorType::Rgba8,
            )
            .unwrap();
        }
    }
}

#[test]
#[ignore = "requires GPU and FFmpeg"]
fn film_burn_and_wave_warp_match_preview_cuts_and_encoded_frames() {
    use crate::motion::{Cue, Curve, Effect};
    use crate::project::{Aspect, Layer, TextAnim};
    let mut p = Project {
        duration: 2.,
        export: ExportSettings {
            format: Format::WebM,
            aspect: Aspect::Square,
            ..es_mp4(320, 16)
        },
        ..Default::default()
    };
    p.background.map = false;
    p.background.color = [18, 27, 42, 255];
    let mut title = Layer::new_title("FILM".into(), [0.50, 0.52], 0.);
    if let Layer::Title {
        size,
        anim,
        end,
        color,
        ..
    } = &mut title
    {
        *size = 192.;
        *anim = TextAnim::None;
        *end = 2.;
        *color = [232, 206, 138, 255];
    }
    p.insert_layer(0, title, Default::default());
    let original = p.clone();
    let cue = |effect| Cue {
        effect,
        duration: 0.9375,
        curve: Curve::Linear,
        ..Default::default()
    };
    p.meta_mut(0).motion.entrance = Some(cue(Effect::FilmBurn));
    p.meta_mut(0).motion.exit = Some(cue(Effect::WaveWarp));
    let burn = &mut p.meta_mut(0).motion.entrance.as_mut().unwrap().burn;
    burn.origin = crate::motion::burn::Origin::Corner;
    burn.brightness = 1.4;
    let wave = &mut p.meta_mut(0).motion.exit.as_mut().unwrap().wave;
    wave.amplitude = 0.4;
    wave.pin = crate::motion::sections::WavePin::Leading;
    let mut cut = p.clone();
    assert!(crate::timeline::split_layer(&mut cut, 0, 0.25));
    let cut: Project = serde_json::from_slice(&serde_json::to_vec(&cut).unwrap()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let tiles = TileCache::without_workers(dir.path().join("tiles"));
    let rs = test_rs();
    let mut gpu = Gpu::new(&rs, [320, 320], &p);
    let cancel = AtomicBool::new(false);
    let mut render = |p: &Project, t| {
        render_frame(&mut gpu, p, t, 16, 1, &tiles, &cancel)
            .unwrap()
            .0
    };
    let still = render(&original, 1.);
    assert!(still == render(&p, 1.));
    let frames = [9, 27].map(|tick| {
        let time = tick as f32 / 16.;
        let pixels = render(&p, time);
        assert!(pixels == render(&cut, time));
        assert!(pixels == render(&p, time));
        let changed = pixels
            .as_chunks::<4>()
            .0
            .iter()
            .zip(still.as_chunks::<4>().0)
            .filter(|(a, b)| a[0].abs_diff(b[0]) > 33 || a[2].abs_diff(b[2]) > 33)
            .count();
        assert!(changed > 100);
        (tick, pixels)
    });
    let mut settings = p.clone();
    let burn = &mut settings.meta_mut(0).motion.entrance.as_mut().unwrap().burn;
    burn.flame = crate::motion::burn::Flame::Violet;
    assert!(frames[0].1 != render(&settings, 9. / 16.));
    let wave = &mut settings.meta_mut(0).motion.exit.as_mut().unwrap().wave;
    wave.axis = crate::motion::press::LensAxis::Vertical;
    wave.pin = crate::motion::sections::WavePin::Trailing;
    assert!(frames[1].1 != render(&settings, 27. / 16.));
    let output = dir.path().join("burn-wave.webm");
    run(&cut, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let decoded = decoded_rgba(&output);
    assert_eq!(decoded.len(), 32 * still.len());
    for (tick, want) in frames {
        let actual = &decoded[tick * want.len()..(tick + 1) * want.len()];
        let (total, count) = want
            .as_chunks::<4>()
            .0
            .iter()
            .zip(actual.as_chunks::<4>().0)
            .filter(|(p, _)| p[0] > 46 || p[2] > 66)
            .fold((0u64, 0), |(sum, n), (a, b)| {
                (
                    sum + a[..3]
                        .iter()
                        .zip(&b[..3])
                        .map(|(a, b)| u64::from(a.abs_diff(*b)))
                        .sum::<u64>(),
                    n + 3,
                )
            });
        assert!(
            count > 150 && total < 28 * count,
            "motion frame {tick}: {total} / {count}"
        );
        if let Some(dir) = std::env::var_os("OMV_MOTION_FIXTURE_DIR") {
            image::save_buffer(
                std::path::Path::new(&dir).join(format!("burn-wave-{tick}.png")),
                &want,
                320,
                320,
                image::ColorType::Rgba8,
            )
            .unwrap();
        }
    }
}

#[test]
#[ignore = "requires GPU"]
fn film_burn_and_wave_warp_preserve_photo_alpha_and_source_detail() {
    use crate::motion::{Cue, Curve, Effect, Motion, burn::Flame, photo::Cache};
    use base64::Engine as _;
    use egui::{Color32, Pos2, Rect, pos2, vec2};
    let image = image::RgbaImage::from_fn(160, 80, |x, y| {
        image::Rgba([
            if x < 50 { 180 } else { 12 },
            18,
            23,
            if (74..84).contains(&x) && (24..56).contains(&y) {
                0
            } else {
                255
            },
        ])
    });
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(image.clone())
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
    let encoded = base64::engine::general_purpose::STANDARD.encode(bytes.into_inner());
    let rs = test_rs();
    let mut gpu = Gpu::new(&rs, [200, 140], &Project::default());
    let photo = gpu.ctx.load_texture(
        "burn and wave with cutout",
        egui::ColorImage::from_rgba_unmultiplied([160, 80], image.as_raw()),
        egui::TextureOptions::LINEAR,
    );
    let mut maps = Cache::default();
    let matte = maps.for_photo(&gpu.ctx, photo.id(), &encoded, false, false);
    let rect = Rect::from_min_size(pos2(20., 30.), vec2(160., 80.));
    let mut cue = Cue {
        effect: Effect::FilmBurn,
        curve: Curve::Linear,
        duration: 1.,
        ..Default::default()
    };
    cue.burn.raggedness = 0.;
    let mut render = |cue: &Cue, t| {
        let motion = Motion {
            entrance: Some(cue.clone()),
            exit: None,
        }
        .sample([0., 1.], t);
        gpu.render(|p, v, _| {
            p.rect_filled(v, 0., Color32::BLACK);
            let hit = motion.paint(p, v, Some(rect.left_center()), matte, |p| {
                p.image(
                    photo.id(),
                    rect,
                    Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                    Color32::WHITE,
                );
                Some(rect)
            });
            assert!(!hit.failed);
        })
        .unwrap()
    };
    let at = |frame: &[u8], x: usize, y: usize| {
        let i = (200 * y + x) * 4;
        <[u8; 3]>::try_from(&frame[i..i + 3]).unwrap()
    };
    let mut colours = Vec::new();
    for flame in [Flame::Real, Flame::Cyan, Flame::Green, Flame::Violet] {
        cue.burn.flame = flame;
        let heat = render(&cue, 0.51);
        assert_eq!(at(&heat, 98, 70), [0; 3], "{flame:?}");
        assert_eq!(at(&heat, 40, 45), [180, 18, 23]);
        assert_eq!(at(&heat, 150, 45), [0; 3]);
        let edge = at(&heat, 97, 45);
        assert!(
            !colours.contains(&edge),
            "{flame:?} {edge:?} after {colours:?}"
        );
        colours.push(edge);
    }
    cue.burn.brightness = 0.;
    assert_eq!(at(&render(&cue, 0.51), 97, 45), [12, 18, 23]);
    cue.effect = Effect::WaveWarp;
    cue.wave.amplitude = 0.45;
    let moved = render(&cue, 0.3);
    assert_eq!(at(&moved, 98, 70), [0; 3]);
    assert_eq!(at(&moved, 38, 70), [180, 18, 23]);
    assert_eq!(at(&moved, 138, 70), [12, 18, 23]);
    let still = render(&cue, 1.);
    assert!(moved != still && moved == render(&cue, 0.3));
}

#[test]
#[ignore = "requires GPU and FFmpeg"]
fn light_rays_and_page_turn_match_cuts_and_encoded_frames() {
    use crate::motion::{Cue, Curve, Effect};
    use crate::project::{Aspect, Layer, TextAnim};
    let mut p = Project {
        duration: 2.,
        export: ExportSettings {
            format: Format::WebM,
            aspect: Aspect::Square,
            ..es_mp4(320, 16)
        },
        ..Default::default()
    };
    p.background.map = false;
    p.background.color = [18, 27, 42, 255];
    let mut title = Layer::new_title("TURN".into(), [0.50, 0.52], 0.);
    if let Layer::Title {
        size,
        anim,
        end,
        color,
        ..
    } = &mut title
    {
        *size = 192.;
        *anim = TextAnim::None;
        *end = 2.;
        *color = [232, 206, 138, 255];
    }
    p.insert_layer(0, title, Default::default());
    let original = p.clone();
    let cue = |effect| Cue {
        effect,
        duration: 0.9375,
        curve: Curve::Linear,
        ..Default::default()
    };
    p.meta_mut(0).motion.entrance = Some(cue(Effect::LightRays));
    p.meta_mut(0).motion.exit = Some(cue(Effect::PageTurn));
    let rays = &mut p.meta_mut(0).motion.entrance.as_mut().unwrap().rays;
    rays.brightness = 1.6;
    rays.length = 0.85;
    let page = &mut p.meta_mut(0).motion.exit.as_mut().unwrap().page;
    page.origin = crate::motion::page::Origin::BottomLeft;
    page.back = crate::motion::page::Back::Gold;
    let mut cut = p.clone();
    assert!(crate::timeline::split_layer(&mut cut, 0, 0.25));
    let cut: Project = serde_json::from_slice(&serde_json::to_vec(&cut).unwrap()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let tiles = TileCache::without_workers(dir.path().join("tiles"));
    let rs = test_rs();
    let mut gpu = Gpu::new(&rs, [320, 320], &p);
    let cancel = AtomicBool::new(false);
    let mut render = |p: &Project, t| {
        render_frame(&mut gpu, p, t, 16, 1, &tiles, &cancel)
            .unwrap()
            .0
    };
    let still = render(&original, 1.);
    assert!(still == render(&p, 1.));
    let frames = [7, 26].map(|tick| {
        let time = tick as f32 / 16.;
        let pixels = render(&p, time);
        assert!(pixels == render(&cut, time));
        assert!(pixels == render(&p, time));
        let changed = pixels
            .as_chunks::<4>()
            .0
            .iter()
            .zip(still.as_chunks::<4>().0)
            .filter(|(a, b)| a[0].abs_diff(b[0]) > 33 || a[2].abs_diff(b[2]) > 33)
            .count();
        assert!(changed > 100);
        (tick, pixels)
    });
    let mut settings = p.clone();
    settings
        .meta_mut(0)
        .motion
        .entrance
        .as_mut()
        .unwrap()
        .rays
        .brightness = 0.;
    assert!(render(&settings, 7. / 16.) == render(&original, 7. / 16.));
    let page = &mut settings.meta_mut(0).motion.exit.as_mut().unwrap().page;
    page.angle = 16;
    page.back = crate::motion::page::Back::Cyan;
    assert!(frames[1].1 != render(&settings, 26. / 16.));
    let output = dir.path().join("rays-page.webm");
    run(&cut, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let decoded = decoded_rgba(&output);
    assert_eq!(decoded.len(), 32 * still.len());
    for (tick, want) in frames {
        let actual = &decoded[tick * want.len()..(tick + 1) * want.len()];
        let (total, count) = want
            .as_chunks::<4>()
            .0
            .iter()
            .zip(actual.as_chunks::<4>().0)
            .filter(|(p, _)| p[0] > 46 || p[2] > 66)
            .fold((0u64, 0), |(sum, n), (a, b)| {
                (
                    sum + a[..3]
                        .iter()
                        .zip(&b[..3])
                        .map(|(a, b)| u64::from(a.abs_diff(*b)))
                        .sum::<u64>(),
                    n + 3,
                )
            });
        assert!(
            count > 150 && total < 28 * count,
            "motion frame {tick}: {total} / {count}"
        );
        if let Some(dir) = std::env::var_os("OMV_MOTION_FIXTURE_DIR") {
            image::save_buffer(
                std::path::Path::new(&dir).join(format!("rays-page-{tick}.png")),
                &want,
                320,
                320,
                image::ColorType::Rgba8,
            )
            .unwrap();
        }
    }
}

#[test]
#[ignore = "requires GPU"]
fn light_rays_follow_photo_brightness_and_page_back_keeps_its_cutout() {
    use crate::motion::{Cue, Curve, Effect, Motion, page::Back, photo::Cache, rays::Spread};
    use base64::Engine as _;
    use egui::{Color32, Pos2, Rect, pos2, vec2};
    let image = image::RgbaImage::from_fn(160, 80, |x, y| {
        if (110..140).contains(&x) && (25..55).contains(&y) {
            image::Rgba([0, 0, 0, 0])
        } else if x < 94 {
            image::Rgba([14, 40, 100, 255])
        } else if y < 24 {
            image::Rgba([238, 208, 75, 255])
        } else {
            image::Rgba([19, 18, 24, 255])
        }
    });
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(image.clone())
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
    let encoded = base64::engine::general_purpose::STANDARD.encode(bytes.into_inner());
    let rs = test_rs();
    let mut gpu = Gpu::new(&rs, [220, 140], &Project::default());
    let photo = gpu.ctx.load_texture(
        "rays and folded photo",
        egui::ColorImage::from_rgba_unmultiplied([160, 80], image.as_raw()),
        egui::TextureOptions::LINEAR,
    );
    let mut maps = Cache::default();
    let matte = maps.for_photo(&gpu.ctx, photo.id(), &encoded, false, true);
    let rect = Rect::from_min_size(pos2(20., 30.), vec2(160., 80.));
    let mut cue = Cue {
        effect: Effect::LightRays,
        duration: 1.,
        curve: Curve::Linear,
        ..Default::default()
    };
    cue.rays.spread = Spread::Directional;
    cue.rays.length = 0.15;
    let mut render = |cue: &Cue, t| {
        let sample = Motion {
            entrance: Some(cue.clone()),
            exit: None,
        }
        .sample([0., 1.], t);
        gpu.render(|p, v, _| {
            p.rect_filled(v, 0., Color32::BLACK);
            let hit = sample.paint(p, v, None, matte, |p| {
                p.image(
                    photo.id(),
                    rect,
                    Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                    Color32::WHITE,
                );
                Some(rect)
            });
            assert!(!hit.failed);
        })
        .unwrap()
    };
    let at = |frame: &[u8], x: usize, y: usize| {
        let i = (220 * y + x) * 4;
        <[u8; 3]>::try_from(&frame[i..i + 3]).unwrap()
    };
    let right = render(&cue, 0.5);
    assert!(at(&right, 183, 44)[0] > at(&right, 183, 92)[0] + 30);
    assert_eq!(at(&right, 16, 44), [0; 3]);
    assert_eq!(at(&right, 146, 70), [0; 3]);
    cue.rays.direction = 180;
    let left = render(&cue, 0.5);
    assert!(at(&left, 16, 45)[2] > 5);
    assert_eq!(at(&left, 183, 44), [0; 3]);

    cue.effect = Effect::PageTurn;
    cue.page.back = Back::Gold;
    cue.page.shading = 0.;
    let unlit = render(&cue, 0.5);
    assert_eq!(at(&unlit, 75, 68), [14, 40, 100]);
    assert_eq!(at(&unlit, 75, 47), [243, 198, 90]);
    cue.page.shading = 1.;
    let shaded = render(&cue, 0.5);
    assert!(shaded != unlit && shaded == render(&cue, 0.5));
}

#[test]
#[ignore = "requires GPU and FFmpeg"]
fn slide_bend_and_colour_shards_match_cuts_and_encoded_frames() {
    use crate::motion::{Cue, Curve, Effect};
    use crate::project::{Aspect, Layer, TextAnim};
    let mut p = Project {
        duration: 2.,
        export: ExportSettings {
            format: Format::WebM,
            aspect: Aspect::Square,
            ..es_mp4(320, 16)
        },
        ..Default::default()
    };
    p.background.map = false;
    p.background.color = [18, 27, 42, 255];
    let mut title = Layer::new_title("SHARDS".into(), [0.50, 0.52], 0.);
    if let Layer::Title {
        size,
        anim,
        end,
        color,
        ..
    } = &mut title
    {
        *size = 192.;
        *anim = TextAnim::None;
        *end = 2.;
        *color = [232, 206, 138, 255];
    }
    p.insert_layer(0, title, Default::default());
    let original = p.clone();
    let cue = |effect| Cue {
        effect,
        duration: 0.9375,
        curve: Curve::Linear,
        ..Default::default()
    };
    p.meta_mut(0).motion.entrance = Some(cue(Effect::SlideBend));
    p.meta_mut(0).motion.exit = Some(cue(Effect::ColourShards));
    let bend = &mut p.meta_mut(0).motion.entrance.as_mut().unwrap().bend;
    bend.strength = 1.35;
    let shards = &mut p.meta_mut(0).motion.exit.as_mut().unwrap().shards;
    shards.spread = 0.8;
    shards.count = 42;
    let mut cut = p.clone();
    assert!(crate::timeline::split_layer(&mut cut, 0, 0.25));
    let cut: Project = serde_json::from_slice(&serde_json::to_vec(&cut).unwrap()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let tiles = TileCache::without_workers(dir.path().join("tiles"));
    let rs = test_rs();
    let mut gpu = Gpu::new(&rs, [320, 320], &p);
    let cancel = AtomicBool::new(false);
    let mut render = |p: &Project, t| {
        render_frame(&mut gpu, p, t, 16, 1, &tiles, &cancel)
            .unwrap()
            .0
    };
    let still = render(&original, 1.);
    assert!(still == render(&p, 1.));
    let frames = [7, 25].map(|tick| {
        let time = tick as f32 / 16.;
        let pixels = render(&p, time);
        assert!(pixels == render(&cut, time));
        assert!(pixels == render(&p, time));
        let changed = pixels
            .as_chunks::<4>()
            .0
            .iter()
            .zip(still.as_chunks::<4>().0)
            .filter(|(a, b)| a[0].abs_diff(b[0]) > 33 || a[2].abs_diff(b[2]) > 33)
            .count();
        assert!(changed > 100);
        (tick, pixels)
    });
    let mut settings = p.clone();
    settings
        .meta_mut(0)
        .motion
        .entrance
        .as_mut()
        .unwrap()
        .bend
        .strength = 0.;
    assert!(frames[0].1 != render(&settings, 7. / 16.));
    assert!(render(&settings, 11. / 16.) == render(&original, 11. / 16.));
    let shards = &mut settings.meta_mut(0).motion.exit.as_mut().unwrap().shards;
    shards.spread = 1.5;
    shards.count = 77;
    assert!(frames[1].1 != render(&settings, 25. / 16.));
    let output = dir.path().join("bend-shards.webm");
    run(&cut, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let decoded = decoded_rgba(&output);
    assert_eq!(decoded.len(), 32 * still.len());
    for (tick, want) in frames {
        let actual = &decoded[tick * want.len()..(tick + 1) * want.len()];
        let (total, count) = want
            .as_chunks::<4>()
            .0
            .iter()
            .zip(actual.as_chunks::<4>().0)
            .filter(|(p, _)| p[0] > 46 || p[2] > 66)
            .fold((0u64, 0), |(sum, n), (a, b)| {
                (
                    sum + a[..3]
                        .iter()
                        .zip(&b[..3])
                        .map(|(a, b)| u64::from(a.abs_diff(*b)))
                        .sum::<u64>(),
                    n + 3,
                )
            });
        assert!(
            count > 150 && total < 28 * count,
            "motion frame {tick}: {total} / {count}"
        );
        if let Some(dir) = std::env::var_os("OMV_MOTION_FIXTURE_DIR") {
            image::save_buffer(
                std::path::Path::new(&dir).join(format!("bend-shards-{tick}.png")),
                &want,
                320,
                320,
                image::ColorType::Rgba8,
            )
            .unwrap();
        }
    }
}

#[test]
#[ignore = "requires GPU"]
fn colour_shard_flashes_and_slide_bend_keep_photo_cutouts() {
    use crate::motion::{Cue, Curve, Effect, Motion, photo::Cache};
    use base64::Engine as _;
    use egui::{Color32, Pos2, Rect, pos2, vec2};
    let image = image::RgbaImage::from_fn(160, 80, |x, y| {
        if (65..95).contains(&x) && (27..53).contains(&y) {
            image::Rgba([0, 0, 0, 0])
        } else {
            image::Rgba([24, 24, 24, 255])
        }
    });
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(image.clone())
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
    let encoded = base64::engine::general_purpose::STANDARD.encode(bytes.into_inner());
    let rs = test_rs();
    let mut gpu = Gpu::new(&rs, [220, 140], &Project::default());
    let photo = gpu.ctx.load_texture(
        "bend and shards cutout",
        egui::ColorImage::from_rgba_unmultiplied([160, 80], image.as_raw()),
        egui::TextureOptions::LINEAR,
    );
    let mut maps = Cache::default();
    let matte = maps.for_photo(&gpu.ctx, photo.id(), &encoded, false, false);
    let rect = Rect::from_min_size(pos2(30., 30.), vec2(160., 80.));
    let mut cue = Cue {
        effect: Effect::ColourShards,
        duration: 1.,
        curve: Curve::Linear,
        ..Default::default()
    };
    cue.shards.spread = 0.;
    let mut render = |cue: &Cue, t| {
        let sample = Motion {
            entrance: Some(cue.clone()),
            exit: None,
        }
        .sample([0., 1.], t);
        gpu.render(|p, v, _| {
            p.rect_filled(v, 0., Color32::BLACK);
            let hit = sample.paint(p, v, None, matte, |p| {
                p.image(
                    photo.id(),
                    rect,
                    Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                    Color32::WHITE,
                );
                Some(rect)
            });
            assert!(!hit.failed);
        })
        .unwrap()
    };
    let at = |frame: &[u8], x: usize, y: usize| {
        let i = (220 * y + x) * 4;
        <[u8; 3]>::try_from(&frame[i..i + 3]).unwrap()
    };
    let flash = render(&cue, 0.59);
    let mut hues = std::collections::HashSet::new();
    for pixel in flash.as_chunks::<4>().0 {
        if pixel[0].abs_diff(pixel[2]) > 60 {
            hues.insert([pixel[0], pixel[1], pixel[2]]);
        }
    }
    assert!(hues.len() >= 5, "{hues:?}");
    assert_eq!(at(&flash, 110, 70), [0; 3]);
    assert_eq!(at(&render(&cue, 0.99), 90, 45), [24; 3]);
    cue.effect = Effect::SlideBend;
    let warped = render(&cue, 0.59);
    assert_eq!(at(&warped, 110, 70), [0; 3]);
    assert_eq!(at(&warped, 66, 70), [24; 3]);
    assert!(warped != render(&cue, 1.) && warped == render(&cue, 0.59));
}

#[test]
#[ignore = "requires GPU and FFmpeg"]
fn scatter_and_shatter_match_preview_cuts_and_encoded_frames() {
    use crate::motion::{Cue, Curve, Effect};
    use crate::project::{Aspect, Layer, TextAnim};
    let mut p = Project {
        duration: 2.,
        export: ExportSettings {
            format: Format::WebM,
            aspect: Aspect::Square,
            ..es_mp4(320, 16)
        },
        ..Default::default()
    };
    p.background.map = false;
    p.background.color = [18, 27, 42, 255];
    let mut title = Layer::new_title("GLASS".into(), [0.50, 0.52], 0.);
    if let Layer::Title {
        size,
        anim,
        end,
        color,
        ..
    } = &mut title
    {
        *size = 192.;
        *anim = TextAnim::None;
        *end = 2.;
        *color = [232, 206, 138, 255];
    }
    p.insert_layer(0, title, Default::default());
    let original = p.clone();
    let cue = |effect| Cue {
        effect,
        duration: 0.9375,
        curve: Curve::Linear,
        ..Default::default()
    };
    p.meta_mut(0).motion.entrance = Some(cue(Effect::ParticleScatter));
    p.meta_mut(0).motion.exit = Some(cue(Effect::GlassShatter));
    let scatter = &mut p.meta_mut(0).motion.entrance.as_mut().unwrap().scatter;
    scatter.size = 6;
    scatter.spread = 0.9;
    let shatter = &mut p.meta_mut(0).motion.exit.as_mut().unwrap().shatter;
    shatter.count = 42;
    shatter.edges = true;
    let mut cut = p.clone();
    assert!(crate::timeline::split_layer(&mut cut, 0, 0.25));
    let cut: Project = serde_json::from_slice(&serde_json::to_vec(&cut).unwrap()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let tiles = TileCache::without_workers(dir.path().join("tiles"));
    let rs = test_rs();
    let mut gpu = Gpu::new(&rs, [320, 320], &p);
    let cancel = AtomicBool::new(false);
    let mut render = |p: &Project, t| {
        render_frame(&mut gpu, p, t, 16, 1, &tiles, &cancel)
            .unwrap()
            .0
    };
    let still = render(&original, 1.);
    assert!(still == render(&p, 1.));
    let frames = [5, 26].map(|tick| {
        let time = tick as f32 / 16.;
        let pixels = render(&p, time);
        assert!(pixels == render(&cut, time));
        assert!(pixels == render(&p, time));
        let changed = pixels
            .as_chunks::<4>()
            .0
            .iter()
            .zip(still.as_chunks::<4>().0)
            .filter(|(a, b)| a[0].abs_diff(b[0]) > 33 || a[2].abs_diff(b[2]) > 33)
            .count();
        assert!(changed > 100);
        (tick, pixels)
    });
    let mut settings = p.clone();
    let scatter = &mut settings
        .meta_mut(0)
        .motion
        .entrance
        .as_mut()
        .unwrap()
        .scatter;
    scatter.size = 13;
    assert!(frames[0].1 != render(&settings, 5. / 16.));
    let shatter = &mut settings.meta_mut(0).motion.exit.as_mut().unwrap().shatter;
    shatter.edges = false;
    assert!(frames[1].1 != render(&settings, 26. / 16.));
    let output = dir.path().join("scatter-shatter.webm");
    run(&cut, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let decoded = decoded_rgba(&output);
    assert_eq!(decoded.len(), 32 * still.len());
    for (tick, want) in frames {
        let actual = &decoded[tick * want.len()..(tick + 1) * want.len()];
        let (total, count) = want
            .as_chunks::<4>()
            .0
            .iter()
            .zip(actual.as_chunks::<4>().0)
            .filter(|(p, _)| p[0] > 46 || p[2] > 66)
            .fold((0u64, 0), |(sum, n), (a, b)| {
                (
                    sum + a[..3]
                        .iter()
                        .zip(&b[..3])
                        .map(|(a, b)| u64::from(a.abs_diff(*b)))
                        .sum::<u64>(),
                    n + 3,
                )
            });
        assert!(
            count > 150 && total < 28 * count,
            "motion frame {tick}: {total} / {count}"
        );
        if let Some(dir) = std::env::var_os("OMV_MOTION_FIXTURE_DIR") {
            image::save_buffer(
                std::path::Path::new(&dir).join(format!("scatter-shatter-{tick}.png")),
                &want,
                320,
                320,
                image::ColorType::Rgba8,
            )
            .unwrap();
        }
    }
}

#[test]
#[ignore = "requires GPU"]
fn scatter_and_shatter_keep_photo_colours_and_transparent_cutouts() {
    use crate::motion::{Cue, Curve, Effect, Motion, photo::Cache};
    use base64::Engine as _;
    use egui::{Color32, Pos2, Rect, pos2, vec2};
    let image = image::RgbaImage::from_fn(160, 80, |x, y| {
        if (58..102).contains(&x) && (22..58).contains(&y) {
            image::Rgba([0, 0, 0, 0])
        } else if x < 80 {
            image::Rgba([210, 24, 40, 255])
        } else {
            image::Rgba([20, 180, 72, 255])
        }
    });
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(image.clone())
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
    let encoded = base64::engine::general_purpose::STANDARD.encode(bytes.into_inner());
    let rs = test_rs();
    let mut gpu = Gpu::new(&rs, [220, 140], &Project::default());
    let photo = gpu.ctx.load_texture(
        "scatter and shatter cutout",
        egui::ColorImage::from_rgba_unmultiplied([160, 80], image.as_raw()),
        egui::TextureOptions::LINEAR,
    );
    let mut maps = Cache::default();
    let matte = maps.for_photo(&gpu.ctx, photo.id(), &encoded, false, false);
    let rect = Rect::from_min_size(pos2(30., 30.), vec2(160., 80.));
    let mut cue = Cue {
        effect: Effect::ParticleScatter,
        duration: 1.,
        curve: Curve::Linear,
        ..Default::default()
    };
    cue.scatter.spread = 0.;
    cue.scatter.size = 14;
    let mut render = |cue: &Cue, t| {
        let sample = Motion {
            entrance: Some(cue.clone()),
            exit: None,
        }
        .sample([0., 1.], t);
        gpu.render(|p, v, _| {
            p.rect_filled(v, 0., Color32::BLACK);
            let hit = sample.paint(p, v, None, matte, |p| {
                p.image(
                    photo.id(),
                    rect,
                    Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                    Color32::WHITE,
                );
                Some(rect)
            });
            assert!(!hit.failed);
        })
        .unwrap()
    };
    let pixels = |f: &[u8], x: usize, y: usize| {
        let i = (220 * y + x) * 4;
        <[u8; 3]>::try_from(&f[i..i + 3]).unwrap()
    };
    let mid = render(&cue, 0.58);
    assert_eq!(pixels(&mid, 110, 70), [0; 3]);
    assert!(
        mid.as_chunks::<4>()
            .0
            .iter()
            .any(|p| p[0] > 160 && p[1] < 40)
    );
    assert!(
        mid.as_chunks::<4>()
            .0
            .iter()
            .any(|p| p[1] > 135 && p[0] < 40)
    );
    cue.scatter.spread = 1.5;
    assert!(mid != render(&cue, 0.58));
    cue.effect = Effect::GlassShatter;
    cue.shatter.spread = 0.;
    let no_edges = render(&cue, 0.64);
    cue.shatter.edges = true;
    let edges = render(&cue, 0.64);
    assert_eq!(pixels(&edges, 110, 70), [0; 3]);
    assert!(edges != no_edges && edges == render(&cue, 0.64));
    assert!(
        edges
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| p[0] == 210 && p[1] == 24)
    );
    assert!(
        edges
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| p[1] == 180 && p[0] == 20)
    );
}

#[test]
#[ignore = "requires GPU and FFmpeg"]
fn magic_trail_and_damage_match_preview_cuts_and_encoded_frames() {
    use crate::motion::{Cue, Curve, Effect};
    use crate::project::{Aspect, Layer, TextAnim};
    let mut p = Project {
        duration: 2.,
        export: ExportSettings {
            format: Format::WebM,
            aspect: Aspect::Square,
            ..es_mp4(320, 16)
        },
        ..Default::default()
    };
    p.background.map = false;
    p.background.color = [18, 27, 42, 255];
    let mut title = Layer::new_title("RUINS".into(), [0.50, 0.52], 0.);
    if let Layer::Title {
        size,
        anim,
        end,
        color,
        ..
    } = &mut title
    {
        *size = 192.;
        *anim = TextAnim::None;
        *end = 2.;
        *color = [232, 206, 138, 255];
    }
    p.insert_layer(0, title, Default::default());
    let original = p.clone();
    let cue = |effect| Cue {
        effect,
        duration: 0.9375,
        curve: Curve::Linear,
        ..Default::default()
    };
    p.meta_mut(0).motion.entrance = Some(cue(Effect::MagicTrail));
    p.meta_mut(0).motion.exit = Some(cue(Effect::DamageAgeing));
    let damage = &mut p.meta_mut(0).motion.exit.as_mut().unwrap().damage;
    damage.level = 1.;
    damage.material = crate::motion::damage::Material::Metal;
    damage.origin = crate::motion::damage::Origin::Even;
    damage.crumbs = false;
    let mut cut = p.clone();
    assert!(crate::timeline::split_layer(&mut cut, 0, 0.25));
    let cut: Project = serde_json::from_slice(&serde_json::to_vec(&cut).unwrap()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let tiles = TileCache::without_workers(dir.path().join("tiles"));
    let rs = test_rs();
    let mut gpu = Gpu::new(&rs, [320, 320], &p);
    let cancel = AtomicBool::new(false);
    let mut render = |p: &Project, t| {
        render_frame(&mut gpu, p, t, 16, 1, &tiles, &cancel)
            .unwrap()
            .0
    };
    let still = render(&original, 1.);
    assert!(still == render(&p, 1.));
    let frames = [9, 28].map(|tick| {
        let time = tick as f32 / 16.;
        let pixels = render(&p, time);
        assert!(pixels == render(&cut, time));
        assert!(pixels == render(&p, time));
        let changed = pixels
            .as_chunks::<4>()
            .0
            .iter()
            .zip(still.as_chunks::<4>().0)
            .filter(|(a, b)| a[0].abs_diff(b[0]) > 33 || a[2].abs_diff(b[2]) > 33)
            .count();
        assert!(changed > 100);
        (tick, pixels)
    });
    let mut settings = p.clone();
    settings.meta_mut(0).motion.entrance.as_mut().unwrap().trail =
        crate::motion::trail::Direction::BottomToTop;
    assert!(frames[0].1 != render(&settings, 9. / 16.));
    let damage = &mut settings.meta_mut(0).motion.exit.as_mut().unwrap().damage;
    damage.material = crate::motion::damage::Material::Wood;
    assert!(frames[1].1 != render(&settings, 28. / 16.));
    let output = dir.path().join("trail-damage.webm");
    run(&cut, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let decoded = decoded_rgba(&output);
    assert_eq!(decoded.len(), 32 * still.len());
    for (tick, want) in frames {
        let actual = &decoded[tick * want.len()..(tick + 1) * want.len()];
        let (total, count) = want
            .as_chunks::<4>()
            .0
            .iter()
            .zip(actual.as_chunks::<4>().0)
            .filter(|(p, _)| p[0] > 46 || p[2] > 66)
            .fold((0u64, 0), |(sum, n), (a, b)| {
                (
                    sum + a[..3]
                        .iter()
                        .zip(&b[..3])
                        .map(|(a, b)| u64::from(a.abs_diff(*b)))
                        .sum::<u64>(),
                    n + 3,
                )
            });
        assert!(
            count > 150 && total < 28 * count,
            "motion frame {tick}: {total} / {count}"
        );
        if let Some(dir) = std::env::var_os("OMV_MOTION_FIXTURE_DIR") {
            image::save_buffer(
                std::path::Path::new(&dir).join(format!("trail-damage-{tick}.png")),
                &want,
                320,
                320,
                image::ColorType::Rgba8,
            )
            .unwrap();
        }
    }
}

#[test]
#[ignore = "requires GPU"]
fn damage_preserves_photo_alpha_and_ages_in_the_reverse_of_restore() {
    use crate::motion::{
        Cue, Curve, Effect, Motion,
        damage::{Material, Origin},
        photo::Cache,
        trail,
    };
    use base64::Engine as _;
    use egui::{Color32, Pos2, Rect, pos2, vec2};
    let image = image::RgbaImage::from_fn(160, 90, |x, y| {
        if (60..102).contains(&x) && (22..65).contains(&y) {
            image::Rgba([0, 0, 0, 0])
        } else {
            image::Rgba([194, 178, 132, 255])
        }
    });
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(image.clone())
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
    let encoded = base64::engine::general_purpose::STANDARD.encode(bytes.into_inner());
    let rs = test_rs();
    let mut gpu = Gpu::new(&rs, [220, 170], &Project::default());
    let photo = gpu.ctx.load_texture(
        "damage photo",
        egui::ColorImage::from_rgba_unmultiplied([160, 90], image.as_raw()),
        egui::TextureOptions::LINEAR,
    );
    let mut maps = Cache::default();
    let matte = maps.for_photo(&gpu.ctx, photo.id(), &encoded, false, true);
    let rect = Rect::from_min_size(pos2(30., 27.), vec2(160., 90.));
    let mut cue = Cue {
        effect: Effect::DamageAgeing,
        duration: 1.,
        curve: Curve::Linear,
        ..Default::default()
    };
    cue.damage.level = 1.;
    cue.damage.crumbs = false;
    let mut render = |cue: &Cue, time| {
        let sample = Motion {
            entrance: Some(cue.clone()),
            exit: None,
        }
        .sample([0., 2.], time);
        gpu.render(|p, view, _| {
            p.rect_filled(view, 0., Color32::BLACK);
            let hit = sample.paint(p, view, None, matte, |p| {
                p.image(
                    photo.id(),
                    rect,
                    Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                    Color32::WHITE,
                );
                Some(rect)
            });
            assert!(!hit.failed);
        })
        .unwrap()
    };
    let at = |frame: &[u8], x: usize, y: usize| {
        let i = (220 * y + x) * 4;
        <[u8; 3]>::try_from(&frame[i..i + 3]).unwrap()
    };
    let worn = render(&cue, 0.75);
    assert_eq!(at(&worn, 110, 67), [0; 3]);
    assert!(worn != render(&cue, 0.));
    cue.effect = Effect::DamageRestore;
    assert!(worn == render(&cue, 0.25));
    let mut frames = Vec::new();
    for material in [
        Material::Stone,
        Material::Metal,
        Material::Wood,
        Material::Paint,
    ] {
        cue.damage.material = material;
        let frame = render(&cue, 0.25);
        assert!(!frames.contains(&frame));
        frames.push(frame);
    }
    cue.effect = Effect::DamageFixed;
    cue.damage.origin = Origin::Even;
    let steady = render(&cue, 0.61);
    assert!(steady == render(&cue, 0.12));
    cue.damage.crumbs = true;
    let crumbs = render(&cue, 0.61);
    assert_eq!(at(&crumbs, 110, 67), [0; 3]);
    assert!(crumbs[220 * 117 * 4..] != steady[220 * 117 * 4..]);
    cue.effect = Effect::MagicTrail;
    cue.trail = trail::Direction::LeftToRight;
    let trail = render(&cue, 0.46);
    assert_eq!(at(&trail, 165, 91), [0; 3]);
    assert_eq!(at(&trail, 40, 70), [194, 178, 132]);
    assert!(
        trail
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[2] > 165)
            .count()
            > 20
    );
    cue.trail = trail::Direction::BottomToTop;
    assert!(trail != render(&cue, 0.46));
}
