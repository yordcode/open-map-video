#[test]
fn rain_toolbar_click_polygon_freehand_edit_and_cancel() {
    weather_drawing_gestures(crate::weather::Drawing::Single(crate::weather::Kind::Rain));
}
#[test]
fn lightning_toolbar_click_polygon_freehand_edit_and_cancel() {
    weather_drawing_gestures(crate::weather::Drawing::Single(
        crate::weather::Kind::Lightning,
    ));
}
#[test]
fn clouds_toolbar_click_polygon_freehand_edit_and_cancel() {
    weather_drawing_gestures(crate::weather::Drawing::Single(
        crate::weather::Kind::Clouds,
    ));
}
#[test]
fn weather_preset_toolbar_places_each_combination() {
    for preset in [
        crate::weather::QuickPreset::LightRain,
        crate::weather::QuickPreset::Thunderstorm,
        crate::weather::QuickPreset::Tornado,
        crate::weather::QuickPreset::EveningSea,
    ] {
        weather_drawing_gestures(crate::weather::Drawing::Preset(preset));
    }
}
/// Draws a plain area on the map, then adds `drawing` to it from the inspector.
fn add_weather_area(app: &mut App, drawing: crate::weather::Drawing, boundary: Vec<crate::geo::LonLat>) {
    app.add_region(boundary);
    let index = app.project.layers.len() - 1;
    app.add_area_weather(index, drawing);
}

