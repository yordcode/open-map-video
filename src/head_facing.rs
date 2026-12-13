//! Which way a head icon's artwork points, found from its shape, so library and custom heads
//! can turn their nose (not their side) along the line.
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

/// Opaque pixels of an icon as (x, y) with y down.
type Mask = Vec<(f32, f32)>;

/// Coverage of a Phosphor glyph, drawn at about 96 px.
fn glyph_mask(text: &str) -> Option<Mask> {
    use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
    static FONT: LazyLock<Option<FontRef<'static>>> = LazyLock::new(|| {
        FontRef::try_from_slice(include_bytes!("../assets/fonts/Phosphor.ttf")).ok()
    });
    let font = FONT.as_ref()?;
    let ch = text.chars().next()?;
    let glyph = font.as_scaled(PxScale::from(96.0)).scaled_glyph(ch);
    let outlined = font.outline_glyph(glyph)?;
    let mut out = vec![];
    outlined.draw(|x, y, c| {
        if c > 0.4 {
            out.push((x as f32, y as f32));
        }
    });
    (!out.is_empty()).then_some(out)
}

/// A Phosphor glyph as a white base64 PNG (about 128 px), made once per glyph so glyph heads can
/// be flipped and tinted like images.
pub(crate) fn glyph_png(text: &str) -> Option<&'static str> {
    use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
    use base64::Engine;
    static FONT: LazyLock<Option<FontRef<'static>>> = LazyLock::new(|| {
        FontRef::try_from_slice(include_bytes!("../assets/fonts/Phosphor.ttf")).ok()
    });
    // Leaked once per glyph the font really has, so at most the font's icon count, whatever
    // keys a project file holds.
    static CACHE: LazyLock<Mutex<HashMap<char, &'static str>>> = LazyLock::new(Default::default);
    let ch = text.chars().next()?;
    if let Some(png) = CACHE.lock().ok()?.get(&ch) {
        return Some(png);
    }
    let font = FONT.as_ref()?;
    if font.glyph_id(ch).0 == 0 {
        return None;
    }
    let outlined = font.outline_glyph(font.as_scaled(PxScale::from(128.0)).scaled_glyph(ch))?;
    let b = outlined.px_bounds();
    let (w, h) = (b.width().ceil() as u32, b.height().ceil() as u32);
    if w == 0 || h == 0 {
        return None;
    }
    let mut img = image::RgbaImage::new(w, h);
    outlined.draw(|x, y, c| {
        if x < w && y < h {
            img.put_pixel(x, y, image::Rgba([255, 255, 255, (c.clamp(0.0, 1.0) * 255.0) as u8]));
        }
    });
    let mut bytes = std::io::Cursor::new(vec![]);
    img.write_to(&mut bytes, image::ImageFormat::Png).ok()?;
    let png: &'static str = Box::leak(
        base64::engine::general_purpose::STANDARD
            .encode(bytes.into_inner())
            .into_boxed_str(),
    );
    CACHE.lock().ok()?.insert(ch, png);
    Some(png)
}

/// Opaque pixels of a base64 PNG.
fn image_mask(png_base64: &str) -> Option<Mask> {
    use base64::Engine;
    let bytes = base64::engine::general_purpose::STANDARD.decode(png_base64).ok()?;
    let img = image::load_from_memory(&bytes).ok()?.to_rgba8();
    let out: Mask = img
        .enumerate_pixels()
        .filter(|(_, _, p)| p[3] > 100)
        .map(|(x, y, _)| (x as f32, y as f32))
        .collect();
    (!out.is_empty()).then_some(out)
}

/// Extent of `mask` along the unit direction at `deg` (clockwise from right): (min, max).
fn extent(mask: &[(f32, f32)], deg: f32) -> (f32, f32) {
    let (sin, cos) = deg.to_radians().sin_cos();
    mask.iter()
        .map(|p| p.0 * cos + p.1 * sin)
        .fold((f32::MAX, f32::MIN), |(a, b), t| (a.min(t), b.max(t)))
}

/// Width (across `deg`) of the outermost 15 % of the art towards `deg`.
fn tip_width(mask: &[(f32, f32)], deg: f32) -> f32 {
    let (lo, hi) = extent(mask, deg);
    let edge = hi - (hi - lo) * 0.15;
    let (sin, cos) = deg.to_radians().sin_cos();
    let (a, b) = mask
        .iter()
        .filter(|p| p.0 * cos + p.1 * sin >= edge)
        .map(|p| -p.0 * sin + p.1 * cos)
        .fold((f32::MAX, f32::MIN), |(a, b), t| (a.min(t), b.max(t)));
    (b - a).max(0.0)
}

