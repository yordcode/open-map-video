//! Seekable Burning Edge emitters authored along visible perimeter paths.
use crate::region::{self, rnd};
use crate::region_controls::FirePalette;
use egui::{Color32, Mesh, Painter, Pos2, Shape, Stroke, Vec2, vec2};
use serde::{Deserialize, Serialize};
use std::f32::consts::{PI, TAU};

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
enum Ignition {
    #[default]
    Spread,
    WholeEdge,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    ignition: Ignition,
    seconds: f32,
    delay: f32,
    palette: FirePalette,
    height: f32,
    density: f32,
    flicker: f32,
    wind: f32,
    smoke: f32,
    brightness: f32,
    embers: f32,
    firelight: bool,
    #[serde(skip_serializing_if = "zero")]
    pub(crate) offset: f32,
}
fn zero(value: &f32) -> bool {
    *value == 0.
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            ignition: Ignition::Spread,
            seconds: 1.6,
            delay: 0.,
            palette: FirePalette::Original,
            height: 70.,
            density: 1.,
            flicker: 1.,
            wind: 0.,
            smoke: 0.35,
            brightness: 1.,
            embers: 0.6,
            firelight: true,
            offset: 0.,
        }
    }
}

impl Settings {
    pub(crate) fn normalize(&mut self) {
        let defaults = Self::default();
        for (value, min, max, default) in [
            (&mut self.seconds, 0., 30., defaults.seconds),
            (&mut self.delay, 0., 60., defaults.delay),
            (&mut self.height, 0., 350., defaults.height),
            (&mut self.density, 0.1, 4., defaults.density),
            (&mut self.flicker, 0., 5., defaults.flicker),
            (&mut self.wind, -100., 100., defaults.wind),
            (&mut self.smoke, 0., 1., defaults.smoke),
            (&mut self.brightness, 0., 4., defaults.brightness),
            (&mut self.embers, 0., 1., defaults.embers),
        ] {
            *value = if value.is_finite() {
                value.clamp(min, max)
            } else {
                default
            };
        }
        if !self.offset.is_finite() || self.offset < 0. {
            self.offset = 0.;
        }
    }

    pub(crate) fn entrance(&self) -> f32 {
        (self.delay + self.seconds - self.offset).max(0.)
    }

    fn emitter(&self, age: f32, fraction: f32) -> (f32, f32) {
        let (birth, ramp) = match self.ignition {
            Ignition::Spread => (self.seconds * fraction, self.seconds.min(0.18)),
            Ignition::WholeEdge => (0., self.seconds),
        };
        let age = age - birth;
        let heat = if age < 0. {
            0.
        } else if ramp == 0. {
            1.
        } else {
            (age / ramp).clamp(0., 1.)
        };
        (age, heat)
    }

    fn colors(&self) -> ([u8; 4], [u8; 4]) {
        match self.palette {
            FirePalette::Original => ([255, 75, 18, 255], [255, 210, 80, 255]),
            FirePalette::Orange => ([247, 139, 23, 255], [255, 237, 130, 255]),
            FirePalette::Blue => ([10, 150, 232, 255], [140, 253, 255, 255]),
            palette => palette.colors(),
        }
    }

