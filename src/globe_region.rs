use crate::geo::{LonLat, TileId, View, smooth_closed, to_lonlat, to_world};
use crate::project::Region;
use egui::{Pos2, Rect, Vec2};
use glam::DVec4;
use i_overlay::{
    core::{
        fill_rule::FillRule,
        overlay::{IntOverlayOptions, Overlay},
        overlay_rule::OverlayRule,
        solver::Solver,
    },
    float::single::SingleFloatOverlay,
    i_float::int::point::IntPoint,
    vector::edge::{SUBJ_LEFT, SUBJ_RIGHT, VectorShape},
};
use std::f64::consts::{FRAC_PI_2, PI, TAU};

type Ring = Vec<[f64; 2]>;
type Polygon = Vec<Ring>;

pub(crate) struct ProjectedRegion {
    pub outer: Vec<Pos2>,
    pub holes: Vec<Vec<Pos2>>,
    /// True for a synthetic edge from this vertex to the next vertex in its ring.
    pub cuts: Vec<Vec<bool>>,
    pub labels: bool,
}

impl ProjectedRegion {
    pub(crate) fn outlines(&self) -> Vec<Vec<Vec<Pos2>>> {
        std::iter::once(&self.outer)
            .chain(&self.holes)
            .zip(&self.cuts)
            .map(|(points, cuts)| outline_paths(points, cuts))
            .collect()
    }
}

/// Follow source edges without closing a path across a camera cut.
pub(crate) fn outline_paths(points: &[Pos2], cuts: &[bool]) -> Vec<Vec<Pos2>> {
    if points.is_empty() {
        return vec![];
    }
    let n = points.len();
    let start = cuts.iter().position(|&cut| cut).map_or(0, |i| (i + 1) % n);
    let mut paths = vec![];
    let mut path = vec![];
    for offset in 0..n {
        let i = (start + offset) % n;
        if !cuts.get(i).copied().unwrap_or(false) {
            if path.is_empty() {
                path.push(points[i]);
            }
            path.push(points[(i + 1) % n]);
        } else if !path.is_empty() {
            paths.push(std::mem::take(&mut path));
        }
    }
    if !path.is_empty() {
        paths.push(path);
    }
    paths
}

pub(crate) struct GlobeClip<'a> {
    view: &'a View,
    left: f64,
    domain: Vec<Vec<Vec<IntPoint<i64>>>>,
    top: f64,
    depth_gradient: f64,
}

#[derive(Clone, Copy)]
pub(crate) struct SurfaceVertex {
    pub world: [f64; 2],
    pub clip: DVec4,
}

impl<'a> GlobeClip<'a> {
    pub(crate) fn new(view: &'a View) -> Option<Self> {
        if view.globe_factor() == 0. {
            return None;
        }
        let left = view.globe_seam_center() - 0.5;
        let top = to_world([0., 90.])[1];
        let bottom = 1. - top;
        let chart = vec![
            [left, top],
            [left + 1., top],
            [left + 1., bottom],
            [left, bottom],
        ];
        let ([lon, lat], angle) = view.globe_cap();
        let complement = angle > FRAC_PI_2;
        let (longitude, latitude, radius) = if complement {
            (lon + 180., -lat, PI - angle)
        } else {
            (lon, lat, angle)
        };
        let longitude = ((longitude + 180.) / 360. - left).rem_euclid(1.) + left;
        let contour = cap_contour(longitude, latitude.to_radians(), radius, top, bottom);
        let copies: Polygon = [-1., 0., 1.]
            .into_iter()
            .filter(|_| !contour.is_empty())
            .map(|shift| contour.iter().map(|&[x, y]| [x + shift, y]).collect())
            .collect();
        let rule = if complement {
            OverlayRule::Difference
        } else {
            OverlayRule::Intersect
        };
        let mut domain = chart.overlay_as::<i64>(&copies, rule, FillRule::EvenOdd);
        let mut front = Vec::new();
        let depth_gradient = view.globe_depth_gradient_bound();
        if !depth_cells(
            view,
            [left, top],
            [left + 1., bottom],
            depth_gradient,
            0,
            &mut front,
        ) {
            // Cells share edges and winding. Resolve the internal edges in the same
            // operation that intersects the geographic cap.
            domain = domain.overlay_as::<i64>(&front, OverlayRule::Intersect, FillRule::NonZero);
        }
        let domain = domain
            .iter()
            .map(|shape| {
                shape
                    .iter()
                    .map(|ring| ring.iter().copied().map(grid_point).collect())
                    .collect()
            })
            .collect();
        Some(Self {
            view,
            left,
            domain,
            top,
            depth_gradient,
        })
    }

