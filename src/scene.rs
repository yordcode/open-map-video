//! The one drawing function shared by the editor preview and the video export.
mod media_textures;
mod preview_blur;
mod tile_textures;
use crate::anim::{camera_at, map_at, progress};
use crate::geo::{LonLat, TileId, View, densify, heading, prefix, to_lonlat, to_world};
use crate::project::{
    ArrowFx, ArrowStyle, CalloutAnim, CalloutStyle, Camera, CapShape, CardTheme, ChartAnim,
    ChartKind, IconKind, Layer, LineCap, LineStyle, MapStyle, MarkerAnim, MarkerExit, PopAnim,
    Project, RouteExit, RouteFx, RouteIcon, TextAlign, TextAnim, TextCase, TextStyle,
};
use crate::tiles::{TileCache, TileKey, TileState};
use base64::Engine as _;
use eframe::egui::{
    self, Align2, Color32, FontId, Mesh, Painter, Pos2, Rect, Shape, Stroke, TextureHandle,
    TextureId, Vec2,
    epaint::{TextShape, Vertex, WHITE_UV},
    pos2, vec2,
};
use media_textures::Kind as MediaKind;
use openmapvideo_model3d::model_surface::Occluder;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};

pub(crate) const FALLBACK_CAM: Camera = Camera {
    center: [0.0, 20.0],
    zoom: 2.0,
    bearing: 0.0,
    pitch: 0.0,
};
/// Whether `style` is drawn from the bundled atlas: always in Bundled mode, and online too when borders
/// or roads are hidden, since downloaded tiles have them drawn into the image.
pub(crate) fn draws_atlas(project: &Project, mode: crate::tiles::Mode, style: MapStyle) -> bool {
    let baked_borders = crate::regional_atlas::STYLES.contains(&style)
        && !matches!(style, MapStyle::Waterways | MapStyle::Detailed);
    mode == crate::tiles::Mode::Bundled
        || (!project.map_borders && baked_borders)
        || (!project.map_roads && crate::regional_atlas::has_roads(style))
}

/// Space around the globe (and behind unloaded tiles): dark behind dark styles, #f5f5f5 behind light ones.
fn space(style: MapStyle) -> Color32 {
    match style {
        MapStyle::Satellite | MapStyle::Dark | MapStyle::Night | MapStyle::Blueprint => {
            Color32::from_rgb(0x1c, 0x1c, 0x1b)
        }
        _ => Color32::from_rgb(0xf5, 0xf5, 0xf5),
    }
}
pub(crate) const FADE: f32 = 0.3;
/// pop-up entrance, seconds
pub(crate) const POP: f32 = 0.45;

/// Ease-out with a small overshoot (easings.net easeOutBack).
pub(crate) fn out_back(x: f32) -> f32 {
    let (c1, c3) = (1.70158, 2.70158);
    1.0 + c3 * (x - 1.0).powi(3) + c1 * (x - 1.0).powi(2)
}
/// FlashOut: share of the exit spent brightening before the fade
const FLASH: f32 = 0.3;

/// Texture caches for one `egui::Context`.
#[derive(Default)]
pub struct TileTextures {
    tiles: tile_textures::MapTextures,
    terrain_tiles: crate::terrain::FrameTiles,
    bundled_atlas: bool,
    auto_map: bool,
    media_images: media_textures::Cache,
    weather: crate::weather::Cache,
    pub(crate) scene_depth: crate::weather_gpu::SceneDepth,
    pub video: crate::video::Cache,
    pub models: crate::model3d::Cache,
    pub model_format: Option<eframe::egui_wgpu::wgpu::TextureFormat>,
    pub render_error: Option<String>,
    /// pop-ups drawn last frame, for the editor's clicks: (layer index, pin centre, pin radius, card)
    pub popup_hits: Vec<(usize, Pos2, f32, Option<Rect>)>,
    /// text boxes, callout boxes and charts drawn last frame: (layer index, box)
    pub title_hits: Vec<(usize, Rect)>,
    pub(crate) editing_title: Option<usize>,
    motion_photos: crate::motion::photo::Cache,
    motion_hits: HashMap<usize, Vec<crate::motion::HitMask>>,
    arrow_picking: bool,
    arrow_hits: HashMap<crate::tracking::LayerId, crate::motion::arrow_hit::ArrowHit>,
    pub callout_anchors: HashMap<usize, Pos2>,
}

impl TileTextures {
    pub fn title_hit(&self, i: usize, p: Pos2) -> bool {
        self.title_hits
            .iter()
            .any(|(j, b)| *j == i && b.contains(p))
            && self
                .motion_hits
                .get(&i)
                .is_none_or(|fs| fs.iter().all(|f| f.contains(p)))
    }
    pub fn new() -> Self {
        Self::default()
    }
    pub(crate) fn for_editor() -> Self {
        Self {
            arrow_picking: true,
            ..Self::default()
        }
    }
    pub(crate) fn arrow_motion_bounds(&self, id: crate::tracking::LayerId) -> Option<Rect> {
        self.arrow_hits.get(&id).map(|hit| hit.bounds)
    }
    pub(crate) fn arrow_motion_hit(&self, id: crate::tracking::LayerId, p: Pos2) -> Option<bool> {
        self.arrow_hits.get(&id).map(|hit| hit.contains(p))
    }
}

fn scene_view(rect: Rect, project: &Project, t: f32, cam: Option<Camera>) -> View {
    let cam = cam.unwrap_or_else(|| camera_at(&project.stops, t, FALLBACK_CAM));
    View::new(&cam, rect.size().into(), project.globe)
}

fn tile_uv(id: TileId, source: TileId) -> Rect {
    let [min, max] = id.uv_in(source);
    Rect::from_min_max(Pos2::from(min), Pos2::from(max))
}

#[allow(clippy::too_many_arguments)]
fn tile_mesh(
    view: &View,
    globe: Option<&crate::globe_region::GlobeClip<'_>>,
    min: Vec2,
    id: TileId,
    copy: i32,
    tex: Option<(TextureId, Rect)>,
    color: Color32,
    relief: Option<&crate::terrain::Relief>,
    mut depth: Option<&mut Occluder>,
) -> Mesh {
    let mut m = Mesh::with_texture(tex.map(|(texture, _)| texture).unwrap_or_default());
    let uv_at = |u, v| match tex {
        Some((_, bounds)) => bounds.min + Vec2::new(u * bounds.width(), v * bounds.height()),
        None => WHITE_UV,
    };
    crate::map_depth::tile_triangles(
        view,
        globe,
        id,
        copy,
        relief.map_or_else(
            || crate::geo::tile_subdivisions(id),
            |relief| relief.subdivisions(id),
        ),
        |uv| relief.map_or(0., |relief| relief.metres(id, uv)),
        |vertices, indices| {
            if let Some(depth) = &mut depth {
                crate::map_depth::append_triangles(depth, vertices, indices);
            }
            let base = m.vertices.len() as u32;
            m.vertices.extend(vertices.iter().map(|vertex| {
                Vertex {
                    pos: Pos2::from(
                        view.clip_to_screen(vertex.clip)
                            .expect("projected tile vertex"),
                    ) + min,
                    uv: uv_at(vertex.uv[0], vertex.uv[1]),
                    color,
                }
            }));
            m.indices.extend(indices.iter().map(|i| base + i));
        },
    );
    m
}

fn white(alpha: f32) -> Color32 {
    Color32::from_white_alpha((alpha.clamp(0.0, 1.0) * 255.0) as u8)
}

pub(crate) fn rgba(c: [u8; 4], alpha: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(
        c[0],
        c[1],
        c[2],
        (c[3] as f32 * alpha.clamp(0.0, 1.0)) as u8,
    )
}

/// One style's base or labels layer, coarse tiles first. Labels draw nothing while a tile is not ready.
#[allow(clippy::too_many_arguments)] // one call site, a param struct would only add indirection
fn draw_layer(
    painter: &Painter,
    view: &View,
    globe: Option<&crate::globe_region::GlobeClip<'_>>,
    min: Vec2,
    tiles: &TileCache,
    tex: &mut TileTextures,
    url: &'static str,
    ids: &[TileId],
    alpha: f32,
    grey: bool,
    colors: tile_textures::TileColors,
    relief: Option<&crate::terrain::Relief>,
    mut depth: Option<&mut Occluder>,
    need: &mut Vec<TileKey>,
    seen: &mut HashSet<TileKey>,
) {
    for &id in ids {
        let key = TileKey { url, id };
        if seen.insert(key) {
            need.push(key);
        }
        let state = if colors == tile_textures::TileColors::Terrain {
            tex.terrain_tiles.get(tiles, id)
        } else {
            tiles.get(key)
        };
        let (texture, color) = match state {
            TileState::Ready(image) => (
                Some((tex.tiles.get(painter, key, image, colors), tile_uv(id, id))),
                white(alpha),
            ),
            TileState::Fallback { image, source } => {
                let texture = tex
                    .tiles
                    .get(painter, TileKey { url, id: source }, image, colors);
                (Some((texture, tile_uv(id, source))), white(alpha))
            }
            _ if grey => (None, Color32::from_gray(60).gamma_multiply(alpha)),
            _ => continue,
        };
        for copy in view.tile_copies() {
            painter.add(Shape::mesh(tile_mesh(
                view,
                globe,
                min,
                id,
                copy,
                texture,
                color,
                relief,
                depth.as_deref_mut(),
            )));
        }
    }
}

/// Background, atmosphere, tiles, labels and dim. Returns the tiles it needed.
pub fn paint_map(
    painter: &Painter,
    rect: Rect,
    project: &Project,
    t: f32,
    cam_override: Option<Camera>,
    tiles: &TileCache,
    tex: &mut TileTextures,
) -> Vec<TileKey> {
    let view = scene_view(rect, project, t, cam_override);
    paint_map_views(
        painter,
        rect,
        project,
        t,
        (&view, std::slice::from_ref(&view)),
        tiles,
        tex,
    )
}

fn draws_terrain_relief(map: &crate::anim::MapState, view: &View) -> bool {
    map.from.0 == MapStyle::Terrain
        && (map.mix == 0. || map.to.0 == MapStyle::Terrain)
        // The sea-level camera can pass below terrain at street zoom.
        && view.relief_clearance_metres() > 9000.
}

fn sample_terrain_depth(
    view: &View,
    ids: &[TileId],
    relief: &crate::terrain::Relief,
) -> Option<Occluder> {
    let globe = crate::globe_region::GlobeClip::new(view);
    let mut depth = Occluder::default();
    for &tile in ids {
        for copy in view.tile_copies() {
            crate::map_depth::tile_triangles(
                view,
                globe.as_ref(),
                tile,
                copy,
                relief.subdivisions(tile),
                |uv| relief.metres(tile, uv),
                |vertices, indices| {
                    crate::map_depth::append_triangles(&mut depth, vertices, indices)
                },
            );
        }
    }
    depth.validate().is_ok().then_some(depth)
}

pub(crate) fn prepare_terrain_depth(
    rect: Rect,
    project: &Project,
    time: f32,
    tiles: &TileCache,
    tex: &mut TileTextures,
) -> Vec<TileKey> {
    let view = scene_view(rect, project, time, None);
    tex.terrain_tiles.clear();
    let (source, keys) = if project.background.map
        && tiles.mode() != crate::tiles::Mode::Bundled
        && draws_terrain_relief(&map_at(project, time), &view)
    {
        let terrain = MapStyle::Terrain;
        let mut ids = view.visible_tiles(terrain.max_zoom());
        ids.sort_by_key(|tile| tile.z);
        let relief = crate::terrain::Relief::new(&mut tex.terrain_tiles, tiles, &ids);
        let result = relief
            .has_data()
            .then(|| sample_terrain_depth(&view, &ids, &relief))
            .flatten();
        (
            result.map(|mesh| (view, mesh)),
            ids.into_iter()
                .map(|id| TileKey {
                    url: terrain.url(),
                    id,
                })
                .collect(),
        )
    } else {
        (None, vec![])
    };
    tex.scene_depth.set_painted_map(source);
    keys
}

fn paint_map_views(
    painter: &Painter,
    rect: Rect,
    project: &Project,
    t: f32,
    (view, exposure): (&View, &[View]),
    tiles: &TileCache,
    tex: &mut TileTextures,
) -> Vec<TileKey> {
    tex.render_error = None;
    tex.tiles.begin();
    tex.terrain_tiles.clear();
    let ms = map_at(project, t);
    let auto = tiles.mode() == crate::tiles::Mode::Auto;
    let bundled = [ms.from.0, ms.to.0]
        .into_iter()
        .all(|style| draws_atlas(project, tiles.mode(), style));
    tex.bundled_atlas = bundled || auto;
    tex.auto_map = auto;
    let painter = painter.with_clip_rect(rect);
    if !project.background.map {
        tex.scene_depth.set_painted_map(None);
        tiles.set_visible(&[]);
        tex.tiles.finish();
        crate::background::paint(&painter, rect, &project.background, t);
        return vec![];
    }
    painter.rect_filled(rect, 0.0, space(ms.from.0).lerp_to_gamma(space(ms.to.0), ms.mix));
    if let Some((c, r)) = view.globe_disc() {
        // soft halo: concentric translucent discs, fading out with the morph back to flat
        let a = 7.0 * view.globe_factor();
        for k in 0..12 {
            let radius = r * (1.0 + 0.12 * (1.0 - k as f32 / 12.0));
            painter.circle_filled(
                Pos2::from(c) + rect.min.to_vec2(),
                radius,
                Color32::from_rgba_unmultiplied(90, 150, 255, a as u8),
            );
        }
    }
    let shared_labels = if !auto && !bundled
        && ms.mix > 0.0
        && ms.from.0 != ms.to.0
        && ms.from.1
        && ms.to.1
        && ms.from.0.max_zoom() == ms.to.0.max_zoom()
        && ms.from.0.labels_url() == ms.to.0.labels_url()
    {
        ms.from.0.labels_url()
    } else {
        None
    };
    let views: Vec<_> = exposure
        .iter()
        .map(|view| (view, crate::globe_region::GlobeClip::new(view)))
        .collect();
    let (mut need, mut seen) = (Vec::new(), HashSet::new());
    let mut terrain_depth = None;
    let mut side = |(style, labels): (MapStyle, bool), opacity: f32, grey: bool| {
        let labels = labels && (!auto || project.labels);
        let bundled = if auto { draws_atlas(project, crate::tiles::Mode::Auto, style) } else { bundled };
        let colors = if style == MapStyle::Terrain && !bundled {
            tile_textures::TileColors::Terrain
        } else {
            style.palette().map_or(
                tile_textures::TileColors::Original,
                tile_textures::TileColors::Palette,
            )
        };
        // Missing images must leave the atlas visible, including while retrying offline.
        let stream = (auto && !bundled) || (bundled && style.streams_online());
        for (index, (view, globe)) in views.iter().enumerate() {
            let alpha = preview_blur::sample_opacity(opacity, index, views.len());
            if stream {
                let limit = if style == MapStyle::Satellite { 4 } else { crate::regional_atlas::MAX_ZOOM };
                let mut ids = view.visible_tiles(limit);
                ids.sort_by_key(|tile| tile.z);
                draw_layer(
                    &painter,
                    view,
                    globe.as_ref(),
                    rect.min.to_vec2(),
                    tiles,
                    tex,
                    crate::regional_atlas::url_with(style, project.map_borders, project.map_roads),
                    &ids,
                    alpha,
                    grey,
                    if style == MapStyle::Terrain { tile_textures::TileColors::Original } else { colors },
                    None,
                    None,
                    &mut need,
                    &mut seen,
                );
            }
            let zoom_limit = if bundled && !stream {
                crate::regional_atlas::MAX_ZOOM
            } else {
                style.max_zoom()
            };
            let ids = if auto && style == MapStyle::Satellite {
                view.satellite_tiles(zoom_limit)
            } else {
                let mut ids = view.visible_tiles(zoom_limit);
                ids.sort_by_key(|tile| tile.z);
                ids
            };
            let relief = (!bundled && draws_terrain_relief(&ms, view))
                .then(|| crate::terrain::Relief::new(&mut tex.terrain_tiles, tiles, &ids))
                .filter(crate::terrain::Relief::has_data);
            let mut depth =
                (grey && relief.is_some() && exposure.len() == 1).then(Occluder::default);
            draw_layer(
                &painter,
                view,
                globe.as_ref(),
                rect.min.to_vec2(),
                tiles,
                tex,
                if bundled && !stream {
                    crate::regional_atlas::url_with(style, project.map_borders, project.map_roads)
                } else {
                    style.url()
                },
                &ids,
                alpha,
                grey && !stream,
                colors,
                relief.as_ref(),
                depth.as_mut(),
                &mut need,
                &mut seen,
            );
            let satellite = style == MapStyle::Satellite;
            let country_overlay = stream && match style {
                MapStyle::Satellite => project.satellite_countries,
                MapStyle::Streets | MapStyle::Detailed | MapStyle::Waterways | MapStyle::Terrain => project.map_borders,
                _ => false, // Canvas styles include borders in the base raster.
            };
            if country_overlay || (stream && satellite && (project.satellite_states || project.satellite_roads)) {
                use crate::regional_atlas::{COUNTRIES, STATES, HIGHWAYS, MAX_ZOOM};
                let overlay_ids = view.visible_tiles(MAX_ZOOM);
                for (enabled, url) in [
                    (satellite && project.satellite_roads, HIGHWAYS),
                    (satellite && project.satellite_states, STATES),
                    (country_overlay, COUNTRIES),
                ] {
                    if enabled {
                        draw_layer(&painter, view, globe.as_ref(), rect.min.to_vec2(), tiles, tex,
                            url, &overlay_ids, alpha, false, tile_textures::TileColors::Original,
                            relief.as_ref(), None, &mut need, &mut seen);
                    }
                }
            }
            if let Some(depth) = depth {
                terrain_depth = Some(((*view).clone(), depth));
            }
            // Esri's terrain reference combines boundaries and names in one raster.
            let local_names = style.labels_url().is_none() || (auto && style == MapStyle::Terrain);
            let names = style.labels_url().filter(|_| labels && !local_names && (!bundled || stream));
            let missing_names = names.is_some_and(|url| {
                (auto || stream) && ids.iter().any(|&id| {
                    matches!(tiles.get(TileKey { url, id }), TileState::Failed)
                })
            });
            if labels && (local_names || bundled && !stream || missing_names) {
                crate::regional_atlas::labels(
                    &painter, view, rect, style, project.atlas_labels, project.atlas_label_size, alpha,
                );
            }
            if missing_names {
                // Keep all label tiles scheduled during fallback, without overlapping two sets of names.
                if let Some(url) = names {
                    for &id in &ids {
                        let key = TileKey { url, id };
                        if seen.insert(key) {
                            need.push(key);
                            tiles.get(key);
                        }
                    }
                }
            } else if let Some(url) = names && Some(url) != shared_labels {
                draw_layer(
                    &painter,
                    view,
                    globe.as_ref(),
                    rect.min.to_vec2(),
                    tiles,
                    tex,
                    url,
                    &ids,
                    alpha,
                    false,
                    tile_textures::TileColors::Original,
                    relief.as_ref(),
                    None,
                    &mut need,
                    &mut seen,
                );
            }
        }
    };
    side(ms.from, 1.0, true);
    if ms.mix > 0.0 {
        let ink = (ms.transition == crate::project::MapTransition::InkBleed && ms.from != ms.to)
            .then(|| crate::map_ink::frame(rect, ms.mix))
            .flatten();
        if let Some(ink) = ink {
            let first = painter.add(Shape::Noop);
            side(ms.to, 1., false);
            if ink.reveal.apply(&painter, first) {
                painter.add(Shape::mesh(ink.wash));
            } else {
                side(ms.to, ms.mix, false);
            }
        } else {
            side(ms.to, ms.mix, false);
        }
    }
    if let Some(url) = shared_labels {
        for (index, (view, globe)) in views.iter().enumerate() {
            let mut ids = view.visible_tiles(ms.from.0.max_zoom());
            ids.sort_by_key(|tile| tile.z);
            let alpha = preview_blur::sample_opacity(1., index, views.len());
            draw_layer(
                &painter,
                view,
                globe.as_ref(),
                rect.min.to_vec2(),
                tiles,
                tex,
                url,
                &ids,
                alpha,
                false,
                tile_textures::TileColors::Original,
                None,
                None,
                &mut need,
                &mut seen,
            );
        }
    }
    if !bundled && exposure.len() > 1 && draws_terrain_relief(&ms, view) {
        let terrain = MapStyle::Terrain;
        let mut ids = view.visible_tiles(terrain.max_zoom());
        ids.sort_by_key(|tile| tile.z);
        let relief = crate::terrain::Relief::new(&mut tex.terrain_tiles, tiles, &ids);
        for &id in &ids {
            let key = TileKey {
                url: terrain.url(),
                id,
            };
            if seen.insert(key) {
                need.push(key);
            }
        }
        if relief.has_data() {
            terrain_depth =
                sample_terrain_depth(view, &ids, &relief).map(|mesh| (view.clone(), mesh));
        }
    }
    tex.scene_depth
        .set_painted_map(terrain_depth.filter(|(_, depth)| depth.validate().is_ok()));
    if ms.dim > 0.0 {
        painter.rect_filled(
            rect,
            0.0,
            Color32::BLACK.gamma_multiply(ms.dim.clamp(0.0, 1.0)),
        );
    }
    tiles.set_visible(&need);
    tex.tiles.finish();
    need
}

/// The last visible run of the first `frac` of the route, in screen px.
pub fn route_screen_points(
    view: &View,
    rect_min: Pos2,
    points: &[LonLat],
    flight: bool,
    frac: f32,
) -> Vec<Pos2> {
    let ll = if flight {
        densify(points)
    } else {
        points.to_vec()
    };
    let world = View::connected_world(&ll.into_iter().map(to_world).collect::<Vec<_>>());
    let (mut run, mut last) = (Vec::new(), Vec::new());
    for projected in
        view.project_connected(&prefix(&world, frac as f64), world.first().map(|p| p[0]))
    {
        match projected {
            Some(p) => run.push(Pos2::from(p) + rect_min.to_vec2()),
            None if !run.is_empty() => last = std::mem::take(&mut run),
            None => {}
        }
    }
    if run.is_empty() { last } else { run }
}

pub(crate) fn frame_route_center(points: &[LonLat]) -> Option<[f32; 2]> {
    if points.len() < 2
        || points.len() > 4096
        || !points
            .iter()
            .flatten()
            .all(|v| v.is_finite() && v.abs() <= 10000.0)
    {
        return None;
    }
    let bounds = Rect::from_points(
        &points
            .iter()
            .map(|p| pos2(p[0] as f32, p[1] as f32))
            .collect::<Vec<_>>(),
    );
    Some([bounds.center().x, bounds.center().y])
}
fn route_base_points(view: &View, rect: Rect, layer: &Layer) -> Option<Vec<Pos2>> {
    let Layer::Route {
        points,
        screen,
        curve,
        flight,
        ..
    } = layer
    else {
        return None;
    };
    if let Some(points) = screen {
        frame_route_center(points)?;
        Some(
            points
                .iter()
                .map(|p| rect.min + vec2(p[0] as f32 * rect.width(), p[1] as f32 * rect.height()))
                .collect(),
        )
    } else {
        Some(route_screen_points(
            view,
            rect.min,
            &crate::geo::smooth(points, curve),
            *flight,
            1.0,
        ))
    }
}
pub(crate) fn route_layer_points(view: &View, rect: Rect, layer: &Layer) -> Option<Vec<Pos2>> {
    let Layer::Route {
        scale, rotation, ..
    } = layer
    else {
        return None;
    };
    let points = route_base_points(view, rect, layer)?;
    if points.len() < 2 {
        return None;
    }
    let center = Rect::from_points(&points).center();
    let rot = egui::emath::Rot2::from_angle(rotation.to_radians());
    Some(
        points
            .into_iter()
            .map(|p| center + rot * (p - center) * *scale)
            .collect(),
    )
}
pub(crate) fn frame_route_visible(
    points: &[Pos2],
    enter: f32,
    exit: RouteExit,
    exit_p: f32,
) -> Vec<Pos2> {
    let mut points = points
        .iter()
        .map(|p| [p.x as f64, p.y as f64])
        .collect::<Vec<_>>();
    let frac = match exit {
        RouteExit::Erase => enter.min(1.0 - exit_p),
        RouteExit::Retract if exit_p > 0.0 => {
            points.reverse();
            1.0 - exit_p
        }
        _ => enter,
    };
    let mut points = prefix(&points, frac as f64)
        .into_iter()
        .map(|p| pos2(p[0] as f32, p[1] as f32))
        .collect::<Vec<_>>();
    if exit == RouteExit::Retract && exit_p > 0.0 {
        points.reverse();
    }
    points
}

/// Route points on screen after draw-on progress `enter` and exit progress `exit_p` (0 = not exiting).
fn visible_route(
    view: &View,
    min: Pos2,
    points: &[LonLat],
    flight: bool,
    enter: f32,
    exit: RouteExit,
    exit_p: f32,
) -> Vec<Pos2> {
    match exit {
        RouteExit::Erase => route_screen_points(view, min, points, flight, enter.min(1.0 - exit_p)),
        RouteExit::Retract if exit_p > 0.0 => {
            let rev: Vec<LonLat> = points.iter().rev().copied().collect();
            let mut p = route_screen_points(view, min, &rev, flight, 1.0 - exit_p);
            p.reverse();
            p
        }
        _ => route_screen_points(view, min, points, flight, enter),
    }
}

fn text_shadowed(
    painter: &Painter,
    pos: Pos2,
    anchor: Align2,
    text: &str,
    size: f32,
    color: Color32,
) {
    let font = FontId::proportional(size);
    let shadow = Color32::BLACK.gamma_multiply(color.a() as f32 / 255.0 * 0.6);
    painter.text(
        pos + Vec2::splat(size * 0.05),
        anchor,
        text,
        font.clone(),
        shadow,
    );
    painter.text(pos, anchor, text, font, color);
}

/// Font family for a style: the installed face for its weight when loaded, else the app font, with a
/// simulated bold for heavy weights (the bundled font has one weight).
fn style_family(painter: &Painter, font: &str, st: &TextStyle) -> (egui::FontFamily, bool) {
    let fam = egui::FontFamily::Name(crate::fonts::family_key(font, st.weight).as_str().into());
    if !font.is_empty() && painter.fonts(|f| f.definitions().families.contains_key(&fam)) {
        (fam, false)
    } else {
        (egui::FontFamily::Proportional, st.weight >= 600)
    }
}

/// Text laid out in a style at `px`: font and weight, italic, letter and word spacing, line height, and
/// alignment within `wrap` (infinite = one line). `font` overrides the style's font when not empty.
/// Returns the galley and whether to draw a simulated bold.
#[allow(clippy::too_many_arguments)]
pub(crate) fn styled(
    painter: &Painter,
    text: &str,
    px: f32,
    color: Color32,
    wrap: f32,
    st: &TextStyle,
    font: &str,
    s: f32,
) -> (std::sync::Arc<egui::Galley>, bool) {
    let font = if font.is_empty() {
        st.font.as_str()
    } else {
        font
    };
    let (family, fake_bold) = style_family(painter, font, st);
    let fmt = |extra: f32| egui::TextFormat {
        font_id: FontId::new(px, family.clone()),
        color,
        italics: st.italic,
        underline: if st.underline {
            Stroke::new((px * 0.055).max(0.75), color)
        } else {
            Stroke::NONE
        },
        extra_letter_spacing: extra,
        line_height: (st.line != 1.0).then_some(px * 1.25 * st.line),
        ..Default::default()
    };
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = wrap;
    job.halign = match st.align {
        TextAlign::Left => egui::Align::LEFT,
        TextAlign::Center => egui::Align::Center,
        TextAlign::Right => egui::Align::RIGHT,
    };
    // spaces carry the word spacing on top of the letter spacing
    let (letter, word) = (st.letter * s, (st.letter + st.word) * s);
    let mut run = String::new();
    let mut in_space = false;
    for ch in text.chars() {
        let sp = ch == ' ';
        if sp != in_space && !run.is_empty() {
            job.append(&run, 0.0, fmt(if in_space { word } else { letter }));
            run.clear();
        }
        in_space = sp;
        run.push(ch);
    }
    if !run.is_empty() {
        job.append(&run, 0.0, fmt(if in_space { word } else { letter }));
    }
    (painter.fonts_mut(|f| f.layout_job(job)), fake_bold)
}

/// Draws a styled galley; a simulated bold is a second pass a hair to the right.
pub(crate) fn draw_styled(
    painter: &Painter,
    origin: Pos2,
    g: std::sync::Arc<egui::Galley>,
    fake_bold: bool,
    px: f32,
    recolor: Option<Color32>,
) {
    let put = |at: Pos2| match recolor {
        Some(c) => painter.galley_with_override_text_color(at, g.clone(), c),
        None => painter.galley(at, g.clone(), Color32::WHITE),
    };
    if fake_bold {
        put(origin + vec2(px * 0.035, 0.0));
    }
    put(origin);
}

/// One line of styled text anchored at `pos`, optionally with a soft shadow (for text over the map).
#[allow(clippy::too_many_arguments)]
pub(crate) fn styled_at(
    painter: &Painter,
    pos: Pos2,
    anchor: Align2,
    text: &str,
    px: f32,
    color: Color32,
    st: &TextStyle,
    s: f32,
    shadow: bool,
) {
    let line = TextStyle {
        align: TextAlign::Left,
        ..st.clone()
    };
    let (g, fb) = styled(painter, text, px, color, f32::INFINITY, &line, "", s);
    let at = anchor.anchor_size(pos, g.size()).min;
    if shadow {
        draw_styled(
            painter,
            at + Vec2::splat(px * 0.05),
            g.clone(),
            fb,
            px,
            Some(Color32::BLACK.gamma_multiply(0.6 * color.a() as f32 / 255.0)),
        );
    }
    draw_styled(painter, at, g, fb, px, None);
}

/// Where a galley laid out with `align` starts so it sits inside `left..right`.
fn aligned_x(align: TextAlign, left: f32, right: f32) -> f32 {
    match align {
        TextAlign::Left => left,
        TextAlign::Center => (left + right) / 2.0,
        TextAlign::Right => right,
    }
}

/// Callout entrance, seconds.
pub(crate) const CALLOUT_IN: f32 = 0.6;
/// Chart entrance, seconds.
pub(crate) const CHART_IN: f32 = 1.2;

/// Callout: a box tied to its map point. Returns the box, for clicks.
pub(crate) fn paint_callout(
    painter: &Painter,
    view: &View,
    rect: Rect,
    t: f32,
    layer: &Layer,
) -> Option<Rect> {
    paint_callout_timed(painter, view, rect, t, layer, None)
}

