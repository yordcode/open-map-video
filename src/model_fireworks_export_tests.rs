#[test]
#[ignore = "requires GPU and FFmpeg"]
fn rooftop_fireworks_follow_the_model_clock_through_save_cut_and_webm() {
    use crate::{
        model_fireworks::Settings,
        project::{Aspect, Camera, CameraStop, Ease, Layer},
    };
    let folder = tempfile::tempdir().unwrap();
    let anchor = [98.99, 18.79];
    let mut model = crate::model3d::fixture_color([0.2, 0.1, 0.08, 1.]);
    model.anchor = anchor;
    model.end = 2.;
    let mut project = Project {
        duration: 2.,
        layers: vec![Layer::Model(model)],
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
    project.background.color = [18, 22, 35, 255];
    let rs = test_rs();
    let cache = TileCache::without_workers(folder.path().join("tiles"));
    let cancel = AtomicBool::new(false);
    let mut gpu = Gpu::new(&rs, [720, 720], &project);
    let render = |gpu: &mut Gpu, project: &Project| {
        render_frame(gpu, project, 1., 24, 1, &cache, &cancel)
            .unwrap()
            .0
    };
    let bare = render(&mut gpu, &project);
    project.meta_mut(0).model_motion.fireworks = Some(Settings {
        color: [40, 255, 75],
        height: 175.,
        duration: 2.,
        volleys: 1,
        ..Default::default()
    });
    let preview = render(&mut gpu, &project);
    let green = |rgba: &[u8]| {
        rgba.as_chunks::<4>()
            .0
            .iter()
            .filter(|pixel| pixel[1] > 85 && pixel[1].saturating_sub(pixel[0]) > 31)
            .count()
    };
    let count = green(&preview);
    assert_eq!(green(&bare), 0);
    assert!(count > 100, "Expected green fireworks, saw {count} pixels");
    assert!(crate::timeline::split_layer(&mut project, 0, 0.55));
    let saved = folder.path().join("rooftop.omv.json");
    crate::project::save(&project, &saved).unwrap();
    let reopened = crate::project::load(&saved).unwrap();
    assert!(preview == render(&mut gpu, &reopened));
    let output = folder.path().join("rooftop.webm");
    assert!(
        run(&reopened, &output, &rs, &cache, &AtomicU32::new(0), &cancel)
            .unwrap()
            .is_empty()
    );
    let encoded = decoded_rgba(&output);
    let stride = 720 * 720 * 4;
    assert!(green(&encoded[24 * stride..25 * stride]).abs_diff(count) < count / 4);
}

#[test]
#[ignore = "requires a GPU adapter"]
fn model_effect_geometry_obeys_the_shared_model_and_map_depth() {
    use openmapvideo_model3d::{
        model_canvas::{ContentDraw, ModelView},
        model_effect::Vertex,
        model_surface::Occluder,
    };
    let layer = crate::model3d::fixture();
    let resident = Arc::new(ModelView::new(Arc::new(layer.asset.load().unwrap())));
    let occluder = Arc::new(Occluder {
        vertices: vec![
            [-1., -1., 0.4, 1.],
            [1., -1., 0.4, 1.],
            [1., 1., 0.4, 1.],
            [-1., 1., 0.4, 1.],
        ],
        indices: vec![0, 1, 2, 0, 2, 3],
    });
    let rs = test_rs();
    let mut gpu = Gpu::new(&rs, [240, 200], &Project::default());
    let render = |gpu: &mut Gpu, depth| {
        gpu.render(|painter, rect, _tex| {
            let vertices = [[-0.8, -0.8], [0.8, -0.8], [0., 0.8]].map(|[x, y]| Vertex {
                clip: [x, y, depth, 1.],
                rgba: [0., 1., 0., 1.],
                side: 0.,
            });
            painter.add(ModelView::paint_content_group_with_effects(
                rect,
                vec![ContentDraw {
                    view: resident.clone(),
                    camera: glam::Mat4::from_translation(glam::Vec3::X * 100.),
                    light: Default::default(),
                    animation: None,
                    shadow: Default::default(),
                    image: None,
                    vector: None,
                    opacity: 1.,
                }],
                FORMAT,
                Some(occluder.clone()),
                vertices.to_vec(),
            ));
        })
        .unwrap()
    };
    let behind = render(&mut gpu, 0.6);
    let front = render(&mut gpu, 0.2);
    let center = (100 * 240 + 120) * 4;
    assert!(behind[center + 1] < 40);
    assert!(front[center + 1] > 230);
}
