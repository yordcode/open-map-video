//! Ocean wave settings, shared geographic coverage and coast-distance field.
use super::{Grid, Mask};
use crate::{
    geo::{View, to_world},
    project::Region,
    weather,
};
use eframe::egui_wgpu::wgpu;
use egui::{self};
use serde::{Deserialize, Serialize};
use std::{
    collections::VecDeque,
    hash::{Hash, Hasher},
    sync::{Arc, OnceLock},
};
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ocean {
    pub seed: u32,
    pub gap: f32,
    pub speed: f32,
    pub thickness: f32,
    pub automatic: bool,
    pub bearing: f32,
    pub foam: f32,
    pub chop: f32,
    pub curve: f32,
    pub softness: f32,
    pub opacity: f32,
    pub color: [u8; 3],
    pub fade_in: f32,
    pub fade_out: f32,
    pub outline: bool,
    pub handles: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mask: Option<Arc<Mask>>,
}
impl Default for Ocean {
    fn default() -> Self {
        Self {
            seed: 1,
            gap: 85.,
            speed: 14.,
            thickness: 0.14,
            automatic: true,
            bearing: 65.,
            foam: 0.62,
            chop: 0.38,
            curve: 0.45,
            softness: 0.,
            opacity: 0.82,
            color: [187, 232, 240],
            fade_in: 0.3,
            fade_out: 0.4,
            outline: false,
            handles: true,
            mask: None,
        }
    }
}
impl Ocean {
    pub fn for_area(seed: u32, radius: f64) -> Self {
        let gap = (radius * 0.21).clamp(0.5, 500_000.) as f32;
        Self {
            seed,
            gap,
            speed: (gap * 0.2).min(50_000.),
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
        bound!(gap, 0.5, 500_000.);
        bound!(speed, 0., 50_000.);
        bound!(thickness, 0.015, 0.65);
        bound!(bearing, 0., 360.);
        bound!(foam, 0., 1.);
        bound!(chop, 0., 1.);
        bound!(curve, 0., 1.);
        bound!(softness, 0., 1.);
        bound!(opacity, 0., 1.);
        bound!(fade_in, 0., 30.);
        bound!(fade_out, 0., 30.);
    }
    pub fn inspector(&mut self, ui: &mut egui::Ui) {
        crate::theme::labeled(ui, "Seed", |ui| {
            ui.add(egui::DragValue::new(&mut self.seed))
        });
        crate::theme::labeled(ui, "Crest spacing (m)", |ui| {
            ui.add(egui::Slider::new(&mut self.gap, 0.5..=500_000.).logarithmic(true))
        });
        crate::theme::labeled(ui, "Wave speed (m/s)", |ui| {
            ui.add(egui::Slider::new(&mut self.speed, 0.0..=50_000.).logarithmic(true))
        });
        macro_rules! slider {
            ($k:ident,$range:expr,$label:expr) => {
                crate::theme::labeled(ui, $label, |ui| {
                    ui.add(egui::Slider::new(&mut self.$k, $range))
                });
            };
        }
        slider!(thickness, 0.015..=0.65, "Crest thickness");
        ui.checkbox(&mut self.automatic, "Follow shoreline");
        crate::theme::labeled(ui, "Travel bearing (°)", |ui| {
            ui.add_enabled(
                !self.automatic,
                egui::Slider::new(&mut self.bearing, 0.0..=360.),
            )
        });
        slider!(foam, 0.0..=1.0, "Shore foam");
        slider!(chop, 0.0..=1.0, "Chop");
        slider!(curve, 0.0..=1.0, "Wave curvature");
        ui.horizontal(|ui| {
            crate::theme::colour_button_srgb(ui, &mut self.color);
            ui.label("Wave colour");
        });
        slider!(opacity, 0.0..=1.0, "Opacity");
        slider!(fade_in, 0.0..=30.0, "Fade in (s)");
        slider!(fade_out, 0.0..=30.0, "Fade out (s)");
        crate::theme::labeled(ui, "Soft edge", |ui| {
            ui.add(egui::Slider::new(&mut self.softness, 0.0..=1.0))
        });
        ui.checkbox(&mut self.outline, "Show outline in video");
        ui.checkbox(&mut self.handles, "Show editing handles");
    }
}

/// Separable squared Euclidean distance to land. The lower envelope of the
/// parabolas in each row/column preserves round shorelines at any bearing.
pub(super) fn distance_field(
    [w, h]: [usize; 2],
    [dx, dy]: [f32; 2],
    land: impl Iterator<Item = bool>,
) -> Vec<f32> {
    let max2 = f64::from((w as f32 * dx).hypot(h as f32 * dy)).powi(2);
    let mut out: Vec<f64> = land.map(|b| if b { 0. } else { max2 }).collect();
    let len = w.max(h);
    let mut input = vec![0.; len];
    let mut sites = vec![0; len];
    let mut starts = vec![0.; len];
    let mut line = |offset: usize, stride: usize, length: usize, scale: f32| {
        let k = f64::from(scale).powi(2);
        let mut last = 0;
        for i in 0..length {
            input[i] = out[offset + i * stride];
        }
        sites[0] = 0;
        starts[0] = f64::NEG_INFINITY;
        for q in 1..length {
            let intersect =
                |p: usize| (input[q] - input[p]) / (2. * k * (q - p) as f64) + (p + q) as f64 * 0.5;
            let mut start = intersect(sites[last]);
            while last > 0 && start <= starts[last] {
                last -= 1;
                start = intersect(sites[last]);
            }
            last += 1;
            sites[last] = q;
            starts[last] = start;
        }
        let mut active = 0;
        for i in 0..length {
            while active < last && starts[active + 1] < i as f64 {
                active += 1;
            }
            let site = sites[active];
            let delta = i as f64 - site as f64;
            out[offset + i * stride] = input[site] + k * delta * delta;
        }
    };
    for y in 0..h {
        line(y * w, 1, w, dx);
    }
    for x in 0..w {
        line(x, w, h, dy);
    }
    out.into_iter().map(|v| v.sqrt() as f32).collect()
}
pub struct Surface {
    pub grid: Grid,
    pub pixels: Vec<u8>,
    pub physical: [f32; 2],
    pub shore: bool,
    pub flow: Option<super::flow::Flow>,
    pub flow_texture: OnceLock<wgpu::TextureView>,
    pub texture: OnceLock<wgpu::TextureView>,
}
impl Surface {
    fn new(r: &Region, mask: Option<&Mask>, river: bool) -> anyhow::Result<Self> {
        let g = Grid::for_region(r)?;
        let [w, h] = g.size;
        let mut drawn = vec![false; w * h];
        for (i, (outer, holes)) in r.polygons().enumerate() {
            let curve = if i == 0 && !r.curve.is_empty() {
                crate::geo::smooth_closed(outer, &r.curve)
            } else {
                outer.to_vec()
            };
            let rings = std::iter::once(curve.as_slice())
                .chain(holes.iter().map(Vec::as_slice))
                .map(|ring| {
                    let mut previous = g.min[0] + g.span[0] * 0.5;
                    ring.iter()
                        .map(|ll| {
                            let mut world = to_world(*ll);
                            world[0] += (previous - world[0]).round();
                            previous = world[0];
                            world
                        })
                        .collect()
                })
                .collect::<Vec<_>>();
            g.fill(&rings, [0, 0, w, h], &mut drawn)?;
        }
        let source = mask.map(Mask::sampler).transpose()?;
        let wet = if let Some(source) = source {
            (0..w * h)
                .map(|i| source.sample(g.center(i % w, i / w)))
                .collect()
        } else {
            drawn.iter().copied().map(Some).collect::<Vec<_>>()
        };
        let m = weather::metres(glam::DVec2::from_array(g.center(w / 2, h / 2)));
        let physical = g.span.map(|s| (s * m) as f32);
        let (dx, dy) = (physical[0] / w as f32, physical[1] / h as f32);
        let max = physical[0].hypot(physical[1]).max(0.001);
        let distance = distance_field([w, h], [dx, dy], wet.iter().map(|b| *b == Some(false)));
        let shore = wet.contains(&Some(false));
        let shoreline = if mask.is_some() {
            Some(distance_field(
                [w, h],
                [dx, dy],
                (0..w * h).map(|i| !drawn[i] || wet[i] != Some(true)),
            ))
        } else {
            None
        };
        let edge = shoreline.as_deref().unwrap_or(&distance);
        let mut pixels = Vec::with_capacity(w * h * 4);
        for i in 0..w * h {
            let [hi, lo] = ((distance[i] / max * 65535.).round() as u16).to_be_bytes();
            pixels.extend_from_slice(&[
                if wet[i] == Some(true) && drawn[i] {
                    1 + (254. * (edge[i] / (max * 0.12)).clamp(0., 1.)).round() as u8
                } else {
                    0
                },
                hi,
                lo,
                255,
            ]);
        }
        let flow = river.then(|| {
            super::flow::Flow::estimate(
                [w, h],
                physical,
                &pixels
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|p| p[0] > 0)
                    .collect::<Vec<_>>(),
                r.river
                    .as_deref()
                    .and_then(super::river::River::connected_outlet),
            )
        });
        if let Some(f) = &flow {
            for (i, p) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                p[3] = f.heading[(i / w * f.size[1] / h) * f.size[0] + (i % w * f.size[0] / w)];
            }
        }
        Ok(Self {
            flow,
            flow_texture: Default::default(),
            grid: g,
            pixels,
            physical,
            shore,
            texture: Default::default(),
        })
    }
    // Clip positions preserve perspective-correct interpolation in the GPU. A globe gets a curved grid.
    pub fn mesh(&self, view: &View) -> (Vec<[f32; 6]>, Vec<u32>) {
        let mut vertices = Vec::new();
        let mut indices = Vec::new();
        if let Some(clip) = crate::globe_region::GlobeClip::new(view) {
            const CELLS: usize = 40;
            let point = |i, j| {
                let uv = [i as f64 / CELLS as f64, j as f64 / CELLS as f64];
                std::array::from_fn(|k| self.grid.min[k] + self.grid.span[k] * uv[k])
            };
            for j in 0..CELLS {
                for i in 0..CELLS {
                    let quad = [
                        point(i, j),
                        point(i + 1, j),
                        point(i + 1, j + 1),
                        point(i, j + 1),
                    ];
                    clip.surface_cell(quad, |patch, triangles| {
                        let index = vertices.len();
                        vertices.extend(patch.iter().map(|v| {
                            let p = v.clip.as_vec4();
                            let uv: [f32; 2] = std::array::from_fn(|k| {
                                ((v.world[k] - self.grid.min[k]) / self.grid.span[k]).clamp(0., 1.)
                                    as f32
                            });
                            [p.x, p.y, p.z, p.w, uv[0], uv[1]]
                        }));
                        indices.extend(triangles.iter().map(|i| (index + i) as u32));
                    });
                }
            }
            return (vertices, indices);
        }
        let n = 4;
        let mut ids = vec![None; (n + 1) * (n + 1)];
        for y in 0..=n {
            for x in 0..=n {
                let uv = [x as f64 / n as f64, y as f64 / n as f64];
                let w = std::array::from_fn(|i| self.grid.min[i] + self.grid.span[i] * uv[i]);
                if let Some(clip) = view.ground_clip(w, self.grid.min[0] + self.grid.span[0] * 0.5)
                {
                    let p = clip.as_vec4();
                    ids[y * (n + 1) + x] = Some(vertices.len() as u32);
                    vertices.push([p.x, p.y, p.z, p.w, uv[0] as f32, uv[1] as f32]);
                }
                if x > 0 && y > 0 {
                    let br = y * (n + 1) + x;
                    for tri in [[br - n - 2, br - n - 1, br], [br - n - 2, br, br - 1]] {
                        if let [Some(a), Some(b), Some(c)] = tri.map(|i| ids[i]) {
                            indices.extend([a, b, c]);
                        }
                    }
                }
            }
        }
        (vertices, indices)
    }
}
#[derive(Default)]
pub struct Cache {
    entries: VecDeque<(u64, Arc<Surface>)>,
}
impl Cache {
    pub(super) fn surface(
        &mut self,
        r: &Region,
        mask: Option<&Mask>,
        river: bool,
    ) -> Result<Arc<Surface>, &'static str> {
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        weather::geometry_hash(r).hash(&mut hash);
        river.hash(&mut hash);
        if river {
            r.river
                .as_deref()
                .and_then(super::river::River::connected_outlet)
                .map(f32::to_bits)
                .hash(&mut hash);
        }
        if let Some(m) = mask {
            for v in m.grid.min.into_iter().chain(m.grid.span) {
                v.to_bits().hash(&mut hash);
            }
            m.grid.size.hash(&mut hash);
            m.bits.hash(&mut hash);
        }
        let key = hash.finish();
        if let Some(i) = self.entries.iter().position(|(k, _)| *k == key) {
            self.entries.swap(i, 0);
        } else {
            let surface = Surface::new(r, mask, river)
                .map_err(|_| "Invalid water footprint or saved scan")?;
            self.entries.push_front((key, Arc::new(surface)));
            self.entries.truncate(8);
        }
        Ok(self.entries[0].1.clone())
    }
}
pub fn paint(
    frame: &weather::Frame<'_, '_>,
    r: &Region,
    cache: &mut weather::Cache,
) -> Result<(), &'static str> {
    let Some(s) = &r.ocean else { return Ok(()) };
    let t = frame.time - frame.clock[0];
    let alpha = s.opacity
        * weather::fade(s.fade_in, t)
        * weather::fade(s.fade_out, frame.clock[1] - frame.time);
    if alpha <= 0. {
        return Ok(());
    }
    let surface = cache.water.surface(r, s.mask.as_deref(), false)?;
    if let Some(format) = frame.format {
        super::gpu::waves(frame, format, surface, s, t, alpha);
    }
    if s.outline {
        let mut mesh = egui::Mesh::default();
        cache.field(r, 1)?.outline(
            &mut mesh,
            crate::scene::rgba(r.border, alpha),
            frame.view,
            frame.rect,
            frame.globe_clip(),
        );
        frame.painter.add(mesh);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn enlarging_a_fully_wet_scan_leaves_unknown_cells_clear_without_false_foam() {
        let square = |r: f64| vec![[-r, -r], [r, -r], [r, r], [-r, r]];
        let mut r = Region::new("Sea".into(), square(0.005));
        let g = Grid::for_region(&r).unwrap();
        let mask =
            Mask::encode(g, &vec![true; g.size[0] * g.size[1]], 14, "fixture".into()).unwrap();
        r.points = square(0.012);
        let surface = Surface::new(&r, Some(&mask), false).unwrap();
        assert!(!surface.shore);
        for &(lon, wet) in &[(0., true), (0.009, false)] {
            let w = to_world([lon, 0.]);
            let idx = |axis: usize| {
                ((w[axis] - surface.grid.min[axis]) / surface.grid.span[axis]
                    * surface.grid.size[axis] as f64) as usize
            };
            let i = (idx(1) * surface.grid.size[0] + idx(0)) * 4;
            assert_eq!(surface.pixels[i] > 0, wet);
            assert_eq!(surface.pixels[i + 1], 255);
        }
        let mut corrupt = mask;
        corrupt.bits = "AAAA".into();
        assert!(Surface::new(&r, Some(&corrupt), false).is_err());
    }
    #[test]
    fn water_mesh_covers_the_limb_without_rescaling_its_texture() {
        let r = Region::new(
            "Wide ocean".into(),
            vec![[20., -20.], [135., -20.], [135., 20.], [20., 20.]],
        );
        let surface = Surface::new(&r, None, false).unwrap();
        let camera = crate::project::Camera {
            center: [0., 0.],
            zoom: 4.,
            bearing: 0.,
            pitch: 0.,
        };
        let view = View::new(&camera, [800., 600.], true);
        let (vertices, indices) = surface.mesh(&view);
        let (center, radius) = view.globe_disc().unwrap();
        let right = indices
            .iter()
            .map(|&i| vertices[i as usize])
            .max_by(|a, b| (a[0] / a[3]).total_cmp(&(b[0] / b[3])))
            .unwrap();
        let pixel = (right[0] / right[3] + 1.) * 400.;
        assert!(
            (pixel - center[0] - radius).abs() < 0.02,
            "water ends at {pixel}"
        );
        let lon = crate::geo::to_lonlat([
            surface.grid.min[0] + surface.grid.span[0] * right[4] as f64,
            0.5,
        ])[0];
        let (_, cap) = view.globe_cap();
        assert!((lon - cap.to_degrees()).abs() < 0.03, "{lon}");
        assert!(right[2] >= 0. && right[2] <= right[3]);
    }
    #[test]
    fn water_projection_keeps_one_dateline_copy_on_flat_and_globe_views() {
        let r = Region::new(
            "Dateline".into(),
            vec![[178., -1.], [-178., -1.], [-178., 1.], [178., 1.]],
        );
        let s = Surface::new(&r, None, false).unwrap();
        for globe in [false, true] {
            let cam = crate::project::Camera {
                center: [179.95, 0.],
                zoom: 4.5,
                pitch: 34.,
                bearing: 18.,
            };
            let view = View::new(&cam, [640., 480.], globe);
            let (vertices, indices) = s.mesh(&view);
            assert!(!indices.is_empty());
            for v in vertices {
                let w = [
                    s.grid.min[0] + s.grid.span[0] * v[4] as f64,
                    s.grid.min[1] + s.grid.span[1] * v[5] as f64,
                ];
                let p = view.project(w).unwrap();
                assert!(((v[0] / v[3] + 1.) * 320. - p[0]).abs() < 0.005);
                assert!(((1. - v[1] / v[3]) * 240. - p[1]).abs() < 0.005);
            }
        }
        let far = View::new(
            &crate::project::Camera {
                center: [0., 0.],
                zoom: 7.,
                pitch: 0.,
                bearing: 0.,
            },
            [640., 480.],
            false,
        );
        let (vertices, _) = s.mesh(&far);
        assert!(
            vertices.iter().all(|v| v[0] / v[3] > 1.) || vertices.iter().all(|v| v[0] / v[3] < -1.)
        );
    }
}
