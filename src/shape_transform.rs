//! Move, scale and rotate whole lines and areas in Web Mercator space.
use crate::geo::{LonLat, to_lonlat, to_world};
use crate::project::Layer;
use eframe::egui::Pos2;

/// A whole-shape edit in Web Mercator world units ([0,1]², y down).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Op {
    Move([f64; 2]),
    Scale { anchor: [f64; 2], sx: f64, sy: f64 },
    Rotate { pivot: [f64; 2], angle: f64 },
}

impl Op {
    pub(crate) fn map(self, [x, y]: [f64; 2]) -> [f64; 2] {
        match self {
            Op::Move([dx, dy]) => [x + dx, y + dy],
            Op::Scale { anchor: [ax, ay], sx, sy } => [ax + (x - ax) * sx, ay + (y - ay) * sy],
            Op::Rotate { pivot: [px, py], angle } => {
                let (sin, cos) = angle.sin_cos();
                let (dx, dy) = (x - px, y - py);
                [px + dx * cos - dy * sin, py + dx * sin + dy * cos]
            }
        }
    }
}

/// Frame routes use the same selection modes but edit in pixels, never Mercator.
pub(crate) fn has_handles(layer: &Layer) -> bool {
    matches!(layer, Layer::Route { .. }) || editable(layer)
}

/// Lines and areas drawn on the map; footage, surface, weather and frame-anchored shapes keep their own handles.
pub(crate) fn editable(layer: &Layer) -> bool {
    match layer {
        Layer::Route { screen, .. } => screen.is_none(),
        Layer::Region(r) => {
            r.surface.is_none() && r.footage.is_none() && r.weather_handles().is_none()
        }
        _ => false,
    }
}

fn rings(layer: &Layer) -> Vec<&[LonLat]> {
    match layer {
        Layer::Route { points, .. } => vec![points],
        Layer::Region(r) => std::iter::once(&r.points)
            .chain(&r.holes)
            .chain(r.parts.iter().flat_map(|p| std::iter::once(&p.points).chain(&p.holes)))
            .map(Vec::as_slice)
            .collect(),
        _ => vec![],
    }
}

/// World-space (min, max) box around every ring of the shape.
pub(crate) fn world_bounds(layer: &Layer) -> Option<[[f64; 2]; 2]> {
    let mut points = rings(layer).into_iter().flatten().map(|ll| to_world(*ll));
    let first = points.next()?;
    Some(points.fold([first, first], |[min, max], w| {
        [
            [min[0].min(w[0]), min[1].min(w[1])],
            [max[0].max(w[0]), max[1].max(w[1])],
        ]
    }))
}

/// Applies `op` to every ring, hole, part and pen handle of a line or area.
pub(crate) fn apply(layer: &mut Layer, op: Op) {
    let f = |ll: LonLat| to_lonlat(op.map(to_world(ll)));
    // pen handles are lon/lat offsets: move the handle tip, then measure from the moved point
    let bend = |points: &[LonLat], curve: &mut [LonLat]| {
        for (h, p) in curve.iter_mut().zip(points) {
            if *h != [0.0, 0.0] {
                let (tip, at) = (f([p[0] + h[0], p[1] + h[1]]), f(*p));
                *h = [tip[0] - at[0], tip[1] - at[1]];
            }
        }
    };
    match layer {
        Layer::Route { points, curve, .. } => {
            bend(points, curve);
            points.iter_mut().for_each(|p| *p = f(*p));
        }
        Layer::Region(r) => {
            bend(&r.points, &mut r.curve);
            let rings = std::iter::once(&mut r.points).chain(&mut r.holes).chain(
                r.parts
                    .iter_mut()
                    .flat_map(|p| std::iter::once(&mut p.points).chain(&mut p.holes)),
            );
            for ring in rings {
                ring.iter_mut().for_each(|p| *p = f(*p));
            }
        }
        _ => {}
    }
}

