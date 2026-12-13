//! Drawn line types for the line tool: highway, railway, footpath and pipeline, each built from the
//! line's own colour and width along its visible path.
use crate::project::LineKind;
use egui::{Color32, Pos2, Rect, Shape, Stroke, Vec2, vec2};

/// Most marks one patterned line draws per frame; a backstop, since `visible_runs` already limits
/// the path to the view.
const MAX_MARKS: usize = 50_000;

/// Points every `spacing` px along `pts`, starting `shift` px in, with the unit direction there.
pub(crate) fn along(pts: &[Pos2], spacing: f32, shift: f32) -> Vec<(Pos2, Vec2)> {
    let mut out = vec![];
    if !(spacing > 0.5 && shift.is_finite()) {
        return out;
    }
    let mut next = shift.rem_euclid(spacing);
    let mut walked = 0.0;
    for seg in pts.windows(2) {
        let (a, b) = (seg[0], seg[1]);
        let len = (b - a).length();
        if !(len >= 1e-4 && len.is_finite()) {
            continue;
        }
        let dir = (b - a) / len;
        while next <= walked + len {
            if out.len() >= MAX_MARKS {
                return out;
            }
            out.push((a + dir * (next - walked), dir));
            next += spacing;
        }
        walked += len;
    }
    out
}

/// Index along the whole line of the first mark `along` places, so alternating marks keep their
/// side when only part of the line is drawn.
fn first_index(spacing: f32, shift: f32) -> i64 {
    ((shift.rem_euclid(spacing) - shift) / spacing).round() as i64
}

/// Where segment `a`-`b` is inside `r`, as a parameter range (Liang-Barsky).
fn clip_segment(a: Pos2, b: Pos2, r: Rect) -> Option<(f32, f32)> {
    let d = b - a;
    let (mut t0, mut t1) = (0.0f32, 1.0f32);
    for (p, q) in [
        (-d.x, a.x - r.min.x),
        (d.x, r.max.x - a.x),
        (-d.y, a.y - r.min.y),
        (d.y, r.max.y - a.y),
    ] {
        if p == 0.0 {
            if q < 0.0 {
                return None;
            }
        } else if p < 0.0 {
            t0 = t0.max(q / p);
        } else {
            t1 = t1.min(q / p);
        }
    }
    (t0 <= t1).then_some((t0, t1))
}

/// The parts of `pts` inside `view`, each with how far along `pts` it starts, so a pattern drawn
/// on a part with `shift - start` keeps its phase. A long line seen close up would otherwise place
/// marks along its whole off-screen length every frame.
pub(crate) fn visible_runs(pts: &[Pos2], view: Rect) -> Vec<(Vec<Pos2>, f32)> {
    let mut runs = vec![];
    let mut run: Vec<Pos2> = vec![];
    let (mut start, mut walked) = (0.0, 0.0);
    let mut flush = |run: &mut Vec<Pos2>, start: f32| {
        if run.len() >= 2 {
            runs.push((std::mem::take(run), start));
        }
        run.clear();
    };
    for seg in pts.windows(2) {
        let (a, b) = (seg[0], seg[1]);
        let len = (b - a).length();
        if !len.is_finite() {
            flush(&mut run, start);
            continue;
        }
        match clip_segment(a, b, view) {
            Some((t0, t1)) => {
                if run.is_empty() || t0 > 0.0 {
                    flush(&mut run, start);
                    start = walked + len * t0;
                    run.push(a + (b - a) * t0);
                }
                run.push(a + (b - a) * t1);
                if t1 < 1.0 {
                    flush(&mut run, start);
                }
            }
            None => flush(&mut run, start),
        }
        walked += len;
    }
    flush(&mut run, start);
    runs
}

