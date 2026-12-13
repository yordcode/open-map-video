use super::*;
#[test]
fn bundled_inland_channels_use_width_and_keep_their_source() {
    use std::sync::atomic::AtomicBool;
    for (name, [lon, lat]) in [
        ("Mandalay reach", [96.03417, 22.025555]),
        ("Chiang Rai reach", [100.174124, 20.272768]),
    ] {
        let r = crate::project::Region::new(
            name.into(),
            vec![
                [lon - 0.015, lat - 0.015],
                [lon + 0.015, lat - 0.015],
                [lon + 0.015, lat + 0.015],
                [lon - 0.015, lat + 0.015],
            ],
        );
        let grid = Grid::for_region(&r).unwrap();
        let cancel = AtomicBool::new(false);
        let coastline = crate::regional_atlas::water_mask(grid, None, &cancel).unwrap();
        let narrow = crate::regional_atlas::water_mask(grid, Some(120.), &cancel).unwrap();
        let wide = crate::regional_atlas::water_mask(grid, Some(300.), &cancel).unwrap();
        let point = crate::geo::to_world([lon, lat]);
        assert_eq!(
            coastline.sampler().unwrap().sample(point),
            Some(false),
            "{name}"
        );
        assert_eq!(
            narrow.sampler().unwrap().sample(point),
            Some(true),
            "{name}"
        );
        let wet = |mask: &Mask| {
            mask.sampler()
                .unwrap()
                .bytes
                .iter()
                .map(|byte| byte.count_ones())
                .sum::<u32>()
        };
        assert!(wet(&wide) > wet(&narrow));
        let reopened: Mask = serde_json::from_slice(&serde_json::to_vec(&wide).unwrap()).unwrap();
        assert_eq!(reopened, wide);
        assert_eq!(reopened.source, BUNDLED_RIVER_SOURCE);
        assert_eq!(reopened.credit(), BUNDLED_CREDIT);
    }
}

#[test]
fn mask_preserves_islands_dateline_wrap_and_tile_ownership() {
    let grid = Grid {
        min: [0.99, 0.49],
        span: [0.02, 0.02],
        size: [64, 64],
    };
    let mut wet = vec![false; 4096];
    let outer = vec![[0.98, 0.48], [1.02, 0.48], [1.02, 0.52], [0.98, 0.52]];
    let island = vec![
        [0.995, 0.496],
        [1.005, 0.496],
        [1.005, 0.504],
        [0.995, 0.504],
    ];
    grid.fill(&[outer, island], [0, 0, 32, 64], &mut wet)
        .unwrap();
    let mask = Mask::encode(grid, &wet, 8, "fixture".into()).unwrap();
    let sample = mask.sampler().unwrap();
    assert_eq!(sample.sample([0.991, 0.491]), Some(true));
    assert_eq!(sample.sample([0.999, 0.5]), Some(false));
    assert_eq!(sample.sample([0.001, 0.493]), Some(false));
    assert_eq!(sample.sample([0.98, 0.48]), None);
    let copy: Mask = serde_json::from_str(&serde_json::to_string(&mask).unwrap()).unwrap();
    assert_eq!(mask, copy);
}
#[test]
fn scan_grid_crosses_dateline_in_a_bounded_number_of_tiles() {
    let r = crate::project::Region::new(
        "Coast".into(),
        vec![[179.9, -1.], [-179.9, -1.], [-179.9, 1.], [179.9, 1.]],
    );
    let grid = Grid::for_region(&r).unwrap();
    assert!(grid.span[0] < 0.001);
    let tiles = grid.tiles(14);
    assert!(tiles.len() <= 16);
    assert!(tiles.iter().any(|t| t.wrapped_x() == 0));
}

#[test]
#[ignore = "requires live OpenFreeMap water tiles"]
fn mapped_water_separates_the_yangon_ferry_crossing_from_downtown() {
    let r = crate::project::Region::new(
        "Yangon River".into(),
        vec![
            [96.150, 16.759],
            [96.169, 16.759],
            [96.169, 16.777],
            [96.150, 16.777],
        ],
    );
    let grid = Grid::for_region(&r).unwrap();
    let mask = scan::fetch(grid, &std::sync::atomic::AtomicBool::new(false)).unwrap();
    let sampler = mask.sampler().unwrap();
    assert_eq!(
        sampler.sample(crate::geo::to_world([96.1585, 16.7658])),
        Some(true)
    );
    assert_eq!(
        sampler.sample(crate::geo::to_world([96.1590, 16.7740])),
        Some(false)
    );
    println!(
        "Yangon River scan {} × {}, z{}, {}",
        grid.size[0], grid.size[1], mask.zoom, mask.source
    );
}

