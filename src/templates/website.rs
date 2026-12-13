use super::render::{card_font, pointer, smooth};
use crate::keyframes::TransformTracks;
use egui::{Color32, FontId, Mesh, Painter, Rect, Shape, Stroke, StrokeKind, Ui, pos2, vec2};
use serde::{Deserialize, Serialize};

pub const CLICK: f32 = 0.49;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Style {
    #[default]
    Gold,
    Silver,
    Graphite,
}

impl Style {
    pub const ALL: [Self; 3] = [Self::Gold, Self::Silver, Self::Graphite];

    pub fn label(self) -> &'static str {
        match self {
            Self::Gold => "Gold website button",
            Self::Silver => "Silver website button",
            Self::Graphite => "Graphite website button",
        }
    }

    fn color(self) -> [u8; 3] {
        match self {
            Self::Gold => [211, 173, 58],
            Self::Silver => [167, 175, 190],
            Self::Graphite => [57, 62, 73],
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Icon {
    #[default]
    None,
    Arrow,
    Search,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Button {
    pub style: Style,
    pub eyebrow: String,
    pub title: String,
    pub tagline: String,
    pub before: String,
    pub after: String,
    pub font: String,
    pub color: [u8; 3],
    pub pressed_color: [u8; 3],
    pub label_color: [u8; 3],
    pub title_color: [u8; 3],
    pub dark: bool,
    pub card: bool,
    pub metallic: bool,
    pub icon: Icon,
    pub outline: bool,
    pub centered: bool,
    pub button_radius: f32,
    pub card_radius: f32,
    pub width: f32,
    pub tracks: TransformTracks,
    pub sound: bool,
    pub volume: f32,
    pub fade: bool,
}

impl Default for Button {
    fn default() -> Self {
        Self {
            style: Style::Gold,
            eyebrow: String::new(),
            title: String::new(),
            tagline: String::new(),
            before: "harbour.example".into(),
            after: "harbour.example".into(),
            font: "Inter".into(),
            color: Style::Gold.color(),
            pressed_color: Style::Gold.color(),
            label_color: [255; 3],
            title_color: [17, 24, 39],
            dark: false,
            card: false,
            metallic: true,
            icon: Icon::None,
            outline: false,
            centered: true,
            button_radius: 0.028,
            card_radius: 0.045,
            width: 72.,
            tracks: Default::default(),
            sound: true,
            volume: 0.8,
            fade: true,
        }
    }
}

impl Button {
    pub fn new(style: Style) -> Self {
        Self {
            style,
            color: style.color(),
            pressed_color: style.color(),
            ..Default::default()
        }
    }

    pub fn clean(&mut self) {
        super::clean_placement(&mut self.tracks, &mut self.width, 72.);
        for (value, fallback, max) in [
            (&mut self.volume, 0.8, 1.),
            (&mut self.button_radius, 0.028, 0.12),
            (&mut self.card_radius, 0.045, 0.12),
        ] {
            *value = if value.is_finite() {
                value.clamp(0., max)
            } else {
                fallback
            };
        }
    }

    pub fn controls(&mut self, ui: &mut Ui, fonts: &[String]) {
        let previous_style = self.style;
        let options = Style::ALL.map(|style| (style, style.label()));
        crate::theme::pick(ui, "Style", &mut self.style, &options);
        if self.style != previous_style {
            for color in [&mut self.color, &mut self.pressed_color] {
                if *color == previous_style.color() {
                    *color = self.style.color();
                }
            }
        }
        for (label, field, multiline) in [
            ("Eyebrow line", &mut self.eyebrow, false),
            ("Title", &mut self.title, false),
            ("Tagline", &mut self.tagline, true),
            ("Button text", &mut self.before, false),
            ("Label after the click", &mut self.after, false),
        ] {
            super::editor::text(ui, label, field, multiline);
        }
        crate::inspector::font_row(ui, "Font", &mut self.font, fonts);
        super::editor::click_sound_controls(ui, &mut self.sound, &mut self.volume, 5.);
        ui.collapsing("Colors", |ui| {
            for (label, color) in [
                ("Button color", &mut self.color),
                ("Button color after the click", &mut self.pressed_color),
                ("Button text", &mut self.label_color),
                ("Title", &mut self.title_color),
            ] {
                ui.horizontal(|ui| {
                    crate::theme::colour_button_srgb(ui, color);
                    ui.label(label);
                });
                if label == "Button color" {
                    super::editor::swatches(ui, color);
                }
            }
            ui.checkbox(&mut self.dark, "Dark background");
            ui.checkbox(&mut self.card, "Show card background");
        });
        ui.collapsing("Button shape", |ui| {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.metallic, false, "Flat");
                ui.selectable_value(&mut self.metallic, true, "Metallic");
            });
            ui.horizontal(|ui| {
                for (icon, label) in [
                    (Icon::None, "None"),
                    (Icon::Arrow, "Arrow"),
                    (Icon::Search, "Search"),
                ] {
                    ui.selectable_value(&mut self.icon, icon, label);
                }
            });
            ui.checkbox(&mut self.outline, "Outline button only");
            ui.checkbox(&mut self.centered, "Center the button");
            for (label, radius) in [
                ("Button corner radius", &mut self.button_radius),
                ("Card corner radius", &mut self.card_radius),
            ] {
                ui.add(
                    egui::DragValue::new(radius)
                        .range(0.0..=0.12)
                        .speed(0.001)
                        .fixed_decimals(3)
                        .prefix(format!("{label} ")),
                );
            }
        });
        ui.checkbox(&mut self.fade, "Fade out at the end");
    }

    pub fn paint(&self, painter: &Painter, frame: Rect, pos: [f32; 2], phase: f32) -> Vec<Rect> {
        let alpha = smooth(phase / 0.09)
            * if self.fade {
                1. - smooth((phase - 0.87) / 0.13)
            } else {
                1.
            };
        if alpha <= 0.001 {
            return Vec::new();
        }
        let mut p = painter.with_clip_rect(frame);
        p.multiply_opacity(alpha);
        let width =
            frame.width() * self.tracks.size.sample(phase, self.width).clamp(12., 100.) / 100.;
        let u = width / 600.;
        // stretching widens the card, its title lines and the button by the same amount
        let extra = 600. * (self.tracks.stretch.unwrap_or(1.).max(1.) - 1.);
        let center = frame.lerp_inside([
            self.tracks.x.sample(phase, pos[0]),
            self.tracks.y.sample(phase, pos[1]),
        ]);
        let mut parts = Vec::new();
        if self.dark {
            p.rect_filled(frame, 0., Color32::from_rgb(16, 20, 29));
        }
        let ink = |[r, g, b]: [u8; 3]| Color32::from_rgb(r, g, b);
        let layout =
            |label: &str, size: f32, weight: u16, color: Color32, rows: usize, limit: f32| {
                let mut job = egui::text::LayoutJob::simple(
                    label.into(),
                    FontId::new((size * u).max(1.), card_font(&p, &self.font, weight)),
                    color,
                    limit * u,
                );
                job.wrap.max_rows = rows;
                p.layout_job(job)
            };
        let title_ink = if self.dark && self.title_color == [17, 24, 39] {
            Color32::from_rgb(237, 240, 247)
        } else {
            ink(self.title_color)
        };
        let mut lines = Vec::new();
        for (label, size, weight, rows) in [
            (&self.eyebrow, 16., 700, 1),
            (&self.title, 36., 700, 2),
            (&self.tagline, 19., 400, 3),
        ] {
            if !label.trim().is_empty() {
                lines.push(layout(label, size, weight, title_ink, rows, 512. + extra));
            }
        }
        let before = layout(
            &self.before.replace(['\n', '\r'], " "),
            28.,
            700,
            ink(self.label_color),
            1,
            460.,
        );
        let after = layout(
            &self.after.replace(['\n', '\r'], " "),
            28.,
            700,
            ink(self.label_color),
            1,
            460.,
        );
        let button_label = if phase >= CLICK { &after } else { &before };
        let header_height = lines.iter().map(|g| g.size().y + 10. * u).sum::<f32>();
        let card = Rect::from_center_size(center, vec2(width + extra * u, header_height + 138. * u));
        if self.card {
            p.rect_filled(
                card,
                (self.card_radius * width).min(card.height() / 2.),
                if self.dark {
                    Color32::from_rgb(32, 38, 49)
                } else {
                    Color32::from_rgb(247, 248, 251)
                },
            );
            parts.push(card);
        }
        let mut top = card.top() + 24. * u;
        for galley in lines {
            let rect =
                Rect::from_min_size(pos2(center.x - galley.size().x / 2., top), galley.size());
            top = rect.bottom() + 10. * u;
            p.galley(rect.min, galley, title_ink);
            parts.push(rect);
        }
        let icon_space = if self.icon == Icon::None { 0. } else { 29. * u };
        let button_width =
            before.size().x.max(after.size().x).max(26. * u) + 58. * u + icon_space + extra * u;
        let x = if self.centered {
            center.x
        } else {
            card.left() + 27. * u + button_width / 2.
        };
        let base = pos2(x, center.y + header_height / 2.);
        let hover = smooth((phase - 0.32) / 0.12);
        let press = (1. - smooth((phase - CLICK).abs() / 0.055)) * 5.;
        let button = Rect::from_center_size(
            base + vec2(0., (press - 4. * hover) * u),
            vec2(button_width, 66. * u),
        );
        let color = ink(if phase >= CLICK {
            self.pressed_color
        } else {
            self.color
        });
        let radius = (width * self.button_radius).min(button.height() / 2.);
        if self.outline {
            p.rect_stroke(
                button,
                radius,
                Stroke::new((2.5 * u).max(0.5), color),
                StrokeKind::Inside,
            );
        } else if self.metallic {
            metallic(&p, button, radius, color);
        } else {
            p.rect_filled(button, radius, color);
        }
        parts.push(button);
        let text_pos = button.center() - vec2(icon_space / 2., 0.) - button_label.size() / 2.;
        if self.metallic && !self.outline {
            let [r, g, b] = self.label_color;
            let shadow = if u16::from(r) + u16::from(g) + u16::from(b) > 384 {
                Color32::from_black_alpha(160)
            } else {
                Color32::from_white_alpha(110)
            };
            p.galley_with_override_text_color(
                text_pos + vec2(0., 1.2 * u),
                button_label.clone(),
                shadow,
            );
        }
        p.galley(text_pos, button_label.clone(), ink(self.label_color));
        let c = button.right_center() - vec2(31., 0.) * u;
        let stroke = Stroke::new(2.2 * u, ink(self.label_color));
        match self.icon {
            Icon::None => {}
            Icon::Arrow => {
                p.line_segment([c - vec2(8., 0.) * u, c + vec2(7., 0.) * u], stroke);
                p.add(Shape::line(
                    [
                        c + vec2(1., -6.) * u,
                        c + vec2(7., 0.) * u,
                        c + vec2(1., 6.) * u,
                    ]
                    .to_vec(),
                    stroke,
                ));
            }
            Icon::Search => {
                p.circle_stroke(c - vec2(2., 2.) * u, 6. * u, stroke);
                p.line_segment([c + vec2(2., 2.) * u, c + vec2(8., 8.) * u], stroke);
            }
        }
        let ripple = (phase - CLICK) / 0.24;
        if (0.0..1.0).contains(&ripple) {
            p.circle_stroke(
                button.center() + vec2(9., 6.) * u,
                (7. + ripple * 53.) * u,
                Stroke::new(
                    2. * u,
                    Color32::from_white_alpha((210. * (1. - ripple)) as u8),
                ),
            );
        }
        let arrival = smooth((phase - 0.09) / 0.35);
        let tip = pos2(frame.right() + 20. * u, frame.bottom() + 20. * u)
            .lerp(button.center() + vec2(9., 6.) * u, arrival);
        if phase > 0.09 {
            pointer(&p, tip, u);
            parts.push(Rect::from_min_size(tip, vec2(22., 32.) * u));
        }
        parts
            .into_iter()
            .map(|r| r.intersect(frame))
            .filter(Rect::is_positive)
            .collect()
    }
}

