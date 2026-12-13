#[test]
fn motion_inspector_enables_retimes_removes_and_undoes_presets() {
    let ctx = egui::Context::default();
    ctx.global_style_mut(|s| s.animation_time = 0.);
    let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
    app.project = Project::default();
    app.project.insert_layer(
        0,
        Layer::new_title("Inspector".into(), [0.5, 0.5], 0.),
        Default::default(),
    );
    app.playhead = 1.25;
    app.sel = Selection::Layer(0);
    let click = |app: &mut App, label| weather_inspector_click(&ctx, app, label);
    click(&mut app, "Motion presets");
    let original = app.project.clone();
    click(&mut app, "Entrance preset");
    assert!(app.project.meta(0).motion.entrance.is_some());
    let before_favorite = app.project.clone();
    click(&mut app, "Favorite");
    assert_eq!(before_favorite, app.project);
    click(&mut app, "Add sound effect");
    assert_eq!(
        app.project.meta(0).motion.entrance.unwrap().sound,
        Some(crate::motion::sound::Sound::Auto)
    );
    click(&mut app, "Loop preset");
    assert_eq!(app.project.meta(0).motion.entrance.unwrap().cycles, 2);
    click(&mut app, "Start at playhead");
    assert_eq!(
        app.project.meta(0).motion.entrance.unwrap().offset,
        Some(1.25)
    );
    click(&mut app, "Clip start");
    assert_eq!(app.project.meta(0).motion.entrance.unwrap().offset, None);
    click(&mut app, "Exit preset");
    assert!(app.project.meta(0).motion.exit.is_some());
    click(&mut app, "Entrance preset");
    assert!(app.project.meta(0).motion.entrance.is_none());
    for _ in 0..7 {
        assert!(app.history.undo(&mut app.project));
    }
    assert_eq!(app.project, original);
    app.project.meta_mut(0).locked = true;
    click(&mut app, "Exit preset");
    assert!(app.project.meta(0).motion.is_empty());
}

#[test]
fn impact_inspector_edits_style_material_and_sound_on_the_selected_layer() {
    use crate::motion::{
        Cue, Effect,
        impact::{Ground, Style},
        sound::Sound,
    };
    let ctx = egui::Context::default();
    ctx.global_style_mut(|s| s.animation_time = 0.);
    let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
    app.project = Project::default();
    app.project.insert_layer(
        0,
        Layer::new_title("Pier".into(), [0.5, 0.5], 0.),
        Default::default(),
    );
    app.sel = Selection::Layer(0);
    app.project.meta_mut(0).motion.entrance = Some(Cue {
        effect: Effect::Impact,
        ..Default::default()
    });
    let original = app.project.clone();
    let click = |app: &mut App, name| weather_inspector_click(&ctx, app, name);
    click(&mut app, "Construction dust");
    click(&mut app, "Ground break");
    assert_eq!(
        app.project.meta(0).motion.entrance.unwrap().impact.style,
        Style::Break
    );
    click(&mut app, "Concrete");
    click(&mut app, "Wood");
    click(&mut app, "Add sound effect");
    click(&mut app, "Match preset");
    click(&mut app, "Tap");
    let cue = app.project.meta(0).motion.entrance.unwrap();
    assert_eq!(cue.impact.ground, Ground::Wood);
    assert_eq!(cue.sound, Some(Sound::Tap));
    for _ in 0..4 {
        assert!(app.history.undo(&mut app.project));
    }
    assert_eq!(app.project, original);
}

