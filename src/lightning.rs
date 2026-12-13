//! Lightning is indexed by the original clip clock. Event timing, landing and
//! branching use independent seed channels, so scrubbing needs no event history.
use crate::geo::LonLat;
use crate::project::Region;
use crate::weather::{Cache, Frame, fade, projected_segment as projected, unit};
use crate::weather_gpu::{self, WeatherMesh};
#[cfg(test)]
use eframe::egui::Rect;
use eframe::egui::{self, Pos2, Stroke};
#[cfg(test)]
use glam::DVec4;
use glam::{DMat4, DVec2, DVec3};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Lightning {
    pub seed: u32,
    pub interval: f32,
    pub height: f32,
    pub width: f32,
    pub brightness: f32,
    pub color: [u8; 3],
    pub flash: f32,
    pub flash_color: [u8; 3],
    pub bolt: bool,
    pub double: bool,
    pub opacity: f32,
    pub softness: f32,
    pub outline: bool,
    pub handles: bool,
    pub fade_in: f32,
    pub fade_out: f32,
}
impl Default for Lightning {
    fn default() -> Self {
        Self {
            seed: 1,
            interval: 2.4,
            height: 600.,
            width: 3.,
            brightness: 1.,
            color: [194, 191, 255],
            flash: 0.32,
            flash_color: [171, 185, 255],
            bolt: true,
            double: true,
            opacity: 1.,
            softness: 0.16,
            outline: false,
            handles: true,
            fade_in: 0.08,
            fade_out: 0.15,
        }
    }
}
#[derive(Debug, PartialEq)]
pub(crate) struct Strike {
    pub index: usize,
    pub power: f32,
}
const FIRST: f32 = 0.12;
const SECOND_AT: f32 = 0.175;
const SECOND: f32 = 0.1;
const PEAK: f32 = 0.014;
fn pulse(age: f32, length: f32) -> f32 {
    if !(0.0..length).contains(&age) {
        return 0.;
    }
    if age < PEAK {
        age / PEAK
    } else {
        ((length - age) / (length - PEAK)).powf(1.7)
    }
}
fn event_onset(seed: u32, interval: f32, index: usize) -> f32 {
    let jitter = (0.12 + 0.30 * unit(seed, index, 11)) as f32;
    // Keep the first strike within reach of a newly drawn short clip.
    index as f32 * interval
        + jitter
            * if index == 0 {
                interval.min(1.)
            } else {
                interval
            }
}
pub(crate) fn scheduled_strike(
    seed: u32,
    interval: f32,
    double: bool,
    elapsed: f32,
) -> Option<Strike> {
    if elapsed < 0. || !elapsed.is_finite() {
        return None;
    }
    let index = (elapsed / interval).floor() as usize;
    let age = elapsed - event_onset(seed, interval, index);
    let mut power = pulse(age, FIRST);
    if double {
        power = power.max(0.72 * pulse(age - SECOND_AT, SECOND));
    }
    (power > 0.).then_some(Strike { index, power })
}
impl Lightning {
    pub fn normalize(&mut self) {
        let defaults = Self::default();
        macro_rules! bound {
            ($field:ident,$lo:expr,$hi:expr) => {
                self.$field = if self.$field.is_finite() {
                    self.$field.clamp($lo, $hi)
                } else {
                    defaults.$field
                };
            };
        }
        bound!(interval, 0.65, 30.);
        bound!(height, 0.1, 100_000.);
        bound!(width, 0.5, 18.);
        bound!(brightness, 0., 2.);
        bound!(flash, 0., 1.);
        bound!(opacity, 0., 1.);
        bound!(softness, 0., 1.);
        bound!(fade_in, 0., 30.);
        bound!(fade_out, 0., 30.);
    }
    fn onset(&self, index: usize) -> f32 {
        event_onset(self.seed, self.interval, index)
    }
    fn strike(&self, elapsed: f32) -> Option<Strike> {
        scheduled_strike(self.seed, self.interval, self.double, elapsed)
    }
    /// Return a visible pulse in the edited clip. A split may retain only
    /// the tail of a strike. The action wraps after the last visible pulse.
    pub fn test_time(&self, origin: f32, visible: [f32; 2], now: f32) -> Option<f32> {
        let [lo, hi] = visible;
        if lo >= hi
            || hi <= origin
            || self.opacity <= 0.
            || self.brightness <= 0.
            || (!self.bolt && self.flash <= 0.)
        {
            return None;
        }
        let next = |from: f32| {
            if from >= hi {
                return None;
            }
            let slot = ((from.max(lo) - origin).max(0.) / self.interval).floor() as usize;
            for index in [slot, slot.saturating_add(1)] {
                let start = origin + self.onset(index);
                for (offset, duration) in [
                    (0., FIRST),
                    (SECOND_AT, if self.double { SECOND } else { 0. }),
                ] {
                    let a = (start + offset).max(lo);
                    let b = (start + offset + duration).min(hi);
                    if a >= b {
                        continue;
                    }
                    let peak = start + offset + PEAK;
                    let t = if (a..b).contains(&peak) {
                        peak
                    } else {
                        (a + b) * 0.5
                    };
                    if t >= from {
                        return Some(t);
                    }
                }
            }
            None
        };
        next(now).or_else(|| next(lo))
    }
    pub fn preview_window(&self, origin: f32, visible: [f32; 2], now: f32) -> Option<[f32; 2]> {
        let cue = self.test_time(origin, visible, now)?;
        let strike = self.strike(cue - origin)?;
        let last = if self.double {
            SECOND_AT + SECOND
        } else {
            FIRST
        };
        Some([
            cue,
            (origin + self.onset(strike.index) + last).min(visible[1]),
        ])
    }
    pub fn inspector(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            for (name, interval, width, brightness, flash, double) in [
                ("Sparse", 5., 1.7, 0.65, 0.15, false),
                ("Moderate", 2.4, 3., 1., 0.32, true),
                ("Relentless", 1.2, 5., 1.5, 0.52, true),
            ] {
                if ui.button(name).clicked() {
                    self.interval = interval;
                    self.width = width;
                    self.brightness = brightness;
                    self.flash = flash;
                    self.double = double;
                }
            }
        });
        crate::theme::labeled(ui, "Seed", |ui| {
            ui.add(egui::DragValue::new(&mut self.seed))
        });
        crate::theme::labeled(ui, "Strike interval (s)", |ui| {
            ui.add(egui::Slider::new(&mut self.interval, 0.65..=30.).logarithmic(true))
        });
        crate::theme::labeled(ui, "Bolt height (m)", |ui| {
            ui.add(egui::Slider::new(&mut self.height, 0.1..=100_000.).logarithmic(true))
        });
        crate::theme::labeled(ui, "Bolt width", |ui| {
            ui.add(egui::Slider::new(&mut self.width, 0.5..=18.))
        });
        crate::theme::labeled(ui, "Brightness", |ui| {
            ui.add(egui::Slider::new(&mut self.brightness, 0.0..=2.))
        });
        ui.horizontal(|ui| {
            crate::theme::colour_button_srgb(ui, &mut self.color);
            ui.label("Bolt colour");
        });
        ui.checkbox(&mut self.bolt, "Show bolt");
        ui.checkbox(&mut self.double, "Double strike");
        crate::theme::labeled(ui, "Area flash", |ui| {
            ui.add(egui::Slider::new(&mut self.flash, 0.0..=1.))
        });
        ui.horizontal(|ui| {
            crate::theme::colour_button_srgb(ui, &mut self.flash_color);
            ui.label("Flash colour");
        });
        crate::theme::labeled(ui, "Soft edge", |ui| {
            ui.add(egui::Slider::new(&mut self.softness, 0.0..=1.))
        });
        crate::theme::labeled(ui, "Opacity", |ui| {
            ui.add(egui::Slider::new(&mut self.opacity, 0.0..=1.))
        });
        crate::theme::labeled(ui, "Fade in (s)", |ui| {
            ui.add(egui::Slider::new(&mut self.fade_in, 0.0..=30.))
        });
        crate::theme::labeled(ui, "Fade out (s)", |ui| {
            ui.add(egui::Slider::new(&mut self.fade_out, 0.0..=30.))
        });
        ui.checkbox(&mut self.outline, "Show outline in video");
        ui.checkbox(&mut self.handles, "Show editing handles");
    }
}

