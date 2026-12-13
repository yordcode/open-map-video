use crate::{
    project::{CalloutGroup, Layer, Project, RegionFx},
    templates::Variant,
    tracking::LayerId,
};
use egui::{Align, Key, Modifiers, Pos2, Rect, Ui, Vec2};

type Fields<'a> = Vec<(String, &'a mut String)>;

macro_rules! fields {
    ($($label:literal => $value:expr),* $(,)?) => {
        vec![$(($label.into(), &mut $value)),*]
    };
}

fn fields(layer: &mut Layer) -> Fields<'_> {
    match layer {
        Layer::Title { text, .. } | Layer::TextFx { text, .. } => fields!["Text" => *text],
        Layer::Marker { label, .. } => fields!["Label" => *label],
        Layer::Popup { title, caption, .. } => fields!["Title" => *title, "Caption" => *caption],
        Layer::Callout {
            title,
            text,
            chip,
            box_detail,
            style,
            ..
        } => {
            let basic = style.group() == CalloutGroup::Basic;
            let uses = style.uses();
            let mut result = fields!["Title" => *title];
            if uses.body || basic {
                result.push(("Details".into(), text));
            }
            if uses.chip {
                result.push(("Tag or badge".into(), chip));
            }
            if basic {
                result.push(("Third line".into(), box_detail));
            }
            result
        }
        Layer::Region(region) if region.weather_kind().is_none() => {
            let mut result = fields!["Map label" => region.text];
            if region.effect == RegionFx::DataCard {
                result.extend(
                    fields!["Card title" => region.card.title, "Subtitle" => region.card.subtitle],
                );
                for (index, row) in region.card.rows.iter_mut().enumerate() {
                    result.push((format!("Row {} label", index + 1), &mut row.label));
                    result.push((format!("Row {} value", index + 1), &mut row.value));
                }
            }
            result
        }
        Layer::Chart {
            title,
            labels,
            series,
            chart_type,
            diagram,
            ..
        } => {
            let mut result = fields!["Title" => *title];
            if let Some(diagram) = diagram.as_mut()
                && *chart_type == crate::project::ChartKind::Organization
            {
                result.extend(
                    diagram
                        .organization_labels()
                        .enumerate()
                        .map(|(index, label)| (format!("Box {} label", index + 1), label)),
                );
            }
            if chart_type.diagram_ratio().is_some() {
                return result;
            }
            for (i, label) in labels.iter_mut().enumerate() {
                result.push((format!("Category {}", i + 1), label));
            }
            for (i, series) in series.iter_mut().enumerate() {
                result.push((format!("Series {}", i + 1), &mut series.name));
            }
            result
        }
        Layer::Template { content, .. } => template_fields(content),
        _ => Vec::new(),
    }
}

