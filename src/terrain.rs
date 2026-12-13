//! Mapzen Terrarium tiles for terrain colour and elevation.
use crate::{
    geo::{EARTH_RADIUS_METRES, TileId},
    project::MapStyle,
    tiles::{TileCache, TileKey, TileState},
};
use egui::{Color32, ColorImage};
use glam::Vec3;
use std::{collections::HashMap, sync::Arc};

/// Use the same raw tile selection throughout one paint pass. A worker may
/// publish a finer tile while the pass is drawing another style or shutter sample.
#[derive(Default)]
pub(crate) struct FrameTiles {
    states: HashMap<TileId, TileState>,
}

impl FrameTiles {
    pub fn clear(&mut self) {
        self.states.clear();
    }

    pub fn get(&mut self, tiles: &TileCache, id: TileId) -> TileState {
        self.states
            .entry(id)
            .or_insert_with(|| {
                tiles.get(TileKey {
                    url: MapStyle::Terrain.url(),
                    id,
                })
            })
            .clone()
    }
}

/// Elevations used by a specific view. Parent imagery and terrain refer to
/// identical source UVs even when the requested tile is overzoomed.
pub(crate) struct Relief {
    sources: HashMap<TileId, TileId>,
    levels: Vec<u8>,
    mesh_level: Option<u8>,
    rasters: HashMap<TileId, Arc<ColorImage>>,
}

impl Relief {
    pub fn new(frame: &mut FrameTiles, tiles: &TileCache, ids: &[TileId]) -> Self {
        let mut relief = Self {
            sources: HashMap::new(),
            levels: Vec::new(),
            mesh_level: shared_mesh_level(ids),
            rasters: HashMap::new(),
        };
        for &id in ids {
            let (source, image) = match frame.get(tiles, id) {
                TileState::Ready(image) => (id, image),
                TileState::Fallback { source, image } => (source, image),
                _ => continue,
            };
            relief.sources.insert(id, source);
            if !relief.levels.contains(&id.z) {
                relief.levels.push(id.z);
            }
            relief.rasters.entry(source).or_insert(image);
        }
        relief.levels.sort_unstable();
        relief
    }

    pub fn subdivisions(&self, id: TileId) -> usize {
        self.mesh_level.map_or_else(
            || crate::geo::tile_subdivisions(id),
            |level| 1 << (level - id.z),
        )
    }

    pub fn has_data(&self) -> bool {
        !self.rasters.is_empty()
    }

    pub fn metres(&self, id: TileId, [u, v]: [f32; 2]) -> f64 {
        let sample = |tile: TileId, uv: [f32; 2]| -> Option<f32> {
            let source = *self.sources.get(&tile)?;
            let [min, max] = tile.uv_in(source);
            let image = &self.rasters[&source];
            let uv = std::array::from_fn(|axis| min[axis] + uv[axis] * (max[axis] - min[axis]));
            Some(sample_grid(image.size, uv, |index| {
                elevation(image.pixels[index])
            }))
        };
        if u > 0. && u < 1. && v > 0. && v < 1. {
            return f64::from(sample(id, [u, v]).unwrap_or_default());
        }
        // Find every visible tile touching this point, including finer tiles
        // meeting a coarse edge. UVs use the unwrapped column at the dateline.
        let mut sum = 0.;
        let mut count = 0.;
        let touching = |p: f64| {
            let tile = p.floor() as i64;
            let first = if p.fract() == 0. { tile - 1 } else { tile };
            first..=tile
        };
        for &z in &self.levels {
            let span = 1_i64 << z;
            let scale = span as f64 / f64::from(1_u32 << id.z);
            let x = (f64::from(id.x) + f64::from(u)) * scale;
            let y = (f64::from(id.y) + f64::from(v)) * scale;
            for row in touching(y).filter(|row| (0..span).contains(row)) {
                for col in touching(x) {
                    if let Some(value) = sample(
                        TileId {
                            z,
                            x: col.rem_euclid(span) as u32,
                            y: row as u32,
                        },
                        [(x - col as f64) as f32, (y - row as f64) as f32],
                    ) {
                        sum += f64::from(value);
                        count += 1.;
                    }
                }
            }
        }
        if count == 0. { 0. } else { sum / count }
    }
}

/// Choose the finest common world-space grid within the mesh budget.
/// Keep at least four cells on a fine tile even at a steep camera pitch.
fn shared_mesh_level(ids: &[TileId]) -> Option<u8> {
    let finest_tile = ids.iter().map(|id| id.z).max()?;
    let coarsest_tile = ids.iter().map(|id| id.z).min()?;
    let finest_grid = ids
        .iter()
        .map(|&id| id.z + crate::geo::tile_subdivisions(id).ilog2() as u8)
        .max()?
        .min(coarsest_tile + 6);
    (finest_tile + 2..=finest_grid).rev().find(|&level| {
        ids.iter()
            .map(|id| 1_u64 << ((level - id.z) * 2))
            .sum::<u64>()
            <= 48_000
    })
}

