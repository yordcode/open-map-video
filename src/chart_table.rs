//! Chart data as a spreadsheet: labels down the first column, one column per series.

/// Labels, then each series as (name, values).
pub(crate) type Table = (Vec<String>, Vec<(String, Vec<f32>)>);

const MAX_ROWS: usize = 60;
const MAX_SERIES: usize = 8;

/// Table file extensions the import dialog offers.
pub(crate) const EXTENSIONS: [&str; 4] = ["csv", "tsv", "txt", "xlsx"];

/// A spreadsheet number: tolerates currency, percent, thousands spaces and a comma decimal.
pub(crate) fn number(cell: &str) -> f32 {
    let mut s: String = cell
        .chars()
        .filter(|c| !matches!(c, ' ' | '\u{a0}' | '$' | '€' | '£' | '฿' | '%'))
        .collect();
    s = if s.contains('.') {
        s.replace(',', "")
    } else {
        s.replace(',', ".")
    };
    s.parse()
        .ok()
        .filter(|v: &f32| v.is_finite())
        .unwrap_or(0.0)
}

/// First row: a corner cell then series names; each next row: a label then its values.
pub(crate) fn from_rows(rows: Vec<Vec<String>>) -> Option<Table> {
    let mut rows = rows
        .into_iter()
        .filter(|r| r.iter().any(|c| !c.trim().is_empty()));
    let head = rows.next()?;
    let body: Vec<Vec<String>> = rows.take(MAX_ROWS).collect();
    let width = body
        .iter()
        .chain([&head])
        .map(Vec::len)
        .max()?
        .min(MAX_SERIES + 1);
    if width < 2 || body.is_empty() {
        return None;
    }
    let cell = |r: &Vec<String>, c: usize| r.get(c).map_or("", |s| s.trim()).to_string();
    let labels = body.iter().map(|r| cell(r, 0)).collect();
    let series = (1..width)
        .map(|c| {
            let name = Some(cell(&head, c))
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| format!("Series {c}"));
            (name, body.iter().map(|r| number(&cell(r, c))).collect())
        })
        .collect();
    Some((labels, series))
}

/// Text copied from a spreadsheet or read from a CSV/TSV file.
pub(crate) fn parse_text(text: &str) -> Option<Table> {
    let first = text.lines().find(|l| !l.trim().is_empty())?;
    let delimiter = if first.contains('\t') {
        b'\t'
    } else if first.contains(';') && !first.contains(',') {
        b';'
    } else {
        b','
    };
    let rows = csv::ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .delimiter(delimiter)
        .from_reader(text.as_bytes())
        .records()
        .filter_map(Result::ok)
        .map(|r| r.iter().map(|c| c.trim().to_string()).collect())
        .collect();
    from_rows(rows)
}

/// Chart data is small; this bounds memory for a hostile file or a zip bomb.
const MAX_BYTES: u64 = 16 << 20;
const TOO_LARGE: &str = "The file is too large for a chart (over 16 MB)";

/// Read at most `MAX_BYTES` as text.
fn read_capped(reader: impl std::io::Read) -> Result<String, String> {
    use std::io::Read;
    let mut bytes = vec![];
    reader
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(TOO_LARGE.into());
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// A CSV, TSV, TXT or Excel (.xlsx, first sheet) file.
pub(crate) fn read_file(path: &std::path::Path) -> Result<Table, String> {
    let xlsx = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("xlsx"));
    let table = if xlsx {
        from_rows(xlsx_rows(path)?)
    } else {
        let text = read_capped(std::fs::File::open(path).map_err(|e| e.to_string())?)?;
        parse_text(text.trim_start_matches('\u{feff}'))
    };
    table.ok_or_else(|| "Needs a header row, then rows of a label and numbers".into())
}

fn xlsx_rows(path: &std::path::Path) -> Result<Vec<Vec<String>>, String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut zip =
        zip::ZipArchive::new(file).map_err(|_| "Not a readable Excel file".to_string())?;
    let mut read = |name: &str| -> Result<Option<String>, String> {
        match zip.by_name(name) {
            Ok(entry) => read_capped(entry).map(Some),
            Err(_) => Ok(None),
        }
    };
    let shared = read("xl/sharedStrings.xml")?
        .map(|x| shared_strings(&x))
        .unwrap_or_default();
    let sheet = read("xl/worksheets/sheet1.xml")?.ok_or("The workbook has no first sheet")?;
    Ok(sheet_rows(&sheet, &shared))
}