fn metallic(p: &Painter, rect: Rect, radius: f32, color: Color32) {
    let mut mesh = Mesh::default();
    for row in 0..=32u32 {
        let t = row as f32 / 32.;
        let y = rect.top() + rect.height() * t;
        let edge = (radius - (y - rect.top()).min(rect.bottom() - y)).max(0.);
        let inset = radius - (radius * radius - edge * edge).max(0.).sqrt();
        let shade = if t < 0.47 {
            Color32::WHITE
        } else {
            Color32::BLACK
        };
        let mix = if t < 0.47 {
            0.58 * (1. - t / 0.52)
        } else {
            0.38 * (1. - (t - 0.58).abs() * 1.6)
        };
        let col = egui::lerp(egui::Rgba::from(color)..=egui::Rgba::from(shade), mix).into();
        mesh.colored_vertex(pos2(rect.left() + inset, y), col);
        mesh.colored_vertex(pos2(rect.right() - inset, y), col);
        if row > 0 {
            let i = row * 2;
            mesh.add_triangle(i - 2, i - 1, i);
            mesh.add_triangle(i - 1, i + 1, i);
        }
    }
    p.add(Shape::mesh(mesh));
    p.rect_stroke(
        rect,
        radius,
        Stroke::new(0.8, Color32::from_white_alpha(87)),
        StrokeKind::Inside,
    );
}
