//! Callout library: every style past the six basic labels (lower thirds, gold-framed photos, glass, description
//! cards, photo callouts, diagonal leaders, real estate, social bars, place captions), drawn the same in the
//! editor and in export. A style is laid out in units `u` (px at 1080p for a 30 px title) around the box
//! centre. A first, invisible pass measures the box, so the leader line and the reveal can be placed first.
use crate::geo::View;
use crate::project::{CalloutAnim, CalloutGroup, CalloutStyle as S, Dot, Layer, Leader, TextStyle};
use crate::region::rnd;
use crate::scene::{FADE, draw_styled, out_back, rgba, styled};
use eframe::egui::{
    Align2, Color32, FontId, Galley, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, TextureId,
    Vec2,
    epaint::{Mesh, RectShape, TextShape, Vertex},
    pos2, vec2,
};
use std::f32::consts::{FRAC_PI_2, PI, TAU};
use std::sync::Arc;

/// Callout entrance, seconds.
pub const IN: f32 = 0.7;
pub const SIGN_WIDTH: f32 = 320.;
pub const SIGN_WIDTH_RANGE: [f32; 2] = [140., 1000.];
const INF: f32 = f32::INFINITY;
const IMAGE: &str = "\u{E2CA}";
const PIN: &str = "\u{E316}";
const PLACEHOLDER: [u8; 4] = [44, 48, 58, 255];

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) enum PointerSide {
    #[default]
    Auto,
    Top,
    Right,
    Bottom,
    Left,
}

impl PointerSide {
    pub(crate) fn is_auto(&self) -> bool {
        *self == Self::Auto
    }

    fn normal(self) -> Vec2 {
        match self {
            Self::Auto => Vec2::ZERO,
            Self::Top => vec2(0., -1.),
            Self::Right => vec2(1., 0.),
            Self::Bottom => vec2(0., 1.),
            Self::Left => vec2(-1., 0.),
        }
    }

    pub(crate) fn port(self, bounds: Rect) -> Option<(Pos2, Vec2)> {
        if self.is_auto() {
            return None;
        }
        let normal = self.normal();
        Some((bounds.center() + normal * bounds.size() * 0.5, normal))
    }

    pub(crate) fn offset_at_distance(self, current: [f32; 2], distance: f32) -> [f32; 2] {
        let mut direction = Vec2::from(current).normalized();
        if direction == Vec2::ZERO {
            direction = if self.is_auto() {
                vec2(0., -1.)
            } else {
                -self.normal()
            };
        }
        (direction * distance).into()
    }

    pub(crate) fn path(self, anchor: Pos2, bounds: Rect, leader: Leader) -> Option<Vec<Pos2>> {
        let (port, normal) = self.port(bounds)?;
        let tangent = vec2(normal.y.abs(), normal.x.abs());
        let delta = anchor - port;
        if delta.dot(normal) < 0. && !bounds.contains(anchor) {
            // A port on the far side needs a route outside the panel.
            let clearance = (bounds.width().min(bounds.height()) * 0.15).clamp(4., 24.);
            let outside = port + normal * clearance;
            let sign = delta.dot(tangent).signum();
            let side = (bounds.size().dot(tangent) * 0.5 + clearance) * sign;
            let rail = port + tangent * side;
            return Some(vec![
                anchor,
                anchor + tangent * (rail - anchor).dot(tangent),
                outside + tangent * side,
                outside,
                port,
            ]);
        }
        match leader {
            Leader::Elbow => Some(vec![anchor, port + normal * delta.dot(normal), port]),
            Leader::Diagonal => {
                let forward = delta.dot(normal);
                let across = delta.dot(tangent).abs();
                let bend = if forward > across {
                    forward - across
                } else {
                    forward + across
                };
                Some(vec![anchor, port + normal * bend, port])
            }
            Leader::Straight | Leader::None => Some(vec![anchor, port]),
        }
    }
}

/// Photo texture and its size in px.
pub type Photo = Option<(TextureId, Vec2)>;

struct Txt {
    g: Arc<Galley>,
    fb: bool,
    px: f32,
}

impl Txt {
    fn size(&self) -> Vec2 {
        self.g.size()
    }
}

struct Cx<'a> {
    /// clipped by the reveal; invisible while measuring
    p: Painter,
    /// unclipped, for effects around the place; invisible while measuring
    free: Painter,
    st: S,
    c: Pos2,
    anchor: Pos2,
    u: f32,
    s: f32,
    a: f32,
    /// entrance 0..1
    e: f32,
    /// loop clock, seconds times the speed
    lt: f32,
    fx: bool,
    title: &'a str,
    text: &'a str,
    chip: &'a str,
    icon: &'a str,
    fill: [u8; 4],
    tc: [u8; 4],
    acc: [u8; 4],
    acc2: [u8; 4],
    ts: &'a TextStyle,
    photo: Photo,
    sign_width: f32,
    border: f32,
}

/// Points round a circle (clockwise on screen, which egui fills best).
fn ring(c: Pos2, r: f32, n: usize, rot: f32) -> Vec<Pos2> {
    (0..n)
        .map(|i| c + ang(rot + TAU * i as f32 / n as f32) * r)
        .collect()
}

fn ang(a: f32) -> Vec2 {
    vec2(a.cos(), a.sin())
}

/// UV crop that fills `frame` with an image of `img` px without stretching it.
pub(crate) fn cover(frame: Vec2, img: Vec2) -> Rect {
    let (rf, ri) = (frame.x / frame.y.max(1e-3), img.x / img.y.max(1e-3));
    if ri > rf {
        let w = rf / ri;
        Rect::from_min_max(pos2((1.0 - w) / 2.0, 0.0), pos2((1.0 + w) / 2.0, 1.0))
    } else {
        let h = ri / rf;
        Rect::from_min_max(pos2(0.0, (1.0 - h) / 2.0), pos2(1.0, (1.0 + h) / 2.0))
    }
}

/// Point `f` (wraps) of the way round a rectangle, clockwise from the top-left corner.
fn perim(r: Rect, f: f32) -> Pos2 {
    let (w, h) = (r.width(), r.height());
    let d = f.rem_euclid(1.0) * 2.0 * (w + h);
    if d < w {
        pos2(r.left() + d, r.top())
    } else if d < w + h {
        pos2(r.right(), r.top() + d - w)
    } else if d < 2.0 * w + h {
        pos2(r.right() - (d - w - h), r.bottom())
    } else {
        pos2(r.left(), r.bottom() - (d - 2.0 * w - h))
    }
}

fn chips(s: &str) -> Vec<&str> {
    s.split('|')
        .map(str::trim)
        .filter(|c| !c.is_empty())
        .collect()
}

