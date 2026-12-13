#[test]
#[ignore = "requires GPU and FFmpeg"]
fn text_gradient_angles_follow_the_warp_and_survive_webm_encoding() {
    use crate::project::{Aspect, Layer, TEXT_FX, TextAnim, TextFxStyle};

    let gradient = |angle: f32| {
        serde_json::from_value(serde_json::json!({
            "start": [252, 36, 18, 255], "end": [14, 92, 251, 255], "angle": angle
        }))
        .unwrap()
    };
    let tint_positions = |pixels: &[u8]| {
        let mut warm = (0usize, 0usize);
        let mut cool = (0usize, 0usize);
        for (index, pixel) in pixels.as_chunks::<4>().0.iter().enumerate() {
            let tint = if pixel[0] > 105 && pixel[0].saturating_sub(pixel[2]) > 55 {
                &mut warm
            } else if pixel[2] > 105 && pixel[2].saturating_sub(pixel[0]) > 55 {
                &mut cool
            } else {
                continue;
            };
            tint.0 += index % 320;
            tint.1 += 1;
        }
        assert!(warm.1 > 30 && cool.1 > 30);
        (warm.0 as f32 / warm.1 as f32, cool.0 as f32 / cool.1 as f32)
    };
    let dir = tempfile::tempdir().unwrap();
    let tiles = TileCache::without_workers(dir.path().join("tiles"));
    let rs = test_rs();
    let cancel = AtomicBool::new(false);
    for fx in [false, true] {
        let mut layer = if fx {
            let preset = TEXT_FX
                .iter()
                .find(|preset| preset.style == TextFxStyle::Headline)
                .unwrap();
            Layer::new_text_fx(preset, [0.46, 0.48])
        } else {
            Layer::new_title("Mandalay".into(), [0.46, 0.48], 0.)
        };
        if let Layer::Title { anim, .. } = &mut layer {
            *anim = TextAnim::None;
        }
        let (Layer::Title {
            text,
            size,
            end,
            rotation,
            warp,
            gradient: fill,
            ..
        }
        | Layer::TextFx {
            text,
            size,
            end,
            rotation,
            warp,
            gradient: fill,
            ..
        }) = &mut layer
        else {
            unreachable!()
        };
        *text = "Mandalay".into();
        *size = 122.;
        *rotation = 12.;
        *end = 1.2;
        *warp = Some(crate::warp::Warp {
            corners: [[0.02, 0.02], [1.09, 0.14], [1.02, 1.], [0.09, 0.96]],
            ..Default::default()
        });
        *fill = Some(gradient(0.));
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
        let (warm, cool) = tint_positions(&frame(&project));
        assert!(warm + 25. < cool);
        let (Layer::Title { gradient: fill, .. } | Layer::TextFx { gradient: fill, .. }) =
            &mut project.layers[0]
        else {
            unreachable!()
        };
        *fill = Some(gradient(180.));
        let (warm, cool) = tint_positions(&frame(&project));
        assert!(cool + 25. < warm);

        assert!(crate::timeline::split_layer(&mut project, 0, 0.45));
        let output = dir.path().join(format!("gradient-{fx}.webm"));
        run(&project, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
        let pixels = decoded_rgba(&output);
        let stride = 320 * 320 * 4;
        assert_eq!(pixels.len(), 24 * stride);
        let (encoded_warm, encoded_cool) = tint_positions(&pixels[14 * stride..15 * stride]);
        assert!(encoded_cool + 25. < encoded_warm);
        assert!((encoded_warm - warm).abs() < 7. && (encoded_cool - cool).abs() < 7.);
    }
}
