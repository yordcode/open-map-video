#[test]
#[ignore = "requires GPU and FFmpeg"]
fn stl_and_ply_use_the_same_model_preview_and_portable_export() {
    use crate::project::{Aspect, Camera, CameraStop, Ease, Layer};
    use openmapvideo_model3d::model_asset::Asset;

    let dir = tempfile::tempdir().unwrap();
    let stl = dir.path().join("roof.stl");
    let ply = dir.path().join("roof.ply");
    std::fs::write(
        &stl,
        "solid roof
facet normal 0 1 0
outer loop
vertex -1 0 -1
vertex 0 1 1
vertex 1 0 -1
endloop
endfacet
endsolid roof
",
    )
    .unwrap();
    std::fs::write(
        &ply,
        "ply
format ascii 1.0
element vertex 3
property float x
property float y
property float z
element face 1
property list uchar int vertex_indices
end_header
-1 0 -1
0 1 1
1 0 -1
3 0 1 2
",
    )
    .unwrap();
    let (stl_asset, _) = Asset::import(&stl).unwrap();
    let (ply_asset, _) = Asset::import(&ply).unwrap();
    std::fs::remove_file(stl).unwrap();
    std::fs::remove_file(ply).unwrap();

    let anchor = [100.50, 13.75];
    let mut project = Project {
        duration: 1.,
        layers: vec![Layer::Model(crate::model3d::Layer {
            asset: stl_asset,
            anchor,
            elevation: 25.,
            meters_per_unit: 240.,
            rotation: [0.; 3],
            brightness: 1.,
            texture_quality: Default::default(),
            up_axis: Default::default(),
            physical_placement: Default::default(),
            shadows: Default::default(),
            start: 0.,
            end: 1.,
        })],
        stops: vec![CameraStop {
            t: 0.,
            hold: 0.,
            ease: Ease::Linear,
            cam: Camera {
                center: anchor,
                zoom: 16.,
                pitch: 35.,
                bearing: 10.,
            },
            style: None,
            labels: None,
            dim: 0.,
            transition: Default::default(),
            zoom_delay: 0.,
            zoom_dur: None, camera_phase: None,
        }],
        export: ExportSettings {
            aspect: Aspect::Square,
            format: Format::WebM,
            ..es_mp4(720, 24)
        },
        ..Default::default()
    };
    project.background.map = false;
    project.background.color = [9, 15, 23, 255];
    let rs = test_rs();
    let cache = TileCache::without_workers(dir.path().join("tiles"));
    let cancel = AtomicBool::new(false);
    let mut gpu = Gpu::new(&rs, project.export.size(), &project);
    let render = |gpu: &mut Gpu, project: &Project| {
        render_frame(gpu, project, 0.5, 24, 1, &cache, &cancel)
            .unwrap()
            .0
    };
    let stl_pixels = render(&mut gpu, &project);
    let count = |rgba: &[u8]| {
        let background = &rgba[..4];
        rgba.as_chunks::<4>()
            .0
            .iter()
            .filter(|pixel| {
                pixel[..3]
                    .iter()
                    .zip(background)
                    .any(|(a, b)| a.abs_diff(*b) > 12)
            })
            .count()
    };
    let visible = count(&stl_pixels);
    assert!(
        visible > 1000,
        "Expected visible roof geometry, got {visible} pixels"
    );
    if let Layer::Model(model) = &mut project.layers[0] {
        model.asset = ply_asset;
    }
    let saved = dir.path().join("roof.omv.json");
    crate::project::save(&project, &saved).unwrap();
    let reopened = crate::project::load(&saved).unwrap();
    let ply_pixels = render(&mut gpu, &reopened);
    assert!(
        stl_pixels == ply_pixels,
        "Equivalent meshes differ at the model viewport"
    );

    let output = dir.path().join("roof.webm");
    assert!(
        run(&reopened, &output, &rs, &cache, &AtomicU32::new(0), &cancel)
            .unwrap()
            .is_empty()
    );
    let decoded = decoded_rgba(&output);
    let stride = 720 * 720 * 4;
    let encoded = &decoded[12 * stride..13 * stride];
    assert!(count(encoded).abs_diff(count(&stl_pixels)) < count(&stl_pixels) / 15);
}

