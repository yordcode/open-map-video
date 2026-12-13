fn shadow_text_point(shapes: &[egui::epaint::ClippedShape], label: &str) -> Pos2 {
    fn find(shape: &egui::Shape, label: &str) -> Option<Pos2> {
        match shape {
            egui::Shape::Text(text) if text.galley.job.text == label => {
                Some(text.pos + vec2(8., 5.))
            }
            egui::Shape::Vec(shapes) => shapes.iter().find_map(|s| find(s, label)),
            _ => None,
        }
    }
    shapes
        .iter()
        .find_map(|s| find(&s.shape, label))
        .unwrap_or_else(|| panic!("Missing {label}"))
}
#[test]
fn model_shadow_checkboxes_use_project_undo_and_respect_locks() {
    let ctx = egui::Context::default();
    let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
    app.project.layers = vec![Layer::Model(crate::model3d::fixture())];
    app.project.ensure_ids();
    app.sel = Selection::Layer(0);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while !matches!(
        app.model_clip_state(0),
        crate::model_playback::InfoState::Ready(_)
    ) {
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let frame = |app: &mut App, events| {
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(440., 1800.))),
                events,
                ..Default::default()
            },
            |ui| crate::inspector::show(ui, app),
        );
        out.textures_delta.clear();
        out
    };
    let click = |app: &mut App, pos: Pos2| {
        let event = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        frame(app, vec![egui::Event::PointerMoved(pos), event(true)]);
        frame(app, vec![event(false)]);
    };
    let before = app.project.clone();
    let out = frame(&mut app, vec![]);
    assert_eq!(app.project, before);
    click(&mut app, shadow_text_point(&out.shapes, "Cast shadow"));
    let Layer::Model(model) = &app.project.layers[0] else {
        panic!()
    };
    assert!(model.shadows.cast);
    assert!(!model.shadows.contact);
    let after = app.project.clone();
    assert!(app.history.undo(&mut app.project));
    assert_eq!(app.project, before);
    assert!(!app.history.undo(&mut app.project));
    assert!(app.history.redo(&mut app.project));
    assert_eq!(app.project, after);
    let out = frame(&mut app, vec![]);
    click(&mut app, shadow_text_point(&out.shapes, "Contact shadow"));
    let Layer::Model(model) = &app.project.layers[0] else {
        panic!()
    };
    assert!(model.shadows.contact);
    assert!(app.history.undo(&mut app.project));
    assert_eq!(app.project, after);
    app.project.meta[0].locked = true;
    let before = app.project.clone();
    let out = frame(&mut app, vec![]);
    click(&mut app, shadow_text_point(&out.shapes, "Contact shadow"));
    assert_eq!(app.project, before);
}
#[test]
fn shared_shadow_stretch_is_editable_without_illumination_and_undoes_once() {
    // 3D lighting lives with the 3D model's properties, not in Map settings
    let ctx = egui::Context::default();
    ctx.all_styles_mut(|style| style.animation_time = 0.);
    let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
    app.project.layers = vec![Layer::Model(crate::model3d::fixture())];
    app.project.ensure_ids();
    app.sel = Selection::Layer(0);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while !matches!(
        app.model_clip_state(0),
        crate::model_playback::InfoState::Ready(_)
    ) {
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let frame = |app: &mut App, events| {
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(440., 4000.))),
                events,
                ..Default::default()
            },
            |ui| crate::inspector::show(ui, app),
        );
        out.textures_delta.clear();
        out
    };
    let click = |app: &mut App, pos: Pos2| {
        let event = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        frame(app, vec![egui::Event::PointerMoved(pos), event(true)]);
        frame(app, vec![event(false)]);
        frame(app, vec![])
    };
    let before = app.project.clone();
    let out = frame(&mut app, vec![]);
    let out = click(&mut app, shadow_text_point(&out.shapes, "3D lighting"));
    assert_eq!(app.project, before);
    let slider = shadow_text_point(&out.shapes, "Shadow stretch") + vec2(crate::theme::LABEL_WIDTH + 40., 0.);
    click(&mut app, slider);
    assert_ne!(app.project.sun.shadow_stretch, 1.);
    assert!(!app.project.sun.enabled);
    let after = app.project.clone();
    assert!(app.history.undo(&mut app.project));
    assert_eq!(app.project, before);
    assert!(!app.history.undo(&mut app.project));
    assert!(app.history.redo(&mut app.project));
    assert_eq!(app.project, after);
}
