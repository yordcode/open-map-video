#[test]
#[ignore = "requires GPU and FFmpeg"]
fn shared_motion_presets_match_preview_cuts_and_encoded_frames() {
    use crate::motion::{Cue, Curve, Effect, Motion};
    use crate::project::{Aspect, Layer, TextAnim};
    let mut p = Project {
        duration: 2.,
        ..Default::default()
    };
    p.background.map = false;
    p.background.color = [8, 12, 16, 255];
    p.export = ExportSettings {
        aspect: Aspect::Square,
        format: Format::WebM,
        ..es_mp4(320, 12)
    };
    let mut layer = Layer::new_title("MOVING".into(), [0.6, 0.5], 0.45);
    if let Layer::Title {
        background,
        anim,
        end,
        ..
    } = &mut layer
    {
        *background = [202, 28, 38, 255];
        *anim = TextAnim::None;
        *end = 2.;
    }
    p.insert_layer(0, layer, Default::default());
    p.insert_layer(
        1,
        Layer::new_title("Fixed".into(), [0.8, 0.1], 0.),
        Default::default(),
    );
    let rs = test_rs();
    let tiles = TileCache::without_workers(std::env::temp_dir());
    let cancel = AtomicBool::new(false);
    let mut gpu = Gpu::new(&rs, [320, 320], &p);
    let render = |gpu: &mut Gpu, p: &Project, t, fps| {
        render_frame(gpu, p, t, fps, 1, &tiles, &cancel).unwrap().0
    };
    let cue = |effect| Cue {
        effect,
        curve: Curve::Linear,
        duration: 1.,
        offset: None,
        ..Default::default()
    };
    let bounds = |frame: &[u8]| {
        let mut b = [320, 320, 0, 0];
        let mut count = 0_usize;
        for (index, px) in frame.as_chunks::<4>().0.iter().enumerate() {
            if px[0] > 60 && px[0] > px[1].saturating_add(40) {
                let (x, y) = (index % 320, index / 320);
                b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
                count += 1;
            }
        }
        (b, count)
    };
    let baseline = render(&mut gpu, &p, 0.75, 12);
    let (full, n) = bounds(&baseline);
    assert!(n > 1000);
    let mut no_title = p.clone();
    no_title.meta_mut(0).hidden = true;
    let hidden = render(&mut gpu, &no_title, 0.5, 12);
    for effect in [
        Effect::Fade,
        Effect::SlideLeft,
        Effect::SlideRight,
        Effect::SlideTop,
        Effect::Rise,
        Effect::Zoom,
        Effect::Wipe,
        Effect::Curtain,
        Effect::Flip,
    ] {
        p.meta_mut(0).motion = Motion {
            entrance: Some(cue(effect)),
            exit: Some(cue(effect)),
        };
        let time = if effect == Effect::Flip {
            0.5
        } else if matches!(effect, Effect::SlideRight | Effect::SlideTop) {
            0.875
        } else {
            0.75
        };
        let frame = render(&mut gpu, &p, time, 12);
        let (b, area) = bounds(&frame);
        assert!(area > 300, "{effect:?}");
        assert_eq!(
            &frame[..70 * 320 * 4],
            &baseline[..70 * 320 * 4],
            "sibling changed"
        );
        let tolerance = |a: usize, b: usize| a.abs_diff(b) <= 2;
        match effect {
            Effect::Impact
            | Effect::Ink
            | Effect::Saber
            | Effect::Registration
            | Effect::Anamorphic
            | Effect::Polarized
            | Effect::Ribbon
            | Effect::PopupPaper
            | Effect::Twist
            | Effect::Weave
            | Effect::LensPass
            | Effect::Zipper
            | Effect::MaterialSweep
            | Effect::Dimension
            | Effect::MagneticSnap
            | Effect::FilmBurn
            | Effect::WaveWarp
            | Effect::LightRays
            | Effect::PageTurn
            | Effect::SlideBend
            | Effect::ColourShards
            | Effect::ParticleScatter
            | Effect::GlassShatter
            | Effect::MagicTrail
            | Effect::DamageFixed
            | Effect::DamageAgeing
            | Effect::DamageRestore
            | Effect::Gate
            | Effect::Glitch
            | Effect::Hologram
            | Effect::Domino => {
                unreachable!("tested with its own contact and sound fixture")
            }
            Effect::Fade => {
                let i = (full[1] + 5) * 320 * 4 + (full[0] + 6) * 4;
                assert!(frame[i] < baseline[i] && frame[i] > hidden[i]);
            }
            Effect::SlideLeft => {
                assert!(tolerance(b[0] + 80, full[0]) && tolerance(b[2] + 80, full[2]))
            }
            Effect::SlideRight => {
                assert!(tolerance(b[0], full[0] + 40) && tolerance(b[2], full[2] + 40))
            }
            Effect::SlideTop => {
                assert!(tolerance(b[1] + 40, full[1]) && tolerance(b[3] + 40, full[3]))
            }
            Effect::Rise => assert!(tolerance(b[1], full[1] + 80) && tolerance(b[3], full[3] + 80)),
            Effect::Zoom => assert!(
                area < n * 4 / 5 && area > n / 2 && tolerance(b[0] + b[2], full[0] + full[2])
            ),
            Effect::Wipe => assert!(
                tolerance(b[0], full[0]) && tolerance(b[2], full[0] + (full[2] - full[0]) * 3 / 4)
            ),
            Effect::Curtain => {
                assert!(area < n * 4 / 5 && b[0] > full[0] + 10 && b[2] < full[2] - 10)
            }
            Effect::Flip => assert!(b[2] - b[0] < (full[2] - full[0]) * 4 / 5),
        }
        assert!(frame == render(&mut gpu, &p, time, 60));
        let hits = gpu.tex.title_hits.iter().find(|(i, _)| *i == 0).unwrap().1;
        assert!(hits.contains(egui::pos2(
            (b[0] + b[2]) as f32 / 2.,
            (b[1] + b[3]) as f32 / 2.
        )));
    }
    p.meta_mut(0).motion = Motion {
        entrance: Some(cue(Effect::Wipe)),
        exit: Some(cue(Effect::SlideRight)),
    };
    let mut split = p.clone();
    assert!(crate::timeline::split_layer(&mut split, 0, 0.5));
    let split: Project = serde_json::from_slice(&serde_json::to_vec(&split).unwrap()).unwrap();
    for t in [0.5, 0.75, 1.25, 1.75] {
        assert!(
            render(&mut gpu, &p, t, 12) == render(&mut gpu, &split, t, 60),
            "split at {t}"
        );
    }
    let mut trimmed = split.clone();
    assert!(crate::timeline::trim_before(&mut trimmed, 0.5));
    // The unrelated fixed title uses its own legacy entrance after trimming.
    trimmed.meta_mut(1).hidden = true;
    let mut single = p.clone();
    single.meta_mut(1).hidden = true;
    assert!(render(&mut gpu, &single, 0.75, 12) == render(&mut gpu, &trimmed, 0.25, 12));
    let looping = p.meta_mut(0).motion.entrance.as_mut().unwrap();
    looping.cycles = 2;
    looping.duration = 0.5;
    let first_cycle = render(&mut gpu, &p, 0.25, 12);
    let second_cycle = render(&mut gpu, &p, 0.75, 12);
    assert_eq!(bounds(&first_cycle), bounds(&second_cycle));
    assert!(bounds(&first_cycle).1 > n / 3 && bounds(&first_cycle).1 < 2 * n / 3);
    image::save_buffer(
        std::env::temp_dir().join("omv-motion-wipe.png"),
        &second_cycle,
        320,
        320,
        image::ColorType::Rgba8,
    )
    .unwrap();

    let mut glitch = cue(Effect::Glitch);
    glitch.glitch.bands = 7;
    p.meta_mut(0).motion.entrance = Some(glitch);
    p.meta_mut(0).motion.exit = Some(crate::motion::Cue {
        flip_axis: crate::motion::press::LensAxis::Vertical,
        ..cue(Effect::Flip)
    });
    let mut cut = p.clone();
    assert!(crate::timeline::split_layer(&mut cut, 0, 0.5));
    let right = 1;
    assert!(crate::timeline::split_layer(&mut cut, right, 1.25));
    let cut: Project = serde_json::from_slice(&serde_json::to_vec(&cut).unwrap()).unwrap();
    assert_ne!(render(&mut gpu, &p, 0.75, 12), baseline);
    for t in [0.25, 0.5, 0.75, 1.25, 1.5, 1.75] {
        assert_eq!(render(&mut gpu, &p, t, 12), render(&mut gpu, &cut, t, 60));
    }
    let path = tmp("motion-presets.webm");
    run(&p, &path, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let decoded = decoded_rgba(&path);
    let stride = 320 * 320 * 4;
    assert_eq!(decoded.len(), 24 * stride);
    for i in [3, 9, 15, 21] {
        let expected = render(&mut gpu, &p, i as f32 / 12., 12);
        let actual = &decoded[i * stride..(i + 1) * stride];
        let (wanted, nw) = bounds(&expected);
        let (found, nf) = bounds(actual);
        let pixel_error = expected.iter().zip(actual).map(|(a, b)| usize::from(a.abs_diff(*b))).sum::<usize>();
        // VP9 chroma subsampling softens the ends of the nearly edge-on quad.
        let tolerance = if i == 21 { [6, 2, 6, 2] } else { [2; 4] };
        assert!(
            wanted.iter().zip(found).zip(tolerance).all(|((a, b), max)| a.abs_diff(b) <= max)
                && (i < 12 || nw.abs_diff(nf) < nw / 8 + 8)
                && pixel_error < 3 * stride,
            "frame {i}: {wanted:?} vs {found:?}, mean pixel error {}",
            pixel_error as f64 / stride as f64
        );
    }
    let mut hologram = p.clone();
    hologram.meta_mut(0).motion = Motion {
        entrance: Some(cue(Effect::Hologram)),
        exit: None,
    };
    let sample = render(&mut gpu, &hologram, 0.75, 12);
    assert_ne!(sample, baseline);
    assert_ne!(sample, hidden);
    assert_eq!(sample, render(&mut gpu, &hologram, 0.75, 60));
    let completed = render(&mut gpu, &hologram, 1.25, 12);
    hologram.meta_mut(0).motion = Motion::default();
    assert_eq!(completed, render(&mut gpu, &hologram, 1.25, 12));
    hologram.meta_mut(0).motion.entrance = Some(cue(Effect::Hologram));
    assert!(crate::timeline::split_layer(&mut hologram, 0, 0.5));
    let hologram: Project = serde_json::from_slice(&serde_json::to_vec(&hologram).unwrap()).unwrap();
    assert_eq!(sample, render(&mut gpu, &hologram, 0.75, 12));
    let hologram_path = tmp("hologram.webm");
    run(&hologram, &hologram_path, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let decoded = decoded_rgba(&hologram_path);
    assert_eq!(decoded.len(), 24 * stride);
    let error = decoded[9 * stride..10 * stride].iter().zip(sample)
        .map(|(a, b)| usize::from(a.abs_diff(b))).sum::<usize>();
    assert!(error < 3 * stride);
    std::fs::remove_file(hologram_path).unwrap();

    let mut controls = Gpu::new(&rs, [360, 620], &p);
    let mut app = crate::app::App::with_tiles(
        &controls.ctx,
        TileCache::without_workers(std::env::temp_dir()),
    );
    app.project = p;
    app.sel = crate::timeline::Selection::Layer(0);
    app.playhead = 0.75;
    let saved = app.project.clone();
    let pixels = controls
        .render(|painter, rect, _| {
            let mut root = egui::Ui::new(
                painter.ctx().clone(),
                egui::Id::unique("motion-inspector"),
                egui::UiBuilder::new().max_rect(rect),
            );
            egui::CentralPanel::default()
                .show(&mut root, |ui| crate::inspector::show(ui, &mut app));
        })
        .unwrap();
    assert_eq!(app.project, saved);
    image::save_buffer(
        std::env::temp_dir().join("omv-motion-presets-inspector.png"),
        &pixels,
        360,
        620,
        image::ColorType::Rgba8,
    )
    .unwrap();
}

#[test]
#[ignore = "requires GPU and FFmpeg"]
fn shared_motion_moves_textfx_callout_leaders_and_charts_with_their_hit_boxes() {
    use crate::motion::{Cue, Curve, Effect};
    use crate::project::{Aspect, Layer};
    let rs = test_rs();
    let tiles = TileCache::without_workers(std::env::temp_dir());
    let cancel = AtomicBool::new(false);
    let mut p = Project {
        duration: 2.,
        ..Default::default()
    };
    p.background.map = false;
    p.background.color = [10, 14, 19, 255];
    p.export = ExportSettings {
        aspect: Aspect::Square,
        format: Format::WebM,
        ..es_mp4(320, 10)
    };
    let mut callout = Layer::new_callout_from(&crate::project::CALLOUTS[0], [0., 0.]);
    if let Layer::Callout {
        screen_anchor,
        offset,
        ..
    } = &mut callout
    {
        *screen_anchor = Some([0.45, 0.64]);
        *offset = [0.16, -0.15];
    }
    let mut gpu = Gpu::new(&rs, [320, 320], &p);
    let render =
        |gpu: &mut Gpu, p: &Project, t| render_frame(gpu, p, t, 10, 1, &tiles, &cancel).unwrap().0;
    for (i, layer) in [
        Layer::new_text_fx(&crate::project::TEXT_FX[0], [0.55, 0.5]),
        callout,
        Layer::new_chart([0.58, 0.52], [0.35, 0.3]),
    ]
    .into_iter()
    .enumerate()
    {
        p.layers.clear();
        p.meta.clear();
        p.insert_layer(0, layer, Default::default());
        let baseline = render(&mut gpu, &p, 0.9);
        let before = gpu.tex.title_hits[0].1;
        let anchor = gpu.tex.callout_anchors.get(&0).copied();
        p.meta_mut(0).motion.entrance = Some(Cue {
            effect: Effect::SlideLeft,
            duration: 1.,
            curve: Curve::Linear,
            offset: None,
            ..Default::default()
        });
        let moved = render(&mut gpu, &p, 0.9);
        let after = gpu.tex.title_hits[0].1;
        assert!((before.right() - after.right() - 32.).abs() < 0.01, "{i}");
        if let Some(a) = anchor {
            assert!(gpu.tex.callout_anchors[&0].distance(a - egui::vec2(32., 0.)) < 0.01);
        }
        let mut shifted = 0u64;
        let mut unshifted = 0u64;
        for y in 10..285 {
            for x in 0..286 {
                for c in 0..3 {
                    let j = (y * 320 + x) * 4 + c;
                    shifted += moved[j].abs_diff(baseline[j + 32 * 4]) as u64;
                    unshifted += moved[j].abs_diff(baseline[j]) as u64;
                }
            }
        }
        assert!(
            unshifted > 2000 && shifted * 10 < unshifted,
            "{i}: errors after alignment {shifted}, before {unshifted}"
        );
    }
}

#[test]
#[ignore = "requires GPU and FFmpeg"]
fn construction_impacts_and_motion_audio_stay_in_sync_in_encoded_video() {
    use crate::{
        motion::{
            Cue, Curve, Effect, Motion,
            impact::Ground,
            sound::{Schedule, Sound},
        },
        project::{Aspect, Layer, TextAnim},
    };
    let mut p = Project {
        duration: 2.25,
        ..Default::default()
    };
    p.background.map = false;
    p.background.color = [15, 20, 28, 255];
    p.export = ExportSettings {
        aspect: Aspect::Square,
        format: Format::WebM,
        ..es_mp4(320, 20)
    };
    let mut layer = Layer::new_title("West pier".into(), [0.5, 0.6], 0.5);
    if let Layer::Title {
        anim,
        background,
        size,
        ..
    } = &mut layer
    {
        *anim = TextAnim::None;
        *background = [190, 32, 52, 255];
        *size = 68.;
    }
    crate::timeline::set_span(&mut layer, 0., p.duration);
    p.insert_layer(0, layer, Default::default());
    let cue = Cue {
        effect: Effect::Impact,
        duration: 1.,
        cycles: 2,
        curve: Curve::Linear,
        sound: Some(Sound::Auto),
        ..Default::default()
    };
    p.meta_mut(0).motion = Motion {
        entrance: Some(cue),
        exit: None,
    };
    let rs = test_rs();
    let tiles = TileCache::without_workers(std::env::temp_dir());
    let cancel = AtomicBool::new(false);
    let mut gpu = Gpu::new(&rs, [320, 320], &p);
    let render =
        |g: &mut Gpu, p: &Project, t| render_frame(g, p, t, 20, 1, &tiles, &cancel).unwrap().0;
    let bottom = |frame: &[u8]| {
        frame
            .as_chunks::<4>()
            .0
            .iter()
            .enumerate()
            .filter(|(_, px)| px[0] > 125 && px[1] < 65 && px[2] < 90)
            .map(|(i, _)| i / 320)
            .max()
            .unwrap()
    };
    let base = render(&mut gpu, &p, 2.);
    let contact = render(&mut gpu, &p, 0.6);
    let above = render(&mut gpu, &p, 0.55);
    let rebound = render(&mut gpu, &p, 0.7);
    assert!(bottom(&contact).abs_diff(bottom(&base)) <= 1);
    assert!(bottom(&above) + 18 < bottom(&contact) && bottom(&rebound) + 5 < bottom(&contact));
    for t in [0.55, 0.6, 0.7, 0.8] {
        let a = render(&mut gpu, &p, t);
        let b = render(&mut gpu, &p, t + 1.);
        assert!(bottom(&a).abs_diff(bottom(&b)) <= 1);
    }
    let mut changed = p.clone();
    fn edit(p: &mut Project) -> &mut Cue {
        p.meta_mut(0).motion.entrance.as_mut().unwrap()
    }
    // Each material changes the chips or dust while leaving the contact frame time intact.
    use crate::motion::impact::Style;
    let mut looks = vec![];
    for style in [
        Style::Dust,
        Style::Shockwave,
        Style::Rubble,
        Style::Cracks,
        Style::Break,
    ] {
        edit(&mut changed).impact.style = style;
        let pixels = render(&mut gpu, &changed, 0.75);
        assert!(!looks.contains(&pixels), "duplicate style {style:?}");
        assert!(
            pixels == render(&mut gpu, &changed, 1.75),
            "looped style {style:?}"
        );
        looks.push(pixels);
    }
    let mut sheet = image::RgbaImage::new(5 * 320, 160);
    for (i, pixels) in looks.into_iter().enumerate() {
        let frame = image::RgbaImage::from_raw(320, 320, pixels).unwrap();
        let crop = image::imageops::crop_imm(&frame, 0, 95, 320, 160).to_image();
        image::imageops::replace(&mut sheet, &crop, (320 * i) as i64, 0);
    }
    sheet
        .save(std::env::temp_dir().join("omv-impact-styles.png"))
        .unwrap();
    edit(&mut changed).impact.style = Style::Dust;
    let mut materials = vec![];
    for ground in [Ground::Concrete, Ground::Metal, Ground::Wood, Ground::Soil] {
        edit(&mut changed).impact.ground = ground;
        let frame = render(&mut gpu, &changed, 0.75);
        assert!(!materials.contains(&frame));
        materials.push(frame);
    }
    edit(&mut changed).impact.force = 0.25;
    let soft = render(&mut gpu, &changed, 0.55);
    edit(&mut changed).impact.force = 1.8;
    let hard = render(&mut gpu, &changed, 0.55);
    assert!(bottom(&soft) > bottom(&hard) + 12);
    let before_seed = render(&mut gpu, &changed, 0.75);
    edit(&mut changed).impact.seed += 1;
    assert!(before_seed != render(&mut gpu, &changed, 0.75));
    let mut cut = p.clone();
    assert!(crate::timeline::split_layer(&mut cut, 0, 0.65));
    assert!(render(&mut gpu, &cut, 0.75) == render(&mut gpu, &p, 0.75));
    assert!(crate::timeline::trim_before(&mut cut, 0.75));
    let cut: Project = serde_json::from_slice(&serde_json::to_vec(&cut).unwrap()).unwrap();
    assert!(render(&mut gpu, &cut, 0.0625) == render(&mut gpu, &p, 0.8125));

    // A second, ordinary soundtrack starts during a silent part of the motion cue.
    let temp = tempfile::tempdir().unwrap();
    let music = temp.path().join("tone.wav");
    assert!(
        Command::new(ffmpeg_path())
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-protocol_whitelist", "file,pipe,fd", "-i",
                "sine=frequency=440:duration=0.1"
            ])
            .arg(&music)
            .status()
            .unwrap()
            .success()
    );
    p.audio.push(AudioClip {
        path: music,
        asset_ref: None,
        start: 0.15,
        used: 0.1,
        length: 0.1,
        volume: 0.25,
        speed: 1.,
        trim: 0.,
        fade_in: 0.,
        fade_out: 0.,
        track: 0,
        name: "Test tone".into(),
    });
    let mut strip = image::RgbaImage::new(320 * 3, 320);
    for (col, pixels) in [above, contact, rebound].into_iter().enumerate() {
        let frame = image::RgbaImage::from_raw(320, 320, pixels).unwrap();
        image::imageops::replace(&mut strip, &frame, (col * 320) as i64, 0);
    }
    strip
        .save(std::env::temp_dir().join("omv-construction-impact.png"))
        .unwrap();

    for (format, name) in [(Format::WebM, "impact.webm"), (Format::Mp4, "impact.mp4")] {
        p.export.format = format;
        let path = temp.path().join(name);
        run(&p, &path, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
        let frames = decoded_rgba(&path);
        let stride = 320 * 320 * 4;
        assert_eq!(frames.len(), 45 * stride);
        for i in [11, 12, 14, 31, 32, 34] {
            let px = &frames[i * stride..(i + 1) * stride];
            assert!(bottom(px).abs_diff(bottom(&render(&mut gpu, &p, i as f32 / 20.))) <= 2);
        }
        let audio = Command::new(ffmpeg_path())
            .args(["-v", "error", "-protocol_whitelist", "file,pipe,fd", "-i"])
            .arg(&path)
            .args([
                "-map", "0:a:0", "-ac", "2", "-ar", "48000", "-f", "f32le", "-",
            ])
            .output()
            .unwrap();
        assert!(audio.status.success());
        let data = audio
            .stdout
            .as_chunks::<4>()
            .0
            .iter()
            .map(|x| f32::from_le_bytes(*x))
            .collect::<Vec<_>>();
        let energy = |t: f32| {
            let i = crate::audio::sample_index(t) * 2;
            data[i..i + 960].iter().map(|x| x * x).sum::<f32>() / 960.
        };
        assert!(energy(0.04) < 1e-7 && energy(0.18) > 1e-5);
        for at in [0.6, 1.6] {
            assert!(
                energy(at - 0.02) < 1e-6 && energy(at) > 0.002,
                "{format:?} onset at {at}"
            );
            let index = crate::audio::sample_index(at) * 2;
            let src: Vec<_> = Schedule::from_project(&p).stream(at).take(4000).collect();
            let dst = &data[index..index + src.len()];
            let dot = src.iter().zip(dst).map(|(a, b)| a * b).sum::<f32>();
            let norm = |wave: &[f32]| wave.iter().map(|a| a * a).sum::<f32>().sqrt();
            let similarity = dot / (norm(&src) * norm(dst));
            assert!(
                similarity > 0.78,
                "{format:?} preview/encoded waveform correlation {similarity}"
            );
        }
    }
    let path = temp.path().join("through-impact-cut.webm");
    run(&cut, &path, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let audio = Command::new(ffmpeg_path())
        .args(["-v", "error", "-protocol_whitelist", "file,pipe,fd", "-i"])
        .arg(&path)
        .args([
            "-map", "0:a:0", "-ac", "2", "-ar", "48000", "-f", "f32le", "-",
        ])
        .output()
        .unwrap();
    assert!(audio.status.success());
    let data: Vec<_> = audio
        .stdout
        .as_chunks::<4>()
        .0
        .iter()
        .map(|x| f32::from_le_bytes(*x))
        .collect();
    // At the new origin the first hit is already ringing. At 0.85 s the second one starts.
    for (cut_time, original_time) in [(0.015625, 0.765625), (0.85, 1.6)] {
        let expected = Schedule::from_project(&p)
            .stream(original_time)
            .take(2304)
            .collect::<Vec<_>>();
        let index = crate::audio::sample_index(cut_time) * 2;
        let actual = &data[index..index + expected.len()];
        let power = |w: &[f32]| w.iter().map(|x| x * x).sum::<f32>().sqrt();
        let corr = actual
            .iter()
            .zip(&expected)
            .map(|(a, b)| a * b)
            .sum::<f32>()
            / (power(&expected) * power(actual));
        assert!(
            corr > 0.78,
            "encoded audio after trim at {cut_time} correlation {corr}"
        );
    }
}

#[test]
#[ignore = "requires GPU and FFmpeg"]
fn ink_and_saber_preserve_glyph_edges_and_match_decoded_frames() {
    use crate::motion::{Cue, Curve, Effect};
    use crate::project::{Aspect, Layer, TextAnim};
    let mut project = Project {
        duration: 2.,
        ..Default::default()
    };
    project.background.map = false;
    project.export = ExportSettings {
        aspect: Aspect::Square,
        format: Format::WebM,
        ..es_mp4(320, 12)
    };
    let mut text = Layer::new_title("OO BOOK".into(), [0.5, 0.5], 0.);
    if let Layer::Title {
        background,
        size,
        anim,
        end,
        color,
        ..
    } = &mut text
    {
        *size = 150.;
        *background = [0; 4];
        *anim = TextAnim::None;
        *end = 2.;
        *color = [237, 199, 101, 255];
    }
    project.insert_layer(0, text, Default::default());
    project.insert_layer(
        1,
        Layer::new_title("Fixed".into(), [0.5, 0.12], 0.),
        Default::default(),
    );
    let rs = test_rs();
    let mut gpu = Gpu::new(&rs, [320, 320], &project);
    let tiles = TileCache::without_workers(std::env::temp_dir());
    let cancel = AtomicBool::new(false);
    let render =
        |gpu: &mut Gpu, p: &Project, t| render_frame(gpu, p, t, 12, 1, &tiles, &cancel).unwrap().0;
    let cue = |effect| Cue {
        effect,
        duration: 1.,
        curve: Curve::Linear,
        ..Default::default()
    };
    let mut bare = project.clone();
    bare.meta_mut(0).hidden = true;
    let full = render(&mut gpu, &project, 0.5);
    let blank = render(&mut gpu, &bare, 0.5);
    let m = &mut project.meta_mut(0).motion;
    m.entrance = Some(cue(Effect::Ink));
    m.exit = Some(cue(Effect::Saber));
    let mut split = project.clone();
    assert!(crate::timeline::split_layer(&mut split, 0, 0.25));
    for (t, name) in [(0.5, "ink"), (1.5, "saber")] {
        let pixels = render(&mut gpu, &project, t);
        let fixed = render(&mut gpu, &bare, t);
        let mut kept = 0;
        let mut removed = 0;
        for i in 0..320 * 320 {
            let j = i * 4;
            let rgb = |p: &[u8]| [p[j], p[j + 1], p[j + 2]];
            if rgb(&full) == rgb(&blank) {
                let d = rgb(&pixels)
                    .into_iter()
                    .zip(rgb(&fixed))
                    .map(|(a, b)| a.abs_diff(b))
                    .max()
                    .unwrap();
                assert!(d <= 3, "{name} leaked at ({},{}): {d}", i % 320, i / 320);
            } else if rgb(&full)[0].abs_diff(rgb(&blank)[0]) > 30 {
                if rgb(&pixels) == rgb(&fixed) {
                    removed += 1;
                } else {
                    kept += 1;
                }
            }
        }
        assert!(kept > 20 && removed > 20, "{name}: {kept}/{removed}");
        assert!(pixels == render(&mut gpu, &split, t));
        assert!(pixels == render(&mut gpu, &project, t));
        image::save_buffer(
            std::env::temp_dir().join(format!("omv-motion-{name}.png")),
            &pixels,
            320,
            320,
            image::ColorType::Rgba8,
        )
        .unwrap();
    }
    let path = tmp("ink-and-saber.webm");
    run(&project, &path, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let decoded = decoded_rgba(&path);
    let stride = 320 * 320 * 4;
    assert_eq!(decoded.len(), 24 * stride);
    for i in [2, 5, 8, 12, 16, 19, 22] {
        let expected = render(&mut gpu, &project, i as f32 / 12.);
        let actual = &decoded[i * stride..(i + 1) * stride];
        // Restrict the error measurement to the graphic, including counters and antialiased edges.
        let mut sum = 0u64;
        let mut n = 0;
        for y in 125..195 {
            for x in 25..295 {
                let p = (320 * y + x) * 4;
                for k in p..p + 3 {
                    sum += u64::from(expected[k].abs_diff(actual[k]));
                    n += 1;
                }
            }
        }
        assert!(
            sum < n * 4,
            "frame {i} mean error {}",
            sum as f64 / n as f64
        );
    }
}

#[test]
#[ignore = "requires GPU"]
fn reveal_photo_keeps_source_alpha_and_lights_black_pixels() {
    use crate::motion::{Cue, Curve, Effect, Motion, photo::Cache as PhotoCache};
    use base64::Engine as _;
    use egui::{Color32, Pos2, Rect, pos2, vec2};
    let source = image::RgbaImage::from_fn(120, 80, |x, y| {
        image::Rgba([
            0,
            0,
            if x < 25 { 160 } else { 0 },
            if y < 25 {
                0
            } else if y < 55 {
                128
            } else {
                255
            },
        ])
    });
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(source.clone())
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
    let encoded = base64::engine::general_purpose::STANDARD.encode(bytes.into_inner());
    let rs = test_rs();
    let mut gpu = Gpu::new(&rs, [160, 120], &Project::default());
    let ctx = gpu.ctx.clone();
    let photo = ctx.load_texture(
        "reveal fixture",
        egui::ColorImage::from_rgba_unmultiplied([120, 80], source.as_raw()),
        egui::TextureOptions::LINEAR,
    );
    // Keep the cached texture alive across both frames.
    let mut cache = PhotoCache::default();
    let matte = cache.for_photo(&ctx, photo.id(), &encoded, false, false);
    let mut cue = Cue {
        effect: Effect::Saber,
        duration: 1.,
        curve: Curve::Linear,
        ..Default::default()
    };
    cue.saber.angle = 0.;
    cue.saber.width = 0.25;
    let motion = Motion {
        entrance: Some(cue),
        exit: None,
    };
    let mut render = |bg: Color32, t| {
        gpu.render(|p, viewport, _| {
            p.rect_filled(viewport, 0., bg);
            let r = Rect::from_min_size(pos2(20., 20.), vec2(120., 80.));
            let hit = motion
                .sample([0., 1.], t)
                .paint(p, viewport, None, matte, |p| {
                    p.image(
                        photo.id(),
                        r,
                        Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                        Color32::WHITE,
                    );
                    Some(r)
                });
            assert!(!hit.failed);
        })
        .unwrap()
    };
    let dark = render(Color32::BLACK, 0.5);
    let light = render(Color32::WHITE, 0.5);
    let full = render(Color32::BLACK, 1.);
    let at = |p: &[u8], x: usize, y: usize| {
        p[(160 * y + x) * 4..(160 * y + x) * 4 + 3]
            .try_into()
            .map(|a: [u8; 3]| a)
            .unwrap()
    };
    for x in 22usize..138 {
        assert_eq!(at(&dark, x, 30), [0; 3]);
        assert_eq!(at(&light, x, 30), [255; 3]);
    }
    assert_eq!(at(&dark, 30, 85), at(&full, 30, 85));
    assert!(
        at(&dark, 76, 85)[2] > 110,
        "black photo needs a luminous front"
    );
    let half = at(&dark, 76, 58)[2];
    assert!((40..=145).contains(&half), "half-alpha illumination {half}");
    assert!(at(&light, 76, 58)[0] > at(&dark, 76, 58)[0] + 75);
    assert_eq!(at(&light, 105, 85), [255; 3]);
}

#[test]
#[ignore = "requires GPU and FFmpeg"]
fn registration_and_anamorphic_preview_match_cuts_and_encoded_frames() {
    use crate::motion::{Cue, Curve, Effect};
    use crate::project::{Aspect, Layer, TextAnim};
    let mut p = Project {
        duration: 2.,
        ..Default::default()
    };
    p.background.map = false;
    p.background.color = [13, 19, 34, 255];
    p.export = ExportSettings {
        aspect: Aspect::Square,
        format: Format::WebM,
        ..es_mp4(320, 12)
    };
    let mut title = Layer::new_title("PROOF".into(), [0.5, 0.52], 0.);
    if let Layer::Title {
        size, anim, end, ..
    } = &mut title
    {
        *size = 156.;
        *anim = TextAnim::None;
        *end = 2.;
    }
    p.insert_layer(0, title, Default::default());
    p.insert_layer(
        1,
        Layer::new_title("Fixed".into(), [0.5, 0.12], 0.),
        Default::default(),
    );
    let rs = test_rs();
    let tiles = TileCache::without_workers(std::env::temp_dir());
    let cancel = AtomicBool::new(false);
    let mut gpu = Gpu::new(&rs, [320, 320], &p);
    let render =
        |g: &mut Gpu, p: &Project, t| render_frame(g, p, t, 12, 1, &tiles, &cancel).unwrap().0;
    let original = p.clone();
    let mut hidden = p.clone();
    hidden.meta_mut(0).hidden = true;
    let cue = |effect| Cue {
        effect,
        duration: 1.,
        curve: Curve::Linear,
        ..Default::default()
    };
    p.meta_mut(0).motion.entrance = Some(cue(Effect::Registration));
    p.meta_mut(0).motion.exit = Some(cue(Effect::Anamorphic));
    let mut cut = p.clone();
    assert!(crate::timeline::split_layer(&mut cut, 0, 0.3));
    let cut: Project = serde_json::from_slice(&serde_json::to_vec(&cut).unwrap()).unwrap();
    let mut trim = cut.clone();
    assert!(crate::timeline::trim_before(&mut trim, 0.3));
    let pixels = |a: &[u8], b: &[u8]| {
        let mut r = egui::Rect::NOTHING;
        for y in 90..255 {
            for x in 0..320 {
                let j = (y * 320 + x) * 4;
                if (0..3).any(|k| a[j + k].abs_diff(b[j + k]) > 12) {
                    r.extend_with(egui::pos2(x as f32, y as f32));
                }
            }
        }
        r
    };
    let blank = render(&mut gpu, &hidden, 1.);
    let fixed = render(&mut gpu, &original, 1.);
    let full = pixels(&fixed, &blank);
    assert!(fixed == render(&mut gpu, &p, 1.));
    for (t, name) in [(0.5, "registration"), (1.5, "anamorphic")] {
        let f = render(&mut gpu, &p, t);
        let b = render(&mut gpu, &hidden, t);
        assert_eq!(f[..90 * 320 * 4], b[..90 * 320 * 4]);
        assert!(f == render(&mut gpu, &cut, t));
        assert!(f[90 * 320 * 4..] == render(&mut gpu, &trim, t - 0.3)[90 * 320 * 4..]);
        let bounds = pixels(&f, &b);
        let hit = gpu.tex.title_hits.iter().find(|(i, _)| *i == 0).unwrap().1;
        assert!(hit.contains(bounds.center()));
        if t < 1. {
            let colors = f.as_chunks::<4>().0.iter().fold([0usize; 3], |mut n, p| {
                let [r, g, b, _] = *p;
                if g > r.saturating_add(40) && b > r.saturating_add(40) {
                    n[0] += 1;
                }
                if r > g.saturating_add(40) && b > g.saturating_add(20) {
                    n[1] += 1;
                }
                if r > b.saturating_add(50) && g > b.saturating_add(50) {
                    n[2] += 1;
                }
                n
            });
            assert!(colors.iter().all(|v| *v > 35), "plate pixels {colors:?}");
            assert!(bounds.width() > full.width() + 8. && bounds.height() > full.height() + 8.);
        } else {
            assert!(
                bounds.width() > full.width() * 1.08 && bounds.height() < full.height() * 0.35,
                "lens {bounds:?} of {full:?}"
            );
            assert!(bounds.center().distance(full.center()) < 2.);
        }
        assert!(f == render(&mut gpu, &p, t));
        image::save_buffer(
            std::env::temp_dir().join(format!("omv-motion-{name}.png")),
            &f,
            320,
            320,
            image::ColorType::Rgba8,
        )
        .unwrap();
    }
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("registration-anamorphic.webm");
    run(&p, &path, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let raw = decoded_rgba(&path);
    let stride = 320 * 320 * 4;
    assert_eq!(raw.len(), 24 * stride);
    for i in [2, 5, 8, 12, 15, 18, 21] {
        let expected = render(&mut gpu, &p, i as f32 / 12.);
        let actual = &raw[i * stride..(i + 1) * stride];
        let mut sum = 0u64;
        let mut n = 0;
        for j in 90 * 320..245 * 320 {
            let k = j * 4;
            if (0..3).any(|c| {
                expected[k + c].abs_diff(blank[k + c]) > 12
                    || actual[k + c].abs_diff(blank[k + c]) > 12
            }) {
                for c in 0..3 {
                    sum += u64::from(expected[k + c].abs_diff(actual[k + c]));
                    n += 1;
                }
            }
        }
        assert!(n > 4 && sum < n * 27, "encoded frame {i}: {sum} / {n}");
    }
}

#[test]
#[ignore = "requires GPU"]
fn registration_separates_translucent_photo_inks_and_lens_preserves_uv() {
    use crate::motion::{Cue, Curve, Effect, Motion, photo::Cache as PhotoCache};
    use base64::Engine as _;
    use egui::{Color32, Pos2, Rect, pos2, vec2};
    const MARKS: [(usize, usize, [u8; 4]); 5] = [
        (10, 10, [0, 255, 255, 255]),
        (60, 12, [255, 0, 255, 255]),
        (12, 62, [255, 255, 0, 255]),
        (62, 62, [0, 0, 0, 255]),
        (40, 38, [255, 0, 255, 128]),
    ];
    let mut image = image::RgbaImage::new(80, 80);
    for &(x, y, color) in &MARKS {
        for dy in 0..7 {
            for dx in 0..7 {
                image.put_pixel((x + dx - 3) as u32, (y + dy - 3) as u32, image::Rgba(color));
            }
        }
    }
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(image.clone())
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
    let encoded = base64::engine::general_purpose::STANDARD.encode(bytes.into_inner());
    let rs = test_rs();
    let mut gpu = Gpu::new(&rs, [160, 160], &Project::default());
    let photo = gpu.ctx.load_texture(
        "proof swatches",
        egui::ColorImage::from_rgba_unmultiplied([80, 80], image.as_raw()),
        egui::TextureOptions::LINEAR,
    );
    let mut maps = PhotoCache::default();
    let ids = maps.for_photo(&gpu.ctx, photo.id(), &encoded, true, false);
    let mut cue = Cue {
        effect: Effect::Registration,
        duration: 1.,
        curve: Curve::Linear,
        ..Default::default()
    };
    cue.registration.angle = 0.;
    cue.registration.spread = 0.4;
    let mut render = |c: &Cue, t, bg| {
        gpu.render(|p, viewport, _| {
            p.rect_filled(viewport, 0., bg);
            let r = Rect::from_min_size(pos2(40., 40.), vec2(80., 80.));
            let s = Motion {
                entrance: Some(c.clone()),
                exit: None,
            }
            .sample([0., 1.], t);
            let hit = s.paint(p, viewport, None, ids, |p| {
                p.image(
                    photo.id(),
                    r,
                    Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                    Color32::WHITE,
                );
                Some(r)
            });
            assert!(!hit.failed);
        })
        .unwrap()
    };
    let bg = Color32::from_rgb(212, 218, 225);
    let partial = render(&cue, 0.5, bg);
    let bg_rgb = [212, 218, 225];
    let at = |f: &[u8], x: usize, y: usize| {
        <[u8; 3]>::try_from(&f[(y * 160 + x) * 4..(y * 160 + x) * 4 + 3]).unwrap()
    };
    let offsets = [(16, 0), (0, 16), (-16, 0), (0, -16)];
    for (i, &(x, y, _)) in MARKS[..4].iter().enumerate() {
        for (j, (dx, dy)) in offsets.into_iter().enumerate() {
            let q = at(
                &partial,
                (40 + x).wrapping_add_signed(dx),
                (40 + y).wrapping_add_signed(dy),
            );
            if i == j {
                assert!(
                    q.into_iter().zip(bg_rgb).any(|(a, b)| a.abs_diff(b) > 45),
                    "plate {i}"
                );
            } else {
                assert_eq!(q, bg_rgb, "cross-talk {i}/{j}");
            }
        }
    }
    let full_mag = at(&partial, 100, 68);
    let half_mag = at(&partial, 80, 94);
    assert!(half_mag[1] > full_mag[1] + 35 && half_mag[1] < bg_rgb[1] - 25);
    assert_eq!(at(&partial, 78, 100), bg_rgb);
    cue.effect = Effect::Anamorphic;
    let lens = render(&cue, 0.5, bg);
    let scale = cue.lens.stretch;
    for &(x, y, color) in &MARKS[..4] {
        let px = (80. + (x as f32 - 40.) * (1. + 0.25 * scale)).floor() as usize;
        let py =
            (80. + (y as f32 - 40.) * 0.5_f32.powf(1. + 2. * cue.lens.squeeze)).floor() as usize;
        let sample = at(&lens, px, py);
        assert!(
            sample
                .into_iter()
                .zip(color)
                .all(|(a, b)| a.abs_diff(b) < 18),
            "squeezed swatch {x},{y}: {sample:?}"
        );
    }
    assert_eq!(at(&lens, 80, 120), bg_rgb);
}

#[test]
#[ignore = "requires GPU"]
fn registration_on_a_1080p_photo_callout_reuses_source_plates_after_a_paused_edit() {
    use crate::motion::{Cue, Curve, Effect, press::Source};
    use crate::project::{CALLOUTS, CalloutStyle, Layer};
    use base64::Engine as _;
    let mut p = Project {
        duration: 3.,
        ..Default::default()
    };
    p.background.map = false;
    let image = image::RgbaImage::from_fn(crate::import::PHOTO_PX, 640, |x, y| {
        image::Rgba([
            ((x / 32) % 8 * 36) as u8,
            ((y / 20) % 8 * 36) as u8,
            ((x + y) % 256) as u8,
            if (x / 80 + y / 80) % 3 == 0 { 0 } else { 255 },
        ])
    });
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(image)
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
    let mut card = Layer::new_callout_from(
        CALLOUTS
            .iter()
            .find(|p| p.style == CalloutStyle::PhRoundLabel)
            .unwrap(),
        [0., 0.],
    );
    if let Layer::Callout {
        photo,
        screen_anchor,
        offset,
        scale,
        ..
    } = &mut card
    {
        *photo = base64::engine::general_purpose::STANDARD.encode(bytes.into_inner()).into();
        *screen_anchor = Some([0.37, 0.54]);
        *offset = [0.13, -0.04];
        *scale = 2.;
    }
    p.insert_layer(0, card, Default::default());
    p.meta_mut(0).motion.entrance = Some(Cue {
        effect: Effect::Registration,
        curve: Curve::Linear,
        duration: 2.,
        ..Default::default()
    });
    let rs = test_rs();
    let tiles = TileCache::without_workers(std::env::temp_dir());
    let mut gpu = Gpu::new(&rs, [1920, 1080], &p);
    let render = |gpu: &mut Gpu, p: &Project| {
        gpu.render(|painter, rect, tex| {
            scene::paint(painter, rect, p, 1., None, &tiles, tex);
            assert!(tex.render_error.is_none(), "{:?}", tex.render_error);
        })
        .unwrap()
    };
    let first = render(&mut gpu, &p);
    p.meta_mut(0)
        .motion
        .entrance
        .as_mut()
        .unwrap()
        .registration
        .source = Source::Silhouette;
    let silhouette = render(&mut gpu, &p);
    assert!(
        first
            .iter()
            .zip(silhouette)
            .filter(|(a, b)| a.abs_diff(*b) > 12)
            .count()
            > 1000
    );
    p.meta_mut(0)
        .motion
        .entrance
        .as_mut()
        .unwrap()
        .registration
        .source = Source::Auto;
    assert!(first == render(&mut gpu, &p));
    let resident = |g: &Gpu| {
        g.ctx
            .tex_manager()
            .read()
            .allocated()
            .map(|(id, _)| *id)
            .collect::<std::collections::BTreeSet<_>>()
    };
    let ids = resident(&gpu);
    for _ in 0..3 {
        assert!(first == render(&mut gpu, &p));
    }
    assert_eq!(resident(&gpu), ids);
}
