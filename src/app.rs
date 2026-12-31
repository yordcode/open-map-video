//! Editor window: layout, playback, map input and the drawing tools. The right-hand inspector is `inspector.rs`.
use crate::anim::{camera_at, ease};
use crate::export;
use crate::geo::{LonLat, View, to_lonlat, to_world};
use crate::project::{
    self, Aspect, Camera, CameraStop, ChartKind, Ease, ExitFx, Format, Layer, Project,
    Region, RegionFx,
};
use crate::region::{bezier, circle_points, paint_region, rect_points, simplify, square_points};
use crate::scene::{self, TileTextures};
use crate::shortcuts::{Action as Shortcut, Shortcuts};
use crate::theme::{choice, group, icon, icon_button, icon_toggle};
use crate::tiles::TileCache;
use crate::timeline::{self, History, Selection, TimelineView};
use eframe::egui::{
    self, Align, Color32, Event, Key, Layout, Modifiers, Painter, Pos2, Rect, Sense, Stroke,
    StrokeKind, TextureHandle, UiBuilder, Vec2, pos2, vec2,
};
use eframe::egui_wgpu::RenderState;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::Duration;

/// First view on launch and after New: Myanmar and Thailand.
pub(crate) const START: Camera = Camera {
    center: crate::geo::REGIONAL_CENTER,
    zoom: 4.8,
    bearing: 0.0,
    pitch: 0.0,
};
/// px: handle and first-point hit radius
const HIT: f32 = 8.0;
/// px: shorter drags make nothing
const MIN_DRAG: f32 = 4.0;
const AMBER: Color32 = Color32::from_rgb(0xf5, 0xb9, 0x42);

/// Tabs of the Templates drawer.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum TemplateTab {
    #[default]
    Titles,
    Intros,
    Motion,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tool {
    /// click an item to edit it; drags pan the map or move a selected shape's dots
    Select,
    Pan,
    Route,
    Region(Shape),
    Marker,
    Title,
    Popup,
    /// freehand line that becomes a route
    Draw,
    /// pen line: click for corners, drag for curves; becomes a route
    Curve,
    /// drag from A to B
    Arrow,
    /// image laid flat on the map
    Overlay,
    /// marker or animated drawing from the icon library
    Amenity,
    Callout,
    /// opens the Text FX picker
    TextFx,
    Chart,
}

/// Style the drawing tools give new layers; edited in the right panel while a tool is active.
#[derive(Clone, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct ToolDefaults {
    pub line: [u8; 4],
    pub line_width: f32,
    pub fill: [u8; 4],
    pub border: [u8; 4],
    pub pin: [u8; 4],
    pub text: [u8; 4],
    pub text_size: f32,
    pub arrow: [u8; 4],
    pub arrow_width: f32,
    pub pin_size: f32,
    pub chart: [[u8; 4]; 2],
    pub chart_values: bool,
    pub callout_size: f32,
    pub popup_width: f32,
    pub overlay_opacity: f32,
}

impl Default for ToolDefaults {
    fn default() -> Self {
        Self {
            line: [0xF0, 0x99, 0x7B, 255],
            line_width: 6.0,
            fill: [0xf5, 0xb9, 0x42, 71],
            border: [0xf5, 0xb9, 0x42, 255],
            pin: [0xE5, 0x39, 0x35, 255],
            text: [255; 4],
            text_size: 56.0,
            arrow: [255; 4],
            arrow_width: 5.0,
            pin_size: 30.0,
            chart: [project::hue(6), project::hue(1)].map(|[r, g, b]| [r, g, b, 255]),
            chart_values: true,
            callout_size: 30.0,
            popup_width: 420.0,
            overlay_opacity: 0.85,
        }
    }
}

impl ToolDefaults {
    /// Missing or unreadable file: the built-in defaults.
    pub fn load(path: &std::path::Path) -> Self {
        std::fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &std::path::Path) -> anyhow::Result<()> {
        crate::workspace::write_atomic(path, &serde_json::to_vec_pretty(self)?)
    }

    pub fn apply(&self, l: &mut Layer) {
        match l {
            Layer::Route { color, width, .. } => (*color, *width) = (self.line, self.line_width),
            Layer::Region(r) => (r.fill, r.border) = (self.fill, self.border),
            Layer::Marker { color, size, .. } => (*color, *size) = (self.pin, self.pin_size),
            Layer::Chart {
                series,
                show_values,
                ..
            } => {
                for (s, c) in series.iter_mut().zip(self.chart) {
                    s.color = c;
                }
                *show_values = self.chart_values;
            }
            Layer::Callout { size, .. } => *size = self.callout_size,
            Layer::Popup { width, .. } => *width = self.popup_width,
            Layer::Overlay { opacity, .. } => *opacity = self.overlay_opacity,
            Layer::Title { color, size, .. } => (*color, *size) = (self.text, self.text_size),
            Layer::Arrow { color, width, .. } => (*color, *width) = (self.arrow, self.arrow_width),
            _ => {}
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Shape {
    Polygon,
    Rectangle,
    Square,
    Circle,
    Freehand,
    Pen,
}

fn shape_name(shape: Shape) -> &'static str {
    match shape {
        Shape::Polygon => "Polygon",
        Shape::Rectangle => "Rectangle",
        Shape::Square => "Square",
        Shape::Circle => "Circle",
        Shape::Freehand => "Freehand",
        Shape::Pen => "Pen",
    }
}

const SHAPES: [Shape; 6] = [
    Shape::Polygon,
    Shape::Rectangle,
    Shape::Square,
    Shape::Circle,
    Shape::Freehand,
    Shape::Pen,
];

/// Points of the layer being drawn. Pen nodes are an anchor plus its outgoing handle in screen px.
#[derive(Default)]
struct Draft {
    pts: Vec<LonLat>,
    pen: Vec<(LonLat, Vec2)>,
}

struct ObjectBounds {
    index: usize,
    corners: [Pos2; 4],
    anchor: Pos2,
    size: f32,
    /// text boxes: left/right grips change the wrap width; lines and areas stretch from all four
    sides: Sides,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Sides {
    None,
    Width,
    All,
}

impl ObjectBounds {
    fn rect(index: usize, rect: Rect, anchor: Pos2, size: f32) -> Self {
        Self {
            sides: Sides::None,
            index,
            corners: [
                rect.left_top(),
                rect.right_top(),
                rect.right_bottom(),
                rect.left_bottom(),
            ],
            anchor,
            size,
        }
    }

    fn center(&self) -> Pos2 {
        let c = self.corners;
        Pos2::ZERO + (c[0].to_vec2() + c[1].to_vec2() + c[2].to_vec2() + c[3].to_vec2()) * 0.25
    }

    /// the top-left corner is the close button
    fn close_at(&self, pointer: Pos2) -> bool {
        self.corners[0].distance(pointer) <= 11.0
    }

    /// the three other corners resize
    fn resize_at(&self, pointer: Pos2) -> Option<Pos2> {
        self.corners[1..]
            .iter()
            .copied()
            .filter(|corner| corner.distance(pointer) <= 8.0)
            .min_by(|a, b| a.distance_sq(pointer).total_cmp(&b.distance_sq(pointer)))
    }

    /// left and right edge midpoints, when the box has a width to change
    fn side_grips(&self) -> Vec<Pos2> {
        let c = self.corners;
        let width = [c[3].lerp(c[0], 0.5), c[1].lerp(c[2], 0.5)];
        match self.sides {
            Sides::None => vec![],
            Sides::Width => width.to_vec(),
            Sides::All => [width[0], width[1], c[0].lerp(c[1], 0.5), c[2].lerp(c[3], 0.5)].to_vec(),
        }
    }

    fn side_at(&self, pointer: Pos2) -> Option<Pos2> {
        self.side_grips()
            .into_iter()
            .find(|g| g.distance(pointer) <= 9.0)
    }

    /// one button below the middle of the bottom edge
    fn rotate_button(&self) -> Pos2 {
        let bottom = self.corners[2].lerp(self.corners[3], 0.5);
        let out = (bottom - self.center()).normalized();
        let out = if out.is_finite() && out != Vec2::ZERO {
            out
        } else {
            Vec2::Y
        };
        bottom + out * 30.0
    }

    fn rotate_at(&self, pointer: Pos2) -> bool {
        self.rotate_button().distance(pointer) <= 12.0
    }
}

fn pointer_angle(
    view: &View,
    rect: Rect,
    pointer: Pos2,
    pivot: Pos2,
    projected: bool,
) -> Option<f32> {
    if projected {
        let a = view.unproject((pivot - rect.min).into())?;
        let b = view.unproject((pointer - rect.min).into())?;
        let dx = (b[0] - a[0] + 0.5).rem_euclid(1.0) - 0.5;
        let dy = b[1] - a[1];
        (dx.hypot(dy) > 1e-9).then(|| dy.atan2(dx).to_degrees() as f32)
    } else {
        let v = pointer - pivot;
        (v.length_sq() > 1.0).then(|| v.y.atan2(v.x).to_degrees())
    }
}

/// Which part of a line's or area's box is being pulled; points are Web Mercator world units.
#[derive(Clone, Copy, PartialEq, Debug)]
enum GeometryGrip {
    Corner { corner: [f64; 2], opposite: [f64; 2], center: [f64; 2] },
    Side { edge: [f64; 2], opposite: [f64; 2], axis: usize },
    Rotate { pivot: [f64; 2], start: f64 },
}

enum Drag {
    Pan,
    /// moving, scaling or rotating a whole line or area from its box; `before` is the undo point
    Geometry {
        idx: usize,
        grip: GeometryGrip,
        before: Project,
    },
    Orbit,
    /// moving every point of the selected area together; `last` is the pointer's previous world position
    Area {
        before: Project,
        last: [f64; 2],
    },
    Vertex {
        idx: usize,
        before: Project,
    },
    /// box-selecting points in point edit, from this local origin
    PointBox(Pos2),
    /// rectangle, square or circle from this local origin
    Shape(Pos2),
    Free(Vec<Pos2>),
    /// pen anchor being pulled into a curve
    Pen(Pos2),
    /// moving the selected pin, image pin or overlay
    Move {
        idx: usize,
        before: Project,
        alignment: Option<crate::alignment::Drag>,
    },
    /// moving the selected callout's box away from its point
    Offset {
        idx: usize,
        before: Project,
        alignment: Option<crate::alignment::Drag>,
    },
    /// resizing layer `idx` from its grip: the size was `value` when the grip was `dist` px from `anchor`
    Resize {
        idx: usize,
        anchor: Pos2,
        diagonal: Vec2,
        grab_offset: Vec2,
        value: f32,
        before: Project,
    },
    /// pulling a text box's left or right grip: the box stays centred on `center`
    Width {
        idx: usize,
        center: Pos2,
        axis: Vec2,
        /// grip distance from the centre when the drag began
        grab: f32,
        before: Project,
    },
    Rotate {
        idx: usize,
        pivot: Pos2,
        projected: bool,
        initial_angle: f32,
        rotation: f32,
        before: Project,
    },
    /// pulling a curve handle of point `idx`; `back` = the mirrored backward knob
    Handle {
        idx: usize,
        back: bool,
        before: Project,
    },
    Footage {
        layer: usize,
        ring: usize,
        vertex: usize,
        time: f32,
        frame: bool,
        before: Project,
    },
    RouteVertex {
        layer: usize,
        vertex: usize,
        time: f32,
        before: Project,
    },
    ArrowEnd {
        layer: usize,
        endpoint: usize,
        time: f32,
        offset: Vec2,
        before: Project,
    },
    ModelPath {
        owner: crate::tracking::LayerId,
        grip: crate::model_path_edit::Grip,
        before: Project,
    },
    Mask {
        layer: usize,
        vertex: usize,
        before: Project,
    },
    Warp {
        layer: usize,
        part: crate::warp::Part,
        origin: [f32; 2],
        text_plane: Option<crate::textfx_warp::Plane>,
        before: Project,
    },
}

/// Space: a tap toggles playback on release; a hold that panned the map does not.
#[derive(Default)]
struct SpaceKey {
    down: bool,
    panned: bool,
}

impl SpaceKey {
    fn key(&mut self, pressed: bool) -> bool {
        if pressed {
            *self = SpaceKey {
                down: true,
                panned: false,
            };
            return false;
        }
        let tap = self.down && !self.panned;
        self.down = false;
        tap
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Handle {
    Vertex(usize),
    /// midpoint after vertex i
    Mid(usize),
}

#[derive(PartialEq)]
enum LayerVideoTarget {
    History {
        video: Option<Box<crate::video::VideoClip>>,
        photo: Option<std::sync::Arc<str>>,
    },
    Region(Option<Box<crate::region_media::Card>>),
}

impl LayerVideoTarget {
    fn from_layer(layer: &Layer) -> Option<Self> {
        match layer {
            Layer::Template { content, .. }
                if content.variant == crate::templates::Variant::History =>
            {
                let history = content.history.as_ref()?;
                Some(Self::History {
                    video: history.video.clone().map(Box::new),
                    photo: history.photo.clone(),
                })
            }
            Layer::Region(region)
                if region.surface.is_none() && region.weather_kind().is_none() =>
            {
                Some(Self::Region(region.video_card.clone()))
            }
            _ => None,
        }
    }
}

struct LayerVideoImport {
    target: crate::tracking::LayerId,
    previous: LayerVideoTarget,
    job: crate::video::ImportJob,
}

/// An audio file being measured off the UI thread, and what to do with its length.
pub(crate) enum AudioProbe {
    Add(PathBuf),
    /// Clip index and the missing path it had, so a clip changed meanwhile is left alone.
    Relink(usize, PathBuf, PathBuf),
}

/// What waits on the "Save changes?" answer.
#[derive(Clone, Debug, PartialEq)]
enum Unsaved {
    Close,
    New,
    Open,
    // Only Finder's "open with" sends a path today.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    OpenPath(PathBuf),
}

struct ProjectSwitch {
    project: Project,
    path: Option<PathBuf>,
    recovering: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RecoveryClose {
    Idle,
    Saving,
    Failed,
    Ready,
    Discard,
}

pub struct App {
    pub(crate) project: Project,
    path: Option<PathBuf>,
    /// The project as last opened or saved; None for recovered work that exists in no file.
    clean: Option<Project>,
    unsaved_prompt: Option<Unsaved>,
    /// Map style new projects start with: the one last chosen. Fresh installs start on bundled Light.
    new_style: project::MapStyle,
    /// Where `new_style` is kept; None in tests.
    new_style_path: Option<PathBuf>,
    /// Set once the user answered the save prompt for a close; the next frame closes the window.
    close_window: bool,
    recovery: Option<crate::recovery::Session>,
    recovery_candidate: Option<PathBuf>,
    canvas_text: Option<crate::canvas_text::Edit>,
    title_edit: Option<crate::canvas_text::TitleEdit>,
    project_switch: Option<ProjectSwitch>,
    recovery_close: RecoveryClose,
    delete_owner_pending: Option<crate::tracking::LayerId>,
    pub(crate) cam: Camera,
    pub(crate) playhead: f32,
    pub(crate) playing: bool,
    pub(crate) tool: Tool,
    pub(crate) tool_defaults: ToolDefaults,
    pub(crate) tool_defaults_path: Option<std::path::PathBuf>,
    pub(crate) sel: Selection,
    pub(crate) region_ring: usize,
    /// the line or area whose points are shown for editing (double-click or "Edit points")
    pub(crate) point_edit: Option<usize>,
    /// box-selected points: (layer, area ring, sorted point indices)
    point_sel: Option<(usize, usize, Vec<usize>)>,
    pub(crate) tl: TimelineView,
    workspace_layout: crate::workspace::Layout,
    reset_workspace_panels: bool,
    pub(crate) history: History,
    tiles: TileCache,
    tex: TileTextures,
    last_shape: Shape,
    draft: Draft,
    surface_pick: Option<crate::tracking::LayerId>,
    surface_region: Option<surface_region::Draft>,
    pub(crate) template_library: crate::templates::Library,
    pub(crate) motion_favorites: crate::motion::Favorites,
    sound_library: crate::sound_library::Browser,
    shortcuts: Shortcuts,
    pub(crate) water_scan: Option<crate::water::editor::Pending>,
    layer_path_target: Option<crate::tracking::LayerId>,
    model_info: crate::model_playback::InfoCache,
    drag: Option<Drag>,
    space: SpaceKey,
    /// playhead and stops the camera last followed
    synced: (f32, Vec<CameraStop>),
    /// pitch from, to, start time
    pitch_anim: Option<(f32, f32, f64)>,
    pub(crate) map_rect: Rect,
    /// Canvas to the right of the tool strip, so drawers open from the left menu edge.
    pub(crate) canvas_rect: Rect,
    pub(crate) status: String,
    about: bool,
    export_open: bool,
    job: Option<export::Job>,
    snapshot_job: Option<export::SnapshotJob>,
    /// Background render of the playhead frame shown in the Export popup, tagged with its aspect.
    cover_job: Option<(Aspect, export::SnapshotJob)>,
    cover: Option<(Aspect, Option<TextureHandle>)>,
    export_was_open: bool,
    bundle_job: Option<(PathBuf, crate::map_services::Job<PathBuf>)>,
    audio_probe: Option<(AudioProbe, crate::map_services::Job<f32>)>,
    template_load: Option<crate::map_services::Job<crate::templates::Library>>,
    /// outcome of the last export: done, warnings or the error
    export_msg: String,
    /// project before the inspector interaction under way
    pub(crate) insp_before: Option<Project>,
    thumbs: [TextureHandle; project::MapStyle::PICKER.len()],
    atlas_thumbs: std::cell::RefCell<[Option<TextureHandle>; crate::regional_atlas::STYLES.len()]>,
    pub(crate) icon_tex: HashMap<u64, TextureHandle>,
    pub(crate) icon_err: String,
    pub(crate) media_mask_edit: bool,
    pub(crate) media_warp_edit: bool,
    audio: crate::audio::Preview,
    map_settings: bool,
    map_import: Option<crate::import::selection::Dialog>,
    alignment_guides: bool,
    map_tools: crate::map_tools::MapTools,
    video_import: Option<crate::video::ImportJob>,
    layer_video_import: Option<LayerVideoImport>,
    model_import: Option<crate::model3d::ImportJob>,
    model_archive: Option<crate::model3d::archive::Picker>,
    model_library: crate::model3d::library::Browser,
    pub(crate) source_relink: Option<crate::media_source::RelinkJob>,
    pub(crate) motion_job: Option<crate::motion_analysis::Job>,
    pub(crate) person_matte_job: Option<crate::person_matte::Job>,
    pub(crate) video_people_job: Option<crate::person_matte::sequence::Job>,
    pub(crate) footage_draw: Option<crate::footage_region::Drawing>,
    anchor_fix: Option<crate::tracking::LayerId>,
    /// installed font families currently loaded into the editor (those the project's text boxes use)
    fonts_loaded: Vec<(String, u16)>,
    /// all installed families, listed the first time the font picker opens
    pub(crate) font_list: Option<std::sync::Arc<Vec<String>>>,
    /// playing a short effect preview; stops at this time
    pub(crate) preview_until: Option<f32>,
    /// last tool used in each tool-strip family (Image, Path, Location, Text)
    last_image_tool: Tool,
    /// amenity icon the Amenity tool places
    amenity: &'static str,
    /// Chart dialog while the Chart tool is on: the chart being set up, preview time, playing
    chart_draft: Option<(Layer, f32, bool)>,
    /// callout look the Callout tool places (index into CALLOUTS); None = the picker is open
    pub(crate) callout_preset: Option<usize>,
    /// a click outside hid the icon library drawer; the tool stays on so map clicks place the icon
    amenity_drawer_hidden: bool,
    /// the picker restyles the selected callout
    pub(crate) callout_restyle: bool,
}

impl App {
    pub fn new(cc: &eframe::CreationContext) -> Self {
        let ctx = cc.egui_ctx.clone();
        // bundled fonts only (with NotoEmoji), the same set the export context uses
        ctx.set_fonts(crate::theme::fonts());
        crate::theme::apply(&ctx);
        let rc = ctx.clone();
        let cache = TileCache::with_mode(
            crate::tiles::cache_dir(),
            Box::new(move || rc.request_repaint()),
            crate::tiles::Mode::Auto,
        );
        let mut app = Self::with_tiles(&ctx, cache);
        app.new_style_path =
            dirs::data_local_dir().map(|dir| dir.join("openmapvideo/new-project-style.json"));
        if let Some(style) = app
            .new_style_path
            .as_ref()
            .and_then(|path| std::fs::read(path).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .filter(|style| project::MapStyle::PICKER.contains(style))
        {
            app.new_style = style;
            app.project = app.new_project();
            app.clean = Some(app.project.clone());
        }
        let dir = dirs::data_local_dir()
            .unwrap_or_else(std::env::temp_dir)
            .join("openmapvideo/recovery");
        match crate::recovery::latest(&dir) {
            Ok(candidate) => app.recovery_candidate = candidate,
            Err(e) => app.status = format!("Could not inspect recovery files: {e}"),
        }
        app.recovery = Some(crate::recovery::Session::new(dir, &app.project));
        app.map_tools.load_settings();
        if let Some(path) = crate::workspace::Layout::path() {
            match crate::workspace::Layout::load(&path) {
                Ok(layout) => app.workspace_layout = layout,
                Err(error) => app.status = format!("Could not read workspace layout: {error}"),
            }
        }
        if let Some(dir) = dirs::data_local_dir() {
            // read on a worker: a big template folder must not stall the first frame
            let templates = dir.join("openmapvideo/templates");
            app.template_library = crate::templates::Library::at(templates.clone());
            app.template_load = Some(crate::map_services::Job::spawn(move || {
                Ok(crate::templates::Library::open(templates)?)
            }));
            app.motion_favorites =
                crate::motion::Favorites::open(dir.join("openmapvideo/motion-favorites"));
            app.sound_library = crate::sound_library::Browser::with_favorites(
                dir.join("openmapvideo/sound-favorites"),
            );
            app.model_library = crate::model3d::library::Browser::with_favorites(
                dir.join("openmapvideo/model-favorites"),
            );
            app.shortcuts = Shortcuts::load(dir.join("openmapvideo/keyboard-shortcuts.json"));
            crate::color_picker::set_store(&ctx, dir.join("openmapvideo/saved-colours.json"));
            let path = dir.join("openmapvideo/tool-defaults.json");
            app.tool_defaults = ToolDefaults::load(&path);
            app.tool_defaults_path = Some(path);
        }
        app
    }

    pub(crate) fn with_tiles(ctx: &egui::Context, tiles: TileCache) -> Self {
        let thumbs = project::MapStyle::PICKER.map(|style| {
            let bytes = match style {
                project::MapStyle::Satellite => {
                    let tile = crate::regional_atlas::satellite(crate::geo::TileId { z: 4, x: 12, y: 7 });
                    return ctx.load_texture(style.label(), tile, egui::TextureOptions::LINEAR);
                }
                project::MapStyle::Streets => {
                    include_bytes!("../assets/style-streets.png").as_slice()
                }
                project::MapStyle::Dark => include_bytes!("../assets/style-dark.png").as_slice(),
                project::MapStyle::Detailed => {
                    include_bytes!("../assets/style-detailed.png").as_slice()
                }
                project::MapStyle::Waterways => {
                    include_bytes!("../assets/style-waterways.png").as_slice()
                }
                project::MapStyle::Terrain => {
                    include_bytes!("../assets/style-terrain.png").as_slice()
                }
                _ => include_bytes!("../assets/style-light.png").as_slice(),
            };
            let img = image::load_from_memory(bytes)
                .expect("bundled thumbnail")
                .to_rgba8();
            let size = [img.width() as usize, img.height() as usize];
            let mut thumb = egui::ColorImage::from_rgba_unmultiplied(size, &img);
            if let Some(palette) = style.palette() {
                crate::map_palette::apply(&mut thumb, palette);
            }
            ctx.load_texture(style.label(), thumb, egui::TextureOptions::LINEAR)
        });
        let project = Project { style: project::MapStyle::Satellite, ..Default::default() };
        App {
            clean: Some(project.clone()),
            new_style: project.style,
            project,
            path: None,
            unsaved_prompt: None,
            new_style_path: None,
            close_window: false,
            recovery: None,
            recovery_candidate: None,
            canvas_text: None,
            title_edit: None,
            project_switch: None,
            recovery_close: RecoveryClose::Idle,
            cam: START,
            playhead: 0.0,
            playing: false,
            tool: Tool::Select,
            tool_defaults: ToolDefaults::default(),
            tool_defaults_path: None,
            sel: Selection::None,
            region_ring: 0,
            point_edit: None,
            point_sel: None,
            tl: TimelineView::default(),
            workspace_layout: Default::default(),
            reset_workspace_panels: false,
            history: History::default(),
            tiles,
            tex: TileTextures::for_editor(),
            last_shape: Shape::Polygon,
            draft: Draft::default(),
            surface_pick: None,
            surface_region: None,
            water_scan: None,
            template_library: Default::default(),
            motion_favorites: Default::default(),
            sound_library: Default::default(),
            shortcuts: Default::default(),
            layer_path_target: None,
            model_info: Default::default(),
            drag: None,
            space: SpaceKey::default(),
            synced: (0.0, vec![]),
            pitch_anim: None,
            delete_owner_pending: None,
            map_rect: Rect::NOTHING,
            canvas_rect: Rect::NOTHING,
            status: String::new(),
            about: false,
            export_open: false,
            job: None,
            snapshot_job: None,
            cover_job: None,
            cover: None,
            export_was_open: false,
            bundle_job: None,
            audio_probe: None,
            template_load: None,
            export_msg: String::new(),
            insp_before: None,
            thumbs,
            atlas_thumbs: Default::default(),
            icon_tex: HashMap::new(),
            audio: Default::default(),
            map_settings: false,
            map_import: None,
            alignment_guides: false,
            map_tools: Default::default(),
            video_import: None,
            layer_video_import: None,
            model_import: None,
            model_archive: None,
            model_library: Default::default(),
            source_relink: None,
            motion_job: None,
            person_matte_job: None,
            video_people_job: None,
            footage_draw: None,
            anchor_fix: None,
            fonts_loaded: vec![],
            font_list: None,
            preview_until: None,
            last_image_tool: Tool::Popup,
            amenity: crate::amenities::AMENITIES[0].key,
            chart_draft: None,
            callout_preset: None,
            amenity_drawer_hidden: false,
            callout_restyle: false,
            icon_err: String::new(),
            media_mask_edit: false,
            media_warp_edit: false,
        }
    }

    pub(crate) fn layer_video_importing(&self) -> bool {
        self.layer_video_import.is_some()
    }

    pub(crate) fn overlay_video_frame(
        &self,
        index: usize,
    ) -> Option<(String, std::sync::Arc<image::RgbaImage>)> {
        let Layer::Overlay {
            media, start, end, ..
        } = &self.project.layers[index]
        else {
            return None;
        };
        if self.playhead < *start || self.playhead >= *end {
            return None;
        }
        let video = media.video.as_ref()?;
        self.tex.video.frame(
            &video.path,
            video.source_time(*start, self.playhead),
            media.video_people_matte,
            media.prepared_people_matte.as_deref(),
        )
    }

    pub(crate) fn choose_layer_video(&mut self, index: usize) {
        if self.layer_video_importing() || self.project.locked(index) {
            return;
        }
        let Some(previous) = self
            .project
            .layers
            .get(index)
            .and_then(LayerVideoTarget::from_layer)
        else {
            return;
        };
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Video", &["mp4", "mov", "mkv", "webm", "m4v"])
            .pick_file()
        else {
            return;
        };
        self.project.ensure_ids();
        self.layer_video_import = Some(LayerVideoImport {
            target: self.project.meta(index).id,
            previous,
            job: crate::video::ImportJob::start(path),
        });
        self.status = "Importing video…".into();
    }

    fn poll_layer_video(&mut self, ctx: &egui::Context) {
        let Some(pending) = &mut self.layer_video_import else {
            return;
        };
        let Some(result) = pending.job.poll() else {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
            return;
        };
        let pending = self.layer_video_import.take().unwrap();
        let mut clip = match result {
            Ok(imported) => imported.clip,
            Err(error) => {
                self.status = format!("Video import failed: {error:#}");
                return;
            }
        };
        let index = self
            .project
            .meta
            .iter()
            .position(|meta| meta.id == pending.target && !meta.locked);
        let before = self.project.clone();
        let Some(layer) = index.and_then(|i| self.project.layers.get_mut(i)) else {
            self.status = "The layer changed during video import.".into();
            return;
        };
        if LayerVideoTarget::from_layer(layer) != Some(pending.previous) {
            self.status = "The layer's media changed during video import.".into();
            return;
        }
        clip.muted = true;
        match layer {
            Layer::Template { content, .. } => {
                let history = content.history.as_mut().unwrap();
                history.video = Some(clip);
                history.photo = None;
            }
            Layer::Region(region) => region
                .video_card
                .get_or_insert_with(Default::default)
                .replace(clip),
            _ => unreachable!(),
        }
        self.history.commit(before);
        self.status = "Video imported.".into();
    }

    fn request_project_switch(
        &mut self,
        project: Project,
        path: Option<PathBuf>,
        recovering: bool,
    ) {
        if self.recovery_close != RecoveryClose::Idle {
            return;
        }
        self.project_switch = Some(ProjectSwitch {
            project,
            path,
            recovering,
        });
        self.poll_project_switch();
    }

    fn poll_project_switch(&mut self) {
        if self.project_switch.is_none() {
            return;
        }
        if let Some(recovery) = &mut self.recovery {
            match recovery.poll_snapshot(&self.project) {
                Ok(true) => {}
                Ok(false) => {
                    self.status = "Preserving current project before switching…".into();
                    return;
                }
                Err(error) => {
                    self.project_switch = None;
                    self.status = format!("Could not preserve previous project recovery: {error}");
                    return;
                }
            }
        }
        let Some(ProjectSwitch {
            project,
            path,
            recovering,
        }) = self.project_switch.take()
        else {
            return;
        };
        self.status = if recovering {
            self.recovery_candidate = None;
            "Recovered project. Save it to keep an explicit copy.".into()
        } else if let Some(path) = &path {
            format!("Opened {}", path.display())
        } else {
            "New project".into()
        };
        self.reset(project, path);
        if recovering {
            self.clean = None;
            if let Some(recovery) = &mut self.recovery
                && let Err(error) = recovery.mark_unsaved(&self.project) {
                    self.status = format!("Could not preserve the recovered project: {error:#}");
                }
        }
    }

    fn poll_recovery_close(&mut self, ctx: &egui::Context) {
        let requested = ctx.input(|input| input.viewport().close_requested());
        let bundle_failed = self.poll_bundle(ctx) == Some(false);
        if self.recovery_close == RecoveryClose::Discard {
            return;
        }
        if self.recovery_close == RecoveryClose::Failed {
            if requested {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            }
            return;
        }
        if !requested && self.recovery_close != RecoveryClose::Saving {
            return;
        }
        if requested {
            self.project_switch = None;
        }
        if self.bundle_job.is_some() || bundle_failed {
            if requested {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            }
            self.recovery_close = if bundle_failed {
                RecoveryClose::Idle
            } else {
                self.status = "Finishing the portable copy before closing…".into();
                RecoveryClose::Saving
            };
            return;
        }
        let saved = self
            .recovery
            .as_mut()
            .map_or(Ok(true), |recovery| recovery.poll_snapshot(&self.project));
        match saved {
            Ok(true) => {
                self.recovery_close = RecoveryClose::Ready;
                if !requested {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
            Ok(false) => {
                self.recovery_close = RecoveryClose::Saving;
                self.status = "Preserving current project before closing…".into();
                if requested {
                    ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                }
                ctx.request_repaint_after(Duration::from_millis(30));
            }
            Err(error) => {
                self.recovery_close = RecoveryClose::Failed;
                self.status =
                    format!("Could not preserve project recovery before closing: {error}");
                if requested {
                    ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                }
            }
        }
    }

    fn new_project(&self) -> Project {
        Project { style: self.new_style, ..Default::default() }
    }

    /// A chosen map style becomes the one new projects start with.
    fn remember_style(&mut self, style: project::MapStyle) {
        self.new_style = style;
        if let Some(path) = &self.new_style_path
            && let Err(error) = serde_json::to_vec(&style)
                .map_err(anyhow::Error::from)
                .and_then(|bytes| crate::workspace::write_atomic(path, &bytes))
        {
            self.status = format!("Could not remember the map style: {error}");
        }
    }

    /// Whether the project differs from its file (or, untitled, from the empty project it started as).
    fn unsaved(&self) -> bool {
        self.clean.as_ref() != Some(&self.project)
    }

    /// Run `action` now, or first ask whether to save the changes it would close.
    fn after_saving(&mut self, action: Unsaved) {
        if self.unsaved() {
            self.unsaved_prompt = Some(action);
        } else {
            self.run_unsaved(action);
        }
    }

    fn run_unsaved(&mut self, action: Unsaved) {
        match action {
            Unsaved::Close => self.close_window = true,
            Unsaved::New => self.request_project_switch(self.new_project(), None, false),
            Unsaved::Open => self.open(),
            Unsaved::OpenPath(path) => self.open_project(path),
        }
    }

    fn unsaved_dialog(&mut self, ctx: &egui::Context) {
        let Some(action) = self.unsaved_prompt.clone() else {
            return;
        };
        let name = self
            .path
            .as_ref()
            .and_then(|path| path.file_name())
            .map_or_else(|| "Untitled".to_owned(), |name| name.to_string_lossy().into_owned());
        let (mut save, mut discard, mut cancel) = (false, false, false);
        let modal = egui::Modal::new(egui::Id::unique("save-changes"))
            .frame(crate::theme::dialog_frame(ctx))
            .show(ctx, |ui| {
                ui.set_max_width(380.0);
                ui.spacing_mut().item_spacing = vec2(8.0, 10.0);
                crate::theme::popup_header(ui, &format!("Save changes to {name}?"), false);
                ui.label("Your changes will be lost if you don't save them.");
                ui.add_space(4.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    save = ui
                        .add(egui::Button::new("Save").selected(true).min_size(vec2(96.0, 28.0)))
                        .clicked();
                    cancel = ui.add(egui::Button::new("Cancel").min_size(vec2(0.0, 28.0))).clicked();
                    discard = ui
                        .add(egui::Button::new("Don't Save").min_size(vec2(0.0, 28.0)))
                        .clicked();
                });
            });
        if modal.should_close() {
            cancel = true;
        }
        if save {
            self.save(false);
            // a cancelled file dialog or failed save keeps the prompt's work open
            if self.unsaved() {
                self.unsaved_prompt = None;
                return;
            }
        } else if discard {
            if let Some(recovery) = &mut self.recovery
                && let Err(error) = recovery.discard(&self.project)
            {
                self.status = format!("Could not clear recovery files: {error}");
            }
            if action == Unsaved::Close {
                self.recovery_close = RecoveryClose::Discard;
            }
            // nothing to save any more: the action below must not ask again
            self.clean = Some(self.project.clone());
        } else if cancel {
            self.unsaved_prompt = None;
            return;
        } else {
            return;
        }
        self.unsaved_prompt = None;
        self.run_unsaved(action);
    }

    fn recovery_close_dialog(&mut self, ctx: &egui::Context) {
        if self.recovery_close != RecoveryClose::Failed {
            return;
        }
        let mut close = false;
        let mut keep_editing = false;
        let dialog = egui::Modal::new(egui::Id::unique("recovery-close-error"))
            .frame(crate::theme::dialog_frame(ctx))
            .show(ctx, |ui| {
                ui.set_width((ctx.content_rect().width() - 56.).clamp(240., 400.));
                crate::theme::popup_header(ui, "Recovery snapshot failed", false);
                crate::theme::dialog_message(ui, &self.status);
                ui.label(
                    "Keep editing to save the project, or close without preserving recent edits.",
                );
                ui.horizontal_wrapped(|ui| {
                    keep_editing = ui.button("Keep editing").clicked();
                    close = ui.button("Close without recovery").clicked();
                });
            });
        if close {
            self.recovery_close = RecoveryClose::Discard;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        } else if keep_editing || dialog.should_close() {
            self.recovery_close = RecoveryClose::Idle;
        }
    }

    fn reset(&mut self, project: Project, path: Option<PathBuf>) {
        self.canvas_text = None;
        self.title_edit = None;
        if let Some(recovery) = &mut self.recovery {
            recovery.reset(&project);
        }
        self.video_import = None;
        self.map_import = None;
        self.audio.stop_audition();
        self.layer_video_import = None;
        self.model_import = None;
        self.model_archive = None;
        self.model_library.open = false;
        self.surface_pick = None;
        self.surface_region = None;
        self.footage_draw = None;
        self.anchor_fix = None;
        if let Some(job) = &mut self.source_relink {
            job.abandon();
        }
        if let Some(job) = &mut self.motion_job {
            job.abandon();
        }
        if let Some(job) = &mut self.person_matte_job {
            job.cancel();
        }
        if let Some(job) = &self.video_people_job {
            job.cancel();
        }
        self.delete_owner_pending = None;
        self.water_scan = None;
        self.map_tools.cancel_pick();
        self.map_tools.cancel_request();
        self.project = project;
        self.project.ensure_ids();
        timeline::remember_tracks(&mut self.project);
        self.clean = Some(self.project.clone());
        self.path = path;
        self.history = History::default();
        self.sel = Selection::None;
        self.region_ring = 0;
        self.media_mask_edit = false;
        self.media_warp_edit = false;
        self.draft = Draft::default();
        self.layer_path_target = None;
        self.drag = None;
        (self.playhead, self.playing, self.cam) = (0.0, false, START);
        self.synced.0 = -1.0; // follow the new project's stops
        self.insp_before = None;
    }

    fn toggle_play(&mut self) {
        if !self.playing && self.playhead >= self.project.duration {
            self.playhead = 0.0;
        }
        self.playing = !self.playing;
        self.preview_until = None; // Space or the play button means normal playback
    }

    /// Closes every gallery drawer, so opening one never stacks it over another.
    pub(crate) fn toggle_audio_library(&mut self) {
        let open = !self.sound_library.open;
        self.close_drawers();
        self.sound_library.open = open;
    }

    fn close_drawers(&mut self) {
        self.map_tools.cancel_pick();
        self.map_tools.open = false;
        self.model_library.open = false;
        if self.sound_library.open {
            self.sound_library.open = false;
            self.audio.stop_audition();
        }
        self.callout_restyle = false;
        if matches!(self.tool, Tool::TextFx | Tool::Amenity | Tool::Chart)
            || (self.tool == Tool::Callout && self.callout_preset.is_none())
        {
            self.set_tool(Tool::Select);
        }
    }

    fn set_tool(&mut self, t: Tool) {
        self.point_edit = None;
        self.amenity_drawer_hidden = false;
        if matches!(
            t,
            Tool::TextFx | Tool::Amenity | Tool::Chart | Tool::Callout
        ) {
            self.close_drawers();
        }
        self.canvas_text = None;
        if matches!(t, Tool::Popup | Tool::Overlay) {
            self.last_image_tool = t;
        }
        if t != Tool::Select {
            self.map_tools.cancel_pick();
        }
        self.surface_pick = None;
        self.surface_region = None;
        if self.layer_path_target.take().is_some() {
            self.draft = Draft::default();
            self.drag = None;
        }
        if matches!(
            self.drag,
            Some(
                Drag::Footage { .. }
                    | Drag::RouteVertex { .. }
                    | Drag::ArrowEnd { .. }
                    | Drag::ModelPath { .. }
                    | Drag::Resize { .. }
                    | Drag::Width { .. }
                    | Drag::Rotate { .. }
                    | Drag::Geometry { .. }
            )
        ) && let Some(
            Drag::Footage { before, .. }
            | Drag::RouteVertex { before, .. }
            | Drag::ArrowEnd { before, .. }
            | Drag::ModelPath { before, .. }
            | Drag::Resize { before, .. }
            | Drag::Width { before, .. }
            | Drag::Rotate { before, .. }
            | Drag::Geometry { before, .. },
        ) = self.drag.take()
        {
            self.project = before;
        }
        self.footage_draw = None;
        self.anchor_fix = None;
        // choosing the Callout tool (again) opens its picker
        if t == Tool::Callout {
            self.callout_preset = None;
        }
        if t != self.tool {
            self.draft = Draft::default();
            self.drag = None;
        }
        self.tool = t;
    }

    fn drafting(&self) -> bool {
        self.layer_path_target.is_some() || !self.draft.pts.is_empty() || !self.draft.pen.is_empty()
    }

    pub(crate) fn view(&self, rect: Rect) -> View {
        View::new(&self.cam, rect.size().into(), self.project.globe)
    }

    // ------------------------------------------------------------ keyboard

    fn keys(&mut self, ctx: &egui::Context) -> Vec<Shortcut> {
        if self.canvas_text.is_some()
            || self.title_edit.is_some()
            || self.shortcuts.capturing()
            || self.map_import.is_some()
            || self.model_archive.is_some()
            || self.export_open
            || self.unsaved_prompt.is_some()
            || self.recovery_candidate.is_some()
            || self.delete_owner_pending.is_some()
            || ctx.memory(|m| m.top_modal_layer().is_some())
            || egui::Popup::is_any_open(ctx)
        {
            self.space = SpaceKey::default();
            return Vec::new();
        }
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            // Leave Escape available to the foreground field or drawer.
            if crate::theme::typing(ctx)
                || self.map_tools.open || self.sound_library.open || self.model_library.open
                || self.callout_restyle
                || matches!(self.tool, Tool::TextFx | Tool::Chart)
                || (self.tool == Tool::Amenity && !self.amenity_drawer_hidden)
                || (self.tool == Tool::Callout && self.callout_preset.is_none())
            {
                self.space = SpaceKey::default();
                return Vec::new();
            }
            if self.tl.cancel_marquee(ctx) {
                ctx.input_mut(|input| input.consume_key(input.modifiers, Key::Escape));
                return Vec::new();
            }
            if self.map_tools.wants_pick() {
                self.map_tools.cancel_pick();
                self.status = "Map picking cancelled.".into();
            }
            if self.surface_region.take().is_some() {
                self.status = "Surface region drawing cancelled.".into();
            }
            if self.surface_pick.take().is_some() {
                self.status = "Surface selection cancelled.".into();
            }
        }
        if ctx.egui_wants_keyboard_input() {
            self.space = SpaceKey::default();
            return Vec::new();
        }
        let mut toggle = false;
        let mut cancel_group = false;
        let mut tool = None;
        let drafting =
            self.drafting() || self.footage_draw.is_some() || self.surface_region.is_some();
        let commands = ctx.input_mut(|input| {
            for event in &input.events {
                if let Event::Key {
                    key: Key::Space,
                    pressed,
                    repeat: false,
                    modifiers,
                    ..
                } = event
                    && (!pressed || modifiers.is_none())
                {
                    toggle |= self.space.key(*pressed) && self.shortcuts.plays_on_space();
                }
            }
            if self.point_edit.is_some() && input.consume_key(Modifiers::NONE, Key::Enter) {
                self.point_edit = None;
            }
            if input.consume_key(Modifiers::NONE, Key::Escape) {
                self.point_edit = None;
                cancel_group = self.sel == Selection::Batch;
                if !drafting && self.drag.is_none() {
                    tool = Some(Tool::Select);
                }
                self.draft = Draft::default();
                self.footage_draw = None;
                self.anchor_fix = None;
                if self.layer_path_target.is_some() {
                    tool = Some(Tool::Select);
                }
                self.layer_path_target = None;
                if let Some(
                    Drag::Vertex { before, .. }
                    | Drag::Footage { before, .. }
                    | Drag::RouteVertex { before, .. }
                    | Drag::ArrowEnd { before, .. }
                    | Drag::ModelPath { before, .. }
                    | Drag::Resize { before, .. }
                    | Drag::Width { before, .. }
                    | Drag::Rotate { before, .. }
                    | Drag::Geometry { before, .. },
                ) = self.drag.take()
                {
                    self.project = before;
                }
            }
            self.shortcuts.take(input, |_| true)
        });
        if cancel_group {
            timeline::cancel_batch(ctx, &mut self.project, &mut self.sel);
        }
        if toggle {
            self.toggle_play();
        }
        let mut timeline = Vec::new();
        for action in commands {
            match action {
                Shortcut::NewProject => self.after_saving(Unsaved::New),
                Shortcut::Open => self.after_saving(Unsaved::Open),
                Shortcut::Save => self.save(false),
                Shortcut::SaveAs => self.save(true),
                Shortcut::Export => self.export_open = true,
                Shortcut::Play => {
                    if !self.shortcuts.plays_on_space() {
                        self.toggle_play();
                    }
                }
                Shortcut::Finish if drafting => self.finish_draft(),
                Shortcut::Undo if drafting => {
                    if let Some(drawing) = &mut self.surface_region {
                        drawing.undo_vertex();
                    } else if let Some(drawing) = &mut self.footage_draw {
                        drawing.remove_last();
                    } else if self.draft.pen.pop().is_none() {
                        self.draft.pts.pop();
                    }
                }
                Shortcut::RotateLeft => self.cam.bearing = (self.cam.bearing - 5.).rem_euclid(360.),
                Shortcut::RotateRight => {
                    self.cam.bearing = (self.cam.bearing + 5.).rem_euclid(360.)
                }
                Shortcut::TiltUp => self.cam.pitch = (self.cam.pitch + 5.).clamp(0., 60.),
                Shortcut::TiltDown => self.cam.pitch = (self.cam.pitch - 5.).clamp(0., 60.),
                Shortcut::Delete if !self.selected_points().is_empty() => {
                    self.delete_selected_points();
                }
                action if action.timeline() => timeline.push(action),
                action => {
                    if let Some((_, selected)) =
                        TOOL_SHORTCUTS.iter().find(|(key, _)| *key == action)
                    {
                        tool = Some(*selected);
                    }
                }
            }
        }
        if let Some(t) = tool {
            let t = match t {
                Tool::Region(_) => Tool::Region(self.last_shape),
                Tool::Popup => self.last_image_tool,
                t => t,
            };
            self.set_tool(t);
        }
        timeline
    }

    pub(crate) fn map_tile_mode(&self) -> crate::tiles::Mode {
        self.tiles.mode()
    }

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        use crate::theme::labeled_button;
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            // every control: one height, one padding, one gap between groups
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.spacing_mut().button_padding = vec2(8.0, 4.0);
            ui.spacing_mut().interact_size.y = 30.0;
            group(ui, |ui| {
                if labeled_button(
                    ui,
                    icon::NEW,
                    "New",
                    &self
                        .shortcuts
                        .tip(ui.ctx(), Shortcut::NewProject, "New project"),
                )
                .clicked()
                {
                    self.after_saving(Unsaved::New);
                }
                if labeled_button(
                    ui,
                    icon::OPEN,
                    "Open",
                    &self.shortcuts.tip(ui.ctx(), Shortcut::Open, "Open project"),
                )
                .clicked()
                {
                    self.after_saving(Unsaved::Open);
                }
                if labeled_button(
                    ui,
                    icon::SAVE,
                    "Save",
                    &self.shortcuts.tip(ui.ctx(), Shortcut::Save, "Save"),
                )
                .clicked()
                {
                    self.save(false);
                }
                if labeled_button(
                    ui,
                    icon::SAVE_AS,
                    "Save as",
                    &self.shortcuts.tip(ui.ctx(), Shortcut::SaveAs, "Save as…"),
                )
                .clicked()
                {
                    self.save(true);
                }
                if ui
                    .add_enabled_ui(self.bundle_job.is_none(), |ui| {
                        labeled_button(ui, icon::PACKAGE, "Bundle", "Save portable bundle")
                    })
                    .inner
                    .clicked()
                {
                    self.bundle();
                }
            });
            let before = self.project.clone();
            aspect_segments(ui, &mut self.project.export.aspect);

            if self.project != before {
                self.history.commit(before);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                // primary action, shadcn "default" button: foreground-coloured fill
                let (fill, text) = (ui.visuals().strong_text_color(), ui.visuals().panel_fill);
                let export = egui::Button::new((
                    egui::RichText::new(icon::EXPORT).size(16.).color(text),
                    egui::RichText::new("Export…").color(text).strong(),
                ))
                .fill(fill);
                let export = group(ui, |ui| ui.add(export));
                crate::theme::focus_ring(ui, export.rect, &export);
                let tip = self
                    .shortcuts
                    .tip(ui.ctx(), Shortcut::Export, "Export video or GIF");
                if crate::theme::tool_label(export, "Export", &tip).clicked() {
                    self.export_open = true;
                }
                group(ui, |ui| {
                    if icon_button(ui, icon::INFO, "About").clicked() {
                        self.about = true;
                    }
                    self.workspace_menu(ui);
                    let dark = ui.visuals().dark_mode;
                    let (i, tip, next) = if dark {
                        (icon::SUN, "Light mode", egui::Theme::Light)
                    } else {
                        (icon::MOON, "Dark mode", egui::Theme::Dark)
                    };
                    if icon_button(ui, i, tip).clicked() {
                        ui.ctx().set_theme(next);
                    }
                });
            });
        });
    }

    fn workspace_menu(&mut self, ui: &mut egui::Ui) {
        use crate::workspace::Layout;
        let menu = ui.menu_button(egui::RichText::new(icon::LAYOUT).size(16.0), |ui| {
            for layout in Layout::ALL {
                if layout.menu_row(ui, self.workspace_layout == layout).clicked() {
                    self.set_workspace_layout(layout);
                    ui.close();
                }
            }
            ui.separator();
            if crate::theme::menu_item(ui, icon::UNDO, "Reset layout", false).clicked() {
                self.set_workspace_layout(Layout::default());
                self.reset_workspace_panels = true;
                self.tl.reset_workspace_layout();
                ui.close();
            }
            ui.separator();
            if crate::theme::menu_item(ui, icon::PENCIL_SIMPLE_LINE, "Keyboard shortcuts…", false).clicked() {
                self.shortcuts.open = true;
                ui.close();
            }
        });
        crate::theme::tool_label(menu.response, "Workspace layout", "Workspace layout and keyboard shortcuts");
    }

    fn set_workspace_layout(&mut self, layout: crate::workspace::Layout) {
        self.workspace_layout = layout;
        if let Some(path) = crate::workspace::Layout::path()
            && let Err(error) = layout.save(&path)
        {
            self.status = format!("Could not save workspace layout: {error}");
        }
    }

    fn open(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("Open Map Video projects", &["omv", "json"])
            .pick_file()
        {
            self.open_project(path);
        }
    }

    pub(crate) fn open_project(&mut self, path: PathBuf) {
        match project::load(&path) {
            Ok(project) => self.request_project_switch(project, Some(path), false),
            Err(error) => self.status = format!("Could not open {}: {error}", path.display()),
        }
    }

    fn save(&mut self, as_new: bool) {
        let path = match (&self.path, as_new) {
            (Some(p), false) => Some(p.clone()),
            _ => choose_project_output("Untitled.omv"),
        };
        let Some(p) = path else { return };
        if self.bundle_job.as_ref().is_some_and(|(destination, _)| {
            std::path::absolute(&p).is_ok_and(|path| path == *destination)
                || std::fs::canonicalize(&p)
                    .ok()
                    .zip(std::fs::canonicalize(destination).ok())
                    .is_some_and(|(a, b)| a == b)
        }) {
            self.status = "A portable bundle is being saved to this file.".into();
            return;
        }
        match project::save(&self.project, &p) {
            Ok(()) => {
                self.status = format!("Saved {}", p.display());
                self.path = Some(p);
                self.clean = Some(self.project.clone());
                if let Some(recovery) = &mut self.recovery {
                    recovery.mark_clean(&self.project);
                }
            }
            Err(e) => self.status = format!("Could not save: {e}"),
        }
    }

    fn bundle(&mut self) {
        let Some(path) = choose_project_output("Portable.omv") else {
            return;
        };
        self.start_bundle(path);
    }

    fn start_bundle(&mut self, path: PathBuf) {
        if self.bundle_job.is_some() {
            return;
        }
        let path = match std::path::absolute(path) {
            Ok(path) => path,
            Err(error) => {
                self.status = format!("Could not resolve portable bundle path: {error}");
                return;
            }
        };
        let destination = path.clone();
        let project = self.project.clone();
        self.bundle_job = Some((
            path,
            crate::map_services::Job::spawn(move || crate::assets::bundle(&project, &destination)),
        ));
        self.status = "Saving portable bundle…".into();
    }

    fn poll_bundle(&mut self, ctx: &egui::Context) -> Option<bool> {
        let (_, job) = self.bundle_job.as_ref()?;
        let Some(result) = job.poll() else {
            ctx.request_repaint_after(Duration::from_millis(100));
            return None;
        };
        self.bundle_job = None;
        let saved = result.is_ok();
        self.status = match result {
            Ok(path) => format!(
                "Portable copy saved to {}. Move it together with its .assets folder.",
                path.display()
            ),
            Err(error) => format!("Could not bundle project: {error:#}"),
        };
        Some(saved)
    }

    fn motion_job_window(&self, ctx: &egui::Context) {
        let Some(job) = &self.motion_job else {
            return;
        };
        if job.is_abandoned() {
            return;
        }
        let mut open = true;
        let centre = self.popup_centre(ctx);
        crate::theme::popup(ctx, "Motion analysis", centre, 320.0, &mut open, |ui| {
                ui.label(
                    self.project
                        .tracking
                        .get(&job.track)
                        .map_or("Motion track", |track| track.name.as_str()),
                );
                ui.weak("Verifying source and estimating footage motion…");
                ui.add(
                    egui::ProgressBar::new(
                        job.progress.load(std::sync::atomic::Ordering::Relaxed) as f32 / 1000.0,
                    )
                    .show_percentage(),
                );
                if ui.button("Cancel motion analysis").clicked() {
                    job.cancel();
                }
            });
        if !open {
            job.cancel();
        }
    }

    pub(crate) fn poll_motion_analysis(&mut self, ctx: &egui::Context) {
        let Some(job) = &mut self.motion_job else {
            return;
        };
        let Some(result) = job.poll() else {
            ctx.request_repaint_after(Duration::from_millis(50));
            return;
        };
        let abandoned = job.is_abandoned();
        self.motion_job = None;
        if abandoned {
            return;
        }
        self.status = match result {
            Ok(completed) => {
                let before = self.project.clone();
                if completed.apply(&mut self.project) {
                    self.history.commit(before);
                    completed.summary()
                } else {
                    "Motion result discarded because the attachment, track or source changed during analysis.".into()
                }
            }
            Err(error) => format!("Motion analysis failed: {error:#}"),
        };
    }

    pub(crate) fn request_layer_delete(&mut self, index: usize) {
        let owner = self.project.meta(index).id;
        if !crate::tracking::followers(&self.project, owner).is_empty() {
            self.delete_owner_pending = Some(owner);
            self.playing = false;
        } else {
            self.project.remove_layer(index);
            self.sel = Selection::None;
        }
    }

    fn tracking_delete_window(&mut self, ctx: &egui::Context) {
        let Some(owner) = self.delete_owner_pending else {
            return;
        };
        if !self.project.meta.iter().any(|meta| meta.id == owner) {
            self.delete_owner_pending = None;
            return;
        }
        let affected = crate::tracking::followers(&self.project, owner);
        let view = self.view(self.map_rect);
        let freeze = affected.iter().all(|&i| {
            if self.project.meta(i).model_attachment.is_some() {
                self.tex
                    .models
                    .attachment_evaluated(&self.project, i, self.playhead, &view)
                    .ok()
                    .flatten()
                    .is_some()
            } else {
                crate::tracking::can_freeze(&self.project, i, self.playhead, &view, self.map_rect)
            }
        });
        let keep=affected.iter().all(|&i| {
            if let Some(attachment)=self.project.meta(i).model_attachment {return attachment.remaining_parent(&self.project,owner);}
            let Some(binding)=self.project.meta(i).attachment else {return false;};
            std::iter::once(&binding.owner).chain(&binding.segments).any(|id|*id!=owner && self.project.meta.iter().enumerate().any(|(i,meta)|meta.id==*id && matches!(&self.project.layers[i],Layer::Overlay {media,..} if media.video.as_ref().is_some_and(|video|self.project.tracking.get(&binding.track).is_some_and(|track|track.asset==video.asset_id)))))
        });
        let mut choice = None;
        let mut cancel = false;
        let modal=egui::Modal::new(egui::Id::unique("delete-tracked-video"))
            .frame(crate::theme::dialog_frame(ctx)).show(ctx,|ui| {
            ui.set_width((ctx.content_rect().width() - 56.).clamp(240., 400.));
            crate::theme::popup_header(ui, "Delete tracked video?", false);
            ui.label(format!("Attached layers: {}",affected.len()));
            if ui.add_enabled(keep,egui::Button::new("Keep tracking on remaining clips")).clicked(){choice=Some(crate::tracking::DeleteMode::KeepSegments);}
            if ui.add_enabled(freeze,egui::Button::new("Keep layers here and delete video")).clicked(){choice=Some(crate::tracking::DeleteMode::Freeze);}
            ui.weak("Keeping layers here fixes them in place and removes their movement keyframes. Text effects keep playing.");
            if !freeze {ui.weak("To keep layers here, move to a frame where all attached layers are visible and tracked.");}
            if ui.button(egui::RichText::new("Delete video and attached layers").color(ui.visuals().error_fg_color)).clicked(){choice=Some(crate::tracking::DeleteMode::DeleteFollowers);}
            cancel=ui.button("Cancel").clicked();
        });
        if let Some(mode) = choice {
            let before = self.project.clone();
            if crate::tracking::delete_owner(
                &mut self.project,
                owner,
                mode,
                self.playhead,
                &view,
                self.map_rect,
            ) {
                self.history.commit(before);
                self.sel = Selection::None;
                self.delete_owner_pending = None;
            } else {
                self.status =
                    "The source or follower pose changed. Choose another deletion option.".into();
            }
        } else if cancel || modal.should_close() {
            self.delete_owner_pending = None;
        }
    }

    fn recovery_window(&mut self, ctx: &egui::Context) {
        let Some(path) = self.recovery_candidate.clone() else {
            return;
        };
        let mut recover = false;
        let mut dismiss = false;
        let age = std::fs::metadata(&path)
            .and_then(|meta| meta.modified())
            .ok()
            .and_then(|time| time.elapsed().ok())
            .map(|age| age.as_secs() / 60);
        let modal = egui::Modal::new(egui::Id::unique("recover-previous-session"))
            .frame(crate::theme::dialog_frame(ctx)).show(ctx, |ui| {
            ui.set_max_width(400.0);
            ui.spacing_mut().item_spacing = vec2(8.0, 10.0);
            crate::theme::popup_header(ui, "Recover previous session?", false);
            ui.label("Open the last autosave as an unsaved project or continue with your current project.");
            if let Some(minutes) = age {
                ui.weak(match minutes {
                    0 => "Saved less than a minute ago".to_owned(),
                    1 => "Saved 1 minute ago".to_owned(),
                    m => format!("Saved {m} minutes ago"),
                });
            }
            ui.add_space(4.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                recover = ui.add(egui::Button::new("Recover project").selected(true).min_size(vec2(132.0, 28.0))).clicked();
                dismiss = ui.add(egui::Button::new("Continue without restoring").min_size(vec2(0.0, 28.0))).clicked();
            });
        });
        // Escape or a click outside counts as "Continue without restoring": the snapshot stays on disk
        if modal.should_close() {
            dismiss = true;
        }
        if recover {
            match project::load(&path) {
                Ok(project) => self.request_project_switch(project, None, true),
                Err(e) => self.status = format!("Could not recover project: {e}"),
            }
        } else if dismiss {
            self.recovery_candidate = None;
        }
    }

    fn export_window(&mut self, ctx: &egui::Context, rs: Option<&RenderState>) {
        self.poll_cover(ctx);
        let aspect = self.project.export.aspect;
        let just_opened = self.export_open && !self.export_was_open;
        self.export_was_open = self.export_open;
        if just_opened {
            self.export_msg.clear();
        }
        let stale = self.cover.as_ref().is_none_or(|(a, _)| *a != aspect);
        if self.export_open && self.cover_job.is_none() && (just_opened || stale)
            && let Some(rs) = rs {
                self.start_cover(aspect, rs);
            }
        let finished = self
            .job
            .as_ref()
            .and_then(|j| j.result.lock().unwrap().take());
        if let Some(r) = finished {
            self.export_msg = match r {
                Ok(w) if w.is_empty() => "Export finished.".into(),
                Ok(w) => format!("Export finished with warnings:\n{}", w.join("\n")),
                Err(e) if e.is::<export::Cancelled>() => "Export cancelled.".into(),
                Err(e) => format!("Export failed: {e:#}"),
            };
            self.job = None;
        }
        if !self.export_open && self.job.is_none() {
            return;
        }
        let mut cancel = false;
        let modal = egui::Modal::new(egui::Id::unique("export-dialog"))
            .frame(crate::theme::dialog_frame(ctx))
            .show(ctx, |ui| {
                let width = (ctx.content_rect().width() - 56.).clamp(320., 740.);
                ui.set_width(width);
                if let Some(job) = &self.job {
                    let done = job.progress.load(Ordering::Relaxed);
                    ui.add(
                        egui::ProgressBar::new(done as f32 / job.total as f32)
                            .text(format!("Frame {done} of {}", job.total)),
                    );
                    if ui.button("Cancel").clicked() {
                        job.cancel();
                    }
                    ctx.request_repaint_after(Duration::from_millis(100));
                    return;
                }
                let before = self.project.clone();
                if crate::theme::popup_header(ui, "Export", true) {
                    cancel = true;
                }
                ui.horizontal_top(|ui| {
                    let cover = self
                        .cover
                        .as_ref()
                        .filter(|(a, _)| *a == aspect)
                        .and_then(|(_, t)| t.clone());
                    let busy = self.cover_job.is_some();
                    if width >= 728. && ctx.content_rect().height() >= 380. {
                        ui.vertical(|ui| export_preview(ui, aspect, cover.as_ref(), busy));
                        ui.add_space(24.0);
                    }
                    ui.vertical(|ui| export_settings_controls(ui, &mut self.project.export));
                });
                let [w, h] = self.project.export.size();
                let fps = self.project.export.output_fps();
                let duration = f64::from(export::frame_count(&self.project)) / f64::from(fps);
                if self.project != before {
                    self.history.commit(before);
                }
                if !self.export_msg.is_empty() {
                    crate::theme::dialog_message(ui, &self.export_msg);
                }
                ui.separator();
                ui.horizontal(|ui| {
                    let summary = ui.label(format!("{w} × {h} | {fps} fps | {duration:.1} s"));
                    if self.project.export.format == Format::Gif {
                        summary.on_hover_text("GIF is capped at 720p, 30 fps and 30 s");
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        // primary action: foreground-coloured fill, as in the top bar
                        let (fill, text) =
                            (ui.visuals().strong_text_color(), ui.visuals().panel_fill);
                        let export =
                            egui::Button::new(egui::RichText::new("Export…").color(text).strong())
                                .fill(fill);
                        let export = ui
                            .add_enabled(self.snapshot_job.is_none(), export)
                            .on_disabled_hover_text("A PNG snapshot is being saved");
                        crate::theme::focus_ring(ui, export.rect, &export);
                        if export.clicked() {
                            self.start_export(rs);
                        }
                        let dismiss = if self.export_msg.starts_with("Export finished") { "Done" } else { "Cancel" };
                        if ui.button(dismiss).clicked() {
                            cancel = true;
                        }
                    });
                });
            });
        // A running render can only be stopped with its explicit Cancel button.
        self.export_open = self.job.is_some() || !(cancel || modal.should_close());
    }

    fn start_cover(&mut self, aspect: Aspect, rs: &RenderState) {
        let project = self.export_project();
        let dir = crate::tiles::cache_dir();
        let _ = std::fs::create_dir_all(&dir);
        let mode = self.tiles.mode();
        match export::start_snapshot(
            project,
            self.playhead,
            dir.join("export-cover.png"),
            rs.clone(),
            move || TileCache::with_mode(crate::tiles::cache_dir(), Box::new(|| {}), mode),
        ) {
            Ok(job) => self.cover_job = Some((aspect, job)),
            Err(_) => self.cover = Some((aspect, None)),
        }
    }

    fn poll_cover(&mut self, ctx: &egui::Context) {
        let Some((aspect, job)) = self.cover_job.as_ref() else {
            return;
        };
        let aspect = *aspect;
        let Some(result) = job.poll() else {
            ctx.request_repaint_after(Duration::from_millis(100));
            return;
        };
        self.cover_job = None;
        let texture = result
            .ok()
            .and_then(|out| image::open(out.path).ok())
            .map(|img| {
                let img = img.thumbnail(520, 520).to_rgba8();
                let size = [img.width() as usize, img.height() as usize];
                let color = egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
                ctx.load_texture("export-cover", color, egui::TextureOptions::LINEAR)
            });
        self.cover = Some((aspect, texture));
    }

    fn start_export(&mut self, rs: Option<&RenderState>) {
        if self.snapshot_job.is_some() || self.job.is_some() {
            return;
        }
        let Some(rs) = rs else {
            return self.export_msg = "Export needs the wgpu renderer.".into();
        };
        let format = self.project.export.format;
        let ext = format.extension();
        let Some(out) = rfd::FileDialog::new()
            .add_filter(ext.to_uppercase(), &[ext])
            .set_file_name(format!("Untitled.{ext}"))
            .save_file()
        else {
            return;
        };
        if !format.matches_path(&out) {
            self.export_msg = format!("Use a .{ext} filename for this export.");
            return;
        }
        self.export_msg.clear();
        // its own cache, so the export thread never touches the editor's
        let tiles = TileCache::with_mode(
            crate::tiles::cache_dir(),
            Box::new(|| {}),
            self.tiles.mode(),
        );
        self.job = Some(export::start(self.export_project(), out, rs.clone(), tiles));
    }

    /// The project as export sees it: with no stops, the current view becomes a stop so export matches the preview.
    fn export_project(&self) -> Project {
        let mut p = self.project.clone();
        if p.stops.is_empty() {
            p.stops.push(CameraStop {
                t: 0.0,
                hold: 0.0,
                ease: Ease::InOut,
                cam: self.cam,
                style: None,
                labels: None,
                dim: 0.0,
                transition: Default::default(),
                zoom_delay: 0.0,
                zoom_dur: None,
                camera_phase: None,
            });
        }
        p
    }

    fn snapshot(&mut self, rs: Option<&RenderState>) {
        if self.snapshot_job.is_some() || self.job.is_some() {
            self.status = "An export or snapshot is already running.".into();
            return;
        }
        let Some(rs) = rs else {
            self.status = "Snapshot needs the wgpu renderer".into();
            return;
        };
        let project = self.export_project();
        let time = self.playhead;
        let Some(out) = rfd::FileDialog::new()
            .add_filter("PNG", &["png"])
            .set_file_name("Snapshot.png")
            .save_file()
        else {
            return;
        };
        let mode = self.tiles.mode();
        match export::start_snapshot(project, time, out, rs.clone(), move || {
            TileCache::with_mode(crate::tiles::cache_dir(), Box::new(|| {}), mode)
        }) {
            Ok(job) => self.snapshot_job = Some(job),
            Err(error) => self.status = format!("Could not start snapshot: {error:#}"),
        }
    }

    fn snapshot_window(&mut self, ctx: &egui::Context) {
        let Some(job) = &self.snapshot_job else {
            return;
        };
        if let Some(result) = job.poll() {
            self.status = match result {
                Ok(output) if output.incomplete_tiles => format!(
                    "Saved {}. Some map tiles were missing or shown at lower resolution.",
                    output.path.display()
                ),
                Ok(output) => format!("Saved {}", output.path.display()),
                Err(error) if error.is::<export::Cancelled>() => "Snapshot cancelled.".into(),
                Err(error) => format!("Could not save snapshot: {error:#}"),
            };
            self.snapshot_job = None;
            return;
        }
        let mut open = true;
        let centre = self.popup_centre(ctx);
        crate::theme::popup(ctx, "PNG snapshot", centre, 280.0, &mut open, |ui| {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(if job.cancelling() {
                        "Cancelling…"
                    } else {
                        "Rendering frame…"
                    });
                    if ui
                        .add_enabled(!job.cancelling(), egui::Button::new("Cancel"))
                        .clicked()
                    {
                        job.cancel();
                    }
                });
            });
        if !open && !job.cancelling() {
            job.cancel();
        }
        ctx.request_repaint_after(Duration::from_millis(100));
    }

    /// One picker for video, images and audio; each lands where its own import puts it.
    fn import_map(&mut self, ctx: &egui::Context) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Map data", &crate::import::DATA_EXT)
            .pick_file()
        else {
            return;
        };
        match crate::import::selection::Dialog::start(path, ctx.clone()) {
            Ok(dialog) => self.map_import = Some(dialog),
            Err(error) => self.status = format!("Could not start map import: {error}"),
        }
    }

    fn map_import_window(&mut self, ctx: &egui::Context) {
        use crate::import::selection::{Action, Dialog};
        let Some(dialog) = &mut self.map_import else {
            return;
        };
        match dialog.show(ctx) {
            Action::None => {}
            Action::Cancel => self.map_import = None,
            Action::Import => {
                if let Some(Dialog::Ready(batch)) = self.map_import.take() {
                    self.commit_map_import(batch);
                }
            }
        }
    }

    fn commit_map_import(&mut self, batch: crate::import::selection::Batch) {
        let layers = match batch.into_layers(self.project.duration) {
            Ok(layers) => layers,
            Err(error) => {
                self.status = format!("Could not import: {error}");
                return;
            }
        };
        let before = self.project.clone();
        let first = self.project.layers.len();
        let (layers, names): (Vec<_>, Vec<_>) = layers.into_iter().unzip();
        self.status = format!("Imported {} layers", layers.len());
        self.project.layers.extend(layers);
        self.project.ensure_ids();
        for (meta, name) in self.project.meta[first..].iter_mut().zip(names) {
            meta.name = name;
        }
        self.history.commit(before);
        self.sel = Selection::Layer(self.project.layers.len() - 1);
    }

    fn add_media(&mut self) {
        let all: Vec<&str> = VIDEO_EXT
            .iter()
            .chain(&crate::import::IMAGE_EXT)
            .chain(&AUDIO_EXT)
            .copied()
            .collect();
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Media", &all)
            .add_filter("Video", &VIDEO_EXT)
            .add_filter("Image", &crate::import::IMAGE_EXT)
            .add_filter("Audio", &AUDIO_EXT)
            .pick_file()
        else {
            return;
        };
        self.add_media_file(path);
    }

    fn add_media_file(&mut self, path: std::path::PathBuf) {
        let ext = path
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        let is = |list: &[&str]| list.contains(&ext.as_str());
        if is(&VIDEO_EXT) {
            if self.video_import.is_some() {
                self.status = "A video is already importing.".into();
            } else {
                self.video_import = Some(crate::video::ImportJob::start(path));
                self.status = "Importing video…".into();
            }
        } else if is(&AUDIO_EXT) {
            self.add_audio_file(path);
        } else if is(&crate::import::IMAGE_EXT) {
            let rect = self.map_rect;
            let view = self.view(rect);
            match view
                .unproject((rect.size() / 2.0).into())
                .map(crate::geo::to_lonlat)
            {
                Some(ll) => self.add_overlay_file(&path, ll, visible_km(&view, rect) * 0.4),
                None => self.status = "Could not place the image on the map.".into(),
            }
        } else {
            self.status = format!("Unsupported file type: .{ext}");
        }
    }

    fn add_overlay_file(&mut self, file: &std::path::Path, ll: LonLat, width_km: f32) {
        match crate::import::import_overlay(file) {
            Ok((png, aspect)) => {
                let name = file
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let mut l = Layer::new_overlay(ll, png, aspect, name, width_km);
                self.tool_defaults.apply(&mut l);
                let (start, end) = new_span(self.playhead, self.span_limit(), 5.0);
                timeline::set_span(&mut l, start, end);
                self.add_layer(l);
            }
            Err(e) => self.status = format!("Could not add image: {e:#}"),
        }
    }

    fn add_audio(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("Audio", &AUDIO_EXT)
            .pick_file()
        {
            self.add_audio_file(path);
        }
    }

    fn add_audio_file(&mut self, path: std::path::PathBuf) {
        self.probe_audio(AudioProbe::Add(path));
    }

    /// Measure audio on a worker: ffmpeg on a slow network volume must not freeze the window.
    pub(crate) fn probe_audio(&mut self, probe: AudioProbe) {
        if self.audio_probe.is_some() {
            self.status = "Another audio file is still being read.".into();
            return;
        }
        let path = match &probe {
            AudioProbe::Add(path) | AudioProbe::Relink(_, _, path) => path.clone(),
        };
        self.status = "Reading audio…".into();
        let job = crate::map_services::Job::spawn(move || export::probe_audio(&path));
        self.audio_probe = Some((probe, job));
    }

    fn poll_template_load(&mut self, ctx: &egui::Context) {
        let Some(result) = self.template_load.as_ref().map(|job| job.poll()) else {
            return;
        };
        match result {
            None => ctx.request_repaint_after(std::time::Duration::from_millis(50)),
            Some(Ok(loaded)) => {
                self.template_load = None;
                self.template_library.merge(loaded);
            }
            Some(Err(error)) => {
                self.template_load = None;
                self.template_library.message = format!("{error:#}");
            }
        }
    }

    fn poll_audio_probe(&mut self, ctx: &egui::Context) {
        let Some((_, job)) = &self.audio_probe else {
            return;
        };
        let Some(result) = job.poll() else {
            ctx.request_repaint_after(Duration::from_millis(50));
            return;
        };
        let (probe, _) = self.audio_probe.take().unwrap();
        match (probe, result) {
            (AudioProbe::Add(path), result) => self.finish_add_audio(path, result),
            (AudioProbe::Relink(k, old, path), Ok(length)) => {
                let before = self.project.clone();
                let Some(c) = self.project.audio.get_mut(k).filter(|c| c.path == old) else {
                    return;
                };
                c.path = path;
                c.asset_ref = None;
                c.length = length;
                c.trim = c.trim.min(length);
                self.history.commit(before);
                self.status = format!("Relinked audio ({length:.1}s)");
            }
            (AudioProbe::Relink(..), Err(e)) => self.status = format!("Could not read audio: {e:#}"),
        }
    }

    fn finish_add_audio(&mut self, path: std::path::PathBuf, result: anyhow::Result<f32>) {
        match result {
            Ok(length) => {
                let before = self.project.clone();
                let track = self
                    .project
                    .free_track(self.playhead, self.playhead + length);
                self.project.audio.push(project::AudioClip {
                    asset_ref: None,
                    speed: 1.0,
                    path,
                    start: self.playhead,
                    volume: 1.0,
                    length,
                    name: String::new(),
                    trim: 0.0,
                    used: 0.0,
                    fade_in: 0.0,
                    fade_out: 0.0,
                    track,
                });
                self.history.commit(before);
                self.status = format!("Added audio ({length:.1}s)");
            }
            Err(e) => self.status = format!("Could not add audio: {e:#}"),
        }
    }

    fn add_library_sound(
        &mut self,
        sound: &crate::sound_library::Sound,
        cache: &std::path::Path,
    ) -> anyhow::Result<()> {
        let start = self.playhead;
        let track = self.project.free_track(start, start + sound.seconds());
        let clip = sound.clip(cache, start, track)?;
        let before = self.project.clone();
        self.project.audio.push(clip);
        self.sel = Selection::Audio(self.project.audio.len() - 1);
        self.history.commit(before);
        Ok(())
    }

    fn poll_person_matte(&mut self, ctx: &egui::Context) {
        let Some(job) = self.person_matte_job.as_ref() else {
            return;
        };
        if !job.is_finished() {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
            return;
        }
        let Some(result) = self
            .person_matte_job
            .take()
            .and_then(crate::person_matte::Job::finish)
        else {
            return;
        };
        match result {
            Ok(result) => {
                let before = self.project.clone();
                self.status = if result.apply(&mut self.project) {
                    if before != self.project {
                        self.history.commit(before);
                    }
                    "People mask applied.".into()
                } else {
                    "People mask discarded because the image or layer changed.".into()
                };
            }
            Err(error) => self.status = format!("People mask failed: {error:#}"),
        }
    }

    fn poll_video_people_matte(&mut self, ctx: &egui::Context) {
        let Some(job) = self.video_people_job.as_ref() else {
            return;
        };
        let stale = job.cancel_if_stale(&self.project);
        if job.pending() {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
            return;
        }
        let job = self.video_people_job.take().unwrap();
        let cancelled = job.cancelled();
        let before = self.project.clone();
        self.status = match job.finish(&mut self.project) {
            Ok(true) => {
                if before != self.project {
                    self.history.commit(before);
                }
                "Portable people masks prepared. Save the project to keep them.".into()
            }
            Ok(false) if stale => "Mask preparation stopped because the clip changed.".into(),
            Ok(false) if cancelled => "Preparing people masks cancelled.".into(),
            Ok(false) => "Prepared masks were discarded because the clip changed.".into(),
            Err(error) => format!("Could not prepare people masks: {error:#}"),
        };
    }

    fn sound_library_window(&mut self, ctx: &egui::Context) {
        use crate::sound_library::Action;
        let previewing = self.audio.auditioning();
        if previewing.is_some() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        match self.sound_library.show(ctx, previewing, self.canvas_rect) {
            Some(Action::Preview(sound)) => {
                self.playing = false;
                self.sound_library.error = (!self.audio.audition(sound))
                    .then(|| "No audio output device is available.".into());
                ctx.request_repaint_after(Duration::from_millis(100));
            }
            Some(Action::Stop) => self.audio.stop_audition(),
            Some(Action::Add(sound)) => {
                self.audio.stop_audition();
                self.sound_library.error = self
                    .add_library_sound(sound, &crate::sound_library::cache_dir())
                    .err()
                    .map(|error| format!("Could not add sound: {error:#}"));
            }
            Some(Action::Import) => {
                self.audio.stop_audition();
                self.add_audio();
            }
            None => {}
        }
    }

    fn tool_strip(&mut self, ui: &mut egui::Ui) {
        let size = RAIL_BUTTON;
        ui.spacing_mut().button_padding = vec2(5.0, 3.0);
        ui.spacing_mut().item_spacing = vec2(2.0, 2.0);
        let inactive = &mut ui.visuals_mut().widgets.inactive;
        inactive.bg_stroke = Stroke::NONE;
        inactive.weak_bg_fill = Color32::TRANSPARENT;
        ui.add_space(3.0);
        // one rail, ArcGIS Map Viewer style: Add, then the tools; Pan stays on its shortcut and Space
        self.add_menu(ui, size);
        self.tool_button(ui, size, Tool::Select, icon::CURSOR, "Select");
        let map = rail_button(ui, size, icon::MAP_TRIFOLD, "Map tools", self.map_tools.open);
        if crate::theme::tool_label(map, "Map tools", "Find and add map boundaries").clicked() {
            let open = !self.map_tools.open;
            self.close_drawers();
            self.map_tools.open = open;
        }
        self.tool_button(ui, size, Tool::Marker, icon::PIN, "Pin");
        self.tool_family(
            ui,
            size,
            "Line",
            icon::LINE_SEGMENT,
            &[
                (Tool::Route, icon::LINE_SEGMENTS, "Straight line"),
                (Tool::Curve, icon::PEN_NIB, "Curved line"),
                (Tool::Draw, icon::PENCIL_SIMPLE_LINE, "Freehand line"),
                (Tool::Arrow, icon::ARROW_UP_RIGHT, "Arrow"),
            ],
        );
        self.area_family(ui, size);
        self.tool_button(ui, size, Tool::Title, icon::TEXT, "Text");
        self.tool_button(ui, size, Tool::Callout, icon::CHAT_TEARDROP_TEXT, "Callout");
        self.tool_button(ui, size, Tool::TextFx, icon::TEXT_FX, "Template");
        self.tool_family(
            ui,
            size,
            "Image",
            icon::IMAGE,
            &[
                (Tool::Overlay, icon::IMAGE, "Overlay image"),
                (Tool::Popup, icon::OVERLAY, "Pop-up image"),
            ],
        );
        self.tool_button(ui, size, Tool::Amenity, icon::LEAF, "Icon library");
        self.tool_button(ui, size, Tool::Chart, icon::CHART_LINE_UP, "Chart");
        let audio = rail_button(ui, size, icon::WAVEFORM, "Audio", self.sound_library.open);
        if crate::theme::tool_label(audio, "Audio", "Audio").clicked() {
            self.toggle_audio_library();
        }
    }

    /// "Add": media, map data files, and the 3D model library.
    fn add_menu(&mut self, ui: &mut egui::Ui, size: Vec2) {
        let button = rail_button(ui, size, icon::PLUS_CIRCLE, "Add", false);
        flyout_mark(ui, button.rect);
        let button = crate::theme::tool_label(button, "Add", "Import media, map data or a 3D model");
        egui::Popup::menu(&button)
            .align(self.workspace_layout.flyout_align())
            .show(|ui| {
                ui.set_min_width(FLYOUT_WIDTH);
                if crate::theme::menu_item(ui, icon::IMPORT, "Media…", false)
                    .on_hover_text("Video, image or audio")
                    .clicked()
                {
                    ui.close();
                    self.add_media();
                }
                if crate::theme::menu_item(ui, icon::MAP_TRIFOLD, "Map file…", false)
                    .on_hover_text("Import GeoJSON, KML, KMZ, Shapefile, GPX or CSV")
                    .clicked()
                {
                    ui.close();
                    self.import_map(ui.ctx());
                }
                if crate::theme::menu_item(
                    ui,
                    icon::CUBE_TRANSPARENT,
                    "3D model",
                    self.model_library.open,
                )
                .clicked()
                {
                    ui.close();
                    let open = !self.model_library.open;
                    self.close_drawers();
                    self.model_library.open = open;
                }
            });
    }

    /// A tool button whose flyout picks one of `tools`; it shows the active one's icon.
    fn tool_family(
        &mut self,
        ui: &mut egui::Ui,
        size: Vec2,
        name: &str,
        glyph: &str,
        tools: &[(Tool, &'static str, &str)],
    ) {
        let lines = tools;
        let active = lines.iter().find(|(tool, _, _)| *tool == self.tool);
        let button = rail_button(ui, size, glyph, name, active.is_some());
        flyout_mark(ui, button.rect);
        button.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::Button, button.enabled(), active.is_some(), name)
        });
        let button = crate::theme::tool_hint(button, name);
        egui::Popup::menu(&button)
            .align(self.workspace_layout.flyout_align())
            .show(|ui| {
                ui.set_min_width(FLYOUT_WIDTH);
                for &(tool, glyph, label) in lines {
                    let on = self.tool == tool;
                    // Pop-up has its own painted icon; Overlay reuses the Images glyph below
                    let item = if tool == Tool::Popup {
                        crate::theme::painted_menu_item(ui, label, on, |p, c, col| {
                            crate::theme::paint_image_tool(
                                p,
                                c,
                                16.0 / 22.0,
                                tool == Tool::Popup,
                                col,
                            )
                        })
                    } else if tool == Tool::Overlay {
                        crate::theme::painted_menu_item(ui, label, on, |p, c, col| {
                            crate::theme::paint_glyph_fit(p, c, 16.0, glyph, col)
                        })
                    } else if tool == Tool::Draw {
                        crate::theme::painted_menu_item(ui, label, on, |p, c, col| {
                            crate::theme::paint_scribble(p, c, 16.0, col)
                        })
                    } else {
                        crate::theme::menu_item(ui, glyph, label, on)
                    };
                    if item.clicked() {
                        self.set_tool(tool);
                        ui.close();
                    }
                }
            });
    }

    fn tool_button(
        &mut self,
        ui: &mut egui::Ui,
        size: egui::Vec2,
        t: Tool,
        icon: &str,
        name: &str,
    ) {
        let selected = self.tool == t;
        let button = rail_button(ui, size, icon, name, selected);
        button.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::Button, button.enabled(), selected, name)
        });
        if button.has_focus() {
            button.show_tooltip_text(name);
        }
        if button.on_hover_text(name).clicked() {
            // drawer tools toggle: a second click closes their gallery
            let drawer_open = match t {
                Tool::TextFx | Tool::Chart => selected,
                Tool::Amenity => selected && !self.amenity_drawer_hidden,
                Tool::Callout => selected && self.callout_preset.is_none(),
                _ => false,
            };
            self.set_tool(if drawer_open { Tool::Select } else { t });
        }
    }

    fn area_family(&mut self, ui: &mut egui::Ui, size: egui::Vec2) {
        let name = "Area";
        let selected = matches!(self.tool, Tool::Region(_));
        let area = rail_button(ui, size, icon::POLYGON, name, selected);
        area.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::Button, area.enabled(), selected, name)
        });
        let area = crate::theme::tool_hint(area, name);
        flyout_mark(ui, area.rect);
        egui::Popup::menu(&area)
            .align(self.workspace_layout.flyout_align())
            .show(|ui| {
                ui.set_min_width(FLYOUT_WIDTH);
                let height = (ui.ctx().content_rect().height() - 20.).max(40.);
                // show the whole menu when it fits; scroll only on short windows
                egui::ScrollArea::vertical()
                    .max_height(height)
                    .min_scrolled_height(height)
                    .show(ui, |ui| self.area_menu(ui));
            });
    }

    fn area_menu(&mut self, ui: &mut egui::Ui) {
        // one shape per row, styled like the other flyouts
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            for s in SHAPES {
                let name = shape_name(s);
                let icon_id = egui::IdSalt::new("area-shape-icon");
                let button =
                    egui::Button::new((egui::Atom::custom(icon_id, Vec2::splat(16.0)), name))
                        .selected(self.tool == Tool::Region(s))
                        .atom_ui(ui);
                let icon_rect = button.rect(icon_id);
                let b = crate::theme::tool_label(button.response, name, name);
                let color = ui
                    .style()
                    .interact_selectable(&b, self.tool == Tool::Region(s))
                    .fg_stroke
                    .color;
                if let Some(rect) = icon_rect {
                    shape_icon(ui.painter(), rect, s, color);
                }
                if b.clicked() {
                    self.last_shape = s;
                    self.set_tool(Tool::Region(s));
                    ui.close();
                }
            }
        });
    }

    pub(crate) fn map_style_choices(
        &self,
        ctx: &egui::Context,
        current: project::MapStyle,
    ) -> (project::MapStyle, Vec<crate::inspector::MapStyleChoice>) {
        if self.tiles.mode() != crate::tiles::Mode::Bundled {
            let choices = project::MapStyle::PICKER
                .into_iter()
                .zip(self.thumbs.iter().map(|texture| Some(texture.id())))
                .collect();
            return (current, choices);
        }

        use crate::regional_atlas::{STYLES, effective_style, thumbnail_tile};
        let mut atlas_thumbs = self.atlas_thumbs.borrow_mut();
        // Satellite and Streets lead the grid; they stream when online
        let online = [project::MapStyle::Satellite, project::MapStyle::Streets]
            .map(|style| {
                let index = project::MapStyle::PICKER.iter().position(|s| *s == style);
                (style, index.map(|i| self.thumbs[i].id()))
            });
        let choices = online
            .into_iter()
            .chain(STYLES
            .into_iter()
            .zip(atlas_thumbs.iter_mut())
            .filter(|(style, _)| project::MapStyle::PICKER.contains(style))
            .map(|(style, thumbnail)| {
                if thumbnail.is_none()
                    && let crate::tiles::TileState::Ready(image) =
                        self.tiles.get(thumbnail_tile(style))
                {
                    let mut image = (*image).clone();
                    if let Some(palette) = style.palette() {
                        crate::map_palette::apply(&mut image, palette);
                    }
                    *thumbnail = Some(ctx.load_texture(
                        format!("Atlas {}", style.label()),
                        image,
                        egui::TextureOptions::LINEAR,
                    ));
                }
                (style, thumbnail.as_ref().map(TextureHandle::id))
            }))
            .collect();
        (effective_style(current), choices)
    }

    /// Floating dialog: base map, place names, motion blur, globe.
    /// Centre of the map area, or of the window before the canvas has been laid out.
    fn popup_centre(&self, ctx: &egui::Context) -> Pos2 {
        if self.canvas_rect.is_positive() {
            self.canvas_rect.center()
        } else {
            ctx.content_rect().center()
        }
    }

    fn map_settings_window(&mut self, ctx: &egui::Context) {
        if !self.map_settings {
            return;
        }
        let before = self.project.clone();
        let (active_style, styles) = self.map_style_choices(ctx, self.project.style);
        let mut open = true;
        let centre = self.popup_centre(ctx);
        // four 96-pt style buttons (76-pt preview + padding) with 8-pt gaps
        crate::theme::popup(ctx, "Map settings", centre, 408.0, &mut open, |ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                crate::background::inspector(ui, &mut self.project.background);
                ui.separator();
                egui::Grid::new("map_styles")
                    .num_columns(4)
                    .spacing(vec2(8.0, 2.0))
                    .show(ui, |ui| {
                        for (index, &(style, thumb)) in styles.iter().enumerate() {
                            ui.vertical(|ui| {
                                if crate::inspector::map_thumbnail_button(
                                    ui,
                                    style,
                                    thumb,
                                    active_style == style,
                                    vec2(76., 50.),
                                )
                                .clicked()
                                {
                                    self.project.style = style;
                                    self.remember_style(style);
                                }
                                let text = egui::RichText::new(style.label()).small();
                                ui.label(if active_style == style {
                                    text.strong()
                                } else {
                                    text.weak()
                                });
                            });
                            if index % 4 == 3 {
                                ui.end_row();
                            }
                        }
                    });
                ui.separator();
                let mode = self.tiles.mode();
                let draws_atlas = crate::scene::draws_atlas(&self.project, mode, active_style);
                let row = |ui: &mut egui::Ui, name: &str| {
                    ui.allocate_ui_with_layout(
                        vec2(76.0, 22.0),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| ui.label(egui::RichText::new(name).weak()),
                    )
                    .inner
                };
                ui.label(egui::RichText::new("Show on map").strong());
                egui::Grid::new("map_features")
                    .num_columns(2)
                    .spacing(vec2(8.0, 8.0))
                    .show(ui, |ui| {
                        row(ui, "Labels");
                        crate::inspector::labels_picker(ui, &mut self.project.labels);
                        ui.end_row();
                        if (draws_atlas || active_style.labels_url().is_none()) && self.project.labels {
                            use project::{AtlasLabelSize, AtlasLabels};
                            row(ui, "Language");
                            crate::inspector::chips(
                                ui,
                                &mut self.project.atlas_labels,
                                &[
                                    (AtlasLabels::English, "English"),
                                    (AtlasLabels::Local, "Local"),
                                    (AtlasLabels::Bilingual, "Both"),
                                ],
                            );
                            ui.end_row();
                            row(ui, "Label size");
                            crate::inspector::chips(
                                ui,
                                &mut self.project.atlas_label_size,
                                &[
                                    (AtlasLabelSize::Small, "Small"),
                                    (AtlasLabelSize::Medium, "Medium"),
                                    (AtlasLabelSize::Large, "Large"),
                                ],
                            );
                            ui.end_row();
                        }
                        let visibility = [(true, "Show"), (false, "Hide")];
                        if active_style == project::MapStyle::Satellite {
                            for (label, value) in [
                                ("Country borders", &mut self.project.satellite_countries),
                                ("State/province borders", &mut self.project.satellite_states),
                                ("Roads", &mut self.project.satellite_roads),
                            ] {
                                row(ui, label);
                                crate::inspector::chips(ui, value, &visibility);
                                ui.end_row();
                            }
                        } else {
                            row(ui, "Country borders");
                            crate::inspector::chips(ui, &mut self.project.map_borders, &visibility);
                            ui.end_row();
                        }
                        if crate::regional_atlas::has_roads(active_style) {
                            row(ui, "Roads");
                            crate::inspector::chips(ui, &mut self.project.map_roads, &visibility);
                            ui.end_row();
                        }
                        row(ui, "Globe").on_hover_text("Show a globe when zoomed far out");
                        crate::inspector::chips(
                            ui,
                            &mut self.project.globe,
                            &[(false, "Off"), (true, "On")],
                        );
                        ui.end_row();
                    });
            });
        if !open {
            self.map_settings = false;
        }
        if self.project != before {
            self.history.commit(before);
        }
    }

    fn center(&mut self, ui: &mut egui::Ui) {
        let now = ui.input(|i| i.time);
        // the camera follows the timeline whenever the playhead or the stops change; free navigation otherwise
        if self.playing || self.playhead != self.synced.0 || self.project.stops != self.synced.1 {
            self.cam = camera_at(&self.project.stops, self.playhead, self.cam);
            self.synced = (self.playhead, self.project.stops.clone());
        }
        if let Some((a, b, t0)) = self.pitch_anim {
            let f = ((now - t0) / 0.4).min(1.0) as f32;
            self.cam.pitch = a + (b - a) * ease(Ease::InOut, f);
            if f >= 1.0 {
                self.pitch_anim = None;
            }
            ui.ctx().request_repaint();
        }
        let avail = ui.available_rect_before_wrap();
        let rect = letterbox(
            Rect::from_min_max(avail.min, pos2(avail.max.x, avail.max.y - 52.0)),
            self.project.export.aspect,
        );
        self.map_rect = rect;
        self.canvas_rect = Rect::from_min_max(avail.min, pos2(avail.max.x, avail.max.y - 52.0));
        let resp = ui.allocate_rect(rect, Sense::click_and_drag());
        self.map_input(ui, &resp, rect);
        self.tex.editing_title = self
            .title_edit
            .as_ref()
            .and_then(|edit| edit.target_index(&self.project));
        let painter = ui.painter_at(rect);
        let wanted = if self.playing {
            scene::paint_playback(
                &painter,
                rect,
                &self.project,
                self.playhead,
                self.cam,
                &self.tiles,
                &mut self.tex,
            )
        } else {
            scene::paint(
                &painter,
                rect,
                &self.project,
                self.playhead,
                Some(self.cam),
                &self.tiles,
                &mut self.tex,
            )
        };
        if self.tiles.has_incomplete(&wanted) {
            // An idle editor must wake up to retry even if the camera never moves.
            ui.ctx().request_repaint_after(crate::tiles::RETRY_AFTER);
        }
        self.paint_edit(&painter, rect, ui.input(|i| i.pointer.latest_pos()));
        self.canvas_text_editor(ui, rect);

        // map overlay buttons: editor only, never exported
        let bar = Rect::from_min_max(
            pos2((rect.max.x - 230.0).max(rect.min.x + 8.0), rect.min.y + 8.0),
            pos2(rect.max.x - 8.0, rect.min.y + 36.0),
        );
        ui.scope_builder(
            UiBuilder::new()
                .max_rect(bar)
                .layout(Layout::right_to_left(Align::Center)),
            |ui| {
                crate::theme::group_wrap(ui, |ui| {
                    if icon_button(ui, icon::COMPASS, "North up, no tilt").clicked() {
                        (self.cam.bearing, self.cam.pitch, self.pitch_anim) = (0.0, 0.0, None);
                    }
                    let flat = self.cam.pitch < 1.0;
                    if icon_toggle(
                        ui,
                        !flat,
                        icon::CUBE,
                        if flat {
                            "Tilt to 3D"
                        } else {
                            "Back to flat 2D"
                        },
                    )
                    .clicked()
                    {
                        self.pitch_anim =
                            Some((self.cam.pitch, if flat { 45.0 } else { 0.0 }, now));
                    }
                    if icon_button(ui, icon::MAP_TRIFOLD, "Map").clicked() {
                        self.map_settings = true;
                    }
                    for (icon, label, step) in [
                        (icon::PLUS, "Zoom map in", 1.0),
                        (icon::MINUS, "Zoom map out", -1.0),
                    ] {
                        if icon_button(ui, icon, label).clicked() {
                            self.zoom_map_at(rect, rect.center(), step);
                            ui.ctx().request_repaint();
                        }
                    }
                });
            },
        );

        let row = Rect::from_min_max(
            pos2(rect.min.x, rect.max.y + 6.0),
            pos2(avail.max.x, avail.max.y),
        );
        // time label left, status right, play centred on the preview (not the whole canvas row)
        ui.scope_builder(UiBuilder::new().max_rect(row), |ui| {
            ui.monospace(format!(
                "{:.1} / {:.1}s",
                self.playhead, self.project.duration
            ));
        });
        let play =
            Rect::from_center_size(pos2(rect.center().x, row.min.y + 16.0), vec2(36.0, 31.0));
        ui.scope_builder(
            UiBuilder::new()
                .max_rect(play)
                .layout(egui::Layout::centered_and_justified(
                    egui::Direction::TopDown,
                )),
            |ui| {
                let (i, tip) = if self.playing {
                    (icon::PAUSE, "Pause")
                } else {
                    (icon::PLAY, "Play")
                };
                if icon_button(ui, i, &self.shortcuts.tip(ui.ctx(), Shortcut::Play, tip)).clicked()
                {
                    self.toggle_play();
                }
            },
        );
    }

    fn begin_canvas_text(&mut self, index: usize, point: Pos2, rect: Rect) -> bool {
        if let Some(layer @ Layer::Title { .. }) = self.project.layers.get(index)
            && !self.project.locked(index)
            && !self.project.hidden(index)
            && self.project.meta(index).model_attachment.is_none()
            && crate::map_text::active(&self.project, index).is_none()
        {
            let draft = layer.clone();
            let id = self.project.meta_mut(index).id;
            self.title_edit = Some(crate::canvas_text::TitleEdit::new(
                Some(id),
                draft,
                Some(point),
            ));
            self.sel = Selection::Layer(index);
            self.playing = false;
            self.drag = None;
            return true;
        }

        let Some(edit) = crate::canvas_text::Edit::new(&mut self.project, index, point, rect)
        else {
            return false;
        };
        self.sel = Selection::Layer(index);
        self.playing = false;
        self.drag = None;
        self.canvas_text = Some(edit);
        true
    }

    fn canvas_text_editor(&mut self, ui: &egui::Ui, rect: Rect) {
        if let Some(mut edit) = self.title_edit.take() {
            let view = self.view(rect);
            let pose = if let Some(index) = edit.target_index(&self.project) {
                crate::tracking::render_text(&self.project, index, self.playhead, &view, rect)
            } else if edit.target.is_none() {
                Some(edit.draft.clone())
            } else {
                None
            };
            if let Some(pose) = pose {
                match edit.show(ui, rect, &view, &pose) {
                    crate::canvas_text::Action::KeepEditing => self.title_edit = Some(edit),
                    crate::canvas_text::Action::Apply => {
                        self.title_edit = Some(edit);
                        self.finish_title_edit();
                    }
                    crate::canvas_text::Action::Cancel => {}
                }
            }
            return;
        }

        use crate::canvas_text::Action;
        let Some(mut edit) = self.canvas_text.take() else {
            return;
        };
        if !edit
            .index(&self.project)
            .is_some_and(|index| self.sel == Selection::Layer(index))
        {
            return;
        }
        match edit.show(ui, rect) {
            Action::KeepEditing => self.canvas_text = Some(edit),
            Action::Cancel => {}
            Action::Apply => {
                let before = self.project.clone();
                if edit.apply(&mut self.project) {
                    self.history.commit(before);
                }
            }
        }
    }

    fn start_title(&mut self, point: Pos2, width: f32, rect: Rect) {
        let pos = (point - rect.min) / rect.size();
        let mut layer = Layer::new_title(String::new(), [pos.x, pos.y], width);
        self.tool_defaults.apply(&mut layer);
        if let Layer::Title {
            origin_top_left,
            align,
            ..
        } = &mut layer
        {
            *origin_top_left = true;
            *align = project::TextAlign::Left;
        }
        scene::pin_title(&mut layer, &self.view(rect), rect.size(), true);
        let (start, end) = new_span(self.playhead, self.span_limit(), 4.0);
        timeline::set_span(&mut layer, start, end);
        self.set_tool(Tool::Select);
        self.sel = Selection::None;
        self.playing = false;
        self.title_edit = Some(crate::canvas_text::TitleEdit::new(None, layer, None));
    }

    fn finish_title_edit(&mut self) {
        let Some(edit) = self.title_edit.take() else {
            return;
        };
        if let Some(index) = edit.target_index(&self.project) {
            let Layer::Title { text: draft, .. } = edit.draft else {
                return;
            };
            if matches!(&self.project.layers[index], Layer::Title { text, .. } if *text != draft) {
                let before = self.project.clone();
                if let Layer::Title { text, .. } = &mut self.project.layers[index] {
                    *text = draft;
                }
                self.history.commit(before);
            }
        } else if edit.target.is_none()
            && matches!(&edit.draft, Layer::Title { text, .. } if !text.trim().is_empty())
        {
            self.add_layer(edit.draft);
        }
    }

    fn finish_title_on_outside_press(&mut self, ctx: &egui::Context) {
        if let Some(bounds) = self.title_edit.as_ref().and_then(|edit| edit.hit_rect)
            && ctx.input(|input| {
                input.pointer.button_pressed(egui::PointerButton::Primary)
                    && input
                        .pointer
                        .press_origin()
                        .is_some_and(|point| !bounds.contains(point))
            })
        {
            self.finish_title_edit();
        }
    }

    // ------------------------------------------------------------ map input

    pub(crate) fn begin_surface_pick(&mut self, index: usize) {
        if self.project.locked(index) {
            return;
        }
        self.set_tool(Tool::Select);
        self.map_tools.cancel_pick();
        self.surface_pick = Some(self.project.meta(index).id);
        self.playing = false;
        self.status = "Click a face on the parent model. Escape cancels.".into();
    }

    pub(crate) fn mount_at(
        &mut self,
        index: usize,
        rect: Rect,
        target: crate::model_attachment::SurfacePick,
        ppp: f32,
    ) -> anyhow::Result<()> {
        use crate::model_attachment::{Mount, Source};
        anyhow::ensure!(!self.project.locked(index), "Unlock this attachment first");
        let anchor = crate::model_attachment::pick_surface(
            self,
            index,
            rect,
            ppp,
            target,
            &self.tex.models,
        )?;
        if let Some(binding) = &mut self.project.meta_mut(index).model_attachment
            && let Source::Model { mount, .. } = &mut binding.source
        {
            *mount = Mount::Surface(anchor);
        }
        Ok(())
    }

    fn surface_pick_input(&mut self, ui: &egui::Ui, resp: &egui::Response, rect: Rect) -> bool {
        if let Some(owner) = self.surface_pick {
            if let Selection::Layer(index) = self.sel
                && self.project.meta.get(index).is_some_and(|m| {
                    m.id == owner
                        && !m.locked
                        && matches!(
                            m.model_attachment.as_ref().map(|a| &a.source),
                            Some(crate::model_attachment::Source::Model { .. })
                        )
                })
            {
                if resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
                }
                if resp.clicked()
                    && let Some(point) = resp.interact_pointer_pos()
                {
                    let before = self.project.clone();
                    match self.mount_at(
                        index,
                        rect,
                        crate::model_attachment::SurfacePick::VisibleAt(point),
                        ui.ctx().pixels_per_point(),
                    ) {
                        Ok(()) => {
                            if self.project != before {
                                self.history.commit(before);
                            }
                            self.surface_pick = None;
                            self.status = "Attachment placed on model surface.".into();
                        }
                        Err(error) => {
                            self.status = format!("{error}. Click again or press Escape.")
                        }
                    }
                }
                return true;
            }
            self.surface_pick = None;
            self.status = "Surface selection cancelled.".into();
        }
        false
    }

    fn map_input(&mut self, ui: &egui::Ui, resp: &egui::Response, rect: Rect) {
        // Navigate the visible canvas independently of the selected layer's editing mode.
        if ui.is_enabled()
            && ui.rect_contains_pointer(rect)
            && let Some(point) =
                ui.input(|i| i.pointer.hover_pos().filter(|_| !i.pointer.any_down()))
        {
            let dz = ui
                .input(|i| i.smooth_scroll_delta.y as f64 / 200.0 + (i.zoom_delta() as f64).log2());
            if dz.is_finite() && dz != 0.0 {
                self.zoom_map_at(rect, point, dz);
            }
        }
        if self.canvas_text.is_some() || self.title_edit.is_some() {
            return;
        }
        let view = self.view(rect);
        let local = |p: Pos2| p - rect.min.to_vec2();
        let ll_at = |p: Pos2| view.unproject(local(p).into()).map(to_lonlat);
        let typing = ui.ctx().egui_wants_keyboard_input();
        if self.surface_region_input(ui, resp, rect) {
            return;
        }
        if self.surface_pick_input(ui, resp, rect) {
            return;
        }
        if let Some(target) = self.anchor_fix {
            let primary = egui::PointerButton::Primary;
            if (resp.clicked_by(primary) || resp.drag_stopped_by(primary))
                && let Some(point) = ui
                    .input(|input| input.pointer.latest_pos())
                    .filter(|point| rect.contains(*point))
                && let Some(index) = self.project.meta.iter().position(|meta| meta.id == target)
            {
                let before = self.project.clone();
                if crate::tracking::fix_anchor(
                    &mut self.project,
                    index,
                    self.playhead,
                    &view,
                    rect,
                    point,
                )
                .is_some()
                {
                    self.history.commit(before);
                    self.anchor_fix = None;
                    self.status = "Anchor correction saved.".into();
                } else {
                    self.status = "Choose a point on the active footage.".into();
                }
            }
            return;
        }
        if self.footage_draw.is_some() {
            self.footage_pen_input(ui, resp, &view, rect);
            return;
        }

        if resp.double_clicked()
            && matches!(self.tool, Tool::Pan | Tool::Select)
            && let Selection::Layer(index) = self.sel
            && let Some(p) = ui.input(|i| i.pointer.latest_pos())
            && let Some(crate::model_path_edit::Grip::Anchor(vertex)) =
                crate::model_path_edit::at(&self.project, index, self.playhead, &view, rect, p)
        {
            let before = self.project.clone();
            if crate::model_path_edit::edit(
                &mut self.project,
                index,
                self.playhead,
                crate::model_path_edit::Edit::Delete(vertex),
            ) {
                self.history.commit(before);
            }
            self.drag = None;
            return;
        }
        if resp.clicked()
            && matches!(self.tool, Tool::Pan | Tool::Select)
            && let Some(p) = ui.input(|i| i.pointer.latest_pos())
            && self.model_path_grip(&view, rect, p).is_some()
        {
            self.drag = None;
            return;
        }
        if resp.double_clicked()
            && matches!(self.tool, Tool::Pan | Tool::Select)
            && let Some(p) = ui.input(|i| i.pointer.latest_pos())
            && let Some(Handle::Vertex(vertex)) = self.route_handle_at(&view, rect, p)
            && let Selection::Layer(index) = self.sel
        {
            let before = self.project.clone();
            if crate::frame_route::edit(
                &mut self.project,
                index,
                self.playhead,
                &view,
                rect,
                crate::frame_route::Edit::Delete(vertex),
            ) {
                self.history.commit(before);
            }
            self.drag = None;
            return;
        }
        if resp.double_clicked()
            && matches!(self.tool, Tool::Pan | Tool::Select)
            && let Some(p) = ui.input(|i| i.pointer.latest_pos())
            && let Some(Handle::Vertex(vertex)) = self.footage_handle_at(ui.ctx(), &view, rect, p)
            && let Selection::Layer(index) = self.sel
        {
            let before = self.project.clone();
            if !crate::footage_region::editing_frame(ui.ctx(), &self.project, index)
                && crate::footage_region::remove_vertex(
                    &mut self.project,
                    index,
                    self.region_ring,
                    vertex,
                )
            {
                self.history.commit(before);
            }
            self.drag = None;
            return;
        }
        self.sync_point_edit();
        if self.tool == Tool::Select
            && !self.map_tools.wants_pick()
            && resp.double_clicked_by(egui::PointerButton::Primary)
            && let Some(point) = resp.interact_pointer_pos()
            && self.double_click_shape(&view, rect, point)
        {
            return;
        }
        if self.tool == Tool::Select
            && !self.map_tools.wants_pick()
            && resp.double_clicked_by(egui::PointerButton::Primary)
            && let Some(point) = resp.interact_pointer_pos()
            && self.handle_at(&view, rect, point).is_none()
        {
            let index = match popup_hit(&self.tex.popup_hits, point) {
                Some(PopupHit::Card(index)) => Some(index),
                Some(PopupHit::Pin(_)) => None,
                None => self.pick(&view, rect, point),
            };
            if let Some(index) = index
                && self.begin_canvas_text(index, point, rect)
            {
                return;
            }
        }
        let (shift, space, origin, pos) = ui.input(|i| {
            (
                i.modifiers.shift,
                i.key_down(Key::Space) && !typing && !self.shortcuts.capturing(),
                i.pointer.press_origin(),
                i.pointer.latest_pos(),
            )
        });

        if resp.drag_started()
            && let Some(o) = origin
        {
            self.drag = Some(if shift {
                Drag::Orbit
            } else if space || self.map_tools.wants_pick() {
                Drag::Pan
            } else {
                match self.tool {
                    Tool::Pan | Tool::Select if self.model_path_grip(&view, rect, o).is_some() => {
                        self.start_model_path_drag(&view, rect, o)
                            .unwrap_or(Drag::Pan)
                    }
                    Tool::Pan | Tool::Select
                        if let Some(drag) = self.start_warp_drag(ui.painter(), &view, rect, o) =>
                    {
                        self.playing = false;
                        drag
                    }
                    Tool::Pan | Tool::Select
                        if let Some((layer, ends)) = self.arrow_handles(&view, rect)
                            && let Some((endpoint, position)) = ends
                                .into_iter()
                                .enumerate()
                                .min_by(|(_, a), (_, b)| {
                                    a.distance_sq(o).total_cmp(&b.distance_sq(o))
                                })
                                .filter(|(_, p)| rect.contains(*p) && p.distance(o) <= HIT) =>
                    {
                        self.playing = false;
                        Drag::ArrowEnd {
                            layer,
                            endpoint,
                            time: self.playhead,
                            offset: o - position,
                            before: self.project.clone(),
                        }
                    }
                    Tool::Pan | Tool::Select if self.route_handle_at(&view, rect, o).is_some() => {
                        self.start_route_drag(&view, rect, o).unwrap_or(Drag::Pan)
                    }
                    Tool::Pan | Tool::Select
                        if self.footage_handle_at(ui.ctx(), &view, rect, o).is_some() =>
                    {
                        self.start_footage_drag(ui.ctx(), &view, rect, o)
                            .unwrap_or(Drag::Pan)
                    }
                    Tool::Pan | Tool::Select if self.mask_handle_at(&view, rect, o).is_some() => {
                        self.start_mask_drag(&view, rect, o).unwrap_or(Drag::Pan)
                    }
                    Tool::Pan | Tool::Select
                        if let Some(drag) = self.start_object_transform(&view, rect, o) =>
                    {
                        self.playing = false;
                        drag
                    }
                    Tool::Pan | Tool::Select
                        if let Some((idx, back)) =
                            self.curve_knobs(&view, rect).iter().find_map(|(k, f, b)| {
                                if f.distance(o) <= HIT {
                                    Some((*k, false))
                                } else if b.distance(o) <= HIT {
                                    Some((*k, true))
                                } else {
                                    None
                                }
                            }) =>
                    {
                        Drag::Handle {
                            idx,
                            back,
                            before: self.project.clone(),
                        }
                    }
                    Tool::Select if self.grabs_callout_box(&view, rect, o) => {
                        let Selection::Layer(idx) = self.sel else {
                            unreachable!()
                        };
                        let alignment = self.begin_alignment(idx, &view, rect, true);
                        self.playing = false;
                        Drag::Offset {
                            idx,
                            before: self.project.clone(),
                            alignment,
                        }
                    }
                    Tool::Select if self.grabs_selected(&view, rect, o) => {
                        let Selection::Layer(idx) = self.sel else {
                            unreachable!()
                        };
                        if matches!(
                            self.project.layers[idx],
                            Layer::Title { anchor: None, .. } | Layer::Overlay { .. }
                        ) {
                            self.playing = false;
                        }
                        let alignment = self.begin_alignment(idx, &view, rect, false);
                        Drag::Move {
                            idx,
                            before: self.project.clone(),
                            alignment,
                        }
                    }
                    Tool::Pan | Tool::Select => match self.handle_at(&view, rect, o) {
                        Some(Handle::Vertex(k)) => {
                            self.point_sel = None;
                            Drag::Vertex {
                                idx: k,
                                before: self.project.clone(),
                            }
                        }
                        Some(Handle::Mid(k)) => match ll_at(o) {
                            Some(ll) => {
                                self.point_sel = None;
                                let before = self.project.clone();
                                if let Some((pts, ..)) = self.editable() {
                                    pts.insert(k + 1, ll);
                                }
                                if let Some(c) = self.selected_curve() {
                                    c.insert(k + 1, [0.0, 0.0]);
                                }
                                Drag::Vertex { idx: k + 1, before }
                            }
                            None => Drag::Pan,
                        },
                        // in point edit a drag selects points; Space still pans
                        None if self.tool == Tool::Select && self.point_editing().is_some() => {
                            Drag::PointBox(local(o))
                        }
                        None if self.tool == Tool::Select && self.shape_hit(&view, rect, o) => {
                            match view.unproject(local(o).into()) {
                                Some(last) => Drag::Area {
                                    before: self.project.clone(),
                                    last,
                                },
                                None => Drag::Pan,
                            }
                        }
                        None => Drag::Pan,
                    },
                    Tool::Region(Shape::Rectangle | Shape::Square | Shape::Circle) => {
                        Drag::Shape(local(o))
                    }
                    Tool::Region(Shape::Freehand) | Tool::Draw => Drag::Free(vec![local(o)]),
                    Tool::Region(Shape::Pen) | Tool::Curve => Drag::Pen(local(o)),
                    Tool::Region(Shape::Polygon) => Drag::Shape(local(o)), // polygons are clicked; the drag makes nothing
                    Tool::Title | Tool::Chart | Tool::Arrow => Drag::Shape(local(o)),
                    _ => Drag::Pan,
                }
            });
        }

        if resp.dragged()
            && let Some(p) = pos
        {
            if matches!(self.drag, Some(Drag::Geometry { .. })) {
                let mods = ui.input(|i| i.modifiers);
                self.update_geometry_drag(&view, rect, p, mods);
            }
            if let Some(Drag::Area { last, .. }) = self.drag
                && let Some(now) = view.unproject(local(p).into())
            {
                self.move_selected_shape([now[0] - last[0], now[1] - last[1]]);
                if let Some(Drag::Area { last, .. }) = &mut self.drag {
                    *last = now;
                }
            }
            let d = match (&mut self.drag, resp.total_drag_delta()) {
                (
                    Some(
                        Drag::Move {
                            alignment: Some(guide),
                            ..
                        }
                        | Drag::Offset {
                            alignment: Some(guide),
                            ..
                        },
                    ),
                    Some(raw),
                ) => guide.delta(raw),
                _ => resp.drag_delta(),
            };
            match &mut self.drag {
                Some(Drag::ModelPath { owner, grip, .. }) => {
                    if let Some(index) = self.project.meta.iter().position(|m| m.id == *owner)
                        && let Some(point) = ll_at(p).and_then(|ll| {
                            crate::model_path_edit::authored_point(
                                &self.project,
                                index,
                                self.playhead,
                                &view,
                                ll,
                            )
                        })
                    {
                        let edit = match *grip {
                            crate::model_path_edit::Grip::Anchor(i) => {
                                crate::model_path_edit::Edit::Move(i, point)
                            }
                            crate::model_path_edit::Grip::Tangent { index, back } => {
                                crate::model_path_edit::Edit::Tangent(index, back, point)
                            }
                            crate::model_path_edit::Grip::Midpoint(_) => return,
                        };
                        crate::model_path_edit::edit(&mut self.project, index, self.playhead, edit);
                    }
                }
                Some(Drag::Pan) => {
                    self.space.panned |= self.space.down;
                    if let (Some(a), Some(b)) = (
                        view.unproject(local(p - d).into()),
                        view.unproject(local(p).into()),
                    ) {
                        shift_center(&mut self.cam, [a[0] - b[0], a[1] - b[1]]);
                    }
                }
                Some(Drag::Orbit) => {
                    // MapLibre rates and directions: drag right turns like Shift+→, drag up tilts
                    self.cam.bearing = (self.cam.bearing + d.x * 0.8).rem_euclid(360.0);
                    self.cam.pitch = (self.cam.pitch - d.y * 0.5).clamp(0.0, 60.0);
                }
                Some(Drag::Resize {
                    idx,
                    anchor,
                    diagonal,
                    grab_offset,
                    value,
                    before,
                }) if matches!(self.project.layers.get(*idx), Some(Layer::Overlay { .. })) => {
                    if let Some(layer @ Layer::Overlay { .. }) = self.project.layers.get_mut(*idx) {
                        let mut tracks = self
                            .project
                            .meta
                            .get(*idx)
                            .map_or_else(Default::default, |m| m.media_motion.clone());
                        let factor = (p + *grab_offset - *anchor).dot(*diagonal)
                            / diagonal.length_sq().max(1.0);
                        let v = *value * factor.max(0.0);
                        if let Some(initial) =
                            crate::media_motion::pose(before, *idx, self.playhead)
                        {
                            tracks.resize(self.playhead, v, &initial, layer);
                        }
                        if !tracks.is_empty() {
                            self.project.meta_mut(*idx).media_motion = tracks;
                        }
                    }
                }
                Some(Drag::Resize {
                    idx,
                    anchor,
                    diagonal,
                    grab_offset,
                    value,
                    ..
                }) => {
                    let factor =
                        (p + *grab_offset - *anchor).dot(*diagonal) / diagonal.length_sq().max(1.0);
                    let v = *value * factor.max(0.0);
                    let template_clock = self.project.meta(*idx).animation_span;
                    let mut tracks = self.project.meta(*idx).transform;
                    match self.project.layers.get_mut(*idx) {
                        Some(Layer::Popup { width, .. }) => *width = v.clamp(120.0, 1400.0),
                        Some(Layer::Title { size, .. }) => {
                            let [min, max] = crate::keyframes::TITLE_SIZE;
                            tracks.size.edit(self.playhead, v.clamp(min, max), size);
                        }
                        Some(Layer::TextFx { size, .. }) => {
                            tracks.size.edit(self.playhead, v.clamp(12.0, 300.0), size)
                        }
                        Some(Layer::Callout { size, .. }) => {
                            let [min, max] = crate::keyframes::CALLOUT_SIZE;
                            tracks.size.edit(self.playhead, v.clamp(min, max), size);
                        }
                        Some(Layer::Template {
                            content,
                            start,
                            end,
                            ..
                        }) => {
                            let phase = crate::templates::subscribe::phase(
                                self.playhead,
                                template_clock.unwrap_or([*start, *end]),
                            );
                            if let Some((tracks, size)) = content.placement_mut() {
                                tracks.size.edit(phase, v.clamp(12., 100.), size);
                            } else if content.variant != crate::templates::Variant::Money {
                                content.size = Some(v.clamp(20., 100.));
                            }
                        }
                        Some(Layer::Chart { size, .. }) => {
                            let ratio = size[1] / size[0].max(1e-3);
                            size[0] = v.clamp(0.08, 1.0);
                            size[1] = (size[0] * ratio).clamp(0.05, 1.0);
                        }
                        Some(Layer::Marker { size, .. }) => *size = v.clamp(8.0, 200.0),
                        _ => {}
                    }
                    if self.project.meta(*idx).transform != tracks {
                        self.project.meta_mut(*idx).transform = tracks;
                    }
                }
                Some(Drag::Width {
                    idx,
                    center,
                    axis,
                    grab,
                    before,
                }) => {
                    let half = (p - *center).dot(*axis).abs();
                    let stretch_before = match before.layers.get(*idx) {
                        Some(Layer::Template { content, .. }) => content.stretch(),
                        _ => 1.0,
                    };
                    match self.project.layers.get_mut(*idx) {
                        Some(Layer::Title { width, .. }) => {
                            *width = (2.0 * half / rect.width()).clamp(0.05, 1.0)
                        }
                        // the chart box is centred on its position; only the width changes
                        Some(Layer::Chart { size, .. }) => {
                            size[0] = (2.0 * half / rect.width()).clamp(0.08, 1.0)
                        }
                        // callout boxes and pop-up cards are centred too; widths are 1080p px
                        Some(Layer::Callout { box_width, .. }) => {
                            *box_width = Some((2.0 * half * 1080.0 / rect.height()).clamp(60.0, 1800.0))
                        }
                        Some(Layer::Popup { width, .. }) => {
                            *width = (2.0 * half * 1080.0 / rect.height()).clamp(120.0, 1400.0)
                        }
                        // frame templates widen in proportion to the pull; never past the frame
                        Some(Layer::Template { content, .. }) if content.stretches() => {
                            let want = stretch_before * half / grab.max(1.0);
                            if let Some((tracks, size)) = content.placement_mut() {
                                // cards only grow: narrower than natural would crush their text band
                                let most = 100.0 / size.max(1.0);
                                tracks.stretch = Some(want.clamp(1.0, most.max(1.0)));
                            } else {
                                let most = (100.0 / content.size.unwrap_or(100.0).max(1.0))
                                    .min(crate::templates::MAX_STRETCH);
                                content.stretch = Some(want.clamp(0.2, most.max(0.2)));
                            }
                        }
                        _ => {}
                    }
                }
                Some(Drag::Rotate {
                    idx,
                    pivot,
                    projected,
                    initial_angle,
                    rotation,
                    before,
                }) => {
                    if let Some(angle) = pointer_angle(&view, rect, p, *pivot, *projected) {
                        let value =
                            (*rotation + angle - *initial_angle + 180.0).rem_euclid(360.0) - 180.0;
                        Self::edit_canvas_rotation(
                            &mut self.project,
                            before,
                            *idx,
                            self.playhead,
                            value,
                        );
                    }
                }
                Some(Drag::Handle { idx, back, .. }) => {
                    let (k, back) = (*idx, *back);
                    let anchor = match self.editable() {
                        Some((pts, ..)) => pts.get(k).copied(),
                        None => None,
                    };
                    if let (Some(a), Some(ll)) = (anchor, ll_at(p))
                        && let Some(c) = self.selected_curve()
                        && let Some(h) = c.get_mut(k)
                    {
                        let d = [ll[0] - a[0], ll[1] - a[1]];
                        *h = if back { [-d[0], -d[1]] } else { d };
                    }
                }
                // frame-placed titles and charts move by the drag as a share of the frame
                Some(Drag::Move { idx, .. })
                    if matches!(
                        self.project.layers.get(*idx),
                        Some(
                            Layer::Title { anchor: None, .. }
                                | Layer::TextFx { anchor: None, .. }
                                | Layer::Chart { .. }
                                | Layer::Template { .. }
                        )
                    ) =>
                {
                    let meta = self.project.meta(*idx);
                    let delta = vec2(d.x / rect.width(), d.y / rect.height());
                    let mut text_tracks = meta.transform;
                    let layer = &mut self.project.layers[*idx];
                    let movement = if matches!(layer,Layer::Template{content,..} if content.variant==crate::templates::Variant::Intro)
                    {
                        crate::templates::intro::POSITION
                    } else {
                        0.0..=1.0
                    };
                    let (pos, keyed) = match layer {
                        Layer::Template {
                            pos,
                            content,
                            start,
                            end,
                        } => {
                            let clock = meta.animation_span.unwrap_or([*start, *end]);
                            let phase = crate::templates::subscribe::phase(self.playhead, clock);
                            (
                                pos,
                                content.placement_mut().map(|(tracks, _)| (tracks, phase)),
                            )
                        }
                        Layer::Title { pos, .. }
                        | Layer::TextFx { pos, .. }
                        | Layer::Chart { pos, .. } => {
                            (pos, Some((&mut text_tracks, self.playhead)))
                        }
                        _ => unreachable!(),
                    };
                    if let Some((tracks, time)) = keyed {
                        tracks.x.edit(
                            time,
                            (tracks.x.sample(time, pos[0]) + delta.x)
                                .clamp(*movement.start(), *movement.end()),
                            &mut pos[0],
                        );
                        tracks.y.edit(
                            time,
                            (tracks.y.sample(time, pos[1]) + delta.y)
                                .clamp(*movement.start(), *movement.end()),
                            &mut pos[1],
                        );
                    } else {
                        *pos = [
                            (pos[0] + delta.x).clamp(*movement.start(), *movement.end()),
                            (pos[1] + delta.y).clamp(*movement.start(), *movement.end()),
                        ];
                    }
                    if matches!(
                        layer,
                        Layer::Title { .. } | Layer::TextFx { .. } | Layer::Chart { .. }
                    ) && self.project.meta(*idx).transform != text_tracks
                    {
                        self.project.meta_mut(*idx).transform = text_tracks;
                    }
                }
                Some(Drag::Move { idx, .. })
                    if matches!(
                        self.project.layers.get(*idx),
                        Some(Layer::Route {
                            screen: Some(_),
                            ..
                        })
                    ) =>
                {
                    if let Some(Layer::Route {
                        screen: Some(points),
                        ..
                    }) = self.project.layers.get_mut(*idx)
                    {
                        for point in points {
                            point[0] += (d.x / rect.width()) as f64;
                            point[1] += (d.y / rect.height()) as f64;
                        }
                    }
                }
                Some(Drag::Move { idx, .. })
                    if matches!(
                        self.project.layers.get(*idx),
                        Some(
                            Layer::Callout {
                                screen_anchor: Some(_),
                                ..
                            } | Layer::Marker {
                                screen_anchor: Some(_),
                                ..
                            }
                        )
                    ) =>
                {
                    if let Some(
                        Layer::Callout {
                            screen_anchor: Some(at),
                            ..
                        }
                        | Layer::Marker {
                            screen_anchor: Some(at),
                            ..
                        },
                    ) = self.project.layers.get_mut(*idx)
                    {
                        at[0] += d.x / rect.width();
                        at[1] += d.y / rect.height();
                    }
                }
                Some(Drag::Offset { idx, .. }) => {
                    if let Some(
                        evaluated @ Layer::Callout {
                            offset: sampled, ..
                        },
                    ) = crate::tracking::render_text(
                        &self.project,
                        *idx,
                        self.playhead,
                        &view,
                        rect,
                    ) {
                        let delta = scene::callout_offset_delta(&evaluated, d, rect.height());
                        let mut tracks = self.project.meta(*idx).transform;
                        if let Some(Layer::Callout { offset, .. }) =
                            self.project.layers.get_mut(*idx)
                        {
                            tracks
                                .x
                                .edit(self.playhead, sampled[0] + delta.x, &mut offset[0]);
                            tracks
                                .y
                                .edit(self.playhead, sampled[1] + delta.y, &mut offset[1]);
                        }
                        if self.project.meta(*idx).transform != tracks {
                            self.project.meta_mut(*idx).transform = tracks;
                        }
                    }
                }
                Some(Drag::Move { idx, .. })
                    if matches!(self.project.layers.get(*idx), Some(Layer::Overlay { .. })) =>
                {
                    let mut tracks = self
                        .project
                        .meta
                        .get(*idx)
                        .map_or_else(Default::default, |m| m.media_motion.clone());
                    if let Some(Layer::Overlay { media, center, .. }) =
                        self.project.layers.get_mut(*idx)
                    {
                        if media.screen {
                            tracks.move_screen(
                                self.playhead,
                                &mut media.pos,
                                vec2(d.x / rect.width(), d.y / rect.height()),
                            );
                        } else if let (Some(a), Some(b)) = (ll_at(p - d), ll_at(p)) {
                            tracks.move_map(self.playhead, center, [b[0] - a[0], b[1] - a[1]]);
                        }
                    }
                    if !tracks.is_empty() {
                        self.project.meta_mut(*idx).media_motion = tracks;
                    }
                }
                Some(Drag::Move { idx, .. })
                    if matches!(
                        self.project.layers.get(*idx),
                        Some(Layer::Arrow {
                            screen: Some(_),
                            ..
                        })
                    ) =>
                {
                    if let Some(Layer::Arrow {
                        screen: Some(points),
                        ..
                    }) = self.project.layers.get_mut(*idx)
                    {
                        for point in points {
                            point[0] += d.x / rect.width();
                            point[1] += d.y / rect.height();
                        }
                    }
                }
                Some(Drag::Move { idx, .. })
                    if matches!(self.project.layers.get(*idx), Some(Layer::Arrow { .. })) =>
                {
                    if let (Some(a), Some(b)) = (ll_at(p - d), ll_at(p))
                        && let Some(Layer::Arrow { from, to, .. }) =
                            self.project.layers.get_mut(*idx)
                    {
                        for at in [from, to] {
                            *at = [
                                at[0] + b[0] - a[0],
                                (at[1] + b[1] - a[1]).clamp(-85.0, 85.0),
                            ];
                        }
                    }
                }
                Some(Drag::Move { idx, .. })
                    if matches!(self.project.layers.get(*idx), Some(Layer::Model(_))) =>
                {
                    if let (Some(a), Some(b)) = (ll_at(p - d), ll_at(p)) {
                        crate::model_motion::move_anchor(
                            &mut self.project,
                            *idx,
                            self.playhead,
                            [b[0] - a[0], b[1] - a[1]],
                        );
                    }
                }
                Some(Drag::Move { idx, .. }) => {
                    if let (Some(a), Some(b)) = (ll_at(p - d), ll_at(p))
                        && let Some(at) = self.project.layers.get_mut(*idx).and_then(anchor_mut)
                    {
                        *at = [
                            at[0] + b[0] - a[0],
                            (at[1] + b[1] - a[1]).clamp(-85.0, 85.0),
                        ];
                    }
                }
                Some(Drag::Warp {
                    layer,
                    part,
                    origin,
                    text_plane,
                    before,
                }) => {
                    let delta = |uv: [f32; 2]| [uv[0] - origin[0], uv[1] - origin[1]];
                    match (
                        before.layers.get(*layer),
                        self.project.layers.get_mut(*layer),
                    ) {
                        (
                            Some(Layer::Overlay { media: initial, .. }),
                            Some(Layer::Overlay { media, .. }),
                        ) => {
                            if let Some(old) =
                                crate::media_motion::pose(before, *layer, self.playhead)
                                && let Some(uv) = scene::media_plane_uv(&view, rect, &old, p)
                                && let Some(next) = initial.warp.moved(*part, delta(uv))
                            {
                                media.warp = next;
                            }
                        }
                        (
                            Some(Layer::TextFx { warp: initial, .. }),
                            Some(Layer::TextFx { warp, .. }),
                        )
                        | (
                            Some(Layer::Title { warp: initial, .. }),
                            Some(Layer::Title { warp, .. }),
                        ) => {
                            if let Some(plane) = text_plane
                                && let Some(next) = initial
                                    .as_ref()
                                    .unwrap_or(&crate::warp::Warp::default())
                                    .moved(*part, delta(plane.uv(p)))
                            {
                                *warp = (next != crate::warp::Warp::default()).then_some(next);
                            }
                        }
                        _ => {}
                    }
                }
                Some(Drag::ArrowEnd {
                    layer,
                    endpoint,
                    time,
                    offset,
                    ..
                }) => {
                    scene::move_arrow_end(
                        &mut self.project,
                        *layer,
                        *time,
                        &view,
                        rect,
                        *endpoint,
                        p - *offset,
                    );
                }
                Some(Drag::RouteVertex {
                    layer,
                    vertex,
                    time,
                    ..
                }) => {
                    crate::frame_route::edit(
                        &mut self.project,
                        *layer,
                        *time,
                        &view,
                        rect,
                        crate::frame_route::Edit::Move(*vertex, p),
                    );
                }
                Some(Drag::Footage {
                    layer,
                    ring,
                    vertex,
                    time,
                    frame,
                    ..
                }) => {
                    if !crate::footage_region::edit_vertex(
                        &mut self.project,
                        *layer,
                        *ring,
                        *vertex,
                        *time,
                        &view,
                        rect,
                        p,
                        *frame,
                    ) {
                        self.status =
                            "Keep the vertex on visible footage and avoid crossing edges.".into();
                    }
                }
                Some(Drag::Mask { layer, vertex, .. }) => {
                    let uv = crate::media_motion::pose(&self.project, *layer, self.playhead)
                        .and_then(|layer| scene::media_uv_at(&view, rect, &layer, p));
                    if let Some(uv) = uv
                        && let Some(Layer::Overlay { media, .. }) =
                            self.project.layers.get_mut(*layer)
                        && let Some(point) = media.mask.get_mut(*vertex)
                    {
                        *point = [uv[0].clamp(0.0, 1.0), uv[1].clamp(0.0, 1.0)];
                    }
                }
                Some(Drag::Vertex { idx, .. }) => {
                    let k = *idx;
                    if let Some(ll) = ll_at(p)
                        && let Some((pts, ..)) = self.editable()
                        && k < pts.len()
                    {
                        pts[k] = ll;
                    }
                }
                Some(Drag::Free(s)) if s.last().is_none_or(|l| l.distance(local(p)) > 1.0) => {
                    s.push(local(p))
                }
                _ => {}
            }
        }

        if resp.drag_stopped() {
            // no pointer position at release: skip building the shape
            match (self.drag.take(), pos.map(local)) {
                (Some(Drag::PointBox(o)), Some(p)) => {
                    let add = ui.input(|i| i.modifiers.shift);
                    let off = rect.min.to_vec2();
                    self.select_points_in(&view, rect, Rect::from_two_pos(o + off, p + off), add);
                }
                (
                    Some(
                        Drag::ModelPath { before, .. }
                        | Drag::RouteVertex { before, .. }
                        | Drag::ArrowEnd { before, .. }
                        | Drag::Footage { before, .. }
                        | Drag::Warp { before, .. }
                        | Drag::Mask { before, .. }
                        | Drag::Vertex { before, .. }
                        | Drag::Move { before, .. }
                        | Drag::Area { before, .. }
                        | Drag::Handle { before, .. }
                        | Drag::Resize { before, .. }
                        | Drag::Width { before, .. }
                        | Drag::Rotate { before, .. }
                        | Drag::Geometry { before, .. }
                        | Drag::Offset { before, .. },
                    ),
                    _,
                ) if before != self.project => self.history.commit(before),
                (Some(Drag::Shape(o)), Some(p)) if self.tool == Tool::Chart => {
                    let b = Rect::from_two_pos(o, p);
                    let c = b.center().to_vec2() / rect.size();
                    let size = if b.width() >= MIN_DRAG * 2.0 && b.height() >= MIN_DRAG * 2.0 {
                        [b.width() / rect.width(), b.height() / rect.height()]
                    } else {
                        [0.4, 0.4]
                    };
                    self.add_chart([c.x, c.y], size);
                }
                (Some(Drag::Shape(o)), Some(p)) if self.tool == Tool::Arrow => {
                    // `o` and `p` are both map-local here
                    if o.distance(p) >= MIN_DRAG
                        && let (Some(a), Some(b)) =
                            (ll_at(o + rect.min.to_vec2()), ll_at(p + rect.min.to_vec2()))
                    {
                        let mut l = Layer::new_arrow(a, b);
                        self.tool_defaults.apply(&mut l);
                        let (start, end) = new_span(self.playhead, self.span_limit(), 5.0);
                        timeline::set_span(&mut l, start, end);
                        self.add_layer(l);
                    }
                }
                (Some(Drag::Shape(o)), Some(p)) if self.tool == Tool::Title => {
                    let box_rect =
                        Rect::from_two_pos(o + rect.min.to_vec2(), p + rect.min.to_vec2())
                            .intersect(rect);
                    if box_rect.width() >= MIN_DRAG {
                        self.start_title(box_rect.min, box_rect.width() / rect.width(), rect);
                    } else {
                        self.start_title(o + rect.min.to_vec2(), 0.0, rect);
                    }
                }
                (Some(Drag::Shape(o)), Some(p)) => {
                    if let Tool::Region(s) = self.tool
                        && let Some(pts) = drag_shape(s, o, p)
                    {
                        self.add_region(screen_to_ll(&view, &pts));
                    }
                }
                (Some(Drag::Free(s)), _) => {
                    if let Some(pts) = freehand(&s) {
                        if self.tool == Tool::Draw {
                            self.add_route(screen_to_ll(&view, &pts));
                        } else {
                            self.add_region(screen_to_ll(&view, &pts));
                        }
                    }
                }
                (Some(Drag::Pen(a)), Some(p)) => self.pen_node(&view, a, p - a),
                _ => {}
            }
        }

        // double-click finishes a line or area; its first click already placed the last point
        let drawing = matches!(
            self.tool,
            Tool::Route | Tool::Curve | Tool::Region(Shape::Polygon | Shape::Pen)
        );
        if resp.hovered() && !space {
            let icon = if self.map_tools.wants_pick() {
                Some(egui::CursorIcon::Crosshair)
            } else {
                tool_cursor(self.tool, resp.dragged())
            };
            if let Some(icon) = icon {
                ui.ctx().set_cursor_icon(icon);
            }
        }
        if self.map_tools.wants_pick() && resp.clicked() && !space {
            if let Some(point) = pos.and_then(ll_at)
                && let Some(status) = self.map_tools.set_map_point(point)
            {
                self.status = status.into();
            }
        } else if space {
            // holding Space: the map is a hand, clicks add nothing
            ui.ctx().set_cursor_icon(if resp.dragged() {
                egui::CursorIcon::Grabbing
            } else {
                egui::CursorIcon::Grab
            });
        } else if drawing && resp.double_clicked() {
            self.finish_draft();
        } else if matches!(self.tool, Tool::Pan | Tool::Select)
            && resp.clicked()
            && let Some(p) = pos
            && self
                .object_bounds(&view, rect)
                .is_some_and(|b| b.close_at(p))
        {
            let before = self.project.clone();
            self.sel = crate::timeline::delete(&mut self.project, self.sel);
            self.history.commit(before);
        } else if matches!(self.tool, Tool::Pan | Tool::Select)
            && resp.clicked()
            && let Some(p) = pos
            && let Some(hit) = popup_hit(&self.tex.popup_hits, p)
        {
            match hit {
                // the pin shows or hides its card
                PopupHit::Pin(i) => {
                    let before = self.project.clone();
                    if let Some(Layer::Popup { collapsed, .. }) = self.project.layers.get_mut(i) {
                        *collapsed = !*collapsed;
                        self.history.commit(before);
                    }
                    self.sel = Selection::Layer(i);
                }
                // the card opens its settings
                PopupHit::Card(i) => self.sel = Selection::Layer(i),
            }
        } else if self.tool == Tool::Select
            && resp.clicked()
            && let Some(p) = pos
        {
            // empty map clears the selection
            match self.try_pick(&view, rect, p) {
                Ok(index) => self.sel = index.map_or(Selection::None, Selection::Layer),
                Err(error) => self.status = format!("Could not select at this point: {error}"),
            }
        } else if resp.clicked()
            && let Some(p) = pos
        {
            match self.tool {
                Tool::Route => self.draft.pts.extend(ll_at(p)),
                Tool::Region(Shape::Polygon) => {
                    let first = self
                        .draft
                        .pts
                        .first()
                        .and_then(|f| view.project(to_world(*f)));
                    if self.draft.pts.len() >= 3
                        && first.is_some_and(|f| Pos2::from(f).distance(local(p)) <= HIT)
                    {
                        self.finish_draft();
                    } else {
                        self.draft.pts.extend(ll_at(p));
                    }
                }
                Tool::Region(Shape::Pen) | Tool::Curve => {
                    self.pen_node(&view, local(p), Vec2::ZERO)
                }
                Tool::Marker => {
                    if let Some(ll) = ll_at(p) {
                        let n = self
                            .project
                            .layers
                            .iter()
                            .filter(|l| matches!(l, Layer::Marker { .. }))
                            .count()
                            + 1;
                        self.add_layer(Layer::new_marker(
                            ll,
                            format!("Pin {n}"),
                            self.tool_defaults.pin,
                            self.playhead,
                        ));
                    }
                }
                Tool::Popup => {
                    if let Some(ll) = ll_at(p)
                        && let Some(file) = rfd::FileDialog::new()
                            .add_filter("Image", &crate::import::IMAGE_EXT)
                            .pick_file()
                    {
                        match crate::import::import_photo(&file) {
                            Ok(png_base64) => {
                                let title = file
                                    .file_stem()
                                    .map(|s| s.to_string_lossy().into_owned())
                                    .unwrap_or_default();
                                let (start, end) = new_span(self.playhead, self.span_limit(), 4.0);
                                let mut l = Layer::new_popup(ll, png_base64, title);
                                self.tool_defaults.apply(&mut l);
                                if let Layer::Popup { ref_zoom, .. } = &mut l {
                                    *ref_zoom = self.cam.zoom;
                                }
                                timeline::set_span(&mut l, start, end);
                                self.add_layer(l);
                            }
                            Err(e) => self.status = format!("Could not add image: {e:#}"),
                        }
                    }
                }
                Tool::Overlay => {
                    if let Some(ll) = ll_at(p)
                        && let Some(file) = rfd::FileDialog::new()
                            .add_filter("Image", &crate::import::IMAGE_EXT)
                            .pick_file()
                    {
                        self.add_overlay_file(&file, ll, visible_km(&view, rect) * 0.4);
                    }
                }
                Tool::Title => {
                    if let Some(index) = self.pick(&view, rect, p)
                        && matches!(self.project.layers.get(index), Some(Layer::Title { .. }))
                        && self.begin_canvas_text(index, p, rect)
                    {
                        self.tool = Tool::Select;
                    } else {
                        self.start_title(p, 0.0, rect);
                    }
                }
                Tool::Callout => {
                    if let Some(ll) = ll_at(p) {
                        let mut l = Layer::new_callout_from(
                            &project::CALLOUTS[self.callout_preset.unwrap_or(1)],
                            ll,
                        );
                        self.tool_defaults.apply(&mut l);
                        let (start, end) = new_span(self.playhead, self.span_limit(), 5.0);
                        timeline::set_span(&mut l, start, end);
                        self.add_layer(l);
                        self.begin_canvas_text(self.project.layers.len() - 1, p, rect);
                    }
                }
                Tool::Chart => {
                    let f = local(p).to_vec2() / rect.size();
                    self.add_chart([f.x, f.y], [0.4, 0.4]);
                }
                // regional objects keep their large, unlabelled, editable-art placement
                Tool::Amenity
                    if let (Some(center), Some(object)) =
                        (ll_at(p), crate::map_objects::find(self.amenity)) =>
                {
                    let (layer, appearance) = object.layer(center, self.playhead);
                    self.add_layer(layer);
                    if let Selection::Layer(index) = self.sel {
                        let meta = self.project.meta_mut(index);
                        meta.name = appearance.name;
                        meta.amenity_animation = appearance.amenity_animation;
                    }
                }
                Tool::Amenity => {
                    if let (Some(ll), Some(a)) = (ll_at(p), crate::amenities::find(self.amenity)) {
                        let mut l = Layer::new_marker(
                            ll,
                            a.name.into(),
                            crate::amenities::category_color(a.category),
                            self.playhead,
                        );
                        if let Layer::Marker { icon, size, .. } = &mut l {
                            *icon = a.key.into();
                            *size = self.tool_defaults.pin_size;
                        }
                        self.add_layer(l);
                    }
                }
                _ => {}
            }
        }

        if resp.double_clicked()
            && matches!(self.tool, Tool::Pan | Tool::Select)
            && let Some(p) = pos
            && self.delete_mask_at(&view, rect, p)
        {
            return;
        }

        if resp.double_clicked()
            && matches!(self.tool, Tool::Pan | Tool::Select)
            && let Some(p) = pos
            && let Some(Handle::Vertex(k)) = self.handle_at(&view, rect, p)
        {
            let before = self.project.clone();
            if let Some((pts, min, _)) = self.editable()
                && pts.len() > min
            {
                pts.remove(k);
                if let Some(c) = self.selected_curve() {
                    c.remove(k);
                }
                self.point_sel = None;
                self.history.commit(before);
            }
        } else if resp.double_clicked_by(egui::PointerButton::Primary)
            && matches!(self.tool, Tool::Pan | Tool::Select)
            && self.project.background.map
            && !self.map_tools.wants_pick()
            && let Some(p) = resp.interact_pointer_pos()
            && rect.contains(p)
            && ll_at(p).is_some()
            && popup_hit(&self.tex.popup_hits, p).is_none()
            && self.handle_at(&view, rect, p).is_none()
            && self.route_handle_at(&view, rect, p).is_none()
            && self.footage_handle_at(ui.ctx(), &view, rect, p).is_none()
            && matches!(self.try_pick(&view, rect, p), Ok(None))
        {
            self.zoom_map_at(rect, p, 1.0);
        }
    }

    fn zoom_map_at(&mut self, rect: Rect, anchor: Pos2, dz: f64) {
        self.playing = false;
        self.preview_until = None;
        let point = anchor - rect.min.to_vec2();
        let before = self.view(rect).unproject(point.into());
        self.cam.zoom = (self.cam.zoom + dz).clamp(0.0, 19.0);
        if let (Some(a), Some(b)) = (before, self.view(rect).unproject(point.into())) {
            shift_center(&mut self.cam, [a[0] - b[0], a[1] - b[1]]);
        }
    }

    /// Topmost layer shown at the playhead whose shape is under `p` (pop-ups are hit-tested by the painter).
    fn pick(&self, view: &View, rect: Rect, p: Pos2) -> Option<usize> {
        self.try_pick(view, rect, p).ok().flatten()
    }
    fn try_pick(&self, view: &View, rect: Rect, p: Pos2) -> anyhow::Result<Option<usize>> {
        let s = rect.height() / 1080.0;
        let scene = std::cell::OnceCell::new();
        let globe_clip = std::cell::OnceCell::new();
        let hits_3d = |i| {
            scene
                .get_or_init(|| {
                    self.tex.models.content_at(
                        &self.project,
                        self.playhead,
                        self.cam,
                        view,
                        rect,
                        p,
                    )
                })
                .as_ref()
                .is_ok_and(|selected| *selected == Some(i))
        };
        let selected = timeline::paint_order(&self.project)
            .into_iter()
            .rev()
            .find(|&i| {
                let l = &self.project.layers[i];
                if self.project.locked(i) || self.project.hidden(i) {
                    return false;
                }
                let (a, b) = timeline::span(l, self.project.duration);
                if self.playhead < a || self.playhead > b {
                    return false;
                }
                if matches!(
                    l,
                    Layer::Marker { .. }
                        | Layer::Route { .. }
                        | Layer::Region(_)
                        | Layer::Arrow { .. }
                ) && l.supports_layer_opacity()
                    && self
                        .project
                        .meta
                        .get(i)
                        .is_some_and(|meta| meta.opacity_at(self.playhead) == 0.)
                {
                    return false;
                }
                if crate::scene::is_surface(&self.project, i) {
                    return hits_3d(i);
                }
                match l {
                    Layer::Model(_) => hits_3d(i),
                    Layer::Marker { .. } => {
                        crate::tracking::render_text(&self.project, i, self.playhead, view, rect)
                            .is_some_and(|layer| {
                                scene::marker_hit(
                                    &layer,
                                    view,
                                    rect,
                                    self.playhead,
                                    self.project.duration,
                                    p,
                                )
                            })
                    }
                    Layer::Template { .. }
                    | Layer::Title { .. }
                    | Layer::Chart { .. }
                    | Layer::TextFx { .. } => self.tex.title_hit(i, p),
                    Layer::Callout { .. } => {
                        self.callout_hit_anchor(i, view, rect)
                            .is_some_and(|q| q.distance(p) <= 12.0)
                            || self.tex.title_hit(i, p)
                    }
                    Layer::Route { .. } => {
                        crate::tracking::render_text(&self.project, i, self.playhead, view, rect)
                            .is_some_and(|layer| {
                                let Layer::Route { width, scale, .. } = &layer else {
                                    return false;
                                };
                                scene::route_layer_points(view, rect, &layer).is_some_and(
                                    |points| near_line(&points, p, width * s * scale / 2.0 + 6.0),
                                )
                            })
                    }
                    Layer::Region(r) => {
                        if r.weather_kind().is_some()
                            && self.playhead == r.end
                            && r.end < self.project.duration
                        {
                            return false;
                        }
                        if r.footage.is_some() {
                            if r.clip_footage
                                && !crate::footage_region::clip_shapes(
                                    &self.project,
                                    i,
                                    self.playhead,
                                    view,
                                    rect,
                                )
                                .is_some_and(|cells| cells.iter().any(|cell| inside(cell, p)))
                            {
                                return false;
                            }
                            return crate::footage_region::projected(
                                &self.project,
                                i,
                                self.playhead,
                                view,
                                rect,
                            )
                            .is_some_and(|r| {
                                r.polygons().any(|(outer, holes)| {
                                    let pts = outer
                                        .iter()
                                        .map(|p| pos2(p[0] as f32, p[1] as f32))
                                        .collect::<Vec<_>>();
                                    inside(&pts, p)
                                        && !holes.iter().any(|h| {
                                            inside(
                                                &h.iter()
                                                    .map(|p| pos2(p[0] as f32, p[1] as f32))
                                                    .collect::<Vec<_>>(),
                                                p,
                                            )
                                        })
                                })
                            });
                        }
                        if let Some(clip) =
                            globe_clip.get_or_init(|| crate::globe_region::GlobeClip::new(view))
                        {
                            return clip.project(r, rect).iter().any(|part| {
                                (inside(&part.outer, p)
                                    && !part.holes.iter().any(|hole| inside(hole, p)))
                                    || part
                                        .outlines()
                                        .iter()
                                        .flatten()
                                        .any(|path| near_line(path, p, 6.))
                            });
                        }
                        r.polygons().enumerate().any(|(index, (outer, holes))| {
                            let shape = if index == 0 {
                                crate::geo::smooth_closed(outer, &r.curve)
                            } else {
                                outer.to_vec()
                            };
                            let reference = shape.first().map(|p| to_world(*p)[0]);
                            let project = |points: &[LonLat]| {
                                view.project_connected(
                                    &points.iter().copied().map(to_world).collect::<Vec<_>>(),
                                    reference,
                                )
                                .into_iter()
                                .flatten()
                                .map(|q| Pos2::from(q) + rect.min.to_vec2())
                                .collect::<Vec<_>>()
                            };
                            let pts = project(&shape);
                            let hole_hit = holes.iter().any(|hole| inside(&project(hole), p));
                            pts.len() >= 3
                                && ((inside(&pts, p) && !hole_hit) || near_line(&pts, p, 6.0))
                        })
                    }
                    Layer::Popup { .. } => false,
                    Layer::Arrow { .. } => {
                        let meta = self.project.meta.get(i);
                        if let Some(hit) = meta.and_then(|m| self.tex.arrow_motion_hit(m.id, p)) {
                            return hit;
                        }
                        crate::tracking::render_text(&self.project, i, self.playhead, view, rect)
                            .is_some_and(|layer| {
                                if meta.is_some_and(|m| {
                                    m.motion
                                        .for_layer(&layer, self.project.duration, self.playhead)
                                        != crate::motion::Sample::default()
                                }) {
                                    return false;
                                }
                                let Layer::Arrow {
                                    curve,
                                    width,
                                    scale,
                                    ..
                                } = &layer
                                else {
                                    return false;
                                };
                                scene::arrow_layer_ends(&layer, view, rect).is_some_and(|(a, b)| {
                                    near_line(
                                        &scene::arrow_curve(a, b, *curve, 0., 1.),
                                        p,
                                        width * scale * s / 2. + 8.,
                                    )
                                })
                            })
                    }
                    Layer::Overlay { .. } => {
                        crate::media_motion::pose(&self.project, i, self.playhead)
                            .is_some_and(|pose| scene::overlay_hit(view, rect, &pose, p))
                    }
                }
            });
        if let Some(result) = scene.into_inner() {
            result?;
        }
        Ok(selected)
    }

    /// Selection geometry uses the same projected media quad and hit bounds as the editor.
    fn object_bounds(&self, view: &View, rect: Rect) -> Option<ObjectBounds> {
        let Selection::Layer(i) = self.sel else {
            return None;
        };
        if self.project.locked(i)
            || self.project.hidden(i)
            || self.project.meta(i).model_attachment.is_some()
            || crate::map_text::active(&self.project, i).is_some()
        {
            return None;
        }
        let scr = |w: [f64; 2]| view.project(w).map(|s| Pos2::from(s) + rect.min.to_vec2());
        let layer = self.project.layers.get(i)?;
        let (start, end) = timeline::span(layer, self.project.duration);
        if self.playhead < start || self.playhead > end {
            return None;
        }
        match layer {
            Layer::Overlay { .. } if !self.media_mask_edit && !self.media_warp_edit => {
                let pose = crate::media_motion::pose(&self.project, i, self.playhead)?;
                let Layer::Overlay {
                    media,
                    width_km,
                    center,
                    ..
                } = pose.as_ref()
                else {
                    return None;
                };
                let quad = scene::overlay_quad(view, rect, &pose)?;
                let center = if media.screen {
                    rect.min + rect.size() * Vec2::from(media.pos)
                } else {
                    scr(to_world(*center))?
                };
                Some(ObjectBounds {
                    index: i,
                    corners: quad,
                    anchor: center,
                    size: if media.screen { media.width } else { *width_km },
                    sides: Sides::None,
                })
            }
            Layer::Popup { width, .. } => {
                let (_, pin, _, card) = self.tex.popup_hits.iter().find(|h| h.0 == i)?;
                let card = (*card)?;
                // the card is centred on its pin, so its right edge moves half as far as the width grows
                Some(ObjectBounds {
                    sides: Sides::Width,
                    ..ObjectBounds::rect(i, card, pos2(pin.x, card.bottom()), *width)
                })
            }
            Layer::Marker { .. } => {
                let layer =
                    crate::tracking::render_text(&self.project, i, self.playhead, view, rect)?;
                let Layer::Marker { size, .. } = &layer else {
                    return None;
                };
                let (center, outline) = scene::marker_outline(
                    &layer,
                    view,
                    rect,
                    self.playhead,
                    self.project.duration,
                )?;
                Some(ObjectBounds::rect(
                    i,
                    Rect::from_points(&outline).expand(4.0),
                    center,
                    *size,
                ))
            }
            Layer::Title { size, .. }
            | Layer::Callout { size, .. }
            | Layer::TextFx { size, .. } => {
                let (_, b) = self.tex.title_hits.iter().find(|(j, _)| *j == i)?;
                let value = self
                    .project
                    .meta(i)
                    .transform
                    .size
                    .sample(self.playhead, *size);
                // text boxes change their wrap width, callouts their box width
                let sides = if matches!(self.project.layers[i], Layer::Title { .. } | Layer::Callout { .. }) {
                    Sides::Width
                } else {
                    Sides::None
                };
                Some(ObjectBounds {
                    sides,
                    ..ObjectBounds::rect(i, *b, b.center(), value)
                })
            }
            Layer::Template {
                content,
                pos,
                start,
                end,
            } if content.is_newspaper_montage() => {
                let tracks = content.placement_tracks()?;
                let size = match content.variant {
                    crate::templates::Variant::Clippings => content.clippings.as_ref()?.scene_size,
                    _ => content.newspaper_highlight.as_ref()?.scene_size,
                };
                let phase = crate::templates::subscribe::phase(
                    self.playhead,
                    self.project
                        .meta(i)
                        .animation_span
                        .unwrap_or([*start, *end]),
                );
                let value = tracks.size.sample(phase, size).clamp(12., 100.);
                let center = rect.lerp_inside([
                    tracks.x.sample(phase, pos[0]),
                    tracks.y.sample(phase, pos[1]),
                ]);
                let visible =
                    Rect::from_center_size(center, rect.size() * value / 100.).intersect(rect);
                (self.playhead >= *start
                    && self.playhead < *end
                    && visible.width() > 10.0
                    && visible.height() > 10.0)
                    .then(|| ObjectBounds::rect(i, visible.shrink(5.), center, value))
            }
            // every other template except the full-screen money rain: corners scale it about its position
            Layer::Template {
                content,
                pos,
                start,
                end,
            } if content.variant != crate::templates::Variant::Money => {
                let (_, b) = self.tex.title_hits.iter().find(|(j, _)| *j == i)?;
                let phase = crate::templates::subscribe::phase(
                    self.playhead,
                    self.project
                        .meta(i)
                        .animation_span
                        .unwrap_or([*start, *end]),
                );
                let (center, value) = match content.placement() {
                    Some((tracks, base)) => (
                        rect.lerp_inside([
                            tracks.x.sample(phase, pos[0]),
                            tracks.y.sample(phase, pos[1]),
                        ]),
                        tracks.size.sample(phase, base),
                    ),
                    None => (rect.lerp_inside(*pos), content.size.unwrap_or(100.0)),
                };
                // frame templates lay out to any width, so their sides stretch them; cards only scale
                let sides = if content.stretches() {
                    Sides::Width
                } else {
                    Sides::None
                };
                Some(ObjectBounds {
                    sides,
                    ..ObjectBounds::rect(i, *b, center, value)
                })
            }
            Layer::Chart { size, .. } => {
                let (_, b) = self.tex.title_hits.iter().find(|(j, _)| *j == i)?;
                Some(ObjectBounds {
                    sides: Sides::Width,
                    ..ObjectBounds::rect(i, *b, b.center(), size[0])
                })
            }
            Layer::Route { screen: Some(_), .. } if self.point_editing() != Some(i) => {
                let points = crate::frame_route::points(&self.project, i, self.playhead, view, rect)?;
                let b = Rect::from_points(&points).expand(8.0);
                Some(ObjectBounds {
                    sides: Sides::All,
                    ..ObjectBounds::rect(i, b, b.center(), 1.0)
                })
            }
            layer
                if crate::shape_transform::editable(layer) && self.point_editing() != Some(i) =>
            {
                let [min, max] = crate::shape_transform::world_bounds(layer)?;
                let corners = [[min[0], min[1]], [max[0], min[1]], [max[0], max[1]], [min[0], max[1]]]
                    .map(scr)
                    .into_iter()
                    .collect::<Option<Vec<_>>>()?;
                // a little air so thin lines still get a grabbable box
                let b = Rect::from_points(&corners).expand(8.0);
                Some(ObjectBounds {
                    sides: Sides::All,
                    ..ObjectBounds::rect(i, b, b.center(), 1.0)
                })
            }
            _ => None,
        }
    }

    fn rotation_origin(
        &self,
        bounds: &ObjectBounds,
        view: &View,
        rect: Rect,
    ) -> Option<(Pos2, bool, f32)> {
        let index = bounds.index;
        let meta = self.project.meta(index);
        let layer = self.project.layers.get(index)?;
        if crate::shape_transform::has_handles(layer) {
            return Some((bounds.center(), false, 0.0));
        }
        let (pivot, projected, value) = match layer {
            Layer::Overlay {
                media, rotation, ..
            } => (
                bounds.anchor,
                !media.screen,
                meta.media_motion
                    .rotation
                    .sample_angle(self.playhead, *rotation),
            ),
            Layer::Callout { rotation, .. } => (
                self.callout_hit_anchor(index, view, rect)?,
                false,
                meta.transform
                    .rotation
                    .sample_angle(self.playhead, *rotation),
            ),
            Layer::Marker {
                rotation,
                flat,
                screen_anchor,
                ..
            } => (
                bounds.anchor,
                *flat && screen_anchor.is_none() && meta.attachment.is_none(),
                meta.transform
                    .rotation
                    .sample_angle(self.playhead, *rotation),
            ),
            Layer::Title { rotation, .. }
            | Layer::TextFx { rotation, .. }
            | Layer::Chart { rotation, .. } => (
                bounds.anchor,
                false,
                meta.transform
                    .rotation
                    .sample_angle(self.playhead, *rotation),
            ),
            _ => return None,
        };
        Some((pivot, projected, value))
    }

    fn start_object_transform(&self, view: &View, rect: Rect, pointer: Pos2) -> Option<Drag> {
        let bounds = self.object_bounds(view, rect)?;
        if crate::shape_transform::has_handles(self.project.layers.get(bounds.index)?) {
            return self.start_geometry_transform(&bounds, view, rect, pointer);
        }
        if let Some(corner) = bounds.resize_at(pointer) {
            return Some(Drag::Resize {
                idx: bounds.index,
                anchor: bounds.anchor,
                diagonal: corner - bounds.anchor,
                grab_offset: corner - pointer,
                value: bounds.size,
                before: self.project.clone(),
            });
        }
        if let Some(grip) = bounds.side_at(pointer) {
            let center = bounds.center();
            return Some(Drag::Width {
                idx: bounds.index,
                center,
                axis: (grip - center).normalized(),
                grab: (grip - center).length(),
                before: self.project.clone(),
            });
        }
        if !bounds.rotate_at(pointer) {
            return None;
        }
        let (pivot, projected, rotation) = self.rotation_origin(&bounds, view, rect)?;
        Some(Drag::Rotate {
            idx: bounds.index,
            pivot,
            projected,
            initial_angle: pointer_angle(view, rect, pointer, pivot, projected)?,
            rotation,
            before: self.project.clone(),
        })
    }

    fn start_geometry_transform(
        &self,
        bounds: &ObjectBounds,
        view: &View,
        rect: Rect,
        pointer: Pos2,
    ) -> Option<Drag> {
        let layer = self.project.layers.get(bounds.index)?;
        let frame = matches!(layer, Layer::Route { screen: Some(_), .. });
        let pixels = |p: Pos2| [p.x as f64, p.y as f64];
        let world = |p: Pos2| {
            if frame { Some(pixels(p)) } else { view.unproject((p - rect.min).into()) }
        };
        let center = bounds.center();
        // Scale about the actual path, excluding the selection padding.
        let [min, max] = if frame {
            let b = Rect::from_points(&bounds.corners).shrink(8.0);
            [pixels(b.min), pixels(b.max)]
        } else {
            crate::shape_transform::world_bounds(layer)?
        };
        let mid = [(min[0] + max[0]) * 0.5, (min[1] + max[1]) * 0.5];
        let snap = |w: [f64; 2], options: &[[f64; 2]]| {
            options
                .iter()
                .copied()
                .min_by(|a, b| {
                    let d = |p: [f64; 2]| (p[0] - w[0]).hypot(p[1] - w[1]);
                    d(*a).total_cmp(&d(*b))
                })
                .unwrap_or(w)
        };
        let grip = if let Some(corner) = bounds.resize_at(pointer) {
            let k = bounds.corners.iter().position(|c| *c == corner)?;
            let corners = [[min[0], min[1]], [max[0], min[1]], [max[0], max[1]], [min[0], max[1]]];
            GeometryGrip::Corner {
                corner: world(corner)?,
                opposite: snap(world(bounds.corners[(k + 2) % 4])?, &corners),
                center: mid,
            }
        } else if let Some(grip) = bounds.side_at(pointer) {
            let edges = [[min[0], mid[1]], [max[0], mid[1]], [mid[0], min[1]], [mid[0], max[1]]];
            let (edge, opposite) = (world(grip)?, snap(world(center + (center - grip))?, &edges));
            let axis = usize::from((edge[1] - opposite[1]).abs() > (edge[0] - opposite[0]).abs());
            GeometryGrip::Side { edge, opposite, axis }
        } else if bounds.rotate_at(pointer) {
            let (pivot, at) = (mid, world(pointer)?);
            GeometryGrip::Rotate {
                pivot,
                start: (at[1] - pivot[1]).atan2(at[0] - pivot[0]),
            }
        } else {
            return None;
        };
        Some(Drag::Geometry {
            idx: bounds.index,
            grip,
            before: self.project.clone(),
        })
    }

    /// Re-applies the box drag to the layer as it was when the drag began.
    /// Corners scale proportionally (Shift: freely, Alt: from the centre); no axis drops below 2 % or flips.
    fn update_geometry_drag(&mut self, view: &View, rect: Rect, pointer: Pos2, mods: egui::Modifiers) {
        use crate::shape_transform::{Op, apply};
        let Some(Drag::Geometry { idx, grip, before }) = &self.drag else {
            return;
        };
        let Some(original) = before.layers.get(*idx).cloned() else { return };
        let frame = matches!(original, Layer::Route { screen: Some(_), .. });
        let at = if frame {
            [pointer.x as f64, pointer.y as f64]
        } else if let Some(w) = view.unproject((pointer - rect.min).into()) {
            w
        } else {
            return;
        };
        let ratio = |v: f64, d: f64| if d.abs() < 1e-15 { 1.0 } else { (v / d).max(0.02) };
        let op = match *grip {
            GeometryGrip::Corner { corner, opposite, center } => {
                let anchor = if mods.alt { center } else { opposite };
                let d = [corner[0] - anchor[0], corner[1] - anchor[1]];
                let v = [at[0] - anchor[0], at[1] - anchor[1]];
                let (sx, sy) = if mods.shift {
                    (ratio(v[0], d[0]), ratio(v[1], d[1]))
                } else {
                    let s = ratio(v[0] * d[0] + v[1] * d[1], d[0] * d[0] + d[1] * d[1]);
                    (s, s)
                };
                Op::Scale { anchor, sx, sy }
            }
            GeometryGrip::Side { edge, opposite, axis } => {
                let s = ratio(at[axis] - opposite[axis], edge[axis] - opposite[axis]);
                let (sx, sy) = if axis == 0 { (s, 1.0) } else { (1.0, s) };
                Op::Scale { anchor: opposite, sx, sy }
            }
            GeometryGrip::Rotate { pivot, start } => {
                let mut angle = (at[1] - pivot[1]).atan2(at[0] - pivot[0]) - start;
                if mods.shift {
                    let step = 15f64.to_radians();
                    angle = (angle / step).round() * step;
                }
                Op::Rotate { pivot, angle }
            }
        };
        let idx = *idx;
        let Some(slot) = self.project.layers.get_mut(idx) else { return };
        *slot = original;
        if frame {
            crate::frame_route::edit(
                &mut self.project, idx, self.playhead, view, rect,
                crate::frame_route::Edit::Transform(op),
            );
        } else {
            apply(slot, op);
        }
    }

    /// The selected line or area while its points are shown for editing.
    pub(crate) fn point_editing(&self) -> Option<usize> {
        let Selection::Layer(i) = self.sel else {
            return None;
        };
        (self.point_edit == Some(i)
            && !self.project.locked(i)
            && self
                .project
                .layers
                .get(i)
                .is_some_and(crate::shape_transform::has_handles))
        .then_some(i)
    }

    /// Weather and water areas keep their own "handles" switch: their points show whenever it is on.
    fn weather_points(&self, i: usize) -> bool {
        matches!(
            self.project.layers.get(i),
            Some(Layer::Region(r)) if r.surface.is_none() && r.footage.is_none() && r.weather_handles() == Some(true)
        ) && !self.project.locked(i)
            && !self.project.hidden(i)
    }

    /// Point edit ends once its layer is no longer the selection.
    fn sync_point_edit(&mut self) {
        if self.point_editing().is_none() {
            self.point_edit = None;
            self.point_sel = None;
        }
    }

    /// Box-selected points of the layer in point edit, on its current ring.
    pub(crate) fn selected_points(&self) -> Vec<usize> {
        match &self.point_sel {
            Some((layer, ring, points))
                if self.point_editing() == Some(*layer) && *ring == self.region_ring =>
            {
                points.clone()
            }
            _ => vec![],
        }
    }

    /// Selects every point inside `area` (screen space), hidden thinned dots included;
    /// `add` keeps the current selection.
    fn select_points_in(&mut self, view: &View, rect: Rect, area: Rect, add: bool) {
        let Some(i) = self.point_editing() else {
            return;
        };
        let Some((screen, _)) = self.handle_screen(view, rect) else {
            return;
        };
        let mut points = if add { self.selected_points() } else { vec![] };
        points.extend(
            screen
                .iter()
                .enumerate()
                .filter(|(_, p)| p.is_some_and(|p| area.contains(p)))
                .map(|(k, _)| k),
        );
        points.sort_unstable();
        points.dedup();
        self.point_sel = Some((i, self.region_ring, points));
    }

    /// Deletes the box-selected points as one undo step. False (nothing changes) when too few
    /// points would be left: two for a line, three for an area.
    fn delete_selected_points(&mut self) -> bool {
        let selected = self.selected_points();
        let before = self.project.clone();
        let Some((pts, min, _)) = self.editable() else {
            return false;
        };
        if selected.is_empty() || pts.len().saturating_sub(selected.len()) < min {
            self.status = "A line keeps at least 2 points and an area at least 3.".into();
            return false;
        }
        let keep = |list: &mut Vec<LonLat>| {
            let mut k = 0;
            list.retain(|_| {
                k += 1;
                selected.binary_search(&(k - 1)).is_err()
            });
        };
        keep(pts);
        if let Some(curve) = self.selected_curve() {
            keep(curve);
        }
        self.point_sel = None;
        self.history.commit(before);
        true
    }

    /// Double-click with Select: a line or area shows its points; empty map hides them.
    /// A double-click on a point is left to the delete-point handler.
    fn double_click_shape(&mut self, view: &View, rect: Rect, point: Pos2) -> bool {
        if self.handle_at(view, rect, point).is_some() {
            return false;
        }
        match self.pick(view, rect, point) {
            Some(i)
                if !self.project.locked(i)
                    && self
                        .project
                        .layers
                        .get(i)
                        .is_some_and(crate::shape_transform::has_handles) =>
            {
                self.sel = Selection::Layer(i);
                self.point_edit = Some(i);
                self.drag = None;
                true
            }
            None if self.point_edit.is_some() => {
                self.point_edit = None;
                true
            }
            _ => false,
        }
    }

    /// Moves every ring of the selected line or area by a world-space offset.
    fn move_selected_shape(&mut self, delta: [f64; 2]) {
        if let Selection::Layer(i) = self.sel
            && (self.weather_points(i)
                || self.project.layers.get(i).is_some_and(crate::shape_transform::editable))
            && let Some(layer) = self.project.layers.get_mut(i)
        {
            crate::shape_transform::apply(layer, crate::shape_transform::Op::Move(delta));
        }
    }

    /// True on the selected, unlocked area's fill or within a few pixels of the selected line.
    fn shape_hit(&self, view: &View, rect: Rect, p: Pos2) -> bool {
        let Selection::Layer(i) = self.sel else {
            return false;
        };
        let Some(layer) = self.project.layers.get(i) else {
            return false;
        };
        if self.project.locked(i)
            || !(crate::shape_transform::editable(layer) || self.weather_points(i))
        {
            return false;
        }
        let screen = |ring: &[LonLat]| -> Vec<Pos2> {
            view.project_connected(&ring.iter().copied().map(to_world).collect::<Vec<_>>(), None)
                .into_iter()
                .flatten()
                .map(|s| Pos2::from(s) + rect.min.to_vec2())
                .collect()
        };
        match layer {
            Layer::Route { points, width, .. } => near_line(&screen(points), p, (width * 0.5).max(6.0)),
            Layer::Region(r) => std::iter::once(&r.points)
                .chain(r.parts.iter().map(|part| &part.points))
                .any(|ring| {
                    let poly = screen(ring);
                    poly.len() >= 3 && inside(&poly, p)
                }),
            _ => false,
        }
    }

    fn edit_canvas_rotation(
        project: &mut Project,
        before: &Project,
        index: usize,
        time: f32,
        value: f32,
    ) {
        if project.locked(index) || project.hidden(index) {
            return;
        }
        let original_meta = before.meta(index);
        match project.layers.get_mut(index) {
            Some(Layer::Overlay { rotation, .. }) => {
                let mut tracks = original_meta.media_motion;
                tracks.rotation.edit(time, value, rotation);
                if !tracks.is_empty() {
                    project.meta_mut(index).media_motion = tracks;
                }
            }
            Some(
                Layer::Title { rotation, .. }
                | Layer::TextFx { rotation, .. }
                | Layer::Callout { rotation, .. }
                | Layer::Marker { rotation, .. }
                | Layer::Chart { rotation, .. },
            ) => {
                let mut tracks = original_meta.transform;
                tracks.rotation.edit(time, value, rotation);
                if !tracks.rotation.keys.is_empty() {
                    project.meta_mut(index).transform = tracks;
                }
            }
            _ => {}
        }
    }

    fn money_burst_grip(&self, rect: Rect) -> Option<Pos2> {
        let Selection::Layer(i) = self.sel else {
            return None;
        };
        if self.project.locked(i) || self.project.hidden(i) {
            return None;
        }
        let Layer::Template {
            content,
            pos,
            start,
            end,
        } = self.project.layers.get(i)?
        else {
            return None;
        };
        if !content
            .money_rain()
            .is_some_and(crate::templates::money::Money::is_burst)
            || self.playhead < *start
            || self.playhead >= *end
        {
            return None;
        }
        Some(rect.lerp_inside(*pos))
    }

    /// Whether a press at `p` lands on the selected pin, image pin, overlay or title (so a drag moves it).
    fn grabs_selected(&self, view: &View, rect: Rect, p: Pos2) -> bool {
        let Selection::Layer(i) = self.sel else {
            return false;
        };
        let meta = self.project.meta(i);
        if meta.model_attachment.is_some()
            || crate::map_object_path::active(&self.project, i).is_some()
        {
            return false;
        }
        if matches!(self.project.layers.get(i),Some(Layer::Template{content,..}) if content.money_rain().is_some())
        {
            return self
                .money_burst_grip(rect)
                .is_some_and(|center| center.distance(p) <= HIT);
        }
        let on_popup = popup_hit(&self.tex.popup_hits, p)
            .is_some_and(|h| matches!(h, PopupHit::Pin(j) | PopupHit::Card(j) if j == i));
        matches!(
            self.project.layers.get(i),
            Some(
                Layer::Route {
                    screen: Some(_),
                    ..
                } | Layer::Marker { .. }
                    | Layer::Popup { .. }
                    | Layer::Overlay { .. }
                    | Layer::Title { .. }
                    | Layer::TextFx { .. }
                    | Layer::Template { .. }
                    | Layer::Chart { .. }
                    | Layer::Callout { .. }
                    | Layer::Arrow { .. }
            )
        ) && (on_popup || self.pick(view, rect, p) == Some(i))
    }

    fn callout_hit_anchor(&self, i: usize, view: &View, rect: Rect) -> Option<Pos2> {
        if self
            .project
            .meta
            .get(i)
            .is_some_and(|m| !m.motion.is_empty())
        {
            return self.tex.callout_anchors.get(&i).copied();
        }
        let layer = crate::tracking::render_text(&self.project, i, self.playhead, view, rect)?;
        scene::callout_anchor(&layer, view, rect)
    }

    /// Whether a press lands on the selected callout's box (not its point), so a drag moves the box.
    fn grabs_callout_box(&self, view: &View, rect: Rect, p: Pos2) -> bool {
        let Selection::Layer(i) = self.sel else {
            return false;
        };
        if self.project.locked(i)
            || self.project.hidden(i)
            || self.project.meta(i).model_attachment.is_some()
        {
            return false;
        }
        if !matches!(self.project.layers.get(i), Some(Layer::Callout { .. })) {
            return false;
        }
        let on_point = self
            .callout_hit_anchor(i, view, rect)
            .is_some_and(|q| q.distance(p) <= 12.0);
        !on_point && self.tex.title_hit(i, p)
    }

    /// Points, minimum count and closedness of the selected route or region.
    fn editable(&mut self) -> Option<(&mut Vec<LonLat>, usize, bool)> {
        let Selection::Layer(i) = self.sel else {
            return None;
        };
        match self.project.layers.get_mut(i)? {
            Layer::Route {
                points,
                screen: None,
                ..
            } => Some((points, 2, false)),
            Layer::Region(r) if r.surface.is_none() && r.footage.is_none() => {
                r.ring_mut(self.region_ring).map(|points| (points, 3, true))
            }
            _ => None,
        }
    }

    /// Curve handles of the selected route, when it has them.
    fn selected_curve(&mut self) -> Option<&mut Vec<LonLat>> {
        let Selection::Layer(i) = self.sel else {
            return None;
        };
        match self.project.layers.get_mut(i)? {
            Layer::Route {
                curve,
                screen: None,
                ..
            } if !curve.is_empty() => Some(curve),
            Layer::Region(r)
                if r.surface.is_none()
                    && r.footage.is_none()
                    && self.region_ring == 0
                    && !r.curve.is_empty() =>
            {
                Some(&mut r.curve)
            }
            _ => None,
        }
    }

    fn model_path_grip(
        &self,
        view: &View,
        rect: Rect,
        point: Pos2,
    ) -> Option<crate::model_path_edit::Grip> {
        let Selection::Layer(index) = self.sel else {
            return None;
        };
        crate::model_path_edit::at(&self.project, index, self.playhead, view, rect, point)
    }
    fn start_model_path_drag(&mut self, view: &View, rect: Rect, point: Pos2) -> Option<Drag> {
        let mut grip = self.model_path_grip(view, rect, point)?;
        let Selection::Layer(index) = self.sel else {
            return None;
        };
        let owner = self.project.meta(index).id;
        let before = self.project.clone();
        if let crate::model_path_edit::Grip::Midpoint(after) = grip {
            let ll = crate::model_path_edit::authored_point(
                &self.project,
                index,
                self.playhead,
                view,
                to_lonlat(view.unproject((point - rect.min).into())?),
            )?;
            if !crate::model_path_edit::edit(
                &mut self.project,
                index,
                self.playhead,
                crate::model_path_edit::Edit::Insert(after, ll),
            ) {
                return None;
            }
            grip = crate::model_path_edit::Grip::Anchor(after + 1);
        }
        self.playing = false;
        Some(Drag::ModelPath {
            owner,
            grip,
            before,
        })
    }
    fn route_handles(&self, view: &View, rect: Rect) -> Vec<(Handle, Pos2)> {
        let Selection::Layer(index) = self.sel else {
            return vec![];
        };
        if self.point_editing() != Some(index) {
            return vec![];
        }
        let Some(points) =
            crate::frame_route::points(&self.project, index, self.playhead, view, rect)
        else {
            return vec![];
        };
        let mut handles = points
            .iter()
            .enumerate()
            .map(|(i, p)| (Handle::Vertex(i), *p))
            .collect::<Vec<_>>();
        if points.len() < 4096 {
            handles.extend(
                points
                    .windows(2)
                    .enumerate()
                    .map(|(i, p)| (Handle::Mid(i), p[0] + (p[1] - p[0]) * 0.5)),
            );
        }
        handles
    }
    fn alignment_bounds(&self, index: usize, view: &View, frame: Rect) -> Option<Rect> {
        if self.project.hidden(index) {
            return None;
        }
        if matches!(self.project.layers.get(index), Some(Layer::Overlay { .. })) {
            let pose = crate::media_motion::pose(&self.project, index, self.playhead)?;
            if !matches!(pose.as_ref(), Layer::Overlay { media, .. } if media.screen) {
                return None;
            }
            let bounds = Rect::from_points(&scene::overlay_quad(view, frame, &pose)?);
            return (bounds.is_finite() && bounds.is_positive() && frame.intersects(bounds))
                .then_some(bounds);
        }
        let layer = crate::tracking::render_text(&self.project, index, self.playhead, view, frame)?;
        let bounds = match &layer {
            Layer::Title { anchor: None, .. }
            | Layer::TextFx { anchor: None, .. }
            | Layer::Chart { .. }
            | Layer::Template { .. }
            | Layer::Callout { .. } => self.tex.title_hits.iter().find(|(i, _)| *i == index)?.1,
            Layer::Marker {
                screen_anchor: Some(_),
                ..
            } => {
                let (_, outline) = scene::marker_outline(
                    &layer,
                    view,
                    frame,
                    self.playhead,
                    self.project.duration,
                )?;
                Rect::from_points(&outline)
            }
            Layer::Arrow {
                screen: Some(_),
                curve,
                width,
                scale,
                ..
            } => {
                let (a, b) = scene::arrow_layer_ends(&layer, view, frame)?;
                if let Some(bounds) = self.tex.arrow_motion_bounds(self.project.meta(index).id) {
                    bounds
                } else {
                    Rect::from_points(&scene::arrow_curve(a, b, *curve, 0., 1.))
                        .expand(width * frame.height() / 2160. * scale)
                }
            }
            Layer::Route {
                screen: Some(_),
                width,
                scale,
                ..
            } => Rect::from_points(&scene::route_layer_points(view, frame, &layer)?)
                .expand(width * frame.height() / 2160. * scale),
            _ => return None,
        };
        (bounds.is_finite() && bounds.is_positive() && frame.intersects(bounds)).then_some(bounds)
    }

    fn begin_alignment(
        &mut self,
        index: usize,
        view: &View,
        frame: Rect,
        callout_box: bool,
    ) -> Option<crate::alignment::Drag> {
        if !self.alignment_guides
            || (!callout_box
                && matches!(
                    self.project.layers.get(index),
                    Some(Layer::Callout {
                        screen_anchor: None,
                        ..
                    })
                ))
        {
            return None;
        }
        let source = self.alignment_bounds(index, view, frame)?;
        let neighbours = (0..self.project.layers.len())
            .filter(|&i| i != index)
            .filter_map(|i| self.alignment_bounds(i, view, frame));
        let guide = crate::alignment::Drag::new(source, frame, neighbours);
        self.playing = false;
        Some(guide)
    }

    fn arrow_handles(&self, view: &View, rect: Rect) -> Option<(usize, [Pos2; 2])> {
        let Selection::Layer(index) = self.sel else {
            return None;
        };
        if self.project.hidden(index)
            || self.project.locked(index)
            || !matches!(self.project.layers.get(index), Some(Layer::Arrow { .. }))
        {
            return None;
        }
        let layer = crate::tracking::render_text(&self.project, index, self.playhead, view, rect)?;
        let (a, b) = scene::arrow_layer_ends(&layer, view, rect)?;
        Some((index, [a, b]))
    }

    fn route_handle_at(&self, view: &View, rect: Rect, point: Pos2) -> Option<Handle> {
        let handles = self.route_handles(view, rect);
        handles
            .iter()
            .filter(|(h, p)| matches!(h, Handle::Vertex(_)) && p.distance(point) <= HIT)
            .chain(
                handles
                    .iter()
                    .filter(|(h, p)| matches!(h, Handle::Mid(_)) && p.distance(point) <= HIT),
            )
            .next()
            .map(|(h, _)| *h)
    }
    fn start_route_drag(&mut self, view: &View, rect: Rect, point: Pos2) -> Option<Drag> {
        let handle = self.route_handle_at(view, rect, point)?;
        let Selection::Layer(index) = self.sel else {
            return None;
        };
        let before = self.project.clone();
        let vertex = match handle {
            Handle::Vertex(index) => index,
            Handle::Mid(after) => {
                if !crate::frame_route::edit(
                    &mut self.project,
                    index,
                    self.playhead,
                    view,
                    rect,
                    crate::frame_route::Edit::Insert(after, point),
                ) {
                    return None;
                }
                after + 1
            }
        };
        self.playing = false;
        Some(Drag::RouteVertex {
            layer: index,
            vertex,
            time: self.playhead,
            before,
        })
    }

    fn footage_handles(&self, ctx: &egui::Context, view: &View, rect: Rect) -> Vec<(Handle, Pos2)> {
        let Selection::Layer(index) = self.sel else {
            return vec![];
        };
        if self.project.locked(index) || self.project.hidden(index) {
            return vec![];
        }
        let Some(Layer::Region(original)) = self.project.layers.get(index) else {
            return vec![];
        };
        if original.footage.is_none() {
            return vec![];
        }
        let frame = crate::footage_region::editing_frame(ctx, &self.project, index);
        if !frame && !original.vertex_keys.is_empty() {
            return vec![];
        }
        let Some(points) = crate::footage_region::handles(
            &self.project,
            index,
            self.playhead,
            view,
            rect,
            self.region_ring,
        ) else {
            return vec![];
        };
        let mut handles: Vec<_> = points
            .iter()
            .enumerate()
            .filter_map(|(i, p)| Some((Handle::Vertex(i), (*p)?)))
            .collect();
        if !frame && original.vertex_keys.is_empty() && points.len() < 512 {
            handles.extend((0..points.len()).filter_map(|i| {
                Some((
                    Handle::Mid(i),
                    points[i]?.lerp(points[(i + 1) % points.len()]?, 0.5),
                ))
            }));
        }
        handles
    }
    fn footage_handle_at(
        &self,
        ctx: &egui::Context,
        view: &View,
        rect: Rect,
        point: Pos2,
    ) -> Option<Handle> {
        self.footage_handles(ctx, view, rect)
            .into_iter()
            .filter(|(_, p)| p.distance(point) <= HIT)
            .min_by(|(_, a), (_, b)| a.distance_sq(point).total_cmp(&b.distance_sq(point)))
            .map(|(handle, _)| handle)
    }
    fn start_footage_drag(
        &mut self,
        ctx: &egui::Context,
        view: &View,
        rect: Rect,
        point: Pos2,
    ) -> Option<Drag> {
        let handle = self.footage_handle_at(ctx, view, rect, point)?;
        let Selection::Layer(index) = self.sel else {
            return None;
        };
        let before = self.project.clone();
        let frame = crate::footage_region::editing_frame(ctx, &self.project, index);
        let vertex = match handle {
            Handle::Vertex(v) => v,
            Handle::Mid(v) => {
                if !crate::footage_region::insert_vertex(
                    &mut self.project,
                    index,
                    self.region_ring,
                    v,
                    self.playhead,
                    view,
                    rect,
                    point,
                ) {
                    return None;
                }
                v + 1
            }
        };
        self.playing = false;
        Some(Drag::Footage {
            layer: index,
            ring: self.region_ring,
            vertex,
            time: self.playhead,
            frame,
            before,
        })
    }

    fn warp_target(
        &self,
        painter: &Painter,
        view: &View,
        rect: Rect,
    ) -> Option<([Pos2; 4], Option<crate::textfx_warp::Plane>)> {
        if !self.media_warp_edit {
            return None;
        }
        let Selection::Layer(index) = self.sel else {
            return None;
        };
        if self.project.locked(index)
            || self.project.hidden(index)
            || self.project.meta(index).model_attachment.is_some()
            || crate::map_text::active(&self.project, index).is_some()
        {
            return None;
        }
        let layer = self.project.layers.get(index)?;
        let (start, end) = timeline::span(layer, self.project.duration);
        if self.playhead < start || self.playhead >= end {
            return None;
        }
        if let Layer::TextFx { warp, .. } | Layer::Title { warp, .. } = layer {
            let evaluated =
                crate::tracking::render_text(&self.project, index, self.playhead, view, rect)?;
            let timing = self
                .project
                .meta
                .get(index)
                .and_then(|meta| meta.timing.as_ref());
            let plane = if matches!(evaluated, Layer::Title { .. }) {
                scene::title_warp_plane(painter, view, rect, self.playhead, &evaluated, timing)
            } else {
                crate::textfx::warp_plane(painter, view, rect, self.playhead, &evaluated, timing)
            }?;
            return Some((
                plane.quad(warp.as_ref().unwrap_or(&crate::warp::Warp::default())),
                Some(plane),
            ));
        }
        let pose = crate::media_motion::pose(&self.project, index, self.playhead)?;
        Some((scene::overlay_quad(view, rect, &pose)?, None))
    }

    fn start_warp_drag(
        &self,
        painter: &Painter,
        view: &View,
        rect: Rect,
        point: Pos2,
    ) -> Option<Drag> {
        let (quad, text_plane) = self.warp_target(painter, view, rect)?;
        let part = match hit_handle(&quad.map(Some), true, point) {
            Some(Handle::Vertex(i)) => crate::warp::Part::Corner(i),
            Some(Handle::Mid(i)) => crate::warp::Part::Edge(i),
            None if inside(&quad, point) => crate::warp::Part::Plane,
            _ => return None,
        };
        let Selection::Layer(layer) = self.sel else {
            return None;
        };
        let origin = if let Some(plane) = text_plane {
            plane.uv(point)
        } else {
            let pose = crate::media_motion::pose(&self.project, layer, self.playhead)?;
            scene::media_plane_uv(view, rect, &pose, point)?
        };
        Some(Drag::Warp {
            layer,
            part,
            origin,
            text_plane,
            before: self.project.clone(),
        })
    }

    fn mask_handles(&self, view: &View, rect: Rect) -> Option<Vec<Option<Pos2>>> {
        if !self.media_mask_edit {
            return None;
        }
        let Selection::Layer(index) = self.sel else {
            return None;
        };
        if self.project.locked(index)
            || self.project.hidden(index)
            || self.project.meta(index).model_attachment.is_some()
        {
            return None;
        }
        let layer = crate::media_motion::pose(&self.project, index, self.playhead)?;
        let Layer::Overlay {
            media, start, end, ..
        } = layer.as_ref()
        else {
            return None;
        };
        if media.mask.len() < 3 || self.playhead < *start || self.playhead >= *end {
            return None;
        }
        Some(
            media
                .mask
                .iter()
                .map(|uv| scene::media_point(view, rect, &layer, *uv))
                .collect(),
        )
    }
    fn mask_handle_at(&self, view: &View, rect: Rect, point: Pos2) -> Option<Handle> {
        hit_handle(&self.mask_handles(view, rect)?, true, point)
    }
    fn start_mask_drag(&mut self, view: &View, rect: Rect, point: Pos2) -> Option<Drag> {
        let handle = self.mask_handle_at(view, rect, point)?;
        let Selection::Layer(index) = self.sel else {
            return None;
        };
        let pose = crate::media_motion::pose(&self.project, index, self.playhead)?;
        let uv = scene::media_uv_at(view, rect, &pose, point)?;
        let before = self.project.clone();
        let Layer::Overlay { media, .. } = &mut self.project.layers[index] else {
            return None;
        };
        let vertex = match handle {
            Handle::Vertex(index) => index,
            Handle::Mid(index) => {
                if media.mask.len() >= 256 {
                    return None;
                }
                media
                    .mask
                    .insert(index + 1, [uv[0].clamp(0.0, 1.0), uv[1].clamp(0.0, 1.0)]);
                index + 1
            }
        };
        self.playing = false;
        Some(Drag::Mask {
            layer: index,
            vertex,
            before,
        })
    }
    fn delete_mask_at(&mut self, view: &View, rect: Rect, point: Pos2) -> bool {
        let Some(Handle::Vertex(vertex)) = self.mask_handle_at(view, rect, point) else {
            return false;
        };
        let Selection::Layer(index) = self.sel else {
            return false;
        };
        let before = self.project.clone();
        if let Layer::Overlay { media, .. } = &mut self.project.layers[index]
            && media.mask.len() > 3
        {
            media.mask.remove(vertex);
            self.history.commit(before);
        }
        true
    }

    /// Handle knobs of the selected curved route or area on screen: (point index, forward knob, backward knob).
    fn curve_knobs(&self, view: &View, rect: Rect) -> Vec<(usize, Pos2, Pos2)> {
        let Selection::Layer(i) = self.sel else {
            return vec![];
        };
        if self.point_editing() != Some(i) && !self.weather_points(i) {
            return vec![];
        }
        let (points, curve) = match self.project.layers.get(i) {
            Some(Layer::Route {
                points,
                curve,
                screen: None,
                ..
            }) => (points, curve),
            Some(Layer::Region(r))
                if r.surface.is_none() && r.footage.is_none() && self.region_ring == 0 =>
            {
                (&r.points, &r.curve)
            }
            _ => return vec![],
        };
        let reference = points.first().map(|p| to_world(*p)[0]);
        let scr = |ll: LonLat| {
            view.project_connected(&[to_world(ll)], reference)
                .into_iter()
                .next()
                .flatten()
                .map(|s| Pos2::from(s) + rect.min.to_vec2())
        };
        points
            .iter()
            .zip(curve)
            .enumerate()
            .filter(|(_, (_, h))| **h != [0.0, 0.0])
            .filter_map(|(k, (a, h))| {
                Some((
                    k,
                    scr([a[0] + h[0], a[1] + h[1]])?,
                    scr([a[0] - h[0], a[1] - h[1]])?,
                ))
            })
            .collect()
    }

    /// Selected layer's vertices on screen (None where hidden), and whether it is closed.
    fn handle_points(&self, view: &View, rect: Rect) -> Option<(Vec<Option<Pos2>>, bool)> {
        let (screen, closed) = self.handle_screen(view, rect)?;
        // dense traced paths would be a wall of dots; zooming in reveals the rest
        Some((crate::shape_transform::thin(&screen, 10.0), closed))
    }

    /// Every vertex of the selected line or area on screen (None behind the globe).
    fn handle_screen(&self, view: &View, rect: Rect) -> Option<(Vec<Option<Pos2>>, bool)> {
        let Selection::Layer(i) = self.sel else {
            return None;
        };
        if self.point_editing() != Some(i) && !self.weather_points(i) {
            return None;
        }
        let (pts, closed) = match self.project.layers.get(i)? {
            Layer::Route {
                points,
                screen: None,
                ..
            } => (points, false),
            Layer::Region(r)
                if r.surface.is_none()
                    && r.footage.is_none()
                    && r.weather_handles().is_none_or(|handles| {
                        handles && !self.project.locked(i) && !self.project.hidden(i)
                    }) =>
            {
                (r.ring(self.region_ring)?, true)
            }
            _ => return None,
        };
        let screen: Vec<_> =
            view.project_connected(&pts.iter().copied().map(to_world).collect::<Vec<_>>(), None)
                .into_iter()
                .map(|p| p.map(|s| Pos2::from(s) + rect.min.to_vec2()))
                .collect();
        Some((screen, closed))
    }

    fn handle_at(&self, view: &View, rect: Rect, p: Pos2) -> Option<Handle> {
        let (pts, closed) = self.handle_points(view, rect)?;
        match hit_handle(&pts, closed, p)? {
            Handle::Mid(k) => match (pts[k], pts[(k + 1) % pts.len()]) {
                (Some(a), Some(b)) if roomy(&(a, b)) => Some(Handle::Mid(k)),
                _ => None,
            },
            handle => Some(handle),
        }
    }

    // ------------------------------------------------------------ drafts

    fn pen_node(&mut self, view: &View, anchor: Pos2, handle: Vec2) {
        let first = self
            .draft
            .pen
            .first()
            .and_then(|f| view.project(to_world(f.0)));
        // clicking the first node closes an area; a curve line stays open
        if self.tool != Tool::Curve
            && self.draft.pen.len() >= 3
            && first.is_some_and(|f| Pos2::from(f).distance(anchor) <= HIT)
        {
            self.finish_draft();
        } else if let Some(ll) = view.unproject(anchor.into()).map(to_lonlat) {
            self.draft.pen.push((
                ll,
                if handle.length() >= MIN_DRAG {
                    handle
                } else {
                    Vec2::ZERO
                },
            ));
        }
    }

    fn footage_pen_input(
        &mut self,
        ui: &egui::Ui,
        response: &egui::Response,
        view: &View,
        rect: Rect,
    ) {
        use crate::footage_region::{canonical_at, drawing_points};
        let Some(drawing) = &mut self.footage_draw else {
            return;
        };
        let primary = egui::PointerButton::Primary;
        if response.double_clicked_by(primary) {
            self.finish_footage_region();
            return;
        }
        let (origin, tip) =
            ui.input(|input| (input.pointer.press_origin(), input.pointer.latest_pos()));
        let pick = |position| {
            canonical_at(
                &self.project,
                &drawing.binding,
                self.playhead,
                view,
                rect,
                position,
            )
        };
        if response.clicked_by(primary)
            && let Some(position) = tip
        {
            if !drawing.line
                && drawing.points.len() >= 3
                && drawing_points(
                    &self.project,
                    drawing,
                    &drawing.points[..1],
                    self.playhead,
                    view,
                    rect,
                )
                .is_some_and(|first| first[0].distance(position) <= HIT)
            {
                self.finish_footage_region();
            } else if let Some(point) = pick(position) {
                drawing.add_point(point);
            } else {
                self.status = "Choose a point on visible footage with valid tracking.".into();
            }
            return;
        }
        let anchor = response
            .drag_started_by(primary)
            .then(|| origin.and_then(pick))
            .flatten();
        let handle = tip
            .filter(|_| drawing.dragging || anchor.is_some())
            .and_then(pick);
        if let Some(anchor) = anchor {
            drawing.dragging = drawing.add_point(anchor);
        }
        if drawing.dragging
            && let Some(handle) = handle
        {
            drawing.move_handle(handle);
        }
        if response.drag_stopped_by(primary) {
            drawing.dragging = false;
        }
    }

    pub(crate) fn begin_footage_region(&mut self, binding: crate::tracking::Binding) {
        self.set_tool(Tool::Select);
        self.playing = false;
        self.footage_draw = Some(crate::footage_region::Drawing::new(binding, false));
        self.status = "Click for a corner or drag for a curve. Click the first point or press Enter to close.".into();
    }

    pub(crate) fn begin_anchor_fix(&mut self, index: usize) {
        self.set_tool(Tool::Select);
        self.playing = false;
        self.anchor_fix = Some(self.project.meta(index).id);
        self.status = "Click the corrected anchor on the footage. Escape cancels.".into();
    }
    pub(crate) fn begin_footage_line(&mut self, binding: crate::tracking::Binding) {
        self.set_tool(Tool::Select);
        self.playing = false;
        self.footage_draw = Some(crate::footage_region::Drawing::new(binding, true));
        self.status = "Click the footage to draw a line. Enter finishes; Escape cancels.".into();
    }
    pub(crate) fn finish_footage_region(&mut self) {
        let Some(drawing) = self.footage_draw.as_ref() else {
            return;
        };
        if drawing.line {
            let view = self.view(self.map_rect);
            let Some(points) = crate::footage_region::drawing_points(
                &self.project,
                drawing,
                &drawing.path(false),
                self.playhead,
                &view,
                self.map_rect,
            ) else {
                self.status = "Move to a valid tracked source frame before finishing.".into();
                return;
            };
            if points.len() < 2
                || !points.windows(2).any(|p| p[0].distance(p[1]) > 0.01)
                || !self.map_rect.is_positive()
            {
                self.status = "Use at least two distinct points for a line.".into();
                return;
            }
            let frame = points
                .iter()
                .map(|p| {
                    [
                        (p.x - self.map_rect.left()) as f64 / self.map_rect.width() as f64,
                        (p.y - self.map_rect.top()) as f64 / self.map_rect.height() as f64,
                    ]
                })
                .collect::<Vec<_>>();
            if scene::frame_route_center(&frame).is_none() {
                self.status = "The line exceeds the supported frame geometry.".into();
                return;
            }
            let mut layer = Layer::new_route(vec![], false);
            if let Layer::Route {
                screen, start, end, ..
            } = &mut layer
            {
                *screen = Some(frame);
                (*start, *end) = new_span(self.playhead, self.span_limit(), 4.0);
            }
            let before = self.project.clone();
            let mut next = self.project.clone();
            let index = next.layers.len();
            next.insert_layer(index, layer, Default::default());
            if !crate::tracking::attach_text(
                &mut next,
                index,
                drawing.binding.owner,
                drawing.binding.track.clone(),
                self.playhead,
                &view,
                self.map_rect,
            ) {
                self.status = "The line cannot attach at this source frame.".into();
                return;
            }
            self.project = next;
            self.sel = Selection::Layer(index);
            self.history.commit(before);
            self.draft = Draft::default();
            self.set_tool(Tool::Select);
            self.status = "Tracked footage line added.".into();
            return;
        }
        let points = drawing.path(true);
        if drawing.points.len() < 3 || !crate::footage_region::valid_ring(&points) {
            self.status = "Use at least three distinct vertices without crossing edges.".into();
            return;
        }
        if crate::tracking::resolve_projective(&self.project, &drawing.binding, self.playhead)
            .is_none()
        {
            self.status = "Move to a valid tracked source frame before finishing.".into();
            return;
        }
        let drawing = self.footage_draw.take().unwrap();
        let mut r = project::Region::new("Footage region".into(), points);
        r.footage = Some(crate::footage_region::Space::Track);
        (r.exit, r.exit_dur) = (project::ExitFx::None, 1.0);
        (r.start, r.end) = new_span(self.playhead, self.span_limit(), 4.0);
        r.card.show_area = false;
        self.add_layer(Layer::Region(r));
        if let Selection::Layer(index) = self.sel {
            self.project.meta_mut(index).attachment = Some(drawing.binding);
        }
        self.status = "Tracked footage region added.".into();
    }

    pub(crate) fn model_clip_state(&mut self, index: usize) -> crate::model_playback::InfoState {
        let Some(Layer::Model(model)) = self.project.layers.get(index) else {
            return crate::model_playback::InfoState::Ready(Vec::new());
        };
        if let Some(clips) = self.tex.models.clip_info(index, &model.asset) {
            self.model_info.seed(&model.asset, Ok(clips.clone()));
            return crate::model_playback::InfoState::Ready(clips);
        }
        self.model_info.lookup(&model.asset)
    }
    pub(crate) fn model_dimensions_sample(&self, index: usize) -> Option<([glam::Vec3; 2], f64)> {
        if !self.map_rect.is_positive()
            || !matches!(self.project.layers.get(index), Some(Layer::Model(_)))
        {
            return None;
        }
        let view = self.view(self.map_rect);
        let pose =
            crate::model_follow::evaluated(&self.project, index, self.playhead, &view).ok()??;
        let bounds = self
            .tex
            .models
            .pose_bounds(&self.project, index, self.playhead, &pose)?;
        Some((bounds, pose.meters_per_unit))
    }
    pub(crate) fn retry_model_clips(&mut self, index: usize) {
        if let Some(Layer::Model(model)) = self.project.layers.get(index) {
            self.tex.models.invalidate(index);
            self.model_info.retry(&model.asset);
            let _ = self.model_info.lookup(&model.asset);
        }
    }
    pub(crate) fn begin_layer_path(&mut self, index: usize) -> bool {
        if self.project.locked(index) || self.project.hidden(index) {
            return false;
        }
        match self.project.layers.get(index) {
            Some(Layer::Model(_)) => {}
            Some(Layer::Marker { .. } | Layer::Overlay { .. })
                if crate::map_object_path::eligible(&self.project, index) => {}
            Some(Layer::Region(r)) if r.tornado.is_some() => {}
            _ => return false,
        }
        let id = self.project.meta(index).id;
        if id.0 == 0 {
            return false;
        }
        self.set_tool(Tool::Route);
        self.map_tools.cancel_pick();
        self.draft = Draft::default();
        self.drag = None;
        self.layer_path_target = Some(id);
        self.playing = false;
        self.status = "Click map points for the path. Enter finishes; Escape cancels.".into();
        true
    }
    pub(crate) fn begin_layer_curve_path(&mut self, index: usize) -> bool {
        if !self.begin_layer_path(index) {
            return false;
        }
        let owner = self.layer_path_target;
        self.set_tool(Tool::Curve);
        self.layer_path_target = owner;
        self.status =
            "Click corners or drag curve handles for the path. Enter finishes; Escape cancels."
                .into();
        true
    }
    fn finish_layer_path(&mut self) {
        let Some(id) = self.layer_path_target else {
            return;
        };
        let Some(index) = self.project.meta.iter().position(|m| m.id == id) else {
            self.set_tool(Tool::Select);
            self.status = "Path cancelled: target was removed.".into();
            return;
        };
        if self.project.locked(index) {
            self.set_tool(Tool::Select);
            self.status = "Path cancelled: target is locked.".into();
            return;
        }
        if self.project.hidden(index) {
            self.set_tool(Tool::Select);
            self.status = "Path cancelled because the layer is hidden.".into();
            return;
        }
        let view = self.view(self.map_rect);
        let (start, end, offset, old) = match &self.project.layers[index] {
            Layer::Model(model) => {
                let Some(offset) =
                    crate::model_follow::path_offset(&self.project, index, self.playhead, &view)
                else {
                    self.status =
                        "Move the playhead onto visible tracked footage to finish the path.".into();
                    return;
                };
                (
                    model.start,
                    model.end,
                    offset,
                    self.project.meta(index).model_motion.path,
                )
            }
            layer @ (Layer::Marker { .. } | Layer::Overlay { .. })
                if crate::map_object_path::eligible(&self.project, index) =>
            {
                let (start, end) = timeline::span(layer, self.project.duration);
                (
                    start,
                    end,
                    glam::DVec2::ZERO,
                    self.project.meta(index).model_motion.path,
                )
            }
            Layer::Region(r) if let Some(tornado) = &r.tornado => {
                let clock = self.project.meta[index]
                    .animation_span
                    .unwrap_or([r.start, r.end]);
                (
                    0.,
                    clock[1] - clock[0],
                    glam::DVec2::ZERO,
                    tornado.path.clone(),
                )
            }
            _ => {
                self.set_tool(Tool::Select);
                self.status = "Path cancelled because its target changed.".into();
                return;
            }
        };
        let authored = |ll: LonLat| (glam::DVec2::from_array(ll) - offset).to_array();
        let candidate = if self.tool == Tool::Curve {
            let points = self
                .draft
                .pen
                .iter()
                .map(|(p, _)| authored(*p))
                .collect::<Vec<_>>();
            let curve: Option<Vec<LonLat>> = self
                .draft
                .pen
                .iter()
                .map(|(anchor, handle)| {
                    if *handle == Vec2::ZERO {
                        return Some([0., 0.]);
                    }
                    let pixel = view
                        .project_connected(&[to_world(*anchor)], None)
                        .into_iter()
                        .next()
                        .flatten()?;
                    let endpoint =
                        to_lonlat(view.unproject([pixel[0] + handle.x, pixel[1] + handle.y])?);
                    Some([
                        (endpoint[0] - anchor[0] + 180.).rem_euclid(360.) - 180.,
                        endpoint[1] - anchor[1],
                    ])
                })
                .collect();
            match curve {
                Some(curve) => {
                    let mut route = Layer::new_route(points, false);
                    if let Layer::Route { curve: c, .. } = &mut route {
                        *c = curve;
                    }
                    crate::motion_path::from_route(&route, start, end)
                }
                None => Err(
                    "Keep all curve anchors and handles on the visible map before finishing."
                        .into(),
                ),
            }
        } else {
            crate::motion_path::Path::new(
                self.draft.pts.iter().copied().map(authored).collect(),
                start,
                end,
            )
        };
        let path = match candidate {
            Ok(path) => path,
            Err(error) => {
                self.status = error;
                return;
            }
        };
        let path = if let Some(old) = old {
            crate::motion_path::Path {
                points: path.points,
                curve: path.curve,
                ..old
            }
        } else {
            path
        };
        // Preserve timing when redrawing an existing path.
        if !path.valid() {
            self.status = "Fix the existing path settings before replacing its geometry.".into();
            return;
        }
        let before = self.project.clone();
        if let Layer::Region(r) = &mut self.project.layers[index]
            && let Some(tornado) = &mut r.tornado
        {
            tornado.path = Some(path);
        } else if matches!(
            self.project.layers[index],
            Layer::Marker { .. } | Layer::Overlay { .. }
        ) {
            if !crate::map_object_path::install(&mut self.project, index, path) {
                self.status = "Cannot apply this path to the layer.".into();
                return;
            }
        } else {
            self.project.meta_mut(index).model_motion.path = Some(path);
        }
        self.history.commit(before);
        self.sel = Selection::Layer(index);
        self.set_tool(Tool::Select);
        self.status = "Path updated.".into();
    }
    fn finish_draft(&mut self) {
        if self.surface_region.is_some() {
            if let Err(e) = self.finish_surface_region() {
                self.status = e.to_string();
            }
            return;
        }
        if self.layer_path_target.is_some() && matches!(self.tool, Tool::Route | Tool::Curve) {
            self.finish_layer_path();
            return;
        }
        if self.footage_draw.is_some() {
            self.finish_footage_region();
            return;
        }

        let pts = std::mem::take(&mut self.draft.pts);
        match self.tool {
            Tool::Route if pts.len() >= 2 => self.add_route(pts),
            Tool::Region(Shape::Polygon) if pts.len() >= 3 => self.add_region(pts),
            Tool::Region(Shape::Pen) | Tool::Curve => {
                let view = self.view(self.map_rect);
                let nodes: Option<Vec<(Pos2, Vec2)>> = self
                    .draft
                    .pen
                    .iter()
                    .map(|(ll, h)| view.project(to_world(*ll)).map(|s| (Pos2::from(s), *h)))
                    .collect();
                match nodes {
                    Some(n) if self.tool == Tool::Curve && n.len() >= 2 => {
                        // keep only the clicked anchors; handles become lon/lat offsets, the line is drawn from them
                        let anchors: Vec<LonLat> =
                            self.draft.pen.iter().map(|(ll, _)| *ll).collect();
                        let curve = n.iter().zip(&anchors).map(|((p, h), ll)| {
                            match view.unproject((*p + *h).into()) {
                                Some(w) if *h != Vec2::ZERO => {
                                    let e = to_lonlat(w);
                                    [e[0] - ll[0], e[1] - ll[1]]
                                }
                                _ => [0.0, 0.0],
                            }
                        });
                        let curve: Vec<LonLat> = curve.collect();
                        self.draft.pen.clear();
                        let mut l = Layer::new_route(anchors, false);
                        self.tool_defaults.apply(&mut l);
                        if let Layer::Route {
                            curve: c,
                            start,
                            end,
                            ..
                        } = &mut l
                        {
                            *c = curve;
                            (*start, *end) = new_span(self.playhead, self.span_limit(), 10.0);
                        }
                        self.add_layer(l);
                    }
                    Some(n) if self.tool != Tool::Curve && n.len() >= 3 => {
                        // like the curve line: keep the clicked corners and their handles; the outline is drawn from them
                        let anchors: Vec<LonLat> =
                            self.draft.pen.iter().map(|(ll, _)| *ll).collect();
                        let curve: Vec<LonLat> = n
                            .iter()
                            .zip(&anchors)
                            .map(|((p, h), ll)| match view.unproject((*p + *h).into()) {
                                Some(w) if *h != Vec2::ZERO => {
                                    let e = to_lonlat(w);
                                    [e[0] - ll[0], e[1] - ll[1]]
                                }
                                _ => [0.0, 0.0],
                            })
                            .collect();
                        self.draft.pen.clear();
                        let k = self.project.layers.len();
                        self.add_region(anchors);
                        if let Some(Layer::Region(r)) = self.project.layers.get_mut(k) {
                            r.curve = curve;
                        }
                    }
                    _ => {}
                }
            }
            _ => self.draft.pts = pts, // too few points: keep drawing
        }
    }

    fn add_chart(&mut self, pos: [f32; 2], size: [f32; 2]) {
        let mut l = Layer::new_chart(pos, size);
        self.tool_defaults.apply(&mut l);
        let (start, end) = new_span(self.playhead, self.span_limit(), 6.0);
        timeline::set_span(&mut l, start, end);
        self.add_layer(l);
    }

    /// Amenity library, shown while the Amenity tool is on: search, category, and the icon to place.
    fn amenity_window(&mut self, ctx: &egui::Context) {
        if self.tool != Tool::Amenity || self.amenity_drawer_hidden {
            return;
        }
        let id = egui::Id::unique("amenity_gallery");
        let mut filter = crate::gallery::Filter::load(ctx, id);
        let mut animated = ctx
            .data(|d| d.get_temp::<Option<bool>>(id.with("animated")))
            .flatten();
        let mut open = true;
        let current = self.amenity;
        let mut picked = None;
        crate::gallery::window(
            ctx,
            "Icon library",
            id.with("window"),
            &mut open,
            self.canvas_rect,
            |ui| {
                let mut changed = crate::gallery::header(
                    ui,
                    &mut filter,
                    "Search icons",
                    crate::amenities::CATEGORIES,
                );
                let before = animated;
                crate::inspector::chips(
                    ui,
                    &mut animated,
                    &[
                        (None, "All"),
                        (Some(false), "Icons"),
                        (Some(true), "Animated"),
                    ],
                );
                changed |= animated != before;
                let category = filter.category.map(|i| crate::amenities::CATEGORIES[i]);
                let found = crate::map_objects::library(&filter.query, category, animated);
                if found.is_empty() && crate::gallery::no_matches(ui, &mut filter) {
                    animated = None;
                }
                picked = crate::gallery::icon_cards(
                    ui,
                    "amenity_grid",
                    changed,
                    &found,
                    |a| a.key,
                    |a| a.name,
                    |a| a.key == current,
                )
                .map(|i| found[i].key);
            },
        );
        filter.store(ctx, id);
        ctx.data_mut(|d| d.insert_temp(id.with("animated"), animated));
        if let Some(key) = picked {
            self.amenity = key;
        }
        if !open && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.set_tool(Tool::Select);
        } else if !open {
            self.amenity_drawer_hidden = true;
        }
    }

    /// Text FX picker: search, then click a live thumbnail to add that style in the middle of the frame.
    /// The Templates drawer: tabs for text effects (titles), intros and motion templates. Picking a
    /// card adds it at the playhead and closes the drawer.
    pub(crate) fn templates_window(&mut self, ctx: &egui::Context) {
        if self.tool != Tool::TextFx {
            return;
        }
        let tab_id = egui::Id::unique("templates_tab");
        let mut tab: TemplateTab = ctx.data(|d| d.get_temp(tab_id)).unwrap_or_default();
        let mut open = true;
        let (mut title, mut scene) = (None, None);
        let t = (ctx.input(|i| i.time) as f32 % 3.5) + 0.2;
        crate::gallery::window(
            ctx,
            "Templates",
            egui::Id::unique("templates_drawer"),
            &mut open,
            self.canvas_rect,
            |ui| {
                crate::inspector::chips(
                    ui,
                    &mut tab,
                    &[
                        (TemplateTab::Titles, "Titles"),
                        (TemplateTab::Intros, "Intros"),
                        (TemplateTab::Motion, "Motion"),
                    ],
                );
                ui.add_space(4.0);
                match tab {
                    TemplateTab::Titles => title = self.text_fx_body(ui, t),
                    TemplateTab::Intros => scene = crate::templates::intro::gallery_body(ui),
                    TemplateTab::Motion => {
                        scene = crate::templates::gallery_body(ui, &self.template_library)
                    }
                }
            },
        );
        ctx.data_mut(|d| d.insert_temp(tab_id, tab));
        if let Some(p) = title {
            let mut l = p.layer();
            let (start, end) = new_span(self.playhead, self.span_limit(), 5.0);
            timeline::set_span(&mut l, start, end);
            self.add_layer(l);
            self.set_tool(Tool::Select);
        } else if let Some(scene) = scene {
            self.add_layer(scene.layer());
            self.set_tool(Tool::Select);
        } else if !open {
            self.set_tool(Tool::Select);
        }
    }

    /// The Titles tab: text effect styles as live cards.
    fn text_fx_body(&self, ui: &mut egui::Ui, t: f32) -> Option<crate::textfx_catalog::Entry> {
        let id = egui::Id::unique("text_fx_search");
        let mut filter = crate::gallery::Filter::load(ui.ctx(), id);
        let families: Vec<&str> = project::TEXT_FX.iter().map(|preset| preset.name).collect();
        let changed = crate::gallery::header(
            ui,
            &mut filter,
            "Search titles (e.g. gold, neon, 3D)",
            &families,
        );
        let family = filter.category.map(|i| project::TEXT_FX[i].style);
        let list = crate::textfx_catalog::entries(&filter.query, family);
        let mut picked = None;
        if list.is_empty() {
            crate::gallery::no_matches(ui, &mut filter);
        } else {
            let card = |p: &crate::textfx_catalog::Entry| crate::gallery::Card {
                name: p.name(),
                selected: false,
                enabled: true,
                favorite: None,
            };
            let ctx = ui.ctx().clone();
            picked = crate::gallery::grid(
                ui,
                "text_fx_grid",
                changed,
                &list,
                |p| card(p),
                |painter, stage, p| {
                    let height = (stage.height() * 1.6).min(stage.width() * 0.84);
                    let frame =
                        Rect::from_center_size(stage.center(), vec2(height * 16.0 / 9.0, height));
                    let mut preview = p.layer();
                    timeline::set_span(&mut preview, 0.0, 100.0);
                    let t = crate::gallery::card_time(&ctx, t, 2.0);
                    crate::textfx::paint(painter, &self.view(frame), frame, t, &preview);
                },
            )
            .map(|i| list[i]);
        }
        filter.store(ui.ctx(), id);
        picked
    }

    /// Callout library: pick a look from live thumbnails, then click the map to place it. With
    /// `callout_restyle` set it gives the selected callout the picked look instead.
    fn callout_window(&mut self, ctx: &egui::Context) {
        let restyle = self.callout_restyle;
        if !restyle && (self.tool != Tool::Callout || self.callout_preset.is_some()) {
            return;
        }
        let mut open = true;
        let t = (ctx.input(|i| i.time) as f32 % 3.5) + 0.2;
        let title = if restyle {
            "Change callout style"
        } else {
            "Callout styles"
        };
        let id = egui::Id::unique("callout_gallery");
        let mut picked = None;
        crate::gallery::window(
            ctx,
            title,
            id.with("window"),
            &mut open,
            self.canvas_rect,
            |ui| {
                let groups: Vec<&str> = project::CalloutGroup::ALL
                    .iter()
                    .map(|g| g.name())
                    .collect();
                let mut filter = crate::gallery::Filter::load(ui.ctx(), id);
                let changed = crate::gallery::header(
                    ui,
                    &mut filter,
                    "Search callouts (photo, price, glass)",
                    &groups,
                );
                let list: Vec<(usize, &project::CalloutPreset)> = project::CALLOUTS
                    .iter()
                    .enumerate()
                    .filter(|(_, p)| {
                        let g = p.style.group();
                        filter
                            .category
                            .is_none_or(|c| project::CalloutGroup::ALL[c] == g)
                            && crate::gallery::matches(&filter.query, p.name, g.name(), p.tags)
                    })
                    .collect();
                if list.is_empty() {
                    crate::gallery::no_matches(ui, &mut filter);
                }
                filter.store(ui.ctx(), id);
                let card = |(_, p): &(usize, &project::CalloutPreset)| crate::gallery::Card {
                    name: p.name,
                    selected: false,
                    enabled: true,
                    favorite: None,
                };
                picked = crate::gallery::grid(
                    ui,
                    "callout_grid",
                    changed,
                    &list,
                    |item| card(item),
                    |painter, stage, (_, p)| {
                        painter.rect_filled(stage, 0.0, Color32::from_rgb(0x0d, 0x0f, 0x14));
                        // a 1080p frame scaled into the card, the callout drawn large and centred with its line
                        let mut l = Layer::new_callout_from(p, [0.0, 0.0]);
                        timeline::set_span(&mut l, 0.0, 100.0);
                        if let Layer::Callout { size, .. } = &mut l {
                            *size = 66.0;
                        }
                        let fh = stage.height() * 2.6;
                        let s = fh / 1080.0;
                        let frame = Rect::from_center_size(
                            stage.center() - vec2(p.offset[0], p.offset[1]) * s / 2.0,
                            vec2(fh * 16.0 / 9.0, fh),
                        );
                        let camera = Camera {
                            center: [0.0, 0.0],
                            zoom: 3.0,
                            bearing: 0.0,
                            pitch: 0.0,
                        };
                        let view = View::new(&camera, frame.size().into(), false);
                        let t = crate::gallery::card_time(ctx, t, 2.0);
                        if p.style.group() == project::CalloutGroup::Basic {
                            scene::paint_callout(painter, &view, frame, t, &l);
                        } else {
                            crate::callout::paint(painter, &view, frame, t, &l, None);
                        }
                    },
                )
                .map(|k| list[k].0);
            },
        );
        match picked {
            Some(i) if restyle => {
                if let Selection::Layer(j) = self.sel
                    && matches!(self.project.layers.get(j), Some(Layer::Callout { .. }))
                {
                    let before = self.project.clone();
                    self.project.layers[j].restyle_callout(&project::CALLOUTS[i]);
                    self.history.commit(before);
                }
                self.callout_restyle = false;
            }
            Some(i) => self.callout_preset = Some(i),
            None if !open => {
                if restyle {
                    self.callout_restyle = false;
                } else {
                    self.set_tool(Tool::Select);
                }
            }
            None => {}
        }
    }

    /// Chart dialog: pick a style from live thumbnails, fill in the data, watch the preview, add it.
    fn chart_window(&mut self, ctx: &egui::Context) {
        if self.tool != Tool::Chart {
            self.chart_draft = None;
            return;
        }
        let map = self.canvas_rect;
        let [width, height] = self.project.export.size();
        let aspect = width as f32 / height as f32;
        let (layer, t, playing) = self
            .chart_draft
            .get_or_insert_with(|| (Layer::new_chart([0.5, 0.5], [0.44, 0.4]), 0.0, true));
        let (mut add, mut open) = (false, true);
        let loop_len = scene::CHART_IN + 2.5;
        if *playing {
            *t += ctx.input(|i| i.stable_dt).min(0.1);
            if *t > loop_len {
                *t = 0.0;
            }
            ctx.request_repaint();
        }
        crate::gallery::window(
            ctx,
            "Chart",
            egui::Id::unique("chart_drawer"),
            &mut open,
            map,
            |ui| {
                let snapshot = layer.clone();
                let Layer::Chart {
                    chart_type,
                    title,
                    labels,
                    series,
                    background,
                    text_color,
                    size,
                    diagram,
                    text_style,
                    ..
                } = layer
                else {
                    return;
                };
                // everything scrolls except the add button pinned under it
                egui::ScrollArea::vertical()
                    .id_salt("chart_drawer_scroll")
                    .max_height(ui.available_height() - 44.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        const GROUPS: [&str; 3] = ["Basic", "Diagram", "Over footage"];
                        let gallery_id = egui::Id::unique("chart_gallery");
                        let mut filter = crate::gallery::Filter::load(ui.ctx(), gallery_id);
                        let changed =
                            crate::gallery::header(ui, &mut filter, "Search chart styles", &GROUPS);
                        let kinds: Vec<(ChartKind, &str)> = [
                            &ChartKind::BASIC[..],
                            &ChartKind::DIAGRAMS[..],
                            &ChartKind::OVER_FOOTAGE[..],
                        ]
                        .into_iter()
                        .enumerate()
                        .filter(|(group, _)| filter.category.is_none_or(|c| c == *group))
                        .flat_map(|(group, list)| list.iter().map(move |kind| (group, *kind)))
                        .filter(|(group, (_, name))| {
                            crate::gallery::matches(&filter.query, name, GROUPS[*group], "")
                        })
                        .map(|(_, kind)| kind)
                        .collect();
                        if kinds.is_empty() {
                            crate::gallery::no_matches(ui, &mut filter);
                        }
                        let current = *chart_type;
                        let picked = ui
                            .allocate_ui(vec2(ui.available_width(), 230.0), |ui| {
                                crate::gallery::grid(
                                    ui,
                                    "chart_style_grid",
                                    changed,
                                    &kinds,
                                    |(kind, name)| crate::gallery::Card {
                                        name,
                                        selected: *kind == current,
                                        enabled: true,
                                        favorite: None,
                                    },
                                    |painter, stage, (kind, _)| {
                                        let mut thumb = Layer::new_chart([0.5, 0.5], [0.44, 0.4]);
                                        if let Layer::Chart {
                                            chart_type: c,
                                            title: tt,
                                            labels: l,
                                            series: s,
                                            background: bg,
                                            text_color: tc,
                                            ..
                                        } = &mut thumb
                                        {
                                            (*c, *tt, *l, *s, *bg, *tc) = (
                                                *kind,
                                                String::new(),
                                                labels.clone(),
                                                series.clone(),
                                                [0; 4],
                                                *text_color,
                                            );
                                        }
                                        let rect = stage.shrink(6.);
                                        let rect = kind.diagram_ratio().map_or(rect, |ratio| {
                                            crate::chart_diagram::fit(rect, ratio)
                                        });
                                        let time = if kind.diagram_ratio().is_some() {
                                            3.5
                                        } else {
                                            scene::CHART_IN + 0.5
                                        };
                                        scene::chart_preview(painter, rect, time, &thumb);
                                    },
                                )
                            })
                            .inner;
                        filter.store(ui.ctx(), gallery_id);
                        if let Some(i) = picked {
                            let kind = kinds[i].0;
                            if *chart_type != kind {
                                *chart_type = kind;
                                crate::chart_diagram::select(kind, size, diagram, aspect);
                                if kind.diagram_ratio().is_some() && text_style.font.is_empty() {
                                    text_style.font = "Inter".into();
                                }
                                if kind == ChartKind::Calendar && title == "Chart" {
                                    title.clear();
                                }
                            }
                            *t = 0.0;
                        }
                        ui.add_space(8.0);
                        // live preview above the data, scrubbable
                        let w = ui.available_width();
                        let (r, _) =
                            ui.allocate_exact_size(vec2(w, (w * 0.62).round()), Sense::hover());
                        ui.painter()
                            .rect_filled(r, 8.0, crate::theme::STAGE);
                        let preview = r.shrink(12.);
                        let preview = match &snapshot {
                            Layer::Chart {
                                chart_type, size, ..
                            } if chart_type.diagram_ratio().is_some() => {
                                crate::chart_diagram::fit(preview, size[1] / (size[0] * aspect))
                            }
                            _ => preview,
                        };
                        scene::chart_preview(ui.painter(), preview, *t, &snapshot);
                        ui.horizontal(|ui| {
                            let tip = if *playing { "Pause" } else { "Play" };
                            if icon_button(ui, if *playing { icon::PAUSE } else { icon::PLAY }, tip)
                                .clicked()
                            {
                                *playing = !*playing;
                            }
                            crate::theme::slider(
                                ui,
                                egui::Slider::new(t, 0.0..=loop_len).show_value(false),
                            );
                        });
                        ui.add_space(8.0);
                        ui.scope(|ui| {
                            ui.label(if *chart_type == ChartKind::Calendar {
                                "Header bar text"
                            } else {
                                "Title"
                            });
                            ui.add(egui::TextEdit::singleline(title).desired_width(f32::INFINITY));
                            ui.label("Data");
                            if chart_type.diagram_ratio().is_some() {
                                crate::chart_diagram::controls(ui, *chart_type, diagram);
                            } else {
                                crate::chart_table::editor(ui, labels, series, *chart_type);
                            }
                            crate::inspector::chart_look(ui, background, text_color);
                            if chart_type.diagram_ratio().is_none()
                                && let Some(s0) = series.first_mut()
                            {
                                ui.horizontal(|ui| {
                                    let mut c = [s0.color[0], s0.color[1], s0.color[2]];
                                    if crate::theme::colour_button_srgb(ui, &mut c).changed() {
                                        s0.color = [c[0], c[1], c[2], 255];
                                    }
                                    ui.label("Accent colour");
                                });
                            }
                        });
                    });
                ui.separator();
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::Button::new(egui::RichText::new("Add to the timeline").strong())
                                .fill(ui.visuals().selection.bg_fill),
                        )
                        .clicked()
                    {
                        add = true;
                    }
                });
            },
        );
        if add && let Some((mut l, ..)) = self.chart_draft.take() {
            let diagram = matches!(&l, Layer::Chart { chart_type, .. } if chart_type.diagram_ratio().is_some());
            let (start, end) = new_span(
                self.playhead,
                self.span_limit(),
                if diagram { 5. } else { 6. },
            );
            timeline::set_span(&mut l, start, end);
            self.add_layer(l);
            self.set_tool(Tool::Select);
        } else if !open {
            self.set_tool(Tool::Select);
        }
    }

    fn add_route(&mut self, pts: Vec<LonLat>) {
        let mut l = Layer::new_route(pts, false);
        self.tool_defaults.apply(&mut l);
        if let Layer::Route { start, end, .. } = &mut l {
            (*start, *end) = new_span(self.playhead, self.span_limit(), 10.0);
        }
        self.add_layer(l);
    }

    fn add_region(&mut self, pts: Vec<LonLat>) {
        if pts.len() < 3 {
            return;
        }
        let n = self
            .project
            .layers
            .iter()
            .filter(|l| matches!(l, Layer::Region(_)))
            .count()
            + 1;
        let mut r = Region::new(format!("Area {n}"), pts);
        (r.fill, r.border) = (self.tool_defaults.fill, self.tool_defaults.border);
        (r.start, r.end) = new_span(self.playhead, self.span_limit(), 5.0);
        self.add_layer(Layer::Region(r));
        if let Some(Layer::Region(r)) = self.project.layers.last()
            && let Some(lightning) = &r.lightning
            && let Some(t) = lightning.test_time(r.start, [r.start, r.end], self.playhead)
        {
            self.playhead = t;
        }
    }

    /// How far new items may reach: anywhere when the length follows the content, else the video's end.
    fn span_limit(&self) -> f32 {
        if self.project.auto_duration {
            self.project.duration.max(self.playhead + 10.0)
        } else {
            self.project.duration
        }
    }

    fn start_model_import(&mut self, path: PathBuf, ctx: &egui::Context) {
        if path
            .extension()
            .is_some_and(crate::model3d::archive::is_archive_extension)
        {
            match crate::model3d::archive::Picker::start(path, ctx.clone()) {
                Ok(picker) => self.model_archive = Some(picker),
                Err(error) => self.status = format!("Could not read model archive: {error:#}"),
            }
        } else {
            self.model_import = Some(crate::model3d::ImportJob::start(path));
            self.status = "Importing model…".into();
        }
    }

    fn model_import_busy(&self) -> bool {
        self.model_import.is_some() || self.model_archive.is_some()
    }

    fn choose_model_file(&mut self, ctx: &egui::Context) {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("3D models", &crate::model3d::IMPORT_EXTENSIONS)
            .pick_file()
        {
            self.start_model_import(path, ctx);
        }
    }

    fn model_library_window(&mut self, ctx: &egui::Context) {
        use crate::model3d::library::Action;
        let busy = self.model_import_busy();
        match self.model_library.show(ctx, busy, self.map_rect) {
            Some(Action::Add(preset)) => {
                self.model_import = Some(crate::model3d::ImportJob::preset(preset));
                self.status = format!("Adding {}…", preset.name());
            }
            Some(Action::Import) => self.choose_model_file(ctx),
            None => {}
        }
    }

    fn model_archive_window(&mut self, ctx: &egui::Context) {
        use crate::model3d::archive::Action;
        let Some(picker) = &mut self.model_archive else {
            return;
        };
        if let Some(action) = picker.show(ctx) {
            let picker = self.model_archive.take().unwrap();
            if let Action::Import(index) = action {
                self.model_import = picker.import(index);
                self.status = "Importing model from archive…".into();
                ctx.request_repaint();
            }
        }
    }

    fn finish_model_import(
        &mut self,
        result: anyhow::Result<(
            openmapvideo_model3d::model_asset::Asset,
            openmapvideo_model3d::model_asset::Model,
        )>,
    ) {
        match result {
            Ok((asset, model)) => {
                let view = self.view(self.map_rect);
                self.add_layer(Layer::Model(crate::model3d::Layer::at_anchor(
                    asset,
                    &model,
                    self.cam.center,
                    &view,
                    self.map_rect,
                )));
                self.status = "Model imported. Adjust its settings in the inspector.".into();
            }
            Err(error) => self.status = format!("Model import failed: {error:#}"),
        }
    }

    fn add_layer(&mut self, l: Layer) {
        self.add_layers(l, std::iter::empty());
    }

    /// Weather for a drawn area. A plain area becomes its first weather layer; other kinds get layers on the same footprint.
    pub(crate) fn add_area_weather(&mut self, i: usize, drawing: crate::weather::Drawing) {
        let Some(Layer::Region(footprint)) = self.project.layers.get(i).cloned() else {
            return;
        };
        let Some((_, radius)) = crate::weather::radius_frame(&footprint) else {
            return;
        };
        let number = self
            .project
            .layers
            .iter()
            .filter(|l| matches!(l, Layer::Region(_)))
            .count()
            + 1;
        let mut layers = drawing
            .regions(
                &footprint,
                number,
                self.project.next_layer_id as u32,
                radius,
            )
            .into_iter()
            .map(Layer::Region);
        let Some(first) = layers.next() else { return };
        let before = self.project.clone();
        let target = if footprint.weather_kind().is_none() {
            self.project.layers[i] = first;
            i
        } else {
            self.project.layers.push(first);
            self.project.layers.len() - 1
        };
        self.project.layers.extend(layers);
        self.project.ensure_ids();
        self.history.commit(before);
        self.sel = Selection::Layer(target);
        self.region_ring = 0;
        if let Some(Layer::Region(r)) = self.project.layers.last()
            && let Some(lightning) = &r.lightning
            && let Some(t) = lightning.test_time(r.start, [r.start, r.end], self.playhead)
        {
            self.playhead = t;
        }
        self.status = format!("{} added to the area.", drawing.name());
    }

    fn add_layers(&mut self, mut l: Layer, companions: impl Iterator<Item = Layer>) {
        let before = self.project.clone();
        self.playhead = place_visible(&mut l, self.playhead, self.span_limit());
        let (start, end) = timeline::span(&l, self.span_limit());
        self.project.layers.push(l);
        self.project.layers.extend(companions.map(|mut layer| {
            timeline::set_span(&mut layer, start, end);
            layer
        }));
        self.project.ensure_ids();
        self.history.commit(before);
        self.sel = Selection::Layer(self.project.layers.len() - 1);
        self.draft = Draft::default();
        // back to Select so the next click edits the new item instead of adding another
        self.set_tool(Tool::Select);
    }

    // ------------------------------------------------------------ editor overlay painting

    fn paint_edit(&self, painter: &Painter, rect: Rect, pointer: Option<Pos2>) {
        let view = self.view(rect);
        let off = rect.min.to_vec2();
        self.paint_surface_region(painter, rect, pointer);
        if self.alignment_guides
            && let Some(
                Drag::Move {
                    alignment: Some(guide),
                    ..
                }
                | Drag::Offset {
                    alignment: Some(guide),
                    ..
                },
            ) = &self.drag
        {
            guide.paint(painter, rect);
        }
        if let Selection::Layer(index) = self.sel
            && let Ok(Some(model)) =
                crate::model_follow::evaluated(&self.project, index, self.playhead, &view)
            && let Some(bounds) = self.tex.models.hit_rect_project(
                &self.project,
                index,
                self.playhead,
                rect,
                &view,
                &model,
            )
        {
            painter.rect_stroke(
                bounds.expand(3.),
                0.,
                Stroke::new(1.5, Color32::LIGHT_BLUE),
                egui::StrokeKind::Outside,
            );
        }
        if let Selection::Layer(index) = self.sel
            && matches!(self.tool, Tool::Select | Tool::Pan)
        {
            crate::model_path_edit::paint(
                painter,
                &self.project,
                index,
                self.playhead,
                &view,
                rect,
            );
            if pointer.is_some_and(|point| {
                crate::model_path_edit::at(&self.project, index, self.playhead, &view, rect, point)
                    .is_some()
            }) {
                painter
                    .ctx()
                    .set_cursor_icon(egui::CursorIcon::PointingHand);
            }
        }
        for (handle, p) in self
            .footage_handles(painter.ctx(), &view, rect)
            .into_iter()
            .chain(self.route_handles(&view, rect))
        {
            let mid = matches!(handle, Handle::Mid(_));
            painter.circle(
                p,
                if mid { 3.0 } else { 5.0 },
                if mid {
                    Color32::from_white_alpha(100)
                } else {
                    Color32::WHITE
                },
                Stroke::new(1.0, Color32::from_rgb(40, 140, 240)),
            );
            if pointer.is_some_and(|q| q.distance(p) <= HIT) {
                painter
                    .ctx()
                    .set_cursor_icon(egui::CursorIcon::PointingHand);
            }
        }
        if matches!(self.tool, Tool::Pan | Tool::Select)
            && let Some((_, ends)) = self.arrow_handles(&view, rect)
        {
            for p in ends.into_iter().filter(|p| rect.contains(*p)) {
                painter.circle(
                    p,
                    5.,
                    Color32::WHITE,
                    Stroke::new(1., Color32::from_rgb(40, 140, 240)),
                );
                if pointer.is_some_and(|q| q.distance(p) <= HIT) {
                    painter
                        .ctx()
                        .set_cursor_icon(egui::CursorIcon::PointingHand);
                }
            }
        }
        if let Some(target) = self.anchor_fix
            && let Some(index) = self.project.meta.iter().position(|meta| meta.id == target)
            && let Some(binding) = self.project.meta(index).attachment
            && let Some((owner, sample)) =
                crate::tracking::resolve(&self.project, &binding, self.playhead)
            && let Some(source) = crate::media_motion::pose(&self.project, owner, self.playhead)
            && let Some(pose) = crate::tracking::screen_pose(
                &view,
                rect,
                source.as_ref(),
                sample.pose,
                binding.offset,
            )
        {
            let point = rect.min + vec2(pose.center[0], pose.center[1]) * rect.size();
            painter.circle_stroke(point, 8.0, Stroke::new(2.0, AMBER));
        }
        if let Some(drawing) = &self.footage_draw {
            let project_points = |points: &[[f64; 2]]| {
                crate::footage_region::drawing_points(
                    &self.project,
                    drawing,
                    points,
                    self.playhead,
                    &view,
                    rect,
                )
            };
            if let Some(anchors) = project_points(&drawing.points) {
                for &point in &anchors {
                    painter.circle_filled(point, 4.0, Color32::LIGHT_GREEN);
                }
                let cursor = pointer.filter(|p| rect.contains(*p));
                let closes = !drawing.line
                    && !drawing.dragging
                    && anchors.len() >= 3
                    && cursor.is_some_and(|position| anchors[0].distance(position) <= HIT);
                if let Some(mut path) = project_points(&drawing.path(closes)) {
                    if closes {
                        path.push(anchors[0]);
                    } else if !drawing.dragging
                        && let Some(cursor) = cursor
                    {
                        path.push(cursor);
                    }
                    if path.len() > 1 {
                        painter.add(egui::Shape::line(
                            path,
                            Stroke::new(2.0, Color32::LIGHT_GREEN),
                        ));
                    }
                }
                if let Some(tangent) = drawing.active_tangent()
                    && let Some(tips) = project_points(&tangent)
                {
                    painter.line_segment([tips[0], tips[1]], Stroke::new(1.0, Color32::LIGHT_BLUE));
                    for tip in tips {
                        painter.circle_filled(tip, 3.0, Color32::LIGHT_BLUE);
                    }
                }
            }
        }

        if let Selection::Layer(index) = self.sel
            && !self.project.hidden(index)
            && self.project.meta(index).model_attachment.is_none()
            && let Some(pose) = crate::media_motion::pose(&self.project, index, self.playhead)
            && let layer @ Layer::Overlay {
                media,
                start,
                end,
                aspect,
                ..
            } = pose.as_ref()
            && self.playhead >= *start
            && self.playhead < *end
            && let Some(video) = &media.video
        {
            let time = video.source_time(*start, self.playhead);
            if let Some(config) = painter.ctx().data(|data| {
                data.get_temp::<crate::motion_analysis::Settings>(egui::Id::unique((
                    "analysis-region",
                    self.project.meta(index).id.0,
                )))
            }) {
                let r = config.region;
                let points: Option<Vec<_>> =
                    [[r[0], r[1]], [r[2], r[1]], [r[2], r[3]], [r[0], r[3]]]
                        .iter()
                        .map(|p| {
                            scene::media_point(
                                &view,
                                rect,
                                layer,
                                [
                                    (p[0] - media.crop[0]) / (media.crop[2] - media.crop[0]),
                                    (p[1] - media.crop[1]) / (media.crop[3] - media.crop[1]),
                                ],
                            )
                        })
                        .collect();
                if let Some(points) = points {
                    let at = points[0];
                    painter.add(egui::Shape::closed_line(
                        points,
                        Stroke::new(1.5, Color32::LIGHT_GREEN),
                    ));
                    painter.text(
                        at,
                        egui::Align2::LEFT_BOTTOM,
                        "Analysis region",
                        egui::FontId::proportional(12.0),
                        Color32::LIGHT_GREEN,
                    );
                }
            }
            for track in self
                .project
                .tracking
                .tracks
                .iter()
                .filter(|track| track.asset == video.asset_id)
            {
                if let Some(sample) = track.projective_on(video, time, *aspect) {
                    if let Some(plane) = sample.plane {
                        let points: Option<Vec<_>> =
                            [[0.4, 0.4], [0.6, 0.4], [0.6, 0.6], [0.4, 0.6]]
                                .into_iter()
                                .map(|p| {
                                    let q = plane.project(p)?;
                                    scene::media_point(
                                        &view,
                                        rect,
                                        layer,
                                        [
                                            (q[0] as f32 - media.crop[0])
                                                / (media.crop[2] - media.crop[0]),
                                            (q[1] as f32 - media.crop[1])
                                                / (media.crop[3] - media.crop[1]),
                                        ],
                                    )
                                })
                                .collect();
                        if let Some(points) = points {
                            painter.add(egui::Shape::closed_line(
                                points,
                                Stroke::new(1.5, Color32::LIGHT_BLUE),
                            ));
                        }
                    }
                    let point = [
                        (sample.pose.center[0] - media.crop[0]) / (media.crop[2] - media.crop[0]),
                        (sample.pose.center[1] - media.crop[1]) / (media.crop[3] - media.crop[1]),
                    ];
                    if let Some(at) = scene::media_point(&view, rect, layer, point) {
                        let color = if sample.confidence >= 0.4 {
                            Color32::from_rgb(70, 220, 200)
                        } else {
                            Color32::LIGHT_RED
                        };
                        painter.circle_stroke(at, 8.0, Stroke::new(2.0, color));
                        painter.line_segment(
                            [at - vec2(12.0, 0.0), at + vec2(12.0, 0.0)],
                            Stroke::new(1.0, color),
                        );
                        painter.line_segment(
                            [at - vec2(0.0, 12.0), at + vec2(0.0, 12.0)],
                            Stroke::new(1.0, color),
                        );
                        painter.text(
                            at + vec2(14.0, -10.0),
                            egui::Align2::LEFT_TOP,
                            &track.name,
                            egui::FontId::proportional(12.0),
                            color,
                        );
                    }
                }
            }
        }
        if let Selection::Layer(index) = self.sel
            && let Some(quad) = self.tex.models.attachment_quad(self.project.meta(index).id)
        {
            painter.add(egui::Shape::closed_line(
                quad.to_vec(),
                Stroke::new(1.5, Color32::LIGHT_BLUE),
            ));
        }
        let scr = |ll: &LonLat| view.project(to_world(*ll)).map(|s| Pos2::from(s) + off);
        let cursor = pointer.filter(|p| rect.contains(*p));
        let line = |pts: Vec<Pos2>| painter.add(egui::Shape::line(pts, Stroke::new(2.0, AMBER)));

        if self.tool == Tool::Select
            && let Some(point) = self.money_burst_grip(rect)
        {
            painter.circle_filled(point, 7., Color32::from_black_alpha(155));
            painter.circle_stroke(point, 7., Stroke::new(1.5, Color32::LIGHT_BLUE));
            for axis in [vec2(10., 0.), vec2(0., 10.)] {
                painter.line_segment(
                    [point - axis, point + axis],
                    Stroke::new(1., Color32::LIGHT_BLUE),
                );
            }
        }

        if matches!(self.tool, Tool::Pan | Tool::Select)
            && let Some(bounds) = self.object_bounds(&view, rect)
        {
            let line = Color32::WHITE;
            let grip = Color32::from_gray(218);
            let shadow = Color32::from_black_alpha(90);
            painter.add(egui::Shape::closed_line(
                bounds.corners.to_vec(),
                Stroke::new(1.25, line),
            ));
            let resize_hover = cursor.and_then(|p| bounds.resize_at(p));
            for corner in &bounds.corners[1..] {
                let r = if resize_hover == Some(*corner) {
                    7.0
                } else {
                    6.0
                };
                painter.circle(*corner, r, grip, Stroke::new(1.0, shadow));
            }
            // close button on the top-left corner
            let close = bounds.corners[0];
            let over_close = cursor.is_some_and(|p| bounds.close_at(p));
            painter.circle(
                close,
                10.0,
                if over_close { Color32::WHITE } else { grip },
                Stroke::new(1.0, shadow),
            );
            painter.text(
                close,
                egui::Align2::CENTER_CENTER,
                icon::X,
                egui::FontId::proportional(13.0),
                Color32::from_gray(70),
            );
            if over_close {
                painter
                    .ctx()
                    .set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            let upright = |g: Pos2| {
                let c = bounds.center();
                (g.x - c.x).abs() >= (g.y - c.y).abs()
            };
            for g in bounds.side_grips() {
                let size = if upright(g) { vec2(6.0, 16.0) } else { vec2(16.0, 6.0) };
                painter.rect(
                    Rect::from_center_size(g, size),
                    3.0,
                    grip,
                    Stroke::new(1.0, shadow),
                    StrokeKind::Middle,
                );
            }
            if let Some(g) = cursor.and_then(|p| bounds.side_at(p)) {
                painter.ctx().set_cursor_icon(if upright(g) {
                    egui::CursorIcon::ResizeHorizontal
                } else {
                    egui::CursorIcon::ResizeVertical
                });
            }
            if let Some(corner) = resize_hover {
                let offset = corner - bounds.anchor;
                painter
                    .ctx()
                    .set_cursor_icon(if offset.x * offset.y >= 0.0 {
                        egui::CursorIcon::ResizeNwSe
                    } else {
                        egui::CursorIcon::ResizeNeSw
                    });
            }
            if self.rotation_origin(&bounds, &view, rect).is_some() {
                let point = bounds.rotate_button();
                let rotating = matches!(
                    self.drag,
                    Some(
                        Drag::Rotate { .. }
                            | Drag::Geometry {
                                grip: GeometryGrip::Rotate { .. },
                                ..
                            }
                    )
                );
                if rect.contains(point) {
                    painter.circle(point, 11.0, Color32::WHITE, Stroke::new(1.0, shadow));
                    painter.text(
                        point,
                        egui::Align2::CENTER_CENTER,
                        icon::REDO,
                        egui::FontId::proportional(14.0),
                        Color32::from_gray(30),
                    );
                }
                if rotating || cursor.is_some_and(|p| bounds.rotate_at(p)) {
                    painter.ctx().set_cursor_icon(if rotating {
                        egui::CursorIcon::Grabbing
                    } else {
                        egui::CursorIcon::Grab
                    });
                }
            }
        }
        if matches!(self.tool, Tool::Pan | Tool::Select) {
            // Illustrator-style handles: a line through the anchor with a knob at each end
            for (_, f, b) in self.curve_knobs(&view, rect) {
                painter.line_segment([b, f], Stroke::new(1.0, Color32::from_white_alpha(170)));
                for k in [f, b] {
                    painter.rect_filled(
                        Rect::from_center_size(k, vec2(7.0, 7.0)),
                        1.0,
                        Color32::from_rgb(0x3b, 0x82, 0xf6),
                    );
                }
            }
        }
        if matches!(self.tool, Tool::Pan | Tool::Select)
            && let Some((quad, _)) = self.warp_target(painter, &view, rect)
        {
            painter.add(egui::Shape::closed_line(
                quad.to_vec(),
                Stroke::new(2.0, Color32::from_rgb(180, 140, 255)),
            ));
            let Selection::Layer(index) = self.sel else {
                return;
            };
            let locks = match &self.project.layers[index] {
                Layer::Overlay { media, .. } => media.warp.locked,
                Layer::TextFx {
                    warp: Some(warp), ..
                }
                | Layer::Title {
                    warp: Some(warp), ..
                } => warp.locked,
                _ => [false; 4],
            };
            for i in 0..4 {
                painter.circle_filled(
                    quad[i].lerp(quad[(i + 1) % 4], 0.5),
                    4.0,
                    Color32::from_rgb(180, 140, 255),
                );
                painter.circle(
                    quad[i],
                    6.0,
                    if locks[i] {
                        Color32::GRAY
                    } else {
                        Color32::WHITE
                    },
                    Stroke::new(2.0, Color32::from_rgb(140, 100, 220)),
                );
            }
        }
        if matches!(self.tool, Tool::Pan | Tool::Select)
            && let Some(points) = self.mask_handles(&view, rect)
        {
            for (a, b) in segments(&points, true) {
                painter.line_segment([a, b], Stroke::new(1.5, Color32::from_rgb(60, 220, 200)));
                painter.circle_filled(a.lerp(b, 0.5), 3.5, Color32::from_rgb(60, 220, 200));
            }
            for point in points.iter().flatten() {
                painter.circle(
                    *point,
                    5.0,
                    Color32::WHITE,
                    Stroke::new(2.0, Color32::from_rgb(30, 150, 140)),
                );
            }
        }
        if matches!(self.tool, Tool::Pan | Tool::Select)
            && let Some((pts, closed)) = self.handle_points(&view, rect)
        {
            for (a, b) in segments(&pts, closed).into_iter().filter(roomy) {
                painter.circle_filled(a.lerp(b, 0.5), 3.5, Color32::from_white_alpha(110));
            }
            for p in pts.iter().flatten() {
                painter.circle(
                    *p,
                    4.5,
                    Color32::WHITE,
                    Stroke::new(1.0, Color32::from_black_alpha(160)),
                );
            }
            let selected = self.selected_points();
            if !selected.is_empty()
                && let Some((all, _)) = self.handle_screen(&view, rect)
            {
                for p in selected.iter().filter_map(|&k| *all.get(k)?) {
                    painter.circle(p, 4.5, AMBER, Stroke::new(1.0, Color32::from_black_alpha(160)));
                }
            }
        }
        if let (Some(Drag::PointBox(o)), Some(p)) = (&self.drag, cursor) {
            let area = Rect::from_two_pos(*o + off, p);
            painter.rect_filled(area, 0.0, AMBER.gamma_multiply(0.12));
            painter.rect_stroke(area, 0.0, Stroke::new(1.0, AMBER), egui::StrokeKind::Inside);
        }

        let to_ll =
            |pts: &[Pos2]| screen_to_ll(&view, &pts.iter().map(|p| *p - off).collect::<Vec<_>>());
        match (self.tool, &self.drag) {
            (Tool::Route, _) | (Tool::Region(Shape::Polygon), _) => {
                let mut pts: Vec<Pos2> = self.draft.pts.iter().filter_map(scr).collect();
                for p in &pts {
                    painter.circle_filled(*p, 3.5, Color32::WHITE);
                }
                pts.extend(cursor.filter(|_| self.drafting()));
                if matches!(self.tool, Tool::Region(_)) && pts.len() >= 3 {
                    preview(painter, &view, rect, to_ll(&pts));
                } else if pts.len() >= 2 {
                    line(pts);
                }
            }
            (Tool::Arrow, Some(Drag::Shape(o))) => {
                if let Some(p) = cursor {
                    let pts = scene::arrow_curve(*o + off, p, 0.0, 0.0, 1.0);
                    painter.add(egui::Shape::line(pts, Stroke::new(3.0, AMBER)));
                }
            }
            (Tool::Title | Tool::Chart, Some(Drag::Shape(o))) => {
                if let Some(p) = cursor {
                    let b = Rect::from_two_pos(*o + off, p);
                    painter.rect_stroke(b, 4.0, Stroke::new(1.5, AMBER), egui::StrokeKind::Middle);
                }
            }
            (Tool::Region(s), Some(Drag::Shape(o))) => {
                if let Some(p) = cursor
                    && let Some(pts) = drag_shape(s, *o, p - off)
                {
                    preview(painter, &view, rect, screen_to_ll(&view, &pts));
                }
            }
            (_, Some(Drag::Free(s))) => {
                line(s.iter().map(|p| *p + off).collect());
            }
            (Tool::Region(Shape::Pen) | Tool::Curve, drag) => {
                let mut nodes: Vec<(Pos2, Vec2)> = self
                    .draft
                    .pen
                    .iter()
                    .filter_map(|(ll, h)| scr(ll).map(|p| (p - off, *h)))
                    .collect();
                match (drag, cursor) {
                    (Some(Drag::Pen(a)), Some(c)) => nodes.push((*a, c - off - *a)),
                    (_, Some(c)) if !nodes.is_empty() => nodes.push((c - off, Vec2::ZERO)),
                    _ => {}
                }
                for (p, h) in &nodes {
                    if *h != Vec2::ZERO {
                        painter.line_segment(
                            [*p + off - *h, *p + off + *h],
                            Stroke::new(1.0, Color32::WHITE),
                        );
                    }
                    painter.circle_filled(*p + off, 3.5, Color32::WHITE);
                }
                if nodes.len() >= 2 {
                    if self.tool == Tool::Curve {
                        line(pen_path(&nodes, false).iter().map(|p| *p + off).collect());
                    } else {
                        preview(
                            painter,
                            &view,
                            rect,
                            screen_to_ll(&view, &pen_path(&nodes, true)),
                        );
                    }
                }
            }
            _ => {}
        }
    }
}

impl App {
    fn workspace_panels(
        &mut self,
        ui: &mut egui::Ui,
        keys: &[Shortcut],
    ) -> Option<timeline::Request> {
        use crate::workspace::Layout;
        if std::mem::take(&mut self.reset_workspace_panels) {
            let scope = ui.scope_id();
            ui.data_mut(|data| {
                for layout in Layout::ALL {
                    data.remove::<egui::containers::panel::PanelState>(
                        scope.with_salt(egui::IdSalt::new(layout.inspector_panel())),
                    );
                }
            });
        }
        if self.workspace_layout == Layout::TopToolbar {
            egui::Panel::top("top-tools")
                .exact_size(RAIL_BUTTON.y + 10.0)
                .resizable(false)
                .show(ui, |ui| {
                    egui::ScrollArea::horizontal().show(ui, |ui| {
                        ui.horizontal(|ui| self.tool_strip(ui));
                    });
                });
        } else {
            egui::Panel::left("tools")
                .exact_size(RAIL_BUTTON.x + 10.0)
                .resizable(false)
                .frame(
                    egui::Frame::side_top_panel(ui.style()).inner_margin(egui::Margin::symmetric(5, 2)),
                )
                .show(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .auto_shrink([false, false])
                        .show(ui, |ui| ui.vertical_centered(|ui| self.tool_strip(ui)));
                });
        }
        let full_width_timeline = self.workspace_layout != Layout::Standard;
        let mut request = if full_width_timeline {
            self.timeline_panel(ui, keys)
        } else {
            None
        };
        let id = self.workspace_layout.inspector_panel();
        let inspector = if self.workspace_layout == Layout::MiddleInspector {
            egui::Panel::left(id)
        } else {
            egui::Panel::right(id)
        };
        let min_width = if ui.available_width() < 490.0 {
            180.0
        } else {
            260.0
        };
        let max_width = (ui.available_width() - 190.0).clamp(min_width, 650.0);
        // fixed width: no drag handle on the panel edge
        inspector
            .exact_size(380.0_f32.min(max_width))
            .resizable(false)
            .show(ui, |ui| {
                // wide rows (swatches, tables) must wrap, not push the panel past the window edge
                let width = ui.available_width().min(max_width);
                ui.set_max_width(width);
                ui.set_min_width(width);
                crate::inspector::show(ui, self);
            });
        if !full_width_timeline {
            request = self.timeline_panel(ui, keys);
        }
        request
    }

    fn timeline_panel(
        &mut self,
        ui: &mut egui::Ui,
        keys: &[Shortcut],
    ) -> Option<timeline::Request> {
        let height = self
            .tl
            .height
            .min((ui.available_height() - 100.0).max(120.0));
        egui::Panel::bottom("timeline")
            .exact_size(height)
            .show(ui, |ui| {
                timeline::show(
                    ui,
                    &mut self.project,
                    &mut self.playhead,
                    &mut self.sel,
                    &mut self.tl,
                    &mut self.history,
                    self.cam,
                    &self.audio,
                    &self.shortcuts,
                    keys,
                )
            })
            .inner
    }
}

impl eframe::App for App {
    fn on_exit(&mut self) {
        if self.recovery_close != RecoveryClose::Discard
            && let Some(recovery) = &mut self.recovery
            && let Err(e) = recovery.flush(&self.project)
        {
            eprintln!("Could not write final recovery snapshot: {e:#}");
        }
    }

    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.close_logic(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        self.app_ui(ui, frame);
        crate::theme::note_focus(ui.ctx());
    }
}

impl App {
    /// Window close: ask about unsaved changes first, then preserve recovery and close.
    fn close_logic(&mut self, ctx: &egui::Context) {
        if ctx.input(|input| input.viewport().close_requested()) {
            self.finish_title_edit();
            if self.recovery_close == RecoveryClose::Idle && self.unsaved() {
                self.unsaved_prompt.get_or_insert(Unsaved::Close);
            }
        }
        if self.unsaved_prompt.is_some() {
            if ctx.input(|input| input.viewport().close_requested()) {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            }
            return;
        }
        self.poll_recovery_close(ctx);
    }

    fn app_ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        if matches!(
            self.recovery_close,
            RecoveryClose::Ready | RecoveryClose::Discard
        ) {
            return;
        }
        let ctx = ui.ctx().clone();
        self.finish_title_on_outside_press(&ctx);
        #[cfg(target_os = "macos")]
        if let Some((path, skipped)) = crate::mac_open::take_path() {
            self.after_saving(Unsaved::OpenPath(path));
            if skipped > 0 {
                self.status = format!(
                    "Opened one project; {skipped} more were not opened. Open Map Video edits one project at a time."
                );
            }
        }
        if self.recovery_close == RecoveryClose::Idle {
            self.poll_project_switch();
            if self.project_switch.is_some() {
                ctx.request_repaint_after(Duration::from_millis(30));
            }
        }
        let title = self
            .path
            .as_ref()
            .and_then(|path| path.file_name())
            .map_or_else(
                || "Open Map Video".to_owned(),
                |name| format!("{} — Open Map Video", name.to_string_lossy()),
            );
        // the usual unsaved-changes dot, cleared by Save
        let unsaved = self.unsaved();
        #[cfg(target_os = "macos")]
        crate::mac_open::set_unsaved(unsaved);
        let title = if unsaved { format!("• {title}") } else { title };
        let updated_title = ctx.data_mut(|data| {
            let stored =
                data.get_temp_mut_or_default::<String>(egui::Id::unique("document-window-title"));
            if *stored == title {
                false
            } else {
                stored.clone_from(&title);
                true
            }
        });
        if updated_title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title));
        }
        self.project.ensure_ids();
        timeline::remember_tracks(&mut self.project);
        if let Some(rs) = frame.wgpu_render_state() {
            self.tex.models.enable_picking(&rs.device, &rs.queue);
        }
        self.tex.model_format = frame.wgpu_render_state().map(|rs| rs.target_format);
        if let Some(error) = self
            .tex
            .render_error
            .clone()
            .or_else(|| self.tex.models.error())
        {
            self.status = error;
        }
        if let Some(result) = self
            .model_import
            .as_mut()
            .and_then(crate::model3d::ImportJob::poll)
        {
            self.model_import = None;
            self.finish_model_import(result);
        }
        if self.model_import.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
        if let Some(result) = self
            .video_import
            .as_mut()
            .and_then(crate::video::ImportJob::poll)
        {
            self.video_import = None;
            match result {
                Ok(imported) => {
                    let mut layer = Layer::new_overlay(
                        self.cam.center,
                        imported.poster,
                        imported.aspect,
                        imported
                            .clip
                            .path
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into(),
                        100.0,
                    );
                    if let Layer::Overlay {
                        media,
                        end,
                        opacity,
                        ..
                    } = &mut layer
                    {
                        *opacity = 1.0;
                        media.screen = true;
                        media.height = (0.5 * self.project.export.size()[0] as f32
                            / self.project.export.size()[1] as f32
                            * imported.aspect)
                            .min(0.9);
                        *end = imported.clip.play_len();
                        media.video = Some(imported.clip);
                    }
                    self.add_layer(layer);
                    self.status =
                        "Video imported. Enable its audio or extract it in the inspector.".into();
                }
                Err(error) => self.status = format!("Video import failed: {error:#}"),
            }
        }
        if self.video_import.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
        self.poll_layer_video(&ctx);
        self.poll_person_matte(&ctx);
        self.poll_video_people_matte(&ctx);
        self.poll_motion_analysis(&ctx);
        let source_state = self.source_relink.as_ref().map(|job| {
            (
                job.is_verification(),
                job.is_abandoned(),
                job.failure_key().clone(),
            )
        });
        if let Some(result) = self
            .source_relink
            .as_mut()
            .and_then(crate::media_source::RelinkJob::poll)
        {
            self.source_relink = None;
            let (checking, abandoned, key) = source_state.unwrap();
            if !abandoned {
                match result {
                    Ok(verified) => {
                        let before = self.project.clone();
                        if verified.apply(&mut self.project) {
                            if before != self.project {
                                self.history.commit(before);
                            }
                            self.status = if checking {
                                "Motion source verified."
                            } else {
                                "Video source verified and relinked. Motion tracks were retained."
                            }
                            .into();
                        } else {
                            self.status="Source check discarded because the source or project changed during verification. Retry the source check.".into();
                        }
                    }
                    Err(error) => {
                        if checking {
                            for layer in &mut self.project.layers {
                                if let Layer::Overlay { media, .. } = layer
                                    && let Some(video) = &mut media.video
                                    && crate::media_source::SourceKey::new(
                                        &video.path,
                                        video.fingerprint.clone(),
                                    ) == key
                                {
                                    video.verification_failed = Some(key.clone());
                                }
                            }
                        }
                        self.status = format!(
                            "{} failed: {error:#}",
                            if checking {
                                "Motion source verification"
                            } else {
                                "Relink"
                            }
                        );
                    }
                }
            }
        }
        if self.source_relink.is_none() {
            let source =
                self.project
                    .layers
                    .iter()
                    .enumerate()
                    .find_map(|(index, layer)| {
                        if let Layer::Overlay { media, .. } = layer
                            && let Some(video) = &media.video
                            && self.project.tracking.tracks.iter().any(|track| {
                                track.asset == video.asset_id
                                    && !track.samples.is_empty()
                                    && track.analysis_fingerprint.as_ref().is_some_and(
                                        |fingerprint| video.needs_verification(fingerprint),
                                    )
                            })
                        {
                            Some((self.project.meta(index).id, video.clone()))
                        } else {
                            None
                        }
                    });
            if let Some((owner, video)) = source {
                self.source_relink = Some(crate::media_source::RelinkJob::verify(owner, video));
                self.status = "Verifying saved motion source…".into();
            }
        }
        if self.source_relink.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }

        self.poll_water();
        if self.water_scan.is_some() {
            ctx.request_repaint_after(Duration::from_millis(50));
        }
        self.audio.observe_transport(self.playhead);
        if self.playing {
            let dt = ui.input(|i| i.stable_dt).min(0.1);
            (self.playhead, self.playing) = advance(self.playhead, dt, self.project.duration);
            if let Some(u) = self.preview_until
                && self.playhead >= u
            {
                (self.playhead, self.playing, self.preview_until) = (u, false, None);
            }
            ctx.request_repaint();
        }
        let timeline_shortcuts = self.keys(&ctx);
        if self.project.auto_duration
            && let Some(e) = project::content_end(&self.project)
            && (e - self.project.duration).abs() > 1e-3
        {
            self.project.duration = e;
        }
        let used = crate::fonts::used(&self.project);
        if used != self.fonts_loaded {
            ctx.set_fonts(crate::fonts::definitions(&used));
            self.fonts_loaded = used;
        }
        let motion_audio = if self.playing {
            crate::motion::sound::Schedule::from_project(&self.project)
        } else {
            Default::default()
        };
        if self.audio.sync(
            &self.project.playback_audio(),
            motion_audio,
            self.playing,
            self.playhead,
        ) {
            ctx.request_repaint_after(std::time::Duration::from_millis(100)); // pick up finished decodes
        }
        egui::Panel::top("top")
            .frame(
                egui::Frame::side_top_panel(ui.style())
                    .inner_margin(egui::Margin::symmetric(10, 4)),
            )
            .show(ui, |ui| self.top_bar(ui));
        let sel = self.sel;
        let req = self.workspace_panels(ui, &timeline_shortcuts);
        match req {
            Some(timeline::Request::Snapshot)=>self.snapshot(frame.wgpu_render_state()),
            Some(timeline::Request::DeleteOwner(owner))=>{self.delete_owner_pending=Some(owner);self.playing=false;},
            Some(timeline::Request::TrackingTrimBlocked)=>self.status="Trim would remove a tracked source. Detach or delete its followers first.".into(),
            Some(timeline::Request::BatchDeleteBlocked)=>self.status="A selected source has attached layers outside the deletion. Include them or delete the source individually.".into(),
            None=>{},
        }
        egui::CentralPanel::default().show(ui, |ui| self.center(ui));
        if self.sel != sel {
            self.region_ring = 0;
            self.icon_err.clear();
        }
        self.export_window(&ctx, frame.wgpu_render_state());
        self.snapshot_window(&ctx);
        self.map_settings_window(&ctx);
        self.map_import_window(&ctx);
        self.model_archive_window(&ctx);
        self.model_library_window(&ctx);
        self.amenity_window(&ctx);
        self.sound_library_window(&ctx);
        self.shortcuts.show(&ctx, self.popup_centre(&ctx));
        self.chart_window(&ctx);
        self.templates_window(&ctx);
        self.callout_window(&ctx);
        self.recovery_window(&ctx);
        self.poll_audio_probe(&ctx);
        self.poll_template_load(&ctx);
        self.unsaved_dialog(&ctx);
        if std::mem::take(&mut self.close_window) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        self.recovery_close_dialog(&ctx);
        self.tracking_delete_window(&ctx);
        self.motion_job_window(&ctx);
        crate::footage_region::drawing_window(&ctx, self);
        for action in self
            .map_tools
            .show(&ctx, self.playhead, self.span_limit(), self.canvas_rect)
        {
            match action {
                crate::map_tools::Action::Add(item) => {
                    let (layer, source) = *item;
                    self.add_layer(layer);
                    if let Selection::Layer(index) = self.sel {
                        self.project.meta_mut(index).source = Some(source);
                    }
                }
                crate::map_tools::Action::Pick(message) => {
                    self.set_tool(Tool::Select);
                    self.status = message.into();
                }
            }
        }
        if self.recovery_close == RecoveryClose::Idle
            && self.recovery_candidate.is_none()
            && self.project_switch.is_none()
            && let Some(recovery) = &mut self.recovery
        {
            if let Err(e) = recovery.tick(&self.project) {
                self.status = format!("Autosave failed: {e}");
            }
            ctx.request_repaint_after(Duration::from_secs(1));
        }
        let centre = self.popup_centre(&ctx);
        crate::theme::popup(&ctx, "About", centre, 420.0, &mut self.about, |ui| {
            ui.label("Trace a journey, follow a river, or show how a city grew. Turn the places you care about into animated maps.");
            ui.label("Free and open source for macOS, Windows and Linux.");
            ui.weak(concat!(
                "Version ",
                env!("CARGO_PKG_VERSION"),
                " | Developed by Yord | MIT License"
            ));
            ui.hyperlink_to("yord.dev", "https://yord.dev");
        });
    }
}

// ---------------------------------------------------------------- pure helpers

/// New playhead after `dt` seconds of playback, and whether playback continues (it stops at the end).
fn advance(playhead: f32, dt: f32, duration: f32) -> (f32, bool) {
    let t = playhead + dt;
    if t >= duration {
        (duration, false)
    } else {
        (t, true)
    }
}

/// Span of a new layer of `len` seconds at the playhead; within 0.1 s of the end it starts `len` before the end
/// instead, so it never comes out zero-length.
const TOOL_SHORTCUTS: [(Shortcut, Tool); 14] = [
    (Shortcut::Amenity, Tool::Amenity),
    (Shortcut::Callout, Tool::Callout),
    (Shortcut::Chart, Tool::Chart),
    (Shortcut::Select, Tool::Select),
    (Shortcut::Pan, Tool::Pan),
    (Shortcut::Pin, Tool::Marker),
    (Shortcut::Polyline, Tool::Route),
    (Shortcut::Curve, Tool::Curve),
    (Shortcut::Freehand, Tool::Draw),
    (Shortcut::Area, Tool::Region(Shape::Polygon)),
    (Shortcut::Image, Tool::Popup),
    (Shortcut::Text, Tool::Title),
    (Shortcut::Arrow, Tool::Arrow),
    (Shortcut::TextFx, Tool::TextFx),
];

/// The map point a pin, image pin or overlay is placed at.
fn anchor_mut(l: &mut Layer) -> Option<&mut LonLat> {
    match l {
        Layer::Marker {
            pos,
            screen_anchor: None,
            ..
        }
        | Layer::Popup { pos, .. }
        | Layer::Callout {
            pos,
            screen_anchor: None,
            ..
        } => Some(pos),
        Layer::Model(model) => Some(&mut model.anchor),
        Layer::Overlay { center, .. } => Some(center),
        Layer::Title {
            anchor: Some(a), ..
        }
        | Layer::TextFx {
            anchor: Some(a), ..
        } => Some(a),
        _ => None,
    }
}

/// Width of the map view in km, measured across its middle.
fn visible_km(view: &View, rect: Rect) -> f32 {
    let y = rect.height() as f64 / 2.0;
    match (
        view.unproject([0.0, y as f32]),
        view.unproject([rect.width(), y as f32]),
    ) {
        (Some(a), Some(b)) => {
            let (a, b) = (to_lonlat(a), to_lonlat(b));
            ((b[0] - a[0]).abs() * 111.32 * a[1].to_radians().cos()).clamp(0.05, 5000.0) as f32
        }
        _ => 500.0,
    }
}

/// Whether `p` is within `tol` px of the polyline.
fn near_line(pts: &[Pos2], p: Pos2, tol: f32) -> bool {
    pts.windows(2).any(|w| {
        let (a, b) = (w[0], w[1]);
        let ab = b - a;
        let t = if ab.length_sq() > 0.0 {
            ((p - a).dot(ab) / ab.length_sq()).clamp(0.0, 1.0)
        } else {
            0.0
        };
        (a + ab * t).distance(p) <= tol
    })
}

/// Even-odd point in polygon.
fn inside(poly: &[Pos2], p: Pos2) -> bool {
    let mut odd = false;
    for (i, a) in poly.iter().enumerate() {
        let b = poly[(i + 1) % poly.len()];
        if (a.y > p.y) != (b.y > p.y) && p.x < a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x) {
            odd = !odd;
        }
    }
    odd
}

#[derive(Debug, PartialEq)]
enum PopupHit {
    Pin(usize),
    Card(usize),
}

/// Topmost pop-up pin or card under `p` (later layers draw on top; a pin beats its own card).
fn popup_hit(hits: &[(usize, Pos2, f32, Option<Rect>)], p: Pos2) -> Option<PopupHit> {
    hits.iter().rev().find_map(|(i, pin, r, card)| {
        if pin.distance(p) <= *r + 2.0 {
            Some(PopupHit::Pin(*i))
        } else {
            card.filter(|c| c.contains(p)).map(|_| PopupHit::Card(*i))
        }
    })
}

/// Seconds a layer takes to finish appearing, and to disappear at its end.
pub(crate) fn entrance_exit(l: &Layer) -> (f32, f32) {
    use crate::project::RouteExit;
    match l {
        Layer::Route {
            effect_dur,
            exit,
            exit_dur,
            ..
        } => (
            *effect_dur,
            if *exit == RouteExit::None {
                0.0
            } else {
                *exit_dur
            },
        ),
        Layer::Model(_) | Layer::Template { .. } => (0., 0.),
        Layer::Region(r) if let Some(s) = &r.river => (s.fade_in, s.fade_out),
        Layer::Region(r) if let Some(s) = &r.ocean => (s.fade_in, s.fade_out),
        Layer::Region(r) if let Some(s) = &r.fire => (s.fade_in, s.fade_out),
        Layer::Region(r) if let Some(s) = &r.tornado => (s.fade_in, s.fade_out),
        Layer::Region(r) if let Some(c) = &r.clouds => (c.fade_in, c.fade_out),
        Layer::Region(r) if let Some(l) = &r.lightning => (l.fade_in, l.fade_out),
        Layer::Region(r) if let Some(rain) = &r.rain => (rain.fade_in, rain.fade_out),
        Layer::Region(r) => (
            crate::region_block::Style::of(r.effect, &r.controls)
                .map(|block| block.rise().entrance())
                .or_else(|| {
                    r.controls
                        .active_burning_edge(r.effect)
                        .map(|fire| fire.entrance())
                })
                .or_else(|| r.controls.active_aura(r.effect).map(|aura| aura.entrance()))
                .or_else(|| r.controls.active_neon(r.effect).map(|neon| neon.entrance()))
                .or_else(|| {
                    r.controls
                        .active_sweep(r.effect)
                        .map(|sweep| sweep.entrance(r.controls.sweep_seconds))
                })
                .or_else(|| {
                    r.controls
                        .active_ripple(r.effect)
                        .map(|ripple| ripple.entrance(r.effect_dur / r.controls.ripple_speed))
                })
                .or_else(|| {
                    r.controls
                        .active_hatch(r.effect)
                        .map(|hatch| hatch.entrance())
                })
                .or_else(|| {
                    r.controls
                        .active_motes(r.effect)
                        .map(|motes| motes.appearance.entrance())
                })
                .or_else(|| {
                    r.controls
                        .active_sparks(r.effect)
                        .map(|sparks| sparks.entrance())
                })
                .or_else(|| crate::region_fill::active(r).map(|fill| fill.entrance(r)))
                .or_else(|| crate::region_extrude::active(r).map(|extrusion| extrusion.entrance(r)))
                .or_else(|| r.card_timing().map(|timing| timing.entrance()))
                .unwrap_or(r.effect_dur),
            if r.exit == ExitFx::None {
                0.0
            } else {
                r.exit_dur
            },
        ),
        Layer::Marker {
            anim,
            exit,
            fade_out,
            ..
        } => (
            if *anim == crate::project::MarkerAnim::None {
                0.0
            } else {
                scene::MARKER_IN
            },
            if crate::project::MarkerExit::resolve(*exit, *fade_out)
                == crate::project::MarkerExit::None
            {
                0.0
            } else {
                *fade_out
            },
        ),
        Layer::Title { anim, .. } => (
            if *anim == crate::project::TextAnim::None {
                0.0
            } else {
                scene::TEXT_IN
            },
            scene::FADE,
        ),
        Layer::Popup { .. } => (scene::POP, scene::FADE),
        Layer::Overlay { anim, media, .. } => (
            if *anim == crate::project::OverlayAnim::Cut {
                0.0
            } else {
                crate::media::ENTRANCE_SECONDS
            },
            if media.exit == crate::media::Exit::Cut {
                0.0
            } else {
                crate::media::EXIT_SECONDS
            },
        ),
        Layer::Callout { anim, .. } => (
            if *anim == crate::project::CalloutAnim::None {
                0.0
            } else {
                scene::CALLOUT_IN
            },
            scene::FADE,
        ),
        Layer::Chart { anim, .. } => (
            if *anim == crate::project::ChartAnim::None {
                0.0
            } else {
                scene::CHART_IN
            },
            scene::FADE,
        ),
        Layer::TextFx { speed, .. } => (crate::textfx::FX_IN * speed, scene::FADE),
        Layer::Arrow {
            effect, effect_dur, ..
        } => (
            if *effect == crate::project::ArrowFx::Static {
                0.0
            } else {
                *effect_dur
            },
            scene::FADE,
        ),
    }
}

/// Shifts a new layer's clip so it is fully shown at `playhead` (its entrance already done) and returns the
/// playhead to use: unchanged unless the clip cannot start early enough, e.g. at 0 s or past its exit.
fn place_visible(l: &mut Layer, playhead: f32, duration: f32) -> f32 {
    let (s, e) = timeline::span(l, duration);
    let len = e - s;
    let (enter, exit) = entrance_exit(l);
    if matches!(l, Layer::Template { .. }) {
        let (s, e) = new_span(playhead, duration, len);
        timeline::set_span(l, s, e);
        return playhead.clamp(s, e);
    }
    let start = (playhead - enter).clamp(0.0, (duration - len).max(0.0));
    timeline::set_span(l, start, (start + len).min(duration));
    let lo = (start + enter).min(duration);
    playhead.clamp(lo, (start + len - exit).max(lo))
}

pub(crate) fn new_span(playhead: f32, duration: f32, len: f32) -> (f32, f32) {
    let start = if playhead > duration - 0.1 {
        (duration - len).max(0.0)
    } else {
        playhead
    };
    (start, (start + len).min(duration))
}

/// Largest rect of the aspect's ratio centred in `area`.
fn aspect_segments(ui: &mut egui::Ui, aspect: &mut Aspect) {
    group(ui, |ui| {
        for (option, ratio, name, tip) in [
            (Aspect::Landscape, 16.0 / 9.0, "Landscape", "16:9"),
            (Aspect::Portrait, 9.0 / 16.0, "Portrait", "9:16"),
            (Aspect::Square, 1.0, "Square", "1:1"),
        ] {
            if crate::theme::ratio_segment(ui, *aspect == option, ratio, name, tip).clicked() {
                *aspect = option;
            }
        }
    });
}

fn export_settings_controls(ui: &mut egui::Ui, settings: &mut project::ExportSettings) {
    egui::Grid::new("export_settings")
        .num_columns(2)
        .spacing(vec2(20.0, 12.0))
        .show(ui, |ui| {
            ui.label("Format");
            let mut format = settings.format;
            crate::inspector::chips(
                ui,
                &mut format,
                &[
                    (Format::Mp4, "MP4"),
                    (Format::WebM, "WebM"),
                    (Format::Gif, "GIF"),
                ],
            );
            settings.select_format(format);
            ui.end_row();

            ui.label("Layout");
            aspect_segments(ui, &mut settings.aspect);
            ui.end_row();

            let gif = settings.format == Format::Gif;
            ui.label("Size");
            if gif {
                ui.label(project::ExportSettings::GIF_SIZE.1);
            } else {
                crate::inspector::chips(
                    ui,
                    &mut settings.short_side,
                    &project::ExportSettings::SIZES,
                );
            }
            ui.end_row();

            ui.label("Frame rate");
            let current = settings.output_fps();
            group(ui, |ui| {
                for (rate, label) in project::ExportSettings::RATES
                    .into_iter()
                    .filter(|(rate, _)| !gif || *rate <= project::ExportSettings::GIF_MAX_FPS)
                {
                    if choice(ui, current == rate, label).clicked() {
                        if gif {
                            settings.gif_fps = Some(rate);
                        } else {
                            settings.fps = rate;
                        }
                    }
                }
            });
            ui.end_row();
        });
}

/// Frame-shaped preview on the left of the Export popup, showing the chosen aspect.
fn export_preview(ui: &mut egui::Ui, aspect: Aspect, cover: Option<&TextureHandle>, busy: bool) {
    let (area, _) = ui.allocate_exact_size(vec2(260.0, 200.0), egui::Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(area, egui::CornerRadius::same(8), egui::Color32::BLACK);
    let frame = letterbox(area.shrink(14.0), aspect);
    match cover {
        Some(texture) => {
            let full = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            painter.image(texture.id(), frame, full, egui::Color32::WHITE);
        }
        None => {
            painter.rect_filled(frame, 4.0, egui::Color32::from_gray(40));
            let text = if busy {
                "Rendering preview…"
            } else {
                "No preview"
            };
            painter.text(
                frame.center(),
                egui::Align2::CENTER_CENTER,
                text,
                egui::FontId::proportional(13.0),
                egui::Color32::LIGHT_GRAY,
            );
        }
    }
}

fn letterbox(area: Rect, aspect: Aspect) -> Rect {
    let r = match aspect {
        Aspect::Landscape => 16.0 / 9.0,
        Aspect::Portrait => 9.0 / 16.0,
        Aspect::Square => 1.0,
    };
    let (w, h) = (area.width().max(1.0), area.height().max(1.0));
    let size = if w / h > r {
        vec2(h * r, h)
    } else {
        vec2(w, w / r)
    };
    Rect::from_center_size(area.center(), size)
}

/// Moves the camera centre by a world-space delta, wrapping longitude and clamping latitude.
fn shift_center(cam: &mut Camera, d: [f64; 2]) {
    let w = to_world(cam.center);
    cam.center = to_lonlat([(w[0] + d[0]).rem_euclid(1.0), (w[1] + d[1]).clamp(0.0, 1.0)]);
}

/// Local screen points to lon/lat; points that miss the map (off the globe, above the horizon) are dropped.
fn screen_to_ll(view: &View, pts: &[Pos2]) -> Vec<LonLat> {
    pts.iter()
        .filter_map(|p| view.unproject((*p).into()).map(to_lonlat))
        .collect()
}

/// Rectangle, square or circle (64 points) from a drag; None for drags under 4 px or other shapes.
fn drag_shape(shape: Shape, a: Pos2, b: Pos2) -> Option<Vec<Pos2>> {
    if a.distance(b) < MIN_DRAG {
        return None;
    }
    Some(match shape {
        Shape::Rectangle => rect_points(a, b),
        Shape::Square => square_points(a, b),
        Shape::Circle => circle_points(a, b, 64),
        _ => return None,
    })
}

/// Simplified freehand outline (2 px, coarser until at most 500 points); None for scribbles under 4 px.
fn freehand(samples: &[Pos2]) -> Option<Vec<Pos2>> {
    let bb = Rect::from_points(samples);
    if bb.size().length() < MIN_DRAG {
        return None;
    }
    let mut eps = 2.0;
    let mut pts = simplify(samples, eps);
    while pts.len() > 500 {
        eps *= 1.5;
        pts = simplify(samples, eps);
    }
    (pts.len() >= 3).then_some(pts)
}

/// Closed pen outline: straight between corners, 16-step cubics where a node has a mirrored handle.
fn pen_path(nodes: &[(Pos2, Vec2)], closed: bool) -> Vec<Pos2> {
    let n = nodes.len();
    // an open path starts at its first node; a closed one ends there
    let mut out: Vec<Pos2> = if closed {
        vec![]
    } else {
        nodes.first().map(|f| f.0).into_iter().collect()
    };
    for k in 0..if closed { n } else { n.saturating_sub(1) } {
        let ((a, ha), (b, hb)) = (nodes[k], nodes[(k + 1) % n]);
        if ha == Vec2::ZERO && hb == Vec2::ZERO {
            out.push(b);
        } else {
            out.extend(bezier(a, a + ha, b - hb, b, 16));
        }
    }
    out
}

/// Pairs of visible consecutive vertices (plus the closing pair for closed outlines).
/// Midpoint dots only between shown points far enough apart to grab.
fn roomy((a, b): &(Pos2, Pos2)) -> bool {
    a.distance(*b) >= 24.0
}

fn segments(pts: &[Option<Pos2>], closed: bool) -> Vec<(Pos2, Pos2)> {
    let n = pts.len();
    let count = if closed && n >= 3 {
        n
    } else {
        n.saturating_sub(1)
    };
    (0..count)
        .filter_map(|i| Some((pts[i]?, pts[(i + 1) % n]?)))
        .collect()
}

/// Vertex within `HIT` px wins over a segment midpoint.
fn hit_handle(pts: &[Option<Pos2>], closed: bool, p: Pos2) -> Option<Handle> {
    let near = |q: Pos2| q.distance(p) <= HIT;
    if let Some(k) = pts.iter().position(|q| q.is_some_and(near)) {
        return Some(Handle::Vertex(k));
    }
    let n = pts.len();
    let count = if closed && n >= 3 {
        n
    } else {
        n.saturating_sub(1)
    };
    (0..count)
        .find(|&i| matches!((pts[i], pts[(i + 1) % n]), (Some(a), Some(b)) if near(a.lerp(b, 0.5))))
        .map(Handle::Mid)
}

/// A region in its default style, fully drawn in, for the live preview.
fn preview(painter: &Painter, view: &View, rect: Rect, pts: Vec<LonLat>) {
    let mut r = Region::new(String::new(), pts);
    (r.effect, r.effect_dur, r.exit, r.start, r.end) =
        (RegionFx::FadeIn, 0.0, ExitFx::None, 0.0, f32::MAX);
    paint_region(painter, view, rect, &r, 0.0, None);
}

fn choose_project_output(suggested_name: &str) -> Option<PathBuf> {
    let chosen = rfd::FileDialog::new()
        .add_filter("Open Map Video project", &["omv"])
        .set_file_name(suggested_name)
        .save_file()?;
    let native = omv_path(chosen.clone());
    if native != chosen
        && native.exists()
        && rfd::MessageDialog::new()
            .set_title("Replace project?")
            .set_description(format!("{} already exists.", native.display()))
            .set_buttons(rfd::MessageButtons::YesNo)
            .show()
            != rfd::MessageDialogResult::Yes
    {
        return None;
    }
    Some(native)
}

/// Label new saves as native projects while preserving the name and path bytes.
fn omv_path(mut path: PathBuf) -> PathBuf {
    let has_extension = |p: &std::path::Path, ext: &str| {
        p.extension()
            .and_then(std::ffi::OsStr::to_str)
            .is_some_and(|value| value.eq_ignore_ascii_case(ext))
    };
    if has_extension(&path, "omv") {
        return path;
    }
    if has_extension(&path, "json") {
        path.set_extension("");
        if has_extension(&path, "omv") {
            return path;
        }
    }
    if let Some(name) = path.file_name() {
        let mut file = name.to_os_string();
        file.push(".omv");
        path.set_file_name(file);
    }
    path
}

/// Icon and its 1 Hz wobble (in px at 18 px size) for a weather kind or preset.
pub(crate) fn weather_glyph(drawing: crate::weather::Drawing) -> (&'static str, Vec2) {
    use crate::weather::{Drawing::*, Kind, QuickPreset};
    match drawing {
        Single(Kind::Rain) | Preset(QuickPreset::LightRain) => (icon::CLOUD_RAIN, vec2(0., 1.8)),
        Single(Kind::Lightning) | Preset(QuickPreset::Thunderstorm) => {
            (icon::CLOUD_LIGHTNING, Vec2::ZERO)
        }
        Single(Kind::Clouds) => (icon::CLOUD, vec2(1.8, 0.)),
        Single(Kind::Tornado) | Preset(QuickPreset::Tornado) => (icon::TORNADO, vec2(1.7, 0.)),
        Single(Kind::Fire) => (icon::FIRE, vec2(0., 1.6)),
        Single(Kind::Ocean) => (icon::WAVES, vec2(0.8, 1.2)),
        Single(Kind::River) => (icon::WAVE_SINE, vec2(1.7, 0.)),
        Preset(QuickPreset::EveningSea) => (icon::CLOUD_MOON, vec2(1.3, 0.)),
    }
}

/// Small corner triangle marking a button that opens a menu of related tools.
pub(crate) const VIDEO_EXT: [&str; 6] = ["mp4", "mov", "mkv", "webm", "avi", "m4v"];
pub(crate) const AUDIO_EXT: [&str; 10] = [
    "mp3", "wav", "m4a", "aac", "flac", "ogg", "opus", "aif", "aiff", "wma",
];

/// The map pointer for a tool, so it is clear the tool is armed; `None` keeps the arrow.
fn tool_cursor(tool: Tool, dragging: bool) -> Option<egui::CursorIcon> {
    use egui::CursorIcon as C;
    match tool {
        Tool::Select | Tool::TextFx => None,
        Tool::Pan if dragging => Some(C::Grabbing),
        Tool::Pan => Some(C::Grab),
        Tool::Title => Some(C::Text),
        _ => Some(C::Crosshair),
    }
}

/// One width for every left-menu flyout, so the submenus line up.
const FLYOUT_WIDTH: f32 = 220.0;

/// Left rail button: icon above a small caption.
const RAIL_BUTTON: Vec2 = vec2(62.0, 52.0);
/// Short caption under each rail button; the full name stays the tooltip and accessible name.
fn rail_caption(name: &str) -> &str {
    match name {
        "Icon library" => "Icon",
        "Map tools" => "Map",
        _ => name,
    }
}

/// A rail button: the tool icon with its caption underneath, in the selected or hover colour.
fn rail_button(ui: &mut egui::Ui, size: Vec2, glyph: &str, name: &str, selected: bool) -> egui::Response {
    let response = ui.add(egui::Button::new("").min_size(size).selected(selected));
    let r = response.rect;
    let ink = ui.style().interact_selectable(&response, selected).fg_stroke.color;
    let icon_at = r.center_top() + vec2(0.0, r.height() * 0.4);
    let icon = crate::theme::tool_icon_size(44.0);
    let p = ui.painter();
    p.text(icon_at, egui::Align2::CENTER_CENTER, glyph, egui::FontId::proportional(icon), ink);
    p.text(
        r.center_bottom() - vec2(0.0, 6.0),
        egui::Align2::CENTER_BOTTOM,
        rail_caption(name),
        egui::FontId::proportional(11.0),
        ink,
    );
    response
}

fn flyout_mark(ui: &egui::Ui, r: Rect) {
    let c = r.right_bottom() - vec2(5.0, 5.0);
    ui.painter().add(egui::Shape::convex_polygon(
        vec![c, c - vec2(5.0, 0.0), c - vec2(0.0, 5.0)],
        ui.visuals().weak_text_color(),
        Stroke::NONE,
    ));
}

fn shape_icon(p: &Painter, r: Rect, s: Shape, col: Color32) {
    let st = Stroke::new(1.5, col);
    let (c, k) = (r.center(), r.width().min(r.height()) / 2.0);
    match s {
        Shape::Polygon => {
            // the same glyph as the area tool button
            crate::theme::paint_glyph_fit(p, c, k * 2.0, icon::POLYGON, col);
        }
        Shape::Rectangle => {
            p.rect_stroke(
                Rect::from_center_size(c, vec2(2.0 * k, 1.3 * k)),
                0.0,
                st,
                StrokeKind::Middle,
            );
        }
        Shape::Square => {
            p.rect_stroke(
                Rect::from_center_size(c, Vec2::splat(1.6 * k)),
                0.0,
                st,
                StrokeKind::Middle,
            );
        }
        Shape::Circle => {
            p.circle_stroke(c, k, st);
        }
        Shape::Freehand => crate::theme::paint_scribble(p, c, k * 2.0, col),
        Shape::Pen => {
            let (a, b) = (c + vec2(-k, k * 0.6), c + vec2(k, -k * 0.6));
            let mut pts = vec![a];
            pts.extend(bezier(
                a,
                c + vec2(-k * 0.2, -k * 1.2),
                c + vec2(k * 0.2, k * 1.2),
                b,
                16,
            ));
            p.add(egui::Shape::line(pts, st));
            p.circle_filled(a, 2.0, col);
            p.circle_filled(b, 2.0, col);
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn map_zoom_after_adding_layers() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        crate::theme::apply(&ctx);
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(Default::default()));
        let frame = |app: &mut App, events| {
            crate::theme::test_frame(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280., 850.))),
                    events,
                    ..Default::default()
                },
                |ui| {
                    app.workspace_panels(ui, &[]);
                    egui::CentralPanel::default().show(ui, |ui| app.center(ui));
                },
            )
        };
        frame(&mut app, vec![]);
        let p = app.map_rect.center();
        for _ in 0..2 {
            app.add_layer(Layer::new_marker(
                app.cam.center,
                String::new(),
                [255; 4],
                0.,
            ));
            frame(&mut app, vec![Event::PointerMoved(p)]);
        }
        let initial = app.cam.zoom;
        for (label, expected) in [("Zoom map in", initial + 1.), ("Zoom map out", initial)] {
            let tree = frame(&mut app, vec![])
                .platform_output
                .accesskit_update
                .unwrap();
            let (_, node) = tree
                .nodes
                .iter()
                .find(|(_, n)| n.label() == Some(label))
                .unwrap();
            let b = node.bounds().unwrap();
            let pos = pos2((b.x0 + b.x1) as f32 * 0.5, (b.y0 + b.y1) as f32 * 0.5);
            assert!(app.map_rect.contains(pos));
            for pressed in [true, false] {
                frame(
                    &mut app,
                    vec![
                        Event::PointerMoved(pos),
                        Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: Modifiers::NONE,
                        },
                    ],
                );
            }
            assert_eq!(app.cam.zoom, expected);
        }
        app.playing = true;
        frame(&mut app, vec![Event::PointerMoved(p)]);
        let zoom = app.cam.zoom;
        frame(&mut app, vec![Event::Zoom(2.)]);
        assert_eq!(app.cam.zoom, zoom + 1.);
        assert!(!app.playing);
        frame(
            &mut app,
            vec![Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Trackpad,
                delta: vec2(0., -40.),
                modifiers: Modifiers::NONE,
            }],
        );
        assert!(app.cam.zoom < zoom + 1.);
        app.add_layer(Layer::new_title("Title".into(), [0.5, 0.5], 0.));
        assert!(app.begin_canvas_text(2, p, app.map_rect));
        let zoom = app.cam.zoom;
        frame(
            &mut app,
            vec![Event::PointerMoved(p + vec2(160., 70.)), Event::Zoom(2.)],
        );
        assert!(app.cam.zoom > zoom);

        // Windows delivers wheel and Ctrl+wheel gestures as line deltas.
        for modifiers in [Modifiers::NONE, Modifiers::CTRL | Modifiers::COMMAND] {
            let zoom = app.cam.zoom;
            frame(
                &mut app,
                vec![Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Line,
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Wheel,
                    delta: vec2(0., 1.),
                    modifiers,
                }],
            );
            assert!(app.cam.zoom > zoom, "{modifiers:?}");
        }
    }

    #[test]
    fn double_click_blank_map_zooms_at_pointer() {
        for tool in [Tool::Select, Tool::Pan] {
            let ctx = egui::Context::default();
            let mut app = App::with_tiles(&ctx, TileCache::without_workers(Default::default()));
            app.project.globe = false;
            app.tool = tool;
            let rect = Rect::from_min_size(pos2(40., 20.), vec2(720., 480.));
            let point = rect.center() + vec2(80., 30.);
            let local = point - rect.min.to_vec2();
            let before = app.view(rect).unproject(local.into()).unwrap();
            let zoom = app.cam.zoom;
            for step in 0..=4 {
                let mut events = vec![Event::PointerMoved(point)];
                if step > 0 {
                    events.push(Event::PointerButton {
                        pos: point,
                        button: egui::PointerButton::Primary,
                        pressed: step % 2 == 1,
                        modifiers: Modifiers::NONE,
                    });
                }
                let _ = crate::theme::test_frame(&ctx, egui::RawInput {
                    screen_rect: Some(rect),
                    time: Some(step as f64 * 0.04),
                    events,
                    ..Default::default()
                }, |ui| {
                    let response = ui.interact(rect, ui.scope_id().with("map"), Sense::click_and_drag());
                    app.map_input(ui, &response, rect);
                });
                if step < 4 {
                    assert_eq!(app.cam.zoom, zoom);
                }
            }
            assert_eq!(app.cam.zoom, zoom + 1.);
            let after = app.view(rect).unproject(local.into()).unwrap();
            assert!((before[0] - after[0]).abs() < 1e-6 && (before[1] - after[1]).abs() < 1e-6);
        }
    }

    #[cfg(any(target_os = "macos", windows))]
    #[test]
    fn canvas_text_double_click_edits_and_undoes_a_title() {
        let ctx = egui::Context::default();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        app.add_layer(Layer::new_title("Original".into(), [0.5, 0.5], 0.));
        app.history = History::default();
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(720.0, 480.0));
        let point = rect.center();
        app.tex
            .title_hits
            .push((0, Rect::from_center_size(point, vec2(100., 40.))));
        let original = app.project.clone();
        let mut time = 0.0;
        let mut frame = |app: &mut App, events| {
            time += 0.025;
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(rect),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let response = ui.interact(
                        rect,
                        ui.scope_id().with("text-canvas"),
                        Sense::click_and_drag(),
                    );
                    app.map_input(ui, &response, rect);
                    app.canvas_text_editor(ui, rect);
                },
            );
            out.textures_delta.clear();
        };
        frame(&mut app, vec![]);
        for _ in 0..2 {
            let pointer = |pressed| Event::PointerButton {
                pos: point,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            frame(&mut app, vec![Event::PointerMoved(point), pointer(true)]);
            frame(&mut app, vec![pointer(false)]);
        }
        assert!(app.title_edit.is_some());

        let press = |key, modifiers| Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        frame(
            &mut app,
            vec![
                press(Key::A, Modifiers::COMMAND),
                Event::Text("เชียงใหม่".into()),
            ],
        );
        frame(&mut app, vec![press(Key::Enter, Modifiers::COMMAND)]);
        assert!(app.title_edit.is_none());
        assert!(matches!(&app.project.layers[0], Layer::Title { text, .. } if text == "เชียงใหม่"));
        assert_eq!(app.history.past, vec![original.clone()]);
        assert!(app.history.undo(&mut app.project));
        assert_eq!(app.project, original);

        assert!(app.begin_canvas_text(0, point, rect));
        frame(&mut app, vec![]);
        frame(&mut app, vec![Event::Text("cancel me".into())]);
        frame(&mut app, vec![press(Key::Escape, Modifiers::NONE)]);
        assert!(app.title_edit.is_none());
        assert_eq!(app.project, original);
    }

    #[test]
    fn canvas_text_click_and_drag_create_point_and_wrapping_titles() {
        let ctx = egui::Context::default();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(720., 480.));
        let first = pos2(120., 100.);
        let second = pos2(340., 220.);
        let last = second + vec2(180., 80.);
        let mut time = 0.0;
        let mut frame = |app: &mut App, events| {
            time += 0.05;
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(rect),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ui| {
                    app.finish_title_on_outside_press(ui.ctx());
                    let response = ui.interact(
                        rect,
                        ui.scope_id().with("title-placement"),
                        Sense::click_and_drag(),
                    );
                    app.map_input(ui, &response, rect);
                    app.canvas_text_editor(ui, rect);
                },
            );
            out.textures_delta.clear();
        };
        let button = |pos, pressed| Event::PointerButton {
            pos,
            pressed,
            button: egui::PointerButton::Primary,
            modifiers: Modifiers::NONE,
        };
        frame(&mut app, vec![]);
        app.set_tool(Tool::Title);
        frame(
            &mut app,
            vec![Event::PointerMoved(first), button(first, true)],
        );
        frame(&mut app, vec![button(first, false)]);
        assert!(app.title_edit.is_some());
        assert!(app.project.layers.is_empty());
        frame(&mut app, vec![Event::Text("Yangon".into())]);
        frame(
            &mut app,
            vec![Event::PointerMoved(second), button(second, true)],
        );
        frame(&mut app, vec![button(second, false)]);
        assert!(
            matches!(&app.project.layers[0], Layer::Title { text, width, origin_top_left: true, .. }
            if text == "Yangon" && *width == 0.0)
        );
        assert_eq!(app.history.past.len(), 1);

        app.set_tool(Tool::Title);
        frame(
            &mut app,
            vec![Event::PointerMoved(second), button(second, true)],
        );
        frame(&mut app, vec![Event::PointerMoved(last)]);
        frame(&mut app, vec![button(last, false)]);
        assert_eq!(app.project.layers.len(), 1);
        frame(
            &mut app,
            vec![Event::Text(
                "Chiang Mai and the mountains of northern Thailand".into(),
            )],
        );
        frame(
            &mut app,
            vec![Event::Key {
                key: Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::COMMAND,
            }],
        );
        assert!(
            matches!(&app.project.layers[1], Layer::Title { text, width, origin_top_left: true, .. }
            if text.starts_with("Chiang Mai") && (*width - 0.25).abs() < 0.001)
        );
        assert!(app.history.undo(&mut app.project));
        assert_eq!(app.project.layers.len(), 1);
    }

    #[test]
    fn workspace_layouts_reposition_panels_with_a_wider_inspector() {
        use crate::workspace::Layout;
        let measure = |layout| {
            let ctx = egui::Context::default();
            ctx.enable_accesskit();
            let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
            app.workspace_layout = layout;
            let mut map = Rect::NOTHING;
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 800.0))),
                    ..Default::default()
                },
                |ui| {
                    app.workspace_panels(ui, &[]);
                    map = ui.available_rect_before_wrap();
                },
            );
            out.textures_delta.clear();
            let tree = out.platform_output.accesskit_update.unwrap();
            let bounds = |label| {
                tree.nodes
                    .iter()
                    .find(|(_, node)| node.label() == Some(label))
                    .and_then(|(_, node)| node.bounds())
                    .unwrap_or_else(|| panic!("Missing workspace control {label}"))
            };
            (
                map,
                bounds("Save this frame as PNG").x0,
                bounds("Save this frame as PNG").width(),
            )
        };
        let (standard, standard_timeline_x, _) = measure(Layout::Standard);
        let (default_map, full_timeline_x, _) = measure(Layout::default());
        let (middle, middle_x, _) = measure(Layout::MiddleInspector);
        let (top, top_x, _) = measure(Layout::TopToolbar);
        assert!((middle_x - full_timeline_x).abs() < 1.0);
        assert!(top_x < full_timeline_x - 50.0);
        assert!(top.top() > default_map.top() + 50.0);
        assert!(top.left() < default_map.left() - 50.0);
        assert_eq!(top.right(), default_map.right());
        // Both right-inspector layouts start the timeline beside the rail.
        assert!((full_timeline_x - standard_timeline_x).abs() < 1.0);
        assert!(
            (default_map.right() - 820.0).abs() <= 1.0,
            "{default_map:?}"
        );
        assert!(middle.left() > standard.left() + 250.0);
        assert!(middle.right() > standard.right() + 250.0);
    }

    #[test]
    fn left_rail_runs_full_height_beside_the_timeline() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        app.workspace_layout = crate::workspace::Layout::FullWidthTimeline;
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1400.0, 1200.0));
        let mut tree = None;
        for _ in 0..3 {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ui| {
                    app.workspace_panels(ui, &[]);
                },
            );
            out.textures_delta.clear();
            tree = out.platform_output.accesskit_update;
        }
        let tree = tree.unwrap();
        let bounds = |label: &str| {
            tree.nodes
                .iter()
                .find(|(_, n)| n.label() == Some(label))
                .and_then(|(_, n)| n.bounds())
                .unwrap_or_else(|| panic!("missing {label}"))
        };
        let rail = bounds("Template");
        let zoom = bounds("Zoom timeline in");
        assert!(zoom.x0 > rail.x1, "timeline starts right of the rail: {zoom:?} {rail:?}");
        // nothing in the timeline sits under the rail: the rail column runs the full height
        let timeline_left = tree
            .nodes
            .iter()
            .filter_map(|(_, n)| n.bounds())
            .filter(|b| b.y0 >= zoom.y0 - 4.0)
            .map(|b| b.x0)
            .fold(f64::MAX, f64::min);
        assert!(timeline_left >= rail.x1, "timeline left edge {timeline_left}, rail {rail:?}");
    }

    #[test]
    fn line_inspector_actions_share_a_row_below_the_title() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        app.add_route(vec![[96.2, 16.8], [100.5, 13.8]]);
        let title = crate::timeline::display_name(&app.project, 0);
        let out = crate::theme::test_frame(&ctx, Default::default(), |ui| {
            ui.set_width(270.0);
            crate::inspector::show(ui, &mut app);
        });
        let tree = out.platform_output.accesskit_update.unwrap();
        let bounds = |name: &str| {
            tree.nodes.iter()
                .find(|(_, n)| n.label() == Some(name) || n.value() == Some(name))
                .and_then(|(_, n)| n.bounds())
                .unwrap_or_else(|| panic!("missing {name}"))
        };
        let edit = bounds("Edit points");
        let pin = bounds("Pin to map");
        assert!(bounds(&title).y1 <= edit.y0);
        assert!(edit.x1 <= pin.x0 && edit.y1 > pin.y0 && pin.y1 > edit.y0);
    }

    #[test]
    fn selected_chart_shows_the_inspector_in_a_short_window() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        app.workspace_layout = crate::workspace::Layout::FullWidthTimeline;
        app.add_chart([0.5, 0.5], [0.4, 0.4]);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 509.0));
        let mut map = Rect::NOTHING;
        let mut tree = None;
        for _ in 0..3 {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ui| {
                    app.workspace_panels(ui, &[]);
                    map = ui.available_rect_before_wrap();
                },
            );
            out.textures_delta.clear();
            tree = out.platform_output.accesskit_update;
        }
        let tree = tree.unwrap();
        let delete = tree
            .nodes
            .iter()
            .find(|(_, n)| n.label() == Some("Delete layer"))
            .and_then(|(_, n)| n.bounds());
        let delete = delete.expect("inspector controls for the chart");
        let _ = map;
        let widest = tree
            .nodes
            .iter()
            .filter_map(|(_, n)| n.bounds())
            .map(|b| b.x1)
            .fold(0.0, f64::max);
        assert!(
            widest <= 1000.5,
            "panel content stays inside the window: {widest}"
        );
        assert!(delete.x0 > 500.0, "inspector on the right: {delete:?}");
    }

    #[test]
    fn right_panel_edge_cannot_be_dragged() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        app.workspace_layout = crate::workspace::Layout::FullWidthTimeline;
        app.add_chart([0.5, 0.5], [0.4, 0.4]);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1400.0, 900.0));
        let frame = |app: &mut App, events: Vec<egui::Event>| {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ui| {
                    app.workspace_panels(ui, &[]);
                },
            );
            out.textures_delta.clear();
            out.platform_output
                .accesskit_update
                .unwrap()
                .nodes
                .into_iter()
                .find(|(_, n)| n.label() == Some("Delete layer"))
                .and_then(|(_, n)| n.bounds())
                .unwrap()
                .x0
        };
        let before = frame(&mut app, vec![]);
        // the panel edge sits a little left of its content
        let edge = Pos2::new(before as f32 - 9.0, 450.0);
        let press = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        frame(&mut app, vec![egui::Event::PointerMoved(edge)]);
        frame(&mut app, vec![press(edge, true)]);
        for x in [900., 800., 700.] {
            frame(
                &mut app,
                vec![egui::Event::PointerMoved(Pos2::new(x, 450.))],
            );
        }
        frame(&mut app, vec![press(Pos2::new(700., 450.), false)]);
        let after = frame(&mut app, vec![]);
        assert!(
            (after - before).abs() < 0.5,
            "panel moved from {before} to {after}"
        );
    }

    #[test]
    fn layer_panels_keep_the_right_panel_at_its_width() {
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1400.0, 900.0));
        let layers = [
            Layer::new_route(vec![[96., 17.], [100., 14.]], false),
            Layer::new_title("Hello".into(), [0.5, 0.5], 0.3),
            Layer::new_callout_from(&crate::project::CALLOUTS[0], [0., 0.]),
            Layer::new_text_fx(&crate::project::TEXT_FX[0], [0.5, 0.5]),
            Layer::new_chart([0.5, 0.5], [0.4, 0.4]),
        ];
        // the panel's left edge with nothing selected is the width to keep
        let left_edge = |layer: Option<Layer>| {
            let ctx = egui::Context::default();
            ctx.enable_accesskit();
            let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
            app.font_list = Some(std::sync::Arc::new(vec![
                "A very long installed font family name".into(),
            ]));
            app.workspace_layout = crate::workspace::Layout::FullWidthTimeline;
            if let Some(l) = layer {
                app.add_layer(l);
            }
            let mut edges = vec![];
            for _ in 0..8 {
                let mut out = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        ..Default::default()
                    },
                    |ui| {
                        app.workspace_panels(ui, &[]);
                    },
                );
                out.textures_delta.clear();
                let tree = out.platform_output.accesskit_update.unwrap();
                let x = tree
                    .nodes
                    .iter()
                    .filter(|(_, n)| matches!(n.label(), Some("Delete layer" | "Project")))
                    .filter_map(|(_, n)| n.bounds())
                    .map(|b| b.x0)
                    .fold(f64::MAX, f64::min);
                let widest = tree
                    .nodes
                    .iter()
                    .filter_map(|(_, n)| n.bounds())
                    .map(|b| b.x1)
                    .fold(0.0, f64::max);
                edges.push((x, widest));
            }
            edges
        };
        // a chart before the typography rows were added was the panel's usual width; any layer works as long as it fits
        let base = 1029.0;
        for layer in layers {
            let name = format!("{:?}", std::mem::discriminant(&layer));
            let e = left_edge(Some(layer));
            assert!(
                e.iter().all(|(_, w)| *w <= 1400.5),
                "{name} spills past the window: {e:?}"
            );
            assert!(
                e.iter().all(|(x, _)| (x - base).abs() < 0.5),
                "{name} panel is not the usual width {base}: {e:?}"
            );
        }
    }

    #[test]
    fn text_typography_and_preset_styles() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        app.font_list = Some(std::sync::Arc::new(vec!["Alpha".into(), "Beta".into()]));
        app.add_layer(Layer::new_title("Hello".into(), [0.5, 0.5], 0.3));
        let render = |app: &mut App, events: Vec<egui::Event>| {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(420., 4000.))),
                    events,
                    ..Default::default()
                },
                |ui| crate::inspector::show(ui, app),
            );
            out.textures_delta.clear();
            out.platform_output
                .accesskit_update
                .unwrap()
                .nodes
                .into_iter()
                .filter_map(|(_, n)| Some((n.label().or(n.value())?.to_owned(), n.bounds()?)))
                .collect::<Vec<_>>()
        };
        let shown = render(&mut app, vec![]);
        let y = |label: &str| {
            shown
                .iter()
                .filter(|(l, _)| l == label)
                .map(|(_, b)| b.y0)
                .fold(f64::MAX, f64::min)
        };
        let order = [
            "Typography",
            "Next font",
            "Larger font size",
            "Line height",
            "Letter spacing",
            "Alignment",
            "Upper",
            "Colour",
            "Preset style",
        ];
        for pair in order.windows(2) {
            assert!(
                y(pair[0]) <= y(pair[1]) && y(pair[1]) < f64::MAX,
                "{} before {}: {shown:?}",
                pair[0],
                pair[1]
            );
        }
        assert_eq!(
            shown
                .iter()
                .filter(|(l, _)| l.starts_with("Text style: "))
                .count(),
            23,
            "No style plus 22 presets"
        );
        for label in [
            "Larger font size",
            "Smaller font size",
            "More character spacing",
            "Less line spacing",
            "Align left",
            "Align centre",
            "Align right",
            "Underline",
            "Italic",
        ] {
            assert!(shown.iter().any(|(l, _)| l == label), "missing {label}");
        }
        assert_eq!(y("Line height"), y("Letter spacing"));
        // one search box only: the one inside the open font list
        assert!(!shown.iter().any(|(l, _)| l.contains("Search fonts")));

        let click = |app: &mut App, label: &str| {
            let shown = render(app, vec![]);
            let b = shown
                .iter()
                .find(|(l, _)| l == label)
                .unwrap_or_else(|| panic!("{label}"))
                .1;
            let at = Pos2::new(((b.x0 + b.x1) / 2.) as f32, ((b.y0 + b.y1) / 2.) as f32);
            let button = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            render(app, vec![egui::Event::PointerMoved(at)]);
            render(app, vec![button(true), button(false)]);
            render(app, vec![]);
        };
        let before = app.project.clone();
        let commits = app.history.past.len();
        click(&mut app, "Text style: Yellow box");
        assert!(
            matches!(&app.project.layers[0], Layer::Title { color: [0, 0, 0, 255], background, .. } if background[3] == 255 && background[0] > 200 && background[2] < 100)
        );
        assert_eq!(app.history.past.len(), commits + 1, "one undo step");
        assert!(app.history.undo(&mut app.project));
        assert_eq!(app.project.layers, before.layers);

        click(&mut app, "Next font");
        assert!(
            matches!(&app.project.layers[0], Layer::Title { font, .. } if font == "Alpha"),
            "System steps to the first font"
        );
    }

    #[test]
    fn left_toolbar_groups_map_text_and_media_in_one_column() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let folder = tempfile::tempdir().unwrap();
        let mut app = App::with_tiles(
            &ctx,
            TileCache::without_workers(folder.path().join("tiles")),
        );
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| app.tool_strip(ui));
        output.textures_delta.clear();
        let tree = output.platform_output.accesskit_update.unwrap();
        // Map tools, drawing, text, media and audio.
        let order = [
            "Add",
            "Select",
            "Map tools",
            "Pin",
            "Line",
            "Area",
            "Text",
            "Callout",
            "Template",
            "Image",
            "Icon library",
            "Chart",
            "Audio",
        ];
        let bounds = |label| {
            tree.nodes
                .iter()
                .find(|(_, node)| node.label() == Some(label))
                .and_then(|(_, node)| node.bounds())
                .unwrap_or_else(|| panic!("Missing toolbar button {label}"))
        };
        let first = bounds("Select");
        let mut last_y = f64::MIN;
        for label in order {
            let b = bounds(label);
            assert!(
                (b.x0 - first.x0).abs() <= 0.1,
                "{label} is in the one column"
            );
            assert!((b.width() - RAIL_BUTTON.x as f64).abs() <= 0.1, "{label} width");
            assert!(b.y0 > last_y, "{label} comes after the previous tool");
            if last_y > f64::MIN {
                assert!(
                    (b.y0 - last_y - RAIL_BUTTON.y as f64 - 2.0).abs() <= 0.5,
                    "{label} follows with no divider ({})",
                    b.y0 - last_y
                );
            }
            last_y = b.y0;
            // a small caption under the icon, inside the button
            let caption = rail_caption(label);
            let text = output
                .shapes
                .iter()
                .find_map(|c| match &c.shape {
                    egui::Shape::Text(t) if t.galley.text() == caption => {
                        Some(t.visual_bounding_rect())
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("{label} has no caption {caption}"));
            assert!(
                text.min.x >= b.x0 as f32 && text.max.x <= b.x1 as f32 && text.max.y <= b.y1 as f32,
                "{caption} fits its button"
            );
        }
        for gone in [
            "Overlay image",
            "Pop-up image",
            "Arrow",
            "3D model",
            "Add media",
            "Pan",
        ] {
            assert!(
                !tree
                    .nodes
                    .iter()
                    .any(|(_, node)| node.label() == Some(gone)),
                "{gone} lives in a flyout"
            );
        }
        for gone in [
            "Text effects",
            "Intro templates",
            "Motion templates",
            "Track an object",
        ] {
            assert!(
                !tree
                    .nodes
                    .iter()
                    .any(|(_, node)| node.label() == Some(gone)),
                "{gone} moved into Templates"
            );
        }
        assert!(
            !tree
                .nodes
                .iter()
                .any(|(_, node)| node.label() == Some("Map settings"))
        );
    }

    #[test]
    fn map_settings_has_one_header_and_feature_toggles() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        crate::theme::apply(&ctx);
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        app.map_settings = true;
        app.tiles.set_mode(crate::tiles::Mode::Bundled);
        app.project.style = crate::project::MapStyle::Detailed;
        let mut tree = None;
        for _ in 0..3 {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                app.map_settings_window(ui.ctx());
            });
            out.textures_delta.clear();
            tree = out.platform_output.accesskit_update;
        }
        let tree = tree.unwrap();
        let labels: Vec<&str> = tree.nodes.iter().filter_map(|(_, n)| n.label()).collect();
        let closes = labels.iter().filter(|l| l.starts_with("Close")).count();
        assert!(closes <= 1, "one close button: {labels:?}");
        assert!(!labels.contains(&"Map"), "no second heading: {labels:?}");
        let right = |name: &str| {
            tree.nodes
                .iter()
                .filter(|(_, n)| n.label() == Some(name) && n.role() == egui::accesskit::Role::Button)
                .find_map(|(_, n)| n.bounds())
                .map(|b| b.x1)
                .unwrap_or_else(|| panic!("{name}"))
        };
        assert!(
            (right("Close") - right("Dark")).abs() < 1.0,
            "close lines up with the last style column: {} vs {}", right("Close"), right("Dark")
        );
        for gone in ["3D lighting", "Motion blur", "Strong"] {
            assert!(!labels.contains(&gone), "{gone} is not a map setting: {labels:?}");
        }
        for name in ["Labels", "Language", "Label size", "Country borders", "Roads", "Globe"] {
            assert!(
                tree.nodes.iter().any(|(_, n)| n.label().or(n.value()) == Some(name)),
                "{name} row: {labels:?}"
            );
        }
        let shows = tree.nodes.iter().filter(|(_, n)| n.label() == Some("Show") && !n.is_disabled()).count();
        assert_eq!(shows, 3, "labels, borders and roads each have a Show/Hide: {labels:?}");
    }

    #[test]
    fn map_settings_only_offer_supported_features() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(Default::default()));
        app.tiles.set_mode(crate::tiles::Mode::Auto);
        app.map_settings = true;
        use project::MapStyle::*;
        for style in project::MapStyle::PICKER {
            let roads = matches!(style, Satellite | Detailed);
            app.project.style = style;
            let _ = crate::theme::test_frame(&ctx, Default::default(), |ui| app.map_settings_window(ui.ctx()));
            let out = crate::theme::test_frame(&ctx, Default::default(), |ui| app.map_settings_window(ui.ctx()));
            let tree = out.platform_output.accesskit_update.unwrap();
            let has = |name| tree.nodes.iter().any(|(_, n)| n.label().or(n.value()) == Some(name));
            assert!(has("Country borders"), "{style:?}");
            assert_eq!(has("State/province borders"), style == Satellite);
            assert_eq!(has("Roads"), roads, "{style:?}");
            assert!(!has("Map tiles") && !has("Cache only") && !has("Download missing"));
        }
    }

    #[test]
    fn online_borders_and_roads_can_be_hidden_from_the_bundled_map() {
        let p = |borders, roads| Project { map_borders: borders, map_roads: roads, ..Project::default() };
        let online = crate::tiles::Mode::Online;
        let light = crate::project::MapStyle::Light;
        assert!(!crate::scene::draws_atlas(&p(true, true), online, light), "online look while both show");
        assert!(crate::scene::draws_atlas(&p(false, true), online, light));
        assert!(!crate::scene::draws_atlas(&p(true, false), online, light));
        assert!(crate::scene::draws_atlas(&p(true, false), online, crate::project::MapStyle::Detailed));
        assert!(
            !crate::scene::draws_atlas(&p(false, false), online, crate::project::MapStyle::Satellite),
            "imagery has no bundled stand-in"
        );
    }

    #[test]
    fn dialog_keyboard_navigation_and_escape_leave_the_project_intact() {
        let dir = tempfile::tempdir().unwrap();
        for kind in ["recovery", "unsaved", "map", "archive", "shortcuts", "export"] {
            let ctx = egui::Context::default();
            crate::theme::apply(&ctx);
            let mut app = App::with_tiles(&ctx, TileCache::without_workers(dir.path().join("tiles")));
            let path = dir.path().join("snapshot.omv");
            project::save(&app.project, &path).unwrap();
            let error = "Import failed. ".repeat(500);
            match kind {
                "recovery" => app.recovery_candidate = Some(path.clone()),
                "unsaved" => app.unsaved_prompt = Some(Unsaved::New),
                "map" => app.map_import = Some(crate::import::selection::Dialog::Error(error)),
                "archive" => app.model_archive = Some(crate::model3d::archive::Picker::Failed(error)),
                "shortcuts" => app.shortcuts.open = true,
                _ => app.export_open = true,
            }
            app.tool = Tool::Marker;
            let before = app.project.clone();
            let steps = if kind == "shortcuts" { 24 } else { 1 };
            let mut focus_visible = false;
            for key in [None, None].into_iter()
                .chain(std::iter::repeat_n(Some(Key::Tab), steps))
                .chain(std::iter::repeat_n(None, 30))
                .chain([Some(Key::Escape)])
            {
                let mut input = crate::gallery::tests::input(None);
                input.screen_rect = Some(Rect::from_min_size(Pos2::ZERO, vec2(680., 420.)));
                if let Some(key) = key {
                    input.events.push(Event::Key {
                        key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE,
                    });
                }
                let _ = crate::theme::test_frame(&ctx, input, |_| {
                    assert!(app.keys(&ctx).is_empty());
                    app.recovery_window(&ctx);
                    app.unsaved_dialog(&ctx);
                    app.map_import_window(&ctx);
                    app.model_archive_window(&ctx);
                    app.shortcuts.show(&ctx, Pos2::ZERO);
                    app.export_window(&ctx, None);
                    crate::theme::note_focus(&ctx);
                });
                if key == Some(Key::Tab) {
                    assert!(ctx.memory(|m| m.focused().is_some()), "Tab in {kind}");
                }
                if kind == "shortcuts" && key != Some(Key::Escape) {
                    if let Some(response) = ctx.memory(|m| m.focused()).and_then(|id| ctx.read_response(id)) {
                        focus_visible = response.interact_rect.contains(response.rect.center());
                    }
                }
            }
            if kind == "shortcuts" {
                assert!(focus_visible, "Tab must scroll the focused shortcut into view");
            }
            assert!(app.recovery_candidate.is_none() && path.exists(), "{kind}");
            assert!(app.unsaved_prompt.is_none() && app.map_import.is_none(), "{kind}");
            assert!(app.model_archive.is_none() && !app.shortcuts.open && !app.export_open, "{kind}");
            assert_eq!(app.tool, Tool::Marker);
            assert_eq!(app.project, before);
        }
    }

    #[test]
    fn export_owns_keyboard_input_and_escape_preserves_the_editor() {
        let ctx = egui::Context::default();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        app.export_open = true;
        app.tool = Tool::Marker;
        let before = app.project.clone();
        for key in [None, None, Some(Key::Delete), Some(Key::Escape)] {
            let mut input = crate::gallery::tests::input(None);
            if let Some(key) = key {
                input.events.push(Event::Key {
                    key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE,
                });
            }
            let _ = crate::theme::test_frame(&ctx, input, |_| {
                assert!(app.keys(&ctx).is_empty());
                app.export_window(&ctx, None);
            });
            assert_eq!(app.export_open, key != Some(Key::Escape));
        }
        assert_eq!(app.tool, Tool::Marker);
        assert_eq!(app.project, before);
    }

    #[test]
    fn custom_keys_drive_tools_playback_and_timeline_actions() {
        let folder = tempfile::tempdir().unwrap();
        let prefs = folder.path().join("shortcuts.json");
        std::fs::write(
            &prefs,
            br#"{"pin":{"key":"F7"},"play":{"key":"F8"},"split":{"key":"F9"},"export":{"key":"F10"}}"#,
        )
        .unwrap();
        let ctx = egui::Context::default();
        let mut app = App::with_tiles(
            &ctx,
            TileCache::without_workers(folder.path().join("tiles")),
        );
        app.shortcuts = Shortcuts::load(prefs);
        app.project
            .layers
            .push(Layer::new_title("Heading".into(), [0.5, 0.5], 0.));
        app.sel = Selection::Layer(0);
        app.playhead = 1.;
        let mut send = |key, pressed| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events: vec![Event::Key {
                        key,
                        physical_key: None,
                        pressed,
                        repeat: false,
                        modifiers: Modifiers::NONE,
                    }],
                    ..Default::default()
                },
                |ui| {
                    let actions = app.keys(&ctx);
                    timeline::show(
                        ui,
                        &mut app.project,
                        &mut app.playhead,
                        &mut app.sel,
                        &mut app.tl,
                        &mut app.history,
                        app.cam,
                        &app.audio,
                        &app.shortcuts,
                        &actions,
                    );
                },
            );
            output.textures_delta.clear();
        };
        send(Key::M, true);
        send(Key::F7, true);
        send(Key::Space, true);
        send(Key::Space, false);
        send(Key::S, true);
        send(Key::F9, true);
        send(Key::F8, true);
        send(Key::F10, true);
        assert_eq!(app.tool, Tool::Marker);
        assert!(app.playing);
        assert!(app.export_open);
        assert_eq!(app.project.layers.len(), 2);
        assert_eq!(app.history.past.len(), 1);
    }

    #[test]
    fn sound_library_inserts_an_editable_clip_at_playhead_in_one_undo_step() {
        let ctx = egui::Context::default();
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(dir.path().join("tiles")));
        let before = app.project.clone();
        app.playhead = 2.25;
        let sound = &crate::sound_library::SOUNDS[0];
        app.add_library_sound(sound, dir.path()).unwrap();
        assert_eq!(app.sel, Selection::Audio(0));
        let clip = &app.project.audio[0];
        assert_eq!(clip.start, 2.25);
        assert_eq!(clip.label(), sound.name);
        assert_eq!(clip.play_len(), sound.seconds());
        assert!(clip.path.is_file());
        assert!(
            clip.asset_ref
                .as_deref()
                .is_some_and(crate::sound_library::is_reference)
        );
        assert_eq!(app.history.past, vec![before]);
    }

    include!("model_shadow_app_tests.rs");
    include!("rain_app_tests.rs");
    include!("motion/app_tests.rs");
    include!("templates/app_tests.rs");

    #[test]
    fn marker_label_editor_accepts_shift_enter_and_can_enable_wrapping() {
        let ctx = egui::Context::default();
        crate::inspector::enable_advanced_for_test(&ctx);
        ctx.all_styles_mut(|style| style.animation_time = 0.);
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        app.project.insert_layer(
            0,
            Layer::new_marker([98.99, 18.78], String::new(), [255; 4], 0.),
            Default::default(),
        );
        app.sel = Selection::Layer(0);
        let before = app.project.clone();
        let render = |app: &mut App, events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(480., 1800.))),
                    events,
                    ..Default::default()
                },
                |ui| crate::inspector::show(ui, app),
            );
            output.textures_delta.clear();
            output
        };
        fn find_text(shape: &egui::Shape, label: &str) -> Option<Pos2> {
            match shape {
                egui::Shape::Text(text) if text.galley.text() == label => {
                    Some(text.visual_bounding_rect().center())
                }
                egui::Shape::Vec(shapes) => shapes.iter().find_map(|shape| find_text(shape, label)),
                _ => None,
            }
        }
        let find = |output: &egui::FullOutput, label| {
            output
                .shapes
                .iter()
                .find_map(|item| find_text(&item.shape, label))
                .unwrap_or_else(|| panic!("Missing {label}"))
        };
        let pointer = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let enter = |modifiers| egui::Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        render(&mut app, vec![]);
        let pos = find(&render(&mut app, vec![]), "Pin label");
        render(
            &mut app,
            vec![egui::Event::PointerMoved(pos), pointer(pos, true)],
        );
        render(&mut app, vec![pointer(pos, false)]);
        render(&mut app, vec![egui::Event::Text("Chiang Mai".into())]);
        render(
            &mut app,
            vec![
                enter(Modifiers::SHIFT),
                egui::Event::Text("Night market".into()),
            ],
        );
        assert!(ctx.egui_wants_keyboard_input());
        let output = render(&mut app, vec![enter(Modifiers::NONE)]);
        assert!(!ctx.egui_wants_keyboard_input());
        let Layer::Marker { label, badge, .. } = &app.project.layers[0] else {
            panic!()
        };
        assert_eq!(label, "Chiang Mai\nNight market");
        assert_eq!(timeline::display_name(&app.project, 0), "Chiang Mai");
        assert_eq!(badge.label_width, None);
        // wrapping lives under the label's Advanced font settings
        let advanced = find(&output, "Advanced");
        render(
            &mut app,
            vec![egui::Event::PointerMoved(advanced), pointer(advanced, true)],
        );
        let output = render(&mut app, vec![pointer(advanced, false)]);
        let pos = find(&output, "Wrap label");
        render(
            &mut app,
            vec![egui::Event::PointerMoved(pos), pointer(pos, true)],
        );
        render(&mut app, vec![pointer(pos, false)]);
        let Layer::Marker { badge, .. } = &app.project.layers[0] else {
            panic!()
        };
        assert_eq!(badge.label_width, Some(2.2));
        assert!(app.history.undo(&mut app.project));
        assert!(app.history.undo(&mut app.project));
        assert_eq!(app.project, before);
        assert!(!app.history.undo(&mut app.project));
    }

    #[test]
    fn marker_exit_inspector_previews_the_end_and_commits_once() {
        use crate::project::MarkerExit;

        let ctx = egui::Context::default();
        ctx.all_styles_mut(|style| style.animation_time = 0.);
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        let mut marker = Layer::new_marker([96.16, 16.78], "Yangon".into(), [255; 4], 0.);
        if let Layer::Marker { end, .. } = &mut marker {
            *end = Some(3.);
        }
        app.project.insert_layer(0, marker, Default::default());
        app.sel = Selection::Layer(0);
        let before = app.project.clone();
        let render = |app: &mut App, events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(480., 1800.))),
                    events,
                    ..Default::default()
                },
                |ui| crate::inspector::show(ui, app),
            );
            output.textures_delta.clear();
            output
        };
        ctx.enable_accesskit();
        render(&mut app, vec![]);
        // cards show no names; find the "Zoom out" card by its accessible name
        let click = crate::gallery::tests::center(
            &render(&mut app, vec![]).platform_output.accesskit_update.unwrap(),
            "Zoom out",
        );
        let button = |pressed| egui::Event::PointerButton {
            pos: click,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        render(
            &mut app,
            vec![egui::Event::PointerMoved(click), button(true)],
        );
        render(&mut app, vec![button(false)]);
        let Layer::Marker { exit, fade_out, .. } = app.project.layers[0] else {
            panic!()
        };
        assert_eq!((exit, fade_out), (Some(MarkerExit::ZoomOut), 0.5));
        assert!(app.playing);
        assert!((app.playhead - 1.9).abs() < 1e-5);
        assert_eq!(app.preview_until, Some(3.));
        assert!(app.history.undo(&mut app.project));
        assert_eq!(app.project, before);
        assert!(!app.history.undo(&mut app.project));
    }

    include!("model_attachment_app_tests.rs");
    include!("model_attachment_text_app_tests.rs");
    use super::*;
    #[test]
    fn model_path_canvas_grips_commit_cancel_and_delete() {
        use crate::model_path_edit::{Edit, Grip};
        fn fixture() -> (egui::Context, App, Rect) {
            let ctx = egui::Context::default();
            let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
            app.project.layers = vec![Layer::Model(crate::model3d::fixture())];
            app.project.ensure_ids();
            app.project.meta[0].model_motion.path = Some(
                crate::motion_path::Path::new(vec![[-0.001, 0.], [0.001, 0.]], 0., 4.).unwrap(),
            );
            app.sel = Selection::Layer(0);
            app.cam = crate::project::Camera {
                center: [0., 0.],
                zoom: 17.,
                bearing: 0.,
                pitch: 0.,
            };
            let rect = Rect::from_min_size(Pos2::ZERO, vec2(640., 480.));
            app.map_rect = rect;
            app.canvas_rect = app.map_rect;
            app.playhead = 1.;
            assert!(crate::model_path_edit::edit(
                &mut app.project,
                0,
                1.,
                Edit::Curves(true)
            ));
            (ctx, app, rect)
        }
        fn send(
            ctx: &egui::Context,
            app: &mut App,
            rect: Rect,
            events: Vec<egui::Event>,
            time: f64,
        ) {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(rect),
                    events,
                    time: Some(time),
                    ..Default::default()
                },
                |ui| {
                    app.keys(ctx);
                    let response = ui.interact(
                        rect,
                        egui::Id::unique("model-path-grips"),
                        egui::Sense::click_and_drag(),
                    );
                    app.map_input(ui, &response, rect);
                },
            );
            out.textures_delta.clear();
        }
        let click = |p, pressed| egui::Event::PointerButton {
            pos: p,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        for grip in [
            Grip::Anchor(0),
            Grip::Midpoint(0),
            Grip::Tangent {
                index: 0,
                back: false,
            },
        ] {
            let (ctx, mut app, rect) = fixture();
            if matches!(grip, Grip::Anchor(_)) {
                app.project
                    .layers
                    .push(Layer::Model(crate::model3d::fixture()));
                app.project.ensure_ids();
            }
            let owner = app.project.meta(0).id;
            let before = app.project.clone();
            let view = app.view(rect);
            let from = crate::model_path_edit::grips(&app.project, 0, 1., &view, rect)
                .iter()
                .find(|(g, _)| *g == grip)
                .unwrap()
                .1;
            let to = from + vec2(0., 30.);
            send(&ctx, &mut app, rect, vec![], 0.);
            send(
                &ctx,
                &mut app,
                rect,
                vec![egui::Event::PointerMoved(from)],
                0.1,
            );
            send(&ctx, &mut app, rect, vec![click(from, true)], 0.2);
            send(
                &ctx,
                &mut app,
                rect,
                vec![egui::Event::PointerMoved(to)],
                0.3,
            );
            let to = if matches!(grip, Grip::Anchor(_)) {
                app.project.swap_layers(0, 1);
                let target = to + vec2(0., 10.);
                send(
                    &ctx,
                    &mut app,
                    rect,
                    vec![egui::Event::PointerMoved(target)],
                    0.35,
                );
                target
            } else {
                to
            };
            send(&ctx, &mut app, rect, vec![click(to, false)], 0.4);
            assert_ne!(app.project, before, "{grip:?}");
            let index = app.project.meta.iter().position(|m| m.id == owner).unwrap();
            assert_eq!(
                app.project.meta[index]
                    .model_motion
                    .path
                    .as_ref()
                    .unwrap()
                    .points
                    .len(),
                if matches!(grip, Grip::Midpoint(_)) {
                    3
                } else {
                    2
                }
            );
            if matches!(grip, Grip::Anchor(_)) {
                assert_eq!(index, 1);
                assert!(app.project.meta[0].model_motion.path.is_none());
            }
            assert!(app.history.undo(&mut app.project));
            assert_eq!(app.project, before);
            assert!(!app.history.undo(&mut app.project));
        }
        let (ctx, mut app, rect) = fixture();
        let before = app.project.clone();
        let view = app.view(rect);
        let point = crate::model_path_edit::grips(&app.project, 0, 1., &view, rect)
            .iter()
            .find(|(g, _)| matches!(g, Grip::Midpoint(_)))
            .unwrap()
            .1;
        app.drag = app.start_model_path_drag(&view, rect, point);
        assert_ne!(app.project, before);
        send(
            &ctx,
            &mut app,
            rect,
            vec![egui::Event::Key {
                key: Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Default::default(),
            }],
            0.,
        );
        assert_eq!(app.project, before);
        app.drag = app.start_model_path_drag(&view, rect, point);
        app.set_tool(Tool::Pan);
        assert_eq!(app.project, before);
        app.set_tool(Tool::Select);
        assert!(crate::model_path_edit::edit(
            &mut app.project,
            0,
            1.,
            Edit::Insert(0, [0., 0.])
        ));
        let before = app.project.clone();
        let point = crate::model_path_edit::grips(&app.project, 0, 1., &view, rect)
            .iter()
            .find(|(g, _)| *g == Grip::Anchor(1))
            .unwrap()
            .1;
        send(&ctx, &mut app, rect, vec![], 1.);
        for (i, pressed) in [true, false, true, false].into_iter().enumerate() {
            send(
                &ctx,
                &mut app,
                rect,
                vec![egui::Event::PointerMoved(point), click(point, pressed)],
                2. + i as f64 * 0.06,
            );
        }
        assert_eq!(
            app.project.meta[0]
                .model_motion
                .path
                .as_ref()
                .unwrap()
                .points
                .len(),
            2
        );
        assert!(app.history.undo(&mut app.project));
        assert_eq!(app.project, before);
    }
    #[test]
    fn model_path_pen_keeps_curve_anchors_and_playback_settings() {
        let ctx = egui::Context::default();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        app.project.layers = vec![Layer::Model(crate::model3d::fixture())];
        app.project.ensure_ids();
        app.cam = crate::project::Camera {
            center: [0., 0.],
            zoom: 17.,
            bearing: 0.,
            pitch: 0.,
        };
        app.map_rect = Rect::from_min_size(Pos2::ZERO, vec2(640., 480.));
        app.canvas_rect = app.map_rect;
        let mut path = crate::motion_path::Path::new(vec![[0., 0.], [0.001, 0.]], 0., 4.).unwrap();
        path.speed = 2.;
        path.repeat = true;
        path.wait = 1.;
        app.project.meta[0].model_motion.path = Some(path);
        let before = app.project.clone();
        assert!(app.begin_layer_curve_path(0));
        app.draft.pen = vec![
            ([-0.0005, 0.], vec2(0., -40.)),
            ([0.0005, 0.], vec2(0., 40.)),
        ];
        app.finish_draft();
        assert_eq!(app.project.layers.len(), 1);
        let path = app.project.meta[0].model_motion.path.as_ref().unwrap();
        assert_eq!(path.points.len(), 2);
        assert_eq!(path.curve.len(), 2);
        assert!(path.geometry().unwrap().len() > 2);
        assert_eq!(path.speed, 2.);
        assert!(path.repeat);
        assert_eq!(path.wait, 1.);
        assert!(app.history.undo(&mut app.project));
        assert_eq!(app.project, before);
    }
    #[test]
    fn model_path_canvas_points_undo_enter_escape_and_deleted_target() {
        let ctx = egui::Context::default();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        app.project.layers = vec![Layer::Model(crate::model3d::fixture())];
        app.project.ensure_ids();
        app.cam = crate::project::Camera {
            center: [0., 0.],
            zoom: 17.,
            bearing: 0.,
            pitch: 0.,
        };
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(640., 480.));
        app.map_rect = rect;
        app.canvas_rect = app.map_rect;
        let before = app.project.clone();
        assert!(app.begin_layer_path(0));
        fn send(app: &mut App, ctx: &egui::Context, rect: Rect, mut events: Vec<egui::Event>) {
            let modifiers = events
                .iter()
                .find_map(|e| {
                    if let egui::Event::Key { modifiers, .. } = e {
                        Some(*modifiers)
                    } else {
                        None
                    }
                })
                .unwrap_or_default();
            events.insert(0, egui::Event::ModifiersChanged(modifiers));
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(rect),
                    events,
                    ..Default::default()
                },
                |ui| {
                    app.keys(ctx);
                    let response = ui.interact(
                        rect,
                        egui::Id::unique("model-path-canvas"),
                        egui::Sense::click_and_drag(),
                    );
                    app.map_input(ui, &response, rect);
                },
            );
            out.textures_delta.clear();
        }
        let click = |point, pressed| egui::Event::PointerButton {
            pos: point,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        let key = |key, modifiers| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        send(&mut app, &ctx, rect, vec![]);
        for point in [pos2(200., 240.), pos2(400., 240.)] {
            send(
                &mut app,
                &ctx,
                rect,
                vec![egui::Event::PointerMoved(point), click(point, true)],
            );
            send(&mut app, &ctx, rect, vec![click(point, false)]);
        }
        assert_eq!(app.draft.pts.len(), 2);
        assert_eq!(app.project, before);
        send(&mut app, &ctx, rect, vec![key(Key::Z, Modifiers::COMMAND)]);
        assert_eq!(app.draft.pts.len(), 1);
        assert_eq!(app.project, before);
        let point = pos2(440., 240.);
        send(
            &mut app,
            &ctx,
            rect,
            vec![egui::Event::PointerMoved(point), click(point, true)],
        );
        send(&mut app, &ctx, rect, vec![click(point, false)]);
        send(&mut app, &ctx, rect, vec![key(Key::Enter, Modifiers::NONE)]);
        assert_eq!(app.project.layers.len(), 1);
        assert_eq!(
            app.project.meta[0]
                .model_motion
                .path
                .as_ref()
                .unwrap()
                .points
                .len(),
            2
        );
        assert!(app.history.undo(&mut app.project));
        assert_eq!(app.project, before);
        assert!(app.begin_layer_path(0));
        app.draft.pts = vec![[0., 0.]];
        send(
            &mut app,
            &ctx,
            rect,
            vec![key(Key::Escape, Modifiers::NONE)],
        );
        assert!(app.layer_path_target.is_none());
        assert!(app.draft.pts.is_empty());
        assert_eq!(app.project, before);
        assert_eq!(app.tool, Tool::Select);
        assert!(app.begin_layer_path(0));
        app.project.layers.clear();
        app.project.meta.clear();
        let deleted = app.project.clone();
        app.draft.pts = vec![[0., 0.], [1., 0.]];
        app.finish_draft();
        assert_eq!(app.project, deleted);
        assert!(app.layer_path_target.is_none());
    }
    #[test]
    fn map_object_library_places_editable_art_in_one_undo_step() {
        let ctx = egui::Context::default();
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        app.cam = Camera {
            center: [100.5, 13.75],
            zoom: 12.,
            bearing: 0.,
            pitch: 0.,
        };
        app.playhead = 2.;
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(900., 720.));
        app.map_rect = rect;
        app.canvas_rect = app.map_rect;
        app.set_tool(Tool::Amenity);
        ctx.data_mut(|d| {
            d.insert_temp(
                egui::Id::unique("amenity_gallery"),
                crate::gallery::Filter {
                    query: "tuk".into(),
                    category: None,
                },
            )
        });
        let original = app.project.clone();
        let frame = |app: &mut App, events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(rect),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let response = ui.interact(
                        rect,
                        egui::Id::unique("object-map"),
                        egui::Sense::click_and_drag(),
                    );
                    app.map_input(ui, &response, rect);
                    app.amenity_window(&ctx);
                },
            );
            output.textures_delta.clear();
            output
        };
        let click = |app: &mut App, target| {
            let pointer = |pressed| egui::Event::PointerButton {
                pos: target,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            frame(app, vec![egui::Event::PointerMoved(target), pointer(true)]);
            frame(app, vec![pointer(false)]);
        };
        ctx.enable_accesskit();
        // icon tiles show no name; find the Tuk-tuk tile by its accessible name
        let button = button_center(&ctx, rect, "Tuk-tuk", || app.amenity_window(&ctx));
        click(&mut app, button);
        assert_eq!(app.amenity, "draw:tuk-tuk");
        assert_eq!(app.project, original);
        // the library drawer covers the map's left edge, so place on the open right side
        click(&mut app, rect.right_center() - vec2(150., 0.));
        assert!(
            matches!(app.project.layers.as_slice(), [Layer::Marker { icon, label, appear, .. }] if icon == "draw:tuk-tuk" && label.is_empty() && *appear == 2.)
        );
        let meta = app.project.meta(0);
        assert_eq!(meta.name, "Tuk-tuk");
        assert!(!meta.amenity_animation.unwrap().badge);
        assert_eq!(app.tool, Tool::Select);
        assert!(app.history.undo(&mut app.project));
        assert_eq!(app.project, original);
        assert!(app.history.redo(&mut app.project));
        assert_eq!(app.project.meta(0), meta);
    }

    #[test]
    fn map_object_curve_can_be_drawn_picked_and_undone() {
        let ctx = egui::Context::default();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        app.cam = Camera {
            center: [100.5, 13.75],
            zoom: 14.,
            pitch: 0.,
            bearing: 0.,
        };
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(640., 480.));
        app.map_rect = rect;
        app.canvas_rect = app.map_rect;
        for layer in [
            Layer::new_marker([100.48, 13.75], String::new(), [255; 4], 0.),
            Layer::new_overlay([100.48, 13.75], String::new(), 0.5, "Image".into(), 1.),
        ] {
            app.project.layers = vec![layer];
            app.project.ensure_ids();
            let before = app.project.clone();
            assert!(app.begin_layer_curve_path(0));
            app.draft.pen = vec![
                ([100.49, 13.75], vec2(0., -24.)),
                ([100.51, 13.75], vec2(0., 24.)),
            ];
            app.finish_draft();
            let path = app.project.meta(0).model_motion.path.unwrap();
            assert!(path.geometry().unwrap().len() > 2);
            app.playhead = (path.start + path.end) * 0.5;
            let view = app.view(rect);
            let sample = path.sample(app.playhead).unwrap().0;
            let point = Pos2::from(view.project(to_world(sample)).unwrap()) + rect.min.to_vec2();
            assert_eq!(app.pick(&view, rect, point), Some(0));
            assert!(!app.grabs_selected(&view, rect, point));
            assert!(app.history.undo(&mut app.project));
            assert_eq!(app.project, before);
        }
    }

    #[test]
    fn model_path_drawing_is_one_undo_step_and_uses_stable_target() {
        let ctx = egui::Context::default();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        app.project.layers = vec![
            Layer::Model(crate::model3d::fixture()),
            Layer::Model(crate::model3d::fixture()),
        ];
        app.project.ensure_ids();
        app.sel = Selection::Layer(0);
        let before = app.project.clone();
        assert!(app.begin_layer_path(0));
        app.project.swap_layers(0, 1);
        app.draft.pts = vec![[0., 0.], [0.001, 0.]];
        app.finish_draft();
        assert_eq!(app.project.layers.len(), 2);
        assert!(app.project.meta[1].model_motion.path.is_some());
        assert!(app.project.meta[0].model_motion.path.is_none());
        assert_eq!(app.sel, Selection::Layer(1));
        assert!(app.history.undo(&mut app.project));
        app.project = before.clone();
        assert!(app.begin_layer_path(0));
        app.draft.pts = vec![[0., 0.], [0., 0.]];
        app.finish_draft();
        assert_eq!(app.project, before);
        assert!(app.layer_path_target.is_some());
        app.set_tool(Tool::Select);
        assert!(app.layer_path_target.is_none());
        app.project.meta[0].locked = true;
        assert!(!app.begin_layer_path(0));
        app.project.meta[0].locked = false;
        assert!(app.begin_layer_path(0));
        app.project.meta[0].locked = true;
        let locked = app.project.clone();
        app.draft.pts = vec![[0., 0.], [1., 0.]];
        app.finish_draft();
        assert_eq!(app.project, locked);
    }
    #[test]
    fn region_inspector_upgrades_legacy_effects_with_one_undo() {
        fn label(shape: &egui::Shape, name: &str) -> Option<Pos2> {
            match shape {
                egui::Shape::Text(text) if text.galley.job.text == name => {
                    Some(text.pos + vec2(6., 5.))
                }
                egui::Shape::Vec(shapes) => shapes.iter().find_map(|shape| label(shape, name)),
                _ => None,
            }
        }
        for (effect, button, setting, entrance) in [
            (
                RegionFx::ImageBlock,
                "Enable advanced block controls",
                "Bright outline at the base",
                0.9,
            ),
            (
                RegionFx::BurningEdge,
                "Enable advanced Burning Edge",
                "How it ignites",
                1.6,
            ),
            (RegionFx::Aura, "Enable advanced Aura", "Glow colour", 0.9),
            (
                RegionFx::MovingHatch,
                "Enable hatch timing and styling",
                "Hatch opacity",
                0.3,
            ),
            (
                RegionFx::RisingMotes,
                "Enable particle timing and styling",
                "Rise height",
                0.4,
            ),
            (
                RegionFx::Sparks,
                "Enable spark timing and styling",
                "Particle colour",
                0.4,
            ),
            (
                RegionFx::FillFromCentre,
                "Enable leading glow",
                "Leading glow opacity",
                1.2,
            ),
            (
                RegionFx::Extrude,
                "Enable solid fill and shape glow",
                "Solid country",
                1.2,
            ),
        ] {
            let ctx = egui::Context::default();
            let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
            let mut region = Region::new("Legacy".into(), vec![[0., 0.], [1., 0.], [0., 1.]]);
            region.effect = effect;
            app.project.layers.push(Layer::Region(region));
            app.project.ensure_ids();
            app.sel = Selection::Layer(0);
            let original = app.project.clone();
            let render = |app: &mut App, events| {
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(440., 3200.))),
                        events,
                        ..Default::default()
                    },
                    |ui| crate::inspector::show(ui, app),
                );
                output.textures_delta.clear();
                output
            };
            let first = render(&mut app, vec![]);
            assert_eq!(app.project, original);
            let pos = first
                .shapes
                .iter()
                .find_map(|shape| label(&shape.shape, button))
                .unwrap();
            let click = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            render(&mut app, vec![egui::Event::PointerMoved(pos), click(true)]);
            render(&mut app, vec![click(false)]);
            let after = render(&mut app, vec![]);
            assert!(
                after
                    .shapes
                    .iter()
                    .any(|shape| label(&shape.shape, setting).is_some()),
                "{effect:?}"
            );
            assert_eq!(super::entrance_exit(&app.project.layers[0]).0, entrance);
            assert!(app.history.undo(&mut app.project));
            assert_eq!(app.project, original);
        }
    }

    #[test]
    fn bundled_map_choices_reflect_the_renderer_without_rewriting_old_styles() {
        let ctx = egui::Context::default();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(Default::default()));
        app.project.style = project::MapStyle::Terrain;
        app.tiles.set_mode(crate::tiles::Mode::Bundled);
        let (active, choices) = app.map_style_choices(&ctx, app.project.style);
        assert_eq!(active, project::MapStyle::Light);
        let online = [project::MapStyle::Satellite, project::MapStyle::Streets];
        assert_eq!(
            choices.iter().map(|(style, _)| *style).collect::<Vec<_>>(),
            {
                use project::MapStyle::*;
                [Satellite, Streets, Light, Dark, Waterways, Detailed]
            }
        );
        // Satellite and Streets use their bundled previews; atlas previews render later
        assert!(choices.iter().all(|(style, texture)| texture.is_some() == online.contains(style)));
        assert_eq!(app.map_style_choices(&ctx, project::MapStyle::Satellite).0, project::MapStyle::Satellite);
        app.tiles.insert_ready(
            crate::regional_atlas::thumbnail_tile(project::MapStyle::Light),
            std::sync::Arc::new(egui::ColorImage::filled([2, 2], Color32::WHITE)),
        );
        let (_, loaded) = app.map_style_choices(&ctx, app.project.style);
        assert!(
            loaded.iter().any(|(style, texture)| {
                *style == project::MapStyle::Light && texture.is_some()
            })
        );
        assert!(loaded.iter().any(|(style, texture)| {
            *style == project::MapStyle::Detailed && texture.is_none()
        }));
        app.tiles.set_mode(crate::tiles::Mode::CacheOnly);
        let (active, choices) = app.map_style_choices(&ctx, app.project.style);
        assert_eq!(active, project::MapStyle::Terrain);
        use project::MapStyle::*;
        assert_eq!(choices.iter().map(|c| c.0).collect::<Vec<_>>(),
            [Satellite, Streets, Light, Dark, Terrain, Waterways, Detailed]);
        assert_eq!(app.map_style_choices(&ctx, Rose).0, Rose);
        assert_eq!(app.project.style, project::MapStyle::Terrain);
    }

    #[test]
    fn sun_preset_selection_is_one_undoable_model_lighting_edit() {
        fn point(shapes: &[egui::epaint::ClippedShape], label: &str) -> Pos2 {
            fn find(shape: &egui::Shape, label: &str) -> Option<Pos2> {
                match shape {
                    egui::Shape::Text(t) if t.galley.job.text == label => {
                        Some(t.pos + vec2(8., 5.))
                    }
                    egui::Shape::Vec(shapes) => shapes.iter().find_map(|s| find(s, label)),
                    _ => None,
                }
            }
            shapes
                .iter()
                .find_map(|s| find(&s.shape, label))
                .unwrap_or_else(|| panic!("Missing {label}"))
        }
        fn frame(ctx: &egui::Context, app: &mut App, events: Vec<egui::Event>) -> egui::FullOutput {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(440., 4000.))),
                    events,
                    ..Default::default()
                },
                |ui| crate::inspector::show(ui, app),
            );
            out.textures_delta.clear();
            out
        }
        fn click(ctx: &egui::Context, app: &mut App, pos: Pos2) -> egui::FullOutput {
            let event = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            frame(ctx, app, vec![egui::Event::PointerMoved(pos), event(true)]);
            frame(ctx, app, vec![event(false)]);
            frame(ctx, app, vec![])
        }
        let ctx = egui::Context::default();
        ctx.all_styles_mut(|s| s.animation_time = 0.);
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        app.project.layers = vec![Layer::Model(crate::model3d::fixture())];
        app.project.ensure_ids();
        app.sel = Selection::Layer(0);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while !matches!(app.model_clip_state(0), crate::model_playback::InfoState::Ready(_)) {
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        app.project.sun.shading = crate::model3d::Shading::MetallicRoughness;
        let before = app.project.clone();
        frame(&ctx, &mut app, vec![]);
        let out = frame(&ctx, &mut app, vec![]);
        let header = point(&out.shapes, "3D lighting");
        let out = click(&ctx, &mut app, header);
        assert_eq!(app.project, before);
        let picker = point(&out.shapes, "Custom");
        let out = click(&ctx, &mut app, picker);
        assert_eq!(app.project, before);
        let item = point(&out.shapes, "Morning");
        click(&ctx, &mut app, item);
        assert!(app.project.sun.enabled);
        assert_eq!(app.project.sun.azimuth, 90.);
        assert_eq!(app.project.sun.elevation, 20.);
        assert_eq!(
            app.project.sun.shading,
            crate::model3d::Shading::MetallicRoughness
        );
        let after = app.project.clone();
        frame(&ctx, &mut app, vec![]);
        assert_eq!(app.project, after);
        assert!(app.history.undo(&mut app.project));
        assert_eq!(app.project, before);
        assert!(!app.history.undo(&mut app.project));
        assert!(app.history.redo(&mut app.project));
        assert_eq!(app.project, after);
    }
    #[test]
    fn embedded_playback_checkbox_uses_project_undo_and_respects_locks() {
        fn label(shape: &egui::Shape) -> Option<Pos2> {
            match shape {
                egui::Shape::Text(t) if t.galley.job.text == "Play embedded animation" => {
                    Some(t.pos + vec2(5., 5.))
                }
                egui::Shape::Vec(shapes) => shapes.iter().find_map(label),
                _ => None,
            }
        }
        let ctx = egui::Context::default();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        app.project.layers = vec![Layer::Model(crate::model3d::fixture_embedded(None))];
        app.project.ensure_ids();
        app.sel = Selection::Layer(0);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while !matches!(
            app.model_clip_state(0),
            crate::model_playback::InfoState::Ready(_)
        ) {
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let render = |app: &mut App, events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(440., 1500.))),
                    events,
                    ..Default::default()
                },
                |ui| crate::inspector::show(ui, app),
            );
            output.textures_delta.clear();
            output.shapes.iter().find_map(|s| label(&s.shape)).unwrap()
        };
        let before = app.project.clone();
        let point = render(&mut app, vec![]);
        assert_eq!(app.project, before);
        let click = |point, pressed| egui::Event::PointerButton {
            pos: point,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        render(
            &mut app,
            vec![egui::Event::PointerMoved(point), click(point, true)],
        );
        render(&mut app, vec![click(point, false)]);
        assert!(!app.project.meta[0].model_motion.playback.playing);
        assert!(app.history.undo(&mut app.project));
        assert_eq!(app.project, before);
        app.project.meta[0].locked = true;
        let locked = app.project.clone();
        let point = render(&mut app, vec![]);
        render(
            &mut app,
            vec![egui::Event::PointerMoved(point), click(point, true)],
        );
        render(&mut app, vec![click(point, false)]);
        assert_eq!(app.project, locked);
    }
    #[test]
    fn embedded_model_picking_samples_current_time_before_another_gpu_frame() {
        let ctx = egui::Context::default();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        app.project.layers = vec![Layer::Model(crate::model3d::fixture_embedded(None))];
        app.project.ensure_ids();
        app.cam = crate::project::Camera {
            center: [0., 0.],
            zoom: 17.,
            pitch: 45.,
            bearing: 0.,
        };
        app.playhead = 0.;
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(640., 480.));
        let view = app.view(rect);
        let Layer::Model(layer) = app.project.layers[0].clone() else {
            panic!()
        };
        let mut output = ctx.run_pass(
            egui::RawInput {
                screen_rect: Some(rect),
                ..Default::default()
            },
            |ctx| {
                let painter = ctx.layer_painter(egui::LayerId::background());
                app.tex.models.prune(&app.project, 0.);
                app.tex
                    .models
                    .paint(
                        0,
                        &painter,
                        rect,
                        &view,
                        &layer,
                        Some(eframe::egui_wgpu::wgpu::TextureFormat::Rgba8Unorm),
                    )
                    .unwrap();
            },
        );
        output.textures_delta.clear();
        let before = app
            .tex
            .models
            .hit_rect_project(&app.project, 0, 0., rect, &view, &layer)
            .unwrap()
            .center();
        app.playhead = 1.5;
        let current = app
            .tex
            .models
            .hit_rect_project(&app.project, 0, 1.5, rect, &view, &layer)
            .unwrap()
            .center();
        assert!(current.distance(before) > 40.);
        assert_eq!(app.pick(&view, rect, current), Some(0));
        assert_eq!(app.pick(&view, rect, before), None);
        app.project.meta[0].locked = true;
        assert_eq!(app.pick(&view, rect, current), None);
    }
    #[test]
    fn animated_model_picking_uses_the_current_pose_and_respects_locks() {
        let ctx = egui::Context::default();
        let mut app = App::with_tiles(
            &ctx,
            crate::tiles::TileCache::without_workers(std::env::temp_dir()),
        );
        app.project.layers = vec![Layer::Model(crate::model3d::fixture())];
        app.project.ensure_ids();
        app.project.meta[0]
            .model_motion
            .longitude
            .insert(0., 0.002, crate::project::Ease::Linear);
        app.project.meta[0]
            .model_motion
            .longitude
            .insert(4., 0.002, crate::project::Ease::Linear);
        app.playhead = 1.;
        app.cam = crate::project::Camera {
            center: [0., 0.],
            zoom: 17.,
            pitch: 45.,
            bearing: 0.,
        };
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(640., 480.));
        let view = app.view(rect);
        let pose = crate::model_motion::evaluated(&app.project, 0, 1.)
            .unwrap()
            .unwrap();
        let mut output = ctx.run_pass(
            egui::RawInput {
                screen_rect: Some(rect),
                ..Default::default()
            },
            |ctx| {
                let painter = ctx.layer_painter(egui::LayerId::background());
                app.tex.models.prune(&app.project, 1.);
                app.tex
                    .models
                    .paint(
                        0,
                        &painter,
                        rect,
                        &view,
                        &pose,
                        Some(eframe::egui_wgpu::wgpu::TextureFormat::Rgba8Unorm),
                    )
                    .unwrap();
            },
        );
        output.textures_delta.clear();
        let point = app
            .tex
            .models
            .hit_rect(0, rect, &view, &pose)
            .unwrap()
            .center();
        assert_eq!(app.pick(&view, rect, point), Some(0));
        let Layer::Model(base) = &app.project.layers[0] else {
            panic!()
        };
        let old = app
            .tex
            .models
            .hit_rect(0, rect, &view, base)
            .unwrap()
            .center();
        assert_eq!(app.pick(&view, rect, old), None);
        app.project.meta[0].locked = true;
        assert_eq!(app.pick(&view, rect, point), None);
    }
    #[test]
    fn inspector_deletion_defers_when_followers_exist() {
        let ctx = egui::Context::default();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        app.project.layers = vec![
            Layer::new_overlay([0.0, 0.0], String::new(), 1.0, "Source".into(), 10.0),
            Layer::new_text_fx(&project::TEXT_FX[0], [0.5, 0.5]),
        ];
        app.project.ensure_ids();
        let owner = app.project.meta(0).id;
        app.project.meta_mut(1).attachment = Some(crate::tracking::Binding {
            owner,
            ..Default::default()
        });
        app.sel = Selection::Layer(0);
        let before = app.project.clone();
        app.request_layer_delete(0);
        assert_eq!(app.delete_owner_pending, Some(owner));
        assert_eq!(app.project, before);
        assert_eq!(app.sel, Selection::Layer(0));
    }

    const BANGKOK: Camera = Camera {
        center: [100.50, 13.75],
        zoom: 12.0,
        bearing: 0.0,
        pitch: 0.0,
    };

    fn flat_view() -> View {
        View::new(&BANGKOK, [800.0, 600.0], false)
    }

    #[test]
    fn canvas_warp_corner_edge_plane_and_undo() {
        for (part, from, to) in [
            (
                crate::warp::Part::Corner(0),
                pos2(200.0, 150.0),
                pos2(240.0, 180.0),
            ),
            (
                crate::warp::Part::Edge(0),
                pos2(400.0, 150.0),
                pos2(400.0, 180.0),
            ),
            (
                crate::warp::Part::Plane,
                pos2(400.0, 300.0),
                pos2(440.0, 330.0),
            ),
        ] {
            let ctx = egui::Context::default();
            let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
            let mut layer =
                Layer::new_overlay([0.0, 0.0], String::new(), 1.0, "Warp drag".into(), 10.0);
            if let Layer::Overlay { media, .. } = &mut layer {
                media.screen = true;
            }
            app.project.layers.push(layer);
            app.sel = Selection::Layer(0);
            app.playhead = 1.0;
            app.media_warp_edit = true;
            let rect = Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0));
            let mut send = |events| {
                let mut out = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(rect),
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        let response = ui.interact(
                            rect,
                            egui::Id::unique("test-warp-canvas"),
                            egui::Sense::click_and_drag(),
                        );
                        app.map_input(ui, &response, rect);
                    },
                );
                out.textures_delta.clear();
            };
            send(vec![egui::Event::PointerMoved(from)]);
            send(vec![egui::Event::PointerButton {
                pos: from,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: Default::default(),
            }]);
            send(vec![egui::Event::PointerMoved(to)]);
            send(vec![egui::Event::PointerButton {
                pos: to,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: Default::default(),
            }]);
            let Layer::Overlay { media, .. } = &app.project.layers[0] else {
                panic!()
            };
            let expected = match part {
                crate::warp::Part::Corner(_) => [[0.1, 0.1], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
                crate::warp::Part::Edge(_) => [[0.0, 0.1], [1.0, 0.1], [1.0, 1.0], [0.0, 1.0]],
                crate::warp::Part::Plane => [[0.1, 0.1], [1.1, 0.1], [1.1, 1.1], [0.1, 1.1]],
            };
            for (got, want) in media.warp.corners.into_iter().zip(expected) {
                assert!(
                    (got[0] - want[0]).abs() < 1e-5 && (got[1] - want[1]).abs() < 1e-5,
                    "{part:?}: {:?}",
                    media.warp.corners
                );
            }
            assert!(app.history.undo(&mut app.project));
            let Layer::Overlay { media, .. } = &app.project.layers[0] else {
                panic!()
            };
            assert_eq!(media.warp.corners, crate::warp::UNIT);
        }
    }

    /// Renders `window` twice and returns the centre of the AccessKit button named `label`.
    fn button_center(
        ctx: &egui::Context,
        rect: Rect,
        label: &str,
        mut window: impl FnMut(),
    ) -> Pos2 {
        let mut tree = None;
        for _ in 0..2 {
            let mut frame = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(rect),
                    ..Default::default()
                },
                |_| window(),
            );
            frame.textures_delta.clear();
            tree = frame.platform_output.accesskit_update;
        }
        let tree = tree.unwrap();
        let (_, node) = tree
            .nodes
            .iter()
            .find(|(_, n)| n.label() == Some(label) && n.role() == egui::accesskit::Role::Button)
            .unwrap_or_else(|| panic!("missing button {label}"));
        let b = node.bounds().unwrap();
        pos2(((b.x0 + b.x1) / 2.) as f32, ((b.y0 + b.y1) / 2.) as f32)
    }

    fn click_at(ctx: &egui::Context, rect: Rect, at: Pos2, mut window: impl FnMut()) {
        for pressed in [true, false] {
            let events = vec![
                egui::Event::PointerMoved(at),
                egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                },
            ];
            let mut frame = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(rect),
                    events,
                    ..Default::default()
                },
                |_| window(),
            );
            frame.textures_delta.clear();
        }
    }

    #[test]
    fn callout_drawer_picks_a_style_from_its_card() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(1200., 900.));
        app.map_rect = rect;
        app.canvas_rect = app.map_rect;
        app.set_tool(Tool::Callout);
        let name = project::CALLOUTS[3].name;
        let at = button_center(&ctx, rect, name, || app.callout_window(&ctx));
        for pressed in [true, false] {
            let events = vec![
                egui::Event::PointerMoved(at),
                egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                },
            ];
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(rect),
                    events,
                    ..Default::default()
                },
                |_| app.callout_window(&ctx),
            );
            out.textures_delta.clear();
        }
        assert_eq!(app.callout_preset, Some(3));
        assert!(
            at.x < rect.left() + crate::gallery::DRAWER_WIDTH,
            "card sits in the left drawer"
        );
    }

    #[test]
    fn arrow_drag_on_an_offset_map_adds_an_arrow_from_start_to_end() {
        let ctx = egui::Context::default();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1000., 800.));
        let rect = Rect::from_min_size(pos2(200., 100.), vec2(600., 400.));
        app.map_rect = rect;
        app.canvas_rect = app.map_rect;
        app.set_tool(Tool::Arrow);
        let layers = app.project.layers.len();
        let (from, to) = (pos2(300., 200.), pos2(600., 400.));
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        let mut steps = vec![
            vec![egui::Event::PointerMoved(from)],
            vec![button(from, true)],
        ];
        for i in 1..=10 {
            steps.push(vec![egui::Event::PointerMoved(
                from + (to - from) * (i as f32 / 10.),
            )]);
        }
        steps.push(vec![button(to, false)]);
        steps.push(vec![]);
        for events in steps {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let response = ui.interact(
                        rect,
                        egui::Id::unique("arrow-map"),
                        egui::Sense::click_and_drag(),
                    );
                    app.map_input(ui, &response, rect);
                },
            );
            out.textures_delta.clear();
        }
        assert_eq!(app.project.layers.len(), layers + 1, "{}", app.status);
        let view = app.view(rect);
        let at = |p: Pos2| {
            view.unproject((p - rect.min).into())
                .map(crate::geo::to_lonlat)
                .unwrap()
        };
        let Some(Layer::Arrow { from: a, to: b, .. }) = app.project.layers.last() else {
            panic!("not an arrow")
        };
        assert_eq!((*a, *b), (at(from), at(to)));
    }

    #[test]
    fn geographic_import_commits_names_and_layers_in_one_undo() {
        let ctx = egui::Context::default();
        let folder = tempfile::tempdir().unwrap();
        let input = folder.path().join("routes.kml");
        std::fs::write(&input, r#"<kml xmlns="http://www.opengis.net/kml/2.2">
            <Document>
                <Placemark><name>Yangon ferry</name><LineString><coordinates>96.16,16.77 96.155,16.768</coordinates></LineString></Placemark>
                <Placemark><name>Chiang Mai</name><Point><coordinates>98.986,18.788</coordinates></Point></Placemark>
            </Document></kml>"#).unwrap();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(folder.path().to_owned()));
        let before = app.project.clone();
        app.commit_map_import(crate::import::selection::Batch::load(&input).unwrap());
        assert_eq!(app.project.layers.len(), 2);
        assert_eq!(app.sel, Selection::Layer(1));
        assert_eq!(timeline::display_name(&app.project, 0), "Yangon ferry");
        assert_eq!(timeline::display_name(&app.project, 1), "Chiang Mai");
        assert_ne!(app.project.meta[0].id, app.project.meta[1].id);
        let saved = folder.path().join("import.omv.json");
        project::save(&app.project, &saved).unwrap();
        let reopened = project::load(&saved).unwrap();
        assert_eq!(timeline::display_name(&reopened, 0), "Yangon ferry");
        assert!(app.history.undo(&mut app.project));
        assert_eq!(app.project, before);
        assert!(!app.history.undo(&mut app.project));
        assert!(app.history.redo(&mut app.project));
        assert_eq!(timeline::display_name(&app.project, 0), "Yangon ferry");
    }

    #[test]
    fn add_media_places_images_on_the_map_and_rejects_unknown_files() {
        let ctx = egui::Context::default();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        app.map_rect = Rect::from_min_size(pos2(50., 40.), vec2(600., 400.));
        app.canvas_rect = app.map_rect;
        let folder = tempfile::tempdir().unwrap();
        let png = folder.path().join("Photo.PNG");
        image::RgbaImage::from_pixel(8, 4, image::Rgba([200, 30, 30, 255]))
            .save_with_format(&png, image::ImageFormat::Png)
            .unwrap();
        let layers = app.project.layers.len();
        app.add_media_file(png);
        assert_eq!(app.project.layers.len(), layers + 1, "{}", app.status);
        assert!(matches!(
            app.project.layers.last(),
            Some(Layer::Overlay { .. })
        ));
        app.add_media_file(folder.path().join("notes.txt"));
        assert_eq!(app.project.layers.len(), layers + 1);
        assert!(app.status.contains("Unsupported"), "{}", app.status);
    }

    #[test]
    fn each_map_tool_shows_its_own_pointer() {
        use egui::CursorIcon as C;
        assert_eq!(tool_cursor(Tool::Select, false), None);
        assert_eq!(tool_cursor(Tool::Pan, false), Some(C::Grab));
        assert_eq!(tool_cursor(Tool::Pan, true), Some(C::Grabbing));
        assert_eq!(tool_cursor(Tool::Title, false), Some(C::Text));
        for t in [
            Tool::Route,
            Tool::Curve,
            Tool::Draw,
            Tool::Region(Shape::Circle),
            Tool::Arrow,
            Tool::Marker,
            Tool::Popup,
            Tool::Overlay,
            Tool::Amenity,
            Tool::Callout,
            Tool::Chart,
        ] {
            assert_eq!(tool_cursor(t, false), Some(C::Crosshair), "{t:?}");
        }
    }

    #[test]
    fn top_bar_buttons_show_their_names() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1600., 200.));
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ui| {
                egui::Panel::top("top").show(ui, |ui| app.top_bar(ui));
            },
        );
        output.textures_delta.clear();
        let tree = output.platform_output.accesskit_update.unwrap();
        for name in ["New project", "Open project", "Save", "Export"] {
            let node = tree
                .nodes
                .iter()
                .find(|(_, n)| n.label().is_some_and(|l| l.starts_with(name)))
                .unwrap_or_else(|| panic!("missing {name}"))
                .1
                .bounds()
                .unwrap();
            assert!(
                node.width() > 52.0,
                "{name} carries a visible label ({})",
                node.width()
            );
        }
        let mut boxes = Vec::new();
        for name in [
            "Workspace layout",
            "New project",
            "Save",
            "Landscape",
            "Square",
            "About",
            "Export",
        ] {
            let b = tree
                .nodes
                .iter()
                .find(|(_, n)| n.label().is_some_and(|l| l.trim_start().starts_with(name)))
                .unwrap_or_else(|| panic!("missing {name}"))
                .1
                .bounds()
                .unwrap();
            boxes.push((name, b));
        }
        let (_, first) = boxes[0];
        for (name, b) in boxes {
            assert!(
                (b.height() - first.height()).abs() <= 0.5,
                "{name} is {} tall, not {}",
                b.height(),
                first.height()
            );
            assert!(
                (b.y0 - first.y0).abs() <= 0.5,
                "{name} top {} vs {}",
                b.y0,
                first.y0
            );
        }
    }

    #[test]
    fn area_shapes_are_listed_one_per_row() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(900., 1200.));
        let strip = |app: &mut App| {
            egui::Area::new(egui::Id::unique("strip")).show(&ctx, |ui| app.tool_strip(ui))
        };
        let at = button_center(&ctx, rect, "Area", || {
            strip(&mut app);
        });
        click_at(&ctx, rect, at, || {
            strip(&mut app);
        });
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(rect),
                ..Default::default()
            },
            |_| {
                strip(&mut app);
            },
        );
        out.textures_delta.clear();
        let tree = out.platform_output.accesskit_update.unwrap();
        let rows: Vec<_> = [
            "Polygon",
            "Rectangle",
            "Square",
            "Circle",
            "Freehand",
            "Pen",
        ]
        .iter()
        .map(|name| {
            tree.nodes
                .iter()
                .find(|(_, n)| n.label() == Some(name))
                .unwrap_or_else(|| panic!("missing {name}"))
                .1
                .bounds()
                .unwrap()
        })
        .collect();
        for pair in rows.windows(2) {
            assert!((pair[1].x0 - pair[0].x0).abs() <= 0.5, "same column");
            assert!(pair[1].y0 >= pair[0].y1, "next row");
        }
    }

    #[test]
    fn audio_clips_and_flags_get_their_own_settings_panel() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        for k in 0..2 {
            app.project.audio.push(project::AudioClip {
                asset_ref: None,
                speed: 1.0,
                path: format!("clip{k}.mp3").into(),
                start: k as f32,
                volume: 1.0,
                length: 3.0,
                name: String::new(),
                trim: 0.0,
                used: 0.0,
                fade_in: 0.0,
                fade_out: 0.0,
                track: k,
            });
        }
        app.project.flags.push(2.5);
        let labels = |app: &mut App| {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(480., 2000.))),
                    ..Default::default()
                },
                |ui| crate::inspector::show(ui, app),
            );
            out.textures_delta.clear();
            out.platform_output
                .accesskit_update
                .unwrap()
                .nodes
                .iter()
                .filter_map(|(_, n)| n.label().or(n.value()).map(str::to_owned))
                .collect::<Vec<_>>()
        };
        app.sel = Selection::Audio(1);
        let shown = labels(&mut app);
        assert!(shown.iter().any(|l| l == "Audio clip"), "{shown:?}");
        assert!(
            shown.iter().any(|l| l.contains("clip1.mp3"))
                && !shown.iter().any(|l| l.contains("clip0.mp3")),
            "only the selected clip"
        );
        assert!(shown.iter().any(|l| l == "Volume %"));
        app.sel = Selection::Flag(0);
        let shown = labels(&mut app);
        assert!(shown.iter().any(|l| l == "Flag"), "{shown:?}");
        assert!(shown.iter().any(|l| l == "Time (s)"));
    }

    #[test]
    fn every_placing_tool_has_a_defaults_panel() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        let labels = |app: &mut App| {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(480., 2000.))),
                    ..Default::default()
                },
                |ui| crate::inspector::show(ui, app),
            );
            out.textures_delta.clear();
            out.platform_output
                .accesskit_update
                .unwrap()
                .nodes
                .iter()
                .filter_map(|(_, n)| n.label().or(n.value()).map(str::to_owned))
                .collect::<Vec<_>>()
        };
        for (tool, heading) in [
            (Tool::Chart, "Chart defaults"),
            (Tool::Callout, "Callout defaults"),
            (Tool::TextFx, "Template defaults"),
            (Tool::Popup, "Pop-up defaults"),
            (Tool::Overlay, "Overlay defaults"),
            (Tool::Amenity, "Icon defaults"),
            (Tool::Draw, "Line defaults"),
            (Tool::Curve, "Line defaults"),
        ] {
            app.set_tool(tool);
            app.sel = Selection::None;
            let shown = labels(&mut app);
            assert!(shown.iter().any(|l| l == heading), "{tool:?}: {shown:?}");
        }

        let d = ToolDefaults {
            chart: [[1, 1, 1, 255], [2, 2, 2, 255]],
            chart_values: false,
            callout_size: 44.0,
            popup_width: 300.0,
            overlay_opacity: 0.5,
            pin_size: 50.0,
            ..Default::default()
        };
        let mut chart = Layer::new_chart([0.5, 0.5], [0.3, 0.3]);
        d.apply(&mut chart);
        assert!(
            matches!(&chart, Layer::Chart { series, show_values: false, .. } if series[0].color == [1, 1, 1, 255] && series[1].color == [2, 2, 2, 255])
        );
        let mut callout = Layer::new_callout_from(&project::CALLOUTS[0], [96.0, 19.0]);
        d.apply(&mut callout);
        assert!(matches!(callout, Layer::Callout { size: 44.0, .. }));
        let mut popup = Layer::new_popup([96.0, 19.0], String::new(), "P".into());
        d.apply(&mut popup);
        assert!(matches!(popup, Layer::Popup { width: 300.0, .. }));
        let mut overlay = Layer::new_overlay([96.0, 19.0], String::new(), 1.0, "O".into(), 10.0);
        d.apply(&mut overlay);
        assert!(matches!(overlay, Layer::Overlay { opacity: 0.5, .. }));
        let mut pin = Layer::new_marker([96.0, 19.0], "M".into(), [0; 4], 0.0);
        d.apply(&mut pin);
        assert!(matches!(pin, Layer::Marker { size: 50.0, .. }));
    }

    #[test]
    fn tool_defaults_survive_a_restart_and_ignore_bad_files() {
        let dir = std::env::temp_dir().join(format!("omv-tool-defaults-{}", std::process::id()));
        let path = dir.join("tool-defaults.json");
        assert_eq!(ToolDefaults::load(&path), ToolDefaults::default());
        let d = ToolDefaults {
            line: [1, 2, 3, 255],
            text_size: 90.0,
            ..Default::default()
        };
        d.save(&path).unwrap();
        assert_eq!(ToolDefaults::load(&path), d);
        std::fs::write(&path, "not json").unwrap();
        assert_eq!(ToolDefaults::load(&path), ToolDefaults::default());
        std::fs::write(&path, r#"{"pin":[9,9,9,255]}"#).unwrap();
        assert_eq!(
            ToolDefaults::load(&path),
            ToolDefaults {
                pin: [9, 9, 9, 255],
                ..Default::default()
            }
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn tool_defaults_show_while_drawing_and_style_new_layers() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        let labels = |app: &mut App| {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(480., 2000.))),
                    ..Default::default()
                },
                |ui| crate::inspector::show(ui, app),
            );
            out.textures_delta.clear();
            out.platform_output
                .accesskit_update
                .unwrap()
                .nodes
                .iter()
                .filter_map(|(_, n)| n.label().or(n.value()).map(str::to_owned))
                .collect::<Vec<_>>()
        };
        app.set_tool(Tool::Route);
        let shown = labels(&mut app);
        assert!(shown.iter().any(|l| l == "Line defaults"), "{shown:?}");
        assert!(shown.iter().any(|l| l == "Width"));
        app.set_tool(Tool::Region(Shape::Polygon));
        assert!(labels(&mut app).iter().any(|l| l == "Area defaults"));
        app.set_tool(Tool::Select);
        assert!(!labels(&mut app).iter().any(|l| l.ends_with(" defaults")));

        app.tool_defaults.line = [1, 2, 3, 255];
        app.tool_defaults.line_width = 11.0;
        app.tool_defaults.fill = [4, 5, 6, 70];
        app.tool_defaults.pin = [7, 8, 9, 255];
        app.add_route(vec![[96.0, 19.0], [97.0, 20.0]]);
        assert!(matches!(
            app.project.layers.last(),
            Some(Layer::Route {
                color: [1, 2, 3, 255],
                width: 11.0,
                ..
            })
        ));
        app.add_region(vec![[96.0, 19.0], [97.0, 19.0], [97.0, 20.0]]);
        assert!(
            matches!(app.project.layers.last(), Some(Layer::Region(r)) if r.fill == [4, 5, 6, 70])
        );
        let mut pin = Layer::new_marker([96.0, 19.0], "M".into(), [0; 4], 0.0);
        app.tool_defaults.apply(&mut pin);
        assert!(matches!(
            pin,
            Layer::Marker {
                color: [7, 8, 9, 255],
                ..
            }
        ));
    }

    #[test]
    fn add_menu_opens_the_model_library_and_audio_closes_it() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(400., 900.));
        let press = |app: &mut App, button: &str| {
            let at = button_center(&ctx, rect, button, || {
                egui::Area::new(egui::Id::unique("strip")).show(&ctx, |ui| app.tool_strip(ui));
            });
            click_at(&ctx, rect, at, || {
                egui::Area::new(egui::Id::unique("strip")).show(&ctx, |ui| app.tool_strip(ui));
            });
        };
        press(&mut app, "Add");
        press(&mut app, "3D model");
        assert_eq!(
            (app.model_library.open, app.sound_library.open),
            (true, false)
        );
        press(&mut app, "Audio");
        assert_eq!(
            (app.model_library.open, app.sound_library.open),
            (false, true)
        );
        press(&mut app, "Audio");
        assert_eq!(
            (app.model_library.open, app.sound_library.open),
            (false, false)
        );
    }

    #[test]
    fn opening_a_gallery_drawer_closes_the_others() {
        let ctx = egui::Context::default();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        app.model_library.open = true;
        app.set_tool(Tool::Amenity);
        assert!(!app.model_library.open);
        app.set_tool(Tool::TextFx);
        assert_eq!(app.tool, Tool::TextFx);
        app.close_drawers();
        assert_eq!(app.tool, Tool::Select, "the templates drawer closed");
    }

    #[test]
    fn templates_drawer_switches_tabs_and_adds_the_picked_card() {
        use crate::templates::intro::Style;
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        app.set_tool(Tool::TextFx);
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(1400., 1000.));
        app.map_rect = rect;
        app.canvas_rect = app.map_rect;
        // Titles is the first tab; its tab chip switches to Intros
        let entry = crate::textfx_catalog::entries("", None)[0].name();
        button_center(&ctx, rect, entry, || app.templates_window(&ctx));
        let tab = button_center(&ctx, rect, "Intros", || app.templates_window(&ctx));
        click_at(&ctx, rect, tab, || app.templates_window(&ctx));
        let style = Style::LINES[0];
        ctx.data_mut(|d| {
            d.insert_temp(
                egui::Id::unique("intro_gallery"),
                crate::gallery::Filter {
                    query: String::new(),
                    category: Some(1),
                },
            )
        });
        let at = button_center(&ctx, rect, style.label(), || app.templates_window(&ctx));
        click_at(&ctx, rect, at, || app.templates_window(&ctx));
        assert!(
            matches!(app.project.layers.last(), Some(Layer::Template { content, .. }) if content.intro.as_ref().map(|i| i.style) == Some(style))
        );
        assert_eq!(app.tool, Tool::Select, "picking closes the drawer");
    }

    #[test]
    fn amenity_gallery_picks_the_tool_icon() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        app.set_tool(Tool::Amenity);
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(1400., 1000.));
        app.map_rect = rect;
        app.canvas_rect = app.map_rect;
        let target = &crate::amenities::AMENITIES[3];
        let at = button_center(&ctx, rect, target.name, || app.amenity_window(&ctx));
        click_at(&ctx, rect, at, || app.amenity_window(&ctx));
        assert_eq!(app.amenity, target.key);
        assert_eq!(app.tool, Tool::Amenity);
    }

    #[test]
    fn chart_styles_filter_by_category() {
        use crate::project::ChartKind;
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        app.tool = Tool::Chart;
        ctx.data_mut(|d| {
            d.insert_temp(
                egui::Id::unique("chart_gallery"),
                crate::gallery::Filter {
                    query: String::new(),
                    category: Some(1),
                },
            )
        });
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(1400., 1000.));
        app.map_rect = rect;
        app.canvas_rect = app.map_rect;
        let mut tree = None;
        for _ in 0..2 {
            let mut frame = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(rect),
                    ..Default::default()
                },
                |_| app.chart_window(&ctx),
            );
            frame.textures_delta.clear();
            tree = frame.platform_output.accesskit_update;
        }
        let tree = tree.unwrap();
        let button = |label: &str| {
            tree.nodes
                .iter()
                .any(|(_, n)| n.label() == Some(label) && n.role() == egui::accesskit::Role::Button)
        };
        assert!(button(ChartKind::DIAGRAMS[0].1), "first diagram card");
        for (_, name) in ChartKind::BASIC {
            assert!(!button(name), "{name} should be filtered out");
        }
    }

    #[test]
    fn text_fx_gallery_shows_named_cards_in_a_titled_window() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        app.tool = Tool::TextFx;
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(1200., 900.));
        app.map_rect = rect;
        app.canvas_rect = app.map_rect;
        let mut tree = None;
        for _ in 0..2 {
            let mut frame = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(rect),
                    ..Default::default()
                },
                |_| app.templates_window(&ctx),
            );
            frame.textures_delta.clear();
            tree = frame.platform_output.accesskit_update;
        }
        let tree = tree.unwrap();
        let has = |label: &str, role| {
            tree.nodes
                .iter()
                .any(|(_, n)| n.label() == Some(label) && n.role() == role)
        };
        let titled = |n: &egui::accesskit::Node| {
            n.label() == Some("Templates") || n.value() == Some("Templates")
        };
        assert!(tree.nodes.iter().any(|(_, n)| titled(n)), "drawer title");
        for entry in crate::textfx_catalog::entries("", None).iter().take(4) {
            assert!(
                has(entry.name(), egui::accesskit::Role::Button),
                "{}",
                entry.name()
            );
        }
    }

    #[test]
    fn text_fx_gallery_search_adds_an_editable_preset_and_undoes_once() {
        let ctx = egui::Context::default();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        app.tool = Tool::TextFx;
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(850., 720.));
        app.map_rect = rect;
        app.canvas_rect = app.map_rect;
        let original = app.project.clone();
        ctx.data_mut(|data| {
            data.insert_temp(
                egui::Id::unique("text_fx_search"),
                crate::gallery::Filter {
                    query: "  WARM BRASS  ".to_owned(),
                    category: None,
                },
            );
        });
        let render = |app: &mut App, events| {
            let mut frame = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(rect),
                    events,
                    ..Default::default()
                },
                |_| {
                    app.templates_window(&ctx);
                },
            );
            frame.textures_delta.clear();
            frame
        };
        render(&mut app, vec![]);
        let frame = render(&mut app, vec![]);
        fn title(shape: &egui::epaint::ClippedShape) -> Option<&str> {
            match &shape.shape {
                egui::Shape::Text(label) => Some(label.galley.text()),
                _ => None,
            }
        }
        let button = frame
            .shapes
            .iter()
            .find(|shape| title(shape) == Some("Warm brass"))
            .expect("Search should show a look inside the metallic family");
        assert!(
            !frame
                .shapes
                .iter()
                .any(|shape| title(shape) == Some("Marquee lights"))
        );
        let position = button.shape.visual_bounding_rect().center();
        for pressed in [true, false] {
            render(
                &mut app,
                vec![
                    egui::Event::PointerMoved(position),
                    egui::Event::PointerButton {
                        pos: position,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    },
                ],
            );
        }
        assert!(matches!(
            app.project.layers.last(),
            Some(Layer::TextFx {
                style: project::TextFxStyle::BrushedMetal,
                color: [236, 195, 118, 255],
                ..
            })
        ));
        assert!(app.history.undo(&mut app.project));
        assert_eq!(app.project, original);
    }

    #[test]
    fn text_perspective_handles_move_selected_parts_and_undo() {
        let cases = [
            (
                crate::warp::Part::Corner(0),
                false,
                [true, false, false, false],
            ),
            (
                crate::warp::Part::Edge(0),
                false,
                [true, true, false, false],
            ),
            (crate::warp::Part::Plane, false, [true; 4]),
            (crate::warp::Part::Corner(0), true, [false; 4]),
        ];
        for (title, (part, locked, changed)) in [false, true]
            .into_iter()
            .flat_map(|title| cases.map(|case| (title, case)))
        {
            let ctx = egui::Context::default();
            let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
            let preset = crate::project::TEXT_FX
                .iter()
                .find(|preset| preset.style == crate::project::TextFxStyle::Ticker)
                .unwrap();
            let mut layer = if title {
                Layer::new_title("Map".into(), [0.5, 0.5], 0.)
            } else {
                Layer::new_text_fx(preset, [0.5, 0.5])
            };
            if let Layer::TextFx {
                curve, full_curve, ..
            } = &mut layer
            {
                *curve = 0.5;
                assert!(*full_curve);
            }
            let (Layer::TextFx {
                text,
                rotation,
                warp,
                ..
            }
            | Layer::Title {
                text,
                rotation,
                warp,
                ..
            }) = &mut layer
            else {
                unreachable!()
            };
            *text = "Map".into();
            *rotation = 12.;
            if locked {
                *warp = Some(crate::warp::Warp {
                    locked: [true, false, false, false],
                    ..Default::default()
                });
            }
            app.project.layers.push(layer);
            app.project.ensure_ids();
            app.sel = Selection::Layer(0);
            app.media_warp_edit = true;
            app.playhead = 1.25;
            app.playing = true;
            let rect = Rect::from_min_size(Pos2::ZERO, vec2(1000., 700.));
            let before = app.project.clone();
            let mut quad = None;
            let mut frame = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(rect),
                    ..Default::default()
                },
                |ui| {
                    quad = app
                        .warp_target(ui.painter(), &app.view(rect), rect)
                        .map(|(quad, _)| quad);
                },
            );
            frame.textures_delta.clear();
            let [a, b, c, d] = quad.unwrap();
            let from = match part {
                crate::warp::Part::Corner(_) => a,
                crate::warp::Part::Edge(_) => a.lerp(b, 0.5),
                crate::warp::Part::Plane => a.lerp(c, 0.5),
            };
            let to = from + (b - a) * 0.08 + (d - a) * 0.12;
            assert!(rect.contains(from) && rect.contains(to));
            let click = |pos, pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            let mut send = |events| {
                let mut frame = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(rect),
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        let response = ui.interact(
                            rect,
                            egui::Id::unique("textfx-warp-canvas"),
                            egui::Sense::click_and_drag(),
                        );
                        app.map_input(ui, &response, rect);
                    },
                );
                frame.textures_delta.clear();
            };
            send(vec![egui::Event::PointerMoved(from)]);
            send(vec![click(from, true)]);
            send(vec![egui::Event::PointerMoved(to)]);
            send(vec![click(to, false)]);
            assert!(
                !app.playing,
                "Text drag {part:?} did not start (standard title: {title})"
            );
            let (Layer::TextFx { warp, .. } | Layer::Title { warp, .. }) = &app.project.layers[0]
            else {
                unreachable!()
            };
            let warp = warp.as_ref().unwrap();
            for ((was, now), changed) in
                crate::warp::UNIT.into_iter().zip(warp.corners).zip(changed)
            {
                let delta = if changed { [0.08, 0.12] } else { [0., 0.] };
                assert!((now[0] - was[0] - delta[0]).abs() < 0.001);
                assert!((now[1] - was[1] - delta[1]).abs() < 0.001);
            }
            if locked {
                assert!(!app.history.undo(&mut app.project));
            } else {
                assert!(app.history.undo(&mut app.project));
            }
            assert_eq!(app.project, before);
        }
    }

    #[test]
    fn choosing_fix_frame_pauses_playback_without_project_edits() {
        fn label(shape: &egui::Shape) -> Option<Pos2> {
            match shape {
                egui::Shape::Text(t) if t.galley.job.text == "Fix this footage frame" => {
                    Some(t.pos + vec2(12.0, 6.0))
                }
                egui::Shape::Vec(shapes) => shapes.iter().find_map(label),
                _ => None,
            }
        }
        let ctx = egui::Context::default();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        let (project, rect, _) = crate::footage_region::tests::fixture();
        app.project = project;
        app.map_rect = rect;
        app.canvas_rect = app.map_rect;
        app.playhead = 1.0;
        app.playing = true;
        let before = app.project.clone();
        let id = app.project.meta(1).id;
        let mut render = |events| {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(rect),
                    events,
                    ..Default::default()
                },
                |ui| crate::footage_region::geometry_controls(ui, &mut app, 1),
            );
            out.textures_delta.clear();
            out.shapes.iter().find_map(|s| label(&s.shape))
        };
        assert!(render(vec![]).is_none(), "Simple mode hides per-frame editing");
        crate::inspector::enable_advanced_for_test(&ctx);
        let p = render(vec![]).expect("frame-edit checkbox rendered");
        render(vec![egui::Event::PointerMoved(p)]);
        render(vec![egui::Event::PointerButton {
            pos: p,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: Default::default(),
        }]);
        render(vec![egui::Event::PointerButton {
            pos: p,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: Default::default(),
        }]);
        assert!(crate::footage_region::frame_mode(&ctx, id));
        assert!(!app.playing, "Fix this frame must freeze the footage clock");
        assert_eq!(app.project, before);
    }

    #[test]
    fn detached_footage_region_drag_ignores_old_frame_edit_mode() {
        let ctx = egui::Context::default();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        let (project, rect, _) = crate::footage_region::tests::fixture();
        app.project = project;
        app.sel = Selection::Layer(1);
        app.map_rect = rect;
        app.canvas_rect = app.map_rect;
        app.playhead = 1.0;
        let view = app.view(rect);
        crate::footage_region::set_frame_mode(&ctx, app.project.meta(1).id, true);
        assert!(crate::tracking::detach_text(
            &mut app.project,
            1,
            1.0,
            &view,
            rect
        ));
        let drag = app
            .start_footage_drag(&ctx, &view, rect, pos2(240.0, 120.0))
            .unwrap();
        assert!(matches!(drag, Drag::Footage { frame: false, .. }));
    }

    #[test]
    fn footage_midpoint_insertion_and_escape_restore_original_geometry() {
        let ctx = egui::Context::default();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        let (project, rect, _) = crate::footage_region::tests::fixture();
        app.project = project;
        app.sel = Selection::Layer(1);
        app.tool = Tool::Select;
        app.map_rect = rect;
        app.canvas_rect = app.map_rect;
        app.playhead = 0.0;
        let before = app.project.clone();
        let view = app.view(rect);
        app.drag = app.start_footage_drag(&ctx, &view, rect, pos2(240.0, 120.0));
        assert!(matches!(app.drag, Some(Drag::Footage { vertex: 1, .. })));
        let Layer::Region(r) = &app.project.layers[1] else {
            panic!()
        };
        assert_eq!(r.points.len(), 4);
        assert!(crate::footage_region::remove_vertex(
            &mut app.project,
            1,
            0,
            1
        ));
        let Layer::Region(r) = &app.project.layers[1] else {
            panic!()
        };
        assert_eq!(r.points.len(), 3);
        assert!(crate::footage_region::edit_vertex(
            &mut app.project,
            1,
            0,
            0,
            0.0,
            &view,
            rect,
            pos2(200.0, 150.0),
            false
        ));
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(rect),
                events: vec![egui::Event::Key {
                    key: Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Default::default(),
                }],
                ..Default::default()
            },
            |ui| {
                app.keys(ui.ctx());
            },
        );
        out.textures_delta.clear();
        assert_eq!(app.project, before);
        assert!(app.drag.is_none());
        assert!(!app.history.undo(&mut app.project));
        app.project.meta_mut(1).locked = true;
        assert!(app.footage_handles(&ctx, &view, rect).is_empty());
        app.project.meta_mut(1).locked = false;
        assert!(crate::footage_region::capture_key(&mut app.project, 1, 0.0));
        assert!(app.footage_handles(&ctx, &view, rect).is_empty());
        crate::footage_region::set_frame_mode(&ctx, app.project.meta(1).id, true);
        assert_eq!(app.footage_handles(&ctx, &view, rect).len(), 3);
    }

    #[test]
    fn footage_vertex_pointer_drag_edits_shape_or_frame_and_undoes_once() {
        let ctx = egui::Context::default();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        let (project, rect, _) = crate::footage_region::tests::fixture();
        app.project = project;
        app.sel = Selection::Layer(1);
        app.tool = Tool::Select;
        app.map_rect = rect;
        app.canvas_rect = app.map_rect;
        app.playhead = 0.0;
        for frame in [false, true] {
            app.playhead = if frame { 1.0 } else { 0.0 };
            crate::footage_region::set_frame_mode(&ctx, app.project.meta(1).id, frame);
            let before = app.project.clone();
            let from = if frame {
                pos2(240.0, 120.0)
            } else {
                pos2(160.0, 120.0)
            };
            let to = if frame {
                pos2(320.0, 120.0)
            } else {
                pos2(200.0, 150.0)
            };
            let mut send = |events| {
                let mut out = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(rect),
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        let response = ui.interact(
                            rect,
                            egui::Id::unique("footage-vertex-drag"),
                            egui::Sense::click_and_drag(),
                        );
                        app.map_input(ui, &response, rect);
                    },
                );
                out.textures_delta.clear();
            };
            send(vec![egui::Event::PointerMoved(from)]);
            send(vec![egui::Event::PointerButton {
                pos: from,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: Default::default(),
            }]);
            send(vec![egui::Event::PointerMoved(to)]);
            send(vec![egui::Event::PointerButton {
                pos: to,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: Default::default(),
            }]);
            let Layer::Region(r) = &app.project.layers[1] else {
                panic!()
            };
            if frame {
                assert_eq!(
                    r.points,
                    before
                        .layers
                        .iter()
                        .find_map(|l| if let Layer::Region(r) = l {
                            Some(r.points.clone())
                        } else {
                            None
                        })
                        .unwrap()
                );
                assert_eq!(r.vertex_keys.len(), 1);
                assert!((r.vertex_keys[0].rings[0][0][0] - 0.4).abs() < 0.001);
            } else {
                assert!(
                    (r.points[0][0] - 0.25).abs() < 0.001 && (r.points[0][1] - 0.25).abs() < 0.001,
                    "{:?}",
                    r.points
                );
            }
            assert!(app.history.undo(&mut app.project));
            assert_eq!(app.project, before);
            assert!(!app.history.undo(&mut app.project));
        }
    }

    #[test]
    fn incomplete_footage_drawing_does_not_edit_project_and_tool_change_cancels() {
        let ctx = egui::Context::default();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        let (project, rect, _) = crate::footage_region::tests::fixture();
        let binding = project.meta(1).attachment.unwrap();
        app.project = project;
        app.map_rect = rect;
        app.canvas_rect = app.map_rect;
        let before = app.project.clone();
        app.begin_footage_region(binding);
        app.footage_draw.as_mut().unwrap().points = vec![[0.2, 0.2], [0.4, 0.2]];
        app.finish_footage_region();
        assert!(app.footage_draw.is_some());
        assert_eq!(app.project, before);
        assert!(!app.history.undo(&mut app.project));
        app.set_tool(Tool::Select);
        assert!(app.footage_draw.is_none());
        assert_eq!(app.project, before);
    }

    #[test]
    fn incomplete_or_lost_footage_line_keeps_draft_and_enter_commits_open_crossing_path() {
        let ctx = egui::Context::default();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        let (mut project, rect, _) = crate::footage_region::tests::fixture();
        project.tracking.tracks[0].intervals = vec![[0.0, 1.0]];
        let binding = project.meta(1).attachment.unwrap();
        app.project = project;
        app.map_rect = rect;
        app.canvas_rect = app.map_rect;
        app.playhead = 0.;
        let before = app.project.clone();
        app.begin_footage_line(binding.clone());
        app.footage_draw.as_mut().unwrap().points = vec![[0.2, 0.2]];
        app.finish_footage_region();
        assert_eq!(app.project, before);
        assert!(app.footage_draw.is_some());
        app.footage_draw.as_mut().unwrap().points.push([0.2, 0.2]);
        app.finish_footage_region();
        assert_eq!(app.project, before);
        assert!(app.footage_draw.is_some());
        app.footage_draw.as_mut().unwrap().points =
            vec![[0.2, 0.2], [0.4, 0.4], [0.2, 0.4], [0.4, 0.2]];
        app.playhead = 1.5;
        app.finish_footage_region();
        assert_eq!(app.project, before);
        assert!(app.footage_draw.is_some());
        assert!(!app.history.undo(&mut app.project));
        app.playhead = 0.;
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(rect),
                events: vec![egui::Event::Key {
                    key: Key::Enter,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Default::default(),
                }],
                ..Default::default()
            },
            |_| {
                app.keys(&ctx);
            },
        );
        out.textures_delta.clear();
        assert!(app.footage_draw.is_none());
        let Layer::Route {
            screen: Some(points),
            ..
        } = &app.project.layers[2]
        else {
            panic!()
        };
        assert_eq!(points.len(), 4);
        assert!(app.history.undo(&mut app.project));
        assert_eq!(app.project, before);
        app.begin_footage_line(binding);
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(rect),
                events: vec![egui::Event::Key {
                    key: Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Default::default(),
                }],
                ..Default::default()
            },
            |_| {
                app.keys(&ctx);
            },
        );
        out.textures_delta.clear();
        assert!(app.footage_draw.is_none());
        assert_eq!(app.project, before);
    }

    #[test]
    fn footage_draft_undo_removes_a_point_instead_of_project_history() {
        for line in [false, true] {
            let ctx = egui::Context::default();
            let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
            let (project, rect, _) = crate::footage_region::tests::fixture();
            let binding = project.meta(1).attachment.unwrap();
            app.project = project;
            app.map_rect = rect;
            app.canvas_rect = app.map_rect;
            let before = app.project.clone();
            if line {
                app.begin_footage_line(binding);
            } else {
                app.begin_footage_region(binding);
            }
            app.footage_draw.as_mut().unwrap().points = vec![[0.2, 0.2], [0.4, 0.2], [0.3, 0.4]];
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(rect),
                    events: vec![
                        egui::Event::ModifiersChanged(Modifiers::COMMAND),
                        egui::Event::Key {
                            key: Key::Z,
                            physical_key: None,
                            pressed: true,
                            repeat: false,
                            modifiers: Modifiers::COMMAND,
                        },
                    ],
                    ..Default::default()
                },
                |_| {
                    app.keys(&ctx);
                },
            );
            out.textures_delta.clear();
            assert_eq!(app.footage_draw.as_ref().unwrap().points.len(), 2);
            assert_eq!(app.project, before);
            assert!(!app.history.undo(&mut app.project));
        }
    }

    #[test]
    fn footage_line_canvas_clicks_finish_as_one_attached_undoable_layer() {
        let ctx = egui::Context::default();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        let (project, rect, _) = crate::footage_region::tests::fixture();
        let binding = project.meta(1).attachment.unwrap();
        app.project = project;
        app.map_rect = rect;
        app.canvas_rect = app.map_rect;
        app.sel = Selection::Layer(0);
        app.playhead = 0.0;
        let original = app.project.clone();
        app.begin_footage_line(binding);
        let mut send = |events| {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(rect),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let response = ui.interact(
                        rect,
                        egui::Id::unique("footage-line-draw"),
                        egui::Sense::click_and_drag(),
                    );
                    app.map_input(ui, &response, rect);
                },
            );
            out.textures_delta.clear();
        };
        for point in [pos2(160., 120.), pos2(320., 120.)] {
            send(vec![egui::Event::PointerMoved(point)]);
            send(vec![egui::Event::PointerButton {
                pos: point,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: Default::default(),
            }]);
            send(vec![egui::Event::PointerButton {
                pos: point,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: Default::default(),
            }]);
        }
        assert_eq!(app.footage_draw.as_ref().unwrap().points.len(), 2);
        app.finish_footage_region();
        assert!(app.footage_draw.is_none());
        assert_eq!(app.project.layers.len(), 3);
        assert!(app.project.meta(2).attachment.is_some());
        let view = app.view(rect);
        let points = crate::frame_route::points(&app.project, 2, 0., &view, rect).unwrap();
        assert!(
            points[0].distance(pos2(160., 120.)) < 0.02
                && points[1].distance(pos2(320., 120.)) < 0.02
        );
        let moved = crate::frame_route::points(&app.project, 2, 1., &view, rect).unwrap();
        assert!(
            moved[0].distance(pos2(240., 120.)) < 0.02
                && moved[1].distance(pos2(400., 120.)) < 0.02
        );
        let loaded: Project =
            serde_json::from_str(&serde_json::to_string(&app.project).unwrap()).unwrap();
        assert_eq!(loaded, app.project);
        assert!(app.history.undo(&mut app.project));
        assert_eq!(app.project, original);
    }

    #[test]
    fn footage_polygon_canvas_clicks_finish_as_one_undoable_layer() {
        let ctx = egui::Context::default();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        let (project, rect, _) = crate::footage_region::tests::fixture();
        let binding = project.meta(1).attachment.unwrap();
        app.project = project;
        app.map_rect = rect;
        app.canvas_rect = app.map_rect;
        app.sel = Selection::Layer(0);
        app.playhead = 0.0;
        let original = app.project.clone();
        app.begin_footage_region(binding.clone());
        let mut send = |events| {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(rect),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let response = ui.interact(
                        rect,
                        egui::Id::unique("footage-polygon-draw"),
                        egui::Sense::click_and_drag(),
                    );
                    app.map_input(ui, &response, rect);
                },
            );
            out.textures_delta.clear();
        };
        for p in [pos2(160.0, 120.0), pos2(320.0, 120.0), pos2(240.0, 240.0)] {
            send(vec![egui::Event::PointerMoved(p)]);
            send(vec![egui::Event::PointerButton {
                pos: p,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: Default::default(),
            }]);
            send(vec![egui::Event::PointerButton {
                pos: p,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: Default::default(),
            }]);
        }
        assert_eq!(app.footage_draw.as_ref().unwrap().points.len(), 3);
        app.finish_footage_region();
        assert!(app.footage_draw.is_none());
        assert_eq!(app.project.layers.len(), 3);
        assert_eq!(app.project.meta(2).attachment, Some(binding));
        let Layer::Region(r) = &app.project.layers[2] else {
            panic!()
        };
        assert_eq!(r.footage, Some(crate::footage_region::Space::Track));
        assert!((r.points[0][0] - 0.2).abs() < 0.001 && (r.points[0][1] - 0.2).abs() < 0.001);
        assert!(app.history.undo(&mut app.project));
        assert_eq!(app.project, original);
    }

    #[test]
    fn footage_pen_drag_curves_the_outline_and_clicking_the_first_anchor_closes_it() {
        let ctx = egui::Context::default();
        let (project, rect, _) = crate::footage_region::tests::fixture();
        let before = project.clone();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        app.map_rect = rect;
        app.canvas_rect = app.map_rect;
        let binding = project.meta(1).attachment.unwrap();
        app.project = project;
        app.begin_footage_region(binding.clone());
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            pressed,
            button: egui::PointerButton::Primary,
            modifiers: Default::default(),
        };
        let first = pos2(160.0, 120.0);
        let corner = pos2(400.0, 120.0);
        let tangent = pos2(440.0, 156.0);
        {
            let mut send = |events| {
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(rect),
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        let response = ui.interact(
                            rect,
                            egui::Id::unique("footage-pen"),
                            egui::Sense::click_and_drag(),
                        );
                        app.map_input(ui, &response, rect);
                    },
                );
                output.textures_delta.clear();
            };
            for point in [first, corner, pos2(400.0, 360.0), pos2(160.0, 360.0), first] {
                send(vec![egui::Event::PointerMoved(point)]);
                send(vec![button(point, true)]);
                if point == corner {
                    send(vec![egui::Event::PointerMoved(tangent)]);
                    send(vec![button(tangent, false)]);
                } else {
                    send(vec![button(point, false)]);
                }
            }
        }
        assert!(app.footage_draw.is_none());
        assert_eq!(app.project.meta(2).attachment, Some(binding));
        let Layer::Region(region) = &app.project.layers[2] else {
            panic!("Expected a tracked region");
        };
        assert_eq!(region.points.len(), 34);
        assert!(region.points.iter().any(|point| point[1] < 0.18));
        assert!(region.points.iter().any(|point| point[0] > 0.52));
        let view = app.view(rect);
        assert!(crate::footage_region::capture_key(&mut app.project, 2, 0.0));
        let at_one = crate::footage_region::projected(&app.project, 2, 1.0, &view, rect).unwrap();
        assert!((at_one.points[0][0] - 240.0).abs() < 0.02);
        assert!(crate::footage_region::edit_vertex(
            &mut app.project,
            2,
            0,
            0,
            1.0,
            &view,
            rect,
            pos2(236.0, 118.0),
            true
        ));
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("curved-footage.json");
        crate::project::save(&app.project, &path).unwrap();
        let loaded = crate::project::load(&path).unwrap();
        let corrected = crate::footage_region::projected(&loaded, 2, 1.0, &view, rect).unwrap();
        assert_eq!(corrected.points.len(), 34);
        assert!((corrected.points[0][0] - 236.0).abs() < 0.02);
        assert!(app.history.undo(&mut app.project));
        assert_eq!(app.project, before);
    }

    #[test]
    fn screen_arrow_drag_moves_both_frame_endpoints_and_can_undo() {
        let ctx = egui::Context::default();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        let mut layer = Layer::new_arrow([0.0, 0.0], [1.0, 1.0]);
        if let Layer::Arrow { screen, curve, .. } = &mut layer {
            *screen = Some([[0.2, 0.3], [0.4, 0.3]]);
            *curve = 0.0;
        }
        app.project.layers.push(layer);
        app.sel = Selection::Layer(0);
        app.playhead = 1.0;
        app.tool = Tool::Select;
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0));
        let from = pos2(240.0, 180.0);
        let to = pos2(320.0, 240.0);
        let original = app.project.clone();
        let mut send = |events| {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(rect),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let response = ui.interact(
                        rect,
                        egui::Id::unique("screen-arrow-drag"),
                        egui::Sense::click_and_drag(),
                    );
                    app.map_input(ui, &response, rect);
                },
            );
            out.textures_delta.clear();
        };
        send(vec![egui::Event::PointerMoved(from)]);
        send(vec![egui::Event::PointerButton {
            pos: from,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: Default::default(),
        }]);
        send(vec![egui::Event::PointerMoved(to)]);
        send(vec![egui::Event::PointerButton {
            pos: to,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: Default::default(),
        }]);
        let Layer::Arrow {
            screen: Some(points),
            from,
            to,
            ..
        } = app.project.layers[0]
        else {
            panic!()
        };
        assert!(
            (points[0][0] - 0.3).abs() < 0.001 && (points[0][1] - 0.4).abs() < 0.001,
            "{points:?}"
        );
        assert!((points[1][0] - 0.5).abs() < 0.001 && (points[1][1] - 0.4).abs() < 0.001);
        assert_eq!((from, to), ([0.0, 0.0], [1.0, 1.0]));
        assert!(app.history.undo(&mut app.project));
        assert_eq!(app.project, original);
    }

    #[test]
    fn screen_route_drag_moves_both_frame_endpoints_and_can_undo() {
        let ctx = egui::Context::default();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        let mut layer = Layer::new_route(vec![[0.0, 0.0], [1.0, 1.0]], false);
        if let Layer::Route { screen, .. } = &mut layer {
            *screen = Some(vec![[0.2, 0.3], [0.4, 0.3]]);
        }
        app.project.layers.push(layer);
        app.sel = Selection::Layer(0);
        app.playhead = 1.0;
        app.tool = Tool::Select;
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0));
        let from = pos2(200.0, 180.0);
        let to = pos2(280.0, 240.0);
        let original = app.project.clone();
        let mut send = |events| {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(rect),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let response = ui.interact(
                        rect,
                        egui::Id::unique("screen-route-drag"),
                        egui::Sense::click_and_drag(),
                    );
                    app.map_input(ui, &response, rect);
                },
            );
            out.textures_delta.clear();
        };
        send(vec![egui::Event::PointerMoved(from)]);
        send(vec![egui::Event::PointerButton {
            pos: from,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: Default::default(),
        }]);
        send(vec![egui::Event::PointerMoved(to)]);
        send(vec![egui::Event::PointerButton {
            pos: to,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: Default::default(),
        }]);
        let Layer::Route {
            screen: Some(points),
            points: geo,
            ..
        } = &app.project.layers[0]
        else {
            panic!()
        };
        assert!(
            (points[0][0] - 0.3).abs() < 0.001 && (points[0][1] - 0.4).abs() < 0.001,
            "{points:?}"
        );
        assert!((points[1][0] - 0.5).abs() < 0.001 && (points[1][1] - 0.4).abs() < 0.001);
        assert_eq!(geo, &vec![[0.0, 0.0], [1.0, 1.0]]);
        assert!(app.history.undo(&mut app.project));
        assert_eq!(app.project, original);
    }

    #[test]
    fn unpinned_line_keeps_resize_box_and_switches_to_vertex_editing() {
        let ctx = egui::Context::default();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        app.add_route(vec![[96.2, 16.8], [100.5, 13.8]]);
        let Layer::Route { screen, .. } = &mut app.project.layers[0] else { unreachable!() };
        *screen = Some(vec![[0.2, 0.3], [0.4, 0.6]]);
        let rect = Rect::from_min_size(pos2(30., 40.), vec2(800., 400.));
        let view = app.view(rect);
        let bounds = app.object_bounds(&view, rect).unwrap();
        assert!(app.route_handles(&view, rect).is_empty());
        let corner = bounds.corners[2];
        app.drag = app.start_object_transform(&view, rect, corner);
        app.update_geometry_drag(&view, rect, corner + vec2(84., 64.), Default::default());
        let pts = crate::frame_route::points(&app.project, 0, app.playhead, &view, rect).unwrap();
        assert!(pts[0].distance(pos2(190., 160.)) < 0.01);
        assert!(pts[1].distance(pos2(430., 340.)) < 0.01);
        app.point_edit = Some(0);
        assert!(app.object_bounds(&view, rect).is_none());
        assert_eq!(app.route_handles(&view, rect).len(), 3);
    }

    #[test]
    fn frame_route_double_click_deletes_vertex_with_one_undo() {
        let ctx = egui::Context::default();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        let mut layer = Layer::new_route(vec![[0., 0.], [1., 1.]], false);
        if let Layer::Route {
            screen,
            scale,
            rotation,
            ..
        } = &mut layer
        {
            *screen = Some(vec![[0.2, 0.3], [0.3, 0.5], [0.4, 0.3]]);
            *scale = 1.5;
            *rotation = 30.;
        }
        app.project.layers.push(layer);
        app.point_edit = Some(0);
        app.sel = Selection::Layer(0);
        app.playhead = 1.;
        app.tool = Tool::Select;
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(800., 600.));
        let view = app.view(rect);
        let original = app.project.clone();
        let before = crate::frame_route::points(&app.project, 0, 1., &view, rect).unwrap();
        let target = before[0];
        for (i, pressed) in [true, false, true, false].into_iter().enumerate() {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    time: Some(10.0 + i as f64 * 0.06),
                    screen_rect: Some(rect),
                    events: vec![
                        egui::Event::PointerMoved(target),
                        egui::Event::PointerButton {
                            pos: target,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: Default::default(),
                        },
                    ],
                    ..Default::default()
                },
                |ui| {
                    let response = ui.interact(
                        rect,
                        egui::Id::unique("route-double-click"),
                        egui::Sense::click_and_drag(),
                    );
                    app.map_input(ui, &response, rect);
                },
            );
            out.textures_delta.clear();
        }
        let after = crate::frame_route::points(&app.project, 0, 1., &view, rect).unwrap();
        assert_eq!(after.len(), 2);
        assert!(before[1].distance(after[0]) < 0.02 && before[2].distance(after[1]) < 0.02);
        assert!(app.history.undo(&mut app.project));
        assert_eq!(app.project, original);
    }

    #[test]
    fn route_midpoint_drag_cancels_on_tool_change_and_escape() {
        let ctx = egui::Context::default();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        let mut layer = Layer::new_route(vec![[0., 0.], [1., 1.]], false);
        if let Layer::Route {
            screen,
            scale,
            rotation,
            ..
        } = &mut layer
        {
            *screen = Some(vec![[0.2, 0.3], [0.4, 0.3]]);
            *scale = 1.5;
            *rotation = 30.;
        }
        app.project.layers.push(layer);
        app.point_edit = Some(0);
        app.sel = Selection::Layer(0);
        app.playhead = 1.;
        app.playing = true;
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(800., 600.));
        let view = app.view(rect);
        let original = app.project.clone();
        let middle = app
            .route_handles(&view, rect)
            .iter()
            .find(|(h, _)| matches!(h, Handle::Mid(0)))
            .unwrap()
            .1;
        app.drag = app.start_route_drag(&view, rect, middle);
        assert!(matches!(
            app.drag,
            Some(Drag::RouteVertex { vertex: 1, .. })
        ));
        assert!(!app.playing);
        let Layer::Route {
            screen: Some(points),
            ..
        } = &app.project.layers[0]
        else {
            panic!()
        };
        assert_eq!(points.len(), 3);
        app.set_tool(Tool::Pan);
        assert_eq!(app.project, original);
        assert!(app.drag.is_none());
        app.point_edit = Some(0);
        let vertex = app.route_handles(&view, rect)[0].1;
        app.drag = app.start_route_drag(&view, rect, vertex);
        assert!(crate::frame_route::edit(
            &mut app.project,
            0,
            1.,
            &view,
            rect,
            crate::frame_route::Edit::Move(0, vertex + vec2(30., 50.))
        ));
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(rect),
                events: vec![egui::Event::Key {
                    key: Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Default::default(),
                }],
                ..Default::default()
            },
            |_| {
                app.keys(&ctx);
            },
        );
        out.textures_delta.clear();
        assert_eq!(app.project, original);
        assert!(app.drag.is_none());
        app.project.meta_mut(0).locked = true;
        assert!(app.route_handles(&view, rect).is_empty());
    }

    #[test]
    fn screen_route_vertex_drag_holds_other_endpoint_and_can_undo() {
        let ctx = egui::Context::default();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        let mut layer = Layer::new_route(vec![[0.0, 0.0], [1.0, 1.0]], false);
        if let Layer::Route { screen, .. } = &mut layer {
            *screen = Some(vec![[0.2, 0.3], [0.4, 0.3]]);
        }
        app.project.layers.push(layer);
        app.point_edit = Some(0);
        app.sel = Selection::Layer(0);
        app.playhead = 1.0;
        app.tool = Tool::Select;
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0));
        let from = pos2(160.0, 180.0);
        let to = pos2(240.0, 240.0);
        let original = app.project.clone();
        let mut send = |events| {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(rect),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let response = ui.interact(
                        rect,
                        egui::Id::unique("screen-route-vertex-drag"),
                        egui::Sense::click_and_drag(),
                    );
                    app.map_input(ui, &response, rect);
                },
            );
            out.textures_delta.clear();
        };
        send(vec![egui::Event::PointerMoved(from)]);
        send(vec![egui::Event::PointerButton {
            pos: from,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: Default::default(),
        }]);
        send(vec![egui::Event::PointerMoved(to)]);
        send(vec![egui::Event::PointerButton {
            pos: to,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: Default::default(),
        }]);
        let Layer::Route {
            screen: Some(points),
            points: geo,
            ..
        } = &app.project.layers[0]
        else {
            panic!()
        };
        assert!(
            (points[0][0] - 0.3).abs() < 0.001 && (points[0][1] - 0.4).abs() < 0.001,
            "{points:?}"
        );
        assert!((points[1][0] - 0.4).abs() < 0.001 && (points[1][1] - 0.3).abs() < 0.001);
        assert_eq!(geo, &vec![[0.0, 0.0], [1.0, 1.0]]);
        assert!(app.history.undo(&mut app.project));
        assert_eq!(app.project, original);
    }

    #[test]
    fn title_canvas_drags_edit_keys_and_undo_without_changing_the_base() {
        let ctx = egui::Context::default();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        app.project
            .layers
            .push(Layer::new_title("Chiang Mai".into(), [0.5, 0.5], 0.0));
        app.sel = Selection::Layer(0);
        app.tool = Tool::Select;
        app.playhead = 1.0;
        let tracks = &mut app.project.meta_mut(0).transform;
        for time in [0.0, 2.0] {
            for (track, value) in [
                (&mut tracks.x, 0.5),
                (&mut tracks.y, 0.5),
                (&mut tracks.size, 100.0),
            ] {
                track.insert(crate::keyframes::Keyframe {
                    time,
                    value,
                    ease: Ease::Linear,
                });
            }
        }
        let original = app.project.clone();
        let frame = Rect::from_min_size(Pos2::ZERO, vec2(800., 600.));
        let bounds = Rect::from_center_size(frame.center(), vec2(120., 60.));
        app.tex.title_hits.push((0, bounds));
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        let send = |app: &mut App, events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(frame),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let response = ui.interact(
                        frame,
                        egui::Id::unique("keyed-title"),
                        egui::Sense::click_and_drag(),
                    );
                    app.map_input(ui, &response, frame);
                },
            );
            output.textures_delta.clear();
        };
        let drag = |app: &mut App, from, to| {
            app.playing = true;
            send(app, vec![egui::Event::PointerMoved(from)]);
            send(app, vec![button(from, true)]);
            send(app, vec![egui::Event::PointerMoved(to)]);
            send(app, vec![button(to, false)]);
            assert!(!app.playing);
            assert_eq!(app.project.layers[0], original.layers[0]);
        };

        drag(&mut app, bounds.center(), bounds.center() + vec2(80., 60.));
        let tracks = app.project.meta(0).transform;
        assert!((tracks.x.sample(1., 0.) - 0.6).abs() < 1e-4);
        assert!((tracks.y.sample(1., 0.) - 0.6).abs() < 1e-4);
        assert!(app.history.undo(&mut app.project));
        assert_eq!(app.project, original);

        let grip = bounds.right_bottom();
        drag(
            &mut app,
            grip,
            bounds.center() + 1.5 * (grip - bounds.center()),
        );
        let tracks = app.project.meta(0).transform;
        assert!((tracks.size.sample(1., 0.) - 150.0).abs() < 1e-4);
        assert_eq!(tracks.size.sample(2., 0.), 100.0);
        assert!(app.history.undo(&mut app.project));
        assert_eq!(app.project, original);
    }

    #[test]
    fn animation_styles_are_a_responsive_grid_of_animated_tiles() {
        const TEXT_ANIMS: [&str; 7] =
            ["None", "Fade", "Slide up", "Slide sideways", "Zoom", "Typewriter", "Water fill"];
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        app.add_layer(Layer::new_title("Hello".into(), [0.5, 0.5], 0.3));
        app.sel = Selection::Layer(0);
        let render = |app: &mut App, width: f32, events: Vec<egui::Event>| {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 5000.))),
                    events,
                    ..Default::default()
                },
                |ui| crate::inspector::show(ui, app),
            );
            out.textures_delta.clear();
            out.platform_output
                .accesskit_update
                .unwrap()
                .nodes
                .into_iter()
                .filter_map(|(_, n)| Some((n.label()?.to_owned(), n.bounds()?)))
                .filter(|(l, _)| TEXT_ANIMS.contains(&l.as_str()))
                .collect::<Vec<_>>()
        };
        let columns = |tiles: &[(String, egui::accesskit::Rect)]| {
            let top = tiles.iter().map(|(_, b)| b.y0).fold(f64::MAX, f64::min);
            tiles
                .iter()
                .filter(|(_, b)| (b.y0 - top).abs() < 1.)
                .count()
        };
        let wide = render(&mut app, 420., vec![]);
        assert_eq!(wide.len(), 7, "every text animation is a tile: {wide:?}");
        assert_eq!(columns(&wide), 6, "six columns at every width");
        assert_eq!(columns(&render(&mut app, 300., vec![])), 6);

        let tiles = render(&mut app, 420., vec![]);
        let b = tiles
            .iter()
            .find(|(l, _)| l == "Typewriter")
            .unwrap()
            .1;
        let at = Pos2::new(((b.x0 + b.x1) / 2.) as f32, ((b.y0 + b.y1) / 2.) as f32);
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        render(&mut app, 420., vec![egui::Event::PointerMoved(at)]);
        render(&mut app, 420., vec![button(true), button(false)]);
        assert!(matches!(
            &app.project.layers[0],
            Layer::Title {
                anim: crate::project::TextAnim::Typewriter,
                ..
            }
        ));
    }

    #[test]
    fn animation_grid_plays_only_the_tile_under_the_pointer() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        app.add_layer(Layer::new_title("Hello".into(), [0.5, 0.5], 0.3));
        app.sel = Selection::Layer(0);
        let mut frame = |pointer: Option<Pos2>| {
            let mut input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(420., 5000.))),
                ..Default::default()
            };
            if let Some(pos) = pointer {
                input.events.push(egui::Event::PointerMoved(pos));
            }
            let mut out = ctx.run_ui(input, |ui| crate::inspector::show(ui, &mut app));
            out.textures_delta.clear();
            out
        };
        let mut out = frame(None);
        for _ in 0..2 {
            out = frame(None);
        }
        assert!(
            out.viewport_output[&egui::ViewportId::ROOT].repaint_delay > std::time::Duration::from_secs(1),
            "nothing hovered: the tiles hold still (WCAG 2.2.2)"
        );
        let tile = out
            .platform_output
            .accesskit_update
            .as_ref()
            .and_then(|u| {
                u.nodes.iter().find_map(|(_, n)| {
                    n.label().filter(|l| *l == "Typewriter").and(n.bounds())
                })
            })
            .expect("an animation tile");
        let centre = Pos2::new(((tile.x0 + tile.x1) / 2.0) as f32, ((tile.y0 + tile.y1) / 2.0) as f32);
        let mut delay = std::time::Duration::MAX;
        for _ in 0..3 {
            delay = frame(Some(centre)).viewport_output[&egui::ViewportId::ROOT].repaint_delay;
        }
        assert!(delay <= std::time::Duration::from_millis(50), "the hovered tile plays: {delay:?}");
    }

    #[test]
    fn callout_and_text_fx_use_the_typography_template() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        app.font_list = Some(std::sync::Arc::new(vec!["Alpha".into()]));
        app.add_layer(Layer::new_callout_from(
            &crate::project::CALLOUTS[0],
            [0., 0.],
        ));
        app.add_layer(Layer::new_text_fx(&crate::project::TEXT_FX[0], [0.5, 0.5]));
        let render = |app: &mut App, events: Vec<egui::Event>| {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(420., 6000.))),
                    events,
                    ..Default::default()
                },
                |ui| crate::inspector::show(ui, app),
            );
            out.textures_delta.clear();
            out.platform_output
                .accesskit_update
                .unwrap()
                .nodes
                .into_iter()
                .filter_map(|(_, n)| Some((n.label().or(n.value())?.to_owned(), n.bounds()?)))
                .collect::<Vec<_>>()
        };
        for i in [0, 1] {
            app.sel = Selection::Layer(i);
            let shown = render(&mut app, vec![]);
            for label in [
                "Next font",
                "Underline",
                "Colour",
                "Letter spacing",
                "Preset style",
            ] {
                assert!(
                    shown.iter().any(|(l, _)| l == label),
                    "layer {i} lacks {label}"
                );
            }
            assert_eq!(
                shown
                    .iter()
                    .filter(|(l, _)| l.starts_with("Text style: "))
                    .count(),
                23,
                "layer {i}"
            );
        }
        // a preset on a callout recolours the text and leaves the box fill alone
        app.sel = Selection::Layer(0);
        let fill_before = match &app.project.layers[0] {
            Layer::Callout { fill, .. } => *fill,
            _ => unreachable!(),
        };
        let shown = render(&mut app, vec![]);
        let r = shown
            .iter()
            .find(|(l, _)| l == "Text style: Yellow outline")
            .unwrap()
            .1;
        let at = Pos2::new(((r.x0 + r.x1) / 2.) as f32, ((r.y0 + r.y1) / 2.) as f32);
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        render(&mut app, vec![egui::Event::PointerMoved(at)]);
        render(&mut app, vec![button(true), button(false)]);
        render(&mut app, vec![]);
        assert!(
            matches!(&app.project.layers[0], Layer::Callout { text_color: [255, 222, 46, 255], fill, .. } if *fill == fill_before)
        );
    }

    fn shape_app(layer: Layer) -> (App, View, Rect) {
        let ctx = egui::Context::default();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        app.project.layers.push(layer);
        app.project.ensure_ids();
        app.sel = Selection::Layer(0);
        app.tool = Tool::Select;
        (app, flat_view(), Rect::from_min_size(Pos2::ZERO, vec2(800., 600.)))
    }

    fn bangkok_square(lon: f64, lat: f64, half: f64) -> Vec<LonLat> {
        vec![
            [lon - half, lat - half],
            [lon + half, lat - half],
            [lon + half, lat + half],
            [lon - half, lat + half],
        ]
    }

    fn holed_area() -> Layer {
        let mut region = Region::new("Area".into(), bangkok_square(100.5, 13.75, 0.02));
        region.holes = vec![bangkok_square(100.5, 13.75, 0.005)];
        Layer::Region(region)
    }

    #[test]
    fn area_selection_has_a_box_with_four_side_grips_and_rotate() {
        let (app, view, frame) = shape_app(holed_area());
        let bounds = app.object_bounds(&view, frame).expect("areas get a box");
        assert_eq!(bounds.side_grips().len(), 4);
        assert!(app.rotation_origin(&bounds, &view, frame).is_some());
        for c in &bounds.corners[1..] {
            assert!(matches!(
                app.start_object_transform(&view, frame, *c),
                Some(Drag::Geometry { grip: GeometryGrip::Corner { .. }, .. })
            ));
        }
        for g in bounds.side_grips() {
            assert!(matches!(
                app.start_object_transform(&view, frame, g),
                Some(Drag::Geometry { grip: GeometryGrip::Side { .. }, .. })
            ));
        }
        assert!(matches!(
            app.start_object_transform(&view, frame, bounds.rotate_button()),
            Some(Drag::Geometry { grip: GeometryGrip::Rotate { .. }, .. })
        ));
    }

    #[test]
    fn corner_drag_scales_area_uniformly_in_one_undo() {
        let (mut app, view, frame) = shape_app(holed_area());
        let before = crate::shape_transform::world_bounds(&app.project.layers[0]).unwrap();
        let bounds = app.object_bounds(&view, frame).unwrap();
        let (corner, opposite) = (bounds.corners[2], bounds.corners[0]);
        app.drag = app.start_object_transform(&view, frame, corner);
        let target = opposite + (corner - opposite) * 2.0;
        app.update_geometry_drag(&view, frame, target, egui::Modifiers::NONE);
        let after = crate::shape_transform::world_bounds(&app.project.layers[0]).unwrap();
        let (w0, h0) = (before[1][0] - before[0][0], before[1][1] - before[0][1]);
        let (w1, h1) = (after[1][0] - after[0][0], after[1][1] - after[0][1]);
        assert!(w1 > w0 * 1.5 && (w1 / h1 - w0 / h0).abs() < 1e-6, "{w0} {w1} {h0} {h1}");
        let Some(Drag::Geometry { before, .. }) = app.drag.take() else { panic!() };
        assert_ne!(before, app.project, "the drag keeps the pre-drag project for one undo step");
    }

    #[test]
    fn side_drag_stretches_one_axis_and_scale_never_mirrors() {
        let (mut app, view, frame) = shape_app(holed_area());
        let before = crate::shape_transform::world_bounds(&app.project.layers[0]).unwrap();
        let bounds = app.object_bounds(&view, frame).unwrap();
        let right = bounds.side_grips().into_iter().max_by(|a, b| a.x.total_cmp(&b.x)).unwrap();
        app.drag = app.start_object_transform(&view, frame, right);
        app.update_geometry_drag(&view, frame, right + vec2(80.0, 0.0), egui::Modifiers::NONE);
        let after = crate::shape_transform::world_bounds(&app.project.layers[0]).unwrap();
        assert!(after[1][0] - after[0][0] > before[1][0] - before[0][0]);
        assert!(((after[1][1] - after[0][1]) - (before[1][1] - before[0][1])).abs() < 1e-12);
        // dragging past the opposite edge keeps a sliver instead of flipping
        app.update_geometry_drag(&view, frame, pos2(0.0, right.y), egui::Modifiers::NONE);
        let flat = crate::shape_transform::world_bounds(&app.project.layers[0]).unwrap();
        assert!(flat[1][0] - flat[0][0] > 0.0);
        assert!(flat[0][0] >= before[0][0] - 1e-6, "the box does not flip past its left side");
    }

    #[test]
    fn area_move_drags_every_ring() {
        let (mut app, _, _) = shape_app(holed_area());
        app.move_selected_shape([0.001, 0.0]);
        let Layer::Region(r) = &app.project.layers[0] else { panic!() };
        assert!(r.points[0][0] > 100.48 + 0.01);
        assert!(r.holes[0][0][0] > 100.495 + 0.01, "the hole moves with its outline");
    }

    #[test]
    fn line_stroke_hit_starts_a_move_and_empty_map_does_not() {
        let line = Layer::new_route(vec![[100.48, 13.75], [100.52, 13.75]], false);
        let (app, view, frame) = shape_app(line);
        let on = view.project(to_world([100.5, 13.75])).unwrap();
        assert!(app.shape_hit(&view, frame, Pos2::from(on) + vec2(0.0, 3.0)));
        assert!(!app.shape_hit(&view, frame, Pos2::from(on) + vec2(0.0, 40.0)));
    }

    #[test]
    fn double_click_on_area_reveals_points_and_escape_hides_them() {
        let (mut app, view, frame) = shape_app(holed_area());
        assert!(app.handle_points(&view, frame).is_none(), "no dots until point edit");
        let center = view.project(to_world([100.51, 13.76])).map(Pos2::from).unwrap();
        assert!(app.double_click_shape(&view, frame, center));
        assert_eq!(app.point_editing(), Some(0));
        assert!(app.handle_points(&view, frame).is_some());
        assert!(app.object_bounds(&view, frame).is_none(), "the box gives way to the dots");
        let ctx = egui::Context::default();
        let escape = egui::Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Default::default(),
        };
        let mut out = ctx.run_ui(
            egui::RawInput {
                events: vec![escape],
                ..Default::default()
            },
            |ui| {
                app.keys(ui.ctx());
            },
        );
        out.textures_delta.clear();
        assert_eq!(app.point_editing(), None);
        assert!(app.object_bounds(&view, frame).is_some());
    }

    #[test]
    fn double_click_on_vertex_in_point_edit_is_left_to_vertex_delete() {
        let (mut app, view, frame) = shape_app(holed_area());
        app.point_edit = Some(0);
        let corner = view.project(to_world([100.48, 13.73])).map(Pos2::from).unwrap();
        assert!(!app.double_click_shape(&view, frame, corner));
        assert_eq!(app.point_editing(), Some(0), "still editing points");
        let empty = pos2(5.0, 5.0);
        assert!(app.double_click_shape(&view, frame, empty));
        assert_eq!(app.point_editing(), None, "double-click on empty map leaves point edit");
    }

    #[test]
    fn selecting_another_layer_leaves_point_edit() {
        let (mut app, _, _) = shape_app(holed_area());
        app.project.layers.push(holed_area());
        app.project.ensure_ids();
        app.point_edit = Some(0);
        app.sel = Selection::Layer(1);
        app.sync_point_edit();
        app.sel = Selection::Layer(0);
        app.sync_point_edit();
        assert_eq!(app.point_editing(), None);
    }

    #[test]
    fn dense_line_shows_thinned_dots() {
        let points: Vec<LonLat> = (0..200).map(|k| [100.49 + k as f64 * 0.0001, 13.75]).collect();
        let (mut app, view, frame) = shape_app(Layer::new_route(points, false));
        app.point_edit = Some(0);
        let (pts, _) = app.handle_points(&view, frame).unwrap();
        let shown = pts.iter().flatten().count();
        assert_eq!(pts.len(), 200, "indices still match the stored points");
        assert!((2..100).contains(&shown), "{shown}");
    }

    #[test]
    fn box_selected_points_delete_together_with_one_undo() {
        let points: Vec<LonLat> = (0..200).map(|k| [100.49 + k as f64 * 0.0001, 13.75]).collect();
        let (mut app, view, frame) = shape_app(Layer::new_route(points.clone(), false));
        app.point_edit = Some(0);
        let at = |k: usize| view.project(to_world(points[k])).map(Pos2::from).unwrap();
        // a box from point 50 to point 99, hidden thinned dots included
        let pick = Rect::from_two_pos(
            at(49).lerp(at(50), 0.5) - vec2(0.0, 20.0),
            at(99).lerp(at(100), 0.5) + vec2(0.0, 20.0),
        );
        app.select_points_in(&view, frame, pick, false);
        assert_eq!(app.selected_points(), (50..100).collect::<Vec<_>>());
        let before = app.project.clone();
        let ctx = egui::Context::default();
        let delete = egui::Event::Key {
            key: Key::Delete,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Default::default(),
        };
        let mut out = ctx.run_ui(
            egui::RawInput { events: vec![delete], ..Default::default() },
            |ui| {
                assert!(app.keys(ui.ctx()).is_empty(), "the layer itself is not deleted");
            },
        );
        out.textures_delta.clear();
        let Layer::Route { points: left, .. } = &app.project.layers[0] else { panic!() };
        assert_eq!(left.len(), 150);
        assert_eq!(left[49], points[49]);
        assert_eq!(left[50], points[100]);
        assert!(app.selected_points().is_empty());
        assert!(app.history.undo(&mut app.project));
        assert_eq!(app.project, before);
        // Shift adds to the selection
        let tiny = |k: usize| Rect::from_center_size(at(k), vec2(0.01, 1.0));
        app.select_points_in(&view, frame, tiny(0), false);
        app.select_points_in(&view, frame, tiny(199), true);
        assert_eq!(app.selected_points(), vec![0, 199]);
    }

    #[test]
    fn box_delete_keeps_an_area_with_at_least_three_points() {
        let (mut app, view, frame) = shape_app(holed_area());
        app.point_edit = Some(0);
        app.select_points_in(&view, frame, frame.expand(1000.0), false);
        let before = app.project.clone();
        assert!(!app.delete_selected_points());
        assert_eq!(app.project, before);
    }

    #[test]
    fn locked_or_footage_area_has_no_box() {
        let (mut app, view, frame) = shape_app(holed_area());
        app.project.meta_mut(0).locked = true;
        assert!(app.object_bounds(&view, frame).is_none());
        let mut footage = holed_area();
        if let Layer::Region(r) = &mut footage {
            r.footage = Some(crate::footage_region::Space::Screen);
        }
        let (app, view, frame) = shape_app(footage);
        assert!(app.object_bounds(&view, frame).is_none());
    }

    #[test]
    fn selection_frame_has_close_corner_grips_side_grips_and_a_rotate_button() {
        let ctx = egui::Context::default();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        app.project
            .layers
            .push(Layer::new_title("Title Text".into(), [0.5, 0.5], 0.0));
        app.project.ensure_ids();
        app.sel = Selection::Layer(0);
        app.tool = Tool::Select;
        let frame = Rect::from_min_size(Pos2::ZERO, vec2(800., 600.));
        let view = flat_view();
        let b = Rect::from_center_size(frame.center(), vec2(200., 60.));
        app.tex.title_hits.push((0, b));
        let bounds = app.object_bounds(&view, frame).unwrap();

        // top-left is the close button; the other three corners resize
        assert!(bounds.close_at(b.left_top()));
        assert!(
            app.start_object_transform(&view, frame, b.left_top())
                .is_none()
        );
        for c in [b.right_top(), b.right_bottom(), b.left_bottom()] {
            assert!(
                matches!(
                    app.start_object_transform(&view, frame, c),
                    Some(Drag::Resize { .. })
                ),
                "{c:?}"
            );
        }
        // one rotate button below the bottom edge
        let spin = bounds.rotate_button();
        assert!((spin.x - b.center().x).abs() < 0.5 && spin.y > b.bottom() + 10.);
        assert!(matches!(
            app.start_object_transform(&view, frame, spin),
            Some(Drag::Rotate { .. })
        ));
        // text boxes get left/right width grips
        for side in [b.left_center(), b.right_center()] {
            assert!(
                matches!(
                    app.start_object_transform(&view, frame, side),
                    Some(Drag::Width { .. })
                ),
                "{side:?}"
            );
        }

        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        let send = |app: &mut App, events| {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(frame),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let r = ui.interact(
                        frame,
                        egui::Id::unique("frame-test"),
                        egui::Sense::click_and_drag(),
                    );
                    app.map_input(ui, &r, frame);
                },
            );
            out.textures_delta.clear();
        };
        let original = app.project.clone();
        // dragging the right grip 100 px out makes a 400 px box: width = 400 / 800
        let from = b.right_center();
        let to = from + vec2(100., 0.);
        send(&mut app, vec![egui::Event::PointerMoved(from)]);
        send(&mut app, vec![button(from, true)]);
        send(&mut app, vec![egui::Event::PointerMoved(to)]);
        send(&mut app, vec![button(to, false)]);
        assert!(
            matches!(&app.project.layers[0], Layer::Title { width, .. } if (*width - 0.5).abs() < 0.01),
            "{:?}",
            app.project.layers[0]
        );
        assert!(app.history.undo(&mut app.project));
        assert_eq!(app.project, original);

        // clicking the close button deletes the layer in one undo step
        let at = b.left_top();
        send(&mut app, vec![egui::Event::PointerMoved(at)]);
        send(&mut app, vec![button(at, true), button(at, false)]);
        send(&mut app, vec![]);
        assert!(app.project.layers.is_empty());
        assert!(app.history.undo(&mut app.project));
        assert_eq!(app.project.layers, original.layers);

        // images and other boxes have no side grips
        let mut overlay =
            Layer::new_overlay([0.0, 0.0], String::new(), 1.0, "Screen".into(), 100.0);
        if let Layer::Overlay { media, .. } = &mut overlay {
            (media.screen, media.pos, media.width, media.height) = (true, [0.5, 0.5], 0.3, 0.3);
        }
        app.project.layers = vec![overlay];
        app.project.ensure_ids();
        app.sel = Selection::Layer(0);
        let o = app.object_bounds(&view, frame).unwrap();
        let mid = o.corners[1].lerp(o.corners[2], 0.5);
        assert!(!matches!(
            app.start_object_transform(&view, frame, mid),
            Some(Drag::Width { .. })
        ));
    }

    #[test]
    fn callout_side_grips_set_its_box_width() {
        let ctx = egui::Context::default();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        app.project
            .layers
            .push(Layer::new_callout_from(&crate::project::CALLOUTS[0], [0.0, 0.0]));
        app.project.ensure_ids();
        app.sel = Selection::Layer(0);
        app.tool = Tool::Select;
        let frame = Rect::from_min_size(Pos2::ZERO, vec2(800., 540.));
        let b = Rect::from_center_size(frame.center(), vec2(200., 80.));
        app.tex.title_hits.push((0, b));
        let view = flat_view();
        for side in [b.left_center(), b.right_center()] {
            assert!(matches!(
                app.start_object_transform(&view, frame, side),
                Some(Drag::Width { .. })
            ));
        }
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        let send = |app: &mut App, events| {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(frame),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let r = ui.interact(
                        frame,
                        egui::Id::unique("callout-width"),
                        egui::Sense::click_and_drag(),
                    );
                    app.map_input(ui, &r, frame);
                },
            );
            out.textures_delta.clear();
        };
        // pulling the right grip 100 px out makes a 400 px box; at 540 px tall that is 800 px at 1080p
        let from = b.right_center();
        send(&mut app, vec![egui::Event::PointerMoved(from)]);
        send(&mut app, vec![button(from, true)]);
        send(&mut app, vec![egui::Event::PointerMoved(from + vec2(100., 0.))]);
        send(&mut app, vec![button(from + vec2(100., 0.), false)]);
        assert!(
            matches!(&app.project.layers[0], Layer::Callout { box_width: Some(w), .. } if (*w - 800.0).abs() < 2.0),
            "{:?}",
            app.project.layers[0]
        );
    }

    #[test]
    fn chart_side_grips_change_only_its_width() {
        let ctx = egui::Context::default();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        app.project
            .layers
            .push(Layer::new_chart([0.5, 0.5], [0.25, 0.4]));
        app.project.ensure_ids();
        app.sel = Selection::Layer(0);
        app.tool = Tool::Select;
        let frame = Rect::from_min_size(Pos2::ZERO, vec2(800., 600.));
        let b = Rect::from_center_size(frame.center(), vec2(200., 240.));
        app.tex.title_hits.push((0, b));
        let view = flat_view();
        assert!(matches!(
            app.start_object_transform(&view, frame, b.left_center()),
            Some(Drag::Width { .. })
        ));
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        let send = |app: &mut App, events| {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(frame),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let r = ui.interact(
                        frame,
                        egui::Id::unique("chart-width"),
                        egui::Sense::click_and_drag(),
                    );
                    app.map_input(ui, &r, frame);
                },
            );
            out.textures_delta.clear();
        };
        let original = app.project.clone();
        // pulling the right grip 100 px out makes a 400 px box: 400 / 800 wide, height unchanged
        let from = b.right_center();
        send(&mut app, vec![egui::Event::PointerMoved(from)]);
        send(&mut app, vec![button(from, true)]);
        send(
            &mut app,
            vec![egui::Event::PointerMoved(from + vec2(100., 0.))],
        );
        send(&mut app, vec![button(from + vec2(100., 0.), false)]);
        assert!(
            matches!(&app.project.layers[0], Layer::Chart { size, .. } if (size[0] - 0.5).abs() < 0.01 && size[1] == 0.4),
            "{:?}",
            app.project.layers[0]
        );
        assert!(app.history.undo(&mut app.project));
        assert_eq!(app.project, original);
    }

    #[test]
    fn callout_box_snaps_releases_and_undoes_as_one_drag() {
        let ctx = egui::Context::default();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        let mut callout = Layer::new_callout_from(&crate::project::CALLOUTS[0], [0., 0.]);
        let Layer::Callout { screen_anchor, .. } = &mut callout else {
            unreachable!()
        };
        *screen_anchor = Some([0.2, 0.3]);
        app.project.layers.push(callout);
        app.sel = Selection::Layer(0);
        app.tool = Tool::Select;
        app.playhead = 1.;
        app.alignment_guides = true;
        let frame = Rect::from_min_size(Pos2::ZERO, vec2(800., 600.));
        let from = pos2(300., 235.);
        app.tex
            .title_hits
            .push((0, Rect::from_center_size(from, vec2(60., 40.))));
        let original = app.project.clone();
        let mut keyed = original.clone();
        let temporary = &mut keyed.meta_mut(0).transform;
        for t in [0., 2.] {
            temporary.x.insert(crate::keyframes::Keyframe {
                time: t,
                value: 30.,
                ease: Ease::Linear,
            });
        }
        let send = |app: &mut App, events| {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(frame),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let response = ui.interact(
                        frame,
                        egui::Id::unique("aligned-callout"),
                        egui::Sense::click_and_drag(),
                    );
                    app.map_input(ui, &response, frame);
                    app.paint_edit(ui.painter(), frame, None);
                },
            );
            out.textures_delta.clear();
            out.shapes.iter().any(|shape| matches!(&shape.shape, egui::Shape::LineSegment { points, stroke }
                if points.iter().all(|point| point.x == 400.) && stroke.color == Color32::from_rgb(105, 223, 252)))
        };
        let offset = |p: &Project| match &p.layers[0] {
            Layer::Callout { offset, .. } => {
                [p.meta(0).transform.x.sample(1., offset[0]), offset[1]]
            }
            _ => unreachable!(),
        };
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        for (project, with_keys) in [(original, false), (keyed, true)] {
            app.project = project.clone();
            send(&mut app, vec![egui::Event::PointerMoved(from)]);
            send(&mut app, vec![button(from, true)]);
            let nearby = from + vec2(97., 24.);
            assert!(send(&mut app, vec![egui::Event::PointerMoved(nearby)]));
            let snapped = offset(&app.project)[0];
            let beyond = from + vec2(109., 24.);
            assert!(!send(&mut app, vec![egui::Event::PointerMoved(beyond)]));
            assert!(offset(&app.project)[0] > snapped);
            assert!(send(&mut app, vec![egui::Event::PointerMoved(nearby)]));
            assert!(!send(&mut app, vec![button(nearby, false)]));
            assert!((offset(&app.project)[0] - snapped).abs() < 0.001);
            if with_keys {
                let after = app.project.meta(0).transform.x;
                assert_eq!(after.keys.len(), 3);
                assert!(after.keys.iter().any(|key| key.time == 1.));
                let (Layer::Callout { offset: after, .. }, Layer::Callout { offset: before, .. }) =
                    (&app.project.layers[0], &project.layers[0])
                else {
                    unreachable!()
                };
                assert_eq!(after[0], before[0]);
            }
            assert!(app.history.undo(&mut app.project));
            assert_eq!(app.project, project);
            if with_keys {
                assert_eq!(app.project.meta(0).transform.x.keys.len(), 2);
            }
        }
    }

    #[test]
    fn screen_callout_pin_drag_moves_in_frame_and_can_undo() {
        let ctx = egui::Context::default();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        let mut layer = Layer::new_callout_from(&crate::project::CALLOUTS[0], [0.0, 0.0]);
        if let Layer::Callout { screen_anchor, .. } = &mut layer {
            *screen_anchor = Some([0.2, 0.3]);
        }
        app.project.layers.push(layer);
        app.sel = Selection::Layer(0);
        app.playhead = 1.0;
        app.tool = Tool::Select;
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0));
        let from = pos2(160.0, 180.0);
        let to = pos2(240.0, 240.0);
        let original = app.project.clone();
        let mut send = |events| {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(rect),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let response = ui.interact(
                        rect,
                        egui::Id::unique("callout-pin-drag"),
                        egui::Sense::click_and_drag(),
                    );
                    app.map_input(ui, &response, rect);
                },
            );
            out.textures_delta.clear();
        };
        send(vec![egui::Event::PointerMoved(from)]);
        send(vec![egui::Event::PointerButton {
            pos: from,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: Default::default(),
        }]);
        send(vec![egui::Event::PointerMoved(to)]);
        send(vec![egui::Event::PointerButton {
            pos: to,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: Default::default(),
        }]);
        let Layer::Callout {
            screen_anchor: Some(at),
            pos,
            ..
        } = app.project.layers[0]
        else {
            panic!()
        };
        assert!(
            (at[0] - 0.3).abs() < 0.001 && (at[1] - 0.4).abs() < 0.001,
            "pin stayed at {at:?}"
        );
        assert_eq!(pos, [0.0, 0.0]);
        assert!(app.history.undo(&mut app.project));
        assert_eq!(app.project, original);
    }

    #[test]
    fn screen_marker_pin_drag_moves_in_frame_and_can_undo() {
        let ctx = egui::Context::default();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        let mut layer = Layer::new_marker([0.0, 0.0], "Marker".into(), [255; 4], 0.0);
        if let Layer::Marker { screen_anchor, .. } = &mut layer {
            *screen_anchor = Some([0.2, 0.3]);
        }
        app.project.layers.push(layer);
        app.sel = Selection::Layer(0);
        app.playhead = 1.0;
        app.tool = Tool::Select;
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0));
        let from = pos2(160.0, 180.0);
        let to = pos2(240.0, 240.0);
        let original = app.project.clone();
        let mut send = |events| {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(rect),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let response = ui.interact(
                        rect,
                        egui::Id::unique("marker-pin-drag"),
                        egui::Sense::click_and_drag(),
                    );
                    app.map_input(ui, &response, rect);
                },
            );
            out.textures_delta.clear();
        };
        send(vec![egui::Event::PointerMoved(from)]);
        send(vec![egui::Event::PointerButton {
            pos: from,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: Default::default(),
        }]);
        send(vec![egui::Event::PointerMoved(to)]);
        send(vec![egui::Event::PointerButton {
            pos: to,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: Default::default(),
        }]);
        let Layer::Marker {
            screen_anchor: Some(at),
            pos,
            ..
        } = app.project.layers[0]
        else {
            panic!()
        };
        assert!(
            (at[0] - 0.3).abs() < 0.001 && (at[1] - 0.4).abs() < 0.001,
            "pin stayed at {at:?}"
        );
        assert_eq!(pos, [0.0, 0.0]);
        assert!(app.history.undo(&mut app.project));
        assert_eq!(app.project, original);
    }

    #[test]
    fn overlay_inspector_samples_source_color_and_draws_a_polygon_mask() {
        use base64::Engine as _;
        use std::io::Cursor;

        let ctx = egui::Context::default();
        ctx.all_styles_mut(|style| style.animation_time = 0.);
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        let pixels = image::RgbaImage::from_fn(128, 64, |x, _| {
            image::Rgba(if x < 64 {
                [30, 190, 60, 255]
            } else {
                [230, 65, 50, 255]
            })
        });
        let mut png = Cursor::new(Vec::new());
        pixels.write_to(&mut png, image::ImageFormat::Png).unwrap();
        let source = base64::engine::general_purpose::STANDARD.encode(png.into_inner());
        let mut layer = Layer::new_overlay([96.16, 16.78], source, 0.5, "Yangon".into(), 10.);
        let Layer::Overlay { media, .. } = &mut layer else {
            panic!()
        };
        media.crop = [0.25, 0., 0.75, 1.];
        media.key = Some(crate::media::ColorKey {
            color: [0, 255, 0],
            tolerance: 0.25,
            softness: 0.15,
        });
        app.project.insert_layer(0, layer, Default::default());
        app.sel = Selection::Layer(0);
        let original = app.project.clone();
        let render = |app: &mut App, events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(480., 1500.))),
                    events,
                    ..Default::default()
                },
                |ui| crate::inspector::show(ui, app),
            );
            output.textures_delta.clear();
            output
        };
        let click = |app: &mut App, point| {
            let pointer = |pressed| egui::Event::PointerButton {
                pos: point,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            render(app, vec![egui::Event::PointerMoved(point), pointer(true)]);
            render(app, vec![pointer(false)])
        };
        fn label(shape: &egui::Shape, name: &str) -> Option<Pos2> {
            match shape {
                egui::Shape::Text(text) if text.galley.text() == name => {
                    Some(text.visual_bounding_rect().center())
                }
                egui::Shape::Vec(shapes) => shapes.iter().find_map(|shape| label(shape, name)),
                _ => None,
            }
        }
        let find_label = |output: egui::FullOutput, name| {
            output
                .shapes
                .iter()
                .find_map(|shape| label(&shape.shape, name))
                .unwrap()
        };
        render(&mut app, vec![]);
        let masks = find_label(render(&mut app, vec![]), "Crop and masks");
        click(&mut app, masks);
        let sample = find_label(render(&mut app, vec![]), "Sample source colour");
        click(&mut app, sample);
        let output = render(&mut app, vec![]);
        let preview = output
            .shapes
            .iter()
            .find_map(|shape| {
                let egui::Shape::Rect(image) = &shape.shape else {
                    return None;
                };
                (image.brush.is_some() && image.rect.size() == vec2(128., 64.))
                    .then_some(image.rect)
            })
            .expect("image thumbnail in the source color picker");
        assert_eq!(app.project, original);
        click(&mut app, preview.left_center() + vec2(32., 0.));
        let Layer::Overlay { media, .. } = &app.project.layers[0] else {
            panic!()
        };
        let key = media.key.as_ref().unwrap();
        assert_eq!(key.color, [30, 190, 60]);
        assert_eq!((key.tolerance, key.softness), (0.25, 0.15));
        assert!(app.history.undo(&mut app.project));
        assert_eq!(app.project, original);
        assert!(!app.history.undo(&mut app.project));

        let draw = find_label(render(&mut app, vec![]), "Draw polygon on source");
        click(&mut app, draw);
        let cropped = render(&mut app, vec![])
            .shapes
            .iter()
            .find_map(|shape| {
                let egui::Shape::Rect(image) = &shape.shape else {
                    return None;
                };
                (image.brush.is_some() && image.rect.size() == vec2(64., 64.)).then_some(image.rect)
            })
            .expect("cropped source preview");
        for point in [vec2(16., 16.), vec2(48., 16.), vec2(32., 48.)] {
            click(&mut app, cropped.min + point);
        }
        assert_eq!(app.project, original);
        let finish = find_label(render(&mut app, vec![]), "Finish mask");
        click(&mut app, finish);
        let Layer::Overlay { media, .. } = &app.project.layers[0] else {
            panic!()
        };
        assert_eq!(media.mask, [[0.25, 0.25], [0.75, 0.25], [0.5, 0.75]]);
        assert_eq!(media.crop, [0.25, 0., 0.75, 1.]);
        let masked = crate::media::prepare(pixels, media);
        assert_eq!(masked.dimensions(), (64, 64));
        assert_eq!(masked.get_pixel(1, 1)[3], 0);
        assert_eq!(masked.get_pixel(32, 24)[3], 255);
        assert!(app.history.undo(&mut app.project));
        assert_eq!(app.project, original);
        assert!(!app.history.undo(&mut app.project));
    }

    #[test]
    fn canvas_pointer_drag_moves_mask_and_can_undo() {
        let ctx = egui::Context::default();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        let mut layer =
            Layer::new_overlay([0.0, 0.0], String::new(), 1.0, "Mask drag".into(), 10.0);
        if let Layer::Overlay { media, .. } = &mut layer {
            media.screen = true;
            media.mask = vec![[0.1, 0.1], [0.9, 0.1], [0.9, 0.9], [0.1, 0.9]];
        }
        app.project.layers.push(layer);
        app.sel = Selection::Layer(0);
        app.playhead = 1.0;
        app.media_mask_edit = true;
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0));
        let from = pos2(240.0, 180.0);
        let to = pos2(320.0, 255.0);
        let mut send = |events| {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(rect),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let response = ui.interact(
                        rect,
                        egui::Id::unique("test-mask-canvas"),
                        egui::Sense::click_and_drag(),
                    );
                    app.map_input(ui, &response, rect);
                },
            );
            out.textures_delta.clear();
        };
        send(vec![egui::Event::PointerMoved(from)]);
        send(vec![egui::Event::PointerButton {
            pos: from,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: Default::default(),
        }]);
        send(vec![egui::Event::PointerMoved(to)]);
        send(vec![egui::Event::PointerButton {
            pos: to,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: Default::default(),
        }]);
        let Layer::Overlay { media, .. } = &app.project.layers[0] else {
            panic!()
        };
        assert!(
            (media.mask[0][0] - 0.3).abs() < 1e-5 && (media.mask[0][1] - 0.35).abs() < 1e-5,
            "{:?}",
            media.mask
        );
        app.history.undo(&mut app.project);
        let Layer::Overlay { media, .. } = &app.project.layers[0] else {
            panic!()
        };
        assert_eq!(media.mask[0], [0.1, 0.1]);
    }

    #[test]
    fn canvas_mask_inserts_deletes_and_respects_lock() {
        let ctx = egui::Context::default();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        let mut layer = Layer::new_overlay([0.0, 0.0], String::new(), 0.5, "Mask".into(), 10.0);
        if let Layer::Overlay { media, .. } = &mut layer {
            media.screen = true;
            media.fit = crate::media::Fit::Cover;
            media.mask = vec![[0.2, 0.2], [0.8, 0.2], [0.8, 0.8], [0.2, 0.8]];
        }
        app.project.layers.push(layer);
        app.sel = Selection::Layer(0);
        app.playhead = 1.0;
        app.media_mask_edit = true;
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0));
        let view = flat_view();
        let points = app.mask_handles(&view, rect).unwrap();
        let middle = points[0].unwrap().lerp(points[1].unwrap(), 0.5);
        let Some(Drag::Mask {
            layer,
            vertex,
            before,
        }) = app.start_mask_drag(&view, rect, middle)
        else {
            panic!()
        };
        assert_eq!((layer, vertex), (0, 1));
        let Layer::Overlay { media, .. } = &app.project.layers[0] else {
            panic!()
        };
        assert_eq!(media.mask.len(), 5);
        assert!((media.mask[1][0] - 0.5).abs() < 1e-5);
        assert_ne!(before, app.project);
        assert!(app.delete_mask_at(&view, rect, middle));
        let Layer::Overlay { media, .. } = &app.project.layers[0] else {
            panic!()
        };
        assert_eq!(media.mask.len(), 4);
        app.project.meta_mut(0).locked = true;
        assert!(app.mask_handles(&view, rect).is_none());
    }

    #[test]
    fn line_and_image_follow_top_track_for_paint_and_pick() {
        let ctx = egui::Context::default();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        let mut line = Layer::new_route(vec![[0., 0.], [1., 1.]], false);
        if let Layer::Route { screen, .. } = &mut line {
            *screen = Some(vec![[0.2, 0.5], [0.8, 0.5]]);
        }
        let mut image = Layer::new_overlay([0., 0.], String::new(), 1., "Image".into(), 100.);
        if let Layer::Overlay { media, .. } = &mut image {
            media.screen = true;
            media.pos = [0.5, 0.5];
            media.width = 0.4;
            media.height = 0.4;
        }
        app.project.layers = vec![line, image];
        app.project.ensure_ids();
        app.playhead = 2.;
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(800., 600.));
        let view = flat_view();
        assert_eq!(timeline::paint_order(&app.project), [1, 0]);
        assert_eq!(app.pick(&view, rect, rect.center()), Some(0));
        app.project.visual_track_order = vec![1, 0];
        assert_eq!(timeline::paint_order(&app.project), [0, 1]);
        assert_eq!(app.pick(&view, rect, rect.center()), Some(1));
        app.project.meta_mut(1).hidden = true;
        assert_eq!(app.pick(&view, rect, rect.center()), Some(0));
    }

    #[test]
    fn screen_media_picking_and_grips_follow_frame() {
        let ctx = egui::Context::default();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        let mut layer = Layer::new_overlay([0.0, 0.0], String::new(), 1.0, "Screen".into(), 100.0);
        if let Layer::Overlay { media, .. } = &mut layer {
            media.screen = true;
            media.pos = [0.5, 0.5];
            media.width = 0.4;
            media.height = 0.4;
        }
        app.project.layers.push(layer);
        app.playhead = 2.0;
        app.sel = Selection::Layer(0);
        let rect = Rect::from_min_size(pos2(20.0, 40.0), vec2(800.0, 600.0));
        let view = flat_view();
        assert_eq!(app.pick(&view, rect, rect.center()), Some(0));
        assert_eq!(app.pick(&view, rect, rect.min), None);
        let bounds = app.object_bounds(&view, rect).unwrap();
        let (grip, anchor, value) = (bounds.corners[2], bounds.anchor, bounds.size);
        assert_eq!(anchor, rect.center());
        assert_eq!(value, 0.4);
        assert!(grip.x > anchor.x && grip.y > anchor.y);
        let tracks = &mut app.project.meta_mut(0).media_motion;
        tracks.frame_x.insert(crate::keyframes::Keyframe {
            time: 2.,
            value: 0.75,
            ease: Ease::Linear,
        });
        tracks.frame_width.insert(crate::keyframes::Keyframe {
            time: 2.,
            value: 0.2,
            ease: Ease::Linear,
        });
        let bounds = app.object_bounds(&view, rect).unwrap();
        let (anchor, width) = (bounds.anchor, bounds.size);
        assert_eq!(anchor, rect.lerp_inside([0.75, 0.5]));
        assert_eq!(width, 0.2);
        assert_eq!(app.pick(&view, rect, anchor), Some(0));
        assert_eq!(app.pick(&view, rect, rect.center()), None);
    }

    #[test]
    fn media_resizes_from_upper_left_and_rotates_from_outside_a_corner() {
        let ctx = egui::Context::default();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        let mut layer = Layer::new_overlay([0.0, 0.0], String::new(), 1.0, "Screen".into(), 100.0);
        if let Layer::Overlay { media, .. } = &mut layer {
            media.screen = true;
            media.pos = [0.5, 0.5];
            media.width = 0.3;
            media.height = 0.3;
        }
        app.project.layers.push(layer);
        app.project.ensure_ids();
        app.playhead = 2.0;
        app.sel = Selection::Layer(0);
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(800., 600.));
        let view = flat_view();
        let bounds = app.object_bounds(&view, rect).unwrap();
        for corner in &bounds.corners[1..] {
            let corner = *corner;
            assert!(matches!(
                app.start_object_transform(&view, rect, corner),
                Some(Drag::Resize { .. })
            ));
        }
        let original = app.project.clone();
        let frame = |app: &mut App, events| {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(rect),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let response = ui.interact(
                        rect,
                        egui::Id::unique("corner-transform-test"),
                        Sense::click_and_drag(),
                    );
                    app.map_input(ui, &response, rect);
                },
            );
            out.textures_delta.clear();
        };
        frame(&mut app, vec![]);
        let drag = |app: &mut App, from, to| {
            let press = |pos, pressed| Event::PointerButton {
                pos,
                pressed,
                button: egui::PointerButton::Primary,
                modifiers: Modifiers::NONE,
            };
            frame(app, vec![Event::PointerMoved(from), press(from, true)]);
            frame(app, vec![Event::PointerMoved(to)]);
            frame(app, vec![press(to, false)]);
        };
        let from = bounds.corners[2];
        drag(&mut app, from, bounds.anchor + (from - bounds.anchor) * 1.5);
        assert!((app.object_bounds(&view, rect).unwrap().size - 0.45).abs() < 0.002);
        assert!(app.history.undo(&mut app.project));
        assert_eq!(app.project, original);

        let bounds = app.object_bounds(&view, rect).unwrap();
        let from = bounds.rotate_button();
        let offset = from - bounds.anchor;
        let to = bounds.anchor + vec2(-offset.y, offset.x);
        app.project
            .meta_mut(0)
            .media_motion
            .rotation
            .insert(crate::keyframes::Keyframe {
                time: 0.,
                value: 0.,
                ease: Ease::Linear,
            });
        let keyed = app.project.clone();
        drag(&mut app, from, to);
        let tracks = &app.project.meta[0].media_motion;
        assert!((tracks.rotation.sample_angle(2., 0.) - 90.0).abs() < 0.01);
        assert_eq!(tracks.rotation.sample_angle(0., 0.), 0.);
        assert!(app.history.undo(&mut app.project));
        assert_eq!(app.project, keyed);
    }

    #[test]
    fn newspaper_canvas_resize_updates_scene_size_and_undoes() {
        use crate::templates::{Scene, Variant};
        let ctx = egui::Context::default();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        app.playhead = 1.;
        app.add_layer(
            Scene {
                variant: Variant::Clippings,
                clippings: Some(Default::default()),
                ..Default::default()
            }
            .layer(),
        );
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(800., 600.));
        let bounds = app.object_bounds(&flat_view(), rect).unwrap();
        let (from, anchor, value) = (bounds.corners[2], bounds.anchor, bounds.size);
        assert_eq!(value, 100.);
        let to = anchor.lerp(from, 0.6);
        let before = app.project.clone();
        let mut send = |events| {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(rect),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let response = ui.interact(
                        rect,
                        egui::Id::unique("newspaper-resize"),
                        egui::Sense::click_and_drag(),
                    );
                    app.map_input(ui, &response, rect);
                },
            );
            out.textures_delta.clear();
        };
        send(vec![egui::Event::PointerMoved(from)]);
        send(vec![egui::Event::PointerButton {
            pos: from,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: Default::default(),
        }]);
        send(vec![egui::Event::PointerMoved(to)]);
        send(vec![egui::Event::PointerButton {
            pos: to,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: Default::default(),
        }]);
        let size = app.object_bounds(&flat_view(), rect).unwrap().size;
        assert!((size - 60.).abs() < 0.1, "size {size}");
        assert!(app.history.undo(&mut app.project));
        assert_eq!(app.project, before);
        app.project.meta_mut(0).locked = true;
        assert!(app.object_bounds(&flat_view(), rect).is_none());
    }

    #[test]
    fn money_rain_drag_moves_only_the_burst_origin() {
        use crate::templates::{
            Scene, Variant,
            money::{Money, Style},
        };
        let ctx = egui::Context::default();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        app.playhead = 1.;
        app.add_layer(
            Scene {
                variant: Variant::Money,
                money: Some(Money {
                    style: Style::Burst,
                    ..Default::default()
                }),
                ..Default::default()
            }
            .layer(),
        );
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(800., 600.));
        let from = app.money_burst_grip(rect).unwrap();
        let to = rect.lerp_inside([0.71, 0.36]);
        let before = app.project.clone();
        let mut send = |events| {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(rect),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let response = ui.interact(
                        rect,
                        egui::Id::unique("money-burst-drag"),
                        egui::Sense::click_and_drag(),
                    );
                    app.map_input(ui, &response, rect);
                },
            );
            out.textures_delta.clear();
        };
        send(vec![egui::Event::PointerMoved(from)]);
        send(vec![egui::Event::PointerButton {
            pos: from,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: Default::default(),
        }]);
        send(vec![egui::Event::PointerMoved(to)]);
        send(vec![egui::Event::PointerButton {
            pos: to,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: Default::default(),
        }]);
        assert!(app.money_burst_grip(rect).unwrap().distance(to) < 0.1);
        assert!(app.history.undo(&mut app.project));
        assert_eq!(app.project, before);
        app.project.meta_mut(0).locked = true;
        assert!(app.money_burst_grip(rect).is_none());
        app.project.meta_mut(0).locked = false;
        let Layer::Template { content, .. } = &mut app.project.layers[0] else {
            panic!()
        };
        content.money.as_mut().unwrap().style = Style::Dollars;
        assert!(app.money_burst_grip(rect).is_none());
        assert!(!app.grabs_selected(&flat_view(), rect, from));
    }

    #[test]
    fn every_template_gets_a_corner_resize_box() {
        use crate::templates::{Scene, Variant};
        let ctx = egui::Context::default();
        let frame = Rect::from_min_size(Pos2::ZERO, vec2(800., 600.));
        let view = flat_view();
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        // drags the bottom-right corner of a template drawn in `b` by `by`
        let resize = |scene: Scene, b: Rect, by: Vec2| {
            let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
            app.playhead = 1.;
            app.add_layer(scene.layer());
            app.sel = Selection::Layer(0);
            app.tool = Tool::Select;
            app.tex.title_hits.push((0, b));
            let bounds = app.object_bounds(&view, frame).expect("a box around the template");
            let corner = bounds.corners[2];
            assert!(matches!(
                app.start_object_transform(&view, frame, corner),
                Some(Drag::Resize { .. })
            ));
            let send = |app: &mut App, events| {
                let mut out = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(frame),
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        let r = ui.interact(frame, egui::Id::unique("template-resize"), egui::Sense::click_and_drag());
                        app.map_input(ui, &r, frame);
                    },
                );
                out.textures_delta.clear();
            };
            send(&mut app, vec![egui::Event::PointerMoved(corner)]);
            send(&mut app, vec![button(corner, true)]);
            send(&mut app, vec![egui::Event::PointerMoved(corner + by)]);
            send(&mut app, vec![button(corner + by, false)]);
            let Layer::Template { content, .. } = app.project.layers[0].clone() else { panic!() };
            content
        };
        // a card with placement: its size grows with the corner
        let card = Scene {
            variant: Variant::Subscribe,
            subscribe: Some(Default::default()),
            ..Default::default()
        };
        let before = card.placement_tracks().unwrap().size.sample(0.0, card.subscribe.as_ref().unwrap().width);
        let b = Rect::from_center_size(frame.center(), vec2(200., 60.));
        let grown = resize(card, b, vec2(50., 15.));
        let after = grown.placement_tracks().unwrap().size.sample(0.0, grown.subscribe.as_ref().unwrap().width);
        assert!(after > before + 5.0, "{before} -> {after}");
        // a full-frame card shrinks to the corner
        let b = Rect::from_center_size(frame.center(), frame.size() * 0.94);
        let shrunk = resize(Scene { variant: Variant::Metric, ..Default::default() }, b, vec2(-188., -141.));
        let size = shrunk.size.expect("metric cards take a size");
        assert!((size - 50.0).abs() < 3.0, "{size}");
        // pulling a side handle out stretches it wider: half-width 100 -> 150 is 1.5 times
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        app.playhead = 1.;
        app.add_layer(Scene { variant: Variant::Metric, size: Some(50.0), ..Default::default() }.layer());
        app.sel = Selection::Layer(0);
        app.tool = Tool::Select;
        let b = Rect::from_center_size(frame.center(), vec2(200., 140.));
        app.tex.title_hits.push((0, b));
        assert!(matches!(
            app.start_object_transform(&view, frame, b.right_center()),
            Some(Drag::Width { .. })
        ));
        let send = |app: &mut App, events| {
            let mut out = ctx.run_ui(
                egui::RawInput { screen_rect: Some(frame), events, ..Default::default() },
                |ui| {
                    let r = ui.interact(frame, egui::Id::unique("template-stretch"), egui::Sense::click_and_drag());
                    app.map_input(ui, &r, frame);
                },
            );
            out.textures_delta.clear();
        };
        let from = b.right_center();
        send(&mut app, vec![egui::Event::PointerMoved(from)]);
        send(&mut app, vec![button(from, true)]);
        send(&mut app, vec![egui::Event::PointerMoved(from + vec2(50., 0.))]);
        send(&mut app, vec![button(from + vec2(50., 0.), false)]);
        let Layer::Template { content, .. } = &app.project.layers[0] else { panic!() };
        assert!((content.stretch.unwrap_or(1.0) - 1.5).abs() < 0.03, "{:?}", content.stretch);
        assert_eq!(content.size, Some(50.0), "a side handle leaves the size alone");
        // cards stretch through their placement tracks, never narrower than natural
        let card = Scene { variant: Variant::Subscribe, subscribe: Some(Default::default()), ..Default::default() };
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        app.playhead = 1.;
        app.add_layer(card.layer());
        app.sel = Selection::Layer(0);
        app.tool = Tool::Select;
        app.tex.title_hits.push((0, b));
        assert!(matches!(app.start_object_transform(&view, frame, b.right_center()), Some(Drag::Width { .. })));
        send(&mut app, vec![egui::Event::PointerMoved(from)]);
        send(&mut app, vec![button(from, true)]);
        send(&mut app, vec![egui::Event::PointerMoved(from + vec2(30., 0.))]);
        send(&mut app, vec![button(from + vec2(30., 0.), false)]);
        let Layer::Template { content, .. } = &app.project.layers[0] else { panic!() };
        assert!((content.stretch() - 1.3).abs() < 0.03, "{}", content.stretch());
        assert_eq!(content.stretch, None, "cards keep it in their tracks");
        // a round TikTok follow badge only scales
        let badge = Scene { variant: Variant::Follow, follow: Some(Default::default()), ..Default::default() };
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        app.playhead = 1.;
        app.add_layer(badge.layer());
        app.sel = Selection::Layer(0);
        app.tex.title_hits.push((0, b));
        assert!(!matches!(app.start_object_transform(&view, frame, b.right_center()), Some(Drag::Width { .. })));
        // and it draws at that size
        let poster = |scene: &Scene| {
            let mut bounds = None;
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(frame), ..Default::default() }, |ui| {
                bounds = crate::templates::paint(ui.painter(), frame, [0.5, 0.5], 1.0, [0.0, 5.0], scene, &mut |_| None).0;
            });
            out.textures_delta.clear();
            bounds.unwrap()
        };
        let full = poster(&Scene { variant: Variant::Metric, ..Default::default() });
        // side handles stretch only the width
        let wide = poster(&Scene { variant: Variant::Metric, size: Some(50.0), stretch: Some(1.5), ..Default::default() });
        let half_drawn = poster(&Scene { variant: Variant::Metric, size: Some(50.0), ..Default::default() });
        assert!((wide.width() - half_drawn.width() * 1.5).abs() < 1.0 && (wide.height() - half_drawn.height()).abs() < 0.5);
        let half = poster(&Scene { variant: Variant::Metric, size: Some(50.0), ..Default::default() });
        assert!((half.width() - full.width() * 0.5).abs() < 1.0, "{full:?} {half:?}");
    }

    #[test]
    fn dateline_region_cannot_be_selected_at_greenwich() {
        let ctx = egui::Context::default();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        app.project.layers.push(Layer::Region(Region::new(
            "Dateline".into(),
            vec![[179.0, -1.0], [-179.0, -1.0], [-179.0, 1.0], [179.0, 1.0]],
        )));
        app.playhead = 2.0;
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
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0));
        assert_eq!(app.pick(&view, rect, rect.center()), None);
    }

    #[test]
    fn globe_region_pick_uses_visible_fill_and_real_edges() {
        let ctx = egui::Context::default();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        let mut region = Region::new(
            "Globe".into(),
            vec![[16., -28.], [118., -28.], [118., 28.], [16., 28.]],
        );
        region
            .holes
            .push(vec![[26., -11.], [47., -11.], [47., 11.], [26., 11.]]);
        app.project.layers.push(Layer::Region(region));
        app.playhead = 2.;
        let rect = Rect::from_min_size(pos2(9., 17.), vec2(960., 720.));
        let camera = Camera {
            center: [0., 0.],
            zoom: 3.5,
            bearing: 0.,
            pitch: 0.,
        };
        let view = View::new(&camera, rect.size().into(), true);
        let pixel = |point| Pos2::from(view.project(to_world(point)).unwrap()) + rect.min.to_vec2();
        assert_eq!(app.pick(&view, rect, pixel([54., 1.])), Some(0));
        assert_eq!(app.pick(&view, rect, pixel([34., 0.])), None);
        assert_eq!(app.pick(&view, rect, pixel([16., 0.])), Some(0));
        assert_eq!(app.pick(&view, rect, pixel([-54., 1.])), None);
        let (center, radius) = view.globe_disc().unwrap();
        let sky = Pos2::from(center) + rect.min.to_vec2() + vec2(radius + 3., 0.);
        assert_eq!(app.pick(&view, rect, sky), None);
    }

    #[test]
    fn region_pick_skips_hole_and_selects_other_island() {
        let ctx = egui::Context::default();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        let outer = vec![
            [100.37, 13.68],
            [100.51, 13.68],
            [100.51, 13.83],
            [100.37, 13.83],
        ];
        let mut region = Region::new("Area".into(), outer);
        region.holes.push(vec![
            [100.41, 13.72],
            [100.41, 13.76],
            [100.44, 13.76],
            [100.44, 13.72],
        ]);
        region.parts.push(crate::project::PolygonPart {
            points: vec![
                [100.55, 13.73],
                [100.60, 13.73],
                [100.60, 13.78],
                [100.55, 13.78],
            ],
            holes: vec![],
        });
        app.project.layers.push(Layer::Region(region));
        app.playhead = 2.0;
        let view = flat_view();
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0));
        let screen = |point| Pos2::from(view.project(to_world(point)).unwrap());
        let hole = screen([100.425, 13.74]);
        let island = screen([100.575, 13.75]);
        assert!(rect.contains(hole) && rect.contains(island));
        assert_eq!(app.pick(&view, rect, hole), None);
        assert_eq!(app.pick(&view, rect, island), Some(0));
        app.sel = Selection::Layer(0);
        app.region_ring = 1;
        assert_eq!(app.editable().unwrap().0.len(), 4);
    }

    fn recovery_close_frame(
        ctx: &egui::Context,
        app: &mut App,
        requested: bool,
    ) -> Vec<egui::ViewportCommand> {
        let mut input = egui::RawInput::default();
        if requested {
            input
                .viewports
                .get_mut(&egui::ViewportId::ROOT)
                .unwrap()
                .events
                .push(egui::ViewportEvent::Close);
        }
        ctx.run_logic(&input, |ctx| app.poll_recovery_close(ctx))
            .viewport_commands
            .remove(&egui::ViewportId::ROOT)
            .unwrap_or_default()
    }

    fn close_frame(ctx: &egui::Context, app: &mut App) -> Vec<egui::ViewportCommand> {
        let mut input = egui::RawInput::default();
        input.viewports.get_mut(&egui::ViewportId::ROOT).unwrap().events.push(egui::ViewportEvent::Close);
        ctx.run_logic(&input, |ctx| app.close_logic(ctx))
            .viewport_commands
            .remove(&egui::ViewportId::ROOT)
            .unwrap_or_default()
    }

    #[test]
    fn closing_with_unsaved_changes_asks_first() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(dir.path().join("tiles")));
        assert!(!app.unsaved(), "a fresh project has nothing to save");
        assert!(!close_frame(&ctx, &mut app).contains(&egui::ViewportCommand::CancelClose));
        assert!(matches!(app.recovery_close, RecoveryClose::Ready), "a clean project just closes");
        app.recovery_close = RecoveryClose::Idle;
        app.project.duration = 7.0;
        assert!(app.unsaved());
        let commands = close_frame(&ctx, &mut app);
        assert!(commands.contains(&egui::ViewportCommand::CancelClose));
        assert_eq!(app.unsaved_prompt, Some(Unsaved::Close));
        assert!(matches!(app.recovery_close, RecoveryClose::Idle), "recovery waits for the answer");
    }

    #[test]
    fn new_and_open_ask_only_when_there_is_unsaved_work() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(dir.path().join("tiles")));
        let file = dir.path().join("a.omv");
        project::save(&Project { duration: 5.0, ..Default::default() }, &file).unwrap();
        app.after_saving(Unsaved::OpenPath(file.clone()));
        assert_eq!(app.unsaved_prompt, None);
        assert_eq!((app.project.duration, app.path.as_ref()), (5.0, Some(&file)));
        assert!(!app.unsaved(), "an opened file starts saved");
        app.project.duration = 8.0;
        app.after_saving(Unsaved::New);
        assert_eq!(app.unsaved_prompt, Some(Unsaved::New));
        assert_eq!(app.project.duration, 8.0, "nothing is replaced before the answer");
        app.project.duration = 5.0;
        assert!(!app.unsaved(), "undoing back to the file is saved again");
    }

    #[test]
    fn audio_is_measured_off_the_ui_thread_and_relinks_only_the_same_clip() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(dir.path().join("tiles")));
        let finish = |app: &mut App| {
            let deadline = std::time::Instant::now() + Duration::from_secs(10);
            while app.audio_probe.is_some() {
                assert!(std::time::Instant::now() < deadline);
                app.poll_audio_probe(&ctx);
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let missing = dir.path().join("missing.wav");
        app.add_audio_file(missing.clone());
        assert!(app.audio_probe.is_some(), "the probe runs on a worker");
        assert!(app.project.audio.is_empty());
        finish(&mut app);
        assert!(app.status.starts_with("Could not add audio"), "{}", app.status);

        let tone = dir.path().join("tone.wav");
        assert!(
            std::process::Command::new(export::ffmpeg_path())
                .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-protocol_whitelist", "file,pipe,fd", "-i", "sine=duration=1"])
                .arg(&tone)
                .status()
                .unwrap()
                .success()
        );
        app.add_audio_file(tone.clone());
        finish(&mut app);
        assert_eq!(app.project.audio.len(), 1, "{}", app.status);
        assert!((app.project.audio[0].length - 1.0).abs() < 0.05);
        app.probe_audio(AudioProbe::Relink(0, missing.clone(), tone.clone()));
        app.project.audio[0].path = dir.path().join("changed.wav");
        finish(&mut app);
        assert_eq!(app.project.audio[0].path, dir.path().join("changed.wav"), "a clip changed meanwhile is left alone");
        app.probe_audio(AudioProbe::Relink(0, dir.path().join("changed.wav"), tone.clone()));
        finish(&mut app);
        assert_eq!(app.project.audio[0].path, tone);
    }

    #[test]
    fn new_projects_start_with_the_last_chosen_style() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(dir.path().join("tiles")));
        assert!(app.project.labels && !app.unsaved());
        assert!(serde_json::from_str::<Project>("{}").unwrap().labels);
        assert_eq!(app.project.style, project::MapStyle::Satellite);
        assert_eq!(app.new_project().style, project::MapStyle::Satellite);
        app.new_style_path = Some(dir.path().join("style.json"));
        app.remember_style(project::MapStyle::Dark);
        let saved: project::MapStyle =
            serde_json::from_slice(&std::fs::read(dir.path().join("style.json")).unwrap()).unwrap();
        assert_eq!(saved, project::MapStyle::Dark);
        app.run_unsaved(Unsaved::New);
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while app.project_switch.is_some() {
            assert!(std::time::Instant::now() < deadline);
            app.poll_project_switch();
        }
        assert_eq!(app.project.style, project::MapStyle::Dark);
        assert!(app.project.labels);
        assert!(!app.unsaved(), "a new project is not an edit");
    }

    #[test]
    fn recovered_work_counts_as_unsaved() {
        let ctx = egui::Context::default();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        app.request_project_switch(Project { duration: 4.0, ..Default::default() }, None, true);
        assert_eq!(app.project.duration, 4.0);
        assert!(app.unsaved());
    }

    #[test]
    fn normal_quit_waits_for_the_portable_save() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(dir.path().join("tiles")));
        let path = dir.path().join("ရန်ကုန်.omv");
        let (tx, rx) = std::sync::mpsc::channel();
        app.bundle_job = Some((path.clone(), crate::map_services::Job::from_receiver(rx)));
        let commands = recovery_close_frame(&ctx, &mut app, true);
        assert!(commands.contains(&egui::ViewportCommand::CancelClose));
        assert!(!commands.contains(&egui::ViewportCommand::Close));
        tx.send(Ok(path)).unwrap();
        let commands = recovery_close_frame(&ctx, &mut app, false);
        assert!(commands.contains(&egui::ViewportCommand::Close));
        assert!(app.bundle_job.is_none());
    }

    #[test]
    fn normal_quit_keeps_the_editor_open_after_a_portable_save_failure() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(dir.path().join("tiles")));
        app.project.duration = 7.0;
        let path = dir.path().join("เชียงใหม่.omv");
        let (tx, rx) = std::sync::mpsc::channel();
        app.bundle_job = Some((path, crate::map_services::Job::from_receiver(rx)));

        let commands = recovery_close_frame(&ctx, &mut app, true);
        assert!(commands.contains(&egui::ViewportCommand::CancelClose));
        tx.send(Err(anyhow::anyhow!("disk full"))).unwrap();

        let commands = recovery_close_frame(&ctx, &mut app, false);
        assert!(!commands.contains(&egui::ViewportCommand::Close));
        assert!(matches!(app.recovery_close, RecoveryClose::Idle));
        assert!(app.bundle_job.is_none());
        assert_eq!(app.project.duration, 7.0);
        assert_eq!(app.status, "Could not bundle project: disk full");
    }

    #[test]
    fn recovery_close_waits_for_the_latest_edits_before_closing() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(dir.path().join("tiles")));
        let recovery_dir = dir.path().join("recovery");
        app.recovery = Some(crate::recovery::Session::new(
            recovery_dir.clone(),
            &app.project,
        ));
        app.project.flags.push(0.0);
        app.project.duration = 7.0;

        let commands = recovery_close_frame(&ctx, &mut app, true);
        assert!(commands.contains(&egui::ViewportCommand::CancelClose));
        assert!(!commands.contains(&egui::ViewportCommand::Close));
        app.project.duration = 9.0;
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            let commands = recovery_close_frame(&ctx, &mut app, false);
            if commands.contains(&egui::ViewportCommand::Close) {
                break;
            }
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(1));
        }
        let latest = crate::recovery::latest(&recovery_dir).unwrap().unwrap();
        assert_eq!(project::load(&latest).unwrap().duration, 9.0);
        let commands = recovery_close_frame(&ctx, &mut app, true);
        assert!(!commands.contains(&egui::ViewportCommand::CancelClose));
    }

    #[test]
    fn recovery_close_keeps_current_project_open_after_a_write_failure() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(dir.path().join("tiles")));
        let blocked = dir.path().join("blocked");
        std::fs::write(&blocked, b"not a directory").unwrap();
        app.recovery = Some(crate::recovery::Session::new(blocked, &app.project));
        app.project.duration = 7.0;
        let commands = recovery_close_frame(&ctx, &mut app, true);
        assert!(commands.contains(&egui::ViewportCommand::CancelClose));

        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while app.recovery_close == RecoveryClose::Saving {
            let commands = recovery_close_frame(&ctx, &mut app, false);
            assert!(!commands.contains(&egui::ViewportCommand::Close));
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(1));
        }

        assert!(app.recovery_close == RecoveryClose::Failed);
        let commands = recovery_close_frame(&ctx, &mut app, true);
        assert!(commands.contains(&egui::ViewportCommand::CancelClose));
        assert_eq!(app.project.duration, 7.0);
        assert!(
            app.status
                .starts_with("Could not preserve project recovery before closing")
        );
    }

    #[test]
    fn footage_inspector_accepts_typed_outside_opacity() {
        let ctx = egui::Context::default();
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(dir.path().join("tiles")));
        let mut region = project::Region::new(
            "Footage region".into(),
            vec![[0.2, 0.2], [0.8, 0.2], [0.5, 0.8]],
        );
        region.footage = Some(crate::footage_region::Space::Screen);
        region.placement = project::Placement::Only;
        app.add_layer(Layer::Region(region));
        let render = |app: &mut App, events: Vec<egui::Event>| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(470., 1500.))),
                    events,
                    ..Default::default()
                },
                |ui| crate::inspector::show(ui, app),
            );
            output.textures_delta.clear();
            output
        };
        render(&mut app, vec![]);
        let output = render(&mut app, vec![]);
        let value = shadow_text_point(&output.shapes, "80%");
        let click = |pressed| egui::Event::PointerButton {
            pos: value,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        render(
            &mut app,
            vec![egui::Event::PointerMoved(value), click(true)],
        );
        render(&mut app, vec![click(false)]);
        let key = |key, modifiers| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        render(
            &mut app,
            vec![
                key(Key::A, Modifiers::COMMAND),
                egui::Event::Text("35%".into()),
            ],
        );
        render(&mut app, vec![key(Key::Enter, Modifiers::NONE)]);

        let Layer::Region(region) = &app.project.layers[0] else {
            unreachable!()
        };
        assert!((region.controls.outside_opacity - 0.35).abs() < 0.001);
    }

    #[test]
    fn editing_camera_stop_zoom_updates_the_camera_track_and_is_undoable() {
        let ctx = egui::Context::default();
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(dir.path().join("tiles")));
        app.cam.zoom = 11.0;
        app.project.stops = vec![project::CameraStop {
            t: 0.0,
            hold: 0.0,
            ease: project::Ease::Linear,
            cam: app.cam,
            style: None,
            labels: None,
            dim: 0.0,
            transition: Default::default(),
            zoom_delay: 0.0,
            zoom_dur: None,
            camera_phase: None,
        }];
        app.sel = Selection::Stop(0);
        let before = app.project.clone();
        let render = |app: &mut App, events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(470., 900.))),
                    events,
                    ..Default::default()
                },
                |ui| crate::inspector::show(ui, app),
            );
            output.textures_delta.clear();
            output
        };
        render(&mut app, vec![]);
        let output = render(&mut app, vec![]);
        assert_eq!(app.project, before);
        let pos = shadow_text_point(&output.shapes, "11.00");
        let button = |pressed| Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        render(&mut app, vec![Event::PointerMoved(pos), button(true)]);
        render(&mut app, vec![button(false)]);
        let key = |key, modifiers| Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        render(
            &mut app,
            vec![key(Key::A, Modifiers::COMMAND), Event::Text("13.5".into())],
        );
        render(&mut app, vec![key(Key::Enter, Modifiers::NONE)]);
        render(&mut app, vec![]);
        assert_eq!(app.project.stops[0].cam.zoom, 13.5);
        assert_eq!(
            camera_at(&app.project.stops, app.playhead, app.cam).zoom,
            13.5
        );
        assert!(app.history.undo(&mut app.project));
        assert_eq!(app.project, before);
    }

    #[test]
    fn project_switch_recovers_edits_made_while_snapshot_is_pending() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(dir.path().join("tiles")));
        let recovery_dir = dir.path().join("recovery");
        app.recovery = Some(crate::recovery::Session::new(
            recovery_dir.clone(),
            &app.project,
        ));
        app.project.flags.push(0.0);
        app.project.duration = 7.0;
        let incoming = Project {
            duration: 6.0,
            ..Default::default()
        };
        let incoming_path = dir.path().join("next.omv");
        app.request_project_switch(incoming, Some(incoming_path.clone()), false);

        assert_eq!(app.project.duration, 7.0);
        assert!(app.path.is_none());
        app.project.duration = 9.0;
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while app.project_switch.is_some() {
            assert!(std::time::Instant::now() < deadline);
            app.poll_project_switch();
            std::thread::sleep(Duration::from_millis(1));
        }

        assert_eq!(app.project.duration, 6.0);
        assert_eq!(app.path, Some(incoming_path));
        let latest = crate::recovery::latest(&recovery_dir).unwrap().unwrap();
        assert_eq!(project::load(&latest).unwrap().duration, 9.0);
    }

    #[test]
    fn project_switch_preserves_work_when_recovery_write_fails() {
        let ctx = egui::Context::default();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        let path =
            std::env::temp_dir().join(format!("omv-recovery-blocked-{}", std::process::id()));
        std::fs::write(&path, b"not a directory").unwrap();
        app.recovery = Some(crate::recovery::Session::new(path.clone(), &app.project));
        app.project.duration = 7.0;
        app.request_project_switch(Project::default(), None, false);
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while app.project_switch.is_some() {
            assert!(std::time::Instant::now() < deadline);
            app.poll_project_switch();
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(
            app.status
                .starts_with("Could not preserve previous project recovery")
        );
        assert_eq!(app.project.duration, 7.0);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn playhead_advances_and_stops_at_end() {
        assert_eq!(advance(1.0, 0.5, 12.0), (1.5, true));
        assert_eq!(advance(11.9, 0.5, 12.0), (12.0, false));
        assert_eq!(advance(12.0, 0.016, 12.0), (12.0, false));
    }

    #[test]
    fn hit_tests_for_lines_and_areas() {
        let sq = [
            pos2(0.0, 0.0),
            pos2(10.0, 0.0),
            pos2(10.0, 10.0),
            pos2(0.0, 10.0),
        ];
        assert!(inside(&sq, pos2(5.0, 5.0)) && !inside(&sq, pos2(15.0, 5.0)));
        assert!(near_line(
            &[pos2(0.0, 0.0), pos2(100.0, 0.0)],
            pos2(50.0, 5.0),
            6.0
        ));
        assert!(!near_line(
            &[pos2(0.0, 0.0), pos2(100.0, 0.0)],
            pos2(120.0, 0.0),
            6.0
        ));
    }

    #[test]
    fn clicks_find_the_topmost_popup_part() {
        let card = Rect::from_min_size(pos2(0.0, 0.0), vec2(100.0, 80.0));
        let hits = [
            (0, pos2(50.0, 100.0), 15.0, Some(card)),
            (3, pos2(60.0, 110.0), 15.0, None),
        ];
        assert_eq!(
            popup_hit(&hits, pos2(60.0, 110.0)),
            Some(PopupHit::Pin(3)),
            "later layer on top"
        );
        assert_eq!(popup_hit(&hits, pos2(50.0, 40.0)), Some(PopupHit::Card(0)));
        assert_eq!(popup_hit(&hits, pos2(300.0, 300.0)), None);
    }

    #[test]
    fn completed_model_import_commits_once_and_failure_keeps_project() {
        let ctx = egui::Context::default();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        app.map_rect = Rect::from_min_size(Pos2::ZERO, vec2(800., 600.));
        app.canvas_rect = app.map_rect;
        app.cam = Camera {
            center: [0., 0.],
            zoom: 16.,
            pitch: 40.,
            bearing: 90.,
        };
        app.playhead = 2.;
        let before = app.project.clone();
        app.finish_model_import(Err(anyhow::anyhow!("bad model")));
        assert_eq!(app.project, before);
        assert!(app.status.contains("bad model"));
        let fixture = crate::model3d::fixture();
        let geometry = fixture.asset.load().unwrap();
        app.finish_model_import(Ok((fixture.asset, geometry)));
        assert_eq!(app.project.layers.len(), before.layers.len() + 1);
        let Layer::Model(model) = app.project.layers.last().unwrap() else {
            panic!()
        };
        assert!(model.valid());
        assert!(model.meters_per_unit < 100000.);
        assert_eq!(model.start, 2.);
        assert!(matches!(app.sel, Selection::Layer(_)));
        assert!(app.history.undo(&mut app.project));
        assert_eq!(app.project, before);
    }

    #[test]
    fn model_library_job_adds_one_portable_layer_at_the_playhead() {
        use openmapvideo_model3d::model_asset::catalog::Preset;

        let ctx = egui::Context::default();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(std::env::temp_dir()));
        app.map_rect = Rect::from_min_size(Pos2::ZERO, vec2(800., 600.));
        app.canvas_rect = app.map_rect;
        app.cam.center = [98.99, 18.79];
        app.playhead = 2.;
        let before = app.project.clone();
        let mut job = crate::model3d::ImportJob::preset(Preset::Sala);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let result = loop {
            if let Some(result) = job.poll() {
                break result;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "Stock model did not load"
            );
            std::thread::sleep(std::time::Duration::from_millis(2));
        };
        app.finish_model_import(result);
        assert_eq!(app.project.layers.len(), before.layers.len() + 1);
        let Layer::Model(model) = app.project.layers.last().unwrap() else {
            panic!("Expected a 3D model layer");
        };
        assert_eq!(model.asset.name, Preset::Sala.name());
        assert_eq!(model.anchor, app.cam.center);
        assert_eq!(model.start, 2.);
        model.asset.load().unwrap();
        assert!(app.history.undo(&mut app.project));
        assert_eq!(app.project, before);
    }

    #[test]
    fn new_layers_show_at_the_playhead() {
        let route = |s, e| {
            let mut l = Layer::new_route(vec![[0.0, 0.0], [1.0, 1.0]], false);
            timeline::set_span(&mut l, s, e);
            l
        };
        // mid-video: the clip starts 2 s early (draw-on time) and the playhead stays
        let mut l = route(5.0, 12.0);
        assert_eq!(place_visible(&mut l, 5.0, 12.0), 5.0);
        assert_eq!(timeline::span(&l, 12.0), (3.0, 10.0));
        // at 0 s there is no room before, so the playhead moves to where the line is fully drawn
        let mut l = route(0.0, 10.0);
        assert_eq!(place_visible(&mut l, 0.0, 12.0), 2.0);
        // a marker at the very end is visible, not mid-fade
        let mut m = Layer::new_marker([0.0, 0.0], String::new(), [0; 4], 12.0);
        let t = place_visible(&mut m, 12.0, 12.0);
        let Layer::Marker { appear, .. } = m else {
            unreachable!()
        };
        assert!(
            t <= 12.0
                && scene::marker_motion(crate::project::MarkerAnim::None, t - appear).1 == 1.0,
            "appear {appear}, playhead {t}"
        );
    }

    #[test]
    fn new_layers_are_never_zero_length() {
        assert_eq!(new_span(2.0, 12.0, 5.0), (2.0, 7.0));
        assert_eq!(
            new_span(10.0, 12.0, 5.0),
            (10.0, 12.0),
            "clamped to the end"
        );
        assert_eq!(new_span(11.95, 12.0, 5.0), (7.0, 12.0));
        assert_eq!(
            new_span(12.0, 3.0, 5.0),
            (0.0, 3.0),
            "shorter than the default"
        );
    }

    #[test]
    fn space_tap_toggles_hold_and_pan_does_not() {
        let mut s = SpaceKey::default();
        assert!(!s.key(true));
        assert!(s.key(false), "tap");
        s.key(true);
        s.panned |= s.down; // what a space-held map drag does
        assert!(!s.key(false), "hold + drag pans");
        assert!(!s.key(false), "release without press");
        s.key(true);
        assert!(s.key(false), "next tap toggles again");
    }

    #[test]
    fn drag_shapes_build_and_ignore_tiny_drags() {
        let (a, b) = (pos2(100.0, 100.0), pos2(40.0, 160.0));
        assert_eq!(drag_shape(Shape::Rectangle, a, b).unwrap().len(), 4);
        assert_eq!(drag_shape(Shape::Circle, a, b).unwrap().len(), 64);
        let sq = drag_shape(Shape::Square, a, pos2(90.0, 60.0)).unwrap();
        let bb = Rect::from_points(&sq);
        assert_eq!(bb.width(), bb.height());
        assert!(drag_shape(Shape::Rectangle, a, a + vec2(2.0, 2.0)).is_none());
        assert!(drag_shape(Shape::Polygon, a, b).is_none());
    }

    #[test]
    fn shape_to_points_unprojects_each_point() {
        let v = flat_view();
        let pts = drag_shape(Shape::Rectangle, pos2(300.0, 200.0), pos2(500.0, 400.0)).unwrap();
        let ll = screen_to_ll(&v, &pts);
        assert_eq!(ll.len(), 4);
        // top-left is north-west of bottom-right, and the centre of the view is Bangkok
        assert!(ll[0][0] < ll[2][0] && ll[0][1] > ll[2][1]);
        let c = screen_to_ll(&v, &[pos2(400.0, 300.0)])[0];
        assert!((c[0] - BANGKOK.center[0]).abs() < 1e-6 && (c[1] - BANGKOK.center[1]).abs() < 1e-6);
        // points off the globe are dropped
        let globe = View::new(
            &Camera {
                zoom: 1.0,
                ..BANGKOK
            },
            [800.0, 600.0],
            true,
        );
        assert_eq!(
            screen_to_ll(&globe, &[pos2(400.0, 300.0), pos2(5.0, 5.0)]).len(),
            1,
            "the corner is off the globe"
        );
    }

    #[test]
    fn freehand_simplifies_and_caps() {
        let wiggle: Vec<Pos2> = (0..5000)
            .map(|i| {
                let a = i as f32 * 0.01;
                pos2(
                    300.0 + 200.0 * a.cos() + (i % 7) as f32,
                    300.0 + 200.0 * a.sin(),
                )
            })
            .collect();
        let out = freehand(&wiggle).unwrap();
        assert!(out.len() <= 500 && out.len() >= 3);
        let circle: Vec<Pos2> = (0..2000)
            .map(|i| pos2(300.0, 300.0) + Vec2::angled(i as f32 * 0.00314) * 150.0)
            .collect();
        let n = freehand(&circle).unwrap().len();
        assert!(
            (10..=80).contains(&n),
            "a smooth loop ends up with a few dozen points, got {n}"
        );
        assert!(freehand(&[pos2(0.0, 0.0), pos2(1.0, 1.0), pos2(2.0, 0.0)]).is_none());
    }

    #[test]
    fn open_pen_path_keeps_both_ends() {
        let nodes = [
            (pos2(0.0, 0.0), Vec2::ZERO),
            (pos2(10.0, 0.0), vec2(0.0, 5.0)),
            (pos2(20.0, 0.0), Vec2::ZERO),
        ];
        let p = pen_path(&nodes, false);
        assert_eq!(
            (p[0], *p.last().unwrap()),
            (pos2(0.0, 0.0), pos2(20.0, 0.0))
        );
        assert!(p.len() > 10, "the middle node's handle curves both sides");
    }

    #[test]
    fn pen_corners_are_straight_and_handles_curve() {
        let sq = [
            (pos2(0.0, 0.0), Vec2::ZERO),
            (pos2(10.0, 0.0), Vec2::ZERO),
            (pos2(10.0, 10.0), Vec2::ZERO),
        ];
        assert_eq!(
            pen_path(&sq, true),
            vec![pos2(10.0, 0.0), pos2(10.0, 10.0), pos2(0.0, 0.0)]
        );
        let curved = [
            (pos2(0.0, 0.0), vec2(5.0, -5.0)),
            (pos2(10.0, 0.0), Vec2::ZERO),
            (pos2(10.0, 10.0), Vec2::ZERO),
        ];
        let p = pen_path(&curved, true);
        assert_eq!(p.len(), 16 + 1 + 16);
        assert_eq!(p[15], pos2(10.0, 0.0));
    }

    #[test]
    fn handles_prefer_vertices_then_midpoints() {
        let pts = [
            Some(pos2(0.0, 0.0)),
            Some(pos2(100.0, 0.0)),
            Some(pos2(100.0, 100.0)),
        ];
        assert_eq!(
            hit_handle(&pts, true, pos2(3.0, 2.0)),
            Some(Handle::Vertex(0))
        );
        assert_eq!(
            hit_handle(&pts, true, pos2(50.0, 2.0)),
            Some(Handle::Mid(0))
        );
        assert_eq!(
            hit_handle(&pts, true, pos2(50.0, 50.0)),
            Some(Handle::Mid(2)),
            "closing segment"
        );
        assert_eq!(
            hit_handle(&pts, false, pos2(50.0, 50.0)),
            None,
            "open routes have no closing segment"
        );
        assert_eq!(
            segments(&[Some(pos2(0.0, 0.0)), None, Some(pos2(1.0, 1.0))], false).len(),
            0
        );
    }

    #[test]
    fn gif_settings_show_effective_limits_without_mutating_video_presets() {
        let ctx = egui::Context::default();
        let mut settings = project::ExportSettings {
            format: Format::Gif,
            aspect: Aspect::Portrait,
            short_side: 2160,
            fps: 60,
            gif_fps: None,
        };
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            super::export_settings_controls(ui, &mut settings);
        });
        output.textures_delta.clear();
        let text: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|entry| match &entry.shape {
                egui::Shape::Text(shape) => Some(shape.galley.job.text.as_str()),
                _ => None,
            })
            .collect();
        assert!(text.contains(&"720p"));
        assert!(text.contains(&"30 fps"));
        assert!(!text.contains(&"60 fps"));
        assert!(!text.contains(&"2160p"));
        assert_eq!(settings.short_side, 2160);
        assert_eq!(settings.fps, 60);
        let option = output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.job.text == "24 fps" => {
                    Some(text.pos + text.galley.rect.center().to_vec2())
                }
                _ => None,
            })
            .unwrap();
        let button = |pressed| egui::Event::PointerButton {
            pos: option,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        for events in [
            vec![egui::Event::PointerMoved(option), button(true)],
            vec![button(false)],
        ] {
            ctx.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    super::export_settings_controls(ui, &mut settings);
                },
            )
            .textures_delta
            .clear();
        }
        assert_eq!(settings.output_fps(), 24);
        assert_eq!(settings.fps, 60);
        assert_eq!(settings.size(), [720, 1280]);
    }

    #[test]
    fn letterbox_keeps_aspect() {
        let r = letterbox(
            Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 400.0)),
            Aspect::Landscape,
        );
        assert!((r.width() / r.height() - 16.0 / 9.0).abs() < 1e-4 && r.height() == 400.0);
        let r = letterbox(
            Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 400.0)),
            Aspect::Portrait,
        );
        assert!((r.width() / r.height() - 9.0 / 16.0).abs() < 1e-4);
    }

    #[test]
    fn shift_wraps_longitude() {
        let mut c = Camera {
            center: [179.0, 0.0],
            ..BANGKOK
        };
        shift_center(&mut c, [2.0 / 360.0, 0.0]);
        assert!((c.center[0] + 179.0).abs() < 1e-6);
        shift_center(&mut c, [0.0, -5.0]);
        assert!(c.center[1] > 85.0);
    }

    #[test]
    fn portable_bundle_worker_saves_the_snapshot_while_editing_continues() {
        use std::time::Instant;
        let ctx = egui::Context::default();
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(dir.path().join("tiles")));
        let path = dir.path().join("เชียงใหม่.omv");
        app.project.labels = true;
        app.start_bundle(path.clone());
        assert!(app.bundle_job.is_some());
        app.project.labels = false;
        let deadline = Instant::now() + Duration::from_secs(5);
        while app.bundle_job.is_some() && Instant::now() < deadline {
            let _ = app.poll_bundle(&ctx);
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(app.bundle_job.is_none());
        assert!(app.status.contains("Portable copy saved"), "{}", app.status);
        assert!(project::load(&path).unwrap().labels);
        assert!(!app.project.labels);
        assert!(app.path.is_none());
    }

    #[test]
    fn save_path_uses_native_extension() {
        for (input, expected) in [
            ("trip", "trip.omv"),
            ("trip.omv", "trip.omv"),
            ("Trip.OMV", "Trip.OMV"),
            ("trip.json", "trip.omv"),
            ("trip.omv.json", "trip.omv"),
            ("เชียงใหม่.v2", "เชียงใหม่.v2.omv"),
        ] {
            assert_eq!(omv_path(input.into()), PathBuf::from(expected));
        }
    }

    #[test]
    fn opens_native_and_legacy_projects_without_changing_their_paths() {
        let ctx = egui::Context::default();
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::with_tiles(&ctx, TileCache::without_workers(dir.path().into()));
        for extension in ["omv", "omv.json"] {
            let path = dir.path().join(format!("ရန်ကုန်.{extension}"));
            let project = Project {
                duration: 8.,
                ..Project::default()
            };
            project::save(&project, &path).unwrap();
            app.open_project(path.clone());
            assert_eq!(app.path.as_ref(), Some(&path));
            assert_eq!(app.project.duration, 8.);
        }
    }

    #[test]
    fn bundled_fonts_have_editor_glyphs() {
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::theme::fonts());
        ctx.run_ui(Default::default(), |_| {})
            .textures_delta
            .clear();
        let font = egui::FontId::proportional(14.0);
        for s in [
            "⏮", "▶", "⏸", "⏭", "✈", "🚗", "🚢", "🚆", "🚶", "↺", "·", "|", "−", "…", "⬅", "➡", "⬆", "⬇",
        ] {
            assert!(
                ctx.fonts_mut(|f| f.has_glyphs(&font, s)),
                "missing glyph {s}"
            );
        }
    }
}

#[path = "app_surface_region.rs"]
pub(crate) mod surface_region;

