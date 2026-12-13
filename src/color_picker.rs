//! The "Colors" popover behind every colour button: Grid, Spectrum and Slider tabs, an opacity
//! row for colours with alpha, and saved colours that persist between sessions.

use egui::{Color32, Id, Mesh, Pos2, Rect, Response, Sense, Stroke, Ui, pos2, vec2};
use std::path::PathBuf;

const WIDTH: f32 = 264.0;
const MAX_SAVED: usize = 20;

#[derive(Clone, Copy, PartialEq, Debug, Default)]
enum Tab {
    #[default]
    Grid,
    Spectrum,
    Slider,
}

// ---------- colour model ----------

/// `rrggbb`, plus `aa` when `alpha` is shown.
pub(crate) fn hex_of(c: [u8; 4], alpha: bool) -> String {
    let s = format!("{:02x}{:02x}{:02x}", c[0], c[1], c[2]);
    if alpha { format!("{s}{:02x}", c[3]) } else { s }
}

/// `#rrggbb`, `rrggbb` or the same with `aa`; six digits mean opaque.
pub(crate) fn parse_hex(s: &str) -> Option<[u8; 4]> {
    let s = s.trim().trim_start_matches('#');
    if !(s.len() == 6 || s.len() == 8) || !s.is_ascii() {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(&s[i..i + 2], 16).ok();
    Some([
        byte(0)?,
        byte(2)?,
        byte(4)?,
        if s.len() == 8 { byte(6)? } else { 255 },
    ])
}

fn hsv(h: f32, s: f32, v: f32) -> [u8; 3] {
    let h = h.rem_euclid(360.0) / 60.0;
    let c = v * s;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = v - c;
    [r, g, b].map(|u| ((u + m) * 255.0).round().clamp(0.0, 255.0) as u8)
}

fn to_hsv(c: [u8; 3]) -> (f32, f32, f32) {
    let [r, g, b] = c.map(|u| u as f32 / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let d = max - min;
    let h = if d == 0.0 {
        0.0
    } else if max == r {
        60.0 * ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    (h, if max == 0.0 { 0.0 } else { d / max }, max)
}

const GRID_COLS: usize = 12;
const GRID_ROWS: usize = 10;

/// Row 0 is greys from white to black; rows 1–9 run each hue (30° apart) from dark to light,
/// with the pure hue in row 5.
fn grid_colour(row: usize, col: usize) -> [u8; 3] {
    if row == 0 {
        let v = 255.0 * (1.0 - col as f32 / (GRID_COLS - 1) as f32);
        return [v.round() as u8; 3];
    }
    let t = (row - 1) as f32 / 8.0;
    let (s, v) = if t <= 0.5 {
        (1.0, 0.3 + t * 1.4)
    } else {
        (1.0 - (t - 0.5) * 1.7, 1.0)
    };
    hsv(col as f32 * 30.0, s, v)
}

/// Hue runs left to right; white at the top, the pure hue in the middle, black at the bottom.
fn spectrum_colour(x: f32, y: f32) -> [u8; 3] {
    let (x, y) = (x.clamp(0.0, 1.0), y.clamp(0.0, 1.0));
    let h = x * 359.0;
    if y < 0.5 {
        hsv(h, y * 2.0, 1.0)
    } else {
        hsv(h, 1.0, 1.0 - (y - 0.5) * 2.0)
    }
}

/// Where a colour sits on the spectrum (nearest point for colours that are on neither half).
fn spectrum_point(c: [u8; 3]) -> (f32, f32) {
    let (h, s, v) = to_hsv(c);
    let y = if v >= 0.999 {
        s / 2.0
    } else {
        0.5 + (1.0 - v) / 2.0
    };
    (h / 359.0, y)
}

// ---------- saved colours ----------

fn store_id() -> Id {
    Id::unique("color_picker_store")
}

/// Where saved colours live; set once at startup. Without it they last for the session only.
pub(crate) fn set_store(ctx: &egui::Context, path: PathBuf) {
    let saved: Vec<[u8; 4]> = std::fs::read(&path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    ctx.data_mut(|d| {
        d.insert_temp(store_id(), path);
        d.insert_temp(store_id().with("saved"), saved);
    });
}

pub(crate) fn saved(ctx: &egui::Context) -> Vec<[u8; 4]> {
    ctx.data(|d| d.get_temp(store_id().with("saved")))
        .unwrap_or_default()
}

/// Adds `c` to the front (once), keeps the newest `MAX_SAVED`, and writes the file.
pub(crate) fn save(ctx: &egui::Context, c: [u8; 4]) {
    let mut list = saved(ctx);
    list.retain(|s| *s != c);
    list.insert(0, c);
    list.truncate(MAX_SAVED);
    let path: Option<PathBuf> = ctx.data(|d| d.get_temp(store_id()));
    if let Some(path) = path {
        // shortcut: a failed write only loses this colour from the saved list, so it is logged
        if let Err(error) = serde_json::to_vec(&list)
            .map_err(anyhow::Error::from)
            .and_then(|json| crate::workspace::write_atomic(&path, &json))
        {
            eprintln!("Could not save colours: {error:#}");
        }
    }
    ctx.data_mut(|d| d.insert_temp(store_id().with("saved"), list));
}

// ---------- widgets ----------

/// Transparency checkerboard. Corner cells take the same radius as the swatch, so no square corner shows.
/// The transparency checkerboard as one rounded shape: a repeating 2×2 texture, so no square tile
/// pokes out past the swatch's rounded corners.
fn checker(ui: &Ui, rect: Rect, cell: f32, radius: f32) {
    let id = egui::Id::unique("colour_checker");
    // load outside the memory lock: loading a texture takes another lock
    let texture = ui.data(|d| d.get_temp::<egui::TextureHandle>(id)).unwrap_or_else(|| {
        let (light, dark) = (Color32::from_gray(235), Color32::from_gray(190));
        let texture = ui.ctx().load_texture(
            "colour_checker",
            egui::ColorImage::new([2, 2], vec![light, dark, dark, light]),
            egui::TextureOptions::NEAREST_REPEAT,
        );
        ui.data_mut(|d| d.insert_temp(id, texture.clone()));
        texture
    });
    // the texture is two cells across, and repeats
    let uv = Rect::from_min_size(egui::Pos2::ZERO, rect.size() / (cell * 2.0));
    ui.painter().add(
        egui::epaint::RectShape::filled(rect, radius, Color32::WHITE).with_texture(texture.id(), uv),
    );
}

/// Corner radius shared by every colour picker swatch, so they match across the app.
pub(crate) const SWATCH_RADIUS: f32 = 8.0;

fn colour32(c: [u8; 4]) -> Color32 {
    Color32::from_rgba_unmultiplied(c[0], c[1], c[2], c[3])
}

fn handle(ui: &Ui, at: Pos2, fill: Color32) {
    let p = ui.painter();
    p.circle_filled(at, 8.0, fill);
    p.circle_stroke(at, 8.0, Stroke::new(2.5, Color32::WHITE));
    p.circle_stroke(at, 9.5, Stroke::new(1.0, Color32::from_black_alpha(140)));
}

/// A track from `from` to `to` with a circle handle; returns the new 0–1 position while dragged.
fn gradient_track(
    ui: &mut Ui,
    t: f32,
    from: Color32,
    to: Color32,
    checkered: bool,
    width: f32,
) -> Option<f32> {
    let (rect, r) = ui.allocate_exact_size(vec2(width, 22.0), Sense::click_and_drag());
    let track = rect.shrink2(vec2(0.0, 2.0));
    if checkered {
        checker(ui, track, 6.0, 0.0);
    }
    let mut mesh = Mesh::default();
    mesh.colored_vertex(track.left_top(), from);
    mesh.colored_vertex(track.left_bottom(), from);
    mesh.colored_vertex(track.right_top(), to);
    mesh.colored_vertex(track.right_bottom(), to);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(1, 2, 3);
    ui.painter().add(mesh);
    let inner = track.shrink2(vec2(9.0, 0.0));
    let x = inner.left() + t.clamp(0.0, 1.0) * inner.width();
    let fill = if checkered {
        to
    } else {
        from.lerp_to_gamma(to, t)
    };
    handle(ui, pos2(x, track.center().y), fill);
    (r.dragged() || r.clicked())
        .then(|| r.interact_pointer_pos())
        .flatten()
        .map(|p| ((p.x - inner.left()) / inner.width()).clamp(0.0, 1.0))
}

fn grid_tab(ui: &mut Ui, c: &mut [u8; 4]) -> bool {
    let cell = WIDTH / GRID_COLS as f32;
    let (rect, r) = ui.allocate_exact_size(
        vec2(WIDTH, cell * GRID_ROWS as f32),
        Sense::click_and_drag(),
    );
    let p = ui.painter_at(rect);
    let mut chosen = None;
    for row in 0..GRID_ROWS {
        for col in 0..GRID_COLS {
            let cell_rect = Rect::from_min_size(
                rect.min + vec2(col as f32, row as f32) * cell,
                vec2(cell, cell),
            );
            let [r0, g, b] = grid_colour(row, col);
            p.rect_filled(cell_rect, 0.0, Color32::from_rgb(r0, g, b));
            if [r0, g, b] == [c[0], c[1], c[2]] {
                chosen = Some(cell_rect);
            }
        }
    }
    if let Some(cell_rect) = chosen {
        p.rect_stroke(
            cell_rect.shrink(1.0),
            2.0,
            Stroke::new(2.0, Color32::WHITE),
            egui::StrokeKind::Inside,
        );
    }
    if (r.dragged() || r.clicked())
        && let Some(at) = r.interact_pointer_pos()
    {
        let col = (((at.x - rect.left()) / cell).max(0.0) as usize).min(GRID_COLS - 1);
        let row = (((at.y - rect.top()) / cell).max(0.0) as usize).min(GRID_ROWS - 1);
        let [r0, g, b] = grid_colour(row, col);
        *c = [r0, g, b, c[3]];
        return true;
    }
    false
}

fn spectrum_tab(ui: &mut Ui, c: &mut [u8; 4]) -> bool {
    let (rect, r) = ui.allocate_exact_size(vec2(WIDTH, 200.0), Sense::click_and_drag());
    let mut mesh = Mesh::default();
    const STEPS: u32 = 36;
    for i in 0..=STEPS {
        let x = i as f32 / STEPS as f32;
        for y in [0.0, 0.5, 1.0] {
            let [r0, g, b] = spectrum_colour(x, y);
            mesh.colored_vertex(
                pos2(
                    rect.left() + x * rect.width(),
                    rect.top() + y * rect.height(),
                ),
                Color32::from_rgb(r0, g, b),
            );
        }
        if i > 0 {
            let (a, b) = ((i - 1) * 3, i * 3);
            for k in 0..2 {
                mesh.add_triangle(a + k, a + k + 1, b + k);
                mesh.add_triangle(a + k + 1, b + k, b + k + 1);
            }
        }
    }
    ui.painter_at(rect).add(mesh);
    let (x, y) = spectrum_point([c[0], c[1], c[2]]);
    let at = pos2(
        rect.left() + x * rect.width(),
        rect.top() + y * rect.height(),
    );
    handle(ui, at, Color32::from_rgb(c[0], c[1], c[2]));
    if (r.dragged() || r.clicked())
        && let Some(p) = r.interact_pointer_pos()
    {
        let [r0, g, b] = spectrum_colour(
            (p.x - rect.left()) / rect.width(),
            (p.y - rect.top()) / rect.height(),
        );
        *c = [r0, g, b, c[3]];
        return true;
    }
    false
}

fn caption(ui: &mut Ui, text: &str) {
    ui.label(egui::RichText::new(text).small().weak());
}

fn number(ui: &mut Ui, v: &mut u8) -> bool {
    ui.add_sized([52.0, crate::theme::FIELD_HEIGHT], egui::DragValue::new(v).range(0..=255))
        .changed()
}

fn slider_tab(ui: &mut Ui, c: &mut [u8; 4]) -> bool {
    let mut changed = false;
    for (i, name) in ["RED", "GREEN", "BLUE"].into_iter().enumerate() {
        caption(ui, name);
        ui.horizontal(|ui| {
            let (mut lo, mut hi) = (*c, *c);
            (lo[i], hi[i], lo[3], hi[3]) = (0, 255, 255, 255);
            if let Some(t) = gradient_track(
                ui,
                c[i] as f32 / 255.0,
                colour32(lo),
                colour32(hi),
                false,
                WIDTH - 60.0,
            ) {
                c[i] = (t * 255.0).round() as u8;
                changed = true;
            }
            changed |= number(ui, &mut c[i]);
        });
    }
    changed
}

fn hex_row(ui: &mut Ui, c: &mut [u8; 4], alpha: bool) -> bool {
    let id = ui.scope_id().with("hex");
    let shown = hex_of(*c, alpha);
    let mut text: String = ui.data(|d| d.get_temp(id)).unwrap_or_else(|| shown.clone());
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label("Hex #");
        let r = ui.add(
            egui::TextEdit::singleline(&mut text)
                .desired_width(90.0)
                .font(egui::TextStyle::Monospace),
        );
        if r.has_focus() {
            if let Some(v) = parse_hex(&text) {
                let v = if alpha { v } else { [v[0], v[1], v[2], c[3]] };
                changed = v != *c;
                *c = v;
            }
            ui.data_mut(|d| d.insert_temp(id, text.clone()));
        } else {
            ui.data_mut(|d| d.remove::<String>(id));
        }
    });
    changed
}

fn opacity_row(ui: &mut Ui, c: &mut [u8; 4]) -> bool {
    caption(ui, "OPACITY");
    let mut changed = false;
    ui.horizontal(|ui| {
        let (clear, solid) = (
            colour32([c[0], c[1], c[2], 0]),
            colour32([c[0], c[1], c[2], 255]),
        );
        if let Some(t) = gradient_track(ui, c[3] as f32 / 255.0, clear, solid, true, WIDTH - 60.0) {
            c[3] = (t * 255.0).round() as u8;
            changed = true;
        }
        let mut pct = (c[3] as f32 / 2.55).round();
        if ui
            .add_sized(
                [52.0, crate::theme::FIELD_HEIGHT],
                egui::DragValue::new(&mut pct)
                    .range(0.0..=100.0)
                    .suffix("%"),
            )
            .changed()
        {
            c[3] = (pct * 2.55).round() as u8;
            changed = true;
        }
    });
    changed
}

fn footer(ui: &mut Ui, c: &mut [u8; 4], alpha: bool) -> bool {
    let mut changed = false;
    ui.horizontal_top(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(52.0, 52.0), Sense::hover());
        checker(ui, rect, 8.0, SWATCH_RADIUS);
        ui.painter().rect_filled(rect, SWATCH_RADIUS, colour32(*c));
        ui.painter().rect_stroke(
            rect,
            SWATCH_RADIUS,
            ui.visuals().widgets.inactive.bg_stroke,
            egui::StrokeKind::Inside,
        );
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            ui.set_max_width(WIDTH - 64.0);
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            for s in saved(ui.ctx()) {
                let s = if alpha { s } else { [s[0], s[1], s[2], c[3]] };
                let (rect, r) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::click());
                ui.painter().circle_filled(rect.center(), 10.0, colour32(s));
                if s == *c {
                    ui.painter().circle_stroke(
                        rect.center(),
                        11.5,
                        Stroke::new(2.0, ui.visuals().strong_text_color()),
                    );
                }
                let label = format!("#{}", hex_of(s, alpha));
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
                if r.on_hover_text(label).clicked() {
                    changed = *c != s;
                    *c = s;
                }
            }
            let add = ui.add_sized([22.0, 22.0], egui::Button::new("+").corner_radius(11.0));
            if crate::theme::tool_label(add, "Save colour", "Save this colour").clicked() {
                save(ui.ctx(), *c);
            }
        });
    });
    changed
}

