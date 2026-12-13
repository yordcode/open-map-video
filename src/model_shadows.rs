//! Saved per-model ground shadow settings and physical map projection.
use anyhow::{Result, ensure};
use glam::{DMat4, DVec3, DVec4, Vec3};
use openmapvideo_model3d::model_shadow::{Cast, Contact, GroundShadow};
use serde::{Deserialize, Serialize};
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub contact: bool,
    pub contact_strength: f32,
    pub contact_size: f32,
    pub cast: bool,
    pub cast_strength: f32,
    pub azimuth: Option<f32>,
    pub length: f32,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            contact: false,
            contact_strength: 0.35,
            contact_size: 1.,
            cast: false,
            cast_strength: 0.4,
            azimuth: None,
            length: 1.,
        }
    }
}
impl Settings {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
    pub fn valid(self) -> bool {
        [self.contact_strength, self.cast_strength]
            .iter()
            .all(|v| v.is_finite() && (0.0..=1.0).contains(v))
            && self.contact_size.is_finite()
            && (0.1..=5.0).contains(&self.contact_size)
            && self.length.is_finite()
            && (0.0..=8.0).contains(&self.length)
            && self
                .azimuth
                .is_none_or(|v| v.is_finite() && (0.0..=360.0).contains(&v))
    }
    pub fn controls(&mut self, ui: &mut egui::Ui, sun: crate::model3d::Sun) {
        crate::theme::section(ui, "Ground shadows");
        ui.checkbox(&mut self.contact, "Contact shadow");
        ui.add_enabled_ui(self.contact, |ui| {
            crate::theme::labeled(ui, "Contact strength", |ui| {
                ui.add(
                    egui::Slider::new(&mut self.contact_strength, 0.0..=1.0)
                        .clamping(egui::SliderClamping::Edits),
                )
            });
            crate::theme::labeled(ui, "Contact size", |ui| {
                ui.add(
                    egui::Slider::new(&mut self.contact_size, 0.1..=5.0)
                        .clamping(egui::SliderClamping::Edits)
                        .suffix("×"),
                )
            });
        });
        ui.checkbox(&mut self.cast, "Cast shadow");
        ui.add_enabled_ui(self.cast, |ui| {
            crate::theme::labeled(ui, "Cast strength", |ui| {
                ui.add(
                    egui::Slider::new(&mut self.cast_strength, 0.0..=1.0)
                        .clamping(egui::SliderClamping::Edits),
                )
            });
            crate::theme::labeled(ui, "Cast length", |ui| {
                ui.add(
                    egui::Slider::new(&mut self.length, 0.0..=8.0)
                        .clamping(egui::SliderClamping::Edits)
                        .suffix("×"),
                )
            });
            let mut custom = self.azimuth.is_some();
            if ui.checkbox(&mut custom, "Custom cast direction").changed() {
                self.azimuth = custom.then_some(if sun.azimuth.is_finite() {
                    (sun.azimuth + 180.).rem_euclid(360.)
                } else {
                    0.
                });
            }
            if let Some(azimuth) = &mut self.azimuth {
                crate::theme::labeled(ui, "Cast direction", |ui| {
                    ui.add(
                        egui::Slider::new(azimuth, 0.0..=360.0)
                            .clamping(egui::SliderClamping::Edits)
                            .suffix("°"),
                    )
                });
            }
        });
    }
}
pub fn request(
    layer: &crate::model3d::Layer,
    sun: crate::model3d::Sun,
    view: &crate::geo::View,
    bounds: [Vec3; 2],
) -> Result<GroundShadow> {
    ensure!(layer.valid(), "Invalid model shadow settings or placement");
    sun.light(layer)?;
    let settings = layer.shadows;
    if !(settings.cast && settings.cast_strength > 0.
        || settings.contact && settings.contact_strength > 0.)
    {
        return Ok(GroundShadow::default());
    }
    ensure!(
        bounds.iter().all(|p| p.is_finite()) && bounds[0].cmple(bounds[1]).all(),
        "Invalid model shadow bounds"
    );
    let Some(ground) = view.model_to_clip(layer.anchor) else {
        return Ok(GroundShadow::default());
    };
    let placement = layer.placement();
    let mut min = DVec3::splat(f64::INFINITY);
    let mut max = DVec3::splat(f64::NEG_INFINITY);
    let mut corners = Vec::with_capacity(8);
    for x in [bounds[0].x, bounds[1].x] {
        for y in [bounds[0].y, bounds[1].y] {
            for z in [bounds[0].z, bounds[1].z] {
                let p = placement.transform_point3(DVec3::new(x as f64, y as f64, z as f64));
                ensure!(
                    p.is_finite() && p.abs().max_element() <= 1e12,
                    "Model shadow footprint exceeds supported range"
                );
                min = min.min(p);
                max = max.max(p);
                corners.push(p);
            }
        }
    }
    if max.y < 0. {
        return Ok(GroundShadow::default());
    }
    let cast = if settings.cast && settings.cast_strength > 0. {
        let azimuth = settings
            .azimuth
            .map_or(sun.azimuth as f64 + 180., |v| v as f64)
            .to_radians();
        // Near-horizontal sunlight needs a finite, documented maximum projection length.
        let ratio = (sun.elevation as f64).max(1.).to_radians().tan().recip()
            * settings.length as f64
            * sun.shadow_stretch as f64;
        let dx = azimuth.sin() * ratio;
        let dz = -azimuth.cos() * ratio;
        ensure!(
            corners
                .iter()
                .all(|p| (p.x + dx * p.y).abs() <= 1e12 && (p.z + dz * p.y).abs() <= 1e12),
            "Model cast shadow exceeds supported range"
        );
        let projection = DMat4::from_cols(DVec4::X, DVec4::new(dx, 0., dz, 0.), DVec4::Z, DVec4::W);
        Some(Cast {
            matrix: (ground * projection * placement).as_mat4(),
            height: (placement.transpose() * DVec4::Y).as_vec4(),
            strength: settings.cast_strength,
        })
    } else {
        None
    };
    let contact = if settings.contact && settings.contact_strength > 0. {
        let center = (min + max) * 0.5;
        let radius = ((max - min) * 0.55).max(DVec3::splat(0.01)) * settings.contact_size as f64;
        let strength =
            settings.contact_strength as f64 * (-min.y.max(0.) / radius.x.max(radius.z)).exp();
        Some(Contact {
            matrix: (ground
                * DMat4::from_translation(DVec3::new(center.x, 0., center.z))
                * DMat4::from_scale(DVec3::new(radius.x, 1., radius.z)))
            .as_mat4(),
            strength: strength as f32,
        })
    } else {
        None
    };
    let request = GroundShadow { cast, contact };
    request.validate()?;
    Ok(request)
}

