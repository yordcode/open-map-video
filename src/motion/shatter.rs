//! A radial glass fracture that carries the original artwork on every shard.
use super::{
    sections::{Facet, Piece},
    snap::noise,
    *,
};
use crate::surface_clip::{ClipSet, project_stack};
use egui::{Color32, epaint::WHITE_UV};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub spread: f32,
    pub count: u8,
    pub edges: bool,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            spread: 1.,
            count: 64,
            edges: false,
        }
    }
}

struct Shard {
    polygon: Vec<Pos2>,
    center: Pos2,
    offset: Vec2,
    rotation: egui::emath::Rot2,
    scale: f32,
    opacity: f32,
}
impl Shard {
    fn project(&self, p: Pos2) -> Pos2 {
        self.center + self.offset + self.rotation * (p - self.center) * self.scale
    }
}

fn fracture(bounds: Rect, count: usize) -> (Pos2, Vec<Vec<Pos2>>) {
    let center = bounds.min + bounds.size() * egui::vec2(0.46, 0.53);
    let corners = [
        bounds.min,
        bounds.right_top(),
        bounds.max,
        bounds.left_bottom(),
    ];
    let divisions = ((count as f32).sqrt() * 0.5).round().max(1.) as usize;
    let sectors = (divisions * 4).min(count);
    let rays: Vec<_> = (0..sectors)
        .map(|i| {
            let side = i * 4 / sectors;
            let step = i % divisions;
            let u = if step == 0 {
                0.
            } else {
                (step as f32 + 0.30 * (2. * noise(i as u32, 19) - 1.)) / divisions as f32
            };
            corners[side].lerp(corners[(side + 1) % 4], u)
        })
        .collect();
    let mut polygons = Vec::with_capacity(count);
    for i in 0..sectors {
        let j = (i + 1) % sectors;
        let rings = count / sectors + usize::from(i < count % sectors);
        let point = |ray: usize, ring: usize| {
            let u = if ring == 0 || ring == rings {
                ring as f32 / rings as f32
            } else {
                let jitter = 0.30 * (2. * noise(ray as u32, 21 + ring as u32) - 1.);
                (ring as f32 + jitter) / rings as f32
            };
            center.lerp(rays[ray], u)
        };
        for ring in 0..rings {
            let p = point(i, ring + 1);
            let q = point(j, ring + 1);
            polygons.push(if ring == 0 {
                vec![center, p, q]
            } else {
                vec![point(i, ring), p, q, point(j, ring)]
            });
        }
    }
    (center, polygons)
}

impl Settings {
    pub(super) fn normalize(&mut self) {
        self.spread = bounded(self.spread, 0., 2.5, 1.);
        self.count = self.count.clamp(4, 128);
    }

    fn shards(self, bounds: Rect, phase: f32) -> Vec<Shard> {
        let (impact, polygons) = fracture(bounds, usize::from(self.count));
        let distance = (bounds.width() * bounds.height()).sqrt();
        polygons
            .into_iter()
            .enumerate()
            .map(|(i, polygon)| {
                let center = Pos2::ZERO
                    + polygon.iter().fold(Vec2::ZERO, |sum, p| sum + p.to_vec2())
                        / polygon.len() as f32;
                let i = i as u32;
                let elapsed = 1. - phase;
                let delay =
                    0.05 + 0.11 * ((center - impact).length() / bounds.size().length()).min(1.);
                let scatter = ((elapsed - delay) / (1. - delay)).clamp(0., 1.);
                let direction = (center - impact).normalized();
                let offset = direction * (0.34 + 0.64 * noise(i, 22)) + Vec2::Y * (0.30 * scatter);
                let angle = (2. * noise(i, 23) - 1.) * 2.1 * self.spread * scatter;
                Shard {
                    polygon,
                    center,
                    offset: offset * (self.spread * distance * scatter.powf(1.45)),
                    rotation: egui::emath::Rot2::from_angle(angle),
                    scale: 1. - (0.12 + 0.14 * noise(i, 24)) * scatter,
                    opacity: (phase * (2. + 2.0 * noise(i, 25))).min(1.),
                }
            })
            .collect()
    }