/// (text before, tag name, whole tag) for each `<…>` of machine-written XML.
fn tags(xml: &str) -> impl Iterator<Item = (&str, &str, &str)> {
    let mut rest = xml;
    std::iter::from_fn(move || {
        let open = rest.find('<')?;
        let close = open + rest[open..].find('>')?;
        let (text, tag) = (&rest[..open], &rest[open + 1..close]);
        rest = &rest[close + 1..];
        let name_end = tag
            .find(|c: char| c.is_whitespace() || c == '/')
            .filter(|&i| i > 0)
            .unwrap_or(tag.len());
        Some((text, &tag[..name_end], tag))
    })
}

fn attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let at = tag.find(&format!(" {name}=\""))? + name.len() + 3;
    Some(&tag[at..at + tag[at..].find('"')?])
}

fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let Some(end) = rest[i..].find(';').map(|e| i + e) else {
            break;
        };
        let entity = &rest[i + 1..end];
        let ch = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => entity
                .strip_prefix("#x")
                .map(|h| u32::from_str_radix(h, 16))
                .or_else(|| entity.strip_prefix('#').map(str::parse))
                .and_then(Result::ok)
                .and_then(char::from_u32),
        };
        match ch {
            Some(c) => out.push(c),
            None => out.push_str(&rest[i..=end]),
        }
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    out
}

fn shared_strings(xml: &str) -> Vec<String> {
    let (mut out, mut current, mut in_t, mut in_phonetic) =
        (Vec::new(), String::new(), false, false);
    for (text, name, _) in tags(xml) {
        if in_t && !in_phonetic {
            current.push_str(&unescape(text));
        }
        match name {
            "si" => current.clear(),
            "/si" => out.push(std::mem::take(&mut current)),
            "t" => in_t = true,
            "/t" => in_t = false,
            "rPh" => in_phonetic = true,
            "/rPh" => in_phonetic = false,
            _ => {}
        }
    }
    out
}

fn sheet_rows(xml: &str, shared: &[String]) -> Vec<Vec<String>> {
    let mut rows: Vec<Vec<String>> = Vec::new();
    let (mut at, mut kind, mut value, mut in_value) = ((0, 0), String::new(), String::new(), false);
    for (text, name, tag) in tags(xml) {
        if in_value {
            value.push_str(&unescape(text));
        }
        match name {
            "c" => {
                let reference = attr(tag, "r").unwrap_or("");
                let letters = reference.chars().take_while(char::is_ascii_alphabetic);
                let col = letters.fold(0usize, |n, c| {
                    n * 26 + (c.to_ascii_uppercase() as usize - 'A' as usize + 1)
                });
                let row: usize = reference
                    .trim_start_matches(|c: char| c.is_ascii_alphabetic())
                    .parse()
                    .unwrap_or(0);
                at = (row.saturating_sub(1), col.saturating_sub(1));
                kind = attr(tag, "t").unwrap_or("").to_string();
                value.clear();
                if tag.ends_with('/') {
                    continue;
                }
            }
            "v" | "t" => in_value = true,
            "/v" | "/t" => in_value = false,
            "/c" if at.0 <= MAX_ROWS && at.1 <= MAX_SERIES => {
                let cell = if kind == "s" {
                    value
                        .trim()
                        .parse::<usize>()
                        .ok()
                        .and_then(|i| shared.get(i).cloned())
                        .unwrap_or_default()
                } else {
                    std::mem::take(&mut value)
                };
                if rows.len() <= at.0 {
                    rows.resize(at.0 + 1, Vec::new());
                }
                let row = &mut rows[at.0];
                if row.len() <= at.1 {
                    row.resize(at.1 + 1, String::new());
                }
                row[at.1] = cell;
            }
            _ => {}
        }
    }
    rows
}

use crate::project::Series;
use egui::{Color32, FontId, Rect, Sense, TextEdit, Ui, vec2};

/// A row or a series column picked by its number or letter.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Selected {
    Row(usize),
    Column(usize),
}

fn swatch(k: usize) -> [u8; 4] {
    let [r, g, b] = crate::project::hue(k * 5);
    [r, g, b, 255]
}

/// Replaces the data with an imported table; columns keep the colours they had.
pub(crate) fn apply((new_labels, rows): Table, labels: &mut Vec<String>, series: &mut Vec<Series>) {
    *labels = new_labels;
    let colors: Vec<[u8; 4]> = series.iter().map(|s| s.color).collect();
    *series = rows
        .into_iter()
        .enumerate()
        .map(|(k, (name, values))| Series {
            name,
            color: colors.get(k).copied().unwrap_or_else(|| swatch(k)),
            values,
        })
        .collect();
}

