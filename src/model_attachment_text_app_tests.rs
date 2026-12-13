#[test]
fn styled_attachment_inspector_attaches_fits_and_freezes_with_undo_and_locks() {
    let ctx = egui::Context::default();
    let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
    app.project.layers = vec![
        Layer::Model(crate::model3d::fixture()),
        Layer::new_title("Title".into(), [0.5, 0.5], 0.),
    ];
    app.project.ensure_ids();
    app.sel = Selection::Layer(1);
    app.playhead = 1.;
    app.map_rect = Rect::from_min_size(Pos2::ZERO, vec2(800., 600.));
    app.canvas_rect = app.map_rect;
    let frame = |app: &mut App, events| {
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(440., 2500.))),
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
    click(
        &mut app,
        shadow_text_point(&out.shapes, "Attach to Model 1"),
    );
    assert!(
        app.project
            .meta(1)
            .model_attachment
            .as_ref()
            .unwrap()
            .settings
            .layout
            .is_some()
    );
    assert!(app.history.undo(&mut app.project));
    assert_eq!(app.project, before);
    assert!(app.history.redo(&mut app.project));
    let attached = app.project.clone();
    let out = frame(&mut app, vec![]);
    click(
        &mut app,
        shadow_text_point(&out.shapes, "Pick surface in preview"),
    );
    assert_eq!(app.surface_pick, Some(app.project.meta(1).id));
    assert_eq!(app.project, attached);
    app.set_tool(Tool::Select);
    if let Layer::Title { text, .. } = &mut app.project.layers[1] {
        *text = "An edited title that needs a new canvas\nAnd another line".into();
    }
    let before = app.project.clone();
    let out = frame(&mut app, vec![]);
    click(
        &mut app,
        shadow_text_point(&out.shapes, "Fit attachment to content"),
    );
    assert_ne!(
        app.project
            .meta(1)
            .model_attachment
            .as_ref()
            .unwrap()
            .settings
            .layout,
        before
            .meta(1)
            .model_attachment
            .as_ref()
            .unwrap()
            .settings
            .layout
    );
    assert!(app.history.undo(&mut app.project));
    assert_eq!(app.project, before);
    app.project.meta_mut(1).locked = true;
    let before = app.project.clone();
    let out = frame(&mut app, vec![]);
    click(
        &mut app,
        shadow_text_point(&out.shapes, "Fit attachment to content"),
    );
    assert_eq!(app.project, before);
    app.project.meta_mut(1).locked = false;
    let out = frame(&mut app, vec![]);
    let before = app.project.clone();
    click(
        &mut app,
        shadow_text_point(&out.shapes, "Detach and freeze 3D placement"),
    );
    assert!(matches!(
        app.project.meta(1).model_attachment.unwrap().source,
        crate::model_attachment::Source::Frozen { .. }
    ));
    assert!(app.history.undo(&mut app.project));
    assert_eq!(app.project, before);
    assert!(
        app.object_bounds(&app.view(app.map_rect), app.map_rect)
            .is_none()
    );
    assert!(!app.grabs_selected(&app.view(app.map_rect), app.map_rect, app.map_rect.center()));
}

