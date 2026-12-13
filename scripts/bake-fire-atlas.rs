//! Rebuild the original 32-frame fire loop and hot-core masks.
//! rustc -O scripts/bake-fire-atlas.rs -o /tmp/omv-fire-atlas
//! /tmp/omv-fire-atlas | ffmpeg -v error -f image2pipe -c:v pam -i pipe:0 -frames:v 1 assets/fire.png
use std::io::{self, Write};
const W: usize = 72;
const H: usize = 96;
fn random(x: i32, y: i32) -> f64 {
    let mut n =
        (x as u32).wrapping_mul(0x85eb_ca6b) ^ (y.rem_euclid(8) as u32).wrapping_mul(0xc2b2_ae35);
    n = (n ^ (n >> 16)).wrapping_mul(0x7feb_352d);
    n = (n ^ (n >> 15)).wrapping_mul(0x846c_a68b);
    ((n ^ (n >> 16)) as f64) / u32::MAX as f64
}
fn smooth(x: f64) -> f64 {
    let v = x.clamp(0., 1.);
    v * v * (3. - 2. * v)
}
fn noise(x: f64, y: f64) -> f64 {
    let (a, b) = (x.floor() as i32, y.floor() as i32);
    let (u, v) = (smooth(x - a as f64), smooth(y - b as f64));
    let line = |j| random(a, j) * (1. - u) + random(a + 1, j) * u;
    line(b) * (1. - v) + line(b + 1) * v
}
fn field(x: f64, z: f64, t: f64) -> (f64, f64) {
    let warp = noise(1.8 * x + 11., 3. * z - 8. * t);
    let fine = noise(x * 8. + warp * 2., z * 7. - 16. * t);
    let swirl = noise(x * 3.5 + warp * 1.7, z * 4. - 8. * t);
    let bend = (warp - 0.5) * (0.18 + z * 0.85) + (fine - 0.5) * 0.12 * z;
    let width = 0.70 * (1. - z).powf(0.68);
    let edge = width - (x - bend).abs() + (swirl - 0.49) * (0.34 + 0.45 * z) + (fine - 0.5) * 0.23;
    // Cool gaps divide the plume into tongues above its luminous base.
    let gap = (0.57 - noise(x * 6. + warp * 2., z * 2. - 8. * t)).max(0.) * z * 1.65;
    let pockets = noise(x * 7. + swirl * 2., z * 8. - 16. * t);
    let heat = edge - gap - (0.48 - pockets).max(0.) * (0.2 + z);
    let floor = 0.015 + 0.16 * x * x + 0.06 * (1. - fine);
    let envelope =
        smooth((z - floor) / 0.14) * smooth((1. - z) / 0.16) * smooth((1. - x.abs()) / 0.12);
    (
        (0.88 * smooth((heat + 0.04) / 0.13) + 0.12 * smooth((heat + 0.24) / 0.35)) * envelope,
        smooth((heat - 0.07) / 0.50) * envelope * (0.58 + 0.42 * pockets),
    )
}
fn main() -> io::Result<()> {
    let (width, height) = (8 * W, 8 * H);
    let mut out = io::BufWriter::new(io::stdout().lock());
    write!(
        out,
        "P7\nWIDTH {width}\nHEIGHT {height}\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR\n"
    )?;
    for y in 0..height {
        for x in 0..width {
            let col = x % W;
            let row = y % H;
            let frame = (y / H % 4) * 8 + x / W;
            let local = (col as f64 + 0.5) / W as f64 * 2. - 1.;
            let z = 1. - (row as f64 + 0.5) / H as f64;
            let (mask, hot) = field(local, z, frame as f64 / 32.);
            let core = y / H >= 4;
            let a = if col < 2 || col + 2 >= W || row < 2 || row + 2 >= H {
                0.
            } else if core {
                hot * 0.95
            } else {
                mask
            };
            let rgb = if core {
                [255; 3]
            } else {
                [
                    255,
                    (45. + 115. * hot + 27. * (1. - z)) as u8,
                    (9. + 19. * hot) as u8,
                ]
            };
            out.write_all(&[rgb[0], rgb[1], rgb[2], (255. * a).round() as u8])?;
        }
    }
    out.flush()
}
