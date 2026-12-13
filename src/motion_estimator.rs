//! Bounded CPU planar-motion candidate; real-footage acceptance remains required.
use image::GrayImage;
use std::sync::atomic::{AtomicBool, Ordering};
type Point = [f64; 2];
type Pair = (Point, Point);
#[derive(Clone, Debug)]
pub(crate) struct Homography([f64; 8]);
impl Homography {
    pub(crate) fn identity() -> Self {
        Self([1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0])
    }
    pub(crate) fn then(&self, next: &Self) -> Option<Self> {
        let matrix = |h: &Self| {
            glam::DMat3::from_cols_array(&[
                h.0[0], h.0[3], h.0[6], h.0[1], h.0[4], h.0[7], h.0[2], h.0[5], 1.0,
            ])
        };
        let m = matrix(next) * matrix(self);
        let z = m.z_axis.z;
        if !z.is_finite() || z.abs() < 1e-10 {
            return None;
        }
        let h = Self([
            m.x_axis.x / z,
            m.y_axis.x / z,
            m.z_axis.x / z,
            m.x_axis.y / z,
            m.y_axis.y / z,
            m.z_axis.y / z,
            m.x_axis.z / z,
            m.y_axis.z / z,
        ]);
        h.0.iter().all(|v| v.is_finite()).then_some(h)
    }
    pub(crate) fn mapped_plane(
        &self,
        base: crate::tracking_plane::Plane,
    ) -> Option<crate::tracking_plane::Plane> {
        let h = &self.0;
        let next = crate::tracking_plane::Plane::from_matrix(glam::DMat3::from_cols_array(&[
            h[0], h[3], h[6], h[1], h[4], h[7], h[2], h[5], 1.0,
        ]))?;
        base.then(next)
    }
    pub(crate) fn mapped_pose(
        &self,
        base: crate::tracking::Pose,
        size: [u32; 2],
    ) -> Option<crate::tracking::Pose> {
        let p = [base.center[0] as f64, base.center[1] as f64];
        let (sin, cos) = (base.rotation as f64).to_radians().sin_cos();
        let center = self.project(p)?;
        let tip = self.project([
            p[0] + 0.001 * cos,
            p[1] + 0.001 * sin * size[0] as f64 / size[1] as f64,
        ])?;
        let d = [
            (tip[0] - center[0]) * size[0] as f64,
            (tip[1] - center[1]) * size[1] as f64,
        ];
        let scale = (base.scale as f64 * d[0].hypot(d[1]) / (0.001 * size[0] as f64)) as f32;
        if !scale.is_finite() || scale <= 0.0 {
            return None;
        }
        Some(crate::tracking::Pose {
            center: [center[0] as f32, center[1] as f32],
            scale,
            rotation: d[1].atan2(d[0]).to_degrees() as f32,
        })
    }
    pub(crate) fn project(&self, p: Point) -> Option<Point> {
        let h = &self.0;
        let w = h[6] * p[0] + h[7] * p[1] + 1.0;
        if !w.is_finite() || w.abs() < 1e-10 {
            return None;
        }
        let p = [
            (h[0] * p[0] + h[1] * p[1] + h[2]) / w,
            (h[3] * p[0] + h[4] * p[1] + h[5]) / w,
        ];
        p.iter().all(|v| v.is_finite()).then_some(p)
    }
}
pub(crate) struct Estimate {
    pub map: Homography,
    pub confidence: f32,
    pub inliers: usize,
}
#[cfg(test)]
impl Estimate {
    fn project(&self, p: Point) -> Option<Point> {
        self.map.project(p)
    }
    fn pose(&self, point: Point, size: [u32; 2]) -> Option<crate::tracking::Pose> {
        let center = self.project(point)?;
        let tip = self.project([point[0] + 0.001, point[1]])?;
        let delta = [
            (tip[0] - center[0]) * size[0] as f64,
            (tip[1] - center[1]) * size[1] as f64,
        ];
        Some(crate::tracking::Pose {
            center: [center[0] as f32, center[1] as f32],
            scale: (delta[0].hypot(delta[1]) / (0.001 * size[0] as f64)) as f32,
            rotation: delta[1].atan2(delta[0]).to_degrees() as f32,
        })
    }
}
struct Frame {
    width: u32,
    height: u32,
    pixels: Vec<f64>,
}
impl Frame {
    fn sample(&self, p: Point) -> Option<f64> {
        if p[0] < 0.0
            || p[1] < 0.0
            || p[0] >= self.width as f64 - 1.0
            || p[1] >= self.height as f64 - 1.0
            || !p.iter().all(|v| v.is_finite())
        {
            return None;
        }
        let (x, y) = (p[0] as usize, p[1] as usize);
        let (fx, fy) = (p[0].fract(), p[1].fract());
        let w = self.width as usize;
        let a = y * w + x;
        Some(
            (1.0 - fy) * ((1.0 - fx) * self.pixels[a] + fx * self.pixels[a + 1])
                + fy * ((1.0 - fx) * self.pixels[a + w] + fx * self.pixels[a + w + 1]),
        )
    }
    fn gradient(&self, p: Point) -> Option<Point> {
        Some([
            (self.sample([p[0] + 1.0, p[1]])? - self.sample([p[0] - 1.0, p[1]])?) * 0.5,
            (self.sample([p[0], p[1] + 1.0])? - self.sample([p[0], p[1] - 1.0])?) * 0.5,
        ])
    }
}
fn pyramid(image: &GrayImage) -> Vec<Frame> {
    let mut image = image.clone();
    let mut frames = vec![];
    for level in 0..3 {
        frames.push(Frame {
            width: image.width(),
            height: image.height(),
            pixels: image.pixels().map(|p| p[0] as f64 / 255.0).collect(),
        });
        if level == 2 || image.width() < 48 || image.height() < 48 {
            break;
        }
        let blur = image::imageops::blur(&image, 0.9);
        image = GrayImage::from_fn(image.width() / 2, image.height() / 2, |x, y| {
            *blur.get_pixel(x * 2, y * 2)
        });
    }
    frames
}
fn descriptor(frame: &Frame, point: Point) -> Option<[f64; 81]> {
    let mut patch = [0.0; 81];
    let mut index = 0;
    for dy in -4..=4 {
        for dx in -4..=4 {
            patch[index] = frame.sample([point[0] + dx as f64, point[1] + dy as f64])?;
            index += 1;
        }
    }
    let mean = patch.iter().sum::<f64>() / 81.0;
    let mut norm = 0.0;
    for value in &mut patch {
        *value -= mean;
        norm += *value * *value;
    }
    if norm < 0.001 {
        return None;
    }
    let norm = norm.sqrt();
    for value in &mut patch {
        *value /= norm;
    }
    Some(patch)
}
fn dot(a: &[f64; 81], b: &[f64; 81]) -> f64 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}
fn corners(frame: &Frame, roi: [f32; 4], cancel: &AtomicBool) -> Vec<Point> {
    let mut candidates = vec![];
    let mut maximum = 0.0f64;
    let x0 = (roi[0] * frame.width as f32).ceil().max(7.0) as u32;
    let y0 = (roi[1] * frame.height as f32).ceil().max(7.0) as u32;
    let x1 = (roi[2] * frame.width as f32)
        .floor()
        .min(frame.width as f32 - 8.0) as u32;
    let y1 = (roi[3] * frame.height as f32)
        .floor()
        .min(frame.height as f32 - 8.0) as u32;
    for y in (y0..y1).step_by(2) {
        if cancel.load(Ordering::Relaxed) {
            return vec![];
        }
        for x in (x0..x1).step_by(2) {
            let (mut a, mut b, mut c) = (0.0, 0.0, 0.0);
            for dy in -2..=2 {
                for dx in -2..=2 {
                    let Some(g) = frame.gradient([x as f64 + dx as f64, y as f64 + dy as f64])
                    else {
                        continue;
                    };
                    a += g[0] * g[0];
                    b += g[0] * g[1];
                    c += g[1] * g[1];
                }
            }
            let value = (a + c - ((a - c) * (a - c) + 4.0 * b * b).sqrt()) * 0.5;
            if value > 0.002 {
                maximum = maximum.max(value);
                candidates.push((value, [x as f64, y as f64]));
            }
        }
    }
    candidates.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut points: Vec<Point> = vec![];
    for (value, point) in candidates {
        if value < maximum * 0.02 {
            break;
        }
        if points
            .iter()
            .all(|q| (point[0] - q[0]).hypot(point[1] - q[1]) >= 6.0)
        {
            points.push(point);
            if points.len() == 96 {
                break;
            }
        }
    }
    // Repeated indistinguishable patches cannot establish a unique correspondence.
    let descriptions: Vec<_> = points
        .iter()
        .map(|&point| descriptor(frame, point))
        .collect();
    let mut ambiguous: Vec<_> = descriptions.iter().map(Option::is_none).collect();
    for i in 0..points.len() {
        if cancel.load(Ordering::Relaxed) {
            return vec![];
        }
        for j in i + 1..points.len() {
            if let (Some(a), Some(b)) = (&descriptions[i], &descriptions[j])
                && dot(a, b) > 0.98
            {
                ambiguous[i] = true;
                ambiguous[j] = true;
            }
        }
    }
    points
        .into_iter()
        .enumerate()
        .filter_map(|(i, point)| (!ambiguous[i]).then_some(point))
        .collect()
}
fn flow(
    a: &[Frame],
    b: &[Frame],
    point: Point,
    initial: Point,
    cancel: &AtomicBool,
) -> Option<Point> {
    let mut q = initial;
    let levels = a.len().min(b.len());
    for level in (0..levels).rev() {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        let scale = 2f64.powi(level as i32);
        let p = [point[0] / scale, point[1] / scale];
        if level == levels - 1 {
            q = [initial[0] / scale, initial[1] / scale];
        } else {
            q = [q[0] * 2.0, q[1] * 2.0];
        }
        if level == levels - 1 {
            let template = descriptor(&a[level], p)?;
            let mut best = None;
            for dy in -4..=4 {
                if cancel.load(Ordering::Relaxed) {
                    return None;
                }
                for dx in -4..=4 {
                    let candidate = [q[0] + dx as f64, q[1] + dy as f64];
                    if let Some(description) = descriptor(&b[level], candidate) {
                        let score = dot(&template, &description);
                        if best.is_none_or(|(_, old)| score > old) {
                            best = Some((candidate, score));
                        }
                    }
                }
            }
            let (candidate, score) = best?;
            if score < 0.55 {
                return None;
            }
            q = candidate;
        }
        let mut patch = vec![];
        let (mut xx, mut xy, mut yy, mut mean) = (0.0, 0.0, 0.0, 0.0);
        for dy in -4..=4 {
            for dx in -4..=4 {
                let p = [p[0] + dx as f64, p[1] + dy as f64];
                let value = a[level].sample(p)?;
                let g = a[level].gradient(p)?;
                xx += g[0] * g[0];
                xy += g[0] * g[1];
                yy += g[1] * g[1];
                mean += value;
                patch.push((dx as f64, dy as f64, value, g));
            }
        }
        let determinant = xx * yy - xy * xy;
        if determinant < 1e-8 {
            return None;
        }
        mean /= patch.len() as f64;
        for _ in 0..20 {
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            let target: Vec<f64> = patch
                .iter()
                .map(|(dx, dy, ..)| b[level].sample([q[0] + dx, q[1] + dy]))
                .collect::<Option<_>>()?;
            let offset = mean - target.iter().sum::<f64>() / target.len() as f64;
            let (mut ex, mut ey) = (0.0, 0.0);
            for ((_, _, value, g), target) in patch.iter().zip(target) {
                let residual = value - target - offset;
                ex += g[0] * residual;
                ey += g[1] * residual;
            }
            let delta = [
                (yy * ex - xy * ey) / determinant,
                (xx * ey - xy * ex) / determinant,
            ];
            if !delta.iter().all(|v| v.is_finite()) || delta[0].hypot(delta[1]) > 5.0 {
                return None;
            }
            q[0] += delta[0];
            q[1] += delta[1];
            if delta[0].hypot(delta[1]) < 0.01 {
                break;
            }
        }
    }
    Some(q)
}
fn correlation(a: &Frame, b: &Frame, p: Point, q: Point) -> Option<f64> {
    Some(dot(&descriptor(a, p)?, &descriptor(b, q)?))
}

