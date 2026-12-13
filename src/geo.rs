use crate::project::Camera;
use glam::{DMat4, DVec3, DVec4};
use std::f64::consts::PI;

#[path = "geo_weather.rs"]
mod weather_segments;

pub type LonLat = [f64; 2];
pub(crate) const REGIONAL_CENTER: LonLat = [97.6, 17.6];

const MAX_LAT: f64 = 85.0511;
pub(crate) const EARTH_RADIUS_METRES: f64 = 6_378_137.;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct TileId {
    pub z: u8,
    pub x: u32,
    pub y: u32,
}

impl TileId {
    /// Texture bounds of this tile in a containing source tile.
    pub(crate) fn uv_in(self, source: Self) -> [[f32; 2]; 2] {
        let span = 1_u32 << (self.z - source.z);
        let side = 1. / span as f32;
        let origin = [(self.x % span) as f32 * side, (self.y % span) as f32 * side];
        [origin, origin.map(|value| value + side)]
    }
}

pub(crate) fn tile_subdivisions(tile: TileId) -> usize {
    ((32u32 >> tile.z).max(8)) as usize
}

/// Web Mercator in [0,1]^2, y down. Longitude is not wrapped.
pub fn to_world(ll: LonLat) -> [f64; 2] {
    let lat = ll[1].clamp(-MAX_LAT, MAX_LAT).to_radians();
    [
        (ll[0] + 180.0) / 360.0,
        0.5 - lat.tan().asinh() / (2.0 * PI),
    ]
}

/// A route's drawn line: straight between points, or cubic curves where pen handles are set
/// (`curve[k]` = forward handle of point k as a lon/lat offset; the backward handle mirrors it).
/// Curves are sampled in Web Mercator so they look the same as they were drawn.
pub fn smooth(points: &[LonLat], curve: &[LonLat]) -> Vec<LonLat> {
    if curve.len() != points.len() || curve.iter().all(|h| *h == [0.0, 0.0]) {
        return points.to_vec();
    }
    let off = |p: LonLat, h: LonLat, s: f64| to_world([p[0] + h[0] * s, p[1] + h[1] * s]);
    let mut out = points.first().copied().into_iter().collect::<Vec<_>>();
    for k in 1..points.len() {
        let (a, b, ha, hb) = (points[k - 1], points[k], curve[k - 1], curve[k]);
        if ha == [0.0, 0.0] && hb == [0.0, 0.0] {
            out.push(b);
            continue;
        }
        let [p0, p1, p2, p3] = [to_world(a), off(a, ha, 1.0), off(b, hb, -1.0), to_world(b)];
        for i in 1..=16 {
            let t = i as f64 / 16.0;
            let u = 1.0 - t;
            let c = |j: usize| {
                u * u * u * p0[j]
                    + 3.0 * u * u * t * p1[j]
                    + 3.0 * u * t * t * p2[j]
                    + t * t * t * p3[j]
            };
            out.push(to_lonlat([c(0), c(1)]));
        }
    }
    out
}

/// `smooth` for a closed outline: the last point curves back into the first.
pub fn smooth_closed(points: &[LonLat], curve: &[LonLat]) -> Vec<LonLat> {
    if points.len() < 2 || curve.len() != points.len() || curve.iter().all(|h| *h == [0.0, 0.0]) {
        return points.to_vec();
    }
    let p: Vec<LonLat> = points.iter().chain(points.first()).copied().collect();
    let c: Vec<LonLat> = curve.iter().chain(curve.first()).copied().collect();
    let mut out = smooth(&p, &c);
    out.pop(); // the closing point repeats the first
    out
}

pub fn to_lonlat(w: [f64; 2]) -> LonLat {
    let lat = ((0.5 - w[1]) * 2.0 * PI).sinh().atan().to_degrees();
    [w[0] * 360.0 - 180.0, lat]
}

fn to_vec(ll: LonLat) -> [f64; 3] {
    let (lon, lat) = (ll[0].to_radians(), ll[1].to_radians());
    [lat.cos() * lon.cos(), lat.cos() * lon.sin(), lat.sin()]
}

/// n+1 points along the great circle a->b, longitudes continuous (may exceed ±180).
pub fn great_circle(a: LonLat, b: LonLat, n: usize) -> Vec<LonLat> {
    let n = n.max(1);
    let (va, vb) = (to_vec(a), to_vec(b));
    let dot = (va[0] * vb[0] + va[1] * vb[1] + va[2] * vb[2]).clamp(-1.0, 1.0);
    let omega = dot.acos();
    let sin_o = omega.sin();
    let mut out: Vec<LonLat> = Vec::with_capacity(n + 1);
    for i in 0..=n {
        let t = i as f64 / n as f64;
        let ll = if sin_o < 1e-9 {
            // identical or antipodal: no unique arc, interpolate linearly
            [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
        } else {
            let (ka, kb) = (((1.0 - t) * omega).sin() / sin_o, (t * omega).sin() / sin_o);
            let v: [f64; 3] = std::array::from_fn(|j| ka * va[j] + kb * vb[j]);
            [
                v[1].atan2(v[0]).to_degrees(),
                v[2].atan2(v[0].hypot(v[1])).to_degrees(),
            ]
        };
        let lon = match out.last() {
            Some(p) => ll[0] + 360.0 * ((p[0] - ll[0]) / 360.0).round(),
            None => a[0],
        };
        out.push([lon, ll[1]]);
    }
    out
}

pub fn densify(points: &[LonLat]) -> Vec<LonLat> {
    let mut out: Vec<LonLat> = Vec::new();
    for w in points.windows(2) {
        let mut seg = great_circle(w[0], w[1], 64);
        // keep continuity with the previous segment's unwrapped end
        if let Some(last) = out.pop() {
            let shift = 360.0 * ((last[0] - seg[0][0]) / 360.0).round();
            seg.iter_mut().for_each(|p| p[0] += shift);
        }
        out.extend(seg);
    }
    if points.len() == 1 {
        out.push(points[0]);
    }
    out
}

/// The first `frac` of the path by length.
pub fn prefix(points_world: &[[f64; 2]], frac: f64) -> Vec<[f64; 2]> {
    if frac >= 1.0 || points_world.len() < 2 {
        return points_world.to_vec();
    }
    let len = |w: &[[f64; 2]]| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]);
    let mut left = frac.max(0.0) * points_world.windows(2).map(len).sum::<f64>();
    let mut out = vec![points_world[0]];
    for w in points_world.windows(2) {
        let l = len(w);
        if left <= l {
            let t = if l > 0.0 { left / l } else { 0.0 };
            out.push([
                w[0][0] + (w[1][0] - w[0][0]) * t,
                w[0][1] + (w[1][1] - w[0][1]) * t,
            ]);
            break;
        }
        left -= l;
        out.push(w[1]);
    }
    if frac <= 0.0 {
        out.truncate(1);
    }
    out
}

/// Camera that frames `points` (centre of their bounding box, largest zoom that fits inside `size` less
/// `margin` on each side), north up and flat. Zoom follows the 1080-px reference frame.
/// Frames the shortest longitude arc, including boundaries across the dateline.
pub fn fit_bounds(points: &[LonLat], size: [f32; 2], margin: f32) -> Camera {
    let mut w: Vec<[f64; 2]> = points
        .iter()
        .filter(|p| p[0].is_finite() && p[1].is_finite())
        .map(|p| to_world(*p))
        .collect();
    if !w.is_empty() {
        let mut xs: Vec<f64> = w.iter().map(|p| p[0].rem_euclid(1.0)).collect();
        xs.sort_by(f64::total_cmp);
        let gap = (0..xs.len())
            .max_by(|&a, &b| {
                let next = |i: usize| {
                    if i + 1 == xs.len() {
                        xs[0] + 1.0
                    } else {
                        xs[i + 1]
                    }
                };
                (next(a) - xs[a]).total_cmp(&(next(b) - xs[b]))
            })
            .unwrap();
        let start = xs[(gap + 1) % xs.len()];
        for point in &mut w {
            point[0] = point[0].rem_euclid(1.0);
            if point[0] < start {
                point[0] += 1.0;
            }
        }
    }
    let fold = |f: fn(f64, f64) -> f64, i: usize, init: f64| w.iter().fold(init, |a, p| f(a, p[i]));
    let (x0, x1) = (
        fold(f64::min, 0, f64::INFINITY),
        fold(f64::max, 0, f64::NEG_INFINITY),
    );
    let (y0, y1) = (
        fold(f64::min, 1, f64::INFINITY),
        fold(f64::max, 1, f64::NEG_INFINITY),
    );
    if w.is_empty() {
        return Camera {
            center: [0.0, 0.0],
            zoom: 0.0,
            bearing: 0.0,
            pitch: 0.0,
        };
    }
    let keep = 1.0 - 2.0 * margin as f64;
    let fit = (size[0] as f64 * keep / (x1 - x0)).min(size[1] as f64 * keep / (y1 - y0));
    // world px = 256 * 2^zoom * (h / 1080)
    let zoom = (fit / (256.0 * size[1] as f64 / 1080.0))
        .log2()
        .clamp(0.0, 19.0);
    Camera {
        center: to_lonlat([((x0 + x1) / 2.0).rem_euclid(1.0), (y0 + y1) / 2.0]),
        zoom,
        bearing: 0.0,
        pitch: 0.0,
    }
}

