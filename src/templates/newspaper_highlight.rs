use super::{
    clippings::{Language, PageInk, phrase_in},
    render::{card_font, highlights, smooth},
};
use crate::keyframes::TransformTracks;
use egui::{Color32, FontId, Painter, Pos2, Rect, Shape, Stroke, Ui, Vec2, pos2, vec2};
use serde::{Deserialize, Serialize};

pub fn label(language: Language) -> &'static str {
    match language {
        Language::English => "English newspaper highlight",
        Language::Thai => "Thai newspaper highlight",
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Copy {
    pub phrase: String,
    pub headline: String,
    pub sentence: String,
    pub background: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Highlight {
    pub language: Language,
    pub copies: [Copy; 2],
    pub marker: [u8; 4],
    pub ink: Option<[u8; 3]>,
    pub scene_size: f32,
    pub tracks: TransformTracks,
    pub interval: f32,
    pub phrase_size: f32,
    pub jitter: f32,
    pub tilt: f32,
    pub creases: f32,
    pub blur: bool,
    pub fade: bool,
}

impl Default for Highlight {
    fn default() -> Self {
        Self {
            language: Language::Thai,
            copies: [
                Copy {
                    phrase: "the waterfront".into(),
                    ..Default::default()
                },
                Copy {
                    phrase: "ท่าเรือ".into(),
                    ..Default::default()
                },
            ],
            marker: [243, 215, 89, 217],
            ink: None,
            scene_size: 100.,
            tracks: Default::default(),
            interval: 0.10,
            phrase_size: 1.,
            jitter: 1.,
            tilt: 1.,
            creases: 1.,
            blur: false,
            fade: true,
        }
    }
}

impl Highlight {
    fn copy(&self) -> &Copy {
        &self.copies[self.language as usize]
    }

    pub fn clean(&mut self) {
        super::clean_placement(&mut self.tracks, &mut self.scene_size, 100.);
        for (value, lo, hi, fallback) in [
            (&mut self.interval, 0.04, 2., 0.10),
            (&mut self.phrase_size, 0.35, 3., 1.),
            (&mut self.jitter, 0., 3., 1.),
            (&mut self.tilt, 0., 3., 1.),
            (&mut self.creases, 0., 3., 1.),
        ] {
            *value = if value.is_finite() {
                value.clamp(lo, hi)
            } else {
                fallback
            };
        }
    }

    pub fn controls(&mut self, ui: &mut Ui) {
        let options = Language::ALL.map(|language| (language, label(language)));
        crate::theme::pick(ui, "Language", &mut self.language, &options);
        let copy = &mut self.copies[self.language as usize];
        for (label, value, multiline) in [
            ("Highlighted phrase", &mut copy.phrase, false),
            ("Headline", &mut copy.headline, false),
            ("Sentence containing the phrase", &mut copy.sentence, true),
            (
                "Background copy, one paragraph per line",
                &mut copy.background,
                true,
            ),
        ] {
            super::editor::text(ui, label, value, multiline);
        }
        ui.collapsing("Colors", |ui| {
            ui.horizontal(|ui| {
                crate::theme::colour_button_srgba_unmultiplied(ui, &mut self.marker);
                ui.label("Highlighter");
            });
            let mut rgb = [self.marker[0], self.marker[1], self.marker[2]];
            super::editor::swatches(ui, &mut rgb);
            self.marker[..3].copy_from_slice(&rgb);
            let mut custom = self.ink.is_some();
            if ui.checkbox(&mut custom, "Custom ink color").changed() {
                self.ink = custom.then_some([38, 30, 24]);
            }
            if let Some(ink) = &mut self.ink {
                crate::theme::colour_button_srgb(ui, ink);
            }
        });
        ui.collapsing("Motion", |ui| {
            crate::theme::labeled(ui, "Seconds per clipping", |ui| {
                ui.add(
                    egui::Slider::new(&mut self.interval, 0.04..=2.)
                        .step_by(0.01)
                        .suffix(" s"),
                )
            });
            crate::theme::labeled(ui, "Phrase size", |ui| {
                ui.add(egui::Slider::new(&mut self.phrase_size, 0.35..=3.).step_by(0.05))
            });
            for (name, value) in [
                ("Jitter between clippings", &mut self.jitter),
                ("Page tilt", &mut self.tilt),
                ("Paper creases", &mut self.creases),
            ] {
                crate::theme::labeled(ui, name, |ui| {
                    ui.add(egui::Slider::new(value, 0.0..=3.).step_by(0.05))
                });
            }
            ui.checkbox(&mut self.blur, "Blur the surroundings");
            ui.checkbox(&mut self.fade, "Fade out at the end of the layer");
        });
    }

    pub fn index(&self, elapsed: f32) -> usize {
        (elapsed.max(0.) / self.interval.clamp(0.04, 2.)).floor() as usize
    }

    fn phrase(&self) -> String {
        self.copy()
            .phrase
            .trim()
            .chars()
            .take(160)
            .collect::<String>()
            .replace(['\r', '\n', '\t'], " ")
    }

    pub fn sentence_for(&self, index: usize) -> String {
        let phrase = self.phrase();
        let sentence = self
            .copy()
            .sentence
            .trim()
            .chars()
            .take(950)
            .collect::<String>()
            .replace(['\r', '\n', '\t'], " ");
        if !sentence.is_empty() {
            return if phrase.is_empty() || phrase_in(&sentence, &phrase).is_some() {
                sentence
            } else {
                format!("{sentence} — {phrase}")
            };
        }
        match (self.language, index % 3) {
            (Language::English, 0) => {
                format!("This morning, {phrase} welcomed the first ferry of the season.")
            }
            (Language::English, 1) => {
                format!("Plans for {phrase} drew a crowd to the old station.")
            }
            (Language::English, _) => {
                format!("Today, {phrase} is once again part of the city's daily life.")
            }
            (Language::Thai, 0) => {
                format!("เช้านี้เรือเที่ยวแรกมาถึง{phrase}")
            }
            (Language::Thai, 1) => {
                format!("ผู้โดยสารมารอเรือที่{phrase}")
            }
            (Language::Thai, _) => {
                format!("ชีวิตประจำวันของเมืองเริ่มต้นที่{phrase}")
            }
        }
    }

    pub fn paint(
        &self,
        painter: &Painter,
        frame: Rect,
        pos: [f32; 2],
        elapsed: f32,
        len: f32,
    ) -> Rect {
        let phase = (elapsed / len.max(0.001)).clamp(0., 1.);
        let opacity = if self.fade {
            1. - smooth((phase - 0.86) / 0.14)
        } else {
            1.
        };
        if opacity <= 0.001 {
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
        let visible = frame.intersect(scene);
        let mut p = painter.with_clip_rect(visible);
        p.multiply_opacity(opacity);
        let u = scene.width().min(scene.height() * 1.45) / 620.;
        let index = self.index(elapsed);
        let page = PAGE[index % PAGE.len()];
        let ink = rgb(self.ink.unwrap_or(page.ink));
        let paper = rgb(page.paper);
        let accent = rgb(page.accent);
        let [r, g, b, a] = self.marker;
        let marker = Color32::from_rgba_unmultiplied(r, g, b, a);
        let font = |kind: &str, size: f32, bold: bool| {
            FontId::new(
                (size * u).max(1.),
                card_font(&p, kind, if bold { 700 } else { 400 }),
            )
        };
        let layout = |text: &str, font: FontId, width: f32, rows: usize| {
            let mut job = egui::text::LayoutJob::simple(text.into(), font, ink, width);
            job.wrap.max_rows = rows;
            p.layout_job(job)
        };
        let phrase = self.phrase();
        let sentence = self.sentence_for(index);
        let matched = phrase_in(&sentence, &phrase);
        let unbroken = matched
            .map(|s| s.replace(' ', "\u{00a0}"))
            .unwrap_or_default();
        let paragraph = if let Some(found) = matched {
            sentence.replacen(found, &unbroken, 1)
        } else {
            sentence
        };
        let mut body_font = font(page.font, 31. * self.phrase_size, false);
        if !unbroken.is_empty() {
            let measure = layout(&unbroken, body_font.clone(), f32::INFINITY, 1);
            body_font.size = (body_font.size
                * (scene.width() * 0.74 / measure.size().x.max(1.)).min(1.))
            .max(1.);
        }
        let variation = sequence_noise(index as u32, 75);
        let line_width = scene.width() * (0.82 + 0.08 * variation * self.jitter).clamp(0.66, 1.02);
        let galley = layout(&paragraph, body_font, line_width, 1000);
        let local_spans = highlights(&galley, &paragraph, &unbroken, Pos2::ZERO);
        let local_marker = local_spans.iter().copied().reduce(Rect::union);
        let origin = if let Some(rect) = local_marker {
            center - rect.center().to_vec2()
        } else {
            center - galley.size() / 2.
        };
        let sharp = local_marker.map_or(Rect::from_center_size(center, vec2(1., 1.)), |r| {
            r.translate(origin.to_vec2())
        });
        let focus =
            Rect::from_center_size(center, vec2(scene.width() * 0.45, scene.height() * 0.29))
                .union(sharp.expand(6. * u));
        let article = PageInk {
            p: &p,
            focus,
            blur: if self.blur { 0.65 } else { 0. },
            u,
        };

        // Tessellate and rotate around the measured phrase, keeping its center fixed.
        let first = p.add(Shape::Noop);
        p.rect_filled(
            scene.expand(scene.width().max(scene.height()) * 0.24),
            0.,
            paper,
        );
        paper_marks(&p, scene, u, index, self.creases, accent);
        let jitter = vec2(
            sequence_noise(index as u32, 21),
            sequence_noise(index as u32, 49),
        ) * self.jitter
            * u
            * 14.;
        let top = scene.top() + scene.height() * page.header + jitter.y;
        let mast = pos2(scene.left() + scene.width() * 0.08 + jitter.x, top);
        if page.banner {
            let band = Rect::from_min_max(
                pos2(scene.left() - 30. * u, top - 8. * u),
                pos2(scene.right() + 30. * u, top + 41. * u),
            );
            p.rect_filled(band, 0., accent);
        }
        let publication = match self.language {
            Language::English => page.names[0],
            Language::Thai => page.names[1],
        };
        article.text(
            layout(
                publication,
                font(page.font, 25., true),
                scene.width() * 0.9,
                1,
            ),
            mast,
            if page.banner { paper } else { accent },
        );
        let rule_y = top + 47. * u;
        p.line_segment(
            [
                pos2(scene.left() + 32. * u, rule_y),
                pos2(scene.right() - 32. * u, rule_y),
            ],
            Stroke::new(1.6 * u, accent),
        );
        let copy = self.copy();
        let headline = if copy.headline.trim().is_empty() {
            let starters = match self.language {
                Language::English => [
                    "Dispatch from",
                    "Morning report on",
                    "A closer look at",
                    "Around",
                ],
                Language::Thai => ["รายงานจาก", "ข่าวเช้า", "เรื่องราวที่", "มุมมองจาก"],
            };
            format!("{} {}", starters[index % 4], phrase)
        } else {
            copy.headline.chars().take(250).collect()
        };
        let title = layout(
            &headline,
            font(page.font, 34., true),
            scene.width() * 0.83,
            2,
        );
        let title_top = (origin.y - 16. * u - title.size().y).min(top + 56. * u);
        let body_top = title_top + title.size().y + 17. * u;
        article.text(title, pos2(mast.x, title_top), ink);
        for span in local_spans {
            p.rect_filled(
                span.translate(origin.to_vec2()).expand2(vec2(3. * u, 0.)),
                1.5 * u,
                marker,
            );
        }
        article.text(galley.clone(), origin, ink);
        let after = origin.y + galley.size().y + 19. * u;
        let defaults = match self.language {
            Language::English => [
                "The morning shift gathers by the slipway. Across the channel, the first shops open their doors.",
                "Workers have been preparing the pier this week. A public meeting will follow on Thursday.",
                "Passengers gathered along the quay to watch the boats return before sunset.",
            ],
            Language::Thai => [
                "เรือลำแรกออกจากท่า ร้านค้าฝั่งตรงข้ามเริ่มเปิดในตอนเช้า",
                "เจ้าหน้าที่เตรียมท่าเทียบเรือก่อนผู้โดยสารมาถึง",
                "ผู้โดยสารรอเรือเที่ยวสุดท้ายก่อนพระอาทิตย์ตก",
            ],
        };
        let paragraphs: Vec<_> = copy
            .background
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .take(24)
            .collect();
        let columns = if scene.height() > 1.12 * scene.width() {
            page.columns.min(2)
        } else {
            page.columns
        };
        let column_width = scene.width() * 0.84 / columns as f32;
        let fill = |top: f32, bottom: f32, first: usize| {
            if bottom - top < 22. * u {
                return;
            }
            for col in 0..columns {
                let mut y = top;
                let x = mast.x + col as f32 * column_width;
                for row in 0..7 {
                    let max_rows = ((bottom - y) / (20. * u)).floor().clamp(0., 5.) as usize;
                    if max_rows == 0 {
                        break;
                    }
                    let k = index.wrapping_add(first + col + row * columns);
                    let text = if paragraphs.is_empty() {
                        defaults[k % 3]
                    } else {
                        paragraphs[k % paragraphs.len()]
                    };
                    let snippet: String = text.chars().take(560).collect();
                    let g = layout(
                        &snippet,
                        font(page.font, 17., false),
                        (column_width - 14. * u).max(1.),
                        max_rows,
                    );
                    let height = g.size().y;
                    if y + height > bottom {
                        break;
                    }
                    article.text(g, pos2(x, y), ink);
                    y += height + 8. * u;
                }
            }
        };
        fill(body_top, origin.y - 13. * u, 0);
        fill(after, scene.bottom() - 21. * u, columns);
        let angle = sequence_noise(index as u32, 103) * self.tilt * 0.065;
        if angle.abs() > 0.0001 {
            let jx = Vec2::angled(angle);
            crate::scene::map_shapes(&p, first, center, jx, vec2(-jx.y, jx.x), true);
        }
        visible
    }
}

fn rgb([r, g, b]: [u8; 3]) -> Color32 {
    Color32::from_rgb(r, g, b)
}

fn sequence_noise(index: u32, salt: u32) -> f32 {
    let mut hash = index.wrapping_add(salt.wrapping_mul(1019));
    hash = (hash ^ (hash >> 16)).wrapping_mul(0x7feb352d);
    hash = (hash ^ (hash >> 15)).wrapping_mul(0x846ca68b);
    ((hash ^ (hash >> 16)) >> 9) as f32 / 4_194_304. - 1.
}

fn paper_marks(p: &Painter, scene: Rect, u: f32, index: usize, amount: f32, accent: Color32) {
    if amount <= 0.001 {
        return;
    }
    let ink = accent.gamma_multiply((amount * 0.12).min(0.5));
    for i in 0..3 {
        let d = sequence_noise(index as u32, 39 + i);
        let x = scene.left() + scene.width() * (0.19 + i as f32 * 0.31 + d * 0.075);
        p.line_segment(
            [
                pos2(x - 18. * u, scene.top() - 25. * u),
                pos2(x + 18. * u, scene.bottom() + 25. * u),
            ],
            Stroke::new((0.8 + amount) * u, ink),
        );
    }
    for i in 0..86u32 {
        let x = sequence_noise(index as u32, 71 + i) * 0.5 + 0.5;
        let y = sequence_noise(index as u32, 331 + i) * 0.5 + 0.5;
        p.circle_filled(
            scene.lerp_inside(vec2(x, y)),
            (0.25 + amount * 0.4) * u,
            ink,
        );
    }
}

#[derive(Clone, Copy)]
struct Page {
    names: [&'static str; 2],
    paper: [u8; 3],
    ink: [u8; 3],
    accent: [u8; 3],
    font: &'static str,
    columns: usize,
    banner: bool,
    header: f32,
}

const PAGE: [Page; 10] = [
    Page {
        names: ["HARBOUR TIMES", "ข่าวริมแม่น้ำ"],
        paper: [244, 235, 214],
        ink: [36, 32, 25],
        accent: [73, 51, 40],
        font: "Georgia",
        columns: 3,
        banner: false,
        header: 0.07,
    },
    Page {
        names: ["CITY DISPATCH", "ข่าวเมือง"],
        paper: [233, 240, 240],
        ink: [24, 42, 54],
        accent: [37, 85, 103],
        font: "Arial",
        columns: 2,
        banner: true,
        header: 0.04,
    },
    Page {
        names: ["FERRY GAZETTE", "ข่าวท่าเรือ"],
        paper: [228, 213, 177],
        ink: [58, 42, 28],
        accent: [126, 66, 38],
        font: "Georgia",
        columns: 2,
        banner: false,
        header: 0.06,
    },
    Page {
        names: ["PORT REVIEW", "ข่าวจากท่า"],
        paper: [239, 224, 222],
        ink: [53, 34, 43],
        accent: [111, 62, 78],
        font: "Arial",
        columns: 3,
        banner: true,
        header: 0.08,
    },
    Page {
        names: ["THE EVENING POST", "ข่าวภาคเย็น"],
        paper: [245, 240, 225],
        ink: [40, 36, 27],
        accent: [77, 66, 53],
        font: "Georgia",
        columns: 4,
        banner: false,
        header: 0.06,
    },
    Page {
        names: ["WATERSIDE WEEKLY", "ริมแม่น้ำรายสัปดาห์"],
        paper: [225, 234, 216],
        ink: [29, 46, 29],
        accent: [47, 88, 67],
        font: "Arial",
        columns: 2,
        banner: true,
        header: 0.07,
    },
    Page {
        names: ["THE SOUTH QUAY", "ข่าวท่าเรือทางใต้"],
        paper: [240, 225, 209],
        ink: [65, 41, 26],
        accent: [108, 55, 31],
        font: "Georgia",
        columns: 2,
        banner: false,
        header: 0.08,
    },
    Page {
        names: ["MORNING BULLETIN", "ข่าวเช้า"],
        paper: [228, 235, 245],
        ink: [32, 39, 68],
        accent: [53, 67, 107],
        font: "Arial",
        columns: 3,
        banner: false,
        header: 0.06,
    },
    Page {
        names: ["CITY & COAST", "เมืองและทะเล"],
        paper: [244, 229, 225],
        ink: [61, 36, 39],
        accent: [117, 60, 65],
        font: "Georgia",
        columns: 2,
        banner: true,
        header: 0.07,
    },
    Page {
        names: ["THE PIER HERALD", "ข่าวจากสะพาน"],
        paper: [239, 233, 209],
        ink: [47, 39, 22],
        accent: [97, 79, 41],
        font: "Georgia",
        columns: 3,
        banner: false,
        header: 0.05,
    },
];
