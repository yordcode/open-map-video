use super::{Fields, MAX_FEATURES, MAX_PREVIEW_LAYERS, add, apply_duration, read_file};
use crate::project::Layer;
use anyhow::{Context, Result, bail, ensure};
use egui::{ComboBox, Context as GuiContext, Id, Modal, ScrollArea, TextEdit, Ui};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
};

const MAX_NAME: usize = 128;

struct Candidate {
    name: String,
    fields: Fields,
    layers: Vec<Layer>,
    selected: bool,
}

impl Candidate {
    fn name(&self, field: Option<&str>) -> &str {
        field
            .and_then(|field| self.fields.iter().find(|(key, _)| key == field))
            .map(|(_, value)| value.trim())
            .filter(|value| !value.is_empty())
            .unwrap_or(self.name.trim())
    }

    fn kind(&self) -> &'static str {
        let kind = layer_kind(&self.layers[0]);
        if self.layers.iter().all(|layer| layer_kind(layer) == kind) {
            kind
        } else {
            "Mixed"
        }
    }

    fn title(&self, field: Option<&str>, index: usize) -> String {
        let name = self.name(field);
        if name.is_empty() {
            format!("{} {}", self.kind(), index + 1)
        } else {
            name.chars().take(MAX_NAME).collect()
        }
    }
}

fn layer_kind(layer: &Layer) -> &'static str {
    match layer {
        Layer::Route { .. } => "Line",
        Layer::Marker { .. } => "Pin",
        Layer::Region(_) => "Area",
        _ => "Feature",
    }
}

pub(crate) struct Batch {
    filename: String,
    candidates: Vec<Candidate>,
    fields: Vec<String>,
    name_field: Option<usize>,
    search: String,
}

