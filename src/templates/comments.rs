use base64::{Engine, engine::general_purpose::STANDARD};
use egui::{Slider, Ui};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, VecDeque},
    sync::Arc,
};

mod render;
pub use render::paint;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Platform {
    #[default]
    TikTok,
    Facebook,
    YouTube,
}
impl Platform {
    pub const ALL: [Self; 3] = [Self::TikTok, Self::Facebook, Self::YouTube];
    pub fn name(self) -> &'static str {
        match self {
            Self::TikTok => "TikTok",
            Self::Facebook => "Facebook",
            Self::YouTube => "YouTube",
        }
    }
    pub fn title(self) -> &'static str {
        match self {
            Self::TikTok => "TikTok comments",
            Self::Facebook => "Facebook comments",
            Self::YouTube => "YouTube comments",
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Layout {
    #[default]
    Scattered,
    Stacked,
}
#[derive(Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Person {
    pub name: String,
    pub body: String,
    pub verified: bool,
    pub seed: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub photo: Option<Arc<str>>,
}
impl Person {
    pub fn new(name: &str, body: &str, seed: u32) -> Self {
        Self {
            name: name.into(),
            body: body.into(),
            seed,
            ..Default::default()
        }
    }
    fn reroll(&mut self) {
        self.photo = None;
        self.seed = mix(self.seed.wrapping_add(1));
    }
    pub fn load_avatar(&mut self, path: &std::path::Path) -> anyhow::Result<()> {
        self.photo = Some(load_avatar(path)?);
        Ok(())
    }
}
pub(crate) fn load_avatar(path: &std::path::Path) -> anyhow::Result<Arc<str>> {
    let crate::project::IconKind::Custom { png_base64 } = crate::import::import_icon(path)? else {
        anyhow::bail!("Could not read avatar")
    };
    Ok(png_base64.into())
}
fn mix(mut n: u32) -> u32 {
    n ^= n >> 16;
    n = n.wrapping_mul(0x7feb352d);
    n ^= n >> 15;
    n = n.wrapping_mul(0x846ca68b);
    n ^ (n >> 16)
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Comments {
    pub platform: Platform,
    pub layout: Layout,
    pub font_size: f32,
    pub gap: f32,
    pub delay: f32,
    pub top: f32,
    pub bottom: f32,
    pub people: Vec<Person>,
}
impl Default for Comments {
    fn default() -> Self {
        Self {
            platform: Default::default(),
            layout: Default::default(),
            font_size: 1.,
            gap: 0.28,
            delay: 0.,
            top: 0.12,
            bottom: 0.86,
            people: [
                ("mina.walks", "Where does the coast path start?"),
                ("River", "Just past the old station."),
                ("Hana", "We caught the morning train!"),
                ("Téo", "Saving this for Saturday."),
                ("sundayatlas", "The last stop has a great view."),
            ]
            .iter()
            .enumerate()
            .map(|(i, (name, body))| Person::new(name, body, mix(i as u32 + 1)))
            .collect(),
        }
    }
}
impl Comments {
    pub fn clean(&mut self) {
        for (v, lo, hi, def) in [
            (&mut self.font_size, 0.5, 1.6, 1.),
            (&mut self.gap, 0.08, 1.2, 0.28),
            (&mut self.delay, 0., 5., 0.),
            (&mut self.top, 0., 0.9, 0.12),
            (&mut self.bottom, 0.1, 1., 0.86),
        ] {
            *v = if v.is_finite() { v.clamp(lo, hi) } else { def };
        }
        self.bottom = self.bottom.max(self.top + 0.1).min(1.);
        for row in &mut self.people {
            clean_avatar(&mut row.photo);
        }
    }
    pub fn visible(&self, t: f32) -> usize {
        if t < self.delay || !t.is_finite() {
            return 0;
        }
        (((t - self.delay) / self.gap).floor() as usize)
            .saturating_add(1)
            .min(self.people.len())
    }
    pub fn apply_list(&mut self, source: &str) -> Result<(), String> {
        let mut rows = Vec::new();
        for (i, line) in source.lines().enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            let Some((name, body)) = line.split_once(['|', '\t']) else {
                return Err(format!(
                    "Line {} needs a name and comment separated by | or a tab",
                    i + 1
                ));
            };
            rows.push((name.trim(), body.trim()));
        }
        let mut previous: HashMap<String, VecDeque<Person>> = HashMap::new();
        for old in self.people.drain(..) {
            previous.entry(old.name.clone()).or_default().push_back(old);
        }
        self.people = rows
            .into_iter()
            .enumerate()
            .map(|(i, (name, body))| {
                let mut p = previous
                    .get_mut(name)
                    .and_then(VecDeque::pop_front)
                    .unwrap_or_else(|| Person::new(name, "", mix(i as u32 + 1)));
                p.body = body.to_owned();
                p
            })
            .collect();
        Ok(())
    }
    pub fn controls(&mut self, ui: &mut Ui, layer_id: u64) {
        let id = ui.scope_id().with(("comment-list", layer_id));
        let options = Platform::ALL.map(|platform| (platform, platform.name()));
        crate::theme::pick(ui, "Platform", &mut self.platform, &options);
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.layout, Layout::Scattered, "Scattered");
            ui.selectable_value(&mut self.layout, Layout::Stacked, "Stacked");
        });
        crate::theme::labeled(ui, "Font size", |ui| {
            ui.add(
                Slider::new(&mut self.font_size, 0.5..=1.6)
                    .step_by(0.05)
                    .suffix("×"),
            )
        });
        crate::theme::labeled(ui, "Comment gap", |ui| {
            ui.add(
                Slider::new(&mut self.gap, 0.08..=1.2)
                    .step_by(0.02)
                    .suffix(" s"),
            )
        });
        crate::theme::labeled(ui, "Start delay", |ui| {
            ui.add(
                Slider::new(&mut self.delay, 0.0..=5.)
                    .step_by(0.1)
                    .suffix(" s"),
            )
        });
        crate::theme::labeled(ui, "Top edge", |ui| {
            ui.add(Slider::new(&mut self.top, 0.0..=0.9).step_by(0.01))
        });
        crate::theme::labeled(ui, "Bottom edge", |ui| {
            ui.add(Slider::new(&mut self.bottom, 0.1..=1.).step_by(0.01))
        });
        self.bottom = self.bottom.max(self.top + 0.1).min(1.);
        ui.separator();
        ui.label(format!("People ({})", self.people.len()));
        let mut paste = ui.data(|d| d.get_temp::<String>(id));
        let err = id.with("error");
        ui.horizontal_wrapped(|ui| {
            if ui.selectable_label(paste.is_none(), "Table").clicked() {
                paste = None;
                ui.data_mut(|d| d.remove::<String>(err));
            }
            if ui
                .selectable_label(paste.is_some(), "Paste a list")
                .clicked()
                && paste.is_none()
            {
                paste = Some(
                    self.people
                        .iter()
                        .map(|p| format!("{} | {}", p.name, p.body))
                        .collect::<Vec<_>>()
                        .join("\n"),
                );
            }
            if ui.button("Reroll all faces").clicked() {
                for p in &mut self.people {
                    p.reroll();
                }
            }
        });
        if let Some(mut draft) = paste {
            ui.add(
                egui::TextEdit::multiline(&mut draft)
                    .desired_rows(5)
                    .desired_width(f32::INFINITY),
            ).on_hover_text("One person per line. Separate the name and comment with | or a tab.");
            if ui.button("Apply list").clicked() {
                match self.apply_list(&draft) {
                    Ok(()) => ui.data_mut(|d| {
                        d.remove::<String>(id);
                        d.remove::<String>(err);
                    }),
                    Err(msg) => ui.data_mut(|d| {
                        d.insert_temp(err, msg);
                        d.insert_temp(id, draft);
                    }),
                }
            } else {
                ui.data_mut(|d| d.insert_temp(id, draft));
            }
        } else {
            ui.data_mut(|d| d.remove::<String>(id));
            let mut remove = None;
            for (i, p) in self.people.iter_mut().enumerate() {
                ui.push_id(i, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.menu_button("Avatar", |ui| {
                            if ui.button("Upload a photo…").clicked() {
                                ui.close();
                                if let Some(path) = rfd::FileDialog::new()
                                    .add_filter("Avatar", &["png", "jpg", "jpeg", "webp", "svg"])
                                    .pick_file()
                                {
                                    match p.load_avatar(&path) {
                                        Ok(()) => ui.data_mut(|d| d.remove::<String>(err)),
                                        Err(e) => {
                                            ui.data_mut(|d| d.insert_temp(err, e.to_string()));
                                        }
                                    }
                                }
                            }
                            if ui.button("Random face").clicked() {
                                p.reroll();
                                ui.close();
                            }
                        });
                        ui.checkbox(&mut p.verified, "Verified");
                        if ui.small_button("Remove").clicked() {
                            remove = Some(i);
                        }
                    });
                    ui.add(
                        egui::TextEdit::singleline(&mut p.name)
                            .hint_text("Name")
                            .desired_width(f32::INFINITY),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut p.body)
                            .hint_text("Comment")
                            .desired_width(f32::INFINITY),
                    );
                    ui.separator();
                });
            }
            if let Some(i) = remove {
                self.people.remove(i);
            }
            if ui.button("Add a person").clicked() {
                self.people
                    .push(Person::new("", "", mix(self.people.len() as u32 + 1)));
            }
        }
        if let Some(error) = ui.data(|d| d.get_temp::<String>(err)) {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
    }
}

pub(super) fn clean_avatar(photo: &mut Option<Arc<str>>) {
    if let Some(encoded) = photo {
        *photo = (encoded.len() <= 128 * 1024)
            .then(|| STANDARD.decode(&**encoded).ok())
            .flatten()
            .and_then(|b| crate::import::png_base64(&b, 128).ok())
            .map(Into::into);
    }
}
