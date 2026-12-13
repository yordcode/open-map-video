//! Right-hand inspector: camera stop, region, other layers, or the project's map when nothing is selected.
//! Every edit lands in history: one undo step per interaction, closed when no button is held and no field has focus.
use crate::anim::map_at;
use crate::app::App;
use crate::geo::fit_bounds;
use crate::import::import_icon;
use crate::project::{
    ArrowFx, ArrowStyle, CalloutAnim, CalloutGroup, CalloutStyle, CameraStop, CapShape, CardTheme,
    ChartAnim, ChartKind, Dot, Ease, ExitFx, IconKind, Layer, Leader, LineCap, LineStyle,
    MARKER_ICONS, MapStyle, MarkerAnim, MarkerExit, MotionBlur, OverlayAnim, POPUP_PINS, Placement,
    PopAnim, Project, Region, RegionFx, RouteExit, RouteFx, RouteIcon, SWATCHES, TextAlign,
    TextAnim, TextCase, TextStyle,
};
use crate::theme::{choice, group, group_wrap, section};
use crate::timeline::Selection;
use base64::Engine as _;
use eframe::egui::{
    self, Color32, DragValue, Id, RichText, Sense, Slider, SliderClamping, TextEdit, TextureId, Ui,
    vec2,
};
use std::hash::{Hash, Hasher};

/// Which entrance and exit a layer uses; a change starts a preview.
fn effect_keys(l: &Layer) -> (String, String) {
    match l {
        Layer::Route { effect, exit, .. } => (format!("{effect:?}"), format!("{exit:?}")),
        Layer::Model(_) => (String::new(), String::new()),
        Layer::Region(r) => (
            format!(
                "{:?}:{}",
                r.effect,
                crate::region_block::Style::of(r.effect, &r.controls).is_some()
                    || r.controls.active_burning_edge(r.effect).is_some()
                    || crate::region::uses_independent_entrance(r)
                    || crate::region_extrude::active(r).is_some()
            ),
            format!("{:?}", r.exit),
        ),
        Layer::Popup {
            anim,
            theme,
            pin,
            collapsed,
            ..
        } => (format!("{anim:?}{theme:?}{pin}{collapsed}"), String::new()),
        Layer::Overlay { anim, .. } => (format!("{anim:?}"), String::new()),
        Layer::Marker {
            anim,
            exit,
            fade_out,
            ..
        } => (
            format!("{anim:?}"),
            format!("{:?}", MarkerExit::resolve(*exit, *fade_out)),
        ),
        Layer::Title { anim, .. } => (format!("{anim:?}"), String::new()),
        Layer::Callout { anim, style, .. } => (format!("{anim:?}{style:?}"), String::new()),
        Layer::Template { .. } => (String::new(), String::new()),
        Layer::Chart {
            anim, chart_type, ..
        } => (format!("{anim:?}{chart_type:?}"), String::new()),
        Layer::Arrow { effect, style, .. } => (format!("{effect:?}{style:?}"), String::new()),
        Layer::TextFx { style, .. } => (format!("{style:?}"), String::new()),
    }
}

pub fn show(ui: &mut Ui, app: &mut App) {
    let mut before = app.project.clone();
    let sel_layer = match app.sel {
        Selection::Layer(i) => app.project.layers.get(i).map(|l| (i, effect_keys(l))),
        _ => None,
    };
    // Each selection owns its scroll position. Avoid carrying a long inspector’s offset into another tool.
    let panel = match app.sel {
        Selection::Layer(i) if i < app.project.layers.len() => Id::unique(("layer", app.project.meta.get(i).map(|m| m.id), i)),
        Selection::Stop(i) => Id::unique(("stop", i)),
        Selection::Audio(i) => Id::unique(("audio", i)),
        Selection::Flag(i) => Id::unique(("flag", i)),
        Selection::Batch => Id::unique("batch"),
        _ => Id::unique(("project", std::mem::discriminant(&app.tool))),
    };
    egui::ScrollArea::vertical().id_salt(panel).show(ui, |ui| {
        match app.sel {
            Selection::Stop(i) if i < app.project.stops.len() => stop(ui, app, i),
            Selection::Layer(i) if matches!(app.project.layers.get(i), Some(Layer::Region(r)) if r.surface.is_some()) => surface_region(ui,app,i),
            Selection::Layer(i) if matches!(app.project.layers.get(i),Some(Layer::Region(r)) if r.weather_kind().is_some()) => {
                ui.add_enabled_ui(!app.project.locked(i),|ui|weather_area(ui,app,i));
                if let Some(Layer::Region(r))=app.project.layers.get(i) && let Some(lightning)=&r.lightning {
                    let origin=app.project.meta.get(i).and_then(|m|m.animation_span).map_or(r.start,|s|s[0]);
                    let cue=lightning.preview_window(origin,[r.start,r.end],app.playhead).filter(|_|!app.project.hidden(i));
                    if ui.add_enabled(cue.is_some(),egui::Button::new("Test bolt")).on_hover_text("Preview a scheduled strike in this clip").on_disabled_hover_text("This clip contains no visible strike").clicked() && let Some([start,end])=cue {
                        app.playhead=start;app.playing=true;app.preview_until=Some(end);
                    }
                }
            }
            Selection::Layer(i) if matches!(app.project.layers.get(i), Some(Layer::Region(_))) => region(ui, app, i),
            Selection::Layer(i) if i < app.project.layers.len() => {let enabled=!(app.project.locked(i) && app.project.meta(i).model_attachment.is_some());ui.add_enabled_ui(enabled,|ui|layer(ui, app, i));},
            Selection::Audio(k) if k < app.project.audio.len() => {
                ui.heading("Audio clip");
                if let Some(probe) = audio(ui, &mut app.project.audio, app.project.duration, Some(k)) {
                    app.probe_audio(probe);
                }
            }
            Selection::Flag(k) if k < app.project.flags.len() => {
                ui.heading("Flag");
                let dur = app.project.duration;
                crate::theme::labeled(ui, "Time (s)", |ui| ui.add(DragValue::new(&mut app.project.flags[k]).range(0.0..=dur).speed(0.1).fixed_decimals(1)));
            }
            Selection::Batch => {
                ui.heading(format!("{} clips selected", app.tl.batch_len()));
            }
            _ => {
                if matches!(app.tool, crate::app::Tool::Select | crate::app::Tool::Pan) {
                    project(ui, app);
                } else {
                    tool_defaults(ui, app);
                }
            }
        }
        if let Selection::Layer(index) = app.sel
            && matches!(app.project.layers.get(index), Some(Layer::Region(r)) if r.surface.is_none())
        {
            let locked = app.project.locked(index);
            if let Some(drawing) = ui.add_enabled_ui(!locked, area_weather).inner {
                app.add_area_weather(index, drawing);
                before = app.project.clone();
            }
        }
        if let Selection::Layer(index) = app.sel
            && matches!(app.project.layers.get(index), Some(Layer::Model(_)))
            && ui.add_enabled(!app.project.locked(index), egui::Button::new("Draw surface region")).clicked()
            && let Err(error) = app.begin_surface_region(index, None)
        {
            app.status = error.to_string();
        }
        if let Selection::Layer(index)=app.sel {crate::model_attachment::inspector(ui,app,index);crate::tracking::binding_inspector(ui,app,index);crate::footage_region::geometry_controls(ui,app,index);}
        if let Selection::Layer(index)=app.sel && app.project.meta(index).model_attachment.is_none() {
            let busy=app.motion_job.as_ref().is_some_and(|job|matches!(&app.project.layers[index],Layer::Overlay {media,..} if media.video.as_ref().is_some_and(|video|video.asset_id==job.asset)));
            if let Some(time)=ui.add_enabled_ui(!busy,|ui|crate::tracking::inspector(ui,&mut app.project,index,app.playhead)).inner {app.playhead=time;app.playing=false;}
            crate::motion_analysis::inspector(ui,app,index);
            crate::footage_region::video_controls(ui,app,index);
        }
        if let Selection::Layer(index)=app.sel && let Some(source)=app.project.meta(index).source {
            section(ui,"Data source");ui.label(source.provider);
            if !source.year.is_empty() {ui.label(format!("Source year: {}",source.year));}
            if !source.license.is_empty() {ui.label(source.license);}
            if source.url.starts_with("https://") || source.url.starts_with("http://") {ui.hyperlink_to("Source details",source.url);}
        }
        if let Selection::Layer(index) = app.sel
            && let Some(layer) = app.project.layers.get(index)
            && !matches!(layer, Layer::Region(r) if r.surface.is_some() || r.weather_kind().is_some())
        {
            ui.add_space(10.0);
            let delete = egui::Button::new(RichText::new("Delete layer").color(ui.visuals().error_fg_color));
            if ui.add_enabled(!app.project.locked(index), delete)
                .on_disabled_hover_text("Unlock this layer first.").clicked()
            {
                app.request_layer_delete(index);
            }
        }
    });
    // picking an effect plays just that part, so it can be seen without scrubbing
    if let Some((i, (enter0, exit0))) = sel_layer
        && let Some(l) = app.project.layers.get(i)
    {
        let (enter1, exit1) = effect_keys(l);
        let (s, e) = crate::timeline::span(l, app.project.duration);
        let (mut enter, mut exit) = crate::app::entrance_exit(l);
        if let Layer::Title { anim, .. } = l
            && let Some(timing) = app
                .project
                .meta
                .get(i)
                .and_then(|meta| meta.timing.as_ref())
        {
            let scale = if timing.fit {
                (e - s) / timing.duration(1.)
            } else {
                1.
            };
            enter = if *anim == TextAnim::None {
                0.
            } else {
                timing.entrance * scale
            };
            exit = if timing.animate_out {
                timing.exit * scale
            } else {
                0.
            };
        }
        let old_span = crate::timeline::span(&before.layers[i], before.duration);
        if old_span != (s, e)
            && !crate::templates::retimes_intact(l, &app.project.meta(i))
            && (!app.project.meta(i).motion.is_empty()
                || matches!(l, Layer::Template { .. })
                || matches!(l, Layer::Chart {chart_type,..} if chart_type.diagram_ratio().is_some()))
        {
            app.project
                .meta_mut(i)
                .resize_animation_span([old_span.0, old_span.1], [s, e]);
        }
        let range = if enter1 != enter0 {
            Some((s, (s + enter + 0.6).min(e)))
        } else if exit1 != exit0 {
            Some(((e - exit - 0.6).max(s), e))
        } else {
            None
        };
        if let Some((from, to)) = range {
            (app.playhead, app.playing, app.preview_until) = (from, true, Some(to));
        }
    }
    if app.project != before && app.insp_before.is_none() {
        app.insp_before = Some(before);
    }
    let busy = ui.input(|i| i.pointer.any_down()) || ui.ctx().egui_wants_keyboard_input();
    if !busy
        && let Some(b) = app.insp_before.take()
        && b != app.project
    {
        app.history.commit(b);
    }
}

// ---------------------------------------------------------------- sections

/// Style for the next layer the active placing tool makes.
fn tool_defaults(ui: &mut Ui, app: &mut App) {
    use crate::app::Tool;
    let title = match app.tool {
        Tool::Route | Tool::Draw | Tool::Curve => "Line defaults",
        Tool::Region(_) => "Area defaults",
        Tool::Marker => "Pin defaults",
        Tool::Title => "Text defaults",
        Tool::Arrow => "Arrow defaults",
        Tool::Chart => "Chart defaults",
        Tool::Callout => "Callout defaults",
        Tool::TextFx => "Template defaults",
        Tool::Popup => "Pop-up defaults",
        Tool::Overlay => "Overlay defaults",
        Tool::Amenity => "Icon defaults",
        Tool::Select | Tool::Pan => return,
    };
    ui.heading(title);
    let before = app.tool_defaults.clone();
    let d = &mut app.tool_defaults;
    let colour = |ui: &mut Ui, label: &str, c: &mut [u8; 4]| {
        crate::theme::labeled(ui, label, |ui| crate::color_picker::button(ui, c, true));
    };
    let slider = |ui: &mut Ui, label: &str, v: &mut f32, range: std::ops::RangeInclusive<f32>| {
        crate::theme::labeled(ui, label, |ui| ui.add(Slider::new(v, range)));
    };
    match app.tool {
        Tool::Route | Tool::Draw | Tool::Curve => {
            colour(ui, "Colour", &mut d.line);
            slider(ui, "Width", &mut d.line_width, 1.0..=40.0);
        }
        Tool::Region(_) => {
            colour(ui, "Fill", &mut d.fill);
            colour(ui, "Border", &mut d.border);
        }
        Tool::Marker => {
            colour(ui, "Colour", &mut d.pin);
            slider(ui, "Size", &mut d.pin_size, 10.0..=120.0);
        }
        Tool::Amenity => slider(ui, "Size", &mut d.pin_size, 10.0..=120.0),
        Tool::Title => {
            colour(ui, "Colour", &mut d.text);
            slider(ui, "Size", &mut d.text_size, 8.0..=200.0);
        }
        Tool::Arrow => {
            colour(ui, "Colour", &mut d.arrow);
            slider(ui, "Width", &mut d.arrow_width, 1.0..=30.0);
        }
        Tool::Chart => {
            colour(ui, "Series 1", &mut d.chart[0]);
            colour(ui, "Series 2", &mut d.chart[1]);
            ui.checkbox(&mut d.chart_values, "Show values");
        }
        Tool::Callout => {
            let name = crate::project::CALLOUTS[app.callout_preset.unwrap_or(1)].name;
            crate::theme::labeled(ui, "Style", |ui| ui.label(name));
            if ui.button("Change style…").clicked() {
                app.callout_preset = None;
            }
            slider(ui, "Text size", &mut d.callout_size, 10.0..=120.0);
        }
        Tool::TextFx => {}
        Tool::Popup => slider(ui, "Card width", &mut d.popup_width, 160.0..=900.0),
        Tool::Overlay => slider(ui, "Opacity", &mut d.overlay_opacity, 0.0..=1.0),
        Tool::Select | Tool::Pan => {}
    }
    if app.tool_defaults != before
        && let Some(path) = &app.tool_defaults_path
        && let Err(error) = app.tool_defaults.save(path)
    {
        app.status = format!("Could not save tool defaults: {error:#}");
    }
}

fn project(ui: &mut Ui, app: &mut App) {
    ui.heading("Project");
    let place = egui::ComboBox::from_id_salt("project-place")
        .selected_text(format!("{}  Find a place", crate::theme::icon::SEARCH))
        .width(ui.available_width())
        .show_ui(ui, |ui| {
            let options: Vec<_> = crate::regional_places::label_places(crate::project::AtlasLabels::Bilingual)
                .map(|(name, point)| (Some(point), name)).collect();
            let mut target = None;
            crate::theme::searchable_options(ui, "places", &mut target, &options);
            if let Some(point) = target {
                app.playing = false;
                app.cam.center = point;
                app.cam.zoom = app.cam.zoom.max(8.0);
                ui.close();
            }
        });
    place.response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, "Find a place"));
    let [width, height] = app.project.export.size();
    ui.label(format!("{width} × {height} | {:.1} s", app.project.duration));
    if app.project.audio.is_empty() {
        if inspector_action_button(ui, crate::theme::icon::WAVEFORM, "Add audio", false).clicked() {
            app.toggle_audio_library();
        }
        return;
    }
    if let Some(probe) = audio(ui, &mut app.project.audio, app.project.duration, None) {
        app.probe_audio(probe);
    }
}

/// `only`: show just that clip (it is selected on the timeline).
/// Returns a relink to measure off the UI thread.
fn audio(
    ui: &mut Ui,
    clips: &mut Vec<crate::project::AudioClip>,
    dur: f32,
    only: Option<usize>,
) -> Option<crate::app::AudioProbe> {
    if only.is_none() {
        section(ui, "Audio");
    }
    if clips.is_empty() {
        ui.label(RichText::new("None").weak())
            .on_hover_text("Add audio with the Audio button in the left rail");
        return None;
    }
    let mut relink = None;
    let mut remove = None;
    for (k, c) in clips.iter_mut().enumerate() {
        if only.is_some_and(|o| o != k) {
            continue;
        }
        ui.push_id(k, |ui| {
            ui.horizontal(|ui| {
                let name = c
                    .path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                ui.label(RichText::new(format!("{}  {name}", crate::theme::icon::MUSIC)).strong());
                if crate::theme::icon_button(ui, crate::theme::icon::TRASH, "Remove this audio")
                    .clicked()
                {
                    remove = Some(k);
                }
            });
            if !c.path.exists() {
                ui.colored_label(
                    ui.visuals().error_fg_color,
                    "File not found; export will fail until it is relinked or removed.",
                );
                if ui.button("Relink audio…").clicked()
                    && let Some(path) = rfd::FileDialog::new().pick_file()
                {
                    relink = Some(crate::app::AudioProbe::Relink(k, c.path.clone(), path));
                }
            }
            crate::theme::labeled(ui, "Starts at (s)", |ui| {
                ui.add(
                    DragValue::new(&mut c.start)
                        .range(0.0..=dur)
                        .speed(0.1)
                        .fixed_decimals(1)
                        .clamp_existing_to_range(false),
                )
            });
            let mut pct = c.volume * 100.0;
            if crate::theme::labeled(ui, "Volume %", |ui| {
                ui.add(Slider::new(&mut pct, 0.0..=200.0).clamping(SliderClamping::Edits))
            })
            .changed()
            {
                c.volume = pct / 100.0;
            }
            ui.horizontal(|ui| {
                ui.label("Speed");
                for rate in [0.5, 1.0, 1.5, 2.0] {
                    if ui
                        .selectable_label((c.speed - rate).abs() < 0.001, format!("{rate}×"))
                        .clicked()
                    {
                        c.speed = rate;
                    }
                }
                ui.add(
                    DragValue::new(&mut c.speed)
                        .range(0.25..=4.0)
                        .speed(0.05)
                        .suffix("×"),
                );
            });
            field(ui, &mut c.name, "Name (default: file name)");
            let file = c.length;
            crate::theme::labeled(ui, "Start in file (s)", |ui| {
                ui.add(
                    Slider::new(&mut c.trim, 0.0..=file.max(0.1)).clamping(SliderClamping::Always),
                )
            });
            let mut len = c.play_len();
            if crate::theme::labeled(ui, "Length (s)", |ui| {
                ui.add(
                    Slider::new(&mut len, 0.1..=((file - c.trim) / c.speed).max(0.1))
                        .clamping(SliderClamping::Always),
                )
            })
            .changed()
            {
                c.used = len * c.speed;
            }
            crate::theme::labeled(ui, "Fade in (s)", |ui| {
                ui.add(Slider::new(&mut c.fade_in, 0.0..=10.0).clamping(SliderClamping::Edits))
            });
            crate::theme::labeled(ui, "Fade out (s)", |ui| {
                ui.add(Slider::new(&mut c.fade_out, 0.0..=10.0).clamping(SliderClamping::Edits))
            });
        });
    }
    if let Some(k) = remove {
        clips.remove(k);
        relink = None;
    }
    relink
}

fn stop(ui: &mut Ui, app: &mut App, i: usize) {
    let dur = app.project.duration;
    let original = app.project.stops[i];
    let mut s = original;
    ui.heading("Camera stop");
    if ui.button("Update to current view").clicked() {
        s.cam = app.cam;
    }
    crate::theme::labeled(ui, "Time (s)", |ui| {
        ui.add(
            DragValue::new(&mut s.t)
                .range(0.0..=dur)
                .speed(0.1)
                .fixed_decimals(1)
                .clamp_existing_to_range(false),
        )
    });
    crate::theme::labeled(ui, "Hold (s)", |ui| {
        ui.add(
            DragValue::new(&mut s.hold)
                .range(0.0..=dur)
                .speed(0.1)
                .fixed_decimals(1)
                .clamp_existing_to_range(false),
        )
    });
    crate::theme::labeled(ui, "Zoom", |ui| {
        ui.add(
            DragValue::new(&mut s.cam.zoom)
                .range(0.0..=19.0)
                .speed(0.05)
                .fixed_decimals(2)
                .clamp_existing_to_range(false),
        )
    });
    if crate::theme::labeled(ui, "Rotation", |ui| {
        ui.add(
            DragValue::new(&mut s.cam.bearing)
                .speed(1.0)
                .fixed_decimals(1)
                .suffix("°"),
        )
    })
    .changed()
    {
        s.cam.bearing = s.cam.bearing.rem_euclid(360.0);
    }
    crate::theme::labeled(ui, "Tilt", |ui| {
        ui.add(
            DragValue::new(&mut s.cam.pitch)
                .range(0.0..=60.0)
                .speed(1.0)
                .fixed_decimals(1)
                .suffix("°")
                .clamp_existing_to_range(false),
        )
    });
    let (style0, labels0, leg) = inherited(&app.project, i, s.t);
    section(ui, "Transition");
    ease_cards(ui, &mut s.ease);
    motion_blur(ui, &mut app.project.motion_blur);

    section(ui, "Map");
    let (style, styles) = app.map_style_choices(ui.ctx(), s.style.unwrap_or(style0));
    if let Some(v) = style_picker(ui, &styles, style) {
        s.style = Some(v);
    }
    if s.style.is_some() && ui.button("Inherit map style").clicked() {
        s.style = None;
    }
    let style = s.style.unwrap_or(style0);
    let style = if app.map_tile_mode() == crate::tiles::Mode::Bundled {
        crate::regional_atlas::effective_style(style)
    } else {
        style
    };
    if s.style.is_none() {
        ui.label(RichText::new(format!("{style:?} | inherited")).weak());
    }
    section(ui, "Place names");
    let mut labels = s.labels.unwrap_or(labels0);
    if labels_picker(ui, &mut labels) {
        s.labels = Some(labels);
    }
    if s.labels.is_some() {
        if ui.button("Inherit place names").clicked() {
            s.labels = None;
        }
    } else {
        ui.label(
            RichText::new(format!(
                "{} | inherited",
                if labels { "Show" } else { "Hide" }
            ))
            .weak(),
        );
    }

    section(ui, "Map style transition");
    use crate::project::MapTransition;
    anim_grid(
        ui,
        &mut s.transition,
        &[
            (MapTransition::Dissolve, "Dissolve"),
            (MapTransition::InkBleed, "Ink bleed"),
        ],
    );

    percent(ui, &mut s.dim, "Dim map %");

    section(ui, "Zoom timing");
    egui::Grid::new("zoom").num_columns(2).show(ui, |ui| {
        ui.label("Start zoom after (s)");
        ui.add(
            DragValue::new(&mut s.zoom_delay)
                .range(0.0..=leg.unwrap_or(0.0))
                .speed(0.1)
                .fixed_decimals(1)
                .clamp_existing_to_range(false),
        );
        ui.end_row();
        ui.label("Zoom duration (s)");
        opt_seconds(ui, Id::unique(("zoom_dur", i)), &mut s.zoom_dur);
        ui.end_row();
    });
    if ui.button("Reset zoom timing").clicked() {
        (s.zoom_delay, s.zoom_dur) = (0.0, None);
    }

    if s.ease != original.ease {
        s.camera_phase = None;
    } else if (s.zoom_delay, s.zoom_dur) != (original.zoom_delay, original.zoom_dur)
        && let Some([phase, _]) = s.camera_phase
    {
        s.camera_phase = Some([phase, 0.]);
    }
    app.project.stops[i] = s;
    if ui
        .button(RichText::new("Delete stop").color(ui.visuals().error_fg_color))
        .clicked()
    {
        app.project.stops.remove(i);
        app.sel = Selection::None;
    }
}

/// Installed font families, listed once per run.
fn fonts_for(app: &mut App) -> std::sync::Arc<Vec<String>> {
    app.font_list
        .get_or_insert_with(|| std::sync::Arc::new(crate::fonts::families()))
        .clone()
}

fn surface_region(ui: &mut Ui, app: &mut App, i: usize) {
    let dur = app.project.duration;
    let locked = app.project.locked(i);
    ui.heading("Model surface region");
    ui.add_enabled_ui(!locked, |ui| {
        let Layer::Region(r) = &mut app.project.layers[i] else {
            return;
        };
        ui.label("Layer name");
        field(ui, &mut r.name, "Name");
        span(ui, &mut r.start, &mut r.end, dur);
        ui.label("Fill colour");
        colour(ui, "Surface fill", &mut r.fill);
        let mut opacity = f32::from(r.fill[3]) * 100. / 255.;
        if crate::theme::labeled(ui, "Fill opacity", |ui| {
            ui.add(egui::Slider::new(&mut opacity, 0.0..=100.0).suffix("%"))
        })
        .changed()
        {
            r.fill[3] = (opacity * 2.55).round() as u8;
        }
        let count = r.surface.as_ref().map_or(0, |s| s.anchors.len());
        let Some(binding) = app.project.meta_mut(i).model_attachment.as_mut() else {
            return;
        };
        let mut hide = !binding.settings.double_sided;
        if ui.checkbox(&mut hide, "Hide back face").changed() {
            binding.settings.double_sided = !hide;
        }
        if matches!(
            binding.source,
            crate::model_attachment::Source::Model { .. }
        ) {
            let id = egui::Id::unique(("model-region-corner", app.project.meta(i).id.0));
            if count >= 3 {
                let mut corner = ui
                    .data(|d| d.get_temp::<usize>(id))
                    .unwrap_or(1)
                    .clamp(1, count);
                ui.horizontal(|ui| {
                    let label = ui.label("Corner");
                    ui.add(egui::DragValue::new(&mut corner).range(1..=count))
                        .labelled_by(label.id);
                    if ui.button("Move corner").clicked()
                        && let Err(e) = app.move_surface_corner(i, corner - 1)
                    {
                        app.status = e.to_string();
                    }
                });
                ui.data_mut(|d| d.insert_temp(id, corner));
            }
            if ui.button("Redraw outline").clicked()
                && let Err(e) = app.redraw_surface_region(i)
            {
                app.status = e.to_string();
            }
        }
    });
}

/// "Weather and water" under a drawn area: one row per kind, then presets. A click returns what to add.
fn area_weather(ui: &mut Ui) -> Option<crate::weather::Drawing> {
    use crate::weather::{Drawing, Kind, QuickPreset};
    let kinds = [
        Kind::Rain,
        Kind::Lightning,
        Kind::Clouds,
        Kind::Tornado,
        Kind::Fire,
        Kind::Ocean,
        Kind::River,
    ];
    let presets = [
        QuickPreset::LightRain,
        QuickPreset::Thunderstorm,
        QuickPreset::Tornado,
        QuickPreset::EveningSea,
    ];
    let mut clicked = None;
    section(ui, "Weather and water");
    let singles = kinds.map(Drawing::Single);
    clicked = clicked.or(weather_gallery(ui, &singles));
    section(ui, "Weather presets");
    let presets = presets.map(Drawing::Preset);
    clicked = clicked.or(weather_gallery(ui, &presets));
    clicked
}

/// Weather tiles, six to a row like the animation grid: each kind's icon moving on a loop.
fn weather_gallery(
    ui: &mut Ui,
    items: &[crate::weather::Drawing],
) -> Option<crate::weather::Drawing> {
    let (cols, size) = anim_tile_size(ui);
    let mut picked = None;
    ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
    for row in items.chunks(cols) {
        ui.horizontal(|ui| {
            for &drawing in row {
                let r = anim_tile(ui, size, false, drawing.name(), |p, icon, t, c, _| {
                    let (glyph, motion) = crate::app::weather_glyph(drawing);
                    let wobble = motion * 1.5 * (t * std::f32::consts::TAU).sin();
                    p.text(
                        icon.center() + wobble,
                        egui::Align2::CENTER_CENTER,
                        glyph,
                        egui::FontId::proportional(icon.height() * 0.95),
                        c,
                    );
                });
                r.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::Role::Button, true, drawing.name())
                });
                if r.clicked() {
                    picked = Some(drawing);
                }
            }
        });
    }
    picked
}

fn weather_area(ui: &mut Ui, app: &mut App, i: usize) {
    let duration = app.project.duration;
    let Layer::Region(r) = &mut app.project.layers[i] else {
        return;
    };
    let Some(kind) = r.weather_kind() else {
        return;
    };
    ui.heading(format!("{} area", kind.name()));
    point_edit_toggle(ui, app, i);
    let Layer::Region(r) = &mut app.project.layers[i] else {
        return;
    };
    field(ui, &mut r.name, "Layer name");
    let original = [r.start, r.end];
    span(ui, &mut r.start, &mut r.end, duration);
    let visible = [r.start, r.end];
    let radius_frame = crate::weather::radius_frame(r);
    if let Some((center, old)) = radius_frame {
        let mut radius = old;
        ui.horizontal(|ui| {
            ui.label("Area radius");
            if ui
                .add(
                    DragValue::new(&mut radius)
                        .range(0.1..=10_000_000.)
                        .speed((old * 0.01).max(0.1))
                        .suffix(" m"),
                )
                .changed()
            {
                crate::weather::resize(r, center, radius / old);
            }
        });
    }
    let names = r.ring_names();
    app.region_ring = app.region_ring.min(names.len() - 1);
    if names.len() > 1 {
        egui::ComboBox::from_id_salt("weather-ring")
            .selected_text(&names[app.region_ring])
            .show_ui(ui, |ui| {
                for (i, name) in names.iter().enumerate() {
                    ui.selectable_value(&mut app.region_ring, i, name);
                }
            });
    }
    if let Some(clouds) = &mut r.clouds {
        clouds.inspector(ui, radius_frame.map_or(1000., |(_, r)| r));
    }
    if let Some(rain) = &mut r.rain {
        rain.inspector(ui);
    }
    if let Some(lightning) = &mut r.lightning {
        lightning.inspector(ui);
    }
    if let Some(s) = &mut r.ocean {
        s.inspector(ui);
    }
    if let Some(s) = &mut r.river {
        s.inspector(ui);
    }
    if let Some(fire) = &mut r.fire {
        fire.inspector(ui);
    }
    let mut draw_path = None;
    if let Some(tornado) = &mut r.tornado {
        tornado.inspector(ui);
        ui.separator();
        ui.label("Tornado path");
        ui.horizontal(|ui| {
            if ui.button("Draw path").clicked() {
                draw_path = Some(false);
            }
            if ui.button("Draw curve").clicked() {
                draw_path = Some(true);
            }
            if tornado.path.is_some() && ui.button("Remove path").clicked() {
                tornado.path = None;
            }
        });
        if let Some(path) = &mut tornado.path {
            crate::theme::labeled(ui, "Path speed (×)", |ui| {
                ui.add(egui::Slider::new(&mut path.speed, 0.1..=8.).logarithmic(true))
            });
            ui.checkbox(&mut path.reverse, "Reverse path");
            ui.checkbox(&mut path.repeat, "Repeat path");
        }
    }
    if visible != original {
        app.project
            .meta_mut(i)
            .resize_animation_span(original, visible);
    }
    if matches!(
        kind,
        crate::weather::Kind::Ocean | crate::weather::Kind::River
    ) {
        crate::water::editor::controls(ui, app, i);
    }
    match draw_path {
        Some(true) => {
            app.begin_layer_curve_path(i);
        }
        Some(false) => {
            app.begin_layer_path(i);
        }
        None => {}
    }
}

