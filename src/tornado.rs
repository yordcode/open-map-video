//! A seeded vortex sampled in metres around a geographic centre.
use crate::{
    motion_path::Path,
    project::Region,
    weather::{Cache, Frame, fade, unit},
    weather_gpu,
};
use eframe::egui::{self, Color32, Mesh, Pos2, Rect, epaint::Vertex};
use glam::{DMat4, DVec2, DVec3, DVec4};
use serde::{Deserialize, Serialize};

const MAX_PUFFS: usize = 1200;
const MAX_DEBRIS: usize = 160;

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mode {
    #[default]
    Automatic,
    Eye,
    Funnel,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tornado {
    pub seed: u32,
    pub mode: Mode,
    pub radius: f32,
    pub height: f32,
    pub spin: f32,
    pub intensity: f32,
    pub density: f32,
    pub lean: f32,
    pub bearing: f32,
    pub sway: f32,
    pub debris: f32,
    pub color: [u8; 3],
    pub dust: [u8; 3],
    pub softness: f32,
    pub opacity: f32,
    pub fade_in: f32,
    pub fade_out: f32,
    pub outline: bool,
    pub handles: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<Path>,
}
impl Default for Tornado {
    fn default() -> Self {
        Self {
            seed: 1,
            mode: Mode::Automatic,
            radius: 220.,
            height: 600.,
            spin: 0.32,
            intensity: 0.78,
            density: 0.72,
            lean: 12.,
            bearing: 80.,
            sway: 0.16,
            debris: 0.42,
            color: [174, 182, 195],
            dust: [140, 109, 85],
            softness: 0.,
            opacity: 1.,
            fade_in: 0.25,
            fade_out: 0.35,
            outline: false,
            handles: true,
            path: None,
        }
    }
}
impl Tornado {
    pub fn for_area(seed: u32, radius: f64) -> Self {
        let mut s = Self {
            seed,
            radius: (radius * 0.65) as f32,
            height: (radius * 1.45) as f32,
            ..Default::default()
        };
        s.normalize();
        s
    }
    pub fn normalize(&mut self) {
        let defaults = Self::default();
        macro_rules! bound {
            ($key:ident,$lo:expr,$hi:expr) => {
                self.$key = if self.$key.is_finite() {
                    self.$key.clamp($lo, $hi)
                } else {
                    defaults.$key
                };
            };
        }
        bound!(radius, 0.25, 100_000.);
        bound!(height, 0.25, 150_000.);
        bound!(spin, -4., 4.);
        bound!(intensity, 0., 1.);
        bound!(density, 0., 1.);
        bound!(lean, 0., 65.);
        bound!(bearing, 0., 360.);
        bound!(sway, 0., 1.);
        bound!(debris, 0., 1.);
        bound!(softness, 0., 1.);
        bound!(opacity, 0., 1.);
        bound!(fade_in, 0., 30.);
        bound!(fade_out, 0., 30.);
        if self.path.as_ref().is_some_and(|p| !p.valid()) {
            self.path = None;
        }
    }
    pub fn inspector(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            for (mode, label) in [
                (Mode::Automatic, "Automatic"),
                (Mode::Eye, "Eye"),
                (Mode::Funnel, "Funnel"),
            ] {
                ui.selectable_value(&mut self.mode, mode, label);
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
        crate::theme::labeled(ui, "Radius (m)", |ui| {
            ui.add(egui::Slider::new(&mut self.radius, 0.25..=100_000.).logarithmic(true))
        });
        crate::theme::labeled(ui, "Funnel height (m)", |ui| {
            ui.add(egui::Slider::new(&mut self.height, 0.25..=150_000.).logarithmic(true))
        });
        slider!(spin, -4.0..=4.0, "Spin (turns/s)");
        slider!(intensity, 0.0..=1.0, "Intensity");
        slider!(density, 0.0..=1.0, "Cloud density");
        slider!(lean, 0.0..=65.0, "Lean (°)");
        slider!(bearing, 0.0..=360.0, "Lean bearing (°)");
        slider!(sway, 0.0..=1.0, "Sway");
        slider!(debris, 0.0..=1.0, "Debris");
        ui.horizontal(|ui| {
            crate::theme::colour_button_srgb(ui, &mut self.color);
            ui.label("Funnel colour");
        });
        ui.horizontal(|ui| {
            crate::theme::colour_button_srgb(ui, &mut self.dust);
            ui.label("Debris colour");
        });
        slider!(opacity, 0.0..=1.0, "Opacity");
        slider!(fade_in, 0.0..=30.0, "Fade in (s)");
        slider!(fade_out, 0.0..=30.0, "Fade out (s)");
        slider!(softness, 0.0..=1.0, "Soft edge");
        ui.checkbox(&mut self.outline, "Show outline in video");
        ui.checkbox(&mut self.handles, "Show editing handles");
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
struct Particle {
    position: DVec3,
    tangent: DVec3,
    width: f64,
    alpha: f32,
    shade: f32,
    variant: usize,
}
impl Tornado {
    fn particle(&self, i: usize, t: f64, profile: f64, debris: bool) -> Particle {
        use std::f64::consts::TAU;
        let random = |channel| unit(self.seed, i, channel);
        let radius = self.radius as f64;
        let power = self.intensity as f64;
        let lift = 0.045 + 0.1 * power;
        let z = (random(1) + t * lift * (0.8 + 0.4 * random(2))).rem_euclid(1.);
        let jitter = random(3);
        // Three spiral arms surround the eye. They curl into an ascending shell in profile.
        let turns = (i % 3) as f64 / 3.
            + 0.85 * z
            + (jitter - 0.5) * (0.075 + 0.155 * profile)
            + t * self.spin as f64;
        let angle = TAU * (turns + profile * (random(4) - 0.5) * 0.7);
        let (sin, cos) = angle.sin_cos();
        let eye = 0.22 + z * 0.86;
        let funnel = 0.065 + 0.84 * z.powf(1.55);
        let orbit = if debris {
            0.09 + 0.37 * z + 0.12 * jitter
        } else {
            eye + (funnel - eye) * profile
        };
        let orbit = radius * orbit * (0.92 + 0.16 * random(6));
        let level = if debris { z * 0.27 } else { z };
        let height = (self.height as f64 * profile + radius * 0.13 * (1. - profile)) * level;
        let drift = self.lean.to_radians().tan() as f64 * height;
        let (east, north) = (self.bearing as f64).to_radians().sin_cos();
        let sway = self.sway as f64 * radius * level * profile;
        let axis = DVec3::new(
            east * drift + sway * (z * 4. + t * 0.9).sin(),
            height,
            -north * drift + sway * (z * 4.8 + t * 0.73).cos(),
        );
        Particle {
            position: axis + DVec3::new(cos * orbit, 0., sin * orbit),
            tangent: DVec3::new(-sin, 0.12 * profile, cos),
            width: radius
                * if debris {
                    0.012 + random(8) * 0.035
                } else {
                    (0.14 + 0.30 * z) * (0.72 + 0.6 * random(8)) * (0.48 + 0.52 * profile)
                },
            alpha: ((z * 24.).min(1.) * ((1. - z) * 12.).min(1.) * (0.3 + 0.7 * power)) as f32,
            shade: (0.65 + 0.25 * cos + 0.1 * jitter) as f32,
            variant: (i % 4),
        }
    }
}
fn pixel(clip: DVec4, rect: Rect) -> DVec2 {
    DVec2::new(
        (clip.x / clip.w + 1.) * 0.5 * rect.width() as f64 + rect.min.x as f64,
        (1. - clip.y / clip.w) * 0.5 * rect.height() as f64 + rect.min.y as f64,
    )
}
fn profile(mode: Mode, m: DMat4, rect: Rect) -> f64 {
    match mode {
        Mode::Eye => 0.,
        Mode::Funnel => 1.,
        Mode::Automatic => {
            let origin = m.w_axis;
            let delta = |axis: DVec4| (pixel(origin + axis, rect) - pixel(origin, rect)).length();
            let slope = delta(m.y_axis) / delta(m.x_axis).max(delta(m.z_axis)).max(1e-9);
            let w = ((slope - 0.10) / 0.52).clamp(0., 1.);
            w * w * (3. - 2. * w)
        }
    }
}
// A view-facing textured puff uses the orbital tangent for its long axis.
struct Sprite {
    clip: DVec4,
    center: DVec2,
    along: DVec2,
    across: DVec2,
    variant: usize,
    color: Color32,
}
fn sprite(
    p: Particle,
    m: DMat4,
    rect: Rect,
    tint: [u8; 3],
    alpha: f32,
    debris: bool,
) -> Option<Sprite> {
    let clip = m * p.position.extend(1.);
    if clip.w <= 0. || clip.z < 0. || clip.z > clip.w {
        return None;
    }
    let center = pixel(clip, rect);
    let screen_delta = |v: DVec4| {
        DVec2::new(
            (v.x - clip.x / clip.w * v.w) * rect.width() as f64,
            (-v.y + clip.y / clip.w * v.w) * rect.height() as f64,
        ) * (0.5 / clip.w)
    };
    let tangent = screen_delta(m * p.tangent.extend(0.));
    let scale = [m.x_axis, m.y_axis, m.z_axis]
        .into_iter()
        .map(|axis| screen_delta(axis).length_squared())
        .sum::<f64>()
        .sqrt()
        * std::f64::consts::FRAC_1_SQRT_2;
    let half = p.width * scale;
    if !half.is_finite() || half < 0.1 {
        return None;
    }
    let direction = tangent.try_normalize().unwrap_or(DVec2::X);
    let rgb = tint.map(|c| (c as f32 * p.shade).round() as u8);
    Some(Sprite {
        clip,
        center,
        along: direction * half,
        across: direction.perp() * half * if debris { 0.45 } else { 0.68 },
        variant: p.variant,
        color: crate::scene::rgba([rgb[0], rgb[1], rgb[2], 255], alpha * p.alpha),
    })
}
impl Sprite {
    fn vertices(&self) -> [Vertex; 4] {
        [(0., 0.), (1., 0.), (1., 1.), (0., 1.)].map(|(x, y)| {
            let p = self.center + self.along * (2. * x - 1.) + self.across * (2. * y - 1.);
            Vertex {
                pos: Pos2::new(p.x as f32, p.y as f32),
                uv: Pos2::new((self.variant as f32 + x as f32) / 4., (1. + y as f32) / 3.),
                color: self.color,
            }
        })
    }
}
pub fn paint(frame: &Frame<'_, '_>, r: &Region, cache: &mut Cache) -> Result<(), &'static str> {
    let Some(s) = &r.tornado else { return Ok(()) };
    let elapsed = frame.time - frame.clock[0];
    let alpha =
        s.opacity * fade(s.fade_in, elapsed) * fade(s.fade_out, frame.clock[1] - frame.time);
    if alpha <= 0. {
        return Ok(());
    }
    let depth_format = weather_gpu::format(frame);
    let atlas = if depth_format.is_none() {
        Some(crate::clouds::texture(cache, frame.painter.ctx())?)
    } else {
        None
    };
    let field = cache.field(r, 1)?;
    if s.outline {
        let mut mesh = Mesh::default();
        field.outline(
            &mut mesh,
            crate::scene::rgba(r.border, alpha),
            frame.view,
            frame.rect,
            frame.globe_clip(),
        );
        frame.painter.add(mesh);
    }
    let Some(site) = field
        .sites
        .iter()
        .max_by(|a, b| a.edge_m.total_cmp(&b.edge_m))
    else {
        return Ok(());
    };
    let anchor = if let Some(path) = &s.path {
        path.sample(elapsed).map_err(|_| "Invalid tornado path")?.0
    } else {
        site.anchor
    };
    let part = site.part;
    let reference = DVec2::from_array(crate::geo::to_world(site.anchor));
    let metres = crate::weather::metres(reference);
    let matrix = if depth_format.is_some() {
        frame.view.raised_weather_to_clip(anchor)
    } else {
        frame.view.model_to_clip(anchor)
    };
    let Some(m) = matrix else {
        return Ok(());
    };
    let profile = profile(s.mode, m, frame.rect);
    let mut sprites = Vec::new();
    for (debris, count, tint) in [
        (
            false,
            (s.density * MAX_PUFFS as f32).round() as usize,
            s.color,
        ),
        (
            true,
            (s.debris * MAX_DEBRIS as f32).round() as usize,
            s.dust,
        ),
    ] {
        for i in 0..count {
            let particle = s.particle(
                if debris { i + MAX_PUFFS } else { i },
                elapsed as f64,
                profile,
                debris,
            );
            let strength = if s.softness > 0. {
                // The geographic footprint travels with a vortex on a path.
                let offset = DVec2::new(particle.position.x, particle.position.z) / metres;
                alpha * field.soft_edge(part, reference + offset, s.softness)
            } else {
                alpha
            };
            if strength > 0.
                && let Some(puff) = sprite(particle, m, frame.rect, tint, strength, debris)
            {
                if frame.view.is_morphed_globe() {
                    let location = crate::weather::offset_location(
                        anchor,
                        DVec2::new(particle.position.x, particle.position.z),
                    );
                    if particle.position.y < frame.view.weather_morph_height(location) {
                        continue;
                    }
                }
                sprites.push(puff);
            }
        }
    }
    sprites.sort_by(|a, b| b.clip.w.total_cmp(&a.clip.w));
    if let Some(format) = depth_format {
        let mut mesh = weather_gpu::WeatherMesh::default();
        for puff in sprites {
            let base = mesh.vertices.len() as u32;
            mesh.vertices.extend(puff.vertices().map(|v| {
                weather_gpu::Vertex::billboard(
                    frame.view, frame.rect, v.pos, puff.clip, v.uv, v.color,
                )
            }));
            mesh.indices
                .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
        }
        weather_gpu::paint(
            frame,
            format,
            weather_gpu::Atlas::Cloud,
            crate::clouds::atlas_image()?,
            mesh,
        )?;
    } else if let Some(atlas) = atlas {
        let mut mesh = Mesh::with_texture(atlas);
        for puff in sprites {
            let base = mesh.vertices.len() as u32;
            mesh.vertices.extend(puff.vertices());
            mesh.add_triangle(base, base + 1, base + 2);
            mesh.add_triangle(base, base + 2, base + 3);
        }
        if !mesh.indices.is_empty() {
            frame.painter.add(mesh);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tornado_eye_rings_and_tapered_funnel_have_physical_scale() {
        let s = Tornado {
            radius: 200.,
            height: 440.,
            lean: 0.,
            sway: 0.,
            ..Default::default()
        };
        let mut low = 0;
        let mut high = 0;
        for index in 0..MAX_PUFFS {
            let sample = s.particle(index, 0.5, 1., false);
            let ring = sample.position.x.hypot(sample.position.z);
            if sample.position.y < 44. {
                assert!(ring < 25.);
                low += 1;
            }
            if sample.position.y > 396. {
                assert!(ring > 135.);
                high += 1;
            }
            let eye = s.particle(index, 0.5, 0., false);
            assert!(eye.position.x.hypot(eye.position.z) > 39.);
            assert!(eye.position.y < 27.);
            let later = s.particle(index, 3., 1., false);
            assert_ne!(later.position, sample.position);
            assert_eq!(s.particle(index, 0.5, 1., false), sample);
            let double = Tornado {
                radius: 400.,
                height: 880.,
                ..s.clone()
            };
            assert!(
                (double.particle(index, 0.5, 1., false).position - sample.position * 2.).length()
                    < 1e-8
            );
        }
        assert!(low > 50 && high > 50);
    }
    #[test]
    fn tornado_projection_selects_an_eye_overhead_and_a_funnel_at_an_angle() {
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(700., 480.));
        for (zoom, globe) in [(16., false), (3., true)] {
            for (pitch, expected) in [(0., 0.), (50., 1.)] {
                let view = crate::geo::View::new(
                    &crate::project::Camera {
                        center: [179.99, 5.],
                        pitch,
                        zoom,
                        bearing: 31.,
                    },
                    [700., 480.],
                    globe,
                );
                let matrix = view.model_to_clip([179.99, 5.]).unwrap();
                assert_eq!(profile(Mode::Automatic, matrix, rect), expected);
            }
        }
    }
    #[test]
    fn tornado_loading_older_projects_and_cleaning_settings() {
        let r = Region::new("Legacy".into(), vec![[1., 0.], [1., 1.], [2., 1.]]);
        let json = serde_json::to_string(&r).unwrap();
        assert!(!json.contains("tornado"));
        let legacy: Region = serde_json::from_str(&json).unwrap();
        assert!(legacy.tornado.is_none());
        let mut t = Tornado {
            radius: f32::INFINITY,
            height: -22.,
            spin: 90.,
            debris: -1.,
            ..Default::default()
        };
        t.normalize();
        assert_eq!(t.radius, Tornado::default().radius);
        assert_eq!(t.height, 0.25);
        assert_eq!(t.spin, 4.);
        assert_eq!(t.debris, 0.);
    }
}