/// Share of the art that lands on itself when mirrored across the line through its centre
/// running at `deg`; vehicles seen from above mirror across the way they travel.
fn symmetry(mask: &[(f32, f32)], deg: f32) -> f32 {
    let n = mask.len() as f32;
    let (cx, cy) = mask.iter().fold((0.0, 0.0), |a, p| (a.0 + p.0 / n, a.1 + p.1 / n));
    let cell = |x: f32, y: f32| ((x / 3.0).round() as i32, (y / 3.0).round() as i32);
    let set: std::collections::HashSet<_> = mask.iter().map(|p| cell(p.0, p.1)).collect();
    let (sin, cos) = deg.to_radians().sin_cos();
    let hits = mask
        .iter()
        .filter(|p| {
            let (dx, dy) = (p.0 - cx, p.1 - cy);
            let along = dx * cos + dy * sin;
            let across = -dx * sin + dy * cos;
            // mirror: keep along, negate across
            let (mx, my) = (along * cos + across * sin, along * sin - across * cos);
            set.contains(&cell(cx + mx, cy + my))
        })
        .count();
    hits as f32 / n
}

/// Degrees clockwise from right that the art points (a multiple of 45). Wide art travels
/// sideways, tall art up or down, and square art along its mirror axis; the nose is the narrower
/// end. With no clear nose, sideways art faces right and upright art faces up.
pub(crate) fn detect(mask: &[(f32, f32)]) -> f32 {
    let (x0, x1) = extent(mask, 0.0);
    let (y0, y1) = extent(mask, 90.0);
    let aspect = (x1 - x0) / (y1 - y0).max(1.0);
    let axis = if aspect > 1.25 {
        0.0
    } else if aspect < 0.8 {
        -90.0
    } else {
        [-90.0, 0.0, -45.0, 45.0]
            .into_iter()
            .map(|d| (symmetry(mask, d), d))
            .fold((-1.0, -90.0), |b, s| if s.0 > b.0 + 0.02 { s } else { b })
            .1
    };
    // forward along the axis: right, up, or up-right / down-right for the diagonals
    let (fwd, back) = (axis, axis + 180.0);
    let (wf, wb) = (tip_width(mask, fwd), tip_width(mask, back));
    let deg = if wb < wf * 0.85 { back } else { fwd };
    (deg + 180.0).rem_euclid(360.0) - 180.0
}

/// The art's facing for a head image or glyph, detected once per icon.
pub(crate) fn facing(key: &str, image: Option<&str>) -> f32 {
    use std::hash::{Hash, Hasher};
    // per thread, so painting a head each frame neither allocates nor locks
    thread_local! {
        static CACHE: std::cell::RefCell<HashMap<u64, f32>> = Default::default();
    }
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    match image {
        // the length and the tail tell images apart without hashing megabytes each frame
        Some(png) => (png.len(), png.get(png.len().saturating_sub(48)..)).hash(&mut hasher),
        None => key.hash(&mut hasher),
    }
    let cache_key = hasher.finish();
    if let Some(f) = CACHE.with_borrow(|c| c.get(&cache_key).copied()) {
        return f;
    }
    let mask = match image {
        Some(png) => image_mask(png),
        None => glyph_mask(key),
    };
    let f = mask.map_or(0.0, |m| detect(&m));
    CACHE.with_borrow_mut(|c| c.insert(cache_key, f));
    f
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Opaque pixels of a polygon (convex, clockwise or not) on a 100 px grid.
    fn shape(poly: &[(f32, f32)]) -> Mask {
        let inside = |x: f32, y: f32| {
            let mut c = false;
            for k in 0..poly.len() {
                let (a, b) = (poly[k], poly[(k + 1) % poly.len()]);
                if (a.1 > y) != (b.1 > y) && x < a.0 + (y - a.1) / (b.1 - a.1) * (b.0 - a.0) {
                    c = !c;
                }
            }
            c
        };
        (0..100)
            .flat_map(|y| (0..100).map(move |x| (x as f32, y as f32)))
            .filter(|p| inside(p.0, p.1))
            .collect()
    }

    #[test]
    fn detects_the_nose_of_simple_shapes() {
        // a dart: point on the right, wide tail on the left
        assert_eq!(detect(&shape(&[(90., 50.), (10., 20.), (25., 50.), (10., 80.)])), 0.0);
        // the same dart pointing up
        assert_eq!(detect(&shape(&[(50., 10.), (80., 90.), (50., 75.), (20., 90.)])), -90.0);
        // a lorry from the side: low cab on the left, tall box on the right
        let lorry = shape(&[(5., 60.), (25., 45.), (35., 45.), (35., 30.), (95., 30.), (95., 75.), (5., 75.)]);
        assert_eq!(detect(&lorry).abs(), 180.0, "faces left");
        // a plain wide box has no nose and faces right
        assert_eq!(detect(&shape(&[(5., 30.), (95., 30.), (95., 70.), (5., 70.)])), 0.0);
    }

    #[test]
    fn library_airplanes_are_detected_nose_first() {
        assert_eq!(facing("\u{E002}", None), -90.0, "Phosphor airplane points up");
        assert!(glyph_png("\u{E002}").is_some(), "glyphs become images for flipping");
        assert!(glyph_png("not a glyph key").is_none(), "only real glyphs are cached");
    }
}