const REGION_EFFECTS: [(RegionFx, &str); 16] = [
    (RegionFx::DrawBorder, "Draw border"),
    (RegionFx::Blink, "Blink"),
    (RegionFx::FadeIn, "Fade in"),
    (RegionFx::FillFromCentre, "Fill from centre"),
    (RegionFx::RippleOut, "Ripple out"),
    (RegionFx::NeonOutline, "Neon outline"),
    (RegionFx::Aura, "Aura"),
    (RegionFx::MovingHatch, "Moving hatch"),
    (RegionFx::Extrude, "3D extrusion"),
    (RegionFx::Block, "3D block"),
    (RegionFx::ImageBlock, "3D on image"),
    (RegionFx::RisingMotes, "Rising motes"),
    (RegionFx::BurningEdge, "Burning edge"),
    (RegionFx::Sparks, "Sparks"),
    (RegionFx::DataCard, "Data card"),
    (RegionFx::LightSweep, "Light sweep"),
];

fn inspector_action_button(ui: &mut Ui, icon: &str, label: &str, selected: bool) -> egui::Response {
    let button = crate::theme::menu_item(ui, icon, label, selected);
    let border = ui.visuals().weak_text_color().gamma_multiply(0.55);
    ui.painter().rect_stroke(
        button.rect,
        5.0,
        egui::Stroke::new(1.0, border),
        egui::StrokeKind::Inside,
    );
    button
}

/// Lines and areas switch between the transform box and their points.
fn point_edit_toggle(ui: &mut Ui, app: &mut App, i: usize) {
    if app.project.locked(i)
        || !app
            .project
            .layers
            .get(i)
            .is_some_and(crate::shape_transform::has_handles)
    {
        return;
    }
    let editing = app.point_editing() == Some(i);
    let label = if editing { "Done" } else { "Edit points" };
    if inspector_action_button(ui, crate::theme::icon::PENCIL_SIMPLE_LINE, label, editing)
        .on_hover_text("Double-click the shape to edit points. Esc or Enter finishes.")
        .clicked()
    {
        app.point_edit = (!editing).then_some(i);
    }
}

fn layer_actions(ui: &mut Ui, app: &mut App, i: usize) -> Option<bool> {
    let layer = &app.project.layers[i];
    let pinned = match layer {
        Layer::Route { screen, .. } => screen.is_none(),
        Layer::Arrow { screen, .. } => screen.is_none(),
        Layer::Marker { screen_anchor, .. } | Layer::Callout { screen_anchor, .. } => screen_anchor.is_none(),
        Layer::Title { anchor, .. } | Layer::TextFx { anchor, .. } => anchor.is_some(),
        _ => return None,
    };
    let meta = app.project.meta(i);
    let disabled = if app.project.locked(i) {
        Some("Unlock this layer first.")
    } else if meta.attachment.is_some() || meta.model_attachment.is_some() {
        Some("Detach this layer first.")
    } else if matches!(layer, Layer::Marker { .. }) && meta.model_motion.path.is_some() {
        Some("Convert the path to static before unpinning a moving pin.")
    } else {
        None
    };
    let tip = if matches!(layer, Layer::Route { .. }) {
        "Every point must be visible to switch between map and frame."
    } else {
        "Pinned objects move with the map. Unpinned objects stay on the frame."
    };
    ui.horizontal_wrapped(|ui| {
        point_edit_toggle(ui, app, i);
        let pin = ui.add_enabled_ui(disabled.is_none(), |ui| {
            inspector_action_button(ui, crate::theme::icon::PIN, "Pin to map", pinned)
                .on_hover_text(tip)
                .on_disabled_hover_text(disabled.unwrap_or_default())
                .clicked()
                .then_some(!pinned)
        }).inner;
        let locked = app.project.locked(i);
        if let Layer::Marker { flat, .. } = &mut app.project.layers[i] {
            ui.add_enabled_ui(pinned && !locked, |ui| {
                if inspector_action_button(ui, crate::theme::icon::MAP_TRIFOLD, "Flat on map", pinned && *flat)
                    .on_hover_text("Tilt and turn with the map.")
                    .on_disabled_hover_text(if locked { "Unlock this layer first." } else { "Pin to map first." })
                    .clicked()
                {
                    *flat = !*flat;
                }
            });
        }
        pin
    }).inner
}

fn region(ui: &mut Ui, app: &mut App, i: usize) {
    let time = app.playhead;
    let locked = app.project.locked(i);
    let mut transform = app.project.meta(i).transform;
    let mut seek = None;
    let font_list = fonts_for(app);
    let dur = app.project.duration;
    let importing_video = app.layer_video_importing();
    let photo_aspect = crate::footage_region::photo_aspect(&app.project, i, app.playhead);
    let Some(Layer::Region(r)) = app.project.layers.get_mut(i) else {
        return;
    };
    ui.heading(&r.name);
    point_edit_toggle(ui, app, i);
    let Layer::Region(r) = &mut app.project.layers[i] else {
        return;
    };
    ui.add_space(6.0);
    ui.label("Layer name");
    field(ui, &mut r.name, "Name");
    let original_start = r.start;
    span(ui, &mut r.start, &mut r.end, dur);
    if let Some(card) = &mut r.video_card {
        card.advance(r.start - original_start);
    }

    let names = r.ring_names();
    app.region_ring = app.region_ring.min(names.len() - 1);
    if names.len() > 1 {
        egui::ComboBox::from_id_salt("region_ring")
            .selected_text(&names[app.region_ring])
            .show_ui(ui, |ui| {
                for (index, name) in names.iter().enumerate() {
                    ui.selectable_value(&mut app.region_ring, index, name);
                }
            });
    }
    section(ui, "Fill");
    colour(ui, "fill", &mut r.fill);
    let solid_country =
        crate::region_extrude::active(r).is_some_and(|extrusion| extrusion.solid_country);
    let mut op = if solid_country {
        1.0
    } else {
        r.fill[3] as f32 / 255.0
    };
    if crate::theme::labeled(ui, "Fill opacity", |ui| {
        ui.add_enabled(
            !solid_country,
            Slider::new(&mut op, 0.0..=1.0).clamping(SliderClamping::Edits),
        )
    })
    .changed()
    {
        r.fill[3] = (op * 255.0).round() as u8;
    }
    section(ui, "Border");
    stroke_sample(
        ui,
        r.border,
        transform.region_border_width_at(time, r.border_width),
        r.dashed,
    );
    colour(ui, "border", &mut r.border);
    ui.add_enabled_ui(!locked, |ui| {
        let [min, max] = crate::keyframes::REGION_BORDER_WIDTH;
        property_value(
            ui,
            "Width",
            &mut r.border_width,
            &mut transform.size,
            time,
            (min..=max, 1., false),
            &mut seek,
        );
    });
    named_grid(ui, &mut r.dashed, &[(false, "Solid"), (true, "Dashed")],
        |p, rect, dashed, _, _, _, ink| {
            let points = [rect.left_center(), rect.right_center()];
            let stroke = egui::Stroke::new(2.0, ink);
            if dashed {
                p.extend(egui::Shape::dashed_line(&points, stroke, 5.0, 3.0));
            } else {
                p.line_segment(points, stroke);
            }
        },
    );

    section(ui, "Placement");
    let options = if r.footage.is_some() {
        [
            (Placement::Flat, "Flat", "Flat on footage"),
            (Placement::Lifted, "Lifted", "Lifted"),
            (Placement::Only, "Only", "Darken outside"),
        ]
    } else {
        [
            (Placement::Flat, "Flat", "Flat on the map"),
            (Placement::Lifted, "Lifted", "Lifted off the map"),
            (Placement::Only, "Only", "Show only the region"),
        ]
    };
    placement_tiles(ui, &mut r.placement, &options);
    if r.placement == Placement::Only {
        crate::theme::labeled(ui, "Outside opacity", |ui| {
            ui.add(
                Slider::new(&mut r.controls.outside_opacity, 0.0..=1.0)
                    .custom_formatter(|opacity, _| format!("{:.0}%", opacity * 100.0))
                    .custom_parser(|text| {
                        text.trim()
                            .trim_end_matches('%')
                            .trim()
                            .parse::<f64>()
                            .ok()
                            .map(|value| value / 100.0)
                    }),
            )
        });
    }
    section(ui, "Area label");
    ui.add(
        TextEdit::multiline(&mut r.text)
            .desired_rows(2)
            .desired_width(f32::INFINITY)
            .hint_text("Label text"),
    );
    if !r.text.is_empty() {
        use crate::region_label::Position;
        named_grid(
            ui,
            &mut r.label_style.position,
            &[
                (Position::Left, "Left"),
                (Position::Right, "Right"),
                (Position::Above, "Above"),
                (Position::Below, "Below"),
                (Position::Center, "Centre"),
            ],
            area_position_icon,
        );
        if r.label_style.position != Position::Center {
            crate::theme::labeled(ui, "Gap", |ui| {
                ui.add(Slider::new(&mut r.label_style.gap, 0.0..=240.0))
            });
        }
        let ls = &mut r.label_style;
        typography(
            ui,
            &mut r.text_style,
            &font_list,
            Typo {
                size: Some((&mut r.text_size, 10.0..=120.0)),
                color: Some(&mut ls.color),
                look: Some(Look {
                    outline: Some((&mut ls.outline_width, &mut ls.outline)),
                    ..Default::default()
                }),
                ..Default::default()
            },
        );
        alpha(ui, &mut r.label_style.color, "Text opacity %");
        crate::theme::labeled(ui, "Outline width", |ui| {
            ui.add(Slider::new(&mut r.label_style.outline_width, 0.0..=8.0))
        });
        if r.label_style.outline_width > 0.0 {
            ui.label("Outline colour");
            colour(ui, "region_label_outline", &mut r.label_style.outline);
            alpha(ui, &mut r.label_style.outline, "Outline opacity %");
        }
    }
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        let label = if r.image.is_empty() {
            "Add photo…"
        } else {
            "Replace photo…"
        };
        if ui
            .button(format!("{}  {label}", crate::theme::icon::IMAGE))
            .clicked()
            && let Some(p) = rfd::FileDialog::new()
                .add_filter("Image", &crate::import::IMAGE_EXT)
                .pick_file()
        {
            match crate::import::import_photo(&p) {
                Ok(b) => {
                    if r.image.is_empty() {
                        r.footage_photo = photo_aspect
                            .and_then(|aspect| crate::region_photo::Placement::frame(r, aspect));
                        r.footage_photo_patch = None;
                    }
                    (r.image, app.icon_err) = (b.into(), String::new());
                }
                Err(e) => app.icon_err = format!("{e:#}"),
            }
        }
        if !r.image.is_empty()
            && crate::theme::icon_button(ui, crate::theme::icon::TRASH, "Remove the photo")
                .clicked()
        {
            r.image = Default::default();
            r.photo_card = None;
            r.footage_photo = None;
            r.footage_photo_patch = None;
        }
    });
    if !r.image.is_empty() {
        ui.label("Photo placement");
        let mut beside = r.photo_card.is_some();
        named_grid(
            ui,
            &mut beside,
            &[(false, "Inside"), (true, "Beside")],
            area_position_icon,
        );
        if beside != r.photo_card.is_some() {
            r.photo_card = beside.then(Default::default);
        }
        if let Some(layout) = &mut r.photo_card {
            region_media_layout(ui, layout);
        } else if r.footage.is_some() {
            let framed =
                photo_aspect.and_then(|aspect| crate::region_photo::Placement::frame(r, aspect));
            let mut fixed = r.footage_photo.is_some() || r.footage_photo_patch.is_some();
            ui.add_enabled_ui(framed.is_some() || fixed, |ui| {
                let label = if r.footage == Some(crate::footage_region::Space::Track) {
                    "Follow footage plane"
                } else {
                    "Fixed photo placement"
                };
                if ui.checkbox(&mut fixed, label).changed() {
                    r.footage_photo = if fixed { framed } else { None };
                    r.footage_photo_patch = None;
                }
            });
            if fixed
                && ui
                    .add_enabled(
                        framed.is_some(),
                        egui::Button::new("Reframe photo to outline"),
                    )
                    .clicked()
            {
                r.footage_photo = framed;
                r.footage_photo_patch = None;
            }
        }
    }
    if !app.icon_err.is_empty() {
        ui.colored_label(ui.visuals().error_fg_color, &app.icon_err);
    }
    section(ui, "Area video");
    let label = if importing_video {
        "Importing video…"
    } else if r.video_card.is_some() {
        "Replace video…"
    } else {
        "Add video…"
    };
    let choose_video = ui
        .add_enabled(!importing_video, egui::Button::new(label))
        .clicked();
    if let Some(card) = &mut r.video_card {
        if let Some(name) = card.video.path.file_name() {
            ui.label(name.to_string_lossy());
        }
        if r.photo_card.is_none() {
            region_media_layout(ui, &mut card.layout);
        }
        if ui.button("Remove video").clicked() {
            r.video_card = None;
        }
    }

    section(ui, "Effect");
    if region_effect_gallery(ui, r) {
        r.controls.enable_block(r.effect);
        if r.effect == RegionFx::BurningEdge {
            r.controls.burning_edge.get_or_insert_with(Default::default);
        }
        if r.effect == RegionFx::Aura {
            r.controls.aura.get_or_insert_with(Default::default);
        }
        if r.effect == RegionFx::NeonOutline {
            r.controls.neon_outline.get_or_insert_with(Default::default);
        }
        if r.effect == RegionFx::LightSweep {
            r.controls.light_sweep.get_or_insert_with(Default::default);
        }
        if r.effect == RegionFx::RippleOut {
            r.controls.ripple.get_or_insert_with(Default::default);
        }
        if r.effect == RegionFx::Extrude {
            r.controls.extrusion.get_or_insert_with(Default::default);
        }
        if r.effect == RegionFx::FillFromCentre && r.fill_clipped {
            r.controls.centre_fill.get_or_insert_with(Default::default);
        }
        if r.effect == RegionFx::Sparks {
            r.controls.sparks.get_or_insert_with(Default::default);
        }
        if r.effect == RegionFx::RisingMotes {
            r.controls.rising_motes.get_or_insert_with(Default::default);
        }
        if r.effect == RegionFx::MovingHatch {
            r.controls.moving_hatch.get_or_insert_with(Default::default);
        }
        if r.effect == RegionFx::DataCard {
            r.card.timing.get_or_insert_with(Default::default);
        }
    }
    crate::region_controls::inspector(ui, r.effect, &mut r.controls, r.border);
    let advanced_neon = r.controls.active_neon(r.effect).is_some();
    if r.effect == RegionFx::DataCard {
        crate::region_card::inspector(ui, r);
    }
    if r.effect == RegionFx::Extrude {
        if let Some(extrusion) = &mut r.controls.extrusion {
            extrusion.inspector(ui, r.border);
        } else if ui.button("Enable solid fill and shape glow").clicked() {
            r.controls.extrusion = Some(Default::default());
        }
    }
    if r.effect == RegionFx::FillFromCentre {
        ui.checkbox(&mut r.fill_clipped, "Reveal fill inside the fixed outline");
        if r.fill_clipped {
            if let Some(fill) = &mut r.controls.centre_fill {
                fill.inspector(ui, r.border);
            } else if ui.button("Enable leading glow").clicked() {
                r.controls.centre_fill = Some(Default::default());
            }
        }
    }
    if r.controls.active_ripple(r.effect).is_some() {
        crate::theme::labeled(ui, "Seconds per cycle at 1×", |ui| {
            ui.add(Slider::new(&mut r.effect_dur, 0.2..=30.).clamping(SliderClamping::Edits))
        });
    } else if crate::region_block::Style::of(r.effect, &r.controls).is_none()
        && r.controls.active_burning_edge(r.effect).is_none()
        && r.controls.active_aura(r.effect).is_none()
        && !advanced_neon
        && r.controls.active_sweep(r.effect).is_none()
        && r.controls.active_hatch(r.effect).is_none()
        && r.controls.active_motes(r.effect).is_none()
        && r.controls.active_sparks(r.effect).is_none()
        && r.card_timing().is_none()
    {
        crate::theme::labeled(ui, "Effect duration (s)", |ui| {
            ui.add(Slider::new(&mut r.effect_dur, 0.2..=5.0).clamping(SliderClamping::Edits))
        });
    }
    section(ui, "Exit effect");
    named_grid(
        ui,
        &mut r.exit,
        &[
            (ExitFx::None, "None"),
            (ExitFx::Fade, "Fade"),
            (ExitFx::Erase, "Erase along path"),
            (ExitFx::ZoomOut, "Shrink to centre"),
            (ExitFx::BreakApart, "Break apart"),
            (ExitFx::FlashOut, "Flash out"),
            (ExitFx::ParticleScatter, "Particle scatter"),
        ],
        |p, rect, _, key, t, grey, blue| circle_demo(p, rect, key, if t == 1.0 { 0.16 } else { t }, grey, blue),
    );
    if r.exit != ExitFx::None {
        crate::theme::labeled(ui, "Exit duration (s)", |ui| {
            ui.add(Slider::new(&mut r.exit_dur, 0.2..=5.0).clamping(SliderClamping::Edits))
        });
    }
    section(ui, "Neon glow");
    if !advanced_neon {
        named_grid(
            ui,
            &mut r.neon,
            &[(false, "Off"), (true, "Glow")],
            |p, rect, _, key, t, grey, blue| circle_demo(p, rect, key, t, grey, blue),
        );
    }
    if advanced_neon || r.neon {
        let border = r.border;
        colour(ui, "region_neon", r.neon_color.get_or_insert(border));
        crate::theme::labeled(ui, "Brightness", |ui| {
            ui.add(Slider::new(&mut r.neon_brightness, 0.0..=2.0).clamping(SliderClamping::Always))
        });
    }
    section(ui, "Moving border glow");
    named_grid(
        ui,
        &mut r.border_glow,
        &[(false, "Off"), (true, "Running glow")],
        |p, rect, _, key, t, grey, blue| circle_demo(p, rect, key, t, grey, blue),
    );
    if r.border_glow {
        crate::theme::labeled(ui, "Seconds per lap", |ui| {
            ui.add(Slider::new(&mut r.controls.glow_seconds, 0.1..=60.0))
        });
        crate::theme::labeled(ui, "Trail length", |ui| {
            ui.add(Slider::new(&mut r.controls.glow_length, 0.01..=1.0))
        });
        crate::theme::labeled(ui, "Trail width", |ui| {
            ui.add(Slider::new(&mut r.controls.glow_width, 0.1..=10.0))
        });
        percent(ui, &mut r.controls.glow_opacity, "Trail opacity %");
        let previous = r.glow_color.unwrap_or(crate::region::whiten(r.border, 0.6));
        let mut color = previous;
        colour(ui, "region_glow", &mut color);
        if color != previous {
            r.glow_color = Some(color);
        }
    }

    ui.add_space(10.0);
    let fly = ui
        .add_enabled(r.footage.is_none(), egui::Button::new("Fly camera here"))
        .on_hover_text("Adds or updates a camera stop at the playhead that frames this map region")
        .clicked();
    if fly && r.points.len() >= 3 {
        let size = app.project.export.size();
        let cam = fit_bounds(&r.all_points(), [size[0] as f32, size[1] as f32], 0.1);
        upsert_stop(&mut app.project, app.playhead, cam);
    }
    ui.add_enabled_ui(!locked, |ui| {
        layer_opacity_control(ui, &mut transform, time, &mut seek);
    });
    if app.project.meta(i).transform != transform {
        app.project.meta_mut(i).transform = transform;
    }
    if let Some(time) = seek {
        app.playhead = time;
        app.playing = false;
    }
    relink_video_control(ui, app, i);
    if choose_video {
        app.choose_layer_video(i);
    }
}

fn region_media_layout(ui: &mut Ui, layout: &mut crate::region_media::Layout) {
    use crate::region_media::Side;
    named_grid(
        ui,
        &mut layout.side,
        &[
            (Side::Left, "Left"),
            (Side::Right, "Right"),
            (Side::Above, "Above"),
            (Side::Below, "Below"),
        ],
        area_position_icon,
    );
    let mut width = layout.width * 100.;
    if crate::theme::labeled(ui, "Width %", |ui| {
        ui.add(Slider::new(&mut width, 8.0..=60.0))
    })
    .changed()
    {
        layout.width = width / 100.;
    }
    crate::theme::labeled(ui, "Gap", |ui| {
        ui.add(Slider::new(&mut layout.gap, 0.0..=100.0))
    });
    crate::theme::labeled(ui, "Opacity", |ui| {
        ui.add(Slider::new(&mut layout.opacity, 0.0..=1.0))
    });
}

/// Glyphs offered for callout icons, with their names.
const CALLOUT_ICONS: &[(&str, &str)] = &[
    ("\u{E2C2}", "House"),
    ("\u{E102}", "Buildings"),
    ("\u{E0FE}", "Apartment"),
    ("\u{E2D6}", "Key"),
    ("\u{E46A}", "Star"),
    ("\u{E614}", "Crown"),
    ("\u{E478}", "Tag"),
    ("\u{E316}", "Map pin"),
    ("\u{E6DA}", "Tree"),
    ("\u{ECB6}", "Pool"),
    ("\u{E62C}", "School"),
    ("\u{E41E}", "Shop"),
    ("\u{E1C2}", "Cafe"),
    ("\u{E844}", "Hospital"),
    ("\u{E30C}", "Search"),
    ("\u{E3B8}", "Phone"),
    ("\u{E218}", "Email"),
    ("\u{E288}", "Website"),
    ("\u{E4FC}", "YouTube"),
    ("\u{E226}", "Facebook"),
    ("\u{EAF2}", "TikTok"),
    ("\u{E5BC}", "Telegram"),
    ("\u{E61A}", "Discord"),
    ("\u{E2D0}", "Instagram"),
    ("\u{E5D0}", "WhatsApp"),
    ("\u{E4BC}", "X"),
];

