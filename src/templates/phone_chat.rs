use super::render::{card_font, phone_shell, smooth};
use crate::keyframes::TransformTracks;
use egui::{
    Color32, FontId, Galley, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Ui, pos2, vec2,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

const MAX_MESSAGES: usize = 96;
const FIRST_MESSAGE: f32 = 0.24;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Message {
    pub mine: bool,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Chat {
    pub contact: String,
    pub subtitle: String,
    pub avatar: String,
    pub avatar_color: [u8; 3],
    pub font: String,
    pub messages: Vec<Message>,
    pub outgoing: [u8; 3],
    pub outgoing_text: [u8; 3],
    pub incoming: [u8; 3],
    pub incoming_text: [u8; 3],
    pub frame: bool,
    pub shell: [u8; 3],
    pub screen: [u8; 3],
    pub clock: String,
    pub status: bool,
    pub island: bool,
    pub tracks: TransformTracks,
    pub width: f32,
    pub gap: f32,
    pub speed: f32,
    pub fade: bool,
}

impl Default for Chat {
    fn default() -> Self {
        Self {
            contact: "Avery".into(),
            subtitle: "Harbour walk".into(),
            avatar: "A".into(),
            avatar_color: [0, 122, 255],
            font: "Inter".into(),
            messages: [
                (false, "Still on for the waterfront walk?"),
                (true, "Yes. I’ll meet you at the ferry pier."),
                (false, "Great, bring the route map."),
                (true, "Already packed."),
            ]
            .into_iter()
            .map(|(mine, text)| Message {
                mine,
                text: text.into(),
            })
            .collect(),
            outgoing: [0, 122, 255],
            outgoing_text: [255; 3],
            incoming: [225, 224, 229],
            incoming_text: [26; 3],
            frame: true,
            shell: [200, 200, 205],
            screen: [242, 242, 246],
            clock: "9:41".into(),
            status: true,
            island: false,
            tracks: Default::default(),
            width: 34.,
            gap: 0.75,
            speed: 1.,
            fade: true,
        }
    }
}

impl Chat {
    pub fn clean(&mut self) {
        super::clean_placement(&mut self.tracks, &mut self.width, 34.);
        for (value, lo, hi, default) in [
            (&mut self.gap, 0.1, 3., 0.75),
            (&mut self.speed, 0.25, 3., 1.),
        ] {
            *value = if value.is_finite() {
                value.clamp(lo, hi)
            } else {
                default
            };
        }
        self.messages.truncate(MAX_MESSAGES);
    }

    pub fn arrival(&self, index: usize) -> f32 {
        (FIRST_MESSAGE + index as f32 * self.gap) / self.speed
    }

    pub fn controls(&mut self, ui: &mut Ui, fonts: &[String]) {
        super::editor::text(ui, "Contact name", &mut self.contact, false);
        super::editor::text(ui, "Sub-line", &mut self.subtitle, false);
        super::editor::text(ui, "Avatar text", &mut self.avatar, false);
        ui.horizontal(|ui| {
            crate::theme::colour_button_srgb(ui, &mut self.avatar_color);
            ui.label("Avatar color");
        });
        crate::inspector::font_row(ui, "Font", &mut self.font, fonts);
        egui::CollapsingHeader::new("Messages")
            .default_open(true)
            .show(ui, |ui| {
                let mut delete = None;
                for (i, row) in self.messages.iter_mut().enumerate() {
                    ui.push_id(i, |ui| {
                        ui.horizontal(|ui| {
                            let side = if row.mine { "Me" } else { "Them" };
                            if ui
                                .button(side)
                                .on_hover_text("Swap the message side")
                                .clicked()
                            {
                                row.mine = !row.mine;
                            }
                            let edit = egui::TextEdit::singleline(&mut row.text)
                                .desired_width((ui.available_width() - 64.).max(60.))
                                .hint_text("Message");
                            ui.add(edit);
                            if ui
                                .button("Remove")
                                .on_hover_text("Remove this message")
                                .clicked()
                            {
                                delete = Some(i);
                            }
                        });
                    });
                }
                if let Some(i) = delete {
                    self.messages.remove(i);
                }
                if self.messages.len() < MAX_MESSAGES && ui.button("Add a message").clicked() {
                    let mine = self.messages.last().is_none_or(|row| !row.mine);
                    self.messages.push(Message {
                        mine,
                        text: String::new(),
                    });
                }
            });
        ui.collapsing("Bubble colors", |ui| {
            for (name, color) in [
                ("My bubble", &mut self.outgoing),
                ("My text", &mut self.outgoing_text),
                ("Their bubble", &mut self.incoming),
                ("Their text", &mut self.incoming_text),
            ] {
                ui.horizontal(|ui| {
                    crate::theme::colour_button_srgb(ui, color);
                    ui.label(name);
                });
            }
        });
        ui.collapsing("Phone", |ui| {
            ui.checkbox(&mut self.frame, "Show the phone frame");
            for (name, color) in [
                ("Phone body", &mut self.shell),
                ("Screen", &mut self.screen),
            ] {
                ui.horizontal(|ui| {
                    crate::theme::colour_button_srgb(ui, color);
                    ui.label(name);
                });
            }
            super::editor::text(ui, "Clock", &mut self.clock, false);
            ui.checkbox(&mut self.status, "Show status bar");
            ui.checkbox(&mut self.island, "Show Dynamic Island");
        });
        crate::theme::labeled(ui, "Gap between messages", |ui| {
            ui.add(
                egui::Slider::new(&mut self.gap, 0.1..=3.)
                    .step_by(0.05)
                    .suffix(" s"),
            )
        });
        crate::theme::labeled(ui, "Speed", |ui| {
            ui.add(
                egui::Slider::new(&mut self.speed, 0.25..=3.)
                    .step_by(0.05)
                    .suffix("×"),
            )
        });
        ui.checkbox(&mut self.fade, "Fade out at the end");
    }

    pub fn paint(&self, p: &Painter, frame: Rect, pos: [f32; 2], elapsed: f32, len: f32) -> Rect {
        let phase = (elapsed / len.max(0.001)).clamp(0., 1.);
        let enter = elapsed * self.speed;
        let fade = if self.fade {
            1. - smooth((phase - 0.89) / 0.11)
        } else {
            1.
        };
        let alpha = smooth(enter / 0.24) * fade;
        if alpha < 0.001 {
            return Rect::NOTHING;
        }
        let mut p = p.with_clip_rect(frame);
        p.multiply_opacity(alpha);
        let base = frame.width().min(frame.height() * 0.94 / 2.12 / 0.34);
        let w = base * self.tracks.size.sample(phase, self.width).clamp(12., 100.) / 100.;
        let center = frame.lerp_inside([
            self.tracks.x.sample(phase, pos[0]),
            self.tracks.y.sample(phase, pos[1]),
        ]) + vec2(0., w * 0.06 * (1. - smooth(enter / 0.3)));
        let u = w / 360.;
        let case = Rect::from_center_size(center, vec2(w, w * 2.12));
        let at = |x, y| case.min + vec2(x, y) * u;
        let screen = rgb(self.screen);
        let screen_ink = if screen.intensity() > 0.53 {
            Color32::from_rgb(25, 29, 36)
        } else {
            Color32::from_gray(240)
        };
        let screen_rect = if self.frame {
            phone_shell(&p, case, rgb(self.shell), screen);
            case.shrink(5. * u)
        } else {
            p.rect_filled(case, 21. * u, screen);
            case
        };
        let status_space = if self.status || self.island { 48. } else { 19. };
        let header_y = status_space + 30.;
        let text = |s: &str, px: f32, weight: u16, ink: Color32, max: f32, rows: usize| {
            let mut job = egui::text::LayoutJob::simple(
                s.chars().take(1000).collect(),
                FontId::new((px * u).max(1.), card_font(&p, &self.font, weight)),
                ink,
                (max * u).max(1.),
            );
            job.wrap.max_rows = rows;
            p.layout_job(job)
        };
        if self.status {
            p.galley(
                at(29., 18.),
                text(&self.clock, 15., 700, screen_ink, 102., 1),
                screen_ink,
            );
            status_icons(&p, at(271., 27.), u, screen_ink);
        }
        if self.island {
            p.rect_filled(
                Rect::from_center_size(at(180., 28.), vec2(98., 22.) * u),
                11. * u,
                Color32::from_gray(8),
            );
        }
        let badge = at(37., header_y);
        p.circle_filled(badge, 18. * u, rgb(self.avatar_color));
        let avatar = text(
            &self.avatar.replace(['\n', '\r'], " "),
            14.,
            700,
            Color32::WHITE,
            26.,
            1,
        );
        p.galley(badge - avatar.size() / 2., avatar, Color32::WHITE);
        let contact_y = if self.subtitle.trim().is_empty() {
            header_y - 12.
        } else {
            header_y - 19.
        };
        p.galley(
            at(67., contact_y),
            text(&self.contact, 18., 700, screen_ink, 265., 1),
            screen_ink,
        );
        let secondary = screen_ink.gamma_multiply(0.60);
        p.galley(
            at(67., header_y + 3.),
            text(&self.subtitle, 13., 400, secondary, 265., 1),
            secondary,
        );
        let divider = header_y + 29.;
        p.line_segment(
            [at(7., divider), at(353., divider)],
            Stroke::new(u, screen_ink.gamma_multiply(0.15)),
        );
        let viewport =
            Rect::from_min_max(at(14., divider + 11.), at(346., 735.)).intersect(screen_rect);
        let mut bubbles = vec![];
        let mut total = 0.;
        let mut index = 0;
        for row in &self.messages {
            if row.text.trim().is_empty() {
                continue;
            }
            let age = (elapsed - self.arrival(index)) * self.speed;
            if age < 0. {
                break;
            }
            index += 1;
            let reveal = smooth(age / 0.25);
            if reveal <= 0.001 {
                continue;
            }
            let (fill, ink) = if row.mine {
                (rgb(self.outgoing), rgb(self.outgoing_text))
            } else {
                (rgb(self.incoming), rgb(self.incoming_text))
            };
            let max_rows = (viewport.height() / (22. * u)).floor().clamp(1., 24.) as usize - 1;
            let galley = text(&row.text, 19., 400, ink, 235., max_rows.max(1));
            let height = (galley.size().y + 20. * u)
                .max(39. * u)
                .min(viewport.height());
            let width = (galley.size().x + 25. * u).max(42. * u);
            bubbles.push(Bubble {
                mine: row.mine,
                fill,
                ink,
                galley,
                width,
                height,
                top: total,
                reveal,
            });
            total += (height + 8. * u) * reveal;
        }
        let scroll = (total - 8. * u - viewport.height()).max(0.);
        let conversation = p.with_clip_rect(viewport);
        for bubble in bubbles {
            let x = if bubble.mine {
                viewport.right() - bubble.width
            } else {
                viewport.left()
            };
            let top = viewport.top() + bubble.top - scroll;
            let rect = Rect::from_min_size(pos2(x, top), vec2(bubble.width, bubble.height));
            let visible =
                Rect::from_min_size(rect.min, vec2(bubble.width, bubble.height * bubble.reveal))
                    .intersect(viewport);
            if !visible.is_positive() {
                continue;
            }
            let mut paint = conversation.with_clip_rect(visible);
            paint.multiply_opacity(bubble.reveal);
            paint.rect_filled(rect, 13. * u, bubble.fill);
            paint.galley(rect.min + vec2(12. * u, 10. * u), bubble.galley, bubble.ink);
        }
        p.rect_filled(
            Rect::from_center_size(at(180., 749.), vec2(113., 4.5) * u),
            3. * u,
            screen_ink.gamma_multiply(0.48),
        );
        case.intersect(frame)
    }
}

struct Bubble {
    mine: bool,
    fill: Color32,
    ink: Color32,
    galley: Arc<Galley>,
    width: f32,
    height: f32,
    top: f32,
    reveal: f32,
}

fn rgb([r, g, b]: [u8; 3]) -> Color32 {
    Color32::from_rgb(r, g, b)
}

fn status_icons(p: &Painter, start: Pos2, u: f32, ink: Color32) {
    let at = |x, y| start + vec2(x, y) * u;
    for i in 0..4 {
        let h = 3. + i as f32 * 2.;
        p.rect_filled(
            Rect::from_min_size(at(i as f32 * 4., 6. - h), vec2(2.8, h) * u),
            0.65 * u,
            ink,
        );
    }
    for r in [5., 8.] {
        let points = (0..=8)
            .map(|i| {
                let t = (i as f32 / 8. - 0.5) * 1.46;
                at(27. + t.sin() * r, 6. - t.cos() * r)
            })
            .collect();
        p.add(Shape::line(points, Stroke::new(1.1 * u, ink)));
    }
    p.circle_filled(at(27., 5.), 1.35 * u, ink);
    let battery = Rect::from_min_max(at(39., -5.), at(62., 6.));
    p.rect_stroke(battery, 2.4 * u, Stroke::new(u, ink), StrokeKind::Inside);
    p.rect_filled(Rect::from_min_max(at(41., -3.), at(58., 4.)), 1. * u, ink);
    p.rect_filled(Rect::from_min_max(at(63., -2.), at(64.5, 3.)), 0.6 * u, ink);
}