/// `pts` moved `d` px to the left of travel (y down), joints along the averaged normal.
fn offset(pts: &[Pos2], d: f32) -> Vec<Pos2> {
    let normal = |a: Pos2, b: Pos2| {
        let v = (b - a).normalized();
        vec2(v.y, -v.x)
    };
    (0..pts.len())
        .map(|i| {
            let before = (i > 0).then(|| normal(pts[i - 1], pts[i]));
            let after = (i + 1 < pts.len()).then(|| normal(pts[i], pts[i + 1]));
            let n = match (before, after) {
                (Some(a), Some(b)) if (a + b).length() > 0.1 => (a + b).normalized(),
                (Some(a), _) | (None, Some(a)) => a,
                _ => Vec2::ZERO,
            };
            let n = if n.x.is_finite() && n.y.is_finite() { n } else { Vec2::ZERO };
            pts[i] + n * d
        })
        .collect()
}

fn ellipse(center: Pos2, dir: Vec2, long: f32, wide: f32, c: Color32) -> Shape {
    let side = vec2(dir.y, -dir.x);
    let pts = (0..14)
        .map(|k| {
            let (s, co) = (k as f32 / 14.0 * std::f32::consts::TAU).sin_cos();
            center + dir * (co * long * 0.5) + side * (s * wide * 0.5)
        })
        .collect();
    Shape::convex_polygon(pts, c, Stroke::NONE)
}

fn shade(c: Color32, k: f32) -> Color32 {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    let f = |v: u8| (v as f32 * k).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgba_unmultiplied(f(r), f(g), f(b), a)
}

fn lighten(c: Color32, k: f32) -> Color32 {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    let f = |v: u8| (v as f32 + (255.0 - v as f32) * k).round() as u8;
    Color32::from_rgba_unmultiplied(f(r), f(g), f(b), a)
}