fn layer(ui: &mut Ui, app: &mut App, i: usize) {
    let dur = app.project.duration;
    let [width, height] = app.project.export.size();
    let chart_aspect = width as f32 / height as f32;
    let font_list = fonts_for(app);
    let app_zoom = app.cam.zoom;
    let recent: Vec<(IconKind, TextureId)> = recent_icons(&app.project)
        .into_iter()
        .filter_map(|k| icon_texture(ui, app, &k).map(|t| (k, t)))
        .collect();
    let label = crate::timeline::display_name(&app.project, i);
    ui.heading(label);
    let pin = layer_actions(ui, app, i);
    crate::motion::controls(
        ui,
        &mut app.project,
        i,
        app.playhead,
        &mut app.motion_favorites,
    );
    let mut restyle = false;
    let layer_id = app.project.meta(i).id;
    let attached =
        app.project.meta(i).attachment.is_some() || app.project.meta(i).model_attachment.is_some();
    let model_attached = app.project.meta(i).model_attachment.is_some();
    let locked = app.project.locked(i);
    let mut sun = app.project.sun;
    let mut transform = app.project.meta(i).transform;
    let mut media_motion = app
        .project
        .meta
        .get(i)
        .map_or_else(Default::default, |m| m.media_motion.clone());
    let route_choices = if matches!(app.project.layers[i], Layer::Model(_))
        || crate::map_object_path::eligible(&app.project, i)
    {
        app.project
            .layers
            .iter()
            .enumerate()
            .filter_map(|(idx, layer)| {
                if matches!(layer, Layer::Route { screen: None, .. })
                    && app.project.meta(idx).attachment.is_none()
                {
                    Some(idx)
                } else {
                    None
                }
            })
            .collect::<Vec<_>>()
    } else {
        Vec::new()
    };
    let mut capture_path = None;
    let mut freeze_layer_path = false;
    let mut draw_layer_path = false;
    let mut draw_layer_curve = false;
    let mut path_curves = None;
    let mut object_path_action = None;
    let model_clips = if matches!(app.project.layers[i], Layer::Model(_)) {
        Some(app.model_clip_state(i))
    } else {
        None
    };
    let mut retry_model_clips = false;
    let model_dimensions = app.model_dimensions_sample(i);
    let mut model_motion = app.project.meta(i).model_motion;
    let mut face_camera = false;
    let mut animation_span = app.project.meta(i).animation_span;
    let mut amenity_animation = app.project.meta(i).amenity_animation;
    let time = app.playhead;
    let mut seek = None;
    let mut fly: Option<Vec<crate::geo::LonLat>> = None;
    if matches!(app.project.layers[i], Layer::Template { .. })
        || matches!(&app.project.layers[i], Layer::Chart {chart_type,..} if chart_type.diagram_ratio().is_some())
    {
        ui.add_enabled_ui(!locked, |ui| {
            ui.label("Layer name");
            field(ui, &mut app.project.meta_mut(i).name, "Name");
        });
    }
    let mut choose_history_video = false;
    let importing_history_video = app.layer_video_importing();
    let overlay_frame = app.overlay_video_frame(i);
    match &mut app.project.layers[i] {
        Layer::Template {
            content,
            pos,
            start,
            end,
        } => {
            ui.add_enabled_ui(!locked, |ui| {
                span(ui, start, end, dur);
                crate::templates::controls(ui, content, &font_list, layer_id.0);
                if content.variant == crate::templates::Variant::History
                    && content
                        .history
                        .as_ref()
                        .is_some_and(|h| h.style != crate::templates::history::Style::Year)
                {
                    let label = if importing_history_video {
                        "Importing archive video…"
                    } else {
                        "Choose archive video…"
                    };
                    choose_history_video = ui
                        .add_enabled(!importing_history_video, egui::Button::new(label))
                        .clicked();
                }
                if content
                    .money_rain()
                    .is_some_and(crate::templates::money::Money::is_burst)
                {
                    ui.label("Burst point");
                    crate::theme::labeled(ui, "Across frame", |ui| {
                        ui.add(
                            egui::Slider::new(&mut pos[0], 0.0..=1.0)
                                .custom_formatter(|v, _| format!("{:.0}%", 100. * v)),
                        )
                    });
                    crate::theme::labeled(ui, "Down frame", |ui| {
                        ui.add(
                            egui::Slider::new(&mut pos[1], 0.0..=1.0)
                                .custom_formatter(|v, _| format!("{:.0}%", 100. * v)),
                        )
                    });
                }
                let variant = content.variant;
                if let Some(fields) = content.placement_mut() {
                    crate::templates::position_controls(
                        fields,
                        ui,
                        pos,
                        animation_span.unwrap_or([*start, *end]),
                        time,
                        &mut seek,
                        variant,
                    );
                }
                crate::templates::save_controls(ui, content, &mut app.template_library, *pos);
            });
        }
        Layer::Route {
            screen,
            scale,
            rotation,
            color,
            width,
            dashed,
            start,
            end,
            icon,
            start_cap,
            end_cap,
            cap_size,
            effect,
            effect_dur,
            exit,
            exit_dur,
            glow,
            line,
            ..
        } => {
            if crate::inspector::advanced(ui) {
                ui.add_enabled_ui(!locked, |ui| {
                    crate::theme::labeled(ui, "Overall scale", |ui| {
                        ui.add(Slider::new(scale, 0.1..=5.0).clamping(SliderClamping::Edits))
                    });
                    crate::theme::labeled(ui, "Rotation °", |ui| {
                        ui.add(Slider::new(rotation, -180.0..=180.0).clamping(SliderClamping::Edits))
                    });
                    if let Some(points) = screen {
                        egui::CollapsingHeader::new("Frame vertices").show(ui, |ui| {
                            egui::ScrollArea::vertical()
                                .id_salt("route-vertices")
                                .max_height(180.0)
                                .show_rows(ui, 24.0, points.len(), |ui, range| {
                                    for index in range {
                                        ui.horizontal(|ui| {
                                            ui.label(format!("{}", index + 1));
                                            for (axis, coordinate) in
                                                points[index].iter_mut().enumerate()
                                            {
                                                let mut value = *coordinate * 100.0;
                                                if ui
                                                    .add(
                                                        DragValue::new(&mut value)
                                                            .speed(0.1)
                                                            .range(-10000.0..=10000.0)
                                                            .suffix(if axis == 0 {
                                                                "% X"
                                                            } else {
                                                                "% Y"
                                                            }),
                                                    )
                                                    .changed()
                                                {
                                                    *coordinate = value / 100.0;
                                                }
                                            }
                                        });
                                    }
                                });
                        });
                    }
                });
            }
            span(ui, start, end, dur);
            section(ui, "Line");
            let before = *line;
            line_type_picker(ui, line, dashed);
            if *line != before {
                // patterns need room to read; widen thin lines once, on the switch
                *width = width.max(line.min_width());
            }
            let [min, max] = crate::keyframes::ROUTE_WIDTH;
            let sampled_width = transform.size.sample(time, *width);
            if *line == crate::project::LineKind::Normal {
                stroke_sample(ui, *color, sampled_width, *dashed);
            }
            crate::theme::labeled(ui, "Colour", |ui| {
                ui.vertical(|ui| colour(ui, "route", color)).response
            });
            ui.add_enabled_ui(!locked, |ui| {
                property_value(
                    ui,
                    "Width",
                    width,
                    &mut transform.size,
                    time,
                    (min..=max, 1., false),
                    &mut seek,
                );
            });
            section(ui, "Neon glow");
            let mut on = glow.is_some();
            route_effect_grid(ui, &mut on, &[(false, "Off"), (true, "Glow")], false);
            if on != glow.is_some() {
                *glow = on.then(|| ([color[0], color[1], color[2], 255], 0.8));
            }
            if let Some((gc, bright)) = glow {
                colour(ui, "route_glow", gc);
                percent(ui, bright, "Brightness %");
            }
            section(ui, "Line ends");
            cap_picker(ui, "Start", start_cap, &mut app.icon_err);
            cap_picker(ui, "End", end_cap, &mut app.icon_err);
            if start_cap.shape != CapShape::None || end_cap.shape != CapShape::None {
                crate::theme::labeled(ui, "End size", |ui| {
                    ui.add(Slider::new(cap_size, 1.0..=8.0).clamping(SliderClamping::Always))
                })
                .on_hover_text("Times the line width");
            }
            section(ui, "Line head");
            head_controls(ui, icon, &mut app.icon_err, &recent);
            section(ui, "Animation");
            route_animation_picker(ui, effect);
            compact_slider(ui, "Duration", effect_dur, 0.2..=10.0, " s");
            section(ui, "Exit effect");
            route_exit_picker(ui, exit);
            if *exit != RouteExit::None {
                compact_slider(ui, "Duration", exit_dur, 0.2..=5.0, " s");
            }
        }
        Layer::Marker {
            screen_anchor,
            scale,
            rotation,
            label,
            color,
            appear,
            end,
            fade_out,
            exit,
            icon,
            custom,
            size,
            opacity,
            border,
            border_color,
            border_style,
            anim,
            label_style,
            label_size,
            badge,
            ..
        } => {
            let pinned = screen_anchor.is_none();
            if crate::inspector::advanced(ui) {
                if let Some(at) = screen_anchor {
                    percent(ui, &mut at[0], "X %");
                    percent(ui, &mut at[1], "Y %");
                }
                crate::theme::labeled(ui, "Overall scale", |ui| {
                    ui.add(Slider::new(scale, 0.1..=5.0).clamping(SliderClamping::Edits))
                });
            }
            ui.add_enabled_ui(!locked, |ui| {
                let [min, max] = crate::keyframes::MARKER_SIZE;
                property_value(
                    ui,
                    "Size",
                    size,
                    &mut transform.size,
                    time,
                    (min..=max, 1., false),
                    &mut seek,
                );
                if crate::inspector::advanced(ui) {
                    property_value(
                        ui,
                        "Rotation",
                        rotation,
                        &mut transform.rotation,
                        time,
                        (-180.0..=180.0, 1., true),
                        &mut seek,
                    );
                }
            });
            percent(ui, opacity, "Icon opacity %");

            section(ui, "Label");
            let label_edit = ui
                .add(
                    TextEdit::multiline(label)
                        .desired_rows(2)
                        .desired_width(f32::INFINITY)
                        .hint_text("Pin label")
                        .return_key(egui::KeyboardShortcut::new(
                            egui::Modifiers::SHIFT,
                            egui::Key::Enter,
                        )),
                )
                .on_hover_text("Shift+Enter adds a line. Enter finishes editing.");
            if label_edit.has_focus() && ui.input(|input| input.events.iter().any(|event| {
                matches!(event, egui::Event::Key { key: egui::Key::Enter, pressed: true, modifiers, .. } if modifiers.is_none())
            })) {
                label_edit.surrender_focus();
            }
            if !label.is_empty() {
                typography(ui, label_style, &font_list, Typo {
                    size: Some((label_size, 10.0..=80.0)),
                    ..Default::default()
                });
                if crate::inspector::advanced(ui) {
                    ui.collapsing("Advanced", |ui| {
                        badge.label_advanced_controls(ui);
                    });
                }
                ui.add_enabled_ui(!locked, |ui| badge.label_controls(ui));
            }

            section(ui, "Icon");
            group_wrap(ui, |ui| {
                if crate::theme::icon_toggle(ui, icon.is_empty() && custom.is_empty(), "●", "Dot")
                    .clicked()
                {
                    icon.clear();
                    custom.clear();
                }
                // glyph buttons come first; shape images copy their size so the grid stays even
                let mut tile = vec2(0.0, 0.0);
                for (g, name) in MARKER_ICONS {
                    let on = custom.is_empty() && icon == g;
                    let clicked = if let Some(png) = crate::amenities::svg_png(g) {
                        // shape icons are drawn from their bundled SVG, like the amenity library
                        let t = svg_texture(ui, g, png);
                        ui.add(
                            egui::Button::image(egui::Image::new((t, vec2(14.0, 14.0))))
                                .min_size(tile)
                                .selected(on),
                        )
                        .on_hover_text(name)
                        .clicked()
                    } else {
                        let r = crate::theme::icon_toggle(ui, on, g, name);
                        tile = tile.max(r.rect.size());
                        r.clicked()
                    };
                    if clicked {
                        (*icon, *custom) = (g.into(), String::new());
                    }
                }
            });
            ui.collapsing("More icons", |ui| {
                if let Some(k) = amenity_picker(ui, icon) {
                    (*icon, *custom) = (k.into(), String::new());
                }
            });
            ui.horizontal(|ui| {
                let label = if custom.is_empty() {
                    "Upload icon…"
                } else {
                    "Replace icon…"
                };
                if ui
                    .button(label)
                    .on_hover_text("PNG, JPEG, WebP or SVG")
                    .clicked()
                    && let Some(p) = rfd::FileDialog::new()
                        .add_filter("Image", &crate::import::IMAGE_EXT)
                        .pick_file()
                {
                    match import_icon(&p) {
                        Ok(IconKind::Custom { png_base64 }) => {
                            (*custom, app.icon_err) = (png_base64, String::new())
                        }
                        Ok(_) => {}
                        Err(e) => app.icon_err = format!("{e:#}"),
                    }
                }
                if !custom.is_empty() && ui.button("Remove").clicked() {
                    custom.clear();
                }
            });
            if !app.icon_err.is_empty() {
                ui.colored_label(ui.visuals().error_fg_color, &app.icon_err);
            }
            let drawing = crate::amenity_animation::drawing(icon).filter(|_| custom.is_empty());
            let image =
                !custom.is_empty() || crate::amenities::is_picture(icon) || icon.is_empty();
            ui.add_enabled_ui(!locked, |ui| {
                badge.shape_controls(ui, color, image);
                if drawing.is_none() && !image {
                    badge.icon_colour_controls(ui);
                }
            });
            ui.label("Icon border");
            crate::theme::labeled(ui, "Width", |ui| {
                ui.add(Slider::new(border, 0.0..=12.0).clamping(SliderClamping::Edits))
            });
            if *border > 0.0 {
                named_grid(
                    ui,
                    border_style,
                    &[
                        (LineStyle::Solid, "Solid"),
                        (LineStyle::Dashed, "Dashed"),
                        (LineStyle::Dotted, "Dotted"),
                    ],
                    |p, r, style, _, _, _, ink| {
                        let line = [r.left_center(), r.right_center()];
                        let stroke = egui::Stroke::new(2., ink);
                        match style {
                            LineStyle::Solid => { p.line_segment(line, stroke); }
                            LineStyle::Dashed => p.extend(egui::Shape::dashed_line(&line, stroke, 5., 3.)),
                            LineStyle::Dotted => p.extend(egui::Shape::dotted_line(&line, ink, 5., 1.5)),
                        }
                    },
                );
                colour(ui, "marker_border", border_color);
                let mut a = border_color[3] as f32 / 255.0;
                if percent(ui, &mut a, "Border opacity %") {
                    border_color[3] = (a * 255.0).round() as u8;
                }
            }

            section(ui, "Animation");
            named_grid(
                ui,
                anim,
                &[
                    (MarkerAnim::None, "None"),
                    (MarkerAnim::Fade, "Fade"),
                    (MarkerAnim::Pop, "Pop"),
                    (MarkerAnim::Drop, "Drop"),
                    (MarkerAnim::Grow, "Grow"),
                    (MarkerAnim::Pulse, "Pulse"),
                ],
                |p, r, effect, _, t, _, ink| {
                    let (scale, alpha, drop) = crate::scene::marker_motion(effect, t * crate::scene::MARKER_IN);
                    let radius = r.width() * 0.35;
                    let at = r.center() - vec2(0., drop * r.height());
                    p.circle_filled(at, radius * scale, ink.gamma_multiply(alpha));
                    if effect == MarkerAnim::Pulse {
                        p.circle_stroke(at, radius * (1.2 + t), (1.5, ink.gamma_multiply(1. - t * 0.7)));
                    }
                },
            );
            crate::theme::labeled(ui, "Appears at (s)", |ui| {
                ui.add(
                    DragValue::new(appear)
                        .range(0.0..=dur)
                        .speed(0.1)
                        .fixed_decimals(1)
                        .clamp_existing_to_range(false),
                )
            });
            ui.add_enabled_ui(!locked, |ui| {
                section(ui, "Exit effect");
                let previous = MarkerExit::resolve(*exit, *fade_out);
                let mut selected = previous;
                named_grid(
                    ui,
                    &mut selected,
                    &[
                        (MarkerExit::None, "None"),
                        (MarkerExit::Fade, "Fade"),
                        (MarkerExit::ZoomOut, "Zoom out"),
                    ],
                    |p, r, effect, _, t, _, ink| {
                        let remaining = if t == 1. { 1. } else { 1. - t };
                        let scale = if effect == MarkerExit::ZoomOut { remaining } else { 1. };
                        let alpha = if effect == MarkerExit::Fade { remaining } else { 1. };
                        p.circle_filled(r.center(), r.width() * 0.35 * scale, ink.gamma_multiply(alpha));
                    },
                );
                if selected != previous {
                    *exit = Some(selected);
                    if selected != MarkerExit::None && *fade_out <= 0. {
                        *fade_out = 0.5;
                    }
                }
                if selected != MarkerExit::None {
                    crate::theme::labeled(ui, "Exit length (s)", |ui| {
                        ui.add(Slider::new(fade_out, 0.0..=5.0).clamping(SliderClamping::Edits))
                    });
                }
                let mut project_end = end.is_none();
                if ui.checkbox(&mut project_end, "End with project").changed() {
                    *end = if project_end {
                        None
                    } else {
                        Some(dur.max(*appear + 0.1))
                    };
                }
                if let Some(end) = end {
                    crate::theme::labeled(ui, "Ends at (s)", |ui| {
                        ui.add(
                            DragValue::new(end)
                                .range((*appear + 0.1)..=dur.max(*appear + 0.1))
                                .speed(0.1)
                                .clamp_existing_to_range(false),
                        )
                    });
                }
            });
            if let Some(drawing) = drawing {
                ui.label("Icon motion");
                let mut style = amenity_animation.unwrap_or_default();
                let clip_start = animation_span.map_or(*appear, |span| span[0]);
                style.controls(ui, time - clip_start, drawing);
                style.normalize();
                amenity_animation = (style != Default::default()).then_some(style);
            }

            if pinned && !attached {
                ui.add_enabled_ui(!locked, |ui| {
                    object_path_action = object_path_controls(
                        ui,
                        &mut model_motion.path,
                        &route_choices,
                        [*appear, end.unwrap_or(dur), dur],
                        time,
                        &mut seek,
                    );
                });
            }
        }
        Layer::Title {
            anchor,
            text,
            pos,
            size,
            rotation,
            start,
            end,
            width,
            font,
            color,
            outline,
            outline_color,
            background,
            align,
            anim,
            text_style,
            case,
            count,
            warp,
            gradient,
            lighting,
            map_text,
            ..
        } => {
            if anchor.is_some() && !attached {
                crate::map_text::inspector(ui, map_text, app_zoom);
            }
            ui.add(
                TextEdit::multiline(text)
                    .desired_rows(2)
                    .desired_width(f32::INFINITY)
                    .hint_text("Text"),
            );
            span(ui, start, end, dur);
            section(ui, "Typography");
            let [min, max] = crate::keyframes::TITLE_SIZE;
            let seek_ref = &mut seek;
            let size_track = &mut transform.size;
            let size_ui: Box<dyn FnOnce(&mut Ui) + '_> = Box::new(move |ui: &mut Ui| {
                keyed_font_size(ui, size, size_track, time, min..=max, seek_ref)
            });
            let mut st = TextStyle {
                font: font.clone(),
                align: *align,
                ..text_style.clone()
            };
            let effective = st.clone();
            typography(
                ui,
                &mut st,
                &font_list,
                Typo {
                    size_ui: Some(size_ui),
                    case: Some(case),
                    color: Some(color),
                    align: true,
                    look: Some(Look {
                        outline: Some((outline, outline_color)),
                        background: Some(background),
                        lighting: Some(lighting),
                    }),
                    ..Default::default()
                },
            );
            if st != effective {
                (*font, *align, *text_style) = (st.font.clone(), st.align, st);
            }
            let mut pct = *width * 100.0;
            if crate::theme::labeled(ui, "Box width %", |ui| {
                ui.add(Slider::new(&mut pct, 0.0..=100.0).clamping(SliderClamping::Always))
            })
            .on_hover_text("0 = one line, no wrapping")
            .changed()
            {
                *width = pct / 100.0;
            }
            section(ui, "Colour");
            crate::text_fill::inspector(ui, *color, gradient);
            alpha(ui, color, "Opacity %");
            section(ui, "Border");
            crate::theme::labeled(ui, "Width", |ui| {
                ui.add(Slider::new(outline, 0.0..=12.0).clamping(SliderClamping::Edits))
            })
            .on_hover_text("0 = a soft shadow instead");
            if *outline > 0.0 {
                colour(ui, "text_outline", outline_color);
                alpha(ui, outline_color, "Border opacity %");
            }
            crate::text_lighting::inspector(ui, lighting, false);
            section(ui, "Background");
            colour(ui, "text_bg", background);
            alpha(ui, background, "Opacity %");
            section(ui, "Animation");
            named_grid(
                ui,
                anim,
                &[
                    (TextAnim::None, "None"),
                    (TextAnim::Fade, "Fade"),
                    (TextAnim::Rise, "Slide up"),
                    (TextAnim::Slide, "Slide sideways"),
                    (TextAnim::Pop, "Zoom"),
                    (TextAnim::Typewriter, "Typewriter"),
                    (TextAnim::WaterFill, "Water fill"),
                ],
                text_animation_icon,
            );
            if crate::inspector::advanced(ui) {
                property_value(
                    ui,
                    "Rotation °",
                    rotation,
                    &mut transform.rotation,
                    time,
                    (-180.0..=180.0, 1.0, true),
                    &mut seek,
                );
                if anchor.is_none() {
                    section(ui, "Position");
                    property_value(
                        ui,
                        "Horizontal %",
                        &mut pos[0],
                        &mut transform.x,
                        time,
                        (0.0..=1.0, 100.0, false),
                        &mut seek,
                    );
                    property_value(
                        ui,
                        "Vertical %",
                        &mut pos[1],
                        &mut transform.y,
                        time,
                        (0.0..=1.0, 100.0, false),
                        &mut seek,
                    );
                }
                text_warp_ui(
                    ui,
                    warp,
                    model_attached || (anchor.is_some() && map_text.is_some()),
                    &mut app.media_warp_edit,
                    &mut app.media_mask_edit,
                );
            }
            counter_controls(ui, count);
        }
        Layer::Popup {
            png_base64,
            title,
            caption,
            width,
            start,
            end,
            pin,
            collapsed,
            anim,
            theme,
            zoom_scale,
            ref_zoom,
            text_style,
            text_size,
            ..
        } => {
            span(ui, start, end, dur);
            section(ui, "Content");
            ui.label("Title");
            field(ui, title, "Title");
            ui.label("Caption");
            ui.add(
                TextEdit::multiline(caption)
                    .desired_rows(2)
                    .desired_width(f32::INFINITY)
                    .hint_text("Caption"),
            );
            crate::theme::labeled(ui, "Card width", |ui| {
                ui.add(Slider::new(width, 200.0..=900.0).clamping(SliderClamping::Edits))
            });
            let label = if png_base64.is_empty() {
                "Choose image…"
            } else {
                "Replace image…"
            };
            if ui.button(label).clicked()
                && let Some(p) = rfd::FileDialog::new()
                    .add_filter("Image", &crate::import::IMAGE_EXT)
                    .pick_file()
            {
                match crate::import::import_photo(&p) {
                    Ok(b) => (*png_base64, app.icon_err) = (b.into(), String::new()),
                    Err(e) => app.icon_err = format!("{e:#}"),
                }
            }
            if !app.icon_err.is_empty() {
                ui.colored_label(ui.visuals().error_fg_color, &app.icon_err);
            }
            section(ui, "Pin");
            let mut glyph = pin.as_str();
            if named_grid(ui, &mut glyph, &POPUP_PINS, |p, r, g, _, _, _, ink| {
                p.text(r.center(), egui::Align2::CENTER_CENTER, g, egui::FontId::proportional(r.width()), ink);
            }) {
                *pin = glyph.to_owned();
            }
            section(ui, "Card");
            card_row(ui, |ui, size| {
                named_row(ui, size, collapsed, &[(false, "Show"), (true, "Hide")],
                    |p, r, hide, _, _, _, ink| {
                        let eye = if hide { crate::theme::icon::EYE_OFF } else { crate::theme::icon::EYE };
                        p.text(r.center(), egui::Align2::CENTER_CENTER, eye, egui::FontId::proportional(r.width()), ink);
                    });
                named_row(ui, size, theme, &[
                    (CardTheme::Light, "Light"), (CardTheme::Dark, "Dark"),
                    (CardTheme::Glass, "Glass"), (CardTheme::Polaroid, "Polaroid"),
                ], |p, r, theme, _, _, _, ink| {
                    let (fill, photo) = match theme {
                        CardTheme::Light | CardTheme::Polaroid => (ink, Color32::from_gray(45)),
                        CardTheme::Dark => (Color32::from_gray(45), ink),
                        CardTheme::Glass => (ink.gamma_multiply(0.22), ink),
                    };
                    p.rect(r, 3., fill, (1., ink), egui::StrokeKind::Inside);
                    let mut inner = r.shrink(3.);
                    if theme == CardTheme::Polaroid { inner.max.y -= r.height() * 0.2; }
                    image_symbol(p, inner, photo);
                });
            });
            if ui.checkbox(zoom_scale, "Size follows zoom").changed() && *zoom_scale {
                *ref_zoom = app_zoom;
            }
            section(ui, "Typography");
            typography(
                ui,
                text_style,
                &font_list,
                Typo {
                    size: Some((text_size, 12.0..=80.0)),
                    align: true,
                    ..Default::default()
                },
            );
            section(ui, "Animation");
            named_grid(
                ui,
                anim,
                &[
                    (PopAnim::Pop, "Pop"),
                    (PopAnim::Fade, "Fade"),
                    (PopAnim::Rise, "Rise"),
                    (PopAnim::Grow, "Grow"),
                ],
                    |p, r, _, key, t, _, ink| anim_icon(p, r, key, t, ink),
            );
        }
        Layer::Overlay {
            media,
            name,
            png_base64,
            aspect,
            center,
            width_km,
            rotation,
            opacity,
            anim,
            start,
            end,
        } => {
            let replace = if media.video.is_some() { "Replace video with image…" } else { "Replace image…" };
            if ui.add_enabled(!locked, egui::Button::new(replace)).clicked()
                && let Some(p) = rfd::FileDialog::new()
                    .add_filter("Image", &crate::import::IMAGE_EXT)
                    .pick_file()
            {
                match crate::import::import_overlay(&p) {
                    Ok((b, a)) => {
                        (*png_base64, *aspect, app.icon_err) = (b.into(), a, String::new());
                        media.video = None;
                        media.person_matte = None;
                        media.video_people_matte = false;
                        media.prepared_people_matte = None;
                    }
                    Err(e) => app.icon_err = format!("{e:#}"),
                }
            }
            if !app.icon_err.is_empty() {
                ui.colored_label(ui.visuals().error_fg_color, &app.icon_err);
            }
            ui.add_enabled_ui(!locked, |ui| {
                crate::media::inspector(
                    ui,
                    media,
                    *aspect,
                    app.project.export.size(),
                    model_attached,
                    (&mut media_motion, time, &mut seek),
                    (
                        layer_id,
                        if media.video.is_some() {
                            crate::media::ColorSample::Video(overlay_frame)
                        } else {
                            crate::media::ColorSample::Image(png_base64)
                        },
                    ),
                );
                if !model_attached {
                    let center = model_motion
                        .path
                        .as_ref()
                        .filter(|_| !attached && !media.screen)
                        .and_then(|path| path.sample(time).ok())
                        .map_or_else(
                            || {
                                [
                                    media_motion.longitude.sample(time, center[0], true),
                                    media_motion.latitude.sample(time, center[1], false),
                                ]
                            },
                            |(position, _)| position,
                        );
                    crate::media::callout_inspector(ui, media, center);
                }
            });
            if media.video.is_none() {
                crate::person_matte::inspector(
                    ui,
                    &mut app.person_matte_job,
                    media,
                    png_base64,
                    layer_id,
                    locked,
                );
            }
            if !model_attached && media.mask.len() >= 3
                && ui
                    .checkbox(&mut app.media_mask_edit, "Edit mask on canvas")
                    .changed()
                    && app.media_mask_edit
                {
                    app.media_warp_edit = false;
                }
            if crate::inspector::advanced(ui) {
                if !model_attached
                    && ui
                        .checkbox(&mut app.media_warp_edit, "Edit perspective on canvas")
                        .changed()
                    && app.media_warp_edit
                {
                    app.media_mask_edit = false;
                }
            }
            if let Some(video) = &mut media.video {
                let available = crate::person_matte::available();
                let prepared = media.prepared_people_matte.is_some();
                ui.add_enabled(!locked && (available || prepared || media.video_people_matte),
                    egui::Checkbox::new(&mut media.video_people_matte, "Mask people in video"))
                    .on_hover_text("Separate people from the background using prepared masks or on-device segmentation.")
                    .on_disabled_hover_text(crate::person_matte::VIDEO_UNAVAILABLE);
                if !available && !prepared && media.video_people_matte {
                    ui.colored_label(
                        ui.visuals().error_fg_color,
                        crate::person_matte::VIDEO_UNAVAILABLE,
                    );
                } else if media.video_people_matte
                    && media
                        .prepared_people_matte
                        .as_ref()
                        .is_some_and(|sequence| {
                            video
                                .mask_source_range()
                                .into_iter()
                                .any(|time| !sequence.covers(time))
                        })
                {
                    ui.weak(if available {
                        "Live masking covers footage outside the saved trim."
                    } else {
                        "Portable masks cover only part of this trim."
                    });
                }
                if let Some(job) = app
                    .video_people_job
                    .as_ref()
                    .filter(|job| job.id == layer_id)
                {
                    ui.add(egui::ProgressBar::new(job.progress() as f32 / 100.0).show_percentage());
                    if ui
                        .add_enabled(
                            !job.cancelled(),
                            egui::Button::new("Cancel mask preparation"),
                        )
                        .clicked()
                    {
                        job.cancel();
                    }
                } else if media.video_people_matte || prepared {
                    ui.horizontal_wrapped(|ui| {
                        if available && media.video_people_matte {
                            let label = if prepared { "Rebuild portable masks" } else { "Prepare portable masks" };
                            if ui.add_enabled(!locked && app.video_people_job.is_none(), egui::Button::new(label))
                                .on_hover_text("Save masks for the current video trim in the project for use on Windows and macOS. Supports up to 1,200 source frames and 24 MiB.")
                                .clicked()
                            {
                                match crate::person_matte::sequence::Job::start(layer_id, video) {
                                    Ok(job) => {
                                        app.video_people_job = Some(job);
                                        ui.ctx().request_repaint_after(std::time::Duration::from_millis(50));
                                    }
                                    Err(error) => app.status = format!("Could not prepare people masks: {error}"),
                                }
                            }
                        }
                        if prepared && ui.add_enabled(!locked, egui::Button::new("Remove portable masks")).clicked() {
                            media.prepared_people_matte = None;
                        }
                    });
                }
                ui.label(video.path.to_string_lossy());
                crate::theme::labeled(ui, "Source trim (s)", |ui| {
                    ui.add(Slider::new(&mut video.trim, 0.0..=video.duration))
                });
                crate::theme::labeled(ui, "Source length (0 = rest)", |ui| {
                    ui.add(Slider::new(&mut video.used, 0.0..=video.duration))
                });
                crate::theme::labeled(ui, "Playback speed", |ui| {
                    ui.add(Slider::new(&mut video.speed, 0.25..=4.0))
                });
                video.normalize();
                if ui.button("Fit layer to source duration").clicked() {
                    *end = *start + video.play_len();
                }
                if video.has_audio {
                    ui.add_enabled_ui(!locked, |ui| {
                        ui.checkbox(&mut video.muted, "Mute video audio");
                        let mut percent = video.volume * 100.0;
                        if crate::theme::labeled(ui, "Video volume %", |ui| {
                            ui.add(Slider::new(&mut percent, 0.0..=200.0))
                        })
                        .changed()
                        {
                            video.volume = percent / 100.0;
                        }
                        if ui.button("Extract audio to timeline").clicked()
                            && let Some(audio) =
                                video.timeline_audio(name, *start, *end, [*start, *end])
                        {
                            video.muted = true;
                            app.project.audio.push(audio);
                        }
                    });
                }
            }

            span(ui, start, end, dur);
            ui.label("Name");
            field(ui, name, "Name");
            section(ui, "Appearance");
            ui.add_enabled_ui(!locked, |ui| {
                if !model_attached && !media.screen {
                    let wmax = (media_motion.map_width.sample(time, *width_km) * 4.0).max(2000.0);
                    property_value(
                        ui,
                        "Width km",
                        width_km,
                        &mut media_motion.map_width,
                        time,
                        (0.01..=wmax, 1.0, false),
                        &mut seek,
                    );
                    if crate::inspector::advanced(ui) {
                        if attached || model_motion.path.is_none() {
                            crate::model_motion::property(
                                ui,
                                "Longitude",
                                &mut center[0],
                                &mut media_motion.longitude,
                                time,
                                (-180.0..=180.0, 0.0001, true),
                                &mut seek,
                            );
                            crate::model_motion::property(
                                ui,
                                "Latitude",
                                &mut center[1],
                                &mut media_motion.latitude,
                                time,
                                (-85.0..=85.0, 0.0001, false),
                                &mut seek,
                            );
                        }
                    }
                }
                if crate::inspector::advanced(ui) {
                    property_value(
                        ui,
                        "Rotation °",
                        rotation,
                        &mut media_motion.rotation,
                        time,
                        (-180.0..=180.0, 1.0, true),
                        &mut seek,
                    );
                    if ui.small_button("Snap rotation to 15°").clicked() {
                        let value = media_motion.rotation.sample_angle(time, *rotation);
                        media_motion
                            .rotation
                            .edit(time, (value / 15.).round() * 15., rotation);
                    }
                }
                property_value(
                    ui,
                    "Opacity %",
                    opacity,
                    &mut media_motion.opacity,
                    time,
                    (0.0..=1.0, 100.0, false),
                    &mut seek,
                );
            });
            if !attached && !media.screen {
                ui.add_enabled_ui(!locked, |ui| {
                    object_path_action = object_path_controls(
                        ui,
                        &mut model_motion.path,
                        &route_choices,
                        [*start, *end, dur],
                        time,
                        &mut seek,
                    );
                });
            }
            ui.add_enabled_ui(!locked, |ui| {
                use crate::media::Exit;
                section(ui, "Animation");
                named_grid(
                    ui,
                    anim,
                    &[
                        (OverlayAnim::Fade, "Fade"),
                        (OverlayAnim::Grow, "Grow"),
                        (OverlayAnim::Wipe, "Wipe"),
                        (OverlayAnim::Cut, "Cut"),
                    ],
                    |p, r, effect, _, t, _, ink| crate::media::effect_icon(p, r, effect, Exit::Cut, t, ink, false),
                );
                section(ui, "Exit effect");
                named_grid(
                    ui,
                    &mut media.exit,
                    &[
                        (Exit::Fade, "Fade"),
                        (Exit::Shrink, "Shrink"),
                        (Exit::Wipe, "Wipe"),
                        (Exit::Cut, "Cut"),
                    ],
                    |p, r, effect, _, t, _, ink| crate::media::effect_icon(p, r, OverlayAnim::Cut, effect, t, ink, true),
                );
            });
        }
        Layer::Callout {
            title,
            text,
            style,
            anim,
            fill,
            text_color,
            accent,
            border,
            box_width,
            box_detail,
            pointer_side,
            size,
            offset,
            screen_anchor,
            scale,
            rotation,
            start,
            end,
            text_style,
            chip,
            photo,
            icon,
            accent2,
            leader,
            dot,
            loop_fx,
            speed,
            ..
        } => {
            let basic = style.group() == CalloutGroup::Basic;
            let signage = style.group() == CalloutGroup::Signage;
            let uses = style.uses();
            let name = crate::project::CALLOUTS
                .iter()
                .find(|p| {
                    p.style == *style
                        && (p.style != CalloutStyle::Social || p.icon == icon.as_str())
                })
                .map_or("Callout", |p| p.name);
            ui.horizontal_wrapped(|ui| {
                ui.weak(name);
                if ui
                    .button("Change style…")
                    .on_hover_text("Pick another look; the texts and photo stay")
                    .clicked()
                {
                    restyle = true;
                }
            });
            if crate::inspector::advanced(ui) {
                if let Some(at) = screen_anchor {
                    crate::theme::labeled(ui, "Pin across", |ui| {
                        ui.add(Slider::new(&mut at[0], 0.0..=1.0).clamping(SliderClamping::Edits))
                    });
                    crate::theme::labeled(ui, "Pin down", |ui| {
                        ui.add(Slider::new(&mut at[1], 0.0..=1.0).clamping(SliderClamping::Edits))
                    });
                }
                crate::theme::labeled(ui, "Overall scale", |ui| {
                    ui.add(Slider::new(scale, 0.1..=4.0).clamping(SliderClamping::Edits))
                });
                property_value(
                    ui,
                    "Rotation °",
                    rotation,
                    &mut transform.rotation,
                    time,
                    (-180.0..=180.0, 1.0, true),
                    &mut seek,
                );
            }
            field(ui, title, "Title");
            if uses.body || basic {
                let hint = if *style == CalloutStyle::ReSpec {
                    "One line per feature, | starts a new one"
                } else {
                    "Details (optional)"
                };
                ui.add(
                    TextEdit::multiline(text)
                        .desired_rows(2)
                        .desired_width(f32::INFINITY)
                        .hint_text(hint),
                );
            }
            if uses.chip {
                field(
                    ui,
                    chip,
                    if signage {
                        "Third line (optional)"
                    } else {
                        "Tag, badge or price (| splits it in two)"
                    },
                );
            }
            if basic {
                field(ui, box_detail, "Third line (optional)");
            }
            span(ui, start, end, dur);
            if basic {
                section(ui, "Style");
                chips(
                    ui,
                    style,
                    &[
                        (CalloutStyle::Box, "Box"),
                        (CalloutStyle::Bubble, "Bubble"),
                        (CalloutStyle::Pill, "Pill"),
                        (CalloutStyle::Underline, "Underline"),
                        (CalloutStyle::Tag, "Tag"),
                        (CalloutStyle::Minimal, "Minimal"),
                    ],
                );
            }
            if uses.photo {
                section(
                    ui,
                    if *style == CalloutStyle::IntroLogo {
                        "Logo image"
                    } else {
                        "Photo"
                    },
                );
                ui.horizontal(|ui| {
                    let label = match (*style == CalloutStyle::IntroLogo, photo.is_empty()) {
                        (true, true) => "Choose logo…",
                        (true, false) => "Replace logo…",
                        (false, true) => "Choose photo…",
                        (false, false) => "Replace photo…",
                    };
                    if ui.button(label).clicked()
                        && let Some(p) = rfd::FileDialog::new()
                            .add_filter("Image", &crate::import::IMAGE_EXT)
                            .pick_file()
                    {
                        match crate::import::import_photo(&p) {
                            Ok(b) => (*photo, app.icon_err) = (b.into(), String::new()),
                            Err(e) => app.icon_err = format!("{e:#}"),
                        }
                    }
                    if !photo.is_empty() && ui.button("Remove").clicked() {
                        *photo = Default::default();
                    }
                });
                if !app.icon_err.is_empty() {
                    ui.colored_label(ui.visuals().error_fg_color, &app.icon_err);
                }
            }
            if uses.icon {
                section(ui, "Icon");
                ui.horizontal_wrapped(|ui| {
                    for (g, tip) in CALLOUT_ICONS {
                        if ui
                            .selectable_label(
                                icon.as_str() == *g,
                                egui::RichText::new(*g).size(17.0),
                            )
                            .on_hover_text(*tip)
                            .clicked()
                        {
                            *icon = (*g).into();
                        }
                    }
                });
            }
            section(ui, "Typography");
            let [min, max] = crate::keyframes::CALLOUT_SIZE;
            typography(
                ui,
                text_style,
                &font_list,
                Typo {
                    size_ui: Some(Box::new(|ui| {
                        keyed_font_size(ui, size, &mut transform.size, time, min..=max, &mut seek)
                    })),
                    color: Some(text_color),
                    align: true,
                    look: Some(Look::default()),
                    ..Default::default()
                },
            );
            section(ui, if basic { "Box" } else { "Fill" });
            colour(ui, "callout_fill", fill);
            alpha(ui, fill, "Opacity %");
            section(
                ui,
                if basic {
                    "Line and border"
                } else {
                    "Accent and line"
                },
            );
            colour(ui, "callout_accent", accent);
            alpha(ui, accent, "Opacity %");
            if basic {
                crate::theme::labeled(ui, "Border width", |ui| {
                    ui.add(Slider::new(border, 0.0..=8.0).clamping(SliderClamping::Edits))
                });
            } else {
                section(ui, "Second colour");
                colour(ui, "callout_accent2", accent2);
            }
            section(ui, "Line to anchor");
            chips(
                ui,
                leader,
                &[
                    (Leader::Straight, "Straight"),
                    (Leader::Elbow, "Elbow"),
                    (Leader::Diagonal, "Diagonal"),
                    (Leader::None, "None"),
                ],
            );
            if !basic {
                ui.label("Mark on the place");
                chips(
                    ui,
                    dot,
                    &[
                        (Dot::Circle, "Dot"),
                        (Dot::Ring, "Ring"),
                        (Dot::Diamond, "Diamond"),
                        (Dot::None, "None"),
                    ],
                );
            }
            if basic || signage {
                section(ui, "Box");
                if basic {
                    let mut fixed = box_width.is_some();
                    if ui.checkbox(&mut fixed, "Fixed width").changed() {
                        *box_width = fixed.then_some(crate::callout::SIGN_WIDTH);
                    }
                }
                if signage || box_width.is_some() {
                    let [min, max] = crate::callout::SIGN_WIDTH_RANGE;
                    let mut width = box_width.unwrap_or(crate::callout::SIGN_WIDTH);
                    if crate::theme::labeled(ui, "Width (px)", |ui| {
                        ui.add(Slider::new(&mut width, min..=max))
                    })
                    .changed()
                    {
                        *box_width = Some(width);
                    }
                }
                if signage {
                    crate::theme::labeled(
                        ui,
                        if *style == CalloutStyle::HairlineLabel {
                            "Line width"
                        } else {
                            "Border width"
                        },
                        |ui| ui.add(Slider::new(border, 0.0..=12.0)),
                    );
                }
            }
            section(ui, "Box position");
            use crate::callout::PointerSide;
            if *leader != Leader::None {
                ui.label("Pointer side");
                chips(
                    ui,
                    pointer_side,
                    &[
                        (PointerSide::Auto, "Auto"),
                        (PointerSide::Top, "Top"),
                        (PointerSide::Right, "Right"),
                        (PointerSide::Bottom, "Bottom"),
                        (PointerSide::Left, "Left"),
                    ],
                );
            }
            ui.horizontal(|ui| {
                let sampled = [
                    transform.x.sample(time, offset[0]),
                    transform.y.sample(time, offset[1]),
                ];
                let mut distance = sampled[0].hypot(sampled[1]);
                ui.label("Anchor distance (px)").on_hover_text(
                    "Distance from the pin to the box centre at 1080p, before scale.",
                );
                if ui
                    .add(
                        DragValue::new(&mut distance)
                            .range(0.0..=1200.0)
                            .clamp_existing_to_range(false)
                            .speed(1.),
                    )
                    .changed()
                {
                    let [x, y] = pointer_side.offset_at_distance(sampled, distance);
                    transform.x.edit(time, x, &mut offset[0]);
                    transform.y.edit(time, y, &mut offset[1]);
                }
            });
            if crate::inspector::advanced(ui) {
                let [min, max] = crate::keyframes::CALLOUT_OFFSET;
                property_value(
                    ui,
                    "Across (px)",
                    &mut offset[0],
                    &mut transform.x,
                    time,
                    (min..=max, 1., false),
                    &mut seek,
                );
                property_value(
                    ui,
                    "Up / down (px)",
                    &mut offset[1],
                    &mut transform.y,
                    time,
                    (min..=max, 1., false),
                    &mut seek,
                );
            }
            section(ui, "Animation");
            anim_grid(
                ui,
                anim,
                &[
                    (CalloutAnim::None, "None"),
                    (CalloutAnim::Fade, "Fade"),
                    (CalloutAnim::Pop, "Pop"),
                    (CalloutAnim::Draw, "Draw line"),
                    (CalloutAnim::Slide, "Slide"),
                    (CalloutAnim::Wipe, "Wipe"),
                    (CalloutAnim::Open, "Open out"),
                    (CalloutAnim::Drop, "Drop"),
                    (CalloutAnim::Rise, "Rise"),
                ],
            );
            if signage {
                crate::theme::labeled(ui, "Animation duration ×", |ui| {
                    ui.add(Slider::new(speed, 0.2..=5.0).clamping(SliderClamping::Edits))
                });
            } else if !basic {
                ui.label("Looping effect");
                card_grid(
                    ui,
                    loop_fx,
                    &[(false, "Off"), (true, "Looping glow")],
                    |p, r, _, k, t, g, b| crate::inspector::circle_demo(p, r, k, t, g, b),
                );
                if *loop_fx {
                    crate::theme::labeled(ui, "Effect speed", |ui| {
                        ui.add(Slider::new(speed, 0.2..=5.0).clamping(SliderClamping::Edits))
                    });
                }
            }
        }
        Layer::Chart {
            chart_type,
            diagram,
            title,
            labels,
            series,
            show_values,
            show_legend,
            show_grid,
            background,
            text_color,
            font,
            highlight,
            anim,
            size,
            scale,
            rotation,
            pos,
            start,
            end,
            text_style,
            prefix,
            suffix,
            full_numbers,
            headline,
            sweep,
            buttons,
        } => {
            span(ui, start, end, dur);
            section(ui, "Style");
            let prior = *chart_type;
            chart_kind_chips(ui, chart_type);
            if prior != *chart_type {
                crate::chart_diagram::select(*chart_type, size, diagram, chart_aspect);
                if chart_type.diagram_ratio().is_some() && text_style.font.is_empty() {
                    text_style.font = "Inter".into();
                }
                if *chart_type == ChartKind::Calendar && title == "Chart" {
                    title.clear();
                }
            }
            let is_diagram = chart_type.diagram_ratio().is_some();
            chart_look(ui, background, text_color);
            let title_label = if *chart_type == ChartKind::Calendar {
                "Header bar text"
            } else {
                "Title"
            };
            ui.label(title_label);
            field(ui, title, title_label);
            section(ui, "Data");
            if is_diagram {
                crate::chart_diagram::controls(ui, *chart_type, diagram);
            } else {
                crate::chart_table::editor(ui, labels, series, *chart_type);
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label("Prefix");
                        ui.add(
                            TextEdit::singleline(prefix)
                                .desired_width(110.0)
                                .hint_text("$"),
                        );
                    });
                    ui.vertical(|ui| {
                        ui.label("Suffix");
                        ui.add(
                            TextEdit::singleline(suffix)
                                .desired_width(110.0)
                                .hint_text("%"),
                        );
                    });
                });
                if !series.is_empty() {
                    section(ui, "Accent colour");
                    colour(ui, "chart_accent", &mut series[0].color);
                }
            }
            section(ui, "Typography");
            typography(
                ui,
                text_style,
                &font_list,
                Typo {
                    size: Some((font, 10.0..=60.0)),
                    color: Some(text_color),
                    align: true,
                    ..Default::default()
                },
            );
            section(ui, "Background");
            colour(ui, "chart_bg", background);
            alpha(ui, background, "Opacity %");
            section(ui, "Size");
            let pct = |ui: &mut Ui, v: &mut f32, lo: f32, hi: f32, name: &str| {
                let mut p = *v * 100.0;
                if crate::theme::labeled(ui, name, |ui| {
                    ui.add(Slider::new(&mut p, lo..=hi).clamping(SliderClamping::Always))
                })
                .changed()
                {
                    *v = p / 100.0;
                }
            };
            if crate::inspector::advanced(ui) {
                let [x, y] = pos;
                for (label, value, track) in [
                    ("Across (%)", x, &mut transform.x),
                    ("Down (%)", y, &mut transform.y),
                ] {
                    property_value(
                        ui,
                        label,
                        value,
                        track,
                        time,
                        (0.0..=1.0, 100.0, false),
                        &mut seek,
                    );
                }
            }
            let height_factor = if is_diagram { chart_aspect } else { 1. };
            let original_width = size[0];
            let mut ratio = size[1] / (size[0].max(0.01) * height_factor);
            pct(ui, &mut size[0], 8.0, 100.0, "Width (%)");
            if crate::theme::labeled(ui, "Height / width", |ui| {
                ui.add(Slider::new(&mut ratio, 0.2..=3.0).clamping(SliderClamping::Always))
            })
            .changed()
            {
                size[1] =
                    (size[0] * ratio * height_factor).clamp(0.05, if is_diagram { 5. } else { 1. });
            } else if is_diagram && original_width != size[0] {
                size[1] = (size[0] * ratio * height_factor).clamp(0.05, 5.);
            }
            if crate::inspector::advanced(ui) {
                let [min, max] = crate::keyframes::CHART_SCALE;
                property_value(
                    ui,
                    "Overall scale %",
                    scale,
                    &mut transform.size,
                    time,
                    (min..=max, 100.0, false),
                    &mut seek,
                );
                property_value(
                    ui,
                    "Rotation °",
                    rotation,
                    &mut transform.rotation,
                    time,
                    (-180.0..=180.0, 1.0, true),
                    &mut seek,
                );
            }
            if !is_diagram {
                section(ui, "Options");
                if *chart_type == ChartKind::HighlightColumns {
                    ui.checkbox(headline, "Big value with a label chip");
                    ui.checkbox(sweep, "Highlight sweeps across each bar");
                    if !*sweep && !labels.is_empty() {
                        egui::ComboBox::from_id_salt("chart_highlight")
                            .selected_text(labels.get(*highlight).cloned().unwrap_or_default())
                            .show_ui(ui, |ui| {
                                for (i, l) in labels.iter().enumerate() {
                                    ui.selectable_value(highlight, i, l);
                                }
                            });
                    }
                }
                let mut pair = buttons.is_some();
                if ui.checkbox(&mut pair, "Button pair, top right").changed() {
                    *buttons = pair.then(|| ("Day".to_string(), "Week".to_string()));
                }
                if let Some((l, r)) = buttons {
                    ui.horizontal(|ui| {
                        ui.add(
                            TextEdit::singleline(l)
                                .desired_width(110.0)
                                .hint_text("Left button"),
                        );
                        ui.add(
                            TextEdit::singleline(r)
                                .desired_width(110.0)
                                .hint_text("Right button"),
                        );
                    });
                }
                ui.checkbox(show_values, "Show values on the chart");
                ui.checkbox(show_legend, "Legend");
                ui.checkbox(show_grid, "Grid lines");
                ui.checkbox(full_numbers, "Full numbers (no shortening)");
            }
            section(ui, "Animation");
            anim_grid(
                ui,
                anim,
                &[
                    (ChartAnim::None, "None"),
                    (ChartAnim::Fade, "Fade"),
                    (ChartAnim::Grow, "Grow"),
                ],
            );
        }
        Layer::Model(model) => {
            if let Some(crate::model_playback::InfoState::Error(error)) = &model_clips {
                ui.colored_label(ui.visuals().error_fg_color, error);
                if ui.button("Retry clip details").clicked() {
                    retry_model_clips = true;
                }
            }
            ui.add_enabled_ui(!locked, |ui| {
                if ui
                    .button(if model_motion.path.is_some() {
                        "Re-draw model path"
                    } else {
                        "Draw model path"
                    })
                    .clicked()
                {
                    draw_layer_path = true;
                }
                if ui.button("Draw curved model path").clicked() {
                    draw_layer_curve = true;
                }
                if let Some(path) = &model_motion.path
                    && ui
                        .button(if path.curve.is_empty() {
                            "Enable path curve handles"
                        } else {
                            "Remove path curve handles"
                        })
                        .clicked()
                {
                    path_curves = Some(path.curve.is_empty());
                }
                if !route_choices.is_empty() {
                    ui.menu_button("Copy motion path from route…", |ui| {
                        for idx in &route_choices {
                            if ui.button(format!("Line {}", idx + 1)).clicked() {
                                capture_path = Some((*idx, model.start, model.end));
                                ui.close();
                            }
                        }
                    });
                }
                if !app.icon_err.is_empty() {
                    ui.colored_label(ui.visuals().error_fg_color, &app.icon_err);
                }
                if let Some(info) = &model_clips {
                    model_motion.playback.controls(ui, info);
                }
                let before = [model.start, model.end];
                model_motion.controls(ui, model, time, dur, &mut seek);
                if before != [model.start, model.end] && animation_span.is_none() {
                    animation_span = Some(before);
                }
                face_camera = ui
                    .add_enabled(app.map_rect.is_positive(), egui::Button::new("Face camera"))
                    .on_hover_text("Turn the model toward the camera")
                    .clicked();
                ui.label("Source up axis");
                use crate::model3d::UpAxis;
                chips(
                    ui,
                    &mut model.up_axis,
                    &[(UpAxis::Y, "Y up"), (UpAxis::Z, "Z up")],
                );
                section(ui, "Model size");
                model.physical_controls(ui, model_dimensions);
                ui.label("Texture quality");
                use openmapvideo_model3d::model_texture::Quality;
                chips(
                    ui,
                    &mut model.texture_quality,
                    &[
                        (Quality::Full, "Full"),
                        (Quality::Balanced, "Balanced"),
                        (Quality::Light, "Light"),
                    ],
                );
                // project-wide light for every 3D model
                sun.inspector(ui);
                model.shadows.controls(ui, sun);
                model_motion.surface_effects.controls(ui);
                crate::model_fireworks::controls(ui, &mut model_motion.fireworks);
                if let Some(path) = &model_motion.path
                    && ui
                        .add_enabled(
                            path.valid()
                                && time >= model.start
                                && time <= model.end
                                && (time < model.end || model.end >= dur),
                            egui::Button::new("Stop motion here"),
                        )
                        .clicked()
                {
                    freeze_layer_path = true;
                }
            });
        }
        Layer::Region(_) => {}
        Layer::TextFx {
            style,
            text,
            pos,
            anchor,
            size,
            rotation,
            curve,
            full_curve,
            case,
            color,
            accent,
            shadow,
            text_style,
            speed,
            warp,
            gradient,
            lighting,
            count,
            start,
            end,
            map_text,
        } => {
            let name = crate::project::TEXT_FX
                .iter()
                .find(|p| p.style == *style)
                .map_or("Text FX", |p| p.name);
            ui.weak(name);
            span(ui, start, end, dur);
            if anchor.is_some() && !attached {
                crate::map_text::inspector(ui, map_text, app_zoom);
            }
            section(ui, "Text");
            ui.add(
                TextEdit::multiline(text)
                    .desired_rows(3)
                    .desired_width(f32::INFINITY)
                    .hint_text("Main line\nsmall line"),
            );
            section(ui, "Style");
            let presets = &crate::project::TEXT_FX;
            let names = presets.iter().map(|p| (p.style, p.name)).collect::<Vec<_>>();
            let view = crate::geo::View::new(&app.cam, [64., 64.], false);
            named_grid(ui, style, &names, |p, r, kind, _, t, grey, ink| {
                let Some(preset) = presets.iter().find(|preset| preset.style == kind) else { return };
                let mut layer = Layer::new_text_fx(preset, [0.5, 0.5]);
                if let Layer::TextFx { text, size, color, accent, shadow, .. } = &mut layer {
                    *text = "Aa".into();
                    *size = 460.;
                    *color = ink.to_array();
                    *accent = grey.to_array();
                    *shadow = [30, 30, 30, 200];
                }
                crate::textfx::paint(p, &view, r.expand(3.), t * 1.6, &layer);
            });
            section(ui, "Typography");
            typography(
                ui,
                text_style,
                &font_list,
                Typo {
                    case: Some(case),
                    color: Some(color),
                    look: Some(Look {
                        lighting: Some(lighting),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
            );
            crate::theme::labeled(ui, "Curve", |ui| {
                ui.add(Slider::new(curve, -1.0..=1.0).clamping(SliderClamping::Always))
            })
            .on_hover_text("Positive values arch up. Negative values arch down.");
            ui.checkbox(full_curve, "Curve the whole composition")
                .on_hover_text("Bend the text, captions and graphics together.");
            section(ui, "Colours");
            if crate::text_fill::inspector(ui, *color, gradient) {
                alpha(ui, color, "Opacity %");
            }
            ui.label("Outline / accent colour");
            colour(ui, "fx_accent", accent);
            ui.label("Shadow / highlight colour");
            colour(ui, "fx_shadow", shadow);
            crate::text_lighting::inspector(ui, lighting, true);
            section(ui, "Effect");
            crate::theme::labeled(ui, "Effect speed", |ui| {
                ui.add(Slider::new(speed, 0.2..=4.0).clamping(SliderClamping::Always))
            })
            .on_hover_text("1 = the style's own timing; higher = slower, lower = faster");
            section(ui, "Size");
            property_value(
                ui,
                "Font size",
                size,
                &mut transform.size,
                time,
                (12.0..=300.0, 1.0, false),
                &mut seek,
            );
            if crate::inspector::advanced(ui) {
                if anchor.is_none() {
                    property_value(
                        ui,
                        "Horizontal %",
                        &mut pos[0],
                        &mut transform.x,
                        time,
                        (0.0..=1.0, 100.0, false),
                        &mut seek,
                    );
                    property_value(
                        ui,
                        "Vertical %",
                        &mut pos[1],
                        &mut transform.y,
                        time,
                        (0.0..=1.0, 100.0, false),
                        &mut seek,
                    );
                }
                property_value(
                    ui,
                    "Rotation °",
                    rotation,
                    &mut transform.rotation,
                    time,
                    (-180.0..=180.0, 1.0, true),
                    &mut seek,
                );
                text_warp_ui(
                    ui,
                    warp,
                    model_attached || (anchor.is_some() && map_text.is_some()),
                    &mut app.media_warp_edit,
                    &mut app.media_mask_edit,
                );
            }
            counter_controls(ui, count);
            if let Some(a) = anchor
                && ui
                    .button("Fly camera here")
                    .on_hover_text(
                        "Adds or updates a camera stop at the playhead centred on this text",
                    )
                    .clicked()
            {
                fly = Some(vec![*a]);
            }
        }
        Layer::Arrow {
            from,
            to,
            screen,
            scale,
            rotation,
            style,
            color,
            width,
            head,
            curve,
            effect,
            effect_dur,
            taper,
            end_circles,
            ripples,
            count,
            spread,
            speed,
            float: _,
            shadow,
            start,
            end,
            icon,
            circles_at,
            ripples_at,
        } => {
            if crate::inspector::advanced(ui) {
                if let Some(points) = screen {
                    for (i, point) in points.iter_mut().enumerate() {
                        ui.push_id(i, |ui| {
                            ui.label(if i == 0 {
                                "Start on frame"
                            } else {
                                "End on frame"
                            });
                            crate::theme::labeled(ui, "Across", |ui| {
                                ui.add(
                                    Slider::new(&mut point[0], 0.0..=1.0)
                                        .clamping(SliderClamping::Edits),
                                )
                            });
                            crate::theme::labeled(ui, "Down", |ui| {
                                ui.add(
                                    Slider::new(&mut point[1], 0.0..=1.0)
                                        .clamping(SliderClamping::Edits),
                                )
                            });
                        });
                    }
                }
                crate::theme::labeled(ui, "Overall scale", |ui| {
                    ui.add(Slider::new(scale, 0.1..=4.0).clamping(SliderClamping::Edits))
                });
                crate::theme::labeled(ui, "Rotation °", |ui| {
                    ui.add(Slider::new(rotation, -180.0..=180.0).clamping(SliderClamping::Edits))
                });
            }
            span(ui, start, end, dur);
            section(ui, "Arrow style");
            arrow_style_picker(ui, style);
            section(ui, "Colour");
            colour(ui, "arrow", color);
            ui.add_enabled_ui(!locked, |ui| {
                let [min, max] = crate::keyframes::ARROW_WIDTH;
                property_value(
                    ui,
                    "Thickness",
                    width,
                    &mut transform.size,
                    time,
                    (min..=max, 1., false),
                    &mut seek,
                );
            });
            if *style != ArrowStyle::Taper {
                crate::theme::labeled(ui, "Arrowhead size", |ui| {
                    ui.add(Slider::new(head, 0.3..=3.0).clamping(SliderClamping::Always))
                });
            }
            crate::theme::labeled(ui, "Curve", |ui| {
                ui.add(Slider::new(curve, -1.0..=1.0).clamping(SliderClamping::Always))
            })
            .on_hover_text("0 = straight; minus bends the other way");
            match style {
                ArrowStyle::Swoosh => {
                    section(ui, "Effect");
                    card_grid(
                        ui,
                        effect,
                        &[
                            (ArrowFx::FlyIn, "Fly in"),
                            (ArrowFx::Flow, "Flow"),
                            (ArrowFx::Static, "Static"),
                        ],
                        |p, rect, _, key, t, grey, blue| line_demo(p, rect, key, t, grey, blue),
                    );
                }
                ArrowStyle::Taper => {
                    crate::theme::labeled(ui, "Tip width", |ui| {
                        ui.add(Slider::new(taper, 0.0..=1.0).clamping(SliderClamping::Always))
                    })
                    .on_hover_text("Width at B as a share of the start width; lower = thinner tip");
                    for (on, at, label) in [
                        (end_circles, circles_at, "Circles"),
                        (ripples, ripples_at, "Radar ripples"),
                    ] {
                        ui.horizontal(|ui| {
                            ui.checkbox(on, label);
                            ui.add_enabled_ui(*on, |ui| {
                                use crate::project::Ends;
                                for (e, name) in
                                    [(Ends::Start, "Start"), (Ends::End, "End"), (Ends::Both, "Both")]
                                {
                                    if choice(ui, *at == e, name).clicked() {
                                        *at = e;
                                    }
                                }
                            });
                        });
                    }
                    section(ui, "Effect");
                    if *effect == ArrowFx::Flow {
                        *effect = ArrowFx::FlyIn;
                    }
                    card_grid(
                        ui,
                        effect,
                        &[
                            (ArrowFx::FlyIn, "Draws gradually A→B"),
                            (ArrowFx::Static, "Already visible"),
                        ],
                        |p, rect, _, key, t, grey, blue| line_demo(p, rect, key, t, grey, blue),
                    );
                }
                ArrowStyle::Stream => {
                    let mut n = *count as f32;
                    if crate::theme::labeled(ui, "Arrow count", |ui| {
                        ui.add(
                            Slider::new(&mut n, 1.0..=20.0)
                                .step_by(1.0)
                                .clamping(SliderClamping::Always),
                        )
                    })
                    .changed()
                    {
                        *count = n as u32;
                    }
                    crate::theme::labeled(ui, "Spread", |ui| {
                        ui.add(Slider::new(spread, 0.0..=1.0).clamping(SliderClamping::Always))
                    });
                    crate::theme::labeled(ui, "Flight speed", |ui| {
                        ui.add(Slider::new(speed, 0.1..=3.0).clamping(SliderClamping::Always))
                    });
                }
            }
            if *style != ArrowStyle::Stream && *effect != ArrowFx::Static {
                crate::theme::labeled(
                    ui,
                    if *style == ArrowStyle::Taper {
                        "Draw time (s)"
                    } else {
                        "Effect duration (s)"
                    },
                    |ui| {
                        ui.add(Slider::new(effect_dur, 0.2..=10.0).clamping(SliderClamping::Edits))
                    },
                );
            }
            ui.add_space(4.0);
            ui.checkbox(shadow, "Fly above the map (with shadow)");
            if ui
                .add_enabled(screen.is_none(), egui::Button::new("Fly camera here"))
                .on_hover_text(
                    "Adds or updates a camera stop at the playhead that frames the map arrow",
                )
                .clicked()
            {
                fly = Some(vec![*from, *to]);
            }
            section(ui, "Head");
            head_controls(ui, icon, &mut app.icon_err, &recent);
        }
    }
    if app.project.layers[i].supports_layer_opacity() {
        ui.add_enabled_ui(!locked, |ui| {
            layer_opacity_control(ui, &mut transform, time, &mut seek);
        });
    }
    if app.project.meta(i).transform != transform {
        app.project.meta_mut(i).transform = transform;
    }
    if app
        .project
        .meta
        .get(i)
        .is_some_and(|m| m.media_motion != media_motion)
        || !media_motion.is_empty() && app.project.meta.get(i).is_none()
    {
        app.project.meta_mut(i).media_motion = media_motion;
    }
    match object_path_action {
        Some(ObjectPathAction::Draw) => draw_layer_path = true,
        Some(ObjectPathAction::Curve) => draw_layer_curve = true,
        Some(ObjectPathAction::Copy(route, start, end)) => capture_path = Some((route, start, end)),
        Some(ObjectPathAction::Handles(show)) => path_curves = Some(show),
        Some(ObjectPathAction::Freeze) => freeze_layer_path = true,
        None => {}
    }
    if let Some((source, start, end)) = capture_path {
        match crate::motion_path::from_route(&app.project.layers[source], start, end) {
            Ok(path)
                if matches!(
                    app.project.layers[i],
                    Layer::Marker { .. } | Layer::Overlay { .. }
                ) =>
            {
                if crate::map_object_path::install(&mut app.project, i, path.clone()) {
                    model_motion.path = Some(path);
                    app.icon_err.clear();
                }
            }
            Ok(path) => {
                model_motion.path = Some(path);
                app.icon_err.clear();
            }
            Err(error) => app.icon_err = error,
        }
    }
    if app.project.meta(i).model_motion != model_motion {
        app.project.meta_mut(i).model_motion = model_motion;
    }
    if app.project.meta(i).animation_span != animation_span {
        app.project.meta_mut(i).animation_span = animation_span;
    }
    if face_camera {
        let view = app.view(app.map_rect);
        app.icon_err =
            crate::model_motion::face_camera(&mut app.project, i, time, &view, app.cam.bearing)
                .err()
                .unwrap_or_default();
    }
    if app.project.meta(i).amenity_animation != amenity_animation {
        app.project.meta_mut(i).amenity_animation = amenity_animation;
    }
    if let Some(enabled) = path_curves {
        if !crate::model_path_edit::edit(
            &mut app.project,
            i,
            time,
            crate::model_path_edit::Edit::Curves(enabled),
        ) {
            app.icon_err="Curve handles cannot be changed here: check layer visibility, timing and path limits.".into();
        } else {
            app.icon_err.clear();
        }
    }
    if retry_model_clips {
        app.retry_model_clips(i);
    }
    if draw_layer_curve {
        app.begin_layer_curve_path(i);
    }
    if draw_layer_path {
        app.begin_layer_path(i);
    }
    app.project.sun = sun;
    if freeze_layer_path {
        if matches!(
            app.project.layers[i],
            Layer::Marker { .. } | Layer::Overlay { .. }
        ) {
            let rect = app.map_rect;
            let view = app.view(rect);
            crate::map_object_path::freeze(&mut app.project, i, time, &view, rect);
        } else {
            crate::model_motion::freeze_path(&mut app.project, i, time);
        }
    }
    if let Some(time) = seek {
        app.playhead = time;
        app.playing = false;
    }
    relink_video_control(ui, app, i);
    if choose_history_video {
        app.choose_layer_video(i);
    }
    if restyle {
        app.callout_restyle = true;
    }
    if let Some(pts) = fly {
        let size = app.project.export.size();
        // a single point keeps today's zoom; two or more are framed
        let cam = if pts.len() == 1 {
            crate::project::Camera {
                center: pts[0],
                ..app.cam
            }
        } else {
            fit_bounds(&pts, [size[0] as f32, size[1] as f32], 0.15)
        };
        upsert_stop(&mut app.project, app.playhead, cam);
    }
    if let Some(on) = pin {
        let view = app.view(app.map_rect);
        crate::scene::pin_animated_title(
            &mut app.project,
            i,
            &view,
            app.map_rect.size(),
            on,
            app.playhead,
        );
    }
    if crate::inspector::advanced(ui) {
        if matches!(app.project.layers[i], Layer::Overlay { .. }) {
            ui.add_enabled_ui(!locked, |ui| timing_controls(ui, app, i));
        } else if matches!(
            app.project.layers[i],
            Layer::Callout { .. } | Layer::TextFx { .. } | Layer::Title { .. }
        ) {
            timing_controls(ui, app, i);
        }
    }

}

enum ObjectPathAction {
    Draw,
    Curve,
    Copy(usize, f32, f32),
    Handles(bool),
    Freeze,
}

fn object_path_controls(
    ui: &mut Ui,
    path: &mut Option<crate::motion_path::Path>,
    routes: &[usize],
    [start, end, duration]: [f32; 3],
    time: f32,
    seek: &mut Option<f32>,
) -> Option<ObjectPathAction> {
    section(ui, "Path");
    let mut action = None;
    let routes_open = ui.scope_id().with("path_routes_open");
    let mut show_routes = ui
        .data(|d| d.get_temp::<bool>(routes_open))
        .unwrap_or(false);
    let (_, size) = anim_tile_size(ui);
    const LINE: [[f32; 2]; 4] = [[0.0, 1.0], [0.35, 0.4], [0.65, 0.7], [1.0, 0.0]];
    let curve: Vec<[f32; 2]> = (0..=24)
        .map(|k| {
            // S-curve from bottom left to top right
            let u = k as f32 / 24.0;
            [
                u,
                0.5 + 0.5 * (std::f32::consts::PI * (u + 0.5)).sin() * (1.0 - u * 0.2),
            ]
        })
        .collect();
    const ROUTE: [[f32; 2]; 5] = [
        [0.0, 0.8],
        [0.3, 0.8],
        [0.45, 0.25],
        [0.75, 0.25],
        [1.0, 0.0],
    ];
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        let draw = if path.is_some() {
            "Redraw"
        } else {
            "Draw path"
        };
        if anim_tile(ui, size, false, draw, |p, r, t, c, _| {
            path_icon(p, r, &LINE, t, c, false)
        })
        .clicked()
        {
            action = Some(ObjectPathAction::Draw);
        }
        if anim_tile(ui, size, false, "Curve", |p, r, t, c, _| {
            path_icon(p, r, &curve, t, c, false)
        })
        .clicked()
        {
            action = Some(ObjectPathAction::Curve);
        }
        if ui.add_enabled_ui(!routes.is_empty(), |ui| {
            anim_tile(ui, size, show_routes, "Route", |p, r, t, c, _| {
                path_icon(p, r, &ROUTE, t, c, true)
            })
        }).inner
        .on_hover_text("Copy the path from a map route")
        .clicked()
        {
            show_routes = !show_routes;
        }
    });
    if show_routes && !routes.is_empty() {
        ui.horizontal_wrapped(|ui| {
            for index in routes {
                if ui.button(format!("Line {}", index + 1)).clicked() {
                    action = Some(ObjectPathAction::Copy(*index, start, end));
                    show_routes = false;
                }
            }
        });
    }
    ui.data_mut(|d| d.insert_temp(routes_open, show_routes));
    if let Some(path) = path {
        let has_handles = !path.curve.is_empty();
        if ui
            .button(if has_handles {
                "Remove curve handles"
            } else {
                "Enable curve handles"
            })
            .clicked()
        {
            action = Some(ObjectPathAction::Handles(!has_handles));
        }
        path.controls(ui, time, seek);
        let can_freeze =
            path.valid() && time >= start && (time < end || (time == end && end >= duration));
        if ui
            .add_enabled(
                can_freeze,
                egui::Button::new("Stop motion here"),
            )
            .clicked()
        {
            action = Some(ObjectPathAction::Freeze);
        }
    }
    action
}