    pub(super) fn paint(
        self,
        p: &Painter,
        from: ShapeIdx,
        bounds: Rect,
        phase: f32,
        photos: &[photo::Textures],
        hit: &mut Hit,
    ) -> bool {
        let shards = self.shards(bounds, phase);
        let Some(clip) = ClipSet::new(shards.iter().map(|s| s.polygon.clone()).collect()) else {
            return false;
        };
        let mut edge_indices = Vec::new();
        let mut edges = Vec::new();
        if self.edges {
            for (i, shard) in shards.iter().enumerate() {
                for j in 0..shard.polygon.len() {
                    let a = shard.polygon[j];
                    let b = shard.polygon[(j + 1) % shard.polygon.len()];
                    edges.push(vec![
                        a,
                        b,
                        b.lerp(shard.center, 0.08),
                        a.lerp(shard.center, 0.08),
                    ]);
                    edge_indices.push(i);
                }
            }
        }
        let Some(edge_clip) = ClipSet::new(edges) else {
            return false;
        };
        let outer = p.clip_rect();
        if !project_stack(p, from, outer, |mesh, limit, output| {
            let art = clip.clip_map(mesh, limit, |index, v| {
                let shard = &shards[index];
                v.pos = shard.project(v.pos);
                v.color = v.color.gamma_multiply(shard.opacity);
            })?;
            if self.edges {
                let matte = photos.iter().find(|m| m.source == mesh.texture_id);
                let gain = ((1. - phase) * 13.).min(1.);
                let mut shine =
                    edge_clip.clip_map(mesh, limit - art.vertices.len(), |index, v| {
                        let shard = &shards[edge_indices[index]];
                        v.pos = shard.project(v.pos);
                        let k = f32::from(v.color.a()) * shard.opacity * gain * 0.55;
                        v.color = Color32::from_rgba_premultiplied(
                            (k * 0.60) as u8,
                            (k * 0.85) as u8,
                            k as u8,
                            0,
                        );
                        if matte.is_some_and(|m| m.alpha.is_none()) {
                            v.uv = WHITE_UV;
                        }
                    })?;
                if let Some(m) = matte {
                    shine.texture_id = m.alpha.unwrap_or_default();
                }
                output[1].push(shine);
            }
            output[0].push(art);
            Some(())
        }) {
            return false;
        }
        let pieces = shards
            .iter()
            .flat_map(|s| {
                s.polygon[1..].windows(2).map(|p| {
                    let source = [s.polygon[0], p[0], p[1]];
                    Piece::Facet(Facet {
                        source,
                        target: source.map(|p| s.project(p)),
                        light: [1.; 3],
                    })
                })
            })
            .collect();
        sections::update_hit(pieces, outer, hit);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn radial_web_covers_the_source_and_keeps_independent_shard_motion() {
        let r = Rect::from_min_size(egui::pos2(28., 32.), egui::vec2(240., 90.));
        for count in [4, 25, 64, 127, 128] {
            let (impact, cells) = fracture(r, count);
            assert_eq!(cells.len(), count);
            assert!(cells.iter().filter(|c| c.contains(&impact)).count() >= 4);
            let total: f32 = cells
                .iter()
                .map(|c| {
                    c[1..]
                        .windows(2)
                        .map(|edge| {
                            let a = edge[0] - c[0];
                            let b = edge[1] - c[0];
                            (a.x * b.y - a.y * b.x) * 0.5
                        })
                        .sum::<f32>()
                })
                .sum();
            assert!((total - r.area()).abs() < 0.1);
            assert!(ClipSet::new(cells).is_some());
        }
        let settings = Settings::default();
        let parts = settings.shards(r, 0.4);
        let again = settings.shards(r, 0.4);
        let unbroken = settings.shards(r, 1.);
        assert!(
            parts
                .iter()
                .zip(again)
                .all(|(a, b)| a.offset == b.offset && a.rotation == b.rotation)
        );
        assert!(parts.iter().any(|s| s.offset.length() > 20.));
        assert!(
            unbroken
                .iter()
                .all(|s| s.project(s.polygon[0]).distance(s.polygon[0]) < 1e-4)
        );
    }
}
