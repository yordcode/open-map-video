//! Shared card gallery for the tool pickers: search and category on top, preview cards below.

use egui::{CornerRadius, Painter, Rect, Sense, Stroke, Ui, pos2, vec2};

/// Six columns fit the drawer width.
const MIN_CARD: f32 = 60.;
/// Icon tiles: small, square and unlabelled (the name is the tooltip and accessible name).
const ICON_TILE: f32 = 40.;
const ICON_GAP: f32 = 6.;
/// Wide enough for three preview columns or nine icon tiles.
pub(crate) const DRAWER_WIDTH: f32 = 440.;
const GAP: f32 = 8.;
const STRIP: f32 = 28.;
const RADIUS: u8 = 8;

/// How a grid lays out its cards.
#[derive(Clone, Copy)]
struct Tiles {
    min: f32,
    max_cols: usize,
    gap: f32,
    /// height of the name strip under the preview; 0 draws no name
    strip: f32,
    /// preview height over width
    ratio: f32,
}

const SCENES: Tiles = Tiles {
    min: MIN_CARD,
    max_cols: 6,
    gap: GAP,
    strip: STRIP,
    ratio: 10. / 16.,
};
/// Templates, intros, charts, audio and call-out drawers: five larger cards to a row.
const FIVE: Tiles = Tiles {
    max_cols: 5,
    ..SCENES
};
const ICONS: Tiles = Tiles {
    min: ICON_TILE,
    max_cols: 10,
    gap: ICON_GAP,
    strip: 0.,
    ratio: 1.,
};

/// Search text and chosen category (an index into the gallery's category list).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Filter {
    pub query: String,
    pub category: Option<usize>,
}

impl Filter {
    pub(crate) fn load(ctx: &egui::Context, id: egui::Id) -> Self {
        ctx.data(|d| d.get_temp(id)).unwrap_or_default()
    }

    pub(crate) fn store(self, ctx: &egui::Context, id: egui::Id) {
        ctx.data_mut(|d| d.insert_temp(id, self));
    }
}

pub(crate) struct Card<'a> {
    pub name: &'a str,
    pub selected: bool,
    pub enabled: bool,
    /// Some(on) adds a favorite star in the card's top-right corner.
    pub favorite: Option<bool>,
}

/// Case-insensitive match on name, category or tags; an empty query matches everything.
pub(crate) fn matches(query: &str, name: &str, category: &str, tags: &str) -> bool {
    let q = query.trim().to_lowercase();
    q.is_empty()
        || [name, category, tags]
            .iter()
            .any(|s| s.to_lowercase().contains(&q))
}

/// Four columns when there is room, fewer in a narrow window.
#[cfg(test)]
fn columns_of(width: f32, min_card: f32) -> usize {
    tile_columns(
        width,
        Tiles {
            min: min_card,
            ..SCENES
        },
    )
}

fn tile_columns(width: f32, tiles: Tiles) -> usize {
    (((width + tiles.gap) / (tiles.min + tiles.gap)).floor() as usize).clamp(1, tiles.max_cols)
}

#[cfg(test)]
fn icon_columns(width: f32) -> usize {
    tile_columns(width, ICONS)
}

/// Search field, then the category choice ("All" plus `categories`). True when either changed.
pub(crate) fn header(ui: &mut Ui, filter: &mut Filter, hint: &str, categories: &[&str]) -> bool {
    let before = filter.clone();
    ui.add(
        egui::TextEdit::singleline(&mut filter.query)
            .hint_text(format!("{}  {hint}", crate::theme::icon::SEARCH))
            .desired_width(f32::INFINITY),
    )
    .widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, hint));
    let options: Vec<(Option<usize>, &str)> = std::iter::once((None, "All"))
        .chain(categories.iter().enumerate().map(|(i, c)| (Some(i), *c)))
        .collect();
    if options.len() > 5 {
        crate::theme::dropdown(ui, "Category", &mut filter.category, &options);
    } else {
        crate::inspector::chips(ui, &mut filter.category, &options);
    }
    *filter != before
}

/// "No matches" with a Clear filters button; true when it was clicked, so a caller with filters
/// of its own (such as the Animated chip) clears those too.
pub(crate) fn no_matches(ui: &mut Ui, filter: &mut Filter) -> bool {
    ui.weak("No matches");
    let clear = ui.button("Clear filters").clicked();
    if clear {
        *filter = Filter::default();
    }
    clear
}