fn text_warp_ui(
    ui: &mut Ui,
    warp: &mut Option<crate::warp::Warp>,
    model_attached: bool,
    canvas: &mut bool,
    mask: &mut bool,
) {
    let previous = warp.clone().unwrap_or_default();
    let mut quad = previous.clone();
    crate::warp::inspector(ui, &mut quad);
    if quad != previous {
        *warp = (quad != crate::warp::Warp::default()).then_some(quad);
    }
    if !model_attached
        && ui
            .checkbox(canvas, "Edit base perspective on canvas")
            .changed()
        && *canvas
    {
        *mask = false;
    }
}

fn counter_controls(ui: &mut Ui, count: &mut Option<crate::project::CountUp>) {
    section(ui, "Counting number");
    let mut on = count.is_some();
    if ui.checkbox(&mut on, "Count the main line up").changed() {
        *count = on.then(|| crate::project::CountUp {
            from: 0.0,
            to: 100.0,
            dur: 2.0,
            decimals: 0,
            prefix: String::new(),
            suffix: String::new(),
            thousands: true,
        });
    }
    if let Some(c) = count {
        ui.horizontal(|ui| {
            ui.label("From");
            ui.add(DragValue::new(&mut c.from).speed(1.0));
            ui.label("To");
            ui.add(DragValue::new(&mut c.to).speed(1.0));
        });
        crate::theme::labeled(ui, "Count duration (s)", |ui| {
            ui.add(Slider::new(&mut c.dur, 0.2..=10.0).clamping(SliderClamping::Always))
        })
        .on_hover_text("Shorter counts faster");
        let mut d = c.decimals as f32;
        if crate::theme::labeled(ui, "Decimal places", |ui| {
            ui.add(
                Slider::new(&mut d, 0.0..=4.0)
                    .step_by(1.0)
                    .clamping(SliderClamping::Always),
            )
        })
        .changed()
        {
            c.decimals = d as u32;
        }
        ui.horizontal(|ui| {
            ui.add(
                TextEdit::singleline(&mut c.prefix)
                    .desired_width(100.0)
                    .hint_text("Prefix, e.g. $"),
            );
            ui.add(
                TextEdit::singleline(&mut c.suffix)
                    .desired_width(100.0)
                    .hint_text("Suffix, e.g. %"),
            );
        });
        ui.checkbox(&mut c.thousands, "Thousands separator (1,000)");
    }
}

