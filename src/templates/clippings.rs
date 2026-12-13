use crate::keyframes::TransformTracks;
use egui::{Color32, FontId, Galley, Painter, Pos2, Rect, Stroke, Ui, pos2, vec2};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Language {
    #[default]
    English,
    #[serde(alias = "Vietnamese")]
    Thai,
}
impl Language {
    pub const ALL: [Self; 2] = [Self::English, Self::Thai];

    pub fn label(self) -> &'static str {
        match self {
            Self::English => "English newspaper montage",
            Self::Thai => "Thai newspaper montage",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Clippings {
    pub language: Language,
    pub keyword: String,
    pub headline: String,
    pub masthead: String,
    pub section: String,
    pub deck: String,
    pub author: String,
    pub page: String,
    pub body: String,
    pub body_font: String,
    pub headline_font: String,
    pub ink: [u8; 3],
    pub highlight: [u8; 4],
    pub page_size: f32,
    pub scene_size: f32,
    pub tracks: TransformTracks,
    pub interval: f32,
    pub pin: bool,
    pub blur: bool,
    pub blur_opacity: f32,
    pub sharp_width: f32,
    pub fade: bool,
}

impl Default for Clippings {
    fn default() -> Self {
        Self {
            language: Language::English,
            keyword: "Yangon River crossing".into(),
            headline: "Yangon River crossing by ferry".into(),
            masthead: "YANGON WATERFRONT".into(),
            section: "LOCAL NEWS".into(),
            deck: "From the downtown ferry pier to Dala on the opposite bank.".into(),
            author: "Travel desk".into(),
            page: "18".into(),
            body: "The ferry leaves the downtown pier and crosses the Yangon River. Passengers gather by the landing as the boat approaches Dala.".into(),
            body_font: "Lora".into(),
            headline_font: "Merriweather".into(),
            ink: [35, 29, 20],
            highlight: [255, 214, 61, 199],
            page_size: 1.,
            scene_size: 100.,
            tracks: Default::default(),
            interval: 0.12,
            pin: true,
            blur: true,
            blur_opacity: 0.6,
            sharp_width: 0.5,
            fade: true,
        }
    }
}

impl Clippings {
    pub fn new(language: Language) -> Self {
        match language {
            Language::English => Self::default(),
            Language::Thai => Self {
                language,
                keyword: "เรือข้ามฟาก".into(),
                headline: "ข้ามแม่น้ำเจ้าพระยาด้วยเรือข้ามฟาก".into(),
                masthead: "ข่าวริมแม่น้ำ".into(),
                section: "ชุมชน".into(),
                deck: "จากท่าเตียนไปวัดอรุณ".into(),
                author: "กองบรรณาธิการ".into(),
                body: "ผู้โดยสารรอเรือที่ท่าเตียน เรือข้ามแม่น้ำเจ้าพระยาไปยังท่าวัดอรุณฝั่งธนบุรี".into(),
                ..Self::default()
            },
        }
    }

    pub fn clean(&mut self) {
        super::clean_placement(&mut self.tracks, &mut self.scene_size, 100.);
        for (value, range, default) in [
            (&mut self.page_size, 0.55..=1.65, 1.),
            (&mut self.interval, 0.04..=2., 0.12),
            (&mut self.blur_opacity, 0.0..=1., 0.6),
            (&mut self.sharp_width, 0.1..=1., 0.5),
        ] {
            *value = if value.is_finite() {
                value.clamp(*range.start(), *range.end())
            } else {
                default
            };
        }
    }

    pub fn controls(&mut self, ui: &mut Ui, fonts: &[String]) {
        let mut language = self.language;
        let options = Language::ALL.map(|language| (language, language.label()));
        if crate::theme::pick(ui, "Language", &mut language, &options) {
            let from = Self::new(self.language);
            let to = Self::new(language);
            for (field, old, new) in [
                (&mut self.keyword, from.keyword, to.keyword),
                (&mut self.headline, from.headline, to.headline),
                (&mut self.masthead, from.masthead, to.masthead),
                (&mut self.section, from.section, to.section),
                (&mut self.deck, from.deck, to.deck),
                (&mut self.author, from.author, to.author),
                (&mut self.body, from.body, to.body),
            ] {
                if *field == old {
                    *field = new;
                }
            }
            self.language = language;
        }
        for (label, s, multi) in [
            ("Highlighted phrase", &mut self.keyword, false),
            ("First headline", &mut self.headline, false),
            ("Masthead", &mut self.masthead, false),
            ("Section", &mut self.section, false),
            ("Deck", &mut self.deck, false),
            ("Author", &mut self.author, false),
            ("Page number", &mut self.page, false),
            ("Body", &mut self.body, true),
        ] {
            super::editor::text(ui, label, s, multi);
        }
        for (label, font) in [
            ("Body font", &mut self.body_font),
            ("Headline font", &mut self.headline_font),
        ] {
            ui.push_id(label, |ui| {
                crate::inspector::font_row(ui, label, font, fonts);
            });
        }
        ui.collapsing("Colors", |ui| {
            ui.horizontal(|ui| {
                crate::theme::colour_button_srgb(ui, &mut self.ink);
                ui.label("Text");
            });
            ui.horizontal(|ui| {
                crate::theme::colour_button_srgba_unmultiplied(ui, &mut self.highlight);
                ui.label("Highlighter");
            });
            let mut rgb = [self.highlight[0], self.highlight[1], self.highlight[2]];
            super::editor::swatches(ui, &mut rgb);
            self.highlight[..3].copy_from_slice(&rgb);
        });
        ui.collapsing("Motion", |ui| {
            crate::theme::labeled(ui, "Page size", |ui| {
                ui.add(egui::Slider::new(&mut self.page_size, 0.55..=1.65).step_by(0.05))
            });
            crate::theme::labeled(ui, "Seconds per clipping", |ui| {
                ui.add(
                    egui::Slider::new(&mut self.interval, 0.04..=2.)
                        .step_by(0.01)
                        .suffix(" s"),
                )
            });
            ui.checkbox(&mut self.pin, "Pin the phrase to one spot");
            ui.checkbox(&mut self.blur, "Blur the surroundings");
            ui.add_enabled_ui(self.blur, |ui| {
                crate::theme::labeled(ui, "Blur opacity", |ui| {
                    ui.add(egui::Slider::new(&mut self.blur_opacity, 0.0..=1.).step_by(0.05))
                });
                crate::theme::labeled(ui, "Sharp area width", |ui| {
                    ui.add(egui::Slider::new(&mut self.sharp_width, 0.1..=1.).step_by(0.05))
                });
            });
            ui.checkbox(&mut self.fade, "Fade out at the end");
        });
    }

    pub fn page_index(&self, elapsed: f32) -> usize {
        (elapsed.max(0.) / self.interval.clamp(0.04, 2.)).floor() as usize
    }

    pub fn headline_for(&self, index: usize) -> String {
        if index == 0 && !self.headline.trim().is_empty() {
            return self.headline.chars().take(420).collect();
        }
        let keyword: String = self.keyword.trim().chars().take(160).collect();
        let keyword = if keyword.is_empty() {
            match self.language {
                Language::English => "the waterfront",
                Language::Thai => "ริมแม่น้ำ",
            }
        } else {
            &keyword
        };
        let (before, after) = match self.language {
            Language::English => [
                ("Work begins on ", ""),
                ("What ", " means for the city"),
                ("A closer look at ", ""),
                ("Plans advance for ", ""),
                ("The people behind ", ""),
                ("Around town: ", ""),
                ("How ", " took shape"),
                ("A new chapter for ", ""),
            ],
            Language::Thai => [
                ("เริ่มเดินทางกับ ", ""),
                ("เรื่องราวของ ", ""),
                ("ทำความรู้จัก ", ""),
                ("แผนเดินทางด้วย ", ""),
                ("ผู้คนเบื้องหลัง ", ""),
                ("ข่าวท้องถิ่น ", ""),
                ("มองใกล้ ๆ ที่ ", ""),
                ("เส้นทางใหม่ของ ", ""),
            ],
        }[index % 8];
        format!("{before}{keyword}{after}")
    }

    pub fn paint(&self, p: &Painter, frame: Rect, pos: [f32; 2], elapsed: f32, len: f32) -> Rect {
        let phase = (elapsed / len.max(0.001)).clamp(0., 1.);
        let opacity = if self.fade {
            1. - super::render::smooth((phase - 0.86) / 0.14)
        } else {
            1.
        };
        if opacity < 0.001 {
            return Rect::NOTHING;
        }
        let center = frame.lerp_inside([
            self.tracks.x.sample(phase, pos[0]),
            self.tracks.y.sample(phase, pos[1]),
        ]);
        let scene = Rect::from_center_size(
            center,
            frame.size()
                * self
                    .tracks
                    .size
                    .sample(phase, self.scene_size)
                    .clamp(12., 100.)
                / 100.,
        );
        let mut painter = p.with_clip_rect(frame.intersect(scene));
        painter.multiply_opacity(opacity);
        let index = self.page_index(elapsed);
        let style = PAGES[index % PAGES.len()];
        let page = Rect::from_center_size(
            center + scene.size() * vec2(style.shift, 0.),
            scene.size() * vec2(style.width, style.height) * self.page_size,
        );
        let u = (page.width() / 600.).min(page.height() / 375.).max(0.01);
        let paper = rgb(style.paper);
        let ink = rgb(self.ink);
        let accent = rgb(style.accent);
        let [r, g, b, a] = self.highlight;
        let highlighter = Color32::from_rgba_unmultiplied(r, g, b, a);
        painter.rect_filled(scene, 0., Color32::from_rgb(26, 29, 31));
        painter.rect_filled(
            page.translate(vec2(2., 4.) * u),
            style.radius * u,
            Color32::from_black_alpha(130),
        );
        painter.rect_filled(page, style.radius * u, paper);
        let p = painter.with_clip_rect(page);
        let at = |x, y| page.lerp_inside(vec2(x, y));
        let area =
            |x, y, width, height| Rect::from_min_size(at(x, y), page.size() * vec2(width, height));
        let trim = accent.gamma_multiply(0.32);
        match index % PAGES.len() {
            0 => {
                p.rect_stroke(
                    page.shrink(6. * u),
                    0.,
                    Stroke::new(0.8 * u, trim),
                    egui::StrokeKind::Inside,
                );
            }
            1 => {
                for offset in [0.0, 0.025, 0.05] {
                    p.circle_filled(
                        at(0.83 + offset, 0.095),
                        3.5 * u,
                        Color32::from_white_alpha(175),
                    );
                }
            }
            2 => {
                p.circle_filled(at(0.88, 0.107), 15. * u, trim);
                p.circle_filled(at(0.88, 0.101), 5. * u, accent);
                p.rect_filled(area(0.855, 0.119, 0.05, 0.02), 3. * u, accent);
            }
            3 => {
                p.rect_stroke(
                    page.shrink(12. * u),
                    0.,
                    Stroke::new(1.4 * u, trim),
                    egui::StrokeKind::Inside,
                );
                for x in [0.26, 0.74] {
                    p.line_segment(
                        [at(x, 0.005), at(x, 0.995)],
                        Stroke::new(1.3 * u, trim.gamma_multiply(0.37)),
                    );
                }
            }
            4 => {
                p.rect_filled(area(0., 0.185, 0.025, 0.815), 0., accent);
                p.rect_filled(area(0.76, 0.78, 0.24, 0.22), 0., trim.gamma_multiply(0.5));
            }
            5 => {
                p.circle_filled(at(0.88, 0.105), 11. * u, trim);
                p.line_segment(
                    [at(0.73, 0.105), at(0.84, 0.105)],
                    Stroke::new(2. * u, trim),
                );
            }
            6 => {
                for x in [0.275, 0.5, 0.725] {
                    p.line_segment([at(x, 0.73), at(x, 0.96)], Stroke::new(u, trim));
                }
                p.line_segment([at(0.055, 0.198), at(0.945, 0.198)], Stroke::new(u, trim));
            }
            _ => {
                p.rect_filled(area(0.05, 0.87, 0.9, 0.015), 0., trim);
                p.rect_filled(area(0.05, 0.91, 0.9, 0.009), 0., trim);
            }
        }
        let head: String = self.headline_for(index).replace(['\n', '\r'], " ");
        let keyword: String = self.keyword.trim().chars().take(160).collect();
        let keyword = phrase_in(&head, &keyword).unwrap_or("");

        let layout = |text: &str, size: f32, kind: &str, weight, limit: f32, rows| {
            let mut job = egui::text::LayoutJob::simple(
                text.into(),
                FontId::new(
                    (size * u).max(1.),
                    if weight == 700
                        && !p.fonts(|f| {
                            f.definitions()
                                .families
                                .contains_key(&egui::FontFamily::Name(
                                    crate::fonts::family_key(kind, weight).into(),
                                ))
                        })
                    {
                        super::render::card_font(&p, "Georgia", weight)
                    } else {
                        super::render::card_font(&p, kind, weight)
                    },
                ),
                ink,
                limit.max(1.),
            );
            job.wrap.max_rows = rows;
            p.layout_job(job)
        };
        let mut titles = Vec::with_capacity(3);
        let mut spans = Vec::new();
        if let Some((before, after)) = (!keyword.is_empty() && self.pin)
            .then(|| head.split_once(keyword))
            .flatten()
        {
            // Give the phrase its own line so it keeps its center even in a narrow page.
            let measure = layout(
                keyword,
                style.headline_size,
                &self.headline_font,
                700,
                f32::INFINITY,
                1,
            );
            let width = scene.width().min(page.width()) * 0.82;
            let scale = (width / measure.size().x.max(1.)).min(1.);
            let phrase = layout(
                keyword,
                style.headline_size * scale,
                &self.headline_font,
                700,
                f32::INFINITY,
                1,
            );
            let marker_y = phrase.rows.first().map_or(0., |row| row.size.y * 0.515);
            let origin = scene.center() - vec2(phrase.size().x / 2., marker_y);
            spans = super::render::highlights(&phrase, keyword, keyword, origin);
            if !before.trim().is_empty() {
                let prefix = layout(
                    before.trim(),
                    style.headline_size * 0.68,
                    &self.headline_font,
                    700,
                    page.width() * 0.8,
                    2,
                );
                let pos = pos2(
                    scene.center().x - prefix.size().x / 2.,
                    origin.y - prefix.size().y - 5. * u,
                );
                titles.push((prefix, pos));
            }
            if !after.trim().is_empty() {
                let suffix = layout(
                    after.trim(),
                    style.headline_size * 0.65,
                    &self.headline_font,
                    700,
                    page.width() * 0.8,
                    1,
                );
                let pos = pos2(
                    scene.center().x - suffix.size().x / 2.,
                    origin.y + phrase.size().y + 4. * u,
                );
                titles.push((suffix, pos));
            }
            titles.push((phrase, origin));
        } else {
            let title = layout(
                &head,
                style.headline_size,
                &self.headline_font,
                700,
                page.width() * 0.88,
                3,
            );
            let pos = at(style.inset, style.headline_top);
            spans.extend(super::render::highlights(&title, &head, keyword, pos));
            titles.push((title, pos));
        }
        let blur = if self.blur && !spans.is_empty() {
            self.blur_opacity
        } else {
            0.
        };
        let marker = spans
            .iter()
            .copied()
            .reduce(Rect::union)
            .unwrap_or_else(|| Rect::from_center_size(scene.center(), vec2(1., 1.)));
        let focus = Rect::from_center_size(
            marker.center(),
            vec2(scene.width() * self.sharp_width, scene.height() * 0.36),
        )
        .union(marker.expand(4. * u));
        let paint = PageInk {
            p: &p,
            focus,
            blur,
            u,
        };
        let mast = layout(
            &self.masthead,
            style.masthead_size,
            &self.headline_font,
            700,
            page.width() * 0.8,
            1,
        );
        let mast_x = if style.center_masthead {
            page.center().x - mast.size().x / 2.
        } else {
            at(0.06, 0.).x
        };
        let mast_y = at(0., 0.063).y;
        if style.banner {
            p.rect_filled(area(0., 0., 1., 0.185), 0., accent);
        } else {
            p.line_segment(
                [at(0.055, 0.186), at(0.945, 0.186)],
                Stroke::new(2. * u, accent),
            );
        }
        let mast_ink = if style.banner {
            Color32::from_rgb(255, 250, 238)
        } else {
            ink
        };
        paint.text(mast, pos2(mast_x, mast_y), mast_ink);
        let body_color = ink.gamma_multiply(0.90);
        paint.text(
            layout(
                &self.section.to_uppercase(),
                14.,
                &self.body_font,
                400,
                page.width() * 0.6,
                1,
            ),
            at(0.061, 0.21),
            if style.banner { ink } else { accent },
        );
        paint.text(
            layout(
                &self.page,
                13.,
                &self.body_font,
                400,
                page.width() * 0.10,
                1,
            ),
            at(0.87, 0.21),
            ink,
        );
        for span in spans {
            p.rect_filled(span.expand2(vec2(2. * u, 0.)), 1.5 * u, highlighter);
        }
        let mut footer = at(0., 0.53).y;
        for (title, pos) in titles {
            footer = footer.max(pos.y + title.size().y + 14. * u);
            paint.text(title, pos, ink);
        }
        let footer = footer.min(page.bottom());
        let deck = layout(
            &self.deck,
            19.,
            &self.body_font,
            400,
            page.width() * 0.85,
            2,
        );
        let mut y = footer;
        for (g, color) in [
            (deck, ink),
            (
                layout(
                    &self.author,
                    13.,
                    &self.body_font,
                    400,
                    page.width() * 0.85,
                    1,
                ),
                accent,
            ),
        ] {
            let h = g.size().y;
            paint.text(g, pos2(at(0.06, 0.).x, y), color);
            y += h + 9. * u;
        }
        if y < page.bottom() {
            let gap = 0.045;
            let column_width = (0.88 - gap * (style.columns - 1) as f32) / style.columns as f32;
            let excerpt: String = self.body.chars().take(1000).collect();
            let words: Vec<_> = excerpt.split_whitespace().collect();
            let per_column = words.len().div_ceil(style.columns).max(1);
            for (col, words) in words.chunks(per_column).enumerate() {
                let x = 0.06 + col as f32 * (column_width + gap);
                let column = words.join(" ");
                paint.text(
                    layout(
                        &column,
                        16.,
                        &self.body_font,
                        400,
                        page.width() * column_width,
                        12,
                    ),
                    pos2(at(x, 0.).x, y),
                    body_color,
                );
            }
        }
        scene.intersect(frame)
    }
}

pub(super) fn phrase_in<'a>(text: &'a str, query: &str) -> Option<&'a str> {
    if query.is_empty() {
        return None;
    }
    if let Some(i) = text.find(query) {
        return Some(&text[i..i + query.len()]);
    }
    let count = query.chars().count();
    let folded = query.to_lowercase();
    for (start, _) in text.char_indices() {
        let tail = &text[start..];
        let end = tail
            .char_indices()
            .nth(count)
            .map_or(tail.len(), |(i, _)| i);
        if tail[..end].to_lowercase() == folded {
            return Some(&tail[..end]);
        }
    }
    None
}

