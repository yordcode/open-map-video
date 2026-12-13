//! Bundled Myanmar and Thailand place names for map search and scene generation.
use crate::project::AtlasLabels;
use std::sync::LazyLock;

pub(crate) const SOURCE: &str =
    "https://www.naturalearthdata.com/downloads/10m-cultural-vectors/10m-populated-places/";

struct Entry {
    name: String,
    point: [f64; 2],
    local: Option<String>,
    bilingual: Option<String>,
    population: i64,
}

static PLACES: LazyLock<Vec<Entry>> = LazyLock::new(|| {
    type Record = (String, String, f64, f64, Vec<String>, i64);
    let rows: Vec<Record> = serde_json::from_str(include_str!("../assets/regional-places.json"))
        .expect("bundled place catalogue must be valid JSON");
    rows.into_iter()
        .map(|(name, country_code, lon, lat, aliases, population)| {
            let script = if country_code == "TH" {
                '\u{0e00}'..='\u{0e7f}'
            } else {
                '\u{1000}'..='\u{109f}'
            };
            let local = aliases
                .iter()
                .find(|alias| alias.chars().any(|c| script.contains(&c)))
                .cloned();
            let bilingual = local.as_ref().map(|local| format!("{local} | {name}"));
            Entry {
                name,
                point: [lon, lat],
                population,
                local,
                bilingual,
            }
        })
        .collect()
});

pub(crate) fn label_places(
    language: AtlasLabels,
) -> impl Iterator<Item = (&'static str, [f64; 2])> {
    static ORDER: LazyLock<Vec<&Entry>> = LazyLock::new(|| {
        let mut entries: Vec<_> = PLACES.iter().collect();
        entries.sort_by_key(|entry| std::cmp::Reverse(entry.population));
        entries
    });
    ORDER.iter().map(move |entry| {
        let label = match language {
            AtlasLabels::English => &entry.name,
            AtlasLabels::Local => entry.local.as_ref().unwrap_or(&entry.name),
            AtlasLabels::Bilingual => entry.bilingual.as_ref().unwrap_or(&entry.name),
        };
        (label.as_str(), entry.point)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn regional_labels_use_both_local_scripts_and_fall_back_to_english() {
        for name in ["เชียงใหม่", "ရန်ကုန်"] {
            assert!(label_places(AtlasLabels::Local).any(|(label, _)| label == name));
            assert!(
                label_places(AtlasLabels::Bilingual)
                    .any(|(label, _)| label.starts_with(name) && label.contains(" | "))
            );
        }
        let untranslated = PLACES.iter().find(|entry| entry.local.is_none()).unwrap();
        assert!(
            label_places(AtlasLabels::Local).any(|(label, point)| {
                point == untranslated.point && label == untranslated.name
            })
        );
    }
}
