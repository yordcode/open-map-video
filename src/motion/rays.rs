//! Directional and radial streaks sampled from the graphic's own geometry and textures.
use super::*;
use egui::{Color32, TextureId, epaint::WHITE_UV};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Spread {
    #[default]
    Radial,
    Directional,
}
impl Spread {
    pub(super) const ALL: [(Self, &'static str); 2] = [
        (Self::Radial, "All around"),
        (Self::Directional, "One direction"),
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub brightness: f32,
    pub length: f32,
    pub spread: Spread,
    pub direction: i16,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            brightness: 1.,
            length: 0.55,
            spread: Spread::Radial,
            direction: 0,
        }
    }
}
impl Settings {
    pub(super) fn normalize(&mut self) {
        self.brightness = bounded(self.brightness, 0., 2., 1.);
        self.length = bounded(self.length, 0., 1.5, 0.55);
        self.direction = self.direction.clamp(-180, 180);
    }
}

pub(super) fn paint(
    cues: &[Option<(Settings, f32)>; 2],
    p: &Painter,
    from: ShapeIdx,
    bounds: Rect,
    photos: &[photo::Textures],
) -> bool {
    let span = (bounds.width() * bounds.height()).sqrt().max(1.);
    let radius = (bounds.size().length() * 0.5).max(1.);
    let font = sweep::font_edges(p.ctx());
    crate::surface_clip::project_stack(p, from, p.clip_rect(), |mesh, limit, planes| {
        let photo = photos.iter().find(|m| m.source == mesh.texture_id);
        let glyph = mesh.texture_id == TextureId::default()
            && mesh.vertices.iter().any(|v| v.uv != WHITE_UV);
        let edge = photo.and_then(|m| m.edge).or(glyph.then_some(font));
        let vertices = mesh.vertices.len();
        if vertices > limit {
            return None;
        }
        if vertices == 0 {
            return Some(());
        }
        let per_sample = vertices * (1 + usize::from(edge.is_some()));
        let max_samples = (limit - vertices) / per_sample / cues.iter().flatten().count().max(1);
        for (settings, phase) in cues.iter().flatten() {
            let pulse = (std::f32::consts::PI * phase).sin();
            let length = settings.length * span * (0.30 + 0.70 * pulse);
            let direction = Vec2::angled(f32::from(settings.direction).to_radians());
            let samples = ((length / 1.6).ceil() as usize)
                .clamp(12, 64)
                .min(max_samples);
            for i in (1..=samples).rev() {
                let fraction = i as f32 / samples as f32;
                let strength = settings.brightness * pulse * (1. - 0.92 * fraction).powi(2) * 3.
                    / samples.max(12) as f32;
                let mut light = mesh.clone();
                for v in &mut light.vertices {
                    let offset = match settings.spread {
                        Spread::Radial => (v.pos - bounds.center()) * (length / radius),
                        Spread::Directional => direction * length,
                    };
                    v.pos += offset * fraction;
                    let [r, g, b, _] = v.color.to_array();
                    let [r, g, b] = [r, g, b].map(|c| (f32::from(c) * strength).round() as u8);
                    v.color = Color32::from_rgba_premultiplied(r, g, b, 0);
                }
                if let Some(edge) = edge {
                    let mut contour = light.clone();
                    contour.texture_id = edge;
                    for (target, source) in contour.vertices.iter_mut().zip(&mesh.vertices) {
                        let a = (f32::from(source.color.a()) * strength * 0.8).round() as u8;
                        target.color = Color32::from_rgba_premultiplied(a, a, a, 0);
                    }
                    planes[0].push(contour);
                }
                planes[0].push(light);
            }
        }
        planes[1].push(mesh.clone());
        Some(())
    })
}
