use super::Variant;
use crate::keyframes::TransformTracks;
use egui::{Align2, Color32, FontId, Painter, Rect, Ui, pos2, vec2};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Emblem {
    #[default]
    Messages,
    Call,
    Mail,
    Zalo,
    Messenger,
    Facebook,
    Instagram,
    TikTok,
    YouTube,
    Bank,
    Notification,
    Likes,
    Map,
    Appointment,
}
impl Emblem {
    pub const ALL: [Self; 14] = [
        Self::Messages,
        Self::Call,
        Self::Mail,
        Self::Zalo,
        Self::Messenger,
        Self::Facebook,
        Self::Instagram,
        Self::TikTok,
        Self::YouTube,
        Self::Bank,
        Self::Notification,
        Self::Likes,
        Self::Map,
        Self::Appointment,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Messages => "Messages",
            Self::Call => "Call",
            Self::Mail => "Mail",
            Self::Zalo => "Zalo",
            Self::Messenger => "Messenger",
            Self::Facebook => "Facebook",
            Self::Instagram => "Instagram",
            Self::TikTok => "TikTok",
            Self::YouTube => "YouTube",
            Self::Bank => "Bank",
            Self::Notification => "Notification",
            Self::Likes => "Likes",
            Self::Map => "Map",
            Self::Appointment => "Appointment",
        }
    }
    fn color(self) -> [u8; 3] {
        match self {
            Self::Messages => [57, 200, 164],
            Self::Call => [52, 199, 89],
            Self::Mail => [47, 119, 240],
            Self::Zalo => [0, 104, 255],
            Self::Messenger => [160, 51, 255],
            Self::Facebook => [24, 119, 242],
            Self::Instagram => [225, 48, 108],
            Self::TikTok => [20, 24, 36],
            Self::YouTube => [255, 0, 51],
            Self::Bank => [14, 165, 233],
            Self::Notification => [245, 158, 11],
            Self::Likes => [244, 63, 94],
            Self::Map => [34, 197, 94],
            Self::Appointment => [239, 68, 68],
        }
    }
    fn glyph(self) -> &'static str {
        match self {
            Self::Messages => "\u{e168}",
            Self::Call => "\u{e3b8}",
            Self::Mail => "\u{e218}",
            Self::Zalo => "Z",
            Self::Messenger => "\u{e6d8}",
            Self::Facebook => "\u{e226}",
            Self::Instagram => "\u{e2d0}",
            Self::TikTok => "\u{eaf2}",
            Self::YouTube => "\u{e4fc}",
            Self::Bank => "\u{e0b4}",
            Self::Notification => "\u{e0ce}",
            Self::Likes => "\u{e2a8}",
            Self::Map => "\u{e316}",
            Self::Appointment => "\u{e10a}",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Notice {
    pub app: String,
    pub title: String,
    pub body: String,
    pub timestamp: String,
    pub font: String,
    pub max_lines: u8,
    pub emblem: Emblem,
    pub icon: [u8; 3],
    pub card: [u8; 3],
    pub ink: [u8; 3],
    pub frame: bool,
    pub light: bool,
    pub stack: bool,
    pub status: bool,
    pub shell: [u8; 3],
    pub screen: [u8; 3],
    pub clock: String,
    pub day: String,
    pub stagger: f32,
    pub speed: f32,
    pub fade: bool,
    pub width: f32,
    pub tracks: TransformTracks,
}
impl Default for Notice {
    fn default() -> Self {
        Self {
            app: "Field Notes".into(),
            title: "Harbour walk".into(),
            body: "Meet at the old ferry steps.".into(),
            timestamp: "now".into(),
            font: "Inter".into(),
            max_lines: 2,
            emblem: Emblem::Messages,
            icon: [52, 199, 89],
            card: [255; 3],
            ink: [11; 3],
            frame: true,
            light: true,
            stack: false,
            status: true,
            shell: [30, 41, 59],
            screen: [15, 23, 41],
            clock: "9:41".into(),
            day: "Monday, January 15".into(),
            stagger: 1.,
            speed: 1.,
            fade: true,
            width: 34.,
            tracks: Default::default(),
        }
    }
}
impl Notice {
    pub fn phone() -> Self {
        Self {
            icon: [57, 200, 164],
            ..Default::default()
        }
    }
    pub fn for_variant(v: Variant) -> Self {
        if v == Variant::PhoneNotification {
            Self::phone()
        } else {
            Self::default()
        }
    }
    pub fn clean(&mut self) {
        super::clean_placement(&mut self.tracks, &mut self.width, 34.);
        self.max_lines = self.max_lines.clamp(1, 4);
        for (v, max) in [(&mut self.stagger, 2.5), (&mut self.speed, 3.)] {
            *v = if v.is_finite() { v.clamp(0.3, max) } else { 1. };
        }
    }
    pub fn controls(&mut self, ui: &mut Ui, fonts: &[String], v: Variant) {
        let phone = v == Variant::PhoneNotification;
        for (label, value, multi) in [
            ("App name", &mut self.app, false),
            ("Sender / title", &mut self.title, false),
            ("Content", &mut self.body, true),
            ("Timestamp", &mut self.timestamp, false),
        ] {
            super::editor::text(ui, label, value, multi);
        }
        crate::theme::labeled(ui, "Maximum body lines", |ui| {
            ui.add(egui::Slider::new(&mut self.max_lines, 1..=4))
        });
        crate::inspector::font_row(ui, "Font", &mut self.font, fonts);
        ui.label("Emblem");
        let options = Emblem::ALL.map(|emblem| (emblem, emblem.name()));
        if crate::theme::pick(ui, "Emblem", &mut self.emblem, &options) {
            self.icon = self.emblem.color();
        }
        let color = |ui: &mut Ui, label: &str, c: &mut [u8; 3]| {
            ui.horizontal(|ui| {
                crate::theme::colour_button_srgb(ui, c);
                ui.label(label);
            });
        };
        color(ui, "Icon color", &mut self.icon);
        if phone {
            ui.checkbox(&mut self.frame, "Show the phone frame");
            ui.checkbox(&mut self.light, "Light background card");
            ui.checkbox(&mut self.stack, "Stack several cards");
            ui.add_enabled_ui(self.frame, |ui| {
                color(ui, "Phone body color", &mut self.shell);
                color(ui, "Screen color", &mut self.screen);
                super::editor::text(ui, "Clock", &mut self.clock, false);
                super::editor::text(ui, "Day", &mut self.day, false);
                ui.checkbox(&mut self.status, "Show status bar");
            });
        } else {
            color(ui, "Card color", &mut self.card);
            color(ui, "Text color", &mut self.ink);
            crate::theme::labeled(ui, "Stagger between parts", |ui| {
                ui.add(egui::Slider::new(&mut self.stagger, 0.3..=2.5).step_by(0.1))
            });
        }
        crate::theme::labeled(ui, "Speed", |ui| {
            ui.add(egui::Slider::new(&mut self.speed, 0.3..=3.).step_by(0.1))
        });
        ui.checkbox(&mut self.fade, "Fade out at the end");
    }
}

fn rgb([r, g, b]: [u8; 3]) -> Color32 {
    Color32::from_rgb(r, g, b)
}
fn ease(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}
struct Text<'a> {
    p: &'a Painter,
    font: &'a str,
    scale: f32,
}
impl Text<'_> {
    fn galley(
        &self,
        s: &str,
        size: f32,
        weight: u16,
        width: f32,
        rows: usize,
        color: Color32,
    ) -> Arc<egui::Galley> {
        let font = super::render::card_font(self.p, self.font, weight);
        let mut job = egui::text::LayoutJob::simple(
            s.to_owned(),
            FontId::new((size * self.scale).max(1.), font),
            color,
            width.max(1.),
        );
        job.wrap.max_rows = rows;
        self.p.layout_job(job)
    }
    fn line(&self, s: &str, r: Rect, size: f32, weight: u16, color: Color32, align: Align2) {
        if s.is_empty() || !r.is_positive() {
            return;
        }
        let g = self.galley(&s.replace('\n', " "), size, weight, r.width(), 1, color);
        let at = align.align_size_within_rect(g.size(), r).min;
        self.p.with_clip_rect(r).galley(at, g, color);
    }
}
impl Notice {
    pub fn paint(
        &self,
        p: &Painter,
        frame: Rect,
        pos: [f32; 2],
        elapsed: f32,
        duration: f32,
        variant: Variant,
    ) -> Rect {
        let phone = variant == Variant::PhoneNotification;
        let device = phone && self.frame;
        let phase = (elapsed / duration).clamp(0., 1.);
        let enter = elapsed * self.speed;
        let alpha = ease(enter / 0.24)
            * if self.fade {
                ease((1. - phase) / 0.10)
            } else {
                1.
            };
        if alpha <= 0.001 {
            return Rect::NOTHING;
        }
        let mut painter = p.with_clip_rect(frame);
        painter.multiply_opacity(alpha);
        let x = self.tracks.x.sample(phase, pos[0]);
        let y = self.tracks.y.sample(phase, pos[1]);
        // At the default width the entire handset fits even on a landscape canvas.
        let base_width = if device {
            frame.width().min(frame.height() / 2.12 / 0.34 * 0.94)
        } else {
            frame.width()
        };
        let width = base_width * self.tracks.size.sample(phase, self.width).clamp(12., 100.) / 100.;
        let center = frame.lerp_inside([x, y]) + vec2(0., width * 0.10 * (1. - ease(enter / 0.34)));
        let card_width = if device { width * 0.845 } else { width };
        let u = card_width / 360.;
        // a stretched compact card is wider at the same text size; the handset keeps its shape
        let card_width = if device {
            card_width
        } else {
            card_width * self.tracks.stretch.unwrap_or(1.).max(1.)
        };
        let light = !phone || self.light;
        let bg = if !phone {
            rgb(self.card)
        } else if light {
            Color32::from_gray(250)
        } else {
            Color32::from_rgb(43, 47, 58)
        };
        let ink = if !phone {
            rgb(self.ink)
        } else if light {
            Color32::from_gray(15)
        } else {
            Color32::WHITE
        };
        let muted = ink.gamma_multiply(0.65);
        let text = Text {
            p: &painter,
            font: &self.font,
            scale: u,
        };
        let margin = 14. * u;
        let body = text.galley(
            &self.body,
            14.,
            400,
            card_width - 2. * margin,
            self.max_lines as usize,
            ink,
        );
        let header = if phone { 42. } else { 26. };
        let body_y = (header + 28.) * u;
        let height = body_y
            + if self.body.is_empty() {
                0.
            } else {
                body.size().y
            }
            + margin;
        let area = Rect::from_center_size(center, vec2(width, width * 2.12));
        let card_center = if device {
            pos2(center.x, area.top() + area.height() * 0.35 + height / 2.)
        } else {
            center
        };
        let card = Rect::from_center_size(card_center, vec2(card_width, height));
        if device {
            self.device(&painter, area);
        }
        let delay = if phone { 0.075 } else { 0.10 * self.stagger };
        let mut face = painter.clone();
        face.multiply_opacity(ease(enter / 0.26));
        let mut bounds = if device { area } else { card };
        if phone && self.stack {
            for n in (1..=2).rev() {
                let n = n as f32;
                let open = ease((enter - 0.12 * n) / 0.32);
                let r = card
                    .shrink2(vec2(6. * u * n, 0.))
                    .translate(vec2(0., 8. * u * n * open));
                face.rect_filled(r, 14. * u, bg.gamma_multiply(0.60 + 0.10 * (2. - n)));
                bounds = bounds.union(r);
            }
        }
        face.rect_filled(
            card.translate(vec2(0., 2. * u)),
            14. * u,
            Color32::from_black_alpha(30),
        );
        face.rect_filled(card, 14. * u, bg);
        let mut header_p = face.clone();
        header_p.multiply_opacity(ease((enter - delay) / 0.2));
        let icon_size = if phone { 35. * u } else { 19. * u };
        let icon_rect =
            Rect::from_min_size(card.min + vec2(margin, margin), vec2(icon_size, icon_size));
        header_p.rect_filled(icon_rect, icon_size * 0.24, rgb(self.icon));
        header_p.text(
            icon_rect.center(),
            Align2::CENTER_CENTER,
            self.emblem.glyph(),
            FontId::proportional((icon_size * 0.72).max(1.)),
            Color32::WHITE,
        );
        let header_text = Text {
            p: &header_p,
            ..text
        };
        let row = Rect::from_min_max(
            pos2(icon_rect.right() + 6. * u, icon_rect.top()),
            pos2(card.right() - margin, icon_rect.bottom()),
        );
        let time_width = header_text
            .galley(&self.timestamp, 10., 400, row.width() * 0.37, 1, muted)
            .size()
            .x;
        let split = row.right() - time_width;
        header_text.line(
            &self.app.to_uppercase(),
            Rect::from_min_max(row.min, pos2(split - 5. * u, row.bottom())),
            10.,
            if phone { 700 } else { 400 },
            muted,
            Align2::LEFT_CENTER,
        );
        header_text.line(
            &self.timestamp,
            Rect::from_min_max(pos2(split - 0.5, row.top()), row.max),
            10.,
            400,
            muted,
            Align2::RIGHT_CENTER,
        );
        let mut title_p = face.clone();
        title_p.multiply_opacity(ease((enter - delay * 2.) / 0.22));
        let title = Rect::from_min_max(
            card.min + vec2(margin, (header + 8.) * u),
            pos2(card.right() - margin, card.top() + body_y),
        );
        Text {
            p: &title_p,
            ..text
        }
        .line(&self.title, title, 16., 700, ink, Align2::LEFT_CENTER);
        let mut body_p = face.with_clip_rect(card);
        body_p.multiply_opacity(ease((enter - delay * 3.) / 0.22));
        body_p.galley(card.min + vec2(margin, body_y), body, ink);
        bounds.intersect(frame)
    }
    fn device(&self, p: &Painter, r: Rect) {
        let u = r.width() / 360.;
        let at = |x, y| r.min + vec2(x * u, y * u);
        super::render::phone_shell(p, r, rgb(self.shell), rgb(self.screen));
        p.rect_filled(
            Rect::from_center_size(at(180., 31.), vec2(105., 29.) * u),
            16. * u,
            Color32::from_gray(6),
        );
        let text = Text {
            p,
            font: &self.font,
            scale: u,
        };
        if self.status {
            text.line(
                &self.clock,
                Rect::from_min_max(at(30., 17.), at(113., 46.)),
                15.,
                700,
                Color32::WHITE,
                Align2::LEFT_CENTER,
            );
            p.text(
                at(324., 31.),
                Align2::RIGHT_CENTER,
                "\u{e142}\u{e4ea}\u{e0c2}",
                FontId::proportional((17. * u).max(1.)),
                Color32::WHITE,
            );
        }
        text.line(
            &self.clock,
            Rect::from_min_max(at(14., 111.), at(346., 180.)),
            56.,
            400,
            Color32::WHITE,
            Align2::CENTER_CENTER,
        );
        text.line(
            &self.day,
            Rect::from_min_max(at(14., 177.), at(346., 207.)),
            14.,
            400,
            Color32::from_gray(200),
            Align2::CENTER_CENTER,
        );
        p.rect_filled(
            Rect::from_center_size(at(180., 747.), vec2(115., 5.) * u),
            3. * u,
            Color32::from_gray(208),
        );
    }
}
