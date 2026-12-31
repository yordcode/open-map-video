//! Hand-drawn area layer: pure polygon geometry, the shape builders the editor uses, and `paint_region`.
use crate::anim::ease;
use crate::geo::{LonLat, View, prefix, to_world};
use crate::project::{ExitFx, Placement, Region, RegionFx};
use crate::region_aura;
use crate::scene::rgba;
use eframe::egui::{
    Color32, Mesh, Painter, Pos2, Rect, Shape, Stroke, TextureId, Vec2,
    epaint::{Vertex, WHITE_UV},
};
use i_overlay::{
    core::{fill_rule::FillRule, overlay_rule::OverlayRule},
    float::single::SingleFloatOverlay,
};
use std::f32::consts::{PI, TAU};

mod exit;

fn flat(p: &[Pos2]) -> Vec<f64> {
    p.iter().flat_map(|p| [p.x as f64, p.y as f64]).collect()
}

/// Triangle indices into `poly`; empty for fewer than 3 points or a degenerate outline.
pub fn triangulate(poly: &[Pos2]) -> Vec<u32> {
    if poly.len() < 3 {
        return vec![];
    }
    earcutr::earcut(&flat(poly), &[], 2)
        .map(|v| v.into_iter().map(|i| i as u32).collect())
        .unwrap_or_default()
}

pub fn triangulate_with_holes(poly: &[Pos2], holes: &[Vec<Pos2>]) -> (Vec<Pos2>, Vec<u32>) {
    if holes.is_empty() {
        return (poly.to_vec(), triangulate(poly));
    }
    let mut vertices = poly.to_vec();
    let mut starts = vec![];
    for hole in holes.iter().filter(|hole| hole.len() >= 3) {
        starts.push(vertices.len());
        vertices.extend_from_slice(hole);
    }
    let indices = earcutr::earcut(&flat(&vertices), &starts, 2)
        .map(|indices| indices.into_iter().map(|i| i as u32).collect())
        .unwrap_or_default();
    (vertices, indices)
}

pub(crate) const REVEAL_SIDES: usize = 36;

pub fn clip_mesh_circle(
    vertices: Vec<Pos2>,
    indices: Vec<u32>,
    center: Pos2,
    radius: f32,
) -> (Vec<Pos2>, Vec<u32>) {
    if radius <= 0.0 {
        return (vec![], vec![]);
    }
    let circle: Vec<Pos2> = (0..REVEAL_SIDES)
        .map(|i| center + Vec2::angled(TAU * i as f32 / REVEAL_SIDES as f32) * radius)
        .collect();
    let mut out = vec![];
    let mut triangles = vec![];
    let cross = |a: Vec2, b: Vec2| a.x * b.y - a.y * b.x;
    for triangle in indices.as_chunks::<3>().0.iter() {
        let mut polygon: Vec<Pos2> = triangle.iter().map(|i| vertices[*i as usize]).collect();
        for i in 0..circle.len() {
            let (a, b) = (circle[i], circle[(i + 1) % circle.len()]);
            let edge = b - a;
            let mut clipped = vec![];
            for j in 0..polygon.len() {
                let (p, q) = (polygon[j], polygon[(j + 1) % polygon.len()]);
                let (dp, dq) = (cross(edge, p - a), cross(edge, q - a));
                if dp >= 0.0 {
                    clipped.push(p);
                }
                if (dp >= 0.0) != (dq >= 0.0) {
                    clipped.push(p.lerp(q, dp / (dp - dq)));
                }
            }
            polygon = clipped;
            if polygon.len() < 3 {
                break;
            }
        }
        if polygon.len() >= 3 {
            let first = out.len() as u32;
            out.extend_from_slice(&polygon);
            for i in 1..polygon.len() - 1 {
                triangles.extend_from_slice(&[first, first + i as u32, first + i as u32 + 1]);
            }
        }
    }
    (out, triangles)
}

/// Area-weighted centroid; the vertex mean when the area is zero.
pub fn centroid(poly: &[Pos2]) -> Pos2 {
    let (mut a, mut cx, mut cy) = (0.0f64, 0.0f64, 0.0f64);
    for (p, q) in poly.iter().zip(poly.iter().cycle().skip(1)) {
        let cross = p.x as f64 * q.y as f64 - q.x as f64 * p.y as f64;
        a += cross;
        cx += (p.x as f64 + q.x as f64) * cross;
        cy += (p.y as f64 + q.y as f64) * cross;
    }
    if a.abs() < 1e-12 {
        let n = poly.len().max(1) as f32;
        return Pos2::new(
            poly.iter().map(|p| p.x).sum::<f32>() / n,
            poly.iter().map(|p| p.y).sum::<f32>() / n,
        );
    }
    Pos2::new((cx / (3.0 * a)) as f32, (cy / (3.0 * a)) as f32)
}

pub fn scale_about(poly: &[Pos2], c: Pos2, s: f32) -> Vec<Pos2> {
    poly.iter().map(|p| c + (*p - c) * s).collect()
}

/// Parallel lines `spacing` apart at `angle` radians, shifted by `offset` along their normal, clipped to the
/// polygon by even-odd scanline crossings.
#[cfg(test)]
pub fn hatch(poly: &[Pos2], spacing: f32, angle: f32, offset: f32) -> Vec<[Pos2; 2]> {
    hatch_with_holes(poly, &[], spacing, angle, offset, None)
}

fn hatch_with_holes(
    poly: &[Pos2],
    holes: &[Vec<Pos2>],
    spacing: f32,
    angle: f32,
    offset: f32,
    clip: Option<Rect>,
) -> Vec<[Pos2; 2]> {
    if poly.len() < 3 || spacing <= 0.0 {
        return vec![];
    }
    let (d, n) = (Vec2::angled(angle), Vec2::angled(angle + PI / 2.0));
    let rings: Vec<&[Pos2]> = std::iter::once(poly)
        .chain(holes.iter().map(Vec::as_slice))
        .collect();
    let bounds = |points: &[Pos2]| {
        points
            .iter()
            .map(|p| n.dot(p.to_vec2()))
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), value| {
                (lo.min(value), hi.max(value))
            })
    };
    let (mut lo, mut hi) = bounds(poly);
    if let Some(clip) = clip {
        let (min, max) = bounds(&[
            clip.left_top(),
            clip.right_top(),
            clip.right_bottom(),
            clip.left_bottom(),
        ]);
        lo = lo.max(min);
        hi = hi.min(max);
    }
    let mut out = vec![];
    let mut k = ((lo - offset) / spacing).ceil();
    while offset + k * spacing <= hi {
        let c = offset + k * spacing;
        let mut hits = vec![];
        for ring in &rings {
            for (i, a) in ring.iter().enumerate() {
                let b = ring[(i + 1) % ring.len()];
                let (u, v) = (n.dot(a.to_vec2()), n.dot(b.to_vec2()));
                if (u <= c) != (v <= c) {
                    let p = a.lerp(b, (c - u) / (v - u));
                    hits.push((d.dot(p.to_vec2()), p));
                }
            }
        }
        hits.sort_by(|a, b| a.0.total_cmp(&b.0));
        out.extend(hits.as_chunks::<2>().0.iter().map(|h| [h[0].1, h[1].1]));
        k += 1.0;
    }
    out
}

pub struct Phase {
    /// 0..1 over `effect_dur` from `start`
    pub enter: f32,
    /// 0..1 over `exit_dur` ending at `end`
    pub exit: f32,
    /// seconds since `start`
    pub age: f32,
    started: bool,
}

pub(crate) fn uses_independent_entrance(r: &Region) -> bool {
    r.controls.active_aura(r.effect).is_some()
        || r.controls.active_neon(r.effect).is_some()
        || r.controls.active_sweep(r.effect).is_some()
        || r.controls.active_ripple(r.effect).is_some()
        || r.controls.active_hatch(r.effect).is_some()
        || r.controls.active_motes(r.effect).is_some()
        || r.controls.active_sparks(r.effect).is_some()
        || r.card_timing().is_some()
        || crate::region_fill::active(r).is_some()
}

pub fn phase(r: &Region, t: f32) -> Phase {
    let lin = |from: f32, dur: f32| {
        if dur <= 0.0 {
            (t >= from) as u8 as f32
        } else {
            ((t - from) / dur).clamp(0.0, 1.0)
        }
    };
    let delay = if r.controls.active_burning_edge(r.effect).is_some() {
        0.
    } else {
        r.controls.delay
    };
    let (mut age, mut enter) = crate::region_block::Style::of(r.effect, &r.controls).map_or_else(
        || (t - r.start - delay, lin(r.start + delay, r.effect_dur)),
        |block| block.rise().timeline(t - r.start),
    );
    if let Some(extrusion) = crate::region_extrude::active(r) {
        (age, enter) = extrusion.timeline(r, t - r.start);
    }
    if uses_independent_entrance(r) {
        (age, enter) = (t - r.start, 1.);
    }
    Phase {
        enter,
        exit: lin(r.end - r.exit_dur, r.exit_dur),
        age: age.max(0.0),
        started: age >= 0.0,
    }
}

pub fn rect_points(a: Pos2, b: Pos2) -> Vec<Pos2> {
    let r = Rect::from_two_pos(a, b);
    vec![
        r.left_top(),
        r.right_top(),
        r.right_bottom(),
        r.left_bottom(),
    ]
}

/// Side is the longer drag axis; the square grows in the drag's direction.
pub fn square_points(a: Pos2, b: Pos2) -> Vec<Pos2> {
    let d = b - a;
    let side = d.x.abs().max(d.y.abs());
    let c = a + Vec2::new(
        if d.x < 0.0 { -side } else { side },
        if d.y < 0.0 { -side } else { side },
    );
    rect_points(a, c)
}

pub fn circle_points(c: Pos2, edge: Pos2, n: usize) -> Vec<Pos2> {
    let r = (edge - c).length();
    (0..n)
        .map(|i| c + Vec2::angled(TAU * i as f32 / n as f32) * r)
        .collect()
}

/// Ramer-Douglas-Peucker; the endpoints stay. Iterative, so a track of any length cannot
/// overflow the stack.
pub fn simplify(pts: &[Pos2], eps: f32) -> Vec<Pos2> {
    simplify_within(pts, eps, usize::MAX).unwrap_or_default()
}

/// `simplify`, giving up (None) as soon as more than `max` points would be kept, which bounds the
/// cost of a pass whose tolerance is too fine for the budget.
pub fn simplify_within(pts: &[Pos2], eps: f32, max: usize) -> Option<Vec<Pos2>> {
    if pts.len() < 3 {
        return (pts.len() <= max).then(|| pts.to_vec());
    }
    let mut count = 2;
    let mut keep = vec![false; pts.len()];
    (keep[0], keep[pts.len() - 1]) = (true, true);
    let mut spans = vec![(0, pts.len() - 1)];
    while let Some((first, last)) = spans.pop() {
        if last <= first + 1 {
            continue;
        }
        let (a, b) = (pts[first], pts[last]);
        let ab = b - a;
        let dist = |p: Pos2| {
            if ab.length_sq() == 0.0 {
                (p - a).length()
            } else {
                ((p - a).x * ab.y - (p - a).y * ab.x).abs() / ab.length()
            }
        };
        let (i, far) = (first + 1..last)
            .map(|i| (i, dist(pts[i])))
            .fold((first, 0.0), |m, x| if x.1 > m.1 { x } else { m });
        if far > eps {
            keep[i] = true;
            count += 1;
            if count > max {
                return None;
            }
            spans.push((first, i));
            spans.push((i, last));
        }
    }
    Some(pts.iter().zip(keep).filter(|(_, k)| *k).map(|(p, _)| *p).collect())
}

/// `n` points along the cubic, excluding `p0`; the last is `p1`.
pub fn bezier(p0: Pos2, c0: Pos2, c1: Pos2, p1: Pos2, n: usize) -> Vec<Pos2> {
    (1..=n)
        .map(|i| {
            let t = i as f32 / n as f32;
            let u = 1.0 - t;
            (p0.to_vec2() * (u * u * u)
                + c0.to_vec2() * (3.0 * u * u * t)
                + c1.to_vec2() * (3.0 * u * t * t)
                + p1.to_vec2() * (t * t * t))
                .to_pos2()
        })
        .collect()
}

pub(crate) fn add_mesh(painter: &Painter, pts: &[Pos2], indices: Vec<u32>, color: Color32) {
    let vertices = pts
        .iter()
        .map(|p| Vertex {
            pos: *p,
            uv: WHITE_UV,
            color,
        })
        .collect();
    painter.add(Shape::mesh(Mesh {
        vertices,
        indices,
        ..Default::default()
    }));
}

fn fill_mesh(painter: &Painter, pts: &[Pos2], color: Color32) {
    let indices = triangulate(pts);
    if color.a() > 0 && !indices.is_empty() {
        add_mesh(painter, pts, indices, color);
    }
}

/// Black over the whole frame except the region.
fn mask_mesh_all(
    painter: &Painter,
    rect: Rect,
    regions: &[(Vec<Pos2>, Vec<Vec<Pos2>>)],
    color: Color32,
) {
    let frame = vec![
        rect.left_top(),
        rect.right_top(),
        rect.right_bottom(),
        rect.left_bottom(),
    ];
    let outlines: Vec<Vec<Pos2>> = regions.iter().map(|(outer, _)| outer.clone()).collect();
    let (vertices, indices) = triangulate_with_holes(&frame, &outlines);
    add_mesh(painter, &vertices, indices, color);
    // A hole in a highlighted region belongs to the dimmed background.
    for (_, holes) in regions {
        for hole in holes {
            fill_mesh(painter, hole, color);
        }
    }
}

fn mask_clipped_regions<'a>(
    painter: &Painter,
    rect: Rect,
    regions: impl Iterator<Item = (&'a [Pos2], &'a [Vec<Pos2>])>,
    scale: f32,
    color: Color32,
) {
    let frame = world(&[
        rect.left_top(),
        rect.right_top(),
        rect.right_bottom(),
        rect.left_bottom(),
    ]);
    let outlines: Vec<_> = regions
        .flat_map(|(outer, holes)| {
            let center = centroid(outer);
            std::iter::once(outer)
                .chain(holes.iter().map(Vec::as_slice))
                .enumerate()
                .map(move |(index, ring)| {
                    let mut ring = world(&scale_about(ring, center, scale));
                    let area = ring
                        .iter()
                        .zip(ring.iter().cycle().skip(1))
                        .map(|(a, b)| a[0] * b[1] - a[1] * b[0])
                        .sum::<f64>();
                    if (area > 0.) != (index == 0) {
                        ring.reverse();
                    }
                    ring
                })
        })
        .collect();
    for piece in frame.overlay_as::<i64>(&outlines, OverlayRule::Difference, FillRule::NonZero) {
        let mut rings = piece.into_iter().map(pos);
        if let Some(outer) = rings.next() {
            let (vertices, indices) = triangulate_with_holes(&outer, &rings.collect::<Vec<_>>());
            add_mesh(painter, &vertices, indices, color);
        }
    }
}

pub(crate) fn world(p: &[Pos2]) -> Vec<[f64; 2]> {
    p.iter().map(|p| [p.x as f64, p.y as f64]).collect()
}

fn closed(poly: &[Pos2]) -> Vec<Pos2> {
    let mut v = poly.to_vec();
    v.push(poly[0]);
    v
}

fn pos(w: Vec<[f64; 2]>) -> Vec<Pos2> {
    w.into_iter()
        .map(|p| Pos2::new(p[0] as f32, p[1] as f32))
        .collect()
}