#[test]
fn reveal_inspector_changes_saber_playback_and_undo_restores_ink() {
    use crate::motion::{Cue, Effect, reveal::SaberMode};
    let ctx = egui::Context::default();
    ctx.global_style_mut(|s| s.animation_time = 0.);
    let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
    app.project = Project::default();
    app.project.insert_layer(
        0,
        Layer::new_title("Ink".into(), [0.5, 0.5], 0.),
        Default::default(),
    );
    app.sel = Selection::Layer(0);
    app.project.meta_mut(0).motion.entrance = Some(Cue {
        effect: Effect::Ink,
        ..Default::default()
    });
    let original = app.project.clone();
    for label in [
        "Ink flood",
        "Energy saber",
        "Follow entrance or exit",
        "Retract",
    ] {
        weather_inspector_click(&ctx, &mut app, label);
    }
    let cue = app.project.meta(0).motion.entrance.unwrap();
    assert_eq!(cue.effect, Effect::Saber);
    assert_eq!(cue.saber.mode, SaberMode::Retract);
    let restored: Project =
        serde_json::from_slice(&serde_json::to_vec(&app.project).unwrap()).unwrap();
    assert_eq!(restored, app.project);
    for _ in 0..2 {
        assert!(app.history.undo(&mut app.project));
    }
    assert_eq!(app.project, original);
}

#[test]
fn registration_and_lens_inspector_settings_persist_and_undo() {
    use crate::motion::{
        Cue, Effect,
        press::{LensAxis, Source},
    };
    let ctx = egui::Context::default();
    ctx.global_style_mut(|s| s.animation_time = 0.);
    let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
    app.project = Project::default();
    app.project.insert_layer(
        0,
        Layer::new_title("Proof".into(), [0.5, 0.5], 0.),
        Default::default(),
    );
    app.sel = Selection::Layer(0);
    app.project.meta_mut(0).motion.entrance = Some(Cue {
        effect: Effect::Registration,
        ..Default::default()
    });
    let original = app.project.clone();
    for label in [
        "Auto",
        "Process colour",
        "CMYK registration",
        "Anamorphic reveal",
        "Horizontal",
        "Vertical",
    ] {
        weather_inspector_click(&ctx, &mut app, label);
    }
    let cue = app.project.meta(0).motion.entrance.unwrap();
    assert_eq!(cue.effect, Effect::Anamorphic);
    assert_eq!(cue.lens.axis, LensAxis::Vertical);
    assert_eq!(cue.registration.source, Source::Process);
    let saved: Project =
        serde_json::from_slice(&serde_json::to_vec(&app.project).unwrap()).unwrap();
    assert_eq!(saved, app.project);
    for _ in 0..3 {
        assert!(app.history.undo(&mut app.project));
    }
    assert_eq!(original, app.project);
}

#[test]
fn domino_and_gate_controls_persist_both_directions_and_undo() {
    use crate::motion::{
        Cue, Effect,
        sections::{Aperture, Direction},
    };
    let ctx = egui::Context::default();
    ctx.global_style_mut(|s| s.animation_time = 0.);
    let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
    app.project = Project::default();
    app.project.insert_layer(
        0,
        Layer::new_title("Fold".into(), [0.5, 0.5], 0.),
        Default::default(),
    );
    app.sel = Selection::Layer(0);
    app.project.meta_mut(0).motion.entrance = Some(Cue {
        effect: Effect::Domino,
        ..Default::default()
    });
    let original = app.project.clone();
    for label in [
        "Left to right",
        "Right to left",
        "Domino trigger",
        "Silhouette gate",
        "Oval",
        "Diamond",
        "Left to right",
        "Bottom to top",
    ] {
        weather_inspector_click(&ctx, &mut app, label);
    }
    let settings = app.project.meta(0).motion.entrance.unwrap();
    assert_eq!(settings.effect, Effect::Gate);
    assert_eq!(settings.domino.direction, Direction::Left);
    assert_eq!(settings.gate.aperture, Aperture::Diamond);
    assert_eq!(settings.gate.direction, Direction::Up);
    let saved: Project =
        serde_json::from_slice(&serde_json::to_vec(&app.project).unwrap()).unwrap();
    assert_eq!(saved, app.project);
    for _ in 0..4 {
        assert!(app.history.undo(&mut app.project));
    }
    assert_eq!(app.project, original);
}