pub(crate) fn add_row(labels: &mut Vec<String>, series: &mut [Series]) {
    if labels.len() < MAX_ROWS {
        labels.push(format!("Item {}", labels.len() + 1));
        for s in series {
            s.values.resize(labels.len(), 0.0);
        }
    }
}

pub(crate) fn add_col(labels: &[String], series: &mut Vec<Series>) {
    if series.len() < MAX_SERIES {
        series.push(Series {
            name: format!("Series {}", series.len() + 1),
            color: swatch(series.len()),
            values: vec![0.0; labels.len()],
        });
    }
}

pub(crate) fn delete(selected: Selected, labels: &mut Vec<String>, series: &mut Vec<Series>) {
    match selected {
        Selected::Row(i) if i < labels.len() && labels.len() > 1 => {
            labels.remove(i);
            for s in series {
                if i < s.values.len() {
                    s.values.remove(i);
                }
            }
        }
        Selected::Column(k) if k < series.len() && series.len() > 1 => {
            series.remove(k);
        }
        _ => {}
    }
}

const ROW_H: f32 = 26.;
const NUMBER_W: f32 = 34.;
const LABEL_MIN: f32 = 80.;
const VALUE_MIN: f32 = 56.;

fn letter(i: usize) -> String {
    char::from(b'A' + (i % 26) as u8).to_string()
}

/// Paints one spreadsheet cell and returns the area inside its padding.
fn cell(ui: &mut Ui, width: f32, fill: Color32, sense: Sense) -> (Rect, egui::Response) {
    let (rect, response) = ui.allocate_exact_size(vec2(width, ROW_H), sense);
    let stroke = ui.visuals().widgets.noninteractive.bg_stroke;
    ui.painter().rect_filled(rect, 0., fill);
    ui.painter()
        .rect_stroke(rect, 0., stroke, egui::StrokeKind::Inside);
    (rect.shrink2(vec2(7., 2.)), response)
}

fn text_cell(ui: &mut Ui, inner: Rect, text: &mut String, id: egui::Id) -> egui::Response {
    // a detached child so the cell's widget never moves the row layout
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(inner)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    child.add(
        TextEdit::singleline(text)
            .id(id)
            .frame(egui::Frame::NONE)
            .font(FontId::monospace(13.))
            .desired_width(inner.width()),
    )
}

/// A number typed as text; the text is kept while the cell has focus so "1." or "-" can be typed.
fn number_cell(ui: &mut Ui, inner: Rect, value: &mut f32, id: egui::Id) {
    let focused = ui.memory(|m| m.has_focus(id));
    let shown = || format!("{value}");
    let mut text = if focused {
        ui.data(|d| d.get_temp(id)).unwrap_or_else(shown)
    } else {
        shown()
    };
    let response = text_cell(ui, inner, &mut text, id);
    if response.changed() {
        *value = number(&text);
    }
    if response.has_focus() {
        ui.data_mut(|d| d.insert_temp(id, text));
    } else {
        ui.data_mut(|d| d.remove::<String>(id));
    }
}

