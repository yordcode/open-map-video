//! Geographic footprints, seed sampling and drawing controls shared by weather layers.
use crate::geo::{LonLat, View, to_lonlat, to_world};
use crate::globe_region::{GlobeClip, SurfaceVertex};
use crate::project::Region;
use eframe::egui::{self, Mesh, Painter, Pos2, Rect};
use glam::{DVec2, DVec4};
use std::{
    cell::OnceCell,
    collections::VecDeque,
    hash::{Hash, Hasher},
};

#[path = "rain_haze.rs"]
mod haze;

pub const MAX_SITES: usize = 768;
pub const MAX_VERTICES: usize = 2048;
const EARTH_CIRCUMFERENCE: f64 = 2. * std::f64::consts::PI * 6_378_137.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Rain,
    Lightning,
    Clouds,
    Tornado,
    Fire,
    Ocean,
    River,
}
impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Rain => "Rain",
            Self::Lightning => "Lightning",
            Self::Clouds => "Clouds",
            Self::Tornado => "Tornado",
            Self::Fire => "Fire",
            Self::Ocean => "Ocean waves",
            Self::River => "River",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuickPreset {
    LightRain,
    Thunderstorm,
    Tornado,
    EveningSea,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drawing {
    Single(Kind),
    Preset(QuickPreset),
}

impl Drawing {
    pub fn name(self) -> &'static str {
        match self {
            Self::Single(kind) => kind.name(),
            Self::Preset(QuickPreset::LightRain) => "Light rain",
            Self::Preset(QuickPreset::Thunderstorm) => "Thunderstorm",
            Self::Preset(QuickPreset::Tornado) => "Tornado",
            Self::Preset(QuickPreset::EveningSea) => "Evening sea",
        }
    }

    pub fn regions(self, footprint: &Region, number: usize, seed: u32, radius: f64) -> Vec<Region> {
        use crate::clouds::{Clouds, Form};
        let kinds: &[Kind] = match &self {
            Self::Single(kind) => std::slice::from_ref(kind),
            Self::Preset(QuickPreset::EveningSea) => &[Kind::Ocean, Kind::Clouds],
            Self::Preset(QuickPreset::Tornado) => &[Kind::Rain, Kind::Clouds, Kind::Tornado],
            Self::Preset(QuickPreset::LightRain) => &[Kind::Rain, Kind::Clouds],
            Self::Preset(QuickPreset::Thunderstorm) => &[Kind::Rain, Kind::Clouds, Kind::Lightning],
        };
        let preset_clouds = match self {
            Self::Preset(preset) => {
                let form = match preset {
                    QuickPreset::LightRain | QuickPreset::EveningSea => Form::Wisps,
                    QuickPreset::Thunderstorm | QuickPreset::Tornado => Form::Storm,
                };
                let mut clouds = Clouds {
                    seed,
                    ..Default::default()
                };
                clouds.preset(form, radius);
                if preset == QuickPreset::EveningSea {
                    clouds.color = [255, 192, 170];
                    clouds.density = 0.38;
                }
                Some(clouds)
            }
            Self::Single(_) => None,
        };
        let mut regions = Vec::with_capacity(kinds.len());
        for &kind in kinds {
            let mut region = footprint.clone();
            region.name = match self {
                Self::Single(_) => format!("{} {number}", kind.name()),
                Self::Preset(_) => format!("{} {number} | {}", self.name(), kind.name()),
            };
            match kind {
                Kind::Rain => {
                    let mut rain = crate::rain::Rain {
                        seed: number as u32,
                        height: (radius * 0.35).clamp(0.1, 100_000.) as f32,
                        ..Default::default()
                    };
                    if let Self::Preset(preset) = self {
                        let intensity = match preset {
                            QuickPreset::LightRain | QuickPreset::EveningSea => {
                                crate::rain::Intensity::Light
                            }
                            QuickPreset::Thunderstorm | QuickPreset::Tornado => {
                                crate::rain::Intensity::Heavy
                            }
                        };
                        intensity.apply(&mut rain);
                    }
                    region.rain = Some(Box::new(rain));
                    region.border = [155, 199, 245, 255];
                }
                Kind::Lightning => {
                    let mut bolt = crate::lightning::Lightning {
                        seed,
                        height: (radius * 0.85).clamp(0.1, 100_000.) as f32,
                        ..Default::default()
                    };
                    if let Some(clouds) = &preset_clouds {
                        bolt.interval = clouds.interval;
                        bolt.height = clouds.altitude;
                    }
                    region.lightning = Some(Box::new(bolt));
                    region.border = [190, 180, 255, 255];
                }
                Kind::River => {
                    region.river =
                        Some(Box::new(crate::water::river::River::for_area(seed, radius)));
                    region.border = [100, 194, 200, 255];
                }
                Kind::Ocean => {
                    let mut ocean = crate::water::ocean::Ocean::for_area(seed, radius);
                    if self == Self::Preset(QuickPreset::EveningSea) {
                        ocean.color = [251, 196, 161];
                        ocean.chop = 0.20;
                        ocean.speed *= 0.65;
                    }
                    region.ocean = Some(Box::new(ocean));
                    region.border = [150, 208, 222, 255];
                }
                Kind::Fire => {
                    region.fire = Some(Box::new(crate::fire::Fire::for_area(seed, radius)));
                    region.border = [255, 155, 70, 255];
                }
                Kind::Tornado => {
                    region.tornado =
                        Some(Box::new(crate::tornado::Tornado::for_area(seed, radius)));
                    region.border = [174, 182, 195, 255];
                }
                Kind::Clouds => {
                    let clouds = preset_clouds
                        .clone()
                        .unwrap_or_else(|| Clouds::for_area(seed, radius));
                    region.clouds = Some(Box::new(clouds));
                    region.border = [190, 210, 230, 255];
                }
            }
            regions.push(region);
        }
        regions
    }
}