/// Reuse the existing styled composition without a scene/model render recursion.
#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_styled_layer(
    painter: &Painter,
    view: &View,
    rect: Rect,
    time: f32,
    layer: &Layer,
    timing: Option<&crate::timing::ClipTiming>,
    photo: crate::callout::Photo,
) -> Option<Rect> {
    match layer {
        Layer::Title { .. } => paint_title(painter, view, rect, time, layer, timing),
        Layer::TextFx { .. } => {
            crate::textfx::paint_timed(painter, view, rect, time, layer, timing)
        }
        Layer::Callout { style, .. } if style.group() == crate::project::CalloutGroup::Basic => {
            paint_callout_timed(painter, view, rect, time, layer, timing)
        }
        Layer::Callout { .. } => {
            crate::callout::paint_timed(painter, view, rect, time, layer, photo, timing)
        }
        _ => None,
    }
}
fn paint_callout_timed(
    painter: &Painter,
    view: &View,
    rect: Rect,
    t: f32,
    layer: &Layer,
    timing: Option<&crate::timing::ClipTiming>,
) -> Option<Rect> {
    let Layer::Callout {
        offset,
        title,
        text,
        style,
        anim,
        fill,
        text_color,
        accent,
        border,
        size,
        start,
        end,
        text_style,
        speed,
        scale,
        rotation,
        box_width,
        box_detail,
        pointer_side,
        leader,
        ..
    } = layer
    else {
        return None;
    };
    if t < *start || t > *end {
        return None;
    }
    let anchor = callout_anchor(layer, view, rect)?;
    let first = painter.add(Shape::Noop);
    let s = rect.height() / 1080.0;
    let sample = timing.map(|timing| timing.sample(*start, *end, t, *speed));
    let e = sample.as_ref().map_or_else(
        || ((t - start) / CALLOUT_IN).clamp(0.0, 1.0),
        |sample| sample.intro,
    );
    let ease_out = 1.0 - (1.0 - e).powi(3);
    // scale, box opacity, share of the leader line drawn, share of the way out to the box
    let (k, a, line, slide) = match anim {
        CalloutAnim::None => (1.0, 1.0, 1.0, 1.0),
        CalloutAnim::Fade => (1.0, e, 1.0, 1.0),
        CalloutAnim::Pop => (0.6 + 0.4 * out_back(e), (e * 3.0).min(1.0), 1.0, 1.0),
        CalloutAnim::Draw => (
            1.0,
            ((e - 0.5) * 2.0).clamp(0.0, 1.0),
            (e * 2.0).min(1.0),
            1.0,
        ),
        CalloutAnim::Slide | CalloutAnim::Drop | CalloutAnim::Rise => (1.0, e, 1.0, ease_out),
        CalloutAnim::Wipe | CalloutAnim::Open => (1.0, e, 1.0, 1.0),
    };
    let out = sample
        .as_ref()
        .map_or_else(|| ((end - t) / FADE).clamp(0.0, 1.0), |sample| sample.alpha);
    let (a, line_a) = (a.min(out), out);
    let center = anchor + vec2(offset[0], offset[1]) * s * slide;
    let sc = s * k;
    let pad = 12.0 * sc;
    let col = |c: [u8; 4]| rgba(c, a);
    let strip = if *style == CalloutStyle::Tag {
        6.0 * sc
    } else {
        0.0
    };
    let wrap = box_width.map(|width| (width * sc - 2.0 * pad - strip).max(1.));
    let tg = (!title.is_empty()).then(|| {
        (
            styled(
                painter,
                title,
                size * sc,
                col(*text_color),
                wrap.unwrap_or(f32::INFINITY),
                text_style,
                "",
                s,
            ),
            size * sc,
        )
    });
    let bg = (!text.is_empty()).then(|| {
        (
            styled(
                painter,
                text,
                size * 0.62 * sc,
                col(*text_color).gamma_multiply(0.85),
                wrap.unwrap_or(520.0 * sc),
                text_style,
                "",
                s,
            ),
            size * 0.62 * sc,
        )
    });
    let dg = (!box_detail.is_empty()).then(|| {
        let px = size * 0.47 * sc;
        (
            styled(
                painter,
                box_detail,
                px,
                col(*text_color).gamma_multiply(0.75),
                wrap.unwrap_or(520.0 * sc),
                text_style,
                "",
                s,
            ),
            px,
        )
    });
    let rows = [tg, bg, dg];
    let mut w = 20.0 * sc;
    let mut h = 0.;
    let gap = 6.0 * sc;
    for (row, ((galley, _), _)) in rows.iter().flatten().enumerate() {
        let size = galley.size();
        w = w.max(size.x);
        if row > 0 {
            h += gap;
        }
        h += size.y;
    }
    let box_width = wrap.unwrap_or(w) + 2.0 * pad + strip;
    let b = Rect::from_center_size(center, vec2(box_width, h.max(10.0 * sc) + 2.0 * pad));
    let route = if *leader == crate::project::Leader::None {
        Vec::new()
    } else {
        pointer_side.path(anchor, b, *leader).unwrap_or_else(|| {
            if *style == CalloutStyle::Underline && *leader == crate::project::Leader::Straight {
                let (left, right) = (b.left_bottom(), b.right_bottom());
                let near = if anchor.distance(left) < anchor.distance(right) {
                    left
                } else {
                    right
                };
                vec![anchor, near]
            } else {
                crate::callout::leader_path(*leader, *style, anchor, b)
            }
        })
    };
    let acc = rgba(*accent, line_a);
    let lw = if *style == CalloutStyle::Minimal {
        1.5 * s
    } else {
        2.5 * s
    };
    let stroke = Stroke::new(border * sc, col(*accent));
    let paint_line = |points: &[Pos2]| match points {
        [] | [_] => {}
        [a, b] => {
            painter.line_segment([*a, *a + (*b - *a) * line], Stroke::new(lw, acc));
        }
        _ => {
            painter.add(Shape::line(
                crate::callout::partial(points, line),
                Stroke::new(lw, acc),
            ));
        }
    };
    match style {
        CalloutStyle::Bubble => {
            if a > 0.0 {
                painter.rect(b, 16.0 * sc, col(*fill), stroke, egui::StrokeKind::Inside);
            }
            if let Some((&edge, approach)) = route.split_last() {
                let target = approach.last().copied().unwrap_or(anchor);
                let normal = pointer_side
                    .port(b)
                    .map_or_else(|| (target - edge).normalized(), |(_, normal)| normal);
                let side = vec2(-normal.y, normal.x) * 10.0 * sc;
                let base = edge - normal * 2.0;
                paint_line(approach);
                // egui fills convex polygons given clockwise on screen.
                let tip = edge + (target - edge) * line;
                let mut tail = vec![base - side, base + side, tip];
                if (tail[1] - tail[0]).x * (tail[2] - tail[0]).y
                    - (tail[1] - tail[0]).y * (tail[2] - tail[0]).x
                    < 0.0
                {
                    tail.reverse();
                }
                painter.add(Shape::convex_polygon(tail, col(*fill), Stroke::NONE));
            }
        }
        CalloutStyle::Underline => {
            paint_line(&route);
            painter.line_segment(
                [b.left_bottom(), b.right_bottom()],
                Stroke::new(lw, col(*accent)),
            );
        }
        _ => {
            paint_line(&route);
            if a > 0.0 {
                let radius = match style {
                    CalloutStyle::Pill => b.height() / 2.0,
                    CalloutStyle::Tag => 4.0 * sc,
                    _ => 8.0 * sc,
                };
                if *style != CalloutStyle::Minimal {
                    painter.rect(b, radius, col(*fill), stroke, egui::StrokeKind::Inside);
                }
                if *style == CalloutStyle::Tag {
                    painter.rect_filled(
                        Rect::from_min_size(b.min, vec2(strip, b.height())),
                        4.0 * sc,
                        col(*accent),
                    );
                }
            }
        }
    }
    painter.circle(
        anchor,
        5.0 * s,
        acc,
        Stroke::new(1.5 * s, Color32::WHITE.gamma_multiply(line_a)),
    );
    if a > 0.0 {
        let mut y = b.top() + pad;
        let x = aligned_x(text_style.align, b.left() + pad + strip, b.right() - pad);
        let shadow = *style == CalloutStyle::Minimal || *style == CalloutStyle::Underline;
        for ((g, fb), px) in rows.into_iter().flatten() {
            let gh = g.size().y;
            if shadow {
                draw_styled(
                    painter,
                    pos2(x, y) + Vec2::splat(1.5 * s),
                    g.clone(),
                    fb,
                    px,
                    Some(Color32::BLACK.gamma_multiply(0.6 * a)),
                );
            }
            draw_styled(painter, pos2(x, y), g, fb, px, None);
            y += gh + gap;
        }
    }
    Some(transform_box(painter, first, b, anchor, *scale, *rotation))
}

pub(crate) fn callout_offset_delta(layer: &Layer, delta: Vec2, height: f32) -> Vec2 {
    let Layer::Callout {
        scale, rotation, ..
    } = layer
    else {
        return Vec2::ZERO;
    };
    if !scale.is_finite() || *scale <= 0.0 || !rotation.is_finite() || height <= 0.0 {
        return Vec2::ZERO;
    }
    egui::emath::Rot2::from_angle(-rotation.to_radians()) * delta / (*scale * height / 1080.0)
}

pub(crate) fn callout_anchor(layer: &Layer, view: &View, rect: Rect) -> Option<Pos2> {
    let Layer::Callout {
        pos, screen_anchor, ..
    } = layer
    else {
        return None;
    };
    if let Some(p) = screen_anchor {
        Some(rect.min + vec2(p[0] * rect.width(), p[1] * rect.height()))
    } else {
        Some(Pos2::from(view.project(to_world(*pos))?) + rect.min.to_vec2())
    }
}

fn marker_exit(time: f32, start: f32, end: f32, seconds: f32) -> f32 {
    if seconds <= 0.0 {
        1.0
    } else {
        1.0 - progress(time, end - seconds.min((end - start).max(0.0)), end)
    }
}

/// Opacity and anchor-relative scale at the end of the marker's animation clock.
fn marker_exit_motion(
    exit: Option<MarkerExit>,
    time: f32,
    start: f32,
    end: f32,
    length: f32,
) -> (f32, f32) {
    match MarkerExit::resolve(exit, length) {
        MarkerExit::None => (1., 1.),
        MarkerExit::Fade => (marker_exit(time, start, end, length), 1.),
        MarkerExit::ZoomOut => (1., marker_exit(time, start, end, length)),
    }
}

struct MarkerPose {
    center: Pos2,
    radius: f32,
    entrance: f32,
    fade: f32,
    scale: f32,
    rotation: f32,
    ground: Option<(Pos2, Vec2, Vec2)>,
}

impl MarkerPose {
    fn screen(&self, point: Pos2) -> Pos2 {
        let turn = egui::emath::Rot2::from_angle(self.rotation.to_radians());
        let point = self.center + turn * (point - self.center) * self.scale;
        self.ground.map_or(point, |(ground, east, south)| {
            let offset = point - ground;
            ground + east * offset.x + south * offset.y
        })
    }
}

fn marker_pose(
    layer: &Layer,
    view: &View,
    rect: Rect,
    time: f32,
    duration: f32,
) -> Option<MarkerPose> {
    let Layer::Marker {
        pos,
        screen_anchor,
        appear,
        end,
        scale,
        rotation,
        anim,
        fade_out,
        exit,
        flat,
        icon,
        custom,
        size,
        ..
    } = layer
    else {
        return None;
    };
    let (entrance, fade, drop) = marker_motion(*anim, time - appear);
    let (out_opacity, out_scale) =
        marker_exit_motion(*exit, time, *appear, end.unwrap_or(duration), *fade_out);
    let fade = fade * out_opacity;
    if fade <= 0.0 || entrance <= 0.0 || out_scale <= 0.0 {
        return None;
    }
    let s = rect.height() / 1080.0;
    Some(MarkerPose {
        center: marker_anchor(layer, view, rect)? - vec2(0.0, drop * 80.0 * s),
        radius: marker_radius(icon, custom, *size) * s,
        entrance,
        fade,
        scale: scale * out_scale,
        rotation: *rotation,
        ground: if *flat && screen_anchor.is_none() {
            ground_frame(view, rect, *pos)
        } else {
            None
        },
    })
}

pub(crate) fn marker_outline(
    layer: &Layer,
    view: &View,
    rect: Rect,
    time: f32,
    duration: f32,
) -> Option<(Pos2, Vec<Pos2>)> {
    let Layer::Marker {
        badge,
        icon,
        custom,
        ..
    } = layer
    else {
        return None;
    };
    let pose = marker_pose(layer, view, rect, time, duration)?;
    let radius = pose.radius * pose.entrance;
    let square =
        !badge.image_framed() && (!custom.is_empty() || crate::amenities::is_picture(icon));
    let local = if square {
        let b = Rect::from_center_size(pose.center, Vec2::splat(2.0 * radius));
        vec![
            b.left_top(),
            b.right_top(),
            b.right_bottom(),
            b.left_bottom(),
        ]
    } else {
        badge.shape.points(pose.center, radius)
    };
    Some((
        pose.screen(pose.center),
        local.into_iter().map(|point| pose.screen(point)).collect(),
    ))
}

pub(crate) fn marker_hit(
    layer: &Layer,
    view: &View,
    rect: Rect,
    time: f32,
    duration: f32,
    point: Pos2,
) -> bool {
    let Some((center, outline)) = marker_outline(layer, view, rect, time, duration) else {
        return false;
    };
    let bounds = Rect::from_points(&outline);
    if bounds.size().max_elem() <= 28.0 {
        return center.distance(point) <= 14.0;
    }
    if !bounds.expand(4.0).contains(point) {
        return false;
    }
    let mut winding = 0.0_f32;
    let mut inside = true;
    for (&a, &b) in outline.iter().zip(outline.iter().cycle().skip(1)) {
        let edge = b - a;
        let delta = point - a;
        let cross = edge.x * delta.y - edge.y * delta.x;
        if cross != 0.0 {
            if winding == 0.0 {
                winding = cross.signum();
            }
            inside &= cross.signum() == winding;
        }
        if edge.length_sq() > 0.0 {
            let nearest = a + edge * (delta.dot(edge) / edge.length_sq()).clamp(0.0, 1.0);
            if nearest.distance_sq(point) <= 16.0 {
                return true;
            }
        }
    }
    inside && winding != 0.0
}

fn marker_anchor(layer: &Layer, view: &View, rect: Rect) -> Option<Pos2> {
    let Layer::Marker {
        pos, screen_anchor, ..
    } = layer
    else {
        return None;
    };
    if let Some(p) = screen_anchor {
        Some(rect.min + vec2(p[0] * rect.width(), p[1] * rect.height()))
    } else {
        Some(Pos2::from(view.project(to_world(*pos))?) + rect.min.to_vec2())
    }
}

/// "12", "12.5", "15.3k" for chart labels.
fn short_num(v: f32) -> String {
    let a = v.abs();
    if a >= 1e6 {
        format!("{:.1}M", v / 1e6)
    } else if a >= 1e4 {
        format!("{:.1}k", v / 1e3)
    } else if (v - v.round()).abs() < 1e-3 {
        format!("{}", v.round() as i64)
    } else {
        format!("{v:.1}")
    }
}

/// Filled ring (or pie when `r0` is 0) segment from angle `a0` to `a1`, radians clockwise from 12 o'clock.
fn ring(painter: &Painter, c: Pos2, r0: f32, r1: f32, a0: f32, a1: f32, color: Color32) {
    let n = (((a1 - a0).abs() / 0.05).ceil() as usize).max(2);
    let mut m = Mesh::default();
    let at = |r: f32, ang: f32| c + vec2(ang.sin(), -ang.cos()) * r;
    for i in 0..=n {
        let ang = a0 + (a1 - a0) * i as f32 / n as f32;
        m.colored_vertex(at(r0, ang), color);
        m.colored_vertex(at(r1, ang), color);
    }
    for i in 0..n as u32 {
        let k = i * 2;
        m.add_triangle(k, k + 1, k + 2);
        m.add_triangle(k + 1, k + 3, k + 2);
    }
    painter.add(Shape::mesh(m));
}

/// Slice colours for pies and donuts: the first series' colour, then the swatches.
fn palette(i: usize, first: [u8; 4]) -> [u8; 4] {
    if i == 0 {
        return first;
    }
    // the colourful presets minus the first colour, so neighbouring slices never match
    let rest: Vec<[u8; 3]> = crate::project::SWATCHES[..crate::project::HUES]
        .iter()
        .copied()
        .filter(|c| *c != [first[0], first[1], first[2]])
        .collect();
    let [r, g, b] = rest[(i - 1) % rest.len()];
    [r, g, b, 255]
}

/// Chart on the frame, one of twelve kinds. Returns its panel, for clicks.
/// A chart drawn to fill `r` (gallery thumbnails and the dialog preview), as if its box were that size on the frame.
pub fn chart_preview(painter: &Painter, r: Rect, t: f32, layer: &Layer) {
    let Layer::Chart { size, .. } = layer else {
        return;
    };
    let mut l = layer.clone();
    if let Layer::Chart {
        pos, start, end, ..
    } = &mut l
    {
        (*pos, *start, *end) = ([0.5, 0.5], 0.0, f32::MAX);
    }
    let frame = Rect::from_center_size(
        r.center(),
        vec2(
            r.width() / size[0].max(0.05),
            r.height() / size[1].max(0.05),
        ),
    );
    paint_chart(&painter.with_clip_rect(r), frame, t, &l, None);
}

fn paint_chart(
    painter: &Painter,
    rect: Rect,
    t: f32,
    layer: &Layer,
    clock: Option<[f32; 2]>,
) -> Option<Rect> {
    let Layer::Chart {
        pos,
        size,
        chart_type,
        diagram,
        title,
        labels,
        series,
        show_values,
        show_legend,
        show_grid,
        background,
        text_color,
        font,
        highlight,
        anim,
        start,
        end,
        text_style,
        prefix,
        suffix,
        full_numbers,
        headline,
        sweep,
        buttons,
        scale,
        rotation,
    } = layer
    else {
        return None;
    };
    let is_diagram = chart_type.diagram_ratio().is_some();
    let num = |v: f32| {
        let body = if *full_numbers {
            if (v - v.round()).abs() < 1e-3 {
                format!("{}", v.round() as i64)
            } else {
                format!("{v:.2}")
            }
        } else {
            short_num(v)
        };
        format!("{prefix}{body}{suffix}")
    };
    let st = text_style;
    let label = |p: Pos2, anchor: Align2, t: &str, px: f32, c: Color32| {
        styled_at(
            painter,
            p,
            anchor,
            t,
            px,
            c,
            st,
            rect.height() / 1080.0,
            false,
        )
    };
    if t < *start || t > *end || (!is_diagram && series.is_empty()) {
        return None;
    }
    let [in_at, out_at] = if is_diagram {
        clock.unwrap_or([*start, *end])
    } else {
        [*start, *end]
    };
    let s = rect.height() / 1080.0;
    let e = ((t - in_at) / CHART_IN).clamp(0.0, 1.0);
    let ease_out = 1.0 - (1.0 - e).powi(3);
    let (grow, a) = match anim {
        ChartAnim::None => (1.0, 1.0),
        ChartAnim::Fade => (1.0, e),
        ChartAnim::Grow => (ease_out, (e * 4.0).min(1.0)),
    };
    let a = a.min(((out_at - t) / FADE).clamp(0.0, 1.0));
    let b = Rect::from_center_size(
        rect.min + vec2(pos[0] * rect.width(), pos[1] * rect.height()),
        vec2(size[0] * rect.width(), size[1] * rect.height()),
    );
    let fs = font * s;
    let txt = rgba(*text_color, a);
    let faint = txt.gamma_multiply(0.25);
    let col = |c: [u8; 4]| rgba(c, a);
    let first = painter.add(Shape::Noop);
    painter.rect_filled(b, 10.0 * s, rgba(*background, a));
    if is_diagram {
        let fallback;
        let data = if let Some(data) = diagram {
            data
        } else {
            fallback = Box::new(crate::chart_diagram::Diagram::default());
            &fallback
        };
        crate::chart_diagram::paint(
            painter,
            *chart_type,
            data,
            &crate::chart_diagram::Frame {
                bounds: b,
                title,
                style: text_style,
                font: fs,
                text: txt,
                opacity: a,
                age: (t - in_at).max(0.),
                duration: out_at - in_at,
                animation: *anim,
            },
        );
        return Some(transform_box(
            painter,
            first,
            b,
            b.center(),
            *scale,
            *rotation,
        ));
    }
    let mut area = b.shrink(16.0 * s);
    let accent = series[0].color;
    if let Some((l, r)) = buttons {
        // pill pair at the top right; the right one is the active one
        let mut x = area.right();
        for (k, name) in [(1, r), (0, l)] {
            let g = painter.layout_no_wrap(
                name.clone(),
                FontId::proportional(fs * 0.75),
                if k == 1 {
                    Color32::WHITE.gamma_multiply(a)
                } else {
                    txt.gamma_multiply(0.75)
                },
            );
            let pill = Rect::from_min_size(
                pos2(x - g.size().x - 20.0 * s, area.top()),
                vec2(g.size().x + 20.0 * s, g.size().y + 8.0 * s),
            );
            painter.rect_filled(
                pill,
                pill.height() / 2.0,
                if k == 1 { col(accent) } else { faint },
            );
            painter.galley(pill.min + vec2(10.0 * s, 4.0 * s), g, Color32::WHITE);
            x = pill.left() - 6.0 * s;
        }
    }
    if !title.is_empty() {
        let (g, fb) = styled(painter, title, fs * 1.3, txt, area.width(), st, "", s);
        let h = g.size().y;
        draw_styled(
            painter,
            pos2(aligned_x(st.align, area.left(), area.right()), area.top()),
            g,
            fb,
            fs * 1.3,
            None,
        );
        area.min.y += h + 10.0 * s;
    }
    let n = labels.len();
    // the picked bar; with sweep on it steps across the bars once the chart is in
    let hl = if *sweep && n > 0 {
        (((t - start - CHART_IN).max(0.0) / 0.9) as usize) % n
    } else {
        (*highlight).min(n.saturating_sub(1))
    };
    if *chart_type == ChartKind::HighlightColumns && *headline && n > 0 {
        let v = series[0].values.get(hl).copied().unwrap_or(0.0);
        let big = painter.layout_no_wrap(num(v * grow), FontId::proportional(fs * 2.4), txt);
        let bh = big.size().y;
        painter.galley(area.min, big, txt);
        let chip_g = painter.layout_no_wrap(
            format!("{} | {}", labels[hl], num(v)),
            FontId::proportional(fs * 0.8),
            txt,
        );
        let chip = Rect::from_min_size(
            area.min + vec2(0.0, bh + 6.0 * s),
            chip_g.size() + vec2(20.0 * s, 8.0 * s),
        );
        painter.rect_filled(chip, chip.height() / 2.0, faint);
        painter.galley(chip.min + vec2(10.0 * s, 4.0 * s), chip_g, txt);
        area.min.y = chip.bottom() + 10.0 * s;
    }
    let shown: &[crate::project::Series] = if chart_type.multi() {
        series
    } else {
        &series[..1]
    };
    let round = matches!(chart_type, ChartKind::Pie | ChartKind::Donut);
    // legend: series names, or slice labels for pies and donuts
    if *show_legend && (shown.len() > 1 || round) {
        let items: Vec<(String, [u8; 4])> = if round {
            labels
                .iter()
                .enumerate()
                .map(|(i, l)| (l.clone(), palette(i, series[0].color)))
                .collect()
        } else {
            shown.iter().map(|s| (s.name.clone(), s.color)).collect()
        };
        let mut x = area.left();
        let y = area.bottom() - fs;
        for (name, c) in items {
            painter.rect_filled(
                Rect::from_min_size(pos2(x, y + fs * 0.2), Vec2::splat(fs * 0.7)),
                2.0,
                col(c),
            );
            let line = TextStyle {
                align: TextAlign::Left,
                ..st.clone()
            };
            let (g, fb) = styled(painter, &name, fs * 0.8, txt, f32::INFINITY, &line, "", s);
            let w = g.size().x;
            draw_styled(painter, pos2(x + fs, y), g, fb, fs * 0.8, None);
            x += fs + w + 14.0 * s;
        }
        area.max.y -= fs + 10.0 * s;
    }
    let val = |si: usize, i: usize| shown[si].values.get(i).copied().unwrap_or(0.0).max(0.0);
    match chart_type {
        ChartKind::Pie | ChartKind::Donut => {
            let total: f32 = (0..n).map(|i| val(0, i)).sum::<f32>().max(1e-6);
            let c = area.center();
            let r = area.width().min(area.height()) / 2.0;
            let r0 = if *chart_type == ChartKind::Donut {
                r * 0.58
            } else {
                0.0
            };
            let mut ang = 0.0f32;
            let sweep = std::f32::consts::TAU * grow;
            for i in 0..n {
                let share = val(0, i) / total * std::f32::consts::TAU;
                let (a0, a1) = (ang.min(sweep), (ang + share).min(sweep));
                if a1 > a0 {
                    ring(painter, c, r0, r, a0, a1, col(palette(i, series[0].color)));
                    if *show_values && grow > 0.95 && share > 0.2 {
                        let mid = (a0 + a1) / 2.0;
                        let p = c + vec2(mid.sin(), -mid.cos()) * (r0 + r) / 2.0;
                        label(
                            p,
                            Align2::CENTER_CENTER,
                            &format!("{:.0}%", val(0, i) / total * 100.0),
                            fs * 0.8,
                            Color32::WHITE.gamma_multiply(a),
                        );
                    }
                }
                ang += share;
            }
        }
        ChartKind::ProgressRing => {
            // first value out of the second (or out of 100)
            let max = series[0]
                .values
                .get(1)
                .copied()
                .filter(|m| *m > 0.0)
                .unwrap_or(100.0);
            let p = (val(0, 0) / max).clamp(0.0, 1.0);
            let c = area.center();
            let r = area.width().min(area.height()) / 2.0;
            ring(painter, c, r * 0.78, r, 0.0, std::f32::consts::TAU, faint);
            ring(
                painter,
                c,
                r * 0.78,
                r,
                0.0,
                std::f32::consts::TAU * p * grow,
                col(series[0].color),
            );
            label(
                c,
                Align2::CENTER_CENTER,
                &format!("{:.0}%", p * grow * 100.0),
                r * 0.42,
                txt,
            );
        }
        ChartKind::HorizontalBars
        | ChartKind::TrackedBars
        | ChartKind::RowValueTags
        | ChartKind::Pictogram => {
            let lw = labels
                .iter()
                .map(|l| {
                    styled(painter, l, fs * 0.8, txt, f32::INFINITY, st, "", s)
                        .0
                        .size()
                        .x
                })
                .fold(0.0, f32::max)
                + 10.0 * s;
            let max = (0..n).map(|i| val(0, i)).fold(0.0, f32::max).max(1e-6);
            let row = area.height() / n.max(1) as f32;
            let full_w = area.width() - lw - fs * 3.0;
            for (i, name) in labels.iter().enumerate() {
                let y = area.top() + row * (i as f32 + 0.5);
                label(
                    pos2(area.left() + lw - 10.0 * s, y),
                    Align2::RIGHT_CENTER,
                    name,
                    fs * 0.8,
                    txt,
                );
                let share = val(0, i) / max * grow;
                let x0 = area.left() + lw;
                match chart_type {
                    ChartKind::Pictogram => {
                        // ten people per row, the value's share of the largest filled in
                        let step = full_w / 10.0;
                        let px = (step * 0.95).min(row * 0.8);
                        for k in 0..10 {
                            let on = (k as f32 + 0.5) / 10.0 <= share;
                            let g = painter.layout_no_wrap(
                                crate::theme::icon::PERSON.into(),
                                FontId::proportional(px),
                                if on { col(accent) } else { faint },
                            );
                            painter.galley(
                                pos2(x0 + step * k as f32, y - g.size().y / 2.0),
                                g,
                                Color32::WHITE,
                            );
                        }
                    }
                    ChartKind::RowValueTags => {
                        painter.hline(x0..=x0 + full_w, y, Stroke::new(1.0, faint));
                        let x = x0 + full_w * share;
                        painter.line_segment(
                            [pos2(x0, y), pos2(x, y)],
                            Stroke::new(2.0 * s, col(accent)),
                        );
                        let g = painter.layout_no_wrap(
                            num(val(0, i) * grow),
                            FontId::proportional(fs * 0.7),
                            Color32::WHITE.gamma_multiply(a),
                        );
                        let tag =
                            Rect::from_center_size(pos2(x, y), g.size() + vec2(14.0 * s, 6.0 * s));
                        painter.rect_filled(tag, 4.0 * s, col(accent));
                        painter.galley(tag.min + vec2(7.0 * s, 3.0 * s), g, Color32::WHITE);
                    }
                    _ => {
                        let tracked = *chart_type == ChartKind::TrackedBars;
                        let h = if tracked { row * 0.34 } else { row * 0.64 };
                        if tracked {
                            painter.rect_filled(
                                Rect::from_min_size(pos2(x0, y - h / 2.0), vec2(full_w, h)),
                                h / 2.0,
                                faint,
                            );
                        }
                        let bar =
                            Rect::from_min_size(pos2(x0, y - h / 2.0), vec2(full_w * share, h));
                        painter.rect_filled(
                            bar,
                            if tracked { h / 2.0 } else { 3.0 * s },
                            col(accent),
                        );
                        if *show_values && grow > 0.2 {
                            label(
                                pos2(if tracked { x0 + full_w } else { bar.right() } + 6.0 * s, y),
                                Align2::LEFT_CENTER,
                                &num(val(0, i) * grow),
                                fs * 0.75,
                                txt,
                            );
                        }
                    }
                }
            }
        }
        _ => {
            // vertical: bars, lines and areas over shared axes
            let stacked = *chart_type == ChartKind::StackedBars;
            let pct = *chart_type == ChartKind::Percent100;
            let framed = matches!(chart_type, ChartKind::FramedColumns | ChartKind::FramedLine);
            let max = (0..n)
                .map(|i| {
                    if stacked {
                        (0..shown.len()).map(|si| val(si, i)).sum()
                    } else {
                        (0..shown.len()).map(|si| val(si, i)).fold(0.0, f32::max)
                    }
                })
                .fold(0.0, f32::max)
                .max(1e-6);
            let max = if pct { 100.0 } else { max };
            let left = fs * 2.2;
            let plot = Rect::from_min_max(
                pos2(area.left() + left, area.top() + fs * 0.6),
                pos2(area.right(), area.bottom() - fs * 1.4),
            );
            let y_of = |v: f32| plot.bottom() - plot.height() * v / max;
            if framed {
                painter.rect_stroke(
                    plot,
                    0.0,
                    Stroke::new(1.5 * s, txt.gamma_multiply(0.6)),
                    egui::StrokeKind::Inside,
                );
                for k in 1..8 {
                    painter.hline(
                        plot.x_range(),
                        plot.top() + plot.height() * k as f32 / 8.0,
                        Stroke::new(1.0, faint),
                    );
                }
            } else if *show_grid {
                for k in 0..=4 {
                    let v = max * k as f32 / 4.0;
                    let y = y_of(v);
                    painter.hline(plot.x_range(), y, Stroke::new(1.0, faint));
                    label(
                        pos2(plot.left() - 6.0 * s, y),
                        Align2::RIGHT_CENTER,
                        &num(v),
                        fs * 0.65,
                        txt.gamma_multiply(0.7),
                    );
                }
            }
            let slot = plot.width() / n.max(1) as f32;
            let x_at = |i: usize| plot.left() + slot * (i as f32 + 0.5);
            for (i, l) in labels.iter().enumerate() {
                label(
                    pos2(x_at(i), plot.bottom() + 6.0 * s),
                    Align2::CENTER_TOP,
                    l,
                    fs * 0.75,
                    txt,
                );
            }
            let value_label = |x: f32, v: f32, y: f32| {
                if *show_values && grow > 0.2 {
                    label(
                        pos2(x, y - 4.0 * s),
                        Align2::CENTER_BOTTOM,
                        &num(v * grow),
                        fs * 0.7,
                        txt,
                    );
                }
            };
            match chart_type {
                ChartKind::Line
                | ChartKind::Area
                | ChartKind::MultipleLines
                | ChartKind::FramedLine
                | ChartKind::GrowthLine => {
                    // lines draw left to right as they grow
                    let upto = grow * (n.max(1) - 1) as f32;
                    for (si, ser) in shown.iter().enumerate() {
                        let pts: Vec<Pos2> =
                            (0..n).map(|i| pos2(x_at(i), y_of(val(si, i)))).collect();
                        let mut drawn: Vec<Pos2> = pts
                            .iter()
                            .take(upto.floor() as usize + 1)
                            .copied()
                            .collect();
                        if let (Some(&last), Some(&next)) = (
                            pts.get(upto.floor() as usize),
                            pts.get(upto.floor() as usize + 1),
                        ) {
                            drawn.push(last + (next - last) * upto.fract());
                        }
                        if *chart_type == ChartKind::GrowthLine && drawn.len() >= 2 {
                            // glowing head riding the end of the line
                            let tip = *drawn.last().unwrap();
                            for (r, k) in [(14.0, 0.15), (9.0, 0.3), (5.0, 1.0)] {
                                painter.circle_filled(tip, r * s, col(ser.color).gamma_multiply(k));
                            }
                        }
                        if matches!(chart_type, ChartKind::Area | ChartKind::GrowthLine)
                            && drawn.len() >= 2
                        {
                            let mut m = Mesh::default();
                            let fillc = col(ser.color).gamma_multiply(
                                if *chart_type == ChartKind::GrowthLine {
                                    0.15
                                } else {
                                    0.35
                                },
                            );
                            for w in drawn.windows(2) {
                                let k = m.vertices.len() as u32;
                                for p in [
                                    w[0],
                                    pos2(w[0].x, plot.bottom()),
                                    w[1],
                                    pos2(w[1].x, plot.bottom()),
                                ] {
                                    m.colored_vertex(p, fillc);
                                }
                                m.add_triangle(k, k + 1, k + 2);
                                m.add_triangle(k + 1, k + 3, k + 2);
                            }
                            painter.add(Shape::mesh(m));
                        }
                        painter.add(Shape::line(
                            drawn.clone(),
                            Stroke::new(3.0 * s, col(ser.color)),
                        ));
                        for (i, p) in pts
                            .iter()
                            .enumerate()
                            .filter(|(i, _)| (*i as f32) <= upto + 1e-3)
                        {
                            painter.circle(
                                *p,
                                4.5 * s,
                                col(ser.color),
                                Stroke::new(1.5 * s, rgba(*background, a).to_opaque()),
                            );
                            if shown.len() == 1 {
                                value_label(p.x, val(si, i), p.y - 4.0 * s);
                            }
                        }
                    }
                }
                ChartKind::Percent100 => {
                    for i in 0..n {
                        let total = (0..shown.len()).map(|si| val(si, i)).sum::<f32>().max(1e-6);
                        let mut base = 0.0;
                        for (si, ser) in shown.iter().enumerate() {
                            let v = val(si, i) / total * 100.0 * grow;
                            let r = Rect::from_min_max(
                                pos2(x_at(i) - slot * 0.32, y_of(base + v)),
                                pos2(x_at(i) + slot * 0.32, y_of(base)),
                            );
                            painter.rect_filled(r, 0.0, col(ser.color));
                            painter.rect_stroke(
                                r,
                                0.0,
                                Stroke::new(1.0 * s, txt.gamma_multiply(0.5)),
                                egui::StrokeKind::Inside,
                            );
                            base += v;
                        }
                    }
                }
                ChartKind::NotchedColumns => {
                    // columns built from small blocks with gaps between them
                    let (blk, gap) = (7.0 * s, 3.0 * s);
                    for i in 0..n {
                        let top = y_of(val(0, i) * grow);
                        let mut y = plot.bottom();
                        while y - blk >= top - 0.5 {
                            painter.rect_filled(
                                Rect::from_min_max(
                                    pos2(x_at(i) - slot * 0.28, y - blk),
                                    pos2(x_at(i) + slot * 0.28, y),
                                ),
                                1.0,
                                col(accent),
                            );
                            y -= blk + gap;
                        }
                        value_label(x_at(i), val(0, i), top);
                    }
                }
                ChartKind::BadgeRails => {
                    for i in 0..n {
                        let x = x_at(i);
                        painter.vline(x, plot.y_range(), Stroke::new(1.5 * s, faint));
                        let y = y_of(val(0, i) * grow);
                        let r = (slot * 0.3).min(fs * 1.1);
                        painter.circle(
                            pos2(x, y),
                            r,
                            col(accent),
                            Stroke::new(2.0 * s, txt.gamma_multiply(0.9)),
                        );
                        if *show_values {
                            label(
                                pos2(x, y),
                                Align2::CENTER_CENTER,
                                &num(val(0, i) * grow),
                                (r * 0.8).min(fs * 0.7),
                                Color32::WHITE.gamma_multiply(a),
                            );
                        }
                    }
                }
                ChartKind::Dropline => {
                    for i in 0..n {
                        let (x, y) = (x_at(i), y_of(val(0, i) * grow));
                        painter.line_segment(
                            [pos2(x, plot.bottom()), pos2(x, y)],
                            Stroke::new(2.0 * s, col(series[0].color)),
                        );
                        painter.circle_filled(pos2(x, y), 7.0 * s, col(series[0].color));
                        value_label(x, val(0, i), y - 8.0 * s);
                    }
                }
                ChartKind::GroupedBars => {
                    let k = shown.len().max(1) as f32;
                    let bw = slot * 0.78 / k;
                    for i in 0..n {
                        for (si, ser) in shown.iter().enumerate() {
                            let x0 = x_at(i) - slot * 0.39 + bw * si as f32;
                            let top = y_of(val(si, i) * grow);
                            painter.rect_filled(
                                Rect::from_min_max(
                                    pos2(x0 + 1.0, top),
                                    pos2(x0 + bw - 1.0, plot.bottom()),
                                ),
                                2.0 * s,
                                col(ser.color),
                            );
                            value_label(x0 + bw / 2.0, val(si, i), top);
                        }
                    }
                }
                ChartKind::StackedBars => {
                    for i in 0..n {
                        let mut base = 0.0;
                        for (si, ser) in shown.iter().enumerate() {
                            let v = val(si, i) * grow;
                            let r = Rect::from_min_max(
                                pos2(x_at(i) - slot * 0.3, y_of(base + v)),
                                pos2(x_at(i) + slot * 0.3, y_of(base)),
                            );
                            painter.rect_filled(r, 0.0, col(ser.color));
                            base += v;
                        }
                        value_label(
                            x_at(i),
                            (0..shown.len()).map(|si| val(si, i)).sum(),
                            y_of(base),
                        );
                    }
                }
                _ => {
                    // Bar, Highlight bars and Framed columns
                    let pill = *chart_type == ChartKind::HighlightColumns;
                    let half = slot
                        * if pill {
                            0.2
                        } else if framed {
                            0.25
                        } else {
                            0.3
                        };
                    for i in 0..n {
                        let top = y_of(val(0, i) * grow);
                        let c = if pill && i != hl { faint } else { col(accent) };
                        painter.rect_filled(
                            Rect::from_min_max(
                                pos2(x_at(i) - half, top),
                                pos2(x_at(i) + half, plot.bottom()),
                            ),
                            if pill { half } else { 3.0 * s },
                            c,
                        );
                        if !pill {
                            value_label(x_at(i), val(0, i), top);
                        }
                    }
                    if pill && n > 0 {
                        // average line across the bars
                        let mean = (0..n).map(|i| val(0, i)).sum::<f32>() / n as f32;
                        painter.hline(
                            plot.x_range(),
                            y_of(mean * grow),
                            Stroke::new(1.5 * s, col(accent).gamma_multiply(0.7)),
                        );
                    }
                }
            }
        }
    }
    Some(transform_box(
        painter,
        first,
        b,
        b.center(),
        *scale,
        *rotation,
    ))
}