#[test]
fn glass_and_ribbon_inspector_settings_undo_independently() {
    use crate::motion::{Cue, Effect, press::LensAxis};
    let ctx = egui::Context::default();
    ctx.global_style_mut(|s| s.animation_time = 0.);
    let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
    app.project = Project::default();
    app.project.insert_layer(
        0,
        Layer::new_title("Effects".into(), [0.5, 0.5], 0.),
        Default::default(),
    );
    app.sel = Selection::Layer(0);
    app.project.meta_mut(0).motion.entrance = Some(Cue {
        effect: Effect::Polarized,
        ..Default::default()
    });
    let before = app.project.clone();
    weather_inspector_click(&ctx, &mut app, "Advanced");
    weather_inspector_click(&ctx, &mut app, "Show the glass");
    assert!(!app.project.meta(0).motion.entrance.unwrap().polarized.glass);
    assert!(app.history.undo(&mut app.project));
    assert_eq!(before, app.project);
    app.project
        .meta_mut(0)
        .motion
        .entrance
        .as_mut()
        .unwrap()
        .effect = Effect::Ribbon;
    let before = app.project.clone();
    for label in ["Horizontal", "Vertical", "First end", "Opposite end"] {
        weather_inspector_click(&ctx, &mut app, label);
    }
    let ribbon = app.project.meta(0).motion.entrance.unwrap().ribbon;
    assert_eq!(ribbon.axis, LensAxis::Vertical);
    assert!(ribbon.reverse);
    for _ in 0..2 {
        assert!(app.history.undo(&mut app.project));
    }
    assert_eq!(before, app.project);
}

#[test]
fn paper_and_twist_controls_change_only_the_selected_cue() {
    use crate::motion::{Cue, Effect, press::LensAxis};
    let ctx = egui::Context::default();
    ctx.global_style_mut(|s| s.animation_time = 0.);
    let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
    app.project = Project::default();
    app.project.insert_layer(
        0,
        Layer::new_title("Paper".into(), [0.5, 0.5], 0.),
        Default::default(),
    );
    app.sel = Selection::Layer(0);
    app.project.meta_mut(0).motion.entrance = Some(Cue {
        effect: Effect::PopupPaper,
        ..Default::default()
    });
    let before = app.project.clone();
    weather_inspector_click(&ctx, &mut app, "Advanced");
    weather_inspector_click(&ctx, &mut app, "Show crease lines");
    assert!(!app.project.meta(0).motion.entrance.unwrap().paper.creases);
    assert!(app.project.meta(0).motion.exit.is_none());
    assert!(app.history.undo(&mut app.project));
    assert_eq!(before, app.project);
    app.project
        .meta_mut(0)
        .motion
        .entrance
        .as_mut()
        .unwrap()
        .effect = Effect::Twist;
    let before = app.project.clone();
    for label in ["Horizontal", "Vertical", "First end", "Opposite end"] {
        weather_inspector_click(&ctx, &mut app, label);
    }
    let twist = app.project.meta(0).motion.entrance.unwrap().twist;
    assert_eq!(twist.axis, LensAxis::Vertical);
    assert!(twist.reverse);
    for _ in 0..2 {
        assert!(app.history.undo(&mut app.project));
    }
    assert_eq!(before, app.project);
}

#[test]
fn lens_direction_and_rim_changes_undo_in_the_inspector() {
    use crate::motion::{Cue, Effect, sections::Direction};
    let ctx = egui::Context::default();
    ctx.global_style_mut(|s| s.animation_time = 0.);
    let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
    app.project = Project::default();
    app.project.insert_layer(
        0,
        Layer::new_title("Magnified".into(), [0.5, 0.5], 0.),
        Default::default(),
    );
    app.sel = Selection::Layer(0);
    app.project.meta_mut(0).motion.entrance = Some(Cue {
        effect: Effect::LensPass,
        ..Default::default()
    });
    let before = app.project.clone();
    for label in [
        "Left to right",
        "Bottom to top",
        "Advanced",
        "Show rim and highlight",
    ] {
        weather_inspector_click(&ctx, &mut app, label);
    }
    let settings = app.project.meta(0).motion.entrance.unwrap().lens_pass;
    assert_eq!(settings.direction, Direction::Up);
    assert!(!settings.rim);
    assert!(app.project.meta(0).motion.exit.is_none());
    for _ in 0..2 {
        assert!(app.history.undo(&mut app.project));
    }
    assert_eq!(before, app.project);
}

