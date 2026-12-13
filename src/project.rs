use crate::geo::LonLat;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Debug)]
pub struct Camera {
    pub center: LonLat,
    pub zoom: f64,
    pub bearing: f32,
    pub pitch: f32,
}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Debug, Default)]
pub enum Ease {
    Linear,
    #[default]
    InOut,
    Out,
    /// quintic in-out: slow start, long glide
    Cinematic,
}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Debug, Default)]
pub enum MapStyle {
    #[default]
    Satellite,
    Streets,
    Light,
    Dark,
    Sand,
    Slate,
    Sage,
    Ink,
    Terrain,
    Waterways,
    Detailed,
    Night,
    Blueprint,
    Rose,
    Ocean,
}

impl MapStyle {
    // Legacy colour palettes remain renderable in saved projects.
    pub(crate) const PICKER: [Self; 7] = [
        Self::Satellite,
        Self::Streets,
        Self::Light,
        Self::Dark,
        Self::Terrain,
        Self::Waterways,
        Self::Detailed,
    ];

    /// Downloaded imagery with no offline equivalent; in the bundled atlas it streams when
    /// online and the bundled Light map shows through until it arrives.
    pub(crate) fn streams_online(self) -> bool {
        matches!(self, Self::Satellite | Self::Streets)
    }

    /// Dark land under light text: labels switch to light ink.
    pub(crate) fn is_dark(self) -> bool {
        matches!(self, Self::Dark | Self::Night | Self::Blueprint)
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Satellite => "Satellite",
            Self::Streets => "Streets",
            Self::Light => "Light",
            Self::Dark => "Dark",
            Self::Sand => "Sand",
            Self::Slate => "Slate",
            Self::Sage => "Sage",
            Self::Ink => "Ink",
            Self::Night => "Night",
            Self::Blueprint => "Blueprint",
            Self::Rose => "Rose",
            Self::Ocean => "Ocean",
            Self::Terrain => "Terrain",
            Self::Waterways => "Waterways",
            Self::Detailed => "Detailed",
        }
    }

    pub(crate) fn palette(self) -> Option<crate::map_palette::Palette> {
        match self {
            Self::Sand => Some([[100, 70, 47], [214, 176, 132], [255, 243, 216]]),
            Self::Slate => Some([[43, 66, 85], [141, 169, 188], [232, 243, 250]]),
            Self::Sage => Some([[48, 79, 68], [153, 179, 147], [236, 244, 217]]),
            Self::Ink => Some([[23, 30, 40], [163, 168, 175], [250, 250, 249]]),
            // inverted: lines (darkest in the base map) turn light, land stays darkest
            Self::Night => Some([[168, 178, 204], [12, 16, 28], [36, 42, 60]]),
            Self::Blueprint => Some([[214, 232, 250], [18, 48, 92], [30, 72, 132]]),
            Self::Rose => Some([[110, 52, 70], [214, 160, 172], [252, 238, 240]]),
            Self::Ocean => Some([[22, 62, 74], [96, 170, 184], [238, 248, 246]]),
            _ => None,
        }
    }

    pub fn url(&self) -> &'static str {
        match self {
            Self::Satellite => {
                "https://server.arcgisonline.com/ArcGIS/rest/services/World_Imagery/MapServer/tile/{z}/{y}/{x}"
            }
            Self::Streets => crate::water::basemap::STREETS_TEMPLATE,
            Self::Light | Self::Sand | Self::Slate | Self::Sage | Self::Ink | Self::Rose | Self::Ocean | Self::Night | Self::Blueprint => {
                "https://server.arcgisonline.com/ArcGIS/rest/services/Canvas/World_Light_Gray_Base/MapServer/tile/{z}/{y}/{x}"
            }
            Self::Dark => {
                "https://server.arcgisonline.com/ArcGIS/rest/services/Canvas/World_Dark_Gray_Base/MapServer/tile/{z}/{y}/{x}"
            }
            Self::Waterways => crate::water::basemap::CACHE_TEMPLATE,
            Self::Detailed => crate::water::basemap::DETAILED_TEMPLATE,
            Self::Terrain => {
                "https://s3.amazonaws.com/elevation-tiles-prod/terrarium/{z}/{x}/{y}.png"
            }
        }
    }
    /// Remote overlay, or None for local Natural Earth labels.
    pub fn labels_url(&self) -> Option<&'static str> {
        match self {
            Self::Terrain => Some(
                "https://server.arcgisonline.com/ArcGIS/rest/services/Reference/World_Boundaries_and_Places/MapServer/tile/{z}/{y}/{x}",
            ),
            Self::Streets | Self::Satellite | Self::Detailed | Self::Waterways => None,
            Self::Light | Self::Sand | Self::Slate | Self::Sage | Self::Ink | Self::Rose | Self::Ocean => Some(
                "https://server.arcgisonline.com/ArcGIS/rest/services/Canvas/World_Light_Gray_Reference/MapServer/tile/{z}/{y}/{x}",
            ),
            Self::Dark | Self::Night | Self::Blueprint => Some(
                "https://server.arcgisonline.com/ArcGIS/rest/services/Canvas/World_Dark_Gray_Reference/MapServer/tile/{z}/{y}/{x}",
            ),
        }
    }
    /// Deepest tile level the provider serves; the scene overzooms past it.
    pub fn max_zoom(&self) -> u8 {
        match self {
            Self::Satellite => 19,
            Self::Light | Self::Dark | Self::Sand | Self::Slate | Self::Sage | Self::Ink | Self::Night | Self::Blueprint | Self::Rose | Self::Ocean => 16,
            Self::Terrain => 15,
            Self::Waterways | Self::Detailed | Self::Streets => crate::water::basemap::MAX_ZOOM,
        }
    }
    pub fn attribution(&self) -> &'static str {
        match self {
            Self::Satellite => "Esri, Vantor, Earthstar Geographics, GIS User Community | NASA Earth Observatory",
            Self::Streets => crate::water::basemap::CREDIT,
            Self::Light | Self::Dark | Self::Sand | Self::Slate | Self::Sage | Self::Ink | Self::Night | Self::Blueprint | Self::Rose | Self::Ocean => {
                "Esri, HERE, Garmin, © OpenStreetMap contributors"
            }
            Self::Waterways | Self::Detailed => crate::water::basemap::CREDIT,
            Self::Terrain => "Terrain: Mapzen | USGS SRTM/GMTED | NOAA ETOPO1 | Labels © Esri",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum MapTransition {
    #[default]
    Dissolve,
    InkBleed,
}

impl MapTransition {
    fn is_dissolve(&self) -> bool {
        *self == Self::Dissolve
    }
}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Debug)]
pub struct CameraStop {
    pub t: f32,
    /// seconds parked after t
    pub hold: f32,
    /// easing into this stop
    pub ease: Ease,
    pub cam: Camera,
    /// None = inherit from the previous stop
    pub style: Option<MapStyle>,
    /// None = inherit
    pub labels: Option<bool>,
    /// 0 = normal, 1 = black; map only
    pub dim: f32,
    #[serde(default, skip_serializing_if = "MapTransition::is_dissolve")]
    pub transition: MapTransition,
    /// seconds into the leg before zoom starts moving
    pub zoom_delay: f32,
    /// None = zoom spans the whole leg
    pub zoom_dur: Option<f32>,
    /// Starting fractions of the original incoming camera and zoom curves after a trim.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) camera_phase: Option<[f32; 2]>,
}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Debug, Default)]
pub enum MotionBlur {
    #[default]
    Off,
    Light,
    Moderate,
    Strong,
}

impl MotionBlur {
    pub fn samples(&self) -> u32 {
        match self {
            Self::Off => 1,
            Self::Light => 4,
            Self::Moderate => 8,
            Self::Strong => 16,
        }
    }
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
pub enum IconKind {
    Plane,
    Car,
    Motorbike,
    Bus,
    Metro,
    Ship,
    Train,
    Walk,
    Text {
        text: String,
    },
    /// PNG, at most 128 px, re-encoded on import
    Custom {
        png_base64: String,
    },
    /// an icon from the icon library (`amenities` key); single-colour ones take the line colour
    Library {
        key: String,
    },
}

impl IconKind {
    pub fn glyph(&self) -> Option<&'static str> {
        Some(match self {
            // Phosphor icons (bundled in theme::fonts, so export draws the same)
            Self::Plane => "\u{E002}",     // airplane
            Self::Car => "\u{E8CC}",       // car-profile
            Self::Motorbike => "\u{E80A}", // motorcycle
            Self::Bus => "\u{E106}",       // bus
            Self::Metro => "\u{E498}",     // subway
            Self::Ship => "\u{E786}",      // boat
            Self::Train => "\u{E496}",     // train
            Self::Walk => "\u{E73A}",      // person-simple-walk
            Self::Text { .. } | Self::Custom { .. } | Self::Library { .. } => return None,
        })
    }
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
pub struct RouteIcon {
    pub kind: IconKind,
    /// px at 1080p, default 28
    pub size: f32,
    /// follow heading; true for vehicles, false for Walk, Text and Custom
    pub rotate: bool,
    #[serde(default)]
    pub place: HeadPlace,
    /// seconds after the line starts (or finishes, with `after_line`) before the head fades in
    #[serde(default)]
    pub delay: f32,
    #[serde(default)]
    pub after_line: bool,
    /// extra turn in degrees, clockwise, on top of the path heading and the art's detected
    /// direction (see `head_facing`)
    #[serde(default)]
    pub angle: f32,
    /// library and custom heads: mirror the picture left-right
    #[serde(default)]
    pub flip: bool,
}

/// Which ends of a line an end decoration sits on.
#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Debug, Default)]
pub enum Ends {
    #[default]
    Both,
    Start,
    End,
}

impl Ends {
    pub fn start(self) -> bool {
        self != Self::End
    }
    pub fn end(self) -> bool {
        self != Self::Start
    }
}

/// Where the route head sits relative to the line's drawing tip.
#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Debug, Default)]
pub enum HeadPlace {
    #[default]
    OnLine,
    /// just past the tip, leading the line
    Ahead,
    /// beside the line on its screen-upper side
    Above,
    Below,
}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Debug)]
pub enum RouteFx {
    DrawOn,
    /// full line, dashes move along it
    Flow,
    FadeIn,
}

/// Shape drawn at a line end.
#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Debug, Default)]
pub enum CapShape {
    #[default]
    None,
    Arrow,
    OpenArrow,
    Triangle,
    Square,
    Circle,
    Diamond,
    Bar,
    /// the uploaded image in `LineCap::png_base64`, pointing right = along the line
    Custom,
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Debug, Default)]
#[serde(default)]
pub struct LineCap {
    pub shape: CapShape,
    pub png_base64: String,
    /// custom image painted in the line colour instead of its own colours
    pub tint: bool,
}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Debug)]
pub enum RouteExit {
    None,
    Fade,
    /// pulls back to the start
    Erase,
    /// runs on to the end and disappears
    Retract,
    FlashOut,
}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Debug)]
pub enum Placement {
    Flat,
    Lifted,
    Only,
}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Debug)]
pub enum RegionFx {
    DrawBorder,
    Blink,
    FadeIn,
    FillFromCentre,
    RippleOut,
    NeonOutline,
    Aura,
    MovingHatch,
    /// walls grow up out of the map
    Extrude,
    /// solid raised block
    Block,
    RisingMotes,
    BurningEdge,
    Sparks,
    /// name and size on a card above the area
    DataCard,
    LightSweep,
    /// raised block with the area's photo on top
    ImageBlock,
}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Debug)]
pub enum ExitFx {
    None,
    Fade,
    Erase,
    ZoomOut,
    FlashOut,
    BreakApart,
    ParticleScatter,
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
pub struct PolygonPart {
    pub points: Vec<LonLat>,
    #[serde(default)]
    pub holes: Vec<Vec<LonLat>>,
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
pub struct Region {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rain: Option<Box<crate::rain::Rain>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lightning: Option<Box<crate::lightning::Lightning>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clouds: Option<Box<crate::clouds::Clouds>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tornado: Option<Box<crate::tornado::Tornado>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fire: Option<Box<crate::fire::Fire>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ocean: Option<Box<crate::water::ocean::Ocean>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub river: Option<Box<crate::water::river::River>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface: Option<std::sync::Arc<crate::model_attachment::region::Patch>>,
    pub name: String,
    pub points: Vec<LonLat>,
    /// None uses map coordinates; footage regions use canonical plane or normalized frame coordinates.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub footage: Option<crate::footage_region::Space>,
    #[serde(default = "yes")]
    pub clip_footage: bool,
    #[serde(default)]
    pub footage_feather: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) footage_photo: Option<crate::region_photo::Placement>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) footage_photo_patch: Option<std::sync::Arc<crate::region_photo::Patch>>,
    /// Frozen clip cells in normalized frame coordinates; None is a legacy full-frame clip.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub footage_bounds: Option<Vec<Vec<LonLat>>>,
    /// Frozen camera cuts, indexed by ring and outgoing edge.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub footage_cut_edges: Option<Vec<Vec<bool>>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub vertex_keys: Vec<crate::footage_keys::Key>,
    #[serde(default)]
    pub holes: Vec<Vec<LonLat>>,
    #[serde(default)]
    pub parts: Vec<PolygonPart>,
    pub placement: Placement,
    pub text: String,
    /// alpha is the fill opacity
    pub fill: [u8; 4],
    pub border: [u8; 4],
    pub border_width: f32,
    pub dashed: bool,
    pub effect: RegionFx,
    #[serde(default)]
    pub fill_clipped: bool,
    #[serde(default)]
    pub controls: Box<crate::region_controls::RegionControls>,
    #[serde(default)]
    pub card: Box<crate::region_card::RegionCard>,
    pub effect_dur: f32,
    pub exit: ExitFx,
    pub exit_dur: f32,
    pub neon: bool,
    pub border_glow: bool,
    pub start: f32,
    pub end: f32,
    /// Pen-tool curve handles, one per point (empty = straight sides); see `geo::smooth_closed`.
    #[serde(default)]
    pub curve: Vec<LonLat>,
    #[serde(default)]
    pub text_style: TextStyle,
    #[serde(default = "region_text_size")]
    pub text_size: f32,
    #[serde(
        default,
        skip_serializing_if = "crate::region_label::Style::is_default"
    )]
    pub(crate) label_style: crate::region_label::Style,
    /// photo shown inside the area, base64 PNG (empty = none)
    #[serde(default)]
    pub image: std::sync::Arc<str>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) photo_card: Option<crate::region_media::Layout>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) video_card: Option<Box<crate::region_media::Card>>,
    /// drawn above overlay images (on) or under them
    #[serde(default = "yes")]
    pub float: bool,
    /// neon glow colour; None = the border colour
    #[serde(default)]
    pub neon_color: Option<[u8; 4]>,
    #[serde(default = "one")]
    pub neon_brightness: f32,
    /// colour of the glow running along the border; None = a lighter border colour
    #[serde(default)]
    pub glow_color: Option<[u8; 4]>,
}

impl Region {
    pub(crate) fn card_timing(&self) -> Option<&crate::region_card::Timing> {
        self.card
            .timing
            .as_ref()
            .filter(|_| self.effect == RegionFx::DataCard)
    }

    pub fn weather_kind(&self) -> Option<crate::weather::Kind> {
        if self.rain.is_some() {
            Some(crate::weather::Kind::Rain)
        } else if self.lightning.is_some() {
            Some(crate::weather::Kind::Lightning)
        } else if self.clouds.is_some() {
            Some(crate::weather::Kind::Clouds)
        } else if self.tornado.is_some() {
            Some(crate::weather::Kind::Tornado)
        } else if self.fire.is_some() {
            Some(crate::weather::Kind::Fire)
        } else if self.ocean.is_some() {
            Some(crate::weather::Kind::Ocean)
        } else if self.river.is_some() {
            Some(crate::weather::Kind::River)
        } else {
            None
        }
    }
    pub fn weather_handles(&self) -> Option<bool> {
        self.rain
            .as_ref()
            .map(|r| r.handles)
            .or_else(|| self.lightning.as_ref().map(|l| l.handles))
            .or_else(|| self.clouds.as_ref().map(|c| c.handles))
            .or_else(|| self.tornado.as_ref().map(|s| s.handles))
            .or_else(|| self.fire.as_ref().map(|s| s.handles))
            .or_else(|| self.ocean.as_ref().map(|s| s.handles))
            .or_else(|| self.river.as_ref().map(|s| s.handles))
    }

    pub fn polygons(&self) -> impl Iterator<Item = (&[LonLat], &[Vec<LonLat>])> {
        std::iter::once((self.points.as_slice(), self.holes.as_slice())).chain(
            self.parts
                .iter()
                .map(|part| (part.points.as_slice(), part.holes.as_slice())),
        )
    }
    pub fn ring(&self, index: usize) -> Option<&Vec<LonLat>> {
        std::iter::once(&self.points)
            .chain(self.holes.iter())
            .chain(
                self.parts
                    .iter()
                    .flat_map(|part| std::iter::once(&part.points).chain(part.holes.iter())),
            )
            .nth(index)
    }
    pub fn ring_mut(&mut self, index: usize) -> Option<&mut Vec<LonLat>> {
        std::iter::once(&mut self.points)
            .chain(self.holes.iter_mut())
            .chain(
                self.parts.iter_mut().flat_map(|part| {
                    std::iter::once(&mut part.points).chain(part.holes.iter_mut())
                }),
            )
            .nth(index)
    }
    pub fn ring_names(&self) -> Vec<String> {
        let mut names = vec!["Main outline".into()];
        names.extend((0..self.holes.len()).map(|i| format!("Main hole {}", i + 1)));
        for (i, part) in self.parts.iter().enumerate() {
            names.push(format!("Island {} outline", i + 1));
            names.extend((0..part.holes.len()).map(|j| format!("Island {} hole {}", i + 1, j + 1)));
        }
        names
    }
    pub fn all_points(&self) -> Vec<LonLat> {
        self.polygons()
            .flat_map(|(outer, _)| outer.iter().copied())
            .collect()
    }

