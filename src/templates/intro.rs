use super::{
    Scene, Variant,
    render::{card_font, smooth},
};
use crate::{callout::Photo, keyframes::TransformTracks, weather::unit};
use egui::{
    Color32, FontId, Galley, Mesh, Painter, Pos2, Rect, Shape, Stroke, TextureId, Ui, Vec2, pos2,
    vec2,
};
use serde::{Deserialize, Serialize};
use std::{ops::RangeInclusive, sync::Arc};

mod lines;

pub const POSITION: RangeInclusive<f32> = -1.0..=2.0;
pub const SIZE: RangeInclusive<f32> = 12.0..=250.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Style {
    #[default]
    GlassContour,
    SpectrumRelief,
    Fragments,
    Prism,
    Relief,
    Glitch,
    NeonSign,
    LightFlare,
    StandUp,
    GreyModel,
    Tumble,
    GlowingOutline,
    InkStrokes,
    Embers,
    PaperAssembly,
    HalftoneDissolve,
    GoldenOrbit,
    CoralRibbon,
    OneLine,
    Blueprint,
    LocationReveal,
    RiverFlow,
    LeafAndHome,
    GoldenKey,
    CityRise,
    HeritageArch,
}
impl Style {
    pub const LOGOS: [Self; 16] = [
        Self::GlassContour,
        Self::SpectrumRelief,
        Self::Fragments,
        Self::Prism,
        Self::Relief,
        Self::Glitch,
        Self::NeonSign,
        Self::LightFlare,
        Self::StandUp,
        Self::GreyModel,
        Self::Tumble,
        Self::GlowingOutline,
        Self::InkStrokes,
        Self::Embers,
        Self::PaperAssembly,
        Self::HalftoneDissolve,
    ];
    pub const LINES: [Self; 10] = [
        Self::GoldenOrbit,
        Self::CoralRibbon,
        Self::OneLine,
        Self::Blueprint,
        Self::LocationReveal,
        Self::RiverFlow,
        Self::LeafAndHome,
        Self::GoldenKey,
        Self::CityRise,
        Self::HeritageArch,
    ];
    pub fn is_line(self) -> bool {
        Self::LINES.contains(&self)
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::GlassContour => "Glass contour",
            Self::SpectrumRelief => "Spectrum relief",
            Self::Fragments => "Fragments",
            Self::Prism => "Prism",
            Self::Relief => "Relief",
            Self::Glitch => "Glitch",
            Self::NeonSign => "Neon sign",
            Self::LightFlare => "Light flare",
            Self::StandUp => "Stand up",
            Self::GreyModel => "Grey model",
            Self::Tumble => "Tumble",
            Self::GlowingOutline => "Glowing outline",
            Self::InkStrokes => "Ink strokes",
            Self::Embers => "Embers",
            Self::PaperAssembly => "Paper assembly",
            Self::HalftoneDissolve => "Halftone dissolve",
            Self::GoldenOrbit => "Golden orbit",
            Self::CoralRibbon => "Coral ribbon",
            Self::OneLine => "One line",
            Self::Blueprint => "Blueprint",
            Self::LocationReveal => "Location reveal",
            Self::RiverFlow => "River flow",
            Self::LeafAndHome => "Leaf & home",
            Self::GoldenKey => "Golden key",
            Self::CityRise => "City rise",
            Self::HeritageArch => "Heritage arch",
        }
    }
    pub fn duration(self) -> f32 {
        if self.is_line() { 6.5 } else { 5. }
    }
    fn accent(self) -> [u8; 3] {
        match self {
            Self::GlassContour => [125, 213, 249],
            Self::SpectrumRelief => [169, 113, 247],
            Self::Fragments => [112, 211, 183],
            Self::Prism => [117, 206, 251],
            Self::Relief => [232, 179, 115],
            Self::Glitch => [76, 241, 225],
            Self::NeonSign => [249, 80, 175],
            Self::LightFlare => [250, 215, 138],
            Self::StandUp => [138, 201, 240],
            Self::GreyModel => [164, 181, 199],
            Self::Tumble => [236, 128, 117],
            Self::GlowingOutline => [124, 241, 203],
            Self::InkStrokes => [112, 204, 225],
            Self::Embers => [255, 111, 58],
            Self::PaperAssembly => [240, 193, 144],
            Self::HalftoneDissolve => [148, 149, 249],
            Self::GoldenOrbit => [247, 193, 97],
            Self::CoralRibbon => [251, 131, 116],
            Self::OneLine => [213, 232, 242],
            Self::Blueprint => [95, 199, 255],
            Self::LocationReveal => [108, 223, 240],
            Self::RiverFlow => [107, 184, 250],
            Self::LeafAndHome => [154, 223, 129],
            Self::GoldenKey => [249, 205, 121],
            Self::CityRise => [173, 163, 255],
            Self::HeritageArch => [237, 160, 114],
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Backdrop {
    #[default]
    Transparent,
    Gradient,
    Solid,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Intro {
    pub style: Style,
    pub title: String,
    pub tagline: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub logo: Option<Arc<str>>,
    pub width: f32,
    pub tracks: TransformTracks,
    pub text_size: f32,
    pub text_y: f32,
    pub ink: [u8; 3],
    pub accent: [u8; 3],
    pub backdrop: Backdrop,
    pub solid: [u8; 3],
    pub speed: f32,
}
impl Default for Intro {
    fn default() -> Self {
        Self {
            style: Style::default(),
            title: "Harbour Atlas".into(),
            tagline: String::new(),
            logo: None,
            width: 100.,
            tracks: Default::default(),
            text_size: 1.,
            text_y: 0.,
            ink: [255; 3],
            accent: Style::default().accent(),
            backdrop: Backdrop::Transparent,
            solid: [18, 26, 43],
            speed: 1.,
        }
    }
}
impl Intro {
    pub fn new(style: Style) -> Self {
        Self {
            style,
            accent: style.accent(),
            ..Default::default()
        }
    }
    pub fn clean(&mut self) {
        self.tracks.rotation.normalize();
        for (track, range) in [
            (&mut self.tracks.x, POSITION),
            (&mut self.tracks.y, POSITION),
            (&mut self.tracks.size, SIZE),
        ] {
            track.normalize();
            track.keys.retain(|k| (0.0..=1.).contains(&k.time));
            for key in &mut track.keys {
                key.value = key.value.clamp(*range.start(), *range.end());
            }
        }
        for (v, min, max, default) in [
            (&mut self.width, *SIZE.start(), *SIZE.end(), 100.),
            (&mut self.text_size, 0.3, 2.8, 1.),
            (&mut self.text_y, -0.6, 0.6, 0.),
            (&mut self.speed, 0.2, 3., 1.),
        ] {
            *v = if v.is_finite() {
                v.clamp(min, max)
            } else {
                default
            };
        }
        super::clean_template_photo(&mut self.logo, 512, 2 * 1024 * 1024);
    }
    pub fn phase(&self, elapsed: f32, len: f32) -> f32 {
        (elapsed / len.max(0.001) * self.speed).clamp(0., 1.)
    }
    pub fn controls(&mut self, ui: &mut Ui, layer_id: u64) {
        let previous = self.style;
        egui::ComboBox::from_id_salt("intro-preset")
            .selected_text(self.style.label())
            .show_ui(ui, |ui| {
                for (label, styles) in [
                    ("Logo", Style::LOGOS.as_slice()),
                    ("Light-line", Style::LINES.as_slice()),
                ] {
                    ui.strong(label);
                    for &style in styles {
                        ui.selectable_value(&mut self.style, style, style.label());
                    }
                }
            });
        if previous != self.style && self.accent == previous.accent() {
            self.accent = self.style.accent();
        }
        if !self.style.is_line() {
            self.logo_controls(ui, layer_id);
        }
        super::editor::text(ui, "Project name", &mut self.title, false);
        super::editor::text(ui, "Tagline", &mut self.tagline, false);
        crate::theme::labeled(ui, "Text size", |ui| {
            ui.add(
                egui::Slider::new(&mut self.text_size, 0.3..=2.8)
                    .clamping(egui::SliderClamping::Edits)
                    .step_by(0.05)
                    .suffix("×"),
            )
        });
        crate::theme::labeled(ui, "Text vertical offset", |ui| {
            ui.add(
                egui::Slider::new(&mut self.text_y, -0.6..=0.6)
                    .clamping(egui::SliderClamping::Edits)
                    .step_by(0.01)
                    .custom_formatter(|value, _| format!("{:+}%", (value * 100.).round() as i32))
                    .custom_parser(|value| {
                        value
                            .trim_end_matches('%')
                            .trim()
                            .parse::<f64>()
                            .ok()
                            .map(|v| v / 100.)
                    }),
            )
        });
        let effect_label = if self.style.is_line() {
            "Line color"
        } else {
            "Effect color"
        };
        for (name, color) in [
            ("Text color", &mut self.ink),
            (effect_label, &mut self.accent),
        ] {
            ui.horizontal(|ui| {
                crate::theme::colour_button_srgb(ui, color);
                ui.label(name);
            });
        }
        let options = [
            (Backdrop::Transparent, "Transparent"),
            (Backdrop::Gradient, "Preset gradient"),
            (Backdrop::Solid, "Solid color"),
        ];
        crate::theme::pick(ui, "Backdrop", &mut self.backdrop, &options);
        if self.backdrop == Backdrop::Solid {
            crate::theme::labeled(ui, "Colour", |ui| {
                crate::theme::colour_button_srgb(ui, &mut self.solid)
            });
        }
        crate::theme::labeled(ui, "Speed", |ui| {
            ui.add(
                egui::Slider::new(&mut self.speed, 0.2..=3.)
                    .clamping(egui::SliderClamping::Edits)
                    .step_by(0.05)
                    .suffix("×"),
            )
        });
    }

    fn logo_controls(&mut self, ui: &mut Ui, layer_id: u64) {
        ui.horizontal_wrapped(|ui| {
            let id = ui.scope_id().with(("intro-logo", layer_id));
            let label = if self.logo.is_some() {
                "Replace logo…"
            } else {
                "Choose logo…"
            };
            if ui.button(label).clicked()
                && let Some(path) = rfd::FileDialog::new()
                    .add_filter("Image", &["png", "svg", "webp", "jpg", "jpeg"])
                    .pick_file()
            {
                match super::load_template_photo(&path, 512) {
                    Ok(photo) => {
                        self.logo = Some(photo);
                        ui.data_mut(|d| d.remove::<String>(id));
                    }
                    Err(err) => {
                        ui.data_mut(|d| d.insert_temp(id, err.to_string()));
                    }
                }
            }
            if self.logo.is_some() && ui.button("Remove logo").clicked() {
                self.logo = None;
            }
            if let Some(err) = ui.data(|d| d.get_temp::<String>(id)) {
                ui.colored_label(ui.visuals().error_fg_color, err);
            }
        });
    }

    pub fn paint(
        &self,
        p: &Painter,
        frame: Rect,
        pos: [f32; 2],
        elapsed: f32,
        len: f32,
        asset: (Photo, Option<TextureId>),
    ) -> Vec<Rect> {
        let p = p.with_clip_rect(frame);
        let phase = self.phase(elapsed, len);
        let clock = (elapsed / len.max(0.001)).clamp(0., 1.);
        let [x, y] = [
            self.tracks.x.sample(clock, pos[0]),
            self.tracks.y.sample(clock, pos[1]),
        ];
        let center = frame.lerp_inside([x, y]);
        let u = frame.width().min(frame.height() * 16. / 9.)
            * self.tracks.size.sample(clock, self.width)
            / 100.
            / 960.;
        let stage = Rect::from_center_size(center, vec2(960., 540.) * u);
        let accent = rgb(self.accent);
        let mut hit = Vec::new();
        match self.backdrop {
            Backdrop::Transparent => {}
            Backdrop::Gradient => {
                let mut mesh = Mesh::default();
                let tint = |t| {
                    egui::lerp(
                        egui::Rgba::from(Color32::from_rgb(8, 13, 25))..=egui::Rgba::from(accent),
                        t,
                    )
                    .into()
                };
                for (pt, t) in [
                    (frame.left_top(), 0.19),
                    (frame.right_top(), 0.05),
                    (frame.right_bottom(), 0.23),
                    (frame.left_bottom(), 0.43),
                ] {
                    mesh.colored_vertex(pt, tint(t));
                }
                mesh.indices.extend([0, 1, 2, 0, 2, 3]);
                p.add(Shape::mesh(mesh));
                hit.push(frame);
            }
            Backdrop::Solid => {
                p.rect_filled(frame, 0., rgb(self.solid));
                hit.push(frame);
            }
        }
        let box_ = Rect::from_center_size(stage.lerp_inside([0.5, 0.39]), vec2(522., 228.) * u);
        let text = |s: &str, size: f32, weight: u16, max: f32, color: Color32| {
            let line: String = s
                .chars()
                .take(600)
                .collect::<String>()
                .replace(['\r', '\n'], " ");
            let font = card_font(&p, "Arial", weight);
            let galley = p.layout_no_wrap(line, size_font(size * u, font.clone()), color);
            if galley.size().x <= max {
                return galley;
            }
            p.layout_no_wrap(
                galley.job.text.clone(),
                size_font(size * u * max / galley.size().x, font),
                color,
            )
        };
        if self.style.is_line() {
            hit.extend(lines::paint(
                &p,
                box_.center(),
                u,
                phase,
                accent,
                self.style,
            ));
        } else {
            let placeholder = text("LOGO", 88., 700, box_.width() * 0.83, Color32::WHITE);
            let logo = Logo::new(&p, box_, asset, placeholder);
            let visual_t = smooth(phase / 0.67);
            let alpha = smooth(phase / 0.11);
            self.effect(&logo, visual_t, phase, alpha, accent, u);
            if alpha > 0.001 {
                hit.push(logo.base.expand(14. * u));
            }
        }
        let text_start = if self.style.is_line() { 0.39 } else { 0.32 };
        let text_alpha = smooth((phase - text_start) / 0.34);
        let rise = (1. - text_alpha) * 19. * u;
        let ink = rgb(self.ink).gamma_multiply(text_alpha);
        let title_y = stage.top() + (391. - self.text_y * 540.) * u + rise;
        let mut y = title_y;
        for (s, size, weight) in [(&self.title, 55., 700), (&self.tagline, 25., 400)] {
            if s.trim().is_empty() || ink.a() == 0 {
                continue;
            }
            let g = text(s, size * self.text_size, weight, stage.width() * 0.88, ink);
            let pt = pos2(center.x - g.size().x / 2., y);
            hit.push(Rect::from_min_size(pt, g.size()));
            y += g.size().y + 10. * u;
            p.galley(pt, g, ink);
        }
        hit.into_iter()
            .map(|r| r.intersect(frame))
            .filter(Rect::is_positive)
            .collect()
    }

    fn effect(&self, logo: &Logo, t: f32, phase: f32, alpha: f32, accent: Color32, u: f32) {
        if alpha < 0.001 {
            return;
        }
        let lose = 1. - t;
        let centered = logo.base;
        let ink = Color32::WHITE;
        let full = |rect, rotation, opacity| logo.draw(rect, UV, rotation, ink, opacity, false);
        let ghost = |rect: Rect, color: Color32, opacity: f32| {
            logo.draw(rect, UV, 0., color, opacity, true)
        };
        match self.style {
            Style::GlassContour => {
                let box_ =
                    Rect::from_center_size(centered.center(), centered.size() * (0.78 + 0.22 * t));
                for (x, y) in [(-4., -2.), (4., -2.), (-4., 2.), (4., 2.)] {
                    ghost(
                        box_.translate(vec2(x, y) * u),
                        accent,
                        alpha * (0.42 * lose),
                    );
                }
                full(box_, 0., alpha * (0.24 + 0.76 * t));
                let sweep = Rect::from_min_max(
                    pos2(box_.left(), box_.top()),
                    pos2(box_.right(), box_.top() + box_.height() * t),
                );
                logo.draw_cut(box_, sweep, accent, alpha * lose * 0.38);
            }
            Style::SpectrumRelief => {
                let box_ = centered.translate(vec2(-50., 31.) * u * lose);
                for (i, rgb) in [
                    [236, 91, 235],
                    [83, 95, 247],
                    [58, 211, 248],
                    [240, 188, 111],
                ]
                .into_iter()
                .enumerate()
                {
                    let drop = (i + 1) as f32 * 8. * u * lose;
                    ghost(
                        box_.translate(vec2(drop, drop * 0.7)),
                        Color32::from_rgb(rgb[0], rgb[1], rgb[2]),
                        alpha * 0.58 * lose,
                    );
                }
                full(box_, 0., alpha * (0.48 + t * 0.52));
            }
            Style::Fragments => logo.tiles(t, alpha, u, TileMotion::Fragments),
            Style::Prism => {
                for (x, y, color) in [
                    (-29., 18., Color32::from_rgb(109, 217, 250)),
                    (24., 17., Color32::from_rgb(248, 115, 209)),
                    (0., -27., Color32::from_rgb(144, 120, 248)),
                ] {
                    ghost(
                        centered.translate(vec2(x, y) * u * lose),
                        color,
                        alpha * 0.71 * lose,
                    );
                }
                full(centered, 0., alpha * (0.36 + 0.64 * t));
                logo.streaks(phase, accent, u, 0.6 * lose, 3);
            }
            Style::Relief => {
                for step in (1..=9).rev() {
                    let d = step as f32 * 3.5 * u * lose;
                    ghost(
                        centered.translate(vec2(d, d * 0.82)),
                        accent,
                        alpha * lose * 0.44,
                    );
                }
                full(centered, 0., alpha);
            }
            Style::Glitch => {
                for row in 0..9 {
                    let v = row as f32 / 9.;
                    let uv = Rect::from_min_max(pos2(0., v), pos2(1., v + 1. / 9.));
                    let r = map_rect(centered, uv);
                    let key = (phase * 37.).floor() as usize + row * 29;
                    let bend = (unit(502, key, 2) as f32 - 0.5) * 89. * u * lose;
                    logo.draw(
                        r.translate(vec2(bend - 6. * u * lose, 0.)),
                        uv,
                        0.,
                        Color32::from_rgb(255, 54, 113),
                        alpha * lose * 0.6,
                        false,
                    );
                    logo.draw(r.translate(vec2(bend, 0.)), uv, 0., ink, alpha, false);
                }
            }
            Style::NeonSign => {
                let flicker = if phase < 0.37 && (phase * 31.).fract() < 0.23 {
                    0.32
                } else {
                    1.
                };
                logo.halo(accent, alpha * flicker * (0.83 * lose), 11. * u * lose, 10);
                full(centered, 0., alpha * (0.39 * flicker + 0.61 * t));
            }
            Style::LightFlare => {
                full(centered, 0., alpha * (0.33 + 0.67 * t));
                logo.streaks(phase, accent, u, alpha * lose, 5);
                let x = centered.left() + t * centered.width();
                let light = Rect::from_min_max(
                    pos2(x - 17. * u, centered.top()),
                    pos2(x + 17. * u, centered.bottom()),
                );
                logo.draw_cut(centered, light, ink, alpha * lose * 0.65);
            }
            Style::StandUp => {
                let box_ = Rect::from_min_max(
                    pos2(
                        centered.left(),
                        centered.bottom() - centered.height() * (0.07 + 0.93 * t),
                    ),
                    centered.right_bottom(),
                );
                ghost(
                    box_.translate(vec2(10., 16.) * u * lose),
                    Color32::BLACK,
                    alpha * lose * 0.71,
                );
                full(box_, 0., alpha);
            }
            Style::GreyModel => {
                for i in (1..=8).rev() {
                    let d = i as f32 * 2.5 * u * lose;
                    ghost(
                        centered.translate(vec2(-d, d * 0.76)),
                        Color32::from_gray(160 - i * 9),
                        alpha * lose * 0.87,
                    );
                }
                ghost(centered, Color32::from_gray(193), alpha * lose);
                full(centered, -0.22 * lose, alpha * t);
            }
            Style::Tumble => {
                let angle = lose * std::f32::consts::TAU;
                let box_ = Rect::from_center_size(
                    centered.center() + vec2(-120., -36.) * u * lose,
                    centered.size()
                        * vec2(1., (angle * 0.65).cos().abs().max(0.10))
                        * (0.65 + 0.35 * t),
                );
                full(box_, angle, alpha);
            }
            Style::GlowingOutline => {
                logo.halo(accent, alpha * lose * 0.70, 8. * u * lose, 12);
                full(centered, 0., alpha * (0.48 + 0.52 * t));
                let corners = [
                    centered.left_bottom(),
                    centered.left_top(),
                    centered.right_top(),
                    centered.right_bottom(),
                ];
                for i in 0..3 {
                    let progress = (phase * 4. - i as f32 * 0.47).clamp(0., 1.);
                    logo.p.line_segment(
                        [corners[i], corners[i].lerp(corners[i + 1], progress)],
                        Stroke::new(2. * u, accent.gamma_multiply(0.7 * alpha * lose)),
                    );
                }
            }
            Style::InkStrokes => logo.tiles(t, alpha, u, TileMotion::Ink),
            Style::Embers => {
                full(centered, 0., alpha * (0.48 + 0.52 * t));
                for i in 0..68 {
                    let drift = vec2(
                        (unit(741, i, 3) as f32 - 0.5) * 175.,
                        -48. - unit(741, i, 2) as f32 * 191.,
                    ) * u;
                    let base =
                        centered.lerp_inside([unit(741, i, 0) as f32, unit(741, i, 1) as f32]);
                    let energy = (t * 9. + unit(741, i, 5) as f32 * 3.).sin().abs();
                    logo.p.circle_filled(
                        base + drift * t,
                        (1. + unit(741, i, 4) as f32 * 3.) * u,
                        accent.gamma_multiply(energy * alpha * lose),
                    );
                }
            }
            Style::PaperAssembly => logo.tiles(t, alpha, u, TileMotion::Paper),
            Style::HalftoneDissolve => logo.tiles(t, alpha, u, TileMotion::Halftone),
            _ => unreachable!("line styles use their own artwork"),
        }
    }
}

const UV: Rect = Rect {
    min: Pos2::ZERO,
    max: pos2(1., 1.),
};
fn rgb([r, g, b]: [u8; 3]) -> Color32 {
    Color32::from_rgb(r, g, b)
}
fn size_font(px: f32, family: egui::FontFamily) -> FontId {
    FontId::new(px.max(1.), family)
}
fn map_rect(r: Rect, uv: Rect) -> Rect {
    Rect::from_min_max(
        r.lerp_inside(uv.min.to_vec2()),
        r.lerp_inside(uv.max.to_vec2()),
    )
}

struct Logo<'a> {
    p: &'a Painter,
    source: Photo,
    mask: Option<TextureId>,
    base: Rect,
    placeholder: Arc<Galley>,
}
impl<'a> Logo<'a> {
    fn new(
        p: &'a Painter,
        box_: Rect,
        (source, mask): (Photo, Option<TextureId>),
        placeholder: Arc<Galley>,
    ) -> Self {
        let size = source.map_or(placeholder.size(), |(_, size)| size);
        let ratio = (box_.width() / size.x.max(1.)).min(box_.height() / size.y.max(1.));
        Self {
            p,
            source,
            mask,
            base: Rect::from_center_size(box_.center(), size * ratio),
            placeholder,
        }
    }
    fn draw(&self, r: Rect, uv: Rect, angle: f32, color: Color32, opacity: f32, mask: bool) {
        if opacity < 0.001 || !r.is_positive() {
            return;
        }
        let color = color.gamma_multiply(opacity);
        if let Some((source, _)) = self.source {
            if mask && self.mask.is_none() {
                let corners = transform_corners(r, angle);
                self.p
                    .add(Shape::convex_polygon(corners.to_vec(), color, Stroke::NONE));
            } else {
                let mut mesh = Mesh::with_texture(if mask {
                    self.mask.unwrap_or(source)
                } else {
                    source
                });
                for (pos, uv) in transform_corners(r, angle).into_iter().zip([
                    uv.left_top(),
                    uv.right_top(),
                    uv.right_bottom(),
                    uv.left_bottom(),
                ]) {
                    mesh.vertices.push(egui::epaint::Vertex { pos, uv, color });
                }
                mesh.indices.extend([0, 1, 2, 0, 2, 3]);
                self.p.add(Shape::mesh(mesh));
            }
        } else {
            let full = Rect::from_min_size(
                r.min - uv.min.to_vec2() * r.size() / uv.size(),
                r.size() / uv.size(),
            );
            let scale = full.width() / self.base.width().max(1.);
            let font = self
                .placeholder
                .job
                .sections
                .first()
                .map_or(egui::FontFamily::Proportional, |s| {
                    s.format.font_id.family.clone()
                });
            let galley = self.p.layout_no_wrap(
                "LOGO".into(),
                size_font(self.placeholder.size().y * scale * 0.78, font),
                color,
            );
            let clip = self.p.with_clip_rect(r);
            let first = self.p.add(Shape::Noop);
            clip.galley(full.center() - galley.size() / 2., galley, color);
            if angle.abs() > 0.001 {
                let jx = Vec2::angled(angle);
                crate::scene::map_shapes(self.p, first, r.center(), jx, vec2(-jx.y, jx.x), true);
            }
        }
    }
    fn draw_cut(&self, full: Rect, cut: Rect, color: Color32, alpha: f32) {
        let local = cut.intersect(full);
        if !local.is_positive() {
            return;
        }
        let uv = Rect::from_min_max(
            ((local.min - full.min) / full.size()).to_pos2(),
            ((local.max - full.min) / full.size()).to_pos2(),
        );
        self.draw(local, uv, 0., color, alpha, true);
    }
    fn halo(&self, color: Color32, alpha: f32, r: f32, steps: usize) {
        for i in 0..steps {
            let angle = i as f32 / steps as f32 * std::f32::consts::TAU;
            self.draw(
                self.base.translate(Vec2::angled(angle) * r),
                UV,
                0.,
                color,
                alpha / steps as f32 * 2.,
                true,
            );
        }
    }
    fn streaks(&self, phase: f32, color: Color32, u: f32, alpha: f32, count: usize) {
        if alpha < 0.001 {
            return;
        }
        let center = self.base.center() + vec2((phase - 0.34) * 610., 0.) * u;
        for i in 0..count {
            let y = (i as f32 - (count as f32 - 1.) / 2.) * 7.;
            let span = (185. - y.abs() * 3.) * u;
            self.p.line_segment(
                [center + vec2(-span, y * u), center + vec2(span, y * u)],
                Stroke::new(
                    (4. - y.abs() * 0.13).max(1.0) * u,
                    color.gamma_multiply(alpha / (1. + i as f32 * 0.50)),
                ),
            );
        }
    }
    fn dot(&self, r: Rect, uv: Rect, alpha: f32) {
        let Some((id, _)) = self.source else {
            return;
        };
        if !r.is_positive() || alpha < 0.001 {
            return;
        }
        let color = Color32::WHITE.gamma_multiply(alpha);
        let mut mesh = Mesh::with_texture(id);
        mesh.vertices.push(egui::epaint::Vertex {
            pos: r.center(),
            uv: uv.center(),
            color,
        });
        for point in 0..12 {
            let direction = Vec2::angled(point as f32 / 12. * std::f32::consts::TAU);
            mesh.vertices.push(egui::epaint::Vertex {
                pos: r.center() + direction * r.size() * 0.5,
                uv: uv.center() + direction * uv.size() * 0.5,
                color,
            });
            mesh.add_triangle(0, point + 1, (point + 1) % 12 + 1);
        }
        self.p.add(Shape::mesh(mesh));
    }

    fn tiles(&self, t: f32, alpha: f32, u: f32, style: TileMotion) {
        if t >= 0.999 {
            self.draw(self.base, UV, 0., Color32::WHITE, alpha, false);
            return;
        }
        if matches!(style, TileMotion::Halftone) && self.source.is_none() {
            self.draw(self.base, UV, 0., Color32::WHITE, alpha * t, false);
            for col in 0..18 {
                for row in 0..7 {
                    let sample = unit(37, row * 18 + col, 0) as f32;
                    let pt = self
                        .base
                        .lerp_inside([(col as f32 + 0.5) / 18., (row as f32 + 0.5) / 7.]);
                    let light = alpha * (1. - t) * sample;
                    self.p.circle_filled(
                        pt,
                        (1. + 2.8 * t) * u,
                        Color32::WHITE.gamma_multiply(light),
                    );
                }
            }
            return;
        }
        let (columns, rows) = match style {
            TileMotion::Fragments => (6, 4),
            TileMotion::Ink => (1, 10),
            TileMotion::Paper => (5, 3),
            TileMotion::Halftone => (18, 12),
        };
        for row in 0..rows {
            for col in 0..columns {
                let index = row * columns + col;
                let random = |channel| unit(914, index, channel) as f32;
                let uv = Rect::from_min_max(
                    pos2(col as f32 / columns as f32, row as f32 / rows as f32),
                    pos2(
                        (col + 1) as f32 / columns as f32,
                        (row + 1) as f32 / rows as f32,
                    ),
                );
                let r = map_rect(self.base, uv);
                let progress = smooth((t - random(0) * 0.32) / 0.68);
                let lose = 1. - progress;
                match style {
                    TileMotion::Fragments => {
                        let delta =
                            vec2((random(1) - 0.5) * 370., (random(2) - 0.5) * 263.) * u * lose;
                        let spun = Rect::from_center_size(
                            r.center() + delta,
                            r.size() * (0.55 + 0.45 * progress),
                        );
                        self.draw(
                            spun,
                            uv,
                            (random(3) - 0.5) * 4. * lose,
                            Color32::WHITE,
                            alpha * (0.52 + 0.48 * progress),
                            false,
                        );
                    }
                    TileMotion::Ink => {
                        let tip = if row % 2 == 0 {
                            (r.left(), r.left() + r.width() * progress)
                        } else {
                            (r.right() - r.width() * progress, r.right())
                        };
                        let strip =
                            Rect::from_min_max(pos2(tip.0, r.top()), pos2(tip.1, r.bottom()));
                        let uv_x = (strip.left() - r.left()) / r.width() * uv.width();
                        let part = Rect::from_min_size(
                            pos2(uv.left() + uv_x, uv.top()),
                            vec2(uv.width() * progress, uv.height()),
                        );
                        self.draw(strip, part, 0., Color32::WHITE, alpha, false);
                    }
                    TileMotion::Paper => {
                        let fold = Rect::from_center_size(
                            r.center()
                                + vec2((random(1) - 0.5) * 70., (random(2) - 0.5) * 32.) * u * lose,
                            r.size()
                                * vec2(
                                    1.,
                                    (progress * std::f32::consts::FRAC_PI_2).sin().max(0.07),
                                ),
                        );
                        self.draw(
                            fold,
                            uv,
                            (random(3) - 0.5) * 1.9 * lose,
                            Color32::from_gray((156. + 99. * progress) as u8),
                            alpha * progress,
                            false,
                        );
                    }
                    TileMotion::Halftone => {
                        let r = Rect::from_center_size(r.center(), r.size() * progress);
                        let source = Rect::from_center_size(uv.center(), uv.size() * progress);
                        self.dot(r, source, alpha * progress);
                    }
                }
            }
        }
    }
}
#[derive(Clone, Copy)]
enum TileMotion {
    Fragments,
    Ink,
    Paper,
    Halftone,
}

fn transform_corners(r: Rect, angle: f32) -> [Pos2; 4] {
    let right = Vec2::angled(angle);
    let down = vec2(-right.y, right.x);
    [
        r.left_top(),
        r.right_top(),
        r.right_bottom(),
        r.left_bottom(),
    ]
    .map(|point| {
        let d = point - r.center();
        r.center() + right * d.x + down * d.y
    })
}

/// Intro templates as an animated card gallery (the Templates drawer's Intros tab); a click returns the intro to add.
pub fn gallery_body(ui: &mut egui::Ui) -> Option<Scene> {
    let id = egui::Id::unique("intro_gallery");
    let mut filter = crate::gallery::Filter::load(ui.ctx(), id);
    let now = ui.input(|i| i.time) as f32;
    let mut picked = None;
    (|| {
        let changed =
            crate::gallery::header(ui, &mut filter, "Search intros", &["Logo", "Light-line"]);
        let styles: Vec<Style> = Style::LOGOS
            .into_iter()
            .chain(Style::LINES)
            .filter(|s| filter.category.is_none_or(|c| (c == 1) == s.is_line()))
            .filter(|s| crate::gallery::matches(&filter.query, s.label(), "", ""))
            .collect();
        if styles.is_empty() {
            crate::gallery::no_matches(ui, &mut filter);
            return;
        }
        let card = |s: &Style| crate::gallery::Card {
            name: s.label(),
            selected: false,
            enabled: true,
            favorite: None,
        };
        picked = crate::gallery::grid(
            ui,
            "intro_grid",
            changed,
            &styles,
            |s| card(s),
            |painter, stage, s| {
                let intro = Intro::new(*s);
                painter.rect_filled(stage, 0., Color32::from_rgb(21, 28, 41));
                let t = now.rem_euclid(intro.style.duration() + 0.7);
                intro.paint(
                    painter,
                    stage,
                    [0.5, 0.5],
                    t,
                    intro.style.duration(),
                    (None, None),
                );
            },
        )
        .map(|i| styles[i]);
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(33));
    })();
    filter.store(ui.ctx(), id);
    picked.map(|style| Scene {
        variant: Variant::Intro,
        intro: Some(Intro::new(style)),
        ..Default::default()
    })
}
