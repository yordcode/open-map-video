//! Region data-card content, placement and rendering shared by preview/export.
use crate::project::{Ease, Region};
use egui::{Color32, FontId, Pos2, Rect, Stroke, Vec2};
use serde::{Deserialize, Serialize};
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum AreaUnit {
    #[default]
    Legacy,
    Auto,
    SquareMetres,
    Hectares,
    SquareKilometres,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum CardPlacement {
    #[default]
    Above,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
    Free,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct CardRow {
    pub label: String,
    pub value: String,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Timing {
    delay: f32,
    seconds: f32,
    ease: Ease,
    offset: f32,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            delay: 0.,
            seconds: 0.6,
            ease: Ease::InOut,
            offset: 0.,
        }
    }
}

impl Timing {
    pub(crate) fn progress(&self, elapsed: f32) -> f32 {
        let age = elapsed + self.offset - self.delay;
        if age < 0. {
            0.
        } else if self.seconds <= 0. {
            1.
        } else {
            crate::anim::ease(self.ease, age / self.seconds)
        }
    }

    pub(crate) fn entrance(&self) -> f32 {
        (self.delay + self.seconds - self.offset).max(0.)
    }

    fn normalize(&mut self) {
        let defaults = Self::default();
        for (value, max, fallback) in [
            (&mut self.delay, 60., defaults.delay),
            (&mut self.seconds, 30., defaults.seconds),
        ] {
            *value = if value.is_finite() {
                value.clamp(0., max)
            } else {
                fallback
            };
        }
        if !self.offset.is_finite() || self.offset < 0. {
            self.offset = 0.;
        }
    }

    fn inspector(&mut self, ui: &mut egui::Ui) {
        crate::theme::labeled(ui, "Card delay (s)", |ui| {
            ui.add(egui::Slider::new(&mut self.delay, 0. ..=60.))
        });
        crate::theme::labeled(ui, "Card fade in (s)", |ui| {
            ui.add(egui::Slider::new(&mut self.seconds, 0. ..=30.))
        });
        ui.label("Card easing");
        crate::inspector::area_easing(ui, &mut self.ease);
    }
}

pub(crate) fn advance_after_cut(region: &mut Region, elapsed: f32) {
    if let Some(timing) = &mut region.card.timing {
        timing.offset += elapsed;
    } else if elapsed < region.controls.delay {
        region.controls.delay -= elapsed;
    } else {
        region.card.timing = Some(Timing {
            delay: region.controls.delay,
            seconds: region.effect_dur,
            ease: region.controls.ease,
            offset: elapsed,
        });
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RegionCard {
    pub title: String,
    pub subtitle: String,
    pub show_area: bool,
    pub unit: AreaUnit,
    pub rows: Vec<CardRow>,
    pub placement: CardPlacement,
    pub pos: [f32; 2],
    pub scale: f32,
    pub light: bool,
    pub leader: bool,
    pub dot: bool,
    pub accent: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) timing: Option<Timing>,
}
impl Default for RegionCard {
    fn default() -> Self {
        Self {
            title: String::new(),
            subtitle: String::new(),
            show_area: true,
            unit: AreaUnit::Legacy,
            rows: vec![],
            placement: CardPlacement::Above,
            pos: [0.5, 0.5],
            scale: 1.0,
            light: false,
            leader: true,
            dot: true,
            accent: true,
            timing: None,
        }
    }
}
pub fn area_label(km: f64, unit: AreaUnit) -> String {
    match unit {
        AreaUnit::Legacy if km >= 100.0 => format!("{km:.0} km²"),
        AreaUnit::Legacy | AreaUnit::SquareKilometres => format!("{km:.1} km²"),
        AreaUnit::SquareMetres => format!("{:.0} m²", km * 1e6),
        AreaUnit::Hectares => format!("{:.0} ha", km * 100.0),
        AreaUnit::Auto => area_label(
            km,
            if km >= 1.0 {
                AreaUnit::SquareKilometres
            } else if km >= 0.01 {
                AreaUnit::Hectares
            } else {
                AreaUnit::SquareMetres
            },
        ),
    }
}
impl RegionCard {
    pub fn normalize(&mut self) {
        self.scale = if self.scale.is_finite() {
            self.scale.clamp(0.25, 4.0)
        } else {
            1.0
        };
        for v in &mut self.pos {
            *v = if v.is_finite() {
                v.clamp(0.0, 1.0)
            } else {
                0.5
            };
        }
        self.rows.truncate(20);
        if let Some(timing) = &mut self.timing {
            timing.normalize();
        }
    }
    pub fn bounds(&self, frame: Rect, above: Pos2, size: Vec2) -> Rect {
        let margin = frame.height() / 108.0;
        let min = match self.placement {
            CardPlacement::Above => above - Vec2::new(size.x / 2.0, size.y),
            CardPlacement::TopLeft => frame.min + Vec2::splat(margin),
            CardPlacement::TopRight => {
                Pos2::new(frame.right() - margin - size.x, frame.top() + margin)
            }
            CardPlacement::BottomLeft => {
                Pos2::new(frame.left() + margin, frame.bottom() - margin - size.y)
            }
            CardPlacement::BottomRight => frame.max - Vec2::splat(margin) - size,
            CardPlacement::Free => frame.min + frame.size() * Vec2::from(self.pos) - size / 2.0,
        };
        let min = Pos2::new(
            min.x
                .clamp(frame.left(), (frame.right() - size.x).max(frame.left())),
            min.y
                .clamp(frame.top(), (frame.bottom() - size.y).max(frame.top())),
        );
        Rect::from_min_size(min, size)
    }
}
pub fn paint(
    painter: &egui::Painter,
    frame: Rect,
    region: &crate::project::Region,
    center: Pos2,
    top: f32,
    enter: f32,
    k: f32,
) {
    let card = &region.card;
    let mut s = frame.height() / 1080.0 * card.scale;
    if frame.width() <= 0. || s <= 0. {
        return;
    }
    let text = if card.light {
        Color32::from_rgb(25, 28, 35)
    } else {
        Color32::WHITE
    };
    let muted = if card.light {
        Color32::from_gray(70)
    } else {
        Color32::from_gray(200)
    };
    let title = if card.title.is_empty() {
        &region.name
    } else {
        &card.title
    };
    let mut lines = vec![(title.to_owned(), 20.0, text)];
    if !card.subtitle.is_empty() {
        lines.push((card.subtitle.clone(), 15.0, muted));
    }
    if card.show_area && region.footage.is_none() {
        lines.push((
            area_label(crate::region::region_area_km2(region), card.unit),
            15.0,
            muted,
        ));
    }
    for row in &card.rows {
        lines.push((format!("{}: {}", row.label, row.value), 15.0, muted));
    }
    let max_size = frame.size();
    let layout = |scale: f32| {
        let pad = 10. * scale;
        let width = (max_size.x - 2. * pad).max(1.);
        let layouts = lines
            .iter()
            .map(|(text, size, color)| {
                painter.layout(
                    text.clone(),
                    FontId::proportional(size * scale),
                    color.gamma_multiply(k),
                    width,
                )
            })
            .collect::<Vec<_>>();
        let size = Vec2::new(
            layouts.iter().map(|g| g.size().x).fold(0., f32::max) + 2. * pad,
            layouts.iter().map(|g| g.size().y).sum::<f32>() + 2. * pad,
        );
        (layouts, size, pad)
    };
    let (mut layouts, mut size, mut pad) = layout(s);
    if size.y > max_size.y {
        s *= max_size.y / size.y;
        (layouts, size, pad) = layout(s);
    }
    let size = size.min(max_size);
    let above = Pos2::new(center.x, top - 34.0 * s + (1.0 - enter) * 12.0 * s);
    let bounds = card.bounds(frame, above, size);
    let accent = crate::scene::rgba(region.border, k);
    if card.leader {
        let end = Pos2::new(
            center.x.clamp(bounds.left(), bounds.right()),
            center.y.clamp(bounds.top(), bounds.bottom()),
        );
        painter.line_segment([center, end], Stroke::new(1.5 * s, accent));
    }
    if card.dot {
        painter.circle_filled(center, 3.5 * s, accent);
    }
    let bg = if card.light {
        Color32::from_rgba_unmultiplied(245, 246, 250, 225)
    } else {
        Color32::from_rgba_unmultiplied(20, 22, 28, 225)
    };
    painter.rect_filled(bounds, 8.0 * s, bg.gamma_multiply(k));
    if card.accent {
        painter.rect_filled(
            Rect::from_min_size(bounds.min, Vec2::new(4.0 * s, bounds.height())),
            2.0 * s,
            accent,
        );
    }
    let text_painter = painter.with_clip_rect(bounds);
    let mut at = bounds.min + Vec2::splat(pad);
    for galley in layouts {
        let height = galley.size().y;
        text_painter.galley(at, galley, Color32::WHITE);
        at.y += height;
    }
}
pub fn inspector(ui: &mut egui::Ui, region: &mut Region) {
    let geographic = region.footage.is_none();
    let card = &mut region.card;
    if crate::inspector::advanced(ui) {
        if let Some(timing) = &mut card.timing {
            timing.inspector(ui);
        } else if ui.button("Enable independent card timing").clicked() {
            card.timing = Some(Timing {
                delay: region.controls.delay,
                seconds: region.effect_dur,
                ease: region.controls.ease,
                offset: 0.,
            });
            ui.ctx().request_repaint();
        }
    }
    ui.label("Card title (empty uses region name)");
    ui.text_edit_singleline(&mut card.title);
    ui.label("Subtitle");
    ui.text_edit_singleline(&mut card.subtitle);
    ui.add_enabled_ui(geographic, |ui| {
        ui.checkbox(&mut card.show_area, "Show computed area");
        egui::ComboBox::from_id_salt("region_card_unit")
            .selected_text(format!("{:?}", card.unit))
            .show_ui(ui, |ui| {
                for (v, label) in [
                    (AreaUnit::Legacy, "Original km²"),
                    (AreaUnit::Auto, "Automatic"),
                    (AreaUnit::SquareMetres, "m²"),
                    (AreaUnit::Hectares, "ha"),
                    (AreaUnit::SquareKilometres, "km²"),
                ] {
                    ui.selectable_value(&mut card.unit, v, label);
                }
            });
    });
    egui::ComboBox::from_id_salt("region_card_place")
        .selected_text(format!("{:?}", card.placement))
        .show_ui(ui, |ui| {
            for (v, label) in [
                (CardPlacement::Above, "Above area"),
                (CardPlacement::TopLeft, "Top left"),
                (CardPlacement::TopRight, "Top right"),
                (CardPlacement::BottomLeft, "Bottom left"),
                (CardPlacement::BottomRight, "Bottom right"),
                (CardPlacement::Free, "Free position"),
            ] {
                ui.selectable_value(&mut card.placement, v, label);
            }
        });
    if card.placement == CardPlacement::Free {
        crate::theme::labeled(ui, "X", |ui| {
            ui.add(egui::Slider::new(&mut card.pos[0], 0.0..=1.0))
        });
        crate::theme::labeled(ui, "Y", |ui| {
            ui.add(egui::Slider::new(&mut card.pos[1], 0.0..=1.0))
        });
    }
    crate::theme::labeled(ui, "Card size", |ui| {
        ui.add(egui::Slider::new(&mut card.scale, 0.25..=4.0))
    });
    ui.checkbox(&mut card.light, "Light theme");
    ui.checkbox(&mut card.leader, "Leader line");
    ui.checkbox(&mut card.dot, "Anchor dot");
    ui.checkbox(&mut card.accent, "Accent strip");
    let mut remove = None;
    for (i, row) in card.rows.iter_mut().enumerate() {
        ui.push_id(i, |ui| {
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut row.label)
                        .desired_width(90.0)
                        .hint_text("Label"),
                );
                ui.add(
                    egui::TextEdit::singleline(&mut row.value)
                        .desired_width(110.0)
                        .hint_text("Value"),
                );
                if ui
                    .small_button(crate::theme::icon::X)
                    .on_hover_text("Remove")
                    .clicked()
                {
                    remove = Some(i);
                }
            });
        });
    }
    if let Some(i) = remove {
        card.rows.remove(i);
    }
    if ui
        .add_enabled(card.rows.len() < 20, egui::Button::new("Add row"))
        .clicked()
    {
        card.rows.push(CardRow::default());
    }
    card.normalize();
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn explicit_units_and_auto_thresholds() {
        assert_eq!(area_label(1.0, AreaUnit::SquareMetres), "1000000 m²");
        assert_eq!(area_label(1.0, AreaUnit::Hectares), "100 ha");
        assert_eq!(area_label(2.0, AreaUnit::SquareKilometres), "2.0 km²");
        assert_eq!(area_label(0.00001, AreaUnit::Auto), "10 m²");
        assert_eq!(area_label(0.01, AreaUnit::Auto), "1 ha");
    }
    #[test]
    fn card_bounds_stay_in_frame_at_each_corner() {
        let frame = egui::Rect::from_min_size(egui::pos2(30.0, 50.0), egui::vec2(800.0, 600.0));
        for placement in [
            CardPlacement::TopLeft,
            CardPlacement::TopRight,
            CardPlacement::BottomLeft,
            CardPlacement::BottomRight,
            CardPlacement::Free,
        ] {
            let card = RegionCard {
                placement,
                pos: [1.0, 1.0],
                ..Default::default()
            };
            let rect = card.bounds(frame, egui::pos2(400.0, 200.0), egui::vec2(220.0, 100.0));
            assert!(frame.contains_rect(rect), "{placement:?}: {rect:?}");
        }
    }
    #[test]
    fn a_long_free_position_card_wraps_inside_a_portrait_frame() {
        let frame = Rect::from_min_size(egui::pos2(8., 12.), egui::vec2(210., 400.));
        let mut region = crate::project::Region::new("Yangon".into(), vec![]);
        region.card.placement = CardPlacement::Free;
        region.card.pos = [1., 0.];
        region.card.scale = 3.;
        region.card.title = "Yangon River ferry crossings and neighbourhoods on both banks".into();
        region.card.subtitle = "Dala and downtown Yangon".into();
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(Default::default(), |ui| {
            paint(
                ui.painter(),
                frame,
                &region,
                frame.center(),
                frame.top(),
                1.,
                1.,
            );
        });
        output.textures_delta.clear();
        let background = output
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Rect(shape)
                    if shape.fill == Color32::from_rgba_unmultiplied(20, 22, 28, 225) =>
                {
                    Some(shape.rect)
                }
                _ => None,
            })
            .unwrap();
        assert!(frame.contains_rect(background), "{background:?}");
        assert!(output.shapes.iter().any(|s| matches!(&s.shape,
            egui::Shape::Text(text) if text.galley.job.text == region.card.title && text.galley.rows.len() > 1)));
    }

    #[test]
    fn legacy_defaults_and_custom_rows_roundtrip() {
        let mut card: RegionCard = serde_json::from_str("{}").unwrap();
        assert_eq!(card.placement, CardPlacement::Above);
        assert_eq!(card.unit, AreaUnit::Legacy);
        card.rows.push(CardRow {
            label: "Population".into(),
            value: "1,234".into(),
        });
        let copy: RegionCard =
            serde_json::from_str(&serde_json::to_string(&card).unwrap()).unwrap();
        assert_eq!(copy, card);
    }
}
