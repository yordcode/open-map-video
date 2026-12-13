use super::*;
use std::sync::Arc;
pub(crate) fn source() -> (serde_json::Value, Vec<u8>) {
    let (mut json, mut bin) = crate::model_texture::fixture();
    json["nodes"] = serde_json::json!([{"mesh":0}]);
    json["scenes"][0]["nodes"] = serde_json::json!([0]);
    json["materials"][0]["normalTexture"] = serde_json::json!({"index":0});
    while !bin.len().is_multiple_of(4) {
        bin.push(0);
    }
    let append = |json: &mut serde_json::Value,
                  bin: &mut Vec<u8>,
                  values: &[f32],
                  dimensions: &str,
                  count: usize| {
        let offset = bin.len();
        for value in values {
            bin.extend(value.to_le_bytes());
        }
        let view = json["bufferViews"].as_array().unwrap().len();
        let accessor = json["accessors"].as_array().unwrap().len();
        json["bufferViews"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({"buffer":0,"byteOffset":offset,"byteLength":values.len()*4}));
        json["accessors"].as_array_mut().unwrap().push(serde_json::json!({"bufferView":view,"componentType":5126,"count":count,"type":dimensions}));
        accessor
    };
    let input = append(&mut json, &mut bin, &[0., 1.], "SCALAR", 2);
    json["accessors"][input]["min"] = serde_json::json!([0.]);
    json["accessors"][input]["max"] = serde_json::json!([1.]);
    let translation = append(&mut json, &mut bin, &[0., 0., 0., 0.6, 0., 0.], "VEC3", 2);
    let rotation = append(
        &mut json,
        &mut bin,
        &[0., 0., 0., 1., 0., 0.35f32.sin(), 0., 0.35f32.cos()],
        "VEC4",
        2,
    );
    let scale = append(
        &mut json,
        &mut bin,
        &[1., 1., 1., -1.3, 0.7, 1.2],
        "VEC3",
        2,
    );
    json["buffers"][0]["byteLength"] = serde_json::json!(bin.len());
    json["animations"] = serde_json::json!([{"samplers":[{"input":input,"output":translation,"interpolation":"LINEAR"},{"input":input,"output":rotation,"interpolation":"LINEAR"},{"input":input,"output":scale,"interpolation":"STEP"}],"channels":[{"sampler":0,"target":{"node":0,"path":"translation"}},{"sampler":1,"target":{"node":0,"path":"rotation"}},{"sampler":2,"target":{"node":0,"path":"scale"}}]}]);
    (json, bin)
}
fn device() -> (wgpu::Device, wgpu::Queue) {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
    pollster::block_on(adapter.request_device(&Default::default())).unwrap()
}
fn copy_frame(
    scene: &Scene,
    device: &wgpu::Device,
    encoder: &mut wgpu::CommandEncoder,
) -> wgpu::Buffer {
    let [width, height] = scene.targets.size;
    let row = (width * 4).div_ceil(256) * 256;
    let output = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: row as u64 * height as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture: scene.color_texture(),
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &output,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: Some(height),
            },
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    output
}
fn read_frame(scene: &Scene, device: &wgpu::Device, output: &wgpu::Buffer) -> Vec<u8> {
    let [width, _] = scene.targets.size;
    let row = (width * 4).div_ceil(256) * 256;
    let (tx, rx) = std::sync::mpsc::channel();
    output
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            let _ = tx.send(result);
        });
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    rx.recv().unwrap().unwrap();
    let mapped = output.slice(..).get_mapped_range().unwrap();
    let mut pixels = Vec::new();
    for bytes in mapped.chunks(row as usize) {
        pixels.extend_from_slice(&bytes[..width as usize * 4]);
    }
    drop(mapped);
    output.unmap();
    pixels
}
fn capture(
    scene: &Scene,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    camera: Mat4,
    light: Light,
) -> Vec<u8> {
    let mut encoder = device.create_command_encoder(&Default::default());
    scene
        .record_lit(
            device,
            &mut encoder,
            camera,
            light,
            wgpu::Color::TRANSPARENT,
        )
        .unwrap();
    let output = copy_frame(scene, device, &mut encoder);
    queue.submit([encoder.finish()]);
    read_frame(scene, device, &output)
}
pub(crate) fn baked_model(json: &serde_json::Value, bin: &[u8], time: f64) -> Model {
    let mut baked = json.clone();
    baked.as_object_mut().unwrap().remove("animations");
    baked["nodes"][0]["translation"] = serde_json::json!([0.6 * time, 0., 0.]);
    baked["nodes"][0]["rotation"] =
        serde_json::json!([0., (0.35 * time).sin(), 0., (0.35 * time).cos()]);
    baked["nodes"][0]["scale"] = if time == 1. {
        serde_json::json!([-1.3, 0.7, 1.2])
    } else {
        serde_json::json!([1., 1., 1.])
    };
    crate::model_asset::load_bytes(&crate::model_asset::tests::glb(baked, bin.to_vec()), None)
        .unwrap()
}
fn difference(actual: &[u8], expected: &[u8]) -> f64 {
    assert_eq!(actual.len(), expected.len());
    actual
        .iter()
        .zip(expected)
        .map(|(a, b)| a.abs_diff(*b) as u64)
        .sum::<u64>() as f64
        / actual.len() as f64
}
#[test]
#[ignore = "requires GPU"]
fn animated_resident_geometry_matches_baked_trs_and_reuses_resources() {
    let (json, bin) = source();
    let model = Arc::new(
        crate::model_asset::load_animated_bytes(
            &crate::model_asset::tests::glb(json.clone(), bin.clone()),
            None,
        )
        .unwrap(),
    );
    let (device, queue) = device();
    let mut scene = Scene::new_animated(&device, model.clone(), [128, 128], 0, 0.).unwrap();
    let vertex = scene.vertex.clone();
    let index = scene.index.clone();
    let pipeline = scene.pipeline.clone();
    let color = scene.targets.texture.clone();
    let camera = view_projection(Vec3::new(0., 0., 5.), Vec3::ZERO, 1., 0.1, 20.).unwrap();
    let light = Light {
        direction: Vec3::new(0.5, 0.3, 1.).normalize(),
        strength: 0.8,
        ambient: 0.2,
        brightness: 1.,
        pbr: true,
        surface: Default::default(),
        metric: Vec3::ONE,
    };
    for (number, time) in [0., 1., 0.5, 0.].into_iter().enumerate() {
        let mut encoder = device.create_command_encoder(&Default::default());
        let changed = scene
            .update_animation(&device, &mut encoder, 0, time)
            .unwrap();
        assert_eq!(changed, number != 0);
        queue.submit([encoder.finish()]);
        let actual = capture(&scene, &device, &queue, camera, light);
        let baked = baked_model(&json, &bin, time);
        let reference = Scene::new(&device, &baked, [128, 128]).unwrap();
        let expected = capture(&reference, &device, &queue, camera, light);
        let error: u64 = actual
            .iter()
            .zip(&expected)
            .map(|(a, b)| a.abs_diff(*b) as u64)
            .sum();
        assert!(error as f64 / (actual.len() as f64) < 0.25, "pose {time}");
        assert!(
            actual
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|p| p[3] > 0)
                .count()
                > 100
        );
        image::save_buffer(
            std::env::temp_dir().join(format!("omv_rigid_pose_{number}.png")),
            &actual,
            128,
            128,
            image::ColorType::Rgba8,
        )
        .unwrap();
        assert_eq!(scene.vertex, vertex);
        assert_eq!(scene.index, index);
        assert_eq!(scene.pipeline, pipeline);
        assert_eq!(scene.targets.texture, color);
        assert_eq!(scene.texture_uploads(), 3);
        assert_eq!(
            scene.animated_bounds(),
            Some(model.animated_pose(0, time).unwrap().bounds)
        );
    }
    let mut encoder = device.create_command_encoder(&Default::default());
    assert!(
        !scene
            .update_animation(&device, &mut encoder, 0, -1.)
            .unwrap()
    );
    queue.submit([encoder.finish()]);
    assert_eq!(scene.geometry_updates(), 3);
    let before = capture(&scene, &device, &queue, camera, light);
    let mut encoder = device.create_command_encoder(&Default::default());
    assert!(
        scene
            .update_animation(&device, &mut encoder, 99, 0.)
            .is_err()
    );
    assert!(
        scene
            .update_animation(&device, &mut encoder, 0, f64::NAN)
            .is_err()
    );
    queue.submit([encoder.finish()]);
    assert_eq!(before, capture(&scene, &device, &queue, camera, light));
}

