#[test]
#[ignore = "requires GPU and FFmpeg"]
fn text_depth_glow_and_shadow_survive_warping_and_webm() {
    use crate::project::{Aspect, Layer, TEXT_FX, TextAnim};
    let count = |pixels: &[u8]| {
        let mut colors = [0usize; 3];
        for pixel in pixels.as_chunks::<4>().0 {
            let [r, g, b, _] = *pixel;
            let red = r > 100 && r.saturating_sub(g.max(b)) > 55;
            let green = g > 90 && g.saturating_sub(r.max(b)) > 55;
            let blue = b > 45 && b.saturating_sub(r.max(g)) > 24;
            colors[0] += usize::from(red);
            colors[1] += usize::from(green);
            colors[2] += usize::from(blue);
        }
        colors
    };
    let settings = serde_json::json!({
        "depth": 44., "direction": 0., "side": [244, 63, 28, 255],
        "shadow": { "offset": [-9., 43.], "radius": 2., "colour": [30, 244, 76, 255] },
        "glow": { "radius": 26., "colour": [34, 58, 255, 255] }
    });
    let dir = tempfile::tempdir().unwrap();
    let tiles = TileCache::without_workers(dir.path().join("tiles"));
    let rs = test_rs();
    let cancel = AtomicBool::new(false);
    for fx in [false, true] {
        let mut layer = if fx {
            Layer::new_text_fx(&TEXT_FX[0], [0.48, 0.43])
        } else {
            Layer::new_title("Bangkok".into(), [0.48, 0.43], 0.)
        };
        match &mut layer {
            Layer::Title { anim, .. } => *anim = TextAnim::None,
            Layer::TextFx { accent, .. } => *accent = [160, 160, 160, 255],
            _ => unreachable!(),
        }
        let (Layer::Title {
            text,
            size,
            end,
            rotation,
            warp,
            lighting,
            ..
        }
        | Layer::TextFx {
            text,
            size,
            end,
            rotation,
            warp,
            lighting,
            ..
        }) = &mut layer
        else {
            unreachable!()
        };
        *text = "Bangkok".into();
        *size = 140.;
        *end = 1.2;
        *rotation = 8.;
        *warp = Some(crate::warp::Warp {
            corners: [[0.02, 0.03], [1.04, 0.05], [1., 0.99], [0.03, 0.97]],
            ..Default::default()
        });
        *lighting = Some(serde_json::from_value(settings.clone()).unwrap());
        let mut project = Project {
            layers: vec![layer],
            duration: 1.2,
            globe: false,
            auto_duration: false,
            export: ExportSettings {
                aspect: Aspect::Square,
                format: Format::WebM,
                ..es_mp4(320, 20)
            },
            ..Default::default()
        };
        project.background.map = false;
        project.background.color = [16, 18, 22, 255];
        project.ensure_ids();
        let mut gpu = Gpu::new(&rs, [320; 2], &project);
        let mut frame = |project: &Project| {
            render_frame(&mut gpu, project, 0.7, 20, 1, &tiles, &cancel)
                .unwrap()
                .0
        };
        let rendered = count(&frame(&project));
        assert!(
            rendered.into_iter().all(|pixels| pixels > 40),
            "TextFX={fx}: {rendered:?}"
        );
        assert!(crate::timeline::split_layer(&mut project, 0, 0.45));
        assert_eq!(rendered, count(&frame(&project)));

        let output = dir.path().join(format!("text-lighting-{fx}.webm"));
        run(&project, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
        let pixels = decoded_rgba(&output);
        let stride = 320 * 320 * 4;
        assert_eq!(pixels.len(), 24 * stride);
        let decoded = count(&pixels[14 * stride..15 * stride]);
        assert!(
            decoded
                .into_iter()
                .zip(rendered)
                .all(|(actual, preview)| actual > preview / 3)
        );
    }
}
