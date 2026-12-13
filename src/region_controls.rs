//! Saved settings for region effects. Defaults preserve the original renderer.
use crate::project::Ease;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RegionControls {
    pub outside_opacity: f32,
    pub aura_reach: f32,
    pub aura_brightness: f32,
    pub aura_breathe: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) aura: Option<Box<crate::region_aura::Settings>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) neon_outline: Option<crate::region_neon::Settings>,
    pub fire_height: f32,
    pub fire_density: f32,
    pub fire_flicker: f32,
    pub fire_wind: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub burning_edge: Option<Box<crate::region_burning::Settings>>,
    pub spark_count: u32,
    pub spark_speed: f32,
    pub spark_reach: f32,
    pub spark_spread: f32,
    pub spark_trail: f32,
    pub spark_size: f32,
    pub spark_brightness: f32,
    pub spark_area: bool,
    pub spark_rise: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) sparks: Option<crate::region_particles::Appearance>,
    pub palette: FirePalette,
    pub delay: f32,
    pub ease: Ease,
    pub height: f32,
    pub block_height: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outline_block: Option<Box<crate::region_block::OutlineBlock>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image_block: Option<Box<crate::region_block::ImageBlock>>,
    pub ripple_count: u32,
    pub ripple_reach: f32,
    pub ripple_speed: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) ripple: Option<crate::region_ripple::Settings>,
    pub hatch_angle: f32,
    pub hatch_width: f32,
    pub hatch_gap: f32,
    pub hatch_speed: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) moving_hatch: Option<crate::region_hatch::Settings>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) centre_fill: Option<crate::region_fill::Settings>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) extrusion: Option<crate::region_extrude::Settings>,
    pub mote_count: u32,
    pub mote_speed: f32,
    pub mote_size: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) rising_motes: Option<crate::region_motes::Settings>,
    pub sweep_angle: f32,
    pub sweep_seconds: f32,
    pub sweep_width: f32,
    pub sweep_brightness: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) light_sweep: Option<crate::region_sweep::Settings>,
    pub glow_seconds: f32,
    pub glow_length: f32,
    pub glow_width: f32,
    pub glow_opacity: f32,
}
impl Default for RegionControls {
    fn default() -> Self {
        Self {
            outside_opacity: 0.8,
            aura_reach: 0.02,
            aura_brightness: 1.0,
            aura_breathe: 0.0,
            aura: None,
            neon_outline: None,
            fire_height: 1.0,
            fire_density: 1.0,
            fire_flicker: 1.0,
            fire_wind: 0.0,
            burning_edge: None,
            spark_count: 56,
            spark_speed: 1.0,
            spark_reach: 1.0,
            spark_spread: 1.2,
            spark_trail: 5.0,
            spark_size: 1.6,
            spark_brightness: 1.0,
            spark_area: false,
            spark_rise: false,
            sparks: None,
            palette: FirePalette::default(),
            delay: 0.0,
            ease: Ease::InOut,
            height: 30.0,
            block_height: 36.0,
            outline_block: None,
            image_block: None,
            ripple_count: 3,
            ripple_reach: 0.15,
            ripple_speed: 1.0,
            ripple: None,
            hatch_angle: 45.0,
            hatch_width: 1.5,
            hatch_gap: 10.0,
            hatch_speed: 20.0,
            moving_hatch: None,
            centre_fill: None,
            extrusion: None,
            mote_count: 48,
            mote_speed: 1.0,
            mote_size: 1.0,
            rising_motes: None,
            sweep_angle: 45.0,
            sweep_seconds: 2.5,
            sweep_width: 30.0,
            sweep_brightness: 0.45,
            light_sweep: None,
            glow_seconds: 3.0,
            glow_length: 0.12,
            glow_width: 2.0,
            glow_opacity: 1.0,
        }
    }
}
impl RegionControls {
    pub fn normalize(&mut self) {
        let defaults = Self::default();
        let fix = |v: &mut f32, lo: f32, hi: f32, default: f32| {
            *v = if v.is_finite() {
                v.clamp(lo, hi)
            } else {
                default
            }
        };
        fix(
            &mut self.outside_opacity,
            0.0,
            1.0,
            defaults.outside_opacity,
        );
        fix(&mut self.aura_reach, 0.0, 0.5, defaults.aura_reach);
        fix(
            &mut self.aura_brightness,
            0.0,
            4.0,
            defaults.aura_brightness,
        );
        fix(&mut self.aura_breathe, 0.0, 10.0, defaults.aura_breathe);
        if let Some(aura) = &mut self.aura {
            aura.normalize();
        }
        if let Some(neon) = &mut self.neon_outline {
            neon.normalize();
        }
        fix(&mut self.fire_height, 0.0, 8.0, defaults.fire_height);
        fix(&mut self.fire_density, 0.1, 4.0, defaults.fire_density);
        fix(&mut self.fire_flicker, 0.0, 5.0, defaults.fire_flicker);
        fix(&mut self.fire_wind, -100.0, 100.0, defaults.fire_wind);
        if let Some(fire) = &mut self.burning_edge {
            fire.normalize();
        }
        self.spark_count = self.spark_count.clamp(0, 500);
        fix(&mut self.spark_speed, 0.0, 10.0, defaults.spark_speed);
        fix(&mut self.spark_reach, 0.0, 10.0, defaults.spark_reach);
        fix(
            &mut self.spark_spread,
            0.0,
            std::f32::consts::TAU,
            defaults.spark_spread,
        );
        fix(&mut self.spark_trail, 0.0, 50.0, defaults.spark_trail);
        fix(&mut self.spark_size, 0.1, 15.0, defaults.spark_size);
        fix(
            &mut self.spark_brightness,
            0.0,
            4.0,
            defaults.spark_brightness,
        );
        if let Some(sparks) = &mut self.sparks {
            sparks.normalize();
        }
        fix(&mut self.delay, 0.0, 60.0, defaults.delay);
        fix(&mut self.height, 0.0, 500.0, defaults.height);
        fix(&mut self.block_height, 0.0, 500.0, defaults.block_height);
        if let Some(block) = &mut self.outline_block {
            block.normalize();
        }
        if let Some(block) = &mut self.image_block {
            block.normalize();
        }
        if let Some(ripple) = &mut self.ripple {
            ripple.normalize();
        }
        self.ripple_count = self.ripple_count.clamp(1, 24);
        fix(&mut self.ripple_reach, 0.0, 2.0, defaults.ripple_reach);
        fix(&mut self.ripple_speed, 0.05, 10.0, defaults.ripple_speed);
        fix(&mut self.hatch_angle, -180.0, 180.0, defaults.hatch_angle);
        fix(&mut self.hatch_width, 0.25, 30.0, defaults.hatch_width);
        fix(&mut self.hatch_gap, 2.0, 100.0, defaults.hatch_gap);
        fix(&mut self.hatch_speed, -200.0, 200.0, defaults.hatch_speed);
        if let Some(extrusion) = &mut self.extrusion {
            extrusion.normalize();
        }
        if let Some(fill) = &mut self.centre_fill {
            fill.normalize();
        }
        if let Some(hatch) = &mut self.moving_hatch {
            hatch.normalize();
        }
        self.mote_count = self.mote_count.min(500);
        fix(&mut self.mote_speed, 0.0, 10.0, defaults.mote_speed);
        fix(&mut self.mote_size, 0.1, 10.0, defaults.mote_size);
        if let Some(motes) = &mut self.rising_motes {
            motes.normalize();
        }
        if let Some(sweep) = &mut self.light_sweep {
            sweep.normalize();
        }
        fix(&mut self.sweep_angle, -180.0, 180.0, defaults.sweep_angle);
        fix(&mut self.sweep_seconds, 0.1, 60.0, defaults.sweep_seconds);
        fix(&mut self.sweep_width, 1.0, 300.0, defaults.sweep_width);
        fix(
            &mut self.sweep_brightness,
            0.0,
            1.0,
            defaults.sweep_brightness,
        );
        fix(&mut self.glow_seconds, 0.1, 60.0, defaults.glow_seconds);
        fix(&mut self.glow_length, 0.01, 1.0, defaults.glow_length);
        fix(&mut self.glow_width, 0.1, 10.0, defaults.glow_width);
        fix(&mut self.glow_opacity, 0.0, 1.0, defaults.glow_opacity);
    }

