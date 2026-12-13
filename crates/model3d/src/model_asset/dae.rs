//! Read COLLADA polygon scenes and write the application's portable GLB format.
mod accessor;
mod animation;
mod geometry;
mod material;
mod morph;
mod rig;
mod skin;

use super::{mesh::Document, read_limited};
use anyhow::{Context, Result, bail, ensure};
use glam::{DMat4, DVec3};
use material::Binding;
use roxmltree::{Node, NodeId, ParsingOptions};
use serde_json::{Value, json};
use std::{collections::HashMap, path::Path};

type Xml<'a, 'input> = Node<'a, 'input>;
type Ids<'a, 'input> = HashMap<&'a str, Xml<'a, 'input>>;
const SCENE_LIMIT: usize = 4096;

pub(super) fn convert(path: &Path) -> Result<Vec<u8>> {
    let path = path.canonicalize()?;
    let folder = path.parent().context("COLLADA has no asset folder")?;
    let bytes = read_limited(&path)?;
    let text = std::str::from_utf8(&bytes).context("COLLADA must be UTF-8 XML")?;
    let xml = roxmltree::Document::parse_with_options(
        text,
        ParsingOptions {
            nodes_limit: 400_000,
            ..Default::default()
        },
    )
    .context("Read COLLADA XML")?;
    let root = xml.root_element();
    ensure!(root.has_tag_name("COLLADA"), "Expected a COLLADA document");
    let mut ids = HashMap::new();
    for node in root.descendants().filter(Node::is_element) {
        if let Some(id) = node.attribute("id") {
            ensure!(ids.insert(id, node).is_none(), "Duplicate COLLADA id {id}");
        }
    }
    let axis = asset_transform(root)?;
    let active_scene = child(root, "scene").and_then(|scene| child(scene, "instance_visual_scene"));
    let visual_scene = match active_scene {
        Some(instance) => Some(reference(&ids, required(instance, "url")?, "visual_scene")?),
        None => {
            child(root, "library_visual_scenes").and_then(|library| child(library, "visual_scene"))
        }
    };

    let mut importer = Importer {
        folder,
        ids,
        document: Document::default(),
        nodes: Vec::new(),
        meshes: Vec::new(),
        instances: HashMap::new(),
        budget: geometry::Budget::default(),
        visited: 0,
        targets: HashMap::new(),
        occurrences: Vec::new(),
        controllers: Vec::new(),
        morph_animations: morph::Animations::default(),
    };
    let mut roots = Vec::new();
    let animated = visual_scene.is_some() && child(root, "library_animations").is_some();
    let hierarchical =
        animated || (visual_scene.is_some() && child(root, "library_controllers").is_some());
    if let Some(scene) = visual_scene {
        if hierarchical {
            let world = importer.push_node(json!({"matrix": matrix_values(axis)?}), None)?;
            roots.push(world);
            for node in children(scene, "node") {
                importer.visit_hierarchy(node, world, None, 0)?;
            }
            importer.finish_controllers()?;
        } else {
            for node in children(scene, "node") {
                importer.visit(node, axis, 0)?;
            }
        }
    } else {
        for library in children(root, "library_geometries") {
            for geometry in children(library, "geometry") {
                importer.add_geometry(geometry, None, axis, name(geometry), None)?;
            }
        }
    }
    ensure!(
        !importer.meshes.is_empty(),
        "COLLADA contains no renderable polygon faces"
    );
    if hierarchical {
        let clips = if animated {
            animation::convert(
                root,
                &importer.ids,
                &importer.targets,
                &importer.morph_animations,
                &mut importer.nodes,
                &mut importer.document,
            )?
        } else {
            Vec::new()
        };
        importer
            .document
            .finish_scene(importer.nodes, importer.meshes, roots, clips)
    } else {
        importer.document.finish(importer.nodes, importer.meshes)
    }
}

type MeshKey<'a> = (NodeId, Option<NodeId>, Option<NodeId>, Vec<Binding<'a>>);

struct Occurrence<'a, 'input> {
    source: Xml<'a, 'input>,
    parent: Option<usize>,
}

