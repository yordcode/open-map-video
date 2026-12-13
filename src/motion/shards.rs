//! An exact-count Voronoi partition with staggered shard assembly.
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
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            spread: 1.,
            count: 64,
        }
    }
}

#[derive(Clone, Copy)]
struct Flash {
    tint: [u8; 3],
    amount: f32,
    opacity: f32,
}

struct Cell {
    site: Pos2,
    polygon: Vec<Pos2>,
}

fn partition(bounds: Rect, count: usize) -> Vec<Cell> {
    let rows = ((count as f32 * bounds.height() / bounds.width())
        .sqrt()
        .round() as usize)
        .clamp(1, count);
    let sites: Vec<_> = (0..rows)
        .flat_map(|row| {
            let cols = count / rows + usize::from(row < count % rows);
            (0..cols).map(move |col| {
                let index = (row * count + col) as u32;
                let x = (col as f32 + 0.16 + 0.68 * noise(index, 0)) / cols as f32;
                let y = (row as f32 + 0.16 + 0.68 * noise(index, 1)) / rows as f32;
                bounds.min + egui::vec2(x, y) * bounds.size()
            })
        })
        .collect();
    sites
        .iter()
        .enumerate()
        .map(|(index, &site)| {
            let mut polygon = vec![
                bounds.min,
                bounds.right_top(),
                bounds.max,
                bounds.left_bottom(),
            ];
            let mut next = Vec::with_capacity(9);
            for (j, &other) in sites.iter().enumerate() {
                if index == j {
                    continue;
                }
                let middle = site.lerp(other, 0.5);
                let axis = other - site;
                next.clear();
                if let Some(&last) = polygon.last() {
                    let mut previous = last;
                    for &point in &polygon {
                        let a = (previous - middle).dot(axis);
                        let b = (point - middle).dot(axis);
                        if (a < 0.) != (b < 0.) {
                            next.push(previous.lerp(point, a / (a - b)));
                        }
                        if b <= 0. {
                            next.push(point);
                        }
                        previous = point;
                    }
                }
                std::mem::swap(&mut polygon, &mut next);
            }
            Cell { site, polygon }
        })
        .collect()
}

impl Settings {
    pub(super) fn normalize(&mut self) {
        self.spread = bounded(self.spread, 0., 2.5, 1.);
        self.count = self.count.clamp(4, 128);
    }

    fn pieces(self, bounds: Rect, time: f32) -> (Vec<Piece>, Vec<Flash>) {
        const PALETTE: [[u8; 3]; 6] = [
            [60, 223, 255],
            [204, 120, 255],
            [255, 138, 97],
            [132, 247, 143],
            [255, 226, 102],
            [107, 154, 255],
        ];
        let unit = (bounds.width() * bounds.height()).sqrt();
        let mut pieces = Vec::new();
        let mut colours = Vec::new();
        for (i, cell) in partition(bounds, usize::from(self.count))
            .into_iter()
            .enumerate()
        {
            let index = i as u32;
            let landing = 0.32 + 0.44 * noise(index, 7);
            let flight = ((time - landing + 0.30) / 0.30).clamp(0., 1.);
            let opacity = (flight * 2.8).min(1.);
            if opacity <= 0. {
                continue;
            }
            let remainder = (1. - flight).powi(2);
            let travel = unit * self.spread * (0.22 + 0.57 * noise(index, 2));
            let delta = Vec2::angled(std::f32::consts::TAU * noise(index, 3)) * travel * remainder;
            let angle = self.spread * 0.58 * (2. * noise(index, 4) - 1.) * remainder;
            let rotation = egui::emath::Rot2::from_angle(angle);
            let flash = if time <= landing {
                ((flight - 0.64) / 0.36).clamp(0., 1.)
            } else {
                (1. - (time - landing) / 0.16).clamp(0., 1.)
            };
            let colour = Flash {
                tint: PALETTE[i % PALETTE.len()],
                amount: 0.82 * flash,
                opacity,
            };
            if let [first, rest @ ..] = cell.polygon.as_slice() {
                for ab in rest.windows(2) {
                    let source = [*first, ab[0], ab[1]];
                    let a = source[1] - source[0];
                    let b = source[2] - source[0];
                    if (a.x * b.y - a.y * b.x).abs() > 1e-6 {
                        let target = source.map(|p| cell.site + delta + rotation * (p - cell.site));
                        pieces.push(Piece::Facet(Facet {
                            source,
                            target,
                            light: [1.; 3],
                        }));
                        colours.push(colour);
                    }
                }
            }
        }
        (pieces, colours)
    }

