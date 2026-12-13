#[test]
fn modern_template_gallery_creates_editable_clip_and_local_copy_with_undo() {
    let ctx = egui::Context::default();
    let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
    app.playhead = 2.;
    let storage = tempfile::tempdir().unwrap();
    app.template_library = crate::templates::Library::open(storage.path().to_owned()).unwrap();
    let original = app.project.clone();
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique("templates_tab"), crate::app::TemplateTab::Motion));
    let frame = |app: &mut App, events| {
        let mut output = ctx.run_ui(
            egui::RawInput {
                events,
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1100., 1100.))),
                ..Default::default()
            },
            |ui| {
                app.map_rect = Rect::from_min_max(pos2(300., 0.), pos2(1100., 1100.));
                app.canvas_rect = app.map_rect;
                app.tool_strip(ui);
                app.templates_window(&ui.ctx().clone());
            },
        );
        output.textures_delta.clear();
        output
    };
    let click = |app: &mut App, label: &str| {
        fn visible(shapes: &[egui::epaint::ClippedShape], label: &str) -> Option<Pos2> {
            fn find(s: &egui::Shape, label: &str) -> Option<Pos2> {
                match s {
                    egui::Shape::Text(t) if t.galley.job.text == label => {
                        Some(t.pos + t.galley.size() * 0.5)
                    }
                    egui::Shape::Vec(group) => group.iter().find_map(|s| find(s, label)),
                    _ => None,
                }
            }
            shapes
                .iter()
                .find_map(|s| find(&s.shape, label).filter(|p| s.clip_rect.contains(*p)))
        }
        if label != crate::theme::icon::LAYOUT {
            // narrow the gallery by search; lowercase so the search field's own text never matches
            let filter = crate::gallery::Filter { query: label.to_lowercase(), category: None };
            ctx.data_mut(|d| d.insert_temp(egui::Id::unique("motion_template_gallery"), filter));
        }
        frame(app, vec![]);
        let out = frame(app, vec![]);
        let pos = visible(&out.shapes, label).unwrap_or_else(|| panic!("Cannot reach {label}"));
        let press = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame(app, vec![egui::Event::PointerMoved(pos), press(true)]);
        frame(app, vec![press(false)]);
    };
    app.set_tool(Tool::TextFx);
    click(&mut app, "Dark metric card");
    let Selection::Layer(i) = app.sel else {
        panic!("gallery did not insert")
    };
    assert_eq!(
        timeline::span(&app.project.layers[i], app.project.duration),
        (2., 7.)
    );
    let inserted = app.project.clone();
    // Template style is a dropdown: open it on the current style, then pick
    let Layer::Template { content, .. } = &app.project.layers[i] else {
        panic!()
    };
    // the layer name field shows the same text above it
    let shown = content.variant.label();
    weather_inspector_click_last(&ctx, &mut app, shown);
    weather_inspector_click(&ctx, &mut app, "Newspaper push-in");
    let Layer::Template { content, .. } = &app.project.layers[i] else {
        panic!()
    };
    assert_eq!(content.variant, crate::templates::Variant::Newspaper);
    app.template_library.name = "Waterfront".into();
    weather_inspector_click(&ctx, &mut app, "Save as my template");
    assert_eq!(app.template_library.items.len(), 1);
    assert!(app.history.undo(&mut app.project));
    assert_eq!(app.project, inserted);
    app.set_tool(Tool::TextFx);
    click(&mut app, "Waterfront");
    assert!(
        matches!(app.project.layers.last(),Some(Layer::Template{content,..}) if content.variant==crate::templates::Variant::Newspaper)
    );
    assert!(app.history.undo(&mut app.project));
    assert_eq!(app.project, inserted);
    assert!(app.history.undo(&mut app.project));
    assert_eq!(app.project, original);
    app.set_tool(Tool::TextFx);
    click(&mut app, "Month");
    let Some(Layer::Template {
        content,
        start,
        end,
        ..
    }) = app.project.layers.last()
    else {
        panic!("month gallery entry")
    };
    assert_eq!(content.roll.kind, crate::templates::roll::Kind::Month);
    assert_eq!(*end - *start, 3.);
    assert_eq!(
        timeline::display_name(&app.project, app.project.layers.len() - 1),
        "Rolling month"
    );
    app.set_tool(Tool::TextFx);
    click(&mut app, "Facebook");
    let Some(Layer::Template {
        content,
        start,
        end,
        ..
    }) = app.project.layers.last()
    else {
        panic!()
    };
    assert_eq!(content.label(), "Facebook comments");
    assert_eq!(*end - *start, 4.);
    for style in crate::templates::subscribe::Style::ALL {
        app.set_tool(Tool::TextFx);
        click(&mut app, style.name());
        let Some(Layer::Template {
            content,
            start,
            end,
            ..
        }) = app.project.layers.last()
        else {
            panic!()
        };
        assert_eq!(content.subscription().unwrap().style, style);
        assert_eq!(*end - *start, 4.);
    }
    for variant in [
        crate::templates::Variant::CompactNotification,
        crate::templates::Variant::PhoneNotification,
    ] {
        app.set_tool(Tool::TextFx);
        click(&mut app, variant.label());
        let Some(Layer::Template {
            content,
            start,
            end,
            ..
        }) = app.project.layers.last()
        else {
            panic!()
        };
        assert_eq!(content.variant, variant);
        assert_eq!(content.notification.as_ref().unwrap().width, 34.);
        assert_eq!(*end - *start, 4.);
    }
    app.set_tool(Tool::TextFx);
    click(&mut app, "Google search box");
    let Some(Layer::Template {
        content,
        start,
        end,
        ..
    }) = app.project.layers.last()
    else {
        panic!()
    };
    assert_eq!(*end - *start, 4.);
    assert_eq!(content.search.as_ref().unwrap().width, 70.);
    let before = app.project.clone();
    weather_inspector_click(&ctx, &mut app, "Multicolor wordmark");
    assert!(
        matches!(app.project.layers.last(),Some(Layer::Template{content,..}) if content.search.as_ref().unwrap().multicolor)
    );
    assert!(app.history.undo(&mut app.project));
    assert_eq!(before, app.project);
    for (named, label) in crate::templates::follow::STYLES {
        app.set_tool(Tool::TextFx);
        click(&mut app, label);
        let Some(Layer::Template {
            content,
            start,
            end,
            ..
        }) = app.project.layers.last()
        else {
            panic!()
        };
        assert_eq!(*end - *start, 4.);
        assert_eq!(content.follow.as_ref().unwrap().show_name, named);
    }
    let before = app.project.clone();
    weather_inspector_click(&ctx, &mut app, "Show the name below");
    assert!(
        matches!(app.project.layers.last(),Some(Layer::Template{content,..}) if content.follow.as_ref().unwrap().show_name)
    );
    assert!(app.history.undo(&mut app.project));
    assert_eq!(before, app.project);
    let Selection::Layer(i) = app.sel else {
        panic!()
    };
    app.project.meta_mut(i).locked = true;
    let locked = app.project.clone();
    weather_inspector_click(&ctx, &mut app, "Show the name below");
    assert_eq!(app.project, locked);
    for (compact, label) in crate::templates::facebook::STYLES {
        app.set_tool(Tool::TextFx);
        click(&mut app, label);
        assert!(
            matches!(app.project.layers.last(),Some(Layer::Template{content,start,end,..}) if end-start==4. && content.facebook.as_ref().unwrap().compact==compact)
        );
    }
    let before = app.project.clone();
    weather_inspector_click(&ctx, &mut app, "Full page header");
    assert!(
        matches!(app.project.layers.last(),Some(Layer::Template{content,..}) if !content.facebook.as_ref().unwrap().compact)
    );
    assert!(app.history.undo(&mut app.project));
    assert_eq!(before, app.project);
    let Selection::Layer(i) = app.sel else {
        panic!()
    };
    app.project.meta_mut(i).locked = true;
    let locked = app.project.clone();
    weather_inspector_click(&ctx, &mut app, "Full page header");
    assert_eq!(locked, app.project);
    for style in crate::templates::website::Style::ALL {
        app.set_tool(Tool::TextFx);
        click(&mut app, style.label());
        assert!(
            matches!(app.project.layers.last(), Some(Layer::Template{content,start,end,..}) if end-start==4. && content.website.as_ref().unwrap().style==style)
        );
    }
    let before = app.project.clone();
    // open the style dropdown, which sits below a name field with the same text
    weather_inspector_click_last(&ctx, &mut app, "Graphite website button");
    weather_inspector_click(&ctx, &mut app, "Gold website button");
    assert!(
        matches!(app.project.layers.last(),Some(Layer::Template{content,..}) if content.website.as_ref().unwrap().style==crate::templates::website::Style::Gold)
    );
    assert!(app.history.undo(&mut app.project));
    assert_eq!(before, app.project);
    for style in crate::templates::history::Style::ALL {
        app.set_tool(Tool::TextFx);
        click(&mut app, style.label());
        assert!(
            matches!(app.project.layers.last(),Some(Layer::Template{content,start,end,..}) if content.history.as_ref().unwrap().style==style && end-start==4.)
        );
    }
    let before = app.project.clone();
    weather_inspector_click_last(&ctx, &mut app, crate::templates::history::Style::Dossier.label());
    weather_inspector_click(&ctx, &mut app, "Archival footage");
    assert!(
        matches!(app.project.layers.last(),Some(Layer::Template{content,..}) if content.history.as_ref().unwrap().style==crate::templates::history::Style::Archival)
    );
    assert!(app.history.undo(&mut app.project));
    assert_eq!(before, app.project);
    for language in crate::templates::clippings::Language::ALL {
        app.set_tool(Tool::TextFx);
        click(&mut app, language.label());
        assert!(
            matches!(app.project.layers.last(),Some(Layer::Template{content,start,end,..}) if content.clippings.as_ref().unwrap().language==language && end-start==4.)
        );
    }
    let before = app.project.clone();
    weather_inspector_click_last(&ctx, &mut app, crate::templates::clippings::Language::Thai.label());
    weather_inspector_click(&ctx, &mut app, "English newspaper montage");
    assert!(
        matches!(app.project.layers.last(),Some(Layer::Template{content,..}) if content.clippings.as_ref().unwrap().language==crate::templates::clippings::Language::English)
    );
    assert!(app.history.undo(&mut app.project));
    assert_eq!(before, app.project);
    for language in crate::templates::clippings::Language::ALL {
        app.set_tool(Tool::TextFx);
        click(
            &mut app,
            crate::templates::newspaper_highlight::label(language),
        );
        assert!(
            matches!(app.project.layers.last(), Some(Layer::Template{content,start,end,..}) if end-start==4. && content.newspaper_highlight.as_ref().unwrap().language==language)
        );
    }
    let before = app.project.clone();
    weather_inspector_click_last(&ctx, &mut app, crate::templates::newspaper_highlight::label(crate::templates::clippings::Language::Thai));
    weather_inspector_click(&ctx, &mut app, "English newspaper highlight");
    assert!(
        matches!(app.project.layers.last(),Some(Layer::Template{content,..}) if content.newspaper_highlight.as_ref().unwrap().language==crate::templates::clippings::Language::English)
    );
    assert!(app.history.undo(&mut app.project));
    assert_eq!(before, app.project);
    for style in crate::templates::money::Style::ALL {
        app.set_tool(Tool::TextFx);
        click(&mut app, style.label());
        assert!(
            matches!(app.project.layers.last(),Some(Layer::Template{content,start,end,..}) if content.money.as_ref().unwrap().style==style && end-start==4.)
        );
    }
    for style in crate::templates::demographics::Style::ALL {
        app.set_tool(Tool::TextFx);
        click(&mut app, style.label());
        assert!(
            matches!(app.project.layers.last(),Some(Layer::Template{content,start,end,..}) if content.demographics.as_ref().unwrap().style==style && end-start==4.)
        );
    }
    let before = app.project.clone();
    weather_inspector_click_last(&ctx, &mut app, crate::templates::demographics::Style::ALL[3].label());
    weather_inspector_click(&ctx, &mut app, "One figure");
    assert!(
        matches!(app.project.layers.last(),Some(Layer::Template{content,..}) if content.demographics.as_ref().unwrap().style==crate::templates::demographics::Style::One)
    );
    assert!(app.history.undo(&mut app.project));
    assert_eq!(app.project, before);
    app.set_tool(Tool::TextFx);
    click(&mut app, "Phone Chat");
    let last = app.project.layers.len() - 1;
    let before = app.project.clone();
    weather_inspector_click(&ctx, &mut app, "Add a message");
    assert!(
        matches!(&app.project.layers[last],Layer::Template{content,start,end,..} if end-start==4. && content.phone_chat.as_ref().unwrap().messages.len()==5)
    );
    assert!(app.history.undo(&mut app.project));
    assert_eq!(before, app.project);
    weather_inspector_click(&ctx, &mut app, "Them");
    assert!(
        matches!(&app.project.layers[last],Layer::Template{content,..} if content.phone_chat.as_ref().unwrap().messages[0].mine)
    );
    assert!(app.history.undo(&mut app.project));
    assert_eq!(app.project, before);
    for platform in crate::templates::profiles::Platform::ALL {
        app.set_tool(Tool::TextFx);
        click(&mut app, platform.label());
        assert!(
            matches!(app.project.layers.last(),Some(Layer::Template{content,start,end,..}) if end-start==4. && content.profile.as_ref().unwrap().platform==platform)
        );
    }
    let before = app.project.clone();
    weather_inspector_click(&ctx, &mut app, "Count up from zero");
    assert!(
        matches!(app.project.layers.last(),Some(Layer::Template{content,..}) if !content.profile.as_ref().unwrap().counter)
    );
    assert!(app.history.undo(&mut app.project));
    assert_eq!(before, app.project);
}

