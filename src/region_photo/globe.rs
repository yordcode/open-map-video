//! Globe-clipped photo coverage with texture coordinates in the original photo plane.
use crate::{geo::View, globe_region::GlobeClip, surface_clip::ClipSet, warp::Projection};
use egui::{Mesh, Pos2, Rect, Vec2};
use glam::DVec2;
use serde::{Deserialize, Serialize};

const MAX_TRIANGLES: usize = 1024;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
struct Point {
    position: [f64; 2],
    uv: [f64; 2],
}

/// Screen-space map for the visible part of a photo on the globe.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Patch {
    triangles: Vec<[Point; 3]>,
    aspect: f64,
}

impl Patch {
    pub fn empty(aspect: f64) -> Self {
        Self {
            triangles: Vec::new(),
            aspect,
        }
    }

    pub fn project(
        world: [[f64; 2]; 4],
        aspect: f64,
        clip: &GlobeClip<'_>,
        view: &View,
        rect: Rect,
    ) -> Option<Self> {
        if (0..2).any(|axis| {
            let span = world.iter().map(|p| p[axis] - world[0][axis]);
            span.clone().fold(0.0, f64::max) - span.fold(0.0, f64::min) > 1.0
        }) {
            return None;
        }
        let map = Projection::new(world)?;
        let mut patch = Self::empty(aspect);
        const CELLS: usize = 8;
        let mut grid = [[[0.0; 2]; CELLS + 1]; CELLS + 1];
        for (y, row) in grid.iter_mut().enumerate() {
            for (x, point) in row.iter_mut().enumerate() {
                *point = map.project([x as f64 / CELLS as f64, y as f64 / CELLS as f64])?;
            }
        }
        for y in 0..CELLS {
            for x in 0..CELLS {
                let cell = [
                    grid[y][x],
                    grid[y][x + 1],
                    grid[y + 1][x + 1],
                    grid[y + 1][x],
                ];
                clip.surface_cell(cell, |vertices, indices| {
                    let points = vertices
                        .iter()
                        .map(|vertex| {
                            let pixel = view.clip_to_screen(vertex.clip)?;
                            let position = Pos2::from(pixel) + rect.min.to_vec2();
                            let uv = map.inverse(vertex.world)?.map(|v| v.clamp(0.0, 1.0));
                            Some(Point {
                                position: [f64::from(position.x), f64::from(position.y)],
                                uv,
                            })
                        })
                        .collect::<Vec<_>>();
                    for triangle in indices.as_chunks::<3>().0 {
                        let [Some(a), Some(b), Some(c)] = triangle.map(|i| points[i]) else {
                            continue;
                        };
                        if area([a, b, c]).abs() > 1e-9 && patch.triangles.len() <= MAX_TRIANGLES {
                            patch.triangles.push([a, b, c]);
                        }
                    }
                });
            }
        }
        (patch.triangles.len() <= MAX_TRIANGLES).then_some(patch)
    }

    pub fn valid(&self) -> bool {
        (0.0001..=10_000.0).contains(&self.aspect)
            && self.triangles.len() <= MAX_TRIANGLES
            && self.triangles.iter().all(|&triangle| {
                area(triangle) != 0.0
                    && triangle.iter().all(|point| {
                        point.position.iter().all(|v| v.abs() <= 10_000.0)
                            && point.uv.iter().all(|v| (0.0..=1.0).contains(v))
                    })
            })
    }

    pub fn transform(&mut self, mut project: impl FnMut([f64; 2]) -> [f64; 2]) {
        for point in self.triangles.iter_mut().flatten() {
            point.position = project(point.position);
        }
    }

    pub fn style(&mut self, mut transform: impl FnMut(&mut [Pos2])) {
        for triangle in &mut self.triangles {
            let mut points = triangle.map(|p| pos(p.position));
            transform(&mut points);
            for (vertex, point) in triangle.iter_mut().zip(points) {
                vertex.position = [f64::from(point.x), f64::from(point.y)];
            }
        }
    }

    pub fn coverage(&self) -> Vec<Vec<[f64; 2]>> {
        self.triangles
            .iter()
            .map(|triangle| triangle.iter().map(|p| p.position).collect())
            .collect()
    }

    pub fn place(&self, region: Mesh, image_size: Vec2) -> Option<Mesh> {
        let triangles: Vec<_> = self
            .triangles
            .iter()
            .filter(|&&points| area(points).abs() > 1e-9)
            .collect();
        let cells = ClipSet::new(
            triangles
                .iter()
                .map(|p| p.map(|p| pos(p.position)).to_vec())
                .collect(),
        )?;
        cells.clip_map(&region, 131_072, |index, vertex| {
            let [a, b, c] = *triangles[index];
            let ab = DVec2::from(b.position) - DVec2::from(a.position);
            let ac = DVec2::from(c.position) - DVec2::from(a.position);
            let ap = DVec2::new(f64::from(vertex.pos.x), f64::from(vertex.pos.y))
                - DVec2::from(a.position);
            let det = ab.perp_dot(ac);
            let horizontal = ap.perp_dot(ac) / det;
            let vertical = ab.perp_dot(ap) / det;
            let uv = std::array::from_fn(|i| {
                a.uv[i] + horizontal * (b.uv[i] - a.uv[i]) + vertical * (c.uv[i] - a.uv[i])
            });
            vertex.uv = super::cover_uv(uv, self.aspect, image_size);
        })
    }
}

fn pos(point: [f64; 2]) -> Pos2 {
    Pos2::new(point[0] as f32, point[1] as f32)
}

fn area([a, b, c]: [Point; 3]) -> f64 {
    let origin = DVec2::from(a.position);
    (DVec2::from(b.position) - origin).perp_dot(DVec2::from(c.position) - origin)
}