fn weather_drawing_gestures(drawing: crate::weather::Drawing) {
    use crate::weather::{Drawing, QuickPreset};
    let ctx = egui::Context::default();
    ctx.all_styles_mut(|s| s.animation_time = 0.);
    let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
    app.project = Project::default();
    app.cam = crate::project::Camera {
        center: [0., 0.],
        zoom: 16.,
        pitch: 20.,
        bearing: 5.,
    };
    let rect = Rect::from_min_size(pos2(20., 80.), vec2(650., 480.));
    app.map_rect = rect;
    app.canvas_rect = app.map_rect;
    let before = app.project.clone();
    let mut now = 0.;
    let mut frame = |app: &mut App, events: Vec<egui::Event>| {
        now += 0.18;
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(820., 620.))),
                events,
                time: Some(now),
                ..Default::default()
            },
            |ui| {
                app.keys(&ctx);
                ui.scope_builder(
                    egui::UiBuilder::new()
                        .max_rect(Rect::from_min_size(pos2(5., 5.), vec2(50., 50.))),
                    |ui| app.area_family(ui, vec2(44., 44.)),
                );
                let response = ui.interact(
                    rect,
                    egui::Id::unique("rain-canvas"),
                    egui::Sense::click_and_drag(),
                );
                app.map_input(ui, &response, rect);
            },
        );
        output.textures_delta.clear();
        output
    };
    let button = |p, pressed| egui::Event::PointerButton {
        pos: p,
        pressed,
        button: egui::PointerButton::Primary,
        modifiers: Modifiers::NONE,
    };
    let key = |k| egui::Event::Key {
        key: k,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    let moved = egui::Event::PointerMoved;
    frame(&mut app, vec![]);
    let center = rect.center();
    // The Circle tool's default radius, then weather added from the inspector.
    let local_center = center - rect.min.to_vec2();
    let ring = circle_points(local_center, local_center + vec2(rect.height() * 0.15, 0.), 64);
    let view = app.view(rect);
    add_weather_area(&mut app, drawing, screen_to_ll(&view, &ring));
    let kind = match drawing {
        Drawing::Single(kind) => kind,
        Drawing::Preset(preset) => {
            let count = if matches!(preset, QuickPreset::LightRain | QuickPreset::EveningSea) {
                2
            } else {
                3
            };
            assert_eq!(app.project.layers.len(), count);
            assert_eq!(app.sel, Selection::Layer(0));
            assert_eq!(app.tool, Tool::Select);
            assert!(app.history.undo(&mut app.project));
            assert!(app.history.undo(&mut app.project));
            assert_eq!(app.project, before);
            return;
        }
    };
    assert_eq!(app.sel, Selection::Layer(0));
    assert_eq!(app.tool, Tool::Select);
    let Layer::Region(r) = &app.project.layers[0] else {
        panic!()
    };
    assert_eq!(r.weather_kind(), Some(kind));
    if let Some(l) = &r.lightning {
        assert_eq!(
            Some(app.playhead),
            l.test_time(r.start, [r.start, r.end], app.playhead)
        );
    }
    assert_eq!(r.points.len(), 64);
    let original = app.project.clone();
    assert_eq!(app.pick(&view, rect, center), Some(0));
    let handle = app.handle_points(&view, rect).unwrap().0[0].unwrap();
    let dest = handle + vec2(35., 10.);
    frame(&mut app, vec![moved(handle), button(handle, true)]);
    frame(&mut app, vec![moved(dest)]);
    frame(&mut app, vec![button(dest, false)]);
    assert_ne!(app.project, original);
    assert!(app.history.undo(&mut app.project));
    assert_eq!(app.project, original);
    if let Layer::Region(r) = &mut app.project.layers[0] {
        if let Some(l) = &mut r.lightning {
            l.handles = false;
        } else if let Some(s) = &mut r.river {
            s.handles = false;
        } else if let Some(s) = &mut r.ocean {
            s.handles = false;
        } else if let Some(s) = &mut r.fire {
            s.handles = false;
        } else if let Some(s) = &mut r.tornado {
            s.handles = false;
        } else if let Some(c) = &mut r.clouds {
            c.handles = false;
        } else {
            r.rain.as_mut().unwrap().handles = false;
        }
    }
    assert!(app.handle_points(&view, rect).is_none());
    // Undo the weather add and the area draw.
    assert!(app.history.undo(&mut app.project));
    assert!(app.history.undo(&mut app.project));
    assert_eq!(app.project, before);
    // Area drawing shares the existing geographic polygon and freehand gestures.
    for shape in [Shape::Polygon, Shape::Freehand, Shape::Circle] {
        app.set_tool(Tool::Region(shape));
        let outline = [
            center - vec2(62., 55.),
            center + vec2(75., -60.),
            center + vec2(50., 75.),
            center + vec2(-65., 55.),
        ];
        if shape == Shape::Polygon {
            for p in outline {
                frame(&mut app, vec![moved(p), button(p, true)]);
                frame(&mut app, vec![button(p, false)]);
            }
            frame(&mut app, vec![key(Key::Enter)]);
        } else {
            frame(&mut app, vec![moved(outline[0]), button(outline[0], true)]);
            for p in &outline[1..] {
                frame(&mut app, vec![moved(*p)]);
            }
            frame(&mut app, vec![button(outline[3], false)]);
        }
        app.add_area_weather(0, Drawing::Single(kind));
        assert!(
            matches!(&app.project.layers[..],[Layer::Region(r)] if r.weather_kind()==Some(kind) && r.points.len()>=3),
            "{shape:?}"
        );
        assert!(app.history.undo(&mut app.project));
        assert!(app.history.undo(&mut app.project));
        assert_eq!(app.project, before);
    }
    app.set_tool(Tool::Region(Shape::Polygon));
    frame(&mut app, vec![moved(center), button(center, true)]);
    frame(&mut app, vec![button(center, false)]);
    frame(&mut app, vec![key(Key::Escape)]);
    assert_eq!(app.tool, Tool::Region(Shape::Polygon));
    assert_eq!(app.project, before);
}

fn weather_inspector_click(ctx: &egui::Context, app: &mut App, label: &str) {
    if label == "Advanced" { crate::inspector::enable_advanced_for_test(ctx); }
    weather_inspector_click_where(ctx, app, |shapes| shadow_text_point(shapes, label));
}

