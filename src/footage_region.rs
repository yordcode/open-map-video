//! Footage-plane region geometry, shared by editor drawing and export.
use crate::project::{Layer, Project, Region};
use crate::tracking::Binding;
use eframe::egui::{self, Pos2, Rect};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Space {
    Track,
    Screen,
}
#[derive(Clone, Debug)]
pub struct Drawing {
    pub binding: Binding,
    pub points: Vec<[f64; 2]>,
    pub line: bool,
    pub dragging: bool,
    handles: Vec<[f64; 2]>,
}

const MAX_RING_VERTICES: usize = 512;

impl Drawing {
    pub fn new(binding: Binding, line: bool) -> Self {
        Self {
            binding,
            points: Vec::new(),
            line,
            dragging: false,
            handles: Vec::new(),
        }
    }

    pub fn add_point(&mut self, point: [f64; 2]) -> bool {
        let limit = if self.line { 4096 } else { MAX_RING_VERTICES };
        if self.points.len() >= limit
            || self
                .points
                .last()
                .is_some_and(|last| (last[0] - point[0]).hypot(last[1] - point[1]) <= 1e-6)
        {
            return false;
        }
        self.points.push(point);
        self.handles.resize(self.points.len(), [0.0, 0.0]);
        true
    }

    pub fn move_handle(&mut self, tip: [f64; 2]) {
        if let (Some(anchor), Some(handle)) = (self.points.last(), self.handles.last_mut()) {
            *handle = std::array::from_fn(|axis| tip[axis] - anchor[axis]);
        }
    }

    pub fn remove_last(&mut self) {
        self.dragging = false;
        self.points.pop();
        self.handles.truncate(self.points.len());
    }

    pub fn active_tangent(&self) -> Option<[[f64; 2]; 2]> {
        if !self.dragging {
            return None;
        }
        let anchor = self.points.last()?;
        let handle = self.handles.last()?;
        Some([-1.0, 1.0].map(|side| std::array::from_fn(|axis| anchor[axis] + side * handle[axis])))
    }

    /// Sample in tracking space so the saved vertices and their correction keys share one topology.
    pub fn path(&self, closed: bool) -> Vec<[f64; 2]> {
        use glam::DVec2;
        let n = self.points.len();
        if n < 2 || self.handles.iter().all(|h| *h == [0.0, 0.0]) {
            return self.points.clone();
        }
        let handle = |i| DVec2::from_array(self.handles.get(i).copied().unwrap_or_default());
        let edges = 0..if closed { n } else { n - 1 };
        let curved = |i| handle(i) != DVec2::ZERO || handle((i + 1) % n) != DVec2::ZERO;
        let curved_count = edges.clone().filter(|&i| curved(i)).count().max(1);
        let limit: usize = if self.line { 4096 } else { MAX_RING_VERTICES };
        let subdivisions = 1 + (limit.saturating_sub(n) / curved_count).min(15);
        let mut path = vec![self.points[0]];
        for i in edges {
            let next = (i + 1) % n;
            if curved(i) {
                let a = DVec2::from_array(self.points[i]);
                let b = DVec2::from_array(self.points[next]);
                let c = a + handle(i);
                let d = b - handle(next);
                for step in 1..subdivisions {
                    let t = step as f64 / subdivisions as f64;
                    let u = 1.0 - t;
                    path.push(
                        (a * u.powi(3) + 3.0 * u * t * (c * u + d * t) + b * t.powi(3)).to_array(),
                    );
                }
            }
            if next != 0 {
                path.push(self.points[next]);
            }
        }
        path
    }
}
fn plane(
    project: &Project,
    binding: &Binding,
    time: f32,
) -> Option<(usize, crate::tracking_plane::Plane)> {
    let (owner, sample) = crate::tracking::resolve_projective(project, binding, time)?;
    let Layer::Overlay { aspect, .. } = &project.layers[owner] else {
        return None;
    };
    Some((
        owner,
        sample
            .plane
            .or_else(|| crate::tracking_plane::Plane::from_pose(sample.pose, *aspect))?,
    ))
}
pub fn canonical_at(
    project: &Project,
    binding: &Binding,
    time: f32,
    view: &crate::geo::View,
    rect: Rect,
    point: Pos2,
) -> Option<[f64; 2]> {
    let (owner, plane) = plane(project, binding, time)?;
    let posed = crate::media_motion::pose(project, owner, time)?;
    let source = posed.as_ref();
    let Layer::Overlay { media, .. } = source else {
        return None;
    };
    let uv = crate::scene::media_uv_at(view, rect, source, point)?;
    if !uv.iter().all(|v| (0.0..=1.0).contains(v)) {
        return None;
    }
    plane.inverse([
        (media.crop[0] + uv[0] * (media.crop[2] - media.crop[0])) as f64,
        (media.crop[1] + uv[1] * (media.crop[3] - media.crop[1])) as f64,
    ])
}
fn footage_geometry(project: &Project, index: usize, time: f32) -> Option<(usize, f32, Region)> {
    let Layer::Region(original) = project.layers.get(index)? else {
        return None;
    };
    let binding = project.meta(index).attachment?;
    let (owner, time) = crate::tracking::source_at(project, &binding, time)?;
    let Layer::Overlay { media, aspect, .. } = &project.layers[owner] else {
        return None;
    };
    let video = media.video.as_ref()?;
    let track = project.tracking.get(&binding.track)?;
    let at_plane = |time| {
        let sample = track.projective_on(video, time, *aspect)?;
        if sample.confidence < binding.min_confidence {
            return None;
        }
        sample
            .plane
            .or_else(|| crate::tracking_plane::Plane::from_pose(sample.pose, *aspect))
    };
    let mut r = original.clone();
    r.points = crate::geo::smooth_closed(&r.points, &r.curve);
    r.curve.clear();
    let current_plane = at_plane(time);
    let rings = crate::footage_keys::evaluate(&r, time, current_plane, at_plane)?;
    for (i, points) in rings.into_iter().enumerate() {
        *r.ring_mut(i)? = points;
    }
    r.footage_photo = r.footage_photo.and_then(|photo| {
        let plane = current_plane?;
        photo.transform(|point| plane.project(point))
    });
    Some((owner, time, r))
}
fn evaluated(
    project: &Project,
    index: usize,
    time: f32,
) -> Option<(Option<Cow<'_, Layer>>, Region)> {
    let Layer::Region(original) = project.layers.get(index)? else {
        return None;
    };
    let space = original.footage?;
    if project.hidden(index)
        || time < original.start
        || time > original.end
        || (time == original.end && original.end < project.duration)
    {
        return None;
    }
    if space == Space::Track {
        let (source, _, region) = footage_geometry(project, index, time)?;
        Some((
            Some(crate::media_motion::pose(project, source, time)?),
            region,
        ))
    } else {
        let mut region = original.clone();
        region.points = crate::geo::smooth_closed(&region.points, &region.curve);
        region.curve.clear();
        Some((None, region))
    }
}

