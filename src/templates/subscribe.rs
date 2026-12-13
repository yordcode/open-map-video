use crate::keyframes::TransformTracks;
use egui::{Color32, FontId, Painter, Rect, Shape, Stroke, Ui, Vec2, pos2, vec2};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

pub const CLICK: f32 = 0.36;
pub const BELL: f32 = 0.74;
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Style {
    #[default]
    Plain,
    Bell,
    #[serde(alias = "Vietnamese")]
    Thai,
    Burmese,
}
impl Style {
    pub const ALL: [Self; 4] = [Self::Plain, Self::Bell, Self::Thai, Self::Burmese];
    pub fn name(self) -> &'static str {
        match self {
            Self::Plain => "Channel card",
            Self::Bell => "Channel card + bell",
            Self::Thai => "Thai card",
            Self::Burmese => "Burmese card",
        }
    }
    fn labels(self) -> (&'static str, &'static str) {
        match self {
            Self::Thai => ("ติดตาม", "ติดตามแล้ว"),
            Self::Burmese => ("စာရင်းသွင်းရန်", "စာရင်းသွင်းပြီး"),
            _ => ("SUBSCRIBE", "SUBSCRIBED"),
        }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Card {
    pub style: Style,
    pub channel: String,
    pub tagline: String,
    pub before: String,
    pub after: String,
    pub font: String,
    pub bell: bool,
    pub letter: bool,
    pub sound: bool,
    pub volume: f32,
    pub fade: bool,
    pub width: f32,
    pub tracks: TransformTracks,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avatar: Option<Arc<str>>,
    pub background: [u8; 3],
    pub name_color: [u8; 3],
    pub tagline_color: [u8; 3],
    pub button: [u8; 3],
    pub button_text: [u8; 3],
    pub pressed: [u8; 3],
    pub pressed_text: [u8; 3],
}
impl Default for Card {
    fn default() -> Self {
        Self::new(Style::Plain)
    }
}
pub struct State {
    pub subscribed: bool,
    pub rang: bool,
    pub alpha: f32,
}
fn smooth(x: f32) -> f32 {
    let x = x.clamp(0., 1.);
    x * x * (3. - 2. * x)
}
impl Card {
    pub fn new(style: Style) -> Self {
        let (a, b) = style.labels();
        Self {
            style,
            channel: "Atlas Studio".into(),
            tagline: "Walks by the water".into(),
            before: a.into(),
            after: b.into(),
            font: "Inter".into(),
            bell: style == Style::Bell,
            letter: false,
            sound: true,
            volume: 0.8,
            fade: true,
            width: 60.,
            tracks: Default::default(),
            avatar: None,
            background: [255; 3],
            name_color: [15; 3],
            tagline_color: [96; 3],
            button: [230, 33, 23],
            button_text: [255; 3],
            pressed: [229; 3],
            pressed_text: [96; 3],
        }
    }
    pub fn apply_style(&mut self, style: Style) {
        let old = self.style.labels();
        let new = style.labels();
        if self.before == old.0 {
            self.before = new.0.into();
        }
        if self.after == old.1 {
            self.after = new.1.into();
        }
        self.bell = style == Style::Bell;
        self.style = style;
    }
    pub fn clean(&mut self) {
        super::clean_placement(&mut self.tracks, &mut self.width, 60.);
        self.volume = if self.volume.is_finite() {
            self.volume.clamp(0., 1.)
        } else {
            0.8
        };
        super::comments::clean_avatar(&mut self.avatar);
    }
    pub fn state(&self, phase: f32) -> State {
        State {
            subscribed: phase >= CLICK,
            rang: self.bell && phase >= BELL,
            alpha: if self.fade {
                1. - smooth((phase - 0.89) / 0.11)
            } else {
                1.
            },
        }
    }
    pub fn controls(&mut self, ui: &mut Ui, fonts: &[String], err_id: egui::Id) {
        let mut style = self.style;
        let options = Style::ALL.map(|style| (style, style.name()));
        if crate::theme::pick(ui, "Style", &mut style, &options) {
            self.apply_style(style);
        }
        super::editor::avatar_controls(ui, &mut self.avatar, &mut self.letter, err_id);
        for (label, value) in [
            ("Channel name", &mut self.channel),
            ("Tagline", &mut self.tagline),
            ("Button text", &mut self.before),
            ("After the click", &mut self.after),
        ] {
            super::editor::text(ui, label, value, false);
        }
        crate::inspector::font_row(ui, "Font", &mut self.font, fonts);
        ui.checkbox(&mut self.bell, "Show bell button");
        super::editor::click_sound_controls(ui, &mut self.sound, &mut self.volume, 1.);
        ui.collapsing("Card colors", |ui| {
            for (label, color) in [
                ("Card background", &mut self.background),
                ("Channel name", &mut self.name_color),
                ("Tagline", &mut self.tagline_color),
                ("Subscribe button", &mut self.button),
                ("Button text", &mut self.button_text),
                ("Subscribed button", &mut self.pressed),
                ("Subscribed text", &mut self.pressed_text),
            ] {
                ui.horizontal(|ui| {
                    crate::theme::colour_button_srgb(ui, color);
                    ui.label(label);
                });
            }
        });
        ui.checkbox(&mut self.fade, "Fade out at the end");
    }
    pub fn paint(
        &self,
        p: &Painter,
        frame: Rect,
        pos: [f32; 2],
        phase: f32,
        photo: crate::callout::Photo,
    ) -> Rect {
        let state = self.state(phase);
        if state.alpha <= 0.001 {
            return Rect::NOTHING;
        }
        let mut p = p.with_clip_rect(frame);
        p.multiply_opacity(state.alpha);
        let center = frame.lerp_inside([
            self.tracks.x.sample(phase, pos[0]),
            self.tracks.y.sample(phase, pos[1]),
        ]);
        let width =
            frame.width() * self.tracks.size.sample(phase, self.width).clamp(12., 100.) / 100.;
        let u = width / 425.;
        // a stretched card grows its name and tagline band; avatar left, button and bell right
        let stretch = self.tracks.stretch.unwrap_or(1.0).max(1.0);
        let extra = 425. * (stretch - 1.);
        let rect = Rect::from_center_size(center, vec2(width * stretch, 106. * u));
        let rgb = |v: [u8; 3]| Color32::from_rgb(v[0], v[1], v[2]);
        let at = |x, y| rect.min + vec2(super::stretch_x(x, [100., 200.], extra) * u, y * u);
        let label =
            |text: &str, area: Rect, sz: f32, color: Color32, weight: u16, centered: bool| {
                if text.is_empty() {
                    return;
                }
                let font = super::render::card_font(&p, &self.font, weight);
                let mut j = egui::text::LayoutJob::simple(
                    text.replace('\n', " "),
                    FontId::new((sz * u).max(1.), font),
                    color,
                    area.width().max(1.),
                );
                j.wrap.max_rows = 1;
                let g = p.layout_job(j);
                let pt = pos2(
                    if centered {
                        area.center().x - g.size().x / 2.
                    } else {
                        area.left()
                    },
                    area.center().y - g.size().y / 2.,
                );
                p.with_clip_rect(area).galley(pt, g, color);
            };
        p.rect_filled(
            rect.translate(vec2(0., 2. * u)),
            20. * u,
            Color32::from_black_alpha(40),
        );
        p.rect_filled(rect, 20. * u, rgb(self.background));
        let avatar = Rect::from_center_size(at(54., 53.), Vec2::splat(64. * u));
        if let Some((id, size)) = photo {
            super::render::avatar_image(&p, avatar, id, size);
        } else {
            p.circle_filled(avatar.center(), 32. * u, Color32::from_rgb(124, 113, 215));
            if self.letter {
                label(
                    &self
                        .channel
                        .trim()
                        .chars()
                        .next()
                        .map(|c| c.to_uppercase().to_string())
                        .unwrap_or_default(),
                    avatar,
                    30.,
                    Color32::WHITE,
                    700,
                    true,
                );
            } else {
                p.circle_filled(at(54., 45.), 9. * u, Color32::WHITE);
                p.add(Shape::convex_polygon(
                    vec![
                        at(35., 68.),
                        at(38., 61.),
                        at(47., 56.),
                        at(61., 56.),
                        at(70., 61.),
                        at(73., 68.),
                    ],
                    Color32::WHITE,
                    Stroke::NONE,
                ));
            }
        }
        let (left, right) = if self.bell {
            (226., 344.)
        } else {
            (268., 403.)
        };
        let text_end = left - 9.;
        label(
            &self.channel,
            Rect::from_min_max(
                at(96., if self.tagline.is_empty() { 30. } else { 24. }),
                at(text_end, if self.tagline.is_empty() { 76. } else { 55. }),
            ),
            19.,
            rgb(self.name_color),
            700,
            false,
        );
        label(
            &self.tagline,
            Rect::from_min_max(at(96., 55.), at(text_end, 79.)),
            13.,
            rgb(self.tagline_color),
            400,
            false,
        );
        let blend = smooth((phase - CLICK) / 0.095);
        let blend_color = |a: [u8; 3], b: [u8; 3]| {
            rgb(std::array::from_fn(|i| {
                egui::lerp(a[i] as f32..=b[i] as f32, blend).round() as u8
            }))
        };
        let press = 1. - smooth((phase - CLICK).abs() / 0.045);
        let button = Rect::from_min_max(at(left, 32.), at(right, 74.)).shrink(1.6 * u * press);
        p.rect_filled(button, 10. * u, blend_color(self.button, self.pressed));
        label(
            if state.subscribed && blend >= 0.75 {
                &self.after
            } else {
                &self.before
            },
            button.shrink(4. * u),
            14.,
            blend_color(self.button_text, self.pressed_text),
            700,
            true,
        );
        let bell_center = at(379., 53.);
        if self.bell {
            p.circle_filled(bell_center, 23. * u, Color32::from_gray(239));
            let ring = if state.rang {
                ((phase - BELL) / 0.16).clamp(0., 1.)
            } else {
                0.
            };
            let tilt = (ring * std::f32::consts::TAU * 2.).sin() * (1. - ring) * 0.28;
            let dir = Vec2::angled(tilt);
            let vert = vec2(-dir.y, dir.x);
            let q = |x, y| bell_center + (dir * x + vert * y) * u;
            let outline = vec![
                q(-9., 7.),
                q(-6., 2.),
                q(-6., -3.),
                q(-4., -7.),
                q(0., -9.),
                q(4., -7.),
                q(6., -3.),
                q(6., 2.),
                q(9., 7.),
                q(-9., 7.),
            ];
            p.add(Shape::line(
                outline,
                Stroke::new(2. * u, Color32::from_gray(35)),
            ));
            p.circle_filled(q(0., 10.), 2. * u, Color32::from_gray(35));
            if ring > 0. && ring < 1. {
                for side in [-1., 1.] {
                    let d = 12. + 9. * ring;
                    let stroke = Stroke::new(
                        1.5 * u,
                        Color32::from_black_alpha(((1. - ring) * 200.) as u8),
                    );
                    p.add(Shape::line(
                        vec![q(side * d, -8.), q(side * (d + 3.), 0.), q(side * d, 8.)],
                        stroke,
                    ));
                }
            }
        }
        let from = rect.right_bottom() + vec2(18., 24.) * u;
        let click = button.center() + vec2(11., 5.) * u;
        let mut pointer = from.lerp(click, smooth((phase - 0.04) / 0.27));
        if self.bell {
            pointer = pointer.lerp(bell_center, smooth((phase - 0.51) / 0.20));
        }
        pointer = pointer.lerp(
            from,
            smooth((phase - if self.bell { 0.79 } else { 0.61 }) / 0.12),
        );
        if phase < 0.94 {
            super::render::pointer(&p, pointer, u);
        }
        rect.intersect(frame)
    }
}
pub fn phase(t: f32, clock: [f32; 2]) -> f32 {
    ((t - clock[0]) / (clock[1] - clock[0]).max(0.001)).clamp(0., 1.)
}
