use crate::scene::map_shapes;
use egui::{Color32, FontFamily, FontId, Painter, Rect, Ui, vec2};
use serde::{Deserialize, Serialize};

const WEEK_EN: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];
const WEEK_TH: [&str; 7] = [
    "วันจันทร์",
    "วันอังคาร",
    "วันพุธ",
    "วันพฤหัสบดี",
    "วันศุกร์",
    "วันเสาร์",
    "วันอาทิตย์",
];
const MONTH_TH: [&str; 12] = [
    "มกราคม",
    "กุมภาพันธ์",
    "มีนาคม",
    "เมษายน",
    "พฤษภาคม",
    "มิถุนายน",
    "กรกฎาคม",
    "สิงหาคม",
    "กันยายน",
    "ตุลาคม",
    "พฤศจิกายน",
    "ธันวาคม",
];
const MONTH_EN: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    #[default]
    Number,
    Weekday,
    Month,
}
impl Kind {
    pub const ALL: [Self; 3] = [Self::Number, Self::Weekday, Self::Month];
    pub fn name(self) -> &'static str {
        match self {
            Self::Number => "Number",
            Self::Weekday => "Weekday",
            Self::Month => "Month",
        }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Roll {
    pub kind: Kind,
    pub from: i64,
    pub to: i64,
    pub week: [u8; 2],
    pub month: [u8; 2],
    pub laps: u8,
    pub english: bool,
    pub delay: f32,
    pub duration: f32,
    pub speed: f32,
    pub spacing: f32,
    pub curve: f32,
    pub font: String,
    pub weight: u16,
    pub color: [u8; 3],
}
impl Default for Roll {
    fn default() -> Self {
        Self {
            kind: Kind::Number,
            from: 1,
            to: 15,
            week: [0, 6],
            month: [0, 11],
            laps: 0,
            english: false,
            delay: 0.15,
            duration: 2.3,
            speed: 1.,
            spacing: 1.,
            curve: 1.,
            font: "Inter".into(),
            weight: 800,
            color: [255; 3],
        }
    }
}
impl Roll {
    pub fn clean(&mut self) {
        for (v, lo, hi, def) in [
            (&mut self.delay, 0., 3., 0.15),
            (&mut self.duration, 0.3, 10., 2.3),
            (&mut self.speed, 0.25, 4., 1.),
            (&mut self.spacing, 0.6, 2.2, 1.),
            (&mut self.curve, 0., 2., 1.),
        ] {
            *v = if v.is_finite() { v.clamp(lo, hi) } else { def };
        }
        self.weight = ((self.weight.clamp(300, 900) + 50) / 100) * 100;
        self.laps = self.laps.min(5);
        self.week.iter_mut().for_each(|i| *i = (*i).min(6));
        self.month.iter_mut().for_each(|i| *i = (*i).min(11));
    }
    fn calendar(&self) -> ([u8; 2], u8) {
        match self.kind {
            Kind::Month => (self.month, 12),
            _ => (self.week, 7),
        }
    }
    pub fn steps(&self) -> usize {
        if self.kind == Kind::Number {
            return self.from.abs_diff(self.to).min(400) as usize;
        }
        let ([a, b], n) = self.calendar();
        usize::from((b + n - a) % n + self.laps * n)
    }
    pub fn label(&self, idx: usize) -> String {
        if self.kind == Kind::Number {
            let steps = self.steps().max(1) as i128;
            let delta = (self.to as i128 - self.from as i128) * (idx as i128);
            return (self.from as i128 + delta / steps).to_string();
        }
        let ([start, _], n) = self.calendar();
        self.calendar_name((usize::from(start) + idx) % usize::from(n))
    }
    fn calendar_name(&self, index: usize) -> String {
        match (self.kind, self.english) {
            (Kind::Month, true) => MONTH_EN[index].into(),
            (Kind::Month, false) => MONTH_TH[index].into(),
            (_, true) => WEEK_EN[index].into(),
            (_, false) => WEEK_TH[index].into(),
        }
    }
    pub fn phase(&self, elapsed: f32, len: f32) -> f32 {
        let clock = (elapsed / len.max(0.001)).clamp(0., 1.)
            * len.max(self.delay + self.duration)
            * self.speed;
        let x = ((clock - self.delay) / self.duration).clamp(0., 1.);
        (x * x * x * (x * (x * 6. - 15.) + 10.)).clamp(0., 1.)
    }
    pub fn controls(&mut self, ui: &mut Ui, fonts: &[String]) {
        let options = Kind::ALL.map(|kind| (kind, kind.name()));
        crate::theme::pick(ui, "Counts", &mut self.kind, &options);
        if self.kind == Kind::Number {
            crate::theme::labeled(ui, "From", |ui| {
                ui.add(egui::DragValue::new(&mut self.from))
            });
            crate::theme::labeled(ui, "Stop at", |ui| {
                ui.add(egui::DragValue::new(&mut self.to))
            });
        } else {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.english, false, "Thai");
                ui.selectable_value(&mut self.english, true, "English");
            });
            let (mut ends, n) = self.calendar();
            for (index, label) in ["From", "Stop at"].iter().enumerate() {
                crate::theme::labeled(ui, *label, |ui| {
                    egui::ComboBox::from_id_salt(*label)
                        .selected_text(self.calendar_name(ends[index] as usize))
                        .show_ui(ui, |ui| {
                            for i in 0..n {
                                ui.selectable_value(
                                    &mut ends[index],
                                    i,
                                    self.calendar_name(i as usize),
                                );
                            }
                        })
                        .response
                });
            }
            if self.kind == Kind::Weekday {
                self.week = ends;
            } else {
                self.month = ends;
            }
            crate::theme::labeled(ui, "Extra full laps", |ui| {
                ui.add(egui::Slider::new(&mut self.laps, 0..=5))
            });
        }
        crate::theme::labeled(ui, "Delay", |ui| {
            ui.add(
                egui::Slider::new(&mut self.delay, 0.0..=3.)
                    .step_by(0.05)
                    .suffix(" s"),
            )
        });
        crate::theme::labeled(ui, "Roll duration", |ui| {
            ui.add(
                egui::Slider::new(&mut self.duration, 0.3..=10.)
                    .step_by(0.1)
                    .suffix(" s"),
            )
        });
        crate::theme::labeled(ui, "Speed", |ui| {
            ui.add(egui::Slider::new(&mut self.speed, 0.25..=4.).suffix("×"))
        });
        crate::theme::labeled(ui, "Line spacing", |ui| {
            ui.add(egui::Slider::new(&mut self.spacing, 0.6..=2.2).step_by(0.05))
        });
        crate::theme::labeled(ui, "Drum curve", |ui| {
            ui.add(egui::Slider::new(&mut self.curve, 0.0..=2.).step_by(0.05))
        });
        crate::theme::labeled(ui, "Weight", |ui| {
            ui.add(egui::Slider::new(&mut self.weight, 300..=900).step_by(100.))
        });
        ui.horizontal(|ui| {
            ui.label("Text color");
            crate::theme::colour_button_srgb(ui, &mut self.color);
        });
        crate::inspector::font_row(ui, "Font", &mut self.font, fonts);
    }
    pub fn paint(
        &self,
        p: &Painter,
        frame: Rect,
        center: egui::Pos2,
        elapsed: f32,
        len: f32,
    ) -> Rect {
        let shorter = frame.height().min(frame.width());
        let bounds = Rect::from_center_size(center, vec2(frame.width() * 0.90, shorter * 0.68));
        let p = p.with_clip_rect(bounds.intersect(frame));
        let steps = self.steps();
        let current = self.phase(elapsed, len) * steps as f32;
        let font = FontFamily::Name(crate::fonts::family_key(&self.font, self.weight).into());
        let loaded = p.fonts(|f| f.definitions().families.contains_key(&font));
        let font = if loaded {
            font
        } else {
            FontFamily::Proportional
        };
        let size = shorter
            * if self.kind == Kind::Number {
                0.155
            } else {
                0.13
            };
        let [r, g, b] = self.color;
        let mut hit = Rect::NOTHING;
        // At most seven rows are visible even for the longest roll.
        for step in
            (current.floor() as usize).saturating_sub(3)..=(current.ceil() as usize + 3).min(steps)
        {
            let distance = step as f32 - current;
            let offset = distance * self.spacing;
            let alpha = (1. - (offset.abs() / 2.25).powf(1.4)).clamp(0., 1.);
            if alpha <= 0. {
                continue;
            }
            let color = Color32::from_rgba_unmultiplied(r, g, b, (alpha * 255.).round() as u8);
            let text = self.label(step);
            let mut galley = p.layout_no_wrap(text.clone(), FontId::new(size, font.clone()), color);
            if galley.size().x > bounds.width() {
                let size = size * bounds.width() / galley.size().x;
                galley = p.layout_no_wrap(text, FontId::new(size, font.clone()), color);
            }
            let at = center + vec2(0., offset * size * 1.05);
            let squash = (1. / (1. + self.curve * offset * offset * 0.65)).max(0.16);
            let original = Rect::from_center_size(at, galley.size());
            let visible =
                Rect::from_center_size(at, galley.size() * vec2(1., squash)).intersect(bounds);
            if !visible.is_positive() {
                continue;
            }
            let first = p.add(egui::Shape::Noop);
            // If the chosen typeface is unavailable, vary stroke coverage on the bundled font.
            if !loaded && self.weight >= 600 {
                let offset = size * (self.weight - 500) as f32 / 30000.;
                p.galley(original.min + vec2(offset, 0.), galley.clone(), color);
            }
            p.galley(original.min, galley, color);
            if squash < 0.999 {
                map_shapes(&p, first, at, vec2(1., 0.), vec2(0., squash), true);
            }
            hit = hit.union(visible);
        }
        hit
    }
}
