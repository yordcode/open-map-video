//! Original offline models used by the desktop model library.
use super::{
    Asset, Model,
    mesh::{Mesh, encode_single},
};
use anyhow::Result;
use glam::Vec3;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Category {
    Buildings,
    Infrastructure,
    Transport,
}

impl Category {
    pub const ALL: [Self; 3] = [Self::Buildings, Self::Infrastructure, Self::Transport];

    pub fn label(self) -> &'static str {
        match self {
            Self::Buildings => "Buildings",
            Self::Infrastructure => "Infrastructure",
            Self::Transport => "Transport",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Preset {
    Sala,
    Stupa,
    Footbridge,
    RailStop,
    RiverFerry,
    CityBus,
    StiltHouse,
    TukTuk,
}

impl Preset {
    pub const ALL: [Self; 8] = [
        Self::Sala,
        Self::Stupa,
        Self::Footbridge,
        Self::RailStop,
        Self::RiverFerry,
        Self::CityBus,
        Self::StiltHouse,
        Self::TukTuk,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::Sala => "sala",
            Self::Stupa => "stupa",
            Self::Footbridge => "footbridge",
            Self::RailStop => "rail-stop",
            Self::RiverFerry => "river-ferry",
            Self::CityBus => "city-bus",
            Self::StiltHouse => "stilt-house",
            Self::TukTuk => "tuk-tuk",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Sala => "Open-sided sala",
            Self::Stupa => "Bell-shaped stupa",
            Self::Footbridge => "Timber footbridge",
            Self::RailStop => "Railway stop",
            Self::RiverFerry => "River ferry",
            Self::CityBus => "City bus",
            Self::StiltHouse => "Timber stilt house",
            Self::TukTuk => "Tuk-tuk",
        }
    }

    pub fn category(self) -> Category {
        match self {
            Self::Sala | Self::Stupa | Self::StiltHouse => Category::Buildings,
            Self::Footbridge | Self::RailStop => Category::Infrastructure,
            Self::RiverFerry | Self::CityBus | Self::TukTuk => Category::Transport,
        }
    }

    pub fn keywords(self) -> &'static str {
        match self {
            Self::Sala => "Thailand Thai pavilion ศาลา",
            Self::Stupa => "Myanmar Burma pagoda landmark စေတီ",
            Self::Footbridge => "Myanmar Thailand pedestrian bridge crossing",
            Self::RailStop => "Myanmar Thailand station platform train",
            Self::RiverFerry => "Myanmar Thailand boat pier water",
            Self::CityBus => "Myanmar Thailand road vehicle transit",
            Self::StiltHouse => "Myanmar Burmese rural home timber teak အိမ် သစ်သား",
            Self::TukTuk => "Thailand Bangkok three wheeler rickshaw ตุ๊กตุ๊ก",
        }
    }

    pub fn load(self) -> Result<(Asset, Model)> {
        let bytes = encode_single(self.name(), self.mesh())?;
        Asset::from_glb(self.name().to_owned(), bytes, true)
    }

    pub fn preview(self) -> Vec<PreviewTriangle> {
        let mesh = self.mesh();
        let forward = Vec3::new(1.1, 0.8, 1.3).normalize();
        let right = Vec3::Y.cross(forward).normalize();
        let up = forward.cross(right);
        let light = Vec3::new(0.35, 0.9, 0.5).normalize();
        let positions = mesh.positions.as_chunks::<3>().0;
        let mut triangles = Vec::new();
        let (mut min, mut max) = (
            glam::Vec2::splat(f32::INFINITY),
            glam::Vec2::splat(f32::NEG_INFINITY),
        );
        for triangle in mesh.indices.as_chunks::<3>().0 {
            let [a, b, c] = triangle.map(|i| Vec3::from_array(positions[i as usize]));
            let normal = (b - a).cross(c - a).normalize_or_zero();
            if normal.dot(forward) <= 0. {
                continue;
            }
            let depth = (a + b + c).dot(forward);
            let points = [a, b, c].map(|p| glam::Vec2::new(p.dot(right), -p.dot(up)));
            for p in points {
                min = min.min(p);
                max = max.max(p);
            }
            let colors = &mesh.colors[triangle[0] as usize * 4..][..3];
            let shade = 0.47 + 0.53 * normal.dot(light).max(0.);
            let rgb = [colors[0], colors[1], colors[2]]
                .map(|component| ((component * shade).powf(1. / 2.2) * 255.) as u8);
            triangles.push((depth, points, rgb));
        }
        triangles.sort_by(|a, b| a.0.total_cmp(&b.0));
        let scale = (max - min).max_element().max(0.001);
        let center = (max + min) * 0.5;
        triangles
            .into_iter()
            .map(|(_, points, rgb)| PreviewTriangle {
                points: points.map(|p| ((p - center) / scale).to_array()),
                rgb,
            })
            .collect()
    }