/// Clicks the last text drawn as `label`, e.g. a dropdown below a name field with the same text.
fn weather_inspector_click_last(ctx: &egui::Context, app: &mut App, label: &str) {
    fn texts(shape: &egui::Shape, label: &str, found: &mut Vec<Pos2>) {
        match shape {
            egui::Shape::Text(t) if t.galley.job.text == label => found.push(t.pos + vec2(8., 5.)),
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| texts(s, label, found)),
            _ => {}
        }
    }
    weather_inspector_click_where(ctx, app, |shapes| {
        let mut found = Vec::new();
        shapes.iter().for_each(|s| texts(&s.shape, label, &mut found));
        *found.last().unwrap_or_else(|| panic!("Missing {label}"))
    });
}

fn weather_inspector_click_where(
    ctx: &egui::Context,
    app: &mut App,
    find: impl Fn(&[egui::epaint::ClippedShape]) -> Pos2,
) {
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
        out
    };
    let out = frame(app, vec![]);
    let pos = find(&out.shapes);
    let press = |pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    frame(app, vec![egui::Event::PointerMoved(pos), press(true)]);
    frame(app, vec![press(false)]);
}

#[test]
fn lightning_inspector_presets_undo_and_test_plays_the_saved_pulse() {
    let ctx = egui::Context::default();
    let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
    app.project = Project::default();
    let mut r = Region::new("Storm".into(), vec![[-0.01, 0.], [0.01, 0.], [0., 0.01]]);
    r.lightning = Some(Default::default());
    r.start = 1.;
    r.end = 5.;
    app.project
        .insert_layer(0, Layer::Region(r), Default::default());
    app.sel = Selection::Layer(0);
    let click = |app: &mut App, label| weather_inspector_click(&ctx, app, label);
    let original = app.project.clone();
    click(&mut app, "Relentless");
    let Layer::Region(r) = &app.project.layers[0] else {
        panic!()
    };
    assert_eq!(r.lightning.as_ref().unwrap().interval, 1.2);
    assert!(app.history.undo(&mut app.project));
    assert_eq!(app.project, original);
    app.project.meta_mut(0).locked = true;
    let locked = app.project.clone();
    click(&mut app, "Sparse");
    assert_eq!(app.project, locked);
    let Layer::Region(r) = &app.project.layers[0] else {
        panic!()
    };
    let l = r.lightning.as_ref().unwrap();
    let cue = l
        .preview_window(r.start, [r.start, r.end], app.playhead)
        .unwrap();
    click(&mut app, "Test bolt");
    assert_eq!(app.playhead, cue[0]);
    assert_eq!(app.preview_until, Some(cue[1]));
    assert!(app.playing);
    assert_eq!(app.project, locked);
    assert!(!app.history.undo(&mut app.project));
    app.project.meta_mut(0).hidden = true;
    app.playing = false;
    app.preview_until = None;
    app.playhead = 0.;
    click(&mut app, "Test bolt");
    assert_eq!(app.playhead, 0.);
    assert!(!app.playing);
}

