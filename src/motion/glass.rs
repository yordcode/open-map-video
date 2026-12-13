//! Polarization changes visibility and interference colour without changing artwork alpha.
use super::*;
use crate::surface_clip::ClipSet;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Polarized {
    pub rotation: f32,
    pub sheen: f32,
    pub rainbow: f32,
    pub glass: bool,
}

impl Default for Polarized {
    fn default() -> Self {
        Self {
            rotation: 1.,
            sheen: 0.34,
            rainbow: 1.,
            glass: true,
        }
    }
}

impl Polarized {
    pub(super) fn normalize(&mut self) {
        self.rotation = bounded(self.rotation, 0.25, 3., 1.);
        self.sheen = bounded(self.sheen, 0., 1., 0.34);
        self.rainbow = bounded(self.rainbow, 0., 2., 1.);
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Glass {
    phase: f32,
    lock: f32,
    visible: f32,
    settings: Polarized,
}

impl Glass {
    pub(super) fn new(settings: Polarized, visible: f32) -> Self {
        let phase = (1. - visible) * settings.rotation * std::f32::consts::FRAC_PI_2;
        Self {
            phase,
            lock: phase.cos().powi(6),
            visible,
            settings,
        }
    }

    pub(super) fn opacity(self) -> f32 {
        let glint = self.settings.sheen * (1. - self.lock) * 0.64;
        (self.lock + glint) * (self.visible * 8.).min(1.)
    }

    fn color(self, uv: Vec2) -> ([f32; 3], [u8; 3]) {
        use std::f32::consts::TAU;
        let offset = (uv.x + uv.y * 0.55) * TAU * 1.18 + self.phase * 2.2;
        let tint =
            std::array::from_fn(|i| (132. + 118. * (offset + i as f32 * TAU / 3.).cos()) as u8);
        let interference = (1. - self.lock) * self.settings.rainbow * 0.82;
        let rim = uv.x + 0.32 * uv.y - self.visible;
        let reflection = if self.settings.glass {
            0.64 * (-90. * rim * rim).exp() * (1. - self.lock) * self.settings.sheen
        } else {
            0.
        };
        ([1., interference.min(1. - reflection), reflection], tint)
    }

    pub(super) fn paint(
        self,
        painter: &Painter,
        from: ShapeIdx,
        bounds: Rect,
        photos: &[photo::Textures],
    ) -> bool {
        // Slice the source so the rainbow is continuous across large, solid meshes.
        let cells = (0..8)
            .flat_map(|y| {
                (0..16).map(move |x| {
                    let point = |x: usize, y: usize| {
                        bounds.min + bounds.size() * egui::vec2(x as f32 / 16., y as f32 / 8.)
                    };
                    vec![
                        point(x, y),
                        point(x + 1, y),
                        point(x + 1, y + 1),
                        point(x, y + 1),
                    ]
                })
            })
            .collect();
        let Some(clip) = ClipSet::new(cells) else {
            return false;
        };
        clip.apply_shaded(painter, from, |mesh| {
            let matte = photos.iter().copied().find(|m| m.source == mesh.texture_id);
            reveal::shade_mesh(mesh, matte, |pos| {
                self.color((pos - bounds.min) / bounds.size())
            })
        })
    }
}