    fn mesh(self) -> Mesh {
        let mut b = Builder::default();
        let wood = [0.36, 0.16, 0.06];
        let rust = [0.68, 0.16, 0.065];
        let plaster = [0.88, 0.78, 0.58];
        let blue = [0.055, 0.26, 0.34];
        let glass = [0.065, 0.15, 0.19];
        match self {
            Self::Sala => {
                b.block([0., 0.12, 0.], [3.5, 0.24, 2.7], plaster);
                for x in [-1.35, 1.35] {
                    for z in [-0.95, 0.95] {
                        b.block([x, 1.24, z], [0.18, 2., 0.18], wood);
                    }
                }
                b.roof(2.2, 3.2, 3.9, 2.9, rust);
                b.roof(2.85, 3.55, 2.9, 2.15, rust);
            }
            Self::Stupa => {
                b.block([0., 0.17, 0.], [3.2, 0.34, 3.2], plaster);
                b.block([0., 0.46, 0.], [2.75, 0.24, 2.75], plaster);
                let gold = [0.88, 0.56, 0.09];
                b.rings(
                    &[
                        (1.22, 0.58),
                        (1.21, 0.83),
                        (0.94, 0.91),
                        (0.96, 1.18),
                        (0.93, 1.46),
                        (0.76, 1.78),
                        (0.41, 2.14),
                        (0.38, 2.31),
                        (0.48, 2.4),
                        (0.29, 2.55),
                        (0.21, 2.91),
                        (0.08, 3.33),
                        (0.004, 3.57),
                    ],
                    gold,
                );
            }
            Self::Footbridge => {
                b.block([0., 0.7, 0.], [5.2, 0.18, 1.55], wood);
                for x in [-2.2, 0., 2.2] {
                    for z in [-0.58, 0.58] {
                        b.block([x, 0.35, z], [0.19, 0.7, 0.19], wood);
                    }
                }
                for z in [-0.68, 0.68] {
                    for x in [-2.4, -1.2, 0., 1.2, 2.4] {
                        b.block([x, 1.05, z], [0.11, 0.65, 0.11], wood);
                    }
                    b.block([0., 1.39, z], [5.05, 0.12, 0.13], wood);
                }
            }
            Self::RailStop => {
                b.block([0., 0.18, 0.], [5.3, 0.36, 2.25], plaster);
                for x in [-2., 0., 2.] {
                    b.block([x, 1.27, -0.52], [0.16, 1.86, 0.16], blue);
                }
                b.roof(2.16, 2.51, 5., 2.15, rust);
                b.block([0., 0.82, -0.46], [2.8, 0.14, 0.42], wood);
                b.block([0., 1.8, -0.4], [1.4, 0.36, 0.1], blue);
            }
            Self::RiverFerry => {
                let stern = -2.18;
                let deck = [
                    [stern, 0.48, -0.82],
                    [1.48, 0.48, -0.82],
                    [2.5, 0.48, 0.],
                    [1.48, 0.48, 0.82],
                    [stern, 0.48, 0.82],
                ];
                let bottom = deck.map(|[x, _, z]| [x * 0.89, 0., z * 0.68]);
                for i in 0..deck.len() {
                    let j = (i + 1) % deck.len();
                    b.face(&[deck[i], deck[j], bottom[j], bottom[i]], blue);
                }
                b.face(&bottom, blue);
                b.face(&deck.into_iter().rev().collect::<Vec<_>>(), plaster);
                b.block([-0.4, 0.8, 0.], [2.45, 0.64, 1.19], glass);
                b.block([-0.36, 1.18, 0.], [2.65, 0.15, 1.35], plaster);
            }
            Self::CityBus => {
                b.block([0., 0.83, 0.], [4.6, 0.9, 1.45], rust);
                b.block([0.03, 1.54, 0.], [4.44, 0.55, 1.4], glass);
                b.block([0., 1.87, 0.], [4.63, 0.15, 1.5], plaster);
                for x in [-1.48, 1.48] {
                    for z in [-0.73, 0.73] {
                        b.wheel(x, z);
                    }
                }
            }
            Self::StiltHouse => {
                let wall = [0.55, 0.30, 0.14];
                for x in [-1.55, 0., 1.55] {
                    for z in [-1.10, 1.10] {
                        b.block([x, 0.7, z], [0.17, 1.4, 0.17], wood);
                    }
                }
                b.block([0., 1.45, 0.], [3.65, 0.20, 2.70], wood);
                b.block([-0.42, 2.20, 0.], [2.60, 1.40, 2.35], wall);
                for x in [-1.13, 0.30] {
                    b.block([x, 2.22, 1.19], [0.62, 0.60, 0.06], wood);
                    b.block([x, 2.22, 1.23], [0.48, 0.46, 0.03], glass);
                }
                for z in [-1.1, 1.1] {
                    b.block([1.60, 2.22, z], [0.13, 1.56, 0.13], wood);
                }
                b.roof(2.90, 3.90, 4.15, 3.1, rust);
                for step in 0..7 {
                    let step = step as f32;
                    let height = 0.20 + 0.225 * step;
                    b.block(
                        [1.28, height * 0.5, 2.90 - 0.25 * step],
                        [0.78, height, 0.25],
                        wood,
                    );
                }
            }
            Self::TukTuk => {
                let canopy = [0.73, 0.31, 0.07];
                b.block([-0.35, 0.59, 0.], [1.9, 0.24, 1.12], blue);
                b.block([-0.98, 0.94, 0.], [0.6, 0.52, 1.08], blue);
                b.block([-0.63, 0.92, 0.], [0.46, 0.16, 0.93], wood);
                b.block([0.31, 0.93, 0.], [0.44, 0.12, 0.66], wood);
                b.block([1.04, 0.64, 0.], [0.74, 0.25, 0.41], blue);
                b.block([1.20, 0.99, 0.], [0.13, 0.47, 0.55], blue);
                b.block([1.29, 1.06, 0.], [0.07, 0.15, 0.23], plaster);
                for z in [-0.52, 0.52] {
                    b.wheel(-0.80, z);
                    for x in [-1.12, 0.69] {
                        b.block([x, 1.43, z], [0.07, 0.98, 0.07], blue);
                    }
                }
                b.wheel(1.17, 0.);
                b.roof(1.88, 2.03, 2.50, 1.29, canopy);
            }
        }
        b.0
    }
}