/// Screen-space angle in radians of the vector a->b.
pub fn heading(a: [f64; 2], b: [f64; 2]) -> f32 {
    (b[1] - a[1]).atan2(b[0] - a[0]) as f32
}

const FOV: f64 = 0.6435;
const SPLIT_PX: f32 = 360.0;
const MAX_TILES: usize = 600;
const MAX_Z: u8 = 18;
const GLOBE_COARSE_Z: u8 = 3;
const MORPH_COARSE_Z: u8 = 6;
const GLOBE_SLIVER_Z: u8 = 8;

fn look_at_rh(eye: DVec3, target: DVec3, up: DVec3) -> DMat4 {
    let f = (target - eye).normalize();
    let s = f.cross(up).normalize();
    let u = s.cross(f);
    DMat4::from_cols(
        DVec4::new(s.x, u.x, -f.x, 0.0),
        DVec4::new(s.y, u.y, -f.y, 0.0),
        DVec4::new(s.z, u.z, -f.z, 0.0),
        DVec4::new(-s.dot(eye), -u.dot(eye), f.dot(eye), 1.0),
    )
}

/// Right-handed perspective with wgpu's 0..1 depth range.
fn perspective_rh(fov_y: f64, aspect: f64, near: f64, far: f64) -> DMat4 {
    let h = 1.0 / (fov_y / 2.0).tan();
    let r = far / (near - far);
    DMat4::from_cols(
        DVec4::new(h / aspect, 0.0, 0.0, 0.0),
        DVec4::new(0.0, h, 0.0, 0.0),
        DVec4::new(0.0, 0.0, r, -1.0),
        DVec4::new(0.0, 0.0, r * near, 0.0),
    )
}

/// Perspective camera over the world plane, morphing to a globe at low zoom. Zoom is defined at a
/// 1080-px-tall frame. Model space is px relative to the camera centre, z up toward the eye.
#[derive(Clone, PartialEq)]
pub struct View {
    vp: DMat4,
    inv: DMat4,
    center: [f64; 2],
    scale: f64,
    size: [f32; 2],
    /// 0 flat, 1 globe
    factor: f64,
    /// sphere radius in px
    r: f64,
    /// eye in model space
    eye: DVec3,
    /// far-side cull: points whose normal is more than `cap` radians from `axis` are hidden
    cap: f64,
    axis: DVec3,
    /// east, south, up at the camera centre (ECEF), matching model x, y, z
    basis: [DVec3; 3],
}

impl View {
    pub(crate) fn viewport_size(&self) -> [f32; 2] {
        self.size
    }
    pub(crate) fn pixels_per_world(&self) -> f64 {
        self.scale
    }
    pub(crate) fn relief_clearance_metres(&self) -> f64 {
        let up = self.raise_surface_point(DVec3::ZERO, self.center, 1.);
        self.eye.z / up.z
    }

    pub fn new(cam: &Camera, size: [f32; 2], globe: bool) -> View {
        let (w, h) = (size[0] as f64, size[1] as f64);
        let d = (h / 2.0) / (FOV / 2.0).tan();
        let p = (cam.pitch as f64).clamp(0.0, 60.0).to_radians();
        let eye = DVec3::new(0.0, d * p.sin(), d * p.cos());
        // Bearing is clockwise from north (MapLibre); in this y-south frame that is a negative z rotation.
        let view = look_at_rh(eye, DVec3::ZERO, DVec3::new(0.0, -1.0, 0.0))
            * DMat4::from_rotation_z(-(cam.bearing as f64).to_radians());
        // Model space (x east, y south, z up) is left-handed, so a right-handed camera mirrors it; flipping
        // clip x puts east on the right. `inv` derives from this, so unproject/ground_at follow.
        let vp = DMat4::from_scale(DVec3::new(-1.0, 1.0, 1.0))
            * perspective_rh(FOV, w / h, d * 0.01, d * 20.0)
            * view;
        let zoom = cam.zoom.clamp(0.0, 19.0);
        let scale = 256.0 * 2f64.powf(zoom) * (h / 1080.0);
        let center = to_world(cam.center);
        let (lon, lat) = {
            let ll = to_lonlat(center);
            (ll[0].to_radians(), ll[1].to_radians())
        };
        let basis = [
            DVec3::new(-lon.sin(), lon.cos(), 0.0),
            DVec3::new(lat.sin() * lon.cos(), lat.sin() * lon.sin(), -lat.cos()),
            DVec3::new(lat.cos() * lon.cos(), lat.cos() * lon.sin(), lat.sin()),
        ];
        let factor = if globe {
            ((6.0 - zoom) / 2.0).clamp(0.0, 1.0)
        } else {
            0.0
        };
        // the cos(lat) keeps the on-screen scale at the centre equal to flat Mercator's
        let r = scale / (2.0 * PI * lat.cos());
        let eye = view.inverse().transform_point3(DVec3::ZERO);
        let to_eye = eye - DVec3::new(0.0, 0.0, -r);
        // The sphere horizon at factor >= 0.5, relaxing linearly to nothing hidden at factor 0, so the far
        // side never pops in either at zoom 5 or at zoom 6.
        let horizon = (r / to_eye.length()).min(1.0).acos();
        let cap = horizon + (PI - horizon) * (1.0 - 2.0 * factor).clamp(0.0, 1.0);
        View {
            vp,
            inv: vp.inverse(),
            center,
            scale,
            size,
            factor,
            r,
            eye,
            basis,
            cap,
            axis: to_eye.normalize(),
        }
    }

    /// Unit vector in model axes -> world, longitude kept continuous with the camera centre.
    fn world_of(&self, u: DVec3) -> [f64; 2] {
        let v = self.basis[0] * u.x + self.basis[1] * u.y + self.basis[2] * u.z;
        let ll = [
            v.y.atan2(v.x).to_degrees(),
            v.z.clamp(-1.0, 1.0).asin().to_degrees(),
        ];
        let c = to_lonlat(self.center)[0];
        to_world([ll[0] + 360.0 * ((c - ll[0]) / 360.0).round(), ll[1]])
    }

    /// Morphed surface point in model space, and whether it is inside the far-side cap. Only for factor > 0.
    fn surface(&self, world: [f64; 2]) -> (DVec3, bool) {
        // Nearest world copy, else the lerp drags points across the antimeridian a whole world away. The
        // seam this leaves opposite the centre is snapped to a z3 tile edge so no tile from z3 down straddles
        // it; points exactly on it are hidden, as they belong to both edges.
        let seam = self.globe_seam_center();
        let k = (world[0] - seam).round();
        let world = [world[0] - k, world[1]];
        let normal = self.normal(world);
        (
            self.globe_position(world, normal),
            normal.dot(self.axis) > self.cap.cos() && (world[0] - seam).abs() < 0.5,
        )
    }

