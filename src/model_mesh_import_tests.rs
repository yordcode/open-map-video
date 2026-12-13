#[test]
fn imports_ascii_and_binary_stl_identically_including_solid_binary_header() {
    use openmapvideo_model3d::model_asset::Asset;

    let folder = tempfile::tempdir().unwrap();
    let ascii = folder.path().join("facet-ascii.stl");
    std::fs::write(
        &ascii,
        "solid sample
  facet normal 0 0 1
    outer loop
      vertex 0 0 0
      vertex 2 0 0
      vertex 0 1 0
    endloop
  endfacet
endsolid sample
",
    )
    .unwrap();
    let image = folder.path().join("facet-binary.STL");
    let mut bytes = vec![0; 80];
    bytes[..12].copy_from_slice(b"solid binary");
    bytes.extend(1u32.to_le_bytes());
    for value in [0.0f32, 0., 1., 0., 0., 0., 2., 0., 0., 0., 1., 0.] {
        bytes.extend(value.to_le_bytes());
    }
    bytes.extend(0u16.to_le_bytes());
    std::fs::write(&image, &bytes).unwrap();
    let (asset, binary) = Asset::import_animated(&image).unwrap();
    let (_, ascii) = Asset::import(&ascii).unwrap();
    assert_eq!(ascii.meshes, binary.meshes);
    assert_eq!(binary.meshes[0][0].indices, [0, 1, 2]);
    std::fs::remove_file(image).unwrap();
    assert_eq!(asset.load().unwrap().meshes, binary.meshes);
    let broken = folder.path().join("short.stl");
    std::fs::write(&broken, &bytes[..bytes.len() - 1]).unwrap();
    assert!(Asset::import(&broken).is_err());
}

#[test]
fn imports_ascii_and_both_binary_ply_orders_with_colors_and_concave_faces() {
    use openmapvideo_model3d::model_asset::{AlphaMode, Asset};

    let folder = tempfile::tempdir().unwrap();
    let mut models = Vec::new();
    for (format, endian) in [
        ("ascii", None),
        ("binary_little_endian", Some(true)),
        ("binary_big_endian", Some(false)),
    ] {
        let path = folder.path().join(format!("{format}.ply"));
        let mut bytes = format!(
            "ply\nformat {format} 1.0
comment test face before vertex and mixed property order
element face 1
property list uchar uint vertex_indices
property uchar group
element vertex 5
property float z
property uchar red
property float x
property uchar green
property float y
property uchar blue
property uchar alpha
element edge 1
property int vertex1
property int vertex2
end_header\n"
        )
        .into_bytes();
        let vertices = [(0.0f32, 0.0f32), (2., 0.), (2., 2.), (1., 1.), (0., 2.)];
        if let Some(little) = endian {
            let f32_bytes = |n: f32| {
                if little {
                    n.to_le_bytes()
                } else {
                    n.to_be_bytes()
                }
            };
            let u32_bytes = |n: u32| {
                if little {
                    n.to_le_bytes()
                } else {
                    n.to_be_bytes()
                }
            };
            bytes.push(5);
            for i in 0..5 {
                bytes.extend(u32_bytes(i));
            }
            bytes.push(9);
            for (x, z) in vertices {
                bytes.extend(f32_bytes(z));
                bytes.push(255);
                bytes.extend(f32_bytes(x));
                bytes.push(128);
                bytes.extend(f32_bytes(0.));
                bytes.extend([64, 160]);
            }
            bytes.extend(u32_bytes(0));
            bytes.extend(u32_bytes(1));
        } else {
            bytes.extend(b"5 0 1 2 3 4 9\n");
            for (x, z) in vertices {
                bytes.extend(format!("{z} 255 {x} 128 0 64 160\n").as_bytes());
            }
            bytes.extend(b"0 1\n");
        }
        std::fs::write(&path, bytes).unwrap();
        let (asset, model) = Asset::import_animated(&path).unwrap();
        let primitive = &model.meshes[0][0];
        assert_eq!(primitive.indices.len(), 9);
        assert_eq!(primitive.alpha, AlphaMode::Blend);
        let [red, green, blue, alpha] = primitive.vertices[0].color;
        assert_eq!(red, 1.);
        assert!(green > blue && blue > 0.);
        assert!((alpha - 160. / 255.).abs() < 1e-6);
        std::fs::remove_file(path).unwrap();
        assert_eq!(asset.load().unwrap().meshes, model.meshes);
        models.push(model.meshes);
    }
    assert_eq!(models[0], models[1]);
    assert_eq!(models[1], models[2]);
}

#[test]
fn ply_rejects_a_missing_face_and_malformed_list_data() {
    use openmapvideo_model3d::model_asset::Asset;

    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("bad.ply");
    let prefix = "ply\nformat ascii 1.0\nelement vertex 3\nproperty float x\nproperty float y\nproperty float z\n";
    let vertices = "0 0 0\n1 0 0\n0 1 0\n";
    std::fs::write(&file, format!("{prefix}end_header\n{vertices}")).unwrap();
    assert!(
        Asset::import(&file)
            .err()
            .unwrap()
            .to_string()
            .contains("no polygon faces")
    );
    let faces = "element face 1\nproperty list uint int vertex_indices\nend_header\n";
    for face in ["2049 0 1 2\n", "3 0 1\n", "3 0 1 20\n"] {
        std::fs::write(&file, format!("{prefix}{faces}{vertices}{face}")).unwrap();
        assert!(Asset::import(&file).is_err());
    }
}
