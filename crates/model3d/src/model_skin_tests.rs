use super::*;
use crate::model_surface_query::{Anchor, sample};

#[path = "../tests/fixtures/skinned_triangle.rs"]
mod skinned_triangle;

#[test]
fn two_joint_bend_matches_baked_vertices_and_surface_anchors() {
    for morph in [false, true] {
        let model = load_animated_bytes(&skinned_triangle::embedded(None, morph), None).unwrap();
        let packed = load_animated_bytes(&pack(&model).unwrap(), None).unwrap();
        for time in [0., 1., 2., 0.5] {
            let pose = model.animated_pose(0, time).unwrap();
            let baked =
                load_bytes(&skinned_triangle::embedded(Some(time as f32), morph), None).unwrap();
            for (actual, expected) in pose.bounds.into_iter().zip(baked.bounds) {
                assert!(
                    actual.abs_diff_eq(expected, 1e-5),
                    "{time}: {actual} vs {expected}"
                );
            }
            for weights in [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.], [0.25, 0.35, 0.4]] {
                let anchor = Anchor {
                    node: 0,
                    mesh: 0,
                    primitive: 0,
                    triangle: 0,
                    weights,
                    side: Default::default(),
                };
                let got = sample(&model, &pose.instances, &anchor).unwrap();
                let expected = sample(&baked, &baked.instances, &anchor).unwrap();
                assert!(
                    got.position.abs_diff_eq(expected.position, 1e-5),
                    "{time}: {got:?} vs {expected:?}"
                );
                assert!(got.normal.abs_diff_eq(expected.normal, 1e-5));
                let pose = packed.animated_pose(0, time).unwrap();
                assert_eq!(got, sample(&packed, &pose.instances, &anchor).unwrap());
            }
        }
        if !morph {
            use crate::model_surface_query::{Query, raycast};
            let camera = Mat4::from_cols_array_2d(&[
                [1., 0., 0., 0.],
                [0., 1., 0., 0.],
                [0., 0., -0.1, 0.],
                [0., 0., 0.5, 1.],
            ]);
            let query = Query {
                ndc: [0.85, 0.97],
                size: [320, 320],
            };
            let before = model.animated_pose(0, 0.).unwrap();
            let after = model.animated_pose(0, 2.).unwrap();
            assert!(
                raycast(&model, &before.instances, camera, query)
                    .unwrap()
                    .is_none()
            );
            assert_eq!(
                raycast(&model, &after.instances, camera, query)
                    .unwrap()
                    .unwrap()
                    .anchor
                    .triangle,
                0
            );
        }
    }
}

#[test]
fn static_skin_without_inverse_bind_matrices_uses_joint_worlds() {
    let (mut json, bytes) = skinned_triangle::source(None, false);
    json.as_object_mut().unwrap().remove("animations");
    json["skins"][0]
        .as_object_mut()
        .unwrap()
        .remove("inverseBindMatrices");
    json["nodes"][0]["scale"] = serde_json::json!([0., 0., 0.]);
    json["nodes"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({"mesh":0,"translation":[10.,0.,0.]}));
    json["scenes"][0]["nodes"] = serde_json::json!([0, 1, 4]);
    let model = load_bytes(&tests::glb(json, bytes), None).unwrap();
    let vertex = |node| Anchor {
        node,
        mesh: 0,
        primitive: 0,
        triangle: 0,
        weights: [0., 0., 1.],
        side: Default::default(),
    };
    let skin = sample(&model, &model.instances, &vertex(0)).unwrap();
    let rigid = sample(&model, &model.instances, &vertex(4)).unwrap();
    assert_eq!(skin.position.to_array(), [0., 3., 0.]);
    assert_eq!(rigid.position.to_array(), [10., 2., 0.]);
}