#[test]
fn zipper_hardware_and_sweep_material_use_project_history() {
    use crate::motion::{Cue, Effect, sweep::Material, zipper::Finish};
    let ctx = egui::Context::default();
    ctx.global_style_mut(|s| s.animation_time = 0.);
    let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
    app.project = Project::default();
    app.project.insert_layer(
        0,
        Layer::new_title("Finish".into(), [0.5, 0.5], 0.),
        Default::default(),
    );
    app.sel = Selection::Layer(0);
    app.project.meta_mut(0).motion.entrance = Some(Cue {
        effect: Effect::Zipper,
        ..Default::default()
    });
    let before = app.project.clone();
    for label in [
        "Advanced",
        "Silver steel",
        "Copper",
        "Show teeth and slider",
    ] {
        weather_inspector_click(&ctx, &mut app, label);
    }
    let cue = app.project.meta(0).motion.entrance.unwrap();
    assert_eq!(cue.zipper.color, Finish::Copper);
    assert!(!cue.zipper.hardware);
    for _ in 0..2 {
        assert!(app.history.undo(&mut app.project));
    }
    assert_eq!(before, app.project);
    app.project
        .meta_mut(0)
        .motion
        .entrance
        .as_mut()
        .unwrap()
        .effect = Effect::MaterialSweep;
    let before = app.project.clone();
    for label in ["Metal", "Gold"] {
        weather_inspector_click(&ctx, &mut app, label);
    }
    assert_eq!(
        app.project.meta(0).motion.entrance.unwrap().sweep.material,
        Material::Gold
    );
    assert!(app.history.undo(&mut app.project));
    assert_eq!(before, app.project);
}

#[test]
fn dimension_and_snap_inspector_stores_palette_and_corner_edits_in_history() {
    use crate::motion::{Cue, Effect, dimension::MeasureColor};
    let ctx = egui::Context::default();
    ctx.global_style_mut(|s| s.animation_time = 0.);
    let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
    app.project = Project::default();
    app.project.insert_layer(
        0,
        Layer::new_title("Dimensions".into(), [0.5, 0.5], 0.),
        Default::default(),
    );
    app.sel = Selection::Layer(0);
    app.project.meta_mut(0).motion.entrance = Some(Cue {
        effect: Effect::Dimension,
        ..Default::default()
    });
    let before = app.project.clone();
    for label in ["Cyan", "Gold", "Advanced", "Show corner points"] {
        weather_inspector_click(&ctx, &mut app, label);
    }
    let settings = app.project.meta(0).motion.entrance.unwrap().dimension;
    assert_eq!(settings.color, MeasureColor::Gold);
    assert!(!settings.corners);
    for _ in 0..2 {
        assert!(app.history.undo(&mut app.project));
    }
    assert_eq!(app.project, before);
}

#[test]
fn burn_palette_and_wave_edge_pin_undo_in_the_inspector() {
    use crate::motion::{Cue, Effect, burn::Flame, sections::WavePin};
    let ctx = egui::Context::default();
    ctx.global_style_mut(|s| s.animation_time = 0.);
    let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
    app.project = Project::default();
    app.project.insert_layer(
        0,
        Layer::new_title("Film".into(), [0.5, 0.5], 0.),
        Default::default(),
    );
    app.sel = Selection::Layer(0);
    for (effect, current, chosen) in [
        (Effect::FilmBurn, "Real fire", "Violet fire"),
        (Effect::WaveWarp, "No pin", "Trailing edge"),
    ] {
        app.project.meta_mut(0).motion.entrance = Some(Cue {
            effect,
            ..Default::default()
        });
        let before = app.project.clone();
        if effect == Effect::FilmBurn {
            weather_inspector_click(&ctx, &mut app, "Advanced");
        }
        for label in [current, chosen] {
            weather_inspector_click(&ctx, &mut app, label);
        }
        let cue = app.project.meta(0).motion.entrance.unwrap();
        if effect == Effect::FilmBurn {
            assert_eq!(cue.burn.flame, Flame::Violet);
        } else {
            assert_eq!(cue.wave.pin, WavePin::Trailing);
        }
        assert!(app.history.undo(&mut app.project));
        assert_eq!(before, app.project);
    }
}

