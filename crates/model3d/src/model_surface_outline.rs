//! Planar outlines evaluated from persistent mesh anchors.
use super::*;

/// Orthonormal frame and top-left-origin texture coordinates in input order.
#[derive(Clone, Debug)]
pub struct SurfaceOutline {
    pub center: DVec3,
    pub normal: DVec3,
    pub tangent: DVec3,
    pub bitangent: DVec3,
    pub size: DVec2,
    pub uv: Vec<DVec2>,
}

pub const MAX_OUTLINE_VERTICES: usize = 256;

/// Evaluate a simple ring on one planar side of one rigid mesh instance.
/// This evaluates the boundary only. Interior coverage comes from the model mesh.
pub fn sample_outline(
    model: &Model,
    instances: &[Instance],
    anchors: &[Anchor],
) -> Result<SurfaceOutline> {
    ensure!(
        (3..=MAX_OUTLINE_VERTICES).contains(&anchors.len()),
        "Surface outline needs 3 to 256 vertices"
    );
    let points = sample_ring_points(model, instances, anchors)?;
    let frame = points[0];
    let extent = points
        .iter()
        .map(|p| (p.position - frame.position).length())
        .fold(0., f64::max);
    ensure!(extent > 0., "Empty surface outline");
    // Account for subtraction of two transformed positions far from the origin.
    let tolerance = extent * 1e-6 + frame.position.abs().max_element() * f64::EPSILON * 8.;
    let mut uv = Vec::with_capacity(points.len());
    let mut min = DVec2::splat(f64::INFINITY);
    let mut max = DVec2::splat(f64::NEG_INFINITY);
    for p in points {
        let delta = p.position - frame.position;
        ensure!(
            p.normal.dot(frame.normal) >= 1. - 1e-8 && delta.dot(frame.normal).abs() <= tolerance,
            "Outline vertices must lie on the same oriented plane"
        );
        let coord = DVec2::new(delta.dot(frame.tangent), -delta.dot(frame.bitangent));
        min = min.min(coord);
        max = max.max(coord);
        uv.push(coord);
    }
    let size = max - min;
    ensure!(
        size.min_element() > extent * 1e-10,
        "Surface outline is too narrow"
    );
    for coord in &mut uv {
        *coord = (*coord - min) / size;
    }
    validate_ring(&uv)?;
    let mid = (min + max) * 0.5;
    Ok(SurfaceOutline {
        center: frame.position + frame.tangent * mid.x - frame.bitangent * mid.y,
        normal: frame.normal,
        tangent: frame.tangent,
        bitangent: frame.bitangent,
        size,
        uv,
    })
}

