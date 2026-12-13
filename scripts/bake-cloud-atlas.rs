//! Rebuild the bundled cloud texture from original procedural volumes.
//! rustc -O scripts/bake-cloud-atlas.rs -o /tmp/omv-cloud-atlas
//! /tmp/omv-cloud-atlas | ffmpeg -v error -f image2pipe -c:v pam -i pipe:0 -frames:v 1 assets/clouds.png
use std::io::{self, Write};
const SIDE: usize = 160;
const GRID: usize = 32;

fn hash(mut x: u32) -> f32 {
    x = (x ^ (x >> 16)).wrapping_mul(0x7feb352d);
    x = (x ^ (x >> 15)).wrapping_mul(0x846ca68b);
    ((x ^ (x >> 16)) >> 8) as f32 / 16777216.
}
fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}
struct Volume {
    noise: Vec<f32>,
    lobes: Vec<([f32; 3], [f32; 3])>,
    form: usize,
}
impl Volume {
    fn new(tile: usize) -> Self {
        let seed = (tile as u32 + 1).wrapping_mul(0x9e3779b9);
        let random = |i: u32| hash(seed ^ i.wrapping_mul(0x85ebca6b));
        let form = tile / 4;
        let mut lobes = vec![([0., 0., 0.], [0.64, 0.43, 0.32])];
        for i in 0..16 {
            let n = i * 7 + 1;
            let x = (random(n) * 2. - 1.) * 0.65;
            let y = (random(n + 1) * 2. - 1.) * (1. - 0.6 * x.abs()) * 0.50;
            let z = (random(n + 2) - 0.5) * 0.24;
            let size = 0.19 + random(n + 3) * 0.20;
            lobes.push((
                [x, y, z],
                [
                    size * (0.85 + 0.42 * random(n + 4)),
                    size,
                    size * (0.65 + 0.65 * random(n + 5)),
                ],
            ));
        }
        Self {
            noise: (0..GRID.pow(3)).map(|i| random(i as u32 + 150)).collect(),
            lobes,
            form,
        }
    }
    fn noise(&self, x: f32, y: f32, z: f32) -> f32 {
        let c = [x, y, z].map(|p| p.floor() as i32 as usize);
        let t = [x, y, z].map(|p| {
            let f = p - p.floor();
            f * f * (3. - 2. * f)
        });
        let at = |x: usize, y: usize, z: usize| {
            self.noise[((z & 31) * GRID + (y & 31)) * GRID + (x & 31)]
        };
        let plane = |z| {
            lerp(
                lerp(at(c[0], c[1], z), at(c[0] + 1, c[1], z), t[0]),
                lerp(at(c[0], c[1] + 1, z), at(c[0] + 1, c[1] + 1, z), t[0]),
                t[1],
            )
        };
        lerp(plane(c[2]), plane(c[2] + 1), t[2]) - 0.5
    }
    fn density(&self, x: f32, y: f32, z: f32) -> f32 {
        let (x, y) = if self.form == 0 {
            (x * 0.94, y * 1.5 + 0.20 * (4. * x).sin() - z * 0.4)
        } else {
            (x, y)
        };
        let mut shape = -10.0_f32;
        for (center, r) in &self.lobes {
            let a = (x - center[0]) / r[0];
            let b = (y - center[1]) / r[1];
            let c = (z - center[2]) / r[2];
            shape = shape.max(1. - a * a - b * b - c * c);
        }
        if shape < -1.6 {
            return 0.;
        }
        let wx = x + self.noise(x * 3., y * 3., z * 3.) * 0.16;
        let wy = y + self.noise(8. + x * 3., y * 3., 2. + z * 3.) * 0.16;
        let f = if self.form == 0 { 8. } else { 4.2 };
        let n = self.noise(wx * f, wy * f, z * f)
            + 0.55 * self.noise(5. + wx * f * 2.1, wy * f * 2.1, z * f * 2.1)
            + 0.26 * self.noise(wx * f * 4.4, 7. + wy * f * 4.4, z * f * 4.4)
            + 0.12 * self.noise(wx * f * 9., wy * f * 9., z * f * 9.);
        ((shape + 1.65 * n - 0.1) * 0.9).clamp(0., 1.4)
    }
    fn pixel(&self, x: f32, y: f32) -> [u8; 4] {
        let mut trans = 1.;
        let mut radiance = 0.;
        let step = 0.037;
        for i in 0..39 {
            let z = 0.70 - i as f32 * step;
            let d = self.density(x, y, z);
            if d <= 0. {
                continue;
            }
            let mut occlusion = 0.;
            for k in 1..=5 {
                let h = k as f32 * 0.08;
                occlusion += self.density(x - 0.7 * h, y - 0.40 * h, z + h) * 0.12;
            }
            let sunlight = (-occlusion * 4.3).exp();
            let illumination = 0.36 + 0.64 * sunlight;
            let a = 1. - (-d * step * [4.7, 8.2, 11.][self.form]).exp();
            radiance += trans * a * illumination;
            trans *= 1. - a;
            if trans < 0.003 {
                break;
            }
        }
        let alpha = 1. - trans;
        // Transparent gutters permit bilinear filtering between adjacent cells.
        let edge = ((1. - x.abs().max(y.abs()) / 1.16) * 14.).clamp(0., 1.);
        let grey = (255. * (radiance / alpha.max(0.00001)).powf(0.72)).round() as u8;
        [grey, grey, grey, (255. * alpha * edge).round() as u8]
    }
}
fn main() {
    let (w, h) = (SIDE * 4, SIDE * 3);
    let mut pixels = vec![0u8; w * h * 4];
    for tile in 0..12 {
        let volume = Volume::new(tile);
        for y in 2..SIDE - 2 {
            for x in 2..SIDE - 2 {
                let uv = |p| ((p as f32 + 0.5) / SIDE as f32 - 0.5) * 2.32;
                let i = (((tile / 4 * SIDE + y) * w) + tile % 4 * SIDE + x) * 4;
                pixels[i..i + 4].copy_from_slice(&volume.pixel(uv(x), uv(y)));
            }
        }
    }
    let mut out = io::BufWriter::new(io::stdout().lock());
    write!(
        out,
        "P7\nWIDTH {w}\nHEIGHT {h}\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR\n"
    )
    .unwrap();
    out.write_all(&pixels).unwrap();
}
