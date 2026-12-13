#[test]
#[ignore = "requires GPU and FFmpeg"]
fn styled_model_attachments_reuse_original_content_through_gpu_cuts_and_encoded_frames() {
    use crate::project::{Camera, CameraStop, Ease, Layer, TextAnim};
    let camera = Camera {
        center: [0., 0.],
        zoom: 17.,
        pitch: 0.,
        bearing: 0.,
    };
    let mut title = Layer::new_title("Mounted title".into(), [0.3, 0.7], 0.);
    if let Layer::Title { anim, color, .. } = &mut title {
        *anim = TextAnim::Pop;
        *color = [0, 255, 255, 255];
    }
    let fx = Layer::new_text_fx(
        crate::project::TEXT_FX
            .iter()
            .find(|p| p.style == crate::project::TextFxStyle::Typewriter)
            .unwrap(),
        [0.6, 0.4],
    );
    let mut callout = Layer::new_callout_from(
        crate::project::CALLOUTS
            .iter()
            .find(|p| p.style.group() == crate::project::CalloutGroup::Photo)
            .unwrap(),
        [0., 0.],
    );
    if let Layer::Callout { photo, .. } = &mut callout {
        let Layer::Overlay { png_base64, .. } =
            crate::model_attachment::tests::image_layer([0, 220, 80, 255])
        else {
            panic!()
        };
        *photo = png_base64;
    }
    let rs = test_rs();
    let tiles = TileCache::without_workers(std::env::temp_dir());
    let cancel = AtomicBool::new(false);
    for (case, mut child) in [title, fx, callout].into_iter().enumerate() {
        crate::timeline::set_span(&mut child, 0., 8.);
        let mut model = crate::model3d::fixture();
        model.rotation = [-90., 0., 0.];
        model.elevation = 25.;
        model.end = 8.;
        let mut project = Project {
            layers: vec![Layer::Model(model), child],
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
            ..Default::default()
        };
        project.background.map = false;
        project.ensure_ids();
        crate::model_attachment::attach(&mut project, 1, 0, 1.).unwrap();
        let settings = &mut project
            .meta_mut(1)
            .model_attachment
            .as_mut()
            .unwrap()
            .settings;
        settings.orientation = crate::model_attachment::Orientation::Fixed;
        settings.size[1] *= 10.;
        settings.size[0] = 400.;
        settings.offset = [0., 200., 20.];
        let mut gpu = Gpu::new(&rs, [640, 480], &project);
        let render = |gpu: &mut Gpu, p: &Project, time| {
            render_frame(gpu, p, time, 10, 1, &tiles, &cancel)
                .unwrap()
                .0
        };
        let mut control = Gpu::new(&rs, [640, 480], &project);
        let mut bare = project.clone();
        bare.layers.pop();
        bare.meta.pop();
        let background = render(&mut control, &bare, 3.);
        let mut masked = project.clone();
        masked.meta_mut(1).motion.entrance = Some(crate::motion::Cue {
            effect: crate::motion::Effect::Wipe,
            duration: 6.,
            curve: crate::motion::Curve::Linear,
            offset: None,
            ..Default::default()
        });
        let masked_pixels = render(&mut gpu, &masked, 3.);
        let original_pixels = render(&mut gpu, &project, 3.);
        let difference = |pixels: &[u8]| {
            pixels
                .iter()
                .zip(&background)
                .map(|(a, b)| u64::from(a.abs_diff(*b)))
                .sum::<u64>()
        };
        assert!(
            difference(&masked_pixels) > 100
                && difference(&masked_pixels) < difference(&original_pixels),
            "mounted wipe case {case}"
        );
        let mut warped = masked.clone();
        if let Layer::TextFx { warp, .. } | Layer::Title { warp, .. } = &mut warped.layers[1] {
            *warp = Some(crate::warp::Warp {
                corners: [[0.11, 0.05], [1.03, 0.16], [0.98, 0.87], [0.05, 0.95]],
                ..Default::default()
            });
            let pixels = render(&mut gpu, &warped, 3.);
            assert!(pixels != masked_pixels && difference(&pixels) > 100);
            assert!(pixels == render(&mut gpu, &warped, 3.));
        }
        for effect in [
            crate::motion::Effect::Ink,
            crate::motion::Effect::Saber,
            crate::motion::Effect::Registration,
            crate::motion::Effect::Anamorphic,
            crate::motion::Effect::Domino,
            crate::motion::Effect::Gate,
            crate::motion::Effect::Polarized,
            crate::motion::Effect::Ribbon,
            crate::motion::Effect::PopupPaper,
            crate::motion::Effect::Twist,
            crate::motion::Effect::Weave,
            crate::motion::Effect::LensPass,
            crate::motion::Effect::Zipper,
            crate::motion::Effect::MaterialSweep,
            crate::motion::Effect::Dimension,
            crate::motion::Effect::MagneticSnap,
            crate::motion::Effect::FilmBurn,
            crate::motion::Effect::WaveWarp,
            crate::motion::Effect::LightRays,
            crate::motion::Effect::PageTurn,
            crate::motion::Effect::SlideBend,
            crate::motion::Effect::ColourShards,
            crate::motion::Effect::ParticleScatter,
            crate::motion::Effect::GlassShatter,
            crate::motion::Effect::MagicTrail,
            crate::motion::Effect::DamageAgeing,
        ] {
            masked.meta_mut(1).motion.entrance.as_mut().unwrap().effect = effect;
            let partial = render(&mut gpu, &masked, 3.);
            assert!(
                difference(&partial) > 100 && partial != original_pixels,
                "mounted {effect:?} case {case}"
            );
            assert!(partial == render(&mut gpu, &masked, 3.));
        }
        masked.meta_mut(1).motion.entrance.as_mut().unwrap().effect = crate::motion::Effect::Wipe;
        assert!(crate::timeline::split_layer(&mut masked, 1, 2.));
        assert!(masked_pixels == render(&mut gpu, &masked, 3.));
        let reference = |gpu: &mut Gpu, time: f32| {
            gpu.render(|painter, rect, tex| {
                scene::paint(painter, rect, &bare, time, None, &tiles, tex);
                let saved = project.meta(1).model_attachment.unwrap().settings;
                let layout = saved.layout.unwrap();
                let bounds = layout.rect();
                let view = crate::geo::View::new(&camera, rect.size().into(), false);
                let map = view.model_to_clip([0., 0.]).unwrap();
                // Independent fixture: Rx(-90), roof at localY=2, elevation25, up offset200/depth20.
                let screen = |point: glam::DVec3| {
                    let c = map * point.extend(1.);
                    rect.min
                        + egui::vec2(
                            ((c.x / c.w + 1.) * 0.5) as f32 * rect.width(),
                            ((1. - c.y / c.w) * 0.5) as f32 * rect.height(),
                        )
                };
                let center = screen(glam::DVec3::new(0., 45., -400.));
                let right = screen(glam::DVec3::new(saved.size[0] / 2., 45., -400.));
                let top = screen(glam::DVec3::new(0., 45., -400. - saved.size[1] / 2.));
                let target = Rect::from_center_size(
                    center,
                    egui::vec2((right.x - center.x) * 2., (center.y - top.y) * 2.),
                );
                // Direct original-renderer control at projected display size avoids font-atlas minification aliasing.
                let density = target.width() / bounds.width();
                let b = Rect::from_min_max(
                    Pos2::ZERO + bounds.min.to_vec2() * density,
                    Pos2::ZERO + bounds.max.to_vec2() * density,
                );
                let mut layer = project.render_text_layer(1, time).unwrap();
                match &mut layer {
                    Layer::Title { pos, anchor, .. } | Layer::TextFx { pos, anchor, .. } => {
                        *anchor = None;
                        *pos = if layout.position_keys {
                            [
                                0.5 + pos[0] - layout.origin[0],
                                0.5 + pos[1] - layout.origin[1],
                            ]
                        } else {
                            [0.5, 0.5]
                        };
                    }
                    Layer::Callout { screen_anchor, .. } => *screen_anchor = Some([0.5, 0.5]),
                    _ => panic!(),
                }
                let photo = if let Layer::Callout { photo, .. } = &layer {
                    if photo.is_empty() {
                        None
                    } else {
                        use base64::Engine as _;
                        let rgba = image::load_from_memory(
                            &base64::engine::general_purpose::STANDARD
                                .decode(photo.as_bytes())
                                .unwrap(),
                        )
                        .unwrap()
                        .to_rgba8();
                        Some(painter.ctx().load_texture(
                            "independent style photo",
                            egui::ColorImage::from_rgba_unmultiplied(
                                [rgba.width() as usize, rgba.height() as usize],
                                rgba.as_raw(),
                            ),
                            egui::TextureOptions::LINEAR,
                        ))
                    }
                } else {
                    None
                };
                let local = egui::Painter::new(
                    painter.ctx().clone(),
                    egui::LayerId::new(
                        egui::Order::Foreground,
                        egui::Id::unique("original-styled-reference"),
                    ),
                    b,
                );
                let first = local.add(egui::Shape::Noop);
                let source_rect =
                    Rect::from_min_size(Pos2::ZERO, egui::vec2(1920. * density, 1080. * density));
                let source_view =
                    crate::geo::View::new(&camera, [1920. * density, 1080. * density], false);
                scene::paint_styled_layer(
                    &local,
                    &source_view,
                    source_rect,
                    time,
                    &layer,
                    project.meta(1).timing.as_ref(),
                    photo.as_ref().map(|h| (h.id(), h.size_vec2())),
                );
                let font_size = painter.ctx().fonts(|f| f.font_image_size());
                let options = painter.ctx().tessellation_options(|o| *o);
                let mut tess = egui::epaint::Tessellator::new(1., options, font_size, vec![]);
                painter.ctx().graphics_mut(|g| {
                    let list = g.entry(local.layer_id());
                    let end = list.next_idx();
                    for i in first.0..end.0 {
                        list.mutate_shape(egui::layers::ShapeIdx(i), |cs| {
                            let clip = cs.clip_rect.intersect(b);
                            let mut mesh = match std::mem::replace(&mut cs.shape, egui::Shape::Noop)
                            {
                                egui::Shape::Noop => return,
                                egui::Shape::Mesh(mesh) => Arc::unwrap_or_clone(mesh),
                                shape => {
                                    let mut mesh = egui::Mesh::default();
                                    tess.tessellate_shape(shape, &mut mesh);
                                    mesh
                                }
                            };
                            let mapped = |p: Pos2| {
                                target.min
                                    + egui::vec2(
                                        (p.x - b.left()) / b.width() * target.width(),
                                        (p.y - b.top()) / b.height() * target.height(),
                                    )
                            };
                            for v in &mut mesh.vertices {
                                v.pos = mapped(v.pos);
                            }
                            cs.clip_rect = Rect::from_min_max(mapped(clip.min), mapped(clip.max))
                                .intersect(rect);
                            cs.shape = egui::Shape::mesh(mesh);
                        });
                    }
                });
            })
            .unwrap()
        };
        let first = render(&mut gpu, &project, 1.);
        assert_eq!(first, render(&mut gpu, &project, 1.));
        assert_eq!(gpu.tex.models.panel_stats(), (1, 1, 1));
        let mut faded = project.clone();
        faded
            .meta_mut(1)
            .model_attachment
            .as_mut()
            .unwrap()
            .settings
            .opacity = 0.5;
        assert_ne!(first, render(&mut gpu, &faded, 1.));
        assert_eq!(gpu.tex.models.panel_stats(), (1, 1, 1));
        assert_eq!(first, render(&mut gpu, &project, 1.));
        let later = render(&mut gpu, &project, 3.);
        let ink = |bytes: &[u8], backdrop: &[u8]| {
            let mut count = 0.;
            let mut x = 0.;
            let mut y = 0.;
            for (i, (p, b)) in bytes
                .as_chunks::<4>()
                .0
                .iter()
                .zip(backdrop.as_chunks::<4>().0)
                .enumerate()
            {
                // Weight antialiased edges instead of counting a faint pixel as
                // a full glyph pixel after the panel texture is resampled.
                let delta: u32 = p.iter().zip(b).map(|(a, b)| a.abs_diff(*b) as u32).sum();
                let coverage = (f64::from(delta) / 180.).min(1.);
                count += coverage;
                x += coverage * (i % 640) as f64;
                y += coverage * (i / 640) as f64;
            }
            assert!(count > 25., "styled output is empty: {case}");
            (count, [x / count, y / count])
        };
        for time in [0.2, 1., 3.] {
            let actual = render(&mut gpu, &project, time);
            let expected = reference(&mut control, time);
            let (n, a) = ink(&actual, &background);
            let (m, b) = ink(&expected, &background);
            assert!(
                (a[0] - b[0]).abs() < 2. && (a[1] - b[1]).abs() < 2.,
                "original renderer centroid case {case} time {time}: {a:?} {b:?}"
            );
            assert!(
                (n - m).abs() / m < 0.25,
                "original renderer ink area case {case} time {time}: {n} {m}"
            );
        }

        let mut split = project.clone();
        assert!(crate::timeline::split_layer(&mut split, 1, 2.));
        assert_eq!(later, render(&mut gpu, &split, 3.));
        assert!(crate::timeline::trim_before(&mut split, 2.5));
        assert_eq!(later, render(&mut gpu, &split, 0.5));
        let path = std::env::temp_dir().join(format!(
            "omv-styled-project-{}-{case}.json",
            std::process::id()
        ));
        crate::project::save(&project, &path).unwrap();
        let loaded = crate::project::load(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        assert_eq!(later, render(&mut gpu, &loaded, 3.));
        let mut frozen = project.clone();
        crate::model_attachment::detach(
            &mut frozen,
            1,
            3.,
            &crate::geo::View::new(&camera, [640., 480.], false),
        )
        .unwrap();
        assert_eq!(later, render(&mut gpu, &frozen, 3.));
        frozen.remove_layer(0);
        let standalone = render(&mut gpu, &frozen, 3.);
        let mut empty = bare.clone();
        empty.remove_layer(0);
        let empty_background = render(&mut control, &empty, 3.);
        assert_eq!(
            ink(&standalone, &empty_background),
            ink(&later, &background)
        );
        // Pick an actual painted pixel and an empty interior neighborhood of the same panel.
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(640., 480.));
        let view = crate::geo::View::new(&camera, [640., 480.], false);
        let bounds = Rect::from_points(&gpu.tex.models.attachment_quad(frozen.meta(0).id).unwrap());
        let mut sampled = [false; 2];
        for y in bounds.top().ceil() as usize + 2..(bounds.bottom() as usize).saturating_sub(2) {
            for x in bounds.left().ceil() as usize + 2..(bounds.right() as usize).saturating_sub(2)
            {
                let delta = |x: usize, y: usize| {
                    let i = 4 * (y * 640 + x);
                    standalone[i..i + 3]
                        .iter()
                        .zip(&empty_background[i..i + 3])
                        .map(|(a, b)| a.abs_diff(*b) as u32)
                        .sum::<u32>()
                };
                let visible = delta(x, y) > 120;
                if sampled[visible as usize]
                    || (!visible
                        && !(y - 2..=y + 2).all(|yy| (x - 2..=x + 2).all(|xx| delta(xx, yy) == 0)))
                {
                    continue;
                }
                let pointer = egui::pos2(x as f32 + 0.5, y as f32 + 0.5);
                assert_eq!(
                    gpu.tex
                        .models
                        .content_at(&frozen, 3., camera, &view, rect, pointer)
                        .unwrap(),
                    visible.then_some(0),
                    "case {case} at {pointer:?}"
                );
                sampled[visible as usize] = true;
            }
        }
        assert_eq!(sampled, [true, true]);
        let mut encoded = project.clone();
        encoded.duration = 4.;
        encoded.export = ExportSettings {
            format: Format::WebM,
            ..es_mp4(320, 10)
        };
        let output =
            std::env::temp_dir().join(format!("omv-styled-{}-{case}.webm", std::process::id()));
        run(&encoded, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
        assert_eq!(count_frames(&output), 40);
        let mut target = Gpu::new(&rs, encoded.export.size(), &encoded);
        for time in [0.3, 1.3, 3.] {
            let frame = crate::video::decode_frame(&output, time, 640, &cancel).unwrap();
            let preview = render(&mut target, &encoded, time);
            let mean = preview
                .iter()
                .zip(frame.as_raw())
                .map(|(a, b)| a.abs_diff(*b) as u64)
                .sum::<u64>() as f64
                / preview.len() as f64;
            assert!(
                mean < 2.,
                "encoded styled attachment {case} time {time}: {mean}"
            );
        }
        std::fs::remove_file(output).unwrap();
        image::save_buffer(
            std::env::temp_dir().join(format!("omv_styled_attachment_{case}.png")),
            &later,
            640,
            480,
            image::ColorType::Rgba8,
        )
        .unwrap();
        if case == 0 {
            let mut controls = Gpu::new(&rs, [440, 1800], &project);
            let mut app = crate::app::App::with_tiles(
                &controls.ctx,
                TileCache::without_workers(std::env::temp_dir()),
            );
            app.project = project.clone();
            app.sel = crate::timeline::Selection::Layer(1);
            app.playhead = 1.;
            let before = app.project.clone();
            let pixels = controls
                .render(|p, rect, _| {
                    let mut root = egui::Ui::new(
                        p.ctx().clone(),
                        egui::Id::unique("styled-attachment-controls"),
                        egui::UiBuilder::new().max_rect(rect),
                    );
                    egui::CentralPanel::default()
                        .show(&mut root, |ui| crate::inspector::show(ui, &mut app));
                })
                .unwrap();
            assert_eq!(before, app.project);
            image::save_buffer(
                std::env::temp_dir().join("omv_styled_attachment_controls.png"),
                &pixels,
                440,
                1800,
                image::ColorType::Rgba8,
            )
            .unwrap();
        }
    }
}
