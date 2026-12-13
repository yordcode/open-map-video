use super::{ExitFx, Painter, Pos2, Stroke, Vec2, rgba, rnd, whiten};

pub(super) fn disperses(effect: ExitFx, progress: f32) -> bool {
    matches!(effect, ExitFx::BreakApart | ExitFx::ParticleScatter)
        && progress > 0.0
        && progress < 1.0
}

pub(super) fn base_opacity(progress: f32) -> f32 {
    (1.0 - 2.5 * progress).max(0.0)
}

pub(super) struct Frame {
    pub effect: ExitFx,
    pub centre: Pos2,
    pub progress: f32,
    pub visibility: f32,
    pub scale: f32,
    pub width: f32,
    pub colour: [u8; 4],
    pub opacity: f32,
}

/// Sample the authored paths without bridging gaps in a clipped outline.
pub(super) fn paint(painter: &Painter, outlines: &[Vec<Vec<Pos2>>], frame: Frame) {
    let paths = outlines
        .iter()
        .flatten()
        .map(|path| {
            let length = path
                .windows(2)
                .map(|edge| edge[0].distance(edge[1]))
                .sum::<f32>();
            (path, length * frame.visibility)
        })
        .collect::<Vec<_>>();
    let total = paths.iter().map(|(_, length)| length).sum::<f32>();
    if total <= 0.0 || frame.colour[3] == 0 || frame.width <= 0.0 {
        return;
    }
    let scatter = frame.effect == ExitFx::ParticleScatter;
    let spacing = if scatter { 7.0 } else { 22.0 } * frame.scale;
    let count = (total / spacing).ceil().clamp(1.0, 240.0) as u32;
    let step = total / count as f32;
    let mut offset = 0.0;
    let mut index = 0;
    let mut sample = step * 0.5;
    for (path, visible) in paths {
        let end = offset + visible;
        let mut cursor = offset;
        for edge in path.windows(2) {
            let delta = edge[1] - edge[0];
            let length = delta.length();
            if length <= 0.0 {
                continue;
            }
            let next = (cursor + length).min(end);
            let tangent = delta / length;
            while sample < next && index < count {
                let from = edge[0] + tangent * (sample - cursor);
                let half = (step * 0.42).min(sample - cursor).min(next - sample);
                paint_piece(painter, &frame, index, from, tangent * half);
                index += 1;
                sample = step * (index as f32 + 0.5);
            }
            if next >= end {
                break;
            }
            cursor = next;
        }
        offset = end;
    }
}

fn paint_piece(painter: &Painter, frame: &Frame, index: u32, from: Pos2, half: Vec2) {
    let age = ((frame.progress - 0.24 * rnd(index, 1)) / 0.76).clamp(0.0, 1.0);
    let fade = 1.0 - frame.progress;
    let opacity = frame.opacity * (age * 8.0).min(1.0) * fade;
    if opacity <= 0.0 {
        return;
    }
    let offset = from - frame.centre;
    let angle = offset.angle() + (rnd(index, 2) - 0.5) * 1.1;
    let direction = Vec2::angled(angle);
    let speed = 45.0 + 105.0 * rnd(index, 3);
    let s = frame.scale;
    let position = from + direction * (age * speed * s);
    if frame.effect == ExitFx::ParticleScatter {
        let position = position - Vec2::Y * (age * age * 95.0 * s);
        let tail = direction * ((4.0 + 13.0 * rnd(index, 4)) * s);
        let brightness = (1.0 - age) * (0.45 + 0.55 * rnd(index, 5));
        let colour = rgba(whiten(frame.colour, brightness), opacity);
        let radius = frame.width.clamp(1.0 * s, 4.5 * s) * (0.55 + 0.45 * (1.0 - age));
        painter.line_segment(
            [position - tail, position],
            Stroke::new(radius, colour.gamma_multiply(0.65)),
        );
        painter.circle_filled(position, radius * 0.65, colour);
    } else {
        let spin = (rnd(index, 4) - 0.5) * age * 5.0;
        let half = Vec2::angled(half.angle() + spin) * (half.length() * (1.0 - 0.65 * age));
        let colour = rgba(frame.colour, opacity * fade.powf(0.4));
        painter.line_segment(
            [position - half, position + half],
            Stroke::new(frame.width, colour),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Context, RawInput, Rect, Shape, pos2};

    #[test]
    fn dispersal_does_not_bridge_gaps_and_repeats_when_scrubbed() {
        let outlines = vec![vec![
            vec![pos2(250.0, 200.0), pos2(250.0, 400.0)],
            vec![pos2(750.0, 200.0), pos2(750.0, 400.0)],
        ]];
        let render = |effect, progress| {
            let rect = Rect::from_min_max(Pos2::ZERO, pos2(1000.0, 800.0));
            let mut output = Context::default().run_ui(
                RawInput {
                    screen_rect: Some(rect),
                    ..Default::default()
                },
                |ui| {
                    paint(
                        ui.painter(),
                        &outlines,
                        Frame {
                            effect,
                            progress,
                            centre: pos2(500.0, 300.0),
                            visibility: 1.0,
                            scale: 1.0,
                            width: 3.0,
                            colour: [128, 190, 255, 255],
                            opacity: 1.0,
                        },
                    );
                },
            );
            output.textures_delta.clear();
            output
                .shapes
                .into_iter()
                .map(|shape| shape.shape)
                .filter(|shape| matches!(shape, Shape::LineSegment { .. } | Shape::Circle(_)))
                .collect::<Vec<_>>()
        };
        for style in [ExitFx::BreakApart, ExitFx::ParticleScatter] {
            let shapes = render(style, 0.55);
            assert!(!shapes.is_empty());
            assert!(
                shapes
                    .iter()
                    .any(|shape| shape.visual_bounding_rect().min.x < 240.0)
            );
            assert!(
                shapes
                    .iter()
                    .any(|shape| shape.visual_bounding_rect().max.x > 760.0)
            );
            assert!(shapes.iter().all(|shape| {
                let bounds = shape.visual_bounding_rect();
                bounds.right() < 300.0 || bounds.left() > 700.0
            }));
            assert_eq!(shapes, render(style, 0.55));
            assert_ne!(shapes, render(style, 0.75));
            assert_eq!(
                shapes.iter().any(|shape| matches!(shape, Shape::Circle(_))),
                style == ExitFx::ParticleScatter
            );
        }
    }
}