pub struct Frame<'a, 'view> {
    pub painter: &'a Painter,
    pub view: &'view View,
    pub rect: Rect,
    pub clock: [f32; 2],
    pub time: f32,
    pub sun: crate::model3d::Sun,
    pub format: Option<eframe::egui_wgpu::wgpu::TextureFormat>,
    pub globe: &'a OnceCell<Option<GlobeClip<'view>>>,
    pub depth: &'a crate::weather_gpu::SceneDepth,
}
impl Frame<'_, '_> {
    pub(crate) fn globe_clip(&self) -> Option<&GlobeClip<'_>> {
        self.globe
            .get_or_init(|| GlobeClip::new(self.view))
            .as_ref()
    }
}
pub fn paint(
    kind: Kind,
    frame: &Frame<'_, '_>,
    r: &Region,
    cache: &mut Cache,
) -> Result<(), &'static str> {
    match kind {
        Kind::Rain => crate::rain::paint(frame, r, cache),
        Kind::Lightning => crate::lightning::paint(frame, r, cache),
        Kind::Clouds => crate::clouds::paint(frame, r, cache),
        Kind::Tornado => crate::tornado::paint(frame, r, cache),
        Kind::Fire => crate::fire::paint(frame, r, cache),
        Kind::Ocean => crate::water::ocean::paint(frame, r, cache),
        Kind::River => crate::water::river::paint(frame, r, cache),
    }
}
pub fn radius_frame(region: &Region) -> Option<(DVec2, f64)> {
    let first = DVec2::from(to_world(*region.points.first()?));
    let (mut min, mut max) = (first, first);
    for (outer, _) in region.polygons() {
        for p in outer {
            let w = near(*p, first);
            min = min.min(w);
            max = max.max(w);
        }
    }
    let c = (min + max) * 0.5;
    let r = (max - min).max_element() * 0.5 * metres(c);
    (r.is_finite() && r > 0.).then_some((c, r))
}
fn near(ll: LonLat, center: DVec2) -> DVec2 {
    let mut world = DVec2::from(to_world(ll));
    world.x += (center.x - world.x).round();
    world
}
pub(crate) fn metres(world: DVec2) -> f64 {
    to_lonlat(world.to_array())[1].to_radians().cos() * EARTH_CIRCUMFERENCE
}

