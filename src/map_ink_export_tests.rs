#[test]
#[ignore = "requires GPU and FFmpeg"]
fn camera_ink_reveals_saved_styles_in_preview_and_webm() {
    use crate::{
        geo::View,
        project::{Aspect, Camera, CameraStop, Ease, MapStyle, MapTransition},
        tiles::TileKey,
    };
    let camera = Camera {
        center: [13., 42.],
        zoom: 5.,
        bearing: 0.,
        pitch: 0.,
    };
    let stop = |t, style, transition| CameraStop {
        t,
        hold: 0.,
        ease: Ease::Linear,
        cam: camera,
        style: Some(style),
        labels: None,
        dim: 0.,
        transition,
        zoom_delay: 0.,
        zoom_dur: None, camera_phase: None,
    };
    let mut project = Project {
        duration: 3.25,
        globe: false,
        labels: false,
        stops: vec![
            stop(0., MapStyle::Light, MapTransition::Dissolve),
            stop(2., MapStyle::Dark, MapTransition::InkBleed),
            stop(3., MapStyle::Light, MapTransition::Dissolve),
        ],
        export: ExportSettings {
            aspect: Aspect::Square,
            format: Format::WebM,
            ..es_mp4(320, 8)
        },
        ..Default::default()
    };
    project.stops[0].hold = 0.5;
    project.background.map = true;
    let loaded: Project = serde_json::from_str(&serde_json::to_string(&project).unwrap()).unwrap();
    let size = project.export.size();
    let view = View::new(&camera, size.map(|n| n as f32), false);
    let fixtures = tempfile::tempdir().unwrap();
    let tiles = TileCache::without_workers(fixtures.path().join("tiles"));
    let green = [36, 183, 65];
    let pink = [212, 41, 100];
    for (style, [r, g, b]) in [(MapStyle::Light, green), (MapStyle::Dark, pink)] {
        let image = Arc::new(egui::ColorImage::filled(
            [32, 32],
            egui::Color32::from_rgb(r, g, b),
        ));
        for id in view.visible_tiles(style.max_zoom()) {
            tiles.insert_ready(
                TileKey {
                    url: style.url(),
                    id,
                },
                image.clone(),
            );
        }
    }

    let rs = test_rs();
    let cancel = AtomicBool::new(false);
    let mut gpu = Gpu::new(&rs, size, &project);
    let output = fixtures.path().join("camera-ink.webm");
    run(&loaded, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let decoded = decoded_rgba(&output);
    let stride = (size[0] * size[1] * 4) as usize;
    assert_eq!(decoded.len(), 26 * stride);
    let center_row = |frame: &[u8], x: usize| {
        let offset = ((size[1] as usize / 2) * size[0] as usize + x) * 4;
        [frame[offset], frame[offset + 1], frame[offset + 2]]
    };
    let near = |actual: [u8; 3], expected: [u8; 3]| {
        assert!(
            actual
                .into_iter()
                .zip(expected)
                .all(|(a, b)| a.abs_diff(b) < 22),
            "pixel {actual:?} did not match {expected:?}"
        );
    };
    for (index, left, right) in [
        (2, green, green),
        (10, pink, green),
        (16, pink, pink),
        (24, green, green),
    ] {
        let time = index as f32 / 8.;
        let rendered = render_frame(&mut gpu, &project, time, 8, 1, &tiles, &cancel)
            .unwrap()
            .0;
        let archived = &decoded[index * stride..(index + 1) * stride];
        for frame in [&rendered[..], archived] {
            near(center_row(frame, 30), left);
            near(center_row(frame, 290), right);
            if index == 10 {
                assert!((125..195).any(|x| center_row(frame, x).into_iter().all(|v| v < 30)));
            }
        }
        if index == 10
            && let Some(path) = std::env::var_os("OMV_INK_FIXTURE")
        {
            image::save_buffer(path, &rendered, size[0], size[1], image::ColorType::Rgba8).unwrap();
        }
    }
    let dissolve = &decoded[20 * stride..21 * stride];
    let middle = center_row(dissolve, 30);
    near(center_row(dissolve, 290), middle);
    assert!(
        middle[0] > green[0] + 30 && middle[1] > pink[1] + 30,
        "{middle:?}"
    );

    for offset in [8, 19] {
        let mut trimmed = loaded.clone();
        assert!(crate::timeline::trim_before(&mut trimmed, offset as f32 / 8.));
        for index in 0..3 {
            let time = index as f32 / 8.;
            let original =
                render_frame(&mut gpu, &loaded, time + offset as f32 / 8., 8, 1, &tiles, &cancel)
                    .unwrap()
                    .0;
            let resumed = render_frame(&mut gpu, &trimmed, time, 8, 1, &tiles, &cancel)
                .unwrap()
                .0;
            let max_error = resumed.iter().zip(&original).map(|(a, b)| a.abs_diff(*b)).max();
            assert!(max_error <= Some(2), "trimmed frame {index}, offset {offset}: {max_error:?}");
        }
    }
}

#[test]
#[ignore = "requires GPU and FFmpeg"]
fn canvas_palettes_share_base_tiles_and_preserve_label_colors_in_export() {
    use crate::{
        geo::View,
        project::{Aspect, Camera, CameraStop, Ease, MapStyle},
        tiles::TileKey,
    };
    let camera = Camera {
        center: [98.4, 17.1],
        zoom: 6.,
        bearing: 0.,
        pitch: 0.,
    };
    let stop = |t, style| CameraStop {
        t,
        hold: 0.,
        ease: Ease::Linear,
        cam: camera,
        style: Some(style),
        labels: None,
        dim: 0.,
        transition: Default::default(),
        zoom_delay: 0.,
        zoom_dur: None, camera_phase: None,
    };
    let mut p = Project {
        duration: 1.25,
        globe: false,
        labels: false,
        stops: vec![stop(0., MapStyle::Sand), stop(1., MapStyle::Slate)],
        export: ExportSettings {
            aspect: Aspect::Square,
            format: Format::WebM,
            ..es_mp4(720, 24)
        },
        ..Default::default()
    };
    p.background.map = true;
    let size = p.export.size();
    let view = View::new(&camera, size.map(|n| n as f32), false);
    let dir = tempfile::tempdir().unwrap();
    let tiles = TileCache::without_workers(dir.path().join("tiles"));
    let base = Arc::new(ColorImage::filled([12, 12], Color32::from_gray(200)));
    let label = Color32::from_rgb(38, 78, 210);
    let labels = Arc::new(ColorImage::filled([12, 12], label));
    for id in view.visible_tiles(MapStyle::Light.max_zoom()) {
        tiles.insert_ready(
            TileKey {
                url: MapStyle::Light.url(),
                id,
            },
            base.clone(),
        );
        tiles.insert_ready(
            TileKey {
                url: MapStyle::Light.labels_url().unwrap(),
                id,
            },
            labels.clone(),
        );
    }
    let rs = test_rs();
    let cancel = AtomicBool::new(false);
    let mut gpu = Gpu::new(&rs, size, &p);
    let offset = ((size[1] / 2 + 8) * size[0] * 4 + size[0] / 2 * 4) as usize;
    let pixel = |frame: &[u8]| -> [u8; 3] { frame[offset..offset + 3].try_into().unwrap() };
    let frame = |gpu: &mut Gpu, p: &Project, time| {
        let (pixels, complete) = render_frame(gpu, p, time, 24, 1, &tiles, &cancel).unwrap();
        assert!(complete);
        pixel(&pixels)
    };
    let sand = MapStyle::Sand.palette().unwrap()[1];
    let slate = MapStyle::Slate.palette().unwrap()[1];
    assert_eq!(frame(&mut gpu, &p, 0.), sand);
    assert_eq!(frame(&mut gpu, &p, 1.), slate);
    let middle = frame(&mut gpu, &p, 0.5);
    assert!(sand[0] > middle[0] && middle[0] > slate[0]);
    assert!(sand[2] < middle[2] && middle[2] < slate[2]);
    let labelled = Project {
        labels: true,
        ..p.clone()
    };
    assert_eq!(
        frame(&mut gpu, &labelled, 0.5),
        [label.r(), label.g(), label.b()]
    );
    assert_eq!(frame(&mut gpu, &p, 0.), sand);

    let path = dir.path().join("canvas-palettes.omv.json");
    crate::project::save(&p, &path).unwrap();
    let reopened = crate::project::load(&path).unwrap();
    assert_eq!(reopened.stops[0].style, Some(MapStyle::Sand));
    assert_eq!(reopened.stops[1].style, Some(MapStyle::Slate));
    let movie = dir.path().join("canvas-palettes.webm");
    run(&reopened, &movie, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let bytes = decoded_rgba(&movie);
    let stride = (size[0] * size[1] * 4) as usize;
    assert_eq!(bytes.len(), 30 * stride);
    for (index, target) in [(0, sand), (12, middle), (24, slate)] {
        let found = pixel(&bytes[index * stride..(index + 1) * stride]);
        assert!(
            found.iter().zip(target).all(|(a, b)| a.abs_diff(b) <= 6),
            "{found:?} vs {target:?}"
        );
    }
}

#[test]
#[ignore = "requires GPU and FFmpeg"]
fn terrain_styles_elevation_tiles_and_overzooms_in_webm() {
    render_overzoomed_map_style(crate::project::MapStyle::Terrain, [131, 132, 0], 15);
}

#[test]
#[ignore = "requires GPU and FFmpeg"]
fn waterways_keeps_raster_colors_and_overzooms_in_webm() {
    render_overzoomed_map_style(crate::project::MapStyle::Waterways, [111, 174, 192], 14);
}

#[test]
#[ignore = "requires GPU and FFmpeg"]
fn detailed_keeps_raster_colors_and_overzooms_in_webm() {
    render_overzoomed_map_style(crate::project::MapStyle::Detailed, [221, 157, 102], 14);
}

fn render_overzoomed_map_style(style: crate::project::MapStyle, rgb: [u8; 3], max_zoom: u8) {
    use crate::{
        geo::View,
        project::{Aspect, Camera, CameraStop, Ease, MapStyle},
        tiles::TileKey,
    };
    let camera = Camera {
        center: [96.56, 20.62],
        zoom: 18.,
        bearing: 0.,
        pitch: 0.,
    };
    let mut project = Project {
        duration: 1.,
        globe: false,
        labels: false,
        style,
        stops: vec![CameraStop {
            t: 0.,
            hold: 0.,
            ease: Ease::Linear,
            cam: camera,
            style: Some(style),
            labels: None,
            dim: 0.,
            transition: Default::default(),
            zoom_delay: 0.,
            zoom_dur: None, camera_phase: None,
        }],
        export: ExportSettings {
            aspect: Aspect::Square,
            format: Format::WebM,
            ..es_mp4(720, 24)
        },
        ..Default::default()
    };
    project.background.map = true;
    let dir = tempfile::tempdir().unwrap();
    let tiles = TileCache::without_workers(dir.path().join("tiles"));
    let size = project.export.size();
    let view = View::new(&camera, size.map(|n| n as f32), false);
    let raster = Arc::new(ColorImage::filled(
        [16, 16],
        Color32::from_rgb(rgb[0], rgb[1], rgb[2]),
    ));
    let label = Color32::from_rgb(81, 45, 171);
    for id in view.visible_tiles(style.max_zoom()) {
        assert_eq!(id.z, max_zoom);
        tiles.insert_ready(
            TileKey {
                url: style.url(),
                id,
            },
            raster.clone(),
        );
        if let Some(url) = style.labels_url() {
            tiles.insert_ready(TileKey { url, id }, Arc::new(ColorImage::filled([16, 16], label)));
        }
    }
    let rs = test_rs();
    let cancel = AtomicBool::new(false);
    let mut gpu = Gpu::new(&rs, size, &project);
    let offset = ((size[1] / 2 * size[0] + size[0] / 2) * 4) as usize;
    let pixel = |bytes: &[u8]| -> [u8; 3] { bytes[offset..offset + 3].try_into().unwrap() };
    let (preview, complete) =
        render_frame(&mut gpu, &project, 0.5, 24, 1, &tiles, &cancel).unwrap();
    assert!(complete);
    let rendered = pixel(&preview);
    if style == MapStyle::Terrain {
        assert_ne!(rendered, rgb);
        assert!(rendered[0] > rendered[2] && rendered[2] > 100);
    } else {
        assert_eq!(rendered, rgb);
    }
    let labelled = Project {
        labels: true,
        ..project.clone()
    };
    let (preview, complete) =
        render_frame(&mut gpu, &labelled, 0.5, 24, 1, &tiles, &cancel).unwrap();
    assert!(complete);
    if style.labels_url().is_some() {
        assert_eq!(pixel(&preview), [label.r(), label.g(), label.b()]);
    } else {
        assert_eq!(pixel(&preview), rendered);
    }
    let saved = dir.path().join("overzoom.omv.json");
    crate::project::save(&project, &saved).unwrap();
    let reopened = crate::project::load(&saved).unwrap();
    assert_eq!(reopened.style, style);
    let output = dir.path().join("overzoom.webm");
    let warnings = run(&reopened, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    assert!(warnings.is_empty());
    assert_eq!(count_frames(&output), 24);
    let decoded = crate::video::decode_frame(&output, 0.5, 720, &cancel).unwrap();
    assert!(
        pixel(decoded.as_raw())
            .iter()
            .zip(rendered)
            .all(|(a, b)| a.abs_diff(b) <= 6)
    );
}

#[test]
#[ignore = "requires GPU and FFmpeg"]
fn first_run_regional_project_saves_and_exports_offline() {
    use crate::{
        geo::View,
        map_services::{Client, Settings},
        project::{self as document, Camera, CameraStop, Ease, Layer, LayerMeta, MapStyle},
    };
    let camera = Camera { center: [97.9, 17.8], zoom: 5., bearing: 0., pitch: 0. };
    // the new-project default: bundled, so the test cannot reach the network
    let mut project = Project {
        style: Project::default().style,
        labels: true,
        atlas_labels: document::AtlasLabels::Bilingual,
        atlas_label_size: document::AtlasLabelSize::Large,
        globe: false,
        duration: 1.,
        stops: vec![CameraStop {
            t: 0., hold: 0., ease: Ease::Linear, cam: camera, style: None, labels: None,
            dim: 0., transition: Default::default(), zoom_delay: 0., zoom_dur: None, camera_phase: None,
        }],
        export: ExportSettings { format: Format::WebM, ..es_mp4(720, 24) },
        ..Project::default()
    };
    let dir = tempfile::tempdir().unwrap();
    let disk = dir.path().join("tiles");
    let mode = crate::tiles::Mode::Bundled;
    let settings = Settings::load_from(&dir.path().join("map-services.json")).unwrap();
    assert!(settings.cache_only);
    let client = Client::new().unwrap();
    let place = crate::map_services::Place {
        name: "เชียงใหม่".into(),
        point: [98.9853, 18.7883],
        extent: None,
        country: "Thailand".into(),
        country_code: "TH".into(),
        bundled: true,
    };
    assert_eq!(place.country_code, "TH");
    let boundary = crate::boundary_pick::resolve(&client, &settings, place.point, 2).unwrap();
    assert!(boundary.detail.contains("ADM2"), "{}", boundary.detail);
    assert_eq!(boundary.source.license, "CC BY 3.0 IGO");
    project.insert_layer(0, Layer::Region(boundary.region), LayerMeta {
        source: Some(boundary.source), ..Default::default()
    });
    project.insert_layer(1, Layer::new_marker(place.point, place.name, [244, 182, 68, 255], 0.), LayerMeta {
        source: Some(crate::project::LayerSource { provider: "Natural Earth".into(), url: crate::regional_places::SOURCE.into(), ..Default::default() }), ..Default::default()
    });
    let project_path = dir.path().join("เชียงใหม่.omv");
    document::save(&project, &project_path).unwrap();
    let reopened = document::load(&project_path).unwrap();
    assert_eq!(reopened.layers.len(), 2);
    assert_eq!(reopened.atlas_labels, document::AtlasLabels::Bilingual);
    assert_eq!(reopened.atlas_label_size, document::AtlasLabelSize::Large);
    assert_eq!(reopened.meta(1).source.unwrap().provider, "Natural Earth");
    let project = reopened;
    let tiles = TileCache::with_mode(disk.clone(), Box::new(|| {}), mode);
    let rs = test_rs();
    let [w, h] = project.export.size();
    let view = View::new(&camera, [w as f32, h as f32], false);
    let offset = |point| {
        let [x, y] = view.project(crate::geo::to_world(point)).unwrap();
        assert!((0. ..w as f32).contains(&x) && (0. ..h as f32).contains(&y));
        (y as usize * w as usize + x as usize) * 4
    };
    let land = offset([96.1, 16.3]);
    let sea = offset([93.8, 14.5]);
    let cancel = AtomicBool::new(false);
    let mut gpu = Gpu::new(&rs, [w, h], &project);
    let (preview, complete) = render_frame(&mut gpu, &project, 0., 24, 1, &tiles, &cancel).unwrap();
    assert!(complete);
    assert_ne!(&preview[land..land + 3], &preview[sea..sea + 3]);
    let mut smaller = project.clone();
    smaller.atlas_label_size = document::AtlasLabelSize::Small;
    let (smaller_frame, complete) =
        render_frame(&mut gpu, &smaller, 0., 24, 1, &tiles, &cancel).unwrap();
    assert!(complete);
    assert!(preview.iter().zip(&smaller_frame).filter(|(a, b)| a != b).count() > 100);
    let mut english = project.clone();
    english.atlas_labels = document::AtlasLabels::English;
    let (english_frame, complete) =
        render_frame(&mut gpu, &english, 0., 24, 1, &tiles, &cancel).unwrap();
    assert!(complete);
    assert!(preview.iter().zip(&english_frame).filter(|(a, b)| a != b).count() > 100);

    let mut hidden_labels = project.clone();
    hidden_labels.stops[0].labels = Some(false);
    let (hidden_frame, complete) =
        render_frame(&mut gpu, &hidden_labels, 0., 24, 1, &tiles, &cancel).unwrap();
    assert!(complete);
    assert!(preview.iter().zip(&hidden_frame).filter(|(a, b)| a != b).count() > 100);
    hidden_labels.atlas_labels = document::AtlasLabels::English;
    hidden_labels.atlas_label_size = document::AtlasLabelSize::Small;
    assert_eq!(
        render_frame(&mut gpu, &hidden_labels, 0., 24, 1, &tiles, &cancel).unwrap().0,
        hidden_frame,
        "a camera stop overrides the project place-name display"
    );

    let output = dir.path().join("regional.webm");
    let warnings = run(&project, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    let decoded = crate::video::decode_frame(&output, 0., w.max(h), &cancel).unwrap();
    for pixel in [land, sea] {
        assert!(decoded.as_raw()[pixel..pixel + 3].iter().zip(&preview[pixel..pixel + 3])
            .all(|(a,b)| a.abs_diff(*b) <= 8));
    }
    let (mut bilingual_error, mut english_error) = (0u64, 0u64);
    for ((&bilingual, &english), &exported) in preview.iter().zip(&english_frame).zip(decoded.as_raw()) {
        if bilingual.abs_diff(english) > 20 {
            bilingual_error += u64::from(exported.abs_diff(bilingual));
            english_error += u64::from(exported.abs_diff(english));
        }
    }
    assert!(bilingual_error < english_error, "encoded labels should match the bilingual preview");
    let mut close_up = project.clone();
    close_up.layers.clear();
    close_up.meta.clear();
    close_up.stops[0].cam.center = [98.98, 18.79];
    close_up.stops[0].cam.zoom = 9.;
    close_up.style = MapStyle::Light;
    let (light, complete) =
        render_frame(&mut gpu, &close_up, 0., 24, 1, &tiles, &cancel).unwrap();
    assert!(complete);
    close_up.style = MapStyle::Detailed;
    let (detailed, complete) =
        render_frame(&mut gpu, &close_up, 0., 24, 1, &tiles, &cancel).unwrap();
    assert!(complete);
    let top_half_bytes = (w * (h / 2) * 4) as usize;
    let changed = light[..top_half_bytes].iter().zip(&detailed[..top_half_bytes])
        .filter(|(a, b)| a != b).count();
    assert!(changed > 100, "expected road linework above the attribution ({changed} bytes)");
    assert!(!disk.exists(), "bundled rasterization does not write a tile cache");
}