#[test]
fn quantized_influences_across_sets_are_normalized_together() {
    use serde_json::json;
    let (mut json, mut bytes) = skinned_triangle::source(None, false);
    let attributes = &json["meshes"][0]["primitives"][0]["attributes"];
    let weights = attributes["WEIGHTS_0"].as_u64().unwrap() as usize;
    let view = json["accessors"][weights]["bufferView"].as_u64().unwrap() as usize;
    let offset = json["bufferViews"][view]["byteOffset"].as_u64().unwrap() as usize;
    bytes[offset..offset + 12].copy_from_slice(&[255, 0, 0, 0, 128, 0, 0, 0, 255, 0, 0, 0]);
    json["accessors"][weights]["componentType"] = json!(5121);
    json["accessors"][weights]["normalized"] = json!(true);
    let mut append = |data: &[u8], normalized| {
        let view = json["bufferViews"].as_array().unwrap().len();
        json["bufferViews"]
            .as_array_mut()
            .unwrap()
            .push(json!({"buffer":0,"byteOffset":bytes.len(),"byteLength":data.len()}));
        bytes.extend_from_slice(data);
        let number = json["accessors"].as_array().unwrap().len();
        json["accessors"].as_array_mut().unwrap().push(json!({"bufferView":view,"componentType":5121,"count":3,"type":"VEC4","normalized":normalized}));
        number
    };
    let joints = append(&[0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0], false);
    let weights = append(&[0, 0, 0, 0, 127, 0, 0, 0, 0, 0, 0, 0], true);
    json["meshes"][0]["primitives"][0]["attributes"]["JOINTS_1"] = json!(joints);
    json["meshes"][0]["primitives"][0]["attributes"]["WEIGHTS_1"] = json!(weights);
    json["buffers"][0]["byteLength"] = json!(bytes.len());
    let model = load_animated_bytes(&tests::glb(json, bytes), None).unwrap();
    let pose = model.animated_pose(0, 2.).unwrap();
    let point = sample(
        &model,
        &pose.instances,
        &Anchor {
            node: 0,
            mesh: 0,
            primitive: 0,
            triangle: 0,
            weights: [0., 1., 0.],
            side: Default::default(),
        },
    )
    .unwrap();
    assert!((point.position.y - 2. * (127. / 255.)).abs() < 1e-5);
}

#[test]
fn invalid_skin_data_is_rejected_during_import() {
    for case in [
        "duplicate joint",
        "out of scene",
        "joint index",
        "missing weights",
        "zero weights",
        "inverse count",
        "inverse row",
    ] {
        use serde_json::json;
        let (mut json, mut bytes) = skinned_triangle::source(None, false);
        let attributes = &json["meshes"][0]["primitives"][0]["attributes"];
        let offset = |accessor: &serde_json::Value| {
            let index = accessor.as_u64().unwrap() as usize;
            let view = json["accessors"][index]["bufferView"].as_u64().unwrap() as usize;
            json["bufferViews"][view]["byteOffset"].as_u64().unwrap() as usize
        };
        let joint_offset = offset(&attributes["JOINTS_0"]);
        let weight_offset = offset(&attributes["WEIGHTS_0"]);
        let inverse = json["skins"][0]["inverseBindMatrices"].as_u64().unwrap() as usize;
        let inverse_offset = offset(&json!(inverse));
        match case {
            "duplicate joint" => json["skins"][0]["joints"] = json!([2, 2]),
            "out of scene" => json["nodes"][1]["children"] = json!([2]),
            "joint index" => bytes[joint_offset] = 2,
            "missing weights" => {
                json["meshes"][0]["primitives"][0]["attributes"]
                    .as_object_mut()
                    .unwrap()
                    .remove("WEIGHTS_0");
            }
            "zero weights" => bytes[weight_offset..weight_offset + 4].fill(0),
            "inverse count" => json["accessors"][inverse]["count"] = json!(1),
            "inverse row" => bytes[inverse_offset + 12..inverse_offset + 16]
                .copy_from_slice(&0.25f32.to_le_bytes()),
            _ => unreachable!(),
        }
        assert!(
            load_animated_bytes(&tests::glb(json, bytes), None).is_err(),
            "{case}"
        );
    }
}
