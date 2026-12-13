//! Coverage of a planar model region in its local texture coordinates.
use super::*;

/// Rasterize the intersection of the ring and the supporting faces of its node.
/// Four subsamples per texel preserve antialiased edges. Coplanar duplicates form a
/// union, so drawing a translucent region never counts a texel twice.
pub fn region_mask(
    model: &Model,
    instances: &[Instance],
    anchors: &[Anchor],
    size: [u32; 2],
) -> Result<(SurfaceOutline, Vec<u8>)> {
    ensure!(
        size.iter().all(|n| (1..=1024).contains(n)),
        "Surface mask dimensions must be within 1 to 1024"
    );
    let outline = sample_outline(model, instances, anchors)?;
    let instance = instances
        .iter()
        .find(|i| i.node == anchors[0].node && i.mesh == anchors[0].mesh)
        .context("Missing region mesh instance")?;
    let [width, height] = size.map(|n| 2 * n as usize);
    let mut samples = vec![0u8; width * height];
    let mut edges = Vec::with_capacity(outline.uv.len());
    for y in 0..height {
        let scan_y = (y as f64 + 0.5) / height as f64;
        intersections(&outline.uv, scan_y, &mut edges);
        edges.sort_unstable_by(f64::total_cmp);
        for pair in edges.as_chunks::<2>().0 {
            let xs = sample_range(pair[0], pair[1], width);
            samples[y * width + xs.start..y * width + xs.end].fill(1);
        }
    }

    let mut budget = 32 * 1024 * 1024usize;
    let mut mips = BTreeMap::new();
    let tolerance =
        outline.size.length() * 1e-6 + outline.center.abs().max_element() * f64::EPSILON * 8.;
    for (primitive, part) in instance
        .geometry(&model.meshes)
        .context("Missing model geometry")?
        .iter()
        .enumerate()
    {
        for index in 0..part.indices.len() / 3 {
            let face = triangle(model, instance, primitive, index)?;
            let [a, b, c] = face.points;
            let Some(normal) = (b - a).cross(c - a).try_normalize() else {
                continue;
            };
            let facing = normal.dot(outline.normal) * face.hand;
            if facing.abs() < 1. - 1e-8 || (facing < 0. && !part.double_sided) {
                continue;
            }
            let offsets = face.points.map(|p| p - outline.center);
            if offsets
                .iter()
                .any(|p| p.dot(outline.normal).abs() > tolerance)
            {
                continue;
            }
            let uv = offsets.map(|p| {
                DVec2::splat(0.5)
                    + DVec2::new(p.dot(outline.tangent), -p.dot(outline.bitangent)) / outline.size
            });
            let lo = uv[0].min(uv[1]).min(uv[2]);
            let hi = uv[0].max(uv[1]).max(uv[2]);
            if hi.x <= 0. || lo.x >= 1. {
                continue;
            }
            let area = (uv[1] - uv[0]).perp_dot(uv[2] - uv[0]);
            if !area.is_finite() || area == 0. {
                continue;
            }
            let clip = uv.map(|p| DVec4::new(2. * p.x - 1., 1. - 2. * p.y, 0.5, 1.));
            let mut cached_lod = None;
            for y in sample_range(lo.y, hi.y, height) {
                let scan_y = (y as f64 + 0.5) / height as f64;
                intersections(&uv, scan_y, &mut edges);
                let [x0, x1] = edges[..] else { continue };
                let xs = sample_range(x0.min(x1), x0.max(x1), width);
                budget = budget
                    .checked_sub(1 + xs.len())
                    .context("Region material sampling exceeds work budget")?;
                for x in xs {
                    let sample = &mut samples[y * width + x];
                    if *sample != 1 {
                        continue;
                    }
                    if face.part.alpha != AlphaMode::Opaque {
                        let pos = DVec2::new((x as f64 + 0.5) / width as f64, scan_y);
                        let w1 = (pos - uv[0]).perp_dot(uv[2] - uv[0]) / area;
                        let w2 = (uv[1] - uv[0]).perp_dot(pos - uv[0]) / area;
                        let weights =
                            DVec3::new(1. - w1 - w2, w1, w2).clamp(DVec3::ZERO, DVec3::ONE);
                        let visible = material_covered(
                            model,
                            &face,
                            weights / weights.element_sum(),
                            |image_size| {
                                if let Some(lod) = cached_lod {
                                    return Ok(lod);
                                }
                                let lod = uv_lod(
                                    &face,
                                    clip,
                                    Query {
                                        ndc: [0., 0.],
                                        size,
                                    },
                                    image_size,
                                )?;
                                cached_lod = Some(lod);
                                Ok(lod)
                            },
                            &mut mips,
                        )?;
                        if !visible {
                            continue;
                        }
                    }
                    *sample = 2;
                }
            }
        }
    }
    let mut alpha = Vec::with_capacity(width * height / 4);
    for rows in samples.chunks_exact(width * 2) {
        for x in (0..width).step_by(2) {
            let count = [rows[x], rows[x + 1], rows[width + x], rows[width + x + 1]]
                .into_iter()
                .filter(|n| *n == 2)
                .count();
            alpha.push(((count * 255 + 2) / 4) as u8);
        }
    }
    Ok((outline, alpha))
}