    pub(crate) fn enable_block(&mut self, effect: crate::project::RegionFx) {
        match effect {
            crate::project::RegionFx::Block => {
                self.outline_block.get_or_insert_with(Default::default);
            }
            crate::project::RegionFx::ImageBlock => {
                self.image_block.get_or_insert_with(Default::default);
            }
            _ => {}
        }
    }

    pub(crate) fn active_burning_edge(
        &self,
        effect: crate::project::RegionFx,
    ) -> Option<&crate::region_burning::Settings> {
        self.burning_edge
            .as_deref()
            .filter(|_| effect == crate::project::RegionFx::BurningEdge)
    }

    pub(crate) fn active_ripple(
        &self,
        effect: crate::project::RegionFx,
    ) -> Option<&crate::region_ripple::Settings> {
        self.ripple
            .as_ref()
            .filter(|_| effect == crate::project::RegionFx::RippleOut)
    }

    pub(crate) fn active_hatch(
        &self,
        effect: crate::project::RegionFx,
    ) -> Option<&crate::region_hatch::Settings> {
        self.moving_hatch
            .as_ref()
            .filter(|_| effect == crate::project::RegionFx::MovingHatch)
    }

    pub(crate) fn active_sparks(
        &self,
        effect: crate::project::RegionFx,
    ) -> Option<&crate::region_particles::Appearance> {
        self.sparks
            .as_ref()
            .filter(|_| effect == crate::project::RegionFx::Sparks)
    }

