use super::{Calendar, Diagram, MAX_BOXES, MAX_DEPTH, MONTH_NAMES, Organization, days_in_month};
use crate::project::ChartKind;
use egui::{Button, Color32, ComboBox, RichText, TextEdit, Ui, vec2};

const PALETTES: [(&str, [[u8; 3]; 5]); 6] = [
    (
        "Heat",
        [
            [249, 115, 22],
            [250, 182, 64],
            [234, 83, 100],
            [249, 207, 134],
            [212, 81, 67],
        ],
    ),
    (
        "Ocean",
        [
            [37, 99, 235],
            [56, 189, 248],
            [56, 245, 200],
            [97, 114, 235],
            [148, 211, 255],
        ],
    ),
    (
        "Emerald",
        [
            [5, 150, 105],
            [52, 211, 153],
            [190, 242, 100],
            [94, 234, 212],
            [163, 230, 53],
        ],
    ),
    (
        "Sunset",
        [
            [227, 178, 103],
            [236, 95, 158],
            [251, 217, 122],
            [224, 124, 97],
            [173, 111, 221],
        ],
    ),
    (
        "Indigo",
        [
            [99, 102, 241],
            [129, 140, 248],
            [192, 132, 252],
            [155, 190, 250],
            [247, 160, 224],
        ],
    ),
    (
        "Candy",
        [
            [236, 72, 153],
            [192, 132, 252],
            [111, 168, 245],
            [95, 208, 168],
            [251, 217, 122],
        ],
    ),
];

pub(crate) fn controls(ui: &mut Ui, kind: ChartKind, draft: &mut Option<Box<Diagram>>) {
    let data = draft.get_or_insert_with(|| Box::new(Diagram::new()));
    match kind {
        ChartKind::Organization => organization(ui, &mut data.organization),
        ChartKind::Calendar => calendar(ui, &mut data.calendar),
        _ => {}
    }
}

enum Edit {
    Child(usize),
    Indent(usize),
    Outdent(usize),
    Delete(usize),
}

fn organization(ui: &mut Ui, chart: &mut Organization) {
    let mut edit = None;
    for index in 0..chart.boxes.len() {
        let depth = chart.boxes[index].depth;
        let can_indent = chart.can_indent(index);
        ui.push_id(index, |ui| {
            ui.horizontal(|ui| {
                ui.add_space(f32::from(depth) * 7.);
                let room = (ui.available_width() - 115.).max(45.);
                ui.add(
                    TextEdit::singleline(&mut chart.boxes[index].text)
                        .desired_width(room)
                        .char_limit(160)
                        .hint_text("Box label"),
                );
                if ui
                    .add_enabled(
                        chart.boxes.len() < MAX_BOXES && depth < MAX_DEPTH,
                        Button::new(crate::theme::icon::PLUS),
                    )
                    .on_hover_text("Add a child box")
                    .clicked()
                {
                    edit = Some(Edit::Child(index));
                }
                if ui
                    .add_enabled(depth > 1, Button::new(crate::theme::icon::TEXT_OUTDENT))
                    .on_hover_text("Outdent")
                    .clicked()
                {
                    edit = Some(Edit::Outdent(index));
                }
                if ui
                    .add_enabled(can_indent, Button::new(crate::theme::icon::TEXT_INDENT))
                    .on_hover_text("Indent")
                    .clicked()
                {
                    edit = Some(Edit::Indent(index));
                }
                if ui
                    .add_enabled(index > 0, Button::new(crate::theme::icon::X))
                    .on_hover_text("Delete this box and its children")
                    .clicked()
                {
                    edit = Some(Edit::Delete(index));
                }
            });
        });
    }
    ui.horizontal(|ui| {
        if ui
            .add_enabled(chart.boxes.len() < MAX_BOXES, Button::new("Add a box"))
            .clicked()
        {
            edit = Some(Edit::Child(0));
        }
        ui.menu_button("Paste a list", |ui| {
            let list_id = ui.scope_id().with("outline_text");
            let error_id = ui.scope_id().with("outline_error");
            let (mut outline, mut error) = ui.data_mut(|data| {
                (
                    data.get_temp::<String>(list_id).unwrap_or_default(),
                    data.get_temp::<String>(error_id).unwrap_or_default(),
                )
            });
            ui.add(
                TextEdit::multiline(&mut outline)
                    .desired_width(285.)
                    .desired_rows(6)
                    .char_limit(10000),
            ).on_hover_text("One box per line. Indent with one tab or two spaces per level.");
            if !error.is_empty() {
                ui.colored_label(ui.visuals().error_fg_color, &error);
            }
            if ui.button("Apply to the list").clicked() {
                match chart.paste(&outline) {
                    Ok(()) => {
                        outline.clear();
                        error.clear();
                        ui.close();
                    }
                    Err(message) => error = message.into(),
                }
            }
            ui.data_mut(|data| {
                data.insert_temp(list_id, outline);
                data.insert_temp(error_id, error);
            });
        });
    });
    match edit {
        Some(Edit::Child(i)) => chart.add_child(i),
        Some(Edit::Indent(i)) => chart.indent(i),
        Some(Edit::Outdent(i)) => chart.outdent(i),
        Some(Edit::Delete(i)) => chart.delete(i),
        None => {}
    }
    ui.separator();
    if let Some(palette) = palettes(ui) {
        for (dst, rgb) in chart.colours[..3].iter_mut().zip(palette) {
            *dst = opaque(rgb);
        }
    }
    colours(
        ui,
        &mut chart.colours,
        &["Level 1", "Level 2", "Level 3", "Connector"],
    );
    ui.checkbox(&mut chart.gradient, "Gradient colour");
    ui.checkbox(&mut chart.border, "Cell border");
}