fn timing_controls(ui: &mut Ui, app: &mut App, index: usize) {
    section(ui, "Animation timing");
    let mut timing = app.project.meta(index).timing;
    let media = match &app.project.layers[index] {
        Layer::Overlay { anim, media, .. } => Some((
            *anim,
            media.exit,
            media.video.as_ref().map(|video| video.play_len()),
        )),
        _ => None,
    };
    let mut enabled = timing.is_some();
    if ui.checkbox(&mut enabled, "Custom clip timing").changed() {
        timing = enabled.then(|| {
            if media.is_some() {
                crate::timing::ClipTiming {
                    fit: false,
                    entrance: crate::media::ENTRANCE_SECONDS,
                    exit: crate::media::EXIT_SECONDS,
                    ..Default::default()
                }
            } else {
                Default::default()
            }
        });
    }
    if let Some(timing) = &mut timing {
        ui.checkbox(&mut timing.fit, "Stretch whole animation to clip");
        if media.is_none_or(|(entrance, _, _)| entrance != OverlayAnim::Cut) {
            ui.add(
                DragValue::new(&mut timing.entrance)
                    .range(0.0..=30.0)
                    .speed(0.1)
                    .prefix("Entrance ")
                    .suffix(" s"),
            );
        }
        ui.add(
            DragValue::new(&mut timing.hold)
                .range(0.0..=600.0)
                .speed(0.1)
                .prefix("Hold ")
                .suffix(" s"),
        );
        if media.is_none_or(|(_, exit, _)| exit != crate::media::Exit::Cut) {
            ui.checkbox(&mut timing.animate_out, "Animate out");
            if timing.animate_out {
                ui.add(
                    DragValue::new(&mut timing.exit)
                        .range(0.0..=30.0)
                        .speed(0.1)
                        .prefix("Exit ")
                        .suffix(" s"),
                );
            }
        }
        if ui.button("Fit layer length to style").clicked() {
            let speed = match &app.project.layers[index] {
                Layer::Callout { speed, .. } | Layer::TextFx { speed, .. } => *speed,
                _ => 1.0,
            };
            let (start, _) =
                crate::timeline::span(&app.project.layers[index], app.project.duration);
            let duration = match media {
                Some((entrance, exit, available)) => {
                    crate::media::active_timing(entrance, exit, timing)
                        .duration(speed)
                        .min(available.unwrap_or(f32::INFINITY))
                }
                None => timing.duration(speed),
            };
            let end = (start + duration).min(600.0);
            crate::timeline::set_span(&mut app.project.layers[index], start, end);
            app.project.meta_mut(index).animation_span = None;
        }
    }
    if app.project.meta(index).timing != timing {
        let meta = app.project.meta_mut(index);
        meta.timing = timing;
        meta.animation_span = None;
    }
}

fn snap_text_rotation(ui: &Ui, angle: f32) -> f32 {
    if ui.input(|input| input.modifiers.shift) {
        (angle / 15.).round() * 15.
    } else {
        angle
    }
}

fn relink_video_control(ui: &mut Ui, app: &mut App, index: usize) {
    let Some(video) = app.project.layers.get(index).and_then(Layer::stored_video) else {
        return;
    };
    if !video.path.is_file() {
        ui.colored_label(ui.visuals().error_fg_color, "Video file not found.");
    }
    if let Some(job) = &app.source_relink {
        ui.weak("Verifying video source…");
        if ui.button("Cancel source check").clicked() {
            job.cancel();
        }
    } else if ui
        .button("Relink video…")
        .on_hover_text(
            "Locate the original file. All video layers using this asset are relinked together.",
        )
        .clicked()
        && let Some(path) = rfd::FileDialog::new()
            .add_filter("Video", &["mp4", "mov", "mkv", "webm", "avi"])
            .pick_file()
    {
        let tracked = app
            .project
            .tracking
            .tracks
            .iter()
            .any(|track| track.asset == video.asset_id);
        app.source_relink = Some(crate::media_source::RelinkJob::start(
            app.project.meta(index).id,
            video.clone(),
            path,
            tracked,
        ));
    }
}

fn layer_opacity_control(
    ui: &mut Ui,
    transform: &mut crate::keyframes::TransformTracks,
    time: f32,
    seek: &mut Option<f32>,
) {
    let mut opacity = transform.opacity_base.unwrap_or(1.0);
    property_value(
        ui,
        "Layer opacity %",
        &mut opacity,
        &mut transform.opacity,
        time,
        (0.0..=1.0, 100.0, false),
        seek,
    );
    transform.opacity_base = (opacity != 1.0).then_some(opacity);
}

// V1 exposes only simple controls. Keep the legacy editors testable for existing projects.
pub(crate) fn advanced(_ui: &Ui) -> bool {
    #[cfg(test)]
    return _ui.data(|d| d.get_temp::<bool>(Id::unique("advanced-controls")).unwrap_or(false));
    #[cfg(not(test))]
    false
}

#[cfg(test)]
pub(crate) fn enable_advanced_for_test(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(Id::unique("advanced-controls"), true));
}

/// The font size row for a keyframed size: edits the key at the playhead when the track has keys.
fn keyed_font_size(
    ui: &mut Ui,
    base: &mut f32,
    track: &mut crate::keyframes::ScalarTrack,
    time: f32,
    range: std::ops::RangeInclusive<f32>,
    seek: &mut Option<f32>,
) {
    let sample = track.sample(time, *base);
    let mut value = sample;
    if !advanced(ui) {
        if font_size_row(ui, &mut value, range, |_| {}) {
            track.edit(time, value, base);
        }
        return;
    }
    let current = track.keys.iter().position(|k| (k.time - time).abs() < 1e-4);
    let previous = track
        .keys
        .iter()
        .rev()
        .find(|k| k.time < time - 1e-4 && k.time >= 0.0)
        .map(|k| k.time);
    let next = track
        .keys
        .iter()
        .find(|k| k.time > time + 1e-4)
        .map(|k| k.time);
    let mut nav = None;
    let changed = font_size_row(ui, &mut value, range, |ui| {
        ui.allocate_ui_with_layout(vec2(110., 28.), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            nav = crate::theme::key_nav(ui, previous.is_some(), current.is_some(), true, next.is_some());
        });
    });
    let ease = current.map_or(Ease::Linear, |i| track.keys[i].ease);
    if changed {
        if track.keys.is_empty() {
            *base = value;
        } else {
            track.insert(crate::keyframes::Keyframe { time, value, ease });
        }
    }
    match nav {
        Some(-1) => *seek = previous,
        Some(1) => *seek = next,
        Some(_) => match current {
            Some(i) => {
                track.keys.remove(i);
                if track.keys.is_empty() {
                    *base = sample;
                }
            }
            None => track.insert(crate::keyframes::Keyframe {
                time,
                value: sample,
                ease,
            }),
        },
        None => {}
    }
}

pub(crate) fn property_value(
    ui: &mut Ui,
    label: &str,
    base: &mut f32,
    track: &mut crate::keyframes::ScalarTrack,
    time: f32,
    format: (std::ops::RangeInclusive<f32>, f32, bool),
    seek: &mut Option<f32>,
) {
    let (range, scale, angle) = format;
    ui.push_id(label, |ui| {
        let sample = if angle {
            track.sample_angle(time, *base)
        } else {
            track.sample(time, *base)
        };
        let mut value = if angle {
            (sample + 180.0).rem_euclid(360.0) - 180.0
        } else {
            sample
        };
        value *= scale;
        if !advanced(ui) {
            let bounds = *range.start() * scale..=*range.end() * scale;
            if crate::theme::labeled(ui, label, |ui| {
                ui.add(Slider::new(&mut value, bounds).clamping(SliderClamping::Edits))
            }).changed() {
                track.edit(time, value / scale, base);
            }
            return;
        }
        let current = track
            .keys
            .iter()
            .position(|key| (key.time - time).abs() < 1e-4);
        let mut easing = current.map_or(Ease::Linear, |i| track.keys[i].ease);
        ui.horizontal(|ui| {
            crate::theme::label_column(ui, label);
            let mut input = ui.add(
                DragValue::new(&mut value)
                    .range(*range.start() * scale..=*range.end() * scale)
                    .clamp_existing_to_range(false)
                    .speed(0.5),
            );
            if angle {
                input = input.on_hover_text("Hold Shift to snap to 15° increments.");
            }
            if input.changed() {
                let value = if angle {
                    snap_text_rotation(ui, value / scale)
                } else {
                    value / scale
                };
                if track.keys.is_empty() {
                    *base = value;
                } else {
                    track.insert(crate::keyframes::Keyframe {
                        time,
                        value,
                        ease: easing,
                    });
                }
            }
            let previous = track
                .keys
                .iter()
                .rev()
                .find(|k| k.time < time - 1e-4 && k.time >= 0.0)
                .map(|k| k.time);
            let next = track
                .keys
                .iter()
                .find(|k| k.time > time + 1e-4)
                .map(|k| k.time);
            match crate::theme::key_nav(
                ui,
                previous.is_some(),
                current.is_some(),
                true,
                next.is_some(),
            ) {
                Some(-1) => *seek = previous,
                Some(1) => *seek = next,
                Some(_) => {
                    if let Some(index) = current {
                        track.keys.remove(index);
                        if track.keys.is_empty() {
                            *base = sample;
                        }
                    } else {
                        track.insert(crate::keyframes::Keyframe {
                            time,
                            value: sample,
                            ease: easing,
                        });
                    }
                }
                None => {}
            }
        });
        if let Some(index) = track
            .keys
            .iter()
            .position(|key| (key.time - time).abs() < 1e-4)
        {
            ease_cards(ui, &mut easing);
            track.keys[index].ease = easing;
        }
    });
}

// ---------------------------------------------------------------- widgets

/// Chart data table: a label column and a value column per series (series beyond the first show only in
/// grouped, stacked and multi-line charts), with buttons to add and remove rows and series.
/// Every chart style as chips, basic ones first.
fn chart_kind_chips(ui: &mut Ui, kind: &mut ChartKind) {
    let all: Vec<(ChartKind, &str)> = ChartKind::BASIC
        .iter()
        .chain(&ChartKind::DIAGRAMS)
        .chain(&ChartKind::OVER_FOOTAGE)
        .copied()
        .collect();
    chips(ui, kind, &all);
}

/// Theme (dark or light text) and background (transparent, translucent, solid) presets.
pub(crate) fn chart_look(ui: &mut Ui, background: &mut [u8; 4], text_color: &mut [u8; 4]) {
    let dark = text_color[0] as u32 + text_color[1] as u32 + text_color[2] as u32 > 382;
    ui.horizontal(|ui| {
        crate::theme::label_column(ui, "Theme");
        group(ui, |ui| {
            if choice(ui, dark, "Dark").clicked() {
                (*text_color, *background) = ([255; 4], [0x09, 0x09, 0x0b, background[3]]);
            }
            if choice(ui, !dark, "Light").clicked() {
                (*text_color, *background) =
                    ([0x18, 0x18, 0x1b, 255], [255, 255, 255, background[3]]);
            }
        });
    });
    ui.horizontal(|ui| {
        crate::theme::label_column(ui, "Background");
        group(ui, |ui| {
            for (alpha, name) in [(0u8, "Transparent"), (170, "Translucent"), (255, "Solid")] {
                let on = match alpha {
                    0 => background[3] == 0,
                    255 => background[3] == 255,
                    _ => background[3] > 0 && background[3] < 255,
                };
                if choice(ui, on, name).clicked() {
                    background[3] = alpha;
                }
            }
        });
    });
}

/// Searchable amenity library grouped by category; returns the icon clicked.
pub(crate) fn amenity_picker(ui: &mut Ui, current: &str) -> Option<&'static str> {
    let id = ui.scope_id().with("amenity_search");
    let (mut query, mut cat, mut animated_only): (String, Option<&'static str>, bool) =
        ui.data_mut(|d| d.get_temp(id)).unwrap_or_default();
    ui.add(
        TextEdit::singleline(&mut query)
            .hint_text("Search icons")
            .desired_width(f32::INFINITY),
    );
    ui.checkbox(&mut animated_only, "Animated only");
    let options: Vec<(Option<&'static str>, &str)> = std::iter::once((None, "All categories"))
        .chain(crate::amenities::CATEGORIES.iter().map(|&c| (Some(c), c)))
        .collect();
    crate::theme::dropdown(ui, "Category", &mut cat, &options);
    let found = crate::amenities::search(&query, cat, animated_only);
    ui.data_mut(|d| d.insert_temp(id, (query, cat, animated_only)));
    let mut picked = None;
    // one icon tile plus the gap; eight full rows show before the grid scrolls
    let tile = 20.0 + 2.0 * ui.spacing().button_padding.y;
    let row = tile.max(ui.spacing().interact_size.y) + ui.spacing().item_spacing.y;
    egui::ScrollArea::vertical()
        .id_salt("amenity_grid")
        .min_scrolled_height(row * 8.0)
        .max_height(row * 8.0)
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                for a in &found {
                    let b = if let Some(png) = crate::amenities::svg_png(a.key) {
                        let t = svg_texture(ui, a.key, png);
                        let selected = a.key == current;
                        // filled shapes read heavier than outline icons, so they draw smaller in the same tile
                        let thumbnail = if crate::regional_flags::contains(a.key) {
                            vec2(22.5, 15.0)
                        } else if a.key.starts_with("svg:shape-") {
                            vec2(14.0, 14.0)
                        } else {
                            vec2(20.0, 20.0)
                        };
                        let tile = 20.0 + 2.0 * ui.spacing().button_padding.y;
                        let response = ui.add(
                            egui::Button::image(egui::Image::new((t, thumbnail)))
                                .min_size(vec2(tile, tile))
                                .selected(selected),
                        );
                        response.widget_info(|| {
                            egui::WidgetInfo::selected(
                                egui::Role::Button,
                                ui.is_enabled(),
                                selected,
                                a.name,
                            )
                        });
                        response
                    } else {
                        crate::theme::icon_toggle(ui, a.key == current, a.key, a.name)
                    };
                    if b.on_hover_text(format!("{} | {}", a.name, a.category))
                        .clicked()
                    {
                        picked = Some(a.key);
                    }
                }
            });
            if found.is_empty() {
                ui.weak("No matches");
            }
        });
    picked
}

/// Texture for a drawn amenity icon, made once per run and kept in egui's memory.
pub(crate) fn svg_texture(ui: &Ui, key: &str, png_b64: &str) -> TextureId {
    let id = Id::unique(("amenity_tex", key));
    if let Some(t) = ui.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return t.id();
    }
    let img = base64::engine::general_purpose::STANDARD
        .decode(png_b64)
        .ok()
        .and_then(|b| crate::import::decode_embedded(&b));
    let ci = img.map_or_else(
        || egui::ColorImage::new([1, 1], vec![Color32::TRANSPARENT]),
        |i| {
            egui::ColorImage::from_rgba_unmultiplied(
                [i.width() as usize, i.height() as usize],
                i.as_raw(),
            )
        },
    );
    let t = ui
        .ctx()
        .load_texture(format!("amenity:{key}"), ci, egui::TextureOptions::LINEAR);
    let tid = t.id();
    ui.data_mut(|d| d.insert_temp(id, t));
    tid
}

/// The alpha of a colour as a percentage slider.
fn alpha(ui: &mut Ui, c: &mut [u8; 4], label: &str) {
    let mut a = c[3] as f32 / 255.0;
    if percent(ui, &mut a, label) {
        c[3] = (a * 255.0).round() as u8;
    }
}

/// The shared "Text" controls: font, weight, italic, alignment, letter and word spacing, line height.
/// The layer fields a text preset can set besides the text colour.
#[derive(Default)]
pub(crate) struct Look<'a> {
    pub outline: Option<(&'a mut f32, &'a mut [u8; 4])>,
    pub background: Option<&'a mut [u8; 4]>,
    pub lighting: Option<&'a mut Option<crate::text_lighting::Lighting>>,
}

/// Optional rows of the typography block; a layer passes the fields it has.
/// Draws a typography panel's own size row.
pub(crate) type SizeRow<'a> = Box<dyn FnOnce(&mut Ui) + 'a>;

#[derive(Default)]
pub(crate) struct Typo<'a> {
    pub size: Option<(&'a mut f32, std::ops::RangeInclusive<f32>)>,
    /// draws the size row itself (keyframed sizes); used instead of `size`
    pub size_ui: Option<SizeRow<'a>>,
    pub case: Option<&'a mut TextCase>,
    pub color: Option<&'a mut [u8; 4]>,
    pub align: bool,
    /// shows the preset grid (needs `color`)
    pub look: Option<Look<'a>>,
}

pub(crate) struct TextPreset {
    pub name: &'static str,
    pub fill: [u8; 4],
    pub outline: Option<([u8; 4], f32)>,
    pub background: Option<[u8; 4]>,
    pub glow: Option<[u8; 4]>,
    pub shadow: Option<[u8; 4]>,
}

const fn look(name: &'static str, fill: [u8; 3]) -> TextPreset {
    TextPreset {
        name,
        fill: [fill[0], fill[1], fill[2], 255],
        outline: None,
        background: None,
        glow: None,
        shadow: None,
    }
}
const fn solid(c: [u8; 3]) -> [u8; 4] {
    [c[0], c[1], c[2], 255]
}
const WHITE: [u8; 3] = [255, 255, 255];
const BLACK: [u8; 3] = [0, 0, 0];

pub(crate) const TEXT_PRESETS: [TextPreset; 23] = [
    look("No style", WHITE),
    TextPreset {
        outline: Some((solid(BLACK), 3.)),
        ..look("Black outline", WHITE)
    },
    TextPreset {
        outline: Some((solid(BLACK), 6.)),
        ..look("Thick outline", WHITE)
    },
    TextPreset {
        shadow: Some([0, 0, 0, 200]),
        ..look("Drop shadow", WHITE)
    },
    TextPreset {
        glow: Some([0, 0, 0, 230]),
        ..look("Dark halo", WHITE)
    },
    TextPreset {
        outline: Some((solid(BLACK), 4.)),
        ..look("Yellow outline", [255, 222, 46])
    },
    TextPreset {
        outline: Some((solid(WHITE), 4.)),
        ..look("Red outline", [226, 48, 48])
    },
    TextPreset {
        outline: Some((solid(WHITE), 4.)),
        ..look("Orange outline", [255, 140, 40])
    },
    TextPreset {
        outline: Some((solid(WHITE), 4.)),
        ..look("Blue outline", [40, 140, 255])
    },
    TextPreset {
        outline: Some((solid(BLACK), 4.)),
        ..look("Green outline", [90, 230, 90])
    },
    TextPreset {
        background: Some(solid([160, 160, 165])),
        ..look("Grey box", BLACK)
    },
    TextPreset {
        background: Some(solid([200, 200, 205])),
        ..look("Light box", WHITE)
    },
    TextPreset {
        background: Some(solid([255, 214, 10])),
        ..look("Yellow box", BLACK)
    },
    TextPreset {
        background: Some(solid([120, 40, 240])),
        ..look("Purple box", WHITE)
    },
    TextPreset {
        background: Some(solid(WHITE)),
        ..look("White box, purple", [120, 40, 240])
    },
    TextPreset {
        background: Some(solid(WHITE)),
        ..look("White box", BLACK)
    },
    TextPreset {
        background: Some(solid(BLACK)),
        ..look("Black box", WHITE)
    },
    TextPreset {
        background: Some(solid(BLACK)),
        ..look("Black box, green", [90, 230, 90])
    },
    TextPreset {
        shadow: Some(solid([60, 200, 60])),
        ..look("Green shadow", BLACK)
    },
    TextPreset {
        shadow: Some(solid([200, 40, 40])),
        ..look("Red shadow", [255, 190, 40])
    },
    TextPreset {
        glow: Some([255, 60, 120, 230]),
        ..look("Pink glow", WHITE)
    },
    TextPreset {
        glow: Some([255, 214, 10, 230]),
        ..look("Yellow glow", WHITE)
    },
    TextPreset {
        glow: Some([60, 230, 80, 230]),
        ..look("Green glow", WHITE)
    },
];

impl TextPreset {
    fn apply(&self, color: &mut [u8; 4], look: &mut Look) {
        *color = self.fill;
        if let Some((width, c)) = &mut look.outline {
            let (oc, ow) = self.outline.unwrap_or((**c, 0.));
            (**width, **c) = (ow, oc);
        }
        if let Some(bg) = &mut look.background {
            **bg = self.background.unwrap_or([bg[0], bg[1], bg[2], 0]);
        }
        if let Some(l) = &mut look.lighting {
            **l = crate::text_lighting::Lighting::preset(self.glow, self.shadow);
        }
    }

    fn matches(&self, color: [u8; 4], look: &Look) -> bool {
        color == self.fill
            && look
                .outline
                .as_ref()
                .is_none_or(|(w, c)| match self.outline {
                    Some((oc, ow)) => **w == ow && **c == oc,
                    None => **w == 0.,
                })
            && look
                .background
                .as_ref()
                .is_none_or(|bg| match self.background {
                    Some(b) => **bg == b,
                    None => bg[3] == 0,
                })
            && look.lighting.as_ref().is_none_or(|l| {
                **l == crate::text_lighting::Lighting::preset(self.glow, self.shadow)
            })
    }

    /// "Aa" in the preset's look.
    fn tile(&self, ui: &mut Ui, selected: bool, size: Option<egui::Vec2>) -> egui::Response {
        let (tile, r) = ui.allocate_exact_size(size.unwrap_or(vec2(44., 44.)), Sense::click());
        let p = ui.painter();
        let mut rect = tile;
        if size.is_some() {
            let vis = ui.visuals();
            let fill = if selected { vis.selection.bg_fill } else if r.hovered() {
                vis.widgets.hovered.weak_bg_fill
            } else { vis.widgets.inactive.weak_bg_fill };
            p.rect(tile, 6., fill, vis.widgets.inactive.bg_stroke, egui::StrokeKind::Inside);
            rect = rect.shrink(4.);
        }
        let c = |c: [u8; 4]| Color32::from_rgba_unmultiplied(c[0], c[1], c[2], c[3]);
        p.rect_filled(
            rect,
            6.,
            self.background.map_or(if size.is_some() { Color32::TRANSPARENT } else { ui.visuals().widgets.inactive.weak_bg_fill }, c),
        );
        let font = egui::FontId::proportional(20.);
        let at = rect.center();
        let text = |off: egui::Vec2, col: Color32| {
            p.text(
                at + off,
                egui::Align2::CENTER_CENTER,
                "Aa",
                font.clone(),
                col,
            );
        };
        if let Some(g) = self.glow {
            for k in 0..12 {
                let a = k as f32 / 12. * std::f32::consts::TAU;
                text(vec2(a.cos(), a.sin()) * 2.5, c([g[0], g[1], g[2], 90]));
            }
        }
        if let Some(sh) = self.shadow {
            text(vec2(2., 2.), c(sh));
        }
        if let Some((oc, w)) = self.outline {
            let w = (w / 3.).clamp(1., 2.);
            for k in 0..8 {
                let a = k as f32 / 8. * std::f32::consts::TAU;
                text(vec2(a.cos(), a.sin()) * w, c(oc));
            }
        }
        if self.name == "No style" {
            p.circle_stroke(
                at,
                11.,
                egui::Stroke::new(2., ui.visuals().weak_text_color()),
            );
            p.line_segment(
                [at + vec2(-8., -8.), at + vec2(8., 8.)],
                egui::Stroke::new(2., ui.visuals().weak_text_color()),
            );
        } else {
            let neutral = size.is_some() && !r.hovered() && !r.has_focus();
            let ink = if neutral && self.background.is_none() {
                preview_ink(ui, selected)
            } else {
                c(self.fill)
            };
            text(egui::Vec2::ZERO, ink);
            if neutral && self.fill != solid(WHITE) && self.background.is_none() {
                p.circle_filled(rect.right_top() + vec2(-3., 3.), 2.5, c(self.fill));
            }
        }
        if selected {
            p.rect_stroke(
                tile,
                6.,
                egui::Stroke::new(2., ui.visuals().selection.stroke.color),
                egui::StrokeKind::Inside,
            );
        }
        crate::theme::focus_ring(ui, tile, &r);
        let name = format!("Text style: {}", self.name);
        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, &name));
        r.on_hover_text(self.name)
    }
}

/// Font label with ‹ › to step through the installed fonts, then the searchable picker.
pub(crate) fn font_row(ui: &mut Ui, label: &str, font: &mut String, fonts: &[String]) {
    ui.horizontal(|ui| {
        if label != "Font" { crate::theme::label_column(ui, label); }
        let at = fonts.iter().position(|f| f == font);
        let prev = at.and_then(|i| {
            i.checked_sub(1)
                .map(|i| fonts[i].clone())
                .or(Some(String::new()))
        });
        let next = match at {
            Some(i) => fonts.get(i + 1).cloned(),
            None => fonts.first().cloned(),
        };
        // the dropdown fills the row and leaves room for the stepper
        let w = ui.available_width() - 22.0 - ui.spacing().item_spacing.x;
        ui.allocate_ui(vec2(w, 28.0), |ui| font_picker(ui, font, fonts));
        match stepper(ui, "Previous font", "Next font") {
            1 => {
                if let Some(f) = prev {
                    *font = f
                }
            }
            -1 => {
                if let Some(f) = next {
                    *font = f
                }
            }
            _ => {}
        }
    });
}

/// Small up/down stepper box: returns 1 for up, -1 for down.
pub(crate) fn stepper(ui: &mut Ui, up: &str, down: &str) -> i8 {
    let (rect, _) = ui.allocate_exact_size(vec2(22.0, 28.0), Sense::hover());
    let vis = ui.visuals().widgets.inactive;
    ui.painter().rect_filled(rect, 5.0, vis.weak_bg_fill);
    let mut hit = 0;
    for (half, name, dir, sign) in [
        (rect.split_top_bottom_at_fraction(0.5).0, up, -1.0, 1),
        (rect.split_top_bottom_at_fraction(0.5).1, down, 1.0, -1),
    ] {
        let r = ui.interact(half, ui.scope_id().with(name), Sense::click());
        let c = if r.hovered() {
            ui.visuals().strong_text_color()
        } else {
            ui.visuals().text_color()
        };
        let m = half.center();
        let s = egui::Stroke::new(1.5, c);
        ui.painter()
            .line_segment([m + vec2(-4.0, 2.0 * -dir), m + vec2(0.0, 2.0 * dir)], s);
        ui.painter()
            .line_segment([m + vec2(0.0, 2.0 * dir), m + vec2(4.0, 2.0 * -dir)], s);
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
        crate::theme::focus_ring(ui, half, &r);
        if r.on_hover_text(name).clicked() {
            hit = sign;
        }
    }
    hit
}

/// Number box with a stepper beside it.
fn number_step(
    ui: &mut Ui,
    v: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    step: f32,
    up: &str,
    down: &str,
) -> bool {
    let mut changed = ui
        .add_sized(
            [crate::theme::VALUE_WIDTH, crate::theme::FIELD_HEIGHT],
            DragValue::new(v).range(range.clone()).speed(step / 2.0),
        )
        .changed();
    match stepper(ui, up, down) {
        0 => {}
        d => {
            *v = (*v + d as f32 * step).clamp(*range.start(), *range.end());
            changed = true;
        }
    }
    changed
}

fn font_size_row(
    ui: &mut Ui,
    v: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    trailing: impl FnOnce(&mut Ui),
) -> bool {
    let changed = number_step(ui, v, range, 1.0, "Larger font size", "Smaller font size");
    trailing(ui);
    changed
}

fn alignment_icon(p: &egui::Painter, r: egui::Rect, a: TextAlign, col: Color32) {
    // four lines, short ones pushed to the chosen side
    let s = egui::Stroke::new(1.5, col);
    for (k, w) in [14.0, 9.0, 14.0, 9.0].into_iter().enumerate() {
        let y = r.center().y - 6.0 + k as f32 * 4.0;
        let x0 = match a {
            TextAlign::Left => r.center().x - 7.0,
            TextAlign::Right => r.center().x + 7.0 - w,
            _ => r.center().x - w / 2.0,
        };
        p.line_segment([egui::pos2(x0, y), egui::pos2(x0 + w, y)], s);
    }
}

