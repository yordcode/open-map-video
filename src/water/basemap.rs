//! Rasterize OpenMapTiles vector layers for the regular map tile cache.
mod detailed;
use super::{Grid, Tile, scan};
use crate::geo::TileId;
use crate::tiles::tile_url;
use anyhow::{Context, Result, ensure};
use image::{Rgb, RgbImage};
use prost::Message;
use std::{
    sync::Mutex,
    time::{Duration, Instant},
};

// Stable cache identity for the rendered PNGs, independent of the provider's weekly snapshot.
pub(crate) const CACHE_TEMPLATE: &str =
    "https://tiles.openfreemap.org/planet/waterways-v1/{z}/{x}/{y}.png";
pub(crate) const STREETS_TEMPLATE: &str =
    "https://tiles.openfreemap.org/planet/streets-v1/{z}/{x}/{y}.png";
pub(crate) const DETAILED_TEMPLATE: &str =
    "https://tiles.openfreemap.org/planet/detailed-v1/{z}/{x}/{y}.png";
pub(crate) const MAX_ZOOM: u8 = 14;
pub(crate) const CREDIT: &str = concat!(
    "OpenFreeMap | © OpenMapTiles | Data from OpenStreetMap contributors | ",
    "openstreetmap.org/copyright"
);

#[derive(Clone, Copy)]
pub(crate) enum Style {
    Waterways,
    Streets,
    Detailed,
}
impl Style {
    pub(crate) fn from_cache_template(template: &str) -> Option<Self> {
        match template {
            CACHE_TEMPLATE => Some(Self::Waterways),
            DETAILED_TEMPLATE => Some(Self::Detailed),
            STREETS_TEMPLATE => Some(Self::Streets),
            _ => None,
        }
    }
}

const SIDE: usize = 256;
const SAMPLES: usize = SIDE * 2;
const LAND: [u8; 3] = [238, 236, 224];
const WATER: [u8; 3] = [111, 174, 192];
const CHANNEL: [u8; 3] = [53, 126, 157];

static MANIFEST: Mutex<Option<(Instant, Option<scan::Manifest>)>> = Mutex::new(None);

pub(crate) fn source_url(client: &reqwest::blocking::Client, id: TileId) -> Result<String> {
    let mut cached = MANIFEST.lock().unwrap();
    let (expires, manifest) = cached.get_or_insert_with(|| (Instant::now(), None));
    if Instant::now() >= *expires {
        *manifest = scan::manifest(client).ok();
        let lifetime = if manifest.is_some() { 3600 } else { 15 };
        *expires = Instant::now() + Duration::from_secs(lifetime);
    }
    let manifest = manifest
        .as_ref()
        .context("OpenFreeMap tile provider unavailable")?;
    ensure!(id.z <= manifest.maxzoom, "OpenFreeMap zoom is unavailable");
    Ok(tile_url(manifest.template()?, id))
}

pub(crate) fn rasterize(style: Style, id: TileId, wire: &[u8]) -> Result<RgbImage> {
    let vector = scan::decode(wire)?;
    let tile = Tile {
        x: id.x as i32,
        y: id.y as i32,
        z: id.z,
    };
    let span = 1.0 / f64::from(1_u32 << tile.z);
    let grid = Grid {
        min: [f64::from(tile.x) * span, f64::from(tile.y) * span],
        span: [span; 2],
        size: [SAMPLES; 2],
    };
    let mut wet = vec![false; SAMPLES * SAMPLES];
    scan::draw_polygons(grid, tile, &vector, &mut wet)?;
    if matches!(style, Style::Detailed | Style::Streets) {
        return detailed::rasterize(grid, tile, &vector, &wet, matches!(style, Style::Streets));
    }
    let mut channels = vec![false; wet.len()];
    let mut budget = SAMPLES * SAMPLES * 8;
    for layer in vector
        .layers
        .iter()
        .filter(|layer| layer.name == "waterway")
    {
        for bytes in &layer.features {
            let feature = scan::Feature::decode(bytes.as_slice())?;
            if feature.kind != 2 {
                continue;
            }
            let paths = scan::world_paths(&feature.geometry, tile, layer.extent, false)?;
            let pixel = |point: [f64; 2]| {
                std::array::from_fn(|i| (point[i] - grid.min[i]) * SAMPLES as f64 / span)
            };
            for path in paths {
                for segment in path.windows(2) {
                    stroke(
                        pixel(segment[0]),
                        pixel(segment[1]),
                        1,
                        &mut budget,
                        |index| channels[index] = true,
                    )?;
                }
            }
        }
    }
    Ok(downsample(|i| {
        if wet[i] {
            WATER
        } else if channels[i] {
            CHANNEL
        } else {
            LAND
        }
    }))
}