#[cfg(test)]
pub(crate) fn fixture_ground(points: [[f32; 3]; 3], opacity: f32) -> crate::model3d::Layer {
    use base64::Engine as _;
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let mut bytes = points
        .into_iter()
        .flatten()
        .flat_map(f32::to_le_bytes)
        .collect::<Vec<_>>();
    for index in [0u16, 1, 2] {
        bytes.extend(index.to_le_bytes());
    }
    let min = points
        .into_iter()
        .map(Vec3::from_array)
        .fold(Vec3::splat(f32::INFINITY), Vec3::min)
        .to_array();
    let max = points
        .into_iter()
        .map(Vec3::from_array)
        .fold(Vec3::splat(f32::NEG_INFINITY), Vec3::max)
        .to_array();
    let json = serde_json::json!({"asset":{"version":"2.0"},"buffers":[{"byteLength":bytes.len(),"uri":format!("data:application/octet-stream;base64,{}",base64::engine::general_purpose::STANDARD.encode(bytes))}],"bufferViews":[{"buffer":0,"byteOffset":0,"byteLength":36},{"buffer":0,"byteOffset":36,"byteLength":6}],"accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":min,"max":max},{"bufferView":1,"componentType":5123,"count":3,"type":"SCALAR"}],"materials":[{"alphaMode":"BLEND","doubleSided":true,"pbrMetallicRoughness":{"baseColorFactor":[0.,0.,0.,opacity]}}],"meshes":[{"primitives":[{"attributes":{"POSITION":0},"indices":1,"material":0}]}],"nodes":[{"mesh":0}],"scenes":[{"nodes":[0]}],"scene":0});
    let path = std::env::temp_dir().join(format!(
        "omv-ground-reference-{}-{}.gltf",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::write(&path, serde_json::to_vec(&json).unwrap()).unwrap();
    let asset = openmapvideo_model3d::model_asset::Asset::import(&path)
        .unwrap()
        .0;
    std::fs::remove_file(path).unwrap();
    crate::model3d::Layer {
        asset,
        anchor: [0., 0.],
        elevation: 0.,
        meters_per_unit: 1.,
        rotation: [0.; 3],
        brightness: 1.,
        texture_quality: Default::default(),
        up_axis: Default::default(),
        physical_placement: Default::default(),
        shadows: Default::default(),
        start: 0.,
        end: 5.,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::{DVec3, Vec3};
    fn view(anchor: [f64; 2], globe: bool) -> crate::geo::View {
        crate::geo::View::new(
            &crate::project::Camera {
                center: if anchor[0] > 179. {
                    [-179.99, anchor[1]]
                } else {
                    anchor
                },
                zoom: 16.,
                pitch: 45.,
                bearing: 50.,
            },
            [640., 480.],
            globe,
        )
    }
    #[test]
    fn cast_rays_follow_physical_placement_sun_and_direction_overrides() {
        for (anchor, globe) in [
            ([0., 0.], false),
            ([179.99, 65.], false),
            ([179.99, 65.], true),
        ] {
            let mut model = crate::model3d::fixture();
            model.anchor = anchor;
            model.elevation = 0.;
            model.meters_per_unit = 10.;
            model.rotation = [0., 90., 0.];
            model.shadows.cast = true;
            let mut sun = crate::model3d::Sun {
                azimuth: 90.,
                elevation: 45.,
                ..Default::default()
            };
            let view = view(anchor, globe);
            let bounds = [Vec3::ZERO, Vec3::new(2., 4., 3.)];
            let initial = request(&model, sun, &view, bounds).unwrap();
            let cast = initial.cast.unwrap();
            let point = DVec3::new(1., 2., 3.);
            let actual = cast.matrix.as_dmat4() * point.extend(1.);
            let expected =
                view.model_to_clip(anchor).unwrap() * DVec3::new(10., 0., -10.).extend(1.);
            assert!((actual / actual.w - expected / expected.w).length() < 1e-5);
            assert!((cast.height.as_dvec4().dot(point.extend(1.)) - 20.).abs() < 1e-5);
            model.shadows.azimuth = Some(0.);
            model.shadows.length = 2.;
            sun.shadow_stretch = 1.5;
            let cast = request(&model, sun, &view, bounds).unwrap().cast.unwrap();
            let actual = cast.matrix.as_dmat4() * point.extend(1.);
            let expected =
                view.model_to_clip(anchor).unwrap() * DVec3::new(30., 0., -70.).extend(1.);
            assert!((actual / actual.w - expected / expected.w).length() < 1e-5);
            sun.elevation = 0.;
            let horizon = request(&model, sun, &view, bounds)
                .unwrap()
                .cast
                .unwrap()
                .matrix;
            sun.elevation = 1.;
            assert_eq!(
                horizon,
                request(&model, sun, &view, bounds)
                    .unwrap()
                    .cast
                    .unwrap()
                    .matrix
            );
        }
    }
    #[test]
    fn contact_footprint_tracks_current_bounds_and_fades_with_height() {
        let mut model = crate::model3d::fixture();
        model.anchor = [0., 0.];
        model.elevation = 0.;
        model.meters_per_unit = 10.;
        model.rotation = [0., 90., 0.];
        model.shadows.contact = true;
        let view = view(model.anchor, false);
        let sun = Default::default();
        let bounds = [Vec3::ZERO, Vec3::new(2., 4., 2.)];
        let contact = request(&model, sun, &view, bounds)
            .unwrap()
            .contact
            .unwrap();
        let world = view.model_to_clip(model.anchor).unwrap();
        for (local, ground) in [
            (DVec3::ZERO, DVec3::new(10., 0., -10.)),
            (DVec3::X, DVec3::new(21., 0., -10.)),
            (DVec3::Z, DVec3::new(10., 0., 1.)),
        ] {
            let a = contact.matrix.as_dmat4() * local.extend(1.);
            let b = world * ground.extend(1.);
            assert!((a / a.w - b / b.w).length() < 1e-5);
        }
        assert!((contact.strength - 0.35).abs() < 1e-6);
        model.elevation = 10.;
        let lifted = request(&model, sun, &view, bounds)
            .unwrap()
            .contact
            .unwrap();
        assert!((lifted.strength - 0.35 * (-10_f32 / 11.).exp()).abs() < 1e-6);
        model.elevation = -50.;
        let buried = request(&model, sun, &view, bounds).unwrap();
        assert!(buried.cast.is_none() && buried.contact.is_none());
    }
    #[test]
    fn viewing_shadow_and_sun_controls_preserves_out_of_range_saved_values() {
        let ctx = egui::Context::default();
        ctx.all_styles_mut(|s| s.animation_time = 0.);
        let mut settings = Settings {
            contact: true,
            cast: true,
            contact_strength: 2.,
            contact_size: 9.,
            cast_strength: 2.,
            azimuth: Some(900.),
            length: 20.,
        };
        let mut sun = crate::model3d::Sun {
            azimuth: 500.,
            elevation: 100.,
            strength: 5.,
            ambient: 5.,
            shadow_stretch: 9.,
            ..Default::default()
        };
        let before = (settings, sun);
        let mut expanded = false;
        for _ in 0..3 {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(440., 1200.),
                    )),
                    ..Default::default()
                },
                |ui| {
                    let response = sun.inspector(ui);
                    expanded = response.body_response.is_some();
                    let mut state =
                        egui::collapsing_header::CollapsingState::load_with_default_open(
                            ui.ctx(),
                            response.header_response.id,
                            true,
                        );
                    state.set_open(true);
                    state.store(ui.ctx());
                    settings.controls(ui, sun);
                },
            );
            out.textures_delta.clear();
        }
        assert!(expanded);
        assert_eq!((settings, sun), before);
    }
    #[test]
    fn active_shadow_requests_reject_invalid_and_excessive_bounds() {
        let mut model = crate::model3d::fixture();
        model.shadows.cast = true;
        let view = view(model.anchor, false);
        let sun = Default::default();
        for bounds in [
            [Vec3::splat(f32::NAN), Vec3::ONE],
            [Vec3::ONE, Vec3::ZERO],
            [Vec3::ZERO, Vec3::splat(1e12)],
        ] {
            assert!(request(&model, sun, &view, bounds).is_err());
        }
        model.rotation = [90., 0., 0.];
        model.elevation = 5.;
        model.meters_per_unit = 10.;
        let bounds = [Vec3::ZERO, Vec3::new(2., 4., 2.)];
        let sun = crate::model3d::Sun {
            azimuth: 90.,
            elevation: 45.,
            ..Default::default()
        };
        let cast = request(&model, sun, &view, bounds).unwrap().cast.unwrap();
        let point = DVec3::new(1., 2., 0.);
        let a = cast.matrix.as_dmat4() * point.extend(1.);
        let b = view.model_to_clip(model.anchor).unwrap() * DVec3::new(5., 0., 20.).extend(1.);
        assert!((a / a.w - b / b.w).length() < 1e-5);
        assert!((cast.height.as_dvec4().dot(point.extend(1.)) - 5.).abs() < 1e-5);
    }
    #[test]
    fn saved_shadow_defaults_validation_and_legacy_files() {
        let model = crate::model3d::fixture();
        let mut value = serde_json::to_value(&model).unwrap();
        assert!(value.get("shadows").is_none());
        let old: crate::model3d::Layer = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(old.shadows, Settings::default());
        value["shadows"] =
            serde_json::json!({"cast":true,"contact":true,"azimuth":270.,"length":2.});
        let loaded: crate::model3d::Layer = serde_json::from_value(value).unwrap();
        assert!(loaded.valid());
        assert_eq!(loaded.shadows.length, 2.);
        assert_eq!(loaded.shadows.contact_strength, 0.35);
        let mut bad = loaded;
        bad.shadows.length = 9.;
        assert!(!bad.valid());
        bad.shadows.length = 1.;
        bad.shadows.azimuth = Some(f32::NAN);
        assert!(!bad.valid());
        let view = view(model.anchor, false);
        let bad = Settings {
            contact_strength: f32::INFINITY,
            ..Default::default()
        };
        assert!(!bad.valid());
        let sun = crate::model3d::Sun {
            shadow_stretch: 9.,
            ..Default::default()
        };
        assert!(sun.light(&model).is_err());
        assert!(request(&model, sun, &view, [Vec3::ZERO, Vec3::ONE]).is_err());
    }
}
