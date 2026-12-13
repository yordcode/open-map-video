//! Boundary picking, shown in the Map tools drawer.
use crate::boundary_pick;
use crate::geo::LonLat;
use crate::map_services::{self as service, BoundaryFeature, BoundaryInfo, Job, Settings};
use crate::project::{Layer, LayerSource};
use crate::theme::icon;
use eframe::egui;
use std::borrow::Cow;

pub enum Action {
    Add(Box<(Layer, LayerSource)>),
    Pick(&'static str),
}
enum Response {
    Levels(&'static str, Vec<BoundaryInfo>),
    Boundary(BoundaryInfo, Cow<'static, [BoundaryFeature]>),
    PickedBoundary(Box<boundary_pick::Located>),
}

#[derive(Default)]
pub struct MapTools {
    pub open: bool,
    pub settings: Settings,
    iso: Option<&'static str>,
    level: Option<u8>,
    levels: Vec<BoundaryInfo>,
    selected_area: Option<usize>,
    dataset: Option<(BoundaryInfo, Cow<'static, [BoundaryFeature]>)>,
    boundary_ready: Option<Box<boundary_pick::Located>>,
    picking: bool,
    requested: Option<(&'static str, u8)>,
    job: Option<Job<Response>>,
    message: String,
    /// "Add to map" with only a country chosen: add the whole country once its outline loads.
    add_country: bool,
}
impl MapTools {
    pub fn load_settings(&mut self) {
        match Settings::load() {
            Ok(settings) => self.settings = settings,
            Err(error) => {
                self.settings.cache_only = true;
                self.message = format!("Could not load service settings: {error}");
            }
        }
    }
    pub fn wants_pick(&self) -> bool {
        self.picking
    }
    pub fn cancel_request(&mut self) {
        self.job = None;
        self.boundary_ready = None;
    }
    pub fn cancel_pick(&mut self) {
        if std::mem::take(&mut self.picking) {
            self.open = true;
            self.message = "Map picking cancelled.".into();
        }
    }
    pub fn set_map_point(&mut self, mut point: LonLat) -> Option<&'static str> {
        if !std::mem::take(&mut self.picking) {
            return None;
        }
        point[0] = (point[0] + 180.).rem_euclid(360.) - 180.;
        self.open = true;
        let level = self.level.unwrap_or(0);
        self.start(move |client, settings| {
            boundary_pick::resolve(&client, &settings, point, level)
                .map(|boundary| Response::PickedBoundary(Box::new(boundary)))
        });
        Some("Boundary point selected.")
    }
    fn start(
        &mut self,
        work: impl FnOnce(service::Client, Settings) -> anyhow::Result<Response> + Send + 'static,
    ) {
        self.start_cancellable(move |client, settings, _| work(client, settings));
    }

    fn start_cancellable(
        &mut self,
        work: impl FnOnce(
            service::Client,
            Settings,
            &std::sync::atomic::AtomicBool,
        ) -> anyhow::Result<Response>
        + Send
        + 'static,
    ) {
        self.cancel_request();
        let settings = self.settings.clone();
        self.message.clear();
        self.job = Some(Job::spawn_cancellable(move |cancel| {
            work(service::Client::new()?, settings, cancel)
        }));
    }

    fn poll(&mut self) {
        if let Some(result) = self.job.as_ref().and_then(Job::poll) {
            self.job = None;
            match result {
                Ok(Response::Levels(iso, levels)) => {
                    if self
                        .iso
                        .is_some_and(|selected| iso.eq_ignore_ascii_case(selected))
                    {
                        self.levels = levels;
                        if self.level.is_some_and(|level| {
                            !self
                                .levels
                                .iter()
                                .any(|info| info.level == format!("ADM{level}"))
                        }) {
                            self.level = None;
                        }
                    }
                }
                Ok(Response::Boundary(info, features)) => {
                    let Some((iso, level)) = self.iso.zip(self.level) else {
                        return;
                    };
                    if !info.iso.eq_ignore_ascii_case(iso) || info.level != format!("ADM{level}") {
                        return;
                    }
                    self.selected_area = None;
                    self.dataset = Some((info, features));
                }
                Ok(Response::PickedBoundary(boundary)) => self.boundary_ready = Some(boundary),
                Err(error) => self.message = format!("{error:#}"),
            }
        }
    }

    /// The Map tools drawer, styled like the Audio and Chart drawers.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        playhead: f32,
        duration: f32,
        map: egui::Rect,
    ) -> Vec<Action> {
        if !self.open {
            return vec![];
        }
        self.poll();
        let mut actions = vec![];
        let mut open = self.open;
        crate::gallery::window(
            ctx,
            "Map tools",
            egui::Id::unique("map_tools_drawer"),
            &mut open,
            map,
            |ui| {
                self.boundary_ui(ui, playhead, duration, &mut actions);
                if self.job.is_some() {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Loading boundaries…");
                        if ui.button("Cancel request").clicked() {
                            self.cancel_request();
                            self.requested = None;
                            self.message = "Request cancelled.".into();
                        }
                    });
                    ctx.request_repaint_after(std::time::Duration::from_millis(100));
                }
                if !self.message.is_empty() {
                    ui.separator();
                    ui.weak(&self.message);
                }
            },
        );
        self.open = open && !self.picking;
        if !self.open {
            self.cancel_request();
        }
        if self.open
            && let Some(boundary) = self.boundary_ready.take()
        {
            let boundary_pick::Located { region, source, .. } = *boundary;
            let mut layer = Layer::Region(region);
            let (start, end) = crate::app::new_span(playhead, duration, 5.);
            crate::timeline::set_span(&mut layer, start, end);
            actions.push(Action::Add(Box::new((layer, source))));
        }
        actions
    }

