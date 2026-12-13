//! Measurement guides that appear before the graphic and retract as it resolves.
use super::*;
use egui::{Align2, Color32, FontId, Stroke};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum MeasureColor {
    #[default]
    Cyan,
    White,
    Gold,
    Green,
    Orange,
    Purple,
}
impl MeasureColor {
    pub(super) const ALL: [(Self, &'static str); 6] = [
        (Self::Cyan, "Cyan"),
        (Self::White, "White"),
        (Self::Gold, "Gold"),
        (Self::Green, "Green"),
        (Self::Orange, "Orange"),
        (Self::Purple, "Purple"),
    ];
    fn color(self) -> Color32 {
        let [r, g, b] = match self {
            Self::Cyan => [116, 221, 255],
            Self::White => [248, 250, 255],
            Self::Gold => [251, 212, 101],
            Self::Green => [132, 239, 155],
            Self::Orange => [255, 169, 96],
            Self::Purple => [196, 149, 250],
        };
        Color32::from_rgb(r, g, b)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub width: String,
    pub height: String,
    pub color: MeasureColor,
    pub label_size: f32,
    pub corners: bool,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            width: String::new(),
            height: String::new(),
            color: MeasureColor::Cyan,
            label_size: 1.,
            corners: true,
        }
    }
}
impl Settings {
    pub(super) fn normalize(&mut self) {
        self.label_size = bounded(self.label_size, 0.45, 2.5, 1.);
        for label in [&mut self.width, &mut self.height] {
            if let Some((end, _)) = label.char_indices().nth(64) {
                label.truncate(end);
            }
        }
    }

    pub(super) fn paint(&self, painter: &Painter, view: Rect, bounds: Rect, time: f32) {
        let scale = (view.height() / 720.).clamp(0.30, 4.);
        let growth = (time / 0.33).clamp(0., 1.);
        let retract = ((1. - time) / 0.30).clamp(0., 1.);
        let opacity = (time * 8.).min(1.) * retract;
        if opacity <= 0. {
            return;
        }
        let color = self.color.color().gamma_multiply(opacity);
        let stroke = Stroke::new((1.2 * scale).max(0.7), color);
        let label_font = FontId::monospace(14. * scale * self.label_size);
        let gap = 11. * scale;
        let length = growth * retract;
        let pts = [
            bounds.left_top(),
            bounds.right_top(),
            bounds.right_bottom(),
            bounds.left_bottom(),
        ];
        if self.corners {
            for p in pts {
                painter.circle_filled(p, 2.5 * scale, color);
            }
        }
        let width_above = bounds.top() >= view.top() + gap * 3.;
        let height_on_right = bounds.right() + gap * 6. <= view.right();
        let y = if width_above {
            bounds.top() - gap
        } else {
            bounds.bottom() + gap
        };
        let x = if height_on_right {
            bounds.right() + gap
        } else {
            bounds.left() - gap
        };
        let horizontal = [egui::pos2(bounds.left(), y), egui::pos2(bounds.right(), y)];
        let vertical = [egui::pos2(x, bounds.top()), egui::pos2(x, bounds.bottom())];
        for [a, b] in [horizontal, vertical] {
            let middle = a.lerp(b, 0.5);
            painter.line_segment([middle.lerp(a, length), middle.lerp(b, length)], stroke);
            let along = (b - a).normalized();
            let tick = along.rot90() * gap * 0.3 * length;
            for p in [middle.lerp(a, length), middle.lerp(b, length)] {
                painter.line_segment([p - tick, p + tick], stroke);
            }
        }
        let width_foot = if width_above {
            bounds.top()
        } else {
            bounds.bottom()
        };
        let height_foot = if height_on_right {
            bounds.right()
        } else {
            bounds.left()
        };
        for pos in horizontal {
            painter.line_segment(
                [
                    egui::pos2(pos.x, width_foot),
                    egui::pos2(pos.x, egui::lerp(width_foot..=y, length)),
                ],
                stroke,
            );
        }
        for pos in vertical {
            painter.line_segment(
                [
                    egui::pos2(height_foot, pos.y),
                    egui::pos2(egui::lerp(height_foot..=x, length), pos.y),
                ],
                stroke,
            );
        }
        if growth > 0.52 {
            let label = |text: &str, pixels: f32| {
                if text.trim().is_empty() {
                    format!("{:.0} px", pixels * 1080. / view.height().max(1.))
                } else {
                    text.to_owned()
                }
            };
            let dx = if height_on_right {
                gap * 0.32
            } else {
                -gap * 0.32
            };
            let dy = if width_above { -gap * 0.28 } else { gap * 0.28 };
            painter.text(
                egui::pos2(bounds.center().x, y + dy),
                if width_above {
                    Align2::CENTER_BOTTOM
                } else {
                    Align2::CENTER_TOP
                },
                label(&self.width, bounds.width()),
                label_font.clone(),
                color,
            );
            painter.text(
                egui::pos2(x + dx, bounds.center().y),
                if height_on_right {
                    Align2::LEFT_CENTER
                } else {
                    Align2::RIGHT_CENTER
                },
                label(&self.height, bounds.height()),
                label_font,
                color,
            );
        }
    }
}
