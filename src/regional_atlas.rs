//! Native, bundled Natural Earth basemap shared by the preview and export.
use crate::geo::{TileId, View, to_world};
use crate::project::{AtlasLabels, MapStyle};
use egui::{Align2, Color32, ColorImage, FontId, Painter, Pos2, Rect, Stroke as EguiStroke, vec2};
use flate2::read::GzDecoder;
use resvg::tiny_skia::{FillRule, Paint, Path, PathBuilder, Pixmap, Stroke, Transform};
use serde::Deserialize;
use std::{collections::HashMap, io::Read, sync::LazyLock};

pub(crate) const COUNTRIES: &str = "bundled:sat-countries";
pub(crate) const STATES: &str = "bundled:sat-states";
pub(crate) const HIGHWAYS: &str = "bundled:sat-roads";
const SATELLITE: &str = "bundled:blue-marble";
const LIGHT: &str = "bundled:regional-light";
const DARK: &str = "bundled:regional-dark";
const WATERWAYS: &str = "bundled:regional-waterways";
const DETAILED: &str = "bundled:regional-detailed";
const ROAD_BUCKET_ZOOM: u8 = 6;
const SIDE: u32 = 256;
const SUBDIVISION_ZOOM: u8 = 7;
pub(crate) const MAX_ZOOM: u8 = 12;
pub(crate) const CREDIT: &str = "Bundled map: Natural Earth";

#[derive(Deserialize)]
struct Geography {
    land: Vec<Vec<Vec<[f64; 2]>>>,
    lakes: Vec<Vec<Vec<[f64; 2]>>>,
    rivers: Vec<Vec<[f64; 2]>>,
}

struct Atlas {
    land: Vec<Path>,
    lakes: Vec<Path>,
    rivers: Vec<Path>,
    subdivisions: Vec<Path>,
}

fn path(rings: impl IntoIterator<Item = Vec<[f64; 2]>>, closed: bool) -> Option<Path> {
    let mut path = PathBuilder::new();
    for ring in rings {
        let mut points = ring.into_iter().map(to_world);
        let Some([x, y]) = points.next() else {
            continue;
        };
        path.move_to(x as f32, y as f32);
        for [x, y] in points {
            path.line_to(x as f32, y as f32);
        }
        if closed {
            path.close();
        }
    }
    path.finish()
}

fn boundary_paths(level: u8) -> Vec<Path> {
    let mut borders = Vec::new();
    for (iso, _) in crate::map_services::BOUNDARY_COUNTRIES {
        if level > crate::regional_boundaries::max_level(iso) {
            continue;
        }
        let (_, features) =
            crate::regional_boundaries::load(iso, level).expect("bundled boundaries");
        for feature in features {
            let geometry = &feature.geojson["geometry"];
            if geometry["type"] == "MultiPolygon" {
                let polygons = serde_json::from_value::<Vec<Vec<Vec<[f64; 2]>>>>(
                    geometry["coordinates"].clone(),
                )
                .expect("bundled boundary multipolygon");
                borders.extend(polygons.into_iter().filter_map(|rings| path(rings, true)));
            } else {
                let rings =
                    serde_json::from_value::<Vec<Vec<[f64; 2]>>>(geometry["coordinates"].clone())
                        .expect("bundled boundary polygon");
                borders.extend(path(rings, true));
            }
        }
    }
    borders
}

static ATLAS: LazyLock<Atlas> = LazyLock::new(|| {
    let reader = GzDecoder::new(include_bytes!("../assets/regional-atlas.json.gz").as_slice());
    let data: Geography = serde_json::from_reader(reader).expect("bundled atlas geometry is valid");
    Atlas {
        land: data
            .land
            .into_iter()
            .filter_map(|rings| path(rings, true))
            .collect(),
        lakes: data
            .lakes
            .into_iter()
            .filter_map(|rings| path(rings, true))
            .collect(),
        rivers: data
            .rivers
            .into_iter()
            .filter_map(|line| path([line], false))
            .collect(),

        subdivisions: boundary_paths(1),
    }
});

