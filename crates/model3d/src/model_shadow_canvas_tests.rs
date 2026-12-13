fn shadow_fixture(alpha: crate::model_asset::AlphaMode) -> Arc<ModelView> {
    let (mut json, bytes) = crate::model_asset::tests::fixture();
    json["nodes"] = serde_json::json!([{"mesh":0}]);
    json["scenes"][0]["nodes"] = serde_json::json!([0]);
    let mut model =
        crate::model_asset::load_bytes(&crate::model_asset::tests::glb(json, bytes), None).unwrap();
    model.meshes[0][0].alpha = alpha;
    model.meshes[0][0]
        .vertices
        .iter_mut()
        .for_each(|v| v.color[3] = 0.5);
    Arc::new(ModelView::new(Arc::new(model)))
}
fn shadow_projection() -> Mat4 {
    Mat4::from_cols(
        glam::vec4(0.3, 0., 0., 0.),
        glam::vec4(0., 0.3, 0., 0.),
        glam::vec4(0., 0.1, 0., 0.),
        glam::vec4(-0.5, 0., 0.5, 1.),
    )
}
#[test]
#[ignore = "requires GPU"]
fn ground_shadow_masks_use_alpha_and_contact_falloff_without_reuploading() {
    use crate::model_shadow::{Cast, Contact, GroundShadow};
    let mut gpu = Capture::new();
    let rect = egui::Rect::from_min_max(egui::pos2(32., 32.), egui::pos2(224., 224.));
    let camera = Mat4::from_translation(Vec3::new(5., 0., 0.));
    let point = |x: usize, y: usize| (y * 256 + x) * 4;
    let opaque = shadow_fixture(crate::model_asset::AlphaMode::Opaque);
    let request = GroundShadow {
        cast: Some(Cast {
            matrix: shadow_projection(),
            height: glam::Vec4::Z + glam::Vec4::W,
            strength: 0.5,
        }),
        contact: None,
    };
    let format = gpu.format;
    let shape = |view: &Arc<ModelView>, request| {
        ModelView::paint_shadowed_group(
            rect,
            vec![(
                view.clone(),
                camera,
                crate::model_light::Light::default(),
                None,
                request,
            )],
            format,
            None,
        )
    };
    let cast = shape(&opaque, request);
    let pixels = gpu.frame_shape(rect, cast.clone());
    assert!(opaque.error().is_none(), "{:?}", opaque.error());
    let p = point(80, 140);
    assert!(
        pixels[p + 2] < 70 && pixels[p + 2] > 30,
        "{:?}",
        &pixels[p..p + 4]
    );
    assert_eq!(&pixels[point(150, 140)..point(150, 140) + 3], &[20, 40, 80]);
    assert_eq!(pixels, gpu.frame_shape(rect, cast));
    assert_eq!(opaque.geometry_uploads(), 1);
    assert_eq!(opaque.texture_uploads(), 1);
    assert_eq!(opaque.shadow_allocations(), 1);
    let blend = shadow_fixture(crate::model_asset::AlphaMode::Blend);
    let translucent = gpu.frame_shape(rect, shape(&blend, request));
    assert!(translucent[p + 2] > pixels[p + 2]);
    assert!(translucent[p + 2] < 80);
    let below = GroundShadow {
        cast: Some(Cast {
            height: glam::Vec4::Z - glam::Vec4::W,
            ..request.cast.unwrap()
        }),
        contact: None,
    };
    let empty = gpu.frame_shape(rect, shape(&opaque, below));
    assert_eq!(&empty[p..p + 3], &[20, 40, 80]);
    let matrix = Mat4::from_cols(
        glam::vec4(0.3, 0., 0., 0.),
        glam::Vec4::ZERO,
        glam::vec4(0., 0.3, 0., 0.),
        glam::vec4(-0.5, 0., 0.5, 1.),
    );
    let contact = GroundShadow {
        cast: None,
        contact: Some(Contact {
            matrix,
            strength: 0.8,
        }),
    };
    let soft = gpu.frame_shape(rect, shape(&opaque, contact));
    assert!(soft[point(80, 128) + 2] < soft[point(102, 128) + 2]);
    assert!(soft[point(102, 128) + 2] < 80);
    assert_eq!(&soft[point(115, 150)..point(115, 150) + 3], &[20, 40, 80]);
    image::save_buffer(
        std::env::temp_dir().join("omv_ground_shadow_contact.png"),
        &soft,
        256,
        256,
        image::ColorType::Rgba8,
    )
    .unwrap();
    image::save_buffer(
        std::env::temp_dir().join("omv_ground_shadow_cast.png"),
        &pixels,
        256,
        256,
        image::ColorType::Rgba8,
    )
    .unwrap();
    gpu.ppp = 2.;
    let rect = egui::Rect::from_min_max(egui::pos2(16., 16.), egui::pos2(112., 112.));
    for format in [
        wgpu::TextureFormat::Rgba8Unorm,
        wgpu::TextureFormat::Bgra8Unorm,
        wgpu::TextureFormat::Rgba8UnormSrgb,
        wgpu::TextureFormat::Bgra8UnormSrgb,
    ] {
        gpu.change_format(format);
        let shape = ModelView::paint_shadowed_group(
            rect,
            vec![(
                opaque.clone(),
                camera,
                crate::model_light::Light::default(),
                None,
                request,
            )],
            format,
            None,
        );
        let frame = gpu.frame_shape(rect, shape);
        assert!(opaque.error().is_none());
        assert!(frame[p + 2] < frame[point(150, 140) + 2]);
        assert_eq!(opaque.shadow_allocations(), 1);
        assert_eq!(opaque.geometry_uploads(), 1);
    }
}

