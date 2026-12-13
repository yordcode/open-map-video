use egui::{Color32, Pos2, Rect, Shape, Stroke, Vec2};
use openmapvideo_model3d::model_asset::catalog::{Category, Preset, PreviewTriangle};
use std::{
    collections::{HashMap, HashSet},
    fs, io,
    path::PathBuf,
};

pub(crate) enum Action {
    Add(Preset),
    Import,
}

#[derive(Default)]
pub(crate) struct Browser {
    pub(crate) open: bool,
    query: String,
    category: Option<Category>,
    favorites_only: bool,
    favorites: HashSet<Preset>,
    favorite_dir: Option<PathBuf>,
    previews: HashMap<Preset, Vec<PreviewTriangle>>,
    error: Option<String>,
}

impl Browser {
    pub(crate) fn with_favorites(dir: PathBuf) -> Self {
        let favorites = Preset::ALL
            .into_iter()
            .filter(|preset| dir.join(preset.id()).is_file())
            .collect();
        Self {
            favorites,
            favorite_dir: Some(dir),
            ..Default::default()
        }
    }

    fn set_favorite(&mut self, preset: Preset, selected: bool) -> io::Result<()> {
        if let Some(dir) = &self.favorite_dir {
            let path = dir.join(preset.id());
            if selected {
                fs::create_dir_all(dir)?;
                fs::OpenOptions::new()
                    .append(true)
                    .create(true)
                    .open(path)?;
            } else if let Err(error) = fs::remove_file(path)
                && error.kind() != io::ErrorKind::NotFound
            {
                return Err(error);
            }
        }
        if selected {
            self.favorites.insert(preset);
        } else {
            self.favorites.remove(&preset);
        }
        Ok(())
    }

    fn matching(&self) -> Vec<Preset> {
        let query = self.query.to_lowercase();
        Preset::ALL
            .into_iter()
            .filter(|preset| {
                self.category
                    .is_none_or(|category| category == preset.category())
                    && (!self.favorites_only || self.favorites.contains(preset))
                    && query.split_whitespace().all(|term| {
                        preset.name().to_lowercase().contains(term)
                            || preset.category().label().to_lowercase().contains(term)
                            || preset.keywords().to_lowercase().contains(term)
                    })
            })
            .collect()
    }

    pub(crate) fn show(&mut self, ctx: &egui::Context, busy: bool, map: Rect) -> Option<Action> {
        if !self.open {
            return None;
        }
        let mut open = self.open;
        let mut action = None;
        let labels: Vec<&str> = Category::ALL.iter().map(|c| c.label()).collect();
        crate::gallery::window(
            ctx,
            "3D models",
            egui::Id::unique("model_library"),
            &mut open,
            map,
            |ui| {
                let mut filter = crate::gallery::Filter {
                    query: std::mem::take(&mut self.query),
                    category: self
                        .category
                        .and_then(|c| Category::ALL.iter().position(|other| *other == c)),
                };
                if crate::gallery::import_button(
                    ui,
                    "Import 3D model…",
                    "GLB, glTF, OBJ, STL, PLY, FBX, DAE, ZIP, 7z or RAR",
                    !busy,
                ) {
                    action = Some(Action::Import);
                }
                let mut changed = crate::gallery::header(ui, &mut filter, "Search models", &labels);
                changed |= ui
                    .checkbox(&mut self.favorites_only, "Favourites only")
                    .changed();
                self.query = filter.query.chars().take(128).collect();
                self.category = filter.category.map(|i| Category::ALL[i]);
                if let Some(error) = &self.error {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                }
                let items = self.matching();
                if items.is_empty() {
                    // a non-default stand-in filter tells us whether "Clear filters" was clicked
                    let mut probe = crate::gallery::Filter {
                        query: " ".into(),
                        ..Default::default()
                    };
                    crate::gallery::no_matches(ui, &mut probe);
                    if probe == Default::default() {
                        self.query.clear();
                        self.category = None;
                        self.favorites_only = false;
                    }
                    return;
                }
                for preset in &items {
                    self.previews
                        .entry(*preset)
                        .or_insert_with(|| preset.preview());
                }
                let previews = &self.previews;
                let favorites = &self.favorites;
                let (picked, starred) = crate::gallery::grid_starred(
                    ui,
                    "model_grid",
                    changed,
                    &items,
                    |preset| crate::gallery::Card {
                        name: preset.name(),
                        selected: false,
                        enabled: !busy,
                        favorite: Some(favorites.contains(preset)),
                    },
                    |painter, stage, preset| paint_preview(painter, stage, &previews[preset]),
                );
                if let Some(i) = starred {
                    let preset = items[i];
                    let on = !self.favorites.contains(&preset);
                    self.error = self
                        .set_favorite(preset, on)
                        .err()
                        .map(|error| format!("Could not update favorites: {error}"));
                } else if let Some(i) = picked {
                    action = Some(Action::Add(items[i]));
                }
            },
        );
        self.open = open && !matches!(action, Some(Action::Add(_)));
        action
    }
}

