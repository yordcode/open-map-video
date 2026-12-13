//! Inward opacity ramps for polygon fill and photo triangles.
use eframe::egui::{self, Mesh, Pos2, Shape, epaint::Vertex};
pub const MAX_VERTICES: usize = 600_000;
pub(crate) fn distance(p: Pos2, edges: &[[Pos2; 2]]) -> f32 {
    edges
        .iter()
        .map(|&[a, b]| {
            let d = b - a;
            let t = ((p - a).dot(d) / d.length_sq().max(1e-20)).clamp(0., 1.);
            p.distance(a + d * t)
        })
        .fold(f32::INFINITY, f32::min)
}
fn opacity(p: Pos2, edges: &[[Pos2; 2]], width: f32) -> f32 {
    (distance(p, edges) / width).clamp(0., 1.)
}
pub fn feather(mesh: &Mesh, edges: &[[Pos2; 2]], width: f32, limit: usize) -> Option<Mesh> {
    if !width.is_finite() || width < 0. {
        return None;
    }
    if width == 0. || edges.is_empty() {
        return Some(mesh.clone());
    }
    if edges.len() > 8192
        || !edges.iter().flatten().all(|p| p.is_finite())
        || !mesh.indices.len().is_multiple_of(3)
        || !mesh
            .vertices
            .iter()
            .all(|v| v.pos.is_finite() && v.uv.is_finite())
    {
        return None;
    }
    let mut out = Mesh::with_texture(mesh.texture_id);
    let mut work = 0usize;
    for indices in mesh.indices.as_chunks::<3>().0 {
        let mut pending = vec![[
            *mesh.vertices.get(indices[0] as usize)?,
            *mesh.vertices.get(indices[1] as usize)?,
            *mesh.vertices.get(indices[2] as usize)?,
        ]];
        while let Some(triangle) = pending.pop() {
            work = work.checked_add(edges.len() * 4)?;
            if work > 50_000_000 {
                return None;
            }
            let [a, b, c] = triangle;
            let ab = b.pos - a.pos;
            let ac = c.pos - a.pos;
            if (ab.x * ac.y - ab.y * ac.x).abs() < 1e-6 {
                continue;
            }
            let center = (a.pos.to_vec2() + b.pos.to_vec2() + c.pos.to_vec2()).to_pos2() / 3.;
            let radius = triangle
                .iter()
                .map(|v| v.pos.distance(center))
                .fold(0., f32::max);
            let opaque = distance(center, edges) - radius >= width;
            let (longest, [a, b, c]) = [[a, b, c], [b, c, a], [c, a, b]]
                .into_iter()
                .map(|edge @ [a, b, _]| (a.pos.distance(b.pos), edge))
                .max_by(|lhs, rhs| lhs.0.total_cmp(&rhs.0))
                .unwrap();
            if !opaque && longest > (width / 3.).max(0.5) {
                // Clipping can leave long, thin triangles. Bisect their long edge
                // without repeatedly refining the short dimension.
                let midpoint = crate::surface_clip::interpolate(a, b, 0.5);
                pending.extend([[a, midpoint, c], [midpoint, b, c]]);
                continue;
            }
            if out.vertices.len() + 3 > limit.min(MAX_VERTICES) {
                return None;
            }
            let base = out.vertices.len() as u32;
            out.indices.extend([base, base + 1, base + 2]);
            out.vertices.extend(triangle.map(|v| Vertex {
                color: if opaque {
                    v.color
                } else {
                    v.color.linear_multiply(opacity(v.pos, edges, width))
                },
                ..v
            }));
        }
    }
    Some(out)
}
/// Fill/photo producers emit only meshes; publish the entire group after successful refinement.
fn segments<'a>(paths: impl Iterator<Item = &'a Vec<Pos2>>) -> Vec<[Pos2; 2]> {
    paths
        .flat_map(|path| {
            path.windows(2)
                .map(|endpoints| [endpoints[0], endpoints[1]])
        })
        .collect()
}

