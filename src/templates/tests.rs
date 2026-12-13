use super::*;
#[test]
fn target_counts_with_sign_separator_precision_and_a_literal_fallback() {
    for (source, half, end) in [
        ("4,2", "2,1", "4,2"),
        ("-12.50", "-6.25", "-12.50"),
        ("1200", "600", "1200"),
        ("N/A", "N/A", "N/A"),
        ("", "", ""),
    ] {
        assert_eq!(count(source, 0.5), half);
        assert_eq!(count(source, 1.), end);
    }
}
#[test]
fn variants_keep_separate_content_and_preset_names_stay_on_the_device() {
    let dir = tempfile::tempdir().unwrap();
    let mut library = Library::open(dir.path().into()).unwrap();
    let mut s = Scene::default();
    s.metric.target = "17,50".into();
    s.variant = Variant::Newspaper;
    s.paper.phrase = "bright water".into();
    library.save("Sunday / special", &s).unwrap();
    assert_eq!(Library::open(dir.path().into()).unwrap().items[0].1, s);
    assert!(library.save("Sunday / special", &Scene::default()).is_err());
    assert!(library.save("  ", &s).is_err());
}

#[test]
fn marker_follows_unicode_glyphs_across_soft_wraps_and_newlines() {
    let ctx = egui::Context::default();
    let mut out = ctx.run_ui(Default::default(), |ui| {
        let text = "Cà phê\nBờ sông đẹp và yên tĩnh. Bờ sông.";
        let phrase = "phê\nBờ sông đẹp và yên";
        let g = ui.painter().layout(
            text.into(),
            egui::FontId::proportional(18.),
            egui::Color32::BLACK,
            86.,
        );
        let spans = render::highlights(&g, text, phrase, egui::Pos2::ZERO);
        assert!(spans.len() >= 3);
        assert!(spans[0].left() > 5.);
        assert!(spans.windows(2).all(|r| r[1].top() > r[0].top()));
        assert!(render::highlights(&g, text, "", egui::Pos2::ZERO).is_empty());
        assert!(render::highlights(&g, text, "absent", egui::Pos2::ZERO).is_empty());
        let repeats = render::highlights(&g, text, "Bờ", egui::Pos2::ZERO);
        assert_eq!(repeats.len(), 1);
        assert_eq!(spans[1].top(), repeats[0].top());
    });
    out.textures_delta.clear();
}

#[test]
fn saved_template_retains_both_variants_and_bounds_block_controls_on_open() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("scene.omv");
    let mut p = crate::project::Project::default();
    let mut s = Scene::default();
    s.metric.target = "-12,75".into();
    s.metric.tagline.clear();
    s.paper.headline = "雨の街 ".repeat(220);
    s.paper.body_block = Block {
        scale: 30.,
        x: -150.,
        y: 80.,
    };
    p.insert_layer(0, s.clone().layer(), Default::default());
    p.meta_mut(0).name = "Weekend edition".into();
    crate::project::save(&p, &path).unwrap();
    let opened = crate::project::load(&path).unwrap();
    let crate::project::Layer::Template { content, .. } = &opened.layers[0] else {
        panic!()
    };
    s.clean();
    assert_eq!(**content, s);
    assert_eq!(
        content.paper.body_block,
        Block {
            scale: 3.,
            x: -50.,
            y: 50.
        }
    );
    assert_eq!(crate::timeline::display_name(&opened, 0), "Weekend edition");
    assert_eq!(count("Infinity", 0.2), "Infinity");
    assert_eq!(count("9".repeat(350).as_str(), 0.4), "9".repeat(350));
    assert_eq!(count("+2.50", 0.5), "+1.25");
}

#[test]
fn rolling_sequence_stops_at_exact_extreme_and_wraps_calendar_laps_forward() {
    use super::roll::{Kind, Roll};
    let mut r = Roll {
        from: 20,
        to: 16,
        ..Default::default()
    };
    assert_eq!(
        (r.steps(), r.label(0), r.label(3), r.label(4)),
        (4, "20".into(), "17".into(), "16".into())
    );
    r.from = i64::MIN;
    r.to = i64::MAX;
    assert_eq!(r.steps(), 400);
    assert_eq!(r.label(0), i64::MIN.to_string());
    assert_eq!(r.label(400), i64::MAX.to_string());
    r.kind = Kind::Weekday;
    r.week = [5, 1];
    r.laps = 1;
    r.english = true;
    assert_eq!(r.steps(), 10);
    assert_eq!(r.label(0), "Saturday");
    assert_eq!(r.label(2), "Monday");
    assert_eq!(r.label(10), "Tuesday");
    r.kind = Kind::Month;
    r.month = [11, 0];
    r.laps = 0;
    r.english = false;
    assert_eq!(r.steps(), 1);
    assert_eq!(r.label(1), "มกราคม");
    assert_eq!(r.phase(0., 0.1), 0.);
    assert_eq!(r.phase(0.1, 0.1), 1.);
    assert_eq!(r.phase(0.1, 5.), 0.);
    assert_eq!(r.phase(2.8, 5.), 1.);
}

#[test]
fn comment_list_import_preserves_people_and_rejects_partial_edits() {
    use super::comments::{Comments, Person};
    let mut c = Comments {
        people: vec![
            Person::new("Mai", "Hello", 12),
            Person::new("Sam", "Hi", 43),
        ],
        ..Default::default()
    };
    c.people[0].verified = true;
    c.apply_list("Sam\tDifferent text\nMai | Cà phê | chiều\nKim | New")
        .unwrap();
    assert_eq!(c.people[0].seed, 43);
    assert!(c.people[1].verified);
    assert_eq!(c.people[1].body, "Cà phê | chiều");
    let before = c.clone();
    assert!(c.apply_list("Joe | valid\ninvalid line").is_err());
    assert_eq!(c, before);
    c.delay = 0.5;
    c.gap = 0.25;
    assert_eq!(c.visible(0.49), 0);
    assert_eq!(c.visible(0.51), 1);
    assert_eq!(c.visible(1.25), 3);
    c.apply_list("").unwrap();
    assert!(c.people.is_empty());
    assert_eq!(c.visible(5.), 0);
}

