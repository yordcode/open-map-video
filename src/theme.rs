//! Editor chrome: zinc neutrals with Spectrum-style interaction states (accent selection,
//! 2 px focus ring, 3:1 field borders, 4.5:1 text). Colours, radii, spacing and Phosphor icons. Dark by default.
use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, Response, RichText, Shadow,
    Stroke, Theme, Ui, Visuals, style::WidgetVisuals,
};
use std::sync::Arc;

/// Phosphor icon codepoints (https://phosphoricons.com), only the ones the editor uses.
pub mod icon {
    pub const REDO: &str = "\u{E036}";
    pub const UNDO: &str = "\u{E038}";
    pub const UPDATE: &str = "\u{E094}"; // arrows-clockwise
    pub const VIDEO_CAMERA: &str = "\u{E4DA}";
    pub const CAMERA: &str = "\u{E10E}";
    pub const CARET_LEFT: &str = "\u{E138}";
    pub const CARET_RIGHT: &str = "\u{E13A}";
    pub const DIAMOND: &str = "\u{E1EC}"; // keyframe
    pub const TEXT_OUTDENT: &str = "\u{EA1C}";
    pub const TEXT_INDENT: &str = "\u{EA1E}";
    pub const CURSOR: &str = "\u{E1DC}";
    pub const LINE_SEGMENTS: &str = "\u{E6D4}";
    pub const PEN_NIB: &str = "\u{E3AC}";
    pub const PACKAGE: &str = "\u{E390}";
    pub const MAP_TRIFOLD: &str = "\u{E31A}";
    pub const CROSSHAIR: &str = "\u{E1D8}";
    pub const TRACK_GRIP: &str = "\u{EAE2}";
    pub const AIRPLANE: &str = "\u{E002}";
    pub const EYE: &str = "\u{E220}";
    pub const TEXT_FX: &str = "\u{E6A2}"; // sparkle
    pub const PERSON: &str = "\u{E3A8}";
    pub const SEARCH: &str = "\u{E30C}"; // magnifying-glass
    pub const EYE_OFF: &str = "\u{E224}";
    pub const LOCK: &str = "\u{E2FA}";
    pub const UNLOCK: &str = "\u{E306}";
    pub const ARROW_UP: &str = "\u{E08E}";
    pub const ARROW_DOWN: &str = "\u{E03E}";
    pub const COMPASS: &str = "\u{E1C8}";
    pub const CUBE: &str = "\u{E1DA}";
    pub const EXPORT: &str = "\u{EAF0}";
    pub const IMPORT: &str = "\u{E010}"; // tray-arrow-down
    pub const NEW: &str = "\u{E236}";
    pub const SAVE: &str = "\u{E248}";
    pub const SAVE_AS: &str = "\u{EAF4}";
    pub const OPEN: &str = "\u{E256}";
    pub const IMAGE: &str = "\u{E2CA}";
    pub const OVERLAY: &str = "\u{E2CC}"; // image-square
    pub const INFO: &str = "\u{E2CE}";
    pub const MAGNET: &str = "\u{E680}";
    pub const MUSIC: &str = "\u{E340}";
    pub const WAVEFORM: &str = "\u{E802}";
    pub const ZOOM_OUT: &str = "\u{E30E}";
    pub const ZOOM_IN: &str = "\u{E310}";
    pub const PIN: &str = "\u{E316}";
    pub const MINUS: &str = "\u{E32A}";
    pub const MOON: &str = "\u{E330}";
    pub const PAUSE: &str = "\u{E39E}";
    pub const PLAY: &str = "\u{E3D0}";
    pub const PLUS: &str = "\u{E3D4}";
    pub const PLUS_CIRCLE: &str = "\u{E3D6}";
    pub const SPLIT: &str = "\u{EAE0}";
    pub const X: &str = "\u{E4F6}";
    pub const SUN: &str = "\u{E472}";
    pub const TEXT: &str = "\u{E48A}";
    pub const TRASH: &str = "\u{E4A6}";
    pub const ARROW_UP_RIGHT: &str = "\u{E092}";
    pub const TEXTBOX: &str = "\u{EB0A}";
    pub const TEXT_AA: &str = "\u{E6EE}";
    pub const CHAT_TEARDROP_TEXT: &str = "\u{E178}";
    pub const CHART_LINE_UP: &str = "\u{E156}";
    pub const STOREFRONT: &str = "\u{E470}";
    pub const LEAF: &str = "\u{E2DA}";
    pub const CUBE_TRANSPARENT: &str = "\u{EC7C}";
    pub const PATH: &str = "\u{E39C}";
    pub const WAVE_SINE: &str = "\u{EA9A}";
    pub const PENCIL_SIMPLE_LINE: &str = "\u{EBC6}";
    pub const POLYGON: &str = "\u{E6D0}";
    pub const LINE_SEGMENT: &str = "\u{E6D2}";
    pub const LAYOUT: &str = "\u{E6D6}";
    pub const FILM_STRIP: &str = "\u{E792}";
    pub const CLOUD_RAIN: &str = "\u{E1B4}";
    pub const CLOUD_LIGHTNING: &str = "\u{E1B2}";
    pub const CLOUD: &str = "\u{E1AA}";
    pub const TORNADO: &str = "\u{E88C}";
    pub const FIRE: &str = "\u{E242}";
    pub const WAVES: &str = "\u{E6DE}";
    pub const CLOUD_MOON: &str = "\u{E53E}";
    pub const SNAPSHOT: &str = "\u{EA24}"; // file-image
    pub const STAR: &str = "\u{E46A}";
}

pub(crate) fn tool_icon_size(button_height: f32) -> f32 {
    button_height * (18.0 / 44.0)
}

/// Pop-up image outline: a bubble on a 20×18 grid with its tail at the lower left.
const POPUP_BUBBLE: [(f32, f32); 7] = [
    (-10., -9.),
    (10., -9.),
    (10., 5.),
    (-1., 5.),
    (-5., 9.),
    (-5., 5.),
    (-10., 5.),
];

/// A scribble on a 24×24 grid centred on 0: one stroke that loops back on itself.
pub(crate) fn scribble_points() -> Vec<(f32, f32)> {
    const KEYS: [(f32, f32); 13] = [
        (-10., 5.),
        (-3., -4.),
        (0., -7.),
        (1., -5.),
        (-4., 2.),
        (-4., 6.),
        (-1., 5.),
        (4., -1.),
        (6., -1.),
        (6., 1.),
        (3., 6.),
        (5., 7.),
        (9., 4.),
    ];
    // Catmull-Rom through the keys, 8 samples per span
    let at = |i: isize| KEYS[i.clamp(0, KEYS.len() as isize - 1) as usize];
    let mut out = Vec::new();
    for i in 0..KEYS.len() as isize - 1 {
        let (p0, p1, p2, p3) = (at(i - 1), at(i), at(i + 1), at(i + 2));
        for k in 0..8 {
            let t = k as f32 / 8.0;
            let f = |a: f32, b: f32, c: f32, d: f32| {
                0.5 * (2.0 * b
                    + (c - a) * t
                    + (2.0 * a - 5.0 * b + 4.0 * c - d) * t * t
                    + (3.0 * b - a - 3.0 * c + d) * t * t * t)
            };
            out.push((f(p0.0, p1.0, p2.0, p3.0), f(p0.1, p1.1, p2.1, p3.1)));
        }
    }
    out.push(KEYS[KEYS.len() - 1]);
    out
}

/// The freehand-line icon, `size` px across.
pub(crate) fn paint_scribble(p: &egui::Painter, center: egui::Pos2, size: f32, color: Color32) {
    let k = size / 24.0;
    let pts = scribble_points()
        .into_iter()
        .map(|(x, y)| center + egui::vec2(x, y) * k)
        .collect();
    p.add(egui::Shape::line(
        pts,
        egui::Stroke::new(1.6 * k.max(0.75), color),
    ));
}