#[test]
fn ray_spread_and_page_back_colour_undo_in_the_inspector() {
    use crate::motion::{Cue, Effect, page::Back, rays::Spread};
    let ctx = egui::Context::default();
    ctx.global_style_mut(|s| s.animation_time = 0.);
    let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
    app.project = Project::default();
    app.project.insert_layer(
        0,
        Layer::new_title("Paper".into(), [0.5, 0.5], 0.),
        Default::default(),
    );
    app.sel = Selection::Layer(0);
    for (effect, labels) in [
        (Effect::LightRays, &["All around", "One direction"][..]),
        (Effect::PageTurn, &["Advanced", "White", "Gold"][..]),
    ] {
        app.project.meta_mut(0).motion.entrance = Some(Cue {
            effect,
            ..Default::default()
        });
        let before = app.project.clone();
        for label in labels {
            weather_inspector_click(&ctx, &mut app, label);
        }
        let cue = app.project.meta(0).motion.entrance.unwrap();
        if effect == Effect::LightRays {
            assert_eq!(cue.rays.spread, Spread::Directional);
        } else {
            assert_eq!(cue.page.back, Back::Gold);
        }
        assert!(app.history.undo(&mut app.project));
        assert_eq!(before, app.project);
    }
}

#[test]
fn slide_direction_and_shard_count_undo_in_the_inspector() {
    use crate::motion::{Cue, Effect, sections::Direction};
    let ctx = egui::Context::default();
    ctx.global_style_mut(|s| s.animation_time = 0.);
    let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
    app.project = Project::default();
    app.project.insert_layer(
        0,
        Layer::new_title("Shards".into(), [0.5, 0.5], 0.),
        Default::default(),
    );
    app.sel = Selection::Layer(0);
    app.project.meta_mut(0).motion.entrance = Some(Cue {
        effect: Effect::SlideBend,
        ..Default::default()
    });
    let before = app.project.clone();
    for label in ["Left to right", "Bottom to top"] {
        weather_inspector_click(&ctx, &mut app, label);
    }
    assert_eq!(
        app.project.meta(0).motion.entrance.unwrap().bend.direction,
        Direction::Up
    );
    assert!(app.history.undo(&mut app.project));
    assert_eq!(before, app.project);

    app.project.meta_mut(0).motion.entrance = Some(Cue {
        effect: Effect::ColourShards,
        ..Default::default()
    });
    let before = app.project.clone();
    weather_inspector_click(&ctx, &mut app, "Advanced");
    weather_inspector_click(&ctx, &mut app, "64");
    let frame = |app: &mut App, events| {
        let mut out = ctx.run_ui(
            egui::RawInput {
                events,
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(390., 1100.))),
                ..Default::default()
            },
            |ui| crate::inspector::show(ui, app),
        );
        out.textures_delta.clear();
    };
    frame(&mut app, vec![egui::Event::Text("47".into())]);
    frame(
        &mut app,
        vec![egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }],
    );
    assert_eq!(
        app.project.meta(0).motion.entrance.unwrap().shards.count,
        47
    );
    assert!(app.history.undo(&mut app.project));
    assert_eq!(before, app.project);
}

#[test]
fn glass_edges_use_the_inspector_history() {
    use crate::motion::{Cue, Effect};
    let ctx = egui::Context::default();
    ctx.global_style_mut(|s| s.animation_time = 0.);
    let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
    app.project = Project::default();
    app.project.insert_layer(
        0,
        Layer::new_title("Glass".into(), [0.5, 0.5], 0.),
        Default::default(),
    );
    app.sel = Selection::Layer(0);
    app.project.meta_mut(0).motion.entrance = Some(Cue {
        effect: Effect::GlassShatter,
        ..Default::default()
    });
    let before = app.project.clone();
    for label in ["Advanced", "Show shard edges"] {
        weather_inspector_click(&ctx, &mut app, label);
    }
    assert!(app.project.meta(0).motion.entrance.unwrap().shatter.edges);
    assert!(app.history.undo(&mut app.project));
    assert_eq!(before, app.project);
}

