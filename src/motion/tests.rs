use super::*;

#[test]
fn light_trail_and_all_damage_modes_keep_saved_controls() {
    let motion: Motion = serde_json::from_value(serde_json::json!({
        "entrance":{"effect":"MagicTrail","duration":1.3,"curve":"Linear","trail":"BottomToTop"},
        "exit":{"effect":"DamageAgeing","duration":2.4,"curve":"Linear",
                "damage":{"material":"Wood","origin":"Edges","level":0.82,"seed":12,"crumbs":false}}
    }))
    .unwrap();
    let saved = serde_json::to_value(&motion).unwrap();
    assert_eq!(saved["entrance"]["trail"], "BottomToTop");
    assert_eq!(saved["exit"]["damage"]["material"], "Wood");
    assert_eq!(saved["exit"]["damage"]["seed"], 12);
    assert_eq!(motion, serde_json::from_value(saved).unwrap());
    for (effect, variant) in [
        ("DamageFixed", "DamageFixed"),
        ("DamageRestore", "DamageRestore"),
    ] {
        let cue: Cue = serde_json::from_value(serde_json::json!({"effect":effect})).unwrap();
        assert_eq!(serde_json::to_value(cue).unwrap()["effect"], variant);
    }
}

#[test]
fn scatter_and_shatter_save_independent_cues() {
    let motion: Motion = serde_json::from_value(serde_json::json!({
        "entrance":{"effect":"ParticleScatter","duration":1.2,"curve":"Linear",
                    "scatter":{"spread":0.7,"size":8}},
        "exit":{"effect":"GlassShatter","duration":1,"curve":"Linear",
                "shatter":{"spread":1.4,"count":48,"edges":true}}
    }))
    .unwrap();
    let saved = serde_json::to_value(&motion).unwrap();
    assert_eq!(saved["entrance"]["scatter"]["size"], 8);
    assert_eq!(saved["exit"]["shatter"]["edges"], true);
    assert_eq!(saved["exit"]["shatter"]["count"], 48);
    assert_eq!(motion, serde_json::from_value(saved).unwrap());
    assert_ne!(motion.sample([0., 5.], 0.6), Sample::default());
    assert_eq!(motion.sample([0., 5.], 2.), Sample::default());
    assert_ne!(motion.sample([0., 5.], 4.4), Sample::default());
}

#[test]
fn slide_bend_and_colour_shards_save_independent_cues() {
    let motion: Motion = serde_json::from_value(serde_json::json!({
        "entrance":{"effect":"SlideBend","duration":1,"curve":"Linear",
                    "bend":{"direction":"Up","strength":1.4}},
        "exit":{"effect":"ColourShards","duration":1.1,"curve":"Linear",
                "shards":{"spread":0.8,"count":72}}
    }))
    .unwrap();
    let saved = serde_json::to_value(&motion).unwrap();
    assert_eq!(saved["entrance"]["bend"]["direction"], "Up");
    assert_eq!(saved["exit"]["shards"]["count"], 72);
    assert_eq!(motion, serde_json::from_value(saved).unwrap());
    assert_ne!(motion.sample([0., 5.], 0.6), Sample::default());
    assert_eq!(motion.sample([0., 5.], 2.), Sample::default());
    assert_ne!(motion.sample([0., 5.], 4.4), Sample::default());
}

#[test]
fn light_rays_and_page_turn_keep_separate_saved_controls() {
    let motion: Motion = serde_json::from_value(serde_json::json!({
        "entrance":{"effect":"LightRays","duration":1.2,"curve":"Linear",
                    "rays":{"brightness":1.4,"length":0.72,"spread":"Directional","direction":55}},
        "exit":{"effect":"PageTurn","duration":1.4,"curve":"Linear",
                "page":{"origin":"BottomLeft","curve":0.22,"angle":15,"shading":0.8,"back":"Gold"}}
    }))
    .unwrap();
    let saved = serde_json::to_value(&motion).unwrap();
    assert_eq!(saved["entrance"]["rays"]["direction"], 55);
    assert_eq!(saved["exit"]["page"]["back"], "Gold");
    assert_eq!(motion, serde_json::from_value(saved).unwrap());
    assert_ne!(motion.sample([0., 5.], 0.6), Sample::default());
    assert_eq!(motion.sample([0., 5.], 2.), Sample::default());
    assert_ne!(motion.sample([0., 5.], 4.4), Sample::default());
}

#[test]
fn film_burn_and_wave_warp_save_independent_cues() {
    let motion: Motion = serde_json::from_value(serde_json::json!({
        "entrance": {"effect":"FilmBurn", "duration":1.4, "curve":"Linear",
                     "burn":{"origin":"Corner","raggedness":0.75,"width":0.14,"brightness":1.5,"flame":"Violet"}},
        "exit": {"effect":"WaveWarp", "duration":1.2, "curve":"Linear",
                 "wave":{"axis":"Vertical","amplitude":0.19,"wavelength":0.39,
                         "speed":1.25,"layers":3,"pin":"Trailing"}}
    })).unwrap();
    let saved = serde_json::to_value(&motion).unwrap();
    assert_eq!(saved["entrance"]["burn"]["origin"], "Corner");
    assert_eq!(saved["entrance"]["burn"]["flame"], "Violet");
    assert_eq!(saved["exit"]["wave"]["pin"], "Trailing");
    assert_eq!(saved["exit"]["wave"]["layers"], 3);
    assert_eq!(motion, serde_json::from_value(saved).unwrap());
    assert_ne!(motion.sample([0., 5.], 0.75), Sample::default());
    assert_eq!(motion.sample([0., 5.], 2.), Sample::default());
    assert_ne!(motion.sample([0., 5.], 4.4), Sample::default());
}

