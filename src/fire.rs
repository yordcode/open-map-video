//! Seeded fire clusters placed on geographic sites. Screen sizes use a 1080-pixel reference height.
use crate::{
    geo::{LonLat, to_world},
    globe_region::GlobeClip,
    project::Region,
    weather::{Cache, Frame, fade, unit},
    weather_gpu,
};
use eframe::egui::{self, Color32, Mesh, Pos2, Rect, Vec2, epaint::Vertex};
use glam::{DMat4, DVec2, DVec3, DVec4};
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;
const FIRE_ATLAS: &[u8] = include_bytes!("../assets/fire.png");
fn atlas_image() -> Result<&'static egui::ColorImage, &'static str> {
    static ATLAS: OnceLock<Result<egui::ColorImage, &'static str>> = OnceLock::new();
    ATLAS
        .get_or_init(|| crate::weather::atlas_image(FIRE_ATLAS))
        .as_ref()
        .map_err(|e| *e)
}

const MAX_CLUSTERS: usize = 128;
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Fire {
    pub seed: u32,
    pub intensity: f32,
    pub clusters: usize,
    pub height: f32,
    pub width: f32,
    pub screen_size: bool,
    pub screen_height: f32,
    pub wind: f32,
    pub bearing: f32,
    pub speed: f32,
    pub embers: f32,
    pub core: [u8; 3],
    pub softness: f32,
    pub opacity: f32,
    pub fade_in: f32,
    pub fade_out: f32,
    pub outline: bool,
    pub handles: bool,
}
impl Default for Fire {
    fn default() -> Self {
        Self {
            seed: 1,
            intensity: 0.85,
            clusters: 18,
            height: 130.,
            width: 0.85,
            screen_size: false,
            screen_height: 68.,
            wind: 0.20,
            bearing: 75.,
            speed: 1.,
            embers: 0.55,
            core: [255, 224, 125],
            softness: 0.,
            opacity: 1.,
            fade_in: 0.3,
            fade_out: 0.35,
            outline: false,
            handles: true,
        }
    }
}
impl Fire {
    pub fn for_area(seed: u32, radius: f64) -> Self {
        Self {
            seed,
            height: (radius * 0.32).clamp(0.1, 100_000.) as f32,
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
        self.clusters = self.clusters.clamp(1, MAX_CLUSTERS);
        bound!(intensity, 0., 1.);
        bound!(height, 0.1, 100_000.);
        bound!(width, 0.1, 3.);
        bound!(screen_height, 1., 600.);
        bound!(wind, 0., 2.);
        bound!(bearing, 0., 360.);
        bound!(speed, 0., 6.);
        bound!(embers, 0., 1.);
        bound!(softness, 0., 1.);
        bound!(opacity, 0., 1.);
        bound!(fade_in, 0., 30.);
        bound!(fade_out, 0., 30.);
    }
    pub fn inspector(&mut self, ui: &mut egui::Ui) {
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
        slider!(clusters, 1..=MAX_CLUSTERS, "Cluster count");
        ui.checkbox(&mut self.screen_size, "Keep screen size");
        if self.screen_size {
            slider!(screen_height, 1.0..=600.0, "Height at 1080p (px)");
        } else {
            crate::theme::labeled(ui, "Cluster height (m)", |ui| {
                ui.add(egui::Slider::new(&mut self.height, 0.1..=100_000.).logarithmic(true))
            });
        }
        slider!(width, 0.1..=3.0, "Cluster width (×)");
        slider!(embers, 0.0..=1.0, "Embers");
        slider!(wind, 0.0..=2.0, "Wind strength");
        slider!(bearing, 0.0..=360.0, "Wind bearing (°)");
        slider!(speed, 0.0..=6.0, "Animation speed (×)");
        ui.horizontal(|ui| {
            crate::theme::colour_button_srgb(ui, &mut self.core);
            ui.label("Core colour");
        });
        slider!(opacity, 0.0..=1.0, "Opacity");
        slider!(fade_in, 0.0..=30.0, "Fade in (s)");
        slider!(fade_out, 0.0..=30.0, "Fade out (s)");
        slider!(softness, 0.0..=1.0, "Soft edge");
        ui.checkbox(&mut self.outline, "Show outline in video");
        ui.checkbox(&mut self.handles, "Show editing handles");
    }
}
#[derive(Clone, Copy)]
struct Cluster {
    root: Pos2,
    depth: f64,
    size: f32,
    wind: Vec2,
    metres_per_pixel: f64,
}
impl Cluster {
    fn project(s: &Fire, m: DMat4, rect: Rect, variation: f32) -> Option<Self> {
        let clip = m.w_axis;
        if clip.w <= 0. || clip.z < 0. || clip.z > clip.w {
            return None;
        }
        let direction = |v: DVec4| {
            egui::vec2(
                ((v.x - clip.x / clip.w * v.w) / clip.w * 0.5) as f32 * rect.width(),
                ((clip.y / clip.w * v.w - v.y) / clip.w * 0.5) as f32 * rect.height(),
            )
        };
        let scale = [m.x_axis, m.y_axis, m.z_axis]
            .into_iter()
            .map(|a| direction(a).length_sq())
            .sum::<f32>()
            .sqrt()
            * std::f32::consts::FRAC_1_SQRT_2;
        if scale <= 0. || !scale.is_finite() {
            return None;
        }
        let size = (if s.screen_size {
            s.screen_height * rect.height() / 1080.
        } else {
            s.height * scale
        }) * variation;
        let (east, north) = (s.bearing as f64).to_radians().sin_cos();
        let wind = direction(m * DVec3::new(east, 0., -north).extend(0.)) / scale * size * s.wind;
        let root = rect.min
            + egui::vec2(
                ((clip.x / clip.w + 1.) * 0.5) as f32 * rect.width(),
                ((1. - clip.y / clip.w) * 0.5) as f32 * rect.height(),
            );
        Some(Self {
            root,
            depth: clip.w,
            size,
            wind,
            metres_per_pixel: f64::from(scale).recip(),
        })
    }
    fn flames(
        self,
        s: &Fire,
        index: usize,
        time: f64,
        alpha: f32,
        mut emit: impl FnMut(&Flame, bool, Color32),
    ) {
        let phase = unit(s.seed, index, 25);
        let cycle = time * (0.75 + 0.45 * unit(s.seed, index, 26)) + phase;
        let flicker = (cycle * std::f64::consts::TAU).sin() as f32;
        for (n, offset) in [-0.31, 0.33, 0.].into_iter().enumerate() {
            let main = n == 2;
            let root = self.root
                + egui::vec2(
                    offset * s.width,
                    if main {
                        0.04
                    } else {
                        -0.02 - 0.08 * unit(s.seed, index, 34 + n as u32) as f32
                    },
                ) * self.size;
            let height = self.size
                * (if main {
                    1.
                } else {
                    0.60 + 0.18 * unit(s.seed, index, 29 + n as u32) as f32
                })
                * (0.60 + 0.40 * s.intensity)
                * (1. + 0.06 * flicker);
            let width = height * s.width * 0.47;
            let frame = ((cycle + 0.37 * n as f64).rem_euclid(1.) * 32.) as usize;
            let wind = self.wind * if main { 1. } else { 0.65 };
            let flame = Flame {
                root,
                wind,
                height,
                width,
                frame,
                flip: (index + n) % 2 == 1,
            };
            emit(&flame, false, Color32::WHITE.gamma_multiply(alpha));
            let [r, g, b] = s.core;
            emit(&flame, true, crate::scene::rgba([r, g, b, 255], alpha));
        }
    }
    fn glow(self, mesh: &mut Mesh, s: &Fire, alpha: f32) {
        let base = mesh.vertices.len() as u32;
        mesh.colored_vertex(
            self.root,
            Color32::from_rgb_additive(152, 45, 8).gamma_multiply(alpha * 0.7),
        );
        for i in 0..=20 {
            let (y, x) = (i as f32 * std::f32::consts::TAU / 20.).sin_cos();
            mesh.colored_vertex(
                self.root + egui::vec2(x * s.width * 0.88, y * 0.25) * self.size,
                Color32::TRANSPARENT,
            );
            if i > 0 {
                mesh.add_triangle(base, base + i, base + i + 1);
            }
        }
    }

