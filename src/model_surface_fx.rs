//! Observable, deterministic surface bands sampled on the original model clip clock.
use glam::Vec3;
use openmapvideo_model3d::model_light::{Ripple, SurfaceFx, Sweep, linear_rgb};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Default, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Settings {
    #[serde(skip_serializing_if = "Option::is_none")]
    ripple: Option<RippleSettings>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sweep: Option<SweepSettings>,
}

impl Settings {
    pub(crate) fn is_default(&self) -> bool {
        self.ripple.is_none() && self.sweep.is_none()
    }

    pub(crate) fn normalize(&mut self) {
        if let Some(ripple) = &mut self.ripple {
            ripple.band.normalize();
            ripple.rings = ripple.rings.clamp(1, 8);
        }
        if let Some(sweep) = &mut self.sweep {
            sweep.band.normalize();
            sweep.direction = bounded(sweep.direction, 0., 0., 360.);
            sweep.repeats = sweep.repeats.clamp(1, 12);
        }
    }

    pub(crate) fn frame(
        mut self,
        bounds: [Vec3; 2],
        elapsed: f32,
        up_axis: crate::model3d::UpAxis,
    ) -> SurfaceFx {
        if self.is_default() {
            return SurfaceFx::default();
        }
        self.normalize();
        if !elapsed.is_finite() || bounds.iter().any(|point| !point.is_finite()) {
            return SurfaceFx::default();
        }
        let [min, max] = bounds;
        let origin = (min + max) * 0.5;
        let extent = (max - min).abs();
        let radius = (extent.length() * 0.5).max(1e-5);
        let ripple = self.ripple.and_then(|settings| {
            let phase = settings.band.phase(elapsed)?;
            let half_width = radius * settings.band.width * 0.5;
            let spacing = (radius * 0.31).max(half_width * 3.);
            let reach = radius + spacing * f32::from(settings.rings - 1) + 2. * half_width;
            Some(Ripple {
                origin,
                head: -half_width + reach * phase,
                spacing,
                half_width,
                rings: settings.rings,
                emission: settings.band.emission(),
            })
        });
        let sweep = self.sweep.and_then(|settings| {
            let cycles = (elapsed - settings.band.delay) / settings.band.duration;
            if !(0. ..f32::from(settings.repeats)).contains(&cycles) {
                return None;
            }
            let angle = settings.direction.to_radians();
            let (sin, cos) = angle.sin_cos();
            let axis = up_axis
                .asset_vector(glam::DVec3::new(cos as f64, 0., sin as f64))
                .as_vec3();
            let range = (extent.dot(axis.abs()) * 0.5).max(radius * 0.005);
            let half_width = range * settings.band.width;
            let head = origin.dot(axis) + (cycles.fract() * 2. - 1.) * (range + half_width * 2.);
            Some(Sweep {
                axis,
                head,
                half_width,
                emission: settings.band.emission(),
            })
        });
        SurfaceFx { ripple, sweep }
    }