#[test]
fn dimension_and_snap_keep_distinct_saved_settings() {
    let motion: Motion = serde_json::from_value(serde_json::json!({
        "entrance":{"effect":"Dimension", "duration":1.6, "curve":"Linear",
                    "dimension":{"width":"12.5 m","height":"高さ 4 m","color":"Gold","label_size":1.3,"corners":false}},
        "exit":{"effect":"MagneticSnap", "duration":1.3,"curve":"Linear",
                "snap":{"offset":1.2,"jitter":0.6,"max_parts":12}}
    })).unwrap();
    let entrance = motion.entrance.as_ref().unwrap();
    assert_eq!(entrance.dimension.width, "12.5 m");
    assert_eq!(entrance.dimension.height, "高さ 4 m");
    assert_eq!(entrance.dimension.color, dimension::MeasureColor::Gold);
    assert!(!entrance.dimension.corners);
    let exit = motion.exit.as_ref().unwrap();
    assert_eq!(
        exit.snap,
        snap::Settings {
            offset: 1.2,
            jitter: 0.6,
            max_parts: 12,
        }
    );
    assert_eq!(
        motion,
        serde_json::from_value(serde_json::to_value(&motion).unwrap()).unwrap()
    );
    assert!(motion.sample([0., 5.], 0.17).alpha < 0.01);
    assert_eq!(motion.sample([0., 5.], 2.), Sample::default());
    assert_ne!(motion.sample([0., 5.], 4.2), Sample::default());
    assert_eq!(motion.sample([0., 5.], 5.).alpha, 0.);
}

#[test]
fn zipper_and_material_sweep_round_trip_with_independent_cues() {
    let motion: Motion = serde_json::from_value(serde_json::json!({
        "entrance":{"effect":"Zipper", "duration":1.3, "curve":"Linear",
                    "zipper":{"direction":"Up","tooth":1.3,"spread":1.7,"hardware":false,"color":"Copper"}},
        "exit":{"effect":"MaterialSweep", "duration":1.4,"curve":"Linear",
                "sweep":{"direction":"DiagonalDown","material":"Gold","width":0.32,"sketch":"Graphite"}}
    })).unwrap();
    assert_eq!(
        motion,
        serde_json::from_value(serde_json::to_value(&motion).unwrap()).unwrap()
    );
    assert_eq!(motion.sample([0., 4.], 0.).alpha, 0.);
    assert_ne!(motion.sample([0., 4.], 0.55), Sample::default());
    assert_eq!(motion.sample([0., 4.], 2.), Sample::default());
    assert_ne!(motion.sample([0., 4.], 3.15), Sample::default());
    assert_eq!(motion.sample([0., 4.], 4.).alpha, 0.);
}

#[test]
fn weave_and_lens_pass_round_trip_independent_cue_settings() {
    let settings: Motion = serde_json::from_value(serde_json::json!({
        "entrance": {"effect":"Weave", "duration":1.2, "curve":"Linear",
                     "weave":{"threads":11, "travel":1.5}},
        "exit": {"effect":"LensPass", "duration":1.5, "curve":"Linear",
                 "lens_pass":{"direction":"Up", "magnification":2.1, "size":0.6, "bob":0.2, "rim":false}}
    })).unwrap();
    assert_eq!(
        settings,
        serde_json::from_value(serde_json::to_value(&settings).unwrap()).unwrap()
    );
    assert_eq!(settings.sample([0., 4.], 0.).alpha, 0.);
    assert_ne!(settings.sample([0., 4.], 0.55), Sample::default());
    assert_eq!(settings.sample([0., 4.], 2.), Sample::default());
    assert_ne!(settings.sample([0., 4.], 3.3), Sample::default());
    assert_eq!(settings.sample([0., 4.], 4.).alpha, 0.);
}

#[test]
fn popup_and_twist_presets_save_their_own_settings() {
    let motion: Motion = serde_json::from_value(serde_json::json!({
        "entrance": {"effect":"PopupPaper","duration":1.4,"curve":"Linear",
                     "paper":{"folds":4,"depth":1.3,"shadow":0.7,"creases":false}},
        "exit": {"effect":"Twist","duration":1.3,"curve":"Linear",
                 "twist":{"axis":"Vertical","reverse":true,"turns":2.2,"shrink":0.3,"darkness":0.85}}
    })).unwrap();
    assert_eq!(
        motion,
        serde_json::from_value(serde_json::to_value(&motion).unwrap()).unwrap()
    );
    assert_eq!(motion.sample([0., 4.], 0.).alpha, 0.);
    assert_ne!(motion.sample([0., 4.], 0.7), Sample::default());
    assert_eq!(motion.sample([0., 4.], 2.), Sample::default());
    assert_ne!(motion.sample([0., 4.], 3.3), Sample::default());
    assert_eq!(motion.sample([0., 4.], 4.).alpha, 0.);
}

#[test]
fn optical_and_ribbon_presets_keep_independent_saved_cues() {
    let motion: Motion = serde_json::from_value(serde_json::json!({
        "entrance": {"effect":"Polarized", "duration":1.6, "curve":"Linear",
                     "polarized":{"rotation":2.2,"sheen":0.4,"rainbow":1.6,"glass":false}},
        "exit": {"effect":"Ribbon", "duration":1.3, "curve":"Linear",
                 "ribbon":{"axis":"Vertical","reverse":true,"waves":2.3,"curve":0.88,
                           "distance":1.4,"sheen":0.2}}
    }))
    .unwrap();
    assert_eq!(
        motion,
        serde_json::from_value(serde_json::to_value(&motion).unwrap()).unwrap()
    );
    assert_eq!(motion.sample([0., 5.], 0.).alpha, 0.);
    assert_ne!(motion.sample([0., 5.], 0.75), Sample::default());
    assert_eq!(motion.sample([0., 5.], 2.), Sample::default());
    assert_ne!(motion.sample([0., 5.], 4.4), Sample::default());
    assert_eq!(motion.sample([0., 5.], 5.).alpha, 0.);
}