fn source_uv(point: [f64; 2], crop: [f32; 4]) -> [f64; 2] {
    std::array::from_fn(|i| (point[i] - f64::from(crop[i])) / f64::from(crop[i + 2] - crop[i]))
}

fn screen_point(
    source: Option<&Layer>,
    point: [f64; 2],
    view: &crate::geo::View,
    rect: Rect,
) -> Option<Pos2> {
    let pixel = match source {
        Some(layer @ Layer::Overlay { media, .. }) => crate::scene::media_point(
            view,
            rect,
            layer,
            source_uv(point, media.crop).map(|v| v as f32),
        )?,
        None => {
            rect.min
                + egui::vec2(
                    point[0] as f32 * rect.width(),
                    point[1] as f32 * rect.height(),
                )
        }
        _ => return None,
    };
    pixel.is_finite().then_some(pixel)
}

/// Handles retain their original indices even when surrounding vertices are hidden.
pub(crate) fn handles(
    project: &Project,
    index: usize,
    time: f32,
    view: &crate::geo::View,
    rect: Rect,
    ring: usize,
) -> Option<Vec<Option<Pos2>>> {
    let (source, region) = evaluated(project, index, time)?;
    Some(
        region
            .ring(ring)?
            .iter()
            .map(|&point| screen_point(source.as_deref(), point, view, rect))
            .collect(),
    )
}

fn globe_projected(
    mut region: Region,
    source: &Layer,
    view: &crate::geo::View,
    rect: Rect,
) -> Option<Region> {
    let Layer::Overlay {
        media,
        aspect,
        center,
        width_km,
        rotation,
        ..
    } = source
    else {
        return None;
    };
    let clip = crate::globe_region::GlobeClip::new(view)?;
    let aspect = aspect * (media.crop[3] - media.crop[1]) / (media.crop[2] - media.crop[0]);
    let [tl, tr, _, bl] = crate::scene::overlay_corners(*center, *width_km, aspect, *rotation);
    let warp = crate::warp::Projection::new(media.warp.corners.map(|p| p.map(f64::from)))?;
    let world = |point| {
        let [u, v] = warp.project(source_uv(point, media.crop))?;
        Some(std::array::from_fn(|i| {
            tl[i] + (tr[i] - tl[i]) * u + (bl[i] - tl[i]) * v
        }))
    };
    let mut projected = vec![];
    for (i, (outer, holes)) in region.polygons().enumerate() {
        let rings = std::iter::once(outer)
            .chain(holes.iter().map(Vec::as_slice))
            .map(|ring| ring.iter().copied().map(world).collect::<Option<Vec<_>>>())
            .collect::<Option<Vec<_>>>()?;
        projected.extend(clip.project_world(&rings, rect, i == 0));
    }
    if projected.is_empty() {
        return None;
    }

    // Keep the original outline order and sampling when the whole shape is visible.
    if let Some(photo) = region.footage_photo {
        let aspect = photo.aspect();
        let projected = photo.transform(world).and_then(|p| {
            crate::region_photo::Patch::project(p.corners, aspect, &clip, view, rect)
        });
        // Use the same globe mesh before and after a corner crosses the limb.
        region.footage_photo = None;
        region.footage_photo_patch =
            Some(std::sync::Arc::new(projected.unwrap_or_else(|| {
                crate::region_photo::Patch::empty(aspect)
            })));
    }
    if projected.len() == region.polygons().count()
        && projected
            .iter()
            .all(|part| part.cuts.iter().flatten().all(|&cut| !cut))
        && let Some(visible) = project_points(region.clone(), Some(source), view, rect)
    {
        return Some(visible);
    }

    let pixels = |ring: Vec<Pos2>| {
        ring.into_iter()
            .map(|p| [f64::from(p.x), f64::from(p.y)])
            .collect()
    };
    projected.sort_by_key(|part| !part.labels);
    region.points.clear();
    region.holes.clear();
    region.parts.clear();
    let mut cuts = vec![];
    if !projected[0].labels {
        cuts.push(vec![]);
    }
    for part in projected {
        let points = pixels(part.outer);
        let holes = part.holes.into_iter().map(pixels).collect();
        if part.labels {
            region.points = points;
            region.holes = holes;
        } else {
            region
                .parts
                .push(crate::project::PolygonPart { points, holes });
        }
        cuts.extend(part.cuts);
    }
    region.footage_cut_edges = Some(cuts);
    project_photo(&mut region, Some(source), view, rect);
    Some(region)
}

fn project_photo(region: &mut Region, source: Option<&Layer>, view: &crate::geo::View, rect: Rect) {
    region.footage_photo = region.footage_photo.and_then(|photo| {
        photo.transform(|point| {
            screen_point(source, point, view, rect).map(|p| [p.x as f64, p.y as f64])
        })
    });
    if source.is_none()
        && let Some(patch) = &mut region.footage_photo_patch
    {
        std::sync::Arc::make_mut(patch).transform(|p| {
            [
                f64::from(rect.left()) + p[0] * f64::from(rect.width()),
                f64::from(rect.top()) + p[1] * f64::from(rect.height()),
            ]
            .map(|v| f64::from(v as f32))
        });
    }
}

fn project_points(
    mut region: Region,
    source: Option<&Layer>,
    view: &crate::geo::View,
    rect: Rect,
) -> Option<Region> {
    for i in 0..region.ring_names().len() {
        let points = region.ring_mut(i)?;
        *points = points
            .iter()
            .map(|&p| {
                let p = screen_point(source, p, view, rect)?;
                Some([p.x as f64, p.y as f64])
            })
            .collect::<Option<Vec<_>>>()?;
    }
    project_photo(&mut region, source, view, rect);
    Some(region)
}

pub fn projected(
    project: &Project,
    index: usize,
    time: f32,
    view: &crate::geo::View,
    rect: Rect,
) -> Option<Region> {
    let (source, region) = evaluated(project, index, time)?;
    let source = source.as_deref();
    if view.globe_factor() > 0.
        && let Some(source @ Layer::Overlay { media, .. }) = source
        && !media.screen
    {
        return globe_projected(region, source, view, rect);
    }
    project_points(region, source, view, rect)
}
pub fn source_time(project: &Project, index: usize, time: f32) -> Option<f32> {
    crate::tracking::source_at(project, project.meta(index).attachment.as_ref()?, time)
        .map(|(_, time)| time)
}