pub(crate) fn offset_location(anchor: LonLat, metres_offset: DVec2) -> LonLat {
    let world = DVec2::from(to_world(anchor));
    to_lonlat((world + metres_offset / metres(world)).to_array())
}
pub fn resize(region: &mut Region, center: DVec2, scale: f64) {
    let mut index = 0;
    while let Some(ring) = region.ring_mut(index) {
        for ll in ring {
            *ll = to_lonlat((center + (near(*ll, center) - center) * scale).to_array());
        }
        index += 1;
    }
}

#[derive(Debug, PartialEq)]
pub struct Site {
    pub anchor: LonLat,
    pub edge_m: f32,
    pub edge_ratio: f32,
    pub part: usize,
    pub phase: f32,
    pub depth: f32,
}
struct Part {
    rings: Vec<Vec<DVec2>>,
    vertices: Vec<DVec2>,
    indices: Vec<usize>,
    extent_m: f32,
    haze: Option<haze::Haze>,
}
impl Part {
    fn world_rings(&self) -> Vec<Vec<[f64; 2]>> {
        self.rings
            .iter()
            .map(|ring| ring.iter().map(|p| p.to_array()).collect())
            .collect()
    }
}
// Consecutive edges of a drawn ring usually cover a small geographic box. Skip
// entire groups when their closest possible point is farther than our best edge.
struct EdgeGroup {
    min: DVec2,
    max: DVec2,
    segments: Vec<(DVec2, DVec2, f64)>,
}
impl EdgeGroup {
    fn for_rings(rings: &[Vec<DVec2>]) -> Vec<Self> {
        let mut groups = vec![];
        for ring in rings {
            for (group, chunk) in ring.chunks(32).enumerate() {
                let mut previous = if group == 0 {
                    *ring.last().unwrap()
                } else {
                    ring[group * 32 - 1]
                };
                let mut min = previous;
                let mut max = previous;
                let segments = chunk
                    .iter()
                    .map(|&next| {
                        min = min.min(next);
                        max = max.max(next);
                        let delta = next - previous;
                        let start = previous;
                        previous = next;
                        (
                            start,
                            delta,
                            1. / delta.length_squared().max(f64::MIN_POSITIVE),
                        )
                    })
                    .collect();
                groups.push(Self { min, max, segments });
            }
        }
        groups
    }
    fn closest_squared(&self, p: DVec2, mut best: f64) -> f64 {
        if (p - p.clamp(self.min, self.max)).length_squared() >= best {
            return best;
        }
        for &(a, delta, inverse) in &self.segments {
            let offset = p - a;
            let t = (offset.dot(delta) * inverse).clamp(0., 1.);
            best = best.min((offset - delta * t).length_squared());
        }
        best
    }
}
pub struct Field {
    parts: Vec<Part>,
    pub sites: Vec<Site>,
}
pub fn unit(seed: u32, id: usize, channel: u32) -> f64 {
    let mut x = seed ^ (id as u32).wrapping_mul(0x9e3779b9) ^ channel.wrapping_mul(0x85ebca6b);
    x = (x ^ (x >> 16)).wrapping_mul(0x7feb352d);
    x = (x ^ (x >> 15)).wrapping_mul(0x846ca68b);
    ((x ^ (x >> 16)) as f64 + 0.5) / 4294967296.
}
impl Field {
    pub fn new(r: &Region, seed: u32) -> Result<Self, &'static str> {
        let mut parts = vec![];
        let mut triangles = vec![];
        let mut total = 0.;
        let mut used = 0;
        for (part, (outer, holes)) in r.polygons().enumerate() {
            if outer.len() < 3 {
                continue;
            }
            if outer.len() + holes.iter().map(Vec::len).sum::<usize>() > MAX_VERTICES - used {
                return Err("Weather area exceeds 2048 boundary vertices");
            }
            let outer = if part == 0 {
                crate::geo::smooth_closed(outer, &r.curve)
            } else {
                outer.to_vec()
            };
            let reference = DVec2::from(to_world(outer[0]));
            let rings = std::iter::once(outer.as_slice())
                .chain(holes.iter().map(Vec::as_slice).filter(|h| h.len() >= 3))
                .map(|ring| {
                    let mut last = reference;
                    ring.iter()
                        .map(|p| {
                            last = near(*p, last);
                            last
                        })
                        .collect::<Vec<_>>()
                })
                .collect::<Vec<_>>();
            used += rings.iter().map(Vec::len).sum::<usize>();
            if used > MAX_VERTICES {
                return Err("Weather area exceeds 2048 boundary vertices");
            }
            let mut starts = vec![];
            let mut vertices = vec![];
            for ring in &rings {
                if !vertices.is_empty() {
                    starts.push(vertices.len());
                }
                vertices.extend_from_slice(ring);
            }
            let flat = vertices
                .iter()
                .flat_map(|p| (*p - reference).to_array())
                .collect::<Vec<_>>();
            let indices = earcutr::earcut(&flat, &starts, 2).map_err(|_| "Invalid weather area")?;
            let mut area = 0.;
            for tri in indices.as_chunks::<3>().0 {
                let [a, b, c] = [vertices[tri[0]], vertices[tri[1]], vertices[tri[2]]];
                let weight = (b - a).perp_dot(c - a).abs() * 0.5;
                if weight > 0. && weight.is_finite() {
                    area += weight;
                    total += weight;
                    triangles.push((total, parts.len(), [a, b, c]));
                }
            }
            parts.push(Part {
                rings,
                haze: None,
                vertices,
                indices,
                extent_m: (area.sqrt() * metres(reference)) as f32,
            });
        }
        if triangles.is_empty() {
            return Err("Weather area has no drawable surface");
        }
        let mut drops = Vec::with_capacity(MAX_SITES);
        let edges = parts
            .iter()
            .map(|part| EdgeGroup::for_rings(&part.rings))
            .collect::<Vec<_>>();
        for i in 0..MAX_SITES {
            let k = triangles.partition_point(|(end, _, _)| *end < unit(seed, i, 1) * total);
            let (_, part, [a, b, c]) = triangles[k];
            let u = unit(seed, i, 2).sqrt();
            let v = unit(seed, i, 3);
            let p = a + (b - a) * (u * (1. - v)) + (c - a) * (u * v);
            let edge = edges[part]
                .iter()
                .fold(f64::INFINITY, |best, group| group.closest_squared(p, best));
            let edge_m = (edge.sqrt() * metres(p)) as f32;
            drops.push(Site {
                anchor: to_lonlat(p.to_array()),
                edge_m,
                part,
                edge_ratio: edge_m / parts[part].extent_m.max(f32::MIN_POSITIVE),
                phase: unit(seed, i, 4) as f32,
                depth: unit(seed, i, 5) as f32,
            });
        }
        Ok(Self {
            parts,
            sites: drops,
        })
    }
}

