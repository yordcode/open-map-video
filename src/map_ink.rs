//! Screen-space ink wash for the incoming map tiles of a camera leg.
use crate::surface_clip::ClipSet;
use egui::{Color32, Mesh, Rect, pos2};

const ROWS: usize = 64;

pub(crate) struct Ink {
    pub reveal: ClipSet,
    pub wash: Mesh,
}

pub(crate) fn frame(rect: Rect, progress: f32) -> Option<Ink> {
    if !rect.is_finite() || !rect.is_positive() {
        return None;
    }
    let phase = progress.clamp(0., 1.);
    let edges: [f32; ROWS + 1] = std::array::from_fn(|i| {
        let v = i as f32 / ROWS as f32;
        let s = std::f32::consts::TAU * v;
        egui::lerp(-0.28..=1.30, phase)
            + 0.132 * (v - 0.5)
            + 0.043 * (s * 2. - phase * 2.4).sin()
            + 0.022 * (s * 5. + 2.2).sin()
            + 0.010 * (s * 12. - phase * 3.5).sin()
            + 0.004 * (s * 24. + 1.1).sin()
    });
    let point = |row: usize, x: f32| {
        pos2(
            rect.left() + x * rect.width(),
            rect.top() + row as f32 / ROWS as f32 * rect.height(),
        )
    };
    // Keep the full incoming style immediately behind the opaque core. The
    // soft sides of the wash let the maps show through at the two edges.
    let reveal = ClipSet::new(
        edges
            .array_windows()
            .enumerate()
            .map(|(row, &[a, b])| {
                vec![
                    point(row, -0.5),
                    point(row, a),
                    point(row + 1, b),
                    point(row + 1, -0.5),
                ]
            })
            .collect(),
    )?;
    const STOPS: [(f32, u8); 6] = [
        (-0.132, 0),
        (-0.085, 72),
        (-0.033, 236),
        (0.012, 255),
        (0.045, 157),
        (0.078, 0),
    ];
    let mut wash = Mesh::default();
    for (row, &edge) in edges.iter().enumerate() {
        for (col, (offset, opacity)) in STOPS.into_iter().enumerate() {
            let texture = (0.71
                + 0.29
                    * (row as f32 * 1.16 + col as f32 * 0.77 + phase * 4.)
                        .sin()
                        .abs())
            .min(1.);
            let strength = if (2..=3).contains(&col) { 1. } else { texture };
            wash.colored_vertex(
                point(row, edge + offset),
                Color32::from_black_alpha((f32::from(opacity) * strength) as u8),
            );
        }
    }
    for row in 0..ROWS {
        for col in 0..STOPS.len() - 1 {
            let a = (row * STOPS.len() + col) as u32;
            let b = a + STOPS.len() as u32;
            wash.add_triangle(a, a + 1, b + 1);
            wash.add_triangle(a, b + 1, b);
        }
    }
    Some(Ink { reveal, wash })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn first_and_last_ink_frames_cover_neither_and_then_all_of_the_new_map() {
        let rect = Rect::from_min_max(pos2(12., 30.), pos2(512., 330.));
        let mut art = Mesh::default();
        art.add_colored_rect(rect, Color32::WHITE);
        let start = frame(rect, 0.).unwrap();
        let end = frame(rect, 1.).unwrap();
        assert!(start.reveal.clip(&art).unwrap().indices.is_empty());
        assert!(
            end.reveal
                .clip(&art)
                .unwrap()
                .calc_bounds()
                .contains_rect(rect.shrink(0.01))
        );
        assert!(start.wash.calc_bounds().right() < rect.left());
        assert!(end.wash.calc_bounds().left() > rect.right());
    }
}
