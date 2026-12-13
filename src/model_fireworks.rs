//! Deterministic rooftop fireworks on the same timeline and depth target as the model.
use crate::{
    geo::View,
    model3d::Layer,
    weather::{clip_interval, unit},
};
use glam::{DMat4, DVec2, DVec3, DVec4, Vec4Swizzles};
use openmapvideo_model3d::model_effect::{MAX_VERTICES, Vertex};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Settings {
    pub(crate) delay: f32,
    pub(crate) duration: f32,
    pub(crate) volleys: u8,
    pub(crate) shells: u8,
    pub(crate) height: f32,
    pub(crate) color: [u8; 3],
    pub(crate) seed: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            delay: 0.,
            duration: 4.,
            volleys: 2,
            shells: 3,
            height: 50.,
            color: [255, 174, 79],
            seed: 1,
        }
    }
}

impl Settings {
    pub(crate) fn normalize(&mut self) {
        let finite = |value: f32, fallback: f32, low: f32, high: f32| {
            if value.is_finite() {
                value.clamp(low, high)
            } else {
                fallback
            }
        };
        self.delay = finite(self.delay, 0., 0., 60.);
        self.duration = finite(self.duration, 4., 0.5, 30.);
        self.height = finite(self.height, 50., 1., 10_000.);
        self.volleys = self.volleys.clamp(1, 12);
        self.shells = self.shells.clamp(1, 8);
    }
}

pub(crate) fn controls(ui: &mut egui::Ui, setting: &mut Option<Settings>) {
    let mut enabled = setting.is_some();
    if ui.checkbox(&mut enabled, "Rooftop fireworks").changed() {
        *setting = enabled.then(Settings::default);
    }
    if let Some(setting) = setting {
        ui.indent("model_fireworks", |ui| {
            crate::theme::labeled(ui, "Delay", |ui| {
                ui.add(egui::Slider::new(&mut setting.delay, 0.0..=60.).suffix(" s"))
            });
            crate::theme::labeled(ui, "Duration", |ui| {
                ui.add(egui::Slider::new(&mut setting.duration, 0.5..=30.).suffix(" s"))
            });
            crate::theme::labeled(ui, "Volleys", |ui| {
                ui.add(egui::Slider::new(&mut setting.volleys, 1..=12))
            });
            crate::theme::labeled(ui, "Shells per volley", |ui| {
                ui.add(egui::Slider::new(&mut setting.shells, 1..=8))
            });
            crate::theme::labeled(ui, "Height", |ui| {
                ui.add(
                    egui::Slider::new(&mut setting.height, 1.0..=10_000.)
                        .logarithmic(true)
                        .suffix(" m"),
                )
            });
            ui.horizontal(|ui| {
                ui.label("Colour");
                crate::theme::colour_button_srgb(ui, &mut setting.color);
            });
            if ui.button("Change pattern").clicked() {
                setting.seed = setting.seed.wrapping_add(1);
            }
        });
    }
}

pub(crate) fn append(
    mesh: &mut Vec<Vertex>,
    view: &View,
    layer: &Layer,
    bounds: [glam::Vec3; 2],
    mut settings: Settings,
    origin: f32,
    time: f32,
) {
    settings.normalize();
    let age = f64::from(time) - f64::from(origin) - f64::from(settings.delay);
    let duration = f64::from(settings.duration);
    if !(0.0..duration).contains(&age) {
        return;
    }
    let Some(camera) = view.model_to_clip(layer.anchor) else {
        return;
    };
    let top = layer.up_axis.roof(bounds);
    let roof = layer.placement().transform_point3(top);
    let slot = duration / f64::from(settings.volleys);
    let volley = (age / slot).floor() as usize;
    let volley_age = age - (volley as f64 * slot);
    let color = openmapvideo_model3d::model_light::linear_rgb(settings.color).to_array();
    let mut draw = Draw {
        mesh,
        camera,
        viewport: DVec2::from_array(view.viewport_size().map(f64::from)),
        color,
    };
    for index in 0..usize::from(settings.shells) {
        let key = volley * 8 + index;
        let offset = index as f64 / f64::from(settings.shells) * 0.16 * slot;
        let elapsed = volley_age - offset;
        if elapsed <= 0. {
            continue;
        }
        let flight = (slot * 0.33).min(0.7);
        let height = f64::from(settings.height) * (0.78 + 0.22 * unit(settings.seed, key, 0));
        let angle = std::f64::consts::TAU * unit(settings.seed, key, 1);
        let drift = DVec3::new(angle.cos(), 0., angle.sin())
            * height
            * (0.08 + 0.17 * unit(settings.seed, key, 2));
        let center = roof + drift + DVec3::Y * height;
        if elapsed < flight {
            let head = elapsed / flight;
            let lift = |t: f64| roof + drift * t + DVec3::Y * height * (t * (2. - t));
            draw.segment(lift((head - 0.24).max(0.)), lift(head), 3., 0.95, 0.86);
            continue;
        }
        let lifetime = (slot - offset - flight).min(1.25);
        let phase = (elapsed - flight) / lifetime;
        if !(0.0..1.0).contains(&phase) {
            continue;
        }
        for spark in 0..36 {
            let id = key * 36 + spark;
            let z = 2. * unit(settings.seed, id, 3) - 1.;
            let azimuth = std::f64::consts::TAU * unit(settings.seed, id, 4);
            let radial = (1. - z * z).sqrt();
            let direction = DVec3::new(azimuth.cos() * radial, z, azimuth.sin() * radial);
            let speed = height * (0.22 + 0.31 * unit(settings.seed, id, 5));
            let position = |t: f64| {
                center + direction * speed * t * (1.8 - 0.8 * t) - DVec3::Y * height * 0.24 * t * t
            };
            let flicker = 0.65 + 0.35 * (phase * 17. + id as f64).sin().abs();
            let opacity = ((1. - phase).powf(1.45) * flicker) as f32;
            let tail = position((phase - 0.13).max(0.));
            let tip = position(phase);
            draw.segment(tail, tip, 4.8, opacity * 0.24, 0.);
            draw.segment(tail, tip, 1.85, opacity, 0.58);
        }
    }
}

