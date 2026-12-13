//! Bounded back-to-front triangle ordering across a model viewport.
use crate::model_asset::MaterialKey;
use anyhow::{Context, Result, ensure};
use glam::{Mat4, Vec3, Vec4};
#[derive(Clone, Copy)]
pub(crate) struct Triangle {
    pub positions: [Vec3; 3],
    pub indices: [u32; 3],
    pub texture: MaterialKey,
}
pub(crate) struct Run {
    pub scene: usize,
    pub texture: MaterialKey,
    pub indices: std::ops::Range<u32>,
}
pub(crate) struct Plan {
    pub indices: Vec<Vec<u32>>,
    pub runs: Vec<Run>,
}
fn visible_depth(triangle: &Triangle, camera: Mat4) -> Result<Option<f32>> {
    let points = triangle.positions.map(|p| camera * p.extend(1.));
    ensure!(
        points.iter().all(|p| p.is_finite()),
        "Invalid transparent projection"
    );
    let mut polygon = [Vec4::ZERO; 12];
    polygon[..3].copy_from_slice(&points);
    let mut count = 3;
    for plane in 0..6 {
        if count == 0 {
            return Ok(None);
        }
        let distance = |p: Vec4| match plane {
            0 => p.z as f64,
            1 => p.w as f64 - p.z as f64,
            2 => p.w as f64 + p.x as f64,
            3 => p.w as f64 - p.x as f64,
            4 => p.w as f64 + p.y as f64,
            _ => p.w as f64 - p.y as f64,
        };
        let mut next = [Vec4::ZERO; 12];
        let mut length = 0;
        for index in 0..count {
            let a = polygon[(index + count - 1) % count];
            let b = polygon[index];
            let da = distance(a);
            let db = distance(b);
            if (da >= 0.) != (db >= 0.) {
                ensure!(length < 12, "Transparent clipping exceeds polygon budget");
                let t = da / (da - db);
                next[length] = Vec4::from_array(std::array::from_fn(|axis| {
                    (a[axis] as f64 + (b[axis] as f64 - a[axis] as f64) * t) as f32
                }));
                length += 1;
            }
            if db >= 0. {
                ensure!(length < 12, "Transparent clipping exceeds polygon budget");
                next[length] = b;
                length += 1;
            }
        }
        polygon = next;
        count = length;
    }
    let (z, w) = polygon[..count]
        .iter()
        .fold((0., 0.), |(z, w), p| (z + p.z as f64, w + p.w as f64));
    Ok((w > 1e-6).then(|| (z / w).clamp(0., 1.) as f32))
}
pub(crate) fn plan(groups: &[(&[Triangle], Mat4)]) -> Result<Plan> {
    ensure!(groups.len() <= 40, "Blended viewport exceeds 40 scenes");
    let count = groups
        .iter()
        .try_fold(0usize, |sum, (triangles, _)| {
            sum.checked_add(triangles.len())
        })
        .context("Transparent work overflow")?;
    ensure!(
        count <= 200_000,
        "Blended viewport exceeds 200000 triangles"
    );
    struct Item {
        scene: usize,
        triangle: usize,
        depth: f32,
    }
    let mut items = Vec::with_capacity(count);
    for (scene, (triangles, camera)) in groups.iter().enumerate() {
        ensure!(camera.is_finite(), "Invalid transparent camera");
        for (index, triangle) in triangles.iter().enumerate() {
            if let Some(depth) = visible_depth(triangle, *camera)? {
                items.push(Item {
                    scene,
                    triangle: index,
                    depth,
                });
            }
        }
    }
    items.sort_unstable_by(|a, b| {
        b.depth
            .total_cmp(&a.depth)
            .then(a.scene.cmp(&b.scene))
            .then(a.triangle.cmp(&b.triangle))
    });
    let mut result = Plan {
        indices: vec![Vec::new(); groups.len()],
        runs: Vec::new(),
    };
    for item in items {
        let triangle = &groups[item.scene].0[item.triangle];
        let indices = &mut result.indices[item.scene];
        let start = indices.len() as u32;
        indices.extend(triangle.indices);
        let end = indices.len() as u32;
        if let Some(last) = result.runs.last_mut()
            && last.scene == item.scene
            && last.texture == triangle.texture
        {
            last.indices.end = end;
        } else {
            ensure!(
                result.runs.len() < 4096,
                "Blended viewport exceeds 4096 draw runs"
            );
            result.runs.push(Run {
                scene: item.scene,
                texture: triangle.texture,
                indices: start..end,
            });
        }
    }
    Ok(result)
}
#[cfg(test)]
mod tests {
    use glam::{Mat4, Vec3};
    #[test]
    fn transparent_plan_budgets_invalid_projection_and_camera_updates_are_explicit() {
        let triangle = super::Triangle {
            positions: [
                Vec3::new(-0.5, -0.5, 0.2),
                Vec3::new(0.5, -0.5, 0.2),
                Vec3::new(0., 0.5, 0.2),
            ],
            indices: [0, 1, 2],
            texture: None.into(),
        };
        let excess = vec![triangle; 200_001];
        assert!(super::plan(&[(&excess, Mat4::IDENTITY)]).is_err());
        let mut alternating = Vec::new();
        for index in 0..4097 {
            let mut triangle = triangle;
            triangle.texture = Some(index % 2).into();
            for p in &mut triangle.positions {
                p.z = 0.1 + index as f32 * 0.0001;
            }
            alternating.push(triangle);
        }
        assert!(super::plan(&[(&alternating, Mat4::IDENTITY)]).is_err());
        alternating.pop();
        assert_eq!(
            super::plan(&[(&alternating, Mat4::IDENTITY)])
                .unwrap()
                .runs
                .len(),
            4096
        );
        assert!(super::plan(&[(&[triangle], Mat4::from_cols_array(&[f32::NAN; 16]))]).is_err());
        let mut offscreen = triangle;
        for p in &mut offscreen.positions {
            p.x += 3.;
        }
        assert!(
            super::plan(&[(&[offscreen], Mat4::IDENTITY)])
                .unwrap()
                .runs
                .is_empty()
        );
        let mut shifted = triangle;
        for p in &mut shifted.positions {
            p.z = 0.8;
        }
        shifted.indices = [3, 4, 5];
        let data = [triangle, shifted];
        let first = super::plan(&[(&data, Mat4::IDENTITY)]).unwrap();
        assert_eq!(first.runs.len(), 1);
        assert_eq!(first.indices[0], vec![3, 4, 5, 0, 1, 2]);
        let flipped = Mat4::from_scale(glam::Vec3::new(1., 1., -1.))
            * Mat4::from_translation(glam::Vec3::new(0., 0., -1.));
        let reversed = super::plan(&[(&data, flipped)]).unwrap();
        assert_eq!(reversed.runs.len(), 1);
        assert_eq!(reversed.indices[0], vec![0, 1, 2, 3, 4, 5]);
    }
    #[test]
    fn transparent_runs_distinguish_nonbase_material_bindings() {
        let mut triangle = super::Triangle {
            positions: [
                Vec3::new(-0.5, -0.5, 0.5),
                Vec3::new(0.5, -0.5, 0.5),
                Vec3::new(0., 0.5, 0.5),
            ],
            indices: [0, 1, 2],
            texture: None.into(),
        };
        let first = triangle;
        triangle.texture.0[3] = Some(0);
        let plan = super::plan(&[(&[first, triangle], Mat4::IDENTITY)]).unwrap();
        assert_eq!(plan.runs.len(), 2);
    }
    #[test]
    fn transparent_plan_sorts_globally_and_preserves_material_runs() {
        let triangle = |z, texture| super::Triangle {
            positions: [
                Vec3::new(-0.5, -0.5, z),
                Vec3::new(0.5, -0.5, z),
                Vec3::new(0., 0.5, z),
            ],
            indices: [0, 1, 2],
            texture: super::MaterialKey::from(texture),
        };
        let a = [triangle(0.2, None), triangle(0.8, Some(0))];
        let b = [triangle(0.5, None)];
        let plan = super::plan(&[(&a, Mat4::IDENTITY), (&b, Mat4::IDENTITY)]).unwrap();
        assert_eq!(
            plan.runs
                .iter()
                .map(|run| (run.scene, run.texture.0[0]))
                .collect::<Vec<_>>(),
            vec![(0, Some(0)), (1, None), (0, None)]
        );
        assert_eq!(plan.indices[0], vec![0, 1, 2, 0, 1, 2]);
        let hidden = [triangle(-0.5, None), triangle(1.5, None)];
        assert!(
            super::plan(&[(&hidden, Mat4::IDENTITY)])
                .unwrap()
                .runs
                .is_empty()
        );
        let mut crossing = triangle(0.2, None);
        crossing.positions[0].z = -0.5;
        assert_eq!(
            super::plan(&[(&[crossing], Mat4::IDENTITY)])
                .unwrap()
                .runs
                .len(),
            1
        );
    }
}
