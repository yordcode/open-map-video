//! Saved local-geographic sun settings shared by model layers.
use super::{Layer, Shading};
use serde::{Deserialize, Serialize};
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sun {
    pub enabled: bool,
    pub shading: Shading,
    pub azimuth: f32,
    pub elevation: f32,
    pub strength: f32,
    pub ambient: f32,
    pub shadow_stretch: f32,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Preset {
    Daylight,
    Morning,
    Midday,
    Evening,
    Soft,
}
impl Preset {
    const ALL: [Self; 5] = [
        Self::Daylight,
        Self::Morning,
        Self::Midday,
        Self::Evening,
        Self::Soft,
    ];
    fn label(self) -> &'static str {
        match self {
            Self::Daylight => "Daylight",
            Self::Morning => "Morning",
            Self::Midday => "Midday",
            Self::Evening => "Evening",
            Self::Soft => "Soft light",
        }
    }
    fn values(self) -> [f32; 4] {
        match self {
            Self::Daylight => [135., 45., 0.75, 0.25],
            Self::Morning => [90., 20., 1., 0.2],
            Self::Midday => [180., 75., 0.9, 0.3],
            Self::Evening => [270., 15., 1., 0.15],
            Self::Soft => [135., 60., 0.25, 0.75],
        }
    }
}

impl Default for Sun {
    fn default() -> Self {
        Self {
            enabled: false,
            shading: Shading::Diffuse,
            azimuth: 135.,
            elevation: 45.,
            strength: 0.75,
            ambient: 0.25,
            shadow_stretch: 1.,
        }
    }
}
impl Sun {
    pub(crate) fn preset(self) -> Option<Preset> {
        self.enabled
            .then(|| {
                Preset::ALL.into_iter().find(|preset| {
                    preset.values() == [self.azimuth, self.elevation, self.strength, self.ambient]
                })
            })
            .flatten()
    }
    pub(crate) fn apply_preset(&mut self, preset: Preset) {
        [self.azimuth, self.elevation, self.strength, self.ambient] = preset.values();
        self.enabled = true;
    }
    pub fn light(self, layer: &Layer) -> anyhow::Result<openmapvideo_model3d::model_light::Light> {
        anyhow::ensure!(
            self.azimuth.is_finite()
                && (0.0..=360.0).contains(&self.azimuth)
                && self.elevation.is_finite()
                && (0.0..=90.0).contains(&self.elevation)
                && [self.strength, self.ambient, layer.brightness]
                    .iter()
                    .all(|v| v.is_finite() && (0.0..=4.0).contains(v))
                && layer.rotation.iter().all(|v| v.is_finite())
                && self.shadow_stretch.is_finite()
                && (0.0..=8.0).contains(&self.shadow_stretch),
            "Invalid 3D lighting settings"
        );
        let az = (self.azimuth as f64).to_radians();
        let el = (self.elevation as f64).to_radians();
        let direction = glam::DVec3::new(az.sin() * el.cos(), el.sin(), -az.cos() * el.cos());
        let [x, y, z] = layer.rotation.map(|v| (v as f64).to_radians());
        let rotation = glam::DMat3::from_rotation_y(y)
            * glam::DMat3::from_rotation_x(x)
            * glam::DMat3::from_rotation_z(z);
        Ok(openmapvideo_model3d::model_light::Light {
            direction: layer
                .up_axis
                .asset_vector(rotation.transpose() * direction)
                .as_vec3(),
            strength: if self.enabled { self.strength } else { 0. },
            ambient: if self.enabled { self.ambient } else { 1. },
            brightness: layer.brightness,
            pbr: self.enabled && self.shading == Shading::MetallicRoughness,
            surface: Default::default(),
            metric: layer
                .up_axis
                .asset_vector(glam::DVec3::from_array(layer.physical_placement.axis_scale))
                .abs()
                .as_vec3(),
        })
    }
    pub fn inspector(
        &mut self,
        ui: &mut egui::Ui,
    ) -> egui::collapsing_header::CollapsingResponse<()> {
        ui.collapsing("3D lighting", |ui| {
            let mut selected = self.preset();
            ui.horizontal(|ui| {
                ui.label("Sun preset");
                egui::ComboBox::from_id_salt("sun-preset")
                    .selected_text(selected.map_or("Custom", Preset::label))
                    .show_ui(ui, |ui| {
                        for preset in Preset::ALL {
                            if ui
                                .selectable_value(&mut selected, Some(preset), preset.label())
                                .clicked()
                            {
                                self.apply_preset(preset);
                            }
                        }
                    })
                    .response
                    .on_hover_text(
                        "Sun preset: editable artistic lighting, independent of location and date",
                    );
            });
            ui.checkbox(&mut self.enabled, "Illuminate models");
            ui.add_enabled_ui(self.enabled, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Shading");
                    ui.selectable_value(&mut self.shading, Shading::Diffuse, "Diffuse");
                    ui.selectable_value(
                        &mut self.shading,
                        Shading::MetallicRoughness,
                        "Metallic/roughness",
                    );
                });
            });
            crate::theme::labeled(ui, "Sun azimuth", |ui| {
                ui.add(
                    egui::Slider::new(&mut self.azimuth, 0.0..=360.0)
                        .clamping(egui::SliderClamping::Edits)
                        .suffix("°"),
                )
            });
            crate::theme::labeled(ui, "Sun elevation", |ui| {
                ui.add(
                    egui::Slider::new(&mut self.elevation, 0.0..=90.0)
                        .clamping(egui::SliderClamping::Edits)
                        .suffix("°"),
                )
            });
            crate::theme::labeled(ui, "Sun strength", |ui| {
                ui.add_enabled(
                    self.enabled,
                    egui::Slider::new(&mut self.strength, 0.0..=4.0)
                        .clamping(egui::SliderClamping::Edits),
                )
            });
            crate::theme::labeled(ui, "Ambient fill", |ui| {
                ui.add_enabled(
                    self.enabled,
                    egui::Slider::new(&mut self.ambient, 0.0..=4.0)
                        .clamping(egui::SliderClamping::Edits),
                )
            });
            crate::theme::labeled(ui, "Shadow stretch", |ui| {
                ui.add(
                    egui::Slider::new(&mut self.shadow_stretch, 0.0..=8.0)
                        .clamping(egui::SliderClamping::Edits)
                        .suffix("×"),
                )
            });
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn up_axis_changes_the_asset_space_sun_without_changing_world_light() {
        let sun = Sun {
            enabled: true,
            elevation: 40.,
            azimuth: 120.,
            ..Default::default()
        };
        let mut model = crate::model3d::fixture();
        model.rotation = [20., 35., -15.];
        let world_light = model
            .placement()
            .transform_vector3(sun.light(&model).unwrap().direction.as_dvec3())
            .normalize();
        model.up_axis = crate::model3d::UpAxis::Z;
        let corrected = model
            .placement()
            .transform_vector3(sun.light(&model).unwrap().direction.as_dvec3())
            .normalize();
        assert!((world_light - corrected).length() < 1e-6);
    }