/// A flyout row whose 16 px icon is drawn by `paint(painter, centre, colour)`.
pub(crate) fn painted_menu_item(
    ui: &mut Ui,
    label: &str,
    selected: bool,
    paint: impl FnOnce(&egui::Painter, egui::Pos2, Color32),
) -> Response {
    let id = egui::IdSalt::new(("painted-menu-icon", label));
    let button = egui::Button::selectable(
        selected,
        (egui::Atom::custom(id, egui::Vec2::splat(16.0)), label),
    )
    .atom_ui(ui);
    if let Some(rect) = button.rect(id) {
        let color = ui
            .style()
            .interact_selectable(&button.response, selected)
            .fg_stroke
            .color;
        paint(ui.painter(), rect.center(), color);
    }
    let r = button.response;
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, r.enabled(), selected, label));
    r
}

/// Paints an icon-font glyph scaled so its drawn shape fills `size` px, like the painted menu
/// icons beside it (a glyph's ink covers only part of its font box).
pub(crate) fn paint_glyph_fit(
    p: &egui::Painter,
    center: egui::Pos2,
    size: f32,
    glyph: &str,
    color: Color32,
) {
    let probe = 100.0;
    let font = |px: f32| egui::FontId::proportional(px);
    let ink = p.layout_no_wrap(glyph.to_owned(), font(probe), color).mesh_bounds;
    let extent = ink.width().max(ink.height()).max(1.0);
    let px = probe * size / extent;
    let galley = p.layout_no_wrap(glyph.to_owned(), font(px), color);
    // centre the ink, not the font box
    let at = center - galley.mesh_bounds.center().to_vec2();
    p.galley(at, galley, color);
}

pub(crate) fn paint_image_tool(
    p: &egui::Painter,
    center: egui::Pos2,
    scale: f32,
    popup: bool,
    color: Color32,
) {
    let c = |x, y| center + egui::vec2(x, y) * scale;
    let st = egui::Stroke::new(1.5 * scale, color);
    if popup {
        // A speech bubble holding a picture: mountains and a sun.
        p.add(egui::Shape::closed_line(
            POPUP_BUBBLE.map(|(x, y)| c(x, y)).into(),
            st,
        ));
        p.add(egui::Shape::line(
            vec![c(-7., 2.), c(-3., -3.), c(1., 1.), c(3., -1.), c(7., 2.)],
            st,
        ));
        p.circle_filled(c(4., -5.), 1.4 * scale, st.color);
    } else {
        // An image plane laid flat, with a second plane underneath for the map.
        let plane = |y: f32| {
            [(-11., 0.), (0., -6.), (11., 0.), (0., 6.)].map(|(x, offset)| c(x, y + offset))
        };
        p.add(egui::Shape::closed_line(plane(-3.).into(), st));
        p.add(egui::Shape::line(
            vec![c(-11., 3.), c(0., 9.), c(11., 3.)],
            st,
        ));
        p.add(egui::Shape::line(
            vec![c(-5., -3.), c(-1., -5.), c(3., -2.)],
            st,
        ));
    }
}

/// WCAG 2 contrast ratio between two opaque colours.
pub(crate) fn contrast(a: Color32, b: Color32) -> f32 {
    let lum = |c: Color32| {
        let ch = |v: u8| {
            let v = v as f32 / 255.0;
            if v <= 0.03928 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * ch(c.r()) + 0.7152 * ch(c.g()) + 0.0722 * ch(c.b())
    };
    let (x, y) = (lum(a), lum(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

/// Shared editor and export fonts, including the regional script and icon fallbacks.
pub fn fonts() -> FontDefinitions {
    let mut f = FontDefinitions::default();
    f.font_data.insert(
        "phosphor".into(),
        Arc::new(FontData::from_static(include_bytes!(
            "../assets/fonts/Phosphor.ttf"
        ))),
    );
    for (name, bytes) in [
        (
            "noto-thai",
            include_bytes!("../assets/fonts/NotoSansThai.ttf").as_slice(),
        ),
        (
            "noto-myanmar",
            include_bytes!("../assets/fonts/NotoSansMyanmar.ttf").as_slice(),
        ),
    ] {
        f.font_data
            .insert(name.into(), Arc::new(FontData::from_static(bytes)));
    }
    for fam in [FontFamily::Proportional, FontFamily::Monospace] {
        // right after the main font: egui's emoji-icon-font also uses the private-use range and would win otherwise
        let fonts = f.families.entry(fam).or_default();
        fonts.insert(1, "phosphor".into());
        fonts.extend(["noto-thai".into(), "noto-myanmar".into()]);
    }
    for (name, bytes) in [
        (
            "plex-mono",
            include_bytes!("../assets/fonts/IBMPlexMono-Regular.ttf").as_slice(),
        ),
        (
            "plex-thai",
            include_bytes!("../assets/fonts/IBMPlexSansThai-Regular.ttf").as_slice(),
        ),
        (
            "plex-thai-medium",
            include_bytes!("../assets/fonts/IBMPlexSansThai-Medium.ttf").as_slice(),
        ),
    ] {
        f.font_data
            .insert(name.into(), Arc::new(FontData::from_static(bytes)));
    }
    // Plex Thai ahead of Noto so Thai matches the Plex UI text; Myanmar stays on Noto
    let mono = f.families.get_mut(&FontFamily::Monospace).unwrap();
    mono.insert(0, "plex-mono".into());
    mono.insert(1, "plex-thai".into());
    for (name, bytes, thai) in [
        (
            "Plex UI",
            include_bytes!("../assets/fonts/IBMPlexSans-Regular.ttf").as_slice(),
            "plex-thai",
        ),
        (
            "Plex UI Medium",
            include_bytes!("../assets/fonts/IBMPlexSans-Medium.ttf").as_slice(),
            "plex-thai-medium",
        ),
    ] {
        f.font_data
            .insert(name.into(), Arc::new(FontData::from_static(bytes)));
        let mut family = vec![name.to_owned(), thai.to_owned()];
        family.extend(f.families[&FontFamily::Proportional].iter().cloned());
        f.families.insert(FontFamily::Name(name.into()), family);
    }
    f
}

/// Icon-only button; the label lives in the tooltip.
pub fn icon_button(ui: &mut Ui, icon: &str, tip: &str) -> Response {
    let button = ui.add(egui::Button::new(RichText::new(icon).size(17.0)));
    tool_label(button, tip.lines().next().unwrap_or(tip), tip)
}

/// Icon with a short visible label (top bar); the tooltip keeps the full name and shortcut.
pub fn labeled_button(ui: &mut Ui, icon: &str, label: &str, tip: &str) -> Response {
    let button = ui.add(egui::Button::new((RichText::new(icon).size(16.0), label)));
    tool_label(button, tip.lines().next().unwrap_or(tip), tip)
}

/// A slider with the same small knob and full-height number box as `labeled` sliders.
pub fn slider(ui: &mut Ui, slider: egui::Slider<'_>) -> Response {
    small_knobs(ui, |ui| ui.add(slider))
}

/// Visible on hover or keyboard focus, and always named for assistive technology.
pub(crate) fn tool_label(response: Response, name: &str, tip: &str) -> Response {
    response
        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, response.enabled(), name));
    tool_hint(response, tip)
}

pub(crate) fn tool_hint(response: Response, tip: &str) -> Response {
    // A focused trigger can otherwise cover the first item in its own menu.
    if response.clicked() || egui::Popup::menu(&response).is_open() {
        return response;
    }
    if response.has_focus() {
        response.show_tooltip_text(tip);
        response
    } else {
        response.on_hover_text(tip)
    }
}

/// Bordered pill holding related controls (shadcn toggle group). Buttons inside show no fill until hovered or selected.
fn group_in<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let v = ui.visuals();
    egui::Frame::new()
        .fill(v.extreme_bg_color)
        .stroke(v.widgets.noninteractive.bg_stroke)
        .corner_radius(RADIUS + 2)
        .inner_margin(3)
        .show(ui, |ui| {
            // buttons fill with weak_bg_fill; bg_fill stays so slider tracks remain visible.
            // The group's frame is the border, so its buttons go borderless.
            let w = &mut ui.visuals_mut().widgets.inactive;
            (w.weak_bg_fill, w.bg_stroke) = (Color32::TRANSPARENT, Stroke::NONE);
            ui.spacing_mut().item_spacing = egui::vec2(2.0, 2.0);
            add(ui)
        })
        .inner
}

pub fn group<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    group_in(ui, |ui| ui.horizontal(add).inner)
}