    fn globe_position(&self, world: [f64; 2], normal: DVec3) -> DVec3 {
        let flat = DVec3::new(
            (world[0] - self.center[0]) * self.scale,
            (world[1] - self.center[1]) * self.scale,
            0.0,
        );
        flat.lerp(self.sphere_center() + normal * self.r, self.factor)
    }

    pub(crate) fn globe_seam_center(&self) -> f64 {
        (self.center[0] * 8.0).round() / 8.0
    }

    pub(crate) fn globe_cap(&self) -> (LonLat, f64) {
        let [east, south, up] = self.basis;
        let axis = east * self.axis.x + south * self.axis.y + up * self.axis.z;
        (
            [
                axis.y.atan2(axis.x).to_degrees(),
                axis.z.atan2(axis.x.hypot(axis.y)).to_degrees(),
            ],
            self.cap,
        )
    }

    /// The caller has clipped the shape to the visibility cap and a single seam interval.
    pub(crate) fn project_globe_contour(&self, world: [f64; 2]) -> Option<[f32; 2]> {
        self.clip_to_screen(self.globe_contour_clip(world))
    }

    pub(crate) fn globe_contour_clip(&self, world: [f64; 2]) -> DVec4 {
        self.vp * self.globe_position(world, self.normal(world)).extend(1.)
    }

    pub(crate) fn raise_surface_clip(&self, clip: DVec4, world: [f64; 2], metres: f64) -> DVec4 {
        if metres == 0. {
            return clip;
        }
        clip + self.vp
            * self
                .raise_surface_point(DVec3::ZERO, world, metres)
                .extend(0.)
    }

    pub(crate) fn globe_cap_margin(&self, world: [f64; 2]) -> f64 {
        self.normal(world).dot(self.axis) - self.cap.cos()
    }

    /// Signed distance from the nearest depth limit, in camera-distance units.
    pub(crate) fn globe_depth_margin(&self, world: [f64; 2]) -> f64 {
        let position = self.globe_position(world, self.normal(world));
        let depth = (self.vp * position.extend(1.)).w / self.eye.length();
        (depth - 0.01).min(19.999 - depth)
    }

    pub(crate) fn globe_depth_gradient_bound(&self) -> f64 {
        let distance = self.eye.length();
        let flat = self.scale * self.eye.x.hypot(self.eye.y) / distance;
        // Mercator's spherical derivatives are orthogonal with length at most one turn.
        ((1. - self.factor) * flat + self.factor * self.r * 2. * PI) / distance
    }

    /// 0 is flat, 1 is globe.
    pub fn globe_factor(&self) -> f32 {
        self.factor as f32
    }

    /// Screen centre and radius of the sphere, for the atmosphere. Radius assumes the sphere is near the view axis.
    pub fn globe_disc(&self) -> Option<([f32; 2], f32)> {
        if self.factor <= 0.0 {
            return None;
        }
        let c = self.screen(self.sphere_center())?;
        let dist = self.eye.distance(self.sphere_center());
        let d = (self.size[1] as f64 / 2.0) / (FOV / 2.0).tan();
        Some((
            c,
            (d * self.r / (dist * dist - self.r * self.r).max(1e-9).sqrt()) as f32,
        ))
    }

    fn sphere_center(&self) -> DVec3 {
        DVec3::new(0.0, 0.0, -self.r)
    }

    /// Unit sphere normal of a world point in model axes.
    fn normal(&self, world: [f64; 2]) -> DVec3 {
        let v = DVec3::from(to_vec(to_lonlat(world)));
        DVec3::new(
            v.dot(self.basis[0]),
            v.dot(self.basis[1]),
            v.dot(self.basis[2]),
        )
    }

    /// Model-space point -> screen px, origin top-left.
    fn screen(&self, p: DVec3) -> Option<[f32; 2]> {
        self.clip_to_screen(self.vp * p.extend(1.0))
    }

    pub(crate) fn clip_to_screen(&self, c: DVec4) -> Option<[f32; 2]> {
        if !c.is_finite() || c.w <= 1e-6 || c.z / c.w > 1.0 {
            return None;
        }
        Some([
            ((c.x / c.w + 1.0) / 2.0 * self.size[0] as f64) as f32,
            ((1.0 - c.y / c.w) / 2.0 * self.size[1] as f64) as f32,
        ])
    }

    /// Local-meter frame for model integration: +X east, +Y up, +Z south.
    /// Composes the camera in f64 before the renderer converts the matrix to f32.
    /// Local tangent geometry does not conform to the sphere or occlude against it.
    pub fn model_to_clip(&self, anchor: LonLat) -> Option<DMat4> {
        self.local_to_clip(anchor, true)
    }

    /// The spherical globe can hide the ground under a visible raised effect.
    pub(crate) fn weather_to_clip(&self, anchor: LonLat) -> Option<DMat4> {
        self.local_to_clip(anchor, !self.is_spherical_globe())
    }

    pub(crate) fn raised_weather_to_clip(&self, anchor: LonLat) -> Option<DMat4> {
        self.local_to_clip(anchor, false)
    }

    fn local_to_clip(&self, anchor: LonLat, require_visible_ground: bool) -> Option<DMat4> {
        let matrix = self.vp * self.local_model_frame(anchor, require_visible_ground)?;
        matrix.is_finite().then_some(matrix)
    }

    pub(crate) fn local_model_eye(&self, anchor: LonLat) -> Option<DVec3> {
        let eye = self
            .local_model_frame(anchor, true)?
            .inverse()
            .transform_point3(self.eye);
        eye.is_finite().then_some(eye)
    }

    fn local_model_frame(&self, anchor: LonLat, require_visible_ground: bool) -> Option<DMat4> {
        if !anchor.iter().all(|v| v.is_finite()) || anchor[1].abs() > MAX_LAT {
            return None;
        }
        let world = to_world(anchor);
        let origin = if self.factor > 0.0 {
            let (position, visible) = self.surface(world);
            if require_visible_ground && !visible {
                return None;
            }
            position
        } else {
            DVec3::new(
                (world[0] - self.center[0] - (world[0] - self.center[0]).round()) * self.scale,
                (world[1] - self.center[1]) * self.scale,
                0.0,
            )
        };
        let (lon, lat) = (anchor[0].to_radians(), anchor[1].to_radians());
        let flat = self.scale / (2.0 * PI * EARTH_RADIUS_METRES * lat.cos());
        let in_axes = |v: DVec3| {
            DVec3::new(
                v.dot(self.basis[0]),
                v.dot(self.basis[1]),
                v.dot(self.basis[2]),
            )
        };
        let curved = self.r / EARTH_RADIUS_METRES;
        let east = in_axes(DVec3::new(-lon.sin(), lon.cos(), 0.0)) * curved;
        let south = in_axes(DVec3::new(
            lat.sin() * lon.cos(),
            lat.sin() * lon.sin(),
            -lat.cos(),
        )) * curved;
        let east = (DVec3::X * flat).lerp(east, self.factor);
        let south = (DVec3::Y * flat).lerp(south, self.factor);
        let normal = in_axes(DVec3::new(
            lat.cos() * lon.cos(),
            lat.cos() * lon.sin(),
            lat.sin(),
        ));
        let up = self.surface_up(normal, flat);
        Some(DMat4::from_cols(
            east.extend(0.0),
            up.extend(0.0),
            south.extend(0.0),
            origin.extend(1.0),
        ))
    }

    fn surface_up(&self, normal: DVec3, flat_scale: f64) -> DVec3 {
        (DVec3::Z * flat_scale).lerp(normal * (self.r / EARTH_RADIUS_METRES), self.factor)
    }

    fn raise_surface_point(&self, point: DVec3, world: [f64; 2], metres: f64) -> DVec3 {
        if metres == 0. {
            return point;
        }
        let mercator = PI * (1. - 2. * world[1]);
        let flat_scale = self.scale * mercator.cosh() / (2. * PI * EARTH_RADIUS_METRES);
        let up = if self.factor == 0. {
            DVec3::Z * flat_scale
        } else {
            self.surface_up(self.normal(world), flat_scale)
        };
        point + up * metres
    }