    /// Adds one area of the loaded dataset as a region layer over the timeline span.
    fn add_area(&mut self, index: usize, playhead: f32, duration: f32, actions: &mut Vec<Action>) {
        let Some((info, features)) = &self.dataset else {
            return;
        };
        let Some(feature) = features.get(index) else {
            return;
        };
        match boundary_pick::import_region(feature) {
            Ok(region) => {
                let mut layer = Layer::Region(region);
                let (start, end) = crate::app::new_span(playhead, duration, 5.0);
                crate::timeline::set_span(&mut layer, start, end);
                actions.push(Action::Add(Box::new((layer, info.layer_source()))));
            }
            Err(error) => self.message = format!("Could not add area: {error:#}"),
        }
    }

    fn boundary_ui(
        &mut self,
        ui: &mut egui::Ui,
        playhead: f32,
        duration: f32,
        actions: &mut Vec<Action>,
    ) {
        let offline = self.settings.cache_only;
        let levels: Vec<u8> = if offline {
            (0..=self.iso.map_or(0, crate::regional_boundaries::max_level)).collect()
        } else {
            self.levels
                .iter()
                .filter_map(|info| info.level.strip_prefix("ADM")?.parse().ok())
                .filter(|&level: &u8| level >= 1)
                .collect()
        };
        let (previous_country, previous_level) = (self.iso, self.level);
        let mut picked = false;
        let mut add = None;

        ui.columns(2, |cols| {
            field_title(&mut cols[0], "Country");
            crate::theme::dropdown(
                &mut cols[0],
                "Country",
                &mut self.iso,
                &crate::map_services::BOUNDARY_COUNTRIES
                    .map(|(iso, name)| (Some(iso), name)),
            );
            field_title(&mut cols[1], "Level");
            let iso = self.iso.unwrap_or("MMR");
            let names: Vec<(Option<u8>, String)> = levels
                .iter()
                .map(|&l| (Some(l), level_name(iso, l)))
                .collect();
            let options: Vec<(Option<u8>, &str)> =
                names.iter().map(|(l, n)| (*l, n.as_str())).collect();
            cols[1].add_enabled_ui(self.iso.is_some(), |ui| {
                crate::theme::dropdown(ui, "Level", &mut self.level, &options);
            });
        });

        field_title(ui, "Area");
        let areas: &[BoundaryFeature] = match &self.dataset {
            Some((_, features)) => features,
            None => &[],
        };
        let mut index = self.selected_area;
        let shown = index
            .and_then(|i| areas.get(i))
            .map_or("", |feature| feature.name.as_str());
        ui.horizontal(|ui| {
            // area list and picker share one row
            let picker = 36.0 + ui.spacing().item_spacing.x;
            ui.add_enabled_ui(!areas.is_empty(), |ui| {
                egui::ComboBox::from_id_salt("boundary-areas")
                    .selected_text(shown)
                    .width(ui.available_width() - picker)
                    .height(320.)
                    .show_ui(ui, |ui| {
                        let options: Vec<(Option<usize>, &str)> = areas
                            .iter()
                            .enumerate()
                            .map(|(i, feature)| (Some(i), feature.name.as_str()))
                            .collect();
                        crate::theme::searchable_options(ui, "boundary-areas", &mut index, &options);
                    });
            });
            if ui
                .add_enabled(
                    self.iso.is_some() && self.job.is_none(),
                    egui::Button::new(egui::RichText::new(icon::CROSSHAIR)),
                )
                .on_hover_text("Pick an area on the map")
                .clicked()
            {
                picked = true;
            }
        });
        self.selected_area = index;
        let chosen = self.selected_area.filter(|&i| i < areas.len());
        // a country alone adds the whole country
        let country_only = self.iso.is_some() && self.level.is_none();
        if ui
            .add_enabled(
                (chosen.is_some() || country_only) && self.job.is_none(),
                egui::Button::new("Add to map"),
            )
            .clicked()
        {
            if country_only {
                self.level = Some(0);
                self.add_country = true;
            } else {
                add = chosen;
            }
        }

        if self.iso != previous_country {
            self.add_country = false;
            self.level = None;
            self.levels.clear();
            self.message.clear();
        }
        if self.iso != previous_country || self.level != previous_level {
            self.dataset = None;
            self.selected_area = None;
            self.cancel_request();
        }
        if !offline
            && let Some(iso) = self.iso
            && ui
                .add_enabled(
                    self.job.is_none(),
                    egui::Button::new("Load available levels"),
                )
                .clicked()
        {
            self.start(move |client, settings| {
                client
                    .editor_levels(&settings, iso)
                    .map(|levels| Response::Levels(iso, levels))
            });
        }
        if picked {
            self.picking = true;
            actions.push(Action::Pick("Click an area on the map. Esc cancels."));
        }
        let ready = offline
            || self.iso.zip(self.level).is_some_and(|(iso, level)| {
                self.levels.iter().any(|info| {
                    info.iso.eq_ignore_ascii_case(iso) && info.level == format!("ADM{level}")
                })
            });
        if let (Some(iso), Some(level)) = (self.iso, self.level)
            && ready
            && self.job.is_none()
            && self.requested != Some((iso, level))
        {
            self.requested = Some((iso, level));
            self.dataset = None;
            self.selected_area = None;
            self.start(move |client, settings| {
                client
                    .editor_boundary(&settings, iso, level)
                    .map(|(info, features)| Response::Boundary(info, features))
            });
        }
        if self.add_country
            && self.level == Some(0)
            && self.dataset.as_ref().is_some_and(|(_, f)| !f.is_empty())
        {
            self.add_country = false;
            add = Some(0);
        }
        if let Some(index) = add {
            self.add_area(index, playhead, duration, actions);
        }
        if !offline {
            ui.hyperlink_to(
                "geoBoundaries data and attribution",
                "https://www.geoboundaries.org/api",
            );
        }
    }
}

/// Small caption above a field.
fn field_title(ui: &mut egui::Ui, text: &str) {
    ui.label(egui::RichText::new(text).small().weak());
}

/// Level name for the country: states and regions or provinces at ADM1, districts at ADM2.
fn level_name(iso: &str, level: u8) -> String {
    match (iso, level) {
        (_, 0) => "Country".into(),
        ("MMR", 1) => "States and Regions".into(),
        ("MMR", 3) => "Townships".into(),
        ("THA", 1) => "Province".into(),
        (_, 2) => "Districts".into(),
        _ => format!("ADM{level}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_boundary_picker_offers_map_input_in_the_boundary_tab() {
        let context = egui::Context::default();
        context.all_styles_mut(|style| style.animation_time = 0.);
        let mut tools = MapTools {
            open: true,
            iso: Some("MMR"),
            level: Some(1),
            ..Default::default()
        };
        let mut frame = || {
            let mut output = context.run_ui(egui::RawInput::default(), |ui| {
                tools.boundary_ui(ui, 0., 8., &mut Vec::new());
            });
            output.textures_delta.clear();
            output
        };
        fn has_label(shape: &egui::Shape, label: &str) -> bool {
            match shape {
                egui::Shape::Text(text) => text.galley.job.text == label,
                egui::Shape::Vec(shapes) => shapes.iter().any(|shape| has_label(shape, label)),
                _ => false,
            }
        }
        frame();
        let output = frame();
        assert_eq!(
            tools.requested,
            Some(("MMR", 1)),
            "areas load without a button"
        );
        {
            let label = "Add to map";
            assert!(
                output
                    .shapes
                    .iter()
                    .any(|shape| has_label(&shape.shape, label)),
                "{label}"
            );
        }
        assert!(
            !output
                .shapes
                .iter()
                .any(|shape| has_label(&shape.shape, "Load available levels"))
        );
    }

    #[test]
    fn add_to_map_with_only_a_country_adds_that_country() {
        use crate::gallery::tests::{center, input};
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut tools = MapTools {
            iso: Some("THA"),
            settings: Settings { cache_only: true, ..Default::default() },
            ..Default::default()
        };
        let mut actions = Vec::new();
        let run = |tools: &mut MapTools, actions: &mut Vec<Action>, pointer| {
            let mut out = ctx.run_ui(input(pointer), |ui| tools.boundary_ui(ui, 0., 8., actions));
            out.textures_delta.clear();
            out.platform_output.accesskit_update.unwrap()
        };
        let at = center(&run(&mut tools, &mut actions, None), "Add to map");
        run(&mut tools, &mut actions, Some((at, true)));
        run(&mut tools, &mut actions, Some((at, false)));
        // the country outline loads in the background, then is added once
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while actions.is_empty() && std::time::Instant::now() < deadline {
            tools.poll();
            run(&mut tools, &mut actions, None);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        for _ in 0..3 {
            tools.poll();
            run(&mut tools, &mut actions, None);
        }
        assert_eq!(actions.len(), 1, "one country layer");
        assert!(matches!(&actions[0], Action::Add(added) if matches!(added.0, Layer::Region(_))));
    }

    #[test]
    fn long_dropdowns_filter_by_search() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let names: Vec<String> = (0..30).map(|i| format!("Area {i}")).collect();
        let options: Vec<(usize, &str)> =
            names.iter().enumerate().map(|(i, n)| (i, n.as_str())).collect();
        let mut value = 0;
        let mut shown = |events: Vec<egui::Event>| {
            let mut out = ctx.run_ui(egui::RawInput { events, ..Default::default() }, |ui| {
                crate::theme::searchable_options(ui, "Area", &mut value, &options);
            });
            out.textures_delta.clear();
            out.platform_output
                .accesskit_update
                .unwrap()
                .nodes
                .iter()
                .filter(|(_, n)| n.label().is_some_and(|l| l.starts_with("Area ")))
                .count()
        };
        assert_eq!(shown(vec![]), 30);
        // the search box takes focus when the list opens, so typing filters at once
        shown(vec![egui::Event::Text("area 2".into())]);
        assert_eq!(shown(vec![]), 11, "Area 2 and Area 20 to 29");
    }

    #[test]
    fn chosen_district_is_added_as_one_region_layer() {
        let (info, features) = crate::regional_boundaries::load("THA", 2).unwrap();
        let last = features.len() - 1;
        let name = features[last].name.clone();
        let mut tools = MapTools {
            iso: Some("THA"),
            level: Some(2),
            dataset: Some((info, Cow::Borrowed(features))),
            selected_area: Some(last),
            ..Default::default()
        };
        let mut actions = Vec::new();
        tools.add_area(last, 2., 8., &mut actions);
        assert_eq!(actions.len(), 1);
        let Action::Add(added) = &actions[0] else {
            panic!("Expected a map layer")
        };
        let Layer::Region(region) = &added.0 else {
            panic!("Expected a region")
        };
        assert_eq!(region.name, name);
    }

    #[test]
    fn zoom_boundary_picker_uses_click_zoom_and_adds_one_containing_area() {
        use std::io::{BufRead, BufReader, Write};
        use std::time::{Duration, Instant};

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let fixture_id = tempfile::tempdir().unwrap();
        let prefix = format!(
            "/{}",
            fixture_id.path().file_name().unwrap().to_str().unwrap()
        );
        // The client caches by URL, and the OS can reuse an ephemeral port.
        let host = format!("http://{}{prefix}", listener.local_addr().unwrap());
        let worker_host = host.clone();
        let worker = std::thread::spawn(move || {
            let replies = [
                (
                    "/photon/reverse?lang=th&lon=104.5&lat=14.5&limit=1",
                    serde_json::json!({"features":[{
                        "geometry":{"coordinates":[104.5,14.5]},"properties":{"country":"Thailand","countrycode":"th"}
                    }]}),
                ),
                (
                    "/geo/THA/ALL/",
                    serde_json::json!([
                    {"boundaryName":"Thailand","boundaryISO":"THA","boundaryType":"ADM4"},
                    {"boundaryName":"Thailand","boundaryISO":"THA","boundaryType":"ADM0"},
                    {"boundaryName":"Thailand","boundaryISO":"THA","boundaryType":"ADM2"}
                    ]),
                ),
                (
                    "/geo/THA/ADM2/",
                    serde_json::json!({
                        "boundaryName":"Thailand","boundaryISO":"THA","boundaryType":"ADM2",
                        "boundaryYearRepresented":"2021","boundaryLicense":"CC BY 4.0",
                        "boundarySource":"Fixture Survey","simplifiedGeometryGeoJSON":format!("{worker_host}/geometry")
                    }),
                ),
                (
                    "/geometry",
                    serde_json::json!({"type":"FeatureCollection","features":[
                        {"type":"Feature","properties":{"shapeName":"Coast"},"geometry":{"type":"Polygon","coordinates":[[[104.,14.],[107.,14.],[107.,17.],[104.,17.],[104.,14.]]]}},
                        {"type":"Feature","properties":{"shapeName":"Island"},"geometry":{"type":"MultiPolygon","coordinates":[
                            [[[104.,14.],[105.,14.],[105.,15.],[104.,15.],[104.,14.]]],
                            [[[100.,14.],[101.,14.],[101.,15.],[100.,15.],[100.,14.]]]
                        ]}}
                    ]}),
                ),
            ];
            for (path, json) in replies {
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let mut request = String::new();
                BufReader::new(&mut stream).read_line(&mut request).unwrap();
                assert!(
                    request.starts_with(&format!("GET {prefix}{path} ")),
                    "{request}"
                );
                let json = json.to_string();
                write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{json}", json.len()).unwrap();
            }
        });
        let mut tools = MapTools {
            picking: true,
            level: Some(2),
            settings: Settings {
                search_url: format!("{host}/photon/api/?lang=th&q=unused"),
                boundary_url: format!("{host}/geo"),
                cache_only: false,
            },
            ..Default::default()
        };
        assert!(tools.set_map_point([104.5, 14.5]).is_some());
        assert!(!tools.wants_pick() && tools.open);
        let deadline = Instant::now() + Duration::from_secs(30);
        while tools.job.is_some() && Instant::now() < deadline {
            tools.poll();
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(
            tools.boundary_ready.is_some(),
            "Boundary lookup had no result: {}",
            tools.message
        );
        worker.join().unwrap();

        let context = egui::Context::default();
        let mut frame = || {
            let mut actions = vec![];
            let mut output = context.run_ui(egui::RawInput::default(), |ui| {
                actions = tools.show(
                    ui.ctx(),
                    2.,
                    9.,
                    egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800., 600.)),
                );
            });
            output.textures_delta.clear();
            actions
        };
        let mut actions = frame();
        assert_eq!(actions.len(), 1);
        let Action::Add(added) = actions.remove(0) else {
            panic!("Expected a map layer");
        };
        let (layer, source) = *added;
        assert_eq!(crate::timeline::span(&layer, 9.), (2., 7.));
        let Layer::Region(region) = layer else {
            panic!("Expected editable polygons");
        };
        assert_eq!(region.name, "Island");
        assert_eq!(region.parts.len(), 1);
        assert_eq!(source.year, "2021");
        assert_eq!(source.license, "CC BY 4.0");
        assert_eq!(source.url, format!("{host}/geometry"));
        assert!(frame().is_empty());
    }

    #[test]
    fn cancelled_boundary_pick_drops_a_late_reply() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut tools = MapTools {
            job: Some(Job::from_receiver(rx)),
            ..Default::default()
        };
        tools.cancel_request();
        assert!(
            tx.send(Err(anyhow::anyhow!("Late boundary reply")))
                .is_err()
        );
        tools.poll();
        assert!(tools.boundary_ready.is_none() && tools.message.is_empty());
    }

    #[test]
    fn stale_boundary_reply_cannot_replace_selected_country() {
        let (tx, rx) = std::sync::mpsc::channel();
        let info = BoundaryInfo {
            country: "Thailand".into(),
            iso: "THA".into(),
            level: "ADM1".into(),
            year: String::new(),
            license: String::new(),
            source: String::new(),
            geometry_url: String::new(),
        };
        tx.send(Ok(Response::Boundary(info, Cow::Borrowed(&[]))))
            .unwrap();
        let mut tools = MapTools {
            iso: Some("MMR"),
            job: Some(Job::from_receiver(rx)),
            ..Default::default()
        };
        tools.poll();
        assert!(tools.dataset.is_none());
    }
}
