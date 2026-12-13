use super::*;
use crate::project::{Layer, PolygonPart, Project};
use crate::timing::extend_clock;
use crate::weather::{MAX_VERTICES, radius_frame, resize};
use egui::Pos2;

fn area() -> Region {
    let ring = |a, b, c, d| vec![[a, b], [c, b], [c, d], [a, d]];
    let mut r = Region::new("Rain".into(), ring(179.6, -0.3, -179.6, 0.3));
    r.holes.push(ring(179.9, -0.1, -179.9, 0.1));
    r.parts.push(PolygonPart {
        points: ring(178.0, -0.2, 178.3, 0.2),
        holes: vec![],
    });
    r
}

#[test]
fn landings_keep_holes_islands_and_the_dateline() {
    let r = area();
    let first = Field::new(&r, 45).unwrap();
    let again = Field::new(&r, 45).unwrap();
    let changed = Field::new(&r, 46).unwrap();
    assert_eq!(first.sites, again.sites);
    assert_ne!(first.sites, changed.sites);
    let mut islands = 0;
    for drop in &first.sites {
        let [x, y] = drop.anchor;
        if (178.0..=178.3).contains(&x) {
            islands += 1;
            assert!(y.abs() <= 0.2);
        } else {
            let dx = (x - 180.0 + 180.0).rem_euclid(360.0) - 180.0;
            assert!(dx.abs() <= 0.4 && y.abs() <= 0.3);
            assert!(dx.abs() >= 0.1 || y.abs() >= 0.1);
        }
    }
    assert!((50..first.sites.len() / 2).contains(&islands));
}
#[test]
fn split_and_trim_retain_rain_clock_and_saved_seed() {
    let mut r = area();
    r.start = 1.;
    r.end = 8.;
    assert!(
        !serde_json::to_value(&r)
            .unwrap()
            .as_object()
            .unwrap()
            .contains_key("rain")
    );
    r.rain = Some(Box::new(Rain {
        seed: 42,
        ..Default::default()
    }));
    let mut project = Project {
        layers: vec![Layer::Region(r)],
        duration: 10.,
        ..Default::default()
    };
    assert!(crate::timeline::split_layer(&mut project, 0, 4.));
    for i in 0..2 {
        assert_eq!(project.meta(i).animation_span, Some([1., 8.]));
    }
    assert!(crate::timeline::trim_before(&mut project, 4.));
    assert_eq!(project.meta(0).animation_span, Some([-3., 4.]));
    let saved = serde_json::to_string(&project).unwrap();
    let reopening: Project = serde_json::from_str(&saved).unwrap();
    assert_eq!(reopening.layers, project.layers);
}

#[test]
fn projected_drops_track_camera_and_scale_at_equivalent_times() {
    use crate::project::Camera;
    let field = Field::new(&area(), 7).unwrap();
    let rain = Rain {
        intensity: 1.,
        height: 8000.,
        haze: 0.,
        outline: false,
        splashes: false,
        ..Default::default()
    };
    let camera = Camera {
        center: [180., 0.],
        zoom: 9.,
        pitch: 35.,
        bearing: 30.,
    };
    let draw = |cam: &Camera, w, fps: f32, frame: u32| {
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(w, w * 0.75));
        field.mesh(
            &rain,
            frame as f32 / fps,
            1.,
            &View::new(cam, rect.size().into(), false),
            rect,
            None,
        )
    };
    let a = draw(&camera, 640., 24., 12);
    let b = draw(&camera, 1280., 60., 30);
    assert_eq!(a.vertices.len(), MAX_SITES * 4);
    assert_eq!(a.indices, b.indices);
    for (p, q) in a.vertices.iter().zip(&b.vertices) {
        assert!(p.pos.distance(q.pos / 2.) < 0.001);
        assert_eq!(p.color, q.color);
    }
    assert_ne!(a.vertices, draw(&camera, 640., 24., 13).vertices);
    let moved = Camera {
        bearing: 85.,
        center: [179.9, 0.1],
        ..camera
    };
    // The centerline of the first drop's leading edge must project from its own
    // physical landing, height and east/north wind, with either camera.
    for cam in [camera, moved] {
        let d = &field.sites[0];
        let depth = 1. - rain.depth * (1. - d.depth) * 0.75;
        let phase = (0.5 * rain.speed * (0.8 + 0.4 * d.depth) + d.phase).fract();
        let height = rain.height * depth;
        let drift = (height * rain.slant.to_radians().tan()).min(d.edge_m * 0.92);
        let remaining = 1. - phase;
        let world = glam::DVec3::new(
            (-remaining * drift * rain.wind.to_radians().sin()) as f64,
            (remaining * height) as f64,
            (remaining * drift * rain.wind.to_radians().cos()) as f64,
        );
        let v = View::new(&cam, [640., 480.], false)
            .model_to_clip(d.anchor)
            .unwrap()
            * world.extend(1.);
        let expected = egui::pos2(
            ((1. + v.x / v.w) * 320.) as f32,
            ((1. - v.y / v.w) * 240.) as f32,
        );
        let mesh = draw(&cam, 640., 60., 30);
        let center = mesh.vertices[1].pos.lerp(mesh.vertices[2].pos, 0.5);
        assert!(expected.distance(center) < 0.01);
    }
}