/// Like `group`, wrapping onto more rows when the options don't fit.
pub fn group_wrap<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    group_in(ui, |ui| ui.horizontal_wrapped(add).inner)
}

/// Segmented choice whose icon is a rectangle drawn in the exact `ratio` (width / height), then a label.
pub fn ratio_segment(ui: &mut Ui, on: bool, ratio: f32, label: &str, tip: &str) -> Response {
    let color = if on {
        ui.visuals().selection.stroke.color
    } else {
        ui.visuals().weak_text_color()
    };
    // room for the drawn icon, then the label; icon keeps its exact ratio
    // spaces leave room for the drawn icon (a 16 px box) before the label
    let r = ui
        .add(
            egui::Button::new(
                RichText::new(format!("          {label}"))
                    .strong()
                    .color(color),
            )
            .selected(on),
        )
        .on_hover_text(tip);
    let fit = 14.0;
    let long = fit * 1.44;
    let size = if ratio > 1.0 {
        egui::vec2(long, long / ratio)
    } else if ratio < 1.0 {
        egui::vec2(long * ratio, long)
    } else {
        egui::vec2(fit * 0.864, fit * 0.864)
    };
    let c = egui::pos2(r.rect.left() + 10.0 + 8.0, r.rect.center().y);
    ui.painter().rect_stroke(
        egui::Rect::from_center_size(c, size),
        2.0,
        Stroke::new(1.5, color),
        egui::StrokeKind::Middle,
    );
    r
}

/// Text-only segmented choice.
pub fn choice(ui: &mut Ui, on: bool, label: &str) -> Response {
    let color = if on {
        ui.visuals().selection.stroke.color
    } else {
        ui.visuals().weak_text_color()
    };
    ui.add(egui::Button::new(RichText::new(label).color(color)).selected(on))
}

/// Width of the label column in side-labelled property rows.
pub const LABEL_WIDTH: f32 = 108.0;
/// Slider fill: at least 3:1 against the panel, and at least 4.5:1 under foreground text.
// selected text sits on this fill, so it stays dark enough for 4.5:1 text; that caps it near 2.7:1 against the dark track
const SLIDER_FILL_DARK: Color32 = hex(0x6a6a66);
const SLIDER_FILL_LIGHT: Color32 = hex(0x8a8a85);

/// Grey for animation preview icons: at least 3:1 on the tile in each theme.
pub fn anim_grey(dark: bool) -> Color32 {
    Color32::from_gray(if dark { 150 } else { 118 })
}

/// The app's selection blue, used in card demos to show the effect itself. A selected card is
/// already filled with selection colour, so its demo uses the theme's accent there instead
/// (white on the dark theme's blue, near black on the light theme's pale blue).
pub fn demo_blue(dark: bool, on_selected: bool) -> Color32 {
    if on_selected {
        if dark { DARK.accent } else { LIGHT.accent }
    } else if dark {
        hex(0x3b86e0)
    } else {
        hex(0x1b68c6)
    }
}

/// 2 px keyboard focus outline for custom-drawn controls, matching egui's own focus ring.
pub fn focus_ring(ui: &Ui, rect: egui::Rect, response: &Response) {
    if response.has_focus() {
        let stroke = ui.visuals().widgets.active.bg_stroke;
        ui.painter()
            .rect_stroke(rect.expand(1.0), RADIUS, stroke, egui::StrokeKind::Outside);
    }
}

/// Spectrum panel section: a hairline divider, then a medium-weight title, with more space above than below.
pub fn section(ui: &mut Ui, title: &str) {
    ui.add_space(10.0);
    let y = ui.cursor().top();
    let x = ui.max_rect().x_range();
    ui.painter()
        .hline(x, y, ui.visuals().widgets.noninteractive.bg_stroke);
    ui.add_space(8.0);
    heading(ui, title);
}

/// Medium-weight group title, as used by `section`, for the first group of a panel or menu.
pub fn heading(ui: &mut Ui, title: &str) {
    ui.label(
        RichText::new(title)
            .font(egui::FontId::new(
                13.0,
                FontFamily::Name("Plex UI Medium".into()),
            ))
            .color(ui.visuals().strong_text_color()),
    );
}

/// Spectrum side-label row: a fixed label column, then the control filling the rest of the row.
/// The label names the control for assistive technology.
pub fn labeled(
    ui: &mut Ui,
    label: impl Into<egui::WidgetText>,
    add: impl FnOnce(&mut Ui) -> Response,
) -> Response {
    row(ui, |ui| label_column(ui, label), add)
}

/// `labeled` with a checkbox in the label column that switches the control on and off.
pub fn toggled(
    ui: &mut Ui,
    on: &mut bool,
    label: &str,
    add: impl FnOnce(&mut Ui) -> Response,
) -> Response {
    let enabled = *on;
    row(
        ui,
        |ui| {
            column(ui, |ui| ui.checkbox(on, label))
        },
        |ui| ui.add_enabled_ui(enabled, add).inner,
    )
}

/// Smallest width of every number box (the Font size box): one width for every value in the app.
pub const VALUE_WIDTH: f32 = 64.0;
/// Height of every number box, slider row and field.
pub const FIELD_HEIGHT: f32 = 28.0;

/// The shared number box: fixed width and height with roomy side padding. egui sizes `DragValue`s
/// (alone or after a slider) from these; `apply` sets them app-wide.
pub fn number_box_style(ui: &mut Ui) {
    let s = ui.spacing_mut();
    s.interact_size = egui::vec2(VALUE_WIDTH, FIELD_HEIGHT);
    s.button_padding.x = 8.0;
}

/// Runs `add`, then halves any slider knob it painted. egui sizes the knob from the slider's
/// height, and the slider must stay `FIELD_HEIGHT` tall so track, knob and number box centre on
/// one line; shrinking the painted knob keeps it small without shrinking the box.
fn small_knobs(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> Response) -> Response {
    let layer = ui.layer_id();
    let start = ui.ctx().graphics_mut(|g| g.entry(layer).next_idx());
    let response = add(ui);
    let full = ui
        .text_style_height(&egui::TextStyle::Body)
        .max(ui.spacing().interact_size.y)
        / 2.5;
    let area = response.rect;
    ui.ctx().graphics_mut(|g| {
        let list = g.entry(layer);
        for i in start.0..list.next_idx().0 {
            list.mutate_shape(egui::layers::ShapeIdx(i), |c| {
                // knob radius is `full` plus the hover/press expansion
                if let egui::Shape::Circle(k) = &mut c.shape
                    && (full - 2.0..=full + 3.0).contains(&k.radius)
                    && area.contains(k.center)
                {
                    k.radius -= full / 2.0;
                }
            });
        }
    });
    response
}

/// Label column of a property row: the first two of six grid columns across `width`, so slider
/// tracks start on a grid line.
pub fn label_width(width: f32, gap: f32) -> f32 {
    let col = (width - 5.0 * gap) / 6.0;
    (2.0 * col + gap).max(LABEL_WIDTH)
}

const VALUE_COLUMN: &str = "value-column";

/// Width of the shared number column: the widest number box last frame, at least `VALUE_WIDTH`.
fn value_column(ui: &Ui) -> f32 {
    let (_, now, last) = ui
        .data(|d| d.get_temp::<(u64, f32, f32)>(egui::Id::unique(VALUE_COLUMN)))
        .unwrap_or((0, VALUE_WIDTH, VALUE_WIDTH));
    let pass = ui.ctx().cumulative_pass_nr();
    let seen_now = ui
        .data(|d| d.get_temp::<(u64, f32, f32)>(egui::Id::unique(VALUE_COLUMN)))
        .is_some_and(|(seen, ..)| seen == pass);
    // within the frame `last` is the settled width; a fresh frame's `now` becomes next `last`
    if seen_now { last } else { now }.max(VALUE_WIDTH)
}