fn template_fields(scene: &mut crate::templates::Scene) -> Fields<'_> {
    match scene.variant {
        Variant::Metric => {
            let m = &mut scene.metric;
            fields![
                "Label" => m.label, "Tagline" => m.tagline, "Brand" => m.brand,
                "Value" => m.target, "Prefix" => m.prefix, "Unit" => m.unit,
                "First year" => m.first_year, "Last year" => m.last_year, "Event" => m.event,
                "Description" => m.description, "Stamp" => m.stamp, "Caption" => m.caption,
                "Source" => m.source,
            ]
        }
        Variant::Newspaper => {
            let p = &mut scene.paper;
            fields![
                "Headline" => p.headline, "Newspaper" => p.name, "Date" => p.date,
                "Edition" => p.edition, "Section" => p.section, "Byline" => p.byline,
                "Body" => p.body, "Highlight" => p.phrase,
            ]
        }
        Variant::Comments => scene.comments.as_mut().map_or_else(Vec::new, |s| {
            s.people.iter_mut().enumerate().flat_map(|(i, row)| [
                (format!("Author {}", i + 1), &mut row.name),
                (format!("Comment {}", i + 1), &mut row.body),
            ]).collect()
        }),
        Variant::Subscribe => scene.subscribe.as_mut().map_or_else(Vec::new, |s| {
            fields!["Channel" => s.channel, "Tagline" => s.tagline, "Before" => s.before, "After" => s.after]
        }),
        Variant::CompactNotification | Variant::PhoneNotification => {
            scene.notification.as_mut().map_or_else(Vec::new, |s| {
                fields!["Title" => s.title, "Message" => s.body, "App" => s.app, "Timestamp" => s.timestamp,
                    "Clock" => s.clock, "Day" => s.day]
            })
        }
        Variant::Search => scene.search.as_mut().map_or_else(Vec::new, |s| {
            fields!["Query" => s.query, "Wordmark" => s.wordmark, "Primary action" => s.primary, "Secondary action" => s.secondary]
        }),
        Variant::Follow => scene.follow.as_mut().map_or_else(Vec::new, |s| {
            fields!["Channel" => s.channel, "Subline" => s.subline]
        }),
        Variant::Facebook => scene.facebook.as_mut().map_or_else(Vec::new, |s| {
            fields!["Name" => s.name, "Followers" => s.followers, "Tagline" => s.tagline, "Link" => s.link,
                "Category" => s.category, "Before" => s.before, "After" => s.after]
        }),
        Variant::Website => scene.website.as_mut().map_or_else(Vec::new, |s| {
            fields!["Title" => s.title, "Tagline" => s.tagline, "Overline" => s.eyebrow,
                "Before" => s.before, "After" => s.after]
        }),
        Variant::History => scene.history.as_mut().map_or_else(Vec::new, |s| {
            fields!["Title" => s.title, "Year" => s.year, "Chapter" => s.chapter, "Note" => s.note,
                "Caption" => s.caption, "Subtitle" => s.subtitle, "Reference" => s.reference,
                "Date" => s.date, "Description" => s.description]
        }),
        Variant::Clippings => scene.clippings.as_mut().map_or_else(Vec::new, |s| {
            fields!["Headline" => s.headline, "Keyword" => s.keyword, "Masthead" => s.masthead,
                "Section" => s.section, "Subtitle" => s.deck, "Author" => s.author,
                "Page" => s.page, "Body" => s.body]
        }),
        Variant::NewspaperHighlight => scene.newspaper_highlight.as_mut().map_or_else(Vec::new, |s| {
            let copy = &mut s.copies[s.language as usize];
            fields!["Phrase" => copy.phrase, "Headline" => copy.headline,
                "Sentence" => copy.sentence, "Background copy" => copy.background]
        }),
        Variant::Demographics => scene.demographics.as_mut().map_or_else(Vec::new, |s| {
            s.groups.iter_mut().enumerate().flat_map(|(i, row)| [
                (format!("Group {} label", i + 1), &mut row.label),
                (format!("Group {} subline", i + 1), &mut row.subline),
            ]).collect()
        }),
        Variant::PhoneChat => scene.phone_chat.as_mut().map_or_else(Vec::new, |s| {
            let mut result = fields!["Contact" => s.contact, "Subtitle" => s.subtitle, "Clock" => s.clock];
            for (i, message) in s.messages.iter_mut().enumerate() {
                result.push((format!("Message {}", i + 1), &mut message.text));
            }
            result
        }),
        Variant::SocialProfile => scene.profile.as_mut().map_or_else(Vec::new, |s| {
            let mut result = fields!["Name" => s.name, "Handle" => s.handle, "Bio" => s.bio,
                "Link" => s.link, "Avatar text" => s.avatar_text];
            for (i, stat) in s.stats.iter_mut().enumerate() {
                result.push((format!("Stat {} value", i + 1), &mut stat.value));
                result.push((format!("Stat {} label", i + 1), &mut stat.label));
            }
            for (i, button) in s.buttons.iter_mut().enumerate() {
                result.push((format!("Button {}", i + 1), button));
            }
            result
        }),
        Variant::Intro => scene.intro.as_mut().map_or_else(Vec::new, |s| {
            fields!["Title" => s.title, "Tagline" => s.tagline]
        }),
        Variant::Rolling | Variant::Money => Vec::new(),
    }
}

struct Field {
    label: String,
    original: String,
    text: String,
}