struct ControllerInstance<'a, 'input> {
    instance: Xml<'a, 'input>,
    owner: usize,
    attach: usize,
}

struct Importer<'a, 'input, 'path> {
    folder: &'path Path,
    ids: Ids<'a, 'input>,
    document: Document,
    nodes: Vec<Value>,
    meshes: Vec<Value>,
    instances: HashMap<MeshKey<'a>, Option<usize>>,
    budget: geometry::Budget,
    visited: usize,
    targets: HashMap<NodeId, Vec<usize>>,
    occurrences: Vec<Occurrence<'a, 'input>>,
    controllers: Vec<ControllerInstance<'a, 'input>>,
    morph_animations: morph::Animations,
}

impl<'a, 'input> Importer<'a, 'input, '_> {
    fn visit(&mut self, node: Xml<'a, 'input>, parent: DMat4, depth: usize) -> Result<()> {
        self.visited += 1;
        ensure!(
            depth < 128 && self.visited <= SCENE_LIMIT,
            "COLLADA scene hierarchy exceeds its budget"
        );
        let world = parent * node_transform(node)?;
        for instance in children(node, "instance_geometry") {
            let geometry = reference(&self.ids, required(instance, "url")?, "geometry")?;
            self.add_geometry(geometry, Some(instance), world, name(node), None)?;
        }
        for child in node.children().filter(Node::is_element) {
            match child.tag_name().name() {
                "node" => self.visit(child, world, depth + 1)?,
                "instance_node" => {
                    let target = reference(&self.ids, required(child, "url")?, "node")?;
                    self.visit(target, world, depth + 1)?;
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn visit_hierarchy(
        &mut self,
        node: Xml<'a, 'input>,
        parent: usize,
        owner: Option<usize>,
        depth: usize,
    ) -> Result<()> {
        self.visited += 1;
        ensure!(
            depth < 128 && self.visited <= SCENE_LIMIT,
            "COLLADA scene hierarchy exceeds its budget"
        );
        let occurrence = self.occurrences.len();
        self.occurrences.push(Occurrence {
            source: node,
            parent: owner,
        });
        let parent = self.push_transform_stack(node, parent)?;
        for instance in children(node, "instance_geometry") {
            let geometry = reference(&self.ids, required(instance, "url")?, "geometry")?;
            self.add_geometry(
                geometry,
                Some(instance),
                DMat4::IDENTITY,
                name(node),
                Some(parent),
            )?;
        }
        for instance in children(node, "instance_controller") {
            ensure!(
                self.controllers.len() < SCENE_LIMIT,
                "COLLADA controller instance budget exceeded"
            );
            self.controllers.push(ControllerInstance {
                instance,
                owner: occurrence,
                attach: parent,
            });
        }
        for child in node.children().filter(Node::is_element) {
            match child.tag_name().name() {
                "node" => self.visit_hierarchy(child, parent, Some(occurrence), depth + 1)?,
                "instance_node" => self.visit_hierarchy(
                    reference(&self.ids, required(child, "url")?, "node")?,
                    parent,
                    Some(occurrence),
                    depth + 1,
                )?,
                _ => {}
            }
        }
        Ok(())
    }

    fn push_transform_stack(&mut self, node: Xml<'a, 'input>, mut parent: usize) -> Result<usize> {
        // Keep one glTF node per transform to preserve COLLADA's stack order.
        for transform in node.children().filter(Node::is_element) {
            if let Some(matrix) = transform_matrix(transform)? {
                parent = self.push_node(
                    json!({"name":name(node),"matrix":matrix_values(matrix)?}),
                    Some(parent),
                )?;
                self.targets.entry(transform.id()).or_default().push(parent);
            }
        }
        Ok(parent)
    }

    fn push_node(&mut self, node: Value, parent: Option<usize>) -> Result<usize> {
        let index = self.nodes.len();
        ensure!(index < 8192, "COLLADA expanded scene exceeds node budget");
        if let Some(parent) = parent {
            let parent = self.nodes[parent].as_object_mut().unwrap();
            parent
                .entry("children")
                .or_insert_with(|| json!([]))
                .as_array_mut()
                .unwrap()
                .push(json!(index));
        }
        self.nodes.push(node);
        Ok(index)
    }

    fn add_geometry(
        &mut self,
        source: Xml<'a, 'input>,
        instance: Option<Xml<'a, 'input>>,
        transform: DMat4,
        node_name: &str,
        parent: Option<usize>,
    ) -> Result<()> {
        if let Some(index) = self.mesh(source, instance, None, None)? {
            ensure!(
                parent.is_some() || self.nodes.len() < SCENE_LIMIT,
                "COLLADA instance budget exceeded"
            );
            self.push_node(
                json!({"name":node_name,"mesh":index,"matrix":matrix_values(transform)?}),
                parent,
            )?;
        }
        Ok(())
    }

    fn mesh(
        &mut self,
        source: Xml<'a, 'input>,
        instance: Option<Xml<'a, 'input>>,
        skin: Option<&skin::Skin<'a, 'input>>,
        morph: Option<&morph::Morph<'a, 'input>>,
    ) -> Result<Option<usize>> {
        let key = (
            source.id(),
            skin.map(|skin| skin.id),
            morph.map(|morph| morph.id),
            material::bindings(instance)?,
        );
        let index = if let Some(&index) = self.instances.get(&key) {
            index
        } else {
            let parts = geometry::convert(
                source,
                &self.ids,
                &key.3,
                skin.map(|skin| &skin.weights),
                morph,
                &mut self.budget,
            )?;
            let mut primitives = Vec::with_capacity(parts.len());
            for (mesh, style) in parts {
                let material = style.push(&mut self.document, self.folder, &mesh)?;
                primitives.push(self.document.primitive(mesh, material)?);
            }
            let index = if primitives.is_empty() {
                None
            } else {
                let index = self.meshes.len();
                let mut mesh = json!({"name": name(source), "primitives":primitives});
                if let Some(morph) = morph {
                    mesh["weights"] = json!(morph.defaults);
                }
                self.meshes.push(mesh);
                Some(index)
            };
            self.instances.insert(key, index);
            index
        };
        Ok(index)
    }
}

fn matrix_values(transform: DMat4) -> Result<[f32; 16]> {
    let values = transform.to_cols_array().map(|v| v as f32);
    ensure!(
        values.iter().all(|v| v.is_finite()),
        "Invalid COLLADA node transform"
    );
    Ok(values)
}

fn asset_transform(root: Xml<'_, '_>) -> Result<DMat4> {
    let asset = child(root, "asset");
    let meters: f64 = asset
        .and_then(|asset| child(asset, "unit"))
        .and_then(|unit| unit.attribute("meter"))
        .map(str::parse)
        .transpose()?
        .unwrap_or(1.);
    ensure!(meters.is_finite() && meters > 0., "Invalid COLLADA unit");
    let right_angle = std::f64::consts::FRAC_PI_2;
    let axes = match asset
        .and_then(|asset| child(asset, "up_axis"))
        .map(text)
        .unwrap_or("Y_UP")
    {
        "Y_UP" => DMat4::IDENTITY,
        "Z_UP" => DMat4::from_rotation_x(-right_angle),
        "X_UP" => DMat4::from_rotation_z(right_angle),
        _ => bail!("Invalid COLLADA up axis"),
    };
    Ok(axes * DMat4::from_scale(DVec3::splat(meters)))
}

fn node_transform(node: Xml<'_, '_>) -> Result<DMat4> {
    let mut result = DMat4::IDENTITY;
    for transform in node.children().filter(Node::is_element) {
        if let Some(matrix) = transform_matrix(transform)? {
            result *= matrix;
        }
    }
    Ok(result)
}

fn transform_matrix(transform: Xml<'_, '_>) -> Result<Option<DMat4>> {
    let next = match transform.tag_name().name() {
        "matrix" => DMat4::from_cols_array(&fixed::<16>(transform)?).transpose(),
        "translate" => DMat4::from_translation(DVec3::from_array(fixed(transform)?)),
        "scale" => DMat4::from_scale(DVec3::from_array(fixed(transform)?)),
        "rotate" => {
            let [x, y, z, degrees] = fixed(transform)?;
            let axis = DVec3::new(x, y, z)
                .try_normalize()
                .context("Zero COLLADA rotation axis")?;
            DMat4::from_axis_angle(axis, degrees.to_radians())
        }
        "lookat" => {
            let [x, y, z, tx, ty, tz, ux, uy, uz] = fixed(transform)?;
            let eye = DVec3::new(x, y, z);
            let target = DVec3::new(tx, ty, tz);
            let up = DVec3::new(ux, uy, uz);
            let z = (eye - target)
                .try_normalize()
                .context("Invalid COLLADA look-at target")?;
            let x = up
                .cross(z)
                .try_normalize()
                .context("Invalid COLLADA look-at up vector")?;
            DMat4::from_cols(
                x.extend(0.),
                z.cross(x).extend(0.),
                z.extend(0.),
                eye.extend(1.),
            )
        }
        "skew" => bail!("COLLADA skew transforms are unsupported"),
        _ => return Ok(None),
    };
    ensure!(
        next.is_finite() && next.row(3).abs_diff_eq(glam::DVec4::W, 1e-9),
        "Invalid COLLADA affine transform"
    );
    Ok(Some(next))
}

fn fixed<const N: usize>(node: Xml<'_, '_>) -> Result<[f64; N]> {
    let mut tokens = text(node).split_ascii_whitespace();
    let mut values = [0.; N];
    for value in &mut values {
        *value = tokens
            .next()
            .context("Incomplete COLLADA transform")?
            .parse::<f64>()?;
        ensure!(value.is_finite(), "Nonfinite COLLADA transform");
    }
    ensure!(
        tokens.next().is_none(),
        "Unexpected COLLADA transform components"
    );
    Ok(values)
}

fn children<'a, 'input, 'tag>(
    node: Xml<'a, 'input>,
    tag: &'tag str,
) -> impl Iterator<Item = Xml<'a, 'input>> + use<'a, 'input, 'tag> {
    node.children().filter(move |child| child.has_tag_name(tag))
}

fn child<'a, 'input>(node: Xml<'a, 'input>, tag: &str) -> Option<Xml<'a, 'input>> {
    children(node, tag).next()
}

fn text<'a>(node: Xml<'a, '_>) -> &'a str {
    node.text().unwrap_or_default().trim()
}

fn name<'a>(node: Xml<'a, '_>) -> &'a str {
    node.attribute("name")
        .or_else(|| node.attribute("id"))
        .unwrap_or("COLLADA")
}

fn required<'a>(node: Xml<'a, '_>, name: &str) -> Result<&'a str> {
    node.attribute(name)
        .with_context(|| format!("Missing COLLADA {name} attribute"))
}

fn local_id(uri: &str) -> Result<&str> {
    uri.strip_prefix('#')
        .filter(|id| !id.is_empty())
        .context("COLLADA reference must use a local id")
}

fn reference<'a, 'input>(ids: &Ids<'a, 'input>, uri: &str, tag: &str) -> Result<Xml<'a, 'input>> {
    ids.get(local_id(uri)?)
        .copied()
        .filter(|node| node.has_tag_name(tag))
        .with_context(|| format!("Missing COLLADA {tag} reference {uri}"))
}

fn number(node: Xml<'_, '_>, name: &str, default: usize) -> Result<usize> {
    node.attribute(name)
        .map(str::parse)
        .transpose()
        .with_context(|| format!("Invalid COLLADA {name} attribute"))
        .map(|value| value.unwrap_or(default))
}

#[cfg(test)]
mod tests {
    use super::super::{AlphaMode, Asset};
    use std::fs;

    const SCENE: &str = include_str!("dae/scene.dae");
    const MORPH: &str = include_str!("dae/morph.dae");

    fn morph_point(point: [f32; 3], [wide, lift]: [f32; 2]) -> glam::Vec3 {
        use glam::Vec3;
        let (outer, raised) = match point {
            [0., 0., 0.] => (Vec3::ZERO, Vec3::new(0., 0., 20.)),
            [200., 0., 0.] => (Vec3::new(120., 0., 0.), Vec3::new(0., 0., 30.)),
            [200., 130., 50.] => (Vec3::new(120., 20., 0.), Vec3::new(0., 80., 60.)),
            [0., 130., 50.] => (Vec3::ZERO, Vec3::new(0., -10., 10.)),
            _ => panic!("Unexpected test control point {point:?}"),
        };
        Vec3::from(point) + outer * wide + raised * lift
    }

    #[test]
    fn collada_morph_preserves_weights_and_signed_steps_across_instances() {
        use glam::Vec3;
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("morph.dae");
        let relative = MORPH
            .replace("method=\"NORMALIZED\"", "method=\"RELATIVE\"")
            .replace(
                "0 0 0 320 0 0 320 150 50 0 130 50",
                "0 0 0 120 0 0 120 20 0 0 0 0",
            )
            .replace(
                "0 0 20 200 0 30 200 210 110 0 120 60",
                "0 0 20 0 0 30 0 80 60 0 -10 10",
            );
        for fixture in [MORPH, relative.as_str()] {
            fs::write(&path, fixture).unwrap();
            let (asset, model) = Asset::import_animated(&path).unwrap();
            assert_eq!(model.instances.len(), 2);
            assert_eq!(model.meshes.len(), 1);
            let mesh = model.document.meshes().next().unwrap();
            assert_eq!(mesh.weights().unwrap(), [0.35, 0.25]);
            assert_eq!(mesh.primitives().next().unwrap().morph_targets().len(), 2);
            let animation = model.document.animations().next().unwrap();
            assert_eq!(animation.channels().count(), 2);
            assert_eq!(animation.samplers().count(), 1);
            let verify = |instances: &[super::super::Instance], weights| {
                for (instance, offset) in instances.iter().zip([80., -140.]) {
                    let base = &model.meshes[0][0].vertices;
                    let posed = &instance.geometry(&model.meshes).unwrap()[0].vertices;
                    assert_eq!(posed.len(), 6);
                    for (base, posed) in base.iter().zip(posed) {
                        let expected =
                            (morph_point(base.position, weights) + offset * Vec3::X) * 0.01;
                        let actual = instance.world.transform_point3(Vec3::from(posed.position));
                        assert!(actual.abs_diff_eq(expected, 2e-5), "{actual} vs {expected}");
                    }
                }
            };
            verify(&model.instances, [0.35, 0.25]);
            for time in [0., 0.99, 1., 1.6, 2.] {
                let expected = [0.2 + 0.3 * time, if time < 1. { 0.1 } else { -0.25 }];
                verify(
                    &model.animated_pose(0, time.into()).unwrap().instances,
                    expected,
                );
            }
            fs::remove_file(&path).unwrap();
            let reopened = asset.load_animated().unwrap();
            assert_eq!(
                reopened.animated_pose(0, 1.4).unwrap(),
                model.animated_pose(0, 1.4).unwrap()
            );
        }
    }

    #[test]
    fn collada_morph_animates_before_a_chained_skin() {
        use glam::{Quat, Vec3};
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("combined.dae");
        let skin = include_str!("dae/skinned.dae");
        let (before, _) = MORPH.split_once("  <library_controllers>").unwrap();
        let (_, skin) = skin.split_once("  <library_controllers>").unwrap();
        let (_, morph) = MORPH.split_once("  <library_controllers>").unwrap();
        let (controller, _) = morph.split_once("  </library_controllers>").unwrap();
        let (_, morph_animation) = MORPH.split_once("  <library_animations>").unwrap();
        let (animation, _) = morph_animation
            .split_once("  </library_animations>")
            .unwrap();
        let fixture = format!("{before}  <library_controllers>{controller}{skin}")
            .replace("<skin source=\"#panel\">", "<skin source=\"#panel-morph\">")
            .replace("  </library_animations>", &format!("{animation}  </library_animations>"))
            .replace("<instance_animation url=\"#skin-motion\"/>",
                "<instance_animation url=\"#skin-motion\"/><instance_animation url=\"#morph-motion\"/>");
        fs::write(&path, fixture).unwrap();
        let (_, model) = Asset::import_animated(&path).unwrap();
        assert_eq!(model.document.skins().len(), 2);
        let pose = model.animated_pose(0, 1.).unwrap();
        for (instance, offset) in pose.instances.iter().zip([80., -140.]) {
            let geometry = instance.geometry(&model.meshes).unwrap();
            for (base, posed) in model.meshes[0][0]
                .vertices
                .iter()
                .zip(&geometry[0].vertices)
            {
                let point = morph_point(base.position, [0.5, -0.25]) + Vec3::new(20., 10., 0.);
                let pivot = Vec3::new(140., 0., 0.);
                let blend = match base.position {
                    [200., 0., 0.] => 0.75,
                    [200., 130., 50.] => 1.,
                    _ => 0.,
                };
                let turned =
                    pivot + Quat::from_rotation_z(std::f32::consts::FRAC_PI_4) * (point - pivot);
                let expected = (point.lerp(turned, blend) + offset * Vec3::X) * 0.01;
                let actual = instance.world.transform_point3(Vec3::from(posed.position));
                assert!(actual.abs_diff_eq(expected, 3e-5), "{actual} vs {expected}");
            }
        }
    }

    #[test]
    fn collada_morph_rejects_mismatched_geometry_and_invalid_weight_indices() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("bad-morph.dae");
        for (original, invalid, error) in [
            (
                "source=\"#wide-data\" count=\"4\"",
                "source=\"#wide-data\" count=\"3\"",
                "match the base control points",
            ),
            (
                "shape-weight-values(3)",
                "shape-weight-values(2)",
                "index is out of range",
            ),
        ] {
            fs::write(&path, MORPH.replace(original, invalid)).unwrap();
            let failure = super::convert(&path).unwrap_err();
            assert!(failure.to_string().contains(error), "{failure:#}");
        }
    }

    #[test]
    fn collada_skin_preserves_object_space_bind_matrices_and_instanced_animation() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("panel.dae");
        let fixture = include_str!("dae/skinned.dae");
        fs::write(&path, fixture).unwrap();
        let (asset, model) = Asset::import_animated(&path).unwrap();
        assert_eq!(model.instances.len(), 2);
        assert_eq!(model.meshes.len(), 1);
        assert_eq!(model.meshes[0][0].vertices.len(), 6);
        assert_eq!(model.document.skins().len(), 2);
        assert!(model.document.skins().all(|skin| skin.joints().len() == 3));
        assert_eq!(model.animations.as_ref().unwrap().clips()[0].name, "Bend");
        let verify =
            |model: &super::super::Model, instances: &[super::super::Instance], time: f32| {
                use glam::Vec3;
                for (instance, offset) in instances.iter().zip([80., -140.]) {
                    let primitive = &instance.geometry(&model.meshes).unwrap()[0];
                    let seed = &model.meshes[0][0].vertices;
                    assert_eq!(primitive.vertices.len(), seed.len());
                    for (base, posed) in seed.iter().zip(&primitive.vertices) {
                        let tip_weight = match base.position {
                            [200., 0., 0.] => 0.75,
                            [200., 130., 50.] => 1.,
                            _ => 0.,
                        };
                        let rest = Vec3::from(base.position) + Vec3::new(20., 10., 0.);
                        let pivot = Vec3::new(140., 0., 0.);
                        let moved = glam::Quat::from_rotation_z(time * std::f32::consts::FRAC_PI_4)
                            * (rest - pivot)
                            + pivot;
                        let expected = (rest.lerp(moved, tip_weight) + Vec3::X * offset) * 0.01;
                        let actual = instance.world.transform_point3(Vec3::from(posed.position));
                        assert!(
                            actual.abs_diff_eq(expected, 3e-5),
                            "{time}: {actual} vs {expected}"
                        );
                    }
                }
            };
        for time in [0., 0.3, 1., 1.6, 2.] {
            verify(
                &model,
                &model.animated_pose(0, time.into()).unwrap().instances,
                time,
            );
        }

        let (before, _) = fixture.split_once("  <library_animations>").unwrap();
        let (_, scenes) = fixture.split_once("  <library_visual_scenes>").unwrap();
        let static_source = format!("{before}  <library_visual_scenes>{scenes}")
            .replace("Name_array", "IDREF_array")
            .replace("type=\"Name\"", "type=\"IDREF\"")
            .replace(">Base Base/Tip<", ">base tip<")
            .replace(">Base/Tip Base<", ">tip base<");
        fs::write(&path, static_source).unwrap();
        let static_model = Asset::import_animated(&path).unwrap().1;
        assert!(static_model.animations.is_none());
        verify(&static_model, &static_model.instances, 0.);
        drop(folder);
        let reopened = asset.load_animated().unwrap();
        assert_eq!(
            reopened.animated_pose(0, 1.6).unwrap(),
            model.animated_pose(0, 1.6).unwrap()
        );
    }

    #[test]
    fn collada_skin_rejects_unselected_skeletons_and_malformed_influences() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("bad.dae");
        let fixture = include_str!("dae/skinned.dae");
        for (original, bad, error) in [
            ("<skeleton>#rig", "<skeleton>#unused-rig", "skeleton root"),
            ("<vcount>1 3 1 1", "<vcount>1 3 1 0", "counts differ"),
            ("0 -1</v>", "0 -2</v>", "joint index"),
            (
                "99 0.3</float_array>",
                "99 -0.3</float_array>",
                "skin weight",
            ),
            (
                "count=\"2\" stride=\"16\"",
                "count=\"1\" stride=\"16\"",
                "must match the skin joints",
            ),
        ] {
            fs::write(&path, fixture.replace(original, bad)).unwrap();
            let failure = super::convert(&path).unwrap_err();
            assert!(failure.to_string().contains(error), "{failure:#}");
        }
    }

    #[test]
    fn collada_polygon_holes_retain_corner_attributes_area_and_winding() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("facade.dae");
        let source = include_str!("dae/holes.dae");
        fs::write(&path, source).unwrap();
        let (asset, model) = Asset::import_animated(&path).unwrap();
        let mesh = &model.meshes[0][0];
        assert_eq!(mesh.vertices.len(), 15);
        let (index, corner) = mesh
            .vertices
            .iter()
            .enumerate()
            .find(|(_, vertex)| vertex.position == [-3., 1., 0.])
            .unwrap();
        assert_eq!(corner.normal, [0., 0.6, 0.8]);
        let primitive = model
            .document
            .meshes()
            .next()
            .unwrap()
            .primitives()
            .next()
            .unwrap();
        let uvs = primitive.reader(|buffer| model.buffers.get(buffer.index()).map(Vec::as_slice));
        assert_eq!(
            uvs.read_tex_coords(0).unwrap().into_f32().nth(index),
            Some([0.1, 0.6])
        );
        let inside_hole = |x: f32, y: f32| {
            (1.0..3.0).contains(&y) && ((-3.0..-1.0).contains(&x) || (1.0..3.0).contains(&x))
        };
        let mut area = 0.0;
        for triangle in mesh.indices.as_chunks::<3>().0 {
            let [a, b, c] = triangle.map(|i| glam::Vec3::from(mesh.vertices[i as usize].position));
            let cross = (b - a).cross(c - a).z;
            assert!(cross > 0.0, "triangle follows the exterior winding");
            let center = (a + b + c) / 3.0;
            assert!(!inside_hole(center.x, center.y));
            area += cross * 0.5;
        }
        assert_eq!(area, 40.5);

        for bad in [
            source.replace("8 0 8 9 0 9 10 0 10 11 0 11", "12 0 12 13 0 13 14 0 14"),
            source.replace("8 0 8 9 0 9 10 0 10 11 0 11", "4 1 7 5 1 6 6 1 5 7 1 4"),
            source.replace("4 1 7 5 1 6 6 1 5 7 1 4", "4 1 7 5"),
        ] {
            fs::write(&path, bad).unwrap();
            assert!(Asset::import(&path).is_err());
        }
        drop(folder);
        assert_eq!(asset.load_animated().unwrap().meshes, model.meshes);
    }

    #[test]
    fn collada_clips_keep_scope_instances_axis_conversion_and_time_window() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("Animated.dae");
        fs::write(&path, include_bytes!("dae/animated.dae")).unwrap();
        let (asset, model) = Asset::import_animated(&path).unwrap();
        assert_eq!(model.meshes.len(), 1);
        assert_eq!(model.instances.len(), 2);
        let clips = model.animations.as_ref().unwrap().clips();
        assert_eq!(
            clips
                .iter()
                .map(|clip| (clip.name.as_str(), clip.duration))
                .collect::<Vec<_>>(),
            [("Slide", 1.), ("Turn", 2.), ("Hop", 1.)]
        );
        let instance_x = |clip, t, index: usize| {
            model.animated_pose(clip, t).unwrap().instances[index]
                .world
                .w_axis
                .x
        };
        for (t, x) in [(0., 4.), (0.5, 5.), (1., 6.)] {
            assert!((instance_x(0, t, 0) - x).abs() < 1e-5);
            assert!((instance_x(0, t, 1) + 1.).abs() < 1e-5);
        }
        let turn = model.animated_pose(1, 0.5).unwrap();
        for instance in &turn.instances {
            assert!(
                instance
                    .world
                    .x_axis
                    .truncate()
                    .abs_diff_eq(glam::vec3(0., 0., -0.01), 1e-6)
            );
        }
        assert!((instance_x(2, 0.69, 1) + 1.).abs() < 1e-5);
        assert!((instance_x(2, f64::from(0.7_f32), 1) + 3.).abs() < 1e-5);
        assert_eq!(instance_x(2, 0.71, 0), model.instances[0].world.w_axis.x);
        drop(folder);
        let reopened = asset.load_animated().unwrap();
        assert_eq!(reopened.animated_pose(1, 0.5).unwrap(), turn);
    }

    #[test]
    fn collada_keeps_mesh_instances_transforms_and_bound_texture_uvs() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("ผ้า.DAE");
        let textures = dir.path().join("textures");
        fs::create_dir(&textures).unwrap();
        image::RgbImage::from_pixel(4, 4, image::Rgb([150, 42, 217]))
            .save(textures.join("silk pattern.png"))
            .unwrap();
        fs::write(&source, SCENE).unwrap();

        let (asset, model) = Asset::import_animated(&source).unwrap();
        assert_eq!(asset.name, "ผ้า.DAE");
        assert_eq!(model.instances.len(), 2);
        assert_eq!(model.meshes.len(), 1);
        let mut x: Vec<_> = model
            .instances
            .iter()
            .map(|instance| instance.world.w_axis.x)
            .collect();
        x.sort_by(f32::total_cmp);
        assert_eq!(x, [-2., 3.]);
        assert!((model.bounds[0].z + 2.).abs() < 1e-6);
        let primitive = &model.meshes[0][0];
        assert_eq!(primitive.indices.len(), 9);
        assert_eq!(primitive.vertices.len(), 5);
        assert!(
            primitive
                .vertices
                .iter()
                .any(|vertex| vertex.uv == [0.5, 0.5])
        );
        assert_eq!(primitive.alpha, AlphaMode::Blend);
        assert_eq!(
            model.images.values().next().unwrap().rgba[..3],
            [150, 42, 217]
        );
        drop(dir);
        assert_eq!(asset.load_animated().unwrap().meshes, model.meshes);
        assert_eq!(asset.load_animated().unwrap().images, model.images);
    }

    #[test]
    fn collada_refuses_invalid_geometry_references_and_external_textures() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("scene.dae");
        for (original, changed, expected) in [
            (
                "offset=\"1\">",
                "offset=\"999999\">",
                "exceeds its float array",
            ),
            ("<vcount>5", "<vcount>4", "face sizes"),
            ("url=\"#panel\"", "url=\"other.dae#panel\"", "local id"),
            (
                "textures/silk%20pattern.png",
                "https://localhost/silk.png",
                "relative local resource",
            ),
        ] {
            fs::write(&source, SCENE.replace(original, changed)).unwrap();
            let error = Asset::import(&source).err().unwrap();
            assert!(format!("{error:#}").contains(expected), "{error:#}");
        }
    }
}
