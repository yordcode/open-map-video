use super::render::smooth;
use crate::{callout::Photo, keyframes::TransformTracks};
use egui::{Align2, Color32, FontId, Painter, Rect, Shape, Stroke, Ui, Vec2, vec2};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use unicode_segmentation::UnicodeSegmentation;

pub const STYLES: [(bool, &str); 2] = [(true, "With the name below"), (false, "Avatar only")];
pub const CLICK: f32 = 0.485;
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Follow {
    pub show_name: bool,
    pub channel: String,
    pub subline: String,
    pub font: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avatar: Option<Arc<str>>,
    pub letter: bool,
    pub sound: bool,
    pub volume: f32,
    pub fade: bool,
    pub width: f32,
    pub tracks: TransformTracks,
    pub ring: [u8; 3],
    pub badge: [u8; 3],
    pub plus: [u8; 3],
    pub pressed: [u8; 3],
    pub tick: [u8; 3],
    pub name_color: [u8; 3],
    pub sub_color: [u8; 4],
}
impl Default for Follow {
    fn default() -> Self {
        Self {
            show_name: true,
            channel: "@atlasstudio".into(),
            subline: String::new(),
            font: "Inter".into(),
            avatar: None,
            letter: false,
            sound: true,
            volume: 0.8,
            fade: true,
            width: 26.,
            tracks: Default::default(),
            ring: [255; 3],
            badge: [254, 44, 85],
            plus: [255; 3],
            pressed: [255; 3],
            tick: [254, 44, 85],
            name_color: [255; 3],
            sub_color: [255, 255, 255, 184],
        }
    }
}
fn rgb([r, g, b]: [u8; 3]) -> Color32 {
    Color32::from_rgb(r, g, b)
}
fn blend(a: [u8; 3], b: [u8; 3], t: f32) -> Color32 {
    rgb(std::array::from_fn(|i| {
        egui::lerp(a[i] as f32..=b[i] as f32, t).round() as u8
    }))
}
impl Follow {
    pub fn clean(&mut self) {
        super::clean_placement(&mut self.tracks, &mut self.width, 26.);
        super::comments::clean_avatar(&mut self.avatar);
        self.volume = if self.volume.is_finite() {
            self.volume.clamp(0., 1.)
        } else {
            0.8
        };
    }
    pub fn controls(&mut self, ui: &mut Ui, fonts: &[String], err_id: egui::Id) {
        crate::theme::pick(ui, "Layout", &mut self.show_name, &STYLES);
        super::editor::avatar_controls(ui, &mut self.avatar, &mut self.letter, err_id);
        ui.checkbox(&mut self.show_name, "Show the name below");
        super::editor::text(ui, "Channel name", &mut self.channel, false);
        super::editor::text(ui, "Second line (optional)", &mut self.subline, false);
        crate::inspector::font_row(ui, "Font", &mut self.font, fonts);
        super::editor::click_sound_controls(ui, &mut self.sound, &mut self.volume, 5.);
        ui.collapsing("Follow colors", |ui| {
            for (label, color) in [
                ("Ring around the photo", &mut self.ring),
                ("Plus button", &mut self.badge),
                ("Plus sign", &mut self.plus),
                ("Button after the click", &mut self.pressed),
                ("Tick", &mut self.tick),
                ("Name color", &mut self.name_color),
            ] {
                ui.horizontal(|ui| {
                    crate::theme::colour_button_srgb(ui, color);
                    ui.label(label);
                });
                if label == "Plus button" {
                    super::editor::swatches(ui, color);
                }
            }
            ui.horizontal(|ui| {
                crate::theme::colour_button_srgba_unmultiplied(ui, &mut self.sub_color);
                ui.label("Second line color");
            });
        });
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
        let alpha = enter
            * if self.fade {
                1. - smooth((phase - 0.875) / 0.12)
            } else {
                1.
            };
        if alpha <= 0.001 {
            return Vec::new();
        }
        let mut p = p.with_clip_rect(frame);
        p.multiply_opacity(alpha);
        let diameter =
            frame.width() * self.tracks.size.sample(phase, self.width).clamp(12., 100.) / 100.;
        let u = diameter / 200. * (0.87 + 0.13 * enter);
        let anchor = frame.lerp_inside([
            self.tracks.x.sample(phase, pos[0]),
            self.tracks.y.sample(phase, pos[1]),
        ]);
        let bottom = if self.show_name && !self.subline.is_empty() {
            if self.channel.is_empty() { 185. } else { 213. }
        } else if self.show_name && !self.channel.is_empty() {
            190.
        } else {
            129.
        };
        let center = anchor - vec2(0., (bottom - 100.) * 0.5 * u);
        let at = |x, y| center + vec2(x * u, y * u);
        let mut parts = Vec::with_capacity(30);
        p.circle_filled(center, 100. * u, rgb(self.ring));
        super::render::circle_hits(&mut parts, center, 100. * u);
        let avatar = Rect::from_center_size(center, Vec2::splat(189. * u));
        if let Some((id, size)) = photo {
            super::render::avatar_image(&p, avatar, id, size);
        } else {
            p.circle_filled(center, 94.5 * u, Color32::from_rgb(78, 106, 223));
            let white = Color32::from_rgb(244, 246, 255);
            if self.letter {
                let initial = self
                    .channel
                    .trim()
                    .trim_start_matches('@')
                    .graphemes(true)
                    .next()
                    .unwrap_or("")
                    .to_uppercase();
                p.text(
                    center,
                    Align2::CENTER_CENTER,
                    initial,
                    FontId::new(
                        (76. * u).max(1.),
                        super::render::card_font(&p, &self.font, 700),
                    ),
                    white,
                );
            } else {
                p.circle_filled(at(0., -24.), 29. * u, white);
                let shoulders = (0..=24)
                    .map(|i| {
                        let a = i as f32 * std::f32::consts::PI / 24.;
                        at(-58. * a.cos(), 64. - 38. * a.sin())
                    })
                    .collect();
                p.add(Shape::convex_polygon(shoulders, white, Stroke::NONE));
            }
        }
        let badge = at(0., 97.);
        let pressed = 1. - smooth((phase - CLICK).abs() / 0.047);
        let r = 32. * u * (1. - 0.09 * pressed);
        let change = smooth((phase - CLICK) / 0.085);
        p.circle_filled(badge, r, blend(self.badge, self.pressed, change));
        super::render::circle_hits(&mut parts, badge, r);
        let ink = blend(self.plus, self.tick, change);
        let arm = 16. * u;
        // The two rounded bars of the plus turn into the short and long strokes of the check.
        let stroke = Stroke::new(7. * u, ink);
        for (a, b, c, d) in [
            (
                vec2(-1., 0.),
                vec2(1., 0.),
                vec2(-0.9, -0.02),
                vec2(-0.23, 0.64),
            ),
            (
                vec2(0., -1.),
                vec2(0., 1.),
                vec2(0.94, -0.66),
                vec2(-0.23, 0.64),
            ),
        ] {
            let from = badge + (a + (c - a) * change) * arm;
            let to = badge + (b + (d - b) * change) * arm;
            p.line_segment([from, to], stroke);
            p.circle_filled(from, stroke.width / 2., ink);
            p.circle_filled(to, stroke.width / 2., ink);
        }
        let name_alpha = if self.show_name {
            smooth((phase - 0.50) / 0.15)
        } else {
            0.
        };
        if name_alpha > 0.001 {
            let mut text = p.clone();
            text.multiply_opacity(name_alpha);
            let [r, g, b, a] = self.sub_color;
            for (s, weight, sz, y, color) in [
                (&self.channel, 700, 24., 175., rgb(self.name_color)),
                (
                    &self.subline,
                    400,
                    16.,
                    if self.channel.is_empty() { 175. } else { 202. },
                    Color32::from_rgba_unmultiplied(r, g, b, a),
                ),
            ] {
                if s.is_empty() || color.a() == 0 {
                    continue;
                }
                let mut j = egui::text::LayoutJob::simple(
                    s.replace('\n', " "),
                    FontId::new(
                        (sz * u).max(1.),
                        super::render::card_font(&p, &self.font, weight),
                    ),
                    color,
                    (diameter * 2.6).min(frame.width()),
                );
                j.wrap.max_rows = 1;
                let g = text.layout_job(j);
                let rect = Rect::from_center_size(at(0., y + 6. * (1. - name_alpha)), g.size());
                text.galley_with_override_text_color(
                    rect.min + vec2(0., 1.4 * u),
                    g.clone(),
                    Color32::from_black_alpha(120),
                );
                text.galley(rect.min, g, color);
                parts.push(rect);
            }
        }
        if phase >= 0.25 {
            let tip = at(145., 213.).lerp(badge + vec2(6., 5.) * u, smooth((phase - 0.25) / 0.23));
            let size = 1.22 * u;
            super::render::pointer(&p, tip, size);
            parts.push(Rect::from_min_max(tip, tip + vec2(22., 32.) * size));
        }
        parts
            .into_iter()
            .map(|r| r.intersect(frame))
            .filter(Rect::is_positive)
            .collect()
    }
}