fn rgb([r, g, b]: [u8; 3]) -> Color32 {
    Color32::from_rgb(r, g, b)
}

pub(super) struct PageInk<'a> {
    pub p: &'a Painter,
    pub focus: Rect,
    pub blur: f32,
    pub u: f32,
}

impl PageInk<'_> {
    pub(super) fn text(&self, galley: Arc<Galley>, at: Pos2, ink: Color32) {
        if galley.is_empty() {
            return;
        }
        let bounds = Rect::from_min_size(at, galley.size());
        if !bounds.intersects(self.p.clip_rect()) {
            return;
        }
        if self.blur <= 0.001 || self.focus.contains_rect(bounds) {
            self.p.galley_with_override_text_color(at, galley, ink);
            return;
        }
        self.p
            .with_clip_rect(self.focus)
            .galley_with_override_text_color(at, galley.clone(), ink);
        let clip = self.p.clip_rect();
        // Repaint text outside the focus window with displaced samples.
        // The four regions are disjoint, so the samples never soften the phrase itself.
        let soft_regions = [
            Rect::from_min_max(clip.min, pos2(clip.right(), self.focus.top())),
            Rect::from_min_max(pos2(clip.left(), self.focus.bottom()), clip.max),
            Rect::from_min_max(
                pos2(clip.left(), self.focus.top()),
                pos2(self.focus.left(), self.focus.bottom()),
            ),
            Rect::from_min_max(
                pos2(self.focus.right(), self.focus.top()),
                pos2(clip.right(), self.focus.bottom()),
            ),
        ];
        for region in soft_regions {
            let safe = region.intersect(clip);
            if !safe.is_positive() || !safe.intersects(bounds) {
                continue;
            }
            let p = self.p.with_clip_rect(safe);
            let radius = self.u * (1.3 + 2.3 * self.blur);
            p.galley_with_override_text_color(
                at,
                galley.clone(),
                ink.gamma_multiply(1. - self.blur),
            );
            let sample_ink = ink.gamma_multiply(self.blur * 0.22);
            for d in [vec2(-1., 0.), vec2(1., 0.), vec2(0., -1.), vec2(0., 1.)] {
                p.galley_with_override_text_color(at + d * radius, galley.clone(), sample_ink);
            }
        }
    }
}

