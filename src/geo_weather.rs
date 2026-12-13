//! Visibility of line segments above the spherical globe.
use super::{DVec3, DVec4, LonLat, View, to_world};

impl View {
    pub(crate) fn is_spherical_globe(&self) -> bool {
        self.factor == 1.
    }

    pub(crate) fn is_morphed_globe(&self) -> bool {
        self.factor > 0. && self.factor < 1.
    }

    /// The rendered cap opens during the morph. Beyond it, raised geometry
    /// needs enough altitude for its own horizon to reach the cap boundary.
    pub(crate) fn weather_morph_height(&self, anchor: LonLat) -> f64 {
        if !self.is_morphed_globe() {
            return 0.;
        }
        let distance = self
            .normal(to_world(anchor))
            .dot(self.axis)
            .clamp(-1., 1.)
            .acos();
        let beyond = (distance - self.cap).max(0.);
        if beyond >= std::f64::consts::FRAC_PI_2 {
            return f64::INFINITY;
        }
        6_378_137. * (beyond.cos().recip() - 1.)
    }

    pub(crate) fn planet_position(&self, p: DVec4) -> DVec3 {
        let model = self.inv * p;
        (model.truncate() / model.w - self.sphere_center()) / self.r
    }

    pub(crate) fn planet_eye(&self) -> DVec3 {
        (self.eye - self.sphere_center()) / self.r
    }

    pub(crate) fn weather_point_visible(&self, point: DVec4) -> bool {
        !self.is_spherical_globe() || unobstructed(self.planet_eye(), self.planet_position(point))
    }

    pub(crate) fn weather_segments(&self, a: DVec4, b: DVec4, mut emit: impl FnMut(DVec4, DVec4)) {
        if !self.is_spherical_globe() {
            emit(a, b);
            return;
        }

        let eye = self.planet_eye();
        let start = self.planet_position(a);
        let delta = self.planet_position(b) - start;
        if !(start.is_finite() && delta.is_finite()) {
            return;
        }
        let ray = start - eye;
        let eye_ray = eye.dot(ray);
        let eye_delta = eye.dot(delta);
        let tangent = eye.length_squared() - 1.;
        let delta_squared = delta.length_squared();

        // Visibility can change at the sphere itself or at the tangent cone
        // from the eye. Midpoints classify intervals even when both original
        // endpoints have the same visibility.
        let mut cuts = [0., 1., 0., 0., 0., 0.];
        let mut count = 2;
        for [qa, qb, qc] in [
            [
                delta_squared,
                2. * start.dot(delta),
                start.length_squared() - 1.,
            ],
            [
                eye_delta * eye_delta - tangent * delta_squared,
                2. * (eye_ray * eye_delta - tangent * ray.dot(delta)),
                eye_ray * eye_ray - tangent * ray.length_squared(),
            ],
        ] {
            for root in roots(qa, qb, qc).into_iter().flatten() {
                if root > 0. && root < 1. {
                    cuts[count] = root;
                    count += 1;
                }
            }
        }
        let cuts = &mut cuts[..count];
        cuts.sort_by(f64::total_cmp);
        let mut visible_start = None;
        for bounds in cuts.windows(2) {
            let (lo, hi) = (bounds[0], bounds[1]);
            if hi <= lo {
                continue;
            }
            if unobstructed(eye, start + delta * ((lo + hi) * 0.5)) {
                visible_start.get_or_insert(lo);
            } else if let Some(from) = visible_start.take() {
                emit(a.lerp(b, from), a.lerp(b, lo));
            }
        }
        if let Some(from) = visible_start {
            emit(a.lerp(b, from), b);
        }
    }
}

fn unobstructed(eye: DVec3, point: DVec3) -> bool {
    let ray = point - eye;
    let t = (-eye.dot(ray) / ray.length_squared()).clamp(0., 1.);
    (eye + ray * t).length_squared() >= 1. - 1e-12
}

fn roots(a: f64, b: f64, c: f64) -> [Option<f64>; 2] {
    let scale = a.abs().max(b.abs()).max(c.abs());
    if a.abs() <= f64::EPSILON * scale {
        return [(b != 0.).then(|| -c / b), None];
    }
    let disc = b.mul_add(b, -4. * a * c);
    if disc < 0. {
        return [None, None];
    }
    let q = -0.5 * (b + disc.sqrt().copysign(b));
    if q == 0. {
        [Some(-b / (2. * a)), None]
    } else {
        [Some(q / a), Some(c / q)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn morph_requires_more_height_farther_behind_the_cap() {
        let view = View::new(
            &crate::project::Camera {
                center: [170., 0.],
                zoom: 4.35,
                bearing: 0.,
                pitch: 0.,
            },
            [1920., 1080.],
            true,
        );
        let (axis, angle) = view.globe_cap();
        let limb = axis[0] + angle.to_degrees();
        let near = view.weather_morph_height([limb + 2., 0.]);
        let far = view.weather_morph_height([limb + 28., 0.]);
        assert_eq!(view.weather_morph_height([limb - 1., 0.]), 0.);
        assert!(near > 3000. && near < 6000.);
        assert!(far > 150_000.);
        assert!((near - view.weather_morph_height([limb + 2. - 360., 0.])).abs() < 1e-6);
    }

    fn globe() -> View {
        View::new(
            &crate::project::Camera {
                center: [0., 0.],
                zoom: 4.,
                bearing: 0.,
                pitch: 0.,
            },
            [800., 600.],
            true,
        )
    }

    #[test]
    fn segment_with_two_visible_ends_can_pass_behind_the_globe() {
        let view = globe();
        let clip = |p: DVec3| view.vp * (view.sphere_center() + p * view.r).extend(1.);
        let eye = (view.eye - view.sphere_center()) / view.r;
        let tangent_x = (eye.z + 2.) / (eye.z * eye.z - 1.).sqrt();
        let a = clip(DVec3::new(-2., 0., -2.));
        let b = clip(DVec3::new(2., 0., -2.));
        let mut spans = vec![];
        view.weather_segments(a, b, |a, b| {
            spans.push((view.planet_position(a), view.planet_position(b)))
        });
        assert_eq!(spans.len(), 2);
        assert!((spans[0].0.x + 2.).abs() < 1e-9);
        assert!((spans[0].1.x + tangent_x).abs() < 1e-9);
        assert!((spans[1].0.x - tangent_x).abs() < 1e-9);
        assert!((spans[1].1.x - 2.).abs() < 1e-9);
        assert!(!view.weather_point_visible(clip(DVec3::new(0., 0., -1.))));
        assert!(view.weather_point_visible(clip(DVec3::new(0., 0., 1.))));
    }

    #[test]
    fn a_streak_into_the_surface_ends_at_the_front_of_the_sphere() {
        let view = globe();
        let clip = |z: f64| view.vp * (view.sphere_center() + DVec3::Z * (z * view.r)).extend(1.);
        let mut spans = vec![];
        view.weather_segments(clip(1.5), clip(0.5), |a, b| {
            spans.push((view.planet_position(a).z, view.planet_position(b).z))
        });
        assert_eq!(spans.len(), 1);
        assert!((spans[0].0 - 1.5).abs() < 1e-9);
        assert!((spans[0].1 - 1.).abs() < 1e-9);
        spans.clear();
        view.weather_segments(clip(-2.), clip(-3.), |a, b| spans.push((a.z, b.z)));
        assert!(spans.is_empty());
    }
}