/// Options side by side on one shared background.
fn segmented<T: PartialEq + Copy>(
    ui: &mut Ui,
    v: T,
    opts: &[(T, &str)],
    paint: impl Fn(&egui::Painter, egui::Rect, T, Color32),
) -> Option<T> {
    let mut hit = None;
    egui::Frame::new()
        .fill(ui.visuals().widgets.inactive.weak_bg_fill)
        .corner_radius(6.0)
        .inner_margin(2.0)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.horizontal(|ui| {
                for (o, name) in opts {
                    let on = v == *o;
                    let (rect, r) = ui.allocate_exact_size(vec2(40.0, 26.0), Sense::click());
                    if on {
                        // the fill alone is ~1.1:1 against the track; the accent outline carries the state
                        ui.painter().rect(
                            rect,
                            5.0,
                            ui.visuals().selection.bg_fill,
                            ui.visuals().selection.stroke,
                            egui::StrokeKind::Inside,
                        );
                    }
                    crate::theme::focus_ring(ui, rect, &r);
                    let c = if on || r.hovered() {
                        ui.visuals().strong_text_color()
                    } else {
                        ui.visuals().text_color()
                    };
                    paint(ui.painter(), rect, *o, c);
                    r.widget_info(|| {
                        egui::WidgetInfo::selected(egui::Role::Button, true, on, *name)
                    });
                    if r.on_hover_text(*name).clicked() {
                        hit = Some(*o);
                    }
                }
            });
        });
    hit
}

pub(crate) fn typography(ui: &mut Ui, st: &mut TextStyle, fonts: &[String], mut t: Typo) {
    font_row(ui, "Font", &mut st.font, fonts);
    let text_layer = t.case.is_some();
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 4.;
        let width = if t.size_ui.is_some() && advanced(ui) {
            // Reserve the size field, stepper and three keyframe buttons.
            (ui.available_width() - 215.).max(90.)
        } else {
            ui.available_width() * 0.48
        };
        let weight = if st.weight >= 600 { "Bold" } else { "Regular" };
        egui::ComboBox::from_id_salt("font_weight")
            .width(width)
            .selected_text(weight)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut st.weight, 400, "Regular");
                ui.selectable_value(&mut st.weight, 700, "Bold");
            }).response.on_hover_text("Font weight");
        if let Some(draw) = t.size_ui.take() {
            draw(ui);
        } else if let Some((size, range)) = t.size.take() {
            font_size_row(ui, size, range, |_| {});
        }
    });
    ui.columns(2, |cols| {
        for (value, label, index, range, step, up, down) in [
            (&mut st.line, "Line height", 0, 0.6..=2.5, 0.05, "More line spacing", "Less line spacing"),
            (&mut st.letter, "Letter spacing", 1, -5.0..=30.0, 0.5, "More character spacing", "Less character spacing"),
        ] {
            cols[index].weak(label);
            cols[index].horizontal(|ui| {
                number_step(ui, value, range, step, up, down);
            });
        }
    });
    if t.align { ui.weak("Alignment"); }
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 3.;
        if t.align && let Some(a) = segmented(
            ui, st.align, &[
                (TextAlign::Left, "Align left"),
                (TextAlign::Center, "Align centre"),
                (TextAlign::Right, "Align right"),
            ], alignment_icon,
        ) {
            st.align = a;
        }
        let mut button = |on, text: egui::RichText, name: &str| {
            let r = ui.add_sized([28., 28.], egui::Button::selectable(on, text));
            r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, name));
            r.on_hover_text(name).clicked()
        };
        if button(st.italic, egui::RichText::new("I").italics().strong(), "Italic") {
            st.italic = !st.italic;
        }
        if button(st.underline, egui::RichText::new("U").underline(), "Underline") {
            st.underline = !st.underline;
        }
        if let Some(case) = t.case.take() {
            for (c, name, glyph) in [
                (TextCase::Upper, "Upper", "TT"),
                (TextCase::Lower, "Lower", "tt"),
                (TextCase::Title, "Title", "Tt"),
            ] {
                if button(*case == c, egui::RichText::new(glyph), name) {
                    *case = if *case == c { TextCase::AsTyped } else { c };
                }
            }
        }
    });
    ui.horizontal_wrapped(|ui| {
        if let Some(color) = t.color.as_deref_mut() {
            ui.weak("Colour");
            crate::color_picker::button(ui, color, true);
        }
        ui.weak("Word spacing");
        ui.add(DragValue::new(&mut st.word).range(-5.0..=60.0).speed(0.1));
    });
    if let (Some(color), Some(mut look)) = (t.color, t.look) {
        section(ui, "Preset style");
        let (_, size) = anim_tile_size(ui);
        ui.horizontal_wrapped(|ui| {
            if text_layer { ui.spacing_mut().item_spacing = vec2(6., 6.); }
            for preset in &TEXT_PRESETS {
                let on = preset.matches(*color, &look);
                if preset.tile(ui, on, text_layer.then_some(vec2(size.x, size.x))).clicked() {
                    preset.apply(color, &mut look);
                }
            }
        });
    }
}

/// Searchable list of the computer's fonts; empty = the app's font.
/// Font dropdown with a search box above it: typing lists the matches right there, and the dropdown
/// opens with its own search focused. Both share one filter.
pub(crate) fn font_picker(ui: &mut Ui, font: &mut String, all: &[String]) {
    let id = Id::unique("font_filter");
    let mut filter = ui
        .data_mut(|d| d.get_temp::<String>(id))
        .unwrap_or_default();
    let search = |ui: &mut Ui, filter: &mut String| {
        ui.add(
            TextEdit::singleline(filter)
                .hint_text(format!("{}  Search fonts", crate::theme::icon::SEARCH))
                .desired_width(f32::INFINITY),
        )
    };
    let f = filter.to_lowercase();
    let matches: Vec<&String> = all
        .iter()
        .filter(|n| f.is_empty() || n.to_lowercase().contains(&f))
        .collect();
    let shown = if font.is_empty() {
        "App font".to_string()
    } else {
        font.clone()
    };
    let open_id = Id::unique("font_picker_open");
    let popup = egui::ComboBox::from_id_salt("font_picker")
        .selected_text(shown)
        .width(ui.available_width())
        .height(320.0)
        .show_ui(ui, |ui| {
            let r = search(ui, &mut filter);
            if !ui.data(|d| d.get_temp::<bool>(open_id).unwrap_or(false)) {
                r.request_focus();
                ui.data_mut(|d| d.insert_temp(open_id, true));
            }
            if ui.selectable_label(font.is_empty(), "App font").clicked() {
                font.clear();
            }
            for name in &matches {
                if ui.selectable_label(font == *name, name.as_str()).clicked() {
                    *font = (*name).clone();
                }
            }
        });
    if popup.inner.is_none() {
        ui.data_mut(|d| d.insert_temp(open_id, false));
        // the search lives only inside the open list; start fresh next time
        filter.clear();
    }
    ui.data_mut(|d| d.insert_temp(id, filter));
}

/// The three arrow looks as drawn previews.
fn arrow_style_picker(ui: &mut Ui, style: &mut ArrowStyle) {
    ui.horizontal(|ui| {
        for (st, tip) in [
            (ArrowStyle::Swoosh, "Arrow"),
            (ArrowStyle::Stream, "Stream of arrows"),
            (ArrowStyle::Taper, "Tapered line"),
        ] {
            let (r, resp) = ui.allocate_exact_size(vec2(52.0, 30.0), Sense::click());
            let on = *style == st;
            let v = ui.visuals();
            let col = if on || resp.hovered() {
                v.strong_text_color()
            } else {
                v.weak_text_color()
            };
            let p = ui.painter();
            p.rect_filled(
                r,
                6.0,
                if on {
                    v.selection.bg_fill
                } else {
                    v.widgets.inactive.weak_bg_fill
                },
            );
            let (a, b) = (
                r.left_center() + vec2(8.0, 5.0),
                r.right_center() - vec2(10.0, 3.0),
            );
            let head = LineCap {
                shape: CapShape::Arrow,
                ..LineCap::default()
            };
            match st {
                ArrowStyle::Swoosh => {
                    let pts = crate::scene::arrow_curve(a, b, 0.35, 0.0, 0.92);
                    p.add(egui::Shape::line(pts, egui::Stroke::new(2.0, col)));
                    crate::scene::paint_cap(
                        p,
                        b,
                        (b - crate::scene::arrow_curve(a, b, 0.35, 0.85, 0.86)[0]).normalized(),
                        &head,
                        9.0,
                        2.0,
                        col,
                        None,
                    );
                }
                ArrowStyle::Stream => {
                    for (k, f) in [0.35f32, 0.7, 1.0].into_iter().enumerate() {
                        let pts =
                            crate::scene::arrow_curve(a, b, 0.2 - 0.15 * k as f32, f - 0.25, f);
                        let d = (pts[pts.len() - 1] - pts[pts.len() - 2]).normalized();
                        p.add(egui::Shape::line(pts.clone(), egui::Stroke::new(1.5, col)));
                        crate::scene::paint_cap(
                            p,
                            *pts.last().unwrap(),
                            d,
                            &head,
                            6.0,
                            1.5,
                            col,
                            None,
                        );
                    }
                }
                ArrowStyle::Taper => {
                    let pts = crate::scene::arrow_curve(a, b, 0.35, 0.0, 1.0);
                    for (k, s) in pts.windows(2).enumerate() {
                        p.line_segment(
                            [s[0], s[1]],
                            egui::Stroke::new(3.0 - 2.4 * k as f32 / pts.len() as f32, col),
                        );
                    }
                    p.circle_stroke(b, 3.0, egui::Stroke::new(1.2, col));
                }
            }
            if resp.on_hover_text(tip).clicked() {
                *style = st;
            }
        }
    });
}

fn preview_ink(ui: &Ui, on: bool) -> Color32 {
    Color32::from_gray(if ui.visuals().dark_mode { 216 } else if on { 55 } else { 105 })
}

fn cap_picker(ui: &mut Ui, label: &str, cap: &mut LineCap, err: &mut String) {
    const SHAPES: [(CapShape, &str); 8] = [
        (CapShape::None, "None"),
        (CapShape::Arrow, "Arrow"),
        (CapShape::OpenArrow, "Open arrow"),
        (CapShape::Triangle, "Triangle"),
        (CapShape::Square, "Square"),
        (CapShape::Circle, "Circle"),
        (CapShape::Diamond, "Diamond"),
        (CapShape::Bar, "Bar"),
    ];
    ui.horizontal_wrapped(|ui| {
        ui.add_sized(vec2(34.0, 22.0), egui::Label::new(label));
        for (shape, name) in SHAPES {
            let (r, resp) = ui.allocate_exact_size(vec2(30.0, 22.0), Sense::click());
            let on = cap.shape == shape;
            let v = ui.visuals();
            let col = if on || resp.hovered() {
                v.strong_text_color()
            } else {
                v.weak_text_color()
            };
            ui.painter().rect_filled(
                r,
                4.0,
                if on {
                    v.selection.bg_fill
                } else {
                    v.widgets.inactive.weak_bg_fill
                },
            );
            let tip = r.right_center() - vec2(9.0, 0.0);
            ui.painter().line_segment(
                [r.left_center() + vec2(5.0, 0.0), tip],
                egui::Stroke::new(2.0, col),
            );
            let c = LineCap {
                shape,
                ..LineCap::default()
            };
            crate::scene::paint_cap(ui.painter(), tip, vec2(1.0, 0.0), &c, 9.0, 2.0, col, None);
            if resp.on_hover_text(name).clicked() {
                cap.shape = shape;
            }
        }
        let custom = cap.shape == CapShape::Custom;
        if crate::theme::icon_toggle(ui, custom, crate::theme::icon::IMAGE, "Custom")
            .on_hover_text("Your own SVG or PNG, pointing right")
            .clicked()
            && let Some(p) = rfd::FileDialog::new()
                .add_filter("Image", &crate::import::IMAGE_EXT)
                .pick_file()
        {
            match std::fs::read(&p)
                .map_err(anyhow::Error::from)
                .and_then(|b| crate::import::png_base64(&b, 256))
            {
                Ok(b) => {
                    (cap.shape, cap.png_base64) = (CapShape::Custom, b);
                    err.clear();
                }
                Err(e) => *err = format!("{e:#}"),
            }
        }
    });
    if cap.shape == CapShape::Custom {
        ui.checkbox(&mut cap.tint, "Use the line colour")
            .on_hover_text("Off = the image's own colours");
    }
}

/// Full-width one-line text field with grey placeholder text.
fn field(ui: &mut Ui, text: &mut String, hint: &str) {
    ui.add(
        TextEdit::singleline(text)
            .desired_width(f32::INFINITY)
            .hint_text(hint),
    );
}

/// 0..1 value edited as a percentage; true when changed.
fn percent(ui: &mut Ui, v: &mut f32, label: &str) -> bool {
    let mut pct = *v * 100.0;
    let changed = crate::theme::labeled(ui, label, |ui| {
        ui.add(Slider::new(&mut pct, 0.0..=100.0).clamping(SliderClamping::Always))
    })
    .changed();
    if changed {
        *v = pct / 100.0;
    }
    changed
}

fn compact_slider(
    ui: &mut Ui,
    label: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    suffix: &str,
) {
    crate::theme::labeled(ui, label, |ui| {
        ui.add(
            Slider::new(value, range)
                .suffix(suffix)
                .max_decimals(2)
                .clamping(SliderClamping::Edits),
        )
    });
}

fn stroke_sample(ui: &mut Ui, color: [u8; 4], width: f32, dashed: bool) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 28.), Sense::hover());
    let tint = Color32::from_rgba_unmultiplied(color[0], color[1], color[2], color[3]);
    ui.painter()
        .rect_filled(rect, 5., ui.visuals().extreme_bg_color);
    let a = rect.left() + 12.;
    let b = rect.right() - 12.;
    let y = rect.center().y;
    let stroke = egui::Stroke::new(width.clamp(0., 20.), tint);
    if dashed {
        let mut x = a;
        while x < b {
            ui.painter()
                .line_segment([egui::pos2(x, y), egui::pos2((x + 11.).min(b), y)], stroke);
            x += 18.;
        }
    } else if b > a {
        ui.painter()
            .line_segment([egui::pos2(a, y), egui::pos2(b, y)], stroke);
    }
}

fn area_position_icon<T>(
    p: &egui::Painter, r: egui::Rect, _: T, key: &str, _: f32, grey: Color32, ink: Color32,
) {
    let offset = match key {
        "left" => vec2(-1., 0.),
        "right" | "beside" => vec2(1., 0.),
        "above" => vec2(0., -1.),
        "below" => vec2(0., 1.),
        _ => egui::Vec2::ZERO,
    } * r.width() * 0.32;
    p.circle_filled(r.center() - offset * 0.6, r.width() * 0.32, grey.gamma_multiply(0.55));
    p.rect_filled(egui::Rect::from_center_size(r.center() + offset, vec2(10., 5.)), 1., ink);
}

pub(crate) fn area_easing(ui: &mut Ui, ease: &mut Ease) {
    if crate::inspector::advanced(ui) {
        named_grid(ui, ease, &EASES, |p, r, _, key, t, grey, ink| {
            ease_demo(p, r, key, t, grey, ink);
        });
    }
}

pub(crate) fn named_grid<T: PartialEq + Copy>(
    ui: &mut Ui,
    value: &mut T,
    opts: &[(T, &str)],
    paint: impl Fn(&egui::Painter, egui::Rect, T, &str, f32, Color32, Color32),
) -> bool {
    let (cols, size) = anim_tile_size(ui);
    let before = *value;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = vec2(6., 6.);
        for row in opts.chunks(cols) {
            ui.horizontal(|ui| named_row(ui, size, value, row, &paint));
        }
    });
    before != *value
}

/// Place independent short option groups on the same six-column track.
pub(crate) fn card_row(ui: &mut Ui, draw: impl FnOnce(&mut Ui, egui::Vec2)) {
    let (_, size) = anim_tile_size(ui);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6., 6.);
        draw(ui, size);
    });
}

pub(crate) fn named_row<T: PartialEq + Copy>(
    ui: &mut Ui,
    size: egui::Vec2,
    value: &mut T,
    row: &[(T, &str)],
    paint: impl Fn(&egui::Painter, egui::Rect, T, &str, f32, Color32, Color32),
) {
    for &(option, name) in row {
        let short = match name {
            "Rounded square" => "Rounded",
            "Warning triangle" => "Warning",
            "Nameplate" => "Plate",
            "Spread along edge" => "Spread",
            "Whole edge at once" => "All at once",
            "Moving trail" => "Trail",
            "Firelight glow" => "Glow",
            "Fast, then easing in" => "Ease out",
            "Slow at both ends" | "Ease in/out" => "In/out",
            "Slide sideways" => "Slide",
            "Typewriter" => "Type",
            "Water fill" => "Water",
            "On ground" => "Ground",
            "Headline pop" => "Headline",
            "Neon sign" => "Neon",
            "Gold luxury" => "Gold",
            "Ticker band" => "Ticker",
            "Three points" => "List",
            "Script + bold" => "Script",
            "Brushed metal" => "Metal",
            "Marquee lights" => "Marquee",
            "Offset print" => "Offset",
            "Pennant banner" => "Pennant",
            "Split-flap board" => "Split flap",
            "Draw border" => "Draw",
            "Fill from centre" => "Fill",
            "Ripple out" => "Ripple",
            "Neon outline" => "Neon",
            "Moving hatch" => "Hatch",
            "3D extrusion" => "Extrude",
            "3D on image" => "Image",
            "Rising motes" => "Motes",
            "Burning edge" => "Burn",
            "Light sweep" => "Sweep",
            "Erase along path" => "Erase",
            "Shrink to centre" => "Shrink",
            "Break apart" => "Break",
            "Particle scatter" => "Scatter",
            "Running glow" => "Running",
            _ => name,
        };
        let on = option == *value;
        let ink = preview_ink(ui, on);
        let key = name.to_lowercase();
        let response = captioned_tile(ui, size, on, short, name, |p, rect, t, grey, _| {
            paint(p, rect, option, &key, t, grey, ink);
        });
        if response.clicked() {
            *value = option;
        }
    }
}

fn region_effect_gallery(ui: &mut Ui, region: &mut Region) -> bool {
    let snapshot = region.clone();
    named_grid(
        ui,
        &mut region.effect,
        &REGION_EFFECTS,
        |p, rect, effect, _, t, grey, blue| {
            let elapsed = if t == 1.0 { 0.55 } else { t * 2.0 };
            paint_region_effect_sample(p, rect, &snapshot, effect, elapsed, grey, blue)
        },
    )
}

/// A circle filling about two thirds of a small effect card.
fn sample_circle(rect: egui::Rect) -> Vec<crate::geo::LonLat> {
    let r = rect.width().min(rect.height()) * 0.32;
    (0..32)
        .map(|k| {
            let a = k as f32 / 32. * std::f32::consts::TAU;
            let p = rect.center() + r * vec2(a.cos(), a.sin());
            [f64::from(p.x), f64::from(p.y)]
        })
        .collect()
}

fn paint_region_effect_sample(
    painter: &egui::Painter,
    rect: egui::Rect,
    region: &Region,
    effect: RegionFx,
    elapsed: f32,
    grey: Color32,
    blue: Color32,
) {
    let mut sample = Region::new("Area".into(), sample_circle(rect));
    sample.effect = effect;
    sample.controls = region.controls.clone();
    if effect != region.effect {
        sample.controls.enable_block(effect);
    }
    // Preview a short cycle without changing the authored layer timing.
    sample.controls.delay = 0.;
    // one short cycle per card loop
    sample.effect_dur = 1.2;
    sample.end = 4.;
    sample.exit = ExitFx::None;
    // Keep preview colours independent of the authored fill and border.
    let rgba = |c: Color32| [c.r(), c.g(), c.b(), 255];
    sample.fill = [grey.r(), grey.g(), grey.b(), 215];
    sample.border = rgba(blue);
    sample.border_width = 2.0 * 1080.0 / rect.height().max(1.0);
    sample.fill_clipped = region.fill_clipped;
    // Fire, particles and 3D presets supply their own colours. Desaturate only
    // the shapes emitted by this thumbnail, preserving alpha and additive glow.
    let layer = painter.layer_id();
    let first = painter.ctx().graphics_mut(|g| g.entry(layer).next_idx().0);
    crate::region::paint_screen_region(painter, rect, &sample, elapsed, None);
    painter.ctx().graphics_mut(|g| {
        let list = g.entry(layer);
        for index in first..list.next_idx().0 {
            list.mutate_shape(egui::layers::ShapeIdx(index), |shape| {
                egui::epaint::shape_transform::adjust_colors(&mut shape.shape, |c| {
                    if *c != Color32::PLACEHOLDER {
                        let v = c.r().max(c.g()).max(c.b());
                        *c = Color32::from_rgba_premultiplied(v, v, v, c.a());
                    }
                });
            });
        }
    });
}

fn route_effect_grid<T: Copy + PartialEq>(
    ui: &mut Ui,
    value: &mut T,
    choices: &[(T, &str)],
    exit: bool,
) {
    let (cols, size) = anim_tile_size(ui);
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        for row in choices.chunks(cols) {
            ui.horizontal(|ui| {
                for &(choice, name) in row {
                    let on = *value == choice;
                    let ink = preview_ink(ui, on);
                    let mut key = name.to_lowercase();
                    if exit {
                        key.insert_str(0, "exit ");
                    }
                    let response = anim_tile(ui, size, on, name, |p, r, t, grey, _| {
                        // Keep the disappearing stroke visible in the resting preview.
                        let phase = if t == 1.0 && exit { 0.2 } else { t };
                        line_demo(p, r, &key, phase, grey, ink);
                    });
                    if response.clicked() {
                        *value = choice;
                    }
                }
            });
        }
    });
}

fn route_animation_picker(ui: &mut Ui, effect: &mut RouteFx) {
    route_effect_grid(
        ui,
        effect,
        &[
            (RouteFx::DrawOn, "Draw on"),
            (RouteFx::Flow, "Flow"),
            (RouteFx::FadeIn, "Fade in"),
        ],
        false,
    );
}

/// Line types as picture cards, each drawn by the same code the map uses.
fn line_type_picker(ui: &mut Ui, line: &mut crate::project::LineKind, dashed: &mut bool) {
    use crate::project::LineKind::*;
    // Preserve the existing two-field encoding of solid and dashed routes.
    let styles = [
        (Normal, false, "Solid"),
        (Normal, true, "Dashed"),
        (Dotted, false, "Dotted"),
        (Bordered, false, "Bordered"),
        (Parallel, false, "Parallel"),
        (Highway, false, "Highway"),
        (Railway, false, "Railway"),
        (Footpath, false, "Footpath"),
        (Pipeline, false, "Pipeline"),
    ];
    let (cols, size) = anim_tile_size(ui);
    let dark = ui.visuals().dark_mode;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        for row in styles.chunks(cols) {
            ui.horizontal(|ui| {
                for &(kind, dash, name) in row {
                    let on = *line == kind && (kind != Normal || *dashed == dash);
                    let ink = if dark && kind == Bordered {
                        Color32::from_gray(135)
                    } else {
                        preview_ink(ui, on)
                    };
                    let response = anim_tile(ui, size, on, name, |p, r, _, _, _| {
                        let pts: Vec<_> = (0..=24).map(|k| {
                            let t = k as f32 / 24.0;
                            egui::pos2(
                                egui::lerp(r.left()..=r.right(), t),
                                r.center().y + (t * std::f32::consts::PI * 1.5).sin() * 6.0,
                            )
                        }).collect();
                        let stroke = egui::Stroke::new(2.5, ink);
                        match kind {
                            Normal if dash => p.extend(egui::Shape::dashed_line(&pts, stroke, 6., 4.)),
                            Normal => { p.add(egui::Shape::line(pts, stroke)); }
                            _ => {
                                let width = if kind == Dotted { 3.0 } else { 7.0 };
                                p.extend(crate::line_kinds::shapes(kind, &pts, width, ink, 0.0));
                            }
                        }
                    });
                    if response.clicked() {
                        (*line, *dashed) = (kind, dash);
                    }
                }
            });
        }
    });
}

fn route_exit_picker(ui: &mut Ui, exit: &mut RouteExit) {
    route_effect_grid(
        ui,
        exit,
        &[
            (RouteExit::None, "None"),
            (RouteExit::Fade, "Fade"),
            (RouteExit::Erase, "Erase"),
            (RouteExit::Retract, "Retract"),
            (RouteExit::FlashOut, "Flash out"),
        ],
        true,
    );
}

pub(crate) fn chips<T: PartialEq + Copy>(ui: &mut Ui, v: &mut T, opts: &[(T, &str)]) {
    // long text lists read better as a dropdown than as rows of wrapped chips
    if opts.len() > 5 {
        crate::theme::dropdown(ui, "", v, opts);
        return;
    }
    group_wrap(ui, |ui| {
        for (o, name) in opts {
            if choice(ui, *v == *o, name).clicked() {
                *v = *o;
            }
        }
    });
}

pub(crate) fn image_symbol(p: &egui::Painter, r: egui::Rect, ink: Color32) {
    p.rect_stroke(r, 2., (1.3, ink), egui::StrokeKind::Inside);
    let at = |x, y| r.lerp_inside(vec2(x, y));
    p.circle_filled(at(0.28, 0.29), r.height() * 0.1, ink);
    p.add(egui::Shape::line(vec![at(0., 0.8), at(0.32, 0.52), at(0.48, 0.66),
        at(0.72, 0.4), at(1., 0.7)], (1.4, ink)));
}

fn text_animation_icon(
    p: &egui::Painter, r: egui::Rect, effect: TextAnim, _: &str, t: f32, grey: Color32, ink: Color32,
) {
    let ease = 1.0 - (1.0 - t).powi(3);
    let mut at = r.center();
    let mut px = r.width().min(28.) * 0.68;
    let mut color = ink;
    let mut text = "Aa";
    match effect {
        TextAnim::None => {}
        TextAnim::Fade => color = ink.gamma_multiply(if t == 1.0 { 0.65 } else { ease }),
        TextAnim::Rise => at.y += (1.0 - ease) * r.height(),
        TextAnim::Slide => at.x -= (1.0 - ease) * r.width(),
        TextAnim::Pop => px *= ease + 0.2 * (t * std::f32::consts::PI).sin(),
        TextAnim::Typewriter => text = if t < 0.33 { "|" } else if t < 0.66 { "A|" } else { "Aa|" },
        TextAnim::WaterFill => color = grey.gamma_multiply(0.5),
    }
    let draw = |p: &egui::Painter, c| {
        p.text(at, egui::Align2::CENTER_CENTER, text, egui::FontId::proportional(px.max(1.)), c);
    };
    draw(p, color);
    if effect == TextAnim::WaterFill {
        let mut clip = p.clip_rect();
        clip.min.y = at.y + px * (0.5 - if t == 1.0 { 0.55 } else { t });
        draw(&p.with_clip_rect(clip), ink);
    }
}

/// Animation styles as a 6-column grid of tiles. Every tile loops its motion; the reduced-motion setting (animation_time 0) keeps them still.
pub(crate) fn anim_grid<T: PartialEq + Copy>(ui: &mut Ui, v: &mut T, opts: &[(T, &str)]) -> bool {
    card_grid(ui, v, opts, |p, icon, _, key, t, grey, _| {
        anim_icon(p, icon, key, t, grey)
    })
}

/// The one picker for every choice that can be shown moving: all options at once, six columns,
/// each tile looping its own demo. `paint` gets the option, its lowercased name, the loop time
/// (0..1), the light grey for the shape and the blue that shows the effect. True when changed.
pub(crate) fn card_grid<T: PartialEq + Copy>(
    ui: &mut Ui,
    v: &mut T,
    opts: &[(T, &str)],
    paint: impl Fn(&egui::Painter, egui::Rect, T, &str, f32, Color32, Color32),
) -> bool {
    let (cols, size) = anim_tile_size(ui);
    // animation and effect cards are pictures only; hover shows the name
    let size = vec2(size.x, size.x);
    let before = *v;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        for row in opts.chunks(cols) {
            ui.horizontal(|ui| {
                for &(o, name) in row {
                    let key = name.to_lowercase();
                    let r = anim_tile(ui, size, *v == o, name, |p, icon, t, grey, blue| {
                        paint(p, icon, o, &key, t, grey, blue)
                    });
                    if r.clicked() {
                        *v = o;
                    }
                }
            });
        }
    });
    *v != before
}

/// Easing choices, the same four everywhere.
pub(crate) const EASES: [(Ease, &str); 4] = [
    (Ease::Linear, "Linear"),
    (Ease::InOut, "Ease in/out"),
    (Ease::Out, "Ease out"),
    (Ease::Cinematic, "Cinematic"),
];

pub(crate) fn ease_cards(ui: &mut Ui, v: &mut Ease) -> bool {
    card_grid(ui, v, &EASES, |p, r, _, k, t, g, b| {
        ease_demo(p, r, k, t, g, b)
    })
}

