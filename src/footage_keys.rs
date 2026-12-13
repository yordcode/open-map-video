//! Original-footage vertex corrections; evaluation is shared by preview and export.
use crate::project::Region;
use crate::tracking_plane::Plane;
use serde::{Deserialize, Serialize};
pub const EPS: f32 = 0.0001;
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Key {
    pub time: f32,
    pub rings: Vec<Vec<[f64; 2]>>,
}
fn valid(r: &Region, key: &Key) -> bool {
    key.time.is_finite()
        && (0.0..=86400.0).contains(&key.time)
        && r.curve.is_empty()
        && key.rings.len() == r.ring_names().len()
        && key.rings.iter().enumerate().all(|(i, p)| {
            r.ring(i).is_some_and(|base| base.len() == p.len())
                && crate::footage_region::valid_ring(p)
        })
}
fn capacity(r: &Region) -> usize {
    let count = r
        .polygons()
        .map(|(outer, holes)| outer.len() + holes.iter().map(Vec::len).sum::<usize>())
        .sum::<usize>();
    256.min(131072 / count.max(1))
}
pub fn normalize(r: &mut Region) {
    let mut keys = std::mem::take(&mut r.vertex_keys);
    keys.retain(|key| valid(r, key));
    keys.sort_by(|a, b| a.time.total_cmp(&b.time));
    for key in keys {
        if let Some(last) = r.vertex_keys.last_mut()
            && (last.time - key.time).abs() < EPS
        {
            *last = key;
        } else {
            r.vertex_keys.push(key);
        }
    }
    r.vertex_keys.truncate(capacity(r));
}
pub fn insert(r: &mut Region, key: Key) -> anyhow::Result<()> {
    if !valid(r, &key) {
        anyhow::bail!("Vertex key must retain valid ring topology and footage time");
    }
    if let Some(existing) = r
        .vertex_keys
        .iter_mut()
        .find(|k| (k.time - key.time).abs() < EPS)
    {
        *existing = key;
    } else {
        if r.vertex_keys.len() >= capacity(r) {
            anyhow::bail!("Vertex-key storage limit reached");
        }
        r.vertex_keys.push(key);
        r.vertex_keys.sort_by(|a, b| a.time.total_cmp(&b.time));
    }
    Ok(())
}
pub fn at(r: &Region, time: f32) -> Option<&Key> {
    r.vertex_keys
        .iter()
        .find(|key| (key.time - time).abs() < EPS)
}
/// Add interpolated absolute-footage residuals to the current plane; exact manual keys need no plane.
pub fn evaluate(
    r: &Region,
    time: f32,
    current: Option<Plane>,
    mut at_plane: impl FnMut(f32) -> Option<Plane>,
) -> Option<Vec<Vec<[f64; 2]>>> {
    if !time.is_finite()
        || r.vertex_keys.len() > capacity(r)
        || !r
            .vertex_keys
            .windows(2)
            .all(|w| w[1].time - w[0].time >= EPS)
    {
        return None;
    }
    if let Some(key) = at(r, time) {
        return valid(r, key).then(|| key.rings.clone());
    }
    let current = current?;
    let keys = &r.vertex_keys;
    let residual = if keys.is_empty() {
        None
    } else {
        let right = keys.partition_point(|key| key.time < time);
        let a = &keys[right.saturating_sub(1)];
        let b = &keys[right.min(keys.len() - 1)];
        let amount = if b.time > a.time {
            ((time - a.time) / (b.time - a.time)).clamp(0.0, 1.0) as f64
        } else {
            0.0
        };
        if !valid(r, a) || !valid(r, b) {
            return None;
        }
        let pa = at_plane(a.time)?;
        let pb = if (a.time - b.time).abs() < EPS {
            pa
        } else {
            at_plane(b.time)?
        };
        Some((a, b, pa, pb, amount))
    };
    let mut rings = vec![];
    for ring in 0..r.ring_names().len() {
        let mut result = vec![];
        for (vertex, p) in r.ring(ring)?.iter().enumerate() {
            let mut now = current.project(*p)?;
            if let Some((a, b, pa, pb, t)) = residual {
                let base_a = pa.project(*p)?;
                let base_b = pb.project(*p)?;
                for axis in 0..2 {
                    now[axis] += (a.rings[ring][vertex][axis] - base_a[axis]) * (1.0 - t)
                        + (b.rings[ring][vertex][axis] - base_b[axis]) * t;
                }
            }
            result.push(now);
        }
        if !crate::footage_region::valid_ring(&result) {
            return None;
        }
        rings.push(result);
    }
    Some(rings)
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::Region;
    use crate::tracking::Pose;
    use crate::tracking_plane::Plane;
    fn region() -> Region {
        Region::new(
            "Vertex keys".into(),
            vec![[0.2, 0.2], [0.4, 0.2], [0.3, 0.4]],
        )
    }
    fn plane(time: f32) -> Option<Plane> {
        Plane::from_pose(
            Pose {
                center: [0.5 + time * 0.1, 0.5],
                ..Default::default()
            },
            0.75,
        )
    }
    #[test]
    fn frame_keys_preserve_targets_interpolate_residuals_and_survive_new_motion() {
        let mut r = region();
        let base = r.points.clone();
        insert(
            &mut r,
            Key {
                time: 0.0,
                rings: vec![base.clone()],
            },
        )
        .unwrap();
        let mut points = base.clone();
        for p in &mut points {
            p[0] += 0.2;
        }
        insert(
            &mut r,
            Key {
                time: 1.0,
                rings: vec![points.clone()],
            },
        )
        .unwrap();
        let sample = evaluate(&r, 0.5, plane(0.5), plane).unwrap();
        assert!((sample[0][0][0] - 0.3).abs() < 1e-7);
        let exact = evaluate(&r, 1.0, None, |_| None).unwrap();
        assert_eq!(exact[0], points);
        let changed = |time: f32| {
            Plane::from_pose(
                Pose {
                    center: [0.5 + time * 0.2, 0.5],
                    ..Default::default()
                },
                0.75,
            )
        };
        assert_eq!(evaluate(&r, 1.0, changed(1.0), changed).unwrap()[0], points);
        let saved: Region = serde_json::from_str(&serde_json::to_string(&r).unwrap()).unwrap();
        assert_eq!(saved.vertex_keys, r.vertex_keys);
        assert!(evaluate(&r, 0.5, None, plane).is_none());
        assert!(evaluate(&r, 0.5, plane(0.5), |_| None).is_none());
    }
    #[test]
    fn normalization_orders_keys_keeps_latest_duplicate_and_drops_invalid_shapes() {
        let mut r = region();
        let base = r.points.clone();
        let mut changed = base.clone();
        for p in &mut changed {
            p[0] += 0.1;
        }
        r.vertex_keys = vec![
            Key {
                time: 1.0,
                rings: vec![base.clone()],
            },
            Key {
                time: 0.0,
                rings: vec![base],
            },
            Key {
                time: 0.0,
                rings: vec![changed.clone()],
            },
            Key {
                time: 2.0,
                rings: vec![vec![[0.0, 0.0], [1.0, 1.0], [2.0, 2.0]]],
            },
        ];
        normalize(&mut r);
        assert_eq!(r.vertex_keys.len(), 2);
        assert_eq!(r.vertex_keys[0].time, 0.0);
        assert_eq!(r.vertex_keys[0].rings[0], changed);
        assert_eq!(r.vertex_keys[1].time, 1.0);
    }

    #[test]
    fn keys_validate_topology_reject_crossings_and_enforce_storage_bounds() {
        let mut r = region();
        let base = r.points.clone();
        let good = Key {
            time: 0.0,
            rings: vec![base.clone()],
        };
        insert(&mut r, good.clone()).unwrap();
        insert(&mut r, good).unwrap();
        assert_eq!(r.vertex_keys.len(), 1);
        assert!(
            insert(
                &mut r,
                Key {
                    time: 1.0,
                    rings: vec![vec![[0.0, 0.0], [1.0, 0.0]]]
                }
            )
            .is_err()
        );
        assert!(
            insert(
                &mut r,
                Key {
                    time: f32::NAN,
                    rings: vec![base.clone()]
                }
            )
            .is_err()
        );
        for index in 1..256 {
            insert(
                &mut r,
                Key {
                    time: index as f32,
                    rings: vec![base.clone()],
                },
            )
            .unwrap();
        }
        assert!(
            insert(
                &mut r,
                Key {
                    time: 256.0,
                    rings: vec![base.clone()]
                }
            )
            .is_err()
        );
        assert_eq!(r.vertex_keys.len(), 256);
    }
}
