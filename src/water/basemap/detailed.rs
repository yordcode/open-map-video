use super::{Grid, SAMPLES, Tile, downsample, scan, stroke};
use anyhow::Result;
use image::RgbImage;
use prost::Message;

const GROUND: [u8; 3] = [241, 235, 223];
const GREEN: [u8; 3] = [179, 207, 164];
const BUILDING: [u8; 3] = [214, 195, 184];
const WATER: [u8; 3] = [145, 195, 213];

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Line {
    None,
    Stream,
    Path,
    Local,
    Rail,
    Arterial,
    Highway,
}
impl Line {
    fn paint(self) -> Option<(isize, [u8; 3])> {
        match self {
            Self::None => None,
            Self::Stream => Some((1, [106, 169, 191])),
            Self::Path => Some((0, [159, 150, 135])),
            Self::Local => Some((1, [255, 253, 246])),
            Self::Rail => Some((0, [132, 113, 136])),
            Self::Arterial => Some((2, [249, 219, 157])),
            Self::Highway => Some((3, [221, 157, 102])),
        }
    }

    fn classify(feature: &scan::Feature, layer: &scan::VectorLayer) -> Self {
        if feature.text(layer, "brunnel") == Some("tunnel") {
            return Self::None;
        }
        if layer.name == "waterway" {
            return Self::Stream;
        }
        match feature.text(layer, "class") {
            Some("motorway" | "trunk") => Self::Highway,
            Some("primary" | "secondary" | "tertiary") => Self::Arterial,
            Some("rail" | "transit") => Self::Rail,
            Some("minor" | "service" | "track") => Self::Local,
            Some("path") => Self::Path,
            _ => Self::None,
        }
    }
}

pub(super) fn rasterize(
    grid: Grid,
    tile: Tile,
    vector: &scan::VectorTile,
    wet: &[bool],
    streets: bool,
) -> Result<RgbImage> {
    let mut green = vec![false; wet.len()];
    let mut buildings = vec![false; wet.len()];
    let mut lines = vec![Line::None; wet.len()];
    let mut line_budget = SAMPLES * SAMPLES * 12;
    let clip = grid.pixel_bounds(tile);
    for layer in &vector.layers {
        let mut polygon_mask = match layer.name.as_str() {
            "building" if !streets => Some(&mut buildings),
            "landcover" | "park" => Some(&mut green),
            "waterway" | "transportation" => None,
            _ => continue,
        };
        for bytes in &layer.features {
            let feature = scan::Feature::decode(bytes.as_slice())?;
            if let Some(mask) = polygon_mask.as_deref_mut() {
                if feature.kind == 3
                    && (layer.name != "landcover"
                        || matches!(feature.text(layer, "class"), Some("wood" | "grass")))
                {
                    let rings = scan::world_paths(&feature.geometry, tile, layer.extent, true)?;
                    let row = |y: f64| {
                        ((y - grid.min[1]) * SAMPLES as f64 / grid.span[1] - 0.5)
                            .ceil()
                            .clamp(clip[1] as f64, clip[3] as f64) as usize
                    };
                    let (top, bottom) = rings
                        .iter()
                        .flatten()
                        .map(|p| row(p[1]))
                        .fold((clip[3], clip[1]), |(top, bottom), y| {
                            (top.min(y), bottom.max(y))
                        });
                    if top < bottom {
                        grid.fill(&rings, [clip[0], top, clip[2], bottom], mask)?;
                    }
                }
                continue;
            }
            if feature.kind != 2 {
                continue;
            }
            let line = Line::classify(&feature, layer);
            if streets && matches!(line, Line::Rail | Line::Path) {
                continue;
            }
            let Some((radius, _)) = line.paint() else {
                continue;
            };
            let paths = scan::world_paths(&feature.geometry, tile, layer.extent, false)?;
            let pixel = |point: [f64; 2]| {
                std::array::from_fn(|i| (point[i] - grid.min[i]) * SAMPLES as f64 / grid.span[i])
            };
            for path in paths {
                for segment in path.windows(2) {
                    stroke(
                        pixel(segment[0]),
                        pixel(segment[1]),
                        radius,
                        &mut line_budget,
                        |i| {
                            lines[i] = lines[i].max(line);
                        },
                    )?;
                }
            }
        }
    }
    Ok(downsample(|i| match lines[i] {
        Line::None | Line::Stream if wet[i] => WATER,
        Line::None if buildings[i] => BUILDING,
        Line::None if green[i] => GREEN,
        Line::None if streets => [231, 234, 237],
        Line::Highway if streets => [245, 171, 80],
        Line::None => GROUND,
        line => line.paint().unwrap().1,
    }))
}
