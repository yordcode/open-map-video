//! Typed data and layout for chart diagrams.
use crate::project::ChartKind;
use serde::{Deserialize, Serialize};

mod controls;
mod render;
pub(crate) use controls::controls;
pub(crate) use render::{Frame, paint};

const MAX_BOXES: usize = 48;
const MAX_DEPTH: u8 = 8;
const MAX_MARKS: usize = 512;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Diagram {
    organization: Organization,
    calendar: Calendar,
}

impl Diagram {
    pub(crate) fn new() -> Self {
        let (year, month) = current_month();
        Self {
            calendar: Calendar {
                year,
                month,
                ..Default::default()
            },
            ..Default::default()
        }
    }

    pub(crate) fn organization_labels(&mut self) -> impl Iterator<Item = &mut String> {
        self.organization
            .boxes
            .iter_mut()
            .map(|node| &mut node.text)
    }

    pub(crate) fn clean(&mut self) {
        self.organization.clean();
        self.calendar.clean();
    }
}

pub(crate) fn select(
    kind: ChartKind,
    size: &mut [f32; 2],
    diagram: &mut Option<Box<Diagram>>,
    aspect: f32,
) {
    if let Some(ratio) = kind.diagram_ratio() {
        if diagram.is_none() {
            size[0] = 0.62;
        }
        diagram.get_or_insert_with(|| Box::new(Diagram::new()));
        size[1] = size[0] * ratio * aspect;
    }
}