/// A property row: the label column, then the control. Sliders get a fixed-width track, so every
/// track starts and ends at the same x and every number box starts at the same x.
fn row(
    ui: &mut Ui,
    label: impl FnOnce(&mut Ui) -> Response,
    add: impl FnOnce(&mut Ui) -> Response,
) -> Response {
    ui.horizontal(|ui| {
        // full field height before anything is placed, so label, track and box centre on one line
        ui.set_min_height(FIELD_HEIGHT);
        // egui fills slider tracks with the selection colour; the selection tint is too faint for that
        // (about 1.2:1 in light), so rows use a stronger fill that still keeps selected text readable
        let v = ui.visuals_mut();
        v.selection.bg_fill = if v.dark_mode {
            SLIDER_FILL_DARK
        } else {
            SLIDER_FILL_LIGHT
        };
        let name = label(ui);
        // One number column for every row: as wide as the widest box last frame (at least
        // VALUE_WIDTH), so boxes share a start and a wide value never widens the panel each frame.
        let key = egui::Id::unique(VALUE_COLUMN);
        let pass = ui.ctx().cumulative_pass_nr();
        let (seen, mut now, mut last) =
            ui.data(|d| d.get_temp::<(u64, f32, f32)>(key)).unwrap_or((pass, VALUE_WIDTH, VALUE_WIDTH));
        if seen != pass {
            (now, last) = (VALUE_WIDTH, now);
        }
        let column = last.max(VALUE_WIDTH);
        let gap = ui.spacing().item_spacing.x;
        let track = (ui.available_width() - column - gap).max(48.0);
        ui.spacing_mut().slider_width = track;
        number_box_style(ui);
        ui.spacing_mut().interact_size.x = column;
        let response = small_knobs(ui, add);
        // a slider's response spans track, gap and number box
        let used = response.rect.width() - track - gap;
        if used > 0.0 {
            now = now.max(used);
        }
        ui.data_mut(|d| d.insert_temp(key, (pass, now, last)));
        response.labelled_by(name.id)
    })
    .inner
}

/// Two labelled number boxes on one row (Start and End), each filling half the row at the
/// standard field height. Returns both responses.
pub fn pair(
    ui: &mut Ui,
    (a_label, a): (&str, egui::DragValue<'_>),
    (b_label, b): (&str, egui::DragValue<'_>),
) -> (Response, Response) {
    ui.horizontal(|ui| {
        ui.set_min_height(FIELD_HEIGHT);
        number_box_style(ui);
        let width = value_column(ui);
        let size = [width, FIELD_HEIGHT];
        // Start sits in the label column, so its box starts where slider tracks do
        let la = label_column(ui, a_label);
        let ra = ui.add_sized(size, a).labelled_by(la.id);
        // End sits in the shared number column, under every other box
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let rb = ui.add_sized(size, b);
            let lb = ui.label(b_label);
            (ra, rb.labelled_by(lb.id))
        })
        .inner
    })
    .inner
}

/// Previous-key / key / next-key buttons for a keyframed property. The key button shows selected when a key sits at the playhead.
/// Returns which was clicked: -1 previous, 0 key, 1 next.
pub fn key_nav(
    ui: &mut Ui,
    has_previous: bool,
    on_key: bool,
    can_key: bool,
    has_next: bool,
) -> Option<i8> {
    let mut hit = None;
    let small = |icon: &str| egui::Button::new(RichText::new(icon).size(14.0));
    let response = ui.add_enabled(has_previous, small(icon::CARET_LEFT));
    if tool_label(response, "Previous key", "Previous key")
        .clicked()
    {
        hit = Some(-1);
    }
    let tip = if on_key {
        "Remove the key at the playhead"
    } else {
        "Add a key at the playhead"
    };
    let response = ui.add_enabled(can_key, small(icon::DIAMOND).selected(on_key));
    if tool_label(response, tip, tip)
        .clicked()
    {
        hit = Some(0);
    }
    let response = ui.add_enabled(has_next, small(icon::CARET_RIGHT));
    if tool_label(response, "Next key", "Next key")
        .clicked()
    {
        hit = Some(1);
    }
    hit
}

/// The fixed-width label at the start of a property row; truncates with the full text on hover.
pub fn label_column(ui: &mut Ui, label: impl Into<egui::WidgetText>) -> Response {
    column(ui, |ui| ui.add(egui::Label::new(label).truncate()))
}

fn column(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> Response) -> Response {
    let height = ui.spacing().interact_size.y;
    let width = label_width(ui.available_width(), ui.spacing().item_spacing.x);
    ui.allocate_ui_with_layout(
        egui::vec2(width, height),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.set_width(width);
            add(ui)
        },
    )
    .inner
}

/// egui outlines colour buttons in the button fill, so white or pale colours vanish on a light panel.
/// These add the 3:1 field border around the swatch.
pub fn colour_button_srgb(ui: &mut Ui, rgb: &mut [u8; 3]) -> Response {
    let mut c = [rgb[0], rgb[1], rgb[2], 255];
    let response = crate::color_picker::button(ui, &mut c, false);
    rgb.copy_from_slice(&c[..3]);
    outline(ui, &response);
    response
}

pub fn colour_button_srgba_unmultiplied(ui: &mut Ui, rgba: &mut [u8; 4]) -> Response {
    let response = crate::color_picker::button(ui, rgba, true);
    outline(ui, &response);
    response
}

fn outline(ui: &Ui, response: &Response) {
    let v = ui.visuals();
    ui.painter().rect_stroke(
        response.rect,
        egui::CornerRadius::same(crate::color_picker::SWATCH_RADIUS as u8),
        v.widgets.inactive.bg_stroke,
        egui::StrokeKind::Inside,
    );
}

/// Spectrum option picker: a segmented control for up to three short options, a dropdown otherwise.
/// An empty `label` leaves out the label column. Returns true when the value changed.
pub fn pick<T: PartialEq + Copy>(
    ui: &mut Ui,
    label: &str,
    value: &mut T,
    options: &[(T, &str)],
) -> bool {
    let before = *value;
    let chars: usize = options.iter().map(|(_, n)| n.chars().count()).sum();
    if options.len() <= 3 && chars <= 36 {
        ui.horizontal(|ui| {
            if !label.is_empty() {
                label_column(ui, label);
            }
            group(ui, |ui| {
                for (option, name) in options {
                    if choice(ui, *value == *option, name).clicked() {
                        *value = *option;
                    }
                }
            });
        });
    } else if label.is_empty() {
        dropdown(ui, label, value, options);
    } else {
        labeled(ui, label, |ui| dropdown(ui, label, value, options));
    }
    *value != before
}

/// Full-width dropdown listing `options`; the selected one shows as its text.
/// A dropdown's options; long lists get a search box at the top that filters as you type.
pub fn searchable_options<T: PartialEq + Copy>(
    ui: &mut Ui,
    label: &str,
    value: &mut T,
    options: &[(T, &str)],
) {
    if options.len() <= SEARCH_FROM {
        for (option, name) in options {
            ui.selectable_value(value, *option, *name);
        }
        return;
    }
    let id = ui.make_persistent_id(("dropdown-search", label));
    let mut query = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_default();
    let search = ui.add(
        egui::TextEdit::singleline(&mut query)
            .hint_text(format!("{} Search", icon::SEARCH))
            .desired_width(f32::INFINITY),
    );
    let name = if label.is_empty() { "Search".to_owned() } else { format!("Search {label}") };
    search.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, &name));
    // focus the search once when the list opens, so Tab can still leave it
    let shown = ui.make_persistent_id(("dropdown-shown", label));
    let frame = ui.ctx().cumulative_frame_nr();
    let last = ui.data(|d| d.get_temp::<u64>(shown));
    if last.is_none_or(|last| last + 1 < frame) {
        search.request_focus();
    }
    ui.data_mut(|d| d.insert_temp(shown, frame));
    let needle = query.trim().to_lowercase();
    egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
        let mut found = false;
        for (option, name) in options {
            if needle.is_empty() || name.to_lowercase().contains(&needle) {
                found = true;
                ui.selectable_value(value, *option, *name);
            }
        }
        if !found {
            ui.label("No matches");
            if ui.button("Clear search").clicked() {
                query.clear();
                search.request_focus();
            }
        }
    });
    ui.data_mut(|d| d.insert_temp(id, query));
}