#[test]
fn ribbon_sections_share_edges_and_keep_inverse_picking_coordinates() {
    let r = Rect::from_min_size(egui::pos2(15., 20.), egui::vec2(148., 71.));
    for axis in [press::LensAxis::Horizontal, press::LensAxis::Vertical] {
        for reverse in [false, true] {
            let ribbon = sections::Ribbon {
                axis,
                reverse,
                ..Default::default()
            };
            let panels = ribbon.panels(r, 0.45);
            for panel in &panels {
                let point = panel.source.center();
                assert!(panel.unproject(panel.project(point)).distance(point) < 0.001);
            }
            for pair in panels.windows(2) {
                let edge = pair[0].source.intersect(pair[1].source);
                for point in [edge.min, edge.max] {
                    assert!(pair[0].project(point).distance(pair[1].project(point)) < 0.001);
                }
            }
        }
    }
    let mut cue = Cue::default();
    cue.select(Effect::Polarized);
    assert_eq!((cue.duration, cue.curve), (1.6, Curve::Linear));
    cue.select(Effect::Ribbon);
    assert_eq!((cue.duration, cue.curve), (1.3, Curve::Linear));
    cue.duration = 2.8;
    cue.select(Effect::Polarized);
    assert_eq!(cue.duration, 2.8);
}

#[test]
fn entrance_and_exit_keep_their_clock_across_cuts() {
    let mut p = crate::project::Project {
        duration: 6.,
        ..Default::default()
    };
    let mut layer = Layer::new_title("Motion".into(), [0.5, 0.5], 0.);
    crate::timeline::set_span(&mut layer, 1., 5.);
    p.insert_layer(0, layer, Default::default());
    let settings = Motion {
        entrance: Some(Cue {
            effect: Effect::Wipe,
            duration: 2.,
            curve: Curve::Linear,
            offset: None,
            ..Default::default()
        }),
        exit: Some(Cue {
            effect: Effect::Zoom,
            duration: 1.,
            curve: Curve::Linear,
            offset: None,
            ..Default::default()
        }),
    };
    p.meta_mut(0).motion = settings;
    let sample = |p: &crate::project::Project, i: usize, t: f32| {
        let meta = &p.meta[i];
        let (s, e) = crate::timeline::span(&p.layers[i], p.duration);
        meta.motion.sample(meta.animation_span.unwrap_or([s, e]), t)
    };
    assert_eq!(sample(&p, 0, 2.).wipe, 0.5);
    let exiting = sample(&p, 0, 4.5);
    assert!(exiting.scale < 1. && exiting.scale > 0.);
    assert!(crate::timeline::split_layer(&mut p, 0, 2.));
    assert_eq!(sample(&p, 1, 2.5).wipe, 0.75);
    assert!(crate::timeline::trim_before(&mut p, 2.));
    assert_eq!(sample(&p, 0, 0.5).wipe, 0.75);
    assert_eq!(sample(&p, 0, 2.5), exiting);
}

#[test]
fn playhead_cues_use_relative_offsets_and_clamp_to_the_available_span() {
    let motion = Motion {
        entrance: Some(Cue {
            effect: Effect::Fade,
            offset: Some(2.),
            duration: 1.,
            curve: Curve::Linear,
            ..Default::default()
        }),
        ..Default::default()
    };
    for (time, expected) in [(1., 0.), (3., 0.), (3.5, 0.5), (4., 1.)] {
        assert_eq!(motion.sample([1., 5.], time).alpha, expected);
    }
    let fallback: crate::project::LayerMeta = serde_json::from_str("{}").unwrap();
    assert!(fallback.motion.is_empty());
    assert!(
        serde_json::to_value(fallback)
            .unwrap()
            .get("motion")
            .is_none()
    );
}