pub(crate) struct Edit {
    pub layer: LayerId,
    anchor: Vec2,
    fields: Vec<Field>,
    focus: bool,
}

#[derive(PartialEq, Eq)]
pub(crate) enum Action {
    KeepEditing,
    Apply,
    Cancel,
}

fn edit_shortcut(ui: &Ui) -> Action {
    ui.input_mut(|input| {
        if input.consume_key(Modifiers::NONE, Key::Escape) {
            Action::Cancel
        } else if input.consume_key(Modifiers::COMMAND, Key::Enter) {
            Action::Apply
        } else {
            Action::KeepEditing
        }
    })
}

impl Edit {
    pub fn new(project: &mut Project, index: usize, point: Pos2, rect: Rect) -> Option<Self> {
        if project.locked(index) || project.hidden(index) {
            return None;
        }
        let fields: Vec<_> = fields(project.layers.get_mut(index)?)
            .into_iter()
            .map(|(label, text)| Field {
                label,
                original: text.clone(),
                text: text.clone(),
            })
            .collect();
        if fields.is_empty() {
            return None;
        }
        Some(Self {
            layer: project.meta_mut(index).id,
            anchor: (point - rect.min) / rect.size().max(Vec2::splat(1.0)),
            fields,
            focus: true,
        })
    }

    pub fn index(&self, project: &Project) -> Option<usize> {
        project
            .meta
            .iter()
            .position(|meta| meta.id == self.layer)
            .filter(|&index| {
                index < project.layers.len() && !project.locked(index) && !project.hidden(index)
            })
    }

    pub fn apply(self, project: &mut Project) -> bool {
        if !self.fields.iter().any(|field| field.text != field.original) {
            return false;
        }
        let Some(index) = self.index(project) else {
            return false;
        };
        let targets = fields(&mut project.layers[index]);
        if targets.len() != self.fields.len()
            || targets
                .iter()
                .zip(&self.fields)
                .any(|((label, text), field)| *label != field.label || **text != field.original)
        {
            return false;
        }
        for ((_, target), field) in targets.into_iter().zip(self.fields) {
            *target = field.text;
        }
        true
    }

    pub fn show(&mut self, ui: &Ui, rect: Rect) -> Action {
        let shortcuts = edit_shortcut(ui);
        if shortcuts != Action::KeepEditing {
            return shortcuts;
        }
        let width = (rect.width() - 16.0).clamp(95.0, 325.0);
        let mut action = Action::KeepEditing;
        let id = ui.scope_id().with(("canvas-text", self.layer.0));
        // how far the user dragged the editor off its starting place, so it can sit beside the card
        let offset_id = id.with("offset");
        let mut offset: Vec2 = ui.data(|d| d.get_temp(offset_id)).unwrap_or_default();
        egui::Area::new(id)
            .order(egui::Order::Foreground)
            .fixed_pos(rect.min + self.anchor * rect.size() - egui::vec2(width * 0.5, 20.0) + offset)
            .constrain_to(rect)
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_width(width);
                    let (handle, grip) = ui.allocate_exact_size(egui::vec2(width, 20.), egui::Sense::drag());
                    ui.painter().text(handle.center(), egui::Align2::CENTER_CENTER, "⠿",
                        egui::FontId::proportional(15.), ui.visuals().weak_text_color());
                    let grip = grip
                        .on_hover_text("Drag to move")
                        .on_hover_cursor(egui::CursorIcon::Grab);
                    offset += grip.drag_delta();
                    egui::ScrollArea::vertical()
                        .auto_shrink([false, true])
                        .max_height((rect.height() - 55.0).clamp(32.0, 320.0))
                        .show(ui, |ui| {
                            for (index, field) in self.fields.iter_mut().enumerate() {
                                let label = ui.label(&field.label);
                                let rows = if field.text.contains('\n')
                                    || field.text.chars().count() > 70
                                {
                                    3
                                } else {
                                    1
                                };
                                let response = ui
                                    .add(
                                        egui::TextEdit::multiline(&mut field.text)
                                            .desired_rows(rows)
                                            .desired_width(f32::INFINITY),
                                    )
                                    .labelled_by(label.id);
                                if index == 0 && self.focus {
                                    response.request_focus();
                                    if let Some(mut state) =
                                        egui::TextEdit::load_state(ui.ctx(), response.id)
                                    {
                                        state.cursor.set_char_range(Some(
                                            egui::text::CCursorRange::two(
                                                egui::text::CCursor::new(0),
                                                egui::text::CCursor::new(
                                                    field.text.chars().count(),
                                                ),
                                            ),
                                        ));
                                        state.store(ui.ctx(), response.id);
                                    }
                                    self.focus = false;
                                }
                                ui.add_space(3.0);
                            }
                        });
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("Done").clicked() {
                            action = Action::Apply;
                        }
                        if ui.button("Cancel").clicked() {
                            action = Action::Cancel;
                        }
                    });
                });
            });
        ui.data_mut(|d| d.insert_temp(offset_id, offset));
        action
    }
}