#[test]
fn weather_quick_presets_share_footprint_clock_and_one_undo() {
    use crate::weather::{Drawing, Kind, QuickPreset};
    let ctx = egui::Context::default();
    let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
    let boundary = vec![[-0.01, -0.01], [0.01, -0.01], [0., 0.015]];
    for preset in [
        QuickPreset::LightRain,
        QuickPreset::Thunderstorm,
        QuickPreset::Tornado,
        QuickPreset::EveningSea,
    ] {
        app.project = Project::default();
        app.playhead = 2.;
        let before = app.project.clone();
        add_weather_area(&mut app, Drawing::Preset(preset), boundary.clone());
        let created = app.project.clone();
        let round_trip: Project =
            serde_json::from_str(&serde_json::to_string(&created).unwrap()).unwrap();
        assert_eq!(round_trip, created);
        let kinds = match preset {
            QuickPreset::LightRain => vec![Kind::Rain, Kind::Clouds],
            QuickPreset::Thunderstorm => vec![Kind::Rain, Kind::Clouds, Kind::Lightning],
            QuickPreset::EveningSea => vec![Kind::Ocean, Kind::Clouds],
            QuickPreset::Tornado => vec![Kind::Rain, Kind::Clouds, Kind::Tornado],
        };
        assert_eq!(app.project.layers.len(), kinds.len());
        let span = crate::timeline::span(&app.project.layers[0], app.project.duration);
        for (idx, kind) in kinds.iter().enumerate() {
            let layer = &app.project.layers[idx];
            let Layer::Region(r) = layer else { panic!() };
            assert_eq!(r.weather_kind(), Some(*kind));
            assert_eq!(r.points, boundary);
            assert_eq!([r.start, r.end], [span.0, span.1]);
            assert!(app.project.meta[idx].id.0 > 0);
            assert!(
                app.project.meta[..idx]
                    .iter()
                    .all(|m| m.id != app.project.meta[idx].id)
            );
        }
        let (Layer::Region(r), Layer::Region(c)) = (&app.project.layers[0], &app.project.layers[1])
        else {
            panic!()
        };
        let cloud = c.clouds.as_ref().unwrap();
        if preset == QuickPreset::Thunderstorm {
            let Layer::Region(l) = &app.project.layers[2] else {
                panic!()
            };
            let strike = l.lightning.as_ref().unwrap();
            assert_eq!((strike.seed, strike.interval), (cloud.seed, cloud.interval));
            assert!(cloud.flashes > 0. && r.rain.as_ref().unwrap().intensity >= 0.9);
        } else if preset == QuickPreset::EveningSea {
            assert!(r.ocean.is_some());
            assert_eq!(cloud.form, crate::clouds::Form::Wisps);
        } else if preset == QuickPreset::Tornado {
            assert_eq!(cloud.form, crate::clouds::Form::Storm);
            assert!(matches!(&app.project.layers[2],Layer::Region(r) if r.tornado.is_some()));
        } else {
            assert_eq!(cloud.flashes, 0.);
            assert!(r.rain.as_ref().unwrap().intensity < 0.4);
        }
        assert!(app.history.undo(&mut app.project));
        assert!(app.history.undo(&mut app.project));
        assert_eq!(app.project, before);
        assert!(app.history.redo(&mut app.project));
        assert!(app.history.redo(&mut app.project));
        assert_eq!(app.project, created);
    }
}

#[test]
fn tornado_toolbar_draws_and_edits_its_area() {
    weather_drawing_gestures(crate::weather::Drawing::Single(
        crate::weather::Kind::Tornado,
    ));
}

#[test]
fn tornado_path_follows_its_clip_clock_and_undo_restores_it() {
    use crate::weather::{Drawing, Kind};
    let ctx = egui::Context::default();
    let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
    app.project = Project::default();
    app.playhead = 2.;
    add_weather_area(&mut app, Drawing::Single(Kind::Tornado), vec![[179.97, 5.], [179.99, 5.], [179.98, 5.02]]);
    let before = app.project.clone();
    assert!(app.begin_layer_path(0));
    app.draft.pts = vec![[179.98, 5.], [-179.98, 5.]];
    app.finish_draft();
    let get_path = |p: &Project, i: usize| {
        let Layer::Region(r) = &p.layers[i] else {
            panic!()
        };
        r.tornado.as_ref().unwrap().path.clone().unwrap()
    };
    let path = get_path(&app.project, 0);
    assert_eq!(path.start, 0.);
    let Layer::Region(r) = &before.layers[0] else {
        panic!()
    };
    assert_eq!(path.end, r.end - r.start);
    let t = r.start + path.end * 0.5;
    let expected = path.sample(t - r.start).unwrap().0;
    assert!((expected[0].abs() - 180.).abs() < 1e-7);
    let view = crate::geo::View::new(
        &crate::project::Camera {
            center: [180., 5.],
            zoom: 12.,
            pitch: 30.,
            bearing: 21.,
        },
        [640., 480.],
        false,
    );
    let rect = Rect::from_min_size(Pos2::ZERO, vec2(640., 480.));
    let handles = crate::model_path_edit::grips(&app.project, 0, t, &view, rect);
    let &(_, point) = handles
        .iter()
        .find(|(grip, _)| *grip == crate::model_path_edit::Grip::Midpoint(0))
        .unwrap();
    assert_eq!(
        crate::model_path_edit::at(&app.project, 0, t, &view, rect, point),
        Some(crate::model_path_edit::Grip::Midpoint(0))
    );
    assert!(crate::model_path_edit::edit(
        &mut app.project,
        0,
        t,
        crate::model_path_edit::Edit::Insert(0, [180., 5.01])
    ));
    assert!(crate::model_path_edit::edit(
        &mut app.project,
        0,
        t,
        crate::model_path_edit::Edit::Delete(1)
    ));
    assert!(crate::timeline::split_layer(&mut app.project, 0, t));
    assert_eq!(get_path(&app.project, 1), path);
    assert_eq!(app.project.meta[1].animation_span, Some([r.start, r.end]));
    assert!(app.history.undo(&mut app.project));
    assert_eq!(app.project, before);
    app.project.meta_mut(0).locked = true;
    assert!(!app.begin_layer_path(0));
}