/// The chart's data as a small spreadsheet with a toolbar to add, delete, paste and import.
pub(crate) fn editor(
    ui: &mut Ui,
    labels: &mut Vec<String>,
    series: &mut Vec<Series>,
    kind: crate::project::ChartKind,
) {
    let id = ui.scope_id().with("chart_table");
    let mut selected = ui
        .data(|d| d.get_temp::<Option<Selected>>(id.with("selected")))
        .flatten();
    let columns = if kind.multi() {
        series.len()
    } else {
        series.len().min(1)
    };
    ui.horizontal(|ui| {
        if ui
            .add_enabled(labels.len() < MAX_ROWS, egui::Button::new("+ Row"))
            .clicked()
        {
            add_row(labels, series);
        }
        if kind.multi()
            && ui
                .add_enabled(series.len() < MAX_SERIES, egui::Button::new("+ Col"))
                .clicked()
        {
            add_col(labels, series);
        }
        if ui
            .button("Import file…")
            .on_hover_text(
                "CSV, TSV, TXT or Excel (.xlsx): a header row, then a label and numbers per row",
            )
            .clicked()
            && let Some(path) = rfd::FileDialog::new()
                .add_filter("Tables", &EXTENSIONS)
                .pick_file()
        {
            let result = read_file(&path).map(|table| apply(table, labels, series));
            ui.data_mut(|d| d.insert_temp(id.with("error"), result.err()));
        }
        let paste_id = id.with("paste");
        let mut paste = ui
            .data(|d| d.get_temp::<Option<String>>(paste_id))
            .flatten();
        if ui
            .selectable_label(paste.is_some(), "Paste…")
            .on_hover_text("Paste cells copied from Excel, Numbers or Sheets")
            .clicked()
        {
            paste = if paste.is_some() {
                None
            } else {
                Some(String::new())
            };
        }
        let deletable = match selected {
            Some(Selected::Row(_)) => labels.len() > 1,
            Some(Selected::Column(_)) => series.len() > 1,
            None => false,
        };
        let trash = ui.add_enabled_ui(deletable, |ui| {
            crate::theme::icon_button(
                ui,
                crate::theme::icon::TRASH,
                "Delete the selected row or column",
            )
        });
        if trash.inner.clicked()
            && let Some(s) = selected.take()
        {
            delete(s, labels, series);
        }
        ui.data_mut(|d| d.insert_temp(paste_id, paste));
    });
    if let Some(Some(error)) = ui.data(|d| d.get_temp::<Option<String>>(id.with("error"))) {
        ui.colored_label(ui.visuals().error_fg_color, error);
    }
    paste_box(ui, id.with("paste"), labels, series);

    let visuals = ui.visuals().clone();
    let (body, header, picked) = (
        visuals.extreme_bg_color,
        visuals.faint_bg_color,
        visuals.selection.bg_fill,
    );
    let weak = visuals.weak_text_color();
    // The table fills the panel's width: the label column takes half again a value column's share.
    let spare = (ui.available_width() - NUMBER_W).max(0.);
    let share = spare / (1.5 + columns as f32);
    let (label_w, value_w) = ((share * 1.5).max(LABEL_MIN).floor(), share.max(VALUE_MIN).floor());
    // No inner scroll: the table grows with its rows and columns, and the panel scrolls.
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = vec2(0., 0.);
        let mono = FontId::monospace(12.);
        let centered = |ui: &mut Ui, r: Rect, text: &str, color| {
            ui.painter().text(
                r.center(),
                egui::Align2::CENTER_CENTER,
                text,
                mono.clone(),
                color,
            );
        };
        // column letters: click one to select that series column
        ui.horizontal(|ui| {
            cell(ui, NUMBER_W, header, Sense::hover());
            let (r, _) = cell(ui, label_w, header, Sense::hover());
            centered(ui, r, "A", weak);
            for k in 0..columns {
                let on = selected == Some(Selected::Column(k));
                let (r, response) = cell(
                    ui,
                    value_w,
                    if on { picked } else { header },
                    Sense::click(),
                );
                centered(ui, r, &letter(k + 1), weak);
                response.widget_info(|| {
                    egui::WidgetInfo::selected(
                        egui::Role::Button,
                        true,
                        on,
                        format!("Column {}", letter(k + 1)),
                    )
                });
                if response.clicked() {
                    selected = if on { None } else { Some(Selected::Column(k)) };
                }
            }
        });
        // header: series names with their colour
        ui.horizontal(|ui| {
            cell(ui, NUMBER_W, header, Sense::hover());
            let (r, _) = cell(ui, label_w, header, Sense::hover());
            ui.painter().text(
                r.left_center(),
                egui::Align2::LEFT_CENTER,
                "label",
                mono.clone(),
                weak,
            );
            for (k, s) in series.iter_mut().take(columns).enumerate() {
                let on = selected == Some(Selected::Column(k));
                let (r, _) = cell(
                    ui,
                    value_w,
                    if on { picked } else { header },
                    Sense::hover(),
                );
                let mut c = [s.color[0], s.color[1], s.color[2]];
                let dot = Rect::from_min_size(r.left_center() - vec2(0., 7.), vec2(14., 14.));
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(dot));
                child.spacing_mut().interact_size = vec2(14., 14.);
                if crate::theme::colour_button_srgb(&mut child, &mut c).changed() {
                    s.color = [c[0], c[1], c[2], 255];
                }
                text_cell(
                    ui,
                    Rect::from_min_max(r.min + vec2(34., 0.), r.max),
                    &mut s.name,
                    id.with(("name", k)),
                );
            }
        });
        for (i, label) in labels.iter_mut().enumerate() {
            let on = selected == Some(Selected::Row(i));
            ui.horizontal(|ui| {
                let (r, response) = cell(
                    ui,
                    NUMBER_W,
                    if on { picked } else { header },
                    Sense::click(),
                );
                centered(ui, r, &(i + 1).to_string(), weak);
                response.widget_info(|| {
                    egui::WidgetInfo::selected(
                        egui::Role::Button,
                        true,
                        on,
                        format!("Row {}", i + 1),
                    )
                });
                if response.clicked() {
                    selected = if on { None } else { Some(Selected::Row(i)) };
                }
                let fill = if on { picked } else { body };
                let (r, _) = cell(ui, label_w, fill, Sense::hover());
                text_cell(ui, r, label, id.with(("label", i)));
                for (k, s) in series.iter_mut().take(columns).enumerate() {
                    let fill = if on || selected == Some(Selected::Column(k)) {
                        picked
                    } else {
                        body
                    };
                    let (r, _) = cell(ui, value_w, fill, Sense::hover());
                    if let Some(v) = s.values.get_mut(i) {
                        number_cell(ui, r, v, id.with(("value", i, k)));
                    }
                }
            });
        }
    });
    ui.data_mut(|d| d.insert_temp(id.with("selected"), selected));
}