pub struct PreviewTriangle {
    pub points: [[f32; 2]; 3],
    pub rgb: [u8; 3],
}

#[derive(Default)]
struct Builder(Mesh);

impl Builder {
    fn face(&mut self, face: &[[f32; 3]], rgb: [f32; 3]) {
        let start = (self.0.positions.len() / 3) as u32;
        let normal = (Vec3::from_array(face[1]) - Vec3::from_array(face[0]))
            .cross(Vec3::from_array(face[2]) - Vec3::from_array(face[0]))
            .normalize();
        for point in face {
            self.0.positions.extend(point);
            self.0.colors.extend([rgb[0], rgb[1], rgb[2], 1.]);
            self.0.normals.extend(normal.to_array());
        }
        for corner in 1..face.len() as u32 - 1 {
            self.0
                .indices
                .extend([start, start + corner, start + corner + 1]);
        }
    }

    fn block(&mut self, center: [f32; 3], size: [f32; 3], color: [f32; 3]) {
        let [x, y, z] = center;
        let [w, h, d] = size.map(|size| size * 0.5);
        let p = [
            [x - w, y - h, z - d],
            [x + w, y - h, z - d],
            [x + w, y + h, z - d],
            [x - w, y + h, z - d],
            [x - w, y - h, z + d],
            [x + w, y - h, z + d],
            [x + w, y + h, z + d],
            [x - w, y + h, z + d],
        ];
        for indices in [
            [3, 2, 1, 0],
            [4, 5, 6, 7],
            [0, 4, 7, 3],
            [1, 2, 6, 5],
            [3, 7, 6, 2],
            [0, 1, 5, 4],
        ] {
            self.face(&indices.map(|i| p[i]), color);
        }
    }