/// Circle demo for exits and looping looks: a light grey disc, the effect in blue.
pub(crate) fn circle_demo(
    p: &egui::Painter,
    area: egui::Rect,
    key: &str,
    t: f32,
    grey: Color32,
    blue: Color32,
) {
    use std::f32::consts::TAU;
    let c = area.center();
    let r = area.width().min(area.height()) / 2.0;
    let ease = 1.0 - (1.0 - t).powi(3);
    let has = |k: &str| key.contains(k);
    let disc = |a: f32| p.circle_filled(c, r, grey.gamma_multiply(a));
    if has("spin") {
        disc(1.0);
        let a = t * TAU;
        p.circle_filled(c + r * 0.62 * vec2(a.cos(), a.sin()), r * 0.22, blue);
    } else if has("running") || has("trail") {
        disc(1.0);
        // a blue trail running round the rim
        let head = t * TAU;
        let pts: Vec<egui::Pos2> = (0..=16)
            .map(|k| head - k as f32 * 0.09)
            .map(|a| c + r * vec2(a.cos(), a.sin()))
            .collect();
        p.add(egui::Shape::line(pts, egui::Stroke::new(2.5, blue)));
    } else if has("glow") || has("neon") {
        let pulse = 0.5 + 0.5 * (t * TAU).sin();
        for k in 1..=3 {
            p.circle_stroke(
                c,
                r + k as f32 * 1.6,
                egui::Stroke::new(
                    1.6,
                    blue.gamma_multiply((0.5 - k as f32 * 0.13) * (0.5 + pulse)),
                ),
            );
        }
        disc(1.0);
        p.circle_stroke(c, r, egui::Stroke::new(1.5, blue));
    } else if has("spread") {
        disc(1.0);
        let end = ease * TAU;
        let pts: Vec<egui::Pos2> = (0..=24)
            .map(|k| -TAU / 4.0 + end * k as f32 / 24.0)
            .map(|a| c + r * vec2(a.cos(), a.sin()))
            .collect();
        p.add(egui::Shape::line(pts, egui::Stroke::new(2.5, blue)));
    } else if has("whole edge") {
        disc(1.0);
        p.circle_stroke(c, r, egui::Stroke::new(2.5, blue.gamma_multiply(ease)));
    } else if has("erase") {
        // wiped away left to right
        p.with_clip_rect(egui::Rect::from_min_max(
            egui::pos2(area.left() + area.width() * ease, area.top()),
            area.max,
        ))
        .circle_filled(c, r, grey);
        p.line_segment(
            [
                egui::pos2(area.left() + area.width() * ease, area.top()),
                egui::pos2(area.left() + area.width() * ease, area.bottom()),
            ],
            egui::Stroke::new(1.5, blue.gamma_multiply(1.0 - ease)),
        );
    } else if has("shrink") {
        p.circle_filled(c, r * (1.0 - ease), grey);
    } else if has("break") {
        for k in 0..4 {
            let a = TAU * (k as f32 + 0.5) / 4.0;
            let d = vec2(a.cos(), a.sin());
            p.circle_filled(
                c + d * r * 0.45 + d * r * 0.8 * ease,
                r * 0.42,
                grey.gamma_multiply(1.0 - ease),
            );
        }
    } else if has("flash") {
        let flash = (1.0 - (t * 2.0 - 0.6).abs() * 3.0).clamp(0.0, 1.0);
        disc(1.0 - ease);
        p.circle_filled(c, r * (1.0 + 0.2 * flash), blue.gamma_multiply(flash));
    } else if has("scatter") {
        disc(1.0 - ease);
        for k in 0..8 {
            let a = TAU * k as f32 / 8.0 + 0.3;
            p.circle_filled(
                c + vec2(a.cos(), a.sin()) * r * (0.4 + 0.9 * ease),
                1.6,
                blue.gamma_multiply(1.0 - ease),
            );
        }
    } else if has("fade") {
        disc(1.0 - ease);
    } else if has("lively") || has("light") && !has("light |") {
        // a bobbing disc: more travel for livelier motion
        let amp = if has("lively") { 0.22 } else { 0.1 };
        p.circle_filled(c + vec2(0.0, (t * TAU).sin() * r * amp), r * 0.8, grey);
        p.circle_stroke(c, r * 0.8, egui::Stroke::new(1.2, blue.gamma_multiply(0.6)));
    } else if has("instant") {
        disc(if t < 0.3 { 0.0 } else { 1.0 });
    } else if has("draw") {
        let end = ease * TAU;
        let pts: Vec<egui::Pos2> = (0..=24)
            .map(|k| -TAU / 4.0 + end * k as f32 / 24.0)
            .map(|a| c + r * vec2(a.cos(), a.sin()))
            .collect();
        p.add(egui::Shape::line(pts, egui::Stroke::new(2.0, blue)));
        disc(ease * 0.8);
    } else if has("off") || has("none") {
        disc(1.0);
    } else {
        // still and anything else: the plain shape
        disc(1.0);
    }
}

/// Easing demo: the curve itself in grey (time across, progress up), a blue dot riding it, so
/// each card differs even when paused.
pub(crate) fn ease_demo(
    p: &egui::Painter,
    area: egui::Rect,
    key: &str,
    t: f32,
    grey: Color32,
    blue: Color32,
) {
    let has = |k: &str| key.contains(k);
    let f = |t: f32| {
        if has("linear") || has("constant") {
            t
        } else if has("cinematic") {
            t * t * t * (t * (6.0 * t - 15.0) + 10.0)
        } else if has("in/out") || has("in-out") || has("both ends") || has("smooth") {
            t * t * (3.0 - 2.0 * t)
        } else if has("out") || has("fast") {
            1.0 - (1.0 - t).powi(3)
        } else {
            t
        }
    };
    let at = |x: f32| {
        egui::pos2(
            egui::lerp(area.left()..=area.right(), x),
            egui::lerp(area.bottom()..=area.top(), f(x)),
        )
    };
    p.rect_stroke(
        area,
        2.0,
        egui::Stroke::new(0.8, grey.gamma_multiply(0.35)),
        egui::StrokeKind::Inside,
    );
    p.add(egui::Shape::line(
        (0..=24).map(|k| at(k as f32 / 24.0)).collect(),
        egui::Stroke::new(1.6, grey),
    ));
    p.circle_filled(at(t), area.height() * 0.13, blue);
}

/// Motion blur demo: a grey disc sweeping across with blue ghosts trailing it.
pub(crate) fn blur_demo(
    p: &egui::Painter,
    area: egui::Rect,
    key: &str,
    t: f32,
    grey: Color32,
    blue: Color32,
) {
    let ghosts = if key.contains("strong") {
        4
    } else if key.contains("moderate") {
        3
    } else if key.contains("light") {
        2
    } else {
        0
    };
    let r = area.height() * 0.3;
    let x = |s: f32| egui::lerp((area.left() + r)..=(area.right() - r), s);
    let s = t * t * (3.0 - 2.0 * t);
    for k in (1..=ghosts).rev() {
        p.circle_filled(
            egui::pos2(x((s - k as f32 * 0.08).max(0.0)), area.center().y),
            r,
            blue.gamma_multiply(0.5 / k as f32),
        );
    }
    p.circle_filled(egui::pos2(x(s), area.center().y), r, grey);
}

/// Line demo for routes and arrows: a light grey line, with blue showing what the effect does.
pub(crate) fn line_demo(
    p: &egui::Painter,
    area: egui::Rect,
    key: &str,
    t: f32,
    grey: Color32,
    blue: Color32,
) {
    let ease = 1.0 - (1.0 - t).powi(3);
    let has = |k: &str| key.contains(k);
    let pts: Vec<egui::Pos2> = (0..=20)
        .map(|k| {
            let s = k as f32 / 20.0;
            egui::pos2(
                egui::lerp(area.left()..=area.right(), s),
                area.center().y + (s * std::f32::consts::PI * 2.0).sin() * area.height() * 0.22,
            )
        })
        .collect();
    // the part of the line between fractions a and b of its length
    let part = |a: f32, b: f32| -> Vec<egui::Pos2> {
        let n = pts.len() - 1;
        let (i, j) = (
            (a * n as f32).floor() as usize,
            (b * n as f32).ceil() as usize,
        );
        pts[i.min(n)..=j.min(n)].to_vec()
    };
    let line = |pts: Vec<egui::Pos2>, c: Color32, w: f32| {
        if pts.len() > 1 {
            p.add(egui::Shape::line(pts, egui::Stroke::new(w, c)));
        }
    };
    line(pts.clone(), grey.gamma_multiply(0.5), 2.0);
    if has("exit") {
        if has("erase") {
            line(part(ease, 1.0), blue, 2.5);
        } else if has("retract") {
            line(part(0.0, 1.0 - ease), blue, 2.5);
        } else if has("flash") {
            let flash = (1.0 - (t * 2.0 - 0.6).abs() * 3.0).clamp(0.0, 1.0);
            line(
                pts.clone(),
                blue.gamma_multiply((1.0 - ease).max(flash)),
                2.5 + 2.0 * flash,
            );
        } else if has("fade") {
            line(pts.clone(), blue.gamma_multiply(1.0 - ease), 2.5);
        } else {
            line(pts.clone(), blue, 2.5);
        }
    } else if has("flow") || has("stream") {
        p.extend(egui::Shape::dashed_line_with_offset(
            &pts,
            egui::Stroke::new(2.5, blue),
            &[6.0],
            &[5.0],
            11.0 * t,
        ));
    } else if has("fade") {
        line(pts.clone(), blue.gamma_multiply(ease), 2.5);
    } else if has("draw") || has("fly") || has("gradually") {
        line(part(0.0, ease), blue, 2.5);
    } else if has("glow") {
        let pulse = 0.5 + 0.5 * (t * std::f32::consts::TAU).sin();
        line(pts.clone(), blue.gamma_multiply(0.25 + 0.25 * pulse), 7.0);
        line(pts.clone(), blue, 2.5);
    } else if has("off") || has("none") {
        line(pts.clone(), grey, 2.5);
    } else {
        // static, already visible
        line(pts.clone(), blue, 2.5);
    }
}

/// Region placement as icon tiles sized like the animation grid: short name under a light grey
/// drawing, the full description as tooltip and accessible name.
fn placement_tiles(ui: &mut Ui, v: &mut Placement, opts: &[(Placement, &str, &str)]) {
    let (_, size) = anim_tile_size(ui);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        for &(o, short, long) in opts {
            let ink = preview_ink(ui, *v == o);
            let r = captioned_tile(ui, size, *v == o, short, long, |p, icon, t, grey, _| {
                placement_icon(p, icon, o, t, grey, ink)
            });
            if r.clicked() {
                *v = o;
            }
        }
    });
}

/// A tilted base map with a grey circle on it, raised above it (bobbing), or alone with the map
/// dimmed.
fn placement_icon(
    p: &egui::Painter,
    area: egui::Rect,
    placement: Placement,
    t: f32,
    grey: Color32,
    blue: Color32,
) {
    let at = |x: f32, y: f32| area.lerp_inside(vec2(x, y));
    let line = egui::Stroke::new(1.2, grey);
    let sheet = vec![at(0.18, 0.55), at(1.0, 0.55), at(0.82, 1.0), at(0.0, 1.0)];
    // the circle seen on the tilted map is a flat ellipse
    let disc = |cy: f32| -> Vec<egui::Pos2> {
        (0..32)
            .map(|k| {
                let a = k as f32 / 32.0 * std::f32::consts::TAU;
                at(0.5 + 0.22 * a.cos(), cy + 0.1 * a.sin())
            })
            .collect()
    };
    let lift = match placement {
        Placement::Lifted => 0.3 + 0.06 * (t * std::f32::consts::TAU).sin(),
        _ => 0.0,
    };
    if placement == Placement::Only {
        p.add(egui::Shape::convex_polygon(
            sheet,
            grey.gamma_multiply(0.3),
            line,
        ));
    } else {
        p.add(egui::Shape::closed_line(sheet, line));
    }
    if lift > 0.0 {
        // its shadow on the map, and drop lines up to the raised circle
        p.add(egui::Shape::convex_polygon(
            disc(0.77),
            grey.gamma_multiply(0.3),
            egui::Stroke::NONE,
        ));
        for x in [0.28, 0.72] {
            p.line_segment(
                [at(x, 0.77), at(x, 0.77 - lift)],
                egui::Stroke::new(0.8, grey.gamma_multiply(0.6)),
            );
        }
    }
    p.add(egui::Shape::convex_polygon(
        disc(0.77 - lift),
        grey,
        egui::Stroke::new(1.4, blue),
    ));
}

/// Columns and tile size for the animated preview grids at the current panel width.
fn anim_tile_size(ui: &Ui) -> (usize, egui::Vec2) {
    let gap = 6.0;
    let avail = ui.available_width();
    let cols = 6;
    let w = ((avail - gap * (cols as f32 - 1.0)) / cols as f32)
        .floor()
        .max(36.0);
    (cols, vec2(w, w + 14.0))
}

/// One tile of an animated preview grid: a looping drawing above its name.
fn anim_tile(
    ui: &mut Ui,
    size: egui::Vec2,
    on: bool,
    name: &str,
    paint: impl FnOnce(&egui::Painter, egui::Rect, f32, Color32, Color32),
) -> egui::Response {
    captioned_tile(ui, size, on, name, name, paint)
}

fn captioned_tile(
    ui: &mut Ui,
    size: egui::Vec2,
    on: bool,
    name: &str,
    tooltip: &str,
    paint: impl FnOnce(&egui::Painter, egui::Rect, f32, Color32, Color32),
) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(size, Sense::click());
    let vis = ui.visuals();
    let fill = if on {
        vis.selection.bg_fill
    } else if r.hovered() {
        vis.widgets.hovered.weak_bg_fill
    } else {
        vis.widgets.inactive.weak_bg_fill
    };
    let stroke = if on {
        vis.selection.stroke
    } else {
        vis.widgets.inactive.bg_stroke
    };
    let p = ui.painter();
    p.rect(rect, 6.0, fill, stroke, egui::StrokeKind::Inside);
    let w = size.x;
    let icon = egui::Rect::from_min_size(rect.min, vec2(w, w)).shrink(w * 0.24);
    // plays only while pointed at or focused (WCAG 2.2.2), and never with animations turned off
    let playing = ui.style().animation_time > 0.0 && (r.hovered() || r.has_focus());
    let now = ui.input(|i| i.time) as f32;
    // 0..1 over 1.2 s, holding the end for 0.4 s
    let t = if playing {
        ((now % 1.6) / 1.2).min(1.0)
    } else {
        1.0
    };
    // the demo never draws outside its own card (fire, sparks and glows would spill otherwise)
    let demo = p.with_clip_rect(rect.shrink(1.5).intersect(p.clip_rect()));
    // mid grey reads on both the dark and the light panel
    paint(
        &demo,
        icon,
        t,
        crate::theme::anim_grey(vis.dark_mode),
        crate::theme::demo_blue(vis.dark_mode, on),
    );
    // Square tiles use tooltips only. Rectangular tiles include a name strip.
    let labelled = size.y > size.x + 1.0;
    // long names shrink to fit the tile instead of spilling over its edges
    let natural = p
        .layout_no_wrap(
            name.to_owned(),
            egui::FontId::proportional(10.5),
            vis.text_color(),
        )
        .size()
        .x;
    // shrink a little to fit, but never below a readable 9 px: past that the name is cut short
    let font = (10.5 * ((rect.width() - 6.0) / natural.max(1.0)).min(1.0)).max(9.0);
    if labelled {
        let fits = |text: &str| {
            p.layout_no_wrap(text.to_owned(), egui::FontId::proportional(font), vis.text_color())
                .size()
                .x
                <= rect.width() - 6.0
        };
        let mut shown = name.to_owned();
        let mut chars: Vec<char> = name.chars().collect();
        while !fits(&shown) && chars.len() > 1 {
            chars.pop();
            shown = chars.iter().collect::<String>().trim_end().to_owned() + "…";
        }
        p.text(
            egui::pos2(rect.center().x, rect.bottom() - 9.0),
            egui::Align2::CENTER_CENTER,
            shown,
            egui::FontId::proportional(font),
            vis.text_color(),
        );
    }
    if playing {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(33));
    }
    crate::theme::focus_ring(ui, rect, &r);
    // the tile's own name: these grids hold line types, easings and placements as well as animations
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, tooltip));
    r.on_hover_text(tooltip)
}

/// Draws the first `t` of a polyline given in unit coordinates, with a dot at its tip.
fn path_icon(
    p: &egui::Painter,
    area: egui::Rect,
    unit: &[[f32; 2]],
    t: f32,
    c: Color32,
    dashed: bool,
) {
    let pts: Vec<egui::Pos2> = unit
        .iter()
        .map(|[x, y]| area.lerp_inside(vec2(*x, *y)))
        .collect();
    let total: f32 = pts.windows(2).map(|w| w[0].distance(w[1])).sum();
    let ease = 1.0 - (1.0 - t).powi(3);
    let mut left = total * ease;
    let mut drawn = vec![pts[0]];
    for w in pts.windows(2) {
        let d = w[0].distance(w[1]);
        if left >= d {
            drawn.push(w[1]);
            left -= d;
        } else {
            drawn.push(w[0] + (w[1] - w[0]) * (left / d.max(f32::EPSILON)));
            break;
        }
    }
    let stroke = egui::Stroke::new(2.0, c);
    if dashed {
        // the whole route stays faint; the copied part draws over it
        p.add(egui::Shape::dashed_line(
            &pts,
            egui::Stroke::new(1.5, c.gamma_multiply(0.4)),
            4.0,
            3.0,
        ));
    }
    p.add(egui::Shape::line(drawn.clone(), stroke));
    p.circle_filled(*drawn.last().unwrap_or(&pts[0]), 3.0, c);
}

fn anim_icon(p: &egui::Painter, area: egui::Rect, name: &str, t: f32, color: Color32) {
    let ease = 1.0 - (1.0 - t).powi(3);
    let has = |k: &[&str]| k.iter().any(|k| name.contains(k));
    let block = |r: egui::Rect, a: f32| {
        p.circle_filled(
            r.center(),
            r.width().min(r.height()) / 2.0,
            color.gamma_multiply(a),
        )
    };
    let ghost = || {
        p.circle_stroke(
            area.center(),
            area.width().min(area.height()) / 2.0 - 0.5,
            egui::Stroke::new(1.0, color.gamma_multiply(0.35)),
        )
    };
    // the whole circle, shown only inside `clip` (wipe and fill reveals)
    let reveal = |clip: egui::Rect| {
        p.with_clip_rect(clip).circle_filled(
            area.center(),
            area.width().min(area.height()) / 2.0,
            color,
        )
    };
    if has(&["zoom out", "shrink"]) {
        block(
            egui::Rect::from_center_size(area.center(), area.size() * (1.0 - 0.7 * ease)),
            1.0 - 0.6 * ease,
        );
    } else if has(&["pop", "zoom", "grow", "open"]) {
        // pop overshoots a little before settling
        let s = if name.contains("pop") {
            0.3 + 0.7 * ease + 0.15 * (t * std::f32::consts::PI).sin()
        } else {
            0.3 + 0.7 * ease
        };
        block(
            egui::Rect::from_center_size(area.center(), area.size() * s),
            1.0,
        );
    } else if has(&["sideways", "slide"]) {
        block(
            area.translate(vec2(-(1.0 - ease) * area.width(), 0.0)),
            ease,
        );
    } else if has(&["up", "rise"]) {
        block(
            area.translate(vec2(0.0, (1.0 - ease) * area.height())),
            ease,
        );
    } else if has(&["drop"]) {
        block(
            area.translate(vec2(0.0, -(1.0 - ease) * area.height())),
            ease,
        );
    } else if has(&["wipe", "draw"]) {
        ghost();
        reveal(egui::Rect::from_min_size(
            area.min,
            vec2(area.width() * ease, area.height()),
        ));
    } else if has(&["type"]) {
        // three dots appear one after another
        let d = area.width() / 3.0;
        for k in 0..3 {
            let shown = ((t * 3.0) - k as f32).clamp(0.0, 1.0);
            let c = egui::pos2(area.left() + d * (k as f32 + 0.5), area.center().y);
            p.circle_filled(c, d * 0.35, color.gamma_multiply(shown));
        }
    } else if has(&["water", "fill"]) {
        ghost();
        reveal(egui::Rect::from_min_max(
            egui::pos2(area.left(), area.bottom() - area.height() * ease),
            area.max,
        ));
    } else if has(&["pulse"]) {
        block(
            egui::Rect::from_center_size(area.center(), area.size() * 0.6),
            1.0,
        );
        p.circle_stroke(
            area.center(),
            area.width() * (0.3 + 0.5 * ease),
            egui::Stroke::new(1.5, color.gamma_multiply(1.0 - ease)),
        );
    } else if has(&["fade"]) {
        block(area, ease);
    } else if has(&["cut"]) {
        block(area, if t < 0.5 { 0.0 } else { 1.0 });
    } else if has(&["dissolve"]) {
        // one disc fades out as the next fades in
        let r = area.width().min(area.height()) * 0.24;
        let (left, right) = (
            area.center() - vec2(r * 0.6, 0.0),
            area.center() + vec2(r * 0.6, 0.0),
        );
        p.circle_filled(left, r, color.gamma_multiply(1.0 - ease));
        p.circle_filled(right, r, color.gamma_multiply(ease));
    } else if has(&["ink", "bleed"]) {
        // ink spreads out from the centre
        block(
            egui::Rect::from_center_size(area.center(), area.size() * (0.2 + 0.8 * ease)),
            0.3 + 0.7 * ease,
        );
    } else {
        // none: still
        block(area, 1.0);
    }
}

pub(crate) fn motion_blur(ui: &mut Ui, mb: &mut MotionBlur) {
    section(ui, "Motion blur");
    motion_blur_cards(ui, mb);
}

pub(crate) fn motion_blur_cards(ui: &mut Ui, mb: &mut MotionBlur) -> bool {
    card_grid(
        ui,
        mb,
        &[
            (MotionBlur::Off, "Off"),
            (MotionBlur::Light, "Light"),
            (MotionBlur::Moderate, "Moderate"),
            (MotionBlur::Strong, "Strong"),
        ],
        |p, r, _, k, t, g, b| blur_demo(p, r, k, t, g, b),
    )
}

pub(crate) fn span(ui: &mut Ui, start: &mut f32, end: &mut f32, dur: f32) {
    fn field(v: &mut f32, range: std::ops::RangeInclusive<f32>) -> DragValue<'_> {
        DragValue::new(v)
            .range(range)
            .speed(0.1)
            .fixed_decimals(1)
            .suffix(" s")
            .clamp_existing_to_range(false)
    }
    let (lo, hi) = ((*end - 0.1).max(0.0), (*start + 0.1).min(dur));
    crate::theme::pair(
        ui,
        ("Start", field(start, 0.0..=lo)),
        ("End", field(end, hi..=dur)),
    );
}

pub(crate) type MapStyleChoice = (MapStyle, Option<TextureId>);

pub(crate) fn map_thumbnail_button(
    ui: &mut Ui,
    style: MapStyle,
    thumbnail: Option<TextureId>,
    selected: bool,
    size: egui::Vec2,
) -> egui::Response {
    let button = thumbnail
        .map_or_else(
            || egui::Button::new(""),
            |texture| egui::Button::image(egui::Image::new((texture, size))),
        )
        // a preview still loading takes the same room as a loaded one
        .min_size(size + 2.0 * ui.spacing().button_padding)
        .selected(selected);
    let response = ui.add(button);
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::Role::Button,
            response.enabled(),
            selected,
            style.label(),
        )
    });
    response.on_hover_text(style.label())
}

/// Thumbnail grid; returns the style clicked.
fn style_picker(ui: &mut Ui, styles: &[MapStyleChoice], current: MapStyle) -> Option<MapStyle> {
    let mut out = None;
    egui::Grid::new("styles")
        .spacing(vec2(6.0, 6.0))
        .show(ui, |ui| {
            for (k, &(style, thumb)) in styles.iter().enumerate() {
                ui.vertical(|ui| {
                    if map_thumbnail_button(ui, style, thumb, style == current, vec2(96., 64.))
                        .clicked()
                    {
                        out = Some(style);
                    }
                    ui.small(style.label());
                });
                if k % 2 == 1 {
                    ui.end_row();
                }
            }
        });
    out
}

/// Show/Hide chips; returns true when clicked.
pub(crate) fn labels_picker(ui: &mut Ui, labels: &mut bool) -> bool {
    let mut clicked = false;
    group(ui, |ui| {
        for (v, name) in [(true, "Show"), (false, "Hide")] {
            if choice(ui, *labels == v, name).clicked() {
                (*labels, clicked) = (v, true);
            }
        }
    });
    clicked
}

/// Text field that keeps its own buffer while focused, so half-typed values are not reformatted.
fn buffered(ui: &mut Ui, id: Id, shown: String, width: f32) -> (egui::Response, String) {
    let mut buf = ui.data_mut(|d| d.get_temp::<String>(id)).unwrap_or(shown);
    let r = ui.add(TextEdit::singleline(&mut buf).id(id).desired_width(width));
    if r.has_focus() {
        ui.data_mut(|d| d.insert_temp(id, buf.clone()));
    } else {
        ui.data_mut(|d| d.remove_temp::<String>(id));
    }
    (r, buf)
}

/// Seconds, or empty for None.
fn opt_seconds(ui: &mut Ui, id: Id, v: &mut Option<f32>) {
    let (r, buf) = buffered(
        ui,
        id,
        v.map(|x| format!("{x:.1}")).unwrap_or_default(),
        60.0,
    );
    if r.changed() {
        match buf.trim() {
            "" => *v = None,
            t => {
                if let Ok(x) = t.parse::<f32>()
                    && x >= 0.0
                {
                    *v = Some(x);
                }
            }
        }
    }
}

/// Swatch (with picker), `#rrggbb` field and the swatch row. Alpha is left alone.
pub(crate) fn colour(ui: &mut Ui, key: &str, c: &mut [u8; 4]) {
    colour_with_swatches(ui, key, c, &SWATCHES);
}

pub(crate) fn colour_with_swatches(ui: &mut Ui, key: &str, c: &mut [u8; 4], swatches: &[[u8; 3]]) {
    colour_rows(ui, key, None, c, swatches);
}

pub(crate) fn labelled_colour(ui: &mut Ui, key: &str, label: &str, c: &mut [u8; 4]) {
    colour_rows(ui, key, Some(label), c, &SWATCHES);
}

fn colour_rows(ui: &mut Ui, key: &str, label: Option<&str>, c: &mut [u8; 4], swatches: &[[u8; 3]]) {
    let mut bad = false;
    ui.horizontal(|ui| {
        if let Some(label) = label { crate::theme::label_column(ui, label); }
        let mut rgb = [c[0], c[1], c[2]];
        crate::theme::colour_button_srgb(ui, &mut rgb);
        let id = ui.make_persistent_id(("hex", key));
        let (r, buf) = buffered(ui, id, hex(rgb), 70.0);
        if let Some(v) = parse_hex(&buf) {
            if r.changed() {
                rgb = v;
            }
        } else {
            bad = r.has_focus();
        }
        c[..3].copy_from_slice(&rgb);
    });
    if bad {
        ui.colored_label(ui.visuals().error_fg_color, "Use a colour like #f5b942");
    }
    if !swatches.is_empty() {
        let mut rgb = [c[0], c[1], c[2]];
        swatch_grid(ui, &mut rgb, swatches);
        c[..3].copy_from_slice(&rgb);
    }
}

/// Circular swatches with a separate selection ring.
pub(crate) fn swatch_grid(ui: &mut Ui, c: &mut [u8; 3], swatches: &[[u8; 3]]) {
    // one row: swatches shrink to fit; black, grey and white drop off first when it is too narrow
    let fit = |n: usize| ((ui.available_width() - 2. * (n as f32 - 1.)) / n as f32).min(22.);
    let row = if swatches.len() > crate::project::HUES && fit(swatches.len()) < 16. {
        &swatches[..crate::project::HUES]
    } else {
        swatches
    };
    let size = fit(row.len()).max(12.).floor();
    {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = vec2(2., 4.);
            ui.spacing_mut().button_padding = egui::Vec2::ZERO;
            ui.spacing_mut().interact_size.y = size;
            for &[r, g, b] in row {
                let rgb = [r, g, b];
                let selected = *c == rgb;
                let label = hex(rgb);
                let (rect, response) = ui.allocate_exact_size(egui::Vec2::splat(size), Sense::click());
                response.widget_info(|| {
                    egui::WidgetInfo::selected(
                        egui::Role::Button,
                        response.enabled(),
                        selected,
                        &label,
                    )
                });
                let vis = ui.visuals();
                let ring = if selected || response.has_focus() {
                    egui::Stroke::new(1.5, vis.strong_text_color())
                } else if response.hovered() {
                    egui::Stroke::new(1., vis.text_color())
                } else {
                    egui::Stroke::new(1., vis.widgets.inactive.bg_stroke.color)
                };
                ui.painter().circle_stroke(rect.center(), size / 2. - 1., ring);
                ui.painter().circle_filled(rect.center(), size / 2. - 3., Color32::from_rgb(r, g, b));
                if response.clicked() {
                    *c = rgb;
                }
                if response.has_focus() {
                    response.show_tooltip_text(label);
                } else {
                    response.on_hover_text(label);
                }
            }
        });
    }
}