    /// Conservative far-side test for a whole tile: its angular extent lies past the visible cap.
    fn tile_behind(&self, t: TileId) -> bool {
        let n = (1u32 << t.z) as f64;
        let (x, y) = (t.x as f64, t.y as f64);
        let c = self.normal([(x + 0.5) / n, (y + 0.5) / n]);
        // corners and edge midpoints: the farthest point of a big lat/lon rect can be mid-edge
        let edge = [
            (x, y),
            (x + 0.5, y),
            (x + 1.0, y),
            (x + 1.0, y + 0.5),
            (x + 1.0, y + 1.0),
            (x + 0.5, y + 1.0),
            (x, y + 1.0),
            (x, y + 0.5),
        ];
        let spread = edge
            .map(|(a, b)| c.dot(self.normal([a / n, b / n])).clamp(-1.0, 1.0).acos())
            .into_iter()
            .fold(0.0, f64::max);
        c.dot(self.axis).clamp(-1.0, 1.0).acos() > self.cap + spread
    }

    /// World [0,1]^2 -> screen px, origin top-left. The camera centre is subtracted in f64 first.
    /// Flat and sphere positions are lerped by the globe factor; points past the far-side cap are hidden
    /// at every factor > 0 (see `cap`).
    pub fn project(&self, world: [f64; 2]) -> Option<[f32; 2]> {
        if self.factor <= 0.0 {
            return self.screen(DVec3::new(
                (world[0] - self.center[0] - (world[0] - self.center[0]).round()) * self.scale,
                (world[1] - self.center[1]) * self.scale,
                0.0,
            ));
        }
        let (p, facing) = self.surface(world);
        if facing { self.screen(p) } else { None }
    }

    /// Unwrap connected vertices before selecting one world copy for the entire shape.
    pub fn connected_world(points: &[[f64; 2]]) -> Vec<[f64; 2]> {
        let mut out: Vec<[f64; 2]> = Vec::with_capacity(points.len());
        for point in points {
            let mut point = *point;
            if let Some(previous) = out.last() {
                point[0] += (previous[0] - point[0]).round();
            }
            out.push(point);
        }
        out
    }
    pub fn project_connected(
        &self,
        points: &[[f64; 2]],
        reference: Option<f64>,
    ) -> Vec<Option<[f32; 2]>> {
        let points = Self::connected_world(points);
        let reference = reference
            .or_else(|| points.first().map(|p| p[0]))
            .unwrap_or(self.center[0]);
        let shift = (self.center[0] - reference).round();
        points
            .iter()
            .map(|point| {
                if self.factor > 0.0 {
                    return self.project(*point);
                }
                // Keep consecutive geometry continuous, with holes aligned to the exterior reference.
                let alignment = points
                    .first()
                    .map_or(0.0, |first| (reference - first[0]).round());
                self.screen(DVec3::new(
                    (point[0] + alignment + shift - self.center[0]) * self.scale,
                    (point[1] - self.center[1]) * self.scale,
                    0.0,
                ))
            })
            .collect()
    }

    /// Clip coordinates for an unwrapped geographic mesh sharing one world copy.
    pub fn ground_clip(&self, world: [f64; 2], reference: f64) -> Option<glam::DVec4> {
        let p = if self.factor > 0. {
            let (p, visible) = self.surface(world);
            if !visible {
                return None;
            }
            p
        } else {
            DVec3::new(
                (world[0] + (self.center[0] - reference).round() - self.center[0]) * self.scale,
                (world[1] - self.center[1]) * self.scale,
                0.,
            )
        };
        Some(self.vp * p.extend(1.))
    }
    fn tile_shift(&self, tile: TileId) -> f64 {
        let n = (1u32 << tile.z) as f64;
        (self.center[0] - (tile.x as f64 + 0.5) / n).round()
    }

    fn tile_position(&self, tile: TileId, uv: [f32; 2], copy: i32, metres: f64) -> Option<DVec3> {
        let n = (1u32 << tile.z) as f64;
        let world = [
            (tile.x as f64 + uv[0] as f64) / n,
            (tile.y as f64 + uv[1] as f64) / n,
        ];
        if self.factor > 0.0 {
            let (point, visible) = self.surface(world);
            return visible.then(|| self.raise_surface_point(point, world, metres));
        }
        let point = DVec3::new(
            (world[0] + self.tile_shift(tile) + copy as f64 - self.center[0]) * self.scale,
            (world[1] - self.center[1]) * self.scale,
            0.0,
        );
        Some(self.raise_surface_point(point, world, metres))
    }
    /// Tile corners share one world copy, so root tiles never collapse across the seam.
    pub fn project_tile(&self, tile: TileId, uv: [f32; 2], copy: i32) -> Option<[f32; 2]> {
        self.screen(self.tile_position(tile, uv, copy, 0.)?)
    }
    /// The map vertex in homogeneous clip coordinates, retaining perspective depth.
    pub(crate) fn tile_clip_at_height(
        &self,
        tile: TileId,
        uv: [f32; 2],
        copy: i32,
        metres: f64,
    ) -> Option<DVec4> {
        let clip = self.vp * self.tile_position(tile, uv, copy, metres)?.extend(1.0);
        if !clip.is_finite() || clip.w <= 1e-6 || clip.z / clip.w > 1.0 {
            return None;
        }
        Some(clip)
    }

    pub fn tile_copies(&self) -> std::ops::RangeInclusive<i32> {
        if self.factor > 0.0 {
            return 0..=0;
        }
        let left = self.ground_at([0.0, self.size[1] / 2.0])[0];
        let right = self.ground_at([self.size[0], self.size[1] / 2.0])[0];
        let count = (right - left).abs().ceil().clamp(1.0, 16.0) as i32;
        -count..=count
    }

    /// Ground point under a screen pixel, in px relative to the centre, and whether the ray truly hit.
    /// A miss is clamped to the far plane.
    fn ground_ray(&self, s: [f32; 2]) -> ([f64; 2], bool) {
        let (a, b) = self.ray(s);
        let k = -a.z / (b.z - a.z);
        let hit = (0.0..=1.0).contains(&k);
        let p = if hit { a + (b - a) * k } else { b };
        ([p.x, p.y], hit)
    }

    fn to_world_px(&self, p: [f64; 2]) -> [f64; 2] {
        [
            p[0] / self.scale + self.center[0],
            p[1] / self.scale + self.center[1],
        ]
    }

    /// Near and far points of the eye ray through a screen pixel, in model space.
    fn ray(&self, s: [f32; 2]) -> (DVec3, DVec3) {
        let nx = s[0] as f64 / self.size[0] as f64 * 2.0 - 1.0;
        let ny = 1.0 - s[1] as f64 / self.size[1] as f64 * 2.0;
        let (a, b) = (
            self.inv * DVec4::new(nx, ny, 0.0, 1.0),
            self.inv * DVec4::new(nx, ny, 1.0, 1.0),
        );
        (a.truncate() / a.w, b.truncate() / b.w)
    }

    /// Ray hit on the pure sphere, in world coords.
    fn sphere_hit(&self, screen: [f32; 2]) -> Option<[f64; 2]> {
        let (a, b) = self.ray(screen);
        let (dir, oc) = ((b - a).normalize(), a - self.sphere_center());
        let (hb, cc) = (oc.dot(dir), oc.length_squared() - self.r * self.r);
        let disc = hb * hb - cc;
        (disc >= 0.0)
            .then(|| self.world_of((a + dir * (-hb - disc.sqrt()) - self.sphere_center()) / self.r))
    }