#[test]
#[ignore = "requires GPU and FFmpeg"]
fn fbx_model_survives_project_reopening_and_webm_after_source_removal() {
    verify_portable_textured_scene(
        "canopy.fbx",
        include_bytes!("../crates/model3d/src/model_asset/fbx/scene.fbx"),
        "wall.png",
    );
}

#[test]
#[ignore = "requires GPU and FFmpeg"]
fn fbx_animated_take_renders_after_split_portable_reopen_and_export() {
    let animated = include_str!("../crates/model3d/src/model_asset/fbx/animated.fbx");
    let (objects, _) = animated.split_once("    AnimationStack:").unwrap();
    let (_, links) = animated.split_once("Connections: {\n").unwrap();
    let (mesh_links, _) = links.split_once("    C: \"OO\",301,300").unwrap();
    let baked = format!("{objects}}}\nConnections: {{\n{mesh_links}}}\n")
        .replace("\"A\",200,0,0", "\"A\",400,0,0");
    verify_portable_model_clip("fbx", animated, "Slide", Some(&baked), 1.0);
}

#[test]
#[ignore = "requires GPU and FFmpeg"]
fn fbx_skinned_take_renders_after_split_portable_reopen_and_export() {
    verify_portable_model_clip(
        "fbx",
        include_str!("../crates/model3d/src/model_asset/fbx/skinned.fbx"),
        "Bend",
        None,
        1.0,
    );
}

#[test]
#[ignore = "requires GPU and FFmpeg"]
fn fbx_blend_take_renders_after_split_portable_reopen_and_export() {
    verify_portable_model_clip(
        "fbx",
        include_str!("../crates/model3d/src/model_asset/fbx/blend.fbx"),
        "Stretch",
        None,
        1.0,
    );
}

#[test]
#[ignore = "requires GPU and FFmpeg"]
fn collada_animated_clip_renders_after_split_portable_reopen_and_export() {
    let animated = include_str!("../crates/model3d/src/model_asset/dae/animated.dae");
    let (base, _) = animated.split_once("  <library_animations>").unwrap();
    let (_, scenes) = animated.split_once("  <library_visual_scenes>").unwrap();
    let baked = format!("{base}  <library_visual_scenes>{scenes}")
        .replace("sid=\"shift\">200", "sid=\"shift\">400");
    verify_portable_model_clip("dae", animated, "Slide", Some(&baked), 0.5);
}

#[test]
#[ignore = "requires GPU and FFmpeg"]
fn collada_skinned_clip_renders_after_split_portable_reopen_and_export() {
    use glam::{DQuat, DVec3};

    let animated = include_str!("../crates/model3d/src/model_asset/dae/skinned.dae");
    let (geometry, _) = animated.split_once("  <library_controllers>").unwrap();
    let (_, scenes) = animated.split_once("  <library_visual_scenes>").unwrap();
    let bind_translation = DVec3::new(20., 10., 0.);
    let axis = DQuat::from_rotation_z(std::f64::consts::FRAC_PI_4);
    let pivot = DVec3::new(140., 0., 0.);
    let positions = [
        ([0., 0., 0.], 0.),
        ([200., 0., 0.], 0.75),
        ([200., 130., 50.], 1.),
        ([0., 130., 50.], 0.),
    ]
    .into_iter()
    .map(|(point, weight)| {
        let rest = DVec3::from(point) + bind_translation;
        let point = rest.lerp(pivot + axis * (rest - pivot), weight);
        format!("{} {} {}", point.x, point.y, point.z)
    })
    .collect::<Vec<_>>()
    .join(" ");
    let baked = format!("{geometry}  <library_visual_scenes>{scenes}")
        .replace("0 0 0 200 0 0 200 130 50 0 130 50", &positions)
        .replace("<instance_node url=\"#rig\"/>", "")
        .replace(
            "<instance_controller url=\"#panel-skin\"><skeleton>#rig</skeleton></instance_controller>",
            "<instance_geometry url=\"#panel\"/>",
        );
    verify_portable_model_clip("dae", animated, "Bend", Some(&baked), 1.0);
}

