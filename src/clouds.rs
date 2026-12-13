//! Seeded patches of cloud above a geographic footprint. Each patch moves in
//! metres along the wind bearing. Its shadow projects along the project sun.
use crate::geo::{LonLat, View, to_world};
use crate::globe_region::{GlobeClip, SurfaceVertex};
use crate::model3d::Sun;
use crate::project::Region;
use crate::weather::{Cache, Field, Frame, Site, fade, offset_location as moved, unit};
use eframe::egui::{self, Color32, Mesh, Pos2, Rect, TextureId, epaint::Vertex};
use glam::{DVec2, DVec4};
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

use crate::weather_gpu as gpu;

const MAX_CLOUDS: usize = 96;
const SUBDIV: usize = 6;
#[derive(Debug, Default, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum Form {
    Wisps,
    #[default]
    Cumulus,
    Storm,
}
impl Form {
    fn title(self) -> &'static str {
        match self {
            Self::Wisps => "Wisps",
            Self::Cumulus => "Cumulus",
            Self::Storm => "Storm",
        }
    }
    fn row(self) -> usize {
        match self {
            Self::Wisps => 0,
            Self::Cumulus => 1,
            Self::Storm => 2,
        }
    }
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Clouds {
    pub form: Form,
    pub seed: u32,
    pub count: usize,
    pub altitude: f32,
    pub size: f32,
    pub speed: f32,
    pub direction: f32,
    pub density: f32,
    pub color: [u8; 3],
    pub shadow: f32,
    pub flashes: f32,
    pub interval: f32,
    pub softness: f32,
    pub opacity: f32,
    pub fade_in: f32,
    pub fade_out: f32,
    pub outline: bool,
    pub handles: bool,
}
impl Default for Clouds {
    fn default() -> Self {
        Self {
            form: Form::Cumulus,
            seed: 1,
            count: 19,
            altitude: 260.,
            size: 780.,
            speed: 18.,
            direction: 75.,
            density: 0.86,
            color: [248, 250, 255],
            shadow: 0.30,
            flashes: 0.,
            interval: 3.5,
            softness: 0.15,
            opacity: 1.,
            fade_in: 0.35,
            fade_out: 0.45,
            outline: false,
            handles: true,
        }
    }
}
impl Clouds {
    pub fn for_area(seed: u32, radius: f64) -> Self {
        let mut c = Self {
            seed,
            ..Default::default()
        };
        c.preset(Form::Cumulus, radius);
        c
    }
    pub(crate) fn preset(&mut self, form: Form, radius: f64) {
        let (count, height, size, speed, density, color, shadow, flashes, interval) = match form {
            Form::Wisps => (14, 0.45, 1.0, 0.035, 0.55, [235, 244, 255], 0.12, 0., 4.),
            Form::Cumulus => (19, 0.26, 0.78, 0.018, 0.86, [248, 250, 255], 0.30, 0., 3.5),
            Form::Storm => (34, 0.19, 1.1, 0.027, 1., [145, 158, 183], 0.55, 0.95, 1.8),
        };
        self.form = form;
        self.count = count;
        self.altitude = (radius * height) as f32;
        self.size = (radius * size) as f32;
        self.speed = (radius * speed) as f32;
        self.density = density;
        self.color = color;
        self.shadow = shadow;
        self.flashes = flashes;
        self.interval = interval;
        self.normalize();
    }
    pub fn normalize(&mut self) {
        let defaults = Self::default();
        self.count = self.count.clamp(1, MAX_CLOUDS);
        macro_rules! bound {
            ($field:ident,$lo:expr,$hi:expr) => {
                self.$field = if self.$field.is_finite() {
                    self.$field.clamp($lo, $hi)
                } else {
                    defaults.$field
                };
            };
        }
        bound!(altitude, 0., 100_000.);
        bound!(size, 0.2, 200_000.);
        bound!(speed, 0., 2500.);
        bound!(direction, 0., 360.);
        bound!(density, 0., 1.);
        bound!(shadow, 0., 1.);
        bound!(flashes, 0., 1.);
        bound!(interval, 0.65, 30.);
        bound!(softness, 0., 1.);
        bound!(opacity, 0., 1.);
        bound!(fade_in, 0., 30.);
        bound!(fade_out, 0., 30.);
    }
    pub fn inspector(&mut self, ui: &mut egui::Ui, radius: f64) {
        ui.horizontal(|ui| {
            for form in [Form::Wisps, Form::Cumulus, Form::Storm] {
                if ui
                    .selectable_label(form == self.form, form.title())
                    .clicked()
                {
                    self.preset(form, radius);
                }
            }
        });
        crate::theme::labeled(ui, "Seed", |ui| {
            ui.add(egui::DragValue::new(&mut self.seed))
        });
        crate::theme::labeled(ui, "Cloud count", |ui| {
            ui.add(egui::Slider::new(&mut self.count, 1..=MAX_CLOUDS))
        });
        crate::theme::labeled(ui, "Base altitude (m)", |ui| {
            ui.add(egui::Slider::new(&mut self.altitude, 0.0..=100_000.).logarithmic(true))
        });
        crate::theme::labeled(ui, "Cloud size (m)", |ui| {
            ui.add(egui::Slider::new(&mut self.size, 0.2..=200_000.).logarithmic(true))
        });
        crate::theme::labeled(ui, "Drift speed (m/s)", |ui| {
            ui.add(egui::Slider::new(&mut self.speed, 0.0..=2500.).logarithmic(true))
        });
        crate::theme::labeled(ui, "Drift bearing (°)", |ui| {
            ui.add(egui::Slider::new(&mut self.direction, 0.0..=360.))
        });
        crate::theme::labeled(ui, "Density", |ui| {
            ui.add(egui::Slider::new(&mut self.density, 0.0..=1.))
        });
        ui.horizontal(|ui| {
            crate::theme::colour_button_srgb(ui, &mut self.color);
            ui.label("Cloud colour");
        });
        crate::theme::labeled(ui, "Ground shadow", |ui| {
            ui.add(egui::Slider::new(&mut self.shadow, 0.0..=1.))
        })
        .on_hover_text("Direction and length follow the sun in Map settings.");
        crate::theme::labeled(ui, "Internal flashes", |ui| {
            ui.add(egui::Slider::new(&mut self.flashes, 0.0..=1.))
        });
        crate::theme::labeled(ui, "Flash interval (s)", |ui| {
            ui.add_enabled(
                self.flashes > 0.,
                egui::Slider::new(&mut self.interval, 0.65..=30.).logarithmic(true),
            )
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
    fn sample(&self, index: usize, site: &Site, elapsed: f32) -> Sample {
        let random = |k| unit(self.seed, index, k);
        let radius =
            (self.size as f64 * 0.5 * (0.73 + 0.44 * random(42))).min(0.72 * site.edge_m as f64);
        let reach = (0.98 * site.edge_m as f64 - radius).max(0.);
        let bearing = (self.direction as f64).to_radians();
        let along = DVec2::new(bearing.sin(), -bearing.cos());
        let phase = (site.phase as f64
            + self.speed as f64 * elapsed as f64 / (2. * reach).max(1e-8))
        .rem_euclid(1.);
        let offset = along * ((2. * phase - 1.) * reach);
        let edge = if self.softness > 0. {
            (site.edge_ratio / (self.softness * 0.32)).min(1.)
        } else {
            1.
        };
        // Fade at the ends of each run, so wrapping cannot teleport an opaque cloud.
        let life = (phase.min(1. - phase) * 12.).min(1.) as f32;
        let rotation = if self.form == Form::Wisps {
            bearing - std::f64::consts::FRAC_PI_2 + (random(44) - 0.5) * 0.5
        } else {
            random(44) * std::f64::consts::TAU
        };
        Sample {
            offset,
            radius,
            altitude: self.altitude as f64,
            rotation,
            aspect: 0.44 + 0.12 * random(45),
            alpha: edge * life,
            variant: (random(46) * 4.) as usize,
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
struct Sample {
    offset: DVec2,
    radius: f64,
    altitude: f64,
    rotation: f64,
    aspect: f64,
    alpha: f32,
    variant: usize,
}

fn site_for(field: &Field, seed: u32, index: usize) -> &Site {
    // Preserve the sampled island as we look for room for its shape and drift.
    let mut best = &field.sites[index];
    for n in 0..8 {
        if best.edge_ratio > 0.15 {
            break;
        }
        let candidate =
            &field.sites[(unit(seed, index, 50 + n) * field.sites.len() as f64) as usize];
        if candidate.part == best.part && candidate.edge_ratio > best.edge_ratio {
            best = candidate;
        }
    }
    best
}
fn shadow_direction(sun: Sun) -> DVec2 {
    let bearing = (sun.azimuth as f64).to_radians();
    let length = (sun.elevation as f64)
        .clamp(1., 90.)
        .to_radians()
        .tan()
        .recip()
        * sun.shadow_stretch as f64;
    if length.is_finite() && bearing.is_finite() {
        DVec2::new(-bearing.sin(), bearing.cos()) * length
    } else {
        DVec2::ZERO
    }
}
pub(crate) fn atlas_image() -> Result<&'static egui::ColorImage, &'static str> {
    static ATLAS: OnceLock<Result<egui::ColorImage, &'static str>> = OnceLock::new();
    ATLAS
        .get_or_init(|| crate::weather::atlas_image(include_bytes!("../assets/clouds.png")))
        .as_ref()
        .map_err(|e| *e)
}

pub(crate) fn texture(cache: &mut Cache, ctx: &egui::Context) -> Result<TextureId, &'static str> {
    if let Some(atlas) = &cache.cloud_atlas {
        return Ok(atlas.id());
    }
    let atlas = ctx.load_texture(
        "Clouds",
        atlas_image()?.clone(),
        egui::TextureOptions::LINEAR,
    );
    let id = atlas.id();
    cache.cloud_atlas = Some(atlas);
    Ok(id)
}

struct Patch {
    center: LonLat,
    sample: Sample,
    flash: f32,
    depth: f64,
}
#[derive(Clone, Copy)]
enum Pass {
    Shadow,
    Body,
    Flash,
}

#[derive(Clone, Copy)]
struct Corner {
    clip: DVec4,
    uv: Pos2,
    gain: f32,
}
impl Corner {
    fn lerp(self, b: Self, t: f64) -> Self {
        Self {
            clip: self.clip.lerp(b.clip, t),
            uv: self.uv.lerp(b.uv, t as f32),
            gain: self.gain + (b.gain - self.gain) * t as f32,
        }
    }
    fn vertex(self, rect: Rect, color: Color32) -> Vertex {
        let v = self.clip;
        Vertex {
            pos: rect.min
                + egui::vec2(
                    ((v.x / v.w + 1.) * 0.5) as f32 * rect.width(),
                    ((1. - v.y / v.w) * 0.5) as f32 * rect.height(),
                ),
            uv: self.uv,
            color: color.gamma_multiply(self.gain),
        }
    }
}
fn clipped_triangle(mesh: &mut Mesh, triangle: [Corner; 3], rect: Rect, color: Color32) {
    let mut polygon = triangle.to_vec();
    for far in [false, true] {
        let distance = |p: Corner| if far { p.clip.w - p.clip.z } else { p.clip.z };
        let mut out = Vec::with_capacity(5);
        let Some(mut a) = polygon.last().copied() else {
            return;
        };
        for &b in &polygon {
            let (da, db) = (distance(a), distance(b));
            if (da >= 0.) != (db >= 0.) {
                out.push(a.lerp(b, da / (da - db)));
            }
            if db >= 0. {
                out.push(b);
            }
            a = b;
        }
        polygon = out;
    }
    if polygon.len() < 3 || polygon.iter().any(|p| p.clip.w <= 0.) {
        return;
    }
    let start = mesh.vertices.len() as u32;
    for p in polygon {
        mesh.vertices.push(p.vertex(rect, color));
    }
    for i in start + 2..mesh.vertices.len() as u32 {
        mesh.add_triangle(start, i - 1, i);
    }
}
struct Drawing<'a> {
    settings: &'a Clouds,
    view: &'a View,
    rect: Rect,
    shadow: DVec2,
    alpha: f32,
}
const GRID_LEN: usize = (SUBDIV + 1) * (SUBDIV + 1);

struct GridVertex {
    horizontal: DVec2,
    height: f64,
    uv: Pos2,
    gain: f32,
}

struct PatchGrid {
    anchor: LonLat,
    points: [GridVertex; GRID_LEN],
    tint: Color32,
}

fn triangles() -> impl Iterator<Item = [usize; 3]> {
    (0..SUBDIV).flat_map(|row| {
        (0..SUBDIV).flat_map(move |col| {
            let a = row * (SUBDIV + 1) + col;
            let b = a + SUBDIV + 1;
            [[a, a + 1, b], [b, a + 1, b + 1]]
        })
    })
}

impl Drawing<'_> {
    fn grid(&self, p: &Patch, pass: Pass) -> PatchGrid {
        let s = &p.sample;
        let sun = if matches!(pass, Pass::Shadow) {
            self.shadow
        } else {
            DVec2::ZERO
        };
        let anchor = if matches!(pass, Pass::Shadow) {
            moved(p.center, sun * s.altitude)
        } else {
            p.center
        };
        let (sin, cos) = s.rotation.sin_cos();
        let x_axis = DVec2::new(cos, sin) * (s.radius * 0.82);
        let y_axis = DVec2::new(-sin, cos) * (s.radius * s.aspect);
        let opacity = self.alpha * s.alpha * self.settings.density;
        let tint = match pass {
            Pass::Shadow => crate::scene::rgba([8, 14, 30, 255], opacity * self.settings.shadow),
            Pass::Body => {
                let [r, g, b] = self.settings.color;
                crate::scene::rgba([r, g, b, 255], opacity)
            }
            Pass::Flash => {
                Color32::from_rgb_additive(220, 212, 255).gamma_multiply(opacity * p.flash)
            }
        };
        let points = std::array::from_fn(|i| {
            let u = (i % (SUBDIV + 1)) as f64 / SUBDIV as f64;
            let v = (i / (SUBDIV + 1)) as f64 / SUBDIV as f64;
            let (x, y) = (2. * u - 1., 2. * v - 1.);
            let dome = (1. - x * x - y * y).max(0.)
                * s.radius
                * match self.settings.form {
                    Form::Wisps => 0.06,
                    Form::Cumulus => 0.33,
                    Form::Storm => 0.24,
                };
            GridVertex {
                horizontal: x_axis * x + y_axis * y + sun * dome,
                height: if matches!(pass, Pass::Shadow) {
                    0.
                } else {
                    s.altitude + dome
                },
                uv: egui::pos2(
                    (s.variant as f32 + u as f32) / 4.,
                    (self.settings.form.row() as f32 + v as f32) / 3.,
                ),
                gain: if matches!(pass, Pass::Flash) {
                    (-3. * ((x - 0.15).powi(2) + (y + 0.1).powi(2))).exp() as f32
                } else {
                    1.
                },
            }
        });
        PatchGrid {
            anchor,
            points,
            tint,
        }
    }

    fn patch(&self, mesh: &mut Mesh, p: &Patch, pass: Pass) {
        let PatchGrid {
            anchor,
            points,
            tint,
        } = self.grid(p, pass);
        let globe = self.view.globe_factor() > 0.;
        let flat = self.view.model_to_clip(anchor);
        let corners: [Option<Corner>; GRID_LEN] = points.map(|point| {
            let clip = if globe {
                self.view.model_to_clip(moved(anchor, point.horizontal))?
                    * DVec4::new(0., point.height, 0., 1.)
            } else {
                flat? * DVec4::new(point.horizontal.x, point.height, point.horizontal.y, 1.)
            };
            Some(Corner {
                clip,
                uv: point.uv,
                gain: point.gain,
            })
        });
        let indices = corners.map(|corner| {
            let c = corner?;
            if c.clip.w <= 0. || c.clip.z < 0. || c.clip.z > c.clip.w {
                return None;
            }
            let i = mesh.vertices.len() as u32;
            mesh.vertices.push(c.vertex(self.rect, tint));
            Some(i)
        });
        for [i, j, k] in triangles() {
            if let [Some(a), Some(b), Some(c)] = [indices[i], indices[j], indices[k]] {
                mesh.add_triangle(a, b, c);
            } else if let [Some(a), Some(b), Some(c)] = [corners[i], corners[j], corners[k]] {
                if [a, b, c].iter().all(|p| p.clip.z < 0.)
                    || [a, b, c].iter().all(|p| p.clip.z > p.clip.w)
                {
                    continue;
                }
                clipped_triangle(mesh, [a, b, c], self.rect, tint);
            }
        }
    }

    fn raised_patch(&self, mesh: &mut gpu::WeatherMesh, p: &Patch, pass: Pass) {
        let PatchGrid {
            anchor,
            points,
            tint,
        } = self.grid(p, pass);
        let indices = points.map(|point| {
            let location = moved(anchor, point.horizontal);
            let local = self.view.raised_weather_to_clip(location)?;
            let clip = local * DVec4::new(0., point.height, 0., 1.);
            if !clip.is_finite() {
                return None;
            }
            let i = mesh.vertices.len() as u32;
            mesh.vertices.push(
                gpu::Vertex::at_clip(self.view, clip, point.uv, tint.gamma_multiply(point.gain))
                    .with_morph_height(
                        self.view,
                        self.view.weather_morph_height(location),
                        point.height,
                    ),
            );
            Some(i)
        });
        for [a, b, c] in triangles() {
            if let [Some(a), Some(b), Some(c)] = [indices[a], indices[b], indices[c]] {
                mesh.indices.extend([a, b, c]);
            }
        }
    }

    fn ground_shadow(&self, mesh: &mut Mesh, globe: &GlobeClip<'_>, p: &Patch) {
        let PatchGrid {
            anchor,
            points,
            tint,
        } = self.grid(p, Pass::Shadow);
        let world = points
            .each_ref()
            .map(|point| to_world(moved(anchor, point.horizontal)));
        for triangle in triangles() {
            let [a, b, c] = triangle.map(|i| DVec2::from(world[i]));
            let x = b - a;
            let y = c - a;
            let area = x.perp_dot(y);
            if area == 0. || !area.is_finite() {
                continue;
            }
            let [uv_a, uv_b, uv_c] = triangle.map(|i| points[i].uv);
            let project = |v: &SurfaceVertex| {
                let delta = DVec2::from(v.world) - a;
                let (s, t) = (delta.perp_dot(y) / area, x.perp_dot(delta) / area);
                Some(Vertex {
                    pos: Pos2::from(self.view.clip_to_screen(v.clip)?) + self.rect.min.to_vec2(),
                    uv: uv_a + (uv_b - uv_a) * s as f32 + (uv_c - uv_a) * t as f32,
                    color: tint,
                })
            };
            globe.surface_triangle(triangle.map(|i| world[i]), |vertices, indices| {
                let base = mesh.vertices.len();
                for vertex in vertices {
                    if let Some(vertex) = project(vertex) {
                        mesh.vertices.push(vertex);
                    } else {
                        mesh.vertices.truncate(base);
                        return;
                    }
                }
                mesh.indices
                    .extend(indices.iter().map(|i| (base + i) as u32));
            });
        }
    }
}
pub fn paint(
    frame: &Frame<'_, '_>,
    region: &Region,
    cache: &mut Cache,
) -> Result<(), &'static str> {
    let Some(c) = &region.clouds else {
        return Ok(());
    };
    let elapsed = frame.time - frame.clock[0];
    let alpha =
        c.opacity * fade(c.fade_in, elapsed) * fade(c.fade_out, frame.clock[1] - frame.time);
    if alpha <= 0. || (c.density <= 0. && !c.outline) {
        return Ok(());
    }
    // Validate the atlas before either renderer prepares GPU resources.
    let atlas = atlas_image()?;
    let depth_format = gpu::format(frame);
    let id = if c.shadow > 0. || depth_format.is_none() {
        texture(cache, frame.painter.ctx())?
    } else {
        TextureId::default()
    };
    let field = cache.field(region, c.seed)?;
    let count = c.count.clamp(1, MAX_CLOUDS);
    let flash = if c.flashes > 0. {
        crate::lightning::scheduled_strike(c.seed, c.interval, true, elapsed).map(|s| {
            (
                (unit(c.seed, s.index, 67) * count as f64) as usize,
                s.power * c.flashes,
            )
        })
    } else {
        None
    };
    let mut patches = Vec::with_capacity(count);
    if c.density > 0. {
        for i in 0..count {
            let site = site_for(field, c.seed, i);
            let sample = c.sample(i, site, elapsed);
            if sample.alpha <= 0.001 || sample.radius <= 0. {
                continue;
            }
            let center = moved(site.anchor, sample.offset);
            let depth = if depth_format.is_some() {
                frame.view.raised_weather_to_clip(center)
            } else {
                frame.view.weather_to_clip(center)
            }
            .map_or(f64::INFINITY, |m| {
                (m * DVec4::new(0., sample.altitude, 0., 1.)).w
            });
            patches.push(Patch {
                center,
                sample,
                flash: flash.filter(|(idx, _)| *idx == i).map_or(0., |(_, p)| p),
                depth,
            });
        }
    }
    patches.sort_by(|a, b| b.depth.total_cmp(&a.depth));
    let drawing = Drawing {
        settings: c,
        view: frame.view,
        rect: frame.rect,
        shadow: shadow_direction(frame.sun),
        alpha,
    };
    let mut mesh = Mesh::with_texture(id);
    if c.shadow > 0. {
        let globe = frame.globe_clip();
        for p in &patches {
            if let Some(globe) = globe {
                drawing.ground_shadow(&mut mesh, globe, p);
            } else {
                drawing.patch(&mut mesh, p, Pass::Shadow);
            }
        }
    }
    if let Some(format) = depth_format {
        if !mesh.indices.is_empty() {
            frame.painter.add(mesh);
        }
        let mut cloud = gpu::WeatherMesh::default();
        for p in &patches {
            drawing.raised_patch(&mut cloud, p, Pass::Body);
            if p.flash > 0. {
                drawing.raised_patch(&mut cloud, p, Pass::Flash);
            }
        }
        gpu::paint(frame, format, gpu::Atlas::Cloud, atlas, cloud)?;
    } else {
        for p in &patches {
            drawing.patch(&mut mesh, p, Pass::Body);
            if p.flash > 0. {
                drawing.patch(&mut mesh, p, Pass::Flash);
            }
        }
        if !mesh.indices.is_empty() {
            frame.painter.add(mesh);
        }
    }
    if c.outline {
        let mut outline = Mesh::default();
        let [r, g, b] = c.color;
        field.outline(
            &mut outline,
            crate::scene::rgba([r, g, b, 255], alpha),
            frame.view,
            frame.rect,
            frame.globe_clip(),
        );
        frame.painter.add(outline);
    }
    Ok(())
}
#[cfg(test)]
#[path = "cloud_tests.rs"]
mod tests;