/// Text box entrance, seconds.
pub(crate) const TEXT_IN: f32 = 0.5;

/// Text box on the frame: wraps at its width, uses its font (if loaded), has an outline or a soft shadow, an
/// optional background, and its entrance. Returns the box, for clicks.
/// Pins a text box to the map point under its centre (`on`), or back to that spot on the frame.
pub fn pin_title(l: &mut Layer, view: &View, size: Vec2, on: bool) {
    if let Layer::Route {
        points,
        screen,
        curve,
        flight,
        ..
    } = l
    {
        let rect = Rect::from_min_size(Pos2::ZERO, size);
        match (on, screen.as_ref()) {
            (false, None) => {
                let smoothed = crate::geo::smooth(points, curve);
                let ll = if *flight {
                    densify(&smoothed)
                } else {
                    smoothed
                };
                if let Some(projected) = view
                    .project_connected(&ll.iter().copied().map(to_world).collect::<Vec<_>>(), None)
                    .into_iter()
                    .map(|p| {
                        p.map(|p| {
                            [
                                p[0] as f64 / rect.width() as f64,
                                p[1] as f64 / rect.height() as f64,
                            ]
                        })
                    })
                    .collect::<Option<Vec<_>>>()
                    && frame_route_center(&projected).is_some()
                {
                    *screen = Some(projected);
                }
            }
            (true, Some(frame)) => {
                if let Some(projected) = frame
                    .iter()
                    .map(|p| {
                        view.unproject([p[0] as f32 * size.x, p[1] as f32 * size.y])
                            .map(to_lonlat)
                    })
                    .collect::<Option<Vec<_>>>()
                {
                    *points = projected;
                    curve.clear();
                    *screen = None;
                }
            }
            _ => {}
        }
        return;
    }
    if let Layer::Arrow {
        from, to, screen, ..
    } = l
    {
        match (on, *screen) {
            (false, None) => {
                if let Some((a, b)) =
                    arrow_ends(view, Rect::from_min_size(Pos2::ZERO, size), *from, *to)
                {
                    *screen = Some([[a.x / size.x, a.y / size.y], [b.x / size.x, b.y / size.y]]);
                }
            }
            (true, Some([a, b])) => {
                if let (Some(a), Some(b)) = (
                    view.unproject([a[0] * size.x, a[1] * size.y]),
                    view.unproject([b[0] * size.x, b[1] * size.y]),
                ) {
                    *from = to_lonlat(a);
                    *to = to_lonlat(b);
                    *screen = None;
                }
            }
            _ => {}
        }
        return;
    }
    if let Layer::Callout {
        pos, screen_anchor, ..
    }
    | Layer::Marker {
        pos, screen_anchor, ..
    } = l
    {
        match (on, *screen_anchor) {
            (false, None) => {
                if let Some(p) = view.project(to_world(*pos)) {
                    *screen_anchor = Some([p[0] / size.x, p[1] / size.y]);
                }
            }
            (true, Some(p)) => {
                if let Some(w) = view.unproject([p[0] * size.x, p[1] * size.y]) {
                    *pos = to_lonlat(w);
                    *screen_anchor = None;
                }
            }
            _ => {}
        }
        return;
    }
    let (Layer::Title { pos, anchor, .. } | Layer::TextFx { pos, anchor, .. }) = l else {
        return;
    };
    match (on, *anchor) {
        (true, None) => {
            *anchor = view
                .unproject([pos[0] * size.x, pos[1] * size.y])
                .map(to_lonlat)
        }
        (false, Some(a)) => {
            if let Some(s) = view.project(to_world(a)) {
                *pos = [
                    (s[0] / size.x).clamp(0.0, 1.0),
                    (s[1] / size.y).clamp(0.0, 1.0),
                ];
            }
            *anchor = None;
        }
        _ => {}
    }
}

pub fn pin_animated_title(
    project: &mut Project,
    index: usize,
    view: &View,
    size: Vec2,
    on: bool,
    time: f32,
) {
    let Some(layer) = project.layers.get(index) else {
        return;
    };
    let mut tracks = project.meta(index).transform;
    if tracks.x.keys.is_empty() && tracks.y.keys.is_empty() {
        pin_title(&mut project.layers[index], view, size, on);
        return;
    }
    let (Layer::Title { pos: sampled, .. } | Layer::TextFx { pos: sampled, .. }) =
        tracks.evaluate(layer, time)
    else {
        pin_title(&mut project.layers[index], view, size, on);
        return;
    };
    let (Layer::Title { anchor, pos, .. } | Layer::TextFx { anchor, pos, .. }) =
        &mut project.layers[index]
    else {
        return;
    };
    match (on, *anchor) {
        (true, None) => {
            *anchor = view
                .unproject([sampled[0] * size.x, sampled[1] * size.y])
                .map(to_lonlat);
        }
        (false, Some(world)) => {
            *anchor = None;
            if let Some(screen) = view.project(to_world(world)) {
                let target = [
                    (screen[0] / size.x).clamp(0.0, 1.0),
                    (screen[1] / size.y).clamp(0.0, 1.0),
                ];
                *pos = target;
                for (axis, track) in [&mut tracks.x, &mut tracks.y].into_iter().enumerate() {
                    let delta = target[axis] - sampled[axis];
                    for key in &mut track.keys {
                        key.value = (key.value + delta).clamp(0.0, 1.0);
                    }
                    if (track.sample(time, pos[axis]) - target[axis]).abs() > 1e-5 {
                        track.edit(time, target[axis], &mut pos[axis]);
                    }
                }
                if project.meta(index).transform != tracks {
                    project.meta_mut(index).transform = tracks;
                }
            }
        }
        _ => {}
    }
}

fn paint_title(
    painter: &Painter,
    view: &View,
    rect: Rect,
    t: f32,
    layer: &Layer,
    timing: Option<&crate::timing::ClipTiming>,
) -> Option<Rect> {
    Some(compose_title(painter, view, rect, t, layer, timing, true)?.0)
}

pub(crate) fn title_warp_plane(
    painter: &Painter,
    view: &View,
    rect: Rect,
    t: f32,
    layer: &Layer,
    timing: Option<&crate::timing::ClipTiming>,
) -> Option<crate::textfx_warp::Plane> {
    Some(compose_title(painter, view, rect, t, layer, timing, false)?.1)
}

fn compose_title(
    painter: &Painter,
    view: &View,
    rect: Rect,
    t: f32,
    layer: &Layer,
    timing: Option<&crate::timing::ClipTiming>,
    draw: bool,
) -> Option<(Rect, crate::textfx_warp::Plane)> {
    let Layer::Title {
        anchor,
        origin_top_left,
        text,
        pos,
        size,
        start,
        end,
        width,
        font,
        color,
        outline,
        outline_color,
        background,
        align,
        anim,
        text_style,
        rotation,
        case,
        count,
        warp,
        gradient,
        lighting,
        ..
    } = layer
    else {
        return None;
    };
    let st = TextStyle {
        align: *align,
        ..text_style.clone()
    };
    if t < *start || t > *end {
        return None;
    }
    let s = rect.height() / 1080.0;
    let sample = timing.map(|timing| timing.sample(*start, *end, t, 1.));
    let e = sample.as_ref().map_or_else(
        || ((t - start) / TEXT_IN).clamp(0.0, 1.0),
        |sample| sample.intro,
    );
    let ease_out = 1.0 - (1.0 - e).powi(3);
    let (k, fade, offset) = match anim {
        TextAnim::None | TextAnim::Typewriter | TextAnim::WaterFill => (1.0, 1.0, Vec2::ZERO),
        TextAnim::Fade => (1.0, e, Vec2::ZERO),
        TextAnim::Rise => (1.0, e, vec2(0.0, (1.0 - ease_out) * 30.0)),
        TextAnim::Pop => (0.6 + 0.4 * out_back(e), (e * 3.0).min(1.0), Vec2::ZERO),
        TextAnim::Slide => (
            1.0,
            (e * 4.0).min(1.0),
            vec2(-112.0 * (1.0 - ease_out), 0.0),
        ),
    };
    let exit = sample
        .as_ref()
        .map_or_else(|| ((end - t) / FADE).clamp(0.0, 1.0), |sample| sample.alpha);
    let fade = fade.min(exit);
    let format_case = |value: &str| {
        if *case == TextCase::Title {
            value
                .split('\n')
                .map(|line| case.apply(line))
                .collect::<Vec<_>>()
                .join("\n")
        } else {
            case.apply(value)
        }
    };
    let numbered = |value: String| match text.split_once('\n') {
        Some((_, caption)) => format!("{value}\n{}", format_case(caption)),
        None => value,
    };
    let content = count.as_ref().map_or_else(
        || format_case(text),
        |counter| numbered(counter.sample(t - start)),
    );
    let typed;
    let shown = if *anim == TextAnim::Typewriter {
        let n = content.chars().count();
        let dur = (n as f32 * 0.05).clamp(0.3, 3.0);
        let progress = sample.as_ref().map_or_else(
            || ((t - start) / dur).clamp(0.0, 1.0),
            |sample| sample.intro,
        );
        typed = content
            .chars()
            .take((progress * n as f32).ceil() as usize)
            .collect::<String>();
        &typed
    } else {
        &content
    };
    let box_w = width * rect.width() * k;
    let wrap = if *width > 0.0 { box_w } else { f32::INFINITY };
    let px = size * s * k;
    let lay = |txt: &str| styled(painter, txt, px, rgba(*color, fade), wrap, &st, font, s);
    let (galley, fake_bold) = lay(shown);
    // pinned boxes sit on their map point (hidden when it is behind the globe)
    let at = match anchor {
        Some(a) => Pos2::from(view.project(to_world(*a))?) + rect.min.to_vec2(),
        None => rect.min + vec2(pos[0] * rect.width(), pos[1] * rect.height()),
    };
    // The authored text sets the full composition plane, even during a typewriter reveal.
    let full = if *anim == TextAnim::Typewriter {
        lay(&content).0.size()
    } else {
        galley.size()
    };
    let bw = if *width > 0.0 { box_w } else { galley.size().x };
    let dimensions = vec2(bw, full.y);
    let origin_offset = if *origin_top_left {
        dimensions * 0.5
    } else {
        Vec2::ZERO
    };
    let c = at + offset * s + origin_offset;
    let b = Rect::from_center_size(c, dimensions);
    let pad = 12.0 * s * k;
    let bounds = b.expand(pad);
    let rot = egui::emath::Rot2::from_angle(rotation.to_radians());
    let extra = (*outline * s * k).max(px * 0.052).max(pad)
        + 1.
        + lighting
            .as_ref()
            .map_or(0., |lighting| lighting.margin() * s);
    let projection = warp
        .as_ref()
        .filter(|warp| warp.corners != crate::warp::UNIT)
        .and_then(crate::warp::Warp::projection);
    let mut plane_size = vec2(if *width > 0. { box_w } else { full.x }, full.y);
    if let Some(counter) = count
        && (projection.is_some() || gradient.is_some() || !draw)
    {
        for progress in [0., 1.] {
            plane_size = plane_size.max(lay(&numbered(counter.at(progress))).0.size());
        }
    }
    let plane = crate::textfx_warp::Plane::new(c, rot, plane_size * 0.5 + Vec2::splat(extra));
    if !draw {
        return Some((bounds, plane));
    }
    let first = painter.add(Shape::Noop);
    if background[3] > 0 {
        painter.rect_filled(b.expand(pad), 8.0 * s * k, rgba(*background, fade));
    }
    let water = (*anim == TextAnim::WaterFill && e < 1.).then(|| painter.add(Shape::Noop));
    let behind = lighting
        .as_ref()
        .filter(|lighting| lighting.active())
        .map(|lighting| (lighting, painter.add(Shape::Noop)));
    // galley x = 0 is the left edge, centre or right edge of the lines, by alignment
    let origin = pos2(
        match align {
            TextAlign::Left => b.left(),
            TextAlign::Center => b.center().x,
            TextAlign::Right => b.right(),
        },
        b.top(),
    );
    if *outline > 0.0 {
        let r = outline * s * k;
        for i in 0..16 {
            let off = Vec2::angled(i as f32 / 16.0 * std::f32::consts::TAU) * r;
            draw_styled(
                painter,
                origin + off,
                galley.clone(),
                fake_bold,
                px,
                Some(rgba(*outline_color, fade)),
            );
        }
    } else if !lighting
        .as_ref()
        .is_some_and(|lighting| lighting.replaces_default_shadow())
    {
        draw_styled(
            painter,
            origin + Vec2::splat(px * 0.05),
            galley.clone(),
            fake_bold,
            px,
            Some(Color32::BLACK.gamma_multiply(0.6 * fade * color[3] as f32 / 255.0)),
        );
    }
    let fill = gradient
        .as_ref()
        .and_then(|gradient| gradient.frame(c, egui::emath::Rot2::IDENTITY, plane_size));
    let glyphs = (fill.is_some() || behind.is_some()).then(|| painter.add(Shape::Noop));
    draw_styled(painter, origin, galley, fake_bold, px, None);
    if let Some(glyphs) = glyphs {
        if let Some(fill) = fill {
            fill.paint(painter, glyphs);
        }
        if let Some((lighting, behind)) = behind {
            lighting.paint(painter, glyphs, behind, egui::emath::Rot2::IDENTITY, s);
        }
    }
    if let Some(water) = water {
        let wet = title_water_fill(
            painter,
            water,
            Rect::from_center_size(c, plane_size).expand(extra),
            e,
        );
        if background[3] == 0 {
            if !wet.is_positive() {
                return None;
            }
            return if let Some(projection) = projection {
                Some((
                    plane.paint(painter, first, &projection, egui::emath::Rot2::IDENTITY),
                    plane,
                ))
            } else {
                Some((transform_box(painter, first, wet, c, 1., *rotation), plane))
            };
        }
    }
    if let Some(projection) = projection {
        let visible = plane.paint(painter, first, &projection, egui::emath::Rot2::IDENTITY);
        Some((
            plane
                .hit_bounds(&projection, bounds.size() * 0.5)
                .union(visible),
            plane,
        ))
    } else {
        Some((
            transform_box(painter, first, bounds, c, 1., *rotation),
            plane,
        ))
    }
}

/// Clip the existing glyph, outline and lighting meshes to the rising wave.
fn title_water_fill(
    painter: &Painter,
    first: egui::layers::ShapeIdx,
    bounds: Rect,
    progress: f32,
) -> Rect {
    use crate::surface_clip::{ClipSet, MAX_VERTICES};
    let mut visible = Rect::NOTHING;
    let clip = (progress > 0. && bounds.is_finite() && bounds.is_positive())
        .then(|| {
            const SLICES: usize = 24;
            let height = bounds.height();
            let rise = bounds.bottom() - height * progress;
            let amplitude = height * 0.08 * (std::f32::consts::PI * progress).sin();
            let crest = |i: usize| {
                let x = i as f32 / SLICES as f32;
                let phase = std::f32::consts::TAU * (1.5 * x - progress);
                pos2(
                    bounds.left() + x * bounds.width(),
                    rise + amplitude * phase.sin(),
                )
            };
            (0..SLICES)
                .map(|i| {
                    let left = crest(i);
                    let right = crest(i + 1);
                    vec![
                        left,
                        right,
                        pos2(right.x, bounds.bottom()),
                        pos2(left.x, bounds.bottom()),
                    ]
                })
                .collect()
        })
        .and_then(ClipSet::new);
    map_composition_meshes(painter, first, false, |mesh| {
        let clipped = clip
            .as_ref()
            .and_then(|clip| clip.clip_map(&mesh, MAX_VERTICES, |_, _| {}))
            .unwrap_or_else(|| Mesh::with_texture(mesh.texture_id));
        if !clipped.indices.is_empty() {
            visible |= clipped.calc_bounds();
        }
        clipped
    });
    visible
}

/// Transform one composition and its editor bounds together, leaving legacy identity shapes intact.
pub(crate) fn transform_box(
    painter: &Painter,
    first: egui::layers::ShapeIdx,
    bounds: Rect,
    center: Pos2,
    scale: f32,
    rotation: f32,
) -> Rect {
    if scale.is_finite()
        && scale > 0.0
        && rotation.is_finite()
        && ((scale - 1.0).abs() > 0.00001 || rotation.abs() > 0.00001)
    {
        let rot = egui::emath::Rot2::from_angle(rotation.to_radians());
        map_shapes(
            painter,
            first,
            center,
            rot * Vec2::X * scale,
            rot * Vec2::Y * scale,
            true,
        );
        let mut turned = Rect::NOTHING;
        for p in [
            bounds.left_top(),
            bounds.right_top(),
            bounds.right_bottom(),
            bounds.left_bottom(),
        ] {
            turned.extend_with(center + rot * (p - center) * scale);
        }
        turned
    } else {
        bounds
    }
}

pub(crate) fn route_exit_appearance(
    color: [u8; 4],
    mut alpha: f32,
    exit: RouteExit,
    exit_p: f32,
) -> ([u8; 4], f32) {
    let mut tint = color;
    match exit {
        RouteExit::Fade => alpha *= 1.0 - exit_p,
        RouteExit::FlashOut => {
            let flash = (exit_p / FLASH).min(1.0);
            let up = |c: u8| (c as f32 + (255.0 - c as f32) * flash) as u8;
            tint = [up(color[0]), up(color[1]), up(color[2]), color[3]];
            alpha *= 1.0 - ((exit_p - FLASH) / (1.0 - FLASH)).clamp(0.0, 1.0);
        }
        _ => {}
    }
    (tint, alpha)
}

fn paint_route(
    painter: &Painter,
    view: &View,
    rect: Rect,
    t: f32,
    tex: &mut TileTextures,
    layer: &Layer,
) {
    let Layer::Route {
        points,
        flight,
        icon,
        color,
        width,
        dashed,
        effect,
        effect_dur,
        exit,
        exit_dur,
        glow,
        start,
        end,
        curve,
        start_cap,
        end_cap,
        cap_size,
        screen,
        scale,
        rotation,
        line: kind,
    } = layer
    else {
        return;
    };
    let Some(full) = route_base_points(view, rect, layer) else {
        return;
    };
    if full.len() < 2 {
        return;
    }
    let center = Rect::from_points(&full).center();
    let first = painter.add(Shape::Noop);
    let points = &crate::geo::smooth(points, curve);
    if t < *start || t > *end {
        return;
    }
    let s = rect.height() / 1080.0;
    let enter = progress(t, *start, start + effect_dur);
    let exit_p = if *exit == RouteExit::None {
        0.0
    } else {
        progress(t, end - exit_dur, *end)
    };
    if matches!(exit, RouteExit::Retract | RouteExit::Erase) && exit_p >= 1. {
        return;
    }
    let alpha = if *effect == RouteFx::FadeIn {
        enter
    } else {
        1.
    };
    let (tint, alpha) = route_exit_appearance(*color, alpha, *exit, exit_p);
    let enter = if *effect == RouteFx::DrawOn {
        enter
    } else {
        1.0
    };
    let pts = if screen.is_some() {
        frame_route_visible(&full, enter, *exit, exit_p)
    } else {
        visible_route(view, rect.min, points, *flight, enter, *exit, exit_p)
    };
    if pts.len() < 2 || alpha <= 0.0 {
        return;
    }
    let flow = *effect == RouteFx::Flow;
    let line = |w: f32, c: Color32| {
        let stroke = Stroke::new(w * s, c);
        if *dashed || flow {
            let off = if flow { (t - start) * 40.0 * s } else { 0.0 };
            painter.extend(Shape::dashed_line_with_offset(
                &pts,
                stroke,
                &[12.0 * s],
                &[8.0 * s],
                off,
            ));
        } else {
            painter.add(Shape::line(pts.clone(), stroke));
        }
    };
    if let Some((gc, bright)) = glow {
        for (k, a) in [(5.0, 0.15), (3.0, 0.3), (2.0, 0.5)] {
            line(width * k, rgba(*gc, bright * a * alpha));
        }
    }
    if *kind == crate::project::LineKind::Normal {
        line(*width, rgba(tint, alpha));
    } else {
        // patterned lines; flow slides their marks along the line
        let shift = if flow { (t - start) * 40.0 * s } else { 0.0 };
        // only the part in view, so a long line seen close up stays cheap; marks keep their phase
        let w = width * s;
        let view = painter.clip_rect().expand(w * 3.0 + 4.0);
        for (run, from) in crate::line_kinds::visible_runs(&pts, view) {
            painter.extend(crate::line_kinds::shapes(*kind, &run, w, rgba(tint, alpha), shift - from));
        }
    }
    // caps sit on the visible ends, so the end cap rides the drawing head and both follow an erase
    for (cap, ends) in [
        (start_cap, &pts[..]),
        (end_cap, &pts.iter().rev().copied().collect::<Vec<_>>()[..]),
    ] {
        if cap.shape == CapShape::None {
            continue;
        }
        let tip = ends[0];
        let Some(dir) = ends[1..]
            .iter()
            .map(|q| tip - *q)
            .find(|d| d.length() > 0.5)
            .map(|d| d.normalized())
        else {
            continue;
        };
        let img = if cap.shape == CapShape::Custom {
            image_texture(painter, tex, &cap.png_base64).map(|h| h.id())
        } else {
            None
        };
        paint_cap(
            painter,
            tip,
            dir,
            cap,
            cap_size * width * s,
            width * s,
            rgba(tint, alpha),
            img,
        );
    }
    if let Some(icon) = icon {
        let draw = if *effect == RouteFx::DrawOn { *effect_dur } else { 0.0 };
        let head = alpha * head_alpha(icon, *start, draw, t);
        paint_head(painter, &pts, icon, s, width * s, rgba(tint, head), tex);
    }
    transform_box(
        painter,
        first,
        Rect::from_points(&full),
        center,
        *scale,
        *rotation,
    );
}

/// Points along a quadratic curve from `a` to `b` bowed sideways by `curve` (share of the length), between
/// fractions `f0` and `f1` of the way.
pub fn arrow_curve(a: Pos2, b: Pos2, curve: f32, f0: f32, f1: f32) -> Vec<Pos2> {
    let d = b - a;
    let ctrl = a + d * 0.5 + d.rot90() * curve * 0.5;
    let n = 40;
    (0..=n)
        .map(|i| {
            let t = f0 + (f1 - f0) * i as f32 / n as f32;
            let u = 1.0 - t;
            (a.to_vec2() * u * u + ctrl.to_vec2() * 2.0 * u * t + b.to_vec2() * t * t).to_pos2()
        })
        .collect()
}

/// The arrow's ends on screen, or None when either is behind the globe.
pub fn arrow_ends(view: &View, rect: Rect, from: LonLat, to: LonLat) -> Option<(Pos2, Pos2)> {
    let p = |ll: LonLat| {
        view.project(to_world(ll))
            .map(|q| Pos2::from(q) + rect.min.to_vec2())
    };
    Some((p(from)?, p(to)?))
}

fn arrow_base_ends(layer: &Layer, view: &View, rect: Rect) -> Option<(Pos2, Pos2)> {
    let Layer::Arrow {
        from, to, screen, ..
    } = layer
    else {
        return None;
    };
    if let Some([a, b]) = screen {
        Some((
            rect.min + vec2(a[0] * rect.width(), a[1] * rect.height()),
            rect.min + vec2(b[0] * rect.width(), b[1] * rect.height()),
        ))
    } else {
        arrow_ends(view, rect, *from, *to)
    }
}
/// Endpoints after the same composition transform used by painting and editor picking.
pub(crate) fn arrow_layer_ends(layer: &Layer, view: &View, rect: Rect) -> Option<(Pos2, Pos2)> {
    let Layer::Arrow {
        scale, rotation, ..
    } = layer
    else {
        return None;
    };
    let (a, b) = arrow_base_ends(layer, view, rect)?;
    let center = a + (b - a) * 0.5;
    let rot = egui::emath::Rot2::from_angle(rotation.to_radians());
    Some((
        center + rot * (a - center) * *scale,
        center + rot * (b - center) * *scale,
    ))
}

