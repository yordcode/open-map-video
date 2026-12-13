//! Read water polygons from OpenFreeMap's versioned OpenMapTiles snapshot.
use super::{Grid, Mask, Tile};
use anyhow::{Context, Result, bail, ensure};
use prost::Message;
use std::{
    io::Read,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
const LIMIT: usize = 8 * 1024 * 1024;
#[derive(Clone, PartialEq, Message)]
pub(super) struct VectorTile {
    #[prost(message, repeated, tag = "3")]
    pub(super) layers: Vec<VectorLayer>,
}
#[derive(Clone, PartialEq, Message)]
pub(super) struct VectorLayer {
    #[prost(string, tag = "1")]
    pub(super) name: String,
    #[prost(bytes = "vec", repeated, tag = "2")]
    pub(super) features: Vec<Vec<u8>>,
    #[prost(string, repeated, tag = "3")]
    pub(super) keys: Vec<String>,
    #[prost(message, repeated, tag = "4")]
    pub(super) values: Vec<VectorValue>,
    #[prost(uint32, tag = "5", default = "4096")]
    pub(super) extent: u32,
}
#[derive(Clone, PartialEq, Message)]
pub(super) struct VectorValue {
    #[prost(string, optional, tag = "1")]
    pub(super) text: Option<String>,
}

#[derive(Clone, PartialEq, Message)]
pub(super) struct Feature {
    #[prost(uint32, repeated, packed = "true", tag = "2")]
    pub(super) tags: Vec<u32>,
    #[prost(uint32, tag = "3")]
    pub(super) kind: u32,
    #[prost(uint32, repeated, packed = "true", tag = "4")]
    pub(super) geometry: Vec<u32>,
}
impl Feature {
    pub(super) fn text<'a>(&self, layer: &'a VectorLayer, key: &str) -> Option<&'a str> {
        let key = layer.keys.iter().position(|entry| entry == key)? as u32;
        let pair = self
            .tags
            .as_chunks::<2>()
            .0
            .iter()
            .find(|pair| pair[0] == key)?;
        layer.values.get(pair[1] as usize)?.text.as_deref()
    }
}

fn read_bound(reader: impl Read) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    reader.take((LIMIT + 1) as u64).read_to_end(&mut data)?;
    ensure!(data.len() <= LIMIT, "Water tile exceeds 8 MiB");
    Ok(data)
}
pub(super) fn world_paths(
    commands: &[u32],
    tile: Tile,
    extent: u32,
    polygon: bool,
) -> Result<Vec<Vec<[f64; 2]>>> {
    ensure!((1..=65536).contains(&extent), "Invalid water tile extent");
    ensure!(
        commands.len() <= 500_000,
        "Water feature exceeds vertex budget"
    );
    let mut rings = vec![];
    let mut ring = Vec::new();
    let mut cursor = [0_i64; 2];
    let mut data = commands.iter().copied();
    let n = (1u32 << tile.z) as f64;
    while let Some(cmd) = data.next() {
        let (id, count) = (cmd & 7, cmd >> 3);
        match id {
            1 | 2 => {
                if !polygon && id == 1 && !ring.is_empty() {
                    ensure!(ring.len() >= 2, "Invalid waterway line");
                    rings.push(std::mem::take(&mut ring));
                }
                ensure!(
                    if id == 1 {
                        count == 1 && ring.is_empty()
                    } else {
                        count > 0 && !ring.is_empty()
                    },
                    "Invalid water geometry command"
                );
                ensure!(
                    count as usize <= data.len() / 2,
                    "Truncated water coordinates"
                );
                for _ in 0..count {
                    for axis in &mut cursor {
                        let v = data.next().unwrap();
                        *axis += i64::from((v >> 1) as i32 ^ -((v & 1) as i32));
                        ensure!(
                            axis.abs() <= extent as i64 * 16,
                            "Invalid water tile coordinate"
                        );
                    }
                    ring.push([
                        (tile.x as f64 + cursor[0] as f64 / extent as f64) / n,
                        (tile.y as f64 + cursor[1] as f64 / extent as f64) / n,
                    ]);
                }
            }
            7 if polygon => {
                ensure!(
                    count == 1 && ring.len() >= 3,
                    "Invalid water polygon closure"
                );
                rings.push(std::mem::take(&mut ring));
            }
            _ => bail!("Unexpected water geometry command"),
        }
    }
    if polygon {
        ensure!(ring.is_empty(), "Unclosed water polygon");
    } else if !ring.is_empty() {
        ensure!(ring.len() >= 2, "Invalid waterway line");
        rings.push(ring);
    }
    Ok(rings)
}
pub(super) fn decode(wire: &[u8]) -> Result<VectorTile> {
    ensure!(wire.len() <= LIMIT, "Water tile exceeds 8 MiB");
    let decoded;
    let raw = if wire.starts_with(&[31, 139]) {
        decoded = read_bound(flate2::read::GzDecoder::new(wire))?;
        &decoded[..]
    } else {
        wire
    };
    VectorTile::decode(raw).context("Invalid water vector tile")
}

