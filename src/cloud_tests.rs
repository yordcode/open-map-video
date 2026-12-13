use super::*;
fn site() -> crate::weather::Site {
    crate::weather::Site {
        anchor: [179.997, 12.],
        edge_m: 1000.,
        edge_ratio: 0.4,
        part: 0,
        phase: 0.32,
        depth: 0.7,
    }
}
#[test]
fn moving_cloud_keeps_speed_bearing_and_footprint_across_seek() {
    let s = site();
    let clouds = Clouds {
        size: 190.,
        altitude: 300.,
        speed: 12.,
        direction: 90.,
        ..Default::default()
    };
    let a = clouds.sample(0, &s, 1.);
    let b = clouds.sample(0, &s, 1.25);
    assert_eq!(a, clouds.sample(0, &s, 24. / 24.));
    assert!(((b.offset - a.offset).x - 3.).abs() < 1e-5);
    assert!((b.offset.y - a.offset.y).abs() < 1e-5);
    for t in [10., 600., 0., -0.8, 1.] {
        let p = clouds.sample(0, &s, t);
        assert!(p.offset.length() + p.radius <= s.edge_m as f64 + 1e-5);
    }
    let still = Clouds {
        speed: 0.,
        ..clouds.clone()
    };
    assert_eq!(still.sample(1, &s, 0.), still.sample(1, &s, 450.));
    let north = Clouds {
        direction: 0.,
        ..clouds.clone()
    };
    assert!(
        ((north.sample(0, &s, 1.25).offset - north.sample(0, &s, 1.).offset).y + 3.).abs() < 1e-5
    );
}