fn elevation(pixel: Color32) -> f32 {
    let [r, g, b, _] = pixel.to_srgba_unmultiplied();
    (f32::from(r) - 128.) * 256. + f32::from(g) + f32::from(b) / 256.
}

/// Decoded heights at the centers of the source raster's texels. Interpolate
/// the height after decoding so fractional positions across RGB carries agree
/// with the raster's coordinate system.
pub(crate) struct HeightGrid {
    size: [usize; 2],
    metres: Vec<f32>,
}

impl HeightGrid {
    pub fn new(image: &ColorImage) -> Self {
        Self {
            size: image.size,
            metres: image.pixels.iter().copied().map(elevation).collect(),
        }
    }

    pub fn sample(&self, uv: [f32; 2]) -> f32 {
        sample_grid(self.size, uv, |index| self.metres[index])
    }
}

fn sample_grid([width, height]: [usize; 2], [u, v]: [f32; 2], at: impl Fn(usize) -> f32) -> f32 {
    if width == 0 || height == 0 || !u.is_finite() || !v.is_finite() {
        return 0.;
    }
    let x = (u * width as f32 - 0.5).clamp(0., (width - 1) as f32);
    let y = (v * height as f32 - 0.5).clamp(0., (height - 1) as f32);
    let (left, top) = (x as usize, y as usize);
    let (dx, dy) = (x - left as f32, y - top as f32);
    let northwest = at(top * width + left);
    if dx == 0. && dy == 0. {
        return northwest;
    }
    let right = (left + 1).min(width - 1);
    let bottom = (top + 1).min(height - 1);
    let northeast = at(top * width + right);
    let southwest = at(bottom * width + left);
    let southeast = at(bottom * width + right);
    let north = northwest + (northeast - northwest) * dx;
    let south = southwest + (southeast - southwest) * dx;
    north + (south - north) * dy
}

fn land_color(metres: f32) -> Vec3 {
    let bands = [
        (0., [151., 175., 130.]),
        (250., [170., 185., 138.]),
        (900., [193., 183., 143.]),
        (2200., [209., 186., 155.]),
        (3600., [225., 212., 188.]),
        (5200., [244., 241., 229.]),
    ];
    for pair in bands.windows(2) {
        let [(low, a), (high, b)] = [pair[0], pair[1]];
        if metres < high {
            let t = ((metres - low) / (high - low)).clamp(0., 1.);
            return Vec3::from_array(a).lerp(Vec3::from_array(b), t);
        }
    }
    Vec3::from_array(bands[bands.len() - 1].1)
}

fn metres_per_pixel(tile: TileId, row: usize, size: [usize; 2]) -> [f32; 2] {
    let side = 2_f64.powi(i32::from(tile.z));
    let y = (f64::from(tile.y) + (row as f64 + 0.5) / size[1] as f64) / side;
    let latitude_scale = (std::f64::consts::PI * (1. - 2. * y)).cosh().recip();
    let tile_metres = (std::f64::consts::TAU * EARTH_RADIUS_METRES * latitude_scale / side) as f32;
    size.map(|pixels| tile_metres / pixels as f32)
}