    pub(crate) fn active_motes(
        &self,
        effect: crate::project::RegionFx,
    ) -> Option<&crate::region_motes::Settings> {
        self.rising_motes
            .as_ref()
            .filter(|_| effect == crate::project::RegionFx::RisingMotes)
    }

    pub(crate) fn active_sweep(
        &self,
        effect: crate::project::RegionFx,
    ) -> Option<&crate::region_sweep::Settings> {
        self.light_sweep
            .as_ref()
            .filter(|_| effect == crate::project::RegionFx::LightSweep)
    }

    pub(crate) fn active_neon(
        &self,
        effect: crate::project::RegionFx,
    ) -> Option<&crate::region_neon::Settings> {
        self.neon_outline
            .as_ref()
            .filter(|_| effect == crate::project::RegionFx::NeonOutline)
    }

    pub(crate) fn active_aura(
        &self,
        effect: crate::project::RegionFx,
    ) -> Option<&crate::region_aura::Settings> {
        self.aura
            .as_deref()
            .filter(|_| effect == crate::project::RegionFx::Aura)
    }

    pub(crate) fn block_rise_mut(
        &mut self,
        effect: crate::project::RegionFx,
    ) -> Option<&mut crate::region_block::Rise> {
        match effect {
            crate::project::RegionFx::Block => self.outline_block.as_mut().map(|b| &mut b.motion),
            crate::project::RegionFx::ImageBlock => {
                self.image_block.as_mut().map(|b| &mut b.motion)
            }
            _ => None,
        }
    }
}

fn ripple_geometry_ui(ui: &mut egui::Ui, c: &mut RegionControls) {
    use egui::Slider;
    crate::theme::labeled(ui, "Ring count", |ui| {
        ui.add(Slider::new(&mut c.ripple_count, 1..=24))
    });
    crate::theme::labeled(ui, "Reach per ring", |ui| {
        ui.add(Slider::new(&mut c.ripple_reach, 0.0..=2.0))
    });
    crate::theme::labeled(ui, "Speed", |ui| {
        ui.add(Slider::new(&mut c.ripple_speed, 0.05..=10.0))
    });
}

