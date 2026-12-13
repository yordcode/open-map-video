//! Shared editor shortcuts and local preferences.

use anyhow::{Result, bail};
use egui::{Event, Key, KeyboardShortcut, Modifiers};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap},
    io::Write,
    path::PathBuf,
};

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Select,
    Pan,
    Pin,
    Amenity,
    Polyline,
    Curve,
    Freehand,
    Area,
    Image,
    Text,
    Callout,
    Chart,
    Arrow,
    TextFx,
    NewProject,
    Open,
    Save,
    SaveAs,
    Export,
    Play,
    Finish,
    RotateLeft,
    RotateRight,
    TiltUp,
    TiltDown,
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    Duplicate,
    Delete,
    SelectAll,
    Split,
    Camera,
    Flag,
    TrimBefore,
    First,
    Last,
    PreviousFlag,
    NextFlag,
    PreviousStop,
    NextStop,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
struct Chord {
    #[serde(with = "key_name")]
    key: Key,
    #[serde(default, skip_serializing_if = "is_false")]
    command: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    ctrl: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    shift: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    alt: bool,
}

fn is_false(value: &bool) -> bool {
    !*value
}

mod key_name {
    use egui::Key;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(key: &Key, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(key.name())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Key, D::Error> {
        let name = String::deserialize(deserializer)?;
        Key::from_name(&name).ok_or_else(|| serde::de::Error::custom(format!("Unknown key {name}")))
    }
}

impl Chord {
    const fn plain(key: Key) -> Self {
        Self {
            key,
            command: false,
            ctrl: false,
            shift: false,
            alt: false,
        }
    }

    const fn command(key: Key) -> Self {
        Self {
            command: true,
            ..Self::plain(key)
        }
    }

    const fn shift(key: Key) -> Self {
        Self {
            shift: true,
            ..Self::plain(key)
        }
    }

    const fn command_shift(key: Key) -> Self {
        Self {
            shift: true,
            ..Self::command(key)
        }
    }

    fn from_event(event: &Event) -> Option<(Self, bool)> {
        match event {
            Event::Key {
                key,
                pressed: true,
                modifiers,
                repeat,
                ..
            } => Some((
                Self {
                    key: *key,
                    command: modifiers.command,
                    ctrl: modifiers.ctrl && (!modifiers.command || modifiers.mac_cmd),
                    shift: modifiers.shift,
                    alt: modifiers.alt,
                },
                *repeat,
            )),
            // egui-winit translates native clipboard shortcuts to these events.
            Event::Copy => Some((Self::command(Key::C), false)),
            Event::Cut => Some((Self::command(Key::X), false)),
            Event::Paste(_) | Event::PasteImage(_) => Some((Self::command(Key::V), false)),
            _ => None,
        }
    }

    fn display(self, ctx: &egui::Context) -> String {
        ctx.format_shortcut(&KeyboardShortcut::new(
            Modifiers {
                command: self.command,
                ctrl: self.ctrl,
                shift: self.shift,
                alt: self.alt,
                ..Modifiers::NONE
            },
            self.key,
        ))
    }