    pub(crate) fn inspector(&mut self, ui: &mut egui::Ui) {
        use egui::Slider;
        ui.label("How it ignites");
        crate::inspector::named_grid(
            ui,
            &mut self.ignition,
            &[
                (Ignition::Spread, "Spread along edge"),
                (Ignition::WholeEdge, "Whole edge at once"),
            ],
            |p, r, _, k, t, g, b| crate::inspector::circle_demo(p, r, k, t, g, b),
        );
        crate::theme::labeled(ui, "Ignite time (s)", |ui| {
            ui.add(Slider::new(&mut self.seconds, 0.0..=30.))
        });
        crate::theme::labeled(ui, "Delay before burning (s)", |ui| {
            ui.add(Slider::new(&mut self.delay, 0.0..=60.))
        });
        ui.label("Flame colour");
        crate::inspector::chips(
            ui,
            &mut self.palette,
            &[
                (FirePalette::Original, "Real fire"),
                (FirePalette::Orange, "Golden fire"),
                (FirePalette::Blue, "Cyan fire"),
                (FirePalette::Green, "Green fire"),
                (FirePalette::Purple, "Violet fire"),
            ],
        );
        crate::theme::labeled(ui, "Flame height", |ui| {
            ui.add(Slider::new(&mut self.height, 0.0..=350.))
        });
        crate::theme::labeled(ui, "Density", |ui| {
            ui.add(Slider::new(&mut self.density, 0.1..=4.))
        });
        crate::theme::labeled(ui, "Flicker speed", |ui| {
            ui.add(Slider::new(&mut self.flicker, 0.0..=5.))
        });
        crate::theme::labeled(ui, "Wind (left ↔ right)", |ui| {
            ui.add(Slider::new(&mut self.wind, -100.0..=100.))
        });
        crate::theme::labeled(ui, "Smoke", |ui| {
            ui.add(Slider::new(&mut self.smoke, 0.0..=1.))
        });
        crate::theme::labeled(ui, "Brightness", |ui| {
            ui.add(Slider::new(&mut self.brightness, 0.0..=4.))
        });
        crate::theme::labeled(ui, "Rising embers", |ui| {
            ui.add(Slider::new(&mut self.embers, 0.0..=1.))
        });
        ui.label("Firelight inside the area");
        crate::inspector::named_grid(ui, &mut self.firelight, &[(false, "Off"), (true, "Firelight glow")], |p, r, _, k, t, g, b| crate::inspector::circle_demo(p, r, k, t, g, b));
        self.normalize();
    }

    pub(crate) fn paint(&self, painter: &Painter, area: &Area<'_>, elapsed: f32, visibility: f32) {
        let age = elapsed + self.offset - self.delay;
        if age < 0. || area.perimeter <= 0. || visibility <= 0. || area.scale <= 0. {
            return;
        }
        let scale = area.scale;
        let count = ((area.perimeter * self.density / (12. * scale)) as u32).clamp(3, 240);
        let mut embers = Mesh::default();
        let mut smoke = Mesh::default();
        let mut light = Mesh::default();
        let mut flame = Mesh::default();
        let (outer, core) = self.colors();
        let wind = self.wind * scale;
        for i in 0..count {
            let fraction = (i as f32 + 0.5) / count as f32;
            let (local, heat) = self.emitter(age, fraction);
            if heat <= 0. {
                continue;
            }
            let Some(base) = region::along_paths(area.paths, area.perimeter * fraction) else {
                continue;
            };
            let jitter = (7. + 6. * rnd(i, 1)) * age * self.flicker + TAU * rnd(i, 2);
            let height = self.height
                * scale
                * (0.42 + 0.44 * rnd(i, 3))
                * (0.83 + 0.17 * jitter.sin())
                * heat.sqrt();
            let width = scale * (3. + 4. * rnd(i, 8)) * heat.sqrt();
            let sway = height * 0.15 * jitter.cos() + wind * 0.32 * heat;
            let strength = visibility * heat;
            if self.firelight && self.brightness > 0. && i.is_multiple_of(3) {
                let radius = (height * 0.7).max(16. * scale);
                puff(
                    &mut light,
                    base,
                    vec2(radius, radius),
                    crate::scene::rgba(outer, strength * self.brightness * 0.32),
                );
            }
            if self.smoke > 0. && i.is_multiple_of(2) {
                let since = local - 0.18 * rnd(i, 9);
                if since >= 0. {
                    let life = 0.7 + 0.9 * rnd(i, 10);
                    let progress = since.rem_euclid(life) / life;
                    let d = scale * (7. + 15. * progress);
                    let at = base
                        + vec2(
                            sway * 0.45 + wind * progress,
                            -height * 0.6 - progress * 55. * scale,
                        );
                    let a = self.smoke * strength * 0.68 * (PI * progress).sin().max(0.);
                    puff(
                        &mut smoke,
                        at,
                        vec2(d * 1.4, d),
                        crate::scene::rgba([69, 74, 83, 255], a),
                    );
                }
            }
            if self.brightness > 0. && height > 0. {
                for (k, color, opacity) in [(1., outer, 0.8), (0.6, core, 0.9)] {
                    tongue(
                        &mut flame,
                        base,
                        width * k,
                        height * k,
                        sway * k,
                        crate::scene::rgba(color, strength * opacity * self.brightness),
                    );
                }
            }
            if rnd(i, 11) < self.embers && self.brightness > 0. {
                let since = local - 0.20 * rnd(i, 12);
                if since >= 0. {
                    let life = 0.6 + rnd(i, 13);
                    let progress = since.rem_euclid(life) / life;
                    let at = base
                        + vec2(
                            wind * progress + 8. * scale * (rnd(i, 14) - 0.5) * progress,
                            -height * 0.3 - (28. + 30. * rnd(i, 15)) * scale * progress,
                        );
                    let r = (0.8 + 1.4 * rnd(i, 16)) * scale;
                    let a = strength * self.brightness * (PI * progress).sin().max(0.);
                    puff(
                        &mut embers,
                        at,
                        vec2(r, r * 1.6),
                        crate::scene::rgba(core, a),
                    );
                }
            }
        }
        if !light.indices.is_empty()
            && let Some(clipped) = clip_light(area, &light)
        {
            painter.add(Shape::mesh(clipped));
        }
        for mesh in [smoke, flame, embers] {
            if !mesh.indices.is_empty() {
                painter.add(Shape::mesh(mesh));
            }
        }
        let active = match self.ignition {
            Ignition::Spread if self.seconds > 0. => (age / self.seconds).clamp(0., 1.),
            _ => 1.,
        };
        let edge = crate::scene::rgba(
            outer,
            visibility
                * self.brightness
                * if self.ignition == Ignition::WholeEdge {
                    self.emitter(age, 0.).1
                } else {
                    1.
                },
        );
        if edge.a() == 0 {
            return;
        }
        let mut remaining = active * area.perimeter;
        for (length, path) in area.paths {
            let visible = (remaining / *length).clamp(0., 1.);
            if visible == 0. {
                break;
            }
            painter.add(Shape::line(
                region::arc(path, 0., f64::from(visible)),
                Stroke::new(1.8 * scale, edge),
            ));
            remaining -= length;
        }
    }
}