/// Move a point on the authored arrow, at its evaluated tracking and transform pose.
/// The other displayed endpoint stays fixed even when the arrow is rotated or scaled.
pub(crate) fn move_arrow_end(
    project: &mut Project,
    index: usize,
    time: f32,
    view: &View,
    rect: Rect,
    endpoint: usize,
    position: Pos2,
) -> bool {
    if endpoint >= 2 || project.locked(index) || project.hidden(index) || !rect.is_positive() {
        return false;
    }
    let Some(layer) = crate::tracking::render_text(project, index, time, view, rect) else {
        return false;
    };
    let Layer::Arrow {
        scale,
        rotation,
        screen: tracked,
        ..
    } = layer
    else {
        return false;
    };
    let Some((a, b)) = arrow_layer_ends(&layer, view, rect) else {
        return false;
    };
    if !position.is_finite() || !scale.is_finite() || scale <= 0.0 || !rotation.is_finite() {
        return false;
    }
    let mut ends = [a, b];
    ends[endpoint] = position;
    let middle = ends[0].lerp(ends[1], 0.5);
    let inverse = egui::emath::Rot2::from_angle(-rotation.to_radians());
    let base = ends.map(|end| middle + inverse * ((end - middle) / scale));
    let Some(Layer::Arrow {
        from, to, screen, ..
    }) = project.layers.get_mut(index)
    else {
        return false;
    };
    match (screen, tracked) {
        (Some(authored), Some(tracked)) => {
            let offset = vec2(
                tracked[0][0] - authored[0][0],
                tracked[0][1] - authored[0][1],
            );
            let next = base.map(|p| {
                let q = (p - rect.min) / rect.size() - offset;
                [q.x, q.y]
            });
            if !next.iter().flatten().all(|p| p.is_finite()) {
                return false;
            }
            *authored = next;
        }
        (None, None) => {
            let [Some(a), Some(b)] = base.map(|p| {
                view.unproject((p - rect.min).into())
                    .map(crate::geo::to_lonlat)
            }) else {
                return false;
            };
            *from = a;
            *to = b;
        }
        _ => return false,
    }
    true
}

fn paint_arrow(
    painter: &Painter,
    view: &View,
    rect: Rect,
    t: f32,
    layer: &Layer,
    tex: &mut TileTextures,
) -> Option<egui::layers::ShapeIdx> {
    let Layer::Arrow {
        scale,
        rotation,
        style,
        color,
        width,
        head,
        curve,
        effect,
        effect_dur,
        taper,
        end_circles,
        ripples,
        count,
        spread,
        speed,
        shadow,
        start,
        end,
        icon,
        circles_at,
        ripples_at,
        ..
    } = layer
    else {
        return None;
    };
    if t < *start || t > *end {
        return None;
    }
    let icon = icon.as_ref();
    let (a, b) = arrow_base_ends(layer, view, rect)?;
    let first = painter.add(Shape::Noop);
    let s = rect.height() / 1080.0;
    let age = t - start;
    let fade = ((end - t) / FADE).clamp(0.0, 1.0);
    let grow = if *effect == ArrowFx::Static || *style == ArrowStyle::Stream {
        1.0
    } else {
        crate::anim::ease(
            crate::project::Ease::InOut,
            progress(t, *start, start + effect_dur),
        )
    };
    let w = width * s;
    let head_cap = LineCap {
        shape: CapShape::Arrow,
        ..LineCap::default()
    };
    let tip_dir = |pts: &[Pos2]| {
        let n = pts.len();
        (pts[n - 1] - pts[n - 2]).normalized()
    };
    // one arrow of a stream between a and b: its visible stretch and how bright it is now
    let stream_arrow = |a: Pos2, b: Pos2, i: u32| {
        let bend = curve + (crate::region::rnd(i, 1) - 0.5) * 2.0 * spread * 0.6;
        let cyc = (i as f32 / *count as f32 + age * speed * 0.5).rem_euclid(1.0);
        let k = (cyc * std::f32::consts::PI).sin();
        (arrow_curve(a, b, bend, (cyc - 0.18).max(0.0), cyc.max(0.01)), k)
    };
    // one drawing pass: the shadow runs it offset in black first
    let pass = |off: Vec2, col: Color32| {
        let a = a + off;
        let b = b + off;
        match style {
            ArrowStyle::Swoosh => {
                if grow <= 0.0 {
                    return;
                }
                let hl = 4.0 * head * w;
                let pts = arrow_curve(a, b, *curve, 0.0, grow);
                // stop the line short of the head so its square end hides inside it
                let line_pts: Vec<Pos2> = pts
                    .iter()
                    .copied()
                    .filter(|p| icon.is_some() || p.distance(*pts.last().unwrap()) > hl * 0.3)
                    .collect();
                if line_pts.len() >= 2 {
                    if *effect == ArrowFx::Flow {
                        painter.extend(Shape::dashed_line_with_offset(
                            &line_pts,
                            Stroke::new(w, col),
                            &[14.0 * s],
                            &[9.0 * s],
                            age * 40.0 * s,
                        ));
                    } else {
                        painter.add(Shape::line(line_pts, Stroke::new(w, col)));
                    }
                }
                if icon.is_none() {
                    paint_cap(
                        painter,
                        *pts.last().unwrap(),
                        tip_dir(&pts),
                        &head_cap,
                        hl,
                        w,
                        col,
                        None,
                    );
                }
            }
            ArrowStyle::Taper => {
                let pts = arrow_curve(a, b, *curve, 0.0, grow);
                for (k, seg) in pts.windows(2).enumerate() {
                    let f = grow * k as f32 / (pts.len() - 1) as f32;
                    painter.line_segment(
                        [seg[0], seg[1]],
                        Stroke::new(w * (1.0 - (1.0 - taper) * f), col),
                    );
                }
                // sized off the line width with a floor, so thin lines still get readable ends
                let r0 = w * 1.6 + 10.0 * s;
                let ring = |c: Pos2, k: f32| {
                    painter.circle_stroke(
                        c,
                        r0,
                        Stroke::new((w * 0.55).max(3.0 * s), col.gamma_multiply(k)),
                    )
                };
                let wave = |c: Pos2| {
                    for j in 0..2 {
                        let f = (age / 1.6 + j as f32 / 2.0).rem_euclid(1.0);
                        painter.circle_stroke(
                            c,
                            r0 + (50.0 * s + w * 4.0) * f,
                            Stroke::new((w * 0.35).max(2.5 * s), col.gamma_multiply(1.0 - f)),
                        );
                    }
                };
                // the end decorations wait for the line to reach B
                if *end_circles {
                    if circles_at.start() {
                        ring(a, 1.0);
                    }
                    if circles_at.end() && grow >= 1.0 {
                        ring(b, 1.0);
                    }
                }
                if *ripples {
                    if ripples_at.start() {
                        wave(a);
                    }
                    if ripples_at.end() && grow >= 1.0 {
                        wave(b);
                    }
                }
            }
            ArrowStyle::Stream => {
                let hl = 4.0 * head * w;
                for i in 0..*count {
                    let (pts, k) = stream_arrow(a, b, i);
                    let c = col.gamma_multiply(k);
                    painter.add(Shape::line(pts.clone(), Stroke::new(w * 0.8, c)));
                    // a chosen head replaces each arrowhead; it is drawn after the passes
                    if icon.is_some() {
                        continue;
                    }
                    paint_cap(
                        painter,
                        *pts.last().unwrap(),
                        tip_dir(&pts),
                        &head_cap,
                        hl,
                        w,
                        c,
                        None,
                    );
                }
            }
        }
    };
    if *shadow {
        pass(
            vec2(5.0, 10.0) * s,
            Color32::from_black_alpha((90.0 * fade * color[3] as f32 / 255.0) as u8),
        );
    }
    pass(Vec2::ZERO, rgba(*color, fade));
    if let Some(icon) = icon
        && grow > 0.0
    {
        let draw = if *effect == ArrowFx::Static { 0.0 } else { *effect_dur };
        let alpha = fade * head_alpha(icon, *start, draw, t);
        if *style == ArrowStyle::Stream {
            // every streaming arrow carries the head, fading with its arrow
            for i in 0..*count {
                let (pts, k) = stream_arrow(a, b, i);
                paint_head(painter, &pts, icon, s, w, rgba(*color, alpha * k), tex);
            }
        } else {
            let pts = arrow_curve(a, b, *curve, 0.0, grow);
            paint_head(painter, &pts, icon, s, w, rgba(*color, alpha), tex);
        }
    }
    transform_box(
        painter,
        first,
        Rect::from_two_pos(a, b),
        a + (b - a) * 0.5,
        *scale,
        *rotation,
    );
    Some(first)
}

fn paint_motion_arrow(
    p: &Painter,
    view: &View,
    rect: Rect,
    project: &Project,
    index: usize,
    time: f32,
    tex: &mut TileTextures,
) {
    let Some(layer) = crate::tracking::render_text(project, index, time, view, rect) else {
        return;
    };
    let meta = project.meta.get(index);
    let opacity = meta.map_or(1., |m| m.opacity_at(time));
    if opacity == 0. {
        return;
    }
    let mut painter = p.clone();
    painter.multiply_opacity(opacity);
    let p = &painter;
    let sample = meta.map_or_else(Default::default, |m| {
        m.motion.for_layer(&layer, project.duration, time)
    });
    if sample == crate::motion::Sample::default() {
        let _ = paint_arrow(p, view, rect, time, &layer, tex);
        return;
    }
    let capture = tex.arrow_picking.then(|| p.add(Shape::Noop));
    let hit = sample.paint(p, rect, None, None, |p| {
        let start = paint_arrow(p, view, rect, time, &layer, tex)?;
        let bounds = p.ctx().graphics_mut(|graphics| {
            graphics
                .entry(p.layer_id())
                .all_entries()
                .skip(start.0 + 1)
                .map(|c| c.transform_after_tessellation * c.shape.visual_bounding_rect())
                .filter(|r| r.is_finite() && r.is_positive())
                .fold(Rect::NOTHING, Rect::union)
        });
        bounds.is_positive().then_some(bounds)
    });
    if hit.failed {
        tex.render_error = Some("Arrow motion exceeded its geometry budget".into());
        return;
    }
    if let Some((first, meta)) = capture.zip(meta) {
        tex.arrow_hits.insert(
            meta.id,
            crate::motion::arrow_hit::ArrowHit::capture(p, first, hit.bounds),
        );
    }
}

/// A line-end shape at `tip`, pointing along `dir` (unit, away from the line), `len` px long, for a line
/// `w` px wide. Custom caps draw `img` (nothing until it loads).
#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_cap(
    painter: &Painter,
    tip: Pos2,
    dir: Vec2,
    cap: &LineCap,
    len: f32,
    w: f32,
    col: Color32,
    img: Option<TextureId>,
) {
    let n = dir.rot90();
    let at = |along: f32, side: f32| tip + dir * (along * len) + n * (side * len);
    let fill = |pts: Vec<Pos2>| painter.add(Shape::convex_polygon(pts, col, Stroke::NONE));
    match cap.shape {
        CapShape::None => {}
        // filled heads reach past the line end so its square end hides inside them
        CapShape::Arrow => {
            let (head, l, notch, r) = (at(0.6, 0.0), at(-0.4, 0.5), at(-0.15, 0.0), at(-0.4, -0.5));
            fill(vec![head, l, notch]);
            fill(vec![head, notch, r]);
        }
        CapShape::OpenArrow => {
            painter.add(Shape::line(
                vec![at(-0.7, 0.45), at(0.0, 0.0), at(-0.7, -0.45)],
                Stroke::new(w, col),
            ));
        }
        CapShape::Triangle => {
            fill(vec![at(0.6, 0.0), at(-0.4, 0.45), at(-0.4, -0.45)]);
        }
        CapShape::Square => {
            fill(vec![
                at(0.3, 0.3),
                at(0.3, -0.3),
                at(-0.3, -0.3),
                at(-0.3, 0.3),
            ]);
        }
        CapShape::Circle => {
            painter.circle_filled(tip, 0.35 * len, col);
        }
        CapShape::Diamond => {
            fill(vec![
                at(0.45, 0.0),
                at(0.0, 0.3),
                at(-0.45, 0.0),
                at(0.0, -0.3),
            ]);
        }
        CapShape::Bar => {
            painter.line_segment([at(0.0, 0.45), at(0.0, -0.45)], Stroke::new(w, col));
        }
        CapShape::Custom => {
            let Some(id) = img else { return };
            let tint = if cap.tint {
                col
            } else {
                Color32::WHITE.gamma_multiply(col.a() as f32 / 255.0)
            };
            let mut m = Mesh::with_texture(id);
            m.add_rect_with_uv(
                Rect::from_center_size(tip, Vec2::splat(len)),
                Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
                tint,
            );
            m.rotate(egui::emath::Rot2::from_angle(dir.angle()), tip);
            painter.add(Shape::mesh(m));
        }
    }
}

/// Screen angle (radians, y down, 0 = east) each Phosphor glyph points at when unrotated; subtracted so
/// "rotate with path" aims it along the heading. Checked by rendering the font: the plane points north,
/// the car, motorbike and walker face east.
fn native_angle(kind: &IconKind) -> f32 {
    if matches!(kind, IconKind::Plane) {
        -std::f32::consts::FRAC_PI_2
    } else {
        0.0
    }
}

/// Rotation to give a built-in glyph for a path heading. Side-view glyphs are flipped by pi when that would
/// leave them upside down (they may face backwards instead; roadmap: mirrored art). The plane is top-view
/// and rotates freely.
fn glyph_rotation(kind: &IconKind, heading: f32) -> f32 {
    use std::f32::consts::{PI, TAU};
    // front views (bus, metro, boat, train) look wrong tipped over, so they stay upright
    if matches!(
        kind,
        IconKind::Bus | IconKind::Metro | IconKind::Ship | IconKind::Train
    ) {
        return 0.0;
    }
    let a = (heading - native_angle(kind) + PI).rem_euclid(TAU) - PI;
    if matches!(kind, IconKind::Plane) || a.abs() <= PI / 2.0 {
        a
    } else {
        (a + TAU).rem_euclid(TAU) - PI
    }
}

/// GPU texture for a base64 PNG (custom icons, pop-up photos), cached by content hash.
fn image_texture(
    painter: &Painter,
    tex: &mut TileTextures,
    png_base64: &str,
) -> Option<TextureHandle> {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    png_base64.hash(&mut h);
    tex.media_images
        .get_or_load(painter, MediaKind::Image, h.finish(), || {
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(png_base64)
                .ok()?;
            crate::import::decode_embedded(&bytes)
        })
}

fn paint_region_media(
    painter: &Painter,
    tex: &mut TileTextures,
    frame: Rect,
    region: &crate::project::Region,
    time: f32,
    bounds: impl FnOnce() -> Option<Rect>,
) {
    if !crate::region_media::visible(region, time) {
        return;
    }
    let photo = crate::region_media::side_photo(region);
    let video = crate::region_media::active_video(region, time);
    let Some(layout) = photo.or_else(|| video.map(|card| &card.layout)) else {
        return;
    };
    if layout.opacity <= 0. {
        return;
    }
    let Some(bounds) = bounds() else { return };
    let texture = if let Some(card) = video {
        let Some((key, pixels)) = tex.video.frame(
            &card.video.path,
            card.source_time(region.start, time),
            false,
            None,
        ) else {
            return;
        };
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        ("region-video", key).hash(&mut hasher);
        tex.media_images
            .get_or_load(painter, MediaKind::Video, hasher.finish(), || {
                Some((*pixels).clone())
            })
    } else {
        image_texture(painter, tex, &region.image)
    };
    let Some(texture) = texture else { return };
    let size = texture.size_vec2();
    let Some(rect) = layout.rect(frame, bounds, size.y / size.x) else {
        return;
    };
    let exit = if region.exit == crate::project::ExitFx::None {
        0.
    } else {
        crate::region::phase(region, time).exit
    };
    let alpha = layout.opacity * (1. - exit);
    painter.image(
        texture.id(),
        rect,
        Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
        white(alpha),
    );
}

fn history_photo(
    p: &Painter,
    tex: &mut TileTextures,
    history: &crate::templates::history::History,
    start: f32,
    time: f32,
) -> crate::callout::Photo {
    use base64::Engine as _;
    use std::hash::{Hash, Hasher};
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    "history-sepia".hash(&mut hash);
    let mut frame = None;
    if let Some(time) = history.video_time(start, time) {
        let video = history.active_video()?;
        let (key, image) = tex.video.frame(&video.path, time, false, None)?;
        key.hash(&mut hash);
        frame = Some(image);
    } else {
        history.photo.as_ref()?.hash(&mut hash);
    }
    let key = hash.finish();
    let texture = tex
        .media_images
        .get_or_load(p, MediaKind::History, key, || {
            let mut image = if let Some(frame) = frame {
                (*frame).clone()
            } else {
                let bytes = base64::engine::general_purpose::STANDARD
                    .decode(history.photo.as_ref()?.as_bytes())
                    .ok()?;
                crate::import::decode_embedded(&bytes)?
            };
            for pixel in image.pixels_mut() {
                let [r, g, b, _] = pixel.0;
                let y = 0.213 * f32::from(r) + 0.715 * f32::from(g) + 0.072 * f32::from(b);
                pixel[0] = (y * 1.03 + 23.).min(255.) as u8;
                pixel[1] = (y * 0.89 + 15.).min(255.) as u8;
                pixel[2] = (y * 0.70 + 9.).min(255.) as u8;
            }
            Some(image)
        })?;
    Some((texture.id(), texture.size_vec2()))
}

fn media_texture(
    painter: &Painter,
    tex: &mut TileTextures,
    source: &str,
    style: &crate::media::MediaStyle,
) -> Option<TextureHandle> {
    if style.crop == [0.0, 0.0, 1.0, 1.0]
        && style.key.is_none()
        && style.mask.len() < 3
        && style.person_matte.is_none()
    {
        return image_texture(painter, tex, source);
    }
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    source.hash(&mut hash);
    style.person_matte.hash(&mut hash);
    serde_json::to_vec(&(
        &style.crop,
        &style.key,
        &style.mask,
        style.invert,
        style.feather,
    ))
    .ok()?
    .hash(&mut hash);
    let key = hash.finish();
    tex.media_images
        .get_or_load(painter, MediaKind::Overlay, key, || {
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(source)
                .ok()?;
            let image = crate::import::decode_embedded(&bytes)?;
            Some(crate::media::prepare(image, style))
        })
}

/// Full displayed quad for picking and editor grips; animation uses the same placement.
pub(crate) fn overlay_quad(view: &View, rect: Rect, layer: &Layer) -> Option<[Pos2; 4]> {
    let Layer::Overlay {
        media,
        center,
        width_km,
        aspect,
        rotation,
        ..
    } = layer
    else {
        return None;
    };
    if media.screen {
        let aspect = aspect * (media.crop[3] - media.crop[1]) / (media.crop[2] - media.crop[0]);
        return Some(media.screen_geometry(rect, *rotation, 1.0, aspect).0);
    }
    let aspect = aspect * (media.crop[3] - media.crop[1]) / (media.crop[2] - media.crop[0]);
    let [tl, tr, _, bl] = overlay_corners(*center, *width_km, aspect, *rotation);
    let corners = media.warp.corners.map(|p| {
        [
            tl[0] + (tr[0] - tl[0]) * p[0] as f64 + (bl[0] - tl[0]) * p[1] as f64,
            tl[1] + (tr[1] - tl[1]) * p[0] as f64 + (bl[1] - tl[1]) * p[1] as f64,
        ]
    });
    let projected: Vec<_> = view
        .project_connected(&corners, Some(tl[0]))
        .into_iter()
        .map(|p| p.map(|p| Pos2::from(p) + rect.min.to_vec2()))
        .collect::<Option<_>>()?;
    projected.try_into().ok()
}

/// Source-space mask point after crop on the warped media surface.
pub(crate) fn media_point(view: &View, rect: Rect, layer: &Layer, uv: [f32; 2]) -> Option<Pos2> {
    let Layer::Overlay {
        media,
        aspect,
        rotation,
        center,
        width_km,
        ..
    } = layer
    else {
        return None;
    };
    let aspect = aspect * (media.crop[3] - media.crop[1]) / (media.crop[2] - media.crop[0]);
    if media.screen {
        let (quad, range) = media.screen_geometry(rect, *rotation, 1.0, aspect);
        let transform = crate::warp::Projection::new(quad.map(|p| [p.x as f64, p.y as f64]))?;
        let p = transform.project([
            ((uv[0] - range.left()) / range.width()) as f64,
            ((uv[1] - range.top()) / range.height()) as f64,
        ])?;
        Some(pos2(p[0] as f32, p[1] as f32))
    } else {
        let uv = media.warp.project(uv)?;
        let [tl, tr, _, bl] = overlay_corners(*center, *width_km, aspect, *rotation);
        let world = [
            tl[0] + (tr[0] - tl[0]) * uv[0] as f64 + (bl[0] - tl[0]) * uv[1] as f64,
            tl[1] + (tr[1] - tl[1]) * uv[0] as f64 + (bl[1] - tl[1]) * uv[1] as f64,
        ];
        view.project_connected(&[world], Some(tl[0]))
            .into_iter()
            .next()
            .flatten()
            .map(|p| Pos2::from(p) + rect.min.to_vec2())
    }
}
/// Pointer coordinates in the original fitted image plane, before perspective warp.
pub(crate) fn media_plane_uv(
    view: &View,
    rect: Rect,
    layer: &Layer,
    point: Pos2,
) -> Option<[f32; 2]> {
    let Layer::Overlay {
        media,
        aspect,
        rotation,
        center,
        width_km,
        ..
    } = layer
    else {
        return None;
    };
    let aspect = aspect * (media.crop[3] - media.crop[1]) / (media.crop[2] - media.crop[0]);
    let solve = |point: [f64; 2], tl: [f64; 2], tr: [f64; 2], bl: [f64; 2]| {
        let (x, y) = (
            [tr[0] - tl[0], tr[1] - tl[1]],
            [bl[0] - tl[0], bl[1] - tl[1]],
        );
        let delta = [point[0] - tl[0], point[1] - tl[1]];
        let det = x[0] * y[1] - x[1] * y[0];
        if det.abs() < 1e-18 {
            return None;
        }
        Some([
            ((delta[0] * y[1] - delta[1] * y[0]) / det) as f32,
            ((x[0] * delta[1] - x[1] * delta[0]) / det) as f32,
        ])
    };
    if media.screen {
        let ([tl, tr, _, bl], _) = media.screen_base_geometry(rect, *rotation, 1.0, aspect);
        let xy = |p: Pos2| [p.x as f64, p.y as f64];
        solve(xy(point), xy(tl), xy(tr), xy(bl))
    } else {
        let [tl, tr, _, bl] = overlay_corners(*center, *width_km, aspect, *rotation);
        let mut world = view.unproject((point - rect.min).into())?;
        world[0] += (to_world(*center)[0] - world[0]).round();
        solve(world, tl, tr, bl)
    }
}
/// Inverse warped placement for mask editing and tracking anchors.
pub(crate) fn media_uv_at(view: &View, rect: Rect, layer: &Layer, point: Pos2) -> Option<[f32; 2]> {
    let Layer::Overlay {
        media,
        aspect,
        rotation,
        ..
    } = layer
    else {
        return None;
    };
    if media.screen {
        let aspect = aspect * (media.crop[3] - media.crop[1]) / (media.crop[2] - media.crop[0]);
        let (quad, range) = media.screen_geometry(rect, *rotation, 1.0, aspect);
        let transform = crate::warp::Projection::new(quad.map(|p| [p.x as f64, p.y as f64]))?;
        let uv = transform.inverse([point.x as f64, point.y as f64])?;
        Some([
            range.left() + uv[0] as f32 * range.width(),
            range.top() + uv[1] as f32 * range.height(),
        ])
    } else {
        media
            .warp
            .inverse(media_plane_uv(view, rect, layer, point)?)
    }
}

/// (card fill, title, caption, corner radius, extra bottom padding) at 1080p.
fn card_look(theme: CardTheme) -> (Color32, Color32, Color32, f32, f32) {
    let rgb = Color32::from_rgb;
    match theme {
        CardTheme::Light => (
            Color32::WHITE,
            rgb(0x18, 0x18, 0x1b),
            rgb(0x52, 0x52, 0x5b),
            10.0,
            0.0,
        ),
        CardTheme::Dark => (
            rgb(0x18, 0x18, 0x1b),
            rgb(0xfa, 0xfa, 0xfa),
            rgb(0xa1, 0xa1, 0xaa),
            10.0,
            0.0,
        ),
        CardTheme::Glass => (
            Color32::from_black_alpha(150),
            Color32::WHITE,
            rgb(0xd4, 0xd4, 0xd8),
            14.0,
            0.0,
        ),
        CardTheme::Polaroid => (
            rgb(0xfb, 0xfb, 0xf8),
            rgb(0x27, 0x27, 0x2a),
            rgb(0x52, 0x52, 0x5b),
            2.0,
            22.0,
        ),
    }
}

/// Pin badge plus, unless collapsed, a photo card above it. The card enters with `anim` and fades out
/// at the end. Returns the click areas: pin centre, pin radius, card.
/// Closed outline in a line style; nothing when the stroke has no width.
pub(crate) fn outline(
    painter: &Painter,
    mut pts: Vec<Pos2>,
    stroke: Stroke,
    style: LineStyle,
    s: f32,
) {
    if stroke.width <= 0.0 || pts.len() < 2 {
        return;
    }
    match style {
        LineStyle::Solid => {
            painter.add(Shape::closed_line(pts, stroke));
        }
        LineStyle::Dashed => {
            pts.push(pts[0]);
            painter.extend(Shape::dashed_line(
                &pts,
                stroke,
                (stroke.width * 3.0).max(5.0 * s),
                (stroke.width * 2.0).max(3.0 * s),
            ));
        }
        LineStyle::Dotted => {
            pts.push(pts[0]);
            painter.extend(Shape::dotted_line(
                &pts,
                stroke.color,
                (stroke.width * 2.5).max(4.0 * s),
                stroke.width / 2.0 + 0.5,
            ));
        }
    }
}

/// How the ground at `pos` maps to the screen: its screen point, and where one flat-map px east and one
/// px south land. In a flat, north-up view both are unit axes; tilt and rotation skew and shrink them.
pub(crate) fn ground_frame(view: &View, rect: Rect, pos: LonLat) -> Option<(Pos2, Vec2, Vec2)> {
    let c = to_world(pos);
    let px_per_world = view.pixels_per_world();
    let d = 4.0 / px_per_world; // a few px, small enough to stay local
    let at = |w: [f64; 2]| view.project(w).map(|p| Pos2::from(p) + rect.min.to_vec2());
    let (o, e, n) = (at(c)?, at([c[0] + d, c[1]])?, at([c[0], c[1] + d])?);
    Some((o, (e - o) / 4.0, (n - o) / 4.0))
}

/// Lays the shapes drawn since `from` flat on the ground: each is turned into triangles and its points are
/// mapped through the ground's local frame at `at`, so it tilts, turns and foreshortens with the map.
fn lay_flat(painter: &Painter, from: egui::layers::ShapeIdx, at: Pos2, jx: Vec2, jy: Vec2) {
    map_shapes(painter, from, at, jx, jy, false);
}

pub(crate) fn map_shapes(
    painter: &Painter,
    from: egui::layers::ShapeIdx,
    at: Pos2,
    jx: Vec2,
    jy: Vec2,
    clip_local: bool,
) {
    map_composition_meshes(painter, from, clip_local, |mut mesh| {
        for vertex in &mut mesh.vertices {
            let d = vertex.pos - at;
            vertex.pos = at + jx * d.x + jy * d.y;
        }
        mesh
    });
}

pub(crate) fn map_composition_meshes(
    painter: &Painter,
    from: egui::layers::ShapeIdx,
    clip_local: bool,
    mut map: impl FnMut(Mesh) -> Mesh,
) {
    let ctx = painter.ctx();
    let (ppp, opts) = (ctx.pixels_per_point(), ctx.tessellation_options(|o| *o));
    let font_size = ctx.fonts(|f| f.font_image_size());
    ctx.graphics_mut(|g| {
        let list = g.entry(painter.layer_id());
        let end = list.next_idx();
        let mut tess = egui::epaint::Tessellator::new(ppp, opts, font_size, vec![]);
        for i in from.0..end.0 {
            list.mutate_shape(egui::layers::ShapeIdx(i), |cs| {
                let mut mesh = match std::mem::replace(&mut cs.shape, Shape::Noop) {
                    Shape::Noop => return,
                    Shape::Mesh(m) => std::sync::Arc::unwrap_or_clone(m),
                    other => {
                        let mut m = Mesh::default();
                        tess.tessellate_shape(other, &mut m);
                        m
                    }
                };
                if clip_local && cs.clip_rect != painter.clip_rect() {
                    mesh = clip_composition_mesh(&mesh, cs.clip_rect);
                    cs.clip_rect = painter.clip_rect();
                }
                cs.shape = Shape::mesh(map(mesh));
            });
        }
    });
}

/// Clip local reveal triangles before mapping, interpolating UVs and premultiplied colors.
pub(crate) fn clip_composition_mesh(mesh: &Mesh, clip: Rect) -> Mesh {
    let mut result = Mesh::with_texture(mesh.texture_id);
    for triangle in mesh.indices.as_chunks::<3>().0 {
        let mut polygon = triangle
            .iter()
            .map(|i| mesh.vertices[*i as usize])
            .collect::<Vec<_>>();
        for edge in 0..4 {
            let distance = |v: &Vertex| match edge {
                0 => v.pos.x - clip.left(),
                1 => clip.right() - v.pos.x,
                2 => v.pos.y - clip.top(),
                _ => clip.bottom() - v.pos.y,
            };
            let mut output = Vec::new();
            if let Some(mut previous) = polygon.last().copied() {
                for current in polygon {
                    let a = distance(&previous);
                    let b = distance(&current);
                    if (a >= 0.0) != (b >= 0.0) {
                        let t = a / (a - b);
                        output.push(crate::surface_clip::interpolate(previous, current, t));
                    }
                    if b >= 0.0 {
                        output.push(current);
                    }
                    previous = current;
                }
            }
            polygon = output;
        }
        if polygon.len() >= 3 {
            let base = result.vertices.len() as u32;
            for i in 1..polygon.len() - 1 {
                result
                    .indices
                    .extend_from_slice(&[base, base + i as u32, base + i as u32 + 1]);
            }
            result.vertices.extend(polygon);
        }
    }
    result
}

/// Marker entrance, seconds.
pub(crate) const MARKER_IN: f32 = 0.5;

/// Scale, fade and drop (0..1 of the fall height, upward) for a marker `since` seconds after it appears.
pub(crate) fn marker_motion(anim: MarkerAnim, since: f32) -> (f32, f32, f32) {
    if since < 0.0 {
        return (0.0, 0.0, 0.0);
    }
    let e = (since / MARKER_IN).clamp(0.0, 1.0);
    let ease_out = 1.0 - (1.0 - e).powi(3);
    match anim {
        MarkerAnim::None | MarkerAnim::Pulse => (1.0, 1.0, 0.0),
        MarkerAnim::Fade => (1.0, e, 0.0),
        MarkerAnim::Pop => (0.4 + 0.6 * out_back(e), (e * 3.0).min(1.0), 0.0),
        MarkerAnim::Drop => (1.0, (e * 4.0).min(1.0), 1.0 - out_bounce(e)),
        MarkerAnim::Grow => (ease_out, 1.0, 0.0),
    }
}

/// Ease-out with bounces at the end (easings.net easeOutBounce).
fn out_bounce(x: f32) -> f32 {
    let (n, d) = (7.5625, 2.75);
    if x < 1.0 / d {
        n * x * x
    } else if x < 2.0 / d {
        let x = x - 1.5 / d;
        n * x * x + 0.75
    } else if x < 2.5 / d {
        let x = x - 2.25 / d;
        n * x * x + 0.9375
    } else {
        let x = x - 2.625 / d;
        n * x * x + 0.984375
    }
}

/// Marker radius at 1080p: a plain dot is smaller than an icon badge; `size` is the badge or image size.
fn marker_radius(icon: &str, custom: &str, size: f32) -> f32 {
    if icon.is_empty() && custom.is_empty() {
        size * 8.0 / 30.0
    } else {
        size / 2.0
    }
}

