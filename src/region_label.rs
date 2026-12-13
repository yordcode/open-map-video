//! Label styling for both geographic regions and regions over footage.
use crate::project::Region;
use egui::{Align2, Color32, Painter, Pos2, Rect, vec2};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) enum Position {
    Left,
    #[default]
    Right,
    Above,
    Below,
    Center,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Style {
    pub position: Position,
    pub gap: f32,
    pub color: [u8; 4],
    pub outline: [u8; 4],
    pub outline_width: f32,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            position: Position::Right,
            gap: 12.,
            color: [255; 4],
            outline: [0, 0, 0, 153],
            outline_width: 1.5,
        }
    }
}

impl Style {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn normalize(&mut self) {
        self.gap = if self.gap.is_finite() {
            self.gap.clamp(0., 240.)
        } else {
            12.
        };
        self.outline_width = if self.outline_width.is_finite() {
            self.outline_width.clamp(0., 8.)
        } else {
            1.5
        };
    }

    fn anchor(&self, bounds: Rect, scale: f32) -> (Pos2, Align2) {
        let gap = self.gap * scale;
        match self.position {
            Position::Left => (bounds.left_center() - vec2(gap, 0.), Align2::RIGHT_CENTER),
            Position::Right => (bounds.right_center() + vec2(gap, 0.), Align2::LEFT_CENTER),
            Position::Above => (bounds.center_top() - vec2(0., gap), Align2::CENTER_BOTTOM),
            Position::Below => (bounds.center_bottom() + vec2(0., gap), Align2::CENTER_TOP),
            Position::Center => (bounds.center(), Align2::CENTER_CENTER),
        }
    }
}

pub(crate) fn paint(painter: &Painter, region: &Region, bounds: Rect, scale: f32, alpha: f32) {
    let style = &region.label_style;
    let (at, anchor) = style.anchor(bounds, scale);
    let px = region.text_size * scale;
    let width = style.outline_width * scale;
    let outline = color(style.outline, alpha);
    let draw = |position, color| {
        crate::scene::styled_at(
            painter,
            position,
            anchor,
            &region.text,
            px,
            color,
            &region.text_style,
            scale,
            false,
        );
    };
    if width > 0. && outline.a() > 0 {
        for offset in [
            vec2(-width, 0.),
            vec2(width, 0.),
            vec2(0., -width),
            vec2(0., width),
        ] {
            draw(at + offset, outline);
        }
    }
    draw(at, color(style.color, alpha));
}

fn color([r, g, b, a]: [u8; 4], alpha: f32) -> Color32 {
    Color32::from_rgb(r, g, b).gamma_multiply((f32::from(a) / 255.) * alpha)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::Layer;

    #[test]
    fn old_projects_use_the_exact_legacy_anchor_and_colors() {
        let region = Region::new("Yangon".into(), Vec::new());
        let old = serde_json::to_value(Layer::Region(region)).unwrap();
        assert!(old.get("label_style").is_none());
        let Layer::Region(region) = serde_json::from_value(old).unwrap() else {
            panic!()
        };
        let style = region.label_style;
        let bounds = Rect::from_min_max(Pos2::new(40., 40.), Pos2::new(60., 70.));
        assert_eq!(
            style.anchor(bounds, 0.5),
            (Pos2::new(66., 55.), Align2::LEFT_CENTER)
        );
        for alpha in [0., 0.1, 0.5, 1.] {
            assert_eq!(
                color(style.color, alpha),
                Color32::WHITE.gamma_multiply(alpha)
            );
            assert_eq!(
                color(style.outline, alpha),
                Color32::BLACK.gamma_multiply(0.6 * alpha)
            );
        }
    }

    #[test]
    fn label_positions_anchor_the_opposite_text_edge_and_scale_the_gap() {
        let bounds = Rect::from_min_max(Pos2::new(40., 40.), Pos2::new(60., 70.));
        for (position, point, alignment) in [
            (Position::Left, Pos2::new(36., 55.), Align2::RIGHT_CENTER),
            (Position::Above, Pos2::new(50., 36.), Align2::CENTER_BOTTOM),
            (Position::Below, Pos2::new(50., 74.), Align2::CENTER_TOP),
            (Position::Center, Pos2::new(50., 55.), Align2::CENTER_CENTER),
        ] {
            let style = Style {
                position,
                gap: 8.,
                ..Default::default()
            };
            assert_eq!(style.anchor(bounds, 0.5), (point, alignment));
        }
    }
}