pub(crate) fn photo_aspect(project: &Project, index: usize, time: f32) -> Option<f64> {
    let Layer::Region(region) = project.layers.get(index)? else {
        return None;
    };
    match region.footage? {
        Space::Track => {
            let binding = project.meta(index).attachment?;
            let (owner, _) = crate::tracking::source_at(project, &binding, time)?;
            let Layer::Overlay { aspect, .. } = project.layers.get(owner)? else {
                return None;
            };
            Some(f64::from(*aspect).recip())
        }
        Space::Screen => {
            let [width, height] = project.export.size();
            Some(f64::from(width) / f64::from(height))
        }
    }
}
fn footage_uv_at(
    project: &Project,
    index: usize,
    time: f32,
    view: &crate::geo::View,
    rect: Rect,
    point: Pos2,
) -> Option<[f64; 2]> {
    let binding = project.meta(index).attachment?;
    let (owner, _) = crate::tracking::source_at(project, &binding, time)?;
    let pose = crate::media_motion::pose(project, owner, time)?;
    let layer = pose.as_ref();
    let Layer::Overlay { media, .. } = layer else {
        return None;
    };
    let uv = crate::scene::media_uv_at(view, rect, layer, point)?;
    if !uv.iter().all(|v| (0.0..=1.0).contains(v)) {
        return None;
    }
    Some([
        (media.crop[0] + uv[0] * (media.crop[2] - media.crop[0])) as f64,
        (media.crop[1] + uv[1] * (media.crop[3] - media.crop[1])) as f64,
    ])
}
fn vertex_at(
    project: &Project,
    index: usize,
    time: f32,
    view: &crate::geo::View,
    rect: Rect,
    point: Pos2,
) -> Option<[f64; 2]> {
    let Layer::Region(r) = project.layers.get(index)? else {
        return None;
    };
    match r.footage? {
        Space::Track => canonical_at(
            project,
            project.meta(index).attachment.as_ref()?,
            time,
            view,
            rect,
            point,
        ),
        Space::Screen => Some([
            ((point.x - rect.left()) / rect.width()) as f64,
            ((point.y - rect.top()) / rect.height()) as f64,
        ]),
    }
}
#[allow(clippy::too_many_arguments)]
pub fn edit_vertex(
    project: &mut Project,
    index: usize,
    ring: usize,
    vertex: usize,
    time: f32,
    view: &crate::geo::View,
    rect: Rect,
    point: Pos2,
    frame: bool,
) -> bool {
    if project.locked(index) || project.hidden(index) {
        return false;
    }
    let Some(Layer::Region(original)) = project.layers.get(index) else {
        return false;
    };
    let mut candidate = original.clone();
    if frame {
        if candidate.footage != Some(Space::Track) {
            return false;
        }
        let Some((_, stamp, uv)) = footage_geometry(project, index, time) else {
            return false;
        };
        let mut rings = (0..uv.ring_names().len())
            .map(|i| uv.ring(i).unwrap().clone())
            .collect::<Vec<_>>();
        let Some(p) = footage_uv_at(project, index, time, view, rect, point) else {
            return false;
        };
        let Some(target) = rings.get_mut(ring).and_then(|p| p.get_mut(vertex)) else {
            return false;
        };
        *target = p;
        if crate::footage_keys::insert(
            &mut candidate,
            crate::footage_keys::Key { time: stamp, rings },
        )
        .is_err()
        {
            return false;
        }
    } else {
        if !candidate.vertex_keys.is_empty() {
            return false;
        }
        let Some(p) = vertex_at(project, index, time, view, rect, point) else {
            return false;
        };
        let Some(target) = candidate.ring_mut(ring).and_then(|p| p.get_mut(vertex)) else {
            return false;
        };
        *target = p;
        if !valid_region(&candidate) {
            return false;
        }
    }
    project.layers[index] = Layer::Region(candidate);
    true
}
/// Locate a saved source timestamp on explicit split-owner segments for inspector key navigation.
pub fn time_to_scene(project: &Project, index: usize, stamp: f32) -> Option<f32> {
    let binding = project.meta(index).attachment?;
    for id in std::iter::once(&binding.owner).chain(&binding.segments) {
        let owner = project.meta.iter().position(|m| m.id == *id)?;
        let Layer::Overlay {
            media, start, end, ..
        } = &project.layers[owner]
        else {
            continue;
        };
        let video = media.video.as_ref()?;
        if !stamp.is_finite()
            || stamp < video.trim
            || stamp > video.trim + video.play_len() * video.speed
        {
            continue;
        }
        let scene = *start + (stamp - video.trim) / video.speed;
        if scene >= *start - 0.0001 && scene <= *end && (scene < *end || *end >= project.duration) {
            return Some(scene);
        }
    }
    None
}
pub fn capture_key(project: &mut Project, index: usize, time: f32) -> bool {
    if project.locked(index) || project.hidden(index) {
        return false;
    }
    let Some((_, stamp, uv)) = footage_geometry(project, index, time) else {
        return false;
    };
    let rings = (0..uv.ring_names().len())
        .map(|i| uv.ring(i).unwrap().clone())
        .collect();
    let Some(Layer::Region(r)) = project.layers.get_mut(index) else {
        return false;
    };
    crate::footage_keys::insert(r, crate::footage_keys::Key { time: stamp, rings }).is_ok()
}
#[allow(clippy::too_many_arguments)]
pub fn insert_vertex(
    project: &mut Project,
    index: usize,
    ring: usize,
    after: usize,
    time: f32,
    view: &crate::geo::View,
    rect: Rect,
    point: Pos2,
) -> bool {
    if project.locked(index) || project.hidden(index) {
        return false;
    }
    let Some(p) = vertex_at(project, index, time, view, rect, point) else {
        return false;
    };
    let Some(Layer::Region(original)) = project.layers.get(index) else {
        return false;
    };
    if !original.vertex_keys.is_empty() {
        return false;
    }
    let mut r = original.clone();
    let Some(points) = r.ring_mut(ring) else {
        return false;
    };
    if points.len() >= 512 || after >= points.len() {
        return false;
    }
    points.insert(after + 1, p);
    if let Some(cuts) = r
        .footage_cut_edges
        .as_mut()
        .and_then(|cuts| cuts.get_mut(ring))
    {
        cuts.insert(after + 1, cuts[after]);
    }
    if !valid_region(&r) {
        return false;
    }
    project.layers[index] = Layer::Region(r);
    true
}
pub fn remove_vertex(project: &mut Project, index: usize, ring: usize, vertex: usize) -> bool {
    if project.locked(index) || project.hidden(index) {
        return false;
    }
    let Some(Layer::Region(original)) = project.layers.get(index) else {
        return false;
    };
    if !original.vertex_keys.is_empty() {
        return false;
    }
    let mut r = original.clone();
    let Some(points) = r.ring_mut(ring) else {
        return false;
    };
    if points.len() <= 3 || vertex >= points.len() {
        return false;
    }
    let previous = (vertex + points.len() - 1) % points.len();
    points.remove(vertex);
    if let Some(cuts) = r
        .footage_cut_edges
        .as_mut()
        .and_then(|cuts| cuts.get_mut(ring))
    {
        cuts[previous] |= cuts[vertex];
        cuts.remove(vertex);
    }
    if !valid_region(&r) {
        return false;
    }
    project.layers[index] = Layer::Region(r);
    true
}
pub fn clip_shapes(
    project: &Project,
    index: usize,
    time: f32,
    view: &crate::geo::View,
    rect: Rect,
) -> Option<Vec<Vec<Pos2>>> {
    let Layer::Region(r) = project.layers.get(index)? else {
        return None;
    };
    match r.footage? {
        Space::Track => {
            let (owner, _) = crate::tracking::source_at(
                project,
                project.meta(index).attachment.as_ref()?,
                time,
            )?;
            crate::scene::media_surface_shapes(
                view,
                rect,
                crate::media_motion::pose(project, owner, time)?.as_ref(),
            )
        }
        Space::Screen => {
            if let Some(cells) = &r.footage_bounds {
                Some(
                    cells
                        .iter()
                        .map(|p| {
                            p.iter()
                                .map(|p| {
                                    egui::pos2(
                                        (rect.left() as f64 + p[0] * rect.width() as f64) as f32,
                                        (rect.top() as f64 + p[1] * rect.height() as f64) as f32,
                                    )
                                })
                                .collect()
                        })
                        .collect(),
                )
            } else {
                Some(vec![vec![
                    rect.left_top(),
                    rect.right_top(),
                    rect.right_bottom(),
                    rect.left_bottom(),
                ]])
            }
        }
    }
}
pub fn frozen(
    project: &Project,
    index: usize,
    time: f32,
    view: &crate::geo::View,
    rect: Rect,
) -> Option<Region> {
    if !rect.is_positive() {
        return None;
    }
    let bounds = clip_shapes(project, index, time, view, rect)?
        .into_iter()
        .map(|cell| {
            cell.into_iter()
                .map(|p| {
                    [
                        (p.x as f64 - rect.left() as f64) / rect.width() as f64,
                        (p.y as f64 - rect.top() as f64) / rect.height() as f64,
                    ]
                })
                .collect()
        })
        .collect();
    let mut r = projected(project, index, time, view, rect)?;
    let normalize = |p: [f64; 2]| {
        [
            (p[0] - rect.left() as f64) / rect.width() as f64,
            (p[1] - rect.top() as f64) / rect.height() as f64,
        ]
    };
    for i in 0..r.ring_names().len() {
        for p in r.ring_mut(i)? {
            *p = normalize(*p);
        }
    }
    r.footage_photo = r
        .footage_photo
        .and_then(|photo| photo.transform(|p| Some(normalize(p))))
        .filter(|photo| photo.valid());
    if let Some(patch) = &mut r.footage_photo_patch {
        std::sync::Arc::make_mut(patch).transform(normalize);
    }
    r.footage_bounds = Some(bounds);
    r.footage = Some(Space::Screen);
    r.vertex_keys.clear();
    if !valid_region(&r) {
        return None;
    }
    Some(r)
}
pub fn valid_ring(points: &[[f64; 2]]) -> bool {
    valid_ring_with_limit(points, MAX_RING_VERTICES)
}