/// Virtualized grid of preview cards; returns the index of the card clicked this frame.
fn live_id() -> egui::Id {
    egui::Id::unique("gallery-card-live")
}

/// Animation time for the card being drawn: the running loop `t` while it is hovered or focused,
/// else `still`, a frame where the effect is fully shown.
pub(crate) fn card_time(ctx: &egui::Context, t: f32, still: f32) -> f32 {
    if ctx.data(|d| d.get_temp(live_id()).unwrap_or(false)) { t } else { still }
}

pub(crate) fn grid<T>(
    ui: &mut Ui,
    id_salt: &str,
    reset_scroll: bool,
    items: &[T],
    card: impl Fn(&T) -> Card,
    preview: impl FnMut(&Painter, Rect, &T),
) -> Option<usize> {
    grid_of(ui, id_salt, reset_scroll, items, FIVE, card, preview).0
}

/// Like `grid_starred`, also returning the index of the card under the pointer. Five columns (audio).
pub(crate) fn grid_hover<T>(
    ui: &mut Ui,
    id_salt: &str,
    reset_scroll: bool,
    items: &[T],
    card: impl Fn(&T) -> Card,
    preview: impl FnMut(&Painter, Rect, &T),
) -> (Option<usize>, Option<usize>, Option<usize>) {
    grid_of(ui, id_salt, reset_scroll, items, FIVE, card, preview)
}

/// Like `grid`, also returning the index whose favorite star was clicked.
pub(crate) fn grid_starred<T>(
    ui: &mut Ui,
    id_salt: &str,
    reset_scroll: bool,
    items: &[T],
    card: impl Fn(&T) -> Card,
    preview: impl FnMut(&Painter, Rect, &T),
) -> (Option<usize>, Option<usize>) {
    let (picked, starred, _) = grid_of(ui, id_salt, reset_scroll, items, SCENES, card, preview);
    (picked, starred)
}

fn grid_of<T>(
    ui: &mut Ui,
    id_salt: &str,
    reset_scroll: bool,
    items: &[T],
    tiles: Tiles,
    card: impl Fn(&T) -> Card,
    mut preview: impl FnMut(&Painter, Rect, &T),
) -> (Option<usize>, Option<usize>, Option<usize>) {
    // every caller shows `no_matches` itself
    if items.is_empty() {
        return (None, None, None);
    }
    let cols = tile_columns(ui.available_width(), tiles);
    let width = ((ui.available_width() - tiles.gap * (cols - 1) as f32) / cols as f32).floor();
    let preview_height = (width * tiles.ratio).round();
    let mut scroll = egui::ScrollArea::vertical()
        .id_salt(id_salt)
        .auto_shrink([false, true]);
    if reset_scroll {
        scroll = scroll.vertical_scroll_offset(0.);
    }
    let (mut picked, mut starred, mut hovered) = (None, None, None);
    scroll.show_rows(
        ui,
        preview_height + tiles.strip,
        items.len().div_ceil(cols),
        |ui, rows| {
            ui.spacing_mut().item_spacing = vec2(tiles.gap, tiles.gap);
            for row in rows {
                ui.horizontal(|ui| {
                    let first = row * cols;
                    for (i, item) in items.iter().enumerate().skip(first).take(cols) {
                        let (clicked, star, hover) = card_ui(
                            ui,
                            width,
                            preview_height,
                            tiles.strip,
                            card(item),
                            |p, r| preview(p, r, item),
                        );
                        if hover {
                            hovered = Some(i);
                        }
                        if clicked {
                            picked = Some(i);
                        }
                        if star {
                            starred = Some(i);
                        }
                    }
                });
            }
        },
    );
    (picked, starred, hovered)
}

