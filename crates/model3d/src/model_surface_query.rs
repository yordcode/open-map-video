//! Bounded model-surface queries and portable barycentric anchors.
use crate::model_asset::{AlphaMode, Instance, Model, Primitive, Vertex};
use anyhow::{Context, Result, ensure};
use glam::{DMat3, DVec2, DVec3, DVec4, Mat4, Vec4Swizzles};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
#[path = "model_surface_mask.rs"]
mod mask;
pub use mask::region_mask;
#[path = "model_surface_outline.rs"]
mod outline;
pub use outline::{MAX_OUTLINE_VERTICES, SurfaceOutline, sample_outline};
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    #[default]
    Front,
    Back,
}
/// Bind this identity to a parent layer and asset digest before saving an attachment.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Anchor {
    pub node: usize,
    pub mesh: usize,
    pub primitive: usize,
    pub triangle: usize,
    pub weights: [f64; 3],
    #[serde(default)]
    pub side: Side,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    /// Selected-scene model coordinates, before the host's map/placement transform.
    pub position: DVec3,
    /// Geometric face normal; authored normal maps do not move the attachment plane.
    pub normal: DVec3,
    pub tangent: DVec3,
    pub bitangent: DVec3,
    /// Imported base-color UVs, including their transform; zero if absent.
    pub uv: [f64; 2],
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    pub anchor: Anchor,
    pub point: Point,
    /// Camera clip depth after division by w, in 0..=1.
    pub depth: f64,
}
#[derive(Clone, Copy, Debug)]
pub struct Query {
    /// Continuous normalized device coordinates; positive y points up.
    pub ndc: [f64; 2],
    /// Physical offscreen viewport dimensions, used for texture footprints.
    pub size: [u32; 2],
}
fn validate_instances(model: &Model, instances: &[Instance]) -> Result<()> {
    ensure!(
        model.images.len() <= 32
            && model.textures.len() <= 64
            && model
                .images
                .values()
                .map(|image| image.rgba.len())
                .sum::<usize>()
                <= 64 * 1024 * 1024,
        "Surface images exceed model renderer budget"
    );
    ensure!(
        instances.len() == model.instances.len() && instances.len() <= 4096,
        "Invalid surface instance count"
    );
    let mut triangles = 0usize;
    for (instance, source) in instances.iter().zip(&model.instances) {
        let m = instance.world.as_dmat4();
        let determinant = m.determinant();
        ensure!(
            instance.node == source.node && instance.mesh == source.mesh,
            "Stale surface instance identity"
        );
        ensure!(
            m.is_finite()
                && determinant.is_finite()
                && determinant.abs() > 1e-12
                && m.x_axis.w == 0.
                && m.y_axis.w == 0.
                && m.z_axis.w == 0.
                && m.w_axis.w == 1.,
            "Invalid surface instance transform"
        );
        let mesh = instance
            .geometry(&model.meshes)
            .context("Invalid surface mesh")?;
        for part in mesh {
            ensure!(
                part.indices.len().is_multiple_of(3),
                "Invalid surface triangle indices"
            );
            triangles = triangles
                .checked_add(part.indices.len() / 3)
                .context("Surface triangle count overflow")?;
            ensure!(
                triangles <= 4_000_000,
                "Surface query exceeds 4000000 triangles"
            );
        }
    }
    Ok(())
}
struct Triangle<'a> {
    part: &'a Primitive,
    vertices: [&'a Vertex; 3],
    points: [DVec3; 3],
    hand: f64,
}
fn triangle<'a>(
    model: &'a Model,
    instance: &'a Instance,
    primitive: usize,
    index: usize,
) -> Result<Triangle<'a>> {
    let part = instance
        .geometry(&model.meshes)
        .and_then(|mesh| mesh.get(primitive))
        .context("Stale surface primitive")?;
    let start = index
        .checked_mul(3)
        .context("Surface triangle index overflow")?;
    let end = start
        .checked_add(3)
        .context("Surface triangle index overflow")?;
    let indices = part
        .indices
        .get(start..end)
        .context("Stale surface triangle")?;
    let vertices = [
        part.vertices
            .get(indices[0] as usize)
            .context("Invalid surface vertex")?,
        part.vertices
            .get(indices[1] as usize)
            .context("Invalid surface vertex")?,
        part.vertices
            .get(indices[2] as usize)
            .context("Invalid surface vertex")?,
    ];
    let world = instance.world.as_dmat4();
    let points = vertices
        .map(|vertex| world.transform_point3(glam::Vec3::from_array(vertex.position).as_dvec3()));
    ensure!(
        points
            .iter()
            .all(|p| p.is_finite() && p.abs().max_element() <= 1e12),
        "Surface position exceeds supported range"
    );
    ensure!(
        vertices.iter().all(|v| v.uv.iter().all(|x| x.is_finite())
            && v.color[3].is_finite()
            && (0.0..=1.0).contains(&v.color[3])),
        "Invalid surface UV or alpha"
    );
    Ok(Triangle {
        part,
        vertices,
        points,
        hand: world.determinant().signum(),
    })
}
fn weights(anchor: &Anchor) -> Result<DVec3> {
    let weights = DVec3::from_array(anchor.weights);
    let sum = weights.element_sum();
    ensure!(
        weights.is_finite()
            && weights.cmpge(DVec3::ZERO).all()
            && weights.cmple(DVec3::ONE).all()
            && (sum - 1.).abs() <= 1e-6,
        "Invalid surface barycentric weights"
    );
    Ok(weights / sum)
}
fn point(triangle: &Triangle<'_>, anchor: &Anchor) -> Result<Point> {
    let weights = weights(anchor)?;
    let [a, b, c] = triangle.points;
    let tangent = (b - a)
        .try_normalize()
        .context("Degenerate surface tangent")?;
    let mut normal = (b - a)
        .cross(c - a)
        .try_normalize()
        .context("Degenerate surface triangle")?
        * triangle.hand;
    if anchor.side == Side::Back {
        ensure!(triangle.part.double_sided, "Back surface is single-sided");
        normal = -normal;
    }
    let bitangent = normal
        .cross(tangent)
        .try_normalize()
        .context("Invalid surface frame")?;
    let position = a * weights.x + b * weights.y + c * weights.z;
    let uv = triangle
        .vertices
        .iter()
        .zip(weights.to_array())
        .fold(DVec2::ZERO, |sum, (v, w)| {
            sum + DVec2::new(v.uv[0] as f64, v.uv[1] as f64) * w
        });
    Ok(Point {
        position,
        normal,
        tangent,
        bitangent,
        uv: uv.to_array(),
    })
}
pub fn sample(model: &Model, instances: &[Instance], anchor: &Anchor) -> Result<Point> {
    validate_instances(model, instances)?;
    weights(anchor)?;
    let instance = instances
        .iter()
        .find(|i| i.node == anchor.node && i.mesh == anchor.mesh)
        .context("Stale surface node/mesh")?;
    point(
        &triangle(model, instance, anchor.primitive, anchor.triangle)?,
        anchor,
    )
}
/// Batch points belonging to one rigid node, validating the scene once per pose.
pub fn sample_ring_points(
    model: &Model,
    instances: &[Instance],
    anchors: &[Anchor],
) -> Result<Vec<Point>> {
    ensure!(
        anchors.len() <= MAX_OUTLINE_VERTICES,
        "Too many surface vertices"
    );
    let Some(first) = anchors.first() else {
        return Ok(Vec::new());
    };
    validate_instances(model, instances)?;
    let instance = instances
        .iter()
        .find(|i| i.node == first.node && i.mesh == first.mesh)
        .context("Stale outline node/mesh")?;
    anchors
        .iter()
        .map(|anchor| {
            ensure!(
                anchor.node == first.node && anchor.mesh == first.mesh,
                "Outline crosses model instances"
            );
            point(
                &triangle(model, instance, anchor.primitive, anchor.triangle)?,
                anchor,
            )
        })
        .collect()
}
fn intersection(origin: DVec3, direction: DVec3, points: [DVec3; 3]) -> Option<(f64, [f64; 3])> {
    let [a, b, c] = points;
    let e1 = b - a;
    let e2 = c - a;
    let scale = e1.abs().max(e2.abs()).max_element();
    if scale == 0. {
        return None;
    }
    let e1 = e1 / scale;
    let e2 = e2 / scale;
    let p = direction.cross(e2);
    let determinant = e1.dot(p);
    if determinant.abs() <= f64::EPSILON * 32. * e1.length() * e2.length() {
        return None;
    }
    let relative = (origin - a) / scale;
    let u = relative.dot(p) / determinant;
    let q = relative.cross(e1);
    let v = direction.dot(q) / determinant;
    if u < -1e-10 || v < -1e-10 || u + v > 1. + 1e-10 {
        return None;
    }
    let distance = e2.dot(q) / determinant * scale;
    if !distance.is_finite() || distance < 0. {
        return None;
    }
    let w = DVec3::new((1. - u - v).max(0.), u.max(0.), v.max(0.));
    Some((distance, (w / w.element_sum()).to_array()))
}
fn uv_lod(triangle: &Triangle<'_>, clip: [DVec4; 3], query: Query, size: [u32; 2]) -> Result<f64> {
    let h = DMat3::from_cols(clip[0].xyw(), clip[1].xyw(), clip[2].xyw());
    let inverse = h.inverse();
    ensure!(inverse.is_finite(), "Invalid surface texture projection");
    let lambda = inverse * DVec3::new(query.ndc[0], query.ndc[1], 1.);
    let sum = lambda.element_sum();
    ensure!(
        sum.is_finite() && sum != 0.,
        "Invalid surface texture weights"
    );
    let uv = |weights: DVec3| {
        triangle
            .vertices
            .iter()
            .zip(weights.to_array())
            .fold(DVec2::ZERO, |sum, (v, w)| {
                sum + DVec2::new(v.uv[0] as f64, v.uv[1] as f64) * w
            })
    };
    let numerator = uv(lambda);
    let derivative = |axis: DVec3, pixels: u32| {
        ((uv(axis) * sum - numerator * axis.element_sum()) / (sum * sum))
            * (2. / pixels as f64)
            * DVec2::new(size[0] as f64, size[1] as f64)
    };
    let rho = derivative(inverse.x_axis, query.size[0])
        .length()
        .max(derivative(inverse.y_axis, query.size[1]).length());
    ensure!(
        rho.is_finite(),
        "Surface texture footprint exceeds supported range"
    );
    Ok(rho.max(f64::MIN_POSITIVE).log2())
}
fn wrapped(value: f64, mode: gltf::texture::WrappingMode) -> f64 {
    use gltf::texture::WrappingMode::*;
    match mode {
        ClampToEdge => value.clamp(0., 1.),
        Repeat => value.rem_euclid(1.),
        MirroredRepeat => {
            let p = value.rem_euclid(2.);
            if p > 1. { 2. - p } else { p }
        }
    }
}
fn texel(index: i64, size: u32, mode: gltf::texture::WrappingMode) -> usize {
    use gltf::texture::WrappingMode::*;
    let size = size as i64;
    (match mode {
        ClampToEdge => index.clamp(0, size - 1),
        Repeat => index.rem_euclid(size),
        MirroredRepeat => {
            let p = index.rem_euclid(size * 2);
            if p >= size { size * 2 - 1 - p } else { p }
        }
    }) as usize
}
fn alpha_level(
    mip: &crate::model_gpu_texture::Mip,
    uv: [f64; 2],
    texture: &crate::model_texture::Texture,
    linear: bool,
) -> f64 {
    let x = wrapped(uv[0], texture.wrap_s) * mip.size[0] as f64;
    let y = wrapped(uv[1], texture.wrap_t) * mip.size[1] as f64;
    let at = |x: i64, y: i64| {
        let x = texel(x, mip.size[0], texture.wrap_s);
        let y = texel(y, mip.size[1], texture.wrap_t);
        mip.rgba[(y * mip.size[0] as usize + x) * 4 + 3] as f64 / 255.
    };
    if !linear {
        return at(x.floor() as i64, y.floor() as i64);
    }
    let x = x - 0.5;
    let y = y - 0.5;
    let sx = x.fract().rem_euclid(1.);
    let sy = y.fract().rem_euclid(1.);
    let (x, y) = (x.floor() as i64, y.floor() as i64);
    let a = at(x, y) * (1. - sx) + at(x + 1, y) * sx;
    let b = at(x, y + 1) * (1. - sx) + at(x + 1, y + 1) * sx;
    a * (1. - sy) + b * sy
}
fn coverage(
    model: &Model,
    triangle: &Triangle<'_>,
    anchor: &Anchor,
    clip: [DVec4; 3],
    query: Query,
    mips: &mut BTreeMap<usize, Vec<crate::model_gpu_texture::Mip>>,
) -> Result<bool> {
    material_covered(
        model,
        triangle,
        weights(anchor)?,
        |size| uv_lod(triangle, clip, query, size),
        mips,
    )
}

