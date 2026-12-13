use super::*;
#[test]
fn scheduled_strikes_seek_and_double_without_state() {
    let lightning = Lightning {
        interval: 1.5,
        seed: 317,
        ..Default::default()
    };
    let mut single = lightning.clone();
    single.double = false;
    for index in [0, 3, 90, 2, 0] {
        let onset = lightning.onset(index);
        let first = lightning.strike(onset + 0.025).unwrap();
        assert_eq!(first.index, index);
        assert!(first.power > 0.6);
        assert!(lightning.strike(onset - 0.03).is_none());
        assert!(lightning.strike(onset + 0.14).is_none());
        assert!(single.strike(onset + 0.20).is_none());
        let echo = lightning.strike(onset + 0.20).unwrap();
        assert_eq!(echo.index, index);
        assert!(echo.power > 0.1 && echo.power < first.power);
        assert!(lightning.strike(onset + 0.35).is_none());
    }
    assert_ne!(
        lightning.onset(4),
        Lightning {
            seed: 318,
            ..lightning.clone()
        }
        .onset(4)
    );
    let time = lightning.test_time(2., [3.5, 7.], 4.).unwrap();
    assert!((4.0..7.0).contains(&time));
    assert!(lightning.strike(time - 2.).unwrap().power > 0.5);
    assert_eq!(Some(time), lightning.test_time(2., [3.5, 7.], 4.));
    assert!(lightning.test_time(2., [0., 1.], 0.).is_none());
}

