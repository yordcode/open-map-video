//! Light sweep timing and a soft band clipped to the region mesh.
use crate::{
    anim::{ease, ease_label},
    project::Ease,
    region::triangulate_with_holes,
    region_controls::RegionControls,
    scene::rgba,
    surface_clip::{ClipSet, MAX_VERTICES},
};
use egui::{
    Color32, Mesh, Painter, Pos2, Shape, Slider, Ui, Vec2,
    epaint::{Vertex, WHITE_UV},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Settings {
    delay: f32,
    colour: [u8; 4],
    ease: Ease,
    repeat: bool,
    count: u32,
    pub(crate) offset: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            delay: 0.,
            colour: [255; 4],
            ease: Ease::Linear,
            repeat: true,
            count: 1,
            offset: 0.,
        }
    }
}

impl Settings {
    pub(crate) fn from_delay(delay: f32) -> Self {
        Self {
            delay,
            ..Self::default()
        }
    }

    pub(crate) fn normalize(&mut self) {
        self.delay = if self.delay.is_finite() {
            self.delay.clamp(0., 60.)
        } else {
            0.
        };
        self.count = self.count.clamp(1, 30);
        if !self.offset.is_finite() || self.offset < 0. {
            self.offset = 0.;
        }
    }

    pub(crate) fn entrance(&self, seconds: f32) -> f32 {
        (self.delay + seconds - self.offset).max(0.)
    }

    fn phase(&self, elapsed: f32, seconds: f32) -> Option<f32> {
        let progress = (elapsed + self.offset - self.delay) / seconds;
        (progress >= 0. && (self.repeat || progress < self.count as f32))
            .then(|| ease(self.ease, progress.fract()))
    }

    pub(crate) fn inspector(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label("Sweep colour");
            crate::theme::colour_button_srgba_unmultiplied(ui, &mut self.colour);
        });
        crate::theme::labeled(ui, "Sweep delay (s)", |ui| {
            ui.add(Slider::new(&mut self.delay, 0. ..=60.))
        });
        if crate::inspector::advanced(ui) {
            crate::theme::labeled(ui, "Sweep easing", |ui| {
                egui::ComboBox::from_id_salt("Sweep easing")
                    .selected_text(ease_label(self.ease))
                    .show_ui(ui, |ui| {
                        for value in [Ease::Linear, Ease::InOut, Ease::Out, Ease::Cinematic] {
                            ui.selectable_value(&mut self.ease, value, ease_label(value));
                        }
                    })
                    .response
            });
        }
        ui.checkbox(&mut self.repeat, "Loop sweep");
        if !self.repeat {
            crate::theme::labeled(ui, "Sweep count", |ui| {
                ui.add(Slider::new(&mut self.count, 1..=30))
            });
        }
    }

    pub(crate) fn paint(
        &self,
        painter: &Painter,
        outer: &[Pos2],
        holes: &[Vec<Pos2>],
        controls: &RegionControls,
        frame: Frame,
    ) {
        let Some(phase) = self.phase(frame.elapsed, controls.sweep_seconds) else {
            return;
        };
        let brightness = controls.sweep_brightness * frame.alpha;
        let width = controls.sweep_width * frame.scale;
        if brightness <= 0. || self.colour[3] == 0 || width <= 0. {
            return;
        }
        let tangent = Vec2::angled(controls.sweep_angle.to_radians());
        let normal = tangent.rot90();
        let (low, high) = bounds(outer, normal);
        let (left, right) = bounds(outer, tangent);
        let radius = width * 2.5;
        let centre = low - radius + phase * (high - low + 2. * radius);
        const STRIPS: usize = 16;
        let rects = (0..STRIPS)
            .map(|i| {
                let edge = |j| centre + radius * (2. * j as f32 / STRIPS as f32 - 1.);
                let point = |x: f32, y: f32| (tangent * x + normal * y).to_pos2();
                let (a, b) = (edge(i), edge(i + 1));
                vec![
                    point(left, a),
                    point(right, a),
                    point(right, b),
                    point(left, b),
                ]
            })
            .collect();
        let Some(clip) = ClipSet::new(rects) else {
            return;
        };
        let (positions, indices) = triangulate_with_holes(outer, holes);
        let mesh = Mesh {
            vertices: positions
                .into_iter()
                .map(|pos| Vertex {
                    pos,
                    uv: WHITE_UV,
                    color: Color32::WHITE,
                })
                .collect(),
            indices,
            ..Default::default()
        };
        if let Some(light) = clip.clip_map(&mesh, MAX_VERTICES, |_, vertex| {
            let distance = (vertex.pos.to_vec2().dot(normal) - centre) / width;
            vertex.color = rgba(self.colour, brightness * (-distance * distance).exp());
        }) && !light.indices.is_empty()
        {
            painter.add(Shape::mesh(light));
        }
    }
}

pub(crate) struct Frame {
    pub elapsed: f32,
    pub scale: f32,
    pub alpha: f32,
}

fn bounds(points: &[Pos2], direction: Vec2) -> (f32, f32) {
    points
        .iter()
        .map(|point| point.to_vec2().dot(direction))
        .fold((f32::INFINITY, f32::NEG_INFINITY), |(low, high), value| {
            (low.min(value), high.max(value))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sweep_phase_obeys_delay_easing_count_and_repeat() {
        let mut sweep = Settings {
            delay: 0.5,
            ease: Ease::Out,
            repeat: false,
            count: 2,
            ..Default::default()
        };
        assert_eq!(sweep.phase(0.25, 1.), None);
        assert_eq!(sweep.phase(1.0, 1.), Some(0.875));
        assert_eq!(sweep.phase(2.5, 1.), None);
        sweep.repeat = true;
        assert_eq!(sweep.phase(2.5, 1.), Some(0.));
    }
}