    fn roof(&mut self, eave: f32, ridge: f32, width: f32, depth: f32, color: [f32; 3]) {
        let x = width / 2.;
        let z = depth / 2.;
        let a = [-x, eave, -z];
        let b = [x, eave, -z];
        let c = [x, eave, z];
        let d = [-x, eave, z];
        let e = [-x, ridge, 0.];
        let f = [x, ridge, 0.];
        self.face(&[a, e, f, b], color);
        self.face(&[e, d, c, f], color);
        self.face(&[a, d, e], color);
        self.face(&[b, f, c], color);
        self.face(&[a, b, c, d], color);
    }

    fn rings(&mut self, rings: &[(f32, f32)], color: [f32; 3]) {
        let point = |angle: usize, (radius, height): (f32, f32)| {
            let (s, c) = (angle as f32 * std::f32::consts::TAU / 20.).sin_cos();
            [c * radius, height, s * radius]
        };
        for levels in rings.windows(2) {
            for i in 0..20 {
                self.face(
                    &[
                        point(i, levels[0]),
                        point(i, levels[1]),
                        point(i + 1, levels[1]),
                        point(i + 1, levels[0]),
                    ],
                    color,
                );
            }
        }
        let top = (0..20)
            .rev()
            .map(|i| point(i, rings[rings.len() - 1]))
            .collect::<Vec<_>>();
        self.face(&top, color);
    }

    fn wheel(&mut self, x: f32, z: f32) {
        let point = |i: usize, depth: f32| {
            let (s, c) = (i as f32 * std::f32::consts::TAU / 12.).sin_cos();
            [x + c * 0.36, 0.37 + s * 0.36, z + depth]
        };
        let color = [0.033, 0.036, 0.04];
        for i in 0..12 {
            self.face(
                &[
                    point(i, -0.15),
                    point(i + 1, -0.15),
                    point(i + 1, 0.15),
                    point(i, 0.15),
                ],
                color,
            );
        }
        for (reverse, depth) in [(true, -0.15), (false, 0.15)] {
            let disc: Vec<_> = (0..12)
                .map(|i| point(if reverse { 11 - i } else { i }, depth))
                .collect();
            self.face(&disc, color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stock_models_are_distinct_portable_meshes_with_previews() {
        let mut digests = std::collections::HashSet::new();
        for preset in Preset::ALL {
            let (asset, model) = preset.load().unwrap();
            assert!(digests.insert(asset.digest.clone()));
            assert_eq!(asset.name, preset.name());
            assert!(model.bounds[0].abs().max_element() < 10.);
            assert!(model.bounds[1].y > 0.5);
            assert_eq!(asset.load().unwrap().meshes, model.meshes);
            let preview = preset.preview();
            assert!(!preview.is_empty());
            assert!(
                preview
                    .iter()
                    .flat_map(|t| t.points)
                    .flatten()
                    .all(|v| v.is_finite())
            );
        }
    }
}
