use super::*;
use crate::project::{Ease, Layer, Project};
fn project(child: Layer) -> Project {
    let mut model = crate::model3d::fixture();
    model.end = 8.;
    let mut p = Project {
        layers: vec![Layer::Model(model), child],
        ..Default::default()
    };
    crate::timeline::set_span(&mut p.layers[1], 0., 8.);
    p.ensure_ids();
    p
}
fn same(
    a: &openmapvideo_model3d::model_panel::VectorFrame,
    b: &openmapvideo_model3d::model_panel::VectorFrame,
) {
    assert_eq!(a.size, b.size);
    assert_eq!(a.jobs.len(), b.jobs.len());
    for (a, b) in a.jobs.iter().zip(b.jobs.iter()) {
        assert_eq!(a.clip_rect, b.clip_rect);
        match (&a.primitive, &b.primitive) {
            (egui::epaint::Primitive::Mesh(a), egui::epaint::Primitive::Mesh(b)) => {
                assert_eq!(a.vertices, b.vertices);
                assert_eq!(a.indices, b.indices);
                assert_eq!(a.texture_id, b.texture_id);
            }
            _ => panic!(),
        }
    }
}
#[test]
fn styled_attachment_layout_is_saved_and_never_refits_during_animation() {
    let mut p = project(Layer::new_title("Stable title".into(), [0.3, 0.6], 0.));
    if let Layer::Title { anim, .. } = &mut p.layers[1] {
        *anim = crate::project::TextAnim::Pop;
    }
    crate::model_attachment::attach(&mut p, 1, 0, 1.).unwrap();
    let layout = p.meta(1).model_attachment.unwrap().settings.layout.unwrap();
    assert!(layout.valid());
    let mut cache = Styled::default();
    let early = cache.frame(&p, 1, 0.1, &layout).unwrap();
    let held = cache.frame(&p, 1, 2., &layout).unwrap();
    assert_eq!(early.size, held.size);
    assert_eq!(
        p.meta(1).model_attachment.unwrap().settings.layout,
        Some(layout.clone())
    );
    let restored: Project = serde_json::from_slice(&serde_json::to_vec(&p).unwrap()).unwrap();
    assert_eq!(p, restored);
    let expected = cache.frame(&p, 1, 3., &layout).unwrap();
    assert!(crate::timeline::split_layer(&mut p, 1, 2.));
    assert_eq!(p.meta(2).animation_span, Some([0., 8.]));
    same(&expected, &cache.frame(&p, 2, 3., &layout).unwrap());
    assert!(crate::timeline::trim_before(&mut p, 2.5));
    same(&expected, &cache.frame(&p, 1, 0.5, &layout).unwrap());
}
#[test]
fn textfx_property_keys_are_local_to_the_captured_origin_and_keep_their_clock() {
    let mut p = project(Layer::new_text_fx(&crate::project::TEXT_FX[0], [0.4, 0.5]));
    p.meta_mut(1)
        .transform
        .x
        .insert(crate::keyframes::Keyframe {
            time: 0.,
            value: 0.4,
            ease: Ease::Linear,
        });
    p.meta_mut(1)
        .transform
        .x
        .insert(crate::keyframes::Keyframe {
            time: 2.,
            value: 0.6,
            ease: Ease::Linear,
        });
    crate::model_attachment::attach(&mut p, 1, 0, 1.).unwrap();
    let layout = p.meta(1).model_attachment.unwrap().settings.layout.unwrap();
    let Layer::TextFx { pos, anchor, .. } = prepared(&p, 1, 1., &layout).unwrap() else {
        panic!()
    };
    assert!(anchor.is_none());
    assert!((pos[0] - 0.5).abs() < 1e-5);
    let Layer::TextFx { pos, .. } = prepared(&p, 1, 1.2, &layout).unwrap() else {
        panic!()
    };
    assert!((pos[0] - 0.52).abs() < 1e-5);
    let before = p.clone();
    let mut cache = Styled::default();
    cache.frame(&p, 1, 1.2, &layout).unwrap();
    assert_eq!(p, before);
    assert!(crate::timeline::split_layer(&mut p, 1, 1.));
    let Layer::TextFx {
        pos, start, end, ..
    } = prepared(&p, 2, 1.2, &layout).unwrap()
    else {
        panic!()
    };
    assert!((pos[0] - 0.52).abs() < 1e-5);
    assert_eq!((start, end), (0., 8.));
}
#[test]
fn every_existing_textfx_and_callout_style_produces_bounded_vector_content() {
    let mut cache = Styled::default();
    for preset in &crate::project::TEXT_FX {
        let p = project(Layer::new_text_fx(preset, [0.5, 0.5]));
        let layout = cache.measure(&p, 1, 3.).unwrap();
        let frame = cache.frame(&p, 1, 3., &layout).unwrap();
        frame.validate().unwrap();
        assert!(!frame.jobs.is_empty(), "TextFX {}", preset.name);
    }
    for preset in &crate::project::CALLOUTS {
        let p = project(Layer::new_callout_from(preset, [0., 0.]));
        let layout = cache.measure(&p, 1, 3.).unwrap();
        let frame = cache
            .frame(&p, 1, 3., &layout)
            .unwrap_or_else(|e| panic!("{}: {e:#}", preset.name));
        frame.validate().unwrap();
        assert!(!frame.jobs.is_empty(), "Callout {}", preset.name);
    }
}
#[test]
fn invalid_layout_or_large_text_is_rejected_without_editing_the_project() {
    let mut p = project(Layer::new_title("Title".into(), [0.5, 0.5], 0.));
    let before = p.clone();
    let mut cache = Styled::default();
    let mut layout = cache.measure(&p, 1, 1.).unwrap();
    layout.bounds[2] = layout.bounds[0];
    assert!(!layout.valid());
    assert!(cache.frame(&p, 1, 1., &layout).is_err());
    assert_eq!(p, before);
    if let Layer::Title { text, .. } = &mut p.layers[1] {
        *text = "a".repeat(10001);
    }
    assert!(cache.measure(&p, 1, 1.).is_err());
}