/// Hides points closer than `min_px` to the last shown one; the first and last always show.
pub(crate) fn thin(points: &[Option<Pos2>], min_px: f32) -> Vec<Option<Pos2>> {
    let last = points.len().saturating_sub(1);
    let mut shown: Option<Pos2> = None;
    points
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let p = (*p)?;
            let keep = i == 0 || i == last || shown.is_none_or(|s| s.distance(p) >= min_px);
            keep.then(|| {
                shown = Some(p);
                p
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geo::{to_lonlat, to_world};
    use crate::project::{Layer, PolygonPart, Region};
    use eframe::egui::pos2;

    fn square(lon: f64, lat: f64, size: f64) -> Vec<[f64; 2]> {
        vec![
            [lon, lat],
            [lon + size, lat],
            [lon + size, lat + size],
            [lon, lat + size],
        ]
    }

    fn area() -> Layer {
        let mut region = Region::new("A".into(), square(10.0, 10.0, 4.0));
        region.holes = vec![square(11.0, 11.0, 1.0)];
        region.parts = vec![PolygonPart {
            points: square(20.0, 10.0, 2.0),
            holes: vec![],
        }];
        Layer::Region(region)
    }

    fn close(a: [f64; 2], b: [f64; 2]) -> bool {
        (a[0] - b[0]).abs() < 1e-9 && (a[1] - b[1]).abs() < 1e-9
    }

    #[test]
    fn move_carries_holes_and_parts() {
        let mut layer = area();
        let delta = [0.01, 0.0];
        apply(&mut layer, Op::Move(delta));
        let Layer::Region(r) = &layer else { panic!() };
        let moved = |ll| {
            let w = to_world(ll);
            to_lonlat([w[0] + delta[0], w[1] + delta[1]])
        };
        assert!(close(r.points[0], moved([10.0, 10.0])));
        assert!(close(r.holes[0][0], moved([11.0, 11.0])));
        assert!(close(r.parts[0].points[0], moved([20.0, 10.0])));
    }

    #[test]
    fn scale_doubles_world_size_from_anchor() {
        let mut layer = area();
        let [min, max] = world_bounds(&layer).unwrap();
        apply(&mut layer, Op::Scale { anchor: min, sx: 2.0, sy: 2.0 });
        let [new_min, new_max] = world_bounds(&layer).unwrap();
        assert!(close(new_min, min));
        assert!((new_max[0] - min[0] - 2.0 * (max[0] - min[0])).abs() < 1e-9);
        assert!((new_max[1] - min[1] - 2.0 * (max[1] - min[1])).abs() < 1e-9);
    }

    #[test]
    fn rotate_quarter_turn_about_pivot() {
        let mut layer = Layer::new_route(vec![[0.0, 0.0], [10.0, 0.0]], false);
        let pivot = to_world([0.0, 0.0]);
        apply(&mut layer, Op::Rotate { pivot, angle: std::f64::consts::FRAC_PI_2 });
        let Layer::Route { points, .. } = &layer else { panic!() };
        let end = to_world(points[1]);
        let dx = to_world([10.0, 0.0])[0] - pivot[0];
        assert!((end[0] - pivot[0]).abs() < 1e-9);
        assert!((end[1] - (pivot[1] + dx)).abs() < 1e-9);
    }

    #[test]
    fn curve_handles_follow_scale() {
        let mut layer = Layer::new_route(vec![[0.0, 0.0], [10.0, 0.0]], false);
        if let Layer::Route { curve, .. } = &mut layer {
            *curve = vec![[1.0, 0.0], [0.0, 0.0]];
        }
        apply(&mut layer, Op::Scale { anchor: to_world([0.0, 0.0]), sx: 2.0, sy: 2.0 });
        let Layer::Route { curve, points, .. } = &layer else { panic!() };
        assert!(close(points[0], [0.0, 0.0]));
        assert!((curve[0][0] - 2.0).abs() < 1e-9, "{curve:?}");
        assert_eq!(curve[1], [0.0, 0.0]);
    }

    #[test]
    fn move_across_dateline_keeps_longitudes_unwrapped() {
        let mut layer = Layer::new_route(vec![[179.0, 0.0], [179.5, 0.0]], false);
        apply(&mut layer, Op::Move([2.0 / 360.0, 0.0]));
        let Layer::Route { points, .. } = &layer else { panic!() };
        assert!((points[0][0] - 181.0).abs() < 1e-9 && (points[1][0] - 181.5).abs() < 1e-9);
    }

    #[test]
    fn editable_skips_footage_surface_and_frame_routes() {
        assert!(editable(&area()));
        assert!(editable(&Layer::new_route(vec![[0.0, 0.0], [1.0, 1.0]], false)));
        let mut framed = Layer::new_route(vec![[0.0, 0.0], [1.0, 1.0]], false);
        if let Layer::Route { screen, .. } = &mut framed {
            *screen = Some(vec![[0.1, 0.1], [0.2, 0.2]]);
        }
        assert!(!editable(&framed));
        let mut footage = area();
        if let Layer::Region(r) = &mut footage {
            r.footage = Some(crate::footage_region::Space::Screen);
        }
        assert!(!editable(&footage));
    }

    #[test]
    fn thin_keeps_ends_and_spacing() {
        let pts: Vec<_> = (0..=20).map(|i| Some(pos2(i as f32 * 2.0, 0.0))).collect();
        let thinned = thin(&pts, 10.0);
        let shown: Vec<f32> = thinned.iter().flatten().map(|p| p.x).collect();
        assert_eq!(shown, [0.0, 10.0, 20.0, 30.0, 40.0]);
        assert_eq!(thinned.len(), pts.len());
        let short = thin(&[Some(pos2(0.0, 0.0)), Some(pos2(3.0, 0.0))], 10.0);
        assert_eq!(short, [Some(pos2(0.0, 0.0)), Some(pos2(3.0, 0.0))], "ends always show");
    }
}
