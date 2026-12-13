use super::render::{avatar_image, card_font, circle_hits, smooth};
use crate::{callout::Photo, keyframes::TransformTracks};
use egui::{
    Color32, FontId, Galley, Mesh, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Ui, vec2,
};
use serde::{Deserialize, Serialize};
use std::{borrow::Cow, sync::Arc};

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Platform {
    #[default]
    Instagram,
    TikTok,
    YouTube,
}
impl Platform {
    pub const ALL: [Self; 3] = [Self::Instagram, Self::TikTok, Self::YouTube];
    pub fn label(self) -> &'static str {
        match self {
            Self::Instagram => "Instagram profile",
            Self::TikTok => "TikTok profile",
            Self::YouTube => "YouTube channel",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Stat {
    pub value: String,
    pub label: String,
}
impl Stat {
    fn new(value: &str, label: &str) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    pub platform: Platform,
    pub name: String,
    pub handle: String,
    pub bio: String,
    pub link: String,
    pub stats: [Stat; 3],
    pub buttons: [String; 3],
    pub font: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avatar: Option<Arc<str>>,
    pub letter: bool,
    pub avatar_text: String,
    pub avatar_bg: [u8; 3],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cover: Option<Arc<str>>,
    pub cover_bg: [u8; 3],
    pub card: bool,
    pub background: [u8; 3],
    pub ink: [u8; 3],
    pub primary: [u8; 3],
    pub primary_text: [u8; 3],
    pub secondary: [u8; 3],
    pub secondary_text: [u8; 3],
    pub verified: bool,
    pub plus: bool,
    pub follow_button: bool,
    pub icons: bool,
    pub badge: [u8; 3],
    pub counter: bool,
    pub count_duration: f32,
    pub stagger: f32,
    pub speed: f32,
    pub fade: bool,
    pub width: f32,
    pub tracks: TransformTracks,
}
impl Default for Profile {
    fn default() -> Self {
        Self {
            platform: Platform::Instagram,
            name: "Harbour Atlas".into(),
            handle: "@harbouratlas".into(),
            bio: "Ferry routes and waterfront walks\nField notes from the old quay".into(),
            link: "harbour.example".into(),
            stats: [
                Stat::new("248", "posts"),
                Stat::new("143K", "followers"),
                Stat::new("1.024", "following"),
            ],
            buttons: ["Follow".into(), "Message".into(), String::new()],
            font: "Inter".into(),
            avatar: None,
            letter: false,
            avatar_text: "A".into(),
            avatar_bg: [29, 78, 216],
            cover: None,
            cover_bg: [29, 78, 216],
            card: true,
            background: [255; 3],
            ink: [11, 18, 32],
            primary: [59, 130, 246],
            primary_text: [255; 3],
            secondary: [229; 3],
            secondary_text: [11, 18, 32],
            verified: true,
            plus: true,
            follow_button: true,
            icons: true,
            badge: [32, 213, 236],
            counter: true,
            count_duration: 1.1,
            stagger: 1.,
            speed: 1.,
            fade: true,
            width: 34.,
            tracks: Default::default(),
        }
    }
}
impl Profile {
    pub fn new(platform: Platform) -> Self {
        match platform {
            Platform::Instagram => Self::default(),
            Platform::TikTok => Self {
                platform,
                stats: [
                    Stat::new("86", "Following"),
                    Stat::new("12,4K", "Followers"),
                    Stat::new("348,9K", "Likes"),
                ],
                primary: [254, 44, 85],
                ink: [17; 3],
                ..Default::default()
            },
            Platform::YouTube => Self {
                platform,
                stats: [
                    Stat::new("36.4K subscribers", ""),
                    Stat::new("248 videos", ""),
                    Stat::default(),
                ],
                buttons: ["Subscribe".into(), String::new(), String::new()],
                background: [15; 3],
                ink: [247; 3],
                primary: [255; 3],
                primary_text: [15; 3],
                ..Default::default()
            },
        }
    }

    pub fn clean(&mut self) {
        super::clean_placement(&mut self.tracks, &mut self.width, 34.);
        super::comments::clean_avatar(&mut self.avatar);
        super::clean_template_photo(&mut self.cover, 1280, 12 * 1024 * 1024);
        for (v, lo, hi, default) in [
            (&mut self.count_duration, 0.1, 5., 1.1),
            (&mut self.stagger, 0.3, 2.5, 1.),
            (&mut self.speed, 0.3, 3., 1.),
        ] {
            *v = if v.is_finite() {
                v.clamp(lo, hi)
            } else {
                default
            };
        }
    }

    pub fn controls(&mut self, ui: &mut Ui, fonts: &[String], layer_id: u64) {
        let is_youtube = self.platform == Platform::YouTube;
        let is_tiktok = self.platform == Platform::TikTok;
        super::editor::text(
            ui,
            if is_youtube {
                "Channel name"
            } else {
                "Account name"
            },
            &mut self.name,
            false,
        );
        if self.platform != Platform::Instagram {
            super::editor::text(ui, "Handle", &mut self.handle, false);
        }
        crate::inspector::font_row(ui, "Font", &mut self.font, fonts);
        ui.collapsing("Avatar", |ui| {
            let id = ui.scope_id().with(("profile-avatar", layer_id));
            super::editor::avatar_controls(ui, &mut self.avatar, &mut self.letter, id);
            super::editor::text(ui, "Avatar letter", &mut self.avatar_text, false);
            color_control(ui, "Avatar background", &mut self.avatar_bg);
            if is_tiktok {
                ui.checkbox(&mut self.plus, "Show plus badge");
            }
        });
        if is_youtube {
            ui.collapsing("Cover", |ui| {
                let err = ui.scope_id().with(("profile-cover", layer_id));
                if ui.button("Choose cover image…").clicked()
                    && let Some(path) = rfd::FileDialog::new()
                        .add_filter("Image", &["png", "jpg", "jpeg", "svg", "webp"])
                        .pick_file()
                {
                    match super::load_template_photo(&path, 1280) {
                        Ok(image) => {
                            self.cover = Some(image);
                            ui.data_mut(|d| d.remove::<String>(err));
                        }
                        Err(error) => {
                            ui.data_mut(|d| d.insert_temp(err, error.to_string()));
                        }
                    }
                }
                if self.cover.is_some() && ui.button("Remove cover image").clicked() {
                    self.cover = None;
                }
                if let Some(msg) = ui.data(|d| d.get_temp::<String>(err)) {
                    ui.colored_label(ui.visuals().error_fg_color, msg);
                }
                color_control(ui, "Cover gradient", &mut self.cover_bg);
            });
            super::editor::text(ui, "Subscribers", &mut self.stats[0].value, false);
            super::editor::text(ui, "Videos", &mut self.stats[1].value, false);
            super::editor::text(ui, "Link", &mut self.link, false);
        } else {
            ui.collapsing("Statistics", |ui| {
                for (index, stat) in self.stats.iter_mut().enumerate() {
                    super::editor::text(
                        ui,
                        &format!("Statistic {} value", index + 1),
                        &mut stat.value,
                        false,
                    );
                    super::editor::text(ui, "Label", &mut stat.label, false);
                }
            });
        }
        super::editor::text(
            ui,
            if is_youtube { "Description" } else { "Bio" },
            &mut self.bio,
            true,
        );
        ui.collapsing("Buttons and colors", |ui| {
            if is_tiktok {
                ui.checkbox(&mut self.verified, "Show verification tick");
                ui.checkbox(&mut self.follow_button, "Show Follow button");
                ui.checkbox(&mut self.icons, "Show icon row");
                color_control(ui, "Tick and plus color", &mut self.badge);
            }
            let label = match self.platform {
                Platform::Instagram => "Primary button",
                Platform::TikTok => "Follow button text",
                Platform::YouTube => "Subscribe button text",
            };
            super::editor::text(ui, label, &mut self.buttons[0], false);
            color_control(ui, "Primary button fill", &mut self.primary);
            color_control(ui, "Primary button text", &mut self.primary_text);
            if self.platform == Platform::Instagram {
                super::editor::text(ui, "Middle button", &mut self.buttons[1], false);
                super::editor::text(
                    ui,
                    "Right button (blank for arrow)",
                    &mut self.buttons[2],
                    false,
                );
                color_control(ui, "Other button fill", &mut self.secondary);
                color_control(ui, "Other button text", &mut self.secondary_text);
            }
            ui.checkbox(&mut self.card, "Show background card");
            color_control(ui, "Card color", &mut self.background);
            color_control(ui, "Text color", &mut self.ink);
        });
        ui.checkbox(&mut self.counter, "Count up from zero");
        crate::theme::labeled(ui, "Count duration", |ui| {
            ui.add_enabled(
                self.counter,
                egui::Slider::new(&mut self.count_duration, 0.1..=5.)
                    .step_by(0.05)
                    .suffix(" s"),
            )
        });
        crate::theme::labeled(ui, "Stagger", |ui| {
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
        photos: [Photo; 2],
    ) -> Vec<Rect> {
        let phase = (elapsed / len.max(0.001)).clamp(0., 1.);
        let time = elapsed * self.speed;
        let fade = if self.fade {
            1. - smooth((phase - 0.87) / 0.13)
        } else {
            1.
        };
        let entrance = smooth(time / 0.24);
        if entrance * fade < 0.001 {
            return vec![];
        }
        let w = frame.width() * self.tracks.size.sample(phase, self.width).clamp(12., 100.) / 100.;
        let u = w / 600.;
        let center = frame.lerp_inside([
            self.tracks.x.sample(phase, pos[0]),
            self.tracks.y.sample(phase, pos[1]),
        ]) + vec2(0., (1. - entrance) * 26. * u);
        let mut p = p.with_clip_rect(frame);
        p.multiply_opacity(entrance * fade);
        let ink = rgb(self.ink);
        let muted = ink.gamma_multiply(0.68);
        // stretching widens a band of each layout: parts left of it stay, parts right of it
        // follow the right edge, and everything in it spreads out (TikTok spreads evenly)
        let extra = 600. * (self.tracks.stretch.unwrap_or(1.).max(1.) - 1.);
        let band = match self.platform {
            Platform::Instagram => [190., 562.],
            Platform::TikTok => [0., 600.],
            Platform::YouTube => [144., 577.],
        };
        let sx = |x| super::stretch_x(x, band, extra);
        let bio = galley(&p, &self.font, &self.bio, (24. * u, 400), ink, (sx(562.) - sx(35.)) * u, 6);
        let bio_h = if self.bio.trim().is_empty() {
            0.
        } else {
            bio.size().y / u
        };
        let body_h = match self.platform {
            Platform::Instagram => 316. + bio_h,
            Platform::TikTok => {
                363. + bio_h
                    + if self.follow_button { 74. } else { 0. }
                    + if self.icons { 52. } else { 0. }
            }
            Platform::YouTube => 396. + bio_h + if self.link.is_empty() { 0. } else { 24. },
        };
        let panel = Rect::from_center_size(center, vec2(w + extra * u, body_h * u));
        let p = p.with_clip_rect(panel);
        let mut d = Draw {
            p: &p,
            r: panel,
            u,
            band,
            extra,
            font: &self.font,
            hits: vec![],
        };
        if self.card {
            p.rect_filled(panel, 26. * u, rgb(self.background));
            d.hits.push(panel);
        }
        let stage = |i| smooth((time - i as f32 * 0.10 * self.stagger) / 0.32);
        let progress = if self.counter {
            smooth((time - 0.22 * self.stagger) / self.count_duration)
        } else {
            1.
        };
        let [avatar, cover] = photos;
        match self.platform {
            Platform::Instagram => {
                d.avatar(
                    self,
                    avatar,
                    Rect::from_center_size(d.at(98., 101.), vec2(126., 126.) * u),
                    stage(1),
                );
                d.text(
                    &self.name,
                    (190., 49.),
                    (31., 700, 365., 1),
                    ink.gamma_multiply(stage(1)),
                    false,
                );
                for (i, stat) in self.stats.iter().enumerate() {
                    let x = 221. + i as f32 * 145.;
                    let alpha = stage(2);
                    d.text(
                        &authored_count(&stat.value, progress),
                        (x, 104.),
                        (31., 700, 132., 1),
                        ink.gamma_multiply(alpha),
                        true,
                    );
                    d.text(
                        &stat.label,
                        (x, 143.),
                        (20., 400, 138., 2),
                        muted.gamma_multiply(alpha),
                        true,
                    );
                }
                d.body(bio, d.at(35., 203.), ink, stage(3));
                let y = body_h - 93.;
                for (i, label) in self.buttons.iter().enumerate() {
                    let rect = d.rect(35. + i as f32 * 180., y, 166., 59.);
                    let (bg, fg) = if i == 0 {
                        (self.primary, self.primary_text)
                    } else {
                        (self.secondary, self.secondary_text)
                    };
                    d.button(
                        rect,
                        label,
                        (bg, fg),
                        stage(4),
                        i == 2 && label.is_empty(),
                        12.,
                    );
                }
            }
            Platform::TikTok => {
                let avatar_rect = Rect::from_center_size(d.at(300., 94.), vec2(125., 125.) * u);
                d.avatar(self, avatar, avatar_rect, stage(1));
                if self.plus {
                    // the badge sits on the avatar's rim, not on the stretched grid
                    let c = avatar_rect.center() + vec2(44., 45.) * u;
                    let color = rgb(self.badge).gamma_multiply(stage(1));
                    p.circle_filled(c, 19. * u, color);
                    for axis in [vec2(8., 0.), vec2(0., 8.)] {
                        p.line_segment(
                            [c - axis * u, c + axis * u],
                            Stroke::new(3. * u, Color32::WHITE.gamma_multiply(stage(1))),
                        );
                    }
                    d.hits.push(Rect::from_center_size(c, vec2(38., 38.) * u));
                }
                let g = galley(&p, &self.font, &self.name, (32. * u, 700), ink, (sx(535.) - sx(65.)) * u, 1);
                let origin = d.at(300., 185.)
                    - vec2(
                        (g.size().x + if self.verified { 34. * u } else { 0. }) / 2.,
                        0.,
                    );
                if self.verified {
                    let c = origin + vec2(g.size().x + 17. * u, 18. * u);
                    let alpha = stage(1);
                    p.circle_filled(c, 11. * u, rgb(self.badge).gamma_multiply(alpha));
                    p.add(Shape::line(
                        vec![
                            c + vec2(-4., 0.) * u,
                            c + vec2(-1., 3.) * u,
                            c + vec2(5., -4.) * u,
                        ],
                        Stroke::new(2. * u, Color32::WHITE.gamma_multiply(alpha)),
                    ));
                    d.hits.push(Rect::from_center_size(c, vec2(22., 22.) * u));
                }
                d.body(g, origin, ink, stage(1));
                d.text(
                    &self.handle,
                    (300., 224.),
                    (22., 400, 530., 1),
                    muted.gamma_multiply(stage(1)),
                    true,
                );
                for (i, stat) in self.stats.iter().enumerate() {
                    let x = 133. + i as f32 * 167.;
                    let alpha = stage(2);
                    if i > 0 {
                        let x = x - 83.;
                        p.line_segment(
                            [d.at(x, 264.), d.at(x, 309.)],
                            Stroke::new(1.3 * u, muted.gamma_multiply(alpha * 0.54)),
                        );
                    }
                    d.text(
                        &authored_count(&stat.value, progress),
                        (x, 264.),
                        (30., 700, 149., 1),
                        ink.gamma_multiply(alpha),
                        true,
                    );
                    d.text(
                        &stat.label,
                        (x, 302.),
                        (17., 400, 151., 1),
                        muted.gamma_multiply(alpha),
                        true,
                    );
                }
                let top = d.at(300., 339.) - vec2(bio.size().x / 2., 0.);
                d.body(bio, top, ink, stage(3));
                if self.follow_button {
                    d.button(
                        d.rect(160., 348. + bio_h, 280., 53.),
                        &self.buttons[0],
                        (self.primary, self.primary_text),
                        stage(4),
                        false,
                        12.,
                    );
                }
                if self.icons {
                    d.icons(body_h - 23., muted.gamma_multiply(stage(4)));
                }
            }
            Platform::YouTube => {
                let banner = d.rect(23., 23., 554., 155.);
                d.cover(cover, banner, self.cover_bg, stage(1));
                d.avatar(
                    self,
                    avatar,
                    Rect::from_center_size(d.at(72., 240.), vec2(98., 98.) * u),
                    stage(1),
                );
                d.text(
                    &self.name,
                    (144., 190.),
                    (33., 700, 420., 1),
                    ink.gamma_multiply(stage(1)),
                    false,
                );
                d.text(
                    &self.handle,
                    (144., 236.),
                    (20., 400, 420., 1),
                    muted.gamma_multiply(stage(2)),
                    false,
                );
                let stats = self
                    .stats
                    .iter()
                    .take(2)
                    .filter(|s| !s.value.trim().is_empty())
                    .map(|s| authored_count(&s.value, progress))
                    .collect::<Vec<_>>()
                    .join(" | ");
                d.text(
                    &stats,
                    (144., 267.),
                    (20., 400, 420., 1),
                    muted.gamma_multiply(stage(2)),
                    false,
                );
                d.body(bio, d.at(24., 311.), ink, stage(3));
                if !self.link.is_empty() {
                    d.text(
                        &self.link,
                        (24., 319. + bio_h),
                        (19., 700, 551., 1),
                        ink.gamma_multiply(stage(3)),
                        false,
                    );
                }
                d.button(
                    d.rect(24., body_h - 63., 552., 47.),
                    &self.buttons[0],
                    (self.primary, self.primary_text),
                    stage(4),
                    false,
                    24.,
                );
            }
        }
        d.hits
            .into_iter()
            .map(|r| r.intersect(frame).intersect(panel))
            .filter(Rect::is_positive)
            .collect()
    }
}

fn color_control(ui: &mut Ui, name: &str, value: &mut [u8; 3]) {
    ui.horizontal(|ui| {
        crate::theme::colour_button_srgb(ui, value);
        ui.label(name);
    });
}
fn rgb([r, g, b]: [u8; 3]) -> Color32 {
    Color32::from_rgb(r, g, b)
}

fn galley(
    p: &Painter,
    font: &str,
    s: &str,
    (size, weight): (f32, u16),
    color: Color32,
    width: f32,
    rows: usize,
) -> Arc<Galley> {
    let mut job = egui::text::LayoutJob::simple(
        s.chars().take(1400).collect(),
        FontId::new(size.max(1.), card_font(p, font, weight)),
        color,
        width.max(1.),
    );
    job.wrap.max_rows = rows;
    p.layout_job(job)
}

struct Draw<'a> {
    p: &'a Painter,
    r: Rect,
    u: f32,
    /// horizontal stretch: see `templates::stretch_x`
    band: [f32; 2],
    extra: f32,
    font: &'a str,
    hits: Vec<Rect>,
}
impl Draw<'_> {
    fn at(&self, x: f32, y: f32) -> Pos2 {
        self.r.min + vec2(super::stretch_x(x, self.band, self.extra), y) * self.u
    }
    /// A design-space rect, both ends stretched.
    fn rect(&self, x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::from_min_max(self.at(x, y), self.at(x + w, y + h))
    }
    fn body(&mut self, g: Arc<Galley>, at: Pos2, color: Color32, alpha: f32) {
        if g.is_empty() || alpha < 0.001 {
            return;
        }
        self.p
            .galley_with_override_text_color(at, g.clone(), color.gamma_multiply(alpha));
        self.hits.push(Rect::from_min_size(at, g.size()));
    }
    fn text(
        &mut self,
        s: &str,
        (x, y): (f32, f32),
        (size, weight, max, rows): (f32, u16, f32, usize),
        color: Color32,
        centered: bool,
    ) {
        let (from, to) = if centered { (x - max / 2., x + max / 2.) } else { (x, x + max) };
        let g = galley(
            self.p,
            self.font,
            s,
            (size * self.u, weight),
            color,
            self.at(to, 0.).x - self.at(from, 0.).x,
            rows,
        );
        let at = self.at(x, y) - vec2(if centered { g.size().x / 2. } else { 0. }, 0.);
        self.body(g, at, color, 1.);
    }
    fn avatar(&mut self, profile: &Profile, photo: Photo, rect: Rect, alpha: f32) {
        if alpha < 0.001 {
            return;
        }
        let center = rect.center();
        let radius = rect.width() / 2.;
        let mut p = self.p.clone();
        p.multiply_opacity(alpha);
        if let Some((id, size)) = photo {
            avatar_image(&p, rect, id, size);
        } else {
            p.circle_filled(center, radius, rgb(profile.avatar_bg));
            let white = Color32::from_rgb(245, 247, 255);
            if profile.letter {
                let g = galley(
                    &p,
                    self.font,
                    &profile.avatar_text,
                    (rect.width() * 0.48, 700),
                    white,
                    rect.width() * 0.73,
                    1,
                );
                p.galley(center - g.size() / 2., g, white);
            } else {
                p.circle_filled(center - vec2(0., radius * 0.28), radius * 0.31, white);
                let shoulders = (0..=24)
                    .map(|i| {
                        let t = i as f32 * std::f32::consts::PI / 24.;
                        center + vec2(-0.64 * t.cos(), 0.69 - 0.42 * t.sin()) * radius
                    })
                    .collect();
                p.add(Shape::convex_polygon(shoulders, white, Stroke::NONE));
            }
        }
        circle_hits(&mut self.hits, center, radius);
    }
    fn button(
        &mut self,
        r: Rect,
        label: &str,
        (bg, fg): ([u8; 3], [u8; 3]),
        alpha: f32,
        arrow: bool,
        radius: f32,
    ) {
        if alpha < 0.001 {
            return;
        }
        self.p
            .rect_filled(r, radius * self.u, rgb(bg).gamma_multiply(alpha));
        let color = rgb(fg).gamma_multiply(alpha);
        if arrow {
            let c = r.center();
            self.p.add(Shape::convex_polygon(
                vec![
                    c + vec2(-8., -4.) * self.u,
                    c + vec2(8., -4.) * self.u,
                    c + vec2(0., 5.) * self.u,
                ],
                color,
                Stroke::NONE,
            ));
        } else {
            let g = galley(
                self.p,
                self.font,
                label,
                (20. * self.u, 700),
                color,
                r.width() * 0.85,
                1,
            );
            self.p.galley(r.center() - g.size() / 2., g, color);
        }
        self.hits.push(r);
    }
    fn cover(&mut self, photo: Photo, r: Rect, base: [u8; 3], alpha: f32) {
        if alpha < 0.001 {
            return;
        }
        if let Some((id, size)) = photo {
            let uv = crate::callout::cover(r.size(), size);
            self.p.add(
                egui::epaint::RectShape::filled(
                    r,
                    13. * self.u,
                    Color32::WHITE.gamma_multiply(alpha),
                )
                .with_texture(id, uv),
            );
        } else {
            let mut mesh = Mesh::default();
            let radii = 13. * self.u;
            let a = rgb(base).gamma_multiply(alpha);
            let b = rgb([
                base[0].saturating_add(30),
                base[1].saturating_add(12),
                base[2].saturating_add(32),
            ])
            .gamma_multiply(alpha);
            let color = |pt: Pos2| {
                egui::lerp(
                    egui::Rgba::from(a)..=egui::Rgba::from(b),
                    ((pt.x - r.left()) / r.width()).clamp(0., 1.),
                )
                .into()
            };
            mesh.colored_vertex(r.center(), color(r.center()));
            for (corner, (x, y)) in [(1., 1.), (-1., 1.), (-1., -1.), (1., -1.)]
                .into_iter()
                .enumerate()
            {
                let c =
                    r.center() + vec2(x * (r.width() / 2. - radii), y * (r.height() / 2. - radii));
                for k in 0..=5 {
                    let angle = (corner as f32 + k as f32 / 5.) * std::f32::consts::FRAC_PI_2;
                    let pt = c + egui::Vec2::angled(angle) * radii;
                    mesh.colored_vertex(pt, color(pt));
                }
            }
            for i in 1..=24 {
                mesh.add_triangle(0, i, i % 24 + 1);
            }
            self.p.add(Shape::mesh(mesh));
        }
        self.hits.push(r);
    }
    fn icons(&mut self, y: f32, color: Color32) {
        if color.a() == 0 {
            return;
        }
        let stroke = Stroke::new(2. * self.u, color);
        for i in 0..4 {
            let c = self.at(112. + 125. * i as f32, y);
            let point = |x, y| c + vec2(x, y) * self.u;
            match i {
                0 => {
                    for x in [-6., 0., 6.] {
                        self.p.line_segment([point(x, -7.), point(x, 7.)], stroke);
                    }
                }
                1 => {
                    self.p.rect_stroke(
                        Rect::from_min_max(point(-7., -3.), point(7., 8.)),
                        2. * self.u,
                        stroke,
                        StrokeKind::Inside,
                    );
                    self.p.add(Shape::line(
                        vec![
                            point(-4., -3.),
                            point(-3., -8.),
                            point(3., -8.),
                            point(4., -3.),
                        ],
                        stroke,
                    ));
                }
                2 => {
                    self.p.add(Shape::closed_line(
                        vec![
                            point(-6., -8.),
                            point(6., -8.),
                            point(6., 8.),
                            point(0., 4.),
                            point(-6., 8.),
                        ],
                        stroke,
                    ));
                }
                _ => {
                    self.p.add(Shape::closed_line(
                        vec![
                            point(0., 8.),
                            point(-8., 0.),
                            point(-7., -6.),
                            point(-3., -7.),
                            point(0., -4.),
                            point(3., -7.),
                            point(7., -6.),
                            point(8., 0.),
                        ],
                        stroke,
                    ));
                }
            }
            self.hits
                .push(Rect::from_center_size(c, vec2(18., 18.) * self.u));
        }
    }
}

// Animate the authored numeric token. Keeping its magnitude in the displayed
// units avoids jumping between a plain count and a K/M suffix during the reveal.
pub(super) fn authored_count(source: &str, phase: f32) -> Cow<'_, str> {
    if !phase.is_finite() || phase >= 1. {
        return Cow::Borrowed(source);
    }
    let trimmed = source.trim_start();
    let prefix = &source[..source.len() - trimmed.len()];
    let sign = trimmed
        .chars()
        .next()
        .filter(|c| matches!(c, '+' | '-' | '−'));
    let rest = &trimmed[sign.map_or(0, char::len_utf8)..];
    if !rest.starts_with(|c: char| c.is_ascii_digit()) {
        return Cow::Borrowed(source);
    }
    let mut end = 0;
    let mut chars = rest.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if c.is_ascii_digit()
            || (matches!(
                c,
                '.' | ',' | ' ' | '\u{00a0}' | '\u{202f}' | '\u{2009}' | '\''
            ) && chars.peek().is_some_and(|(_, next)| next.is_ascii_digit()))
        {
            end = i + c.len_utf8();
        } else {
            break;
        }
    }
    let (token, suffix) = rest.split_at(end);
    let floating = token.rfind(['.', ',']).and_then(|i| {
        let mark = token.as_bytes()[i] as char;
        let tail = &token[i + 1..];
        let left = &token[..i];
        let mut unit = suffix.trim_start().chars();
        let compact = unit
            .next()
            .is_some_and(|c| matches!(c, 'K' | 'k' | 'M' | 'm' | 'B' | 'b' | 'N' | 'n'))
            && unit.next().is_none_or(|c| !c.is_alphabetic());
        let different_mark = left.contains(if mark == '.' { ',' } else { '.' });
        let one_mark = !left.contains(mark);
        (tail.chars().all(|c| c.is_ascii_digit())
            && (different_mark || (one_mark && (tail.len() != 3 || left.len() > 3 || compact))))
            .then_some((i, mark))
    });
    let (whole, decimals, decimal_mark) =
        floating.map_or((token, "", '.'), |(i, c)| (&token[..i], &token[i + 1..], c));
    let grouping = whole.chars().find(|c| !c.is_ascii_digit());
    if let Some(grouping) = grouping {
        let mut groups = whole.split(grouping);
        let Some(first) = groups.next() else {
            return Cow::Borrowed(source);
        };
        if !(1..=3).contains(&first.len())
            || !first.chars().all(|c| c.is_ascii_digit())
            || groups.any(|group| group.len() != 3 || !group.chars().all(|c| c.is_ascii_digit()))
        {
            return Cow::Borrowed(source);
        }
    }
    let digits: String = whole
        .chars()
        .filter(char::is_ascii_digit)
        .chain(decimals.chars())
        .collect();
    if digits.len() > 15 || decimals.len() > 6 {
        return Cow::Borrowed(source);
    }
    let Ok(value) = digits.parse::<u64>() else {
        return Cow::Borrowed(source);
    };
    let fixed = (value as f64 * f64::from(phase.clamp(0., 1.))).round() as u64;
    let scale = 10u64.pow(decimals.len() as u32);
    let integer = (fixed / scale).to_string();
    let mut output = String::from(prefix);
    if let Some(sign) = sign {
        output.push(sign);
    }
    for (i, digit) in integer.chars().enumerate() {
        if let Some(mark) = grouping
            && i > 0
            && (integer.len() - i).is_multiple_of(3)
        {
            output.push(mark);
        }
        output.push(digit);
    }
    if !decimals.is_empty() {
        output.push(decimal_mark);
        use std::fmt::Write as _;
        let _ = write!(output, "{:0width$}", fixed % scale, width = decimals.len());
    }
    output.push_str(suffix);
    Cow::Owned(output)
}
