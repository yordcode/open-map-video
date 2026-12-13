//! Validated edits and projected grips for model and tornado paths.
use crate::{
    geo::View,
    motion_path::Path,
    project::{Layer, Project},
};
use egui::{Pos2, Rect};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grip {
    Anchor(usize),
    Midpoint(usize),
    Tangent { index: usize, back: bool },
}
#[derive(Clone, Copy, Debug)]
pub enum Edit {
    Move(usize, [f64; 2]),
    Insert(usize, [f64; 2]),
    Delete(usize),
    Tangent(usize, bool, [f64; 2]),
    Curves(bool),
}
fn path(project: &Project, index: usize, time: f32) -> Option<&Path> {
    if project.locked(index) || project.hidden(index) || !time.is_finite() {
        return None;
    }
    let layer = project.layers.get(index)?;
    let (start, end) = crate::timeline::span(layer, project.duration);
    if time < start || time > end || (time == end && end < project.duration) {
        return None;
    }
    match layer {
        Layer::Model(_) => project.meta.get(index)?.model_motion.path.as_ref(),
        Layer::Marker { .. } | Layer::Overlay { .. } => {
            crate::map_object_path::active(project, index)
        }
        Layer::Region(r) => r.tornado.as_ref().filter(|s| s.handles)?.path.as_ref(),
        _ => None,
    }
}
fn delta(a: f64, b: f64) -> f64 {
    (b - a + 180.).rem_euclid(360.) - 180.
}
pub fn edit(project: &mut Project, index: usize, time: f32, operation: Edit) -> bool {
    let Some(original) = path(project, index, time) else {
        return false;
    };
    let mut next = original.clone();
    match operation {
        Edit::Move(i, p) => {
            let Some(point) = next.points.get_mut(i) else {
                return false;
            };
            *point = p;
        }
        Edit::Insert(i, p) => {
            if next.points.len() >= 4096 || i >= next.points.len().saturating_sub(1) {
                return false;
            }
            next.points.insert(i + 1, p);
            if !next.curve.is_empty() {
                if next.curve.len() + 1 != next.points.len() {
                    return false;
                }
                next.curve.insert(i + 1, [0., 0.]);
            }
        }
        Edit::Delete(i) => {
            if next.points.len() <= 2 || i >= next.points.len() {
                return false;
            }
            next.points.remove(i);
            if !next.curve.is_empty() {
                if next.curve.len() != next.points.len() + 1 {
                    return false;
                }
                next.curve.remove(i);
            }
        }
        Edit::Tangent(i, back, p) => {
            let Some(anchor) = next.points.get(i) else {
                return false;
            };
            let Some(handle) = next.curve.get_mut(i) else {
                return false;
            };
            let sign = if back { -1. } else { 1. };
            *handle = [delta(anchor[0], p[0]) * sign, (p[1] - anchor[1]) * sign];
        }
        Edit::Curves(false) => next.curve.clear(),
        Edit::Curves(true) => {
            if !next.curve.is_empty() {
                return false;
            }
            next.curve = next
                .points
                .iter()
                .enumerate()
                .map(|(i, _)| {
                    let a = next.points[i.saturating_sub(1)];
                    let b = next.points[(i + 1).min(next.points.len() - 1)];
                    let divisor = if i == 0 || i == next.points.len() - 1 {
                        3.
                    } else {
                        6.
                    };
                    [delta(a[0], b[0]) / divisor, (b[1] - a[1]) / divisor]
                })
                .collect();
        }
    }
    if !next.valid() || &next == original {
        return false;
    }
    match &mut project.layers[index] {
        Layer::Region(r) => r.tornado.as_mut().unwrap().path = Some(next),
        _ => project.meta_mut(index).model_motion.path = Some(next),
    }
    true
}
pub fn grips(
    project: &Project,
    index: usize,
    time: f32,
    view: &View,
    rect: Rect,
) -> Vec<(Grip, Pos2)> {
    let Some(path) = path(project, index, time) else {
        return vec![];
    };
    if !path.valid() {
        return vec![];
    }
    let Some(offset) = path_offset(project, index, time, view) else {
        return vec![];
    };
    let world =
        |ll: [f64; 2]| crate::geo::to_world((glam::DVec2::from_array(ll) + offset).to_array());
    let worlds = path.points.iter().copied().map(world).collect::<Vec<_>>();
    let points = view.project_connected(&worlds, None);
    let reference = worlds.first().map(|p| p[0]);
    let screen = |ll| {
        view.project_connected(&[world(ll)], reference)
            .into_iter()
            .next()
            .flatten()
            .map(|p| rect.min + egui::vec2(p[0], p[1]))
    };
    let mut grips = points
        .iter()
        .enumerate()
        .filter_map(|(i, p)| p.map(|p| (Grip::Anchor(i), rect.min + egui::vec2(p[0], p[1]))))
        .collect::<Vec<_>>();
    if path.points.len() < 4096 {
        for (i, p) in path.points.windows(2).enumerate() {
            let mid = if path.curve.is_empty() {
                let a = crate::geo::to_world(p[0]);
                let b = crate::geo::to_world([p[0][0] + delta(p[0][0], p[1][0]), p[1][1]]);
                crate::geo::to_lonlat([(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5])
            } else {
                let a = p[0];
                let b = [a[0] + delta(a[0], p[1][0]), p[1][1]];
                let h0 = path.curve[i];
                let h1 = path.curve[i + 1];
                let controls = [
                    crate::geo::to_world(a),
                    crate::geo::to_world([a[0] + h0[0], a[1] + h0[1]]),
                    crate::geo::to_world([b[0] - h1[0], b[1] - h1[1]]),
                    crate::geo::to_world(b),
                ];
                crate::geo::to_lonlat(std::array::from_fn(|axis| {
                    0.125 * controls[0][axis]
                        + 0.375 * controls[1][axis]
                        + 0.375 * controls[2][axis]
                        + 0.125 * controls[3][axis]
                }))
            };
            if let Some(point) = screen(mid) {
                grips.push((Grip::Midpoint(i), point));
            }
        }
    }
    for (i, (a, h)) in path
        .points
        .iter()
        .zip(&path.curve)
        .enumerate()
        .filter(|(_, (_, h))| **h != [0., 0.])
    {
        for back in [false, true] {
            let sign = if back { -1. } else { 1. };
            if let Some(point) = screen([a[0] + h[0] * sign, a[1] + h[1] * sign]) {
                grips.push((Grip::Tangent { index: i, back }, point));
            }
        }
    }
    grips
}
pub fn at(
    project: &Project,
    index: usize,
    time: f32,
    view: &View,
    rect: Rect,
    point: Pos2,
) -> Option<Grip> {
    grips(project, index, time, view, rect)
        .into_iter()
        .filter(|(_, p)| p.distance(point) <= 9.)
        .min_by(|(a, p), (b, q)| {
            let rank = |g: &Grip| match g {
                Grip::Tangent { .. } => 0,
                Grip::Anchor(_) => 1,
                Grip::Midpoint(_) => 2,
            };
            rank(a)
                .cmp(&rank(b))
                .then_with(|| p.distance_sq(point).total_cmp(&q.distance_sq(point)))
        })
        .map(|(g, _)| g)
}
pub fn paint(
    painter: &egui::Painter,
    project: &Project,
    index: usize,
    time: f32,
    view: &View,
    rect: Rect,
) {
    let Some(path) = path(project, index, time) else {
        return;
    };
    let Ok(geometry) = path.geometry() else {
        return;
    };
    let Some(offset) = path_offset(project, index, time, view) else {
        return;
    };
    let projected = view.project_connected(
        &geometry
            .iter()
            .copied()
            .map(|ll| crate::geo::to_world((glam::DVec2::from_array(ll) + offset).to_array()))
            .collect::<Vec<_>>(),
        None,
    );
    for segment in projected.windows(2) {
        if let [Some(a), Some(b)] = segment {
            painter.line_segment(
                [
                    rect.min + egui::vec2(a[0], a[1]),
                    rect.min + egui::vec2(b[0], b[1]),
                ],
                egui::Stroke::new(1.5, egui::Color32::LIGHT_GREEN),
            );
        }
    }
    let grips = grips(project, index, time, view, rect);
    for (grip, point) in &grips {
        let (radius, color) = match grip {
            Grip::Anchor(_) => (5., egui::Color32::WHITE),
            Grip::Midpoint(_) => (3., egui::Color32::LIGHT_GREEN),
            Grip::Tangent { .. } => (4., egui::Color32::LIGHT_BLUE),
        };
        if let Grip::Tangent { index, .. } = grip
            && let Some((_, anchor)) = grips.iter().find(|(g, _)| *g == Grip::Anchor(*index))
        {
            painter.line_segment(
                [*anchor, *point],
                egui::Stroke::new(1., egui::Color32::LIGHT_BLUE),
            );
        }
        painter.circle(
            *point,
            radius,
            color,
            egui::Stroke::new(1., egui::Color32::BLACK),
        );
    }
}
fn path_offset(project: &Project, index: usize, time: f32, view: &View) -> Option<glam::DVec2> {
    match project.layers.get(index)? {
        Layer::Model(_) => crate::model_follow::path_offset(project, index, time, view),
        Layer::Marker { .. } | Layer::Overlay { .. }
            if crate::map_object_path::eligible(project, index) =>
        {
            Some(glam::DVec2::ZERO)
        }
        Layer::Region(r) if r.tornado.is_some() => Some(glam::DVec2::ZERO),
        _ => None,
    }
}
pub(crate) fn authored_point(
    project: &Project,
    index: usize,
    time: f32,
    view: &View,
    point: [f64; 2],
) -> Option<[f64; 2]> {
    let offset = path_offset(project, index, time, view)?;
    Some((glam::DVec2::from_array(point) - offset).to_array())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::{Camera, Layer, Project};
    #[test]
    fn curved_dateline_grips_follow_the_visible_world_copy() {
        let mut project = Project {
            layers: vec![Layer::Model(crate::model3d::fixture())],
            ..Default::default()
        };
        project.ensure_ids();
        let mut path =
            crate::motion_path::Path::new(vec![[179.999, 0.], [-179.999, 0.]], 0., 4.).unwrap();
        path.curve = vec![[0., 0.0005], [0., -0.0005]];
        project.meta[0].model_motion.path = Some(path);
        let view = crate::geo::View::new(
            &Camera {
                center: [180., 0.],
                zoom: 17.,
                pitch: 0.,
                bearing: 0.,
            },
            [640., 480.],
            false,
        );
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640., 480.));
        let handles = grips(&project, 0, 1., &view, rect);
        assert_eq!(handles.len(), 7);
        assert!(handles.iter().all(|(_, p)| rect.contains(*p)));
        let mid = handles
            .iter()
            .find(|(g, _)| *g == Grip::Midpoint(0))
            .unwrap()
            .1;
        assert!((mid.x - 320.).abs() < 0.1);
    }
    #[test]
    fn zero_curve_handles_still_have_geometric_midpoints() {
        let mut project = Project {
            layers: vec![Layer::Model(crate::model3d::fixture())],
            ..Default::default()
        };
        project.ensure_ids();
        let mut path =
            crate::motion_path::Path::new(vec![[-0.001, 0.], [0.001, 0.]], 0., 4.).unwrap();
        path.curve = vec![[0., 0.]; 2];
        project.meta[0].model_motion.path = Some(path);
        let view = crate::geo::View::new(
            &Camera {
                center: [0., 0.],
                zoom: 17.,
                pitch: 0.,
                bearing: 0.,
            },
            [640., 480.],
            false,
        );
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640., 480.));
        let mid = grips(&project, 0, 1., &view, rect)
            .iter()
            .find(|(g, _)| *g == Grip::Midpoint(0))
            .unwrap()
            .1;
        assert!((mid.x - 320.).abs() < 0.1);
    }
    #[test]
    fn edits_are_bounded_transactional_and_preserve_clocks() {
        let mut project = Project {
            layers: vec![Layer::Model(crate::model3d::fixture())],
            ..Default::default()
        };
        project.ensure_ids();
        let mut path = crate::motion_path::Path::new(vec![[0., 0.], [0.001, 0.]], 0., 4.).unwrap();
        path.repeat = true;
        path.speed = 2.;
        project.meta[0].model_motion.path = Some(path);
        assert!(edit(&mut project, 0, 1., Edit::Curves(true)));
        let before = project.clone();
        assert!(edit(&mut project, 0, 1., Edit::Move(0, [0., 0.0002])));
        assert_eq!(
            project.meta[0].model_motion.path.as_ref().unwrap().speed,
            2.
        );
        assert!(edit(&mut project, 0, 1., Edit::Insert(0, [0.0005, 0.0003])));
        assert_eq!(
            project.meta[0]
                .model_motion
                .path
                .as_ref()
                .unwrap()
                .curve
                .len(),
            3
        );
        assert!(edit(&mut project, 0, 1., Edit::Delete(1)));
        let stable = project.clone();
        assert!(!edit(&mut project, 0, 1., Edit::Delete(0)));
        assert_eq!(project, stable);
        assert!(!edit(&mut project, 0, 1., Edit::Move(9, [0., 0.])));
        assert!(!edit(
            &mut project,
            0,
            1.,
            Edit::Tangent(0, false, [0., 90.])
        ));
        assert_eq!(project, stable);
        let mut capped = before.clone();
        let path = capped.meta[0].model_motion.path.as_mut().unwrap();
        path.points = (0..4096).map(|i| [i as f64 * 0.00001, 0.]).collect();
        path.curve.clear();
        let original = capped.clone();
        assert!(!edit(&mut capped, 0, 1., Edit::Insert(0, [0., 1.])));
        assert!(!edit(&mut capped, 0, 1., Edit::Curves(true)));
        assert_eq!(capped, original);
        assert!(!edit(&mut project, 0, 99., Edit::Move(0, [1., 1.])));
        let visible = project.clone();
        project.meta[0].hidden = true;
        assert!(!edit(&mut project, 0, 1., Edit::Move(0, [1., 1.])));
        project = visible;
        project.meta[0].locked = true;
        let locked = project.clone();
        assert!(!edit(&mut project, 0, 1., Edit::Move(0, [1., 1.])));
        assert_eq!(project, locked);
        let view = crate::geo::View::new(
            &Camera {
                center: [0., 0.],
                zoom: 17.,
                pitch: 0.,
                bearing: 0.,
            },
            [640., 480.],
            false,
        );
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640., 480.));
        assert!(grips(&project, 0, 1., &view, rect).is_empty());
        project = before;
        assert!(
            grips(&project, 0, 1., &view, rect)
                .iter()
                .any(|(g, _)| matches!(g, Grip::Tangent { .. }))
        );
    }
}
