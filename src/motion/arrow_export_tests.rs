#[test]
#[ignore = "requires GPU and FFmpeg"]
fn arrow_motion_keeps_geo_endpoints_clip_clock_and_encoded_audio() {
    use crate::motion::{
        Cue, Curve, Effect,
        sound::{Schedule, Sound},
    };
    use crate::project::{ArrowFx, ArrowStyle, Aspect, Camera, CameraStop, Ease, Layer};
    let dir = tempfile::tempdir().unwrap();
    let mut project = Project {
        duration: 2.,
        export: ExportSettings {
            format: Format::WebM,
            aspect: Aspect::Square,
            ..es_mp4(320, 16)
        },
        ..Default::default()
    };
    project.background.map = false;
    project.background.color = [18, 27, 42, 255];
    project.stops = vec![CameraStop {
        t: 0.,
        hold: 0.,
        ease: Ease::InOut,
        cam: Camera {
            center: [0., 0.],
            zoom: 8.,
            bearing: 0.,
            pitch: 0.,
        },
        style: None,
        labels: None,
        dim: 0.,
        transition: Default::default(),
        zoom_delay: 0.,
        zoom_dur: None, camera_phase: None,
    }];
    let mut arrow = Layer::new_arrow([-0.32, 0.26], [0.32, 0.26]);
    if let Layer::Arrow {
        end,
        width,
        effect,
        effect_dur,
        style,
        float,
        color,
        ..
    } = &mut arrow
    {
        *end = 2.;
        *width = 26.;
        *effect = ArrowFx::Flow;
        *effect_dur = 1.1;
        *style = ArrowStyle::Swoosh;
        *float = false;
        *color = [244, 200, 54, 255];
    }
    project.insert_layer(0, arrow, Default::default());
    project.meta_mut(0).motion.entrance = Some(Cue {
        effect: Effect::Rise,
        duration: 1.,
        offset: Some(0.125),
        curve: Curve::Linear,
        sound: Some(Sound::Tap),
        ..Default::default()
    });
    project.meta_mut(0).motion.exit = Some(Cue {
        effect: Effect::Wipe,
        duration: 0.625,
        curve: Curve::Linear,
        ..Default::default()
    });
    let mut cut = project.clone();
    assert!(crate::timeline::split_layer(&mut cut, 0, 0.5));
    let cut: Project = serde_json::from_slice(&serde_json::to_vec(&cut).unwrap()).unwrap();
    for at in [0.125, 0.5, 1.25, 1.375] {
        let samples = |p| {
            Schedule::from_project(p)
                .stream(at)
                .take(2048)
                .collect::<Vec<_>>()
        };
        assert_eq!(samples(&cut), samples(&project));
    }
    let rs = test_rs();
    let tiles = TileCache::without_workers(dir.path().join("tiles"));
    let cancel = AtomicBool::new(false);
    let mut gpu = Gpu::new(&rs, [320, 320], &project);
    let mut render = |p: &Project, time| {
        render_frame(&mut gpu, p, time, 16, 1, &tiles, &cancel)
            .unwrap()
            .0
    };
    let frames = [11, 25].map(|tick| {
        let time = tick as f32 / 16.;
        let active = render(&project, time);
        assert!(
            active == render(&cut, time),
            "split changed arrow at {time}"
        );
        let mut base = project.clone();
        base.meta_mut(0).motion = Default::default();
        let original = render(&base, time);
        assert!(active != original);
        let color_centroid = |f: &[u8]| {
            let mut sum = [0.; 2];
            let mut count = 0.;
            let mut right = 0;
            for (i, p) in f.as_chunks::<4>().0.iter().enumerate() {
                if p[0] > 110 && p[2] < 115 && p[1] > 90 {
                    sum[0] += (i % 320) as f32;
                    sum[1] += (i / 320) as f32;
                    count += 1.;
                    right = right.max(i % 320);
                }
            }
            assert!(count > 10., "arrow art missing at {time}");
            (sum.map(|v| v / count), right)
        };
        let (a, active_right) = color_centroid(&active);
        let (b, original_right) = color_centroid(&original);
        if tick == 11 {
            assert!(a[1] > b[1] + 65.);
        } else {
            assert!(
                active_right + 6 < original_right,
                "leftward wipe at {time}: {active_right}/{original_right}, centres {a:?}/{b:?}"
            );
        }
        (tick, active)
    });
    let output = dir.path().join("arrow-cues.webm");
    run(&cut, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let decoded = decoded_rgba(&output);
    for (tick, expected) in frames {
        let actual = &decoded[tick * expected.len()..(tick + 1) * expected.len()];
        let error: usize = actual
            .iter()
            .zip(&expected)
            .map(|(a, b)| usize::from(a.abs_diff(*b)))
            .sum();
        assert!(
            error < expected.len() * 3,
            "frame {tick} differs after decoding"
        );
        if let Some(dir) = std::env::var_os("OMV_MOTION_FIXTURE_DIR") {
            image::save_buffer(
                std::path::Path::new(&dir).join(format!("arrow-motion-{tick}.png")),
                &expected,
                320,
                320,
                image::ColorType::Rgba8,
            )
            .unwrap();
        }
    }
    let audio = Command::new(ffmpeg_path())
        .args(["-v", "error", "-protocol_whitelist", "file,pipe,fd", "-i"])
        .arg(&output)
        .args([
            "-map", "0:a:0", "-ac", "2", "-ar", "48000", "-f", "f32le", "-",
        ])
        .output()
        .unwrap();
    assert!(audio.status.success());
    let data = audio
        .stdout
        .as_chunks::<4>()
        .0
        .iter()
        .map(|x| f32::from_le_bytes(*x))
        .collect::<Vec<_>>();
    let i = crate::audio::sample_index(0.125) * 2;
    let expected: Vec<_> = Schedule::from_project(&project)
        .stream(0.125)
        .take(2048)
        .collect();
    let encoded = &data[i..i + expected.len()];
    let norm = |s: &[f32]| s.iter().map(|x| x * x).sum::<f32>().sqrt();
    let corr = encoded
        .iter()
        .zip(&expected)
        .map(|(a, b)| a * b)
        .sum::<f32>()
        / (norm(encoded) * norm(&expected));
    assert!(corr > 0.78, "motion cue audio correlation {corr}");
}
