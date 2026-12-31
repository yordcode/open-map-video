//! Timeline and layers panel: pure editing logic (tested) plus a thin egui `show`.
use crate::anim::{camera_at, map_at, progress};
use crate::geo::{densify, prefix, to_lonlat, to_world};
use crate::project::LayerMeta;
use crate::project::{
    AudioClip, Camera, CameraStop, Ease, ExitFx, Layer, Project, RegionFx, RouteExit, RouteFx,
};
use crate::shortcuts::{Action as Shortcut, Shortcuts};
use crate::theme::{icon, icon_button, icon_toggle};
use eframe::egui::{
    self, Align2, Color32, FontId, Id, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Vec2,
};

mod batch;
mod visual_tracks;
use batch::Batch;

/// Automatic packing is for initial placement only. Remember it before edits.
pub(crate) fn remember_tracks(project: &mut Project) {
    if project.meta.iter().any(|m| m.timeline_track.is_none()) {
        visual_tracks::Layout::new(project).remember(project);
    }
}

/// Draw lower tracks first. Keep layer indices stable for attachments and undo.
pub(crate) fn paint_order(project: &Project) -> Vec<usize> {
    visual_tracks::Layout::new(project)
        .tracks
        .into_iter()
        .rev()
        .flat_map(|track| track.clips)
        .collect()
}

const MIN_LEN: f32 = 0.1;
const LABEL_W: f32 = 176.0;
const LABEL_MIN: f32 = 44.0;
const LABEL_COMPACT: f32 = 78.0;
const RULER_H: f32 = 24.0;
const LANE_H: f32 = 40.0;
/// audio rows are taller so the waveform, fades and volume line can be edited
const AUDIO_H: f32 = 80.0;
const EDGE: f32 = 6.0;

#[derive(Clone, Debug)]
pub struct TimelineView {
    batch: Batch,
    marquee: Option<(Pos2, bool)>,
    visual_drag: Option<(visual_tracks::Layout, bool)>,
    /// clamp 20..=400
    pub px_per_s: f32,
    pub scroll_x: f32,
    /// px the layer rows are scrolled down (the ruler and camera row stay put)
    pub scroll_y: f32,
    pub snap: bool,
    show_clip_names: bool,
    label_width: f32,
    track_drag: Option<TrackDrag>,
    /// clamp 120..=480
    pub height: f32,
}

impl Default for TimelineView {
    fn default() -> Self {
        Self {
            batch: Batch::default(),
            marquee: None,
            visual_drag: None,
            px_per_s: 90.0,
            scroll_x: 0.0,
            scroll_y: 0.0,
            snap: true,
            show_clip_names: true,
            label_width: LABEL_W,
            track_drag: None,
            height: 220.0,
        }
    }
}

impl TimelineView {
    pub(crate) fn reset_workspace_layout(&mut self) {
        self.height = Self::default().height;
        self.label_width = LABEL_W;
        self.scroll_y = 0.0;
        self.show_clip_names = true;
    }

    pub fn batch_len(&self) -> usize {
        self.batch.len()
    }

    pub(crate) fn cancel_marquee(&mut self, ctx: &egui::Context) -> bool {
        if self.marquee.take().is_none() {
            return false;
        }
        ctx.stop_dragging();
        true
    }

    /// Both relative to the lane area's left edge.
    pub fn t_to_x(&self, t: f32) -> f32 {
        t * self.px_per_s - self.scroll_x
    }
    pub fn x_to_t(&self, x: f32) -> f32 {
        (x + self.scroll_x) / self.px_per_s
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Selection {
    None,
    Stop(usize),
    Layer(usize),
    Flag(usize),
    Audio(usize),
    Batch,
}

pub enum Request {
    Snapshot,
    DeleteOwner(crate::tracking::LayerId),
    TrackingTrimBlocked,
    BatchDeleteBlocked,
}

/// The name shown for layer `i`: its timeline name, else its own label.
pub fn display_name(p: &Project, i: usize) -> String {
    let n = p.meta(i).name;
    if n.is_empty() {
        layer_label(&p.layers[i], i)
    } else {
        n
    }
}

/// A layer's own label, or its kind and number when that label is blank (an unnamed pin, an
/// untitled photo card), so no track or clip is left without a name.
pub fn layer_label(l: &Layer, i: usize) -> String {
    let own = own_label(l, i);
    if !own.trim().is_empty() {
        return own;
    }
    let kind = match l {
        Layer::Marker { .. } => "Pin",
        Layer::Title { .. } => "Text",
        Layer::Popup { .. } => "Photo card",
        Layer::Overlay { .. } => "Image",
        Layer::Region(_) => "Area",
        Layer::Model(_) => "Model",
        _ => "Layer",
    };
    format!("{kind} {}", i + 1)
}

fn own_label(l: &Layer, i: usize) -> String {
    match l {
        Layer::Route { flight: true, .. } => format!("Flight {}", i + 1),
        Layer::Route { .. } => format!("Line {}", i + 1),
        Layer::Marker { label, .. } => label
            .lines()
            .find(|line| !line.trim().is_empty())
            .unwrap_or_default()
            .to_owned(),
        Layer::Title { text, .. }
        | Layer::Popup { title: text, .. }
        | Layer::Overlay { name: text, .. } => text.clone(),
        Layer::Region(r) => r.name.clone(),
        Layer::Model(m) => m.asset.name.clone(),
        Layer::Callout { title, .. } => {
            if title.is_empty() {
                "Callout".into()
            } else {
                title.clone()
            }
        }
        Layer::Template { content, .. } => content.label().into(),
        Layer::Chart {
            title,
            chart_type,
            diagram,
            ..
        } => {
            if title.is_empty() {
                crate::chart_diagram::label(*chart_type, diagram.as_deref())
            } else {
                title.clone()
            }
        }
        Layer::Arrow { .. } => format!("Arrow {}", i + 1),
        Layer::TextFx { text, .. } => text
            .split(['\n', '|'])
            .next()
            .unwrap_or_default()
            .to_string(),
    }
}

/// Stable editor colors by tool, independent of the object's authored styling.
pub fn layer_color(layer: &Layer) -> Color32 {
    let [r, g, b] = match layer {
        Layer::Title { .. } => [109, 168, 248],
        Layer::TextFx { .. } => [172, 139, 251],
        Layer::Callout { .. } => [247, 163, 104],
        Layer::Popup { .. } => [70, 196, 196],
        Layer::Overlay { media, .. } if media.video.is_some() => [98, 182, 217],
        Layer::Overlay { .. } => [72, 188, 144],
        Layer::Route { .. } => [241, 194, 90],
        Layer::Marker { .. } => [251, 139, 157],
        Layer::Region(_) => [154, 193, 110],
        Layer::Arrow { .. } => [236, 132, 94],
        Layer::Model(_) => [158, 156, 236],
        Layer::Chart { .. } => [100, 188, 170],
        Layer::Template { content, .. } => content.accent(),
    };
    Color32::from_rgb(r, g, b)
}

/// A clip's fill, its label and icon colour (4.5:1 on the fill) and its edge colour (3:1 on the
/// timeline background `bg`), in both themes.
pub(crate) fn clip_paint(col: Color32, selected: bool, bg: Color32) -> (Color32, Color32, Color32) {
    let fill = bg.lerp_to_gamma(col, if selected { 0.75 } else { 0.4 });
    let (dark_text, light_text) = (Color32::from_gray(18), Color32::WHITE);
    let c = crate::theme::contrast;
    let label = if c(dark_text, fill) >= c(light_text, fill) { dark_text } else { light_text };
    // move the tool colour away from the background until its edge stands out
    let away = if c(light_text, bg) > c(dark_text, bg) { light_text } else { Color32::BLACK };
    let mut edge = col;
    for _ in 0..12 {
        if c(edge, bg) >= 3.0 {
            break;
        }
        edge = edge.lerp_to_gamma(away, 0.25);
    }
    (fill, label, edge)
}

/// Names a custom-drawn timeline item for assistive technology and rings it while it has focus.
fn announce(ui: &egui::Ui, response: &egui::Response, rect: Rect, name: String, selected: bool) {
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, response.enabled(), selected, &name));
    crate::theme::focus_ring(ui, rect, response);
}

/// Clip extent in seconds; legacy markers use the project end.
pub(crate) fn span(l: &Layer, duration: f32) -> (f32, f32) {
    match l {
        Layer::Route { start, end, .. }
        | Layer::Title { start, end, .. }
        | Layer::Popup { start, end, .. }
        | Layer::Overlay { start, end, .. }
        | Layer::Callout { start, end, .. }
        | Layer::Template { start, end, .. }
        | Layer::Chart { start, end, .. }
        | Layer::Arrow { start, end, .. }
        | Layer::TextFx { start, end, .. } => (*start, *end),
        Layer::Model(m) => (m.start, m.end),
        Layer::Region(r) => (r.start, r.end),
        Layer::Marker { appear, end, .. } => (*appear, end.unwrap_or(duration)),
    }
}

pub(crate) fn set_span(l: &mut Layer, s: f32, e: f32) {
    match l {
        Layer::Route { start, end, .. }
        | Layer::Title { start, end, .. }
        | Layer::Popup { start, end, .. }
        | Layer::Overlay { start, end, .. }
        | Layer::Callout { start, end, .. }
        | Layer::Template { start, end, .. }
        | Layer::Chart { start, end, .. }
        | Layer::Arrow { start, end, .. }
        | Layer::TextFx { start, end, .. } => (*start, *end) = (s, e),
        Layer::Model(m) => (m.start, m.end) = (s, e),
        Layer::Region(r) => (r.start, r.end) = (s, e),
        Layer::Marker { appear, end, .. } => {
            *appear = s;
            if end.is_some() {
                *end = Some(e);
            }
        }
    }
}

/// Nearest target within 6 px, otherwise `t` rounded to 0.1 s; `t` unchanged when `on` is false.
pub fn snap(t: f32, targets: &[f32], px_per_s: f32, on: bool) -> f32 {
    if !on {
        return t;
    }
    let best = targets
        .iter()
        .copied()
        .min_by(|a, b| (a - t).abs().total_cmp(&(b - t).abs()));
    match best {
        Some(b) if (b - t).abs() * px_per_s <= 6.0 => b,
        _ => (t * 10.0).round() / 10.0,
    }
}

/// 0, duration, whole seconds, stops, flags, clip edges and the playhead, minus the item being dragged.
/// shortcut: the dragged item's own time is also dropped from the 0/duration/whole-second grid, which
/// costs nothing because the 0.1 s rounding lands on the same spot.
/// Drag guides above the clips: the new start time and the top of the row under the pointer.
fn drag_guides(
    ui: &egui::Ui,
    lanes: Rect,
    row_lanes: Rect,
    x: f32,
    row_top: f32,
    color: Color32,
) -> egui::Painter {
    let fg = ui
        .painter()
        .clone()
        .with_layer_id(egui::LayerId::new(
            egui::Order::Foreground,
            ui.scope_id().with("tl_drag"),
        ))
        .with_clip_rect(lanes);
    let guide = Stroke::new(1.0, color);
    fg.line_segment(
        [Pos2::new(x, lanes.top()), Pos2::new(x, lanes.bottom())],
        guide,
    );
    fg.line_segment(
        [
            Pos2::new(row_lanes.left(), row_top),
            Pos2::new(row_lanes.right(), row_top),
        ],
        guide,
    );
    fg
}

pub fn snap_targets(p: &Project, playhead: f32, exclude: Selection) -> Vec<f32> {
    let mut skip: Vec<f32> = vec![];
    let mut out = vec![playhead];
    for (i, s) in p.stops.iter().enumerate() {
        if exclude == Selection::Stop(i) {
            skip.push(s.t)
        } else {
            out.push(s.t)
        }
    }
    for (i, &f) in p.flags.iter().enumerate() {
        if exclude == Selection::Flag(i) {
            skip.push(f)
        } else {
            out.push(f)
        }
    }
    for (i, l) in p.layers.iter().enumerate() {
        let (s, e) = span(l, p.duration);
        if exclude == Selection::Layer(i) {
            skip.extend([s, e])
        } else {
            out.extend([s, e])
        }
    }
    let grid = (0..=p.duration.floor() as u32)
        .map(|s| s as f32)
        .chain([0.0, p.duration]);
    out.extend(grid.filter(|g| !skip.contains(g)));
    out
}

/// Cuts an audio clip at video time `t` into two clips on the same row.
pub fn split_audio(c: &AudioClip, t: f32) -> Option<(AudioClip, AudioClip)> {
    let (at, len) = (t - c.start, c.play_len());
    if at < MIN_LEN || at > len - MIN_LEN {
        return None;
    }
    let a = AudioClip {
        used: at * c.speed,
        fade_out: 0.0,
        ..c.clone()
    };
    let b = AudioClip {
        start: t,
        trim: c.trim + at * c.speed,
        used: (len - at) * c.speed,
        fade_in: 0.0,
        ..c.clone()
    };
    Some((a, b))
}

/// Moves the clip's start edge by `dt`: the sound stays where it was in time, less (or more) of the file plays.
pub fn trim_audio_start(c: &mut AudioClip, dt: f32) {
    let len = c.play_len();
    let dt = dt.clamp(-(c.trim / c.speed).min(c.start), (len - MIN_LEN).max(0.0));
    (c.start, c.trim, c.used) = (c.start + dt, c.trim + dt * c.speed, (len - dt) * c.speed);
}

pub fn split(p: &Project, i: usize, t: f32) -> Option<(Layer, Layer)> {
    let l = p.layers.get(i)?;
    if matches!(l, Layer::Marker { end: None, .. }) {
        return None;
    }
    let (s, e) = span(l, p.duration);
    if t < s + MIN_LEN || t > e - MIN_LEN {
        return None;
    }
    let (mut a, mut b) = (l.clone(), l.clone());
    set_span(&mut a, s, t);
    set_span(&mut b, t, e);
    match (&mut a, &mut b) {
        (Layer::Overlay { media: ma, .. }, Layer::Overlay { media: mb, .. }) => {
            if let Some(video) = &ma.video {
                let (first, second) = video.split(t - s);
                ma.video = Some(first);
                mb.video = Some(second);
            }
        }

        (Layer::Region(ra), Layer::Region(rb)) if ra.weather_kind().is_none() => {
            ra.exit = ExitFx::None;
            if let Some(card) = &mut rb.video_card {
                card.advance(t - s);
            }
            if let Some(rise) = rb.controls.block_rise_mut(rb.effect) {
                rise.offset += t - s;
            } else if rb.effect == RegionFx::BurningEdge
                && let Some(fire) = &mut rb.controls.burning_edge
            {
                fire.offset += t - s;
            } else if rb.effect == RegionFx::Aura
                && let Some(aura) = &mut rb.controls.aura
            {
                aura.offset += t - s;
            } else if rb.effect == RegionFx::NeonOutline
                && let Some(neon) = &mut rb.controls.neon_outline
            {
                neon.offset += t - s;
            } else if rb.effect == RegionFx::LightSweep
                && let Some(sweep) = &mut rb.controls.light_sweep
            {
                sweep.offset += t - s;
            } else if rb.effect == RegionFx::RippleOut
                && let Some(ripple) = &mut rb.controls.ripple
            {
                ripple.offset += t - s;
            } else if rb.effect == RegionFx::MovingHatch
                && let Some(hatch) = &mut rb.controls.moving_hatch
            {
                hatch.offset += t - s;
            } else if rb.effect == RegionFx::RisingMotes
                && let Some(motes) = &mut rb.controls.rising_motes
            {
                motes.appearance.offset += t - s;
            } else if rb.effect == RegionFx::Sparks
                && let Some(sparks) = &mut rb.controls.sparks
            {
                sparks.offset += t - s;
            } else if rb.effect == RegionFx::FillFromCentre
                && rb.fill_clipped
                && let Some(fill) = &mut rb.controls.centre_fill
            {
                fill.offset += t - s;
            } else if rb.effect == RegionFx::Extrude
                && let Some(extrusion) = &mut rb.controls.extrusion
            {
                extrusion.offset += t - s;
            } else if rb.effect == RegionFx::DataCard {
                crate::region_card::advance_after_cut(rb, t - s);
            } else if t < s + ra.controls.delay {
                rb.controls.delay = (s + ra.controls.delay - t).max(0.0);
            } else {
                rb.controls.delay = 0.0;
                (rb.effect, rb.effect_dur) = (RegionFx::FadeIn, 0.0);
            }
        }
        (
            Layer::Route {
                points: pa,
                flight: fa,
                exit: xa,
                effect_dur: da,
                curve: ca,
                screen: None,
                ..
            },
            Layer::Route {
                points: pb,
                flight: fb,
                effect: eb,
                effect_dur: db,
                curve: cb,
                screen: None,
                ..
            },
        ) => {
            let Layer::Route {
                points,
                flight,
                effect_dur,
                curve,
                ..
            } = l
            else {
                unreachable!()
            };
            // the halves keep the drawn shape as plain points
            ca.clear();
            cb.clear();
            let points = &crate::geo::smooth(points, curve);
            if points.len() < 2 {
                return None;
            }
            // flights are densified first so the cut lies on the great circle
            let pts = if *flight {
                densify(points)
            } else {
                points.clone()
            };
            let world: Vec<_> = pts.iter().map(|&q| to_world(q)).collect();
            let frac = progress(t, s, s + effect_dur) as f64;
            let head = prefix(&world, frac);
            let k = if frac >= 1.0 {
                pts.len()
            } else {
                head.len() - 1
            };
            let cut = if frac >= 1.0 {
                pts[pts.len() - 1]
            } else {
                to_lonlat(head[head.len() - 1])
            };
            *pa = pts[..k].to_vec();
            if frac < 1.0 {
                pa.push(cut);
            }
            *pb = if frac >= 1.0 {
                pts.clone()
            } else {
                std::iter::once(cut)
                    .chain(pts[k..].iter().copied())
                    .collect()
            };
            pb.dedup();
            (*fa, *fb) = (false, false);
            *xa = RouteExit::None;
            *da = da.min(t - s); // the first half has finished drawing by the cut
            if frac >= 1.0 {
                (*eb, *db) = (RouteFx::FadeIn, 0.0); // already fully drawn: nothing left to draw on
            } else {
                *db = (effect_dur - (t - s)).max(0.0); // keep drawing for the remaining time
            }
        }
        _ => {}
    }
    Some((a, b))
}

