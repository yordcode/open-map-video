use crate::keyframes::TransformTracks;
use egui::{Align2, Color32, FontId, Painter, Rect, Stroke, Ui, pos2, vec2};
use serde::{Deserialize, Serialize};
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SearchBox {
    pub query: String,
    pub wordmark: String,
    pub primary: String,
    pub secondary: String,
    pub font: String,
    pub multicolor: bool,
    pub word_color: [u8; 3],
    pub field_color: [u8; 3],
    pub query_color: [u8; 3],
    pub button_color: [u8; 3],
    pub button_text: [u8; 3],
    pub fade: bool,
    pub width: f32,
    pub tracks: TransformTracks,
}
impl Default for SearchBox {
    fn default() -> Self {
        Self {
            query: "harbour walk".into(),
            wordmark: "Google".into(),
            primary: "Google Search".into(),
            secondary: "I'm Feeling Lucky".into(),
            font: "Inter".into(),
            multicolor: false,
            word_color: [255; 3],
            field_color: [255; 3],
            query_color: [32, 33, 36],
            button_color: [248, 249, 250],
            button_text: [60, 64, 67],
            fade: true,
            width: 70.,
            tracks: Default::default(),
        }
    }
}

const MARK_COLORS: [[u8; 3]; 6] = [
    [66, 133, 244],
    [234, 67, 53],
    [251, 188, 5],
    [66, 133, 244],
    [52, 168, 83],
    [234, 67, 53],
];
fn rgb([r, g, b]: [u8; 3]) -> Color32 {
    Color32::from_rgb(r, g, b)
}
fn smooth(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

/// An emoji sequence or a letter with combining marks appears in a single keystroke.
pub(super) fn typed(s: &str, progress: f32) -> &str {
    if progress <= 0. {
        return "";
    }
    if progress >= 1. {
        return s;
    }
    let count = (s.graphemes(true).count() as f32 * progress).floor() as usize;
    s.grapheme_indices(true)
        .nth(count)
        .map_or(s, |(end, _)| &s[..end])
}

impl SearchBox {
    pub fn controls(&mut self, ui: &mut Ui, fonts: &[String]) {
        for (label, value) in [
            ("Query", &mut self.query),
            ("Wordmark", &mut self.wordmark),
            ("Search button", &mut self.primary),
            ("Second button (optional)", &mut self.secondary),
        ] {
            super::editor::text(ui, label, value, false);
        }
        crate::inspector::font_row(ui, "Font", &mut self.font, fonts);
        ui.checkbox(&mut self.multicolor, "Multicolor wordmark");
        let color = |ui: &mut Ui, label: &str, value: &mut [u8; 3]| {
            ui.horizontal(|ui| {
                crate::theme::colour_button_srgb(ui, value);
                ui.label(label);
            });
        };
        if !self.multicolor {
            color(ui, "Wordmark color", &mut self.word_color);
            super::editor::swatches(ui, &mut self.word_color);
        }
        for (label, value) in [
            ("Search box color", &mut self.field_color),
            ("Text in the box", &mut self.query_color),
            ("Button color", &mut self.button_color),
            ("Button text color", &mut self.button_text),
        ] {
            color(ui, label, value);
        }
        ui.checkbox(&mut self.fade, "Fade out at the end");
    }
    pub fn paint(&self, p: &Painter, frame: Rect, pos: [f32; 2], phase: f32) -> Vec<Rect> {
        let enter = smooth(phase / 0.085);
        let exit = smooth((phase - 0.855) / 0.115);
        let alpha = enter * if self.fade { 1. - exit } else { 1. };
        if alpha <= 0.001 {
            return Vec::new();
        }
        let mut p = p.with_clip_rect(frame);
        p.multiply_opacity(alpha);
        let center = frame.lerp_inside([
            self.tracks.x.sample(phase, pos[0]),
            self.tracks.y.sample(phase, pos[1]),
        ]);
        let width =
            frame.width() * self.tracks.size.sample(phase, self.width).clamp(12., 100.) / 100.;
        let u = width / 600. * (0.94 + 0.06 * enter) * (1. - 0.38 * exit);
        // stretching pushes both ends of the field apart; the query area between them grows
        let extra = 600. * (self.tracks.stretch.unwrap_or(1.).max(1.) - 1.);
        let at = |x: f32, y| {
            let push = if x > 0. { extra / 2. } else if x < 0. { -extra / 2. } else { 0. };
            center + vec2((x + push) * u, y * u)
        };
        let family = super::render::card_font(&p, &self.font, 400);
        let font = |size: f32| FontId::new((size * u).max(1.), family.clone());
        let mut parts = Vec::with_capacity(5);
        if !self.wordmark.is_empty() {
            let mut job = egui::text::LayoutJob::default();
            job.wrap.max_rows = 1;
            job.wrap.max_width = 600. * u;
            let base = egui::TextFormat {
                font_id: font(50.),
                color: rgb(self.word_color),
                ..Default::default()
            };
            if self.multicolor {
                for (i, g) in self.wordmark.graphemes(true).enumerate() {
                    job.append(
                        g,
                        0.,
                        egui::TextFormat {
                            color: rgb(MARK_COLORS[i % 6]),
                            ..base.clone()
                        },
                    );
                }
            } else {
                job.append(&self.wordmark, 0., base);
            }
            let galley = p.layout_job(job);
            let rect = Rect::from_center_size(at(0., -123.), galley.size());
            p.galley(rect.min, galley, Color32::WHITE);
            parts.push(rect);
        }

        let field = Rect::from_center_size(center, vec2(600. + extra, 25.) * u);
        p.rect_filled(field, field.height() * 0.5, rgb(self.field_color));
        parts.push(field);
        let ink = rgb(self.query_color);
        let detail = ink.gamma_multiply(0.70);
        let stroke = Stroke::new((1.6 * u).max(0.5), detail);
        p.circle_stroke(at(-283., -1.), 4.3 * u, stroke);
        p.line_segment([at(-280., 2.), at(-275., 7.)], stroke);
        // The voice search microphone and lens sit at the fixed end of the field.
        p.rect_filled(
            Rect::from_center_size(at(263., -1.), vec2(4.8, 9.) * u),
            2.4 * u,
            detail,
        );
        p.add(egui::Shape::line(
            vec![
                at(259., 0.),
                at(259.5, 3.),
                at(261., 5.),
                at(265., 5.),
                at(267., 3.),
                at(267.5, 0.),
            ],
            stroke,
        ));
        p.line_segment([at(263., 5.), at(263., 8.)], stroke);
        let lens = Rect::from_center_size(at(282., 0.), vec2(11., 9.) * u);
        p.rect_stroke(lens, 2. * u, stroke, egui::StrokeKind::Inside);
        p.circle_stroke(lens.center(), 2. * u, stroke);

        let progress = ((phase - 0.105) / 0.40).clamp(0., 1.);
        let visible = typed(&self.query, progress);
        let editor = Rect::from_min_max(at(-270., -12.5), at(247., 12.5));
        let query_p = p.with_clip_rect(editor);
        let g = query_p.layout_no_wrap(visible.into(), font(13.), ink);
        let x = editor.left().min(editor.right() - g.size().x - 2. * u);
        let caret = x + g.size().x + u;
        query_p.galley(pos2(x, center.y - g.size().y / 2.), g, ink);
        if (0.09..0.56).contains(&phase) {
            query_p.line_segment(
                [
                    pos2(caret, center.y - 6. * u),
                    pos2(caret, center.y + 6. * u),
                ],
                Stroke::new((1.5 * u).max(0.5), ink),
            );
        }

        let second = !self.secondary.trim().is_empty();
        let max_label_width = if second { 253. } else { 545. };
        let caption = |s: &str| {
            let mut job = egui::text::LayoutJob::simple(
                s.into(),
                font(10.5),
                rgb(self.button_text),
                max_label_width * u,
            );
            job.wrap.max_rows = 1;
            p.layout_job(job)
        };
        let primary = caption(&self.primary);
        let secondary = second.then(|| caption(&self.secondary));
        let pad = 22. * u;
        let primary_width = (primary.size().x + pad).max(55. * u);
        let other_width = secondary
            .as_ref()
            .map_or(0., |g| g.size().x + pad + 10. * u);
        let start = center.x - (primary_width + other_width) / 2.;
        let first = Rect::from_min_size(
            pos2(start, center.y + 47. * u),
            vec2(primary_width, 21. * u),
        );
        let target = first.center();
        let click = 1. - smooth((phase - 0.827).abs() / 0.025);
        let bg = rgb(self.button_color);
        let pressed = first.shrink(1.1 * u * click);
        let button = |r: Rect, g: std::sync::Arc<egui::Galley>, shade: f32| {
            let bg = Color32::from_rgb(
                (bg.r() as f32 * shade) as u8,
                (bg.g() as f32 * shade) as u8,
                (bg.b() as f32 * shade) as u8,
            );
            p.rect_filled(r, 2.3 * u, bg);
            p.with_clip_rect(r).galley(
                Align2::CENTER_CENTER
                    .align_size_within_rect(g.size(), r)
                    .min,
                g,
                rgb(self.button_text),
            );
        };
        button(pressed, primary, 1. - 0.16 * click);
        parts.push(pressed);
        if let Some(g) = secondary {
            let r = Rect::from_min_size(
                pos2(first.right() + 10. * u, first.top()),
                vec2(g.size().x + pad, first.height()),
            );
            button(r, g, 1.);
            parts.push(r);
        }
        if phase >= 0.57 {
            let tip = at(345., 199.).lerp(target, smooth((phase - 0.57) / 0.24));
            if click > 0.01 {
                p.circle_stroke(
                    target,
                    (5. + 9. * click) * u,
                    Stroke::new(1.2 * u, ink.gamma_multiply(0.6 * click)),
                );
            }
            let size = 0.62 * u;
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