    fn validate(self, action: Action) -> Result<()> {
        if self.key == Key::Escape {
            bail!("Escape is reserved for cancelling.")
        }
        if self.key == Key::Tab && !self.command && !self.alt && !self.ctrl {
            bail!("Tab and Shift+Tab are reserved for keyboard focus.")
        }
        if self == Self::plain(Key::Space) && action != Action::Play {
            bail!("Space is reserved for panning and the default playback shortcut.")
        }
        Ok(())
    }
}

struct Definition {
    action: Action,
    name: &'static str,
    group: &'static str,
    defaults: &'static [Chord],
}

const fn d(
    action: Action,
    name: &'static str,
    group: &'static str,
    defaults: &'static [Chord],
) -> Definition {
    Definition {
        action,
        name,
        group,
        defaults,
    }
}

use Action::*;
use Chord as C;

#[rustfmt::skip]
const COMMANDS: &[Definition] = &[
    d(Select, "Select", "Tools", &[C::plain(Key::V)]),
    d(Pan, "Pan", "Tools", &[C::plain(Key::H)]),
    d(Pin, "Pin", "Tools", &[C::plain(Key::M)]),
    d(Amenity, "Icon library", "Tools", &[C::plain(Key::N)]),
    d(Polyline, "Straight line", "Tools", &[C::plain(Key::L)]),
    d(Curve, "Curved line", "Tools", &[C::plain(Key::P)]),
    d(Freehand, "Freehand line", "Tools", &[C::plain(Key::D)]),
    d(Area, "Area", "Tools", &[C::plain(Key::A)]),
    d(Image, "Image", "Tools", &[C::plain(Key::I)]),
    d(Text, "Text", "Tools", &[C::plain(Key::T)]),
    d(Callout, "Callout", "Tools", &[C::plain(Key::C)]),
    d(Chart, "Chart", "Tools", &[C::plain(Key::G)]),
    d(Arrow, "Arrow", "Tools", &[C::plain(Key::W)]),
    d(TextFx, "Template", "Tools", &[C::plain(Key::X)]),
    d(NewProject, "New project", "File", &[C::command(Key::N)]),
    d(Open, "Open project", "File", &[C::command(Key::O)]),
    d(Save, "Save", "File", &[C::command(Key::S)]),
    d(SaveAs, "Save as", "File", &[C::command_shift(Key::S)]),
    d(Export, "Export video or GIF", "File", &[C::command(Key::E)]),
    d(Play, "Play or pause", "Playback", &[C::plain(Key::Space)]),
    d(First, "Go to start", "Playback", &[C::plain(Key::Home)]),
    d(Last, "Go to end", "Playback", &[C::plain(Key::End)]),
    d(PreviousStop, "Previous stop or flag", "Playback", &[C::plain(Key::ArrowLeft)]),
    d(NextStop, "Next stop or flag", "Playback", &[C::plain(Key::ArrowRight)]),
    d(PreviousFlag, "Previous flag", "Playback", &[C::plain(Key::OpenBracket)]),
    d(NextFlag, "Next flag", "Playback", &[C::plain(Key::CloseBracket)]),
    d(Undo, "Undo or remove last drawing point", "Editing", &[C::command(Key::Z)]),
    d(Redo, "Redo", "Editing", &[C::command_shift(Key::Z), C::command(Key::Y)]),
    d(Cut, "Cut clips", "Editing", &[C::command(Key::X)]),
    d(Copy, "Copy", "Editing", &[C::command(Key::C)]),
    d(Paste, "Paste", "Editing", &[C::command(Key::V)]),
    d(Duplicate, "Duplicate", "Editing", &[C::command(Key::D)]),
    d(Delete, "Delete", "Editing", &[C::plain(Key::Delete), C::plain(Key::Backspace)]),
    d(SelectAll, "Select all clips", "Editing", &[C::command(Key::A)]),
    d(Split, "Split at playhead", "Editing", &[C::plain(Key::S), C::command(Key::B)]),
    d(Camera, "Add or update camera stop", "Editing", &[C::plain(Key::K)]),
    d(Flag, "Add timeline flag", "Editing", &[C::plain(Key::F)]),
    d(TrimBefore, "Trim before playhead", "Editing", &[C::plain(Key::Q)]),
    d(Finish, "Finish drawing", "Map", &[C::plain(Key::Enter)]),
    d(RotateLeft, "Rotate left", "Map", &[C::shift(Key::ArrowLeft)]),
    d(RotateRight, "Rotate right", "Map", &[C::shift(Key::ArrowRight)]),
    d(TiltUp, "Increase tilt", "Map", &[C::shift(Key::ArrowUp)]),
    d(TiltDown, "Decrease tilt", "Map", &[C::shift(Key::ArrowDown)]),
];

fn definition(action: Action) -> &'static Definition {
    COMMANDS
        .iter()
        .find(|entry| entry.action == action)
        .expect("defined shortcut action")
}

impl Action {
    pub fn timeline(self) -> bool {
        matches!(
            self,
            First
                | Last
                | PreviousStop
                | NextStop
                | PreviousFlag
                | NextFlag
                | Undo
                | Redo
                | Cut
                | Copy
                | Paste
                | Duplicate
                | Delete
                | SelectAll
                | Split
                | Camera
                | Flag
                | TrimBefore
        )
    }

    fn repeats(self) -> bool {
        matches!(
            self,
            PreviousStop
                | NextStop
                | PreviousFlag
                | NextFlag
                | RotateLeft
                | RotateRight
                | TiltUp
                | TiltDown
        )
    }
}

enum Change {
    Reset,
    Clear,
    Assign(Chord),
}

type Overrides = BTreeMap<Action, Option<Chord>>;

#[derive(Default)]
pub struct Shortcuts {
    path: Option<PathBuf>,
    bindings: Overrides,
    capture: Option<Action>,
    pub open: bool,
    error: Option<String>,
}

