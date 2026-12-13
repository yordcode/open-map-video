use super::press;
use egui::{Color32, TextureHandle, TextureId};

/// All masks share UVs with the source photo. An opaque alpha mask uses the atlas white pixel.
#[derive(Clone, Copy)]
pub struct Textures {
    pub(super) source: TextureId,
    pub(super) alpha: Option<TextureId>,
    pub(super) plates: Option<[TextureId; 4]>,
    pub(super) edge: Option<TextureId>,
}
impl Textures {
    pub fn alpha_mask(self) -> Option<TextureId> {
        self.alpha
    }
}
struct PhotoMaps {
    pixels: usize,
    source: TextureId,
    alpha: Option<TextureHandle>,
    plates: Option<[TextureHandle; 4]>,
    edge: Option<TextureHandle>,
}
impl PhotoMaps {
    fn ids(&self) -> Textures {
        Textures {
            source: self.source,
            alpha: self.alpha.as_ref().map(TextureHandle::id),
            plates: self
                .plates
                .as_ref()
                .map(|maps| maps.each_ref().map(TextureHandle::id)),
            edge: self.edge.as_ref().map(TextureHandle::id),
        }
    }
}
#[derive(Default)]
pub struct Cache(Vec<PhotoMaps>);
impl Cache {
    pub fn for_photo(
        &mut self,
        ctx: &egui::Context,
        source: TextureId,
        encoded: &str,
        need_plates: bool,
        need_edges: bool,
    ) -> Option<Textures> {
        use base64::Engine as _;
        let index = self.0.iter().position(|m| m.source == source);
        if let Some(i) = index
            && (!need_plates || self.0[i].plates.is_some())
            && (!need_edges || self.0[i].edge.is_some())
        {
            return Some(self.0[i].ids());
        }
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .ok()?;
        let image = image::load_from_memory(&bytes).ok()?.to_rgba8();
        let plates = (need_plates && index.is_none_or(|i| self.0[i].plates.is_none()))
            .then(|| press::photo_textures(ctx, &image));
        let edge = (need_edges && index.is_none_or(|i| self.0[i].edge.is_none())).then(|| {
            let size = [image.width() as usize, image.height() as usize];
            let step = (size[0].max(size[1]) / 256).clamp(1, 6);
            ctx.load_texture(
                "motion-photo-edges",
                super::sweep::edge_image(size, step, |i| image.as_raw()[i * 4 + 3]),
                egui::TextureOptions::LINEAR,
            )
        });
        if let Some(i) = index {
            if plates.is_some() {
                self.0[i].plates = plates;
            }
            if edge.is_some() {
                self.0[i].edge = edge;
            }
            return Some(self.0[i].ids());
        }
        let alpha = if image.pixels().all(|p| p[3] == 255) {
            None
        } else {
            let size = [image.width() as usize, image.height() as usize];
            let pixels = image
                .pixels()
                .map(|p| Color32::from_rgba_premultiplied(p[3], p[3], p[3], p[3]))
                .collect();
            Some(ctx.load_texture(
                "motion-photo-alpha",
                egui::ColorImage::new(size, pixels),
                egui::TextureOptions::LINEAR,
            ))
        };
        let pixels = image.width() as usize * image.height() as usize;
        // Four full-sized callout photos or the equivalent area of small avatars.
        let budget = 4 * (crate::import::PHOTO_PX as usize).pow(2);
        let mut total = self.0.iter().map(|entry| entry.pixels).sum::<usize>() + pixels;
        while !self.0.is_empty() && (total > budget || self.0.len() >= 256) {
            total -= self.0.remove(0).pixels;
        }
        let maps = PhotoMaps {
            pixels,
            source,
            alpha,
            plates,
            edge,
        };
        let result = maps.ids();
        self.0.push(maps);
        Some(result)
    }
}
