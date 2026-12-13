use crate::geo::{to_lonlat, to_world};
use crate::project::{Camera, CameraStop, Ease, MapStyle, MapTransition, Project};

/// Uniform exposure samples for a 180° shutter centred at the frame time.
pub(crate) fn blur_times(time: f32, fps: u32, samples: u32) -> Vec<f32> {
    if samples <= 1 {
        return vec![time];
    }
    let fps = fps.max(1) as f32;
    (0..samples)
        .map(|i| time + (i as f32 / (samples - 1) as f32 - 0.5) * 0.5 / fps)
        .collect()
}

pub fn ease(e: Ease, x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    match e {
        Ease::Linear => x,
        Ease::InOut => {
            if x < 0.5 {
                4.0 * x.powi(3)
            } else {
                1.0 - (-2.0 * x + 2.0).powi(3) / 2.0
            }
        }
        Ease::Out => 1.0 - (1.0 - x).powi(3),
        Ease::Cinematic => {
            if x < 0.5 {
                16.0 * x.powi(5)
            } else {
                1.0 - (-2.0 * x + 2.0).powi(5) / 2.0
            }
        }
    }
}

pub(crate) fn ease_label(curve: Ease) -> &'static str {
    match curve {
        Ease::Linear => "Linear",
        Ease::InOut => "Ease in/out",
        Ease::Out => "Ease out",
        Ease::Cinematic => "Cinematic",
    }
}

/// Clamped 0..1, ease-in-out cubic.
pub fn progress(t: f32, start: f32, end: f32) -> f32 {
    if end <= start {
        return if t >= end { 1.0 } else { 0.0 };
    }
    ease(Ease::InOut, (t - start) / (end - start))
}

fn sorted(stops: &[CameraStop]) -> Vec<CameraStop> {
    let mut s = stops.to_vec();
    s.sort_by(|a, b| a.t.total_cmp(&b.t));
    s
}

/// Where `t` sits in sorted non-empty stops: the stop it is at or past, plus the
/// next stop and leg start when a transition is under way.
fn locate(s: &[CameraStop], t: f32) -> (usize, Option<(usize, f32)>) {
    let i = s.partition_point(|x| x.t <= t).saturating_sub(1);
    if i + 1 >= s.len() || t < s[i].t {
        return (i, None);
    }
    let ls = (s[i].t + s[i].hold).min(s[i + 1].t);
    (i, (t >= ls).then_some((i + 1, ls)))
}

/// Linear window fraction 0..1: 0 before the window, 1 from its end (empty windows hold until then).
pub(crate) fn leg_frac(t: f32, ls: f32, end: f32) -> f32 {
    if t >= end {
        1.0
    } else if end <= ls {
        0.0
    } else {
        ((t - ls) / (end - ls)).clamp(0.0, 1.0)
    }
}

fn remaining_ease(curve: Ease, phase: f32, progress: f32) -> f32 {
    let phase = phase.clamp(0., 1.);
    if phase == 0. {
        return ease(curve, progress);
    }
    let start = ease(curve, phase);
    let remaining = 1. - start;
    if remaining == 0. {
        return progress;
    }
    ((ease(curve, phase + (1. - phase) * progress) - start) / remaining).clamp(0., 1.)
}