#[test]
fn uploaded_comment_avatar_survives_project_and_preset_reload_and_failed_replacement() {
    use super::comments::{Comments, Platform};
    let tmp = tempfile::tempdir().unwrap();
    let source = tmp.path().join("portrait.png");
    let im = image::RgbaImage::from_pixel(240, 160, image::Rgba([20, 200, 90, 255]));
    im.save(&source).unwrap();
    let mut c = Comments {
        platform: Platform::Facebook,
        ..Default::default()
    };
    c.people[1].load_avatar(&source).unwrap();
    let photo = c.people[1].photo.clone().unwrap();
    assert!(
        c.people[1]
            .load_avatar(&tmp.path().join("missing.png"))
            .is_err()
    );
    assert_eq!(c.people[1].photo.as_ref().unwrap(), &photo);
    let scene = Scene {
        variant: Variant::Comments,
        comments: Some(c),
        ..Default::default()
    };
    let libdir = tmp.path().join("presets");
    let mut lib = Library::open(libdir.clone()).unwrap();
    lib.save("Harbour", &scene).unwrap();
    let mut project = crate::project::Project::default();
    project.insert_layer(0, scene.clone().layer(), Default::default());
    let file = tmp.path().join("replies.omv");
    crate::project::save(&project, &file).unwrap();
    std::fs::remove_file(&source).unwrap();
    let reopened = crate::project::load(&file).unwrap();
    let crate::project::Layer::Template { content, .. } = &reopened.layers[0] else {
        panic!()
    };
    assert_eq!(**content, scene);
    assert_eq!(Library::open(libdir).unwrap().items[0].1, scene);
    let mut broken = scene;
    let c = broken.comments.as_mut().unwrap();
    c.people[0].photo = Some("invalid image".into());
    c.top = 0.88;
    c.bottom = 0.12;
    c.clean();
    assert!(c.people[0].photo.is_none());
    assert!(c.bottom >= c.top + 0.099);
    assert_eq!(c.people[1].photo.as_ref().unwrap(), &photo);
}

#[test]
fn larger_comment_preset_reopens_all_embedded_faces() {
    use super::comments::Comments;
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("avatar.png");
    let mut state = 123u32;
    let im = image::RgbaImage::from_fn(128, 128, |_, _| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        let [r, g, b, _] = state.to_le_bytes();
        image::Rgba([r, g, b, 255])
    });
    im.save(&file).unwrap();
    let mut c = Comments::default();
    let mut person = c.people.remove(0);
    person.load_avatar(&file).unwrap();
    c.people = vec![person; 38];
    let scene = Scene {
        variant: Variant::Comments,
        comments: Some(c),
        ..Default::default()
    };
    assert!(serde_json::to_vec(&scene).unwrap().len() > 2 * 1024 * 1024);
    let mut library = Library::open(tmp.path().to_owned()).unwrap();
    library.save("Weekend replies", &scene).unwrap();
    assert_eq!(
        Library::open(tmp.path().to_owned()).unwrap().items[0].1,
        scene
    );
}