fn fit(pairs: &[Pair]) -> Option<Homography> {
    if pairs.len() < 4 {
        return None;
    }
    let mut normal = [[0.0f64; 9]; 8];
    for &(a, b) in pairs {
        let [x, y] = a;
        let [u, v] = b;
        for row in [
            [x, y, 1.0, 0.0, 0.0, 0.0, -u * x, -u * y, u],
            [0.0, 0.0, 0.0, x, y, 1.0, -v * x, -v * y, v],
        ] {
            for i in 0..8 {
                for j in 0..9 {
                    normal[i][j] += row[i] * row[j];
                }
            }
        }
    }
    for col in 0..8 {
        let pivot =
            (col..8).max_by(|&a, &b| normal[a][col].abs().total_cmp(&normal[b][col].abs()))?;
        if normal[pivot][col].abs() < 1e-12 {
            return None;
        }
        normal.swap(col, pivot);
        let scale = normal[col][col];
        for value in &mut normal[col][col..] {
            *value /= scale;
        }
        let pivot = normal[col];
        for (row, values) in normal.iter_mut().enumerate() {
            if row != col {
                let factor = values[col];
                for i in col..9 {
                    values[i] -= factor * pivot[i];
                }
            }
        }
    }
    let map = Homography(std::array::from_fn(|i| normal[i][8]));
    map.0.iter().all(|v| v.is_finite()).then_some(map)
}
fn distance(a: Point, b: Point, size: [u32; 2]) -> f64 {
    ((a[0] - b[0]) * size[0] as f64).hypot((a[1] - b[1]) * size[1] as f64)
}
fn robust(pairs: &[Pair], size: [u32; 2], cancel: &AtomicBool) -> Option<(Homography, Vec<usize>)> {
    if pairs.len() < 8
        || pairs.len() > 128
        || size.contains(&0)
        || !pairs
            .iter()
            .all(|(a, b)| a.iter().chain(b).all(|v| v.is_finite()))
    {
        return None;
    }
    let mut state = 0x781ab29cu32;
    let mut best: Option<(Homography, Vec<usize>, f64)> = None;
    for _ in 0..160 {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        let mut ids = vec![];
        for _ in 0..32 {
            if ids.len() == 4 {
                break;
            }
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            let id = (state as usize >> 8) % pairs.len();
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
        if ids.len() != 4 {
            continue;
        }
        let Some(map) = fit(&ids.iter().map(|&i| pairs[i]).collect::<Vec<_>>()) else {
            continue;
        };
        let mut inliers = vec![];
        let mut error = 0.0;
        for (i, &(a, b)) in pairs.iter().enumerate() {
            if let Some(p) = map.project(a) {
                let d = distance(p, b, size);
                if d < 1.5 {
                    inliers.push(i);
                    error += d;
                }
            }
        }
        if best.as_ref().is_none_or(|(_, old, e)| {
            inliers.len() > old.len() || (inliers.len() == old.len() && error < *e)
        }) {
            best = Some((map, inliers, error));
        }
    }
    let (_, mut inliers, _) = best?;
    if inliers.len() < 8 || inliers.len() * 2 < pairs.len() {
        return None;
    }
    let mut map = fit(&inliers.iter().map(|&i| pairs[i]).collect::<Vec<_>>())?;
    for _ in 0..2 {
        inliers = pairs
            .iter()
            .enumerate()
            .filter_map(|(i, &(a, b))| {
                map.project(a)
                    .filter(|&p| distance(p, b, size) < 1.5)
                    .map(|_| i)
            })
            .collect();
        if inliers.len() < 8 {
            return None;
        }
        map = fit(&inliers.iter().map(|&i| pairs[i]).collect::<Vec<_>>())?;
    }
    Some((map, inliers))
}
pub(crate) fn estimate(
    first: &GrayImage,
    next: &GrayImage,
    roi: [f32; 4],
    cancel: &AtomicBool,
) -> Option<Estimate> {
    let size = [first.width(), first.height()];
    if cancel.load(Ordering::Relaxed)
        || first.dimensions() != next.dimensions()
        || size.iter().any(|&v| !(48..=640).contains(&v))
        || !roi.iter().all(|v| v.is_finite() && (0.0..=1.0).contains(v))
        || roi[0] >= roi[2]
        || roi[1] >= roi[3]
    {
        return None;
    }
    let a = pyramid(first);
    let b = pyramid(next);
    let points = corners(&a[0], roi, cancel);
    if points.len() < 8 {
        return None;
    }
    let mut pairs = vec![];
    let mut scores = vec![];
    for &p in &points {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        let Some(q) = flow(&a, &b, p, p, cancel) else {
            continue;
        };
        let Some(back) = flow(&b, &a, q, q, cancel) else {
            continue;
        };
        if (back[0] - p[0]).hypot(back[1] - p[1]) > 0.8 {
            continue;
        }
        let Some(score) = correlation(&a[0], &b[0], p, q) else {
            continue;
        };
        if score < 0.85 {
            continue;
        }
        pairs.push((
            [p[0] / size[0] as f64, p[1] / size[1] as f64],
            [q[0] / size[0] as f64, q[1] / size[1] as f64],
        ));
        scores.push(score);
    }
    let (map, inliers) = robust(&pairs, size, cancel)?;
    if inliers.len() as f32 / (points.len() as f32) < 0.4 {
        return None;
    }
    let mut bounds = [1.0f64, 1.0, 0.0, 0.0];
    for &i in &inliers {
        let p = pairs[i].0;
        bounds[0] = bounds[0].min(p[0]);
        bounds[1] = bounds[1].min(p[1]);
        bounds[2] = bounds[2].max(p[0]);
        bounds[3] = bounds[3].max(p[1]);
    }
    if (bounds[2] - bounds[0]) * (bounds[3] - bounds[1])
        < 0.15 * (roi[2] - roi[0]) as f64 * (roi[3] - roi[1]) as f64
    {
        return None;
    }
    let confidence = (inliers.len() as f64 / points.len() as f64
        * inliers.iter().map(|&i| scores[i]).sum::<f64>()
        / inliers.len() as f64)
        .clamp(0.0, 1.0) as f32;
    Some(Estimate {
        map,
        confidence,
        inliers: inliers.len(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::{DMat3, DVec3};
    use image::{GrayImage, Luma};
    use std::sync::atomic::AtomicBool;
    const W: u32 = 192;
    const H: u32 = 144;
    fn fixture(seed: u32) -> GrayImage {
        let mut state = seed;
        let noise = GrayImage::from_fn(W, H, |_, _| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            Luma([(state >> 24) as u8])
        });
        image::imageops::blur(&noise, 0.8)
    }
    fn mapped(h: DMat3, xy: [f64; 2]) -> [f64; 2] {
        let p = h * DVec3::new(xy[0], xy[1], 1.0);
        [p.x / p.z, p.y / p.z]
    }
    fn model(scale: f64, angle: f64, delta: [f64; 2], perspective: [f64; 2]) -> DMat3 {
        let (s, c) = angle.to_radians().sin_cos();
        let centered = DMat3::from_cols_array(&[
            scale * c,
            scale * s * W as f64 / H as f64,
            perspective[0],
            -scale * s * H as f64 / W as f64,
            scale * c,
            perspective[1],
            0.0,
            0.0,
            1.0,
        ]);
        let translate = |x, y| DMat3::from_cols_array(&[1.0, 0.0, 0.0, 0.0, 1.0, 0.0, x, y, 1.0]);
        translate(0.5 + delta[0] / W as f64, 0.5 + delta[1] / H as f64)
            * centered
            * translate(-0.5, -0.5)
    }
    fn warped(image: &GrayImage, h: DMat3) -> GrayImage {
        let inverse = h.inverse();
        GrayImage::from_fn(W, H, |x, y| {
            let uv = mapped(inverse, [x as f64 / W as f64, y as f64 / H as f64]);
            let x = uv[0] * W as f64;
            let y = uv[1] * H as f64;
            if x < 0.0 || y < 0.0 || x >= W as f64 - 1.0 || y >= H as f64 - 1.0 {
                return Luma([0]);
            }
            let (a, b) = (x.floor() as u32, y.floor() as u32);
            let (fx, fy) = (x.fract(), y.fract());
            let p = |x, y| image.get_pixel(x, y)[0] as f64;
            Luma([((1.0 - fy) * ((1.0 - fx) * p(a, b) + fx * p(a + 1, b))
                + fy * ((1.0 - fx) * p(a, b + 1) + fx * p(a + 1, b + 1)))
            .round() as u8])
        })
    }
    fn error(actual: [f64; 2], expected: [f64; 2]) -> f64 {
        ((actual[0] - expected[0]) * W as f64).hypot((actual[1] - expected[1]) * H as f64)
    }
    fn check(h: DMat3, next: &GrayImage) -> Estimate {
        let first = fixture(0x781a3721);
        let estimated = estimate(&first, next, [0.2, 0.2, 0.8, 0.8], &AtomicBool::new(false))
            .expect("known textured motion lost");
        let mut max_error = 0.0f64;
        for point in [
            [0.5, 0.5],
            [0.25, 0.25],
            [0.75, 0.25],
            [0.75, 0.75],
            [0.25, 0.75],
        ] {
            let e = error(estimated.project(point).unwrap(), mapped(h, point));
            max_error = max_error.max(e);
            assert!(
                e < 1.5,
                "point {point:?}: error {e}, confidence {}",
                estimated.confidence
            );
        }
        eprintln!(
            "motion fixture: max_point_error={max_error:.3}px inliers={} confidence={:.3}",
            estimated.inliers, estimated.confidence
        );
        assert!(estimated.inliers >= 8);
        assert!(estimated.confidence > 0.4);
        estimated
    }
    #[test]
    fn estimates_translation_scale_rotation_and_perspective() {
        let first = fixture(0x781a3721);
        for h in [
            model(1.0, 0.0, [10.0, -6.0], [0.0, 0.0]),
            model(1.06, 4.0, [3.0, -2.0], [0.0, 0.0]),
            model(1.02, 3.0, [2.0, -1.0], [0.06, -0.03]),
        ] {
            let image = warped(&first, h);
            let result = check(h, &image);
            let pose = result.pose([0.5, 0.5], [W, H]).unwrap();
            let center = mapped(h, [0.5, 0.5]);
            let tangent = mapped(h, [0.501, 0.5]);
            let dx = (tangent[0] - center[0]) * W as f64;
            let dy = (tangent[1] - center[1]) * H as f64;
            let scale = dx.hypot(dy) / (0.001 * W as f64);
            let angle = dy.atan2(dx).to_degrees();
            assert!((pose.scale as f64 - scale).abs() < 0.035);
            assert!((pose.rotation as f64 - angle).abs() < 1.5);
        }
    }
    #[test]
    fn blur_and_partial_occlusion_reduce_confidence_without_inventing_motion() {
        let first = fixture(0x781a3721);
        let h = model(1.01, 2.0, [4.0, 2.0], [0.0, 0.0]);
        let next = warped(&first, h);
        let baseline = check(h, &next);
        check(h, &image::imageops::blur(&next, 0.7));
        let mut partial = next;
        for y in 20..125 {
            for x in 30..77 {
                partial.put_pixel(x, y, Luma([0]));
            }
        }
        let reduced = check(h, &partial);
        assert!(reduced.confidence < baseline.confidence);
    }
    #[test]
    fn blank_frames_cuts_invalid_regions_and_cancellation_are_lost() {
        let first = fixture(0x781a3721);
        let blank = GrayImage::from_pixel(W, H, Luma([100]));
        let cancel = AtomicBool::new(false);
        assert!(estimate(&first, &blank, [0.2, 0.2, 0.8, 0.8], &cancel).is_none());
        assert!(estimate(&blank, &first, [0.2, 0.2, 0.8, 0.8], &cancel).is_none());
        assert!(estimate(&first, &fixture(0x6ab12a5b), [0.2, 0.2, 0.8, 0.8], &cancel).is_none());
        assert!(estimate(&first, &first, [0.7, 0.2, 0.3, 0.8], &cancel).is_none());
        assert!(estimate(&first, &first, [f32::NAN, 0.2, 0.8, 0.8], &cancel).is_none());
        assert!(estimate(&first, &first, [0.2, 0.2, 0.8, 0.8], &AtomicBool::new(true)).is_none());
    }
    #[test]
    fn repetitive_patterns_do_not_claim_unique_motion() {
        let checker = GrayImage::from_fn(W, H, |x, y| {
            Luma([if (x / 6 + y / 6) % 2 == 0 { 240 } else { 15 }])
        });
        let checker = image::imageops::blur(&checker, 0.8);
        assert!(
            estimate(
                &checker,
                &checker,
                [0.2, 0.2, 0.8, 0.8],
                &AtomicBool::new(false)
            )
            .is_none()
        );
    }
    #[test]
    fn multistep_motion_has_bounded_accumulated_drift() {
        let first = fixture(0x9a42b351);
        let mut previous = first.clone();
        let mut points = [[0.35, 0.35], [0.65, 0.35], [0.65, 0.65], [0.35, 0.65]];
        let initial = points;
        for step in 1..=12 {
            let h = model(
                1.005f64.powi(step),
                step as f64,
                [step as f64 * 1.1, step as f64 * -0.4],
                [step as f64 * 0.001, 0.0],
            );
            let next = warped(&first, h);
            let result = estimate(
                &previous,
                &next,
                [0.2, 0.2, 0.8, 0.8],
                &AtomicBool::new(false),
            )
            .expect("multi-step flow lost");
            for (point, initial) in points.iter_mut().zip(initial) {
                *point = result.project(*point).unwrap();
                assert!(
                    error(*point, mapped(h, initial)) < 2.0,
                    "step {step}: drift {}",
                    error(*point, mapped(h, initial))
                );
            }
            previous = next;
        }
    }

    #[test]
    fn portrait_motion_and_severe_blur_have_defined_results() {
        let first = fixture(0x781a3721);
        let h = model(1.04, 3.0, [4.0, 2.0], [0.03, 0.01]);
        let next = warped(&first, h);
        let a = image::imageops::rotate90(&first);
        let b = image::imageops::rotate90(&next);
        let result = estimate(&a, &b, [0.2, 0.2, 0.8, 0.8], &AtomicBool::new(false)).unwrap();
        let c = DMat3::from_cols_array(&[
            0.0,
            1.0,
            0.0,
            -1.0,
            0.0,
            0.0,
            1.0 - 1.0 / H as f64,
            0.0,
            1.0,
        ]);
        let transformed = c * h * c.inverse();
        for point in [[0.3, 0.3], [0.5, 0.5], [0.7, 0.7]] {
            let expected = mapped(transformed, point);
            let actual = result.project(point).unwrap();
            assert!(
                ((expected[0] - actual[0]) * H as f64).hypot((expected[1] - actual[1]) * W as f64)
                    < 1.5
            );
        }
        assert!(
            estimate(
                &first,
                &image::imageops::blur(&next, 8.0),
                [0.2, 0.2, 0.8, 0.8],
                &AtomicBool::new(false)
            )
            .is_none()
        );
    }
    #[test]
    fn bounded_input_and_mid_analysis_cancellation() {
        let first = fixture(0x781a3721);
        let cancel = AtomicBool::new(false);
        assert!(
            estimate(
                &first,
                &GrayImage::new(48, 48),
                [0.2, 0.2, 0.8, 0.8],
                &cancel
            )
            .is_none()
        );
        let huge = GrayImage::new(641, 48);
        assert!(estimate(&huge, &huge, [0.2, 0.2, 0.8, 0.8], &cancel).is_none());
        let image =
            image::imageops::resize(&first, 640, 480, image::imageops::FilterType::Triangle);
        let cancel = std::sync::Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        let thread = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(2));
            flag.store(true, std::sync::atomic::Ordering::Relaxed);
        });
        assert!(estimate(&image, &image, [0.2, 0.2, 0.8, 0.8], &cancel).is_none());
        thread.join().unwrap();
    }
    #[test]
    #[ignore = "candidate timing, run explicitly"]
    fn candidate_timing() {
        let first = fixture(0x781a3721);
        let next = warped(&first, model(1.01, 1.0, [2.0, -1.0], [0.01, 0.0]));
        for size in [[320, 240], [640, 480]] {
            let a = image::imageops::resize(
                &first,
                size[0],
                size[1],
                image::imageops::FilterType::Triangle,
            );
            let b = image::imageops::resize(
                &next,
                size[0],
                size[1],
                image::imageops::FilterType::Triangle,
            );
            let mut times = vec![];
            for _ in 0..5 {
                let start = std::time::Instant::now();
                assert!(estimate(&a, &b, [0.2, 0.2, 0.8, 0.8], &AtomicBool::new(false)).is_some());
                times.push(start.elapsed().as_secs_f64() * 1000.0);
            }
            times.sort_by(f64::total_cmp);
            eprintln!(
                "candidate timing {:?}: median={:.1}ms max={:.1}ms (5 runs)",
                size, times[2], times[4]
            );
        }
    }

    #[test]
    fn robust_fit_ignores_outliers_and_rejects_degenerate_points() {
        let h = model(1.03, 3.0, [4.0, -2.0], [0.04, 0.01]);
        let mut pairs = vec![];
        for y in 0..5 {
            for x in 0..5 {
                let a = [0.2 + x as f64 * 0.15, 0.2 + y as f64 * 0.15];
                let b = if x == 0 || (x == 1 && y < 3) {
                    [0.9 - y as f64 * 0.1, 0.1 + x as f64 * 0.2]
                } else {
                    mapped(h, a)
                };
                pairs.push((a, b));
            }
        }
        let (fit, inliers) = robust(&pairs, [W, H], &AtomicBool::new(false)).unwrap();
        assert!(inliers.len() >= 17);
        assert!(error(fit.project([0.5, 0.5]).unwrap(), mapped(h, [0.5, 0.5])) < 0.1);
        assert!(
            robust(
                &vec![([0.5, 0.5], [0.6, 0.5]); 20],
                [W, H],
                &AtomicBool::new(false)
            )
            .is_none()
        );
    }
}