struct Draw<'a> {
    mesh: &'a mut Vec<Vertex>,
    camera: DMat4,
    viewport: DVec2,
    color: [f32; 3],
}

impl Draw<'_> {
    fn segment(&mut self, a: DVec3, b: DVec3, width: f64, alpha: f32, white: f32) {
        if self.mesh.len() + 6 > MAX_VERTICES
            || !self.viewport.is_finite()
            || self.viewport.min_element() <= 0.
        {
            return;
        }
        let (a, b) = (self.camera * a.extend(1.), self.camera * b.extend(1.));
        let Some([start, end]) = clip_interval(a, b) else {
            return;
        };
        let [a, b] = [start, end].map(|t| a.lerp(b, t));
        if a.w <= 1e-6 || b.w <= 1e-6 {
            return;
        }
        let direction = (b.xy() / b.w - a.xy() / a.w) * self.viewport;
        let Some(side) = direction.perp().try_normalize() else {
            return;
        };
        let width = width * (self.viewport.y / 720.).clamp(0.55, 3.);
        let side = side * width / self.viewport;
        let offset = |p: DVec4, side: DVec2| p + DVec4::new(side.x * p.w, side.y * p.w, 0., 0.);
        let [r, g, b_color] = self.color.map(|channel| channel + (1. - channel) * white);
        let vertex = |p, sign, fade| Vertex {
            clip: offset(p, side * sign).as_vec4().to_array(),
            rgba: [r, g, b_color, alpha * fade],
            side: sign as f32,
        };
        let [a0, a1, b0, b1] = [
            vertex(a, -1., 0.),
            vertex(a, 1., 0.),
            vertex(b, -1., 1.),
            vertex(b, 1., 1.),
        ];
        self.mesh.extend([a0, a1, b1, a0, b1, b0]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::{Camera, Layer as ProjectLayer, Project};

    #[test]
    fn rooftop_fireworks_keep_their_seeded_clock_after_a_model_cut() {
        let mut layer = crate::model3d::fixture();
        layer.anchor = [98.99, 18.79];
        layer.start = 2.;
        layer.end = 8.;
        let model = layer.asset.load().unwrap();
        let view = View::new(
            &Camera {
                center: layer.anchor,
                zoom: 16.,
                pitch: 35.,
                bearing: 0.,
            },
            [640., 480.],
            false,
        );
        let mut project = Project {
            layers: vec![ProjectLayer::Model(layer.clone())],
            duration: 8.,
            ..Default::default()
        };
        let settings = Settings {
            delay: 0.6,
            ..Default::default()
        };
        project.meta_mut(0).model_motion.fireworks = Some(settings);
        let geometry = |setting, origin, time| {
            let mut output = Vec::new();
            append(
                &mut output,
                &view,
                &layer,
                model.bounds,
                setting,
                origin,
                time,
            );
            output
        };
        assert!(geometry(settings, 2., 2.59).is_empty());
        assert!(geometry(settings, 2., 6.61).is_empty());
        let before = geometry(settings, 2., 3.5);
        assert!(!before.is_empty());
        assert_ne!(
            before,
            geometry(
                Settings {
                    seed: 87,
                    ..settings
                },
                2.,
                3.5
            )
        );
        assert!(crate::timeline::split_layer(&mut project, 0, 3.0));
        let second = project.meta(1);
        assert_eq!(second.animation_span, Some([2., 8.]));
        assert_eq!(
            before,
            geometry(
                second.model_motion.fireworks.unwrap(),
                second.animation_span.unwrap()[0],
                3.5
            )
        );
        let legacy: crate::model_motion::Motion = serde_json::from_str("{}").unwrap();
        assert!(legacy.fireworks.is_none());
    }
}