pub(crate) fn fit(rect: egui::Rect, ratio: f32) -> egui::Rect {
    let width = rect.width().min(rect.height() / ratio.max(0.05));
    egui::Rect::from_center_size(rect.center(), egui::vec2(width, width * ratio))
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct BoxLabel {
    text: String,
    depth: u8,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Organization {
    boxes: Vec<BoxLabel>,
    colours: [[u8; 4]; 4],
    gradient: bool,
    border: bool,
}

impl Default for Organization {
    fn default() -> Self {
        let boxes = [
            ("Project team", 0),
            ("Design", 1),
            ("Maps", 2),
            ("Motion", 2),
            ("Production", 1),
            ("Video", 2),
            ("Sound", 2),
            ("Operations", 1),
        ]
        .into_iter()
        .map(|(text, depth)| BoxLabel {
            text: text.into(),
            depth,
        })
        .collect();
        Self {
            boxes,
            colours: [
                [249, 115, 22, 255],
                [56, 189, 248, 255],
                [56, 245, 200, 255],
                [148, 163, 184, 255],
            ],
            gradient: true,
            border: true,
        }
    }
}

impl Organization {
    fn clean(&mut self) {
        self.boxes.truncate(MAX_BOXES);
        if self.boxes.is_empty() {
            self.boxes.push(BoxLabel {
                text: String::new(),
                depth: 0,
            });
        }
        let mut previous = 0;
        for (i, node) in self.boxes.iter_mut().enumerate() {
            node.depth = if i == 0 {
                0
            } else {
                node.depth.clamp(1, (previous + 1).min(MAX_DEPTH))
            };
            if let Some((end, _)) = node.text.char_indices().nth(160) {
                node.text.truncate(end);
            }
            previous = node.depth;
        }
    }

    fn subtree_end(&self, index: usize) -> usize {
        let parent = self.boxes[index].depth;
        self.boxes[index + 1..]
            .iter()
            .position(|node| node.depth <= parent)
            .map_or(self.boxes.len(), |next| index + 1 + next)
    }

    fn parent(&self, index: usize) -> Option<usize> {
        let depth = self.boxes[index].depth;
        self.boxes[..index]
            .iter()
            .rposition(|node| node.depth < depth)
    }

    fn add_child(&mut self, index: usize) {
        if self.boxes.len() < MAX_BOXES && self.boxes[index].depth < MAX_DEPTH {
            let node = BoxLabel {
                text: "New box".into(),
                depth: self.boxes[index].depth + 1,
            };
            self.boxes.insert(self.subtree_end(index), node);
        }
    }

    fn can_indent(&self, index: usize) -> bool {
        let depth = self.boxes[index].depth;
        depth > 0
            && self.boxes[..index]
                .iter()
                .rev()
                .find(|node| node.depth <= depth)
                .is_some_and(|node| node.depth == depth)
            && self.boxes[index..self.subtree_end(index)]
                .iter()
                .all(|node| node.depth < MAX_DEPTH)
    }

    fn indent(&mut self, index: usize) {
        if self.can_indent(index) {
            let end = self.subtree_end(index);
            self.boxes[index..end]
                .iter_mut()
                .for_each(|node| node.depth += 1);
        }
    }

    fn outdent(&mut self, index: usize) {
        if self.boxes[index].depth > 1
            && let Some(parent) = self.parent(index)
        {
            let end = self.subtree_end(index);
            let destination = self.subtree_end(parent) - (end - index);
            let subtree = self
                .boxes
                .drain(index..end)
                .map(|mut node| {
                    node.depth -= 1;
                    node
                })
                .collect::<Vec<_>>();
            self.boxes.splice(destination..destination, subtree);
        }
    }

    fn delete(&mut self, index: usize) {
        if index != 0 {
            self.boxes.drain(index..self.subtree_end(index));
        }
    }

    fn paste(&mut self, input: &str) -> Result<(), &'static str> {
        let mut boxes: Vec<BoxLabel> = Vec::new();
        for line in input.lines().filter(|line| !line.trim().is_empty()) {
            let indent: usize = line
                .chars()
                .take_while(|c| matches!(c, ' ' | '\t'))
                .map(|c| if c == '\t' { 2 } else { 1 })
                .sum();
            let depth = indent / 2;
            if !indent.is_multiple_of(2) || depth > usize::from(MAX_DEPTH) {
                return Err("Indent each level with one tab or two spaces.");
            }
            if boxes.last().map_or(depth != 0, |last| {
                depth == 0 || depth > usize::from(last.depth) + 1
            }) {
                return Err("Start with a root box and indent one level at a time.");
            }
            if boxes.len() == MAX_BOXES {
                return Err("The chart supports up to 48 boxes.");
            }
            boxes.push(BoxLabel {
                text: line.trim().chars().take(160).collect(),
                depth: depth as u8,
            });
        }
        if boxes.is_empty() {
            return Err("Enter at least one box.");
        }
        self.boxes = boxes;
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
struct Mark {
    year: u16,
    month: u8,
    day: u8,
    colour: u8,
}

impl Mark {
    fn date(self) -> (u16, u8, u8) {
        (self.year, self.month, self.day)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Calendar {
    year: u16,
    month: u8,
    marks: Vec<Mark>,
    colours: [[u8; 4]; 6],
    weekdays: bool,
}

impl Default for Calendar {
    fn default() -> Self {
        Self {
            year: 2026,
            month: 1,
            marks: vec![],
            colours: [
                [227, 178, 103, 255],
                [111, 168, 245, 255],
                [236, 95, 158, 255],
                [251, 217, 122, 255],
                [95, 208, 168, 255],
                [192, 132, 252, 255],
            ],
            weekdays: false,
        }
    }
}

impl Calendar {
    fn title(&self) -> String {
        format!(
            "{} {}",
            MONTH_NAMES[usize::from(self.month.clamp(1, 12) - 1)],
            self.year
        )
    }
    fn clean(&mut self) {
        self.year = self.year.clamp(1, 9999);
        self.month = self.month.clamp(1, 12);
        self.marks.retain(|mark| {
            (1..=9999).contains(&mark.year)
                && mark.colour < 5
                && (1..=days_in_month(mark.year, mark.month)).contains(&mark.day)
        });
        self.marks.sort_by_key(|mark| mark.date());
        self.marks.dedup_by_key(|mark| mark.date());
        self.marks.truncate(MAX_MARKS);
    }

    fn offset(&self) -> usize {
        if self.weekdays {
            first_weekday(self.year, self.month)
        } else {
            0
        }
    }

    fn columns(&self) -> usize {
        if self.weekdays { 7 } else { 6 }
    }

    fn mark(&self, day: u8) -> Option<u8> {
        self.marks
            .iter()
            .find(|mark| mark.date() == (self.year, self.month, day))
            .map(|mark| mark.colour)
    }

    fn toggle(&mut self, day: u8, colour: Option<u8>) {
        if let Some(index) = self
            .marks
            .iter()
            .position(|mark| mark.date() == (self.year, self.month, day))
        {
            match colour {
                Some(colour) if self.marks[index].colour != colour => {
                    self.marks[index].colour = colour
                }
                _ => {
                    self.marks.remove(index);
                }
            }
        } else if let Some(colour) = colour
            && self.marks.len() < MAX_MARKS
        {
            self.marks.push(Mark {
                year: self.year,
                month: self.month,
                day,
                colour,
            });
        }
    }
}

pub(crate) fn label(kind: ChartKind, diagram: Option<&Diagram>) -> String {
    if kind == ChartKind::Calendar {
        diagram.map_or_else(|| "Month calendar".into(), |data| data.calendar.title())
    } else if kind == ChartKind::Organization {
        "Org chart".into()
    } else {
        "Chart".into()
    }
}

fn days_in_month(year: u16, month: u8) -> u8 {
    match month {
        2 if year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400)) => {
            29
        }
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        _ => 0,
    }
}

fn first_weekday(year: u16, month: u8) -> usize {
    // Gregorian weekday for the first of the month, with Sunday at index zero.
    let year = usize::from(year) - usize::from(month < 3);
    const MONTHS: [usize; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    (year + year / 4 - year / 100 + year / 400 + MONTHS[usize::from(month - 1)] + 1) % 7
}

fn current_month() -> (u16, u8) {
    use std::time::{SystemTime, UNIX_EPOCH};
    let mut days = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |age| age.as_secs() / 86400);
    for year in 1970..=9999 {
        for month in 1..=12 {
            let length = u64::from(days_in_month(year, month));
            if days < length {
                return (year, month);
            }
            days -= length;
        }
    }
    (9999, 12)
}

const MONTH_NAMES: [&str; 12] = [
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chart_diagram_tree_edits_move_entire_subtrees() {
        let mut org = Organization::default();
        org.paste("Studio\n  Design\n    Maps\n    Video\n\tOperations\n\t\tScheduling")
            .unwrap();
        assert_eq!(org.parent(2), Some(1));
        org.outdent(2);
        assert_eq!(org.boxes[2].text, "Video");
        assert_eq!(org.boxes[3].text, "Maps");
        assert_eq!(org.parent(3), Some(0));
        org.indent(3);
        assert_eq!(org.parent(3), Some(1));
        org.add_child(3);
        assert_eq!(org.parent(4), Some(3));
        org.delete(1);
        assert_eq!(
            org.boxes
                .iter()
                .map(|b| b.text.as_str())
                .collect::<Vec<_>>(),
            ["Studio", "Operations", "Scheduling"]
        );
        let before = org.clone();
        for value in [
            "",
            "Studio\n    Jump",
            "Studio\n Extra",
            "Studio\nSecond root",
        ] {
            assert!(org.paste(value).is_err());
            assert_eq!(org, before);
        }
    }

    #[test]
    fn chart_diagram_calendar_marks_remain_bound_to_dates() {
        assert_eq!(days_in_month(1900, 2), 28);
        assert_eq!(days_in_month(2000, 2), 29);
        assert_eq!(days_in_month(2024, 2), 29);
        assert_eq!(first_weekday(2026, 12), 2);
        assert_eq!(first_weekday(2024, 9), 0);
        let mut cal = Calendar {
            year: 2024,
            month: 2,
            ..Default::default()
        };
        cal.toggle(29, Some(2));
        cal.weekdays = true;
        assert_eq!(cal.columns(), 7);
        assert_eq!(cal.offset(), 4);
        assert_eq!(cal.mark(29), Some(2));
        cal.month = 3;
        cal.toggle(29, Some(4));
        cal.month = 2;
        assert_eq!(cal.mark(29), Some(2));
        cal.toggle(29, Some(2));
        assert_eq!(cal.mark(29), None);
        cal.month = 3;
        assert_eq!(cal.mark(29), Some(4));
        cal.toggle(29, None);
        assert!(cal.marks.is_empty());
    }
}
