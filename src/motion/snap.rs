//! Staggered assembly of authored primitives, including individual tessellated glyphs.
use super::*;
use egui::{Mesh, Shape, epaint::Primitive};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub offset: f32,
    pub jitter: f32,
    pub max_parts: u8,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            offset: 1.,
            jitter: 1.,
            max_parts: 16,
        }
    }
}
impl Settings {
    pub(super) fn normalize(&mut self) {
        self.offset = bounded(self.offset, 0., 2.5, 1.);
        self.jitter = bounded(self.jitter, 0., 2.5, 1.);
        self.max_parts = self.max_parts.clamp(1, 64);
    }

    fn transform(
        self,
        bounds: Rect,
        index: usize,
        count: usize,
        time: f32,
        unit: f32,
    ) -> TSTransform {
        let rank = index as f32 / (count.saturating_sub(1).max(1) as f32);
        let landing = 0.30 + 0.51 * rank;
        let flight = ((time - landing + 0.24) / 0.24).clamp(0., 1.);
        let remaining = 1. - flight * flight * (3. - 2. * flight);
        let angle = std::f32::consts::TAU * noise(index as u32, 0);
        let travel = unit * self.offset * (0.32 + 0.68 * noise(index as u32, 1));
        let wobble = (time * 94. + index as f32 * 2.8).sin() * self.jitter * unit * 0.055;
        let delta = remaining * (Vec2::angled(angle) * travel + Vec2::angled(angle + 1.8) * wobble);
        let pop = ((time - landing) / 0.17).clamp(0., 1.);
        let scale = 1. + 0.14 * (std::f32::consts::PI * pop).sin();
        TSTransform::new(delta + bounds.center().to_vec2() * (1. - scale), scale)
    }

    pub(super) fn apply(
        self,
        painter: &Painter,
        from: ShapeIdx,
        bounds: Rect,
        time: f32,
        hit: &mut Hit,
    ) -> bool {
        let ctx = painter.ctx();
        let options = ctx.tessellation_options(|o| *o);
        let font_size = ctx.fonts(|f| f.font_image_size());
        let outer = painter.clip_rect();
        let mut tess =
            egui::epaint::Tessellator::new(ctx.pixels_per_point(), options, font_size, vec![]);
        ctx.graphics_mut(|graphics| {
            let list = graphics.entry(painter.layer_id());
            let end = list.next_idx().0;
            let mut leaves = Vec::new();
            for clipped in list.all_entries().skip(from.0) {
                collect_leaves(
                    &clipped.shape,
                    clipped.clip_rect,
                    clipped.transform_after_tessellation,
                    &mut leaves,
                );
            }
            let mut parts = Vec::new();
            let mut vertices = 0;
            let mut next_part = 0;
            let mut prior_text: Option<(std::sync::Arc<egui::Galley>, Pos2, Rect, usize)> = None;
            for (shape, clip, transform) in leaves {
                let text = match &shape {
                    Shape::Text(text) => Some((text.galley.clone(), text.pos)),
                    _ => None,
                };
                let start = text
                    .as_ref()
                    .zip(prior_text.as_ref())
                    .filter(|((galley, pos), (prior, origin, prior_clip, _))| {
                        std::sync::Arc::ptr_eq(galley, prior)
                            && clip == *prior_clip
                            && pos.distance(*origin) <= galley.size().y * 0.45
                    })
                    .map_or(next_part, |(_, (_, _, _, start))| *start);
                let mut ordinal = 0;
                for item in tess.tessellate_shapes(vec![egui::epaint::ClippedShape {
                    clip_rect: Rect::EVERYTHING,
                    shape,
                    transform_after_tessellation: transform,
                }]) {
                    let Primitive::Mesh(mesh) = item.primitive else {
                        return false;
                    };
                    vertices += mesh.vertices.len();
                    if vertices > crate::surface_clip::MAX_VERTICES {
                        return false;
                    }
                    let meshes = if text.is_some() {
                        split_text(mesh)
                    } else {
                        vec![mesh]
                    };
                    for mesh in meshes {
                        if !mesh.indices.is_empty() {
                            let source = mesh.calc_bounds();
                            if source.is_positive() {
                                parts.push((mesh, source, clip, start + ordinal));
                                ordinal += 1;
                            }
                        }
                    }
                }
                // Outline, shadow and simulated bold passes share the underlying glyph's motion.
                next_part = next_part.max(start + ordinal);
                prior_text = text.map(|(galley, pos)| (galley, pos, clip, start));
            }
            if parts.is_empty() {
                hit.bounds = None;
                hit.anchor = None;
                return true;
            }
            let count = next_part.min(usize::from(self.max_parts.max(1)));
            let group = |index: usize| index * count / next_part;
            let mut frames = vec![Rect::NOTHING; count];
            for (_, source, _, index) in &parts {
                frames[group(*index)] = frames[group(*index)].union(*source);
            }
            let unit = (bounds.width().min(bounds.height()) * 0.55).max(4.);
            let transforms: Vec<_> = frames
                .into_iter()
                .enumerate()
                .map(|(i, r)| self.transform(r, i, count, time, unit))
                .collect();
            for i in from.0..end {
                list.reset_shape(ShapeIdx(i));
            }
            let mut placed = Vec::new();
            for (mut mesh, source, clip, index) in parts {
                let transform = transforms[group(index)];
                let clip = if clip == outer {
                    outer
                } else {
                    outer.intersect(transform * clip)
                };
                if !clip.is_positive() {
                    continue;
                }
                for v in &mut mesh.vertices {
                    v.pos = transform * v.pos;
                }
                list.add(clip, Shape::mesh(mesh));
                placed.push(Placed {
                    source,
                    clip,
                    transform,
                });
            }
            hit.anchor = hit.anchor.and_then(|p| {
                placed
                    .iter()
                    .find(|part| part.source.contains(p))
                    .map(|part| part.transform * p)
                    .filter(|p| outer.contains(*p))
            });
            if let Some(original) = hit.bounds {
                let visible = placed
                    .iter()
                    .map(|part| {
                        (part.transform * part.source.intersect(original)).intersect(part.clip)
                    })
                    .filter(Rect::is_positive)
                    .fold(Rect::NOTHING, Rect::union);
                hit.bounds = visible.is_positive().then_some(visible);
                let masks = std::mem::take(&mut hit.masks);
                hit.masks.push(HitMask::Snap(MovingParts {
                    placed,
                    original,
                    masks,
                }));
            }
            true
        })
    }
}