#[derive(Clone, Copy)]
struct PageStyle {
    paper: [u8; 3],
    accent: [u8; 3],
    width: f32,
    height: f32,
    shift: f32,
    radius: f32,
    inset: f32,
    headline_top: f32,
    headline_size: f32,
    masthead_size: f32,
    columns: usize,
    center_masthead: bool,
    banner: bool,
}

const PRINT: PageStyle = PageStyle {
    paper: [246, 238, 213],
    accent: [105, 63, 45],
    width: 0.88,
    height: 0.91,
    shift: 0.,
    radius: 0.,
    inset: 0.06,
    headline_top: 0.31,
    headline_size: 42.,
    masthead_size: 31.,
    columns: 3,
    center_masthead: true,
    banner: false,
};

const PAGES: [PageStyle; 8] = [
    PRINT,
    PageStyle {
        paper: [245, 248, 250],
        accent: [20, 70, 93],
        width: 0.92,
        headline_top: 0.30,
        headline_size: 39.,
        masthead_size: 24.,
        columns: 2,
        center_masthead: false,
        banner: true,
        ..PRINT
    },
    PageStyle {
        paper: [237, 245, 243],
        accent: [42, 111, 97],
        width: 0.78,
        height: 0.78,
        radius: 18.,
        headline_top: 0.35,
        headline_size: 43.,
        masthead_size: 21.,
        columns: 1,
        center_masthead: false,
        ..PRINT
    },
    PageStyle {
        paper: [232, 215, 169],
        accent: [132, 74, 45],
        width: 0.81,
        height: 0.98,
        shift: -0.03,
        headline_top: 0.38,
        headline_size: 47.,
        masthead_size: 25.,
        columns: 1,
        ..PRINT
    },
    PageStyle {
        paper: [242, 221, 204],
        accent: [111, 45, 67],
        width: 0.92,
        height: 0.94,
        shift: 0.025,
        headline_top: 0.40,
        inset: 0.09,
        headline_size: 51.,
        masthead_size: 32.,
        columns: 2,
        banner: true,
        ..PRINT
    },
    PageStyle {
        paper: [246, 245, 230],
        accent: [92, 84, 20],
        width: 0.86,
        height: 0.78,
        radius: 8.,
        headline_top: 0.32,
        masthead_size: 19.,
        columns: 1,
        center_masthead: false,
        ..PRINT
    },
    PageStyle {
        paper: [231, 238, 224],
        accent: [53, 82, 58],
        width: 0.93,
        height: 0.87,
        shift: -0.015,
        headline_top: 0.36,
        headline_size: 36.,
        masthead_size: 28.,
        columns: 4,
        ..PRINT
    },
    PageStyle {
        paper: [239, 233, 240],
        accent: [71, 52, 104],
        width: 0.89,
        height: 0.83,
        shift: 0.033,
        headline_size: 43.,
        masthead_size: 23.,
        columns: 2,
        banner: true,
        ..PRINT
    },
];