    pub fn new(name: String, points: Vec<LonLat>) -> Region {
        Region {
            surface: None,
            rain: None,
            lightning: None,
            clouds: None,
            tornado: None,
            fire: None,
            ocean: None,
            river: None,
            name,
            points,
            footage: None,
            clip_footage: true,
            footage_feather: 0.0,
            footage_photo: None,
            footage_photo_patch: None,
            footage_bounds: None,
            footage_cut_edges: None,
            vertex_keys: vec![],
            holes: vec![],
            parts: vec![],
            placement: Placement::Flat,
            text: String::new(),
            fill: [0xf5, 0xb9, 0x42, 71], // 0.28 opacity
            border: [0xf5, 0xb9, 0x42, 255],
            border_width: 3.0,
            dashed: false,
            effect: RegionFx::DrawBorder,
            fill_clipped: true,
            controls: Default::default(),
            card: Default::default(),
            effect_dur: 1.2,
            exit: ExitFx::Erase,
            exit_dur: 0.8,
            neon: false,
            border_glow: false,
            start: 0.0,
            end: 5.0,
            curve: vec![],
            text_style: TextStyle::default(),
            text_size: region_text_size(),
            label_style: Default::default(),
            image: Default::default(),
            photo_card: None,
            video_card: None,
            float: true,
            neon_color: None,
            neon_brightness: 1.0,
            glow_color: None,
        }
    }
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
#[serde(tag = "kind")]
pub enum Layer {
    Template {
        content: Box<crate::templates::Scene>,
        pos: [f32; 2],
        start: f32,
        end: f32,
    },
    Model(crate::model3d::Layer),
    Route {
        points: Vec<LonLat>,
        #[serde(default)]
        screen: Option<Vec<LonLat>>,
        #[serde(default = "one")]
        scale: f32,
        #[serde(default)]
        rotation: f32,
        /// densify as great circle
        flight: bool,
        icon: Option<RouteIcon>,
        color: [u8; 4],
        width: f32,
        dashed: bool,
        effect: RouteFx,
        effect_dur: f32,
        exit: RouteExit,
        exit_dur: f32,
        /// colour, brightness 0..1
        glow: Option<([u8; 4], f32)>,
        start: f32,
        end: f32,
        /// Pen-tool curve handles, one per point, as lon/lat offsets from it (empty = straight lines).
        /// The handle points forward along the line; the backward handle mirrors it.
        #[serde(default)]
        curve: Vec<LonLat>,
        #[serde(default)]
        start_cap: LineCap,
        #[serde(default)]
        end_cap: LineCap,
        /// cap length as a multiple of the line width
        #[serde(default = "cap_size")]
        cap_size: f32,
        /// drawn as a plain line, highway, railway, footpath or pipeline
        #[serde(default)]
        line: LineKind,
    },
    /// `icon` is a glyph or a built-in asset key (empty = plain dot); `custom` is an uploaded image as base64 PNG
    /// and wins over `icon`; `size` is px at 1080p.
    Marker {
        pos: LonLat,
        #[serde(default)]
        screen_anchor: Option<[f32; 2]>,
        #[serde(default = "one")]
        scale: f32,
        #[serde(default)]
        rotation: f32,
        label: String,
        color: [u8; 4],
        appear: f32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        end: Option<f32>,
        #[serde(default)]
        fade_out: f32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        exit: Option<MarkerExit>,
        #[serde(default)]
        icon: String,
        #[serde(default)]
        custom: String,
        #[serde(default = "marker_size")]
        size: f32,
        #[serde(
            default,
            skip_serializing_if = "crate::marker_badge::Style::is_default"
        )]
        badge: crate::marker_badge::Style,
        /// 0..1, for the dot, badge or image
        #[serde(default = "one")]
        opacity: f32,
        /// px at 1080p; 0 = no border
        #[serde(default = "two")]
        border: f32,
        /// alpha is the border opacity
        #[serde(default = "white")]
        border_color: [u8; 4],
        #[serde(default)]
        border_style: LineStyle,
        #[serde(default)]
        anim: MarkerAnim,
        /// lies on the ground: tilts, turns and foreshortens with a 3D view, like an overlay image
        #[serde(default)]
        flat: bool,
        #[serde(default)]
        label_style: TextStyle,
        #[serde(default = "label_size")]
        label_size: f32,
    },
    /// Text box. `pos` is its position as a share of the frame, or `anchor` pins that position to the map.
    /// The position is the center by default and the top left for canvas-authored text boxes.
    /// `width` is a share of the frame; zero disables wrapping. Fonts and colors use the editor style.
    Title {
        text: String,
        pos: [f32; 2],
        #[serde(default)]
        anchor: Option<LonLat>,
        /// For canvas-authored text, position denotes the top left of the text area.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        origin_top_left: bool,
        size: f32,
        #[serde(default)]
        rotation: f32,
        start: f32,
        end: f32,
        #[serde(default)]
        width: f32,
        #[serde(default)]
        font: String,
        #[serde(default = "white")]
        color: [u8; 4],
        #[serde(default)]
        outline: f32,
        #[serde(default = "black")]
        outline_color: [u8; 4],
        #[serde(default)]
        background: [u8; 4],
        #[serde(default)]
        align: TextAlign,
        #[serde(default)]
        anim: TextAnim,
        /// weight, italic and spacing (the font and alignment are the fields above)
        #[serde(default)]
        text_style: TextStyle,
        #[serde(default, skip_serializing_if = "TextCase::is_as_typed")]
        case: TextCase,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        count: Option<CountUp>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        warp: Option<crate::warp::Warp>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        gradient: Option<crate::text_fill::Gradient>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        lighting: Option<crate::text_lighting::Lighting>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        map_text: Option<crate::map_text::Placement>,
    },
    Region(Region),
    /// Photo card that pops up above a map point. `png_base64` empty = placeholder; `width` is px at 1080p.
    /// `pin` is a glyph from POPUP_PINS; `collapsed` shows only the pin.
    Popup {
        pos: LonLat,
        png_base64: std::sync::Arc<str>,
        title: String,
        caption: String,
        width: f32,
        start: f32,
        end: f32,
        #[serde(default = "default_pin")]
        pin: String,
        #[serde(default)]
        collapsed: bool,
        #[serde(default)]
        anim: PopAnim,
        #[serde(default)]
        theme: CardTheme,
        /// card grows and shrinks with the map zoom, relative to `ref_zoom`
        #[serde(default)]
        zoom_scale: bool,
        #[serde(default)]
        ref_zoom: f64,
        #[serde(default)]
        text_style: TextStyle,
        /// title size, px at 1080p (the caption is 70 % of it)
        #[serde(default = "popup_text_size")]
        text_size: f32,
    },
    /// Label box tied to a map point by a leader line. `offset` is the box centre from the point, px at 1080p.
    Callout {
        pos: LonLat,
        #[serde(default)]
        screen_anchor: Option<[f32; 2]>,
        #[serde(default = "one")]
        scale: f32,
        #[serde(default)]
        rotation: f32,
        offset: [f32; 2],
        title: String,
        text: String,
        style: CalloutStyle,
        anim: CalloutAnim,
        /// box fill; alpha is its opacity
        fill: [u8; 4],
        text_color: [u8; 4],
        /// leader line, point and border
        accent: [u8; 4],
        /// border width, px at 1080p
        border: f32,
        /// Optional fixed box width in 1080p pixels.
        #[serde(default, alias = "sign_width", skip_serializing_if = "Option::is_none")]
        box_width: Option<f32>,
        /// Optional third line for basic boxes.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        box_detail: String,
        #[serde(default, skip_serializing_if = "crate::callout::PointerSide::is_auto")]
        pointer_side: crate::callout::PointerSide,
        /// title size, px at 1080p
        size: f32,
        start: f32,
        end: f32,
        #[serde(default)]
        text_style: TextStyle,
        /// tag, badge, number or price (styles that show one); `|` splits it into several chips
        #[serde(default)]
        chip: String,
        /// base64 PNG for the photo styles; empty = placeholder
        #[serde(default)]
        photo: std::sync::Arc<str>,
        /// Phosphor glyph for the icon styles
        #[serde(default)]
        icon: String,
        #[serde(default = "white")]
        accent2: [u8; 4],
        #[serde(default)]
        leader: Leader,
        #[serde(default)]
        dot: Dot,
        /// looping effect after the entrance (sparkle, radar, running border …)
        #[serde(default = "yes")]
        loop_fx: bool,
        #[serde(default = "one")]
        speed: f32,
    },
    /// Chart on the frame: `pos` is its centre and `size` its width and height, as shares of the frame.
    /// Styled promo text from a preset: `text` holds the lines (newline or `|`), the first is the main one.
    /// `pos` is the centre as a share of the frame, or `anchor` pins it to the map; `size` is the main line's
    /// px at 1080p, `rotation` degrees clockwise, `curve` bends the layout upward or downward.
    TextFx {
        style: TextFxStyle,
        text: String,
        pos: [f32; 2],
        #[serde(default)]
        anchor: Option<LonLat>,
        size: f32,
        rotation: f32,
        curve: f32,
        #[serde(default)]
        full_curve: bool,
        case: TextCase,
        color: [u8; 4],
        accent: [u8; 4],
        shadow: [u8; 4],
        text_style: TextStyle,
        /// 1 = the preset's own timing, higher = slower
        speed: f32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        warp: Option<crate::warp::Warp>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        gradient: Option<crate::text_fill::Gradient>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        lighting: Option<crate::text_lighting::Lighting>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        map_text: Option<crate::map_text::Placement>,
        /// counts the main line up from a number to another
        count: Option<CountUp>,
        start: f32,
        end: f32,
    },
    /// Arrow from `from` to `to`, bent sideways by `curve` (share of its length, -1..1). `width` and the
    /// shadow offset are px at 1080p; `head` scales the arrowhead.
    Arrow {
        from: LonLat,
        #[serde(default)]
        screen: Option<[[f32; 2]; 2]>,
        #[serde(default = "one")]
        scale: f32,
        #[serde(default)]
        rotation: f32,
        to: LonLat,
        style: ArrowStyle,
        color: [u8; 4],
        width: f32,
        head: f32,
        curve: f32,
        effect: ArrowFx,
        effect_dur: f32,
        /// Taper style: width at the tip as a share of the start width
        taper: f32,
        end_circles: bool,
        ripples: bool,
        /// Stream style
        count: u32,
        spread: f32,
        speed: f32,
        /// drawn above overlay images (on) or under them
        float: bool,
        /// lifted off the map with a shadow under it
        shadow: bool,
        start: f32,
        end: f32,
        /// icon riding the tip, as on routes; replaces the Swoosh arrowhead. Not drawn on Stream.
        #[serde(default)]
        icon: Option<RouteIcon>,
        /// Taper style: which ends get the circles and the ripples (when switched on)
        #[serde(default)]
        circles_at: Ends,
        #[serde(default)]
        ripples_at: Ends,
    },
    Chart {
        pos: [f32; 2],
        size: [f32; 2],
        #[serde(default = "one")]
        scale: f32,
        #[serde(default)]
        rotation: f32,
        chart_type: ChartKind,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        diagram: Option<Box<crate::chart_diagram::Diagram>>,
        title: String,
        labels: Vec<String>,
        series: Vec<Series>,
        show_values: bool,
        show_legend: bool,
        show_grid: bool,
        /// panel behind the chart; alpha is its opacity
        background: [u8; 4],
        text_color: [u8; 4],
        /// label size, px at 1080p
        font: f32,
        /// column picked out by Highlight columns
        highlight: usize,
        anim: ChartAnim,
        start: f32,
        end: f32,
        #[serde(default)]
        text_style: TextStyle,
        /// shown before and after every number
        #[serde(default)]
        prefix: String,
        #[serde(default)]
        suffix: String,
        /// 12345 instead of 12.3k
        #[serde(default)]
        full_numbers: bool,
        /// Highlight bars: the picked value large under the title, with a label chip
        #[serde(default)]
        headline: bool,
        /// Highlight bars: the highlight steps across every bar in turn
        #[serde(default)]
        sweep: bool,
        /// two pill buttons at the top right (the right one in the accent colour); None = hidden
        #[serde(default)]
        buttons: Option<(String, String)>,
    },
    /// Image laid flat on the map (an old map, a plan, a photo). `width_km` across, height from `aspect`
    /// (height / width), `rotation` in degrees clockwise, `opacity` 0..1.
    Overlay {
        #[serde(default)]
        media: Box<crate::media::MediaStyle>,
        name: String,
        center: LonLat,
        png_base64: std::sync::Arc<str>,
        aspect: f32,
        width_km: f32,
        rotation: f32,
        opacity: f32,
        anim: OverlayAnim,
        start: f32,
        end: f32,
    },
}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Debug, Default)]
pub enum CalloutStyle {
    /// rounded box with a straight leader line
    #[default]
    Box,
    /// speech bubble whose tail points at the place
    Bubble,
    /// fully rounded ends
    Pill,
    /// text over a line that runs from the place
    Underline,
    /// box with a coloured side strip
    Tag,
    /// text only, with a thin line
    Minimal,
    // lower thirds
    LtChipRule,
    LtDarkWide,
    LtCutCorner,
    LtEndBlock,
    LtTwoChips,
    LtSquare,
    LtTwoLines,
    LtBadge,
    LtBars,
    // gold-framed photos with a glowing leader
    GfBelow,
    GfAbove,
    GfBadge,
    GfFlip,
    GfSide,
    GfWide,
    // frosted glass
    GlPill,
    GlSearch,
    GlCard,
    GlBubble,
    GlPillLine,
    GlCardLine,
    // description cards
    CdPortrait,
    CdRound,
    CdSideTab,
    CdPhotoTop,
    CdGradient,
    CdOutlined,
    // photo callouts
    PhRoundLabel,
    PhSquareTitle,
    PhRoundTag,
    PhSquareFrame,
    PhRoundArc,
    PhHexPrice,
    PhRoundLight,
    PhRoundSide,
    PhHexLabel,
    PhBigPrice,
    PhTech,
    PhGold,
    PhFrosted,
    PhIconCorner,
    PhRadar,
    PhSparks,
    PhGem,
    PhSquares,
    PhHexLock,
    // diagonal leader
    DgUnderline,
    DgOutline,
    DgSolid,
    DgPill,
    DgLineLabel,
    DgPlate,
    DgHex,
    DgDiamond,
    DgCircle,
    DgArrow,
    // real estate
    ReSpec,
    ReAgent,
    ReBadge,
    ReHouse,
    ReBrackets,
    ReBar,
    ReGold,
    RePrice,
    ReLogo,
    ReRules,
    /// icon tile plus a handle or contact bar
    Social,
    // place captions with a pin
    PlBand,
    PlCard,
    PlDashed,
    PlStacked,
    PlDrop,
    PlRadar,
    PlOpen,
    PlBrackets,
    SaleSign,
    PlaceLabel,
    HairlineLabel,
    IntroLogo,
    LeaderLabel,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CalloutGroup {
    Basic,
    LowerThird,
    GoldFrame,
    Glass,
    Card,
    Photo,
    Diagonal,
    RealEstate,
    Social,
    Place,
    Signage,
}

impl CalloutGroup {
    pub const ALL: [CalloutGroup; 11] = [
        Self::Basic,
        Self::LowerThird,
        Self::GoldFrame,
        Self::Glass,
        Self::Card,
        Self::Photo,
        Self::Diagonal,
        Self::RealEstate,
        Self::Social,
        Self::Place,
        Self::Signage,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Basic => "Basic labels",
            Self::LowerThird => "Lower thirds",
            Self::GoldFrame => "Gold frame photos",
            Self::Glass => "Frosted glass",
            Self::Card => "Description cards",
            Self::Photo => "Photo callouts",
            Self::Diagonal => "Diagonal leader",
            Self::RealEstate => "Real estate",
            Self::Social => "Social and contact",
            Self::Place => "Place captions",
            Self::Signage => "Signs and labels",
        }
    }
}

/// Which settings a style shows.
#[derive(Clone, Copy, Default)]
pub struct Uses {
    pub body: bool,
    pub chip: bool,
    pub photo: bool,
    pub icon: bool,
}

impl CalloutStyle {
    pub fn group(self) -> CalloutGroup {
        use CalloutStyle::*;
        match self {
            Box | Bubble | Pill | Underline | Tag | Minimal => CalloutGroup::Basic,
            LtChipRule | LtDarkWide | LtCutCorner | LtEndBlock | LtTwoChips | LtSquare
            | LtTwoLines | LtBadge | LtBars => CalloutGroup::LowerThird,
            GfBelow | GfAbove | GfBadge | GfFlip | GfSide | GfWide => CalloutGroup::GoldFrame,
            GlPill | GlSearch | GlCard | GlBubble | GlPillLine | GlCardLine => CalloutGroup::Glass,
            CdPortrait | CdRound | CdSideTab | CdPhotoTop | CdGradient | CdOutlined => {
                CalloutGroup::Card
            }
            PhRoundLabel | PhSquareTitle | PhRoundTag | PhSquareFrame | PhRoundArc | PhHexPrice
            | PhRoundLight | PhRoundSide | PhHexLabel | PhBigPrice | PhTech | PhGold
            | PhFrosted | PhIconCorner | PhRadar | PhSparks | PhGem | PhSquares | PhHexLock => {
                CalloutGroup::Photo
            }
            DgUnderline | DgOutline | DgSolid | DgPill | DgLineLabel | DgPlate | DgHex
            | DgDiamond | DgCircle | DgArrow => CalloutGroup::Diagonal,
            ReSpec | ReAgent | ReBadge | ReHouse | ReBrackets | ReBar | ReGold | RePrice
            | ReLogo | ReRules => CalloutGroup::RealEstate,
            Social => CalloutGroup::Social,
            PlBand | PlCard | PlDashed | PlStacked | PlDrop | PlRadar | PlOpen | PlBrackets => {
                CalloutGroup::Place
            }
            SaleSign | PlaceLabel | HairlineLabel | IntroLogo | LeaderLabel => {
                CalloutGroup::Signage
            }
        }
    }

    pub fn uses(self) -> Uses {
        use CalloutStyle::*;
        let g = self.group();
        Uses {
            body: !matches!(
                self,
                GlPill
                    | GlSearch
                    | GlBubble
                    | GlPillLine
                    | DgSolid
                    | DgPill
                    | DgLineLabel
                    | DgArrow
                    | Social
                    | PlBand
                    | PhSquareTitle
                    | PhHexLabel
                    | PhRoundLabel
            ),
            chip: matches!(g, CalloutGroup::LowerThird | CalloutGroup::Signage)
                || matches!(
                    self,
                    CdSideTab
                        | CdPhotoTop
                        | PhHexPrice
                        | PhBigPrice
                        | DgHex
                        | DgDiamond
                        | DgCircle
                        | RePrice
                        | ReSpec
                ),
            photo: matches!(g, CalloutGroup::GoldFrame | CalloutGroup::Photo)
                || matches!(
                    self,
                    CdPortrait | CdRound | CdSideTab | CdPhotoTop | IntroLogo
                ),
            icon: matches!(g, CalloutGroup::RealEstate | CalloutGroup::Social)
                || matches!(self, GfBadge | GfWide | GlSearch | PhIconCorner | IntroLogo),
        }
    }
}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Debug, Default)]
pub enum CalloutAnim {
    None,
    Fade,
    #[default]
    Pop,
    /// the line draws out from the place, then the box appears
    Draw,
    /// slides in from the place
    Slide,
    /// revealed left to right
    Wipe,
    /// opens out from its middle both ways
    Open,
    /// falls in from above and bounces
    Drop,
    /// rises from below while fading in
    Rise,
}

/// How the line from the place reaches the callout.
#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Debug, Default)]
pub enum Leader {
    #[default]
    Straight,
    /// up or down first, then across
    Elbow,
    /// 45° away from the place, then across
    Diagonal,
    None,
}

/// Mark on the place itself.
#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Debug, Default)]
pub enum Dot {
    #[default]
    Circle,
    Ring,
    Diamond,
    None,
}

/// A callout look for the picker: style, sample texts, colours, entrance, leader and where the box sits.
pub struct CalloutPreset {
    pub style: CalloutStyle,
    pub name: &'static str,
    /// extra words the picker search matches
    pub tags: &'static str,
    pub title: &'static str,
    pub text: &'static str,
    pub chip: &'static str,
    pub icon: &'static str,
    pub fill: [u8; 4],
    pub text_color: [u8; 4],
    pub accent: [u8; 4],
    pub accent2: [u8; 4],
    pub anim: CalloutAnim,
    pub leader: Leader,
    pub dot: Dot,
    pub offset: [f32; 2],
}

const WHITE: [u8; 4] = rgb(255, 255, 255);
const INK: [u8; 4] = rgb(20, 22, 28);
const NIGHT: [u8; 4] = [16, 18, 24, 225];
const GOLD: [u8; 4] = rgb(232, 190, 92);
const SKY: [u8; 4] = rgb(91, 200, 250);
const MINT: [u8; 4] = rgb(72, 187, 140);
const RED: [u8; 4] = rgb(229, 72, 77);
const CYAN: [u8; 4] = rgb(110, 205, 230);
const GLASS: [u8; 4] = [255, 255, 255, 60];

/// Short preset constructor; `look` is (fill, text, accent, accent 2).
#[allow(clippy::too_many_arguments)]
const fn cp(
    style: CalloutStyle,
    name: &'static str,
    tags: &'static str,
    (title, text, chip, icon): (&'static str, &'static str, &'static str, &'static str),
    (fill, text_color, accent, accent2): ([u8; 4], [u8; 4], [u8; 4], [u8; 4]),
    anim: CalloutAnim,
    leader: Leader,
    dot: Dot,
    offset: [f32; 2],
) -> CalloutPreset {
    CalloutPreset {
        style,
        name,
        tags,
        title,
        text,
        chip,
        icon,
        fill,
        text_color,
        accent,
        accent2,
        anim,
        leader,
        dot,
        offset,
    }
}

use CalloutAnim as A;
use CalloutStyle as S;
use Dot as D;
use Leader as L;

const LT: [f32; 2] = [0.0, -70.0];
const UP: [f32; 2] = [0.0, -170.0];
const DIAG: [f32; 2] = [170.0, -120.0];
const SIDE: [f32; 2] = [22.0, -14.0];
const HOUSE: &str = "\u{E2C2}";
const BUILDINGS: &str = "\u{E102}";