fn material_covered(
    model: &Model,
    triangle: &Triangle<'_>,
    weights: DVec3,
    lod_for: impl FnOnce([u32; 2]) -> Result<f64>,
    mips: &mut BTreeMap<usize, Vec<crate::model_gpu_texture::Mip>>,
) -> Result<bool> {
    if triangle.part.alpha == AlphaMode::Opaque {
        return Ok(true);
    }
    let mut alpha = triangle
        .vertices
        .iter()
        .zip(weights.to_array())
        .map(|(v, w)| v.color[3] as f64 * w)
        .sum::<f64>();
    if let Some(index) = triangle.part.texture {
        use gltf::texture::{MagFilter, MinFilter::*};
        let texture = model
            .textures
            .get(&index)
            .context("Missing surface base texture")?;
        if let std::collections::btree_map::Entry::Vacant(entry) = mips.entry(texture.image) {
            let image = model
                .images
                .get(&texture.image)
                .context("Missing surface texture image")?;
            entry.insert(crate::model_gpu_texture::mipmaps_for(
                image,
                true,
                model.texture_quality,
            )?);
        }
        let levels = &mips[&texture.image];
        let lod = lod_for(levels[0].size)?;
        let (linear, mip_linear, lod) = if lod <= 0. {
            (texture.mag == MagFilter::Linear, false, 0.)
        } else {
            match texture.min {
                Nearest => (false, false, 0.),
                Linear => (true, false, 0.),
                NearestMipmapNearest => (false, false, lod),
                LinearMipmapNearest => (true, false, lod),
                NearestMipmapLinear => (false, true, lod),
                LinearMipmapLinear => (true, true, lod),
            }
        };
        let lod = lod.clamp(0., (levels.len() - 1) as f64);
        let uv = triangle
            .vertices
            .iter()
            .zip(weights.to_array())
            .fold(DVec2::ZERO, |sum, (v, w)| {
                sum + DVec2::new(v.uv[0] as f64, v.uv[1] as f64) * w
            })
            .to_array();
        let sampled = if mip_linear {
            let lo = lod.floor() as usize;
            let hi = (lo + 1).min(levels.len() - 1);
            let fraction = lod - lo as f64;
            alpha_level(&levels[lo], uv, texture, linear) * (1. - fraction)
                + alpha_level(&levels[hi], uv, texture, linear) * fraction
        } else {
            alpha_level(&levels[lod.round() as usize], uv, texture, linear)
        };
        alpha *= sampled;
    }
    Ok(match triangle.part.alpha {
        AlphaMode::Opaque => true,
        AlphaMode::Blend => alpha > 0.,
        AlphaMode::Mask { cutoff } => {
            ensure!(
                cutoff.is_finite() && (0.0..=1.0).contains(&cutoff),
                "Invalid surface alpha cutoff"
            );
            alpha >= cutoff as f64
        }
    })
}
pub fn raycast(
    model: &Model,
    instances: &[Instance],
    camera: Mat4,
    query: Query,
) -> Result<Option<Hit>> {
    ensure!(
        query.ndc.iter().all(|v| v.is_finite()) && query.size.iter().all(|v| *v > 0 && *v <= 4096),
        "Invalid surface query viewport"
    );
    let camera = camera.as_dmat4();
    let determinant = camera.determinant();
    ensure!(
        camera.is_finite() && determinant.is_finite() && determinant != 0.,
        "Invalid surface camera"
    );
    let inverse = camera.inverse();
    ensure!(inverse.is_finite(), "Invalid surface inverse camera");
    validate_instances(model, instances)?;
    if query.ndc.iter().any(|v| v.abs() > 1.) {
        return Ok(None);
    }
    let near = inverse * DVec4::new(query.ndc[0], query.ndc[1], 0., 1.);
    let far = inverse * DVec4::new(query.ndc[0], query.ndc[1], 1., 1.);
    ensure!(
        near.is_finite() && far.is_finite() && near.w != 0.,
        "Invalid surface pick ray"
    );
    let origin = near.truncate() / near.w;
    let direction = if far.w == 0. {
        far.truncate()
    } else {
        far.truncate() / far.w - origin
    }
    .try_normalize()
    .context("Invalid surface pick direction")?;
    let mut best: Option<Hit> = None;
    let mut mips = BTreeMap::new();
    for instance in instances {
        for (primitive, part) in instance
            .geometry(&model.meshes)
            .context("Missing model geometry")?
            .iter()
            .enumerate()
        {
            for index in 0..part.indices.len() / 3 {
                let triangle = triangle(model, instance, primitive, index)?;
                let Some((distance, weights)) = intersection(origin, direction, triangle.points)
                else {
                    continue;
                };
                let position = origin + direction * distance;
                let clip_point = camera * position.extend(1.);
                if !clip_point.is_finite() || clip_point.w <= 0. {
                    continue;
                }
                let depth = clip_point.z / clip_point.w;
                if !(0.0..=1.0).contains(&depth)
                    || best.as_ref().is_some_and(|hit| depth >= hit.depth)
                {
                    continue;
                }
                let clip = triangle.points.map(|p| camera * p.extend(1.));
                let facing = DMat3::from_cols(clip[0].xyw(), clip[1].xyw(), clip[2].xyw())
                    .determinant()
                    * triangle.hand;
                if facing == 0. {
                    continue;
                }
                let front = facing > 0.;
                if !front && !part.double_sided {
                    continue;
                }
                let anchor = Anchor {
                    node: instance.node,
                    mesh: instance.mesh,
                    primitive,
                    triangle: index,
                    weights,
                    side: if front { Side::Front } else { Side::Back },
                };
                if !coverage(model, &triangle, &anchor, clip, query, &mut mips)? {
                    continue;
                }
                let point = point(&triangle, &anchor)?;
                best = Some(Hit {
                    anchor,
                    point,
                    depth,
                });
            }
        }
    }
    Ok(best)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model_asset::{Model, load_bytes};
    fn fixture() -> Model {
        let (mut json, bytes) = crate::model_asset::tests::fixture();
        json["nodes"] = serde_json::json!([{"mesh":0},{"mesh":0,"translation":[0,0,-0.5]}]);
        json["scenes"][0]["nodes"] = serde_json::json!([0, 1]);
        load_bytes(&crate::model_asset::tests::glb(json, bytes), None).unwrap()
    }
    fn camera() -> glam::Mat4 {
        crate::model_render::view_projection(
            glam::Vec3::new(0., 0., 4.),
            glam::Vec3::ZERO,
            1.,
            0.1,
            10.,
        )
        .unwrap()
    }
    fn query() -> Query {
        Query {
            ndc: [0., 0.],
            size: [256, 256],
        }
    }
    #[test]
    fn nearest_surface_keeps_source_corner_weights_and_stable_node_identity() {
        let model = fixture();
        let hit = raycast(&model, &model.instances, camera(), query())
            .unwrap()
            .unwrap();
        assert_eq!(
            (
                hit.anchor.node,
                hit.anchor.mesh,
                hit.anchor.primitive,
                hit.anchor.triangle
            ),
            (0, 0, 0, 0)
        );
        assert!((hit.point.position - glam::DVec3::ZERO).length() < 1e-6);
        assert!((hit.anchor.weights[0] - 0.25).abs() < 1e-6);
        assert!((hit.anchor.weights[1] - 0.25).abs() < 1e-6);
        assert!((hit.anchor.weights[2] - 0.5).abs() < 1e-6);
        assert_eq!(hit.anchor.side, Side::Front);
        let saved: Anchor =
            serde_json::from_str(&serde_json::to_string(&hit.anchor).unwrap()).unwrap();
        assert_eq!(saved, hit.anchor);
        assert_eq!(sample(&model, &model.instances, &saved).unwrap(), hit.point);
        let mut instances = model.instances.clone();
        instances[0].world = glam::Mat4::from_translation(glam::Vec3::new(5., 0., 0.));
        let hit = raycast(&model, &instances, camera(), query())
            .unwrap()
            .unwrap();
        assert_eq!(hit.anchor.node, 1);
    }
    #[test]
    fn surface_frame_follows_pose_reflection_and_picked_side() {
        let mut model = fixture();
        let mut instances = model.instances.clone();
        let mut anchor = Anchor {
            node: 0,
            mesh: 0,
            primitive: 0,
            triangle: 0,
            weights: [0.2, 0.3, 0.5],
            side: Side::Front,
        };
        for sign in [1., -1.] {
            instances[0].world = glam::Mat4::from_scale_rotation_translation(
                glam::Vec3::new(2. * sign, 3., 1.),
                glam::Quat::from_rotation_z(std::f32::consts::FRAC_PI_2),
                glam::Vec3::new(1., 2., 3.),
            );
            let point = sample(&model, &instances, &anchor).unwrap();
            assert!(
                (point.position - glam::DVec3::new(1., 2. + 0.2 * sign as f64, 3.)).length() < 1e-6
            );
            assert!(point.normal.dot(glam::DVec3::Z) > 0.999999);
            assert!(point.tangent.cross(point.bitangent).dot(point.normal) > 0.999999);
            assert!(point.normal.dot(point.tangent).abs() < 1e-6);
        }
        anchor.side = Side::Back;
        assert!(sample(&model, &instances, &anchor).is_err());
        model.meshes[0][0].double_sided = true;
        assert!(
            sample(&model, &instances, &anchor)
                .unwrap()
                .normal
                .dot(-glam::DVec3::Z)
                > 0.999999
        );
    }
    #[test]
    fn surface_picking_matches_front_faces_reflections_and_clip_range() {
        let mut model = fixture();
        let back = crate::model_render::view_projection(
            glam::Vec3::new(0., 0., -4.),
            glam::Vec3::ZERO,
            1.,
            0.1,
            10.,
        )
        .unwrap();
        assert!(
            raycast(&model, &model.instances, back, query())
                .unwrap()
                .is_none()
        );
        model.meshes[0][0].double_sided = true;
        assert_eq!(
            raycast(&model, &model.instances, back, query())
                .unwrap()
                .unwrap()
                .anchor
                .side,
            Side::Back
        );
        model.meshes[0][0].double_sided = false;
        let mut instances = model.instances.clone();
        for i in &mut instances {
            i.world = glam::Mat4::from_scale(glam::Vec3::new(-1., 1., 1.));
        }
        assert!(
            raycast(&model, &instances, camera(), query())
                .unwrap()
                .is_some()
        );
        assert!(
            raycast(
                &model,
                &instances,
                camera() * glam::Mat4::from_scale(glam::Vec3::new(-1., 1., 1.)),
                query()
            )
            .unwrap()
            .is_none()
        );
        for z in [3.95, -20.] {
            for i in &mut instances {
                i.world = glam::Mat4::from_translation(glam::Vec3::new(0., 0., z));
            }
            assert!(
                raycast(&model, &instances, camera(), query())
                    .unwrap()
                    .is_none()
            );
        }
    }
    #[test]
    fn stale_invalid_or_degenerate_surface_inputs_fail_explicitly() {
        let mut model = fixture();
        let mut anchor = Anchor {
            node: 0,
            mesh: 0,
            primitive: 0,
            triangle: 0,
            weights: [0.25, 0.25, 0.5],
            side: Side::Front,
        };
        for weights in [[f64::NAN, 0., 1.], [-0.1, 0.1, 1.], [0.; 3], [1.; 3]] {
            anchor.weights = weights;
            assert!(sample(&model, &model.instances, &anchor).is_err());
        }
        anchor.weights = [0.25, 0.25, 0.5];
        anchor.node = 99;
        assert!(sample(&model, &model.instances, &anchor).is_err());
        anchor.node = 0;
        anchor.triangle = usize::MAX;
        assert!(sample(&model, &model.instances, &anchor).is_err());
        assert!(raycast(&model, &model.instances, glam::Mat4::ZERO, query()).is_err());
        assert!(
            raycast(
                &model,
                &model.instances,
                camera(),
                Query {
                    ndc: [f64::NAN, 0.],
                    ..query()
                }
            )
            .is_err()
        );
        assert!(
            raycast(
                &model,
                &model.instances,
                camera(),
                Query {
                    size: [4097, 256],
                    ..query()
                }
            )
            .is_err()
        );
        let mut wrong = model.instances.clone();
        wrong[0].node = 99;
        assert!(raycast(&model, &wrong, camera(), query()).is_err());
        model.meshes[0][0].indices = vec![0, 0, 0];
        assert!(
            raycast(&model, &model.instances, camera(), query())
                .unwrap()
                .is_none()
        );
    }
    #[test]
    fn material_alpha_holes_and_mip_filter_modes_select_the_visible_surface() {
        use gltf::texture::{MinFilter, WrappingMode};
        let (mut json, bytes) = crate::model_texture::fixture();
        json["nodes"] = serde_json::json!([{"mesh":0},{"mesh":0,"translation":[0,0,-0.5]}]);
        json["scenes"][0]["nodes"] = serde_json::json!([0, 1]);
        let mut model = load_bytes(&crate::model_asset::tests::glb(json, bytes), None).unwrap();
        model.meshes.push(model.meshes[0].clone());
        model.instances[1].mesh = 1;
        model.meshes[1][0].alpha = crate::model_asset::AlphaMode::Opaque;
        model.meshes[0][0].alpha = crate::model_asset::AlphaMode::Mask { cutoff: 0.5 };
        for image in model.images.values_mut() {
            let rgba = std::sync::Arc::make_mut(&mut image.rgba);
            rgba[3] = 0;
            rgba[7] = 255;
            rgba[11] = 0;
            rgba[15] = 255;
        }
        let p = camera().as_dmat4() * glam::DVec3::new(-0.4, -0.4, 0.).extend(1.);
        assert_eq!(
            raycast(
                &model,
                &model.instances,
                camera(),
                Query {
                    ndc: [p.x / p.w, p.y / p.w],
                    ..query()
                }
            )
            .unwrap()
            .unwrap()
            .anchor
            .node,
            1
        );
        assert_eq!(
            raycast(&model, &model.instances, camera(), query())
                .unwrap()
                .unwrap()
                .anchor
                .node,
            0
        );
        model.meshes[0][0].alpha = crate::model_asset::AlphaMode::Blend;
        for vertex in &mut model.meshes[0][0].vertices {
            vertex.color[3] = 0.;
        }
        assert_eq!(
            raycast(&model, &model.instances, camera(), query())
                .unwrap()
                .unwrap()
                .anchor
                .node,
            1
        );
        model.meshes[0][0].alpha = crate::model_asset::AlphaMode::Opaque;
        assert_eq!(
            raycast(&model, &model.instances, camera(), query())
                .unwrap()
                .unwrap()
                .anchor
                .node,
            0
        );
        model.meshes[0][0].alpha = crate::model_asset::AlphaMode::Mask { cutoff: 0.5 };
        for vertex in &mut model.meshes[0][0].vertices {
            vertex.color[3] = 1.;
            vertex.uv[0] *= 256.;
            vertex.uv[1] *= 256.;
        }
        let texture = model.textures.get_mut(&0).unwrap();
        texture.wrap_s = WrappingMode::Repeat;
        texture.wrap_t = WrappingMode::Repeat;
        texture.min = MinFilter::Nearest;
        assert_eq!(
            raycast(&model, &model.instances, camera(), query())
                .unwrap()
                .unwrap()
                .anchor
                .node,
            1
        );
        model.textures.get_mut(&0).unwrap().min = MinFilter::NearestMipmapNearest;
        assert_eq!(
            raycast(&model, &model.instances, camera(), query())
                .unwrap()
                .unwrap()
                .anchor
                .node,
            0
        );
    }
    #[test]
    fn surface_query_work_and_bad_indices_are_bounded() {
        let mut model = fixture();
        model.meshes[0][0].indices = vec![0; 12_000_003];
        assert!(
            raycast(&model, &model.instances, camera(), query())
                .unwrap_err()
                .to_string()
                .contains("4000000")
        );
        model.meshes[0][0].indices = vec![0, 1, 99];
        assert!(raycast(&model, &model.instances, camera(), query()).is_err());
        model.meshes[0][0].indices = vec![0, 1];
        assert!(
            sample(
                &model,
                &model.instances,
                &Anchor {
                    node: 0,
                    mesh: 0,
                    primitive: 0,
                    triangle: 0,
                    weights: [0.25, 0.25, 0.5],
                    side: Side::Front
                }
            )
            .is_err()
        );
    }
    #[test]
    fn alpha_sampling_wraps_negative_edges_and_filters_in_image_space() {
        use gltf::texture::{MagFilter, MinFilter, WrappingMode};
        let mip = crate::model_gpu_texture::Mip {
            size: [2, 1],
            rgba: std::sync::Arc::from([0u8, 0, 0, 0, 0, 0, 0, 255]),
        };
        let mut texture = crate::model_texture::Texture {
            image: 0,
            wrap_s: WrappingMode::Repeat,
            wrap_t: WrappingMode::ClampToEdge,
            mag: MagFilter::Nearest,
            min: MinFilter::Nearest,
        };
        assert_eq!(alpha_level(&mip, [-0.25, 0.5], &texture, false), 1.);
        assert_eq!(alpha_level(&mip, [1.25, 0.5], &texture, false), 0.);
        assert_eq!(alpha_level(&mip, [0., 0.5], &texture, true), 0.5);
        texture.wrap_s = WrappingMode::MirroredRepeat;
        assert_eq!(alpha_level(&mip, [-0.25, 0.5], &texture, false), 0.);
        assert_eq!(alpha_level(&mip, [1.25, 0.5], &texture, false), 1.);
        assert_eq!(alpha_level(&mip, [0., 0.5], &texture, true), 0.);
        texture.wrap_s = WrappingMode::ClampToEdge;
        assert_eq!(alpha_level(&mip, [-0.25, 0.5], &texture, false), 0.);
        assert_eq!(alpha_level(&mip, [1.25, 0.5], &texture, false), 1.);
    }
    #[test]
    fn analytic_mip_footprints_and_magnification_choose_expected_alpha() {
        use gltf::texture::{MagFilter, MinFilter, WrappingMode};
        let (mut json, bytes) = crate::model_texture::fixture();
        json["nodes"] = serde_json::json!([{"mesh":0}]);
        json["scenes"][0]["nodes"] = serde_json::json!([0]);
        let mut model = load_bytes(&crate::model_asset::tests::glb(json, bytes), None).unwrap();
        let image = model.images.get_mut(&0).unwrap();
        image.size = [4, 1];
        image.rgba = std::sync::Arc::from([0u8, 0, 0, 0, 0, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0, 0]);
        model.meshes[0][0].alpha = AlphaMode::Mask { cutoff: 0.19 };
        let repeat = (64_f64 * 2_f64.powf(0.4)) as f32;
        for vertex in &mut model.meshes[0][0].vertices {
            vertex.uv[0] = vertex.uv[0] * repeat + (0.125 - repeat * 0.5);
            vertex.uv[1] = 0.5;
        }
        let texture = model.textures.get_mut(&0).unwrap();
        texture.wrap_s = WrappingMode::Repeat;
        texture.min = MinFilter::NearestMipmapNearest;
        let q = Query {
            ndc: [0., 0.],
            size: [256, 256],
        };
        assert!(
            raycast(&model, &model.instances, Mat4::IDENTITY, q)
                .unwrap()
                .is_none()
        );
        model.textures.get_mut(&0).unwrap().min = MinFilter::NearestMipmapLinear;
        assert!(
            raycast(&model, &model.instances, Mat4::IDENTITY, q)
                .unwrap()
                .is_some()
        );
        for vertex in &mut model.meshes[0][0].vertices {
            vertex.uv[0] += 0.125;
        }
        model.meshes[0][0].alpha = AlphaMode::Mask { cutoff: 0.75 };
        let q = Query {
            size: [4096, 4096],
            ..q
        };
        model.textures.get_mut(&0).unwrap().mag = MagFilter::Nearest;
        assert!(
            raycast(&model, &model.instances, Mat4::IDENTITY, q)
                .unwrap()
                .is_some()
        );
        model.textures.get_mut(&0).unwrap().mag = MagFilter::Linear;
        assert!(
            raycast(&model, &model.instances, Mat4::IDENTITY, q)
                .unwrap()
                .is_none()
        );
    }
}