/// The first `frac` of the closed outline, as a line.
pub(crate) fn stroke_path(
    painter: &Painter,
    path: &[Pos2],
    frac: f32,
    stroke: Stroke,
    dashed: bool,
    s: f32,
) {
    if frac <= 0.0 || stroke.color.a() == 0 {
        return;
    }
    let mut line = if frac >= 1.0 {
        path.to_vec()
    } else {
        pos(prefix(&world(path), frac as f64))
    };
    // Small islands can project to a single pixel. Never stroke zero-length edges.
    line.dedup();
    if line.len() < 2 {
        return;
    }
    if dashed {
        painter.extend(Shape::dashed_line(&line, stroke, 12.0 * s, 8.0 * s));
        return;
    }
    // The repeated first point closes the ring. Open strokes limit sharp joins,
    // but a near-exact reversal can still leave the join normal undefined.
    let mut start = 0;
    for (i, edge) in line.windows(3).enumerate() {
        let a = edge[1] - edge[0];
        let b = edge[2] - edge[1];
        if a.dot(b) < 0. && (a.normalized() + b.normalized()).length_sq() < 1e-8 {
            painter.add(Shape::line(line[start..=i + 1].to_vec(), stroke));
            start = i + 1;
        }
    }
    if start > 0 {
        line.drain(..start);
    }
    painter.add(Shape::line(line, stroke));
}

/// The part of the closed outline between fractions `f0` and `f1` of its length.
pub(crate) fn arc(lp: &[[f64; 2]], f0: f64, f1: f64) -> Vec<Pos2> {
    let (p0, p1) = (prefix(lp, f0), prefix(lp, f1));
    if p0.len() == 1 {
        return pos(p1);
    }
    let mut out = vec![*p0.last().unwrap()];
    out.extend_from_slice(&p1[p0.len() - 1..]);
    pos(out)
}

/// Point-in-polygon by ray crossing.
pub(crate) fn inside(p: &[Pos2], q: Pos2) -> bool {
    let mut c = false;
    for i in 0..p.len() {
        let (a, b) = (p[i], p[(i + 1) % p.len()]);
        if (a.y > q.y) != (b.y > q.y) && q.x < a.x + (q.y - a.y) / (b.y - a.y) * (b.x - a.x) {
            c = !c;
        }
    }
    c
}

/// Repeatable 0..1 noise for particle `i`, channel `k`.
pub(crate) fn rnd(i: u32, k: u32) -> f32 {
    let mut h = i.wrapping_mul(0x9E37_79B1) ^ k.wrapping_mul(0x85EB_CA77);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    (h & 0xFFFF) as f32 / 65535.0
}

/// Point `f` (0..1) of the way round a closed outline.
fn along(lp: &[[f64; 2]], f: f32) -> Pos2 {
    *pos(prefix(lp, f as f64)).last().unwrap()
}

pub(crate) fn along_paths(paths: &[(f32, Vec<[f64; 2]>)], mut distance: f32) -> Option<Pos2> {
    for (length, path) in paths {
        if distance <= *length {
            return Some(along(path, distance / length));
        }
        distance -= length;
    }
    paths.last().map(|(_, path)| along(path, 1.))
}

/// Area of a lon/lat polygon in km², on a local flat projection (fine at region scale).
pub fn area_km2(pts: &[LonLat]) -> f64 {
    if pts.len() < 3 {
        return 0.0;
    }
    let lat0 = (pts.iter().map(|p| p[1]).sum::<f64>() / pts.len() as f64).to_radians();
    let mut previous = pts[0][0];
    let xy: Vec<(f64, f64)> = pts
        .iter()
        .map(|p| {
            let lon = p[0] + 360.0 * ((previous - p[0]) / 360.0).round();
            previous = lon;
            (lon * 111.32 * lat0.cos(), p[1] * 110.57)
        })
        .collect();
    (0..xy.len())
        .map(|i| {
            let (a, b) = (xy[i], xy[(i + 1) % xy.len()]);
            a.0 * b.1 - b.0 * a.1
        })
        .sum::<f64>()
        .abs()
        / 2.0
}

pub fn region_area_km2(region: &Region) -> f64 {
    region
        .polygons()
        .map(|(outer, holes)| {
            (area_km2(outer) - holes.iter().map(|hole| area_km2(hole)).sum::<f64>()).max(0.0)
        })
        .sum()
}

/// Paint the side walls from farthest to nearest.
fn walls(painter: &Painter, path: &[Pos2], h: f32, color: Color32) {
    let mut edges: Vec<_> = path.windows(2).map(|edge| (edge[0], edge[1])).collect();
    edges.sort_by(|a, b| (a.0.y + a.1.y).total_cmp(&(b.0.y + b.1.y)));
    let up = Vec2::new(0.0, -h);
    for (a, b) in edges {
        // walls facing sideways read darker than walls facing the viewer
        let d = (b - a).normalized();
        let shade = 0.55 + 0.3 * d.x.abs();
        let c = Color32::from_rgba_unmultiplied(
            (color.r() as f32 * shade) as u8,
            (color.g() as f32 * shade) as u8,
            (color.b() as f32 * shade) as u8,
            color.a(),
        );
        add_mesh(painter, &[a, b, b + up, a + up], vec![0, 1, 2, 0, 2, 3], c);
    }
}

/// The photo inside the polygon, scaled to cover its bounding box.
fn image_fill(
    painter: &Painter,
    poly: &[Pos2],
    holes: &[Vec<Pos2>],
    img: (TextureId, Vec2),
    tint: Color32,
    reveal: Option<(Pos2, f32)>,
    placement: Option<&crate::region_photo::Mapping>,
) -> bool {
    let (vertices, indices) = triangulate_with_holes(poly, holes);
    let (vertices, indices) = if let Some((center, radius)) = reveal {
        clip_mesh_circle(vertices, indices, center, radius)
    } else {
        (vertices, indices)
    };
    if indices.is_empty() || tint.a() == 0 {
        return true;
    }
    if let Some(placement) = placement {
        let vertices = vertices
            .into_iter()
            .map(|pos| Vertex {
                pos,
                uv: Pos2::ZERO,
                color: tint,
            })
            .collect();
        let Some(mesh) = placement.place(
            Mesh {
                vertices,
                indices,
                texture_id: img.0,
            },
            img.1,
        ) else {
            return false;
        };
        if !mesh.indices.is_empty() {
            painter.add(Shape::mesh(mesh));
        }
        return true;
    }
    let bb = Rect::from_points(poly);
    let shown = img.1 * (bb.width() / img.1.x.max(1.0)).max(bb.height() / img.1.y.max(1.0));
    let origin = bb.center() - shown / 2.0;
    let vertices = vertices
        .iter()
        .map(|p| Vertex {
            pos: *p,
            uv: ((*p - origin) / shown).to_pos2(),
            color: tint,
        })
        .collect();
    painter.add(Shape::mesh(Mesh {
        vertices,
        indices,
        texture_id: img.0,
    }));
    true
}

fn fill_beyond_photo(
    painter: &Painter,
    outer: &[Pos2],
    holes: &[Vec<Pos2>],
    photo: &crate::region_photo::Mapping,
    reveal: Option<(Pos2, f32)>,
    color: Color32,
) {
    if color.a() == 0 {
        return;
    }
    let rings = std::iter::once(outer)
        .chain(holes.iter().map(Vec::as_slice))
        .map(world)
        .collect::<Vec<_>>();
    for piece in rings.overlay_as::<i64>(
        &photo.coverage(),
        OverlayRule::Difference,
        FillRule::EvenOdd,
    ) {
        let mut rings = piece.into_iter().map(pos);
        let Some(outer) = rings.next() else { continue };
        let (vertices, indices) = triangulate_with_holes(&outer, &rings.collect::<Vec<_>>());
        let (vertices, indices) = if let Some((center, radius)) = reveal {
            clip_mesh_circle(vertices, indices, center, radius)
        } else {
            (vertices, indices)
        };
        add_mesh(painter, &vertices, indices, color);
    }
}

pub(crate) fn whiten(c: [u8; 4], k: f32) -> [u8; 4] {
    let up = |x: u8| (x as f32 + (255.0 - x as f32) * k) as u8;
    [up(c[0]), up(c[1]), up(c[2]), c[3]]
}

/// `img` is the area's photo as a texture and its size, once loaded.
pub fn paint_region(
    painter: &Painter,
    view: &View,
    rect: Rect,
    r: &Region,
    t: f32,
    img: Option<(TextureId, Vec2)>,
) {
    let clip = std::cell::OnceCell::new();
    paint_map_region(painter, view, rect, r, t, r.border_width, img, &clip);
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_map_region<'a>(
    painter: &Painter,
    view: &'a View,
    rect: Rect,
    r: &Region,
    t: f32,
    border_width: f32,
    img: Option<(TextureId, Vec2)>,
    clip: &std::cell::OnceCell<Option<crate::globe_region::GlobeClip<'a>>>,
) {
    if t < r.start || t > r.end {
        return;
    }
    let mut aura = region_aura::Geometry::default();
    if let Some(clip) = clip.get_or_init(|| crate::globe_region::GlobeClip::new(view)) {
        let parts = clip.project(r, rect);
        if r.placement == Placement::Only && r.controls.outside_opacity > 0. && !parts.is_empty() {
            let ph = phase(r, t);
            let fade = ease(r.controls.ease, ph.enter) * (1. - ph.exit);
            let scale = if r.exit == ExitFx::ZoomOut {
                1. - ph.exit
            } else {
                1.
            };
            mask_clipped_regions(
                painter,
                rect,
                parts
                    .iter()
                    .map(|part| (part.outer.as_slice(), part.holes.as_slice())),
                scale,
                Color32::BLACK.gamma_multiply(r.controls.outside_opacity * fade),
            );
        }
        for part in parts {
            let outlines = part.outlines();
            paint_screen_part(
                painter,
                rect,
                r,
                t,
                border_width,
                img,
                part.outer,
                part.holes,
                part.labels,
                Some(outlines),
                &mut aura,
            );
        }
        paint_aura(painter, rect, r, t, &aura);
        return;
    }
    if r.placement == Placement::Only
        && r.controls.outside_opacity > 0.
        && t >= r.start
        && t <= r.end
    {
        let ph = phase(r, t);
        let fade = ease(r.controls.ease, ph.enter) * (1.0 - ph.exit);
        let mut regions = vec![];
        for (index, (outer, holes)) in r.polygons().enumerate() {
            let outer = if index == 0 {
                crate::geo::smooth_closed(outer, &r.curve)
            } else {
                outer.to_vec()
            };
            let reference = outer.first().map(|p| to_world(*p)[0]);
            let project = |ring: &[LonLat]| {
                view.project_connected(
                    &ring.iter().copied().map(to_world).collect::<Vec<_>>(),
                    reference,
                )
                .into_iter()
                .map(|p| p.map(|s| Pos2::from(s) + rect.min.to_vec2()))
                .collect::<Option<Vec<_>>>()
            };
            if let Some(mut outer) = project(&outer)
                && let Some(mut holes) = holes
                    .iter()
                    .map(|hole| project(hole))
                    .collect::<Option<Vec<_>>>()
            {
                if r.exit == ExitFx::ZoomOut {
                    let c = centroid(&outer);
                    outer = scale_about(&outer, c, 1.0 - ph.exit);
                    for hole in &mut holes {
                        *hole = scale_about(hole, c, 1.0 - ph.exit);
                    }
                }
                regions.push((outer, holes));
            }
        }
        if !regions.is_empty() {
            mask_mesh_all(
                painter,
                rect,
                &regions,
                Color32::BLACK.gamma_multiply(r.controls.outside_opacity * fade),
            );
        }
    }
    paint_part(
        painter,
        view,
        rect,
        r,
        t,
        border_width,
        img,
        (&r.points, &r.holes, &r.curve, true),
        &mut aura,
    );
    for part in &r.parts {
        paint_part(
            painter,
            view,
            rect,
            r,
            t,
            border_width,
            img,
            (&part.points, &part.holes, &[], false),
            &mut aura,
        );
    }
    paint_aura(painter, rect, r, t, &aura);
}

/// Region rings already projected into frame pixels by the footage geometry evaluator.
pub fn paint_screen_region(
    painter: &Painter,
    rect: Rect,
    r: &Region,
    t: f32,
    img: Option<(TextureId, Vec2)>,
) -> bool {
    if t < r.start || t > r.end {
        return true;
    }
    let project = |ring: &[LonLat]| {
        ring.iter()
            .map(|p| Pos2::new(p[0] as f32, p[1] as f32))
            .collect::<Vec<_>>()
    };
    let mut ring_index = 0;
    let parts: Vec<_> = r
        .polygons()
        .enumerate()
        .filter_map(|(i, (outer, holes))| {
            let first = ring_index;
            ring_index += 1 + holes.len();
            (outer.len() >= 3).then(|| {
                (
                    project(outer),
                    holes.iter().map(|h| project(h)).collect::<Vec<_>>(),
                    first,
                    i == 0,
                )
            })
        })
        .collect();
    if r.placement == Placement::Only && r.controls.outside_opacity > 0. && !parts.is_empty() {
        let ph = phase(r, t);
        let fade = ease(r.controls.ease, ph.enter) * (1. - ph.exit);
        let scale = if r.exit == ExitFx::ZoomOut {
            1. - ph.exit
        } else {
            1.
        };
        let color = Color32::BLACK.gamma_multiply(r.controls.outside_opacity * fade);
        if r.footage_cut_edges.is_some() {
            mask_clipped_regions(
                painter,
                rect,
                parts
                    .iter()
                    .map(|(outer, holes, ..)| (outer.as_slice(), holes.as_slice())),
                scale,
                color,
            );
        } else {
            let regions = parts
                .iter()
                .map(|(outer, holes, ..)| {
                    if scale == 1. {
                        return (outer.clone(), holes.clone());
                    }
                    let c = centroid(outer);
                    (
                        scale_about(outer, c, scale),
                        holes
                            .iter()
                            .map(|hole| scale_about(hole, c, scale))
                            .collect(),
                    )
                })
                .collect::<Vec<_>>();
            mask_mesh_all(painter, rect, &regions, color);
        }
    }
    let mut aura = region_aura::Geometry::default();
    for (outer, holes, first, labels) in parts {
        let outlines = r.footage_cut_edges.as_ref().map(|cuts| {
            std::iter::once(&outer)
                .chain(&holes)
                .enumerate()
                .map(|(i, ring)| {
                    crate::globe_region::outline_paths(
                        ring,
                        cuts.get(first + i).map_or(&[], Vec::as_slice),
                    )
                })
                .collect()
        });
        if !paint_screen_part(
            painter,
            rect,
            r,
            t,
            r.border_width,
            img,
            outer,
            holes,
            labels,
            outlines,
            &mut aura,
        ) {
            return false;
        }
    }
    paint_aura(painter, rect, r, t, &aura);
    true
}

#[allow(clippy::too_many_arguments)]
fn paint_part(
    painter: &Painter,
    view: &View,
    rect: Rect,
    r: &Region,
    t: f32,
    border_width: f32,
    img: Option<(TextureId, Vec2)>,
    geometry: (
        &[crate::geo::LonLat],
        &[Vec<crate::geo::LonLat>],
        &[crate::geo::LonLat],
        bool,
    ),
    aura: &mut region_aura::Geometry,
) {
    let (points, hole_points, curve, labels) = geometry;
    if t < r.start || t > r.end || points.len() < 3 {
        return;
    }
    let shape_ll = crate::geo::smooth_closed(points, curve);
    let reference = shape_ll.first().map(|p| to_world(*p)[0]);
    let project = |ring: &[LonLat]| {
        view.project_connected(
            &ring.iter().copied().map(to_world).collect::<Vec<_>>(),
            reference,
        )
        .into_iter()
        .map(|p| p.map(|s| Pos2::from(s) + rect.min.to_vec2()))
        .collect::<Option<Vec<_>>>()
    };
    let Some(pts) = project(&shape_ll) else {
        return;
    };
    let Some(holes) = hole_points
        .iter()
        .map(|hole| project(hole))
        .collect::<Option<Vec<_>>>()
    else {
        return;
    };
    paint_screen_part(
        painter,
        rect,
        r,
        t,
        border_width,
        img,
        pts,
        holes,
        labels,
        None,
        aura,
    );
}