fn draw_tile(grid: Grid, tile: Tile, wire: &[u8], dst: &mut [bool]) -> Result<()> {
    draw_polygons(grid, tile, &decode(wire)?, dst)
}

pub(super) fn draw_polygons(
    grid: Grid,
    tile: Tile,
    vector: &VectorTile,
    dst: &mut [bool],
) -> Result<()> {
    let clip = grid.pixel_bounds(tile);
    for layer in vector.layers.iter().filter(|layer| layer.name == "water") {
        ensure!(
            (1..=65536).contains(&layer.extent),
            "Invalid water tile extent"
        );
        for bytes in &layer.features {
            let feature = Feature::decode(bytes.as_slice())?;
            if feature.kind == 3 {
                grid.fill(
                    &world_paths(&feature.geometry, tile, layer.extent, true)?,
                    clip,
                    dst,
                )?;
            }
        }
    }
    Ok(())
}
#[derive(serde::Deserialize)]
pub(super) struct Manifest {
    tiles: Vec<String>,
    pub(super) maxzoom: u8,
}
impl Manifest {
    pub(super) fn template(&self) -> Result<&str> {
        self.tiles
            .first()
            .map(String::as_str)
            .context("Water provider returned no tile URL")
    }
}

pub(super) fn manifest(client: &reqwest::blocking::Client) -> Result<Manifest> {
    let manifest: Manifest = serde_json::from_slice(&read_bound(
        client
            .get("https://tiles.openfreemap.org/planet")
            .send()?
            .error_for_status()?,
    )?)?;
    let template = manifest.template()?;
    ensure!(
        template.len() <= 1024
            && template.starts_with("https://tiles.openfreemap.org/")
            && ["{z}", "{x}", "{y}"].iter().all(|k| template.contains(k)),
        "Unsupported water tile URL"
    );
    Ok(manifest)
}

pub fn fetch(grid: Grid, cancel: &AtomicBool) -> Result<Mask> {
    ensure!(grid.valid(), "Invalid water grid");
    ensure!(!cancel.load(Ordering::Relaxed), "Water scan cancelled");
    let client = reqwest::blocking::Client::builder()
        .user_agent(crate::map_services::USER_AGENT)
        .timeout(Duration::from_secs(15))
        .build()?;
    let manifest = manifest(&client)?;
    let template = manifest.template()?;
    let tiles = grid.tiles(manifest.maxzoom);
    let zoom = tiles.first().context("Empty scan")?.z;
    let mut wet = vec![false; grid.size[0] * grid.size[1]];
    for tile in tiles {
        ensure!(!cancel.load(Ordering::Relaxed), "Water scan cancelled");
        let url = template
            .replace("{z}", &tile.z.to_string())
            .replace("{x}", &tile.wrapped_x().to_string())
            .replace("{y}", &tile.y.to_string());
        let response = client.get(url).send()?.error_for_status()?;
        if response.status() == reqwest::StatusCode::NO_CONTENT {
            continue;
        }
        let data = read_bound(response)?;
        draw_tile(grid, tile, &data, &mut wet)?;
    }
    Mask::encode(grid, &wet, zoom, template.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn water_vector_polygons_decode_with_holes_and_buffered_tile_edges() {
        let zz = |v: i32| ((v << 1) ^ (v >> 31)) as u32;
        let g = Grid {
            min: [0., 0.],
            span: [1., 1.],
            size: [32, 32],
        };
        let geom = vec![
            9,
            zz(-8),
            zz(-8),
            26,
            zz(80),
            0,
            0,
            zz(80),
            zz(-80),
            0,
            15,
            9,
            zz(24),
            zz(-56),
            26,
            0,
            zz(32),
            zz(32),
            0,
            0,
            zz(-32),
            15,
        ];
        let feature = Feature {
            kind: 3,
            geometry: geom,
            tags: vec![],
        }
        .encode_to_vec();
        let vector = VectorTile {
            layers: vec![VectorLayer {
                name: "water".into(),
                extent: 64,
                features: vec![feature],
                ..Default::default()
            }],
        }
        .encode_to_vec();
        let mut wet = vec![false; 1024];
        draw_tile(g, Tile { x: 1, y: 0, z: 1 }, &vector, &mut wet).unwrap();
        assert!(wet[2 * 32 + 18]);
        assert!(!wet[8 * 32 + 24]);
        assert!(!wet[2 * 32 + 15]);
        assert!(!wet[16 * 32 + 25]);
        for cmd in [
            vec![9, 0],
            vec![9, 0, 0, 18, 2, 0, 0, 2],
            vec![9, 0, 0, 15],
            vec![0],
            vec![10, 0, 0],
        ] {
            assert!(world_paths(&cmd, Tile { x: 0, y: 0, z: 0 }, 64, true).is_err());
        }
    }
}
