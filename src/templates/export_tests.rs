#[test]
#[ignore = "requires GPU and FFmpeg"]
fn modern_templates_follow_original_clock_wrap_marker_and_match_encoded_frames() {
    use crate::project::Aspect;
    use crate::templates::{Scene, Variant};
    let rs = test_rs();
    let tiles = TileCache::without_workers(std::env::temp_dir());
    let cancel = AtomicBool::new(false);
    let temp = tempfile::tempdir().unwrap();
    for aspect in [Aspect::Landscape, Aspect::Portrait, Aspect::Square] {
        let mut p = Project {
            duration: 5.,
            ..Default::default()
        };
        p.background.map = false;
        p.export = ExportSettings {
            aspect,
            format: Format::WebM,
            ..es_mp4(384, 8)
        };
        let [w, h] = p.export.size();
        let mut paper = Scene {
            variant: Variant::Newspaper,
            ..Default::default()
        };
        paper.paper.phrase = "ride all the way to the water. The old ticket window".into();
        p.insert_layer(0, paper.layer(), Default::default());
        let mut g = Gpu::new(&rs, [w, h], &p);
        let render =
            |g: &mut Gpu, p: &Project, t| render_frame(g, p, t, 8, 1, &tiles, &cancel).unwrap().0;
        let warm = |px: &[u8; 4]| px[0] > 175 && px[1] > 165 && px[2] < 100;
        let middle = render(&mut g, &p, 2.4);
        let before = render(&mut g, &p, 1.35);
        assert!(
            middle.as_chunks::<4>().0.iter().filter(|x| warm(x)).count() > 35,
            "marker {aspect:?}"
        );
        assert_eq!(
            before.as_chunks::<4>().0.iter().filter(|x| warm(x)).count(),
            0
        );
        let mut blank = p.clone();
        let crate::project::Layer::Template { content, .. } = &mut blank.layers[0] else {
            unreachable!()
        };
        content.paper.phrase = "absent phrase".into();
        assert_eq!(
            render(&mut g, &blank, 2.4)
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|x| warm(x))
                .count(),
            0
        );
        image::save_buffer(
            std::env::temp_dir().join(format!("omv-template-paper-{aspect:?}.png")),
            &middle,
            w,
            h,
            image::ColorType::Rgba8,
        )
        .unwrap();
        let mut cut = p.clone();
        assert!(crate::timeline::split_layer(&mut cut, 0, 1.));
        let cut: Project = serde_json::from_slice(&serde_json::to_vec(&cut).unwrap()).unwrap();
        assert!(middle == render(&mut g, &cut, 2.4), "newspaper split clock");
        let mut trim = cut.clone();
        assert!(crate::timeline::trim_before(&mut trim, 1.));
        assert!(
            middle == render(&mut g, &trim, 1.4),
            "newspaper trimmed clock"
        );
        let mut metric = p.clone();
        metric.layers[0] = Scene::default().layer();
        let card = render(&mut g, &metric, 4.75);
        image::save_buffer(
            std::env::temp_dir().join(format!("omv-template-metric-{aspect:?}.png")),
            &card,
            w,
            h,
            image::ColorType::Rgba8,
        )
        .unwrap();
        let accents = |pixels: &[u8]| {
            pixels
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|px| px[0] > 195 && px[1] < 155 && px[2] < 90)
                .count()
        };
        assert!(accents(&card) > accents(&render(&mut g, &metric, 1.)) + 40);
        let mut metric_cut = metric.clone();
        assert!(crate::timeline::split_layer(&mut metric_cut, 0, 2.));
        assert!(
            card == render(&mut g, &metric_cut, 4.75),
            "metric split clock"
        );
        if aspect == Aspect::Square {
            crate::timeline::set_span(&mut metric.layers[0], 0., 2.5);
            let mut news = p.layers[0].clone();
            crate::timeline::set_span(&mut news, 2.5, 5.);
            metric.insert_layer(1, news, Default::default());
            let path = temp.path().join("modern.webm");
            run(&metric, &path, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
            let bytes = decoded_rgba(&path);
            let stride = (w * h * 4) as usize;
            assert_eq!(bytes.len(), 40 * stride);
            for frame in [0, 5, 15, 19, 20, 24, 32, 38] {
                let expected = render(&mut g, &metric, frame as f32 / 8.);
                let actual = &bytes[frame * stride..(frame + 1) * stride];
                let err: u64 = actual
                    .iter()
                    .zip(expected)
                    .map(|(a, b)| u64::from(a.abs_diff(b)))
                    .sum();
                assert!(
                    err < 6 * stride as u64,
                    "frame {frame} mean {}",
                    err as f64 / stride as f64
                );
            }
        }
    }
}