/// World-space corners (top-left, top-right, bottom-right, bottom-left) of an overlay image. One world unit is
/// the Earth's circumference, shrunk by cos(latitude) across, as Web Mercator is.
pub(crate) fn overlay_corners(
    center: LonLat,
    width_km: f32,
    aspect: f32,
    rotation_deg: f32,
) -> [[f64; 2]; 4] {
    let c = to_world(center);
    let w = width_km as f64 / (40_075.017 * center[1].to_radians().cos().max(0.01));
    let (hw, hh) = (w / 2.0, w * aspect as f64 / 2.0);
    let (sin, cos) = (rotation_deg as f64).to_radians().sin_cos();
    [(-hw, -hh), (hw, -hh), (hw, hh), (-hw, hh)]
        .map(|(x, y)| [c[0] + x * cos - y * sin, c[1] + x * sin + y * cos])
}

/// Image flat on the map, drawn as an 8 x 8 mesh so it follows tilt and the globe.
fn map_media_mesh(
    view: &View,
    rect: Rect,
    layer: &Layer,
    k: f32,
    reveal: f32,
    texture: TextureId,
    color: Color32,
) -> Option<Mesh> {
    let Layer::Overlay {
        media,
        center,
        width_km,
        aspect,
        rotation,
        ..
    } = layer
    else {
        return None;
    };
    let aspect = aspect * (media.crop[3] - media.crop[1]) / (media.crop[2] - media.crop[0]);
    let [tl, tr, _, bl] = overlay_corners(*center, width_km * k, aspect, *rotation);
    if let Some(clip) = crate::globe_region::GlobeClip::new(view) {
        let warp = crate::warp::Projection::new(media.warp.corners.map(|p| p.map(f64::from)))?;
        let origin = glam::DVec2::from(tl);
        let across = glam::DVec2::from(tr) - origin;
        let down = glam::DVec2::from(bl) - origin;
        let make_world = |uv| {
            let [u, v] = warp.project(uv)?;
            Some((origin + across * u + down * v).to_array())
        };
        let mut mesh = Mesh::with_texture(texture);
        const CELLS: usize = 8;
        let mut grid = [[tl; CELLS + 1]; CELLS + 1];
        for (j, row) in grid.iter_mut().enumerate() {
            for (i, point) in row.iter_mut().enumerate() {
                *point = make_world([
                    i as f64 / CELLS as f64 * f64::from(reveal),
                    j as f64 / CELLS as f64,
                ])?;
            }
        }
        for j in 0..CELLS {
            for i in 0..CELLS {
                let quad = [
                    grid[j][i],
                    grid[j][i + 1],
                    grid[j + 1][i + 1],
                    grid[j + 1][i],
                ];
                clip.surface_cell(quad, |vertices, indices| {
                    let start = mesh.vertices.len();
                    for v in vertices {
                        let delta = glam::DVec2::from(v.world) - origin;
                        let Some([u, v_source]) = warp.inverse([
                            delta.dot(across) / across.length_squared(),
                            delta.dot(down) / down.length_squared(),
                        ]) else {
                            mesh.vertices.truncate(start);
                            return;
                        };
                        let Some(pixel) = view.clip_to_screen(v.clip) else {
                            mesh.vertices.truncate(start);
                            return;
                        };
                        mesh.vertices.push(Vertex {
                            pos: Pos2::from(pixel) + rect.min.to_vec2(),
                            uv: pos2(
                                u.clamp(0., f64::from(reveal)) as f32,
                                v_source.clamp(0., 1.) as f32,
                            ),
                            color,
                        });
                    }
                    mesh.indices
                        .extend(indices.iter().map(|i| (start + i) as u32));
                });
            }
        }
        return Some(mesh);
    }
    const N: usize = 8;
    let mut m = Mesh::with_texture(texture);
    let mut ok = vec![];
    for j in 0..=N {
        for i in 0..=N {
            let (u, v) = (i as f64 / N as f64 * reveal as f64, j as f64 / N as f64);
            let warped = media.warp.project([u as f32, v as f32])?;
            let (wu, wv) = (warped[0] as f64, warped[1] as f64);
            let w = [
                tl[0] + (tr[0] - tl[0]) * wu + (bl[0] - tl[0]) * wv,
                tl[1] + (tr[1] - tl[1]) * wu + (bl[1] - tl[1]) * wv,
            ];
            let p = view
                .project_connected(&[w], Some(tl[0]))
                .into_iter()
                .next()
                .flatten();
            ok.push(p.is_some());
            let pos = p.map_or(Pos2::ZERO, |p| Pos2::from(p) + rect.min.to_vec2());
            m.vertices.push(Vertex {
                pos,
                uv: pos2(u as f32, v as f32),
                color,
            });
        }
    }
    let idx = |i: usize, j: usize| (j * (N + 1) + i) as u32;
    for j in 0..N {
        for i in 0..N {
            let q = [idx(i, j), idx(i + 1, j), idx(i, j + 1), idx(i + 1, j + 1)];
            if q.iter().all(|&v| ok[v as usize]) {
                m.indices.extend([q[0], q[1], q[2], q[1], q[3], q[2]]);
            }
        }
    }
    Some(m)
}
/// Nominal surface coverage; opacity and alpha removal masks stay independent of tracking.
pub(crate) fn media_surface_shapes(
    view: &View,
    rect: Rect,
    layer: &Layer,
) -> Option<Vec<Vec<Pos2>>> {
    let Layer::Overlay {
        media,
        aspect,
        rotation,
        ..
    } = layer
    else {
        return None;
    };
    if media.screen {
        let aspect = aspect * (media.crop[3] - media.crop[1]) / (media.crop[2] - media.crop[0]);
        return Some(vec![
            media
                .screen_geometry(rect, *rotation, 1.0, aspect)
                .0
                .to_vec(),
        ]);
    }
    let mesh = map_media_mesh(
        view,
        rect,
        layer,
        1.0,
        1.0,
        TextureId::default(),
        Color32::WHITE,
    )?;
    Some(
        mesh.indices
            .as_chunks::<3>()
            .0
            .iter()
            .filter_map(|t| {
                let p = t.map(|i| mesh.vertices[i as usize].pos);
                let (a, b) = (p[1] - p[0], p[2] - p[0]);
                ((a.x as f64 * b.y as f64 - b.x as f64 * a.y as f64).abs() > 1e-9)
                    .then(|| p.to_vec())
            })
            .collect(),
    )
}

pub(crate) fn overlay_hit(view: &View, rect: Rect, layer: &Layer, point: Pos2) -> bool {
    if matches!(layer, Layer::Overlay { media, .. } if !media.screen) && view.globe_factor() > 0. {
        return media_surface_shapes(view, rect, layer)
            .is_some_and(|cells| cells.iter().any(|cell| crate::region::inside(cell, point)));
    }
    overlay_quad(view, rect, layer).is_some_and(|quad| crate::region::inside(&quad, point))
}

fn media_frame_edges(mesh: &Mesh, uv: Rect, reveal: f32) -> impl Iterator<Item = [Pos2; 2]> + '_ {
    // Source UVs distinguish the media perimeter from mesh diagonals and horizon cuts.
    let same_edge = move |a: Pos2, b: Pos2| {
        [uv.left(), uv.left() + uv.width() * reveal]
            .into_iter()
            .any(|x| (a.x - x).abs().max((b.x - x).abs()) < 1e-5)
            || [uv.top(), uv.bottom()]
                .into_iter()
                .any(|y| (a.y - y).abs().max((b.y - y).abs()) < 1e-5)
    };
    mesh.indices
        .as_chunks::<3>()
        .0
        .iter()
        .flat_map(move |&[a, b, c]| {
            [[a, b], [b, c], [c, a]]
                .into_iter()
                .filter_map(move |edge| {
                    let [a, b] = edge.map(|idx| mesh.vertices[idx as usize]);
                    (same_edge(a.uv, b.uv) && a.pos != b.pos).then_some([a.pos, b.pos])
                })
        })
}

fn paint_overlay_frame(
    painter: &Painter,
    (view, rect): (&View, Rect),
    layer: &Layer,
    mesh: &Mesh,
    (uv, reveal): (Rect, f32),
    (opacity, age): (f32, f32),
) {
    use crate::media::LeaderStyle;
    let Layer::Overlay { media, center, .. } = layer else {
        return;
    };
    let frame = &media.callout_frame;
    if !frame.enabled() || opacity <= 0.0 || reveal <= 1e-4 {
        return;
    }

    let scale = rect.height() / 1080.0;
    if !scale.is_finite() || scale <= 0.0 {
        return;
    }
    let stroke = Stroke::new(
        frame.width * scale,
        Color32::from_rgb(frame.color[0], frame.color[1], frame.color[2]).gamma_multiply(opacity),
    );
    let anchor = if frame.leader == LeaderStyle::Off {
        None
    } else if media.screen {
        Some(rect.min + rect.size() * Vec2::from(frame.screen_anchor))
    } else {
        let anchor = frame
            .map_anchor
            .unwrap_or([center[0], (center[1] - 0.1).clamp(-85.0, 85.0)]);
        view.project(to_world(anchor))
            .map(|point| rect.min + Vec2::from(point))
    };
    let mut nearest = None::<(f32, Pos2)>;
    for [a, b] in media_frame_edges(mesh, uv, reveal) {
        if frame.visible {
            painter.line_segment([a, b], stroke);
        }
        if let Some(anchor) = anchor {
            let delta = b - a;
            let point = a + delta * ((anchor - a).dot(delta) / delta.length_sq()).clamp(0.0, 1.0);
            let distance = anchor.distance_sq(point);
            if nearest.is_none_or(|(best, _)| distance < best) {
                nearest = Some((distance, point));
            }
        }
    }
    if let (Some(anchor), Some((_, edge))) = (anchor, nearest) {
        match frame.leader {
            LeaderStyle::Off => {}
            LeaderStyle::Solid => {
                painter.line_segment([anchor, edge], stroke);
            }
            LeaderStyle::MovingDashes => {
                let dash = (frame.width * 3.0).max(6.0) * scale;
                let gap = (frame.width * 2.0).max(4.0) * scale;
                let clip = painter
                    .clip_rect()
                    .intersect(rect)
                    .expand(dash + gap + stroke.width);
                if let Some([start, end]) = clip_media_leader(clip, anchor, edge) {
                    let phase =
                        (age * 48.0 * scale - anchor.distance(start)).rem_euclid(dash + gap);
                    let offset = if start == anchor {
                        phase
                    } else {
                        phase - dash - gap
                    };
                    painter.extend(Shape::dashed_line_with_offset(
                        &[start, end],
                        stroke,
                        &[dash],
                        &[gap],
                        offset,
                    ));
                }
            }
        }
    }
}

fn clip_media_leader(rect: Rect, origin: Pos2, end: Pos2) -> Option<[Pos2; 2]> {
    let delta = end - origin;
    let (mut enter, mut leave) = (0.0_f32, 1.0_f32);
    for (start, step, min, max) in [
        (origin.x, delta.x, rect.left(), rect.right()),
        (origin.y, delta.y, rect.top(), rect.bottom()),
    ] {
        if step == 0.0 {
            if start < min || start > max {
                return None;
            }
        } else {
            let a = (min - start) / step;
            let b = (max - start) / step;
            enter = enter.max(a.min(b));
            leave = leave.min(a.max(b));
        }
    }
    (enter < leave).then(|| [origin + delta * enter, origin + delta * leave])
}

fn paint_overlay_image(
    painter: &Painter,
    view: &View,
    rect: Rect,
    t: f32,
    tex: &mut TileTextures,
    (layer, png_base64): (&Layer, &str),
    meta: Option<&crate::project::LayerMeta>,
) {
    let Layer::Overlay {
        media,
        aspect,
        rotation,
        opacity,
        anim,
        start,
        end,
        ..
    } = layer
    else {
        return;
    };
    if t < *start || t > *end {
        return;
    }
    let img = if let Some(video) = &media.video {
        let Some((key, image)) = tex.video.frame(
            &video.path,
            video.source_time(*start, t),
            media.video_people_matte,
            media.prepared_people_matte.as_deref(),
        ) else {
            return;
        };
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        key.hash(&mut hash);
        serde_json::to_vec(&(
            &media.crop,
            &media.key,
            &media.mask,
            media.invert,
            media.feather,
        ))
        .ok()
        .hash(&mut hash);
        let key = hash.finish();
        let Some(texture) = tex
            .media_images
            .get_or_load(painter, MediaKind::Video, key, || {
                Some(crate::media::prepare((*image).clone(), media))
            })
        else {
            return;
        };
        texture
    } else {
        let Some(texture) = media_texture(painter, tex, png_base64, media) else {
            return;
        };
        texture
    };
    let clock = meta
        .and_then(|meta| meta.animation_span)
        .unwrap_or([*start, *end]);
    let timing = meta.and_then(|meta| meta.timing.as_ref());
    let crate::media::Animation {
        scale: k,
        alpha,
        reveal,
    } = crate::media::animation(*anim, media.exit, clock, t, timing);
    let a = opacity * alpha;
    let (mesh, uv) = if media.screen {
        let aspect = aspect * (media.crop[3] - media.crop[1]) / (media.crop[2] - media.crop[0]);
        let (quad, uv) = media.screen_geometry(rect, *rotation, k, aspect);
        let Some(transform) = crate::warp::Projection::new(quad.map(|p| [p.x as f64, p.y as f64]))
        else {
            return;
        };
        let n = if media.warp.corners == crate::warp::UNIT {
            1
        } else {
            32
        };
        let mut mesh = Mesh::with_texture(img.id());
        for y in 0..=n {
            for x in 0..=n {
                let (u, v) = (x as f64 / n as f64 * reveal as f64, y as f64 / n as f64);
                let Some(pos) = transform.project([u, v]) else {
                    return;
                };
                mesh.vertices.push(Vertex {
                    pos: pos2(pos[0] as f32, pos[1] as f32),
                    uv: pos2(
                        uv.left() + uv.width() * u as f32,
                        uv.top() + uv.height() * v as f32,
                    ),
                    color: white(a),
                });
            }
        }
        for y in 0..n {
            for x in 0..n {
                let tl = (y * (n + 1) + x) as u32;
                let tr = tl + 1;
                let bl = tl + (n + 1) as u32;
                let br = bl + 1;
                mesh.indices.extend([tl, tr, br, tl, br, bl]);
            }
        }
        (mesh, uv)
    } else {
        let Some(mesh) = map_media_mesh(view, rect, layer, k, reveal, img.id(), white(a)) else {
            return;
        };
        (mesh, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)))
    };
    let mesh = std::sync::Arc::new(mesh);
    painter.add(Shape::mesh(mesh.clone()));
    paint_overlay_frame(
        painter,
        (view, rect),
        layer,
        &mesh,
        (uv, reveal),
        (a, t - clock[0]),
    );
}

/// Card scale for a pop-up that follows the map zoom: doubles per zoom level in, kept within reason.
pub(crate) fn zoom_factor(zoom: f64, ref_zoom: f64) -> f32 {
    2f64.powf(zoom - ref_zoom).clamp(0.3, 2.5) as f32
}

fn paint_popup(
    painter: &Painter,
    view: &View,
    rect: Rect,
    t: f32,
    zoom: f64,
    tex: &mut TileTextures,
    layer: &Layer,
) -> Option<(Pos2, f32, Option<Rect>)> {
    let Layer::Popup {
        pos,
        png_base64,
        title,
        caption,
        width,
        start,
        end,
        pin: glyph,
        collapsed,
        anim,
        theme,
        zoom_scale,
        ref_zoom,
        text_style,
        text_size,
    } = layer
    else {
        return None;
    };
    if t < *start || t > *end {
        return None;
    }
    let p = view.project(to_world(*pos))?;
    let pin = Pos2::from(p) + rect.min.to_vec2();
    let s = rect.height() / 1080.0;
    let enter = ((t - start) / POP).clamp(0.0, 1.0);
    let out = ((end - t) / FADE).clamp(0.0, 1.0);

    // pin badge: fades in and out, never scales
    let pa = ((t - start) / FADE).clamp(0.0, 1.0).min(out);
    let pr = 15.0 * s;
    painter.circle(
        pin,
        pr,
        Color32::from_rgb(0xe2, 0x4b, 0x4a).gamma_multiply(pa),
        Stroke::new(2.0 * s, Color32::WHITE.gamma_multiply(pa)),
    );
    let g = painter.layout_no_wrap(
        glyph.clone(),
        FontId::proportional(17.0 * s),
        Color32::WHITE.gamma_multiply(pa),
    );
    painter.galley(pin - g.size() / 2.0, g, Color32::WHITE);
    if *collapsed {
        return Some((pin, pr, None));
    }

    let ease_out = 1.0 - (1.0 - enter).powi(3);
    let (k, a, lift) = match anim {
        PopAnim::Pop => (0.6 + 0.4 * out_back(enter), enter, 0.0),
        PopAnim::Fade => (1.0, enter, 0.0),
        PopAnim::Rise => (1.0, enter, (1.0 - ease_out) * 40.0),
        PopAnim::Grow => (ease_out.max(0.01), (enter * 3.0).min(1.0), 0.0),
    };
    let a = a.min(out);
    let sc = s
        * k
        * if *zoom_scale {
            zoom_factor(zoom, *ref_zoom)
        } else {
            1.0
        };
    let (fill, title_c, caption_c, radius, bottom) = card_look(*theme);
    let (pad, gap, w) = (12.0 * sc, 8.0 * sc, width * sc);
    let inner = w - 2.0 * pad;
    let img = (!png_base64.is_empty())
        .then(|| image_texture(painter, tex, png_base64))
        .flatten();
    let img_h = img.as_ref().map_or(inner * 0.6, |h| {
        inner * h.size()[1] as f32 / h.size()[0].max(1) as f32
    });
    let ink = |c: Color32| c.gamma_multiply(a);
    let text = |t: &str, px: f32, c: Color32| {
        (!t.is_empty()).then(|| {
            (
                styled(painter, t, px * sc, ink(c), inner, text_style, "", s),
                px * sc,
            )
        })
    };
    let tg = text(title, *text_size, title_c);
    let cg = text(caption, text_size * 0.7, caption_c);
    let card_h = pad
        + img_h
        + tg.as_ref().map_or(0.0, |g| gap + g.0.0.size().y)
        + cg.as_ref().map_or(0.0, |g| gap + g.0.0.size().y)
        + pad
        + bottom * sc;
    let tip = 12.0 * sc;
    let top = pin.y - pr - tip - card_h + lift * s;
    let card = Rect::from_min_size(pos2(pin.x - w / 2.0, top), vec2(w, card_h));
    let r = radius * sc;
    painter.rect_filled(
        card.translate(vec2(0.0, 4.0 * sc)).expand(2.0 * sc),
        r,
        Color32::from_black_alpha((70.0 * a) as u8),
    );
    painter.rect_filled(card, r, ink(fill));
    let tip_y = card.bottom() + tip;
    painter.add(Shape::convex_polygon(
        vec![
            pos2(pin.x - tip, card.bottom() - 1.0),
            pos2(pin.x + tip, card.bottom() - 1.0),
            pos2(pin.x, tip_y),
        ],
        ink(fill),
        Stroke::NONE,
    ));
    let img_rect = Rect::from_min_size(card.min + vec2(pad, pad), vec2(inner, img_h));
    match img {
        Some(h) => {
            let mut m = Mesh::with_texture(h.id());
            m.add_rect_with_uv(
                img_rect,
                Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
                white(a),
            );
            painter.add(Shape::mesh(m));
        }
        None => {
            painter.rect_filled(
                img_rect,
                6.0 * sc,
                ink(Color32::from_gray(0x80).gamma_multiply(0.35)),
            );
            let g = painter.layout_no_wrap(
                crate::theme::icon::IMAGE.into(),
                FontId::proportional(48.0 * sc),
                ink(caption_c),
            );
            painter.galley(img_rect.center() - g.size() / 2.0, g, Color32::WHITE);
        }
    }
    let mut y = img_rect.bottom();
    for ((g, fb), px) in [tg, cg].into_iter().flatten() {
        y += gap;
        let h = g.size().y;
        draw_styled(
            painter,
            pos2(
                aligned_x(text_style.align, img_rect.left(), img_rect.right()),
                y,
            ),
            g,
            fb,
            px,
            None,
        );
        y += h;
    }
    Some((pin, pr, Some(card)))
}

/// Shift from the line tip to the head's centre: ahead along `dir`, or beside the line on its
/// screen-upper (Above) or lower (Below) side, clear of the stroke.
pub(crate) fn head_offset(place: crate::project::HeadPlace, dir: Vec2, size: f32, width: f32) -> Vec2 {
    use crate::project::HeadPlace;
    let gap = size * 0.55 + width * 0.5;
    let up = if dir.rot90().y <= 0.0 { dir.rot90() } else { -dir.rot90() };
    match place {
        HeadPlace::OnLine => Vec2::ZERO,
        HeadPlace::Ahead => dir * gap,
        HeadPlace::Above => up * gap,
        HeadPlace::Below => -up * gap,
    }
}

/// Direction the line runs at its tip, measured back over at least `min` px so the dense, often
/// zero-length last segments of curved lines don't zero or scramble it.
pub(crate) fn head_dir(pts: &[Pos2], min: f32) -> Option<Vec2> {
    let tip = *pts.last()?;
    let back = pts
        .iter()
        .rev()
        .skip(1)
        .find(|q| tip.distance(**q) >= min)
        .or(pts.first())
        .filter(|q| tip.distance(**q) > 1e-3)?;
    Some((tip - *back).normalized())
}

/// How far to turn a head running along `dir`: the heading, less the way library and custom art
/// points (`facing`, degrees clockwise from right), plus the manual `angle`. Built-in glyphs correct for their
/// own art in `glyph_rotation`.
pub(crate) fn head_angle(icon: &RouteIcon, dir: Vec2, facing: f32) -> f32 {
    let turn = icon.angle.to_radians();
    if !icon.rotate {
        return turn;
    }
    let heading = heading([0.0, 0.0], [dir.x as f64, dir.y as f64]);
    match icon.kind {
        IconKind::Library { .. } | IconKind::Custom { .. } => {
            // a mirrored picture points the mirrored way
            let facing = if icon.flip { 180.0 - facing } else { facing };
            heading - facing.to_radians() + turn
        }
        _ => heading + turn,
    }
}

/// The picture a library or custom head draws, and whether it takes the line colour. Library
/// glyphs are rasterized and drawn like any image.
fn head_image(kind: &IconKind) -> Option<(&str, bool)> {
    match kind {
        IconKind::Custom { png_base64 } => Some((png_base64.as_str(), false)),
        IconKind::Library { key } => crate::amenities::svg_png(key)
            .map(|png| (png, !crate::amenities::is_picture(key)))
            .or_else(|| crate::head_facing::glyph_png(key).map(|png| (png, true))),
        _ => None,
    }
}

/// The route head at the tip of `pts`, placed and turned along the line's end direction.
fn paint_head(
    painter: &Painter,
    pts: &[Pos2],
    icon: &RouteIcon,
    s: f32,
    stroke: f32,
    color: Color32,
    tex: &mut TileTextures,
) {
    let size = icon.size * s;
    let (Some(&tip), Some(dir)) = (pts.last(), head_dir(pts, (size * 0.25).max(2.0))) else {
        return;
    };
    if color.a() == 0 {
        return;
    }
    let facing = head_image(&icon.kind).map_or(0.0, |(png, _)| {
        let key = match &icon.kind {
            IconKind::Library { key } => key.as_str(),
            _ => "",
        };
        crate::head_facing::facing(key, Some(png))
    });
    let angle = head_angle(icon, dir, facing);
    let at = tip + head_offset(icon.place, dir, size, stroke);
    paint_icon(painter, at, angle, icon, size, color, tex);
}

/// Head opacity at `t`: it fades in over 0.3 s once its delay has passed, counted from the line's
/// start, or from the end of its draw-in with `after_line`.
pub(crate) fn head_alpha(icon: &RouteIcon, start: f32, effect_dur: f32, t: f32) -> f32 {
    let from = start + if icon.after_line { effect_dur } else { 0.0 } + icon.delay;
    if icon.delay <= 0.0 && !icon.after_line {
        return 1.0;
    }
    progress(t, from, from + 0.3)
}

fn paint_icon(
    painter: &Painter,
    at: Pos2,
    angle: f32,
    icon: &RouteIcon,
    size: f32,
    color: Color32,
    tex: &mut TileTextures,
) {
    // images: uploads and library icons; single-colour library icons take the line colour
    if let Some((png, tint)) = head_image(&icon.kind) {
        let Some(handle) = image_texture(painter, tex, png) else {
            return;
        };
        // fit inside `size`, keeping the image's aspect
        let [w, h] = handle.size().map(|v| v.max(1) as f32);
        let half = vec2(w, h) * (size / w.max(h)) * 0.5;
        let mut m = Mesh::with_texture(handle.id());
        let (sin, cos) = angle.sin_cos();
        let vertex = if tint { color } else { white(color.a() as f32 / 255.0) };
        for (dx, dy, u, v) in [
            (-1.0, -1.0, 0.0, 0.0),
            (1.0, -1.0, 1.0, 0.0),
            (-1.0, 1.0, 0.0, 1.0),
            (1.0, 1.0, 1.0, 1.0),
        ] {
            let (x, y) = (dx * half.x, dy * half.y);
            // flip mirrors the picture by swapping its left and right texture edges
            let u: f32 = if icon.flip { 1.0 - u } else { u };
            m.vertices.push(Vertex {
                pos: at + Vec2::new(x * cos - y * sin, x * sin + y * cos),
                uv: Pos2::new(u, v),
                color: vertex,
            });
        }
        m.indices.extend([0, 1, 2, 1, 3, 2]);
        painter.add(Shape::mesh(m));
        return;
    }
    let text = match &icon.kind {
        IconKind::Text { text } => Some(text.as_str()),
        // a library glyph that failed to rasterize still shows as text
        IconKind::Library { key } => Some(key.as_str()),
        k => k.glyph(),
    };
    let font = FontId::proportional(size);
    // library glyphs arrive already turned for their facing
    let glyph_angle = if matches!(icon.kind, IconKind::Library { .. }) {
        angle
    } else {
        glyph_rotation(&icon.kind, angle)
    };
    // built-in glyphs missing from egui's default fonts fall back to a triangle along the heading
    if let Some(text) = text.filter(|x| painter.fonts_mut(|f| f.has_glyphs(&font, x))) {
        let galley = painter.layout_no_wrap(text.to_owned(), font, color);
        // centre the drawn glyph, not its line box, so icons sit on the line instead of below it
        let c = galley.mesh_bounds.center().to_vec2();
        let pos = at - egui::emath::Rot2::from_angle(glyph_angle) * c;
        painter.add(TextShape::new(pos, galley, color).with_angle(glyph_angle));
    } else {
        let (sin, cos) = angle.sin_cos();
        let tri = [(0.5, 0.0), (-0.4, 0.35), (-0.4, -0.35)].map(|(x, y): (f32, f32)| {
            at + Vec2::new((x * cos - y * sin) * size, (x * sin + y * cos) * size)
        });
        painter.add(Shape::convex_polygon(tri.to_vec(), color, Stroke::NONE));
    }
}

pub(crate) fn is_surface(project: &Project, i: usize) -> bool {
    matches!(project.layers[i], Layer::Model(_))
        || project
            .meta
            .get(i)
            .is_some_and(|m| m.model_attachment.is_some())
        || crate::map_text::active(project, i).is_some()
}