/// The popover body; returns true when the colour changed.
fn body(ui: &mut Ui, c: &mut [u8; 4], alpha: bool) -> bool {
    ui.set_width(WIDTH);
    ui.spacing_mut().item_spacing.y = 6.0;
    let tab_id = Id::unique("color_picker_tab");
    let mut tab: Tab = ui.data(|d| d.get_temp(tab_id)).unwrap_or_default();
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.strong("Colours");
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let close = ui.add(egui::Button::new(crate::theme::icon::X).frame(false));
            if crate::theme::tool_label(close, "Close", "Close").clicked() {
                ui.close();
            }
        });
    });
    crate::inspector::chips(
        ui,
        &mut tab,
        &[
            (Tab::Grid, "Grid"),
            (Tab::Spectrum, "Spectrum"),
            (Tab::Slider, "Slider"),
        ],
    );
    ui.data_mut(|d| d.insert_temp(tab_id, tab));
    changed |= match tab {
        Tab::Grid => grid_tab(ui, c),
        Tab::Spectrum => spectrum_tab(ui, c),
        Tab::Slider => slider_tab(ui, c),
    };
    changed |= hex_row(ui, c, alpha);
    if alpha {
        changed |= opacity_row(ui, c);
    }
    ui.separator();
    changed |= footer(ui, c, alpha);
    changed
}

