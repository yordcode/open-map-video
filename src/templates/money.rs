use crate::{callout::Photo, weather::unit};
use egui::{Color32, Mesh, Painter, Pos2, Rect, Shape, Stroke, Ui, Vec2, pos2, vec2};
use serde::{Deserialize, Serialize};
use std::{path::Path, sync::Arc};

const FACE_PIXELS: u32 = 440;
const BURST_PERIOD: f64 = 2.6;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Notes {
    #[default]
    Dollars,
    #[serde(alias = "Dong")]
    Baht,
    Kyat,
    Mixed,
}

impl Notes {
    const ALL: [Self; 4] = [Self::Dollars, Self::Baht, Self::Kyat, Self::Mixed];

    fn label(self) -> &'static str {
        match self {
            Self::Dollars => "US dollars",
            Self::Baht => "Thai baht",
            Self::Kyat => "Myanmar kyat",
            Self::Mixed => "Both mixed",
        }
    }

    fn for_bill(self, index: usize) -> Self {
        match self {
            Self::Mixed if index.is_multiple_of(2) => Self::Baht,
            Self::Mixed => Self::Kyat,
            currency => currency,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Style {
    #[default]
    Dollars,
    #[serde(alias = "Dong")]
    Baht,
    Kyat,
    Mixed,
    Burst,
}

impl Style {
    pub const ALL: [Self; 5] = [
        Self::Dollars,
        Self::Baht,
        Self::Kyat,
        Self::Mixed,
        Self::Burst,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Dollars => "Dollar-style notes",
            Self::Baht => "Baht-style notes",
            Self::Kyat => "Kyat-style notes",
            Self::Mixed => "Mixed notes",
            Self::Burst => "Burst from a point",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Money {
    pub style: Style,
    pub burst_notes: Notes,
    pub density: f32,
    pub fall_speed: f32,
    pub note_size: f32,
    pub wind: f32,
    pub flip_speed: f32,
    pub opacity: f32,
    pub seed: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub front: Option<Arc<str>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub back: Option<Arc<str>>,
}

impl Default for Money {
    fn default() -> Self {
        Self {
            style: Style::Dollars,
            burst_notes: Notes::Mixed,
            density: 1.,
            fall_speed: 1.,
            note_size: 1.,
            wind: 8.,
            flip_speed: 1.,
            opacity: 1.,
            seed: 812,
            front: None,
            back: None,
        }
    }
}

impl Money {
    pub fn is_burst(&self) -> bool {
        self.style == Style::Burst
    }

    fn notes(&self) -> Notes {
        match self.style {
            Style::Dollars => Notes::Dollars,
            Style::Baht => Notes::Baht,
            Style::Kyat => Notes::Kyat,
            Style::Mixed => Notes::Mixed,
            Style::Burst => self.burst_notes,
        }
    }

    pub fn accent(&self) -> [u8; 3] {
        match self.notes() {
            Notes::Dollars => [94, 161, 112],
            Notes::Baht => [54, 155, 167],
            Notes::Kyat => [160, 91, 112],
            Notes::Mixed => [70, 164, 140],
        }
    }

    pub fn face(&self, back: bool) -> Option<&str> {
        let (preferred, fallback) = if back {
            (&self.back, &self.front)
        } else {
            (&self.front, &self.back)
        };
        preferred.as_deref().or(fallback.as_deref())
    }

    pub fn load_face(&mut self, path: &Path, back: bool) -> anyhow::Result<()> {
        let photo = super::load_template_photo(path, FACE_PIXELS)?;
        if back {
            self.back = Some(photo);
        } else {
            self.front = Some(photo);
        }
        Ok(())
    }

    pub fn clean(&mut self) {
        super::clean_template_photo(&mut self.front, FACE_PIXELS, 1_250_000);
        super::clean_template_photo(&mut self.back, FACE_PIXELS, 1_250_000);
        let defaults = Self::default();
        for (value, lo, hi, fallback) in [
            (&mut self.density, 0.1, 3., defaults.density),
            (&mut self.fall_speed, 0.15, 3., defaults.fall_speed),
            (&mut self.note_size, 0.25, 3., defaults.note_size),
            (&mut self.wind, -65., 65., defaults.wind),
            (&mut self.flip_speed, 0., 4., defaults.flip_speed),
            (&mut self.opacity, 0., 1., defaults.opacity),
        ] {
            *value = if value.is_finite() {
                value.clamp(lo, hi)
            } else {
                fallback
            };
        }
    }

    pub fn controls(&mut self, ui: &mut Ui, layer_id: u64) {
        let options = Style::ALL.map(|style| (style, style.label()));
        crate::theme::pick(ui, "Notes", &mut self.style, &options);
        for (label, value, range, step, suffix) in [
            ("Density", &mut self.density, 0.1..=3., 0.05, "×"),
            ("Fall speed", &mut self.fall_speed, 0.15..=3., 0.05, "×"),
            ("Note size", &mut self.note_size, 0.25..=3., 0.05, "×"),
            ("Wind angle", &mut self.wind, -65.0..=65., 1., "°"),
            ("Flip speed", &mut self.flip_speed, 0.0..=4., 0.05, "×"),
            ("Opacity", &mut self.opacity, 0.0..=1., 0.05, ""),
        ] {
            crate::theme::labeled(ui, label, |ui| {
                ui.add(egui::Slider::new(value, range).step_by(step).suffix(suffix))
            });
        }
        if self.is_burst() {
            let options = Notes::ALL.map(|notes| (notes, notes.label()));
            crate::theme::pick(ui, "Burst notes", &mut self.burst_notes, &options);
            ui.weak(format!(
                "One burst lasts {:.2} s at this fall speed.",
                BURST_PERIOD / f64::from(self.fall_speed)
            ));
        }
        ui.collapsing("Custom note images", |ui| {
            for (back, side) in [(false, "front"), (true, "back")] {
                let id = ui.scope_id().with((layer_id, side));
                let has_image = if back {
                    self.back.is_some()
                } else {
                    self.front.is_some()
                };
                ui.horizontal(|ui| {
                    let action = if has_image { "Replace" } else { "Add" };
                    if ui.button(format!("{action} {side}…")).clicked()
                        && let Some(path) = rfd::FileDialog::new()
                            .add_filter("Image", &["png", "jpg", "jpeg", "webp", "svg"])
                            .pick_file()
                    {
                        match self.load_face(&path, back) {
                            Ok(()) => ui.data_mut(|d| d.remove::<String>(id)),
                            Err(error) => {
                                ui.data_mut(|d| d.insert_temp(id, error.to_string()));
                            }
                        }
                    }
                    if has_image && ui.button(format!("Remove {side}")).clicked() {
                        if back {
                            self.back = None;
                        } else {
                            self.front = None;
                        }
                    }
                });
                if let Some(error) = ui.data(|d| d.get_temp::<String>(id)) {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                }
            }
        });
    }

    pub fn burst_age(&self, elapsed: f32) -> f32 {
        (f64::from(elapsed.max(0.)) * f64::from(self.fall_speed)).rem_euclid(BURST_PERIOD) as f32
    }

    fn particle(&self, frame: Rect, origin: [f32; 2], elapsed: f32, i: usize) -> Option<Bill> {
        let u = |channel| unit(self.seed, i, channel) as f32;
        let short = frame.width().min(frame.height());
        let depth = u(0);
        let wind = self.wind.to_radians().tan();
        let time = elapsed.max(0.);
        let (center, visibility) = if self.is_burst() {
            let age = self.burst_age(time) - u(1) * 0.16;
            if age < 0. {
                return None;
            }
            let leaving = 1. - super::render::smooth((age - 2.0) / 0.42);
            let arriving = super::render::smooth(age / 0.105);
            let direction = u(2) * std::f32::consts::TAU;
            let outward = (1. - (-age * 2.4).exp()) * (0.18 + 0.55 * u(3));
            let fall = 0.25 * age * age;
            let offset = vec2(
                direction.cos() * outward + wind * fall,
                direction.sin() * outward - 0.44 * age + fall,
            );
            (
                frame.lerp_inside(origin) + offset * short,
                arriving * leaving,
            )
        } else {
            let speed = time * self.fall_speed * (0.29 + 0.62 * depth);
            let y = (u(1) * 1.32 + speed).rem_euclid(1.32) - 0.16;
            let sway = (time * (1. + u(3)) + std::f32::consts::TAU * u(4)).sin() * 0.035;
            let drift = wind * speed * frame.height() / frame.width();
            let x = (u(2) * 1.3 + drift + sway).rem_euclid(1.3) - 0.15;
            (frame.lerp_inside([x, y]), 1.)
        };
        let slip = time * self.flip_speed;
        let flip = (u(5) * std::f32::consts::TAU + slip * (2.0 + 4. * u(6))).cos();
        let tilt = u(7) * std::f32::consts::TAU + slip * (0.25 + u(1));
        let width = short * self.note_size * (0.07 + 0.15 * depth);
        let horizontal = Vec2::angled(tilt);
        let right = horizontal * width * flip.abs().max(0.035);
        let down = vec2(-horizontal.y, horizontal.x)
            * width
            * 0.46
            * (0.75 + 0.25 * (slip + u(8) * 8.).sin().abs());
        let alpha = (self.opacity * visibility * (0.68 + 0.32 * depth)).clamp(0., 1.);
        (alpha > 0.005).then_some(Bill {
            center,
            right,
            down,
            back: flip < 0.,
            notes: self.notes().for_bill(i),
            alpha,
            shade: 0.66 + flip.abs() * 0.34,
        })
    }

    pub fn paint(
        &self,
        p: &Painter,
        frame: Rect,
        origin: [f32; 2],
        elapsed: f32,
        photos: [Photo; 2],
    ) -> Vec<Rect> {
        let p = p.with_clip_rect(frame);
        let count = (self.density * if self.is_burst() { 76. } else { 70. }).round() as usize;
        let mut rendered = Vec::with_capacity(count);
        // Depth controls scale and sorting. Sorting keeps nearer notes over the smaller ones.
        let mut particles: Vec<_> = (0..count)
            .filter_map(|i| self.particle(frame, origin, elapsed, i))
            .collect();
        particles.sort_by(|a, b| a.down.length_sq().total_cmp(&b.down.length_sq()));
        for bill in particles {
            let corners = [
                bill.point(0., 0.),
                bill.point(1., 0.),
                bill.point(1., 1.),
                bill.point(0., 1.),
            ];
            let bounds = Rect::from_points(&corners).intersect(frame);
            if !bounds.is_positive() {
                continue;
            }
            let opacity = bill.alpha;
            if let Some((id, size)) = photos[bill.back as usize] {
                let scale = (1. / size.x).max(0.46 / size.y);
                let uv = Rect::from_center_size(pos2(0.5, 0.5), vec2(1., 0.46) / scale / size);
                let shade = (bill.shade * 255.).round() as u8;
                let color = Color32::from_gray(shade).gamma_multiply(opacity);
                let mut mesh = Mesh::with_texture(id);
                for (pos, uv) in corners.into_iter().zip([
                    uv.left_top(),
                    uv.right_top(),
                    uv.right_bottom(),
                    uv.left_bottom(),
                ]) {
                    mesh.vertices.push(egui::epaint::Vertex { pos, uv, color });
                }
                mesh.indices.extend([0, 1, 2, 0, 2, 3]);
                p.add(Shape::mesh(mesh));
            } else {
                bill.draw(&p, corners);
            }
            rendered.push(bounds);
        }
        rendered
    }
}

struct Bill {
    center: Pos2,
    right: Vec2,
    down: Vec2,
    back: bool,
    notes: Notes,
    alpha: f32,
    shade: f32,
}

impl Bill {
    fn point(&self, x: f32, y: f32) -> Pos2 {
        self.center + self.right * (x - 0.5) + self.down * (y - 0.5)
    }

    fn draw(&self, p: &Painter, corners: [Pos2; 4]) {
        let (paper, line, accent) = match self.notes {
            Notes::Baht => ([171, 220, 209], [38, 95, 105], [107, 165, 143]),
            Notes::Kyat => ([228, 193, 211], [121, 57, 81], [187, 113, 141]),
            _ => ([214, 222, 191], [57, 95, 64], [130, 155, 97]),
        };
        let color = |[r, g, b]: [u8; 3], scale: f32| {
            Color32::from_rgb(
                (r as f32 * self.shade) as u8,
                (g as f32 * self.shade) as u8,
                (b as f32 * self.shade) as u8,
            )
            .gamma_multiply(self.alpha * scale)
        };
        let width = (self.down.length() * 0.05).clamp(0.55, 2.);
        let rule = Stroke::new(width, color(line, 0.93));
        let outline = |x0, y0, x1, y1| {
            vec![
                self.point(x0, y0),
                self.point(x1, y0),
                self.point(x1, y1),
                self.point(x0, y1),
            ]
        };
        p.add(Shape::convex_polygon(
            corners.to_vec(),
            color(paper, 1.),
            Stroke::NONE,
        ));
        p.add(Shape::closed_line(outline(0.06, 0.10, 0.94, 0.90), rule));
        if self.right.length() < 7. {
            return;
        }
        let oval = |rx, ry| {
            (0..28)
                .map(|i| {
                    let a = i as f32 / 28. * std::f32::consts::TAU;
                    self.point(0.5 + rx * a.cos(), 0.5 + ry * a.sin())
                })
                .collect()
        };
        p.add(Shape::convex_polygon(
            oval(0.18, 0.32),
            color(accent, 0.8),
            rule,
        ));
        if self.back {
            p.add(Shape::closed_line(outline(0.37, 0.39, 0.63, 0.70), rule));
            for x in [0.41, 0.47, 0.53, 0.59] {
                p.line_segment([self.point(x, 0.40), self.point(x, 0.69)], rule);
            }
            p.add(Shape::line(
                vec![
                    self.point(0.34, 0.4),
                    self.point(0.5, 0.26),
                    self.point(0.66, 0.4),
                ],
                rule,
            ));
        } else {
            p.add(Shape::convex_polygon(
                vec![
                    self.point(0.5, 0.26),
                    self.point(0.6, 0.52),
                    self.point(0.5, 0.72),
                    self.point(0.4, 0.52),
                ],
                color(line, 0.85),
                Stroke::NONE,
            ));
        }
        for y in [0.24, 0.33, 0.66, 0.75] {
            p.line_segment([self.point(0.12, y), self.point(0.27, y)], rule);
            p.line_segment([self.point(0.73, y), self.point(0.88, y)], rule);
        }
    }
}