fn sample_range(min: f64, max: f64, size: usize) -> std::ops::Range<usize> {
    let index = |v: f64| ((v * size as f64 - 0.5).ceil() as usize).min(size);
    index(min)..index(max)
}

fn intersections(polygon: &[DVec2], y: f64, edges: &mut Vec<f64>) {
    edges.clear();
    let mut a = polygon[polygon.len() - 1];
    for &b in polygon {
        if (a.y > y) != (b.y > y) {
            edges.push(a.x + (b.x - a.x) * ((y - a.y) / (b.y - a.y)));
        }
        a = b;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn anchor(triangle: usize, corner: usize) -> Anchor {
        let mut weights = [0.; 3];
        weights[corner] = 1.;
        Anchor {
            node: 0,
            mesh: 0,
            primitive: 0,
            triangle,
            weights,
            side: Side::Front,
        }
    }

    fn window() -> (Model, [Anchor; 4]) {
        let (json, binary) = crate::model_asset::tests::fixture();
        let mut model =
            crate::model_asset::load_bytes(&crate::model_asset::tests::glb(json, binary), None)
                .unwrap();
        let part = &mut model.meshes[0][0];
        let vertex = part.vertices[0].clone();
        part.vertices = [
            [0., 0.],
            [4., 0.],
            [4., 4.],
            [0., 4.],
            [1., 1.],
            [3., 1.],
            [3., 3.],
            [1., 3.],
        ]
        .map(|[x, y]| {
            let mut v = vertex.clone();
            v.position = [x, y, 0.];
            v
        })
        .into();
        part.indices.clear();
        for i in 0..4 {
            let j = (i + 1) % 4;
            part.indices
                .extend_from_slice(&[i, j, i + 4, j, j + 4, i + 4]);
        }
        part.alpha = AlphaMode::Opaque;
        let ring = [0, 2, 4, 6].map(|t| Anchor {
            node: model.instances[0].node,
            ..anchor(t, 0)
        });
        (model, ring)
    }

    #[test]
    fn textured_cutout_concave_boundary_and_transparent_faces() {
        let (mut model, ring) = window();
        let (json, bytes) = crate::model_texture::fixture();
        let textured =
            crate::model_asset::load_bytes(&crate::model_asset::tests::glb(json, bytes), None)
                .unwrap();
        let part = &mut model.meshes[0][0];
        part.texture = textured.meshes[0][0].texture;
        part.indices = vec![0, 1, 2, 0, 2, 3];
        for v in &mut part.vertices {
            v.uv = [v.position[0] / 4., v.position[1] / 4.];
        }
        model.textures = textured.textures;
        model.images = textured.images;
        for image in model.images.values_mut() {
            for (i, rgba) in std::sync::Arc::make_mut(&mut image.rgba)
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .enumerate()
            {
                rgba[3] = if i % 2 == 0 { 0 } else { 255 };
            }
        }
        for texture in model.textures.values_mut() {
            texture.mag = gltf::texture::MagFilter::Nearest;
        }
        part.alpha = AlphaMode::Mask { cutoff: 0.5 };
        let at = |i, j| Anchor {
            node: ring[0].node,
            ..anchor(i, j)
        };
        let corners = [
            at(0, 0),
            at(0, 1),
            at(0, 2),
            Anchor {
                weights: [0.4, 0., 0.6],
                ..at(0, 0)
            },
            at(1, 2),
        ];
        let (_, mask) = region_mask(&model, &model.instances, &corners, [40, 40]).unwrap();
        assert_eq!(mask[35 * 40 + 8], 0, "texture hole");
        assert_eq!(mask[35 * 40 + 33], 255, "solid texture");
        assert_eq!(mask[3 * 40 + 24], 0, "concave notch");
        assert!(
            mask.iter().any(|a| *a > 0 && *a < 255),
            "antialiased diagonal"
        );
        model.meshes[0][0].alpha = AlphaMode::Blend;
        for v in &mut model.meshes[0][0].vertices {
            v.color[3] = 0.;
        }
        let (_, mask) = region_mask(&model, &model.instances, &corners, [9, 13]).unwrap();
        assert!(mask.iter().all(|a| *a == 0));
        assert!(region_mask(&model, &model.instances, &corners, [0, 32]).is_err());
        assert!(region_mask(&model, &model.instances, &corners, [1025, 1]).is_err());
    }

    #[test]
    fn hollow_wall_mask_preserves_opening_after_reflection_and_overlaps() {
        let (mut model, ring) = window();
        let mut duplicate = model.meshes[0][0].clone();
        duplicate.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
        for v in &mut duplicate.vertices {
            v.position[2] -= 0.1;
        }
        model.meshes[0].push(duplicate);
        let duplicate = model.meshes[0][0].clone();
        model.meshes[0].push(duplicate);
        for scale in [1., -1.] {
            let mut instances = model.instances.clone();
            instances[0].world = Mat4::from_scale_rotation_translation(
                glam::Vec3::new(scale, 1., 1.),
                glam::Quat::from_rotation_x(0.4),
                glam::Vec3::new(3., 4., 5.),
            );
            let (_, mask) = region_mask(&model, &instances, &ring, [32, 32]).unwrap();
            for (i, a) in mask.iter().enumerate() {
                let inside = (8..24).contains(&(i % 32)) && (8..24).contains(&(i / 32));
                assert_eq!(*a, if inside { 0 } else { 255 }, "pixel {i}");
            }
        }
    }
}
