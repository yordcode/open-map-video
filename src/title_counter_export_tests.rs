#[test]
#[ignore = "requires GPU and FFmpeg"]
fn title_counter_matches_formatted_text_and_encoded_endpoint_after_split() {
    use crate::project::{Aspect, CountUp, Layer, TextAnim, TextCase};

    let mut title = Layer::new_title("Counter\nTrips in Myanmar".into(), [0.5, 0.5], 0.);
    let Layer::Title {
        count,
        anim,
        size,
        end,
        case,
        text_style,
        warp,
        rotation,
        ..
    } = &mut title
    else {
        unreachable!()
    };
    *count = Some(CountUp {
        from: 1200.,
        to: 2400.,
        dur: 1.25,
        decimals: 1,
        prefix: "$".into(),
        suffix: " total".into(),
        thousands: true,
    });
    *anim = TextAnim::None;
    *case = TextCase::Upper;
    text_style.underline = true;
    *warp = Some(crate::warp::Warp {
        corners: [[0.14, 0.03], [1.11, 0.14], [1.07, 0.94], [0.1, 1.]],
        ..Default::default()
    });
    *rotation = 10.;
    *size = 88.;
    *end = 2.;
    let mut project = Project {
        layers: vec![title],
        duration: 2.,
        auto_duration: false,
        globe: false,
        export: ExportSettings {
            aspect: Aspect::Square,
            format: Format::WebM,
            ..es_mp4(320, 20)
        },
        ..Default::default()
    };
    project.background.map = false;
    project.background.color = [14, 22, 30, 255];
    project.ensure_ids();
    let dir = tempfile::tempdir().unwrap();
    let tiles = TileCache::without_workers(dir.path().join("tiles"));
    let rs = test_rs();
    let cancel = AtomicBool::new(false);
    let mut gpu = Gpu::new(&rs, [320, 320], &project);
    let frame = |gpu: &mut Gpu, project: &Project, t| {
        render_frame(gpu, project, t, 20, 1, &tiles, &cancel)
            .unwrap()
            .0
    };
    let mut flat = project.clone();
    let mut references = vec![];
    for (index, expected) in [
        (0, "$1,200.0 total"),
        (10, "$1,507.2 total"),
        (28, "$2,400.0 total"),
    ] {
        let time = index as f32 / 20.;
        let Layer::Title {
            count, text, case, ..
        } = &mut flat.layers[0]
        else {
            unreachable!()
        };
        *count = None;
        *case = TextCase::AsTyped;
        *text = format!("{expected}\nTRIPS IN MYANMAR");
        let actual = frame(&mut gpu, &project, time);
        assert!(actual == frame(&mut gpu, &flat, time), "Counter at {time}");
        references.push((index, actual));
    }

    let mut plain = project.clone();
    let Layer::Title { text_style, .. } = &mut plain.layers[0] else {
        unreachable!()
    };
    text_style.underline = false;
    assert!(references[1].1 != frame(&mut gpu, &plain, 0.5));

    let mut flat_plane = project.clone();
    let Layer::Title { warp, .. } = &mut flat_plane.layers[0] else {
        unreachable!()
    };
    *warp = None;
    assert!(references[1].1 != frame(&mut gpu, &flat_plane, 0.5));

    assert!(crate::timeline::split_layer(&mut project, 0, 0.4));
    let output = dir.path().join("title-counter.webm");
    run(&project, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let pixels = decoded_rgba(&output);
    let stride = 320 * 320 * 4;
    assert_eq!(pixels.len(), 40 * stride);
    let bright = |pixels: &[u8]| {
        pixels
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|pixel| pixel[1] > 128)
            .count()
    };
    for (index, reference) in references {
        let decoded = &pixels[index * stride..(index + 1) * stride];
        assert!(bright(decoded).abs_diff(bright(&reference)) < 50);
    }
}
