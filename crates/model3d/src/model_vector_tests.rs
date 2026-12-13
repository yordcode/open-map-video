use super::*;
use egui::{
    Color32, ColorImage, Pos2, Rect,
    epaint::{ClippedPrimitive, Mesh, Primitive},
    vec2,
};
fn frame() -> VectorFrame {
    let mut mesh = Mesh::default();
    mesh.add_rect_with_uv(
        Rect::from_min_size(Pos2::ZERO, vec2(64., 32.)),
        Rect::from_min_max(Pos2::ZERO, Pos2::new(1., 1.)),
        Color32::WHITE,
    );
    VectorFrame {
        size: [64, 32],
        jobs: vec![ClippedPrimitive {
            clip_rect: Rect::from_min_size(Pos2::ZERO, vec2(64., 32.)),
            primitive: Primitive::Mesh(mesh),
        }]
        .into(),
        textures: std::collections::BTreeMap::from([(
            egui::TextureId::default(),
            VectorTexture {
                image: Arc::new(ColorImage::filled([1, 1], Color32::from_rgb(0, 255, 0))),
                options: egui::TextureOptions::LINEAR,
            },
        )]),
    }
}
#[test]
fn vector_snapshots_validate_complete_meshes_textures_and_bounded_resources() {
    let source = frame();
    source.validate().unwrap();
    assert!(source.byte_cost().unwrap() > 64 * 32 * 8);
    let mut invalid = source.clone();
    invalid.size = [0, 32];
    assert!(invalid.validate().is_err());
    let mut invalid = source.clone();
    invalid.textures.clear();
    assert!(invalid.validate().is_err());
    let mut invalid = source.clone();
    let mut jobs = invalid.jobs.to_vec();
    let Primitive::Mesh(mesh) = &mut jobs[0].primitive else {
        panic!()
    };
    mesh.indices[0] = 100;
    invalid.jobs = jobs.into();
    assert!(invalid.validate().is_err());
    let mut invalid = source.clone();
    let mut jobs = invalid.jobs.to_vec();
    let Primitive::Mesh(mesh) = &mut jobs[0].primitive else {
        panic!()
    };
    mesh.vertices[0].uv.x = f32::NAN;
    invalid.jobs = jobs.into();
    assert!(invalid.validate().is_err());
    let mut invalid = source.clone();
    invalid.size = [4096, 4096];
    assert!(invalid.validate().is_err());
    let mut invalid = source.clone();
    invalid
        .textures
        .get_mut(&egui::TextureId::default())
        .unwrap()
        .image = Arc::new(ColorImage {
        size: [2, 1],
        source_size: vec2(2., 1.),
        pixels: vec![Color32::WHITE],
    });
    assert!(invalid.validate().is_err());
}
#[test]
fn vector_texture_deltas_snapshot_partial_updates_without_mutating_previous_frames() {
    let mut cache = TextureSnapshots::default();
    let source = frame();
    let jobs = source.jobs.to_vec();
    let id = egui::TextureId::default();
    let mut delta = egui::TexturesDelta::default();
    delta.set.insert(
        id,
        vec![egui::epaint::ImageDelta::full(
            egui::ColorImage::filled([2, 2], egui::Color32::RED),
            egui::TextureOptions::LINEAR,
        )]
        .into(),
    );
    let first = cache.frame([64, 32], jobs.clone(), &delta);
    delta.clear();
    let first = first.unwrap();
    assert_eq!(first.textures[&id].image.pixels[0], egui::Color32::RED);
    delta.set.insert(
        id,
        vec![egui::epaint::ImageDelta::partial(
            [0, 0],
            egui::ColorImage::filled([1, 1], egui::Color32::BLUE),
            egui::TextureOptions::LINEAR,
        )]
        .into(),
    );
    let second = cache.frame([64, 32], jobs.clone(), &delta);
    delta.clear();
    let second = second.unwrap();
    assert_eq!(second.textures[&id].image.pixels[0], egui::Color32::BLUE);
    assert_eq!(first.textures[&id].image.pixels[0], egui::Color32::RED);
    delta.set.insert(
        id,
        vec![egui::epaint::ImageDelta::partial(
            [2, 0],
            egui::ColorImage::filled([1, 1], egui::Color32::GREEN),
            egui::TextureOptions::LINEAR,
        )]
        .into(),
    );
    assert!(cache.frame([64, 32], jobs.clone(), &delta).is_err());
    delta.clear();
    let unchanged = cache.frame([64, 32], jobs, &delta).unwrap();
    assert!(Arc::ptr_eq(
        &second.textures[&id].image,
        &unchanged.textures[&id].image
    ));
    delta.clear();
}