pub(crate) struct FillFrame<'a> {
    pub outer: &'a [Pos2],
    pub holes: &'a [Vec<Pos2>],
    pub rect: Rect,
    pub elapsed: f32,
    pub scale: f32,
    pub alpha: f32,
}

#[allow(clippy::too_many_arguments)]
fn paint_screen_part(
    painter: &Painter,
    rect: Rect,
    r: &Region,
    t: f32,
    border_width: f32,
    img: Option<(TextureId, Vec2)>,
    pts: Vec<Pos2>,
    mut holes: Vec<Vec<Pos2>>,
    labels: bool,
    clipped_outlines: Option<Vec<Vec<Vec<Pos2>>>>,
    aura: &mut region_aura::Geometry,
) -> bool {
    let s = rect.height() / 1080.0;
    let ph = phase(r, t);
    if !ph.started {
        return true;
    }
    let enter = ease(r.controls.ease, ph.enter);
    let x = ph.exit;
    let c = centroid(&pts);
    let width = border_width * s;

    // enter
    let (mut alpha, mut scale, mut frac, mut fill_k) = (1.0f32, 1.0f32, 1.0f32, 1.0f32);
    match r.effect {
        RegionFx::DrawBorder => (frac, fill_k) = (enter, ((enter - 0.7) / 0.3).clamp(0.0, 1.0)),
        RegionFx::Blink if ph.enter < 1.0 => fill_k = 0.5 + 0.5 * (TAU * ph.age * 2.0).cos(),
        RegionFx::FadeIn => alpha = enter,
        RegionFx::FillFromCentre if !r.fill_clipped => scale = enter,
        _ => {}
    }
    // exit
    let enter_frac = frac;
    let enter_alpha = alpha;
    let (mut fill_c, mut text_k) = (r.fill, 1.0f32);
    match r.exit {
        ExitFx::None => {}
        ExitFx::Fade => alpha *= 1.0 - x,
        ExitFx::Erase => (frac, fill_k, text_k) = (frac.min(1.0 - x), fill_k * (1.0 - x), 1.0 - x),
        ExitFx::ZoomOut => (scale, text_k) = (scale * (1.0 - x), 1.0 - x),
        ExitFx::FlashOut => {
            fill_c = whiten(r.fill, (x / 0.4).min(1.0));
            alpha *= 1.0 - ((x - 0.4) / 0.6).clamp(0.0, 1.0);
        }
        ExitFx::BreakApart | ExitFx::ParticleScatter => alpha *= exit::base_opacity(x),
    }
    if scale <= 0.0 || alpha <= 0.0 && !exit::disperses(r.exit, x) {
        return true;
    }
    let mut poly = if scale == 1.0 {
        pts
    } else {
        scale_about(&pts, c, scale)
    };
    let mut photo_placement = crate::region_photo::Mapping::for_region(r);
    if scale != 1.
        && let Some(photo) = &mut photo_placement
    {
        photo.style(|quad| {
            for point in quad {
                *point = c + (*point - c) * scale;
            }
        });
    }

    for hole in &mut holes {
        if scale != 1.0 {
            *hole = scale_about(hole, c, scale);
        }
    }
    // A near-plane cut can leave long edges outside the canvas. Skip off-frame
    // scanlines without moving the hatch or sweep over the visible part.
    let scan_rect = clipped_outlines
        .as_ref()
        .map(|_| rect.expand(s * r.controls.hatch_width.max(2.)));
    let mut outlines = clipped_outlines
        .map(|mut rings| {
            for path in rings.iter_mut().flatten() {
                if scale != 1. {
                    *path = scale_about(path, c, scale);
                }
            }
            rings
        })
        .unwrap_or_else(|| {
            std::iter::once(&poly)
                .chain(&holes)
                .map(|ring| vec![closed(ring)])
                .collect()
        });
    if r.placement == Placement::Lifted {
        let shadow: Vec<Pos2> = poly.iter().map(|p| *p + Vec2::new(4.0, 10.0) * s).collect();
        let shadow_holes: Vec<Vec<Pos2>> = holes
            .iter()
            .map(|hole| hole.iter().map(|p| *p + Vec2::new(4.0, 10.0) * s).collect())
            .collect();
        let (vertices, indices) = triangulate_with_holes(&shadow, &shadow_holes);
        add_mesh(
            painter,
            &vertices,
            indices,
            Color32::BLACK.gamma_multiply(0.35 * alpha),
        );
        poly.iter_mut().for_each(|p| p.y -= 10.0 * s);
        if let Some(photo) = &mut photo_placement {
            photo.style(|quad| {
                for point in quad {
                    point.y -= 10.0 * s;
                }
            });
        }
        for hole in &mut holes {
            hole.iter_mut().for_each(|p| p.y -= 10.0 * s);
        }
        for p in outlines.iter_mut().flatten().flatten() {
            p.y -= 10.0 * s;
        }
    }
    // raised effects: walls first, then the top drawn where the shape now sits
    let solid = matches!(r.effect, RegionFx::Block | RegionFx::ImageBlock);
    let block = crate::region_block::Style::of(r.effect, &r.controls)
        .map(|style| crate::region_block::Frame::new(style, &ph, rect, &poly, &holes, s * scale));
    if let Some(block) = &block {
        block.paint_base(painter, &poly, &holes, &outlines, alpha, frac);
        block.raise(&mut poly);
        if let Some(photo) = &mut photo_placement {
            photo.style(|quad| block.raise(quad));
        }
        for hole in &mut holes {
            block.raise(hole);
        }
        for path in outlines.iter_mut().flatten() {
            block.raise(path);
        }
        let (color, opacity) = block.top();
        fill_c = if r.exit == ExitFx::FlashOut {
            whiten(color, (x / 0.4).min(1.))
        } else {
            color
        };
        fill_k *= opacity;
    }
    let lift = match r.effect {
        RegionFx::Extrude => r.controls.height * s * enter,
        RegionFx::Block | RegionFx::ImageBlock if block.is_none() => {
            r.controls.block_height * s * crate::scene::out_back(ph.enter.min(1.0)).max(0.0)
        }
        _ => 0.0,
    };
    if let Some(extrusion) = crate::region_extrude::active(r) {
        if extrusion.solid_country {
            fill_c[3] = 255;
        }
        extrusion.paint_glow(
            painter,
            r,
            FillFrame {
                outer: &poly,
                holes: &holes,
                rect,
                elapsed: ph.age,
                scale: s,
                alpha: alpha * fill_k,
            },
            &outlines,
            lift,
        );
    }
    if lift > 0.0 {
        let wall_a = if solid {
            1.0
        } else {
            (fill_c[3] as f32 / 255.0).max(0.45)
        };
        for path in outlines.iter_mut().flatten() {
            walls(
                painter,
                path,
                lift,
                rgba([fill_c[0], fill_c[1], fill_c[2], 255], wall_a * alpha),
            );
            for p in path {
                p.y -= lift;
            }
        }
        for hole in &mut holes {
            hole.iter_mut().for_each(|p| p.y -= lift);
        }
        poly.iter_mut().for_each(|p| p.y -= lift);
        if let Some(photo) = &mut photo_placement {
            photo.style(|quad| {
                for point in quad {
                    point.y -= lift;
                }
            });
        }
    }
    if solid && block.is_none() {
        fill_c[3] = 255;
    }
    if exit::disperses(r.exit, x) {
        exit::paint(
            painter,
            &outlines,
            exit::Frame {
                effect: r.exit,
                centre: centroid(&poly),
                progress: x,
                visibility: enter_frac,
                scale: s,
                width,
                colour: r.border,
                opacity: enter_alpha,
            },
        );
        if alpha <= 0.0 {
            return true;
        }
    }
    let centre_fill = crate::region_fill::active(r);
    let reveal_progress = centre_fill.map_or(enter, |fill| fill.progress(r, ph.age));
    let reveal = if r.effect == RegionFx::FillFromCentre && r.fill_clipped && reveal_progress < 1. {
        let centre = centroid(&poly);
        let extent = poly
            .iter()
            .map(|point| point.distance(centre))
            .fold(0., f32::max);
        Some((centre, extent * reveal_progress))
    } else {
        None
    };
    let fill_start = painter.add(Shape::Noop);
    let photo = img.filter(|_| !r.image.is_empty());
    let photo_tint = Color32::WHITE
        .gamma_multiply(fill_k.max(if solid && block.is_none() { 1.0 } else { 0.0 }) * alpha);
    if let Some(im) = photo.filter(|_| r.footage.is_some() && r.footage_feather > 0.0) {
        let backdrop = if r.effect == RegionFx::ImageBlock {
            Color32::TRANSPARENT
        } else {
            rgba(fill_c, fill_k * alpha)
        };
        let Some(composite) =
            crate::region_photo::texture(painter.ctx(), &r.image, backdrop, photo_tint)
        else {
            return false;
        };
        if let Some(placement) = &photo_placement {
            fill_beyond_photo(painter, &poly, &holes, placement, reveal, backdrop);
        }
        if !image_fill(
            painter,
            &poly,
            &holes,
            (composite.id(), im.1),
            Color32::WHITE,
            reveal,
            photo_placement.as_ref(),
        ) {
            return false;
        }
    } else {
        if !(r.effect == RegionFx::ImageBlock && photo.is_some()) {
            let (vertices, indices) = triangulate_with_holes(&poly, &holes);
            let (vertices, indices) = if let Some((center, radius)) = reveal {
                clip_mesh_circle(vertices, indices, center, radius)
            } else {
                (vertices, indices)
            };
            add_mesh(painter, &vertices, indices, rgba(fill_c, fill_k * alpha));
        }
        if let Some(im) = photo
            && !image_fill(
                painter,
                &poly,
                &holes,
                im,
                photo_tint,
                reveal,
                photo_placement.as_ref(),
            )
        {
            return false;
        }
    }
    if let Some(fill) = centre_fill
        && let Some((centre, radius)) = reveal
    {
        fill.paint(
            painter,
            r,
            FillFrame {
                outer: &poly,
                holes: &holes,
                rect,
                elapsed: ph.age,
                scale: s,
                alpha: alpha * fill_k,
            },
            centre,
            radius,
        );
    }
    if r.footage.is_some()
        && r.footage_feather > 0.0
        && !crate::region_feather::apply(
            painter,
            fill_start,
            outlines.iter().flatten(),
            r.footage_feather * s,
        )
    {
        return false;
    }
    if let Some(sweep) = r.controls.active_sweep(r.effect) {
        sweep.paint(
            painter,
            &poly,
            &holes,
            &r.controls,
            crate::region_sweep::Frame {
                elapsed: t - r.start,
                scale: s,
                alpha: alpha * fill_k,
            },
        );
    } else if r.effect == RegionFx::LightSweep {
        // Keep the legacy scanline sweep for projects without the new settings.
        let n = Vec2::angled(r.controls.sweep_angle.to_radians()).rot90();
        let ds: Vec<f32> = poly.iter().map(|p| p.to_vec2().dot(n)).collect();
        let (lo, hi) = (
            ds.iter().copied().fold(f32::MAX, f32::min),
            ds.iter().copied().fold(f32::MIN, f32::max),
        );
        let band = r.controls.sweep_width * s;
        let centre = lo - band
            + (ph.age / r.controls.sweep_seconds).rem_euclid(1.0) * (hi - lo + 2.0 * band);
        for [a, b] in hatch_with_holes(
            &poly,
            &holes,
            2.0 * s,
            r.controls.sweep_angle.to_radians(),
            0.0,
            scan_rect,
        ) {
            let d = (a.lerp(b, 0.5).to_vec2().dot(n) - centre) / band;
            if d.abs() < 2.5 {
                painter.line_segment(
                    [a, b],
                    Stroke::new(
                        2.0 * s,
                        Color32::WHITE
                            .gamma_multiply(r.controls.sweep_brightness * (-d * d).exp() * alpha),
                    ),
                );
            }
        }
    }
    if let Some(motes) = r.controls.active_motes(r.effect) {
        motes.paint(
            painter,
            r,
            FillFrame {
                outer: &poly,
                holes: &holes,
                rect,
                elapsed: ph.age,
                scale: s,
                alpha: alpha * fill_k,
            },
        );
    } else if r.effect == RegionFx::RisingMotes {
        let bb = Rect::from_points(&poly);
        for i in 0..r.controls.mote_count {
            let cyc = (rnd(i, 2) + ph.age * r.controls.mote_speed * (0.12 + 0.2 * rnd(i, 3)))
                .rem_euclid(1.0);
            let p = Pos2::new(
                bb.left() + rnd(i, 1) * bb.width(),
                bb.bottom() - cyc * bb.height(),
            );
            if inside(&poly, p) && !holes.iter().any(|hole| inside(hole, p)) {
                painter.circle_filled(
                    p,
                    (1.2 + 2.0 * rnd(i, 4)) * s * r.controls.mote_size,
                    rgba(whiten(r.border, 0.5), (cyc * PI).sin() * alpha * enter),
                );
            }
        }
    }
    if let Some(hatch) = r.controls.active_hatch(r.effect) {
        hatch.paint(
            painter,
            r,
            FillFrame {
                outer: &poly,
                holes: &holes,
                rect,
                elapsed: ph.age,
                scale: s,
                alpha: alpha * fill_k,
            },
        );
    } else if r.effect == RegionFx::MovingHatch {
        let stroke = Stroke::new(r.controls.hatch_width * s, rgba(r.border, 0.6 * alpha));
        for [a, b] in hatch_with_holes(
            &poly,
            &holes,
            r.controls.hatch_gap * s,
            r.controls.hatch_angle.to_radians(),
            ph.age * r.controls.hatch_speed * s,
            scan_rect,
        ) {
            painter.line_segment([a, b], stroke);
        }
    }
    let outer_paths = &outlines[0];
    let line_c = |path: &[Pos2], k: f32, w: f32, c: [u8; 4], a: f32| {
        let c = if r.footage.is_some() && r.exit == ExitFx::FlashOut {
            whiten(c, (x / 0.4).min(1.0))
        } else {
            c
        };
        let stroke = Stroke::new(w, rgba(c, a * alpha));
        if r.footage.is_some() && r.exit == ExitFx::Erase && x > 0.0 {
            let end = (x + k).min(enter_frac);
            if end > x && path.len() >= 2 {
                let remaining = arc(&world(path), f64::from(x), f64::from(end));
                stroke_path(painter, &remaining, 1.0, stroke, r.dashed, s);
            }
        } else {
            stroke_path(painter, path, k, stroke, r.dashed, s);
        }
    };
    let line = |path: &[Pos2], k: f32, w: f32, a: f32| line_c(path, k, w, r.border, a);
    if let Some(ripple) = r.controls.active_ripple(r.effect) {
        ripple.paint(
            painter,
            r,
            crate::region_ripple::Frame {
                outer: &poly,
                paths: outer_paths,
                centre: c,
                elapsed: t - r.start,
                scale: s,
                alpha: alpha * fill_k,
            },
        );
    } else if r.effect == RegionFx::RippleOut && r.effect_dur > 0.0 {
        for k in 1..=r.controls.ripple_count {
            let f = (ph.age * r.controls.ripple_speed / r.effect_dur
                + (k - 1) as f32 / r.controls.ripple_count as f32)
                .rem_euclid(1.0);
            for path in outer_paths {
                line(
                    &scale_about(path, c, 1.0 + k as f32 * r.controls.ripple_reach * f),
                    1.0,
                    width,
                    (1.0 - f) * 0.6,
                );
            }
        }
    }
    let advanced_aura = r.controls.active_aura(r.effect).is_some();
    if r.effect == RegionFx::Aura && !advanced_aura {
        for (k, a) in [(1.02, 0.25), (1.04, 0.18), (1.06, 0.1), (1.08, 0.05)] {
            let breathe = if r.controls.aura_breathe > 0.0 {
                0.75 + 0.25 * (TAU * ph.age * r.controls.aura_breathe).cos()
            } else {
                1.0
            };
            for path in outer_paths {
                line(
                    &scale_about(
                        path,
                        c,
                        1.0 + (k - 1.0) * r.controls.aura_reach / 0.02 * breathe,
                    ),
                    frac,
                    width * 2.0,
                    a * r.controls.aura_brightness * breathe,
                );
            }
        }
    }
    let advanced_neon = r.controls.active_neon(r.effect);
    let neon_k = if advanced_neon.is_some() {
        0.0
    } else if r.neon {
        1.0
    } else if r.effect == RegionFx::NeonOutline {
        enter
    } else {
        0.0
    };
    for path in outer_paths {
        if !matches!(
            block.as_ref().map(|block| block.style),
            Some(crate::region_block::Style::Outline(_))
        ) {
            line(
                path,
                frac,
                width,
                if r.effect == RegionFx::NeonOutline && !r.neon {
                    enter
                } else {
                    1.0
                },
            );
        }
        if neon_k > 0.0 {
            let nc = r.neon_color.unwrap_or(r.border);
            for (w, a) in [(6.0, 0.1), (4.0, 0.2), (2.0, 0.4), (1.0, 1.0)] {
                line_c(
                    path,
                    frac,
                    width * w,
                    nc,
                    (a * neon_k * r.neon_brightness).min(1.0),
                );
            }
        }
    }
    if !matches!(
        block.as_ref().map(|block| block.style),
        Some(crate::region_block::Style::Outline(_))
    ) {
        for path in outlines.iter().skip(1).flatten() {
            line(path, frac, width, 1.0);
        }
    }
    if let Some(neon) = advanced_neon {
        neon.paint(
            painter,
            &outlines,
            r,
            crate::region_neon::Sample {
                elapsed: t - r.start,
                extent: frac,
                scale: s,
                alpha,
            },
        );
    }
    let fire = r.controls.active_burning_edge(r.effect);
    let needs_perimeter =
        r.border_glow || matches!(r.effect, RegionFx::BurningEdge | RegionFx::Sparks);
    let paths: Vec<_> = outer_paths
        .iter()
        .filter(|_| needs_perimeter)
        .filter_map(|path| {
            let length = path
                .windows(2)
                .map(|edge| edge[0].distance(edge[1]))
                .sum::<f32>();
            (length > 0.).then(|| (length, world(path)))
        })
        .collect();
    let per = paths.iter().map(|(length, _)| length).sum::<f32>();
    if let Some(fire) = fire {
        fire.paint(
            painter,
            &crate::region_burning::Area {
                outer: &poly,
                holes: &holes,
                paths: &paths,
                perimeter: per,
                scale: s,
            },
            t - r.start,
            alpha * fill_k,
        );
    } else if r.effect == RegionFx::BurningEdge && per > 0. {
        let n = ((per * r.controls.fire_density / (12.0 * s)) as u32).clamp(8, 240);
        for i in 0..n {
            let Some(base) = along_paths(&paths, per * (i as f32 + 0.5) / n as f32) else {
                continue;
            };
            let flick = 0.55
                + 0.45
                    * (ph.age * r.controls.fire_flicker * (7.0 + 5.0 * rnd(i, 1)) + i as f32 * 1.7)
                        .sin();
            let h = (8.0 + 10.0 * rnd(i, 2)) * r.controls.fire_height * s * flick * enter;
            let sway = Vec2::new(
                (ph.age * 5.0 + i as f32).sin() * 2.0 * s + r.controls.fire_wind * s,
                0.0,
            );
            let (outer, inner) = r.controls.palette.colors();
            for (k, c) in [(1.0, rgba(outer, 1.0)), (0.55, rgba(inner, 1.0))] {
                let w = 4.5 * s * k;
                painter.add(Shape::convex_polygon(
                    vec![
                        base + Vec2::new(-w, 0.0),
                        base + Vec2::new(w, 0.0),
                        base + sway + Vec2::new(0.0, -h * k),
                    ],
                    c.gamma_multiply(0.85 * alpha),
                    Stroke::NONE,
                ));
            }
        }
        let stroke = Stroke::new(
            width * 1.5,
            rgba(
                if r.controls.palette == crate::region_controls::FirePalette::Original {
                    [255, 140, 40, 255]
                } else {
                    r.controls.palette.colors().0
                },
                alpha,
            ),
        );
        for path in outer_paths {
            stroke_path(painter, path, frac, stroke, false, s);
        }
    }
    if let Some(sparks) = r.controls.active_sparks(r.effect) {
        crate::region_sparks::paint(
            sparks,
            painter,
            r,
            FillFrame {
                outer: &poly,
                holes: &holes,
                rect,
                elapsed: ph.age,
                scale: s,
                alpha: alpha * fill_k,
            },
            crate::region_sparks::Outline {
                paths: &paths,
                length: per,
                centre: c,
            },
        );
    } else if r.effect == RegionFx::Sparks {
        let spark = rgba(
            if r.controls.palette == crate::region_controls::FirePalette::Original {
                whiten(r.border, 0.7)
            } else {
                r.controls.palette.colors().1
            },
            alpha,
        );
        for i in 0..r.controls.spark_count {
            let cyc = (rnd(i, 2) + ph.age * r.controls.spark_speed * (0.6 + 0.6 * rnd(i, 3)))
                .rem_euclid(1.0);
            let from = if r.controls.spark_area {
                let bb = Rect::from_points(&poly);
                let mut from = None;
                for attempt in 0..16 {
                    let p = Pos2::new(
                        bb.left() + rnd(i + attempt * 503, 11) * bb.width(),
                        bb.top() + rnd(i + attempt * 503, 12) * bb.height(),
                    );
                    if inside(&poly, p) && !holes.iter().any(|hole| inside(hole, p)) {
                        from = Some(p);
                        break;
                    }
                }
                let Some(from) = from else {
                    continue;
                };
                from
            } else {
                let Some(from) = along_paths(&paths, per * rnd(i, 1)) else {
                    continue;
                };
                from
            };
            let dir = Vec2::angled(
                (if r.controls.spark_rise {
                    -PI / 2.0
                } else {
                    (from - c).angle()
                }) + (rnd(i, 4) - 0.5) * r.controls.spark_spread,
            );
            let p = from + dir * cyc * (24.0 + 30.0 * rnd(i, 5)) * s * r.controls.spark_reach;
            painter.line_segment(
                [p - dir * r.controls.spark_trail * s, p],
                Stroke::new(
                    r.controls.spark_size * s,
                    spark.gamma_multiply(
                        ((1.0 - cyc) * enter * r.controls.spark_brightness).min(1.0),
                    ),
                ),
            );
        }
    }
    if r.border_glow && frac >= 1.0 && per > 0. && r.controls.glow_opacity > 0. {
        let start = (ph.age / r.controls.glow_seconds).rem_euclid(1.0);
        let end = start + r.controls.glow_length;
        let trail_color = rgba(
            r.glow_color.unwrap_or(whiten(r.border, 0.6)),
            alpha * r.controls.glow_opacity,
        );
        let mut offset = 0.;
        for (length, path) in &paths {
            for (a, b) in [(start, end), (0., end - 1.)] {
                let lo = ((a * per - offset) / length).max(0.);
                let hi = ((b * per - offset) / length).min(1.);
                if hi > lo {
                    let segment = arc(path, f64::from(lo), f64::from(hi));
                    painter.add(Shape::line(
                        segment,
                        Stroke::new(width * r.controls.glow_width, trail_color),
                    ));
                }
            }
            offset += length;
        }
    }
    if labels && r.effect == RegionFx::DataCard {
        let card_enter = r
            .card_timing()
            .map_or(enter, |timing| timing.progress(t - r.start));
        if card_enter > 0. {
            let top = poly.iter().map(|p| p.y).fold(f32::MAX, f32::min);
            crate::region_card::paint(
                painter,
                rect,
                r,
                c,
                top,
                card_enter,
                card_enter * text_k * alpha,
            );
        }
    }
    if labels && !r.text.is_empty() {
        let bounds = Rect::from_points(&poly);
        if advanced_aura {
            aura.labels.push((bounds, alpha * text_k));
        } else {
            crate::region_label::paint(painter, r, bounds, s, alpha * text_k);
        }
    }
    if advanced_aura {
        aura.parts.push(region_aura::Part {
            outer: poly,
            holes,
            outlines,
        });
        aura.visibility = alpha * fill_k;
        aura.fraction = frac;
    }
    true
}

