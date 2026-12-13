//! Portable water masks and geographic scan grids in unwrapped Web Mercator.
use crate::{geo::to_world, project::Region};
use anyhow::{Result, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
pub(crate) mod basemap;
pub mod editor;
mod flow;
mod gpu;
pub mod ocean;
pub mod river;
pub mod scan;
pub const CREDIT: &str =
    "OpenFreeMap | © OpenMapTiles | © OpenStreetMap contributors | openstreetmap.org/copyright";
pub(crate) const BUNDLED_SOURCE: &str = "natural-earth:coastline-and-lakes";
pub(crate) const BUNDLED_RIVER_SOURCE: &str = "natural-earth:coastline-lakes-and-river-centrelines";
pub(crate) const BUNDLED_CREDIT: &str = "Water mask: Natural Earth";
const SIDE: usize = 384;
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Grid {
    pub min: [f64; 2],
    pub span: [f64; 2],
    pub size: [usize; 2],
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Mask {
    pub grid: Grid,
    pub zoom: u8,
    pub source: String,
    bits: String,
}
#[derive(Clone, Copy)]
pub struct Tile {
    pub x: i32,
    pub y: i32,
    pub z: u8,
}
impl Tile {
    pub fn wrapped_x(self) -> i32 {
        self.x.rem_euclid(1 << self.z)
    }
}
impl Grid {
    pub(crate) fn valid(self) -> bool {
        self.min.iter().all(|v| v.is_finite() && v.abs() < 1e6)
            && self
                .span
                .iter()
                .all(|s| s.is_finite() && *s > 0. && *s <= 1.01)
            && self.size.iter().all(|s| (1..=SIDE).contains(s))
    }
    pub fn for_region(r: &Region) -> Result<Self> {
        let mut min = [f64::INFINITY; 2];
        let mut max = [f64::NEG_INFINITY; 2];
        let first = to_world(
            *r.points
                .first()
                .ok_or_else(|| anyhow::anyhow!("Draw a water area first"))?,
        )[0];
        let mut count = 0;
        for (i, (outer, holes)) in r.polygons().enumerate() {
            count += outer.len() + holes.iter().map(Vec::len).sum::<usize>();
            ensure!(
                count <= crate::weather::MAX_VERTICES,
                "Water area exceeds 2048 boundary vertices"
            );
            let points = if i == 0 && !r.curve.is_empty() {
                crate::geo::smooth_closed(outer, &r.curve)
            } else {
                outer.to_vec()
            };
            let mut previous = first;
            for ll in points {
                ensure!(
                    ll.iter().all(|v| v.is_finite()),
                    "Invalid water area coordinate"
                );
                let mut w = to_world(ll);
                w[0] += (previous - w[0]).round();
                previous = w[0];
                for j in 0..2 {
                    min[j] = min[j].min(w[j]);
                    max[j] = max[j].max(w[j]);
                }
            }
        }
        let mut span = [max[0] - min[0], max[1] - min[1]];
        ensure!(
            span.iter().all(|v| v.is_finite() && *v > 1e-15 && *v <= 1.),
            "Draw a water area with nonzero width and height"
        );
        let pad = span[0].max(span[1]) * 0.025;
        for j in 0..2 {
            min[j] -= pad;
            max[j] += pad;
        }
        min[1] = min[1].max(0.);
        max[1] = max[1].min(1.);
        span = [max[0] - min[0], max[1] - min[1]];
        let size = span.map(|s| {
            (SIDE as f64 * s / span[0].max(span[1]))
                .ceil()
                .clamp(1., SIDE as f64) as usize
        });
        let grid = Self { min, span, size };
        ensure!(grid.valid(), "Water area is too large");
        Ok(grid)
    }
    pub fn tiles(self, max_zoom: u8) -> Vec<Tile> {
        for z in (0..=max_zoom.min(14)).rev() {
            let n = (1_i32 << z) as f64;
            let lo = self.min.map(|p| (p * n).floor() as i32);
            let hi = std::array::from_fn::<_, 2, _>(|i| {
                ((self.min[i] + self.span[i]) * n).ceil() as i32 - 1
            });
            let (top, bottom) = (lo[1].clamp(0, n as i32 - 1), hi[1].clamp(0, n as i32 - 1));
            if (hi[0] - lo[0] + 1) as i64 * (bottom - top + 1) as i64 <= 16 {
                return (top..=bottom)
                    .flat_map(|y| (lo[0]..=hi[0]).map(move |x| Tile { x, y, z }))
                    .collect();
            }
        }
        vec![]
    }
    pub fn center(self, x: usize, y: usize) -> [f64; 2] {
        [
            self.min[0] + (x as f64 + 0.5) * self.span[0] / self.size[0] as f64,
            self.min[1] + (y as f64 + 0.5) * self.span[1] / self.size[1] as f64,
        ]
    }
    pub fn pixel_bounds(self, t: Tile) -> [usize; 4] {
        let n = (1u32 << t.z) as f64;
        let index = |v: f64, j: usize| {
            (((v - self.min[j]) / self.span[j] * self.size[j] as f64 - 0.5).ceil())
                .clamp(0., self.size[j] as f64) as usize
        };
        [
            index(t.x as f64 / n, 0),
            index(t.y as f64 / n, 1),
            index((t.x + 1) as f64 / n, 0),
            index((t.y + 1) as f64 / n, 1),
        ]
    }
    fn fill(self, rings: &[Vec<[f64; 2]>], clip: [usize; 4], dst: &mut [bool]) -> Result<()> {
        let [x0, y0, x1, y1] = clip;
        let pix = |p: [f64; 2]| {
            std::array::from_fn::<_, 2, _>(|i| {
                (p[i] - self.min[i]) * self.size[i] as f64 / self.span[i]
            })
        };
        let mut rows = vec![Vec::new(); y1 - y0];
        let mut budget = 0;
        for ring in rings {
            let Some(&last) = ring.last() else { continue };
            let mut a = pix(last);
            for &point in ring {
                let b = pix(point);
                let bounds = |v: f64| (v - 0.5).ceil().clamp(y0 as f64, y1 as f64) as usize;
                let lo = bounds(a[1].min(b[1]));
                let hi = bounds(a[1].max(b[1]));
                budget += hi - lo;
                ensure!(
                    budget <= 2_000_000,
                    "Water polygon exceeds scan complexity limit"
                );
                for y in lo..hi {
                    let t = (y as f64 + 0.5 - a[1]) / (b[1] - a[1]);
                    rows[y - y0].push(a[0] + (b[0] - a[0]) * t);
                }
                a = b;
            }
        }
        for (dy, row) in rows.iter_mut().enumerate() {
            row.sort_unstable_by(f64::total_cmp);
            for range in row.as_chunks::<2>().0 {
                let [left, right] =
                    range.map(|x| (x - 0.5).ceil().clamp(x0 as f64, x1 as f64) as usize);
                let start = (y0 + dy) * self.size[0];
                dst[start + left..start + right].fill(true);
            }
        }
        Ok(())
    }
}
impl Region {
    pub fn water_mask(&self) -> Option<&Option<std::sync::Arc<Mask>>> {
        self.ocean
            .as_ref()
            .map(|s| &s.mask)
            .or_else(|| self.river.as_ref().map(|s| &s.mask))
    }
    fn water_mask_mut(&mut self) -> Option<&mut Option<std::sync::Arc<Mask>>> {
        self.ocean
            .as_mut()
            .map(|s| &mut s.mask)
            .or_else(|| self.river.as_mut().map(|s| &mut s.mask))
    }
}
pub struct Sampler {
    grid: Grid,
    bytes: Vec<u8>,
}
impl Sampler {
    fn sample(&self, mut world: [f64; 2]) -> Option<bool> {
        let g = self.grid;
        world[0] += (g.min[0] + g.span[0] * 0.5 - world[0]).round();
        let uv = std::array::from_fn::<_, 2, _>(|i| (world[i] - g.min[i]) / g.span[i]);
        if !uv.iter().all(|v| (0.0..1.).contains(v)) {
            return None;
        }
        let index =
            (uv[1] * g.size[1] as f64) as usize * g.size[0] + (uv[0] * g.size[0] as f64) as usize;
        Some(self.bytes[index / 8] & (1 << (index % 8)) != 0)
    }
}
impl Mask {
    pub(crate) fn credit(&self) -> &'static str {
        if matches!(self.source.as_str(), BUNDLED_SOURCE | BUNDLED_RIVER_SOURCE) {
            BUNDLED_CREDIT
        } else {
            CREDIT
        }
    }

    pub(crate) fn encode(grid: Grid, cells: &[bool], zoom: u8, source: String) -> Result<Self> {
        ensure!(
            grid.valid() && cells.len() == grid.size[0] * grid.size[1],
            "Invalid water grid"
        );
        let mut bytes = vec![0u8; cells.len().div_ceil(8)];
        for (i, &wet) in cells.iter().enumerate() {
            if wet {
                bytes[i / 8] |= 1 << (i % 8);
            }
        }
        Ok(Self {
            grid,
            zoom,
            source,
            bits: STANDARD.encode(bytes),
        })
    }
    pub fn sampler(&self) -> Result<Sampler> {
        ensure!(
            self.grid.valid() && self.zoom <= 14 && self.source.len() <= 1024,
            "Invalid saved water scan"
        );
        let len = (self.grid.size[0] * self.grid.size[1]).div_ceil(8);
        ensure!(
            self.bits.len() == len.div_ceil(3) * 4,
            "Invalid saved water mask size"
        );
        let bytes = STANDARD.decode(&self.bits)?;
        ensure!(bytes.len() == len, "Truncated saved water mask");
        Ok(Sampler {
            grid: self.grid,
            bytes,
        })
    }
}
#[cfg(test)]
mod tests;
