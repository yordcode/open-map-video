//! Physical placement of pinned text in the map's local metre frame.
use crate::{
    geo::{LonLat, View},
    project::{Layer, Project},
};
use egui::{DragValue, Pos2, Rect, Slider, Ui};
use glam::{DMat4, DVec3};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Mode {
    #[default]
    Ground,
    Standing,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Placement {
    mode: Mode,
    zoom: f64,
    heading: f64,
    tilt: f64,
    thickness: f64,
}

impl Default for Placement {
    fn default() -> Self {
        Self {
            mode: Mode::Ground,
            zoom: 10.,
            heading: 0.,
            tilt: 0.,
            thickness: 0.,
        }
    }
}

impl Placement {
    pub(crate) fn normalize(&mut self) {
        for (value, min, max, default) in [
            (&mut self.zoom, 0., 22., 10.),
            (&mut self.heading, -180., 180., 0.),
            (&mut self.tilt, -80., 80., 0.),
            (&mut self.thickness, 0., 1e6, 0.),
        ] {
            *value = if value.is_finite() {
                value.clamp(min, max)
            } else {
                default
            };
        }
    }

    pub(crate) fn relief(self) -> bool {
        self.mode == Mode::Standing && self.thickness > 0.
    }

    pub(crate) fn matrix(
        self,
        view: &View,
        anchor: LonLat,
        layout: Rect,
        reference: Pos2,
    ) -> Option<DMat4> {
        let camera = view.model_to_clip(anchor)?;
        let metres = std::f64::consts::TAU * 6_378_137. * anchor[1].to_radians().cos()
            / (256. * self.zoom.exp2());
        let turn = DMat4::from_rotation_y(-self.heading.to_radians());
        let right = turn.transform_vector3(DVec3::X);
        let north = turn.transform_vector3(-DVec3::Z);
        let size = layout.size();
        let offset = layout.center() - reference;
        let (up, centre, depth) = match self.mode {
            Mode::Ground => (
                north,
                (right * f64::from(offset.x) - north * f64::from(offset.y)) * metres
                    + DVec3::Y * 0.02_f64.max(metres * 0.01),
                1.,
            ),
            Mode::Standing => {
                let (sin, cos) = self.tilt.to_radians().sin_cos();
                let up = DVec3::Y * cos + north * sin;
                let centre = (right * f64::from(offset.x) + up * f64::from(size.y * 0.5)) * metres;
                (up, centre, if self.relief() { self.thickness } else { 1. })
            }
        };
        let plane = DMat4::from_cols(
            (right * f64::from(size.x) * metres).extend(0.),
            (up * f64::from(size.y) * metres).extend(0.),
            (right.cross(up) * depth).extend(0.),
            centre.extend(1.),
        );
        let matrix = camera * plane;
        matrix.is_finite().then_some(matrix)
    }
}

pub(crate) fn active(project: &Project, index: usize) -> Option<(LonLat, Placement)> {
    if project.meta.get(index).is_some_and(|meta| {
        meta.hidden || meta.attachment.is_some() || meta.model_attachment.is_some()
    }) {
        return None;
    }
    match project.layers.get(index)? {
        Layer::Title {
            anchor: Some(anchor),
            map_text: Some(placement),
            ..
        }
        | Layer::TextFx {
            anchor: Some(anchor),
            map_text: Some(placement),
            ..
        } => Some((*anchor, *placement)),
        _ => None,
    }
}

pub(crate) fn inspector(ui: &mut Ui, placement: &mut Option<Placement>, zoom: f64) {
    ui.label("Map orientation");
    let mut mode = placement.as_ref().map(|value| value.mode);
    if crate::inspector::named_grid(
        ui, &mut mode,
        &[(None, "Billboard"), (Some(Mode::Ground), "On ground"), (Some(Mode::Standing), "Standing")],
        |p, r, mode, _, _, _, ink| {
            let c = r.center();
            let w = r.width() * 0.4;
            let stroke = egui::Stroke::new(1.5, ink);
            let at = |x: f32, y: f32| c + egui::vec2(x, y) * w;
            match mode {
                None => {
                    p.rect_stroke(r.shrink(1.), 2., stroke, egui::StrokeKind::Inside);
                    p.text(c, egui::Align2::CENTER_CENTER, "T", egui::FontId::proportional(13.), ink);
                }
                Some(Mode::Ground) => {
                    p.add(egui::Shape::closed_line(vec![at(-1., 0.6), at(-0.6, -0.4), at(0.6, -0.4), at(1., 0.6)], stroke));
                    p.line_segment([at(-0.45, 0.1), at(0.45, 0.1)], stroke);
                }
                Some(Mode::Standing) => {
                    p.line_segment([at(-1., 0.8), at(1., 0.8)], stroke);
                    p.line_segment([at(0., -0.85), at(0., 0.8)], stroke);
                    p.line_segment([at(-0.7, -0.85), at(0.7, -0.85)], stroke);
                }
            }
        },
    ) {
        if let Some(mode) = mode {
            placement.get_or_insert_with(|| Placement { zoom, ..Default::default() }).mode = mode;
        } else {
            *placement = None;
        }
    }
    if let Some(value) = placement {
        crate::theme::labeled(ui, "Map heading °", |ui| {
            ui.add(Slider::new(&mut value.heading, -180. ..=180.))
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Size reference zoom");
            ui.add(DragValue::new(&mut value.zoom).range(0. ..=22.).speed(0.05));
            if ui.button("Use current zoom").clicked() {
                value.zoom = zoom;
            }
        });
        if value.mode == Mode::Standing {
            crate::theme::labeled(ui, "Back tilt °", |ui| {
                ui.add(Slider::new(&mut value.tilt, -80. ..=80.))
            });
            crate::theme::labeled(ui, "Thickness (m)", |ui| {
                ui.add(
                    DragValue::new(&mut value.thickness)
                        .range(0. ..=1e6)
                        .speed(0.1),
                )
            });
        }
        value.normalize();
    }
}