#[test]
#[ignore = "requires GPU"]
fn animated_pose_copies_are_ordered_with_draws_in_one_encoder() {
    let (json, bin) = source();
    let model = Arc::new(
        crate::model_asset::load_animated_bytes(
            &crate::model_asset::tests::glb(json.clone(), bin.clone()),
            None,
        )
        .unwrap(),
    );
    let (device, queue) = device();
    let mut scene = Scene::new_animated(&device, model, [128, 128], 0, 0.).unwrap();
    let camera = view_projection(Vec3::new(0., 0., 5.), Vec3::ZERO, 1., 0.1, 20.).unwrap();
    let light = Light::default();
    let mut encoder = device.create_command_encoder(&Default::default());
    let mut copies = Vec::new();
    for time in [1., 0.5, 0.] {
        assert!(
            scene
                .update_animation(&device, &mut encoder, 0, time)
                .unwrap()
        );
        scene
            .record_lit(
                &device,
                &mut encoder,
                camera,
                light,
                wgpu::Color::TRANSPARENT,
            )
            .unwrap();
        copies.push((time, copy_frame(&scene, &device, &mut encoder)));
    }
    queue.submit([encoder.finish()]);
    let mut frames = Vec::new();
    for (time, copy) in copies {
        let actual = read_frame(&scene, &device, &copy);
        let expected = Scene::new(&device, &baked_model(&json, &bin, time), [128, 128]).unwrap();
        let expected = capture(&expected, &device, &queue, camera, light);
        assert!(difference(&actual, &expected) < 0.25, "ordered pose {time}");
        frames.push(actual);
    }
    assert_ne!(frames[0], frames[1]);
    assert_ne!(frames[1], frames[2]);
}
#[test]
#[ignore = "requires GPU"]
fn invalid_singular_pose_leaves_resident_geometry_unchanged() {
    let (mut json, mut bin) = source();
    json["animations"][0]["samplers"][2]["interpolation"] = serde_json::json!("LINEAR");
    let output = json["animations"][0]["samplers"][2]["output"]
        .as_u64()
        .unwrap() as usize;
    let view = json["accessors"][output]["bufferView"].as_u64().unwrap() as usize;
    let offset = json["bufferViews"][view]["byteOffset"].as_u64().unwrap() as usize;
    bin[offset + 12..offset + 16].copy_from_slice(&(-1f32).to_le_bytes());
    // Symmetric endpoint scales produce an exact singular X scale halfway through.
    let source = Arc::new(
        crate::model_asset::load_animated_bytes(&crate::model_asset::tests::glb(json, bin), None)
            .unwrap(),
    );
    let (device, queue) = device();
    let mut scene = Scene::new_animated(&device, source, [128, 128], 0, 0.).unwrap();
    let camera = view_projection(Vec3::new(0., 0., 5.), Vec3::ZERO, 1., 0.1, 20.).unwrap();
    let before = capture(&scene, &device, &queue, camera, Light::default());
    let bounds = scene.animated_bounds();
    let mut encoder = device.create_command_encoder(&Default::default());
    assert!(
        scene
            .update_animation(&device, &mut encoder, 0, 0.5)
            .is_err()
    );
    queue.submit([encoder.finish()]);
    assert_eq!(
        before,
        capture(&scene, &device, &queue, camera, Light::default())
    );
    assert_eq!(scene.animated_bounds(), bounds);
    assert_eq!(scene.geometry_updates(), 0);
}
fn flat(model: &mut Model, color: [f32; 4], blend: bool) {
    for part in model.meshes.iter_mut().flatten() {
        part.texture = None;
        part.maps = [None; 3];
        part.normal_texture = None;
        part.alpha = if blend {
            crate::model_asset::AlphaMode::Blend
        } else {
            crate::model_asset::AlphaMode::Opaque
        };
        part.metallic = 0.;
        part.roughness = 1.;
        part.emissive = [0.; 3];
        for vertex in &mut part.vertices {
            vertex.color = color;
        }
    }
}
fn capture_group(
    destination: &Scene,
    other: &Scene,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    camera: Mat4,
) -> Vec<u8> {
    let mut encoder = device.create_command_encoder(&Default::default());
    destination
        .record_into(
            device,
            &mut encoder,
            camera,
            Light::default(),
            destination,
            Some(wgpu::Color::TRANSPARENT),
        )
        .unwrap();
    other
        .record_into(
            device,
            &mut encoder,
            camera,
            Light::default(),
            destination,
            None,
        )
        .unwrap();
    Scene::record_blended(
        device,
        &mut encoder,
        &[(destination, camera), (other, camera)],
        destination,
    )
    .unwrap();
    let output = copy_frame(destination, device, &mut encoder);
    queue.submit([encoder.finish()]);
    read_frame(destination, device, &output)
}
#[test]
#[ignore = "requires GPU"]
fn animated_non_destination_geometry_invalidates_group_sort_and_depth() {
    let (mut json, mut bin) = source();
    json["animations"][0]["channels"] =
        serde_json::json!([{"sampler":0,"target":{"node":0,"path":"translation"}}]);
    let output = json["animations"][0]["samplers"][0]["output"]
        .as_u64()
        .unwrap() as usize;
    let view = json["accessors"][output]["bufferView"].as_u64().unwrap() as usize;
    let offset = json["bufferViews"][view]["byteOffset"].as_u64().unwrap() as usize;
    for (i, v) in [0f32, 0., -0.6, 0., 0., 0.6].into_iter().enumerate() {
        bin[offset + i * 4..offset + (i + 1) * 4].copy_from_slice(&v.to_le_bytes());
    }
    let (device, queue) = device();
    let camera = view_projection(Vec3::new(0., 0., 5.), Vec3::ZERO, 1., 0.1, 20.).unwrap();
    let center = (64 * 128 + 64) * 4;
    for blend in [false, true] {
        let mut stationary = baked_model(&json, &bin, 0.);
        stationary.instances[0].world = Mat4::IDENTITY;
        flat(
            &mut stationary,
            [1., 0., 0., if blend { 0.5 } else { 1. }],
            blend,
        );
        let stationary = Scene::new(&device, &stationary, [128, 128]).unwrap();
        let mut moving = crate::model_asset::load_animated_bytes(
            &crate::model_asset::tests::glb(json.clone(), bin.clone()),
            None,
        )
        .unwrap();
        flat(
            &mut moving,
            [0., 0., 1., if blend { 0.5 } else { 1. }],
            blend,
        );
        let mut moving = Scene::new_animated(&device, Arc::new(moving), [128, 128], 0, 0.).unwrap();
        let before = capture_group(&stationary, &moving, &device, &queue, camera);
        assert!(before[center] > before[center + 2]);
        let sorts = stationary.blend_sorts();
        assert_eq!(
            before,
            capture_group(&stationary, &moving, &device, &queue, camera)
        );
        assert_eq!(sorts, stationary.blend_sorts());
        let mut encoder = device.create_command_encoder(&Default::default());
        assert!(
            moving
                .update_animation(&device, &mut encoder, 0, 1.)
                .unwrap()
        );
        queue.submit([encoder.finish()]);
        let after = capture_group(&stationary, &moving, &device, &queue, camera);
        assert!(after[center + 2] > after[center]);
        assert_eq!(stationary.blend_sorts(), sorts + usize::from(blend));
        let mut expected = baked_model(&json, &bin, 0.);
        expected.instances[0].world = Mat4::from_translation(Vec3::Z * 0.6);
        flat(
            &mut expected,
            [0., 0., 1., if blend { 0.5 } else { 1. }],
            blend,
        );
        let expected = Scene::new(&device, &expected, [128, 128]).unwrap();
        assert_eq!(
            after,
            capture_group(&stationary, &expected, &device, &queue, camera)
        );
    }
}