pub const CALLOUTS: [CalloutPreset; 93] = [
    cp(
        S::Bubble,
        "White box + pointer",
        "label bubble speech",
        ("RIVER PARK", "", "", ""),
        (WHITE, INK, WHITE, WHITE),
        A::Pop,
        L::Straight,
        D::None,
        [0.0, -90.0],
    ),
    cp(
        S::Box,
        "Rounded box",
        "label simple",
        ("Callout", "", "", ""),
        ([0x18, 0x18, 0x1b, 230], WHITE, rgb(245, 185, 66), WHITE),
        A::Pop,
        L::Straight,
        D::Circle,
        [140.0, -110.0],
    ),
    cp(
        S::Pill,
        "Pill",
        "label round",
        ("City centre", "", "", ""),
        ([0x18, 0x18, 0x1b, 230], WHITE, SKY, WHITE),
        A::Pop,
        L::Straight,
        D::Circle,
        [140.0, -110.0],
    ),
    cp(
        S::Underline,
        "Underline",
        "label line",
        ("Old town", "", "", ""),
        ([0, 0, 0, 0], WHITE, SKY, WHITE),
        A::Draw,
        L::Straight,
        D::Circle,
        [140.0, -110.0],
    ),
    cp(
        S::Tag,
        "Side strip",
        "label tag",
        ("Harbour", "", "", ""),
        ([0x18, 0x18, 0x1b, 230], WHITE, MINT, WHITE),
        A::Pop,
        L::Straight,
        D::Circle,
        [140.0, -110.0],
    ),
    cp(
        S::Minimal,
        "Text only",
        "label minimal",
        ("North gate", "", "", ""),
        ([0, 0, 0, 0], WHITE, WHITE, WHITE),
        A::Fade,
        L::Straight,
        D::Circle,
        [140.0, -110.0],
    ),
    // lower thirds
    cp(
        S::LtChipRule,
        "Chip over name, side rule",
        "news lower third",
        ("NOW OPEN", "Show flat open daily from 8am", "CITY NEWS", ""),
        (WHITE, INK, rgb(59, 130, 246), rgb(59, 130, 246)),
        A::Wipe,
        L::None,
        D::None,
        LT,
    ),
    cp(
        S::LtDarkWide,
        "Dark bar, green chip",
        "news lower third",
        (
            "RIVERSIDE TOWNHOMES",
            "Last row of villas before the park",
            "PROPERTY",
            "",
        ),
        (NIGHT, WHITE, MINT, MINT),
        A::Wipe,
        L::None,
        D::None,
        LT,
    ),
    cp(
        S::LtCutCorner,
        "Slanted end, inline tag",
        "news lower third",
        (
            "LAND PRICES UP 12%",
            "Quarter on quarter, east district",
            "MARKET",
            "",
        ),
        (WHITE, INK, rgb(245, 158, 11), rgb(245, 158, 11)),
        A::Wipe,
        L::None,
        D::None,
        LT,
    ),
    cp(
        S::LtEndBlock,
        "Name, block at the end",
        "news lower third",
        (
            "TOWER A TOPS OUT",
            "Ahead of schedule by two months",
            "DAILY|24H",
            "",
        ),
        (WHITE, INK, RED, RED),
        A::Wipe,
        L::None,
        D::None,
        LT,
    ),
    cp(
        S::LtTwoChips,
        "Two tags, hairline frame",
        "news lower third",
        (
            "NEW RING ROAD",
            "Cuts the trip downtown to 15 minutes",
            "24|NEWS",
            "",
        ),
        (
            [12, 40, 36, 200],
            WHITE,
            rgb(52, 211, 153),
            rgb(52, 211, 153),
        ),
        A::Wipe,
        L::None,
        D::None,
        LT,
    ),
    cp(
        S::LtSquare,
        "Square block first",
        "news lower third",
        (
            "LAUNCH EVENT",
            "Saturday, show flat, from 9am",
            "24|LIVE",
            "",
        ),
        (WHITE, INK, rgb(99, 102, 241), rgb(99, 102, 241)),
        A::Wipe,
        L::None,
        D::None,
        LT,
    ),
    cp(
        S::LtTwoLines,
        "Dark panel, two lines",
        "news lower third",
        (
            "SHOW FLAT OPENS",
            "Visits daily 8am to 6pm, shuttle from the city centre",
            "24",
            "",
        ),
        (NIGHT, WHITE, rgb(249, 115, 22), rgb(249, 115, 22)),
        A::Wipe,
        L::None,
        D::None,
        LT,
    ),
    cp(
        S::LtBadge,
        "Round badge, drawn ring",
        "news lower third",
        (
            "NEW POLICY",
            "0% interest for the first 18 months",
            "24",
            "",
        ),
        ([0, 0, 0, 0], WHITE, rgb(139, 92, 246), rgb(139, 92, 246)),
        A::Fade,
        L::None,
        D::None,
        LT,
    ),
    cp(
        S::LtBars,
        "Three bars, colour block",
        "news lower third",
        (
            "HOT ON THE MARKET",
            "Units selling out across the bay",
            "CITY|24H",
            "",
        ),
        (RED, WHITE, RED, rgb(160, 30, 36)),
        A::Wipe,
        L::None,
        D::None,
        LT,
    ),
    // gold frames
    cp(
        S::GfBelow,
        "Photo, caption below",
        "gold photo luxury flare",
        ("OCEAN PARK", "1.2 km from the site", "", ""),
        (NIGHT, WHITE, GOLD, GOLD),
        A::Pop,
        L::Straight,
        D::None,
        UP,
    ),
    cp(
        S::GfAbove,
        "Name plate above photo",
        "gold photo luxury flare",
        ("INTERNATIONAL SCHOOL", "Right inside the district", "", ""),
        (NIGHT, WHITE, GOLD, GOLD),
        A::Pop,
        L::Straight,
        D::None,
        UP,
    ),
    cp(
        S::GfBadge,
        "Photo, corner badge",
        "gold photo badge flare",
        ("SHOW HOUSE", "Open for visits", "", HOUSE),
        (NIGHT, WHITE, GOLD, GOLD),
        A::Pop,
        L::Straight,
        D::None,
        UP,
    ),
    cp(
        S::GfFlip,
        "Square card, opens out",
        "gold photo flare",
        ("CLUBHOUSE", "Inside the park", "", ""),
        (NIGHT, WHITE, GOLD, GOLD),
        A::Open,
        L::Straight,
        D::None,
        UP,
    ),
    cp(
        S::GfSide,
        "Photo, label at the side",
        "gold photo flare",
        ("SHOPPING MALL", "5 minutes on foot", "", ""),
        (NIGHT, WHITE, GOLD, GOLD),
        A::Pop,
        L::Elbow,
        D::None,
        [-140.0, -120.0],
    ),
    cp(
        S::GfWide,
        "Wide photo, badge",
        "gold photo badge flare",
        ("MASTER PLAN", "Phase one", "", HOUSE),
        (NIGHT, WHITE, GOLD, GOLD),
        A::Pop,
        L::Straight,
        D::None,
        UP,
    ),
    // glass
    cp(
        S::GlPill,
        "Glass pill",
        "frosted liquid glass",
        ("Icons", "", "", ""),
        (GLASS, WHITE, WHITE, WHITE),
        A::Pop,
        L::None,
        D::None,
        [0.0, -40.0],
    ),
    cp(
        S::GlSearch,
        "Glass pill, search icon",
        "frosted liquid glass search",
        ("Icons", "", "", "\u{E30C}"),
        (GLASS, WHITE, WHITE, WHITE),
        A::Pop,
        L::None,
        D::None,
        [0.0, -40.0],
    ),
    cp(
        S::GlCard,
        "Glass card, subtitle",
        "frosted liquid glass",
        ("Icons", "500 m away", "", ""),
        (GLASS, WHITE, WHITE, SKY),
        A::Pop,
        L::None,
        D::None,
        [0.0, -60.0],
    ),
    cp(
        S::GlBubble,
        "Glass bubble",
        "frosted liquid glass circle",
        ("Park", "", "", ""),
        (GLASS, WHITE, WHITE, WHITE),
        A::Pop,
        L::None,
        D::None,
        [0.0, -60.0],
    ),
    cp(
        S::GlPillLine,
        "Glass pill, leader line",
        "frosted liquid glass",
        ("Icons", "", "", ""),
        (GLASS, WHITE, WHITE, WHITE),
        A::Draw,
        L::Straight,
        D::Ring,
        [0.0, -130.0],
    ),
    cp(
        S::GlCardLine,
        "Glass card, leader line",
        "frosted liquid glass",
        ("Lake view", "200 m walk", "", ""),
        (GLASS, WHITE, WHITE, SKY),
        A::Draw,
        L::Straight,
        D::Ring,
        [0.0, -150.0],
    ),
    // description cards
    cp(
        S::CdPortrait,
        "Portrait photo, title bar",
        "description card",
        (
            "RESIDENTS' CLUB",
            "Infinity pool, gym and a 2,000 m² garden, ready next spring.",
            "",
            "",
        ),
        (CYAN, INK, CYAN, rgb(56, 140, 200)),
        A::Pop,
        L::Diagonal,
        D::Ring,
        DIAG,
    ),
    cp(
        S::CdRound,
        "Round photo, outlined frame",
        "description card",
        (
            "INTERNATIONAL SCHOOL",
            "Full curriculum from age 3, 500 m from the gate.",
            "",
            "",
        ),
        (NIGHT, WHITE, CYAN, CYAN),
        A::Pop,
        L::Diagonal,
        D::Ring,
        DIAG,
    ),
    cp(
        S::CdSideTab,
        "Square photo, side tab",
        "description card",
        (
            "MALL",
            "Shops, cinema and food court, 5 minutes away.",
            "NEARBY",
            "",
        ),
        (CYAN, INK, CYAN, rgb(56, 140, 200)),
        A::Wipe,
        L::Diagonal,
        D::Ring,
        DIAG,
    ),
    cp(
        S::CdPhotoTop,
        "Photo on top, card below",
        "description card",
        (
            "SHOW FLAT",
            "Two bedrooms, 65 m², south-east facing, fitted kitchen.",
            "Open 8am to 6pm",
            "",
        ),
        (CYAN, INK, CYAN, rgb(56, 140, 200)),
        A::Pop,
        L::Diagonal,
        D::Ring,
        DIAG,
    ),
    cp(
        S::CdGradient,
        "Gradient card",
        "description card text",
        (
            "LOCATION",
            "30 m frontage on the main avenue, 15 minutes to downtown.",
            "",
            "",
        ),
        (CYAN, INK, CYAN, rgb(56, 140, 200)),
        A::Pop,
        L::Diagonal,
        D::Ring,
        DIAG,
    ),
    cp(
        S::CdOutlined,
        "Outlined title, body",
        "description card text",
        (
            "TRANSPORT",
            "Ring road and metro line pass the site, finished in 2027.",
            "",
            "",
        ),
        (CYAN, INK, CYAN, rgb(56, 140, 200)),
        A::Pop,
        L::Diagonal,
        D::Ring,
        DIAG,
    ),
    // photo callouts
    cp(
        S::PhRoundLabel,
        "Round photo, label",
        "photo circle",
        ("PARK", "", "", ""),
        (NIGHT, INK, MINT, WHITE),
        A::Pop,
        L::Diagonal,
        D::Ring,
        DIAG,
    ),
    cp(
        S::PhSquareTitle,
        "Square photo, title",
        "photo square",
        ("SHOW HOUSE OPENS", "", "", ""),
        (NIGHT, WHITE, WHITE, WHITE),
        A::Pop,
        L::Diagonal,
        D::Ring,
        DIAG,
    ),
    cp(
        S::PhRoundTag,
        "Round photo, tag",
        "photo circle tag",
        ("PARK", "Right in the project", "", ""),
        (NIGHT, WHITE, MINT, MINT),
        A::Pop,
        L::Diagonal,
        D::Ring,
        DIAG,
    ),
    cp(
        S::PhSquareFrame,
        "Square photo, colour frame",
        "photo square frame",
        ("EASY ACCESS", "Linked to", "", ""),
        (NIGHT, WHITE, MINT, MINT),
        A::Pop,
        L::Diagonal,
        D::Ring,
        DIAG,
    ),
    cp(
        S::PhRoundArc,
        "Round photo, colour arc",
        "photo circle arc",
        ("SCHOOL", "5 minutes on foot", "", ""),
        (NIGHT, WHITE, MINT, WHITE),
        A::Pop,
        L::Diagonal,
        D::Ring,
        DIAG,
    ),
    cp(
        S::PhHexPrice,
        "Hexagon photo, price",
        "photo hexagon price",
        ("", "Prices from", "$2.5M", ""),
        (NIGHT, WHITE, MINT, WHITE),
        A::Pop,
        L::Diagonal,
        D::Ring,
        DIAG,
    ),
    cp(
        S::PhRoundLight,
        "Round photo, light text",
        "photo circle",
        ("Infinity pool", "", "", ""),
        (NIGHT, WHITE, MINT, WHITE),
        A::Pop,
        L::Diagonal,
        D::Ring,
        [-170.0, -60.0],
    ),
    cp(
        S::PhRoundSide,
        "Round photo, side text",
        "photo circle",
        ("SUPERMARKET", "5 minutes on foot", "", ""),
        (NIGHT, WHITE, MINT, WHITE),
        A::Pop,
        L::Diagonal,
        D::Ring,
        DIAG,
    ),
    cp(
        S::PhHexLabel,
        "Hexagon photo, white label",
        "photo hexagon",
        ("CAFE", "", "", ""),
        (WHITE, INK, MINT, WHITE),
        A::Pop,
        L::Diagonal,
        D::Ring,
        DIAG,
    ),
    cp(
        S::PhBigPrice,
        "Big price, round photo",
        "photo price",
        ("Villas", "from", "$1.8M", ""),
        (NIGHT, WHITE, MINT, WHITE),
        A::Pop,
        L::Diagonal,
        D::Ring,
        DIAG,
    ),
    cp(
        S::PhTech,
        "Running light border",
        "photo frame tech",
        ("Your caption", "", "", ""),
        (NIGHT, WHITE, MINT, MINT),
        A::Pop,
        L::Straight,
        D::Ring,
        UP,
    ),
    cp(
        S::PhGold,
        "Gold frame",
        "photo frame luxury gold",
        ("Your caption", "", "", ""),
        (NIGHT, WHITE, GOLD, GOLD),
        A::Pop,
        L::Straight,
        D::Ring,
        UP,
    ),
    cp(
        S::PhFrosted,
        "Frosted frame",
        "photo frame glass",
        ("Your caption", "", "", ""),
        (GLASS, WHITE, WHITE, WHITE),
        A::Pop,
        L::Straight,
        D::Ring,
        UP,
    ),
    cp(
        S::PhIconCorner,
        "Frame, icon in the corner",
        "photo frame icon",
        ("Your caption", "", "", HOUSE),
        (NIGHT, WHITE, MINT, MINT),
        A::Pop,
        L::Straight,
        D::Ring,
        UP,
    ),
    cp(
        S::PhRadar,
        "Radar sweep, scan bar",
        "photo frame radar scan",
        ("Your caption", "", "", ""),
        (NIGHT, WHITE, MINT, MINT),
        A::Pop,
        L::Straight,
        D::Ring,
        UP,
    ),
    cp(
        S::PhSparks,
        "Rising sparks, breathing border",
        "photo frame sparks",
        ("Your caption", "", "", ""),
        (NIGHT, WHITE, MINT, MINT),
        A::Pop,
        L::Straight,
        D::Ring,
        UP,
    ),
    cp(
        S::PhGem,
        "Spinning gem, etched corners",
        "photo frame gem",
        ("Your caption", "", "", ""),
        (NIGHT, WHITE, MINT, MINT),
        A::Pop,
        L::Straight,
        D::None,
        UP,
    ),
    cp(
        S::PhSquares,
        "Growing squares, marching dashes",
        "photo frame dashes",
        ("Your caption", "", "", ""),
        (NIGHT, WHITE, MINT, MINT),
        A::Pop,
        L::Straight,
        D::None,
        UP,
    ),
    cp(
        S::PhHexLock,
        "Hex lock-on, sliding corners",
        "photo frame hexagon target",
        ("Your caption", "", "", ""),
        (NIGHT, WHITE, MINT, MINT),
        A::Pop,
        L::Straight,
        D::None,
        UP,
    ),
    // diagonal leader
    cp(
        S::DgUnderline,
        "Underlined title",
        "diagonal line",
        ("NEW PROJECT", "", "", ""),
        ([0, 0, 0, 0], WHITE, SKY, WHITE),
        A::Draw,
        L::Diagonal,
        D::Diamond,
        DIAG,
    ),
    cp(
        S::DgOutline,
        "Outline box",
        "diagonal line box",
        ("NEW PROJECT", "", "", ""),
        ([0, 0, 0, 0], WHITE, SKY, WHITE),
        A::Draw,
        L::Diagonal,
        D::Diamond,
        DIAG,
    ),
    cp(
        S::DgSolid,
        "Solid box",
        "diagonal line box",
        ("NEW PROJECT", "", "", ""),
        (SKY, INK, SKY, WHITE),
        A::Draw,
        L::Diagonal,
        D::Diamond,
        DIAG,
    ),
    cp(
        S::DgPill,
        "Solid pill",
        "diagonal line pill",
        ("NEW PROJECT", "", "", ""),
        (SKY, INK, SKY, WHITE),
        A::Draw,
        L::Diagonal,
        D::Diamond,
        DIAG,
    ),
    cp(
        S::DgLineLabel,
        "Single line, label",
        "diagonal line",
        ("NEW PROJECT", "", "", ""),
        (WHITE, INK, SKY, WHITE),
        A::Draw,
        L::Diagonal,
        D::Circle,
        DIAG,
    ),
    cp(
        S::DgPlate,
        "Big plate, description",
        "diagonal plate",
        ("NEW PROJECT", "Pool, gym, park", "", ""),
        (WHITE, INK, SKY, WHITE),
        A::Draw,
        L::Diagonal,
        D::Diamond,
        DIAG,
    ),
    cp(
        S::DgHex,
        "Hexagon, figure",
        "diagonal hexagon number",
        ("", "MIN", "5'", ""),
        ([16, 40, 60, 200], WHITE, SKY, WHITE),
        A::Draw,
        L::Diagonal,
        D::Diamond,
        [110.0, -110.0],
    ),
    cp(
        S::DgDiamond,
        "Diamond, percent",
        "diagonal diamond percent",
        ("", "OFF", "30%", ""),
        ([16, 40, 60, 200], WHITE, SKY, WHITE),
        A::Draw,
        L::Diagonal,
        D::Diamond,
        [110.0, -110.0],
    ),
    cp(
        S::DgCircle,
        "Circle, number",
        "diagonal circle number",
        ("", "MIN", "12", ""),
        ([16, 40, 60, 200], WHITE, SKY, WHITE),
        A::Draw,
        L::Diagonal,
        D::Diamond,
        [110.0, -110.0],
    ),
    cp(
        S::DgArrow,
        "Pointing arrow",
        "diagonal arrow",
        ("NEW PROJECT", "", "", ""),
        ([0, 0, 0, 0], WHITE, SKY, WHITE),
        A::Draw,
        L::Diagonal,
        D::Diamond,
        [80.0, -60.0],
    ),
    // real estate
    cp(
        S::ReSpec,
        "Property spec card",
        "real estate spec",
        (
            "FOR RENT",
            "3 bedrooms|2 bathrooms|120 m² garden",
            "VILLA",
            HOUSE,
        ),
        (NIGHT, WHITE, rgb(250, 204, 21), rgb(250, 204, 21)),
        A::Wipe,
        L::None,
        D::None,
        LT,
    ),
    cp(
        S::ReAgent,
        "Agent card",
        "real estate agent",
        ("FOR RENT", "RIVER VILLA", "", HOUSE),
        (NIGHT, WHITE, rgb(250, 204, 21), rgb(250, 204, 21)),
        A::Wipe,
        L::None,
        D::None,
        LT,
    ),
    cp(
        S::ReBadge,
        "Badge, company name",
        "real estate badge company",
        ("NORTHGATE HOMES", "Developer", "", BUILDINGS),
        (NIGHT, WHITE, rgb(250, 204, 21), rgb(250, 204, 21)),
        A::Pop,
        L::None,
        D::None,
        LT,
    ),
    cp(
        S::ReHouse,
        "Outlined box, house icon",
        "real estate house",
        ("FOR RENT", "", "", HOUSE),
        ([0, 0, 0, 0], WHITE, WHITE, WHITE),
        A::Pop,
        L::None,
        D::None,
        LT,
    ),
    cp(
        S::ReBrackets,
        "Corner brackets, logo",
        "real estate brackets logo",
        ("FOR RENT", "RIVER VILLA", "", BUILDINGS),
        ([0, 0, 0, 0], WHITE, rgb(250, 204, 21), rgb(250, 204, 21)),
        A::Pop,
        L::None,
        D::None,
        LT,
    ),
    cp(
        S::ReBar,
        "Bar with icon",
        "real estate bar",
        ("FOR RENT", "", "", HOUSE),
        (NIGHT, WHITE, rgb(250, 204, 21), rgb(250, 204, 21)),
        A::Wipe,
        L::None,
        D::None,
        LT,
    ),
    cp(
        S::ReGold,
        "Text on gold",
        "real estate gold",
        ("FOR RENT", "RIVER VILLA", "", ""),
        (rgb(250, 204, 21), INK, rgb(250, 204, 21), WHITE),
        A::Wipe,
        L::None,
        D::None,
        LT,
    ),
    cp(
        S::RePrice,
        "Price frame",
        "real estate price",
        ("FOR SALE", "", "$850K", ""),
        ([0, 0, 0, 0], WHITE, rgb(250, 204, 21), rgb(250, 204, 21)),
        A::Pop,
        L::None,
        D::None,
        LT,
    ),
    cp(
        S::ReLogo,
        "Development logo",
        "real estate logo",
        ("FOR RENT", "RIVER VILLA", "", BUILDINGS),
        ([0, 0, 0, 0], WHITE, rgb(250, 204, 21), rgb(250, 204, 21)),
        A::Rise,
        L::None,
        D::None,
        LT,
    ),
    cp(
        S::ReRules,
        "Two gold rules",
        "real estate rules",
        ("FOR RENT", "RIVER VILLA", "", ""),
        ([0, 0, 0, 0], WHITE, GOLD, GOLD),
        A::Open,
        L::None,
        D::None,
        LT,
    ),
    // social
    cp(
        S::Social,
        "YouTube",
        "social video channel",
        ("@yourchannel", "", "", "\u{E4FC}"),
        (rgb(229, 45, 39), WHITE, rgb(229, 45, 39), WHITE),
        A::Wipe,
        L::None,
        D::None,
        LT,
    ),
    cp(
        S::Social,
        "Facebook",
        "social page",
        ("River Park Homes", "", "", "\u{E226}"),
        (WHITE, INK, WHITE, rgb(24, 119, 242)),
        A::Wipe,
        L::None,
        D::None,
        LT,
    ),
    cp(
        S::Social,
        "TikTok",
        "social video",
        ("@yourhandle", "", "", "\u{EAF2}"),
        ([16, 18, 24, 235], WHITE, INK, WHITE),
        A::Wipe,
        L::None,
        D::None,
        LT,
    ),
    cp(
        S::Social,
        "Telegram",
        "social chat",
        ("@yourhandle", "", "", "\u{E5BC}"),
        ([16, 18, 24, 235], WHITE, WHITE, rgb(56, 163, 219)),
        A::Wipe,
        L::None,
        D::None,
        LT,
    ),
    cp(
        S::Social,
        "Phone number",
        "contact call hotline",
        ("+1 555 0100", "", "", "\u{E3B8}"),
        (rgb(76, 175, 80), WHITE, rgb(76, 175, 80), WHITE),
        A::Wipe,
        L::None,
        D::None,
        LT,
    ),
    cp(
        S::Social,
        "Email",
        "contact mail",
        ("hello@example.com", "", "", "\u{E218}"),
        (WHITE, INK, WHITE, rgb(219, 68, 55)),
        A::Wipe,
        L::None,
        D::None,
        LT,
    ),
    cp(
        S::Social,
        "Website",
        "contact web google search",
        ("example.com", "", "", "\u{E288}"),
        ([16, 18, 24, 235], WHITE, WHITE, rgb(219, 68, 55)),
        A::Wipe,
        L::None,
        D::None,
        LT,
    ),
    cp(
        S::Social,
        "Discord",
        "social community",
        ("@community", "", "", "\u{E61A}"),
        ([16, 18, 24, 235], WHITE, WHITE, rgb(88, 101, 242)),
        A::Wipe,
        L::None,
        D::None,
        LT,
    ),
    // place captions
    cp(
        S::PlBand,
        "Band across",
        "place caption pin",
        ("School", "", "", ""),
        (NIGHT, WHITE, rgb(139, 92, 246), WHITE),
        A::Wipe,
        L::None,
        D::None,
        SIDE,
    ),
    cp(
        S::PlCard,
        "Rounded white card",
        "place caption pin card",
        ("School", "2 minutes away", "", ""),
        (WHITE, INK, rgb(139, 92, 246), WHITE),
        A::Pop,
        L::None,
        D::None,
        SIDE,
    ),
    cp(
        S::PlDashed,
        "Dashed line to the label",
        "place caption pin dashed",
        ("School", "2 minutes away", "", ""),
        (NIGHT, WHITE, rgb(139, 92, 246), WHITE),
        A::Draw,
        L::Straight,
        D::None,
        [90.0, -70.0],
    ),
    cp(
        S::PlStacked,
        "Two stacked bands",
        "place caption pin bands",
        ("School", "2 minutes away", "", ""),
        (NIGHT, WHITE, rgb(139, 92, 246), WHITE),
        A::Wipe,
        L::None,
        D::None,
        SIDE,
    ),
    cp(
        S::PlDrop,
        "Pin drops and bounces",
        "place caption pin drop bounce",
        ("School", "2 minutes away", "", ""),
        (NIGHT, WHITE, rgb(139, 92, 246), WHITE),
        A::Fade,
        L::None,
        D::None,
        SIDE,
    ),
    cp(
        S::PlRadar,
        "Spreading radar wave",
        "place caption pin radar ripple",
        ("School", "2 minutes away", "", ""),
        (NIGHT, WHITE, rgb(139, 92, 246), WHITE),
        A::Fade,
        L::None,
        D::None,
        SIDE,
    ),
    cp(
        S::PlOpen,
        "Band opening both ways",
        "place caption pin band",
        ("School", "2 minutes away", "", ""),
        (NIGHT, WHITE, rgb(139, 92, 246), WHITE),
        A::Open,
        L::None,
        D::None,
        SIDE,
    ),
    cp(
        S::PlBrackets,
        "Card with corner brackets",
        "place caption pin brackets",
        ("School", "2 minutes away", "", ""),
        (NIGHT, WHITE, rgb(139, 92, 246), WHITE),
        A::Pop,
        L::None,
        D::None,
        SIDE,
    ),
    cp(
        S::SaleSign,
        "Property sale sign",
        "property sale listing coloured header",
        ("FOR SALE", "Riverside home", "Chiang Mai", ""),
        (WHITE, rgb(39, 35, 41), rgb(244, 196, 104), rgb(128, 63, 47)),
        A::Pop,
        L::Straight,
        D::Diamond,
        UP,
    ),
    cp(
        S::PlaceLabel,
        "Map place label",
        "place cartographic marker landmark",
        ("Yangon", "Heritage district", "Myanmar", ""),
        (NIGHT, WHITE, MINT, rgb(163, 224, 203)),
        A::Fade,
        L::Elbow,
        D::Circle,
        DIAG,
    ),
    cp(
        S::HairlineLabel,
        "Hairline label",
        "thin rule editorial leader",
        ("Old city", "Historic quarter", "Chiang Mai", ""),
        ([0, 0, 0, 0], WHITE, rgb(233, 192, 120), rgb(206, 218, 240)),
        A::Draw,
        L::Diagonal,
        D::Ring,
        DIAG,
    ),
    cp(
        S::IntroLogo,
        "Intro logo callout",
        "brand emblem header introduction",
        (
            "River journeys",
            "Along the Ayeyarwady",
            "Myanmar",
            BUILDINGS,
        ),
        (
            rgb(35, 34, 57),
            WHITE,
            rgb(179, 155, 225),
            rgb(211, 194, 250),
        ),
        A::Open,
        L::None,
        D::None,
        LT,
    ),
    cp(
        S::LeaderLabel,
        "Framed leader label",
        "connector place corner leader line",
        ("Wat Arun", "Temple by the river", "Bangkok", ""),
        (rgb(25, 47, 59), WHITE, SKY, rgb(187, 225, 247)),
        A::Draw,
        L::Diagonal,
        D::Diamond,
        DIAG,
    ),
];

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Debug, Default)]
pub enum ChartKind {
    #[default]
    Bar,
    Line,
    Donut,
    HorizontalBars,
    Area,
    Pie,
    ProgressRing,
    HighlightColumns,
    Dropline,
    GroupedBars,
    StackedBars,
    MultipleLines,
    Percent100,
    FramedColumns,
    FramedLine,
    NotchedColumns,
    TrackedBars,
    RowValueTags,
    GrowthLine,
    BadgeRails,
    Pictogram,
    Organization,
    Calendar,
}