fn world_lines(bytes: &[u8]) -> Vec<Path> {
    let lines: Vec<Vec<[f64; 2]>> = serde_json::from_reader(GzDecoder::new(bytes))
        .expect("bundled Natural Earth lines");
    lines.into_iter().filter_map(|line| path([line], false)).collect()
}

static COUNTRY_LINES: LazyLock<Vec<Path>> = LazyLock::new(|| boundary_paths(0));
static STATE_LINES: LazyLock<Vec<Path>> =
    LazyLock::new(|| world_lines(include_bytes!("../assets/world-states.json.gz")));
static ROAD_LINES: LazyLock<Vec<Path>> =
    LazyLock::new(|| world_lines(include_bytes!("../assets/world-roads.json.gz")));

type RoadBuckets = HashMap<[u32; 2], [Vec<usize>; 2]>;

struct Roads {
    paths: [Vec<Path>; 2],
    buckets: RoadBuckets,
}

static ROADS: LazyLock<Roads> = LazyLock::new(|| {
    let mut json = Vec::new();
    GzDecoder::new(include_bytes!("../assets/regional-road-map.json.gz").as_slice())
        .read_to_end(&mut json)
        .expect("bundled road linework decompresses");
    let lines: [Vec<Vec<[f64; 2]>>; 2] =
        serde_json::from_slice(&json).expect("bundled road linework is valid");
    drop(json);
    let paths: [Vec<Path>; 2] = lines.map(|layer| {
        layer
            .into_iter()
            .filter_map(|line| path([line], false))
            .collect()
    });
    let mut buckets = RoadBuckets::new();
    let scale = (1_u32 << ROAD_BUCKET_ZOOM) as f32;
    let pad = 2. / ((1_u32 << SUBDIVISION_ZOOM) as f32 * SIDE as f32);
    for (layer, paths) in paths.iter().enumerate() {
        for (index, shape) in paths.iter().enumerate() {
            let b = shape.bounds();
            let bucket = |position: f32| (position * scale) as u32;
            for x in bucket(b.left() - pad)..=bucket(b.right() + pad) {
                for y in bucket(b.top() - pad)..=bucket(b.bottom() + pad) {
                    buckets.entry([x, y]).or_default()[layer].push(index);
                }
            }
        }
    }
    Roads { paths, buckets }
});

pub(crate) fn has_roads(style: MapStyle) -> bool {
    style == MapStyle::Detailed
}

pub(crate) const ROAD_CREDIT: &str = "Roads © OpenStreetMap contributors (ODbL)";

pub(crate) const STYLES: [MapStyle; 12] = [
    MapStyle::Light,
    MapStyle::Dark,
    MapStyle::Sand,
    MapStyle::Slate,
    MapStyle::Sage,
    MapStyle::Ink,
    MapStyle::Night,
    MapStyle::Blueprint,
    MapStyle::Rose,
    MapStyle::Ocean,
    MapStyle::Waterways,
    MapStyle::Detailed,
];

pub(crate) fn effective_style(style: MapStyle) -> MapStyle {
    if STYLES.contains(&style) || style.streams_online() {
        style
    } else {
        MapStyle::Light
    }
}

pub(crate) fn thumbnail_tile(style: MapStyle) -> crate::tiles::TileKey {
    // The same Gulf of Thailand tile is shown across the entire atlas palette.
    let z = 7;
    let scale = f64::from(1_u32 << z);
    let [x, y] = to_world([100.5, 13.5]).map(|axis| (axis * scale) as u32);
    crate::tiles::TileKey {
        url: url(style),
        id: TileId { x, y, z },
    }
}

pub(crate) fn url(style: MapStyle) -> &'static str {
    match style {
        MapStyle::Dark => DARK,
        MapStyle::Waterways => WATERWAYS,
        MapStyle::Satellite => SATELLITE,
        MapStyle::Detailed | MapStyle::Streets => DETAILED,
        _ => LIGHT,
    }
}