pub(crate) struct Area<'a> {
    pub outer: &'a [Pos2],
    pub holes: &'a [Vec<Pos2>],
    pub paths: &'a [(f32, Vec<[f64; 2]>)],
    pub perimeter: f32,
    pub scale: f32,
}

fn clip_light(area: &Area<'_>, light: &Mesh) -> Option<Mesh> {
    let (points, indices) = region::triangulate_with_holes(area.outer, area.holes);
    let faces = indices.as_chunks::<3>().0;
    let bounds = light.calc_bounds();
    let mut mesh = Mesh::default();
    // A long imported boundary may exceed a single ClipSet's cell budget.
    for group in faces.chunks(1024) {
        let cells = group
            .iter()
            .map(|face| face.map(|i| points[i as usize]))
            .filter(|face| egui::Rect::from_points(face).intersects(bounds))
            .map(|face| face.to_vec())
            .collect();
        let mask = crate::surface_clip::ClipSet::new(cells)?;
        let budget = crate::surface_clip::MAX_VERTICES.saturating_sub(mesh.vertices.len());
        mesh.append(mask.clip_map(light, budget, |_, _| {})?);
    }
    Some(mesh)
}

fn puff(mesh: &mut Mesh, center: Pos2, radius: Vec2, color: Color32) {
    const SIDES: u32 = 10;
    let first = mesh.vertices.len() as u32;
    mesh.colored_vertex(center, color);
    for i in 0..SIDES {
        let v = Vec2::angled(i as f32 * TAU / SIDES as f32);
        mesh.colored_vertex(
            center + vec2(v.x * radius.x, v.y * radius.y),
            Color32::TRANSPARENT,
        );
        mesh.add_triangle(first, first + 1 + i, first + 1 + (i + 1) % SIDES);
    }
}

fn tongue(mesh: &mut Mesh, base: Pos2, width: f32, height: f32, sway: f32, color: Color32) {
    let v = mesh.vertices.len() as u32;
    for (dx, dy, shade) in [
        (-width, 0., 0.52),
        (-width * 0.92 + sway * 0.2, -height * 0.26, 0.9),
        (-width * 0.55 + sway * 0.55, -height * 0.57, 0.78),
        (sway, -height, 0.22),
        (width * 0.55 + sway * 0.65, -height * 0.47, 0.75),
        (width, 0., 0.58),
        (sway * 0.36, -height * 0.29, 1.),
    ] {
        mesh.colored_vertex(base + vec2(dx, dy), color.gamma_multiply(shade));
    }
    for i in 0..6 {
        mesh.add_triangle(v + 6, v + i, v + (i + 1) % 6);
    }
}
