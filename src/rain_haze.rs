//! A low-resolution distance map softens the ground haze at both outer and
//! inner boundaries. The geographic triangles provide the exact coverage.
use super::*;
use resvg::tiny_skia::{Paint, PathBuilder, Pixmap, Stroke, Transform};

pub(super) struct Haze {
    min: DVec2,
    span: DVec2,
    size: [usize; 2],
    distance: Vec<f32>,
    texture: Option<(f32, egui::TextureHandle)>,
}
impl Haze {
    pub(super) fn new(rings: &[Vec<DVec2>], extent_m: f32, side: usize) -> Self {
        let (mut min, mut max) = (DVec2::splat(f64::INFINITY), DVec2::splat(f64::NEG_INFINITY));
        for &p in rings.iter().flatten() {
            min = min.min(p);
            max = max.max(p);
        }
        let span = (max - min).max(DVec2::splat(f64::EPSILON));
        let size = span
            .to_array()
            .map(|v| ((v / span.max_element() * side as f64).ceil() as usize).max(4) + 2);
        let [w, h] = size;
        let step = span / DVec2::new((w - 2) as f64, (h - 2) as f64);
        let min = min - step;
        let span = step * DVec2::new(w as f64, h as f64);
        let mut path = PathBuilder::new();
        for ring in rings {
            for (i, p) in ring.iter().enumerate() {
                let v = ((*p - min) / step).as_vec2();
                if i == 0 {
                    path.move_to(v.x, v.y);
                } else {
                    path.line_to(v.x, v.y);
                }
            }
            path.close();
        }
        let mut pixels = Pixmap::new(w as u32, h as u32).unwrap();
        let mut inside = Pixmap::new(w as u32, h as u32).unwrap();
        let paint = Paint {
            anti_alias: true,
            ..Default::default()
        };
        if let Some(path) = path.finish() {
            inside.fill_path(
                &path,
                &paint,
                resvg::tiny_skia::FillRule::EvenOdd,
                Transform::identity(),
                None,
            );
            pixels.stroke_path(
                &path,
                &paint,
                &Stroke {
                    width: 1.,
                    ..Default::default()
                },
                Transform::identity(),
                None,
            );
        }
        let unit = metres(min) / f64::from(extent_m.max(f32::MIN_POSITIVE));
        let (dx, dy) = ((step.x * unit) as f32, (step.y * unit) as f32);
        let diagonal = dx.hypot(dy);
        let mut distance: Vec<f32> = pixels
            .pixels()
            .iter()
            .map(|p| if p.alpha() > 0 { 0. } else { f32::INFINITY })
            .collect();
        for i in 0..distance.len() {
            let x = i % w;
            let mut d = distance[i];
            if x > 0 {
                d = d.min(distance[i - 1] + dx);
            }
            if i >= w {
                d = d.min(distance[i - w] + dy);
                if x > 0 {
                    d = d.min(distance[i - w - 1] + diagonal);
                }
                if x + 1 < w {
                    d = d.min(distance[i - w + 1] + diagonal);
                }
            }
            distance[i] = d;
        }
        for i in (0..distance.len()).rev() {
            let x = i % w;
            let mut d = distance[i];
            if x + 1 < w {
                d = d.min(distance[i + 1] + dx);
            }
            if i + w < distance.len() {
                d = d.min(distance[i + w] + dy);
                if x > 0 {
                    d = d.min(distance[i + w - 1] + diagonal);
                }
                if x + 1 < w {
                    d = d.min(distance[i + w + 1] + diagonal);
                }
            }
            distance[i] = d;
        }
        for (d, p) in distance.iter_mut().zip(inside.pixels()) {
            if p.alpha() < 128 {
                *d = 0.;
            }
        }
        Self {
            min,
            span,
            size,
            distance,
            texture: None,
        }
    }
    pub(super) fn uv(&self, p: DVec2) -> Pos2 {
        let v = (p - self.min) / self.span;
        egui::pos2(v.x as f32, v.y as f32)
    }
    pub(super) fn edge(&self, world: DVec2, softness: f32) -> f32 {
        let uv = (world - self.min) / self.span;
        if uv.min_element() < 0. || uv.max_element() >= 1. {
            return 0.;
        }
        let x = (uv.x * self.size[0] as f64 - 0.5).clamp(0., (self.size[0] - 1) as f64);
        let y = (uv.y * self.size[1] as f64 - 0.5).clamp(0., (self.size[1] - 1) as f64);
        let sample = |yy: usize| {
            let row = yy * self.size[0];
            let a = self.distance[row + x as usize];
            let b = self.distance[row + (x as usize + 1).min(self.size[0] - 1)];
            a + (b - a) * x.fract() as f32
        };
        let top = sample(y as usize);
        let bottom = sample((y as usize + 1).min(self.size[1] - 1));
        ((top + (bottom - top) * y.fract() as f32) / (softness * 0.35)).clamp(0., 1.)
    }
    pub(super) fn texture(&mut self, ctx: &egui::Context, softness: f32) -> egui::TextureId {
        if let Some((old, texture)) = &self.texture
            && *old == softness
        {
            return texture.id();
        }
        let pixels = self
            .distance
            .iter()
            .map(|d| {
                egui::Color32::from_white_alpha(
                    (255. * (d / (softness * 0.35)).clamp(0., 1.)) as u8,
                )
            })
            .collect();
        let image = egui::ColorImage::new(self.size, pixels);
        let texture = ctx.load_texture("rain haze", image, egui::TextureOptions::LINEAR);
        let id = texture.id();
        self.texture = Some((softness, texture));
        id
    }
}