#[test]
#[ignore = "requires GPU and FFmpeg"]
fn rolling_counter_matches_calendar_wrap_seeks_and_encoded_endpoint() {
    use crate::{
        project::Aspect,
        templates::{
            Scene, Variant,
            roll::{Kind, Roll},
        },
    };
    let rs = test_rs();
    let tiles = TileCache::without_workers(std::env::temp_dir());
    let cancel = AtomicBool::new(false);
    let mut p = Project {
        duration: 3.,
        ..Default::default()
    };
    p.export = ExportSettings {
        aspect: Aspect::Square,
        format: Format::WebM,
        ..es_mp4(320, 12)
    };
    p.background.map = false;
    p.background.color = [12, 18, 24, 255];
    let s = Scene {
        variant: Variant::Rolling,
        roll: Roll {
            kind: Kind::Month,
            month: [10, 1],
            english: true,
            color: [58, 220, 190],
            ..Default::default()
        },
        ..Default::default()
    };
    p.insert_layer(0, s.clone().layer(), Default::default());
    let mut g = Gpu::new(&rs, [320, 320], &p);
    let render =
        |g: &mut Gpu, p: &Project, t| render_frame(g, p, t, 12, 1, &tiles, &cancel).unwrap().0;
    let first = render(&mut g, &p, 0.);
    let middle = render(&mut g, &p, 1.25);
    let last = render(&mut g, &p, 2.75);
    assert!(first == render(&mut g, &p, 0.125));
    assert!(middle != first && last != middle && first != last);
    let chroma = |c: &[u8; 4]| c[1] > 100 && c[1].saturating_sub(c[0]) > 65;
    let centers = |pixels: &[u8]| {
        pixels[141 * 320 * 4..179 * 320 * 4]
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|px| chroma(px))
            .count()
    };
    assert!(centers(&first) > 150 && centers(&last) > 150);
    let mut single = p.clone();
    let mut frozen = s.clone();
    frozen.roll.month = [1, 1];
    single.layers[0] = frozen.layer();
    let february = render(&mut g, &single, 0.);
    assert!(
        last[141 * 320 * 4..179 * 320 * 4] == february[141 * 320 * 4..179 * 320 * 4],
        "wrap lands on February"
    );
    let mut cut = p.clone();
    assert!(crate::timeline::split_layer(&mut cut, 0, 0.75));
    assert!(middle == render(&mut g, &cut, 1.25));
    assert!(crate::timeline::trim_before(&mut cut, 0.75));
    assert!(middle == render(&mut g, &cut, 0.5));
    for kind in [Kind::Number, Kind::Weekday, Kind::Month] {
        let mut alt = s.clone();
        alt.roll.kind = kind;
        alt.roll.from = 10;
        alt.roll.to = -2;
        let mut variant = p.clone();
        variant.layers[0] = alt.clone().layer();
        let regular = render(&mut g, &variant, 1.4);
        image::save_buffer(
            std::env::temp_dir().join(format!("omv-template-roll-{kind:?}.png")),
            &regular,
            320,
            320,
            image::ColorType::Rgba8,
        )
        .unwrap();
        alt.roll.curve = 0.;
        variant.layers[0] = alt.clone().layer();
        assert!(regular != render(&mut g, &variant, 1.4));
        alt.roll.spacing = 1.75;
        alt.roll.speed = 0.5;
        variant.layers[0] = alt.layer();
        assert!(regular != render(&mut g, &variant, 1.4));
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("month.webm");
    run(&p, &path, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let decoded = decoded_rgba(&path);
    let stride = 320 * 320 * 4;
    assert_eq!(decoded.len(), stride * 36);
    for i in [0, 7, 15, 18, 26, 34] {
        let expected = render(&mut g, &p, i as f32 / 12.);
        let actual = &decoded[i * stride..(i + 1) * stride];
        let mut err = 0u64;
        let mut n = 0;
        for (a, e) in actual
            .as_chunks::<4>()
            .0
            .iter()
            .zip(expected.as_chunks::<4>().0)
        {
            if chroma(a) || chroma(e) {
                for k in 0..3 {
                    err += u64::from(a[k].abs_diff(e[k]));
                    n += 1;
                }
            }
        }
        assert!(n > 300 && err < n * 30, "frame {i}, {err}/{n}");
    }
    for aspect in [Aspect::Portrait, Aspect::Landscape] {
        p.export.aspect = aspect;
        let size = p.export.size();
        let mut g = Gpu::new(&rs, size, &p);
        for kind in Kind::ALL {
            let mut varied = s.clone();
            varied.roll.kind = kind;
            varied.roll.from = i64::MIN;
            varied.roll.to = i64::MAX;
            varied.roll.english = false;
            varied.roll.laps = 5;
            p.layers[0] = varied.layer();
            crate::timeline::set_span(&mut p.layers[0], 0., 0.2);
            let start = render(&mut g, &p, 0.);
            let last = render(&mut g, &p, 0.195);
            assert!(start != last, "{kind:?} on a short {aspect:?} clip");
            assert!(last.as_chunks::<4>().0.iter().filter(|c| chroma(c)).count() > 25);
            assert!(last == render(&mut g, &p, 0.195));
        }
    }
}

#[test]
#[ignore = "requires GPU"]
fn template_text_blocks_follow_authored_frame_offsets_scale_and_clip() {
    use crate::templates::{Block, Scene, Variant};
    let rs = test_rs();
    let tiles = TileCache::without_workers(std::env::temp_dir());
    let cancel = AtomicBool::new(false);
    let mut p = Project {
        duration: 5.,
        ..Default::default()
    };
    p.background.map = false;
    let mut g = Gpu::new(&rs, [432, 432], &p);
    let mut render = |s: Scene| {
        p.layers = vec![s.layer()];
        p.ensure_ids();
        render_frame(&mut g, &p, 4.5, 24, 1, &tiles, &cancel)
            .unwrap()
            .0
    };
    fn bounds(a: &[u8], b: &[u8]) -> (i32, i32, i32, i32) {
        let (mut left, mut top, mut right, mut bottom) = (432, 432, -1, -1);
        for (n, (a, b)) in a
            .as_chunks::<4>()
            .0
            .iter()
            .zip(b.as_chunks::<4>().0)
            .enumerate()
        {
            if (0..3).any(|c| a[c].abs_diff(b[c]) > 20) {
                let x = n as i32 % 432;
                let y = n as i32 / 432;
                left = left.min(x);
                right = right.max(x);
                top = top.min(y);
                bottom = bottom.max(y);
            }
        }
        assert!(right >= left && bottom >= top, "expected visible text");
        (left, top, right, bottom)
    }
    for k in 0..5 {
        let scene = |word: &str, block: Block| {
            let mut s = Scene::default();
            match k {
                0 => {
                    s.metric.target = word.into();
                    s.metric.unit.clear();
                    s.metric.value_block = block;
                }
                1 => {
                    s.metric.tagline = word.into();
                    s.metric.tagline_block = block;
                }
                2 => {
                    s.metric.description = word.into();
                    s.metric.event_block = block;
                }
                3 => {
                    s.variant = Variant::Newspaper;
                    s.paper.headline = word.into();
                    s.paper.headline_block = block;
                }
                _ => {
                    s.variant = Variant::Newspaper;
                    s.paper.body = word.into();
                    s.paper.body_block = block;
                }
            }
            s
        };
        let empty = render(scene("", Block::default()));
        let regular = bounds(&render(scene("185", Block::default())), &empty);
        let moved = bounds(
            &render(scene(
                "185",
                Block {
                    x: 5.,
                    y: -3.,
                    ..Default::default()
                },
            )),
            &empty,
        );
        for (delta, want) in [(moved.0 - regular.0, 22), (moved.1 - regular.1, -13)] {
            assert!((delta - want).abs() <= 3, "block {k}: {delta} vs {want}");
        }
        let large = bounds(
            &render(scene(
                "185",
                Block {
                    scale: 1.5,
                    ..Default::default()
                },
            )),
            &empty,
        );
        assert!(
            large.2 - large.0 > regular.2 - regular.0 + 2,
            "block {k} must grow"
        );
        let clipped = scene(
            &"Sông ".repeat(1800),
            Block {
                scale: 3.,
                x: -50.,
                y: 50.,
            },
        );
        assert!(render(clipped.clone()) == render(clipped));
    }
}

#[test]
#[ignore = "requires GPU and FFmpeg"]
fn comment_templates_render_timed_people_faces_bounds_and_decoded_webm() {
    use crate::{
        project::Aspect,
        templates::{
            Scene, Variant,
            comments::{Comments, Layout, Platform},
        },
    };
    let rs = test_rs();
    let tiles = TileCache::without_workers(std::env::temp_dir());
    let cancel = AtomicBool::new(false);
    let tmp = tempfile::tempdir().unwrap();
    let avatar = tmp.path().join("avatar.png");
    let img = image::RgbaImage::from_fn(160, 80, |x, _| {
        image::Rgba(if (40..120).contains(&x) {
            [245, 15, 190, 255]
        } else {
            [2, 233, 35, 255]
        })
    });
    img.save(&avatar).unwrap();
    let mut p = Project {
        duration: 2.,
        ..Default::default()
    };
    p.background.map = false;
    p.background.color = [21, 28, 36, 255];
    let mut comments = Comments {
        delay: 0.25,
        gap: 0.28,
        ..Default::default()
    };
    comments.people[0].load_avatar(&avatar).unwrap();
    comments.people[0].verified = true;
    let composition = |c: Comments| {
        let mut l = Scene {
            variant: Variant::Comments,
            comments: Some(c),
            ..Default::default()
        }
        .layer();
        crate::timeline::set_span(&mut l, 0., 2.);
        l
    };
    p.insert_layer(0, composition(comments.clone()), Default::default());
    for aspect in [Aspect::Landscape, Aspect::Portrait, Aspect::Square] {
        p.export = ExportSettings {
            aspect,
            format: Format::WebM,
            ..es_mp4(360, 12)
        };
        let [w, h] = p.export.size();
        let mut gpu = Gpu::new(&rs, [w, h], &p);
        let render = |gpu: &mut Gpu, project: &Project, t: f32| {
            render_frame(gpu, project, t, 12, 1, &tiles, &cancel)
                .unwrap()
                .0
        };
        let mut hidden = p.clone();
        hidden.meta_mut(0).hidden = true;
        let blank = render(&mut gpu, &hidden, 0.);
        let mut frames = Vec::new();
        for platform in Platform::ALL {
            let mut c = comments.clone();
            c.platform = platform;
            for layout in [Layout::Scattered, Layout::Stacked] {
                c.layout = layout;
                p.layers[0] = composition(c.clone());
                assert!(blank == render(&mut gpu, &p, 0.125));
                let early = render(&mut gpu, &p, 0.5);
                let full = render(&mut gpu, &p, 1.75);
                assert!(early != full);
                let changed =
                    |px: &[u8; 4], bg: &[u8; 4]| (0..3).any(|k| px[k].abs_diff(bg[k]) > 25);
                if aspect == Aspect::Square && layout == Layout::Scattered {
                    let union = gpu.tex.title_hits.iter().find(|(i, _)| *i == 0).unwrap().1;
                    let mut gaps = 0;
                    let mut paper = 0;
                    for y in (union.top() as i32 + 1..union.bottom() as i32 - 1).step_by(4) {
                        for x in (union.left() as i32 + 1..union.right() as i32 - 1).step_by(4) {
                            let at = egui::pos2(x as f32 + 0.5, y as f32 + 0.5);
                            let k = (y as usize * w as usize + x as usize) * 4;
                            if full[k..k + 4] == blank[k..k + 4] && !gpu.tex.title_hit(0, at) {
                                gaps += 1;
                            }
                            if full[k] > 230 && full[k + 1] > 230 && gpu.tex.title_hit(0, at) {
                                paper += 1;
                            }
                        }
                    }
                    assert!(
                        gaps > 60 && paper > 100,
                        "comment gaps {gaps}, hit cards {paper}"
                    );
                }
                let mut min = h;
                let mut max = 0;
                let mut pixels = 0;
                for (i, (px, bg)) in full
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .zip(blank.as_chunks::<4>().0)
                    .enumerate()
                {
                    if changed(px, bg) {
                        let y = i as u32 / w;
                        min = min.min(y);
                        max = max.max(y);
                        pixels += 1;
                    }
                }
                assert!(
                    pixels > 900
                        && min >= (h as f32 * c.top) as u32 - 1
                        && max <= (h as f32 * c.bottom) as u32 + 1,
                    "{aspect:?} {platform:?} {layout:?}: {min}..{max}"
                );
                let colored = |r: &[u8; 4]| r[0] > 200 && r[2] > 140 && r[1] < 65;
                assert!(
                    early
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .filter(|px| colored(px))
                        .count()
                        > 30
                );
                assert!(early == render(&mut gpu, &p, 0.5));
                assert!(frames.iter().all(|previous: &Vec<u8>| previous != &full));
                if aspect == Aspect::Square {
                    image::save_buffer(
                        std::env::temp_dir()
                            .join(format!("omv-comments-{platform:?}-{layout:?}.png")),
                        &full,
                        w,
                        h,
                        image::ColorType::Rgba8,
                    )
                    .unwrap();
                }
                frames.push(full);
            }
        }
        let mut cut = p.clone();
        assert!(crate::timeline::split_layer(&mut cut, 0, 0.75));
        let reference = render(&mut gpu, &p, 1.5);
        assert!(reference == render(&mut gpu, &cut, 1.5));
        assert!(crate::timeline::trim_before(&mut cut, 0.75));
        assert!(reference == render(&mut gpu, &cut, 0.75));
        if aspect == Aspect::Square {
            let mut crowded = comments.clone();
            crowded.people = vec![crowded.people[0].clone(); 80];
            crowded.people[2].body = "Đường ven sông ".repeat(800);
            crowded.people[1].name = "".into();
            crowded.layout = Layout::Stacked;
            crowded.gap = 0.08;
            crowded.top = 0.68;
            crowded.bottom = 0.82;
            let mut tall = p.clone();
            tall.layers[0] = composition(crowded.clone());
            let dense = render(&mut gpu, &tall, 1.75);
            assert!(dense != blank && dense == render(&mut gpu, &tall, 1.75));
            assert!(
                dense[..(0.67 * h as f32) as usize * w as usize * 4]
                    == blank[..(0.67 * h as f32) as usize * w as usize * 4]
            );
            crowded.delay = 3.;
            tall.layers[0] = composition(crowded.clone());
            assert!(blank == render(&mut gpu, &tall, 1.75));
            crowded.people.clear();
            crowded.delay = 0.;
            tall.layers[0] = composition(crowded);
            assert!(blank == render(&mut gpu, &tall, 1.75));
            assert!(!gpu.tex.title_hits.iter().any(|(i, _)| *i == 0));
            let file = tmp.path().join("comments.webm");
            run(&p, &file, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
            let stride = (w * h * 4) as usize;
            let bytes = decoded_rgba(&file);
            assert_eq!(bytes.len(), 24 * stride);
            for i in [2, 4, 8, 13, 19, 22] {
                let expected = render(&mut gpu, &p, i as f32 / 12.);
                let mut sum = 0u64;
                let mut n = 0;
                for ((a, b), bg) in bytes[i * stride..(i + 1) * stride]
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .zip(expected.as_chunks::<4>().0)
                    .zip(blank.as_chunks::<4>().0)
                {
                    if (0..3).any(|k| a[k].abs_diff(bg[k]) > 25 || b[k].abs_diff(bg[k]) > 25) {
                        for k in 0..3 {
                            n += 1;
                            sum += u64::from(a[k].abs_diff(b[k]));
                        }
                    }
                }
                assert!(n == 0 || sum < n * 22, "frame {i} error {sum}/{n}");
            }
        }
    }
}

#[test]
#[ignore = "requires GPU"]
fn comment_motion_maps_two_uploaded_avatars_to_independent_ink_plates() {
    use crate::{
        motion::{Cue, Curve, Effect, press::Source},
        templates::{
            Scene, Variant,
            comments::{Comments, Layout, Platform},
        },
    };
    let tmp = tempfile::tempdir().unwrap();
    let mut comments = Comments {
        platform: Platform::Facebook,
        layout: Layout::Stacked,
        gap: 0.08,
        ..Default::default()
    };
    comments.people.truncate(2);
    for (i, rgba) in [[0, 255, 255, 255], [255, 0, 255, 255], [255, 255, 255, 255]]
        .into_iter()
        .enumerate()
    {
        image::RgbaImage::from_pixel(50, 50, image::Rgba(rgba))
            .save(tmp.path().join(format!("{i}.png")))
            .unwrap();
    }
    let mut p = Project {
        duration: 4.,
        ..Default::default()
    };
    p.background.map = false;
    let make = |c: Comments| {
        Scene {
            variant: Variant::Comments,
            comments: Some(c),
            ..Default::default()
        }
        .layer()
    };
    for person in &mut comments.people {
        person.load_avatar(&tmp.path().join("2.png")).unwrap();
    }
    p.insert_layer(0, make(comments.clone()), Default::default());
    let mut cue = Cue {
        effect: Effect::Registration,
        curve: Curve::Linear,
        duration: 2.,
        ..Default::default()
    };
    cue.registration.source = Source::Process;
    cue.registration.spread = 0.65;
    cue.registration.angle = 0.;
    let rs = test_rs();
    let mut gpu = Gpu::new(&rs, [480, 480], &p);
    let tiles = TileCache::without_workers(std::env::temp_dir());
    let cancel = AtomicBool::new(false);
    let render =
        |g: &mut Gpu, p: &Project, t| render_frame(g, p, t, 20, 1, &tiles, &cancel).unwrap().0;
    let regular_white = render(&mut gpu, &p, 1.);
    p.meta_mut(0).motion.entrance = Some(cue.clone());
    let plates_white = render(&mut gpu, &p, 1.);
    let mut all = comments.clone();
    for (i, person) in all.people.iter_mut().enumerate() {
        person
            .load_avatar(&tmp.path().join(format!("{i}.png")))
            .unwrap();
    }
    p.layers[0] = make(all.clone());
    let plates_both = render(&mut gpu, &p, 1.);
    let differs = |a: &[u8; 4], b: &[u8; 4]| (0..3).any(|k| a[k].abs_diff(b[k]) > 18);
    for i in 0..2 {
        let mut one = comments.clone();
        one.people[i] = all.people[i].clone();
        p.layers[0] = make(one);
        p.meta_mut(0).motion.entrance = None;
        let normal = render(&mut gpu, &p, 1.);
        p.meta_mut(0).motion.entrance = Some(cue.clone());
        let plates = render(&mut gpu, &p, 1.);
        let mut ink = 0;
        for (j, actual) in plates.as_chunks::<4>().0.iter().enumerate() {
            if !differs(
                &regular_white.as_chunks::<4>().0[j],
                &normal.as_chunks::<4>().0[j],
            ) && differs(actual, &plates_white.as_chunks::<4>().0[j])
                && !differs(actual, &plates_both.as_chunks::<4>().0[j])
            {
                ink += 1;
            }
        }
        assert!(
            ink > 100,
            "avatar {i} needs its own displaced ink, got {ink} pixels"
        );
    }
    p.layers[0] = make(all);
    for effect in [Effect::Rise, Effect::Domino] {
        p.meta_mut(0).motion.entrance = Some(Cue {
            effect,
            ..cue.clone()
        });
        let image = render(&mut gpu, &p, 1.5);
        let bounds = gpu.tex.title_hits.iter().find(|(i, _)| *i == 0).unwrap().1;
        let mut gaps = 0;
        let mut hit = 0;
        for y in (bounds.top().max(0.) as usize..bounds.bottom().min(480.) as usize).step_by(3) {
            for x in (bounds.left().max(0.) as usize..bounds.right().min(480.) as usize).step_by(3)
            {
                let pick = gpu
                    .tex
                    .title_hit(0, egui::pos2(x as f32 + 0.5, y as f32 + 0.5));
                let rgb = &image[(y * 480 + x) * 4..(y * 480 + x) * 4 + 3];
                if !pick {
                    gaps += 1;
                } else if rgb.iter().all(|v| *v > 208) {
                    hit += 1;
                }
            }
        }
        assert!(
            gaps > 30 && hit > 100,
            "{effect:?} gaps {gaps}, visible hits {hit}"
        );
    }
}

#[test]
#[ignore = "requires GPU and FFmpeg"]
fn subscribe_card_keys_avatar_click_and_bell_match_decoded_audio_and_video() {
    use crate::{
        keyframes::Keyframe,
        project::{Aspect, Ease},
        templates::{
            Scene, Variant,
            subscribe::{BELL, CLICK, Card, Style},
        },
    };
    let tmp = tempfile::tempdir().unwrap();
    let rs = test_rs();
    let tiles = TileCache::without_workers(std::env::temp_dir());
    let cancel = AtomicBool::new(false);
    let avatar = tmp.path().join("avatar.png");
    image::RgbaImage::from_pixel(64, 64, image::Rgba([20, 228, 176, 255]))
        .save(&avatar)
        .unwrap();
    let mut c = Card::new(Style::Bell);
    c.avatar = Some(crate::templates::comments::load_avatar(&avatar).unwrap());
    c.button = [221, 42, 30];
    c.pressed = [82, 158, 207];
    c.width = 78.;
    let mut p = Project {
        duration: 2.,
        ..Default::default()
    };
    p.background.map = false;
    p.background.color = [17, 26, 35, 255];
    let layer = |c: Card| {
        let mut l = Scene {
            variant: Variant::Subscribe,
            subscribe: Some(c),
            ..Default::default()
        }
        .layer();
        crate::timeline::set_span(&mut l, 0., 2.);
        l
    };
    p.insert_layer(0, layer(c.clone()), Default::default());
    for aspect in [Aspect::Landscape, Aspect::Portrait, Aspect::Square] {
        p.export = ExportSettings {
            aspect,
            format: Format::WebM,
            ..es_mp4(360, 25)
        };
        let [w, h] = p.export.size();
        let mut g = Gpu::new(&rs, [w, h], &p);
        let render =
            |g: &mut Gpu, p: &Project, t| render_frame(g, p, t, 25, 1, &tiles, &cancel).unwrap().0;
        let early = render(&mut g, &p, 0.6);
        let late = render(&mut g, &p, 1.52);
        let count = |pix: &[u8], target: [u8; 3]| {
            pix.as_chunks::<4>()
                .0
                .iter()
                .filter(|px| (0..3).all(|k| px[k].abs_diff(target[k]) < 12))
                .count()
        };
        assert!(count(&early, c.button) > 130 && count(&late, c.button) < 6);
        assert!(count(&late, c.pressed) > 130 && count(&early, c.pressed) < 6);
        assert!(count(&early, [20, 228, 176]) > 30 && count(&late, [20, 228, 176]) > 30);
        let mut finish = p.clone();
        finish.meta_mut(0).hidden = true;
        assert!(render(&mut g, &p, 2.) == render(&mut g, &finish, 2.));
        let cut_time = 0.8;
        let mut cut = p.clone();
        assert!(crate::timeline::split_layer(&mut cut, 0, cut_time));
        assert!(late == render(&mut g, &cut, 1.52));
        assert!(crate::timeline::trim_before(&mut cut, cut_time));
        assert!(late == render(&mut g, &cut, 1.52 - cut_time));
        let mut moved = c.clone();
        for (time, x, width) in [(0., 0.25, 20.), (1., 0.75, 90.)] {
            moved.tracks.x.insert(Keyframe {
                time,
                value: x,
                ease: Ease::Linear,
            });
            moved.tracks.size.insert(Keyframe {
                time,
                value: width,
                ease: Ease::Linear,
            });
        }
        let mut keyed = p.clone();
        keyed.layers[0] = layer(moved.clone());
        render(&mut g, &keyed, 0.4);
        let a = g.tex.title_hits[0].1;
        render(&mut g, &keyed, 1.6);
        let b = g.tex.title_hits[0].1;
        assert!(b.width() > a.width() * 1.7 && (b.center().x - a.center().x) > w as f32 * 0.25);
        // A one-tenth-second clip fits the entire animation. Oversized labels,
        // empty text and the narrowest permitted card must stay inside its hit box.
        let mut tiny = p.clone();
        let mut narrow = Card::new(Style::Thai);
        narrow.channel.clear();
        narrow.tagline.clear();
        narrow.before = "長いラベル • Đi bộ ".repeat(100);
        narrow.after.clear();
        narrow.width = 12.;
        tiny.layers[0] = layer(narrow);
        crate::timeline::set_span(&mut tiny.layers[0], 0., 0.1);
        let early_tiny = render(&mut g, &tiny, 0.02);
        let bounds = g.tex.title_hits[0].1;
        assert!((bounds.width() - w as f32 * 0.12).abs() < 0.1);
        assert_ne!(early_tiny, render(&mut g, &tiny, 0.08));
        assert!(render(&mut g, &tiny, 0.1) == render(&mut g, &finish, 0.1));
        if aspect != Aspect::Square {
            continue;
        }
        for style in Style::ALL {
            let mut variant = Card::new(style);
            variant.width = 90.;
            variant.letter = style == Style::Thai;
            let mut sample = p.clone();
            sample.layers[0] = layer(variant);
            let frame = render(
                &mut g,
                &sample,
                if style == Style::Bell { 1.56 } else { 0.5 },
            );
            image::save_buffer(
                std::env::temp_dir().join(format!("omv-subscribe-{style:?}.png")),
                &frame,
                w,
                h,
                image::ColorType::Rgba8,
            )
            .unwrap();
        }
        for (format, name) in [
            (Format::WebM, "subscribe.webm"),
            (Format::Mp4, "subscribe.mp4"),
        ] {
            p.export.format = format;
            let file = tmp.path().join(name);
            run(&p, &file, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
            let rgba = decoded_rgba(&file);
            let stride = (w * h * 4) as usize;
            assert_eq!(rgba.len(), 50 * stride);
            for i in [6, 17, 18, 22, 36, 37, 39, 47] {
                let expected = render(&mut g, &p, i as f32 / 25.);
                let actual = &rgba[i * stride..(i + 1) * stride];
                let mut n = 0;
                let mut sum = 0u64;
                for (a, e) in actual
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .zip(expected.as_chunks::<4>().0)
                {
                    if e[0] > 50 || e[1] > 70 {
                        for k in 0..3 {
                            sum += u64::from(a[k].abs_diff(e[k]));
                            n += 1;
                        }
                    }
                }
                assert!(n > 200 && sum < n * 13, "{format:?} frame {i}: {sum}/{n}");
            }
            let audio = Command::new(ffmpeg_path())
                .args(["-v", "error", "-protocol_whitelist", "file,pipe,fd", "-i"])
                .arg(&file)
                .args([
                    "-map", "0:a:0", "-ac", "2", "-ar", "48000", "-f", "f32le", "-",
                ])
                .output()
                .unwrap();
            assert!(audio.status.success());
            let audio = audio
                .stdout
                .as_chunks::<4>()
                .0
                .iter()
                .map(|a| f32::from_le_bytes(*a))
                .collect::<Vec<_>>();
            for sec in [2. * CLICK, 2. * BELL] {
                let idx = crate::audio::sample_index(sec) * 2;
                let energy = |s: &[f32]| s.iter().map(|x| x * x).sum::<f32>() / s.len() as f32;
                assert!(
                    energy(&audio[idx - 2200..idx - 1240]) < 1e-6
                        && energy(&audio[idx..idx + 960]) > 0.002,
                    "{format:?} onset at {sec}"
                );
                let expected = crate::motion::sound::Schedule::from_project(&p)
                    .stream(sec)
                    .take(960)
                    .collect::<Vec<_>>();
                let got = &audio[idx..idx + 960];
                let dot = expected.iter().zip(got).map(|(a, b)| a * b).sum::<f32>();
                assert!(
                    dot / (energy(&expected) * energy(got)).sqrt() / 960. > 0.90,
                    "{format:?} waveform at {sec}"
                );
            }
        }
    }
}

#[test]
#[ignore = "requires GPU and FFmpeg"]
fn notification_templates_preserve_layers_keys_visibility_and_encoded_frames() {
    use crate::{
        keyframes::Keyframe,
        project::Aspect,
        templates::{
            Scene, Variant,
            notification::{Emblem, Notice},
        },
    };
    let rs = test_rs();
    let tiles = TileCache::without_workers(std::env::temp_dir());
    let cancel = AtomicBool::new(false);
    let tmp = tempfile::tempdir().unwrap();
    let layer = |n: Notice, v: Variant| {
        let mut layer = Scene {
            variant: v,
            notification: Some(n),
            ..Default::default()
        }
        .layer();
        crate::timeline::set_span(&mut layer, 0., 2.);
        layer
    };
    for aspect in [Aspect::Square, Aspect::Portrait, Aspect::Landscape] {
        let mut p = Project {
            duration: 2.,
            ..Default::default()
        };
        p.export = ExportSettings {
            aspect,
            format: Format::WebM,
            ..es_mp4(360, 12)
        };
        p.background.map = false;
        p.background.color = [18, 27, 36, 255];
        let [w, h] = p.export.size();
        for v in [Variant::CompactNotification, Variant::PhoneNotification] {
            let phone = v == Variant::PhoneNotification;
            let mut n = Notice::for_variant(v);
            n.width = if phone { 34. } else { 76. };
            n.card = [209, 235, 245];
            n.icon = [193, 58, 93];
            n.ink = [35, 48, 62];
            n.emblem = Emblem::Map;
            if p.layers.is_empty() {
                p.insert_layer(0, layer(n.clone(), v), Default::default());
            } else {
                p.layers[0] = layer(n.clone(), v);
            }
            let mut gpu = Gpu::new(&rs, [w, h], &p);
            let render = |g: &mut Gpu, p: &Project, t| {
                render_frame(g, p, t, 12, 1, &tiles, &cancel).unwrap().0
            };
            let mid = render(&mut gpu, &p, 1.0);
            let hit = gpu.tex.title_hits[0].1;
            if phone {
                assert!(hit.height() > hit.width() * 2. && hit.height() <= h as f32);
            } else {
                assert!(hit.width() > hit.height() * 2.);
            }
            let colors = |frame: &[u8], c: [u8; 3]| {
                frame
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .filter(|px| (0..3).all(|k| px[k].abs_diff(c[k]) < 8))
                    .count()
            };
            assert!(colors(&mid, n.icon) > 6, "icon {v:?} {aspect:?}");
            let mut hidden = p.clone();
            hidden.meta_mut(0).hidden = true;
            assert!(render(&mut gpu, &p, 0.) == render(&mut gpu, &hidden, 0.));
            assert!(render(&mut gpu, &p, 2.) == render(&mut gpu, &hidden, 2.));
            let mut cut = p.clone();
            assert!(crate::timeline::split_layer(&mut cut, 0, 0.5));
            assert!(render(&mut gpu, &cut, 1.) == mid);
            assert!(crate::timeline::trim_before(&mut cut, 0.5));
            assert!(render(&mut gpu, &cut, 0.5) == mid);
            let elt = |a: Vec<u8>, b: &[u8]| {
                a.iter()
                    .zip(b)
                    .filter(|(x, y)| x.abs_diff(**y) > 10)
                    .count()
            };
            let edit = |g: &mut Gpu, n: Notice, t| {
                let mut changed = p.clone();
                changed.layers[0] = layer(n, v);
                render(g, &changed, t)
            };
            let mut options = n.clone();
            options.speed = 0.3;
            options.stagger = 2.5;
            assert!(elt(edit(&mut gpu, options, 0.40), &render(&mut gpu, &p, 0.40)) > 30);
            let mut long = n.clone();
            long.body = "A longer path by the river. 港湾 ".repeat(15);
            long.max_lines = 4;
            let extended = edit(&mut gpu, long.clone(), 1.);
            long.max_lines = 1;
            assert!(elt(edit(&mut gpu, long, 1.), &extended) > 40);
            if phone {
                let mut opt = n.clone();
                opt.status = false;
                assert!(elt(edit(&mut gpu, opt.clone(), 1.), &mid) > 8);
                opt = n.clone();
                opt.stack = true;
                assert!(elt(edit(&mut gpu, opt.clone(), 1.), &mid) > 12);
                opt = n.clone();
                opt.light = false;
                assert!(elt(edit(&mut gpu, opt.clone(), 1.), &mid) > 80);
                opt = n.clone();
                opt.frame = false;
                edit(&mut gpu, opt, 1.);
                assert!(gpu.tex.title_hits[0].1.height() < hit.height() * 0.55);
            }
            let mut keyed = n.clone();
            for (time, x, size) in [(0., 0.30, 20.), (1., 0.70, 55.)] {
                keyed.tracks.x.insert(Keyframe {
                    time,
                    value: x,
                    ease: crate::project::Ease::Linear,
                });
                keyed.tracks.size.insert(Keyframe {
                    time,
                    value: size,
                    ease: crate::project::Ease::Linear,
                });
            }
            edit(&mut gpu, keyed.clone(), 0.5);
            let a = gpu.tex.title_hits[0].1;
            edit(&mut gpu, keyed, 1.5);
            let b = gpu.tex.title_hits[0].1;
            assert!(b.width() > a.width() * 1.4 && b.center().x > a.center().x + 0.18 * w as f32);
            if aspect == Aspect::Square {
                image::save_buffer(
                    std::env::temp_dir().join(format!("omv-{v:?}.png")),
                    &mid,
                    w,
                    h,
                    image::ColorType::Rgba8,
                )
                .unwrap();
                let path = tmp.path().join(format!("{v:?}.webm"));
                run(&p, &path, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
                let decoded = decoded_rgba(&path);
                let stride = (w * h * 4) as usize;
                assert_eq!(decoded.len(), 24 * stride);
                for k in [0, 2, 6, 12, 23] {
                    let expected = render(&mut gpu, &p, k as f32 / 12.);
                    let actual = &decoded[k * stride..(k + 1) * stride];
                    let mut err = 0u64;
                    let mut count = 0u64;
                    for (a, b) in actual
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .zip(expected.as_chunks::<4>().0)
                    {
                        if b[0] > 70 || b[1] > 80 {
                            for i in 0..3 {
                                err += u64::from(a[i].abs_diff(b[i]));
                                count += 1;
                            }
                        }
                    }
                    assert!(
                        count > 10 && err < 16 * count,
                        "{v:?} frame {k}: {err}/{count}"
                    );
                }
            }
        }
    }
}

#[test]
#[ignore = "requires GPU and FFmpeg"]
fn search_box_animates_typing_pointer_and_zoom_and_matches_encoded_frames() {
    use crate::{
        keyframes::Keyframe,
        project::{Aspect, Ease},
        templates::{Scene, Variant, search::SearchBox},
    };
    let rs = test_rs();
    let tiles = TileCache::without_workers(std::env::temp_dir());
    let cancel = AtomicBool::new(false);
    let tmp = tempfile::tempdir().unwrap();
    let layer = |search: SearchBox, duration| {
        let mut l = Scene {
            variant: Variant::Search,
            search: Some(search),
            ..Default::default()
        }
        .layer();
        crate::timeline::set_span(&mut l, 0., duration);
        l
    };
    for aspect in [Aspect::Landscape, Aspect::Portrait, Aspect::Square] {
        let mut project = Project {
            duration: 2.,
            ..Default::default()
        };
        project.export = ExportSettings {
            aspect,
            format: Format::WebM,
            ..es_mp4(480, 16)
        };
        project.background.map = false;
        project.background.color = [21, 30, 40, 255];
        let search = SearchBox {
            width: 86.,
            field_color: [211, 232, 238],
            query_color: [24, 49, 66],
            button_color: [218, 128, 69],
            word_color: [248, 201, 92],
            ..Default::default()
        };
        project.insert_layer(0, layer(search.clone(), 2.), Default::default());
        let [w, h] = project.export.size();
        let mut gpu = Gpu::new(&rs, [w, h], &project);
        let render =
            |g: &mut Gpu, p: &Project, t| render_frame(g, p, t, 16, 1, &tiles, &cancel).unwrap().0;
        let different = |a: &[u8], b: &[u8]| {
            a.iter()
                .zip(b)
                .filter(|(a, b)| a.abs_diff(**b) > 12)
                .count()
        };
        let matches = |px: &[u8; 4], color: [u8; 3]| (0..3).all(|i| px[i].abs_diff(color[i]) < 9);
        let center = egui::pos2(w as f32 / 2., h as f32 / 2.);
        let u = w as f32 * 0.86 / 600.;
        let scene = |box_: SearchBox| {
            let mut p = project.clone();
            p.layers[0] = layer(box_, 2.);
            p
        };
        let early = render(&mut gpu, &project, 0.35);
        let complete = render(&mut gpu, &project, 1.05);
        let bounds = gpu.tex.title_hits[0].1;
        assert!(gpu.tex.title_hit(0, center));
        assert!(
            !gpu.tex.title_hit(0, center - egui::vec2(0., 52. * u)),
            "gap before field"
        );
        assert!((bounds.width() - 600. * u).abs() < 0.6);
        assert!(different(&early, &complete) > 8);
        // Find the colored button fills in a row clear of their text.
        let y = (center.y + 49. * u).round() as usize;
        let row = &complete[(y * w as usize * 4)..((y + 1) * w as usize * 4)];
        let mut runs = Vec::new();
        let mut start = None;
        for (x, px) in row.as_chunks::<4>().0.iter().enumerate() {
            if matches(px, search.button_color) {
                start.get_or_insert(x);
            } else if let Some(left) = start.take() {
                runs.push((left, x));
            }
        }
        assert_eq!(runs.len(), 2, "{aspect:?} {runs:?}");
        let tip_at = |r: (usize, usize)| egui::pos2((r.0 + r.1) as f32 / 2., center.y + 57.5 * u);
        let press = render(&mut gpu, &project, 1.65);
        let white_pointer = |tip: egui::Pos2| {
            let x = tip.x.round() as usize;
            let y = tip.y.round() as usize;
            (y..y + (18. * u) as usize)
                .flat_map(|yy| {
                    (x..x + (11. * u) as usize).map(move |xx| (yy * w as usize + xx) * 4)
                })
                .filter(|&i| press[i..i + 3].iter().all(|v| *v > 220))
                .count()
        };
        assert!(
            white_pointer(tip_at(runs[0])) > 2 && white_pointer(tip_at(runs[1])) == 0,
            "cursor misses left button"
        );
        let mut solo = search.clone();
        solo.secondary.clear();
        solo.multicolor = true;
        let colored = render(&mut gpu, &scene(solo.clone()), 1.05);
        assert!(
            gpu.tex
                .title_hit(0, egui::pos2(center.x, center.y + 57.5 * u))
        );
        assert!(
            !gpu.tex.title_hit(0, tip_at(runs[1])),
            "single button should be centered"
        );
        for color in [[66, 133, 244], [234, 67, 53], [52, 168, 83]] {
            assert!(
                colored
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .any(|px| matches(px, color))
            );
        }
        let mut hidden = project.clone();
        hidden.meta_mut(0).hidden = true;
        assert!(render(&mut gpu, &project, 0.) == render(&mut gpu, &hidden, 0.));
        assert!(render(&mut gpu, &project, 2.) == render(&mut gpu, &hidden, 2.));
        solo.fade = false;
        render(&mut gpu, &scene(solo.clone()), 2.);
        assert!(gpu.tex.title_hits[0].1.width() < bounds.width() * 0.7);
        let mut cut = project.clone();
        assert!(crate::timeline::split_layer(&mut cut, 0, 0.66));
        assert!(press == render(&mut gpu, &cut, 1.65));
        assert!(crate::timeline::trim_before(&mut cut, 0.66));
        assert!(press == render(&mut gpu, &cut, 0.99));
        // The entire sequence scales with the visible duration of an intact layer.
        let mut short = project.clone();
        crate::timeline::set_span(&mut short.layers[0], 0., 0.1);
        assert!(complete == render(&mut gpu, &short, 0.0525));
        solo.query.clear();
        solo.wordmark.clear();
        solo.primary.clear();
        solo.width = 12.;
        let empty = render(&mut gpu, &scene(solo.clone()), 1.);
        assert!(different(&empty, &render(&mut gpu, &hidden, 1.)) > 5);
        solo.query = "Harbour 🚶🏻‍♀️ e\u{301} ".repeat(180);
        for (t, x, size) in [(0., 0.28, 16.), (1., 0.72, 68.)] {
            solo.tracks.x.insert(Keyframe {
                time: t,
                value: x,
                ease: Ease::Linear,
            });
            solo.tracks.size.insert(Keyframe {
                time: t,
                value: size,
                ease: Ease::Linear,
            });
        }
        let keyed = scene(solo);
        render(&mut gpu, &keyed, 0.4);
        let a = gpu.tex.title_hits[0].1;
        render(&mut gpu, &keyed, 1.10);
        let b = gpu.tex.title_hits[0].1;
        assert!(b.width() > a.width() * 1.5 && b.center().x > a.center().x + 0.1 * w as f32);
        if aspect == Aspect::Square {
            for (name, frame) in [("typing", &early), ("click", &press), ("colors", &colored)] {
                image::save_buffer(
                    std::env::temp_dir().join(format!("omv-search-{name}.png")),
                    frame,
                    w,
                    h,
                    image::ColorType::Rgba8,
                )
                .unwrap();
            }
            let out = tmp.path().join("search.webm");
            run(&project, &out, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
            let bytes = decoded_rgba(&out);
            let stride = (w * h * 4) as usize;
            assert_eq!(bytes.len(), 32 * stride);
            for k in [3, 7, 16, 26, 29, 31] {
                let expected = render(&mut gpu, &project, k as f32 / 16.);
                let got = &bytes[k * stride..(k + 1) * stride];
                let mut sum = 0u64;
                let mut n = 0;
                for (a, b) in got
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .zip(expected.as_chunks::<4>().0)
                {
                    if b[0] > 60 || b[1] > 75 {
                        for i in 0..3 {
                            sum += u64::from(a[i].abs_diff(b[i]));
                            n += 1;
                        }
                    }
                }
                assert!(n > 10 && sum < n * 18, "frame {k}: {sum}/{n}");
            }
        }
    }
}

#[test]
#[ignore = "requires GPU and FFmpeg"]
fn follow_templates_render_round_photos_labels_click_and_encoded_sound() {
    use crate::{
        keyframes::Keyframe,
        project::{Aspect, Ease},
        templates::{
            Scene, Variant, comments,
            follow::{CLICK, Follow},
        },
    };
    let tmp = tempfile::tempdir().unwrap();
    let avatar = tmp.path().join("avatar.png");
    let green = [22, 207, 140];
    let mut img = image::RgbaImage::from_pixel(30, 90, image::Rgba([220, 42, 134, 255]));
    for y in 30..60 {
        for x in 0..30 {
            img.put_pixel(x, y, image::Rgba([green[0], green[1], green[2], 255]));
        }
    }
    img.save(&avatar).unwrap();
    let follow = Follow {
        width: 34.,
        channel: "@Atlas".into(),
        subline: "Ferry journeys".into(),
        name_color: [246, 195, 86],
        sub_color: [164, 238, 247, 255],
        avatar: Some(comments::load_avatar(&avatar).unwrap()),
        ..Default::default()
    };
    let layer = |f: Follow| {
        let mut l = Scene {
            variant: Variant::Follow,
            follow: Some(f),
            ..Default::default()
        }
        .layer();
        crate::timeline::set_span(&mut l, 0., 2.);
        l
    };
    let rs = test_rs();
    let tiles = TileCache::without_workers(std::env::temp_dir());
    let cancel = AtomicBool::new(false);
    for aspect in [Aspect::Landscape, Aspect::Portrait, Aspect::Square] {
        let mut p = Project {
            duration: 2.,
            ..Default::default()
        };
        p.background.map = false;
        p.background.color = [21, 31, 43, 255];
        p.export = ExportSettings {
            aspect,
            format: Format::Mp4,
            ..es_mp4(480, 20)
        };
        p.insert_layer(0, layer(follow.clone()), Default::default());
        let scene = |f: Follow| {
            let mut copy = p.clone();
            copy.layers[0] = layer(f);
            copy
        };
        let [w, h] = p.export.size();
        let mut gpu = Gpu::new(&rs, [w, h], &p);
        let render =
            |g: &mut Gpu, p: &Project, t| render_frame(g, p, t, 20, 1, &tiles, &cancel).unwrap().0;
        let count = |pix: &[u8], color: [u8; 3]| {
            pix.as_chunks::<4>()
                .0
                .iter()
                .filter(|px| (0..3).all(|i| px[i].abs_diff(color[i]) < 9))
                .count()
        };
        let before = render(&mut gpu, &p, 0.42);
        let center = egui::pos2(w as f32 / 2., h as f32 / 2. - 56.5 * w as f32 * 0.34 / 200.);
        let rad = w as f32 * 0.34 / 2.;
        assert!(gpu.tex.title_hit(0, center));
        assert!(
            !gpu.tex
                .title_hit(0, center + egui::vec2(-0.87, -0.87) * rad),
            "outside photo"
        );
        let after = render(&mut gpu, &p, 1.54);
        assert!(count(&before, green) > 300 && count(&after, green) > 300);
        assert!(
            count(&before, [220, 42, 134]) == 0,
            "uncropped uploaded portrait"
        );
        assert!(count(&before, follow.badge) > count(&after, follow.badge) * 3);
        assert!(
            count(&before, follow.name_color) == 0 && count(&after, follow.name_color) > 20,
            "{aspect:?}: {} name pixels before, {} after",
            count(&before, follow.name_color),
            count(&after, follow.name_color)
        );
        let mut single = follow.clone();
        single.show_name = false;
        single.avatar = None;
        single.letter = true;
        let icon = render(&mut gpu, &scene(single.clone()), 1.54);
        assert_eq!(count(&icon, follow.name_color), 0);
        let mut silhouette = single.clone();
        silhouette.letter = false;
        assert!(icon != render(&mut gpu, &scene(silhouette), 1.54));
        let mut invisible = p.clone();
        invisible.meta_mut(0).hidden = true;
        assert!(render(&mut gpu, &p, 2.) == render(&mut gpu, &invisible, 2.));
        let mut cut = p.clone();
        assert!(crate::timeline::split_layer(&mut cut, 0, 0.72));
        assert!(after == render(&mut gpu, &cut, 1.54));
        assert!(crate::timeline::trim_before(&mut cut, 0.72));
        assert!(after == render(&mut gpu, &cut, 0.82));
        let mut tiny = scene(single.clone());
        crate::timeline::set_span(&mut tiny.layers[0], 0., 0.1);
        assert!(icon == render(&mut gpu, &tiny, 0.077));
        let mut keyed = follow.clone();
        keyed.channel = "Harbour ".repeat(40);
        keyed.subline.clear();
        for (time, x, size) in [(0., 0.27, 16.), (1., 0.72, 47.)] {
            keyed.tracks.x.insert(Keyframe {
                time,
                value: x,
                ease: Ease::Linear,
            });
            keyed.tracks.size.insert(Keyframe {
                time,
                value: size,
                ease: Ease::Linear,
            });
        }
        let keyed = scene(keyed);
        render(&mut gpu, &keyed, 0.3);
        let a = gpu.tex.title_hits[0].1;
        render(&mut gpu, &keyed, 1.5);
        let b = gpu.tex.title_hits[0].1;
        assert!(b.width() > a.width() * 1.4 && b.center().x > a.center().x + 0.08 * w as f32);
        if aspect == Aspect::Square {
            for (name, frame) in [("before", &before), ("after", &after), ("letter", &icon)] {
                image::save_buffer(
                    std::env::temp_dir().join(format!("omv-follow-{name}.png")),
                    frame,
                    w,
                    h,
                    image::ColorType::Rgba8,
                )
                .unwrap();
            }
            let out = tmp.path().join("follow.mp4");
            run(&p, &out, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
            let bytes = decoded_rgba(&out);
            let stride = (w * h * 4) as usize;
            assert_eq!(bytes.len(), 40 * stride);
            for k in [4, 12, 20, 23, 32, 38] {
                let expected = render(&mut gpu, &p, k as f32 / 20.);
                let got = &bytes[k * stride..(k + 1) * stride];
                let mut sum = 0u64;
                let mut n = 0;
                for (a, b) in got
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .zip(expected.as_chunks::<4>().0)
                {
                    if b[0] > 65 || b[1] > 75 {
                        for i in 0..3 {
                            sum += u64::from(a[i].abs_diff(b[i]));
                            n += 1;
                        }
                    }
                }
                assert!(n > 50 && sum < n * 14, "frame {k}: {sum}/{n}");
            }
            let audio = Command::new(ffmpeg_path())
                .args(["-v", "error", "-protocol_whitelist", "file,pipe,fd", "-i"])
                .arg(&out)
                .args([
                    "-map", "0:a:0", "-ac", "2", "-ar", "48000", "-f", "f32le", "-",
                ])
                .output()
                .unwrap();
            assert!(audio.status.success());
            let samples: Vec<_> = audio
                .stdout
                .as_chunks::<4>()
                .0
                .iter()
                .map(|x| f32::from_le_bytes(*x))
                .collect();
            let hit = 2 * crate::audio::sample_index(2. * CLICK);
            let energy = |s: &[f32]| s.iter().map(|x| x * x).sum::<f32>();
            assert!(energy(&samples[hit - 2000..hit - 1000]) < 0.001);
            let actual = &samples[hit..hit + 960];
            let expected = crate::motion::sound::Schedule::from_project(&p)
                .stream(2. * CLICK)
                .take(960)
                .collect::<Vec<_>>();
            let dot = actual
                .iter()
                .zip(&expected)
                .map(|(x, y)| x * y)
                .sum::<f32>();
            assert!(energy(actual) > 2. && dot / (energy(actual) * energy(&expected)).sqrt() > 0.9);
            // High-resolution exports exceed egui's 255-point rounded-corner limit.
            let mut big = follow.clone();
            big.width = 100.;
            big.show_name = false;
            let mut large = scene(big);
            large.export.short_side = 1080;
            let size = large.export.size();
            let mut hd = Gpu::new(&rs, size, &large);
            let frame = render(&mut hd, &large, 0.42);
            let pixel = |x: usize, y: usize| &frame[4 * (y * size[0] as usize + x)..][..3];
            assert_eq!(pixel(540, 540), green);
            assert_eq!(
                pixel(100, 100),
                [21, 31, 43],
                "uploaded corners protrude beyond the ring"
            );
        }
    }
}

#[test]
#[ignore = "requires GPU and FFmpeg"]
fn facebook_page_headers_match_encoded_frames_and_click() {
    use crate::{
        project::Aspect,
        templates::{
            Scene, Variant, comments,
            facebook::{CLICK, Page},
        },
    };
    let tmp = tempfile::tempdir().unwrap();
    let avatar = tmp.path().join("avatar.png");
    let photo = [24, 201, 137];
    image::RgbaImage::from_pixel(32, 64, image::Rgba([24, 201, 137, 255]))
        .save(&avatar)
        .unwrap();
    let page = Page {
        avatar: Some(comments::load_avatar(&avatar).unwrap()),
        link_color: [240, 144, 63],
        message_color: [62, 100, 235],
        name_color: [239, 203, 97],
        ..Default::default()
    };
    let tiles = TileCache::without_workers(tmp.path().into());
    let cancel = AtomicBool::new(false);
    let rs = test_rs();
    let layer = |page: Page| {
        let mut l = Scene {
            variant: Variant::Facebook,
            facebook: Some(page),
            ..Default::default()
        }
        .layer();
        crate::timeline::set_span(&mut l, 0., 2.);
        l
    };
    for aspect in [Aspect::Landscape, Aspect::Portrait, Aspect::Square] {
        let mut p = Project {
            duration: 2.,
            ..Default::default()
        };
        p.background.map = false;
        p.background.color = [19, 25, 33, 255];
        p.export = ExportSettings {
            aspect,
            ..es_mp4(480, 20)
        };
        p.insert_layer(0, layer(page.clone()), Default::default());
        let [w, h] = p.export.size();
        let mut gpu = Gpu::new(&rs, [w, h], &p);
        let render =
            |g: &mut Gpu, p: &Project, t| render_frame(g, p, t, 20, 1, &tiles, &cancel).unwrap().0;
        let ink = |pixels: &[u8], color: [u8; 3]| {
            pixels
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|pixel| (0..3).all(|i| pixel[i].abs_diff(color[i]) < 20))
                .count()
        };
        let full = render(&mut gpu, &p, 0.55);
        let following = render(&mut gpu, &p, 1.5);
        let f = Page {
            compact: true,
            ..page.clone()
        };
        let mut short = p.clone();
        short.layers[0] = layer(f);
        let compact = render(&mut gpu, &short, 0.55);
        for frame in [&full, &compact, &following] {
            assert!(ink(frame, photo) > 500 && ink(frame, page.name_color) > 4);
        }
        assert!(ink(&full, page.message_color) > 60 && ink(&full, page.link_color) > 3);
        assert!(ink(&compact, page.message_color) == 0 && ink(&compact, page.link_color) == 0);
        assert_ne!(full, following);
        let mut instant = p.clone();
        crate::timeline::set_span(&mut instant.layers[0], 0., 0.1);
        assert_eq!(render(&mut gpu, &instant, 0.075), following);
        let mut moving = page.clone();
        for (time, x, y, size) in [(0., 0.2, 0.3, 22.), (1., 0.7, 0.65, 54.)] {
            for (track, value) in [
                (&mut moving.tracks.x, x),
                (&mut moving.tracks.y, y),
                (&mut moving.tracks.size, size),
            ] {
                track.insert(crate::keyframes::Keyframe {
                    time,
                    value,
                    ease: crate::project::Ease::Linear,
                });
            }
        }
        let mut keyed = p.clone();
        keyed.layers[0] = layer(moving);
        render(&mut gpu, &keyed, 0.3);
        let a = gpu.tex.title_hits[0].1;
        render(&mut gpu, &keyed, 1.6);
        let b = gpu.tex.title_hits[0].1;
        assert!(
            b.width() > a.width() * 1.65
                && b.center().x > a.center().x + w as f32 * 0.25
                && b.center().y > a.center().y + h as f32 * 0.15
        );
        let mut bare = page.clone();
        bare.search = false;
        bare.message = false;
        bare.backdrop = false;
        bare.name = "Very long page name ".repeat(150);
        bare.before = "Follow this long page name ".repeat(12);
        short.layers[0] = layer(bare);
        let clear = render(&mut gpu, &short, 0.55);
        let unit = w as f32 * page.width / 100. / 600.;
        let face = egui::pos2(w as f32 * 0.5 - 236. * unit, h as f32 * 0.5);
        assert!(gpu.tex.title_hit(0, face));
        assert!(!gpu.tex.title_hit(0, face - egui::vec2(40., 40.) * unit));
        let bg = [
            p.background.color[0],
            p.background.color[1],
            p.background.color[2],
            255,
        ];
        let area = |pix: &[u8]| {
            pix.as_chunks::<4>()
                .0
                .iter()
                .filter(|px| **px != bg)
                .count()
        };
        assert!(area(&clear) < area(&full) * 3 / 4);
        let mut cut = p.clone();
        assert!(crate::timeline::split_layer(&mut cut, 0, 0.8));
        assert_eq!(render(&mut gpu, &cut, 1.5), following);
        assert!(crate::timeline::trim_before(&mut cut, 0.8));
        assert_eq!(render(&mut gpu, &cut, 0.7), following);
        if aspect != Aspect::Landscape {
            continue;
        }
        for (name, frame) in [
            ("full", &full),
            ("following", &following),
            ("compact", &compact),
        ] {
            image::save_buffer(
                std::env::temp_dir().join(format!("omv-facebook-{name}.png")),
                frame,
                w,
                h,
                image::ColorType::Rgba8,
            )
            .unwrap();
        }
        for (fmt, file, compact_style) in [
            (Format::Mp4, "page.mp4", false),
            (Format::WebM, "page.webm", true),
        ] {
            let mut project = p.clone();
            project.export.format = fmt;
            project.layers[0] = layer(Page {
                compact: compact_style,
                ..page.clone()
            });
            let path = tmp.path().join(file);
            run(&project, &path, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
            let bytes = decoded_rgba(&path);
            let stride = (w * h * 4) as usize;
            assert_eq!(bytes.len(), 40 * stride);
            for k in [11, 19, 20, 30] {
                let expected = render(&mut gpu, &project, k as f32 / 20.);
                let got = &bytes[k * stride..(k + 1) * stride];
                let mut sum = 0u64;
                let mut n = 0;
                for (a, b) in got
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .zip(expected.as_chunks::<4>().0)
                {
                    if b[..3].iter().any(|v| *v > 100) {
                        sum += (0..3).map(|i| u64::from(a[i].abs_diff(b[i]))).sum::<u64>();
                        n += 3;
                    }
                }
                assert!(n > 100 && sum < n * 18, "{file}, frame {k}: {sum}/{n}");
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
            let samples: Vec<_> = audio
                .stdout
                .as_chunks::<4>()
                .0
                .iter()
                .map(|x| f32::from_le_bytes(*x))
                .collect();
            let hit = 2 * crate::audio::sample_index(CLICK * 2.);
            let energy = |s: &[f32]| s.iter().map(|x| x * x).sum::<f32>();
            assert!(
                energy(&samples[hit - 2000..hit - 1000]) < 0.001
                    && energy(&samples[hit..hit + 1200]) > 2.
            );
        }
    }
}

#[test]
#[ignore = "requires GPU and FFmpeg"]
fn website_button_renders_metallic_styles_and_exports_the_press() {
    use crate::templates::{
        Scene, Variant,
        website::{Button, CLICK, Icon, Style},
    };
    let tmp = tempfile::tempdir().unwrap();
    let rs = test_rs();
    let tiles = TileCache::without_workers(tmp.path().into());
    let cancel = AtomicBool::new(false);
    let mut p = Project {
        duration: 2.,
        ..Default::default()
    };
    p.background.map = false;
    p.export = es_mp4(480, 20);
    let button = Button {
        before: "Explore the harbour".into(),
        after: "Opened".into(),
        icon: Icon::Arrow,
        ..Default::default()
    };
    let l = |button: Button| {
        let mut layer = Scene {
            variant: Variant::Website,
            website: Some(button),
            ..Default::default()
        }
        .layer();
        crate::timeline::set_span(&mut layer, 0., 2.);
        layer
    };
    p.insert_layer(0, l(button.clone()), Default::default());
    let [w, h] = p.export.size();
    let mut gpu = Gpu::new(&rs, [w, h], &p);
    let draw =
        |g: &mut Gpu, p: &Project, t| render_frame(g, p, t, 20, 1, &tiles, &cancel).unwrap().0;
    let mut frames = Vec::new();
    for style in Style::ALL {
        p.layers[0] = l(Button {
            before: button.before.clone(),
            after: button.after.clone(),
            icon: button.icon,
            ..Button::new(style)
        });
        let frame = draw(&mut gpu, &p, 0.9);
        image::save_buffer(
            std::env::temp_dir().join(format!("omv-website-{style:?}.png")),
            &frame,
            w,
            h,
            image::ColorType::Rgba8,
        )
        .unwrap();
        assert!(!frames.contains(&frame));
        frames.push(frame);
    }
    p.layers[0] = l(Button {
        card: true,
        dark: true,
        metallic: false,
        outline: true,
        centered: false,
        icon: Icon::Search,
        title: "Explore the harbour".into(),
        tagline: "Walking routes and ferry times".into(),
        pressed_color: [249, 75, 102],
        ..button
    });
    let before = draw(&mut gpu, &p, 0.95);
    let after = draw(&mut gpu, &p, 1.0);
    assert_ne!(before, after);
    image::save_buffer(
        std::env::temp_dir().join("omv-website-card.png"),
        &after,
        w,
        h,
        image::ColorType::Rgba8,
    )
    .unwrap();
    let mut cut = p.clone();
    assert!(crate::timeline::split_layer(&mut cut, 0, 0.65));
    assert_eq!(draw(&mut gpu, &cut, 1.0), after);
    for (format, name) in [(Format::Mp4, "website.mp4"), (Format::WebM, "website.webm")] {
        p.export.format = format;
        let out = tmp.path().join(name);
        run(&p, &out, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
        let decoded = decoded_rgba(&out);
        let stride = (w * h * 4) as usize;
        assert_eq!(decoded.len(), 40 * stride);
        let error = |original: &[u8], actual: &[u8]| {
            original
                .as_chunks::<4>()
                .0
                .iter()
                .zip(actual.as_chunks::<4>().0)
                .filter(|(a, _)| a[..3].iter().any(|v| *v > 125))
                .map(|(a, b)| (0..3).map(|i| u64::from(a[i].abs_diff(b[i]))).sum::<u64>())
                .sum::<u64>()
        };
        for (k, want, other) in [(19, &before, &after), (20, &after, &before)] {
            let actual = &decoded[k * stride..(k + 1) * stride];
            assert!(error(want, actual) < error(other, actual));
        }
        let audio = Command::new(ffmpeg_path())
            .args(["-v", "error", "-protocol_whitelist", "file,pipe,fd", "-i"])
            .arg(&out)
            .args([
                "-map", "0:a:0", "-ac", "2", "-ar", "48000", "-f", "f32le", "-",
            ])
            .output()
            .unwrap();
        assert!(audio.status.success());
        let samples = audio.stdout.as_chunks::<4>().0;
        let hit = 2 * crate::audio::sample_index(2. * CLICK);
        let energy = |range: std::ops::Range<usize>| {
            samples[range]
                .iter()
                .map(|x| f32::from_le_bytes(*x).powi(2))
                .sum::<f32>()
        };
        assert!(energy(hit - 3000..hit - 1000) < 0.001 && energy(hit..hit + 1200) > 2.);
    }
}

#[test]
#[ignore = "requires GPU and FFmpeg"]
fn history_timeline_draws_all_styles_and_exports_looping_archive_footage() {
    use crate::templates::{
        Scene, Variant,
        history::{History, Style},
    };
    let tmp = tempfile::tempdir().unwrap();
    let source = tmp.path().join("archive.mp4");
    let status = Command::new(ffmpeg_path())
        .args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-protocol_whitelist", "file,pipe,fd", "-i",
            "color=c=red:s=160x96:r=20:d=0.5",
            "-f",
            "lavfi",
            "-protocol_whitelist", "file,pipe,fd", "-i",
            "color=c=lime:s=160x96:r=20:d=0.5",
            "-filter_complex",
            "[0:v][1:v]concat=n=2:v=1:a=0",
            "-pix_fmt",
            "yuv420p",
        ])
        .arg(&source)
        .status()
        .unwrap();
    assert!(status.success());
    let cancel = AtomicBool::new(false);
    let imported = crate::video::import(&source, &cancel).unwrap();
    let rs = test_rs();
    let tiles = TileCache::without_workers(tmp.path().into());
    let mut p = Project {
        duration: 2.0,
        auto_duration: false,
        ..Default::default()
    };
    p.background.map = false;
    p.export = es_mp4(480, 20);
    let mut image = image::RgbaImage::new(160, 100);
    for (x, y, pixel) in image.enumerate_pixels_mut() {
        let shade = if y < 47 {
            85 + (x / 3) as u8
        } else {
            18 + ((x + y * 3) % 40) as u8
        };
        *pixel = image::Rgba([
            shade,
            shade.saturating_add(35),
            shade.saturating_add(60),
            255,
        ]);
    }
    let mut png = std::io::Cursor::new(Vec::new());
    image.write_to(&mut png, image::ImageFormat::Png).unwrap();
    let photo = crate::import::png_base64(&png.into_inner(), 1280).unwrap();
    let layer = |style, video| {
        Scene {
            variant: Variant::History,
            history: Some(History {
                style,
                video,
                photo: Some(photo.clone().into()),
                ..Default::default()
            }),
            ..Default::default()
        }
        .layer()
    };
    p.insert_layer(0, layer(Style::Year, None), Default::default());
    crate::timeline::set_span(&mut p.layers[0], 0., 2.);
    let [w, h] = p.export.size();
    let mut gpu = Gpu::new(&rs, [w, h], &p);
    let draw =
        |g: &mut Gpu, p: &Project, t| render_frame(g, p, t, 20, 1, &tiles, &cancel).unwrap().0;
    assert_ne!(draw(&mut gpu, &p, 0.1), draw(&mut gpu, &p, 1.4));
    for style in Style::ALL {
        p.layers[0] = layer(style, None);
        let frame = draw(&mut gpu, &p, 2.8);
        image::save_buffer(
            std::env::temp_dir().join(format!("omv-history-{style:?}.png")),
            &frame,
            w,
            h,
            image::ColorType::Rgba8,
        )
        .unwrap();
    }
    p.layers[0] = layer(Style::Archival, Some(imported.clip));
    crate::timeline::set_span(&mut p.layers[0], 0., 2.);
    let first = draw(&mut gpu, &p, 0.25);
    let next = draw(&mut gpu, &p, 0.75);
    let repeated = draw(&mut gpu, &p, 1.25);
    let pixel = |f: &[u8]| {
        let index = (w * (h / 2) + w / 2) as usize * 4;
        [f[index], f[index + 1], f[index + 2]]
    };
    assert!(pixel(&first)[0] + 60 < pixel(&next)[0]);
    assert_eq!(pixel(&first), pixel(&repeated));
    assert!(pixel(&next)[0] > pixel(&next)[1] && pixel(&next)[1] > pixel(&next)[2]);
    let mut cut = p.clone();
    assert!(crate::timeline::split_layer(&mut cut, 0, 0.8));
    assert_eq!(draw(&mut gpu, &cut, 1.25), repeated);
    p.export.format = Format::WebM;
    let out = tmp.path().join("history.webm");
    run(&p, &out, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let bytes = decoded_rgba(&out);
    let stride = (w * h * 4) as usize;
    assert_eq!(bytes.len(), 40 * stride);
    for (k, expected) in [(5, &first), (15, &next), (25, &repeated)] {
        let actual = pixel(&bytes[k * stride..(k + 1) * stride]);
        assert!(
            actual
                .into_iter()
                .zip(pixel(expected))
                .all(|(a, b)| a.abs_diff(b) <= 12),
            "frame {k}: {actual:?}"
        );
    }
}

#[test]
#[ignore = "requires GPU and FFmpeg"]
fn newspaper_sequence_pins_phrase_through_eight_layouts_and_encoded_cuts() {
    use crate::{
        project::Aspect,
        templates::{
            Scene, Variant,
            clippings::{Clippings, Language},
        },
    };
    let tmp = tempfile::tempdir().unwrap();
    let rs = test_rs();
    let tiles = TileCache::without_workers(tmp.path().into());
    let cancel = AtomicBool::new(false);
    let color = [236, 35, 184];
    let layer = |n| {
        Scene {
            variant: Variant::Clippings,
            clippings: Some(n),
            ..Default::default()
        }
        .layer()
    };
    for (aspect, language) in [
        (Aspect::Landscape, Language::English),
        (Aspect::Portrait, Language::Thai),
        (Aspect::Square, Language::English),
    ] {
        let mut p = Project {
            duration: 1.6,
            auto_duration: false,
            ..Default::default()
        };
        p.background.map = false;
        p.export = ExportSettings {
            aspect,
            ..es_mp4(480, 20)
        };
        let n = Clippings {
            interval: 0.15,
            fade: false,
            highlight: [color[0], color[1], color[2], 255],
            ..Clippings::new(language)
        };
        p.insert_layer(0, layer(n.clone()), Default::default());
        crate::timeline::set_span(&mut p.layers[0], 0., 1.6);
        let [w, h] = p.export.size();
        let mut gpu = Gpu::new(&rs, [w, h], &p);
        let draw =
            |g: &mut Gpu, p: &Project, t| render_frame(g, p, t, 20, 1, &tiles, &cancel).unwrap().0;
        let marker = |frame: &[u8], tolerance: u8| {
            let (mut min, mut max) = ([w, h], [0, 0]);
            for (i, px) in frame.as_chunks::<4>().0.iter().enumerate() {
                if (0..3).all(|j| px[j].abs_diff(color[j]) < tolerance) {
                    let x = i as u32 % w;
                    let y = i as u32 / w;
                    min = [min[0].min(x), min[1].min(y)];
                    max = [max[0].max(x), max[1].max(y)];
                }
            }
            assert!(
                max[0] > min[0] && max[1] > min[1],
                "highlight missing for {aspect:?}"
            );
            ((min[0] + max[0]) / 2, (min[1] + max[1]) / 2)
        };
        let mut frames = Vec::new();
        for index in 0..8 {
            let frame = draw(&mut gpu, &p, index as f32 * 0.15 + 0.05);
            let (x, y) = marker(&frame, 13);
            assert!(
                x.abs_diff(w / 2) < 3 && y.abs_diff(h / 2) < 3,
                "{aspect:?} page {index}, marker {x},{y}"
            );
            assert!(!frames.contains(&frame));
            if aspect == Aspect::Landscape {
                image::save_buffer(
                    std::env::temp_dir().join(format!("omv-clippings-{index}.png")),
                    &frame,
                    w,
                    h,
                    image::ColorType::Rgba8,
                )
                .unwrap();
            }
            frames.push(frame);
        }
        let mut copy = p.clone();
        copy.layers[0] = layer(Clippings {
            pin: false,
            ..n.clone()
        });
        assert_ne!(
            marker(&draw(&mut gpu, &copy, 0.05), 13),
            marker(&frames[0], 13)
        );
        copy.layers[0] = layer(Clippings {
            blur: false,
            ..n.clone()
        });
        let sharp = draw(&mut gpu, &copy, 0.05);
        assert_ne!(sharp, frames[0]);
        let index = (w * (h / 2) + w / 2) as usize * 4;
        assert_eq!(sharp[index..index + 4], frames[0][index..index + 4]);
        let mut cut = p.clone();
        assert!(crate::timeline::split_layer(&mut cut, 0, 0.68));
        assert_eq!(draw(&mut gpu, &cut, 0.8), frames[5]);
        if aspect != Aspect::Landscape {
            continue;
        }
        p.export.format = Format::WebM;
        let out = tmp.path().join("newspaper.webm");
        run(&p, &out, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
        let bytes = decoded_rgba(&out);
        let stride = (w * h * 4) as usize;
        assert_eq!(bytes.len(), 32 * stride);
        for (page, k) in [1, 7, 13, 22].into_iter().enumerate() {
            let data = &bytes[k * stride..(k + 1) * stride];
            let (x, y) = marker(data, 45);
            assert!(
                x.abs_diff(w / 2) < 4 && y.abs_diff(h / 2) < 4,
                "decoded page {page}: {x},{y}"
            );
        }
    }
}

#[test]
#[ignore = "requires GPU and FFmpeg"]
fn newspaper_highlight_renders_inline_text_with_fixed_anchor_through_tilt_cuts_and_export() {
    use crate::{
        project::Aspect,
        templates::{Scene, Variant, clippings::Language, newspaper_highlight::Highlight},
    };
    let tmp = tempfile::tempdir().unwrap();
    let rs = test_rs();
    let tiles = TileCache::without_workers(tmp.path().into());
    let cancel = AtomicBool::new(false);
    let marker = [242, 41, 174, 255];
    let ink = [34, 73, 162];
    let layer = |n| {
        Scene {
            variant: Variant::NewspaperHighlight,
            newspaper_highlight: Some(n),
            ..Default::default()
        }
        .layer()
    };
    for (aspect, language) in [
        (Aspect::Landscape, Language::English),
        (Aspect::Portrait, Language::Thai),
        (Aspect::Square, Language::English),
    ] {
        let mut p = Project {
            duration: 1.6,
            auto_duration: false,
            ..Default::default()
        };
        p.background.map = false;
        p.export = ExportSettings {
            aspect,
            ..es_mp4(480, 20)
        };
        let mut n = Highlight {
            language,
            marker,
            ink: Some(ink),
            fade: false,
            ..Default::default()
        };
        n.copies[0].phrase = "harbour".into();
        n.copies[0].sentence = "The harbour opens early.".into();
        n.copies[1].phrase = "ท่าเรือ".into();
        n.copies[1].sentence = "เรือมาถึงท่าเรือเช้านี้".into();
        p.insert_layer(0, layer(n.clone()), Default::default());
        crate::timeline::set_span(&mut p.layers[0], 0., p.duration);
        let [w, h] = p.export.size();
        let mut gpu = Gpu::new(&rs, [w, h], &p);
        let draw =
            |g: &mut Gpu, p: &Project, t| render_frame(g, p, t, 20, 1, &tiles, &cancel).unwrap().0;
        let marker_rect = |pix: &[u8], tol: u8| {
            let mut min = [w, h];
            let mut max = [0, 0];
            for (i, rgba) in pix.as_chunks::<4>().0.iter().enumerate() {
                if (0..3).all(|j| rgba[j].abs_diff(marker[j]) < tol) {
                    let x = i as u32 % w;
                    let y = i as u32 / w;
                    min = [min[0].min(x), min[1].min(y)];
                    max = [max[0].max(x), max[1].max(y)];
                }
            }
            assert!(
                max[0] > min[0] && max[1] > min[1],
                "empty highlight {aspect:?}"
            );
            [min[0], min[1], max[0], max[1]]
        };
        let mut frames = Vec::new();
        for page in 0..10 {
            let pix = draw(&mut gpu, &p, page as f32 * 0.10 + 0.05);
            let [x0, y0, x1, y1] = marker_rect(&pix, 18);
            assert!(
                (x0 + x1).abs_diff(w) < 5 && (y0 + y1).abs_diff(h) < 5,
                "{aspect:?} page {page}: {x0},{y0},{x1},{y1}"
            );
            assert!(!frames.contains(&pix));
            frames.push(pix);
        }
        let modified = |highlight| {
            let mut copy = p.clone();
            copy.layers[0] = layer(highlight);
            crate::timeline::set_span(&mut copy.layers[0], 0., copy.duration);
            copy
        };
        let upright = draw(
            &mut gpu,
            &modified(Highlight {
                tilt: 0.,
                ..n.clone()
            }),
            0.05,
        );
        let [x0, y0, x1, y1] = marker_rect(&upright, 18);
        let ink_count = |xrange: std::ops::Range<u32>| {
            (y0..=y1)
                .flat_map(|y| xrange.clone().map(move |x| (x, y)))
                .filter(|&(x, y)| {
                    let i = (x + y * w) as usize * 4;
                    (0..3).all(|c| upright[i + c].abs_diff(ink[c]) < 25)
                })
                .count()
        };
        assert!(
            ink_count(0..x0) > 10 && ink_count(x1..w) > 10,
            "expected words on both sides of the inline phrase"
        );
        let soft = draw(
            &mut gpu,
            &modified(Highlight {
                blur: true,
                ..n.clone()
            }),
            0.05,
        );
        assert_ne!(frames[0], soft);
        assert_eq!(marker_rect(&frames[0], 18), marker_rect(&soft, 18));
        let mut keyed = n.clone();
        for (time, x, y, size) in [(0., 0.35, 0.35, 64.), (1., 0.65, 0.60, 76.)] {
            for (track, value) in [
                (&mut keyed.tracks.x, x),
                (&mut keyed.tracks.y, y),
                (&mut keyed.tracks.size, size),
            ] {
                track.insert(crate::keyframes::Keyframe {
                    time,
                    value,
                    ease: crate::project::Ease::Linear,
                });
            }
        }
        let keyed = draw(&mut gpu, &modified(keyed), 0.8);
        let [x0, y0, x1, y1] = marker_rect(&keyed, 18);
        assert!(
            (x0 + x1).abs_diff(w) < 6 && (y0 + y1).abs_diff((h as f32 * 0.95).round() as u32) < 6
        );
        let mut long = n.clone();
        long.copies[language as usize].phrase =
            "Three new bridges connect the rail station with the market and the harbour promenade"
                .into();
        let long = draw(&mut gpu, &modified(long), 0.35);
        let [x0, y0, x1, y1] = marker_rect(&long, 18);
        assert!((x0 + x1).abs_diff(w) < 6 && (y0 + y1).abs_diff(h) < 6);
        let clean = draw(
            &mut gpu,
            &modified(Highlight {
                creases: 0.,
                ..n.clone()
            }),
            0.05,
        );
        assert_ne!(clean, frames[0]);
        let faded = modified(Highlight {
            fade: true,
            ..n.clone()
        });
        crate::timeline::set_span(&mut p.layers[0], 0., 1.6);
        assert_ne!(draw(&mut gpu, &p, 1.59), draw(&mut gpu, &faded, 1.59));
        let mut cut = p.clone();
        assert!(crate::timeline::split_layer(&mut cut, 0, 0.7));
        assert_eq!(draw(&mut gpu, &cut, 0.85), draw(&mut gpu, &p, 0.85));
        let asset_index = if aspect == Aspect::Landscape {
            0
        } else if aspect == Aspect::Portrait {
            1
        } else {
            2
        };
        image::save_buffer(
            std::env::temp_dir().join(format!("omv-newspaper-highlight-{asset_index}.png")),
            &frames[1],
            w,
            h,
            image::ColorType::Rgba8,
        )
        .unwrap();
        if aspect != Aspect::Landscape {
            continue;
        }
        p.export.format = Format::WebM;
        let out = tmp.path().join("highlight.webm");
        run(&p, &out, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
        let bytes = decoded_rgba(&out);
        let stride = (w * h * 4) as usize;
        assert_eq!(bytes.len(), 32 * stride);
        for start in [1, 5, 7, 17] {
            let [x0, y0, x1, y1] = marker_rect(&bytes[start * stride..(start + 1) * stride], 55);
            assert!((x0 + x1).abs_diff(w) < 9 && (y0 + y1).abs_diff(h) < 9);
        }
    }
}

#[test]
#[ignore = "requires GPU and FFmpeg"]
fn money_rain_styles_faces_burst_direction_and_export_follow_the_scene_clock() {
    use crate::{
        project::Aspect,
        templates::{
            Scene, Variant,
            money::{Money, Style},
        },
    };
    let tmp = tempfile::tempdir().unwrap();
    let source = tmp.path().join("face.png");
    let mut n = Money {
        note_size: 1.15,
        ..Default::default()
    };
    for (back, color) in [(false, [247, 28, 47, 255]), (true, [28, 245, 87, 255])] {
        image::RgbaImage::from_pixel(110, 50, image::Rgba(color))
            .save(&source)
            .unwrap();
        n.load_face(&source, back).unwrap();
    }
    let rs = test_rs();
    let tiles = TileCache::without_workers(tmp.path().into());
    let cancel = AtomicBool::new(false);
    let layer = |money, pos| {
        Scene {
            variant: Variant::Money,
            money: Some(money),
            preset_position: Some(pos),
            ..Default::default()
        }
        .layer()
    };
    for aspect in [Aspect::Landscape, Aspect::Portrait, Aspect::Square] {
        let mut p = Project {
            duration: 2.,
            auto_duration: false,
            ..Default::default()
        };
        p.background.map = false;
        p.background.color = [17, 23, 31, 255];
        p.export = ExportSettings {
            aspect,
            ..es_mp4(480, 20)
        };
        p.insert_layer(0, layer(n.clone(), [0.5, 0.5]), Default::default());
        crate::timeline::set_span(&mut p.layers[0], 0., 2.);
        let [w, h] = p.export.size();
        let mut gpu = Gpu::new(&rs, [w, h], &p);
        let draw =
            |g: &mut Gpu, p: &Project, t| render_frame(g, p, t, 20, 1, &tiles, &cancel).unwrap().0;
        let reds = |px: &[u8]| px[0] > 130 && u16::from(px[0]) > 2 * u16::from(px[1]);
        let greens = |px: &[u8]| px[1] > 122 && u16::from(px[1]) > 2 * u16::from(px[0]);
        let count = |pix: &[u8], color: fn(&[u8]) -> bool| {
            pix.as_chunks::<4>().0.iter().filter(|p| color(*p)).count()
        };
        let rain = draw(&mut gpu, &p, 0.6);
        let a = count(&rain, reds);
        let b = count(&rain, greens);
        assert!(a > 500 && b > 500, "front {a}, back {b}");
        assert_ne!(rain, draw(&mut gpu, &p, 1.15));
        assert_eq!(rain, draw(&mut gpu, &p, 0.6));
        let with = |money, pos| {
            let mut copy = p.clone();
            copy.layers[0] = layer(money, pos);
            crate::timeline::set_span(&mut copy.layers[0], 0., 2.);
            copy
        };
        let mut hidden = p.clone();
        hidden.meta_mut(0).hidden = true;
        let blank = draw(&mut gpu, &hidden, 0.6);
        assert_eq!(
            draw(
                &mut gpu,
                &with(
                    Money {
                        opacity: 0.,
                        ..n.clone()
                    },
                    [0.5, 0.5]
                ),
                0.6
            ),
            blank
        );
        assert_ne!(
            draw(
                &mut gpu,
                &with(
                    Money {
                        wind: -30.,
                        flip_speed: 0.25,
                        fall_speed: 1.4,
                        ..n.clone()
                    },
                    [0.5, 0.5]
                ),
                0.6
            ),
            rain
        );
        let burst = Money {
            style: Style::Burst,
            density: 1.6,
            ..n.clone()
        };
        let origin = [0.24, 0.64];
        let left = draw(&mut gpu, &with(burst.clone(), origin), 0.2);
        let right = draw(&mut gpu, &with(burst.clone(), [0.76, 0.64]), 0.2);
        let centroid = |frame: &[u8]| {
            let (total, count) = frame
                .as_chunks::<4>()
                .0
                .iter()
                .enumerate()
                .filter(|(_, px)| reds(*px) || greens(*px))
                .fold((0u64, 0usize), |(sum, k), (i, _)| {
                    (sum + (i as u32 % w) as u64, k + 1)
                });
            assert!(count > 400);
            total as f32 / count as f32
        };
        assert!(centroid(&right) - centroid(&left) > w as f32 * 0.30);
        let burst_scene = with(burst, origin);
        let active = draw(&mut gpu, &burst_scene, 0.8);
        let mut cut = burst_scene.clone();
        assert!(crate::timeline::split_layer(&mut cut, 0, 0.5));
        assert_eq!(active, draw(&mut gpu, &cut, 0.8));
        let note = Money {
            front: None,
            back: None,
            ..Default::default()
        };
        let mut frames = Vec::new();
        for style in Style::ALL {
            let current = with(
                Money {
                    style,
                    ..note.clone()
                },
                [0.5, 0.42],
            );
            let phase = if style == Style::Burst { 0.44 } else { 0.73 };
            let pix = draw(&mut gpu, &current, phase);
            assert!(!frames.contains(&pix));
            if aspect == Aspect::Landscape {
                image::save_buffer(
                    std::env::temp_dir().join(format!("omv-money-{style:?}.png")),
                    &pix,
                    w,
                    h,
                    image::ColorType::Rgba8,
                )
                .unwrap();
            }
            frames.push(pix);
        }
        if aspect != Aspect::Landscape {
            continue;
        }
        for (format, name) in [(Format::Mp4, "money.mp4"), (Format::WebM, "money.webm")] {
            let mut project = burst_scene.clone();
            project.export.format = format;
            let out = tmp.path().join(name);
            run(&project, &out, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
            let bytes = decoded_rgba(&out);
            let stride = (w * h * 4) as usize;
            assert_eq!(bytes.len(), 40 * stride);
            let decoded = &bytes[16 * stride..17 * stride];
            for color in [reds as fn(&[u8]) -> bool, greens] {
                let expected = count(&active, color);
                let actual = count(decoded, color);
                assert!(
                    expected > 300 && expected.abs_diff(actual) < expected / 5,
                    "{name}, {expected} vs {actual}"
                );
            }
        }
    }
}

#[test]
#[ignore = "requires GPU and FFmpeg"]
fn demographics_layouts_animate_percentages_and_match_encoded_frames() {
    use crate::{
        project::Aspect,
        templates::{
            Scene, Variant,
            demographics::{Demographics, Group, Person, Style},
        },
    };
    let tmp = tempfile::tempdir().unwrap();
    let rs = test_rs();
    let tiles = TileCache::without_workers(tmp.path().into());
    let cancel = AtomicBool::new(false);
    let mut chart = Demographics {
        width: 76.,
        ..Default::default()
    };
    chart.groups[0].percent = 24.;
    chart.groups[0].second = 83.;
    chart.groups[0].subline = "Survey responses".into();
    chart.groups[1].percent = 57.;
    chart.groups[1].second = 68.;
    let layer = |d| {
        Scene {
            variant: Variant::Demographics,
            demographics: Some(d),
            ..Default::default()
        }
        .layer()
    };
    for aspect in [Aspect::Landscape, Aspect::Portrait, Aspect::Square] {
        let mut p = Project {
            duration: 2.,
            auto_duration: false,
            ..Default::default()
        };
        p.background.map = false;
        p.background.color = [16, 25, 41, 255];
        p.export = ExportSettings {
            aspect,
            ..es_mp4(480, 20)
        };
        p.insert_layer(0, layer(chart.clone()), Default::default());
        crate::timeline::set_span(&mut p.layers[0], 0., 2.);
        let [w, h] = p.export.size();
        let mut gpu = Gpu::new(&rs, [w, h], &p);
        let draw =
            |g: &mut Gpu, p: &Project, t| render_frame(g, p, t, 20, 1, &tiles, &cancel).unwrap().0;
        let with = |d| {
            let mut copy = p.clone();
            copy.layers[0] = layer(d);
            crate::timeline::set_span(&mut copy.layers[0], 0., 2.);
            copy
        };
        let mut blank = p.clone();
        blank.meta_mut(0).hidden = true;
        let blank = draw(&mut gpu, &blank, 0.0);
        let mut frames = Vec::new();
        for style in Style::ALL {
            let mut data = Demographics {
                style,
                ..chart.clone()
            };
            if style == Style::Groups {
                data.groups.push(Group {
                    kind: Person::Child,
                    label: "Students".into(),
                    percent: 16.5,
                    people: 5,
                    ..Default::default()
                });
            }
            let sample = with(data);
            let first = draw(&mut gpu, &sample, 0.);
            let late = draw(&mut gpu, &sample, 1.32);
            assert_eq!(first, blank);
            assert_ne!(late, blank);
            assert!(!frames.contains(&late));
            assert_eq!(draw(&mut gpu, &sample, 2.), blank);
            if aspect == Aspect::Landscape {
                image::save_buffer(
                    std::env::temp_dir().join(format!("omv-demo-{style:?}.png")),
                    &late,
                    w,
                    h,
                    image::ColorType::Rgba8,
                )
                .unwrap();
            }
            frames.push(late);
        }
        let mut compare = with(Demographics {
            style: Style::Compare,
            ..chart.clone()
        });
        let u = (w as f32 * 0.76 / 360.).min(h as f32 * 0.96 / 286.);
        let origin = (w as f32 * 0.5 - 180. * u, h as f32 * 0.5 - 143. * u);
        let point = |pixels: &[u8], x: f32, y: f32| {
            let i = (((origin.1 + y * u) as u32) * w + (origin.0 + x * u) as u32) as usize * 4;
            pixels[i + 2]
        };
        let frame = &frames[3];
        assert!(point(frame, 260., 45.) < 115 && point(frame, 260., 87.) > 205);
        let mut cut = compare.clone();
        assert!(crate::timeline::split_layer(&mut cut, 0, 0.6));
        assert_eq!(draw(&mut gpu, &cut, 1.32), *frame);
        let mut keyed = chart.clone();
        keyed.style = Style::One;
        for (time, x, y, width) in [(0., 0.32, 0.42, 34.), (1., 0.69, 0.65, 56.)] {
            for (track, value) in [
                (&mut keyed.tracks.x, x),
                (&mut keyed.tracks.y, y),
                (&mut keyed.tracks.size, width),
            ] {
                track.insert(crate::keyframes::Keyframe {
                    time,
                    value,
                    ease: crate::project::Ease::Linear,
                });
            }
        }
        let keyed = with(keyed);
        let a = {
            draw(&mut gpu, &keyed, 0.5);
            gpu.tex.title_hits[0].1
        };
        let b = {
            draw(&mut gpu, &keyed, 1.65);
            gpu.tex.title_hits[0].1
        };
        assert!(
            b.center().x > a.center().x + w as f32 * 0.15
                && b.center().y > a.center().y + h as f32 * 0.10
                && b.width() > a.width() * 1.18
        );
        if aspect != Aspect::Landscape {
            continue;
        }
        compare.export.format = Format::WebM;
        let out = tmp.path().join("demographics.webm");
        run(&compare, &out, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
        let decoded = decoded_rgba(&out);
        let stride = (w * h * 4) as usize;
        assert_eq!(decoded.len(), 40 * stride);
        let frame = &decoded[27 * stride..28 * stride];
        assert!(point(frame, 260., 45.) < 125 && point(frame, 260., 87.) > 195);
    }
}

#[test]
#[ignore = "requires GPU and FFmpeg"]
fn phone_chat_frame_bubbles_and_scroll_match_encoded_timing() {
    use crate::{
        project::Aspect,
        templates::{
            Scene, Variant,
            phone_chat::{Chat, Message},
        },
    };
    let tmp = tempfile::tempdir().unwrap();
    let rs = test_rs();
    let tiles = TileCache::without_workers(tmp.path().into());
    let cancel = AtomicBool::new(false);
    let chat=Chat{
        width:34.,gap:0.18,speed:1.,outgoing:[243,81,121],incoming:[45,194,165],shell:[227,189,80],
        messages:(0..16).map(|i|Message{mine:i%2==1,text:format!("Message {i} from the waterfront. Bring the route map and meet us beside the ferry terminal.")}).collect(),
        ..Default::default()
    };
    let layer = |chat| {
        Scene {
            variant: Variant::PhoneChat,
            phone_chat: Some(chat),
            ..Default::default()
        }
        .layer()
    };
    for aspect in [Aspect::Landscape, Aspect::Portrait, Aspect::Square] {
        let mut p = Project {
            duration: 4.,
            auto_duration: false,
            ..Default::default()
        };
        p.background.map = false;
        p.background.color = [22, 31, 44, 255];
        p.export = ExportSettings {
            aspect,
            ..es_mp4(480, 15)
        };
        p.insert_layer(0, layer(chat.clone()), Default::default());
        let [w, h] = p.export.size();
        let mut gpu = Gpu::new(&rs, [w, h], &p);
        let draw =
            |g: &mut Gpu, p: &Project, t| render_frame(g, p, t, 15, 1, &tiles, &cancel).unwrap().0;
        let changed = |c| {
            let mut p = p.clone();
            p.layers[0] = layer(c);
            p
        };
        let count = |pix: &[u8], color: [u8; 3], tol: u8| {
            pix.as_chunks::<4>()
                .0
                .iter()
                .filter(|px| (0..3).all(|i| px[i].abs_diff(color[i]) <= tol))
                .count()
        };
        let early = draw(&mut gpu, &p, 0.35);
        assert_eq!(count(&early, chat.outgoing, 18), 0);
        let late = draw(&mut gpu, &p, 3.2);
        assert!(count(&late, chat.outgoing, 18) > 200 && count(&late, chat.incoming, 18) > 200);
        assert!(count(&late, chat.shell, 18) > 150);
        let frameless = draw(
            &mut gpu,
            &changed(Chat {
                frame: false,
                status: false,
                island: true,
                ..chat.clone()
            }),
            3.2,
        );
        assert_eq!(count(&frameless, chat.shell, 18), 0);
        assert!(count(&frameless, chat.outgoing, 18) > 200);
        for (variant, label) in [
            (
                Chat {
                    status: false,
                    ..chat.clone()
                },
                "status",
            ),
            (
                Chat {
                    island: true,
                    ..chat.clone()
                },
                "island",
            ),
        ] {
            assert!(
                draw(&mut gpu, &changed(variant), 3.2) != late,
                "{label} toggle at {aspect:?}"
            );
        }
        let mut cut = p.clone();
        assert!(crate::timeline::split_layer(&mut cut, 0, 1.2));
        assert!(draw(&mut gpu, &cut, 3.2) == late, "cut frame at {aspect:?}");
        let mut keyed = chat.clone();
        for (time, x, y, width) in [(0., 0.30, 0.42, 23.), (1., 0.67, 0.59, 33.)] {
            for (track, value) in [
                (&mut keyed.tracks.x, x),
                (&mut keyed.tracks.y, y),
                (&mut keyed.tracks.size, width),
            ] {
                track.insert(crate::keyframes::Keyframe {
                    time,
                    value,
                    ease: crate::project::Ease::Linear,
                });
            }
        }
        let keyed = changed(keyed);
        draw(&mut gpu, &keyed, 0.6);
        let first = gpu.tex.title_hits[0].1;
        draw(&mut gpu, &keyed, 3.);
        let last = gpu.tex.title_hits[0].1;
        assert!(
            last.center().x > first.center().x + w as f32 * 0.17
                && last.center().y > first.center().y
                && last.width() > first.width() * 1.2
        );
        let path = std::env::temp_dir().join(format!("omv-phone-chat-{aspect:?}.png"));
        image::save_buffer(path, &late, w, h, image::ColorType::Rgba8).unwrap();
        if aspect != Aspect::Portrait {
            continue;
        }
        for (format, name) in [(Format::Mp4, "chat.mp4"), (Format::WebM, "chat.webm")] {
            p.export.format = format;
            let out = tmp.path().join(name);
            run(&p, &out, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
            let bytes = decoded_rgba(&out);
            let stride = (w * h * 4) as usize;
            assert_eq!(bytes.len(), 60 * stride);
            let got = &bytes[48 * stride..49 * stride];
            let first = &bytes[5 * stride..6 * stride];
            assert_eq!(count(first, chat.outgoing, 42), 0);
            for color in [chat.incoming, chat.outgoing] {
                let want = count(&late, color, 42);
                let have = count(got, color, 42);
                assert!(
                    want > 200 && want.abs_diff(have) < want / 5,
                    "{name}: {want} vs {have}"
                );
            }
            let mut mismatch = 0u64;
            let mut pixels = 0u64;
            for (a, b) in late.as_chunks::<4>().0.iter().zip(got.as_chunks::<4>().0) {
                if a[..3] == p.background.color[..3] {
                    continue;
                }
                mismatch += (0..3).map(|i| u64::from(a[i].abs_diff(b[i]))).sum::<u64>();
                pixels += 1;
            }
            assert!(
                pixels > 1000 && mismatch < pixels * 25,
                "{name}: {mismatch} across {pixels} pixels"
            );
        }
    }
}

#[test]
#[ignore = "requires GPU and FFmpeg"]
fn social_profiles_draw_platform_controls_and_export_card_after_a_split() {
    use crate::{
        project::Aspect,
        templates::{
            Scene, Variant, comments,
            profiles::{Platform, Profile},
        },
    };
    let tmp = tempfile::tempdir().unwrap();
    let avatar = tmp.path().join("avatar.png");
    let avatar_color = [24, 202, 132];
    image::RgbaImage::from_pixel(90, 60, image::Rgba([24, 202, 132, 255]))
        .save(&avatar)
        .unwrap();
    let cover = tmp.path().join("cover.png");
    let cover_color = [238, 136, 53];
    image::RgbaImage::from_pixel(340, 80, image::Rgba([238, 136, 53, 255]))
        .save(&cover)
        .unwrap();
    let rs = test_rs();
    let tiles = TileCache::without_workers(tmp.path().into());
    let cancel = AtomicBool::new(false);
    let layer = |profile| {
        Scene {
            variant: Variant::SocialProfile,
            profile: Some(profile),
            ..Default::default()
        }
        .layer()
    };
    for aspect in [Aspect::Landscape, Aspect::Portrait, Aspect::Square] {
        let mut p = Project {
            duration: 2.4,
            auto_duration: false,
            ..Default::default()
        };
        p.background.map = false;
        p.background.color = [24, 32, 43, 255];
        p.export = ExportSettings {
            aspect,
            ..es_mp4(480, 20)
        };
        p.insert_layer(0, layer(Profile::default()), Default::default());
        let [w, h] = p.export.size();
        let mut gpu = Gpu::new(&rs, [w, h], &p);
        let draw =
            |g: &mut Gpu, p: &Project, t| render_frame(g, p, t, 20, 1, &tiles, &cancel).unwrap().0;
        let count = |pix: &[u8], color: [u8; 3], tol: u8| {
            pix.as_chunks::<4>()
                .0
                .iter()
                .filter(|px| (0..3).all(|i| px[i].abs_diff(color[i]) < tol))
                .count()
        };
        for platform in Platform::ALL {
            let mut n = Profile::new(platform);
            n.width = 56.;
            n.avatar = Some(comments::load_avatar(&avatar).unwrap());
            if platform == Platform::YouTube {
                n.cover = Some(
                    crate::import::png_base64(&std::fs::read(&cover).unwrap(), 1280)
                        .unwrap()
                        .into(),
                );
            }
            let with = |n| {
                let mut p = p.clone();
                p.layers[0] = layer(n);
                crate::timeline::set_span(&mut p.layers[0], 0., 2.4);
                p
            };
            let mut card = with(n.clone());
            let full = draw(&mut gpu, &card, 1.65);
            assert!(count(&full, avatar_color, 17) > 120);
            assert!(count(&full, n.primary, 17) > 120);
            if platform == Platform::YouTube {
                assert!(count(&full, cover_color, 19) > 700);
                let mut no_photo = n.clone();
                no_photo.cover = None;
                let gradient = draw(&mut gpu, &with(no_photo), 1.65);
                assert_eq!(count(&gradient, cover_color, 19), 0);
            }
            if platform == Platform::TikTok {
                assert!(count(&full, n.badge, 24) > 12);
                let mut plain = n.clone();
                plain.verified = false;
                plain.plus = false;
                plain.icons = false;
                plain.follow_button = false;
                let plain = draw(&mut gpu, &with(plain), 1.65);
                assert_eq!(count(&plain, n.badge, 24) + count(&plain, n.primary, 17), 0);
            }
            let mut fixed = n.clone();
            fixed.counter = false;
            assert!(
                draw(&mut gpu, &card, 0.48) != draw(&mut gpu, &with(fixed), 0.48),
                "{platform:?} counter"
            );
            let mut transparent = n.clone();
            transparent.card = false;
            assert!(draw(&mut gpu, &with(transparent), 1.65) != full);
            let mut cut = card.clone();
            assert!(crate::timeline::split_layer(&mut cut, 0, 0.72));
            assert!(draw(&mut gpu, &cut, 1.65) == full);
            let mut keys = n;
            for (time, x, y, width) in [(0., 0.28, 0.38, 30.), (1., 0.65, 0.57, 50.)] {
                for (track, value) in [
                    (&mut keys.tracks.x, x),
                    (&mut keys.tracks.y, y),
                    (&mut keys.tracks.size, width),
                ] {
                    track.insert(crate::keyframes::Keyframe {
                        time,
                        value,
                        ease: crate::project::Ease::Linear,
                    });
                }
            }
            let keyed = with(keys);
            draw(&mut gpu, &keyed, 0.6);
            let a = gpu.tex.title_hits[0].1;
            draw(&mut gpu, &keyed, 1.85);
            let b = gpu.tex.title_hits[0].1;
            assert!(b.center().x > a.center().x + w as f32 * 0.14 && b.width() > a.width() * 1.16);
            if aspect != Aspect::Landscape {
                continue;
            }
            image::save_buffer(
                std::env::temp_dir().join(format!("omv-profile-{platform:?}.png")),
                &full,
                w,
                h,
                image::ColorType::Rgba8,
            )
            .unwrap();
            card.export.format = Format::WebM;
            let path = tmp.path().join(format!("{platform:?}.webm"));
            run(&card, &path, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
            let decoded = decoded_rgba(&path);
            let stride = (w * h * 4) as usize;
            assert_eq!(decoded.len(), 48 * stride);
            let bytes = &decoded[33 * stride..34 * stride];
            let original = count(&full, avatar_color, 40);
            let actual = count(bytes, avatar_color, 40);
            assert!(
                original.abs_diff(actual) < original / 4,
                "{platform:?}: {original} vs {actual}"
            );
        }
    }
}

#[test]
#[ignore = "requires GPU and FFmpeg"]
fn logo_intro_styles_preserve_alpha_timing_and_encoded_output() {
    use crate::{
        project::Aspect,
        templates::{
            Scene, Variant,
            intro::{Backdrop, Intro, Style},
        },
    };
    let tmp = tempfile::tempdir().unwrap();
    let rs = test_rs();
    let tiles = TileCache::without_workers(tmp.path().into());
    let cancel = AtomicBool::new(false);
    let background = [27, 35, 50, 255];
    let orange = [234, 133, 48, 255];
    let mint = [66, 210, 169, 255];
    let source = tmp.path().join("logo.png");
    image::RgbaImage::from_fn(112, 56, |x, y| {
        image::Rgba(if (12..49).contains(&x) && (8..48).contains(&y) {
            orange
        } else if (63..100).contains(&x) && (8..48).contains(&y) {
            mint
        } else {
            [234, 133, 48, 0]
        })
    })
    .save(&source)
    .unwrap();
    let logo: std::sync::Arc<str> = crate::import::png_base64(&std::fs::read(source).unwrap(), 512)
        .unwrap()
        .into();
    let mut base = Project {
        duration: 2.5,
        auto_duration: false,
        export: es_mp4(320, 8),
        ..Default::default()
    };
    base.background.map = false;
    base.background.color = background;
    let scene = |style| Intro {
        logo: Some(logo.clone()),
        title: "Harbour Atlas".into(),
        tagline: "Tides and trade".into(),
        accent: [115, 185, 245],
        speed: 1.5,
        ..Intro::new(style)
    };
    let project = |intro| {
        let mut p = base.clone();
        p.insert_layer(
            0,
            Scene {
                variant: Variant::Intro,
                intro: Some(intro),
                ..Default::default()
            }
            .layer(),
            Default::default(),
        );
        crate::timeline::set_span(&mut p.layers[0], 0., 2.5);
        p
    };
    let [w, h] = base.export.size();
    let mut gpu = Gpu::new(&rs, [w, h], &base);
    let draw =
        |g: &mut Gpu, p: &Project, t| render_frame(g, p, t, 8, 1, &tiles, &cancel).unwrap().0;
    let pixel = |pix: &[u8], xf: f32, yf: f32| {
        let index = ((h as f32 * yf) as usize * w as usize + (w as f32 * xf) as usize) * 4;
        <[u8; 4]>::try_from(&pix[index..index + 4]).unwrap()
    };
    let close = |a: [u8; 4], b: [u8; 4]| a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 3);
    let mut samples = Vec::new();
    let mut sheet = image::RgbaImage::new(w * 4, h * 4);
    for (i, style) in Style::LOGOS.into_iter().enumerate() {
        let p = project(scene(style));
        let early = draw(&mut gpu, &p, 0.625);
        let next = draw(&mut gpu, &p, 0.875);
        assert!(early != next, "{style:?} must animate");
        assert!(
            !samples.contains(&early),
            "{style:?} must have a distinct motion"
        );
        let settled = draw(&mut gpu, &p, 1.75);
        assert!(settled == draw(&mut gpu, &p, 2.25), "{style:?} final hold");
        for (x, y, expected) in [
            (0.4, 0.39, orange),
            (0.6, 0.39, mint),
            (0.5, 0.39, background),
            (0.04, 0.04, background),
        ] {
            let actual = pixel(&settled, x, y);
            assert!(close(actual, expected), "{style:?} at {x},{y}: {actual:?}");
        }
        image::imageops::replace(
            &mut sheet,
            &image::RgbaImage::from_raw(w, h, early.clone()).unwrap(),
            (w * (i as u32 % 4)).into(),
            (h * (i as u32 / 4)).into(),
        );
        samples.push(early);
    }
    sheet
        .save(std::env::temp_dir().join("omv-logo-intro-styles.png"))
        .unwrap();
    let mut n = scene(Style::Prism);
    let p = project(n.clone());
    let during = draw(&mut gpu, &p, 0.875);
    let mut cut = p.clone();
    assert!(crate::timeline::split_layer(&mut cut, 0, 0.75));
    let mut cut: Project = serde_json::from_slice(&serde_json::to_vec(&cut).unwrap()).unwrap();
    assert!(during == draw(&mut gpu, &cut, 0.875), "split clock");
    n.backdrop = Backdrop::Solid;
    n.solid = [64, 27, 100];
    let solid = draw(&mut gpu, &project(n.clone()), 1.75);
    assert!(close(pixel(&solid, 0.04, 0.04), [64, 27, 100, 255]));
    n.backdrop = Backdrop::Gradient;
    let gradient = draw(&mut gpu, &project(n.clone()), 1.75);
    assert!(!close(
        pixel(&gradient, 0.04, 0.04),
        pixel(&gradient, 0.96, 0.96)
    ));

    n.backdrop = Backdrop::Transparent;
    for (time, x, width) in [(0., 0.24, 60.), (1., 0.65, 115.)] {
        for (track, value) in [(&mut n.tracks.x, x), (&mut n.tracks.size, width)] {
            track.insert(crate::keyframes::Keyframe {
                time,
                value,
                ease: crate::project::Ease::Linear,
            });
        }
    }
    let mut keyed = project(n);
    keyed.export.aspect = Aspect::Portrait;
    let [pw, ph] = keyed.export.size();
    let mut portrait = Gpu::new(&rs, [pw, ph], &keyed);
    draw(&mut portrait, &keyed, 0.625);
    let early = portrait.tex.title_hits[0].1;
    draw(&mut portrait, &keyed, 1.875);
    let late = portrait.tex.title_hits[0].1;
    assert!(late.center().x > early.center().x + pw as f32 * 0.15);
    assert!(late.width() > early.width() * 1.2);

    let stride = (w * h * 4) as usize;
    for (format, ext) in [(Format::Mp4, "mp4"), (Format::WebM, "webm")] {
        cut.export.format = format;
        let path = tmp.path().join(format!("intro.{ext}"));
        run(&cut, &path, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
        let decoded = decoded_rgba(&path);
        assert_eq!(decoded.len(), 20 * stride);
        for frame in [5, 7, 14, 18] {
            let expected = draw(&mut gpu, &cut, frame as f32 / 8.);
            let actual = &decoded[frame * stride..(frame + 1) * stride];
            let error: usize = actual
                .iter()
                .zip(expected)
                .map(|(a, b)| a.abs_diff(b) as usize)
                .sum();
            assert!(
                error < 4 * stride,
                "{ext} frame {frame} mean error {}",
                error as f32 / stride as f32
            );
        }
    }
}

#[test]
#[ignore = "requires GPU and FFmpeg"]
fn light_line_intros_draw_distinct_paths_and_keep_preview_export_in_sync() {
    use crate::{
        project::Aspect,
        templates::{
            Scene, Variant,
            intro::{Backdrop, Intro, Style},
        },
    };
    let tmp = tempfile::tempdir().unwrap();
    let rs = test_rs();
    let tiles = TileCache::without_workers(tmp.path().into());
    let cancel = AtomicBool::new(false);
    let mut base = Project {
        duration: 2.5,
        auto_duration: false,
        export: es_mp4(288, 24),
        ..Default::default()
    };
    base.background.map = false;
    base.background.color = [20, 28, 42, 255];
    let project = |base: &Project, intro, position| {
        let mut p = base.clone();
        p.insert_layer(
            0,
            Scene {
                variant: Variant::Intro,
                intro: Some(intro),
                preset_position: Some(position),
                ..Default::default()
            }
            .layer(),
            Default::default(),
        );
        crate::timeline::set_span(&mut p.layers[0], 0., 2.5);
        p
    };
    let [w, h] = base.export.size();
    let mut gpu = Gpu::new(&rs, [w, h], &base);
    let draw =
        |g: &mut Gpu, p: &Project, t| render_frame(g, p, t, 24, 1, &tiles, &cancel).unwrap().0;
    let mut samples = Vec::new();
    let mut sheet = image::RgbaImage::new(w * 5, h * 2);
    let accent = [250, 151, 65];
    let line_pixels = |pixels: &[u8]| {
        pixels
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|px| px[0] > 155 && i16::from(px[0]) - i16::from(px[2]) > 45)
            .count()
    };
    for (i, style) in Style::LINES.into_iter().enumerate() {
        let p = project(
            &base,
            Intro {
                accent,
                tagline: "Follow the shoreline".into(),
                speed: 1.5,
                ..Intro::new(style)
            },
            [0.5, 0.5],
        );
        let early = draw(&mut gpu, &p, 0.375);
        let moving = draw(&mut gpu, &p, 0.875);
        let complete = draw(&mut gpu, &p, 1.625);
        assert!(
            line_pixels(&early) + 50 < line_pixels(&complete),
            "{style:?} draws its path"
        );
        assert!(early != moving && moving != complete);
        assert!(
            complete == draw(&mut gpu, &p, 2.25),
            "{style:?} finished hold"
        );
        assert!(
            !samples.contains(&complete),
            "{style:?} must draw distinct artwork"
        );
        let mut cut = p.clone();
        assert!(crate::timeline::split_layer(&mut cut, 0, 0.625));
        let cut: Project = serde_json::from_slice(&serde_json::to_vec(&cut).unwrap()).unwrap();
        assert!(
            draw(&mut gpu, &cut, 0.875) == moving,
            "{style:?} split clock"
        );
        image::imageops::replace(
            &mut sheet,
            &image::RgbaImage::from_raw(w, h, complete.clone()).unwrap(),
            (w * (i as u32 % 5)).into(),
            (h * (i as u32 / 5)).into(),
        );
        samples.push(complete);
    }
    sheet
        .save(std::env::temp_dir().join("omv-light-line-intros.png"))
        .unwrap();

    for (aspect, style, backdrop, format, ext) in [
        (
            Aspect::Portrait,
            Style::GoldenOrbit,
            Backdrop::Gradient,
            Format::WebM,
            "webm",
        ),
        (
            Aspect::Square,
            Style::LocationReveal,
            Backdrop::Solid,
            Format::Mp4,
            "mp4",
        ),
    ] {
        base.export.aspect = aspect;
        base.export.format = format;
        let mut intro = Intro {
            backdrop,
            accent,
            title: "Harbour Atlas".into(),
            tagline: "East channel".into(),
            ..Intro::new(style)
        };
        for (time, x) in [(0., 0.36), (1., 0.65)] {
            intro.tracks.x.insert(crate::keyframes::Keyframe {
                time,
                value: x,
                ease: crate::project::Ease::Linear,
            });
        }
        let mut p = project(&base, intro, [0.5, 0.5]);
        for (time, value) in [(0.75, 1.), (2.25, 0.)] {
            p.meta_mut(0).transform.opacity.insert(crate::keyframes::Keyframe {
                time,
                value,
                ease: crate::project::Ease::Linear,
            });
        }
        let saved = tmp.path().join("keyed-intro.omv");
        crate::project::save(&p, &saved).unwrap();
        let mut p = crate::project::load(&saved).unwrap();
        assert!(crate::timeline::split_layer(&mut p, 0, 1.0));
        let [w, h] = p.export.size();
        let mut gpu = Gpu::new(&rs, [w, h], &p);
        assert_eq!(draw(&mut gpu, &p, 2.25), draw(&mut gpu, &base, 2.25));
        assert_ne!(draw(&mut gpu, &p, 1.5), draw(&mut gpu, &base, 1.5));
        let path = tmp.path().join(format!("intro.{ext}"));
        run(&p, &path, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
        let decoded = decoded_rgba(&path);
        let stride = (w * h * 4) as usize;
        assert_eq!(decoded.len(), 60 * stride);
        for frame in [9, 21, 36, 54] {
            let expected = draw(&mut gpu, &p, frame as f32 / 24.);
            let actual = &decoded[frame * stride..(frame + 1) * stride];
            let err: usize = actual
                .iter()
                .zip(expected)
                .map(|(a, b)| a.abs_diff(b) as usize)
                .sum();
            assert!(err < 4 * stride, "{aspect:?} {ext} frame {frame}");
        }
    }
}