/// Shapes for `kind` along `pts` at `w` px wide in `c`; `shift` slides the marks (flow).
/// Normal lines are drawn by the caller.
pub(crate) fn shapes(kind: LineKind, pts: &[Pos2], w: f32, c: Color32, shift: f32) -> Vec<Shape> {
    let mut out = vec![];
    if pts.len() < 2 || w <= 0.0 {
        return out;
    }
    let line = |p: Vec<Pos2>, width: f32, col: Color32| Shape::line(p, Stroke::new(width, col));
    match kind {
        LineKind::Normal => {}
        LineKind::Dotted => {
            for (point, _) in along(pts, (w * 2.5).max(1.0), shift) {
                out.push(Shape::circle_filled(point, w * 0.5, c));
            }
        }
        LineKind::Highway => {
            out.push(line(pts.to_vec(), w, c));
            // centre dashes contrast with the road colour
            let [r, g, b, a] = c.to_srgba_unmultiplied();
            let light = 0.299 * r as f32 + 0.587 * g as f32 + 0.114 * b as f32 > 150.0;
            let mark = if light {
                Color32::from_rgba_unmultiplied(40, 40, 40, a)
            } else {
                Color32::from_rgba_unmultiplied(255, 255, 255, a)
            };
            out.extend(Shape::dashed_line_with_offset(
                pts,
                Stroke::new((w * 0.12).max(1.0), mark),
                &[w * 0.9],
                &[w * 0.7],
                // egui starts the first dash `offset` px in and draws none past the end
                shift.rem_euclid(w * 1.6),
            ));
        }
        LineKind::Railway => {
            let half = w * 0.55;
            for (p, d) in along(pts, w * 0.7, shift) {
                let n = vec2(d.y, -d.x);
                out.push(Shape::line_segment(
                    [p - n * half, p + n * half],
                    Stroke::new((w * 0.22).max(1.0), c),
                ));
            }
            for side in [-1.0, 1.0] {
                out.push(line(offset(pts, side * w * 0.3), (w * 0.14).max(1.0), c));
            }
        }
        LineKind::Footpath => {
            let first = first_index(w * 1.1, shift);
            for (i, (p, d)) in along(pts, w * 1.1, shift).into_iter().enumerate() {
                let n = vec2(d.y, -d.x);
                let side = if (first + i as i64).rem_euclid(2) == 0 { -1.0 } else { 1.0 };
                let foot = p + n * side * w * 0.3;
                out.push(ellipse(foot + d * w * 0.12, d, w * 0.6, w * 0.3, c));
                out.push(ellipse(foot - d * w * 0.3, d, w * 0.26, w * 0.24, c));
            }
        }
        LineKind::Parallel => {
            for side in [-1.0, 1.0] {
                out.push(line(offset(pts, side * w * 0.35), (w * 0.2).max(1.0), c));
            }
        }
        LineKind::Bordered => {
            out.push(line(pts.to_vec(), w, c));
            for side in [-1.0, 1.0] {
                // light grey edges, fading with the line
                let edge = Color32::from_rgba_unmultiplied(210, 210, 210, c.a());
                out.push(line(offset(pts, side * w * 0.5), (w * 0.15).max(1.0), edge));
            }
        }
        LineKind::Pipeline => {
            out.push(line(pts.to_vec(), w, c));
            for side in [-1.0, 1.0] {
                out.push(line(offset(pts, side * w * 0.38), w * 0.24, shade(c, 0.65)));
            }
            out.push(line(offset(pts, w * 0.15), w * 0.18, lighten(c, 0.45)));
            for (p, d) in along(pts, w * 6.0, shift + w * 3.0) {
                out.push(Shape::line_segment(
                    [p - d * w * 0.25, p + d * w * 0.25],
                    Stroke::new(w * 1.3, shade(c, 0.75)),
                ));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::pos2;

    fn colour(s: &Shape) -> Option<Color32> {
        match s {
            Shape::LineSegment { stroke, .. } => Some(stroke.color),
            Shape::Path(p) if p.fill != Color32::TRANSPARENT => Some(p.fill),
            Shape::Path(p) => match p.stroke.color {
                egui::epaint::ColorMode::Solid(c) => Some(c),
                _ => None,
            },
            _ => None,
        }
    }

    #[test]
    fn marks_are_spaced_along_the_path_and_round_corners() {
        let straight = along(&[pos2(0., 0.), pos2(100., 0.)], 25.0, 0.0);
        let xs: Vec<f32> = straight.iter().map(|(p, _)| p.x).collect();
        assert_eq!(xs, vec![0., 25., 50., 75., 100.]);
        assert!(straight.iter().all(|(_, d)| *d == vec2(1., 0.)));
        let bent = along(&[pos2(0., 0.), pos2(10., 0.), pos2(10., 10.)], 5.0, 0.0);
        assert_eq!(bent.len(), 5);
        assert_eq!(bent[4], (pos2(10., 10.), vec2(0., 1.)));
        // a shift slides the marks forward
        assert_eq!(along(&[pos2(0., 0.), pos2(10., 0.)], 4.0, 1.0)[0].0, pos2(1., 0.));
    }

    #[test]
    fn dotted_lines_use_round_marks_spaced_by_width() {
        let pts = [pos2(0., 0.), pos2(25., 0.)];
        let dots = shapes(LineKind::Dotted, &pts, 4., Color32::WHITE, 0.);
        assert_eq!(dots.len(), 3);
        assert!(matches!(&dots[1], Shape::Circle(dot)
            if dot.center == pos2(10., 0.) && dot.radius == 2.));
    }

    #[test]
    fn each_line_type_draws_in_the_line_colour() {
        let pts = [pos2(0., 50.), pos2(200., 50.)];
        let c = Color32::from_rgb(200, 40, 40);
        for kind in [
            LineKind::Highway,
            LineKind::Railway,
            LineKind::Footpath,
            LineKind::Pipeline,
            LineKind::Parallel,
            LineKind::Bordered,
        ] {
            let s = shapes(kind, &pts, 20.0, c, 0.0);
            assert!(s.iter().any(|s| colour(s) == Some(c)), "{kind:?} uses the line colour");
        }
        assert!(shapes(LineKind::Normal, &pts, 20.0, c, 0.0).is_empty());
    }

    #[test]
    fn railway_has_sleepers_and_footprints_alternate_sides() {
        let pts = [pos2(0., 50.), pos2(140., 50.)];
        let rail = shapes(LineKind::Railway, &pts, 20.0, Color32::WHITE, 0.0);
        let sleepers = rail.iter().filter(|s| matches!(s, Shape::LineSegment { .. })).count();
        assert_eq!(sleepers, 11, "one sleeper every 14 px over 140 px");
        let steps = shapes(LineKind::Footpath, &pts, 20.0, Color32::WHITE, 0.0);
        let soles: Vec<f32> = steps
            .iter()
            .step_by(2)
            .filter_map(|s| match s {
                Shape::Path(p) => Some(p.points.iter().map(|q| q.y).sum::<f32>() / p.points.len() as f32),
                _ => None,
            })
            .collect();
        assert!(soles.len() >= 6);
        assert!(soles.windows(2).all(|w| (w[0] - 50.0).signum() != (w[1] - 50.0).signum()));
    }

    #[test]
    fn parallel_lines_and_bordered_line_sit_either_side_of_the_path() {
        let pts = [pos2(0., 50.), pos2(100., 50.)];
        let ys = |s: &[Shape]| -> Vec<f32> {
            s.iter()
                .filter_map(|s| match s {
                    Shape::Path(p) => Some(p.points[0].y),
                    _ => None,
                })
                .collect()
        };
        let c = Color32::from_rgb(200, 100, 50);
        let two = shapes(LineKind::Parallel, &pts, 20.0, c, 0.0);
        assert_eq!(ys(&two), vec![57.0, 43.0], "two lines, one each side");
        let edged = shapes(LineKind::Bordered, &pts, 20.0, c, 0.0);
        assert_eq!(ys(&edged), vec![50.0, 60.0, 40.0], "body, then a border on each side");
        let grey = Some(Color32::from_rgb(210, 210, 210));
        assert_eq!((colour(&edged[1]), colour(&edged[2])), (grey, grey), "light grey borders");
    }

    #[test]
    fn highway_centre_line_contrasts_with_the_road() {
        let pts = [pos2(0., 0.), pos2(100., 0.)];
        let dash = |road: Color32| colour(&shapes(LineKind::Highway, &pts, 20.0, road, 0.0)[1]);
        assert_eq!(dash(Color32::from_rgb(30, 30, 30)), Some(Color32::WHITE));
        assert_eq!(dash(Color32::from_rgb(240, 240, 240)), Some(Color32::from_rgb(40, 40, 40)));
    }

    #[test]
    fn long_lines_only_pattern_the_part_in_view_and_keep_their_phase() {
        let view = Rect::from_min_size(pos2(0., 0.), vec2(100., 100.));
        // a 10-million-px line crossing a 100 px view
        let pts = [pos2(-5e6, 50.), pos2(5e6, 50.)];
        let runs = visible_runs(&pts, view);
        assert_eq!(runs.len(), 1);
        let (run, from) = &runs[0];
        assert_eq!((run[0], run[1], *from), (pos2(0., 50.), pos2(100., 50.), 5e6));
        // the clipped marks land where the whole line's marks do
        let marks = along(run, 7.0, 3.0 - from);
        assert!(!marks.is_empty() && marks.len() <= 15);
        for (p, _) in &marks {
            let on_whole = (p.x + 5e6 - 3.0).rem_euclid(7.0);
            assert!(on_whole < 0.05 || on_whole > 6.95, "{p:?}");
        }
        // feet alternate by position on the whole line
        assert_eq!(first_index(2.0, 0.0), 0);
        assert_eq!(first_index(2.0, -3.0).rem_euclid(2), 0, "mark at 1 is the second-but-one from -3");
        // off-view and non-finite paths draw nothing, and nothing loops forever
        assert!(visible_runs(&[pos2(-50., -50.), pos2(-10., -60.)], view).is_empty());
        assert!(visible_runs(&[pos2(0., 0.), pos2(f32::INFINITY, 0.)], view).is_empty());
        assert!(along(&[pos2(0., 0.), pos2(1e9, 0.)], 1.0, 0.0).len() <= MAX_MARKS);
        assert!(along(&[pos2(0., 0.), pos2(10., 0.)], 1.0, f32::NAN).is_empty());
        // a path leaving and re-entering the view gives two parts
        let zig = [pos2(10., 10.), pos2(10., 500.), pos2(90., 500.), pos2(90., 10.)];
        assert_eq!(visible_runs(&zig, view).len(), 2);
    }
}
