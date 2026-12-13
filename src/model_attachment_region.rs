//! A model region keeps its editable face anchors and the coverage sampled when drawn.
use super::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use glam::DVec2;
use image::ImageEncoder;
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Patch {
    pub anchors: Vec<Anchor>,
    /// Three well-separated vertices define the affine transform of the saved texture.
    basis: [usize; 3],
    uv: [[f64; 2]; 3],
    mask_png: String,
}
impl Patch {
    pub(crate) fn valid(&self) -> bool {
        let count = self.anchors.len();
        if !(3..=openmapvideo_model3d::model_surface_query::MAX_OUTLINE_VERTICES).contains(&count)
            || !self.basis.iter().all(|i| *i < count)
            || self.basis[0] == self.basis[1]
            || self.basis[1] == self.basis[2]
            || self.basis[0] == self.basis[2]
            || self.mask_png.is_empty()
            || self.mask_png.len() > 2 * 1024 * 1024
            || !self.uv.iter().flatten().all(|v| (0.0..=1.0).contains(v))
        {
            return false;
        }
        let [a, b, c] = self.uv.map(DVec2::from_array);
        let first = self.anchors[0];
        (b - a).perp_dot(c - a).abs() > 1e-12
            && self.anchors.iter().all(|p| {
                p.node == first.node
                    && p.mesh == first.mesh
                    && p.weights.iter().all(|v| (0.0..=1.0).contains(v))
                    && (p.weights.iter().sum::<f64>() - 1.).abs() <= 1e-6
            })
    }

    pub fn new(
        resident: &ModelView,
        request: Option<AnimationRequest>,
        anchors: Vec<Anchor>,
    ) -> Result<Self> {
        let ring = resident.surface_outline(&anchors, request)?;
        let dims = (ring.size / ring.size.max_element() * 1024.)
            .round()
            .max(DVec2::ONE);
        let size = [dims.x as u32, dims.y as u32];
        let (_, mask) = resident.surface_region_mask(&anchors, request, size)?;
        ensure!(mask.iter().any(|a| *a > 0), "Region has no painted surface");
        let first = ring.uv[0];
        let second = (1..anchors.len())
            .max_by(|&i, &j| {
                ring.uv[i]
                    .distance_squared(first)
                    .total_cmp(&ring.uv[j].distance_squared(first))
            })
            .unwrap();
        let axis = ring.uv[second] - first;
        let area = |i: usize| axis.perp_dot(ring.uv[i] - first).abs();
        let third = (1..anchors.len())
            .max_by(|&i, &j| area(i).total_cmp(&area(j)))
            .unwrap();
        let basis = [0, second, third];
        let mut png = Vec::new();
        image::codecs::png::PngEncoder::new(&mut png).write_image(
            &mask,
            size[0],
            size[1],
            image::ExtendedColorType::L8,
        )?;
        Ok(Self {
            anchors,
            basis,
            uv: basis.map(|i| ring.uv[i].to_array()),
            mask_png: STANDARD.encode(png),
        })
    }
    pub(super) fn plane(
        &self,
        resident: &ModelView,
        request: Option<AnimationRequest>,
        placement: DMat4,
    ) -> Result<DMat4> {
        ensure!(
            (3..=openmapvideo_model3d::model_surface_query::MAX_OUTLINE_VERTICES)
                .contains(&self.anchors.len()),
            "Invalid surface region anchors"
        );
        let anchors = self.basis.map(|i| self.anchors.get(i).copied());
        let [Some(a), Some(b), Some(c)] = anchors else {
            anyhow::bail!("Missing region basis vertex")
        };
        let points = resident.surface_points(&[a, b, c], request)?;
        let [a, b, c] = points.as_slice() else {
            anyhow::bail!("Missing sampled region vertices")
        };
        let [p, q, r] = self.uv.map(DVec2::from_array);
        let u = q - p;
        let v = r - p;
        let det = u.perp_dot(v);
        ensure!(
            det.is_finite() && det.abs() > 1e-12,
            "Invalid surface region basis"
        );
        let e = placement.transform_vector3(b.position - a.position);
        let f = placement.transform_vector3(c.position - a.position);
        let right = (v.y * e - u.y * f) / det;
        let down = (u.x * f - v.x * e) / det;
        let normal = placement.transform_vector3(a.normal).normalize();
        let center = placement.transform_point3(a.position)
            + (0.5 - p.x) * right
            + (0.5 - p.y) * down
            + normal * 0.01;
        let plane = DMat4::from_cols(
            right.extend(0.),
            (-down).extend(0.),
            normal.extend(0.),
            center.extend(1.),
        );
        ensure!(valid_plane(plane), "Invalid surface region physical frame");
        Ok(plane)
    }
    pub(super) fn frame(
        &self,
        fill: [u8; 4],
        mirror: bool,
    ) -> Result<openmapvideo_model3d::model_panel::Frame> {
        ensure!(
            self.mask_png.len() <= 2 * 1024 * 1024,
            "Surface mask exceeds encoded budget"
        );
        let bytes = STANDARD.decode(&self.mask_png)?;
        let mut reader =
            image::ImageReader::with_format(std::io::Cursor::new(bytes), image::ImageFormat::Png);
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(1024);
        limits.max_image_height = Some(1024);
        limits.max_alloc = Some(16 * 1024 * 1024);
        reader.limits(limits);
        let mut mask = reader.decode()?.into_luma8();
        let (w, h) = mask.dimensions();
        if mirror {
            image::imageops::flip_horizontal_in_place(&mut mask);
        }
        let mut rgba = Vec::with_capacity(w as usize * h as usize * 4);
        for &alpha in mask.as_raw() {
            rgba.extend_from_slice(&[
                fill[0],
                fill[1],
                fill[2],
                ((alpha as u16 * fill[3] as u16 + 127) / 255) as u8,
            ]);
        }
        Ok(openmapvideo_model3d::model_panel::Frame {
            size: [w, h],
            rgba: rgba.into(),
        })
    }
    pub(super) fn content_key(&self, fill: [u8; 4], mirror: bool) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        self.mask_png.hash(&mut hash);
        fill.hash(&mut hash);
        mirror.hash(&mut hash);
        hash.finish()
    }
}
pub(super) fn valid_plane(m: DMat4) -> bool {
    m.is_finite()
        && m.to_cols_array().iter().all(|v| v.abs() <= 1e12)
        && m.x_axis.w == 0.
        && m.y_axis.w == 0.
        && m.z_axis.w == 0.
        && m.w_axis.w == 1.
        && m.determinant().abs() > 1e-16
}