impl Shortcuts {
    pub fn load(path: PathBuf) -> Self {
        let mut settings = Self {
            path: Some(path.clone()),
            ..Default::default()
        };
        match std::fs::read(path) {
            Ok(bytes) => match serde_json::from_slice(&bytes)
                .map_err(anyhow::Error::from)
                .and_then(|bindings| {
                    validate(&bindings)?;
                    Ok(bindings)
                }) {
                Ok(bindings) => settings.bindings = bindings,
                Err(error) => settings.error = Some(format!("Could not load shortcuts: {error}")),
            },
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                settings.error = Some(format!("Could not load shortcuts: {error}"));
            }
            Err(_) => {}
        }
        settings
    }

    pub fn capturing(&self) -> bool {
        self.capture.is_some()
    }

    pub fn plays_on_space(&self) -> bool {
        keys(&self.bindings, definition(Play)).contains(&C::plain(Key::Space))
    }

    pub fn tip(&self, ctx: &egui::Context, action: Action, name: &str) -> String {
        match keys(&self.bindings, definition(action)).first() {
            Some(chord) => format!("{name} ({})", chord.display(ctx)),
            None => name.to_owned(),
        }
    }

    pub fn take(
        &self,
        input: &mut egui::InputState,
        accepts: impl Fn(Action) -> bool,
    ) -> Vec<Action> {
        if self.capturing() {
            return Vec::new();
        }
        let mut commands = Vec::new();
        input.events.retain(|event| {
            let Some((chord, repeat)) = C::from_event(event) else {
                return true;
            };
            let Some(command) = COMMANDS
                .iter()
                .find(|entry| keys(&self.bindings, entry).contains(&chord))
            else {
                return true;
            };
            if !accepts(command.action) {
                return true;
            }
            if (!repeat || command.action.repeats()) && !commands.contains(&command.action) {
                commands.push(command.action);
            }
            false
        });
        commands
    }

    fn apply(&mut self, bindings: Overrides) {
        let result = validate(&bindings).and_then(|()| {
            if let Some(path) = &self.path
                && let Some(dir) = path.parent()
            {
                std::fs::create_dir_all(dir)?;
                let mut file = tempfile::NamedTempFile::new_in(dir)?;
                file.write_all(&serde_json::to_vec_pretty(&bindings)?)?;
                file.as_file().sync_all()?;
                file.persist(path)?;
            }
            Ok(())
        });
        match result {
            Ok(()) => {
                self.bindings = bindings;
                self.error = None;
                self.capture = None;
            }
            Err(error) => self.error = Some(error.to_string()),
        }
    }

    fn edit(&mut self, action: Action, change: Change) {
        let mut bindings = self.bindings.clone();
        match change {
            Change::Assign(key) => {
                bindings.insert(action, Some(key));
            }
            Change::Clear => {
                bindings.insert(action, None);
            }
            Change::Reset => {
                bindings.remove(&action);
            }
        }
        self.apply(bindings);
    }

    pub fn show(&mut self, ctx: &egui::Context, center: egui::Pos2) {
        if !self.open {
            self.capture = None;
            return;
        }
        if let Some(action) = self.capture {
            let chord = ctx.input_mut(|input| {
                let mut chord = None;
                input.events.retain(|event| {
                    if let Some((key, repeat)) = C::from_event(event) {
                        if !repeat && chord.is_none() {
                            chord = Some(key);
                        }
                        return false;
                    }
                    true
                });
                chord
            });
            if let Some(chord) = chord {
                if chord.key == Key::Escape {
                    self.capture = None;
                    self.error = None;
                } else {
                    self.edit(action, Change::Assign(chord));
                }
            }
        }
        let mut open = self.open;
        crate::theme::popup(ctx, "Keyboard shortcuts", center, 450., &mut open, |ui| {
                if let Some(action) = self.capture {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(format!("Press a shortcut for {}", definition(action).name));
                        if ui.button("Cancel").clicked() {
                            self.capture = None;
                            self.error = None;
                        }
                    });
                }
                if let Some(error) = &self.error {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                }
                if ui
                    .add_enabled(
                        !self.bindings.is_empty() || self.error.is_some(),
                        egui::Button::new("Reset all to defaults"),
                    )
                    .clicked()
                {
                    self.apply(Overrides::new());
                }
                let mut group = "";
                for entry in COMMANDS {
                    if entry.group != group {
                        group = entry.group;
                        ui.separator();
                        ui.strong(group);
                    }
                    let chord_label = keys(&self.bindings, entry)
                        .iter()
                        .map(|chord| chord.display(ctx))
                        .collect::<Vec<_>>()
                        .join(" / ");
                    ui.push_id(entry.action, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(entry.name);
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let changed = self.bindings.contains_key(&entry.action);
                                    for (label, enabled, change) in [
                                        ("Reset", changed, Change::Reset),
                                        ("Clear", !chord_label.is_empty(), Change::Clear),
                                    ] {
                                        let button = ui.add_enabled(enabled, egui::Button::new(label));
                                        let name = format!("{label} shortcut for {}", entry.name);
                                        if crate::theme::tool_label(button, &name, &name).clicked() {
                                            self.edit(entry.action, change);
                                        }
                                    }
                                    let response = ui.button(if chord_label.is_empty() {
                                        "Assign"
                                    } else {
                                        &chord_label
                                    });
                                    response.widget_info(|| {
                                        egui::WidgetInfo::labeled(
                                            egui::Role::Button,
                                            ui.is_enabled(),
                                            format!(
                                                "Change shortcut for {}: {}",
                                                entry.name, chord_label
                                            ),
                                        )
                                    });
                                    if response.clicked() {
                                        self.capture = Some(entry.action);
                                        self.error = None;
                                    }
                                },
                            );
                        });
                    });
                }
            });
        self.open = open;
        if !open {
            self.capture = None;
        }
    }
}

