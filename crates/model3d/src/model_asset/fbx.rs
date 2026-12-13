//! Convert bounded FBX polygon scenes to the portable model format.
use super::{
    FILE_LIMIT,
    mesh::{Document, INDEX_LIMIT, Mesh, VERTEX_LIMIT},
    read_limited,
};
use anyhow::{Context, Result, ensure};
use serde_json::json;
use std::{collections::HashMap, path::Path};
use ufbx::{Material, MaterialMap, Texture};

mod animation;
mod blend;
mod skin;

const PRIMITIVE_LIMIT: usize = 4096;
const PARSER_MEMORY_LIMIT: usize = 96 * 1024 * 1024;

pub(super) fn convert(path: &Path) -> Result<Vec<u8>> {
    let path = path.canonicalize()?;
    let root = path.parent().context("FBX has no asset directory")?;
    let bytes = read_limited(&path)?;
    let scene = load_scene(&bytes)?;
    let mut document = Document::default();
    let mut parts = Vec::new();
    let mut nodes = Vec::new();
    let mut materials = HashMap::new();
    let mut meshes = HashMap::new();
    let mut deformers_by_mesh = HashMap::new();
    let mut skins = Vec::new();
    let mut blends = Vec::new();
    let mut budget = Budget::default();
    for node in &scene.nodes {
        let Some(mesh) = node.mesh.as_deref() else {
            continue;
        };
        let (skin_index, blend_index) = *match deformers_by_mesh.entry(mesh.element.element_id) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(entry) => {
                let skin = skin::Skin::read(mesh)?.map(|skin| {
                    let index = skins.len();
                    skins.push(skin);
                    index
                });
                let blend = blend::BlendShapes::read(mesh)?.map(|blend| {
                    let index = blends.len();
                    blends.push(blend);
                    index
                });
                entry.insert((skin, blend))
            }
        };
        let skin = skin_index.map(|index| &skins[index]);
        let blend = blend_index.map(|index| &blends[index]);
        let key = (
            mesh.element.element_id,
            node.materials
                .iter()
                .map(|material| material.element.element_id)
                .collect::<Vec<_>>(),
        );
        let mesh_index = if let Some(&index) = meshes.get(&key) {
            index
        } else {
            let mut primitives = Vec::new();
            for part in &mesh.material_parts {
                if part.num_triangles == 0 {
                    continue;
                }
                let source = node.materials.get(part.index as usize).map(AsRef::as_ref);
                let texture = source.and_then(base_texture);
                let geometry = build_mesh(mesh, part, texture, skin, blend, &mut budget)?;
                if geometry.indices.is_empty() {
                    continue;
                }
                let colored = !geometry.colors.is_empty();
                let vertex_alpha = geometry
                    .colors
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .any(|rgba| rgba[3] < 1.);
                let texture = (!geometry.texcoords.is_empty())
                    .then_some(texture)
                    .flatten();
                let key = (
                    source.map(|material| material.element.element_id),
                    colored,
                    vertex_alpha,
                    texture.is_some(),
                );
                let material = if let Some(&id) = materials.get(&key) {
                    id
                } else {
                    let id =
                        push_material(&mut document, root, source, texture, colored, vertex_alpha)?;
                    materials.insert(key, id);
                    id
                };
                primitives.push(document.primitive(geometry, material)?);
            }
            if primitives.is_empty() {
                continue;
            }
            let index = parts.len();
            let mut part = json!({"name":mesh.element.name.as_ref(),"primitives":primitives});
            if let Some(blend) = blend {
                part["weights"] = json!(blend.defaults().collect::<Vec<_>>());
            }
            parts.push(part);
            meshes.insert(key, index);
            index
        };
        ensure!(
            nodes.len() < PRIMITIVE_LIMIT,
            "FBX instance budget exceeded"
        );
        nodes.push(SceneInstance {
            node,
            mesh: mesh_index,
            skin: skin_index,
            blend: blend_index,
        });
    }
    ensure!(
        !parts.is_empty(),
        "FBX contains no renderable polygon faces"
    );
    animation::finish(document, &scene, nodes, parts, &skins, &blends)
}