pub fn camera_at(stops: &[CameraStop], t: f32, fallback: Camera) -> Camera {
    if stops.is_empty() {
        return fallback;
    }
    let s = sorted(stops);
    let (i, leg) = locate(&s, t);
    let Some((j, ls)) = leg else { return s[i].cam };
    let (a, b) = (&s[i].cam, &s[j]);
    if t >= b.t {
        return b.cam;
    }
    if t <= ls {
        return *a; // avoid world round-trip drift at the leg start
    }
    let [camera_phase, zoom_phase] = b.camera_phase.unwrap_or_default();
    let f = remaining_ease(b.ease, camera_phase, leg_frac(t, ls, b.t));
    let zs = (ls + b.zoom_delay).min(b.t);
    let ze = b.zoom_dur.map_or(b.t, |d| zs + d).min(b.t);
    let zf = remaining_ease(b.ease, zoom_phase, leg_frac(t, zs, ze));
    let (wa, wb) = (to_world(a.center), to_world(b.cam.center));
    let dx = (wb[0] - wa[0] + 0.5).rem_euclid(1.0) - 0.5;
    let w = [wa[0] + dx * f as f64, wa[1] + (wb[1] - wa[1]) * f as f64];
    let db = (b.cam.bearing - a.bearing + 540.0).rem_euclid(360.0) - 180.0;
    Camera {
        center: to_lonlat(w),
        zoom: a.zoom + (b.cam.zoom - a.zoom) * zf as f64, // shortcut: no van Wijk zoom-out between far stops, upgrade when long flyovers look flat
        bearing: (a.bearing + db * f).rem_euclid(360.0),
        pitch: a.pitch + (b.cam.pitch - a.pitch) * f,
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct MapState {
    pub from: (MapStyle, bool),
    pub to: (MapStyle, bool),
    /// 0 = from, 1 = to
    pub mix: f32,
    pub transition: MapTransition,
    pub dim: f32,
}

pub fn map_at(p: &Project, t: f32) -> MapState {
    let s = sorted(&p.stops);
    let (mut st, mut lb) = (p.style, p.labels);
    let resolved: Vec<_> = s
        .iter()
        .map(|x| {
            st = x.style.unwrap_or(st);
            lb = x.labels.unwrap_or(lb);
            (st, lb)
        })
        .collect();
    if s.is_empty() {
        return MapState {
            from: (p.style, p.labels),
            to: (p.style, p.labels),
            mix: 0.0,
            transition: MapTransition::Dissolve,
            dim: 0.0,
        };
    }
    let (i, leg) = locate(&s, t);
    let Some((j, ls)) = leg else {
        return MapState {
            from: resolved[i],
            to: resolved[i],
            mix: 0.0,
            transition: MapTransition::Dissolve,
            dim: s[i].dim,
        };
    };
    if t >= s[j].t {
        return MapState {
            from: resolved[j],
            to: resolved[j],
            mix: 0.0,
            transition: MapTransition::Dissolve,
            dim: s[j].dim,
        };
    }
    let end = s[j];
    let fraction = leg_frac(t, ls, end.t);
    let phase = end.camera_phase.unwrap_or_default()[0].clamp(0., 1.);
    let mix = ease(end.ease, phase + (1. - phase) * fraction);
    let dim_progress = remaining_ease(end.ease, phase, fraction);
    MapState {
        from: resolved[i],
        to: resolved[j],
        mix,
        transition: end.transition,
        dim: s[i].dim + (end.dim - s[i].dim) * dim_progress,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CAM: Camera = Camera {
        center: [0.0, 0.0],
        zoom: 3.0,
        bearing: 0.0,
        pitch: 0.0,
    };

    fn stop(t: f32, cam: Camera) -> CameraStop {
        CameraStop {
            t,
            hold: 0.0,
            ease: Ease::InOut,
            cam,
            style: None,
            labels: None,
            dim: 0.0,
            transition: Default::default(),
            zoom_delay: 0.0,
            zoom_dur: None,
            camera_phase: None,
        }
    }
    fn cam(lon: f64, zoom: f64, bearing: f32) -> Camera {
        Camera {
            center: [lon, 10.0],
            zoom,
            bearing,
            pitch: 0.0,
        }
    }
    fn stops2() -> Vec<CameraStop> {
        vec![
            stop(0.0, cam(0.0, 4.0, 0.0)),
            stop(4.0, cam(40.0, 8.0, 0.0)),
        ]
    }
    fn zoom_stops() -> Vec<CameraStop> {
        let mut s = vec![
            stop(0.0, cam(0.0, 4.0, 0.0)),
            stop(4.0, cam(40.0, 10.0, 0.0)),
        ];
        s[1].zoom_delay = 2.0;
        s[1].zoom_dur = Some(1.0);
        s
    }
    fn long_zoom_stops() -> Vec<CameraStop> {
        let mut s = zoom_stops();
        s[1].zoom_delay = 3.0;
        s[1].zoom_dur = Some(5.0);
        s
    }
    fn held() -> Vec<CameraStop> {
        let mut s = vec![
            stop(0.0, cam(0.0, 4.0, 0.0)),
            stop(3.0, cam(40.0, 8.0, 0.0)),
        ];
        s[0].hold = 1.0;
        s
    }
    fn bear_stops() -> Vec<CameraStop> {
        vec![
            stop(0.0, cam(0.0, 4.0, 350.0)),
            stop(2.0, cam(0.0, 4.0, 10.0)),
        ]
    }
    fn with(stops: Vec<CameraStop>) -> Project {
        Project {
            stops,
            ..Project::default()
        }
    }
    fn p2() -> Project {
        let mut p = with(stops2());
        p.stops[0].style = Some(MapStyle::Satellite);
        p.stops[1].style = Some(MapStyle::Dark);
        p
    }
    fn p3() -> Project {
        let mut p = with(vec![stop(0.0, CAM), stop(4.0, CAM), stop(8.0, CAM)]);
        p.stops[0].style = Some(MapStyle::Dark);
        p
    }
    fn p() -> Project {
        let mut p = with(vec![stop(0.0, CAM), stop(2.0, CAM)]);
        p.stops[0].labels = Some(false);
        p.stops[1].dim = 1.0;
        p
    }

    #[test]
    fn camera_crosses_dateline_on_short_arc() {
        let stops = vec![
            stop(0.0, cam(179.0, 8.0, 0.0)),
            stop(2.0, cam(-179.0, 8.0, 0.0)),
        ];
        let camera = camera_at(&stops, 1.0, stops[0].cam);
        assert!(camera.center[0].abs() > 179.0, "{:?}", camera.center);
    }

    #[test]
    fn no_stops_uses_fallback() {
        assert_eq!(camera_at(&[], 3.0, CAM), CAM);
    }
    #[test]
    fn clamps_outside() {
        let s = stops2();
        assert_eq!(camera_at(&s, -1.0, CAM), s[0].cam);
        assert_eq!(camera_at(&s, 99.0, CAM), s[1].cam);
    }
    #[test]
    fn unsorted_ok() {
        let mut s = stops2();
        s.reverse();
        assert_eq!(camera_at(&s, 0.0, CAM), stops2()[0].cam);
    }
    #[test]
    fn zoom_delay_then_fast_zoom() {
        let s = zoom_stops();
        assert_eq!(camera_at(&s, 1.9, CAM).zoom, 4.0);
        assert_eq!(camera_at(&s, 3.0, CAM).zoom, 10.0);
        assert!(camera_at(&s, 1.9, CAM).center != s[0].cam.center);
    }
    #[test]
    fn zoom_window_clamped_to_leg() {
        assert_eq!(camera_at(&long_zoom_stops(), 4.0, CAM).zoom, 10.0);
    }
    #[test]
    fn zoom_delay_past_leg_holds_zoom() {
        let mut s = zoom_stops();
        s[1].zoom_delay = 5.0;
        assert_eq!(camera_at(&s, 3.0, CAM).zoom, 4.0);
        assert_eq!(camera_at(&s, 4.0, CAM).zoom, 10.0);
        s[1].zoom_delay = 2.0;
        s[1].zoom_dur = Some(0.0); // snaps at the delay, not at leg start
        assert_eq!(camera_at(&s, 1.9, CAM).zoom, 4.0);
        assert_eq!(camera_at(&s, 3.0, CAM).zoom, 10.0);
    }
    #[test]
    fn hold_parks_camera() {
        assert_eq!(camera_at(&held(), 0.9, CAM), held()[0].cam);
        assert!(camera_at(&held(), 2.0, CAM).center != held()[0].cam.center);
    }
    #[test]
    fn bearing_short_way() {
        let b = camera_at(&bear_stops(), 1.0, CAM).bearing.rem_euclid(360.0);
        assert!(b < 1.0 || b > 359.0);
    }
    #[test]
    fn cinematic_slower_start() {
        assert!(ease(Ease::Cinematic, 0.2) < ease(Ease::InOut, 0.2));
        assert_eq!(ease(Ease::Cinematic, 1.0), 1.0);
        assert_eq!(ease(Ease::Out, 1.0), 1.0);
    }
    #[test]
    fn style_inherits_forward() {
        assert_eq!(map_at(&p3(), 9.0).to.0, MapStyle::Dark);
    }
    #[test]
    fn style_dissolves_between_stops() {
        let m = map_at(&p2(), 2.0);
        assert_eq!((m.from.0, m.to.0), (MapStyle::Satellite, MapStyle::Dark));
        assert!(m.mix > 0.0 && m.mix < 1.0);
    }
    #[test]
    fn labels_and_dim_carry() {
        assert!(!map_at(&p(), 5.0).to.1);
        assert!((map_at(&p(), 1.0).dim - 0.5).abs() < 0.01);
    }
    #[test]
    fn no_stops_uses_project_style() {
        assert_eq!(
            map_at(&Project::default(), 3.0).to,
            (MapStyle::Light, true)
        );
    }
    #[test]
    fn progress_ends() {
        assert_eq!(progress(0.0, 1.0, 2.0), 0.0);
        assert_eq!(progress(5.0, 1.0, 2.0), 1.0);
        assert_eq!(progress(1.0, 1.0, 1.0), 1.0);
    }
}

#[cfg(test)]
mod map_transition_tests {
    use super::*;

    #[test]
    fn the_saved_ink_transition_belongs_to_the_incoming_stop() {
        let stop = |t| {
            serde_json::json!({
                "t":t,"hold":0,"ease":"Linear",
                "cam":{"center":[0,0],"zoom":4,"bearing":0,"pitch":0},
                "style":null,"labels":null,"dim":0,"zoom_delay":0,"zoom_dur":null,
            })
        };
        let old: CameraStop = serde_json::from_value(stop(0.)).unwrap();
        let mut new = stop(4.);
        new["transition"] = serde_json::json!("InkBleed");
        let new: CameraStop = serde_json::from_value(new).unwrap();
        assert_eq!(serde_json::to_value(new).unwrap()["transition"], "InkBleed");
        assert!(
            serde_json::to_value(old)
                .unwrap()
                .get("transition")
                .is_none()
        );
    }
}
