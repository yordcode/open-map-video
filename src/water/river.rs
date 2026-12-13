//! Downstream animation uses distance along the estimated channel and distance across it.
use super::{Mask, ocean::Surface};
use crate::{project::Region, weather};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct River {
    pub seed: u32,
    pub bearing: f32,
    pub reverse: bool,
    pub follow_branches: bool,
    pub bundled_width: f32,
    pub speed: f32,
    pub spacing: f32,
    pub ripples: f32,
    pub streaks: f32,
    pub turbulence: f32,
    pub meander: f32,
    pub reflection: f32,
    pub glitter: f32,
    pub show_water: bool,
    pub show_ripples: bool,
    pub show_streaks: bool,
    pub show_reflection: bool,
    pub show_glitter: bool,
    pub water: [u8; 3],
    pub crest: [u8; 3],
    pub sun: [u8; 3],
    pub softness: f32,
    pub opacity: f32,
    pub fade_in: f32,
    pub fade_out: f32,
    pub outline: bool,
    pub handles: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mask: Option<Arc<Mask>>,
}
impl Default for River {
    fn default() -> Self {
        Self {
            seed: 1,
            bearing: 90.,
            reverse: false,
            follow_branches: false,
            bundled_width: 120.,
            speed: 12.,
            spacing: 65.,
            ripples: 0.44,
            streaks: 0.66,
            turbulence: 0.32,
            meander: 0.25,
            reflection: 0.38,
            glitter: 0.52,
            show_water: true,
            show_ripples: true,
            show_streaks: true,
            show_reflection: true,
            show_glitter: true,
            water: [35, 105, 127],
            crest: [172, 222, 219],
            sun: [255, 224, 157],
            softness: 0.,
            opacity: 0.83,
            fade_in: 0.3,
            fade_out: 0.4,
            outline: false,
            handles: true,
            mask: None,
        }
    }
}
impl River {
    pub fn for_area(seed: u32, radius: f64) -> Self {
        let spacing = (radius * 0.11).clamp(0.5, 500_000.) as f32;
        Self {
            seed,
            spacing,
            speed: (spacing * 0.35).min(50_000.),
            ..Default::default()
        }
    }
    pub fn normalize(&mut self) {
        let defaults = Self::default();
        macro_rules! bound {
            ($k:ident,$lo:expr,$hi:expr) => {
                self.$k = if self.$k.is_finite() {
                    self.$k.clamp($lo, $hi)
                } else {
                    defaults.$k
                };
            };
        }
        bound!(speed, 0., 50_000.);
        bound!(spacing, 0.5, 500_000.);
        bound!(bearing, 0., 360.);
        bound!(bundled_width, 20., 2000.);
        bound!(ripples, 0., 1.);
        bound!(streaks, 0., 1.);
        bound!(turbulence, 0., 1.);
        bound!(meander, 0., 1.);
        bound!(reflection, 0., 1.);
        bound!(glitter, 0., 1.);
        bound!(softness, 0., 1.);
        bound!(opacity, 0., 1.);
        bound!(fade_in, 0., 30.);
        bound!(fade_out, 0., 30.);
    }
    pub(super) fn connected_outlet(&self) -> Option<f32> {
        self.follow_branches.then_some(self.bearing)
    }
    pub fn inspector(&mut self, ui: &mut egui::Ui) {
        crate::theme::labeled(ui, "Seed", |ui| {
            ui.add(egui::DragValue::new(&mut self.seed))
        });
        ui.checkbox(&mut self.follow_branches, "Follow connected channels")
            .on_hover_text(
                "Estimates flow from connected parts of the water mask toward the outlet.",
            );
        crate::theme::labeled(ui, "Outlet bearing (°)", |ui| {
            ui.add(egui::Slider::new(&mut self.bearing, 0.0..=360.))
        })
        .on_hover_text("Selects the downstream direction through the water mask.");
        ui.checkbox(&mut self.reverse, "Reverse downstream");
        crate::theme::labeled(ui, "Bundled channel width (m)", |ui| {
            ui.add(egui::Slider::new(&mut self.bundled_width, 20.0..=2000.0).logarithmic(true))
        })
        .on_hover_text("Approximate width around bundled river centrelines. Rescan to apply.");
        crate::theme::labeled(ui, "Flow speed (m/s)", |ui| {
            ui.add(egui::Slider::new(&mut self.speed, 0.0..=50_000.).logarithmic(true))
        });
        crate::theme::labeled(ui, "Ripple spacing (m)", |ui| {
            ui.add(egui::Slider::new(&mut self.spacing, 0.5..=500_000.).logarithmic(true))
        });
        for (label, enabled, amount) in [
            ("Ripples", &mut self.show_ripples, &mut self.ripples),
            ("Streaks", &mut self.show_streaks, &mut self.streaks),
            (
                "Sun reflection",
                &mut self.show_reflection,
                &mut self.reflection,
            ),
            ("Sun glitter", &mut self.show_glitter, &mut self.glitter),
        ] {
            crate::theme::toggled(ui, enabled, label, |ui| {
                ui.add(egui::Slider::new(amount, 0.0..=1.0))
            });
        }
        ui.checkbox(&mut self.show_water, "Show water tint");
        crate::theme::labeled(ui, "Turbulence", |ui| {
            ui.add(egui::Slider::new(&mut self.turbulence, 0.0..=1.0))
        });
        crate::theme::labeled(ui, "Meander", |ui| {
            ui.add(egui::Slider::new(&mut self.meander, 0.0..=1.0))
        });
        for (label, rgb) in [
            ("Water colour", &mut self.water),
            ("Ripple colour", &mut self.crest),
            ("Sun colour", &mut self.sun),
        ] {
            crate::theme::labeled(ui, label, |ui| crate::theme::colour_button_srgb(ui, rgb));
        }
        crate::theme::labeled(ui, "Opacity", |ui| {
            ui.add(egui::Slider::new(&mut self.opacity, 0.0..=1.0))
        });
        crate::theme::labeled(ui, "Fade in (s)", |ui| {
            ui.add(egui::Slider::new(&mut self.fade_in, 0.0..=30.0))
        });
        crate::theme::labeled(ui, "Fade out (s)", |ui| {
            ui.add(egui::Slider::new(&mut self.fade_out, 0.0..=30.0))
        });
        crate::theme::labeled(ui, "Soft edge", |ui| {
            ui.add(egui::Slider::new(&mut self.softness, 0.0..=1.0))
        });
        ui.checkbox(&mut self.outline, "Show outline in video");
        ui.checkbox(&mut self.handles, "Show editing handles");
    }
    pub fn uniforms(
        &self,
        frame: &weather::Frame<'_, '_>,
        surface: &Surface,
        t: f32,
        opacity: f32,
    ) -> [[f32; 4]; 9] {
        let mut u = [[0.; 4]; 9];
        let (east, north) = frame.sun.azimuth.to_radians().sin_cos();
        let on = |enabled: bool, v: f32| if enabled { v } else { 0. };
        u[0] = [
            surface.physical[0],
            surface.physical[1],
            self.spacing,
            t * self.speed / self.spacing,
        ];
        u[1] = [
            on(self.show_ripples, self.ripples),
            self.meander,
            self.turbulence,
            on(self.show_streaks, self.streaks),
        ];
        u[2] = [
            east,
            -north,
            frame.sun.elevation.to_radians().sin(),
            if self.reverse { -1. } else { 1. },
        ];
        let rgb = self.crest.map(|v| v as f32 / 255.);
        u[3] = [rgb[0], rgb[1], rgb[2], opacity];
        u[4] = std::array::from_fn(|i| {
            weather::unit(self.seed, i, 283) as f32 * std::f32::consts::TAU
        });
        let f = surface.flow.as_ref().unwrap();
        u[5] = [1., f.scale[0], f.scale[1], on(self.show_water, 1.)];
        let water = self.water.map(|v| v as f32 / 255.);
        u[6] = [
            water[0],
            water[1],
            water[2],
            on(self.show_reflection, self.reflection),
        ];
        let sun = self.sun.map(|v| v as f32 / 255.);
        u[7] = [sun[0], sun[1], sun[2], on(self.show_glitter, self.glitter)];
        u[8][0] = self.bearing.to_radians();
        u[8][1] = self.softness;
        u[8][2] = if self.follow_branches { 1. } else { 0. };
        u
    }
}
pub fn paint(
    frame: &weather::Frame<'_, '_>,
    r: &Region,
    cache: &mut weather::Cache,
) -> Result<(), &'static str> {
    let Some(s) = &r.river else { return Ok(()) };
    let t = frame.time - frame.clock[0];
    let opacity = s.opacity
        * weather::fade(s.fade_in, t)
        * weather::fade(s.fade_out, frame.clock[1] - frame.time);
    if opacity <= 0. {
        return Ok(());
    }
    let surface = cache.water.surface(r, s.mask.as_deref(), true)?;
    if let Some(format) = frame.format {
        let u = s.uniforms(frame, &surface, t, opacity);
        super::gpu::draw(frame, format, surface, u);
    }
    if s.outline {
        let mut mesh = egui::Mesh::default();
        cache.field(r, 1)?.outline(
            &mut mesh,
            crate::scene::rgba(r.border, opacity),
            frame.view,
            frame.rect,
            frame.globe_clip(),
        );
        frame.painter.add(mesh);
    }
    Ok(())
}
