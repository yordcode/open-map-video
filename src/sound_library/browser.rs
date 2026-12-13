use super::{Sound, catalogue::CATEGORIES, search};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
};

pub enum Action {
    Preview(&'static Sound),
    Stop,
    Add(&'static Sound),
    Import,
}

#[derive(Default)]
pub struct Browser {
    pub open: bool,
    query: String,
    /// index into "Favourites" followed by CATEGORIES
    category: Option<usize>,
    dir: Option<PathBuf>,
    favorites: HashSet<&'static str>,
    /// the card under the pointer last frame, so a preview starts once per hover
    hovered: Option<&'static str>,
    /// waveform peaks per sound, filled as cards scroll into view
    peaks: HashMap<&'static str, Vec<f32>>,
    pub error: Option<String>,
}

/// Peak level in `bins` equal slices of a sound, 0..=1.
fn peaks(sound: &Sound, bins: usize) -> Vec<f32> {
    let samples: Vec<f32> = sound
        .samples()
        .map(|[l, r]| (f32::from(l).abs()).max(f32::from(r).abs()) / 32768.)
        .collect();
    let chunk = samples.len().div_ceil(bins).max(1);
    samples
        .chunks(chunk)
        .map(|c| c.iter().copied().fold(0., f32::max))
        .collect()
}

impl Browser {
    pub fn with_favorites(dir: PathBuf) -> Self {
        let favorites = super::SOUNDS
            .iter()
            .filter(|sound| dir.join(sound.id).is_file())
            .map(|sound| sound.id)
            .collect();
        Self {
            dir: Some(dir),
            favorites,
            ..Default::default()
        }
    }

    fn set_favorite(&mut self, id: &'static str, favorite: bool) -> std::io::Result<()> {
        if let Some(dir) = &self.dir {
            let file = dir.join(id);
            if favorite {
                std::fs::create_dir_all(dir)?;
                std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(file)?;
            } else if let Err(error) = std::fs::remove_file(file)
                && error.kind() != std::io::ErrorKind::NotFound
            {
                return Err(error);
            }
        }
        if favorite {
            self.favorites.insert(id);
        } else {
            self.favorites.remove(id);
        }
        Ok(())
    }

    /// The sound library drawer: import on top, then searchable sound cards. Hovering a card
    /// previews it, clicking adds it at the playhead.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        previewing: Option<&'static str>,
        map: egui::Rect,
    ) -> Option<Action> {
        if !self.open {
            return None;
        }
        let mut open = self.open;
        let mut action = None;
        let mut hovered = None;
        let categories: Vec<&str> = std::iter::once("Favourites")
            .chain(CATEGORIES.iter().copied())
            .collect();
        crate::gallery::window(
            ctx,
            "Audio",
            egui::Id::unique("sound_library"),
            &mut open,
            map,
            |ui| {
                if crate::gallery::import_button(
                    ui,
                    "Import audio…",
                    "MP3, WAV, M4A, FLAC or OGG",
                    true,
                ) {
                    action = Some(Action::Import);
                }
                let mut filter = crate::gallery::Filter {
                    query: std::mem::take(&mut self.query),
                    category: self.category,
                };
                let changed = crate::gallery::header(
                    ui,
                    &mut filter,
                    "Search sounds (hover a card to hear it)",
                    &categories,
                );
                self.query = filter.query.clone();
                self.category = filter.category;
                if let Some(error) = &self.error {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                }
                let favorites_only = self.category == Some(0);
                let category = self.category.filter(|c| *c > 0).map(|c| CATEGORIES[c - 1]);
                let results: Vec<&'static Sound> = search(&self.query, category)
                    .filter(|sound| !favorites_only || self.favorites.contains(sound.id))
                    .collect();
                if results.is_empty() {
                    if favorites_only && self.favorites.is_empty() {
                        ui.weak("No favourite sounds yet");
                    } else {
                        crate::gallery::no_matches(ui, &mut filter);
                        self.query = filter.query;
                        self.category = filter.category;
                    }
                    return;
                }
                let favorites = &self.favorites;
                let cache = &mut self.peaks;
                let accent = ui.visuals().selection.stroke.color;
                let weak = ui.visuals().weak_text_color();
                let (picked, starred, over) = crate::gallery::grid_hover(
                    ui,
                    "sound_grid",
                    changed,
                    &results,
                    |sound| crate::gallery::Card {
                        name: sound.name,
                        selected: previewing == Some(sound.id),
                        enabled: true,
                        favorite: Some(favorites.contains(sound.id)),
                    },
                    |painter, stage, sound| {
                        let bars = cache.entry(sound.id).or_insert_with(|| peaks(sound, 48));
                        let area = stage.shrink2(egui::vec2(12., 18.));
                        let step = area.width() / bars.len().max(1) as f32;
                        let color = if previewing == Some(sound.id) {
                            accent
                        } else {
                            weak
                        };
                        for (k, level) in bars.iter().enumerate() {
                            let x = area.left() + step * (k as f32 + 0.5);
                            let half = (level.sqrt() * area.height() / 2.).max(1.);
                            painter.line_segment(
                                [
                                    egui::pos2(x, area.center().y - half),
                                    egui::pos2(x, area.center().y + half),
                                ],
                                egui::Stroke::new((step * 0.6).max(1.), color),
                            );
                        }
                        painter.text(
                            stage.left_top() + egui::vec2(8., 6.),
                            egui::Align2::LEFT_TOP,
                            format!("{:.1} s", sound.seconds()),
                            egui::FontId::proportional(11.),
                            weak,
                        );
                    },
                );
                hovered = over.map(|i| results[i]);
                if let Some(i) = starred {
                    let sound = results[i];
                    let on = !self.favorites.contains(sound.id);
                    self.error = self
                        .set_favorite(sound.id, on)
                        .err()
                        .map(|error| format!("Could not save favorites: {error}"));
                }
                if let Some(i) = picked {
                    action = Some(Action::Add(results[i]));
                }
            },
        );
        self.open = open;
        if !open {
            self.hovered = None;
            return Some(Action::Stop);
        }
        let hovered_id = hovered.map(|sound| sound.id);
        if action.is_none() && hovered_id != self.hovered {
            action = match hovered {
                Some(sound) => Some(Action::Preview(sound)),
                None if previewing.is_some() => Some(Action::Stop),
                None => None,
            };
        }
        self.hovered = hovered_id;
        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_drawer_previews_on_hover_and_adds_on_click() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let map = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900., 700.));
        let mut browser = Browser {
            open: true,
            ..Default::default()
        };
        let first = super::super::SOUNDS[0];
        let frame =
            |browser: &mut Browser, events: Vec<egui::Event>, previewing: Option<&'static str>| {
                let mut action = None;
                let mut out = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(map),
                        events,
                        ..Default::default()
                    },
                    |_| action = browser.show(&ctx, previewing, map),
                );
                out.textures_delta.clear();
                (out.platform_output.accesskit_update, action)
            };
        frame(&mut browser, vec![], None);
        let tree = frame(&mut browser, vec![], None).0.unwrap();
        let (_, card) = tree
            .nodes
            .iter()
            .find(|(_, n)| n.label() == Some(first.name))
            .expect("sound card");
        let b = card.bounds().unwrap();
        let at = egui::pos2(((b.x0 + b.x1) / 2.) as f32, ((b.y0 + b.y1) / 2.) as f32);
        let mut previewed = false;
        for _ in 0..2 {
            if let (_, Some(Action::Preview(sound))) =
                frame(&mut browser, vec![egui::Event::PointerMoved(at)], None)
            {
                previewed |= sound.id == first.id;
            }
        }
        assert!(previewed, "hovering a card previews it");
        let away = egui::pos2(880., 600.);
        let mut stopped = false;
        for _ in 0..2 {
            stopped |= matches!(
                frame(
                    &mut browser,
                    vec![egui::Event::PointerMoved(away)],
                    Some(first.id)
                )
                .1,
                Some(Action::Stop)
            );
        }
        assert!(stopped, "leaving the card stops the preview");
        let press = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        frame(
            &mut browser,
            vec![egui::Event::PointerMoved(at), press(true)],
            None,
        );
        let added = frame(&mut browser, vec![press(false)], Some(first.id)).1;
        assert!(
            matches!(added, Some(Action::Add(sound)) if sound.id == first.id),
            "clicking adds it"
        );
        assert!(browser.open, "the drawer stays open for more sounds");
    }

    #[test]
    fn favorites_survive_reopening_and_independent_changes() {
        let temp = tempfile::tempdir().unwrap();
        let mut a = Browser::with_favorites(temp.path().into());
        let mut b = Browser::with_favorites(temp.path().into());
        a.set_favorite("map-swipe", true).unwrap();
        b.set_favorite("confirm", true).unwrap();
        let mut reopened = Browser::with_favorites(temp.path().into());
        assert_eq!(reopened.favorites, HashSet::from(["map-swipe", "confirm"]));
        reopened.set_favorite("map-swipe", false).unwrap();
        assert_eq!(
            Browser::with_favorites(temp.path().into()).favorites,
            HashSet::from(["confirm"])
        );
    }
}
