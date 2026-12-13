//! A dropped graphic strikes its resting baseline, scatters chips and settles.
use super::{Curve, Sample};
use egui::{Color32, Rect, Shape, Stroke, pos2, vec2};
use serde::{Deserialize, Serialize};

pub(super) const CONTACT: f32 = 0.60;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Ground {
    #[default]
    Concrete,
    Soil,
    Wood,
    Metal,
}
impl Ground {
    pub(super) const ALL: [(Self, &'static str); 4] = [
        (Self::Concrete, "Concrete"),
        (Self::Soil, "Soil"),
        (Self::Wood, "Wood"),
        (Self::Metal, "Metal"),
    ];
    fn colors(self) -> ([u8; 3], [u8; 3]) {
        match self {
            Self::Concrete => ([143, 145, 149], [201, 198, 186]),
            Self::Soil => ([126, 86, 58], [162, 123, 83]),
            Self::Wood => ([152, 99, 61], [222, 166, 97]),
            Self::Metal => ([151, 163, 173], [255, 200, 110]),
        }
    }
}
#[derive(Clone, Copy, Default, PartialEq, Debug, Serialize, Deserialize)]
pub enum Style {
    #[default]
    Dust,
    Shockwave,
    Rubble,
    Cracks,
    Break,
}
impl Style {
    pub(super) const ALL: [(Self, &'static str); 5] = [
        (Self::Dust, "Construction dust"),
        (Self::Shockwave, "Shockwave"),
        (Self::Rubble, "Flying rubble"),
        (Self::Cracks, "Ground cracks"),
        (Self::Break, "Ground break"),
    ];
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Impact {
    pub style: Style,
    pub force: f32,
    pub ground: Ground,
    pub seed: u32,
}
impl Default for Impact {
    fn default() -> Self {
        Self {
            style: Style::Dust,
            force: 1.,
            ground: Ground::Concrete,
            seed: 17,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Burst {
    impact: Impact,
    age: f32,
}

impl Impact {
    pub(super) fn apply(self, s: &mut Sample, x: f32, exit: bool, curve: Curve) {
        if x <= 0. || x >= 1. {
            return;
        }
        let lift = if x < CONTACT {
            let approach = curve.sample(x / CONTACT);
            let lift = if exit {
                (std::f32::consts::PI * approach).sin() * 0.11
            } else {
                (1. - approach.powi(2)) * 0.62
            };
            lift * self.force.sqrt()
        } else {
            let age = ((x - CONTACT) / (1. - CONTACT)).clamp(0., 1.);
            let bounce = (age * std::f32::consts::PI * 2.).sin().abs() * (1. - age).powi(2);

            if exit {
                s.alpha *= 1. - curve.sample(age);
            }
            s.bursts[usize::from(exit)] = Some(Burst { impact: self, age });
            0.067 * self.force * bounce
        };
        s.displacement.y -= lift;
        s.impact_lift -= lift;
    }
}
impl Burst {
    pub(super) fn shapes(self, shapes: &mut Vec<Shape>, b: Rect, view: Rect) {
        let a = self.age;
        let impact = self.impact;
        let floor = b.center_bottom();
        let unit = view.height() / 1080.;
        let reach = (b.width() * 0.46).clamp(36. * unit, 260. * unit) * impact.force.sqrt();
        let height = 75. * unit * impact.force;
        let (chip, dust) = impact.ground.colors();
        let fade = 1. - a;
        let tint = |rgb: [u8; 3], alpha: f32| {
            Color32::from_rgba_unmultiplied(
                rgb[0],
                rgb[1],
                rgb[2],
                (255. * alpha.clamp(0., 1.)) as u8,
            )
        };
        let random = |i, channel| crate::weather::unit(impact.seed, i, channel) as f32;
        if matches!(impact.style, Style::Cracks | Style::Break) {
            self.fissures(shapes, floor, reach, unit, chip, dust);
            if impact.style == Style::Cracks {
                return;
            }
        }
        if impact.style == Style::Shockwave {
            for wave in 0..3 {
                let ph = (a - wave as f32 * 0.09).max(0.);
                if wave > 0 && ph <= 0. {
                    continue;
                }
                let radius = reach * (0.12 + 2.4 * ph.sqrt());
                let oval = Rect::from_center_size(floor, vec2(radius * 2., radius * 0.26));
                shapes.push(Shape::ellipse_stroke(
                    oval.center(),
                    oval.size() * 0.5,
                    Stroke::new((4.5 - wave as f32) * unit * fade, tint(dust, fade * 0.9)),
                ));
            }
            return;
        }
        let rocky = matches!(impact.style, Style::Rubble | Style::Break);
        let count = (12. + 14. * impact.force) as usize;
        for i in 0..count {
            let side = if i % 2 == 0 { -1. } else { 1. };
            let r = random(i, 1);
            let origin = side * (0.06 + 0.44 * random(i, 2)) * b.width();
            let v = (0.25 + 0.75 * r) * height * if rocky { 1.55 } else { 1. };
            let dx = side * reach * (0.60 + 1.8 * random(i, 3)) * a.sqrt();
            let y = -(4. * v * a * (1. - a) - height * 0.45 * a * a).max(0.);
            let at = floor + vec2(origin + dx, y);
            let size = (1.7 + 3. * r) * unit * impact.force.sqrt() * if rocky { 2.5 } else { 1. };
            if !rocky && (i % 2 == 0 || i % 3 == 1) && impact.ground != Ground::Metal {
                let rad = (13. + 18. * r) * unit * (0.65 + 2.3 * a) * impact.force.sqrt();
                let center = floor + vec2(origin + dx, y * 0.38 + random(i, 6) * rad * 0.3);
                soft_dust(
                    shapes,
                    center,
                    vec2(1.45 * rad, rad * 0.72),
                    tint(dust, 0.53 * fade),
                );
            } else {
                let sliver = match impact.ground {
                    Ground::Wood => 3.8,
                    Ground::Metal => 5.,
                    _ => 1.25,
                };
                let d =
                    egui::Vec2::angled(random(i, 4) * std::f32::consts::TAU + side * a * 3.) * size;
                let normal = d.rot90() * 0.56;
                let color = if impact.ground == Ground::Metal && i % 3 == 0 {
                    dust
                } else {
                    chip
                };
                shapes.push(Shape::convex_polygon(
                    vec![at - d * sliver, at + normal, at + d * sliver, at - normal],
                    tint(color, fade * 0.9),
                    Stroke::NONE,
                ));
                if rocky {
                    shapes.push(Shape::convex_polygon(
                        vec![at - d * sliver, at + normal, at + d * 0.65],
                        tint(dust, fade * 0.8),
                        Stroke::NONE,
                    ));
                }
            }
        }
        // A low ring expands along the contact surface.
        let width = reach * (0.12 + 1.7 * a);
        let points = (0..32)
            .map(|i| {
                let theta = i as f32 * std::f32::consts::TAU / 32.;
                pos2(
                    floor.x + theta.cos() * width,
                    floor.y + theta.sin() * width * 0.07,
                )
            })
            .collect();
        shapes.push(Shape::closed_line(
            points,
            Stroke::new((1. + impact.force) * unit, tint(dust, fade * fade * 0.8)),
        ));
    }
}

impl Burst {
    fn fissures(
        self,
        shapes: &mut Vec<Shape>,
        at: egui::Pos2,
        reach: f32,
        unit: f32,
        chip: [u8; 3],
        dust: [u8; 3],
    ) {
        let a = self.age;
        let growth = (a * 3.).min(1.);
        let fade = (1. - a).min(0.5) * 2.;
        let tone = |c: [u8; 3], alpha: f32| {
            Color32::from_rgba_unmultiplied(c[0], c[1], c[2], (alpha * fade * 255.) as u8)
        };
        let shadow = tone(chip.map(|c| c / 3), 0.95);
        let rim = tone(dust, 0.88);
        for arm in 0usize..9 {
            let jitter = |node: usize, channel| {
                crate::weather::unit(self.impact.seed, arm * 16 + node, channel) as f32
            };
            let angle = (arm as f32 + jitter(0, 7) * 0.5) * std::f32::consts::TAU / 9.;
            let dir = vec2(angle.cos(), angle.sin() * 0.32);
            let side = vec2(-angle.sin(), angle.cos() * 0.32);
            let length = reach * (0.65 + jitter(0, 8)) * 1.35;
            let mut last = at;
            for step in 1..=6 {
                let part = (growth * 6. - (step - 1) as f32).clamp(0., 1.);
                if part <= 0. {
                    break;
                }
                let point = at
                    + dir * (length * step as f32 / 6.)
                    + side * ((jitter(step, 9) - 0.5) * length * 0.23);
                let tip = last + (point - last) * part;
                let width = (4.2 - 0.42 * step as f32) * unit * self.impact.force.sqrt();
                shapes.push(Shape::line_segment(
                    [last + vec2(0., unit), tip + vec2(0., unit)],
                    Stroke::new(width + unit, rim),
                ));
                shapes.push(Shape::line_segment([last, tip], Stroke::new(width, shadow)));
                if step % 2 == 0 {
                    let branch =
                        (dir + side * (jitter(step, 11) - 0.5) * 4.) * length * 0.14 * part;
                    shapes.push(Shape::line_segment(
                        [tip, tip + branch],
                        Stroke::new(width * 0.66, rim),
                    ));
                }
                if self.impact.style == Style::Break && step <= 3 {
                    let lift = (std::f32::consts::PI * a).sin() * unit * self.impact.force * 17.;
                    let offset = side * length * 0.06 * part;
                    let crown = last + (tip - last) * 0.55 + offset - vec2(0., lift);
                    shapes.push(Shape::convex_polygon(
                        vec![last, tip, crown],
                        tone(chip, 0.8),
                        Stroke::new(unit * 0.8, rim),
                    ));
                }
                last = point;
            }
        }
    }
}

/// One soft radial puff. Vertex alpha tapers to zero around the rim without texture uploads.
fn soft_dust(out: &mut Vec<Shape>, center: egui::Pos2, radius: egui::Vec2, tint: Color32) {
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(center, tint);
    for i in 0..16 {
        let dir = egui::Vec2::angled(i as f32 * std::f32::consts::TAU / 16.);
        mesh.colored_vertex(center + dir * radius, Color32::TRANSPARENT);
        mesh.add_triangle(0, i + 1, (i + 1) % 16 + 1);
    }
    out.push(Shape::mesh(mesh));
}