/// Lists longer than this get a search box.
const SEARCH_FROM: usize = 10;

pub fn dropdown<T: PartialEq + Copy>(
    ui: &mut Ui,
    label: &str,
    value: &mut T,
    options: &[(T, &str)],
) -> Response {
    let shown = options
        .iter()
        .find(|(o, _)| *o == *value)
        .map_or("", |(_, n)| *n);
    let salt = (label, options.len(), options.first().map(|(_, n)| *n));
    let width = ui.available_width();
    let response = egui::ComboBox::from_id_salt(salt)
        .selected_text(shown)
        .width(width)
        // show long lists whole where the screen allows rather than in a short scroller
        .height(480.0)
        .show_ui(ui, |ui| searchable_options(ui, label, value, options))
        .response;
    // unlabelled lists (long chip rows) at least announce their current choice
    let name = if label.is_empty() { shown } else { label };
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, name));
    response
}

/// Icon-only toggle, drawn selected when `on`.
/// Flyout row: icon and name, announced by name only.
pub fn menu_item(ui: &mut Ui, icon: &str, label: &str, selected: bool) -> Response {
    // one icon size for every flyout item
    let r = ui.add(egui::Button::selectable(
        selected,
        (RichText::new(icon).size(16.0), label),
    ));
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, r.enabled(), selected, label));
    r
}

pub fn icon_toggle(ui: &mut Ui, on: bool, icon: &str, tip: &str) -> Response {
    let button = ui.add(egui::Button::new(RichText::new(icon).size(17.0)).selected(on));
    let name = tip.lines().next().unwrap_or(tip);
    tool_label(button, &format!("{name}{}", if on { ", on" } else { ", off" }), tip)
}

const fn hex(c: u32) -> Color32 {
    Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

/// Tokens: background, foreground, secondary (button fill), hover fill, border, muted text,
/// selection tint, and the accent used for selected content, the caret, links and the focus ring.
struct Tokens {
    bg: Color32,
    fg: Color32,
    secondary: Color32,
    hover: Color32,
    border: Color32,
    muted_fg: Color32,
    selected: Color32,
    accent: Color32,
    /// text field border, at least 3:1 against its fill (WCAG 1.4.11)
    input_border: Color32,
    /// text field fill
    input: Color32,
    /// warning and error text, at least 4.5:1 on the panel
    warn: Color32,
    error: Color32,
}

/// Backdrop for previews of video content (charts), dark in both themes because the content is
/// drawn for a video frame: the dark theme's background, not a colour of its own.
pub(crate) const STAGE: egui::Color32 = DARK.bg;

const DARK: Tokens = Tokens {
    bg: hex(0x1c1c1b),
    fg: hex(0xececea),
    secondary: hex(0x2a2a28),
    hover: hex(0x3a3a37),
    border: hex(0x2e2e2c),
    muted_fg: hex(0xa8a8a3),
    selected: hex(0x1b68c6),
    accent: hex(0xececea),
    input_border: hex(0x74746f),
    input: hex(0x232322),
    warn: hex(0xf59e0b),
    error: hex(0xef4444),
};

const LIGHT: Tokens = Tokens {
    bg: hex(0xf7f7f5),
    fg: hex(0x1f1f1e),
    secondary: hex(0xececea),
    hover: hex(0xe3e3df),
    border: hex(0xe0e0dc),
    muted_fg: hex(0x5f5f5b),
    selected: hex(0x9cc3f5),
    accent: hex(0x1f1f1e),
    input_border: hex(0x8a8a85),
    input: hex(0xfdfdfc),
    warn: hex(0xb45309),
    error: hex(0xb91c1c),
};

const RADIUS: u8 = 6; // rounded-md

fn visuals(base: Visuals, t: &Tokens) -> Visuals {
    let r = CornerRadius::same(RADIUS);
    let w = |fill: Color32, border: Stroke, fg: Color32| WidgetVisuals {
        bg_fill: fill,
        weak_bg_fill: fill,
        bg_stroke: border,
        corner_radius: r,
        fg_stroke: Stroke::new(1.0, fg),
        expansion: 0.0,
    };
    let border = Stroke::new(1.0, t.border);
    let shadow = Shadow {
        offset: [0, 4],
        blur: 12,
        spread: 0,
        color: Color32::from_black_alpha(if base.dark_mode { 96 } else { 24 }),
    };
    let mut v = Visuals {
        panel_fill: t.bg,
        window_fill: t.bg,
        window_stroke: border,
        window_corner_radius: CornerRadius::same(RADIUS + 2),
        menu_corner_radius: r,
        window_shadow: shadow,
        popup_shadow: shadow,
        extreme_bg_color: t.bg,
        text_edit_bg_color: Some(t.input),
        faint_bg_color: t.secondary,
        code_bg_color: t.secondary,
        weak_text_color: Some(t.muted_fg),
        hyperlink_color: t.accent,
        warn_fg_color: t.warn,
        error_fg_color: t.error,
        ..base
    };
    v.widgets.noninteractive = w(t.bg, border, t.fg);
    // a border on the resting style: text fields and number boxes need one to be seen (buttons in groups drop it)
    v.widgets.inactive = w(t.secondary, Stroke::new(1.0, t.input_border), t.fg);
    v.widgets.hovered = w(t.hover, Stroke::new(1.0, t.muted_fg), t.fg);
    // egui draws keyboard focus with the active style, so this is also the 2 px focus ring
    v.widgets.active = w(t.hover, Stroke::new(2.0, t.accent), t.fg);
    v.widgets.open = w(t.hover, border, t.fg);
    // selected buttons take this fill, and the stroke colours their label and icon
    v.selection.bg_fill = t.selected;
    v.selection.stroke = Stroke::new(1.0, t.accent);
    v.text_cursor.stroke.color = t.accent;
    // Spectrum sliders fill the track up to the handle
    v.slider_trailing_fill = true;
    v.handle_shape = egui::style::HandleShape::Circle;
    v
}

/// Sets both themes and starts in dark; the top bar can switch.
pub fn apply(ctx: &egui::Context) {
    // Windows owns both caption colors. Forcing dark decorations can leave
    // white controls on a light active title bar when accent colors are on.
    #[cfg(windows)]
    ctx.options_mut(|options| options.sync_window_theme = false);
    ctx.set_theme(egui::ThemePreference::Dark);
    ctx.set_visuals_of(Theme::Dark, visuals(Visuals::dark(), &DARK));
    ctx.set_visuals_of(Theme::Light, visuals(Visuals::light(), &LIGHT));
    ctx.all_styles_mut(|s| {
        // thin slider line, half egui's 8 px
        s.spacing.slider_rail_height = 4.0;
        for (style, font) in &mut s.text_styles {
            // smallest legible UI text: egui's 9 px default is below Spectrum's detail size
            if *style == egui::TextStyle::Small {
                font.size = font.size.max(11.0);
            }
            if font.family == FontFamily::Proportional {
                font.family = FontFamily::Name(if *style == egui::TextStyle::Heading {
                    "Plex UI Medium".into()
                } else {
                    "Plex UI".into()
                });
            }
        }
        s.spacing.button_padding = egui::vec2(10.0, 5.0);
        s.spacing.item_spacing = egui::vec2(8.0, 6.0);
        // every number box, field and slider row shares the Font size box's size
        s.spacing.interact_size = egui::vec2(VALUE_WIDTH, FIELD_HEIGHT);
    });
}

/// Shared frame for every popup: window fill and border, 20 px padding, 8 px corners.
/// Pop-up header, the Export layout: title on the left, a bordered close button on the right
/// (when `closable`). Returns whether close was pressed.
pub fn popup_header(ui: &mut Ui, title: &str, closable: bool) -> bool {
    let closed = ui
        .horizontal(|ui| {
            ui.label(RichText::new(title).size(15.0).strong());
            closable
                && ui
                    .with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        icon_button(ui, icon::X, "Close").clicked()
                    })
                    .inner
        })
        .inner;
    ui.add_space(8.0);
    closed
}

