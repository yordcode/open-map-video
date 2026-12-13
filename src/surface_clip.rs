//! Convex-cell clipping for complete egui compositions.
use eframe::egui::{self, Color32, Mesh, Pos2, Rect, Shape, epaint::Vertex};
pub const MAX_VERTICES: usize = 2_000_000;
struct Cell {
    points: Vec<Pos2>,
    bounds: Rect,
}
pub struct ClipSet {
    cells: Vec<Cell>,
    grid: Option<Grid>,
}

#[derive(Clone, Copy)]
pub(crate) struct Grid {
    pub bounds: Rect,
    pub cols: usize,
    pub rows: usize,
}

impl Grid {
    pub fn cell(self, index: usize) -> Rect {
        let x = index % self.cols;
        let y = index / self.cols;
        let edge = |x, y| {
            self.bounds.min
                + self.bounds.size()
                    * egui::vec2(x as f32 / self.cols as f32, y as f32 / self.rows as f32)
        };
        Rect::from_min_max(edge(x, y), edge(x + 1, y + 1))
    }

    fn covering(self, bounds: Rect) -> impl Iterator<Item = usize> {
        let axis = |min: f32, max: f32, origin: f32, length: f32, divisions: usize| {
            let index = |value| (value - origin) / length * divisions as f32;
            let start = index(min).floor().clamp(0., divisions as f32) as usize;
            let end = index(max).ceil().clamp(0., divisions as f32) as usize;
            start..end
        };
        let x = axis(
            bounds.min.x,
            bounds.max.x,
            self.bounds.min.x,
            self.bounds.width(),
            self.cols,
        );
        let y = axis(
            bounds.min.y,
            bounds.max.y,
            self.bounds.min.y,
            self.bounds.height(),
            self.rows,
        );
        y.flat_map(move |y| x.clone().map(move |x| y * self.cols + x))
    }
}
fn cross(a: Pos2, b: Pos2, p: Pos2) -> f64 {
    let (a, b, p) = (
        [a.x as f64, a.y as f64],
        [b.x as f64, b.y as f64],
        [p.x as f64, p.y as f64],
    );
    (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
}
pub fn interpolate(a: Vertex, b: Vertex, t: f32) -> Vertex {
    let ca = a.color.to_array();
    let cb = b.color.to_array();
    let c: [u8; 4] =
        std::array::from_fn(|i| (ca[i] as f32 + (cb[i] as f32 - ca[i] as f32) * t).round() as u8);
    Vertex {
        pos: a.pos + (b.pos - a.pos) * t,
        uv: a.uv + (b.uv - a.uv) * t,
        color: Color32::from_rgba_premultiplied(c[0], c[1], c[2], c[3]),
    }
}
impl ClipSet {
    pub fn new(polygons: Vec<Vec<Pos2>>) -> Option<Self> {
        // Globe clipping can split a cell into multiple triangles at the limb.
        if polygons.len() > 1024 || polygons.iter().map(Vec::len).sum::<usize>() > 4096 {
            return None;
        }
        let mut cells = vec![];
        for mut p in polygons {
            if !(3..=4).contains(&p.len()) || !p.iter().all(|p| p.is_finite()) {
                return None;
            }
            let area = (0..p.len())
                .map(|i| {
                    let a = p[i];
                    let b = p[(i + 1) % p.len()];
                    a.x as f64 * b.y as f64 - b.x as f64 * a.y as f64
                })
                .sum::<f64>();
            if area.abs() < 1e-24 {
                return None;
            }
            if area < 0.0 {
                p.reverse();
            }
            if (0..p.len()).any(|i| {
                cross(p[i], p[(i + 1) % p.len()], p[(i + 2) % p.len()]) < -area.abs() * 1e-10
            }) {
                return None;
            }
            cells.push(Cell {
                bounds: Rect::from_points(&p),
                points: p,
            });
        }
        Some(Self { cells, grid: None })
    }

    pub(crate) fn grid(grid: Grid) -> Option<Self> {
        let count = grid.cols.checked_mul(grid.rows)?;
        if count == 0 || count > 16_384 || !grid.bounds.is_finite() || !grid.bounds.is_positive() {
            return None;
        }
        let cells = (0..count)
            .map(|index| {
                let bounds = grid.cell(index);
                Cell {
                    bounds,
                    points: vec![
                        bounds.min,
                        bounds.right_top(),
                        bounds.max,
                        bounds.left_bottom(),
                    ],
                }
            })
            .collect();
        Some(Self {
            cells,
            grid: Some(grid),
        })
    }
    #[cfg(test)]
    pub fn clip(&self, mesh: &Mesh) -> Option<Mesh> {
        self.clip_limit(mesh, MAX_VERTICES)
    }
    fn clip_limit(&self, mesh: &Mesh, limit: usize) -> Option<Mesh> {
        self.clip_map(mesh, limit, |_, _| {})
    }
    pub(crate) fn clip_map(
        &self,
        mesh: &Mesh,
        limit: usize,
        mut map: impl FnMut(usize, &mut Vertex),
    ) -> Option<Mesh> {
        if mesh.vertices.len() > MAX_VERTICES
            || !mesh.indices.len().is_multiple_of(3)
            || !mesh
                .vertices
                .iter()
                .all(|v| v.pos.is_finite() && v.uv.is_finite())
        {
            return None;
        }
        let mut output = Mesh::with_texture(mesh.texture_id);
        for triangle in mesh.indices.as_chunks::<3>().0 {
            let input = triangle
                .iter()
                .map(|i| mesh.vertices.get(*i as usize).copied())
                .collect::<Option<Vec<_>>>()?;
            let bounds = Rect::from_points(&input.iter().map(|v| v.pos).collect::<Vec<_>>());
            let indexed = self
                .grid
                .into_iter()
                .flat_map(|g| g.covering(bounds))
                .map(|i| (i, &self.cells[i]));
            let scanned = self
                .cells
                .iter()
                .enumerate()
                .take(if self.grid.is_none() {
                    self.cells.len()
                } else {
                    0
                })
                .filter(|(_, c)| c.bounds.intersects(bounds));
            for (index, cell) in indexed.chain(scanned) {
                let mut polygon = input.clone();
                for i in 0..cell.points.len() {
                    let (a, b) = (cell.points[i], cell.points[(i + 1) % cell.points.len()]);
                    let mut next = vec![];
                    if let Some(mut previous) = polygon.last().copied() {
                        for current in polygon {
                            let (before, after) =
                                (cross(a, b, previous.pos), cross(a, b, current.pos));
                            if (before >= 0.0) != (after >= 0.0) {
                                next.push(interpolate(
                                    previous,
                                    current,
                                    (before / (before - after)) as f32,
                                ));
                            }
                            if after >= 0.0 {
                                next.push(current);
                            }
                            previous = current;
                        }
                    }
                    polygon = next;
                    if polygon.len() < 3 {
                        break;
                    }
                }
                if polygon.len() < 3 {
                    continue;
                }
                let area = (1..polygon.len() - 1)
                    .map(|i| cross(polygon[0].pos, polygon[i].pos, polygon[i + 1].pos).abs())
                    .sum::<f64>();
                if area < 1e-9 {
                    continue;
                }
                if output.vertices.len() + polygon.len() > limit {
                    return None;
                }
                let base = output.vertices.len() as u32;
                for i in 1..polygon.len() - 1 {
                    output
                        .indices
                        .extend_from_slice(&[base, base + i as u32, base + i as u32 + 1]);
                }
                for v in &mut polygon {
                    map(index, v);
                }
                output.vertices.extend(polygon);
            }
        }
        Some(output)
    }
    /// Commit all clipped shapes together; an unsupported or oversized group becomes empty.
    pub fn apply(&self, painter: &egui::Painter, from: egui::layers::ShapeIdx) -> bool {
        self.apply_shaded(painter, from, |_| None)
    }

    /// Shade each clipped source primitive before the next one is drawn.
    pub fn apply_shaded(
        &self,
        painter: &egui::Painter,
        from: egui::layers::ShapeIdx,
        shade: impl FnMut(&mut Mesh) -> Option<Mesh>,
    ) -> bool {
        self.apply_layers(painter, from, shade)
    }

    pub(crate) fn apply_layers<Overlays: IntoIterator<Item = Mesh>>(
        &self,
        painter: &egui::Painter,
        from: egui::layers::ShapeIdx,
        shade: impl FnMut(&mut Mesh) -> Overlays,
    ) -> bool {
        Self::apply_meshes(
            painter,
            from,
            None,
            |mesh, _, limit| self.clip_limit(mesh, limit),
            shade,
        )
    }

    /// Bake any local scissor into the source before moving its clipped vertices.
    pub fn apply_mapped(
        &self,
        painter: &egui::Painter,
        from: egui::layers::ShapeIdx,
        outer: Rect,
        mut map: impl FnMut(usize, &mut Vertex),
    ) -> bool {
        Self::apply_meshes(
            painter,
            from,
            Some(outer),
            |mesh, local, limit| {
                let clipped = bake_scissor(mesh, local, outer)?;
                self.clip_map(&clipped, limit, &mut map)
            },
            |_| None::<Mesh>,
        )
    }

    fn apply_meshes<Overlays: IntoIterator<Item = Mesh>>(
        painter: &egui::Painter,
        from: egui::layers::ShapeIdx,
        outer: Option<Rect>,
        mut prepare: impl FnMut(&Mesh, Rect, usize) -> Option<Mesh>,
        mut shade: impl FnMut(&mut Mesh) -> Overlays,
    ) -> bool {
        let ctx = painter.ctx();
        let ppp = ctx.pixels_per_point();
        let options = ctx.tessellation_options(|o| *o);
        let font_size = ctx.fonts(|f| f.font_image_size());
        ctx.graphics_mut(|graphics| {
            let list = graphics.entry(painter.layer_id());
            let end = list.next_idx();
            let mut tess = egui::epaint::Tessellator::new(ppp, options, font_size, vec![]);
            let mut updates = vec![];
            let mut count = 0usize;
            let mut failed = false;
            for i in from.0..end.0 {
                let mut original = None;
                list.mutate_shape(egui::layers::ShapeIdx(i), |shape| {
                    original = Some(shape.clone())
                });
                let Some(mut original) = original else {
                    continue;
                };
                let local = original.clip_rect;
                if outer.is_some() {
                    original.clip_rect = Rect::EVERYTHING;
                }
                let mut shapes = vec![];
                for primitive in tess.tessellate_shapes(vec![original]) {
                    let egui::epaint::Primitive::Mesh(mesh) = primitive.primitive else {
                        failed = true;
                        break;
                    };
                    let Some(mut mesh) = prepare(&mesh, local, MAX_VERTICES.saturating_sub(count))
                    else {
                        failed = true;
                        break;
                    };
                    count += mesh.vertices.len();
                    if !mesh.indices.is_empty() {
                        let overlays = shade(&mut mesh);
                        shapes.push(Shape::mesh(mesh));
                        for overlay in overlays {
                            count += overlay.vertices.len();
                            if count > MAX_VERTICES {
                                failed = true;
                                break;
                            }
                            shapes.push(Shape::mesh(overlay));
                        }
                    }
                }
                if failed {
                    break;
                }
                updates.push((egui::layers::ShapeIdx(i), Shape::Vec(shapes)));
            }
            if failed {
                for i in from.0..end.0 {
                    list.reset_shape(egui::layers::ShapeIdx(i));
                }
                false
            } else {
                for (i, shape) in updates {
                    list.mutate_shape(i, |entry| {
                        entry.shape = shape;
                        if let Some(outer) = outer {
                            entry.clip_rect = outer;
                        }
                        entry.transform_after_tessellation = egui::emath::TSTransform::IDENTITY;
                    });
                }
                true
            }
        })
    }
}

fn bake_scissor(mesh: &Mesh, local: Rect, outer: Rect) -> Option<std::borrow::Cow<'_, Mesh>> {
    use std::borrow::Cow;
    if local == outer || local.contains_rect(mesh.calc_bounds()) {
        return Some(Cow::Borrowed(mesh));
    }
    if !local.is_positive() {
        return Some(Cow::Owned(Mesh::with_texture(mesh.texture_id)));
    }
    Some(Cow::Owned(
        ClipSet::new(vec![vec![
            local.min,
            local.right_top(),
            local.max,
            local.left_bottom(),
        ]])?
        .clip_limit(mesh, MAX_VERTICES)?,
    ))
}