#[test]
fn rolling_template_editor_changes_mode_language_and_supports_locked_clips() {
    use crate::templates::{Scene, Variant, roll::Kind};
    let ctx = egui::Context::default();
    let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
    app.playhead = 1.;
    app.add_layer(
        Scene {
            variant: Variant::Rolling,
            ..Default::default()
        }
        .layer(),
    );
    let Selection::Layer(i) = app.sel else {
        panic!()
    };
    assert_eq!(
        timeline::span(&app.project.layers[i], app.project.duration),
        (1., 4.)
    );
    weather_inspector_click(&ctx, &mut app, "Weekday");
    weather_inspector_click(&ctx, &mut app, "English");
    let Layer::Template { content, .. } = &app.project.layers[i] else {
        panic!()
    };
    assert_eq!(content.roll.kind, Kind::Weekday);
    assert!(content.roll.english);
    let before = app.project.clone();
    weather_inspector_click(&ctx, &mut app, "Month");
    assert!(app.history.undo(&mut app.project));
    assert_eq!(before, app.project);
    app.project.meta_mut(i).locked = true;
    let locked = app.project.clone();
    weather_inspector_click(&ctx, &mut app, "Month");
    assert_eq!(app.project, locked);
}

#[test]
fn comment_editor_pastes_people_and_preserves_badges_faces_undo_and_locks() {
    use crate::templates::{
        Scene, Variant,
        comments::{Comments, Layout, Platform},
    };
    let ctx = egui::Context::default();
    let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
    let mut list = Comments::default();
    list.people.truncate(1);
    app.add_layer(
        Scene {
            variant: Variant::Comments,
            comments: Some(list),
            ..Default::default()
        }
        .layer(),
    );
    let Selection::Layer(i) = app.sel else {
        panic!()
    };
    let data = |app: &App| match &app.project.layers[i] {
        Layer::Template { content, .. } => content.comments.clone().unwrap(),
        _ => panic!(),
    };
    let frame = |app: &mut App, events| {
        let mut out = ctx.run_ui(
            egui::RawInput {
                events,
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(390., 1400.))),
                ..Default::default()
            },
            |ui| crate::inspector::show(ui, app),
        );
        out.textures_delta.clear();
        out
    };
    let click = |app: &mut App, label: &str| {
        let out = frame(app, vec![]);
        let pos = shadow_text_point(&out.shapes, label);
        let press = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame(app, vec![egui::Event::PointerMoved(pos), press(true)]);
        frame(app, vec![press(false)]);
    };
    click(&mut app, "YouTube");
    click(&mut app, "Stacked");
    click(&mut app, "Verified");
    assert_eq!(data(&app).platform, Platform::YouTube);
    assert_eq!(data(&app).layout, Layout::Stacked);
    let original = app.project.clone();
    let person = data(&app).people.remove(0);
    assert!(person.verified);
    click(&mut app, "Paste a list");
    click(&mut app, &format!("{} | {}", person.name, person.body));
    let select_all = egui::Event::Key {
        key: egui::Key::A,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::COMMAND,
    };
    frame(
        &mut app,
        vec![
            select_all,
            egui::Event::Paste(format!(
                "{} | New text\nSam\tRoad opens Friday",
                person.name
            )),
        ],
    );
    click(&mut app, "Apply list");
    let pasted = data(&app);
    assert_eq!(pasted.people.len(), 2);
    assert_eq!(pasted.people[1].name, "Sam");
    assert!(pasted.people[0].verified);
    assert_eq!(pasted.people[0].seed, person.seed);
    assert_eq!(pasted.people[0].body, "New text");
    assert!(app.history.undo(&mut app.project));
    assert_eq!(app.project, original);
    click(&mut app, "Reroll all faces");
    assert_ne!(data(&app).people[0].seed, person.seed);
    click(&mut app, "Add a person");
    assert_eq!(data(&app).people.len(), 2);
    click(&mut app, "Remove");
    assert_eq!(data(&app).people.len(), 1);
    app.project.meta_mut(i).locked = true;
    let locked = app.project.clone();
    click(&mut app, "Facebook");
    assert_eq!(app.project, locked);
}

