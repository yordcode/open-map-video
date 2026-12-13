#[test]
fn model_attachment_inspector_attaches_keys_freezes_and_undoes_with_locks() {
    let ctx = egui::Context::default();
    crate::inspector::enable_advanced_for_test(&ctx);
    let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
    app.project.layers = vec![
        Layer::Model(crate::model3d::fixture()),
        crate::model_attachment::tests::image_layer([0, 255, 0, 255]),
    ];
    app.project.ensure_ids();
    app.sel = Selection::Layer(1);
    app.playhead = 1.;
    app.map_rect = Rect::from_min_size(Pos2::ZERO, vec2(800., 600.));
    app.canvas_rect = app.map_rect;
    let frame = |app: &mut App, events| {
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(440., 2400.))),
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
    assert_eq!(before, app.project);
    click(
        &mut app,
        shadow_text_point(&out.shapes, "Attach to Model 1"),
    );
    assert!(app.project.meta(1).model_attachment.is_some());
    assert!(app.history.undo(&mut app.project));
    assert_eq!(before, app.project);
    assert!(app.history.redo(&mut app.project));
    let out = frame(&mut app, vec![]);
    assert!(
        !out.shapes.iter().any(
            |s| matches!(&s.shape,egui::Shape::Text(t) if t.galley.job.text=="Fix media to screen")
        ),
        "3D inspector must not offer a screen-placement control that has no effect"
    );
    let attached = app.project.clone();
    click(&mut app, shadow_text_point(&out.shapes, "Add rotation key"));
    assert_eq!(
        app.project
            .meta(1)
            .model_attachment
            .unwrap()
            .settings
            .rotation_keys
            .keys
            .len(),
        1
    );
    assert!(app.history.undo(&mut app.project));
    assert_eq!(app.project, attached);
    app.project.meta_mut(1).locked = true;
    let before = app.project.clone();
    let out = frame(&mut app, vec![]);
    click(&mut app, shadow_text_point(&out.shapes, "Add rotation key"));
    assert_eq!(app.project, before);
    app.project.meta_mut(1).locked = false;
    let out = frame(&mut app, vec![]);
    click(
        &mut app,
        shadow_text_point(&out.shapes, "Detach and freeze 3D placement"),
    );
    assert!(matches!(
        app.project.meta(1).model_attachment.unwrap().source,
        crate::model_attachment::Source::Frozen { .. }
    ));
    assert!(app.history.undo(&mut app.project));
    assert_eq!(app.project, attached);
    app.request_layer_delete(0);
    assert_eq!(app.delete_owner_pending, Some(app.project.meta(0).id));
    // A model deletion modal must not unwrap a footage-only binding.
    let mut out = ctx.run_ui(Default::default(), |ui| {
        app.tracking_delete_window(ui.ctx())
    });
    out.textures_delta.clear();
}

#[test]
fn tracked_model_inspector_attaches_keeps_placement_freezes_and_undoes() {
    let ctx = egui::Context::default();
    let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
    let (project, camera, rect) = crate::model_follow::tests::fixture();
    app.project = project;
    app.cam = camera;
    app.map_rect = rect;
    app.canvas_rect = app.map_rect;
    app.sel = Selection::Layer(1);
    let frame = |app: &mut App, events| {
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(440., 4800.))),
                events,
                ..Default::default()
            },
            |ui| crate::inspector::show(ui, app),
        );
        out.textures_delta.clear();
        out
    };
    let click = |app: &mut App, label| {
        let out = frame(app, vec![]);
        let pos = shadow_text_point(&out.shapes, label);
        for pressed in [true, false] {
            frame(
                app,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    },
                ],
            );
        }
    };
    let unbound = app.project.clone();
    click(&mut app, "Attach, keep placement");
    assert!(
        app.project
            .meta(1)
            .attachment
            .as_ref()
            .unwrap()
            .model_reference
            .is_some()
    );
    assert!(app.history.undo(&mut app.project));
    assert_eq!(app.project, unbound);
    assert!(app.history.redo(&mut app.project));
    app.playhead = 2.;
    click(&mut app, "Follow scale");
    assert!(!app.project.meta(1).attachment.unwrap().follow_scale);
    let attached = app.project.clone();
    click(&mut app, "Detach and freeze transform");
    assert!(app.project.meta(1).attachment.is_none());
    assert!(app.history.undo(&mut app.project));
    assert_eq!(app.project, attached);
}