impl ChartKind {
    pub const DIAGRAMS: [(Self, &'static str); 2] = [
        (Self::Organization, "Org chart"),
        (Self::Calendar, "Month calendar"),
    ];

    pub(crate) fn diagram_ratio(self) -> Option<f32> {
        match self {
            Self::Organization => Some(0.7),
            Self::Calendar => Some(1.12),
            _ => None,
        }
    }

    /// Basic charts, in gallery order.
    pub const BASIC: [(ChartKind, &'static str); 12] = [
        (ChartKind::HighlightColumns, "Highlight bars"),
        (ChartKind::HorizontalBars, "Horizontal bars"),
        (ChartKind::StackedBars, "Stacked bars"),
        (ChartKind::MultipleLines, "Road"),
        (ChartKind::Donut, "Pie / Donut"),
        (ChartKind::ProgressRing, "Progress ring"),
        (ChartKind::GrowthLine, "Growth line"),
        (ChartKind::Bar, "Bar chart"),
        (ChartKind::Line, "Line chart"),
        (ChartKind::Area, "Area chart"),
        (ChartKind::Pie, "Pie chart"),
        (ChartKind::GroupedBars, "Grouped bars"),
    ];
    /// Thin-line charts made to sit over footage.
    pub const OVER_FOOTAGE: [(ChartKind, &'static str); 9] = [
        (ChartKind::FramedColumns, "Framed columns"),
        (ChartKind::FramedLine, "Framed line"),
        (ChartKind::Dropline, "Dropline chart"),
        (ChartKind::NotchedColumns, "Notched columns"),
        (ChartKind::TrackedBars, "Tracked bars"),
        (ChartKind::BadgeRails, "Badge rails"),
        (ChartKind::Percent100, "100% stacked"),
        (ChartKind::RowValueTags, "Row value tags"),
        (ChartKind::Pictogram, "Pictogram people"),
    ];

    /// Whether the chart draws every series (others use the first only).
    pub fn multi(self) -> bool {
        matches!(
            self,
            ChartKind::GroupedBars
                | ChartKind::StackedBars
                | ChartKind::MultipleLines
                | ChartKind::Percent100
        )
    }
}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Debug, Default)]
pub enum TextFxStyle {
    #[default]
    Headline,
    Stamp,
    Neon,
    Gold,
    Block3D,
    Ticker,
    Pills,
    ScriptBold,
    PriceTag,
    SlideUp,
    Typewriter,
    Glitch,
    BrushedMetal,
    Marquee,
    OffsetPrint,
    Pennant,
    SplitFlap,
}

/// A Text FX look: name, search words, sample text, colours, weight and case.
pub struct TextFxPreset {
    pub style: TextFxStyle,
    pub name: &'static str,
    /// extra words the picker search matches
    pub tags: &'static str,
    pub sample: &'static str,
    pub color: [u8; 4],
    pub accent: [u8; 4],
    pub shadow: [u8; 4],
    pub weight: u16,
    pub case: TextCase,
}

const fn rgb(r: u8, g: u8, b: u8) -> [u8; 4] {
    [r, g, b, 255]
}

pub const TEXT_FX: [TextFxPreset; 17] = [
    TextFxPreset {
        style: TextFxStyle::Headline,
        name: "Headline pop",
        tags: "bold big title pop",
        sample: "GRAND OPENING|this weekend only",
        color: rgb(255, 255, 255),
        accent: rgb(245, 185, 66),
        shadow: rgb(0, 0, 0),
        weight: 900,
        case: TextCase::Upper,
    },
    TextFxPreset {
        style: TextFxStyle::Stamp,
        name: "Stamp",
        tags: "sold badge red seal",
        sample: "SOLD OUT|phase one",
        color: rgb(229, 72, 77),
        accent: rgb(229, 72, 77),
        shadow: rgb(0, 0, 0),
        weight: 900,
        case: TextCase::Upper,
    },
    TextFxPreset {
        style: TextFxStyle::Neon,
        name: "Neon sign",
        tags: "glow light night",
        sample: "OPEN NOW|late night",
        color: rgb(255, 255, 255),
        accent: rgb(240, 124, 181),
        shadow: rgb(0, 0, 0),
        weight: 700,
        case: TextCase::Upper,
    },
    TextFxPreset {
        style: TextFxStyle::Gold,
        name: "Gold luxury",
        tags: "gold premium shine elegant",
        sample: "Exclusive|limited residences",
        color: rgb(240, 200, 110),
        accent: rgb(255, 244, 200),
        shadow: rgb(60, 40, 10),
        weight: 700,
        case: TextCase::AsTyped,
    },
    TextFxPreset {
        style: TextFxStyle::Block3D,
        name: "3D block",
        tags: "3d extrude depth",
        sample: "PRIME|location",
        color: rgb(255, 255, 255),
        accent: rgb(91, 200, 250),
        shadow: rgb(24, 60, 120),
        weight: 900,
        case: TextCase::Upper,
    },
    TextFxPreset {
        style: TextFxStyle::Ticker,
        name: "Ticker band",
        tags: "band banner news strip",
        sample: "NEW LAUNCH|units from 120 m²",
        color: rgb(20, 20, 24),
        accent: rgb(245, 185, 66),
        shadow: rgb(0, 0, 0),
        weight: 800,
        case: TextCase::Upper,
    },
    TextFxPreset {
        style: TextFxStyle::Pills,
        name: "Three points",
        tags: "pills list badges features",
        sample: "Private title|Bank loan 70%|Move in now",
        color: rgb(20, 20, 24),
        accent: rgb(94, 234, 212),
        shadow: rgb(0, 0, 0),
        weight: 700,
        case: TextCase::Upper,
    },
    TextFxPreset {
        style: TextFxStyle::ScriptBold,
        name: "Script + bold",
        tags: "handwriting italic elegant",
        sample: "UPSCALE|living by the river",
        color: rgb(255, 255, 255),
        accent: rgb(245, 185, 66),
        shadow: rgb(0, 0, 0),
        weight: 900,
        case: TextCase::AsTyped,
    },
    TextFxPreset {
        style: TextFxStyle::PriceTag,
        name: "Price tag",
        tags: "number discount percent count sale",
        sample: "18%|discount",
        color: rgb(255, 255, 255),
        accent: rgb(229, 72, 77),
        shadow: rgb(0, 0, 0),
        weight: 900,
        case: TextCase::Upper,
    },
    TextFxPreset {
        style: TextFxStyle::SlideUp,
        name: "Slide up",
        tags: "lines rise underline",
        sample: "RIVERSIDE|40 m frontage|ready to build",
        color: rgb(255, 255, 255),
        accent: rgb(91, 200, 250),
        shadow: rgb(0, 0, 0),
        weight: 800,
        case: TextCase::Upper,
    },
    TextFxPreset {
        style: TextFxStyle::Typewriter,
        name: "Typewriter",
        tags: "type letters reveal",
        sample: "Coming soon|reserve your spot",
        color: rgb(255, 255, 255),
        accent: rgb(245, 185, 66),
        shadow: rgb(0, 0, 0),
        weight: 500,
        case: TextCase::AsTyped,
    },
    TextFxPreset {
        style: TextFxStyle::Glitch,
        name: "Glitch",
        tags: "rgb digital shake tech",
        sample: "LIMITED|last 5 units",
        color: rgb(255, 255, 255),
        accent: rgb(91, 200, 250),
        shadow: rgb(229, 72, 77),
        weight: 900,
        case: TextCase::Upper,
    },
    TextFxPreset {
        style: TextFxStyle::BrushedMetal,
        name: "Brushed metal",
        tags: "chrome steel silver reflective sheen",
        sample: "CITY LIGHTS|Bangkok after dark",
        color: rgb(171, 194, 203),
        accent: rgb(244, 250, 250),
        shadow: rgb(36, 57, 76),
        weight: 900,
        case: TextCase::AsTyped,
    },
    TextFxPreset {
        style: TextFxStyle::Marquee,
        name: "Marquee lights",
        tags: "theatre bulb lamp sign premiere",
        sample: "TONIGHT|Yangon film night",
        color: rgb(255, 241, 208),
        accent: rgb(255, 174, 82),
        shadow: rgb(64, 28, 45),
        weight: 800,
        case: TextCase::AsTyped,
    },
    TextFxPreset {
        style: TextFxStyle::OffsetPrint,
        name: "Offset print",
        tags: "ink print poster editorial misregistration",
        sample: "SATURDAY|Chiang Mai print market",
        color: rgb(255, 244, 215),
        accent: rgb(49, 188, 180),
        shadow: rgb(240, 88, 112),
        weight: 900,
        case: TextCase::AsTyped,
    },
    TextFxPreset {
        style: TextFxStyle::Pennant,
        name: "Pennant banner",
        tags: "flag ribbon banner event label",
        sample: "UPRIVER|Ayeyarwady river journeys",
        color: rgb(32, 31, 49),
        accent: rgb(231, 192, 94),
        shadow: rgb(161, 94, 71),
        weight: 900,
        case: TextCase::AsTyped,
    },
    TextFxPreset {
        style: TextFxStyle::SplitFlap,
        name: "Split-flap board",
        tags: "rail airport departures board digits counter",
        sample: "08:30|Next train to Ayutthaya",
        color: rgb(237, 240, 228),
        accent: rgb(110, 217, 166),
        shadow: rgb(27, 47, 57),
        weight: 800,
        case: TextCase::AsTyped,
    },
];

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Debug, Default)]
pub enum TextCase {
    #[default]
    AsTyped,
    Upper,
    Lower,
    /// First Letter Of Each Word
    Title,
}

impl TextCase {
    fn is_as_typed(&self) -> bool {
        *self == Self::AsTyped
    }

    pub fn apply(self, s: &str) -> String {
        match self {
            TextCase::AsTyped => s.to_string(),
            TextCase::Upper => s.to_uppercase(),
            TextCase::Lower => s.to_lowercase(),
            TextCase::Title => s
                .split(' ')
                .map(|w| {
                    let mut c = w.chars();
                    c.next()
                        .map(|f| {
                            f.to_uppercase()
                                .chain(c.flat_map(|x| x.to_lowercase()))
                                .collect()
                        })
                        .unwrap_or_default()
                })
                .collect::<Vec<String>>()
                .join(" "),
        }
    }
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
pub struct CountUp {
    pub from: f64,
    pub to: f64,
    /// seconds the count takes
    pub dur: f32,
    pub decimals: u32,
    pub prefix: String,
    pub suffix: String,
    pub thousands: bool,
}

impl CountUp {
    pub(crate) fn valid(&self) -> bool {
        self.from.is_finite() && self.to.is_finite() && self.dur.is_finite()
    }

    pub(crate) fn sample(&self, elapsed: f32) -> String {
        self.at(crate::anim::progress(elapsed, 0., self.dur.max(0.01)))
    }

    /// The number shown `k` (0..1) of the way through the count.
    pub fn at(&self, k: f32) -> String {
        let v = self.from + (self.to - self.from) * k.clamp(0.0, 1.0) as f64;
        let body = format!("{:.*}", self.decimals.min(4) as usize, v.abs());
        let (int, frac) = body
            .split_once('.')
            .map_or((body.as_str(), None), |(i, f)| (i, Some(f)));
        let mut grouped = String::new();
        for (i, ch) in int.chars().enumerate() {
            if self.thousands && i > 0 && (int.len() - i) % 3 == 0 {
                grouped.push(',');
            }
            grouped.push(ch);
        }
        let sign = if v < 0.0 && body.chars().any(|c| c.is_ascii_digit() && c != '0') {
            "-"
        } else {
            ""
        };
        format!(
            "{}{sign}{grouped}{}{}",
            self.prefix,
            frac.map(|f| format!(".{f}")).unwrap_or_default(),
            self.suffix
        )
    }
}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Debug, Default)]
pub enum ArrowStyle {
    /// one arrow with a head
    #[default]
    Swoosh,
    /// a stream of arrows flying A to B along different curves
    Stream,
    /// headless line thinning towards B, for flight legs
    Taper,
}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Debug, Default)]
pub enum ArrowFx {
    /// draws from A to B
    #[default]
    FlyIn,
    /// full arrow, dashes moving along it
    Flow,
    /// already there
    Static,
}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Debug, Default)]
pub enum ChartAnim {
    None,
    Fade,
    /// bars rise, lines draw, pies sweep
    #[default]
    Grow,
}

/// One row of chart data: a value per label.
#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
pub struct Series {
    pub name: String,
    pub color: [u8; 4],
    pub values: Vec<f32>,
}

/// How an overlay image appears.
#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Debug, Default)]
pub enum OverlayAnim {
    #[default]
    Fade,
    /// scales up from 60 % while fading in
    Grow,
    /// revealed left to right
    Wipe,
    Cut,
}

/// How a pop-up card appears.
#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Debug, Default)]
pub enum PopAnim {
    /// grows from the pin with a small bounce
    #[default]
    Pop,
    Fade,
    /// slides up into place
    Rise,
    /// scales up from nothing at the pin
    Grow,
}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Debug, Default)]
pub enum CardTheme {
    #[default]
    Light,
    Dark,
    /// see-through dark
    Glass,
    /// square corners, thick bottom edge
    Polaroid,
}

/// Common map icons a marker can show (Phosphor glyphs) and their names.
pub const MARKER_ICONS: [(&str, &str); 34] = [
    ("\u{E316}", "Pin"),
    ("\u{E46A}", "Star"),
    ("\u{E244}", "Flag"),
    ("\u{E2C2}", "Home"),
    ("\u{E102}", "Buildings"),
    ("\u{E0CC}", "Hotel"),
    ("\u{E262}", "Food"),
    ("\u{E1C2}", "Coffee"),
    ("\u{E7B0}", "Bar"),
    ("\u{E41E}", "Shop"),
    ("\u{E844}", "Hospital"),
    ("\u{E56E}", "First aid"),
    ("\u{E62C}", "School"),
    ("\u{E0B4}", "Bank"),
    ("\u{ECEA}", "Church"),
    ("\u{ECEE}", "Mosque"),
    ("\u{E002}", "Airport"),
    ("\u{E496}", "Train"),
    ("\u{E106}", "Bus"),
    ("\u{E112}", "Car"),
    ("\u{E786}", "Boat"),
    ("\u{E768}", "Fuel"),
    ("\u{E7AE}", "Mountain"),
    ("\u{E6DA}", "Tree"),
    ("\u{E8BA}", "Camping"),
    ("\u{E10E}", "Viewpoint"),
    ("\u{E2CE}", "Info"),
    ("\u{E4E0}", "Warning"),
    ("svg:shape-warning", "Warning triangle"),
    ("svg:shape-blob", "Blob"),
    ("svg:shape-hexagon", "Hexagon"),
    ("svg:shape-shield", "Shield"),
    ("svg:shape-rounded", "Rounded square"),
    ("svg:shape-moon", "Circle"),
];

fn marker_size() -> f32 {
    90.0
}
fn cap_size() -> f32 {
    3.0
}
fn one() -> f32 {
    1.0
}
fn two() -> f32 {
    2.0
}
fn white() -> [u8; 4] {
    [255; 4]
}
fn black() -> [u8; 4] {
    [0, 0, 0, 255]
}

/// How any text is set: installed font (empty = the app font), weight 100-900, italic, alignment, letter and
/// word spacing (px at 1080p) and line height (1 = normal). Sizes live on each element.
#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
#[serde(default)]
pub struct TextStyle {
    pub font: String,
    pub weight: u16,
    pub italic: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub underline: bool,
    pub align: TextAlign,
    pub letter: f32,
    pub word: f32,
    pub line: f32,
}

impl Default for TextStyle {
    fn default() -> Self {
        TextStyle {
            font: String::new(),
            weight: 400,
            italic: false,
            underline: false,
            align: TextAlign::Left,
            letter: 0.0,
            word: 0.0,
            line: 1.0,
        }
    }
}

impl TextStyle {
    /// Values a project file could hold that the UI can't produce are pulled back into range.
    fn clean(&mut self) {
        self.weight = self.weight.clamp(100, 900) / 100 * 100;
        let f = |v: f32, lo: f32, hi: f32, d: f32| if v.is_finite() { v.clamp(lo, hi) } else { d };
        (self.letter, self.word, self.line) = (
            f(self.letter, -10.0, 60.0, 0.0),
            f(self.word, -10.0, 120.0, 0.0),
            f(self.line, 0.5, 3.0, 1.0),
        );
    }
}

fn yes() -> bool {
    true
}

/// Furthest a playhead, keyframe or clip may go: unlimited while the length follows the content.
pub fn reach(p: &Project) -> f32 {
    if p.auto_duration {
        f32::INFINITY
    } else {
        p.duration
    }
}

/// Where the project's content ends: the latest layer end (markers count from when they appear), audio
/// end or camera stop. None when there is nothing yet.
pub fn content_end(p: &Project) -> Option<f32> {
    let layers = p.layers.iter().map(|l| match l {
        Layer::Marker { appear, end, .. } => end.unwrap_or(appear + 1.0),
        l => crate::timeline::span(l, f32::MAX).1,
    });
    let audio = p.audio.iter().map(|a| a.start + a.play_len());
    let stops = p.stops.iter().map(|s| s.t + s.hold);
    layers
        .chain(audio)
        .chain(stops)
        .filter(|v| v.is_finite())
        .reduce(f32::max)
        .map(|e| e.max(1.0))
}