/// `url` with country and district borders and roads optionally left out. The choice is part of
/// the tile key, so each version caches separately.
pub(crate) fn url_with(style: MapStyle, borders: bool, roads: bool) -> &'static str {
    let base = url(style);
    let roads = roads || style == MapStyle::Streets;
    if base == SATELLITE || (borders && roads) {
        return base;
    }
    type Keys = HashMap<(&'static str, bool, bool), &'static str>;
    static KEYS: LazyLock<std::sync::Mutex<Keys>> = LazyLock::new(Default::default);
    let mut keys = KEYS.lock().unwrap_or_else(|e| e.into_inner());
    // shortcut: at most 4 bases x 3 flag sets are ever leaked
    keys.entry((base, borders, roads)).or_insert_with(|| {
        let flags = format!("{}{}", if borders { "" } else { "nb" }, if roads { "" } else { "nr" });
        Box::leak(format!("{base}#{flags}").into_boxed_str())
    })
}

// NASA Blue Marble is equirectangular. Sample Web Mercator pixel centres, wrapping
// the interpolation at the date line. Only the local tile worker needs this image.
pub(crate) fn satellite(id: TileId) -> ColorImage {
    use std::f64::consts::PI;
    static WORLD: LazyLock<image::RgbImage> = LazyLock::new(|| {
        image::load_from_memory(include_bytes!("../assets/blue-marble-2004-01.jpg"))
            .expect("bundled Blue Marble").into_rgb8()
    });
    let (w, h) = WORLD.dimensions();
    let span = f64::from(SIDE) * 2f64.powi(id.z.into());
    let mut pixels = Vec::with_capacity((SIDE * SIDE) as usize);
    for row in 0..SIDE {
        let v = (f64::from(id.y * SIDE + row) + 0.5) / span;
        let lat = (PI * (1. - 2. * v)).sinh().atan();
        let y = (0.5 - lat / PI) * f64::from(h) - 0.5;
        for col in 0..SIDE {
            let u = (f64::from(id.x * SIDE + col) + 0.5) / span;
            let x = (u * f64::from(w) - 0.5).rem_euclid(f64::from(w));
            let sample = |j| {
                let pixel = |i| {
                    let [r, g, b] = WORLD.get_pixel(i, j).0;
                    Color32::from_rgb(r, g, b)
                };
                pixel(x as u32).lerp_to_gamma(pixel((x as u32 + 1) % w), x.fract() as f32)
            };
            pixels.push(sample(y as u32).lerp_to_gamma(sample(y as u32 + 1), y.fract() as f32));
        }
    }
    ColorImage::new([SIDE as usize; 2], pixels)
}