    /// Clip one tessellated cell in Mercator. Keep the original world copy for
    /// texture lookup, and retain homogeneous depth from the displayed copy.
    pub(crate) fn surface_cell(
        &self,
        quad: [[f64; 2]; 4],
        emit: impl FnMut(&[SurfaceVertex], &[usize]),
    ) {
        self.surface_piece(quad, &[0, 1, 3, 1, 2, 3], &self.domain, emit);
    }

    /// Shared cells for the visible map tiles and their depth surface.
    /// Keep UVs in the tile's original world copy, including at a wrapped seam.
    pub(crate) fn tile_cells(
        &self,
        tile: TileId,
        n: usize,
        mut emit: impl FnMut(&[SurfaceVertex], &[usize]),
    ) {
        let scale = f64::from(1_u32 << tile.z);
        let world = |x, y| {
            [
                (f64::from(tile.x) + x as f64 / n as f64) / scale,
                (f64::from(tile.y) + y as f64 / n as f64) / scale,
            ]
        };
        let min = world(0, 0);
        let max = world(n, n);
        let center = world(n / 2, n / 2);
        let radius = 0.5 * std::f64::consts::SQRT_2 / scale;
        let cap = self.view.globe_cap_margin(center);
        let cap_bound = TAU * radius;
        if cap < -cap_bound || max[1] < self.top || min[1] > 1. - self.top {
            return;
        }
        let shift = (self.left + 0.5 - center[0]).round();
        let depth = self.view.globe_depth_margin([center[0] + shift, center[1]]);
        if cap > cap_bound
            && depth > self.depth_gradient * radius
            && min[0] + shift >= self.left
            && max[0] + shift <= self.left + 1.
            && min[1] >= self.top
            && max[1] <= 1. - self.top
        {
            let mut vertices = Vec::with_capacity((n + 1) * (n + 1));
            let mut indices = Vec::with_capacity(n * n * 6);
            for y in 0..=n {
                for x in 0..=n {
                    let p = world(x, y);
                    vertices.push(SurfaceVertex {
                        world: p,
                        clip: self.view.globe_contour_clip([p[0] + shift, p[1]]),
                    });
                    if x < n && y < n {
                        let a = y * (n + 1) + x;
                        let c = a + n + 1;
                        indices.extend([a, a + 1, c, a + 1, c + 1, c]);
                    }
                }
            }
            emit(&vertices, &indices);
            return;
        }

        // Intersect once with the tile bounds so each boundary cell only
        // processes the nearby portion of a potentially long contour.
        let first = (self.left - max[0]).ceil() as i64;
        let last = (self.left + 1. - min[0]).floor() as i64;
        let corners = [min, [max[0], min[1]], max, [min[0], max[1]]];
        let mut domain = Vec::new();
        for shift in first..=last {
            let tile = corners.map(|[x, y]| grid_point([x + shift as f64, y]));
            let mut overlay = Overlay::from_subj_and_clip(&tile, &self.domain);
            domain.extend(overlay.overlay(OverlayRule::Intersect, FillRule::EvenOdd));
        }
        if domain.is_empty() {
            return;
        }
        for y in 0..n {
            for x in 0..n {
                self.surface_piece(
                    [
                        world(x, y),
                        world(x + 1, y),
                        world(x + 1, y + 1),
                        world(x, y + 1),
                    ],
                    &[0, 1, 3, 1, 2, 3],
                    &domain,
                    &mut emit,
                );
            }
        }
    }