#[test]
fn surface_pick_click_misses_retries_and_undoes_off_center_mount() {
    let ctx = egui::Context::default();
    let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
    let mut model = crate::model3d::fixture();
    model.rotation = [-90., 0., 0.];
    model.elevation = 25.;
    app.project.layers = vec![
        Layer::Model(model),
        Layer::new_title("Test".into(), [0.5, 0.5], 0.),
    ];
    app.project.ensure_ids();
    app.sel = Selection::Layer(1);
    app.cam = Camera {
        center: [0., 0.],
        zoom: 17.,
        bearing: 0.,
        pitch: 0.,
    };
    app.playhead = 1.;
    crate::model_attachment::attach(&mut app.project, 1, 0, 1.).unwrap();
    let rect = Rect::from_min_size(egui::pos2(40., 32.), vec2(640., 480.));
    let before = app.project.clone();
    let frame = |app: &mut App, events| {
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800., 600.))),
                events,
                ..Default::default()
            },
            |ui| {
                app.keys(&ctx);
                let Layer::Model(model) = &app.project.layers[0] else {
                    panic!()
                };
                let view = app.view(rect);
                app.tex.models.prune(&app.project, 1.);
                app.tex
                    .models
                    .paint(
                        0,
                        ui.painter(),
                        rect,
                        &view,
                        model,
                        Some(eframe::egui_wgpu::wgpu::TextureFormat::Rgba8Unorm),
                    )
                    .unwrap();
                let response = ui.interact(
                    rect,
                    egui::Id::unique("attachment-pick"),
                    egui::Sense::click_and_drag(),
                );
                app.map_input(ui, &response, rect);
            },
        );
        out.textures_delta.clear();
    };
    let click = |app: &mut App, p| {
        frame(app, vec![egui::Event::PointerMoved(p)]);
        for pressed in [true, false] {
            frame(
                app,
                vec![egui::Event::PointerButton {
                    pos: p,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                }],
            );
        }
    };
    app.begin_surface_pick(1);
    frame(&mut app, vec![]);
    click(&mut app, rect.min + vec2(20., 30.));
    assert_eq!(app.project, before);
    assert!(app.surface_pick.is_some());
    frame(
        &mut app,
        vec![egui::Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Default::default(),
        }],
    );
    assert!(app.surface_pick.is_none());
    app.begin_surface_pick(1);
    let pointer = rect.center() + vec2(9., -19.);
    click(&mut app, pointer);
    let crate::model_attachment::Source::Model {
        mount: crate::model_attachment::Mount::Surface(anchor),
        ..
    } = app.project.meta(1).model_attachment.unwrap().source
    else {
        panic!("{}", app.status)
    };
    let [a, b, c] = anchor.weights;
    // The fixture triangle has corners (-1,0), (1,0), and (0,2) in its XY plane.
    let Layer::Model(model) = &app.project.layers[0] else {
        panic!()
    };
    let clip = model.matrix(&app.view(rect)).unwrap() * glam::DVec4::new(b - a, 2. * c, 0., 1.);
    let projected = rect.center()
        + vec2(
            (clip.x / clip.w) as f32 * rect.width() / 2.,
            -(clip.y / clip.w) as f32 * rect.height() / 2.,
        );
    assert!(
        projected.distance(pointer) < 0.1,
        "{projected:?} vs {pointer:?}"
    );
    assert!(app.surface_pick.is_none());
    assert!(app.history.undo(&mut app.project));
    assert_eq!(app.project, before);
    assert!(!app.history.undo(&mut app.project));
}