    pub(crate) fn controls(&mut self, ui: &mut egui::Ui) {
        let mut ripple = self.ripple.is_some();
        if ui.checkbox(&mut ripple, "Surface ripple").changed() {
            self.ripple = ripple.then(RippleSettings::default);
        }
        if let Some(settings) = &mut self.ripple {
            ui.indent("model_surface_ripple", |ui| {
                settings.band.controls(ui);
                crate::theme::labeled(ui, "Rings", |ui| {
                    ui.add(egui::Slider::new(&mut settings.rings, 1..=8))
                });
            });
        }
        let mut sweep = self.sweep.is_some();
        if ui.checkbox(&mut sweep, "Surface light sweep").changed() {
            self.sweep = sweep.then(SweepSettings::default);
        }
        if let Some(settings) = &mut self.sweep {
            ui.indent("model_surface_sweep", |ui| {
                settings.band.controls(ui);
                crate::theme::labeled(ui, "Direction", |ui| {
                    ui.add(egui::Slider::new(&mut settings.direction, 0. ..=360.).suffix("°"))
                });
                crate::theme::labeled(ui, "Passes", |ui| {
                    ui.add(egui::Slider::new(&mut settings.repeats, 1..=12))
                });
            });
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct RippleSettings {
    band: Band,
    rings: u8,
}

impl Default for RippleSettings {
    fn default() -> Self {
        Self {
            band: Band {
                color: [68, 211, 255],
                ..Default::default()
            },
            rings: 3,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct SweepSettings {
    band: Band,
    direction: f32,
    repeats: u8,
}

impl Default for SweepSettings {
    fn default() -> Self {
        Self {
            band: Band {
                color: [255, 188, 99],
                ..Default::default()
            },
            direction: 0.,
            repeats: 1,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Band {
    delay: f32,
    duration: f32,
    width: f32,
    brightness: f32,
    color: [u8; 3],
}

impl Default for Band {
    fn default() -> Self {
        Self {
            delay: 0.,
            duration: 2.4,
            width: 0.1,
            brightness: 0.85,
            color: [255; 3],
        }
    }
}

impl Band {
    fn normalize(&mut self) {
        let defaults = Self::default();
        self.delay = bounded(self.delay, defaults.delay, 0., 60.);
        self.duration = bounded(self.duration, defaults.duration, 0.2, 30.);
        self.width = bounded(self.width, defaults.width, 0.02, 0.45);
        self.brightness = bounded(self.brightness, defaults.brightness, 0., 4.);
    }

    fn phase(self, elapsed: f32) -> Option<f32> {
        let phase = (elapsed - self.delay) / self.duration;
        (0. ..1.).contains(&phase).then_some(phase)
    }

    fn emission(self) -> Vec3 {
        linear_rgb(self.color) * self.brightness
    }

    fn controls(&mut self, ui: &mut egui::Ui) {
        crate::theme::labeled(ui, "Delay", |ui| {
            ui.add(egui::Slider::new(&mut self.delay, 0. ..=60.).suffix(" s"))
        });
        crate::theme::labeled(ui, "Duration", |ui| {
            ui.add(egui::Slider::new(&mut self.duration, 0.2..=30.).suffix(" s"))
        });
        let mut percent = self.width * 100.;
        if crate::theme::labeled(ui, "Width", |ui| {
            ui.add(egui::Slider::new(&mut percent, 2. ..=45.).suffix("%"))
        })
        .changed()
        {
            self.width = percent / 100.;
        }
        crate::theme::labeled(ui, "Brightness", |ui| {
            ui.add(egui::Slider::new(&mut self.brightness, 0. ..=4.))
        });
        ui.horizontal(|ui| {
            ui.label("Colour");
            crate::theme::colour_button_srgb(ui, &mut self.color);
        });
    }
}

fn bounded(value: f32, fallback: f32, low: f32, high: f32) -> f32 {
    if value.is_finite() {
        value.clamp(low, high)
    } else {
        fallback
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::{Layer, Project};

    #[test]
    fn model_surface_effects_keep_delays_and_the_original_clock_after_split() {
        let mut model = crate::model3d::fixture();
        model.start = 2.;
        model.end = 8.;
        let bounds = model.asset.load().unwrap().bounds;
        let mut project = Project {
            layers: vec![Layer::Model(model)],
            duration: 8.,
            ..Default::default()
        };
        let settings = Settings {
            ripple: Some(RippleSettings {
                band: Band {
                    delay: 0.5,
                    duration: 1.5,
                    ..Default::default()
                },
                ..Default::default()
            }),
            sweep: Some(SweepSettings {
                band: Band {
                    delay: 1.,
                    duration: 1.,
                    ..Default::default()
                },
                direction: 90.,
                repeats: 2,
            }),
        };
        project.meta_mut(0).model_motion.surface_effects = settings;
        use crate::model3d::UpAxis;
        let frame = |time| settings.frame(bounds, time, UpAxis::Y);
        assert_eq!(frame(0.4), SurfaceFx::default());
        assert!(frame(0.9).ripple.is_some());
        assert!(frame(0.9).sweep.is_none());
        let sampled = frame(1.5);
        assert!(sampled.ripple.is_some());
        assert!((sampled.sweep.unwrap().axis - Vec3::Z).length() < 0.00001);
        let z_up = settings.frame(bounds, 1.5, UpAxis::Z);
        assert!((z_up.sweep.unwrap().axis + Vec3::Y).length() < 0.00001);
        assert!(frame(2.5).ripple.is_none());
        assert!(frame(2.5).sweep.is_some());
        assert_eq!(frame(3.), SurfaceFx::default());
        assert!(crate::timeline::split_layer(&mut project, 0, 2.75));
        let second = project.meta(1);
        assert_eq!(second.animation_span, Some([2., 8.]));
        assert_eq!(
            second.model_motion.surface_effects.frame(
                bounds,
                3.5 - second.animation_span.unwrap()[0],
                UpAxis::Y
            ),
            sampled
        );
        let legacy: crate::model_motion::Motion = serde_json::from_str("{}").unwrap();
        assert!(legacy.surface_effects.is_default());
    }
}