#[test]
fn field_budget_and_parameter_changes() {
    let points = (0..MAX_VERTICES)
        .map(|i| {
            let (y, x) = (i as f64 * std::f64::consts::TAU / MAX_VERTICES as f64).sin_cos();
            [x * 0.003, y * 0.003]
        })
        .collect();
    let mut region = Region::new("rain".into(), points);
    let mut cache = Cache::default();
    let started = std::time::Instant::now();
    let field = cache.field(&region, 23).unwrap();
    let cold = started.elapsed();
    let camera = crate::project::Camera {
        center: [0., 0.],
        pitch: 35.,
        bearing: 10.,
        zoom: 17.,
    };
    let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(1920., 1080.));
    let view = View::new(&camera, rect.size().into(), false);
    let settings = Rain {
        intensity: 1.,
        outline: true,
        ..Default::default()
    };
    let started = std::time::Instant::now();
    let mesh = field.mesh(&settings, 1., 1., &view, rect, None);
    println!(
        "Rain max boundary, 768 drops at 1080p: prepare {cold:?}, mesh {:?}, {} triangles",
        started.elapsed(),
        mesh.indices.len() / 3
    );
    assert!(mesh.vertices.len() < MAX_VERTICES * 8 + MAX_SITES * 32);
    for change in [
        Rain {
            intensity: 0.1,
            ..settings.clone()
        },
        Rain {
            core: 1.,
            ..settings.clone()
        },
        Rain {
            height: 20.,
            ..settings.clone()
        },
        Rain {
            wind: 10.,
            ..settings.clone()
        },
        Rain {
            slant: 0.,
            ..settings.clone()
        },
        Rain {
            width: 6.,
            ..settings.clone()
        },
        Rain {
            length: 0.5,
            ..settings.clone()
        },
        Rain {
            speed: 0.2,
            ..settings.clone()
        },
        Rain {
            depth: 0.,
            ..settings.clone()
        },
        Rain {
            color: [255, 0, 10],
            ..settings.clone()
        },
        Rain {
            softness: 0.,
            ..settings.clone()
        },
        Rain {
            outline: false,
            ..settings.clone()
        },
        Rain {
            splashes: false,
            ..settings.clone()
        },
    ] {
        assert_ne!(
            mesh.vertices,
            field.mesh(&change, 1., 1., &view, rect, None).vertices
        );
    }
    region.points.push([0., 0.]);
    assert!(cache.field(&region, 23).is_err());
    let mut rain = Rain {
        height: f32::NAN,
        opacity: 3.,
        speed: -1.,
        ..Default::default()
    };
    rain.normalize();
    assert_eq!(
        (rain.height, rain.opacity, rain.speed),
        (Rain::default().height, 1., 0.05)
    );
}

#[test]
fn radius_and_project_file_keep_the_edited_rain_area() {
    let mut region = area();
    let (center, radius) = radius_frame(&region).unwrap();
    resize(&mut region, center, 0.5);
    let (_, smaller) = radius_frame(&region).unwrap();
    assert!((smaller / radius - 0.5).abs() < 1e-8);
    region.rain = Some(Box::new(Rain {
        seed: 63,
        opacity: 2.,
        ..Default::default()
    }));
    let project = Project {
        layers: vec![Layer::Region(region)],
        ..Default::default()
    };
    let path = std::env::temp_dir().join(format!("omv-rain-test-{}.omv.json", std::process::id()));
    crate::project::save(&project, &path).unwrap();
    let opened = crate::project::load(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    let Layer::Region(r) = &opened.layers[0] else {
        panic!()
    };
    let settings = r.rain.as_ref().unwrap();
    assert_eq!(settings.seed, 63);
    assert_eq!(settings.opacity, 1.);
    let (_, saved) = radius_frame(r).unwrap();
    assert_eq!(saved, smaller);
    assert_eq!(extend_clock(Some([1., 5.]), [2., 4.], [2., 6.]), [1., 6.]);
    assert_eq!(extend_clock(None, [1., 5.], [2., 4.]), [1., 5.]);
}

#[test]
fn rain_streak_keeps_its_visible_tip_when_the_globe_hides_its_landing() {
    let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(800., 600.));
    let camera = crate::project::Camera {
        center: [0., 0.],
        zoom: 4.,
        bearing: 0.,
        pitch: 0.,
    };
    let view = View::new(&camera, rect.size().into(), true);
    let anchor = [75.2, 0.];
    assert!(view.project(crate::geo::to_world(anchor)).is_none());
    let mut field = Field::new(&area(), 23).unwrap();
    field.sites = vec![crate::weather::Site {
        anchor,
        edge_m: 500.,
        edge_ratio: 0.6,
        part: 0,
        phase: 0.99,
        depth: 1.,
    }];
    let rain = Rain {
        height: 100_000.,
        intensity: 1.,
        length: 0.6,
        depth: 0.,
        width: 1.,
        softness: 0.,
        slant: 0.,
        splashes: false,
        outline: false,
        ..Default::default()
    };
    let mesh = field.mesh(&rain, 0., 1., &view, rect, None);
    assert!(
        !mesh.indices.is_empty(),
        "the top of the streak is above the limb"
    );
    let (center, radius) = view.globe_disc().unwrap();
    let limb = center[0] + radius;
    let near = mesh
        .vertices
        .iter()
        .map(|v| v.pos.x)
        .fold(f32::INFINITY, f32::min);
    let far = mesh
        .vertices
        .iter()
        .map(|v| v.pos.x)
        .fold(f32::NEG_INFINITY, f32::max);
    assert!(
        (near - limb).abs() < 0.2 && far > limb + 1.,
        "limb {limb}, streak {near}..{far}"
    );
    let splash = Rain {
        splashes: true,
        ..rain
    };
    assert!(
        field
            .mesh(&splash, 0., 1., &view, rect, None)
            .indices
            .is_empty()
    );
}