struct SceneInstance<'a> {
    node: &'a ufbx::Node,
    mesh: usize,
    skin: Option<usize>,
    blend: Option<usize>,
}

fn load_scene(bytes: &[u8]) -> Result<ufbx::SceneRoot> {
    ufbx::load_memory(
        bytes,
        ufbx::LoadOpts {
            file_format: ufbx::FileFormat::Fbx,
            temp_allocator: parser_allocator(),
            result_allocator: parser_allocator(),
            node_depth_limit: 128,
            geometry_transform_handling: ufbx::GeometryTransformHandling::HelperNodes,
            inherit_mode_handling: ufbx::InheritModeHandling::HelperNodes,
            load_external_files: false,
            index_error_handling: ufbx::IndexErrorHandling::AbortLoading,
            generate_missing_normals: true,
            target_axes: ufbx::CoordinateAxes::right_handed_y_up(),
            target_unit_meters: 1.,
            ..Default::default()
        },
    )
    .map_err(|error| anyhow::anyhow!("Read FBX scene: {error:?}"))
}

fn parser_allocator() -> ufbx::AllocatorOpts {
    ufbx::AllocatorOpts {
        memory_limit: PARSER_MEMORY_LIMIT,
        ..Default::default()
    }
}

fn matrix(m: ufbx::Matrix) -> Result<[f32; 16]> {
    let gltf = [
        m.m00, m.m10, m.m20, 0., m.m01, m.m11, m.m21, 0., m.m02, m.m12, m.m22, 0., m.m03, m.m13,
        m.m23, 1.,
    ]
    .map(|v| v as f32);
    ensure!(
        gltf.iter().all(|v| v.is_finite()),
        "Invalid FBX node transform"
    );
    Ok(gltf)
}

#[derive(Default)]
struct Budget {
    vertices: usize,
    indices: usize,
    primitives: usize,
    influence_rows: usize,
    morph_rows: usize,
}