impl Batch {
    pub(crate) fn load(path: &Path) -> Result<Self> {
        let filename = path
            .file_name()
            .context("Missing filename")?
            .to_string_lossy()
            .into_owned();
        let shapefile = path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| {
                extension.eq_ignore_ascii_case("shp") || extension.eq_ignore_ascii_case("zip")
            });
        let features = read_file(path)?;
        ensure!(
            features.len() <= MAX_PREVIEW_LAYERS,
            "The file has too many features for preview. Split it into files with up to {MAX_PREVIEW_LAYERS} features."
        );
        let mut candidates = Vec::new();
        let mut total_layers = 0;
        let mut fields = BTreeSet::new();
        for feature in features {
            let mut layers = Vec::new();
            add(&feature.name, feature.geometry, &mut layers).map_err(|error| {
                if shapefile && error.to_string().contains("out of range") {
                    anyhow::anyhow!("This Shapefile is not in longitude/latitude. Re-save it as WGS 84 (EPSG:4326) and import again.")
                } else {
                    error
                }
            })?;
            if layers.is_empty() {
                continue;
            }
            total_layers += layers.len();
            ensure!(
                total_layers <= MAX_PREVIEW_LAYERS,
                "The file expands to more than {MAX_PREVIEW_LAYERS} layers. Split it before importing."
            );
            fields.extend(
                feature
                    .fields
                    .iter()
                    .filter(|(_, value)| !value.trim().is_empty())
                    .map(|(key, _)| key.clone()),
            );
            candidates.push(Candidate {
                name: feature.name,
                fields: feature.fields,
                layers,
                selected: true,
            });
        }
        ensure!(
            !candidates.is_empty(),
            "No points, lines or areas found in the file"
        );
        if total_layers > MAX_FEATURES {
            for item in &mut candidates {
                item.selected = false;
            }
        }
        Ok(Self {
            filename,
            candidates,
            fields: fields.into_iter().collect(),
            name_field: None,
            search: String::new(),
        })
    }

    fn selected_layers(&self) -> usize {
        self.candidates
            .iter()
            .filter(|item| item.selected)
            .map(|item| item.layers.len())
            .sum()
    }

    fn visible(&self) -> Vec<usize> {
        let search = self.search.trim().to_lowercase();
        let field = self.name_field.map(|index| self.fields[index].as_str());
        self.candidates
            .iter()
            .enumerate()
            .filter_map(|(index, item)| {
                (search.is_empty()
                    || item.title(field, index).to_lowercase().contains(&search)
                    || item
                        .layers
                        .iter()
                        .any(|layer| layer_kind(layer).to_ascii_lowercase().contains(&search))
                    || item
                        .fields
                        .iter()
                        .any(|(_, value)| value.to_lowercase().contains(&search)))
                .then_some(index)
            })
            .collect()
    }

    pub(crate) fn into_layers(self, duration: f32) -> Result<Vec<(Layer, String)>> {
        let count = self.selected_layers();
        if !(1..=MAX_FEATURES).contains(&count) {
            bail!("Choose features that produce 1 to {MAX_FEATURES} layers.");
        }
        let field = self.name_field.map(|index| self.fields[index].as_str());
        let mut result = Vec::with_capacity(count);
        for (index, item) in self
            .candidates
            .into_iter()
            .enumerate()
            .filter(|(_, item)| item.selected)
        {
            let name: String = item.name(field).chars().take(MAX_NAME).collect();
            for mut layer in item.layers {
                apply_duration(&mut layer, duration);
                match &mut layer {
                    Layer::Region(region) => {
                        region.name = if name.is_empty() {
                            format!("Area {}", index + 1)
                        } else {
                            name.clone()
                        };
                    }
                    Layer::Marker { label, .. } if !name.is_empty() => label.clone_from(&name),
                    _ => {}
                }
                result.push((layer, name.clone()));
            }
        }
        Ok(result)
    }

    fn show(&mut self, ui: &mut Ui) -> Action {
        ui.add(egui::Label::new(&self.filename).truncate());
        ui.add(
            TextEdit::singleline(&mut self.search)
                .hint_text("Find features")
                .desired_width(f32::INFINITY),
        ).widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Find features"));
        if !self.fields.is_empty() {
            let label = self
                .name_field
                .map_or("Automatic", |index| self.fields[index].as_str());
            ComboBox::from_label("Name field")
                .selected_text(label)
                .height(240.0)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.name_field, None, "Automatic");
                    for (index, name) in self.fields.iter().enumerate() {
                        ui.selectable_value(&mut self.name_field, Some(index), name);
                    }
                });
        }
        let visible = self.visible();
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    !visible.is_empty(),
                    egui::Button::new("Select only results"),
                )
                .clicked()
            {
                for item in &mut self.candidates {
                    item.selected = false;
                }
                for &index in &visible {
                    self.candidates[index].selected = true;
                }
            }
            if ui
                .add_enabled(
                    self.selected_layers() > 0,
                    egui::Button::new("Clear selection"),
                )
                .clicked()
            {
                for item in &mut self.candidates {
                    item.selected = false;
                }
            }
        });
        let field = self.name_field.map(|index| self.fields[index].as_str());
        if visible.is_empty() {
            ui.label("No matching features.");
            if !self.search.is_empty() && ui.button("Clear search").clicked() {
                self.search.clear();
            }
        } else {
            let height = (ui.ctx().content_rect().height() * 0.45).min(420.);
            ScrollArea::vertical()
                .max_height(height)
                .auto_shrink([false, true])
                .show_rows(ui, 22., visible.len(), |ui, rows| {
                    for &index in &visible[rows] {
                        let item = &mut self.candidates[index];
                        let title = item.title(field, index);
                        ui.push_id(index, |ui| {
                            ui.horizontal(|ui| {
                                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                                ui.checkbox(&mut item.selected, &title)
                                    .on_hover_text(&title);
                                ui.weak(item.kind());
                                if item.layers.len() > 1 {
                                    ui.weak(format!("{} layers", item.layers.len()));
                                }
                            });
                        });
                    }
                });
        }
        let count = self.selected_layers();
        if count > MAX_FEATURES {
            ui.colored_label(ui.visuals().warn_fg_color, format!("Choose up to {MAX_FEATURES} layers per import."));
        }
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    (1..=MAX_FEATURES).contains(&count),
                    egui::Button::new(if count == 1 {
                        "Import 1 layer".to_owned()
                    } else {
                        format!("Import {count} layers")
                    }),
                )
                .clicked()
            {
                Action::Import
            } else if ui.button("Cancel").clicked() {
                Action::Cancel
            } else {
                Action::None
            }
        })
        .inner
    }
}