#[test]
fn trail_direction_and_damage_material_and_crumbs_use_undo() {
    use crate::motion::{Cue, Effect, damage::Material, trail::Direction};
    let ctx = egui::Context::default();
    ctx.global_style_mut(|s| s.animation_time = 0.);
    let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
    app.project = Project::default();
    app.project.insert_layer(
        0,
        Layer::new_title("Surface".into(), [0.5, 0.5], 0.),
        Default::default(),
    );
    app.sel = Selection::Layer(0);
    for effect in [Effect::MagicTrail, Effect::DamageAgeing] {
        app.project.meta_mut(0).motion.entrance = Some(Cue {
            effect,
            ..Default::default()
        });
        let before = app.project.clone();
        let labels = if effect == Effect::MagicTrail {
            &["Automatic, from the object's shape", "Bottom to top"][..]
        } else {
            &["Concrete / stone", "Wood", "Crumbs falling from the edge"][..]
        };
        for label in labels {
            weather_inspector_click(&ctx, &mut app, label);
        }
        let cue = app.project.meta(0).motion.entrance.unwrap();
        if effect == Effect::MagicTrail {
            assert_eq!(cue.trail, Direction::BottomToTop);
        } else {
            assert_eq!(cue.damage.material, Material::Wood);
            assert!(!cue.damage.crumbs);
            assert!(app.history.undo(&mut app.project));
        }
        assert!(app.history.undo(&mut app.project));
        assert_eq!(before, app.project);
    }
}

#[test]
fn arrow_motion_supports_inspector_settings_undo_and_cue_audio() {
    use crate::motion::{Effect, sound::Schedule};
    let ctx = egui::Context::default();
    ctx.global_style_mut(|s| s.animation_time = 0.);
    let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
    app.project = Project::default();
    app.project.insert_layer(
        0,
        Layer::new_arrow([0., 0.], [0.01, 0.01]),
        Default::default(),
    );
    app.sel = Selection::Layer(0);
    let before = app.project.clone();
    for label in [
        "Motion presets",
        "Entrance preset",
        "Fade",
        "Ribbon wrap",
        "Add sound effect",
    ] {
        weather_inspector_click(&ctx, &mut app, label);
    }
    let motion = app.project.meta(0).motion;
    let cue = motion.entrance.as_ref().unwrap();
    assert_eq!(cue.effect, Effect::Ribbon);
    assert!(cue.sound.is_some());
    assert!(!Schedule::from_project(&app.project).is_empty());
    let loaded: Project =
        serde_json::from_value(serde_json::to_value(&app.project).unwrap()).unwrap();
    assert_eq!(loaded.meta(0).motion, motion);
    for _ in 0..3 {
        assert!(app.history.undo(&mut app.project));
    }
    assert_eq!(app.project, before);
}

#[test]
fn animated_arrow_picking_follows_the_visible_curve_and_hidden_phase() {
    use crate::motion::{Cue, Curve, Effect};
    use crate::project::ArrowFx;
    let ctx = egui::Context::default();
    let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
    app.project = Project::default();
    app.project.background.map = false;
    let mut arrow = Layer::new_arrow([0., 0.], [0.01, 0.01]);
    if let Layer::Arrow {
        screen,
        effect,
        width,
        shadow,
        ..
    } = &mut arrow
    {
        *screen = Some([[0.25, 0.6], [0.75, 0.6]]);
        *effect = ArrowFx::Static;
        *width = 24.;
        *shadow = false;
    }
    app.project.insert_layer(0, arrow, Default::default());
    app.project.meta_mut(0).motion.entrance = Some(Cue {
        effect: Effect::Rise,
        duration: 1.,
        curve: Curve::Linear,
        ..Default::default()
    });
    let rect = Rect::from_min_size(Pos2::ZERO, vec2(600., 400.));
    let paint = |app: &mut App| {
        let mut out = ctx.run_pass(
            egui::RawInput {
                screen_rect: Some(rect),
                ..Default::default()
            },
            |ctx| {
                let p = ctx.layer_painter(egui::LayerId::background());
                scene::paint_overlays(
                    &p,
                    rect,
                    &app.project,
                    app.playhead,
                    Some(app.cam),
                    &mut app.tex,
                );
            },
        );
        out.textures_delta.clear();
    };
    let view = app.view(rect);
    app.playhead = 0.;
    paint(&mut app);
    assert_eq!(app.pick(&view, rect, pos2(300., 240.)), None);
    app.playhead = 0.75;
    paint(&mut app);
    assert_eq!(app.pick(&view, rect, pos2(300., 340.)), Some(0));
    assert_eq!(app.pick(&view, rect, pos2(300., 240.)), None);
    assert_eq!(app.pick(&view, rect, pos2(285., 353.)), None);
    app.playhead = 1.25;
    paint(&mut app);
    assert_eq!(app.pick(&view, rect, pos2(300., 240.)), Some(0));
}

