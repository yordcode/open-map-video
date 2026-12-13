use super::{Calendar, Diagram, Organization, controls::ink, days_in_month};
use crate::project::{ChartAnim, ChartKind, TextAlign, TextStyle};
use crate::scene::{draw_styled, rgba, styled};
use egui::{Color32, Mesh, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2, pos2, vec2};
use unicode_segmentation::UnicodeSegmentation;

pub(crate) struct Frame<'a> {
    pub bounds: Rect,
    pub title: &'a str,
    pub style: &'a TextStyle,
    pub font: f32,
    pub text: Color32,
    pub opacity: f32,
    pub age: f32,
    pub duration: f32,
    pub animation: ChartAnim,
}

pub(crate) fn paint(painter: &Painter, kind: ChartKind, data: &Diagram, frame: &Frame<'_>) {
    let area = frame.bounds.shrink(
        10_f32
            .min(frame.bounds.height() * 0.05)
            .min(frame.bounds.width() * 0.05),
    );
    if !area.is_positive() || area.width().min(area.height()) < 8. {
        return;
    }
    match kind {
        ChartKind::Organization => organization(painter, &data.organization, area, frame),
        ChartKind::Calendar => calendar(painter, &data.calendar, area, frame),
        _ => {}
    }
}

impl Frame<'_> {
    fn reveal(&self, index: usize, count: usize, length: f32) -> f32 {
        if self.animation != ChartAnim::Grow {
            return 1.;
        }
        let advance = (self.age / length.min(self.duration * 0.78).max(0.02)) * count as f32;
        (advance - index as f32).clamp(0., 1.)
    }

    fn colour(&self, rgb: [u8; 4], show: f32) -> Color32 {
        rgba(rgb, self.opacity * show)
    }
}

/// A subtree gets one column per leaf. The parent is centred over its descendants.
fn boxes(chart: &Organization, area: Rect) -> Vec<Rect> {
    let parents: Vec<_> = (0..chart.boxes.len()).map(|i| chart.parent(i)).collect();
    let max_depth = chart.boxes.iter().map(|b| b.depth).max().unwrap_or(0);
    let mut widths = vec![0usize; chart.boxes.len()];
    for i in (0..widths.len()).rev() {
        widths[i] = widths[i].max(1);
        if let Some(parent) = parents[i] {
            widths[parent] += widths[i];
        }
    }
    let x = area.width() / widths.first().copied().unwrap_or(1) as f32;
    let y = area.height() / (f32::from(max_depth) + 1.);
    let mut cursor = vec![0usize; widths.len()];
    chart
        .boxes
        .iter()
        .enumerate()
        .map(|(i, node)| {
            let left = parents[i].map_or(0, |parent| {
                let left = cursor[parent];
                cursor[parent] += widths[i];
                left
            });
            cursor[i] = left;
            let center = area.min
                + vec2(
                    x * (left as f32 + widths[i] as f32 / 2.),
                    y * (f32::from(node.depth) + 0.5),
                );
            Rect::from_center_size(center, vec2(x * 0.88, (y * 0.61).min(x * 0.58)))
        })
        .collect()
}

fn organization(painter: &Painter, chart: &Organization, mut area: Rect, frame: &Frame<'_>) {
    if !frame.title.is_empty() {
        let height = (frame.font * 1.9).min(area.height() * 0.18);
        let title = Rect::from_min_size(area.min, vec2(area.width(), height));
        fitted_text(
            painter,
            title,
            frame.title,
            frame.font * 1.15,
            frame.text,
            frame.style,
            frame.style.align,
        );
        area.min.y += height;
    }
    let boxes = boxes(chart, area);
    let mut ordered: Vec<_> = (0..boxes.len()).collect();
    ordered.sort_by_key(|&i| chart.boxes[i].depth);
    let mut alpha = vec![0.; boxes.len()];
    for (rank, &i) in ordered.iter().enumerate() {
        alpha[i] = frame.reveal(rank, boxes.len(), 1.95);
    }
    for (index, child) in boxes.iter().enumerate() {
        if alpha[index] > 0.
            && let Some(parent) = chart.parent(index)
        {
            let a = boxes[parent].center_bottom();
            let b = child.center_top();
            let mid = (a.y + b.y) / 2.;
            painter.add(Shape::line(
                vec![a, pos2(a.x, mid), pos2(b.x, mid), b],
                Stroke::new(
                    (area.width() / 290.).clamp(0.7, 3.),
                    frame.colour(chart.colours[3], alpha[index]),
                ),
            ));
        }
    }
    for (index, rect) in boxes.into_iter().enumerate() {
        let amount = alpha[index];
        if amount <= 0. {
            continue;
        }
        let node = &chart.boxes[index];
        let colour = chart.colours[usize::from(node.depth).min(2)];
        let body = frame.colour(colour, amount);
        let round = rect.height() * 0.14;
        if chart.gradient {
            let mut top = colour;
            for channel in &mut top[..3] {
                *channel = (*channel as f32 * 0.74 + 255. * 0.26) as u8;
            }
            let mut mesh = Mesh::default();
            for (point, fill) in [
                (rect.left_top(), top),
                (rect.right_top(), top),
                (rect.right_bottom(), colour),
                (rect.left_bottom(), colour),
            ] {
                mesh.colored_vertex(point, frame.colour(fill, amount));
            }
            mesh.add_triangle(0, 1, 2);
            mesh.add_triangle(0, 2, 3);
            painter.add(Shape::mesh(mesh));
        } else {
            painter.rect_filled(rect, round, body);
        }
        if chart.border {
            painter.rect_stroke(
                rect,
                if chart.gradient { 0. } else { round },
                Stroke::new(0.8, frame.text.gamma_multiply(0.55 * amount)),
                StrokeKind::Inside,
            );
        }
        let color = ink(rgba(colour, 1.)).gamma_multiply(frame.opacity * amount);
        fitted_text(
            painter,
            rect.shrink2(rect.size() * 0.11),
            &node.text,
            frame.font * 0.90,
            color,
            frame.style,
            TextAlign::Center,
        );
    }
}

