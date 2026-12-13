use crate::keyframes::TransformTracks;
use egui::{Color32, FontId, Painter, Pos2, Rect, Shape, Stroke, Ui, pos2, vec2};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Style {
    #[default]
    Two,
    One,
    Groups,
    Compare,
}

impl Style {
    pub const ALL: [Self; 4] = [Self::Two, Self::One, Self::Groups, Self::Compare];
    pub fn label(self) -> &'static str {
        match self {
            Self::Two => "Two figures",
            Self::One => "One figure",
            Self::Groups => "Several groups",
            Self::Compare => "Compare two points",
        }
    }

    fn clustered(self) -> bool {
        matches!(self, Self::Groups | Self::Compare)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Person {
    #[default]
    Man,
    Woman,
    Child,
}

impl Person {
    const ALL: [Self; 3] = [Self::Man, Self::Woman, Self::Child];

    fn label(self) -> &'static str {
        match self {
            Self::Man => "Man",
            Self::Woman => "Woman",
            Self::Child => "Child",
        }
    }

    fn color(self) -> Color32 {
        match self {
            Self::Man => Color32::from_rgb(114, 201, 237),
            Self::Woman => Color32::from_rgb(238, 144, 204),
            Self::Child => Color32::from_rgb(248, 203, 112),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Group {
    pub kind: Person,
    pub label: String,
    pub subline: String,
    pub percent: f32,
    pub second: f32,
    pub people: u8,
}

impl Default for Group {
    fn default() -> Self {
        Self {
            kind: Person::Man,
            label: String::new(),
            subline: String::new(),
            percent: 0.,
            second: 0.,
            people: 3,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Demographics {
    pub style: Style,
    pub groups: Vec<Group>,
    pub points: [String; 2],
    pub font: String,
    pub tracks: TransformTracks,
    pub width: f32,
    pub stagger: f32,
    pub speed: f32,
    pub fade: bool,
}

const MAX_ROWS: usize = 20;

impl Default for Demographics {
    fn default() -> Self {
        Self {
            style: Style::Two,
            groups: vec![
                Group {
                    kind: Person::Man,
                    label: "Young families".into(),
                    percent: 68.,
                    second: 68.,
                    ..Default::default()
                },
                Group {
                    kind: Person::Woman,
                    label: "Single residents".into(),
                    percent: 32.,
                    second: 32.,
                    ..Default::default()
                },
            ],
            points: ["2024".into(), "2025".into()],
            font: "Inter".into(),
            tracks: Default::default(),
            width: 34.,
            stagger: 1.,
            speed: 1.,
            fade: true,
        }
    }
}

fn numeric(v: f32, min: f32, max: f32, fallback: f32) -> f32 {
    if v.is_finite() {
        v.clamp(min, max)
    } else {
        fallback
    }
}

impl Demographics {
    pub fn clean(&mut self) {
        super::clean_placement(&mut self.tracks, &mut self.width, 34.);
        self.stagger = numeric(self.stagger, 0.3, 2.5, 1.);
        self.speed = numeric(self.speed, 0.3, 3., 1.);
        self.groups.truncate(MAX_ROWS);
        for row in &mut self.groups {
            row.percent = numeric(row.percent, 0., 100., 0.);
            row.second = numeric(row.second, 0., 100., 0.);
            row.people = row.people.clamp(1, 5);
        }
    }

    pub fn controls(&mut self, ui: &mut Ui, fonts: &[String]) {
        let options = Style::ALL.map(|style| (style, style.label()));
        crate::theme::pick(ui, "Style", &mut self.style, &options);
        let mut remove = None;
        let visible = if self.style.clustered() {
            self.groups.len()
        } else {
            self.groups.len().min(2)
        };
        for (index, group) in self.groups.iter_mut().take(visible).enumerate() {
            ui.group(|ui| {
                ui.push_id(index, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        if matches!(self.style, Style::Two | Style::Groups) {
                            egui::ComboBox::from_id_salt("person")
                                .selected_text(group.kind.label())
                                .show_ui(ui, |ui| {
                                    for kind in Person::ALL {
                                        ui.selectable_value(&mut group.kind, kind, kind.label());
                                    }
                                });
                        }
                        if ui.button("Remove row").clicked() {
                            remove = Some(index);
                        }
                    });
                    super::editor::text(ui, "Group label", &mut group.label, false);
                    if self.style == Style::One {
                        super::editor::text(ui, "Sub-line", &mut group.subline, false);
                    }
                    ui.horizontal_wrapped(|ui| {
                        let add = |ui: &mut Ui, label: &str, value: &mut f32| {
                            ui.add(
                                egui::DragValue::new(value)
                                    .range(0.0..=100.)
                                    .suffix("%")
                                    .speed(0.2)
                                    .prefix(label),
                            );
                        };
                        add(ui, "Percentage ", &mut group.percent);
                        if self.style == Style::Compare {
                            add(ui, "Second point ", &mut group.second);
                        }
                        if self.style.clustered() {
                            ui.add(
                                egui::DragValue::new(&mut group.people)
                                    .range(1..=5)
                                    .prefix("People "),
                            );
                        }
                    });
                });
            });
        }
        if let Some(index) = remove {
            self.groups.remove(index);
        }
        let limit = if self.style.clustered() { MAX_ROWS } else { 2 };
        if self.groups.len() < limit && ui.button("Add a row").clicked() {
            self.groups.push(Group::default());
        }
        if self.style == Style::Compare {
            let [previous, next] = &mut self.points;
            super::editor::text(ui, "Previous point name", previous, false);
            super::editor::text(ui, "Next point name", next, false);
        }
        crate::inspector::font_row(ui, "Font", &mut self.font, fonts);
        crate::theme::labeled(ui, "Stagger between parts", |ui| {
            ui.add(
                egui::Slider::new(&mut self.stagger, 0.3..=2.5)
                    .step_by(0.05)
                    .suffix("×"),
            )
        });
        crate::theme::labeled(ui, "Speed", |ui| {
            ui.add(
                egui::Slider::new(&mut self.speed, 0.3..=3.)
                    .step_by(0.05)
                    .suffix("×"),
            )
        });
        ui.checkbox(&mut self.fade, "Fade out at the end");
    }

    pub fn paint(
        &self,
        p: &Painter,
        frame: Rect,
        pos: [f32; 2],
        elapsed: f32,
        len: f32,
    ) -> Vec<Rect> {
        let Some(primary) = self.groups.first() else {
            return Vec::new();
        };
        let phase = (elapsed / len.max(0.001)).clamp(0., 1.);
        let time = elapsed * 4. / len.clamp(0.001, 4.) * self.speed;
        let fade = if self.fade {
            1. - super::render::smooth((phase - 0.87) / 0.13)
        } else {
            1.
        };
        if fade <= 0.001 {
            return Vec::new();
        }
        let center = frame.lerp_inside([
            self.tracks.x.sample(phase, pos[0]),
            self.tracks.y.sample(phase, pos[1]),
        ]);
        let width =
            frame.width() * self.tracks.size.sample(phase, self.width).clamp(12., 100.) / 100.;
        let rows = self.groups.len();
        let height = match self.style {
            Style::Two => 254.,
            Style::One => 190.,
            Style::Groups => 114. * rows as f32,
            Style::Compare => 16. + 135. * rows as f32,
        };
        let u = (width / 360.).min(frame.height() * 0.96 / height);
        // stretching widens each style's text or bar band; people stay the same size
        let extra = 360. * (self.tracks.stretch.unwrap_or(1.).max(1.) - 1.);
        let band = match self.style {
            Style::Two => [0., 360.],
            Style::One => [146., 360.],
            Style::Groups => [173., 360.],
            Style::Compare => [222., 306.],
        };
        let panel = Rect::from_center_size(center, vec2(360. + extra, height) * u);
        let mut p = p.with_clip_rect(frame);
        p.multiply_opacity(fade);
        let mut draw = Draw {
            p: &p,
            panel,
            u,
            band,
            extra,
            font: &self.font,
            parts: vec![],
        };
        let arrival = |index: usize, delay: f32| {
            let step = if self.style.clustered() {
                0.65 / (rows.saturating_sub(1).max(1) as f32)
            } else {
                0.22
            };
            super::render::smooth((time - (index as f32 * step + delay) * self.stagger) / 0.46)
        };
        let white = Color32::from_rgb(246, 248, 252);
        match self.style {
            Style::Two => {
                let count = rows.min(2);
                for (i, group) in self.groups.iter().take(count).enumerate() {
                    let x = if count == 1 {
                        180.
                    } else {
                        90. + 180. * i as f32
                    };
                    let enter = arrival(i, 0.0);
                    draw.figure(group.kind, x, 8. + (1. - enter) * 15., 147., enter);
                    let value = arrival(i, 0.16);
                    draw.text(
                        &percent(group.percent * value),
                        (x, 170.),
                        33.,
                        (170., 1),
                        group.kind.color().gamma_multiply(value),
                        true,
                    );
                    draw.text(
                        &group.label,
                        (x, 210.),
                        19.,
                        (164., 2),
                        white.gamma_multiply(value),
                        true,
                    );
                }
            }
            Style::One => {
                let enter = arrival(0, 0.0);
                draw.figure(primary.kind, 52., 10. + (1. - enter) * 13., 164., enter);
                let progress = arrival(0, 0.16);
                let color = primary.kind.color();
                let rect = Rect::from_min_size(draw.at(108., 17.), vec2(15., 155.) * u);
                draw.bar(rect, primary.percent * progress, color, progress, true);
                draw.text(
                    &percent(primary.percent * progress),
                    (146., 25.),
                    45.,
                    (198., 1),
                    color.gamma_multiply(progress),
                    false,
                );
                draw.text(
                    &primary.label,
                    (146., 89.),
                    24.,
                    (207., 2),
                    white.gamma_multiply(progress),
                    false,
                );
                draw.text(
                    &primary.subline,
                    (146., 145.),
                    16.,
                    (207., 2),
                    white.gamma_multiply(progress * 0.84),
                    false,
                );
            }
            Style::Groups => {
                for (i, group) in self.groups.iter().enumerate() {
                    let y = i as f32 * 114.;
                    draw.cluster(group, 80., y + 9., 78., arrival(i, 0.));
                    let value = arrival(i, 0.19);
                    draw.text(
                        &percent(group.percent * value),
                        (173., y + 13.),
                        35.,
                        (178., 1),
                        group.kind.color().gamma_multiply(value),
                        false,
                    );
                    draw.text(
                        &group.label,
                        (174., y + 66.),
                        18.,
                        (176., 2),
                        white.gamma_multiply(value),
                        false,
                    );
                }
            }
            Style::Compare => {
                for (i, group) in self.groups.iter().enumerate() {
                    let y = 8. + i as f32 * 135.;
                    draw.cluster(group, 73., y + 5., 79., arrival(i, 0.));
                    let progress = arrival(i, 0.15);
                    draw.text(
                        &group.label,
                        (72., y + 93.),
                        16.,
                        (140., 2),
                        white.gamma_multiply(progress),
                        true,
                    );
                    for (series, target) in [group.percent, group.second].into_iter().enumerate() {
                        let value = arrival(i, 0.15 + series as f32 * 0.15);
                        let color =
                            group
                                .kind
                                .color()
                                .gamma_multiply(if series == 0 { 0.69 } else { 1. });
                        let dy = y + 20. + series as f32 * 42.;
                        draw.text(
                            &self.points[series],
                            (148., dy + 1.),
                            16.,
                            (65., 1),
                            white.gamma_multiply(value * 0.85),
                            false,
                        );
                        let bounds = Rect::from_min_max(draw.at(222., dy + 8.), draw.at(306., dy + 20.));
                        draw.bar(bounds, target * value, color, value, false);
                        draw.text(
                            &percent(target * value),
                            (329., dy),
                            18.,
                            (51., 1),
                            white.gamma_multiply(value),
                            true,
                        );
                    }
                }
            }
        }
        draw.parts
            .into_iter()
            .map(|r| r.intersect(frame))
            .filter(Rect::is_positive)
            .collect()
    }
}

fn percent(v: f32) -> String {
    if (v - v.round()).abs() < 0.045 {
        format!("{v:.0}%")
    } else {
        format!("{v:.1}%")
    }
}

struct Draw<'a> {
    p: &'a Painter,
    panel: Rect,
    u: f32,
    /// horizontal stretch: see `templates::stretch_x`
    band: [f32; 2],
    extra: f32,
    font: &'a str,
    parts: Vec<Rect>,
}
impl Draw<'_> {
    fn at(&self, x: f32, y: f32) -> Pos2 {
        self.panel.min + vec2(super::stretch_x(x, self.band, self.extra), y) * self.u
    }

    fn text(
        &mut self,
        s: &str,
        (x, y): (f32, f32),
        size: f32,
        wrap: (f32, usize),
        color: Color32,
        center: bool,
    ) {
        if s.is_empty() || color.a() == 0 {
            return;
        }
        let family =
            super::render::card_font(self.p, self.font, if size >= 24. { 700 } else { 400 });
        let (from, to) = if center { (x - wrap.0 / 2., x + wrap.0 / 2.) } else { (x, x + wrap.0) };
        let mut job = egui::text::LayoutJob::simple(
            s.chars().take(480).collect(),
            FontId::new((size * self.u).max(1.), family),
            color,
            self.at(to, 0.).x - self.at(from, 0.).x,
        );
        job.wrap.max_rows = wrap.1;
        let g = self.p.layout_job(job);
        let mut at = self.at(x, y);
        if center {
            at.x -= g.size().x / 2.;
        }
        self.parts.push(Rect::from_min_size(at, g.size()));
        self.p.galley_with_override_text_color(
            at + vec2(0.7, 1.4) * self.u,
            g.clone(),
            Color32::from_black_alpha(color.a() / 2),
        );
        self.p.galley(at, g, color);
    }

    fn bar(&mut self, rect: Rect, value: f32, color: Color32, alpha: f32, vertical: bool) {
        if alpha < 0.001 {
            return;
        }
        self.p.rect_filled(
            rect,
            5. * self.u,
            Color32::from_white_alpha((60. * alpha) as u8),
        );
        let fill = if vertical {
            Rect::from_min_max(
                pos2(rect.left(), rect.bottom() - rect.height() * value / 100.),
                rect.right_bottom(),
            )
        } else {
            Rect::from_min_size(rect.min, vec2(rect.width() * value / 100., rect.height()))
        };
        if fill.is_positive() {
            self.p
                .rect_filled(fill, 5. * self.u, color.gamma_multiply(alpha));
        }
        self.parts.push(rect);
    }

    fn cluster(&mut self, row: &Group, x: f32, y: f32, height: f32, alpha: f32) {
        let count = row.people.clamp(1, 5) as usize;
        let gap = 136. / count as f32;
        for i in 0..count {
            self.figure(
                row.kind,
                x + (i as f32 - (count as f32 - 1.) / 2.) * gap,
                y,
                height.min(gap * 2.4),
                alpha,
            );
        }
    }

    fn figure(&mut self, kind: Person, x: f32, y: f32, height: f32, alpha: f32) {
        if alpha <= 0.001 {
            return;
        }
        let (height, y) = if kind == Person::Child {
            (height * 0.76, y + height * 0.24)
        } else {
            (height, y)
        };
        let center = self.at(x, y);
        let h = height * self.u;
        let at = |x, y| center + vec2(x, y) * h;
        let color = kind.color().gamma_multiply(alpha);
        self.p.circle_filled(at(0., 0.105), h * 0.10, color);
        let edge = Stroke::new(h * 0.077, color);
        let shoulder = 0.096;
        for direction in [-1., 1.] {
            self.p.line_segment(
                [at(direction * shoulder, 0.29), at(direction * 0.195, 0.56)],
                edge,
            );
            self.p
                .circle_filled(at(direction * 0.195, 0.56), edge.width / 2., color);
            let leg = Rect::from_center_size(at(direction * 0.059, 0.78), vec2(0.076, 0.42) * h);
            self.p.rect_filled(leg, 0.04 * h, color);
        }
        let body = if kind == Person::Woman {
            Shape::convex_polygon(
                vec![
                    at(-0.10, 0.24),
                    at(0.10, 0.24),
                    at(0.17, 0.68),
                    at(-0.17, 0.68),
                ],
                color,
                Stroke::NONE,
            )
        } else {
            Shape::rect_filled(
                Rect::from_min_max(at(-0.12, 0.235), at(0.12, 0.65)),
                0.06 * h,
                color,
            )
        };
        self.p.add(body);
        self.parts
            .push(Rect::from_min_max(at(-0.235, 0.005), at(0.235, 1.)));
    }
}