#[test]
fn repeated_cues_restart_inside_their_window_and_end_on_the_final_state() {
    let cue = Cue {
        effect: Effect::Fade,
        curve: Curve::Linear,
        duration: 1.,
        cycles: 2,
        ..Default::default()
    };
    let m = Motion {
        entrance: Some(cue.clone()),
        exit: Some(cue),
    };
    for (t, a) in [
        (0.5, 0.5),
        (1., 0.),
        (1.5, 0.5),
        (2., 1.),
        (3.5, 1.),
        (4.25, 0.75),
        (5., 1.),
        (6., 0.),
    ] {
        assert!((m.sample([0., 6.], t).alpha - a).abs() < 0.001, "{t}");
    }
    assert_eq!(m.sample([0., 1.], 0.5).alpha, 1.);
    let legacy: Cue = serde_json::from_str(r#"{"effect":"Wipe"}"#).unwrap();
    assert_eq!(legacy.cycles, 1);
}

#[test]
fn local_favorites_survive_reopening_and_edits_in_another_window() {
    let root = std::env::temp_dir().join(format!(
        "omv-motion-favorites-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let mut a = Favorites::open(root.clone());
    let mut b = Favorites::open(root.clone());
    a.set(Effect::Zoom, true).unwrap();
    b.set(Effect::Wipe, true).unwrap();
    let mut loaded = Favorites::open(root.clone());
    assert!(loaded.contains(Effect::Zoom) && loaded.contains(Effect::Wipe));
    loaded.set(Effect::Zoom, false).unwrap();
    assert!(!Favorites::open(root.clone()).contains(Effect::Zoom));
    assert!(Favorites::open(root.clone()).contains(Effect::Wipe));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn applying_presets_after_a_cut_starts_at_the_selected_edges() {
    let mut cue = Cue {
        duration: 2.,
        curve: Curve::Linear,
        ..Default::default()
    };
    let clock = [-1., 7.];
    cue.at_edge(clock, (2., 5.));
    let mut m = Motion {
        entrance: Some(cue.clone()),
        ..Default::default()
    };
    assert_eq!(m.sample(clock, 3.).alpha, 0.5);
    cue.duration = 1.;
    cue.at_edge(clock, (2., 5.));
    m.exit = Some(cue);
    assert_eq!(m.sample(clock, 4.5).alpha, 0.5);
    m.exit.as_mut().unwrap().duration = 0.5;
    assert_eq!(m.sample(clock, 4.75).alpha, 0.5);
}

#[test]
fn combined_transform_and_mask_move_inner_clips_and_the_pick_anchor() {
    let ctx = egui::Context::default();
    let screen = Rect::from_min_max(egui::pos2(0., 0.), egui::pos2(800., 600.));
    let frame = Rect::from_min_size(egui::pos2(110., 75.), egui::vec2(400., 240.));
    let bounds = Rect::from_min_size(frame.min + egui::vec2(120., 80.), egui::vec2(160., 40.));
    let sample = Sample {
        displacement: egui::vec2(-0.1, 0.),
        wipe: 0.5,
        ..Default::default()
    };
    let input = egui::RawInput {
        screen_rect: Some(screen),
        ..Default::default()
    };
    let mut output = ctx.run_pass(input, |ctx| {
        let p = ctx
            .layer_painter(egui::LayerId::background())
            .with_clip_rect(frame);
        let hit = sample.paint(&p, frame, Some(bounds.left_center()), None, |p| {
            p.rect_filled(bounds, 0., egui::Color32::RED);
            p.with_clip_rect(bounds.shrink(8.))
                .rect_filled(bounds, 0., egui::Color32::GREEN);
            Some(bounds)
        });
        let expected = Rect::from_min_size(bounds.min - egui::vec2(40., 0.), egui::vec2(80., 40.));
        assert_eq!(hit.bounds, Some(expected));
        assert_eq!(hit.anchor, Some(expected.left_center()));
    });
    output.textures_delta.clear();
    let inner = output
        .shapes
        .iter()
        .find(|cs| matches!(&cs.shape,egui::Shape::Rect(r) if r.fill==egui::Color32::GREEN))
        .unwrap();
    assert_eq!(inner.clip_rect.left(), bounds.left() + 8. - 40.);
    assert_eq!(inner.clip_rect.right(), bounds.center().x - 40.);
    assert_eq!(inner.clip_rect.top(), bounds.top() + 8.);
}

#[test]
fn extending_a_trimmed_layer_keeps_a_playhead_cue_at_its_scene_time() {
    let mut meta = crate::project::LayerMeta::default();
    let mut cue = Cue {
        duration: 2.,
        curve: Curve::Linear,
        ..Default::default()
    };
    cue.at_edge([2., 10.], (3., 8.));
    cue.offset = Some(2.);
    meta.motion.entrance = Some(cue);
    meta.animation_span = Some([2., 10.]);
    let before = meta.motion.sample([2., 10.], 5.);
    meta.resize_animation_span([3., 8.], [0., 12.]);
    assert_eq!(meta.motion.sample(meta.animation_span.unwrap(), 5.), before);
    assert_eq!(meta.motion.entrance.unwrap().window, [3., 4.]);
}

#[test]
fn impact_contact_and_sound_repeat_at_the_same_sample_after_cuts() {
    use crate::motion::sound::{Schedule, Sound};
    let mut p = crate::project::Project {
        duration: 3.,
        ..Default::default()
    };
    let mut layer = Layer::new_title("Impact".into(), [0.5, 0.5], 0.);
    crate::timeline::set_span(&mut layer, 0., 3.);
    p.insert_layer(0, layer, Default::default());
    let m = Motion {
        entrance: Some(Cue {
            effect: Effect::Impact,
            duration: 1.,
            cycles: 2,
            sound: Some(Sound::Auto),
            ..Default::default()
        }),
        ..Default::default()
    };
    p.meta_mut(0).motion = m.clone();
    assert!(m.sample([0., 3.], 0.5).displacement.y < 0.);
    assert!(m.sample([0., 3.], 0.6).displacement.y.abs() < 0.0001);
    let original = Schedule::from_project(&p);
    let samples = |s: &Schedule, t: f32, n: usize| {
        s.stream(t)
            .chain(std::iter::repeat(0.))
            .take(n)
            .collect::<Vec<_>>()
    };
    let first = samples(&original, 0.55, 48000);
    assert!(first[..4800].iter().all(|&x| x == 0.));
    assert!(first[4800..9600].iter().any(|x| x.abs() > 0.05));
    assert!(first == samples(&original, 1.55, 48000));
    assert!(crate::timeline::split_layer(&mut p, 0, 0.65));
    assert!(samples(&Schedule::from_project(&p), 0.55, 48000) == first);
    assert!(crate::timeline::trim_before(&mut p, 0.65625));
    assert_eq!(
        samples(&original, 0.6875, 16000),
        samples(&Schedule::from_project(&p), 0.03125, 16000)
    );
    p.meta_mut(0).hidden = true;
    assert!(Schedule::from_project(&p).is_empty());
}

#[test]
fn cue_mix_obeys_volume_visibility_and_the_selected_sound_and_material() {
    use super::{
        impact::Ground,
        sound::{Schedule, Sound},
    };
    let mut p = crate::project::Project::default();
    let layer = Layer::new_title("Sound".into(), [0.5, 0.5], 0.);
    p.insert_layer(0, layer.clone(), Default::default());
    let mut cue = Cue {
        effect: Effect::Impact,
        sound: Some(Sound::Auto),
        duration: 1.,
        offset: Some(1.),
        volume: 1.,
        ..Default::default()
    };
    let render = |p: &crate::project::Project, t| {
        Schedule::from_project(p)
            .stream(t)
            .take(4608)
            .collect::<Vec<_>>()
    };
    let mut samples = vec![];
    for g in [Ground::Concrete, Ground::Wood, Ground::Soil, Ground::Metal] {
        cue.impact.ground = g;
        p.meta_mut(0).motion.exit = Some(cue.clone());
        let sound = render(&p, 1.6);
        assert!(sound.iter().any(|v| v.abs() > 0.1) && !samples.contains(&sound));
        samples.push(sound);
    }
    let one = render(&p, 1.6);
    let meta = p.meta(0);
    p.insert_layer(1, layer, meta);
    assert!(
        render(&p, 1.6)
            .iter()
            .zip(&one)
            .all(|(a, b)| (*a - 2. * b).abs() < 0.00001)
    );
    p.meta_mut(0).hidden = true;
    p.meta_mut(1).motion.exit.as_mut().unwrap().volume = 0.25;
    assert!(
        render(&p, 1.6)
            .iter()
            .zip(&one)
            .all(|(a, b)| (*a - b * 0.25).abs() < 0.00001)
    );
    samples.clear();
    for selected in [Sound::Whoosh, Sound::Tap, Sound::Thud] {
        let cue = p.meta_mut(1).motion.exit.as_mut().unwrap();
        cue.effect = Effect::Zoom;
        cue.sound = Some(selected);
        cue.volume = 1.;
        let bins = render(&p, 1.);
        assert!(!samples.contains(&bins) && bins.iter().any(|v| v.abs() > 0.01));
        samples.push(bins);
    }
    p.meta_mut(1).motion.exit.as_mut().unwrap().sound = None;
    assert!(Schedule::from_project(&p).is_empty());
}

#[test]
fn export_stem_matches_preview_samples_and_cancellation_removes_the_file() {
    use super::sound::{Schedule, Sound};
    let mut p = crate::project::Project::default();
    p.insert_layer(
        0,
        Layer::new_title("Sound".into(), [0.5, 0.5], 0.),
        Default::default(),
    );
    p.meta_mut(0).motion.entrance = Some(Cue {
        sound: Some(Sound::Tap),
        offset: Some(1.25),
        ..Default::default()
    });
    let s = Schedule::from_project(&p);
    let stopped = std::sync::atomic::AtomicBool::new(true);
    assert!(
        s.export_stem(&stopped)
            .err()
            .unwrap()
            .is::<crate::export::Cancelled>()
    );
    let (temp, clip) = s
        .export_stem(&std::sync::atomic::AtomicBool::new(false))
        .unwrap()
        .unwrap();
    assert_eq!(&clip.path, temp.as_ref() as &std::path::Path);
    let wav = std::fs::read(&clip.path).unwrap();
    assert_eq!(&wav[..4], b"RIFF");
    let pcm: Vec<_> = wav[44..]
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes(*b))
        .collect();
    assert!(pcm == s.stream(0.).collect::<Vec<_>>());
    drop(temp);
    assert!(!clip.path.exists());
}

#[test]
fn impact_styles_follow_the_other_cues_transform_and_keep_one_contact_time() {
    use super::impact::Style;
    let impact = Cue {
        effect: Effect::Impact,
        duration: 1.,
        curve: Curve::Linear,
        ..Default::default()
    };
    let exit = Cue {
        effect: Effect::SlideLeft,
        duration: 1.,
        offset: Some(0.),
        curve: Curve::Linear,
        ..Default::default()
    };
    for style in [
        Style::Dust,
        Style::Shockwave,
        Style::Rubble,
        Style::Cracks,
        Style::Break,
    ] {
        let mut cue = impact.clone();
        cue.impact.style = style;
        let m = Motion {
            entrance: Some(cue),
            exit: Some(exit.clone()),
        };
        let contact = m.sample([0., 2.], 0.6);
        assert!(contact.displacement.y.abs() < 0.0001 && contact.bursts[0].is_some());
        let later = m.sample([0., 2.], 0.7);
        assert!(later.displacement.x < -0.69 && later.displacement.y < -0.01);
        assert!(
            (later.ground_displacement().x + 0.7).abs() < 0.001
                && later.ground_displacement().y.abs() < 0.0001
        );
    }
}

#[test]
fn ink_and_saber_masks_have_stable_edges_and_distinct_clock_modes() {
    use super::reveal::{Field, Pattern, SaberMode};
    let bounds = Rect::from_min_size(egui::pos2(50., 75.), egui::vec2(160., 80.));
    let ink = Cue {
        effect: Effect::Ink,
        curve: Curve::Linear,
        duration: 1.,
        ..Default::default()
    };
    let field = Field::new(Pattern::Ink(ink.ink, 0.44), bounds);
    assert!(field.coverage(bounds.center()) > 0.99);
    assert!(field.coverage(bounds.left_top()) < 0.01);
    let probe = |m: &Motion, t| m.sample([0., 2.], t);
    let mut saber = Cue {
        effect: Effect::Saber,
        curve: Curve::Linear,
        duration: 1.,
        ..Default::default()
    };
    saber.saber.mode = SaberMode::Retract;
    let m = Motion {
        entrance: Some(saber.clone()),
        exit: None,
    };
    assert_eq!(probe(&m, 0.), Sample::default());
    assert_eq!(probe(&m, 1.5).alpha, 0.);
    saber.saber.mode = SaberMode::Loop;
    saber.cycles = 2;
    let looping = Motion {
        entrance: Some(saber),
        exit: None,
    };
    assert_eq!(probe(&looping, 0.25), probe(&looping, 1.25));
    assert_eq!(probe(&looping, 2.), Sample::default());
}

#[test]
fn reveal_settings_keep_old_cues_compact_and_invalid_values_bounded() {
    let cue: Cue = serde_json::from_str(r#"{"effect":"Wipe"}"#).unwrap();
    let stored = serde_json::to_value(&cue).unwrap();
    assert!(
        ["ink", "saber", "registration", "lens", "domino", "gate"]
            .iter()
            .all(|key| stored.get(*key).is_none())
    );
    let mut motion = Motion {
        entrance: Some(cue),
        exit: None,
    };
    let c = motion.entrance.as_mut().unwrap();
    c.ink.origin = [-1., f32::INFINITY];
    c.ink.irregularity = f32::NAN;
    c.saber.width = 5.;
    c.saber.angle = -360.;
    c.registration.spread = f32::NAN;
    c.registration.angle = 420.;
    c.lens.stretch = -2.;
    c.lens.squeeze = f32::INFINITY;
    c.domino.count = 0;
    c.domino.stagger = 1.;
    c.domino.depth = f32::NAN;
    c.gate.rim = -2.;
    motion.normalize();
    let c = motion.entrance.unwrap();
    assert_eq!(c.ink.origin, [0., 0.5]);
    assert_eq!(c.ink.irregularity, 0.7);
    assert_eq!(c.saber.width, 0.30);
    assert_eq!(c.saber.angle, -180.);
    assert_eq!((c.registration.spread, c.registration.angle), (0.65, 180.));
    assert_eq!((c.lens.stretch, c.lens.squeeze), (0., 0.6));
    assert_eq!(
        (c.domino.count, c.domino.stagger, c.domino.depth, c.gate.rim),
        (2, 0.95, 0.55, 0.)
    );
}

#[test]
fn press_and_lens_cues_settle_and_reverse_on_the_original_clock() {
    use super::press::{LensAxis, ink_coverage};
    let cue = |effect| Cue {
        effect,
        curve: Curve::Linear,
        duration: 1.,
        ..Default::default()
    };
    let enter = |c: &Cue| Motion {
        entrance: Some(c.clone()),
        exit: None,
    };
    let exit = |c: &Cue| Motion {
        entrance: None,
        exit: Some(c.clone()),
    };
    let clock = [0., 2.];
    let press = cue(Effect::Registration);
    let mid = enter(&press).sample(clock, 0.5);
    assert!(mid.press.is_some());
    assert_eq!(mid, exit(&press).sample(clock, 1.5));
    assert_eq!(enter(&press).sample(clock, 1.), Sample::default());
    let mut lens = cue(Effect::Anamorphic);
    let horizontal = enter(&lens).sample(clock, 0.4);
    assert!(horizontal.lens.x > 1. && horizontal.lens.y < 0.4);
    lens.lens.axis = LensAxis::Vertical;
    let vertical = enter(&lens).sample(clock, 0.4);
    assert_eq!(horizontal.lens.x, vertical.lens.y);
    assert_eq!(horizontal.lens.y, vertical.lens.x);
    assert_eq!(enter(&lens).sample(clock, 1.), Sample::default());
    assert_eq!(exit(&lens).sample(clock, 2.).alpha, 0.);
    assert_eq!(ink_coverage([0, 255, 255]), [255, 0, 0, 0]);
    assert_eq!(ink_coverage([255, 0, 255]), [0, 255, 0, 0]);
    assert_eq!(ink_coverage([255, 255, 0]), [0, 0, 255, 0]);
    assert_eq!(ink_coverage([0; 3]), [0, 0, 0, 255]);
    assert_eq!(ink_coverage([255; 3]), [0; 4]);
}

#[test]
fn registration_picking_excludes_gaps_and_lens_moves_the_nested_clip() {
    let ctx = egui::Context::default();
    let viewport = Rect::from_min_size(Pos2::ZERO, Vec2::splat(240.));
    let rect = Rect::from_center_size(viewport.center(), Vec2::splat(20.));
    let mut cue = Cue {
        effect: Effect::Registration,
        curve: Curve::Linear,
        duration: 1.,
        ..Default::default()
    };
    cue.registration.spread = 2.;
    cue.registration.angle = 0.;
    let sample = |c: &Cue, t| {
        Motion {
            entrance: Some(c.clone()),
            exit: None,
        }
        .sample([0., 1.], t)
    };
    let input = || egui::RawInput {
        screen_rect: Some(viewport),
        ..Default::default()
    };
    let mut out = ctx.run_pass(input(), |ctx| {
        let p = ctx
            .layer_painter(egui::LayerId::background())
            .with_clip_rect(viewport);
        let hit = sample(&cue, 0.1).paint(&p, viewport, None, None, |p| {
            p.rect_filled(rect, 0., egui::Color32::WHITE);
            Some(rect)
        });
        let picked = |q| {
            hit.bounds.is_some_and(|r| r.contains(q)) && hit.masks.iter().all(|m| m.contains(q))
        };
        for q in [
            rect.center(),
            rect.center() + Vec2::X * 36.,
            rect.center() - Vec2::Y * 36.,
        ] {
            assert!(picked(q));
        }
        assert!(!picked(rect.center() + egui::vec2(22., 22.)));
    });
    out.textures_delta.clear();
    cue.effect = Effect::Anamorphic;
    let nested = rect.shrink(5.);
    let sample = sample(&cue, 0.5);
    let position = |p: Pos2| rect.center() + (p - rect.center()) * sample.lens;
    let mut out = ctx.run_pass(input(), |ctx| {
        let p = ctx
            .layer_painter(egui::LayerId::background())
            .with_clip_rect(viewport);
        let hit = sample.paint(&p, viewport, Some(rect.left_top()), None, |p| {
            p.with_clip_rect(nested)
                .rect_filled(rect, 0., egui::Color32::WHITE);
            Some(rect)
        });
        assert_eq!(hit.anchor, Some(position(rect.left_top())));
    });
    assert!(
        out.shapes
            .iter()
            .any(|s| matches!(s.shape, egui::Shape::Mesh(_))
                && s.clip_rect == Rect::from_min_max(position(nested.min), position(nested.max)))
    );
    out.textures_delta.clear();
}

#[test]
fn domino_and_gate_reverse_without_changing_the_clock_or_endpoints() {
    use super::sections::{Direction, Domino};
    let rect = Rect::from_min_size(egui::pos2(50., 60.), egui::vec2(160., 80.));
    let settings = Domino {
        count: 4,
        stagger: 0.75,
        ..Default::default()
    };
    let panels = settings.panels(rect, 0.5);
    assert_eq!(panels.len(), 2);
    let fixed = rect.min + egui::vec2(10., 13.);
    assert_eq!(panels[0].project(fixed), fixed);
    let partial = settings.panels(rect, 0.375);
    let sample = rect.min + egui::vec2(65., 41.);
    let projected = partial[1].project(sample);
    assert!(projected.x < sample.x && projected.y < sample.y);
    assert!(partial[1].unproject(projected).distance(sample) < 0.001);
    let reverse = Domino {
        direction: Direction::Left,
        ..settings
    }
    .panels(rect, 0.375);
    assert!(reverse[0].source.contains(rect.right_center()));
    for effect in [Effect::Domino, Effect::Gate] {
        let cue = Cue {
            effect,
            duration: 1.,
            curve: Curve::Linear,
            ..Default::default()
        };
        let enter = Motion {
            entrance: Some(cue.clone()),
            exit: None,
        };
        let exit = Motion {
            entrance: None,
            exit: Some(cue),
        };
        let entering = enter.sample([0., 2.], 0.25);
        let leaving = exit.sample([0., 2.], 1.75);
        assert_eq!(entering.folds[0], leaving.folds[1]);
        assert_eq!(entering.patterns[0], leaving.patterns[1]);
        assert_eq!(enter.sample([0., 2.], 1.), Sample::default());
        assert_eq!(exit.sample([0., 2.], 2.).alpha, 0.);
    }
}

#[test]
fn gate_and_domino_overlap_picks_the_same_source_point_as_the_folded_picture() {
    use super::sections::{Aperture, Domino};
    let ctx = egui::Context::default();
    let v = Rect::from_min_size(Pos2::ZERO, egui::vec2(280., 160.));
    let r = Rect::from_min_size(egui::pos2(30., 30.), egui::vec2(160., 80.));
    let mut entrance = Cue {
        effect: Effect::Domino,
        curve: Curve::Linear,
        duration: 1.,
        offset: Some(0.),
        ..Default::default()
    };
    entrance.domino = Domino {
        count: 4,
        stagger: 0.75,
        ..Default::default()
    };
    let mut exit = Cue {
        effect: Effect::Gate,
        ..entrance.clone()
    };
    exit.gate.aperture = Aperture::Diamond;
    exit.gate.rim = 0.;
    let t = 0.375;
    let motion = Motion {
        entrance: Some(entrance.clone()),
        exit: Some(exit.clone()),
    }
    .sample([0., 2.], t);
    let panels = entrance.domino.panels(r, t);
    let field = reveal::Field::new(reveal::Pattern::Gate(exit.gate, 1. - t), r);
    let mut out = ctx.run_pass(
        egui::RawInput {
            screen_rect: Some(v),
            ..Default::default()
        },
        |ctx| {
            let p = ctx
                .layer_painter(egui::LayerId::background())
                .with_clip_rect(v);
            let hit = motion.paint(&p, v, None, None, |p| {
                p.rect_filled(r, 0., egui::Color32::WHITE);
                Some(r)
            });
            assert!(!hit.failed);
            let mut inside = 0;
            let mut outside = 0;
            for panel in &panels {
                for y in (1..79).step_by(4) {
                    for x in (1..39).step_by(3) {
                        let source = panel.source.min + egui::vec2(x as f32, y as f32);
                        let output = panel.project(source);
                        let covered = field.coverage(source) > 0.;
                        let picked = hit.bounds.is_some_and(|b| b.contains(output))
                            && hit.masks.iter().all(|m| m.contains(output));
                        assert_eq!(picked, covered, "source {source:?} output {output:?}");
                        if covered {
                            inside += 1;
                        } else {
                            outside += 1;
                        }
                    }
                }
            }
            assert!(inside > 100 && outside > 5);
        },
    );
    out.textures_delta.clear();
}

#[test]
fn gate_apertures_and_domino_axes_respond_in_portrait_and_landscape() {
    use super::sections::{Aperture, Direction, Domino, Gate};
    let (oval, diamond, box_shape) = (Aperture::Oval, Aperture::Diamond, Aperture::Box);
    for size in [egui::vec2(480., 270.), egui::vec2(270., 480.)] {
        let b = Rect::from_min_size(egui::pos2(30., 40.), size);
        for (direction, _) in Direction::ALL {
            let dir = direction.vector();
            let center = b.center() - dir * size * 0.25;
            let axis_hit = |aperture, away| {
                let gate = Gate {
                    aperture,
                    direction,
                    rim: 0.,
                    ..Default::default()
                };
                let field = reveal::Field::new(reveal::Pattern::Gate(gate, 0.5), b);
                field.coverage(center + dir * size * away) > 0.
            };
            assert!(axis_hit(box_shape, 0.24) && !axis_hit(box_shape, 0.30));
            assert!(axis_hit(oval, 0.30) && !axis_hit(oval, 0.40));
            assert!(axis_hit(diamond, 0.40) && !axis_hit(diamond, 0.51));
            let domino = Domino {
                direction,
                count: 4,
                stagger: 0.75,
                ..Default::default()
            };
            let panels = domino.panels(b, 0.375);
            assert_eq!(panels.len(), 2);
            let first = b.center() - dir * size * 0.375;
            assert!(panels[0].source.contains(first));
            let p = b.center() - dir * size * 0.125;
            assert!(panels[1].source.contains(p));
            let q = panels[1].project(p);
            assert!((q - p).dot(dir) < 0. && (q - p).dot(dir.rot90()) > 0.);
            assert!(panels[1].unproject(q).distance(p) < 0.001);
        }
    }
}

#[test]
fn film_burn_front_reveals_and_consumes_from_the_chosen_origin() {
    use burn::Origin;
    use reveal::{Field, Pattern};
    let r = Rect::from_min_size(egui::pos2(40., 70.), egui::vec2(120., 80.));
    for (origin, near, far) in [
        (Origin::Left, r.left_center(), r.right_center()),
        (Origin::Right, r.right_center(), r.left_center()),
        (Origin::Top, r.center_top(), r.center_bottom()),
        (Origin::Bottom, r.center_bottom(), r.center_top()),
        (Origin::Centre, r.center(), r.right_bottom()),
        (Origin::Corner, r.left_top(), r.right_bottom()),
    ] {
        let settings = burn::Settings {
            origin,
            ..Default::default()
        };
        for exit in [false, true] {
            let field = Field::new(Pattern::Burn(settings, 0.5, exit), r);
            assert_eq!(field.coverage(near), f32::from(!exit), "{origin:?}");
            assert_eq!(field.coverage(far), f32::from(exit), "{origin:?}");
        }
    }
}

#[test]
fn wave_pins_either_edge_and_adjacent_panels_project_to_the_same_seam() {
    use press::LensAxis;
    use sections::{Wave, WavePin};
    let r = Rect::from_min_size(egui::pos2(40., 70.), egui::vec2(120., 80.));
    for (axis, leading, trailing) in [
        (LensAxis::Horizontal, r.left_center(), r.right_center()),
        (LensAxis::Vertical, r.center_top(), r.center_bottom()),
    ] {
        for pin in [WavePin::Leading, WavePin::Trailing] {
            let wave = Wave {
                axis,
                pin,
                ..Default::default()
            };
            let panels = wave.panels(r, 0.35);
            let (panel, edge) = if pin == WavePin::Leading {
                (&panels[0], leading)
            } else {
                (panels.last().unwrap(), trailing)
            };
            assert!(panel.project(edge).distance(edge) < 1e-4);
            let mut moved = false;
            for pair in panels.windows(2) {
                let seam = match axis {
                    LensAxis::Horizontal => pair[0].source.right_center(),
                    LensAxis::Vertical => pair[0].source.center_bottom(),
                };
                let a = pair[0].project(seam);
                let b = pair[1].project(seam);
                assert!(a.distance(b) < 1e-4);
                assert!(pair[1].unproject(b).distance(seam) < 1e-4);
                moved |= a.distance(seam) > 1.;
            }
            assert!(moved);
        }
    }
}

#[test]
fn slide_bends_with_travel_and_rebounds_across_a_fixed_seam() {
    use sections::{Bend, Direction};
    let r = Rect::from_min_size(egui::pos2(40., 35.), egui::vec2(180., 90.));
    for direction in [
        Direction::Right,
        Direction::Left,
        Direction::Up,
        Direction::Down,
    ] {
        let settings = Bend {
            direction,
            ..Default::default()
        };
        for (time, sign) in [(0.49, 1.), (0.86, -1.)] {
            let panels = settings.panels(r, time);
            for pair in panels.windows(2) {
                let seam = match direction {
                    Direction::Right => pair[0].source.center_top(),
                    Direction::Left => pair[0].source.center_bottom(),
                    Direction::Up => pair[0].source.left_center(),
                    Direction::Down => pair[0].source.right_center(),
                };
                let warped = pair[0].project(seam);
                assert!(warped.distance(pair[1].project(seam)) < 1e-4);
                assert!(pair[1].unproject(warped).distance(seam) < 1e-4);
                assert!((warped - seam).dot(direction.vector()) * sign >= -1e-4);
            }
            let edge = match direction {
                Direction::Right => r.center_bottom(),
                Direction::Left => r.center_top(),
                Direction::Up => r.right_center(),
                Direction::Down => r.left_center(),
            };
            assert!((panels[0].project(edge) - edge).dot(direction.vector()) * sign > 5.);
        }
    }
    let sample = Motion {
        entrance: Some(Cue {
            effect: Effect::SlideBend,
            duration: 1.,
            curve: Curve::Linear,
            bend: Bend {
                strength: 0.,
                ..Default::default()
            },
            ..Default::default()
        }),
        exit: None,
    }
    .sample([0., 2.], 0.31);
    assert!(sample.displacement.x < 0.);
    assert!(sample.folds.iter().all(Option::is_none));
}

#[test]
fn damage_modes_hold_age_and_restore_on_the_original_clip_clock() {
    let cue = |effect| Cue {
        effect,
        curve: Curve::Linear,
        duration: 1.,
        ..Default::default()
    };
    let mut fixed = Motion {
        entrance: Some(cue(Effect::DamageFixed)),
        exit: None,
    };
    let level = |motion: &Motion, t| motion.sample([0., 6.], t).damage[0].map_or(0., |s| s.level);
    assert_eq!(level(&fixed, 0.25), 0.7);
    assert_eq!(level(&fixed, 0.75), 0.7);
    assert_eq!(level(&fixed, 1.25), 0.);
    fixed.entrance.as_mut().unwrap().cycles = 2;
    assert_eq!(level(&fixed, 5.75), 0.7);
    assert_eq!(level(&fixed, 6.), 0.);
    let age = Motion {
        entrance: Some(cue(Effect::DamageAgeing)),
        exit: None,
    };
    let restore = Motion {
        entrance: Some(cue(Effect::DamageRestore)),
        exit: None,
    };
    assert_eq!(level(&age, 0.25), level(&restore, 0.75));
    assert_eq!(level(&age, 2.), 0.7);
    assert_eq!(level(&restore, 2.), 0.);
    assert_eq!(age.sample([0., 6.], 2.).alpha, 1.);
    assert_eq!(restore.sample([0., 6.], 0.).alpha, 1.);
}
