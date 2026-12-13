//! National flags for the marker library: original drawings of Myanmar and Thailand, plus the
//! bundled country flags (`assets/country-flags.json.gz`: `[key, name, svg]` rows).
use std::collections::HashMap;
use std::io::Read;
use std::sync::{LazyLock, Mutex};

pub const MYANMAR: &str = "flag:mm";
pub const THAILAND: &str = "flag:th";

// Union Flag Law §3, with an RGB rendering of the specified Pantone colors.
// https://www.wipo.int/wipolex/en/text/579903
const MYANMAR_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 90 60" width="180" height="120">
<path fill="#ffcd00" d="M0 0h90v20H0z"/>
<path fill="#43b02a" d="M0 20h90v20H0z"/>
<path fill="#ee2737" d="M0 40h90v20H0z"/>
<polygon fill="#fff" points="45,10 49.964,25.279 66.029,25.279 53.032,34.721 57.997,50 45,40.557 32.003,50 36.968,34.721 23.971,25.279 40.036,25.279"/>
</svg>"##;

// Thailand government reference colors, with the 1:1:2:1:1 bands of the Flag Act.
// https://thailand.go.th/page/flag
// https://onab.go.th/th/file/get/file/202110058d46e6524bf558dbe80e85bc8b809013112934.pdf#page=29
const THAILAND_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 90 60" width="180" height="120">
<path fill="#a51931" d="M0 0h90v60H0z"/>
<path fill="#f4f5f8" d="M0 10h90v40H0z"/>
<path fill="#2d2a4a" d="M0 20h90v20H0z"/>
</svg>"##;

pub const FLAGS: &[(&str, &str)] = &[(MYANMAR, MYANMAR_SVG), (THAILAND, THAILAND_SVG)];

pub fn contains(key: &str) -> bool {
    key.starts_with("flag:")
}

/// Category every flag is listed under.
pub const CATEGORY: &str = "Flags & Symbols";

/// One colour picture from a bundled archive (flags, animals).
pub(crate) struct Picture {
    pub amenity: crate::amenities::Amenity,
    svg: String,
}

/// Decodes a gzipped JSON archive of `[key, name, svg]`, `[key, name, svg, tags]` or
/// `[key, name, svg, tags, category]` rows into catalogue entries, under `category` unless the
/// row names its own; `words` join every entry's search tags. Strings live for the whole run.
pub(crate) fn unpack(archive: &[u8], category: &'static str, words: &str) -> Vec<Picture> {
    let mut json = Vec::new();
    flate2::read::GzDecoder::new(archive)
        .read_to_end(&mut json)
        .expect("bundled picture archive");
    let rows: Vec<Vec<String>> = serde_json::from_slice(&json).expect("picture rows");
    rows.into_iter()
        .map(|mut row| {
            let leak = |s: String| -> &'static str { Box::leak(s.into_boxed_str()) };
            let extra = row.get(3).cloned().unwrap_or_default();
            let svg = std::mem::take(&mut row[2]);
            let name = std::mem::take(&mut row[1]);
            let tags = leak(format!("{name} {extra} {words}"));
            let category = row.get_mut(4).map_or(category, |c| leak(std::mem::take(c)));
            Picture {
                amenity: crate::amenities::a(leak(std::mem::take(&mut row[0])), leak(name), category, tags),
                svg,
            }
        })
        .collect()
}

/// A bundled picture rendered `size` px wide to base64 PNG, once, when it is first shown.
pub(crate) fn render(pictures: &'static [Picture], key: &str, size: u32) -> Option<&'static str> {
    // shortcut: rendered pictures are leaked into a cache, bounded by the bundled archives
    static CACHE: LazyLock<Mutex<HashMap<&'static str, &'static str>>> =
        LazyLock::new(Default::default);
    let picture = pictures.iter().find(|p| p.amenity.key == key)?;
    let mut cache = CACHE.lock().ok()?;
    if let Some(png) = cache.get(picture.amenity.key) {
        return Some(png);
    }
    let png: &'static str = Box::leak(
        crate::import::png_base64(picture.svg.as_bytes(), size)
            .ok()?
            .into_boxed_str(),
    );
    cache.insert(picture.amenity.key, png);
    Some(png)
}

/// The bundled country flags, decoded on first use.
static COUNTRIES: LazyLock<Vec<Picture>> = LazyLock::new(|| {
    unpack(
        include_bytes!("../assets/country-flags.json.gz"),
        CATEGORY,
        "flag country national",
    )
});

/// Catalogue entries for the bundled country flags.
pub fn amenities() -> impl Iterator<Item = &'static crate::amenities::Amenity> {
    COUNTRIES.iter().map(|c| &c.amenity)
}

/// A country flag rendered to base64 PNG, once per flag when it is first shown.
pub fn png(key: &str) -> Option<&'static str> {
    render(&COUNTRIES, key, 180)
}

#[cfg(test)]
mod tests {
    #[test]
    fn national_flags_keep_their_proportions_and_colors() {
        use super::*;
        use base64::Engine;
        let pixels = |key| {
            let image = crate::amenities::svg_png(key).unwrap();
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(image)
                .unwrap();
            image::load_from_memory(&bytes).unwrap().to_rgb8()
        };
        let thai = pixels(THAILAND);
        let myanmar = pixels(MYANMAR);
        for flag in [&thai, &myanmar] {
            assert_eq!(flag.dimensions(), (180, 120));
        }
        for (y, color) in [
            (0, [165, 25, 49]),
            (19, [165, 25, 49]),
            (20, [244, 245, 248]),
            (39, [244, 245, 248]),
            (40, [45, 42, 74]),
            (79, [45, 42, 74]),
            (80, [244, 245, 248]),
            (99, [244, 245, 248]),
            (100, [165, 25, 49]),
        ] {
            assert_eq!(thai.get_pixel(10, y).0, color);
        }
        assert_eq!(myanmar.get_pixel(10, 20).0, [255, 205, 0]);
        assert_eq!(myanmar.get_pixel(10, 60).0, [67, 176, 42]);
        assert_eq!(myanmar.get_pixel(10, 100).0, [238, 39, 55]);
        assert_eq!(myanmar.get_pixel(90, 60).0, [255; 3]);
    }
}