#[test]
fn mounted_motion_masks_the_saved_panel_and_survives_a_cut() {
    use crate::motion::{Cue, Curve, Effect};
    let mut p = project(Layer::new_title("Mounted motion".into(), [0.5, 0.5], 0.4));
    let settings = Cue {
        effect: Effect::Wipe,
        duration: 4.,
        curve: Curve::Linear,
        offset: None,
        ..Default::default()
    };
    p.meta_mut(1).motion.entrance = Some(settings);
    crate::model_attachment::attach(&mut p, 1, 0, 1.).unwrap();
    let layout = p.meta(1).model_attachment.unwrap().settings.layout.unwrap();
    let mut cache = Styled::default();
    let frame = cache.frame(&p, 1, 2., &layout).unwrap();
    assert!(!frame.jobs.is_empty());
    assert!(
        frame
            .jobs
            .iter()
            .all(|j| j.clip_rect.right() < frame.size[0] as f32 * 0.55)
    );
    assert!(cache.frame(&p, 1, 0., &layout).unwrap().jobs.is_empty());
    assert!(crate::timeline::split_layer(&mut p, 1, 1.));
    same(&frame, &cache.frame(&p, 2, 2., &layout).unwrap());
}

#[test]
fn mounted_sound_uses_parent_visibility_and_resumes_mid_tail() {
    use crate::motion::{
        Cue,
        sound::{Schedule, Sound},
    };
    let mut p = project(Layer::new_title("Bell".into(), [0.5, 0.5], 0.));
    p.meta_mut(1).motion.entrance = Some(Cue {
        sound: Some(Sound::Tap),
        offset: Some(1.9375),
        ..Default::default()
    });
    crate::model_attachment::attach(&mut p, 1, 0, 1.).unwrap();
    let original = Schedule::from_project(&p);
    assert!(!original.is_empty());
    assert!(crate::timeline::split_layer(&mut p, 0, 2.));
    p.meta_mut(0).hidden = true;
    let cropped = Schedule::from_project(&p);
    assert!(cropped.stream(1.9375).take(6000).all(|v| v == 0.));
    let tail: Vec<_> = cropped.stream(2.).collect();
    assert!(
        tail.iter().any(|x| x.abs() > 0.001) && tail == original.stream(2.).collect::<Vec<_>>()
    );
    p.meta_mut(1).hidden = true;
    assert!(Schedule::from_project(&p).is_empty());
}
