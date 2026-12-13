//! Per-model local-frame light and view state transferred with the camera.
use anyhow::{Result, ensure};
use glam::{Mat4, Vec3};
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Light {
    pub direction: Vec3,
    pub strength: f32,
    pub ambient: f32,
    pub brightness: f32,
    pub pbr: bool,
    pub surface: SurfaceFx,
    /// Relative physical scale in the asset axes; uniform world scale cancels out of lighting.
    pub metric: Vec3,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ripple {
    pub origin: Vec3,
    pub head: f32,
    pub spacing: f32,
    pub half_width: f32,
    pub rings: u8,
    pub emission: Vec3,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sweep {
    pub axis: Vec3,
    pub head: f32,
    pub half_width: f32,
    pub emission: Vec3,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SurfaceFx {
    pub ripple: Option<Ripple>,
    pub sweep: Option<Sweep>,
}

impl SurfaceFx {
    fn valid(self) -> bool {
        let emission_valid = |emission: Vec3| {
            emission.is_finite() && emission.min_element() >= 0. && emission.max_element() <= 4.
        };
        self.ripple.is_none_or(|ripple| {
            ripple.origin.is_finite()
                && ripple.head.is_finite()
                && ripple.spacing.is_finite()
                && ripple.spacing > 0.
                && ripple.half_width.is_finite()
                && ripple.half_width > 0.
                && (1..=8).contains(&ripple.rings)
                && emission_valid(ripple.emission)
        }) && self.sweep.is_none_or(|sweep| {
            sweep.axis.is_finite()
                && (sweep.axis.length_squared() - 1.).abs() < 0.001
                && sweep.head.is_finite()
                && sweep.half_width.is_finite()
                && sweep.half_width > 0.
                && emission_valid(sweep.emission)
        })
    }

    fn packed(self) -> [[f32; 4]; 6] {
        let mut values = [[0.; 4]; 6];
        if let Some(ripple) = self.ripple {
            values[0] = ripple.origin.extend(ripple.head).to_array();
            values[1] = [
                ripple.spacing,
                ripple.half_width,
                f32::from(ripple.rings),
                0.,
            ];
            values[2] = ripple.emission.extend(1.).to_array();
        }
        if let Some(sweep) = self.sweep {
            values[3] = sweep.axis.extend(sweep.head).to_array();
            values[4] = sweep.emission.extend(1.).to_array();
            values[5][0] = sweep.half_width;
        }
        values
    }
}

pub fn linear_rgb(color: [u8; 3]) -> Vec3 {
    Vec3::from_array(color.map(|channel| {
        let srgb = f32::from(channel) / 255.;
        if srgb <= 0.04045 {
            srgb / 12.92
        } else {
            ((srgb + 0.055) / 1.055).powf(2.4)
        }
    }))
}
impl Default for Light {
    fn default() -> Self {
        Self {
            direction: Vec3::Y,
            strength: 0.,
            ambient: 1.,
            brightness: 1.,
            pbr: false,
            surface: Default::default(),
            metric: Vec3::ONE,
        }
    }
}
impl Light {
    pub fn valid(self) -> bool {
        self.direction.is_finite()
            && (self.direction.length_squared() - 1.).abs() < 0.001
            && [self.strength, self.ambient, self.brightness]
                .iter()
                .all(|v| v.is_finite() && (0.0..=4.0).contains(v))
            && self.surface.valid()
            && self.metric.is_finite()
            && self.metric.min_element() > 0.
    }
    fn eye(camera: Mat4) -> Result<[f32; 4]> {
        let camera = camera.as_dmat4();
        ensure!(
            camera.is_finite() && camera.determinant().is_finite() && camera.determinant() != 0.,
            "Invalid PBR view transform"
        );
        let inverse = camera.inverse();
        ensure!(inverse.is_finite(), "Invalid PBR inverse view transform");
        let eye = inverse * glam::DVec4::new(0., 0., 1., 0.);
        let (value, w) = if eye.w != 0. {
            (eye.truncate() / eye.w, 1.)
        } else {
            (
                (-eye.truncate())
                    .try_normalize()
                    .ok_or_else(|| anyhow::anyhow!("Invalid orthographic view direction"))?,
                0.,
            )
        };
        let value = value.as_vec3();
        ensure!(value.is_finite(), "PBR eye exceeds supported range");
        Ok([value.x, value.y, value.z, w])
    }
    pub(crate) fn frame(self, camera: Mat4) -> Result<Vec<u8>> {
        self.frame_with_opacity(camera, 1.)
    }
    pub(crate) fn frame_with_opacity(self, camera: Mat4, opacity: f32) -> Result<Vec<u8>> {
        ensure!(
            self.valid()
                && camera.is_finite()
                && opacity.is_finite()
                && (0.0..=1.0).contains(&opacity),
            "Invalid model light/camera"
        );
        let eye = if self.pbr {
            Self::eye(camera)?
        } else {
            [0., 0., 1., 0.]
        };
        Ok(camera
            .to_cols_array()
            .into_iter()
            .chain([
                self.direction.x,
                self.direction.y,
                self.direction.z,
                self.strength,
                self.ambient,
                self.brightness,
                if self.pbr { 1. } else { 0. },
                opacity,
            ])
            .chain(eye)
            .chain(self.surface.packed().into_iter().flatten())
            .chain(self.metric.extend(0.).to_array())
            .flat_map(f32::to_le_bytes)
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn eye_recovery_handles_perspective_orthographic_and_model_placement() {
        let eye = Vec3::new(3., 2., 4.);
        let view = glam::camera::rh::view::look_at_mat4(eye, Vec3::ZERO, Vec3::Y);
        let projection = glam::camera::rh::proj::directx::perspective(0.8, 1.2, 0.1, 100.);
        let recovered = Light::eye(projection * view).unwrap();
        assert_eq!(recovered[3], 1.);
        assert!((Vec3::from_slice(&recovered) - eye).length() < 1e-4);
        let model = Mat4::from_scale_rotation_translation(
            Vec3::splat(2.),
            glam::Quat::from_rotation_y(0.5),
            Vec3::new(1., 0., 0.),
        );
        let recovered = Light::eye(projection * view * model).unwrap();
        assert!(
            (Vec3::from_slice(&recovered) - model.inverse().transform_point3(eye)).length() < 1e-4
        );
        let projection = glam::camera::rh::proj::directx::orthographic(-2., 2., -2., 2., 0.1, 100.);
        let recovered = Light::eye(projection * view).unwrap();
        assert_eq!(recovered[3], 0.);
        assert!((Vec3::from_slice(&recovered) - eye.normalize()).length() < 1e-5);
        assert!(Light::eye(Mat4::ZERO).is_err());
    }
}