#[test]
fn older_template_styles_load_and_keep_authored_text() {
    use super::{clippings::Language, money, subscribe};
    let card: subscribe::Card = serde_json::from_str(
        r#"{"style":"Vietnamese","channel":"River Journal","before":"Join the crew"}"#,
    )
    .unwrap();
    assert_eq!(card.style, subscribe::Style::Thai);
    assert_eq!(card.channel, "River Journal");
    assert_eq!(card.before, "Join the crew");
    assert_eq!(
        serde_json::from_str::<Language>(r#""Vietnamese""#).unwrap(),
        Language::Thai,
    );
    assert_eq!(
        serde_json::from_str::<money::Style>(r#""Dong""#).unwrap(),
        money::Style::Baht,
    );
}

#[test]
fn subscription_defaults_and_click_state_share_one_clip_clock() {
    use super::subscribe::{BELL, CLICK, Card, Style};
    let mut card = Card::new(Style::Thai);
    assert_eq!(card.before, "ติดตาม");
    assert_eq!(card.after, "ติดตามแล้ว");
    assert!(!card.state(CLICK - 0.001).subscribed);
    assert!(card.state(CLICK).subscribed);
    card.apply_style(Style::Bell);
    assert!(card.bell);
    assert!(card.state(BELL).rang);
    card.before = "Join".into();
    card.apply_style(Style::Plain);
    assert_eq!(card.before, "Join");
    assert!(!card.bell);
    assert!(card.state(1.).alpha < 0.001);
    card.fade = false;
    assert_eq!(card.state(1.).alpha, 1.);
}

#[test]
fn subscribe_sound_tracks_clip_length_visibility_volume_and_cut_tails() {
    use super::subscribe::{BELL, CLICK, Card, Style};
    use crate::motion::sound::Schedule;
    let mut p = crate::project::Project::default();
    let insert = |card: Card| {
        Scene {
            variant: Variant::Subscribe,
            subscribe: Some(card),
            ..Default::default()
        }
        .layer()
    };
    let mut card = Card::new(Style::Bell);
    p.insert_layer(0, insert(card.clone()), Default::default());
    crate::timeline::set_span(&mut p.layers[0], 1., 3.);
    let baseline = Schedule::from_project(&p);
    let sound =
        |s: &Schedule, time: f32| s.stream(time).take(960).map(|v| v * v).sum::<f32>() / 960.;
    let click = 1. + 2. * CLICK;
    let bell = 1. + 2. * BELL;
    for time in [click, bell] {
        assert_eq!(sound(&baseline, time - 0.03), 0.);
        assert!(sound(&baseline, time) > 0.004);
    }
    let mut split = p.clone();
    assert!(crate::timeline::split_layer(&mut split, 0, click + 0.02));
    assert!(
        baseline
            .stream(click)
            .take(10000)
            .eq(Schedule::from_project(&split).stream(click).take(10000))
    );
    assert!(crate::timeline::trim_before(&mut split, 1.5));
    assert!(
        baseline
            .stream(bell)
            .take(2000)
            .eq(Schedule::from_project(&split).stream(bell - 1.5).take(2000))
    );
    card.volume *= 0.5;
    p.layers[0] = insert(card.clone());
    crate::timeline::set_span(&mut p.layers[0], 1., 3.);
    assert!(
        (sound(&Schedule::from_project(&p), click) / sound(&baseline, click) - 0.25).abs() < 0.001
    );
    card.sound = false;
    p.layers[0] = insert(card);
    assert!(Schedule::from_project(&p).is_empty());
    p.layers[0] = insert(Card::default());
    p.meta_mut(0).hidden = true;
    assert!(Schedule::from_project(&p).is_empty());
}

#[test]
fn subscribe_preset_retains_relative_property_keys_and_canvas_position() {
    use crate::keyframes::Keyframe;
    let tmp = tempfile::tempdir().unwrap();
    let avatar = tmp.path().join("face.png");
    image::RgbaImage::from_pixel(7, 9, image::Rgba([76, 140, 82, 255]))
        .save(&avatar)
        .unwrap();
    let photo = comments::load_avatar(&avatar).unwrap();
    let mut c = subscribe::Card::new(subscribe::Style::Bell);
    c.avatar = Some(photo.clone());
    c.tracks.size.insert(Keyframe {
        time: 0.25,
        value: 40.,
        ease: crate::project::Ease::Linear,
    });
    c.tracks.size.insert(Keyframe {
        time: 0.75,
        value: 80.,
        ease: crate::project::Ease::Linear,
    });
    let s = Scene {
        variant: Variant::Subscribe,
        preset_position: Some([0.65, 0.42]),
        subscribe: Some(c),
        ..Default::default()
    };
    let mut project = crate::project::Project::default();
    project.insert_layer(0, s.clone().layer(), Default::default());
    let restored: crate::project::Project =
        serde_json::from_str(&serde_json::to_string(&project).unwrap()).unwrap();
    assert_eq!(restored.layers[0], project.layers[0]);
    std::fs::remove_file(avatar).unwrap();
    Library::open(tmp.path().to_owned())
        .unwrap()
        .save("Harbour channel", &s)
        .unwrap();
    let l = Library::open(tmp.path().to_owned())
        .unwrap()
        .items
        .remove(0)
        .1
        .layer();
    let crate::project::Layer::Template { content, pos, .. } = l else {
        panic!()
    };
    assert_eq!(pos, [0.65, 0.42]);
    assert!(content.preset_position.is_none());
    let c = content.subscription().unwrap();
    assert_eq!(c.avatar.as_deref(), Some(photo.as_ref()));
    assert_eq!(
        c.tracks
            .size
            .sample(subscribe::phase(4., [2., 6.]), c.width),
        60.
    );
}

#[test]
fn notification_presets_keep_phone_content_keys_and_valid_ranges() {
    use super::notification::{Emblem, Notice};
    let mut n = Notice::phone();
    assert!(n.frame && n.light && n.status && !n.stack);
    assert_eq!(n.width, 34.);
    assert_eq!(n.max_lines, 2);
    assert_eq!(Emblem::ALL.len(), 14);
    n.stack = true;
    n.frame = false;
    n.title = "Café 港".into();
    n.emblem = Emblem::Appointment;
    n.speed = 5.;
    n.stagger = -2.;
    n.width = 0.;
    n.max_lines = 7;
    n.tracks.x.insert(crate::keyframes::Keyframe {
        time: 0.4,
        value: 0.24,
        ease: crate::project::Ease::Linear,
    });
    let mut s = Scene {
        variant: Variant::PhoneNotification,
        notification: Some(n),
        preset_position: Some([0.6, 0.3]),
        ..Default::default()
    };
    s.clean();
    let n = s.notification.as_ref().unwrap();
    assert_eq!(
        (n.speed, n.stagger, n.width, n.max_lines),
        (3., 0.3, 12., 4)
    );
    let tmp = tempfile::tempdir().unwrap();
    Library::open(tmp.path().into())
        .unwrap()
        .save("Harbour alert", &s)
        .unwrap();
    let loaded = Library::open(tmp.path().into()).unwrap().items.remove(0).1;
    assert_eq!(loaded, s);
    let crate::project::Layer::Template {
        pos, content, end, ..
    } = loaded.layer()
    else {
        panic!()
    };
    assert_eq!((pos, end), ([0.6, 0.3], 4.));
    assert_eq!(content.placement_tracks().unwrap().x.sample(0.4, 0.), 0.24);
}

#[test]
fn search_box_types_whole_graphemes_and_round_trips_keys_and_colors() {
    use super::search::{SearchBox, typed};
    let query = "e\u{301}🇻🇳👩🏽‍🚀港";
    for (count, expected) in ["", "e\u{301}", "e\u{301}🇻🇳", "e\u{301}🇻🇳👩🏽‍🚀", query]
        .into_iter()
        .enumerate()
    {
        assert_eq!(typed(query, count as f32 / 4.), expected);
    }
    assert_eq!(typed("", 1.), "");
    let mut b = SearchBox {
        query: query.into(),
        secondary: String::new(),
        multicolor: true,
        word_color: [4, 52, 93],
        ..Default::default()
    };
    assert_eq!(b.width, 70.);
    b.tracks.x.insert(crate::keyframes::Keyframe {
        time: 0.5,
        value: 0.76,
        ease: crate::project::Ease::Linear,
    });
    let s = Scene {
        variant: Variant::Search,
        search: Some(b),
        preset_position: Some([0.23, 0.47]),
        ..Default::default()
    };
    let dir = tempfile::tempdir().unwrap();
    Library::open(dir.path().into())
        .unwrap()
        .save("Harbour search", &s)
        .unwrap();
    let restored = Library::open(dir.path().into()).unwrap().items.remove(0).1;
    assert_eq!(restored, s);
    let mut p = crate::project::Project::default();
    p.insert_layer(0, restored.layer(), Default::default());
    let copy: crate::project::Project =
        serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
    let crate::project::Layer::Template {
        content, pos, end, ..
    } = &copy.layers[0]
    else {
        panic!()
    };
    assert_eq!((*pos, *end), ([0.23, 0.47], 4.));
    assert_eq!(content.search, s.search);
    assert_eq!(content.placement_tracks().unwrap().x.sample(0.5, 0.), 0.76);
}

#[test]
fn follow_presets_keep_the_avatar_colors_and_click_at_the_authored_phase() {
    use super::follow::{CLICK, Follow};
    use crate::{
        keyframes::Keyframe,
        motion::sound::Schedule,
        project::{Ease, Project},
    };
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("face.png");
    image::RgbaImage::from_pixel(30, 60, image::Rgba([21, 170, 108, 255]))
        .save(&path)
        .unwrap();
    let mut f = Follow {
        show_name: false,
        avatar: Some(comments::load_avatar(&path).unwrap()),
        subline: "Trips by ferry".into(),
        sub_color: [107, 225, 200, 140],
        ..Default::default()
    };
    f.tracks.size.insert(Keyframe {
        time: 0.5,
        value: 34.,
        ease: Ease::Linear,
    });
    let scene = Scene {
        variant: Variant::Follow,
        follow: Some(f),
        preset_position: Some([0.61, 0.43]),
        ..Default::default()
    };
    Library::open(tmp.path().into())
        .unwrap()
        .save("Ferry updates", &scene)
        .unwrap();
    std::fs::remove_file(path).unwrap();
    let loaded = Library::open(tmp.path().into()).unwrap().items.remove(0).1;
    assert_eq!(loaded, scene);
    let mut p = Project::default();
    p.insert_layer(0, loaded.layer(), Default::default());
    crate::timeline::set_span(&mut p.layers[0], 1., 3.);
    let json = serde_json::to_string(&p).unwrap();
    let copy: Project = serde_json::from_str(&json).unwrap();
    assert_eq!(p, copy);
    let clock = 1. + 2. * CLICK;
    let orig = Schedule::from_project(&p);
    let power = |s: &Schedule, t| s.stream(t).take(1200).map(|x| x * x).sum::<f32>() / 1200.;
    assert_eq!(power(&orig, clock - 0.05), 0.);
    assert!(power(&orig, clock) > 0.001);
    let mut cut = p.clone();
    assert!(crate::timeline::split_layer(&mut cut, 0, clock + 0.014));
    assert!(
        orig.stream(clock)
            .take(8000)
            .eq(Schedule::from_project(&cut).stream(clock).take(8000))
    );
    let crate::project::Layer::Template { content, .. } = &mut p.layers[0] else {
        panic!()
    };
    content.follow.as_mut().unwrap().sound = false;
    assert!(Schedule::from_project(&p).is_empty());
}

#[test]
fn facebook_layouts_preserve_hidden_fields_and_sync_the_follow_click() {
    use super::facebook::{CLICK, Page};
    let tmp = tempfile::tempdir().unwrap();
    let source = tmp.path().join("page.png");
    image::RgbaImage::from_pixel(24, 24, image::Rgba([21, 170, 108, 255]))
        .save(&source)
        .unwrap();
    let mut card = Page {
        avatar: Some(comments::load_avatar(&source).unwrap()),
        tagline: "Ferry trips".into(),
        search: false,
        ..Default::default()
    };
    assert_eq!(card.width, 82.);
    card.compact = true;
    card.tracks.x.insert(crate::keyframes::Keyframe {
        time: 0.5,
        value: 0.6,
        ease: crate::project::Ease::Linear,
    });
    let scene = Scene {
        variant: Variant::Facebook,
        facebook: Some(card),
        ..Default::default()
    };
    std::fs::remove_file(source).unwrap();
    Library::open(tmp.path().into())
        .unwrap()
        .save("Page", &scene)
        .unwrap();
    let restored = Library::open(tmp.path().into()).unwrap().items.remove(0).1;
    assert_eq!(restored, scene);
    let mut p = crate::project::Project::default();
    p.insert_layer(0, restored.layer(), Default::default());
    let mut p: crate::project::Project =
        serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
    crate::timeline::set_span(&mut p.layers[0], 1., 3.);
    let t = 1. + 2. * CLICK;
    let schedule = crate::motion::sound::Schedule::from_project(&p);
    assert!(schedule.stream(t - 0.05).take(1200).all(|x| x == 0.));
    assert!(schedule.stream(t).take(1200).any(|x| x.abs() > 0.01));
    let mut cut = p.clone();
    assert!(crate::timeline::split_layer(&mut cut, 0, t + 0.01));
    assert!(
        schedule
            .stream(t)
            .take(8000)
            .eq(crate::motion::sound::Schedule::from_project(&cut)
                .stream(t)
                .take(8000))
    );
    let crate::project::Layer::Template { content, .. } = &mut p.layers[0] else {
        panic!()
    };
    let card = content.facebook.as_mut().unwrap();
    card.compact = false;
    assert_eq!(card.tagline, "Ferry trips");
    assert!(!card.search);
    card.sound = false;
    assert!(crate::motion::sound::Schedule::from_project(&p).is_empty());
}

#[test]
fn website_button_style_and_click_survive_save_and_split() {
    use super::website::{Button, CLICK, Style};
    let mut p = crate::project::Project::default();
    let button = Button {
        style: Style::Silver,
        after: "Opened".into(),
        outline: true,
        ..Default::default()
    };
    let scene = Scene {
        variant: Variant::Website,
        website: Some(button.clone()),
        ..Default::default()
    };
    p.insert_layer(0, scene.layer(), Default::default());
    let mut p: crate::project::Project =
        serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
    let crate::project::Layer::Template { content, .. } = &p.layers[0] else {
        panic!()
    };
    assert_eq!(content.website.as_ref(), Some(&button));
    crate::timeline::set_span(&mut p.layers[0], 0., 2.);
    let schedule = crate::motion::sound::Schedule::from_project(&p);
    let click = 2. * CLICK;
    assert!(schedule.stream(click - 0.1).take(1000).all(|v| v == 0.));
    assert!(schedule.stream(click).take(1000).any(|v| v.abs() > 0.02));
    assert!(crate::timeline::split_layer(&mut p, 0, click + 0.012));
    assert!(
        schedule
            .stream(click)
            .take(7000)
            .eq(crate::motion::sound::Schedule::from_project(&p)
                .stream(click)
                .take(7000))
    );
}

#[test]
fn history_video_keeps_its_loop_clock_after_a_split_and_portable_move() {
    use super::history::{History, Style};
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("archive.mp4");
    std::fs::write(&file, b"asset fixture").unwrap();
    let history = History {
        style: Style::Dossier,
        video: Some(crate::video::VideoClip {
            path: file,
            duration: 2.,
            trim: 0.25,
            used: 1.,
            ..Default::default()
        }),
        ..Default::default()
    };
    let mut project = crate::project::Project::default();
    let scene = Scene {
        variant: Variant::History,
        history: Some(history),
        ..Default::default()
    };
    project.insert_layer(0, scene.layer(), Default::default());
    assert!(crate::timeline::split_layer(&mut project, 0, 1.5));
    let check = |p: &crate::project::Project| {
        let layer = p.render_text_layer(1, 2.375).unwrap();
        let crate::project::Layer::Template { content, start, .. } = layer else {
            panic!()
        };
        let history = content.history.as_ref().unwrap();
        assert_eq!(history.video_time(start, 2.375), Some(0.625));
        assert!(history.video.as_ref().unwrap().path.is_file());
    };
    check(&project);
    let bundle = crate::assets::bundle(
        &project,
        &tmp.path().join("bundle").join("project.omv.json"),
    )
    .unwrap();
    let moved = tmp.path().join("moved");
    std::fs::rename(bundle.parent().unwrap(), &moved).unwrap();
    check(&crate::project::load(&moved.join("project.omv.json")).unwrap());
}

#[test]
fn newspaper_sequence_round_trips_and_uses_first_headline_only_once() {
    use super::clippings::{Clippings, Language};
    let scene = Scene {
        variant: Variant::Clippings,
        clippings: Some(Clippings {
            language: Language::Thai,
            keyword: "ท่าเรือ".into(),
            headline: "ข่าวใหม่จากท่าเรือ".into(),
            pin: true,
            interval: 0.15,
            ..Default::default()
        }),
        ..Default::default()
    };
    let tmp = tempfile::tempdir().unwrap();
    Library::open(tmp.path().into())
        .unwrap()
        .save("Harbour montage", &scene)
        .unwrap();
    let restored = Library::open(tmp.path().into()).unwrap().items.remove(0).1;
    assert_eq!(restored, scene);
    let news = restored.clippings.as_ref().unwrap();
    assert_eq!(news.headline_for(0), "ข่าวใหม่จากท่าเรือ");
    assert_ne!(news.headline_for(1), news.headline_for(0));
    assert_ne!(news.headline_for(8), news.headline_for(0));
    assert!((1..16).all(|n| news.headline_for(n).contains("ท่าเรือ")));
    assert_eq!(news.page_index(0.149), 0);
    assert_eq!(news.page_index(0.150), 1);
}

#[test]
fn newspaper_highlight_keeps_independent_language_copy_and_one_inline_phrase() {
    use super::{clippings::Language, newspaper_highlight::Highlight};
    let mut highlight = Highlight {
        language: Language::English,
        ..Default::default()
    };
    highlight.copies[0].phrase = "the harbour".into();
    highlight.copies[0].sentence = "The harbour opens early today.".into();
    highlight.copies[1].phrase = "ท่าเรือ".into();
    highlight.copies[1].headline = "ข่าวเช้า".into();
    assert_eq!(highlight.sentence_for(2), "The harbour opens early today.");
    highlight.language = Language::Thai;
    highlight.copies[1].sentence = "เรือเทียบท่าตอนเช้า".into();
    let sentence = highlight.sentence_for(3);
    assert!(sentence.starts_with("เรือเทียบท่าตอนเช้า"));
    assert_eq!(sentence.matches("ท่าเรือ").count(), 1);
    assert_eq!(highlight.index(0.099), 0);
    assert_eq!(highlight.index(0.100), 1);
    let scene = Scene {
        variant: Variant::NewspaperHighlight,
        newspaper_highlight: Some(highlight),
        ..Default::default()
    };
    let tmp = tempfile::tempdir().unwrap();
    Library::open(tmp.path().into())
        .unwrap()
        .save("Inline clipping", &scene)
        .unwrap();
    let saved = Library::open(tmp.path().into()).unwrap().items.remove(0).1;
    assert_eq!(saved, scene);
    let mut p = crate::project::Project::default();
    p.insert_layer(0, saved.layer(), Default::default());
    assert_eq!(crate::timeline::span(&p.layers[0], p.duration), (0., 4.));
    let loaded: crate::project::Project =
        serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
    assert_eq!(loaded, p);
}

#[test]
fn money_rain_embeds_both_faces_and_preserves_burst_origin_and_clock() {
    use super::money::{Money, Notes, Style};
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("voucher.png");
    image::RgbaImage::from_pixel(700, 250, image::Rgba([40, 210, 153, 255]))
        .save(&path)
        .unwrap();
    let mut money = Money {
        style: Style::Burst,
        burst_notes: Notes::Mixed,
        ..Default::default()
    };
    money.load_face(&path, false).unwrap();
    assert_eq!(money.face(true), money.face(false));
    image::RgbaImage::from_pixel(90, 35, image::Rgba([173, 44, 152, 255]))
        .save(&path)
        .unwrap();
    money.load_face(&path, true).unwrap();
    assert_ne!(money.face(true), money.face(false));
    let scene = Scene {
        variant: Variant::Money,
        money: Some(money),
        preset_position: Some([0.3, 0.7]),
        ..Default::default()
    };
    let mut lib = Library::open(temp.path().into()).unwrap();
    lib.save("Voucher burst", &scene).unwrap();
    std::fs::remove_file(path).unwrap();
    let saved = Library::open(temp.path().into()).unwrap().items.remove(0).1;
    assert_eq!(saved, scene);
    let mut p = crate::project::Project::default();
    p.insert_layer(0, saved.layer(), Default::default());
    assert!(crate::timeline::split_layer(&mut p, 0, 1.));
    let layer = p.render_text_layer(1, 1.25).unwrap();
    let crate::project::Layer::Template {
        content,
        pos,
        start,
        ..
    } = layer
    else {
        panic!()
    };
    assert_eq!(pos, [0.3, 0.7]);
    assert_eq!(start, 0.);
    let money = content.money.as_ref().unwrap();
    assert_eq!(money.burst_notes, Notes::Mixed);
    assert!((money.burst_age(1.25 - start) - money.burst_age(3.85)).abs() < 1e-6);
}

#[test]
fn demographics_rows_and_keyed_offset_round_trip_across_layouts() {
    use super::demographics::{Demographics, Style};
    use crate::{keyframes::Keyframe, project::Ease};
    let mut chart = Demographics {
        style: Style::Compare,
        ..Default::default()
    };
    chart.groups[0].percent = 68.5;
    chart.groups[0].second = 82.;
    chart.groups[0].people = 5;
    chart.groups[0].subline = "Survey responses".into();
    chart.points = ["Spring".into(), "Autumn".into()];
    chart.tracks.x.insert(Keyframe {
        time: 0.5,
        value: 0.78,
        ease: Ease::Linear,
    });
    let scene = Scene {
        variant: Variant::Demographics,
        demographics: Some(chart),
        preset_position: Some([0.6, 0.44]),
        ..Default::default()
    };
    let tmp = tempfile::tempdir().unwrap();
    Library::open(tmp.path().into())
        .unwrap()
        .save("Quarterly survey", &scene)
        .unwrap();
    let loaded = Library::open(tmp.path().into()).unwrap().items.remove(0).1;
    assert_eq!(loaded, scene);
    let mut p = crate::project::Project::default();
    p.insert_layer(0, loaded.layer(), Default::default());
    assert!(crate::timeline::split_layer(&mut p, 0, 1.));
    let crate::project::Layer::Template {
        mut content,
        pos,
        start,
        end,
    } = p.render_text_layer(1, 2.).unwrap()
    else {
        panic!()
    };
    assert_eq!((pos, start, end), ([0.6, 0.44], 0., 4.));
    let round = content.demographics.as_mut().unwrap();
    round.style = Style::One;
    assert_eq!(round.groups[0].subline, "Survey responses");
    round.style = Style::Compare;
    assert_eq!(round.groups[0].second, 82.);
    assert_eq!(round.tracks.x.sample(0.5, pos[0]), 0.78);
}

#[test]
fn phone_chat_rows_keep_sides_and_use_fixed_arrivals_after_a_split() {
    use super::phone_chat::{Chat, Message};
    let chat = Chat {
        messages: vec![
            Message {
                mine: false,
                text: "Meeting at the pier?".into(),
            },
            Message {
                mine: true,
                text: "I’ll bring the map. 🗺️".into(),
            },
            Message {
                mine: false,
                text: "See you at nine.".into(),
            },
        ],
        gap: 0.75,
        speed: 1.25,
        island: true,
        ..Default::default()
    };
    assert!(chat.arrival(1) > chat.arrival(0));
    assert!((chat.arrival(2) - chat.arrival(1) - 0.6).abs() < 1e-6);
    let scene = Scene {
        variant: Variant::PhoneChat,
        phone_chat: Some(chat),
        preset_position: Some([0.75, 0.35]),
        ..Default::default()
    };
    let tmp = tempfile::tempdir().unwrap();
    Library::open(tmp.path().into())
        .unwrap()
        .save("Pier chat", &scene)
        .unwrap();
    let loaded = Library::open(tmp.path().into()).unwrap().items.remove(0).1;
    assert_eq!(loaded, scene);
    let mut project = crate::project::Project::default();
    project.insert_layer(0, loaded.layer(), Default::default());
    assert!(crate::timeline::split_layer(&mut project, 0, 0.9));
    let crate::project::Layer::Template {
        content,
        pos,
        start,
        end,
    } = project.render_text_layer(1, 1.45).unwrap()
    else {
        panic!()
    };
    assert_eq!((pos, start, end), ([0.75, 0.35], 0., 4.));
    let chat = content.phone_chat.as_ref().unwrap();
    assert!(!chat.messages[0].mine);
    assert!(chat.messages[1].mine && chat.island);
}

#[test]
fn phone_chat_scroll_keeps_latest_bubble_and_clips_old_messages() {
    use super::phone_chat::{Chat, Message};
    use egui::{Color32, Pos2, Rect, Vec2};
    let ctx = egui::Context::default();
    let chat = Chat {
        contact: "Pinned contact".into(),
        gap: 0.14,
        messages: (0..26)
            .map(|i| Message {
                mine: i % 2 == 1,
                text: format!(
                    "Message {i} from the waterfront at the beginning of the morning walk."
                ),
            })
            .collect(),
        ..Default::default()
    };
    let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(720., 900.));
    let paint = |time| {
        let mut frame = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(rect),
                ..Default::default()
            },
            |ui| {
                ui.painter().rect_filled(rect, 0., Color32::BLACK);
                chat.paint(ui.painter(), rect, [0.5, 0.5], time, 6.);
            },
        );
        frame.textures_delta.clear();
        frame
            .shapes
            .into_iter()
            .filter_map(|s| match s.shape {
                egui::Shape::Text(shape) => Some((shape.galley.job.text.clone(), s.clip_rect)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let first = paint(0.64);
    let last = paint(4.2);
    assert!(first.iter().any(|(s, _)| s.starts_with("Message 0 ")));
    assert!(last.iter().all(|(s, _)| !s.starts_with("Message 0 ")));
    let header = last.iter().find(|(s, _)| s == "Pinned contact").unwrap();
    let latest = last
        .iter()
        .find(|(s, _)| s.starts_with("Message 25 "))
        .unwrap();
    assert!(latest.1.height() > 20. && latest.1.top() > header.1.top() + 50.);
    assert!(!last.iter().any(|(s, _)| s.starts_with("Message 26 ")));
}

#[test]
fn profile_counter_preserves_locale_grouping_suffix_sign_and_authored_final_text() {
    use super::profiles::authored_count;
    for (source, half) in [
        ("143K", "72K"),
        ("1.024", "512"),
        ("12,4K", "6,2K"),
        ("348,9K", "174,5K"),
        ("  36,4 พัน ผู้ติดตาม", "  18,2 พัน ผู้ติดตาม"),
        ("12,400 subscribers", "6,200 subscribers"),
        ("1.234.567", "617.284"),
        ("12.345,60 M", "6.172,80 M"),
        ("12,345.60 M", "6,172.80 M"),
        ("12 480", "6 240"),
        ("+1.040", "+520"),
        ("−14.4M", "−7.2M"),
        ("Private", "Private"),
    ] {
        assert_eq!(authored_count(source, 0.5), half, "{source}");
        assert_eq!(authored_count(source, 1.), source);
    }
}

#[test]
fn social_profiles_save_platform_assets_settings_and_original_clip_clock() {
    use super::profiles::{Platform, Profile};
    let tmp = tempfile::tempdir().unwrap();
    let image = tmp.path().join("profile.png");
    image::RgbaImage::from_pixel(48, 32, image::Rgba([39, 185, 96, 255]))
        .save(&image)
        .unwrap();
    for platform in Platform::ALL {
        let mut profile = Profile::new(platform);
        profile.name = "Harbour routes".into();
        profile.avatar = Some(comments::load_avatar(&image).unwrap());
        if platform == Platform::YouTube {
            profile.cover = Some(super::load_template_photo(&image, 1280).unwrap());
        }
        profile.stats[0].value = "12,4K viewers".into();
        profile.fade = false;
        profile.tracks.x.insert(crate::keyframes::Keyframe {
            time: 0.5,
            value: 0.64,
            ease: crate::project::Ease::Linear,
        });
        let scene = Scene {
            variant: Variant::SocialProfile,
            profile: Some(profile),
            preset_position: Some([0.7, 0.35]),
            ..Default::default()
        };
        let mut library = Library::open(tmp.path().into()).unwrap();
        library.save(platform.label(), &scene).unwrap();
        let loaded = Library::open(tmp.path().into())
            .unwrap()
            .items
            .into_iter()
            .find(|(name, _)| name == platform.label())
            .unwrap()
            .1;
        assert_eq!(loaded, scene);
        assert_eq!(loaded.label(), platform.label());
        let mut p = crate::project::Project::default();
        p.insert_layer(0, loaded.layer(), Default::default());
        assert!(crate::timeline::split_layer(&mut p, 0, 1.1));
        let crate::project::Layer::Template {
            content,
            pos,
            start,
            end,
        } = p.render_text_layer(1, 2.).unwrap()
        else {
            panic!()
        };
        assert_eq!((pos, start, end), ([0.7, 0.35], 0., 4.));
        assert_eq!(
            content.placement_tracks().unwrap().x.sample(0.5, pos[0]),
            0.64
        );
        assert_eq!(content.profile, scene.profile);
    }
}

#[test]
fn logo_intro_embeds_its_image_and_retimes_only_intact_clips() {
    use super::intro::{Backdrop, Intro, Style};
    let tmp = tempfile::tempdir().unwrap();
    let image = tmp.path().join("logo.png");
    image::RgbaImage::from_pixel(640, 280, image::Rgba([222, 132, 32, 180]))
        .save(&image)
        .unwrap();
    let mut intro = Intro {
        style: Style::Prism,
        backdrop: Backdrop::Solid,
        speed: 1.5,
        text_y: 0.11,
        width: 130.,
        ..Default::default()
    };
    intro.logo = Some(super::load_template_photo(&image, 512).unwrap());
    intro.tracks.x.insert(crate::keyframes::Keyframe {
        time: 0.4,
        value: -0.15,
        ease: crate::project::Ease::Linear,
    });
    let scene = Scene {
        variant: Variant::Intro,
        intro: Some(intro),
        preset_position: Some([-0.09, 0.61]),
        ..Default::default()
    };
    Library::open(tmp.path().into())
        .unwrap()
        .save("Harbour logo", &scene)
        .unwrap();
    std::fs::remove_file(image).unwrap();
    let saved = Library::open(tmp.path().into()).unwrap().items.remove(0).1;
    assert!(
        saved == scene,
        "preset must retain the embedded logo and placement keys"
    );
    let mut p = crate::project::Project::default();
    p.insert_layer(0, saved.layer(), Default::default());
    let project_path = tmp.path().join("intro.json");
    crate::project::save(&p, &project_path).unwrap();
    let mut p = crate::project::load(&project_path).unwrap();
    assert!(super::retimes_intact(&p.layers[0], &p.meta(0)));
    let crate::project::Layer::Template {
        content, pos, end, ..
    } = &p.layers[0]
    else {
        panic!()
    };
    assert_eq!((*pos, *end), ([-0.09, 0.61], 5.));
    assert!(
        content.intro == scene.intro,
        "project must retain the embedded logo and placement keys"
    );
    crate::timeline::set_span(&mut p.layers[0], 1., 4.);
    assert!(crate::timeline::split_layer(&mut p, 0, 2.));
    assert!(!super::retimes_intact(&p.layers[1], &p.meta(1)));
    let crate::project::Layer::Template {
        content,
        start,
        end,
        ..
    } = p.render_text_layer(1, 3.2).unwrap()
    else {
        panic!()
    };
    assert_eq!((start, end), (1., 4.));
    assert_eq!(content.intro.as_ref().unwrap().phase(2.2, 3.), 1.);
}

#[test]
fn light_line_intros_round_trip_as_editable_opening_clips() {
    use super::intro::{Backdrop, Intro, Style};
    let names = [
        "Golden orbit",
        "Coral ribbon",
        "One line",
        "Blueprint",
        "Location reveal",
        "River flow",
        "Leaf & home",
        "Golden key",
        "City rise",
        "Heritage arch",
    ];
    assert_eq!(Style::LINES.map(Style::label), names);
    for style in Style::LINES {
        let intro = Intro {
            tagline: "Follow the shoreline".into(),
            backdrop: Backdrop::Gradient,
            accent: [227, 151, 48],
            ..Intro::new(style)
        };
        let clip = Scene {
            variant: Variant::Intro,
            intro: Some(intro.clone()),
            ..Default::default()
        }
        .layer();
        let data = serde_json::to_vec(&clip).unwrap();
        let mut restored = serde_json::from_slice::<crate::project::Layer>(&data).unwrap();
        let crate::project::Layer::Template {
            content,
            start,
            end,
            ..
        } = &mut restored
        else {
            panic!("expected editable opening clip");
        };
        content.clean();
        assert_eq!((*start, *end), (0., 6.5));
        assert_eq!(content.intro.as_ref(), Some(&intro));
        assert!(style.is_line());
        assert_eq!(content.label(), style.label());
    }
}

#[test]
fn motion_catalog_keeps_every_menu_entry() {
    let catalog = super::editor::catalog();
    assert_eq!(
        catalog.len(),
        42,
        "the pre-gallery menu offered 42 built-in entries"
    );
    for variant in [
        Variant::Metric,
        Variant::Newspaper,
        Variant::Rolling,
        Variant::Comments,
        Variant::Subscribe,
        Variant::CompactNotification,
        Variant::PhoneNotification,
        Variant::Search,
        Variant::Follow,
        Variant::Facebook,
        Variant::Website,
        Variant::History,
        Variant::Clippings,
        Variant::NewspaperHighlight,
        Variant::Money,
        Variant::Demographics,
        Variant::PhoneChat,
        Variant::SocialProfile,
    ] {
        assert!(
            catalog.iter().any(|(_, _, scene)| scene.variant == variant),
            "{variant:?} missing"
        );
    }
}

#[test]
fn stretched_cards_draw_wider_but_no_taller() {
    let ctx = egui::Context::default();
    ctx.set_fonts(crate::theme::fonts());
    let frame = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280., 720.));
    let bounds = |s: &Scene| {
        let mut got = None;
        let mut out = ctx.run_ui(
            egui::RawInput { screen_rect: Some(frame), ..Default::default() },
            |ui| got = render::paint(ui.painter(), frame, [0.5, 0.5], 2.5, [0., 5.], s, &mut |_| None).0,
        );
        out.textures_delta.clear();
        got.unwrap_or_else(|| panic!("{:?} drew nothing", s.variant))
    };
    let cards = [
        Scene { variant: Variant::Subscribe, subscribe: Some(Default::default()), ..Default::default() },
        Scene { variant: Variant::Facebook, facebook: Some(Default::default()), ..Default::default() },
        Scene { variant: Variant::Website, website: Some(Default::default()), ..Default::default() },
        Scene { variant: Variant::Search, search: Some(Default::default()), ..Default::default() },
        Scene {
            variant: Variant::CompactNotification,
            notification: Some(notification::Notice::for_variant(Variant::CompactNotification)),
            ..Default::default()
        },
        Scene { variant: Variant::SocialProfile, profile: Some(Default::default()), ..Default::default() },
        Scene { variant: Variant::Demographics, demographics: Some(Default::default()), ..Default::default() },
    ];
    for mut card in cards {
        assert!(card.stretches(), "{:?}", card.variant);
        // small enough that the stretched card still fits the frame
        *card.placement_mut().unwrap().1 = 35.;
        let normal = bounds(&card);
        let mut wide = card.clone();
        wide.placement_mut().unwrap().0.stretch = Some(1.6);
        let wide = bounds(&wide);
        let v = card.variant;
        // fixed-size parts (people, avatars, icons) keep some cards from growing the full 60%
        assert!(wide.width() > normal.width() * 1.2, "{v:?} {normal:?} -> {wide:?}");
        assert!((wide.height() - normal.height()).abs() < 1.5, "{v:?} grew taller: {normal:?} -> {wide:?}");
        assert!((wide.center().x - normal.center().x).abs() < 1.5, "{v:?} moved: {normal:?} -> {wide:?}");
    }
}

#[test]
fn stretch_is_bounded_on_load() {
    let mut frame = Scene { variant: Variant::Search, stretch: Some(1e30), ..Default::default() };
    frame.clean();
    assert_eq!(frame.stretch, Some(MAX_STRETCH));
    frame.stretch = Some(f32::NAN);
    frame.clean();
    assert_eq!(frame.stretch, None);
    let mut card = Scene { variant: Variant::Search, search: Some(Default::default()), ..Default::default() };
    *card.placement_mut().unwrap().1 = 40.;
    card.placement_mut().unwrap().0.stretch = Some(1e30);
    card.clean();
    assert_eq!(card.placement_mut().unwrap().0.stretch, Some(2.5), "a card never grows past the frame");
}
