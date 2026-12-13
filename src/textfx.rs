//! Text FX: preset promo text (a big main line plus smaller lines) with its entrance, drawn the same in the
//! editor and in export. Everything is laid out in the composition's own px around its centre, then rotated.
use crate::anim::ease;
use crate::geo::{View, to_world};
use crate::project::{Ease, Layer, TextFxStyle, TextStyle};
use crate::scene::{out_back, rgba, styled};
use crate::textfx_warp::Plane;
use eframe::egui::{
    Color32, Painter, Pos2, Rect, Shape, Stroke, Vec2, emath::Rot2, epaint::TextShape, pos2, vec2,
};
use std::f32::consts::PI;
use unicode_segmentation::UnicodeSegmentation;

/// Seconds the entrance takes at speed 1, and the fade at the end.
pub const FX_IN: f32 = 0.9;
const FX_OUT: f32 = 0.4;

/// The text's lines, cased; the first one is the main line.
pub fn lines(text: &str, case: crate::project::TextCase) -> Vec<String> {
    text.split(['\n', '|'])
        .map(|l| case.apply(l.trim()))
        .collect()
}

/// Draws in local px around the composition's centre, rotated onto the screen.
struct Pen<'a> {
    painter: &'a Painter,
    o: Pos2,
    rot: Rot2,
    s: f32,
}

impl Pen<'_> {
    fn p(&self, v: Vec2) -> Pos2 {
        self.o + self.rot * v
    }

    /// The same pen turned a further `deg` degrees about local `at`.
    fn turned(&self, at: Vec2, deg: f32) -> Pen<'_> {
        let rot = self.rot * Rot2::from_angle(deg.to_radians());
        Pen {
            painter: self.painter,
            o: self.p(at) - rot * at,
            rot,
            s: self.s,
        }
    }

    fn size(&self, txt: &str, px: f32, st: &TextStyle) -> Vec2 {
        if txt.is_empty() {
            Vec2::ZERO
        } else {
            styled(
                self.painter,
                txt,
                px,
                Color32::WHITE,
                f32::INFINITY,
                st,
                "",
                self.s,
            )
            .0
            .size()
        }
    }

    /// One line centred on local `at`; `curve` bends it along an arc (plus = arch up).
    fn text(&self, at: Vec2, txt: &str, px: f32, col: Color32, st: &TextStyle, curve: f32) {
        if txt.is_empty() || col.a() == 0 {
            return;
        }
        if curve.abs() < 0.01 {
            let (g, fb) = styled(self.painter, txt, px, col, f32::INFINITY, st, "", self.s);
            let tl = self.p(at - g.size() / 2.0);
            if fb {
                self.painter.add(
                    TextShape::new(tl + self.rot * vec2(px * 0.035, 0.0), g.clone(), col)
                        .with_angle(self.rot.angle()),
                );
            }
            self.painter
                .add(TextShape::new(tl, g, col).with_angle(self.rot.angle()));
            return;
        }
        // letter by letter around a circle whose arc length is the line's width
        let glyphs: Vec<_> = txt
            .chars()
            .map(|c| {
                styled(
                    self.painter,
                    &c.to_string(),
                    px,
                    col,
                    f32::INFINITY,
                    st,
                    "",
                    self.s,
                )
            })
            .collect();
        let w: f32 = glyphs.iter().map(|(g, _)| g.size().x).sum();
        let sign = curve.signum();
        let r = w / (curve.abs() * PI).max(1e-3);
        let centre = at + vec2(0.0, sign * r);
        let mut x = -w / 2.0;
        for (g, fb) in glyphs {
            let gw = g.size();
            let th = (x + gw.x / 2.0) / r;
            let c = centre + vec2(r * th.sin(), -sign * r * th.cos());
            let turn = Rot2::from_angle(sign * th);
            let tl = self.p(c - turn * (gw / 2.0));
            let angle = (self.rot * turn).angle();
            if fb {
                self.painter.add(
                    TextShape::new(tl + self.rot * turn * vec2(px * 0.035, 0.0), g.clone(), col)
                        .with_angle(angle),
                );
            }
            self.painter
                .add(TextShape::new(tl, g, col).with_angle(angle));
            x += gw.x;
        }
    }

    /// Rounded box (radius in px) in local coordinates.
    fn round_box(&self, r: Rect, radius: f32, col: Color32) {
        if col.a() == 0 || !r.is_positive() {
            return;
        }
        let rad = radius.min(r.width() / 2.0).min(r.height() / 2.0);
        let mut pts = vec![];
        for (c, a0) in [
            (r.right_bottom() - Vec2::splat(rad), 0.0f32),
            (r.left_bottom() + vec2(rad, -rad), 90.0),
            (r.left_top() + Vec2::splat(rad), 180.0),
            (r.right_top() + vec2(-rad, rad), 270.0),
        ] {
            for k in 0..=6 {
                let a = (a0 + k as f32 * 15.0).to_radians();
                pts.push(self.p(c.to_vec2() + vec2(a.cos(), a.sin()) * rad));
            }
        }
        self.painter
            .add(Shape::convex_polygon(pts, col, Stroke::NONE));
    }

    fn outline_box(&self, r: Rect, w: f32, col: Color32) {
        let pts = [
            r.left_top(),
            r.right_top(),
            r.right_bottom(),
            r.left_bottom(),
        ]
        .map(|q| self.p(q.to_vec2()))
        .to_vec();
        self.painter
            .add(Shape::closed_line(pts, Stroke::new(w, col)));
    }

    fn bar(&self, a: Vec2, b: Vec2, w: f32, col: Color32) {
        self.painter
            .line_segment([self.p(a), self.p(b)], Stroke::new(w, col));
    }
}