// Each path is expressed in metres around one landing. The tangent offset
// stays inside its nearest edge and all branches share their trunk's pose.
struct Branch {
    points: Vec<DVec3>,
    width: f32,
}
fn bolt_paths(seed: u32, index: usize, height: f64, edge: f64) -> Vec<Branch> {
    let random = |channel| unit(seed, index, channel);
    let angle = random(20) * std::f64::consts::TAU;
    let dir = DVec2::new(angle.cos(), angle.sin());
    let normal = dir.perp();
    let spread = (height * 0.52).min(edge * 0.92);
    let local = |q: DVec2, h: f64| {
        let p = q.clamp_length_max(1.) * spread;
        DVec3::new(p.x, h * height, p.y)
    };
    let mut trunk = Vec::with_capacity(17);
    let lateral = 0.35 + random(21) * 0.35;
    for step in 0..=16 {
        let t = step as f64 / 16.;
        let bend = (t * std::f64::consts::PI).sin();
        let n = 22 + step as u32 * 2;
        let x = lateral * t + (random(n) - 0.5) * 0.28 * bend;
        let y = (random(n + 1) - 0.5) * 0.48 * bend;
        trunk.push(local(dir * x + normal * y, t));
    }
    let mut paths = vec![];
    for (branch, start) in [7, 10, 13].into_iter().enumerate() {
        let p = trunk[start];
        let base = if spread > 0. {
            DVec2::new(p.x, p.z) / spread
        } else {
            DVec2::ZERO
        };
        let channel = 70 + branch as u32 * 12;
        let reach = dir * (random(channel) - 0.5) * 0.28
            + normal * (if branch == 1 { -1. } else { 1. }) * (0.35 + 0.30 * random(channel + 1));
        let descent = 0.12 + 0.23 * random(channel + 2);
        let mut points = vec![p];
        for k in 1..=5 {
            let t = k as f64 / 5.;
            let jitter = dir * (random(channel + 2 + k as u32) - 0.5) * 0.19;
            points.push(local(
                base + reach * t + jitter * (std::f64::consts::PI * t).sin(),
                start as f64 / 16. - descent * t,
            ));
        }
        paths.push(Branch {
            points,
            width: 0.28 + 0.24 * random(channel + 9) as f32,
        });
    }
    paths.push(Branch {
        points: trunk,
        width: 1.,
    });
    paths
}