#[test]
fn subscribe_inspector_edits_bell_and_keyed_position_and_undo() {
    use crate::templates::{
        Scene, Variant,
        subscribe::{Card, Style},
    };
    let ctx = egui::Context::default();
    crate::inspector::enable_advanced_for_test(&ctx);
    let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
    app.playhead = 1.;
    app.add_layer(
        Scene {
            variant: Variant::Subscribe,
            subscribe: Some(Card::default()),
            ..Default::default()
        }
        .layer(),
    );
    let Selection::Layer(i) = app.sel else {
        panic!()
    };
    app.playhead = 2.;
    let get = |a: &App| {
        let Layer::Template { content, .. } = &a.project.layers[i] else {
            panic!()
        };
        content.subscribe.clone().unwrap()
    };
    let run = |app: &mut App, events| {
        let mut out = ctx.run_ui(
            egui::RawInput {
                events,
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(460., 1900.))),
                ..Default::default()
            },
            |ui| crate::inspector::show(ui, app),
        );
        out.textures_delta.clear();
        out
    };
    let click = |app: &mut App, label: &str| {
        let out = run(app, vec![]);
        let pos = shadow_text_point(&out.shapes, label);
        let press = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        run(app, vec![egui::Event::PointerMoved(pos), press(true)]);
        run(app, vec![press(false)]);
    };
    // the style dropdown opens on its current value
    let shown = get(&app).style.name();
    click(&mut app, shown);
    click(&mut app, "Channel card + bell");
    assert!(get(&app).bell);
    click(&mut app, "Channel card + bell");
    click(&mut app, "Thai card");
    assert_eq!(get(&app).style, Style::Thai);
    assert_eq!(get(&app).after, "ติดตามแล้ว");
    let before = app.project.clone();
    click(&mut app, crate::theme::icon::DIAMOND);
    assert_eq!(get(&app).tracks.x.keys[0].time, 0.25);
    assert!(app.history.undo(&mut app.project));
    assert_eq!(app.project, before);
    click(&mut app, "Play click sounds");
    assert!(!get(&app).sound);
    click(&mut app, "Fade out at the end");
    assert!(!get(&app).fade);
    // Drag the inspector's end time and check that the click, bell and keys
    // now use the new duration. A subsequent split must retain that clock.
    let out = run(&mut app, vec![]);
    let end_value = shadow_text_point(&out.shapes, "5.0");
    let stop = end_value + vec2(18., 0.);
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    run(
        &mut app,
        vec![
            egui::Event::PointerMoved(end_value),
            button(end_value, true),
        ],
    );
    run(&mut app, vec![egui::Event::PointerMoved(stop)]);
    run(&mut app, vec![button(stop, false)]);
    let (start, end) = timeline::span(&app.project.layers[i], app.project.duration);
    assert!(end > 5., "End time was {end}");
    assert_eq!(app.project.meta(i).animation_span, None);
    let mut cut = app.project.clone();
    assert!(timeline::split_layer(&mut cut, i, 3.));
    assert_eq!(cut.meta(i).animation_span, Some([start, end]));
    assert_eq!(cut.meta(i + 1).animation_span, Some([start, end]));
    app.project.meta_mut(i).locked = true;
    let locked = app.project.clone();
    click(&mut app, "Show bell button");
    assert_eq!(app.project, locked);
}

