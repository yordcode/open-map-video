#[test]
#[ignore = "requires GPU and FFmpeg"]
fn newspaper_background_is_static_across_aspect_ratios_and_webm() {
    use crate::background::{Background, Pattern};
    use crate::project::Aspect;

    let dir = tempfile::tempdir().unwrap();
    let rs = test_rs();
    let tiles = TileCache::without_workers(dir.path().join("tiles"));
    let cancel = AtomicBool::new(false);
    let mut project = Project {
        duration: 1.,
        auto_duration: false,
        background: Background {
            map: false,
            pattern: Pattern::Newspaper,
            color: [228, 216, 187, 255],
            accent: [69, 54, 44, 166],
            ..Default::default()
        },
        export: ExportSettings {
            format: Format::WebM,
            ..es_mp4(320, 24)
        },
        ..Default::default()
    };
    for aspect in [Aspect::Landscape, Aspect::Square, Aspect::Portrait] {
        project.export.aspect = aspect;
        let mut gpu = Gpu::new(&rs, project.export.size(), &project);
        let render = |gpu: &mut Gpu, project: &Project, t| {
            render_frame(gpu, project, t, 24, 1, &tiles, &cancel)
                .unwrap()
                .0
        };
        let newspaper = render(&mut gpu, &project, 0.25);
        assert!(newspaper == render(&mut gpu, &project, 0.));
        let ink = newspaper
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|[r, g, b, _]| *r < 197 && *r > *g && *g > *b)
            .count();
        assert!(
            ink > newspaper.len() / 4 / 30,
            "{aspect:?} has little visible ink"
        );
        let mut alternate = project.clone();
        alternate.background.seed += 1;
        assert!(newspaper != render(&mut gpu, &alternate, 0.25));
    }

    let path = dir.path().join("newspaper.omv");
    crate::project::save(&project, &path).unwrap();
    let project = crate::project::load(&path).unwrap();
    let output = dir.path().join("newspaper.webm");
    run(&project, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    assert_eq!(count_frames(&output), 24);
    let size = project.export.size();
    let mut gpu = Gpu::new(&rs, size, &project);
    let expected = render_frame(&mut gpu, &project, 0.25, 24, 1, &tiles, &cancel)
        .unwrap()
        .0;
    let decoded = crate::video::decode_frame(&output, 0.25, size[0].max(size[1]), &cancel).unwrap();
    assert_eq!([decoded.width(), decoded.height()], size);
    let mean = expected
        .iter()
        .zip(decoded.as_raw())
        .map(|(a, b)| f64::from(a.abs_diff(*b)))
        .sum::<f64>()
        / expected.len() as f64;
    assert!(mean < 2.5, "mean channel error {mean}");
}
