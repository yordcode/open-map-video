//! Seeded, map-anchored rain.
use crate::geo::View;
use crate::globe_region::GlobeClip;
use crate::project::Region;
use crate::weather::{
    Cache, Field, Frame, MAX_SITES, fade, line_segment, projected_segment, streak,
};
use crate::weather_gpu::{self, WeatherMesh};
use eframe::egui::{self, Mesh, Rect, Vec2};
use glam::{DVec2, DVec4};
use serde::{Deserialize, Serialize};
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rain {
    pub seed: u32,
    pub intensity: f32,
    pub height: f32,
    pub core: f32,
    pub slant: f32,
    pub wind: f32,
    pub width: f32,
    pub speed: f32,
    pub length: f32,
    pub depth: f32,
    pub softness: f32,
    pub haze: f32,
    pub opacity: f32,
    pub color: [u8; 3],
    pub splashes: bool,
    pub outline: bool,
    pub handles: bool,
    pub fade_in: f32,
    pub fade_out: f32,
}
impl Default for Rain {
    fn default() -> Self {
        Self {
            seed: 1,
            intensity: 0.55,
            height: 200.,
            core: 0.25,
            slant: 25.,
            wind: 120.,
            width: 2.,
            speed: 0.9,
            length: 0.16,
            depth: 0.55,
            softness: 0.12,
            haze: 0.06,
            opacity: 0.9,
            color: [183, 216, 249],
            splashes: true,
            outline: false,
            handles: true,
            fade_in: 0.25,
            fade_out: 0.35,
        }
    }
}
#[derive(Clone, Copy)]
pub enum Intensity {
    Light,
    Steady,
    Heavy,
}
impl Intensity {
    pub fn apply(self, rain: &mut Rain) {
        (rain.intensity, rain.speed, rain.haze) = match self {
            Self::Light => (0.24, 0.65, 0.03),
            Self::Steady => (0.55, 0.9, 0.06),
            Self::Heavy => (1., 1.55, 0.14),
        };
    }
}
impl Rain {
    pub fn normalize(&mut self) {
        let d = Self::default();
        macro_rules! bound {
            ($field:ident,$lo:expr,$hi:expr) => {
                self.$field = if self.$field.is_finite() {
                    self.$field.clamp($lo, $hi)
                } else {
                    d.$field
                };
            };
        }
        bound!(intensity, 0., 1.);
        bound!(height, 0.1, 100_000.);
        bound!(core, 0., 1.);
        bound!(slant, 0., 75.);
        bound!(wind, 0., 360.);
        bound!(width, 0.4, 12.);
        bound!(speed, 0.05, 8.);
        bound!(length, 0.01, 0.6);
        bound!(depth, 0., 1.);
        bound!(softness, 0., 1.);
        bound!(haze, 0., 1.);
        bound!(opacity, 0., 1.);
        bound!(fade_in, 0., 30.);
        bound!(fade_out, 0., 30.);
    }
    pub fn inspector(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            for (name, preset) in [
                ("Light", Intensity::Light),
                ("Steady", Intensity::Steady),
                ("Heavy", Intensity::Heavy),
            ] {
                if ui.button(name).clicked() {
                    preset.apply(self);
                }
            }
        });
        crate::theme::labeled(ui, "Seed", |ui| {
            ui.add(egui::DragValue::new(&mut self.seed))
        });
        macro_rules! slider {
            ($field:ident,$range:expr,$label:expr) => {
                crate::theme::labeled(ui, $label, |ui| {
                    ui.add(egui::Slider::new(&mut self.$field, $range))
                });
            };
        }
        slider!(intensity, 0.0..=1.0, "Intensity");
        crate::theme::labeled(ui, "Column height (m)", |ui| {
            ui.add(egui::Slider::new(&mut self.height, 0.1..=100_000.).logarithmic(true))
        });
        slider!(slant, 0.0..=75.0, "Slant (°)");
        slider!(wind, 0.0..=360.0, "Wind bearing (°)");
        slider!(core, 0.0..=1.0, "Core strength");
        slider!(softness, 0.0..=1.0, "Soft edge");
        slider!(width, 0.4..=12.0, "Drop width");
        slider!(speed, 0.05..=8.0, "Falls per second");
        slider!(length, 0.01..=0.6, "Drop length");
        slider!(depth, 0.0..=1.0, "Depth variation");
        ui.horizontal(|ui| {
            crate::theme::colour_button_srgb(ui, &mut self.color);
            ui.label("Rain colour");
        });
        slider!(haze, 0.0..=1.0, "Ground haze");
        slider!(opacity, 0.0..=1.0, "Opacity");
        slider!(fade_in, 0.0..=30.0, "Fade in (s)");
        slider!(fade_out, 0.0..=30.0, "Fade out (s)");
        ui.checkbox(&mut self.splashes, "Ground splashes");
        ui.checkbox(&mut self.outline, "Show outline in video");
        ui.checkbox(&mut self.handles, "Show editing handles");
    }
}