fn valid_ring_with_limit(points: &[[f64; 2]], limit: usize) -> bool {
    if !(3..=limit).contains(&points.len())
        || !points
            .iter()
            .flatten()
            .all(|v| v.is_finite() && v.abs() <= 10000.0)
    {
        return false;
    }
    let cross = |a: [f64; 2], b: [f64; 2], c: [f64; 2]| {
        (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
    };
    let mut area = 0.0;
    for i in 0..points.len() {
        let (a, b) = (points[i], points[(i + 1) % points.len()]);
        if (a[0] - b[0]).hypot(a[1] - b[1]) < 1e-8 {
            return false;
        }
        area += a[0] * b[1] - b[0] * a[1];
        for j in i + 1..points.len() {
            if j == i + 1 || (i == 0 && j == points.len() - 1) {
                continue;
            }
            let (c, d) = (points[j], points[(j + 1) % points.len()]);
            if cross(a, b, c) * cross(a, b, d) <= 0.0
                && cross(c, d, a) * cross(c, d, b) <= 0.0
                && a[0].min(b[0]) <= c[0].max(d[0])
                && c[0].min(d[0]) <= a[0].max(b[0])
                && a[1].min(b[1]) <= c[1].max(d[1])
                && c[1].min(d[1]) <= a[1].max(b[1])
            {
                return false;
            }
        }
    }
    area.abs() > 1e-10
}
pub fn valid_region(r: &Region) -> bool {
    if let Some(cells) = &r.footage_bounds
        && crate::surface_clip::ClipSet::new(
            cells
                .iter()
                .map(|p| {
                    p.iter()
                        .map(|p| egui::pos2(p[0] as f32, p[1] as f32))
                        .collect()
                })
                .collect(),
        )
        .is_none()
    {
        return false;
    }

    if !r.curve.is_empty()
        && (r.curve.len() != r.points.len()
            || !r
                .curve
                .iter()
                .flatten()
                .all(|v| v.is_finite() && v.abs() <= 10000.0))
    {
        return false;
    }
    let rings = || {
        r.polygons().flat_map(|(outer, holes)| {
            std::iter::once(outer).chain(holes.iter().map(Vec::as_slice))
        })
    };
    if let Some(cuts) = &r.footage_cut_edges {
        if r.footage != Some(Space::Screen)
            || !r.curve.is_empty()
            || rings().count() != cuts.len()
            || rings().map(<[_]>::len).sum::<usize>() > 8192
        {
            return false;
        }
        return rings().zip(cuts).enumerate().all(|(i, (ring, cut))| {
            cut.len() == ring.len()
                && ((i == 0 && ring.is_empty() && !r.parts.is_empty())
                    || valid_ring_with_limit(ring, 4096))
        });
    }
    rings().map(<[_]>::len).sum::<usize>() <= 4096 && rings().all(valid_ring)
}
pub fn drawing_points(
    project: &Project,
    drawing: &Drawing,
    points: &[[f64; 2]],
    time: f32,
    view: &crate::geo::View,
    rect: Rect,
) -> Option<Vec<Pos2>> {
    let (owner, plane) = plane(project, &drawing.binding, time)?;
    let pose = crate::media_motion::pose(project, owner, time)?;
    let layer = pose.as_ref();
    points
        .iter()
        .map(|p| {
            let p = plane.project(*p)?;
            screen_point(Some(layer), p, view, rect)
        })
        .collect()
}
pub fn drawing_window(ctx: &egui::Context, app: &mut crate::app::App) {
    let Some(drawing) = &app.footage_draw else {
        return;
    };
    let count = drawing.points.len();
    let line = drawing.line;
    let mut finish = false;
    let mut cancel = false;
    let mut remove = false;
    let mut open = true;
    let title = if line { "Draw footage line" } else { "Draw footage region" };
    let centre = ctx.content_rect().center();
    crate::theme::popup(ctx, title, centre, 360.0, &mut open, |ui| {
        ui.label(format!("{count} vertices"));
        ui.horizontal(|ui| {
            finish = ui
                .add_enabled(
                    count >= if line { 2 } else { 3 },
                    egui::Button::new(if line { "Finish line" } else { "Finish region" }),
                )
                .clicked();
            remove = ui
                .add_enabled(count > 0, egui::Button::new("Remove last point"))
                .clicked();
            cancel = ui.button("Cancel").clicked();
        });
    });
    if remove && let Some(drawing) = &mut app.footage_draw {
        drawing.remove_last();
    }
    if finish {
        app.finish_footage_region();
    }
    if cancel || !open {
        app.footage_draw = None;
    }
}
pub fn video_controls(ui: &mut egui::Ui, app: &mut crate::app::App, index: usize) {
    let Some(Layer::Overlay { media, .. }) = app.project.layers.get(index) else {
        return;
    };
    let Some(video) = &media.video else {
        return;
    };
    let choices = app
        .project
        .tracking
        .tracks
        .iter()
        .filter(|t| t.asset == video.asset_id)
        .map(|t| (t.id.clone(), t.name.clone()))
        .collect::<Vec<_>>();
    if choices.is_empty() {
        return;
    }
    crate::theme::section(ui, "Footage shapes");
    let key = egui::Id::unique(("footage-region-track", app.project.meta(index).id.0));
    let mut selected = ui
        .data(|d| d.get_temp::<crate::tracking::TrackId>(key))
        .filter(|id| choices.iter().any(|(k, _)| k == id))
        .unwrap_or_else(|| choices[0].0.clone());
    egui::ComboBox::from_id_salt("footage-region-track")
        .selected_text(choices.iter().find(|(id, _)| *id == selected).map_or(
            "Track",
            |(_, name)| {
                if name.is_empty() {
                    "Motion track"
                } else {
                    name
                }
            },
        ))
        .show_ui(ui, |ui| {
            for (id, name) in &choices {
                ui.selectable_value(
                    &mut selected,
                    id.clone(),
                    if name.is_empty() {
                        "Motion track"
                    } else {
                        name
                    },
                );
            }
        });
    ui.data_mut(|d| d.insert_temp(key, selected.clone()));
    let binding = Binding {
        owner: app.project.meta(index).id,
        track: selected,
        ..Default::default()
    };
    let valid = crate::tracking::resolve_projective(&app.project, &binding, app.playhead).is_some();
    if ui
        .add_enabled(
            valid && !app.project.locked(index),
            egui::Button::new("Draw tracked region…"),
        )
        .clicked()
    {
        app.begin_footage_region(binding.clone());
    }
    if ui
        .add_enabled(
            valid && !app.project.locked(index),
            egui::Button::new("Draw tracked line…"),
        )
        .clicked()
    {
        app.begin_footage_line(binding);
    }
}
fn frame_key(id: crate::tracking::LayerId) -> egui::Id {
    egui::Id::unique(("footage-frame-edit", id.0))
}
pub fn frame_mode(ctx: &egui::Context, id: crate::tracking::LayerId) -> bool {
    ctx.data(|d| d.get_temp::<bool>(frame_key(id)))
        .unwrap_or(false)
}
pub fn editing_frame(ctx: &egui::Context, project: &Project, index: usize) -> bool {
    matches!(project.layers.get(index),Some(Layer::Region(r)) if r.footage==Some(Space::Track))
        && frame_mode(ctx, project.meta(index).id)
}
pub fn set_frame_mode(ctx: &egui::Context, id: crate::tracking::LayerId, value: bool) {
    ctx.data_mut(|d| d.insert_temp(frame_key(id), value));
}
pub fn geometry_controls(ui: &mut egui::Ui, app: &mut crate::app::App, index: usize) {
    let Some(Layer::Region(region)) = app.project.layers.get(index) else {
        return;
    };
    let Some(space) = region.footage else {
        return;
    };
    let original = region.clone();
    let rect = app.map_rect;
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return;
    }
    let view = app.view(rect);
    let time = app.playhead;
    let locked = app.project.locked(index);
    let id = app.project.meta(index).id;
    let stamp = source_time(&app.project, index, time);
    let projected = projected(&app.project, index, time, &view, rect);
    let manual = stamp.is_some_and(|t| crate::footage_keys::at(&original, t).is_some());
    crate::theme::section(ui, "Footage geometry");
    let mut clip = original.clip_footage;
    if ui.add_enabled(!locked,egui::Checkbox::new(&mut clip,"Clip to footage surface")).on_hover_text("Use crop, fit and perspective boundaries. Source opacity and removal masks stay separate.").changed() && let Some(Layer::Region(r))=app.project.layers.get_mut(index){r.clip_footage=clip;}

    let mut feather = original.footage_feather;
    if crate::theme::labeled(ui, "Fill feather", |ui| {
        ui.add_enabled(!locked, egui::Slider::new(&mut feather, 0.0..=100.0))
    })
    .on_hover_text(
        "Inward fill/photo fade in 1080p pixels, including holes. Borders and labels stay crisp.",
    )
    .changed()
        && let Some(Layer::Region(r)) = app.project.layers.get_mut(index)
    {
        r.footage_feather = feather;
    }

    if let Some(mut binding) = app.project.meta(index).attachment {
        if manual {
            ui.label(format!(
                "Footage {:.3} s | Manual vertex key",
                stamp.unwrap()
            ));
        } else if let Some((_, sample)) =
            crate::tracking::resolve_projective(&app.project, &binding, time)
        {
            ui.label(format!(
                "Footage {:.3} s | {:.0}% confidence",
                sample.time,
                sample.confidence * 100.0
            ));
        } else {
            ui.colored_label(
                egui::Color32::LIGHT_RED,
                "No valid geometry at this time. Region is hidden.",
            );
        }
        if crate::inspector::advanced(ui) && crate::theme::labeled(ui, "Minimum confidence", |ui| {
            ui.add_enabled(
                !locked,
                egui::Slider::new(&mut binding.min_confidence, 0.0..=1.0),
            )
        })
        .changed()
        {
            app.project.meta_mut(index).attachment = Some(binding);
        }
        if ui
            .add_enabled(
                !locked && projected.is_some(),
                egui::Button::new("Detach and freeze region"),
            )
            .clicked()
        {
            crate::tracking::detach_text(&mut app.project, index, time, &view, rect);
            return;
        }
    } else {
        ui.weak("Detached region | Fixed on frame");
    }
    if !crate::inspector::advanced(ui) { return; }
    let mut frame = space == Space::Track && frame_mode(ui.ctx(), id);
    {
        if space == Space::Track {
            if ui.checkbox(&mut frame, "Fix this footage frame").changed() {
                set_frame_mode(ui.ctx(), id, frame);
                if frame {
                    app.playing = false;
                }
            }
            ui.label(format!("{} vertex keys", original.vertex_keys.len()));
            let times = original
                .vertex_keys
                .iter()
                .map(|k| k.time)
                .collect::<Vec<_>>();
            let current = stamp.and_then(|t| {
                times
                    .iter()
                    .copied()
                    .find(|k| (*k - t).abs() < crate::footage_keys::EPS)
            });
            let previous = stamp
                .and_then(|t| {
                    times
                        .iter()
                        .rev()
                        .copied()
                        .find(|k| *k < t - crate::footage_keys::EPS)
                })
                .and_then(|t| time_to_scene(&app.project, index, t));
            let next = stamp
                .and_then(|t| {
                    times
                        .iter()
                        .copied()
                        .find(|k| *k > t + crate::footage_keys::EPS)
                })
                .and_then(|t| time_to_scene(&app.project, index, t));
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(previous.is_some(), egui::Button::new("Previous key"))
                    .clicked()
                {
                    app.playhead = previous.unwrap();
                    app.playing = false;
                }
                if ui
                    .add_enabled(next.is_some(), egui::Button::new("Next key"))
                    .clicked()
                {
                    app.playhead = next.unwrap();
                    app.playing = false;
                }
            });
            if ui
                .add_enabled(
                    !locked && projected.is_some(),
                    egui::Button::new("Add / update vertex key here"),
                )
                .clicked()
            {
                app.playing = false;
                capture_key(&mut app.project, index, time);
            }
            if ui
                .add_enabled(
                    !locked && current.is_some(),
                    egui::Button::new("Delete this vertex key"),
                )
                .clicked()
                && let Some(Layer::Region(r)) = app.project.layers.get_mut(index)
            {
                app.playing = false;
                r.vertex_keys
                    .retain(|k| (k.time - current.unwrap()).abs() >= crate::footage_keys::EPS);
            }
            if ui
                .add_enabled(
                    !locked && !times.is_empty(),
                    egui::Button::new("Clear all vertex keys"),
                )
                .clicked()
                && let Some(Layer::Region(r)) = app.project.layers.get_mut(index)
            {
                app.playing = false;
                r.vertex_keys.clear();
            }
        }
    }
    let Some(projected) = projected else {
        return;
    };
    let ring = app.region_ring.min(original.ring_names().len() - 1);
    let Some(points) = projected.ring(ring) else {
        return;
    };
    let mut edit = None;
    let mut remove = None;
    let mut add = false;
    let topology = original.vertex_keys.is_empty() && !frame;
    egui::CollapsingHeader::new("Vertices on frame")
        .default_open(true)
        .show(ui, |ui| {
            ui.add_enabled_ui(
                !locked && (frame || original.vertex_keys.is_empty()),
                |ui| {
                    for (i, p) in points.iter().enumerate() {
                        ui.push_id(i, |ui| {
                            let mut xy = [
                                (p[0] - rect.left() as f64) / rect.width() as f64 * 100.0,
                                (p[1] - rect.top() as f64) / rect.height() as f64 * 100.0,
                            ];
                            let mut changed = false;
                            ui.horizontal(|ui| {
                                ui.label(format!("{}", i + 1));
                                for (axis, name) in ["X ", "Y "].iter().enumerate() {
                                    changed |= ui
                                        .add(
                                            egui::DragValue::new(&mut xy[axis])
                                                .prefix(*name)
                                                .suffix("%")
                                                .speed(0.1),
                                        )
                                        .changed();
                                }
                                if ui
                                    .add_enabled(
                                        topology && points.len() > 3,
                                        egui::Button::new(crate::theme::icon::MINUS),
                                    )
                                    .on_hover_text("Remove this point")
                                    .clicked()
                                {
                                    remove = Some(i);
                                }
                            });
                            if changed {
                                edit = Some((
                                    i,
                                    egui::pos2(
                                        rect.left() + xy[0] as f32 / 100.0 * rect.width(),
                                        rect.top() + xy[1] as f32 / 100.0 * rect.height(),
                                    ),
                                ));
                            }
                        });
                    }
                    add = ui
                        .add_enabled(
                            topology && points.len() < 512,
                            egui::Button::new("Add midpoint on closing edge"),
                        )
                        .clicked();
                },
            );
        });
    let mut rejected = false;
    if let Some((vertex, point)) = edit {
        app.playing = false;
        rejected = !edit_vertex(
            &mut app.project,
            index,
            ring,
            vertex,
            time,
            &view,
            rect,
            point,
            frame,
        );
    }
    if let Some(vertex) = remove {
        app.playing = false;
        rejected = !remove_vertex(&mut app.project, index, ring, vertex);
    }
    if add {
        app.playing = false;
        let (a, b) = (points.last().unwrap(), points.first().unwrap());
        let point = egui::pos2(((a[0] + b[0]) * 0.5) as f32, ((a[1] + b[1]) * 0.5) as f32);
        rejected = !insert_vertex(
            &mut app.project,
            index,
            ring,
            points.len() - 1,
            time,
            &view,
            rect,
            point,
        );
    }
    if rejected {
        ui.colored_label(
            egui::Color32::LIGHT_RED,
            "Keep vertices on visible footage and avoid crossing edges.",
        );
    }
}
#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::project::{Layer, LayerMeta, Project, Region};
    use crate::tracking::{Binding, Pose, Sample, Track};
    pub(crate) fn fixture() -> (Project, egui::Rect, crate::geo::View) {
        let mut source =
            Layer::new_overlay([0.0, 0.0], String::new(), 0.75, "Footage".into(), 10.0);
        if let Layer::Overlay { media, .. } = &mut source {
            media.screen = true;
            media.width = 1.0;
            media.height = 1.0;
            media.video = Some(crate::video::VideoClip {
                path: "fixture.mkv".into(),
                duration: 2.0,
                ..Default::default()
            });
        }
        let mut project = Project {
            layers: vec![source],
            duration: 2.0,
            ..Default::default()
        };
        project.ensure_ids();
        let Layer::Overlay { media, .. } = &project.layers[0] else {
            panic!()
        };
        let asset = media.video.as_ref().unwrap().asset_id.clone();
        let track = project
            .tracking
            .insert(Track {
                asset,
                corrections: vec![
                    Sample::default(),
                    Sample {
                        time: 1.0,
                        pose: Pose {
                            center: [0.6, 0.5],
                            ..Default::default()
                        },
                        ..Default::default()
                    },
                ],
                intervals: vec![[0.0, 2.0]],
                ..Default::default()
            })
            .unwrap();
        let mut r = Region::new(
            "Tracked area".into(),
            vec![[0.2, 0.2], [0.4, 0.2], [0.3, 0.4]],
        );
        r.footage = Some(Space::Track);
        r.end = 2.0;
        let binding = Binding {
            owner: project.meta(0).id,
            track,
            ..Default::default()
        };
        project.insert_layer(
            1,
            Layer::Region(r),
            LayerMeta {
                attachment: Some(binding),
                ..Default::default()
            },
        );
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let view = crate::geo::View::new(
            &crate::project::Camera {
                center: [0.0, 0.0],
                zoom: 2.0,
                bearing: 0.0,
                pitch: 0.0,
            },
            [800.0, 600.0],
            false,
        );
        (project, rect, view)
    }
    #[test]
    fn tracked_polygon_survives_when_its_vertices_cross_the_globe_horizon() {
        let (mut project, rect, _) = fixture();
        let Layer::Overlay {
            media,
            center,
            width_km,
            ..
        } = &mut project.layers[0]
        else {
            panic!()
        };
        media.screen = false;
        *center = [68., 0.];
        *width_km = 5000.;
        let Layer::Region(region) = &mut project.layers[1] else {
            panic!()
        };
        region.points = vec![[0.16, 0.16], [0.91, 0.16], [0.91, 0.84], [0.16, 0.84]];
        region.holes = vec![vec![[0.30, 0.36], [0.46, 0.36], [0.46, 0.64], [0.30, 0.64]]];
        let camera = crate::project::Camera {
            center: [0., 0.],
            zoom: 4.,
            bearing: 0.,
            pitch: 0.,
        };
        let view = crate::geo::View::new(&camera, rect.size().into(), true);
        assert!(crate::scene::media_point(&view, rect, &project.layers[0], [0.91, 0.5]).is_none());
        let r = projected(&project, 1, 0., &view, rect).expect("the visible polygon survives");
        assert_eq!(r.holes.len(), 1);
        let cuts = r.footage_cut_edges.as_ref().unwrap();
        assert!(cuts[0].contains(&true) && cuts[0].contains(&false));
        assert!(cuts[1].iter().all(|&cut| !cut));
        let handles = handles(&project, 1, 0., &view, rect, 0).unwrap();
        assert_eq!(
            handles.iter().map(Option::is_some).collect::<Vec<_>>(),
            [true, false, false, true]
        );
        let (center, radius) = view.globe_disc().unwrap();
        let max = r
            .points
            .iter()
            .map(|p| p[0])
            .fold(f64::NEG_INFINITY, f64::max);
        assert!((max - f64::from(center[0] + radius)).abs() < 0.04);
        let detached = frozen(&project, 1, 0., &view, rect).unwrap();
        assert!(valid_region(&detached));
        let normalized = serde_json::to_string(&detached).unwrap();
        let loaded: Region = serde_json::from_str(&normalized).unwrap();
        assert_eq!(loaded.footage_cut_edges, r.footage_cut_edges);
        assert!(valid_region(&loaded));

        project.layers[1] = Layer::Region(loaded);
        let r = projected(&project, 1, 0., &view, rect).unwrap();
        let edge = r.footage_cut_edges.as_ref().unwrap()[0]
            .iter()
            .position(|&cut| cut)
            .unwrap();
        let [a, b] = [r.points[edge], r.points[(edge + 1) % r.points.len()]];
        let midpoint = egui::pos2(((a[0] + b[0]) / 2.) as f32, ((a[1] + b[1]) / 2.) as f32);
        assert!(insert_vertex(
            &mut project,
            1,
            0,
            edge,
            0.,
            &view,
            rect,
            midpoint
        ));
        let Layer::Region(region) = &project.layers[1] else {
            panic!()
        };
        assert!(region.footage_cut_edges.as_ref().unwrap()[0][edge + 1]);
        assert!(remove_vertex(&mut project, 1, 0, edge + 1));
        let Layer::Region(region) = &project.layers[1] else {
            panic!()
        };
        assert_eq!(region.footage_cut_edges, r.footage_cut_edges);
    }

    #[test]
    fn partly_visible_globe_source_keeps_visible_clip_cells_without_full_quad() {
        let (mut project, rect, _) = fixture();
        if let Layer::Overlay {
            media,
            center,
            width_km,
            ..
        } = &mut project.layers[0]
        {
            media.screen = false;
            *center = [70.0, 0.0];
            *width_km = 4000.0;
        }
        let view = crate::geo::View::new(
            &crate::project::Camera {
                center: [0.0, 0.0],
                zoom: 4.0,
                bearing: 0.0,
                pitch: 0.0,
            },
            rect.size().into(),
            true,
        );
        assert!(crate::scene::overlay_quad(&view, rect, &project.layers[0]).is_none());
        let cells = clip_shapes(&project, 1, 1.0, &view, rect).unwrap();
        let (center, radius) = view.globe_disc().unwrap();
        let right = cells
            .iter()
            .flatten()
            .map(|p| p.x)
            .fold(f32::NEG_INFINITY, f32::max);
        assert!(
            (right - center[0] - radius).abs() < 0.035,
            "surface ends at {right}"
        );
        assert!(crate::scene::overlay_hit(
            &view,
            rect,
            &project.layers[0],
            egui::pos2(center[0] + radius - 0.1, center[1]),
        ));
        assert!(!crate::scene::overlay_hit(
            &view,
            rect,
            &project.layers[0],
            egui::pos2(center[0] + radius + 0.1, center[1]),
        ));
        assert!(crate::surface_clip::ClipSet::new(cells).is_some());
    }

    #[test]
    fn feather_width_survives_detach_and_defaults_for_old_files() {
        let (mut project, rect, view) = fixture();
        if let Layer::Region(r) = &mut project.layers[1] {
            r.footage_feather = 42.0;
        }
        assert!(crate::tracking::detach_text(
            &mut project,
            1,
            1.0,
            &view,
            rect
        ));
        let Layer::Region(r) = &project.layers[1] else {
            panic!()
        };
        assert_eq!(r.footage_feather, 42.0);
        let mut json = serde_json::to_value(r).unwrap();
        json.as_object_mut().unwrap().remove("footage_feather");
        let legacy: Region = serde_json::from_value(json).unwrap();
        assert_eq!(legacy.footage_feather, 0.0);
        let loaded: Project =
            serde_json::from_str(&serde_json::to_string(&project).unwrap()).unwrap();
        assert_eq!(loaded, project);
    }

    #[test]
    fn footage_surface_bounds_survive_detach_source_delete_and_reload() {
        let (mut project, rect, view) = fixture();
        if let Layer::Overlay {
            media, rotation, ..
        } = &mut project.layers[0]
        {
            media.width = 0.5;
            media.height = 0.5;
            *rotation = 20.0;
            media.warp.corners = [[0.1, 0.1], [0.9, 0.0], [1.0, 1.0], [0.0, 0.9]];
        }
        let before = clip_shapes(&project, 1, 1.0, &view, rect).unwrap();
        assert_eq!(before.len(), 1);
        assert_eq!(before[0].len(), 4);
        assert!(crate::tracking::detach_text(
            &mut project,
            1,
            1.0,
            &view,
            rect
        ));
        let Layer::Region(r) = &project.layers[1] else {
            panic!()
        };
        assert!(r.footage_bounds.is_some());
        assert!(r.clip_footage);
        project.remove_layer(0);
        let loaded: Project =
            serde_json::from_str(&serde_json::to_string(&project).unwrap()).unwrap();
        let after = clip_shapes(&loaded, 0, 1.0, &view, rect).unwrap();
        for (a, b) in before.iter().flatten().zip(after.iter().flatten()) {
            assert!(a.distance(*b) < 0.001);
        }
    }

    #[test]
    fn vertex_frame_corrections_keep_footage_clock_reanalysis_and_manual_loss_frame() {
        let (mut project, rect, view) = fixture();
        assert!(capture_key(&mut project, 1, 0.0));
        assert!(edit_vertex(
            &mut project,
            1,
            0,
            0,
            1.0,
            &view,
            rect,
            egui::pos2(320.0, 120.0),
            true
        ));
        let r = projected(&project, 1, 0.5, &view, rect).unwrap();
        assert!((r.points[0][0] - 240.0).abs() < 0.001);
        project.tracking.tracks[0].correct(
            1.0,
            Pose {
                center: [0.8, 0.5],
                ..Default::default()
            },
        );
        assert!(
            (projected(&project, 1, 1.0, &view, rect).unwrap().points[0][0] - 320.0).abs() < 0.001
        );
        let saved: Project =
            serde_json::from_str(&serde_json::to_string(&project).unwrap()).unwrap();
        assert_eq!(saved, project);
        if let Layer::Overlay { media, .. } = &mut project.layers[0] {
            media.video.as_mut().unwrap().speed = 2.0;
        }
        assert!(crate::timeline::split_layer(&mut project, 0, 0.25));
        assert!((time_to_scene(&project, 2, 1.0).unwrap() - 0.5).abs() < 0.001);
        assert!(
            (projected(&project, 2, 0.5, &view, rect).unwrap().points[0][0] - 320.0).abs() < 0.001
        );
        project.tracking.tracks[0].corrections.clear();
        project.tracking.tracks[0].intervals.clear();
        assert!(projected(&project, 2, 0.5, &view, rect).is_some());
        assert!(projected(&project, 2, 0.4, &view, rect).is_none());
        assert!(crate::tracking::detach_text(
            &mut project,
            2,
            0.5,
            &view,
            rect
        ));
        let Layer::Region(r) = &project.layers[2] else {
            panic!()
        };
        assert!(r.vertex_keys.is_empty());
        assert_eq!(r.footage, Some(Space::Screen));
    }

    #[test]
    fn footage_region_projects_inverse_maps_and_freezes_all_rings() {
        let (mut project, rect, view) = fixture();
        if let Layer::Region(r) = &mut project.layers[1] {
            r.holes = vec![vec![[0.28, 0.25], [0.32, 0.25], [0.3, 0.3]]];
        }
        let result = projected(&project, 1, 1.0, &view, rect).unwrap();
        assert!(
            (result.points[0][0] - 240.0).abs() < 0.001
                && (result.points[0][1] - 120.0).abs() < 0.001
        );
        assert!((result.holes[0][0][0] - 304.0).abs() < 0.001);
        let binding = project.meta(1).attachment.unwrap();
        let p = canonical_at(
            &project,
            &binding,
            1.0,
            &view,
            rect,
            egui::pos2(240.0, 120.0),
        )
        .unwrap();
        assert!((p[0] - 0.2).abs() < 0.001 && (p[1] - 0.2).abs() < 0.001);
        let saved = serde_json::to_string(&project).unwrap();
        let loaded: Project = serde_json::from_str(&saved).unwrap();
        assert_eq!(projected(&loaded, 1, 1.0, &view, rect), Some(result));
        assert!(crate::tracking::detach_text(
            &mut project,
            1,
            1.0,
            &view,
            rect
        ));
        let Layer::Region(r) = &project.layers[1] else {
            panic!()
        };
        assert_eq!(r.footage, Some(Space::Screen));
        assert!((r.points[0][0] - 0.3).abs() < 0.001);
        project.remove_layer(0);
        assert!(projected(&project, 0, 1.0, &view, rect).is_some());
    }
    #[test]
    fn owner_delete_freezes_footage_region_transactionally_and_undo_restores_binding() {
        let (mut project, rect, view) = fixture();
        let before = project.clone();
        let owner = project.meta(0).id;
        let mut history = crate::timeline::History::default();
        assert!(crate::tracking::delete_owner(
            &mut project,
            owner,
            crate::tracking::DeleteMode::Freeze,
            1.0,
            &view,
            rect
        ));
        assert_eq!(project.layers.len(), 1);
        let Layer::Region(r) = &project.layers[0] else {
            panic!()
        };
        assert_eq!(r.footage, Some(Space::Screen));
        assert!(project.meta(0).attachment.is_none());
        history.commit(before.clone());
        assert!(history.undo(&mut project));
        assert_eq!(project, before);
    }

    #[test]
    fn footage_regions_hide_lost_sources_and_reject_bad_drawing_rings() {
        let (mut project, rect, view) = fixture();
        project.meta_mut(0).hidden = true;
        assert!(projected(&project, 1, 1.0, &view, rect).is_none());
        project.meta_mut(0).hidden = false;
        project.tracking.tracks[0].intervals.clear();
        assert!(projected(&project, 1, 0.5, &view, rect).is_none());
        assert!(valid_ring(&[
            [0.0, 0.0],
            [1.0, 0.0],
            [1.0, 1.0],
            [0.0, 1.0]
        ]));
        assert!(!valid_ring(&[
            [0.0, 0.0],
            [1.0, 1.0],
            [0.0, 1.0],
            [1.0, 0.0]
        ]));
        assert!(!valid_ring(&[[0.0, 0.0], [1.0, 0.0]]));
    }
}
