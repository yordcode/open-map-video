//! Clip-space geometry for the visible base map.
use crate::{
    geo::{TileId, View, tile_subdivisions},
    globe_region::GlobeClip,
};
use anyhow::{Result, ensure};
use glam::DVec4;
use openmapvideo_model3d::model_surface::Occluder;

pub(crate) fn surface_mesh(view: &View) -> Result<Occluder> {
    surface_mesh_with_clip(view, GlobeClip::new(view).as_ref())
}

pub(crate) fn surface_mesh_with_clip(
    view: &View,
    globe: Option<&GlobeClip<'_>>,
) -> Result<Occluder> {
    let mut mesh = Occluder::default();
    for tile in view.visible_tiles(19) {
        for copy in view.tile_copies() {
            let mut exceeds_budget = false;
            tile_triangles(
                view,
                globe,
                tile,
                copy,
                tile_subdivisions(tile),
                |_| 0.,
                |vertices, indices| {
                    if exceeds_budget
                        || mesh.vertices.len() + vertices.len() > 1_000_000
                        || mesh.indices.len() + indices.len() > 6_000_000
                    {
                        exceeds_budget = true;
                        return;
                    }
                    append_triangles(&mut mesh, vertices, indices);
                },
            );
            ensure!(!exceeds_budget, "Map depth geometry exceeds budget");
        }
    }
    mesh.validate()?;
    Ok(mesh)
}

pub(crate) fn append_triangles(mesh: &mut Occluder, vertices: &[TileVertex], indices: &[u32]) {
    let base = mesh.vertices.len() as u32;
    mesh.vertices
        .extend(vertices.iter().map(|v| v.clip.as_vec4().to_array()));
    mesh.indices.extend(indices.iter().map(|&i| base + i));
}

pub(crate) struct TileVertex {
    pub uv: [f32; 2],
    pub clip: DVec4,
}

/// Emit the same tile vertices and triangles for color and depth. Elevation
/// comes from the raw tile snapshot, in metres, and shares the texture UVs.
pub(crate) fn tile_triangles(
    view: &View,
    globe: Option<&GlobeClip<'_>>,
    tile: TileId,
    copy: i32,
    subdivisions: usize,
    height: impl Fn([f32; 2]) -> f64,
    mut emit: impl FnMut(&[TileVertex], &[u32]),
) {
    if let Some(globe) = globe {
        let scale = f64::from(1_u32 << tile.z);
        let mut projected = Vec::new();
        let mut triangles = Vec::new();
        globe.tile_cells(tile, subdivisions, |vertices, indices| {
            projected.clear();
            triangles.clear();
            for vertex in vertices {
                let [x, y] = vertex.world;
                let uv = [
                    (x * scale - f64::from(tile.x)).clamp(0., 1.) as f32,
                    (y * scale - f64::from(tile.y)).clamp(0., 1.) as f32,
                ];
                let clip = view.raise_surface_clip(vertex.clip, vertex.world, height(uv));
                if view.clip_to_screen(clip).is_none() {
                    return;
                }
                projected.push(TileVertex { uv, clip });
            }
            triangles.extend(indices.iter().map(|&i| i as u32));
            emit(&projected, &triangles);
        });
    } else {
        let (vertices, indices) = flat_tile(view, tile, copy, subdivisions, height);
        emit(&vertices, &indices);
    }
}

fn flat_tile(
    view: &View,
    tile: TileId,
    copy: i32,
    n: usize,
    height: impl Fn([f32; 2]) -> f64,
) -> (Vec<TileVertex>, Vec<u32>) {
    let mut vertices = Vec::with_capacity((n + 1) * (n + 1));
    let mut triangles = Vec::with_capacity(6 * n * n);
    let mut indices = vec![None; (n + 1) * (n + 1)];
    for y in 0..=n {
        for x in 0..=n {
            let uv = [x as f32 / n as f32, y as f32 / n as f32];
            if let Some(clip) = view.tile_clip_at_height(tile, uv, copy, height(uv)) {
                indices[y * (n + 1) + x] = Some(vertices.len() as u32);
                vertices.push(TileVertex { uv, clip });
            }
        }
    }
    for y in 0..n {
        for x in 0..n {
            let top = y * (n + 1) + x;
            let bottom = top + n + 1;
            if let [Some(a), Some(b), Some(c), Some(d)] = [
                indices[top],
                indices[top + 1],
                indices[bottom],
                indices[bottom + 1],
            ] {
                triangles.extend([a, b, c, b, d, c]);
            }
        }
    }
    (vertices, triangles)
}

#[cfg(test)]
#[path = "map_depth_tests.rs"]
mod tests;