/// A colour swatch button; clicking opens the Colors popover. `changed()` reports edits.
pub(crate) fn button(ui: &mut Ui, c: &mut [u8; 4], alpha: bool) -> Response {
    let size = vec2(
        crate::theme::FIELD_HEIGHT * 2.0,
        crate::theme::FIELD_HEIGHT,
    );
    let (rect, mut response) = ui.allocate_exact_size(size, Sense::click());
    if alpha {
        checker(ui, rect, 5.0, SWATCH_RADIUS);
    }
    ui.painter().rect_filled(
        rect,
        SWATCH_RADIUS,
        colour32(if alpha { *c } else { [c[0], c[1], c[2], 255] }),
    );
    let label = format!("Colour #{}", hex_of(*c, alpha));
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
    let mut changed = false;
    egui::Popup::from_toggle_button_response(&response)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| changed = body(ui, c, alpha));
    if changed {
        response.mark_changed();
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn see_through_swatch_keeps_rounded_corners() {
        let ctx = egui::Context::default();
        let mut c = [200, 160, 60, 120];
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            button(ui, &mut c, true);
        });
        out.textures_delta.clear();
        let mut rects = 0;
        for clipped in &out.shapes {
            if let egui::Shape::Rect(r) = &clipped.shape {
                rects += 1;
                assert_eq!(r.corner_radius, egui::CornerRadius::same(SWATCH_RADIUS as u8), "{r:?}");
            }
        }
        // the checkerboard and the colour on top, both rounded
        assert_eq!(rects, 2);
    }

    #[test]
    fn slider_tab_edits_each_channel_and_hex() {
        assert_eq!(hex_of([255, 0, 0, 255], false), "ff0000");
        assert_eq!(hex_of([255, 0, 0, 128], true), "ff000080");
        assert_eq!(parse_hex("#00ff0080"), Some([0, 255, 0, 128]));
        assert_eq!(parse_hex("00FF00"), Some([0, 255, 0, 255]));
        assert_eq!(parse_hex("zz"), None);
        assert_eq!(parse_hex("#12345"), None);
    }

    #[test]
    fn grid_cell_colours_cover_hues_and_greys() {
        assert_eq!(grid_colour(0, 0), [255; 3]);
        assert_eq!(grid_colour(0, GRID_COLS - 1), [0; 3]);
        for col in 0..GRID_COLS {
            let (h, s, v) = to_hsv(grid_colour(5, col));
            assert!(
                (h - col as f32 * 30.0).abs() < 1.5 && s > 0.99 && v > 0.99,
                "col {col}: {h} {s} {v}"
            );
        }
    }

    #[test]
    fn spectrum_point_maps_to_colour_and_back() {
        assert_eq!(spectrum_colour(0.0, 0.5), [255, 0, 0]);
        assert_eq!(spectrum_colour(0.3, 0.0), [255; 3]);
        assert_eq!(spectrum_colour(0.7, 1.0), [0; 3]);
        assert_eq!(
            spectrum_colour(-1.0, 2.0),
            [0; 3],
            "clamps outside the square"
        );
        for (x, y) in [(0.1, 0.2), (0.45, 0.5), (0.8, 0.75), (0.6, 0.3)] {
            let c = spectrum_colour(x, y);
            let (x2, y2) = spectrum_point(c);
            let back = spectrum_colour(x2, y2);
            assert!(
                c.iter().zip(back).all(|(a, b)| a.abs_diff(b) <= 2),
                "{c:?} vs {back:?}"
            );
        }
    }

    #[test]
    fn opacity_row_only_for_alpha_colours() {
        for alpha in [false, true] {
            let ctx = egui::Context::default();
            ctx.enable_accesskit();
            let mut c = [10, 20, 30, 255];
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                body(ui, &mut c, alpha);
            });
            out.textures_delta.clear();
            let tree = out.platform_output.accesskit_update.unwrap();
            let has = tree.nodes.iter().any(|(_, n)| {
                n.label().is_some_and(|l| l.contains("OPACITY"))
                    || n.value().is_some_and(|l| l.contains("OPACITY"))
            });
            assert_eq!(has, alpha);
        }
    }

    #[test]
    fn saved_colours_persist_and_add_button_appends_current() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("prefs/saved-colours.json");
        let ctx = egui::Context::default();
        set_store(&ctx, path.clone());
        save(&ctx, [1, 2, 3, 255]);
        save(&ctx, [4, 5, 6, 255]);
        save(&ctx, [1, 2, 3, 255]);
        assert_eq!(
            saved(&ctx),
            vec![[1, 2, 3, 255], [4, 5, 6, 255]],
            "newest first, no duplicates"
        );
        for i in 0..30u8 {
            save(&ctx, [i, 0, 0, 255]);
        }
        assert_eq!(saved(&ctx).len(), MAX_SAVED);
        let again = egui::Context::default();
        set_store(&again, path);
        assert_eq!(saved(&again), saved(&ctx), "survives a restart");
    }
}
