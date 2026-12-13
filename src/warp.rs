//! Projective media quads. Corner coordinates are relative to the original image plane.
use glam::{DMat3, DVec3};
use serde::{Deserialize, Serialize};
pub const UNIT: [[f32; 2]; 4] = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Warp {
    pub corners: [[f32; 2]; 4],
    pub locked: [bool; 4],
}
impl Default for Warp {
    fn default() -> Self {
        Self {
            corners: UNIT,
            locked: [false; 4],
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Part {
    Corner(usize),
    Edge(usize),
    Plane,
}
#[derive(Clone, Copy)]
pub struct Projection {
    matrix: DMat3,
    inverse: DMat3,
}
impl Projection {
    pub fn new(q: [[f64; 2]; 4]) -> Option<Self> {
        if !q.iter().flatten().all(|v| v.is_finite()) {
            return None;
        }
        let extent = q.iter().flatten().map(|v| v.abs()).fold(1.0, f64::max);
        let eps = extent * extent * 1e-14;
        for i in 0..4 {
            let (a, b, c) = (q[i], q[(i + 1) % 4], q[(i + 2) % 4]);
            if (b[0] - a[0]) * (c[1] - b[1]) - (b[1] - a[1]) * (c[0] - b[0]) <= eps {
                return None;
            }
        }
        let (dx1, dx2, dx3) = (
            q[1][0] - q[2][0],
            q[3][0] - q[2][0],
            q[0][0] - q[1][0] + q[2][0] - q[3][0],
        );
        let (dy1, dy2, dy3) = (
            q[1][1] - q[2][1],
            q[3][1] - q[2][1],
            q[0][1] - q[1][1] + q[2][1] - q[3][1],
        );
        let (g, h) = if dx3.abs() + dy3.abs() < 1e-12 {
            (0.0, 0.0)
        } else {
            let det = dx1 * dy2 - dx2 * dy1;
            if det.abs() < 1e-18 {
                return None;
            }
            ((dx3 * dy2 - dx2 * dy3) / det, (dx1 * dy3 - dx3 * dy1) / det)
        };
        if [1.0, 1.0 + g, 1.0 + h, 1.0 + g + h]
            .iter()
            .any(|v| *v <= 1e-9)
        {
            return None;
        }
        let matrix = DMat3::from_cols_array(&[
            q[1][0] - q[0][0] + g * q[1][0],
            q[1][1] - q[0][1] + g * q[1][1],
            g,
            q[3][0] - q[0][0] + h * q[3][0],
            q[3][1] - q[0][1] + h * q[3][1],
            h,
            q[0][0],
            q[0][1],
            1.0,
        ]);
        if matrix.determinant().abs() < 1e-18 {
            return None;
        }
        let inverse = matrix.inverse();
        Some(Self { matrix, inverse })
    }
    fn apply(matrix: DMat3, point: [f64; 2]) -> Option<[f64; 2]> {
        let p = matrix * DVec3::new(point[0], point[1], 1.0);
        if !p.is_finite() || p.z.abs() < 1e-12 {
            return None;
        }
        Some([p.x / p.z, p.y / p.z])
    }
    pub fn project(&self, point: [f64; 2]) -> Option<[f64; 2]> {
        Self::apply(self.matrix, point)
    }
    pub fn inverse(&self, point: [f64; 2]) -> Option<[f64; 2]> {
        Self::apply(self.inverse, point)
    }
}
impl Warp {
    pub fn valid(&self) -> bool {
        self.corners
            .iter()
            .flatten()
            .all(|v| v.is_finite() && (-2.0..=3.0).contains(v))
            && self.projection().is_some()
    }
    pub(crate) fn projection(&self) -> Option<Projection> {
        Projection::new(self.corners.map(|p| [p[0] as f64, p[1] as f64]))
    }
    pub fn project(&self, uv: [f32; 2]) -> Option<[f32; 2]> {
        self.projection()?
            .project([uv[0] as f64, uv[1] as f64])
            .map(|p| [p[0] as f32, p[1] as f32])
    }
    pub fn inverse(&self, point: [f32; 2]) -> Option<[f32; 2]> {
        self.projection()?
            .inverse([point[0] as f64, point[1] as f64])
            .map(|p| [p[0] as f32, p[1] as f32])
    }
    pub fn normalize(&mut self) {
        if !self.valid() {
            self.corners = UNIT;
        }
    }
    pub fn moved(&self, part: Part, delta: [f32; 2]) -> Option<Self> {
        let indices = match part {
            Part::Corner(i) if i < 4 => vec![i],
            Part::Edge(i) if i < 4 => vec![i, (i + 1) % 4],
            Part::Plane => (0..4).collect(),
            _ => return None,
        };
        if indices.iter().any(|i| self.locked[*i]) {
            return None;
        }
        let mut next = self.clone();
        for i in indices {
            next.corners[i][0] += delta[0];
            next.corners[i][1] += delta[1];
        }
        next.valid().then_some(next)
    }
}
pub fn inspector(ui: &mut egui::Ui, warp: &mut Warp) {
    ui.collapsing("Perspective warp", |ui| {
        let mut next = warp.clone();
        for (i, label) in ["Top left", "Top right", "Bottom right", "Bottom left"]
            .into_iter()
            .enumerate()
        {
            ui.push_id(i, |ui| {
                ui.horizontal(|ui| {
                    ui.label(label);
                    ui.checkbox(&mut next.locked[i], "Lock");
                });
                ui.add_enabled_ui(!next.locked[i], |ui| {
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::DragValue::new(&mut next.corners[i][0])
                                .speed(0.01)
                                .range(-2.0..=3.0)
                                .prefix("X "),
                        );
                        ui.add(
                            egui::DragValue::new(&mut next.corners[i][1])
                                .speed(0.01)
                                .range(-2.0..=3.0)
                                .prefix("Y "),
                        );
                    });
                });
            });
        }
        if next.valid() {
            *warp = next;
        } else {
            ui.weak("Keep the four corners in a convex outline.");
        }
        if ui.button("Reset perspective").clicked() {
            *warp = Warp::default();
        }
    });
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn perspective_maps_corners_and_roundtrips_interior() {
        let warp = Warp {
            corners: [[0.1, 0.0], [0.9, 0.15], [1.1, 1.0], [-0.2, 0.8]],
            ..Default::default()
        };
        for (uv, wanted) in UNIT.into_iter().zip(warp.corners) {
            let got = warp.project(uv).unwrap();
            assert!((got[0] - wanted[0]).abs() < 1e-5 && (got[1] - wanted[1]).abs() < 1e-5);
        }
        for uv in [[0.2, 0.3], [0.8, 0.6], [0.5, 0.5]] {
            let got = warp.inverse(warp.project(uv).unwrap()).unwrap();
            assert!((got[0] - uv[0]).abs() < 1e-5 && (got[1] - uv[1]).abs() < 1e-5);
        }
    }
    #[test]
    fn rejects_bowties_and_respects_corner_locks() {
        let mut warp = Warp::default();
        warp.corners.swap(1, 2);
        assert!(!warp.valid());
        warp.normalize();
        assert_eq!(warp.corners, UNIT);
        warp.locked[0] = true;
        assert!(warp.moved(Part::Corner(0), [0.1, 0.1]).is_none());
        assert!(warp.moved(Part::Edge(0), [0.1, 0.1]).is_none());
        assert!(warp.moved(Part::Plane, [0.1, 0.1]).is_none());
        assert!(warp.moved(Part::Corner(2), [0.1, 0.1]).is_some());
    }
    #[test]
    fn edge_and_plane_translation_preserve_shape() {
        let warp = Warp::default();
        let edge = warp.moved(Part::Edge(0), [0.0, 0.2]).unwrap();
        assert_eq!(edge.corners[0], [0.0, 0.2]);
        assert_eq!(edge.corners[1], [1.0, 0.2]);
        assert_eq!(edge.corners[2], [1.0, 1.0]);
        let plane = warp.moved(Part::Plane, [0.2, 0.1]).unwrap();
        for (a, b) in UNIT.into_iter().zip(plane.corners) {
            assert!((b[0] - a[0] - 0.2).abs() < 1e-5);
        }
    }
}