fn validate_ring(vertices: &[DVec2]) -> Result<()> {
    const EPS: f64 = 1e-10;
    let count = vertices.len();
    let mut twice_area = 0.;
    for (i, &a) in vertices.iter().enumerate() {
        let b = vertices[(i + 1) % count];
        let c = vertices[(i + 2) % count];
        ensure!(a.distance(b) > EPS, "Repeated surface outline vertex");
        let incoming = b - a;
        let outgoing = c - b;
        ensure!(
            incoming.perp_dot(outgoing).abs() > EPS || incoming.dot(outgoing) >= 0.,
            "Overlapping surface outline edges"
        );
        twice_area += a.perp_dot(b);
        for j in i + 2..count {
            if i == 0 && j == count - 1 {
                continue;
            }
            let c = vertices[j];
            let d = vertices[(j + 1) % count];
            let lower = a.min(b).max(c.min(d));
            let upper = a.max(b).min(c.max(d));
            if (lower - upper).max_element() > EPS {
                continue;
            }
            let same_side = |line: DVec2, first: DVec2, second: DVec2| {
                let p = line.perp_dot(first);
                let q = line.perp_dot(second);
                (p > EPS && q > EPS) || (p < -EPS && q < -EPS)
            };
            ensure!(
                same_side(b - a, c - a, d - a) || same_side(d - c, a - c, b - c),
                "Intersecting surface outline edges"
            );
        }
    }
    ensure!(twice_area.abs() > EPS, "Surface outline has zero area");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model_asset::tests::{fixture, glb};

    fn quad() -> (Model, [Anchor; 4]) {
        let (json, bytes) = fixture();
        let mut model = crate::model_asset::load_bytes(&glb(json, bytes), None).unwrap();
        let part = &mut model.meshes[0][0];
        let mut vertex = part.vertices[0].clone();
        part.vertices.clear();
        for position in [[0., 0., 0.], [2., 0., 0.], [2., 1., 0.], [0., 1., 0.]] {
            vertex.position = position;
            part.vertices.push(vertex.clone());
        }
        part.indices = vec![0, 1, 2, 0, 2, 3];
        let anchors = [(0, 0), (0, 1), (0, 2), (1, 2)].map(|(triangle, corner)| {
            let mut weights = [0.; 3];
            weights[corner] = 1.;
            Anchor {
                node: model.instances[0].node,
                mesh: 0,
                primitive: 0,
                triangle,
                weights,
                side: Side::Front,
            }
        });
        (model, anchors)
    }

    #[test]
    fn outline_reconstructs_each_picked_corner_after_a_rigid_node_changes_pose() {
        let (model, anchors) = quad();
        let mut instances = model.instances.clone();
        instances[0].world = glam::Mat4::from_scale_rotation_translation(
            glam::Vec3::new(-2., 3., 1.),
            glam::Quat::from_rotation_x(1.1),
            glam::Vec3::new(9., 4., -3.),
        );
        let polygon = sample_outline(&model, &instances, &anchors).unwrap();
        assert!((polygon.size - DVec2::new(4., 3.)).length() < 1e-6);
        for (corner, anchor) in polygon.uv.iter().zip(anchors) {
            let local = (*corner - DVec2::splat(0.5)) * polygon.size;
            let actual = polygon.center + local.x * polygon.tangent - local.y * polygon.bitangent;
            let point = sample(&model, &instances, &anchor).unwrap();
            assert!((actual - point.position).length() < 1e-7);
            assert!(polygon.normal.dot(point.normal) > 0.999999);
        }
    }

    #[test]
    fn outline_accepts_concavity_either_winding_and_double_sided_back_faces() {
        let (mut model, [a, b, c, d]) = quad();
        let inset = Anchor {
            weights: [0.5, 0.1, 0.4],
            ..a
        };
        let mut ring = [a, b, c, inset, d];
        let front = sample_outline(&model, &model.instances, &ring).unwrap();
        ring.reverse();
        let reversed = sample_outline(&model, &model.instances, &ring).unwrap();
        assert_eq!(front.normal, reversed.normal);
        model.meshes[0][0].double_sided = true;
        let back = ring.map(|anchor| Anchor {
            side: Side::Back,
            ..anchor
        });
        let underside = sample_outline(&model, &model.instances, &back).unwrap();
        assert_eq!(underside.normal, -front.normal);
        model.meshes[0][0].double_sided = false;
        assert!(sample_outline(&model, &model.instances, &back).is_err());
    }

    #[test]
    fn stale_instances_bad_weights_and_parallel_offset_faces_are_rejected() {
        let (mut model, [a, b, c, d]) = quad();
        for invalid in [
            Anchor {
                node: usize::MAX,
                ..d
            },
            Anchor {
                weights: [f64::NAN, 0., 1.],
                ..d
            },
        ] {
            assert!(sample_outline(&model, &model.instances, &[a, b, c, invalid]).is_err());
        }
        let mut other = model.meshes[0][0].clone();
        for v in &mut other.vertices {
            v.position[2] += 1.;
        }
        model.meshes[0].push(other);
        assert!(
            sample_outline(
                &model,
                &model.instances,
                &[a, b, c, Anchor { primitive: 1, ..d }]
            )
            .is_err()
        );
    }
    #[test]
    fn outline_rejects_crossings_repeated_vertices_and_off_plane_faces() {
        let (mut model, [a, b, c, d]) = quad();
        for invalid in [
            vec![a, b],
            vec![a, b, b, d],
            vec![a, c, b, d],
            vec![a, b, c, a],
            vec![a; 257],
        ] {
            assert!(sample_outline(&model, &model.instances, &invalid).is_err());
        }
        model.meshes[0][0].vertices[3].position[2] = 0.3;
        assert!(sample_outline(&model, &model.instances, &[a, b, c, d]).is_err());
    }
}