    /// True surface hit in world coords, or None when the ray misses the ground (or the globe).
    /// On the globe, seed from the sphere (factor > 0.5) or plane hit, then Newton-solve `project`.
    pub fn unproject(&self, screen: [f32; 2]) -> Option<[f64; 2]> {
        let (p, hit) = self.ground_ray(screen);
        let plane = hit.then(|| self.to_world_px(p));
        if self.factor <= 0.0 {
            return plane;
        }
        let sphere = self.sphere_hit(screen);
        let seeds = if self.factor > 0.5 {
            [sphere, plane]
        } else {
            [plane, sphere]
        };
        let target = [screen[0] as f64, screen[1] as f64];
        let err = |p: [f32; 2]| [target[0] - p[0] as f64, target[1] - p[1] as f64];
        let h = 0.5 / self.scale;
        // the morphed surface lies between the two; a seed that strays onto the hidden side fails, so try both
        seeds.into_iter().flatten().find_map(|mut w| {
            for _ in 0..6 {
                let (Some(p), Some(px), Some(py)) = (
                    self.project(w),
                    self.project([w[0] + h, w[1]]),
                    self.project([w[0], w[1] + h]),
                ) else {
                    break;
                };
                let r = err(p);
                if r[0].hypot(r[1]) < 0.01 {
                    break;
                }
                // finite-difference Jacobian d(screen)/d(world)
                let (a, b, c, d) = (
                    (px[0] - p[0]) as f64 / h,
                    (py[0] - p[0]) as f64 / h,
                    (px[1] - p[1]) as f64 / h,
                    (py[1] - p[1]) as f64 / h,
                );
                let det = a * d - b * c;
                if det.abs() < 1e-12 {
                    break;
                }
                w = [
                    w[0] + (d * r[0] - b * r[1]) / det,
                    w[1] + (a * r[1] - c * r[0]) / det,
                ];
            }
            self.project(w)
                .filter(|&p| {
                    let r = err(p);
                    r[0].hypot(r[1]) <= 1.0
                })
                .map(|_| w)
        })
    }

    /// Flat-plane ground hit, or the far-plane point when the ray misses. For flat culling only.
    pub fn ground_at(&self, screen: [f32; 2]) -> [f64; 2] {
        self.to_world_px(self.ground_ray(screen).0)
    }

    /// Quadtree LOD: drop tiles outside the ground footprint (flat) or on the far side (globe) or off
    /// screen, split big or partly unprojectable ones. Never deeper than `max_z` (the style's deepest level,
    /// overzoomed past it), nor than MAX_Z.
    pub fn visible_tiles(&self, max_z: u8) -> Vec<TileId> {
        self.tiles_for_view(max_z, false)
    }

    pub(crate) fn satellite_tiles(&self, max_z: u8) -> Vec<TileId> {
        self.tiles_for_view(max_z, true)
    }