fn label_size() -> f32 {
    22.0
}
fn popup_text_size() -> f32 {
    26.0
}
fn region_text_size() -> f32 {
    28.0
}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Debug, Default)]
pub enum TextAlign {
    Left,
    #[default]
    Center,
    Right,
}

/// How a title enters the frame or map.
#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Debug, Default)]
pub enum TextAnim {
    None,
    #[default]
    Fade,
    /// Slides up while fading in.
    Rise,
    /// Grows with a small overshoot.
    Pop,
    /// Letters appear one by one.
    Typewriter,
    /// Slides horizontally from the left.
    Slide,
    /// A rising wave reveals the glyphs from the bottom.
    WaterFill,
}

/// How a marker appears at its time.
#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Debug, Default)]
pub enum MarkerAnim {
    /// shows at once
    #[default]
    None,
    Fade,
    /// grows with a small overshoot
    Pop,
    /// falls in from above and bounces
    Drop,
    /// scales up from nothing
    Grow,
    /// rings ripple out for as long as it is shown
    Pulse,
}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Debug)]
pub enum MarkerExit {
    None,
    Fade,
    ZoomOut,
}

impl MarkerExit {
    pub(crate) fn resolve(exit: Option<Self>, duration: f32) -> Self {
        exit.unwrap_or(if duration > 0.0 {
            Self::Fade
        } else {
            Self::None
        })
    }
}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Debug, Default)]
pub enum LineStyle {
    #[default]
    Solid,
    Dashed,
    Dotted,
}

/// What a line-tool line is drawn as; every type uses the line's colour and width.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum LineKind {
    #[default]
    Normal,
    Highway,
    Railway,
    Footpath,
    Pipeline,
    Parallel,
    Bordered,
    Dotted,
}

impl LineKind {
    /// Narrowest width (px at 1080p) at which the pattern still reads.
    pub fn min_width(self) -> f32 {
        match self {
            LineKind::Normal | LineKind::Dotted => 0.0,
            LineKind::Highway | LineKind::Pipeline => 14.0,
            LineKind::Railway | LineKind::Footpath => 12.0,
            LineKind::Parallel | LineKind::Bordered => 10.0,
        }
    }
}

/// Pin glyphs a pop-up can use (Phosphor icons) and their names.
pub const POPUP_PINS: [(&str, &str); 10] = [
    ("\u{E2CA}", "Image"),
    ("\u{E316}", "Pin"),
    ("\u{E10E}", "Camera"),
    ("\u{E46A}", "Star"),
    ("\u{E2A8}", "Heart"),
    ("\u{E244}", "Flag"),
    ("\u{E2C2}", "Home"),
    ("\u{E262}", "Food"),
    ("\u{E1C2}", "Coffee"),
    ("\u{E7AE}", "Mountains"),
];

fn default_pin() -> String {
    POPUP_PINS[0].0.into()
}

impl Layer {
    pub fn new_callout_from(p: &CalloutPreset, pos: LonLat) -> Layer {
        let mut l = Layer::Callout {
            pos,
            screen_anchor: None,
            scale: 1.0,
            rotation: 0.0,
            offset: p.offset,
            title: p.title.into(),
            text: p.text.into(),
            style: p.style,
            anim: p.anim,
            fill: p.fill,
            text_color: p.text_color,
            accent: p.accent,
            border: 2.0,
            box_width: None,
            box_detail: String::new(),
            pointer_side: Default::default(),
            size: 30.0,
            start: 0.0,
            end: 5.0,
            text_style: TextStyle::default(),
            chip: p.chip.into(),
            photo: Default::default(),
            icon: p.icon.into(),
            accent2: p.accent2,
            leader: p.leader,
            dot: p.dot,
            loop_fx: true,
            speed: 1.0,
        };
        l.restyle_callout(p);
        l
    }

    /// Gives a callout a preset's look (style, colours, entrance, leader, icon) and keeps its texts and photo.
    pub fn restyle_callout(&mut self, p: &CalloutPreset) {
        if let Layer::Callout {
            style,
            anim,
            fill,
            text_color,
            accent,
            accent2,
            leader,
            dot,
            offset,
            icon,
            text_style,
            ..
        } = self
        {
            (
                *style,
                *anim,
                *fill,
                *text_color,
                *accent,
                *accent2,
                *leader,
                *dot,
                *offset,
            ) = (
                p.style,
                p.anim,
                p.fill,
                p.text_color,
                p.accent,
                p.accent2,
                p.leader,
                p.dot,
                p.offset,
            );
            if !p.icon.is_empty() {
                *icon = p.icon.into();
            }
            // the newer styles are set in a heavy weight, the basic labels keep the user's
            if p.style.group() != CalloutGroup::Basic {
                text_style.weight = text_style.weight.max(700);
            }
        }
    }

    pub fn new_text_fx(p: &TextFxPreset, pos: [f32; 2]) -> Layer {
        Layer::TextFx {
            style: p.style,
            text: p.sample.into(),
            pos,
            anchor: None,
            size: 120.0,
            rotation: 0.0,
            curve: 0.0,
            full_curve: true,
            case: p.case,
            color: p.color,
            accent: p.accent,
            shadow: p.shadow,
            text_style: TextStyle {
                weight: p.weight,
                ..TextStyle::default()
            },
            speed: 1.0,
            warp: None,
            gradient: None,
            lighting: None,
            map_text: None,
            count: None,
            start: 0.0,
            end: 5.0,
        }
    }

    pub fn new_arrow(from: LonLat, to: LonLat) -> Layer {
        Layer::Arrow {
            from,
            screen: None,
            scale: 1.0,
            rotation: 0.0,
            to,
            style: ArrowStyle::Swoosh,
            color: white(),
            width: 5.0,
            head: 1.0,
            curve: 0.0,
            effect: ArrowFx::FlyIn,
            effect_dur: 1.2,
            taper: 0.15,
            end_circles: true,
            ripples: true,
            count: 6,
            spread: 0.6,
            speed: 0.7,
            float: true,
            shadow: true,
            start: 0.0,
            end: 5.0,
            icon: None,
            circles_at: Ends::Both,
            ripples_at: Ends::Both,
        }
    }

    pub(crate) fn supports_layer_opacity(&self) -> bool {
        matches!(
            self,
            Self::Title { .. }
                | Self::TextFx { .. }
                | Self::Callout { .. }
                | Self::Chart { .. }
                | Self::Template { .. }
                | Self::Marker { .. }
                | Self::Route { .. }
                | Self::Arrow { .. }
                | Self::Popup { .. }
        ) || matches!(self, Self::Region(r) if r.surface.is_none() && r.weather_kind().is_none())
    }

    pub fn new_chart(pos: [f32; 2], size: [f32; 2]) -> Layer {
        let s = |name: &str, color: [u8; 3], values: [f32; 4]| Series {
            name: name.into(),
            color: [color[0], color[1], color[2], 255],
            values: values.to_vec(),
        };
        Layer::Chart {
            pos,
            size,
            scale: 1.0,
            rotation: 0.0,
            chart_type: ChartKind::Bar,
            diagram: None,
            title: "Chart".into(),
            labels: ["2021", "2022", "2023", "2024"].map(String::from).to_vec(),
            series: vec![
                s("Series 1", hue(6), [12.0, 19.0, 15.0, 24.0]),
                s("Series 2", hue(1), [8.0, 11.0, 17.0, 14.0]),
            ],
            show_values: true,
            show_legend: true,
            show_grid: true,
            background: [0x09, 0x09, 0x0b, 170],
            text_color: white(),
            font: 22.0,
            highlight: 3,
            anim: ChartAnim::Grow,
            start: 0.0,
            end: 6.0,
            text_style: TextStyle::default(),
            prefix: String::new(),
            suffix: String::new(),
            full_numbers: false,
            headline: true,
            sweep: false,
            buttons: None,
        }
    }

    pub fn new_title(text: String, pos: [f32; 2], width: f32) -> Layer {
        Layer::Title {
            text,
            pos,
            anchor: None,
            origin_top_left: false,
            size: 56.0,
            rotation: 0.0,
            start: 0.0,
            end: 4.0,
            width,
            font: String::new(),
            color: white(),
            outline: 0.0,
            outline_color: black(),
            background: [0; 4],
            align: TextAlign::Center,
            anim: TextAnim::Fade,
            text_style: TextStyle::default(),
            case: TextCase::AsTyped,
            count: None,
            warp: None,
            gradient: None,
            lighting: None,
            map_text: None,
        }
    }

    pub fn new_marker(pos: LonLat, label: String, color: [u8; 4], appear: f32) -> Layer {
        Layer::Marker {
            pos,
            screen_anchor: None,
            scale: 1.0,
            rotation: 0.0,
            label,
            color,
            appear,
            end: None,
            fade_out: 0.0,
            exit: None,
            icon: String::new(),
            custom: String::new(),
            size: marker_size(),
            badge: Default::default(),
            opacity: 1.0,
            border: 2.0,
            border_color: white(),
            border_style: LineStyle::Solid,
            anim: MarkerAnim::None,
            flat: false,
            label_style: TextStyle::default(),
            label_size: label_size(),
        }
    }

    pub fn new_overlay(
        center: LonLat,
        png_base64: String,
        aspect: f32,
        name: String,
        width_km: f32,
    ) -> Layer {
        Layer::Overlay {
            media: Default::default(),
            name,
            center,
            png_base64: png_base64.into(),
            aspect,
            width_km,
            rotation: 0.0,
            opacity: 0.85,
            anim: OverlayAnim::Fade,
            start: 0.0,
            end: 5.0,
        }
    }

    pub fn new_popup(pos: LonLat, png_base64: String, title: String) -> Layer {
        Layer::Popup {
            pos,
            png_base64: png_base64.into(),
            title,
            caption: String::new(),
            width: 420.0,
            start: 0.0,
            end: 4.0,
            pin: default_pin(),
            collapsed: false,
            anim: PopAnim::Pop,
            theme: CardTheme::Light,
            zoom_scale: false,
            ref_zoom: 0.0,
            text_style: TextStyle::default(),
            text_size: popup_text_size(),
        }
    }

    pub fn new_route(points: Vec<LonLat>, flight: bool) -> Layer {
        Layer::Route {
            points,
            screen: None,
            scale: 1.0,
            rotation: 0.0,
            flight,
            icon: None,
            color: [0xF0, 0x99, 0x7B, 255],
            width: 6.0,
            dashed: false,
            effect: RouteFx::DrawOn,
            effect_dur: 2.0,
            exit: RouteExit::None,
            exit_dur: 0.8,
            glow: None,
            start: 0.0,
            end: 10.0,
            curve: vec![],
            start_cap: LineCap::default(),
            end_cap: LineCap::default(),
            cap_size: cap_size(),
            line: LineKind::Normal,
        }
    }
}

/// Colour presets in the pickers, one row: twelve hues, then black, grey and white.
pub const SWATCHES: [[u8; 3]; 15] = [
    [255, 56, 60],   // red
    [255, 141, 40],  // orange
    [255, 204, 0],   // yellow
    [52, 199, 89],   // green
    [0, 200, 179],   // mint
    [0, 195, 208],   // teal
    [0, 192, 232],   // cyan
    [0, 136, 255],   // blue
    [97, 85, 245],   // indigo
    [203, 48, 224],  // purple
    [255, 45, 85],   // pink
    [172, 127, 94],  // brown
    [0, 0, 0],       // black
    [142, 142, 147], // grey
    [255, 255, 255], // white
];

/// The colourful presets (everything before black, grey and white), for series, slices and imports.
pub const HUES: usize = 12;

/// The `k`th colourful preset, for colouring series and imported features.
pub fn hue(k: usize) -> [u8; 3] {
    SWATCHES[k % HUES]
}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Debug)]
pub enum Aspect {
    Landscape,
    Portrait,
    Square,
}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Debug)]
pub enum Format {
    Mp4,
    WebM,
    Gif,
}

impl Format {
    pub(crate) fn extension(self) -> &'static str {
        match self {
            Self::Mp4 => "mp4",
            Self::WebM => "webm",
            Self::Gif => "gif",
        }
    }

    pub(crate) fn matches_path(self, path: &std::path::Path) -> bool {
        path.extension()
            .and_then(std::ffi::OsStr::to_str)
            .is_some_and(|extension| extension.eq_ignore_ascii_case(self.extension()))
    }
}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Debug)]
pub struct ExportSettings {
    pub aspect: Aspect,
    pub short_side: u32,
    pub fps: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) gif_fps: Option<u32>,
    pub format: Format,
}

impl Default for ExportSettings {
    fn default() -> Self {
        Self {
            aspect: Aspect::Landscape,
            short_side: 1080,
            fps: 30,
            gif_fps: None,
            format: Format::Mp4,
        }
    }
}

impl ExportSettings {
    pub(crate) const SIZES: [(u32, &'static str); 4] = [
        (720, "720p"),
        (1080, "1080p"),
        (1440, "1440p"),
        (2160, "2160p"),
    ];
    pub(crate) const RATES: [(u32, &'static str); 3] =
        [(24, "24 fps"), (30, "30 fps"), (60, "60 fps")];
    pub(crate) const GIF_SIZE: (u32, &'static str) = Self::SIZES[0];
    pub(crate) const GIF_MAX_FPS: u32 = 30;

    pub(crate) fn select_format(&mut self, format: Format) {
        if format != self.format && (format == Format::Gif || self.format == Format::Gif) {
            self.gif_fps.get_or_insert(self.fps.min(Self::GIF_MAX_FPS));
        }
        self.format = format;
    }

    /// GIF playback is capped at 30 frames per second.
    pub(crate) fn output_fps(&self) -> u32 {
        if self.format == Format::Gif {
            self.gif_fps.unwrap_or(self.fps).min(Self::GIF_MAX_FPS)
        } else {
            self.fps
        }
    }

    /// Even pixel dimensions; GIF clamps the short side to 720.
    pub fn size(&self) -> [u32; 2] {
        let s = if self.format == Format::Gif {
            self.short_side.min(Self::GIF_SIZE.0)
        } else {
            self.short_side
        };
        let long = (s * 16 / 9 + 1) & !1;
        let s = (s + 1) & !1;
        match self.aspect {
            Aspect::Landscape => [long, s],
            Aspect::Portrait => [s, long],
            Aspect::Square => [s, s],
        }
    }
}

/// Audio file on disk mixed into the MP4 export. Kept as a path: audio is too big to embed in the project.
#[derive(Clone, PartialEq, Deserialize, Debug)]
pub struct AudioClip {
    pub path: std::path::PathBuf,
    /// Portable logical reference, separate from the resolved runtime path.
    #[serde(skip)]
    pub asset_ref: Option<String>,
    /// seconds into the video where the clip starts
    pub start: f32,
    /// 1.0 = original level
    pub volume: f32,
    /// length of the file, seconds
    pub length: f32,
    #[serde(default = "default_audio_speed")]
    pub speed: f32,
    /// shown on the timeline; empty = the file name
    #[serde(default)]
    pub name: String,
    /// seconds skipped at the start of the file
    #[serde(default)]
    pub trim: f32,
    /// seconds played after the trim; 0 = to the end of the file
    #[serde(default)]
    pub used: f32,
    #[serde(default)]
    pub fade_in: f32,
    #[serde(default)]
    pub fade_out: f32,
    /// timeline audio row; several clips can share one
    #[serde(default)]
    pub track: usize,
}

impl Serialize for AudioClip {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut fields = serializer.serialize_struct("AudioClip", 11)?;
        if let Some(reference) = &self.asset_ref {
            fields.serialize_field("path", &reference.replace('\\', "/"))?;
        } else {
            fields.serialize_field("path", &self.path)?;
        }
        macro_rules! field {
            ($name:ident) => {
                fields.serialize_field(stringify!($name), &self.$name)?
            };
        }
        field!(start);
        field!(volume);
        field!(length);
        field!(speed);
        field!(name);
        field!(trim);
        field!(used);
        field!(fade_in);
        field!(fade_out);
        field!(track);
        fields.end()
    }
}

fn serialize_source_url<S: serde::Serializer>(
    value: &str,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    let public = reqwest::Url::parse(value)
        .ok()
        .filter(|url| matches!(url.scheme(), "http" | "https"))
        .map(|mut url| {
            let public_osm_object = url.scheme() == "https"
                && url.host_str() == Some("www.openstreetmap.org")
                && url.port().is_none()
                && ["/relation/", "/way/"].into_iter().any(|prefix| {
                    url.path().strip_prefix(prefix).is_some_and(|id| {
                        !id.is_empty()
                            && id.bytes().all(|c| c.is_ascii_digit())
                            && id.parse::<u64>().is_ok()
                    })
                });
            let _ = url.set_username("");
            let _ = url.set_password(None);
            url.set_query(None);
            url.set_fragment(None);
            // Built-in attribution links are exact, public dataset URLs. Custom
            // service endpoints still lose their paths and credentials on save.
            let bundled_dataset = matches!(
                url.as_str(),
                crate::regional_boundaries::SOURCE
                    | crate::regional_boundaries::MYANMAR_DISTRICTS_SOURCE
                    | crate::regional_boundaries::THAILAND_DISTRICTS_SOURCE
                    | "https://www.openstreetmap.org/copyright"
                    | crate::regional_places::SOURCE
            );
            if !public_osm_object && !bundled_dataset {
                url.set_path("/");
            }
            url.to_string()
        })
        .unwrap_or_default();
    serializer.serialize_str(&public)
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Debug, Default)]
#[serde(default)]
pub struct LayerSource {
    pub provider: String,
    pub year: String,
    pub license: String,
    #[serde(serialize_with = "serialize_source_url")]
    pub url: String,
    pub attribution: String,
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Debug, Default)]
#[serde(default)]
pub struct LayerMeta {
    pub id: crate::tracking::LayerId,
    pub attachment: Option<crate::tracking::Binding>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model_attachment: Option<crate::model_attachment::Attachment>,
    /// timeline name; empty = the layer's own label
    pub name: String,
    /// Stable visual track number. The timeline row order controls compositing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timeline_track: Option<usize>,
    pub hidden: bool,
    pub locked: bool,
    pub transform: crate::keyframes::TransformTracks,
    #[serde(skip_serializing_if = "crate::media_motion::Tracks::is_empty")]
    pub(crate) media_motion: crate::media_motion::Tracks,
    #[serde(skip_serializing_if = "crate::model_motion::Motion::is_default")]
    pub model_motion: crate::model_motion::Motion,
    #[serde(skip_serializing_if = "crate::motion::Motion::is_empty")]
    pub motion: crate::motion::Motion,
    pub timing: Option<crate::timing::ClipTiming>,
    pub source: Option<LayerSource>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub amenity_animation: Option<crate::amenity_animation::Style>,
    /// Original animation span; visibility cuts do not restart its clock.
    pub animation_span: Option<[f32; 2]>,
}

impl LayerMeta {
    pub(crate) fn opacity_at(&self, time: f32) -> f32 {
        self.transform.opacity_at(time)
    }

    pub(crate) fn styled_motion(
        &self,
        layer: &Layer,
        duration: f32,
        time: f32,
    ) -> crate::motion::Sample {
        let motion = self.motion.for_layer(layer, duration, time);
        if layer.supports_layer_opacity() {
            motion.with_opacity(self.opacity_at(time))
        } else {
            motion
        }
    }

    pub fn resize_animation_span(&mut self, old: [f32; 2], new: [f32; 2]) {
        let original = self.animation_span.unwrap_or(old);
        let expanded = crate::timing::extend_clock(self.animation_span, old, new);
        self.motion.extend_clock(original, expanded);
        self.animation_span = Some(expanded);
    }
    pub fn shift_time(&mut self, delta: f32) {
        self.transform.shift(delta);
        self.media_motion.shift(delta);
        self.model_motion.shift(delta);
        if let Some(attachment) = &mut self.model_attachment {
            attachment.shift(delta);
        }
        if let Some(span) = &mut self.animation_span {
            span[0] += delta;
            span[1] += delta;
        }
    }
}

impl Project {
    /// Assign legacy/new identities once; metadata keeps them when the timeline order changes.
    pub fn ensure_ids(&mut self) {
        use crate::tracking::LayerId;
        self.meta.resize(self.layers.len(), LayerMeta::default());
        let mut used = std::collections::HashSet::new();
        for meta in &mut self.meta {
            if meta.id.0 == 0 || !used.insert(meta.id) {
                meta.id = LayerId(0);
            }
        }
        let max = used.iter().map(|id| id.0).max().unwrap_or(0);
        self.next_layer_id = self
            .next_layer_id
            .max(max.checked_add(1).unwrap_or(1))
            .max(1);
        for meta in &mut self.meta {
            if meta.id.0 == 0 {
                while used.contains(&LayerId(self.next_layer_id)) {
                    self.next_layer_id = self.next_layer_id.wrapping_add(1).max(1);
                }
                meta.id = LayerId(self.next_layer_id);
                used.insert(meta.id);
                self.next_layer_id = self.next_layer_id.wrapping_add(1).max(1);
            }
        }
        for layer in &mut self.layers {
            if let Layer::Overlay { media, .. } = layer
                && let Some(video) = &mut media.video
                && video.asset_id.0.is_empty()
            {
                video.asset_id = crate::tracking::AssetId::new();
            }
        }
    }
    pub fn validate_attachments(&mut self) {
        let model_ids: std::collections::HashMap<_, _> = self
            .layers
            .iter()
            .zip(&self.meta)
            .filter_map(|(l, m)| {
                if let Layer::Model(model) = l {
                    Some((m.id, model.asset.digest.clone()))
                } else {
                    None
                }
            })
            .collect();
        for meta in &mut self.meta {
            if let Some(a) = &mut meta.model_attachment
                && let crate::model_attachment::Source::Model {
                    parent,
                    segments,
                    digest,
                    ..
                } = &mut a.source
            {
                segments.retain(|id| *id != *parent && model_ids.contains_key(id));
                if !model_ids.contains_key(parent)
                    && let Some(next) = segments
                        .iter()
                        .position(|id| model_ids.get(id) == Some(digest))
                {
                    *parent = segments.remove(next);
                }
            }
        }
        self.tracking.normalize();
        let owners: std::collections::HashMap<_, _> = self
            .layers
            .iter()
            .zip(&self.meta)
            .filter_map(|(layer, meta)| {
                if let Layer::Overlay { media, .. } = layer {
                    media
                        .video
                        .as_ref()
                        .map(|video| (meta.id, video.asset_id.clone()))
                } else {
                    None
                }
            })
            .collect();
        for meta in &mut self.meta {
            let valid = meta.attachment.as_mut().is_none_or(|binding| {
                binding.normalize();
                let Some(track) = self.tracking.get(&binding.track) else {
                    return false;
                };
                if binding.shared_anchor.as_ref().is_some_and(|anchor| {
                    self.tracking
                        .get(&anchor.track)
                        .is_none_or(|shared| shared.asset != track.asset)
                }) {
                    binding.shared_anchor = None;
                }
                let valid_owner = |id: &crate::tracking::LayerId| {
                    *id != meta.id && owners.get(id).is_some_and(|asset| *asset == track.asset)
                };
                binding.segments.retain(&valid_owner);
                if !valid_owner(&binding.owner) {
                    if binding.segments.is_empty() {
                        return false;
                    }
                    binding.owner = binding.segments.remove(0);
                }
                true
            });
            if !valid {
                meta.attachment = None;
            }
        }
    }