impl Cx<'_> {
    fn col(&self, c: [u8; 4]) -> Color32 {
        rgba(c, self.a)
    }

    fn white(&self, k: f32) -> Color32 {
        Color32::WHITE.gamma_multiply(self.a * k)
    }

    fn st(&self, w: f32, c: Color32) -> Stroke {
        Stroke::new(w * self.u, c)
    }

    /// Text at `px` units; `weight` 0 keeps the text style's own.
    fn txt(&self, s: &str, px: f32, color: Color32, weight: u16, wrap: f32) -> Txt {
        let st = if weight == 0 {
            self.ts.clone()
        } else {
            TextStyle {
                weight: weight.max(self.ts.weight.min(900)),
                ..self.ts.clone()
            }
        };
        let px = px * self.u;
        let (g, fb) = styled(&self.p, s, px, color, wrap * self.u, &st, "", self.s);
        Txt { g, fb, px }
    }

    fn put(&self, t: &Txt, at: Pos2) {
        draw_styled(&self.p, at, t.g.clone(), t.fb, t.px, None);
    }

    /// Lays out and draws text anchored at `pos`; returns where it went.
    fn text_at(
        &self,
        pos: Pos2,
        al: Align2,
        s: &str,
        px: f32,
        color: Color32,
        weight: u16,
    ) -> Rect {
        let t = self.txt(s, px, color, weight, INF);
        let r = al.anchor_size(pos, t.size());
        if !s.is_empty() {
            self.put(&t, r.min);
        }
        r
    }

    fn glyph(&self, p: &Painter, pos: Pos2, g: &str, px: f32, color: Color32) -> Rect {
        if g.is_empty() {
            Rect::from_center_size(pos, Vec2::ZERO)
        } else {
            p.text(
                pos,
                Align2::CENTER_CENTER,
                g,
                FontId::proportional(px * self.u),
                color,
            )
        }
    }

    /// Text on a filled (or outlined) box with its top-left at `at`; returns the box.
    #[allow(clippy::too_many_arguments)]
    fn tag(
        &self,
        at: Pos2,
        s: &str,
        px: f32,
        fill: Color32,
        tc: Color32,
        pad: Vec2,
        outline: bool,
    ) -> Rect {
        if s.is_empty() {
            return Rect::from_min_size(at, Vec2::ZERO);
        }
        let t = self.txt(s, px, tc, 800, INF);
        let r = Rect::from_min_size(at, t.size() + pad * 2.0 * self.u);
        if outline {
            self.p
                .rect_stroke(r, 2.0 * self.u, self.st(1.5, fill), StrokeKind::Inside);
        } else {
            self.p.rect_filled(r, 2.0 * self.u, fill);
        }
        self.put(&t, r.min + pad * self.u);
        r
    }

    fn tag_size(&self, s: &str, px: f32, pad: Vec2) -> Vec2 {
        if s.is_empty() {
            Vec2::ZERO
        } else {
            self.txt(s, px, Color32::WHITE, 800, INF).size() + pad * 2.0 * self.u
        }
    }

    /// The photo, cropped to fill `r`, or a placeholder.
    fn photo(&self, r: Rect, rad: f32) {
        match self.photo {
            Some((id, size)) => {
                self.p.add(
                    RectShape::filled(r, rad * self.u, self.white(1.0))
                        .with_texture(id, cover(r.size(), size)),
                );
            }
            None => {
                self.p.rect_filled(r, rad * self.u, self.col(PLACEHOLDER));
                self.glyph(
                    &self.p,
                    r.center(),
                    IMAGE,
                    r.width().min(r.height()) / self.u * 0.45,
                    self.white(0.5),
                );
            }
        }
    }

    /// The photo inside a convex outline (circle, hexagon).
    fn photo_poly(&self, pts: &[Pos2]) {
        let bb = Rect::from_points(pts);
        let c = bb.center();
        match self.photo {
            Some((id, size)) => {
                let uv = cover(bb.size(), size);
                let to_uv = |q: Pos2| {
                    let f = (q - bb.min) / bb.size();
                    pos2(uv.min.x + f.x * uv.width(), uv.min.y + f.y * uv.height())
                };
                let mut m = Mesh::with_texture(id);
                let color = self.white(1.0);
                m.vertices.push(Vertex {
                    pos: c,
                    uv: to_uv(c),
                    color,
                });
                m.vertices.extend(pts.iter().map(|q| Vertex {
                    pos: *q,
                    uv: to_uv(*q),
                    color,
                }));
                let n = pts.len() as u32;
                for i in 0..n {
                    m.add_triangle(0, 1 + i, 1 + (i + 1) % n);
                }
                self.p.add(Shape::mesh(m));
            }
            None => {
                self.p.add(Shape::convex_polygon(
                    pts.to_vec(),
                    self.col(PLACEHOLDER),
                    Stroke::NONE,
                ));
                self.glyph(
                    &self.p,
                    c,
                    IMAGE,
                    bb.height() / self.u * 0.38,
                    self.white(0.5),
                );
            }
        }
    }

    fn outline(&self, pts: &[Pos2], w: f32, c: Color32) {
        self.p.add(Shape::closed_line(pts.to_vec(), self.st(w, c)));
    }

    /// Vertical gradient.
    fn grad(&self, r: Rect, top: Color32, bottom: Color32) {
        let mut m = Mesh::default();
        for (q, c) in [
            (r.left_top(), top),
            (r.right_top(), top),
            (r.right_bottom(), bottom),
            (r.left_bottom(), bottom),
        ] {
            m.colored_vertex(q, c);
        }
        m.add_triangle(0, 1, 2);
        m.add_triangle(0, 2, 3);
        self.p.add(Shape::mesh(m));
    }

    fn glow(&self, r: Rect, rad: f32, c: [u8; 4], k: f32) {
        for i in 1..=4 {
            let i = i as f32;
            self.p.rect_stroke(
                r.expand(i * 2.0 * self.u),
                (rad + i * 2.0) * self.u,
                self.st(2.0, rgba(c, self.a * k * 0.3 / i)),
                StrokeKind::Middle,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn arc(&self, p: &Painter, c: Pos2, r: f32, a0: f32, a1: f32, w: f32, col: Color32) {
        let n = ((a1 - a0).abs() * 12.0).ceil().max(2.0) as usize;
        let pts: Vec<Pos2> = (0..=n)
            .map(|i| c + ang(a0 + (a1 - a0) * i as f32 / n as f32) * r)
            .collect();
        p.add(Shape::line(pts, Stroke::new(w * self.u, col)));
    }

    /// Breathing 0.2..1 while looping, 1 otherwise.
    fn pulse(&self, rate: f32) -> f32 {
        if self.fx {
            0.6 + 0.4 * (self.lt * rate).sin()
        } else {
            1.0
        }
    }

    /// Four-point twinkle.
    fn sparkle(&self, p: &Painter, at: Pos2, r: f32, c: [u8; 4], phase: f32) {
        let k = if self.fx {
            0.55 + 0.45 * (self.lt * 4.0 + phase).sin()
        } else {
            1.0
        };
        let (r, w) = (r * self.u * k, r * self.u * k * 0.16);
        for (d, n) in [
            (vec2(1.0, 0.0), vec2(0.0, 1.0)),
            (vec2(0.0, 1.0), vec2(-1.0, 0.0)),
        ] {
            p.add(Shape::convex_polygon(
                vec![at - d * r, at - n * w, at + d * r, at + n * w],
                rgba(c, self.a * k),
                Stroke::NONE,
            ));
        }
    }

    /// Glowing point with a twinkle, the light at the foot of a gold leader.
    fn flare(&self, at: Pos2, c: [u8; 4]) {
        for i in (1..=5).rev() {
            self.free.circle_filled(
                at,
                i as f32 * 3.0 * self.u * self.pulse(3.0),
                rgba(c, self.a * 0.12),
            );
        }
        self.sparkle(&self.free, at, 16.0, c, 0.0);
        self.free.circle_filled(at, 2.5 * self.u, self.white(1.0));
    }

    /// Rings spreading out from `at`.
    fn ripple(&self, at: Pos2, max_r: f32, c: [u8; 4], n: u32) {
        if !self.fx {
            return;
        }
        for i in 0..n {
            let k = (self.lt * 0.6 + i as f32 / n as f32).fract();
            self.free.circle_stroke(
                at,
                k * max_r * self.u,
                Stroke::new(
                    (2.0 * (1.0 - k) + 0.5) * self.u,
                    rgba(c, self.a * (1.0 - k)),
                ),
            );
        }
    }

    /// Two bright segments running round a frame.
    fn running(&self, r: Rect, c: [u8; 4]) {
        if !self.fx {
            return;
        }
        for j in 0..2 {
            let f0 = self.lt * 0.3 + j as f32 * 0.5;
            let pts: Vec<Pos2> = (0..=24)
                .map(|i| perim(r, f0 + 0.16 * i as f32 / 24.0))
                .collect();
            self.p.add(Shape::line(pts, self.st(3.0, rgba(c, self.a))));
        }
    }

    /// Dashed frame whose dashes march round it.
    fn marching(&self, r: Rect, c: [u8; 4]) {
        let per = 2.0 * (r.width() + r.height());
        let (dash, gap) = (8.0 * self.u, 6.0 * self.u);
        let off = if self.fx {
            (self.lt * 24.0 * self.u) % (dash + gap)
        } else {
            0.0
        };
        let mut d = off - (dash + gap);
        while d < per {
            let (a0, a1) = (d.max(0.0), (d + dash).min(per));
            if a1 > a0 {
                let pts: Vec<Pos2> = (0..=3)
                    .map(|i| perim(r, (a0 + (a1 - a0) * i as f32 / 3.0) / per))
                    .collect();
                self.p.add(Shape::line(pts, self.st(1.5, rgba(c, self.a))));
            }
            d += dash + gap;
        }
    }

    /// Light band sliding across `r`.
    fn sweep(&self, r: Rect, k: f32) {
        if !self.fx {
            return;
        }
        let f = (self.lt * 0.4).fract() * 1.8 - 0.4;
        let (x, w, sk) = (r.left() + f * r.width(), 0.16 * r.width(), r.height() * 0.5);
        let p = self.p.with_clip_rect(r.intersect(self.p.clip_rect()));
        p.add(Shape::convex_polygon(
            vec![
                pos2(x, r.top()),
                pos2(x + w, r.top()),
                pos2(x + w - sk, r.bottom()),
                pos2(x - sk, r.bottom()),
            ],
            self.white(k),
            Stroke::NONE,
        ));
    }

    /// Sparks drifting up out of `r`.
    fn rising(&self, r: Rect, c: [u8; 4], n: u32) {
        if !self.fx {
            return;
        }
        for i in 0..n {
            let k = (self.lt * 0.35 + rnd(i, 1)).fract();
            let q = pos2(
                r.left() + rnd(i, 2) * r.width(),
                r.bottom() - k * r.height() * 1.3,
            );
            self.free.circle_filled(
                q,
                (1.0 + rnd(i, 3) * 1.5) * self.u,
                rgba(c, self.a * (1.0 - k)),
            );
        }
    }

    fn radar(&self, at: Pos2, r: f32, c: [u8; 4]) {
        let r = r * self.u;
        self.free
            .circle_stroke(at, r, Stroke::new(self.u, rgba(c, self.a * 0.6)));
        self.free
            .circle_stroke(at, r * 0.55, Stroke::new(self.u, rgba(c, self.a * 0.35)));
        if self.fx {
            let a0 = self.lt * 3.0;
            for i in 0..14 {
                let a = a0 - i as f32 * 0.07;
                self.free.add(Shape::convex_polygon(
                    vec![at, at + ang(a - 0.07) * r, at + ang(a) * r],
                    rgba(c, self.a * 0.45 * (1.0 - i as f32 / 14.0)),
                    Stroke::NONE,
                ));
            }
        }
    }

    fn gem(&self, at: Pos2, r: f32, c: [u8; 4]) {
        let rot = if self.fx { self.lt * 2.0 } else { 0.0 };
        let pts = ring(at, r * self.u, 4, rot);
        self.free.add(Shape::convex_polygon(
            pts,
            self.col(c),
            Stroke::new(self.u, self.white(0.9)),
        ));
        for i in 0..4 {
            let d = ang(-rot * 0.7 + i as f32 * FRAC_PI_2 + PI / 4.0);
            self.free.line_segment(
                [at + d * r * 1.6 * self.u, at + d * r * 2.4 * self.u],
                Stroke::new(1.5 * self.u, self.col(c)),
            );
        }
    }

    fn squares(&self, at: Pos2, r: f32, c: [u8; 4]) {
        self.free.rect_filled(
            Rect::from_center_size(at, Vec2::splat(5.0 * self.u)),
            0.0,
            self.col(c),
        );
        for i in 0..3 {
            let k = if self.fx {
                (self.lt * 0.6 + i as f32 / 3.0).fract()
            } else {
                (i + 1) as f32 / 3.0
            };
            self.free.rect_stroke(
                Rect::from_center_size(at, Vec2::splat(2.0 * k * r * self.u)),
                0.0,
                Stroke::new(1.5 * self.u, rgba(c, self.a * (1.0 - k))),
                StrokeKind::Middle,
            );
        }
    }

    fn hex_lock(&self, at: Pos2, r: f32, c: [u8; 4]) {
        let rot = if self.fx { self.lt * 1.5 } else { 0.0 };
        self.free.add(Shape::closed_line(
            ring(at, r * self.u, 6, rot),
            Stroke::new(1.5 * self.u, self.col(c)),
        ));
        self.free.add(Shape::closed_line(
            ring(at, r * 0.55 * self.u, 6, -rot),
            Stroke::new(self.u, rgba(c, self.a * 0.6)),
        ));
        self.free.circle_filled(at, 2.5 * self.u, self.col(c));
    }

    /// L-shaped marks at the corners of `r`, `len` units long, pushed out by `out` units.
    fn brackets(&self, r: Rect, len: f32, out: f32, w: f32, c: Color32) {
        let (r, l) = (r.expand(out * self.u), len * self.u);
        for (q, dx, dy) in [
            (r.left_top(), 1.0, 1.0),
            (r.right_top(), -1.0, 1.0),
            (r.right_bottom(), -1.0, -1.0),
            (r.left_bottom(), 1.0, -1.0),
        ] {
            self.p.add(Shape::line(
                vec![q + vec2(0.0, dy * l), q, q + vec2(dx * l, 0.0)],
                self.st(w, c),
            ));
        }
    }
}

/// Polyline `k` (0..1) of the way along `pts`.
pub(crate) fn partial(pts: &[Pos2], k: f32) -> Vec<Pos2> {
    let total: f32 = pts.windows(2).map(|w| w[0].distance(w[1])).sum();
    let mut left = total * k.clamp(0.0, 1.0);
    let mut out = vec![pts[0]];
    for w in pts.windows(2) {
        let d = w[0].distance(w[1]);
        if left >= d {
            out.push(w[1]);
            left -= d;
        } else {
            out.push(w[0] + (w[1] - w[0]) * (left / d.max(1e-6)));
            break;
        }
    }
    out
}

/// Styles whose line runs on under the label, so the leader meets the box's bottom edge.
fn through(st: S) -> bool {
    matches!(
        st,
        S::DgUnderline | S::DgLineLabel | S::DgPlate | S::DgArrow | S::HairlineLabel
    )
}

pub(crate) fn leader_path(l: Leader, st: S, a: Pos2, b: Rect) -> Vec<Pos2> {
    let c = b.center();
    let right = a.x < c.x;
    let side_x = if right { b.left() } else { b.right() };
    match l {
        Leader::None => vec![],
        Leader::Straight => vec![a, b.clamp(a)],
        Leader::Elbow if a.x >= b.left() && a.x <= b.right() => vec![a, b.clamp(a)],
        Leader::Elbow => vec![a, pos2(a.x, c.y), pos2(side_x, c.y)],
        Leader::Diagonal => {
            let y = if through(st) { b.bottom() } else { c.y };
            let dy = y - a.y;
            let run = dy.abs().min((side_x - a.x).abs());
            let corner = pos2(
                a.x + if right { run } else { -run },
                a.y + dy.signum() * run,
            );
            vec![a, corner, pos2(side_x, y)]
        }
    }
}

fn paint_dot(p: &Painter, dot: Dot, at: Pos2, u: f32, c: [u8; 4], a: f32) {
    match dot {
        Dot::Circle => {
            p.circle(
                at,
                5.0 * u,
                rgba(c, a),
                Stroke::new(1.5 * u, Color32::WHITE.gamma_multiply(a)),
            );
        }
        Dot::Ring => {
            p.circle_stroke(at, 6.0 * u, Stroke::new(2.0 * u, rgba(c, a)));
            p.circle_filled(at, 2.5 * u, rgba(c, a));
        }
        Dot::Diamond => {
            p.add(Shape::convex_polygon(
                ring(at, 7.0 * u, 4, -FRAC_PI_2),
                rgba(c, a),
                Stroke::new(u, Color32::WHITE.gamma_multiply(0.5 * a)),
            ));
        }
        Dot::None => {}
    }
}

/// Paints a library callout; returns its box, for clicks. `None` for the basic styles, which the scene draws.
pub fn paint(
    painter: &Painter,
    view: &View,
    rect: Rect,
    t: f32,
    layer: &Layer,
    photo: Photo,
) -> Option<Rect> {
    paint_timed(painter, view, rect, t, layer, photo, None)
}

pub fn paint_timed(
    painter: &Painter,
    view: &View,
    rect: Rect,
    t: f32,
    layer: &Layer,
    photo: Photo,
    timing: Option<&crate::timing::ClipTiming>,
) -> Option<Rect> {
    let Layer::Callout {
        offset,
        title,
        text,
        style,
        anim,
        fill,
        text_color,
        accent,
        size,
        start,
        end,
        text_style,
        chip,
        icon,
        accent2,
        leader,
        dot,
        loop_fx,
        speed,
        scale,
        rotation,
        box_width,
        border,
        pointer_side,
        ..
    } = layer
    else {
        return None;
    };
    if t < *start || t > *end || style.group() == CalloutGroup::Basic {
        return None;
    }
    let anchor = crate::scene::callout_anchor(layer, view, rect)?;
    let first = painter.add(Shape::Noop);
    let s = rect.height() / 1080.0;
    let sample = timing.map(|timing| timing.sample(*start, *end, t, *speed));
    let signage = style.group() == CalloutGroup::Signage;
    let elapsed = if signage {
        (t - start) / speed.max(0.01)
    } else {
        t - start
    };
    let lt = sample.as_ref().map_or(elapsed, |sample| sample.elapsed);
    let e = sample
        .as_ref()
        .map_or_else(|| (lt / IN).clamp(0.0, 1.0), |sample| sample.intro);
    let eo = 1.0 - (1.0 - e).powi(3);
    // scale, opacity, share of the leader drawn, share of the way out, share revealed, drop (px at 1080p)
    let (k, a, line, slide, reveal, dy) = match anim {
        CalloutAnim::None => (1.0, 1.0, 1.0, 1.0, 1.0, 0.0),
        CalloutAnim::Fade => (1.0, e, 1.0, 1.0, 1.0, 0.0),
        CalloutAnim::Pop => (
            0.6 + 0.4 * out_back(e),
            (e * 3.0).min(1.0),
            1.0,
            1.0,
            1.0,
            0.0,
        ),
        CalloutAnim::Draw => (
            1.0,
            ((e - 0.5) * 2.0).clamp(0.0, 1.0),
            (e * 2.0).min(1.0),
            1.0,
            1.0,
            0.0,
        ),
        CalloutAnim::Slide => (1.0, e, 1.0, eo, 1.0, 0.0),
        CalloutAnim::Wipe | CalloutAnim::Open => (1.0, (e * 4.0).min(1.0), eo, 1.0, eo, 0.0),
        CalloutAnim::Drop => (1.0, (e * 3.0).min(1.0), 1.0, 1.0, 1.0, -bounce(e) * 140.0),
        CalloutAnim::Rise => (1.0, e, 1.0, 1.0, 1.0, (1.0 - eo) * 50.0),
    };
    let out = sample
        .as_ref()
        .map_or_else(|| ((end - t) / FADE).clamp(0.0, 1.0), |sample| sample.alpha);
    let a = a.min(out);
    let lu = s * size / 30.0;
    let c = anchor + vec2(offset[0], offset[1]) * s * slide + vec2(0.0, dy * s);
    let mut ghost = painter.clone();
    ghost.set_invisible();
    let mut cx = Cx {
        p: ghost.clone(),
        free: ghost,
        st: *style,
        c,
        anchor,
        u: lu * k,
        s,
        a,
        e,
        lt: if timing.is_some() { lt } else { lt * speed },
        fx: *loop_fx,
        title,
        text,
        chip,
        icon,
        fill: *fill,
        tc: *text_color,
        acc: *accent,
        acc2: *accent2,
        ts: text_style,
        photo,
        sign_width: box_width.unwrap_or(SIGN_WIDTH) * s * k,
        border: border * s * k,
    };
    let b = group(&cx);
    let pts = if *leader == Leader::None {
        Vec::new()
    } else {
        pointer_side
            .path(anchor, b, *leader)
            .unwrap_or_else(|| leader_path(*leader, *style, anchor, b))
    };
    if pts.len() >= 2 && line > 0.0 {
        let pts = partial(&pts, line);
        let col = rgba(*accent, out);
        if style.group() == CalloutGroup::GoldFrame {
            painter.add(Shape::line(
                pts.clone(),
                Stroke::new(5.0 * lu, rgba(*accent, out * 0.25)),
            ));
        }
        if *style == S::PlDashed {
            painter.extend(Shape::dashed_line(
                &pts,
                Stroke::new(1.5 * lu, col),
                6.0 * lu,
                4.0 * lu,
            ));
        } else {
            let width = if *style == S::HairlineLabel {
                cx.border
            } else {
                1.8 * lu
            };
            painter.add(Shape::line(pts, Stroke::new(width, col)));
        }
    }
    paint_dot(painter, *dot, anchor, lu, *accent, out);
    let pad = 60.0 * lu;
    let transformed = (*scale - 1.0).abs() > 0.00001 || rotation.abs() > 0.00001;
    let ys = if transformed {
        egui::emath::Rangef::EVERYTHING
    } else {
        painter.clip_rect().y_range()
    };
    let clip = match anim {
        CalloutAnim::Wipe => Rect::from_x_y_ranges(
            b.left() - pad..=b.left() - pad + (b.width() + 2.0 * pad) * reveal,
            ys,
        ),
        CalloutAnim::Open => Rect::from_x_y_ranges(
            b.center().x - (b.width() / 2.0 + pad) * reveal
                ..=b.center().x + (b.width() / 2.0 + pad) * reveal,
            ys,
        ),
        _ => painter.clip_rect(),
    };
    cx.p = if transformed && matches!(anim, CalloutAnim::Wipe | CalloutAnim::Open) {
        let mut local = painter.clone();
        local.set_clip_rect(clip);
        local
    } else {
        painter.with_clip_rect(painter.clip_rect().intersect(clip))
    };
    cx.free = painter.clone();
    group(&cx);
    Some(crate::scene::transform_box(
        painter, first, b, anchor, *scale, *rotation,
    ))
}

/// 1 → 0 with two small bounces at the end.
fn bounce(e: f32) -> f32 {
    let f = if e < 0.6 {
        1.0 - (e / 0.6).powi(2)
    } else if e < 0.85 {
        let x = (e - 0.725) / 0.125;
        0.12 * (1.0 - x * x)
    } else {
        let x = (e - 0.925) / 0.075;
        0.03 * (1.0 - x * x)
    };
    f.max(0.0)
}

fn group(cx: &Cx) -> Rect {
    match cx.st.group() {
        CalloutGroup::LowerThird => lower_third(cx),
        CalloutGroup::GoldFrame => gold(cx),
        CalloutGroup::Glass => glass(cx),
        CalloutGroup::Card => card(cx),
        CalloutGroup::Photo => photo_group(cx),
        CalloutGroup::Diagonal => diagonal(cx),
        CalloutGroup::RealEstate => estate(cx),
        CalloutGroup::Social => social(cx),
        CalloutGroup::Place => place(cx),
        CalloutGroup::Signage => sign(cx),
        CalloutGroup::Basic => Rect::from_center_size(cx.c, Vec2::ZERO),
    }
}

fn sign(cx: &Cx) -> Rect {
    let width = cx.sign_width.max(1.);
    let scale = cx.u;
    let pad = (width * 0.075).min(14. * scale);
    let logo_size = if cx.st == S::IntroLogo {
        (width * 0.27).min(68. * scale)
    } else {
        0.
    };
    let left = pad + if logo_size > 0. { logo_size + pad } else { 0. };
    let wrap = (width - left - pad).max(1.) / scale;
    let foreground = cx.col(cx.tc);
    let accent = cx.col(cx.acc);
    let detail = cx.col(cx.acc2);
    let fill = cx.col(cx.fill);
    let gap = 5. * scale;
    let rows: Vec<_> = [
        (cx.title, 28., foreground),
        (cx.text, 18., foreground),
        (cx.chip, 14., detail),
    ]
    .into_iter()
    .filter(|(text, _, _)| !text.trim().is_empty())
    .map(|(text, size, ink)| cx.txt(text, size, ink, 0, wrap))
    .collect();
    let text_height = rows.iter().map(|row| row.size().y).sum::<f32>()
        + rows.len().saturating_sub(1) as f32 * gap;
    let height = text_height.max(logo_size).max(26. * scale) + 2. * pad;
    let panel = Rect::from_center_size(cx.c, vec2(width, height));
    let border = Stroke::new(cx.border, accent);

    match cx.st {
        S::SaleSign => {
            cx.p.rect_filled(panel, 0., fill);
            if !cx.title.trim().is_empty()
                && let Some(title) = rows.first()
            {
                let header_height = title.size().y + pad + gap * 0.5;
                let header = Rect::from_min_size(panel.min, vec2(width, header_height));
                cx.p.rect_filled(header, 0., accent);
            }
            cx.p.rect_stroke(panel, 0., border, StrokeKind::Inside);
        }
        S::PlaceLabel => {
            cx.p.rect_filled(panel, 6. * scale, fill);
            cx.p.line_segment(
                [
                    panel.left_top() + vec2(3. * scale, pad),
                    panel.left_bottom() + vec2(3. * scale, -pad),
                ],
                border,
            );
        }
        S::HairlineLabel => {
            cx.p.rect_filled(panel, 0., fill);
            cx.p.hline(panel.x_range(), panel.bottom(), border);
        }
        S::IntroLogo => {
            cx.p.rect_filled(panel, 7. * scale, fill);
            cx.p.rect_stroke(panel, 7. * scale, border, StrokeKind::Inside);
            let tile = Rect::from_center_size(
                pos2(panel.left() + pad + logo_size * 0.5, panel.center().y),
                Vec2::splat(logo_size),
            );
            cx.p.rect_filled(tile, 5. * scale, accent.gamma_multiply(0.16));
            if let Some((id, size)) = cx.photo.filter(|(_, size)| size.x > 0. && size.y > 0.) {
                let fit = (tile.width() / size.x).min(tile.height() / size.y) * 0.82;
                let image = Rect::from_center_size(tile.center(), size * fit);
                cx.p.image(
                    id,
                    image,
                    Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                    cx.white(1.),
                );
            } else {
                cx.glyph(&cx.p, tile.center(), cx.icon, 26., accent);
            }
        }
        S::LeaderLabel => {
            cx.p.rect_filled(panel, 0., fill);
            cx.p.rect_stroke(panel, 0., border, StrokeKind::Inside);
            let y = panel.top() + pad;
            let end = panel.right() - pad;
            cx.p.line_segment([pos2(end - pad * 1.8, y), pos2(end, y)], border);
        }
        _ => unreachable!("signage style required"),
    }

    let mut y = panel.center().y - text_height * 0.5;
    for row in rows {
        let x = match cx.ts.align {
            crate::project::TextAlign::Left => panel.left() + left,
            crate::project::TextAlign::Center => (panel.left() + left + panel.right() - pad) * 0.5,
            crate::project::TextAlign::Right => panel.right() - pad,
        };
        cx.put(&row, pos2(x, y));
        y += row.size().y + gap;
    }
    panel
}

fn lower_third(cx: &Cx) -> Rect {
    let u = cx.u;
    let ch = chips(cx.chip);
    let (fill, tc, acc, acc2) = (
        cx.col(cx.fill),
        cx.col(cx.tc),
        cx.col(cx.acc),
        cx.col(cx.acc2),
    );
    let title = cx.txt(cx.title, 24.0, tc, 0, INF);
    let bar = title.size() + vec2(28.0, 12.0) * u;
    let dark_sub = matches!(cx.st, S::LtDarkWide | S::LtTwoLines | S::LtBadge);
    let sub = cx.txt(
        cx.text,
        10.0,
        cx.white(if dark_sub { 0.85 } else { 1.0 }),
        500,
        INF,
    );
    let sub_sz = if cx.text.is_empty() {
        Vec2::ZERO
    } else {
        sub.size() + vec2(16.0, 6.0) * u
    };
    let cpad = vec2(6.0, 3.0);
    let c0 = ch.first().copied().unwrap_or("");
    let c0s = cx.tag_size(c0, 9.0, cpad);
    let draw_sub = |at: Pos2, strip: bool| {
        if cx.text.is_empty() {
            return;
        }
        let r = Rect::from_min_size(at, sub_sz);
        if strip {
            cx.p.rect_filled(r, 0.0, acc);
        } else {
            cx.p.circle_filled(at + vec2(4.0 * u, sub_sz.y / 2.0), 2.0 * u, acc);
        }
        cx.put(&sub, at + vec2(8.0, 3.0) * u);
    };
    let slant = |r: Rect, k: f32, col: Color32| {
        cx.p.add(Shape::convex_polygon(
            vec![
                r.min,
                pos2(r.right() + k * u, r.top()),
                r.right_bottom(),
                r.left_bottom(),
            ],
            col,
            Stroke::NONE,
        ));
    };
    match cx.st {
        S::LtChipRule | S::LtDarkWide => {
            let rule = if cx.st == S::LtChipRule {
                10.0 * u
            } else {
                0.0
            };
            let w = rule + bar.x.max(c0s.x).max(sub_sz.x);
            let h = c0s.y + bar.y + sub_sz.y;
            let o = cx.c - vec2(w, h) / 2.0;
            cx.tag(
                o + vec2(rule, 0.0),
                c0,
                9.0,
                acc2,
                cx.white(1.0),
                cpad,
                false,
            );
            let br = Rect::from_min_size(
                o + vec2(rule, c0s.y),
                if cx.st == S::LtDarkWide {
                    vec2(w, bar.y + sub_sz.y)
                } else {
                    bar
                },
            );
            cx.p.rect_filled(br, 0.0, fill);
            cx.put(&title, br.min + vec2(14.0, 6.0) * u);
            draw_sub(o + vec2(rule, c0s.y + bar.y), cx.st == S::LtChipRule);
            if rule > 0.0 {
                cx.p.rect_filled(Rect::from_min_size(o, vec2(4.0 * u, h)), 0.0, acc);
            }
            Rect::from_min_size(o, vec2(w, h))
        }
        S::LtCutCorner | S::LtTwoLines => {
            let tag = cx.txt(c0, 10.0, acc, 700, INF);
            let lead = if c0.is_empty() {
                0.0
            } else {
                tag.size().x + 16.0 * u
            };
            let w = (lead + bar.x).max(sub_sz.x) + 10.0 * u;
            let h = bar.y + sub_sz.y + 4.0 * u;
            let o = cx.c - vec2(w, h) / 2.0;
            let br = Rect::from_min_size(o, vec2(lead + bar.x, bar.y));
            if cx.st == S::LtCutCorner {
                slant(br, 10.0, fill);
            } else {
                cx.p.rect_filled(Rect::from_min_size(o, vec2(w, h)), 0.0, fill);
                cx.p.rect_filled(Rect::from_min_size(o, vec2(3.0 * u, h)), 0.0, acc);
                cx.p.hline(o.x..=o.x + w, o.y + h, cx.st(1.0, acc));
            }
            if lead > 0.0 {
                cx.put(&tag, br.min + vec2(10.0 * u, (bar.y - tag.size().y) / 2.0));
                cx.p.vline(
                    br.left() + lead,
                    br.y_range().shrink(8.0 * u),
                    cx.st(1.0, tc.gamma_multiply(0.5)),
                );
            }
            cx.put(&title, br.min + vec2(lead + 12.0 * u, 6.0 * u));
            draw_sub(
                o + vec2(if cx.st == S::LtTwoLines { 6.0 * u } else { 0.0 }, bar.y),
                cx.st == S::LtCutCorner,
            );
            Rect::from_min_size(o, vec2(w, h))
        }
        S::LtEndBlock | S::LtBars => {
            let ts: Vec<Txt> = ch
                .iter()
                .map(|c| cx.txt(c, 9.0, cx.white(1.0), 800, INF))
                .collect();
            let bw = ts.iter().map(|t| t.size().x).fold(0.0, f32::max) + 16.0 * u;
            let bars = if cx.st == S::LtBars {
                14.0 * u
            } else {
                4.0 * u
            };
            let block = if ts.is_empty() { 0.0 } else { bw };
            let w = bars + block + bar.x;
            let h = bar.y + sub_sz.y;
            let o = cx.c - vec2(w, h) / 2.0;
            let (block_x, bar_x) = if cx.st == S::LtBars {
                (o.x + bars, o.x + bars + block)
            } else {
                (o.x + bars + bar.x, o.x + bars)
            };
            cx.p.rect_filled(Rect::from_min_size(pos2(bar_x, o.y), bar), 0.0, fill);
            cx.put(&title, pos2(bar_x + 14.0 * u, o.y + 6.0 * u));
            if block > 0.0 {
                let br = Rect::from_min_size(pos2(block_x, o.y), vec2(block, bar.y));
                cx.p.rect_filled(br, 0.0, acc2);
                let th: f32 = ts.iter().map(|t| t.size().y).sum();
                let mut y = br.center().y - th / 2.0;
                for t in &ts {
                    cx.put(t, pos2(br.left() + 8.0 * u, y));
                    y += t.size().y;
                }
            }
            if cx.st == S::LtBars {
                // three bars that grow in
                for (i, hk) in [0.6, 1.0, 0.8].iter().enumerate() {
                    let hh = bar.y * hk * cx.e.max(0.2);
                    cx.p.rect_filled(
                        Rect::from_min_size(
                            pos2(o.x + i as f32 * 4.0 * u, o.y + (bar.y - hh) / 2.0),
                            vec2(2.0 * u, hh),
                        ),
                        0.0,
                        acc2,
                    );
                }
            } else {
                cx.p.rect_filled(Rect::from_min_size(o, vec2(4.0 * u, bar.y)), 0.0, acc);
            }
            draw_sub(pos2(bar_x, o.y + bar.y), true);
            Rect::from_min_size(o, vec2(w, h))
        }
        S::LtTwoChips => {
            let mut row = 0.0;
            for c in &ch {
                row += cx.tag_size(c, 9.0, cpad).x + 4.0 * u;
            }
            let w = bar.x.max(row).max(sub_sz.x);
            let h = c0s.y + 2.0 * u + bar.y + sub_sz.y + 3.0 * u;
            let o = cx.c - vec2(w, h) / 2.0;
            let mut x = o.x;
            for (i, c) in ch.iter().enumerate() {
                let r = cx.tag(
                    pos2(x, o.y),
                    c,
                    9.0,
                    acc2,
                    if i == 0 {
                        Color32::from_gray(20).gamma_multiply(cx.a)
                    } else {
                        acc2
                    },
                    cpad,
                    i > 0,
                );
                x = r.right() + 4.0 * u;
            }
            let br = Rect::from_min_size(o + vec2(0.0, c0s.y + 2.0 * u), vec2(w, bar.y));
            cx.p.rect_filled(br, 0.0, fill);
            cx.p.rect_stroke(br, 0.0, cx.st(1.2, acc), StrokeKind::Inside);
            cx.put(&title, br.min + vec2(14.0, 6.0) * u);
            if !cx.text.is_empty() {
                let r = Rect::from_min_size(pos2(o.x, br.bottom() + 3.0 * u), sub_sz);
                cx.p.rect_filled(r, 0.0, cx.white(0.95));
                cx.put(
                    &cx.txt(
                        cx.text,
                        10.0,
                        Color32::from_gray(20).gamma_multiply(cx.a),
                        500,
                        INF,
                    ),
                    r.min + vec2(8.0, 3.0) * u,
                );
            }
            Rect::from_min_size(o, vec2(w, h))
        }
        S::LtSquare => {
            let side = bar.y + sub_sz.y;
            let big = cx.txt(c0, 20.0, cx.white(1.0), 900, INF);
            let small = cx.txt(
                ch.get(1).copied().unwrap_or(""),
                7.0,
                cx.white(0.9),
                700,
                INF,
            );
            let sq = side.max(big.size().x + 12.0 * u);
            let w = sq + bar.x.max(sub_sz.x) + 10.0 * u;
            let o = cx.c - vec2(w, side) / 2.0;
            let sr = Rect::from_min_size(o, vec2(sq, side));
            cx.p.rect_filled(sr, 2.0 * u, acc2);
            let th = big.size().y + small.size().y;
            cx.put(
                &big,
                pos2(sr.center().x - big.size().x / 2.0, sr.center().y - th / 2.0),
            );
            cx.put(
                &small,
                pos2(
                    sr.center().x - small.size().x / 2.0,
                    sr.center().y - th / 2.0 + big.size().y,
                ),
            );
            slant(
                Rect::from_min_size(pos2(sr.right() + 4.0 * u, o.y), bar),
                10.0,
                fill,
            );
            cx.put(&title, pos2(sr.right() + 18.0 * u, o.y + 6.0 * u));
            draw_sub(pos2(sr.right() + 4.0 * u, o.y + bar.y), true);
            Rect::from_min_size(o, vec2(w, side))
        }
        _ => {
            // LtBadge: round badge whose ring draws itself, then name and a white sub line
            let r = 18.0 * u;
            let w = 2.0 * r + 12.0 * u + title.size().x.max(sub_sz.x);
            let h = (2.0 * r).max(title.size().y + sub_sz.y + 4.0 * u);
            let o = cx.c - vec2(w, h) / 2.0;
            let bc = o + vec2(r, h / 2.0);
            cx.p.circle_filled(bc, r * 0.8, acc2);
            let spin = if cx.fx { cx.lt * 1.2 } else { 0.0 };
            cx.arc(
                &cx.p,
                bc,
                r,
                -FRAC_PI_2 + spin,
                -FRAC_PI_2 + spin + TAU * cx.e.max(0.05),
                2.0,
                acc2,
            );
            cx.text_at(bc, Align2::CENTER_CENTER, c0, 11.0, cx.white(1.0), 900);
            let tx = o.x + 2.0 * r + 12.0 * u;
            let ty = o.y + (h - title.size().y - sub_sz.y - 4.0 * u) / 2.0;
            cx.put(&title, pos2(tx, ty));
            if !cx.text.is_empty() {
                let sr = Rect::from_min_size(pos2(tx, ty + title.size().y + 4.0 * u), sub_sz);
                cx.p.rect_filled(sr, 2.0 * u, cx.white(0.95));
                cx.p.circle_filled(sr.left_center() + vec2(5.0 * u, 0.0), 2.0 * u, acc2);
                cx.put(
                    &cx.txt(
                        cx.text,
                        10.0,
                        Color32::from_gray(30).gamma_multiply(cx.a),
                        500,
                        INF,
                    ),
                    sr.min + vec2(10.0, 3.0) * u,
                );
            }
            Rect::from_min_size(o, vec2(w, h))
        }
    }
}

fn gold(cx: &Cx) -> Rect {
    let u = cx.u;
    let (gold, tc) = (cx.acc, cx.col(cx.tc));
    let ph = match cx.st {
        S::GfWide => vec2(190.0, 100.0),
        S::GfFlip => vec2(100.0, 100.0),
        _ => vec2(130.0, 86.0),
    } * u;
    let title = cx.txt(&cx.title.to_uppercase(), 12.0, tc, 0, INF);
    let sub = cx.txt(cx.text, 8.0, tc.gamma_multiply(0.75), 400, INF);
    let cap = vec2(
        title.size().x.max(sub.size().x) + 16.0 * u,
        title.size().y
            + if cx.text.is_empty() {
                0.0
            } else {
                sub.size().y
            }
            + 8.0 * u,
    );
    let side = cx.st == S::GfSide;
    let above = cx.st == S::GfAbove;
    let total = if side {
        vec2(ph.x + 8.0 * u + cap.x, ph.y.max(cap.y))
    } else {
        vec2(ph.x.max(cap.x), ph.y + cap.y + 4.0 * u)
    };
    let o = cx.c - total / 2.0;
    let pr = if above {
        Rect::from_min_size(o + vec2((total.x - ph.x) / 2.0, cap.y + 4.0 * u), ph)
    } else if side {
        Rect::from_min_size(o + vec2(0.0, (total.y - ph.y) / 2.0), ph)
    } else {
        Rect::from_min_size(o + vec2((total.x - ph.x) / 2.0, 0.0), ph)
    };
    let cr = if above {
        Rect::from_min_size(o + vec2((total.x - cap.x) / 2.0, 0.0), cap)
    } else if side {
        Rect::from_min_size(
            pos2(pr.right() + 8.0 * u, o.y + (total.y - cap.y) / 2.0),
            cap,
        )
    } else {
        Rect::from_min_size(
            pos2(o.x + (total.x - cap.x) / 2.0, pr.bottom() + 4.0 * u),
            cap,
        )
    };
    cx.glow(pr, 2.0, gold, cx.pulse(2.5));
    cx.photo(pr, 2.0);
    cx.p.rect_stroke(pr, 2.0 * u, cx.st(2.0, cx.col(gold)), StrokeKind::Inside);
    cx.sweep(pr, 0.18);
    cx.p.rect_filled(cr, 2.0 * u, cx.col(cx.fill));
    cx.put(
        &title,
        pos2(cr.center().x - title.size().x / 2.0, cr.top() + 4.0 * u),
    );
    if !cx.text.is_empty() {
        cx.put(
            &sub,
            pos2(
                cr.center().x - sub.size().x / 2.0,
                cr.top() + 4.0 * u + title.size().y,
            ),
        );
    }
    if matches!(cx.st, S::GfBadge | S::GfWide) {
        let bc = pr.left_top() + vec2(4.0, 2.0) * u;
        cx.p.circle(bc, 11.0 * u, cx.col(gold), cx.st(1.5, cx.white(0.9)));
        cx.glyph(
            &cx.p,
            bc,
            if cx.icon.is_empty() {
                "\u{E2C2}"
            } else {
                cx.icon
            },
            12.0,
            Color32::from_gray(25).gamma_multiply(cx.a),
        );
    }
    let b = pr.union(cr);
    // light travelling up the leader, and the flare where it meets the map
    if cx.fx {
        let k = (cx.lt * 0.5).fract();
        let q = cx.anchor + (b.clamp(cx.anchor) - cx.anchor) * k;
        cx.free
            .circle_filled(q, 2.5 * u, rgba(gold, cx.a * (1.0 - k)));
    }
    cx.flare(cx.anchor, gold);
    b
}

fn glass(cx: &Cx) -> Rect {
    let u = cx.u;
    let title = cx.txt(cx.title, 32.0, cx.col(cx.tc), 0, INF);
    let card = matches!(cx.st, S::GlCard | S::GlCardLine);
    let sub = cx.txt(
        if card { cx.text } else { "" },
        20.0,
        cx.col(cx.acc2),
        0,
        INF,
    );
    let icon = if cx.st == S::GlSearch {
        if cx.icon.is_empty() {
            "\u{E30C}"
        } else {
            cx.icon
        }
    } else {
        ""
    };
    let iw = if icon.is_empty() { 0.0 } else { 30.0 * u };
    let tw = iw + title.size().x.max(sub.size().x);
    let th = title.size().y + sub.size().y;
    let (sz, rad) = match cx.st {
        S::GlBubble => (Vec2::splat(tw.max(th) + 28.0 * u), f32::INFINITY),
        _ if card => (vec2(tw + 44.0 * u, th + 26.0 * u), 22.0 * u),
        _ => (vec2(tw + 40.0 * u, th + 16.0 * u), f32::INFINITY),
    };
    let b = Rect::from_center_size(cx.c, sz);
    let rad = rad.min(sz.y / 2.0);
    cx.p.rect_filled(
        b.translate(vec2(0.0, 4.0 * u)),
        rad,
        Color32::BLACK.gamma_multiply(cx.a * 0.18),
    );
    cx.p.rect_filled(b, rad, cx.col(cx.fill));
    // sheen on the top half and a bright rim, the "glass" look
    let sheen = Rect::from_min_max(
        b.min + vec2(rad * 0.3, 3.0 * u),
        pos2(b.right() - rad * 0.3, b.center().y),
    );
    cx.p.rect_filled(sheen, rad.min(sheen.height() / 2.0), cx.white(0.12));
    cx.p.rect_stroke(b, rad, cx.st(2.5, cx.white(0.85)), StrokeKind::Inside);
    cx.p.rect_stroke(
        b.shrink(4.0 * u),
        (rad - 4.0 * u).max(0.0),
        cx.st(1.0, cx.white(0.25)),
        StrokeKind::Inside,
    );
    cx.sweep(b.shrink(3.0 * u), 0.12);
    let x0 = b.center().x - tw / 2.0;
    let y0 = b.center().y - th / 2.0;
    if !icon.is_empty() {
        cx.glyph(
            &cx.p,
            pos2(x0 + 12.0 * u, y0 + title.size().y / 2.0),
            icon,
            26.0,
            cx.col(cx.tc),
        );
    }
    let shadow = |t: &Txt, at: Pos2| {
        draw_styled(
            &cx.p,
            at + Vec2::splat(1.5 * u),
            t.g.clone(),
            t.fb,
            t.px,
            Some(Color32::BLACK.gamma_multiply(cx.a * 0.35)),
        );
        cx.put(t, at);
    };
    shadow(&title, pos2(b.center().x - (title.size().x - iw) / 2.0, y0));
    if card {
        shadow(
            &sub,
            pos2(b.center().x - sub.size().x / 2.0, y0 + title.size().y),
        );
    }
    b
}

fn card(cx: &Cx) -> Rect {
    let u = cx.u;
    let (acc, acc2) = (cx.col(cx.acc), cx.col(cx.acc2));
    let bw = 150.0;
    let on_grad = cx.col(cx.tc);
    let title = |c: Color32| cx.txt(&cx.title.to_uppercase(), 12.0, c, 0, bw);
    let body = |c: Color32| cx.txt(cx.text, 8.5, c, 500, bw);
    let pad = 10.0 * u;
    match cx.st {
        S::CdPortrait => {
            let (t, bd) = (title(on_grad), body(cx.white(0.92)));
            let ph = vec2(64.0, 96.0) * u;
            let colw = bw * u + 2.0 * pad;
            let tr_h = t.size().y + 2.0 * pad * 0.6;
            let h = ph.y.max(tr_h + bd.size().y + 2.0 * pad + 8.0 * u);
            let o = cx.c - vec2(ph.x + colw, h) / 2.0;
            let pr = Rect::from_min_size(o + vec2(0.0, (h - ph.y) / 2.0), ph);
            cx.photo(pr, 0.0);
            cx.p.rect_stroke(pr, 0.0, cx.st(2.0, acc), StrokeKind::Inside);
            let tr = Rect::from_min_size(pos2(pr.right(), o.y), vec2(colw, tr_h));
            cx.grad(tr, acc, acc2);
            cx.put(&t, tr.min + vec2(pad, pad * 0.6));
            let br = Rect::from_min_max(pos2(tr.left(), tr.bottom()), pos2(tr.right(), o.y + h));
            cx.p.rect_filled(br, 0.0, rgba([16, 18, 24, 230], cx.a));
            cx.put(&bd, br.min + Vec2::splat(pad));
            cx.p.rect_filled(
                Rect::from_min_size(br.left_bottom() + vec2(pad, -pad), Vec2::splat(5.0 * u)),
                0.0,
                acc,
            );
            Rect::from_min_size(o, vec2(ph.x + colw, h))
        }
        S::CdRound => {
            let (t, bd) = (title(acc), body(cx.white(0.92)));
            let r = 40.0 * u;
            let fw = bw * u + 2.0 * pad + r;
            let fh = (t.size().y + bd.size().y + 2.0 * pad + 6.0 * u).max(2.0 * r - 10.0 * u);
            let w = r + fw;
            let h = (2.0 * r).max(fh);
            let o = cx.c - vec2(w, h) / 2.0;
            let fr = Rect::from_min_size(pos2(o.x + r, o.y + (h - fh) / 2.0), vec2(fw, fh));
            cx.p.rect(
                fr,
                12.0 * u,
                cx.col(cx.fill),
                cx.st(3.0, acc),
                StrokeKind::Inside,
            );
            let pc = pos2(o.x + r, o.y + h / 2.0);
            cx.p.circle_filled(pc, r + 4.0 * u, cx.col(cx.fill));
            cx.photo_poly(&ring(pc, r - 2.0 * u, 48, 0.0));
            cx.p.circle_stroke(pc, r, cx.st(4.0, acc));
            cx.put(&t, pos2(fr.left() + r + pad, fr.top() + pad));
            cx.put(
                &bd,
                pos2(fr.left() + r + pad, fr.top() + pad + t.size().y + 6.0 * u),
            );
            Rect::from_min_size(o, vec2(w, h))
        }
        _ => {
            // side tab, photo on top, plain gradient and outlined title share one card body
            let photo_side = cx.st == S::CdSideTab;
            let photo_top = cx.st == S::CdPhotoTop;
            let outlined = cx.st == S::CdOutlined;
            let (t, bd) = (
                title(if outlined { cx.white(1.0) } else { on_grad }),
                body(on_grad),
            );
            let foot = cx.txt(
                if photo_top { cx.chip } else { "" },
                7.0,
                on_grad.gamma_multiply(0.8),
                500,
                INF,
            );
            let tab = if photo_side && !cx.chip.is_empty() {
                16.0 * u
            } else {
                0.0
            };
            let cw = bw * u + 2.0 * pad;
            let tb = if outlined {
                t.size().y + 2.0 * pad * 0.6
            } else {
                0.0
            };
            let ch = bd.size().y
                + 2.0 * pad
                + if outlined { 0.0 } else { t.size().y + 6.0 * u }
                + if foot.size().y > 0.0 {
                    foot.size().y + 10.0 * u
                } else {
                    0.0
                };
            let ph = if photo_side {
                vec2(96.0 * u, ch.max(96.0 * u))
            } else if photo_top {
                vec2(cw, 72.0 * u)
            } else {
                Vec2::ZERO
            };
            let w = if photo_side { ph.x + cw + tab } else { cw };
            let h = if photo_side {
                ph.y
            } else {
                ph.y + tb + ch + if outlined { 6.0 * u } else { 0.0 }
            };
            let o = cx.c - vec2(w, h) / 2.0;
            let mut y = o.y;
            let mut x = o.x;
            if photo_side {
                cx.photo(Rect::from_min_size(o, ph), 0.0);
                x += ph.x;
            } else if photo_top {
                cx.photo(Rect::from_min_size(o, ph), 0.0);
                y += ph.y;
            }
            if outlined {
                let tr = Rect::from_min_size(pos2(x, y), vec2(t.size().x + 2.0 * pad, tb));
                cx.p.rect(
                    tr,
                    2.0 * u,
                    rgba([16, 18, 24, 200], cx.a),
                    cx.st(2.0, acc),
                    StrokeKind::Inside,
                );
                cx.put(&t, tr.min + vec2(pad, pad * 0.6));
                y += tb + 6.0 * u;
            }
            let body_r =
                Rect::from_min_size(pos2(x, y), vec2(cw, if photo_side { ph.y } else { ch }));
            cx.grad(body_r, acc, acc2);
            let mut ty = body_r.top() + pad;
            if !outlined {
                cx.put(&t, pos2(body_r.left() + pad, ty));
                ty += t.size().y + 6.0 * u;
            }
            cx.put(&bd, pos2(body_r.left() + pad, ty));
            if foot.size().y > 0.0 && !cx.chip.is_empty() {
                let fy = body_r.bottom() - pad - foot.size().y;
                cx.p.hline(
                    body_r.x_range().shrink(pad),
                    fy - 4.0 * u,
                    cx.st(0.8, on_grad.gamma_multiply(0.5)),
                );
                cx.put(&foot, pos2(body_r.center().x - foot.size().x / 2.0, fy));
            }
            if tab > 0.0 {
                let tr = Rect::from_min_size(
                    pos2(body_r.right(), body_r.top()),
                    vec2(tab, body_r.height()),
                );
                cx.p.rect_filled(tr, 0.0, acc2);
                let lab = cx.txt(&cx.chip.to_uppercase(), 7.0, cx.white(1.0), 800, INF);
                let g = lab.g.clone();
                cx.p.add(
                    TextShape::new(
                        pos2(
                            tr.center().x + g.size().y / 2.0,
                            tr.center().y - g.size().x / 2.0,
                        ),
                        g,
                        cx.white(1.0),
                    )
                    .with_angle(FRAC_PI_2),
                );
            }
            Rect::from_min_size(o, vec2(w, h))
        }
    }
}

fn photo_group(cx: &Cx) -> Rect {
    let u = cx.u;
    let (acc, white, tc) = (cx.col(cx.acc), cx.white(1.0), cx.col(cx.tc));
    let r = 40.0 * u;
    let circle = |c: Pos2, ring_w: f32, col: Color32| {
        cx.photo_poly(&ring(c, r, 48, 0.0));
        cx.p.circle_stroke(c, r, cx.st(ring_w, col));
    };
    let hex = |c: Pos2| {
        let pts = ring(c, r * 1.05, 6, -FRAC_PI_2);
        cx.photo_poly(&pts);
        cx.outline(&pts, 2.5, white);
    };
    match cx.st {
        S::PhRoundLabel => {
            let lab = cx.txt(&cx.title.to_uppercase(), 14.0, cx.col(cx.tc), 0, INF);
            let ls = lab.size() + vec2(20.0, 10.0) * u;
            let w = 2.0 * r + 12.0 * u + ls.x;
            let o = cx.c - vec2(w, 2.0 * r) / 2.0;
            let pc = o + Vec2::splat(r);
            circle(pc, 2.0, white);
            let spin = if cx.fx { cx.lt } else { 0.0 };
            cx.arc(
                &cx.p,
                pc,
                r + 6.0 * u,
                -2.2 + spin,
                -2.2 + spin + 4.4 * cx.e.max(0.1),
                5.0,
                acc,
            );
            let lr = Rect::from_min_size(pos2(pc.x + r + 12.0 * u, pc.y - ls.y / 2.0), ls);
            cx.p.rect_filled(lr, 2.0 * u, acc);
            cx.put(&lab, lr.min + vec2(10.0, 5.0) * u);
            Rect::from_min_size(o, vec2(w, 2.0 * r))
        }
        S::PhSquareTitle | S::PhSquareFrame => {
            let frame = cx.st == S::PhSquareFrame;
            let t = cx.txt(&cx.title.to_uppercase(), 20.0, tc, 0, 140.0);
            let small = cx.txt(
                if frame { cx.text } else { "" },
                9.0,
                tc.gamma_multiply(0.85),
                500,
                INF,
            );
            let side = 84.0 * u;
            let tw = t.size().x.max(small.size().x);
            let w = side + 12.0 * u + tw;
            let h = side.max(t.size().y + small.size().y);
            let o = cx.c - vec2(w, h) / 2.0;
            let (px, tx) = if frame {
                (o.x + tw + 12.0 * u, o.x)
            } else {
                (o.x, o.x + side + 12.0 * u)
            };
            let pr = Rect::from_min_size(pos2(px, o.y + (h - side) / 2.0), Vec2::splat(side));
            cx.photo(pr, 0.0);
            cx.p.rect_stroke(
                pr,
                0.0,
                cx.st(
                    if frame { 5.0 } else { 2.0 },
                    if frame { acc } else { white },
                ),
                StrokeKind::Inside,
            );
            let ty = o.y + (h - t.size().y - small.size().y) / 2.0;
            cx.put(&small, pos2(tx, ty));
            cx.put(&t, pos2(tx, ty + small.size().y));
            if frame {
                cx.p.hline(
                    tx..=tx + tw,
                    ty + small.size().y + t.size().y + 2.0 * u,
                    cx.st(1.0, white.gamma_multiply(0.7)),
                );
            }
            Rect::from_min_size(o, vec2(w, h))
        }
        S::PhRoundTag => {
            let small = cx.txt(cx.text, 9.0, tc.gamma_multiply(0.85), 500, INF);
            let tag = cx.tag_size(&cx.title.to_uppercase(), 14.0, vec2(8.0, 4.0));
            let w = 2.0 * r + 10.0 * u + tag.x.max(small.size().x);
            let h = 2.0 * r + 10.0 * u;
            let o = cx.c - vec2(w, h) / 2.0;
            let pc = pos2(o.x + r, o.y + h - r);
            circle(pc, 4.0, acc);
            let tx = pc.x + r * 0.8;
            cx.put(&small, pos2(tx + 4.0 * u, o.y));
            cx.tag(
                pos2(tx, o.y + small.size().y + 2.0 * u),
                &cx.title.to_uppercase(),
                14.0,
                acc,
                white,
                vec2(8.0, 4.0),
                false,
            );
            Rect::from_min_size(o, vec2(w, h))
        }
        S::PhRoundArc | S::PhHexLabel | S::PhHexPrice => {
            let t = cx.txt(
                &cx.title.to_uppercase(),
                13.0,
                if cx.st == S::PhHexLabel {
                    cx.col(cx.tc)
                } else {
                    white
                },
                0,
                INF,
            );
            let small = cx.txt(cx.text, 8.0, white.gamma_multiply(0.8), 500, INF);
            let lab_h = if cx.st == S::PhHexLabel {
                t.size().y + 10.0 * u
            } else {
                t.size().y + small.size().y
            };
            let w = (2.0 * r + 24.0 * u)
                .max(t.size().x + 16.0 * u)
                .max(small.size().x);
            let h = 2.0 * r + 8.0 * u + lab_h;
            let o = cx.c - vec2(w, h) / 2.0;
            let pc = pos2(cx.c.x, o.y + r);
            if cx.st == S::PhRoundArc {
                circle(pc, 3.0, white);
                let spin = if cx.fx { cx.lt * 0.8 } else { 0.0 };
                cx.arc(
                    &cx.p,
                    pc,
                    r + 7.0 * u,
                    PI * 0.9 + spin,
                    PI * 0.9 + spin + 2.4 * cx.e.max(0.1),
                    5.0,
                    acc,
                );
            } else {
                hex(pc);
            }
            if cx.st == S::PhHexPrice {
                let bc = pc + vec2(r * 0.95, -r * 0.75);
                cx.p.add(Shape::convex_polygon(
                    ring(bc, 18.0 * u, 6, 0.0),
                    acc,
                    Stroke::NONE,
                ));
                cx.text_at(bc, Align2::CENTER_CENTER, cx.chip, 10.0, white, 900);
            }
            let ly = pc.y + r + 8.0 * u;
            if cx.st == S::PhHexLabel {
                let lr = Rect::from_center_size(
                    pos2(pc.x, ly + lab_h / 2.0),
                    vec2(t.size().x + 16.0 * u, lab_h),
                );
                cx.p.rect_filled(lr, 2.0 * u, cx.col(cx.fill));
                cx.put(&t, lr.min + vec2(8.0, 5.0) * u);
            } else {
                cx.put(&t, pos2(pc.x - t.size().x / 2.0, ly));
                cx.put(&small, pos2(pc.x - small.size().x / 2.0, ly + t.size().y));
            }
            Rect::from_min_size(o, vec2(w, h))
        }
        S::PhRoundLight | S::PhRoundSide => {
            let left = cx.st == S::PhRoundLight;
            let t = cx.txt(
                cx.title,
                if left { 22.0 } else { 18.0 },
                tc,
                if left { 0 } else { 500 },
                170.0,
            );
            let small = cx.txt(
                if left { "" } else { cx.text },
                8.0,
                white.gamma_multiply(0.75),
                500,
                INF,
            );
            let tw = t.size().x.max(small.size().x);
            let w = 2.0 * r + 14.0 * u + tw;
            let h = 2.0 * r + 12.0 * u;
            let o = cx.c - vec2(w, h) / 2.0;
            let pc = if left {
                pos2(o.x + w - r - 6.0 * u, cx.c.y)
            } else {
                pos2(o.x + r + 6.0 * u, cx.c.y)
            };
            circle(pc, 3.0, if left { white } else { acc });
            cx.p.circle_stroke(pc, r + 6.0 * u * cx.pulse(2.0), cx.st(1.0, acc));
            let tx = if left { o.x } else { pc.x + r + 14.0 * u };
            let ty = cx.c.y - (t.size().y + small.size().y) / 2.0;
            cx.put(&t, pos2(tx, ty));
            cx.put(&small, pos2(tx, ty + t.size().y));
            Rect::from_min_size(o, vec2(w, h))
        }
        S::PhBigPrice => {
            let price = cx.txt(cx.chip, 30.0, acc, 900, INF);
            let small = cx.txt(cx.text, 9.0, white.gamma_multiply(0.85), 500, INF);
            let t = cx.txt(cx.title, 12.0, tc, 600, INF);
            let lw = price.size().x.max(small.size().x);
            let w = lw + 14.0 * u + 2.0 * r;
            let h = 2.0 * r + t.size().y + 4.0 * u;
            let o = cx.c - vec2(w, h) / 2.0;
            let ly = o.y + r - (price.size().y + small.size().y) / 2.0;
            cx.put(&small, pos2(o.x, ly));
            cx.put(&price, pos2(o.x, ly + small.size().y));
            let pc = pos2(o.x + w - r, o.y + r);
            circle(pc, 3.0, acc);
            cx.put(&t, pos2(pc.x - t.size().x / 2.0, pc.y + r + 4.0 * u));
            Rect::from_min_size(o, vec2(w, h))
        }
        _ => {
            // framed photo with its title over the bottom, and an effect of its own
            let pr = Rect::from_center_size(cx.c, vec2(120.0, 80.0) * u);
            let k = cx.pulse(3.0);
            if cx.st == S::PhFrosted {
                cx.p.rect(
                    pr.expand(8.0 * u),
                    8.0 * u,
                    cx.col(cx.fill),
                    cx.st(1.5, cx.white(0.8)),
                    StrokeKind::Inside,
                );
            }
            if cx.st == S::PhGold {
                cx.glow(pr, 0.0, cx.acc, k);
            }
            cx.photo(pr, if cx.st == S::PhFrosted { 4.0 } else { 0.0 });
            let shade = Rect::from_min_max(pos2(pr.left(), pr.bottom() - 26.0 * u), pr.max);
            cx.grad(
                shade,
                Color32::TRANSPARENT,
                Color32::BLACK.gamma_multiply(cx.a * 0.7),
            );
            cx.text_at(
                pos2(pr.center().x, pr.bottom() - 5.0 * u),
                Align2::CENTER_BOTTOM,
                &cx.title.to_uppercase(),
                11.0,
                tc,
                0,
            );
            let at = cx.anchor;
            match cx.st {
                S::PhTech => {
                    cx.p.rect_stroke(
                        pr,
                        0.0,
                        cx.st(1.2, acc.gamma_multiply(0.6)),
                        StrokeKind::Middle,
                    );
                    cx.running(pr, cx.acc);
                }
                S::PhGold => {
                    cx.p.rect_stroke(pr, 0.0, cx.st(3.0, acc), StrokeKind::Middle);
                    cx.sweep(pr, 0.25);
                }
                S::PhFrosted => cx.sweep(pr, 0.15),
                S::PhIconCorner => {
                    cx.p.rect_stroke(pr, 0.0, cx.st(2.0, white), StrokeKind::Middle);
                    let bc = pr.left_top();
                    cx.p.circle(bc, 12.0 * u, acc, cx.st(1.5, white));
                    cx.glyph(
                        &cx.p,
                        bc,
                        if cx.icon.is_empty() {
                            "\u{E2C2}"
                        } else {
                            cx.icon
                        },
                        13.0,
                        white,
                    );
                }
                S::PhRadar => {
                    cx.p.rect_stroke(pr, 0.0, cx.st(1.5, acc), StrokeKind::Middle);
                    if cx.fx {
                        let y = pr.top() + (cx.lt * 0.5).fract() * pr.height();
                        let tail = Rect::from_min_max(
                            pos2(pr.left(), (y - 18.0 * u).max(pr.top())),
                            pos2(pr.right(), y),
                        );
                        cx.grad(tail, Color32::TRANSPARENT, acc.gamma_multiply(0.35));
                        cx.p.hline(pr.x_range(), y, cx.st(1.5, acc));
                    }
                    cx.radar(at, 22.0, cx.acc);
                }
                S::PhSparks => {
                    cx.p.rect_stroke(
                        pr,
                        0.0,
                        cx.st(1.5 + k, acc.gamma_multiply(k)),
                        StrokeKind::Middle,
                    );
                    cx.rising(pr, cx.acc, 14);
                    cx.rising(Rect::from_center_size(at, Vec2::splat(20.0 * u)), cx.acc, 6);
                }
                S::PhGem => {
                    cx.p.rect_stroke(
                        pr,
                        0.0,
                        cx.st(1.0, white.gamma_multiply(0.7)),
                        StrokeKind::Middle,
                    );
                    for q in [
                        pr.left_top(),
                        pr.right_top(),
                        pr.right_bottom(),
                        pr.left_bottom(),
                    ] {
                        cx.p.line_segment(
                            [q - vec2(7.0 * u, 0.0), q + vec2(7.0 * u, 0.0)],
                            cx.st(1.5, white),
                        );
                        cx.p.line_segment(
                            [q - vec2(0.0, 7.0 * u), q + vec2(0.0, 7.0 * u)],
                            cx.st(1.5, white),
                        );
                    }
                    cx.gem(at, 6.0, cx.acc);
                }
                S::PhSquares => {
                    cx.marching(pr, cx.acc);
                    for i in 0..3 {
                        let hk = if cx.fx {
                            0.35 + 0.65 * (cx.lt * 4.0 + i as f32 * 1.7).sin().abs()
                        } else {
                            0.6
                        };
                        let bh = 20.0 * u * hk;
                        cx.p.rect_filled(
                            Rect::from_min_size(
                                pos2(pr.right() + 4.0 * u + i as f32 * 4.0 * u, pr.bottom() - bh),
                                vec2(2.5 * u, bh),
                            ),
                            0.0,
                            acc,
                        );
                    }
                    cx.squares(at, 12.0, cx.acc);
                }
                _ => {
                    // hex lock-on: brackets slide in to the corners
                    let out = (1.0 - cx.e) * 16.0
                        + if cx.fx {
                            2.0 * (cx.lt * 3.0).sin().abs()
                        } else {
                            0.0
                        };
                    cx.brackets(pr, 12.0, out, 3.0, acc);
                    cx.hex_lock(at, 12.0, cx.acc);
                }
            }
            pr
        }
    }
}

fn diagonal(cx: &Cx) -> Rect {
    let u = cx.u;
    let (acc, tc) = (cx.col(cx.acc), cx.col(cx.tc));
    let t = cx.txt(&cx.title.to_uppercase(), 16.0, tc, 0, INF);
    let line = |r: Rect| {
        cx.p.hline(r.x_range(), r.bottom(), cx.st(1.8, acc));
    };
    match cx.st {
        S::DgHex | S::DgDiamond | S::DgCircle => {
            let big = cx.txt(cx.chip, 15.0, tc, 900, INF);
            let small = cx.txt(
                &cx.text.to_uppercase(),
                6.0,
                tc.gamma_multiply(0.8),
                600,
                INF,
            );
            let r = 26.0 * u;
            let pts = match cx.st {
                S::DgHex => ring(cx.c, r, 6, -FRAC_PI_2),
                S::DgDiamond => ring(cx.c, r * 1.15, 4, -FRAC_PI_2),
                _ => ring(cx.c, r, 48, 0.0),
            };
            cx.p.add(Shape::convex_polygon(
                pts.clone(),
                cx.col(cx.fill),
                Stroke::NONE,
            ));
            cx.outline(&pts, 1.8, acc);
            let th = big.size().y + small.size().y;
            cx.put(&big, pos2(cx.c.x - big.size().x / 2.0, cx.c.y - th / 2.0));
            cx.put(
                &small,
                pos2(
                    cx.c.x - small.size().x / 2.0,
                    cx.c.y - th / 2.0 + big.size().y,
                ),
            );
            Rect::from_center_size(cx.c, Vec2::splat(2.0 * r))
        }
        S::DgLineLabel | S::DgArrow => {
            let arrow = cx.st == S::DgArrow;
            let lab = cx.txt(
                &cx.title.to_uppercase(),
                if arrow { 11.0 } else { 9.0 },
                tc,
                0,
                INF,
            );
            let w = (lab.size().x + 20.0 * u).max(150.0 * u);
            let h = lab.size().y + 8.0 * u;
            let b = Rect::from_center_size(cx.c, vec2(w, h));
            if arrow {
                cx.put(&lab, pos2(b.left() + 8.0 * u, b.top()));
                let tip = b.right_bottom();
                cx.p.add(Shape::convex_polygon(
                    vec![tip, tip + vec2(-10.0, 5.0) * u, tip + vec2(-10.0, -5.0) * u],
                    acc,
                    Stroke::NONE,
                ));
            } else {
                let lr = Rect::from_min_size(
                    pos2(b.right() - lab.size().x - 12.0 * u, b.top()),
                    lab.size() + vec2(12.0, 6.0) * u,
                );
                cx.p.rect_filled(lr, 0.0, cx.col(cx.fill));
                cx.put(&lab, lr.min + vec2(6.0, 3.0) * u);
            }
            line(b);
            b
        }
        S::DgPlate => {
            let big = cx.txt(&cx.title.to_uppercase(), 24.0, tc, 0, INF);
            let pr = Rect::from_center_size(cx.c, big.size() + vec2(28.0, 12.0) * u);
            cx.p.rect_filled(pr, 0.0, cx.col(cx.fill));
            cx.put(&big, pr.min + vec2(14.0, 6.0) * u);
            let b = Rect::from_min_max(pr.min, pos2(pr.right() + 40.0 * u, pr.bottom() + 4.0 * u));
            line(b);
            cx.put(
                &cx.txt(&cx.text.to_uppercase(), 7.0, cx.white(0.85), 500, 160.0),
                pos2(pr.left() + 4.0 * u, b.bottom() + 5.0 * u),
            );
            b
        }
        _ => {
            let b = Rect::from_center_size(cx.c, t.size() + vec2(24.0, 10.0) * u);
            match cx.st {
                S::DgUnderline => line(b),
                S::DgOutline => {
                    cx.p.rect_stroke(b, 0.0, cx.st(1.5, acc), StrokeKind::Inside);
                }
                S::DgSolid => {
                    cx.p.rect_filled(b, 2.0 * u, cx.col(cx.fill));
                }
                _ => {
                    cx.p.rect_filled(b, b.height() / 2.0, cx.col(cx.fill));
                }
            }
            cx.put(&t, b.min + vec2(12.0, 5.0) * u);
            b
        }
    }
}

fn estate(cx: &Cx) -> Rect {
    let u = cx.u;
    let (acc, tc, fill) = (cx.col(cx.acc), cx.col(cx.tc), cx.col(cx.fill));
    let icon = if cx.icon.is_empty() {
        "\u{E2C2}"
    } else {
        cx.icon
    };
    let title = cx.txt(&cx.title.to_uppercase(), 20.0, tc, 0, INF);
    let sub = cx.txt(&cx.text.to_uppercase(), 20.0, acc, 0, INF);
    let small = |s: &str| cx.txt(&s.to_uppercase(), 7.0, tc.gamma_multiply(0.85), 600, INF);
    match cx.st {
        S::ReSpec => {
            let lines: Vec<Txt> = chips(cx.text)
                .iter()
                .map(|l| cx.txt(l, 9.0, tc.gamma_multiply(0.9), 500, INF))
                .collect();
            let head = cx.txt(&cx.chip.to_uppercase(), 8.0, acc, 800, INF);
            let t = cx.txt(&cx.title.to_uppercase(), 16.0, tc, 0, INF);
            let lh: f32 = lines.iter().map(|l| l.size().y + 2.0 * u).sum();
            let w = 22.0 * u
                + lines
                    .iter()
                    .map(|l| l.size().x + 10.0 * u)
                    .fold(t.size().x.max(head.size().x + 16.0 * u), f32::max);
            let h = head.size().y + t.size().y + lh + 18.0 * u;
            let b = Rect::from_center_size(cx.c, vec2(w, h));
            cx.p.rect_filled(b, 4.0 * u, fill);
            cx.p.rect_filled(
                Rect::from_min_size(b.min + vec2(8.0, 8.0) * u, vec2(2.0 * u, h - 16.0 * u)),
                0.0,
                acc,
            );
            let x = b.left() + 16.0 * u;
            let mut y = b.top() + 6.0 * u;
            cx.glyph(
                &cx.p,
                pos2(x + 5.0 * u, y + head.size().y / 2.0),
                icon,
                10.0,
                acc,
            );
            cx.put(&head, pos2(x + 14.0 * u, y));
            y += head.size().y + 2.0 * u;
            cx.put(&t, pos2(x, y));
            y += t.size().y + 4.0 * u;
            for l in &lines {
                cx.p.circle_filled(pos2(x + 2.0 * u, y + l.size().y / 2.0), 1.5 * u, acc);
                cx.put(l, pos2(x + 8.0 * u, y));
                y += l.size().y + 2.0 * u;
            }
            b
        }
        S::ReAgent | S::ReBadge | S::ReBar => {
            let sub = if cx.st == S::ReBadge {
                small(cx.text)
            } else {
                sub
            };
            let bar = cx.st == S::ReBar;
            let tile = if bar {
                title.size().y + 8.0 * u
            } else {
                44.0 * u
            };
            let tw = title.size().x.max(sub.size().x);
            let w = tile + 10.0 * u + tw + if bar { 14.0 * u } else { 0.0 };
            let h = tile.max(title.size().y + sub.size().y);
            let b = Rect::from_center_size(cx.c, vec2(w, h));
            let tr =
                Rect::from_min_size(pos2(b.left(), b.center().y - tile / 2.0), Vec2::splat(tile));
            match cx.st {
                S::ReBar => {
                    cx.p.rect_filled(b, 2.0 * u, fill);
                    cx.p.rect_filled(tr, 2.0 * u, acc);
                    cx.glyph(
                        &cx.p,
                        tr.center(),
                        icon,
                        tile / u * 0.6,
                        Color32::from_gray(20).gamma_multiply(cx.a),
                    );
                }
                S::ReBadge => {
                    cx.p.circle_filled(tr.center(), tile / 2.0, acc);
                    cx.glyph(
                        &cx.p,
                        tr.center(),
                        icon,
                        24.0,
                        Color32::from_gray(20).gamma_multiply(cx.a),
                    );
                }
                _ => {
                    cx.p.rect(tr, 2.0 * u, fill, cx.st(2.0, acc), StrokeKind::Inside);
                    cx.glyph(&cx.p, tr.center(), icon, 24.0, tc);
                    cx.p.hline(b.x_range(), b.bottom() + 4.0 * u, cx.st(2.0, acc));
                }
            }
            let x = tr.right() + 10.0 * u;
            let y = b.center().y - (title.size().y + if bar { 0.0 } else { sub.size().y }) / 2.0;
            cx.put(&title, pos2(x, y));
            if !bar {
                cx.put(&sub, pos2(x, y + title.size().y));
            }
            b
        }
        S::ReHouse => {
            let b = Rect::from_center_size(cx.c, title.size() + vec2(32.0, 20.0) * u);
            let gap = 14.0 * u;
            let c = b.center().x;
            cx.p.add(Shape::line(
                vec![
                    pos2(c - gap, b.top()),
                    b.left_top(),
                    b.left_bottom(),
                    b.right_bottom(),
                    b.right_top(),
                    pos2(c + gap, b.top()),
                ],
                cx.st(2.0, acc),
            ));
            cx.glyph(&cx.p, pos2(c, b.top() - 2.0 * u), icon, 22.0, acc);
            cx.put(&title, b.min + vec2(16.0, 10.0) * u);
            b
        }
        S::ReGold => {
            let br = Rect::from_center_size(
                cx.c - vec2(0.0, 6.0 * u),
                title.size() + vec2(16.0, 6.0) * u,
            );
            cx.p.rect_filled(br, 0.0, fill);
            cx.put(&title, br.min + vec2(8.0, 3.0) * u);
            let s = cx.txt(&cx.text.to_uppercase(), 7.0, cx.white(0.85), 600, INF);
            cx.put(&s, pos2(br.left(), br.bottom() + 3.0 * u));
            br.union(Rect::from_min_size(
                pos2(br.left(), br.bottom()),
                s.size() + vec2(0.0, 3.0 * u),
            ))
        }
        S::RePrice => {
            let price = cx.txt(&cx.chip.to_uppercase(), 24.0, acc, 900, INF);
            let lab = cx.tag_size(&cx.title.to_uppercase(), 7.0, vec2(4.0, 2.0));
            let ps = price.size() + vec2(16.0, 6.0) * u;
            let pr = Rect::from_min_size(cx.c - ps / 2.0 + vec2(0.0, lab.y / 2.0), ps);
            cx.tag(
                pos2(pr.left(), pr.top() - lab.y - 2.0 * u),
                &cx.title.to_uppercase(),
                7.0,
                acc,
                Color32::from_gray(20).gamma_multiply(cx.a),
                vec2(4.0, 2.0),
                false,
            );
            cx.p.rect_stroke(pr, 3.0 * u, cx.st(2.0, acc), StrokeKind::Inside);
            cx.put(&price, pr.min + vec2(8.0, 3.0) * u);
            pr.union(Rect::from_min_size(
                pos2(pr.left(), pr.top() - lab.y - 2.0 * u),
                lab,
            ))
        }
        _ => {
            // brackets / logo / two rules: a centred stack of icon, title, sub
            let logo = cx.st == S::ReLogo;
            let sub = if logo || cx.st == S::ReRules {
                small(cx.text)
            } else {
                sub
            };
            let ih = if cx.st == S::ReRules { 0.0 } else { 34.0 * u };
            let w = title.size().x.max(sub.size().x) + 20.0 * u;
            let h = ih + title.size().y + sub.size().y + 12.0 * u;
            let b = Rect::from_center_size(cx.c, vec2(w, h));
            let mut y = b.top() + 4.0 * u;
            if ih > 0.0 {
                cx.glyph(
                    &cx.p,
                    pos2(b.center().x, y + ih / 2.0),
                    icon,
                    if logo { 34.0 } else { 26.0 },
                    acc,
                );
                y += ih;
            }
            if cx.st == S::ReRules {
                cx.p.hline(b.x_range(), b.top(), cx.st(1.5, acc));
                cx.p.hline(b.x_range(), b.bottom(), cx.st(1.5, acc));
            }
            if cx.st == S::ReBrackets {
                let top =
                    Rect::from_min_size(b.min - vec2(10.0, 0.0) * u, vec2(w + 20.0 * u, h * 0.5));
                for (q, d) in [(top.left_top(), 1.0), (top.right_top(), -1.0)] {
                    cx.p.add(Shape::line(
                        vec![q + vec2(0.0, 12.0 * u), q, q + vec2(d * 22.0 * u, 0.0)],
                        cx.st(2.0, acc),
                    ));
                }
            }
            cx.put(&title, pos2(b.center().x - title.size().x / 2.0, y));
            y += title.size().y;
            if logo {
                cx.p.hline(b.x_range().shrink(6.0 * u), y + 2.0 * u, cx.st(2.0, acc));
                y += 6.0 * u;
            }
            cx.put(&sub, pos2(b.center().x - sub.size().x / 2.0, y));
            b
        }
    }
}

fn social(cx: &Cx) -> Rect {
    let u = cx.u;
    let t = cx.txt(cx.title, 13.0, cx.col(cx.tc), 600, INF);
    let h = 30.0 * u;
    let bar = vec2(t.size().x + 24.0 * u, h);
    let w = h + 4.0 * u + bar.x;
    let o = cx.c - vec2(w, h) / 2.0;
    let tile = Rect::from_min_size(o, Vec2::splat(h));
    cx.p.rect_filled(tile, 3.0 * u, cx.col(cx.acc2));
    cx.glyph(&cx.p, tile.center(), cx.icon, 17.0, cx.col(cx.acc));
    let br = Rect::from_min_size(pos2(tile.right() + 4.0 * u, o.y), bar);
    cx.p.rect_filled(br, 3.0 * u, cx.col(cx.fill));
    cx.put(
        &t,
        pos2(br.left() + 12.0 * u, br.center().y - t.size().y / 2.0),
    );
    Rect::from_min_size(o, vec2(w, h))
}

fn place(cx: &Cx) -> Rect {
    let u = cx.u;
    let (acc, tc, fill) = (cx.col(cx.acc), cx.col(cx.tc), cx.col(cx.fill));
    // the pin: drops in and bounces for PlDrop; rings spread from it for PlRadar
    let drop = if cx.st == S::PlDrop {
        bounce(cx.e) * 60.0 * u
    } else {
        0.0
    };
    if cx.st == S::PlRadar {
        cx.ripple(cx.anchor, 34.0, cx.acc, 3);
    }
    cx.free.circle_filled(
        cx.anchor,
        3.0 * u,
        Color32::BLACK.gamma_multiply(cx.a * 0.3),
    );
    cx.free.text(
        cx.anchor - vec2(0.0, drop),
        Align2::CENTER_BOTTOM,
        PIN,
        FontId::proportional(24.0 * u),
        acc,
    );
    let t = cx.txt(cx.title, 15.0, tc, 0, INF);
    let s = cx.txt(cx.text, 8.0, tc.gamma_multiply(0.75), 500, INF);
    let th = t.size().y + if cx.text.is_empty() { 0.0 } else { s.size().y };
    let tw = t.size().x.max(s.size().x);
    // the label starts at the offset point, so it never sits on the pin whatever its size
    let b = Rect::from_min_size(
        pos2(cx.c.x, cx.c.y - (th + 12.0 * u) / 2.0),
        vec2(tw + 24.0 * u, th + 12.0 * u),
    );
    match cx.st {
        S::PlBand | S::PlOpen => {
            let band = if cx.st == S::PlBand {
                Rect::from_min_max(pos2(cx.anchor.x.min(b.left()), b.top()), b.max)
            } else {
                b
            };
            cx.p.rect_filled(band, 0.0, fill);
            if cx.st == S::PlOpen {
                cx.p.hline(band.x_range(), band.top(), cx.st(1.5, acc));
                cx.p.hline(band.x_range(), band.bottom(), cx.st(1.5, acc));
            }
        }
        S::PlCard => {
            cx.p.rect_filled(
                b.translate(vec2(0.0, 2.0 * u)),
                6.0 * u,
                Color32::BLACK.gamma_multiply(cx.a * 0.25),
            );
            cx.p.rect_filled(b, 6.0 * u, fill);
        }
        S::PlStacked => {
            let tr = Rect::from_min_size(b.min, t.size() + vec2(16.0, 6.0) * u);
            cx.p.rect_filled(tr, 0.0, acc);
            cx.put(&t, tr.min + vec2(8.0, 3.0) * u);
            if !cx.text.is_empty() {
                let sr = Rect::from_min_size(
                    pos2(tr.left() + 10.0 * u, tr.bottom()),
                    s.size() + vec2(16.0, 6.0) * u,
                );
                cx.p.rect_filled(sr, 0.0, fill);
                cx.put(&s, sr.min + vec2(8.0, 3.0) * u);
            }
            return b;
        }
        S::PlBrackets => {
            cx.p.rect_filled(b, 0.0, fill);
            cx.p.rect_stroke(
                b,
                0.0,
                cx.st(1.0, tc.gamma_multiply(0.3)),
                StrokeKind::Inside,
            );
            cx.brackets(b, 7.0, 1.0, 2.0, acc);
        }
        _ => {
            cx.p.rect_filled(b, 4.0 * u, fill);
        }
    }
    let y = b.center().y - th / 2.0;
    cx.put(&t, pos2(b.left() + 12.0 * u, y));
    cx.put(&s, pos2(b.left() + 12.0 * u, y + t.size().y));
    b
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::CALLOUTS;
    use crate::project::Camera;
    use eframe::egui;

    /// Paints every library preset at `t` on a 1080p frame; returns (shapes drawn, box) per preset.
    fn run(t: f32, edit: impl Fn(&mut Layer)) -> Vec<(usize, Option<Rect>)> {
        shapes(t, edit)
            .into_iter()
            .map(|(s, b)| (s.len(), b))
            .collect()
    }

    /// The shapes (as debug text) and box of every library preset at `t`.
    fn shapes(t: f32, edit: impl Fn(&mut Layer)) -> Vec<(Vec<String>, Option<Rect>)> {
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::theme::fonts());
        let mut res = vec![];
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1920.0, 1080.0));
        for _ in 0..2 {
            res.clear();
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ui| {
                    let view = View::new(
                        &Camera {
                            center: [0.0, 0.0],
                            zoom: 3.0,
                            bearing: 0.0,
                            pitch: 0.0,
                        },
                        [1920.0, 1080.0],
                        false,
                    );
                    for preset in CALLOUTS
                        .iter()
                        .filter(|p| p.style.group() != CalloutGroup::Basic)
                    {
                        let mut l = Layer::new_callout_from(preset, [0.0, 0.0]);
                        edit(&mut l);
                        let id = egui::LayerId::new(
                            egui::Order::Foreground,
                            egui::Id::unique(preset.name),
                        );
                        let painter = ui.ctx().layer_painter(id);
                        let b = paint(&painter, &view, screen, t, &l, None);
                        let n = ui.ctx().graphics_mut(|g| {
                            g.entry(id)
                                .all_entries()
                                .map(|c| format!("{:?}", c.shape))
                                .filter(|s| !s.starts_with("Noop"))
                                .collect()
                        });
                        res.push((n, b));
                    }
                },
            );
            out.textures_delta.clear();
        }
        res
    }

    fn finite(r: Rect) -> bool {
        r.min.x.is_finite() && r.min.y.is_finite() && r.max.x.is_finite() && r.max.y.is_finite()
    }

    #[test]
    fn fixed_pointer_ports_and_anchor_distance_follow_local_coordinates() {
        let bounds = Rect::from_center_size(pos2(100., 100.), vec2(80., 50.));
        for (side, expected) in [
            (PointerSide::Top, bounds.center_top()),
            (PointerSide::Right, bounds.right_center()),
            (PointerSide::Bottom, bounds.center_bottom()),
            (PointerSide::Left, bounds.left_center()),
        ] {
            let (port, normal) = side.port(bounds).unwrap();
            assert_eq!(port, expected);
            assert_eq!(
                Vec2::from(side.offset_at_distance([0.; 2], 40.)),
                normal * -40.
            );
            let tangent = vec2(-normal.y, normal.x);
            for leader in [Leader::Straight, Leader::Elbow, Leader::Diagonal] {
                let close = port + normal * 12. + tangent * 38.;
                let far = bounds.center() - normal * 120. + tangent * 8.;
                for anchor in [close, far] {
                    let points = side.path(anchor, bounds, leader).unwrap();
                    assert_eq!(points[0], anchor);
                    assert_eq!(points.last(), Some(&port));
                    assert!(
                        points.windows(2).all(|leg| (1..16).all(|step| {
                            let point = leg[0].lerp(leg[1], step as f32 / 16.);
                            !bounds.shrink(0.01).contains(point)
                        })),
                        "{side:?} {leader:?} {points:?}"
                    );
                }
            }
        }
        assert_eq!(PointerSide::Auto.port(bounds), None);
        let resized = Vec2::from(PointerSide::Auto.offset_at_distance([3., 4.], 70.));
        assert!((resized - vec2(42., 56.)).length() < 0.001);
    }

    #[test]
    fn every_style_paints_a_finite_box() {
        for (n, b) in run(2.0, |_| {}) {
            let b = b.expect("drawn");
            assert!(
                n > 0 && finite(b) && b.width() > 4.0 && b.height() > 4.0,
                "{n} {b:?}"
            );
        }
    }

    #[test]
    fn empty_texts_still_paint() {
        for (n, b) in run(2.0, |l| {
            if let Layer::Callout {
                title, text, chip, ..
            } = l
            {
                title.clear();
                text.clear();
                chip.clear();
            }
        }) {
            assert!(n > 0 && b.is_some_and(finite));
        }
    }

    #[test]
    fn photo_styles_paint_without_photo() {
        // with no photo every photo style draws the placeholder rather than nothing
        assert!(CALLOUTS.iter().any(|p| p.style.uses().photo));
        assert!(run(2.0, |_| {}).iter().all(|(n, _)| *n > 0));
    }

    #[test]
    fn long_title_box_is_finite() {
        for (_, b) in run(2.0, |l| {
            if let Layer::Callout { title, .. } = l {
                *title =
                    "A very long callout title that goes on and on across the frame ".repeat(3);
            }
        }) {
            assert!(b.is_some_and(finite));
        }
    }

    #[test]
    fn loops_keep_moving_and_stop_at_the_end() {
        // a style with a loop effect draws something different later on, with the entrance long finished
        let (a, b) = (shapes(2.0, |_| {}), shapes(2.37, |_| {}));
        let moving = a.iter().zip(&b).filter(|(x, y)| x.0 != y.0).count();
        assert!(moving >= 20, "only {moving} styles move");
        let still = shapes(2.37, |l| {
            if let Layer::Callout { loop_fx, .. } = l {
                *loop_fx = false;
            }
        });
        let off = shapes(2.0, |l| {
            if let Layer::Callout { loop_fx, .. } = l {
                *loop_fx = false;
            }
        });
        assert_eq!(
            still, off,
            "with the loop off a settled callout holds still"
        );
        assert!(
            run(9.0, |_| {}).iter().all(|(_, b)| b.is_none()),
            "gone after the end"
        );
    }
}