#[test]
fn physical_cloud_and_shadow_vertices_project_at_two_resolutions() {
    use crate::project::Camera;
    let mut clouds = Clouds {
        altitude: 280.,
        speed: 0.,
        size: 125.,
        ..Default::default()
    };
    let anchor = [179.9998, 57.];
    let s = site();
    let rect_origin = egui::pos2(13., 29.);
    for globe in [false, true] {
        let camera = Camera {
            center: anchor,
            zoom: if globe { 5. } else { 17. },
            pitch: 48.,
            bearing: 38.,
        };
        for size in [egui::vec2(640., 480.), egui::vec2(1280., 960.)] {
            let view = View::new(&camera, size.into(), globe);
            let rect = Rect::from_min_size(rect_origin, size);
            let sample = clouds.sample(0, &s, 1.5);
            let alt = sample.altitude;
            let dome = sample.radius * 0.33;
            let p = Patch {
                center: anchor,
                sample,
                flash: 0.,
                depth: 1.,
            };
            let light = Sun {
                azimuth: 90.,
                elevation: 45.,
                shadow_stretch: 1.,
                ..Default::default()
            };
            let draw = Drawing {
                settings: &clouds,
                view: &view,
                rect,
                alpha: 1.,
                shadow: shadow_direction(light),
            };
            for pass in [Pass::Body, Pass::Shadow] {
                let mut mesh = Mesh::default();
                draw.patch(&mut mesh, &p, pass);
                assert_eq!(mesh.indices.len(), SUBDIV * SUBDIV * 6);
                let actual = mesh.vertices[(SUBDIV + 1) * (SUBDIV / 2) + SUBDIV / 2].pos;
                let expected = if matches!(pass, Pass::Body) {
                    let v =
                        view.model_to_clip(anchor).unwrap() * DVec4::new(0., alt + dome, 0., 1.);
                    rect.min
                        + egui::vec2(
                            ((1. + v.x / v.w) * 0.5) as f32 * size.x,
                            ((1. - v.y / v.w) * 0.5) as f32 * size.y,
                        )
                } else {
                    let lon = anchor[0]
                        - (alt + dome) / (6_378_137. * anchor[1].to_radians().cos()) * 180.
                            / std::f64::consts::PI;
                    Pos2::from(view.project(to_world([lon, anchor[1]])).unwrap())
                        + rect.min.to_vec2()
                };
                assert!(
                    expected.distance(actual) < 0.02,
                    "projected center {actual:?}, expected {expected:?}"
                );
            }
        }
    }
    clouds.direction = f32::NAN;
    clouds.size = -1.;
    clouds.count = usize::MAX;
    clouds.normalize();
    assert_eq!(clouds.direction, Clouds::default().direction);
    assert_eq!(clouds.size, 0.2);
    assert_eq!(clouds.count, MAX_CLOUDS);
}
#[test]
fn near_clipping_interpolates_uv_and_light_without_writing_invalid_vertices() {
    let c = |x, y, z, u| Corner {
        clip: DVec4::new(x, y, z, 1.),
        uv: egui::pos2(u, 0.5),
        gain: u,
    };
    let mut mesh = Mesh::default();
    let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(640., 480.));
    clipped_triangle(
        &mut mesh,
        [
            c(-0.1, -0.2, -0.4, 0.),
            c(0.2, 0.3, 0.4, 1.),
            c(0.4, -0.2, 0.4, 1.),
        ],
        rect,
        Color32::WHITE,
    );
    assert_eq!(mesh.vertices.len(), 4);
    assert_eq!(mesh.indices.len(), 6);
    assert_eq!(
        mesh.vertices
            .iter()
            .filter(|v| (v.uv.x - 0.5).abs() < 1e-5)
            .count(),
        2
    );
    assert!(
        mesh.vertices
            .iter()
            .all(|v| v.pos.is_finite() && v.color.a() > 0)
    );
}
#[test]
fn cloud_files_presets_and_original_clock_survive_timeline_cuts() {
    use crate::project::{Layer, Project};
    let mut r = Region::new("Clouds".into(), vec![[0., 0.], [0.01, 0.], [0., 0.02]]);
    r.start = 1.;
    r.end = 6.;
    assert!(serde_json::to_value(&r).unwrap().get("clouds").is_none());
    let mut clouds = Clouds::for_area(812, 2100.);
    clouds.direction = 128.;
    clouds.opacity = 0.7;
    clouds.preset(Form::Storm, 2100.);
    assert_eq!(
        (clouds.seed, clouds.direction, clouds.opacity),
        (812, 128., 0.7)
    );
    assert!(clouds.flashes > 0.);
    r.clouds = Some(Box::new(clouds.clone()));
    let mut p = Project {
        duration: 7.,
        layers: vec![Layer::Region(r)],
        ..Default::default()
    };
    assert!(crate::timeline::split_layer(&mut p, 0, 3.));
    assert!(crate::timeline::trim_before(&mut p, 3.));
    let path = std::env::temp_dir().join(format!("omv-clouds-{}.omv.json", std::process::id()));
    crate::project::save(&p, &path).unwrap();
    let loaded = crate::project::load(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    let Layer::Region(r) = &loaded.layers[0] else {
        panic!()
    };
    assert_eq!(r.weather_kind(), Some(crate::weather::Kind::Clouds));
    assert_eq!(r.clouds.as_deref(), Some(&clouds));
    let clock = loaded.meta(0).animation_span.unwrap();
    assert_eq!(
        clouds.sample(4, &site(), 3.75 - 1.),
        clouds.sample(4, &site(), 0.75 - clock[0])
    );
}

#[test]
fn cloud_shadow_clips_at_the_horizon_and_keeps_atlas_coordinates() {
    let camera = crate::project::Camera {
        center: [0., 0.],
        zoom: 4.,
        pitch: 0.,
        bearing: 0.,
    };
    let rect = Rect::from_min_size(egui::pos2(7., 19.), egui::vec2(800., 600.));
    let view = View::new(&camera, rect.size().into(), true);
    let globe = GlobeClip::new(&view).unwrap();
    let (center, radius) = view.globe_disc().unwrap();
    let (_, cap) = view.globe_cap();
    let patch = Patch {
        center: [cap.to_degrees() + 0.65, 0.],
        sample: Sample {
            offset: DVec2::ZERO,
            radius: 160_000.,
            altitude: 55_000.,
            rotation: 0.,
            aspect: 0.52,
            alpha: 1.,
            variant: 1,
        },
        flash: 0.,
        depth: 1.,
    };
    let settings = Clouds::default();
    let mut draw = Drawing {
        settings: &settings,
        view: &view,
        rect,
        shadow: DVec2::new(-1., 0.),
        alpha: 1.,
    };

    let mut mesh = Mesh::default();
    draw.ground_shadow(&mut mesh, &globe, &patch);
    assert!(!mesh.indices.is_empty());
    let max_u = mesh
        .vertices
        .iter()
        .map(|v| v.uv.x)
        .fold(f32::NEG_INFINITY, f32::max);
    let right = mesh
        .vertices
        .iter()
        .map(|v| v.pos.x)
        .fold(f32::NEG_INFINITY, f32::max);
    assert!(
        (right - rect.min.x - center[0] - radius).abs() < 0.015,
        "shadow ends at {right}"
    );
    assert!(
        (0.32..0.41).contains(&max_u),
        "shadow cut keeps its atlas UV: {max_u}"
    );
    assert!(
        mesh.vertices
            .iter()
            .all(
                |v| (v.pos - rect.min - egui::vec2(center[0], center[1])).length() <= radius + 0.03
            )
    );

    draw.shadow = DVec2::new(4., 0.);
    let mut hidden = Mesh::default();
    draw.ground_shadow(&mut hidden, &globe, &patch);
    assert!(hidden.indices.is_empty());
}