#[test]
fn phone_notification_inspector_toggles_stack_frame_status_and_position_key() {
    use crate::templates::{Scene, Variant, notification::Notice};
    let ctx = egui::Context::default();
    crate::inspector::enable_advanced_for_test(&ctx);
    let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
    app.add_layer(
        Scene {
            variant: Variant::PhoneNotification,
            notification: Some(Notice::phone()),
            ..Default::default()
        }
        .layer(),
    );
    let Selection::Layer(i) = app.sel else {
        panic!()
    };
    app.playhead = 2.;
    let run = |app: &mut App, events| {
        let mut out = ctx.run_ui(
            egui::RawInput {
                events,
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(530., 2000.))),
                ..Default::default()
            },
            |ui| crate::inspector::show(ui, app),
        );
        out.textures_delta.clear();
        out
    };
    let click = |app: &mut App, label: &str| {
        let out = run(app, vec![]);
        let pos = shadow_text_point(&out.shapes, label);
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        run(app, vec![egui::Event::PointerMoved(pos), button(true)]);
        run(app, vec![button(false)]);
    };
    let notice = |app: &App| {
        let Layer::Template { content, .. } = &app.project.layers[i] else {
            panic!()
        };
        content.notification.clone().unwrap()
    };
    let shown = notice(&app).emblem.name();
    click(&mut app, shown);
    click(&mut app, "Bank");
    assert_eq!(
        notice(&app).emblem,
        crate::templates::notification::Emblem::Bank
    );
    assert_eq!(notice(&app).icon, [14, 165, 233]);
    click(&mut app, "Stack several cards");
    assert!(notice(&app).stack);
    click(&mut app, "Show status bar");
    assert!(!notice(&app).status);
    click(&mut app, "Light background card");
    assert!(!notice(&app).light);
    click(&mut app, "Show the phone frame");
    assert!(!notice(&app).frame);
    click(&mut app, crate::theme::icon::DIAMOND);
    assert_eq!(notice(&app).tracks.x.keys[0].time, 0.5);
    assert!(app.history.undo(&mut app.project));
    assert!(notice(&app).tracks.x.keys.is_empty());
    app.project.meta_mut(i).locked = true;
    let before = app.project.clone();
    click(&mut app, "Stack several cards");
    assert_eq!(before, app.project);
}