pub(crate) fn render(key: crate::tiles::TileKey) -> Option<ColorImage> {
    if key.url == SATELLITE {
        return Some(satellite(key.id));
    }
    let (base, flags) = key.url.split_once('#').unwrap_or((key.url, ""));
    let (borders, roads) = (!flags.contains("nb"), !flags.contains("nr"));
    let [water, land, river, subdivision, boundary] = match base {
        COUNTRIES | STATES | HIGHWAYS => [[0; 3]; 5],
        LIGHT | DETAILED => [
            [168, 202, 215],
            [233, 233, 213],
            [106, 151, 169],
            [169, 155, 131],
            [111, 120, 101],
        ],
        DARK => [
            [24, 40, 53],
            [54, 66, 63],
            [57, 91, 107],
            [90, 101, 86],
            [125, 142, 132],
        ],
        WATERWAYS => [
            [139, 194, 218],
            [240, 240, 221],
            [49, 131, 174],
            [171, 156, 127],
            [102, 115, 100],
        ],
        _ => return None,
    };
    let TileId { x, y, z } = key.id;
    let scale = (1_u32 << z) as f32;
    let size = SIDE as f32;
    let transform = Transform::from_row(
        scale * size,
        0.,
        0.,
        scale * size,
        -(x as f32) * size,
        -(y as f32) * size,
    );
    let pad = 2. / (scale * size);
    let bounds = [
        (x as f32) / scale - pad,
        (y as f32) / scale - pad,
        (x + 1) as f32 / scale + pad,
        (y + 1) as f32 / scale + pad,
    ];
    let intersects = |shape: &Path| {
        let b = shape.bounds();
        b.left() <= bounds[2]
            && b.right() >= bounds[0]
            && b.top() <= bounds[3]
            && b.bottom() >= bounds[1]
    };
    let mut pixmap = Pixmap::new(SIDE, SIDE)?;
    let mut paint = Paint::default();
    let overlay = matches!(base, COUNTRIES | STATES | HIGHWAYS);
    if !overlay {
        let [r, g, b] = water;
        pixmap.fill(resvg::tiny_skia::Color::from_rgba8(r, g, b, 255));
        for (shapes, color) in [(&ATLAS.land, land), (&ATLAS.lakes, water)] {
            let [r, g, b] = color;
            paint.set_color_rgba8(r, g, b, 255);
            for shape in shapes.iter().filter(|shape| intersects(shape)) {
                pixmap.fill_path(shape, &paint, FillRule::EvenOdd, transform, None);
            }
        }
    }
    if roads && matches!(base, DETAILED | HIGHWAYS) && z >= SUBDIVISION_ZOOM {
        let shift = z - ROAD_BUCKET_ZOOM;
        if let Some(bucket) = ROADS.buckets.get(&[x >> shift, y >> shift]) {
            for (layer, color, width) in [(1, [192, 156, 108], 0.75), (0, [177, 115, 67], 1.2)] {
                if layer == 1 && z < 9 {
                    continue;
                }
                let [r, g, b] = color;
                paint.set_color_rgba8(r, g, b, 255);
                let stroke = Stroke {
                    width,
                    ..Default::default()
                };
                for shape in bucket[layer]
                    .iter()
                    .map(|&i| &ROADS.paths[layer][i])
                    .filter(|shape| intersects(shape))
                {
                    if let Some(projected) = shape.clone().transform(transform) {
                        pixmap.stroke_path(
                            &projected,
                            &paint,
                            &stroke,
                            Transform::identity(),
                            None,
                        );
                    }
                }
            }
        }
    }
    if overlay {
        let (lines, color, width) = match base {
            COUNTRIES => (&*COUNTRY_LINES, [255, 255, 255], 1.4),
            STATES => (&*STATE_LINES, [205, 225, 240], 0.85),
            _ => (&*ROAD_LINES, [255, 197, 95], 1.0),
        };
        for shape in lines.iter().filter(|shape| intersects(shape)) {
            if let Some(projected) = shape.clone().transform(transform) {
                for ([r, g, b], width, alpha) in [([20, 27, 35], width + 1.3, 145), (color, width, 245)] {
                    paint.set_color_rgba8(r, g, b, alpha);
                    pixmap.stroke_path(&projected, &paint, &Stroke { width, ..Default::default() },
                        Transform::identity(), None);
                }
            }
        }
        return Some(ColorImage::from_rgba_premultiplied([SIDE as usize; 2], pixmap.data()));
    }
    let subdivisions = if borders && z >= SUBDIVISION_ZOOM {
        ATLAS.subdivisions.as_slice()
    } else {
        &[]
    };
    for (shapes, color, width) in [
        (
            ATLAS.rivers.as_slice(),
            river,
            if base == WATERWAYS { 1.45 } else { 0.9 },
        ),
        (subdivisions, subdivision, 0.85),
        (
            if borders { COUNTRY_LINES.as_slice() } else { &[] },
            boundary,
            1.25,
        ),
    ] {
        let [r, g, b] = color;
        paint.set_color_rgba8(r, g, b, 255);
        let stroke = Stroke {
            width,
            ..Default::default()
        };
        for shape in shapes.iter().filter(|shape| intersects(shape)) {
            if let Some(projected) = shape.clone().transform(transform) {
                pixmap.stroke_path(&projected, &paint, &stroke, Transform::identity(), None);
            }
        }
    }
    Some(ColorImage::from_rgba_unmultiplied(
        [SIDE as usize; 2],
        pixmap.data(),
    ))
}

