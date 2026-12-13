use base64::Engine as _;
use serde_json::{Value, json};

pub fn source(baked: Option<f32>, morph: bool) -> (Value, Vec<u8>) {
    let mut json = json!({
        "asset":{"version":"2.0"},
        "extensionsUsed":["KHR_materials_unlit"],
        "materials":[{"doubleSided":true,"extensions":{"KHR_materials_unlit":{}},
            "pbrMetallicRoughness":{"baseColorFactor":[0.92,0.06,0.04,1.0]}}],
        "scenes":[{"nodes":[0]}],"scene":0,
        "nodes":[{"mesh":0}],
        "meshes":[{"primitives":[{"attributes":{"POSITION":0},"material":0}]}],
        "bufferViews":[],"accessors":[],"buffers":[{}]
    });
    let mut bytes = Vec::new();
    let mut append = |data: &[u8], count, dimensions, component| {
        while !bytes.len().is_multiple_of(4) {
            bytes.push(0);
        }
        let offset = bytes.len();
        bytes.extend_from_slice(data);
        let views = json["bufferViews"].as_array_mut().unwrap();
        let view = views.len();
        views.push(json!({"buffer":0,"byteOffset":offset,"byteLength":data.len()}));
        let accessors = json["accessors"].as_array_mut().unwrap();
        let index = accessors.len();
        accessors.push(
            json!({"bufferView":view,"componentType":component,"count":count,"type":dimensions}),
        );
        index
    };
    let float_bytes = |data: &[f32]| {
        data.iter()
            .flat_map(|v| v.to_le_bytes())
            .collect::<Vec<_>>()
    };
    let vertices = if let Some(time) = baked {
        let (s, c) = (time * std::f32::consts::FRAC_PI_4).sin_cos();
        let top = if morph { 1. + 0.25 * time } else { 1. };
        [
            -1.,
            0.,
            0.,
            (1. + c + s) * 0.5,
            (1. + s - c) * 0.5,
            0.,
            -s * top,
            1. + c * top,
            0.,
        ]
    } else {
        [-1., 0., 0., 1., 0., 0., 0., 2., 0.]
    };
    append(&float_bytes(&vertices), 3, "VEC3", 5126);
    if baked.is_none() {
        let joints = append(&[0, 0, 0, 0, 0, 1, 0, 0, 1, 0, 0, 0], 3, "VEC4", 5121);
        let weights = append(
            &float_bytes(&[1., 0., 0., 0., 0.5, 0.5, 0., 0., 1., 0., 0., 0.]),
            3,
            "VEC4",
            5126,
        );
        let mut matrices = [0.; 32];
        for i in [0, 5, 10, 15, 16, 21, 26, 31] {
            matrices[i] = 1.;
        }
        matrices[29] = -1.;
        let bind = append(&float_bytes(&matrices), 2, "MAT4", 5126);
        let time = append(&float_bytes(&[0., 2.]), 2, "SCALAR", 5126);
        let q = std::f32::consts::FRAC_1_SQRT_2;
        let rotation = append(
            &float_bytes(&[0., 0., 0., 1., 0., 0., q, q]),
            2,
            "VEC4",
            5126,
        );
        let morph_delta = morph.then(|| {
            append(
                &float_bytes(&[0., 0., 0., 0., 0., 0., 0., 0.5, 0.]),
                3,
                "VEC3",
                5126,
            )
        });
        let morph_weights = morph.then(|| append(&float_bytes(&[0., 1.]), 2, "SCALAR", 5126));
        json["accessors"][time]["min"] = json!([0.]);
        json["accessors"][time]["max"] = json!([2.]);
        json["nodes"] = json!([
            {"mesh":0,"skin":0,"translation":[5.,2.,1.]},
            {"children":[2,3]}, {}, {"translation":[0.,1.,0.]}
        ]);
        json["scenes"][0]["nodes"] = json!([0, 1]);
        json["skins"] = json!([{"skeleton":1,"joints":[2,3],"inverseBindMatrices":bind}]);
        json["meshes"][0]["primitives"][0]["attributes"]["JOINTS_0"] = json!(joints);
        json["meshes"][0]["primitives"][0]["attributes"]["WEIGHTS_0"] = json!(weights);
        json["animations"] = json!([{
            "name":"Bend",
            "samplers":[{"input":time,"output":rotation}],
            "channels":[{"sampler":0,"target":{"node":3,"path":"rotation"}}]
        }]);
        if let Some((delta, weights)) = morph_delta.zip(morph_weights) {
            json["meshes"][0]["primitives"][0]["targets"] = json!([{"POSITION":delta}]);
            json["accessors"][delta]["min"] = json!([0., 0., 0.]);
            json["accessors"][delta]["max"] = json!([0., 0.5, 0.]);
            json["animations"][0]["samplers"]
                .as_array_mut()
                .unwrap()
                .push(json!({"input":time,"output":weights}));
            json["animations"][0]["channels"]
                .as_array_mut()
                .unwrap()
                .push(json!({"sampler":1,"target":{"node":0,"path":"weights"}}));
        }
    }
    json["accessors"][0]["min"] = json!(
        (0..3)
            .map(|axis| vertices
                .iter()
                .skip(axis)
                .step_by(3)
                .copied()
                .reduce(f32::min)
                .unwrap())
            .collect::<Vec<_>>()
    );
    json["accessors"][0]["max"] = json!(
        (0..3)
            .map(|axis| vertices
                .iter()
                .skip(axis)
                .step_by(3)
                .copied()
                .reduce(f32::max)
                .unwrap())
            .collect::<Vec<_>>()
    );
    json["buffers"][0]["byteLength"] = json!(bytes.len());
    (json, bytes)
}

pub fn embedded(baked: Option<f32>, morph: bool) -> Vec<u8> {
    let (mut json, bytes) = source(baked, morph);
    json["buffers"][0]["uri"] = json!(format!(
        "data:application/octet-stream;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    ));
    serde_json::to_vec(&json).unwrap()
}
