use crate::model_canvas::ContentDraw;
fn panel_frame(color: [u8; 4], size: [u32; 2]) -> Arc<crate::model_panel::Frame> {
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
}
#[test]
#[ignore = "requires GPU"]
fn panel_images_update_opacity_and_size_without_replacing_geometry() {
    let parent = surface_view(false, 1., gltf::texture::MinFilter::Nearest);
    let panel = Arc::new(ModelView::new_panel(false).unwrap());
    let mut gpu = Capture::new();
    let rect = egui::Rect::from_min_max(egui::pos2(32., 32.), egui::pos2(224., 224.));
    let camera =
        crate::model_render::view_projection(Vec3::new(0., 0., 4.), Vec3::ZERO, 1., 0.1, 10.)
            .unwrap();
    let panel_camera = camera * Mat4::from_translation(Vec3::new(-0.8, 0., 0.5));
    let shape = |format, frame, opacity| {
        ModelView::paint_content_group(
            rect,
            vec![
                ContentDraw {
                    view: parent.clone(),
                    camera: camera * Mat4::from_translation(Vec3::new(5., 0., 0.)),
                    light: Default::default(),
                    animation: None,
                    shadow: Default::default(),
                    image: None,
                    vector: None,
                    opacity: 1.,
                },
                ContentDraw {
                    view: panel.clone(),
                    camera: panel_camera,
                    light: Default::default(),
                    animation: None,
                    shadow: Default::default(),
                    image: Some(frame),
                    vector: None,
                    opacity,
                },
            ],
            format,
            None,
        )
    };
    let red = panel_frame([255, 0, 0, 255], [2, 2]);
    let first_shape = shape(gpu.format, red.clone(), 1.);
    let first = gpu.frame_shape(rect, first_shape.clone());
    assert!(panel.error().is_none(), "{:?}", panel.error());
    let p = (150 * 256 + 80) * 4;
    assert!(first[p] > 240 && first[p + 1] < 5);
    assert_eq!(panel.image_updates(), 1);
    assert_eq!(panel.content_allocations(), 1);
    assert_eq!(first, gpu.frame_shape(rect, first_shape));
    assert_eq!(panel.image_updates(), 1);
    let half = gpu.frame_shape(rect, shape(gpu.format, red, 0.5));
    assert!(half[p] < first[p] && half[p] > 80);
    assert_eq!(panel.image_updates(), 1);
    let blue = panel_frame([0, 0, 255, 255], [2, 2]);
    let changed = gpu.frame_shape(rect, shape(gpu.format, blue, 1.));
    assert!(changed[p + 2] > 240 && changed[p] < 5);
    assert_eq!(panel.image_updates(), 2);
    assert_eq!(panel.content_allocations(), 1);
    assert_eq!(panel.geometry_uploads(), 1);
    let green = panel_frame([0, 255, 0, 255], [4, 2]);
    let resized = gpu.frame_shape(rect, shape(gpu.format, green, 1.));
    assert!(resized[p + 1] > 240);
    assert_eq!(panel.content_allocations(), 2);
    assert_eq!(panel.geometry_uploads(), 1);
    assert_eq!(panel.target_allocations(), 1);
    let narrow = panel_frame([255, 255, 0, 255], [4096, 1]);
    let full = gpu.frame_shape(rect, shape(gpu.format, narrow, 1.));
    assert!(full[p] > 240 && full[p + 1] > 240 && full[p + 2] < 5);
    assert_eq!(panel.geometry_uploads(), 1);
    assert_eq!(panel.content_allocations(), 3);
    image::save_buffer(
        std::env::temp_dir().join("omv_attachment_panel.png"),
        &resized,
        256,
        256,
        image::ColorType::Rgba8,
    )
    .unwrap();
}