#[test]
fn intro_gallery_selects_both_families_without_mutation_and_inserts_with_undo() {
    use crate::templates::intro::Style;
    let ctx = egui::Context::default();
    let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
    app.playhead = 2.;
    let before = app.project.clone();
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique("templates_tab"), crate::app::TemplateTab::Intros));
    let frame = |app: &mut App, events| {
        let mut out = ctx.run_ui(
            egui::RawInput {
                events,
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1100., 1100.))),
                ..Default::default()
            },
            |ui| {
                app.map_rect = Rect::from_min_max(pos2(300., 0.), pos2(1100., 1100.));
                app.canvas_rect = app.map_rect;
                app.tool_strip(ui);
                app.templates_window(&ui.ctx().clone());
            },
        );
        out.textures_delta.clear();
        out
    };
    let click = |app: &mut App, label| {
        frame(app, vec![]);
        let out = frame(app, vec![]);
        let pos = shadow_text_point(&out.shapes, label);
        let press = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame(app, vec![egui::Event::PointerMoved(pos), press(true)]);
        frame(app, vec![press(false)]);
    };
    app.set_tool(Tool::TextFx);
    assert_eq!(app.tool, Tool::TextFx, "the Templates drawer is open");
    assert!(app.project == before);
    ctx.data_mut(|d| {
        d.insert_temp(
            egui::Id::unique("intro_gallery"),
            crate::gallery::Filter { query: Style::Prism.label().to_lowercase(), category: None },
        )
    });
    click(&mut app, Style::Prism.label());
    let Selection::Layer(i) = app.sel else {
        panic!("intro was not inserted");
    };
    let Layer::Template {
        content,
        start,
        end,
        ..
    } = &app.project.layers[i]
    else {
        panic!("expected an intro layer");
    };
    assert_eq!(content.intro.as_ref().unwrap().style, Style::Prism);
    assert_eq!((*start, *end), (2., 7.));
    let inserted = app.project.clone();
    for _ in 0..3 {
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(300., 900.))),
                ..Default::default()
            },
            |ui| crate::inspector::show(ui, &mut app),
        );
        out.textures_delta.clear();
    }
    let Layer::Template { content: after, .. } = &app.project.layers[i] else {
        panic!();
    };
    let Layer::Template {
        content: original, ..
    } = &inserted.layers[i]
    else {
        panic!();
    };
    assert_eq!(
        after.intro, original.intro,
        "inspecting an intro must not edit it"
    );
    assert!(
        app.project == inserted,
        "viewing the inspector must not add to history"
    );
    assert!(app.history.undo(&mut app.project));
    assert!(app.project == before);
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique("intro_gallery"), crate::gallery::Filter::default()));
    app.set_tool(Tool::TextFx);
    click(&mut app, "Light-line");
    assert!(app.project == before);
    click(&mut app, Style::LocationReveal.label());
    let Selection::Layer(i) = app.sel else {
        panic!("light-line intro was not inserted");
    };
    let Layer::Template {
        content,
        start,
        end,
        ..
    } = &app.project.layers[i]
    else {
        panic!("expected an intro layer");
    };
    assert_eq!(content.intro.as_ref().unwrap().style, Style::LocationReveal);
    assert_eq!((*start, *end), (2., 8.5));
    let mut out = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(320., 1000.))),
            ..Default::default()
        },
        |ui| crate::inspector::show(ui, &mut app),
    );
    out.textures_delta.clear();
    shadow_text_point(&out.shapes, "Line color");
    assert!(!out.shapes.iter().any(|shape| matches!(&shape.shape,
        egui::Shape::Text(text) if text.galley.job.text == "Choose logo…")));
    assert!(app.history.undo(&mut app.project));
    assert!(app.project == before);
}
