#[test]
#[ignore = "requires GPU and FFmpeg"]
fn chart_diagrams_keep_dated_marks_and_hierarchy_across_cuts_and_webm() {
    use crate::project::{Aspect, ChartKind, Layer};
    use serde_json::json;
    let chart = |kind, data, pos, title: &str| {
        let mut chart = Layer::new_chart(pos, [0.43, 0.55]);
        if let Layer::Chart {
            chart_type,
            diagram,
            series,
            start,
            end,
            title: header,
            ..
        } = &mut chart
        {
            *chart_type = kind;
            *diagram = Some(serde_json::from_value(data).unwrap());
            *header = title.into();
            series.clear();
            (*start, *end) = (0., 4.);
        }
        chart
    };
    let mut project = Project {
        duration: 4.,
        globe: false,
        layers: vec![
            chart(
                ChartKind::Organization,
                json!({"organization":{"boxes":[
                    {"text":"Production","depth":0},{"text":"Camera","depth":1},{"text":"Long unbroken label that must fit inside its card","depth":2},
                    {"text":"Editing","depth":1},{"text":"","depth":2}
                ]}}),
                [0.25, 0.5],
                "Team",
            ),
            chart(
                ChartKind::Calendar,
                json!({"calendar":{
                    "year":2024,"month":2,"weekdays":true,"marks":[
                        {"year":2024,"month":2,"day":1,"colour":1},{"year":2024,"month":2,"day":29,"colour":3}
                    ]
                }}),
                [0.75, 0.5],
                "",
            ),
        ],
        export: ExportSettings {
            aspect: Aspect::Square,
            format: Format::WebM,
            ..es_mp4(720, 24)
        },
        ..Default::default()
    };
    project.background.map = false;
    project.background.color = [20, 31, 45, 255];
    project.ensure_ids();
    let tracks = &mut project.meta_mut(0).transform;
    for (track, from, to) in [
        (&mut tracks.opacity, 1., 0.),
        (&mut tracks.x, 0.25, 0.4),
        (&mut tracks.y, 0.5, 0.65),
        (&mut tracks.size, 1., 0.75),
        (&mut tracks.rotation, 0., 40.),
    ] {
        for (time, value) in [(3.25, from), (3.75, to)] {
            track.insert(crate::keyframes::Keyframe {
                time,
                value,
                ease: crate::project::Ease::Linear,
            });
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("diagrams.omv.json");
    crate::project::save(&project, &file).unwrap();
    let reopened = crate::project::load(&file).unwrap();
    let rs = test_rs();
    let tiles = TileCache::without_workers(dir.path().join("tiles"));
    let cancel = AtomicBool::new(false);
    let mut gpu = Gpu::new(&rs, [720, 720], &project);
    let render =
        |gpu: &mut Gpu, p: &Project, t| render_frame(gpu, p, t, 24, 1, &tiles, &cancel).unwrap().0;
    let early = render(&mut gpu, &project, 0.5);
    let late = render(&mut gpu, &project, 3.25);
    let moving = render(&mut gpu, &project, 3.5);
    let faded = render(&mut gpu, &project, 3.75);
    let mut hidden = project.clone();
    hidden.meta_mut(0).hidden = true;
    assert_eq!(faded, render(&mut gpu, &hidden, 3.75));
    assert_ne!(faded, late);
    if let Some(path) = std::env::var_os("OMV_CHART_DIAGRAM_FIXTURE") {
        image::save_buffer(path, &late, 720, 720, image::ColorType::Rgba8).unwrap();
    }
    let at = |pixels: &[u8], x: usize, y: usize| {
        let i = (y * 720 + x) * 4;
        [pixels[i], pixels[i + 1], pixels[i + 2]]
    };
    let pink = |[r, g, b]: [u8; 3]| r > 170 && (70..145).contains(&g) && (125..200).contains(&b);
    let green = |[r, g, b]: [u8; 3]| r < 135 && g > 175 && b > 125;
    let orange = |[r, g, b]: [u8; 3]| r > 210 && (105..180).contains(&g) && b < 140;
    assert!(
        pink(at(&late, 590, 287)),
        "February 1 should be on Thursday"
    );
    assert!(
        green(at(&late, 590, 519)),
        "February 29 should be on Thursday"
    );
    assert!(
        !green(at(&early, 590, 519)),
        "February 29 appeared before the reveal"
    );
    assert!(
        orange(at(&late, 157, 245)),
        "organization tree root should be above its branches"
    );
    assert!(
        green(at(&late, 111, 466)),
        "organization tree should show descendants"
    );
    let mut sequential = project.clone();
    let mut calendar = serde_json::to_value(&sequential.layers[1]).unwrap();
    calendar["diagram"]["calendar"]["weekdays"] = json!(false);
    sequential.layers[1] = serde_json::from_value(calendar).unwrap();
    let sequential = render(&mut gpu, &sequential, 3.25);
    assert!(
        pink(at(&sequential, 427, 258)),
        "day 1 should start in the first sequential cell"
    );
    assert!(
        !pink(at(&sequential, 590, 287)),
        "weekday positioning should be disabled"
    );

    let mut cut = reopened;
    assert!(crate::timeline::split_layer(&mut cut, 1, 1.));
    assert!(crate::timeline::split_layer(&mut cut, 0, 1.));
    for time in [1., 1.5, 3.25, 3.5, 3.75] {
        assert_eq!(
            render(&mut gpu, &project, time),
            render(&mut gpu, &cut, time),
            "split at {time}"
        );
    }
    assert_eq!(early, render(&mut gpu, &cut, 0.5));
    let encoded = dir.path().join("diagrams.webm");
    run(&cut, &encoded, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let decoded = decoded_rgba(&encoded);
    let stride = 720 * 720 * 4;
    assert_eq!(decoded.len(), 96 * stride);
    for (frame, expected) in [(12, early), (78, late), (84, moving), (90, faded)] {
        let error = decoded[frame * stride..(frame + 1) * stride]
            .iter()
            .zip(expected)
            .map(|(a, b)| u64::from(a.abs_diff(b)))
            .sum::<u64>();
        assert!(
            error < (3 * stride) as u64,
            "encoded appearance at frame {frame}"
        );
    }
}