/// Project the whole composition on two ordered planes while keeping source order on each.
pub(crate) fn project_stack(
    painter: &egui::Painter,
    from: egui::layers::ShapeIdx,
    outer: Rect,
    mut project: impl FnMut(&Mesh, usize, &mut [Vec<Mesh>; 2]) -> Option<()>,
) -> bool {
    let ctx = painter.ctx();
    let options = ctx.tessellation_options(|o| *o);
    let font = ctx.fonts(|f| f.font_image_size());
    let mut tess = egui::epaint::Tessellator::new(ctx.pixels_per_point(), options, font, vec![]);
    ctx.graphics_mut(|graphics| {
        let list = graphics.entry(painter.layer_id());
        let end = list.next_idx();
        let mut planes = [Vec::new(), Vec::new()];
        let mut written = 0;
        let result = (|| {
            for entry in list.all_entries().skip(from.0) {
                let local = entry.clip_rect;
                let mut entry = entry.clone();
                entry.clip_rect = Rect::EVERYTHING;
                for primitive in tess.tessellate_shapes(vec![entry]) {
                    let egui::epaint::Primitive::Mesh(mesh) = primitive.primitive else {
                        return None;
                    };
                    let mesh = bake_scissor(&mesh, local, outer)?;
                    let counts = [planes[0].len(), planes[1].len()];
                    project(&mesh, MAX_VERTICES - written, &mut planes)?;
                    written += planes
                        .iter()
                        .zip(counts)
                        .flat_map(|(p, n)| &p[n..])
                        .map(|m| m.vertices.len())
                        .sum::<usize>();
                    if written > MAX_VERTICES {
                        return None;
                    }
                }
            }
            Some(())
        })();
        if result.is_none() {
            return false;
        }
        for i in from.0..end.0 {
            list.reset_shape(egui::layers::ShapeIdx(i));
        }
        for mesh in planes.into_iter().flatten() {
            if !mesh.indices.is_empty() {
                list.add(outer, Shape::mesh(mesh));
            }
        }
        true
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Color32, Mesh, TextureId, pos2};
    fn square() -> Mesh {
        let mut mesh = Mesh::with_texture(TextureId::Managed(42));
        mesh.add_rect_with_uv(
            eframe::egui::Rect::from_min_max(pos2(-2.0, -2.0), pos2(2.0, 2.0)),
            eframe::egui::Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            Color32::from_rgba_premultiplied(100, 50, 25, 128),
        );
        mesh
    }

    #[test]
    fn indexed_grid_clips_the_same_triangles_and_uvs_as_individual_cells() {
        let grid = Grid {
            bounds: Rect::from_min_max(pos2(-4., -3.), pos2(4., 3.)),
            cols: 8,
            rows: 6,
        };
        let indexed = ClipSet::grid(grid).unwrap();
        let polygons = (0..grid.cols * grid.rows)
            .map(|i| {
                let r = grid.cell(i);
                vec![r.min, r.right_top(), r.max, r.left_bottom()]
            })
            .collect();
        let compact = ClipSet::new(polygons).unwrap();
        let map = |i, v: &mut Vertex| {
            v.pos.x += i as f32 * 0.1;
            v.pos.y -= i as f32 * 0.08;
        };
        let mesh = square();
        let expected = compact.clip_map(&mesh, MAX_VERTICES, map).unwrap();
        let actual = indexed.clip_map(&mesh, MAX_VERTICES, map).unwrap();
        assert_eq!(actual, expected);
    }
    fn area(mesh: &Mesh) -> f32 {
        mesh.indices
            .as_chunks::<3>()
            .0
            .iter()
            .map(|t| {
                let (a, b, c) = (
                    mesh.vertices[t[0] as usize].pos,
                    mesh.vertices[t[1] as usize].pos,
                    mesh.vertices[t[2] as usize].pos,
                );
                ((b - a).x * (c - a).y - (b - a).y * (c - a).x).abs() * 0.5
            })
            .sum()
    }
    #[test]
    fn clipped_mesh_has_known_area_and_preserves_uv_color_and_texture() {
        let clip = ClipSet::new(vec![vec![
            pos2(0.0, -1.0),
            pos2(1.0, 0.0),
            pos2(0.0, 1.0),
            pos2(-1.0, 0.0),
        ]])
        .unwrap();
        let result = clip.clip(&square()).unwrap();
        assert!((area(&result) - 2.0).abs() < 1e-5);
        assert_eq!(result.texture_id, TextureId::Managed(42));
        for v in result.vertices {
            assert!((v.pos.x.abs() + v.pos.y.abs()) <= 1.00001);
            assert!(
                (v.uv.x - (v.pos.x + 2.0) / 4.0).abs() < 1e-6
                    && (v.uv.y - (v.pos.y + 2.0) / 4.0).abs() < 1e-6
            );
            assert_eq!(v.color, Color32::from_rgba_premultiplied(100, 50, 25, 128));
        }
    }
    #[test]
    fn disjoint_cells_keep_gap_and_invalid_cells_or_excess_output_fail_closed() {
        let cells = vec![
            vec![
                pos2(-2.0, -1.0),
                pos2(-1.0, -1.0),
                pos2(-1.0, 1.0),
                pos2(-2.0, 1.0),
            ],
            vec![
                pos2(1.0, -1.0),
                pos2(2.0, -1.0),
                pos2(2.0, 1.0),
                pos2(1.0, 1.0),
            ],
        ];
        let clip = ClipSet::new(cells).unwrap();
        let result = clip.clip(&square()).unwrap();
        assert!((area(&result) - 4.0).abs() < 1e-5);
        assert!(
            result
                .vertices
                .iter()
                .all(|v| v.pos.x <= -0.99999 || v.pos.x >= 0.99999)
        );
        assert!(clip.clip_limit(&square(), 4).is_none());
        assert!(
            ClipSet::new(vec![vec![
                pos2(0.0, 0.0),
                pos2(1.0, 1.0),
                pos2(0.0, 1.0),
                pos2(1.0, 0.0)
            ]])
            .is_none()
        );
        assert!(
            ClipSet::new(vec![vec![
                pos2(0.0, 0.0),
                pos2(f32::NAN, 0.0),
                pos2(0.0, 1.0)
            ]])
            .is_none()
        );
        assert!(
            ClipSet::new(vec![])
                .unwrap()
                .clip(&square())
                .unwrap()
                .indices
                .is_empty()
        );
    }
    #[test]
    fn clipping_holed_mesh_preserves_the_hole() {
        let outer = [
            pos2(-2.0, -2.0),
            pos2(2.0, -2.0),
            pos2(2.0, 2.0),
            pos2(-2.0, 2.0),
        ];
        let holes = vec![vec![
            pos2(-1.0, -1.0),
            pos2(1.0, -1.0),
            pos2(1.0, 1.0),
            pos2(-1.0, 1.0),
        ]];
        let (points, indices) = crate::region::triangulate_with_holes(&outer, &holes);
        let mesh = Mesh {
            indices,
            vertices: points
                .into_iter()
                .map(|p| eframe::egui::epaint::Vertex {
                    pos: p,
                    uv: pos2(0.0, 0.0),
                    color: Color32::WHITE,
                })
                .collect(),
            ..Default::default()
        };
        let clip = ClipSet::new(vec![vec![
            pos2(0.0, -2.0),
            pos2(2.0, -2.0),
            pos2(2.0, 2.0),
            pos2(0.0, 2.0),
        ]])
        .unwrap();
        assert!((area(&clip.clip(&mesh).unwrap()) - 6.0).abs() < 1e-5);
    }
}