struct RainView<'a, 'view> {
    view: &'view View,
    rect: Rect,
    globe: Option<&'a GlobeClip<'view>>,
    raised: Option<&'a mut WeatherMesh>,
}

impl Field {
    #[cfg(test)]
    fn mesh(
        &self,
        settings: &Rain,
        elapsed: f32,
        alpha: f32,
        view: &View,
        rect: Rect,
        globe: Option<&GlobeClip<'_>>,
    ) -> Mesh {
        self.rain_mesh(
            settings,
            elapsed,
            alpha,
            RainView {
                view,
                rect,
                globe,
                raised: None,
            },
        )
    }

    fn rain_mesh(
        &self,
        settings: &Rain,
        elapsed: f32,
        alpha: f32,
        RainView {
            view,
            rect,
            globe,
            mut raised,
        }: RainView<'_, '_>,
    ) -> Mesh {
        let mut mesh = Mesh::default();
        let rgb = settings.color;
        let color =
            |opacity: f32| crate::scene::rgba([rgb[0], rgb[1], rgb[2], 255], alpha * opacity);
        let scale = rect.height() / 1080.;
        if settings.outline {
            self.outline(&mut mesh, color(1.), view, rect, globe);
        }
        let wind = settings.wind.to_radians();
        let slant = settings.slant.to_radians().tan();
        let spherical = view.is_spherical_globe();
        for drop in self
            .sites
            .iter()
            .take((settings.intensity * MAX_SITES as f32).round() as usize)
        {
            let ratio = drop.edge_ratio;
            let edge = if settings.softness > 0. {
                (ratio / (settings.softness * 0.35)).min(1.)
            } else {
                1.
            };
            let core = 1. - settings.core * (1. - (ratio * 4.).min(1.));
            let depth = 1. - settings.depth * (1. - drop.depth) * 0.75;
            let matrix = if raised.is_some() {
                view.raised_weather_to_clip(drop.anchor)
            } else {
                view.weather_to_clip(drop.anchor)
            };
            let Some(matrix) = matrix else {
                continue;
            };
            let height = settings.height * depth;
            let drift = (height * slant).min(drop.edge_m * 0.92);
            let project = |phase: f32| {
                let remaining = 1. - phase;
                let point = DVec4::new(
                    (-remaining * drift * wind.sin()) as f64,
                    (remaining * height) as f64,
                    (remaining * drift * wind.cos()) as f64,
                    1.,
                );
                (matrix * point, point)
            };
            let pixel = |v: DVec4| {
                if v.w <= 0. || v.z < 0. || v.z > v.w {
                    return None;
                }
                Some(
                    rect.min
                        + Vec2::new(
                            (0.5 + v.x / v.w * 0.5) as f32 * rect.width(),
                            (0.5 - v.y / v.w * 0.5) as f32 * rect.height(),
                        ),
                )
            };
            let phase =
                (elapsed * settings.speed * (0.8 + 0.4 * drop.depth) + drop.phase).rem_euclid(1.);
            let splash_time = if settings.splashes { 0.12 } else { 0. };
            let width = settings.width * scale * depth;
            let tint = color(edge * core * depth);
            if phase < 1. - splash_time {
                let tip = phase / (1. - splash_time);
                let (a, local_a) = project((tip - settings.length).max(0.));
                let (b, local_b) = project(tip);
                if let Some(raised) = raised.as_deref_mut() {
                    let margin = [local_a, local_b].map(|local| {
                        let anchor = crate::weather::offset_location(
                            drop.anchor,
                            DVec2::new(local.x, local.z),
                        );
                        local.y - view.weather_morph_height(anchor)
                    });
                    raised.segment(view, rect, [a, b], margin, width, tint);
                } else if spherical {
                    view.weather_segments(a, b, |a, b| {
                        if let Some([a, b]) = projected_segment(a, b, rect) {
                            line_segment(&mut mesh, a, b, width, tint);
                        }
                    });
                } else if let (Some(a), Some(b)) = (pixel(a), pixel(b)) {
                    streak(&mut mesh, a, b, width, tint);
                }
            } else {
                let (landing, _) = project(1.);
                let ground_visible = if raised.is_some() {
                    view.project(crate::geo::to_world(drop.anchor)).is_some()
                } else {
                    view.weather_point_visible(landing)
                };
                let Some(p) = pixel(landing).filter(|_| ground_visible) else {
                    continue;
                };
                let progress = (phase - 1. + splash_time) / splash_time;
                let radius = width * (0.7 + 3. * progress);
                let tint = color(edge * core * depth * (1. - progress));
                for i in 0..8 {
                    let point = |k: usize| {
                        let (s, c) = (k as f32 * std::f32::consts::TAU / 8.).sin_cos();
                        p + Vec2::new(c * radius, s * radius * 0.4)
                    };
                    streak(&mut mesh, point(i), point(i + 1), width * 0.55, tint);
                }
            }
        }
        mesh
    }
}