pub fn request_delete(p: &mut Project, sel: &mut Selection, hist: &mut History) -> Option<Request> {
    if let Selection::Layer(index) = *sel
        && index < p.layers.len()
    {
        let owner = p.meta(index).id;
        if !crate::tracking::followers(p, owner).is_empty() {
            return Some(Request::DeleteOwner(owner));
        }
    }
    edit(p, hist, |p| *sel = delete(p, *sel));
    None
}

pub fn delete(p: &mut Project, sel: Selection) -> Selection {
    match sel {
        Selection::Stop(i) if i < p.stops.len() => drop(p.stops.remove(i)),
        Selection::Layer(i) if i < p.layers.len() => p.remove_layer(i),
        Selection::Flag(i) if i < p.flags.len() => drop(p.flags.remove(i)),
        Selection::Audio(i) if i < p.audio.len() => {
            p.audio.remove(i);
            p.compact_tracks();
        }
        _ => {}
    }
    Selection::None
}

/// Keeps the length, clamps to `[0, duration]`.
pub fn move_clip(start: f32, end: f32, dt: f32, duration: f32) -> (f32, f32) {
    let len = end - start;
    let s = (start + dt).clamp(0.0, (duration - len).max(0.0));
    (s, s + len)
}

/// Minimum length 0.1 s.
pub fn trim(start: f32, end: f32, left: bool, t: f32, duration: f32) -> (f32, f32) {
    if left {
        (t.clamp(0.0, (end - MIN_LEN).max(0.0)), end)
    } else {
        (
            start,
            t.clamp(
                (start + MIN_LEN).min(duration.max(start)),
                duration.max(start + MIN_LEN),
            ),
        )
    }
}

/// Previous or next target; stays put at either end.
pub fn step(targets: &[f32], t: f32, forward: bool) -> f32 {
    let it = targets.iter().copied();
    let found = if forward {
        it.filter(|&x| x > t + 1e-4).min_by(f32::total_cmp)
    } else {
        it.filter(|&x| x < t - 1e-4).max_by(f32::total_cmp)
    };
    found.unwrap_or(t)
}

fn jump_targets(p: &Project) -> Vec<f32> {
    [0.0, p.duration]
        .into_iter()
        .chain(p.stops.iter().map(|s| s.t))
        .chain(p.flags.iter().copied())
        .collect()
}

fn rename_copy(l: &mut Layer) {
    match l {
        Layer::Marker { label: n, .. }
        | Layer::Title { text: n, .. }
        | Layer::Popup { title: n, .. }
        | Layer::Overlay { name: n, .. }
        | Layer::Callout { title: n, .. }
        | Layer::Chart { title: n, .. } => n.push_str(" copy"),
        Layer::Model(m) => m.asset.name.push_str(" copy"),
        Layer::Region(r) => r.name.push_str(" copy"),
        Layer::Template { .. }
        | Layer::Route { .. }
        | Layer::Arrow { .. }
        | Layer::TextFx { .. } => {}
    }
}

/// Moves a clip to start at `at`, keeping its length (markers just reappear at `at`).
fn place(l: &mut Layer, at: f32, duration: f32) {
    let (s, e) = span(l, duration);
    let (s2, e2) = if matches!(l, Layer::Marker { end: None, .. }) {
        (at.clamp(0.0, duration), duration)
    } else {
        move_clip(s, e, at - s, duration)
    };
    set_span(l, s2, e2);
}

pub fn duplicate(p: &mut Project, sel: Selection) -> Selection {
    let d = p.duration;
    match sel {
        Selection::Layer(i) if i < p.layers.len() => {
            let mut l = p.layers[i].clone();
            rename_copy(&mut l);
            let at = span(&l, d).0 + 0.5;
            place(&mut l, at, d);
            let mut m = LayerMeta {
                hidden: false,
                locked: false,
                timeline_track: None,
                ..p.meta(i)
            };
            m.shift_time(span(&l, d).0 - span(&p.layers[i], d).0);
            p.insert_layer(i + 1, l, m);
            Selection::Layer(i + 1)
        }
        Selection::Stop(i) if i < p.stops.len() => {
            let mut s = p.stops[i];
            s.t = (s.t + 0.5).min(d);
            p.stops.insert(i + 1, s);
            Selection::Stop(i + 1)
        }
        _ => sel,
    }
}

/// Clipboard for a single visual layer.
#[derive(Clone, Default, Debug)]
pub struct Clipboard(pub Option<(Layer, LayerMeta)>);

impl Clipboard {
    pub fn copy(&mut self, p: &Project, sel: Selection) {
        if let Selection::Layer(i) = sel {
            self.0 = p.layers.get(i).cloned().map(|l| (l, p.meta(i)));
        }
    }
    pub fn paste(&self, p: &mut Project, at: f32) -> Selection {
        let Some((mut l, mut meta)) = self.0.clone() else {
            return Selection::None;
        };
        let old = span(&l, p.duration).0;
        place(&mut l, at, p.duration);
        meta.shift_time(span(&l, p.duration).0 - old);
        p.insert_layer(p.layers.len(), l, meta);
        Selection::Layer(p.layers.len() - 1)
    }
}

fn keeps_animation_clock(layer: &Layer, meta: &LayerMeta) -> bool {
    !meta.motion.is_empty()
        || meta.model_attachment.is_some()
        || matches!(layer, Layer::Marker { icon, .. } if crate::amenity_animation::drawing(icon).is_some())
        || matches!(layer, Layer::Title { .. } if meta.timing.is_some())
        || matches!(
            layer,
            Layer::Title {
                anim: crate::project::TextAnim::Slide | crate::project::TextAnim::WaterFill,
                ..
            }
        )
        || matches!(layer, Layer::Region(r) if r.weather_kind().is_some())
        || matches!(layer, Layer::Chart {chart_type,..} if chart_type.diagram_ratio().is_some())
        || matches!(
            layer,
            Layer::Template { .. }
                | Layer::Model(_)
                | Layer::TextFx { .. }
                | Layer::Callout { .. }
                | Layer::Overlay { .. }
                | Layer::Route {
                    screen: Some(_),
                    ..
                }
                | Layer::Marker { end: Some(_), .. }
                | Layer::Title { count: Some(_), .. }
                | Layer::Title {
                    anchor: Some(_),
                    map_text: Some(_),
                    ..
                }
        )
}

pub fn split_layer(project: &mut Project, index: usize, time: f32) -> bool {
    project.ensure_ids();
    let Some((a, b)) = split(project, index, time) else {
        return false;
    };
    let mut meta = project.meta(index);
    if meta.animation_span.is_none() && keeps_animation_clock(&project.layers[index], &meta) {
        let (start, end) = span(&project.layers[index], project.duration);
        meta.animation_span = Some([start, end]);
    }
    let owner = meta.id;
    project.layers[index] = a;
    *project.meta_mut(index) = meta.clone();
    project.insert_layer(index + 1, b, meta);
    let segment = project.meta(index + 1).id;
    if matches!(&project.layers[index],Layer::Overlay {media,..} if media.video.is_some()) {
        for meta in &mut project.meta {
            if let Some(binding) = &mut meta.attachment
                && binding.contains_owner(owner)
            {
                binding.segments.push(segment);
                binding.normalize();
            }
        }
    }
    if matches!(&project.layers[index], Layer::Model(_)) {
        for meta in &mut project.meta {
            if let Some(attachment) = &mut meta.model_attachment {
                attachment.link_split(owner, segment);
            }
        }
    }
    true
}

fn trim_would_orphan(p: &Project, t: f32) -> bool {
    let keeps = |i: usize| {
        matches!(p.layers[i], Layer::Marker { end: None, .. })
            || span(&p.layers[i], p.duration).1 > t
    };
    let ids: std::collections::HashSet<_> = p
        .meta
        .iter()
        .enumerate()
        .filter(|(i, _)| *i < p.layers.len() && keeps(*i))
        .map(|(_, meta)| meta.id)
        .collect();
    p.meta.iter().enumerate().any(|(i,meta)|i<p.layers.len() && keeps(i) && (meta.attachment.as_ref().is_some_and(|binding|!ids.contains(&binding.owner) && !binding.segments.iter().any(|id|ids.contains(id))) || meta.model_attachment.as_ref().is_some_and(|a|matches!(&a.source,crate::model_attachment::Source::Model {parent,segments,..} if !ids.contains(parent) && !segments.iter().any(|id|ids.contains(id))))))
}

/// Drops everything before `t` and shifts the rest to start at 0, keeping the camera and map look at the cut.
pub fn trim_before(p: &mut Project, t: f32) -> bool {
    if t <= 0.0 || t >= p.duration - MIN_LEN || trim_would_orphan(p, t) {
        return false;
    }
    p.ensure_ids();
    let last = p
        .stops
        .iter()
        .copied()
        .filter(|s| s.t <= t)
        .max_by(|a, b| a.t.total_cmp(&b.t));
    let elapsed = last.map_or(0., |s| (t - s.t - s.hold).max(0.));
    let first = p.stops.first().copied();
    let cut = first.map(|f| {
        let cam = camera_at(&p.stops, t, f.cam);
        let m = map_at(p, t);
        let (style, labels) = m.from;
        let hold = last.map_or(0.0, |s| (s.t + s.hold - t).max(0.0));
        CameraStop {
            t,
            hold,
            ease: Ease::InOut,
            cam,
            style: Some(style),
            labels: Some(labels),
            dim: m.dim,
            transition: Default::default(),
            zoom_delay: 0.0,
            zoom_dur: None,
            camera_phase: None,
        }
    });
    p.stops.retain(|s| s.t > t);
    p.stops.sort_by(|a, b| a.t.total_cmp(&b.t));
    if elapsed > 0.
        && let Some(next) = p.stops.first_mut()
    {
        let leg_remaining = next.t - t;
        let leg_duration = elapsed + leg_remaining;
        let zoom_start = next.zoom_delay.min(leg_duration);
        let zoom_end = next.zoom_dur.map_or(leg_duration, |duration| {
            (zoom_start + duration).min(leg_duration)
        });
        let [camera, zoom] = next.camera_phase.unwrap_or_default();
        let camera = camera + (1. - camera) * crate::anim::leg_frac(elapsed, 0., leg_duration);
        let zoom = zoom + (1. - zoom) * crate::anim::leg_frac(elapsed, zoom_start, zoom_end);
        next.camera_phase = Some([camera, zoom]);
        let elapsed_zoom = (elapsed - next.zoom_delay).max(0.);
        next.zoom_delay = (next.zoom_delay - elapsed).max(0.);
        next.zoom_dur = next
            .zoom_dur
            .map(|duration| (duration - elapsed_zoom).max(0.));
    }
    p.stops.splice(0..0, cut);
    p.stops.iter_mut().for_each(|s| s.t = (s.t - t).max(0.0));
    p.flags.retain(|&f| f >= t);
    p.flags.iter_mut().for_each(|f| *f -= t);
    let d = p.duration;
    p.meta.resize(p.layers.len(), LayerMeta::default());
    for index in 0..p.layers.len() {
        if p.meta[index].animation_span.is_none()
            && keeps_animation_clock(&p.layers[index], &p.meta[index])
        {
            let (start, end) = span(&p.layers[index], d);
            p.meta[index].animation_span = Some([start, end]);
        }
    }
    let keep: Vec<bool> = p
        .layers
        .iter()
        .map(|l| matches!(l, Layer::Marker { end: None, .. }) || span(l, d).1 > t)
        .collect();
    let mut it = keep.iter();
    p.layers.retain(|_| *it.next().unwrap());
    let mut it = keep.iter();
    p.meta.retain(|_| *it.next().unwrap());
    for meta in &mut p.meta {
        meta.shift_time(-t);
    }
    for l in &mut p.layers {
        let (s, e) = span(l, d);
        if s < t
            && let Layer::Overlay { media, .. } = l
            && let Some(video) = &mut media.video
        {
            let (_, after) = video.split(t - s);
            *video = after;
        }
        if s < t
            && let Layer::Region(r) = l
        {
            if let Some(card) = &mut r.video_card {
                card.advance(t - s);
            }
            match r.effect {
                RegionFx::DataCard => crate::region_card::advance_after_cut(r, t - s),
                RegionFx::Extrude => {
                    if let Some(extrusion) = &mut r.controls.extrusion {
                        extrusion.offset += t - s;
                    }
                }
                RegionFx::FillFromCentre if r.fill_clipped => {
                    if let Some(fill) = &mut r.controls.centre_fill {
                        fill.offset += t - s;
                    }
                }
                RegionFx::Sparks => {
                    if let Some(sparks) = &mut r.controls.sparks {
                        sparks.offset += t - s;
                    }
                }
                RegionFx::RisingMotes => {
                    if let Some(motes) = &mut r.controls.rising_motes {
                        motes.appearance.offset += t - s;
                    }
                }
                RegionFx::MovingHatch => {
                    if let Some(hatch) = &mut r.controls.moving_hatch {
                        hatch.offset += t - s;
                    }
                }
                RegionFx::RippleOut => {
                    if let Some(ripple) = &mut r.controls.ripple {
                        ripple.offset += t - s;
                    }
                }
                _ => {}
            }
        }
        set_span(l, (s - t).max(0.0), e - t);
    }
    p.duration -= t;
    p.validate_attachments();
    true
}

#[derive(Clone, Default)]
pub struct History {
    pub past: Vec<Project>,
    pub future: Vec<Project>,
}

impl History {
    pub fn commit(&mut self, before: Project) {
        self.past.push(before);
        if self.past.len() > 200 {
            self.past.remove(0);
        }
        self.future.clear();
    }
    pub fn undo(&mut self, cur: &mut Project) -> bool {
        let Some(prev) = self.past.pop() else {
            return false;
        };
        self.future.push(std::mem::replace(cur, prev));
        true
    }
    pub fn redo(&mut self, cur: &mut Project) -> bool {
        let Some(next) = self.future.pop() else {
            return false;
        };
        self.past.push(std::mem::replace(cur, next));
        if self.past.len() > 200 {
            self.past.remove(0);
        }
        true
    }
}

// ---------------------------------------------------------------- UI

#[derive(Clone, Copy, PartialEq)]
enum Act {
    Undo,
    Redo,
    Camera,
    Flag,
    Split,
    Snapshot,
    Delete,
    Duplicate,
    Cut,
    Copy,
    Paste,
    TrimBefore,
    SelectAll,
    LayerRow(crate::tracking::LayerId, RowAction),
    AddTrack,
    RemoveTrack(usize),
    ReorderTrack(TrackDrag, TrackDrag),
    DeleteClip(crate::tracking::LayerId),
}

#[derive(Clone, Copy, PartialEq)]
enum RowAction {
    Visibility,
    Lock,
    Move(bool),
}

/// Runs `f` and records the change for undo.
fn edit(p: &mut Project, hist: &mut History, f: impl FnOnce(&mut Project)) {
    let before = p.clone();
    f(p);
    if *p != before {
        hist.commit(before);
    }
}

fn before_id() -> Id {
    Id::unique("timeline_drag_before")
}

/// Starts/ends the undo bracket of a drag and returns the pre-drag project while it is under way.
fn track(ui: &egui::Ui, r: &egui::Response, p: &Project, hist: &mut History) -> Option<Project> {
    if r.drag_started() {
        ui.data_mut(|d| d.insert_temp(before_id(), p.clone()));
    }
    let b = if r.dragged() {
        ui.data(|d| d.get_temp::<Project>(before_id()))
    } else {
        None
    };
    if r.drag_stopped() {
        end_bracket(ui, p, hist);
    }
    b
}

