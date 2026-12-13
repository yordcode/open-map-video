//! A luminous helix with artwork clipped at the advancing head.
use super::{snap::noise, *};
use crate::surface_clip::ClipSet;
use egui::{Color32, Shape, Stroke};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Direction {
    #[default]
    Auto,
    BottomToTop,
    LeftToRight,
}
impl Direction {
    pub(super) const ALL: [(Self, &'static str); 3] = [
        (Self::Auto, "Automatic, from the object's shape"),
        (Self::BottomToTop, "Bottom to top"),
        (Self::LeftToRight, "Left to right"),
    ];

    fn axis(self, bounds: Rect) -> Vec2 {
        match self {
            Self::Auto if bounds.height() > bounds.width() => -Vec2::Y,
            Self::Auto | Self::LeftToRight => Vec2::X,
            Self::BottomToTop => -Vec2::Y,
        }
    }
}

pub(super) fn paint(
    direction: Direction,
    phase: f32,
    bounds: Rect,
    p: &Painter,
    from: ShapeIdx,
    hit: &mut Hit,
    paths: [&mut Vec<Shape>; 2],
) -> bool {
    let axis = direction.axis(bounds);
    let transverse = axis.rot90();
    let span = bounds.size().dot(axis.abs());
    let half = bounds.size().dot(transverse.abs()) * 0.5;
    let origin = bounds.center() - axis * (span * 0.5);
    let head = origin + axis * (phase * span);
    let range = Rect::from_points(&[origin - transverse * half, head + transverse * half]);
    let Some(clip) = ClipSet::new(if range.is_positive() {
        vec![vec![
            range.min,
            range.right_top(),
            range.max,
            range.left_bottom(),
        ]]
    } else {
        Vec::new()
    }) else {
        return false;
    };
    if !clip.apply(p, from) {
        return false;
    }
    hit.bounds = hit
        .bounds
        .map(|b| b.intersect(range))
        .filter(Rect::is_positive);
    hit.anchor = hit.anchor.filter(|&a| range.contains(a));

    let unit = half.min(span) * 0.10;
    let sample = |x: f32| {
        let angle = std::f32::consts::TAU * (2.35 * x + 0.10);
        let point = origin + axis * (span * x) + transverse * (half * 1.20 * angle.sin());
        (point, angle.cos())
    };
    let pulse = (phase * 11.).min(1.) * ((1. - phase) * 8.).min(1.);
    let tail = (phase - 0.46).max(-0.04);
    for i in 0..64 {
        let u = i as f32 / 64.;
        let next = (i + 1) as f32 / 64.;
        let (a, _) = sample(egui::lerp(tail..=phase, u));
        let (b, depth) = sample(egui::lerp(tail..=phase, next));
        let opacity = pulse * next.powf(0.55);
        let paths = &mut *paths[usize::from(depth >= 0.)];
        for (width, colour) in [
            (2.0, Color32::from_rgba_unmultiplied(98, 105, 255, 44)),
            (0.85, Color32::from_rgba_unmultiplied(119, 220, 255, 170)),
            (0.24, Color32::from_rgb(245, 255, 255)),
        ] {
            paths.push(Shape::line_segment(
                [a, b],
                Stroke::new((unit * width).max(0.40), colour.gamma_multiply(opacity)),
            ));
        }
    }
    for i in 0..20 {
        let u = (i as f32 + 0.25) / 20.;
        let (point, depth) = sample(egui::lerp(tail..=phase, u));
        let drift = Vec2::angled(noise(i, 31) * std::f32::consts::TAU)
            * (unit * noise(i, 32) * 2.4 * (1. - u));
        let radius = (unit * (0.22 + 0.45 * noise(i, 34))).max(0.55);
        let position = point + drift;
        let colour = Color32::from_rgb(255, 234, 184).gamma_multiply(pulse * u.sqrt());
        let paths = &mut *paths[usize::from(depth >= 0.)];
        paths.push(Shape::circle_filled(
            position,
            radius * 1.65,
            colour.gamma_multiply(0.26),
        ));
        for axis in [Vec2::X, Vec2::Y] {
            paths.push(Shape::line_segment(
                [position - axis * radius, position + axis * radius],
                Stroke::new(0.6, colour),
            ));
        }
    }
    true
}