#[derive(Default)]
pub struct Cache {
    fields: VecDeque<(u64, Result<Field, &'static str>)>,
    pub cloud_atlas: Option<egui::TextureHandle>,
    pub water: crate::water::ocean::Cache,
    pub fire_atlas: Option<egui::TextureHandle>,
}
pub(crate) fn atlas(
    slot: &mut Option<egui::TextureHandle>,
    ctx: &egui::Context,
    name: &str,
    bytes: &[u8],
) -> Result<egui::TextureId, &'static str> {
    if let Some(tex) = slot.as_ref() {
        return Ok(tex.id());
    }
    let tex = ctx.load_texture(name, atlas_image(bytes)?, egui::TextureOptions::LINEAR);
    let id = tex.id();
    *slot = Some(tex);
    Ok(id)
}
pub(crate) fn atlas_image(bytes: &[u8]) -> Result<egui::ColorImage, &'static str> {
    let rgba = image::load_from_memory(bytes)
        .map_err(|_| "Could not read the bundled weather texture")?
        .into_rgba8();
    Ok(egui::ColorImage::from_rgba_unmultiplied(
        [rgba.width() as usize, rgba.height() as usize],
        &rgba,
    ))
}
pub fn geometry_hash(r: &Region) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for (outer, holes) in r.polygons() {
        holes.len().hash(&mut h);
        for ring in std::iter::once(outer).chain(holes.iter().map(Vec::as_slice)) {
            hash_points(&mut h, ring);
        }
    }
    hash_points(&mut h, &r.curve);
    h.finish()
}
impl Cache {
    pub fn field(&mut self, r: &Region, seed: u32) -> Result<&mut Field, &'static str> {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        geometry_hash(r).hash(&mut h);
        seed.hash(&mut h);
        let key = h.finish();
        if let Some(i) = self.fields.iter().position(|(k, _)| *k == key) {
            self.fields.swap(0, i);
        } else {
            if self.fields.len() >= 16 {
                self.fields.pop_back();
            }
            self.fields.push_front((key, Field::new(r, seed)));
        }
        self.fields[0].1.as_mut().map_err(|msg| *msg)
    }
}
fn hash_points(h: &mut impl Hasher, ring: &[LonLat]) {
    ring.len().hash(h);
    for p in ring {
        p[0].to_bits().hash(h);
        p[1].to_bits().hash(h);
    }
}

