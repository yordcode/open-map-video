fn vector_solid(color: egui::Color32) -> Arc<crate::model_panel::VectorFrame> {
    use crate::model_panel::{VectorFrame, VectorTexture};
    let mut mesh = egui::Mesh::default();
    mesh.add_rect_with_uv(
        egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(32., 32.)),
        egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
        egui::Color32::WHITE,
    );
    Arc::new(VectorFrame {
        size: [32, 32],
        jobs: vec![egui::ClippedPrimitive {
            clip_rect: egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(32., 32.)),
            primitive: egui::epaint::Primitive::Mesh(mesh),
        }]
        .into(),
        textures: std::collections::BTreeMap::from([(
            egui::TextureId::default(),
            VectorTexture {
                image: Arc::new(egui::ColorImage::filled([1, 1], color)),
                options: egui::TextureOptions::LINEAR,
            },
        )]),
    })
}
fn content_vector(
    view: &Arc<ModelView>,
    camera: Mat4,
    frame: Arc<crate::model_panel::VectorFrame>,
    opacity: f32,
) -> ContentDraw {
    ContentDraw {
        view: view.clone(),
        camera,
        light: Default::default(),
        animation: None,
        shadow: Default::default(),
        image: None,
        vector: Some(frame),
        opacity,
    }
}
#[test]
#[ignore = "requires GPU"]
fn vector_callback_preflight_recovery_pause_formats_and_dpi_preserve_geometry() {
    let (_, _, model) = animated_view_fixture();
    let parent = Arc::new(ModelView::new(model));
    let panel = Arc::new(ModelView::new_vector_panel(false).unwrap());
    let image_panel = Arc::new(ModelView::new_panel(false).unwrap());
    let mut gpu = Capture::new();
    let rect = egui::Rect::from_min_max(egui::pos2(32., 32.), egui::pos2(224., 224.));
    let camera =
        crate::model_render::view_projection(Vec3::new(0., 0., 4.), Vec3::ZERO, 1., 0.1, 10.)
            .unwrap();
    let off = camera * Mat4::from_translation(Vec3::new(5., 0., 0.));
    let on = camera * Mat4::from_translation(Vec3::new(-0.8, 0., 0.));
    let red = vector_solid(egui::Color32::RED);
    let blue = vector_solid(egui::Color32::BLUE);
    let mut initial = content_model(&parent, off);
    initial.animation = Some(AnimationRequest { clip: 0, time: 0. });
    let first = gpu.frame_shape(
        rect,
        ModelView::paint_content_group(
            rect,
            vec![initial, content_vector(&panel, on, red.clone(), 1.)],
            gpu.format,
            None,
        ),
    );
    let at = (150 * 256 + 80) * 4;
    assert!(first[at] > 240);
    assert_eq!(panel.image_updates(), 1);
    for mode in 0..5 {
        let mut bad = content_vector(&panel, on, blue.clone(), 1.);
        match mode {
            0 => bad.vector = None,
            1 => bad.image = Some(panel_frame([255, 0, 0, 255], [1, 1])),
            2 => bad.view = image_panel.clone(),
            3 => {
                bad.view = parent.clone();
                bad.animation = None;
            }
            _ => {
                let mut invalid = (*blue).clone();
                invalid.textures.clear();
                bad.vector = Some(Arc::new(invalid));
            }
        }
        let mut draw = content_model(&parent, off);
        draw.animation = Some(AnimationRequest { clip: 0, time: 1. });
        gpu.frame_shape(
            rect,
            ModelView::paint_content_group(rect, vec![draw, bad], gpu.format, None),
        );
        assert!(panel.error().is_some() || parent.error().is_some());
        assert_eq!(parent.geometry_updates(), 0);
        assert_eq!(panel.image_updates(), 1);
    }
    let mut animated = content_model(&parent, off);
    animated.animation = Some(AnimationRequest { clip: 0, time: 1. });
    let good = gpu.frame_shape(
        rect,
        ModelView::paint_content_group(
            rect,
            vec![animated, content_vector(&panel, on, blue.clone(), 1.)],
            gpu.format,
            None,
        ),
    );
    assert!(panel.error().is_none());
    assert!(good[at + 2] > 240);
    assert_eq!(parent.geometry_updates(), 1);
    assert_eq!(panel.geometry_uploads(), 1);
    assert_eq!(panel.image_updates(), 2);
    assert_eq!(panel.vector_texture_uploads(), 2);
    gpu.ppp = 2.;
    gpu.ctx.set_pixels_per_point(2.);
    let scaled = egui::Rect::from_min_max(rect.min / 2., rect.max / 2.);
    for format in [
        wgpu::TextureFormat::Rgba8Unorm,
        wgpu::TextureFormat::Bgra8Unorm,
        wgpu::TextureFormat::Rgba8UnormSrgb,
        wgpu::TextureFormat::Bgra8UnormSrgb,
    ] {
        gpu.change_format(format);
        gpu.frame_shape(
            scaled,
            ModelView::paint_content_group(
                scaled,
                vec![content_vector(&panel, on, blue.clone(), 0.75)],
                format,
                None,
            ),
        );
        assert!(panel.error().is_none());
    }
    assert_eq!(panel.image_updates(), 2);
    assert_eq!(panel.vector_texture_uploads(), 2);
    assert_eq!(panel.geometry_uploads(), 1);
    assert_eq!(panel.content_allocations(), 1);
}
#[test]
#[ignore = "requires GPU"]
fn vector_panels_match_image_panels_through_map_opaque_and_transparent_depth() {
    let destination = surface_view(false, 1., gltf::texture::MinFilter::Nearest);
    let mut transparent = surface_view(false, 1., gltf::texture::MinFilter::Nearest);
    let model = Arc::get_mut(&mut Arc::get_mut(&mut transparent).unwrap().model).unwrap();
    model.meshes[0][0].alpha = crate::model_asset::AlphaMode::Blend;
    for v in &mut model.meshes[0][0].vertices {
        v.color[3] = 0.5;
    }
    for image in model.images.values_mut() {
        for p in Arc::make_mut(&mut image.rgba).as_chunks_mut::<4>().0 {
            p[3] = 255;
        }
    }
    let opaque = surface_view(false, 1., gltf::texture::MinFilter::Nearest);
    let vector = Arc::new(ModelView::new_vector_panel(false).unwrap());
    let image = Arc::new(ModelView::new_panel(false).unwrap());
    let source = vector_solid(egui::Color32::RED);
    let rgba = panel_frame([255, 0, 0, 255], [32, 32]);
    let mut gpu = Capture::new();
    let rect = egui::Rect::from_min_max(egui::pos2(32., 32.), egui::pos2(224., 224.));
    let camera =
        crate::model_render::view_projection(Vec3::new(0., 0., 4.), Vec3::ZERO, 1., 0.1, 10.)
            .unwrap();
    let off = camera * Mat4::from_translation(Vec3::new(5., 0., 0.));
    let model_camera = camera * Mat4::from_translation(Vec3::new(-0.8, 0., 0.));
    let at = (150 * 256 + 80) * 4;
    let map = Arc::new(crate::model_surface::Occluder {
        vertices: vec![
            [-1., -1., 0.2, 1.],
            [1., -1., 0.2, 1.],
            [-1., 1., 0.2, 1.],
            [1., 1., 0.2, 1.],
        ],
        indices: vec![0, 1, 2, 1, 3, 2],
    });
    for (parent, z, opacity, surface) in [
        (&transparent, 0.5, 0.5, None),
        (&transparent, -0.5, 0.5, None),
        (&opaque, 0.5, 1., None),
        (&opaque, -0.5, 1., None),
        (&transparent, 0.5, 0.5, Some(map)),
    ] {
        let on = camera * Mat4::from_translation(Vec3::new(-0.8, 0., z));
        let format = gpu.format;
        let group = |vector_mode, reverse| {
            let mut draws = vec![content_model(&destination, off)];
            let a = content_model(parent, model_camera);
            let b = if vector_mode {
                content_vector(&vector, on, source.clone(), opacity)
            } else {
                content_panel(&image, on, rgba.clone(), opacity)
            };
            if reverse {
                draws.extend([b, a]);
            } else {
                draws.extend([a, b]);
            }
            ModelView::paint_content_group(rect, draws, format, surface.clone())
        };
        let actual = gpu.frame_shape(rect, group(true, false));
        let expected = gpu.frame_shape(rect, group(false, false));
        assert!(vector.error().is_none(), "{:?}", vector.error());
        assert_eq!(actual, expected);
        assert_eq!(actual, gpu.frame_shape(rect, group(true, true)));
        if surface.is_some() {
            assert_eq!(&actual[at..at + 3], &[20, 40, 80]);
        }
    }
}
