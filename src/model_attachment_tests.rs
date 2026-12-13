use super::content::raster_content;
use super::*;
use crate::project::{Camera, Layer, Project};
use glam::{DMat4, DVec3};
fn project() -> Project {
    let mut p = Project {
        layers: vec![
            Layer::Model(crate::model3d::fixture()),
            Layer::new_overlay([0., 0.], String::new(), 0.5, "Child".into(), 8.),
        ],
        ..Default::default()
    };
    p.ensure_ids();
    attach(&mut p, 1, 0, 1.).unwrap();
    p
}
fn view() -> crate::geo::View {
    crate::geo::View::new(
        &Camera {
            center: [0., 0.],
            zoom: 17.,
            pitch: 45.,
            bearing: 25.,
        },
        [800., 600.],
        false,
    )
}
fn near(a: DVec3, b: DVec3) {
    assert!((a - b).length() < 1e-7, "{a:?} != {b:?}");
}
#[test]
fn parent_binding_roundtrips_reorders_and_refuses_replaced_assets() {
    let mut p = project();
    let parent = p.meta(0).id;
    let binding = p.meta(1).model_attachment.unwrap();
    let json = serde_json::to_string(&p).unwrap();
    let mut loaded: Project = serde_json::from_str(&json).unwrap();
    loaded.validate_attachments();
    assert_eq!(loaded, p);
    p.swap_layers(0, 1);
    let actual = evaluate(&p, 0, 1., &view()).unwrap().unwrap();
    assert_eq!(actual.anchor, [0., 0.]);
    assert!(p.meta(0).model_attachment.unwrap().contains_parent(parent));
    let Layer::Model(model) = &mut p.layers[1] else {
        panic!()
    };
    model.asset = crate::model3d::fixture_color([0., 1., 0., 1.]).asset;
    assert!(evaluate(&p, 0, 1., &view()).is_err());
    assert_eq!(p.meta(0).model_attachment, Some(binding));
    let legacy = serde_json::to_value(crate::project::LayerMeta::default()).unwrap();
    assert!(legacy.get("model_attachment").is_none());
}
#[test]
fn roof_placement_uses_current_pose_physical_metres_and_local_offsets() {
    let mut p = project();
    let settings = &mut p.meta_mut(1).model_attachment.as_mut().unwrap().settings;
    settings.orientation = Orientation::Fixed;
    settings.size = [40., 20.];
    settings.offset = [3., 4., 5.];
    settings.rotation = 90.;
    let Layer::Model(model) = &mut p.layers[0] else {
        panic!()
    };
    model.rotation = [0., 90., 0.];
    model.elevation = 50.;
    model.meters_per_unit = 100.;
    let value = evaluate(&p, 1, 1., &view()).unwrap().unwrap();
    near(
        value.plane.transform_point3(DVec3::ZERO),
        DVec3::new(5., 254., -3.),
    );
    near(value.plane.transform_vector3(DVec3::X), DVec3::Y * 40.);
    near(value.plane.transform_vector3(DVec3::Y), DVec3::Z * 20.);
    let Layer::Model(model) = &mut p.layers[0] else {
        panic!()
    };
    model.meters_per_unit = 200.;
    let value = evaluate(&p, 1, 1., &view()).unwrap().unwrap();
    assert!((value.plane.x_axis.truncate().length() - 40.).abs() < 1e-8);
    assert!((value.plane.w_axis.y - 454.).abs() < 1e-8);
    p.layers[0] = Layer::Model(crate::model3d::fixture_embedded(None));
    attach(&mut p, 1, 0, 1.).unwrap();
    let a = evaluate(&p, 1, 0.5, &view()).unwrap().unwrap();
    let b = evaluate(&p, 1, 1.5, &view()).unwrap().unwrap();
    near(
        b.plane.w_axis.truncate() - a.plane.w_axis.truncate(),
        DVec3::X * 150.,
    );
}
#[test]
fn billboard_faces_screen_and_freeze_survives_parent_deletion_and_camera_change() {
    let mut p = project();
    let camera = view();
    let a = evaluate(&p, 1, 1., &camera).unwrap().unwrap();
    let clip = camera.model_to_clip(a.anchor).unwrap() * a.plane;
    let center = clip * DVec3::ZERO.extend(1.);
    let right = clip * DVec3::X.extend(1.);
    let up = clip * DVec3::Y.extend(1.);
    assert!((right.y / right.w - center.y / center.w).abs() < 1e-9);
    assert!((up.x / up.w - center.x / center.w).abs() < 1e-9);
    assert!(right.x / right.w > center.x / center.w);
    assert!(up.y / up.w > center.y / center.w);
    detach(&mut p, 1, 1., &camera).unwrap();
    p.remove_layer(0);
    let b = evaluate(&p, 0, 2., &view()).unwrap().unwrap();
    assert!(a.plane.abs_diff_eq(b.plane, 1e-8));
    let other = crate::geo::View::new(
        &Camera {
            center: [0., 0.],
            zoom: 16.,
            pitch: 10.,
            bearing: 100.,
        },
        [1920., 1080.],
        false,
    );
    assert!(
        a.plane
            .abs_diff_eq(evaluate(&p, 0, 2., &other).unwrap().unwrap().plane, 1e-8)
    );
}
#[test]
fn parent_split_continues_clock_children_keys_shift_and_hidden_parent_hides_child() {
    let mut p = project();
    p.layers[0] = Layer::Model(crate::model3d::fixture_embedded(None));
    // Rebind to this asset explicitly; replacement never retargets automatically.
    attach(&mut p, 1, 0, 1.).unwrap();
    let attachment = p.meta_mut(1).model_attachment.as_mut().unwrap();
    attachment
        .settings
        .rotation_keys
        .insert(0., 0., crate::project::Ease::Linear);
    attachment
        .settings
        .rotation_keys
        .insert(4., 90., crate::project::Ease::Linear);
    let expected = evaluate(&p, 1, 3., &view()).unwrap().unwrap();
    assert!(crate::timeline::split_layer(&mut p, 0, 2.));
    let actual = evaluate(&p, 2, 3., &view()).unwrap().unwrap();
    assert!(expected.plane.abs_diff_eq(actual.plane, 1e-8));
    p.meta_mut(1).hidden = true;
    assert!(evaluate(&p, 2, 3., &view()).unwrap().is_none());
    p.meta_mut(1).hidden = false;
    assert!(crate::timeline::trim_before(&mut p, 2.5));
    let child = p
        .layers
        .iter()
        .position(|l| matches!(l, Layer::Overlay { .. }))
        .unwrap();
    assert!(expected.plane.abs_diff_eq(
        evaluate(&p, child, 0.5, &view()).unwrap().unwrap().plane,
        1e-8
    ));
}
#[test]
fn model_parent_deletion_choices_are_atomic_and_undoable() {
    use crate::tracking::{DeleteMode, delete_owner};
    let mut p = project();
    let owner = p.meta(0).id;
    assert_eq!(crate::tracking::followers(&p, owner), vec![1]);
    let before = p.clone();
    assert!(!delete_owner(
        &mut p,
        owner,
        DeleteMode::KeepSegments,
        1.,
        &view(),
        eframe::egui::Rect::NOTHING
    ));
    assert_eq!(p, before);
    assert!(delete_owner(
        &mut p,
        owner,
        DeleteMode::Freeze,
        1.,
        &view(),
        eframe::egui::Rect::NOTHING
    ));
    assert_eq!(p.layers.len(), 1);
    assert!(matches!(
        p.meta(0).model_attachment.unwrap().source,
        Source::Frozen { .. }
    ));
    let mut history = crate::timeline::History::default();
    history.commit(before.clone());
    assert!(history.undo(&mut p));
    assert_eq!(p, before);
    assert!(delete_owner(
        &mut p,
        owner,
        DeleteMode::DeleteFollowers,
        1.,
        &view(),
        eframe::egui::Rect::NOTHING
    ));
    assert!(p.layers.is_empty());
}
#[test]
fn malformed_settings_reject_without_mutation_and_child_spans_remain_independent() {
    let mut p = project();
    p.meta_mut(1)
        .model_attachment
        .as_mut()
        .unwrap()
        .settings
        .size = [0., 2.];
    let before = p.clone();
    assert!(evaluate(&p, 1, 1., &view()).is_err());
    assert_eq!(p, before);
    p.meta_mut(1).model_attachment.as_mut().unwrap().settings = Settings::default();
    assert!(evaluate(&p, 1, 6., &view()).unwrap().is_none());
    assert!(attach(&mut p, 0, 0, 1.).is_err());
    p.meta_mut(1).locked = true;
    assert!(detach(&mut p, 1, 1., &view()).is_err());
    assert!(DMat4::IDENTITY.is_finite());
}