    pub(crate) fn surface_triangle(
        &self,
        triangle: [[f64; 2]; 3],
        emit: impl FnMut(&[SurfaceVertex], &[usize]),
    ) {
        self.surface_piece(triangle, &[0, 1, 2], &self.domain, emit);
    }

    fn surface_piece<const N: usize>(
        &self,
        piece: [[f64; 2]; N],
        original_indices: &[usize],
        domain: &[Vec<Vec<IntPoint<i64>>>],
        mut emit: impl FnMut(&[SurfaceVertex], &[usize]),
    ) {
        if domain.is_empty() || !piece.iter().flatten().all(|v| v.is_finite()) {
            return;
        }
        let min: [f64; 2] =
            std::array::from_fn(|i| piece.iter().map(|p| p[i]).fold(f64::INFINITY, f64::min));
        let max: [f64; 2] =
            std::array::from_fn(|i| piece.iter().map(|p| p[i]).fold(f64::NEG_INFINITY, f64::max));
        if max[1] < self.top || min[1] > 1. - self.top || max[0] - min[0] > 2. {
            return;
        }
        let center = [(min[0] + max[0]) * 0.5, (min[1] + max[1]) * 0.5];
        let radius = (max[0] - center[0]).hypot(max[1] - center[1]);
        let cap = self.view.globe_cap_margin(center);
        let cap_bound = TAU * radius;
        if cap < -cap_bound {
            return;
        }
        let surface_vertex = |p: [f64; 2], shift| SurfaceVertex {
            world: [p[0] - shift, p[1]],
            clip: self.view.globe_contour_clip(p),
        };
        let valid = |vertices: &[SurfaceVertex]| {
            vertices
                .iter()
                .all(|v| v.clip.is_finite() && v.clip.w > 1e-6)
        };
        let first = (self.left - max[0]).ceil() as i64;
        let last = (self.left + 1. - min[0]).floor() as i64;
        for shift in first..=last {
            let shift = shift as f64;
            let depth = self.view.globe_depth_margin([center[0] + shift, center[1]]);
            let depth_bound = self.depth_gradient * radius;
            if depth < -depth_bound {
                continue;
            }
            let points = piece.map(|p| [p[0] + shift, p[1]]);
            if cap > cap_bound
                && depth > depth_bound
                && min[0] + shift >= self.left
                && max[0] + shift <= self.left + 1.
                && min[1] >= self.top
                && max[1] <= 1. - self.top
            {
                let vertices = points.map(|p| surface_vertex(p, shift));
                if valid(&vertices) {
                    emit(&vertices, original_indices);
                }
                continue;
            }
            let clip = points.map(grid_point).to_vec();
            let mut overlay = Overlay::from_subj_and_clip(&clip, domain);
            for shape in overlay.overlay(OverlayRule::Intersect, FillRule::EvenOdd) {
                let Some((points, indices)) = triangulate_world(
                    shape
                        .into_iter()
                        .map(|ring| ring.into_iter().map(from_grid).collect()),
                ) else {
                    continue;
                };
                let vertices: Vec<_> = points
                    .into_iter()
                    .map(|p| surface_vertex(p, shift))
                    .collect();
                if valid(&vertices) {
                    emit(&vertices, &indices);
                }
            }
        }
    }

