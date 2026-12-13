//! Textured particles cut from a resolution-independent grid.
use super::{sections::Piece, snap::noise, *};
use crate::surface_clip::{ClipSet, Grid, project_stack};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub spread: f32,
    pub size: u8,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            spread: 1.,
            size: 5,
        }
    }
}
impl Settings {
    pub(super) fn normalize(&mut self) {
        self.spread = bounded(self.spread, 0., 2.5, 1.);
        self.size = self.size.clamp(2, 18);
    }

    fn grid(self, bounds: Rect, height: f32) -> Grid {
        // The cap applies before tessellation. Wide images still scatter without
        // exhausting the shared scene vertex budget.
        const MAX_TILES: usize = 8_192;
        let size = (f32::from(self.size) * height / 1080.).max(0.35);
        let count = |span: f32| (span / size).ceil().clamp(1., MAX_TILES as f32) as usize;
        let cols = count(bounds.width());
        let rows = count(bounds.height());
        let factor = ((cols * rows) as f32 / MAX_TILES as f32).sqrt().max(1.);
        Grid {
            bounds,
            cols: (cols as f32 / factor).floor().max(1.) as usize,
            rows: (rows as f32 / factor).floor().max(1.) as usize,
        }
    }

    fn tile(self, source: Rect, span: f32, phase: f32, index: u32) -> (Piece, f32) {
        let arrival = 0.53 + 0.43 * noise(index, 11);
        let remaining = (1. - phase / arrival).clamp(0., 1.);
        let angle = std::f32::consts::TAU * noise(index, 12);
        let length = (0.20 + 0.8 * noise(index, 13)) * self.spread * span;
        let offset = (Vec2::angled(angle) * length + Vec2::Y * (span * 0.14 * self.spread))
            * remaining.powi(2);
        let scale = 1. - (0.48 + 0.24 * noise(index, 14)) * remaining;
        let target = Rect::from_center_size(source.center() + offset, source.size() * scale);
        let opacity = (1. - remaining).min(0.65) / 0.65;
        (Piece::Tile { source, target }, opacity)
    }

    pub(super) fn paint(
        self,
        p: &Painter,
        from: ShapeIdx,
        bounds: Rect,
        height: f32,
        phase: f32,
        hit: &mut Hit,
    ) -> bool {
        let grid = self.grid(bounds, height);
        let Some(clip) = ClipSet::grid(grid) else {
            return false;
        };
        let span = (bounds.width() * bounds.height()).sqrt();
        let tiles: Vec<_> = (0..grid.rows * grid.cols)
            .map(|i| self.tile(grid.cell(i), span, phase, i as u32))
            .collect();
        let mut used = vec![false; tiles.len()];
        let outer = p.clip_rect();
        if !project_stack(p, from, outer, |mesh, limit, output| {
            output[0].push(clip.clip_map(mesh, limit, |index, v| {
                let (tile, opacity) = &tiles[index];
                v.pos = tile.project(v.pos).0;
                v.color = v.color.gamma_multiply(*opacity);
                used[index] = true;
            })?);
            Some(())
        }) {
            return false;
        }
        let pieces = tiles
            .into_iter()
            .zip(used)
            .filter_map(|((piece, _), used)| used.then_some(piece))
            .collect();
        sections::update_hit(pieces, outer, hit);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn particle_size_sets_coverage_and_spread_keeps_the_source_piece() {
        let bounds = Rect::from_min_size(egui::pos2(12., 20.), egui::vec2(320., 180.));
        let defaults = Settings::default();
        let fine = defaults.grid(bounds, 1080.);
        let coarse = Settings {
            size: 10,
            ..defaults
        }
        .grid(bounds, 1080.);
        assert_eq!((fine.cols, fine.rows), (64, 36));
        assert_eq!((coarse.cols, coarse.rows), (32, 18));
        let huge = Settings {
            size: 2,
            ..defaults
        }
        .grid(bounds.expand(1000.), 1080.);
        assert!(huge.cols * huge.rows <= 8192);
        let cell = fine.cell(15);
        let (still, alpha) = Settings {
            spread: 0.,
            ..defaults
        }
        .tile(cell, 240., 0.42, 15);
        let (moving, moving_alpha) = defaults.tile(cell, 240., 0.42, 15);
        let point = cell.center();
        assert!(still.project(point).0.distance(point) < 1e-5);
        assert!(moving.project(point).0.distance(point) > 5.);
        assert_eq!(alpha, moving_alpha);
        let (rested, opacity) = defaults.tile(cell, 240., 0.98, 15);
        assert!(rested.project(point).0.distance(point) < 1e-5);
        assert_eq!(opacity, 1.);
    }
}