fn bolt_strokes([r, g, b]: [u8; 3]) -> [(f32, f32, [u8; 4]); 3] {
    let color = [r, g, b, 255];
    let core = [
        r.saturating_add(45),
        g.saturating_add(45),
        b.saturating_add(45),
        255,
    ];
    [(5., 0.10, color), (2.2, 0.36, color), (1., 0.95, core)]
}

fn paint_bolt(
    weather: &Frame<'_, '_>,
    frame: DMat4,
    paths: &[Branch],
    settings: &Lightning,
    exposure: f32,
) {
    let paths = paths
        .iter()
        .map(|branch| {
            let clip = branch
                .points
                .iter()
                .map(|p| frame * p.extend(1.))
                .collect::<Vec<_>>();
            let mut lines: Vec<Vec<Pos2>> = vec![];
            for segment in clip.windows(2) {
                weather
                    .view
                    .weather_segments(segment[0], segment[1], |a, b| {
                        let Some([a, b]) = projected(a, b, weather.rect) else {
                            return;
                        };
                        if let Some(last) = lines.last_mut()
                            && last.last() == Some(&a)
                        {
                            last.push(b);
                        } else {
                            lines.push(vec![a, b]);
                        }
                    });
            }
            (branch.width, lines)
        })
        .collect::<Vec<_>>();
    for (width, opacity, rgb) in bolt_strokes(settings.color) {
        let tint = crate::scene::rgba(rgb, exposure * opacity);
        for (relative, lines) in &paths {
            let stroke = Stroke::new(
                width * relative * settings.width * weather.rect.height() / 1080.,
                tint,
            );
            for line in lines {
                weather.painter.add(egui::Shape::line(line.clone(), stroke));
            }
        }
    }
}