fn paint_preview(painter: &egui::Painter, rect: Rect, triangles: &[PreviewTriangle]) {
    let size = rect.height() - 10.;
    for triangle in triangles {
        let [r, g, b] = triangle.rgb;
        painter.add(Shape::convex_polygon(
            triangle
                .points
                .iter()
                .map(|[x, y]| rect.center() + Vec2::new(x * size, y * size))
                .collect::<Vec<Pos2>>(),
            Color32::from_rgb(r, g, b),
            Stroke::NONE,
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_categories_and_local_favorites_combine() {
        let dir = tempfile::tempdir().unwrap();
        let mut browser = Browser::with_favorites(dir.path().to_owned());
        browser.query = "THAILAND ศาลา".into();
        browser.category = Some(Category::Buildings);
        assert_eq!(browser.matching(), [Preset::Sala]);
        browser.query = "Myanmar အိမ်".into();
        assert_eq!(browser.matching(), [Preset::StiltHouse]);
        browser.query = "Bangkok ตุ๊กตุ๊ก".into();
        browser.category = Some(Category::Transport);
        assert_eq!(browser.matching(), [Preset::TukTuk]);
        browser.query = "THAILAND ศาลา".into();
        browser.category = Some(Category::Buildings);
        browser.favorites_only = true;
        assert!(browser.matching().is_empty());
        browser.set_favorite(Preset::Sala, true).unwrap();
        browser.set_favorite(Preset::Footbridge, true).unwrap();
        assert_eq!(browser.matching(), [Preset::Sala]);
        let mut reopened = Browser::with_favorites(dir.path().to_owned());
        assert!(reopened.favorites.contains(&Preset::Sala));
        reopened.set_favorite(Preset::Sala, false).unwrap();
        let reopened = Browser::with_favorites(dir.path().to_owned());
        assert_eq!(
            reopened.favorites,
            [Preset::Footbridge].into_iter().collect()
        );
    }

    /// Opens the library on "river ferry", clicks the River ferry card, returns the action and whether it stayed open.
    fn click_ferry_card(busy: bool) -> (Option<Action>, bool) {
        let mut browser = Browser {
            open: true,
            query: "river ferry".into(),
            ..Default::default()
        };
        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(Pos2::ZERO, egui::vec2(460., 380.));
        let mut frame = |events| {
            let mut action = None;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |_| action = browser.show(&ctx, busy, screen),
            );
            output.textures_delta.clear();
            (output, action)
        };
        fn card_center(shape: &Shape, name: &str) -> Option<Pos2> {
            match shape {
                Shape::Text(text) if text.galley.text() == name => {
                    Some(text.visual_bounding_rect().center())
                }
                Shape::Vec(shapes) => shapes.iter().find_map(|s| card_center(s, name)),
                _ => None,
            }
        }
        frame(Vec::new());
        let (output, _) = frame(Vec::new());
        let pos = output
            .shapes
            .iter()
            .find_map(|shape| card_center(&shape.shape, Preset::RiverFerry.name()))
            .expect("River ferry card");
        assert!(screen.contains(pos));
        let click = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(vec![egui::Event::PointerMoved(pos), click(true)]);
        let (_, result) = frame(vec![click(false)]);
        (result, browser.open)
    }

    #[test]
    fn compact_library_adds_the_model_selected_in_the_preview_list() {
        let (result, open) = click_ferry_card(false);
        assert!(matches!(result, Some(Action::Add(Preset::RiverFerry))));
        assert!(!open);
    }

    #[test]
    fn busy_library_cards_do_not_add() {
        let (result, open) = click_ferry_card(true);
        assert!(result.is_none());
        assert!(open);
    }
}