fn build_mesh(
    source: &ufbx::Mesh,
    part: &ufbx::MeshPart,
    texture: Option<&Texture>,
    skin: Option<&skin::Skin<'_>>,
    blend: Option<&blend::BlendShapes<'_>>,
    budget: &mut Budget,
) -> Result<Mesh> {
    budget.primitives += 1;
    let indices = part.num_triangles.saturating_mul(3);
    ensure!(
        budget.primitives <= PRIMITIVE_LIMIT && indices <= INDEX_LIMIT - budget.indices,
        "FBX mesh budget exceeded"
    );
    let uv = texture
        .filter(|texture| !texture.uv_set.is_empty())
        .and_then(|texture| {
            source
                .uv_sets
                .iter()
                .find(|set| set.name.as_ref() == texture.uv_set.as_ref())
        })
        .map_or(&source.vertex_uv, |set| &set.vertex_uv);
    let uv_transform = texture
        .filter(|texture| texture.has_uv_transform)
        .map(|texture| texture.uv_to_texture);
    let position = &source.vertex_position;
    let normal = &source.vertex_normal;
    let color = &source.vertex_color;
    let mut mesh = Mesh::default();
    if let Some(skin) = skin {
        mesh.influences.resize_with(skin.sets, Vec::new);
    }
    if let Some(blend) = blend {
        mesh.morph_targets = blend.targets(normal.exists);
    }
    let mut triangles = Vec::new();
    let mut indexed = HashMap::new();
    for &index in &part.face_indices {
        let index = index as usize;
        let face = source.faces[index];
        if face.num_indices < 3 || source.face_hole.get(index) == Some(&true) {
            continue;
        }
        ensure!(face.num_indices <= 2048, "FBX polygon has too many corners");
        let count = (face.num_indices as usize - 2) * 3;
        ensure!(
            count <= INDEX_LIMIT - budget.indices - mesh.indices.len(),
            "FBX index budget exceeded"
        );
        triangles.resize(count, 0);
        ensure!(
            ufbx::triangulate_face(&mut triangles, source, face) as usize * 3 == count,
            "Could not triangulate FBX polygon"
        );
        for &corner in &triangles {
            let corner = corner as usize;
            let key = [
                position.indices[corner],
                normal.indices.get(corner).copied().unwrap_or_default(),
                uv.indices.get(corner).copied().unwrap_or_default(),
                color.indices.get(corner).copied().unwrap_or_default(),
            ];
            let index = match indexed.entry(key) {
                std::collections::hash_map::Entry::Occupied(entry) => *entry.get(),
                std::collections::hash_map::Entry::Vacant(entry) => {
                    budget.vertices += 1;
                    ensure!(
                        budget.vertices <= VERTEX_LIMIT,
                        "FBX vertex budget exceeded"
                    );
                    let index = (mesh.positions.len() / 3) as u32;
                    mesh.positions.extend(vec3(position[corner]));
                    let control_point = source.vertex_indices[corner] as usize;
                    if let Some(skin) = skin {
                        budget.influence_rows += skin.sets;
                        ensure!(
                            budget.influence_rows <= crate::model_skin::MAX_INFLUENCE_ROWS,
                            "FBX influence data exceeds budget"
                        );
                        let rows = skin.rows(control_point)?;
                        for (set, row) in mesh.influences.iter_mut().zip(rows) {
                            set.push(row);
                        }
                    }
                    if let Some(blend) = blend {
                        blend.push_deltas(&mut mesh, control_point, budget)?;
                    }
                    if normal.exists {
                        mesh.normals.extend(vec3(normal[corner]));
                    }
                    if uv.exists {
                        let point = uv[corner];
                        let (x, y) = uv_transform.as_ref().map_or((point.x, point.y), |matrix| {
                            let transformed = ufbx::transform_position(
                                matrix,
                                ufbx::Vec3 {
                                    x: point.x,
                                    y: point.y,
                                    z: 0.,
                                },
                            );
                            (transformed.x, transformed.y)
                        });
                        mesh.texcoords.extend([x as f32, (1. - y) as f32]);
                    }
                    if color.exists {
                        let c = color[corner];
                        mesh.colors
                            .extend([c.x, c.y, c.z, c.w].map(|v| v.clamp(0., 1.) as f32));
                    }
                    entry.insert(index);
                    index
                }
            };
            mesh.indices.push(index);
        }
    }
    budget.indices += mesh.indices.len();
    Ok(mesh)
}

fn vec3(p: ufbx::Vec3) -> [f32; 3] {
    [p.x as f32, p.y as f32, p.z as f32]
}

fn base_texture(material: &Material) -> Option<&Texture> {
    [&material.pbr.base_color, &material.fbx.diffuse_color]
        .into_iter()
        .find_map(|map| {
            map.texture.as_deref().filter(|texture| {
                texture.type_ == ufbx::TextureType::File || !texture.file_textures.is_empty()
            })
        })
}

fn scalar(map: &MaterialMap, fallback: f64) -> f64 {
    if map.has_value {
        map.value_vec4.x
    } else {
        fallback
    }
}

fn rgb(map: &MaterialMap, fallback: [f64; 3]) -> [f64; 3] {
    if map.has_value {
        [map.value_vec4.x, map.value_vec4.y, map.value_vec4.z]
    } else {
        fallback
    }
}