fn calendar(ui: &mut Ui, calendar: &mut Calendar) {
    ui.horizontal(|ui| {
        ui.label("Month");
        ComboBox::from_id_salt("calendar_month")
            .selected_text(MONTH_NAMES[usize::from(calendar.month - 1)])
            .show_ui(ui, |ui| {
                for (i, month) in MONTH_NAMES.into_iter().enumerate() {
                    ui.selectable_value(&mut calendar.month, i as u8 + 1, month);
                }
            });
        ui.label("Year");
        ui.add(egui::DragValue::new(&mut calendar.year).range(1..=9999));
    });
    let brush_id = ui.scope_id().with("calendar_mark_brush");
    let mut brush = ui.data_mut(|data| data.get_temp::<Option<u8>>(brush_id).unwrap_or(Some(0)));
    ui.horizontal_wrapped(|ui| {
        for i in 0..5u8 {
            let colour = swatch(calendar.colours[usize::from(i) + 1]);
            if ui
                .add(
                    Button::new(RichText::new(format!("Mark {}", i + 1)).color(ink(colour)))
                        .fill(colour)
                        .selected(brush == Some(i)),
                )
                .clicked()
            {
                brush = Some(i);
            }
        }
        ui.selectable_value(&mut brush, None, "Clear mark");
    });
    ui.data_mut(|data| data.insert_temp(brush_id, brush));
    egui::Grid::new("calendar_dates")
        .spacing(vec2(4., 4.))
        .show(ui, |ui| {
            for _ in 0..calendar.offset() {
                ui.label("");
            }
            for day in 1..=days_in_month(calendar.year, calendar.month) {
                let mut button = Button::new(day.to_string()).min_size(vec2(32., 24.));
                if let Some(mark) = calendar.mark(day) {
                    let colour = swatch(calendar.colours[usize::from(mark) + 1]);
                    button = Button::new(RichText::new(day.to_string()).color(ink(colour)))
                        .min_size(vec2(32., 24.))
                        .fill(colour);
                }
                let allowed = brush.is_none()
                    || calendar.marks.len() < super::MAX_MARKS
                    || calendar.mark(day).is_some();
                if ui.add_enabled(allowed, button).clicked() {
                    calendar.toggle(day, brush);
                }
                if (usize::from(day) + calendar.offset()).is_multiple_of(calendar.columns()) {
                    ui.end_row();
                }
            }
        });
    ui.checkbox(&mut calendar.weekdays, "Order by weekday");
    ui.separator();
    if let Some(palette) = palettes(ui) {
        calendar.colours[0] = opaque(palette[0]);
        for (dst, rgb) in calendar.colours[1..]
            .iter_mut()
            .zip(palette.into_iter().cycle().skip(1))
        {
            *dst = opaque(rgb);
        }
    }
    colours(
        ui,
        &mut calendar.colours,
        &[
            "Header bar",
            "Mark 1",
            "Mark 2",
            "Mark 3",
            "Mark 4",
            "Mark 5",
        ],
    );
}

fn palettes(ui: &mut Ui) -> Option<[[u8; 3]; 5]> {
    ui.horizontal_wrapped(|ui| {
        let mut selected = None;
        ui.label("Palette");
        for (name, colours) in PALETTES {
            if ui.small_button(name).clicked() {
                selected = Some(colours);
            }
        }
        selected
    })
    .inner
}

fn colours(ui: &mut Ui, colours: &mut [[u8; 4]], labels: &[&str]) {
    for (&label, value) in labels.iter().zip(colours) {
        ui.label(label);
        crate::inspector::colour_with_swatches(ui, label, value, &[]);
    }
}

fn swatch(colour: [u8; 4]) -> Color32 {
    Color32::from_rgb(colour[0], colour[1], colour[2])
}

pub(super) fn ink(colour: Color32) -> Color32 {
    let light =
        (u32::from(colour.r()) * 299 + u32::from(colour.g()) * 587 + u32::from(colour.b()) * 114)
            / 1000;
    if light > 137 {
        Color32::from_gray(20)
    } else {
        Color32::WHITE
    }
}

fn opaque([r, g, b]: [u8; 3]) -> [u8; 4] {
    [r, g, b, 255]
}
