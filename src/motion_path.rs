//! Portable geographic path snapshots, independent of their source route.
use crate::{
    model_motion::Track,
    project::{Ease, Layer},
};
use serde::{Deserialize, Serialize};
const MAX_POINTS: usize = 4096;
fn unit_speed() -> f32 {
    1.
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Path {
    pub points: Vec<[f64; 2]>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub curve: Vec<[f64; 2]>,
    pub start: f32,
    pub end: f32,
    pub ease: Ease,
    pub reverse: bool,
    pub auto_rotate: bool,
    pub progress: Track,
    #[serde(default = "unit_speed")]
    pub speed: f32,
    #[serde(default)]
    pub repeat: bool,
    #[serde(default)]
    pub wait: f32,
}
fn segment(a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    let a = crate::geo::to_world(a);
    let b = crate::geo::to_world(b);
    [(b[0] - a[0] + 0.5).rem_euclid(1.) - 0.5, b[1] - a[1]]
}
impl Path {
    pub fn new(points: Vec<[f64; 2]>, start: f32, end: f32) -> Result<Self, String> {
        let path = Self {
            points,
            curve: Vec::new(),
            start,
            end,
            ease: Ease::Linear,
            reverse: false,
            auto_rotate: false,
            progress: Track::default(),
            speed: 1.,
            repeat: false,
            wait: 0.,
        };
        if path.valid() {
            Ok(path)
        } else {
            Err("Path needs 2–4096 finite map points, nonzero length and a valid time span".into())
        }
    }
    pub fn geometry(&self) -> Result<std::borrow::Cow<'_, [[f64; 2]]>, String> {
        let coordinate = |p: [f64; 2]| {
            p.iter().all(|v| v.is_finite()) && p[0].abs() <= 1e9 && p[1].abs() <= 85.0511
        };
        if !(2..=MAX_POINTS).contains(&self.points.len())
            || !self.points.iter().copied().all(coordinate)
            || (!self.curve.is_empty() && self.curve.len() != self.points.len())
        {
            return Err("Invalid path points or curve handles".into());
        }
        for (p, h) in self.points.iter().zip(&self.curve) {
            if !h.iter().all(|v| v.is_finite())
                || h[0].abs() > 180.
                || !coordinate([p[0] + h[0], p[1] + h[1]])
                || !coordinate([p[0] - h[0], p[1] - h[1]])
            {
                return Err("Invalid path tangent".into());
            }
        }
        if self.curve.iter().all(|h| *h == [0., 0.]) {
            return Ok(std::borrow::Cow::Borrowed(&self.points));
        }
        if (self.points.len() - 1).saturating_mul(16).saturating_add(1) > MAX_POINTS {
            return Err("Curved path expands beyond 4096 points".into());
        }
        let mut anchors = self.points.clone();
        for i in 1..anchors.len() {
            anchors[i][0] = anchors[i - 1][0]
                + (anchors[i][0] - anchors[i - 1][0] + 180.).rem_euclid(360.)
                - 180.;
        }
        let geometry = crate::geo::smooth(&anchors, &self.curve);
        if !geometry.iter().copied().all(coordinate) {
            return Err("Invalid sampled curve".into());
        }
        Ok(std::borrow::Cow::Owned(geometry))
    }
    pub fn valid(&self) -> bool {
        (2..=MAX_POINTS).contains(&self.points.len())
            && self.start.is_finite()
            && self.end.is_finite()
            && self.end > self.start
            && self.speed.is_finite()
            && (0.01..=100.).contains(&self.speed)
            && self.wait.is_finite()
            && (0.0..=600.).contains(&self.wait)
            && self.points.iter().all(|p| {
                p.iter().all(|v| v.is_finite()) && p[0].abs() <= 1e9 && p[1].abs() <= 85.0511
            })
            && self.progress.valid()
            && self
                .progress
                .keys
                .iter()
                .all(|k| (0.0..=1.0).contains(&k.value))
            && self.geometry().is_ok_and(|points| {
                points
                    .windows(2)
                    .map(|w| {
                        let d = segment(w[0], w[1]);
                        d[0].hypot(d[1])
                    })
                    .sum::<f64>()
                    > 1e-15
            })
    }
    pub fn shift(&mut self, delta: f32) {
        self.start += delta;
        self.end += delta;
        for key in &mut self.progress.keys {
            key.time += delta;
        }
    }
    fn default_progress(&self, time: f32) -> f64 {
        let duration = (self.end as f64 - self.start as f64) / self.speed as f64;
        let elapsed = (time as f64 - self.start as f64).max(0.);
        let elapsed = if self.repeat {
            elapsed.rem_euclid(duration + self.wait as f64)
        } else {
            elapsed
        };
        let t = (elapsed / duration).clamp(0., 1.);
        if self.ease == Ease::Linear {
            t
        } else {
            crate::anim::ease(self.ease, t as f32) as f64
        }
    }
    pub fn sample(&self, time: f32) -> Result<([f64; 2], f32), String> {
        if !self.valid() || !time.is_finite() {
            return Err("Invalid saved path".into());
        }
        let progress = self.default_progress(time);
        let progress = self.progress.sample(time, progress, false).clamp(0., 1.);
        let progress = if self.reverse {
            1. - progress
        } else {
            progress
        };
        let geometry = self.geometry()?;
        let total = geometry
            .windows(2)
            .map(|w| {
                let d = segment(w[0], w[1]);
                d[0].hypot(d[1])
            })
            .sum::<f64>();
        let keys = &self.progress.keys;
        let keyed_reverse = if keys.len() >= 2 {
            let right = keys
                .partition_point(|k| k.time <= time)
                .clamp(1, keys.len() - 1);
            keys[right].value < keys[right - 1].value
        } else {
            false
        };
        let reverse_heading = self.reverse ^ keyed_reverse;
        let mut left = progress * total;
        let mut result = None;
        for w in geometry.windows(2) {
            let delta = segment(w[0], w[1]);
            let len = delta[0].hypot(delta[1]);
            if len <= 1e-15 {
                continue;
            }
            let f = (left / len).clamp(0., 1.);
            let a = crate::geo::to_world(w[0]);
            let mut point = crate::geo::to_lonlat([a[0] + delta[0] * f, a[1] + delta[1] * f]);
            point[0] = (point[0] + 180.).rem_euclid(360.) - 180.;
            // Positive Y rotation turns a model facing -Z toward west.
            let yaw = (-delta[0].atan2(-delta[1]).to_degrees()
                + if reverse_heading { 180. } else { 0. })
            .rem_euclid(360.) as f32;
            result = Some((point, yaw));
            if left <= len {
                break;
            }
            left -= len;
        }
        result.ok_or_else(|| "Path has no nonzero segments".into())
    }
    pub fn controls(&mut self, ui: &mut egui::Ui, time: f32, seek: &mut Option<f32>) {
        crate::theme::section(ui, "Motion path");
        ui.label(format!("{} path points", self.points.len()));
        crate::theme::pair(
            ui,
            ("Start", egui::DragValue::new(&mut self.start).speed(0.1).suffix(" s")),
            ("End", egui::DragValue::new(&mut self.end).speed(0.1).suffix(" s")),
        );
        if crate::inspector::advanced(ui) {
            crate::theme::labeled(ui, "Easing", |ui| {
                egui::ComboBox::from_id_salt("path-ease")
                    .selected_text(format!("{:?}", self.ease))
                    .show_ui(ui, |ui| {
                        for ease in [Ease::Linear, Ease::InOut, Ease::Out, Ease::Cinematic] {
                            ui.selectable_value(&mut self.ease, ease, format!("{ease:?}"));
                        }
                    })
                    .response
            });
        }
        crate::theme::labeled(ui, "Speed", |ui| {
            ui.add(
                egui::DragValue::new(&mut self.speed)
                    .range(0.01..=100.)
                    .speed(0.05)
                    .suffix("×"),
            )
        });
        ui.checkbox(&mut self.repeat, "Repeat path");
        ui.add_enabled_ui(self.repeat, |ui| {
            crate::theme::labeled(ui, "Wait at end (s)", |ui| {
                ui.add(
                    egui::DragValue::new(&mut self.wait)
                        .range(0.0..=600.0)
                        .speed(0.1),
                )
            });
        });
        ui.checkbox(&mut self.reverse, "Reverse path");
        ui.checkbox(&mut self.auto_rotate, "Rotate with path");
        if crate::inspector::advanced(ui) {
            let mut progress = self.default_progress(time);
            let initial_progress = progress;
            let had_keys = !self.progress.keys.is_empty();
            crate::model_motion::property(
                ui,
                "Path progress",
                &mut progress,
                &mut self.progress,
                time,
                (0.0..=1.0, 0.01, false),
                seek,
            );
            if !had_keys && self.progress.keys.is_empty() && progress != initial_progress {
                self.progress.insert(time, progress, Ease::Linear);
            }
        }
        if !self.valid() {
            ui.colored_label(
                egui::Color32::LIGHT_RED,
                "Invalid path geometry, keys or time span.",
            );
        }
    }
}
pub fn from_route(layer: &Layer, start: f32, end: f32) -> Result<Path, String> {
    let Layer::Route {
        points,
        curve,
        flight,
        scale,
        rotation,
        screen: None,
        ..
    } = layer
    else {
        return Err("Choose a map route".into());
    };
    if *scale != 1. || *rotation != 0. {
        return Err("Reset route scale to 1 and rotation to 0 before copying its path".into());
    }
    if !curve.is_empty() && curve.len() != points.len() {
        return Err("Route curve handles do not match its points".into());
    }
    // Guard before allocating the curve/flight expansion.
    let curve_factor = if curve.iter().any(|p| *p != [0., 0.]) {
        16
    } else {
        1
    };
    let flight_factor = if *flight { 64 } else { 1 };
    if points.len() < 2
        || points
            .len()
            .saturating_sub(1)
            .saturating_mul(curve_factor)
            .saturating_mul(flight_factor)
            .saturating_add(1)
            > MAX_POINTS
    {
        return Err("Route expands beyond the 4096-point path limit".into());
    }
    let mut path = Path::new(points.clone(), start, end)?;
    path.curve = curve.clone();
    if !path.valid() {
        return Err("Invalid copied route curve".into());
    }
    if *flight {
        Path::new(crate::geo::densify(&path.geometry()?), start, end)
    } else {
        Ok(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn progress_key_controls_can_add_and_remove_without_view_edits() {
        fn key(shape: &egui::Shape) -> Option<egui::Pos2> {
            match shape {
                egui::Shape::Text(t) if t.galley.job.text == crate::theme::icon::DIAMOND => {
                    Some(t.pos + egui::vec2(6., 5.))
                }
                egui::Shape::Vec(shapes) => shapes.iter().find_map(key),
                _ => None,
            }
        }
        let ctx = egui::Context::default();
    crate::inspector::enable_advanced_for_test(&ctx);
        let mut path = Path::new(vec![[0., 0.], [1., 0.]], 0., 2.).unwrap();
        let original = path.clone();
        let render = |path: &mut Path, events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(500., 500.),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| path.controls(ui, 1., &mut None),
            );
            output.textures_delta.clear();
            output.shapes.iter().find_map(|s| key(&s.shape)).unwrap()
        };
        let point = render(&mut path, vec![]);
        assert_eq!(path, original);
        let click = |point, pressed| egui::Event::PointerButton {
            pos: point,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        render(
            &mut path,
            vec![egui::Event::PointerMoved(point), click(point, true)],
        );
        render(&mut path, vec![click(point, false)]);
        assert_eq!(path.progress.keys.len(), 1);
        assert_eq!(path.progress.keys[0].value, 0.5);
        let point = render(&mut path, vec![]);
        render(
            &mut path,
            vec![egui::Event::PointerMoved(point), click(point, true)],
        );
        render(&mut path, vec![click(point, false)]);
        assert!(path.progress.keys.is_empty());
        assert_eq!(path, original);
    }
    #[test]
    fn length_dateline_holds_reverse_and_progress_keys() {
        let mut path = Path::new(
            vec![[179., 0.], [179., 0.], [-179., 0.], [-178., 0.]],
            2.,
            8.,
        )
        .unwrap();
        assert!((path.sample(4.).unwrap().0[0] + 180.).abs() < 1e-10);
        assert!((path.sample(0.).unwrap().0[0] - 179.).abs() < 1e-10);
        assert!((path.sample(99.).unwrap().0[0] + 178.).abs() < 1e-10);
        assert_eq!(path.sample(4.).unwrap().1, 270.);
        path.reverse = true;
        assert_eq!(path.sample(4.).unwrap().1, 90.);
        assert!((path.sample(0.).unwrap().0[0] + 178.).abs() < 1e-10);
        path.reverse = false;
        path.progress.insert(3., 0.5, Ease::Linear);
        path.progress.insert(7., 1., Ease::Linear);
        assert!((path.sample(4.).unwrap().0[0] + 179.125).abs() < 1e-10);
        let pose = path.sample(4.).unwrap();
        path.shift(-2.);
        assert_eq!(pose, path.sample(2.).unwrap());
        let saved: Path = serde_json::from_str(&serde_json::to_string(&path).unwrap()).unwrap();
        assert_eq!(pose, saved.sample(2.).unwrap());
    }
    #[test]
    fn saved_curves_sample_cubic_geometry_and_validate_expansion() {
        let mut path = Path::new(vec![[0., 0.], [0.001, 0.]], 0., 2.).unwrap();
        path.curve = vec![[0., 0.001], [0., -0.001]];
        let sample = path.sample(1.).unwrap().0;
        assert!((sample[0] - 0.0005).abs() < 1e-9);
        assert!((sample[1] - 0.00075).abs() < 1e-9);
        assert_eq!(path.geometry().unwrap().len(), 17);
        let saved: Path = serde_json::from_str(&serde_json::to_string(&path).unwrap()).unwrap();
        assert_eq!(path, saved);
        assert_eq!(sample, saved.sample(1.).unwrap().0);
        let mut dateline = path.clone();
        dateline.points = vec![[179.9995, 0.], [-179.9995, 0.]];
        assert!(dateline.sample(1.).unwrap().0[0].abs() > 179.99);
        path.curve.pop();
        assert!(!path.valid());
        path.curve = vec![[0., 0.]; 2];
        assert!(path.valid());
        path.curve[0][0] = f64::NAN;
        assert!(!path.valid());
        let mut over =
            Path::new((0..258).map(|i| [i as f64 * 0.0001, 0.]).collect(), 0., 2.).unwrap();
        over.curve = vec![[0., 0.0001]; 258];
        assert!(!over.valid());
        assert!(over.geometry().is_err());
    }
    #[test]
    fn speed_repeat_wait_and_keys_sample_absolute_time() {
        let mut path = Path::new(vec![[0., 0.], [1., 0.]], 2., 6.).unwrap();
        path.speed = 2.;
        path.repeat = true;
        path.wait = 1.;
        let lon = |p: &Path, t| p.sample(t).unwrap().0[0];
        assert!((lon(&path, 1.)).abs() < 1e-10);
        assert!((lon(&path, 3.) - 0.5).abs() < 1e-10);
        assert!((lon(&path, 4.) - 1.).abs() < 1e-10);
        assert!((lon(&path, 4.5) - 1.).abs() < 1e-10);
        assert!(lon(&path, 5.).abs() < 1e-10);
        assert!((lon(&path, 6.) - 0.5).abs() < 1e-10);
        let old = path.sample(6.).unwrap();
        path.shift(-2.);
        assert_eq!(old, path.sample(4.).unwrap());
        path.progress.insert(0., 0.75, Ease::Linear);
        assert!((lon(&path, 99.) - 0.75).abs() < 1e-10);
        let loaded: Path = serde_json::from_str(&serde_json::to_string(&path).unwrap()).unwrap();
        assert_eq!(loaded, path);
        let mut legacy =
            serde_json::to_value(Path::new(vec![[0., 0.], [1., 0.]], 0., 2.).unwrap()).unwrap();
        for name in ["speed", "repeat", "wait"] {
            legacy.as_object_mut().unwrap().remove(name);
        }
        let legacy: Path = serde_json::from_value(legacy).unwrap();
        assert_eq!(legacy.speed, 1.);
        assert!(!legacy.repeat);
        assert_eq!(legacy.wait, 0.);
        path.speed = 0.;
        assert!(path.sample(1.).is_err());
        path.speed = 1.;
        path.wait = f32::NAN;
        assert!(path.sample(1.).is_err());
    }
    #[test]
    fn decreasing_progress_keys_reverse_travel_heading() {
        let mut path = Path::new(vec![[0., 0.], [1., 0.]], 0., 2.).unwrap();
        path.progress.insert(0., 1., Ease::Linear);
        path.progress.insert(2., 0., Ease::Linear);
        assert_eq!(path.sample(1.).unwrap().1, 90.);
        path.reverse = true;
        assert_eq!(path.sample(1.).unwrap().1, 270.);
    }
    #[test]
    fn capture_is_independent_bounded_and_validated() {
        let mut route = Layer::new_route(vec![[0., 0.], [0.001, 0.001]], false);
        let path = from_route(&route, 0., 4.).unwrap();
        let old = path.sample(1.).unwrap();
        let Layer::Route { points, .. } = &mut route else {
            panic!()
        };
        points[0] = [80., 20.];
        assert_eq!(old, path.sample(1.).unwrap());
        assert!(Path::new(vec![[0., 0.]; 4097], 0., 1.).is_err());
        assert!(Path::new(vec![[0., 0.]; 2], 0., 1.).is_err());
        assert!(Path::new(vec![[0., 0.], [1., 90.]], 0., 1.).is_err());
        let route = Layer::new_route(vec![[0., 0.]; 100], true);
        assert!(from_route(&route, 0., 1.).is_err());
        let mut curved = Layer::new_route(vec![[0., 0.], [0.001, 0.001]], false);
        let Layer::Route { curve, .. } = &mut curved else {
            panic!()
        };
        *curve = vec![[0.001, 0.], [0., 0.001]];
        assert_eq!(
            from_route(&curved, 0., 2.)
                .unwrap()
                .geometry()
                .unwrap()
                .len(),
            17
        );
        let flight = Layer::new_route(vec![[179., 1.], [-179., 2.]], true);
        assert_eq!(from_route(&flight, 0., 2.).unwrap().points.len(), 65);
        let mut invalid = path;
        invalid.progress.keys.push(crate::model_motion::Key {
            time: 0.,
            value: 2.,
            ease: Ease::Linear,
        });
        assert!(invalid.sample(1.).is_err());
    }
}