fn push_material(
    document: &mut Document,
    root: &Path,
    material: Option<&Material>,
    texture: Option<&Texture>,
    colored: bool,
    vertex_alpha: bool,
) -> Result<usize> {
    let mut base = if colored { [1.; 3] } else { [0.78; 3] };
    let (mut metallic, mut roughness, mut opacity, mut emissive) = (0., 0.85, 1., [0.; 3]);
    let mut name = "FBX material";
    if let Some(material) = material {
        let maps = &material.pbr;
        let fbx = &material.fbx;
        name = material.element.name.as_ref();
        let factor = scalar(&maps.base_factor, scalar(&fbx.diffuse_factor, 1.));
        base = rgb(&maps.base_color, rgb(&fbx.diffuse_color, [1.; 3]))
            .map(|v| (v * factor).clamp(0., 1.));
        metallic = scalar(&maps.metalness, 0.).clamp(0., 1.);
        roughness = scalar(&maps.roughness, 0.85).clamp(0., 1.);
        opacity = scalar(&maps.opacity, 1. - scalar(&fbx.transparency_factor, 0.)).clamp(0., 1.);
        let factor = scalar(&maps.emission_factor, scalar(&fbx.emission_factor, 1.));
        emissive = rgb(&maps.emission_color, rgb(&fbx.emission_color, [0.; 3]))
            .map(|v| (v * factor).clamp(0., 1.));
    }
    ensure!(
        base.iter()
            .chain(&emissive)
            .chain([&metallic, &roughness, &opacity])
            .all(|v| v.is_finite()),
        "Invalid FBX material factor"
    );
    let mut pbr = json!({
        "baseColorFactor":[base[0],base[1],base[2],opacity],
        "metallicFactor":metallic, "roughnessFactor":roughness,
    });
    let mut transparent = opacity < 1. || vertex_alpha;
    if let Some(texture) = texture {
        let source = texture.file_textures.first().map_or(texture, AsRef::as_ref);
        let key = format!("fbx:{}", source.element.element_id);
        let (index, alpha) = document.texture(&key, || texture_bytes(root, source))?;
        pbr["baseColorTexture"] = json!({"index":index});
        transparent |= alpha;
    }
    let index = document.materials.len();
    document.materials.push(json!({
        "name":name, "pbrMetallicRoughness":pbr, "emissiveFactor":emissive,
        "alphaMode": if transparent { "BLEND" } else { "OPAQUE" },
        "doubleSided":true,
    }));
    Ok(index)
}

fn texture_bytes(root: &Path, texture: &Texture) -> Result<Vec<u8>> {
    if !texture.content.is_empty() {
        ensure!(
            texture.content.len() <= FILE_LIMIT,
            "Embedded FBX texture exceeds 64 MiB"
        );
        return Ok(texture.content.to_vec());
    }
    let relative = if texture.relative_filename.is_empty() {
        texture.filename.as_ref()
    } else {
        texture.relative_filename.as_ref()
    };
    let portable = relative.replace('\\', "/");
    let file = Path::new(&portable);
    ensure!(
        !relative.is_empty() && !portable.contains([':', '\0']) && !file.has_root(),
        "FBX textures must use paths relative to the model"
    );
    let path = root
        .join(file)
        .canonicalize()
        .with_context(|| format!("Missing FBX texture {relative}"))?;
    ensure!(
        path.starts_with(root) && path.is_file(),
        "FBX texture escapes the asset directory"
    );
    read_limited(&path)
}

#[cfg(test)]
mod tests {
    use super::super::Asset;
    use base64::Engine as _;
    use std::{fs, io::Cursor};

    const SCENE: &str = include_str!("fbx/scene.fbx");

    #[test]
    fn fbx_preserves_instances_transforms_and_relative_materials() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("อาคาร.FBX");
        let textures = folder.path().join("textures");
        fs::create_dir(&textures).unwrap();
        image::RgbaImage::from_pixel(4, 4, image::Rgba([48, 96, 192, 128]))
            .save(textures.join("wall.png"))
            .unwrap();
        fs::write(&path, SCENE).unwrap();