pub fn fade(duration: f32, elapsed: f32) -> f32 {
    if duration > 0. {
        (elapsed / duration).clamp(0., 1.)
    } else {
        1.
    }
}
/// Clip connected segments in homogeneous camera coordinates before dividing.
pub(crate) fn clip_interval(a: DVec4, b: DVec4) -> Option<[f64; 2]> {
    let mut lo = 0_f64;
    let mut hi = 1_f64;
    for (da, db) in [
        (a.z, b.z),
        (a.w - a.z, b.w - b.z),
        (a.w + a.x, b.w + b.x),
        (a.w - a.x, b.w - b.x),
        (a.w + a.y, b.w + b.y),
        (a.w - a.y, b.w - b.y),
    ] {
        if da < 0. && db < 0. {
            return None;
        }
        if da < 0. {
            lo = lo.max(da / (da - db));
        } else if db < 0. {
            hi = hi.min(da / (da - db));
        }
    }
    (hi > lo).then_some([lo, hi])
}

pub(crate) fn projected_segment(a: DVec4, b: DVec4, rect: Rect) -> Option<[Pos2; 2]> {
    let [lo, hi] = clip_interval(a, b)?;
    let pixel = |t: f64| {
        let p = a.lerp(b, t);
        (p.w > 0.).then(|| {
            rect.min
                + egui::vec2(
                    (0.5 + p.x / p.w * 0.5) as f32 * rect.width(),
                    (0.5 - p.y / p.w * 0.5) as f32 * rect.height(),
                )
        })
    };
    Some([pixel(lo)?, pixel(hi)?])
}
pub fn streak(mesh: &mut Mesh, a: Pos2, mut b: Pos2, width: f32, color: egui::Color32) {
    if (b - a).length_sq() < width * width * 0.25 {
        b = a + egui::vec2(0., width * 0.5);
    }
    line_segment(mesh, a, b, width, color);
}
pub(crate) fn line_segment(mesh: &mut Mesh, a: Pos2, b: Pos2, width: f32, color: egui::Color32) {
    let side = (b - a).normalized().rot90() * width * 0.5;
    let i = mesh.vertices.len() as u32;
    for p in [a - side, b - side, b + side, a + side] {
        mesh.colored_vertex(p, color);
    }
    mesh.add_triangle(i, i + 1, i + 2);
    mesh.add_triangle(i, i + 2, i + 3);
}
impl Field {
    pub fn paint_ground(
        &mut self,
        painter: &Painter,
        tint: egui::Color32,
        softness: f32,
        view: &View,
        rect: Rect,
        globe: Option<&GlobeClip<'_>>,
    ) {
        let side = (128. / (self.parts.len() as f64).sqrt()).ceil().max(8.) as usize;
        for part in &mut self.parts {
            let mut mesh = Mesh::default();
            let rings = globe.map(|_| part.world_rings());
            let haze = if softness > 0. {
                let haze = part
                    .haze
                    .get_or_insert_with(|| haze::Haze::new(&part.rings, part.extent_m, side));
                mesh.texture_id = haze.texture(painter.ctx(), softness);
                Some(haze)
            } else {
                None
            };
            if let (Some(globe), Some(rings)) = (globe, rings) {
                globe.surface_polygon(&rings, |triangle| {
                    let project = |vertex: SurfaceVertex| {
                        Some(egui::epaint::Vertex {
                            pos: Pos2::from(view.clip_to_screen(vertex.clip)?) + rect.min.to_vec2(),
                            uv: haze
                                .as_ref()
                                .map_or(egui::epaint::WHITE_UV, |h| h.uv(vertex.world.into())),
                            color: tint,
                        })
                    };
                    if let [Some(a), Some(b), Some(c)] = triangle.map(project) {
                        let i = mesh.vertices.len() as u32;
                        mesh.vertices.extend([a, b, c]);
                        mesh.add_triangle(i, i + 1, i + 2);
                    }
                });
                if !mesh.indices.is_empty() {
                    painter.add(mesh);
                }
                continue;
            }
            let reference = Some(part.vertices[0].x);
            let mut visible = Vec::with_capacity(part.vertices.len());
            for ring in &part.rings {
                let world = ring.iter().map(|p| p.to_array()).collect::<Vec<_>>();
                for (&p, point) in ring.iter().zip(view.project_connected(&world, reference)) {
                    visible.push(point.map(|q| {
                        let i = mesh.vertices.len() as u32;
                        mesh.vertices.push(egui::epaint::Vertex {
                            pos: Pos2::from(q) + rect.min.to_vec2(),
                            uv: haze.as_ref().map_or(egui::epaint::WHITE_UV, |h| h.uv(p)),
                            color: tint,
                        });
                        i
                    }));
                }
            }
            for tri in part.indices.as_chunks::<3>().0 {
                if let [Some(a), Some(b), Some(c)] =
                    [visible[tri[0]], visible[tri[1]], visible[tri[2]]]
                {
                    mesh.add_triangle(a, b, c);
                }
            }
            if !mesh.indices.is_empty() {
                painter.add(mesh);
            }
        }
    }
    pub fn soft_edge(&mut self, index: usize, mut world: DVec2, softness: f32) -> f32 {
        let part = &mut self.parts[index];
        world.x += (part.vertices[0].x - world.x).round();
        let shape = part
            .haze
            .get_or_insert_with(|| haze::Haze::new(&part.rings, part.extent_m, 160));
        shape.edge(world, softness)
    }
    pub fn outline(
        &self,
        mesh: &mut Mesh,
        tint: egui::Color32,
        view: &View,
        rect: Rect,
        globe: Option<&GlobeClip<'_>>,
    ) {
        for part in &self.parts {
            if let Some(globe) = globe {
                for piece in globe.project_world(&part.world_rings(), rect, false) {
                    for line in piece.outlines().into_iter().flatten() {
                        for edge in line.windows(2) {
                            line_segment(mesh, edge[0], edge[1], rect.height() / 540., tint);
                        }
                    }
                }
                continue;
            }
            let reference = part.vertices[0].x;
            let project = |ring: &[DVec2]| {
                view.project_connected(
                    &ring.iter().map(|p| p.to_array()).collect::<Vec<_>>(),
                    Some(reference),
                )
                .into_iter()
                .map(|p| p.map(|p| Pos2::from(p) + rect.min.to_vec2()))
                .collect::<Vec<_>>()
            };
            for ring in &part.rings {
                let p = project(ring);
                for (a, b) in p.iter().zip(p.iter().cycle().skip(1)) {
                    if let (Some(a), Some(b)) = (a, b) {
                        streak(mesh, *a, *b, rect.height() / 540., tint);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weather_ground_and_authored_outline_reach_the_globe_limb() {
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(egui::pos2(13., 17.), egui::vec2(800., 600.));
        let camera = crate::project::Camera {
            center: [0., 0.],
            zoom: 4.,
            bearing: 0.,
            pitch: 0.,
        };
        let view = View::new(&camera, rect.size().into(), true);
        let region = Region::new(
            "Limb".into(),
            vec![[18., -20.], [105., -20.], [105., 20.], [18., 20.]],
        );
        let mut field = Field::new(&region, 23).unwrap();
        let globe = GlobeClip::new(&view);
        let mut output = ctx.run_ui(Default::default(), |ui| {
            field.paint_ground(
                ui.painter(),
                egui::Color32::WHITE,
                0.3,
                &view,
                rect,
                globe.as_ref(),
            );
        });
        output.textures_delta.clear();
        let (center, radius) = view.globe_disc().unwrap();
        let right = output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Mesh(mesh) => Some(
                    mesh.vertices
                        .iter()
                        .map(|v| v.pos.x)
                        .fold(f32::NEG_INFINITY, f32::max),
                ),
                _ => None,
            })
            .fold(f32::NEG_INFINITY, f32::max);
        assert!(
            (right - (rect.min.x + center[0] + radius)).abs() < 0.2,
            "ground extends to {right}"
        );

        let mut outline = Mesh::default();
        field.outline(
            &mut outline,
            egui::Color32::WHITE,
            &view,
            rect,
            globe.as_ref(),
        );
        let top = Pos2::from(view.project(to_world([65., 20.])).unwrap()) + rect.min.to_vec2();
        assert!(outline.vertices.iter().any(|v| v.pos.distance(top) < 3.));
        let limb = rect.min + egui::vec2(center[0] + radius, center[1]);
        assert!(!outline.vertices.iter().any(|v| v.pos.distance(limb) < 10.));
    }

    #[test]
    fn weather_haze_texture_coordinates_survive_the_polar_seam() {
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(800., 600.));
        let camera = crate::project::Camera {
            center: [5., 78.],
            zoom: 3.7,
            bearing: 13.,
            pitch: 31.,
        };
        let view = View::new(&camera, rect.size().into(), true);
        let globe = GlobeClip::new(&view);
        let region = Region::new(
            "Polar haze".into(),
            vec![[157., 82.], [-153., 82.], [-153., 64.], [157., 64.]],
        );
        let mut field = Field::new(&region, 17).unwrap();
        let mut output = ctx.run_ui(Default::default(), |ui| {
            field.paint_ground(
                ui.painter(),
                egui::Color32::WHITE,
                0.3,
                &view,
                rect,
                globe.as_ref(),
            );
        });
        output.textures_delta.clear();
        let mesh = output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Mesh(mesh) => Some(mesh),
                _ => None,
            })
            .unwrap();
        let haze = field.parts[0].haze.as_ref().unwrap();
        for location in [[171., 77.], [188., 75.]] {
            let world = to_world(location);
            let target = Pos2::from(view.project(world).unwrap());
            let uv = mesh
                .indices
                .as_chunks::<3>()
                .0
                .iter()
                .find_map(|triangle| {
                    let [a, b, c] = triangle.map(|i| mesh.vertices[i as usize]);
                    let cross = |a: egui::Vec2, b: egui::Vec2| a.x * b.y - a.y * b.x;
                    let (u, v, p) = (b.pos - a.pos, c.pos - a.pos, target - a.pos);
                    let area = cross(u, v);
                    let (s, t) = (cross(p, v) / area, cross(u, p) / area);
                    (s >= 0. && t >= 0. && s + t <= 1.)
                        .then(|| a.uv + (b.uv - a.uv) * s + (c.uv - a.uv) * t)
                })
                .expect("sample lies inside the ground mesh");
            let expected = haze.uv(DVec2::from(world));
            assert!(
                uv.distance(expected) < 0.035,
                "{location:?}: {uv:?} expected {expected:?}"
            );
        }
    }
}
