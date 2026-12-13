use super::surface_mesh;
use crate::{
    geo::{View, to_world},
    project::Camera,
};
use glam::DVec2;
use openmapvideo_model3d::model_surface::Occluder;

fn depth_at(mesh: &Occluder, clip_xy: DVec2) -> Option<f64> {
    mesh.indices
        .as_chunks::<3>()
        .0
        .iter()
        .filter_map(|tri| {
            let [a, b, c] = tri.map(|i| {
                let [x, y, z, w] = mesh.vertices[i as usize].map(f64::from);
                (DVec2::new(x / w, y / w), z / w)
            });
            let ab = b.0 - a.0;
            let ac = c.0 - a.0;
            let area = ab.perp_dot(ac);
            if area.abs() < 1e-12 {
                return None;
            }
            let d = clip_xy - a.0;
            let u = d.perp_dot(ac) / area;
            let v = ab.perp_dot(d) / area;
            (u >= -1e-8 && v >= -1e-8 && u + v <= 1. + 1e-8)
                .then_some(a.1 + u * (b.1 - a.1) + v * (c.1 - a.1))
        })
        .min_by(f64::total_cmp)
}

#[test]
fn morphed_map_depth_reaches_the_visible_cap() {
    let camera = Camera {
        center: [0., 0.],
        zoom: 4.35,
        bearing: 0.,
        pitch: 0.,
    };
    let view = View::new(&camera, [1920., 1080.], true);
    let (center, angle) = view.globe_cap();
    let limb = center[0] + angle.to_degrees();
    let mesh = surface_mesh(&view).unwrap();
    for latitude in [-0.3, 0.3] {
        for offset in [-0.18, 0.18] {
            let world = to_world([limb + offset, latitude]);
            let visible = offset < 0.;
            assert_eq!(view.project(world).is_some(), visible);
            let clip = view.globe_contour_clip(world);
            let xy = DVec2::new(clip.x, clip.y) / clip.w;
            assert!(
                xy.abs().max_element() < 1.,
                "fixture is inside the viewport"
            );
            let actual = depth_at(&mesh, xy);
            assert_eq!(actual.is_some(), visible, "limb offset {offset}°");
            if let Some(actual) = actual {
                assert!((actual - clip.z / clip.w).abs() < 0.0001);
            }
        }
    }
}

#[test]
fn raised_tile_triangles_keep_texture_coordinates_in_flat_and_curved_views() {
    use super::{GlobeClip, TileId, tile_triangles};
    use crate::geo::to_lonlat;
    use glam::DVec4;

    let tile = TileId {
        z: 8,
        x: 198,
        y: 116,
    };
    let anchor = to_lonlat([198.5 / 256., 116.5 / 256.]);
    for (zoom, globe) in [(8., false), (4.35, true), (3., true)] {
        let view = View::new(
            &Camera {
                center: anchor,
                zoom,
                bearing: 20.,
                pitch: 35.,
            },
            [1280., 720.],
            globe,
        );
        let clipped = GlobeClip::new(&view);
        let mut centers = Vec::new();
        tile_triangles(
            &view,
            clipped.as_ref(),
            tile,
            0,
            crate::geo::tile_subdivisions(tile),
            |[u, v]| 1800. * f64::from(u) + 600. * f64::from(v),
            |vertices, indices| {
                assert!(indices.iter().all(|&i| (i as usize) < vertices.len()));
                centers.extend(
                    vertices
                        .iter()
                        .filter(|v| v.uv == [0.5, 0.5])
                        .map(|v| v.clip),
                );
            },
        );
        let center = view.model_to_clip(anchor).unwrap() * DVec4::new(0., 1200., 0., 1.);
        assert!(!centers.is_empty(), "zoom {zoom}");
        assert!(
            centers
                .iter()
                .all(|clip| (*clip - center).abs().max_element() < 1e-8)
        );
    }
}
