//! Screen-space snapping for the editor's move gesture.
use egui::{Color32, Painter, Rect, Stroke, Vec2, pos2, vec2};

const DISTANCE: f32 = 6.;

pub(crate) struct Drag {
    source: Rect,
    targets: [Vec<f32>; 2],
    applied: Vec2,
    lines: [Option<f32>; 2],
}

fn axes(b: Rect) -> [[f32; 3]; 2] {
    [
        [b.left(), b.center().x, b.right()],
        [b.top(), b.center().y, b.bottom()],
    ]
}

impl Drag {
    pub fn new(source: Rect, frame: Rect, neighbours: impl IntoIterator<Item = Rect>) -> Self {
        let mut targets = axes(frame).map(Vec::from);
        for rect in neighbours {
            for (axis, coordinates) in axes(rect).into_iter().enumerate() {
                targets[axis].extend(coordinates);
            }
        }
        Self {
            source,
            targets,
            applied: Vec2::ZERO,
            lines: [None; 2],
        }
    }

    pub fn delta(&mut self, raw: Vec2) -> Vec2 {
        // Measure from the unsnapped start. Feeding back the snapped origin
        // would hold the pointer on a guide when it moves away slowly.
        let projected = axes(self.source.translate(raw));
        let nearest = |axis: usize| {
            self.targets[axis]
                .iter()
                .flat_map(|&target| projected[axis].map(move |source| (target - source, target)))
                .filter(|(distance, _)| distance.abs() <= DISTANCE)
                .min_by(|(a, _), (b, _)| a.abs().total_cmp(&b.abs()))
        };
        let [x, y] = [nearest(0), nearest(1)];
        self.lines = [x.map(|(_, line)| line), y.map(|(_, line)| line)];
        let target = raw + vec2(x.map_or(0., |(d, _)| d), y.map_or(0., |(d, _)| d));
        let delta = target - self.applied;
        self.applied = target;
        delta
    }

    pub fn paint(&self, painter: &Painter, frame: Rect) {
        let p = painter.with_clip_rect(frame);
        let stroke = Stroke::new(1.0, Color32::from_rgb(105, 223, 252));
        if let Some(x) = self.lines[0] {
            p.line_segment([pos2(x, frame.top()), pos2(x, frame.bottom())], stroke);
        }
        if let Some(y) = self.lines[1] {
            p.line_segment([pos2(frame.left(), y), pos2(frame.right(), y)], stroke);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapping_does_not_stick_after_the_pointer_passes_the_threshold() {
        let frame = Rect::from_min_max(pos2(0., 0.), pos2(800., 600.));
        let source = Rect::from_min_max(pos2(270., 200.), pos2(330., 250.));
        let neighbour = Rect::from_min_max(pos2(420., 235.), pos2(490., 290.));
        let mut drag = Drag::new(source, frame, [neighbour]);
        assert_eq!(drag.delta(vec2(97., 31.)), vec2(100., 35.));
        assert_eq!(drag.lines, [Some(400.), Some(235.)]);
        assert_eq!(drag.delta(vec2(103., 34.)), Vec2::ZERO);
        assert_eq!(drag.delta(vec2(110., 35.)), vec2(10., 0.));
        assert_eq!(drag.lines, [None, Some(235.)]);
    }
}
