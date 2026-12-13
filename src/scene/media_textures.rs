use egui::{ColorImage, Painter, TextureHandle, TextureOptions};
use image::RgbaImage;
use std::collections::HashMap;

const RETAINED_BYTES: usize = 192 * 1024 * 1024;
const RETAINED_TEXTURES: usize = 128;

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub(super) enum Kind {
    Image,
    History,
    Overlay,
    Video,
}

struct Texture {
    handle: TextureHandle,
    last_pass: u64,
    bytes: usize,
}

#[derive(Default)]
pub(super) struct Cache {
    loaded: HashMap<(Kind, u64), Texture>,
    bytes: usize,
}

impl Cache {
    pub(super) fn get_or_load(
        &mut self,
        painter: &Painter,
        kind: Kind,
        hash: u64,
        load: impl FnOnce() -> Option<RgbaImage>,
    ) -> Option<TextureHandle> {
        let pass = painter.ctx().cumulative_pass_nr();
        let key = (kind, hash);
        if let Some(texture) = self.loaded.get_mut(&key) {
            texture.last_pass = pass;
            return Some(texture.handle.clone());
        }
        let image = load()?;
        let size = [image.width() as usize, image.height() as usize];
        let bytes = image.as_raw().len();
        let pixels = ColorImage::from_rgba_unmultiplied(size, image.as_raw());
        let handle = painter.ctx().load_texture(
            format!("{kind:?} {hash:x}"),
            pixels,
            TextureOptions::LINEAR,
        );
        self.loaded.insert(
            key,
            Texture {
                handle: handle.clone(),
                last_pass: pass,
                bytes,
            },
        );
        self.bytes += bytes;
        Some(handle)
    }

    pub(super) fn finish(&mut self, painter: &Painter) {
        self.trim(
            painter.ctx().cumulative_pass_nr(),
            RETAINED_BYTES,
            RETAINED_TEXTURES,
        );
    }

    fn trim(&mut self, pass: u64, max_bytes: usize, max_textures: usize) {
        if self.bytes <= max_bytes && self.loaded.len() <= max_textures {
            return;
        }
        // Earlier draws in this egui pass can still reference these texture IDs.
        let mut old: Vec<_> = self
            .loaded
            .iter()
            .filter_map(|(&key, texture)| {
                (texture.last_pass < pass).then_some((texture.last_pass, key))
            })
            .collect();
        old.sort_unstable();
        for (_, key) in old {
            if self.bytes <= max_bytes && self.loaded.len() <= max_textures {
                break;
            }
            if let Some(texture) = self.loaded.remove(&key) {
                self.bytes -= texture.bytes;
            }
        }
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.loaded.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retains_current_draws_and_evicts_the_least_recent_inactive_texture() {
        let ctx = egui::Context::default();
        let mut cache = Cache::default();
        let source = || Some(RgbaImage::from_pixel(2, 2, image::Rgba([1, 2, 3, 255])));
        let mut first = egui::TextureId::default();
        let mut processed = egui::TextureId::default();
        let mut first_frame = ctx.run_pass(Default::default(), |ctx| {
            let painter = ctx.layer_painter(egui::LayerId::background());
            let p = &painter;
            let pass = ctx.cumulative_pass_nr();
            first = cache.get_or_load(p, Kind::Image, 1, source).unwrap().id();
            processed = cache.get_or_load(p, Kind::Overlay, 1, source).unwrap().id();
            assert_ne!(first, processed);
            cache.trim(pass, 16, 1);
            assert_eq!(cache.len(), 2);
        });
        first_frame.textures_delta.clear();
        let mut output = ctx.run_pass(Default::default(), |ctx| {
            let painter = ctx.layer_painter(egui::LayerId::background());
            let p = &painter;
            let pass = ctx.cumulative_pass_nr();
            assert_eq!(
                cache
                    .get_or_load(p, Kind::Overlay, 1, || panic!("already loaded"))
                    .unwrap()
                    .id(),
                processed
            );
            let _ = cache.get_or_load(p, Kind::Video, 2, source).unwrap();
            cache.trim(pass, 32, 3);
            assert_eq!(cache.bytes, 32);
        });
        let freed = std::mem::take(&mut output.textures_delta.free);
        output.textures_delta.clear();
        assert_eq!(freed, [first].into_iter().collect());
        let mut output = ctx.run_pass(Default::default(), |ctx| {
            cache.trim(ctx.cumulative_pass_nr(), 32, 1);
            assert_eq!(cache.len(), 1);
            assert_eq!(cache.bytes, 16);
        });
        let freed = std::mem::take(&mut output.textures_delta.free);
        output.textures_delta.clear();
        assert_eq!(freed, [processed].into_iter().collect());
    }
}