#[test]
fn fire_toolbar_draws_and_edits_its_area() {
    weather_drawing_gestures(crate::weather::Drawing::Single(crate::weather::Kind::Fire));
}

#[test]
fn fire_and_tornado_inspector_changes_follow_undo_and_locks() {
    use crate::weather::{Drawing, Kind};
    let ctx = egui::Context::default();
    let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
    app.project = Project::default();
    let boundary = vec![[-0.01, 0.], [0.01, 0.], [0., 0.01]];
    add_weather_area(&mut app, Drawing::Single(Kind::Fire), boundary.clone());
    let before = app.project.clone();
    weather_inspector_click(&ctx, &mut app, "Keep screen size");
    assert!(
        matches!(&app.project.layers[0],Layer::Region(r) if r.fire.as_ref().unwrap().screen_size)
    );
    assert!(app.history.undo(&mut app.project));
    assert_eq!(app.project, before);
    app.project.meta_mut(0).locked = true;
    weather_inspector_click(&ctx, &mut app, "Keep screen size");
    assert!(
        matches!(&app.project.layers[0],Layer::Region(r) if !r.fire.as_ref().unwrap().screen_size)
    );

    add_weather_area(&mut app, Drawing::Single(Kind::Tornado), boundary);
    let before = app.project.clone();
    weather_inspector_click(&ctx, &mut app, "Eye");
    assert!(
        matches!(&app.project.layers[1],Layer::Region(r) if r.tornado.as_ref().unwrap().mode==crate::tornado::Mode::Eye)
    );
    assert!(app.history.undo(&mut app.project));
    assert_eq!(app.project, before);
    weather_inspector_click(&ctx, &mut app, "Draw curve");
    assert_eq!(app.tool, Tool::Curve);
    app.map_rect = Rect::from_min_size(Pos2::ZERO, vec2(640., 480.));
    app.canvas_rect = app.map_rect;
    app.cam = crate::project::Camera {
        center: [0., 0.],
        zoom: 16.,
        pitch: 0.,
        bearing: 0.,
    };
    app.draft.pen = vec![
        ([-0.001, 0.], vec2(12., 5.)),
        ([0.001, 0.002], vec2(4., 12.)),
    ];
    app.finish_draft();
    let curve = app.project.clone();
    assert!(
        matches!(&curve.layers[1],Layer::Region(r) if r.tornado.as_ref().unwrap().path.as_ref().is_some_and(|p|p.curve.iter().any(|h|*h!=[0.,0.])))
    );
    weather_inspector_click(&ctx, &mut app, "Remove path");
    assert_eq!(app.project, before);
    assert!(app.history.undo(&mut app.project));
    assert_eq!(app.project, curve);
}

#[test]
fn ocean_toolbar_draws_and_edits_its_area() {
    weather_drawing_gestures(crate::weather::Drawing::Single(crate::weather::Kind::Ocean));
}

#[test]
fn river_toolbar_draws_and_edits_its_area() {
    weather_drawing_gestures(crate::weather::Drawing::Single(crate::weather::Kind::River));
}