fn card_ui(
    ui: &mut Ui,
    width: f32,
    preview_height: f32,
    strip_height: f32,
    card: Card,
    preview: impl FnOnce(&Painter, Rect),
) -> (bool, bool, bool) {
    let sense = if card.enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) =
        ui.allocate_exact_size(vec2(width, preview_height + strip_height), sense);
    let radius = if strip_height > 0. {
        RADIUS
    } else {
        RADIUS / 2
    };
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::Button, card.enabled, card.selected, card.name)
    });
    if ui.is_rect_visible(rect) {
        let v = ui.visuals();
        let mut painter = ui.painter().clone();
        if !card.enabled {
            painter.multiply_opacity(0.5);
        }
        painter.rect_filled(rect, radius, v.extreme_bg_color);
        let stage = Rect::from_min_size(rect.min, vec2(width, preview_height));
        if strip_height > 0. {
            let strip = Rect::from_min_max(pos2(rect.left(), stage.bottom()), rect.max);
            if card.selected {
                let r = CornerRadius {
                    nw: 0,
                    ne: 0,
                    sw: RADIUS,
                    se: RADIUS,
                };
                painter.rect_filled(strip, r, v.selection.bg_fill);
            }
            painter.hline(
                rect.x_range(),
                stage.bottom(),
                v.widgets.noninteractive.bg_stroke,
            );
            let galley = egui::WidgetText::from(card.name).into_galley(
                ui,
                Some(egui::TextWrapMode::Truncate),
                width - 16.,
                egui::TextStyle::Body,
            );
            let at = pos2(strip.left() + 8., strip.center().y - galley.size().y / 2.);
            painter.galley(at, galley, v.text_color());
        } else if card.selected {
            painter.rect_filled(rect, radius, v.selection.bg_fill);
        }
        // a card's demo plays only while it is pointed at or focused (WCAG 2.2.2): others hold a still
        let live = card.enabled && ui.style().animation_time > 0.0 && (response.hovered() || response.has_focus());
        ui.data_mut(|d| d.insert_temp(live_id(), live));
        if live {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
        }
        preview(&painter.with_clip_rect(stage.shrink(1.)), stage);
        let stroke = if card.selected || response.has_focus() {
            Stroke::new(2., v.selection.stroke.color)
        } else if response.hovered() && card.enabled {
            Stroke::new(1.5, v.widgets.hovered.fg_stroke.color)
        } else {
            v.widgets.noninteractive.bg_stroke
        };
        painter.rect_stroke(rect, radius, stroke, egui::StrokeKind::Inside);
    }
    let star = card.favorite.is_some_and(|on| {
        let at = Rect::from_min_size(pos2(rect.right() - 30., rect.top() + 4.), vec2(26., 26.));
        let star = ui.interact(at, response.id.with("favorite"), Sense::click());
        star.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, "Favorite"));
        let color = if on {
            ui.visuals().selection.stroke.color
        } else {
            ui.visuals().weak_text_color()
        };
        ui.painter().text(
            at.center(),
            egui::Align2::CENTER_CENTER,
            crate::theme::icon::STAR,
            egui::FontId::proportional(16.),
            color,
        );
        star.on_hover_text(if on {
            "Remove from favorites"
        } else {
            "Save to favorites"
        })
        .clicked()
    });
    let response = response.on_hover_text(card.name);
    let hovered = response.hovered();
    if !card.enabled {
        return (false, star, hovered);
    }
    (
        response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked(),
        star,
        hovered,
    )
}

/// Gallery of drawn amenity-style icons (amenities and map objects), each centred on its card.
pub(crate) fn icon_cards<T>(
    ui: &mut egui::Ui,
    id_salt: &str,
    reset_scroll: bool,
    items: &[T],
    key: impl Fn(&T) -> &'static str,
    name: impl Fn(&T) -> &'static str,
    selected: impl Fn(&T) -> bool,
) -> Option<usize> {
    let textures: Vec<Option<egui::TextureId>> = items
        .iter()
        .map(|item| {
            crate::amenities::svg_png(key(item))
                .map(|png| crate::inspector::svg_texture(ui, key(item), png))
        })
        .collect();
    let index = |item: &T| {
        items
            .iter()
            .position(|other| std::ptr::eq(other, item))
            .unwrap_or(0)
    };
    let glyph_color = ui.visuals().text_color();
    grid_of(
        ui,
        id_salt,
        reset_scroll,
        items,
        ICONS,
        |item| Card {
            name: name(item),
            selected: selected(item),
            enabled: true,
            favorite: None,
        },
        |painter, stage, item| {
            let size = if crate::regional_flags::contains(key(item)) {
                vec2(30., 20.)
            } else {
                vec2(26., 26.)
            };
            if let Some(texture) = textures[index(item)] {
                let uv = Rect::from_min_max(pos2(0., 0.), pos2(1., 1.));
                painter.image(
                    texture,
                    Rect::from_center_size(stage.center(), size.min(stage.size() * 0.7)),
                    uv,
                    egui::Color32::WHITE,
                );
            } else if !key(item).contains(':') {
                // a Phosphor glyph key: the icon is the character itself
                let font = egui::FontId::proportional(22.);
                painter.text(
                    stage.center(),
                    egui::Align2::CENTER_CENTER,
                    key(item),
                    font,
                    glyph_color,
                );
            }
        },
    )
    .0
}