pub(super) fn noise(index: u32, channel: u32) -> f32 {
    let x = index
        .wrapping_add(37 * channel + 1)
        .wrapping_mul(0x9e37_79b9);
    let x = (x ^ (x >> 16)).wrapping_mul(0x85eb_ca6b);
    ((x ^ (x >> 13)) >> 8) as f32 / 16_777_216.
}

fn collect_leaves(
    shape: &Shape,
    clip: Rect,
    transform: TSTransform,
    out: &mut Vec<(Shape, Rect, TSTransform)>,
) {
    match shape {
        Shape::Vec(children) => {
            for child in children {
                collect_leaves(child, clip, transform, out);
            }
        }
        Shape::Noop => {}
        _ => out.push((shape.clone(), clip, transform)),
    }
}

fn root(parent: &mut [usize], mut index: usize) -> usize {
    while parent[index] != index {
        parent[index] = parent[parent[index]];
        index = parent[index];
    }
    index
}

fn split_text(mesh: Mesh) -> Vec<Mesh> {
    // A glyph quad is connected by its indices and disconnected from its neighbours.
    let mut parent: Vec<_> = (0..mesh.vertices.len()).collect();
    let tris = mesh.indices.as_chunks::<3>().0;
    for &[a, b, c] in tris {
        let a = root(&mut parent, a as usize);
        let b = root(&mut parent, b as usize);
        let c = root(&mut parent, c as usize);
        parent[b] = a;
        parent[c] = a;
    }
    let mut meshes: Vec<Mesh> = Vec::new();
    let mut group = vec![None; mesh.vertices.len()];
    let mut local = vec![None; mesh.vertices.len()];
    for tri in tris {
        let key = root(&mut parent, tri[0] as usize);
        let index = *group[key].get_or_insert_with(|| {
            let index = meshes.len();
            meshes.push(Mesh::with_texture(mesh.texture_id));
            index
        });
        let out = &mut meshes[index];
        for &i in tri {
            let i = i as usize;
            let index = *local[i].get_or_insert_with(|| {
                let index = out.vertices.len() as u32;
                out.vertices.push(mesh.vertices[i]);
                index
            });
            out.indices.push(index);
        }
    }
    meshes
}

struct Placed {
    source: Rect,
    clip: Rect,
    transform: TSTransform,
}
pub struct MovingParts {
    placed: Vec<Placed>,
    original: Rect,
    masks: Vec<HitMask>,
}
impl MovingParts {
    pub(super) fn contains(&self, p: Pos2) -> bool {
        self.placed.iter().any(|part| {
            let q = part.transform.inverse() * p;
            part.clip.contains(p)
                && part.source.contains(q)
                && self.original.contains(q)
                && self.masks.iter().all(|mask| mask.contains(q))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Color32, FontId};

    #[test]
    fn glyphs_move_independently_with_their_shadows_and_pick_at_the_new_position() {
        let viewport = Rect::from_min_size(Pos2::ZERO, egui::vec2(320., 200.));
        let bounds = Rect::from_center_size(viewport.center(), egui::vec2(128., 48.));
        let ctx = egui::Context::default();
        let mut output = ctx.run_pass(
            egui::RawInput {
                screen_rect: Some(viewport),
                ..Default::default()
            },
            |ctx| {
                let p = ctx
                    .layer_painter(egui::LayerId::background())
                    .with_clip_rect(viewport);
                let from = p.add(Shape::Noop);
                let galley = p.layout_no_wrap("WX".into(), FontId::monospace(32.), Color32::WHITE);
                let origin = bounds.left_top() + egui::vec2(24., 2.);
                p.galley_with_override_text_color(
                    origin + Vec2::splat(2.),
                    galley.clone(),
                    Color32::BLACK,
                );
                p.galley(origin, galley, Color32::WHITE);
                let mut hit = Hit {
                    bounds: Some(bounds),
                    anchor: None,
                    masks: Vec::new(),
                    failed: false,
                };
                assert!(Settings::default().apply(&p, from, bounds, 0.18, &mut hit));
                let [HitMask::Snap(moving)] = hit.masks.as_slice() else {
                    panic!("missing snap bounds");
                };
                assert_eq!(moving.placed.len(), 4);
                let parts = &moving.placed;
                assert_eq!(parts[0].transform, parts[2].transform);
                assert_eq!(parts[1].transform, parts[3].transform);
                assert_ne!(parts[2].transform, parts[3].transform);
                assert!(moving.contains(parts[2].transform * parts[2].source.center()));
                assert!(!moving.contains(bounds.right_bottom()));
            },
        );
        assert!(!output.shapes.is_empty());
        output.textures_delta.clear();
    }
}