        let (asset, model) = Asset::import_animated(&path).unwrap();
        assert_eq!(asset.name, "อาคาร.FBX");
        assert_eq!(model.instances.len(), 2);
        assert_eq!(model.meshes.len(), 1);
        let mut x: Vec<_> = model
            .instances
            .iter()
            .map(|node| node.world.w_axis.x)
            .collect();
        x.sort_by(f32::total_cmp);
        assert_eq!(x, [-2., 3.]);
        assert_eq!(model.images.len(), 1);
        assert_eq!(
            model.images.values().next().unwrap().rgba[..4],
            [48, 96, 192, 128]
        );
        for mesh in &model.meshes {
            assert_eq!(mesh[0].indices.len(), 9);
            assert_eq!(mesh[0].vertices.len(), 5);
            assert_eq!(mesh[0].alpha, super::super::AlphaMode::Blend);
            assert!(
                mesh[0]
                    .vertices
                    .iter()
                    .all(|vertex| vertex.normal[2].abs() > 0.99)
            );
        }
        drop(folder);
        let reopened = asset.load_animated().unwrap();
        assert_eq!(reopened.meshes, model.meshes);
        assert_eq!(reopened.instances, model.instances);
        assert_eq!(reopened.images, model.images);
    }

    #[test]
    fn fbx_rejects_textures_outside_the_asset_directory() {
        let folder = tempfile::tempdir().unwrap();
        let model_dir = folder.path().join("model");
        fs::create_dir(&model_dir).unwrap();
        image::RgbImage::new(4, 4)
            .save(folder.path().join("wall.png"))
            .unwrap();
        let path = model_dir.join("scene.fbx");
        fs::write(&path, SCENE.replace("textures/wall.png", "../wall.png")).unwrap();
        let error = Asset::import_animated(&path).err().unwrap();
        assert!(format!("{error:#}").contains("escapes the asset directory"));
    }

    #[test]
    fn fbx_embeds_packed_texture_without_reading_the_authored_path() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("packed.fbx");
        let mut png = Cursor::new(Vec::new());
        image::RgbImage::from_pixel(4, 4, image::Rgb([192, 96, 48]))
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        let encoded = base64::engine::general_purpose::STANDARD.encode(png.into_inner());
        let scene = SCENE.replace(
            "Filename: \"textures/wall.png\"\n    }\n}\nConnections:",
            &format!("Filename: \"textures/wall.png\"\n        Content: \"{encoded}\"\n    }}\n}}\nConnections:"),
        );
        fs::write(&path, scene).unwrap();
        let (asset, model) = Asset::import_animated(&path).unwrap();
        assert_eq!(
            model.images.values().next().unwrap().rgba[..3],
            [192, 96, 48]
        );
        drop(folder);
        assert_eq!(asset.load_animated().unwrap().images, model.images);
    }

    #[test]
    fn fbx_skin_matches_source_evaluation_at_seams_and_unweighted_corners() {
        verify_portable_fbx_skin(include_bytes!("fbx/skinned.fbx"), 0);
    }

    #[test]
    fn fbx_applies_blend_shapes_before_skinning() {
        let fixture = include_str!("fbx/skinned.fbx");
        let with_blend = fixture
            .replace(
                "    AnimationStack:",
                r#"    Geometry: 101, "Geometry::Expand", "Shape" {
        Version: 100
        Indexes: *2 { a: 1,3 }
        Vertices: *6 { a: 50,50,60,-50,50,60 }
    }
    Deformer: 310, "Deformer::Shapes", "BlendShape" { Version: 100 }
    Deformer: 311, "SubDeformer::Expand", "BlendShapeChannel" {
        Version: 100
        DeformPercent: 75
        FullWeights: *1 { a: 100 }
    }
    AnimationStack:"#,
            )
            .replace(
                "    C: \"OO\",300,100",
                "    C: \"OO\",310,100\n    C: \"OO\",311,310\n    C: \"OO\",101,311\n    C: \"OO\",300,100",
            );
        verify_portable_fbx_skin(with_blend.as_bytes(), 1);
    }

    fn verify_portable_fbx_skin(bytes: &[u8], morph_targets: usize) {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("Skinned.fbx");
        fs::write(&path, bytes).unwrap();
        let source = super::load_scene(bytes).unwrap();
        let take = &source.anim_stacks[0];
        let (asset, model) = Asset::import_animated(&path).unwrap();
        assert_eq!(model.instances.len(), 2);
        assert_eq!(model.meshes.len(), 1);
        assert_eq!(model.document.skins().len(), 1);
        assert_eq!(model.document.skins().next().unwrap().joints().len(), 3);
        let mesh = model.document.meshes().next().unwrap();
        assert_eq!(
            mesh.primitives().next().unwrap().morph_targets().len(),
            morph_targets
        );
        assert_eq!(model.animations.as_ref().unwrap().clips()[0].name, "Bend");
        let raw = &source.meshes[0];
        let base = &model.meshes[0][0];
        assert_eq!(base.vertices.len(), 6, "UV seams keep separate corners");
        for time in [0.0, 0.5, 1.0, 2.0] {
            let evaluated = ufbx::evaluate_scene(
                &source,
                &take.anim,
                time,
                ufbx::EvaluateOpts {
                    evaluate_skinning: true,
                    ..Default::default()
                },
            )
            .unwrap();
            let expected_mesh = &evaluated.meshes[0];
            let pose = model.animated_pose(0, time).unwrap();
            for instance in &pose.instances {
                assert_eq!(instance.world, glam::Mat4::IDENTITY);
                let geometry = instance.geometry(&model.meshes).unwrap();
                for (vertex, deformed) in base.vertices.iter().zip(&geometry[0].vertices) {
                    let corner = (0..raw.num_indices)
                        .find(|&index| super::vec3(raw.vertex_position[index]) == vertex.position)
                        .unwrap();
                    let expected =
                        glam::Vec3::from(super::vec3(expected_mesh.skinned_position[corner]));
                    let actual = glam::Vec3::from(deformed.position);
                    assert!(
                        actual.abs_diff_eq(expected, 2e-4),
                        "{time}: {actual} vs {expected}"
                    );
                }
            }
        }
        assert_ne!(
            model.animated_pose(0, 0.0).unwrap().bounds,
            model.animated_pose(0, 1.0).unwrap().bounds
        );
        drop(folder);
        let reopened = asset.load_animated().unwrap();
        assert_eq!(
            reopened.animated_pose(0, 1.0).unwrap(),
            model.animated_pose(0, 1.0).unwrap()
        );
    }

    #[test]
    fn fbx_blend_inbetweens_match_source_with_shared_mesh_instances() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("Blend.fbx");
        let bytes = include_bytes!("fbx/blend.fbx");
        fs::write(&path, bytes).unwrap();
        let source = super::load_scene(bytes).unwrap();
        let (asset, model) = Asset::import_animated(&path).unwrap();
        assert_eq!(model.instances.len(), 2);
        assert_eq!(model.meshes.len(), 1);
        let mesh = model.document.meshes().next().unwrap();
        assert_eq!(mesh.weights().unwrap().len(), 4);
        let targets: Vec<_> = mesh.primitives().next().unwrap().morph_targets().collect();
        assert_eq!(
            targets
                .iter()
                .filter(|target| target.normals().is_some())
                .count(),
            1
        );
        let animation = model.document.animations().next().unwrap();
        assert_eq!(animation.channels().count(), 2);
        assert_eq!(animation.samplers().count(), 1);
        assert!(animation.samplers().next().unwrap().input().count() >= 5);
        let raw = &source.meshes[0];
        let base = &model.meshes[0][0];
        assert_eq!(base.vertices.len(), 6);
        let check = |instances: &[crate::model_asset::Instance], expected: &ufbx::Mesh| {
            for instance in instances {
                let geometry = instance.geometry(&model.meshes).unwrap();
                for (vertex, deformed) in base.vertices.iter().zip(&geometry[0].vertices) {
                    let corner = (0..raw.num_indices)
                        .find(|&index| super::vec3(raw.vertex_position[index]) == vertex.position)
                        .unwrap();
                    let expected = glam::Vec3::from(super::vec3(expected.skinned_position[corner]));
                    let actual = glam::Vec3::from(deformed.position);
                    assert!(actual.abs_diff_eq(expected, 2e-4), "{actual} vs {expected}");
                }
            }
        };
        let evaluate = |source: &ufbx::Scene, time| {
            let anim = source
                .anim_stacks
                .first()
                .map_or(&*source.anim, |stack| &*stack.anim);
            ufbx::evaluate_scene(
                source,
                anim,
                time,
                ufbx::EvaluateOpts {
                    evaluate_skinning: true,
                    ..Default::default()
                },
            )
            .unwrap()
        };
        for time in [0., 0.3, 4. / 7., 0.8, 34. / 35., 1.2, 12. / 7., 2.] {
            let expected = evaluate(&source, time);
            check(
                &model.animated_pose(0, time).unwrap().instances,
                &expected.meshes[0],
            );
        }
        let fixture = include_str!("fbx/blend.fbx");
        let (objects, _) = fixture.split_once("    AnimationStack:").unwrap();
        let (_, links) = fixture.split_once("Connections: {\n").unwrap();
        let (links, _) = links.split_once("    C: \"OO\",401,400").unwrap();
        let static_scene = format!("{objects}}}\nConnections: {{\n{links}}}\n");
        fs::write(&path, &static_scene).unwrap();
        let static_model = Asset::import_animated(&path).unwrap().1;
        assert!(static_model.animations.is_none());
        let static_source = super::load_scene(static_scene.as_bytes()).unwrap();
        let expected = evaluate(&static_source, 0.);
        check(&static_model.instances, &expected.meshes[0]);

        let stepped = fixture.replace("KeyAttrFlags: *1 { a: 4 }", "KeyAttrFlags: *1 { a: 2 }");
        fs::write(&path, &stepped).unwrap();
        let stepped_model = Asset::import_animated(&path).unwrap().1;
        let stepped_source = super::load_scene(stepped.as_bytes()).unwrap();
        for time in [0., 1., 1.99, 2.] {
            let expected = evaluate(&stepped_source, time);
            check(
                &stepped_model.animated_pose(0, time).unwrap().instances,
                &expected.meshes[0],
            );
        }
        drop(folder);
        assert_eq!(
            asset
                .load_animated()
                .unwrap()
                .animated_pose(0, 1.3)
                .unwrap(),
            model.animated_pose(0, 1.3).unwrap()
        );
    }

    #[test]
    fn fbx_skin_writes_additional_influence_sets_for_repeated_bones() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("Weights.fbx");
        let fixture = include_str!("fbx/skinned.fbx");
        let mut clusters = String::new();
        let mut links = String::new();
        for id in 303..307 {
            use std::fmt::Write;
            writeln!(
                clusters,
                r#"    Deformer: {id}, "SubDeformer::Extra {id}", "Cluster" {{
        Version: 100
        Indexes: *1 {{ a: 1 }}
        Weights: *1 {{ a: 0.1 }}
        Transform: *16 {{ a: 1,0,0,0,0,1,0,0,0,0,1,0,1,0,0,1 }}
        TransformLink: *16 {{ a: 1,0,0,0,0,1,0,0,0,0,1,0,0,0,0,1 }}
    }}"#
            )
            .unwrap();
            writeln!(links, "    C: \"OO\",{id},300\n    C: \"OO\",200,{id}").unwrap();
        }
        let source = fixture
            .replace(
                "    AnimationStack: 400",
                &format!("{clusters}    AnimationStack: 400"),
            )
            .replace(
                "    C: \"OO\",401,400",
                &format!("{links}    C: \"OO\",401,400"),
            );
        fs::write(&path, source).unwrap();
        let (asset, model) = Asset::import_animated(&path).unwrap();
        let skin = model.document.skins().next().unwrap();
        let joints = skin
            .joints()
            .map(|joint| joint.index())
            .collect::<std::collections::HashSet<_>>();
        assert_eq!(joints.len(), 7);
        let primitive = model
            .document
            .meshes()
            .next()
            .unwrap()
            .primitives()
            .next()
            .unwrap();
        let reader =
            primitive.reader(|buffer| model.buffers.get(buffer.index()).map(Vec::as_slice));
        let weights = reader
            .read_weights(0)
            .unwrap()
            .into_f32()
            .zip(reader.read_weights(1).unwrap().into_f32());
        let entries: Vec<_> = weights
            .filter(|(_, extra)| extra.iter().any(|w| *w > 0.))
            .collect();
        assert_eq!(entries.len(), 1);
        let (first, extra) = entries[0];
        let all: Vec<_> = first.into_iter().chain(extra).filter(|w| *w > 0.).collect();
        assert_eq!(all.len(), 6);
        assert!((all.iter().sum::<f32>() - 1.0).abs() < 1e-6);
        drop(folder);
        let reopened = asset.load_animated().unwrap();
        assert_eq!(
            reopened.animated_pose(0, 1.).unwrap(),
            model.animated_pose(0, 1.).unwrap()
        );
    }

    #[test]
    fn fbx_takes_keep_parent_motion_geometry_offset_and_step_keys() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("Animated.fbx");
        fs::write(&path, include_bytes!("fbx/animated.fbx")).unwrap();
        let (asset, model) = Asset::import_animated(&path).unwrap();
        assert_eq!(model.meshes.len(), 1);
        assert_eq!(model.instances.len(), 2);
        let clips = model.animations.as_ref().unwrap().clips();
        let slide = clips.iter().position(|clip| clip.name == "Slide").unwrap();
        let turn = clips.iter().position(|clip| clip.name == "Turn").unwrap();
        assert_eq!(clips.len(), 2);
        assert_eq!(clips[slide].duration, 2.0);
        assert_eq!(clips[turn].duration, 1.0);
        let static_east = model
            .instances
            .iter()
            .find(|node| node.world.w_axis.x > 0.0)
            .unwrap();
        let west = model
            .instances
            .iter()
            .position(|node| node.world.w_axis.x < 0.0)
            .unwrap();
        let east = model
            .instances
            .iter()
            .position(|node| node.node == static_east.node)
            .unwrap();
        let slide_pose = model.animated_pose(slide, 1.0).unwrap();
        assert!(
            slide_pose.instances[east]
                .world
                .w_axis
                .truncate()
                .abs_diff_eq(glam::vec3(5.0, 0.25, 0.0), 1e-4)
        );
        assert_eq!(slide_pose.instances[west], model.instances[west]);
        let halfway = model.animated_pose(turn, 0.5).unwrap();
        let c = std::f32::consts::FRAC_1_SQRT_2;
        assert!(
            halfway.instances[east]
                .world
                .x_axis
                .truncate()
                .abs_diff_eq(glam::vec3(c, c, 0.0) * 0.01, 1e-6),
            "halfway rotation: {:?}",
            halfway.instances[east].world,
        );
        assert!(
            halfway.instances[east]
                .world
                .w_axis
                .truncate()
                .abs_diff_eq(glam::vec3(3.0 - 0.25 * c, 0.25 * c, 0.0), 1e-4)
        );
        assert!(
            (model.animated_pose(turn, 0.49).unwrap().instances[west]
                .world
                .x_axis
                .length()
                - 0.01)
                .abs()
                < 1e-4
        );
        assert!(
            (model.animated_pose(turn, 0.51).unwrap().instances[west]
                .world
                .x_axis
                .length()
                - 0.02)
                .abs()
                < 1e-4
        );
        drop(folder);
        let reopened = asset.load_animated().unwrap();
        assert_eq!(reopened.animated_pose(slide, 1.0).unwrap(), slide_pose);
        assert_eq!(reopened.animated_pose(turn, 0.5).unwrap(), halfway);
    }

    #[test]
    fn fbx_imports_a_binary_scene_with_meter_units() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("binary.fbx");
        fs::write(&path, include_bytes!("fbx/triangle-binary.fbx")).unwrap();
        let (_, model) = Asset::import(&path).unwrap();
        assert_eq!(model.instances.len(), 1);
        assert_eq!(model.meshes[0][0].indices.len(), 3);
        assert_eq!(model.bounds[0].to_array(), [0., 0., 0.]);
        assert_eq!(model.bounds[1].to_array(), [3., 2., 0.]);
    }
}