#[test]
fn river_flow_follows_a_u_bend_without_crossing_the_dry_strip() {
    use super::flow::Flow;
    let size = [64, 64];
    let physical = [640., 640.];
    let wet = (0..4096)
        .map(|i| {
            let x = i % 64;
            let y = i / 64;
            ((6..=54).contains(&y) && ((9..=16).contains(&x) || (46..=53).contains(&x)))
                || ((9..=53).contains(&x) && (47..=54).contains(&y))
        })
        .collect::<Vec<_>>();
    let flow = Flow::estimate(size, physical, &wet, None);
    let at = |x, y| flow.coordinates(x, y);
    let left = at(13, 12);
    let bottom = at(31, 50);
    let right = at(50, 12);
    assert!(
        left[0] + 300. < bottom[0] && bottom[0] + 300. < right[0],
        "{left:?} {bottom:?} {right:?}"
    );
    assert!((at(13, 20)[0] - left[0]) > 30.);
    assert!((at(50, 20)[0] - right[0]) < -30.);
    assert!(at(11, 32)[1] * at(15, 32)[1] <= 0.);
}

#[test]
fn connected_river_flow_moves_both_tributaries_toward_the_selected_outlet() {
    use super::flow::Flow;
    let size = [64, 64];
    let wet = (0..4096)
        .map(|i| {
            let (x, y) = (i % 64, i / 64);
            ((5..=58).contains(&x) && (28..=34).contains(&y))
                || ((28..=34).contains(&x) && (29..=58).contains(&y))
        })
        .collect::<Vec<_>>();
    let phase = |flow: &Flow, x, y| flow.coordinates(x, y)[0];
    let south = Flow::estimate(size, [640., 640.], &wet, Some(180.));
    let junction = phase(&south, 31, 31);
    assert!(phase(&south, 8, 31) + 150. < junction);
    assert!(phase(&south, 55, 31) + 150. < junction);
    assert!(junction + 150. < phase(&south, 31, 56));

    let east = Flow::estimate(size, [640., 640.], &wet, Some(90.));
    assert!(phase(&east, 31, 56) + 150. < phase(&east, 31, 31));
    assert!(phase(&east, 31, 31) + 150. < phase(&east, 55, 31));
}

#[test]
fn shore_distance_matches_independent_geographic_distances() {
    let size = [23, 13];
    let land = [(5, 1), (16, 10), (0, 12)];
    let distances = ocean::distance_field(
        size,
        [7., 12.],
        (0..299).map(|i| land.contains(&(i % 23, i / 23))),
    );
    for (i, d) in distances.iter().enumerate() {
        let min = land
            .iter()
            .map(|(x, y)| {
                ((i % 23) as f32 * 7. - *x as f32 * 7.)
                    .hypot((i / 23) as f32 * 12. - *y as f32 * 12.)
            })
            .fold(f32::INFINITY, f32::min);
        assert!((d - min).abs() < 0.0001);
    }
}

#[test]
fn water_scan_rejects_invalid_or_cancelled_grids_before_loading_data() {
    use std::sync::atomic::AtomicBool;
    let grid = Grid {
        min: [0.5, 0.5],
        span: [0.02, 0.02],
        size: [32, 32],
    };
    for fetch in [
        (|grid, cancel| crate::regional_atlas::water_mask(grid, None, cancel))
            as fn(Grid, &AtomicBool) -> anyhow::Result<Mask>,
        scan::fetch,
    ] {
        let oversized = Grid {
            size: [usize::MAX, 32],
            ..grid
        };
        assert_eq!(
            fetch(oversized, &AtomicBool::new(false))
                .unwrap_err()
                .to_string(),
            "Invalid water grid"
        );
        assert_eq!(
            fetch(grid, &AtomicBool::new(true)).unwrap_err().to_string(),
            "Water scan cancelled"
        );
    }
}