#[test]
#[ignore = "requires GPU"]
fn ground_shadow_pose_and_uniform_copies_remain_ordered_in_one_submission() {
    use crate::model_shadow::{Cast, GroundShadow};
    let (json, bin) = source();
    let model = Arc::new(
        crate::model_asset::load_animated_bytes(
            &crate::model_asset::tests::glb(json.clone(), bin.clone()),
            None,
        )
        .unwrap(),
    );
    let (device, queue) = device();
    let mut scene = Scene::new_animated(&device, model, [128, 128], 0, 0.).unwrap();
    let matrix = Mat4::from_cols(
        Vec4::new(0.25, 0., 0., 0.),
        Vec4::new(0., 0.25, 0., 0.),
        Vec4::new(0., 0.05, 0., 0.),
        Vec4::new(-0.2, -0.2, 0.5, 1.),
    );
    let mut encoder = device.create_command_encoder(&Default::default());
    let mut copies = Vec::new();
    for (time, strength) in [(0., 0.25), (1., 0.8), (0.5, 0.5)] {
        scene
            .update_animation(&device, &mut encoder, 0, time)
            .unwrap();
        scene.clear_ground(&mut encoder);
        let shadow = GroundShadow {
            cast: Some(Cast {
                matrix,
                height: Vec4::Z + Vec4::W,
                strength,
            }),
            contact: None,
        };
        scene
            .record_shadow(&device, &mut encoder, shadow, &scene)
            .unwrap();
        copies.push((time, shadow, copy_frame(&scene, &device, &mut encoder)));
    }
    queue.submit([encoder.finish()]);
    let mut frames = Vec::new();
    for (time, shadow, copy) in copies {
        let actual = read_frame(&scene, &device, &copy);
        let expected = Scene::new(&device, &baked_model(&json, &bin, time), [128, 128]).unwrap();
        let mut encoder = device.create_command_encoder(&Default::default());
        expected.clear_ground(&mut encoder);
        expected
            .record_shadow(&device, &mut encoder, shadow, &expected)
            .unwrap();
        let copy = copy_frame(&expected, &device, &mut encoder);
        queue.submit([encoder.finish()]);
        let expected = read_frame(&expected, &device, &copy);
        assert!(
            difference(&actual, &expected) < 0.25,
            "ordered ground shadow at {time}"
        );
        assert!(actual.as_chunks::<4>().0.iter().any(|p| p[3] > 20));
        frames.push(actual);
    }
    assert_ne!(frames[0], frames[1]);
    assert_ne!(frames[1], frames[2]);
    assert_eq!(scene.shadow_allocations(), 1);
    assert_eq!(scene.texture_uploads(), 3);
}

