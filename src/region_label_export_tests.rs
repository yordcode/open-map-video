#[test]
#[ignore = "requires GPU and FFmpeg"]
fn styled_region_label_moves_and_survives_aura_cut_and_export() {
    use crate::project::{Aspect, ExitFx, Layer, Region, RegionFx};
    use crate::region_label::{Position, Style};

    let mut region = Region::new(
        "Yangon".into(),
        vec![[0.28, 0.35], [0.72, 0.35], [0.72, 0.65], [0.28, 0.65]],
    );
    region.footage = Some(crate::footage_region::Space::Screen);
    region.effect = RegionFx::Aura;
    region.controls.aura = Some(Default::default());
    region.end = 2.;
    region.exit = ExitFx::None;
    region.text = "Yangon".into();
    region.text_size = 112.;
    region.label_style = Style {
        position: Position::Above,
        gap: 40.,
        color: [15, 240, 75, 255],
        outline: [255, 20, 130, 255],
        outline_width: 7.,
    };
    let mut project = Project {
        layers: vec![Layer::Region(region)],
        duration: 2.,
        auto_duration: false,
        export: ExportSettings {
            aspect: Aspect::Square,
            format: Format::WebM,
            ..es_mp4(320, 24)
        },
        ..Default::default()
    };
    project.background.map = false;
    project.background.color = [14, 18, 22, 255];
    let dir = tempfile::tempdir().unwrap();
    let rs = test_rs();
    let size = project.export.size();
    let tiles = TileCache::without_workers(dir.path().join("tiles"));
    let cancel = AtomicBool::new(false);
    let mut gpu = Gpu::new(&rs, size, &project);
    let render = |gpu: &mut Gpu, content: &Project| {
        render_frame(gpu, content, 1.25, 24, 1, &tiles, &cancel)
            .unwrap()
            .0
    };
    let sample = |pixels: &[u8], outline: bool| {
        let mut bounds = Rect::NOTHING;
        for (index, [r, g, b, _]) in pixels.as_chunks::<4>().0.iter().copied().enumerate() {
            let matched = if outline {
                r > 185 && g < 90 && b > 85
            } else {
                g > 165 && r < 85 && b < 130
            };
            if matched {
                bounds.extend_with(Pos2::new(
                    (index % size[0] as usize) as f32,
                    (index / size[0] as usize) as f32,
                ));
            }
        }
        bounds
    };
    let above = render(&mut gpu, &project);
    let glyphs = sample(&above, false);
    assert!(glyphs.is_positive() && glyphs.bottom() < size[1] as f32 * 0.35);
    assert!(sample(&above, true).intersects(glyphs));
    let mut centered = project.clone();
    let Layer::Region(region) = &mut centered.layers[0] else {
        panic!()
    };
    region.label_style.position = Position::Center;
    let centered = sample(&render(&mut gpu, &centered), false);
    assert!(centered.is_positive());
    assert!((centered.center().y - size[1] as f32 / 2.).abs() < 5.);

    assert!(crate::timeline::split_layer(&mut project, 0, 0.7));
    let path = dir.path().join("region-label.omv");
    crate::project::save(&project, &path).unwrap();
    let project = crate::project::load(&path).unwrap();
    assert_eq!(sample(&render(&mut gpu, &project), false), glyphs);
    let output = dir.path().join("region-label.webm");
    run(&project, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let decoded = crate::video::decode_frame(&output, 1.25, size[0], &cancel).unwrap();
    let exported = sample(decoded.as_raw(), false);
    assert!(exported.is_positive() && exported.center().distance(glyphs.center()) < 2.);
}