fn keys<'a>(bindings: &'a Overrides, definition: &'static Definition) -> &'a [Chord] {
    bindings
        .get(&definition.action)
        .map_or(definition.defaults, Option::as_slice)
}

fn validate(bindings: &Overrides) -> Result<()> {
    let mut used = HashMap::new();
    for entry in COMMANDS {
        for &chord in keys(bindings, entry) {
            chord.validate(entry.action)?;
            if let Some(name) = used.insert(chord, entry.name) {
                bail!("Shortcut conflict between {name} and {}.", entry.name);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(key: Key, modifiers: Modifiers) -> Event {
        Event::Key {
            key,
            modifiers,
            physical_key: None,
            pressed: true,
            repeat: false,
        }
    }

    #[test]
    fn defaults_keep_exact_modifiers_platform_clipboard_events_and_aliases() {
        validate(&Overrides::new()).unwrap();
        let settings = Shortcuts::default();
        let mut input = egui::InputState::default();
        input.events = vec![
            event(Key::Z, Modifiers::COMMAND),
            event(Key::Z, Modifiers::COMMAND | Modifiers::SHIFT),
            event(Key::S, Modifiers::COMMAND | Modifiers::ALT),
            event(Key::Backspace, Modifiers::NONE),
            Event::Copy,
            Event::Paste("timeline".into()),
        ];
        assert_eq!(
            settings.take(&mut input, |_| true),
            [Undo, Redo, Delete, Copy, Paste]
        );
        assert_eq!(input.events.len(), 1);
    }

    #[test]
    fn assignments_can_be_cleared_reloaded_and_reset_without_conflicts() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("shortcuts.json");
        let mut settings = Shortcuts::load(path.clone());
        settings.edit(Delete, Change::Assign(C::plain(Key::K)));
        assert!(settings.error.as_ref().unwrap().contains("conflict"));
        assert!(!path.exists());

        settings.edit(Camera, Change::Clear);
        settings.edit(Delete, Change::Assign(C::plain(Key::K)));
        assert!(settings.error.is_none());
        let mut loaded = Shortcuts::load(path.clone());
        assert_eq!(loaded.bindings, settings.bindings);
        let mut input = egui::InputState::default();
        input.events = vec![
            event(Key::K, Modifiers::NONE),
            event(Key::Backspace, Modifiers::NONE),
        ];
        assert_eq!(loaded.take(&mut input, Action::timeline), [Delete]);
        assert_eq!(input.events.len(), 1);
        loaded.apply(Overrides::new());
        assert!(Shortcuts::load(path).bindings.is_empty());
    }

    #[test]
    fn capture_is_exclusive_and_updates_the_binding_only_after_valid_input() {
        let ctx = egui::Context::default();
        let mut settings = Shortcuts {
            open: true,
            capture: Some(Pin),
            ..Default::default()
        };
        let mut input = egui::InputState::default();
        input.events = vec![event(Key::S, Modifiers::COMMAND)];
        assert!(settings.take(&mut input, |_| true).is_empty());

        let mut send = |key, modifiers| {
            ctx.run_ui(
                egui::RawInput {
                    events: vec![event(key, modifiers)],
                    ..Default::default()
                },
                |_| {
                    settings.show(&ctx, egui::pos2(400.0, 300.0));
                },
            )
            .textures_delta
            .clear();
        };
        send(Key::S, Modifiers::NONE);
        send(Key::F4, Modifiers::NONE);
        assert_eq!(settings.bindings.get(&Pin), Some(&Some(C::plain(Key::F4))));
        assert!(!settings.capturing());
        assert!(settings.error.is_none());
        let mut input = egui::InputState::default();
        input.events = vec![event(Key::F4, Modifiers::NONE)];
        assert_eq!(settings.take(&mut input, |_| true), [Pin]);
    }
}