#[test]
#[ignore = "requires GPU"]
fn ground_shadow_cutouts_preserve_holes_and_overlapping_triangles_do_not_stack() {
    use crate::model_shadow::{Cast, GroundShadow};
    let (mut json, bytes) = crate::model_texture::fixture();
    json["nodes"] = serde_json::json!([{"mesh":0}]);
    json["scenes"][0]["nodes"] = serde_json::json!([0]);
    json["materials"][0]["alphaMode"] = serde_json::json!("MASK");
    let packed = crate::model_asset::tests::glb(json, bytes);
    let make = |duplicate: bool| {
        let mut model = crate::model_asset::load_bytes(&packed, None).unwrap();
        for image in model.images.values_mut() {
            for pixel in Arc::make_mut(&mut image.rgba).as_chunks_mut::<8>().0 {
                pixel[3] = 0;
                pixel[7] = 255;
            }
        }
        if duplicate {
            model.meshes[0][0].indices.extend_from_slice(&[0, 1, 2]);
        }
        Arc::new(ModelView::new(Arc::new(model)))
    };
    let single = make(false);
    let duplicate = make(true);
    let mut gpu = Capture::new();
    let rect = egui::Rect::from_min_max(egui::pos2(32., 32.), egui::pos2(224., 224.));
    let format = gpu.format;
    let shadow = GroundShadow {
        cast: Some(Cast {
            matrix: shadow_projection(),
            height: glam::Vec4::Z + glam::Vec4::W,
            strength: 0.6,
        }),
        contact: None,
    };
    let shape = |view: &Arc<ModelView>| {
        ModelView::paint_shadowed_group(
            rect,
            vec![(
                view.clone(),
                Mat4::from_translation(Vec3::new(5., 0., 0.)),
                crate::model_light::Light::default(),
                None,
                shadow,
            )],
            format,
            None,
        )
    };
    let a = gpu.frame_shape(rect, shape(&single));
    let b = gpu.frame_shape(rect, shape(&duplicate));
    assert!(single.error().is_none(), "{:?}", single.error());
    assert_eq!(a, b);
    let hole = (145 * 256 + 70) * 4;
    let kept = (145 * 256 + 90) * 4;
    assert_eq!(&a[hole..hole + 3], &[20, 40, 80]);
    assert!(a[kept + 2] < 65);
    assert_eq!(single.texture_uploads(), 2);
    image::save_buffer(
        std::env::temp_dir().join("omv_ground_shadow_cutout.png"),
        &a,
        256,
        256,
        image::ColorType::Rgba8,
    )
    .unwrap();
}

#[test]
#[ignore = "requires GPU"]
fn ground_shadows_respect_map_depth_models_and_group_order() {
    use crate::model_shadow::{Cast, GroundShadow};
    use crate::model_surface::Occluder;
    let mut gpu = Capture::new();
    let rect = egui::Rect::from_min_max(egui::pos2(32., 32.), egui::pos2(224., 224.));
    let format = gpu.format;
    let a = shadow_fixture(crate::model_asset::AlphaMode::Opaque);
    let b = shadow_fixture(crate::model_asset::AlphaMode::Opaque);
    let shadow = GroundShadow {
        cast: Some(Cast {
            matrix: shadow_projection(),
            height: glam::Vec4::Z + glam::Vec4::W,
            strength: 0.6,
        }),
        contact: None,
    };
    let draw = (
        a.clone(),
        Mat4::from_translation(Vec3::new(5., 0., 0.)),
        crate::model_light::Light::default(),
        None,
        shadow,
    );
    let point = (140 * 256 + 80) * 4;
    let surface = |z| {
        Arc::new(Occluder {
            vertices: vec![
                [-1., -1., z, 1.],
                [1., -1., z, 1.],
                [-1., 1., z, 1.],
                [1., 1., z, 1.],
            ],
            indices: vec![0, 1, 2, 1, 3, 2],
        })
    };
    let foreground = surface(0.2);
    let behind = surface(0.7);
    let hidden = gpu.frame_shape(
        rect,
        ModelView::paint_shadowed_group(rect, vec![draw.clone()], format, Some(foreground)),
    );
    assert_eq!(&hidden[point..point + 3], &[20, 40, 80]);
    let visible = gpu.frame_shape(
        rect,
        ModelView::paint_shadowed_group(rect, vec![draw.clone()], format, Some(behind.clone())),
    );
    assert!(visible[point + 2] < 65);
    assert_eq!(
        visible,
        gpu.frame_shape(
            rect,
            ModelView::paint_shadowed_group(rect, vec![draw.clone()], format, Some(behind.clone()))
        )
    );
    assert_eq!(a.surface_uploads(), 2);
    let front = (
        b.clone(),
        shadow_projection(),
        crate::model_light::Light::default(),
        None,
        GroundShadow::default(),
    );
    let group = gpu.frame_shape(
        rect,
        ModelView::paint_shadowed_group(
            rect,
            vec![draw.clone(), front.clone()],
            format,
            Some(behind.clone()),
        ),
    );
    assert!(group[point] > 240);
    let reversed = gpu.frame_shape(
        rect,
        ModelView::paint_shadowed_group(rect, vec![front, draw], format, Some(behind)),
    );
    assert_eq!(group, reversed);
    assert_eq!(a.geometry_uploads(), 1);
    assert_eq!(a.shadow_allocations(), 1);
}