    /// Includes video audio only when the owning layer is visible and explicitly unmuted.
    pub fn playback_audio(&self) -> Vec<AudioClip> {
        let mut clips = self.audio.clone();
        for (index, layer) in self.layers.iter().enumerate() {
            if self.hidden(index) {
                continue;
            }
            if let Layer::Overlay {
                media,
                start,
                end,
                name,
                ..
            } = layer
                && let Some(video) = &media.video
                && video.has_audio
                && !video.muted
            {
                clips.extend(
                    crate::model_attachment::content_spans(self, index)
                        .into_iter()
                        .filter_map(|span| video.timeline_audio(name, *start, *end, span)),
                );
            }
        }
        clips
    }

    pub fn render_text_layer(&self, index: usize, time: f32) -> Option<Layer> {
        let layer = self.layers.get(index)?;
        let (start, end) = crate::timeline::span(layer, self.duration);
        if time < start || time > end || (time == end && end < self.duration) {
            return None;
        }
        let meta = self.meta(index);
        let mut layer = meta.transform.evaluate(layer, time);
        if let Some([start, end]) = meta.animation_span {
            crate::timeline::set_span(&mut layer, start, end);
        }
        Some(layer)
    }

    pub fn meta(&self, i: usize) -> LayerMeta {
        self.meta.get(i).cloned().unwrap_or_default()
    }
    pub fn meta_mut(&mut self, i: usize) -> &mut LayerMeta {
        if i < self.layers.len() {
            self.ensure_ids();
        }
        if self.meta.len() <= i {
            self.meta.resize(i + 1, LayerMeta::default());
        }
        &mut self.meta[i]
    }
    pub fn hidden(&self, i: usize) -> bool {
        self.meta.get(i).is_some_and(|m| m.hidden)
    }
    pub fn locked(&self, i: usize) -> bool {
        self.meta.get(i).is_some_and(|m| m.locked)
    }
    /// Keeps `meta` in step: every layer change goes through these.
    pub fn remove_layer(&mut self, i: usize) {
        self.ensure_ids();
        self.layers.remove(i);
        if i < self.meta.len() {
            self.meta.remove(i);
        }
        self.validate_attachments();
    }
    pub fn insert_layer(&mut self, i: usize, l: Layer, mut m: LayerMeta) {
        self.ensure_ids();
        if self.meta.iter().any(|meta| meta.id == m.id) {
            m.id = Default::default();
        }
        self.meta
            .resize(self.layers.len().max(self.meta.len()), LayerMeta::default());
        self.layers.insert(i, l);
        self.meta.insert(i, m);
        self.ensure_ids();
        self.validate_attachments();
    }
    /// Number of timeline audio rows.
    pub fn audio_tracks(&self) -> usize {
        self.audio.iter().map(|a| a.track + 1).max().unwrap_or(0)
    }
    /// The first audio row with room for `[start, end)`, else a new row.
    pub fn free_track(&self, start: f32, end: f32) -> usize {
        (0..self.audio_tracks())
            .find(|&t| {
                self.audio
                    .iter()
                    .all(|a| a.track != t || a.end() <= start || a.start >= end)
            })
            .unwrap_or(self.audio_tracks())
    }
    /// Drops empty audio rows, keeping the order of the rest.
    pub fn compact_tracks(&mut self) {
        let mut used: Vec<usize> = self.audio.iter().map(|a| a.track).collect();
        used.sort_unstable();
        used.dedup();
        for a in &mut self.audio {
            a.track = used.binary_search(&a.track).unwrap_or(0);
        }
    }
    #[cfg(test)]
    pub fn swap_layers(&mut self, a: usize, b: usize) {
        self.ensure_ids();
        self.meta.resize(self.layers.len(), LayerMeta::default());
        self.layers.swap(a, b);
        self.meta.swap(a, b);
    }
}

fn default_audio_speed() -> f32 {
    1.0
}

impl AudioClip {
    /// Source seconds retained after trimming.
    pub fn source_len(&self) -> f32 {
        let rest = (self.length - self.trim).max(0.0);
        if self.used > 0.0 {
            self.used.min(rest)
        } else {
            rest
        }
    }

    pub fn play_len(&self) -> f32 {
        self.source_len() / self.speed
    }

    pub fn source_time(&self, scene_time: f32) -> f32 {
        self.trim + ((scene_time - self.start) * self.speed).clamp(0.0, self.source_len())
    }

    pub fn end(&self) -> f32 {
        self.start + self.play_len()
    }