    fn ground_glow(
        self,
        mesh: &mut Mesh,
        globe: &GlobeClip<'_>,
        frame: &Frame<'_, '_>,
        anchor: LonLat,
        width: f32,
        alpha: f32,
    ) {
        let center = DVec2::from(to_world(anchor));
        let radius = f64::from(self.size) * self.metres_per_pixel / crate::weather::metres(center);
        let radii = DVec2::new(f64::from(width) * 0.88, 0.25) * radius;
        let color = Color32::from_rgb_additive(152, 45, 8).gamma_multiply(alpha * 0.7);
        let rim = |i| {
            let (y, x) = (i as f64 * std::f64::consts::TAU / 20.).sin_cos();
            radii * DVec2::new(x, y)
        };
        for i in 0..20 {
            let a = rim(i);
            let b = rim(i + 1);
            let area = a.perp_dot(b);
            if area <= 0. || !area.is_finite() {
                continue;
            }
            let triangle = [center, center + a, center + b].map(|p| p.to_array());
            globe.surface_triangle(triangle, |vertices, indices| {
                let base = mesh.vertices.len();
                for vertex in vertices {
                    let Some(p) = frame.view.clip_to_screen(vertex.clip) else {
                        mesh.vertices.truncate(base);
                        return;
                    };
                    let offset = DVec2::from(vertex.world) - center;
                    let weight = 1. - (offset.perp_dot(b) + a.perp_dot(offset)) / area;
                    mesh.colored_vertex(
                        Pos2::from(p) + frame.rect.min.to_vec2(),
                        color.gamma_multiply(weight.clamp(0., 1.) as f32),
                    );
                }
                mesh.indices
                    .extend(indices.iter().map(|i| (base + i) as u32));
            });
        }
    }
    fn sparks(self, s: &Fire, index: usize, time: f64, alpha: f32, mut emit: impl FnMut(Ember)) {
        let count = (s.embers * 12.).round() as usize;
        for n in 0..count {
            let id = index * 12 + n;
            let z = (unit(s.seed, id, 70) + time * (0.5 + unit(s.seed, id, 71) * 0.55))
                .rem_euclid(1.) as f32;
            let spread = (unit(s.seed, id, 72) as f32 - 0.5) * s.width * (0.7 + z);
            let x = spread + 0.08 * (z * 8. + unit(s.seed, id, 73) as f32 * 6.).sin();
            let rise = z * (1.2 + 0.65 * unit(s.seed, id, 74) as f32) * self.size;
            let wind = self.wind * z * 1.6;
            let [r, g, b] = s.core;
            emit(Ember {
                pos: self.root + wind + egui::vec2(x * self.size, -rise),
                rise,
                wind,
                tail: egui::vec2(0., self.size * 0.055),
                trailing_wind: -self.wind * 0.038,
                width: (self.size * 0.018).max(0.3),
                color: crate::scene::rgba([r, g, b, 255], alpha * fade(0.08, z) * (1. - z)),
            });
        }
    }
}
struct Ember {
    pos: Pos2,
    rise: f32,
    wind: Vec2,
    tail: Vec2,
    trailing_wind: Vec2,
    width: f32,
    color: Color32,
}

struct Flame {
    root: Pos2,
    wind: Vec2,
    height: f32,
    width: f32,
    frame: usize,
    flip: bool,
}
impl Flame {
    fn samples(&self, core: bool, color: Color32) -> [(Vertex, f32, Vec2); 10] {
        // Bend the sprite with height so the base stays anchored in wind.
        std::array::from_fn(|i| {
            let row = i / 2;
            let side = i % 2;
            let z = row as f32 / 4.;
            let rise = z * self.height;
            let wind = self.wind * z * z;
            let center = self.root + egui::vec2(0., -rise) + wind;
            let u = if self.flip { 1 - side } else { side };
            let uv = egui::pos2(
                ((self.frame % 8) as f32 + u as f32) / 8.,
                ((self.frame / 8 + if core { 4 } else { 0 }) as f32 + 1. - z) / 8.,
            );
            (
                Vertex {
                    pos: center + egui::vec2((2. * side as f32 - 1.) * self.width, 0.),
                    uv,
                    color,
                },
                rise,
                wind,
            )
        })
    }