fn downsample(color: impl Fn(usize) -> [u8; 3]) -> RgbImage {
    RgbImage::from_fn(SIDE as u32, SIDE as u32, |x, y| {
        let i = y as usize * 2 * SAMPLES + x as usize * 2;
        let mut sums = [0_u16; 3];
        for j in [i, i + 1, i + SAMPLES, i + SAMPLES + 1] {
            for (sum, value) in sums.iter_mut().zip(color(j)) {
                *sum += u16::from(value);
            }
        }
        Rgb(sums.map(|sum| ((sum + 2) / 4) as u8))
    })
}

fn stroke(
    a: [f64; 2],
    b: [f64; 2],
    radius: isize,
    budget: &mut usize,
    mut cover: impl FnMut(usize),
) -> Result<()> {
    let delta = [b[0] - a[0], b[1] - a[1]];
    let major = usize::from(delta[1].abs() > delta[0].abs());
    let minor = 1 - major;
    let start = a[major].min(b[major]).floor().max(0.0) as usize;
    let end = a[major].max(b[major]).floor().min(SAMPLES as f64 - 1.0) as isize;
    if end < start as isize {
        return Ok(());
    }
    let end = end as usize;
    *budget = budget
        .checked_sub(end - start + 1)
        .context("Vector tile exceeds stroke budget")?;
    for pos in start..=end {
        let t = if delta[major] == 0.0 {
            0.0
        } else {
            ((pos as f64 + 0.5 - a[major]) / delta[major]).clamp(0.0, 1.0)
        };
        let center = (a[minor] + t * delta[minor]).floor() as isize;
        for offset in -radius..=radius {
            let lateral = center + offset;
            if (0..SAMPLES as isize).contains(&lateral) {
                let (x, y) = if major == 0 {
                    (pos, lateral as usize)
                } else {
                    (lateral as usize, pos)
                };
                cover(y * SAMPLES + x);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use scan::{Feature, VectorLayer, VectorTile};
    use std::io::Write;

    fn feature(kind: u32, commands: &[(u32, &[[i32; 2]])]) -> Vec<u8> {
        let mut geometry = Vec::new();
        for &(id, points) in commands {
            geometry.push((points.len().max(1) as u32) << 3 | id);
            geometry.extend(
                points
                    .iter()
                    .flatten()
                    .map(|&n| ((n << 1) ^ (n >> 31)) as u32),
            );
        }
        Feature {
            kind,
            geometry,
            tags: vec![],
        }
        .encode_to_vec()
    }

    #[test]
    fn renders_water_polygons_holes_and_channels_from_gzip_tiles() {
        let polygon = feature(
            3,
            &[
                (1, &[[0, 0]]),
                (2, &[[256, 0], [0, 256], [-256, 0]]),
                (7, &[]),
                (1, &[[64, -192]]),
                (2, &[[0, 128], [128, 0], [0, -128]]),
                (7, &[]),
            ],
        );
        let line = feature(
            2,
            &[
                (1, &[[-5, 382]]),
                (2, &[[522, 0]]),
                (1, &[[-213, 40]]),
                (2, &[[0, 52]]),
            ],
        );
        let payload = VectorTile {
            layers: vec![
                VectorLayer {
                    name: "water".into(),
                    features: vec![polygon],
                    extent: 512,
                    ..Default::default()
                },
                VectorLayer {
                    name: "waterway".into(),
                    features: vec![line],
                    extent: 512,
                    ..Default::default()
                },
            ],
        }
        .encode_to_vec();
        let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        gzip.write_all(&payload).unwrap();
        let id = TileId {
            z: 14,
            x: 12_585,
            y: 7_416,
        };
        let img = rasterize(Style::Waterways, id, &gzip.finish().unwrap()).unwrap();
        assert_eq!(img.get_pixel(16, 16).0, WATER);
        assert_eq!(img.get_pixel(64, 64).0, LAND);
        assert_ne!(img.get_pixel(0, 191).0, LAND);
        assert_ne!(img.get_pixel(255, 191).0, LAND);
        assert_ne!(img.get_pixel(152, 225).0, LAND);
        assert_eq!(img.get_pixel(170, 201).0, LAND);
        assert!(rasterize(Style::Waterways, id, &[0xff]).is_err());
    }

    #[test]
    fn detailed_style_layers_landcover_and_road_classes_without_baked_labels() {
        let polygon = feature(
            3,
            &[
                (1, &[[0, 0]]),
                (2, &[[256, 0], [0, 256], [-256, 0]]),
                (7, &[]),
            ],
        );
        let street = |points: &[_], tags| {
            let mut street = Feature::decode(feature(2, points).as_slice()).unwrap();
            street.tags = tags;
            street.encode_to_vec()
        };
        let tile = VectorTile {
            layers: vec![
                VectorLayer {
                    name: "park".into(),
                    features: vec![polygon],
                    extent: 512,
                    ..Default::default()
                },
                VectorLayer {
                    name: "transportation".into(),
                    keys: vec!["brunnel".into(), "class".into()],
                    values: ["motorway", "minor", "tunnel"]
                        .map(|text| scan::VectorValue {
                            text: Some(text.into()),
                        })
                        .to_vec(),
                    features: vec![
                        street(&[(1, &[[0, 128]]), (2, &[[512, 0]])], vec![1, 0]),
                        street(&[(1, &[[384, 0]]), (2, &[[0, 512]])], vec![1, 1]),
                        street(&[(1, &[[64, 0]]), (2, &[[0, 512]])], vec![1, 0, 0, 2]),
                    ],
                    extent: 512,
                },
                VectorLayer {
                    name: "place".into(),
                    features: vec![vec![0xff]],
                    extent: 512,
                    ..Default::default()
                },
            ],
        }
        .encode_to_vec();
        let img = rasterize(Style::Detailed, TileId { x: 0, y: 0, z: 0 }, &tile).unwrap();
        assert_eq!(img.get_pixel(32, 32).0, [179, 207, 164]); // Park; tunnel hidden
        assert_eq!(img.get_pixel(64, 64).0, [221, 157, 102]); // Motorway
        assert_eq!(img.get_pixel(192, 64).0, [221, 157, 102]); // Motorway over local
        assert_eq!(img.get_pixel(192, 100).0, [255, 253, 246]); // Local street
        assert_eq!(img.get_pixel(238, 238).0, [241, 235, 223]);
        let street = rasterize(Style::Streets, TileId { x: 0, y: 0, z: 0 }, &tile).unwrap();
        assert_eq!(street.get_pixel(64, 64).0, [245, 171, 80]);
        assert_eq!(street.get_pixel(238, 238).0, [231, 234, 237]);
    }

    #[test]
    #[ignore = "requires OpenFreeMap network access"]
    fn detailed_tiles_render_roads_and_reload_offline() {
        use crate::tiles::{Mode, TileCache, TileKey, TileState};

        let keys = [(12568, 7417), (12696, 7321)].map(|(x, y)| TileKey {
            url: DETAILED_TEMPLATE,
            id: TileId { z: 14, x, y },
        });
        let dir = tempfile::tempdir().unwrap();
        let cache = TileCache::with_mode(dir.path().to_owned(), Box::new(|| {}), Mode::Online);
        assert!(cache.wait(&keys, Duration::from_secs(25)));
        for key in keys {
            let TileState::Ready(texture) = cache.get(key) else {
                panic!("Missing Detailed tile {key:?}");
            };
            assert!(
                texture
                    .pixels
                    .iter()
                    .any(|p| p.to_srgba_unmultiplied()[..3] == [249, 219, 157])
            );
            assert!(
                texture
                    .pixels
                    .iter()
                    .any(|p| p.to_srgba_unmultiplied()[..3] == [214, 195, 184])
            );
        }
        drop(cache);
        let cache = TileCache::with_mode(dir.path().to_owned(), Box::new(|| {}), Mode::CacheOnly);
        assert!(cache.wait(&keys, Duration::from_secs(4)));
        for key in keys {
            assert!(matches!(cache.get(key), TileState::Ready(_)));
        }
    }

    #[test]
    #[ignore = "requires OpenFreeMap network access"]
    fn waterways_tiles_load_and_reopen_from_disk_cache() {
        use crate::tiles::{Mode, TileCache, TileKey, TileState};

        let tiles = [
            TileId {
                z: 11,
                x: 1570,
                y: 927,
            }, // Yangon River
            TileId {
                z: 14,
                x: 12765,
                y: 7560,
            }, // Chao Phraya
        ];
        let keys = tiles.map(|id| TileKey {
            url: CACHE_TEMPLATE,
            id,
        });
        let dir = tempfile::tempdir().unwrap();
        let cache = TileCache::with_mode(dir.path().to_owned(), Box::new(|| {}), Mode::Online);
        assert!(cache.wait(&keys, Duration::from_secs(25)));
        for key in keys {
            let TileState::Ready(img) = cache.get(key) else {
                panic!("Missing waterways tile {key:?}")
            };
            assert!(
                img.pixels.iter().any(|pixel| pixel.b() > pixel.r()),
                "No waterways in {key:?}"
            );
        }
        drop(cache);
        let cache = TileCache::with_mode(dir.path().to_owned(), Box::new(|| {}), Mode::CacheOnly);
        assert!(cache.wait(&keys, Duration::from_secs(4)));
        for key in keys {
            assert!(matches!(cache.get(key), TileState::Ready(_)));
        }
    }
}