    pub(crate) fn project(&self, region: &Region, rect: Rect) -> Vec<ProjectedRegion> {
        if self.domain.is_empty() {
            return vec![];
        }
        let mut projected = vec![];
        for (index, (outer, holes)) in region.polygons().enumerate() {
            if outer.len() < 3 {
                continue;
            }
            let mut outer = connected(outer);
            if index == 0 && outer.len() == region.curve.len() {
                let lonlat: Vec<_> = outer.iter().copied().map(to_lonlat).collect();
                outer = smooth_closed(&lonlat, &region.curve)
                    .into_iter()
                    .map(to_world)
                    .collect();
            }
            let min = outer.iter().map(|p| p[0]).fold(f64::INFINITY, f64::min);
            let max = outer.iter().map(|p| p[0]).fold(f64::NEG_INFINITY, f64::max);
            if !min.is_finite() || !max.is_finite() {
                continue;
            }
            let reference = (min + max) * 0.5;
            let rings: Polygon = std::iter::once(outer)
                .chain(holes.iter().filter(|hole| !hole.is_empty()).map(|hole| {
                    let mut hole = connected(hole);
                    let (min, max) = hole
                        .iter()
                        .map(|point| point[0])
                        .fold((f64::INFINITY, f64::NEG_INFINITY), |(min, max), x| {
                            (min.min(x), max.max(x))
                        });
                    let alignment = (reference - (min + max) * 0.5).round();
                    for point in &mut hole {
                        point[0] += alignment;
                    }
                    hole
                }))
                .collect();

            projected.extend(self.project_world(&rings, rect, index == 0));
        }
        projected
    }

    fn clipped_shapes(&self, rings: &[Ring]) -> Vec<(f64, VectorShape<i64>)> {
        let Some(outer) = rings.first() else {
            return vec![];
        };
        if self.domain.is_empty()
            || outer.len() < 3
            || !rings.iter().flatten().flatten().all(|v| v.is_finite())
        {
            return vec![];
        }
        let min = outer.iter().map(|p| p[0]).fold(f64::INFINITY, f64::min);
        let max = outer.iter().map(|p| p[0]).fold(f64::NEG_INFINITY, f64::max);
        let first = (self.left - max).ceil() as i64;
        let last = (self.left + 1. - min).floor() as i64;
        let mut output = vec![];
        for shift in first..=last {
            let shift = shift as f64;
            let subject: Vec<Vec<_>> = rings
                .iter()
                .map(|ring| {
                    ring.iter()
                        .map(|&[x, y]| grid_point([x + shift, y]))
                        .collect()
                })
                .collect();
            let options = IntOverlayOptions {
                preserve_output_collinear: true,
                ..Default::default()
            };
            let mut overlay = Overlay::from_subj_and_clip_custom(
                &subject,
                &self.domain,
                options,
                Solver::default(),
            );
            output.extend(
                overlay
                    .build_shape_vectors(FillRule::EvenOdd, OverlayRule::Intersect)
                    .into_iter()
                    .map(|shape| (shift, shape)),
            );
        }
        output
    }

    /// Project a polygon already in a continuous Mercator world copy.
    pub(crate) fn project_world(
        &self,
        rings: &[Ring],
        rect: Rect,
        labels: bool,
    ) -> Vec<ProjectedRegion> {
        let mut projected: Vec<_> = self
            .clipped_shapes(rings)
            .into_iter()
            .filter_map(|(_, shape)| self.project_shape(shape, rect.min.to_vec2()))
            .collect();
        if labels
            && let Some(part) = projected.iter_mut().max_by(|a, b| {
                Rect::from_points(&a.outer)
                    .area()
                    .total_cmp(&Rect::from_points(&b.outer).area())
            })
        {
            part.labels = true;
        }
        projected
    }

    /// Emit a ground mesh with texture coordinates recoverable in the authored world copy.
    /// Subdivide on world-space edges so adjacent triangles share the same samples.
    pub(crate) fn surface_polygon(&self, rings: &[Ring], mut emit: impl FnMut([SurfaceVertex; 3])) {
        for (shift, shape) in self.clipped_shapes(rings) {
            let Some((points, indices)) = triangulate_world(
                shape
                    .into_iter()
                    .map(|ring| ring.into_iter().map(|edge| from_grid(edge.a)).collect()),
            ) else {
                continue;
            };
            for triangle in indices.as_chunks::<3>().0 {
                let mut pending = vec![triangle.map(|i| points[i])];
                while let Some([a, b, c]) = pending.pop() {
                    let ordered = [[a, b, c], [b, c, a], [c, a, b]];
                    let length = |[a, b, _]: [[f64; 2]; 3]| (a[0] - b[0]).hypot(a[1] - b[1]);
                    let [p, q, other] = ordered
                        .into_iter()
                        .max_by(|a, b| length(*a).total_cmp(&length(*b)))
                        .unwrap();
                    if length([p, q, other]) > 1. / 48. {
                        let middle = [(p[0] + q[0]) * 0.5, (p[1] + q[1]) * 0.5];
                        pending.extend([[p, middle, other], [middle, q, other]]);
                    } else {
                        emit([a, b, c].map(|world| SurfaceVertex {
                            world: [world[0] - shift, world[1]],
                            clip: self.view.globe_contour_clip(world),
                        }));
                    }
                }
            }
        }
    }

