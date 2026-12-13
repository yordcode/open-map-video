//! Saved projective maps from canonical footage coordinates to current footage coordinates.
use glam::{DMat3, DVec3};
use serde::{Deserialize, Serialize};
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Plane([f64; 9]);
impl Plane {
    pub fn from_matrix(mut matrix: DMat3) -> Option<Self> {
        let extent = matrix
            .to_cols_array()
            .iter()
            .map(|v| v.abs())
            .fold(0.0, f64::max);
        if !matrix.is_finite()
            || extent <= 1e-12
            || matrix.determinant().abs() <= 1e-12 * extent.powi(3)
        {
            return None;
        }
        let divisor = if matrix.z_axis.z > 1e-12 {
            matrix.z_axis.z
        } else {
            extent
        };
        matrix *= divisor.recip();
        Some(Self(matrix.to_cols_array()))
    }
    pub fn valid(self) -> bool {
        Self::from_matrix(DMat3::from_cols_array(&self.0)).is_some()
    }
    pub fn from_pose(pose: crate::tracking::Pose, aspect: f32) -> Option<Self> {
        if !aspect.is_finite()
            || aspect <= 0.0
            || !pose.scale.is_finite()
            || pose.scale <= 0.0
            || !pose.rotation.is_finite()
            || !pose.center.iter().all(|v| v.is_finite())
        {
            return None;
        }
        let (sin, cos) = (pose.rotation as f64).to_radians().sin_cos();
        let s = pose.scale as f64;
        let aspect = aspect as f64;
        let (a, b, c, d) = (s * cos, -s * sin * aspect, s * sin / aspect, s * cos);
        Self::from_matrix(DMat3::from_cols_array(&[
            a,
            c,
            0.0,
            b,
            d,
            0.0,
            pose.center[0] as f64 - (a + b) * 0.5,
            pose.center[1] as f64 - (c + d) * 0.5,
            1.0,
        ]))
    }
    fn apply(matrix: DMat3, point: [f64; 2]) -> Option<[f64; 2]> {
        let p = matrix * DVec3::new(point[0], point[1], 1.0);
        if !p.is_finite() || p.z <= 1e-10 {
            return None;
        }
        Some([p.x / p.z, p.y / p.z])
    }
    pub fn project(self, point: [f64; 2]) -> Option<[f64; 2]> {
        self.valid().then_some(())?;
        Self::apply(DMat3::from_cols_array(&self.0), point)
    }
    pub fn inverse(self, point: [f64; 2]) -> Option<[f64; 2]> {
        self.valid().then_some(())?;
        Self::apply(DMat3::from_cols_array(&self.0).inverse(), point)
    }
    pub fn then(self, next: Self) -> Option<Self> {
        if !self.valid() || !next.valid() {
            return None;
        }
        Self::from_matrix(DMat3::from_cols_array(&next.0) * DMat3::from_cols_array(&self.0))
    }
    pub(crate) fn adjusted_pose(
        self,
        before: crate::tracking::Pose,
        after: crate::tracking::Pose,
        aspect: f32,
    ) -> Option<Self> {
        let previous = Self::from_pose(before, aspect)?;
        let next = Self::from_pose(after, aspect)?;
        if before.center == after.center
            && before.scale == after.scale
            && (before.rotation - after.rotation).rem_euclid(360.0) == 0.0
        {
            return Some(self);
        }
        // Apply the change in footage space, retaining the canonical plane's
        // perspective terms instead of replacing it with the new rigid pose.
        let delta = DMat3::from_cols_array(&next.0) * DMat3::from_cols_array(&previous.0).inverse();
        Self::from_matrix(delta * DMat3::from_cols_array(&self.0))
    }

    pub fn interpolate(self, next: Self, time: f32) -> Option<Self> {
        if !time.is_finite() || !(0.0..=1.0).contains(&time) || !self.valid() || !next.valid() {
            return None;
        }
        let values = std::array::from_fn(|i| self.0[i] + (next.0[i] - self.0[i]) * time as f64);
        Self::from_matrix(DMat3::from_cols_array(&values))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::tracking::Pose;
    #[test]
    fn plane_uses_original_pixel_aspect_and_roundtrips_perspective() {
        let plane = Plane::from_pose(
            Pose {
                center: [0.4, 0.6],
                scale: 2.0,
                rotation: 90.0,
            },
            0.5,
        )
        .unwrap();
        let p = plane.project([0.6, 0.5]).unwrap();
        assert!((p[0] - 0.4).abs() < 1e-6 && (p[1] - 1.0).abs() < 1e-6);
        let perspective = Plane::from_matrix(glam::DMat3::from_cols_array(&[
            1.0, 0.0, 0.2, 0.0, 1.0, 0.1, 0.1, 0.05, 1.0,
        ]))
        .unwrap();
        let p = perspective.project([0.5, 0.4]).unwrap();
        assert!((p[0] - 0.6 / 1.14).abs() < 1e-10 && (p[1] - 0.45 / 1.14).abs() < 1e-10);
        let inverse = perspective.inverse(p).unwrap();
        assert!((inverse[0] - 0.5).abs() < 1e-10 && (inverse[1] - 0.4).abs() < 1e-10);
        let composed = plane.then(perspective).unwrap();
        let direct = perspective
            .project(plane.project([0.6, 0.5]).unwrap())
            .unwrap();
        let mapped = composed.project([0.6, 0.5]).unwrap();
        assert!((mapped[0] - direct[0]).abs() < 1e-10 && (mapped[1] - direct[1]).abs() < 1e-10);
        let loaded: Plane =
            serde_json::from_str(&serde_json::to_string(&composed).unwrap()).unwrap();
        assert_eq!(loaded, composed);
        let p = loaded.project([0.6, 0.5]).unwrap();
        assert!((p[0] - mapped[0]).abs() < 1e-12 && (p[1] - mapped[1]).abs() < 1e-12);
    }
    #[test]
    fn planes_reject_singular_nonfinite_and_points_behind_horizon() {
        assert!(Plane::from_matrix(glam::DMat3::ZERO).is_none());
        assert!(
            Plane::from_matrix(glam::DMat3::from_cols_array(&[
                1.0,
                0.0,
                0.0,
                0.0,
                f64::NAN,
                0.0,
                0.0,
                0.0,
                1.0
            ]))
            .is_none()
        );
        assert!(Plane::from_pose(Pose::default(), 0.0).is_none());
        let plane = Plane::from_matrix(glam::DMat3::from_cols_array(&[
            1.0, 0.0, -2.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0,
        ]))
        .unwrap();
        assert!(plane.project([0.5, 0.3]).is_none());
        assert!(plane.project([0.6, 0.3]).is_none());
        assert!(plane.project([0.4, 0.3]).is_some());
    }
    #[test]
    fn plane_interpolation_has_known_midpoint_and_rejects_collapse() {
        let a = Plane::from_pose(Pose::default(), 1.0).unwrap();
        let b = Plane::from_pose(
            Pose {
                center: [0.7, 0.6],
                ..Default::default()
            },
            1.0,
        )
        .unwrap();
        let p = a.interpolate(b, 0.5).unwrap().project([0.5, 0.5]).unwrap();
        assert!((p[0] - 0.6).abs() < 1e-7 && (p[1] - 0.55).abs() < 1e-7);
        let opposite = Plane::from_pose(
            Pose {
                rotation: 180.0,
                ..Default::default()
            },
            1.0,
        )
        .unwrap();
        assert!(a.interpolate(opposite, 0.5).is_none());
    }
}