#[test]
#[ignore = "requires GPU"]
fn ground_shadow_requests_preflight_before_animation_and_recover_with_cached_resources() {
    use crate::model_shadow::{Cast, GroundShadow};
    let (json, bin, model) = animated_view_fixture();
    let a = Arc::new(ModelView::new(model));
    let b = shadow_fixture(crate::model_asset::AlphaMode::Opaque);
    let mut gpu = Capture::new();
    let rect = egui::Rect::from_min_max(egui::pos2(32., 32.), egui::pos2(224., 224.));
    let camera = Mat4::from_translation(Vec3::new(5., 0., 0.));
    let shadow = GroundShadow {
        cast: Some(Cast {
            matrix: shadow_projection(),
            height: glam::Vec4::Z + glam::Vec4::W,
            strength: 0.6,
        }),
        contact: None,
    };
    let shape = |format, time, other| {
        ModelView::paint_shadowed_group(
            rect,
            vec![
                (
                    a.clone(),
                    camera,
                    crate::model_light::Light::default(),
                    Some(AnimationRequest { clip: 0, time }),
                    shadow,
                ),
                (
                    b.clone(),
                    camera,
                    crate::model_light::Light::default(),
                    None,
                    other,
                ),
            ],
            format,
            None,
        )
    };
    let baseline = gpu.frame_shape(rect, shape(gpu.format, 0., GroundShadow::default()));
    assert!(a.error().is_none());
    assert_eq!(a.geometry_updates(), 0);
    let bad = GroundShadow {
        cast: Some(Cast {
            strength: f32::NAN,
            ..shadow.cast.unwrap()
        }),
        contact: None,
    };
    let pixels = gpu.frame_shape(rect, shape(gpu.format, 1., bad));
    assert!(a.error().is_some() && b.error().is_some());
    assert_eq!(a.geometry_updates(), 0);
    assert_eq!(
        &pixels[(140 * 256 + 80) * 4..(140 * 256 + 80) * 4 + 3],
        &[20, 40, 80]
    );
    assert_eq!(
        baseline,
        gpu.frame_shape(rect, shape(gpu.format, 0., GroundShadow::default()))
    );
    let later = gpu.frame_shape(rect, shape(gpu.format, 1., GroundShadow::default()));
    assert_ne!(later, baseline);
    let baked = Arc::new(ModelView::new(Arc::new(
        crate::model_render::pose_tests::baked_model(&json, &bin, 1.),
    )));
    let expected = gpu.frame_shape(
        rect,
        ModelView::paint_shadowed_group(
            rect,
            vec![(
                baked,
                camera,
                crate::model_light::Light::default(),
                None,
                shadow,
            )],
            gpu.format,
            None,
        ),
    );
    assert!(later
        .iter()
        .zip(&expected)
        .all(|(a, b)| a.abs_diff(*b) <= 1));
    assert_eq!(a.geometry_uploads(), 1);
    assert_eq!(a.texture_uploads(), 3);
    assert_eq!(a.shadow_allocations(), 1);
    let smaller = egui::Rect::from_min_max(egui::pos2(32., 32.), egui::pos2(208., 224.));
    let shape = ModelView::paint_shadowed_group(
        smaller,
        vec![(
            a.clone(),
            camera,
            crate::model_light::Light::default(),
            Some(AnimationRequest { clip: 0, time: 1. }),
            shadow,
        )],
        gpu.format,
        None,
    );
    gpu.frame_shape(smaller, shape);
    assert_eq!(a.shadow_allocations(), 2);
    assert_eq!(a.geometry_uploads(), 1);
}