    #[test]
    fn presets_set_saved_light_values_and_preserve_material_settings() {
        let mut sun = Sun {
            shading: Shading::MetallicRoughness,
            shadow_stretch: 2.,
            ..Default::default()
        };
        assert_eq!(sun.preset(), None);
        let mut model = crate::model3d::fixture();
        model.brightness = 1.7;
        for (preset, values, direction) in [
            (
                Preset::Daylight,
                [135., 45., 0.75, 0.25],
                glam::vec3(0.5, 0.5_f32.sqrt(), 0.5),
            ),
            (
                Preset::Morning,
                [90., 20., 1., 0.2],
                glam::vec3(20_f32.to_radians().cos(), 20_f32.to_radians().sin(), 0.),
            ),
            (
                Preset::Midday,
                [180., 75., 0.9, 0.3],
                glam::vec3(0., 75_f32.to_radians().sin(), 75_f32.to_radians().cos()),
            ),
            (
                Preset::Evening,
                [270., 15., 1., 0.15],
                glam::vec3(-15_f32.to_radians().cos(), 15_f32.to_radians().sin(), 0.),
            ),
            (
                Preset::Soft,
                [135., 60., 0.25, 0.75],
                glam::vec3(
                    0.5_f32.sqrt() * 0.5,
                    3_f32.sqrt() / 2.,
                    0.5_f32.sqrt() * 0.5,
                ),
            ),
        ] {
            sun.apply_preset(preset);
            assert_eq!(sun.preset(), Some(preset));
            assert_eq!(
                [sun.azimuth, sun.elevation, sun.strength, sun.ambient],
                values
            );
            assert_eq!(sun.shading, Shading::MetallicRoughness);
            assert_eq!(sun.shadow_stretch, 2.);
            let light = sun.light(&model).unwrap();
            assert!((light.direction - direction).length() < 1e-6);
            assert_eq!(light.brightness, 1.7);
            assert!(light.pbr);
            let loaded: Sun = serde_json::from_str(&serde_json::to_string(&sun).unwrap()).unwrap();
            assert_eq!(sun, loaded);
            assert_eq!(loaded.preset(), Some(preset));
            sun.azimuth += 0.1;
            assert_eq!(sun.preset(), None);
        }
        sun.apply_preset(Preset::Daylight);
        sun.enabled = false;
        assert_eq!(sun.preset(), None);
        let old: Sun = serde_json::from_str("{}").unwrap();
        assert_eq!(old, Sun::default());
    }
}