#[test]
#[ignore = "requires GPU and FFmpeg"]
fn collada_morph_clip_renders_after_split_portable_reopen_and_export() {
    let animated = include_str!("../crates/model3d/src/model_asset/dae/morph.dae");
    let (geometry, _) = animated.split_once("    <geometry id=\"wide\">").unwrap();
    let (_, scenes) = animated.split_once("  <library_visual_scenes>").unwrap();
    let baked = format!("{geometry}  </library_geometries>\n  <library_visual_scenes>{scenes}")
        .replace(
            "0 0 0 200 0 0 200 130 50 0 130 50",
            "0 0 -5 260 0 -7.5 260 120 35 0 132.5 47.5",
        )
        .replace(
            "<instance_controller url=\"#panel-morph\"/>",
            "<instance_geometry url=\"#panel\"/>",
        );
    verify_portable_model_clip("dae", animated, "Stretch", Some(&baked), 1.0);
}

fn verify_portable_model_clip(
    extension: &str,
    animated: &str,
    clip_name: &str,
    baked: Option<&str>,
    sample: f32,
) {
    use crate::project::{Aspect, Camera, CameraStop, Ease, Layer};
    use openmapvideo_model3d::model_asset::Asset;

    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join(format!("animated.{extension}"));
    std::fs::write(&path, animated).unwrap();
    let (asset, model) = Asset::import_animated(&path).unwrap();
    let clip = model
        .animations
        .as_ref()
        .unwrap()
        .clips()
        .iter()
        .position(|clip| clip.name == clip_name)
        .unwrap();

    let anchor = [98.99, 18.79];
    let mut project = Project {
        duration: 2.,
        auto_duration: false,
        globe: false,
        layers: vec![Layer::Model(crate::model3d::Layer {
            asset,
            anchor,
            elevation: 0.,
            meters_per_unit: 75.,
            rotation: [0.; 3],
            brightness: 1.,
            texture_quality: Default::default(),
            up_axis: Default::default(),
            physical_placement: Default::default(),
            shadows: Default::default(),
            start: 0.,
            end: 2.,
        })],
        stops: vec![CameraStop {
            t: 0.,
            hold: 0.,
            ease: Ease::Linear,
            cam: Camera {
                center: anchor,
                zoom: 17.,
                pitch: 35.,
                bearing: 10.,
            },
            style: None,
            labels: None,
            dim: 0.,
            transition: Default::default(),
            zoom_delay: 0.,
            zoom_dur: None, camera_phase: None,
        }],
        export: ExportSettings {
            aspect: Aspect::Square,
            format: Format::WebM,
            ..es_mp4(720, 24)
        },
        ..Default::default()
    };
    project.background.map = false;
    project.background.color = [22, 28, 40, 255];
    project.meta_mut(0).model_motion.playback.clip = clip;

    let rs = test_rs();
    let cache = TileCache::without_workers(folder.path().join("tiles"));
    let cancel = AtomicBool::new(false);
    let mut gpu = Gpu::new(&rs, project.export.size(), &project);
    let render = |gpu: &mut Gpu, p: &Project, time| {
        render_frame(gpu, p, time, 24, 1, &cache, &cancel)
            .unwrap()
            .0
    };
    let actual = render(&mut gpu, &project, sample);
    let mean = |a: &[u8], b: &[u8]| {
        assert_eq!(a.len(), b.len());
        a.iter()
            .zip(b)
            .map(|(a, b)| u64::from(a.abs_diff(*b)))
            .sum::<u64>() as f64
            / a.len() as f64
    };
    if let Some(baked) = baked {
        let reference_path = folder.path().join(format!("baked.{extension}"));
        std::fs::write(&reference_path, baked).unwrap();
        let mut reference = project.clone();
        let Layer::Model(layer) = &mut reference.layers[0] else {
            panic!()
        };
        layer.asset = Asset::import_animated(&reference_path).unwrap().0;
        reference.meta_mut(0).model_motion.playback = Default::default();
        let baked_error = mean(&actual, &render(&mut gpu, &reference, sample));
        assert!(
            baked_error < 0.1,
            "independently baked frame error: {baked_error}"
        );
    }
    let motion_difference = mean(&actual, &render(&mut gpu, &project, sample * 0.25));
    assert!(
        motion_difference > 0.15,
        "animated frame difference: {motion_difference}"
    );
    assert!(crate::timeline::split_layer(&mut project, 0, sample * 0.7));
    let saved = folder.path().join("animated.omv");
    crate::project::save(&project, &saved).unwrap();
    std::fs::remove_file(path).unwrap();
    let loaded = crate::project::load(&saved).unwrap();
    assert!(render(&mut gpu, &loaded, sample) == actual);
    let video = folder.path().join("animated.webm");
    run(&loaded, &video, &rs, &cache, &AtomicU32::new(0), &cancel).unwrap();
    let decoded = decoded_rgba(&video);
    let stride = actual.len();
    let frame = (sample * 24.0).round() as usize;
    assert!(mean(&actual, &decoded[frame * stride..(frame + 1) * stride]) < 2.0);
}

