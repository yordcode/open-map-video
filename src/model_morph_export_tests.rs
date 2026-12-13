#[test]
#[ignore = "requires GPU and FFmpeg"]
fn sparse_morph_model_matches_baked_geometry_shadows_and_decoded_webm() {
    use crate::project::{Aspect, Camera, CameraStop, Ease, Layer};
    use base64::Engine as _;
    use serde_json::json;

    let dir = tempfile::tempdir().unwrap();
    let asset = |name: &str, baked: Option<f32>| {
        let mut source = json!({
            "asset":{"version":"2.0"},
            "scenes":[{"nodes":[0]}],
            "scene":0,
            "nodes":[{"mesh":0}],
            "meshes":[{"primitives":[{"attributes":{"POSITION":0},"material":0}]}],
            "extensionsUsed":["KHR_materials_unlit"],
            "materials":[{"doubleSided":true,"extensions":{"KHR_materials_unlit":{}},
                "pbrMetallicRoughness":{"baseColorFactor":[0.92,0.06,0.04,1.0]}}],
            "buffers":[],
            "bufferViews":[],
            "accessors":[]
        });
        let mut bin = Vec::new();
        let mut append = |values: &[f32], dimensions: &str, count: usize, min, max| {
            let byte_offset = bin.len();
            for value in values {
                bin.extend(value.to_le_bytes());
            }
            let views = source["bufferViews"].as_array_mut().unwrap();
            let view = views.len();
            views.push(json!({"buffer":0,"byteOffset":byte_offset,"byteLength":values.len()*4}));
            let accessors = source["accessors"].as_array_mut().unwrap();
            let index = accessors.len();
            accessors.push(json!({"bufferView":view,"componentType":5126,"count":count,"type":dimensions,"min":min,"max":max}));
            index
        };
        let weight = baked.unwrap_or(0.);
        let top = 0.75 + weight;
        let right = 0.85 + weight * 0.9;
        append(
            &[-0.85, 0., 0., right, 0., 0., 0., top, 0.],
            "VEC3",
            3,
            json!([-0.85, 0., 0.]),
            json!([right, top, 0.]),
        );
        if baked.is_none() {
            let delta = append(
                &[0.9, 0., 0., 0., 1., 0.],
                "VEC3",
                3,
                json!([0., 0., 0.]),
                json!([0.9, 1., 0.]),
            );
            let time = append(&[0., 2.], "SCALAR", 2, json!([0.]), json!([2.]));
            let output = append(&[0., 1.], "SCALAR", 2, json!([0.]), json!([1.]));
            let indices = source["bufferViews"].as_array().unwrap().len();
            source["bufferViews"]
                .as_array_mut()
                .unwrap()
                .push(json!({"buffer":0,"byteOffset":bin.len(),"byteLength":2}));
            bin.extend_from_slice(&[1, 2]);
            let accessor = source["accessors"][delta].as_object_mut().unwrap();
            let values = accessor.remove("bufferView").unwrap();
            accessor.insert(
                "sparse".into(),
                json!({
                    "count":2,
                    "indices":{"bufferView":indices,"componentType":5121},
                    "values":{"bufferView":values},
                }),
            );
            source["meshes"][0]["primitives"][0]["targets"] = json!([{"POSITION":delta}]);
            source["animations"] = json!([{
                "name":"Expand",
                "samplers":[{"input":time,"output":output,"interpolation":"LINEAR"}],
                "channels":[{"sampler":0,"target":{"node":0,"path":"weights"}}]
            }]);
        }
        source["buffers"] = json!([{"byteLength":bin.len(),"uri":format!(
            "data:application/octet-stream;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(&bin)
        )}]);
        let path = dir.path().join(name);
        std::fs::write(&path, serde_json::to_vec(&source).unwrap()).unwrap();
        openmapvideo_model3d::model_asset::Asset::import_animated(&path)
            .unwrap()
            .0
    };
    let mut layer = crate::model3d::fixture();
    layer.asset = asset("morph.gltf", None);
    layer.shadows.cast = true;
    layer.shadows.cast_strength = 0.65;
    layer.elevation = 12.;
    layer.meters_per_unit = 225.;
    let mut project = Project {
        duration: 1.5,
        export: ExportSettings {
            aspect: Aspect::Square,
            format: Format::WebM,
            ..es_mp4(720, 24)
        },
        layers: vec![Layer::Model(layer)],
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
    let path = dir.path().join("morph.omv.json");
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
    let output = dir.path().join("morph.webm");
    run(&reloaded, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let frames = decoded_rgba(&output);
    let stride = (size[0] * size[1] * 4) as usize;
    assert_eq!(frames.len(), 36 * stride);
    let mut early = None;
    for index in [6, 27, 6] {
        let t = index as f32 / 24.;
        let sampled = render(&mut viewport, &project, t);
        if index == 27
            && let Some(path) = std::env::var_os("OMV_MODEL_MORPH_FIXTURE")
        {
            image::save_buffer(path, &sampled, size[0], size[1], image::ColorType::Rgba8).unwrap();
        }
        let mut baked = project.clone();
        let Layer::Model(layer) = &mut baked.layers[0] else {
            unreachable!()
        };
        layer.asset = asset("baked.gltf", Some(t * 0.5));
        let expected = render(&mut reference, &baked, t);
        assert!(
            sampled
                .iter()
                .zip(expected)
                .all(|(a, b)| a.abs_diff(b) <= 2),
            "baked pose at {t}"
        );
        let encoded = &frames[index * stride..(index + 1) * stride];
        let delta = sampled
            .iter()
            .zip(encoded)
            .map(|(a, b)| u64::from(a.abs_diff(*b)))
            .sum::<u64>();
        assert!(delta < 3 * stride as u64, "encoded pose at {t}");
        assert!(
            sampled
                .as_chunks::<4>()
                .0
                .iter()
                .any(|p| u16::from(p[0]) > 2 * u16::from(p[1]))
        );
        if index == 6 {
            if let Some(first) = &early {
                assert_eq!(first, &sampled, "backward seek changed the same pose");
            } else {
                early = Some(sampled);
            }
        } else {
            assert_ne!(early.as_ref().unwrap(), &sampled);
            let mut no_shadow = project.clone();
            let Layer::Model(layer) = &mut no_shadow.layers[0] else {
                unreachable!()
            };
            layer.shadows.cast = false;
            let bare = render(&mut reference, &no_shadow, t);
            assert_ne!(sampled, bare, "fixture must exercise the shadow pass");
        }
    }
}