    fn indices(base: u32) -> impl Iterator<Item = u32> {
        (1..=4).flat_map(move |row| {
            let k = base + row * 2;
            [k - 2, k - 1, k, k, k - 1, k + 1]
        })
    }

    fn append(&self, mesh: &mut Mesh, core: bool, color: Color32) {
        let base = mesh.vertices.len() as u32;
        mesh.vertices
            .extend(self.samples(core, color).map(|(v, ..)| v));
        mesh.indices.extend(Self::indices(base));
    }
}

struct GlobeFire<'a, 'view> {
    frame: &'a Frame<'a, 'view>,
    matrix: DMat4,
    root: Pos2,
    up: Vec2,
    metres_per_pixel: f64,
    required_height: f64,
}
impl<'a, 'view> GlobeFire<'a, 'view> {
    fn new(frame: &'a Frame<'a, 'view>, cluster: Cluster, matrix: DMat4, anchor: LonLat) -> Self {
        let clip = matrix.w_axis;
        let up = matrix.y_axis;
        let direction = egui::vec2(
            ((up.x - clip.x / clip.w * up.w) * f64::from(frame.rect.width())) as f32,
            ((clip.y / clip.w * up.w - up.y) * f64::from(frame.rect.height())) as f32,
        );
        let up = if direction.length_sq() > 1e-12 && frame.view.is_morphed_globe() {
            let angle = direction.x.atan2(-direction.y) * frame.view.globe_factor();
            let (x, y) = angle.sin_cos();
            egui::vec2(x, -y)
        } else if direction.length_sq() > 1e-12 {
            direction.normalized()
        } else {
            egui::vec2(0., -1.)
        };
        Self {
            frame,
            matrix,
            root: cluster.root,
            up,
            metres_per_pixel: cluster.metres_per_pixel,
            required_height: frame.view.weather_morph_height(anchor),
        }
    }

