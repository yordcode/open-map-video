#[test]
fn surface_queries_follow_rigid_pose_before_a_gpu_frame() {
    use crate::model_surface_query::Query;
    let (json, bin, model) = animated_view_fixture();
    let view = ModelView::new(model);
    let camera =
        crate::model_render::view_projection(Vec3::new(0., 0., 4.), Vec3::ZERO, 1., 0.1, 10.)
            .unwrap();
    let query = Query {
        ndc: [0., 0.],
        size: [192, 192],
    };
    assert!(view.pick_surface(camera, query, None).is_err());
    let hit = view
        .pick_surface(camera, query, Some(AnimationRequest { clip: 0, time: 0. }))
        .unwrap()
        .unwrap();
    let later = view
        .surface_point(&hit.anchor, Some(AnimationRequest { clip: 0, time: 1. }))
        .unwrap();
    let baked = crate::model_render::pose_tests::baked_model(&json, &bin, 1.);
    let expected =
        crate::model_surface_query::sample(&baked, &baked.instances, &hit.anchor).unwrap();
    assert!((later.position - expected.position).length() < 1e-8);
    assert!((later.normal - expected.normal).length() < 1e-8);
    assert_eq!(view.geometry_uploads(), 0);
    assert_eq!(view.target_allocations(), 0);
}
fn surface_view(mask: bool, repeat: f32, min: gltf::texture::MinFilter) -> Arc<ModelView> {
    let (mut json, bytes) = crate::model_texture::fixture();
    json["nodes"] = serde_json::json!([{"mesh":0}]);
    json["scenes"][0]["nodes"] = serde_json::json!([0]);
    let mut model =
        crate::model_asset::load_bytes(&crate::model_asset::tests::glb(json, bytes), None).unwrap();
    model.meshes[0][0].alpha = if mask {
        crate::model_asset::AlphaMode::Mask { cutoff: 0.5 }
    } else {
        crate::model_asset::AlphaMode::Opaque
    };
    for v in &mut model.meshes[0][0].vertices {
        v.color = [1.; 4];
        v.uv[0] *= repeat;
        v.uv[1] *= repeat;
    }
    for image in model.images.values_mut() {
        for (index, pixel) in Arc::make_mut(&mut image.rgba)
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .enumerate()
        {
            *pixel = [0, 255, 0, if index % 2 == 0 { 0 } else { 255 }];
        }
    }
    let texture = model.textures.get_mut(&0).unwrap();
    texture.wrap_s = gltf::texture::WrappingMode::Repeat;
    texture.wrap_t = gltf::texture::WrappingMode::Repeat;
    texture.min = min;
    Arc::new(ModelView::new(Arc::new(model)))
}
#[test]
#[ignore = "requires GPU"]
fn surface_minification_hits_match_base_and_mipmapped_gpu_coverage() {
    use crate::model_surface_query::Query;
    use gltf::texture::MinFilter;
    let mut gpu = Capture::new();
    let rect = egui::Rect::from_min_max(egui::pos2(32., 32.), egui::pos2(224., 224.));
    let camera =
        crate::model_render::view_projection(Vec3::new(0., 0., 4.), Vec3::ZERO, 1., 0.1, 10.)
            .unwrap();
    let geometric = surface_view(false, 256., MinFilter::Nearest);
    for filter in [
        MinFilter::Nearest,
        MinFilter::Linear,
        MinFilter::NearestMipmapNearest,
        MinFilter::LinearMipmapNearest,
        MinFilter::NearestMipmapLinear,
        MinFilter::LinearMipmapLinear,
    ] {
        let view = surface_view(true, 256., filter);
        let pixels = gpu.frame(&view, rect, camera);
        let mut misses = 0;
        let mut holes = 0;
        let mut covered = 0;
        for y in (80..180).step_by(7) {
            for x in (64..114).step_by(7) {
                let query = Query {
                    ndc: [
                        (x as f64 + 0.5 - 32.) / 96. - 1.,
                        1. - (y as f64 + 0.5 - 32.) / 96.,
                    ],
                    size: [192, 192],
                };
                let Some(interior) = geometric.pick_surface(camera, query, None).unwrap() else {
                    continue;
                };
                if interior.anchor.weights.iter().any(|w| *w < 0.05) {
                    continue;
                }
                let hit = view.pick_surface(camera, query, None).unwrap().is_some();
                let gpu_hit = pixels[(y * 256 + x) * 4 + 1] > 200;
                if hit != gpu_hit {
                    misses += 1;
                }
                if gpu_hit {
                    covered += 1;
                } else {
                    holes += 1;
                }
            }
        }
        assert!(covered > 5);
        if matches!(filter, MinFilter::Nearest | MinFilter::Linear) {
            assert!(
                holes > 5,
                "non-mipmap filtering must retain original alpha holes"
            );
        } else {
            assert_eq!(holes, 0);
        }
        assert!(
            misses <= 1,
            "{filter:?} disagreed at {misses} interior pixels"
        );
        assert_eq!(view.geometry_uploads(), 1);
        assert_eq!(view.texture_uploads(), 2);
        image::save_buffer(
            std::env::temp_dir().join(format!("omv_surface_filter_{filter:?}.png")),
            &pixels,
            256,
            256,
            image::ColorType::Rgba8,
        )
        .unwrap();
    }
}