#[test]
#[ignore = "requires GPU"]
fn attachment_image_and_opacity_updates_are_ordered_in_one_submission() {
    let (device, queue) = device();
    let model = Arc::new(crate::model_panel::model(false).unwrap());
    let frame = |color: [u8; 4], size: [u32; 2]| {
        Arc::new(crate::model_panel::Frame {
            size,
            rgba: Arc::from(
                color
                    .into_iter()
                    .cycle()
                    .take(size[0] as usize * size[1] as usize * 4)
                    .collect::<Vec<_>>(),
            ),
        })
    };
    let red = frame([255, 0, 0, 255], [2, 2]);
    let mut panel = Scene::new_panel(&device, model.clone(), red.clone(), [1, 1]).unwrap();
    let destination = Scene::new(&device, &model, [128, 128]).unwrap();
    let camera = view_projection(Vec3::new(0., 0., 4.), Vec3::ZERO, 1., 0.1, 10.).unwrap();
    let on = camera * Mat4::from_translation(Vec3::new(-0.8, 0., 0.5));
    let off = camera * Mat4::from_translation(Vec3::new(5., 0., 0.));
    let vertex = panel.vertex.clone();
    let index = panel.index.clone();
    let pipeline = panel.blend_pipeline.clone();
    let mut encoder = device.create_command_encoder(&Default::default());
    let mut copies = Vec::new();
    for (image, opacity, color) in [
        (red.clone(), 1., [255, 0, 0, 255]),
        (frame([0, 0, 255, 255], [2, 2]), 0.4, [0, 0, 255, 255]),
        (frame([0, 255, 0, 128], [4, 2]), 0.75, [0, 255, 0, 128]),
        (red, 0.5, [255, 0, 0, 255]),
    ] {
        panel.update_panel(&device, &mut encoder, image).unwrap();
        destination.clear_ground(&mut encoder);
        destination
            .record_into(
                &device,
                &mut encoder,
                off,
                Light::default(),
                &destination,
                None,
            )
            .unwrap();
        panel
            .record_into_opacity(
                &device,
                &mut encoder,
                on,
                Light::default(),
                opacity,
                &destination,
                None,
            )
            .unwrap();
        Scene::record_blended(
            &device,
            &mut encoder,
            &[(&destination, off), (&panel, on)],
            &destination,
        )
        .unwrap();
        copies.push((
            opacity,
            color,
            copy_frame(&destination, &device, &mut encoder),
        ));
    }
    queue.submit([encoder.finish()]);
    let mut frames = Vec::new();
    for (opacity, color, copy) in copies {
        let actual = read_frame(&destination, &device, &copy);
        let mut baked = crate::model_panel::model(false).unwrap();
        let linear = |v: u8| {
            let s = v as f32 / 255.;
            if s <= 0.04045 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        };
        for v in &mut baked.meshes[0][0].vertices {
            v.color = [
                linear(color[0]),
                linear(color[1]),
                linear(color[2]),
                color[3] as f32 / 255. * opacity,
            ];
        }
        let expected = Scene::new(&device, &baked, [128, 128]).unwrap();
        let expected = capture(&expected, &device, &queue, on, Light::default());
        assert!(difference(&actual, &expected) < 0.25);
        assert!(actual.as_chunks::<4>().0.iter().any(|p| p[3] > 20));
        frames.push(actual);
    }
    assert_ne!(frames[0], frames[1]);
    assert_ne!(frames[1], frames[2]);
    assert_eq!(panel.vertex, vertex);
    assert_eq!(panel.index, index);
    assert_eq!(panel.blend_pipeline, pipeline);
    assert_eq!(panel.image_updates(), 4);
    assert_eq!(panel.content_allocations(), 3);
    assert_eq!(panel.texture_uploads(), 7);
    assert_eq!(destination.blend_sorts(), 1);
}
#[test]
#[ignore = "requires GPU"]
fn vector_panel_frames_are_ordered_premultiplied_and_keep_model_geometry() {
    use crate::model_panel::{VectorFrame, VectorTexture};
    let (device, queue) = device();
    let model = Arc::new(crate::model_panel::model(false).unwrap());
    let make = |color: [u8; 4], size: [u32; 2]| {
        let mut mesh = egui::Mesh::default();
        mesh.add_rect_with_uv(
            egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(size[0] as f32, size[1] as f32)),
            egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
            egui::Color32::WHITE,
        );
        Arc::new(VectorFrame {
            size,
            jobs: vec![egui::ClippedPrimitive {
                clip_rect: egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(size[0] as f32, size[1] as f32),
                ),
                primitive: egui::epaint::Primitive::Mesh(mesh),
            }]
            .into(),
            textures: std::collections::BTreeMap::from([(
                egui::TextureId::default(),
                VectorTexture {
                    image: Arc::new(egui::ColorImage::filled(
                        [1, 1],
                        egui::Color32::from_rgba_unmultiplied(
                            color[0], color[1], color[2], color[3],
                        ),
                    )),
                    options: egui::TextureOptions::LINEAR,
                },
            )]),
        })
    };
    let red = make([255, 0, 0, 255], [64, 32]);
    let destination = Scene::new(&device, &model, [128, 128]).unwrap();
    let camera = view_projection(Vec3::new(0., 0., 4.), Vec3::ZERO, 1., 0.1, 10.).unwrap();
    let on = camera * Mat4::from_translation(Vec3::new(-0.8, 0., 0.5));
    let off = camera * Mat4::from_translation(Vec3::new(5., 0., 0.));
    let mut encoder = device.create_command_encoder(&Default::default());
    let mut panel =
        Scene::new_vector_panel(&device, &mut encoder, model, red.clone(), [1, 1]).unwrap();
    let vertex = panel.vertex.clone();
    let pipeline = panel.blend_pipeline.clone();
    let mut copies = Vec::new();
    for (frame, opacity, color) in [
        (red.clone(), 1., [255, 0, 0, 255]),
        (make([128, 64, 32, 128], [64, 32]), 0.75, [128, 64, 32, 128]),
        (make([0, 255, 0, 255], [32, 64]), 0.5, [0, 255, 0, 255]),
        (red, 1., [255, 0, 0, 255]),
    ] {
        panel.update_vector(&device, &mut encoder, frame).unwrap();
        destination.clear_ground(&mut encoder);
        destination
            .record_into(
                &device,
                &mut encoder,
                off,
                Light::default(),
                &destination,
                None,
            )
            .unwrap();
        panel
            .record_into_opacity(
                &device,
                &mut encoder,
                on,
                Light::default(),
                opacity,
                &destination,
                None,
            )
            .unwrap();
        Scene::record_blended(
            &device,
            &mut encoder,
            &[(&destination, off), (&panel, on)],
            &destination,
        )
        .unwrap();
        copies.push((
            opacity,
            color,
            copy_frame(&destination, &device, &mut encoder),
        ));
    }
    queue.submit([encoder.finish()]);
    let mut frames = Vec::new();
    for (opacity, color, copy) in copies {
        let actual = read_frame(&destination, &device, &copy);
        let mut baked = crate::model_panel::model(false).unwrap();
        let linear = |v: u8| {
            let s = v as f32 / 255.;
            if s <= 0.04045 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        };
        for v in &mut baked.meshes[0][0].vertices {
            v.color = [
                linear(color[0]),
                linear(color[1]),
                linear(color[2]),
                color[3] as f32 / 255. * opacity,
            ];
        }
        let expected = Scene::new(&device, &baked, [128, 128]).unwrap();
        let expected = capture(&expected, &device, &queue, on, Light::default());
        assert!(difference(&actual, &expected) < 0.3);
        assert!(actual.as_chunks::<4>().0.iter().any(|p| p[3] > 20));
        frames.push(actual);
    }
    assert_eq!(frames[0], frames[3]);
    assert_ne!(frames[0], frames[1]);
    assert_eq!(panel.vertex, vertex);
    assert_eq!(panel.blend_pipeline, pipeline);
    assert_eq!(panel.image_updates(), 4);
    assert_eq!(panel.content_allocations(), 3);
    assert_eq!(panel.vector_texture_uploads(), 4);
}
#[test]
#[ignore = "requires GPU"]
fn vector_glyph_photo_clip_and_mips_match_independent_egui_gpu_output() {
    use crate::model_panel::TextureSnapshots;
    let (device, queue) = device();
    let ctx = egui::Context::default();
    let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(128., 128.));
    let photo = ctx.load_texture(
        "vector test photo",
        egui::ColorImage::new(
            [2, 2],
            vec![
                egui::Color32::RED,
                egui::Color32::GREEN,
                egui::Color32::BLUE,
                egui::Color32::YELLOW,
            ],
        ),
        egui::TextureOptions::LINEAR,
    );
    let mut output = ctx.run_pass(
        egui::RawInput {
            screen_rect: Some(rect),
            ..Default::default()
        },
        |ctx| {
            let p = ctx
                .layer_painter(egui::LayerId::background())
                .with_clip_rect(egui::Rect::from_min_max(
                    egui::pos2(9.3, 7.7),
                    egui::pos2(119.2, 120.4),
                ));
            p.rect_filled(
                rect.shrink(3.),
                12.,
                egui::Color32::from_rgba_unmultiplied(30, 120, 200, 180),
            );
            p.circle_stroke(
                egui::pos2(18., 28.),
                22.,
                egui::Stroke::new(3.5, egui::Color32::from_rgba_unmultiplied(240, 80, 30, 160)),
            );
            p.text(
                egui::pos2(64., 37.),
                egui::Align2::CENTER_CENTER,
                "Map 64",
                egui::FontId::proportional(22.),
                egui::Color32::WHITE,
            );
            p.image(
                photo.id(),
                egui::Rect::from_min_max(egui::pos2(22., 65.), egui::pos2(107., 110.)),
                egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                egui::Color32::from_white_alpha(190),
            );
        },
    );
    let jobs = ctx.tessellate(std::mem::take(&mut output.shapes), 1.);
    let mut cache = TextureSnapshots::default();
    let frame = cache.frame([128, 128], jobs, &output.textures_delta);
    output.textures_delta.clear();
    let frame = Arc::new(frame.unwrap());
    let mut renderer = egui_wgpu::Renderer::new(
        &device,
        wgpu::TextureFormat::Rgba8Unorm,
        egui_wgpu::RendererOptions {
            dithering: false,
            ..Default::default()
        },
    );
    for (id, texture) in &frame.textures {
        renderer.update_texture(
            &device,
            &queue,
            *id,
            &egui::epaint::ImageDelta::full(texture.image.clone(), texture.options),
        );
    }
    let reference = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("independent egui reference"),
        size: wgpu::Extent3d {
            width: 128,
            height: 128,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let reference_view = reference.create_view(&Default::default());
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 128 * 128 * 4,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let screen = egui_wgpu::ScreenDescriptor {
        size_in_pixels: [128, 128],
        pixels_per_point: 1.,
    };
    let mut encoder = device.create_command_encoder(&Default::default());
    let extra = renderer.update_buffers(&device, &queue, &mut encoder, &frame.jobs, &screen);
    assert!(extra.is_empty());
    {
        let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &reference_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        renderer.render(&mut pass.forget_lifetime(), &frame.jobs, &screen);
    }
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture: &reference,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &readback,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(512),
                rows_per_image: Some(128),
            },
        },
        wgpu::Extent3d {
            width: 128,
            height: 128,
            depth_or_array_layers: 1,
        },
    );
    let model = Arc::new(crate::model_panel::model(true).unwrap());
    let mut panel =
        Scene::new_vector_panel(&device, &mut encoder, model, frame.clone(), [128, 128]).unwrap();
    queue.submit([encoder.finish()]);
    let reference = read_frame(&panel, &device, &readback);
    let camera =
        Mat4::from_translation(Vec3::new(0., 0., 0.5)) * Mat4::from_scale(Vec3::new(2., 2., 1.));
    let actual = capture(&panel, &device, &queue, camera, Light::default());
    let linear = |v: f64| {
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    let encoded = |v: f64| {
        let x = if v <= 0.0031308 {
            v * 12.92
        } else {
            1.055 * v.powf(1. / 2.4) - 0.055
        };
        (x * 255.).round().clamp(0., 255.) as u8
    };
    let expected = reference
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| {
            let alpha = p[3] as f64 / 255.;
            let rgb = [0, 1, 2].map(|i| {
                encoded(
                    linear(if alpha > 0. {
                        p[i] as f64 / 255. / alpha
                    } else {
                        0.
                    }) * alpha,
                )
            });
            [rgb[0], rgb[1], rgb[2], p[3]]
        })
        .collect::<Vec<_>>();
    assert!(
        difference(&actual, &expected) < 0.6,
        "egui glyph/photo comparison {}",
        difference(&actual, &expected)
    );
    assert!(
        actual
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[3] > 0)
            .count()
            > 1000
    );
    assert_eq!(&actual[..4], &[0, 0, 0, 0]);
    assert_eq!(panel.vector_texture_uploads(), 2);
    let mut encoder = device.create_command_encoder(&Default::default());
    assert!(
        !panel
            .update_vector(&device, &mut encoder, frame.clone())
            .unwrap()
    );
    let before = panel.vector_texture_uploads();
    let mut changed = (*frame).clone();
    let mut jobs = changed.jobs.to_vec();
    for job in &mut jobs {
        if let egui::epaint::Primitive::Mesh(mesh) = &mut job.primitive {
            for v in &mut mesh.vertices {
                v.pos.x += 1.;
            }
        }
    }
    changed.jobs = jobs.into();
    panel
        .update_vector(&device, &mut encoder, Arc::new(changed))
        .unwrap();
    queue.submit([encoder.finish()]);
    assert_eq!(panel.vector_texture_uploads(), before);
    // Restore and minify four-to-one: all output mips must contain the premultiplied linear image.
    let mut encoder = device.create_command_encoder(&Default::default());
    panel.update_vector(&device, &mut encoder, frame).unwrap();
    queue.submit([encoder.finish()]);
    panel.resize(&device, [32, 32]).unwrap();
    let minified = capture(&panel, &device, &queue, camera, Light::default());
    let mut mip = Vec::new();
    for y in 0..32 {
        for x in 0..32 {
            let mut c = [0.; 4];
            for dy in 0..4 {
                for dx in 0..4 {
                    let p = &expected[((y * 4 + dy) * 128 + x * 4 + dx) * 4..][..4];
                    for i in 0..3 {
                        c[i] += linear(p[i] as f64 / 255.) / 16.;
                    }
                    c[3] += p[3] as f64 / 16.;
                }
            }
            mip.extend([
                encoded(c[0]),
                encoded(c[1]),
                encoded(c[2]),
                c[3].round() as u8,
            ]);
        }
    }
    assert!(
        difference(&minified, &mip) < 1.0,
        "vector mip comparison {}",
        difference(&minified, &mip)
    );
    image::save_buffer(
        std::env::temp_dir().join("omv_vector_text_photo.png"),
        &reference,
        128,
        128,
        image::ColorType::Rgba8,
    )
    .unwrap();
}