fn sweep_geometry_ui(ui: &mut egui::Ui, c: &mut RegionControls) {
    use egui::Slider;
    crate::theme::labeled(ui, "Direction (°)", |ui| {
        ui.add(Slider::new(&mut c.sweep_angle, -180.0..=180.0))
    });
    crate::theme::labeled(ui, "Seconds per sweep", |ui| {
        ui.add(Slider::new(&mut c.sweep_seconds, 0.1..=60.0))
    });
    crate::theme::labeled(ui, "Band width", |ui| {
        ui.add(Slider::new(&mut c.sweep_width, 1.0..=300.0))
    });
    crate::theme::labeled(ui, "Brightness", |ui| {
        ui.add(Slider::new(&mut c.sweep_brightness, 0.0..=1.0))
    });
}

fn spark_geometry_ui(ui: &mut egui::Ui, c: &mut RegionControls) {
    use egui::Slider;
    crate::theme::labeled(ui, "Particle count", |ui| {
        ui.add(Slider::new(&mut c.spark_count, 0..=500))
    });
    crate::theme::labeled(ui, "Speed", |ui| {
        ui.add(Slider::new(&mut c.spark_speed, 0.0..=10.0))
    });
    crate::theme::labeled(ui, "Reach", |ui| {
        ui.add(Slider::new(&mut c.spark_reach, 0.0..=10.0))
    });
    crate::theme::labeled(ui, "Spread", |ui| {
        ui.add(Slider::new(
            &mut c.spark_spread,
            0.0..=std::f32::consts::TAU,
        ))
    });
    crate::theme::labeled(ui, "Trail length", |ui| {
        ui.add(Slider::new(&mut c.spark_trail, 0.0..=50.0))
    });
    crate::theme::labeled(ui, "Size", |ui| {
        ui.add(Slider::new(&mut c.spark_size, 0.1..=15.0))
    });
    crate::theme::labeled(ui, "Brightness", |ui| {
        ui.add(Slider::new(&mut c.spark_brightness, 0.0..=4.0))
    });
    ui.checkbox(&mut c.spark_area, "Emit inside area");
    ui.checkbox(&mut c.spark_rise, "Rise upward");
    palette_ui(ui, &mut c.palette);
}

fn mote_geometry_ui(ui: &mut egui::Ui, c: &mut RegionControls) {
    use egui::Slider;
    crate::theme::labeled(ui, "Particle count", |ui| {
        ui.add(Slider::new(&mut c.mote_count, 0..=500))
    });
    crate::theme::labeled(ui, "Speed", |ui| {
        ui.add(Slider::new(&mut c.mote_speed, 0.0..=10.0))
    });
    crate::theme::labeled(ui, "Size", |ui| {
        ui.add(Slider::new(&mut c.mote_size, 0.1..=10.0))
    });
}