/// Shade narrow bands in the glyph mesh before perspective or curvature.
fn metal_fill(
    pen: &Pen<'_>,
    first: egui::layers::ShapeIdx,
    centre: Vec2,
    size: Vec2,
    shades: [[u8; 4]; 3],
    elapsed: f32,
) {
    use crate::surface_clip::{ClipSet, Grid, MAX_VERTICES};

    let bounds = Rect::from_center_size(centre.to_pos2(), size).expand(size.y * 0.16);
    let inverse = pen.rot.inverse();
    let gleam = (elapsed * 0.65).fract() * 1.7 - 0.35;
    let [base, highlight, shadow] = shades.map(|[r, g, b, _]| Color32::from_rgb(r, g, b));
    let highlight_strength = f32::from(shades[1][3]) / 255.;
    let shadow_strength = f32::from(shades[2][3]) / 255.;
    crate::scene::map_composition_meshes(pen.painter, first, false, |mut mesh| {
        for vertex in &mut mesh.vertices {
            vertex.pos = (inverse * (vertex.pos - pen.o)).to_pos2();
        }
        let source = bounds.union(mesh.calc_bounds());
        let mut mesh = ClipSet::grid(Grid {
            bounds: source,
            cols: 12,
            rows: 16,
        })
        .and_then(|grid| {
            grid.clip_map(&mesh, MAX_VERTICES, |_, vertex| {
                let t = ((vertex.pos.y - bounds.top()) / bounds.height()).clamp(0., 1.);
                let x = (vertex.pos.x - bounds.left()) / bounds.width();
                let ridge = (1. - (t - 0.32).abs() * 4.2).max(0.);
                let seam = (1. - (t - 0.59).abs() * 9.).max(0.);
                let streak = (1. - (x + t * 0.27 - gleam).abs() * 11.).max(0.);
                let colour = base
                    .lerp_to_gamma(shadow, seam * 0.8 * shadow_strength)
                    .lerp_to_gamma(
                        highlight,
                        ((ridge * 0.78 + streak * 0.68) * highlight_strength).min(1.),
                    );
                vertex.color = colour.gamma_multiply(f32::from(vertex.color.a()) / 255.);
            })
        })
        .unwrap_or(mesh);
        for vertex in &mut mesh.vertices {
            vertex.pos = pen.p(vertex.pos.to_vec2());
        }
        mesh
    });
}

/// Paints a Text FX layer at time `t`; returns its screen box for clicks.
pub fn paint(painter: &Painter, view: &View, rect: Rect, t: f32, layer: &Layer) -> Option<Rect> {
    paint_timed(painter, view, rect, t, layer, None)
}

pub fn paint_timed(
    painter: &Painter,
    view: &View,
    rect: Rect,
    t: f32,
    layer: &Layer,
    timing: Option<&crate::timing::ClipTiming>,
) -> Option<Rect> {
    Some(compose(painter, view, rect, t, layer, timing, true)?.0)
}

pub(crate) fn warp_plane(
    painter: &Painter,
    view: &View,
    rect: Rect,
    t: f32,
    layer: &Layer,
    timing: Option<&crate::timing::ClipTiming>,
) -> Option<Plane> {
    Some(compose(painter, view, rect, t, layer, timing, false)?.1)
}