    pub(super) fn paint(
        self,
        p: &Painter,
        from: ShapeIdx,
        bounds: Rect,
        time: f32,
        photos: &[photo::Textures],
        hit: &mut Hit,
    ) -> bool {
        let (pieces, colours) = self.pieces(bounds, time);
        let Some(clip) = ClipSet::new(pieces.iter().map(Piece::polygon).collect()) else {
            return false;
        };
        let outer = p.clip_rect();
        if !project_stack(p, from, outer, |mesh, limit, output| {
            let matte = photos.iter().find(|m| m.source == mesh.texture_id);
            let mut tint = Vec::new();
            let limit = if matte.is_some() { limit / 2 } else { limit };
            let painted = clip.clip_map(mesh, limit, |index, v| {
                let flash = colours[index];
                v.pos = pieces[index].project(v.pos).0;
                let [r, g, b, a] = v.color.to_array();
                let alpha = f32::from(a) * flash.opacity;
                let bright = alpha * flash.amount / 255.;
                let base = flash.opacity * (1. - flash.amount);
                let add = flash.tint.map(|u| f32::from(u) * bright);
                let [r, g, b] = [r, g, b].map(|u| f32::from(u) * base);
                if let Some(m) = matte {
                    let mut light = *v;
                    let [r, g, b] = add.map(|u| u.round() as u8);
                    light.color = Color32::from_rgba_premultiplied(r, g, b, 0);
                    if m.alpha.is_none() {
                        light.uv = WHITE_UV;
                    }
                    tint.push(light);
                }
                let add = if matte.is_some() { [0.; 3] } else { add };
                v.color = Color32::from_rgba_premultiplied(
                    (r + add[0]).round() as u8,
                    (g + add[1]).round() as u8,
                    (b + add[2]).round() as u8,
                    alpha.round() as u8,
                );
            })?;
            if let Some(matte) = matte {
                let highlight = egui::Mesh {
                    indices: painted.indices.clone(),
                    vertices: tint,
                    texture_id: matte.alpha.unwrap_or_default(),
                };
                output[0].push(painted);
                output[0].push(highlight);
            } else {
                output[0].push(painted);
            }
            Some(())
        }) {
            return false;
        }
        sections::update_hit(pieces, outer, hit);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn voronoi_cells_cover_the_art_once_with_exact_saved_counts() {
        for size in [
            egui::vec2(160., 80.),
            egui::vec2(80., 160.),
            egui::vec2(440., 23.),
        ] {
            let bounds = Rect::from_min_size(egui::pos2(40., 35.), size);
            for count in [4, 64, 128] {
                let cells = partition(bounds, count);
                assert_eq!(cells.len(), count);
                let area: f32 = cells
                    .iter()
                    .map(|c| {
                        let vertices = &c.polygon;
                        assert!(vertices.len() >= 3);
                        for point in vertices {
                            assert!(bounds.expand(0.001).contains(*point));
                            let near = point.distance_sq(c.site);
                            assert!(
                                cells
                                    .iter()
                                    .all(|other| near <= point.distance_sq(other.site) + 0.006)
                            );
                        }
                        let origin = vertices[0];
                        vertices[1..]
                            .windows(2)
                            .map(|p| {
                                let a = p[0] - origin;
                                let b = p[1] - origin;
                                (a.x * b.y - a.y * b.x) * 0.5
                            })
                            .sum::<f32>()
                    })
                    .sum();
                assert!((area - size.x * size.y).abs() < 0.1);
                let settings = Settings {
                    count: count as u8,
                    ..Default::default()
                };
                let (pieces, _) = settings.pieces(bounds, 0.7);
                assert!(ClipSet::new(pieces.iter().map(Piece::polygon).collect()).is_some());
            }
        }
    }

    #[test]
    fn spread_moves_the_same_shards_without_changing_their_partition() {
        let r = Rect::from_min_size(egui::pos2(30., 24.), egui::vec2(160., 80.));
        let samples = |spread, time| {
            Settings {
                spread,
                ..Default::default()
            }
            .pieces(r, time)
            .0
            .into_iter()
            .map(|p| {
                let Piece::Facet(facet) = p else { panic!() };
                (facet.source, facet.target)
            })
            .collect::<Vec<_>>()
        };
        let still = samples(0., 0.45);
        let moved = samples(1.4, 0.45);
        assert!(moved == samples(1.4, 0.45));
        assert!(
            still
                .iter()
                .zip(&moved)
                .all(|(a, b)| a.0 == b.0 && a.0.iter().zip(a.1).all(|(p, q)| p.distance(q) < 1e-4))
        );
        assert!(moved.iter().any(|(a, b)| a[0].distance(b[0]) > 8.));
        assert!(
            samples(1.4, 0.95)
                .iter()
                .all(|(a, b)| a.iter().zip(b).all(|(p, q)| p.distance(*q) < 1e-4))
        );
    }
}