fn hex(c: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

/// `#rrggbb` only.
fn parse_hex(s: &str) -> Option<[u8; 3]> {
    let h = s.trim().strip_prefix('#')?;
    if h.len() != 6 || !h.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let b = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
    Some([b(0)?, b(2)?, b(4)?])
}

// ---------------------------------------------------------------- logic

/// Style and labels this stop inherits from the stops before it, and the length of the leg into it.
fn inherited(p: &Project, i: usize, t: f32) -> (MapStyle, bool, Option<f32>) {
    let mut order: Vec<_> = (0..p.stops.len())
        .filter(|&index| index != i && p.stops[index].t.total_cmp(&t).then(index.cmp(&i)).is_lt())
        .collect();
    order.sort_by(|a, b| p.stops[*a].t.total_cmp(&p.stops[*b].t));
    let (mut st, mut lb, mut prev) = (p.style, p.labels, None::<&CameraStop>);
    for &k in &order {
        let s = &p.stops[k];
        st = s.style.unwrap_or(st);
        lb = s.labels.unwrap_or(lb);
        prev = Some(s);
    }
    (st, lb, prev.map(|q| (t - (q.t + q.hold).min(t)).max(0.0)))
}

/// Updates the stop at `t` (within 0.05 s) to `cam`, or adds one there.
fn upsert_stop(p: &mut Project, t: f32, cam: crate::project::Camera) {
    if let Some(s) = p.stops.iter_mut().find(|s| (s.t - t).abs() < 0.05) {
        s.cam = cam;
        return;
    }
    let dim = map_at(p, t).dim;
    p.stops.push(CameraStop {
        t,
        hold: 0.0,
        ease: Ease::InOut,
        cam,
        style: None,
        labels: None,
        dim,
        transition: Default::default(),
        zoom_delay: 0.0,
        zoom_dur: None,
        camera_phase: None,
    });
}

fn icon_choices() -> [(IconKind, &'static str); 8] {
    use IconKind::*;
    [
        (Car, "Car"),
        (Motorbike, "Motorbike"),
        (Bus, "Coach"),
        (Walk, "Person"),
        (Metro, "Metro"),
        (Train, "Train"),
        (Plane, "Plane"),
        (Ship, "Boat"),
    ]
}

/// Head icon picker, size, rotation, position and timing, shared by routes and arrows.
fn head_controls(
    ui: &mut Ui,
    icon: &mut Option<RouteIcon>,
    err: &mut String,
    recent: &[(IconKind, TextureId)],
) {
    let open_id = ui.scope_id().with("head_library_open");
    group_wrap(ui, |ui| {
        if crate::theme::icon_toggle(ui, icon.is_none(), crate::theme::icon::MINUS, "None").clicked() {
            *icon = None;
        }
        for (k, name) in icon_choices() {
            let on = icon.as_ref().is_some_and(|x| x.kind == k);
            if crate::theme::icon_toggle(ui, on, k.glyph().unwrap_or_default(), name)
                .clicked()
            {
                *icon = pick_icon(icon, Some(k));
                err.clear();
            }
        }
        let text = matches!(
            icon,
            Some(RouteIcon {
                kind: IconKind::Text { .. },
                ..
            })
        );
        if crate::theme::icon_toggle(ui, text, crate::theme::icon::TEXT, "Text label")
            .clicked()
            && !text
        {
            *icon = pick_icon(
                icon,
                Some(IconKind::Text {
                    text: "Label".into(),
                }),
            );
        }
        let custom = matches!(
            icon,
            Some(RouteIcon {
                kind: IconKind::Custom { .. },
                ..
            })
        );
        if crate::theme::icon_toggle(ui, custom, crate::theme::icon::IMAGE, "Custom").clicked()
            && let Some(p) = rfd::FileDialog::new()
                .add_filter("Image", &crate::import::IMAGE_EXT)
                .pick_file()
        {
            match import_icon(&p) {
                Ok(k) => {
                    *icon = pick_icon(icon, Some(k));
                    err.clear();
                }
                Err(e) => *err = e.to_string(),
            }
        }
        let library = match icon {
            Some(RouteIcon {
                kind: IconKind::Library { key },
                ..
            }) => Some(key.clone()),
            _ => None,
        };
        let mut open = ui.data(|d| d.get_temp(open_id)).unwrap_or(false);
        if crate::theme::icon_toggle(ui, library.is_some() || open, crate::theme::icon::PACKAGE, "Library")
            .on_hover_text("Pick any icon from the icon library")
            .clicked()
        {
            open = !open;
        }
        ui.data_mut(|d| d.insert_temp(open_id, open));
    });
    if ui.data(|d| d.get_temp(open_id)).unwrap_or(false) {
        let current = match icon {
            Some(RouteIcon {
                kind: IconKind::Library { key },
                ..
            }) => key.as_str(),
            _ => "",
        };
        if let Some(key) = amenity_picker(ui, current) {
            *icon = pick_icon(icon, Some(IconKind::Library { key: key.into() }));
            err.clear();
        }
    }
    if !err.is_empty() {
        ui.colored_label(ui.visuals().error_fg_color, &*err);
    }
    if !recent.is_empty() {
        ui.horizontal_wrapped(|ui| {
            for (k, t) in recent {
                if ui
                    .add(egui::Button::image(egui::Image::new((
                        *t,
                        vec2(24.0, 24.0),
                    ))))
                    .on_hover_text("Recent custom icon")
                    .clicked()
                {
                    *icon = pick_icon(icon, Some(k.clone()));
                }
            }
        });
    }
    if let Some(RouteIcon {
        kind: IconKind::Text { text },
        ..
    }) = icon
    {
        field(ui, text, "Text that rides the line");
    }
    if let Some(ic) = icon {
        crate::theme::labeled(ui, "Size", |ui| {
            ui.add(Slider::new(&mut ic.size, 12.0..=96.0).clamping(SliderClamping::Edits))
        });
        ui.checkbox(&mut ic.rotate, "Rotate with path");
        crate::theme::labeled(ui, "Angle", |ui| {
            ui.add(
                egui::DragValue::new(&mut ic.angle)
                    .range(-180.0..=180.0)
                    .speed(1.0)
                    .suffix("°"),
            )
        })
        .on_hover_text("Turn the icon further, clockwise, if it doesn't point along the line");
        if matches!(ic.kind, IconKind::Library { .. } | IconKind::Custom { .. }) {
            ui.checkbox(&mut ic.flip, "Flip left-right")
                .on_hover_text("Mirror the icon, e.g. so a car drawn facing left faces right");
        }
        use crate::project::HeadPlace;
        crate::theme::labeled(ui, "Position", |ui| {
            ui.horizontal_wrapped(|ui| {
                for (p, name, tip) in [
                    (HeadPlace::OnLine, "On line", "Centred on the line's tip"),
                    (HeadPlace::Ahead, "Ahead", "Just in front of the tip, leading the line"),
                    (HeadPlace::Above, "Above", "Beside the tip, on the line's upper side"),
                    (HeadPlace::Below, "Below", "Beside the tip, on the line's lower side"),
                ] {
                    if choice(ui, ic.place == p, name).on_hover_text(tip).clicked() {
                        ic.place = p;
                    }
                }
            })
            .response
        });
        ui.checkbox(&mut ic.after_line, "Appear after the line finishes")
            .on_hover_text("The head waits at the end until the line has drawn in");
        crate::theme::labeled(ui, "Delay (s)", |ui| {
            ui.add(
                egui::DragValue::new(&mut ic.delay)
                    .speed(0.05)
                    .range(0.0..=30.0)
                    .fixed_decimals(1),
            )
        })
        .on_hover_text(if ic.after_line {
            "Seconds after the line finishes"
        } else {
            "Seconds after the line starts"
        });
    }
}

/// The icon a picker choice gives, keeping the previous size, placement and timing.
fn pick_icon(prev: &Option<RouteIcon>, kind: Option<IconKind>) -> Option<RouteIcon> {
    let kind = kind?;
    // heads turn with the path; text labels stay level. A new icon drops the old one's angle and flip.
    let rotate = !matches!(kind, IconKind::Text { .. });
    Some(match prev {
        Some(p) => RouteIcon {
            kind,
            rotate,
            angle: 0.0,
            flip: false,
            ..p.clone()
        },
        None => RouteIcon {
            kind,
            size: 65.0,
            rotate,
            place: crate::project::HeadPlace::Ahead,
            delay: 0.0,
            after_line: false,
            angle: 0.0,
            flip: false,
        },
    })
}

/// Distinct custom icons on this project's routes, most recently added layer first, at most 8.
fn recent_icons(p: &Project) -> Vec<IconKind> {
    let mut out: Vec<IconKind> = vec![];
    for l in p.layers.iter().rev() {
        if let Layer::Route {
            icon:
                Some(RouteIcon {
                    kind: k @ IconKind::Custom { .. },
                    ..
                }),
            ..
        } = l
            && !out.contains(k)
        {
            out.push(k.clone());
        }
    }
    out.truncate(8);
    out
}

fn icon_texture(ui: &Ui, app: &mut App, k: &IconKind) -> Option<TextureId> {
    let IconKind::Custom { png_base64 } = k else {
        return None;
    };
    let mut h = std::collections::hash_map::DefaultHasher::new();
    png_base64.hash(&mut h);
    let key = h.finish();
    if let Some(t) = app.icon_tex.get(&key) {
        return Some(t.id());
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(png_base64)
        .ok()?;
    let img = crate::import::decode_embedded(&bytes)?;
    let ci = egui::ColorImage::from_rgba_unmultiplied(
        [img.width() as usize, img.height() as usize],
        &img,
    );
    let t = ui
        .ctx()
        .load_texture("recent-icon", ci, egui::TextureOptions::LINEAR);
    let id = t.id();
    app.icon_tex.insert(key, t);
    Some(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::Camera;

    const CAM: Camera = Camera {
        center: [0.0, 0.0],
        zoom: 3.0,
        bearing: 0.0,
        pitch: 0.0,
    };

    fn stop(t: f32, hold: f32, style: Option<MapStyle>) -> CameraStop {
        CameraStop {
            t,
            hold,
            ease: Ease::InOut,
            cam: CAM,
            style,
            labels: None,
            dim: 0.0,
            transition: Default::default(),
            zoom_delay: 0.0,
            zoom_dur: None,
            camera_phase: None,
        }
    }

    /// Draws the inspector for `sel` once, headless, with no input.
    fn view_once(p: Project, sel: Selection) -> (Project, usize) {
        let ctx = egui::Context::default();
        let mut app = App::with_tiles(
            &ctx,
            crate::tiles::TileCache::without_workers(std::env::temp_dir()),
        );
        (app.project, app.sel) = (p.clone(), sel);
        ctx.run_ui(Default::default(), |ui| show(ui, &mut app))
            .textures_delta
            .clear();
        (app.project, app.history.past.len())
    }

    #[test]
    fn colour_presets_are_one_row_with_neutrals_when_room() {
        let tiles = |width: f32| {
            let ctx = egui::Context::default();
            ctx.enable_accesskit();
            let mut c = [255u8, 255, 255];
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width, 400.),
                    )),
                    ..Default::default()
                },
                |ui| super::swatch_grid(ui, &mut c, &crate::project::SWATCHES),
            );
            out.textures_delta.clear();
            let tiles: Vec<(String, i64)> = out
                .platform_output
                .accesskit_update
                .unwrap()
                .nodes
                .into_iter()
                .filter_map(|(_, n)| Some((n.label()?.to_owned(), n.bounds()?.y0 as i64)))
                .filter(|(l, _)| l.starts_with('#'))
                .collect();
            assert!(
                tiles.iter().all(|(_, y)| *y == tiles[0].1),
                "one row: {tiles:?}"
            );
            tiles
        };
        let wide = tiles(420.);
        assert_eq!(wide.len(), 15);
        assert!(wide.iter().any(|(l, _)| l == "#ff383c"), "red");
        for neutral in ["#000000", "#8e8e93", "#ffffff"] {
            assert!(wide.iter().any(|(l, _)| l == neutral), "missing {neutral}");
        }
        assert_eq!(tiles(220.).len(), 12, "narrow panels keep the twelve hues");
    }

    #[test]
    fn camera_stop_can_restore_inherited_style_and_place_names() {
        let ctx = egui::Context::default();
        let mut app = App::with_tiles(
            &ctx,
            crate::tiles::TileCache::without_workers(std::env::temp_dir()),
        );
        let mut first = stop(0., 0., Some(MapStyle::Light));
        first.labels = Some(false);
        let mut next = stop(3., 0., Some(MapStyle::Dark));
        next.labels = Some(true);
        app.project.stops = vec![first, next];
        app.sel = Selection::Stop(1);
        let before = app.project.clone();
        let frame = |app: &mut App, events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| show(ui, app),
            );
            output.textures_delta.clear();
            output
        };
        for label in ["Inherit map style", "Inherit place names"] {
            let output = frame(&mut app, vec![]);
            let position = output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.galley.job.text == label => {
                        Some(text.pos + text.galley.rect.center().to_vec2())
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("missing {label}"));
            let button = |pressed| egui::Event::PointerButton {
                pos: position,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            frame(
                &mut app,
                vec![egui::Event::PointerMoved(position), button(true)],
            );
            frame(&mut app, vec![button(false)]);
        }
        assert_eq!(app.project.stops[1].style, None);
        assert_eq!(app.project.stops[1].labels, None);
        assert_eq!(map_at(&app.project, 3.).to, (MapStyle::Light, false));
        assert!(app.history.undo(&mut app.project));
        assert!(app.history.undo(&mut app.project));
        assert_eq!(app.project, before);
    }

    #[test]
    fn region_effect_gallery_picks_clicked_card() {
        use crate::gallery::tests::{center, input};
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut region = Region::new(String::new(), Vec::new());
        region.effect = RegionFx::Blink;
        let mut run = |pointer| {
            let mut changed = false;
            let mut out = ctx.run_ui(input(pointer), |ui| {
                ui.set_width(280.);
                changed = region_effect_gallery(ui, &mut region);
            });
            out.textures_delta.clear();
            (changed, out.platform_output.accesskit_update.unwrap())
        };
        let (_, tree) = run(None);
        assert_eq!(center(&tree, "Draw border").y, center(&tree, "Neon outline").y);
        assert!(center(&tree, "Aura").y > center(&tree, "Draw border").y);
        // every effect card is laid out at once, the last one included
        let last = REGION_EFFECTS[REGION_EFFECTS.len() - 1].1.to_owned();
        assert!(
            tree.nodes
                .iter()
                .any(|(_, n)| n.label() == Some(last.as_str())),
            "{last}"
        );
        let at = center(&tree, "Fade in");
        run(Some((at, true)));
        assert!(run(Some((at, false))).0);
        drop(run);
        assert_eq!(region.effect, RegionFx::FadeIn);
    }

    #[test]
    fn route_effects_align_in_six_columns_and_select_by_name() {
        use crate::gallery::tests::{center, input};
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut effect = RouteFx::DrawOn;
        let mut exit = RouteExit::None;
        let mut run = |pointer| {
            let out = crate::theme::test_frame(&ctx, input(pointer), |ui| {
                ui.set_width(270.);
                route_animation_picker(ui, &mut effect);
                route_exit_picker(ui, &mut exit);
            });
            out.platform_output.accesskit_update.unwrap()
        };
        let tree = run(None);
        for (a, b) in [("Draw on", "None"), ("Flow", "Fade"), ("Fade in", "Erase")] {
            assert_eq!(center(&tree, a).x, center(&tree, b).x);
        }
        assert_eq!(center(&tree, "None").y, center(&tree, "Flash out").y);
        assert_eq!(center(&tree, "Flow").x - center(&tree, "Draw on").x, 46.0);
        for name in ["Flow", "Retract"] {
            let at = center(&tree, name);
            run(Some((at, true)));
            run(Some((at, false)));
        }
        drop(run);
        assert_eq!(effect, RouteFx::Flow);
        assert_eq!(exit, RouteExit::Retract);
    }

    #[test]
    fn inspector_omits_unavailable_attachment_sections() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut app = App::with_tiles(&ctx, crate::tiles::TileCache::without_workers(std::env::temp_dir()));
        app.map_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(800., 450.));
        app.project.insert_layer(0, Layer::new_title("Yangon".into(), [0.5, 0.5], 0.), Default::default());
        app.sel = Selection::Layer(0);
        let mut raw = crate::gallery::tests::input(None);
        raw.screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(370., 4000.)));
        let out = crate::theme::test_frame(&ctx, raw, |ui| show(ui, &mut app));
        let tree = out.platform_output.accesskit_update.unwrap();
        let has = |name: &str| tree.nodes.iter().any(|(_, node)| node.label() == Some(name));
        assert!(has("Delete layer"));
        assert!(!has("Add a key at the playhead"));
        assert!(!has("Rotation °"));
        assert!(!has("Motion attachment"));
        assert!(!has("3D attachment"));
    }

    #[test]
    fn beginner_inspectors_scroll_in_both_themes_without_exposing_advanced_actions() {
        use crate::project::{CALLOUTS, Region, TEXT_FX};
        let city = [96.15, 16.8];
        let points = vec![city, [96.3, 16.8], [96.3, 17.]];
        for (theme, width) in [(egui::ThemePreference::Dark, 320.), (egui::ThemePreference::Light, 380.)] {
            let ctx = egui::Context::default();
            crate::theme::apply(&ctx);
            ctx.set_theme(theme);
            ctx.enable_accesskit();
            let mut app = App::with_tiles(&ctx, crate::tiles::TileCache::without_workers(std::env::temp_dir()));
            app.map_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(800., 450.));
            let layers = [
                Layer::new_marker(city, "Yangon".into(), [255; 4], 0.),
                Layer::new_route(points.clone(), false),
                Layer::Region(Region::new("Area".into(), points.clone())),
                Layer::new_title("Yangon".into(), [0.5; 2], 0.),
                Layer::new_callout_from(&CALLOUTS[0], city),
                Layer::new_text_fx(&TEXT_FX[0], [0.5; 2]),
                Layer::new_popup(city, String::new(), "Yangon".into()),
                Layer::new_overlay(city, String::new(), 1., "Photo".into(), 1.),
                Layer::new_arrow(city, points[1]),
                Layer::new_chart([0.5; 2], [0.3; 2]),
            ];
            for (i, layer) in layers.into_iter().enumerate() {
                app.project.insert_layer(i, layer, Default::default());
                app.sel = Selection::Layer(i);
                let render = |app: &mut App, scroll| {
                    let mut raw = crate::gallery::tests::input(None);
                    raw.screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(width, 420.)));
                    raw.events.push(egui::Event::PointerMoved(egui::pos2(10., 100.)));
                    if scroll {
                        raw.events.push(egui::Event::MouseWheel {
                            unit: egui::MouseWheelUnit::Point,
                            phase: egui::TouchPhase::Move,
                            source: egui::MouseWheelSource::Trackpad,
                            delta: vec2(0., -6000.),
                            modifiers: egui::Modifiers::default(),
                        });
                    }
                    crate::theme::test_frame(&ctx, raw, |ui| show(ui, app)).platform_output.accesskit_update.unwrap()
                };
                let top = render(&mut app, false);
                let delete_y = |tree: &egui::accesskit::TreeUpdate| {
                    tree.nodes.iter().find(|(_, n)| n.label() == Some("Delete layer"))
                        .and_then(|(_, n)| n.bounds()).unwrap().y0
                };
                assert!(delete_y(&top) > 420., "layer {i} starts at the top");
                assert!(!top.nodes.iter().any(|(_, n)| matches!(n.label(),
                    Some("Add a key at the playhead" | "Next key" | "Previous key" | "Advanced"))));
                render(&mut app, true);
                let bottom = render(&mut app, false);
                assert!(delete_y(&bottom) < delete_y(&top), "layer {i} must scroll");
            }
        }
    }

    #[test]
    fn project_actions_give_way_to_tool_defaults() {
        use crate::gallery::tests::input;
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut app = App::with_tiles(&ctx, crate::tiles::TileCache::without_workers(std::env::temp_dir()));
        app.project.export.aspect = crate::project::Aspect::Portrait;
        app.project.duration = 1.3;
        for (tool, heading, project) in [
            (crate::app::Tool::Select, "Project", true),
            (crate::app::Tool::Marker, "Pin defaults", false),
        ] {
            app.tool = tool;
            let out = crate::theme::test_frame(&ctx, input(None), |ui| show(ui, &mut app));
            let tree = out.platform_output.accesskit_update.unwrap();
            let has = |name: &str| tree.nodes.iter().any(|(_, n)| n.label().or(n.value()) == Some(name));
            assert!(has(heading));
            assert_eq!(has("Add audio"), project);
            assert_eq!(has("Find a place"), project);
            assert_eq!(has("1080 × 1920 | 1.3 s"), project);
        }
    }

    #[test]
    fn pin_actions_share_a_row_and_flat_requires_pinning() {
        use crate::gallery::tests::{center, input};
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut app = App::with_tiles(&ctx, crate::tiles::TileCache::without_workers(std::env::temp_dir()));
        app.project.insert_layer(0, Layer::new_marker([96., 17.], String::new(), [255; 4], 0.), Default::default());
        let render = |app: &mut App, pointer| {
            let mut raw = input(pointer);
            raw.screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(320., 200.)));
            crate::theme::test_frame(&ctx, raw, |ui| { layer_actions(ui, app, 0); }).platform_output.accesskit_update.unwrap()
        };
        let tree = render(&mut app, None);
        let at = center(&tree, "Flat on map");
        assert_eq!(center(&tree, "Pin to map").y, at.y);
        let initial = matches!(app.project.layers[0], Layer::Marker { flat: true, .. });
        render(&mut app, Some((at, true)));
        render(&mut app, Some((at, false)));
        if let Layer::Marker { flat, screen_anchor, .. } = &mut app.project.layers[0] {
            assert_ne!(*flat, initial);
            *screen_anchor = Some([0.5, 0.5]);
        }
        let tree = render(&mut app, None);
        assert!(tree.nodes.iter().any(|(_, n)| n.label() == Some("Flat on map") && n.is_disabled()));
    }

    #[test]
    fn popup_pin_grid_wraps_and_updates_the_pin() {
        use crate::gallery::tests::{center, input};
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut app = App::with_tiles(&ctx, crate::tiles::TileCache::without_workers(std::env::temp_dir()));
        app.project.layers.push(Layer::new_popup([96., 17.], String::new(), "Yangon".into()));
        app.sel = Selection::Layer(0);
        let mut run = |pointer| {
            let mut raw = input(pointer);
            raw.screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(370., 4000.)));
            crate::theme::test_frame(&ctx, raw, |ui| show(ui, &mut app)).platform_output.accesskit_update.unwrap()
        };
        let tree = run(None);
        let at = center(&tree, "Home");
        assert_eq!(center(&tree, "Image").y, center(&tree, "Flag").y);
        assert!(at.y > center(&tree, "Flag").y);
        run(Some((at, true)));
        run(Some((at, false)));
        drop(run);
        assert!(matches!(&app.project.layers[0], Layer::Popup { pin, .. } if pin == POPUP_PINS[6].0));
    }

    #[test]
    fn text_animation_grid_wraps_after_six_and_selects_water_fill() {
        use crate::gallery::tests::{center, input};
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut app = App::with_tiles(&ctx, crate::tiles::TileCache::without_workers(std::env::temp_dir()));
        app.project.layers.push(Layer::new_title("Yangon".into(), [0.5, 0.5], 0.));
        app.sel = Selection::Layer(0);
        let mut run = |pointer| {
            let mut raw = input(pointer);
            raw.screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(370., 4000.)));
            crate::theme::test_frame(&ctx, raw, |ui| show(ui, &mut app)).platform_output.accesskit_update.unwrap()
        };
        let tree = run(None);
        let at = center(&tree, "Water fill");
        assert_eq!(center(&tree, "Fade").y, center(&tree, "Typewriter").y);
        assert!(at.y > center(&tree, "Typewriter").y);
        run(Some((at, true)));
        run(Some((at, false)));
        drop(run);
        assert!(matches!(app.project.layers[0], Layer::Title { anim: TextAnim::WaterFill, .. }));
    }

    #[test]
    fn line_gallery_switches_between_legacy_dashes_and_dots() {
        use crate::gallery::tests::{center, input};
        use crate::project::LineKind;
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut kind = LineKind::Normal;
        let mut dashed = true;
        let mut run = |pointer| {
            let out = crate::theme::test_frame(&ctx, input(pointer), |ui| {
                ui.set_width(270.);
                line_type_picker(ui, &mut kind, &mut dashed);
            });
            (out.platform_output.accesskit_update.unwrap(), kind, dashed)
        };
        let (tree, _, _) = run(None);
        for (name, expected) in [
            ("Dotted", (LineKind::Dotted, false)),
            ("Dashed", (LineKind::Normal, true)),
            ("Solid", (LineKind::Normal, false)),
        ] {
            let at = center(&tree, name);
            run(Some((at, true)));
            let (_, kind, dashed) = run(Some((at, false)));
            assert_eq!((kind, dashed), expected);
        }
    }

    #[test]
    fn card_grid_shows_every_option_six_to_a_row_and_picks_on_click() {
        use crate::gallery::tests::{center, input};
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let opts: Vec<(usize, String)> = (0..8).map(|k| (k, format!("Option {k}"))).collect();
        let named: Vec<(usize, &str)> = opts.iter().map(|(k, n)| (*k, n.as_str())).collect();
        let mut v = 0usize;
        let mut run = |pointer| {
            let mut out = ctx.run_ui(input(pointer), |ui| {
                ui.set_width(300.);
                card_grid(ui, &mut v, &named, |p, r, _, k, t, g, b| {
                    circle_demo(p, r, k, t, g, b)
                });
            });
            out.textures_delta.clear();
            out.platform_output.accesskit_update.unwrap()
        };
        let tree = run(None);
        let tops: Vec<i64> = (0..8)
            .map(|k| {
                let label = format!("Option {k}");
                let (_, n) = tree
                    .nodes
                    .iter()
                    .find(|(_, n)| n.label() == Some(label.as_str()))
                    .unwrap();
                n.bounds().unwrap().y0 as i64
            })
            .collect();
        assert!(
            tops[..6].iter().all(|y| *y == tops[0]),
            "six in the first row: {tops:?}"
        );
        assert!(tops[6] > tops[0], "the rest wrap below: {tops:?}");
        let at = center(&tree, "Option 7");
        run(Some((at, true)));
        run(Some((at, false)));
        drop(run);
        assert_eq!(v, 7);
    }

    #[test]
    fn card_demos_draw_every_key_through_the_loop() {
        let ctx = egui::Context::default();
        let keys = [
            "none",
            "off",
            "fade",
            "erase along path",
            "shrink to centre",
            "break apart",
            "flash out",
            "particle scatter",
            "glow",
            "running glow",
            "moving trail",
            "spin",
            "spread along edge",
            "whole edge at once",
            "draw",
            "instant",
            "still",
            "light",
            "lively",
            "looping glow",
        ];
        let lines = [
            "draw on",
            "flow",
            "fade in",
            "fly in",
            "static",
            "draws gradually a→b",
            "glow",
            "off",
            "exit none",
            "exit fade",
            "exit erase",
            "exit retract to end",
            "exit flash out",
        ];
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let p = ui.painter().clone();
            let area = egui::Rect::from_min_size(egui::pos2(10., 10.), vec2(30., 30.));
            let (g, b) = (Color32::GRAY, Color32::BLUE);
            for t in [0.0, 0.33, 0.5, 0.99, 1.0] {
                for k in keys {
                    circle_demo(&p, area, k, t, g, b);
                }
                for k in lines {
                    line_demo(&p, area, k, t, g, b);
                }
                for (_, k) in EASES {
                    ease_demo(&p, area, &k.to_lowercase(), t, g, b);
                }
                for k in ["off", "light", "moderate", "strong"] {
                    blur_demo(&p, area, k, t, g, b);
                }
            }
        });
        out.textures_delta.clear();
        assert!(out.shapes.len() > 100);
    }

    #[test]
    fn placement_tiles_name_each_choice_and_pick_on_click() {
        use crate::gallery::tests::{center, input};
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut placement = Placement::Flat;
        let opts = [
            (Placement::Flat, "Flat", "Flat on the map"),
            (Placement::Lifted, "Lifted", "Lifted off the map"),
            (Placement::Only, "Only", "Show only the region"),
        ];
        let mut run = |pointer| {
            let mut out = ctx.run_ui(input(pointer), |ui| {
                ui.set_width(300.);
                placement_tiles(ui, &mut placement, &opts);
            });
            out.textures_delta.clear();
            out.platform_output.accesskit_update.unwrap()
        };
        let tree = run(None);
        center(&tree, "Flat on the map");
        let at = center(&tree, "Show only the region");
        run(Some((at, true)));
        run(Some((at, false)));
        drop(run);
        assert_eq!(placement, Placement::Only);
    }

    #[test]
    fn region_effect_previews_render_without_editing_the_layer() {
        let ctx = egui::Context::default();
        for (effect, _) in REGION_EFFECTS {
            let mut region = Region::new(String::new(), Vec::new());
            region.effect = effect;
            region.controls.enable_block(effect);
            let before = region.clone();
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                ui.set_width(280.);
                assert!(!region_effect_gallery(ui, &mut region));
            });
            output.textures_delta.clear();
            assert!(output.shapes.len() > REGION_EFFECTS.len(), "{effect:?}");
            // every demo stays inside the 280 px grid of cards
            for shape in &output.shapes {
                let drawn = shape
                    .shape
                    .visual_bounding_rect()
                    .intersect(shape.clip_rect);
                assert!(
                    !drawn.is_positive() || drawn.right() <= 281.,
                    "{effect:?} spills to {drawn:?}"
                );
            }
            assert_eq!(region, before);
        }
    }

    #[test]
    fn viewing_does_not_edit() {
        // first stop: its leg is 0 s, so a clamping zoom_delay field would zero it
        let mut s0 = stop(0.0, 0.0, None);
        s0.zoom_delay = 2.0;
        let p = Project {
            stops: vec![s0],
            ..Default::default()
        };
        assert_eq!(view_once(p.clone(), Selection::Stop(0)), (p, 0));
        // a split's second half has effect_dur 0, below the slider's 0.2; an inverted span is left alone too
        let mut r =
            crate::project::Region::new("R".into(), vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]);
        (r.effect_dur, r.start, r.end) = (0.0, 6.0, 5.0);
        let p = Project {
            layers: vec![
                Layer::Region(r),
                Layer::new_route(vec![[0.0, 0.0], [1.0, 1.0]], false),
            ],
            ..Default::default()
        };
        assert_eq!(view_once(p.clone(), Selection::Layer(0)), (p.clone(), 0));
        assert_eq!(view_once(p.clone(), Selection::Layer(1)), (p, 0));
    }

    #[test]
    fn icon_choice_mapping() {
        assert_eq!(pick_icon(&None, None), None);
        let plane = pick_icon(&None, Some(IconKind::Plane)).unwrap();
        assert_eq!(
            (plane.size, plane.rotate, plane.place),
            (65.0, true, crate::project::HeadPlace::Ahead),
            "new heads lead the line at 65 px"
        );
        let walk = pick_icon(
            &Some(RouteIcon {
                size: 50.0,
                ..plane.clone()
            }),
            Some(IconKind::Walk),
        )
        .unwrap();
        assert_eq!(
            (walk.kind.clone(), walk.size, walk.rotate),
            (IconKind::Walk, 50.0, true),
            "keeps size, turns with the path by default"
        );
        assert!(
            pick_icon(
                &None,
                Some(IconKind::Custom {
                    png_base64: "x".into()
                })
            )
            .unwrap()
            .rotate
        );
        assert!(
            !pick_icon(&None, Some(IconKind::Text { text: "A".into() }))
                .unwrap()
                .rotate,
            "text labels stay level"
        );
        let names: Vec<_> = icon_choices().into_iter().map(|c| c.1).collect();
        assert_eq!(
            names[..6],
            ["Car", "Motorbike", "Coach", "Person", "Metro", "Train"],
            "the reference's route heads come first"
        );
        assert!(
            icon_choices().iter().all(|(k, _)| k.glyph().is_some()),
            "every choice has a Phosphor glyph"
        );
    }

    #[test]
    fn recent_icons_distinct_newest_first_capped() {
        let mut p = Project::default();
        for n in 0..10 {
            let mut l = Layer::new_route(vec![], false);
            if let Layer::Route { icon, .. } = &mut l {
                *icon = pick_icon(
                    &None,
                    Some(IconKind::Custom {
                        png_base64: format!("{}", n % 9),
                    }),
                );
            }
            p.layers.push(l);
        }
        let r = recent_icons(&p);
        assert_eq!(r.len(), 8);
        assert_eq!(
            r[0],
            IconKind::Custom {
                png_base64: "0".into()
            },
            "layer 9 reuses icon 0"
        );
    }

    #[test]
    fn hex_fields_accept_rrggbb_only() {
        assert_eq!(parse_hex("#f5b942"), Some([0xf5, 0xb9, 0x42]));
        assert_eq!(parse_hex(" #FFFFFF "), Some([255, 255, 255]));
        for bad in ["f5b942", "#f5b94", "#f5b9421", "#gggggg", "", "#ffé000"] {
            assert_eq!(parse_hex(bad), None, "{bad}");
        }
        assert_eq!(hex([0xf5, 0xb9, 0x42]), "#f5b942");
    }

    #[test]
    fn inheritance_and_leg() {
        let p = Project {
            style: MapStyle::Satellite,
            stops: vec![
                stop(6.0, 0.0, None),
                stop(0.0, 1.0, None),
                stop(3.0, 0.0, Some(MapStyle::Dark)),
            ],
            ..Default::default()
        };
        assert_eq!(
            inherited(&p, 1, 0.),
            (MapStyle::Satellite, true, None),
            "first stop"
        );
        assert_eq!(
            inherited(&p, 2, 3.),
            (MapStyle::Satellite, true, Some(2.0)),
            "leg starts after the 1 s hold"
        );
        assert_eq!(
            inherited(&p, 0, 6.),
            (MapStyle::Dark, true, Some(3.0)),
            "inherits Dark from the stop at 3 s"
        );
        assert_eq!(
            inherited(&p, 0, 2.),
            (MapStyle::Satellite, true, Some(1.)),
            "moving a stop earlier updates its inherited style and flight duration"
        );
    }

    #[test]
    fn fly_here_updates_or_adds_a_stop() {
        let mut p = Project {
            stops: vec![stop(2.0, 0.0, None)],
            ..Default::default()
        };
        let cam = Camera { zoom: 9.0, ..CAM };
        upsert_stop(&mut p, 2.02, cam);
        assert_eq!((p.stops.len(), p.stops[0].cam.zoom), (1, 9.0));
        upsert_stop(&mut p, 5.0, cam);
        assert_eq!(p.stops.len(), 2);
    }
}