fn paint_aura(painter: &Painter, rect: Rect, r: &Region, t: f32, geometry: &region_aura::Geometry) {
    if let Some(aura) = r.controls.active_aura(r.effect) {
        aura.paint(painter, rect, t - r.start, geometry);
        for &(bounds, alpha) in &geometry.labels {
            crate::region_label::paint(painter, r, bounds, rect.height() / 1080., alpha);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geo::View;
    use crate::geo::fit_bounds;
    use crate::project::{Camera, ExitFx, Layer, Placement, Project, Region, RegionFx};
    use egui::pos2;

    fn check_border(ctx: &egui::Context, mut points: Vec<Pos2>, name: &str, zoom: f64) {
        let mut output = ctx.run_ui(Default::default(), |ui| {
            let stroke = Stroke::new(2., Color32::RED);
            stroke_path(ui.painter(), &closed(&points), 1., stroke, false, 1.);
        });
        output.textures_delta.clear();

        // Check each vertex, including the antialiasing fringe, against the
        // original ring. Sorting keeps the search local even on long coasts.
        points.sort_unstable_by(|a, b| a.x.total_cmp(&b.x));
        let mut vertices = 0;
        for prim in ctx.tessellate(output.shapes, 1.) {
            let egui::epaint::Primitive::Mesh(mesh) = prim.primitive else {
                continue;
            };
            for v in mesh.vertices {
                let start = points.partition_point(|p| p.x < v.pos.x - 4.);
                let near = points[start..]
                    .iter()
                    .take_while(|p| p.x <= v.pos.x + 4.)
                    .any(|p| p.distance_sq(v.pos) <= 16.);
                assert!(near, "{name} zoom {zoom} spike at {:?}", v.pos);
                vertices += 1;
            }
        }
        let collapsed = points.iter().all(|p| *p == points[0]);
        assert_eq!(vertices == 0, collapsed, "{name} zoom {zoom}");
    }

    #[test]
    #[ignore = "exhaustive Myanmar and Thailand border rendering audit"]
    fn bundled_subdivision_borders_stay_on_their_rings() {
        use crate::{boundary_pick::import_region, regional_boundaries};

        let ctx = egui::Context::default();
        let size = [1920., 1080.];
        for iso in ["MMR", "THA"] {
            for level in 0..=regional_boundaries::max_level(iso) {
                let (_, features) = regional_boundaries::load(iso, level).unwrap();
                assert!(!features.is_empty());
                let mut rings = 0;
                for feature in features {
                    let region = import_region(feature).unwrap();
                    let boundaries = region.polygons().flat_map(|(outer, holes)| {
                        std::iter::once(outer).chain(holes.iter().map(Vec::as_slice))
                    });
                    for ring in boundaries {
                        rings += 1;
                        let mut camera = fit_bounds(ring, size, 0.15);
                        for zoom in [3., 5., 8., camera.zoom] {
                            camera.zoom = zoom;
                            let view = View::new(&camera, size, false);
                            let points = ring
                                .iter()
                                .map(|p| Pos2::from(view.project(to_world(*p)).unwrap()))
                                .collect();
                            check_border(&ctx, points, &region.name, zoom);
                        }
                    }
                }
                println!("{iso} ADM{level}: {} areas, {rings} rings", features.len());
            }
        }
    }

    #[test]
    fn sharp_coastline_stroke_stays_near_the_region() {
        let ctx = egui::Context::default();
        let a = pos2(20., 20.);
        let b = pos2(100., 20.);
        check_border(
            &ctx,
            vec![a, b, pos2(21., 20.1), pos2(20., 80.)],
            "inlet",
            1.,
        );
        check_border(&ctx, vec![a, b, b, a], "reversal", 1.);
        check_border(&ctx, vec![a, a, a], "collapsed island", 1.);
    }

    #[test]
    fn effect_delay_and_parameters_roundtrip() {
        let mut r = Region::new("Test".into(), vec![]);
        r.controls.delay = 2.0;
        r.controls.height = 125.0;
        assert_eq!(phase(&r, 1.0).enter, 0.0);
        assert!((phase(&r, 2.6).enter - 0.5).abs() < 1e-5);
        let copy: Region = serde_json::from_str(&serde_json::to_string(&r).unwrap()).unwrap();
        assert_eq!(copy.controls.height, 125.0);
        let mut old = serde_json::to_value(&r).unwrap();
        old.as_object_mut().unwrap().remove("controls");
        let legacy: Region = serde_json::from_value(old).unwrap();
        assert_eq!(legacy.controls.delay, 0.0);
    }
    #[test]
    fn effect_controls_bound_invalid_values() {
        let mut r = Region::new("Test".into(), vec![]);
        r.controls.height = f32::NAN;
        r.controls.ripple_count = u32::MAX;
        r.controls.hatch_gap = 0.0;
        r.controls.sweep_seconds = 0.0;
        r.controls.normalize();
        assert_eq!(r.controls.height, 30.0);
        assert_eq!(r.controls.ripple_count, 24);
        assert!(r.controls.hatch_gap >= 2.0 && r.controls.sweep_seconds >= 0.1);
    }

    #[test]
    fn controls_change_rendered_geometry_and_seek_is_repeatable() {
        for fx in [
            RegionFx::Extrude,
            RegionFx::Block,
            RegionFx::ImageBlock,
            RegionFx::RippleOut,
            RegionFx::MovingHatch,
            RegionFx::RisingMotes,
            RegionFx::LightSweep,
        ] {
            let mut r = region(0.0, 8.0, 1.2, 0.8);
            r.effect = fx;
            let original = shapes(&r, 2.3);
            r.controls.height = 100.0;
            r.controls.block_height = 120.0;
            r.controls.ripple_count = 8;
            r.controls.hatch_angle = 0.0;
            r.controls.mote_count = 200;
            r.controls.sweep_angle = 0.0;
            let changed = shapes(&r, 2.3);
            assert_ne!(original, changed, "{fx:?} controls have no effect");
            let _ = shapes(&r, 4.0);
            assert_eq!(
                changed,
                shapes(&r, 2.3),
                "{fx:?} depends on playback history"
            );
            r.controls.delay = 3.0;
            assert!(shapes(&r, 2.3).is_empty());
        }
    }

    #[test]
    fn saved_raised_block_settings_change_geometry_and_delay() {
        for (effect, key) in [
            (RegionFx::Block, "outline_block"),
            (RegionFx::ImageBlock, "image_block"),
        ] {
            let mut legacy = region(0., 8., 1.2, 0.8);
            legacy.effect = effect;
            let mut saved = serde_json::to_value(&legacy).unwrap();
            saved["controls"][key] =
                serde_json::json!({"motion":{"height":115.,"lean":24.,"delay":0.75,"seconds":1.5}});
            let block: Region = serde_json::from_value(saved).unwrap();
            assert!(
                shapes(&block, 0.5).is_empty(),
                "{effect:?} ignores its delay"
            );
            assert_ne!(shapes(&legacy, 2.5), shapes(&block, 2.5));
            let copy: Region =
                serde_json::from_str(&serde_json::to_string(&block).unwrap()).unwrap();
            assert_eq!(shapes(&block, 2.5), shapes(&copy, 2.5));
        }
    }

    #[test]
    fn advanced_block_keeps_the_rise_and_trail_clock_after_split() {
        let mut r = region(0., 8., 1.2, 0.8);
        r.effect = RegionFx::Block;
        r.controls.enable_block(r.effect);
        let mut project = Project::default();
        project.layers.push(Layer::Region(r.clone()));
        let (_, Layer::Region(right)) = crate::timeline::split(&project, 0, 0.5).unwrap() else {
            unreachable!()
        };
        assert_eq!(right.effect, RegionFx::Block);
        for time in [0.75, 1.5, 3.] {
            assert_eq!(shapes(&r, time), shapes(&right, time), "{time}");
        }
    }

    #[test]
    fn advanced_outline_material_and_running_light_are_independent() {
        let block = |extra: serde_json::Value| {
            let mut r = region(0., 8., 1.2, 0.8);
            r.effect = RegionFx::Block;
            r.controls.outline_block = Some(serde_json::from_value(extra).unwrap());
            r
        };
        let original = block(serde_json::json!({}));
        let baseline = shapes(&original, 2.);
        let _ = shapes(&original, 4.);
        assert_eq!(baseline, shapes(&original, 2.));
        for options in [
            serde_json::json!({"tiers":3}),
            serde_json::json!({"width":4.}),
            serde_json::json!({"motion":{"lean":25.},"flare":0.5}),
            serde_json::json!({"base":[255,0,90,255],"top":[255,120,70,255]}),
            serde_json::json!({"top_fill":0.,"shadow":0.}),
            serde_json::json!({"running_light":0.}),
            serde_json::json!({"tier_phase":0.4,"trail":0.45}),
        ] {
            assert_ne!(baseline, shapes(&block(options), 2.));
        }
    }

    #[test]
    fn aura_fire_and_spark_controls_change_frames() {
        for fx in [RegionFx::Aura, RegionFx::BurningEdge, RegionFx::Sparks] {
            let mut r = region(0.0, 8.0, 1.2, 0.8);
            r.effect = fx;
            let before = shapes(&r, 2.3);
            r.controls.aura_reach = 0.3;
            r.controls.fire_height = 4.0;
            r.controls.spark_count = 5;
            let after = shapes(&r, 2.3);
            assert_ne!(before, after, "{fx:?}");
            assert_eq!(after, shapes(&r, 2.3));
        }
    }

    #[test]
    fn saved_aura_waits_for_its_delay_without_hiding_the_base() {
        let mut base = region(0., 8., 0., 0.);
        base.effect = RegionFx::FadeIn;
        let mut saved = serde_json::to_value(&base).unwrap();
        saved["effect"] = serde_json::json!("Aura");
        saved["controls"]["aura"] = serde_json::json!({"delay":1.0,"seconds":1.5});
        let aura: Region = serde_json::from_value(saved).unwrap();
        let before = shapes(&base, 0.5);
        assert!(
            before == shapes(&aura, 0.5),
            "the halo lit before its delay"
        );
        assert_ne!(shapes(&base, 2.), shapes(&aura, 2.));
        let copy: Region = serde_json::from_str(&serde_json::to_string(&aura).unwrap()).unwrap();
        assert_eq!(shapes(&aura, 2.), shapes(&copy, 2.));
    }

    #[test]
    fn aura_footage_glows_only_along_the_authored_outline() {
        let mut r = Region::new(
            "Clipped Aura".into(),
            vec![[120., 140.], [480., 140.], [480., 420.], [120., 420.]],
        );
        r.end = 5.;
        r.effect = RegionFx::Aura;
        r.controls.aura = Some(Default::default());
        r.footage_cut_edges = Some(vec![vec![true, true, true, false]]);
        r.fill = [0; 4];
        r.border_width = 0.;
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(600., 600.));
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(rect),
                ..Default::default()
            },
            |ui| {
                assert!(paint_screen_region(ui.painter(), rect, &r, 2., None));
            },
        );
        output.textures_delta.clear();
        let mut glow = 0;
        let mut edges = 0;
        for entry in &output.shapes {
            match &entry.shape {
                Shape::Mesh(mesh) => {
                    for v in mesh.vertices.iter().filter(|v| v.color.a() > 0) {
                        glow += 1;
                        assert!(v.pos.x < 155., "halo on a camera cut at {:?}", v.pos);
                    }
                }
                Shape::Path(path) if path.stroke.width > 0. => {
                    edges += 1;
                    assert!(path.points.iter().all(|point| point.x == 120.));
                }
                _ => {}
            }
        }
        assert!(glow > 0 && edges == 1);
    }

    #[test]
    fn saved_burning_edge_delay_holds_the_base_region_and_survives_reload() {
        let mut base = region(0., 8., 0., 0.);
        base.effect = RegionFx::FadeIn;
        let mut saved = serde_json::to_value(&base).unwrap();
        saved["effect"] = serde_json::json!("BurningEdge");
        saved["controls"]["burning_edge"] = serde_json::json!({"delay":1.0,"seconds":1.5});
        let fire: Region = serde_json::from_value(saved).unwrap();
        assert_eq!(shapes(&base, 0.5), shapes(&fire, 0.5));
        assert_ne!(shapes(&base, 2.), shapes(&fire, 2.));
        let copy: Region = serde_json::from_str(&serde_json::to_string(&fire).unwrap()).unwrap();
        assert_eq!(shapes(&fire, 2.), shapes(&copy, 2.));
    }

    #[test]
    fn burning_edge_uses_authored_path_and_never_ignites_the_synthetic_closure() {
        let mut fire = region(0., 8., 0., 0.);
        fire.effect = RegionFx::BurningEdge;
        fire.fill = [0; 4];
        fire.border_width = 0.;
        fire.controls.burning_edge = Some(
            serde_json::from_value(serde_json::json!({
                "ignition":"WholeEdge","seconds":0.,"smoke":0.,"embers":0.,"firelight":false,
            }))
            .unwrap(),
        );
        let poly = vec![
            pos2(100., 150.),
            pos2(480., 150.),
            pos2(480., 400.),
            pos2(100., 400.),
        ];
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(600., 600.));
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(rect),
                ..Default::default()
            },
            |ui| {
                let authored = vec![vec![vec![poly[3], poly[0]]]];
                assert!(paint_screen_part(
                    ui.painter(),
                    rect,
                    &fire,
                    1.,
                    fire.border_width,
                    None,
                    poly.clone(),
                    vec![],
                    false,
                    Some(authored),
                    &mut region_aura::Geometry::default()
                ));
            },
        );
        output.textures_delta.clear();
        let flames = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                Shape::Mesh(mesh) if mesh.vertices.iter().any(|v| v.color.a() > 0) => Some(mesh),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(flames.len(), 1);
        assert!(flames[0].calc_bounds().right() < 120.);
    }

    fn sq() -> Vec<Pos2> {
        vec![pos2(0., 0.), pos2(1., 0.), pos2(1., 1.), pos2(0., 1.)]
    }
    fn l_shape() -> Vec<Pos2> {
        vec![
            pos2(0., 0.),
            pos2(2., 0.),
            pos2(2., 1.),
            pos2(1., 1.),
            pos2(1., 2.),
            pos2(0., 2.),
        ]
    }
    fn poly_area(p: &[Pos2]) -> f32 {
        (0..p.len())
            .map(|i| p[i].x * p[(i + 1) % p.len()].y - p[(i + 1) % p.len()].x * p[i].y)
            .sum::<f32>()
            .abs()
            / 2.0
    }
    fn tri_area(p: &[Pos2], idx: &[u32]) -> f32 {
        idx.chunks(3)
            .map(|t| poly_area(&[p[t[0] as usize], p[t[1] as usize], p[t[2] as usize]]))
            .sum()
    }
    fn region(start: f32, end: f32, effect_dur: f32, exit_dur: f32) -> Region {
        let mut r = Region::new(
            "R".into(),
            vec![[-10.0, -10.0], [10.0, -10.0], [10.0, 10.0], [-10.0, 10.0]],
        );
        (r.start, r.end, r.effect_dur, r.exit_dur) = (start, end, effect_dur, exit_dur);
        r
    }
    fn view() -> View {
        View::new(
            &Camera {
                center: [0.0, 0.0],
                zoom: 3.0,
                bearing: 0.0,
                pitch: 0.0,
            },
            [800.0, 600.0],
            false,
        )
    }
    fn shapes(r: &Region, t: f32) -> Vec<Shape> {
        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(Default::default(), |ui| {
            paint_region(
                ui.painter(),
                &view(),
                Rect::from_min_size(Pos2::ZERO, egui::vec2(800.0, 600.0)),
                r,
                t,
                None,
            )
        });
        out.textures_delta.clear();
        out.shapes.into_iter().map(|c| c.shape).collect()
    }

    #[test]
    fn centre_reveal_is_clipped_inside_original_mesh() {
        let outer = vec![pos2(-2., -2.), pos2(2., -2.), pos2(2., 2.), pos2(-2., 2.)];
        let indices = triangulate(&outer);
        let (vertices, indices) = clip_mesh_circle(outer.clone(), indices, pos2(0., 0.), 1.0);
        assert!(!indices.is_empty());
        assert!(vertices.iter().all(|p| p.distance(pos2(0., 0.)) <= 1.001));
        let area: f32 = indices
            .as_chunks::<3>()
            .0
            .iter()
            .map(|i| {
                poly_area(&[
                    vertices[i[0] as usize],
                    vertices[i[1] as usize],
                    vertices[i[2] as usize],
                ])
            })
            .sum();
        assert!((area - std::f32::consts::PI).abs() < 0.03, "{area}");
        assert_eq!(outer[0], pos2(-2., -2.));
    }

    #[test]
    fn centre_fill_holds_the_outline_and_keeps_its_glowing_front_after_a_cut() {
        let mut region = region(1., 8., 1., 0.);
        region.effect = RegionFx::FillFromCentre;
        region.fill_clipped = true;
        region.exit = ExitFx::None;
        region.holes = vec![vec![[-3., -3.], [-3., 3.], [3., 3.], [3., -3.]]];
        let mut controls = serde_json::json!({
            "delay": 0.5, "ease": "Linear",
            "centre_fill": { "glow_colour": [35, 250, 190, 255], "glow_width": 14., "glow_opacity": 0.8 }
        });
        region.controls = serde_json::from_value(controls.clone()).unwrap();
        let borders = |shapes: &[Shape]| {
            shapes
                .iter()
                .filter(|shape| matches!(shape, Shape::Path(_)))
                .cloned()
                .collect::<Vec<_>>()
        };
        let waiting = shapes(&region, 1.25);
        let moving = shapes(&region, 2.125);
        assert!(!borders(&waiting).is_empty());
        assert_eq!(borders(&waiting), borders(&moving));
        assert_ne!(waiting, moving);
        controls["centre_fill"]["glow_opacity"] = serde_json::json!(0.);
        let mut unlit = region.clone();
        unlit.controls = serde_json::from_value(controls).unwrap();
        assert_ne!(moving, shapes(&unlit, 2.125));
        assert_eq!(shapes(&region, 3.), shapes(&unlit, 3.));

        let project = Project {
            layers: vec![Layer::Region(region)],
            ..Default::default()
        };
        let (_, right) = crate::timeline::split(&project, 0, 2.).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("centre-fill.omv.json");
        crate::project::save(
            &Project {
                layers: vec![right],
                ..Default::default()
            },
            &path,
        )
        .unwrap();
        let loaded = crate::project::load(&path).unwrap();
        let Layer::Region(right) = &loaded.layers[0] else {
            panic!("Expected a region");
        };
        assert_eq!(moving, shapes(right, 2.125));

        let mut trimmed = project.clone();
        assert!(crate::timeline::trim_before(&mut trimmed, 2.));
        let Layer::Region(trimmed) = &trimmed.layers[0] else {
            panic!("Expected a region");
        };
        assert_eq!(moving, shapes(trimmed, 0.125));
    }

    #[test]
    fn hatch_segments_avoid_holes() {
        let outer = vec![pos2(0., 0.), pos2(4., 0.), pos2(4., 4.), pos2(0., 4.)];
        let hole = vec![pos2(1., 1.), pos2(1., 3.), pos2(3., 3.), pos2(3., 1.)];
        let segments = hatch_with_holes(&outer, std::slice::from_ref(&hole), 0.25, 0.0, 0.0, None);
        assert!(!segments.is_empty());
        for [a, b] in segments {
            assert!(!inside(&hole, a.lerp(b, 0.5)));
        }
    }

    #[test]
    fn holed_mesh_excludes_inner_area() {
        let outer = vec![pos2(0., 0.), pos2(4., 0.), pos2(4., 4.), pos2(0., 4.)];
        let hole = vec![pos2(1., 1.), pos2(1., 3.), pos2(3., 3.), pos2(3., 1.)];
        let (vertices, indices) = triangulate_with_holes(&outer, &[hole]);
        let area: f32 = indices
            .as_chunks::<3>()
            .0
            .iter()
            .map(|i| {
                poly_area(&[
                    vertices[i[0] as usize],
                    vertices[i[1] as usize],
                    vertices[i[2] as usize],
                ])
            })
            .sum();
        assert!((area - 12.0).abs() < 0.001, "{area}");
    }

    #[test]
    fn tri_square() {
        assert_eq!(triangulate(&sq()).len(), 6);
    }
    #[test]
    fn tri_concave_area() {
        assert!((tri_area(&l_shape(), &triangulate(&l_shape())) - 3.0).abs() < 1e-4);
    }
    #[test]
    fn tri_degenerate_empty() {
        assert!(triangulate(&[pos2(0., 0.), pos2(1., 1.)]).is_empty());
        assert!(triangulate(&[pos2(0., 0.), pos2(1., 1.), pos2(2., 2.)]).is_empty());
    }
    #[test]
    fn centroid_square() {
        assert_eq!(centroid(&sq()), pos2(0.5, 0.5));
    }
    #[test]
    fn centroid_zero_area_is_mean() {
        assert_eq!(
            centroid(&[pos2(0., 0.), pos2(2., 0.), pos2(4., 0.)]),
            pos2(2., 0.)
        );
    }
    #[test]
    fn scale_about_centre() {
        let q = scale_about(&sq(), pos2(0.5, 0.5), 2.0);
        assert_eq!(q[0], pos2(-0.5, -0.5));
        assert!((poly_area(&q) - 4.0).abs() < 1e-5);
    }
    #[test]
    fn hatch_inside_only() {
        let h = hatch(&l_shape(), 0.25, 0.785, 0.0);
        assert!(!h.is_empty());
        for [a, b] in h {
            assert!(inside(&l_shape(), a.lerp(b, 0.5)));
        }
    }
    #[test]
    fn hatch_offset_moves_lines() {
        assert_ne!(hatch(&sq(), 0.3, 0.0, 0.0), hatch(&sq(), 0.3, 0.0, 0.1));
    }
    #[test]
    fn phase_windows() {
        let r = region(2.0, 8.0, 1.2, 0.8);
        let p = phase(&r, 2.6);
        assert!((p.enter - 0.5).abs() < 1e-5 && p.exit == 0.0);
        assert_eq!(phase(&r, 8.0).exit, 1.0);
        assert_eq!(phase(&r, 1.0).enter, 0.0);
    }
    #[test]
    fn fit_bounds_contains() {
        let pts = [[100.0, 10.0], [110.0, 20.0]];
        let c = fit_bounds(&pts, [800., 600.], 0.15);
        let v = View::new(&c, [800., 600.], false);
        for p in pts {
            let s = v.project(to_world(p)).unwrap();
            assert!(s[0] >= 0. && s[0] <= 800. && s[1] >= 0. && s[1] <= 600.);
        }
    }
    #[test]
    fn fit_bounds_scales_with_height() {
        let pts = [[100.0, 10.0], [110.0, 20.0]];
        let a = fit_bounds(&pts, [1600., 1080.], 0.15);
        let b = fit_bounds(&pts, [3200., 2160.], 0.15);
        assert!((a.zoom - b.zoom).abs() < 1e-9);
    }
    #[test]
    fn rect_any_drag_direction() {
        assert_eq!(rect_points(pos2(4., 4.), pos2(0., 0.)).len(), 4);
        assert!((poly_area(&rect_points(pos2(4., 4.), pos2(0., 1.))) - 12.0).abs() < 1e-4);
    }
    #[test]
    fn square_equal_sides() {
        let q = square_points(pos2(0., 0.), pos2(3., -5.));
        assert!((poly_area(&q) - 25.0).abs() < 1e-4);
        assert!(q.iter().all(|p| p.y <= 0.0));
    }
    #[test]
    fn circle_radius() {
        for p in circle_points(pos2(0., 0.), pos2(3., 4.), 64) {
            assert!((p.to_vec2().length() - 5.0).abs() < 1e-4);
        }
    }
    #[test]
    fn simplify_straight_line() {
        let pts: Vec<_> = (0..100).map(|i| pos2(i as f32, 0.0)).collect();
        assert_eq!(simplify(&pts, 2.0).len(), 2);
    }
    #[test]
    fn simplify_keeps_corner() {
        assert_eq!(
            simplify(
                &[pos2(0., 0.), pos2(5., 0.), pos2(10., 0.), pos2(10., 10.)],
                2.0
            )
            .len(),
            3
        );
    }
    #[test]
    fn bezier_ends_at_p1() {
        let b = bezier(pos2(0., 0.), pos2(0., 5.), pos2(5., 5.), pos2(5., 0.), 16);
        assert_eq!(b.len(), 16);
        assert_eq!(*b.last().unwrap(), pos2(5., 0.));
    }
    #[test]
    fn region_roundtrips() {
        let mut original = Region::new(
            "Every field".into(),
            vec![[1.5, 2.5], [3.5, 4.5], [5.5, 0.5]],
        );
        original.placement = Placement::Only;
        original.text = "Line one\nLine two".into();
        original.fill = [1, 2, 3, 4];
        original.border = [5, 6, 7, 8];
        (
            original.border_width,
            original.dashed,
            original.effect,
            original.effect_dur,
        ) = (7.5, true, RegionFx::Aura, 2.5);
        (
            original.exit,
            original.exit_dur,
            original.neon,
            original.border_glow,
        ) = (ExitFx::FlashOut, 1.5, true, true);
        (original.start, original.end) = (1.0, 9.0);
        let p = Project {
            layers: vec![Layer::Region(original.clone())],
            ..Default::default()
        };
        let f = std::env::temp_dir().join(format!("omv_region_{}.json", std::process::id()));
        crate::project::save(&p, &f).unwrap();
        let loaded = crate::project::load(&f).unwrap();
        assert_eq!(loaded.layers, vec![Layer::Region(original)]);
    }
    #[test]
    fn advanced_neon_draws_runs_and_keeps_time_across_a_split() {
        let mut original = region(1., 9., 0., 0.);
        original.effect = RegionFx::NeonOutline;
        original.neon_color = Some([20, 245, 230, 255]);
        original.border_width = 5.;
        original.holes = vec![vec![[-3., -3.], [-3., 3.], [3., 3.], [3., -3.]]];
        let legacy = original.clone();
        original.controls = serde_json::from_value(serde_json::json!({
            "neon_outline": {
                "delay": 0.5, "seconds": 1.0, "width": 6.0, "ease": "Linear",
                "trail": true, "repeat": false, "laps": 1, "seconds_per_lap": 2.0,
                "trail_length": 0.25
            }
        }))
        .unwrap();

        assert_ne!(shapes(&original, 1.25), shapes(&legacy, 1.25));
        assert_ne!(shapes(&original, 1.75), shapes(&original, 2.));
        assert_ne!(shapes(&original, 3.), shapes(&original, 3.5));
        assert_eq!(shapes(&original, 4.75), shapes(&original, 5.25));

        let project = Project {
            layers: vec![Layer::Region(original.clone())],
            ..Default::default()
        };
        let (_, right) = crate::timeline::split(&project, 0, 2.75).unwrap();
        let file = tempfile::tempdir().unwrap();
        let path = file.path().join("neon.omv.json");
        let split = Project {
            layers: vec![right],
            ..Default::default()
        };
        crate::project::save(&split, &path).unwrap();
        let reopened = crate::project::load(&path).unwrap();
        let Layer::Region(right) = &reopened.layers[0] else {
            panic!("Expected the split region");
        };
        assert_eq!(shapes(&original, 3.25), shapes(right, 3.25));
    }

    #[test]
    fn advanced_light_sweep_keeps_its_clock_after_a_cut() {
        let mut region = region(1., 9., 0., 0.);
        region.effect = RegionFx::LightSweep;
        region.exit = ExitFx::None;
        region.holes = vec![vec![[-3., -3.], [-3., 3.], [3., 3.], [3., -3.]]];
        let mut legacy = region.clone();
        legacy.controls.sweep_angle = 0.;
        legacy.controls.sweep_seconds = 1.;
        region.controls = serde_json::from_value(serde_json::json!({
            "sweep_angle": 0.,
            "sweep_seconds": 1.0,
            "light_sweep": {
                "delay": 0.5, "colour": [65,255,155,255], "ease": "Out", "repeat": false, "count": 2
            }
        }))
        .unwrap();
        assert_ne!(shapes(&region, 1.25), shapes(&legacy, 1.25));
        assert_ne!(shapes(&region, 1.65), shapes(&region, 1.9));
        assert_eq!(shapes(&region, 1.25), shapes(&region, 3.75));

        let project = Project {
            layers: vec![Layer::Region(region.clone())],
            ..Default::default()
        };
        let (_, right) = crate::timeline::split(&project, 0, 1.8).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("sweep.omv.json");
        let cut = Project {
            layers: vec![right],
            ..Default::default()
        };
        crate::project::save(&cut, &file).unwrap();
        let reopened = crate::project::load(&file).unwrap();
        let Layer::Region(right) = &reopened.layers[0] else {
            panic!("Expected a region");
        };
        assert_eq!(shapes(&region, 2.75), shapes(right, 2.75));
    }

    #[test]
    fn data_card_timing_delays_only_the_card_and_survives_a_cut() {
        let mut original = region(1., 8., 0., 0.);
        original.effect = RegionFx::DataCard;
        original.exit = ExitFx::None;
        original.card.title = "Yangon River".into();
        let before = shapes(&original, 1.25);
        assert!(before.iter().any(|shape| matches!(shape, Shape::Text(_))));
        let legacy = original.clone();
        original.card = serde_json::from_value(serde_json::json!({
            "title": "Yangon River",
            "timing": {"delay": 0.5, "seconds": 0.75, "ease": "Linear"}
        }))
        .unwrap();
        let delayed = shapes(&original, 1.25);
        assert!(!delayed.iter().any(|shape| matches!(shape, Shape::Text(_))));
        assert!(delayed.iter().any(|shape| matches!(shape, Shape::Mesh(_))));
        assert_ne!(shapes(&original, 1.8), shapes(&original, 2.3));

        for source in [original, legacy] {
            let project = Project {
                layers: vec![Layer::Region(source.clone())],
                ..Default::default()
            };
            let (_, right) = crate::timeline::split(&project, 0, 1.9).unwrap();
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("card.omv.json");
            let cut = Project {
                layers: vec![right],
                ..Default::default()
            };
            crate::project::save(&cut, &path).unwrap();
            let reopened = crate::project::load(&path).unwrap();
            let Layer::Region(right) = &reopened.layers[0] else {
                panic!("Expected a region");
            };
            assert_eq!(shapes(&source, 2.125), shapes(right, 2.125));

            let mut trimmed = project.clone();
            assert!(crate::timeline::trim_before(&mut trimmed, 1.75));
            let Layer::Region(trimmed) = &trimmed.layers[0] else {
                panic!("Expected the trimmed region");
            };
            assert_eq!(shapes(&source, 2.125), shapes(trimmed, 0.375));
        }
    }

    #[test]
    fn advanced_ripple_delays_the_rings_and_keeps_their_clock_on_split() {
        let mut original = region(1., 8., 1., 0.);
        original.effect = RegionFx::RippleOut;
        original.exit = ExitFx::None;
        original.border_width = 3.;
        let legacy = original.clone();
        original.controls = serde_json::from_value(serde_json::json!({
            "ripple_count": 2, "ripple_reach": 0.5, "ripple_speed": 1.0,
            "ripple": {
                "shape": "Circle", "delay": 0.5, "colour": [30,250,195,255],
                "width": 5.0, "opacity": 0.8, "fade": 0.5, "glow": 0.4
            }
        }))
        .unwrap();

        let waiting = shapes(&original, 1.25);
        assert!(waiting.iter().any(|shape| matches!(shape, Shape::Mesh(_))));
        assert_ne!(waiting, shapes(&legacy, 1.25));
        assert!(
            !waiting
                .iter()
                .any(|shape| matches!(shape, Shape::Circle(_)))
        );
        assert!(
            shapes(&original, 2.)
                .iter()
                .any(|shape| matches!(shape, Shape::Circle(_)))
        );
        assert_ne!(shapes(&original, 2.), shapes(&original, 2.25));

        let project = Project {
            layers: vec![Layer::Region(original.clone())],
            ..Default::default()
        };
        let (_, right) = crate::timeline::split(&project, 0, 2.).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ripple.omv.json");
        let split = Project {
            layers: vec![right],
            ..Default::default()
        };
        crate::project::save(&split, &path).unwrap();
        let loaded = crate::project::load(&path).unwrap();
        let Layer::Region(right) = &loaded.layers[0] else {
            panic!("Expected a region");
        };
        assert_eq!(shapes(&original, 2.25), shapes(right, 2.25));
        let mut trimmed = project.clone();
        assert!(crate::timeline::trim_before(&mut trimmed, 2.));
        let Layer::Region(trimmed) = &trimmed.layers[0] else {
            panic!("Expected the trimmed region");
        };
        assert_eq!(shapes(&original, 2.25), shapes(trimmed, 0.25));
    }

    #[test]
    fn advanced_hatch_has_an_independent_clock_and_survives_a_cut() {
        let mut region = region(1., 8., 0., 0.);
        region.effect = RegionFx::MovingHatch;
        region.exit = ExitFx::None;
        region.holes = vec![vec![[-3., -3.], [-3., 3.], [3., 3.], [3., -3.]]];
        let mut controls = serde_json::json!({
            "hatch_angle": 0., "hatch_speed": 32., "hatch_gap": 16.,
            "moving_hatch": {
                "mode": "Bars", "delay": 0.5, "seconds": 0.5, "ease": "Linear",
                "bar_width": 14., "colour": [35, 250, 190, 255], "opacity": 0.8, "glow": 0.2
            }
        });
        region.controls = serde_json::from_value(controls.clone()).unwrap();
        let waiting = shapes(&region, 1.25);
        assert_eq!(waiting, shapes(&region, 1.375));
        assert_ne!(waiting, shapes(&region, 1.75));
        let bars = shapes(&region, 2.25);
        controls["moving_hatch"]["mode"] = serde_json::json!("Lines");
        let mut lines = region.clone();
        lines.controls = serde_json::from_value(controls).unwrap();
        assert_ne!(bars, shapes(&lines, 2.25));

        let project = Project {
            layers: vec![Layer::Region(region.clone())],
            ..Default::default()
        };
        let (_, right) = crate::timeline::split(&project, 0, 2.).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hatch.omv.json");
        let split = Project {
            layers: vec![right],
            ..Default::default()
        };
        crate::project::save(&split, &path).unwrap();
        let loaded = crate::project::load(&path).unwrap();
        let Layer::Region(right) = &loaded.layers[0] else {
            panic!("Expected a region");
        };
        assert_eq!(bars, shapes(right, 2.25));

        let mut trimmed = project.clone();
        assert!(crate::timeline::trim_before(&mut trimmed, 2.));
        let Layer::Region(trimmed) = &trimmed.layers[0] else {
            panic!("Expected the trimmed region");
        };
        assert_eq!(bars, shapes(trimmed, 0.25));
    }

    #[test]
    fn rising_motes_appearance_and_seed_survive_a_project_cut() {
        let mut region = region(1., 8., 0., 0.);
        region.effect = RegionFx::RisingMotes;
        region.exit = ExitFx::None;
        region.holes = vec![vec![[-3., -3.], [-3., 3.], [3., 3.], [3., -3.]]];
        let mut controls = serde_json::json!({
            "mote_count": 96, "mote_speed": 1.4, "mote_size": 2.,
            "rising_motes": {
                "delay": 0.5, "seconds": 0.5, "ease": "Linear", "height": 45., "sway": 9.,
                "seed": 17, "colour": [35, 250, 190, 255], "brightness": 0.9
            }
        });
        region.controls = serde_json::from_value(controls.clone()).unwrap();

        let waiting = shapes(&region, 1.25);
        assert!(!waiting.is_empty());
        assert_eq!(waiting, shapes(&region, 1.375));
        let flying = shapes(&region, 2.25);
        assert!(flying.iter().any(|shape| matches!(shape, Shape::Circle(_))));
        assert_ne!(flying, shapes(&region, 2.5));
        assert_eq!(flying, shapes(&region, 2.25));
        controls["rising_motes"]["seed"] = serde_json::json!(29);
        let mut changed = region.clone();
        changed.controls = serde_json::from_value(controls.clone()).unwrap();
        assert_ne!(flying, shapes(&changed, 2.25));
        controls["rising_motes"]["brightness"] = serde_json::json!(0.);
        changed.controls = serde_json::from_value(controls).unwrap();
        assert_eq!(waiting, shapes(&changed, 2.25));

        let project = Project {
            layers: vec![Layer::Region(region)],
            ..Default::default()
        };
        let (_, right) = crate::timeline::split(&project, 0, 2.).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("motes.omv.json");
        crate::project::save(
            &Project {
                layers: vec![right],
                ..Default::default()
            },
            &path,
        )
        .unwrap();
        let loaded = crate::project::load(&path).unwrap();
        let Layer::Region(right) = &loaded.layers[0] else {
            panic!("Expected a region");
        };
        assert_eq!(flying, shapes(right, 2.25));

        let mut trimmed = project.clone();
        assert!(crate::timeline::trim_before(&mut trimmed, 2.));
        let Layer::Region(trimmed) = &trimmed.layers[0] else {
            panic!("Expected a region");
        };
        assert_eq!(flying, shapes(trimmed, 0.25));
    }

    #[test]
    fn sparks_use_an_independent_clock_and_keep_their_emitter_after_a_cut() {
        let mut region = region(1., 8., 0., 0.);
        region.effect = RegionFx::Sparks;
        region.exit = ExitFx::None;
        region.holes = vec![vec![[-3., -3.], [-3., 3.], [3., 3.], [3., -3.]]];
        let mut controls = serde_json::json!({
            "spark_count": 72, "spark_speed": 1.2, "spark_area": true,
            "sparks": {
                "delay": 0.5, "seconds": 0.5, "ease": "Linear", "seed": 17,
                "colour": [35, 250, 190, 255]
            }
        });
        region.controls = serde_json::from_value(controls.clone()).unwrap();

        let waiting = shapes(&region, 1.25);
        assert_eq!(waiting, shapes(&region, 1.375));
        let area = shapes(&region, 2.25);
        assert!(
            area.iter()
                .any(|shape| matches!(shape, Shape::LineSegment { .. }))
        );
        assert_ne!(area, shapes(&region, 2.5));
        controls["spark_area"] = serde_json::json!(false);
        controls["spark_rise"] = serde_json::json!(true);
        let mut edge = region.clone();
        edge.controls = serde_json::from_value(controls).unwrap();
        assert_ne!(area, shapes(&edge, 2.25));

        let project = Project {
            layers: vec![Layer::Region(region)],
            ..Default::default()
        };
        let (_, right) = crate::timeline::split(&project, 0, 2.).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sparks.omv.json");
        crate::project::save(
            &Project {
                layers: vec![right],
                ..Default::default()
            },
            &path,
        )
        .unwrap();
        let loaded = crate::project::load(&path).unwrap();
        let Layer::Region(right) = &loaded.layers[0] else {
            panic!("Expected a region");
        };
        assert_eq!(area, shapes(right, 2.25));

        let mut trimmed = project.clone();
        assert!(crate::timeline::trim_before(&mut trimmed, 2.));
        let Layer::Region(trimmed) = &trimmed.layers[0] else {
            panic!("Expected a region");
        };
        assert_eq!(area, shapes(trimmed, 0.25));
    }

    #[test]
    fn solid_extrusion_keeps_its_lifted_top_and_shape_glow_after_a_cut() {
        let mut region = region(1., 8., 2., 0.);
        region.effect = RegionFx::Extrude;
        region.exit = ExitFx::None;
        region.fill = [52, 73, 136, 85];
        region.holes = vec![vec![[-3., -3.], [-3., 3.], [3., 3.], [3., -3.]]];
        let mut controls = serde_json::json!({
            "height": 54., "delay": 0.25, "ease": "Linear",
            "extrusion": { "solid_country": true, "glow_colour": [35, 250, 190, 255], "glow_reach": 25., "glow_opacity": 0.9 }
        });
        region.controls = serde_json::from_value(controls.clone()).unwrap();
        let solid = shapes(&region, 2.375);
        let top_colour = Color32::from_rgb(52, 73, 136);
        assert!(solid.iter().any(|shape| matches!(shape, Shape::Mesh(mesh)
            if mesh.vertices.iter().any(|vertex| vertex.color == top_colour))));
        controls["extrusion"]["glow_opacity"] = serde_json::json!(0.);
        let mut unlit = region.clone();
        unlit.controls = serde_json::from_value(controls.clone()).unwrap();
        assert_ne!(solid, shapes(&unlit, 2.375));
        controls["extrusion"]["solid_country"] = serde_json::json!(false);
        unlit.controls = serde_json::from_value(controls).unwrap();
        assert_ne!(shapes(&region, 3.), shapes(&unlit, 3.));

        let project = Project {
            layers: vec![Layer::Region(region)],
            ..Default::default()
        };
        let (_, right) = crate::timeline::split(&project, 0, 2.).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("extrusion.omv.json");
        crate::project::save(
            &Project {
                layers: vec![right],
                ..Default::default()
            },
            &path,
        )
        .unwrap();
        let loaded = crate::project::load(&path).unwrap();
        let Layer::Region(right) = &loaded.layers[0] else {
            panic!("Expected a region");
        };
        assert_eq!(solid, shapes(right, 2.375));

        let mut trimmed = project.clone();
        assert!(crate::timeline::trim_before(&mut trimmed, 2.));
        let Layer::Region(trimmed) = &trimmed.layers[0] else {
            panic!("Expected a region");
        };
        assert_eq!(solid, shapes(trimmed, 0.375));
    }

    #[test]
    fn nothing_outside_window() {
        let r = region(2.0, 8.0, 1.2, 0.8);
        assert!(shapes(&r, 1.0).is_empty());
        assert!(shapes(&r, 8.5).is_empty());
        assert!(!shapes(&r, 3.0).is_empty());
    }
    #[test]
    fn behind_globe_draws_nothing() {
        let r = Region::new("far".into(), vec![[170.0, 0.0], [175.0, 0.0], [175.0, 5.0]]);
        let v = View::new(
            &Camera {
                center: [-10.0, 0.0],
                zoom: 2.0,
                bearing: 0.0,
                pitch: 0.0,
            },
            [800.0, 600.0],
            true,
        );
        let count = |r: &Region| {
            let ctx = egui::Context::default();
            let mut out = ctx.run_ui(Default::default(), |ui| {
                paint_region(
                    ui.painter(),
                    &v,
                    Rect::from_min_size(Pos2::ZERO, egui::vec2(800.0, 600.0)),
                    r,
                    3.0,
                    None,
                )
            });
            out.textures_delta.clear();
            out.shapes.len()
        };
        assert_eq!(count(&r), 0);
        assert!(
            count(&Region::new(
                "near".into(),
                vec![[-15.0, 0.0], [-5.0, 0.0], [-5.0, 5.0]]
            )) > 0
        );
    }
    #[test]
    fn globe_region_paints_with_two_hidden_corners() {
        let camera = Camera {
            center: [0., 0.],
            zoom: 2.,
            bearing: 0.,
            pitch: 0.,
        };
        let view = View::new(&camera, [800., 600.], true);
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(800., 600.));
        let mut region = Region::new(
            "Across the horizon".into(),
            vec![[30., -20.], [115., -20.], [115., 20.], [30., 20.]],
        );
        region.effect = RegionFx::FadeIn;
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(Default::default(), |ui| {
            paint_region(ui.painter(), &view, rect, &region, 3., None)
        });
        output.textures_delta.clear();
        assert!(
            output
                .shapes
                .iter()
                .any(|shape| matches!(&shape.shape, Shape::Mesh(mesh) if !mesh.indices.is_empty()))
        );
    }

    const ALL_FX: [RegionFx; 16] = [
        RegionFx::DrawBorder,
        RegionFx::Blink,
        RegionFx::FadeIn,
        RegionFx::FillFromCentre,
        RegionFx::RippleOut,
        RegionFx::NeonOutline,
        RegionFx::Aura,
        RegionFx::MovingHatch,
        RegionFx::Extrude,
        RegionFx::Block,
        RegionFx::RisingMotes,
        RegionFx::BurningEdge,
        RegionFx::Sparks,
        RegionFx::DataCard,
        RegionFx::LightSweep,
        RegionFx::ImageBlock,
    ];
    #[test]
    fn area_of_one_degree_square_at_equator() {
        let a = area_km2(&[[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]);
        assert!((a - 111.32 * 110.57).abs() < 50.0, "{a}");
    }
    #[test]
    fn block_lifts_the_top() {
        let mut r = region(0.0, 5.0, 1.2, 0.8);
        r.effect = RegionFx::Block;
        let top = |r: &Region| {
            shapes(r, 3.0)
                .iter()
                .filter_map(|s| match s {
                    Shape::Mesh(m) => m.vertices.iter().map(|v| v.pos.y).reduce(f32::min),
                    _ => None,
                })
                .fold(f32::MAX, f32::min)
        };
        let flat = {
            let mut f = r.clone();
            f.effect = RegionFx::FadeIn;
            top(&f)
        };
        assert!(top(&r) < flat - 15.0, "raised {} vs flat {flat}", top(&r));
    }
    #[test]
    fn running_border_opacity_changes_only_the_trail() {
        let mut r = region(0.0, 5.0, 0.0, 0.0);
        r.effect = RegionFx::FadeIn;
        r.glow_color = Some([255, 0, 0, 255]);
        let base = shapes(&r, 0.5);
        r.border_glow = true;
        let full = shapes(&r, 0.5);
        r.controls.glow_opacity = 0.5;
        let dim = shapes(&r, 0.5);
        assert_eq!(&full[..base.len()], base.as_slice());
        assert_eq!(&dim[..base.len()], base.as_slice());
        assert_eq!(dim.len(), full.len());
        let (Some(Shape::Path(full)), Some(Shape::Path(dim))) = (full.last(), dim.last()) else {
            panic!("expected a border trail");
        };
        assert_eq!(dim.points, full.points);
        assert_eq!(
            dim.stroke.color,
            egui::epaint::ColorMode::Solid(rgba([255, 0, 0, 255], 0.5))
        );
        r.controls.glow_opacity = 0.0;
        assert_eq!(shapes(&r, 0.5), base);
    }

    #[test]
    fn every_effect_and_exit_paints() {
        for fx in ALL_FX {
            for t in [0.6, 3.0] {
                let mut r = region(0.0, 5.0, 1.2, 0.8);
                (r.effect, r.text) = (fx, "label".into());
                assert!(!shapes(&r, t).is_empty(), "{fx:?} at {t}");
            }
        }
        for ex in [
            ExitFx::None,
            ExitFx::Fade,
            ExitFx::Erase,
            ExitFx::ZoomOut,
            ExitFx::FlashOut,
            ExitFx::BreakApart,
            ExitFx::ParticleScatter,
        ] {
            let mut r = region(0.0, 5.0, 1.2, 0.8);
            (r.exit, r.neon, r.border_glow, r.dashed) = (ex, true, true, true);
            shapes(&r, 4.6);
        }
    }
    #[test]
    fn only_placement_masks_outside() {
        let mut r = region(0.0, 5.0, 1.2, 0.8);
        r.placement = Placement::Only;
        let black = |t| {
            shapes(&r, t).iter().any(|s| matches!(s, Shape::Mesh(m) if m.vertices.iter().all(|v| v.color.r() == 0 && v.color.a() > 0)))
        };
        assert!(black(2.0));
    }
    #[test]
    fn footage_outside_opacity_preserves_legacy_mask_and_scales_both_clipping_paths() {
        let mut r = Region::new(
            "Tracked mask".into(),
            vec![[120., 140.], [480., 140.], [480., 420.], [120., 420.]],
        );
        r.footage = Some(crate::footage_region::Space::Track);
        r.placement = Placement::Only;
        r.fill = [0; 4];
        r.border_width = 0.;
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(600., 600.));
        let ctx = egui::Context::default();
        let mask_alpha = |region: &Region| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(rect),
                    ..Default::default()
                },
                |ui| assert!(paint_screen_region(ui.painter(), rect, region, 2., None)),
            );
            output.textures_delta.clear();
            output
                .shapes
                .iter()
                .filter_map(|entry| match &entry.shape {
                    Shape::Mesh(mesh) => mesh
                        .vertices
                        .iter()
                        .filter(|vertex| {
                            vertex.color.r() == 0 && vertex.color.g() == 0 && vertex.color.b() == 0
                        })
                        .map(|vertex| vertex.color.a())
                        .max(),
                    _ => None,
                })
                .max()
                .unwrap_or(0)
        };
        let mut old = serde_json::to_value(&r).unwrap();
        old["controls"]
            .as_object_mut()
            .unwrap()
            .remove("outside_opacity");
        let old: Region = serde_json::from_value(old).unwrap();
        assert_eq!(old.controls.outside_opacity, 0.8);
        assert_eq!(mask_alpha(&old), mask_alpha(&r));

        for cut_edges in [None, Some(vec![vec![false, true, false, false]])] {
            r.footage_cut_edges = cut_edges;
            r.controls.outside_opacity = 0.8;
            let original = mask_alpha(&r);
            r.controls.outside_opacity = 0.4;
            let dimmed = mask_alpha(&r);
            assert_eq!(original, Color32::BLACK.gamma_multiply(0.8).a());
            assert_eq!(dimmed, Color32::BLACK.gamma_multiply(0.4).a());
            r.controls.outside_opacity = 0.;
            assert_eq!(mask_alpha(&r), 0);
        }
    }

    #[test]
    fn fade_in_alpha_grows() {
        let mut r = region(0.0, 5.0, 1.2, 0.8);
        r.effect = RegionFx::FadeIn;
        let a = |t| {
            shapes(&r, t)
                .iter()
                .find_map(|s| match s {
                    Shape::Mesh(m) => m.vertices.first().map(|v| v.color.a()),
                    _ => None,
                })
                .unwrap_or(0)
        };
        assert!(
            a(0.3) < a(0.6) && a(0.6) < a(1.5),
            "{} {} {}",
            a(0.3),
            a(0.6),
            a(1.5)
        );
    }

    /// Manual check: `cargo test render_region_effects_png -- --ignored`, then look at the PNGs.
    #[test]
    #[ignore]
    fn render_region_effects_png() {
        use eframe::egui_wgpu::{self, wgpu};
        let (w, h) = (960u32, 540u32);
        let dir = &std::env::temp_dir().join("omv_regions");
        std::fs::create_dir_all(dir).unwrap();
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter =
            pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
                .expect("no GPU adapter");
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
                .expect("device");
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let target = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("frame"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let target_view = target.create_view(&Default::default());
        let row = (w * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
            * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback"),
            size: (row * h) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut renderer =
            egui_wgpu::Renderer::new(&device, format, egui_wgpu::RendererOptions::default());
        let screen_desc = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [w, h],
            pixels_per_point: 1.0,
        };
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(w as f32, h as f32));
        let v = View::new(
            &Camera {
                center: [0.0, 0.0],
                zoom: 5.0,
                bearing: 0.0,
                pitch: 0.0,
            },
            [w as f32, h as f32],
            false,
        );
        let fxs = ALL_FX;
        for fx in fxs {
            let mut r = Region::new(
                "R".into(),
                vec![
                    [-8.0, -4.0],
                    [-2.0, -9.0],
                    [6.0, -6.0],
                    [9.0, 2.0],
                    [3.0, 8.0],
                    [-3.0, 3.0],
                    [-9.0, 5.0],
                ],
            );
            (r.effect, r.text, r.start, r.end, r.fill, r.border) = (
                fx,
                "Draw region\n".to_string() + &format!("{fx:?}"),
                0.0,
                5.0,
                [245, 185, 66, 110],
                [245, 185, 66, 255],
            );
            let input = egui::RawInput {
                screen_rect: Some(rect),
                max_texture_side: Some(8192),
                ..Default::default()
            };
            let mut output = ctx.run_pass(input, |ctx| {
                let p = ctx.layer_painter(egui::LayerId::background());
                p.rect_filled(rect, 0.0, Color32::from_rgb(28, 44, 66));
                for i in 0..20 {
                    let (x, y) = (i as f32 * w as f32 / 20.0, i as f32 * h as f32 / 20.0);
                    p.line_segment(
                        [Pos2::new(x, 0.0), Pos2::new(x, h as f32)],
                        Stroke::new(1.0, Color32::from_gray(60)),
                    );
                    p.line_segment(
                        [Pos2::new(0.0, y), Pos2::new(w as f32, y)],
                        Stroke::new(1.0, Color32::from_gray(60)),
                    );
                }
                paint_region(&p, &v, rect, &r, 0.6, None);
            });
            let prims = ctx.tessellate(output.shapes, 1.0);
            for (id, deltas) in &output.textures_delta.set {
                for d in deltas {
                    renderer.update_texture(&device, &queue, *id, d);
                }
            }
            let mut enc = device.create_command_encoder(&Default::default());
            let extra = renderer.update_buffers(&device, &queue, &mut enc, &prims, &screen_desc);
            {
                let mut pass = enc
                    .begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("egui"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &target_view,
                            depth_slice: None,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        ..Default::default()
                    })
                    .forget_lifetime();
                renderer.render(&mut pass, &prims, &screen_desc);
            }
            enc.copy_texture_to_buffer(
                wgpu::TexelCopyTextureInfo {
                    texture: &target,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::TexelCopyBufferInfo {
                    buffer: &readback,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(row),
                        rows_per_image: Some(h),
                    },
                },
                wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
            );
            queue.submit(extra.into_iter().chain([enc.finish()]));
            let slice = readback.slice(..);
            slice.map_async(wgpu::MapMode::Read, |r| r.expect("map failed"));
            device
                .poll(wgpu::PollType::wait_indefinitely())
                .expect("poll");
            let mut pixels = vec![0u8; (w * h * 4) as usize];
            {
                let data = slice.get_mapped_range().expect("mapped range");
                for y in 0..h as usize {
                    pixels[y * w as usize * 4..][..w as usize * 4]
                        .copy_from_slice(&data[y * row as usize..][..w as usize * 4]);
                }
            }
            readback.unmap();
            for id in &output.textures_delta.free {
                renderer.free_texture(id);
            }
            output.textures_delta.clear();
            image::save_buffer(
                dir.join(format!("{fx:?}.png")),
                &pixels,
                w,
                h,
                image::ColorType::Rgba8,
            )
            .unwrap();
        }
    }

    /// Manual check: `cargo test render_chart_styles_png -- --ignored`, then look at the PNGs.
    #[test]
    #[ignore]
    fn render_chart_styles_png() {
        use eframe::egui_wgpu::{self, wgpu};
        let (w, h) = (1280u32, 1440u32);
        let dir = &std::env::temp_dir().join("omv_charts");
        std::fs::create_dir_all(dir).unwrap();
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter =
            pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
                .expect("no GPU adapter");
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
                .expect("device");
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let target = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("frame"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let target_view = target.create_view(&Default::default());
        let row = (w * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
            * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback"),
            size: (row * h) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut renderer =
            egui_wgpu::Renderer::new(&device, format, egui_wgpu::RendererOptions::default());
        let screen_desc = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [w, h],
            pixels_per_point: 1.0,
        };
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(w as f32, h as f32));
        ctx.set_fonts(crate::theme::fonts());
        for fx in [0] {
            let input = egui::RawInput {
                screen_rect: Some(rect),
                max_texture_side: Some(8192),
                ..Default::default()
            };
            let mut output = ctx.run_pass(input, |ctx| {
                let p = ctx.layer_painter(egui::LayerId::background());
                p.rect_filled(rect, 0.0, Color32::from_rgb(28, 44, 66));
                for i in 0..20 {
                    let (x, y) = (i as f32 * w as f32 / 20.0, i as f32 * h as f32 / 20.0);
                    p.line_segment(
                        [Pos2::new(x, 0.0), Pos2::new(x, h as f32)],
                        Stroke::new(1.0, Color32::from_gray(60)),
                    );
                    p.line_segment(
                        [Pos2::new(0.0, y), Pos2::new(w as f32, y)],
                        Stroke::new(1.0, Color32::from_gray(60)),
                    );
                }
                let kinds: Vec<_> = crate::project::ChartKind::BASIC
                    .iter()
                    .chain(crate::project::ChartKind::OVER_FOOTAGE.iter())
                    .collect();
                for (k, (kind, _)) in kinds.into_iter().enumerate() {
                    let mut l = Layer::new_chart([0.5, 0.5], [0.44, 0.4]);
                    if let Layer::Chart {
                        chart_type,
                        buttons,
                        ..
                    } = &mut l
                    {
                        *chart_type = *kind;
                        if k == 0 {
                            *buttons = Some(("Day".into(), "Week".into()));
                        }
                    }
                    let cell = Rect::from_min_size(
                        Pos2::new((k % 4) as f32 * 320.0, (k / 4) as f32 * 240.0),
                        egui::vec2(320.0, 240.0),
                    )
                    .shrink(8.0);
                    crate::scene::chart_preview(&p, cell, 3.0, &l);
                }
            });
            let prims = ctx.tessellate(output.shapes, 1.0);
            for (id, deltas) in &output.textures_delta.set {
                for d in deltas {
                    renderer.update_texture(&device, &queue, *id, d);
                }
            }
            let mut enc = device.create_command_encoder(&Default::default());
            let extra = renderer.update_buffers(&device, &queue, &mut enc, &prims, &screen_desc);
            {
                let mut pass = enc
                    .begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("egui"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &target_view,
                            depth_slice: None,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        ..Default::default()
                    })
                    .forget_lifetime();
                renderer.render(&mut pass, &prims, &screen_desc);
            }
            enc.copy_texture_to_buffer(
                wgpu::TexelCopyTextureInfo {
                    texture: &target,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::TexelCopyBufferInfo {
                    buffer: &readback,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(row),
                        rows_per_image: Some(h),
                    },
                },
                wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
            );
            queue.submit(extra.into_iter().chain([enc.finish()]));
            let slice = readback.slice(..);
            slice.map_async(wgpu::MapMode::Read, |r| r.expect("map failed"));
            device
                .poll(wgpu::PollType::wait_indefinitely())
                .expect("poll");
            let mut pixels = vec![0u8; (w * h * 4) as usize];
            {
                let data = slice.get_mapped_range().expect("mapped range");
                for y in 0..h as usize {
                    pixels[y * w as usize * 4..][..w as usize * 4]
                        .copy_from_slice(&data[y * row as usize..][..w as usize * 4]);
                }
            }
            readback.unmap();
            for id in &output.textures_delta.free {
                renderer.free_texture(id);
            }
            output.textures_delta.clear();
            image::save_buffer(
                dir.join(format!("{fx:?}.png")),
                &pixels,
                w,
                h,
                image::ColorType::Rgba8,
            )
            .unwrap();
        }
    }

    /// Manual check: `cargo test render_text_fx_png -- --ignored`, then look at the PNGs.
    #[test]
    #[ignore]
    fn render_text_fx_png() {
        use eframe::egui_wgpu::{self, wgpu};
        let (w, h) = (1280u32, 1080u32);
        let dir = &std::env::temp_dir().join("omv_textfx");
        std::fs::create_dir_all(dir).unwrap();
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter =
            pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
                .expect("no GPU adapter");
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
                .expect("device");
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let target = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("frame"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let target_view = target.create_view(&Default::default());
        let row = (w * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
            * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback"),
            size: (row * h) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut renderer =
            egui_wgpu::Renderer::new(&device, format, egui_wgpu::RendererOptions::default());
        let screen_desc = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [w, h],
            pixels_per_point: 1.0,
        };
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(w as f32, h as f32));
        ctx.set_fonts(crate::theme::fonts());
        for fx in [0] {
            let input = egui::RawInput {
                screen_rect: Some(rect),
                max_texture_side: Some(8192),
                ..Default::default()
            };
            let mut output = ctx.run_pass(input, |ctx| {
                let p = ctx.layer_painter(egui::LayerId::background());
                p.rect_filled(rect, 0.0, Color32::from_rgb(28, 44, 66));
                for i in 0..20 {
                    let (x, y) = (i as f32 * w as f32 / 20.0, i as f32 * h as f32 / 20.0);
                    p.line_segment(
                        [Pos2::new(x, 0.0), Pos2::new(x, h as f32)],
                        Stroke::new(1.0, Color32::from_gray(60)),
                    );
                    p.line_segment(
                        [Pos2::new(0.0, y), Pos2::new(w as f32, y)],
                        Stroke::new(1.0, Color32::from_gray(60)),
                    );
                }
                let v = View::new(
                    &Camera {
                        center: [0.0, 0.0],
                        zoom: 3.0,
                        bearing: 0.0,
                        pitch: 0.0,
                    },
                    [320.0, 180.0],
                    false,
                );
                for (k, preset) in crate::project::TEXT_FX.iter().enumerate() {
                    for (half, t) in [(0, 0.45f32), (1, 2.5)] {
                        let mut l = Layer::new_text_fx(preset, [0.5, 0.5]);
                        if k == 8
                            && let Layer::TextFx { count, .. } = &mut l
                        {
                            *count = Some(crate::project::CountUp {
                                from: 0.0,
                                to: 18.0,
                                dur: 2.0,
                                decimals: 0,
                                prefix: String::new(),
                                suffix: "%".into(),
                                thousands: true,
                            });
                        }
                        let cell = Rect::from_min_size(
                            Pos2::new(((k % 2) * 2 + half) as f32 * 320.0, (k / 2) as f32 * 180.0),
                            egui::vec2(320.0, 180.0),
                        );
                        p.rect_stroke(
                            cell,
                            0.0,
                            Stroke::new(1.0, Color32::from_gray(80)),
                            egui::StrokeKind::Inside,
                        );
                        crate::textfx::paint(&p.with_clip_rect(cell), &v, cell, t, &l);
                    }
                }
            });
            let prims = ctx.tessellate(output.shapes, 1.0);
            for (id, deltas) in &output.textures_delta.set {
                for d in deltas {
                    renderer.update_texture(&device, &queue, *id, d);
                }
            }
            let mut enc = device.create_command_encoder(&Default::default());
            let extra = renderer.update_buffers(&device, &queue, &mut enc, &prims, &screen_desc);
            {
                let mut pass = enc
                    .begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("egui"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &target_view,
                            depth_slice: None,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        ..Default::default()
                    })
                    .forget_lifetime();
                renderer.render(&mut pass, &prims, &screen_desc);
            }
            enc.copy_texture_to_buffer(
                wgpu::TexelCopyTextureInfo {
                    texture: &target,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::TexelCopyBufferInfo {
                    buffer: &readback,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(row),
                        rows_per_image: Some(h),
                    },
                },
                wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
            );
            queue.submit(extra.into_iter().chain([enc.finish()]));
            let slice = readback.slice(..);
            slice.map_async(wgpu::MapMode::Read, |r| r.expect("map failed"));
            device
                .poll(wgpu::PollType::wait_indefinitely())
                .expect("poll");
            let mut pixels = vec![0u8; (w * h * 4) as usize];
            {
                let data = slice.get_mapped_range().expect("mapped range");
                for y in 0..h as usize {
                    pixels[y * w as usize * 4..][..w as usize * 4]
                        .copy_from_slice(&data[y * row as usize..][..w as usize * 4]);
                }
            }
            readback.unmap();
            for id in &output.textures_delta.free {
                renderer.free_texture(id);
            }
            output.textures_delta.clear();
            image::save_buffer(
                dir.join(format!("{fx:?}.png")),
                &pixels,
                w,
                h,
                image::ColorType::Rgba8,
            )
            .unwrap();
        }
    }

    /// Manual check: `cargo test render_callouts_png -- --ignored`, then look at the PNGs.
    #[test]
    #[ignore]
    fn render_callouts_png() {
        use eframe::egui_wgpu::{self, wgpu};
        let (w, h) = (1920u32, 1080u32);
        let dir = &std::env::temp_dir().join("omv_callouts");
        std::fs::create_dir_all(dir).unwrap();
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter =
            pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
                .expect("no GPU adapter");
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
                .expect("device");
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let target = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("frame"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let target_view = target.create_view(&Default::default());
        let row = (w * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
            * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback"),
            size: (row * h) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut renderer =
            egui_wgpu::Renderer::new(&device, format, egui_wgpu::RendererOptions::default());
        let screen_desc = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [w, h],
            pixels_per_point: 1.0,
        };
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(w as f32, h as f32));
        ctx.set_fonts(crate::theme::fonts());
        for fx in 0..10usize {
            let input = egui::RawInput {
                screen_rect: Some(rect),
                max_texture_side: Some(8192),
                ..Default::default()
            };
            let mut output = ctx.run_pass(input, |ctx| {
                let p = ctx.layer_painter(egui::LayerId::background());
                p.rect_filled(rect, 0.0, Color32::from_rgb(28, 44, 66));
                for i in 0..20 {
                    let (x, y) = (i as f32 * w as f32 / 20.0, i as f32 * h as f32 / 20.0);
                    p.line_segment(
                        [Pos2::new(x, 0.0), Pos2::new(x, h as f32)],
                        Stroke::new(1.0, Color32::from_gray(60)),
                    );
                    p.line_segment(
                        [Pos2::new(0.0, y), Pos2::new(w as f32, y)],
                        Stroke::new(1.0, Color32::from_gray(60)),
                    );
                }
                let v = View::new(
                    &Camera {
                        center: [0.0, 0.0],
                        zoom: 3.0,
                        bearing: 0.0,
                        pitch: 0.0,
                    },
                    [640.0, 360.0],
                    false,
                );
                let list: Vec<_> = crate::project::CALLOUTS
                    .iter()
                    .filter(|p| p.style.group() != crate::project::CalloutGroup::Basic)
                    .collect();
                for (k, preset) in list.iter().skip(fx * 9).take(9).enumerate() {
                    let mut l = Layer::new_callout_from(preset, [0.0, 0.0]);
                    if let Layer::Callout { size, .. } = &mut l {
                        *size = 60.0;
                    }
                    let cell = Rect::from_min_size(
                        Pos2::new((k % 3) as f32 * 640.0, (k / 3) as f32 * 360.0),
                        egui::vec2(640.0, 360.0),
                    );
                    p.rect_stroke(
                        cell,
                        0.0,
                        Stroke::new(1.0, Color32::from_gray(80)),
                        egui::StrokeKind::Inside,
                    );
                    p.text(
                        cell.left_top() + egui::vec2(8.0, 8.0),
                        egui::Align2::LEFT_TOP,
                        preset.name,
                        egui::FontId::proportional(14.0),
                        Color32::from_gray(200),
                    );
                    crate::callout::paint(&p.with_clip_rect(cell), &v, cell, 2.0, &l, None);
                }
            });
            let prims = ctx.tessellate(output.shapes, 1.0);
            for (id, deltas) in &output.textures_delta.set {
                for d in deltas {
                    renderer.update_texture(&device, &queue, *id, d);
                }
            }
            let mut enc = device.create_command_encoder(&Default::default());
            let extra = renderer.update_buffers(&device, &queue, &mut enc, &prims, &screen_desc);
            {
                let mut pass = enc
                    .begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("egui"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &target_view,
                            depth_slice: None,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        ..Default::default()
                    })
                    .forget_lifetime();
                renderer.render(&mut pass, &prims, &screen_desc);
            }
            enc.copy_texture_to_buffer(
                wgpu::TexelCopyTextureInfo {
                    texture: &target,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::TexelCopyBufferInfo {
                    buffer: &readback,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(row),
                        rows_per_image: Some(h),
                    },
                },
                wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
            );
            queue.submit(extra.into_iter().chain([enc.finish()]));
            let slice = readback.slice(..);
            slice.map_async(wgpu::MapMode::Read, |r| r.expect("map failed"));
            device
                .poll(wgpu::PollType::wait_indefinitely())
                .expect("poll");
            let mut pixels = vec![0u8; (w * h * 4) as usize];
            {
                let data = slice.get_mapped_range().expect("mapped range");
                for y in 0..h as usize {
                    pixels[y * w as usize * 4..][..w as usize * 4]
                        .copy_from_slice(&data[y * row as usize..][..w as usize * 4]);
                }
            }
            readback.unmap();
            for id in &output.textures_delta.free {
                renderer.free_texture(id);
            }
            output.textures_delta.clear();
            image::save_buffer(
                dir.join(format!("{fx:?}.png")),
                &pixels,
                w,
                h,
                image::ColorType::Rgba8,
            )
            .unwrap();
        }
    }
}