pub fn inspector(
    ui: &mut egui::Ui,
    effect: crate::project::RegionFx,
    c: &mut RegionControls,
    border: [u8; 4],
) {
    use crate::project::RegionFx;
    use egui::Slider;
    if effect == RegionFx::Sparks {
        if c.sparks.is_some() {
            spark_geometry_ui(ui, c);
            if let Some(sparks) = &mut c.sparks {
                let fallback = crate::region_sparks::palette_colour(c.palette, border);
                sparks.inspector(ui, fallback, "Use palette colour");
            }
            c.normalize();
            return;
        }
        if ui.button("Enable spark timing and styling").clicked() {
            c.sparks = Some(crate::region_particles::Appearance::from_delay(c.delay));
            ui.ctx().request_repaint();
            return;
        }
    }
    if effect == RegionFx::RisingMotes {
        if c.rising_motes.is_some() {
            mote_geometry_ui(ui, c);
            if let Some(motes) = &mut c.rising_motes {
                motes.inspector(ui, border);
            }
            c.normalize();
            return;
        }
        if ui.button("Enable particle timing and styling").clicked() {
            c.rising_motes = Some(crate::region_motes::Settings::from_delay(c.delay));
            ui.ctx().request_repaint();
            return;
        }
    }
    if effect == RegionFx::MovingHatch {
        if let Some(hatch) = &mut c.moving_hatch {
            crate::theme::labeled(ui, "Angle (°)", |ui| {
                ui.add(Slider::new(&mut c.hatch_angle, -180.0..=180.0))
            });
            crate::theme::labeled(ui, "Gap", |ui| {
                ui.add(Slider::new(&mut c.hatch_gap, 2.0..=100.0))
            });
            crate::theme::labeled(ui, "Speed / direction", |ui| {
                ui.add(Slider::new(&mut c.hatch_speed, -200.0..=200.0))
            });
            hatch.inspector(ui, border, &mut c.hatch_width);
            c.normalize();
            return;
        }
        if ui.button("Enable hatch timing and styling").clicked() {
            c.moving_hatch = Some(crate::region_hatch::Settings::from_delay(c.delay));
            ui.ctx().request_repaint();
            return;
        }
    }
    if effect == RegionFx::RippleOut {
        if c.ripple.is_some() {
            ripple_geometry_ui(ui, c);
            if let Some(ripple) = &mut c.ripple {
                ripple.inspector(ui, border);
            }
            c.normalize();
            return;
        }
        if ui.button("Enable ripple shape and styling").clicked() {
            c.ripple = Some(crate::region_ripple::Settings::from_delay(c.delay));
            ui.ctx().request_repaint();
            return;
        }
    }
    if effect == RegionFx::LightSweep {
        if c.light_sweep.is_some() {
            sweep_geometry_ui(ui, c);
            if let Some(sweep) = &mut c.light_sweep {
                sweep.inspector(ui);
            }
            c.normalize();
            return;
        }
        if ui.button("Enable sweep timing and colour").clicked() {
            c.light_sweep = Some(crate::region_sweep::Settings::from_delay(c.delay));
            ui.ctx().request_repaint();
            return;
        }
    }
    if effect == RegionFx::NeonOutline {
        if let Some(neon) = &mut c.neon_outline {
            neon.inspector(ui);
            return;
        }
        if ui.button("Enable neon draw and trail").clicked() {
            c.neon_outline = Some(Default::default());
            ui.ctx().request_repaint();
            return;
        }
    }
    if effect == RegionFx::Aura {
        if let Some(aura) = &mut c.aura {
            aura.inspector(ui);
            return;
        }
        if ui.button("Enable advanced Aura").clicked() {
            c.aura = Some(Default::default());
            ui.ctx().request_repaint();
            return;
        }
    }
    if effect == RegionFx::BurningEdge {
        if let Some(fire) = &mut c.burning_edge {
            fire.inspector(ui);
            return;
        }
        if ui.button("Enable advanced Burning Edge").clicked() {
            c.burning_edge = Some(Default::default());
            ui.ctx().request_repaint();
            return;
        }
    }
    if let Some(block) = c
        .outline_block
        .as_mut()
        .filter(|_| effect == RegionFx::Block)
    {
        block.inspector(ui);
        block.normalize();
        return;
    }
    if let Some(block) = c
        .image_block
        .as_mut()
        .filter(|_| effect == RegionFx::ImageBlock)
    {
        block.inspector(ui);
        block.normalize();
        return;
    }
    if matches!(effect, RegionFx::Block | RegionFx::ImageBlock)
        && ui.button("Enable advanced block controls").clicked()
    {
        c.enable_block(effect);
        ui.ctx().request_repaint();
        return;
    }
    crate::theme::labeled(ui, "Effect delay (s)", |ui| {
        ui.add(Slider::new(&mut c.delay, 0.0..=60.0))
    });
    crate::inspector::area_easing(ui, &mut c.ease);
    match effect {
        RegionFx::Extrude => {
            crate::theme::labeled(ui, "Height", |ui| {
                ui.add(Slider::new(&mut c.height, 0.0..=500.0))
            });
        }
        RegionFx::Block | RegionFx::ImageBlock => {
            crate::theme::labeled(ui, "Height", |ui| {
                ui.add(Slider::new(&mut c.block_height, 0.0..=500.0))
            });
        }
        RegionFx::RippleOut => ripple_geometry_ui(ui, c),
        RegionFx::MovingHatch => {
            crate::theme::labeled(ui, "Angle (°)", |ui| {
                ui.add(Slider::new(&mut c.hatch_angle, -180.0..=180.0))
            });
            crate::theme::labeled(ui, "Line width", |ui| {
                ui.add(Slider::new(&mut c.hatch_width, 0.25..=30.0))
            });
            crate::theme::labeled(ui, "Spacing", |ui| {
                ui.add(Slider::new(&mut c.hatch_gap, 2.0..=100.0))
            });
            crate::theme::labeled(ui, "Speed / direction", |ui| {
                ui.add(Slider::new(&mut c.hatch_speed, -200.0..=200.0))
            });
        }
        RegionFx::RisingMotes => mote_geometry_ui(ui, c),
        RegionFx::LightSweep => sweep_geometry_ui(ui, c),
        RegionFx::Aura => {
            crate::theme::labeled(ui, "Halo reach", |ui| {
                ui.add(Slider::new(&mut c.aura_reach, 0.0..=0.5))
            });
            crate::theme::labeled(ui, "Brightness", |ui| {
                ui.add(Slider::new(&mut c.aura_brightness, 0.0..=4.0))
            });
            crate::theme::labeled(ui, "Breaths per second", |ui| {
                ui.add(Slider::new(&mut c.aura_breathe, 0.0..=10.0))
            });
        }
        RegionFx::BurningEdge => {
            crate::theme::labeled(ui, "Flame height", |ui| {
                ui.add(Slider::new(&mut c.fire_height, 0.0..=8.0))
            });
            crate::theme::labeled(ui, "Density", |ui| {
                ui.add(Slider::new(&mut c.fire_density, 0.1..=4.0))
            });
            crate::theme::labeled(ui, "Flicker speed", |ui| {
                ui.add(Slider::new(&mut c.fire_flicker, 0.0..=5.0))
            });
            crate::theme::labeled(ui, "Wind", |ui| {
                ui.add(Slider::new(&mut c.fire_wind, -100.0..=100.0))
            });
            palette_ui(ui, &mut c.palette);
        }
        RegionFx::Sparks => spark_geometry_ui(ui, c),
        _ => {}
    }
    c.normalize();
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum FirePalette {
    #[default]
    Original,
    Orange,
    Blue,
    Purple,
    Green,
}
impl FirePalette {
    pub fn colors(self) -> ([u8; 4], [u8; 4]) {
        match self {
            Self::Original | Self::Orange => ([255, 110, 20, 255], [255, 215, 90, 255]),
            Self::Blue => ([30, 100, 255, 255], [130, 230, 255, 255]),
            Self::Purple => ([160, 40, 255, 255], [255, 170, 255, 255]),
            Self::Green => ([40, 210, 70, 255], [200, 255, 130, 255]),
        }
    }
}
fn palette_ui(ui: &mut egui::Ui, value: &mut FirePalette) {
    egui::ComboBox::from_id_salt("region_particle_palette")
        .selected_text(format!("{value:?}"))
        .show_ui(ui, |ui| {
            for v in [
                FirePalette::Original,
                FirePalette::Orange,
                FirePalette::Blue,
                FirePalette::Purple,
                FirePalette::Green,
            ] {
                ui.selectable_value(value, v, format!("{v:?}"));
            }
        });
}