    // Preserve the artwork's pixel dimensions, with its upward axis aligned
    // to local vertical. The wind was already projected in camera coordinates.
    fn screen(&self, pos: Pos2, wind: Vec2) -> Pos2 {
        let offset = pos - self.root - wind;
        self.root + self.up.rot90() * offset.x - self.up * offset.y + wind
    }

    fn depth(&self, rise: f32) -> DVec4 {
        self.matrix.w_axis + self.matrix.y_axis * (f64::from(rise) * self.metres_per_pixel)
    }

    fn vertex(&self, pos: Pos2, rise: f32, uv: Pos2, color: Color32) -> weather_gpu::Vertex {
        weather_gpu::Vertex::billboard(
            self.frame.view,
            self.frame.rect,
            pos,
            self.depth(rise),
            uv,
            color,
        )
        .with_morph_height(
            self.frame.view,
            self.required_height,
            f64::from(rise) * self.metres_per_pixel,
        )
    }

    fn flame(
        &self,
        mesh: &mut weather_gpu::WeatherMesh,
        flame: &Flame,
        core: bool,
        color: Color32,
    ) {
        let base = mesh.vertices.len() as u32;
        mesh.vertices.extend(
            flame
                .samples(core, color)
                .map(|(v, rise, wind)| self.vertex(self.screen(v.pos, wind), rise, v.uv, v.color)),
        );
        mesh.indices.extend(Flame::indices(base));
    }

