#[test]
#[ignore = "requires GPU and FFmpeg"]
fn marker_label_wrap_and_placement_match_preview_and_webm() {
    use crate::{
        marker_badge::{Label, LabelPosition},
        project::{Aspect, Layer},
    };
    let size = [720, 720];
    let mut project = Project {
        duration: 1.,
        export: ExportSettings {
            aspect: Aspect::Square,
            format: Format::WebM,
            ..es_mp4(size[0], 24)
        },
        ..Default::default()
    };
    project.background.map = false;
    project.background.color = [21, 25, 31, 255];
    let mut pin = Layer::new_marker(
        [98.99, 18.78],
        "Chiang Mai Central Market\nทางเข้า".into(),
        [220, 62, 40, 255],
        0.,
    );
    if let Layer::Marker {
        screen_anchor,
        size,
        label_size,
        label_style,
        badge,
        ..
    } = &mut pin
    {
        *screen_anchor = Some([0.50, 0.58]);
        *size = 110.;
        *label_size = 32.;
        label_style.font = "Noto Sans Thai".into();
        badge.label = Label::Nameplate;
        badge.label_fill = [10, 149, 114, 255];
        badge.label_position = LabelPosition::Above;
        badge.label_width = Some(2.2);
        badge.label_shadow = Some(true);
    }
    project.insert_layer(0, pin, Default::default());
    let dir = tempfile::tempdir().unwrap();
    let cache = TileCache::without_workers(dir.path().join("tiles"));
    let cancel = AtomicBool::new(false);
    let rs = test_rs();
    let mut gpu = Gpu::new(&rs, size, &project);
    let render = |gpu: &mut Gpu, project: &Project| {
        render_frame(gpu, project, 0.5, 24, 1, &cache, &cancel)
            .unwrap()
            .0
    };
    let colored_bounds = |pixels: &[u8]| {
        let mut bounds = Rect::NOTHING;
        for (index, pixel) in pixels.as_chunks::<4>().0.iter().enumerate() {
            if pixel[1] > 90 && pixel[1].saturating_sub(pixel[0]) > 55 && pixel[2] > 60 {
                bounds.extend_with(Pos2::new(
                    (index % size[0] as usize) as f32,
                    (index / size[0] as usize) as f32,
                ));
            }
        }
        assert!(bounds.is_positive(), "Expected the visible green nameplate");
        bounds
    };
    let expected = render(&mut gpu, &project);
    let above = colored_bounds(&expected);
    assert!((above.center().x - 360.).abs() <= 1.);
    assert!(above.bottom() < 0.58 * 720. - 20.);

    let mut old = project.clone();
    if let Layer::Marker { badge, .. } = &mut old.layers[0] {
        badge.label_position = LabelPosition::Right;
        badge.label_width = None;
    }
    let right = colored_bounds(&render(&mut gpu, &old));
    assert!(right.left() > 360.);
    assert!(right.width() > above.width() + 45.);
    assert!(right.height() + 8. < above.height());

    let path = dir.path().join("marker-label.omv.json");
    crate::project::save(&project, &path).unwrap();
    let project = crate::project::load(&path).unwrap();
    assert_eq!(render(&mut gpu, &project), expected);
    let output = dir.path().join("marker-label.webm");
    assert!(
        run(&project, &output, &rs, &cache, &AtomicU32::new(0), &cancel)
            .unwrap()
            .is_empty()
    );
    let decoded = decoded_rgba(&output);
    let stride = (size[0] * size[1] * 4) as usize;
    let frame = colored_bounds(&decoded[12 * stride..13 * stride]);
    assert!(frame.min.distance(above.min) <= 3. && frame.max.distance(above.max) <= 3.);
}
