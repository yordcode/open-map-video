fn animated_view_fixture() -> (serde_json::Value, Vec<u8>, Arc<Model>) {
    let (json, bin) = crate::model_render::pose_tests::source();
    let model = Arc::new(
        crate::model_asset::load_animated_bytes(
            &crate::model_asset::tests::glb(json.clone(), bin.clone()),
            None,
        )
        .unwrap(),
    );
    (json, bin, model)
}
fn animated_shape(
    view: &Arc<ModelView>,
    rect: egui::Rect,
    camera: Mat4,
    format: wgpu::TextureFormat,
    time: f64,
) -> egui::Shape {
    ModelView::paint_animated_lit_group_with_surface(
        rect,
        vec![(
            view.clone(),
            camera,
            crate::model_light::Light::default(),
            Some(AnimationRequest { clip: 0, time }),
        )],
        format,
        None,
    )
}
#[test]
fn animation_bounds_and_metadata_do_not_require_a_gpu_frame() {
    let (_, _, model) = animated_view_fixture();
    let expected = model.animated_pose(0, 1.).unwrap().bounds;
    let view = ModelView::new(model);
    assert_eq!(view.animation_clips().unwrap().len(), 1);
    assert_eq!(
        view.sampled_bounds(Some(AnimationRequest { clip: 0, time: 1. }))
            .unwrap(),
        expected
    );
    assert!(view.sampled_bounds(None).is_err());
    assert!(
        view.sampled_bounds(Some(AnimationRequest { clip: 10, time: 0. }))
            .is_err()
    );
    assert_eq!(view.geometry_uploads(), 0);
}
#[test]
#[ignore = "requires GPU"]
fn animated_callback_snapshots_match_static_frames_and_keep_resources() {
    let (json, bin, model) = animated_view_fixture();
    let view = Arc::new(ModelView::new(model));
    let mut gpu = Capture::new();
    let rect = egui::Rect::from_min_max(egui::pos2(32., 32.), egui::pos2(224., 224.));
    let camera =
        crate::model_render::view_projection(Vec3::new(0., 0., 4.), Vec3::ZERO, 1., 0.1, 10.)
            .unwrap();
    let first = animated_shape(&view, rect, camera, gpu.format, 0.);
    let later = animated_shape(&view, rect, camera, gpu.format, 1.);
    let a = gpu.frame_shape(rect, first.clone());
    let b = gpu.frame_shape(rect, later);
    assert!(a.iter().zip(&b).filter(|(a, b)| a != b).count() > 100);
    assert!(view.error().is_none());
    assert_eq!(a, gpu.frame_shape(rect, first));
    for (time, actual) in [(0., a), (1., b.clone())] {
        let baked = Arc::new(ModelView::new(Arc::new(
            crate::model_render::pose_tests::baked_model(&json, &bin, time),
        )));
        let expected = gpu.frame(&baked, rect, camera);
        let error: u64 = actual
            .iter()
            .zip(expected)
            .map(|(a, b)| a.abs_diff(b) as u64)
            .sum();
        assert!((error as f64) / (actual.len() as f64) < 0.25);
    }
    assert_eq!(view.geometry_uploads(), 1);
    assert_eq!(view.texture_uploads(), 3);
    assert_eq!(view.target_allocations(), 1);
    assert_eq!(view.geometry_updates(), 2);
    let small = egui::Rect::from_min_max(egui::pos2(48., 48.), egui::pos2(208., 208.));
    let shape = animated_shape(&view, small, camera, gpu.format, 0.5);
    let resized = gpu.frame_shape(small, shape);
    assert!(view.error().is_none());
    assert_eq!(view.geometry_uploads(), 1);
    assert_eq!(view.target_allocations(), 2);
    assert_eq!(view.geometry_updates(), 3);
    gpu.change_format(wgpu::TextureFormat::Rgba8UnormSrgb);
    let shape = animated_shape(&view, small, camera, gpu.format, 0.5);
    let srgb = gpu.frame_shape(small, shape);
    assert!(resized.iter().zip(&srgb).all(|(a, b)| a.abs_diff(*b) <= 2));
    assert_eq!(view.geometry_uploads(), 1);
    assert_eq!(view.geometry_updates(), 3);
    for format in [
        wgpu::TextureFormat::Bgra8Unorm,
        wgpu::TextureFormat::Bgra8UnormSrgb,
    ] {
        gpu.change_format(format);
        let shape = animated_shape(&view, small, camera, gpu.format, 0.5);
        let native = gpu.frame_shape(small, shape);
        assert!(
            resized
                .iter()
                .zip(&native)
                .all(|(a, b)| a.abs_diff(*b) <= 2)
        );
        assert_eq!(view.geometry_uploads(), 1);
        assert_eq!(view.geometry_updates(), 3);
        assert_eq!(view.texture_uploads(), 3);
    }
    gpu.ppp = 2.;
    gpu.ctx.set_pixels_per_point(2.);
    let logical = egui::Rect::from_min_max(small.min / 2., small.max / 2.);
    let shape = animated_shape(&view, logical, camera, gpu.format, 0.5);
    let hidpi = gpu.frame_shape(logical, shape);
    assert!(resized.iter().zip(&hidpi).all(|(a, b)| a.abs_diff(*b) <= 2));
    assert_eq!(view.target_allocations(), 2);
    assert_eq!(view.geometry_updates(), 3);
    let changed_camera =
        crate::model_render::view_projection(Vec3::new(1., 0.5, 4.), Vec3::ZERO, 1., 0.1, 10.)
            .unwrap();
    let shape = animated_shape(&view, logical, changed_camera, gpu.format, 0.5);
    let moved = gpu.frame_shape(logical, shape);
    assert!(hidpi.iter().zip(&moved).filter(|(a, b)| a != b).count() > 100);
    assert_eq!(view.geometry_updates(), 3);
    image::save_buffer(
        std::env::temp_dir().join("omv_animated_callback.png"),
        &b,
        256,
        256,
        image::ColorType::Rgba8,
    )
    .unwrap();
}
#[test]
fn repeated_animation_bounds_share_one_bounded_pose_sample() {
    let (_, _, model) = animated_view_fixture();
    let view = ModelView::new(model);
    let request = Some(AnimationRequest { clip: 0, time: 0.5 });
    let first = view.pose(request).unwrap().unwrap();
    let second = view.pose(request).unwrap().unwrap();
    assert!(Arc::ptr_eq(&first, &second));
    let other = view
        .pose(Some(AnimationRequest { clip: 0, time: 1. }))
        .unwrap()
        .unwrap();
    assert!(!Arc::ptr_eq(&first, &other));
    assert_eq!(first.bounds, view.sampled_bounds(request).unwrap());
}
#[test]
#[ignore = "requires GPU"]
fn animated_callback_bad_groups_do_not_advance_any_view_and_recover() {
    let (json, mut bin, model) = animated_view_fixture();
    let mut json = json;
    json["animations"][0]["samplers"][2]["interpolation"] = serde_json::json!("LINEAR");
    let output = json["animations"][0]["samplers"][2]["output"]
        .as_u64()
        .unwrap() as usize;
    let view = json["accessors"][output]["bufferView"].as_u64().unwrap() as usize;
    let offset = json["bufferViews"][view]["byteOffset"].as_u64().unwrap() as usize;
    bin[offset + 12..offset + 16].copy_from_slice(&(-1f32).to_le_bytes());
    let singular = Arc::new(
        crate::model_asset::load_animated_bytes(&crate::model_asset::tests::glb(json, bin), None)
            .unwrap(),
    );
    let a = Arc::new(ModelView::new(model));
    let b = Arc::new(ModelView::new(singular));
    let mut gpu = Capture::new();
    let rect = egui::Rect::from_min_max(egui::pos2(32., 32.), egui::pos2(224., 224.));
    let camera =
        crate::model_render::view_projection(Vec3::new(0., 0., 4.), Vec3::ZERO, 1., 0.1, 10.)
            .unwrap();
    let shape = |format, request_a, request_b| {
        ModelView::paint_animated_lit_group_with_surface(
            rect,
            vec![
                (
                    a.clone(),
                    camera,
                    crate::model_light::Light::default(),
                    request_a,
                ),
                (
                    b.clone(),
                    camera * Mat4::from_translation(Vec3::Z * -0.5),
                    crate::model_light::Light::default(),
                    request_b,
                ),
            ],
            format,
            None,
        )
    };
    let zero = Some(AnimationRequest { clip: 0, time: 0. });
    let good = gpu.frame_shape(rect, shape(gpu.format, zero, zero));
    let at = (150 * 256 + 100) * 4;
    assert_ne!(&good[at..at + 3], &[20, 40, 80]);
    for bad in [
        None,
        Some(AnimationRequest { clip: 10, time: 0. }),
        Some(AnimationRequest {
            clip: 0,
            time: f64::NAN,
        }),
        Some(AnimationRequest { clip: 0, time: 0.5 }),
    ] {
        let pixels = gpu.frame_shape(
            rect,
            shape(
                gpu.format,
                Some(AnimationRequest { clip: 0, time: 1. }),
                bad,
            ),
        );
        assert!(a.error().is_some() && b.error().is_some());
        assert_eq!(&pixels[at..at + 3], &[20, 40, 80]);
        assert_eq!(a.geometry_updates(), 0);
        assert_eq!(b.geometry_updates(), 0);
        assert_eq!(good, gpu.frame_shape(rect, shape(gpu.format, zero, zero)));
        assert!(a.error().is_none() && b.error().is_none());
        assert_eq!((a.geometry_uploads(), b.geometry_uploads()), (1, 1));
        assert_eq!((a.texture_uploads(), b.texture_uploads()), (3, 3));
    }
}
#[test]
#[ignore = "requires GPU"]
fn static_and_animated_callback_requests_cannot_silently_change_modes() {
    let (json, bin, model) = animated_view_fixture();
    let animated = Arc::new(ModelView::new(model));
    let static_view = Arc::new(ModelView::new(Arc::new(
        crate::model_render::pose_tests::baked_model(&json, &bin, 0.),
    )));
    let mut gpu = Capture::new();
    let rect = egui::Rect::from_min_max(egui::pos2(32., 32.), egui::pos2(224., 224.));
    let camera =
        crate::model_render::view_projection(Vec3::new(0., 0., 4.), Vec3::ZERO, 1., 0.1, 10.)
            .unwrap();
    let good = gpu.frame(&static_view, rect, camera);
    let _ = gpu.frame_shape(
        rect,
        animated_shape(&static_view, rect, camera, gpu.format, 0.),
    );
    assert!(static_view.error().unwrap().contains("Static model"));
    assert_eq!(good, gpu.frame(&static_view, rect, camera));
    assert_eq!(static_view.geometry_uploads(), 1);
    let shape = animated_shape(&animated, rect, camera, gpu.format, 0.);
    let good = gpu.frame_shape(rect, shape.clone());
    let _ = gpu.frame(&animated, rect, camera);
    assert!(animated.error().unwrap().contains("explicit clip/time"));
    assert_eq!(good, gpu.frame_shape(rect, shape));
    assert_eq!(animated.geometry_uploads(), 1);
}
