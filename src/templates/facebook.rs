use super::render::smooth;
use crate::{callout::Photo, keyframes::TransformTracks};
use egui::{Align2, Color32, FontId, Painter, Rect, Shape, Stroke, Ui, Vec2, vec2};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use unicode_segmentation::UnicodeSegmentation;

pub const CLICK: f32 = 0.48;
pub const STYLES: [(bool, &str); 2] = [(false, "Full page header"), (true, "Compact page header")];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Page {
    pub compact: bool,
    pub name: String,
    pub followers: String,
    pub tagline: String,
    pub link: String,
    pub category: String,
    pub before: String,
    pub after: String,
    pub font: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avatar: Option<Arc<str>>,
    pub letter: bool,
    pub message: bool,
    pub search: bool,
    pub backdrop: bool,
    pub fade: bool,
    pub sound: bool,
    pub volume: f32,
    pub width: f32,
    pub tracks: TransformTracks,
    pub background: [u8; 3],
    pub ring: [u8; 3],
    pub name_color: [u8; 3],
    pub secondary: [u8; 3],
    pub link_color: [u8; 3],
    pub message_color: [u8; 3],
    pub follow_color: [u8; 3],
    pub button_text: [u8; 3],
}
impl Default for Page {
    fn default() -> Self {
        Self {
            compact: false,
            name: "Harbour Atlas".into(),
            followers: "1.8K followers".into(),
            tagline: "Stories from the waterfront".into(),
            link: "harbour.example".into(),
            category: "Travel".into(),
            before: "Follow".into(),
            after: "Following".into(),
            font: "Inter".into(),
            avatar: None,
            letter: false,
            message: true,
            search: true,
            backdrop: true,
            fade: true,
            sound: true,
            volume: 0.8,
            width: 82.,
            tracks: Default::default(),
            background: [40, 41, 42],
            ring: [24, 119, 242],
            name_color: [228, 230, 235],
            secondary: [176, 179, 184],
            link_color: [74, 155, 255],
            message_color: [8, 102, 255],
            follow_color: [58, 59, 60],
            button_text: [228, 230, 235],
        }
    }
}
fn rgb([r, g, b]: [u8; 3]) -> Color32 {
    Color32::from_rgb(r, g, b)
}
impl Page {
    pub fn clean(&mut self) {
        super::clean_placement(&mut self.tracks, &mut self.width, 82.);
        super::comments::clean_avatar(&mut self.avatar);
        self.volume = if self.volume.is_finite() {
            self.volume.clamp(0., 1.)
        } else {
            0.8
        };
    }
    pub fn controls(&mut self, ui: &mut Ui, fonts: &[String], id: egui::Id) {
        crate::theme::pick(ui, "Header", &mut self.compact, &STYLES);
        super::editor::avatar_controls(ui, &mut self.avatar, &mut self.letter, id);
        for (label, field) in [
            ("Page name", &mut self.name),
            ("Follower line", &mut self.followers),
            ("Tagline", &mut self.tagline),
            ("Link", &mut self.link),
            ("Category", &mut self.category),
            ("Button before click", &mut self.before),
            ("Button after click", &mut self.after),
        ] {
            super::editor::text(ui, label, field, false);
        }
        crate::inspector::font_row(ui, "Font", &mut self.font, fonts);
        ui.checkbox(&mut self.message, "Show Message button");
        ui.checkbox(&mut self.search, "Show Search button");
        ui.checkbox(&mut self.backdrop, "Show card background");
        ui.collapsing("Page colors", |ui| {
            for (label, color) in [
                ("Card background", &mut self.background),
                ("Avatar ring", &mut self.ring),
                ("Page name", &mut self.name_color),
                ("Follower line", &mut self.secondary),
                ("Link", &mut self.link_color),
                ("Message button", &mut self.message_color),
                ("Follow button", &mut self.follow_color),
                ("Button text", &mut self.button_text),
            ] {
                ui.horizontal(|ui| {
                    crate::theme::colour_button_srgb(ui, color);
                    ui.label(label);
                });
                if label == "Message button" {
                    super::editor::swatches(ui, color);
                }
            }
        });
        super::editor::click_sound_controls(ui, &mut self.sound, &mut self.volume, 5.);
        ui.checkbox(&mut self.fade, "Fade out at the end");
    }
    pub fn paint(
        &self,
        p: &Painter,
        frame: Rect,
        pos: [f32; 2],
        phase: f32,
        photo: Photo,
    ) -> Vec<Rect> {
        let enter = smooth(phase / 0.10);
        let fade = if self.fade {
            1. - smooth((phase - 0.875) / 0.125)
        } else {
            1.
        };
        if enter * fade < 0.001 {
            return vec![];
        }
        let mut p = p.with_clip_rect(frame);
        p.multiply_opacity(enter * fade);
        let width =
            frame.width() * self.tracks.size.sample(phase, self.width).clamp(12., 100.) / 100.;
        let u = width / 600.;
        let center = frame.lerp_inside([
            self.tracks.x.sample(phase, pos[0]),
            self.tracks.y.sample(phase, pos[1]),
        ]);
        // a stretched card keeps the avatar left and buttons right; the text gets the room
        let extra = 600. * (self.tracks.stretch.unwrap_or(1.).max(1.) - 1.);
        let card = Rect::from_center_size(center, vec2(width + extra * u, 120. * u));
        let at = |x, y| card.min + vec2(x * u, y * u);
        let mut parts = Vec::new();
        if self.backdrop {
            p.rect_filled(card, 8. * u, rgb(self.background));
            parts.push(card);
        }
        let avatar = Rect::from_center_size(at(64., 60.), Vec2::splat(88. * u));
        p.circle_filled(avatar.center(), 46. * u, rgb(self.ring));
        if let Some((id, size)) = photo {
            super::render::avatar_image(&p, avatar, id, size);
        } else {
            p.circle_filled(avatar.center(), 44. * u, Color32::from_gray(81));
            let ink = Color32::from_gray(227);
            if self.letter {
                let initial = self
                    .name
                    .trim()
                    .graphemes(true)
                    .next()
                    .unwrap_or("")
                    .to_uppercase();
                p.text(
                    avatar.center(),
                    Align2::CENTER_CENTER,
                    initial,
                    FontId::new(
                        (36. * u).max(1.),
                        super::render::card_font(&p, &self.font, 700),
                    ),
                    ink,
                );
            } else {
                p.circle_filled(at(64., 49.), 12. * u, ink);
                let shoulders = (0..=20)
                    .map(|n| {
                        let a = n as f32 * std::f32::consts::PI / 20.;
                        at(64. - 24. * a.cos(), 84. - 22. * a.sin())
                    })
                    .collect();
                p.add(Shape::convex_polygon(shoulders, ink, Stroke::NONE));
            }
        }
        if !self.backdrop {
            super::render::circle_hits(&mut parts, avatar.center(), 46. * u);
        }
        let text = |s: &str, sz: f32, weight, color: [u8; 3], max: f32| {
            let mut job = egui::text::LayoutJob::simple(
                s.replace(['\r', '\n'], " "),
                FontId::new(
                    (sz * u).max(1.),
                    super::render::card_font(&p, &self.font, weight),
                ),
                rgb(color),
                (max * u).max(1.),
            );
            job.wrap.max_rows = 1;
            p.layout_job(job)
        };
        let pressed = phase >= CLICK;
        let label = text(
            if pressed { &self.after } else { &self.before },
            13.,
            700,
            self.button_text,
            94.,
        );
        let button_w = 36. + label.size().x / u;
        let y = if self.compact { 60. } else { 37. };
        let button = |x, w| Rect::from_min_max(at(x, y - 15.), at(x + w, y + 15.));
        let mut right = 584. + extra;
        let ink = rgb(self.button_text);
        let stroke = Stroke::new(1.8 * u, ink);
        if !self.compact && self.search {
            let r = button(right - 32., 32.);
            p.rect_filled(r, 5. * u, rgb(self.follow_color));
            parts.push(r);
            let c = r.center() - vec2(1.5, 1.5) * u;
            p.circle_stroke(c, 4.3 * u, stroke);
            p.line_segment([c + vec2(3., 3.) * u, c + vec2(7., 7.) * u], stroke);
            right -= 38.;
        }
        let follow = button(right - button_w, button_w);
        p.rect_filled(follow, 5. * u, rgb(self.follow_color));
        parts.push(follow);
        let bell = follow.left_center() + vec2(15., 0.) * u;
        let pts = [
            (-5.5, 3.5),
            (-4., 1.),
            (-4., -2.),
            (-3., -4.5),
            (0., -6.),
            (3., -4.5),
            (4., -2.),
            (4., 1.),
            (5.5, 3.5),
        ]
        .map(|(x, y)| bell + vec2(x, y) * u);
        if pressed {
            p.add(Shape::convex_polygon(pts.to_vec(), ink, stroke));
        } else {
            p.add(Shape::closed_line(pts.to_vec(), stroke));
        }
        p.circle_filled(bell + vec2(0., 5.2) * u, 1.8 * u, ink);
        p.galley(
            follow.left_center() + vec2(25. * u, -label.size().y / 2.),
            label,
            ink,
        );
        right -= button_w + 6.;
        if !self.compact && self.message {
            let title = text("Message", 13., 700, self.button_text, 76.);
            let w = 33. + title.size().x / u;
            let r = button(right - w, w);
            p.rect_filled(r, 5. * u, rgb(self.message_color));
            parts.push(r);
            let c = r.left_center() + vec2(14., 0.) * u;
            p.circle_filled(c, 6. * u, ink);
            p.add(Shape::convex_polygon(
                vec![
                    c + vec2(-4., 3.) * u,
                    c + vec2(-5., 8.) * u,
                    c + vec2(1., 4.) * u,
                ],
                ink,
                Stroke::NONE,
            ));
            p.galley(
                r.left_center() + vec2(24. * u, -title.size().y / 2.),
                title,
                ink,
            );
            right -= w + 6.;
        }
        let mut line = |s: &str, y, sz, weight, color, max| {
            if !s.is_empty() {
                let g = text(s, sz, weight, color, max);
                let top = at(123., y) - vec2(0., g.size().y / 2.);
                parts.push(Rect::from_min_size(top, g.size()));
                p.galley(top, g, rgb(color));
            }
        };
        line(
            &self.name,
            if self.compact { 50. } else { 27. },
            22.,
            700,
            self.name_color,
            right - 126.,
        );
        line(
            &self.followers,
            if self.compact { 76. } else { 48. },
            14.,
            400,
            self.secondary,
            right - 126.,
        );
        if !self.compact {
            let mut y = 66.;
            for (s, color) in [
                (&self.tagline, self.secondary),
                (&self.link, self.link_color),
                (&self.category, self.secondary),
            ] {
                if !s.is_empty() {
                    line(s, y, 13., 400, color, 455. + extra);
                    y += 16.;
                }
            }
        }
        if phase >= 0.2 {
            let tip = at(585. + extra, 135.).lerp(
                follow.center() + vec2(3., 4.) * u,
                smooth((phase - 0.2) / (CLICK - 0.2)),
            );
            super::render::pointer(&p, tip, 0.78 * u);
            parts.push(Rect::from_min_max(tip, tip + vec2(18., 26.) * u));
        }
        parts
            .into_iter()
            .map(|r| r.intersect(frame))
            .filter(Rect::is_positive)
            .collect()
    }
}
