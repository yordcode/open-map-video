#[path = "../crates/model3d/tests/fixtures/skinned_triangle.rs"]
mod skinned_triangle;

#[test]
#[ignore = "requires GPU and FFmpeg"]
fn skinned_morph_matches_baked_shadows_and_decoded_webm() {
    use crate::project::{Aspect, Camera, CameraStop, Ease, Layer};
    let dir = tempfile::tempdir().unwrap();
    let asset = |name, baked| {
        let path = dir.path().join(name);
        std::fs::write(&path, skinned_triangle::embedded(baked, true)).unwrap();
        openmapvideo_model3d::model_asset::Asset::import_animated(&path)
            .unwrap()
            .0
    };
    let mut model = crate::model3d::fixture();
    model.asset = asset("skin.gltf", None);
    model.elevation = 12.;
    model.meters_per_unit = 225.;
    model.shadows.cast = true;
    model.shadows.cast_strength = 0.65;
    let mut project = Project {
        duration: 1.5,
        export: ExportSettings {
            aspect: Aspect::Square,
            format: Format::WebM,
            ..es_mp4(720, 24)
        },
        layers: vec![Layer::Model(model)],
        stops: vec![CameraStop {
            t: 0.,
            hold: 0.,
            ease: Ease::Linear,
            cam: Camera {
                center: [0., 0.],
                zoom: 16.,
                pitch: 48.,
                bearing: 0.,
            },
            style: None,
            labels: None,
            dim: 0.,
            transition: Default::default(),
            zoom_delay: 0.,
            zoom_dur: None, camera_phase: None,
        }],
        sun: crate::model3d::Sun {
            enabled: true,
            azimuth: 50.,
            elevation: 38.,
            ..Default::default()
        },
        ..Default::default()
    };
    project.background.map = false;
    project.background.color = [152, 161, 175, 255];
    project.ensure_ids();
    let path = dir.path().join("skin.omv.json");
    crate::project::save(&project, &path).unwrap();
    let reloaded = crate::project::load(&path).unwrap();
    let rs = test_rs();
    let tiles = TileCache::without_workers(dir.path().join("tiles"));
    let cancel = AtomicBool::new(false);
    let size = project.export.size();
    let mut viewport = Gpu::new(&rs, size, &project);
    let mut reference = Gpu::new(&rs, size, &project);
    let render =
        |gpu: &mut Gpu, p: &Project, t| render_frame(gpu, p, t, 24, 1, &tiles, &cancel).unwrap().0;
    let output = dir.path().join("skin.webm");
    run(&reloaded, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let frames = decoded_rgba(&output);
    let stride = (size[0] * size[1] * 4) as usize;
    assert_eq!(frames.len(), 36 * stride);
    let mut early = None;
    for index in [6, 30, 6] {
        let time = index as f32 / 24.;
        let sampled = render(&mut viewport, &project, time);
        let mut baked = project.clone();
        let Layer::Model(model) = &mut baked.layers[0] else {
            unreachable!()
        };
        model.asset = asset("baked.gltf", Some(time));
        let static_pose = render(&mut reference, &baked, time);
        assert!(
            sampled
                .iter()
                .zip(static_pose)
                .all(|(a, b)| a.abs_diff(b) <= 2),
            "baked pose at {time}"
        );
        let encoded = &frames[index * stride..(index + 1) * stride];
        let delta = sampled
            .iter()
            .zip(encoded)
            .map(|(a, b)| u64::from(a.abs_diff(*b)))
            .sum::<u64>();
        assert!(delta < 3 * stride as u64, "decoded pose at {time}");
        assert!(
            sampled
                .as_chunks::<4>()
                .0
                .iter()
                .any(|p| u16::from(p[0]) > 2 * u16::from(p[1]))
        );
        if index == 6 {
            if let Some(first) = &early {
                assert_eq!(first, &sampled);
            } else {
                early = Some(sampled);
            }
        } else {
            assert_ne!(early.as_ref().unwrap(), &sampled);
            let Layer::Model(model) = &mut baked.layers[0] else {
                unreachable!()
            };
            model.shadows.cast = false;
            assert_ne!(sampled, render(&mut reference, &baked, time));
            if let Some(path) = std::env::var_os("OMV_MODEL_SKIN_FIXTURE") {
                image::save_buffer(path, &sampled, size[0], size[1], image::ColorType::Rgba8)
                    .unwrap();
            }
        }
    }
}