pub fn cancel_batch(ctx: &egui::Context, project: &mut Project, selection: &mut Selection) {
    if let Some(original) = ctx.data_mut(|data| data.remove_temp::<Project>(before_id())) {
        *project = original;
        ctx.stop_dragging();
    }
    *selection = Selection::None;
}

fn end_bracket(ui: &egui::Ui, p: &Project, hist: &mut History) {
    if let Some(b) = ui.data_mut(|d| d.remove_temp::<Project>(before_id()))
        && *p != b
    {
        hist.commit(b);
    }
}

fn drag_dt(ui: &egui::Ui, view: &TimelineView) -> f32 {
    ui.input(
        |i| match (i.pointer.latest_pos(), i.pointer.press_origin()) {
            (Some(a), Some(b)) => (a.x - b.x) / view.px_per_s,
            _ => 0.0,
        },
    )
}

fn add_stop(p: &mut Project, t: f32, cam: Camera) -> Selection {
    let stop = CameraStop {
        t,
        hold: 0.0,
        ease: Ease::InOut,
        cam,
        style: None,
        labels: None,
        dim: map_at(p, t).dim,
        transition: Default::default(),
        zoom_delay: 0.0,
        zoom_dur: None,
        camera_phase: None,
    };
    match p.stops.iter().position(|s| (s.t - t).abs() < 0.05) {
        Some(j) => {
            p.stops[j] = stop;
            Selection::Stop(j)
        }
        None => {
            p.stops.push(stop);
            Selection::Stop(p.stops.len() - 1)
        }
    }
}

fn clamp_to_duration(p: &mut Project) {
    let d = p.duration;
    p.stops.iter_mut().for_each(|s| s.t = s.t.min(d));
    p.flags.iter_mut().for_each(|f| *f = f.min(d));
    for l in &mut p.layers {
        if let Layer::Marker {
            appear, end: None, ..
        } = l
        {
            *appear = appear.min(d);
        }
    }
}

fn kind_icon(layer: &Layer) -> &'static str {
    match layer {
        Layer::Route { flight: true, .. } => icon::AIRPLANE,
        Layer::Route { .. } => icon::PATH,
        Layer::Marker { icon: glyph, .. } if crate::amenities::find(glyph).is_some() => {
            icon::STOREFRONT
        }
        Layer::Marker { .. } => icon::PIN,
        Layer::Title { .. } => icon::TEXT,
        Layer::Model(_) => icon::CUBE_TRANSPARENT,
        Layer::Region(region) => match region.weather_kind() {
            Some(crate::weather::Kind::Rain) => icon::CLOUD_RAIN,
            Some(crate::weather::Kind::Lightning) => icon::CLOUD_LIGHTNING,
            Some(crate::weather::Kind::Clouds) => icon::CLOUD,
            Some(crate::weather::Kind::Tornado) => icon::TORNADO,
            Some(crate::weather::Kind::Fire) => icon::FIRE,
            Some(crate::weather::Kind::Ocean) => icon::WAVES,
            Some(crate::weather::Kind::River) => icon::WAVE_SINE,
            None => icon::POLYGON,
        },
        Layer::Overlay { media, .. } if media.video.is_some() => icon::VIDEO_CAMERA,
        Layer::Popup { .. } => icon::IMAGE,
        Layer::Overlay { .. } => icon::OVERLAY,
        Layer::Callout { .. } => icon::CHAT_TEARDROP_TEXT,
        Layer::Template { content, .. } if content.variant == crate::templates::Variant::Intro => {
            icon::FILM_STRIP
        }
        Layer::Template { .. } => icon::LAYOUT,
        Layer::Chart { .. } => icon::CHART_LINE_UP,
        Layer::Arrow { .. } => icon::ARROW_UP_RIGHT,
        Layer::TextFx { .. } => icon::TEXT_AA,
    }
}