/// Rasterize the bundled coastline and lake polygons onto an unwrapped scan grid.
pub(crate) fn water_mask(
    grid: crate::water::Grid,
    river_width: Option<f32>,
    cancel: &std::sync::atomic::AtomicBool,
) -> anyhow::Result<crate::water::Mask> {
    use anyhow::{Context, ensure};
    use std::sync::atomic::Ordering;

    ensure!(grid.valid(), "Invalid water grid");
    ensure!(!cancel.load(Ordering::Relaxed), "Water scan cancelled");
    let [width, height] = grid.size;
    let mut pixmap = Pixmap::new(width as u32, height as u32).context("Invalid water mask size")?;
    pixmap.fill(resvg::tiny_skia::Color::WHITE);
    let min = grid.min;
    let max = [min[0] + grid.span[0], min[1] + grid.span[1]];
    let [sx, sy] = [width as f64 / grid.span[0], height as f64 / grid.span[1]];
    let mut paint = Paint {
        anti_alias: false,
        ..Default::default()
    };
    for (shapes, color) in [
        (&ATLAS.land, resvg::tiny_skia::Color::BLACK),
        (&ATLAS.lakes, resvg::tiny_skia::Color::WHITE),
    ] {
        paint.set_color(color);
        for copy in min[0].floor() as i32..=max[0].floor() as i32 {
            let offset = f64::from(copy);
            let transform = Transform::from_row(
                sx as f32,
                0.,
                0.,
                sy as f32,
                ((offset - min[0]) * sx) as f32,
                (-min[1] * sy) as f32,
            );
            for shape in shapes {
                ensure!(!cancel.load(Ordering::Relaxed), "Water scan cancelled");
                let bounds = shape.bounds();
                if f64::from(bounds.left()) + offset > max[0]
                    || f64::from(bounds.right()) + offset < min[0]
                    || f64::from(bounds.top()) > max[1]
                    || f64::from(bounds.bottom()) < min[1]
                {
                    continue;
                }
                pixmap.fill_path(shape, &paint, FillRule::EvenOdd, transform, None);
            }
        }
    }
    if let Some(width) = river_width {
        ensure!(
            width.is_finite() && (20.0..=2000.0).contains(&width),
            "Invalid bundled river width"
        );
        let latitude = crate::geo::to_lonlat([0., min[1] + grid.span[1] * 0.5])[1];
        let metres =
            std::f64::consts::TAU * crate::geo::EARTH_RADIUS_METRES * latitude.to_radians().cos();
        let width = f64::from(width) / metres;
        let pad = width * 0.5;
        let stroke = Stroke {
            width: width as f32,
            line_cap: resvg::tiny_skia::LineCap::Round,
            line_join: resvg::tiny_skia::LineJoin::Round,
            ..Default::default()
        };
        paint.set_color(resvg::tiny_skia::Color::WHITE);
        for copy in (min[0] - pad).floor() as i32..=(max[0] + pad).floor() as i32 {
            let offset = f64::from(copy);
            let transform = Transform::from_row(
                sx as f32,
                0.,
                0.,
                sy as f32,
                ((offset - min[0]) * sx) as f32,
                (-min[1] * sy) as f32,
            );
            for river in &ATLAS.rivers {
                ensure!(!cancel.load(Ordering::Relaxed), "Water scan cancelled");
                let bounds = river.bounds();
                if f64::from(bounds.left()) + offset <= max[0] + pad
                    && f64::from(bounds.right()) + offset >= min[0] - pad
                    && f64::from(bounds.top()) <= max[1] + pad
                    && f64::from(bounds.bottom()) >= min[1] - pad
                {
                    pixmap.stroke_path(river, &paint, &stroke, transform, None);
                }
            }
        }
    }
    let cells: Vec<_> = pixmap
        .pixels()
        .iter()
        .map(|pixel| pixel.red() > 127)
        .collect();
    let source = if river_width.is_some() {
        crate::water::BUNDLED_RIVER_SOURCE
    } else {
        crate::water::BUNDLED_SOURCE
    };
    crate::water::Mask::encode(grid, &cells, 0, source.into())
}

