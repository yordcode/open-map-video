//! Project a TextFX composition while retaining its vector geometry and font atlas.
use crate::{
    scene,
    surface_clip::{ClipSet, Grid, MAX_VERTICES},
    warp::{Projection, Warp},
};
use egui::{Mesh, Painter, Pos2, Rect, Vec2, emath::Rot2, layers::ShapeIdx, vec2};

#[derive(Clone, Copy, Debug)]
pub(crate) struct Plane {
    origin: Pos2,
    rotation: Rot2,
    source: Rect,
}

impl Plane {
    pub(crate) fn new(origin: Pos2, rotation: Rot2, half: Vec2) -> Self {
        Self {
            origin,
            rotation,
            source: Rect::from_center_size(Pos2::ZERO, half * 2.),
        }
    }

    fn local(self, screen: Pos2) -> Pos2 {
        (self.rotation.inverse() * (screen - self.origin)).to_pos2()
    }

    fn screen(self, local: Pos2) -> Pos2 {
        self.origin + self.rotation * local.to_vec2()
    }

    pub(crate) fn uv(self, screen: Pos2) -> [f32; 2] {
        let local = self.local(screen);
        self.source_uv(local)
    }

    fn source_uv(self, local: Pos2) -> [f32; 2] {
        [
            (local.x - self.source.left()) / self.source.width(),
            (local.y - self.source.top()) / self.source.height(),
        ]
    }

    fn point(self, uv: [f32; 2]) -> Pos2 {
        self.screen(self.source.min + self.source.size() * vec2(uv[0], uv[1]))
    }

    pub(crate) fn quad(self, warp: &Warp) -> [Pos2; 4] {
        warp.corners.map(|uv| self.point(uv))
    }

    fn project(self, projection: &Projection, source: Pos2) -> Option<Pos2> {
        let uv = self.source_uv(source);
        let mapped = projection.project(uv.map(f64::from))?;
        let point = self.point(mapped.map(|v| v as f32));
        point.is_finite().then_some(point)
    }

    pub(crate) fn paint(
        self,
        painter: &Painter,
        first: ShapeIdx,
        projection: &Projection,
        source_rotation: Rot2,
    ) -> Rect {
        self.paint_mapped(painter, first, Some(projection), source_rotation, |point| {
            point
        })
    }

    /// Deform the source composition in local coordinates before applying any perspective.
    pub(crate) fn paint_mapped(
        self,
        painter: &Painter,
        first: ShapeIdx,
        projection: Option<&Projection>,
        source_rotation: Rot2,
        map: impl Fn(Pos2) -> Pos2,
    ) -> Rect {
        let divisions = |size: f32| ((size / 24.).ceil() as usize).clamp(4, 48);
        // Subdivide atlas triangles before projection so their UVs and antialiasing follow the warp.
        let clip = ClipSet::grid(Grid {
            bounds: self.source,
            cols: divisions(self.source.width()),
            rows: divisions(self.source.height()),
        });
        let inverse = source_rotation.inverse();
        let mut visible = Rect::NOTHING;
        scene::map_composition_meshes(painter, first, true, |mut mesh| {
            for vertex in &mut mesh.vertices {
                vertex.pos = (inverse * (vertex.pos - self.origin)).to_pos2();
            }
            let mut mesh = clip
                .as_ref()
                .and_then(|clip| clip.clip_map(&mesh, MAX_VERTICES, |_, _| {}))
                .unwrap_or_else(|| scene::clip_composition_mesh(&mesh, self.source));
            for vertex in &mut mesh.vertices {
                let local = map(vertex.pos);
                if let Some(projection) = projection {
                    let Some(point) = self.project(projection, local) else {
                        return Mesh::with_texture(mesh.texture_id);
                    };
                    vertex.pos = point;
                } else {
                    vertex.pos = self.screen(local);
                }
            }
            if !mesh.indices.is_empty() {
                visible = visible.union(mesh.calc_bounds());
            }
            mesh
        });
        visible
    }

    pub(crate) fn hit_bounds(self, projection: &Projection, half: Vec2) -> Rect {
        let corners = [
            vec2(-half.x, -half.y),
            vec2(half.x, -half.y),
            half,
            vec2(-half.x, half.y),
        ];
        let points = corners.map(|p| {
            self.project(projection, p.to_pos2())
                .unwrap_or_else(|| self.screen(p.to_pos2()))
        });
        Rect::from_points(&points)
    }
}