fn paint_clip_icon(painter: &egui::Painter, layer: &Layer, center: Pos2, color: Color32) {
    match layer {
        Layer::Popup { .. } => crate::theme::paint_image_tool(painter, center, 0.66, true, color),
        Layer::Overlay { media, .. } if media.video.is_none() => {
            crate::theme::paint_image_tool(painter, center, 0.66, false, color);
        }
        _ => {
            painter.text(
                center,
                Align2::CENTER_CENTER,
                kind_icon(layer),
                FontId::proportional(15.0),
                color,
            );
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TrackDrag {
    Visual(usize),
    Audio(usize),
}

const AUDIO_COLOR: Color32 = Color32::from_rgb(0x9b, 0x6b, 0xe8);

#[allow(clippy::too_many_arguments)]
pub fn show(
    ui: &mut egui::Ui,
    p: &mut Project,
    playhead: &mut f32,
    sel: &mut Selection,
    view: &mut TimelineView,
    hist: &mut History,
    cam: Camera,
    audio: &crate::audio::Preview,
    shortcuts: &Shortcuts,
    keys: &[Shortcut],
) -> Option<Request> {
    view.px_per_s = view.px_per_s.clamp(20.0, 400.0);
    view.height = view.height.clamp(120.0, 480.0);
    if p.meta.len() != p.layers.len() {
        p.ensure_ids();
    }
    view.batch.reconcile(p, sel);
    let (toggle, range) = ui.input(|i| (i.modifiers.command, i.modifiers.shift));
    let modified_pick = toggle || range;
    let valid = match *sel {
        Selection::None => true,
        Selection::Stop(i) => i < p.stops.len(),
        Selection::Layer(i) => i < p.layers.len(),
        Selection::Flag(i) => i < p.flags.len(),
        Selection::Audio(i) => i < p.audio.len(),
        Selection::Batch => true,
    };
    if !valid {
        *sel = Selection::None;
    }
    let mut acts: Vec<Act> = vec![];
    let accent = ui.visuals().hyperlink_color;

    // top edge resizes the panel
    let (_, grip) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 4.0), Sense::drag());
    if grip.hovered() || grip.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
    }
    if grip.dragged() {
        view.height = (view.height - grip.drag_delta().y).clamp(120.0, 480.0);
    }

    // ---- header
    ui.add_space(2.0);
    let stop_selected = matches!(*sel, Selection::Stop(_));
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
        ui.spacing_mut().interact_size.y = 28.0;
        ui.horizontal_wrapped(|ui| {
            let big = |i: &str| egui::RichText::new(i).size(17.0);
            ui.horizontal(|ui| {
                if crate::theme::tool_label(
                    ui.add_enabled(!hist.past.is_empty(), egui::Button::new(big(icon::UNDO))),
                    "Undo",
                    &shortcuts.tip(ui.ctx(), Shortcut::Undo, "Undo"),
                )
                    .on_disabled_hover_text("Nothing to undo")
                    .clicked()
                {
                    acts.push(Act::Undo);
                }
                if crate::theme::tool_label(
                    ui.add_enabled(!hist.future.is_empty(), egui::Button::new(big(icon::REDO))),
                    "Redo",
                    &shortcuts.tip(ui.ctx(), Shortcut::Redo, "Redo"),
                )
                    .on_disabled_hover_text("Nothing to redo")
                    .clicked()
                {
                    acts.push(Act::Redo);
                }
            });
            ui.horizontal(|ui| {
                let (cam_btn, cam_tip) = if stop_selected {
                    (
                        egui::Button::new(big(icon::UPDATE)).stroke(Stroke::new(1.0, accent)),
                        shortcuts.tip(
                            ui.ctx(),
                            Shortcut::Camera,
                            "Update the selected camera stop to the current view",
                        ),
                    )
                } else {
                    (
                        egui::Button::new(big(icon::CAMERA)),
                        shortcuts.tip(
                            ui.ctx(),
                            Shortcut::Camera,
                            "Add a camera stop at the playhead",
                        ),
                    )
                };
                let camera_action = if stop_selected { "Update camera stop" } else { "Add camera stop" };
                if crate::theme::tool_label(ui.add(cam_btn), camera_action, &cam_tip).clicked() {
                    acts.push(Act::Camera);
                }
                if icon_button(
                    ui,
                    icon::SPLIT,
                    &shortcuts.tip(
                        ui.ctx(),
                        Shortcut::Split,
                        "Split the selected layer or audio clip at the playhead",
                    ),
                )
                .clicked()
                {
                    acts.push(Act::Split);
                }
                if icon_button(ui, icon::SNAPSHOT, "Save this frame as PNG").clicked() {
                    acts.push(Act::Snapshot);
                }
                if ui.add_enabled_ui(*sel != Selection::None, |ui| {
                    icon_button(ui, icon::TRASH, "Delete the selection").clicked()
                }).inner {
                    acts.push(Act::Delete);
                }
            });
            ui.horizontal(|ui| {
                let tip = if view.show_clip_names {
                    "Hide clip names"
                } else {
                    "Show clip names"
                };
                if icon_toggle(ui, view.show_clip_names, icon::TEXTBOX, tip).clicked() {
                    view.show_clip_names = !view.show_clip_names;
                }
            });
            ui.horizontal(|ui| {
                if icon_toggle(
                    ui,
                    view.snap,
                    icon::MAGNET,
                    "Snap to stops, flags and layer edges",
                )
                .clicked()
                {
                    view.snap = !view.snap;
                }
            });
            if !p.auto_duration {
                let mut d = p.duration;
                let r = ui
                    .add(egui::DragValue::new(&mut d).range(1.0..=600.0).suffix(" s"))
                    .on_hover_text("Fixed video length");
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::SpinButton, true, "Video length"));
                if r.drag_started() || r.gained_focus() {
                    ui.data_mut(|m| m.insert_temp(before_id(), p.clone()));
                }
                if d != p.duration {
                    p.duration = d;
                    clamp_to_duration(p);
                }
                if r.drag_stopped() || r.lost_focus() {
                    end_bracket(ui, p, hist);
                }
            }
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if icon_button(ui, icon::ZOOM_IN, "Zoom timeline in").clicked() {
                view.px_per_s = (view.px_per_s * 1.25).min(400.0);
            }
            crate::theme::slider(
                ui,
                egui::Slider::new(&mut view.px_per_s, 20.0..=400.0)
                    .logarithmic(true)
                    .show_value(false),
            )
            .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, "Timeline zoom"));
            if icon_button(ui, icon::ZOOM_OUT, "Zoom timeline out").clicked() {
                view.px_per_s = (view.px_per_s / 1.25).max(20.0);
            }
        });
    });

    // ---- body geometry
    let (body, _) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), ui.available_height().max(60.0)),
        Sense::hover(),
    );
    let max_label_width = (body.width() - 140.0).clamp(LABEL_MIN, 540.0);
    let label_width = view.label_width.clamp(LABEL_MIN, max_label_width);
    let compact = label_width < LABEL_COMPACT;
    let show_names = view.show_clip_names && !compact;
    let lanes = Rect::from_min_max(Pos2::new(body.left() + label_width, body.top()), body.max);
    let painter = ui.painter_at(body);
    let lane_painter = painter.with_clip_rect(lanes);
    let vis = ui.visuals().clone();
    painter.rect_filled(body, 0.0, vis.extreme_bg_color);
    // layer and audio rows scroll inside this area, under the fixed ruler and camera row
    let rows_top = body.top() + RULER_H + LANE_H;
    let scroll_area = Rect::from_min_max(Pos2::new(body.left(), rows_top), body.max);
    let row_lanes = lanes.intersect(scroll_area);
    let row_painter = painter.with_clip_rect(row_lanes);
    if !ui.input(|input| input.pointer.primary_down() || input.pointer.any_released())
        || view
            .visual_drag
            .as_ref()
            .is_some_and(|(layout, _)| layout.row_for_clip.len() != p.layers.len())
    {
        view.visual_drag = None;
    }
    let visual = view
        .visual_drag
        .as_ref()
        .map(|(layout, _)| layout.clone())
        .unwrap_or_else(|| visual_tracks::Layout::new(p));
    let visual_count = visual.tracks.len();
    let drop_row = usize::from(
        view.visual_drag
            .as_ref()
            .is_some_and(|(_, allow_drop)| *allow_drop),
    );
    let audio_start = 1 + visual_count + drop_row;
    let content_h = (visual_count + drop_row) as f32 * LANE_H + p.audio_tracks() as f32 * AUDIO_H;
    let row_h = |row: usize| if row >= audio_start { AUDIO_H } else { LANE_H };
    let max_scroll_y = (content_h - scroll_area.height()).max(0.0);
    let x_of = |view: &TimelineView, t: f32| lanes.left() + view.t_to_x(t);

    // wheel: up/down scrolls the rows, sideways or shift scrolls time, cmd/ctrl zooms around the cursor
    if let Some(hp) = ui
        .input(|i| i.pointer.hover_pos())
        .filter(|h| body.contains(*h))
    {
        let (zoom, scroll, shift) =
            ui.input(|i| (i.zoom_delta(), i.smooth_scroll_delta, i.modifiers.shift));
        if zoom != 1.0 && lanes.contains(hp) {
            let t = view.x_to_t(hp.x - lanes.left());
            view.px_per_s = (view.px_per_s * zoom).clamp(20.0, 400.0);
            view.scroll_x = t * view.px_per_s - (hp.x - lanes.left());
        } else if shift {
            view.scroll_x -= scroll.x + scroll.y;
        } else {
            view.scroll_x -= scroll.x;
            view.scroll_y -= scroll.y;
        }
    }
    if view.track_drag.is_some()
        && ui.input(|input| input.pointer.primary_down())
        && let Some(pointer) = ui.input(|input| input.pointer.latest_pos())
        && body.contains(pointer)
    {
        let edge = 22.0;
        let direction = ((pointer.y - (body.bottom() - edge)) / edge).clamp(0.0, 1.0)
            - (((rows_top + edge) - pointer.y) / edge).clamp(0.0, 1.0);
        let next_y = (view.scroll_y + direction * 380.0 * ui.input(|input| input.stable_dt))
            .clamp(0.0, max_scroll_y);
        if next_y != view.scroll_y {
            view.scroll_y = next_y;
            ui.ctx().request_repaint();
        }
    }
    let max_scroll = (p.duration * view.px_per_s - lanes.width() + 40.0).max(0.0);
    view.scroll_x = view.scroll_x.clamp(0.0, max_scroll);
    view.scroll_y = view.scroll_y.clamp(0.0, max_scroll_y);
    let scroll_y = view.scroll_y;
    // row 0 = camera, fixed; later rows scroll
    let row_y = |row: usize| {
        if row == 0 {
            body.top() + RULER_H
        } else {
            rows_top
                + (row.min(audio_start) - 1) as f32 * LANE_H
                + row.saturating_sub(audio_start) as f32 * AUDIO_H
                - scroll_y
        }
    };
    // scrolling row index (0 = first row under the camera) at screen y
    let row_at = |y: f32| {
        let cy = y - rows_top + scroll_y;
        let visual_h = (audio_start - 1) as f32 * LANE_H;
        if cy < visual_h {
            (cy / LANE_H).floor()
        } else {
            (audio_start - 1) as f32 + ((cy - visual_h) / AUDIO_H).floor()
        }
    };

    // background scrub first, so every item sits on top of it
    let bg = ui.interact(lanes, ui.scope_id().with("tl_bg"), Sense::click_and_drag());
    bg.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Group, true, "Timeline tracks"));
    bg.context_menu(|ui| {
        if ui.button("Add visual track").clicked() {
            acts.push(Act::AddTrack);
            ui.close();
        }
    });
    // a drag that starts on the clip rows draws a selection box; the ruler and camera row scrub
    if bg.drag_started()
        && let Some(origin) = ui.input(|input| input.pointer.press_origin())
        && row_lanes.contains(origin)
    {
        view.marquee = Some((origin, toggle));
    }
    let marquee = view.marquee.and_then(|(origin, _)| {
        let pointer = bg.interact_pointer_pos()?;
        Some(Rect::from_two_pos(origin, pointer).intersect(row_lanes))
    });
    let mut box_clips = Vec::new();
    if view.marquee.is_none()
        && (bg.dragged() || bg.clicked())
        && let Some(pos) = bg.interact_pointer_pos()
    {
        let targets = snap_targets(p, *playhead, Selection::None);
        *playhead = snap(
            view.x_to_t(pos.x - lanes.left()),
            &targets,
            view.px_per_s,
            view.snap,
        )
        .clamp(0.0, crate::project::reach(p));
    }
    // clicking empty timeline deselects, so the camera button adds a new stop again
    if bg.clicked() && !modified_pick {
        *sel = Selection::None;
        view.batch.clear();
    }

    // ---- label column
    let rows = audio_start + p.audio_tracks();
    for row in 0..rows {
        let y = row_y(row);
        if y > body.bottom() {
            break;
        }
        if row > 0 && y + row_h(row) <= rows_top {
            continue;
        }
        let painter = if row == 0 {
            painter.clone()
        } else {
            painter.with_clip_rect(scroll_area)
        };
        let r = Rect::from_min_size(
            Pos2::new(body.left(), y),
            Vec2::new(label_width, row_h(row)),
        )
        .intersect(if row == 0 { body } else { scroll_area });
        if row == 1 + visual_count && drop_row != 0 {
            painter.text(
                Pos2::new(r.left() + 24.0, r.center().y),
                Align2::LEFT_CENTER,
                "New track",
                FontId::proportional(13.0),
                vis.weak_text_color(),
            );
            continue;
        }
        let track_kind = row
            .checked_sub(1)
            .and_then(|slot| visual.tracks.get(slot))
            .map(|track| TrackDrag::Visual(track.number))
            .or_else(|| row.checked_sub(audio_start).map(TrackDrag::Audio));
        let grip = track_kind.map(|kind| {
            let grip_rect = Rect::from_min_max(r.min, Pos2::new(r.left() + 17.0, r.bottom()));
            let response = ui
                .interact(
                    grip_rect,
                    ui.scope_id().with(("track-grip", row)),
                    Sense::drag(),
                )
                .on_hover_cursor(egui::CursorIcon::Grab)
                .on_hover_text("Drag to reorder track");
            if response.drag_started() {
                view.track_drag = Some(kind);
            }
            (
                grip_rect.center(),
                response.hovered() || view.track_drag == Some(kind),
            )
        });
        if let Some(k) = row.checked_sub(audio_start) {
            // audio rows hold clips; the clips are what gets selected
            painter.rect_filled(r, 0.0, vis.faint_bg_color);
            let text = if compact {
                icon::MUSIC.into()
            } else {
                format!("{}  Audio {}", icon::MUSIC, k + 1)
            };
            painter.text(
                Pos2::new(r.left() + 23.0, r.center().y),
                Align2::LEFT_CENTER,
                text,
                FontId::proportional(13.0),
                AUDIO_COLOR,
            );
            if let Some((center, active)) = grip {
                painter.text(
                    center,
                    Align2::CENTER_CENTER,
                    icon::TRACK_GRIP,
                    FontId::proportional(12.0),
                    if active {
                        accent
                    } else {
                        vis.weak_text_color()
                    },
                );
            }
            continue;
        }
        let track = row.checked_sub(1).and_then(|slot| visual.tracks.get(slot));
        let this = track.filter(|track| !track.clips.is_empty()).map(|track| {
            if let Selection::Layer(index) = *sel
                && track.clips.contains(&index)
            {
                Selection::Layer(index)
            } else {
                Selection::Layer(track.clips[0])
            }
        });
        let layer_id = this.and_then(|selection| match selection {
            Selection::Layer(i) => p.meta.get(i).map(|meta| meta.id),
            _ => None,
        });
        let row_id = if let Some(track) = track.filter(|track| track.clips.is_empty()) {
            ui.scope_id().with(("empty-track", track.number))
        } else {
            ui.scope_id().with(("label", layer_id))
        };
        let label_rect = if track_kind.is_some() {
            Rect::from_min_max(Pos2::new(r.left() + 17.0, r.top()), r.max)
        } else {
            r
        };
        let resp = ui.interact(label_rect, row_id, Sense::click_and_drag());
        if resp.drag_started() {
            view.track_drag = track_kind;
        }
        if let Some(track) = track {
            resp.context_menu(|ui| {
                if ui.button("Add visual track").clicked() {
                    acts.push(Act::AddTrack);
                    ui.close();
                }
                let empty = track.clips.is_empty();
                let text = if empty {
                    "Remove track"
                } else {
                    "Remove track and its clips"
                };
                if ui
                    .add_enabled(
                        track.clips.iter().all(|&i| !p.locked(i)),
                        egui::Button::new(text),
                    )
                    .on_disabled_hover_text("Unlock the clips on this track first.")
                    .clicked()
                {
                    acts.push(Act::RemoveTrack(track.number));
                    ui.close();
                }
            });
        }
        if resp.clicked() {
            if let Some(item) = this {
                view.batch.pick(p, sel, item, toggle, range);
            } else {
                *sel = Selection::None;
            }
        }
        // Draw the background before the eye, lock and order controls.
        let selected = this
            .is_some_and(|s| s == *sel || (*sel == Selection::Batch && view.batch.contains(p, s)));
        painter.rect_filled(
            r,
            0.0,
            if selected {
                vis.selection.bg_fill
            } else {
                vis.faint_bg_color
            },
        );
        let label = match this {
            Some(Selection::Layer(i)) => display_name(p, i),
            _ if track.is_some() => format!("Track {row}"),
            _ => "Camera".into(),
        };
        resp.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), selected, &label)
        });
        if resp.has_focus() {
            painter.rect_stroke(r, 0.0, vis.widgets.active.bg_stroke, StrokeKind::Inside);
        }
        let rename_id = egui::Id::unique("tl_rename");
        if let Some(layer_id) = layer_id.filter(|_| !compact) {
            if resp.double_clicked() && !modified_pick {
                ui.data_mut(|d| d.insert_temp(rename_id, (layer_id, label.clone())));
            }
            // Stable control IDs keep focus on the same layer when its row moves.
            let button_id = |id: &str| ui.scope_id().with((id, layer_id));
            let btn = |ui: &mut egui::Ui, id, x, glyph, action: &str| {
                let b = Rect::from_center_size(Pos2::new(x, r.center().y), Vec2::splat(24.0));
                let button = ui.interact(b.intersect(r), id, Sense::click());
                let name = format!("{action} {label}");
                let button = crate::theme::tool_label(button, &name, &name);
                let c = if button.hovered() || button.has_focus() {
                    ui.visuals().strong_text_color()
                } else {
                    ui.visuals().weak_text_color()
                };
                if button.has_focus() {
                    painter.rect_stroke(b, 2.0, vis.widgets.active.bg_stroke, StrokeKind::Inside);
                }
                painter.text(
                    b.center(),
                    Align2::CENTER_CENTER,
                    glyph,
                    FontId::proportional(14.0),
                    c,
                );
                button.clicked()
            };
            let eye = button_id("eye");
            let lock = button_id("lock");
            let up = button_id("up");
            let down = button_id("down");
            let Some(Selection::Layer(i)) = this else {
                continue;
            };
            let m = p.meta(i);
            if btn(
                ui,
                eye,
                r.right() - 14.0,
                if m.hidden { icon::EYE_OFF } else { icon::EYE },
                if m.hidden { "Show" } else { "Hide" },
            ) {
                acts.push(Act::LayerRow(layer_id, RowAction::Visibility));
            }
            if btn(
                ui,
                lock,
                r.right() - 38.0,
                if m.locked { icon::LOCK } else { icon::UNLOCK },
                if m.locked { "Unlock" } else { "Lock" },
            ) {
                acts.push(Act::LayerRow(layer_id, RowAction::Lock));
            }
            let controls_focused = ui.memory(|memory| {
                [eye, lock, up, down]
                    .into_iter()
                    .any(|id| memory.has_focus(id))
            });
            if resp.hovered() || resp.has_focus() || controls_focused || *sel == Selection::Layer(i)
            {
                if row > 1 && btn(ui, up, r.right() - 62.0, icon::ARROW_UP, "Move up") {
                    acts.push(Act::LayerRow(layer_id, RowAction::Move(true)));
                }
                if row < visual_count
                    && btn(ui, down, r.right() - 86.0, icon::ARROW_DOWN, "Move down")
                {
                    acts.push(Act::LayerRow(layer_id, RowAction::Move(false)));
                }
            }
        }
        let text = match this {
            None if track.is_none() && compact => icon::CAMERA.into(),
            None if track.is_none() => "Camera".into(),
            _ if compact => String::new(),
            Some(Selection::Layer(index))
                if show_names
                    && (track.is_some_and(|track| track.clips.len() == 1)
                        || *sel == Selection::Layer(index)) =>
            {
                label.clone()
            }
            _ => format!("Track {row}"),
        };
        // double-click renaming happens in place
        if let Some(Selection::Layer(i)) = this
            && let Some((id, mut name)) =
                ui.data(|d| d.get_temp::<(crate::tracking::LayerId, String)>(rename_id))
            && layer_id == Some(id)
        {
            let name_field = ui.put(
                label_rect.shrink2(Vec2::new(5.0, 6.0)),
                egui::TextEdit::singleline(&mut name),
            );
            // Enter or a click outside ends the edit; focus is requested only while the field is not yet focused,
            // otherwise it would be taken back every frame and never lost.
            if name_field.lost_focus() {
                let new_name = name.trim().to_string();
                if !new_name.is_empty() && new_name != p.meta(i).name {
                    edit(p, hist, |p| p.meta_mut(i).name = new_name);
                }
                ui.data_mut(|d| d.remove::<(crate::tracking::LayerId, String)>(rename_id));
            } else {
                if !name_field.has_focus() {
                    name_field.request_focus();
                }
                ui.data_mut(|d| d.insert_temp(rename_id, (id, name)));
            }
            continue;
        }
        if let Some(Selection::Layer(i)) = this {
            paint_clip_icon(
                &painter,
                &p.layers[i],
                Pos2::new(r.left() + 27.0, r.center().y),
                layer_color(&p.layers[i]),
            );
        }
        // the camera row reads like a layer row: icon at the clip-icon column, then its name
        let camera_icon_only = track.is_none() && compact;
        if track.is_none() && !compact {
            painter.text(
                Pos2::new(r.left() + 27.0, r.center().y),
                Align2::CENTER_CENTER,
                icon::CAMERA,
                FontId::proportional(15.0),
                vis.text_color(),
            );
        }
        let x = if camera_icon_only {
            r.left() + label_width * 0.5
        } else {
            r.left() + 40.0
        };
        let right_padding = if this.is_some() && !compact {
            // 24 px targets on a 24 px pitch (WCAG 2.5.8): four when shown, two otherwise
            if resp.contains_pointer() || this == Some(*sel) {
                100.0
            } else {
                52.0
            }
        } else {
            6.0
        };
        if x < r.right() - right_padding || track.is_none() {
            painter
                .with_clip_rect(Rect::from_min_max(
                    r.min,
                    Pos2::new(r.right() - right_padding, r.bottom()),
                ))
                .text(
                    Pos2::new(x, r.center().y),
                    if camera_icon_only {
                        Align2::CENTER_CENTER
                    } else {
                        Align2::LEFT_CENTER
                    },
                    text,
                    FontId::proportional(if camera_icon_only { 18.0 } else { 13.0 }),
                    vis.text_color(),
                );
        }
        if let Some((center, active)) = grip {
            painter.text(
                center,
                Align2::CENTER_CENTER,
                icon::TRACK_GRIP,
                FontId::proportional(12.0),
                if active {
                    accent
                } else {
                    vis.weak_text_color()
                },
            );
        }
    }

    if let Some(from) = view.track_drag {
        if let Some(pos) = ui.input(|input| input.pointer.latest_pos()) {
            let row = row_at(pos.y).max(0.0) as usize;
            let target = match from {
                TrackDrag::Visual(_) => visual
                    .tracks
                    .get(row.min(visual_count.saturating_sub(1)))
                    .map(|track| TrackDrag::Visual(track.number)),
                TrackDrag::Audio(_) => Some(TrackDrag::Audio(
                    row.saturating_add(1)
                        .saturating_sub(audio_start)
                        .min(p.audio_tracks().saturating_sub(1)),
                )),
            };
            if let Some(to) = target.filter(|&to| to != from) {
                let row = match to {
                    TrackDrag::Visual(number) => {
                        1 + visual
                            .tracks
                            .iter()
                            .position(|track| track.number == number)
                            .unwrap_or(0)
                    }
                    TrackDrag::Audio(number) => audio_start + number,
                };
                let from_row = match from {
                    TrackDrag::Visual(number) => {
                        1 + visual
                            .tracks
                            .iter()
                            .position(|track| track.number == number)
                            .unwrap_or(0)
                    }
                    TrackDrag::Audio(number) => audio_start + number,
                };
                let edge = if row > from_row { LANE_H - 1.0 } else { 1.0 };
                painter.with_clip_rect(scroll_area).hline(
                    body.x_range(),
                    row_y(row) + edge,
                    Stroke::new(2.0, accent),
                );
                if ui.input(|input| input.pointer.button_released(egui::PointerButton::Primary))
                    && body.contains(pos)
                {
                    acts.push(Act::ReorderTrack(from, to));
                }
            }
        }
        if !ui.input(|input| input.pointer.primary_down()) {
            view.track_drag = None;
        }
    }

    // ---- ruler and lane backgrounds
    painter.rect_filled(
        Rect::from_min_size(lanes.min, Vec2::new(lanes.width(), RULER_H)),
        0.0,
        vis.faint_bg_color,
    );
    let tick = if view.px_per_s < 40.0 { 5 } else { 1 };
    let first = (view.x_to_t(0.0).floor().max(0.0) as i32 / tick) * tick;
    let mut s = first;
    while s as f32 <= p.duration && x_of(view, s as f32) < lanes.right() {
        let x = x_of(view, s as f32);
        lane_painter.vline(
            x,
            body.top() + RULER_H - 8.0..=body.bottom(),
            Stroke::new(
                1.0,
                vis.widgets
                    .noninteractive
                    .bg_stroke
                    .color
                    .gamma_multiply(0.5),
            ),
        );
        lane_painter.text(
            Pos2::new(x + 3.0, body.top() + 2.0),
            Align2::LEFT_TOP,
            format!("{s}s"),
            FontId::proportional(10.0),
            vis.weak_text_color(),
        );
        s += tick;
    }
    let end_x = x_of(view, p.duration);
    lane_painter.rect_filled(
        Rect::from_min_max(Pos2::new(end_x, body.top()), body.max),
        0.0,
        Color32::from_black_alpha(60),
    );
    for row in 0..rows {
        let divider = if row == 0 {
            painter.clone()
        } else {
            painter.with_clip_rect(scroll_area)
        };
        divider.hline(
            body.x_range(),
            row_y(row) + row_h(row) - 0.5,
            Stroke::new(1.0, vis.text_color().gamma_multiply(0.22)),
        );
    }

    // ---- flags (ruler)
    for i in 0..p.flags.len() {
        let x = x_of(view, p.flags[i]);
        let r = Rect::from_min_size(
            Pos2::new(x - 3.0, body.top() + 2.0),
            Vec2::new(14.0, RULER_H - 4.0),
        )
        .intersect(lanes);
        if !r.is_positive() {
            continue;
        }
        let resp = ui.interact(r, ui.scope_id().with(("flag", i)), Sense::click_and_drag());
        announce(ui, &resp, r, format!("Flag at {:.1} s", p.flags[i]), *sel == Selection::Flag(i));
        if resp.clicked() || resp.drag_started() {
            *sel = Selection::Flag(i);
        }
        if let Some(b) = track(ui, &resp, p, hist) {
            let targets = snap_targets(p, *playhead, Selection::Flag(i));
            p.flags[i] = snap(
                b.flags[i] + drag_dt(ui, view),
                &targets,
                view.px_per_s,
                view.snap,
            )
            .clamp(0.0, crate::project::reach(p));
        }
        // selected marks take the strongest ink, not the warning amber
        let col = if *sel == Selection::Flag(i) {
            vis.strong_text_color()
        } else {
            accent
        };
        let x = x_of(view, p.flags[i]);
        let top = body.top() + 4.0;
        lane_painter.vline(x, top..=body.top() + RULER_H, Stroke::new(1.5, col));
        lane_painter.add(Shape::convex_polygon(
            vec![
                Pos2::new(x, top),
                Pos2::new(x + 9.0, top + 4.0),
                Pos2::new(x, top + 8.0),
            ],
            col,
            Stroke::NONE,
        ));
    }

    // ---- camera lane
    let cy = row_y(0);
    for i in 0..p.stops.len() {
        let st = p.stops[i];
        let x0 = x_of(view, st.t);
        let mid = cy + LANE_H / 2.0;
        let selected = *sel == Selection::Stop(i);
        let col = if selected { vis.strong_text_color() } else { accent };
        let c = Pos2::new(x0, mid);
        let dia = Rect::from_center_size(c, Vec2::splat(16.0)).intersect(lanes);
        if dia.is_positive() {
            let resp = ui.interact(
                dia,
                ui.scope_id().with(("stop", i)),
                Sense::click_and_drag(),
            );
            announce(
                ui,
                &resp,
                dia,
                format!("Camera stop at {:.1} s", p.stops[i].t),
                *sel == Selection::Stop(i),
            );
            if resp.clicked() || resp.drag_started() {
                *sel = Selection::Stop(i);
            }
            if let Some(b) = track(ui, &resp, p, hist) {
                let targets = snap_targets(p, *playhead, Selection::Stop(i));
                p.stops[i].t = snap(
                    b.stops[i].t + drag_dt(ui, view),
                    &targets,
                    view.px_per_s,
                    view.snap,
                )
                .clamp(0.0, crate::project::reach(p));
            }
        }
        let pts = vec![
            c + Vec2::new(0.0, -7.0),
            c + Vec2::new(7.0, 0.0),
            c + Vec2::new(0.0, 7.0),
            c + Vec2::new(-7.0, 0.0),
        ];
        lane_painter.add(Shape::convex_polygon(
            pts,
            col,
            Stroke::new(1.0, vis.extreme_bg_color),
        ));
    }

    // ---- audio lanes: drag a clip in time or to another audio row, drag its edges to trim
    let tracks = p.audio_tracks();
    for k in 0..p.audio.len() {
        let y = row_y(audio_start + p.audio[k].track);
        if y > body.bottom() || y + AUDIO_H <= rows_top {
            continue;
        }
        let c = &p.audio[k];
        let clip = Rect::from_min_max(
            Pos2::new(x_of(view, c.start), y + 5.0),
            Pos2::new(x_of(view, c.end().min(p.duration)), y + AUDIO_H - 5.0),
        );
        let vis_clip = clip.intersect(row_lanes);
        if !vis_clip.is_positive() {
            continue;
        }
        let item = Selection::Audio(k);
        if marquee.is_some_and(|rect| rect.intersects(vis_clip)) {
            box_clips.push(item);
        }
        let grouped = *sel == Selection::Batch && view.batch.contains(p, item);
        let selected = *sel == item || grouped;
        let (fill, label, col) = clip_paint(AUDIO_COLOR, selected, vis.panel_fill);
        row_painter.rect_filled(clip, 4.0, fill);
        let stroke = if selected {
            Stroke::new(2.0, vis.strong_text_color())
        } else {
            Stroke::new(1.0, col)
        };
        row_painter.rect_stroke(clip, 4.0, stroke, StrokeKind::Inside);
        let wave = row_painter.with_clip_rect(vis_clip.shrink(1.0));
        if let Some(pk) = audio.peaks(&c.path) {
            // scale to the file's loudest moment so quiet recordings still read
            let top = pk.max.iter().fold(1e-4f32, |m, v| m.max(*v));
            let half = clip.height() / 2.0 - 2.0;
            let bucket = |t: f32| ((t / pk.secs).max(0.0) as usize).min(pk.max.len());
            let mut x = vis_clip.left().floor();
            while x < vis_clip.right() {
                let t = c.source_time(c.start + (x - clip.left()) / view.px_per_s);
                let (a, b) = (bucket(t), bucket(t + 2.0 * c.speed / view.px_per_s));
                let v = pk.max[a..b.max(a + 1).min(pk.max.len())]
                    .iter()
                    .fold(0.0f32, |m, v| m.max(*v));
                let h = (v / top * half).max(0.5);
                wave.vline(
                    x + 1.0,
                    clip.center().y - h..=clip.center().y + h,
                    Stroke::new(1.5, col),
                );
                x += 2.0;
            }
        }
        if clip.width() >= 15.0 {
            wave.text(
                Pos2::new(clip.left() + 12.0, clip.center().y),
                Align2::CENTER_CENTER,
                icon::MUSIC,
                FontId::proportional(15.0),
                label,
            );
        }
        if show_names {
            wave.text(
                Pos2::new(clip.left() + 24.0, clip.center().y),
                Align2::LEFT_CENTER,
                c.label(),
                FontId::proportional(12.0),
                label,
            );
        }

        // middle first, then the edges on top of it
        let sense = if modified_pick {
            Sense::click()
        } else {
            Sense::click_and_drag()
        };
        let r = ui
            .interact(vis_clip, ui.scope_id().with(("audio", k)), sense)
            .on_hover_cursor(egui::CursorIcon::Grab);
        announce(ui, &r, vis_clip, format!("Audio clip {}", c.label()), selected);
        if r.clicked() {
            view.batch.pick(p, sel, item, toggle, range);
        }
        if r.drag_started() && !grouped {
            *sel = item;
        }
        if grouped {
            if let Some(original) = track(ui, &r, p, hist) {
                let delta = view.batch.movement(
                    &original,
                    item,
                    drag_dt(ui, view),
                    *playhead,
                    view.px_per_s,
                    view.snap,
                );
                view.batch.move_from(p, &original, delta);
                if let Some(pos) = r.interact_pointer_pos() {
                    let row = row_at(pos.y).max(0.0) as usize;
                    drag_guides(
                        ui,
                        lanes,
                        row_lanes,
                        x_of(view, p.audio[k].start),
                        row_y(row + 1),
                        accent,
                    );
                }
            }
        } else {
            if r.drag_started() {
                ui.data_mut(|m| m.insert_temp(before_id(), p.clone()));
            }
            if r.dragged() {
                let max_start = crate::project::reach(p);
                let c = &mut p.audio[k];
                c.start = (c.start + r.drag_delta().x / view.px_per_s).clamp(0.0, max_start);
                // the row under the pointer; one past the last row starts a new one
                if let Some(py) = r.interact_pointer_pos().map(|q| q.y) {
                    let row = row_at(py) as isize - (audio_start - 1) as isize;
                    c.track = row.clamp(0, tracks as isize) as usize;
                }
                if let Some(pos) = r.interact_pointer_pos() {
                    let row = row_at(pos.y).max(0.0) as usize;
                    drag_guides(
                        ui,
                        lanes,
                        row_lanes,
                        x_of(view, p.audio[k].start),
                        row_y(row + 1),
                        accent,
                    );
                }
            }
            if r.drag_stopped() {
                p.compact_tracks();
                end_bracket(ui, p, hist);
            }
        }
        if modified_pick {
            continue;
        }
        for left in [true, false] {
            let x = if left {
                clip.left()
            } else {
                clip.right() - EDGE
            };
            let edge =
                Rect::from_min_max(Pos2::new(x, clip.top()), Pos2::new(x + EDGE, clip.bottom()))
                    .intersect(row_lanes);
            if !edge.is_positive() {
                continue;
            }
            let tip = if left {
                "Drag to trim the start"
            } else {
                "Drag to trim the end"
            };
            let er = ui
                .interact(
                    edge,
                    ui.scope_id().with(("audio_edge", k, left)),
                    Sense::drag(),
                )
                .on_hover_cursor(egui::CursorIcon::ResizeHorizontal)
                .on_hover_text(tip);
            if er.drag_started() {
                *sel = Selection::Audio(k);
                ui.data_mut(|m| m.insert_temp(before_id(), p.clone()));
            }
            if er.dragged() {
                let dt = er.drag_delta().x / view.px_per_s;
                let c = &mut p.audio[k];
                if left {
                    trim_audio_start(c, dt);
                } else {
                    c.used = (c.play_len() + dt)
                        .clamp(MIN_LEN, ((c.length - c.trim) / c.speed).max(MIN_LEN))
                        * c.speed;
                }
            }
            if er.drag_stopped() {
                end_bracket(ui, p, hist);
            }
        }
        // volume line (middle = 100%, top = 200%) with fade handles riding on it
        {
            let c = &p.audio[k];
            let level_y = clip.bottom() - (c.volume / 2.0).clamp(0.0, 1.0) * clip.height();
            let fade_in_x = clip.left() + c.fade_in * view.px_per_s;
            let fade_out_x = clip.right() - c.fade_out * view.px_per_s;
            let line = row_painter.with_clip_rect(vis_clip);
            let white = vis.strong_text_color();
            line.line_segment(
                [
                    Pos2::new(clip.left(), clip.bottom()),
                    Pos2::new(fade_in_x, level_y),
                ],
                Stroke::new(1.0, white),
            );
            line.line_segment(
                [
                    Pos2::new(fade_in_x, level_y),
                    Pos2::new(fade_out_x, level_y),
                ],
                Stroke::new(1.0, white),
            );
            line.line_segment(
                [
                    Pos2::new(fade_out_x, level_y),
                    Pos2::new(clip.right(), clip.bottom()),
                ],
                Stroke::new(1.0, white),
            );
            for x in [fade_in_x, fade_out_x] {
                line.circle(
                    Pos2::new(x, level_y),
                    5.0,
                    white,
                    Stroke::new(2.0, Color32::BLACK),
                );
            }
            let level = Rect::from_min_max(
                Pos2::new(fade_in_x + 6.0, level_y - 4.0),
                Pos2::new(fade_out_x - 6.0, level_y + 4.0),
            )
            .intersect(vis_clip);
            let handles = [
                (
                    "Fade in",
                    Rect::from_center_size(Pos2::new(fade_in_x, level_y), Vec2::splat(12.0)),
                    egui::CursorIcon::ResizeHorizontal,
                ),
                (
                    "Fade out",
                    Rect::from_center_size(Pos2::new(fade_out_x, level_y), Vec2::splat(12.0)),
                    egui::CursorIcon::ResizeHorizontal,
                ),
                ("Volume", level, egui::CursorIcon::ResizeVertical),
            ];
            for (name, area, cursor) in handles {
                if !area.is_positive() {
                    continue;
                }
                let h = ui
                    .interact(
                        area,
                        ui.scope_id().with(("audio_handle", k, name)),
                        Sense::drag(),
                    )
                    .on_hover_cursor(cursor)
                    .on_hover_text(name);
                h.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
                if h.drag_started() {
                    *sel = Selection::Audio(k);
                    ui.data_mut(|m| m.insert_temp(before_id(), p.clone()));
                }
                if h.dragged() {
                    let c = &mut p.audio[k];
                    let len = c.play_len();
                    let d = h.drag_delta();
                    match name {
                        "Fade in" => {
                            c.fade_in = (c.fade_in + d.x / view.px_per_s)
                                .clamp(0.0, (len - c.fade_out).max(0.0))
                        }
                        "Fade out" => {
                            c.fade_out = (c.fade_out - d.x / view.px_per_s)
                                .clamp(0.0, (len - c.fade_in).max(0.0))
                        }
                        _ => c.volume = (c.volume - d.y / clip.height() * 2.0).clamp(0.0, 2.0),
                    }
                }
                if h.drag_stopped() {
                    end_bracket(ui, p, hist);
                }
            }
        }
    }

    // ---- layer lanes
    for i in 0..p.layers.len() {
        let visual_row = visual.row_for_clip[i];
        let y = row_y(visual_row + 1);
        if y > body.bottom() {
            continue;
        }
        if y + LANE_H <= rows_top {
            continue;
        }
        let marker = matches!(p.layers[i], Layer::Marker { end: None, .. });
        let (s, e) = span(&p.layers[i], p.duration);
        let clip = Rect::from_min_max(
            Pos2::new(x_of(view, s), y + 5.0),
            Pos2::new(x_of(view, e), y + LANE_H - 5.0),
        );
        let item = Selection::Layer(i);
        let grouped = *sel == Selection::Batch && view.batch.contains(p, item);
        let selected = *sel == item || grouped;
        let (fill, label, ink) = clip_paint(layer_color(&p.layers[i]), selected, vis.panel_fill);
        // while dragged alone, the clip floats under the pointer and leaves a placeholder here
        let floating = !grouped && ui.ctx().dragged_id() == Some(ui.scope_id().with(("clip", i)));
        if floating {
            row_painter.rect_filled(clip, 4.0, vis.widgets.inactive.weak_bg_fill);
        } else {
            row_painter.rect_filled(clip, 4.0, fill);
            let stroke = if selected {
                Stroke::new(2.0, vis.strong_text_color())
            } else {
                Stroke::new(1.0, ink)
            };
            row_painter.rect_stroke(clip, 4.0, stroke, StrokeKind::Inside);
        }
        let content = row_painter.with_clip_rect(clip.intersect(row_lanes));
        if clip.width() >= 15.0 {
            paint_clip_icon(
                &content,
                &p.layers[i],
                Pos2::new(clip.left() + 12.0, clip.center().y),
                label,
            );
        }
        if show_names {
            content.text(
                Pos2::new(clip.left() + 24.0, clip.center().y),
                Align2::LEFT_CENTER,
                display_name(p, i),
                FontId::proportional(12.0),
                label,
            );
        }
        let vis_clip = clip.intersect(row_lanes);
        if vis_clip.is_positive() && marquee.is_some_and(|rect| rect.intersects(vis_clip)) {
            box_clips.push(item);
        }
        if !vis_clip.is_positive() {
            continue;
        }
        let drag_t = |view: &TimelineView, p: &Project, ex: Selection, v: f32| {
            snap(v, &snap_targets(p, *playhead, ex), view.px_per_s, view.snap)
        };
        // middle first, then the edges on top of it
        let mid = ui.interact(
            vis_clip,
            ui.scope_id().with(("clip", i)),
            if p.locked(i) || modified_pick {
                Sense::click()
            } else {
                Sense::click_and_drag()
            },
        );
        let mid = if !show_names {
            mid.on_hover_text(display_name(p, i))
        } else {
            mid
        };
        if mid.clicked() {
            view.batch.pick(p, sel, item, toggle, range);
        }
        crate::theme::focus_ring(ui, vis_clip, &mid);
        mid.widget_info(|| {
            egui::WidgetInfo::selected(
                egui::Role::Button,
                mid.enabled(),
                *sel == item || grouped,
                format!("Clip {}", display_name(p, i)),
            )
        });
        if mid.drag_started() {
            if !grouped {
                *sel = item;
            }
            if let Some(origin) = ui.input(|input| input.pointer.press_origin()) {
                ui.data_mut(|d| {
                    d.insert_temp(ui.scope_id().with("tl_grab"), clip.top() - origin.y)
                });
            }
            view.visual_drag = Some((visual.clone(), !grouped));
        }
        if !p.locked(i) {
            let mut assignment = None;
            mid.context_menu(|ui| {
                if ui.button("Move to new track").clicked() {
                    assignment = Some(Some(visual.new_track()));
                    ui.close();
                }
                if ui.button("Delete clip").clicked() {
                    acts.push(Act::DeleteClip(p.meta(i).id));
                    ui.close();
                }
                if ui.button("Automatic track").clicked() {
                    assignment = Some(None);
                    ui.close();
                }
                for (row, track) in visual.tracks.iter().enumerate() {
                    if row != visual_row
                        && visual.accepts(row, p, i, (s, e))
                        && ui.button(format!("Move to track {}", row + 1)).clicked()
                    {
                        assignment = Some(Some(track.number));
                        ui.close();
                    }
                }
            });
            if let Some(track) = assignment {
                *sel = item;
                edit(p, hist, |p| {
                    visual.remember(p);
                    p.meta[i].timeline_track = track;
                });
            }
        }
        if let Some(b) = track(ui, &mid, p, hist) {
            if grouped {
                let delta = view.batch.movement(
                    &b,
                    item,
                    drag_dt(ui, view),
                    *playhead,
                    view.px_per_s,
                    view.snap,
                );
                view.batch.move_from(p, &b, delta);
                visual.remember(p);
                if let Some(pos) = mid.interact_pointer_pos() {
                    let row = row_at(pos.y).max(0.0) as usize;
                    drag_guides(
                        ui,
                        lanes,
                        row_lanes,
                        x_of(view, span(&p.layers[i], p.duration).0),
                        row_y(row + 1),
                        accent,
                    );
                }
            } else {
                let (bs, be) = span(&b.layers[i], b.duration);
                let ns = drag_t(view, p, Selection::Layer(i), bs + drag_dt(ui, view));
                // shortcut: only the start edge snaps while moving, upgrade to snapping either edge if it feels off
                let cap = crate::project::reach(p);
                let (ns, ne) = if marker {
                    (ns.clamp(0.0, crate::project::reach(p)), p.duration)
                } else {
                    move_clip(bs, be, ns - bs, cap)
                };
                visual.remember(p);
                let mut meta = b.meta(i);
                meta.timeline_track = Some(visual.tracks[visual_row].number);
                meta.shift_time(ns - bs);
                if let Some(pos) = mid.interact_pointer_pos() {
                    let row = row_at(pos.y);
                    if row >= 0.0 && pos.y >= rows_top && pos.y < body.bottom() {
                        let row = row as usize;
                        let target = if row == visual_count {
                            Some(visual.new_track())
                        } else if row != visual_row && visual.accepts(row, p, i, (ns, ne)) {
                            Some(visual.tracks[row].number)
                        } else {
                            None
                        };
                        if let Some(number) = target {
                            meta.timeline_track = Some(number);
                            row_painter.rect_stroke(
                                Rect::from_min_size(
                                    Pos2::new(row_lanes.left(), row_y(row + 1)),
                                    Vec2::new(row_lanes.width(), LANE_H),
                                ),
                                3.0,
                                Stroke::new(1.5, accent),
                                StrokeKind::Inside,
                            );
                        }
                    }
                }
                if meta.timeline_track == Some(visual.tracks[visual_row].number)
                    && !visual.accepts(visual_row, &b, i, (ns, ne))
                {
                    continue;
                }
                set_span(&mut p.layers[i], ns, ne);
                *p.meta_mut(i) = meta;
                if let Some(pos) = mid.interact_pointer_pos() {
                    let grab: f32 = ui
                        .data(|d| d.get_temp(ui.scope_id().with("tl_grab")))
                        .unwrap_or(clip.top() - pos.y);
                    let top = pos.y + grab;
                    let moved = Rect::from_min_max(
                        Pos2::new(x_of(view, ns), top),
                        Pos2::new(x_of(view, ne), top + clip.height()),
                    );
                    let row = row_at(pos.y).max(0.0) as usize;
                    let fg =
                        drag_guides(ui, lanes, row_lanes, moved.left(), row_y(row + 1), accent);
                    let (fill, label, _) = clip_paint(layer_color(&p.layers[i]), true, vis.panel_fill);
                    fg.rect_filled(moved, 4.0, fill);
                    fg.rect_stroke(
                        moved,
                        4.0,
                        Stroke::new(2.0, vis.strong_text_color()),
                        StrokeKind::Inside,
                    );
                    paint_clip_icon(
                        &fg,
                        &p.layers[i],
                        Pos2::new(moved.left() + 12.0, moved.center().y),
                        label,
                    );
                    if show_names {
                        fg.text(
                            Pos2::new(moved.left() + 24.0, moved.center().y),
                            Align2::LEFT_CENTER,
                            display_name(p, i),
                            FontId::proportional(12.0),
                            label,
                        );
                    }
                }
            }
        }
        if mid.drag_stopped() {
            view.visual_drag = None;
        }
        let width = EDGE.min(clip.width() * 0.5);
        let can_trim = !p.locked(i) && !modified_pick;
        for left in [true, false].into_iter().filter(|_| can_trim) {
            let x = if left {
                clip.left()
            } else {
                clip.right() - width
            };
            let r = Rect::from_min_size(Pos2::new(x, clip.top()), Vec2::new(width, clip.height()));
            let r = r.intersect(row_lanes);
            if !r.is_positive() {
                continue;
            }
            let resp = ui.interact(r, ui.scope_id().with(("edge", i, left)), Sense::click_and_drag());
            if resp.hovered() || resp.dragged() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
            }
            if resp.drag_started() {
                *sel = Selection::Layer(i);
                view.visual_drag = Some((visual.clone(), false));
            }
            if resp.drag_stopped() {
                view.visual_drag = None;
            }
            if let Some(b) = track(ui, &resp, p, hist) {
                let (bs, be) = span(&b.layers[i], b.duration);
                let t = ui
                    .input(|inp| inp.pointer.latest_pos())
                    .map_or(0.0, |q| view.x_to_t(q.x - lanes.left()));
                let (ns, ne) = trim(
                    bs,
                    be,
                    left,
                    drag_t(view, p, Selection::Layer(i), t),
                    crate::project::reach(p),
                );
                if !visual.accepts(visual_row, &b, i, (ns, ne)) {
                    continue;
                }
                visual.remember(p);
                if let (Layer::Region(region), Layer::Region(original)) =
                    (&mut p.layers[i], &b.layers[i])
                {
                    region.video_card.clone_from(&original.video_card);
                    if let Some(card) = &mut region.video_card {
                        card.advance(ns - bs);
                    }
                }
                if let (
                    Layer::Overlay { media, .. },
                    Layer::Overlay {
                        media: original, ..
                    },
                ) = (&mut p.layers[i], &b.layers[i])
                    && let Some(video) = &original.video
                {
                    let mut video = video.clone();
                    let delta = (ns - bs) * video.speed;
                    video.trim = (video.trim + delta).clamp(0.0, video.duration - 0.001);
                    video.used = ((ne - ns) * video.speed).min(video.duration - video.trim);
                    media.video = Some(video);
                }
                if !crate::templates::retimes_intact(&b.layers[i], &b.meta(i))
                    && (!b.meta(i).motion.is_empty()
                        || matches!(p.layers[i], Layer::Template { .. })
                        || matches!(&p.layers[i],Layer::Region(r) if r.weather_kind().is_some())
                        || matches!(&p.layers[i], Layer::Chart {chart_type,..} if chart_type.diagram_ratio().is_some()))
                {
                    let original = b.meta(i);
                    let meta = p.meta_mut(i);
                    meta.animation_span = original.animation_span;
                    meta.motion = original.motion;
                    meta.resize_animation_span([bs, be], [ns, ne]);
                } else if matches!(&p.layers[i], Layer::Marker { icon, .. } if crate::amenity_animation::drawing(icon).is_some())
                {
                    p.meta_mut(i).animation_span = b.meta(i).animation_span.or(Some([bs, be]));
                } else if matches!(p.layers[i], Layer::Model(_))
                    && p.meta(i).animation_span.is_none()
                {
                    p.meta_mut(i).animation_span = Some([bs, be]);
                }
                // Only a deliberate right trim detaches a pin from the project end.
                if !left && let Layer::Marker { end, .. } = &mut p.layers[i] {
                    *end = Some(ne);
                } else {
                    set_span(&mut p.layers[i], ns, ne);
                }
            }
        }
        let template_tracks = match &p.layers[i] {
            Layer::Template { content, .. } => content.placement_tracks(),
            _ => None,
        };
        let object_path = crate::map_object_path::active(p, i);
        if object_path.is_some()
            || template_tracks.is_some()
            || matches!(
                p.layers[i],
                Layer::Title { .. }
                    | Layer::TextFx { .. }
                    | Layer::Callout { .. }
                    | Layer::Model(_)
                    | Layer::Overlay { .. }
            )
            || p.meta(i).model_attachment.is_some()
        {
            let mut times = if matches!(p.layers[i], Layer::Model(_)) {
                p.meta
                    .get(i)
                    .map_or_else(Vec::new, |meta| meta.model_motion.times())
            } else {
                p.meta(i).transform.times()
            };
            if let Some(path) = object_path {
                times.extend(path.progress.keys.iter().map(|key| key.time));
            }
            if let Layer::Overlay { media, .. } = &p.layers[i]
                && let Some(meta) = p.meta.get(i)
            {
                let media_times = meta.media_motion.times(media.screen, object_path.is_some());
                times.extend(media_times);
            }
            if let Some(tracks) = template_tracks {
                let clock = p.meta(i).animation_span.unwrap_or([s, e]);
                times.extend(
                    tracks
                        .times()
                        .into_iter()
                        .map(|phase| egui::lerp(clock[0]..=clock[1], phase)),
                );
            }
            if let Some(attachment) = p.meta(i).model_attachment {
                times.extend(
                    attachment
                        .settings
                        .rotation_keys
                        .keys
                        .iter()
                        .chain(&attachment.settings.opacity_keys.keys)
                        .map(|key| key.time),
                );
            }
            times.sort_by(f32::total_cmp);
            times.dedup();
            for time in times.into_iter().filter(|time| *time >= s && *time <= e) {
                let c = Pos2::new(x_of(view, time), clip.bottom() - 6.0);
                let hit = Rect::from_center_size(c, Vec2::splat(12.0)).intersect(row_lanes);
                if hit.is_positive() {
                    let key = ui
                        .interact(
                            hit,
                            ui.scope_id().with(("property_key", i, time.to_bits())),
                            Sense::click(),
                        )
                        .on_hover_text(format!("Property key at {time:.2}s"));
                    announce(ui, &key, hit, format!("Property key at {time:.2} s"), false);
                    if key.clicked() {
                        *playhead = time;
                        *sel = Selection::Layer(i);
                    }
                    row_painter.add(Shape::convex_polygon(
                        vec![
                            c + Vec2::new(0.0, -4.0),
                            c + Vec2::new(4.0, 0.0),
                            c + Vec2::new(0.0, 4.0),
                            c + Vec2::new(-4.0, 0.0),
                        ],
                        vis.warn_fg_color,
                        Stroke::NONE,
                    ));
                }
            }
        }
    }

    // ---- vertical scrollbar, when the rows don't fit
    if max_scroll_y > 0.0 {
        let track = Rect::from_min_max(
            Pos2::new(scroll_area.right() - 8.0, scroll_area.top() + 2.0),
            Pos2::new(scroll_area.right() - 2.0, scroll_area.bottom() - 2.0),
        );
        let h = (track.height() * scroll_area.height() / content_h).max(24.0);
        let thumb = Rect::from_min_size(
            Pos2::new(
                track.left(),
                track.top() + (track.height() - h) * scroll_y / max_scroll_y,
            ),
            Vec2::new(track.width(), h),
        );
        let bar = ui.interact(
            track.expand(3.0),
            ui.scope_id().with("tl_vscroll"),
            Sense::drag(),
        );
        if bar.dragged() {
            view.scroll_y = (view.scroll_y
                + bar.drag_delta().y * max_scroll_y / (track.height() - h).max(1.0))
            .clamp(0.0, max_scroll_y);
        }
        let c = if bar.hovered() || bar.dragged() {
            vis.widgets.hovered.bg_fill
        } else {
            vis.widgets.inactive.bg_fill
        };
        painter.rect_filled(thumb, 3.0, c.gamma_multiply(1.6));
    }

    // ---- playhead
    let px = x_of(view, *playhead);
    let red = Color32::from_rgb(226, 75, 74);
    lane_painter.vline(px, body.top()..=body.bottom(), Stroke::new(1.5, red));
    lane_painter.add(Shape::convex_polygon(
        vec![
            Pos2::new(px - 6.0, body.top()),
            Pos2::new(px + 6.0, body.top()),
            Pos2::new(px, body.top() + 9.0),
        ],
        red,
        Stroke::NONE,
    ));

    let separator = ui
        .interact(
            Rect::from_min_max(
                Pos2::new(lanes.left() - 4.0, body.top()),
                Pos2::new(lanes.left() + 4.0, body.bottom()),
            ),
            ui.scope_id().with("timeline-label-width"),
            Sense::drag(),
        )
        .on_hover_cursor(egui::CursorIcon::ResizeHorizontal)
        .on_hover_text("Drag to resize track names");
    if separator.dragged()
        && let Some(pos) = separator.interact_pointer_pos()
    {
        view.label_width = (pos.x - body.left()).clamp(LABEL_MIN, max_label_width);
    }
    painter.vline(
        lanes.left(),
        body.y_range(),
        Stroke::new(
            1.0,
            if separator.hovered() || separator.dragged() {
                accent
            } else {
                vis.text_color().gamma_multiply(0.27)
            },
        ),
    );

    // The editor dispatches keys once, before drawing the timeline.
    for &key in keys {
        let act = match key {
            Shortcut::Undo => Act::Undo,
            Shortcut::Redo => Act::Redo,
            Shortcut::Duplicate => Act::Duplicate,
            Shortcut::SelectAll => Act::SelectAll,
            Shortcut::Cut => Act::Cut,
            Shortcut::Copy => Act::Copy,
            Shortcut::Paste => Act::Paste,
            Shortcut::Split => Act::Split,
            Shortcut::Camera => Act::Camera,
            Shortcut::Flag => Act::Flag,
            Shortcut::TrimBefore => Act::TrimBefore,
            Shortcut::Delete => Act::Delete,
            navigation => {
                *playhead = match navigation {
                    Shortcut::First => 0.,
                    Shortcut::Last => p.duration,
                    Shortcut::PreviousFlag => step(&p.flags, *playhead, false),
                    Shortcut::NextFlag => step(&p.flags, *playhead, true),
                    Shortcut::PreviousStop => step(&jump_targets(p), *playhead, false),
                    Shortcut::NextStop => step(&jump_targets(p), *playhead, true),
                    _ => *playhead,
                };
                continue;
            }
        };
        acts.push(act);
    }

    // ---- apply actions
    let mut req = None;
    if let Some(rect) = marquee {
        let tint = vis.selection.bg_fill;
        row_painter.rect(
            rect,
            2.,
            tint.gamma_multiply(0.2),
            Stroke::new(1., tint),
            StrokeKind::Inside,
        );
    }
    if bg.drag_stopped()
        && let Some((_, additive)) = view.marquee.take()
        && marquee.is_some()
    {
        view.batch.select_box(p, sel, box_clips, additive);
    }
    let ph = *playhead;
    let cb_id = Id::unique("timeline_clipboard");
    let batch_cb_id = Id::unique("timeline_batch_clipboard");
    for a in acts {
        match a {
            Act::Undo => {
                if hist.undo(p) && *sel == Selection::Batch {
                    *sel = Selection::None;
                }
            }
            Act::Redo => {
                if hist.redo(p) && *sel == Selection::Batch {
                    *sel = Selection::None;
                }
            }
            Act::SelectAll => view.batch.select_all(p, sel),
            Act::LayerRow(id, action) => {
                let Some(i) = p.meta.iter().position(|meta| meta.id == id) else {
                    continue;
                };
                match action {
                    RowAction::Visibility => edit(p, hist, |p| {
                        let meta = p.meta_mut(i);
                        meta.hidden = !meta.hidden;
                    }),
                    RowAction::Lock => edit(p, hist, |p| {
                        let meta = p.meta_mut(i);
                        meta.locked = !meta.locked;
                    }),
                    RowAction::Move(up) => {
                        let row = visual.row_for_clip[i];
                        let next = if up {
                            row.checked_sub(1)
                        } else {
                            Some(row + 1)
                        };
                        if let Some(target) = next.and_then(|n| visual.tracks.get(n)) {
                            edit(p, hist, |p| {
                                visual_tracks::Layout::reorder(
                                    p,
                                    visual.tracks[row].number,
                                    target.number,
                                )
                            });
                            if *sel != Selection::Batch
                                || !view.batch.contains(p, Selection::Layer(i))
                            {
                                *sel = Selection::Layer(i);
                            }
                            let row_id = ui.scope_id().with(("label", Some(id)));
                            ui.memory_mut(|memory| memory.request_focus(row_id));
                        }
                    }
                }
            }
            Act::ReorderTrack(TrackDrag::Visual(from), TrackDrag::Visual(to)) => {
                edit(p, hist, |p| visual_tracks::Layout::reorder(p, from, to));
            }
            Act::ReorderTrack(TrackDrag::Audio(from), TrackDrag::Audio(to)) => {
                edit(p, hist, |p| {
                    for clip in &mut p.audio {
                        clip.track = if clip.track == from {
                            to
                        } else if from < clip.track && clip.track <= to {
                            clip.track - 1
                        } else if to <= clip.track && clip.track < from {
                            clip.track + 1
                        } else {
                            clip.track
                        };
                    }
                });
            }
            Act::ReorderTrack(_, _) => {}
            Act::AddTrack => {
                let layout = visual_tracks::Layout::new(p);
                let number = layout.new_track();
                edit(p, hist, |p| {
                    layout.remember(p);
                    p.visual_tracks.push(number);
                });
                let bottom = (layout.tracks.len() + 1) as f32 * LANE_H;
                view.scroll_y = view.scroll_y.max(bottom - scroll_area.height());
            }
            Act::RemoveTrack(number) => {
                let layout = visual_tracks::Layout::new(p);
                let Some(track) = layout.tracks.iter().find(|track| track.number == number) else {
                    continue;
                };
                if track.clips.iter().any(|&i| p.locked(i)) {
                    continue;
                }
                let before = p.clone();
                if !track.clips.is_empty() {
                    let mut batch = Batch::default();
                    let mut removal = Selection::None;
                    batch.select_box(
                        p,
                        &mut removal,
                        track.clips.iter().copied().map(Selection::Layer).collect(),
                        false,
                    );
                    if batch.delete(p).is_err() {
                        req = Some(Request::BatchDeleteBlocked);
                        continue;
                    }
                    *sel = Selection::None;
                }
                p.visual_tracks.retain(|&track| track != number);
                p.visual_track_order.retain(|&track| track != number);
                if *p != before {
                    hist.commit(before);
                }
            }
            Act::Camera => edit(p, hist, |p| {
                *sel = match *sel {
                    Selection::Stop(i) if i < p.stops.len() => {
                        p.stops[i].cam = cam;
                        *sel
                    }
                    _ => add_stop(p, ph, cam),
                }
            }),
            Act::Flag => edit(p, hist, |p| {
                p.flags.push(ph);
                *sel = Selection::Flag(p.flags.len() - 1);
            }),
            Act::Split => {
                if *sel == Selection::Batch {
                    edit(p, hist, |p| view.batch.split(p, ph));
                }
                if let Selection::Audio(k) = *sel
                    && let Some((a, b)) = split_audio(&p.audio[k], ph)
                {
                    edit(p, hist, |p| {
                        p.audio[k] = a;
                        p.audio.insert(k + 1, b);
                    });
                }
                if let Selection::Layer(i) = *sel {
                    edit(p, hist, |p| {
                        split_layer(p, i, ph);
                    });
                }
            }
            Act::Snapshot => req = Some(Request::Snapshot),
            Act::Delete if *sel == Selection::Batch => {
                let before = p.clone();
                if view.batch.delete(p).is_err() {
                    req = Some(Request::BatchDeleteBlocked);
                } else {
                    if *p != before {
                        hist.commit(before);
                    }
                    *sel = Selection::None;
                }
            }
            Act::Delete => req = request_delete(p, sel, hist),
            Act::DeleteClip(id) => {
                if let Some(index) = p.meta.iter().position(|meta| meta.id == id)
                    && !p.locked(index)
                {
                    *sel = Selection::Layer(index);
                    req = request_delete(p, sel, hist);
                }
            }
            Act::Duplicate if *sel == Selection::Batch => {
                let clips = view.batch.copy(p);
                edit(p, hist, |p| clips.paste(p, None, &mut view.batch, sel));
            }
            Act::Duplicate if let Selection::Audio(index) = *sel => {
                let clip = batch::Contents::audio_clip(p, index);
                edit(p, hist, |p| clip.paste(p, None, &mut view.batch, sel));
            }
            Act::Duplicate => edit(p, hist, |p| *sel = duplicate(p, *sel)),
            Act::Copy if matches!(*sel, Selection::Layer(_)) => {
                let mut cb = Clipboard::default();
                cb.copy(p, *sel);
                ui.data_mut(|d| {
                    d.insert_temp(cb_id, cb);
                    d.remove::<batch::Contents>(batch_cb_id);
                });
                ui.ctx().copy_text("Open Map Video timeline clip".into());
            }
            action @ (Act::Cut | Act::Copy) => {
                let single;
                let selected = if *sel == Selection::Batch {
                    &view.batch
                } else {
                    single = batch::Batch::single(p, *sel);
                    &single
                };
                let clips = selected.copy(p);
                if !clips.is_empty() {
                    if matches!(action, Act::Cut) {
                        let before = p.clone();
                        if selected.delete(p).is_err() {
                            req = Some(Request::BatchDeleteBlocked);
                            continue;
                        }
                        hist.commit(before);
                        *sel = Selection::None;
                    }
                    ui.data_mut(|d| {
                        d.insert_temp(batch_cb_id, clips);
                        d.remove::<Clipboard>(cb_id);
                    });
                    ui.ctx().copy_text("Open Map Video timeline clips".into());
                }
            }
            Act::Paste => {
                if let Some(clips) = ui.data(|d| d.get_temp::<batch::Contents>(batch_cb_id)) {
                    edit(p, hist, |p| clips.paste(p, Some(ph), &mut view.batch, sel));
                } else {
                    let cb = ui
                        .data(|d| d.get_temp::<Clipboard>(cb_id))
                        .unwrap_or_default();
                    edit(p, hist, |p| {
                        if cb.0.is_some() {
                            *sel = cb.paste(p, ph);
                        }
                    });
                }
            }
            Act::TrimBefore => {
                if trim_would_orphan(p, ph) {
                    req = Some(Request::TrackingTrimBlocked);
                } else {
                    edit(p, hist, |p| {
                        if trim_before(p, ph) {
                            *playhead = 0.0;
                            *sel = Selection::None;
                        }
                    });
                }
            }
        }
    }
    view.batch.reconcile(p, sel);
    req
}

