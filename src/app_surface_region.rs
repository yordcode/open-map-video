//! Draw and replace planar polygons using visible model-face hits.
use super::*;
use crate::model_attachment::{
    self, Attachment, Mount, Orientation, Settings, Source, region::Patch,
};
use crate::tracking::LayerId;
use anyhow::{Context, Result, ensure};
use openmapvideo_model3d::model_surface_query::{Anchor, MAX_OUTLINE_VERTICES};
use std::sync::Arc;

pub(super) struct Draft {
    parent: LayerId,
    digest: String,
    child: Option<LayerId>,
    pub(super) anchors: Vec<Anchor>,
    moving: Option<usize>,
}

impl Draft {
    pub(super) fn undo_vertex(&mut self) {
        if self.moving.is_none() {
            self.anchors.pop();
        }
    }
}

impl App {
    pub(crate) fn move_surface_corner(&mut self, child: usize, corner: usize) -> Result<()> {
        let Some(Layer::Region(r)) = self.project.layers.get(child) else {
            anyhow::bail!("Missing surface region");
        };
        let patch = r.surface.as_ref().context("Missing region vertices")?;
        ensure!(corner < patch.anchors.len(), "Missing region corner");
        let anchors = patch.anchors.clone();
        self.redraw_surface_region(child)?;
        let draft = self.surface_region.as_mut().unwrap();
        draft.anchors = anchors;
        draft.moving = Some(corner);
        self.status = format!(
            "Click the new position of corner {}. Escape cancels.",
            corner + 1
        );
        Ok(())
    }

