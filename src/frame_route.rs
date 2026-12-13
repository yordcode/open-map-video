//! Canvas edits expressed against a route's evaluated frame geometry.
use crate::{
    geo::View,
    project::{Layer, Project},
};
use eframe::egui::{self, Pos2, Rect};
pub enum Edit {
    Move(usize, Pos2),
    Insert(usize, Pos2),
    Delete(usize),
    Transform(crate::shape_transform::Op),
}
pub fn points(
    project: &Project,
    index: usize,
    time: f32,
    view: &View,
    rect: Rect,
) -> Option<Vec<Pos2>> {
    if project.locked(index) || project.hidden(index) {
        return None;
    }
    let layer = crate::tracking::render_text(project, index, time, view, rect)?;
    if !matches!(
        &layer,
        Layer::Route {
            screen: Some(_),
            ..
        }
    ) {
        return None;
    }
    crate::scene::route_layer_points(view, rect, &layer)
}
pub fn edit(
    project: &mut Project,
    index: usize,
    time: f32,
    view: &View,
    rect: Rect,
    operation: Edit,
) -> bool {
    if !rect.is_positive() {
        return false;
    }
    let Some(mut desired) = points(project, index, time, view, rect) else {
        return false;
    };
    match operation {
        Edit::Transform(op) => {
            for p in &mut desired {
                let [x, y] = op.map([p.x as f64, p.y as f64]);
                *p = egui::pos2(x as f32, y as f32);
            }
        }
        Edit::Move(index, target) => {
            let Some(point) = desired.get_mut(index) else {
                return false;
            };
            *point = target;
        }
        Edit::Insert(after, target) => {
            if desired.len() >= 4096 || after >= desired.len().saturating_sub(1) {
                return false;
            }
            desired.insert(after + 1, target);
        }
        Edit::Delete(index) => {
            if desired.len() <= 2 || index >= desired.len() {
                return false;
            }
            desired.remove(index);
        }
    }
    if !desired.iter().all(|p| p.is_finite()) {
        return false;
    }
    let Some(Layer::Route {
        screen: Some(evaluated),
        scale,
        rotation,
        ..
    }) = crate::tracking::render_text(project, index, time, view, rect)
    else {
        return false;
    };
    let Some(Layer::Route {
        screen: Some(original),
        ..
    }) = project.layers.get(index)
    else {
        return false;
    };
    if !scale.is_finite() || scale <= 0.000001 || !rotation.is_finite() {
        return false;
    }
    let delta = [
        evaluated[0][0] - original[0][0],
        evaluated[0][1] - original[0][1],
    ];
    let rot = egui::emath::Rot2::from_angle(rotation.to_radians());
    let inverse = egui::emath::Rot2::from_angle(-rotation.to_radians());
    let unturned = desired
        .iter()
        .map(|p| (inverse * (*p - rect.min) / scale).to_pos2())
        .collect::<Vec<_>>();
    // A bounds-center pivot changes when a vertex moves. Solve its translation for the entire desired path.
    let center = Rect::from_points(&unturned).center().to_vec2();
    let shift = rot * center * scale - center;
    let encoded = unturned
        .into_iter()
        .map(|p| {
            let p = p.to_vec2() + shift;
            [
                p.x as f64 / rect.width() as f64 - delta[0],
                p.y as f64 / rect.height() as f64 - delta[1],
            ]
        })
        .collect::<Vec<_>>();
    if crate::scene::frame_route_center(&encoded).is_none() {
        return false;
    }
    let Some(Layer::Route { screen, .. }) = project.layers.get_mut(index) else {
        return false;
    };
    *screen = Some(encoded);
    true
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::{Camera, Layer, Project};
    use eframe::egui::{Pos2, Rect, vec2};
    #[test]
    fn edit_rejects_invalid_indices_targets_minimum_and_full_paths() {
        let mut project = Project::default();
        let mut layer = Layer::new_route(vec![[0., 0.], [1., 1.]], false);
        if let Layer::Route { screen, .. } = &mut layer {
            *screen = Some(vec![[0.2, 0.3], [0.4, 0.3]]);
        }
        project.insert_layer(0, layer, Default::default());
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(800., 400.));
        let view = crate::geo::View::new(
            &Camera {
                center: [0., 0.],
                zoom: 2.,
                bearing: 0.,
                pitch: 0.,
            },
            [800., 400.],
            false,
        );
        let saved = project.clone();
        assert!(!edit(&mut project, 0, 1., &view, rect, Edit::Delete(0)));
        assert!(!edit(
            &mut project,
            0,
            1.,
            &view,
            rect,
            Edit::Move(usize::MAX, Pos2::ZERO)
        ));
        assert!(!edit(
            &mut project,
            0,
            1.,
            &view,
            rect,
            Edit::Move(0, Pos2::new(f32::NAN, 0.))
        ));
        assert!(!edit(
            &mut project,
            0,
            1.,
            &view,
            rect,
            Edit::Insert(usize::MAX, Pos2::ZERO)
        ));
        assert_eq!(project, saved);
        project.meta_mut(0).hidden = true;
        assert!(!edit(
            &mut project,
            0,
            1.,
            &view,
            rect,
            Edit::Move(0, Pos2::ZERO)
        ));
        project.meta_mut(0).hidden = false;
        if let Layer::Route { screen, .. } = &mut project.layers[0] {
            *screen = Some(vec![[0.2, 0.3]; 4096]);
        }
        let saved = project.clone();
        assert!(!edit(
            &mut project,
            0,
            1.,
            &view,
            rect,
            Edit::Insert(0, Pos2::ZERO)
        ));
        assert_eq!(project, saved);
    }

    #[test]
    fn turned_vertex_edit_holds_other_points_and_topology_edits_keep_geometry() {
        let mut project = Project::default();
        let mut layer = Layer::new_route(vec![[0., 0.], [1., 1.]], false);
        if let Layer::Route {
            screen,
            scale,
            rotation,
            ..
        } = &mut layer
        {
            *screen = Some(vec![[0.2, 0.3], [0.3, 0.5], [0.5, 0.2]]);
            *scale = 1.7;
            *rotation = 37.;
        }
        project.insert_layer(0, layer, Default::default());
        let rect = Rect::from_min_size(eframe::egui::pos2(20., 30.), vec2(800., 400.));
        let view = crate::geo::View::new(
            &Camera {
                center: [0., 0.],
                zoom: 2.,
                bearing: 0.,
                pitch: 0.,
            },
            [800., 400.],
            false,
        );
        let before = points(&project, 0, 1., &view, rect).unwrap();
        let target = before[0] + vec2(-90., 50.);
        assert!(edit(
            &mut project,
            0,
            1.,
            &view,
            rect,
            Edit::Move(0, target)
        ));
        let after = points(&project, 0, 1., &view, rect).unwrap();
        assert!(after[0].distance(target) < 0.01);
        for i in 1..3 {
            assert!(before[i].distance(after[i]) < 0.01);
        }
        let middle = after[0] + (after[1] - after[0]) * 0.5;
        assert!(edit(
            &mut project,
            0,
            1.,
            &view,
            rect,
            Edit::Insert(0, middle)
        ));
        let inserted = points(&project, 0, 1., &view, rect).unwrap();
        assert!(inserted[1].distance(middle) < 0.01);
        for (a, b) in after.iter().zip([inserted[0], inserted[2], inserted[3]]) {
            assert!(a.distance(b) < 0.01);
        }
        assert!(edit(&mut project, 0, 1., &view, rect, Edit::Delete(1)));
        let deleted = points(&project, 0, 1., &view, rect).unwrap();
        for (a, b) in after.iter().zip(deleted) {
            assert!(a.distance(b) < 0.01);
        }
        project.meta_mut(0).locked = true;
        let saved = project.clone();
        assert!(!edit(
            &mut project,
            0,
            1.,
            &view,
            rect,
            Edit::Move(0, Pos2::ZERO)
        ));
        assert_eq!(project, saved);
    }
}