/// Routes, icons, markers, titles and attribution. Everything that must stay crisp under motion blur.
pub fn paint_overlays(
    painter: &Painter,
    rect: Rect,
    project: &Project,
    t: f32,
    cam_override: Option<Camera>,
    tex: &mut TileTextures,
) {
    tex.models.prune(project, t);
    tex.render_error = None;
    let painter = painter.with_clip_rect(rect);
    let view = scene_view(rect, project, t, cam_override);
    let zoom = cam_override
        .unwrap_or_else(|| camera_at(&project.stops, t, FALLBACK_CAM))
        .zoom;
    let s = rect.height() / 1080.0;
    if tex.video.prepare(project, t) {
        painter.ctx().request_repaint();
    }
    if let Some(error) = &tex.video.error {
        painter.text(
            rect.left_top() + vec2(12.0, 12.0),
            Align2::LEFT_TOP,
            error,
            FontId::proportional(14.0),
            Color32::LIGHT_RED,
        );
    }
    tex.popup_hits.clear();
    tex.title_hits.clear();
    tex.motion_hits.clear();
    tex.arrow_hits.clear();
    tex.callout_anchors.clear();
    let globe_clip = std::cell::OnceCell::new();
    tex.scene_depth.begin_frame();
    for (index, layer) in project.layers.iter().enumerate() {
        if matches!(layer, Layer::Model(_)) {
            match crate::model_follow::evaluated(project, index, t, &view) {
                Ok(Some(model)) => {
                    if let Err(error) = tex.models.paint(
                        index as u64,
                        &painter,
                        rect,
                        &view,
                        &model,
                        tex.model_format,
                    ) {
                        tex.render_error = Some(error);
                    }
                }
                Ok(None) => {}
                Err(error) => tex.render_error = Some(error),
            }
        }
    }
    if let Err(error) = tex
        .models
        .paint_attachments(project, t, &painter, rect, &view, &tex.video)
    {
        tex.render_error = Some(error);
    }
    let surface_camera = cam_override.unwrap_or_else(|| camera_at(&project.stops, t, FALLBACK_CAM));
    let order = crate::timeline::paint_order(project);
    // Models and surface attachments share a depth buffer and composite together.
    let surface = order.iter().rev().copied().find(|&i| {
        let (start, end) = crate::timeline::span(&project.layers[i], project.duration);
        !project.hidden(i) && (start..=end).contains(&t) && is_surface(project, i)
    });
    for index in order {
        let layer = &project.layers[index];
        if surface == Some(index) {
            if let Err(error) = tex.models.finish(
                &painter,
                rect,
                tex.model_format,
                project
                    .background
                    .map
                    .then_some((surface_camera, project.globe)),
                || {
                    tex.scene_depth.mesh_for_view(&view, || {
                        globe_clip
                            .get_or_init(|| crate::globe_region::GlobeClip::new(&view))
                            .as_ref()
                    })
                },
            ) {
                tex.render_error = Some(error);
            }
        }
        if tex.editing_title == Some(index)
            || project.hidden(index)
            || project
                .meta
                .get(index)
                .is_some_and(|m| m.model_attachment.is_some())
            || crate::map_text::active(project, index).is_some()
        {
            continue;
        }
        match layer {
            Layer::Model(_) => {}
            Layer::Region(r) if r.surface.is_none() => {
                let i = index;
                let opacity = if layer.supports_layer_opacity() {
                    project.meta.get(i).map_or(1., |meta| meta.opacity_at(t))
                } else {
                    1.
                };
                if opacity == 0. {
                    continue;
                }
                let mut layer_painter = painter.clone();
                layer_painter.multiply_opacity(opacity);
                let painter = &layer_painter;
                if t == r.end
                    && r.end < project.duration
                    && (crate::region_block::Style::of(r.effect, &r.controls).is_some()
                        || r.controls.active_burning_edge(r.effect).is_some()
                        || crate::region::uses_independent_entrance(r)
                        || crate::region_extrude::active(r).is_some()
                        || r.effect == crate::project::RegionFx::DataCard)
                {
                    continue;
                }
                if let Some(kind) = r.weather_kind() {
                    if t < r.start || t > r.end || (t == r.end && t < project.duration) {
                        continue;
                    }
                    let clock = project
                        .meta
                        .get(i)
                        .and_then(|m| m.animation_span)
                        .unwrap_or([r.start, r.end]);
                    let frame = crate::weather::Frame {
                        painter,
                        view: &view,
                        rect,
                        clock,
                        time: t,
                        sun: project.sun,
                        format: tex.model_format,
                        globe: &globe_clip,
                        depth: &tex.scene_depth,
                    };
                    if let Err(error) = crate::weather::paint(kind, &frame, r, &mut tex.weather) {
                        tex.render_error = Some(format!("{}: {error}", r.name));
                    }
                } else if r.footage.is_some() {
                    if let Some(mut projected) =
                        crate::footage_region::projected(project, i, t, &view, rect)
                    {
                        if let Some(meta) = project.meta.get(i) {
                            projected.border_width = meta
                                .transform
                                .region_border_width_at(t, projected.border_width);
                        }
                        let img = if r.image.is_empty() || r.photo_card.is_some() {
                            None
                        } else if r.footage_feather > 0.0 {
                            let Some(size) = crate::region_photo::size(painter.ctx(), &r.image)
                            else {
                                tex.render_error = Some(format!(
                                    "Region '{}' photo is invalid or exceeds its raster budget",
                                    r.name
                                ));
                                continue;
                            };
                            Some((
                                egui::TextureId::default(),
                                vec2(size[0] as f32, size[1] as f32),
                            ))
                        } else {
                            image_texture(painter, tex, &r.image).map(|h| (h.id(), h.size_vec2()))
                        };
                        let first = painter.add(Shape::Noop);
                        if !crate::region::paint_screen_region(painter, rect, &projected, t, img) {
                            painter.ctx().graphics_mut(|g| {
                                let list = g.entry(painter.layer_id());
                                for index in first.0..list.next_idx().0 {
                                    list.reset_shape(egui::layers::ShapeIdx(index));
                                }
                            });
                            tex.render_error = Some(format!(
                                "Region '{}' photo or feather is invalid or exceeds its geometry/raster budget",
                                r.name
                            ));
                            continue;
                        }
                        if r.clip_footage {
                            let clip =
                                crate::footage_region::clip_shapes(project, i, t, &view, rect)
                                    .and_then(crate::surface_clip::ClipSet::new);
                            if !clip.as_ref().is_some_and(|clip| clip.apply(painter, first)) {
                                painter.ctx().graphics_mut(|g| {
                                    let list = g.entry(painter.layer_id());
                                    for index in first.0..list.next_idx().0 {
                                        list.reset_shape(egui::layers::ShapeIdx(index));
                                    }
                                });
                                tex.render_error = Some(format!(
                                    "Region '{}' surface clip is invalid or exceeds its geometry budget",
                                    r.name
                                ));
                                continue;
                            }
                        }
                        paint_region_media(painter, tex, rect, r, t, || {
                            crate::region_media::screen_bounds(&projected, rect)
                        });
                    }
                } else {
                    let img = if r.image.is_empty() || r.photo_card.is_some() {
                        None
                    } else {
                        image_texture(painter, tex, &r.image).map(|h| (h.id(), h.size_vec2()))
                    };
                    let border_width = project.meta.get(i).map_or(r.border_width, |meta| {
                        meta.transform.region_border_width_at(t, r.border_width)
                    });
                    crate::region::paint_map_region(
                        painter,
                        &view,
                        rect,
                        r,
                        t,
                        border_width,
                        img,
                        &globe_clip,
                    );
                    paint_region_media(painter, tex, rect, r, t, || {
                        crate::region_media::map_bounds(
                            r,
                            &view,
                            rect,
                            globe_clip.get().and_then(Option::as_ref),
                        )
                    });
                }
            }
            Layer::Region(_) => {}
            Layer::Overlay { png_base64, .. } => {
                let (_, end) = crate::timeline::span(layer, project.duration);
                if t == end && end < project.duration {
                    continue;
                }
                let Some(pose) = crate::media_motion::pose(project, index, t) else {
                    continue;
                };
                paint_overlay_image(
                    &painter,
                    &view,
                    rect,
                    t,
                    tex,
                    (&pose, png_base64),
                    project.meta.get(index),
                );
            }
            Layer::Route { .. } => {
                let opacity = project
                    .meta
                    .get(index)
                    .map_or(1., |meta| meta.opacity_at(t));
                if opacity == 0. {
                    continue;
                }
                if let Some(layer) = crate::tracking::render_text(project, index, t, &view, rect) {
                    let mut painter = painter.clone();
                    painter.multiply_opacity(opacity);
                    paint_route(&painter, &view, rect, t, tex, &layer);
                }
            }
            Layer::Arrow { .. } => {
                paint_motion_arrow(&painter, &view, rect, project, index, t, tex);
            }
            Layer::Popup { .. } => {
                let opacity = project
                    .meta
                    .get(index)
                    .map_or(1., |meta| meta.opacity_at(t));
                if opacity == 0. {
                    continue;
                }
                let mut painter = painter.clone();
                painter.multiply_opacity(opacity);
                if let Some((pin, r, card)) =
                    paint_popup(&painter, &view, rect, t, zoom, tex, layer)
                {
                    tex.popup_hits.push((index, pin, r, card));
                }
            }
            Layer::Marker { .. } => {
                let Some(layer) = crate::tracking::render_text(project, index, t, &view, rect)
                else {
                    continue;
                };
                let Layer::Marker {
                    label,
                    color,
                    appear,
                    icon,
                    custom,
                    size,
                    opacity,
                    border,
                    border_color,
                    border_style,
                    anim,
                    label_style,
                    label_size,
                    badge,
                    ..
                } = &layer
                else {
                    unreachable!()
                };
                let Some(pose) = marker_pose(&layer, &view, rect, t, project.duration) else {
                    continue;
                };
                let layer_opacity = project
                    .meta
                    .get(index)
                    .map_or(1., |meta| meta.opacity_at(t));
                if layer_opacity == 0. {
                    continue;
                }
                let first = painter.add(Shape::Noop);
                let since = t - appear;
                let MarkerPose {
                    center: p,
                    radius,
                    entrance: k,
                    fade,
                    scale,
                    rotation,
                    ground,
                } = pose;
                let fade = fade * layer_opacity;
                let a = fade * opacity;
                let edge = Stroke::new(border * s * k, rgba(*border_color, fade));
                let r = radius * k;
                if *anim == MarkerAnim::Pulse {
                    // two rings, half a cycle apart, growing and fading
                    for off in [0.0, 0.5] {
                        let ph = ((since / 1.4) + off).fract();
                        painter.circle_stroke(
                            p,
                            r * (1.0 + ph * 1.6),
                            Stroke::new(2.5 * s, rgba(*color, (1.0 - ph) * 0.7 * a)),
                        );
                    }
                }
                let flag = crate::amenities::is_picture(icon);
                let image = if !custom.is_empty() {
                    Some(custom.as_str())
                } else if flag {
                    crate::amenities::svg_png(icon)
                } else {
                    None
                };
                if let Some(h) = image.and_then(|png| image_texture(&painter, tex, png)) {
                    let framed = badge.image_framed();
                    if framed {
                        badge.paint(&painter, p, r, *color, a, edge, *border_style, s);
                    }
                    let [w, hh] = h.size().map(|v| v as f32);
                    if framed && badge.fills() {
                        // the image covers the whole shell, cropped to it, under the shell's border
                        let points = badge.shape.points(p, r);
                        painter.add(Shape::mesh(crate::marker_badge::cover_mesh(
                            &points,
                            p,
                            h.id(),
                            [w, hh],
                            white(a),
                        )));
                        outline(&painter, points, edge, *border_style, s);
                    } else {
                        // The image keeps its aspect ratio inside the selected shell.
                        let longest = if framed {
                            r * 1.17 * badge.art_scale()
                        } else {
                            size * s * k
                        };
                        let factor = longest / w.max(hh).max(1.0);
                        let mut m = Mesh::with_texture(h.id());
                        let image_rect = Rect::from_center_size(p, vec2(w * factor, hh * factor));
                        m.add_rect_with_uv(
                            image_rect,
                            Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
                            white(a),
                        );
                        painter.add(Shape::mesh(m));
                        if !framed && badge.shape != crate::marker_badge::ShapeKind::None {
                            let b = image_rect.expand(border * s / 2.0);
                            outline(
                                &painter,
                                vec![
                                    b.left_top(),
                                    b.right_top(),
                                    b.right_bottom(),
                                    b.left_bottom(),
                                ],
                                edge,
                                *border_style,
                                s,
                            );
                        }
                    }
                } else if let Some(shape) = crate::marker_badge::ShapeKind::from_library_key(icon) {
                    // shape icons are the shell itself, so the marker colour and border apply to them
                    let mut shell = *badge;
                    shell.shape = shape;
                    shell.finish = crate::marker_badge::Finish::Solid;
                    shell.paint(&painter, p, r, *color, a, edge, *border_style, s);
                } else {
                    let drawing = crate::amenity_animation::drawing(icon);
                    let style = project
                        .meta
                        .get(index)
                        .and_then(|meta| meta.amenity_animation)
                        .unwrap_or_default();
                    if drawing.is_none() || style.badge {
                        badge.paint(&painter, p, r, *color, a, edge, *border_style, s);
                    }
                    let art_radius = if drawing.is_some() && !style.badge {
                        r
                    } else if badge.fills() {
                        // "Fill shape": the icon grows to span the shape
                        r * 1.35
                    } else {
                        r * badge.art_scale()
                    };
                    let ink = rgba(badge.ink, a);
                    if let Some(drawing) = drawing {
                        drawing.paint(&painter, p, art_radius, since, a, &style);
                    } else if let Some(png) = crate::amenities::svg_png(icon)
                        && let Some(h) = image_texture(&painter, tex, png)
                    {
                        // drawn amenity icon (tank, dam, ...) in the badge
                        let mut m = Mesh::with_texture(h.id());
                        m.add_rect_with_uv(
                            Rect::from_center_size(p, Vec2::splat(art_radius * 1.25)),
                            Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
                            ink,
                        );
                        painter.add(Shape::mesh(m));
                    } else if !icon.is_empty() {
                        // built-in icon in a badge of the marker colour
                        let [r, g, b, alpha] = badge.ink;
                        let glyph_ink =
                            Color32::from_rgba_unmultiplied(r, g, b, alpha).gamma_multiply(a);
                        let g = painter.layout_no_wrap(
                            icon.clone(),
                            FontId::proportional(art_radius * 1.15),
                            glyph_ink,
                        );
                        painter.galley(p - g.size() / 2.0, g, Color32::WHITE);
                    }
                }
                let bounds = Rect::from_center_size(p, Vec2::splat(r * 2.));
                badge.paint_label(
                    &painter,
                    bounds,
                    radius * 2.,
                    label,
                    label_size * s,
                    label_style,
                    fade,
                    s,
                );
                transform_box(&painter, first, bounds, p, scale, rotation);
                if let Some((ground, jx, jy)) = ground {
                    lay_flat(&painter, first, ground, jx, jy);
                }
            }
            Layer::Title { .. }
            | Layer::TextFx { .. }
            | Layer::Callout { .. }
            | Layer::Chart { .. }
            | Layer::Template { .. } => {
                let Some(layer) = crate::tracking::render_text(project, index, t, &view, rect)
                else {
                    continue;
                };
                let meta = project.meta.get(index);
                let motion = meta.map_or_else(Default::default, |m| {
                    m.styled_motion(&layer, project.duration, t)
                });
                let timing = meta.and_then(|m| m.timing.as_ref());
                let anchor = callout_anchor(&layer, &view, rect);
                let (img, matte) = match &layer {
                    Layer::Callout { style, photo, .. }
                        if style.group() != crate::project::CalloutGroup::Basic
                            && !photo.is_empty() =>
                    {
                        let img =
                            image_texture(&painter, tex, photo).map(|h| (h.id(), h.size_vec2()));
                        let matte =
                            img.filter(|_| motion.needs_photo_maps())
                                .and_then(|(id, _)| {
                                    tex.motion_photos.for_photo(
                                        painter.ctx(),
                                        id,
                                        photo,
                                        motion.needs_plates(),
                                        motion.needs_edges(),
                                    )
                                });
                        (img, matte)
                    }
                    _ => (None, None),
                };
                let hit = motion.paint_parts(&painter, rect, anchor, matte, |p, photos| {
                    if let Layer::Template {
                        content,
                        pos,
                        start,
                        end,
                    } = &layer
                    {
                        if content.variant == crate::templates::Variant::Intro
                            && let Some(intro) = &content.intro
                        {
                            let mut alpha = None;
                            let photo = intro
                                .logo
                                .as_deref()
                                .filter(|_| !intro.style.is_line())
                                .and_then(|encoded| {
                                    let handle = image_texture(p, tex, encoded)?;
                                    if let Some(m) = tex.motion_photos.for_photo(
                                        p.ctx(),
                                        handle.id(),
                                        encoded,
                                        motion.needs_plates(),
                                        motion.needs_edges(),
                                    ) {
                                        alpha = m.alpha_mask();
                                        photos.push(m);
                                    }
                                    Some((handle.id(), handle.size_vec2()))
                                });
                            let parts = intro.paint(
                                p,
                                rect,
                                *pos,
                                (t - start).max(0.),
                                end - start,
                                (photo, alpha),
                            );
                            return (parts.iter().copied().reduce(Rect::union), parts);
                        }
                        if content.variant == crate::templates::Variant::History
                            && let Some(history) = &content.history
                        {
                            let photo = if history.style == crate::templates::history::Style::Year {
                                None
                            } else {
                                history_photo(p, tex, history, *start, t)
                            };
                            let bounds = history.paint(
                                p,
                                crate::templates::sized_frame(rect, *pos, content.size, content.stretch),
                                *pos,
                                (t - start).max(0.),
                                end - start,
                                photo,
                            );
                            return (bounds.is_positive().then_some(bounds), vec![]);
                        }
                        return crate::templates::paint(
                            p,
                            rect,
                            *pos,
                            t,
                            [*start, *end],
                            content,
                            &mut |image| {
                                let h = image_texture(p, tex, image)?;
                                if motion.needs_photo_maps()
                                    && let Some(m) = tex.motion_photos.for_photo(
                                        p.ctx(),
                                        h.id(),
                                        image,
                                        motion.needs_plates(),
                                        motion.needs_edges(),
                                    )
                                {
                                    photos.push(m);
                                }
                                Some((h.id(), h.size_vec2()))
                            },
                        );
                    }
                    let bounds = if let Layer::Chart {
                        chart_type, end, ..
                    } = &layer
                    {
                        if chart_type.diagram_ratio().is_some() && t == *end && t < project.duration
                        {
                            None
                        } else {
                            paint_chart(p, rect, t, &layer, meta.and_then(|m| m.animation_span))
                        }
                    } else {
                        paint_styled_layer(p, &view, rect, t, &layer, timing, img)
                    };
                    (bounds, vec![])
                });
                if hit.failed {
                    tex.render_error = Some("Motion reveal exceeded its geometry budget".into());
                }
                if !hit.masks.is_empty() {
                    tex.motion_hits.insert(index, hit.masks);
                }
                if let Some(b) = hit.bounds {
                    tex.title_hits.push((index, b));
                }
                if let Some(a) = hit.anchor {
                    tex.callout_anchors.insert(index, a);
                }
            }
        }
    }
    if let Some(error) = &tex.render_error {
        painter.text(
            rect.left_top() + vec2(12.0, 32.0),
            Align2::LEFT_TOP,
            error,
            FontId::proportional(14.0),
            Color32::LIGHT_RED,
        );
    }
    let ms = map_at(project, t);
    let mut credits = vec![if tex.bundled_atlas {
        crate::regional_atlas::CREDIT
    } else {
        ms.from.0.attribution()
    }];
    if !tex.bundled_atlas && ms.mix > 0.0 && ms.to.0.attribution() != ms.from.0.attribution() {
        credits.push(ms.to.0.attribution());
    }
    for side in [ms.from.0, ms.to.0] {
        if tex.bundled_atlas
            && project.background.map
            && (side.streams_online() || (tex.auto_map && !draws_atlas(project, crate::tiles::Mode::Auto, side)))
            && (side == ms.from.0 || ms.mix > 0.)
            && !credits.contains(&side.attribution())
        {
            credits.push(side.attribution());
        }
    }
    if tex.bundled_atlas
        && project.background.map
        && ((project.satellite_roads && (ms.from.0 == MapStyle::Satellite
            || (ms.mix > 0. && ms.to.0 == MapStyle::Satellite)))
            || crate::regional_atlas::has_roads(ms.from.0)
            || (ms.mix > 0. && crate::regional_atlas::has_roads(ms.to.0)))
    {
        credits.push(crate::regional_atlas::ROAD_CREDIT);
    }
    let mut data_credits = vec![];
    for (index, meta) in project.meta.iter().enumerate() {
        if !project.hidden(index)
            && let Some(source) = &meta.source
            && !source.attribution.is_empty()
            && !data_credits.contains(&source.attribution.as_str())
        {
            data_credits.push(source.attribution.as_str());
        }
    }
    for (index, layer) in project.layers.iter().enumerate() {
        if let Layer::Region(region) = layer
            && !project.hidden(index)
            && (region.start..=region.end).contains(&t)
            && let Some(Some(mask)) = region.water_mask()
            && !data_credits.contains(&mask.credit())
        {
            data_credits.push(mask.credit());
        }
    }
    credits.extend(data_credits);
    if credits.len() == 1 {
        text_shadowed(
            &painter,
            rect.right_bottom() - Vec2::new(16.0, 12.0) * s,
            Align2::RIGHT_BOTTOM,
            credits[0],
            18.0 * s,
            Color32::from_gray(220),
        );
    } else {
        let text = credits.join("  |  ");
        let font = FontId::proportional(18.0 * s);
        let galley = painter.layout(
            text.clone(),
            font.clone(),
            Color32::from_gray(220),
            rect.width() * 0.85,
        );
        let at = rect.right_bottom() - galley.size() - vec2(16.0, 12.0) * s;
        let shadow = painter.layout(
            text,
            font,
            Color32::BLACK.gamma_multiply(0.8),
            rect.width() * 0.85,
        );
        painter.galley(at + vec2(1.0, 1.0) * s, shadow, Color32::BLACK);
        painter.galley(at, galley, Color32::from_gray(220));
    }
    tex.media_images.finish(&painter);
}

/// Map then overlays; used by the preview and by snapshots.
pub fn paint(
    painter: &Painter,
    rect: Rect,
    project: &Project,
    t: f32,
    cam_override: Option<Camera>,
    tiles: &TileCache,
    tex: &mut TileTextures,
) -> Vec<TileKey> {
    let need = paint_map(painter, rect, project, t, cam_override, tiles, tex);
    paint_overlays(painter, rect, project, t, cam_override, tex);
    need
}