    pub(crate) fn redraw_surface_region(&mut self, child: usize) -> Result<()> {
        let attachment = self
            .project
            .meta(child)
            .model_attachment
            .context("Missing region binding")?;
        let (parent, _, _) = model_attachment::parent_at(
            &self.project,
            &attachment,
            self.playhead,
            &self.view(self.map_rect),
        )?
        .context("Move the playhead onto the parent model")?;
        self.begin_surface_region(parent, Some(child))
    }
    pub(crate) fn begin_surface_region(
        &mut self,
        parent: usize,
        child: Option<usize>,
    ) -> Result<()> {
        ensure!(
            !self.project.locked(parent) && !child.is_some_and(|i| self.project.locked(i)),
            "Unlock the model and region to draw"
        );
        let model = crate::model_follow::evaluated(
            &self.project,
            parent,
            self.playhead,
            &self.view(self.map_rect),
        )
        .map_err(anyhow::Error::msg)?
        .context("Show the model at the playhead to draw")?;
        let draft = Draft {
            parent: self.project.meta(parent).id,
            digest: model.asset.digest,
            child: child.map(|i| self.project.meta(i).id),
            anchors: vec![],
            moving: None,
        };
        self.set_tool(Tool::Select);
        self.map_tools.cancel_pick();
        self.surface_region = Some(draft);
        self.playing = false;
        self.status="Click corners on one flat model surface. Enter finishes, Undo removes a corner, and Escape cancels.".into();
        Ok(())
    }
    fn region_targets(&self, draft: &Draft) -> Result<(usize, Option<usize>)> {
        let index = |id| {
            self.project
                .meta
                .iter()
                .position(|m| m.id == id)
                .context("Region target was removed")
        };
        let parent = index(draft.parent)?;
        let child = draft.child.map(index).transpose()?;
        ensure!(
            self.sel == Selection::Layer(child.unwrap_or(parent)),
            "Region selection changed"
        );
        ensure!(
            !self.project.locked(parent) && !child.is_some_and(|i| self.project.locked(i)),
            "Region target is locked"
        );
        ensure!(
            matches!(self.project.layers.get(parent),Some(Layer::Model(m)) if m.asset.digest==draft.digest),
            "Parent model changed"
        );
        if let Some(i) = child {
            ensure!(
                self.project.meta[i]
                    .model_attachment
                    .as_ref()
                    .is_some_and(|a| a.contains_parent(draft.parent)),
                "Region binding changed"
            );
        }
        Ok((parent, child))
    }
    pub(super) fn surface_region_input(
        &mut self,
        ui: &egui::Ui,
        resp: &egui::Response,
        rect: Rect,
    ) -> bool {
        let Some(draft) = self.surface_region.as_ref() else {
            return false;
        };
        let (parent, child) = match self.region_targets(draft) {
            Ok(t) => t,
            Err(e) => {
                self.status = e.to_string();
                self.surface_region = None;
                return false;
            }
        };
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
        }
        if resp.double_clicked() && draft.moving.is_none() {
            self.finish_draft();
            return true;
        }
        if resp.clicked()
            && let Some(point) = resp.interact_pointer_pos()
        {
            let picked = (|| -> Result<Anchor> {
                ensure!(
                    draft.moving.is_some() || draft.anchors.len() < MAX_OUTLINE_VERTICES,
                    "Surface region vertex limit reached"
                );
                let query = crate::model3d::pointer_query(rect, point, ui.ctx().pixels_per_point())
                    .context("Click inside the viewport")?;
                let hit = self
                    .tex
                    .models
                    .nearest_content(
                        &self.project,
                        self.playhead,
                        self.cam,
                        &self.view(rect),
                        rect,
                        query,
                        child,
                    )?
                    .context("Click a visible face on this model")?;
                ensure!(
                    hit.index == parent,
                    "Click a visible face on the selected model"
                );
                let surface = hit.surface.context("An attachment covers this face")?;
                if let Some(first) = draft.anchors.first() {
                    ensure!(
                        surface.anchor.node == first.node && surface.anchor.mesh == first.mesh,
                        "Use one rigid part of the model"
                    );
                }
                Ok(surface.anchor)
            })();
            match picked {
                Ok(anchor) => {
                    let draft = self.surface_region.as_mut().unwrap();
                    if let Some(i) = draft.moving {
                        let original = draft.anchors[i];
                        draft.anchors[i] = anchor;
                        if let Err(e) = self.finish_surface_region() {
                            self.surface_region.as_mut().unwrap().anchors[i] = original;
                            self.status = e.to_string();
                        }
                        return true;
                    }
                    draft.anchors.push(anchor);
                    self.status = format!(
                        "{} corners. Enter finishes the region.",
                        draft.anchors.len()
                    );
                }
                Err(e) => self.status = e.to_string(),
            }
        }
        true
    }
    pub(super) fn finish_surface_region(&mut self) -> Result<()> {
        let draft = self
            .surface_region
            .as_ref()
            .context("No surface region in progress")?;
        let (parent, child) = self.region_targets(draft)?;
        let model = crate::model_follow::evaluated(
            &self.project,
            parent,
            self.playhead,
            &self.view(self.map_rect),
        )
        .map_err(anyhow::Error::msg)?
        .context("Show the parent model at the playhead")?;
        let resident = self.tex.models.resident(parent, &model)?;
        let request =
            model_attachment::animation(&self.project, parent, &model, &resident, self.playhead)?;
        let patch = Arc::new(Patch::new(&resident, request, draft.anchors.clone())?);
        let before = self.project.clone();
        let selected = if let Some(i) = child {
            let Some(Layer::Region(_)) = self.project.layers.get(i) else {
                anyhow::bail!("Surface region was removed")
            };
            if let Some(binding) = self.project.meta_mut(i).model_attachment.as_mut()
                && let Source::Model { mount, .. } = &mut binding.source
            {
                *mount = Mount::Surface(patch.anchors[0]);
            }
            let Layer::Region(r) = &mut self.project.layers[i] else {
                unreachable!()
            };
            r.surface = Some(patch);
            i
        } else {
            let mut r = Region::new("Surface region".into(), vec![]);
            r.fill = [245, 185, 66, 180];
            r.start = self.playhead.max(model.start);
            if model.end - r.start < 0.01 {
                r.start = model.start;
            }
            r.end = model.end;
            let binding = Attachment {
                source: Source::Model {
                    parent: draft.parent,
                    digest: draft.digest.clone(),
                    segments: vec![],
                    mount: Mount::Surface(patch.anchors[0]),
                },
                settings: Settings {
                    orientation: Orientation::Fixed,
                    double_sided: false,
                    ..Default::default()
                },
            };
            r.surface = Some(patch);
            let i = self.project.layers.len();
            self.project.insert_layer(
                i,
                Layer::Region(r),
                crate::project::LayerMeta {
                    model_attachment: Some(binding),
                    ..Default::default()
                },
            );
            i
        };
        self.history.commit(before);
        self.sel = Selection::Layer(selected);
        self.set_tool(Tool::Select);
        self.status = "Surface region saved.".into();
        Ok(())
    }
    pub(super) fn paint_surface_region(
        &self,
        painter: &Painter,
        rect: Rect,
        pointer: Option<Pos2>,
    ) {
        let Some(draft) = &self.surface_region else {
            return;
        };
        let Ok((parent, _)) = self.region_targets(draft) else {
            return;
        };
        let Ok(Some(model)) = crate::model_follow::evaluated(
            &self.project,
            parent,
            self.playhead,
            &self.view(self.map_rect),
        ) else {
            return;
        };
        let Ok(resident) = self.tex.models.resident(parent, &model) else {
            return;
        };
        let Ok(request) =
            model_attachment::animation(&self.project, parent, &model, &resident, self.playhead)
        else {
            return;
        };
        let Some(matrix) = model.matrix(&self.view(rect)) else {
            return;
        };
        let mut points = Vec::new();
        let Ok(vertices) = resident.surface_points(&draft.anchors, request) else {
            return;
        };
        for (i, point) in vertices.into_iter().enumerate() {
            let clip = matrix * point.position.extend(1.);
            if clip.w <= 0. {
                return;
            }
            let p = rect.center()
                + vec2(
                    (clip.x / clip.w) as f32 * rect.width() / 2.,
                    (-clip.y / clip.w) as f32 * rect.height() / 2.,
                );
            points.push(p);
            painter.circle_filled(
                p,
                4.,
                if draft.moving == Some(i) {
                    Color32::YELLOW
                } else {
                    Color32::LIGHT_GREEN
                },
            );
        }
        if draft.moving.is_none()
            && let Some(p) = pointer.filter(|p| rect.contains(*p))
        {
            points.push(p);
        }
        if points.len() > 1 {
            painter.add(egui::Shape::line(
                points,
                Stroke::new(2., Color32::LIGHT_GREEN),
            ));
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    pub(crate) fn authored_window() -> (App, egui::Context, Rect) {
        let ctx = egui::Context::default();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        app.cam = Camera {
            center: [0., 0.],
            zoom: 17.,
            bearing: 0.,
            pitch: 0.,
        };
        app.project.background.map = false;
        app.project.stops = vec![CameraStop {
            t: 0.,
            hold: 0.,
            ease: Ease::Linear,
            cam: app.cam,
            style: None,
            labels: None,
            dim: 0.,
            transition: Default::default(),
            zoom_delay: 0.,
            zoom_dur: None,
            camera_phase: None,
        }];
        app.project.layers = vec![Layer::Model(
            crate::model_attachment::tests::wall_with_opening(),
        )];
        app.project.ensure_ids();
        app.sel = Selection::Layer(0);
        let rect = Rect::from_min_size(pos2(25., 32.), vec2(480., 320.));
        app.map_rect = rect;
        app.canvas_rect = app.map_rect;
        app.canvas_rect = app.map_rect;
        app.begin_surface_region(0, None).unwrap();
        event(&mut app, &ctx, rect, vec![]);
        click_model(&mut app, &ctx, rect, [0., 0., 0.]);
        assert!(
            app.surface_region.as_ref().unwrap().anchors.is_empty(),
            "window opening accepted a point"
        );
        for (n, p) in [
            [-64., 0., 64.],
            [64., 0., 64.],
            [64., 0., -64.],
            [-64., 0., -64.],
        ]
        .into_iter()
        .enumerate()
        {
            click_model(&mut app, &ctx, rect, p);
            assert_eq!(
                app.surface_region.as_ref().unwrap().anchors.len(),
                n + 1,
                "{}",
                app.status
            );
        }
        key(&mut app, &ctx, rect, Key::Enter);
        assert_eq!(app.project.layers.len(), 2, "{}", app.status);
        (app, ctx, rect)
    }
    fn event(app: &mut App, ctx: &egui::Context, rect: Rect, events: Vec<egui::Event>) {
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(640., 480.))),
                events,
                ..Default::default()
            },
            |ui| {
                app.keys(ctx);
                let view = app.view(rect);
                app.tex.models.prune(&app.project, app.playhead);
                let Layer::Model(m) = &app.project.layers[0] else {
                    unreachable!()
                };
                app.tex
                    .models
                    .paint(
                        0,
                        ui.painter(),
                        rect,
                        &view,
                        m,
                        Some(eframe::egui_wgpu::wgpu::TextureFormat::Rgba8Unorm),
                    )
                    .unwrap();
                let resp = ui.interact(
                    rect,
                    egui::Id::unique("draw-window"),
                    egui::Sense::click_and_drag(),
                );
                app.map_input(ui, &resp, rect);
            },
        );
        out.textures_delta.clear();
    }
    fn key(app: &mut App, ctx: &egui::Context, rect: Rect, k: Key) {
        event(
            app,
            ctx,
            rect,
            vec![egui::Event::Key {
                key: k,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Default::default(),
            }],
        );
    }
    fn click_model(app: &mut App, ctx: &egui::Context, rect: Rect, p: [f64; 3]) {
        let Layer::Model(m) = &app.project.layers[0] else {
            unreachable!()
        };
        let v = m
            .matrix(&app.view(rect))
            .unwrap()
            .project_point3(glam::DVec3::from_array(p));
        let pos = rect.center()
            + vec2(
                v.x as f32 * rect.width() / 2.,
                -v.y as f32 * rect.height() / 2.,
            );
        event(app, ctx, rect, vec![egui::Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            event(
                app,
                ctx,
                rect,
                vec![egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                }],
            );
        }
    }
    #[test]
    fn model_region_draw_move_cancel_lock_freeze_and_project_roundtrip() {
        let (mut app, ctx, rect) = authored_window();
        let created = app.project.clone();
        assert!(app.history.undo(&mut app.project));
        assert_eq!(app.project.layers.len(), 1);
        assert!(app.history.redo(&mut app.project));
        assert_eq!(app.project, created);
        app.move_surface_corner(1, 2).unwrap();
        click_model(&mut app, &ctx, rect, [51., 0., -45.]);
        assert_ne!(app.project, created, "{}", app.status);
        assert!(app.surface_region.is_none());
        assert!(app.history.undo(&mut app.project));
        assert_eq!(app.project, created);
        app.redraw_surface_region(1).unwrap();
        click_model(&mut app, &ctx, rect, [60., 0., 60.]);
        key(&mut app, &ctx, rect, Key::Escape);
        assert!(app.surface_region.is_none());
        assert_eq!(app.project, created);
        app.project.meta_mut(1).locked = true;
        assert!(app.move_surface_corner(1, 1).is_err());
        app.project.meta_mut(1).locked = false;
        let path = std::env::temp_dir().join(format!("omv-window-{}.omv", std::process::id()));
        project::save(&app.project, &path).unwrap();
        let p = project::load(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(p.layers, created.layers);
        // Invalid anchors drop only the bad region when loading a project.
        let mut json = serde_json::to_value(&p).unwrap();
        json["layers"][1]["surface"]["basis"] = serde_json::json!([0, 0, 0]);
        let bad_path =
            std::env::temp_dir().join(format!("omv-bad-region-{}.omv", std::process::id()));
        std::fs::write(&bad_path, serde_json::to_vec(&json).unwrap()).unwrap();
        let bad = project::load(&bad_path).unwrap();
        std::fs::remove_file(bad_path).unwrap();
        assert_eq!(bad.layers, &p.layers[..1]);
        assert_eq!(bad.meta[0].id, p.meta[0].id);
        let view = app.view(rect);
        let plane = model_attachment::evaluate(&p, 1, 1., &view)
            .unwrap()
            .unwrap()
            .plane;
        let mut p = p;
        model_attachment::detach(&mut p, 1, 1., &view).unwrap();
        p.remove_layer(0);
        assert_eq!(
            plane,
            model_attachment::evaluate(&p, 0, 1., &view)
                .unwrap()
                .unwrap()
                .plane
        );
    }
}