#[test]
#[ignore = "requires GPU"]
fn surface_geometric_hits_match_gpu_clipping_faces_and_reflections() {
    use crate::model_surface_query::Query;
    let mut gpu = Capture::new();
    let rect = egui::Rect::from_min_max(egui::pos2(32., 32.), egui::pos2(224., 224.));
    for (near, mirror_node, mirror_camera, back, double) in [
        (false, false, false, false, false),
        (true, false, false, false, false),
        (false, true, false, false, false),
        (false, false, true, false, false),
        (false, false, false, true, false),
        (false, false, false, true, true),
    ] {
        let mut view = surface_view(false, 1., gltf::texture::MinFilter::Nearest);
        let model = Arc::get_mut(&mut Arc::get_mut(&mut view).unwrap().model).unwrap();
        model.meshes[0][0].double_sided = double;
        if near {
            model.meshes[0][0].vertices[2].position[2] = 5.;
            model.bounds[1].z = 5.;
        }
        if mirror_node {
            model.instances[0].world = Mat4::from_scale(Vec3::new(-1., 1., 1.));
        }
        let mut camera = crate::model_render::view_projection(
            Vec3::new(0., 0., if back { -4. } else { 4. }),
            Vec3::ZERO,
            1.,
            0.1,
            10.,
        )
        .unwrap();
        if mirror_camera {
            camera *= Mat4::from_scale(Vec3::new(-1., 1., 1.));
        }
        let pixels = gpu.frame(&view, rect, camera);
        let mut misses = 0;
        let mut visible = 0;
        for y in (48..211).step_by(9) {
            for x in (40..114).step_by(9) {
                let query = Query {
                    ndc: [
                        (x as f64 + 0.5 - 32.) / 96. - 1.,
                        1. - (y as f64 + 0.5 - 32.) / 96.,
                    ],
                    size: [192, 192],
                };
                let hit = view.pick_surface(camera, query, None).unwrap();
                if hit.is_some_and(|hit| hit.anchor.weights.iter().any(|w| *w < 0.02)) {
                    continue;
                }
                let painted = pixels[(y * 256 + x) * 4 + 1] > 200;
                if painted {
                    visible += 1;
                }
                if hit.is_some() != painted {
                    misses += 1;
                }
            }
        }
        if (back && !double) || mirror_camera {
            assert_eq!(visible, 0);
        } else {
            assert!(visible > 5);
        }
        assert!(
            misses <= 2,
            "surface facing/clip mismatch: {near}/{mirror_node}/{mirror_camera}/{back}/{double}: {misses}"
        );
        assert_eq!(view.geometry_uploads(), 1);
    }
}