    fn tiles_for_view(&self, max_z: u8, center_first: bool) -> Vec<TileId> {
        let (w, h) = (self.size[0], self.size[1]);
        let fp = [[0.0, 0.0], [w, 0.0], [0.0, h], [w, h]].map(|c| self.ground_at(c));
        let lo = |i| fp.iter().map(|p| p[i]).fold(f64::MAX, f64::min);
        let hi = |i| fp.iter().map(|p| p[i]).fold(f64::MIN, f64::max);
        let (gx0, gx1, gy0, gy1) = (lo(0), hi(0), lo(1), hi(1));
        let (globe, sphere) = (self.factor > 0.0, self.factor > 0.5);
        let mut out = Vec::new();
        let mut stack = vec![TileId { z: 0, x: 0, y: 0 }];
        while let Some(t) = stack.pop() {
            let n = (1u32 << t.z) as f64;
            let (x, y) = (t.x as f64, t.y as f64);
            // the flat footprint is wrong once the surface curves, so the globe skips it
            let shift = if globe { 0.0 } else { self.tile_shift(t) };
            if !globe
                && ((x + 1.0) / n + shift < gx0
                    || x / n + shift > gx1
                    || (y + 1.0) / n < gy0
                    || y / n > gy1)
            {
                continue;
            }
            if globe && self.tile_behind(t) {
                continue;
            }
            let pts = [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0], [1.0, 1.0], [0.5, 0.5]]
                .map(|uv| self.project_tile(t, uv, 0));
            let vis: Vec<[f32; 2]> = pts.iter().flatten().copied().collect();
            let partial = vis.len() < pts.len();
            let ext = |i: usize| {
                vis.iter().map(|p| p[i]).fold(f32::MAX, f32::min)
                    ..vis.iter().map(|p| p[i]).fold(f32::MIN, f32::max)
            };
            let (ex, ey) = (ext(0), ext(1));
            if !partial
                && (ex.end < -64.0 || ex.start > w + 64.0 || ey.end < -64.0 || ey.start > h + 64.0)
            {
                continue;
            }
            // On the globe, partly hidden tiles split only while coarse: their few visible samples say little
            // about their extent. Past that, limb tiles split by visible size, and mid-morph tiles straddling
            // the eye plane don't split at all (their extent blows up near w=0; flat mode culls them by footprint).
            // shortcut: fixed coarse levels; upgrade to a screen-error metric if limb or near-camera tiles look blurry
            let coarse = t.z
                < if sphere {
                    GLOBE_COARSE_Z
                } else {
                    MORPH_COARSE_Z
                };
            let big = (ex.end - ex.start).max(ey.end - ey.start) > SPLIT_PX;
            // a fully hidden tile that passed the cap test straddles the limb between its samples
            let sliver = sphere && vis.is_empty() && t.z < GLOBE_SLIVER_Z;
            // partly hidden globe tiles stop splitting by size at GLOBE_SLIVER_Z: near the fold mid-morph their
            // visible samples can sprawl without bound
            let split = sliver
                || if !globe || coarse {
                    partial || big
                } else {
                    big && (!partial || (sphere && t.z < GLOBE_SLIVER_Z))
                };
            if split && t.z < max_z.min(MAX_Z) {
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    stack.push(TileId {
                        z: t.z + 1,
                        x: t.x * 2 + dx,
                        y: t.y * 2 + dy,
                    });
                }
            } else if !vis.is_empty() {
                out.push(TileId {
                    x: t.x % (1 << t.z),
                    ..t
                });
            }
        }
        // shortcut: drop the most distant tiles past the cap; upgrade to screen-error LOD if holes show
        let focus = [w / 2.0, if center_first { h / 2.0 } else { h }];
        let dist = |t: &TileId| {
            let n = (1u32 << t.z) as f64;
            self.project([(t.x as f64 + 0.5) / n, (t.y as f64 + 0.5) / n])
                .map_or(f32::MAX, |p| (p[0] - focus[0]).hypot(p[1] - focus[1]))
        };
        out.sort_by(|a, b| dist(a).total_cmp(&dist(b)));
        out.truncate(MAX_TILES);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dateline_connected_ring_stays_narrow_from_both_sides() {
        let points = [[179.0, -1.0], [-179.0, -1.0], [-179.0, 1.0], [179.0, 1.0]];
        for lon in [0.0, 180.0, -180.0] {
            let view = View::new(
                &Camera {
                    center: [lon, 0.0],
                    zoom: 5.0,
                    bearing: 0.0,
                    pitch: 0.0,
                },
                [800.0, 600.0],
                false,
            );
            let projected: Vec<_> = view
                .project_connected(&points.map(to_world), None)
                .into_iter()
                .flatten()
                .collect();
            let xs: Vec<_> = projected.iter().map(|p| p[0]).collect();
            let min = xs.iter().copied().fold(f32::INFINITY, f32::min);
            let max = xs.iter().copied().fold(f32::NEG_INFINITY, f32::max);
            assert!(max - min < 40.0, "longitude {lon}: {xs:?}");
            if lon == 0.0 {
                assert!(
                    max < 0.0 || min > 800.0,
                    "opposite polygon crosses frame: {xs:?}"
                );
            }
        }
    }
    #[test]
    fn satellite_uses_standard_tile_resolution_and_prioritizes_the_center() {
        let view = View::new(&crate::app::START, [1920., 1080.], false);
        let ids = view.satellite_tiles(19);
        assert_eq!(ids.len(), view.visible_tiles(19).len());
        let distance = |id| {
            let [x, y] = view.project_tile(id, [0.5, 0.5], 0).unwrap();
            (x - 960.).hypot(y - 540.)
        };
        assert!(ids.windows(2).all(|pair| distance(pair[0]) <= distance(pair[1])));
    }

    #[test]
    fn flat_dateline_places_are_adjacent() {
        let view = View::new(&cam(179.0, 0.0, 8.0, 0.0, 0.0), [800.0, 600.0], false);
        let a = view.project(to_world([179.5, 0.0])).unwrap();
        let b = view.project(to_world([-179.5, 0.0])).unwrap();
        assert!(a[0] > 400.0 && b[0] > a[0] && b[0] < 600.0, "{a:?} {b:?}");
    }
    #[test]
    fn flat_dateline_requests_tiles_on_both_sides() {
        let view = View::new(&cam(179.9, 0.0, 10.0, 0.0, 0.0), [800.0, 600.0], false);
        let tiles = view.visible_tiles(19);
        assert!(tiles.iter().any(|t| t.x == 0));
        assert!(tiles.iter().any(|t| t.x + 1 == (1 << t.z)));
    }

    #[test]
    fn boundary_frame_uses_short_arc_at_dateline() {
        let camera = fit_bounds(
            &[[179.0, -1.0], [-179.0, -1.0], [-179.0, 1.0], [179.0, 1.0]],
            [800.0, 600.0],
            0.1,
        );
        assert!(camera.center[0].abs() > 179.0, "{:?}", camera.center);
        assert!(camera.zoom > 6.0, "{}", camera.zoom);
    }

    #[test]
    fn smooth_closed_curves_the_closing_side_too() {
        let pts = [[0.0, 0.0], [2.0, 0.0], [1.0, 2.0]];
        assert_eq!(smooth_closed(&pts, &[]), pts.to_vec());
        let out = smooth_closed(&pts, &[[0.3, 0.0], [0.0, 0.3], [-0.3, 0.0]]);
        assert_eq!(out.len(), 48, "three curved sides of 16 steps");
        assert!(
            (out[0][0] - pts[0][0]).abs() < 1e-9 && (out[0][1] - pts[0][1]).abs() < 1e-9,
            "starts at the first anchor, without repeating it"
        );
    }

    #[test]
    fn smooth_keeps_anchors_and_curves_between() {
        let pts = [[0.0, 0.0], [1.0, 0.0], [2.0, 0.0]];
        assert_eq!(smooth(&pts, &[]), pts.to_vec(), "no handles: straight");
        let out = smooth(&pts, &[[0.0, 0.0], [0.0, 0.5], [0.0, 0.0]]);
        assert_eq!(out.len(), 33);
        let near = |a: LonLat, b: LonLat| (a[0] - b[0]).abs() < 1e-9 && (a[1] - b[1]).abs() < 1e-9;
        assert!(
            near(out[0], pts[0]) && near(out[16], pts[1]) && near(out[32], pts[2]),
            "passes through every anchor"
        );
        assert!(
            out[8][1] < -0.05 && out[24][1] > 0.05,
            "bends either side of the middle anchor"
        );
    }

    #[test]
    fn world_roundtrip() {
        let yangon = [96.16, 16.77];
        let ll = to_lonlat(to_world(yangon));
        assert!((ll[0] - yangon[0]).abs() < 1e-9 && (ll[1] - yangon[1]).abs() < 1e-9);
    }
    #[test]
    fn world_origin() {
        assert_eq!(to_world([0.0, 0.0]), [0.5, 0.5]);
    }
    #[test]
    fn lat_clamped() {
        assert!(to_world([0.0, 89.9])[1] >= 0.0);
    }
    #[test]
    fn gc_midpoint() {
        let p = great_circle([0.0, 0.0], [90.0, 0.0], 4);
        assert_eq!(p.len(), 5);
        assert!((p[2][0] - 45.0).abs() < 1e-6);
    }
    #[test]
    fn gc_antimeridian_continuous() {
        let p = great_circle([139.7, 35.7], [-118.2, 34.0], 64);
        for w in p.windows(2) {
            assert!((w[1][0] - w[0][0]).abs() < 10.0);
        }
    }
    #[test]
    fn prefix_partial() {
        assert_eq!(
            prefix(&[[0.0, 0.0], [1.0, 0.0], [1.0, 1.0]], 0.75)
                .last()
                .copied(),
            Some([1.0, 0.5])
        );
    }
    #[test]
    fn prefix_bounds() {
        let pts = [[0.0, 0.0], [1.0, 0.0]];
        assert_eq!(prefix(&pts, 0.0).len(), 1);
        assert_eq!(prefix(&pts, 1.5), pts.to_vec());
    }
    #[test]
    fn densify_continuous() {
        let p = densify(&[[139.7, 35.7], [-118.2, 34.0], [-100.0, 40.0]]);
        assert_eq!(p.len(), 129);
        for w in p.windows(2) {
            assert!((w[1][0] - w[0][0]).abs() < 10.0);
        }
    }
    #[test]
    fn heading_down() {
        assert!((heading([0.0, 0.0], [0.0, 1.0]) - std::f32::consts::FRAC_PI_2).abs() < 1e-6);
    }

    fn cam(lon: f64, lat: f64, zoom: f64, bearing: f32, pitch: f32) -> Camera {
        Camera {
            center: [lon, lat],
            zoom,
            bearing,
            pitch,
        }
    }
    #[test]
    fn center_to_middle() {
        let v = View::new(&cam(105., 21., 10., 0., 0.), [800., 600.], false);
        let p = v.project(to_world([105., 21.])).unwrap();
        assert!((p[0] - 400.).abs() < 0.5 && (p[1] - 300.).abs() < 0.5);
    }
    #[test]
    fn center_to_middle_pitched() {
        for pitch in [30., 60.] {
            let v = View::new(&cam(105., 21., 12., 25., pitch), [800., 600.], false);
            let p = v.project(to_world([105., 21.])).unwrap();
            assert!((p[0] - 400.).abs() < 0.5 && (p[1] - 300.).abs() < 0.5);
        }
    }
    #[test]
    fn unproject_inverts() {
        let v = View::new(&cam(105., 21., 12., 30., 45.), [800., 600.], false);
        let p = v.project(v.unproject([200., 500.]).unwrap()).unwrap();
        assert!((p[0] - 200.).abs() < 0.5 && (p[1] - 500.).abs() < 0.5);
    }
    #[test]
    fn ground_at_matches_unproject_on_hit() {
        let v = View::new(&cam(105., 21., 12., 0., 60.), [800., 600.], false);
        assert_eq!(v.unproject([400., 0.]).unwrap(), v.ground_at([400., 0.]));
    }
    #[test]
    fn high_zoom_precise() {
        let v = View::new(&cam(105., 21., 19., 0., 0.), [800., 600.], false);
        let p = v.project(to_world([105., 21.])).unwrap();
        assert!((p[0] - 400.).abs() < 0.5);
    }
    #[test]
    fn tiles_bounded_pitched() {
        let n = View::new(&cam(100.5, 13.75, 16.5, 40., 55.), [3840., 2160.], false)
            .visible_tiles(19)
            .len();
        assert!(n > 4 && n <= 600);
    }
    #[test]
    fn deep_zoom_not_empty() {
        assert!(
            !View::new(&cam(100.5, 13.75, 16.5, 0., 0.), [1280., 720.], false)
                .visible_tiles(19)
                .is_empty()
        );
    }
    #[test]
    fn same_framing_any_resolution() {
        let a = View::new(&cam(0., 0., 10., 0., 0.), [1920., 1080.], false)
            .project(to_world([1.0, 0.0]))
            .unwrap();
        let b = View::new(&cam(0., 0., 10., 0., 0.), [3840., 2160.], false)
            .project(to_world([1.0, 0.0]))
            .unwrap();
        assert!((b[0] / 3840. - a[0] / 1920.).abs() < 1e-4);
    }
    fn gv(zoom: f64) -> View {
        View::new(&cam(105., 21., zoom, 0., 0.), [800., 600.], true)
    }
    #[test]
    fn factor_by_zoom() {
        assert_eq!(gv(3.0).globe_factor(), 1.0);
        assert_eq!(gv(7.0).globe_factor(), 0.0);
        assert!((gv(5.0).globe_factor() - 0.5).abs() < 1e-6);
    }
    #[test]
    fn globe_center_to_middle() {
        let p = gv(2.0).project(to_world([105., 21.])).unwrap();
        assert!((p[0] - 400.).abs() < 0.5 && (p[1] - 300.).abs() < 0.5);
    }
    #[test]
    fn far_side_hidden() {
        assert!(gv(2.0).project(to_world([-75., -21.])).is_none()); /* antipode of the 105E,21N center */
    }
    // brief's `|| true` half was vacuous; only the meaningful assert is kept
    #[test]
    fn flat_when_disabled() {
        let v = View::new(&cam(105., 21., 2., 0., 0.), [800., 600.], false);
        assert_eq!(v.globe_factor(), 0.0);
        for ll in [[-75., -21.], [110., 30.]] {
            let w = to_world(ll);
            assert_eq!(
                v.project(w),
                v.screen(DVec3::new(
                    (w[0] - v.center[0]) * v.scale,
                    (w[1] - v.center[1]) * v.scale,
                    0.0
                ))
            );
        }
    }
    // -179.5 lies 1.5 deg east of a 179E centre: same side as 179.5, a bit further, not a world away.
    #[test]
    fn globe_dateline_adjacent() {
        for zoom in [4.5, 5.5] {
            let v = View::new(&cam(179., 21., zoom, 0., 0.), [800., 600.], true);
            let (a, b) = (
                v.project(to_world([179.5, 21.])).unwrap()[0] - 400.,
                v.project(to_world([-179.5, 21.])).unwrap()[0] - 400.,
            );
            assert!(
                a * b > 0. && b.abs() > a.abs() && b.abs() < 60.,
                "zoom {zoom}: {a} {b}"
            );
        }
    }
    // on-screen samples of the sphere's far side, and all on-screen samples
    fn far_on_screen(v: &View) -> (usize, usize) {
        let (mut far, mut on) = (0, 0);
        for i in 0..256 {
            for j in 0..256 {
                let w = [(i as f64 + 0.5) / 256., (j as f64 + 0.5) / 256.];
                let Some(p) = v.project(w) else { continue };
                if !(0.0..800.).contains(&p[0]) || !(0.0..600.).contains(&p[1]) {
                    continue;
                }
                on += 1;
                let n = v.normal(w);
                if (v.eye - (v.sphere_center() + n * v.r)).dot(n) <= 0.0 {
                    far += 1;
                }
            }
        }
        (far, on)
    }
    #[test]
    fn far_side_continuous_at_zoom5() {
        let (fa, oa) = far_on_screen(&View::new(
            &cam(105., 21., 4.99, 30., 45.),
            [800., 600.],
            true,
        ));
        let (fb, ob) = far_on_screen(&View::new(
            &cam(105., 21., 5.01, 30., 45.),
            [800., 600.],
            true,
        ));
        assert!(fa * 20 <= oa && fb * 20 <= ob, "far {fa}/{oa} vs {fb}/{ob}");
        assert!(
            (oa as f64 - ob as f64).abs() < 0.1 * oa as f64,
            "on {oa} vs {ob}"
        );
    }
    #[test]
    fn globe_center_scale_matches_flat() {
        let (g, f) = (
            View::new(&cam(10., 60., 3., 0., 0.), [800., 600.], true),
            View::new(&cam(10., 60., 3., 0., 0.), [800., 600.], false),
        );
        for d in [[1e-4, 0.], [0., 1e-4]] {
            let c = to_world([10., 60.]);
            let w = [c[0] + d[0], c[1] + d[1]];
            let (pg, pf) = (g.project(w).unwrap(), f.project(w).unwrap());
            let (dg, df) = (
                (pg[0] - 400.).hypot(pg[1] - 300.),
                (pf[0] - 400.).hypot(pf[1] - 300.),
            );
            assert!((dg / df - 1.).abs() < 0.01, "{dg} vs {df}");
        }
    }
    #[test]
    fn globe_tiles_bounded() {
        assert!(gv(4.0).visible_tiles(19).len() <= 300);
    }
    #[test]
    fn globe_tiles_cover_center() {
        for z in [0.0, 2.0, 4.0] {
            let t = gv(z).visible_tiles(19);
            let c = to_world([105., 21.]);
            assert!(
                t.iter().any(|t| {
                    let n = (1u32 << t.z) as f64;
                    (t.x as f64..t.x as f64 + 1.).contains(&(c[0] * n))
                        && (t.y as f64..t.y as f64 + 1.).contains(&(c[1] * n))
                }),
                "zoom {z}"
            );
        }
    }
    #[test]
    fn globe_tiles_skip_far_side() {
        let t = gv(2.0).visible_tiles(19);
        let far = to_world([-75., -21.]);
        assert!(!t.iter().any(|t| t.z >= 2 && {
            let n = (1u32 << t.z) as f64;
            (t.x as f64..t.x as f64 + 1.).contains(&(far[0] * n))
                && (t.y as f64..t.y as f64 + 1.).contains(&(far[1] * n))
        }));
    }
    #[test]
    fn globe_unproject_inverts() {
        for (zoom, pitch) in [
            (3.0, 0.),
            (3.0, 40.),
            (2.0, 60.),
            (4.5, 0.),
            (4.5, 45.),
            (5.5, 0.),
            (5.5, 45.),
            (5.5, 60.),
        ] {
            let v = View::new(&cam(105., 21., zoom, 30., pitch), [800., 600.], true);
            for s in [[415., 290.], [580., 360.], [200., 450.]] {
                if zoom < 4.0 && s != [415., 290.] {
                    continue;
                }
                let Some(u) = v.unproject(s) else {
                    panic!("miss zoom {zoom} pitch {pitch} {s:?}")
                };
                let p = v.project(u).unwrap();
                assert!(
                    (p[0] - s[0]).abs() <= 1.0 && (p[1] - s[1]).abs() <= 1.0,
                    "zoom {zoom} pitch {pitch} {s:?}: {p:?}"
                );
            }
        }
    }
    #[test]
    fn globe_unproject_miss() {
        assert!(gv(2.0).unproject([0., 0.]).is_none());
    }
    #[test]
    fn globe_disc_center() {
        let (c, r) = gv(2.0).globe_disc().unwrap();
        assert!((c[0] - 400.).abs() < 0.5 && (c[1] - 300.).abs() < 0.5 && r > 50. && r < 300.);
        assert!(gv(7.0).globe_disc().is_none());
    }
    // every world point that projects on screen lies in a returned tile (no holes on the near side)
    #[test]
    fn globe_tiles_cover_screen() {
        for (zoom, pitch, lon) in [
            (0.5, 0., 105.),
            (2., 0., 105.),
            (3., 45., -170.),
            (4., 60., 0.),
            (4.9, 30., 179.),
            (5.5, 60., 105.),
        ] {
            let v = View::new(&cam(lon, 21., zoom, 30., pitch), [1280., 720.], true);
            let t = v.visible_tiles(19);
            for i in 0..256 {
                for j in 0..256 {
                    let w = [(i as f64 + 0.5) / 256., (j as f64 + 0.5) / 256.];
                    let Some(p) = v.project(w) else { continue };
                    if !(0.0..1280.).contains(&p[0]) || !(0.0..720.).contains(&p[1]) {
                        continue;
                    }
                    assert!(
                        t.iter().any(|t| {
                            let n = (1u32 << t.z) as f64;
                            (t.x as f64..t.x as f64 + 1.).contains(&(w[0] * n))
                                && (t.y as f64..t.y as f64 + 1.).contains(&(w[1] * n))
                        }),
                        "hole at zoom {zoom} pitch {pitch} world {w:?} px {p:?}"
                    );
                }
            }
        }
    }
    // screen offset from the centre of a point `d` degrees east/north of the centre
    fn off(zoom: f64, bearing: f32, pitch: f32, globe: bool, d: [f64; 2]) -> [f32; 2] {
        let v = View::new(&cam(105., 21., zoom, bearing, pitch), [800., 600.], globe);
        let p = v.project(to_world([105. + d[0], 21. + d[1]])).unwrap();
        [p[0] - 400., p[1] - 300.]
    }
    #[test]
    fn orientation_bearing0() {
        for (zoom, globe, k) in [(12., false, 0.01), (3., true, 5.)] {
            let e = off(zoom, 0., 0., globe, [k, 0.]);
            let n = off(zoom, 0., 0., globe, [0., k]);
            assert!(e[0] > 0. && e[0].abs() > 10. * e[1].abs(), "east {e:?}");
            assert!(n[1] < 0. && n[1].abs() > 10. * n[0].abs(), "north {n:?}");
        }
    }
    #[test]
    fn orientation_bearing90() {
        for (zoom, globe, k) in [(12., false, 0.01), (3., true, 5.)] {
            let e = off(zoom, 90., 0., globe, [k, 0.]);
            let n = off(zoom, 90., 0., globe, [0., k]);
            assert!(e[1] < 0. && e[1].abs() > 10. * e[0].abs(), "east {e:?}");
            assert!(n[0] < 0. && n[0].abs() > 10. * n[1].abs(), "north {n:?}");
        }
    }
    #[test]
    fn orientation_pitch_looks_north() {
        for (zoom, globe, k) in [(12., false, 0.01), (3., true, 5.)] {
            let v = View::new(&cam(105., 21., zoom, 0., 45.), [800., 600.], globe);
            let size = |lat: f64| {
                let a = v.project(to_world([105. - k, lat])).unwrap();
                let b = v.project(to_world([105. + k, lat])).unwrap();
                (b[0] - a[0], a[1])
            };
            let (wn, yn) = size(21. + k);
            let (ws, ys) = size(21. - k);
            assert!(yn < 300. && ys > 300., "north y {yn}, south y {ys}");
            assert!(
                wn > 0. && ws > 0. && wn < ws,
                "north width {wn}, south width {ws}"
            );
        }
    }
    #[test]
    fn tiles_capped_at_max_z() {
        let v = View::new(&cam(100.50, 13.75, 18., 0., 0.), [1280., 720.], false);
        assert!(v.visible_tiles(16).iter().all(|t| t.z <= 16));
        assert!(!v.visible_tiles(16).is_empty());
        assert!(v.visible_tiles(19).iter().any(|t| t.z > 16));
    }
    #[test]
    fn tiles_zoom0() {
        assert_eq!(
            View::new(&cam(0., 0., 0., 0., 0.), [256., 256.], false).visible_tiles(19),
            vec![TileId { z: 0, x: 0, y: 0 }]
        );
    }
}