pub(crate) fn labels(
    painter: &Painter,
    view: &View,
    rect: Rect,
    style: MapStyle,
    language: AtlasLabels,
    size: crate::project::AtlasLabelSize,
    alpha: f32,
) {
    if alpha <= 0. {
        return;
    }
    let dark = style.is_dark() || style == MapStyle::Satellite;
    let fill = if dark {
        Color32::from_rgb(225, 233, 225)
    } else {
        Color32::from_rgb(35, 53, 51)
    };
    let backdrop = if dark {
        Color32::from_rgb(39, 58, 58)
    } else {
        Color32::from_rgb(240, 241, 224)
    };
    let mut used: Vec<(String, Rect)> = Vec::new();
    let fit = rect.shrink(14.);
    type Name = (f64, String, [f64; 2]);
    static WORLD_NAMES: LazyLock<Vec<Name>> = LazyLock::new(|| {
        serde_json::from_reader(GzDecoder::new(&include_bytes!("../assets/world-labels.json.gz")[..]))
            .expect("bundled Natural Earth names")
    });
    let zoom = (view.pixels_per_world() / 256.).log2();
    let global = style.labels_url().is_none() || style == MapStyle::Terrain;
    let places = (language != AtlasLabels::English || !global)
        .then(|| crate::regional_places::label_places(language))
        .into_iter().flatten();
    let world = WORLD_NAMES.iter()
        .take_while(|(min, _, _)| global && *min <= zoom + 0.5)
        .map(|(_, name, point)| (name.as_str(), *point));
    for (name, point) in places.chain(world) {
        let Some(position) = view.project(to_world(point)) else {
            continue;
        };
        let position = rect.min + Pos2::from(position).to_vec2();
        if !fit.contains(position) || used.iter().any(|(text, _)| text == name) {
            continue;
        }
        let galley = painter.layout_no_wrap(
            name.to_owned(),
            FontId::proportional(size.points()),
            fill.gamma_multiply(alpha),
        );
        let label = Align2::CENTER_BOTTOM.anchor_size(position - vec2(0., 4.), galley.size());
        if !fit.contains_rect(label)
            || used
                .iter()
                .any(|(_, other)| other.intersects(label.expand(8.)))
        {
            continue;
        }
        painter.circle(
            position,
            2.3,
            fill.gamma_multiply(alpha),
            EguiStroke::new(0.8, backdrop.gamma_multiply(alpha)),
        );
        painter.rect_filled(
            label.expand2(vec2(3., 1.)),
            3.,
            backdrop.gamma_multiply(alpha * 0.86),
        );
        painter.galley(label.min, galley, fill.gamma_multiply(alpha));
        used.push((name.to_owned(), label));
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn satellite_and_streets_stream_online_over_the_bundled_map() {
        use crate::project::MapStyle;
        for style in [MapStyle::Satellite, MapStyle::Streets] {
            assert_eq!(super::effective_style(style), style);
            assert!(crate::tiles::streams_in_bundled(style.url()), "{style:?}");
        }
        assert!(MapStyle::Satellite.labels_url().is_none());
        let id = TileId { z: 4, x: 12, y: 7 };
        let tile = render(TileKey { url: url_with(MapStyle::Satellite, false, false), id }).unwrap();
        assert_eq!(tile.size, [256, 256]);
        assert!(tile.pixels.iter().any(|p| p.g() > p.b()));
        assert!(tile.pixels.iter().any(|p| p.b() > p.g()));
        assert_eq!(super::effective_style(MapStyle::Terrain), MapStyle::Light);
        for style in super::STYLES {
            assert!(!crate::tiles::streams_in_bundled(style.url()), "{style:?}");
            assert!(!crate::tiles::streams_in_bundled(super::url(style)), "{style:?}");
        }
    }

    #[test]
    fn new_palettes_are_offline_and_dark_ones_invert_the_map() {
        use crate::project::MapStyle;
        let gray = |c: [u8; 3]| u32::from(c[0]) + u32::from(c[1]) + u32::from(c[2]);
        for style in [MapStyle::Night, MapStyle::Blueprint, MapStyle::Rose, MapStyle::Ocean] {
            assert!(!MapStyle::PICKER.contains(&style) && super::STYLES.contains(&style), "{style:?}");
            let [ink, _, land] = style.palette().expect("palette");
            // dark palettes: land darker than lines, with light label text
            let dark = matches!(style, MapStyle::Night | MapStyle::Blueprint);
            assert_eq!(gray(land) < gray(ink), dark, "{style:?}");
            assert_eq!(style.is_dark(), dark, "{style:?}");
        }
        assert!(MapStyle::Dark.is_dark() && !MapStyle::Light.is_dark());
    }

    #[test]
    fn borders_and_roads_can_be_left_out_of_bundled_tiles() {
        // Yangon at zoom 10: country borders, district lines and roads all cross this tile
        let z = 10;
        let scale = f64::from(1_u32 << z);
        let [x, y] = super::to_world([96.16, 16.84]).map(|axis| (axis * scale) as u32);
        let tile = |borders, roads| {
            let key = crate::tiles::TileKey {
                url: super::url_with(crate::project::MapStyle::Detailed, borders, roads),
                id: crate::geo::TileId { x, y, z },
            };
            super::render(key).unwrap().pixels
        };
        let all = tile(true, true);
        assert_ne!(all, tile(false, true), "borders drawn");
        assert_ne!(all, tile(true, false), "roads drawn");
        assert_eq!(
            super::url_with(crate::project::MapStyle::Detailed, true, true),
            super::url(crate::project::MapStyle::Detailed)
        );
    }

    use super::*;
    use crate::tiles::TileKey;

    #[test]
    fn satellite_overlays_are_distinct_and_transparent() {
        let [countries, states, roads] = [COUNTRIES, STATES, HIGHWAYS].map(|url| {
            let tile = render(TileKey { url, id: TileId { z: 5, x: 24, y: 14 } }).unwrap();
            assert!(tile.pixels.iter().any(|p| p.a() > 0), "{url}");
            assert!(tile.pixels.iter().any(|p| p.a() == 0));
            tile.pixels
        });
        assert!(countries != states && countries != roads && states != roads);
    }

    #[test]
    fn detailed_atlas_adds_offline_road_ink_in_both_countries() {
        for point in [[100.5, 13.75], [96.15, 16.8]] {
            let z = 9;
            let scale = f64::from(1_u32 << z);
            let [x, y] = to_world(point).map(|axis| (axis * scale) as u32);
            let id = TileId { x, y, z };
            let base = render(TileKey { url: LIGHT, id }).unwrap();
            let detailed = render(TileKey { url: DETAILED, id }).unwrap();
            let road_pixels = base
                .pixels
                .iter()
                .zip(&detailed.pixels)
                .filter(|(a, b)| a != b)
                .count();
            assert!(
                road_pixels > 200,
                "{point:?} only had {road_pixels} road pixels"
            );
        }
    }

    #[test]
    fn regional_atlas_shows_subdivision_lines_at_regional_zoom() {
        let tile_at = |point, z| {
            let scale = f64::from(1_u32 << z);
            let [x, y] = to_world(point).map(|axis| (axis * scale) as u32);
            render(TileKey {
                url: LIGHT,
                id: TileId { x, y, z },
            })
            .unwrap()
        };
        let subdivision_ink = |image: ColorImage| {
            image
                .pixels
                .iter()
                .filter(|color| {
                    let [r, g, b, _] = color.to_array();
                    (165..=198).contains(&r) && g < r && (14..=34).contains(&(r - b))
                })
                .count()
        };
        for point in [[98.95, 18.58], [96.17, 17.]] {
            assert_eq!(subdivision_ink(tile_at(point, SUBDIVISION_ZOOM - 1)), 0);
            assert!(subdivision_ink(tile_at(point, SUBDIVISION_ZOOM + 1)) > 25);
        }
    }

    #[test]
    fn regional_atlas_keeps_land_and_sea_at_close_zoom() {
        let pixel = |point, z| {
            let side = f64::from(1_u32 << z);
            let [x, y] = to_world(point).map(|coord| coord * side);
            let raster = render(TileKey {
                url: LIGHT,
                id: TileId {
                    z,
                    x: x as u32,
                    y: y as u32,
                },
            })
            .unwrap();
            let [u, v] =
                [x.fract(), y.fract()].map(|fraction| (fraction * f64::from(SIDE)) as usize);
            raster.pixels[v * SIDE as usize + u]
        };
        for z in [7, MAX_ZOOM] {
            assert_eq!(
                pixel([98.98, 18.79], z),
                Color32::from_rgb(233, 233, 213),
                "land z{z}"
            );
            assert_eq!(
                pixel([94.0, 13.5], z),
                Color32::from_rgb(168, 202, 215),
                "sea z{z}"
            );
        }
    }
}
