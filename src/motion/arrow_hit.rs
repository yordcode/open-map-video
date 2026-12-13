//! Picking for arrow artwork after the shared motion renderer has transformed it.
use egui::{
    Painter, Pos2, Rect,
    epaint::{ClippedPrimitive, ClippedShape, Primitive, TessellationOptions, Tessellator},
    layers::ShapeIdx,
};
use std::cell::OnceCell;

pub(crate) struct ArrowHit {
    pub bounds: Rect,
    shapes: Vec<ClippedShape>,
    options: TessellationOptions,
    pixels_per_point: f32,
    atlas_size: [usize; 2],
    rendered: OnceCell<Vec<ClippedPrimitive>>,
}

impl ArrowHit {
    pub(crate) fn capture(p: &Painter, first: ShapeIdx, bounds: Option<Rect>) -> Self {
        let ctx = p.ctx();
        let bounds = bounds.unwrap_or(Rect::NOTHING);
        let shapes = if bounds.is_positive() {
            ctx.graphics_mut(|g| {
                g.entry(p.layer_id())
                    .all_entries()
                    .skip(first.0)
                    .filter(|entry| entry.clip_rect.intersects(bounds))
                    .cloned()
                    .collect()
            })
        } else {
            Vec::new()
        };
        Self {
            bounds,
            shapes,
            options: ctx.tessellation_options(|o| *o),
            pixels_per_point: ctx.pixels_per_point(),
            atlas_size: ctx.fonts(|f| f.font_image_size()),
            rendered: OnceCell::new(),
        }
    }

    pub(crate) fn contains(&self, point: Pos2) -> bool {
        if !self.bounds.contains(point) {
            return false;
        }
        let meshes = self.rendered.get_or_init(|| {
            Tessellator::new(self.pixels_per_point, self.options, self.atlas_size, vec![])
                .tessellate_shapes(self.shapes.clone())
        });
        meshes.iter().any(|entry| {
            if !entry.clip_rect.contains(point) {
                return false;
            }
            let Primitive::Mesh(mesh) = &entry.primitive else {
                return false;
            };
            mesh.indices.as_chunks::<3>().0.iter().any(|indices| {
                let [a, b, c] = indices.map(|i| &mesh.vertices[i as usize]);
                let ab = b.pos - a.pos;
                let ac = c.pos - a.pos;
                let cross = |a: egui::Vec2, b: egui::Vec2| a.x * b.y - a.y * b.x;
                let area = cross(ab, ac);
                if area.abs() < 1e-6 {
                    return false;
                }
                let delta = point - a.pos;
                let u = cross(delta, ac) / area;
                let v = cross(ab, delta) / area;
                let w = 1. - u - v;
                u >= 0.
                    && v >= 0.
                    && w >= 0.
                    && w * f32::from(a.color.a())
                        + u * f32::from(b.color.a())
                        + v * f32::from(c.color.a())
                        > 1.
            })
        })
    }
}