#[cfg(test)]
mod model_placement_tests {
    use super::*;
    fn screen(view: &View, m: DMat4, p: DVec3) -> [f64; 2] {
        let c = m * p.extend(1.);
        [
            (c.x / c.w + 1.) * 0.5 * view.size[0] as f64,
            (1. - c.y / c.w) * 0.5 * view.size[1] as f64,
        ]
    }
    #[test]
    fn model_meter_frame_aligns_with_map_and_axes() {
        for lat in [0., 45., 80.] {
            for zoom in [4., 5., 6., 16.] {
                for globe in [false, true] {
                    let cam = Camera {
                        center: [179.999, lat],
                        zoom,
                        pitch: 43.,
                        bearing: 37.,
                    };
                    let view = View::new(&cam, [1920., 1080.], globe);
                    let anchor = [180.001, lat + 0.001];
                    let m = view.model_to_clip(anchor).expect("visible anchor");
                    let origin = screen(&view, m, DVec3::ZERO);
                    let projected = view.project(to_world(anchor)).unwrap();
                    for k in 0..2 {
                        assert!((origin[k] - projected[k] as f64).abs() < 0.001);
                    }
                    let degrees = (1. / 6378137f64).to_degrees();
                    for (local, ll) in [
                        (
                            DVec3::X,
                            [
                                anchor[0] + degrees / anchor[1].to_radians().cos(),
                                anchor[1],
                            ],
                        ),
                        (DVec3::Z, [anchor[0], anchor[1] - degrees]),
                    ] {
                        let actual = screen(&view, m, local);
                        let expected = view.project(to_world(ll)).unwrap();
                        for k in 0..2 {
                            assert!(
                                (actual[k] - expected[k] as f64).abs() < 0.002,
                                "lat={lat} zoom={zoom} globe={globe} {actual:?} {expected:?}"
                            );
                        }
                    }
                    let up = screen(&view, m, DVec3::Y * 100.);
                    assert!(
                        up[1] < origin[1],
                        "positive elevation moves upward at pitched camera"
                    );
                    let below = screen(&view, m, -DVec3::Y * 100.);
                    assert!(below[1] > origin[1]);
                    let wrapped = view.model_to_clip([anchor[0] - 360., anchor[1]]).unwrap();
                    assert!(m.abs_diff_eq(wrapped, 1e-7));
                }
            }
        }
    }
    #[test]
    fn model_meter_frame_scales_with_output_and_rejects_bad_anchors() {
        let cam = Camera {
            center: [12., 45.],
            zoom: 12.,
            pitch: 30.,
            bearing: 0.,
        };
        let small = View::new(&cam, [960., 540.], false);
        let large = View::new(&cam, [1920., 1080.], false);
        let anchor = [12.001, 45.001];
        let a = small.model_to_clip(anchor).unwrap();
        let b = large.model_to_clip(anchor).unwrap();
        for point in [DVec3::ZERO, DVec3::new(30., -10., 20.)] {
            let x = screen(&small, a, point);
            let y = screen(&large, b, point);
            for k in 0..2 {
                assert!((x[k] * 2. - y[k]).abs() < 1e-8);
            }
        }
        for bad in [[f64::NAN, 0.], [0., f64::INFINITY], [0., 90.]] {
            assert!(small.model_to_clip(bad).is_none());
        }
        let globe = View::new(
            &Camera {
                center: [0., 0.],
                zoom: 2.,
                pitch: 0.,
                bearing: 0.,
            },
            [960., 540.],
            true,
        );
        assert!(globe.model_to_clip([180., 0.]).is_none());
    }
}