/// The full-width "Import …" button at the top of a library drawer.
pub(crate) fn import_button(ui: &mut Ui, label: &str, formats: &str, enabled: bool) -> bool {
    let button = egui::Button::new(format!("{}  {label}", crate::theme::icon::IMPORT))
        .min_size(vec2(ui.available_width(), 30.));
    let clicked = ui
        .add_enabled(enabled, button)
        .on_hover_text(formats)
        .clicked();
    ui.add_space(6.);
    clicked
}

/// A gallery as a drawer docked to the map's left edge, beside the tool columns. Esc closes it.
pub(crate) fn window(
    ctx: &egui::Context,
    title: &str,
    id: egui::Id,
    open: &mut bool,
    map: Rect,
    add: impl FnOnce(&mut Ui),
) {
    if !crate::theme::typing(ctx)
        && !egui::Popup::is_any_open(ctx)
        && ctx.memory(|m| m.top_modal_layer().is_none())
        && ctx.input(|i| i.key_pressed(egui::Key::Escape))
    {
        *open = false;
        return;
    }
    if !(map.width() > 60. && map.height() > 60.) {
        return; // no map laid out yet
    }
    let rect = Rect::from_min_size(
        map.left_top(),
        vec2(DRAWER_WIDTH.min(map.width()), map.height()),
    );
    // a press outside closes it, unless the drawer only just opened (the opening click) or the
    // press is on a popup or menu above the panels (its own dropdowns and colour pickers)
    let frame = ctx.cumulative_frame_nr();
    let was_open = ctx
        .data(|d| d.get_temp::<u64>(id.with("shown")))
        .is_some_and(|f| f + 1 == frame);
    ctx.data_mut(|d| d.insert_temp(id.with("shown"), frame));
    let press = ctx.input(|i| {
        i.pointer
            .any_pressed()
            .then(|| i.pointer.press_origin())
            .flatten()
    });
    if was_open
        && let Some(at) = press
        && !rect.contains(at)
        && ctx
            .layer_id_at(at)
            .is_none_or(|layer| layer.order < egui::Order::Foreground)
    {
        *open = false;
        return;
    }
    egui::Area::new(id)
        .fixed_pos(rect.min)
        .order(egui::Order::Middle)
        .show(ctx, |ui| {
            let style = ui.style().clone();
            ui.painter().rect_filled(rect, 0., style.visuals.panel_fill);
            ui.painter().vline(
                rect.right(),
                rect.y_range(),
                style.visuals.widgets.noninteractive.bg_stroke,
            );
            // registered first, so cards above it win clicks and nothing falls through to the map;
            // allocating (not just interacting) sizes the area to the drawer, which wheel scrolling needs
            ui.allocate_rect(rect, Sense::click_and_drag());
            let inner = rect.shrink(12.);
            let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(inner));
            ui.set_clip_rect(rect);
            if crate::theme::popup_header(&mut ui, title, true) {
                *open = false;
            }
            add(&mut ui);
        });
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use egui::{Pos2, Rect, vec2};

    #[test]
    fn columns_fit_six_in_the_drawer_and_shrink() {
        assert_eq!(columns_of(DRAWER_WIDTH - 24., MIN_CARD), 6);
        assert_eq!(columns_of(2000., MIN_CARD), 6);
        assert_eq!(columns_of(200., MIN_CARD), 3);
        assert_eq!(columns_of(50., MIN_CARD), 1);
        assert_eq!(tile_columns(DRAWER_WIDTH - 24., FIVE), 5, "templates, charts, audio and call-outs");
        let inner = DRAWER_WIDTH - 24.;
        assert_eq!(
            icon_columns(inner),
            9,
            "icon library fits 6-10 columns in the drawer"
        );
        assert_eq!(icon_columns(2000.), 10);
    }

    #[test]
    fn matches_name_category_or_tag_ignoring_case() {
        assert!(matches("NEON", "Neon glow", "Glow", ""));
        assert!(matches("glow", "Headline", "Glow", ""));
        assert!(matches("gold", "Shine", "", "gold metal"));
        assert!(!matches("xyz", "Neon", "Glow", ""));
        assert!(matches("", "a", "b", "c"));
    }

    pub(crate) fn input(pointer: Option<(Pos2, bool)>) -> egui::RawInput {
        let mut raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(700., 600.))),
            ..Default::default()
        };
        if let Some((pos, pressed)) = pointer {
            raw.events.push(egui::Event::PointerMoved(pos));
            raw.events.push(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            });
        }
        raw
    }

    pub(crate) fn center(tree: &egui::accesskit::TreeUpdate, label: &str) -> Pos2 {
        let (_, node) = tree
            .nodes
            .iter()
            .find(|(_, n)| n.label() == Some(label))
            .unwrap_or_else(|| panic!("missing {label}"));
        assert_eq!(node.role(), egui::accesskit::Role::Button, "{label}");
        let b = node.bounds().unwrap();
        Pos2::new(((b.x0 + b.x1) / 2.) as f32, ((b.y0 + b.y1) / 2.) as f32)
    }

    #[test]
    fn grid_cards_are_named_buttons_and_click_returns_index() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let items = ["A", "B", "C"];
        let run = |pointer| {
            let mut picked = None;
            let mut out = ctx.run_ui(input(pointer), |ui| {
                picked = grid(
                    ui,
                    "test",
                    false,
                    &items,
                    |s| Card {
                        name: s,
                        selected: false,
                        enabled: true,
                        favorite: None,
                    },
                    |_, _, _| {},
                );
            });
            out.textures_delta.clear();
            (picked, out.platform_output.accesskit_update.unwrap())
        };
        let (_, tree) = run(None);
        center(&tree, "A");
        center(&tree, "C");
        let at = center(&tree, "B");
        run(Some((at, true)));
        let (picked, _) = run(Some((at, false)));
        assert_eq!(picked, Some(1));
    }

    #[test]
    fn icon_tiles_are_square_and_unlabelled_but_named_for_accessibility() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let items = [(crate::theme::icon::STAR, "Star")];
        let mut out = ctx.run_ui(input(None), |ui| {
            icon_cards(ui, "tiles", false, &items, |i| i.0, |i| i.1, |_| false);
        });
        out.textures_delta.clear();
        let tree = out.platform_output.accesskit_update.unwrap();
        let (_, node) = tree
            .nodes
            .iter()
            .find(|(_, n)| n.label() == Some("Star"))
            .expect("named tile");
        let b = node.bounds().unwrap();
        assert!(
            ((b.x1 - b.x0) - (b.y1 - b.y0)).abs() < 1.,
            "square tile {b:?}"
        );
        assert!(b.x1 - b.x0 <= 70., "small tile {b:?}");
        fn named(shape: &egui::Shape) -> bool {
            match shape {
                egui::Shape::Text(t) => t.galley.job.text == "Star",
                egui::Shape::Vec(v) => v.iter().any(named),
                _ => false,
            }
        }
        assert!(
            !out.shapes.iter().any(|s| named(&s.shape)),
            "no visible name"
        );
    }

    #[test]
    fn icon_cards_draw_glyph_keys_that_have_no_artwork() {
        let ctx = egui::Context::default();
        let items = [(crate::theme::icon::STAR, "Star")];
        let mut out = ctx.run_ui(input(None), |ui| {
            icon_cards(ui, "glyphs", false, &items, |i| i.0, |i| i.1, |_| false);
        });
        out.textures_delta.clear();
        fn has(shape: &egui::Shape, text: &str) -> bool {
            match shape {
                egui::Shape::Text(t) => t.galley.job.text == text,
                egui::Shape::Vec(v) => v.iter().any(|s| has(s, text)),
                _ => false,
            }
        }
        assert!(
            out.shapes
                .iter()
                .any(|s| has(&s.shape, crate::theme::icon::STAR)),
            "glyph preview missing"
        );
    }

    #[test]
    fn grid_reports_the_hovered_card() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let items = ["First", "Second"];
        let run = |pointer: Option<Pos2>| {
            let mut hovered = None;
            let mut raw = input(None);
            if let Some(p) = pointer {
                raw.events.push(egui::Event::PointerMoved(p));
            }
            let mut out = ctx.run_ui(raw, |ui| {
                hovered = grid_hover(
                    ui,
                    "hover",
                    false,
                    &items,
                    |n| Card {
                        name: n,
                        selected: false,
                        enabled: true,
                        favorite: None,
                    },
                    |_, _, _| {},
                )
                .2;
            });
            out.textures_delta.clear();
            (out.platform_output.accesskit_update, hovered)
        };
        let tree = run(None).0.unwrap();
        let (_, second) = tree
            .nodes
            .iter()
            .find(|(_, n)| n.label() == Some("Second"))
            .unwrap();
        let b = second.bounds().unwrap();
        let at = Pos2::new(((b.x0 + b.x1) / 2.) as f32, ((b.y0 + b.y1) / 2.) as f32);
        run(Some(at));
        assert_eq!(run(Some(at)).1, Some(1));
        assert_eq!(run(Some(Pos2::new(690., 590.))).1, None);
    }

    #[test]
    fn wheel_and_pointer_over_the_drawer_reach_the_drawer_not_the_map() {
        // egui routes wheel scrolling only to scroll areas on the layer under the pointer
        let ctx = egui::Context::default();
        let map = Rect::from_min_max(Pos2::new(100., 40.), Pos2::new(700., 400.));
        let id = egui::Id::unique("scroll_drawer");
        let mut open = true;
        for _ in 0..2 {
            let mut out = ctx.run_ui(input(None), |_| {
                window(&ctx, "Library", id, &mut open, map, |ui| {
                    ui.label("one short row");
                })
            });
            out.textures_delta.clear();
        }
        // well below the content, still inside the drawer
        assert_eq!(
            ctx.layer_id_at(Pos2::new(200., 350.)).map(|l| l.id),
            Some(id)
        );
    }

    #[test]
    fn a_click_outside_the_drawer_closes_it_but_not_on_the_frame_it_opened() {
        let ctx = egui::Context::default();
        let map = Rect::from_min_max(Pos2::new(100., 40.), Pos2::new(700., 400.));
        let id = egui::Id::unique("outside_drawer");
        let mut open = true;
        let frame = |pointer: Option<(Pos2, bool)>, open: &mut bool| {
            let mut out = ctx.run_ui(input(pointer), |_| {
                window(&ctx, "Library", id, open, map, |ui| {
                    ui.label("inside");
                })
            });
            out.textures_delta.clear();
        };
        let outside = Pos2::new(650., 300.);
        // the click that opened it (e.g. on its tool button) lands outside on its first frame
        frame(Some((outside, true)), &mut open);
        frame(Some((outside, false)), &mut open);
        assert!(open, "the opening click does not close it");
        let inside = Pos2::new(200., 300.);
        frame(Some((inside, true)), &mut open);
        frame(Some((inside, false)), &mut open);
        assert!(open, "clicks inside keep it open");
        frame(Some((outside, true)), &mut open);
        frame(Some((outside, false)), &mut open);
        assert!(!open, "a click outside closes it");
    }

    #[test]
    fn drawer_docks_at_the_map_edge_and_escape_closes_it() {
        let ctx = egui::Context::default();
        let map = Rect::from_min_max(Pos2::new(100., 40.), Pos2::new(700., 600.));
        let mut open = true;
        let frame = |events: Vec<egui::Event>, open: &mut bool| {
            let mut raw = input(None);
            raw.events = events;
            let mut out = ctx.run_ui(raw, |_| {
                window(
                    &ctx,
                    "Library",
                    egui::Id::unique("drawer"),
                    open,
                    map,
                    |ui| {
                        ui.label("inside");
                    },
                )
            });
            out.textures_delta.clear();
            out.shapes
        };
        frame(vec![], &mut open); // a new area is laid out invisibly on its first frame
        let shapes = frame(vec![], &mut open);
        fn find(shape: &egui::Shape, text: &str) -> Option<Pos2> {
            match shape {
                egui::Shape::Text(t) if t.galley.job.text == text => Some(t.pos),
                egui::Shape::Vec(v) => v.iter().find_map(|s| find(s, text)),
                _ => None,
            }
        }
        let title = shapes
            .iter()
            .find_map(|s| find(&s.shape, "Library"))
            .expect("drawer title");
        assert!(
            title.x >= map.left() && title.x < map.left() + 60. && title.y < map.top() + 40.,
            "{title:?}"
        );
        let key = egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Default::default(),
        };
        frame(vec![key], &mut open);
        assert!(!open, "Esc closes the drawer");
    }

    #[test]
    fn clear_filters_resets_query_and_category() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut filter = Filter {
            query: "x".into(),
            category: Some(2),
        };
        let run = |pointer, filter: &mut Filter| {
            let mut out = ctx.run_ui(input(pointer), |ui| {
                no_matches(ui, filter);
            });
            out.textures_delta.clear();
            out.platform_output.accesskit_update.unwrap()
        };
        let at = center(&run(None, &mut filter), "Clear filters");
        run(Some((at, true)), &mut filter);
        run(Some((at, false)), &mut filter);
        assert_eq!(filter, Filter::default());
    }
}