#[test]
fn animated_arrow_endpoint_edit_stays_at_the_authored_pose_and_undoes() {
    use crate::motion::{Cue, Effect};
    let ctx = egui::Context::default();
    let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
    let mut arrow = Layer::new_arrow([0., 0.], [0.01, 0.01]);
    if let Layer::Arrow {
        screen,
        rotation,
        scale,
        ..
    } = &mut arrow
    {
        *screen = Some([[0.25, 0.50], [0.75, 0.50]]);
        *rotation = 26.;
        *scale = 1.25;
    }
    app.project.insert_layer(0, arrow, Default::default());
    app.project.meta_mut(0).motion.entrance = Some(Cue {
        effect: Effect::Rise,
        duration: 1.,
        ..Default::default()
    });
    app.tool = Tool::Select;
    app.sel = Selection::Layer(0);
    app.playhead = 0.4;
    let rect = Rect::from_min_size(Pos2::ZERO, vec2(700., 460.));
    let view = app.view(rect);
    let [first, last] = app.arrow_handles(&view, rect).unwrap().1;
    let next = first + vec2(65., -32.);
    let before = app.project.clone();
    let mut send = |events| {
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(rect),
                events,
                ..Default::default()
            },
            |ui| {
                let r = ui.interact(
                    rect,
                    egui::Id::unique("arrow-end"),
                    egui::Sense::click_and_drag(),
                );
                app.map_input(ui, &r, rect);
            },
        );
        out.textures_delta.clear();
    };
    let pointer = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    send(vec![egui::Event::PointerMoved(first)]);
    send(vec![pointer(first, true)]);
    send(vec![egui::Event::PointerMoved(next)]);
    send(vec![pointer(next, false)]);
    let (_, after) = app.arrow_handles(&view, rect).unwrap();
    assert!(
        after[0].distance(next) < 0.01,
        "from {first:?} to {next:?}, got {after:?}"
    );
    assert!(after[1].distance(last) < 0.01);
    assert_eq!(app.project.meta(0).motion, before.meta(0).motion);
    assert!(app.history.undo(&mut app.project));
    assert_eq!(app.project, before);
}

#[test]
fn geographic_arrow_endpoint_edit_keeps_the_other_endpoint_fixed() {
    use crate::project::Camera;
    let rect = Rect::from_min_size(Pos2::ZERO, vec2(700., 400.));
    let cam = Camera {
        center: [0., 0.],
        zoom: 8.,
        bearing: 24.,
        pitch: 31.,
    };
    let view = crate::geo::View::new(&cam, rect.size().into(), false);
    let mut project = Project::default();
    let mut arrow = Layer::new_arrow([-0.4, -0.12], [0.35, 0.16]);
    if let Layer::Arrow {
        scale, rotation, ..
    } = &mut arrow
    {
        *scale = 1.3;
        *rotation = -23.;
    }
    project.insert_layer(0, arrow, Default::default());
    let (from, to) = scene::arrow_layer_ends(&project.layers[0], &view, rect).unwrap();
    let target = to + vec2(-16., 25.);
    assert!(scene::move_arrow_end(
        &mut project,
        0,
        1.,
        &view,
        rect,
        1,
        target
    ));
    let (a, b) = scene::arrow_layer_ends(&project.layers[0], &view, rect).unwrap();
    assert!(a.distance(from) < 0.05 && b.distance(target) < 0.05);
    assert!(matches!(
        project.layers[0],
        Layer::Arrow { screen: None, .. }
    ));
}
