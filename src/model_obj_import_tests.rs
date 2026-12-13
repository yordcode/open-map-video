#[test]
fn obj_worker_preserves_concave_faces_and_negative_indices() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("courtyard.OBJ");
    std::fs::write(
        &path,
        "o Courtyard
v 0 0 0
v 2 0 0
v 2 0 2
v 1 0 1
v 0 0 2
f -5 -4 -3 -2 -1
",
    )
    .unwrap();
    let mut job = super::ImportJob::start(path.clone());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let (asset, model) = loop {
        if let Some(result) = job.poll() {
            break result.unwrap();
        }
        assert!(std::time::Instant::now() < deadline, "OBJ worker timed out");
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    assert_eq!(asset.name, "courtyard.OBJ");
    assert_eq!(model.instances.len(), 1);
    let part = &model.meshes[0][0];
    let signed_area: f32 = part
        .indices
        .as_chunks::<3>()
        .0
        .iter()
        .map(|triangle| {
            let [a, b, c] = triangle.map(|i| glam::Vec3::from(part.vertices[i as usize].position));
            let area = (b - a).cross(c - a).y / 2.;
            assert!(area < 0., "OBJ winding changed");
            area
        })
        .sum();
    assert_eq!(part.indices.len(), 9);
    assert!((signed_area + 3.).abs() < 1e-6);
    std::fs::remove_file(path).unwrap();
    assert_eq!(asset.load_animated().unwrap().meshes, model.meshes);
}

#[test]
fn obj_material_reads_relative_texture_and_embeds_it() {
    use openmapvideo_model3d::model_asset::{AlphaMode, Asset};
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let path = root.join("market.obj");
    std::fs::create_dir_all(root.join("materials")).unwrap();
    std::fs::write(
        root.join("materials/stall.mtl"),
        "newmtl stall
Kd 0.8 0.6 0.5
Ke 0.1 0.2 0.3
d 0.8
map_Kd ../stall.png
",
    )
    .unwrap();
    image::RgbaImage::from_pixel(4, 4, image::Rgba([220, 120, 30, 255]))
        .save(root.join("stall.png"))
        .unwrap();
    std::fs::write(
        &path,
        "mtllib materials/stall.mtl
v 0 0 0
v 1 0 0
v 0 1 0
vt 0 0
vt 1 0
vt 0 1
vn 0 0 1
usemtl stall
f 1/1/1 2/2/1 3/3/1
",
    )
    .unwrap();
    let (asset, original) = Asset::import_animated(&path).unwrap();
    assert_eq!(original.images.len(), 1);
    let primitive = &original.meshes[0][0];
    assert_eq!(primitive.emissive, [0.1, 0.2, 0.3]);
    assert_eq!(primitive.alpha, AlphaMode::Blend);
    assert_eq!(primitive.vertices[0].uv, [0., 1.]);
    assert_eq!(primitive.vertices[2].uv, [0., 0.]);
    drop(dir);
    let portable = asset.load_animated().unwrap();
    assert_eq!(portable.images, original.images);
    assert_eq!(portable.meshes, original.meshes);
}

#[test]
fn obj_rejects_materials_and_textures_outside_the_asset_directory() {
    use openmapvideo_model3d::model_asset::Asset;

    let dir = tempfile::tempdir().unwrap();
    let parent = dir.path();
    let root = parent.join("asset");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(parent.join("outside.mtl"), "newmtl red\nKd 1 0 0\n").unwrap();
    image::RgbImage::from_pixel(2, 2, image::Rgb([200, 10, 20]))
        .save(parent.join("outside.png"))
        .unwrap();
    let path = root.join("shape.obj");
    let body = "v 0 0 0\nv 1 0 0\nv 0 1 0\nusemtl red\nf 1 2 3\n";
    std::fs::write(&path, format!("mtllib ../outside.mtl\n{body}")).unwrap();
    let error = Asset::import(&path)
        .err()
        .expect("Invalid OBJ accepted")
        .to_string();
    assert!(error.contains("escapes the asset directory"), "{error}");
    std::fs::write(
        root.join("inside.mtl"),
        "newmtl red\nmap_Kd ../outside.png\n",
    )
    .unwrap();
    std::fs::write(&path, format!("mtllib inside.mtl\n{body}")).unwrap();
    let error = Asset::import(&path)
        .err()
        .expect("Invalid OBJ accepted")
        .to_string();
    assert!(error.contains("escapes the asset directory"), "{error}");
    std::fs::write(&path, "v 0 0 0\nv 1 0 0\nf 1 2 99\n").unwrap();
    assert!(Asset::import(&path).is_err());
}
