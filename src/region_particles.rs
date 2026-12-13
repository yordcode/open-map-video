//! Saved appearance and replay timing for region particle effects.
use crate::{
    anim::{ease, ease_label},
    project::Ease,
    region::rnd,
};
use egui::{DragValue, Slider, Ui};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Appearance {
    delay: f32,
    seconds: f32,
    ease: Ease,
    seed: u32,
    colour: Option<[u8; 4]>,
    pub(crate) offset: f32,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            delay: 0.,
            seconds: 0.4,
            ease: Ease::InOut,
            seed: 0,
            colour: None,
            offset: 0.,
        }
    }
}

impl Appearance {
    pub(crate) fn from_delay(delay: f32) -> Self {
        Self {
            delay,
            ..Self::default()
        }
    }

    pub(crate) fn entrance(&self) -> f32 {
        (self.delay + self.seconds - self.offset).max(0.)
    }

    pub(crate) fn normalize(&mut self) {
        self.delay = if self.delay.is_finite() {
            self.delay.clamp(0., 60.)
        } else {
            0.
        };
        self.seconds = if self.seconds.is_finite() {
            self.seconds.clamp(0., 60.)
        } else {
            Self::default().seconds
        };
        if !self.offset.is_finite() || self.offset < 0. {
            self.offset = 0.;
        }
    }

    pub(crate) fn sample(&self, elapsed: f32) -> Option<(f32, f32)> {
        let age = elapsed + self.offset - self.delay;
        if age < 0. {
            return None;
        }
        let alpha = if self.seconds > 0. {
            ease(self.ease, age / self.seconds)
        } else {
            1.
        };
        Some((age, alpha))
    }

    pub(crate) fn colour(&self, fallback: [u8; 4]) -> [u8; 4] {
        self.colour.unwrap_or(fallback)
    }

    pub(crate) fn noise(&self, index: u32, channel: u32) -> f32 {
        rnd(index.wrapping_add(self.seed.rotate_left(13)), channel)
    }

    pub(crate) fn inspector(&mut self, ui: &mut Ui, fallback: [u8; 4], reset: &str) {
        crate::theme::labeled(ui, "Particle delay (s)", |ui| {
            ui.add(Slider::new(&mut self.delay, 0. ..=60.))
        });
        crate::theme::labeled(ui, "Particle fade-in (s)", |ui| {
            ui.add(Slider::new(&mut self.seconds, 0. ..=60.))
        });
        if crate::inspector::advanced(ui) {
            crate::theme::labeled(ui, "Particle easing", |ui| {
                egui::ComboBox::from_id_salt("Particle easing")
                    .selected_text(ease_label(self.ease))
                    .show_ui(ui, |ui| {
                        for value in [Ease::Linear, Ease::InOut, Ease::Out, Ease::Cinematic] {
                            ui.selectable_value(&mut self.ease, value, ease_label(value));
                        }
                    })
                    .response
            });
        }
        ui.horizontal_wrapped(|ui| {
            ui.label("Particle colour");
            let mut colour = self.colour(fallback);
            if crate::theme::colour_button_srgba_unmultiplied(ui, &mut colour).changed() {
                self.colour = Some(colour);
            }
            if self.colour.is_some() && ui.button(reset).clicked() {
                self.colour = None;
            }
        });
        crate::theme::labeled(ui, "Seed", |ui| ui.add(DragValue::new(&mut self.seed)));
    }
}