    pub fn label(&self) -> String {
        if self.name.is_empty() {
            self.path
                .file_stem()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        } else {
            self.name.clone()
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub(crate) enum AtlasLabels {
    #[default]
    English,
    Local,
    Bilingual,
}

impl AtlasLabels {
    fn is_english(&self) -> bool {
        *self == Self::English
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub(crate) enum AtlasLabelSize {
    Small,
    #[default]
    Medium,
    Large,
}

impl AtlasLabelSize {
    fn is_medium(&self) -> bool {
        *self == Self::Medium
    }

    pub(crate) fn points(self) -> f32 {
        match self {
            Self::Small => 10.,
            Self::Medium => 12.,
            Self::Large => 16.,
        }
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize, Debug)]
#[serde(default)]
pub struct Project {
    pub next_layer_id: u64,
    pub tracking: crate::tracking::Store,
    pub duration: f32,
    /// used before the first stop and when no stop sets one
    pub style: MapStyle,
    pub labels: bool,
    #[serde(skip_serializing_if = "AtlasLabels::is_english")]
    pub(crate) atlas_labels: AtlasLabels,
    #[serde(skip_serializing_if = "AtlasLabelSize::is_medium")]
    pub(crate) atlas_label_size: AtlasLabelSize,
    /// whole video, map only
    pub motion_blur: MotionBlur,
    pub globe: bool,
    #[serde(default = "yes", skip_serializing_if = "Clone::clone")]
    pub satellite_countries: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub satellite_states: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub satellite_roads: bool,
    /// Bundled maps: country and district borders. Written only when hidden.
    #[serde(default = "yes", skip_serializing_if = "Clone::clone")]
    pub map_borders: bool,
    /// Bundled Detailed map: roads. Written only when hidden.
    #[serde(default = "yes", skip_serializing_if = "Clone::clone")]
    pub map_roads: bool,
    pub background: crate::background::Background,
    pub sun: crate::model3d::Sun,
    pub stops: Vec<CameraStop>,
    pub layers: Vec<Layer>,
    /// timeline flags, seconds
    pub flags: Vec<f32>,
    /// name, visibility and lock per layer, same order as `layers` (missing entries = defaults)
    #[serde(default)]
    pub meta: Vec<LayerMeta>,
    /// User-created visual tracks, including empty rows.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub visual_tracks: Vec<usize>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub visual_track_order: Vec<usize>,
    /// the video ends where its last layer, audio clip or camera stop ends
    #[serde(default = "yes")]
    pub auto_duration: bool,
    pub export: ExportSettings,
    pub audio: Vec<AudioClip>,
}

impl Default for Project {
    fn default() -> Self {
        Self {
            next_layer_id: 1,
            tracking: Default::default(),
            duration: 12.0,
            style: MapStyle::Light,
            labels: true,
            atlas_labels: AtlasLabels::default(),
            atlas_label_size: AtlasLabelSize::default(),
            motion_blur: MotionBlur::Off,
            globe: false,
            satellite_countries: true,
            satellite_states: false,
            satellite_roads: false,
            map_borders: true,
            map_roads: true,
            background: Default::default(),
            sun: Default::default(),
            stops: vec![],
            layers: vec![],
            flags: vec![],
            export: ExportSettings::default(),
            audio: vec![],
            meta: vec![],
            visual_tracks: vec![],
            visual_track_order: vec![],
            auto_duration: true,
        }
    }
}

impl Layer {
    pub(crate) fn stored_video(&self) -> Option<&crate::video::VideoClip> {
        match self {
            Self::Overlay { media, .. } => media.video.as_ref(),
            Self::Region(region) => Some(&region.video_card.as_ref()?.video),
            Self::Template { content, .. } => content.history.as_ref()?.video.as_ref(),
            _ => None,
        }
    }

    pub fn stored_video_mut(&mut self) -> Option<&mut crate::video::VideoClip> {
        match self {
            Self::Overlay { media, .. } => media.video.as_mut(),
            Self::Region(region) => Some(&mut region.video_card.as_mut()?.video),
            Self::Template { content, .. } => content.history.as_mut()?.video.as_mut(),
            _ => None,
        }
    }
}

/// Writes to a temp file and renames, so a crash mid-save never leaves a half-written project.
/// Forgets a relative `reference` that no longer points at the media's absolute `path` from the
/// project's new folder, so the saved file keeps the absolute path instead of a broken one.
fn drop_stale_ref(path: &Path, reference: &mut Option<String>, parent: &Path) {
    let Some(r) = reference.as_ref().filter(|_| path.is_absolute()) else {
        return;
    };
    let candidate = parent.join(r.replace('\\', "/"));
    let same = candidate == path
        || std::fs::canonicalize(&candidate)
            .ok()
            .zip(std::fs::canonicalize(path).ok())
            .is_some_and(|(a, b)| a == b);
    if !same {
        *reference = None;
    }
}

pub fn save(p: &Project, path: &Path) -> anyhow::Result<()> {
    use std::io::Write;
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let absolute = std::path::absolute(path)?;
    let parent = absolute
        .parent()
        .ok_or_else(|| anyhow::anyhow!("Project has no parent directory"))?;
    let mut copy = p.clone();
    copy.ensure_ids();
    copy.validate_attachments();
    for clip in &mut copy.audio {
        if clip
            .asset_ref
            .as_deref()
            .is_some_and(crate::sound_library::is_reference)
        {
            continue;
        }
        drop_stale_ref(&clip.path, &mut clip.asset_ref, parent);
    }
    for layer in &mut copy.layers {
        if let Some(video) = layer.stored_video_mut() {
            drop_stale_ref(&video.path, &mut video.asset_ref, parent);
        }
    }
    let bytes = serde_json::to_vec_pretty(&copy)?;
    // Reject unrepresentable state before publishing, including nonfinite numbers encoded as null.
    let _: Project = serde_json::from_slice(&bytes)?;
    let name = absolute
        .file_name()
        .ok_or_else(|| anyhow::anyhow!("Project has no file name"))?
        .to_string_lossy();
    let temporary = parent.join(format!(
        ".{name}.{}-{}.omv-tmp",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let result = (|| -> anyhow::Result<()> {
        let mut file = std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&temporary)?;
        file.write_all(&bytes)?;
        file.sync_all()?; // FlushFileBuffers on Windows requires a writable handle.
        drop(file);
        std::fs::rename(&temporary, &absolute)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    result
}

/// Project files are untrusted: values the UI could never produce are snapped or dropped.
/// Largest project file opened: room for many embedded photos, but a huge or endless file is
/// refused before it is read into memory.
const MAX_PROJECT_BYTES: u64 = 256 * 1024 * 1024;

pub fn load(path: &Path) -> anyhow::Result<Project> {
    use std::io::Read;
    let mut text = String::new();
    std::fs::File::open(path)?
        .take(MAX_PROJECT_BYTES + 1)
        .read_to_string(&mut text)?;
    anyhow::ensure!(
        text.len() as u64 <= MAX_PROJECT_BYTES,
        "This project file is larger than {} MB, the most Open Map Video opens.",
        MAX_PROJECT_BYTES / 1024 / 1024
    );
    let mut p: Project = serde_json::from_str(&text)?;
    sanitize(&mut p);
    crate::assets::resolve(&mut p, path)?;
    Ok(p)
}

fn snap(v: u32, allowed: &[u32]) -> u32 {
    *allowed.iter().min_by_key(|a| a.abs_diff(v)).unwrap()
}

fn sanitize(p: &mut Project) {
    p.duration = if p.duration.is_finite() {
        p.duration.max(1.0)
    } else {
        12.0
    };
    p.export.short_side = snap(
        p.export.short_side,
        &ExportSettings::SIZES.map(|(size, _)| size),
    );
    let rates = ExportSettings::RATES.map(|(rate, _)| rate);
    p.export.fps = snap(p.export.fps, &rates);
    let gif_rates = &rates[..rates.partition_point(|&rate| rate <= ExportSettings::GIF_MAX_FPS)];
    p.export.gif_fps = p.export.gif_fps.map(|rate| snap(rate, gif_rates));
    let fin = |v: &[f32]| v.iter().all(|x| x.is_finite());
    let pt = |q: &LonLat| q[0].is_finite() && q[1].is_finite();
    p.flags.retain(|f| f.is_finite());
    p.audio.retain(|a| {
        fin(&[
            a.start, a.volume, a.length, a.trim, a.used, a.fade_in, a.fade_out,
        ]) && a.start >= 0.0
            && a.length >= 0.0
    });
    for a in &mut p.audio {
        a.speed = if a.speed.is_finite() {
            a.speed.clamp(0.25, 4.0)
        } else {
            1.0
        };
        (a.trim, a.used) = (a.trim.clamp(0.0, a.length), a.used.max(0.0));
        (a.fade_in, a.fade_out) = (a.fade_in.clamp(0.0, 30.0), a.fade_out.clamp(0.0, 30.0));
    }
    for a in &mut p.audio {
        a.volume = a.volume.clamp(0.0, 2.0);
    }
    p.compact_tracks();
    p.background.normalize();
    p.stops.retain(|s| {
        fin(&[
            s.t,
            s.hold,
            s.dim,
            s.zoom_delay,
            s.zoom_dur.unwrap_or(0.0),
            s.camera_phase.unwrap_or_default()[0],
            s.camera_phase.unwrap_or_default()[1],
            s.cam.bearing,
            s.cam.pitch,
        ]) && pt(&s.cam.center)
            && s.cam.zoom.is_finite()
    });
    for l in &mut p.layers {
        match l {
            Layer::Title { text_style, .. }
            | Layer::Callout { text_style, .. }
            | Layer::Chart { text_style, .. }
            | Layer::Popup { text_style, .. } => text_style.clean(),
            Layer::Marker { label_style, .. } => label_style.clean(),
            Layer::Region(r) => {
                if r.footage != Some(crate::footage_region::Space::Track) {
                    r.vertex_keys.clear();
                }

                r.text_style.clean();
                r.label_style.normalize();
                if r.surface.is_some() || r.footage.is_some() {
                    r.rain = None;
                    r.lightning = None;
                    r.clouds = None;
                }
                if r.rain.is_some() {
                    r.lightning = None;
                }
                if r.rain.is_some() || r.lightning.is_some() {
                    r.clouds = None;
                }
                if r.footage.is_some()
                    || r.surface.is_some()
                    || r.rain.is_some()
                    || r.lightning.is_some()
                    || r.clouds.is_some()
                {
                    r.tornado = None;
                }
                if r.footage.is_some()
                    || r.surface.is_some()
                    || r.rain.is_some()
                    || r.lightning.is_some()
                    || r.clouds.is_some()
                    || r.tornado.is_some()
                {
                    r.fire = None;
                }
                if r.footage.is_some()
                    || r.surface.is_some()
                    || (r.ocean.is_some() && r.weather_kind() != Some(crate::weather::Kind::Ocean))
                {
                    r.ocean = None;
                }
                if r.surface.is_some()
                    || r.footage.is_some()
                    || (r.river.is_some() && r.weather_kind() != Some(crate::weather::Kind::River))
                {
                    r.river = None;
                }
                if let Some(s) = &mut r.river {
                    s.normalize();
                }
                if let Some(s) = &mut r.ocean {
                    s.normalize();
                }
                if let Some(fire) = &mut r.fire {
                    fire.normalize();
                }
                if let Some(s) = &mut r.tornado {
                    s.normalize();
                }
                if let Some(clouds) = &mut r.clouds {
                    clouds.normalize();
                }
                if let Some(lightning) = &mut r.lightning {
                    lightning.normalize();
                }
                if let Some(rain) = &mut r.rain {
                    rain.normalize();
                }
                r.controls.normalize();
                r.card.normalize();
                if r.image.is_empty() {
                    r.photo_card = None;
                } else if let Some(layout) = &mut r.photo_card {
                    layout.normalize();
                }
                if let Some(card) = &mut r.video_card {
                    card.normalize();
                }
                r.neon_brightness = if r.neon_brightness.is_finite() {
                    r.neon_brightness.clamp(0.0, 2.0)
                } else {
                    1.0
                };
            }
            Layer::Route { cap_size, .. } => {
                *cap_size = if cap_size.is_finite() {
                    cap_size.clamp(1.0, 8.0)
                } else {
                    3.0
                }
            }
            Layer::Arrow {
                screen,
                scale,
                rotation,
                width,
                head,
                curve,
                effect_dur,
                taper,
                count,
                spread,
                speed,
                ..
            } => {
                if screen.is_some_and(|points| !points.iter().flatten().all(|v| v.is_finite())) {
                    *screen = None;
                }
                *scale = if scale.is_finite() {
                    scale.clamp(0.01, 100.0)
                } else {
                    1.0
                };
                *rotation = if rotation.is_finite() {
                    rotation.rem_euclid(360.0)
                } else {
                    0.0
                };
                let fix = |v: &mut f32, lo: f32, hi: f32, d: f32| {
                    *v = if v.is_finite() { v.clamp(lo, hi) } else { d }
                };
                fix(width, 0.5, 40.0, 5.0);
                fix(head, 0.2, 4.0, 1.0);
                fix(curve, -1.0, 1.0, 0.0);
                fix(effect_dur, 0.0, 30.0, 1.2);
                fix(taper, 0.0, 1.0, 0.15);
                fix(spread, 0.0, 1.0, 0.6);
                fix(speed, 0.05, 5.0, 0.7);
                *count = (*count).clamp(1, 30);
            }
            _ => {}
        }
    }
    p.meta.resize(p.layers.len(), LayerMeta::default());
    for (meta, layer) in p.meta.iter_mut().zip(&p.layers) {
        meta.transform.normalize(layer);
        meta.media_motion.normalize();
        meta.model_motion.normalize();
        meta.motion.normalize();
        if let Some(timing) = &mut meta.timing {
            timing.normalize();
        }
        if let Some(style) = &mut meta.amenity_animation {
            style.normalize();
        }
        if meta
            .animation_span
            .is_some_and(|span| !span.iter().all(|v| v.is_finite()) || span[1] <= span[0])
        {
            meta.animation_span = None;
        }
    }
    let mut keep = vec![];
    p.layers.retain_mut(|l| {
        let k = match l {
            Layer::Route {
                points,
                screen,
                scale,
                rotation,
                icon,
                width,
                effect_dur,
                exit_dur,
                start,
                end,
                curve,
                ..
            } => {
                if screen
                    .as_ref()
                    .is_some_and(|p| crate::scene::frame_route_center(p).is_none())
                {
                    return false;
                }
                if !scale.is_finite() {
                    *scale = 1.0;
                }
                *scale = scale.clamp(0.01, 100.0);
                if !rotation.is_finite() {
                    *rotation = 0.0;
                }
                *rotation = rotation.rem_euclid(360.0);
                points.retain(pt);
                if curve.len() != points.len() || !curve.iter().all(pt) {
                    curve.clear();
                }
                if let Some(RouteIcon {
                    kind: IconKind::Custom { png_base64 },
                    ..
                }) = icon
                {
                    // re-run through the importer's decode limits and 128 px cap
                    let ok = base64::Engine::decode(
                        &base64::engine::general_purpose::STANDARD,
                        &*png_base64,
                    )
                    .ok()
                    .and_then(|b| crate::import::icon_from_bytes(&b).ok());
                    match ok {
                        Some(k) => icon.as_mut().unwrap().kind = k,
                        None => *icon = None,
                    }
                }
                fin(&[*width, *effect_dur, *exit_dur, *start, *end])
            }
            Layer::Arrow {
                from,
                to,
                start,
                end,
                ..
            } => pt(from) && pt(to) && fin(&[*start, *end]),
            Layer::TextFx {
                pos,
                anchor,
                size,
                rotation,
                curve,
                speed,
                warp,
                gradient,
                lighting,
                map_text,
                count,
                text_style,
                start,
                end,
                ..
            } => {
                if anchor.as_ref().is_some_and(|a| !pt(a)) {
                    *anchor = None;
                }
                *size = if size.is_finite() {
                    size.clamp(8.0, 400.0)
                } else {
                    96.0
                };
                *curve = if curve.is_finite() {
                    curve.clamp(-1.0, 1.0)
                } else {
                    0.0
                };
                *speed = if speed.is_finite() {
                    speed.clamp(0.2, 5.0)
                } else {
                    1.0
                };
                if count.as_ref().is_some_and(|counter| !counter.valid()) {
                    *count = None;
                }
                if let Some(warp) = warp {
                    warp.normalize();
                }
                if let Some(gradient) = gradient {
                    gradient.normalize();
                }
                if let Some(map_text) = map_text {
                    map_text.normalize();
                }
                if let Some(lighting) = lighting {
                    lighting.normalize();
                }
                text_style.clean();
                fin(&[pos[0], pos[1], *rotation, *start, *end])
            }
            Layer::Region(r) if let Some(surface) = &r.surface => {
                surface.valid()
                    && r.footage.is_none()
                    && r.points.is_empty()
                    && fin(&[r.start, r.end])
                    && r.end > r.start
            }
            Layer::Region(r) => {
                if !r.footage_feather.is_finite() {
                    r.footage_feather = 0.0;
                }
                r.footage_feather = r.footage_feather.clamp(0.0, 100.0);
                if r.footage.is_none() || r.footage_photo.is_some_and(|photo| !photo.valid()) {
                    r.footage_photo = None;
                }
                if r.footage != Some(crate::footage_region::Space::Screen)
                    || r.footage_photo.is_some()
                    || r.footage_photo_patch
                        .as_ref()
                        .is_some_and(|patch| !patch.valid())
                {
                    r.footage_photo_patch = None;
                }
                if r.footage.is_some() {
                    crate::footage_keys::normalize(r);
                    return crate::footage_region::valid_region(r)
                        && fin(&[r.border_width, r.effect_dur, r.exit_dur, r.start, r.end]);
                }

                r.points.retain(pt);
                for hole in &mut r.holes {
                    hole.retain(pt);
                }
                r.holes.retain(|hole| hole.len() >= 3);
                for part in &mut r.parts {
                    part.points.retain(pt);
                    for hole in &mut part.holes {
                        hole.retain(pt);
                    }
                    part.holes.retain(|hole| hole.len() >= 3);
                }
                r.parts.retain(|part| part.points.len() >= 3);
                if r.curve.len() != r.points.len() || !r.curve.iter().all(pt) {
                    r.curve.clear();
                }
                fin(&[r.border_width, r.effect_dur, r.exit_dur, r.start, r.end])
            }
            Layer::Marker {
                pos,
                screen_anchor,
                scale,
                rotation,
                appear,
                end,
                fade_out,
                icon,
                custom,
                size,
                opacity,
                border,
                badge,
                ..
            } => {
                badge.normalize_label();
                if let Some(value) = end {
                    *value = if value.is_finite() {
                        value.max(*appear + 0.1)
                    } else {
                        *appear + 1.0
                    };
                }
                *fade_out = if fade_out.is_finite() {
                    fade_out.clamp(0.0, 10.0)
                } else {
                    0.0
                };
                if screen_anchor.is_some_and(|p| !p.iter().all(|v| v.is_finite())) {
                    *screen_anchor = None;
                }
                if !scale.is_finite() {
                    *scale = 1.0;
                }
                *scale = scale.clamp(0.01, 100.0);
                if !rotation.is_finite() {
                    *rotation = 0.0;
                }
                *rotation = rotation.rem_euclid(360.0);
                *opacity = if opacity.is_finite() {
                    opacity.clamp(0.0, 1.0)
                } else {
                    1.0
                };
                *border = if border.is_finite() {
                    border.clamp(0.0, 20.0)
                } else {
                    2.0
                };
                if !icon.is_empty()
                    && !MARKER_ICONS.iter().any(|(g, _)| g == icon)
                    && !crate::amenities::known(icon)
                {
                    icon.clear();
                }
                if !custom.is_empty() {
                    let ok = base64::Engine::decode(
                        &base64::engine::general_purpose::STANDARD,
                        &*custom,
                    )
                    .ok()
                    .and_then(|b| crate::import::icon_from_bytes(&b).ok());
                    *custom = match ok {
                        Some(IconKind::Custom { png_base64 }) => png_base64,
                        _ => String::new(),
                    };
                }
                *size = if size.is_finite() {
                    size.clamp(8.0, 200.0)
                } else {
                    marker_size()
                };
                pt(pos) && appear.is_finite()
            }
            Layer::Title {
                pos,
                size,
                rotation,
                start,
                end,
                width,
                outline,
                count,
                warp,
                gradient,
                lighting,
                map_text,
                ..
            } => {
                if let Some(warp) = warp {
                    warp.normalize();
                }
                if let Some(gradient) = gradient {
                    gradient.normalize();
                }
                if let Some(map_text) = map_text {
                    map_text.normalize();
                }
                if let Some(lighting) = lighting {
                    lighting.normalize();
                }
                if count.as_ref().is_some_and(|counter| !counter.valid()) {
                    *count = None;
                }
                if !rotation.is_finite() {
                    *rotation = 0.0;
                }
                *rotation = rotation.rem_euclid(360.0);
                *width = if width.is_finite() {
                    width.clamp(0.0, 1.0)
                } else {
                    0.0
                };
                *outline = if outline.is_finite() {
                    outline.clamp(0.0, 20.0)
                } else {
                    0.0
                };
                fin(&[pos[0], pos[1], *size, *start, *end])
            }
            Layer::Callout {
                pos,
                screen_anchor,
                scale,
                rotation,
                offset,
                border,
                box_width,
                size,
                start,
                end,
                speed,
                photo,
                ..
            } => {
                if screen_anchor.is_some_and(|p| !p.iter().all(|v| v.is_finite())) {
                    *screen_anchor = None;
                }
                *scale = if scale.is_finite() {
                    scale.clamp(0.01, 100.0)
                } else {
                    1.0
                };
                *rotation = if rotation.is_finite() {
                    rotation.rem_euclid(360.0)
                } else {
                    0.0
                };
                *border = if border.is_finite() {
                    border.clamp(0.0, 12.0)
                } else {
                    2.0
                };
                let [min_width, max_width] = crate::callout::SIGN_WIDTH_RANGE;
                *box_width = box_width
                    .filter(|value| value.is_finite())
                    .map(|value| value.clamp(min_width, max_width));
                *speed = if speed.is_finite() {
                    speed.clamp(0.2, 5.0)
                } else {
                    1.0
                };
                if !photo.is_empty() {
                    let ok =
                        base64::Engine::decode(&base64::engine::general_purpose::STANDARD, photo.as_bytes())
                            .ok()
                            .and_then(|b| {
                                crate::import::png_base64(&b, crate::import::PHOTO_PX).ok()
                            });
                    *photo = ok.unwrap_or_default().into();
                }
                pt(pos) && fin(&[offset[0], offset[1], *size, *start, *end])
            }
            Layer::Chart {
                pos,
                size,
                scale,
                rotation,
                chart_type,
                diagram,
                labels,
                series,
                font,
                highlight,
                start,
                end,
                ..
            } => {
                if chart_type.diagram_ratio().is_some() {
                    diagram.get_or_insert_with(Default::default);
                }
                if let Some(diagram) = diagram {
                    diagram.clean();
                }
                *scale = if scale.is_finite() {
                    scale.clamp(0.01, 100.0)
                } else {
                    1.0
                };
                *rotation = if rotation.is_finite() {
                    rotation.rem_euclid(360.0)
                } else {
                    0.0
                };
                // labels and series are capped, and every series has one value per label
                labels.truncate(60);
                series.truncate(8);
                for s in series.iter_mut() {
                    s.values.resize(labels.len(), 0.0);
                    s.values
                        .iter_mut()
                        .filter(|v| !v.is_finite())
                        .for_each(|v| *v = 0.0);
                }
                *highlight = (*highlight).min(labels.len().saturating_sub(1));
                fin(&[pos[0], pos[1], size[0], size[1], *font, *start, *end])
                    && size[0] > 0.0
                    && size[1] > 0.0
            }
            Layer::Overlay {
                media,
                center,
                png_base64,
                aspect,
                width_km,
                rotation,
                opacity,
                start,
                end,
                ..
            } => {
                media.normalize();
                if media
                    .person_matte
                    .as_deref()
                    .is_some_and(|matte| crate::person_matte::read(matte).is_none())
                {
                    media.person_matte = None;
                }
                if media
                    .prepared_people_matte
                    .as_deref()
                    .is_some_and(|sequence| !sequence.valid())
                {
                    media.prepared_people_matte = None;
                }
                let ok = base64::Engine::decode(
                    &base64::engine::general_purpose::STANDARD,
                    png_base64.as_bytes(),
                )
                .ok()
                .and_then(|b| crate::import::png_base64(&b, crate::import::OVERLAY_PX).ok());
                *png_base64 = ok.unwrap_or_default().into();
                *opacity = opacity.clamp(0.0, 1.0);
                pt(center)
                    && (!png_base64.is_empty() || media.video.is_some())
                    && fin(&[*aspect, *width_km, *rotation, *opacity, *start, *end])
                    && *aspect > 0.0
                    && *width_km > 0.0
            }
            Layer::Template {
                content,
                pos,
                start,
                end,
            } => {
                content.clean();
                fin(&[pos[0], pos[1], *start, *end])
            }
            Layer::Model(model) => model.valid(),
            Layer::Popup {
                pos,
                png_base64,
                width,
                start,
                end,
                pin,
                ..
            } => {
                if !POPUP_PINS.iter().any(|(g, _)| g == pin) {
                    *pin = default_pin();
                }
                if !png_base64.is_empty() {
                    let ok = base64::Engine::decode(
                        &base64::engine::general_purpose::STANDARD,
                        png_base64.as_bytes(),
                    )
                    .ok()
                    .and_then(|b| crate::import::png_base64(&b, crate::import::PHOTO_PX).ok());
                    *png_base64 = ok.unwrap_or_default().into();
                }
                pt(pos) && fin(&[*width, *start, *end])
            }
        };
        keep.push(k);
        k
    });
    let mut it = keep.iter();
    p.meta.retain(|_| *it.next().unwrap_or(&true));
    while p.meta.last() == Some(&LayerMeta::default()) {
        p.meta.pop();
    }
    p.ensure_ids();
    p.validate_attachments();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undo_copies_share_image_payloads_and_save_them_as_plain_text() {
        let layer = Layer::new_overlay([96.0, 16.8], "iVBORw0KGgo".repeat(1000), 1.0, "Photo".into(), 5.0);
        let copy = layer.clone();
        let (Layer::Overlay { png_base64: a, .. }, Layer::Overlay { png_base64: b, .. }) = (&layer, &copy) else {
            unreachable!()
        };
        assert!(std::sync::Arc::ptr_eq(a, b), "an undo snapshot must not duplicate the image");
        let json = serde_json::to_string(&layer).unwrap();
        assert!(json.contains("\"png_base64\":\"iVBORw0KGgo"), "the saved format stays a plain string");
        let back: Layer = serde_json::from_str(&json).unwrap();
        assert!(matches!(back, Layer::Overlay { png_base64, .. } if *png_base64 == **a));
    }

    #[test]
    fn new_projects_start_on_a_bundled_map() {
        assert!(!Project::default().style.streams_online());
    }

    fn es(aspect: Aspect, short_side: u32) -> ExportSettings {
        ExportSettings {
            aspect,
            short_side,
            fps: 30,
            gif_fps: None,
            format: Format::Mp4,
        }
    }

    #[test]
    fn path_credentials_are_not_saved_in_provenance() {
        let source = LayerSource {
            url: "https://example.com/v1/PRIVATE_TOKEN/route".into(),
            ..Default::default()
        };
        let json = serde_json::to_value(source).unwrap();
        assert_eq!(json["url"], "https://example.com/");
    }

    #[test]
    fn source_credentials_are_not_saved_in_projects() {
        let source = LayerSource {
            url: "https://user:password@example.com/route?api_key=secret#token".into(),
            ..Default::default()
        };
        let json = serde_json::to_value(source).unwrap();
        assert_eq!(json["url"], "https://example.com/");
    }

    #[test]
    fn public_osm_way_provenance_keeps_only_the_numeric_object_path() {
        for (url, expected) in [
            (
                "https://www.openstreetmap.org/way/1347738114?token=removed#fragment",
                "https://www.openstreetmap.org/way/1347738114",
            ),
            (
                "https://www.openstreetmap.org/way/123/private",
                "https://www.openstreetmap.org/",
            ),
            (
                "https://example.test/way/1347738114",
                "https://example.test/",
            ),
        ] {
            let source = LayerSource {
                url: url.into(),
                ..Default::default()
            };
            assert_eq!(serde_json::to_value(source).unwrap()["url"], expected);
        }
    }

    #[test]
    fn bundled_dataset_provenance_preserves_only_known_public_paths() {
        for public in [
            crate::regional_boundaries::SOURCE,
            crate::regional_boundaries::MYANMAR_DISTRICTS_SOURCE,
            crate::regional_boundaries::THAILAND_DISTRICTS_SOURCE,
            "https://www.openstreetmap.org/copyright",
            crate::regional_places::SOURCE,
        ] {
            let source = LayerSource {
                url: format!("{public}?token=removed#fragment"),
                ..Default::default()
            };
            assert_eq!(serde_json::to_value(source).unwrap()["url"], public);
        }
        let source = LayerSource {
            url: format!(
                "{}private",
                crate::regional_boundaries::MYANMAR_DISTRICTS_SOURCE
            ),
            ..Default::default()
        };
        assert_eq!(
            serde_json::to_value(source).unwrap()["url"],
            "https://www.geoboundaries.org/"
        );
    }

    #[test]
    fn movie_filename_must_agree_with_the_selected_format() {
        use std::path::Path;
        assert!(Format::WebM.matches_path(Path::new("เชียงใหม่.scene.WEBM")));
        assert!(Format::Mp4.matches_path(Path::new("ရန်ကုန်.mp4")));
        assert!(!Format::Gif.matches_path(Path::new("animation.mp4")));
        assert!(!Format::Gif.matches_path(Path::new("animation")));
    }

    #[test]
    fn gif_rate_survives_reopen_independently_of_video_rate() {
        let mut project = Project {
            export: ExportSettings {
                fps: 60,
                format: Format::Gif,
                ..Default::default()
            },
            ..Default::default()
        };
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("export.omv");
        save(&project, &file).unwrap();
        let mut legacy = load(&file).unwrap().export;
        assert_eq!(legacy.output_fps(), 30);
        legacy.select_format(Format::WebM);
        legacy.fps = 24;
        legacy.select_format(Format::Gif);
        assert_eq!(legacy.output_fps(), 30);

        project.export.gif_fps = Some(24);
        save(&project, &file).unwrap();
        let mut reopened = load(&file).unwrap();
        assert_eq!(reopened.export.output_fps(), 24);
        reopened.export.select_format(Format::WebM);
        assert_eq!(reopened.export.output_fps(), 60);
        reopened.export.select_format(Format::Gif);
        assert_eq!(reopened.export.output_fps(), 24);
    }

    #[test]
    fn supported_export_presets_roundtrip_without_normalization() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("export.omv");
        for (short_side, _) in ExportSettings::SIZES {
            for (fps, _) in ExportSettings::RATES {
                for format in [Format::Mp4, Format::WebM, Format::Gif] {
                    let project = Project {
                        export: ExportSettings {
                            short_side,
                            fps,
                            gif_fps: None,
                            format,
                            aspect: Aspect::Portrait,
                        },
                        ..Default::default()
                    };
                    save(&project, &file).unwrap();
                    assert_eq!(load(&file).unwrap().export, project.export);
                }
            }
        }
    }

    #[test]
    fn speed_changes_scene_duration() {
        let clip: AudioClip = serde_json::from_value(serde_json::json!({"path":"a.wav","start":4,"volume":1,"length":10,"trim":2,"used":6,"speed":2})).unwrap();
        assert_eq!(clip.play_len(), 3.0);
        assert_eq!(clip.end(), 7.0);
    }

    #[test]
    fn speed_defaults_to_one() {
        let clip: AudioClip = serde_json::from_value(
            serde_json::json!({"path":"a.wav","start":4,"volume":1,"length":10,"trim":2,"used":6}),
        )
        .unwrap();
        assert_eq!(clip.play_len(), 6.0);
    }

    #[test]
    fn json_roundtrip() {
        let f = std::env::temp_dir().join(format!("omv_rt_{}.json", std::process::id()));
        let mut p = Project::default();
        p.layers
            .push(Layer::new_route(vec![[0.0, 0.0], [1.0, 1.0]], true));
        p.layers
            .push(Layer::Region(Region::new("Region 1".into(), vec![])));
        p.ensure_ids();
        save(&p, &f).unwrap();
        let q = load(&f).unwrap();
        assert_eq!(q.duration, 12.0);
        assert_eq!(q, p);
    }

    #[test]
    fn constructor_defaults() {
        let Layer::Route {
            color,
            width,
            effect,
            effect_dur,
            exit,
            exit_dur,
            glow,
            icon,
            dashed,
            start,
            end,
            ..
        } = Layer::new_route(vec![], false)
        else {
            unreachable!()
        };
        assert_eq!(
            (color, width, effect, effect_dur),
            ([240, 153, 123, 255], 6.0, RouteFx::DrawOn, 2.0)
        );
        assert_eq!(
            (exit, exit_dur, glow, icon, dashed, start, end),
            (RouteExit::None, 0.8, None, None, false, 0.0, 10.0)
        );
        let r = Region::new("Region 1".into(), vec![]);
        assert_eq!(
            (r.fill, r.border, r.border_width, r.effect, r.effect_dur),
            (
                [245, 185, 66, 71],
                [245, 185, 66, 255],
                3.0,
                RegionFx::DrawBorder,
                1.2
            )
        );
        assert_eq!(
            (r.exit, r.exit_dur, r.placement, r.start, r.end),
            (ExitFx::Erase, 0.8, Placement::Flat, 0.0, 5.0)
        );
    }

    #[test]
    fn route_screen_defaults_and_invalid_geometry() {
        let original = Layer::new_route(vec![[0., 0.], [1., 1.]], false);
        let mut json = serde_json::to_value(&original).unwrap();
        let fields = json.as_object_mut().unwrap();
        for field in ["screen", "scale", "rotation"] {
            fields.remove(field);
        }
        let legacy: Layer = serde_json::from_value(json).unwrap();
        assert_eq!(legacy, original);
        let mut project = Project::default();
        project.layers.clear();
        project.meta.clear();
        let mut layer = legacy;
        if let Layer::Route {
            screen,
            scale,
            rotation,
            ..
        } = &mut layer
        {
            *screen = Some(vec![[0.2, 0.3], [0.4, 0.5]]);
            *scale = f32::NAN;
            *rotation = f32::INFINITY;
        }
        project.insert_layer(0, layer, Default::default());
        sanitize(&mut project);
        let Layer::Route {
            scale, rotation, ..
        } = &project.layers[0]
        else {
            panic!()
        };
        assert_eq!((*scale, *rotation), (1., 0.));
        if let Layer::Route { screen, .. } = &mut project.layers[0] {
            *screen = Some(vec![[0., 0.], [f64::NAN, 1.]]);
        }
        sanitize(&mut project);
        assert!(project.layers.is_empty());
    }

    #[test]
    fn marker_timing_sanitizes_explicit_end_and_fade() {
        let mut p = Project::default();
        p.layers.clear();
        p.meta.clear();
        let mut marker = Layer::new_marker([0., 0.], "Timing".into(), [255; 4], 1.);
        if let Layer::Marker { end, fade_out, .. } = &mut marker {
            *end = Some(f32::NAN);
            *fade_out = f32::INFINITY;
        }
        p.insert_layer(0, marker, Default::default());
        sanitize(&mut p);
        let Layer::Marker { end, fade_out, .. } = &p.layers[0] else {
            panic!()
        };
        assert_eq!((*end, *fade_out), (Some(2.), 0.));
        assert_eq!(content_end(&p), Some(2.));
    }

    #[test]
    fn marker_screen_transform_defaults_and_invalid_values() {
        let original = Layer::new_marker([0.0, 0.0], "Old marker".into(), [255; 4], 0.0);
        let mut json = serde_json::to_value(&original).unwrap();
        let fields = json.as_object_mut().unwrap();
        for field in ["screen_anchor", "scale", "rotation", "end", "fade_out"] {
            fields.remove(field);
        }
        let legacy: Layer = serde_json::from_value(json).unwrap();
        assert_eq!(legacy, original);
        let mut project = Project::default();
        project.layers.clear();
        project.meta.clear();
        let mut layer = legacy;
        if let Layer::Marker {
            screen_anchor,
            scale,
            rotation,
            ..
        } = &mut layer
        {
            *screen_anchor = Some([f32::NAN, 0.5]);
            *scale = f32::INFINITY;
            *rotation = f32::NAN;
        }
        project.insert_layer(0, layer, Default::default());
        sanitize(&mut project);
        let Layer::Marker {
            screen_anchor,
            scale,
            rotation,
            ..
        } = project.layers[0]
        else {
            panic!()
        };
        assert_eq!((screen_anchor, scale, rotation), (None, 1.0, 0.0));
    }

    #[test]
    fn footage_feather_sanitizes_without_dropping_region() {
        for (value, expected) in [(f32::NAN, 0.0), (-20.0, 0.0), (500.0, 100.0), (42.0, 42.0)] {
            let mut p = Project::default();
            p.layers.clear();
            p.meta.clear();
            let mut r = Region::new("Feather".into(), vec![[0.1, 0.1], [0.9, 0.1], [0.9, 0.9]]);
            r.footage = Some(crate::footage_region::Space::Screen);
            r.footage_feather = value;
            p.insert_layer(0, Layer::Region(r), Default::default());
            sanitize(&mut p);
            let Layer::Region(r) = &p.layers[0] else {
                panic!()
            };
            assert_eq!(r.footage_feather, expected);
        }
    }

    #[test]
    fn sanitize_snaps_and_drops_bad_values() {
        let mut p = Project {
            duration: 1e5,
            flags: vec![1.0, f32::NAN],
            ..Default::default()
        };
        (p.export.short_side, p.export.fps) = (99999, 1000);
        p.layers.push(Layer::new_route(
            vec![[0.0, 0.0], [f64::NAN, 1.0], [1.0, 1.0]],
            false,
        ));
        p.layers.push(Layer::new_marker(
            [f64::INFINITY, 0.0],
            String::new(),
            [0; 4],
            0.0,
        ));
        let bad_icon = Some(RouteIcon {
            kind: IconKind::Custom {
                png_base64: "not png".into(),
            },
            size: 28.0,
            rotate: false,
            place: Default::default(),
            delay: 0.0,
            after_line: false,
            angle: 0.0,
            flip: false,
        });
        let mut r = Layer::new_route(vec![], false);
        if let Layer::Route { icon, .. } = &mut r {
            *icon = bad_icon
        }
        p.layers.push(r);
        let mut bad = Layer::new_popup([1.0, 1.0], "bad".into(), "t".into());
        if let Layer::Popup { pin, .. } = &mut bad {
            *pin = "<script>".into();
        }
        p.layers.push(bad);
        sanitize(&mut p);
        let Some(Layer::Popup {
            png_base64, pin, ..
        }) = p.layers.last()
        else {
            panic!("popup kept")
        };
        assert!(png_base64.is_empty(), "unreadable photo cleared");
        assert_eq!(pin, POPUP_PINS[0].0, "unknown pin reset");
        p.layers.pop();
        assert_eq!(
            (p.duration, p.export.short_side, p.export.fps, p.flags.len()),
            (100_000.0, 2160, 60, 1)
        );
        assert_eq!(p.layers.len(), 2, "marker at infinity dropped");
        let Layer::Route { points, .. } = &p.layers[0] else {
            panic!()
        };
        assert_eq!(points.len(), 2);
        let Layer::Route { icon, .. } = &p.layers[1] else {
            panic!()
        };
        assert!(icon.is_none(), "bad custom icon dropped");
    }

    #[test]
    fn overlays_with_bad_images_or_sizes_are_dropped() {
        let mut p = Project::default();
        p.layers.push(Layer::new_overlay(
            [96.0, 20.0],
            "not png".into(),
            0.5,
            "x".into(),
            50.0,
        ));
        p.layers.push(Layer::new_overlay(
            [96.0, 20.0],
            String::new(),
            0.5,
            "y".into(),
            -1.0,
        ));
        sanitize(&mut p);
        assert!(p.layers.is_empty());
    }

    #[test]
    fn layer_meta_stays_in_step() {
        let mut p = Project::default();
        for k in 0..3 {
            p.layers
                .push(Layer::new_title(format!("{k}"), [0.5, 0.5], 0.0));
        }
        p.meta_mut(2).name = "Third".into();
        p.swap_layers(1, 2);
        assert_eq!(p.meta(1).name, "Third");
        p.remove_layer(0);
        assert_eq!(p.meta(0).name, "Third");
        p.insert_layer(
            0,
            Layer::new_title("x".into(), [0.5, 0.5], 0.0),
            LayerMeta {
                hidden: true,
                ..Default::default()
            },
        );
        assert!(p.hidden(0) && p.meta(1).name == "Third");
    }

    #[test]
    fn negative_audio_length_is_dropped_on_load() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.omv");
        let mut p = Project::default();
        p.audio.push(AudioClip {
            asset_ref: None, speed: 1.0, path: "a.mp3".into(), start: 0.0, volume: 1.0,
            length: -1.0, name: String::new(), trim: 0.5, used: 0.0, fade_in: 0.0, fade_out: 0.0, track: 0,
        });
        std::fs::write(&path, serde_json::to_string(&p).unwrap()).unwrap();
        assert!(load(&path).unwrap().audio.is_empty());
    }

    #[test]
    fn audio_tracks_fill_gaps_and_compact() {
        let mut p = Project::default();
        let clip = |start, track| AudioClip {
            asset_ref: None,
            speed: 1.0,
            path: "a.mp3".into(),
            start,
            volume: 1.0,
            length: 5.0,
            name: String::new(),
            trim: 0.0,
            used: 0.0,
            fade_in: 0.0,
            fade_out: 0.0,
            track,
        };
        assert_eq!(p.free_track(0.0, 5.0), 0);
        p.audio.push(clip(0.0, 0));
        assert_eq!(
            p.free_track(5.0, 9.0),
            0,
            "after the first clip on the same row"
        );
        assert_eq!(p.free_track(4.0, 9.0), 1, "overlaps, so a new row");
        p.audio.push(clip(0.0, 3));
        assert_eq!(p.audio_tracks(), 4);
        p.compact_tracks();
        assert_eq!(
            (p.audio[0].track, p.audio[1].track, p.audio_tracks()),
            (0, 1, 2)
        );
    }

    #[test]
    fn content_end_follows_the_longest_item() {
        let mut p = Project::default();
        assert_eq!(content_end(&p), None);
        let clip = |used| AudioClip {
            asset_ref: None,
            speed: 1.0,
            path: "a.mp3".into(),
            start: 2.0,
            volume: 1.0,
            length: 180.0,
            name: String::new(),
            trim: 10.0,
            used,
            fade_in: 0.0,
            fade_out: 0.0,
            track: 0,
        };
        p.audio.push(clip(0.0));
        assert_eq!(
            content_end(&p),
            Some(172.0),
            "2 s in, 170 s after a 10 s trim"
        );
        p.audio[0] = clip(118.0);
        assert_eq!(content_end(&p), Some(120.0), "cut to 118 s");
        p.layers.push(Layer::new_title("t".into(), [0.5, 0.5], 0.0));
        assert_eq!(content_end(&p), Some(120.0));
    }

    #[test]
    fn routes_without_line_ends_still_load() {
        let mut v =
            serde_json::to_value(Layer::new_route(vec![[0.0, 0.0], [1.0, 1.0]], false)).unwrap();
        for k in ["start_cap", "end_cap", "cap_size"] {
            v.as_object_mut().unwrap().remove(k);
        }
        let Layer::Route {
            start_cap,
            end_cap,
            cap_size,
            ..
        } = serde_json::from_value(v).unwrap()
        else {
            panic!()
        };
        assert_eq!(
            (start_cap.shape, end_cap.shape, cap_size),
            (CapShape::None, CapShape::None, 3.0)
        );
    }

    #[test]
    fn text_styles_load_with_defaults_and_stay_in_range() {
        let l: Layer = serde_json::from_str(
            r#"{"kind":"Marker","pos":[96,20],"label":"A","color":[255,0,0,255],"appear":0.0}"#,
        )
        .unwrap();
        let Layer::Marker {
            label_style,
            label_size,
            ..
        } = &l
        else {
            panic!()
        };
        assert_eq!((label_style, *label_size), (&TextStyle::default(), 22.0));
        let mut st = TextStyle {
            weight: 1234,
            word: f32::NAN,
            line: 9.0,
            ..Default::default()
        };
        st.clean();
        assert_eq!((st.weight, st.word, st.line), (900, 0.0, 3.0));
    }

    #[test]
    fn footage_region_coordinates_are_tagged_and_not_geographically_clamped() {
        let mut r = Region::new(
            "Footage".into(),
            vec![[0.1, 90.0], [0.3, 90.0], [0.3, 91.0]],
        );
        r.footage = Some(crate::footage_region::Space::Track);
        let mut project = Project {
            layers: vec![Layer::Region(r.clone())],
            ..Default::default()
        };
        sanitize(&mut project);
        let Layer::Region(clean) = &project.layers[0] else {
            panic!()
        };
        assert_eq!(clean.points, r.points);
        let mut legacy = serde_json::to_value(Region::new(
            "Old map".into(),
            vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]],
        ))
        .unwrap();
        legacy.as_object_mut().unwrap().remove("footage");
        let legacy: Region = serde_json::from_value(legacy).unwrap();
        assert!(legacy.footage.is_none());
        r.points = vec![[0.0, 0.0], [1.0, 1.0], [0.0, 1.0], [1.0, 0.0]];
        project.layers = vec![Layer::Region(r)];
        sanitize(&mut project);
        assert!(project.layers.is_empty());
    }

    #[test]
    fn legacy_arrow_keeps_map_endpoints_and_safe_transforms() {
        let mut saved = serde_json::to_value(Layer::new_arrow([0.0, 0.0], [1.0, 1.0])).unwrap();
        for field in ["screen", "scale", "rotation"] {
            saved.as_object_mut().unwrap().remove(field);
        }
        let layer: Layer = serde_json::from_value(saved).unwrap();
        let Layer::Arrow {
            screen,
            scale,
            rotation,
            ..
        } = &layer
        else {
            panic!()
        };
        assert_eq!((*screen, *scale, *rotation), (None, 1.0, 0.0));
        let mut project = Project {
            layers: vec![layer],
            ..Default::default()
        };
        if let Layer::Arrow {
            screen,
            scale,
            rotation,
            ..
        } = &mut project.layers[0]
        {
            *screen = Some([[f32::NAN, 0.0], [1.0, 1.0]]);
            *scale = f32::NAN;
            *rotation = f32::INFINITY;
        }
        sanitize(&mut project);
        let Layer::Arrow {
            screen,
            scale,
            rotation,
            ..
        } = &project.layers[0]
        else {
            panic!()
        };
        assert_eq!((*screen, *scale, *rotation), (None, 1.0, 0.0));
    }

    #[test]
    fn legacy_callout_keeps_map_pin_and_safe_transform_defaults() {
        let mut saved =
            serde_json::to_value(Layer::new_callout_from(&CALLOUTS[0], [2.0, 3.0])).unwrap();
        for field in ["screen_anchor", "scale", "rotation"] {
            saved.as_object_mut().unwrap().remove(field);
        }
        let layer: Layer = serde_json::from_value(saved).unwrap();
        let Layer::Callout {
            screen_anchor,
            scale,
            rotation,
            ..
        } = &layer
        else {
            panic!()
        };
        assert_eq!((*screen_anchor, *scale, *rotation), (None, 1.0, 0.0));
        let mut project = Project {
            layers: vec![layer],
            ..Default::default()
        };
        if let Layer::Callout {
            screen_anchor,
            scale,
            rotation,
            ..
        } = &mut project.layers[0]
        {
            *screen_anchor = Some([f32::NAN, 0.0]);
            *scale = -2.0;
            *rotation = f32::INFINITY;
        }
        sanitize(&mut project);
        let Layer::Callout {
            screen_anchor,
            scale,
            rotation,
            ..
        } = &project.layers[0]
        else {
            panic!()
        };
        assert_eq!(*screen_anchor, None);
        assert!(*scale > 0.0);
        assert_eq!(*rotation, 0.0);
    }

    #[test]
    fn chart_diagram_types_load_and_keep_their_typed_data() {
        let mut layer = serde_json::to_value(Layer::new_chart([0.5, 0.5], [0.62, 0.4])).unwrap();
        for (kind, diagram) in [
            (
                "Organization",
                serde_json::json!({"organization":{"boxes":[{"text":"Studio","depth":0},{"text":"Design","depth":1}]}}),
            ),
            (
                "Calendar",
                serde_json::json!({"calendar":{"year":2024,"month":2,"marks":[{"year":2024,"month":2,"day":29,"colour":2}]}}),
            ),
        ] {
            layer["chart_type"] = serde_json::json!(kind);
            layer["diagram"] = diagram;
            let decoded: Layer = serde_json::from_value(layer.clone()).unwrap();
            let value = serde_json::to_value(decoded).unwrap();
            assert_eq!(value["chart_type"], kind);
            if kind == "Organization" {
                assert_eq!(
                    value["diagram"]["organization"]["boxes"][1]["text"],
                    "Design"
                );
            } else {
                assert_eq!(value["diagram"]["calendar"]["marks"][0]["day"], 29);
            }
        }
    }

    #[test]
    fn chart_transform_defaults_and_invalid_values_are_safe() {
        let mut saved = serde_json::to_value(Layer::new_chart([0.5, 0.5], [0.4, 0.3])).unwrap();
        saved.as_object_mut().unwrap().remove("scale");
        saved.as_object_mut().unwrap().remove("rotation");
        let layer: Layer = serde_json::from_value(saved).unwrap();
        let Layer::Chart {
            scale, rotation, ..
        } = &layer
        else {
            panic!()
        };
        assert_eq!((*scale, *rotation), (1.0, 0.0));
        let mut project = Project {
            layers: vec![layer],
            ..Default::default()
        };
        if let Layer::Chart {
            scale, rotation, ..
        } = &mut project.layers[0]
        {
            *scale = f32::NAN;
            *rotation = f32::INFINITY;
        }
        sanitize(&mut project);
        let Layer::Chart {
            scale, rotation, ..
        } = project.layers[0]
        else {
            panic!()
        };
        assert_eq!((scale, rotation), (1.0, 0.0));
    }

    #[test]
    fn chart_data_is_kept_in_shape_on_load() {
        let mut p = Project::default();
        let mut c = Layer::new_chart([0.5, 0.5], [0.4, 0.3]);
        if let Layer::Chart {
            series, highlight, ..
        } = &mut c
        {
            series[0].values = vec![1.0, f32::NAN];
            *highlight = 99;
        }
        p.layers.push(c);
        sanitize(&mut p);
        let Layer::Chart {
            series,
            highlight,
            labels,
            ..
        } = &p.layers[0]
        else {
            panic!()
        };
        assert_eq!(series[0].values, vec![1.0, 0.0, 0.0, 0.0]);
        assert_eq!(*highlight, labels.len() - 1);
    }

    #[test]
    fn callouts_saved_before_the_library_still_load() {
        let json = r#"{"kind":"Callout","pos":[96,20],"offset":[140,-110],"title":"Gate","text":"","style":"Tag","anim":"Pop","fill":[24,24,27,230],"text_color":[255,255,255,255],"accent":[245,185,66,255],"border":2.0,"size":30.0,"start":0.0,"end":5.0}"#;
        let l: Layer = serde_json::from_str(json).unwrap();
        let Layer::Callout {
            style,
            leader,
            dot,
            loop_fx,
            speed,
            chip,
            photo,
            ..
        } = l
        else {
            panic!()
        };
        assert_eq!(
            (
                style,
                leader,
                dot,
                loop_fx,
                speed,
                chip.as_str(),
                &*photo
            ),
            (
                CalloutStyle::Tag,
                Leader::Straight,
                Dot::Circle,
                true,
                1.0,
                "",
                ""
            )
        );
    }

    #[test]
    fn every_callout_preset_is_named_and_every_group_has_one() {
        let names: std::collections::HashSet<_> = CALLOUTS.iter().map(|p| p.name).collect();
        assert_eq!(names.len(), CALLOUTS.len(), "names are unique");
        for g in CalloutGroup::ALL {
            assert!(CALLOUTS.iter().any(|p| p.style.group() == g), "{g:?}");
        }
    }

    #[test]
    fn restyle_keeps_texts_and_photo() {
        let mut l = Layer::new_callout_from(&CALLOUTS[1], [96.0, 20.0]);
        if let Layer::Callout { title, photo, .. } = &mut l {
            (*title, *photo) = ("Mine".into(), "abc".into());
        }
        let gold = CALLOUTS
            .iter()
            .find(|p| p.style == CalloutStyle::GfBelow)
            .unwrap();
        l.restyle_callout(gold);
        let Layer::Callout {
            title,
            photo,
            style,
            accent,
            ..
        } = l
        else {
            panic!()
        };
        assert_eq!(
            (title.as_str(), &*photo, style, accent),
            ("Mine", "abc", CalloutStyle::GfBelow, gold.accent)
        );
    }

    #[test]
    fn titles_saved_before_text_boxes_still_load() {
        let l: Layer = serde_json::from_str(
            r#"{"kind":"Title","text":"Yangon","pos":[0.5,0.2],"size":56.0,"start":0.0,"end":4.0}"#,
        )
        .unwrap();
        let Layer::Title {
            width,
            font,
            color,
            outline,
            background,
            align,
            anim,
            ..
        } = l
        else {
            panic!()
        };
        assert_eq!(
            (
                width,
                font.as_str(),
                color,
                outline,
                background,
                align,
                anim
            ),
            (
                0.0,
                "",
                [255; 4],
                0.0,
                [0; 4],
                TextAlign::Center,
                TextAnim::Fade
            )
        );
    }

    #[test]
    fn map_borders_and_roads_show_unless_hidden() {
        let old: Project = serde_json::from_str("{}").unwrap();
        assert!(old.map_borders && old.map_roads);
        assert!(old.satellite_countries && !old.satellite_states && !old.satellite_roads);
        let changed = Project { satellite_countries: false, satellite_states: true,
            satellite_roads: true, ..Project::default() };
        let saved: Project = serde_json::from_slice(&serde_json::to_vec(&changed).unwrap()).unwrap();
        assert!(!saved.satellite_countries && saved.satellite_states && saved.satellite_roads);
        assert!(!serde_json::to_string(&old).unwrap().contains("map_borders"));
        let hidden = Project { map_borders: false, map_roads: false, ..Project::default() };
        let back: Project = serde_json::from_str(&serde_json::to_string(&hidden).unwrap()).unwrap();
        assert!(!back.map_borders && !back.map_roads);
    }

    #[test]
    fn markers_saved_before_borders_still_load() {
        let l: Layer = serde_json::from_str(r#"{"kind":"Marker","pos":[96,20],"label":"Yangon","color":[255,0,0,255],"appear":0.0}"#).unwrap();
        let Layer::Marker {
            opacity,
            border,
            border_color,
            border_style,
            size,
            icon,
            anim,
            ..
        } = l
        else {
            panic!()
        };
        assert_eq!(
            (
                opacity,
                border,
                border_color,
                border_style,
                size,
                icon.as_str()
            ),
            (1.0, 2.0, [255; 4], LineStyle::Solid, 90.0, "")
        );
        assert_eq!(anim, MarkerAnim::None);
    }

    #[test]
    fn popups_saved_before_pins_still_load() {
        let json = r#"{"kind":"Popup","pos":[1.0,2.0],"png_base64":"","title":"t","caption":"","width":400.0,"start":0.0,"end":4.0}"#;
        let l: Layer = serde_json::from_str(json).unwrap();
        assert!(
            matches!(l, Layer::Popup { ref pin, collapsed: false, .. } if pin == POPUP_PINS[0].0)
        );
    }

    #[test]
    fn old_files_load() {
        let p: Project = serde_json::from_str(r#"{"duration":5.0}"#).unwrap();
        assert_eq!(p.duration, 5.0);
        assert!(p.labels);
    }

    #[test]
    fn sizes_even_and_4k() {
        assert_eq!(es(Aspect::Landscape, 2160).size(), [3840, 2160]);
        assert_eq!(es(Aspect::Portrait, 1080).size(), [1080, 1920]);
        assert_eq!(es(Aspect::Square, 720).size(), [720, 720]);
        for a in [Aspect::Landscape, Aspect::Portrait, Aspect::Square] {
            for s in [720, 1080, 1440, 2160] {
                let [w, h] = es(a, s).size();
                assert!(w % 2 == 0 && h % 2 == 0);
            }
        }
    }

    #[test]
    fn gif_clamped() {
        let e = ExportSettings {
            aspect: Aspect::Square,
            short_side: 2160,
            fps: 60,
            gif_fps: None,
            format: Format::Gif,
        };
        assert_eq!(e.size(), [720, 720]);
    }

    #[test]
    fn glyphs_and_blur() {
        assert_eq!(
            IconKind::Plane.glyph(),
            Some("\u{E002}"),
            "Phosphor airplane"
        );
        assert_eq!(IconKind::Text { text: "x".into() }.glyph(), None);
        assert_eq!(MotionBlur::Strong.samples(), 16);
        assert_eq!(MapStyle::Streets.labels_url(), None);
        assert_eq!(
            (MapStyle::Dark.max_zoom(), MapStyle::Satellite.max_zoom()),
            (16, 19)
        );
    }
}

#[cfg(test)]
mod duration_reach_tests {
    use super::*;

    #[test]
    fn auto_length_has_no_ceiling_and_follows_the_last_camera_stop() {
        let mut p = Project {
            auto_duration: true,
            ..Default::default()
        };
        assert!(reach(&p).is_infinite());
        let cam = Camera {
            center: [100.0, 10.0],
            zoom: 4.0,
            bearing: 0.0,
            pitch: 0.0,
        };
        p.stops.push(CameraStop {
            t: 900.0,
            hold: 2.0,
            ease: Ease::InOut,
            cam,
            style: None,
            labels: None,
            dim: 0.0,
            transition: Default::default(),
            zoom_delay: 0.0,
            zoom_dur: None,
            camera_phase: None,
        });
        assert_eq!(content_end(&p), Some(902.0));
        p.auto_duration = false;
        p.duration = 30.0;
        assert_eq!(reach(&p), 30.0);
    }
}
