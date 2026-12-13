use super::{Grid, Mask, scan};
use crate::{app::App, map_services::Job, project::Layer, tracking::LayerId, weather};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
pub struct Pending {
    owner: LayerId,
    kind: weather::Kind,
    geometry: u64,
    online: bool,
    river_width: Option<f32>,
    prior: Option<Arc<Mask>>,
    cancel: Arc<AtomicBool>,
    job: Job<Mask>,
}
impl Drop for Pending {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}
impl App {
    #[cfg(test)]
    pub(crate) fn cancel_online_water_scan(&mut self) {
        if self.water_scan.as_ref().is_some_and(|scan| scan.online) {
            self.water_scan = None;
            self.status = "Online water scan cancelled.".into();
        }
    }

    pub(crate) fn poll_water(&mut self) {
        let Some(p) = &self.water_scan else { return };
        let Some(index) = self.project.meta.iter().position(|m| m.id == p.owner) else {
            self.water_scan = None;
            return;
        };
        let current = matches!(self.project.layers.get(index),Some(Layer::Region(r)) if weather::geometry_hash(r)==p.geometry && r.weather_kind()==Some(p.kind) && r.water_mask()==Some(&p.prior) && (p.online || r.river.as_ref().map(|river| river.bundled_width)==p.river_width));
        if !current || self.project.locked(index) {
            self.water_scan = None;
            self.status = "Water scan cancelled because the target changed.".into();
            return;
        }
        let Some(result) = p.job.poll() else {
            return;
        };
        self.water_scan = None;
        match result {
            Ok(mask) => {
                let Ok(sample) = mask.sampler() else {
                    self.status = "Water scan returned an invalid mask.".into();
                    return;
                };
                if sample.bytes.iter().all(|&byte| byte == 0) {
                    self.status = "No mapped water found. The current water area was kept.".into();
                    return;
                }
                let before = self.project.clone();
                let Layer::Region(r) = &mut self.project.layers[index] else {
                    return;
                };
                *r.water_mask_mut().unwrap() = Some(Arc::new(mask));
                if self.project != before {
                    self.history.commit(before);
                }
                self.status = "Water scan saved in the project.".into();
            }
            Err(e) => self.status = format!("Water scan failed: {e:#}"),
        }
    }
    fn scan_water(&mut self, i: usize) {
        if self.water_scan.is_some() || self.project.locked(i) {
            return;
        }
        let Some(Layer::Region(r)) = self.project.layers.get(i) else {
            return;
        };
        let Some(saved_mask) = r.water_mask() else {
            return;
        };
        let grid = match Grid::for_region(r) {
            Ok(g) => g,
            Err(e) => {
                self.status = e.to_string();
                return;
            }
        };
        let auto = self.map_tile_mode() == crate::tiles::Mode::Auto;
        let online = auto || self.map_tile_mode() == crate::tiles::Mode::Online;
        let river_width = r.river.as_ref().map(|river| river.bundled_width);
        let cancel = Arc::new(AtomicBool::new(false));
        let worker = cancel.clone();
        self.water_scan = Some(Pending {
            owner: self.project.meta[i].id,
            kind: r.weather_kind().unwrap(),
            geometry: weather::geometry_hash(r),
            online: online && !auto,
            river_width,
            prior: saved_mask.clone(),
            cancel,
            job: Job::spawn(move || {
                if online {
                    let result = scan::fetch(grid, &worker);
                    if result.is_ok() || !auto || worker.load(Ordering::Relaxed) {
                        return result;
                    }
                }
                crate::regional_atlas::water_mask(grid, river_width, &worker)
            }),
        });
        self.status = if online {
            "Scanning mapped water and shorelines…"
        } else if river_width.is_some() {
            "Scanning bundled river centrelines and shorelines…"
        } else {
            "Scanning bundled coastlines and lakes…"
        }
        .into();
    }
}
pub fn controls(ui: &mut egui::Ui, app: &mut App, i: usize) {
    let Some(Layer::Region(r)) = app.project.layers.get(i) else {
        return;
    };
    let Some(saved_mask) = r.water_mask() else {
        return;
    };
    ui.separator();
    let online = matches!(app.map_tile_mode(), crate::tiles::Mode::Online | crate::tiles::Mode::Auto);
    if let Some(mask) = saved_mask {
        if mask.credit() == super::BUNDLED_CREDIT {
            let source = if mask.source == super::BUNDLED_RIVER_SOURCE {
                "Bundled water and approximate river channels"
            } else {
                "Bundled coastlines and lakes"
            };
            ui.hyperlink_to(
                format!("{source} | {} × {}", mask.grid.size[0], mask.grid.size[1]),
                "https://www.naturalearthdata.com/downloads/50m-physical-vectors/",
            );
        } else {
            ui.label(format!(
                "Saved water scan | {} × {} | zoom {}",
                mask.grid.size[0], mask.grid.size[1], mask.zoom
            ));
            ui.horizontal_wrapped(|ui| {
                ui.hyperlink_to("OpenFreeMap", "https://openfreemap.org/");
                ui.hyperlink_to("© OpenMapTiles", "https://openmaptiles.org/");
                ui.hyperlink_to(
                    "© OpenStreetMap contributors",
                    "https://www.openstreetmap.org/copyright",
                );
            });
        }
    }
    let saved = saved_mask.is_some();
    let has_river = r.river.is_some();
    let active = app
        .water_scan
        .as_ref()
        .is_some_and(|p| p.owner == app.project.meta[i].id);
    ui.horizontal_wrapped(|ui| {
        if active {
            ui.spinner();
            if ui.button("Cancel scan").clicked() {
                app.water_scan = None;
                app.status = "Water scan cancelled.".into();
            }
        } else if ui
            .add_enabled(
                app.water_scan.is_none(),
                egui::Button::new(match (online, saved) {
                    (true, true) => "Rescan water",
                    (true, false) => "Scan water and shore",
                    (false, true) => "Rescan bundled water",
                    (false, false) => "Scan bundled water",
                }),
            )
            .on_hover_text(if online {
                "Use OpenFreeMap water polygons, with bundled water data when offline."
            } else if has_river {
                "Use bundled coastlines, lakes and river centrelines with the selected channel width."
            } else {
                "Use bundled coastlines and lakes. Draw narrow rivers directly."
            })
            .clicked()
        {
            app.scan_water(i);
        }
        if saved
            && !active
            && ui.button("Use drawn area").clicked()
            && let Layer::Region(r) = &mut app.project.layers[i]
        {
            *r.water_mask_mut().unwrap() = None;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        project::{Project, Region},
        tiles::TileCache,
        water::ocean::Ocean,
    };
    fn fixture() -> (App, Mask, std::sync::mpsc::Sender<anyhow::Result<Mask>>) {
        let ctx = egui::Context::default();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        app.project = Project::default();
        let mut r = Region::new("Sea".into(), vec![[-1., 0.], [1., 0.], [0., 1.]]);
        r.ocean = Some(Box::new(Ocean::default()));
        app.project
            .insert_layer(0, Layer::Region(r.clone()), Default::default());
        let grid = Grid::for_region(&r).unwrap();
        let mask = Mask::encode(
            grid,
            &vec![true; grid.size[0] * grid.size[1]],
            8,
            "fixture".into(),
        )
        .unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        app.water_scan = Some(Pending {
            owner: app.project.meta[0].id,
            kind: weather::Kind::Ocean,
            geometry: weather::geometry_hash(&r),
            online: true,
            river_width: None,
            prior: None,
            cancel: Default::default(),
            job: Job::from_receiver(rx),
        });
        (app, mask, tx)
    }
    #[test]
    fn going_offline_cancels_online_scans_and_keeps_bundled_scans() {
        for online in [true, false] {
            let (mut app, mask, tx) = fixture();
            let pending = app.water_scan.as_mut().unwrap();
            pending.online = online;
            let cancel = pending.cancel.clone();
            app.cancel_online_water_scan();
            assert_eq!(app.water_scan.is_none(), online);
            assert_eq!(cancel.load(Ordering::Relaxed), online);
            assert_eq!(tx.send(Ok(mask)).is_err(), online);
        }
    }

    #[test]
    fn an_empty_scan_keeps_the_existing_water_area() {
        for with_previous_mask in [false, true] {
            let (mut app, mask, tx) = fixture();
            if with_previous_mask {
                let prior = Some(Arc::new(mask.clone()));
                let Layer::Region(region) = &mut app.project.layers[0] else {
                    panic!("expected an ocean layer");
                };
                *region.water_mask_mut().unwrap() = prior.clone();
                app.water_scan.as_mut().unwrap().prior = prior;
            }
            let before = app.project.clone();
            let undo_steps = app.history.past.len();
            let cells = vec![false; mask.grid.size[0] * mask.grid.size[1]];
            let empty =
                Mask::encode(mask.grid, &cells, 0, crate::water::BUNDLED_SOURCE.into()).unwrap();
            tx.send(Ok(empty)).unwrap();
            app.poll_water();
            assert_eq!(app.project, before);
            assert_eq!(app.history.past.len(), undo_steps);
            assert!(app.water_scan.is_none());
            assert!(app.status.contains("No mapped water"));
        }
    }

    #[test]
    fn bundled_coastline_scans_survive_undo_and_reopen_in_both_countries() {
        for (name, min, max, samples) in [
            (
                "อ่าวไทย",
                [99.6, 12.4],
                [100.9, 14.15],
                [([100.40, 12.75], true), ([99.90, 14.0], false)],
            ),
            (
                "ရန်ကုန်",
                [95.6, 15.3],
                [96.9, 17.0],
                [([96.6, 15.6], true), ([96.1, 16.8], false)],
            ),
        ] {
            verify_bundled_scan(name, min, max, samples, None);
        }
    }

    #[test]
    fn bundled_river_scan_uses_project_width_and_supports_undo() {
        let [lon, lat] = [96.03417, 22.025555];
        verify_bundled_scan(
            "မန္တလေး",
            [lon - 0.015, lat - 0.015],
            [lon + 0.015, lat + 0.015],
            [([lon, lat], true), ([lon + 0.012, lat], false)],
            Some(150.),
        );
    }

    fn verify_bundled_scan(
        name: &str,
        [left, bottom]: crate::geo::LonLat,
        [right, top]: crate::geo::LonLat,
        samples: [(crate::geo::LonLat, bool); 2],
        river_width: Option<f32>,
    ) {
        let ctx = egui::Context::default();
        let temporary = tempfile::tempdir().unwrap();
        let tiles = TileCache::with_mode(
            temporary.path().join("tiles"),
            Box::new(|| {}),
            crate::tiles::Mode::Bundled,
        );
        let mut app = App::with_tiles(&ctx, tiles);
        let mut region = Region::new(
            name.into(),
            vec![[left, bottom], [right, bottom], [right, top], [left, top]],
        );
        if let Some(width) = river_width {
            region.river = Some(Box::new(super::super::river::River {
                bundled_width: width,
                ..Default::default()
            }));
        } else {
            region.ocean = Some(Box::default());
        }
        app.project
            .insert_layer(0, Layer::Region(region), Default::default());
        let before = app.project.clone();
        app.scan_water(0);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while app.water_scan.is_some() && std::time::Instant::now() < deadline {
            app.poll_water();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(app.water_scan.is_none());
        assert!(app.status.contains("saved"), "{}", app.status);
        let validate = |project: &Project| {
            let Layer::Region(region) = &project.layers[0] else {
                panic!("missing region")
            };
            let mask = region.water_mask().and_then(Option::as_ref).unwrap();
            assert_eq!(mask.credit(), crate::water::BUNDLED_CREDIT);
            if let Some(width) = river_width {
                assert_eq!(region.river.as_ref().unwrap().bundled_width, width);
                assert_eq!(mask.source, crate::water::BUNDLED_RIVER_SOURCE);
            }
            let sampler = mask.sampler().unwrap();
            for (point, wet) in samples {
                assert_eq!(
                    sampler.sample(crate::geo::to_world(point)),
                    Some(wet),
                    "{name} {point:?}"
                );
            }
        };
        validate(&app.project);
        assert!(app.history.undo(&mut app.project));
        assert_eq!(app.project, before);
        assert!(app.history.redo(&mut app.project));
        let path = temporary.path().join(format!("{name}.omv"));
        crate::project::save(&app.project, &path).unwrap();
        validate(&crate::project::load(&path).unwrap());
        assert!(!temporary.path().join("tiles").exists());
    }

    #[test]
    #[ignore = "requires live OpenFreeMap water tiles"]
    fn river_editor_scan_saves_chao_phraya_and_preserves_undo() {
        let mut app = App::with_tiles(
            &egui::Context::default(),
            TileCache::without_workers(std::env::temp_dir()),
        );
        app.project = Project::default();
        let mut region = Region::new(
            "Chao Phraya".into(),
            vec![
                [100.484, 13.739],
                [100.496, 13.739],
                [100.496, 13.749],
                [100.484, 13.749],
            ],
        );
        region.river = Some(Box::default());
        app.project
            .insert_layer(0, Layer::Region(region), Default::default());
        let before = app.project.clone();
        app.scan_water(0);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while app.water_scan.is_some() && std::time::Instant::now() < deadline {
            app.poll_water();
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let Layer::Region(region) = &app.project.layers[0] else {
            unreachable!()
        };
        let mask = region
            .water_mask()
            .and_then(Option::as_ref)
            .expect(&app.status);
        let sampler = mask.sampler().unwrap();
        assert_eq!(
            sampler.sample(crate::geo::to_world([100.4900, 13.7440])),
            Some(true)
        );
        assert_eq!(
            sampler.sample(crate::geo::to_world([100.4889, 13.7436])),
            Some(false)
        );
        assert!(app.history.undo(&mut app.project));
        assert_eq!(app.project, before);
        assert!(app.history.redo(&mut app.project));
        let path = tempfile::tempdir().unwrap();
        let project = path.path().join("เจ้าพระยา.omv.json");
        crate::project::save(&app.project, &project).unwrap();
        let reopened = crate::project::load(&project).unwrap();
        let Layer::Region(reopened) = &reopened.layers[0] else {
            unreachable!()
        };
        let mask = reopened.water_mask().and_then(Option::as_ref).unwrap();
        let sampler = mask.sampler().unwrap();
        assert_eq!(
            sampler.sample(crate::geo::to_world([100.4900, 13.7440])),
            Some(true)
        );
        assert_eq!(
            sampler.sample(crate::geo::to_world([100.4889, 13.7436])),
            Some(false)
        );
    }

    #[test]
    fn water_scan_undo_restores_the_previous_layer_after_reorder() {
        let (mut app, mask, tx) = fixture();
        app.project.insert_layer(
            0,
            Layer::new_route(vec![[1., 1.], [2., 2.]], false),
            Default::default(),
        );
        let before = app.project.clone();
        tx.send(Ok(mask.clone())).unwrap();
        app.poll_water();
        assert!(
            matches!(&app.project.layers[1],Layer::Region(r) if r.ocean.as_ref().unwrap().mask.as_deref()==Some(&mask))
        );
        assert!(app.history.undo(&mut app.project));
        assert_eq!(app.project, before);
        assert!(app.history.redo(&mut app.project));
    }
    #[test]
    fn changed_locked_cancelled_or_failed_water_scan_keeps_the_project() {
        for action in 0..5 {
            let (mut app, mask, tx) = fixture();
            let cancel = app.water_scan.as_ref().unwrap().cancel.clone();
            match action {
                0 => {
                    if let Layer::Region(r) = &mut app.project.layers[0] {
                        r.points[0] = [-2., 0.];
                    }
                }
                1 => app.project.meta_mut(0).locked = true,
                2 => {
                    app.water_scan = None;
                }
                3 => {}
                _ => {
                    app.project.layers.clear();
                    app.project.meta.clear();
                }
            }
            let before = app.project.clone();
            let _ = tx.send(if action == 3 {
                Err(anyhow::anyhow!("Water provider offline"))
            } else {
                Ok(mask)
            });
            app.poll_water();
            assert_eq!(app.project, before);
            assert!(app.water_scan.is_none());
            assert!(cancel.load(Ordering::Relaxed));
            if action == 3 {
                assert!(app.status.contains("offline"));
            }
        }
    }
}
