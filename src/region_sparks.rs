//! Seeded sparks from the authored outline or from the region's filled area.
use crate::{
    project::Region,
    region::{FillFrame, along_paths, triangulate_with_holes, whiten},
    region_controls::FirePalette,
    region_particles::Appearance,
    scene::rgba,
};
use egui::{Color32, Painter, Pos2, Stroke, Vec2};
use std::f32::consts::FRAC_PI_2;

pub(crate) fn palette_colour(palette: FirePalette, border: [u8; 4]) -> [u8; 4] {
    if palette == FirePalette::Original {
        whiten(border, 0.7)
    } else {
        palette.colors().1
    }
}

pub(crate) struct Outline<'a> {
    pub paths: &'a [(f32, Vec<[f64; 2]>)],
    pub length: f32,
    pub centre: Pos2,
}

pub(crate) fn paint(
    appearance: &Appearance,
    painter: &Painter,
    region: &Region,
    frame: FillFrame<'_>,
    outline: Outline<'_>,
) {
    let Some((age, fade)) = appearance.sample(frame.elapsed) else {
        return;
    };
    let controls = &region.controls;
    let alpha = frame.alpha * fade * controls.spark_brightness;
    let colour = appearance.colour(palette_colour(controls.palette, region.border));
    if alpha <= 0. || colour[3] == 0 || controls.spark_count == 0 || frame.scale <= 0. {
        return;
    }
    let area = controls
        .spark_area
        .then(|| Area::new(frame.outer, frame.holes));
    let radius = controls.spark_size * frame.scale;
    for index in 0..controls.spark_count {
        let noise = |channel| appearance.noise(index, channel);
        let cycle = (noise(2) + age * controls.spark_speed * (0.6 + 0.6 * noise(3))).rem_euclid(1.);
        let from = match &area {
            Some(area) => area.sample(noise(1), noise(11), noise(12)),
            None => along_paths(outline.paths, outline.length * noise(1)),
        };
        let Some(from) = from else { continue };
        let direction = if controls.spark_rise {
            -FRAC_PI_2
        } else {
            (from - outline.centre).angle()
        };
        let direction = Vec2::angled(direction + (noise(4) - 0.5) * controls.spark_spread);
        let distance = cycle * (24. + 30. * noise(5)) * frame.scale * controls.spark_reach;
        let head = from + direction * distance;
        let colour = rgba(colour, alpha * (1. - cycle));
        if colour == Color32::TRANSPARENT {
            continue;
        }
        let tail = distance - controls.spark_trail * frame.scale;
        if tail >= distance || distance <= 0. {
            painter.circle_filled(head, radius * 0.5, colour);
        } else {
            painter.line_segment(
                [from + direction * tail.max(0.), head],
                Stroke::new(radius, colour),
            );
        }
    }
}

struct Area {
    cumulative: Vec<(f64, [Pos2; 3])>,
    total: f64,
}

impl Area {
    fn new(outer: &[Pos2], holes: &[Vec<Pos2>]) -> Self {
        let (vertices, indices) = triangulate_with_holes(outer, holes);
        let mut total = 0.;
        let cumulative = indices
            .as_chunks::<3>()
            .0
            .iter()
            .filter_map(|indices| {
                let points = indices.map(|index| vertices[index as usize]);
                let [a, b, c] = points;
                let area = ((b.x - a.x) as f64 * (c.y - a.y) as f64
                    - (b.y - a.y) as f64 * (c.x - a.x) as f64)
                    .abs();
                if area <= 0. || !area.is_finite() {
                    return None;
                }
                total += area;
                Some((total, points))
            })
            .collect();
        Self { cumulative, total }
    }

    fn sample(&self, pick: f32, along: f32, across: f32) -> Option<Pos2> {
        let index = self
            .cumulative
            .partition_point(|(stop, _)| *stop < self.total * f64::from(pick));
        let (_, [a, b, c]) = *self.cumulative.get(index)?;
        Some(a.lerp(b.lerp(c, across), along.sqrt()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::region::{inside, rect_points};

    #[test]
    fn area_sources_fill_narrow_regions_without_spawning_in_holes() {
        let outer = rect_points(Pos2::ZERO, Pos2::new(100., 100.));
        let hole = rect_points(Pos2::new(0.5, 0.5), Pos2::new(99.5, 99.5));
        let area = Area::new(&outer, std::slice::from_ref(&hole));
        for i in 1..1000 {
            let source = area.sample(i as f32 / 1000., 0.45, 0.35).unwrap();
            assert!(inside(&outer, source));
            assert!(!inside(&hole, source));
        }
    }
}