    fn project_shape(
        &self,
        shape: i_overlay::vector::edge::VectorShape<i64>,
        offset: Vec2,
    ) -> Option<ProjectedRegion> {
        let mut rings = Vec::with_capacity(shape.len());
        let mut cuts = vec![];
        for ring in shape {
            let mut points = vec![];
            let mut edges = vec![];
            for edge in ring {
                let a = from_grid(edge.a);
                let b = from_grid(edge.b);
                let length = (a[0] - b[0]).hypot(a[1] - b[1]);
                let segments = (length * 256.).ceil().max(1.) as usize;
                let cut = (edge.fill & SUBJ_LEFT != 0) == (edge.fill & SUBJ_RIGHT != 0);
                for i in 0..segments {
                    let t = i as f64 / segments as f64;
                    let w = [a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])];
                    let p = Pos2::from(self.view.project_globe_contour(w)?) + offset;
                    if points.last() == Some(&p) {
                        // Only the outgoing edge of a pair of coincident points has length.
                        *edges.last_mut()? = cut;
                    } else {
                        points.push(p);
                        edges.push(cut);
                    }
                }
            }
            if points.len() > 1 && points.first() == points.last() {
                points.pop();
                edges.pop();
            }
            if points.len() < 3 {
                if rings.is_empty() {
                    return None;
                }
                continue;
            }
            cuts.push(edges);
            rings.push(points);
        }
        let mut rings = rings.into_iter();
        let outer = rings.next()?;
        Some(ProjectedRegion {
            outer,
            holes: rings.collect(),
            cuts,
            labels: false,
        })
    }
}

fn triangulate_world(rings: impl Iterator<Item = Ring>) -> Option<(Ring, Vec<usize>)> {
    let mut points = vec![];
    let mut holes = vec![];
    for (i, ring) in rings.enumerate() {
        if i > 0 {
            holes.push(points.len());
        }
        points.extend(ring);
    }
    let coords: Vec<_> = points.iter().flatten().copied().collect();
    let indices = earcutr::earcut(&coords, &holes, 2).ok()?;
    (!indices.is_empty()).then_some((points, indices))
}

fn connected(points: &[LonLat]) -> Ring {
    View::connected_world(
        &points
            .iter()
            .map(|p| to_world([p[0].rem_euclid(360.), p[1]]))
            .collect::<Ring>(),
    )
}

