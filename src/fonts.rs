//! Fonts installed on this computer, for text boxes. A project stores only the family name; the editor and the
//! export both load the same faces, so text looks the same in both. A family that is not installed falls back
//! to the app's bundled font.
use crate::project::{Layer, Project};
use eframe::egui::{FontData, FontDefinitions, FontFamily};
use std::sync::{Arc, LazyLock};

// shortcut: scanned once per run (fonts installed while the app is open show up after a restart)
static DB: LazyLock<fontdb::Database> = LazyLock::new(|| {
    let mut db = fontdb::Database::new();
    db.load_system_fonts();
    db
});

/// Installed font families, sorted and without duplicates, for the picker.
pub fn families() -> Vec<String> {
    let mut v: Vec<String> = DB
        .faces()
        .filter_map(|f| f.families.first().map(|(n, _)| n.clone()))
        .filter(|n| !n.starts_with('.'))
        .collect();
    v.sort_by_key(|n| n.to_lowercase());
    v.dedup();
    v
}

/// egui family name for an installed family at a weight: the plain name at 400, "Name@700" otherwise.
pub fn family_key(family: &str, weight: u16) -> String {
    if weight == 400 {
        family.to_string()
    } else {
        format!("{family}@{weight}")
    }
}

/// The face of `family` closest to `weight`: file bytes and face index inside the file.
fn face(family: &str, weight: u16) -> Option<(Vec<u8>, u32)> {
    let q = fontdb::Query {
        families: &[fontdb::Family::Name(family)],
        weight: fontdb::Weight(weight),
        ..Default::default()
    };
    let id = DB.query(&q)?;
    DB.with_face_data(id, |data, index| (data.to_vec(), index))
}

/// Installed families and weights the project's text uses.
pub fn used(p: &Project) -> Vec<(String, u16)> {
    let mut v: Vec<(String, u16)> = p
        .layers
        .iter()
        .filter_map(|l| match l {
            Layer::Template { content, .. }
                if content.variant == crate::templates::Variant::Rolling =>
            {
                Some((content.roll.font.clone(), content.roll.weight))
            }
            Layer::Title {
                font, text_style, ..
            } => Some((font.clone(), text_style.weight)),
            Layer::Callout { text_style: t, .. }
            | Layer::Chart { text_style: t, .. }
            | Layer::Popup { text_style: t, .. }
            | Layer::Marker { label_style: t, .. } => Some((t.font.clone(), t.weight)),
            Layer::Region(r) => Some((r.text_style.font.clone(), r.text_style.weight)),
            Layer::TextFx { text_style: t, .. } => Some((t.font.clone(), t.weight)),
            _ => None,
        })
        .filter(|(f, _)| !f.is_empty())
        .collect();
    for layer in &p.layers {
        let Layer::Template { content, .. } = layer else {
            continue;
        };
        use crate::templates::Variant;
        let font = match content.variant {
            Variant::Metric | Variant::Comments => {
                v.push(("Arial".into(), 700));
                continue;
            }
            Variant::Newspaper => {
                v.extend([("Georgia".into(), 400), ("Georgia".into(), 700)]);
                continue;
            }
            Variant::Intro => {
                v.extend([("Arial".into(), 400), ("Arial".into(), 700)]);
                continue;
            }
            Variant::SocialProfile => content.profile.as_ref().map(|c| &c.font),
            Variant::PhoneChat => content.phone_chat.as_ref().map(|c| &c.font),
            Variant::Demographics => content.demographics.as_ref().map(|d| &d.font),
            Variant::Money => continue,
            Variant::Rolling => continue,
            Variant::Subscribe => content.subscription().map(|c| &c.font),
            Variant::CompactNotification | Variant::PhoneNotification => {
                content.notification.as_ref().map(|n| &n.font)
            }
            Variant::Search => content.search.as_ref().map(|s| &s.font),
            Variant::Follow => content.follow.as_ref().map(|f| &f.font),
            Variant::NewspaperHighlight => {
                v.extend([
                    ("Georgia".into(), 400),
                    ("Georgia".into(), 700),
                    ("Arial".into(), 400),
                    ("Arial".into(), 700),
                ]);
                continue;
            }
            Variant::Clippings => {
                if let Some(n) = &content.clippings {
                    v.extend([
                        (n.headline_font.clone(), 700),
                        (n.body_font.clone(), 400),
                        ("Georgia".into(), 700),
                        ("Arial".into(), 400),
                    ]);
                }
                continue;
            }
            Variant::History => {
                v.extend([
                    ("Georgia".into(), 700),
                    ("Arial".into(), 400),
                    ("Dancing Script".into(), 400),
                ]);
                continue;
            }
            Variant::Website => content.website.as_ref().map(|b| &b.font),
            Variant::Facebook => content.facebook.as_ref().map(|p| &p.font),
        };
        if let Some(font) = font {
            for weight in [400, 700] {
                if !font.is_empty() {
                    v.push((font.clone(), weight));
                }
                v.push(("Arial".into(), weight));
            }
        }
    }
    v.sort();
    v.dedup();
    v
}

/// The app's bundled fonts plus each named family that is installed, registered as `FontFamily::Name(family)`
/// with the bundled fonts behind it for missing glyphs.
pub fn definitions(families: &[(String, u16)]) -> FontDefinitions {
    let mut f = crate::theme::fonts();
    let base = f
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    for (name, weight) in families {
        if let Some((bytes, index)) = face(name, *weight) {
            let mut data = FontData::from_owned(bytes);
            data.index = index;
            let fam = family_key(name, *weight);
            let key = format!("system:{fam}");
            f.font_data.insert(key.clone(), Arc::new(data));
            f.families.insert(
                FontFamily::Name(fam.as_str().into()),
                std::iter::once(key).chain(base.iter().cloned()).collect(),
            );
        }
    }
    f
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_fonts_cover_thai_and_burmese_samples() {
        let context = eframe::egui::Context::default();
        context.set_fonts(definitions(&[]));
        let mut output = context.run_ui(Default::default(), |ui| {
            ui.fonts_mut(|fonts| {
                let font = eframe::egui::FontId::proportional(18.);
                assert!(fonts.has_glyphs(&font, "ติดตามแล้ว"));
                assert!(fonts.has_glyphs(&font, "စာရင်းသွင်းပြီး"));
            });
        });
        output.textures_delta.clear();
    }

    /// Needs the Mac's own fonts, so it runs only on request.
    #[test]
    #[ignore]
    fn finds_and_loads_a_system_font() {
        let all = families();
        assert!(all.len() > 20, "{} families", all.len());
        let pick = all
            .iter()
            .find(|f| *f == "Helvetica" || *f == "Arial" || *f == "Georgia")
            .expect("a common font")
            .clone();
        let defs = definitions(&[(pick.clone(), 400), (pick.clone(), 700)]);
        assert!(
            defs.families
                .contains_key(&FontFamily::Name(pick.as_str().into()))
        );
        assert!(
            defs.families
                .contains_key(&FontFamily::Name(family_key(&pick, 700).as_str().into())),
            "bold registered separately"
        );
        let missing = definitions(&[("No Such Font 123".into(), 400)]);
        assert!(
            !missing
                .families
                .contains_key(&FontFamily::Name("No Such Font 123".into())),
            "missing fonts are skipped"
        );
    }
}