    fn ember(&self, mesh: &mut weather_gpu::WeatherMesh, e: Ember) {
        let a = self.screen(e.pos, e.wind);
        let b = self.screen(e.pos + e.tail + e.trailing_wind, e.wind + e.trailing_wind);
        let side = (b - a).normalized().rot90() * (e.width * 0.5);
        let base = mesh.vertices.len() as u32;
        for (pos, rise) in [
            (a - side, e.rise),
            (a + side, e.rise),
            (b - side, e.rise - e.tail.y),
            (b + side, e.rise - e.tail.y),
        ] {
            mesh.vertices
                .push(self.vertex(pos, rise, Pos2::ZERO, e.color));
        }
        mesh.indices
            .extend([base, base + 1, base + 2, base + 2, base + 1, base + 3]);
    }
}
pub fn paint(frame: &Frame<'_, '_>, r: &Region, cache: &mut Cache) -> Result<(), &'static str> {
    let Some(s) = &r.fire else { return Ok(()) };
    let elapsed = frame.time - frame.clock[0];
    let alpha =
        s.opacity * fade(s.fade_in, elapsed) * fade(s.fade_out, frame.clock[1] - frame.time);
    if alpha <= 0. {
        return Ok(());
    }
    let depth_format = weather_gpu::format(frame);
    let texture = if depth_format.is_none() {
        Some(crate::weather::atlas(
            &mut cache.fire_atlas,
            frame.painter.ctx(),
            "Fire",
            FIRE_ATLAS,
        )?)
    } else {
        None
    };
    let field = cache.field(r, s.seed)?;
    let time = elapsed as f64 * s.speed as f64;
    let mut clusters = Vec::new();
    if s.intensity > 0. {
        for (i, site) in field
            .sites
            .iter()
            .take(s.clusters.min(MAX_CLUSTERS))
            .enumerate()
        {
            let matrix = if depth_format.is_some() {
                frame.view.raised_weather_to_clip(site.anchor)
            } else {
                frame.view.model_to_clip(site.anchor)
            };
            if let Some(m) = matrix
                && let Some(cluster) =
                    Cluster::project(s, m, frame.rect, 0.65 + unit(s.seed, i, 24) as f32 * 0.65)
            {
                let edge = if s.softness > 0. {
                    (site.edge_ratio / (s.softness * 0.35)).min(1.)
                } else {
                    1.
                };
                clusters.push((i, cluster, edge, m, site.anchor));
            }
        }
    }
    clusters.sort_by(|a, b| b.1.depth.total_cmp(&a.1.depth));
    let mut embers = Mesh::default();
    if let Some(format) = depth_format {
        let mut globe_flames = weather_gpu::WeatherMesh::default();
        let mut globe_embers = weather_gpu::WeatherMesh::default();
        let mut glow = Mesh::default();
        let ground = frame.globe_clip();
        for (i, c, edge, m, anchor) in clusters {
            let strength = alpha * s.intensity * edge;
            let drawing = GlobeFire::new(frame, c, m, anchor);
            if let Some(ground) = ground {
                c.ground_glow(&mut glow, ground, frame, anchor, s.width, strength);
            }
            c.flames(s, i, time, strength, |flame, core, color| {
                drawing.flame(&mut globe_flames, flame, core, color)
            });
            c.sparks(s, i, time, strength, |ember| {
                drawing.ember(&mut globe_embers, ember)
            });
        }
        if !glow.indices.is_empty() {
            frame.painter.add(glow);
        }
        weather_gpu::paint(
            frame,
            format,
            weather_gpu::Atlas::Fire,
            atlas_image()?,
            globe_flames,
        )?;
        weather_gpu::paint(
            frame,
            format,
            weather_gpu::Atlas::Solid,
            weather_gpu::white(),
            globe_embers,
        )?;
    } else if let Some(texture) = texture {
        let mut glow = Mesh::default();
        let mut flames = Mesh::with_texture(texture);
        for (i, c, edge, _, _) in clusters {
            let strength = alpha * s.intensity * edge;
            c.glow(&mut glow, s, strength);
            c.flames(s, i, time, strength, |flame, core, color| {
                flame.append(&mut flames, core, color)
            });
            c.sparks(s, i, time, strength, |e| {
                crate::weather::streak(
                    &mut embers,
                    e.pos,
                    e.pos + e.tail + e.trailing_wind,
                    e.width,
                    e.color,
                );
            });
        }
        if !glow.indices.is_empty() {
            frame.painter.add(glow);
        }
        if !flames.indices.is_empty() {
            frame.painter.add(flames);
        }
    }
    if s.outline {
        field.outline(
            &mut embers,
            crate::scene::rgba(r.border, alpha),
            frame.view,
            frame.rect,
            frame.globe_clip(),
        );
    }
    if !embers.indices.is_empty() {
        frame.painter.add(embers);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{geo::View, project::Camera};

    #[test]
    fn ground_glow_stays_on_the_visible_globe_when_its_center_is_hidden() {
        let rect = Rect::from_min_size(egui::pos2(13., 17.), egui::vec2(800., 600.));
        let view = View::new(
            &Camera {
                center: [0., 0.],
                zoom: 4.,
                pitch: 0.,
                bearing: 0.,
            },
            rect.size().into(),
            true,
        );
        let (center, radius) = view.globe_disc().unwrap();
        let center = Pos2::from(center) + rect.min.to_vec2();
        let mut visible = 0.;
        let mut hidden = 90.;
        for _ in 0..32 {
            let mid = (visible + hidden) / 2.;
            if view.globe_cap_margin(to_world([mid, 0.])) >= 0. {
                visible = mid;
            } else {
                hidden = mid;
            }
        }
        let style = Fire {
            height: 100_000.,
            ..Default::default()
        };
        let ctx = egui::Context::default();
        let globe = std::cell::OnceCell::new();
        let mut output = ctx.run_ui(Default::default(), |ui| {
            let frame = Frame {
                painter: ui.painter(),
                view: &view,
                rect,
                clock: [0., 1.],
                time: 0.,
                sun: Default::default(),
                format: None,
                globe: &globe,
                depth: &Default::default(),
            };
            let ground = frame.globe_clip().unwrap();
            for (offset, expected) in [(0.2, true), (10., false)] {
                let anchor = [hidden + offset, 0.];
                assert!(view.project(to_world(anchor)).is_none());
                let matrix = view.weather_to_clip(anchor).unwrap();
                let cluster = Cluster::project(&style, matrix, rect, 1.).unwrap();
                let mut mesh = Mesh::default();
                cluster.ground_glow(&mut mesh, ground, &frame, anchor, 1., 1.);
                assert_eq!(!mesh.indices.is_empty(), expected);
                if expected {
                    assert!(mesh.vertices.iter().any(|v| v.color.r() > 25));
                    assert!(mesh.vertices.iter().any(|v| v.color.r() == 0));
                    assert!(
                        mesh.vertices
                            .iter()
                            .all(|v| v.pos.distance(center) <= radius + 0.03)
                    );
                }
            }
        });
        output.textures_delta.clear();
    }

    #[test]
    fn fire_clusters_use_local_metres_and_camera_relative_wind() {
        let s = Fire {
            height: 120.,
            wind: 1.,
            bearing: 90.,
            ..Default::default()
        };
        let anchor = [179.999, 24.];
        for (zoom, globe) in [(16., false), (4.5, true)] {
            let cam = Camera {
                center: [-179.999, 24.],
                zoom,
                bearing: 33.,
                pitch: 48.,
            };
            let mut prior: Option<f32> = None;
            for pixels in [320., 640.] {
                let rect = Rect::from_min_size(egui::pos2(7., 11.), egui::vec2(pixels, pixels));
                let view = View::new(&cam, [pixels, pixels], globe);
                let matrix = view.model_to_clip(anchor).unwrap();
                let c = Cluster::project(&s, matrix, rect, 1.).unwrap();
                let screen = |ll| {
                    let pt = view.project(crate::geo::to_world(ll)).unwrap();
                    rect.min + egui::vec2(pt[0], pt[1])
                };
                assert!(c.root.distance(screen(anchor)) < 0.001);
                // Compare the projected wind to a separately projected geographic point 1 km east.
                let east = 1000. / (6_378_137. * anchor[1].to_radians().cos()) * 180.
                    / std::f64::consts::PI;
                let far = screen([anchor[0] + east, anchor[1]]);
                assert!(c.wind.normalized().dot((far - c.root).normalized()) > 0.998);
                if let Some(last) = prior {
                    assert!((c.size / last - 2.0_f32).abs() < 1e-5);
                }
                prior = Some(c.size);
                let screen_sized = Fire {
                    screen_size: true,
                    screen_height: 90.,
                    ..s.clone()
                };
                let constant = Cluster::project(&screen_sized, matrix, rect, 1.).unwrap();
                assert!((constant.size - 90. * pixels / 1080.).abs() < 1e-5);
            }
        }
    }
    #[test]
    fn fire_limits_and_seeded_roots_preserve_holes_and_islands() {
        let mut s = Fire {
            clusters: usize::MAX,
            intensity: f32::INFINITY,
            screen_height: -20.,
            speed: -13.,
            ..Default::default()
        };
        s.normalize();
        assert_eq!(s.clusters, MAX_CLUSTERS);
        assert_eq!(s.intensity, Fire::default().intensity);
        assert_eq!(s.screen_height, 1.);
        assert_eq!(s.speed, 0.);
        let rect = |x: f64, y: f64, r: f64| {
            vec![
                [x - r, y - r],
                [x + r, y - r],
                [x + r, y + r],
                [x - r, y + r],
            ]
        };
        let mut region = Region::new("Islands".into(), rect(0., 0., 0.04));
        region.holes = vec![rect(0., 0., 0.014)];
        region.parts.push(crate::project::PolygonPart {
            points: rect(0.1, 0.1, 0.02),
            holes: vec![],
        });
        let field = crate::weather::Field::new(&region, 10).unwrap();
        let mut islands = [0; 2];
        for site in field.sites.iter().take(MAX_CLUSTERS) {
            let [x, y] = site.anchor;
            if site.part == 0 {
                assert!(x.abs().max(y.abs()) >= 0.014);
            } else {
                assert!((x - 0.1).abs().max((y - 0.1).abs()) <= 0.02);
            }
            islands[site.part] += 1;
        }
        assert!(islands.iter().all(|c| *c > 0));
        assert!(serde_json::to_value(region).unwrap().get("fire").is_none());
    }
}
