#[test]
#[ignore = "requires GPU and FFmpeg"]
fn tracked_region_dispersal_keeps_its_geometry_in_export() {
    use crate::project::{Aspect, ExitFx, Layer, LayerMeta, Region, RegionFx};
    use crate::tracking::{Binding, Sample};
    use crate::tracking_plane::Plane;

    let (mut project, dir) = crate::motion_analysis::tests::footage_fixture();
    project.export = ExportSettings {
        aspect: Aspect::Square,
        format: Format::WebM,
        ..es_mp4(720, 24)
    };
    project.background.map = false;
    project.background.color = [10, 15, 22, 255];
    if let Layer::Overlay { media, opacity, .. } = &mut project.layers[0] {
        media.screen = true;
        media.width = 1.0;
        media.height = 1.0;
        media.fit = crate::media::Fit::Stretch;
        *opacity = 0.0;
    }
    let track = &mut project.tracking.tracks[0];
    track.corrections = vec![
        Sample::default(),
        Sample {
            time: 1.0,
            plane: Some(
                Plane::from_matrix(glam::DMat3::from_translation(glam::DVec2::new(
                    0.025, 0.025,
                )))
                .unwrap(),
            ),
            ..Default::default()
        },
    ];
    track.intervals = vec![[0.0, 1.0]];
    let binding = Binding {
        owner: project.meta(0).id,
        track: project.tracking.tracks[0].id.clone(),
        ..Default::default()
    };
    for (exit, left, colour) in [
        (ExitFx::BreakApart, 0.18, [245, 100, 48, 255]),
        (ExitFx::ParticleScatter, 0.62, [48, 143, 245, 255]),
    ] {
        let right = left + 0.21;
        let mut region = Region::new(
            format!("{exit:?}"),
            vec![[left, 0.4], [right, 0.4], [right, 0.63], [left, 0.63]],
        );
        region.footage = Some(crate::footage_region::Space::Track);
        region.holes = vec![vec![
            [left + 0.08, 0.49],
            [left + 0.13, 0.49],
            [left + 0.13, 0.54],
            [left + 0.08, 0.54],
        ]];
        region.effect = RegionFx::FadeIn;
        region.effect_dur = 0.05;
        region.fill = [25, 205, 53, 255];
        region.border_width = 13.0;
        region.border = colour;
        region.exit = exit;
        region.exit_dur = 0.5;
        region.end = 1.0;
        project.insert_layer(
            project.layers.len(),
            Layer::Region(region),
            LayerMeta {
                attachment: Some(binding.clone()),
                ..Default::default()
            },
        );
    }

    let rs = test_rs();
    let tiles = TileCache::without_workers(dir.join("tiles"));
    let cancel = AtomicBool::new(false);
    let size = project.export.size();
    let mut gpu = Gpu::new(&rs, size, &project);
    let render = |gpu: &mut Gpu, project: &Project, time| {
        render_frame(gpu, project, time, 24, 1, &tiles, &cancel)
            .unwrap()
            .0
    };
    let changed = |pixels: &[u8]| {
        let mut counts = [0; 3];
        for (i, p) in pixels.as_chunks::<4>().0.iter().enumerate() {
            let (x, y) = (i % 720, i / 720);
            if p[1] > 130 && p[0] < 65 && p[2] < 85 {
                counts[0] += 1;
            }
            // Sample only above or below either tracked outline.
            if !(285..475).contains(&y) {
                if x < 375 && p[0] > 50 && p[0] > p[2].saturating_add(15) {
                    counts[1] += 1;
                }
                if x > 410 && p[2] > 50 && p[2] > p[0].saturating_add(15) {
                    counts[2] += 1;
                }
            }
        }
        counts
    };
    let before = changed(&render(&mut gpu, &project, 0.375));
    assert!(before[0] > 30_000 && before[1..] == [0, 0], "{before:?}");
    let time = 20.0 / 24.0;
    let exiting = render(&mut gpu, &project, time);
    let counts = changed(&exiting);
    assert!(
        counts[0] == 0 && counts[1] > 70 && counts[2] > 70,
        "{counts:?}"
    );
    assert_eq!(exiting, render(&mut gpu, &project, time));
    assert_eq!(changed(&render(&mut gpu, &project, 1.0)), [0; 3]);

    assert!(crate::timeline::split_layer(&mut project, 2, 0.4));
    assert!(crate::timeline::split_layer(&mut project, 1, 0.4));
    let saved = dir.join("tracked-exits.omv");
    crate::project::save(&project, &saved).unwrap();
    let reopened = crate::project::load(&saved).unwrap();
    assert_eq!(exiting, render(&mut gpu, &reopened, time));
    let path = dir.join("tracked-exits.webm");
    run(&reopened, &path, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let decoded = decoded_rgba(&path);
    let stride = 720 * 720 * 4;
    let encoded = changed(&decoded[stride * 20..stride * 21]);
    assert!(
        encoded[0] == 0 && encoded[1] > 40 && encoded[2] > 40,
        "{encoded:?}"
    );
    std::fs::remove_dir_all(dir).unwrap();
}