fn compose(
    painter: &Painter,
    view: &View,
    rect: Rect,
    t: f32,
    layer: &Layer,
    timing: Option<&crate::timing::ClipTiming>,
    draw: bool,
) -> Option<(Rect, Plane)> {
    let Layer::TextFx {
        style,
        text,
        pos,
        anchor,
        size,
        rotation,
        curve,
        full_curve,
        case,
        color,
        accent,
        shadow,
        text_style,
        speed,
        warp,
        gradient,
        lighting,
        count,
        start,
        end,
        ..
    } = layer
    else {
        return None;
    };
    if t < *start || t > *end {
        return None;
    }
    let s = rect.height() / 1080.0;
    let o = match anchor {
        Some(a) => Pos2::from(view.project(to_world(*a))?) + rect.min.to_vec2(),
        None => rect.min + vec2(pos[0] * rect.width(), pos[1] * rect.height()),
    };
    let len = (end - start).max(0.1);
    let intro = (FX_IN * speed).min(len * 0.45).max(0.05);
    let sample = timing.map(|timing| timing.sample(*start, *end, t, *speed));
    let elapsed = sample.as_ref().map_or(t - start, |sample| sample.elapsed);
    let k = sample.as_ref().map_or_else(
        || ((t - start) / intro).clamp(0.0, 1.0),
        |sample| sample.intro,
    );
    let a = sample.as_ref().map_or_else(
        || ((end - t) / (FX_OUT * speed).min(len * 0.3)).clamp(0.0, 1.0),
        |sample| sample.alpha,
    );
    let mut ls = lines(text, *case);
    if let Some(c) = count {
        ls[0] = c.sample(elapsed);
    }
    let pen = Pen {
        painter,
        o,
        rot: Rot2::from_angle(rotation.to_radians()),
        s,
    };
    let px = size * s;
    let sub_px = px * 0.4;
    let main_c = rgba(*color, a);
    let acc = rgba(*accent, a);
    let shade = rgba(*shadow, a);
    let st = text_style;
    let sub_st = TextStyle {
        weight: 600.min(st.weight),
        ..st.clone()
    };
    let main = ls[0].clone();
    let subs: Vec<String> = ls[1..].iter().filter(|l| !l.is_empty()).cloned().collect();

    // stacked layout: main line, then the small lines, the whole block centred on the anchor
    let pill_style = *style == TextFxStyle::Pills;
    let main_px = if pill_style { px * 0.5 } else { px };
    let line_px = if pill_style { px * 0.42 } else { sub_px };
    let main_sz = pen.size(&main, main_px, st);
    let flap_gap = px * 0.065;
    let flap_text = if *style == TextFxStyle::SplitFlap {
        let glyphs: Vec<_> = main.graphemes(true).take(49).collect();
        if glyphs.len() > 48 {
            vec![main.as_str()]
        } else {
            glyphs
        }
    } else {
        Vec::new()
    };
    let flap_widths: Vec<_> = flap_text
        .iter()
        .map(|unit| pen.size(unit, main_px, st).x + px * 0.15 + flap_gap)
        .collect();
    let flap_width = flap_widths.iter().sum::<f32>();
    let sub_sz: Vec<Vec2> = subs.iter().map(|l| pen.size(l, line_px, &sub_st)).collect();
    let gap = px * if pill_style { 0.22 } else { 0.12 };
    let total = main_sz.y + sub_sz.iter().map(|z| z.y + gap).sum::<f32>();
    let top = -total / 2.0;
    let main_y = top + main_sz.y / 2.0;
    let mut y = top + main_sz.y + gap;
    let sub_y: Vec<f32> = sub_sz
        .iter()
        .map(|z| {
            let c = y + z.y / 2.0;
            y += z.y + gap;
            c
        })
        .collect();
    let width = sub_sz
        .iter()
        .map(|z| z.x)
        .fold(main_sz.x.max(flap_width), f32::max);
    let half = vec2(width.max(px), total.max(px * 0.5)) / 2.0 + Vec2::splat(px * 0.15);
    let legacy_bounds = Rect::from_points(
        &[
            vec2(-half.x, -half.y),
            vec2(half.x, -half.y),
            half,
            vec2(-half.x, half.y),
        ]
        .map(|v| pen.p(v)),
    );
    let projection = warp
        .as_ref()
        .filter(|warp| warp.corners != crate::warp::UNIT)
        .and_then(crate::warp::Warp::projection);
    let bend = *full_curve && curve.abs() >= 0.01;
    // Reserve room for the entrance and curved lettering without scaling the warp with their motion.
    let plane_main = if let Some(counter) = count
        && (bend || projection.is_some() || gradient.is_some() || !draw)
    {
        main_sz
            .max(pen.size(&counter.at(0.), main_px, st))
            .max(pen.size(&counter.at(1.), main_px, st))
    } else {
        main_sz
    };
    let plane_width = width.max(plane_main.x);
    let line_curve = if bend { 0. } else { *curve };
    let arc = plane_width * line_curve.abs() * 0.34;
    let half_width = plane_width.max(px) * 0.5;
    let bend_at = |x: f32| {
        let x = x.abs() / half_width;
        // Continue with the edge tangent so wide tags and outlines stay smoothly connected.
        let offset = if x <= 1. { x * x } else { 2. * x - 1. };
        *curve * half_width * 0.62 * offset
    };
    let mut margin = vec2(px * 0.55, px * 0.95 + arc);
    if *style == TextFxStyle::Stamp {
        margin += vec2(
            plane_main.x * 0.62,
            plane_main.y * 0.7 + plane_main.x * 0.14 + arc * 1.25,
        );
    } else if pill_style {
        margin.x += px * 1.35;
    } else if matches!(style, TextFxStyle::ScriptBold | TextFxStyle::PriceTag) {
        margin.x += plane_main.x * 0.25;
    }
    let plane_half = vec2(plane_width.max(px) / 2. + px * 0.15, half.y);
    let mut source_half = plane_half
        + margin
        + Vec2::splat(
            lighting
                .as_ref()
                .map_or(0., |lighting| lighting.margin() * s),
        );
    if bend {
        source_half.y += bend_at(source_half.x).abs();
    }
    let plane = Plane::new(o, pen.rot, source_half);
    if !draw {
        return Some((legacy_bounds, plane));
    }
    let first = (bend || projection.is_some()).then(|| painter.add(Shape::Noop));
    let fill = gradient
        .as_ref()
        .and_then(|gradient| gradient.frame(pen.p(vec2(0., main_y)), pen.rot, plane_main));
    let lighting = lighting.as_ref().filter(|lighting| lighting.active());
    let metallic = *style == TextFxStyle::BrushedMetal && fill.is_none();
    let foreground = |pen: &Pen<'_>, at, text: &str, px, colour, st: &TextStyle, curve| {
        let glyphs =
            (fill.is_some() || lighting.is_some() || metallic).then(|| painter.add(Shape::Noop));
        pen.text(at, text, px, colour, st, curve);
        if let Some(glyphs) = glyphs {
            if let Some(fill) = &fill {
                fill.paint(painter, glyphs);
            } else if metallic {
                metal_fill(
                    pen,
                    glyphs,
                    at,
                    main_sz,
                    [*color, *accent, *shadow],
                    elapsed,
                );
            }
            if let Some(lighting) = lighting {
                lighting.paint(painter, glyphs, glyphs, pen.rot, s);
            }
        }
    };
    // how far line `i` of `n` has come in when lines enter one after another
    let stagger = |i: usize, n: usize| {
        ease(
            Ease::InOut,
            ((k * (n as f32 + 1.0) - i as f32) / 2.0).clamp(0.0, 1.0),
        )
    };
    let fade = |c: Color32, f: f32| c.gamma_multiply(f.clamp(0.0, 1.0));
    let draw_subs = |col: Color32, f: &dyn Fn(usize) -> (f32, Vec2)| {
        for (i, l) in subs.iter().enumerate() {
            let (alpha, off) = f(i);
            pen.text(
                vec2(0.0, sub_y[i]) + off,
                l,
                sub_px,
                fade(col, alpha),
                &sub_st,
                0.0,
            );
        }
    };
    let white = Color32::WHITE.gamma_multiply(a);
    let n_subs = subs.len() + 1;

    match style {
        TextFxStyle::Headline => {
            let mp = main_px * out_back(k).max(0.01);
            pen.text(
                vec2(px * 0.04, main_y + px * 0.05),
                &main,
                mp,
                fade(shade, k * 0.7),
                st,
                line_curve,
            );
            foreground(&pen, vec2(0.0, main_y), &main, mp, main_c, st, line_curve);
            let bar = main_sz.x * 0.5 * ease(Ease::InOut, ((k - 0.4) / 0.6).clamp(0.0, 1.0));
            let by = top + main_sz.y + gap * 0.4;
            pen.bar(vec2(-bar / 2.0, by), vec2(bar / 2.0, by), px * 0.05, acc);
            draw_subs(white, &|i| (stagger(i + 1, n_subs), Vec2::ZERO));
        }
        TextFxStyle::Stamp => {
            let sc = 1.0 + 1.2 * (1.0 - ease(Ease::Out, k));
            let tilt = pen.turned(vec2(0.0, main_y), -7.0);
            let boxr =
                Rect::from_center_size(pos2(0.0, main_y), main_sz * sc + vec2(px * 0.5, px * 0.25));
            let f = (k * 3.0).min(1.0);
            tilt.outline_box(boxr, px * 0.08 * sc, fade(acc, f));
            foreground(
                &tilt,
                vec2(0.0, main_y),
                &main,
                main_px * sc,
                fade(main_c, f),
                st,
                line_curve,
            );
            draw_subs(white, &|i| (stagger(i + 1, n_subs), Vec2::ZERO));
        }
        TextFxStyle::Neon => {
            let flick = if k < 0.75 && (elapsed * 23.0).sin() > 0.2 {
                0.25
            } else {
                1.0
            };
            for d in 0..8 {
                let v = Vec2::angled(d as f32 * PI / 4.0) * px * 0.05;
                pen.text(
                    vec2(0.0, main_y) + v,
                    &main,
                    main_px,
                    fade(acc, 0.35 * flick),
                    st,
                    line_curve,
                );
            }
            foreground(
                &pen,
                vec2(0.0, main_y),
                &main,
                main_px,
                fade(main_c, flick),
                st,
                line_curve,
            );
            draw_subs(acc, &|i| (stagger(i + 1, n_subs) * flick, Vec2::ZERO));
        }
        TextFxStyle::Gold => {
            let rise = (1.0 - ease(Ease::Out, k)) * px * 0.4;
            pen.text(
                vec2(px * 0.03, main_y + rise + px * 0.04),
                &main,
                main_px,
                fade(shade, k),
                st,
                line_curve,
            );
            foreground(
                &pen,
                vec2(0.0, main_y + rise),
                &main,
                main_px,
                fade(main_c, k),
                st,
                line_curve,
            );
            // a bright band sweeps across the letters on entry and every 3 s after
            let sweep = (elapsed / 3.0).fract() * 1.6 - 0.3;
            let (l, r) = (
                pen.p(vec2(-main_sz.x / 2.0, main_y)),
                pen.p(vec2(main_sz.x / 2.0, main_y)),
            );
            let (x0, x1) = (l.x.min(r.x), l.x.max(r.x));
            let bx = x0 + (x1 - x0) * sweep;
            let clip = Rect::from_x_y_ranges(
                bx - px * 0.35..=bx + px * 0.35,
                painter.clip_rect().y_range(),
            )
            .intersect(painter.clip_rect());
            if clip.is_positive() {
                let shine_painter = painter.with_clip_rect(clip);
                let shine = Pen {
                    painter: &shine_painter,
                    o,
                    rot: pen.rot,
                    s,
                };
                shine.text(
                    vec2(0.0, main_y + rise),
                    &main,
                    main_px,
                    fade(acc, k),
                    st,
                    line_curve,
                );
            }
            let script = TextStyle {
                italic: true,
                ..sub_st.clone()
            };
            for (i, l) in subs.iter().enumerate() {
                pen.text(
                    vec2(0.0, sub_y[i]),
                    l,
                    sub_px,
                    fade(main_c, stagger(i + 1, n_subs)),
                    &script,
                    0.0,
                );
            }
        }
        TextFxStyle::Block3D => {
            let rise = (1.0 - ease(Ease::Out, k)) * px * 0.8;
            for d in (1..=10).rev() {
                pen.text(
                    vec2(d as f32, d as f32) * px * 0.012 + vec2(0.0, main_y + rise),
                    &main,
                    main_px,
                    fade(shade, k),
                    st,
                    line_curve,
                );
            }
            foreground(
                &pen,
                vec2(0.0, main_y + rise),
                &main,
                main_px,
                fade(main_c, k),
                st,
                line_curve,
            );
            draw_subs(acc, &|i| (stagger(i + 1, n_subs), Vec2::ZERO));
        }
        TextFxStyle::Ticker => {
            let band =
                Rect::from_center_size(pos2(0.0, main_y), main_sz + vec2(px * 0.6, px * 0.2));
            let grow = ease(Ease::InOut, (k / 0.6).min(1.0));
            pen.round_box(
                Rect::from_min_size(band.min, vec2(band.width() * grow, band.height())),
                px * 0.06,
                acc,
            );
            foreground(
                &pen,
                vec2(0.0, main_y),
                &main,
                main_px,
                fade(main_c, (k - 0.45) / 0.4),
                st,
                line_curve,
            );
            draw_subs(white, &|i| (stagger(i + 2, n_subs + 1), Vec2::ZERO));
        }
        TextFxStyle::Pills => {
            let all: Vec<(&String, f32, Vec2)> = std::iter::once((&main, main_y, main_sz))
                .chain(
                    subs.iter()
                        .enumerate()
                        .map(|(i, l)| (l, sub_y[i], sub_sz[i])),
                )
                .collect();
            for (i, (l, ly, sz)) in all.iter().enumerate() {
                let f = stagger(i, all.len());
                let ox = -(1.0 - f) * px * 1.5;
                let fpx = if i == 0 { main_px } else { line_px };
                pen.round_box(
                    Rect::from_center_size(pos2(ox, *ly), *sz + vec2(fpx, fpx * 0.45)),
                    fpx,
                    fade(acc, f),
                );
                if i == 0 {
                    foreground(&pen, vec2(ox, *ly), l, fpx, fade(main_c, f), st, 0.);
                } else {
                    pen.text(vec2(ox, *ly), l, fpx, fade(main_c, f), &sub_st, 0.);
                }
            }
        }
        TextFxStyle::ScriptBold => {
            let rise = (1.0 - ease(Ease::Out, k)) * px * 0.5;
            pen.text(
                vec2(px * 0.04, main_y + rise + px * 0.05),
                &main,
                main_px,
                fade(shade, k * 0.6),
                st,
                line_curve,
            );
            foreground(
                &pen,
                vec2(0.0, main_y + rise),
                &main,
                main_px,
                fade(main_c, k),
                st,
                line_curve,
            );
            // the first small line is a tilted script over the main line's top left; the rest sit below
            let script = TextStyle {
                italic: true,
                weight: 400,
                ..st.clone()
            };
            if let Some(first) = subs.first() {
                let f = ((k - 0.4) / 0.6).clamp(0.0, 1.0);
                let at = vec2(-main_sz.x * 0.25, main_y - main_sz.y * 0.55);
                pen.turned(at, -6.0)
                    .text(at, first, px * 0.45, fade(acc, f), &script, 0.0);
            }
            for (i, l) in subs.iter().enumerate().skip(1) {
                pen.text(
                    vec2(0.0, sub_y[i - 1]),
                    l,
                    sub_px,
                    fade(white, stagger(i + 1, n_subs)),
                    &sub_st,
                    0.0,
                );
            }
        }
        TextFxStyle::PriceTag => {
            let rise = (1.0 - ease(Ease::Out, k)) * px * 0.6;
            pen.text(
                vec2(px * 0.05, main_y + rise + px * 0.05),
                &main,
                main_px,
                fade(acc, k),
                st,
                line_curve,
            );
            foreground(
                &pen,
                vec2(0.0, main_y + rise),
                &main,
                main_px,
                fade(main_c, k),
                st,
                line_curve,
            );
            for (i, l) in subs.iter().enumerate() {
                let f = stagger(i + 1, n_subs);
                let c = vec2(main_sz.x * 0.2, sub_y[i]);
                if i == 0 {
                    pen.round_box(
                        Rect::from_center_size(
                            c.to_pos2(),
                            sub_sz[i] + vec2(sub_px * 0.9, sub_px * 0.4),
                        ),
                        sub_px * 0.25,
                        fade(acc, f),
                    );
                }
                pen.text(c, l, sub_px, fade(white, f), &sub_st, 0.0);
            }
        }
        TextFxStyle::SlideUp => {
            let f0 = stagger(0, n_subs);
            foreground(
                &pen,
                vec2(0.0, main_y + (1.0 - f0) * px * 0.6),
                &main,
                main_px,
                fade(main_c, f0),
                st,
                line_curve,
            );
            let ul = main_sz.x * ease(Ease::InOut, ((k - 0.3) / 0.7).clamp(0.0, 1.0));
            let uy = top + main_sz.y + gap * 0.35;
            pen.bar(
                vec2(-main_sz.x / 2.0, uy),
                vec2(-main_sz.x / 2.0 + ul, uy),
                px * 0.06,
                acc,
            );
            draw_subs(white, &|i| {
                let f = stagger(i + 1, n_subs);
                (f, vec2(0.0, (1.0 - f) * px * 0.4))
            });
        }
        TextFxStyle::Typewriter => {
            let all: Vec<&String> = std::iter::once(&main).chain(subs.iter()).collect();
            let total_chars: usize = all.iter().map(|l| l.chars().count()).sum();
            let mut left = (k * total_chars as f32).ceil() as usize;
            for (i, l) in all.iter().enumerate() {
                let n = l.chars().count();
                let shown: String = l.chars().take(left).collect();
                left = left.saturating_sub(n);
                let (lp, lst, ly, full) = if i == 0 {
                    (main_px, st, main_y, main_sz)
                } else {
                    (sub_px, &sub_st, sub_y[i - 1], sub_sz[i - 1])
                };
                // letters stay where the full line puts them, so the line doesn't slide while typing
                let part = pen.size(&shown, lp, lst);
                let at = vec2(-full.x / 2.0 + part.x / 2.0, ly);
                if i == 0 {
                    foreground(&pen, at, &shown, lp, main_c, lst, 0.);
                } else {
                    pen.text(at, &shown, lp, white, lst, 0.);
                }
                let last = i == all.len() - 1;
                if shown.chars().count() < n || last {
                    if (elapsed * 2.5).fract() < 0.6 {
                        let cx = -full.x / 2.0 + part.x + lp * 0.08;
                        pen.bar(
                            vec2(cx, ly - full.y * 0.4),
                            vec2(cx, ly + full.y * 0.4),
                            lp * 0.07,
                            acc,
                        );
                    }
                    break;
                }
            }
        }
        TextFxStyle::Glitch => {
            let tick = (elapsed * 24.0) as u32;
            let burst = k < 1.0 || (elapsed % 2.2) < 0.15;
            let amp = if burst {
                px * 0.06 * (1.2 - k * 0.6)
            } else {
                0.0
            };
            let j = |c: u32| {
                vec2(
                    crate::region::rnd(tick, c) - 0.5,
                    crate::region::rnd(tick, c + 7) - 0.5,
                ) * 2.0
                    * amp
            };
            let f = (k * 2.0).min(1.0);
            pen.text(
                vec2(0.0, main_y) + j(1) - vec2(amp, 0.0),
                &main,
                main_px,
                fade(acc, f * 0.8),
                st,
                line_curve,
            );
            pen.text(
                vec2(0.0, main_y) + j(2) + vec2(amp, 0.0),
                &main,
                main_px,
                fade(shade, f * 0.8),
                st,
                line_curve,
            );
            foreground(
                &pen,
                vec2(0.0, main_y) + j(3) * 0.3,
                &main,
                main_px,
                fade(main_c, f),
                st,
                line_curve,
            );
            draw_subs(white, &|i| (stagger(i + 1, n_subs), Vec2::ZERO));
        }
        TextFxStyle::BrushedMetal => {
            let settle = ease(Ease::Out, k);
            let at = vec2(0., main_y + (1. - settle) * px * 0.28);
            pen.text(
                at + vec2(px * 0.04, px * 0.07),
                &main,
                main_px,
                fade(shade, settle),
                st,
                line_curve,
            );
            foreground(
                &pen,
                at,
                &main,
                main_px,
                fade(main_c, settle),
                st,
                line_curve,
            );
            let half_bar = main_sz.x * 0.5 * settle;
            let y = main_y + main_sz.y * 0.46;
            pen.bar(
                vec2(-half_bar, y),
                vec2(half_bar, y),
                px * 0.028,
                fade(acc, settle),
            );
            draw_subs(white, &|i| (stagger(i + 1, n_subs), Vec2::ZERO));
        }
        TextFxStyle::Marquee => {
            let on = (k * 1.9).min(1.);
            let frame =
                Rect::from_center_size(pos2(0., main_y), main_sz + vec2(px * 0.8, px * 0.26));
            pen.round_box(frame, px * 0.17, fade(shade, on));
            let lamp_count = ((frame.width() / (px * 0.24)).ceil() as usize).clamp(5, 24);
            for i in 0..lamp_count {
                let u = (i as f32 + 0.5) / lamp_count as f32;
                let x = frame.left() + frame.width() * u;
                let intensity = 0.66 + 0.34 * (elapsed * 8. - u * 12.).cos();
                let light = fade(acc, on * intensity);
                for y in [frame.top() + px * 0.085, frame.bottom() - px * 0.085] {
                    painter.circle_filled(pen.p(vec2(x, y)), px * 0.024, light);
                }
            }
            foreground(
                &pen,
                vec2(0., main_y),
                &main,
                main_px,
                fade(main_c, (k * 2. - 0.3).clamp(0., 1.)),
                st,
                line_curve,
            );
            draw_subs(acc, &|i| (stagger(i + 1, n_subs), Vec2::ZERO));
        }
        TextFxStyle::OffsetPrint => {
            let misalign = px * (0.05 + (1. - k).powi(2) * 0.22);
            let at = vec2(0., main_y);
            pen.text(
                at + vec2(-misalign, px * 0.045),
                &main,
                main_px,
                fade(acc, k),
                st,
                line_curve,
            );
            pen.text(
                at + vec2(misalign, -px * 0.035),
                &main,
                main_px,
                fade(shade, k),
                st,
                line_curve,
            );
            foreground(&pen, at, &main, main_px, fade(main_c, k), st, line_curve);
            let gap = main_sz.x * 0.5 + px * 0.22;
            for x in [-gap, gap] {
                pen.bar(
                    vec2(x - px * 0.075, main_y),
                    vec2(x + px * 0.075, main_y),
                    px * 0.02,
                    fade(acc, k),
                );
                pen.bar(
                    vec2(x, main_y - px * 0.075),
                    vec2(x, main_y + px * 0.075),
                    px * 0.02,
                    fade(shade, k),
                );
            }
            draw_subs(white, &|i| (stagger(i + 1, n_subs), Vec2::ZERO));
        }
        TextFxStyle::Pennant => {
            let grow = ease(Ease::InOut, (k * 1.5).min(1.));
            let band = Rect::from_center_size(
                pos2(0., main_y),
                vec2((main_sz.x + px * 0.64) * grow, main_sz.y * 0.95),
            );
            if band.is_positive() {
                for edge in [-band.right(), band.right()] {
                    let tip = edge + edge.signum() * px * 0.33 * grow;
                    let tail = [
                        vec2(edge, band.top()),
                        vec2(tip, main_y),
                        vec2(edge, band.bottom()),
                    ];
                    let mut points = tail.map(|p| pen.p(p));
                    if edge < 0. {
                        points.reverse();
                    }
                    painter.add(Shape::convex_polygon(
                        points.to_vec(),
                        fade(shade, grow),
                        Stroke::NONE,
                    ));
                }
                pen.round_box(band, px * 0.045, fade(acc, grow));
            }
            let settle = ((k - 0.28) * 2.2).clamp(0., 1.);
            foreground(
                &pen,
                vec2(0., main_y),
                &main,
                main_px,
                fade(main_c, settle),
                st,
                line_curve,
            );
            draw_subs(white, &|i| (stagger(i + 1, n_subs), Vec2::ZERO));
        }
        TextFxStyle::SplitFlap => {
            let mut edge = -flap_width * 0.5;
            for (i, (unit, width)) in flap_text.iter().zip(flap_widths).enumerate() {
                let flip = (k * 1.65 - i as f32 / flap_text.len() as f32 * 0.65).clamp(0., 1.);
                let cx = edge + (width - flap_gap) * 0.5;
                edge += width;
                if unit.trim().is_empty() {
                    continue;
                }
                let scale = 0.25 + 0.75 * (flip * PI).cos().abs();
                let height = main_sz.y * scale;
                let card = Rect::from_center_size(pos2(cx, main_y), vec2(width - flap_gap, height));
                pen.round_box(card, px * 0.075, shade);
                if flip > 0.5 {
                    let at = vec2(cx, main_y);
                    let glyphs = (flip < 1.).then(|| painter.add(Shape::Noop));
                    foreground(
                        &pen,
                        at,
                        unit,
                        main_px,
                        fade(main_c, (flip - 0.5) * 2.),
                        st,
                        0.,
                    );
                    if let Some(glyphs) = glyphs {
                        let origin = pen.p(at);
                        crate::scene::map_composition_meshes(painter, glyphs, false, |mut mesh| {
                            for vertex in &mut mesh.vertices {
                                let local = pen.rot.inverse() * (vertex.pos - origin);
                                vertex.pos = origin + pen.rot * vec2(local.x, local.y * scale);
                            }
                            mesh
                        });
                    }
                }
                let seam = vec2(px * 0.04, 0.);
                let left = card.left_center().to_vec2() + seam;
                let right = card.right_center().to_vec2() - seam;
                pen.bar(
                    left,
                    right,
                    px * 0.022,
                    fade(acc, (0.24 + flip * 0.35).min(1.)),
                );
            }
            draw_subs(acc, &|i| (stagger(i + 1, n_subs), Vec2::ZERO));
        }
    }
    let bounds = match (first, bend, projection.as_ref()) {
        (Some(first), true, projection) => {
            let visible = plane.paint_mapped(painter, first, projection, pen.rot, |mut point| {
                point.y += bend_at(point.x);
                point
            });
            if !visible.is_positive() {
                return None;
            }
            visible
        }
        (Some(first), false, Some(projection)) => {
            let visible = plane.paint(painter, first, projection, pen.rot);
            plane.hit_bounds(projection, half).union(visible)
        }
        _ => legacy_bounds,
    };
    Some((bounds, plane))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::{CountUp, TEXT_FX, TextCase};

    #[test]
    fn saved_text_perspective_moves_glyphs_and_the_click_bounds() {
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::theme::fonts());
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(800., 600.));
        let camera = crate::project::Camera {
            center: [96.2, 16.8],
            zoom: 8.,
            bearing: 0.,
            pitch: 0.,
        };
        let view = View::new(&camera, [800., 600.], false);
        let preset = TEXT_FX
            .iter()
            .find(|preset| preset.style == TextFxStyle::Gold)
            .unwrap();
        let unwarped = Layer::new_text_fx(preset, [0.5, 0.5]);
        let mut saved = serde_json::to_value(&unwarped).unwrap();
        saved["warp"] = serde_json::json!({
            "corners": [[0.35, 0.1], [1.35, 0.24], [1.35, 0.9], [0.35, 1.1]],
            "locked": [true, false, false, false]
        });
        let warped: Layer = serde_json::from_value(saved).unwrap();
        let render = |layer: &Layer| {
            let mut bounds = None;
            let mut output = ctx.run_ui(Default::default(), |ui| {
                bounds = paint(ui.painter(), &view, rect, 1.25, layer);
            });
            output.textures_delta.clear();
            (bounds.unwrap(), output.shapes)
        };
        let plain = render(&unwarped);
        let skewed = render(&warped);
        assert!(skewed.0.center().x > plain.0.center().x + 15.);
        assert_ne!(plain.1, skewed.1);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("text-perspective.omv.json");
        crate::project::save(
            &crate::project::Project {
                layers: vec![warped],
                ..Default::default()
            },
            &path,
        )
        .unwrap();
        let reopened = crate::project::load(&path).unwrap();
        assert_eq!(skewed, render(&reopened.layers[0]));
    }

    #[test]
    fn fitted_gold_and_glitch_use_the_same_normalized_loop_phase() {
        let ctx = eframe::egui::Context::default();
        ctx.set_fonts(crate::theme::fonts());
        let view = View::new(
            &crate::project::Camera {
                center: [0.0, 0.0],
                zoom: 8.0,
                bearing: 0.0,
                pitch: 0.0,
            },
            [800.0, 600.0],
            false,
        );
        for (style, time) in [(TextFxStyle::Gold, 2.0), (TextFxStyle::Glitch, 1.125)] {
            let preset = TEXT_FX.iter().find(|preset| preset.style == style).unwrap();
            let mut layer = Layer::new_text_fx(preset, [0.5, 0.5]);
            crate::timeline::set_span(&mut layer, 0.0, 4.0);
            let timing = crate::timing::ClipTiming::default();
            let mut first = ctx.run_ui(Default::default(), |ui| {
                paint_timed(
                    ui.painter(),
                    &view,
                    Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0)),
                    time,
                    &layer,
                    Some(&timing),
                );
            });
            first.textures_delta.clear();
            crate::timeline::set_span(&mut layer, 0.0, 8.0);
            let mut second = ctx.run_ui(Default::default(), |ui| {
                paint_timed(
                    ui.painter(),
                    &view,
                    Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0)),
                    time * 2.0,
                    &layer,
                    Some(&timing),
                );
            });
            second.textures_delta.clear();
            assert!(
                first.shapes == second.shapes,
                "{style:?} loop phase changed with clip length"
            );
        }
    }

    #[test]
    fn lines_split_and_case() {
        assert_eq!(
            lines("Big deal|small print\nthird", TextCase::Upper),
            ["BIG DEAL", "SMALL PRINT", "THIRD"]
        );
        assert_eq!(lines("grand opening", TextCase::Title), ["Grand Opening"]);
    }

    #[test]
    fn count_formats_with_separators_and_decimals() {
        let c = CountUp {
            from: 0.0,
            to: 1_234_567.0,
            dur: 2.0,
            decimals: 0,
            prefix: "$".into(),
            suffix: String::new(),
            thousands: true,
        };
        assert_eq!(
            (c.at(0.0), c.at(1.0)),
            ("$0".to_string(), "$1,234,567".to_string())
        );
        let d = CountUp {
            from: 0.0,
            to: 18.5,
            decimals: 1,
            prefix: String::new(),
            suffix: "%".into(),
            thousands: false,
            ..c
        };
        assert_eq!(d.at(1.0), "18.5%");
    }

    #[test]
    fn every_preset_paints_rotated_curved_and_counting() {
        let ctx = eframe::egui::Context::default();
        ctx.set_fonts(crate::theme::fonts());
        let view = View::new(
            &crate::project::Camera {
                center: [0.0, 0.0],
                zoom: 3.0,
                bearing: 0.0,
                pitch: 0.0,
            },
            [800.0, 600.0],
            false,
        );
        for p in &TEXT_FX {
            for t in [0.3, 2.0, 4.9] {
                let mut l = Layer::new_text_fx(p, [0.5, 0.5]);
                if let Layer::TextFx {
                    rotation,
                    curve,
                    count,
                    ..
                } = &mut l
                {
                    (*rotation, *curve) = (12.0, 0.4);
                    *count = Some(CountUp {
                        from: 0.0,
                        to: 100.0,
                        dur: 2.0,
                        decimals: 0,
                        prefix: String::new(),
                        suffix: "%".into(),
                        thousands: true,
                    });
                }
                let mut hit = None;
                let mut out = ctx.run_ui(Default::default(), |ui| {
                    hit = paint(
                        ui.painter(),
                        &view,
                        Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0)),
                        t,
                        &l,
                    )
                });
                out.textures_delta.clear();
                assert!(
                    hit.is_some_and(|b| b.contains(pos2(400.0, 300.0))),
                    "{} at {t}",
                    p.name
                );
                assert!(!out.shapes.is_empty(), "{} at {t} drew nothing", p.name);
            }
        }
    }
}