#[test]
fn trims_cue_partial_pulses_and_preserve_the_event_sequence() {
    use crate::project::{Layer, Project, Region};
    let l = Lightning {
        interval: 0.65,
        ..Default::default()
    };
    let mut r = Region::new(
        "Lightning".into(),
        vec![[179.9, 0.], [-179.9, 0.], [179.95, 0.1]],
    );
    assert!(
        !serde_json::to_value(&r)
            .unwrap()
            .as_object()
            .unwrap()
            .contains_key("lightning")
    );
    let origin = 1.25;
    r.start = origin;
    r.end = 4.;
    r.lightning = Some(Box::new(l.clone()));
    let mut project = Project {
        duration: 5.,
        layers: vec![Layer::Region(r)],
        ..Default::default()
    };
    let start = origin + l.onset(1);
    let cut = start + SECOND_AT + 0.04;
    let t = l.test_time(origin, [cut, cut + 0.025], 5.).unwrap();
    assert!((cut..cut + 0.025).contains(&t));
    assert_eq!(l.strike(t - origin).unwrap().index, 1);
    assert!(
        l.test_time(
            origin,
            [start + FIRST + 0.005, start + SECOND_AT - 0.01],
            start
        )
        .is_none()
    );
    assert!(crate::timeline::split_layer(&mut project, 0, cut));
    assert_eq!(project.meta(1).animation_span, Some([origin, 4.]));
    assert!(crate::timeline::trim_before(&mut project, cut));
    let [clock, _] = project.meta(0).animation_span.unwrap();
    assert_eq!(l.strike((t - cut) - clock).unwrap().index, 1);
    assert!(
        (l.strike((t - cut) - clock).unwrap().power - l.strike(t - origin).unwrap().power).abs()
            < 1e-5
    );
    let path = std::env::temp_dir().join(format!("omv-lightning-{}.omv.json", std::process::id()));
    crate::project::save(&project, &path).unwrap();
    let loaded = crate::project::load(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    let Layer::Region(loaded_r) = &loaded.layers[0] else {
        panic!()
    };
    assert_eq!(loaded_r.lightning.as_deref(), Some(&l));
    assert!(loaded_r.rain.is_none());
    let mut bad = Lightning {
        interval: 0.,
        height: f32::NAN,
        brightness: 9.,
        width: -4.,
        ..Default::default()
    };
    bad.normalize();
    assert_eq!(
        (bad.interval, bad.height, bad.brightness, bad.width),
        (0.65, Lightning::default().height, 2., 0.5)
    );
}

#[test]
fn branched_bolts_share_a_landing_and_clip_against_the_camera() {
    let seed = 310;
    let paths = bolt_paths(seed, 14, 304., 23.);
    let trunk = paths.last().unwrap();
    assert_eq!(trunk.points[0], DVec3::ZERO);
    assert_eq!(trunk.points.last().unwrap().y, 304.);
    assert!(trunk.points.windows(2).all(|p| p[1].y > p[0].y));
    for path in &paths[..paths.len() - 1] {
        assert!(trunk.points.contains(&path.points[0]));
        assert!(path.points.windows(2).all(|p| p[1].y < p[0].y));
    }
    for point in paths.iter().flat_map(|b| &b.points) {
        assert!(point.x.hypot(point.z) <= 23. + 1e-8 && point.y >= 0.);
    }
    assert_eq!(
        trunk.points,
        bolt_paths(seed, 14, 304., 23.).last().unwrap().points
    );
    assert_ne!(
        trunk.points,
        bolt_paths(seed, 15, 304., 23.).last().unwrap().points
    );
    let rect = Rect::from_min_size(egui::pos2(50., 100.), egui::vec2(400., 200.));
    let a = DVec4::new(-4., 0., 0.5, 1.);
    let b = DVec4::new(0., 0., 0.5, 1.);
    assert_eq!(
        projected(a, b, rect),
        Some([rect.left_center(), rect.center()])
    );
    assert!(projected(a, a - DVec4::X, rect).is_none());
    assert!(projected(b - DVec4::Z, b - DVec4::Z * 2., rect).is_none());
    assert_eq!(
        projected(b - DVec4::Z, b, rect),
        Some([rect.center(), rect.center()])
    );
}

#[test]
fn minimum_interval_never_loses_an_echo_at_the_slot_boundary() {
    let l = Lightning {
        interval: 0.65,
        ..Default::default()
    };
    for i in 0..256 {
        let t = l.onset(i);
        assert!(t + SECOND_AT + SECOND < (i + 1) as f32 * l.interval);
        for delta in [0.02, SECOND_AT + 0.02] {
            assert_eq!(l.strike(t + delta).unwrap().index, i);
        }
        let end = t + SECOND_AT + 0.025;
        let cue = l.test_time(0., [end - 0.003, end], 600.).unwrap();
        assert!(l.strike(cue).unwrap().power > 0.);
    }
}

#[test]
fn strike_landings_keep_holes_and_multipart_area_weights_at_the_dateline() {
    use crate::project::PolygonPart;
    let ring = |a, b, c, d| vec![[a, b], [c, b], [c, d], [a, d]];
    let mut r = Region::new("Lightning".into(), ring(179.6, -0.3, -179.6, 0.3));
    r.holes.push(ring(179.9, -0.1, -179.9, 0.1));
    r.parts.push(PolygonPart {
        points: ring(178., -0.2, 178.3, 0.2),
        holes: vec![],
    });
    let mut cache = Cache::default();
    let field = cache.field(&r, 72).unwrap();
    let mut islands = 0;
    for i in 0..1000 {
        let site = landing(field, 72, i);
        let [x, y] = site.anchor;
        if (178.0..=178.3).contains(&x) {
            islands += 1;
            assert!(y.abs() <= 0.2);
        } else {
            let dx = (x - 180. + 180.).rem_euclid(360.) - 180.;
            assert!(dx.abs() <= 0.4 && y.abs() <= 0.3 && (dx.abs() >= 0.1 || y.abs() >= 0.1));
        }
        let paths = bolt_paths(72, i, 1200., site.edge_m as f64);
        assert_eq!(paths.last().unwrap().points[0], DVec3::ZERO);
    }
    assert!(
        (130..320).contains(&islands),
        "out of 1000 strikes, {islands} hit the smaller island"
    );
}
