//! Model and displayed map depth at a preview click.
use super::Cache;
use crate::map_depth::surface_mesh;
use crate::{
    geo::View,
    project::{Camera, Layer, Project},
};
use anyhow::Result;
use egui::{Pos2, Rect};
use glam::{DVec2, DVec3, Vec3Swizzles};
use openmapvideo_model3d::{
    model_surface::Occluder,
    model_surface_query::{Hit, Query},
};

pub(crate) fn pointer_query(rect: Rect, point: Pos2, ppp: f32) -> Option<Query> {
    if !rect.is_positive() || !rect.contains(point) {
        return None;
    }
    let local = point - rect.min;
    let query = Query {
        ndc: [
            2. * f64::from(local.x / rect.width()) - 1.,
            1. - 2. * f64::from(local.y / rect.height()),
        ],
        size: [
            (ppp * rect.width()).ceil() as u32,
            (ppp * rect.height()).ceil() as u32,
        ],
    };
    query
        .size
        .iter()
        .all(|v| (1..=4096).contains(v))
        .then_some(query)
}

// Map vertices are already clipped to positive w when the host builds this mesh.
// Window depth varies linearly across the projected triangle.
fn ground_depth(mesh: &Occluder, point: DVec2) -> f32 {
    let mut nearest = 1f32;
    for triangle in mesh.indices.as_chunks::<3>().0 {
        let [a, b, c] = triangle.map(|i| {
            let [x, y, z, w] = mesh.vertices[i as usize].map(f64::from);
            DVec3::new(x, y, z) / w
        });
        let ab = b.xy() - a.xy();
        let ac = c.xy() - a.xy();
        let area = ab.perp_dot(ac);
        if area == 0. {
            continue;
        }
        let offset = point - a.xy();
        let u = offset.perp_dot(ac) / area;
        let v = ab.perp_dot(offset) / area;
        if u >= 0. && v >= 0. && u + v <= 1. {
            let z = (a.z + u * (b.z - a.z) + v * (c.z - a.z)) as f32;
            if z >= 0. {
                nearest = nearest.min(z);
            }
        }
    }
    nearest
}

pub(crate) struct Picked {
    pub index: usize,
    pub surface: Option<Hit>,
}
impl Cache {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn nearest_content(
        &self,
        project: &Project,
        time: f32,
        camera: Camera,
        view: &View,
        rect: Rect,
        query: Query,
        ignore_panel: Option<usize>,
    ) -> Result<Option<Picked>> {
        let mut nearest: Option<(usize, Hit)> = None;
        for (i, layer) in project.layers.iter().enumerate() {
            if !matches!(layer, Layer::Model(_)) || !self.entries.contains_key(&(i as u64)) {
                continue;
            }
            let Some(model) = crate::model_follow::evaluated(project, i, time, view)
                .map_err(anyhow::Error::msg)?
            else {
                continue;
            };
            let Some(matrix) = model.matrix(view) else {
                continue;
            };
            // A replaced or failed model is not displayed by this resident entry.
            let Ok(resident) = self.resident(i, &model) else {
                continue;
            };
            let animation =
                crate::model_attachment::animation(project, i, &model, &resident, time)?;
            if let Some(hit) = resident.pick_surface(matrix.as_mat4(), query, animation)?
                && nearest
                    .as_ref()
                    .is_none_or(|(_, old)| hit.depth < old.depth)
            {
                nearest = Some((i, hit));
            }
        }
        let mut draws = Vec::new();
        if self.picker.is_some() {
            for (index, meta) in project.meta.iter().take(project.layers.len()).enumerate() {
                if Some(index) == ignore_panel {
                    continue;
                }
                let matrix = if meta.model_attachment.is_some() {
                    self.attachment_evaluated(project, index, time, view)?
                        .filter(|place| place.opacity > 0.)
                        .and_then(|place| {
                            view.model_to_clip(place.anchor)
                                .map(|camera| camera * place.plane)
                        })
                } else {
                    self.panels.map_text_matrix(project, index, view)
                };
                if let Some(matrix) = matrix
                    && let Some(draw) = self.panels.pick_draw(meta.id, index, matrix, query)
                {
                    draws.push(draw);
                }
            }
        }
        let mut limit = 1.;
        if (nearest.is_some() || !draws.is_empty()) && project.background.map {
            let fresh;
            let mesh = if let Some(surface) = &self.surface
                && surface.camera == camera
                && surface.globe == project.globe
                && surface.size == <[f32; 2]>::from(rect.size())
            {
                surface.mesh.as_ref()
            } else {
                fresh = surface_mesh(view)?;
                &fresh
            };
            limit = ground_depth(mesh, query.ndc.into());
        }
        nearest = nearest.filter(|(_, hit)| (hit.depth as f32) < limit);
        if let Some((_, hit)) = &nearest {
            limit = hit.depth as f32;
        }
        if !draws.is_empty()
            && let Some(picker) = &self.picker
            && let Some(index) = picker.hit(query, limit, &draws)?
        {
            return Ok(Some(Picked {
                index,
                surface: None,
            }));
        }
        Ok(nearest.map(|(index, hit)| Picked {
            index,
            surface: Some(hit),
        }))
    }
    pub(crate) fn content_at(
        &self,
        project: &Project,
        time: f32,
        camera: Camera,
        view: &View,
        rect: Rect,
        point: Pos2,
    ) -> Result<Option<usize>> {
        let Some(query) = pointer_query(rect, point, self.pick_ppp) else {
            return Ok(None);
        };
        Ok(self
            .nearest_content(project, time, camera, view, rect, query, None)?
            .map(|hit| hit.index))
    }
}