/// A title draft stays outside the project until committed.
pub(crate) struct TitleEdit {
    pub target: Option<LayerId>,
    pub draft: Layer,
    pub hit_rect: Option<Rect>,
    pointer: Option<Pos2>,
    needs_focus: bool,
}

impl TitleEdit {
    pub fn new(target: Option<LayerId>, draft: Layer, pointer: Option<Pos2>) -> Self {
        Self {
            target,
            draft,
            hit_rect: None,
            pointer,
            needs_focus: true,
        }
    }

    pub fn target_index(&self, project: &Project) -> Option<usize> {
        let id = self.target?;
        project
            .meta
            .iter()
            .position(|meta| meta.id == id)
            .filter(|&i| {
                matches!(project.layers.get(i), Some(Layer::Title { .. }))
                    && !project.locked(i)
                    && !project.hidden(i)
            })
    }

    pub fn show(&mut self, ui: &Ui, canvas: Rect, view: &crate::geo::View, pose: &Layer) -> Action {
        let action = edit_shortcut(ui);
        if action != Action::KeepEditing {
            return action;
        }
        self.show_text(ui, canvas, view, pose)
    }

    fn show_text(
        &mut self,
        ui: &Ui,
        canvas: Rect,
        view: &crate::geo::View,
        pose: &Layer,
    ) -> Action {
        let Layer::Title { text, .. } = &mut self.draft else {
            return Action::Cancel;
        };
        let Layer::Title {
            anchor,
            pos,
            size,
            width,
            font,
            color,
            background,
            align,
            text_style,
            origin_top_left,
            ..
        } = pose
        else {
            return Action::Cancel;
        };
        let position = if let Some(anchor) = anchor {
            let Some(point) = view.project(crate::geo::to_world(*anchor)) else {
                return Action::Cancel;
            };
            canvas.min + Vec2::from(point)
        } else {
            canvas.lerp_inside(*pos)
        };

        let scale = canvas.height() / 1080.0;
        let px = (*size * scale).max(4.0);
        let wrap = if *width > 0.0 {
            canvas.width() * *width
        } else {
            f32::INFINITY
        };
        let color = egui::Color32::from_rgba_unmultiplied(color[0], color[1], color[2], color[3]);
        let color = if color.a() == 0 {
            ui.visuals().text_color()
        } else {
            color
        };
        let style = crate::project::TextStyle {
            align: *align,
            ..text_style.clone()
        };
        let layout = |painter: &egui::Painter, content: &str| {
            crate::scene::styled(painter, content, px, color, wrap, &style, font, scale).0
        };
        let size = layout(ui.painter(), text).size();
        let box_width = if wrap.is_finite() {
            wrap
        } else {
            size.x.max(28.0)
        };
        let pos = if *origin_top_left {
            position
        } else {
            position - egui::vec2(box_width, size.y.max(px)) * 0.5
        };
        let horizontal = match align {
            crate::project::TextAlign::Left => Align::Min,
            crate::project::TextAlign::Center => Align::Center,
            crate::project::TextAlign::Right => Align::Max,
        };
        let mut layouter =
            |ui: &Ui, buffer: &dyn egui::TextBuffer, _: f32| layout(ui.painter(), buffer.as_str());
        let editor = egui::Area::new(ui.scope_id().with("title-inline-editor"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos)
            .movable(false)
            .constrain(false)
            .show(ui.ctx(), |ui| {
                ui.set_clip_rect(canvas);
                let background_shape = ui.painter().add(egui::Shape::Noop);
                let mut holder = ui
                    .scope_builder(
                        egui::UiBuilder::new().max_rect(Rect::from_min_size(
                            pos,
                            egui::vec2(box_width, canvas.height()),
                        )),
                        |ui| {
                            egui::TextEdit::multiline(text)
                                .id(ui.scope_id().with("title-text"))
                                .font(egui::FontId::proportional(px))
                                .layouter(&mut layouter)
                                .desired_width(box_width)
                                .desired_rows(1)
                                .min_size(egui::vec2(box_width, px * 1.25))
                                .align(egui::Align2([horizontal, Align::Min]))
                                .margin(egui::Margin::ZERO)
                                .frame(egui::Frame::NONE)
                                .show(ui)
                        },
                    )
                    .inner;
                let response = &holder.response.response;
                response.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::Role::TextInput,
                        response.enabled(),
                        "Canvas title",
                    )
                });
                let outline = response.rect.expand(3.0);
                let fill = egui::Color32::from_rgba_unmultiplied(
                    background[0],
                    background[1],
                    background[2],
                    background[3],
                );
                ui.painter().set(
                    background_shape,
                    egui::Shape::rect_filled(outline, 1.0, fill),
                );
                ui.painter().rect_stroke(
                    outline,
                    1.0,
                    egui::Stroke::new(1.25, egui::Color32::from_rgb(59, 130, 246)),
                    egui::StrokeKind::Inside,
                );
                if self.needs_focus {
                    response.request_focus();
                    if let Some(pointer) = self.pointer.take() {
                        let cursor = holder.galley.cursor_from_pos(
                            pointer - holder.galley_pos
                                + egui::vec2(holder.galley.rect.left(), 0.0),
                        );
                        holder
                            .state
                            .cursor
                            .set_char_range(Some(egui::text::CCursorRange::one(cursor)));
                        holder.state.store(ui.ctx(), response.id);
                    }
                    self.needs_focus = false;
                }
                outline
            });
        self.hit_rect = Some(editor.inner.intersect(canvas));
        Action::KeepEditing
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_text_editor_can_be_dragged_off_the_callout() {
        let ctx = egui::Context::default();
        let mut edit = Edit {
            layer: LayerId(7),
            anchor: egui::vec2(0.5, 0.3),
            fields: vec![Field {
                label: "Title".into(),
                original: "FOR SALE".into(),
                text: "FOR SALE".into(),
            }],
            focus: false,
        };
        let canvas = Rect::from_min_size(Pos2::ZERO, egui::vec2(800., 600.));
        let area = std::cell::Cell::new(egui::Id::NULL);
        let mut clock = 0.0;
        let mut frame = |events: Vec<egui::Event>| {
            clock += 0.1;
            let raw = egui::RawInput {
                screen_rect: Some(canvas),
                time: Some(clock),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(raw, |ui| {
                area.set(ui.scope_id().with(("canvas-text", edit.layer.0)));
                edit.show(ui, canvas);
            });
            out.textures_delta.clear();
        };
        let top = |ctx: &egui::Context, id| ctx.memory(|m| m.area_rect(id)).unwrap().min;
        // the first frames size the editor; measure once it has settled
        frame(vec![]);
        frame(vec![]);
        let start = top(&ctx, area.get());
        // the grip row sits at the very top of the editor
        let grab = start + egui::vec2(40.0, 14.0);
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        frame(vec![egui::Event::PointerMoved(grab), button(grab, true)]);
        for k in 1..=6 {
            frame(vec![egui::Event::PointerMoved(grab + egui::vec2(20.0 * k as f32, 0.0))]);
        }
        let end = grab + egui::vec2(120.0, 0.0);
        frame(vec![button(end, false)]);
        frame(vec![]);
        let moved = top(&ctx, area.get()) - start;
        assert!((moved.x - 120.0).abs() < 2.0 && moved.y.abs() < 2.0, "moved {moved:?}");
    }
}