pub(crate) enum Dialog {
    Loading(Receiver<Result<Batch>>),
    Ready(Batch),
    Error(String),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    None,
    Cancel,
    Import,
}

impl Dialog {
    pub(crate) fn start(path: PathBuf, ctx: GuiContext) -> Result<Self> {
        let (tx, rx) = mpsc::channel();
        thread::Builder::new()
            .name("map-import".into())
            .spawn(move || {
                let _ = tx.send(Batch::load(&path));
                ctx.request_repaint();
            })?;
        Ok(Self::Loading(rx))
    }

    pub(crate) fn show(&mut self, ctx: &GuiContext) -> Action {
        if let Self::Loading(rx) = self {
            match rx.try_recv() {
                Ok(Ok(batch)) => *self = Self::Ready(batch),
                Ok(Err(error)) => *self = Self::Error(format!("{error:#}")),
                Err(TryRecvError::Disconnected) => {
                    *self = Self::Error("The import worker stopped.".into())
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        let modal = Modal::new(Id::unique("map-import-selection")).frame(crate::theme::dialog_frame(ctx)).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 40.).clamp(180., 480.));
            crate::theme::popup_header(ui, "Import map features", false);
            match self {
                Self::Loading(_) => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Reading map file…");
                    });
                    if ui.button("Cancel").clicked() {
                        Action::Cancel
                    } else {
                        Action::None
                    }
                }
                Self::Ready(batch) => batch.show(ui),
                Self::Error(error) => {
                    crate::theme::dialog_message(ui, error.as_str());
                    if ui.button("Close").clicked() {
                        Action::Cancel
                    } else {
                        Action::None
                    }
                }
            }
        });
        if modal.should_close() {
            Action::Cancel
        } else {
            modal.inner
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selects_source_features_and_applies_attribute_names_to_every_component() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("myanmar-thailand.geojson");
        std::fs::write(&path, r#"{"type":"FeatureCollection","features":[
            {"type":"Feature","properties":{"name":"Dala","name_mm":"ဒလ","region":"Yangon"},"geometry":{"type":"MultiPoint","coordinates":[[96.15,16.77],[96.16,16.78]]}},
            {"type":"Feature","properties":{"name":"Ping River trail","region":"Chiang Mai"},"geometry":{"type":"LineString","coordinates":[[99.0,18.77],[99.01,18.80]]}}
        ]}"#).unwrap();
        let mut batch = Batch::load(&path).unwrap();
        assert_eq!(batch.candidates.len(), 2);
        assert_eq!(batch.selected_layers(), 3);
        batch.search = "Yangon".into();
        assert_eq!(batch.visible(), [0]);
        batch.name_field = batch.fields.iter().position(|field| field == "name_mm");
        assert_eq!(batch.candidates[0].name(Some("name_mm")), "ဒလ");
        assert_eq!(
            batch.candidates[1].name(Some("name_mm")),
            "Ping River trail"
        );
        batch.candidates[1].selected = false;
        let layers = batch.into_layers(8.).unwrap();
        assert_eq!(layers.len(), 2);
        for (layer, name) in layers {
            assert_eq!(name, "ဒလ");
            assert!(matches!(layer, Layer::Marker { label, .. } if label == "ဒလ"));
        }
    }

    #[test]
    fn larger_csv_can_import_a_subset_with_the_chosen_name_column() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("places.csv");
        let mut csv = "lat,lon,name,station_id\n".to_owned();
        for i in 0..MAX_FEATURES + 3 {
            csv.push_str(&format!("13.8,100.6,Station {i},TH-{i}\n"));
        }
        std::fs::write(&path, csv).unwrap();
        let mut batch = Batch::load(&path).unwrap();
        assert_eq!(batch.selected_layers(), 0);
        batch.name_field = batch.fields.iter().position(|field| field == "station_id");
        batch.search = "th-402".into();
        assert_eq!(batch.visible(), [402]);
        batch.candidates[402].selected = true;
        let layers = batch.into_layers(8.).unwrap();
        assert_eq!(layers.len(), 1);
        assert_eq!(layers[0].1, "TH-402");
    }

    #[test]
    fn import_dialog_click_selects_features_and_confirms_the_layer_count() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("places.csv");
        std::fs::write(
            &path,
            "lat,lon,name\n16.77,96.16,Yangon\n18.78,98.99,Chiang Mai\n",
        )
        .unwrap();
        let mut dialog = Dialog::Ready(Batch::load(&path).unwrap());
        let ctx = GuiContext::default();
        let mut render = |events| {
            let mut action = Action::None;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(720., 540.),
                    )),
                    events,
                    ..Default::default()
                },
                |_| action = dialog.show(&ctx),
            );
            output.textures_delta.clear();
            (output, action)
        };
        fn label(output: &egui::FullOutput, text: &str) -> egui::Pos2 {
            fn find(shape: &egui::Shape, text: &str) -> Option<egui::Pos2> {
                match shape {
                    egui::Shape::Text(label) if label.galley.text() == text => {
                        Some(label.visual_bounding_rect().center())
                    }
                    egui::Shape::Vec(items) => items.iter().find_map(|item| find(item, text)),
                    _ => None,
                }
            }
            output
                .shapes
                .iter()
                .find_map(|shape| find(&shape.shape, text))
                .unwrap_or_else(|| panic!("Missing label {text}"))
        }
        let event = |pos, pressed| egui::Event::PointerButton {
            pos,
            pressed,
            button: egui::PointerButton::Primary,
            modifiers: egui::Modifiers::NONE,
        };
        render(vec![]);
        let (output, _) = render(vec![]);
        let pin = label(&output, "Chiang Mai");
        render(vec![egui::Event::PointerMoved(pin), event(pin, true)]);
        let (output, _) = render(vec![event(pin, false)]);
        let import = label(&output, "Import 1 layer");
        render(vec![egui::Event::PointerMoved(import), event(import, true)]);
        let (_, action) = render(vec![event(import, false)]);
        assert!(action == Action::Import);
        let Dialog::Ready(batch) = dialog else {
            panic!("Expected a ready import")
        };
        let layers = batch.into_layers(8.).unwrap();
        assert_eq!(layers.len(), 1);
        assert_eq!(layers[0].1, "Yangon");
    }

    #[test]
    fn kml_supports_placemark_names_and_extended_fields() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("routes.kml");
        std::fs::write(&path, r#"<kml xmlns="http://www.opengis.net/kml/2.2"><Document>
            <Placemark><name>Bangkok</name><ExtendedData><Data name="thai"><value>กรุงเทพมหานคร</value></Data></ExtendedData>
                <LineString><coordinates>100.5,13.7 100.51,13.71</coordinates></LineString>
            </Placemark></Document></kml>"#).unwrap();
        let mut batch = Batch::load(&path).unwrap();
        assert_eq!(batch.candidates[0].name(None), "Bangkok");
        batch.name_field = batch.fields.iter().position(|field| field == "thai");
        let layers = batch.into_layers(5.).unwrap();
        assert_eq!(layers[0].1, "กรุงเทพมหานคร");
        assert!(matches!(&layers[0].0, Layer::Route { end, .. } if *end == 4.));
    }
}