#[cfg(test)]
mod tests {
    #[test]
    fn accessible_layer_row_actions_follow_identity_and_undo() {
        use egui::accesskit::{Action, ActionRequest, NodeId, Role, TreeId};
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut project = Project {
            layers: vec![
                Layer::new_title("Yangon".into(), [0.5, 0.5], 0.),
                Layer::new_title("Chiang Mai".into(), [0.5, 0.5], 0.),
            ],
            ..Default::default()
        };
        project.ensure_ids();
        let original = project.clone();
        let mut selection = Selection::Layer(0);
        let mut timeline = TimelineView::default();
        let mut history = History::default();
        let mut playhead = 0.;
        let mut frame =
            |project: &mut Project, selection: &mut Selection, history: &mut History, events| {
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(900., 450.))),
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        show(
                            ui,
                            project,
                            &mut playhead,
                            selection,
                            &mut timeline,
                            history,
                            crate::scene::FALLBACK_CAM,
                            &crate::audio::Preview::default(),
                            &Shortcuts::default(),
                            &[],
                        );
                    },
                );
                output.textures_delta.clear();
                output.platform_output.accesskit_update.unwrap().nodes
            };
        let nodes = frame(&mut project, &mut selection, &mut history, vec![]);
        let button = |name| {
            nodes
                .iter()
                .find_map(|(id, node)| {
                    (node.label() == Some(name)
                        && node.role() == Role::Button
                        && node.supports_action(Action::Click))
                    .then_some(*id)
                })
                .unwrap_or_else(|| panic!("Missing accessible action {name}"))
        };
        let click = |target_node: NodeId| {
            egui::Event::AccessKitActionRequest(ActionRequest {
                action: Action::Click,
                target_tree: TreeId::ROOT,
                target_node,
                data: None,
            })
        };
        let hide = button("Hide Yangon");
        let lock = button("Lock Yangon");
        let move_down = button("Move down Yangon");
        frame(
            &mut project,
            &mut selection,
            &mut history,
            vec![click(hide)],
        );
        assert!(project.hidden(0));
        frame(
            &mut project,
            &mut selection,
            &mut history,
            vec![click(move_down)],
        );
        assert_eq!(selection, Selection::Layer(0));
        assert_eq!(project.meta(0).id, original.meta(0).id);
        assert_eq!(project.visual_track_order, [1, 0]);
        frame(
            &mut project,
            &mut selection,
            &mut history,
            vec![click(lock)],
        );
        assert!(project.locked(0));
        assert!(!project.locked(1));
        assert!(history.undo(&mut project));
        assert!(history.undo(&mut project));
        assert!(history.undo(&mut project));
        assert_eq!(project, original);
    }

    #[test]
    fn adjacent_clips_share_a_row_and_vertical_drag_creates_a_track() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut project = Project::default();
        for (name, start, end) in [("Yangon clip", 0., 2.), ("Bangkok clip", 2., 4.)] {
            let mut layer = Layer::new_title(name.into(), [0.5, 0.5], 0.);
            set_span(&mut layer, start, end);
            project.layers.push(layer);
        }
        project.ensure_ids();
        let original = project.clone();
        let mut selection = Selection::None;
        let mut timeline = TimelineView::default();
        let mut history = History::default();
        let mut playhead = 0.;
        let mut frame = |project: &mut Project, history: &mut History, events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(900., 450.))),
                    events,
                    ..Default::default()
                },
                |ui| {
                    show(
                        ui,
                        project,
                        &mut playhead,
                        &mut selection,
                        &mut timeline,
                        history,
                        crate::scene::FALLBACK_CAM,
                        &crate::audio::Preview::default(),
                        &Shortcuts::default(),
                        &[],
                    );
                },
            );
            output.textures_delta.clear();
            output.platform_output.accesskit_update.unwrap().nodes
        };
        let nodes = frame(&mut project, &mut history, vec![]);
        let clip_center = |name| {
            let rect = nodes
                .iter()
                .find_map(|(_, node)| node.bounds().filter(|_| node.label() == Some(name)))
                .expect("visible clip button");
            Pos2::new(
                ((rect.x0 + rect.x1) * 0.5) as f32,
                ((rect.y0 + rect.y1) * 0.5) as f32,
            )
        };
        let first = clip_center("Clip Yangon clip");
        assert_eq!(first.y, clip_center("Clip Bangkok clip").y);
        let second_row = first + Vec2::new(0., LANE_H);
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            pressed,
            button: egui::PointerButton::Primary,
            modifiers: egui::Modifiers::NONE,
        };
        frame(
            &mut project,
            &mut history,
            vec![egui::Event::PointerMoved(first), button(first, true)],
        );
        frame(
            &mut project,
            &mut history,
            vec![egui::Event::PointerMoved(second_row)],
        );
        frame(&mut project, &mut history, vec![button(second_row, false)]);
        assert_ne!(project.meta[0].timeline_track, None);
        assert_eq!(span(&project.layers[0], project.duration), (0., 2.));
        assert_eq!(visual_tracks::Layout::new(&project).tracks.len(), 2);
        assert!(history.undo(&mut project));
        assert_eq!(project, original);
    }

    #[test]
    fn track_grip_reorders_rows_and_divider_collapses_names() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut project = Project {
            layers: vec![
                Layer::new_title("Yangon".into(), [0.5, 0.5], 0.),
                Layer::new_title("Bangkok".into(), [0.5, 0.5], 0.),
            ],
            ..Default::default()
        };
        project.ensure_ids();
        let original = project.clone();
        let mut selection = Selection::None;
        let mut view = TimelineView::default();
        let mut history = History::default();
        let mut playhead = 0.;
        let frame = |project: &mut Project,
                     history: &mut History,
                     view: &mut TimelineView,
                     selection: &mut Selection,
                     playhead: &mut f32,
                     events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(900., 450.))),
                    events,
                    ..Default::default()
                },
                |ui| {
                    show(
                        ui,
                        project,
                        playhead,
                        selection,
                        view,
                        history,
                        crate::scene::FALLBACK_CAM,
                        &crate::audio::Preview::default(),
                        &Shortcuts::default(),
                        &[],
                    );
                },
            );
            output.textures_delta.clear();
            output.platform_output.accesskit_update.unwrap().nodes
        };
        let nodes = frame(
            &mut project,
            &mut history,
            &mut view,
            &mut selection,
            &mut playhead,
            vec![],
        );
        let label = nodes
            .iter()
            .find_map(|(_, node)| node.bounds().filter(|_| node.label() == Some("Bangkok")))
            .unwrap();
        let rect = Rect::from_min_max(
            Pos2::new(label.x0 as f32, label.y0 as f32),
            Pos2::new(label.x1 as f32, label.y1 as f32),
        );
        let grip = Pos2::new(rect.left() - 8., rect.center().y);
        let press = |pos, pressed| egui::Event::PointerButton {
            pos,
            pressed,
            button: egui::PointerButton::Primary,
            modifiers: egui::Modifiers::NONE,
        };
        let mut drag = |from, to| {
            for events in [
                vec![egui::Event::PointerMoved(from), press(from, true)],
                vec![egui::Event::PointerMoved(to)],
                vec![press(to, false)],
            ] {
                frame(
                    &mut project,
                    &mut history,
                    &mut view,
                    &mut selection,
                    &mut playhead,
                    events,
                );
            }
        };
        drag(grip, grip - Vec2::new(0., LANE_H));
        let divider = Pos2::new(rect.right(), rect.center().y);
        drag(divider, divider - Vec2::new(150., 0.));
        assert_eq!(project.visual_track_order, [1, 0]);
        assert_eq!(paint_order(&project), [0, 1]);
        assert_eq!(project.layers, original.layers);
        assert!(view.label_width < LABEL_COMPACT);
        assert!(history.undo(&mut project));
        assert_eq!(project, original);
    }

    use super::*;
    use crate::project::{Region, RegionFx};

    const CAM: Camera = Camera {
        center: [0.0, 0.0],
        zoom: 3.0,
        bearing: 0.0,
        pitch: 0.0,
    };

    fn stop(t: f32, lon: f64) -> CameraStop {
        CameraStop {
            t,
            hold: 0.0,
            ease: Ease::InOut,
            cam: Camera {
                center: [lon, 10.0],
                zoom: 4.0,
                bearing: 0.0,
                pitch: 0.0,
            },
            style: None,
            labels: None,
            dim: 0.0,
            transition: Default::default(),
            zoom_delay: 0.0,
            zoom_dur: None,
            camera_phase: None,
        }
    }
    fn with_layer(l: Layer) -> Project {
        Project {
            layers: vec![l],
            ..Project::default()
        }
    }
    fn title(s: f32, e: f32) -> Layer {
        {
            let mut l = Layer::new_title("Hi".into(), [0.5, 0.5], 0.0);
            set_span(&mut l, s, e);
            l
        }
    }
    fn title_0_to_6() -> Project {
        with_layer(title(0.0, 6.0))
    }
    fn route_0_to_4() -> Project {
        let mut l = Layer::new_route(vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0]], false);
        if let Layer::Route {
            effect_dur,
            start,
            end,
            ..
        } = &mut l
        {
            (*start, *end, *effect_dur) = (0.0, 4.0, 4.0);
        }
        with_layer(l)
    }
    fn region_2_to_8() -> Project {
        let mut r = Region::new("R".into(), vec![]);
        (r.start, r.end, r.exit) = (2.0, 8.0, ExitFx::Erase);
        with_layer(Layer::Region(r))
    }
    fn marker_proj() -> Project {
        with_layer(Layer::new_marker([0.0, 0.0], "M".into(), [255; 4], 1.0))
    }
    fn proj_with_stop_at(t: f32) -> Project {
        Project {
            stops: vec![stop(t, 0.0)],
            ..Project::default()
        }
    }
    fn demo() -> Project {
        Project {
            stops: vec![stop(0.0, 0.0), stop(4.0, 20.0), stop(8.0, 40.0)],
            layers: vec![title(2.0, 6.0)],
            flags: vec![1.0],
            ..Project::default()
        }
    }
    fn times(l: &Layer) -> (f32, f32) {
        span(l, 12.0)
    }
    fn pts(l: &Layer) -> &Vec<[f64; 2]> {
        let Layer::Route { points, .. } = l else {
            panic!()
        };
        points
    }
    fn last_point(l: &Layer) -> [f64; 2] {
        *pts(l).last().unwrap()
    }
    fn first_point(l: &Layer) -> [f64; 2] {
        pts(l)[0]
    }
    fn exit_of(l: &Layer) -> ExitFx {
        let Layer::Region(r) = l else { panic!() };
        r.exit
    }
    fn fx_of(l: &Layer) -> RegionFx {
        let Layer::Region(r) = l else { panic!() };
        r.effect
    }
    fn dur_of(l: &Layer) -> f32 {
        let Layer::Region(r) = l else { panic!() };
        r.effect_dur
    }

    #[test]
    fn split_region_keeps_remaining_effect_delay() {
        let mut r = Region::new("Delay".into(), vec![]);
        r.controls.delay = 3.0;
        r.end = 8.0;
        let p = Project {
            layers: vec![Layer::Region(r)],
            ..Default::default()
        };
        let (_, Layer::Region(after)) = split(&p, 0, 1.0).unwrap() else {
            panic!()
        };
        assert_eq!(after.controls.delay, 2.0);
        assert_eq!(after.effect, RegionFx::DrawBorder);
        let (_, Layer::Region(after)) = split(&p, 0, 4.0).unwrap() else {
            panic!()
        };
        assert_eq!(after.controls.delay, 0.0);
    }

    #[test]
    fn retimed_split_keeps_source_position() {
        let clip: AudioClip = serde_json::from_value(serde_json::json!({"path":"a.wav","start":0,"volume":1,"length":10,"trim":2,"used":6,"speed":2})).unwrap();
        let (a, b) = split_audio(&clip, 1.5).unwrap();
        assert_eq!((a.used, b.trim, b.used), (3.0, 5.0, 3.0));
        assert_eq!((a.play_len(), b.play_len()), (1.5, 1.5));
    }

    #[test]
    fn retimed_trim_keeps_sound_in_place() {
        let mut clip: AudioClip = serde_json::from_value(serde_json::json!({"path":"a.wav","start":2,"volume":1,"length":10,"trim":2,"used":6,"speed":2})).unwrap();
        trim_audio_start(&mut clip, 1.0);
        assert_eq!(
            (clip.start, clip.trim, clip.used, clip.play_len()),
            (3.0, 4.0, 4.0, 2.0)
        );
    }

    #[test]
    fn clip_labels_icons_and_edges_meet_contrast_in_both_themes() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);
        for theme in [egui::Theme::Dark, egui::Theme::Light] {
            let bg = ctx.style_of(theme).visuals.panel_fill;
            for rgb in [
                [109, 168, 248], [172, 139, 251], [247, 163, 104], [70, 196, 196],
                [98, 182, 217], [72, 188, 144], [241, 194, 90], [251, 139, 157],
                [154, 193, 110], [236, 132, 94], [158, 156, 236], [100, 188, 170],
            ] {
                for selected in [false, true] {
                    let (fill, label, ink) = clip_paint(Color32::from_rgb(rgb[0], rgb[1], rgb[2]), selected, bg);
                    let c = crate::theme::contrast;
                    assert!(c(label, fill) >= 4.5, "{theme:?} {rgb:?} label and icon {}", c(label, fill));
                    assert!(c(ink, bg) >= 3.0, "{theme:?} {rgb:?} edge {}", c(ink, bg));
                }
            }
        }
    }

    #[test]
    fn clip_colors_follow_tool_presets() {
        let mut route = Layer::new_route(vec![], false);
        let color = layer_color(&route);
        if let Layer::Route { color, .. } = &mut route {
            *color = [255, 0, 0, 255];
        }
        assert_eq!(layer_color(&route), color);
        assert_ne!(
            layer_color(&Layer::new_title(String::new(), [0.5, 0.5], 0.0)),
            color
        );
    }

    #[test]
    fn audio_split_and_trim_keep_the_sound_in_place() {
        let c = AudioClip {
            asset_ref: None,
            speed: 1.0,
            path: "a.mp3".into(),
            start: 2.0,
            volume: 1.0,
            length: 20.0,
            name: String::new(),
            trim: 1.0,
            used: 0.0,
            fade_in: 1.0,
            fade_out: 1.0,
            track: 1,
        };
        let (a, b) = split_audio(&c, 7.0).unwrap();
        assert_eq!(
            (a.start, a.trim, a.play_len(), a.fade_out),
            (2.0, 1.0, 5.0, 0.0)
        );
        assert_eq!(
            (b.start, b.trim, b.play_len(), b.fade_in, b.track),
            (7.0, 6.0, 14.0, 0.0, 1)
        );
        assert!(
            split_audio(&c, 2.0).is_none() && split_audio(&c, 21.0).is_none(),
            "not at or past the edges"
        );
        let mut t = c.clone();
        trim_audio_start(&mut t, 3.0);
        assert_eq!(
            (t.start, t.trim, t.end()),
            (5.0, 4.0, c.end()),
            "start moves, end stays"
        );
        trim_audio_start(&mut t, -10.0);
        assert_eq!(
            (t.start, t.trim),
            (1.0, 0.0),
            "can't reach before the file start"
        );
    }

    #[test]
    fn time_px_roundtrip() {
        let v = TimelineView {
            scroll_x: 135.,
            ..Default::default()
        };
        assert_eq!(v.t_to_x(2.0), 45.0);
        assert!((v.x_to_t(v.t_to_x(7.3)) - 7.3).abs() < 1e-5);
    }
    #[test]
    fn snap_to_near_target() {
        assert_eq!(snap(2.04, &[2.0, 5.0], 90., true), 2.0);
    }
    #[test]
    fn snap_grid_when_far() {
        assert_eq!(snap(3.47, &[2.0], 90., true), 3.5);
    }
    #[test]
    fn snap_off_is_raw() {
        assert_eq!(snap(2.04, &[2.0], 90., false), 2.04);
    }
    #[test]
    fn snap_excludes_dragged() {
        let t = snap_targets(&proj_with_stop_at(4.0), 0.0, Selection::Stop(0));
        assert!(!t.contains(&4.0));
        assert!(snap_targets(&proj_with_stop_at(4.5), 0.0, Selection::None).contains(&4.5));
    }
    #[test]
    fn split_title() {
        let (a, b) = split(&title_0_to_6(), 0, 2.5).unwrap();
        assert_eq!(times(&a), (0.0, 2.5));
        assert_eq!(times(&b), (2.5, 6.0));
    }
    #[test]
    fn trim_frame_route_keeps_original_drawing_clock() {
        let mut p = Project {
            duration: 8.,
            ..Default::default()
        };
        let mut layer = Layer::new_route(vec![[0., 0.], [1., 1.]], false);
        if let Layer::Route {
            screen,
            effect_dur,
            end,
            ..
        } = &mut layer
        {
            *screen = Some(vec![[0.2, 0.3], [0.4, 0.5]]);
            *effect_dur = 4.;
            *end = 6.;
        }
        p.layers.push(layer);
        assert!(trim_before(&mut p, 2.));
        let Layer::Route {
            start, effect_dur, ..
        } = p.render_text_layer(0, 1.).unwrap()
        else {
            panic!()
        };
        assert_eq!(progress(1., start, start + effect_dur), 0.9375);
    }

    #[test]
    fn drag_pin_edges_shortens_extends_and_undo_restores_open_end() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut p = marker_proj();
        p.duration = 5.;
        p.ensure_ids();
        let mut view = TimelineView::default();
        let scale = view.px_per_s;
        let mut history = History::default();
        let mut selection = Selection::None;
        let mut frame = |p: &mut Project, events| {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(900., 450.))),
                    events,
                    ..Default::default()
                },
                |ui| {
                    show(
                        ui,
                        p,
                        &mut 0.,
                        &mut selection,
                        &mut view,
                        &mut history,
                        crate::scene::FALLBACK_CAM,
                        &crate::audio::Preview::default(),
                        &Shortcuts::default(),
                        &[],
                    );
                },
            );
            out.textures_delta.clear();
            out.platform_output.accesskit_update.unwrap().nodes
        };
        let nodes = frame(&mut p, vec![]);
        let r = nodes
            .iter()
            .find_map(|(_, n)| n.bounds().filter(|_| n.label() == Some("Clip M")))
            .unwrap();
        let at = |x| Pos2::new(x, ((r.y0 + r.y1) / 2.) as f32);
        let press = |pos, pressed| egui::Event::PointerButton {
            pos,
            pressed,
            button: egui::PointerButton::Primary,
            modifiers: egui::Modifiers::NONE,
        };
        let mut drag = |p: &mut Project, from, to| {
            frame(p, vec![egui::Event::PointerMoved(from), press(from, true)]);
            frame(p, vec![egui::Event::PointerMoved(to)]);
            frame(p, vec![press(to, false)]);
            frame(p, vec![]);
        };
        let right = r.x1 as f32;
        drag(&mut p, at(right - 2.), at(right - 2. * scale));
        assert_eq!(span(&p.layers[0], p.duration), (1., 3.));
        drag(&mut p, at(right - 2. * scale - 2.), at(right - scale));
        assert_eq!(span(&p.layers[0], p.duration), (1., 4.));
        drag(&mut p, at(r.x0 as f32 + 2.), at(r.x0 as f32 + scale));
        assert_eq!(span(&p.layers[0], p.duration), (2., 4.));
        for _ in 0..3 {
            assert!(history.undo(&mut p));
        }
        assert!(matches!(p.layers[0], Layer::Marker { end: None, .. }));
    }

    #[test]
    fn timed_markers_move_split_trim_and_keep_their_animation_clock() {
        let mut p = Project {
            duration: 8.,
            ..Default::default()
        };
        let mut marker = Layer::new_marker([0., 0.], "Timed".into(), [255; 4], 1.);
        if let Layer::Marker { end, fade_out, .. } = &mut marker {
            *end = Some(6.);
            *fade_out = 1.;
        }
        p.layers.push(marker);
        assert_eq!(span(&p.layers[0], p.duration), (1., 6.));
        assert_eq!(crate::project::content_end(&p), Some(6.));
        let original = p.render_text_layer(0, 4.).unwrap();
        assert!(split_layer(&mut p, 0, 3.));
        assert_eq!(p.render_text_layer(1, 4.).unwrap(), original);
        assert!(p.render_text_layer(0, 4.).is_none());
        let mut trim = p.clone();
        assert!(trim_before(&mut trim, 4.));
        assert_eq!(trim.layers.len(), 1);
        assert_eq!(span(&trim.layers[0], trim.duration), (0., 2.));
        let Layer::Marker { appear, end, .. } = trim.render_text_layer(0, 1.).unwrap() else {
            panic!()
        };
        assert_eq!((appear, end), (-3., Some(2.)));
        assert!(trim_before(&mut p, 7.));
        assert!(p.layers.is_empty());
        let mut timed = Layer::new_marker([0., 0.], "Move".into(), [255; 4], 1.);
        if let Layer::Marker { end, .. } = &mut timed {
            *end = Some(3.);
        }
        place(&mut timed, 4., 10.);
        assert_eq!(span(&timed, 10.), (4., 6.));
        let mut legacy = Layer::new_marker([0., 0.], "Old".into(), [255; 4], 1.);
        place(&mut legacy, 4., 10.);
        assert_eq!(span(&legacy, 10.), (4., 10.));
    }

    #[test]
    fn split_frame_route_preserves_geometry_and_original_animation_clock() {
        let mut p = Project::default();
        let mut layer = Layer::new_route(vec![[0., 0.], [1., 1.]], false);
        if let Layer::Route {
            screen,
            effect_dur,
            end,
            ..
        } = &mut layer
        {
            *screen = Some(vec![[0.2, 0.3], [0.3, 0.5], [0.4, 0.3]]);
            *effect_dur = 2.0;
            *end = 6.0;
        }
        p.layers.push(layer);
        let original = p.render_text_layer(0, 1.5).unwrap();
        assert!(split_layer(&mut p, 0, 1.0));
        assert_eq!(p.render_text_layer(1, 1.5).unwrap(), original);
        assert!(p.render_text_layer(0, 1.5).is_none());
    }

    #[test]
    fn split_route_joins() {
        let (a, b) = split(&route_0_to_4(), 0, 2.0).unwrap();
        assert_eq!(last_point(&a), first_point(&b));
        assert_eq!(first_point(&a), [0.0, 0.0]);
        assert_eq!(last_point(&b), [10.0, 10.0]);
        assert_eq!((times(&a), times(&b)), ((0.0, 2.0), (2.0, 4.0)));
    }
    #[test]
    fn split_route_mid_draw_keeps_drawing() {
        // effect_dur 4, cut at 1: still drawing, 3 s left
        let (_, b) = split(&route_0_to_4(), 0, 1.0).unwrap();
        let Layer::Route {
            effect, effect_dur, ..
        } = b
        else {
            panic!()
        };
        assert_eq!((effect, effect_dur), (RouteFx::DrawOn, 3.0));
        // cut after the draw finished
        let mut p = route_0_to_4();
        if let Layer::Route { effect_dur, .. } = &mut p.layers[0] {
            *effect_dur = 1.0;
        }
        let (_, b) = split(&p, 0, 2.0).unwrap();
        let Layer::Route {
            effect, effect_dur, ..
        } = b
        else {
            panic!()
        };
        assert_eq!((effect, effect_dur), (RouteFx::FadeIn, 0.0));
    }
    #[test]
    fn trim_tiny_clip_does_not_panic() {
        assert_eq!(trim(0.0, 0.05, true, 0.0, 12.0), (0.0, 0.05));
        let _ = trim(0.0, 0.05, false, 0.0, 0.0);
    }
    #[test]
    fn trim_before_keeps_remaining_hold() {
        let mut p = demo();
        p.stops[1].hold = 3.0; // holds 4..7
        trim_before(&mut p, 5.0);
        assert_eq!(p.stops[0].hold, 2.0);
    }

    #[test]
    fn trim_before_keeps_the_remaining_delayed_zoom_window() {
        let fallback = crate::scene::FALLBACK_CAM;
        let mut project = demo();
        project.duration = 16.0;
        project.stops.truncate(2);
        project.stops[0].t = 0.0;
        project.stops[0].hold = 2.0;
        project.stops[0].cam.zoom = 4.0;
        project.stops[0].dim = 0.1;
        project.stops[1].t = 12.0;
        project.stops[1].cam.zoom = 14.0;
        project.stops[1].cam.bearing = 40.0;
        project.stops[1].cam.pitch = 35.0;
        project.stops[1].style = Some(crate::project::MapStyle::Dark);
        project.stops[1].labels = Some(false);
        project.stops[1].transition = crate::project::MapTransition::InkBleed;
        project.stops[1].dim = 0.9;
        project.stops[1].zoom_delay = 3.0;
        project.stops[1].zoom_dur = Some(4.0);
        for ease in [Ease::Linear, Ease::InOut, Ease::Out, Ease::Cinematic] {
            project.stops[1].ease = ease;
            for cuts in [[1.0, 0.0], [3.0, 0.0], [7.0, 1.0], [10.0, 0.0]] {
                let mut trimmed = project.clone();
                for cut in cuts.into_iter().filter(|&cut| cut > 0.) {
                    assert!(trim_before(&mut trimmed, cut));
                }
                let trimmed: Project =
                    serde_json::from_str(&serde_json::to_string(&trimmed).unwrap()).unwrap();
                let cut = cuts.iter().sum::<f32>();
                for step in 0..=16 {
                    let time = (12.0 - cut) * step as f32 / 16.0;
                    let original = camera_at(&project.stops, time + cut, fallback);
                    let actual = camera_at(&trimmed.stops, time, fallback);
                    assert!(
                        (original.zoom - actual.zoom).abs() < 1e-5,
                        "{ease:?}, cut={cut}, time={time}"
                    );
                    assert!(
                        (original.bearing - actual.bearing).abs() < 1e-4,
                        "{ease:?}, cut={cut}, time={time}, bearing {} vs {}",
                        original.bearing,
                        actual.bearing
                    );
                    assert!((original.pitch - actual.pitch).abs() < 1e-5);
                    assert!((original.center[0] - actual.center[0]).abs() < 1e-5);
                    let original = map_at(&project, time + cut);
                    let actual = map_at(&trimmed, time);
                    assert_eq!((actual.from, actual.to), (original.from, original.to));
                    assert_eq!(actual.transition, original.transition);
                    assert!((actual.mix - original.mix).abs() < 1e-5);
                    assert!((actual.dim - original.dim).abs() < 1e-5);
                }
            }
        }
    }
    #[test]
    fn split_flight_cuts_on_great_circle() {
        let mut p = route_0_to_4();
        if let Layer::Route { flight, points, .. } = &mut p.layers[0] {
            (*flight, *points) = (true, vec![[0.0, 0.0], [90.0, 0.0]]);
        }
        let (a, b) = split(&p, 0, 2.0).unwrap();
        assert!(pts(&a).len() > 10 && matches!(a, Layer::Route { flight: false, .. }));
        assert_eq!(last_point(&a), first_point(&b));
    }
    #[test]
    fn split_region_no_redraw_at_cut() {
        let (a, b) = split(&region_2_to_8(), 0, 5.0).unwrap();
        assert_eq!(exit_of(&a), ExitFx::None);
        assert_eq!((fx_of(&b), dur_of(&b)), (RegionFx::FadeIn, 0.0));
    }
    #[test]
    fn split_rejects_edges_and_markers() {
        assert!(split(&title_0_to_6(), 0, 0.05).is_none());
        assert!(split(&marker_proj(), 0, 1.0).is_none());
    }
    #[test]
    fn move_and_trim_clamp() {
        assert_eq!(move_clip(1.0, 3.0, -5.0, 12.0), (0.0, 2.0));
        assert_eq!(move_clip(10.0, 11.0, 5.0, 12.0), (11.0, 12.0));
        assert_eq!(trim(1.0, 3.0, true, 2.98, 12.0), (2.9, 3.0));
        assert_eq!(trim(1.0, 3.0, false, 1.02, 12.0), (1.0, 1.1));
    }
    #[test]
    fn step_jumps() {
        let t = [0.0, 2.0, 5.0, 12.0];
        assert_eq!(step(&t, 3.0, true), 5.0);
        assert_eq!(step(&t, 3.0, false), 2.0);
        assert_eq!(step(&t, 12.0, true), 12.0);
        assert_eq!(step(&t, 0.0, false), 0.0);
    }
    #[test]
    fn duplicate_offsets_and_selects() {
        let mut p = title_0_to_6();
        let s = duplicate(&mut p, Selection::Layer(0));
        assert_eq!(s, Selection::Layer(1));
        assert_eq!(times(&p.layers[1]), (0.5, 6.5));
        assert_eq!(layer_label(&p.layers[1], 1), "Hi copy");
    }
    #[test]
    fn paste_at_playhead() {
        let mut c = Clipboard(None);
        let mut p = title_0_to_6();
        c.copy(&p, Selection::Layer(0));
        c.paste(&mut p, 10.0);
        assert_eq!(times(&p.layers[1]), (6.0, 12.0));
    }
    #[test]
    fn marker_moves_appear() {
        let mut m = marker_proj().layers.remove(0);
        place(&mut m, 4.0, 12.0);
        assert_eq!(span(&m, 12.0), (4.0, 12.0));
    }
    #[test]
    fn delete_removes_and_clears() {
        let mut p = demo();
        assert_eq!(delete(&mut p, Selection::Flag(0)), Selection::None);
        assert!(p.flags.is_empty());
        delete(&mut p, Selection::Stop(1));
        assert_eq!(p.stops.len(), 2);
    }
    #[test]
    fn trim_before_shifts_everything() {
        let mut p = demo();
        let cam = camera_at(&p.stops, 3.0, CAM);
        trim_before(&mut p, 3.0);
        assert_eq!(p.duration, 9.0);
        assert_eq!(p.stops[0].t, 0.0);
        assert_eq!(p.stops[0].cam, cam);
        assert_eq!(p.stops[0].style, Some(p.style));
        assert_eq!(
            p.stops.iter().map(|s| s.t).collect::<Vec<_>>(),
            [0.0, 1.0, 5.0]
        );
        assert_eq!(times(&p.layers[0]), (0.0, 3.0));
        assert!(p.flags.is_empty());
    }
    #[test]
    fn trim_before_noop_at_edges() {
        let mut p = demo();
        let q = p.clone();
        trim_before(&mut p, 0.0);
        assert_eq!(p, q);
        trim_before(&mut p, 11.95);
        assert_eq!(p, q);
    }
    #[test]
    fn trim_before_drops_ended_clips() {
        let mut p = demo();
        trim_before(&mut p, 7.0);
        assert!(p.layers.is_empty());
    }
    #[test]
    fn undo_redo() {
        let mut h = History::default();
        let mut p = Project::default();
        let before = p.clone();
        p.duration = 20.;
        h.commit(before);
        assert!(h.undo(&mut p));
        assert_eq!(p.duration, 12.);
        assert!(h.redo(&mut p));
        assert_eq!(p.duration, 20.);
    }
    #[test]
    fn commit_clears_redo_and_caps() {
        let mut h = History::default();
        let mut p = Project::default();
        for _ in 0..250 {
            h.commit(p.clone());
        }
        assert_eq!(h.past.len(), 200);
        h.undo(&mut p);
        h.commit(p.clone());
        assert!(!h.redo(&mut p));
    }
}
