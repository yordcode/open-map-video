//! Vector amenity artwork and its clip-relative animation, shared by preview and export.

use egui::{Color32, Pos2, Stroke, pos2, vec2};
use serde::{Deserialize, Serialize};
use std::fmt::Write;

mod catalogue;
pub(crate) use catalogue::DRAWINGS;

type Path = &'static [[f32; 2]];

pub(crate) struct Drawing {
    pub amenity: crate::amenities::Amenity,
    pub outline: &'static [Path],
    pub accent: &'static [Path],
}

pub fn drawing(key: &str) -> Option<&'static Drawing> {
    if !crate::amenities::is_animated(key) {
        return None;
    }
    DRAWINGS.iter().find(|d| d.amenity.key == key)
}

impl Drawing {
    pub(super) fn thumbnail(&self) -> String {
        let mut svg = String::from(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" width="96" height="96" fill="none" stroke-linecap="round" stroke-linejoin="round" stroke-width="1.7">"#,
        );
        for (paths, color) in [(self.outline, "#ffffff"), (self.accent, "#ffd47a")] {
            for path in paths {
                let _ = write!(svg, r#"<polyline stroke="{color}" points=""#);
                for [x, y] in *path {
                    let _ = write!(svg, "{x},{y} ");
                }
                svg.push_str(r#""/>"#);
            }
        }
        svg.push_str("</svg>");
        svg
    }

    pub fn paint(
        &self,
        painter: &egui::Painter,
        center: Pos2,
        radius: f32,
        time: f32,
        alpha: f32,
        style: &Style,
    ) {
        let Some(frame) = style.frame(time) else {
            return;
        };
        let paths = self.outline.iter().chain(self.accent);
        let length = |path: &Path| {
            path.windows(2)
                .map(|p| point(p[0]).distance(point(p[1])))
                .sum::<f32>()
        };
        let mut remaining = if frame.reveal >= 1. {
            f32::INFINITY
        } else {
            paths.clone().map(length).sum::<f32>() * frame.reveal
        };
        let unit = radius * 0.072;
        let at = |p: Pos2| center + vec2(p.x - 12., p.y - 12. + frame.bob) * unit;
        for (i, path) in paths.enumerate() {
            if remaining <= 0. {
                break;
            }
            let (color, opacity) = if i < self.outline.len() {
                (style.line, alpha)
            } else {
                (style.accent, alpha * frame.accent)
            };
            let stroke = Stroke::new(
                frame.width * unit,
                Color32::from_rgba_unmultiplied(color[0], color[1], color[2], color[3])
                    .gamma_multiply(opacity),
            );
            let mut points = vec![at(point(path[0]))];
            for p in path.windows(2) {
                let a = point(p[0]);
                let b = point(p[1]);
                let segment = a.distance(b);
                if remaining < segment {
                    points.push(at(a.lerp(b, remaining / segment)));
                    remaining = 0.;
                    break;
                }
                points.push(at(b));
                remaining -= segment;
            }
            painter.add(egui::Shape::line(points, stroke));
        }
    }
}

fn point([x, y]: [f32; 2]) -> Pos2 {
    pos2(x, y)
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
pub enum Entrance {
    #[default]
    Draw,
    Instant,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
pub enum Motion {
    Still,
    #[default]
    Light,
    Lively,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Style {
    pub entrance: Entrance,
    pub motion: Motion,
    pub delay: f32,
    pub duration: f32,
    pub speed: f32,
    pub freeze: Option<f32>,
    pub line: [u8; 4],
    pub accent: [u8; 4],
    pub width: f32,
    pub badge: bool,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            entrance: Entrance::Draw,
            motion: Motion::Light,
            delay: 0.,
            duration: 0.85,
            speed: 1.,
            freeze: None,
            line: [255; 4],
            accent: [255, 212, 122, 255],
            width: 1.7,
            badge: true,
        }
    }
}

#[derive(Debug, PartialEq)]
struct Frame {
    reveal: f32,
    bob: f32,
    accent: f32,
    width: f32,
}

impl Style {
    pub fn normalize(&mut self) {
        let bounded = |value: f32, fallback: f32, min, max| {
            if value.is_finite() {
                value.clamp(min, max)
            } else {
                fallback
            }
        };
        self.delay = bounded(self.delay, 0., 0., 600.);
        self.duration = bounded(self.duration, 0.85, 0.05, 20.);
        self.speed = bounded(self.speed, 1., 0.1, 8.);
        self.width = bounded(self.width, 1.7, 0.45, 3.5);
        self.freeze = self.freeze.map(|t| bounded(t, 0., 0., 600.));
    }

    fn frame(self, clip_time: f32) -> Option<Frame> {
        let mut style = self;
        style.normalize();
        if !clip_time.is_finite() || clip_time < style.delay {
            return None;
        }
        let elapsed = (style.freeze.unwrap_or(clip_time) - style.delay).max(0.) * style.speed;
        let reveal = match style.entrance {
            Entrance::Draw => (elapsed / style.duration).clamp(0., 1.),
            Entrance::Instant => 1.,
        };
        let (bob, pulse) = match style.motion {
            Motion::Still => (0., 0.),
            Motion::Light => (0.34, 0.09),
            Motion::Lively => (1.15, 0.29),
        };
        let wave = (elapsed * std::f32::consts::TAU / 1.6).sin();
        Some(Frame {
            reveal,
            bob: wave * bob,
            accent: 1. - (1. - wave) * pulse * 0.5,
            width: style.width,
        })
    }

    pub fn controls(&mut self, ui: &mut egui::Ui, clip_time: f32, drawing: &Drawing) {
        use crate::inspector::{card_row, labelled_colour, named_row};
        card_row(ui, |ui, size| {
            named_row(
                ui, size,
                &mut self.entrance,
                &[(Entrance::Draw, "Draw"), (Entrance::Instant, "Instant")],
                |p, r, entrance, _, t, _, ink| {
                    let style = Style { entrance, motion: Motion::Still, line: ink.to_array(),
                        accent: ink.to_array(), ..Default::default() };
                    drawing.paint(p, r.center(), r.width() * 0.64, t * style.duration, 1., &style);
                },
            );
            named_row(
                ui, size,
                &mut self.motion,
                &[
                    (Motion::Still, "Still"),
                    (Motion::Light, "Light"),
                    (Motion::Lively, "Lively"),
                ],
                |p, r, motion, _, t, _, ink| {
                    let style = Style { entrance: Entrance::Instant, motion, line: ink.to_array(),
                        accent: ink.to_array(), ..Default::default() };
                    drawing.paint(p, r.center(), r.width() * 0.64, t * 1.6, 1., &style);
                },
            );
        });
        crate::theme::labeled(ui, "Start delay (s)", |ui| {
            ui.add(
                egui::Slider::new(&mut self.delay, 0.0..=20.0)
                    .clamping(egui::SliderClamping::Edits),
            )
        });
        if self.entrance == Entrance::Draw {
            crate::theme::labeled(ui, "Draw time (s)", |ui| {
                ui.add(
                    egui::Slider::new(&mut self.duration, 0.05..=5.0)
                        .clamping(egui::SliderClamping::Edits),
                )
            });
        }
        crate::theme::labeled(ui, "Speed ×", |ui| {
            ui.add(
                egui::Slider::new(&mut self.speed, 0.1..=4.0).clamping(egui::SliderClamping::Edits),
            )
        });
        let mut frozen = self.freeze.is_some();
        if ui.checkbox(&mut frozen, "Freeze animation").changed() {
            self.freeze = frozen.then(|| clip_time.max(self.delay));
        }
        if let Some(freeze) = &mut self.freeze {
            ui.horizontal(|ui| {
                ui.label("Freeze clip time (s)");
                ui.add(
                    egui::DragValue::new(freeze)
                        .range(0.0..=600.0)
                        .speed(0.05)
                        .fixed_decimals(2),
                );
                if ui.button("Use playhead").clicked() {
                    *freeze = clip_time.max(self.delay);
                }
            });
        }
        labelled_colour(ui, "amenity_line", "Line", &mut self.line);
        labelled_colour(ui, "amenity_accent", "Accent", &mut self.accent);
        crate::theme::labeled(ui, "Line weight", |ui| {
            ui.add(egui::Slider::new(&mut self.width, 0.45..=3.5))
        });
        ui.checkbox(&mut self.badge, "Show badge");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_motion_shares_one_row_and_colours_have_separate_palettes() {
        use crate::gallery::tests::{center, input};
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut style = Style::default();
        let out = crate::theme::test_frame(&ctx, input(None), |ui| {
            ui.set_width(360.);
            style.controls(ui, 0., &DRAWINGS[0]);
        });
        let tree = out.platform_output.accesskit_update.unwrap();
        assert_eq!(center(&tree, "Draw").y, center(&tree, "Lively").y);
        let palettes: Vec<_> = tree.nodes.iter()
            .filter(|(_, node)| node.label() == Some("#ff383c"))
            .map(|(_, node)| node.bounds().unwrap().y0)
            .collect();
        assert_eq!(palettes.len(), 2);
        let label_y = |text: &str| tree.nodes.iter()
            .find(|(_, n)| n.value() == Some(text) || n.label() == Some(text))
            .unwrap().1.bounds().unwrap().y0;
        assert!(label_y("Line") < palettes[0] && palettes[0] < label_y("Accent"));
        assert!(label_y("Accent") < palettes[1]);
    }

    #[test]
    fn seekable_animation_observes_delay_speed_and_freeze() {
        let mut style = Style {
            delay: 0.5,
            duration: 2.,
            speed: 2.,
            motion: Motion::Lively,
            ..Default::default()
        };
        assert!(style.frame(0.49).is_none());
        assert_eq!(style.frame(0.75).unwrap().reveal, 0.25);
        assert_eq!(style.frame(1.5).unwrap().reveal, 1.);
        assert_ne!(style.frame(0.75).unwrap().bob, 0.);
        style.freeze = Some(0.75);
        assert_eq!(style.frame(7.), style.frame(0.75));
        style.entrance = Entrance::Instant;
        style.motion = Motion::Still;
        assert_eq!(style.frame(0.5).unwrap().reveal, 1.);
        assert_eq!(style.frame(1.5).unwrap().bob, 0.);
        style.speed = f32::NAN;
        style.width = f32::INFINITY;
        style.normalize();
        assert_eq!(style.speed, 1.);
        assert_eq!(style.width, 1.7);
    }
}