/// Text pasted from a spreadsheet, shown while "Paste…" is on.
fn paste_box(ui: &mut Ui, paste_id: egui::Id, labels: &mut Vec<String>, series: &mut Vec<Series>) {
    let Some(mut text) = ui
        .data(|d| d.get_temp::<Option<String>>(paste_id))
        .flatten()
    else {
        return;
    };
    ui.add(
        TextEdit::multiline(&mut text)
            .desired_rows(4)
            .desired_width(f32::INFINITY)
            .font(FontId::monospace(12.))
            .hint_text("Copy cells in Excel, Numbers or Sheets and paste them here (Cmd+V)"),
    );
    let parsed = parse_text(&text);
    let mut done = false;
    ui.horizontal(|ui| {
        if ui
            .add_enabled(parsed.is_some(), egui::Button::new("Use this data"))
            .clicked()
            && let Some(table) = parsed
        {
            apply(table, labels, series);
            done = true;
        } else if !text.trim().is_empty() && parse_text(&text).is_none() {
            ui.colored_label(
                ui.visuals().error_fg_color,
                "Needs a header row, then rows of a label and numbers",
            );
        }
    });
    ui.data_mut(|d| d.insert_temp(paste_id, (!done).then_some(text)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_fills_the_panel_width() {
        let ctx = egui::Context::default();
        let (mut labels, mut series) = data();
        for width in [420., 360.] {
            let mut right = 0.;
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                ui.set_max_width(width);
                editor(ui, &mut labels, &mut series, crate::project::ChartKind::GroupedBars);
                right = ui.min_rect().right();
            });
            out.textures_delta.clear();
            assert!((right - width).abs() <= 4., "{width}: table ends at {right}");
        }
    }

    #[test]
    fn clicking_a_row_number_then_trash_deletes_that_row() {
        use crate::gallery::tests::{center, input};
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let (mut labels, mut series) = data();
        let mut run = |pointer| {
            let mut out = ctx.run_ui(input(pointer), |ui| {
                editor(
                    ui,
                    &mut labels,
                    &mut series,
                    crate::project::ChartKind::GroupedBars,
                )
            });
            out.textures_delta.clear();
            out.platform_output.accesskit_update.unwrap()
        };
        let tree = run(None);
        center(&tree, "+ Row");
        center(&tree, "+ Col");
        center(&tree, "Column C");
        for label in ["Row 1", "Delete the selected row or column"] {
            let at = center(&run(None), label);
            run(Some((at, true)));
            run(Some((at, false)));
        }
        drop(run);
        assert_eq!(labels, ["B"]);
        assert_eq!(series[1].values, [4.]);
    }

    #[test]
    fn pasted_rows_become_labels_and_series_columns() {
        let (labels, series) =
            parse_text("body\tgravity\nMercury\t3.7\nVenus\t8.87\nMoon\t\n").unwrap();
        assert_eq!(labels, ["Mercury", "Venus", "Moon"]);
        assert_eq!(series, [("gravity".to_string(), vec![3.7, 8.87, 0.0])]);
        let (labels, series) =
            parse_text("program,nasa,esa\n\"Human Flight\",\"8,5\",1.8\nScience,3.8,$1 200\n")
                .unwrap();
        assert_eq!(labels, ["Human Flight", "Science"]);
        assert_eq!(
            series[0],
            ("nasa".to_string(), vec![8.5, 3.8]),
            "quoted cells and comma decimals"
        );
        assert_eq!(
            series[1].1,
            vec![1.8, 1200.0],
            "currency and thousands spaces"
        );
        assert!(parse_text("just text").is_none());
    }

    fn data() -> (Vec<String>, Vec<crate::project::Series>) {
        let s = |name: &str, color, values: Vec<f32>| crate::project::Series {
            name: name.into(),
            color,
            values,
        };
        (
            vec!["A".into(), "B".into()],
            vec![
                s("x", [1, 2, 3, 255], vec![1., 2.]),
                s("y", [4, 5, 6, 255], vec![3., 4.]),
            ],
        )
    }

    #[test]
    fn import_replaces_data_but_keeps_column_colours() {
        let (mut labels, mut series) = data();
        apply(
            (
                vec!["Mars".into()],
                vec![
                    ("g".into(), vec![3.7]),
                    ("h".into(), vec![1.]),
                    ("i".into(), vec![2.]),
                ],
            ),
            &mut labels,
            &mut series,
        );
        assert_eq!(labels, ["Mars"]);
        assert_eq!(
            series.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(),
            ["g", "h", "i"]
        );
        assert_eq!(
            (series[0].color, series[1].color),
            ([1, 2, 3, 255], [4, 5, 6, 255])
        );
        assert_eq!(series[2].values, [2.]);
    }

    #[test]
    fn rows_and_columns_add_and_delete_but_never_empty() {
        let (mut labels, mut series) = data();
        add_row(&mut labels, &mut series);
        assert_eq!((labels.len(), series[1].values.len()), (3, 3));
        add_col(&labels, &mut series);
        assert_eq!((series.len(), series[2].values.len()), (3, 3));
        delete(Selected::Row(0), &mut labels, &mut series);
        assert_eq!(
            (labels[0].as_str(), series[0].values.as_slice()),
            ("B", [2., 0.].as_slice())
        );
        delete(Selected::Column(0), &mut labels, &mut series);
        assert_eq!(series[0].name, "y");
        for _ in 0..5 {
            delete(Selected::Row(0), &mut labels, &mut series);
            delete(Selected::Column(0), &mut labels, &mut series);
        }
        assert_eq!(
            (labels.len(), series.len()),
            (1, 1),
            "the last row and column stay"
        );
    }

    #[test]
    fn xlsx_first_sheet_reads_shared_and_inline_strings() {
        use std::io::Write;
        let path = std::env::temp_dir().join("chart_table_test.xlsx");
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        let opts = zip::write::SimpleFileOptions::default();
        zip.start_file("xl/sharedStrings.xml", opts).unwrap();
        zip.write_all(br#"<sst><si><t>item</t></si><si><r><t>Fresh </t></r><r><t>Food</t></r></si><si><t>R&amp;D</t></si></sst>"#).unwrap();
        zip.start_file("xl/worksheets/sheet1.xml", opts).unwrap();
        zip.write_all(br#"<worksheet><sheetData>
            <row r="1"><c r="A1" t="s"><v>0</v></c><c r="C1" t="inlineStr"><is><t>percent</t></is></c></row>
            <row r="2"><c r="A2" t="s"><v>1</v></c><c r="C2"><v>28</v></c></row>
            <row r="3"><c r="A3" t="s"><v>2</v></c><c r="C3"><v>24.5</v></c></row>
        </sheetData></worksheet>"#).unwrap();
        zip.finish().unwrap();
        let (labels, series) = read_file(&path).unwrap();
        assert_eq!(labels, ["Fresh Food", "R&D"]);
        assert_eq!(
            series,
            [
                ("Series 1".to_string(), vec![0.0, 0.0]),
                ("percent".to_string(), vec![28.0, 24.5])
            ]
        );
        std::fs::remove_file(path).ok();
    }

    #[test]
    fn xlsx_zip_bomb_is_refused_not_inflated() {
        use std::io::Write;
        let path = std::env::temp_dir().join(format!("chart_table_bomb_{}.xlsx", std::process::id()));
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        zip.start_file("xl/worksheets/sheet1.xml", zip::write::SimpleFileOptions::default()).unwrap();
        let zeros = vec![b' '; 1 << 20];
        for _ in 0..17 {
            zip.write_all(&zeros).unwrap();
        }
        zip.finish().unwrap();
        assert_eq!(read_file(&path).unwrap_err(), TOO_LARGE);
        std::fs::remove_file(path).ok();
    }
}