/// Keep the dialog actions reachable even with long file paths and encoder logs.
pub(crate) fn dialog_message(ui: &mut Ui, message: &str) {
    egui::ScrollArea::vertical()
        .max_height((ui.ctx().content_rect().height() * 0.25).min(150.))
        .show(ui, |ui| { ui.add(egui::Label::new(message).wrap()); });
}

fn editing_text(ctx: &egui::Context) -> bool {
    ctx.memory(|m| m.focused())
        .is_some_and(|id| egui::TextEdit::load_state(ctx, id).is_some())
}

fn focus_note() -> egui::Id {
    egui::Id::unique("focused-last-frame")
}

/// Call once at the end of every frame: Esc has already cleared egui's focus when the next frame
/// reads it, so "is the user typing" must look at the frame before.
pub fn note_focus(ctx: &egui::Context) {
    let focused = editing_text(ctx);
    ctx.data_mut(|d| d.insert_temp(focus_note(), focused));
}

/// Whether a field has (or, for this frame's Esc, just had) keyboard focus.
pub fn typing(ctx: &egui::Context) -> bool {
    editing_text(ctx) || ctx.data(|d| d.get_temp(focus_note()).unwrap_or(false))
}

/// The pop-up template: a modal dialog card `width` wide with `popup_header`, closed by its X,
/// a click outside, or Esc (unless a field is being typed in). Being modal, it holds keyboard
/// focus and blocks the editor behind it until closed. `_centre` is kept for callers; modals centre
/// on the window.
pub fn popup<R>(
    ctx: &egui::Context,
    title: &str,
    _centre: egui::Pos2,
    width: f32,
    open: &mut bool,
    add: impl FnOnce(&mut Ui) -> R,
) -> Option<R> {
    if !*open {
        return None;
    }
    let width = width.min((ctx.content_rect().width() - 56.).max(180.));
    let typing = typing(ctx);
    let modal = egui::Modal::new(egui::Id::unique(("popup", title)))
        .frame(dialog_frame(ctx))
        .show(ctx, |ui| {
            ui.set_width(width);
            // Override egui's default 400-point area, including after a window resize.
            ui.set_max_height((ctx.content_rect().height() - 80.).max(1.));
            if popup_header(ui, title, true) {
                *open = false;
            }
            // the header stays put; long bodies scroll inside the dialog
            let max = ui.available_height();
            egui::ScrollArea::vertical()
                .max_height(max.max(1.0))
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.set_width(width);
                    let body = add(ui);
                    // Tab can reach clipped controls. Keep the fixed header out of the scroll target.
                    if let Some(response) = ctx.memory(|m| m.focused()).and_then(|id| ctx.read_response(id))
                        && response.layer_id == ui.layer_id()
                        && response.gained_focus()
                        && ui.min_rect().contains(response.rect.center())
                        && !ui.clip_rect().contains_rect(response.rect)
                    {
                        response.scroll_to_me(Some(egui::Align::Center));
                    }
                    body
                })
                .inner
        });
    if modal.should_close() && !typing {
        *open = false;
    }
    Some(modal.inner)
}

pub fn dialog_frame(ctx: &egui::Context) -> egui::Frame {
    egui::Frame::window(&ctx.global_style())
        .inner_margin(egui::Margin::same(20))
        .corner_radius(RADIUS)
}