fn content_model(view: &Arc<ModelView>, camera: Mat4) -> ContentDraw {
    ContentDraw {
        view: view.clone(),
        camera,
        light: Default::default(),
        animation: None,
        shadow: Default::default(),
        image: None,
        vector: None,
        opacity: 1.,
    }
}
fn content_panel(
    view: &Arc<ModelView>,
    camera: Mat4,
    image: Arc<crate::model_panel::Frame>,
    opacity: f32,
) -> ContentDraw {
    ContentDraw {
        view: view.clone(),
        camera,
        light: Default::default(),
        animation: None,
        shadow: Default::default(),
        image: Some(image),
        vector: None,
        opacity,
    }
}
#[test]
#[ignore = "requires GPU"]
fn content_panels_share_opaque_map_and_transparent_model_depth() {
    let destination = surface_view(false, 1., gltf::texture::MinFilter::Nearest);
    let mut parent = surface_view(false, 1., gltf::texture::MinFilter::Nearest);
    let model = Arc::get_mut(&mut Arc::get_mut(&mut parent).unwrap().model).unwrap();
    model.meshes[0][0].alpha = crate::model_asset::AlphaMode::Blend;
    for v in &mut model.meshes[0][0].vertices {
        v.color[3] = 0.5;
    }
    for image in model.images.values_mut() {
        for pixel in Arc::make_mut(&mut image.rgba).as_chunks_mut::<4>().0 {
            pixel[3] = 255;
        }
    }
    let panel = Arc::new(ModelView::new_panel(false).unwrap());
    let red = panel_frame([255, 0, 0, 255], [2, 2]);
    let mut gpu = Capture::new();
    let rect = egui::Rect::from_min_max(egui::pos2(32., 32.), egui::pos2(224., 224.));
    let camera =
        crate::model_render::view_projection(Vec3::new(0., 0., 4.), Vec3::ZERO, 1., 0.1, 10.)
            .unwrap();
    let offscreen = camera * Mat4::from_translation(Vec3::new(5., 0., 0.));
    let source = camera * Mat4::from_translation(Vec3::new(-0.8, 0., 0.));
    let at = (150 * 256 + 80) * 4;
    let group = |format, z, reverse, surface| {
        let mut draws = vec![content_model(&destination, offscreen)];
        let a = content_model(&parent, source);
        let b = content_panel(
            &panel,
            camera * Mat4::from_translation(Vec3::new(-0.8, 0., z)),
            red.clone(),
            0.5,
        );
        if reverse {
            draws.extend([b, a]);
        } else {
            draws.extend([a, b]);
        }
        ModelView::paint_content_group(rect, draws, format, surface)
    };
    let front = gpu.frame_shape(rect, group(gpu.format, 0.5, false, None));
    assert!(front[at] > front[at + 1]);
    assert_eq!(
        front,
        gpu.frame_shape(rect, group(gpu.format, 0.5, true, None))
    );
    let back = gpu.frame_shape(rect, group(gpu.format, -0.5, false, None));
    assert!(back[at + 1] > back[at]);
    assert_eq!(
        back,
        gpu.frame_shape(rect, group(gpu.format, -0.5, true, None))
    );
    let surface = Arc::new(crate::model_surface::Occluder {
        vertices: vec![
            [-1., -1., 0.2, 1.],
            [1., -1., 0.2, 1.],
            [-1., 1., 0.2, 1.],
            [1., 1., 0.2, 1.],
        ],
        indices: vec![0, 1, 2, 1, 3, 2],
    });
    let hidden = gpu.frame_shape(rect, group(gpu.format, 0.5, false, Some(surface)));
    assert_eq!(&hidden[at..at + 3], &[20, 40, 80]);
    let opaque = surface_view(false, 1., gltf::texture::MinFilter::Nearest);
    for (z, expected) in [(-0.5, [0, 255, 0]), (0.5, [255, 0, 0])] {
        let pixels = gpu.frame_shape(
            rect,
            ModelView::paint_content_group(
                rect,
                vec![
                    content_model(&opaque, source),
                    content_panel(
                        &panel,
                        camera * Mat4::from_translation(Vec3::new(-0.8, 0., z)),
                        red.clone(),
                        1.,
                    ),
                ],
                gpu.format,
                None,
            ),
        );
        assert!(
            pixels[at..at + 3]
                .iter()
                .zip(expected)
                .all(|(a, b)| a.abs_diff(b) < 3)
        );
    }
    assert_eq!(panel.geometry_uploads(), 1);
    assert_eq!(panel.image_updates(), 1);
    assert_eq!(panel.content_allocations(), 1);
    image::save_buffer(
        std::env::temp_dir().join("omv_attachment_panel_blend.png"),
        &front,
        256,
        256,
        image::ColorType::Rgba8,
    )
    .unwrap();
}
#[test]
#[ignore = "requires GPU"]
fn panel_preflight_rejects_wrong_modes_and_recovers_without_advancing_a_parent() {
    let (_, _, model) = animated_view_fixture();
    let parent = Arc::new(ModelView::new(model));
    let panel = Arc::new(ModelView::new_panel(false).unwrap());
    let mut gpu = Capture::new();
    let rect = egui::Rect::from_min_max(egui::pos2(32., 32.), egui::pos2(224., 224.));
    let camera =
        crate::model_render::view_projection(Vec3::new(0., 0., 4.), Vec3::ZERO, 1., 0.1, 10.)
            .unwrap();
    let off = camera * Mat4::from_translation(Vec3::new(5., 0., 0.));
    let panel_camera = camera * Mat4::from_translation(Vec3::new(-0.8, 0., 0.));
    let red = panel_frame([255, 0, 0, 255], [2, 2]);
    let blue = panel_frame([0, 0, 255, 255], [2, 2]);
    let base = |time| ContentDraw {
        animation: Some(AnimationRequest { clip: 0, time }),
        ..content_model(&parent, off)
    };
    let good = gpu.frame_shape(
        rect,
        ModelView::paint_content_group(
            rect,
            vec![
                base(0.),
                content_panel(&panel, panel_camera, red.clone(), 1.),
            ],
            gpu.format,
            None,
        ),
    );
    for mode in 0..7 {
        let mut child = content_panel(&panel, panel_camera, blue.clone(), 1.);
        let mut first = base(1.);
        match mode {
            0 => child.image = None,
            1 => {
                child.image = Some(Arc::new(crate::model_panel::Frame {
                    size: [2, 2],
                    rgba: Arc::from([0u8; 3]),
                }))
            }
            2 => child.opacity = f32::NAN,
            3 => child.animation = Some(AnimationRequest { clip: 0, time: 0. }),
            4 => first.image = Some(red.clone()),
            5 => first.opacity = 0.5,
            _ => {
                first.camera = Mat4::ZERO;
                first.light.pbr = true;
            }
        };
        let frame = gpu.frame_shape(
            rect,
            ModelView::paint_content_group(rect, vec![first, child], gpu.format, None),
        );
        assert!(parent.error().is_some() && panel.error().is_some());
        assert_eq!(parent.geometry_updates(), 0);
        assert_eq!(panel.image_updates(), 1);
        let p = (150 * 256 + 80) * 4;
        assert_eq!(&frame[p..p + 3], &[20, 40, 80]);
        assert_eq!(
            good,
            gpu.frame_shape(
                rect,
                ModelView::paint_content_group(
                    rect,
                    vec![
                        base(0.),
                        content_panel(&panel, panel_camera, red.clone(), 1.)
                    ],
                    gpu.format,
                    None
                )
            )
        );
    }
    let recovered = gpu.frame_shape(
        rect,
        ModelView::paint_content_group(
            rect,
            vec![base(1.), content_panel(&panel, panel_camera, blue, 1.)],
            gpu.format,
            None,
        ),
    );
    assert!(parent.error().is_none() && panel.error().is_none());
    assert!(recovered[(150 * 256 + 80) * 4 + 2] > 240);
    assert_eq!(parent.geometry_uploads(), 1);
    assert_eq!(panel.geometry_uploads(), 1);
}
#[test]
#[ignore = "requires GPU"]
fn changed_panel_frame_follows_pending_uploads_after_a_failed_surface() {
    let parent = surface_view(false, 1., gltf::texture::MinFilter::Nearest);
    let panel = Arc::new(ModelView::new_panel(false).unwrap());
    let mut gpu = Capture::new();
    let rect = egui::Rect::from_min_max(egui::pos2(32., 32.), egui::pos2(224., 224.));
    let camera =
        crate::model_render::view_projection(Vec3::new(0., 0., 4.), Vec3::ZERO, 1., 0.1, 10.)
            .unwrap();
    let shape = |format, frame, surface| {
        ModelView::paint_content_group(
            rect,
            vec![
                content_model(
                    &parent,
                    camera * Mat4::from_translation(Vec3::new(5., 0., 0.)),
                ),
                content_panel(
                    &panel,
                    camera * Mat4::from_translation(Vec3::new(-0.8, 0., 0.)),
                    frame,
                    1.,
                ),
            ],
            format,
            surface,
        )
    };
    gpu.frame_shape(
        rect,
        shape(
            gpu.format,
            panel_frame([255, 0, 0, 255], [2, 2]),
            Some(Arc::new(crate::model_surface::Occluder {
                vertices: vec![],
                indices: vec![0, 1, 2],
            })),
        ),
    );
    assert!(panel.error().is_some());
    assert_eq!(panel.texture_uploads(), 0);
    let pixels = gpu.frame_shape(
        rect,
        shape(gpu.format, panel_frame([0, 255, 0, 255], [2, 2]), None),
    );
    assert!(panel.error().is_none());
    let p = (150 * 256 + 80) * 4;
    assert!(pixels[p + 1] > 240 && pixels[p] < 5);
    assert_eq!(panel.texture_uploads(), 3);
    assert_eq!(panel.image_updates(), 2);
}