/// Playback uses a bounded approximation of the export shutter for the map.
pub(crate) fn paint_playback(
    painter: &Painter,
    rect: Rect,
    project: &Project,
    time: f32,
    camera: Camera,
    tiles: &TileCache,
    tex: &mut TileTextures,
) -> Vec<TileKey> {
    let samples = preview_blur::cameras(project, time, camera);
    if samples.is_empty() {
        return paint(painter, rect, project, time, Some(camera), tiles, tex);
    }
    let center = scene_view(rect, project, time, Some(camera));
    let exposure: Vec<_> = samples
        .iter()
        .map(|camera| View::new(camera, rect.size().into(), project.globe))
        .collect();
    let need = paint_map_views(
        painter,
        rect,
        project,
        time,
        (&center, &exposure),
        tiles,
        tex,
    );
    paint_overlays(painter, rect, project, time, Some(camera), tex);
    need
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::{CameraStop, Ease};
    use std::sync::LazyLock;

    fn keyed_pin_project(layer: Layer) -> Project {
        let mut project = Project::default();
        project.layers.push(layer);
        for (time, value) in [(0.0, 0.2), (2.0, 0.8)] {
            project
                .meta_mut(0)
                .transform
                .x
                .insert(crate::keyframes::Keyframe {
                    time,
                    value,
                    ease: Ease::Linear,
                });
        }
        project
    }
    fn overlay_shapes(
        ctx: &egui::Context,
        project: &Project,
        time: f32,
    ) -> Vec<egui::epaint::ClippedShape> {
        let mut textures = TileTextures::new();
        let camera = Camera {
            center: [0.0, 0.0],
            zoom: 8.0,
            bearing: 0.0,
            pitch: 0.0,
        };
        let mut output = ctx.run_ui(Default::default(), |ui| {
            paint_overlays(
                ui.painter(),
                Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0)),
                project,
                time,
                Some(camera),
                &mut textures,
            )
        });
        output.textures_delta.clear();
        output.shapes
    }
    #[test]
    fn chart_colours_come_from_the_colour_presets() {
        let presets = &crate::project::SWATCHES;
        let neutral = |c: [u8; 3]| c[0] == c[1] && c[1] == c[2];
        // series default to red then orange
        assert_eq!(crate::project::hue(0), [255, 56, 60]);
        assert_eq!(crate::project::hue(1), [255, 141, 40]);
        let first = [255, 56, 60, 255];
        let slices: Vec<[u8; 3]> = (0..12)
            .map(|i| {
                let [r, g, b, _] = palette(i, first);
                [r, g, b]
            })
            .collect();
        for (i, c) in slices.iter().enumerate() {
            assert!(
                presets.contains(c),
                "slice {i} {c:?} is not a preset colour"
            );
            assert!(i == 0 || !neutral(*c), "slice {i} is grey/black/white");
        }
        // eleven colourful presets after the first: no repeats before they run out
        let mut unique = slices.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), 12);
    }

    #[test]
    fn media_callout_strokes_follow_the_visible_mesh_and_split_clock() {
        let ctx = egui::Context::default();
        for screen in [true, false] {
            let mut layer = crate::model_attachment::tests::image_layer([30, 225, 110, 255]);
            let Layer::Overlay {
                media,
                center,
                width_km,
                rotation,
                end,
                ..
            } = &mut layer
            else {
                panic!()
            };
            *center = [0., 0.];
            *width_km = 100.;
            *rotation = 23.;
            *end = 4.;
            media.screen = screen;
            media.pos = [0.45, 0.3];
            media.width = 0.3;
            media.height = 0.2;
            media.fit = crate::media::Fit::Cover;
            media.callout_frame = crate::media::CalloutFrame {
                visible: true,
                color: [245, 90, 70],
                width: 4.,
                leader: crate::media::LeaderStyle::MovingDashes,
                screen_anchor: [0.4, 0.8],
                map_anchor: Some([0.0, -0.9]),
            };
            let mut original = Project {
                layers: vec![layer],
                duration: 4.,
                ..Default::default()
            };
            original.background.map = false;
            let strokes = |project: &Project, time| {
                overlay_shapes(&ctx, project, time)
                    .into_iter()
                    .filter_map(|shape| match shape.shape {
                        Shape::LineSegment { points, stroke }
                            if stroke.color == Color32::from_rgb(245, 90, 70) =>
                        {
                            Some(points)
                        }
                        _ => None,
                    })
                    .collect::<Vec<_>>()
            };
            let at_one = strokes(&original, 1.);
            assert!(at_one.len() > if screen { 4 } else { 32 });
            assert_ne!(at_one, strokes(&original, 1.12));
            let mut cut = original.clone();
            assert!(crate::timeline::split_layer(&mut cut, 0, 0.8));
            assert_eq!(at_one, strokes(&cut, 1.));
            let Layer::Overlay { media, .. } = &mut original.layers[0] else {
                panic!()
            };
            media.callout_frame = Default::default();
            assert!(strokes(&original, 1.).is_empty());
        }
    }
    #[test]
    fn dateline_route_does_not_draw_across_greenwich() {
        let view = View::new(
            &Camera {
                center: [0.0, 0.0],
                zoom: 5.0,
                bearing: 0.0,
                pitch: 0.0,
            },
            [800.0, 600.0],
            false,
        );
        let pts = route_screen_points(
            &view,
            Pos2::ZERO,
            &[[179.0, 0.0], [-179.0, 0.0]],
            false,
            1.0,
        );
        assert_eq!(pts.len(), 2);
        assert!(pts[0].distance(pts[1]) < 40.0, "{pts:?}");
    }
    #[test]
    fn split_keeps_animation_counter_and_fitted_clock_frames() {
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::theme::fonts());
        for callout in [false, true] {
            let mut original = Project::default();
            let mut layer = if callout {
                Layer::new_callout_from(&crate::project::CALLOUTS[6], [0.0, 0.0])
            } else {
                Layer::new_text_fx(&crate::project::TEXT_FX[0], [0.5, 0.5])
            };
            crate::timeline::set_span(&mut layer, 0.0, 6.0);
            if let Layer::TextFx { count, .. } = &mut layer {
                *count = Some(crate::project::CountUp {
                    from: 0.0,
                    to: 100.0,
                    dur: 5.0,
                    decimals: 1,
                    prefix: String::new(),
                    suffix: String::new(),
                    thousands: false,
                });
            }
            original.layers.push(layer);
            original.meta_mut(0).timing = Some(crate::timing::ClipTiming::default());
            let mut cut = original.clone();
            assert!(crate::timeline::split_layer(&mut cut, 0, 3.0));
            for time in [2.9, 3.0, 3.1] {
                let before = overlay_shapes(&ctx, &original, time);
                let after = overlay_shapes(&ctx, &cut, time);
                assert!(
                    before == after,
                    "split changes frame at {time}, callout={callout}"
                );
            }
            let mut trimmed = original.clone();
            assert!(crate::timeline::trim_before(&mut trimmed, 2.0));
            assert!(
                overlay_shapes(&ctx, &original, 2.5) == overlay_shapes(&ctx, &trimmed, 0.5),
                "trim restarts clock, callout={callout}"
            );
        }
    }

    #[test]
    fn title_counter_keeps_its_caption_and_original_clock_after_cuts() {
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::theme::fonts());
        let layer = Layer::new_title("Original\nTrips in Myanmar".into(), [0.5, 0.5], 0.);
        let mut saved = serde_json::to_value(layer).unwrap();
        saved["count"] = serde_json::json!({
            "from": 1000., "to": 3000., "dur": 2., "decimals": 2,
            "prefix": "$", "suffix": " total", "thousands": true
        });
        let layer: Layer = serde_json::from_value(saved).unwrap();
        let mut project = Project {
            layers: vec![layer],
            ..Default::default()
        };
        project.ensure_ids();
        let middle = overlay_shapes(&ctx, &project, 1.);
        assert!(
            middle
                .iter()
                .any(|item| matches!(&item.shape, Shape::Text(text)
            if text.galley.job.text == "$2,000.00 total\nTrips in Myanmar"))
        );
        let finished = overlay_shapes(&ctx, &project, 2.5);
        assert!(
            finished
                .iter()
                .any(|item| matches!(&item.shape, Shape::Text(text)
            if text.galley.job.text == "$3,000.00 total\nTrips in Myanmar"))
        );
        let mut split = project.clone();
        assert!(crate::timeline::split_layer(&mut split, 0, 0.75));
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("title-counter.omv.json");
        crate::project::save(&split, &path).unwrap();
        let loaded = crate::project::load(&path).unwrap();
        assert_eq!(middle, overlay_shapes(&ctx, &loaded, 1.));
        assert!(crate::timeline::trim_before(&mut project, 0.75));
        assert_eq!(middle, overlay_shapes(&ctx, &project, 0.25));
    }

    #[test]
    fn standard_title_applies_case_and_underlines_each_visible_line() {
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::theme::fonts());
        let original = Layer::new_title("mYANmar\nrIVER Trips".into(), [0.5, 0.5], 0.);
        let mut saved = serde_json::to_value(original).unwrap();
        saved["case"] = serde_json::json!("Title");
        saved["text_style"]["underline"] = serde_json::json!(true);
        let layer: Layer = serde_json::from_value(saved).unwrap();
        let project = Project {
            layers: vec![layer],
            ..Default::default()
        };
        let shapes = overlay_shapes(&ctx, &project, 1.);
        assert!(
            shapes
                .iter()
                .any(|item| matches!(&item.shape, Shape::Text(text)
            if text.galley.job.text == "Myanmar\nRiver Trips"
            && text.galley.job.sections.iter().all(|section| section.format.underline.width > 0.)))
        );
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("title-style.omv.json");
        crate::project::save(&project, &path).unwrap();
        let loaded = crate::project::load(&path).unwrap();
        assert!(shapes == overlay_shapes(&ctx, &loaded, 1.));
        let Layer::Title { text, .. } = &loaded.layers[0] else {
            unreachable!()
        };
        assert_eq!(text, "mYANmar\nrIVER Trips");
    }

    #[test]
    fn text_lighting_keeps_extrusion_glow_and_shadow_behind_the_face() {
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::theme::fonts());
        for fx in [false, true] {
            let mut layer = if fx {
                Layer::new_text_fx(&crate::project::TEXT_FX[0], [0.5, 0.5])
            } else {
                Layer::new_title("Bangkok".into(), [0.5, 0.5], 0.)
            };
            if let Layer::Title { color, .. } | Layer::TextFx { color, .. } = &mut layer {
                *color = [255; 4];
            }
            let mut saved = serde_json::to_value(&layer).unwrap();
            saved["lighting"] = serde_json::json!({
                "depth": 36., "direction": 0., "side": [255, 0, 0, 255],
                "shadow": { "offset": [0., 32.], "radius": 0., "colour": [0, 255, 0, 255] },
                "glow": { "radius": 12., "colour": [0, 0, 255, 255] }
            });
            let lit: Layer = serde_json::from_value(saved).unwrap();
            let project = Project {
                layers: vec![lit],
                ..Default::default()
            };
            let shapes = overlay_shapes(&ctx, &project, 1.5);
            let mut has_blue = false;
            let mut red_x = f32::NEG_INFINITY;
            let mut green_y = f32::NEG_INFINITY;
            let mut face = Rect::NOTHING;
            for item in &shapes {
                if let Shape::Mesh(mesh) = &item.shape {
                    for vertex in &mesh.vertices {
                        let c = vertex.color;
                        if c.r() > 10 && c.g() == 0 && c.b() == 0 {
                            red_x = red_x.max(vertex.pos.x);
                        }
                        if c.r() == 0 && c.g() > 10 && c.b() == 0 {
                            green_y = green_y.max(vertex.pos.y);
                        }
                        if c.r() == 0 && c.g() == 0 && c.b() > 0 {
                            has_blue = true;
                        }
                        if c == Color32::WHITE {
                            face.extend_with(vertex.pos);
                        }
                    }
                }
            }
            assert!(
                has_blue && face.is_positive(),
                "Missing glow or face, TextFX={fx}"
            );
            assert!(
                red_x > face.right() + 10.,
                "The side should extend to the right"
            );
            assert!(
                green_y > face.bottom() + 10.,
                "The shadow should extend downwards"
            );
        }
    }

    #[test]
    fn saved_text_gradient_colours_only_the_foreground_and_preserves_its_alpha() {
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::theme::fonts());
        for fx in [false, true] {
            let mut layer = if fx {
                Layer::new_text_fx(&crate::project::TEXT_FX[0], [0.5, 0.5])
            } else {
                Layer::new_title("Yangon".into(), [0.5, 0.5], 0.)
            };
            if let Layer::Title {
                background, color, ..
            }
            | Layer::TextFx {
                accent: background,
                color,
                ..
            } = &mut layer
            {
                *background = [30, 55, 80, 255];
                color[3] = 160;
            }
            let mut saved = serde_json::to_value(&layer).unwrap();
            saved["gradient"] = serde_json::json!({
                "start": [255, 40, 10, 255], "end": [15, 80, 255, 255], "angle": 0.
            });
            let filled: Layer = serde_json::from_value(saved).unwrap();
            let project = Project {
                layers: vec![filled],
                ..Default::default()
            };
            let shapes = overlay_shapes(&ctx, &project, 1.5);
            let mut warm = vec![];
            let mut cool = vec![];
            for item in &shapes {
                if let Shape::Mesh(mesh) = &item.shape {
                    for vertex in &mesh.vertices {
                        if vertex.color.a() == 160 {
                            if vertex.color.r() > vertex.color.b() {
                                warm.push(vertex.pos.x);
                            }
                            if vertex.color.b() > vertex.color.r() {
                                cool.push(vertex.pos.x);
                            }
                        }
                    }
                }
            }
            assert!(
                !warm.is_empty() && !cool.is_empty(),
                "Missing gradient glyphs, TextFX={fx}"
            );
            assert!(
                warm.iter().sum::<f32>() / (warm.len() as f32)
                    < cool.iter().sum::<f32>() / cool.len() as f32
            );
            if !fx {
                assert!(
                    shapes
                        .iter()
                        .any(|item| matches!(&item.shape, Shape::Rect(background)
                    if background.fill == Color32::from_rgb(30, 55, 80)))
                );
            }
        }
    }

    #[test]
    fn rotated_title_perspective_warps_the_text_and_its_background_as_one_plane() {
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::theme::fonts());
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(800., 600.));
        let view = View::new(
            &Camera {
                center: [100.5, 13.75],
                zoom: 10.,
                bearing: 0.,
                pitch: 0.,
            },
            [800., 600.],
            false,
        );
        let mut title = Layer::new_title("Bangkok".into(), [0.5, 0.5], 0.);
        let Layer::Title {
            rotation,
            background,
            size,
            ..
        } = &mut title
        else {
            unreachable!()
        };
        *rotation = 20.;
        *background = [24, 120, 155, 255];
        *size = 96.;
        let mut saved = serde_json::to_value(&title).unwrap();
        saved["warp"] = serde_json::json!({
            "corners": [[0.36, 0.15], [1.36, 0.24], [1.41, 0.95], [0.4, 1.01]]
        });
        let warped: Layer = serde_json::from_value(saved).unwrap();
        let render = |layer: &Layer| {
            let mut bounds = None;
            let mut frame = ctx.run_ui(Default::default(), |ui| {
                bounds = paint_title(ui.painter(), &view, rect, 1., layer, None);
            });
            frame.textures_delta.clear();
            (bounds.unwrap(), frame.shapes)
        };
        let plain = render(&title);
        let distorted = render(&warped);
        assert!(distorted.0.center().x > plain.0.center().x + 15.);
        assert!(distorted.1 != plain.1);
        assert!(
            distorted
                .1
                .iter()
                .any(|item| matches!(&item.shape, Shape::Mesh(mesh)
            if mesh.vertices.iter().any(|vertex| vertex.color == Color32::from_rgb(24, 120, 155))))
        );
    }

    #[test]
    fn keyed_text_pins_at_the_sampled_position() {
        let mut project =
            keyed_pin_project(Layer::new_text_fx(&crate::project::TEXT_FX[0], [0.2, 0.5]));
        let view = View::new(
            &Camera {
                center: [0.0, 0.0],
                zoom: 8.0,
                bearing: 0.0,
                pitch: 0.0,
            },
            [800.0, 600.0],
            false,
        );
        pin_animated_title(&mut project, 0, &view, vec2(800.0, 600.0), true, 1.0);
        let Layer::TextFx {
            anchor: Some(anchor),
            ..
        } = project.layers[0]
        else {
            panic!()
        };
        let screen = view.project(to_world(anchor)).unwrap();
        assert!((screen[0] - 400.0).abs() < 0.01, "{screen:?}");
    }
    #[test]
    fn keyed_text_unpins_without_jumping_to_old_screen_track() {
        let mut project =
            keyed_pin_project(Layer::new_text_fx(&crate::project::TEXT_FX[0], [0.2, 0.5]));
        let view = View::new(
            &Camera {
                center: [0.0, 0.0],
                zoom: 8.0,
                bearing: 0.0,
                pitch: 0.0,
            },
            [800.0, 600.0],
            false,
        );
        if let Layer::TextFx { anchor, .. } = &mut project.layers[0] {
            *anchor = view.unproject([560.0, 300.0]).map(crate::geo::to_lonlat);
        }
        pin_animated_title(&mut project, 0, &view, vec2(800.0, 600.0), false, 1.0);
        let Layer::TextFx { pos, .. } = project.meta(0).transform.evaluate(&project.layers[0], 1.0)
        else {
            panic!()
        };
        assert!((pos[0] - 0.7).abs() < 0.0001, "{pos:?}");
    }

    #[test]
    fn keyed_title_unpins_at_the_playhead_even_after_the_track_hits_the_frame_edge() {
        let mut project = keyed_pin_project(Layer::new_title("Title".into(), [0.2, 0.5], 0.0));
        let size = vec2(800.0, 600.0);
        let view = View::new(
            &Camera {
                center: [0., 0.],
                zoom: 8.,
                bearing: 0.,
                pitch: 0.,
            },
            [size.x, size.y],
            false,
        );
        let time = 1.0;
        pin_animated_title(&mut project, 0, &view, size, true, time);
        let Layer::Title { anchor, .. } = &mut project.layers[0] else {
            panic!()
        };
        let screen = view.project(to_world(anchor.unwrap())).unwrap();
        assert!((screen[0] - 400.0).abs() < 0.01, "{screen:?}");
        *anchor = view.unproject([760.0, 300.0]).map(to_lonlat);
        pin_animated_title(&mut project, 0, &view, size, false, time);

        let Some(Layer::Title {
            pos, anchor: None, ..
        }) = project.render_text_layer(0, time)
        else {
            panic!("Missing unpinned title")
        };
        assert!((pos[0] - 0.95).abs() < 1e-4, "{pos:?}");
        assert_eq!(project.meta(0).transform.x.keys.last().unwrap().value, 1.0);
    }

    #[test]
    fn inline_wrapping_title_grows_down_from_its_authored_origin() {
        let ctx = egui::Context::default();
        let canvas = Rect::from_min_size(Pos2::ZERO, vec2(640.0, 480.0));
        let view = View::new(&FALLBACK_CAM, canvas.size().into(), false);
        let mut title = Layer::new_title(
            "Northern Thailand · Chiang Mai · Mae Hong Son".into(),
            [0.25, 0.25],
            0.18,
        );
        if let Layer::Title {
            origin_top_left,
            anim,
            ..
        } = &mut title
        {
            *origin_top_left = true;
            *anim = TextAnim::None;
        }
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let wrapped = compose_title(ui.painter(), &view, canvas, 1.0, &title, None, false)
                .unwrap()
                .0;
            let Layer::Title { width, .. } = &mut title else {
                unreachable!()
            };
            *width = 0.0;
            let point = compose_title(ui.painter(), &view, canvas, 1.0, &title, None, false)
                .unwrap()
                .0;
            assert_eq!(wrapped.min, point.min);
            assert!(wrapped.height() > point.height());
            assert!(wrapped.width() < point.width());
        });
        out.textures_delta.clear();
    }

    #[test]
    fn overlay_corners_match_width_and_rotation() {
        // 100 km wide at the equator is 100 / 40075 of the world; a square image is as tall
        let [tl, tr, br, _] = overlay_corners([0.0, 0.0], 100.0, 1.0, 0.0);
        assert!(((tr[0] - tl[0]) - 100.0 / 40_075.017).abs() < 1e-9);
        assert!(((br[1] - tr[1]) - (tr[0] - tl[0])).abs() < 1e-9);
        // at 60 degrees north the same width spans twice the world units
        let [a, b, ..] = overlay_corners([0.0, 60.0], 100.0, 1.0, 0.0);
        assert!(((b[0] - a[0]) / (tr[0] - tl[0]) - 2.0).abs() < 1e-3);
        // 90 degrees turns the top edge vertical
        let [r0, r1, ..] = overlay_corners([0.0, 0.0], 100.0, 0.5, 90.0);
        assert!((r1[0] - r0[0]).abs() < 1e-12 && r1[1] > r0[1]);
    }

    #[test]
    fn zoom_scaled_cards_double_per_level_within_limits() {
        assert_eq!(zoom_factor(8.0, 8.0), 1.0);
        assert_eq!(zoom_factor(9.0, 8.0), 2.0);
        assert_eq!((zoom_factor(2.0, 8.0), zoom_factor(14.0, 8.0)), (0.3, 2.5));
    }

    #[test]
    fn ground_frame_is_identity_flat_and_squashed_when_tilted() {
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(1920.0, 1080.0));
        let cam = Camera {
            center: [96.0, 20.0],
            zoom: 8.0,
            bearing: 0.0,
            pitch: 0.0,
        };
        let (_, jx, jy) = ground_frame(
            &View::new(&cam, [1920.0, 1080.0], false),
            rect,
            [96.0, 20.0],
        )
        .unwrap();
        assert!(
            (jx - vec2(1.0, 0.0)).length() < 0.02 && (jy - vec2(0.0, 1.0)).length() < 0.02,
            "{jx:?} {jy:?}"
        );
        let tilted = Camera { pitch: 50.0, ..cam };
        let (_, jx, jy) = ground_frame(
            &View::new(&tilted, [1920.0, 1080.0], false),
            rect,
            [96.0, 20.0],
        )
        .unwrap();
        assert!(
            jy.length() < 0.8 && jx.length() > 0.9,
            "tilt squashes north-south only: {jx:?} {jy:?}"
        );
        let turned = Camera {
            bearing: 90.0,
            ..cam
        };
        let (_, jx, _) = ground_frame(
            &View::new(&turned, [1920.0, 1080.0], false),
            rect,
            [96.0, 20.0],
        )
        .unwrap();
        assert!(jx.y.abs() > 0.9, "a turned map turns the marker: {jx:?}");
    }

    #[test]
    fn marker_animations_start_hidden_and_settle() {
        for anim in [
            MarkerAnim::None,
            MarkerAnim::Fade,
            MarkerAnim::Pop,
            MarkerAnim::Drop,
            MarkerAnim::Grow,
            MarkerAnim::Pulse,
        ] {
            assert_eq!(
                marker_motion(anim, -0.1),
                (0.0, 0.0, 0.0),
                "{anim:?} hidden before its time"
            );
            let (k, a, d) = marker_motion(anim, MARKER_IN + 0.1);
            assert!(
                (k - 1.0).abs() < 1e-4 && (a - 1.0).abs() < 1e-4 && d.abs() < 1e-4,
                "{anim:?} settled: {k} {a} {d}"
            );
        }
        assert_eq!(
            marker_motion(MarkerAnim::None, 0.0),
            (1.0, 1.0, 0.0),
            "None shows at once"
        );
        assert!(
            marker_motion(MarkerAnim::Drop, 0.05).2 > 0.5,
            "Drop starts high"
        );
        assert!((out_bounce(1.0) - 1.0).abs() < 1e-5);
    }

    #[test]
    fn pie_slices_never_repeat_a_neighbour_colour() {
        let first = [0x5c, 0xc8, 0xf5, 255];
        let cols: Vec<_> = (0..8).map(|i| palette(i, first)).collect();
        for w in cols.windows(2) {
            assert_ne!(w[0], w[1]);
        }
        assert!(cols[1..].iter().all(|c| *c != first));
    }

    #[test]
    fn chart_numbers_are_short() {
        assert_eq!(
            (
                short_num(12.0),
                short_num(12.5),
                short_num(15300.0),
                short_num(2_400_000.0)
            ),
            ("12".into(), "12.5".into(), "15.3k".into(), "2.4M".into())
        );
    }

    #[test]
    fn pop_in_overshoots_then_settles() {
        assert!(out_back(0.0).abs() < 1e-6 && (out_back(1.0) - 1.0).abs() < 1e-6);
        assert!(
            (0..=10)
                .map(|i| out_back(i as f32 / 10.0))
                .fold(0.0, f32::max)
                > 1.0
        );
    }

    const ROUTE: [LonLat; 3] = [[-10.0, 0.0], [0.0, 5.0], [10.0, 0.0]];

    fn v() -> View {
        View::new(
            &Camera {
                center: [0.0, 0.0],
                zoom: 3.0,
                bearing: 0.0,
                pitch: 0.0,
            },
            [800.0, 600.0],
            false,
        )
    }
    fn stop(t: f32, style: Option<MapStyle>, labels: Option<bool>) -> CameraStop {
        CameraStop {
            t,
            hold: 0.0,
            ease: Ease::Linear,
            cam: FALLBACK_CAM,
            style,
            labels,
            dim: 0.0,
            transition: Default::default(),
            zoom_delay: 0.0,
            zoom_dur: None,
            camera_phase: None,
        }
    }
    fn p_dissolve() -> Project {
        Project {
            style: MapStyle::Satellite,
            stops: vec![stop(0.0, None, None), stop(4.0, Some(MapStyle::Dark), None)],
            ..Default::default()
        }
    }
    fn p_labels_off() -> Project {
        Project {
            style: MapStyle::Light,
            labels: false,
            ..Default::default()
        }
    }
    static CACHE_DIR: LazyLock<std::path::PathBuf> =
        LazyLock::new(|| std::env::temp_dir().join(format!("omv-scene-{}", std::process::id())));
    // Keys carry the real style URLs, so nothing is ever fetched from this cache's own templates;
    // tiles stay Loading (grey) because get() never blocks.
    fn offline_cache() -> TileCache {
        TileCache::without_workers(CACHE_DIR.clone())
    }
    fn run(project: &Project, t: f32, tex: &mut TileTextures, ctx: &egui::Context) -> Vec<TileKey> {
        let cache = offline_cache();
        let mut need = vec![];
        ctx.run_ui(Default::default(), |ui| {
            need = paint(ui.painter(), ui.max_rect(), project, t, None, &cache, tex)
        })
        .textures_delta
        .clear();
        need
    }
    #[test]
    fn hidden_labels_suppress_camera_names_independently_of_borders() {
        let cache = offline_cache();
        cache.set_mode(crate::tiles::Mode::Auto);
        let ctx = egui::Context::default();
        let mut tex = TileTextures::new();
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(960., 540.));
        for style in MapStyle::PICKER {
            for show in [false, true] {
                let project = Project {
                    style, labels: false, map_borders: show, satellite_countries: show,
                    stops: vec![stop(0., None, Some(true))],
                    ..Default::default()
                };
                let mut keys = vec![];
                let frame = crate::theme::test_frame(&ctx, egui::RawInput { screen_rect: Some(rect), ..Default::default() }, |ui| {
                    keys = paint_map(ui.painter(), rect, &project, 0., Some(crate::app::START), &cache, &mut tex);
                });
                assert!(!frame.shapes.iter().any(|s| matches!(s.shape, Shape::Text(_))), "{style:?}");
                assert!(!keys.iter().any(|k| Some(k.url) == style.labels_url()));
                if !matches!(style, MapStyle::Light | MapStyle::Dark) {
                    assert_eq!(keys.iter().any(|k| k.url == crate::regional_atlas::COUNTRIES), show, "{style:?}");
                }
            }
        }
    }

    #[test]
    fn satellite_failure_leaves_the_atlas_visible_and_recovery_restores_imagery() {
        let cache = offline_cache();
        cache.set_mode(crate::tiles::Mode::Auto);
        let project = Project { style: MapStyle::Satellite, labels: false, ..Default::default() };
        let ctx = egui::Context::default();
        let mut tex = TileTextures::new();
        let mut render = || {
            let mut keys = vec![];
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(480., 320.))),
                ..Default::default()
            };
            let out = crate::theme::test_frame(&ctx, input, |ui| {
                keys = paint_map(ui.painter(), ui.max_rect(), &project, 0., Some(crate::app::START), &cache, &mut tex);
            });
            let meshes = out.shapes.into_iter().filter_map(|s| match s.shape {
                Shape::Mesh(m) => Some(m.texture_id),
                _ => None,
            }).collect::<Vec<_>>();
            (keys, meshes)
        };
        let keys = render().0;
        let (local, imagery): (Vec<_>, _) = keys.into_iter().partition(|k| k.url.starts_with("bundled:"));
        assert!(!local.is_empty() && !imagery.is_empty());
        for key in local {
            cache.insert_ready(key, std::sync::Arc::new(crate::regional_atlas::render(key).unwrap()));
        }
        for &key in &imagery {
            cache.insert_failed(key);
        }
        let offline = render().1;
        assert!(!offline.is_empty() && !offline.contains(&TextureId::default()));
        for key in imagery {
            cache.insert_ready(key, std::sync::Arc::new(egui::ColorImage::filled([2, 2], Color32::GREEN)));
        }
        assert!(render().1.len() > offline.len());
    }

    #[test]
    fn regional_start_view_covers_both_countries_and_paints_quickly() {
        let cam = crate::app::START;
        for size in [[1920., 1080.], [1080., 1920.], [1080., 1080.]] {
            let view = View::new(&cam, size, false);
            for point in [
                [96.16, 16.77],
                [100.50, 13.75],
                [97.19, 27.33],
                [98.39, 7.88],
                [92.90, 20.14],
                [104.86, 15.24],
            ] {
                let [x, y] = view.project(to_world(point)).unwrap();
                assert!(
                    (0. ..=size[0]).contains(&x) && (0. ..=size[1]).contains(&y),
                    "{point:?} is outside {size:?}"
                );
            }
        }
        let ctx = egui::Context::default();
        let (cache, mut tex) = (offline_cache(), TileTextures::new());
        let t0 = std::time::Instant::now();
        let mut need = vec![];
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 700.0))),
            ..Default::default()
        };
        ctx.run_ui(input, |ui| {
            need = paint(
                ui.painter(),
                ui.max_rect(),
                &Project::default(),
                0.0,
                Some(cam),
                &cache,
                &mut tex,
            )
        })
        .textures_delta
        .clear();
        assert!(t0.elapsed().as_secs_f32() < 2.0, "took {:?}", t0.elapsed());
        assert!(!need.is_empty() && need.len() < 200, "{} tiles", need.len());
    }

    #[test]
    fn pinned_title_follows_the_map() {
        let size = Vec2::new(800.0, 600.0);
        let mut l = Layer::new_title("T".into(), [0.25, 0.5], 0.0);
        pin_title(&mut l, &v(), size, true);
        let Layer::Title {
            anchor: Some(a), ..
        } = l
        else {
            panic!("pinned")
        };
        assert!(
            a[0] < -1.0 && a[1].abs() < 0.01,
            "left of centre on the equator: {a:?}"
        );
        // the camera pans east, so the pinned point (and the box) slides further left
        let east = View::new(
            &Camera {
                center: [10.0, 0.0],
                zoom: 3.0,
                bearing: 0.0,
                pitch: 0.0,
            },
            [800.0, 600.0],
            false,
        );
        pin_title(&mut l, &east, size, false);
        let Layer::Title { anchor, pos, .. } = l else {
            panic!()
        };
        assert!(
            anchor.is_none() && pos[0] < 0.24 && (pos[1] - 0.5).abs() < 0.01,
            "unpinned where it now shows: {pos:?}"
        );
    }

    #[test]
    fn screen_arrow_pin_toggle_and_full_composition_transform() {
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0));
        let view = View::new(
            &Camera {
                center: [0.0, 0.0],
                zoom: 3.0,
                bearing: 0.0,
                pitch: 0.0,
            },
            [800.0, 600.0],
            false,
        );
        let mut layer = Layer::new_arrow([-2.0, 0.0], [2.0, 0.0]);
        let original = arrow_layer_ends(&layer, &view, rect).unwrap();
        pin_title(&mut layer, &view, rect.size(), false);
        let screen = arrow_layer_ends(&layer, &view, rect).unwrap();
        assert!(screen.0.distance(original.0) < 0.01 && screen.1.distance(original.1) < 0.01);
        pin_title(&mut layer, &view, rect.size(), true);
        let pinned = arrow_layer_ends(&layer, &view, rect).unwrap();
        assert!(pinned.0.distance(original.0) < 0.01 && pinned.1.distance(original.1) < 0.01);
        if let Layer::Arrow {
            screen,
            scale,
            rotation,
            ..
        } = &mut layer
        {
            *screen = Some([[0.25, 0.5], [0.75, 0.5]]);
            *scale = 0.5;
            *rotation = 90.0;
        }
        let (a, b) = arrow_layer_ends(&layer, &view, rect).unwrap();
        assert!(a.distance(pos2(400.0, 200.0)) < 0.01 && b.distance(pos2(400.0, 400.0)) < 0.01);
    }

    #[test]
    fn frame_route_conversion_transform_and_reveal_use_screen_distance() {
        let size = vec2(800., 600.);
        let rect = Rect::from_min_size(Pos2::ZERO, size);
        let view = View::new(
            &Camera {
                center: [0., 0.],
                zoom: 4.,
                bearing: 0.,
                pitch: 0.,
            },
            [800., 600.],
            false,
        );
        let mut layer = Layer::new_route(vec![[-5., 0.], [0., 5.], [5., 0.]], false);
        let before = route_layer_points(&view, rect, &layer).unwrap();
        pin_title(&mut layer, &view, size, false);
        let after = route_layer_points(&view, rect, &layer).unwrap();
        assert_eq!(before.len(), after.len());
        for (a, b) in before.iter().zip(&after) {
            assert!(a.distance(*b) < 0.01);
        }
        pin_title(&mut layer, &view, size, true);
        for (a, b) in before
            .iter()
            .zip(route_layer_points(&view, rect, &layer).unwrap())
        {
            assert!(a.distance(b) < 0.01);
        }
        for flight in [false, true] {
            let mut curved = Layer::new_route(vec![[-5., 0.], [0., 5.], [5., 0.]], flight);
            if let Layer::Route { curve, .. } = &mut curved {
                *curve = vec![[1., 2.], [2., 0.], [1., -2.]];
            }
            let before = route_layer_points(&view, rect, &curved).unwrap();
            pin_title(&mut curved, &view, size, false);
            let after = route_layer_points(&view, rect, &curved).unwrap();
            assert_eq!(before.len(), after.len());
            for (a, b) in before.iter().zip(after) {
                assert!(a.distance(b) < 0.02);
            }
        }
        let globe = View::new(
            &Camera {
                center: [0., 0.],
                zoom: 2.,
                bearing: 0.,
                pitch: 0.,
            },
            [800., 600.],
            true,
        );
        let mut invisible = Layer::new_route(vec![[0., 0.], [180., 0.]], false);
        let original = invisible.clone();
        pin_title(&mut invisible, &globe, size, false);
        assert_eq!(invisible, original);
        let points = vec![pos2(0., 0.), pos2(100., 0.), pos2(100., 300.)];
        assert_eq!(
            frame_route_visible(&points, 0.5, RouteExit::None, 0.),
            vec![pos2(0., 0.), pos2(100., 0.), pos2(100., 100.)]
        );
        assert_eq!(
            frame_route_visible(&points, 1., RouteExit::Retract, 0.5),
            vec![pos2(100., 100.), pos2(100., 300.)]
        );
        if let Layer::Route {
            screen,
            scale,
            rotation,
            ..
        } = &mut layer
        {
            *screen = Some(vec![[0.2, 0.3], [0.4, 0.3]]);
            *scale = 2.;
            *rotation = 90.;
        }
        let points = route_layer_points(&view, rect, &layer).unwrap();
        assert!(
            points[0].distance(pos2(240., 20.)) < 0.01
                && points[1].distance(pos2(240., 340.)) < 0.01
        );
    }

    #[test]
    fn marker_exit_modes_keep_legacy_fades_and_zoom_the_full_marker() {
        use crate::project::MarkerExit;

        assert_eq!(marker_exit_motion(None, 5.5, 1., 6., 1.), (0.5, 1.));
        assert_eq!(
            marker_exit_motion(Some(MarkerExit::None), 5.5, 1., 6., 1.),
            (1., 1.)
        );
        assert_eq!(
            marker_exit_motion(Some(MarkerExit::ZoomOut), 5.5, 1., 6., 1.),
            (1., 0.5)
        );
        assert_eq!(
            marker_exit_motion(Some(MarkerExit::ZoomOut), 6., 1., 6., 1.),
            (1., 0.)
        );
        assert_eq!(
            marker_exit_motion(Some(MarkerExit::ZoomOut), 4., 1., 6., 1.),
            (1., 1.)
        );
        assert_eq!(
            marker_exit_motion(Some(MarkerExit::ZoomOut), 6., 1., 6., 0.),
            (1., 1.)
        );
    }

    #[test]
    fn marker_exit_uses_bounded_duration_and_zero_keeps_legacy_opacity() {
        assert_eq!(marker_exit(5.5, 1., 6., 1.), 0.5);
        assert_eq!(marker_exit(6., 1., 6., 1.), 0.);
        assert_eq!(marker_exit(4., 1., 6., 1.), 1.);
        assert_eq!(marker_exit(1., 0., 2., 10.), 0.5);
        assert_eq!(marker_exit(2., 0., 2., 0.), 1.);
    }

    #[test]
    fn badge_hits_follow_drop_rotation_and_ground_projection() {
        let camera = Camera {
            center: [96.16, 16.78],
            zoom: 12.0,
            bearing: 24.0,
            pitch: 55.0,
        };
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(1080.0, 1080.0));
        let view = View::new(&camera, rect.size().into(), false);
        let mut marker = Layer::new_marker(camera.center, String::new(), [255; 4], 0.0);
        let Layer::Marker {
            badge,
            rotation,
            size,
            flat,
            anim,
            ..
        } = &mut marker
        else {
            panic!()
        };
        badge.shape = crate::marker_badge::ShapeKind::Diamond;
        *rotation = 22.0;
        *size = 195.0;
        *flat = true;
        *anim = MarkerAnim::Drop;
        let pose = marker_pose(&marker, &view, rect, 0.12, 2.0).unwrap();
        let r = pose.radius;
        let inside = pose.screen(pose.center + vec2(r * 0.44, r * 0.28));
        let outside = pose.screen(pose.center + vec2(r * 0.82, r * 0.82));
        assert!(marker_hit(&marker, &view, rect, 0.12, 2.0, inside));
        assert!(!marker_hit(&marker, &view, rect, 0.12, 2.0, outside));
        assert!(!marker_hit(&marker, &view, rect, 0.0, 2.0, inside));
        let (center, _) = marker_outline(&marker, &view, rect, 0.12, 2.0).unwrap();
        assert!(center.distance(marker_anchor(&marker, &view, rect).unwrap()) > 15.0);
    }

    #[test]
    fn marker_pin_toggle_preserves_visible_anchor() {
        let size = vec2(800., 600.);
        let rect = Rect::from_min_size(Pos2::ZERO, size);
        let view = View::new(
            &Camera {
                center: [0., 0.],
                zoom: 4.,
                bearing: 0.,
                pitch: 0.,
            },
            [800., 600.],
            false,
        );
        let mut marker = Layer::new_marker([0., 5.], "Pin".into(), [255; 4], 0.0);
        let before = marker_anchor(&marker, &view, rect).unwrap();
        pin_title(&mut marker, &view, size, false);
        assert!(
            marker_anchor(&marker, &view, rect)
                .unwrap()
                .distance(before)
                < 0.001
        );
        pin_title(&mut marker, &view, size, true);
        assert!(
            marker_anchor(&marker, &view, rect)
                .unwrap()
                .distance(before)
                < 0.01
        );
    }

    #[test]
    fn callout_screen_pin_toggle_and_rotated_drag_preserve_visible_coordinates() {
        let view = View::new(
            &Camera {
                center: [0.0, 0.0],
                zoom: 3.0,
                bearing: 0.0,
                pitch: 0.0,
            },
            [800.0, 600.0],
            false,
        );
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0));
        let mut layer = Layer::new_callout_from(&crate::project::CALLOUTS[0], [2.0, 3.0]);
        let original = callout_anchor(&layer, &view, rect).unwrap();
        pin_title(&mut layer, &view, rect.size(), false);
        assert!(
            callout_anchor(&layer, &view, rect)
                .unwrap()
                .distance(original)
                < 0.001
        );
        pin_title(&mut layer, &view, rect.size(), true);
        assert!(
            callout_anchor(&layer, &view, rect)
                .unwrap()
                .distance(original)
                < 0.001
        );
        if let Layer::Callout {
            scale, rotation, ..
        } = &mut layer
        {
            *scale = 2.0;
            *rotation = 90.0;
        }
        let offset = callout_offset_delta(&layer, vec2(40.0, 20.0), 600.0);
        assert!((offset.x - 18.0).abs() < 0.001 && (offset.y + 36.0).abs() < 0.001);
    }

    #[test]
    fn reveal_clip_interpolates_image_uvs_and_vertex_colors() {
        let mut mesh = Mesh::with_texture(TextureId::Managed(42));
        mesh.vertices = vec![
            Vertex {
                pos: pos2(0.0, 0.0),
                uv: pos2(0.0, 0.0),
                color: Color32::RED,
            },
            Vertex {
                pos: pos2(2.0, 0.0),
                uv: pos2(1.0, 0.0),
                color: Color32::GREEN,
            },
            Vertex {
                pos: pos2(0.0, 2.0),
                uv: pos2(0.0, 1.0),
                color: Color32::BLUE,
            },
        ];
        mesh.indices = vec![0, 1, 2];
        let result =
            clip_composition_mesh(&mesh, Rect::from_min_max(pos2(1.0, 0.0), pos2(2.0, 2.0)));
        assert_eq!(result.texture_id, TextureId::Managed(42));
        assert_eq!(result.indices.len(), 3);
        let lower = result
            .vertices
            .iter()
            .find(|v| v.pos == pos2(1.0, 0.0))
            .unwrap();
        assert_eq!(lower.uv, pos2(0.5, 0.0));
        assert_eq!(lower.color.to_array(), [128, 128, 0, 255]);
        let upper = result
            .vertices
            .iter()
            .find(|v| v.pos == pos2(1.0, 1.0))
            .unwrap();
        assert_eq!(upper.uv, pos2(0.5, 0.5));
        assert_eq!(upper.color.to_array(), [0, 128, 128, 255]);
    }

    #[test]
    fn composition_reveal_clips_triangles_before_rotation() {
        let ctx = egui::Context::default();
        let clip = Rect::from_min_max(pos2(100.0, 100.0), pos2(300.0, 300.0));
        let mut out = ctx.run_ui(Default::default(), |ui| {
            let p = ui.painter().with_clip_rect(clip);
            let first = p.add(Shape::Noop);
            p.with_clip_rect(Rect::from_min_max(pos2(210.0, 200.0), pos2(230.0, 220.0)))
                .rect_filled(
                    Rect::from_min_max(pos2(200.0, 200.0), pos2(240.0, 220.0)),
                    0.0,
                    Color32::WHITE,
                );
            transform_box(&p, first, clip, pos2(200.0, 200.0), 1.0, 90.0);
        });
        out.textures_delta.clear();
        let primitives = ctx.tessellate(out.shapes, out.pixels_per_point);
        let mut vertices = 0;
        for item in primitives {
            assert_eq!(
                item.clip_rect, clip,
                "reveal clip must be baked before turning"
            );
            if let egui::epaint::Primitive::Mesh(mesh) = item.primitive {
                for v in mesh.vertices {
                    vertices += 1;
                    assert!(
                        v.pos.y >= 209.99 && v.pos.y <= 230.01,
                        "rotated reveal spill: {:?}",
                        v.pos
                    );
                }
            }
        }
        assert!(vertices > 0);
    }

    #[test]
    fn basic_callouts_draw_selected_leader_and_can_hide_the_connector() {
        use crate::project::Leader;
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0));
        let view = View::new(&FALLBACK_CAM, rect.size().into(), false);
        let draw = |style, selected_leader| {
            let mut layer = Layer::new_callout_from(&crate::project::CALLOUTS[0], [0.0, 0.0]);
            let Layer::Callout {
                screen_anchor,
                offset,
                style: callout_style,
                leader,
                ..
            } = &mut layer
            else {
                unreachable!();
            };
            *screen_anchor = Some([0.25, 0.5]);
            *offset = [360.0, -160.0];
            *callout_style = style;
            *leader = selected_leader;
            let mut bounds = None;
            let mut output = ctx.run_ui(Default::default(), |ui| {
                bounds = paint_callout(ui.painter(), &view, rect, 2.0, &layer);
            });
            output.textures_delta.clear();
            let lines: Vec<_> = output
                .shapes
                .iter()
                .filter_map(|item| match &item.shape {
                    Shape::LineSegment { points, .. } => Some(points.to_vec()),
                    Shape::Path(path) if !path.closed => Some(path.points.clone()),
                    _ => None,
                })
                .collect();
            let tail = output.shapes.iter().any(|item| {
                matches!(
                    &item.shape, Shape::Path(path) if path.closed && path.points.len() == 3
                )
            });
            (bounds.unwrap(), lines, tail)
        };

        let (bounds, straight, _) = draw(CalloutStyle::Box, Leader::Straight);
        let (_, elbow, _) = draw(CalloutStyle::Box, Leader::Elbow);
        let (_, diagonal, _) = draw(CalloutStyle::Box, Leader::Diagonal);
        let (hidden_bounds, hidden, _) = draw(CalloutStyle::Box, Leader::None);
        assert_eq!(bounds, hidden_bounds);
        assert_eq!(straight[0].len(), 2);
        assert_eq!(elbow[0].len(), 3);
        assert_eq!(diagonal[0].len(), 3);
        assert_ne!(elbow, diagonal);
        assert!(hidden.is_empty());
        assert!(draw(CalloutStyle::Bubble, Leader::Straight).2);
        let (_, hidden, tail) = draw(CalloutStyle::Bubble, Leader::None);
        assert!(hidden.is_empty() && !tail);
    }

    #[test]
    fn callout_transform_turns_basic_and_library_boxes_about_screen_pin() {
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0));
        let view = View::new(&FALLBACK_CAM, rect.size().into(), false);
        for preset in [
            crate::project::CALLOUTS.first().unwrap(),
            crate::project::CALLOUTS
                .iter()
                .find(|p| p.style.group() != crate::project::CalloutGroup::Basic)
                .unwrap(),
        ] {
            let mut layer = Layer::new_callout_from(preset, [0.0, 0.0]);
            if let Layer::Callout {
                screen_anchor,
                offset,
                ..
            } = &mut layer
            {
                *screen_anchor = Some([0.5, 0.5]);
                *offset = [80.0, -80.0];
            }
            let mut bounds = vec![];
            for (angle, k) in [(0.0, 1.0), (90.0, 2.0)] {
                if let Layer::Callout {
                    rotation, scale, ..
                } = &mut layer
                {
                    *rotation = angle;
                    *scale = k;
                }
                let mut hit = None;
                let mut out = ctx.run_ui(Default::default(), |ui| {
                    hit = if preset.style.group() == crate::project::CalloutGroup::Basic {
                        paint_callout(ui.painter(), &view, rect, 2.0, &layer)
                    } else {
                        crate::callout::paint(ui.painter(), &view, rect, 2.0, &layer, None)
                    };
                });
                out.textures_delta.clear();
                bounds.push(hit.unwrap());
            }
            let before = bounds[0];
            let after = bounds[1];
            assert!((after.width() - 2.0 * before.height()).abs() < 0.01);
            assert!((after.height() - 2.0 * before.width()).abs() < 0.01);
            let delta = before.center() - rect.center();
            let expected = rect.center() + vec2(-delta.y, delta.x) * 2.0;
            assert!(after.center().distance(expected) < 0.01);
        }
    }

    #[test]
    fn chart_rotation_and_scale_turn_entire_mesh_and_hit_bounds() {
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0));
        let mut layer = Layer::new_chart([0.5, 0.5], [0.4, 0.3]);
        let mut bounds = vec![];
        let mut ink = vec![];
        for (angle, k) in [(0.0, 1.0), (90.0, 2.0)] {
            if let Layer::Chart {
                rotation, scale, ..
            } = &mut layer
            {
                *rotation = angle;
                *scale = k;
            }
            let mut hit = None;
            let mut out = ctx.run_ui(Default::default(), |ui| {
                hit = paint_chart(ui.painter(), rect, 1.0, &layer, None)
            });
            out.textures_delta.clear();
            let mut b = Rect::NOTHING;
            for primitive in ctx.tessellate(out.shapes, out.pixels_per_point) {
                if let egui::epaint::Primitive::Mesh(mesh) = primitive.primitive {
                    for vertex in mesh.vertices {
                        b.extend_with(vertex.pos);
                    }
                }
            }
            bounds.push(hit.unwrap());
            ink.push(b);
        }
        assert!(
            (bounds[1].width() - 360.0).abs() < 0.01 && (bounds[1].height() - 640.0).abs() < 0.01
        );
        assert!((ink[1].width() - ink[0].height() * 2.0).abs() < 2.0);
        assert!((ink[1].height() - ink[0].width() * 2.0).abs() < 2.0);
        assert_eq!(bounds[0].center(), bounds[1].center());
    }

    #[test]
    fn rotated_title_turns_text_background_and_hit_bounds() {
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0));
        let view = View::new(&FALLBACK_CAM, rect.size().into(), false);
        let mut layer = Layer::new_title("A wide text title".into(), [0.5, 0.5], 0.0);
        if let Layer::Title {
            background,
            outline,
            ..
        } = &mut layer
        {
            *background = [60, 100, 200, 255];
            *outline = 2.0;
        }
        let mut bounds = vec![];
        let mut ink = vec![];
        for angle in [0.0, 90.0] {
            if let Layer::Title { rotation, .. } = &mut layer {
                *rotation = angle;
            }
            let mut hit = None;
            let mut out = ctx.run_ui(Default::default(), |ui| {
                hit = paint_title(ui.painter(), &view, rect, 1.0, &layer, None);
            });
            out.textures_delta.clear();
            let meshes = ctx.tessellate(out.shapes, out.pixels_per_point);
            let mut b = Rect::NOTHING;
            for primitive in meshes {
                if let egui::epaint::Primitive::Mesh(mesh) = primitive.primitive {
                    for vertex in mesh.vertices {
                        b.extend_with(vertex.pos);
                    }
                }
            }
            bounds.push(hit.unwrap());
            ink.push(b);
        }
        assert!((bounds[0].width() - bounds[1].height()).abs() < 0.01);
        assert!((bounds[0].height() - bounds[1].width()).abs() < 0.01);
        assert!((ink[0].width() - ink[1].height()).abs() < 2.0);
        assert!((ink[0].height() - ink[1].width()).abs() < 2.0);
        assert!(bounds[0].center().distance(bounds[1].center()) < 0.01);
    }

    fn paint_headless(project: &Project, t: f32) -> Vec<TileKey> {
        run(
            project,
            t,
            &mut TileTextures::new(),
            &egui::Context::default(),
        )
    }
    fn demo_project_with_all_layers() -> Project {
        let mut p = Project {
            globe: true,
            ..Default::default()
        };
        p.layers = vec![
            Layer::new_route(ROUTE.to_vec(), true),
            Layer::new_marker([0.0, 5.0], "M".into(), [255, 0, 0, 255], 0.0),
            Layer::new_title("T".into(), [0.5, 0.1], 0.0),
            Layer::Region(crate::project::Region::new("R".into(), ROUTE.to_vec())),
        ];
        p
    }
    fn tail(exit: RouteExit, x: f32) -> Vec<Pos2> {
        visible_route(&v(), Pos2::ZERO, &ROUTE, false, 1.0, exit, x)
    }

    #[test]
    fn route_zero_progress() {
        assert!(
            route_screen_points(&v(), Pos2::ZERO, &[[0., 0.], [1., 1.]], false, 0.0).len() <= 1
        );
    }
    #[test]
    fn route_full_ends_at_last() {
        let p = route_screen_points(&v(), Pos2::ZERO, &ROUTE, false, 1.0);
        let e = v().project(to_world(*ROUTE.last().unwrap())).unwrap();
        assert!((p.last().unwrap().x - e[0]).abs() < 0.5);
    }
    #[test]
    fn flight_is_curved() {
        let p = route_screen_points(&v(), Pos2::ZERO, &[[-0.1, 51.5], [-74.0, 40.7]], true, 1.0);
        assert!(p.len() > 2);
    }
    #[test]
    fn route_retract_keeps_tail() {
        let p = tail(RouteExit::Retract, 0.5);
        let e = v().project(to_world(ROUTE[2])).unwrap();
        assert_eq!(*p.last().unwrap(), Pos2::from(e));
        assert!(p.len() < tail(RouteExit::None, 0.0).len());
    }
    #[test]
    fn route_erase_keeps_start() {
        let p = tail(RouteExit::Erase, 0.5);
        let s = v().project(to_world(ROUTE[0])).unwrap();
        assert_eq!(p[0], Pos2::from(s));
        assert!(p.len() < 3);
    }
    #[test]
    fn light_never_requests_past_z16() {
        let mut p = Project {
            style: MapStyle::Light,
            ..Default::default()
        };
        p.stops.push(CameraStop {
            cam: Camera {
                center: [96.16, 16.77],
                zoom: 18.0,
                bearing: 0.0,
                pitch: 0.0,
            },
            ..stop(0.0, None, None)
        });
        let need = paint_headless(&p, 0.0);
        assert!(!need.is_empty() && need.iter().all(|k| k.id.z <= 16));
    }
    #[test]
    fn dissolve_requests_both_styles() {
        let need = paint_headless(&p_dissolve(), 2.0);
        assert!(
            need.iter().any(|k| k.url == MapStyle::Satellite.url())
                && need.iter().any(|k| k.url == MapStyle::Dark.url())
        );
    }
    #[test]
    fn labels_hidden_skips_overlay() {
        let need = paint_headless(&p_labels_off(), 1.0);
        assert!(
            !need
                .iter()
                .any(|k| Some(k.url) == MapStyle::Light.labels_url())
        );
        let on = paint_headless(&Project { style: MapStyle::Light, ..Default::default() }, 1.0);
        assert!(
            on.iter()
                .any(|k| Some(k.url) == MapStyle::Light.labels_url())
        );
    }
    #[test]
    fn head_direction_survives_collapsed_and_tiny_curve_tails() {
        // dense curves often end in a zero-length or sub-pixel last segment
        let flat = [pos2(0., 0.), pos2(10., 0.), pos2(10., 0.)];
        assert_eq!(head_dir(&flat, 2.0), Some(vec2(1., 0.)));
        let noisy = [pos2(0., 0.), pos2(10., 0.), pos2(10.01, 0.02)];
        let d = head_dir(&noisy, 2.0).unwrap();
        assert!(d.x > 0.99, "{d:?}");
        assert_eq!(head_dir(&[pos2(3., 3.), pos2(3., 3.)], 2.0), None);
    }

    #[test]
    fn taper_end_circles_and_ripples_stay_visible_on_thin_lines() {
        let mut p = Project::default();
        p.background.map = false;
        let mut arrow = Layer::new_arrow([0., 0.], [0.01, 0.01]);
        if let Layer::Arrow { screen, effect, style, shadow, width, .. } = &mut arrow {
            *screen = Some([[0.25, 0.6], [0.75, 0.6]]);
            *effect = crate::project::ArrowFx::Static;
            *style = crate::project::ArrowStyle::Taper;
            *shadow = false;
            *width = 5.0;
        }
        p.layers.push(arrow);
        let (ctx, mut tex) = (egui::Context::default(), TileTextures::new());
        let mut radii = vec![];
        for t in [0.3, 0.9, 1.5] {
            let mut out = ctx.run_ui(Default::default(), |ui| {
                paint_overlays(
                    ui.painter(),
                    Rect::from_min_size(Pos2::ZERO, vec2(1920., 1080.)),
                    &p,
                    t,
                    None,
                    &mut tex,
                );
            });
            out.textures_delta.clear();
            radii.extend(out.shapes.iter().filter_map(|c| match &c.shape {
                Shape::Circle(k) => Some((k.radius, k.stroke.width)),
                _ => None,
            }));
        }
        let min = radii.iter().map(|r| r.0).fold(f32::MAX, f32::min);
        let max = radii.iter().map(|r| r.0).fold(0.0, f32::max);
        assert!(min >= 16.0, "end circle radius {min} px at 1080p");
        assert!(max >= 60.0, "ripples reach {max} px");
        assert!(radii.iter().all(|r| r.1 >= 2.5), "strokes thick enough to see");
    }

    #[test]
    fn taper_circles_and_ripples_go_at_the_chosen_ends() {
        use crate::project::{ArrowStyle, Ends};
        let count = |circles: Ends, ripples: Option<Ends>| {
            let mut p = Project::default();
            p.background.map = false;
            let mut arrow = Layer::new_arrow([0., 0.], [0.01, 0.01]);
            if let Layer::Arrow { screen, effect, style, shadow, end_circles, circles_at, ripples: r, ripples_at, .. } = &mut arrow {
                *screen = Some([[0.25, 0.6], [0.75, 0.6]]);
                *effect = crate::project::ArrowFx::Static;
                *style = ArrowStyle::Taper;
                *shadow = false;
                *end_circles = true;
                *circles_at = circles;
                *r = ripples.is_some();
                *ripples_at = ripples.unwrap_or_default();
            }
            p.layers.push(arrow);
            let (ctx, mut tex) = (egui::Context::default(), TileTextures::new());
            let mut out = ctx.run_ui(Default::default(), |ui| {
                paint(ui.painter(), ui.max_rect(), &p, 1.0, None, &offline_cache(), &mut tex);
            });
            out.textures_delta.clear();
            out.shapes.iter().filter(|c| matches!(c.shape, Shape::Circle(_))).count()
        };
        assert_eq!(count(Ends::Both, None), 2);
        assert_eq!(count(Ends::Start, None), 1);
        assert_eq!(count(Ends::End, None), 1);
        // two ripple rings per end
        assert_eq!(count(Ends::Start, Some(Ends::End)), 1 + 2);
        assert_eq!(count(Ends::Both, Some(Ends::Both)), 2 + 4);
    }

    #[test]
    fn arrows_carry_a_route_head_at_their_tip() {
        let mut p = Project::default();
        p.background.map = false;
        let mut arrow = Layer::new_arrow([0., 0.], [0.01, 0.01]);
        if let Layer::Arrow { screen, effect, icon, curve, .. } = &mut arrow {
            *screen = Some([[0.25, 0.6], [0.75, 0.6]]);
            *effect = crate::project::ArrowFx::Static;
            *curve = 0.4;
            *icon = Some(RouteIcon {
                kind: IconKind::Car,
                size: 40.0,
                rotate: true,
                place: crate::project::HeadPlace::Above,
                delay: 0.0,
                after_line: false,
                angle: 0.0,
                flip: false,
            });
        }
        p.layers.push(arrow);
        let (ctx, mut tex) = (egui::Context::default(), TileTextures::new());
        ctx.set_fonts(crate::theme::fonts());
        let mut glyphs = 0;
        let mut out = egui::FullOutput::default();
        for _ in 0..2 {
            out = ctx.run_ui(Default::default(), |ui| {
                paint(ui.painter(), ui.max_rect(), &p, 1.0, None, &offline_cache(), &mut tex);
            });
            out.textures_delta.clear();
        }
        for c in &out.shapes {
            if let Shape::Text(t) = &c.shape
                && t.galley.text() == IconKind::Car.glyph().unwrap()
            {
                glyphs += 1;
            }
        }
        assert_eq!(glyphs, 1, "car head drawn once (not on the shadow pass)");
    }

    #[test]
    fn stream_arrows_each_carry_the_head_instead_of_their_arrowheads() {
        let mut p = Project::default();
        p.background.map = false;
        let mut arrow = Layer::new_arrow([0., 0.], [0.01, 0.01]);
        if let Layer::Arrow { screen, style, count, icon, shadow, .. } = &mut arrow {
            *screen = Some([[0.25, 0.6], [0.75, 0.6]]);
            *style = crate::project::ArrowStyle::Stream;
            *count = 6;
            *shadow = true;
            *icon = Some(RouteIcon {
                kind: IconKind::Car,
                size: 40.0,
                rotate: true,
                place: Default::default(),
                delay: 0.0,
                after_line: false,
                angle: 0.0,
                flip: false,
            });
        }
        p.layers.push(arrow);
        let (ctx, mut tex) = (egui::Context::default(), TileTextures::new());
        ctx.set_fonts(crate::theme::fonts());
        let mut out = egui::FullOutput::default();
        for _ in 0..2 {
            out = ctx.run_ui(Default::default(), |ui| {
                paint(ui.painter(), ui.max_rect(), &p, 3.0, None, &offline_cache(), &mut tex);
            });
            out.textures_delta.clear();
        }
        let cars = out
            .shapes
            .iter()
            .filter(|c| matches!(&c.shape, Shape::Text(t) if t.galley.text() == IconKind::Car.glyph().unwrap()))
            .count();
        assert!((4..=6).contains(&cars), "one car per moving arrow, none on the shadow: {cars}");
    }

    #[test]
    fn library_icons_ride_the_route_tinted_unless_coloured() {
        let draw = |key: &str| {
            let mut p = Project::default();
            p.background.map = false;
            let mut l = Layer::new_route(ROUTE.to_vec(), false);
            if let Layer::Route { icon, color, .. } = &mut l {
                *color = [200, 40, 40, 255];
                *icon = Some(RouteIcon {
                    kind: IconKind::Library { key: key.into() },
                    size: 40.0,
                    rotate: false,
                    place: Default::default(),
                    delay: 0.0,
                    after_line: false,
                    angle: 0.0,
                    flip: false,
                });
            }
            p.layers.push(l);
            let (ctx, mut tex) = (egui::Context::default(), TileTextures::new());
            ctx.set_fonts(crate::theme::fonts());
            let mut shapes = vec![];
            for _ in 0..2 {
                let mut out = ctx.run_ui(Default::default(), |ui| {
                    paint(ui.painter(), ui.max_rect(), &p, 6.0, None, &offline_cache(), &mut tex);
                });
                out.textures_delta.clear();
                shapes = out.shapes;
            }
            shapes.into_iter().find_map(|c| match c.shape {
                Shape::Mesh(m) if m.texture_id != egui::TextureId::default() => {
                    Some(("mesh", m.vertices[0].color))
                }
                Shape::Text(t) if t.galley.text() == key => Some(("glyph", t.fallback_color)),
                _ => None,
            })
        };
        let tinted = Color32::from_rgb(200, 40, 40);
        assert_eq!(draw("svg:tank"), Some(("mesh", tinted)));
        assert_eq!(draw("military:helicopter"), Some(("mesh", Color32::WHITE)), "colour icons keep colour");
        assert_eq!(draw("\u{E2D4}"), Some(("mesh", tinted)), "Phosphor glyphs draw as flippable images");
    }

    #[test]
    fn railway_routes_draw_sleepers_and_old_routes_stay_plain() {
        let mut layer = Layer::new_route(ROUTE.to_vec(), false);
        let count = |layer: &Layer| {
            let mut p = Project::default();
            p.background.map = false;
            p.layers.push(layer.clone());
            let (ctx, mut tex) = (egui::Context::default(), TileTextures::new());
            let mut out = ctx.run_ui(Default::default(), |ui| {
                paint(ui.painter(), ui.max_rect(), &p, 6.0, None, &offline_cache(), &mut tex);
            });
            out.textures_delta.clear();
            out.shapes.iter().filter(|c| matches!(c.shape, Shape::LineSegment { .. })).count()
        };
        assert_eq!(count(&layer), 0, "a normal line is one stroke");
        if let Layer::Route { line, width, .. } = &mut layer {
            *line = crate::project::LineKind::Railway;
            *width = 14.0;
        }
        let n = count(&layer);
        assert!(n >= 5, "a railway lays sleepers along the line: {n}");
        let json = serde_json::to_string(&Layer::new_route(vec![], false)).unwrap().replace(",\"line\":\"Normal\"", "");
        let Layer::Route { line, .. } = serde_json::from_str(&json).unwrap() else { unreachable!() };
        assert_eq!(line, crate::project::LineKind::Normal);
    }

    #[test]
    fn library_heads_turn_from_the_way_their_art_points() {
        let icon = |angle: f32| RouteIcon {
            kind: IconKind::Library { key: "x".into() },
            size: 40.0,
            rotate: true,
            place: Default::default(),
            delay: 0.0,
            after_line: false,
            angle,
            flip: false,
        };
        use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI};
        let close = |a: f32, b: f32| ((a - b + PI).rem_euclid(2.0 * PI) - PI).abs() < 1e-4;
        let right = vec2(1.0, 0.0);
        // up-pointing art on a line running right turns a quarter clockwise
        assert!(close(head_angle(&icon(0.0), right, -90.0), FRAC_PI_2));
        let up_right = vec2(1.0, -1.0).normalized();
        assert!(close(head_angle(&icon(0.0), up_right, 0.0), -FRAC_PI_4));
        // a manual angle turns the head further, clockwise
        assert!(close(head_angle(&icon(180.0), right, 0.0), PI));
        assert!(close(head_angle(&icon(-45.0), right, -90.0), FRAC_PI_4));
        // mirrored, a left-facing car faces right: it rides a rightward line unturned
        let mut flipped = icon(0.0);
        flipped.flip = true;
        assert!(close(head_angle(&flipped, right, 180.0), 0.0));
        // mirrored art drawn nose-up still points up
        assert!(close(head_angle(&flipped, right, -90.0), FRAC_PI_2));
        // rotation off: only the manual angle
        let mut still = icon(30.0);
        still.rotate = false;
        assert!(close(head_angle(&still, up_right, -90.0), 30f32.to_radians()));
    }

    #[test]
    fn route_head_sits_on_ahead_above_or_below_the_tip() {
        use crate::project::HeadPlace;
        let right = vec2(1.0, 0.0);
        assert_eq!(head_offset(HeadPlace::OnLine, right, 20.0, 4.0), Vec2::ZERO);
        assert!(head_offset(HeadPlace::Ahead, right, 20.0, 4.0).x > 10.0);
        // above is the screen-upper side whichever way the line runs
        for dir in [right, vec2(-1.0, 0.0), vec2(0.6, 0.8)] {
            let (above, below) = (
                head_offset(HeadPlace::Above, dir, 20.0, 4.0),
                head_offset(HeadPlace::Below, dir, 20.0, 4.0),
            );
            assert!(above.y < 0.0 && below.y > 0.0, "{dir:?}");
            assert!(above.dot(dir).abs() < 1e-4 && above.length() > 10.0, "beside, clear of it");
        }
    }

    #[test]
    fn route_head_waits_for_its_delay_or_the_finished_line() {
        let mut icon = RouteIcon {
            kind: IconKind::Car,
            size: 28.0,
            rotate: true,
            place: Default::default(),
            delay: 0.0,
            after_line: false,
            angle: 0.0,
            flip: false,
        };
        assert_eq!(head_alpha(&icon, 2.0, 3.0, 2.0), 1.0);
        icon.delay = 1.0;
        assert_eq!(head_alpha(&icon, 2.0, 3.0, 2.9), 0.0);
        assert_eq!(head_alpha(&icon, 2.0, 3.0, 3.5), 1.0);
        icon.after_line = true;
        assert_eq!(head_alpha(&icon, 2.0, 3.0, 5.5), 0.0, "line done at 5, plus 1 s delay");
        assert!(head_alpha(&icon, 2.0, 3.0, 6.1) > 0.0);
        assert_eq!(head_alpha(&icon, 2.0, 3.0, 6.5), 1.0);
    }

    #[test]
    fn old_route_heads_load_on_the_line_with_no_delay() {
        let icon: RouteIcon =
            serde_json::from_str(r#"{"kind":"Car","size":28.0,"rotate":true}"#).unwrap();
        assert_eq!(icon.place, crate::project::HeadPlace::OnLine);
        assert_eq!((icon.delay, icon.after_line), (0.0, false));
    }

    #[test]
    fn custom_icon_texture_cached_once() {
        let mut png = std::io::Cursor::new(vec![]);
        image::RgbaImage::from_pixel(4, 4, image::Rgba([255, 0, 0, 255]))
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        let mut p = Project::default();
        let mut l = Layer::new_route(ROUTE.to_vec(), false);
        if let Layer::Route { icon, .. } = &mut l {
            *icon = Some(RouteIcon {
                kind: IconKind::Custom {
                    png_base64: base64::engine::general_purpose::STANDARD.encode(png.into_inner()),
                },
                size: 28.0,
                rotate: false,
                place: Default::default(),
                delay: 0.0,
                after_line: false,
                angle: 0.0,
                flip: false,
            });
        }
        p.layers.push(l);
        let (ctx, mut tex) = (egui::Context::default(), TileTextures::new());
        run(&p, 6.0, &mut tex, &ctx);
        run(&p, 6.0, &mut tex, &ctx);
        assert_eq!(tex.media_images.len(), 1);
    }
    #[test]
    fn every_chart_style_paints_with_options() {
        let kinds: Vec<ChartKind> = ChartKind::BASIC
            .iter()
            .chain(ChartKind::OVER_FOOTAGE.iter())
            .map(|(k, _)| *k)
            .collect();
        assert_eq!(kinds.len(), 21);
        for kind in kinds {
            let mut l = Layer::new_chart([0.5, 0.5], [0.5, 0.5]);
            if let Layer::Chart {
                chart_type,
                buttons,
                sweep,
                prefix,
                ..
            } = &mut l
            {
                (*chart_type, *buttons, *sweep, *prefix) =
                    (kind, Some(("Day".into(), "Week".into())), true, "$".into());
            }
            let ctx = egui::Context::default();
            let mut out = ctx.run_ui(Default::default(), |ui| {
                chart_preview(
                    ui.painter(),
                    Rect::from_min_size(Pos2::ZERO, vec2(400.0, 300.0)),
                    2.0,
                    &l,
                )
            });
            out.textures_delta.clear();
            assert!(
                out.shapes.len() > 5,
                "{kind:?} drew {} shapes",
                out.shapes.len()
            );
        }
    }

    #[test]
    fn arrow_curve_runs_a_to_b_and_bows() {
        let (a, b) = (pos2(0.0, 0.0), pos2(100.0, 0.0));
        let pts = arrow_curve(a, b, 0.5, 0.0, 1.0);
        assert_eq!((pts[0], *pts.last().unwrap()), (a, b));
        assert!(pts[pts.len() / 2].y.abs() > 10.0, "curve bends sideways");
        assert!(
            arrow_curve(a, b, 0.0, 0.0, 0.5).last().unwrap().x - 50.0 < 0.01,
            "half drawn ends half way"
        );
    }

    #[test]
    fn every_arrow_style_paints() {
        use crate::project::{ArrowFx, ArrowStyle};
        for style in [ArrowStyle::Swoosh, ArrowStyle::Stream, ArrowStyle::Taper] {
            for (effect, float) in [
                (ArrowFx::FlyIn, true),
                (ArrowFx::Flow, false),
                (ArrowFx::Static, true),
            ] {
                let mut p = Project::default();
                let mut l = Layer::new_arrow([-2.0, 0.0], [2.0, 1.0]);
                if let Layer::Arrow {
                    style: s,
                    effect: e,
                    float: f,
                    ..
                } = &mut l
                {
                    (*s, *e, *f) = (style, effect, float);
                }
                p.layers.push(l);
                paint_headless(&p, 0.6);
                let back: Project =
                    serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
                assert_eq!(back.layers, p.layers);
            }
        }
    }

    #[test]
    fn every_line_end_paints() {
        use CapShape::*;
        for (a, b) in [
            (Arrow, OpenArrow),
            (Triangle, Square),
            (Circle, Diamond),
            (Bar, Custom),
        ] {
            let mut p = Project::default();
            let mut l = Layer::new_route(ROUTE.to_vec(), false);
            if let Layer::Route {
                start_cap, end_cap, ..
            } = &mut l
            {
                (start_cap.shape, end_cap.shape) = (a, b);
            }
            p.layers.push(l);
            paint_headless(&p, 1.0); // mid draw-on: the end cap rides the head
        }
    }

    #[test]
    fn paint_runs_headless() {
        let ctx = egui::Context::default();
        let mut tex = TileTextures::new();
        let need = run(&demo_project_with_all_layers(), 6.0, &mut tex, &ctx);
        assert!(!need.is_empty());
    }
    #[test]
    fn side_view_glyph_never_upside_down() {
        for h in [0.0, std::f32::consts::PI, 0.7, -2.5] {
            let r = glyph_rotation(&IconKind::Car, h);
            assert!(
                r.abs() <= std::f32::consts::FRAC_PI_2 + 1e-4,
                "heading {h}: {r}"
            );
        }
        assert!(
            glyph_rotation(&IconKind::Plane, 0.0).abs() > 0.5,
            "plane rotates freely"
        );
    }
    #[test]
    fn builtin_glyph_coverage() {
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::theme::fonts());
        ctx.run_pass(Default::default(), |_| {})
            .textures_delta
            .clear();
        for k in [
            IconKind::Plane,
            IconKind::Car,
            IconKind::Motorbike,
            IconKind::Bus,
            IconKind::Metro,
            IconKind::Ship,
            IconKind::Train,
            IconKind::Walk,
        ] {
            let g = k.glyph().unwrap();
            assert!(
                ctx.fonts_mut(|f| f.has_glyphs(&FontId::proportional(28.0), g)),
                "missing {g}"
            );
        }
    }
    fn frame(mut f: impl FnMut(&Painter, Rect)) -> Vec<Shape> {
        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(Default::default(), |ui| f(ui.painter(), ui.max_rect()));
        out.textures_delta.clear();
        out.shapes.into_iter().map(|c| c.shape).collect()
    }
    fn dim_rects(dim: f32) -> usize {
        let mut p = Project {
            stops: vec![stop(0.0, None, None)],
            ..Default::default()
        };
        p.stops[0].dim = dim;
        let (cache, mut tex) = (offline_cache(), TileTextures::new());
        let shapes = frame(|pt, r| {
            paint_map(pt, r, &p, 0.0, None, &cache, &mut tex);
        });
        shapes.iter().filter(|s| matches!(s, Shape::Rect(r) if r.fill.a() > 0 && r.fill.r() == 0)).count()
    }
    #[test]
    fn space_behind_the_map_follows_the_map_style() {
        let background = |style| {
            let p = Project { style, stops: vec![stop(0.0, None, None)], ..Default::default() };
            let (cache, mut tex) = (offline_cache(), TileTextures::new());
            let shapes = frame(|pt, r| {
                paint_map(pt, r, &p, 0.0, None, &cache, &mut tex);
            });
            shapes.iter().find_map(|s| match s { Shape::Rect(r) => Some(r.fill), _ => None }).unwrap()
        };
        assert_eq!(background(MapStyle::Light), Color32::from_rgb(0xf5, 0xf5, 0xf5));
        assert_eq!(background(MapStyle::Dark), Color32::from_rgb(0x1c, 0x1c, 0x1b));
    }
    #[test]
    fn dim_overlay_present_only_when_dim() {
        assert_eq!(dim_rects(0.0), 0);
        assert_eq!(dim_rects(0.5), 1);
    }
    #[test]
    fn fade_in_alpha_follows_enter() {
        let line_alpha = |t: f32| {
            let mut l = Layer::new_route(ROUTE.to_vec(), false);
            if let Layer::Route {
                effect, effect_dur, ..
            } = &mut l
            {
                *effect = RouteFx::FadeIn;
                *effect_dur = 2.0;
            }
            let p = Project {
                layers: vec![l],
                ..Default::default()
            };
            let shapes =
                frame(|pt, r| paint_overlays(pt, r, &p, t, None, &mut TileTextures::new()));
            shapes
                .iter()
                .find_map(|s| match s {
                    Shape::Path(p) => match p.stroke.color {
                        egui::epaint::ColorMode::Solid(c) => Some(c.a()),
                        _ => None,
                    },
                    _ => None,
                })
                .unwrap_or(0)
        };
        let (a, b, c) = (line_alpha(0.2), line_alpha(1.0), line_alpha(2.0));
        assert!(a < b && b < c && c == 255, "{a} {b} {c}");
    }
}