/// Headless tests inspect the UI output without uploading textures to a renderer.
#[cfg(test)]
pub(crate) fn test_frame(
    ctx: &egui::Context,
    input: egui::RawInput,
    draw: impl FnMut(&mut egui::Ui),
) -> egui::FullOutput {
    let mut output = ctx.run_ui(input, draw);
    output.textures_delta.clear();
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scribble_icon_is_one_looping_stroke_inside_its_box() {
        let pts = scribble_points();
        assert!(pts.len() > 40);
        assert!(pts.iter().all(|p| p.0.abs() <= 12.0 && p.1.abs() <= 12.0));
        // count changes of horizontal direction: a scribble doubles back
        let turns = pts
            .windows(3)
            .filter(|w| (w[1].0 - w[0].0) * (w[2].0 - w[1].0) < 0.0)
            .count();
        assert!(turns >= 2, "{turns}");
    }

    #[test]
    fn popup_icon_is_a_speech_bubble_with_its_tail_at_the_lower_left() {
        let lowest = POPUP_BUBBLE
            .iter()
            .copied()
            .fold((0.0f32, f32::MIN), |a, p| if p.1 > a.1 { p } else { a });
        assert!(lowest.0 < 0.0 && lowest.1 > 5.0, "tail tip {lowest:?}");
    }

    #[test]
    fn both_themes_get_shadcn_tokens() {
        let ctx = egui::Context::default();
        apply(&ctx);
        #[cfg(windows)]
        assert!(!ctx.options(|options| options.sync_window_theme));
        assert_eq!(ctx.style_of(Theme::Dark).visuals.panel_fill, DARK.bg);
        assert_eq!(ctx.style_of(Theme::Light).visuals.panel_fill, LIGHT.bg);
        assert_eq!(
            ctx.style_of(Theme::Light)
                .visuals
                .widgets
                .inactive
                .corner_radius,
            CornerRadius::same(RADIUS)
        );
    }

    #[test]
    fn menu_item_names_the_row_without_the_glyph() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            menu_item(ui, icon::CUBE, "Model library", false);
        });
        out.textures_delta.clear();
        let tree = out.platform_output.accesskit_update.unwrap();
        let named: Vec<_> = tree
            .nodes
            .iter()
            .filter(|(_, n)| n.role() == egui::accesskit::Role::Button)
            .map(|(_, n)| n.label().unwrap_or_default().to_owned())
            .collect();
        assert_eq!(named, ["Model library"]);
    }

    #[test]
    fn plex_leads_ui_mono_and_thai_fallbacks() {
        let f = fonts();
        for (name, thai) in [
            ("Plex UI", "plex-thai"),
            ("Plex UI Medium", "plex-thai-medium"),
        ] {
            assert_eq!(
                f.families[&FontFamily::Name(name.into())][..2],
                [name, thai]
            );
        }
        assert_eq!(
            f.families[&FontFamily::Monospace][..2],
            ["plex-mono", "plex-thai"]
        );
    }

    use super::contrast;

    #[test]
    fn tokens_meet_spectrum_contrast_floors() {
        let ctx = egui::Context::default();
        apply(&ctx);
        for (theme, t) in [(Theme::Dark, &DARK), (Theme::Light, &LIGHT)] {
            let v = &ctx.style_of(theme).visuals;
            assert!(contrast(t.fg, t.bg) >= 4.5, "{theme:?} text");
            assert!(contrast(t.muted_fg, t.bg) >= 4.5, "{theme:?} muted text");
            assert!(contrast(t.warn, t.bg) >= 4.5, "{theme:?} warning text");
            assert!(contrast(t.error, t.bg) >= 4.5, "{theme:?} error text");
            // selected rows and segments keep readable text and accent content
            assert!(
                contrast(t.accent, t.selected) >= 4.5,
                "{theme:?} selected content"
            );
            // fields and the focus ring stay visible as non-text UI
            assert!(
                contrast(t.input_border, t.input) >= 3.0,
                "{theme:?} field border"
            );
            assert!(contrast(t.accent, t.bg) >= 3.0, "{theme:?} focus ring");
            assert!(
                contrast(t.accent, t.hover) >= 3.0,
                "{theme:?} focus on hover fill"
            );
            assert_eq!(v.widgets.active.bg_stroke, Stroke::new(2.0, t.accent));
            assert_eq!(v.selection.stroke.color, t.accent);
            assert_eq!(v.text_cursor.stroke.color, t.accent);
            assert!(ctx.style_of(theme).text_styles[&egui::TextStyle::Small].size >= 11.0);
        }
        for (fill, t) in [(SLIDER_FILL_DARK, &DARK), (SLIDER_FILL_LIGHT, &LIGHT)] {
            assert!(contrast(fill, t.bg) >= 3.0, "slider fill against panel");
            assert!(contrast(t.fg, fill) >= 4.5, "selected text on slider fill");
        }
    }

    #[test]
    fn slider_handles_are_circles() {
        let v = visuals(Visuals::light(), &LIGHT);
        assert!(matches!(v.handle_shape, egui::style::HandleShape::Circle));
    }

    #[test]
    fn controls_meet_non_text_contrast_in_both_themes() {
        for (dark, t) in [(true, &DARK), (false, &LIGHT)] {
            let grey = anim_grey(dark);
            assert!(
                contrast(grey, t.secondary) >= 3.0,
                "animation icon, dark={dark}: {}",
                contrast(grey, t.secondary)
            );
            // selected segments and tiles are marked by the accent outline
            assert!(contrast(t.accent, t.secondary) >= 3.0);
            // a selected card's demo stays visible on the selection fill
            assert!(contrast(demo_blue(dark, true), t.selected) >= 3.0, "selected demo, dark={dark}");
        }
    }

    #[test]
    fn start_and_end_share_a_row_at_field_height() {
        let ctx = egui::Context::default();
        apply(&ctx);
        let (mut a, mut b) = (1.9_f32, 6.9_f32);
        let mut v = 0.5_f32;
        let mut rects = None;
        for _ in 0..3 {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                ui.set_width(300.);
                let slider = labeled(ui, "Size", |ui| ui.add(egui::Slider::new(&mut v, 0.0..=1.0)));
                let (ra, rb) = pair(
                    ui,
                    ("Start", egui::DragValue::new(&mut a)),
                    ("End", egui::DragValue::new(&mut b)),
                );
                rects = Some((ra.rect, rb.rect, slider.rect));
            });
            out.textures_delta.clear();
        }
        let (ra, rb, slider) = rects.unwrap();
        assert_eq!(ra.top(), rb.top(), "one row");
        for r in [ra, rb] {
            assert_eq!(r.height(), FIELD_HEIGHT, "standard box: {r:?}");
            assert!(r.width() >= VALUE_WIDTH && r.width() == ra.width(), "standard box: {r:?}");
        }
        assert_eq!(ra.left(), slider.left(), "Start box starts where slider tracks do");
        assert_eq!(rb.right(), slider.right(), "End box sits in the number column");
    }

    #[test]
    fn slider_line_and_knob_are_half_the_default_size() {
        let ctx = egui::Context::default();
        apply(&ctx);
        let mut value = 5.0_f32;
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            labeled(ui, "Size", |ui| {
                ui.add(egui::Slider::new(&mut value, 0.0..=10.0))
            });
        });
        out.textures_delta.clear();
        let (mut knob, mut rail) = (None, None);
        for c in &out.shapes {
            match &c.shape {
                egui::Shape::Circle(circle) => knob = Some(circle.radius),
                egui::Shape::Rect(r)
                    if rail.is_none() && r.rect.width() > 40.0 && r.rect.height() < 10.0 =>
                {
                    rail = Some(r.rect.height())
                }
                _ => {}
            }
        }
        let row = ctx.global_style().spacing.interact_size.y.max(16.0);
        let (knob, rail) = (knob.unwrap(), rail.unwrap());
        assert!((rail - 4.0).abs() < 0.01, "rail {rail}");
        assert!(
            // about half egui's knob for the 28 px row (text height / 2.5)
            knob <= row / 2.5 * 0.6 && knob > 2.0,
            "knob {knob}, row {row}"
        );
    }

    #[test]
    fn every_slider_has_the_same_knob_as_a_labelled_one() {
        let ctx = egui::Context::default();
        apply(&ctx);
        let (mut a, mut b) = (5.0_f32, 5.0_f32);
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            labeled(ui, "Labelled", |ui| {
                ui.add(egui::Slider::new(&mut a, 0.0..=10.0))
            });
            slider(ui, egui::Slider::new(&mut b, 0.0..=10.0));
        });
        out.textures_delta.clear();
        let knobs: Vec<f32> = out
            .shapes
            .iter()
            .filter_map(|c| match &c.shape {
                egui::Shape::Circle(circle) => Some(circle.radius),
                _ => None,
            })
            .collect();
        assert_eq!(knobs.len(), 2, "{knobs:?}");
        assert!((knobs[0] - knobs[1]).abs() < 0.01, "{knobs:?}");
    }

    #[test]
    fn glyph_icons_fill_the_same_box_as_painted_icons() {
        let ctx = egui::Context::default();
        apply(&ctx);
        for glyph in [icon::POLYGON, icon::IMAGE] {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                paint_glyph_fit(ui.painter(), egui::pos2(50., 50.), 16.0, glyph, Color32::WHITE);
            });
            out.textures_delta.clear();
            let ink = out.shapes.iter().fold(egui::Rect::NOTHING, |r, s| r.union(s.shape.visual_bounding_rect()));
            let extent = ink.width().max(ink.height());
            assert!((extent - 16.0).abs() < 1.0, "{glyph:?} fills {extent}");
            assert!(ink.center().distance(egui::pos2(50., 50.)) < 1.0, "centred: {ink:?}");
        }
    }

    #[test]
    fn slider_rows_share_track_start_and_number_column() {
        let ctx = egui::Context::default();
        apply(&ctx);
        let (mut small, mut big, mut on) = (0.44_f32, 39243.5_f32, true);
        let mut rects = Vec::new();
        for _ in 0..3 {
            rects.clear();
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                ui.set_width(360.);
                rects.push(labeled(ui, "Turbulence", |ui| ui.add(egui::Slider::new(&mut small, 0.0..=1.0))).rect);
                rects.push(labeled(ui, "Flow speed", |ui| ui.add(egui::Slider::new(&mut big, 0.0..=50_000.))).rect);
                rects.push(toggled(ui, &mut on, "Ripples", |ui| ui.add(egui::Slider::new(&mut small, 0.0..=1.0))).rect);
            });
            out.textures_delta.clear();
        }
        for r in &rects[1..] {
            assert_eq!(r.left(), rects[0].left(), "same track start: {rects:?}");
            assert_eq!(r.right(), rects[0].right(), "same number column: {rects:?}");
        }
    }

    #[test]
    fn long_popup_uses_window_height_and_adapts_to_resize() {
        let ctx = egui::Context::default();
        apply(&ctx);
        let mut open = true;
        for height in [900., 480., 900.] {
            let mut visible = 0.;
            for _ in 0..3 {
                let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200., height));
                let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
                let _ = crate::theme::test_frame(&ctx, input, |ui| {
                    popup(ui.ctx(), "Long dialog", screen.center(), 408., &mut open, |ui| {
                        visible = ui.clip_rect().height();
                        ui.add_space(1600.);
                    });
                });
            }
            assert!(visible > height - 180. && visible < height, "{visible} of {height}");
        }
    }

    #[test]
    fn popup_has_title_left_close_right_and_closes_on_x_or_escape() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        apply(&ctx);
        let mut open = true;
        let mut tree = None;
        for _ in 0..3 {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                popup(ui.ctx(), "Map settings", egui::pos2(400., 300.), 300.0, &mut open, |ui| {
                    ui.label("Body");
                });
            });
            out.textures_delta.clear();
            tree = out.platform_output.accesskit_update;
        }
        let tree = tree.unwrap();
        let find = |label: &str| {
            tree.nodes
                .iter()
                .filter(|(_, n)| {
                    (n.label() == Some(label) || n.value() == Some(label))
                        && n.role() != egui::accesskit::Role::Window
                })
                .filter_map(|(_, n)| n.bounds())
                .collect::<Vec<_>>()
        };
        let (title, close, body) = (find("Map settings"), find("Close"), find("Body"));
        assert!(!title.is_empty() && close.len() == 1, "one title and one close");
        assert!(title[0].x1 < close[0].x0, "title left of close");
        let mid = |r: &egui::accesskit::Rect| (r.y0 + r.y1) / 2.0;
        assert!((mid(&title[0]) - mid(&close[0])).abs() < 2.0, "one header row");
        assert!(body[0].y0 > close[0].y1, "content under the header");
        assert!((close[0].x1 - body[0].x0 - 300.0).abs() < 1.0, "close at the right edge");
        // Esc closes
        let mut out = ctx.run_ui(
            egui::RawInput {
                events: vec![egui::Event::Key {
                    key: egui::Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            },
            |ui| {
                popup(ui.ctx(), "Map settings", egui::pos2(400., 300.), 300.0, &mut open, |_| {});
            },
        );
        out.textures_delta.clear();
        assert!(!open);
    }

    #[test]
    fn slider_knob_and_number_box_share_a_centre_line() {
        let ctx = egui::Context::default();
        apply(&ctx);
        let mut v = 0.5_f32;
        let mut out = None;
        for _ in 0..3 {
            let mut o = ctx.run_ui(egui::RawInput::default(), |ui| {
                ui.set_width(360.);
                labeled(ui, "Opacity %", |ui| ui.add(egui::Slider::new(&mut v, 0.0..=1.0)));
            });
            o.textures_delta.clear();
            out = Some(o.shapes);
        }
        let shapes = out.unwrap();
        let knob = shapes
            .iter()
            .find_map(|c| match &c.shape {
                egui::Shape::Circle(k) => Some(k.center.y),
                _ => None,
            })
            .unwrap();
        let number = shapes
            .iter()
            .find_map(|c| match &c.shape {
                egui::Shape::Rect(r) if (r.rect.height() - FIELD_HEIGHT).abs() < 0.5 => {
                    Some(r.rect.center().y)
                }
                _ => None,
            })
            .unwrap();
        assert!((knob - number).abs() < 0.5, "knob {knob}, box {number}");
    }

    #[test]
    fn every_number_box_matches_the_font_size_box_on_a_six_column_grid() {
        let ctx = egui::Context::default();
        apply(&ctx);
        let (mut a, mut b) = (12.72_f32, 3.0_f32);
        let mut boxes = Vec::new();
        let mut shapes = Vec::new();
        for _ in 0..3 {
            boxes.clear();
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                ui.set_width(372.);
                labeled(ui, "Box width %", |ui| ui.add(egui::Slider::new(&mut a, 0.0..=100.0)));
                boxes.push(labeled(ui, "Width", |ui| ui.add(egui::DragValue::new(&mut b))).rect);
                // a number box outside any property row
                boxes.push(ui.add(egui::DragValue::new(&mut b)).rect);
            });
            out.textures_delta.clear();
            shapes = out.shapes;
        }
        for r in &boxes {
            assert_eq!(r.height(), FIELD_HEIGHT, "{r:?}");
            assert!(r.width() >= VALUE_WIDTH, "{r:?}");
        }
        // the slider's own number box is drawn full size, not shrunk into a pill
        let drawn: Vec<egui::Rect> = shapes
            .iter()
            .filter_map(|c| match &c.shape {
                egui::Shape::Rect(r) => Some(r.rect),
                _ => None,
            })
            .filter(|r| r.width() >= VALUE_WIDTH - 0.5)
            .collect();
        assert!(
            drawn.iter().filter(|r| (r.height() - FIELD_HEIGHT).abs() < 0.5).count() >= 2,
            "{drawn:?}"
        );
        // label column = two of six grid columns: tracks start on a grid line
        let gap = 8.0;
        let col = (372.0 - 5.0 * gap) / 6.0;
        assert!((label_width(372.0, gap) - (2.0 * col + gap)).abs() < 0.01);
    }

    #[test]
    fn labelled_slider_does_not_widen_its_panel_each_frame() {
        let ctx = egui::Context::default();
        apply(&ctx);
        let mut value = 1000.0_f32;
        let mut width = Vec::new();
        for _ in 0..12 {
            ctx.run_ui(egui::RawInput::default(), |ui| {
                let panel = egui::Panel::right("inspector").show(ui, |ui| {
                    labeled(ui, "Wide value", |ui| {
                        ui.add(
                            egui::Slider::new(&mut value, 0.0..=10000.0)
                                .suffix(" px")
                                .fixed_decimals(2),
                        )
                    });
                });
                width.push(panel.response.rect.width());
            })
            .textures_delta
            .clear();
        }
        // at most one small correction while the number box is first measured, then steady
        assert!(
            width[1] - width[0] < 40.0 && (width[11] - width[2]).abs() < 0.5,
            "panel widths {width:?}"
        );
    }

    #[test]
    fn editor_fonts_render_regional_labels_in_both_themes() {
        let ctx = egui::Context::default();
        ctx.set_fonts(fonts());
        apply(&ctx);
        ctx.run_ui(Default::default(), |_| {})
            .textures_delta
            .clear();
        for theme in [Theme::Light, Theme::Dark] {
            for style in [egui::TextStyle::Body, egui::TextStyle::Heading] {
                let font = ctx.style_of(theme).text_styles[&style].clone();
                assert!(matches!(font.family, FontFamily::Name(_)));
                for label in ["Open Map Video", "เชียงใหม่", "ရန်ကုန်", icon::IMPORT]
                {
                    assert!(
                        ctx.fonts_mut(|fonts| fonts.has_glyphs(&font, label)),
                        "{label}"
                    );
                }
            }
        }
    }

    #[test]
    fn icons_are_in_the_bundled_fonts() {
        let ctx = egui::Context::default();
        ctx.set_fonts(fonts());
        ctx.run_ui(Default::default(), |_| {})
            .textures_delta
            .clear();
        let font = egui::FontId::proportional(17.0);
        for s in [
            icon::STAR,
            icon::CARET_LEFT,
            icon::CARET_RIGHT,
            icon::DIAMOND,
            icon::TEXT_OUTDENT,
            icon::TEXT_INDENT,
            icon::VIDEO_CAMERA,
            icon::TRACK_GRIP,
            icon::AIRPLANE,
            icon::PLAY,
            icon::NEW,
            icon::SNAPSHOT,
            icon::TRASH,
            icon::SUN,
            icon::CURSOR,
            icon::CAMERA,
            icon::LINE_SEGMENTS,
            icon::PEN_NIB,
            icon::PACKAGE,
            icon::MAP_TRIFOLD,
            icon::IMPORT,
            icon::ARROW_UP_RIGHT,
            icon::PIN,
            icon::TEXTBOX,
            icon::TEXT_AA,
            icon::CHAT_TEARDROP_TEXT,
            icon::CHART_LINE_UP,
            icon::STOREFRONT,
            icon::CUBE_TRANSPARENT,
            icon::TEXT,
            icon::PATH,
            icon::WAVE_SINE,
            icon::PENCIL_SIMPLE_LINE,
            icon::POLYGON,
            icon::LAYOUT,
            icon::FILM_STRIP,
            icon::IMAGE,
            icon::CLOUD_RAIN,
            icon::CLOUD_LIGHTNING,
            icon::CLOUD,
            icon::TORNADO,
            icon::FIRE,
            icon::WAVES,
            icon::CLOUD_MOON,
        ] {
            assert!(
                ctx.fonts_mut(|f| f.has_glyphs(&font, s)),
                "missing icon {s:?}"
            );
        }
    }
}