#[test]
#[ignore = "requires GPU and FFmpeg"]
fn collada_polygon_holes_leave_transparent_openings_in_preview_and_webm() {
    use crate::project::{Aspect, Camera, CameraStop, Ease, Layer};
    use openmapvideo_model3d::model_asset::Asset;

    const SIDE: usize = 720;
    let folder = tempfile::tempdir().unwrap();
    let source = folder.path().join("facade.dae");
    std::fs::write(
        &source,
        include_bytes!("../crates/model3d/src/model_asset/dae/holes.dae"),
    )
    .unwrap();
    let (asset, _) = Asset::import_animated(&source).unwrap();
    let anchor = [100.5, 13.75];
    let camera = Camera {
        center: anchor,
        zoom: 16.,
        pitch: 32.,
        bearing: 10.,
    };
    let layer = crate::model3d::Layer {
        asset,
        anchor,
        elevation: 0.,
        meters_per_unit: 65.,
        rotation: [0.; 3],
        brightness: 1.,
        texture_quality: Default::default(),
        up_axis: Default::default(),
        physical_placement: Default::default(),
        shadows: Default::default(),
        start: 0.,
        end: 1.,
    };
    let view = crate::geo::View::new(&camera, [SIDE as f32; 2], false);
    let matrix = layer.matrix(&view).unwrap();
    let pixel_at = |x, y| {
        let [sx, sy] = view
            .clip_to_screen(matrix * glam::DVec4::new(x, y, 0., 1.))
            .unwrap();
        assert!((0.0..SIDE as f32).contains(&sx) && (0.0..SIDE as f32).contains(&sy));
        (sy as usize * SIDE + sx as usize) * 4
    };
    let samples = [pixel_at(-2., 2.), pixel_at(2., 2.), pixel_at(0., 2.)];
    let mut project = Project {
        duration: 1.,
        auto_duration: false,
        globe: false,
        layers: vec![Layer::Model(layer)],
        stops: vec![CameraStop {
            t: 0.,
            hold: 0.,
            ease: Ease::Linear,
            cam: camera,
            style: None,
            labels: None,
            dim: 0.,
            transition: Default::default(),
            zoom_delay: 0.,
            zoom_dur: None, camera_phase: None,
        }],
        export: ExportSettings {
            aspect: Aspect::Square,
            format: Format::WebM,
            ..es_mp4(SIDE as u32, 24)
        },
        ..Default::default()
    };
    project.background.map = false;
    project.background.color = [22, 28, 40, 255];
    let saved = folder.path().join("facade.omv");
    crate::project::save(&project, &saved).unwrap();
    std::fs::remove_file(source).unwrap();
    let project = crate::project::load(&saved).unwrap();
    let mut background = project.clone();
    background.layers.clear();
    let rs = test_rs();
    let tiles = TileCache::without_workers(folder.path().join("tiles"));
    let cancel = AtomicBool::new(false);
    let mut gpu = Gpu::new(&rs, project.export.size(), &project);
    let render =
        |gpu: &mut Gpu, p: &Project| render_frame(gpu, p, 0.5, 24, 1, &tiles, &cancel).unwrap().0;
    let plain = render(&mut gpu, &background);
    let actual = render(&mut gpu, &project);
    let distance = |frame: &[u8], sample: usize| {
        frame[sample..sample + 3]
            .iter()
            .zip(&plain[sample..sample + 3])
            .map(|(a, b)| a.abs_diff(*b))
            .max()
            .unwrap()
    };
    assert!(samples[..2].iter().all(|&at| distance(&actual, at) == 0));
    assert!(distance(&actual, samples[2]) > 40);
    let output = folder.path().join("facade.webm");
    run(&project, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let video = decoded_rgba(&output);
    let pixels = actual.len();
    let sample = &video[12 * pixels..13 * pixels];
    assert!(samples[..2].iter().all(|&at| distance(sample, at) < 6));
    assert!(distance(sample, samples[2]) > 40);
}

#[test]
#[ignore = "requires GPU and FFmpeg"]
fn collada_model_survives_project_reopening_and_webm_after_source_removal() {
    verify_portable_textured_scene(
        "canopy.dae",
        include_bytes!("../crates/model3d/src/model_asset/dae/scene.dae"),
        "silk pattern.png",
    );
}

fn verify_portable_textured_scene(filename: &str, data: &[u8], texture: &str) {
    use crate::project::{Aspect, Camera, CameraStop, Ease, Layer};
    use openmapvideo_model3d::model_asset::Asset;

    let folder = tempfile::tempdir().unwrap();
    let source = folder.path().join("source");
    let textures = source.join("textures");
    std::fs::create_dir_all(&textures).unwrap();
    let path = source.join(filename);
    std::fs::write(&path, data).unwrap();
    image::RgbImage::from_pixel(4, 4, image::Rgb([235, 65, 35]))
        .save(textures.join(texture))
        .unwrap();
    let (asset, _) = Asset::import_animated(&path).unwrap();
    let anchor = [98.99, 18.79];
    let mut project = Project {
        duration: 1.,
        layers: vec![Layer::Model(crate::model3d::Layer {
            asset,
            anchor,
            elevation: 0.,
            meters_per_unit: 100.,
            rotation: [0.; 3],
            brightness: 1.,
            texture_quality: Default::default(),
            up_axis: Default::default(),
            physical_placement: Default::default(),
            shadows: Default::default(),
            start: 0.,
            end: 1.,
        })],
        stops: vec![CameraStop {
            t: 0.,
            hold: 0.,
            ease: Ease::Linear,
            cam: Camera {
                center: anchor,
                zoom: 16.,
                pitch: 35.,
                bearing: 10.,
            },
            style: None,
            labels: None,
            dim: 0.,
            transition: Default::default(),
            zoom_delay: 0.,
            zoom_dur: None, camera_phase: None,
        }],
        export: ExportSettings {
            aspect: Aspect::Square,
            format: Format::WebM,
            ..es_mp4(720, 24)
        },
        ..Default::default()
    };
    project.background.map = false;
    project.background.color = [22, 28, 40, 255];
    let saved = folder.path().join("canopy.omv.json");
    crate::project::save(&project, &saved).unwrap();
    std::fs::remove_dir_all(source).unwrap();
    let reopened = crate::project::load(&saved).unwrap();
    assert_eq!(reopened.layers, project.layers);

    let rs = test_rs();
    let cache = TileCache::without_workers(folder.path().join("tiles"));
    let cancel = AtomicBool::new(false);
    let mut gpu = Gpu::new(&rs, [720, 720], &reopened);
    let rgba = render_frame(&mut gpu, &reopened, 0.5, 24, 1, &cache, &cancel)
        .unwrap()
        .0;
    let visible = |rgba: &[u8]| {
        rgba.as_chunks::<4>()
            .0
            .iter()
            .filter(|pixel| pixel[0] > 80 && pixel[0].saturating_sub(pixel[1]) > 40)
            .count()
    };
    let preview = visible(&rgba);
    assert!(
        preview > 1000,
        "Expected visible geometry from {filename}, got {preview} pixels"
    );
    let output = folder.path().join("canopy.webm");
    assert!(
        run(&reopened, &output, &rs, &cache, &AtomicU32::new(0), &cancel)
            .unwrap()
            .is_empty()
    );
    let encoded = decoded_rgba(&output);
    let stride = 720 * 720 * 4;
    assert!(visible(&encoded[12 * stride..13 * stride]).abs_diff(preview) < preview / 10);
}
#[test]
#[ignore = "requires GPU and FFmpeg"]
fn new_regional_library_models_reopen_and_export_without_source_files() {
    use crate::project::{Aspect, Camera, CameraStop, Ease, Layer};
    use openmapvideo_model3d::model_asset::catalog::Preset;

    let folder = tempfile::tempdir().unwrap();
    let rs = test_rs();
    let tiles = TileCache::without_workers(folder.path().join("tiles"));
    let cancel = AtomicBool::new(false);
    let frame = Rect::from_min_size(Pos2::ZERO, egui::vec2(360., 360.));
    for (preset, name, anchor) in [
        (Preset::StiltHouse, "မန္တလေး", [96.083083, 21.971934]),
        (Preset::TukTuk, "กรุงเทพ", [100.514699, 13.751945]),
    ] {
        let cam = Camera { center: anchor, zoom: 17., pitch: 42., bearing: 28. };
        let view = crate::geo::View::new(&cam, [360., 360.], false);
        let (asset, model) = preset.load().unwrap();
        let mut layer = crate::model3d::Layer::at_anchor(asset, &model, anchor, &view, frame);
        (layer.start, layer.end) = (0., 1.);
        let mut project = Project {
            duration: 1.,
            globe: false,
            auto_duration: false,
            layers: vec![Layer::Model(layer)],
            stops: vec![CameraStop {
                cam,
                t: 0.,
                hold: 0.,
                ease: Ease::Linear,
                style: None,
                labels: None,
                dim: 0.,
                transition: Default::default(),
                zoom_delay: 0.,
                zoom_dur: None, camera_phase: None,
            }],
            export: ExportSettings {
                aspect: Aspect::Square,
                format: Format::WebM,
                ..es_mp4(360, 24)
            },
            ..Default::default()
        };
        project.background.map = false;
        let saved = folder.path().join(format!("{name}.omv"));
        crate::project::save(&project, &saved).unwrap();
        let reopened = crate::project::load(&saved).unwrap();
        assert_eq!(reopened.layers, project.layers);
        let mut gpu = Gpu::new(&rs, reopened.export.size(), &reopened);
        let pixels = |gpu: &mut Gpu, project: &Project| {
            render_frame(gpu, project, 0.5, 24, 1, &tiles, &cancel).unwrap().0
        };
        let preview = pixels(&mut gpu, &reopened);
        project.layers.clear();
        let blank = pixels(&mut gpu, &project);
        let changed = |rgba: &[u8]| {
            rgba.as_chunks::<4>().0.iter().zip(blank.as_chunks::<4>().0)
                .filter(|(pixel, bg)| pixel[..3].iter().zip(&bg[..3]).any(|(a, b)| a.abs_diff(*b) > 16))
                .count()
        };
        let visible = changed(&preview);
        assert!(visible > 250, "{preset:?}: {visible} visible pixels");
        let output = folder.path().join(format!("{name}.webm"));
        run(&reopened, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
        let decoded = decoded_rgba(&output);
        let stride = preview.len();
        assert_eq!(decoded.len(), 24 * stride);
        assert!(changed(&decoded[12 * stride..13 * stride]).abs_diff(visible) < visible / 6);
    }
}