// Approximate only cells that cross a depth plane. A bound on the depth gradient
// proves that cells well inside the projection can be kept whole.
fn depth_cells(
    view: &View,
    min: [f64; 2],
    max: [f64; 2],
    gradient: f64,
    depth: u8,
    cells: &mut Polygon,
) -> bool {
    let center = [(min[0] + max[0]) * 0.5, (min[1] + max[1]) * 0.5];
    let radius = (max[0] - center[0]).hypot(max[1] - center[1]);
    let margin = view.globe_depth_margin(center);
    let bound = gradient * radius;
    let corners = [min, [max[0], min[1]], max, [min[0], max[1]]];
    if margin >= bound {
        cells.push(corners.to_vec());
        return true;
    }
    if margin < -bound {
        return false;
    }
    if depth < 8 {
        let before = cells.len();
        let mut full = true;
        for corner in corners {
            let a = [corner[0].min(center[0]), corner[1].min(center[1])];
            let b = [corner[0].max(center[0]), corner[1].max(center[1])];
            full &= depth_cells(view, a, b, gradient, depth + 1, cells);
        }
        if full {
            cells.truncate(before);
            cells.push(corners.to_vec());
        }
        return full;
    }

    let distances = corners.map(|point| view.globe_depth_margin(point));
    if distances.iter().all(|&d| d >= 0.) {
        cells.push(corners.to_vec());
        return true;
    }
    for triangle in [[0, 1, 2], [0, 2, 3]] {
        let mut ring = Vec::with_capacity(4);
        for (a, b) in triangle
            .into_iter()
            .zip(triangle.into_iter().cycle().skip(1))
        {
            let (da, db) = (distances[a], distances[b]);
            if da >= 0. {
                ring.push(corners[a]);
            }
            if (da >= 0.) != (db >= 0.) {
                let t = da / (da - db);
                ring.push(std::array::from_fn(|j| {
                    corners[a][j] + t * (corners[b][j] - corners[a][j])
                }));
            }
        }
        if ring.len() >= 3 {
            cells.push(ring);
        }
    }
    false
}

// Each latitude intersects the cap in one longitude interval, possibly the whole parallel.
// Sample densely near its north and south extrema, where longitude changes most rapidly.
fn cap_contour(longitude: f64, latitude: f64, radius: f64, top: f64, bottom: f64) -> Ring {
    let chart_lat = |y| to_lonlat([0., y])[1].to_radians();
    let low = (latitude - radius).max(chart_lat(bottom));
    let high = (latitude + radius).min(chart_lat(top));
    if high <= low {
        return vec![];
    }
    let full_parallel = latitude.signum() * (PI - radius - latitude.abs());
    let mut samples: Vec<_> = (0..=512)
        .map(|i| {
            let fraction = (1. - (PI * f64::from(i) / 512.).cos()) * 0.5;
            low + fraction * (high - low)
        })
        .collect();
    if full_parallel > low && full_parallel < high {
        samples.push(full_parallel);
        samples.sort_by(f64::total_cmp);
    }
    let mut contour = Vec::with_capacity(2 * samples.len());
    let offsets: Vec<_> = samples
        .into_iter()
        .map(|lat| {
            let half_width = ((radius.cos() - latitude.sin() * lat.sin())
                / (latitude.cos() * lat.cos()))
            .clamp(-1., 1.)
            .acos()
                / TAU;
            (half_width, to_world([0., lat.to_degrees()])[1])
        })
        .collect();
    contour.extend(offsets.iter().map(|&(dx, y)| [longitude - dx, y]));
    contour.extend(offsets.iter().rev().map(|&(dx, y)| [longitude + dx, y]));
    contour
}

// A fixed binary grid keeps shared chart edges identical across region copies.
const GRID: f64 = (1u64 << 36) as f64;
fn grid_point([x, y]: [f64; 2]) -> IntPoint<i64> {
    IntPoint::new((x * GRID).round() as i64, (y * GRID).round() as i64)
}

