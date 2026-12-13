use super::{
    Block,
    render::{card_font, smooth},
};
use crate::{callout::Photo, video::VideoClip};
use egui::{Color32, FontId, Painter, Rect, Shape, Stroke, Ui, pos2, vec2};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Style {
    #[default]
    Year,
    Archival,
    Dossier,
}
impl Style {
    pub const ALL: [Self; 3] = [Self::Year, Self::Archival, Self::Dossier];
    pub fn label(self) -> &'static str {
        match self {
            Self::Year => "Year marker",
            Self::Archival => "Archival footage",
            Self::Dossier => "Archive dossier",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct History {
    pub style: Style,
    pub year: String,
    pub chapter: String,
    pub note: String,
    pub caption: String,
    pub subtitle: String,
    pub reference: String,
    pub title: String,
    pub date: String,
    pub description: String,
    pub blocks: [[Block; 3]; 3],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub photo: Option<Arc<str>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub video: Option<VideoClip>,
}
impl Default for History {
    fn default() -> Self {
        Self {
            style: Style::Year,
            year: "1908–1936".into(),
            chapter: "CHAPTER III".into(),
            note: "The years the harbour grew".into(),
            caption: "THE FIRST FERRY".into(),
            subtitle: "A new crossing opened the waterfront to the city.".into(),
            reference: "ARCHIVE 08 / BOX 3".into(),
            title: "The ferry years".into(),
            date: "1908–1936".into(),
            description: "A ferry began calling at the old timber pier. As the waterfront grew busier, the crossing connected the new rail terminus with the shipyards on the opposite bank.".into(),
            blocks: [[Block::default(); 3]; 3],
            photo: None,
            video: None,
        }
    }
}
impl History {
    pub fn active_video(&self) -> Option<&VideoClip> {
        (self.style != Style::Year)
            .then_some(self.video.as_ref())
            .flatten()
    }
    pub fn video_time(&self, start: f32, time: f32) -> Option<f32> {
        let video = self.active_video()?;
        let period = video.play_len().max(0.001);
        Some(video.source_time(0., (time - start).max(0.).rem_euclid(period)))
    }
    pub fn clean(&mut self) {
        for block in self.blocks.iter_mut().flatten() {
            block.clean();
        }
        super::clean_template_photo(&mut self.photo, 1280, 12 * 1024 * 1024);
        if let Some(video) = &mut self.video {
            video.normalize();
            video.muted = true;
        }
    }
    pub fn controls(&mut self, ui: &mut Ui, layer_id: u64) {
        let options = Style::ALL.map(|style| (style, style.label()));
        crate::theme::pick(ui, "Style", &mut self.style, &options);
        let fields = match self.style {
            Style::Year => [
                ("Year range", &mut self.year),
                ("Chapter", &mut self.chapter),
                ("Handwritten note", &mut self.note),
            ],
            Style::Archival => [
                ("Caption", &mut self.caption),
                ("Second line", &mut self.subtitle),
                ("Archive reference", &mut self.reference),
            ],
            Style::Dossier => [
                ("Dossier title", &mut self.title),
                ("Date", &mut self.date),
                ("Description", &mut self.description),
            ],
        };
        let blocks = &mut self.blocks[self.style as usize];
        for ((label, value), block) in fields.into_iter().zip(blocks.iter_mut()) {
            super::editor::text(ui, label, value, label == "Description");
            ui.push_id(label, |ui| {
                super::editor::block(ui, "Size and position", block)
            });
        }
        if ui.button("Reset all text transforms").clicked() {
            *blocks = [Block::default(); 3];
        }
        if self.style == Style::Year {
            return;
        }
        let error_id = ui.scope_id().with(("history-media-error", layer_id));
        if ui.button("Choose archive image…").clicked()
            && let Some(path) = rfd::FileDialog::new()
                .add_filter("Image", &["png", "jpg", "jpeg", "webp", "svg"])
                .pick_file()
        {
            match super::load_template_photo(&path, 1280) {
                Ok(photo) => {
                    self.photo = Some(photo);
                    self.video = None;
                    ui.data_mut(|d| d.remove::<String>(error_id));
                }
                Err(error) => {
                    ui.data_mut(|d| d.insert_temp(error_id, error.to_string()));
                }
            }
        }
        if let Some(message) = ui.data(|d| d.get_temp::<String>(error_id)) {
            ui.colored_label(ui.visuals().error_fg_color, message);
        }
        if self.photo.is_some() || self.video.is_some() {
            if let Some(video) = &self.video {
                ui.label(video.path.file_name().unwrap_or_default().to_string_lossy());
            }
            if ui.button("Remove archive media").clicked() {
                self.photo = None;
                self.video = None;
            }
        }
    }

    pub fn paint(
        &self,
        p: &Painter,
        frame: Rect,
        pos: [f32; 2],
        elapsed: f32,
        len: f32,
        photo: Photo,
    ) -> Rect {
        let phase = (elapsed / len.max(0.001)).clamp(0., 1.);
        let rect = Rect::from_center_size(frame.lerp_inside(pos), frame.size());
        let p = p.with_clip_rect(frame.intersect(rect));
        let u = rect.width().min(rect.height() * 1.25) / 600.;
        let paper = Color32::from_rgb(222, 199, 154);
        let ink = Color32::from_rgb(63, 43, 29);
        let faded = Color32::from_rgb(103, 76, 53);
        let white = Color32::from_rgb(255, 240, 210);
        let at = |x, y| rect.lerp_inside(vec2(x, y));
        let area = |x, y, w, h| Rect::from_min_size(at(x, y), rect.size() * vec2(w, h));
        let blocks = self.blocks[self.style as usize];
        let print = |label: &str,
                     index: usize,
                     region: Rect,
                     size: f32,
                     color: Color32,
                     family: &str,
                     rows: usize,
                     center: bool| {
            let block = blocks[index];
            let offset = rect.size() * vec2(block.x, block.y) * 0.01;
            let region = region.translate(offset);
            let font = FontId::new(
                (size * u * block.scale).max(1.),
                card_font(&p, family, if family == "Georgia" { 700 } else { 400 }),
            );
            let mut job = egui::text::LayoutJob::default();
            job.wrap.max_width = region.width();
            job.append(
                label,
                0.,
                egui::TextFormat {
                    font_id: font,
                    color,
                    italics: family == "Dancing Script",
                    ..Default::default()
                },
            );
            job.wrap.max_rows = rows;
            let galley = p.layout_job(job);
            let left = if center {
                region.center().x - galley.size().x / 2.
            } else {
                region.left()
            };
            let top = if center {
                region.center().y - galley.size().y / 2.
            } else {
                region.top()
            };
            let bounds = Rect::from_min_size(pos2(left, top), galley.size());
            let continuation = rows == 5 && galley.elided;
            p.with_clip_rect(region).galley(bounds.min, galley, color);
            if continuation {
                for i in 0..2 {
                    let y = bounds.bottom() + (i as f32 + 1.) * 7. * u;
                    if y < region.bottom() {
                        p.line_segment(
                            [
                                pos2(region.left(), y),
                                pos2(region.left() + region.width() * (0.78 - i as f32 * 0.23), y),
                            ],
                            Stroke::new(u, color.gamma_multiply(0.22 - i as f32 * 0.08)),
                        );
                    }
                }
            }
            bounds
        };
        p.rect_filled(rect, 0., paper);
        match self.style {
            Style::Year => {
                grain(&p, rect, u, 0);
                p.rect_stroke(
                    area(0.045, 0.055, 0.91, 0.89),
                    0.,
                    Stroke::new(u, faded),
                    egui::StrokeKind::Inside,
                );
                print(
                    &self.chapter,
                    1,
                    area(0.1, 0.18, 0.8, 0.16),
                    25.,
                    faded,
                    "Arial",
                    1,
                    true,
                );
                let year = print(
                    &self.year,
                    0,
                    area(0.07, 0.35, 0.86, 0.23),
                    92.,
                    ink,
                    "Georgia",
                    1,
                    true,
                );
                if !self.year.is_empty() {
                    let distress = p.with_clip_rect(year);
                    for i in 0..83 {
                        let x = (i * 53 % 83) as f32 / 83.;
                        let y = (i * 19 % 79) as f32 / 79.;
                        distress.circle_filled(
                            year.lerp_inside(vec2(x, y)),
                            (0.55 + (i % 4) as f32 * 0.28) * u,
                            paper,
                        );
                    }
                }
                let progress = smooth((phase - 0.19) / 0.45);
                let count = (progress * 80.) as usize;
                if count > 0 && !self.year.is_empty() {
                    let pts = (0..=count)
                        .map(|i| {
                            let angle = i as f32 / 80. * std::f32::consts::TAU - 2.9;
                            let wave = 1. + 0.035 * (angle * 5.).sin();
                            year.center()
                                + vec2(
                                    angle.cos() * (year.width() / 2. + 24. * u),
                                    angle.sin() * (year.height() / 2. + 11. * u),
                                ) * wave
                        })
                        .collect();
                    p.add(Shape::line(
                        pts,
                        Stroke::new(7. * u, Color32::from_rgba_unmultiplied(235, 180, 50, 175)),
                    ));
                }
                print(
                    &self.note,
                    2,
                    area(0.25, 0.64, 0.67, 0.16),
                    34.,
                    ink,
                    "Dancing Script",
                    2,
                    true,
                );
            }
            Style::Archival => {
                archival_image(&p, rect, photo, u, elapsed);
                let bottom = area(0., 0.70, 1., 0.3);
                p.rect_filled(bottom, 0., Color32::from_black_alpha(132));
                print(
                    &self.caption.to_uppercase(),
                    0,
                    area(0.07, 0.75, 0.86, 0.12),
                    44.,
                    white,
                    "Georgia",
                    2,
                    false,
                );
                print(
                    &self.subtitle,
                    1,
                    area(0.07, 0.88, 0.86, 0.11),
                    20.,
                    white,
                    "Arial",
                    2,
                    false,
                );
                print(
                    &self.reference,
                    2,
                    area(0.07, 0.06, 0.86, 0.08),
                    17.,
                    white,
                    "Arial",
                    1,
                    false,
                );
            }
            Style::Dossier => {
                grain(&p, rect, u, 0);
                let portrait = rect.height() > rect.width() * 1.1;
                let (image, t, d, body) = if portrait {
                    (
                        area(0.09, 0.48, 0.82, 0.43),
                        area(0.09, 0.09, 0.82, 0.15),
                        area(0.09, 0.24, 0.82, 0.06),
                        area(0.09, 0.30, 0.82, 0.16),
                    )
                } else {
                    (
                        area(0.54, 0.18, 0.39, 0.68),
                        area(0.07, 0.18, 0.43, 0.20),
                        area(0.07, 0.40, 0.43, 0.10),
                        area(0.07, 0.53, 0.42, 0.30),
                    )
                };
                p.rect_filled(
                    image.expand(9. * u),
                    1.5 * u,
                    Color32::from_rgb(250, 234, 201),
                );
                archival_image(&p, image, photo, u, elapsed);
                print(&self.title, 0, t, 48., ink, "Georgia", 2, false);
                print(&self.date, 1, d, 22., faded, "Arial", 1, false);
                print(&self.description, 2, body, 23., ink, "Arial", 5, false);
            }
        }
        rect.intersect(frame)
    }
}

fn archival_image(p: &Painter, rect: Rect, photo: Photo, u: f32, elapsed: f32) {
    p.rect_filled(rect, 0., Color32::from_rgb(59, 42, 28));
    if let Some((texture, size)) = photo {
        let scale = (rect.width() / size.x).max(rect.height() / size.y);
        let uv = Rect::from_center_size(pos2(0.5, 0.5), rect.size() / scale / size);
        p.image(texture, rect, uv, Color32::WHITE);
    } else {
        let bounds = rect.shrink(rect.width().min(rect.height()) * 0.08);
        p.rect_stroke(
            bounds,
            0.,
            Stroke::new(u, Color32::from_gray(139)),
            egui::StrokeKind::Inside,
        );
        p.line_segment(
            [bounds.left_bottom(), bounds.right_top()],
            Stroke::new(u, Color32::from_gray(103)),
        );
        p.line_segment(
            [bounds.left_top(), bounds.right_bottom()],
            Stroke::new(u, Color32::from_gray(103)),
        );
    }
    grain(
        &p.with_clip_rect(rect),
        rect,
        u,
        (elapsed * 12.).floor() as u32,
    );
}

fn grain(p: &Painter, rect: Rect, u: f32, seed: u32) {
    let mut state = seed.wrapping_add(981_237);
    let mut random = || {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (state >> 8) as f32 / 16_777_216.
    };
    for i in 0..350 {
        let pt = rect.lerp_inside(vec2(random(), random()));
        let color = if i % 3 == 0 {
            Color32::from_white_alpha(42)
        } else {
            Color32::from_black_alpha(31)
        };
        p.circle_filled(pt, (0.3 + random() * 1.3) * u, color);
    }
}