pub fn paint(
    frame: &Frame<'_, '_>,
    region: &Region,
    cache: &mut Cache,
) -> Result<(), &'static str> {
    let Some(rain) = &region.rain else {
        return Ok(());
    };
    let elapsed = frame.time - frame.clock[0];
    let alpha = rain.opacity
        * fade(rain.fade_in, elapsed)
        * fade(rain.fade_out, frame.clock[1] - frame.time);
    if alpha > 0. {
        let field = cache.field(region, rain.seed)?;
        if rain.haze > 0. {
            let [r, g, b] = rain.color;
            field.paint_ground(
                frame.painter,
                crate::scene::rgba([r, g, b, 255], alpha * rain.haze),
                rain.softness,
                frame.view,
                frame.rect,
                frame.globe_clip(),
            );
        }
        let globe = rain.outline.then(|| frame.globe_clip()).flatten();
        let format = weather_gpu::format(frame)
            .filter(|_| frame.view.is_morphed_globe() || frame.depth.has_relief(frame.view));
        let mut raised = WeatherMesh::default();
        let mesh = field.rain_mesh(
            rain,
            elapsed,
            alpha,
            RainView {
                view: frame.view,
                rect: frame.rect,
                globe,
                raised: format.map(|_| &mut raised),
            },
        );
        if !mesh.indices.is_empty() {
            frame.painter.add(mesh);
        }
        if let Some(format) = format {
            weather_gpu::paint(
                frame,
                format,
                weather_gpu::Atlas::Solid,
                weather_gpu::white(),
                raised,
            )?;
        }
    }
    Ok(())
}
#[cfg(test)]
#[path = "rain_tests.rs"]
mod tests;
