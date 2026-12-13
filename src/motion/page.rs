//! A cylindrical page curl with a stationary shaded face and an ordered reverse side.
use super::{
    sections::{Facet, Piece},
    *,
};
use crate::surface_clip::ClipSet;
use egui::{Color32, epaint::WHITE_UV};
use std::f32::consts::{FRAC_PI_2, PI};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Origin {
    #[default]
    Right,
    Left,
    Top,
    Bottom,
    BottomRight,
    TopRight,
    BottomLeft,
    TopLeft,
}
impl Origin {
    pub(super) const ALL: [(Self, &'static str); 8] = [
        (Self::Right, "Right edge"),
        (Self::Left, "Left edge"),
        (Self::Top, "Top edge"),
        (Self::Bottom, "Bottom edge"),
        (Self::BottomRight, "Bottom-right corner"),
        (Self::TopRight, "Top-right corner"),
        (Self::BottomLeft, "Bottom-left corner"),
        (Self::TopLeft, "Top-left corner"),
    ];
    fn axis(self) -> Vec2 {
        match self {
            Self::Right => -Vec2::X,
            Self::Left => Vec2::X,
            Self::Top => Vec2::Y,
            Self::Bottom => -Vec2::Y,
            Self::BottomRight => egui::vec2(-1., -1.),
            Self::TopRight => egui::vec2(-1., 1.),
            Self::BottomLeft => egui::vec2(1., -1.),
            Self::TopLeft => egui::vec2(1., 1.),
        }
        .normalized()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Back {
    Cyan,
    Blue,
    Purple,
    Green,
    Orange,
    #[default]
    White,
    Gold,
}
impl Back {
    pub(super) const ALL: [(Self, &'static str); 7] = [
        (Self::Cyan, "Cyan"),
        (Self::Blue, "Blue"),
        (Self::Purple, "Purple"),
        (Self::Green, "Green"),
        (Self::Orange, "Orange"),
        (Self::White, "White"),
        (Self::Gold, "Gold"),
    ];
    fn rgb(self) -> [u8; 3] {
        match self {
            Self::Cyan => [119, 211, 255],
            Self::Blue => [84, 130, 255],
            Self::Purple => [175, 114, 242],
            Self::Green => [120, 216, 151],
            Self::Orange => [246, 153, 74],
            Self::White => [249, 250, 255],
            Self::Gold => [243, 198, 90],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub origin: Origin,
    pub curve: f32,
    pub angle: i16,
    pub shading: f32,
    pub back: Back,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            origin: Origin::Right,
            curve: 0.14,
            angle: 0,
            shading: 1.,
            back: Back::White,
        }
    }
}
impl Settings {
    pub(super) fn normalize(&mut self) {
        self.curve = bounded(self.curve, 0.03, 0.45, 0.14);
        self.angle = self.angle.clamp(-75, 75);
        self.shading = bounded(self.shading, 0., 2., 1.);
    }

    pub(super) fn planes(self, bounds: Rect, phase: f32) -> [Vec<Piece>; 2] {
        let axis =
            egui::emath::Rot2::from_angle(f32::from(self.angle).to_radians()) * self.origin.axis();
        let across = axis.rot90();
        let span = bounds.size().dot(axis.abs());
        let width = bounds.size().dot(across.abs());
        let start = bounds.center() - axis * (span * 0.5);
        let hinge = span * (1. - phase);
        let radius = (span * self.curve / PI).max(0.02);
        let shade = self.shading * (1. - phase).sqrt();
        let side = |u: f32, kind| {
            let d = hinge - u;
            let (along, depth, light) = if kind == 0 {
                let distance = -d / (radius * 1.8);
                (
                    u,
                    0.,
                    1. - 0.48 * shade * (1. - distance).clamp(0., 1.).powi(2),
                )
            } else {
                let turn = (d / radius).clamp(0., PI);
                let x = hinge - turn.sin() * radius + (d - PI * radius).max(0.);
                let z = radius * (1. - turn.cos());
                let light = 1. - shade * (0.11 + 0.22 * turn.sin());
                (x, z, light)
            };
            let from = [
                start + axis * u - across * width * 0.5,
                start + axis * u + across * width * 0.5,
            ];
            let c = start + axis * (along + 0.14 * depth) + across * depth * 0.12;
            let w = width / (1. + depth / span * 0.30) * 0.5;
            let to = [c - across * w, c + across * w];
            (from, to, light.clamp(0.12, 1.))
        };
        let mut pieces = [Vec::new(), Vec::new()];
        let mut add = |a, b, kind| {
            if b - a < 0.001 {
                return;
            }
            let (p, q, l) = side(a, kind);
            let (r, s, m) = side(b, kind);
            let plane = &mut pieces[usize::from(kind == 2)];
            for (source, target, light) in [
                ([p[0], p[1], r[0]], [q[0], q[1], s[0]], [l, l, m]),
                ([p[1], r[1], r[0]], [q[1], s[1], s[0]], [l, m, m]),
            ] {
                let a = target[1] - target[0];
                let b = target[2] - target[0];
                if (a.x * b.y - a.y * b.x).abs() > 1e-6 {
                    plane.push(Piece::Facet(Facet {
                        source,
                        target,
                        light,
                    }));
                }
            }
        };
        let lip = (hinge + radius * 1.8).min(span);
        for index in 0..4 {
            let point = |i| egui::lerp(hinge..=lip, i as f32 / 4.);
            add(point(index), point(index + 1), 0);
        }
        add(lip, span, 0);
        let mid = (hinge - radius * FRAC_PI_2).max(0.);
        let end = (hinge - radius * PI).max(0.);
        for (kind, lo, hi) in [(1, mid, hinge), (2, end, mid)] {
            for index in 0..12 {
                let point = |i| egui::lerp(lo..=hi, i as f32 / 12.);
                add(point(index), point(index + 1), kind);
            }
        }
        add(0., end, 2);
        pieces
    }

    pub(super) fn paint(
        self,
        p: &Painter,
        from: ShapeIdx,
        bounds: Rect,
        phase: f32,
        photos: &[photo::Textures],
        hit: &mut Hit,
    ) -> bool {
        let pieces = self.planes(bounds, phase);
        let Some(clips) = pieces
            .each_ref()
            .map(|side| ClipSet::new(side.iter().map(Piece::polygon).collect()))
            .into_iter()
            .collect::<Option<Vec<_>>>()
        else {
            return false;
        };
        let outer = p.clip_rect();
        let rgb = self.back.rgb();
        if !crate::surface_clip::project_stack(p, from, outer, |mesh, mut limit, output| {
            let matte = photos.iter().find(|m| m.source == mesh.texture_id);
            for (side, clip) in clips.iter().enumerate() {
                let back = side == 1;
                let mut projected = clip.clip_map(mesh, limit, |band, v| {
                    let (pos, light) = pieces[side][band].project(v.pos);
                    v.pos = pos;
                    let [r, g, b, a] = v.color.to_array();
                    let rgb = if back {
                        rgb.map(|x| (f32::from(x) * f32::from(a) / 255.) as u8)
                    } else {
                        [r, g, b]
                    };
                    let [r, g, b] = rgb.map(|x| (f32::from(x) * light).round() as u8);
                    v.color = Color32::from_rgba_premultiplied(r, g, b, a);
                    if back && matte.is_some_and(|m| m.alpha.is_none()) {
                        v.uv = WHITE_UV;
                    }
                })?;
                if back && let Some(m) = matte {
                    projected.texture_id = m.alpha.unwrap_or_default();
                }
                limit -= projected.vertices.len();
                output[side].push(projected);
            }
            Some(())
        }) {
            return false;
        }
        sections::update_hit(pieces.into_iter().flatten().collect(), outer, hit);
        true
    }
}