fn morphed_bolt(
    frame: &Frame<'_, '_>,
    anchor: LonLat,
    matrix: DMat4,
    paths: &[Branch],
    settings: &Lightning,
    exposure: f32,
) -> WeatherMesh {
    let mut mesh = WeatherMesh::default();
    let paths: Vec<_> = paths
        .iter()
        .map(|branch| {
            let points: Vec<_> = branch
                .points
                .iter()
                .map(|p| {
                    let location = crate::weather::offset_location(anchor, DVec2::new(p.x, p.z));
                    (
                        matrix * p.extend(1.),
                        p.y - frame.view.weather_morph_height(location),
                    )
                })
                .collect();
            (branch.width, points)
        })
        .collect();
    for (width, opacity, rgb) in bolt_strokes(settings.color) {
        let tint = crate::scene::rgba(rgb, exposure * opacity);
        for (relative, points) in &paths {
            let width = width * relative * settings.width * frame.rect.height() / 1080.;
            for pair in points.windows(2) {
                let [(a, a_margin), (b, b_margin)] = [pair[0], pair[1]];
                mesh.segment(
                    frame.view,
                    frame.rect,
                    [a, b],
                    [a_margin, b_margin],
                    width,
                    tint,
                );
            }
        }
    }
    mesh
}
// The first sample chooses an island in proportion to its area. Prefer an
// interior site on that same island so the boundary leaves room for forks.
// Changing bolt height or width must keep the strike at its saved location.
fn landing(field: &crate::weather::Field, seed: u32, index: usize) -> &crate::weather::Site {
    let site_for =
        |channel| &field.sites[(unit(seed, index, channel) * field.sites.len() as f64) as usize];
    let mut site = site_for(12);
    for channel in 13..37 {
        if site.edge_ratio >= 0.13 {
            break;
        }
        let candidate = site_for(channel);
        if candidate.part == site.part && candidate.edge_ratio > site.edge_ratio {
            site = candidate;
        }
    }
    site
}
pub fn paint(
    frame: &Frame<'_, '_>,
    region: &Region,
    cache: &mut Cache,
) -> Result<(), &'static str> {
    let Some(l) = &region.lightning else {
        return Ok(());
    };
    let elapsed = frame.time - frame.clock[0];
    let alpha =
        l.opacity * fade(l.fade_in, elapsed) * fade(l.fade_out, frame.clock[1] - frame.time);
    if alpha <= 0. {
        return Ok(());
    }
    let strike = l.strike(elapsed);
    if strike.is_none() && !l.outline {
        return Ok(());
    }
    let field = cache.field(region, l.seed)?;
    if let Some(strike) = strike {
        let exposure = alpha * l.brightness * strike.power;
        if l.flash > 0. && exposure > 0. {
            let [r, g, b] = l.flash_color;
            field.paint_ground(
                frame.painter,
                crate::scene::rgba([r, g, b, 255], exposure * l.flash),
                l.softness,
                frame.view,
                frame.rect,
                frame.globe_clip(),
            );
        }
        if l.bolt && exposure > 0. {
            let site = landing(field, l.seed, strike.index);
            let format = weather_gpu::format(frame)
                .filter(|_| frame.view.is_morphed_globe() || frame.depth.has_relief(frame.view));
            let placement = if format.is_some() {
                frame.view.raised_weather_to_clip(site.anchor)
            } else {
                frame.view.weather_to_clip(site.anchor)
            };
            if let Some(placement) = placement {
                let paths = bolt_paths(l.seed, strike.index, l.height as f64, site.edge_m as f64);
                if let Some(format) = format {
                    let mesh = morphed_bolt(frame, site.anchor, placement, &paths, l, exposure);
                    weather_gpu::paint(
                        frame,
                        format,
                        weather_gpu::Atlas::Solid,
                        weather_gpu::white(),
                        mesh,
                    )?;
                } else {
                    paint_bolt(frame, placement, &paths, l, exposure);
                }
            }
        }
    }
    if l.outline {
        let mut mesh = egui::Mesh::default();
        let [r, g, b] = l.color;
        field.outline(
            &mut mesh,
            crate::scene::rgba([r, g, b, 255], alpha),
            frame.view,
            frame.rect,
            frame.globe_clip(),
        );
        if !mesh.indices.is_empty() {
            frame.painter.add(mesh);
        }
    }
    Ok(())
}
#[cfg(test)]
#[path = "lightning_tests.rs"]
mod tests;