pub(crate) fn shade(image: &mut ColorImage, tile: TileId) {
    let [width, height] = image.size;
    if width == 0 || height == 0 {
        return;
    }
    let heights = HeightGrid::new(image);
    let sample = |x, y| heights.metres[y * width + x];
    let sunlight = Vec3::new(-0.48, -0.48, 0.74).normalize();
    for y in 0..height {
        let [dx, dy] = metres_per_pixel(tile, y, image.size);
        let (top, bottom) = (y.saturating_sub(1), (y + 1).min(height - 1));
        for x in 0..width {
            let (left, right) = (x.saturating_sub(1), (x + 1).min(width - 1));
            let gradient_x =
                (sample(right, y) - sample(left, y)) / (dx * (right - left).max(1) as f32);
            let gradient_y =
                (sample(x, bottom) - sample(x, top)) / (dy * (bottom - top).max(1) as f32);
            let normal = Vec3::new(-gradient_x, -gradient_y, 1.).normalize();
            let light = 0.61 + 0.46 * normal.dot(sunlight).max(0.);
            let metres = heights.sample([
                (x as f32 + 0.5) / width as f32,
                (y as f32 + 0.5) / height as f32,
            ]);
            let color = if metres < 0. {
                Vec3::new(58., 101., 132.).lerp(
                    Vec3::new(143., 186., 198.),
                    (1. + metres / 3000.).clamp(0., 1.),
                )
            } else {
                land_color(metres)
            };
            let [r, g, b] = (color * light)
                .clamp(Vec3::ZERO, Vec3::splat(255.))
                .to_array()
                .map(|value| value.round() as u8);
            image.pixels[y * width + x] = Color32::from_rgb(r, g, b);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arriving_elevation_tile_is_shared_by_the_next_pass() {
        use std::sync::Arc;

        let id = TileId {
            z: 12,
            x: 3183,
            y: 1828,
        };
        let tiles = TileCache::without_workers(Default::default());
        let mut frame = FrameTiles::default();
        assert!(matches!(frame.get(&tiles, id), TileState::Loading));
        let image = Arc::new(ColorImage::filled([2, 2], Color32::from_rgb(129, 0, 0)));
        tiles.insert_ready(
            TileKey {
                url: MapStyle::Terrain.url(),
                id,
            },
            image.clone(),
        );
        assert!(matches!(frame.get(&tiles, id), TileState::Loading));

        frame.clear();
        assert!(
            matches!(frame.get(&tiles, id), TileState::Ready(found) if Arc::ptr_eq(&image, &found))
        );
    }

    #[test]
    fn steep_views_can_reduce_grid_density_without_reintroducing_t_junctions() {
        let coarse = TileId { z: 6, x: 49, y: 29 };
        let fine = TileId {
            z: 10,
            x: 800,
            y: 464,
        };
        // The default fine grid would require 128 cells per coarse edge.
        let grid = shared_mesh_level(&[coarse, fine]).unwrap();
        assert_eq!(grid, 12);
        assert_eq!(1 << (grid - coarse.z), 16 * (1 << (grid - fine.z)));
        let too_fine = TileId {
            z: 11,
            x: 1600,
            y: 928,
        };
        assert_eq!(shared_mesh_level(&[coarse, too_fine]), None);
    }

    #[test]
    fn mixed_zoom_edges_share_heights_at_the_dateline() {
        let coarse = TileId { z: 1, x: 1, y: 0 };
        let upper = TileId { z: 2, x: 0, y: 0 };
        let lower = TileId { z: 2, x: 0, y: 1 };
        let relief = Relief {
            levels: vec![1, 2],
            mesh_level: shared_mesh_level(&[coarse, upper, lower]),
            sources: [coarse, upper, lower].map(|id| (id, id)).into(),
            rasters: [(coarse, 10), (upper, 20), (lower, 30)]
                .map(|(id, height)| {
                    (
                        id,
                        Arc::new(ColorImage::filled(
                            [2, 2],
                            Color32::from_rgb(128, height, 0),
                        )),
                    )
                })
                .into(),
        };
        assert_eq!(relief.subdivisions(coarse), 2 * relief.subdivisions(upper));
        let coarse_steps = relief.subdivisions(coarse);
        let fine_steps = relief.subdivisions(upper);
        for row in 0..=fine_steps {
            assert_eq!(
                relief.metres(coarse, [1., row as f32 / coarse_steps as f32]),
                relief.metres(upper, [0., row as f32 / fine_steps as f32]),
            );
        }
        assert_eq!(relief.metres(coarse, [1., 0.25]), 15.);
        assert_eq!(relief.metres(upper, [0., 0.5]), 15.);
        assert_eq!(relief.metres(coarse, [1., 0.5]), 20.);
        assert_eq!(relief.metres(upper, [0., 1.]), 20.);
        assert_eq!(relief.metres(lower, [0., 0.]), 20.);
        assert_eq!(relief.metres(coarse, [1., 0.75]), 20.);
        assert_eq!(relief.metres(lower, [0., 0.5]), 20.);
    }

    #[test]
    fn terrarium_decodes_fractional_and_negative_heights() {
        assert_eq!(elevation(Color32::from_rgb(128, 0, 0)), 0.);
        assert_eq!(elevation(Color32::from_rgb(127, 255, 128)), -0.5);
        assert_eq!(elevation(Color32::from_rgb(129, 24, 64)), 280.25);
    }

    #[test]
    fn child_texture_coordinates_interpolate_parent_heights() {
        let heights = HeightGrid::new(&ColorImage::new(
            [2, 2],
            [[127, 255, 0], [128, 1, 0], [128, 255, 0], [129, 1, 0]]
                .map(|[r, g, b]| Color32::from_rgb(r, g, b))
                .to_vec(),
        ));
        let source = TileId { z: 0, x: 0, y: 0 };
        let child = TileId { z: 1, x: 0, y: 1 };
        let [origin, end] = child.uv_in(source);
        assert_eq!(origin, [0., 0.5]);
        assert_eq!(end, [0.5, 1.]);
        assert_eq!(heights.sample(origin), 127.);
        assert_eq!(heights.sample(end), 256.);
        assert_eq!(heights.sample([0.5, 0.5]), 128.);
        assert_eq!(heights.sample([0.25, 0.25]), -1.);
    }

    #[test]
    fn planar_slope_keeps_its_shading_at_a_tile_edge() {
        let ramp = |offset: u8| {
            ColorImage::new(
                [3, 1],
                (0..3)
                    .map(|i| Color32::from_rgb(129, offset + 3 * i, 0))
                    .collect(),
            )
        };
        let mut west = ramp(20);
        let mut east = ramp(26);
        shade(
            &mut west,
            TileId {
                z: 15,
                x: 10,
                y: 14000,
            },
        );
        shade(
            &mut east,
            TileId {
                z: 15,
                x: 11,
                y: 14000,
            },
        );
        assert_eq!(west.pixels[2], east.pixels[0]);
        assert_ne!(west.pixels[2], Color32::from_rgb(129, 26, 0));
    }
}