fn from_grid(p: IntPoint<i64>) -> [f64; 2] {
    [p.x as f64 / GRID, p.y as f64 / GRID]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        project::{Camera, PolygonPart},
        region::inside,
    };

    fn viewport() -> Rect {
        Rect::from_min_size(Pos2::new(12., 23.), Vec2::new(800., 600.))
    }

    fn contains(parts: &[ProjectedRegion], pixel: Pos2) -> bool {
        parts.iter().any(|part| {
            inside(&part.outer, pixel) && !part.holes.iter().any(|hole| inside(hole, pixel))
        })
    }

    fn projection(view: &View, point: LonLat) -> Pos2 {
        Pos2::from(view.project(to_world(point)).unwrap()) + viewport().min.to_vec2()
    }

    #[test]
    fn globe_concave_region_splits_at_horizon_without_a_chord() {
        let rect = viewport();
        let camera = Camera {
            center: [0., 0.],
            zoom: 3.,
            bearing: 17.,
            pitch: 0.,
        };
        let view = View::new(&camera, rect.size().into(), true);
        let mut region = Region::new(
            "Concave".into(),
            vec![
                [15., -36.],
                [120., -36.],
                [120., 36.],
                [15., 36.],
                [15., 12.],
                [110., 12.],
                [110., -12.],
                [15., -12.],
            ],
        );
        region
            .holes
            .push(vec![[23., 19.], [47., 19.], [47., 29.], [23., 29.]]);
        let parts = GlobeClip::new(&view).unwrap().project(&region, rect);
        assert_eq!(parts.len(), 2);
        assert_eq!(parts.iter().filter(|part| part.labels).count(), 1);
        assert_eq!(parts.iter().map(|part| part.holes.len()).sum::<usize>(), 1);
        assert!(contains(&parts, projection(&view, [55., 23.])));
        assert!(contains(&parts, projection(&view, [46., -26.])));
        assert!(!contains(&parts, projection(&view, [35., 24.])));
        assert!(!contains(&parts, projection(&view, [75., 0.])));
        for part in &parts {
            let boundary = &part.outlines()[0];
            assert_eq!(boundary.len(), 1);
            assert_ne!(boundary[0].first(), boundary[0].last());
        }
    }

    #[test]
    fn globe_enclosed_horizon_has_fill_and_no_synthetic_border() {
        let rect = viewport();
        let camera = Camera {
            center: [0., 0.],
            zoom: 4.,
            bearing: 0.,
            pitch: 0.,
        };
        let view = View::new(&camera, rect.size().into(), true);
        let region = Region::new(
            "Surrounds the disc".into(),
            vec![
                [-100., -82.],
                [0., -82.],
                [100., -82.],
                [100., 82.],
                [0., 82.],
                [-100., 82.],
            ],
        );
        assert!(
            region
                .points
                .iter()
                .all(|p| view.project(to_world(*p)).is_none())
        );
        let parts = GlobeClip::new(&view).unwrap().project(&region, rect);
        assert_eq!(parts.len(), 1);
        assert!(parts[0].outlines().iter().all(Vec::is_empty));
        for y in (-200..=200).step_by(20) {
            for x in (-200..=200).step_by(20) {
                let pixel = rect.center() + Vec2::new(x as f32, y as f32);
                let hit = view.unproject((pixel - rect.min).into()).is_some();
                assert_eq!(contains(&parts, pixel), hit, "{pixel:?}");
            }
        }
    }

    #[test]
    fn globe_dateline_holes_and_other_parts_survive() {
        let rect = viewport();
        let camera = Camera {
            center: [179., 20.],
            zoom: 3.4,
            bearing: 45.,
            pitch: 38.,
        };
        let view = View::new(&camera, rect.size().into(), true);
        let mut region = Region::new(
            "Dateline".into(),
            vec![[165., 0.], [-146., 0.], [-146., 38.], [165., 38.]],
        );
        region
            .holes
            .push(vec![[-177., 10.], [175., 10.], [175., 27.], [-177., 27.]]);
        region.parts.push(PolygonPart {
            points: vec![[153., 8.], [159., 8.], [159., 30.], [153., 30.]],
            holes: vec![],
        });
        let parts = GlobeClip::new(&view).unwrap().project(&region, rect);
        assert_eq!(parts.len(), 2);
        assert!(!contains(&parts, projection(&view, [179., 22.])));
        assert!(contains(&parts, projection(&view, [-168., 20.])));
        assert!(contains(&parts, projection(&view, [156., 20.])));
    }

    #[test]
    fn globe_hole_cut_by_horizon_opens_into_a_notch() {
        let rect = viewport();
        let camera = Camera {
            center: [0., 0.],
            zoom: 3.,
            bearing: 0.,
            pitch: 0.,
        };
        let view = View::new(&camera, rect.size().into(), true);
        let mut region = Region::new(
            "Open hole".into(),
            vec![[0., -45.], [120., -45.], [120., 45.], [0., 45.]],
        );
        region
            .holes
            .push(vec![[35., -12.], [105., -12.], [105., 12.], [35., 12.]]);
        let parts = GlobeClip::new(&view).unwrap().project(&region, rect);
        assert_eq!(parts.len(), 1);
        assert!(
            parts[0].holes.is_empty(),
            "the clipped hole meets the outer arc"
        );
        assert!(contains(&parts, projection(&view, [75., 25.])));
        assert!(contains(&parts, projection(&view, [10., 0.])));
        assert!(!contains(&parts, projection(&view, [75., 0.])));
        assert_eq!(parts[0].outlines()[0].len(), 2);
    }

    #[test]
    fn globe_polar_region_stays_continuous_at_the_renderer_seam() {
        let rect = viewport();
        let camera = Camera {
            center: [5., 78.],
            zoom: 3.7,
            bearing: 13.,
            pitch: 31.,
        };
        let view = View::new(&camera, rect.size().into(), true);
        let region = Region::new(
            "Polar seam".into(),
            vec![[157., 32.], [-153., 32.], [-153., 83.], [157., 83.]],
        );
        let parts = GlobeClip::new(&view).unwrap().project(&region, rect);
        assert_eq!(parts.len(), 2);
        for [lon, lat] in [[175., 75.], [-175., 75.], [165., 79.], [-161., 78.]] {
            assert!(
                contains(&parts, projection(&view, [lon, lat])),
                "{lon} {lat}"
            );
        }
        assert!(!contains(&parts, projection(&view, [145., 80.])));
        assert!(
            parts
                .iter()
                .flat_map(|part| part.outlines().into_iter().flatten())
                .all(|path| path.first() != path.last())
        );
    }

    #[test]
    fn surface_cells_preserve_source_positions_across_the_seam() {
        let camera = Camera {
            center: [5., 78.],
            zoom: 3.7,
            bearing: 13.,
            pitch: 31.,
        };
        let view = View::new(&camera, [800., 600.], true);
        let clip = GlobeClip::new(&view).unwrap();
        let quad = [[165., 80.], [193., 80.], [193., 69.], [165., 69.]].map(to_world);
        let mut patches = vec![];
        clip.surface_cell(quad, |vertices, indices| {
            assert!(!indices.is_empty() && indices.iter().all(|&i| i < vertices.len()));
            patches.push(vertices.to_vec());
        });
        assert_eq!(patches.len(), 2);
        assert!(patches.iter().flatten().any(|v| v.world[0] < 1.));
        assert!(patches.iter().flatten().any(|v| v.world[0] > 1.));
        for v in patches.into_iter().flatten() {
            assert!(v.world[0] >= quad[0][0] - 1e-10 && v.world[0] <= quad[1][0] + 1e-10);
            if let Some(expected) = view.project(v.world) {
                let actual = view.clip_to_screen(v.clip).unwrap();
                assert!(Pos2::from(actual).distance(Pos2::from(expected)) < 0.002);
            }
        }
    }

    #[test]
    fn morph_keeps_a_region_that_crosses_the_camera_near_plane() {
        let rect = viewport();
        let camera = Camera {
            center: [0., 0.],
            zoom: 5.85,
            bearing: 0.,
            pitch: 60.,
        };
        let view = View::new(&camera, rect.size().into(), true);
        let mut region = Region::new(
            "Camera crossing".into(),
            vec![[-40., -76.], [40., -76.], [40., 28.], [-40., 28.]],
        );
        region
            .holes
            .push(vec![[-12., -3.], [12., -3.], [12., 8.], [-12., 8.]]);
        assert!(view.project(to_world(region.points[0])).is_none());
        let parts = GlobeClip::new(&view).unwrap().project(&region, rect);
        assert!(contains(&parts, projection(&view, [19., 4.])));
        assert!(contains(&parts, projection(&view, [0., -15.])));
        assert!(!contains(&parts, rect.center()));
        assert!(!contains(&parts, projection(&view, [0., 30.])));
        assert!(
            parts
                .iter()
                .flat_map(|part| &part.outer)
                .all(|point| point.is_finite())
        );
    }
}