fn calendar(painter: &Painter, data: &Calendar, area: Rect, frame: &Frame<'_>) {
    let header_height = (area.height() * 0.16).min(area.width() * 0.25);
    let header = Rect::from_min_size(area.min, vec2(area.width(), header_height));
    painter.rect_filled(
        header,
        header_height * 0.11,
        frame.colour(data.colours[0], 1.),
    );
    let default_title = data.title();
    let title = if frame.title.is_empty() {
        &default_title
    } else {
        frame.title
    };
    fitted_text(
        painter,
        header.shrink2(header.size() * 0.09),
        title,
        frame.font * 1.25,
        ink(rgba(data.colours[0], 1.)).gamma_multiply(frame.opacity),
        frame.style,
        TextAlign::Center,
    );

    let days = usize::from(days_in_month(data.year, data.month));
    let offset = data.offset();
    let cols = data.columns();
    let rows = (days + offset).div_ceil(cols).max(1);
    let weekdays_height = if data.weekdays {
        header_height * 0.43
    } else {
        0.
    };
    let grid = Rect::from_min_max(
        pos2(area.left(), header.bottom() + weekdays_height),
        area.max,
    );
    if !grid.is_positive() {
        return;
    }
    let column = grid.width() / cols as f32;
    let row = grid.height() / rows as f32;
    let tick = Stroke::new(0.65, frame.text.gamma_multiply(0.15));
    for i in 0..=cols {
        painter.vline(grid.left() + i as f32 * column, grid.y_range(), tick);
    }
    for i in 0..=rows {
        painter.hline(grid.x_range(), grid.top() + i as f32 * row, tick);
    }
    if data.weekdays {
        for (i, text) in ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"]
            .into_iter()
            .enumerate()
        {
            let slot = Rect::from_min_size(
                pos2(grid.left() + i as f32 * column, header.bottom()),
                vec2(column, weekdays_height),
            );
            fitted_text(
                painter,
                slot,
                text,
                frame.font * 0.54,
                frame.text,
                frame.style,
                TextAlign::Center,
            );
        }
    }
    for index in 0..days {
        let amount = frame.reveal(index, days, 3.35);
        if amount <= 0. {
            continue;
        }
        let cell = index + offset;
        let center = grid.min
            + vec2((cell % cols) as f32 + 0.5, (cell / cols) as f32 + 0.5) * vec2(column, row);
        let radius = column.min(row) * 0.34 * (0.65 + 0.35 * amount);
        let mark = data
            .mark(index as u8 + 1)
            .map(|mark| data.colours[usize::from(mark) + 1]);
        let fill = mark.map_or(frame.text.gamma_multiply(0.13 * amount), |color| {
            frame.colour(color, amount)
        });
        painter.circle_filled(center, radius, fill);
        let text = mark.map_or(frame.text, |colour| {
            ink(rgba(colour, 1.)).gamma_multiply(frame.opacity)
        });
        let slot = Rect::from_center_size(center, Vec2::splat(radius * 1.55));
        fitted_text(
            painter,
            slot,
            &(index + 1).to_string(),
            frame.font * 0.8,
            text.gamma_multiply(amount),
            frame.style,
            TextAlign::Center,
        );
    }
}

fn fitted_text(
    painter: &Painter,
    area: Rect,
    value: &str,
    px: f32,
    colour: Color32,
    style: &TextStyle,
    align: TextAlign,
) {
    if value.is_empty() || !area.is_positive() {
        return;
    }
    let line = TextStyle {
        align: TextAlign::Left,
        ..style.clone()
    };
    let size = px.min(area.height() * 0.74).max(1.);
    let layout =
        |text: &str, size| styled(painter, text, size, colour, f32::INFINITY, &line, "", 1.);
    let (mut galley, mut bold) = layout(value, size);
    let fit = (area.width() / galley.size().x.max(1.)).min(area.height() / galley.size().y.max(1.));
    let size = size.min((size * fit * 0.96).max(6.));
    if fit < 1. {
        (galley, bold) = layout(value, size);
    }
    if galley.size().x > area.width() {
        let graphemes: Vec<_> = value.grapheme_indices(true).map(|(byte, _)| byte).collect();
        let mut lo = 0;
        let mut hi = graphemes.len();
        while lo < hi {
            let mid = (lo + hi) / 2;
            let prefix = format!("{}…", &value[..graphemes[mid]]);
            if layout(&prefix, size).0.size().x <= area.width() {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        let prefix = format!("{}…", &value[..graphemes[lo.saturating_sub(1)]]);
        (galley, bold) = layout(&prefix, size);
    }
    if galley.size().x <= area.width() && galley.size().y <= area.height() {
        let left = match align {
            TextAlign::Left => area.left(),
            TextAlign::Center => area.center().x - galley.size().x / 2.,
            TextAlign::Right => area.right() - galley.size().x,
        };
        let top = area.center().y - galley.size().y / 2.;
        draw_styled(painter, Pos2::new(left, top), galley, bold, size, None);
    }
}
