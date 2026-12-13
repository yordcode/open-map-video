//! Existing inspector controls for physical attachments.
use super::*;
pub(crate) enum SurfacePick {
    ParentCenter,
    VisibleAt(egui::Pos2),
}

pub(crate) fn pick_surface(
    app: &crate::app::App,
    index: usize,
    rect: egui::Rect,
    ppp: f32,
    target: SurfacePick,
    cache: &crate::model3d::Cache,
) -> Result<Anchor> {
    let project = &app.project;
    let time = app.playhead;
    let view = app.view(rect);
    let attachment = project
        .meta(index)
        .model_attachment
        .context("Missing model attachment")?;
    let (parent, model, _) = parent_at(project, &attachment, time, &view)?
        .context("Parent is not visible at this time")?;
    let point = match target {
        SurfacePick::ParentCenter => rect.center(),
        SurfacePick::VisibleAt(point) => point,
    };
    let query = crate::model3d::pointer_query(rect, point, ppp)
        .context("Point is outside the model viewport")?;
    if let SurfacePick::VisibleAt(_) = target {
        let picked = cache
            .nearest_content(project, time, app.cam, &view, rect, query, Some(index))?
            .context("No visible model surface at this point")?;
        let surface = picked
            .surface
            .context("An attachment covers the parent at this point")?;
        ensure!(
            picked.index == parent,
            "Another model covers the parent at this point"
        );
        return Ok(surface.anchor);
    }
    let resident = cache.resident(parent, &model)?;
    let request = animation(project, parent, &model, &resident, time)?;
    let matrix = model.matrix(&view).context("Parent is outside the map")?;
    resident
        .pick_surface(matrix.as_mat4(), query, request)?
        .map(|hit| hit.anchor)
        .context("No parent model surface at this point")
}
pub fn inspector(ui: &mut egui::Ui, app: &mut crate::app::App, index: usize) {
    if !app
        .project
        .layers
        .get(index)
        .is_some_and(|layer| matches!(layer, Layer::Overlay { .. }) || text::supported(layer))
    {
        return;
    }
    if app.project.meta(index).model_attachment.is_none()
        && (app.project.meta(index).attachment.is_some()
            || !app.project.layers.iter().any(|layer| matches!(layer, Layer::Model(_))))
    {
        return;
    }
    crate::theme::section(ui, "3D attachment");
    let locked = app.project.locked(index);
    let time = app.playhead;
    let mut value = app.project.meta(index).model_attachment;
    let mut attach_to = None;
    let mut freeze = false;
    let mut restore = false;
    let mut pick = false;
    let mut seek = None;
    let mut fit = false;
    ui.add_enabled_ui(!locked, |ui| {
        if let Some(attachment) = &mut value {
            match &attachment.source {
                Source::Model { parent, .. } => {
                    let label = app.project.meta.iter().position(|m| m.id == *parent)
                        .map(|i| {
                            let name = app.project.meta(i).name;
                            if name.is_empty() { format!("Model {}", i + 1) } else { name }
                        }).unwrap_or_else(|| "Missing parent model".into());
                    ui.label(label);
                }
                Source::Frozen { .. } | Source::FrozenRegion { .. } => { ui.label("Detached physical plane"); }
            }
            ui.horizontal(|ui| {
                ui.selectable_value(&mut attachment.settings.orientation, Orientation::Billboard, "Billboard");
                ui.selectable_value(&mut attachment.settings.orientation, Orientation::Fixed, "Fixed");
            });
            for (axis, label) in ["Width m", "Height m"].iter().enumerate() {
                ui.horizontal(|ui| {
                    let label = ui.label(*label);
                    ui.add(egui::DragValue::new(&mut attachment.settings.size[axis])
                        .range(0.0001..=1e6).speed(0.5).clamp_existing_to_range(false)).labelled_by(label.id);
                });
            }
            if crate::inspector::advanced(ui) {
                for (axis, label) in ["Side offset m", "Up offset m", "Depth offset m"].iter().enumerate() {
                    ui.horizontal(|ui| {
                        let label = ui.label(*label);
                        ui.add(egui::DragValue::new(&mut attachment.settings.offset[axis])
                            .range(-1e6..=1e6).speed(0.2).clamp_existing_to_range(false)).labelled_by(label.id);
                    });
                }
            }
            let settings = &mut attachment.settings;
            if crate::inspector::advanced(ui) {
                let mut rotation = settings.rotation_keys.sample(time, settings.rotation, true);
                if crate::theme::labeled(ui, "Attachment rotation °", |ui| ui.add(egui::Slider::new(&mut rotation, -180.0..=180.).clamping(egui::SliderClamping::Edits))).changed() {
                    if settings.rotation_keys.keys.is_empty() { settings.rotation = rotation; }
                    else { settings.rotation_keys.insert(time, rotation, crate::project::Ease::Linear); }
                }
                ui.horizontal(|ui| {
                    if ui.button("Add rotation key").clicked() {
                        settings.rotation_keys.insert(time, rotation, crate::project::Ease::Linear);
                    }
                    if ui.button("Remove rotation key").clicked() {
                        settings.rotation_keys.keys.retain(|k| (k.time - time).abs() > 1e-5);
                    }
                });
            }
            let mut opacity = settings.opacity_keys.sample(time, settings.opacity, false);
            if crate::theme::labeled(ui, "Attachment opacity", |ui| ui.add(egui::Slider::new(&mut opacity, 0.0..=1.).clamping(egui::SliderClamping::Edits))).changed() {
                if settings.opacity_keys.keys.is_empty() { settings.opacity = opacity; }
                else { settings.opacity_keys.insert(time, opacity, crate::project::Ease::Linear); }
            }
            if crate::inspector::advanced(ui) {
                ui.horizontal(|ui| {
                    if ui.button("Add opacity key").clicked() {
                        settings.opacity_keys.insert(time, opacity, crate::project::Ease::Linear);
                    }
                    if ui.button("Remove opacity key").clicked() {
                        settings.opacity_keys.keys.retain(|k| (k.time - time).abs() > 1e-5);
                    }
                });
                let mut times = settings.rotation_keys.keys.iter().chain(&settings.opacity_keys.keys)
                    .map(|k| k.time).collect::<Vec<_>>();
                times.sort_by(f32::total_cmp);
                times.dedup();
                ui.horizontal(|ui| {
                    if let Some(previous) = times.iter().rev().find(|t| **t < time - 1e-5)
                        && ui.button("Previous attachment key").clicked() { seek = Some(*previous); }
                    if let Some(next) = times.iter().find(|t| **t > time + 1e-5)
                        && ui.button("Next attachment key").clicked() { seek = Some(*next); }
                });
            }
            ui.checkbox(&mut settings.double_sided, "Show both attachment faces");
            if let Source::Model { mount, .. } = &mut attachment.source {
                if ui.selectable_label(matches!(mount, Mount::Roof), "Use roof height").clicked() {
                    *mount = Mount::Roof;
                }
                if ui.button("Pick surface in preview").on_hover_text("Click a face on this attachment’s parent model.").clicked() { app.begin_surface_pick(index); }
                if ui.button("Use surface at preview centre")
                    .on_hover_text("Center the desired model face in the preview, then sample it. This queries only the selected parent.").clicked() {
                    pick = true;
                }
                if ui.button("Detach and freeze 3D placement").clicked() { freeze = true; }
            }
            if app.project.layers.get(index).is_some_and(text::supported)
                && ui.button("Fit attachment to content").clicked(){fit=true;}
            if ui.button("Return to saved 2D placement").clicked() { restore = true; }
        } else {
            for (parent, layer) in app.project.layers.iter().enumerate() {
                if matches!(layer, Layer::Model(_)) {
                    let name = app.project.meta(parent).name;
                    let label = if name.is_empty() { format!("Model {}", parent + 1) } else { name };
                    if ui.button(format!("Attach to {label}")).clicked() { attach_to = Some(parent); }
                }
            }
        }
    });
    if !locked && app.project.meta(index).model_attachment != value {
        app.project.meta_mut(index).model_attachment = value;
    }
    if let Some(parent) = attach_to
        && let Err(error) = attach(&mut app.project, index, parent, time)
    {
        app.status = error.to_string();
    }
    if fit && let Err(error) = fit_content(&mut app.project, index, time) {
        app.status = error.to_string();
    }
    if pick
        && let Err(error) = app.mount_at(
            index,
            app.map_rect,
            SurfacePick::ParentCenter,
            ui.ctx().pixels_per_point(),
        )
    {
        app.status = error.to_string();
    }
    if freeze {
        let view = app.view(app.map_rect);
        if let Err(error) = detach(&mut app.project, index, time, &view) {
            app.status = error.to_string();
        }
    }
    if restore {
        app.project.meta_mut(index).model_attachment = None;
    }
    if let Some(time) = seek {
        app.playhead = time;
        app.playing = false;
    }
}