pub(crate) fn image_layer(color: [u8; 4]) -> Layer {
    use base64::Engine as _;
    let image = image::RgbaImage::from_pixel(16, 8, image::Rgba(color));
    let mut png = std::io::Cursor::new(Vec::new());
    image.write_to(&mut png, image::ImageFormat::Png).unwrap();
    {
        let mut layer = Layer::new_overlay(
            [0., 0.],
            base64::engine::general_purpose::STANDARD.encode(png.into_inner()),
            0.5,
            "Image child".into(),
            8.,
        );
        if let Layer::Overlay { opacity, end, .. } = &mut layer {
            *opacity = 1.;
            *end = 8.;
        }
        layer
    }
}
pub(crate) fn reference_plane(points: [[f32; 3]; 4], color: [f32; 4]) -> crate::model3d::Layer {
    reference_plane_material(points, color, "BLEND")
}
pub(crate) fn reference_plane_material(
    points: [[f32; 3]; 4],
    color: [f32; 4],
    mode: &str,
) -> crate::model3d::Layer {
    reference_mesh_material(&points, &[0, 1, 2, 0, 2, 3], color, mode, true)
}
pub(crate) fn reference_lit_plane(points: [[f32; 3]; 4], color: [f32; 4]) -> crate::model3d::Layer {
    reference_mesh_material(&points, &[0, 1, 2, 0, 2, 3], color, "OPAQUE", false)
}
pub(crate) fn wall_with_opening() -> crate::model3d::Layer {
    let points = [
        [-80., 0., 80.],
        [80., 0., 80.],
        [80., 0., -80.],
        [-80., 0., -80.],
        [-25., 0., 25.],
        [25., 0., 25.],
        [25., 0., -25.],
        [-25., 0., -25.],
    ];
    let mut indices = vec![];
    for i in 0..4 {
        let j = (i + 1) % 4;
        indices.extend([i, j, i + 4, j, j + 4, i + 4]);
    }
    reference_mesh_material(&points, &indices, [0., 0., 1., 1.], "OPAQUE", true)
}
fn reference_mesh_material(
    points: &[[f32; 3]],
    indices: &[u16],
    color: [f32; 4],
    mode: &str,
    unlit: bool,
) -> crate::model3d::Layer {
    use base64::Engine as _;
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let mut layer = crate::model3d::fixture_color(color);
    let model = layer.asset.load().unwrap();
    let mut json = serde_json::to_value(model.document.clone().into_json()).unwrap();
    let mut data = points
        .iter()
        .flatten()
        .copied()
        .flat_map(f32::to_le_bytes)
        .collect::<Vec<_>>();
    for index in indices {
        data.extend(index.to_le_bytes());
    }
    json["buffers"][0] = serde_json::json!({"byteLength":data.len(),"uri":format!("data:application/octet-stream;base64,{}",base64::engine::general_purpose::STANDARD.encode(&data))});
    json["bufferViews"][0]["byteLength"] = serde_json::json!(points.len() * 12);
    json["bufferViews"][1]["byteOffset"] = serde_json::json!(points.len() * 12);
    json["bufferViews"][1]["byteLength"] = serde_json::json!(indices.len() * 2);
    json["accessors"][0]["count"] = serde_json::json!(points.len());
    json["accessors"][0]["min"] = serde_json::json!(std::array::from_fn::<_, 3, _>(|a| points
        .iter()
        .map(|p| p[a])
        .fold(f32::INFINITY, f32::min)));
    json["accessors"][0]["max"] = serde_json::json!(std::array::from_fn::<_, 3, _>(|a| points
        .iter()
        .map(|p| p[a])
        .fold(f32::NEG_INFINITY, f32::max)));
    json["accessors"][1]["count"] = serde_json::json!(indices.len());
    if unlit {
        json["materials"][0]["extensions"] = serde_json::json!({"KHR_materials_unlit":{}});
        json["extensionsUsed"] = serde_json::json!(["KHR_materials_unlit"]);
    }
    json["materials"][0]["alphaMode"] = serde_json::json!(mode);
    let path = std::env::temp_dir().join(format!(
        "omv-plane-reference-{}-{}.gltf",
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    std::fs::write(&path, serde_json::to_vec(&json).unwrap()).unwrap();
    layer.asset = openmapvideo_model3d::model_asset::Asset::import(&path)
        .unwrap()
        .0;
    std::fs::remove_file(path).unwrap();
    layer.meters_per_unit = 1.;
    layer
}
#[test]
fn attachment_video_audio_intersects_visible_parent_segments_without_restarting_source() {
    let mut p = project();
    if let Layer::Overlay { media, end, .. } = &mut p.layers[1] {
        media.video = Some(crate::video::VideoClip {
            path: "test.mkv".into(),
            duration: 20.,
            trim: 0.5,
            speed: 2.,
            has_audio: true,
            muted: false,
            ..Default::default()
        });
        *end = 8.;
    }
    let Layer::Model(model) = &mut p.layers[0] else {
        panic!()
    };
    model.start = 1.;
    model.end = 3.;
    let clips = p.playback_audio();
    assert_eq!(clips.len(), 1);
    assert_eq!(
        (clips[0].start, clips[0].trim, clips[0].used),
        (1., 2.5, 4.)
    );
    assert!(crate::timeline::split_layer(&mut p, 0, 2.));
    assert_eq!(p.playback_audio(), clips);
    p.meta_mut(0).hidden = true;
    let clips = p.playback_audio();
    assert_eq!(
        (clips[0].start, clips[0].trim, clips[0].used),
        (2., 4.5, 2.)
    );
    p.meta_mut(1).hidden = true;
    assert!(p.playback_audio().is_empty());
}
#[test]
fn attachment_raster_fit_warp_wipe_and_frame_cache_preserve_source_masks() {
    use crate::media::{Fit, MediaStyle};
    let image = image::RgbaImage::from_pixel(8, 4, image::Rgba([255, 0, 0, 255]));
    let mut style = MediaStyle {
        fit: Fit::Contain,
        ..Default::default()
    };
    let fit = raster_content(image.clone(), &style, [1., 1.], 1.).unwrap();
    assert_eq!(fit.dimensions(), (8, 8));
    assert_eq!(fit.get_pixel(4, 0)[3], 0);
    assert_eq!(fit.get_pixel(4, 3)[0], 255);
    style.fit = Fit::Cover;
    let fill = raster_content(image.clone(), &style, [1., 1.], 1.).unwrap();
    assert!(fill.pixels().all(|p| p[3] == 255));
    style.fit = Fit::Stretch;
    let wipe = raster_content(image.clone(), &style, [2., 1.], 0.5).unwrap();
    assert!(
        wipe.enumerate_pixels()
            .all(|(x, _, p)| p[3] == if x < 4 { 255 } else { 0 })
    );
    style.warp.corners = [[0.25, 0.], [0.75, 0.], [0.75, 1.], [0.25, 1.]];
    let warp = raster_content(image, &style, [2., 1.], 1.).unwrap();
    assert_eq!(warp.get_pixel(0, 1)[3], 0);
    assert_eq!(warp.get_pixel(3, 1)[3], 255);
    let mut p = project();
    p.layers[1] = image_layer([0, 255, 0, 255]);
    let mut cache = ContentCache::default();
    let video = crate::video::Cache::default();
    let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800., 600.));
    let draw = |cache: &mut ContentCache, p: &Project, time| {
        cache
            .draw(
                p,
                1,
                time,
                evaluate(p, 1, time, &view()).unwrap().unwrap(),
                &view(),
                &video,
                rect,
                480000,
                0,
            )
            .unwrap()
            .unwrap()
    };
    let a = draw(&mut cache, &p, 1.);
    let b = draw(&mut cache, &p, 1.);
    assert!(Arc::ptr_eq(
        a.image.as_ref().unwrap(),
        b.image.as_ref().unwrap()
    ));
    p.meta_mut(1)
        .model_attachment
        .as_mut()
        .unwrap()
        .settings
        .opacity = 0.25;
    let c = draw(&mut cache, &p, 1.);
    assert_eq!(c.opacity, 0.25);
    assert!(Arc::ptr_eq(
        a.image.as_ref().unwrap(),
        c.image.as_ref().unwrap()
    ));
    if let Layer::Overlay { media, .. } = &mut p.layers[1] {
        media.key = Some(crate::media::ColorKey {
            color: [0, 255, 0],
            tolerance: 0.01,
            softness: 0.01,
        });
    }
    let d = draw(&mut cache, &p, 1.);
    assert!(
        d.image
            .unwrap()
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .all(|p| p[3] == 0)
    );
}
#[test]
fn attachment_surface_frame_follows_rigid_pose_and_bad_triangle_fails() {
    let mut p = project();
    p.layers[0] = Layer::Model(crate::model3d::fixture_embedded(None));
    attach(&mut p, 1, 0, 1.).unwrap();
    let anchor = openmapvideo_model3d::model_surface_query::Anchor {
        node: 0,
        mesh: 0,
        primitive: 0,
        triangle: 0,
        weights: [0.25, 0.25, 0.5],
        side: Default::default(),
    };
    let a = p.meta_mut(1).model_attachment.as_mut().unwrap();
    a.settings.orientation = Orientation::Fixed;
    if let Source::Model { mount, .. } = &mut a.source {
        *mount = Mount::Surface(anchor);
    }
    let first = evaluate(&p, 1, 0.5, &view()).unwrap().unwrap();
    let next = evaluate(&p, 1, 1.5, &view()).unwrap().unwrap();
    near(
        next.plane.w_axis.truncate() - first.plane.w_axis.truncate(),
        DVec3::X * 150.,
    );
    let a = p.meta_mut(1).model_attachment.as_mut().unwrap();
    if let Source::Model { mount, .. } = &mut a.source {
        *mount = Mount::Surface(openmapvideo_model3d::model_surface_query::Anchor {
            triangle: 999,
            ..anchor
        });
    }
    assert!(evaluate(&p, 1, 1., &view()).is_err());
}
#[test]
fn footage_with_followers_cannot_move_into_3d_and_leave_them_on_the_old_plane() {
    let mut p = project();
    p.meta_mut(1).model_attachment = None;
    let video = crate::video::VideoClip {
        duration: 8.,
        asset_id: crate::tracking::AssetId::new(),
        ..Default::default()
    };
    let asset = video.asset_id.clone();
    if let Layer::Overlay { media, .. } = &mut p.layers[1] {
        media.video = Some(video);
    }
    p.layers
        .push(Layer::new_title("Follower".into(), [0.5, 0.5], 0.));
    p.ensure_ids();
    let track = p
        .tracking
        .insert(crate::tracking::Track {
            asset,
            corrections: vec![crate::tracking::Sample {
                time: 1.,
                ..Default::default()
            }],
            ..Default::default()
        })
        .unwrap();
    let binding = crate::tracking::Binding {
        owner: p.meta(1).id,
        track,
        ..Default::default()
    };
    p.meta_mut(2).attachment = Some(binding.clone());
    p.validate_attachments();
    assert!(p.meta(2).attachment.is_some());
    assert!(crate::tracking::source_at(&p, &binding, 1.).is_some());
    let before = p.clone();
    assert!(attach(&mut p, 1, 0, 1.).is_err());
    assert_eq!(before, p);
    // Imported/programmatic dual-plane references must also fail closed at evaluation.
    p.meta_mut(1).model_attachment = Some(Attachment {
        source: Source::Model {
            parent: p.meta(0).id,
            segments: vec![],
            digest: match &p.layers[0] {
                Layer::Model(m) => m.asset.digest.clone(),
                _ => unreachable!(),
            },
            mount: Mount::Roof,
        },
        settings: Default::default(),
    });
    assert!(crate::tracking::source_at(&p, &binding, 1.).is_none());
}
#[test]
fn keep_split_parent_promotes_saved_segment_and_never_adopts_a_duplicate() {
    let mut p = project();
    let owner = p.meta(0).id;
    assert!(crate::timeline::split_layer(&mut p, 0, 2.));
    let segment = p.meta(1).id;
    let expected = evaluate(&p, 2, 3., &view()).unwrap().unwrap();
    assert!(crate::tracking::delete_owner(
        &mut p,
        owner,
        crate::tracking::DeleteMode::KeepSegments,
        3.,
        &view(),
        egui::Rect::NOTHING
    ));
    let binding = p.meta(1).model_attachment.unwrap();
    assert!(binding.contains_parent(segment));
    assert!(!binding.contains_parent(owner));
    assert!(
        expected
            .plane
            .abs_diff_eq(evaluate(&p, 1, 3., &view()).unwrap().unwrap().plane, 1e-8)
    );
    let mut clipboard = crate::timeline::Clipboard::default();
    clipboard.copy(&p, crate::timeline::Selection::Layer(0));
    clipboard.paste(&mut p, 0.);
    p.meta_mut(0).hidden = true;
    assert!(evaluate(&p, 1, 1., &view()).unwrap().is_none());
    assert!(evaluate(&p, 1, 3., &view()).unwrap().is_none());
}
#[test]
fn content_cache_bounds_planes_targets_and_keeps_cached_frames_after_bad_sources() {
    let mut p = project();
    p.layers[1] = image_layer([0, 255, 0, 255]);
    let attachment = p.meta(1).model_attachment.unwrap();
    for _ in 1..33 {
        p.layers.push(image_layer([0, 255, 0, 255]));
    }
    p.ensure_ids();
    for index in 1..p.layers.len() {
        p.meta_mut(index).model_attachment = Some(attachment.clone());
    }
    let mut cache = ContentCache::default();
    let video = crate::video::Cache::default();
    let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800., 600.));
    let draw = |cache: &mut ContentCache, p: &Project, index, pixels| {
        cache.draw(
            p,
            index,
            1.,
            evaluate(p, index, 1., &view()).unwrap().unwrap(),
            &view(),
            &video,
            rect,
            pixels,
            0,
        )
    };
    for index in 1..=32 {
        assert!(draw(&mut cache, &p, index, 1).unwrap().is_some());
    }
    assert!(draw(&mut cache, &p, 33, 1).is_err());
    assert_eq!(cache.stats().0, 32);
    assert!(draw(&mut cache, &p, 1, 32 * 1024 * 1024).is_err());
    let old = draw(&mut cache, &p, 1, 1).unwrap().unwrap().image.unwrap();
    let Layer::Overlay { png_base64, .. } = &mut p.layers[1] else {
        panic!()
    };
    let source = std::mem::replace(png_base64, "broken".into());
    assert!(draw(&mut cache, &p, 1, 1).is_err());
    let Layer::Overlay { png_base64, .. } = &mut p.layers[1] else {
        panic!()
    };
    *png_base64 = source;
    assert!(Arc::ptr_eq(
        &old,
        &draw(&mut cache, &p, 1, 1).unwrap().unwrap().image.unwrap()
    ));
}
#[test]
fn billboard_behind_camera_and_far_globe_anchor_are_hidden_without_export_errors() {
    let mut p = project();
    p.meta_mut(1)
        .model_attachment
        .as_mut()
        .unwrap()
        .settings
        .offset = [0., 1e6, 0.];
    assert!(evaluate(&p, 1, 1., &view()).unwrap().is_none());
    p.meta_mut(1)
        .model_attachment
        .as_mut()
        .unwrap()
        .settings
        .offset = [0.; 3];
    let Layer::Model(model) = &mut p.layers[0] else {
        panic!()
    };
    model.anchor = [180., 0.];
    let globe = crate::geo::View::new(
        &Camera {
            center: [0., 0.],
            zoom: 2.,
            pitch: 0.,
            bearing: 0.,
        },
        [800., 600.],
        true,
    );
    assert!(evaluate(&p, 1, 1., &globe).unwrap().is_none());
}