#[test]
#[ignore = "requires GPU"]
fn content_group_bounds_panels_models_and_aggregate_frame_bytes() {
    let parent = surface_view(false, 1., gltf::texture::MinFilter::Nearest);
    let mut gpu = Capture::new();
    let rect = egui::Rect::from_min_max(egui::pos2(32., 32.), egui::pos2(224., 224.));
    let camera =
        crate::model_render::view_projection(Vec3::new(0., 0., 4.), Vec3::ZERO, 1., 0.1, 10.)
            .unwrap();
    let off = camera * Mat4::from_translation(Vec3::new(5., 0., 0.));
    let on = camera * Mat4::from_translation(Vec3::new(-0.8, 0., 0.));
    let frame = panel_frame([0, 255, 0, 255], [1, 1]);
    let panels = (0..9)
        .map(|_| Arc::new(ModelView::new_panel(false).unwrap()))
        .collect::<Vec<_>>();
    let mut draws = vec![content_model(&parent, off)];
    draws.extend(
        panels
            .iter()
            .map(|view| content_panel(view, on, frame.clone(), 1.)),
    );
    let pixels = gpu.frame_shape(
        rect,
        ModelView::paint_content_group(rect, draws, gpu.format, None),
    );
    assert!(parent.error().is_none(), "{:?}", parent.error());
    assert!(pixels[(150 * 256 + 80) * 4 + 1] > 240);
    assert!(panels.iter().all(|panel| panel.image_updates() == 1));
    let too_many = (0..33)
        .map(|_| Arc::new(ModelView::new_panel(false).unwrap()))
        .collect::<Vec<_>>();
    let mut draws = vec![content_model(&parent, off)];
    draws.extend(
        too_many
            .iter()
            .map(|view| content_panel(view, on, frame.clone(), 1.)),
    );
    gpu.frame_shape(
        rect,
        ModelView::paint_content_group(rect, draws, gpu.format, None),
    );
    assert!(parent.error().is_some());
    assert!(too_many.iter().all(|view| view.geometry_uploads() == 0));
    let large = panel_frame([255; 4], [2048, 2048]);
    let large_panels = (0..5)
        .map(|_| Arc::new(ModelView::new_panel(false).unwrap()))
        .collect::<Vec<_>>();
    let mut draws = vec![content_model(&parent, off)];
    draws.extend(
        large_panels
            .iter()
            .map(|view| content_panel(view, on, large.clone(), 1.)),
    );
    gpu.frame_shape(
        rect,
        ModelView::paint_content_group(rect, draws, gpu.format, None),
    );
    assert!(parent.error().unwrap().contains("64 MiB"));
    assert!(large_panels.iter().all(|view| view.geometry_uploads() == 0));
    let models = (0..9)
        .map(|_| surface_view(false, 1., gltf::texture::MinFilter::Nearest))
        .collect::<Vec<_>>();
    let draws = models.iter().map(|view| content_model(view, off)).collect();
    gpu.frame_shape(
        rect,
        ModelView::paint_content_group(rect, draws, gpu.format, None),
    );
    assert!(
        models
            .iter()
            .all(|view| view.error().is_some() && view.geometry_uploads() == 0)
    );
    let solo = gpu.frame_shape(
        rect,
        ModelView::paint_content_group(
            rect,
            vec![content_panel(&panels[0], on, frame, 1.)],
            gpu.format,
            None,
        ),
    );
    assert!(panels[0].error().is_none());
    assert!(solo[(150 * 256 + 80) * 4 + 1] > 240);
    assert_eq!(panels[0].target_allocations(), 2);
}
#[test]
#[ignore = "requires GPU"]
fn panel_straight_srgb_alpha_uvs_and_backfaces_match_static_geometry() {
    let parent = surface_view(false, 1., gltf::texture::MinFilter::Nearest);
    let panel = Arc::new(ModelView::new_panel(false).unwrap());
    let mut gpu = Capture::new();
    let rect = egui::Rect::from_min_max(egui::pos2(32., 32.), egui::pos2(224., 224.));
    let camera =
        crate::model_render::view_projection(Vec3::new(0., 0., 4.), Vec3::ZERO, 1., 0.1, 10.)
            .unwrap();
    let off = camera * Mat4::from_translation(Vec3::new(5., 0., 0.));
    let on = camera * Mat4::from_translation(Vec3::new(-0.8, 0., 0.5));
    let color = [128u8, 64, 32, 128];
    let mut model = crate::model_panel::model(false).unwrap();
    let linear = |v: u8| {
        let s = v as f32 / 255.;
        if s <= 0.04045 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    for vertex in &mut model.meshes[0][0].vertices {
        vertex.color = [
            linear(color[0]),
            linear(color[1]),
            linear(color[2]),
            color[3] as f32 / 255. * 0.5,
        ];
    }
    let reference = Arc::new(ModelView::new(Arc::new(model)));
    let actual = gpu.frame_shape(
        rect,
        ModelView::paint_content_group(
            rect,
            vec![
                content_model(&parent, off),
                content_panel(&panel, on, panel_frame(color, [2, 2]), 0.5),
            ],
            gpu.format,
            None,
        ),
    );
    let expected = gpu.frame_shape(
        rect,
        ModelView::paint_group(
            rect,
            vec![(parent.clone(), off), (reference, on)],
            gpu.format,
        ),
    );
    assert!(actual.iter().zip(expected).all(|(a, b)| a.abs_diff(b) <= 1));
    let colors = Arc::new(crate::model_panel::Frame {
        size: [2, 2],
        rgba: Arc::from([
            255u8, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 0, 255,
        ]),
    });
    let image = gpu.frame_shape(
        rect,
        ModelView::paint_content_group(
            rect,
            vec![
                content_model(&parent, off),
                content_panel(&panel, on, colors.clone(), 1.),
            ],
            gpu.format,
            None,
        ),
    );
    for (point, channel) in [
        (glam::vec3(-0.25, 0.25, 0.), 0),
        (glam::vec3(0.25, 0.25, 0.), 1),
        (glam::vec3(-0.25, -0.25, 0.), 2),
    ] {
        let p = on * point.extend(1.);
        let x = (32. + (p.x / p.w + 1.) * 96.).floor() as usize;
        let y = (32. + (1. - p.y / p.w) * 96.).floor() as usize;
        assert!(image[(y * 256 + x) * 4 + channel] > 230);
    }
    let flipped = on * Mat4::from_rotation_y(std::f32::consts::PI);
    let hidden = gpu.frame_shape(
        rect,
        ModelView::paint_content_group(
            rect,
            vec![
                content_model(&parent, off),
                content_panel(&panel, flipped, colors.clone(), 1.),
            ],
            gpu.format,
            None,
        ),
    );
    let at = (150 * 256 + 80) * 4;
    assert_eq!(&hidden[at..at + 3], &[20, 40, 80]);
    let two_sided = Arc::new(ModelView::new_panel(true).unwrap());
    let shown = gpu.frame_shape(
        rect,
        ModelView::paint_content_group(
            rect,
            vec![
                content_model(&parent, off),
                content_panel(&two_sided, flipped, colors, 1.),
            ],
            gpu.format,
            None,
        ),
    );
    assert_ne!(&shown[at..at + 3], &[20, 40, 80]);
    assert_eq!(panel.geometry_uploads(), 1);
    image::save_buffer(
        std::env::temp_dir().join("omv_attachment_panel_uv.png"),
        &image,
        256,
        256,
        image::ColorType::Rgba8,
    )
    .unwrap();
}

#[test]
#[ignore = "requires GPU"]
fn panel_only_viewports_resize_and_change_format_without_image_uploads() {
    let panel = Arc::new(ModelView::new_panel(false).unwrap());
    let frame = panel_frame([255, 0, 0, 255], [2, 2]);
    let mut gpu = Capture::new();
    let camera =
        crate::model_render::view_projection(Vec3::new(0., 0., 4.), Vec3::ZERO, 1., 0.1, 10.)
            .unwrap()
            * Mat4::from_translation(Vec3::new(-0.8, 0., 0.5));
    let rect = egui::Rect::from_min_max(egui::pos2(32., 32.), egui::pos2(224., 224.));
    let at = (150 * 256 + 80) * 4;
    let first = gpu.frame_shape(
        rect,
        ModelView::paint_content_group(
            rect,
            vec![content_panel(&panel, camera, frame.clone(), 1.)],
            gpu.format,
            None,
        ),
    );
    assert!(panel.error().is_none());
    assert!(first[at] > 240);
    assert_eq!(panel.target_allocations(), 1);
    assert_eq!(panel.texture_uploads(), 2);
    gpu.ppp = 2.;
    let half = egui::Rect::from_min_max(egui::pos2(16., 16.), egui::pos2(112., 112.));
    for format in [
        wgpu::TextureFormat::Rgba8Unorm,
        wgpu::TextureFormat::Bgra8Unorm,
        wgpu::TextureFormat::Rgba8UnormSrgb,
        wgpu::TextureFormat::Bgra8UnormSrgb,
    ] {
        gpu.change_format(format);
        let pixels = gpu.frame_shape(
            half,
            ModelView::paint_content_group(
                half,
                vec![content_panel(&panel, camera, frame.clone(), 1.)],
                format,
                None,
            ),
        );
        assert!(pixels[at] > 240);
        assert!(panel.error().is_none());
        assert_eq!(panel.target_allocations(), 1);
        assert_eq!(panel.texture_uploads(), 2);
    }
    let smaller = egui::Rect::from_min_max(egui::pos2(16., 16.), egui::pos2(104., 112.));
    gpu.frame_shape(
        smaller,
        ModelView::paint_content_group(
            smaller,
            vec![content_panel(&panel, camera, frame, 1.)],
            gpu.format,
            None,
        ),
    );
    assert_eq!(panel.target_allocations(), 2);
    assert_eq!(panel.geometry_uploads(), 1);
    assert_eq!(panel.content_allocations(), 1);
    assert_eq!(panel.image_updates(), 1);
}
