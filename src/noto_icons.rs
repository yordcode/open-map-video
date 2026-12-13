//! Colour icons for the marker library from Noto Emoji (see docs/licenses/noto-emoji.txt):
//! animals, military symbols, and places, economy and people, packed by scripts/build-noto-icons.py.
use crate::regional_flags::{Picture, render, unpack};
use std::sync::LazyLock;

/// Category the animal icons (and the Phosphor animal glyphs) are listed under.
pub const ANIMALS: &str = "Animals";
const MILITARY: &str = "Military & Conflict";

static ANIMAL_ICONS: LazyLock<Vec<Picture>> = LazyLock::new(|| {
    unpack(include_bytes!("../assets/animal-icons.json.gz"), ANIMALS, "animal")
});
static MILITARY_ICONS: LazyLock<Vec<Picture>> = LazyLock::new(|| {
    unpack(include_bytes!("../assets/military-icons.json.gz"), MILITARY, "military")
});
/// Each row names its category (places, economy, nature, people).
static PLACE_ICONS: LazyLock<Vec<Picture>> = LazyLock::new(|| {
    unpack(include_bytes!("../assets/place-icons.json.gz"), "Places & Buildings", "")
});

pub fn contains(key: &str) -> bool {
    ["animal:", "military:", "noto:"].iter().any(|p| key.starts_with(p))
}

/// Catalogue entries for the bundled Noto icons.
pub fn amenities() -> impl Iterator<Item = &'static crate::amenities::Amenity> {
    ANIMAL_ICONS
        .iter()
        .chain(MILITARY_ICONS.iter())
        .chain(PLACE_ICONS.iter())
        .map(|p| &p.amenity)
}

/// A Noto icon rendered to base64 PNG, once per icon when it is first shown.
pub fn png(key: &str) -> Option<&'static str> {
    let set = if key.starts_with("military:") {
        &MILITARY_ICONS
    } else if key.starts_with("noto:") {
        &PLACE_ICONS
    } else {
        &ANIMAL_ICONS
    };
    render(set, key, 128)
}
