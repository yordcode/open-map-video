//! Retain recent GPU tile textures while protecting everything used by the current draw pass.
use crate::{map_palette::Palette, tiles::TileKey};
use egui::{ColorImage, Painter, TextureHandle, TextureId, TextureOptions};
use std::{
    collections::HashMap,
    sync::{Arc, Weak},
};

const RETAINED_BYTES: usize = 192 * 1024 * 1024;
const RETAINED_TEXTURES: usize = 512;

struct Texture {
    handle: TextureHandle,
    source: Weak<ColorImage>,
    last_frame: u64,
    bytes: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum TileColors {
    Original,
    Palette(Palette),
    Terrain,
}

#[derive(Default)]
pub(super) struct MapTextures {
    loaded: HashMap<(TileKey, TileColors), Texture>,
    frame: u64,
    bytes: usize,
}

impl MapTextures {
    pub fn begin(&mut self) {
        self.frame += 1;
    }

    pub fn get(
        &mut self,
        painter: &Painter,
        key: TileKey,
        image: Arc<ColorImage>,
        colors: TileColors,
    ) -> TextureId {
        let key = (key, colors);
        if let Some(texture) = self.loaded.get_mut(&key)
            && (texture.last_frame == self.frame
                || std::ptr::eq(texture.source.as_ptr(), Arc::as_ptr(&image)))
        {
            texture.last_frame = self.frame;
            return texture.handle.id();
        }
        // Four RGBA bytes per pixel, plus the mip chain.
        let bytes = image.pixels.len() * 16 / 3;
        let source = Arc::downgrade(&image);
        let options = TextureOptions {
            mipmap_mode: Some(egui::TextureFilter::Linear),
            ..TextureOptions::LINEAR
        };
        let image = match colors {
            TileColors::Original => image,
            TileColors::Palette(palette) => {
                let mut recolored = (*image).clone();
                crate::map_palette::apply(&mut recolored, palette);
                Arc::new(recolored)
            }
            TileColors::Terrain => {
                let mut shaded = (*image).clone();
                crate::terrain::shade(&mut shaded, key.0.id);
                Arc::new(shaded)
            }
        };
        let handle = painter
            .ctx()
            .load_texture(format!("{key:?}"), image, options);
        let id = handle.id();
        if let Some(previous) = self.loaded.insert(
            key,
            Texture {
                handle,
                source,
                last_frame: self.frame,
                bytes,
            },
        ) {
            self.bytes -= previous.bytes;
        }
        self.bytes += bytes;
        id
    }

    pub fn finish(&mut self) {
        self.trim(RETAINED_BYTES, RETAINED_TEXTURES);
    }

    fn trim(&mut self, max_bytes: usize, max_textures: usize) {
        if self.bytes <= max_bytes && self.loaded.len() <= max_textures {
            return;
        }
        let mut old: Vec<_> = self
            .loaded
            .iter()
            .filter_map(|(&key, texture)| {
                (texture.last_frame != self.frame).then_some((key, texture.last_frame))
            })
            .collect();
        old.sort_by_key(|(_, frame)| *frame);
        for (key, _) in old {
            if self.bytes <= max_bytes && self.loaded.len() <= max_textures {
                break;
            }
            if let Some(texture) = self.loaded.remove(&key) {
                self.bytes -= texture.bytes;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geo::TileId;

    #[test]
    fn different_palettes_reuse_one_raw_tile_without_aliasing_textures() {
        let ctx = egui::Context::default();
        let key = TileKey {
            url: "map",
            id: TileId { z: 0, x: 0, y: 0 },
        };
        let source = Arc::new(ColorImage::filled([2, 2], egui::Color32::from_gray(200)));
        let palettes = [
            TileColors::Palette(crate::project::MapStyle::Sand.palette().unwrap()),
            TileColors::Palette(crate::project::MapStyle::Slate.palette().unwrap()),
            TileColors::Original,
        ];
        let mut cache = MapTextures::default();
        let mut output = ctx.run_ui(Default::default(), |ui| {
            cache.begin();
            let ids = palettes.map(|palette| cache.get(ui.painter(), key, source.clone(), palette));
            assert!(ids[0] != ids[1] && ids[1] != ids[2] && ids[0] != ids[2]);
            cache.begin();
            assert_eq!(
                ids,
                palettes.map(|palette| cache.get(ui.painter(), key, source.clone(), palette))
            );
        });
        output.textures_delta.clear();
        assert_eq!(source.pixels[0], egui::Color32::from_gray(200));
    }

    #[test]
    fn evicts_inactive_gpu_tiles_without_freeing_textures_in_the_draw_pass() {
        let ctx = egui::Context::default();
        let key = |x| TileKey {
            url: "map",
            id: TileId { z: 3, x, y: 0 },
        };
        let image = Arc::new(ColorImage::filled([2, 2], egui::Color32::WHITE));
        let mut cache = MapTextures::default();
        ctx.run_ui(Default::default(), |ui| {
            cache.begin();
            let kept = cache.get(ui.painter(), key(1), image.clone(), TileColors::Original);
            cache.get(ui.painter(), key(2), image.clone(), TileColors::Original);
            cache.trim(1, 1);
            assert_eq!(cache.loaded.len(), 2);
            cache.begin();
            assert_eq!(
                kept,
                cache.get(ui.painter(), key(1), image.clone(), TileColors::Original)
            );
            cache.trim(1, 1);
            assert!(cache.loaded.contains_key(&(key(1), TileColors::Original)));
            assert!(!cache.loaded.contains_key(&(key(2), TileColors::Original)));
            assert_eq!(cache.loaded.len(), 1);
        })
        .textures_delta
        .clear();
    }
}