#[test]
fn viewport_selects_visible_model_surface_through_overlap_and_map_depth() {
    let ctx = egui::Context::default();
    let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
    let mut far = crate::model3d::fixture();
    far.rotation = [-90., 0., 0.];
    far.elevation = 25.;
    let mut near = far.clone();
    near.elevation = 75.;
    app.project.layers = vec![Layer::Model(near), Layer::Model(far)];
    app.project.ensure_ids();
    app.cam = Camera {
        center: [0., 0.],
        zoom: 17.,
        bearing: 0.,
        pitch: 0.,
    };
    app.playhead = 1.;
    let rect = Rect::from_min_size(egui::pos2(40., 32.), vec2(640., 480.));
    let view = app.view(rect);
    let warm = |app: &mut App| {
        let mut out = ctx.run_pass(
            egui::RawInput {
                screen_rect: Some(rect),
                ..Default::default()
            },
            |ctx| {
                let p = ctx.layer_painter(egui::LayerId::background());
                app.tex.models.prune(&app.project, 1.);
                for (i, layer) in app.project.layers.iter().enumerate() {
                    if let Layer::Model(m) = layer {
                        app.tex
                            .models
                            .paint(
                                i as u64,
                                &p,
                                rect,
                                &view,
                                m,
                                Some(eframe::egui_wgpu::wgpu::TextureFormat::Rgba8Unorm),
                            )
                            .unwrap();
                    }
                }
            },
        );
        out.textures_delta.clear();
    };
    warm(&mut app);
    let at = rect.center() + vec2(1., -20.);
    assert_eq!(
        app.pick(&view, rect, at),
        Some(0),
        "near model wins over layer order"
    );
    let Layer::Model(front) = &app.project.layers[0] else {
        panic!()
    };
    let bounds = app.tex.models.hit_rect(0, rect, &view, front).unwrap();
    assert_eq!(
        app.pick(&view, rect, bounds.left_top() + vec2(2., 2.)),
        None,
        "empty corner of bounding box"
    );
    app.project
        .layers
        .push(Layer::new_title("Attached".into(), [0.5, 0.5], 0.));
    app.project.ensure_ids();
    crate::model_attachment::attach(&mut app.project, 2, 1, 1.).unwrap();
    let before = app.project.clone();
    let blocked = app
        .mount_at(
            2,
            rect,
            crate::model_attachment::SurfacePick::VisibleAt(at),
            1.,
        )
        .unwrap_err();
    assert!(blocked.to_string().contains("Another model"), "{blocked}");
    assert_eq!(app.project, before);
    app.project.meta_mut(0).locked = true;
    assert_eq!(app.pick(&view, rect, at), None);
    app.project.meta_mut(0).hidden = true;
    assert_eq!(app.pick(&view, rect, at), Some(1));
    app.mount_at(
        2,
        rect,
        crate::model_attachment::SurfacePick::VisibleAt(at),
        1.,
    )
    .unwrap();
    // A 2D text layer is painted above the model even if it is earlier in the layer list.
    app.project.layers[0] = Layer::new_title("In front".into(), [0.5, 0.5], 0.);
    app.project.meta_mut(0).hidden = false;
    app.project.meta_mut(0).locked = false;
    app.tex
        .title_hits
        .push((0, Rect::from_center_size(at, vec2(12., 12.))));
    assert_eq!(app.pick(&view, rect, at), Some(0));
    app.tex.title_hits.clear();
    let Layer::Model(back) = &mut app.project.layers[1] else {
        panic!()
    };
    back.elevation = -25.;
    assert_eq!(app.pick(&view, rect, at), None, "model under visible map");
    app.project.background.map = false;
    assert_eq!(
        app.pick(&view, rect, at),
        Some(1),
        "hidden map does not occlude"
    );
}

impl App {
    /// Feed a click through Select with the same resident textures used by the GPU fixture.
    pub(crate) fn select_rendered_pixel(
        project: &Project,
        textures: &mut TileTextures,
        camera: Camera,
        rect: Rect,
        point: Pos2,
    ) -> Selection {
        let ctx = egui::Context::default();
        let mut app = Self::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        app.project = project.clone();
        app.cam = camera;
        app.playhead = 1.;
        app.map_rect = rect;
        app.canvas_rect = app.map_rect;
        app.set_tool(Tool::Select);
        std::mem::swap(textures, &mut app.tex);
        let mut send = |events| {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(rect),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let response = ui.interact(
                        rect,
                        egui::Id::unique("select rendered panel"),
                        egui::Sense::click_and_drag(),
                    );
                    app.map_input(ui, &response, rect);
                },
            );
            out.textures_delta.clear();
        };
        send(vec![]);
        send(vec![egui::Event::PointerMoved(point)]);
        for pressed in [true, false] {
            send(vec![egui::Event::PointerButton {
                pos: point,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            }]);
        }
        std::mem::swap(textures, &mut app.tex);
        assert_eq!(&app.project, project);
        app.sel
    }
}