#[cfg(test)]
mod tile_depth_tests {
    use super::*;
    #[test]
    fn raised_ground_and_model_share_the_same_metres_in_regional_views() {
        let tile = TileId {
            z: 8,
            x: 198,
            y: 116,
        };
        let uv = [0.5, 0.5];
        let world = [
            (f64::from(tile.x) + 0.5) / 256.,
            (f64::from(tile.y) + 0.5) / 256.,
        ];
        let anchor = to_lonlat(world);
        for (zoom, globe) in [(8., false), (4.35, true), (3., true)] {
            let view = View::new(
                &Camera {
                    center: anchor,
                    zoom,
                    pitch: 35.,
                    bearing: 20.,
                },
                [1280., 720.],
                globe,
            );
            let model = view.model_to_clip(anchor).unwrap();
            for metres in [-400., 0., 2400.] {
                let expected = model * DVec4::new(0., metres, 0., 1.);
                let tile_point = view.tile_clip_at_height(tile, uv, 0, metres).unwrap();
                assert!((expected - tile_point).abs().max_element() < 1e-8);
                if globe {
                    let contour =
                        view.raise_surface_clip(view.globe_contour_clip(world), world, metres);
                    assert!((expected - contour).abs().max_element() < 1e-8);
                }
            }
        }
    }

    #[test]
    fn homogeneous_tiles_match_existing_map_projection() {
        for (zoom, globe, lon) in [
            (0., false, 179.),
            (4., true, -179.),
            (5., true, 105.),
            (16., false, 179.),
        ] {
            let view = View::new(
                &Camera {
                    center: [lon, 21.],
                    zoom,
                    pitch: 45.,
                    bearing: 30.,
                },
                [800., 600.],
                globe,
            );
            let mut count = 0;
            for tile in view.visible_tiles(19) {
                for copy in view.tile_copies() {
                    for uv in [[0., 0.], [0.5, 0.5], [1., 1.]] {
                        let projected = view.project_tile(tile, uv, copy);
                        let clip = view.tile_clip_at_height(tile, uv, copy, 0.);
                        assert_eq!(projected.is_some(), clip.is_some());
                        if let (Some(pixel), Some(c)) = (projected, clip) {
                            count += 1;
                            let screen = [(c[0] / c[3] + 1.) * 400., (1. - c[1] / c[3]) * 300.];
                            for k in 0..2 {
                                assert!((screen[k] - f64::from(pixel[k])).abs() < 0.003);
                            }
                        }
                    }
                }
            }
            assert!(count > 0);
        }
    }
}