pub fn apply<'a>(
    painter: &egui::Painter,
    from: egui::layers::ShapeIdx,
    paths: impl Iterator<Item = &'a Vec<Pos2>>,
    width: f32,
) -> bool {
    let edges = segments(paths);
    if width == 0. || edges.is_empty() {
        return true;
    }
    painter.ctx().graphics_mut(|graphics| {
        let list = graphics.entry(painter.layer_id());
        let end = list.next_idx();
        let mut updates = vec![];
        let mut count = 0;
        for i in from.0..end.0 {
            let mut original = None;
            list.mutate_shape(egui::layers::ShapeIdx(i), |entry| {
                original = Some(entry.shape.clone())
            });
            let Some(shape) = original else {
                continue;
            };
            let shape = match shape {
                Shape::Noop => Shape::Noop,
                Shape::Mesh(mesh) => {
                    let Some(mesh) = feather(&mesh, &edges, width, MAX_VERTICES - count) else {
                        return false;
                    };
                    count += mesh.vertices.len();
                    Shape::mesh(mesh)
                }
                _ => return false,
            };
            updates.push((egui::layers::ShapeIdx(i), shape));
        }
        for (i, shape) in updates {
            list.mutate_shape(i, |entry| entry.shape = shape);
        }
        true
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Color32, Mesh, Rect, TextureId, pos2};
    fn closed_edges(rings: &[Vec<Pos2>]) -> Vec<[Pos2; 2]> {
        rings
            .iter()
            .flat_map(|ring| {
                ring.iter()
                    .copied()
                    .zip(ring.iter().cycle().skip(1).copied())
                    .map(|(a, b)| [a, b])
            })
            .collect()
    }
    fn square() -> Mesh {
        let mut mesh = Mesh::with_texture(TextureId::Managed(42));
        mesh.add_rect_with_uv(
            Rect::from_min_max(pos2(0., 0.), pos2(100., 100.)),
            Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
            Color32::from_rgba_premultiplied(100, 50, 25, 128),
        );
        mesh
    }

    #[test]
    fn clipped_sliver_keeps_a_thin_feather_within_budget() {
        let mesh = Mesh {
            indices: vec![0, 1, 2],
            vertices: [pos2(0., 0.01), pos2(240., 0.03), pos2(240., 0.08)]
                .map(|pos| Vertex {
                    pos,
                    uv: Pos2::ZERO,
                    color: Color32::WHITE,
                })
                .to_vec(),
            ..Default::default()
        };
        let result = feather(&mesh, &[[Pos2::ZERO, pos2(240., 0.)]], 3., 32_768).unwrap();
        assert!(!result.indices.is_empty());
        assert!(result.vertices.iter().all(|v| v.color.a() < 10));
    }
    #[test]
    fn inward_ramp_preserves_texture_and_alpha() {
        let mesh = square();
        // add_rect vertex order follows perimeter; use explicit ring independent of mesh layout.
        let rings = vec![vec![
            pos2(0., 0.),
            pos2(100., 0.),
            pos2(100., 100.),
            pos2(0., 100.),
        ]];
        let edges = closed_edges(&rings);
        let output = feather(&mesh, &edges, 20., 200_000).unwrap();
        assert_eq!(output.texture_id, mesh.texture_id);
        assert!(output.vertices.len() > mesh.vertices.len());
        let mut transitional = 0;
        for v in &output.vertices {
            assert!(
                (v.uv.x - v.pos.x / 100.).abs() < 1e-5 && (v.uv.y - v.pos.y / 100.).abs() < 1e-5
            );
            let d = v.pos.x.min(v.pos.y).min(100. - v.pos.x).min(100. - v.pos.y);
            let k = (d / 20.).clamp(0., 1.);
            assert!((v.color.a() as f32 - 128. * k).abs() <= 1.1);
            for (actual, original) in v.color.to_array().into_iter().zip([100., 50., 25., 128.]) {
                assert!(
                    (actual as f32 - original * k).abs() <= 1.1,
                    "premultiplied color drift: {actual} expected {}",
                    original * k
                );
            }
            if k > 0.1 && k < 0.9 {
                transitional += 1;
            }
        }
        assert!(transitional > 20);
    }
    #[test]
    fn hole_edges_feather_and_zero_is_identity() {
        let mesh = square();
        let rings = vec![
            vec![
                pos2(0., 0.),
                pos2(100., 0.),
                pos2(100., 100.),
                pos2(0., 100.),
            ],
            vec![
                pos2(40., 40.),
                pos2(60., 40.),
                pos2(60., 60.),
                pos2(40., 60.),
            ],
        ];
        let edges = closed_edges(&rings);
        assert_eq!(feather(&mesh, &edges, 0., 200_000).unwrap(), mesh);
        assert_eq!(opacity(pos2(35., 50.), &edges, 10.), 0.5);
        assert_eq!(opacity(pos2(40., 50.), &edges, 10.), 0.);
        assert!(feather(&mesh, &edges, 10., 3).is_none());
        assert!(feather(&mesh, &edges, f32::NAN, 200_000).is_none());
    }
}
