use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Read},
    path::PathBuf,
};

pub mod clippings;
pub mod comments;
pub mod demographics;
mod editor;
pub mod facebook;
pub mod follow;
pub mod history;
pub mod intro;
pub mod money;
pub mod newspaper_highlight;
pub mod notification;
pub mod phone_chat;
pub mod profiles;
mod render;
pub mod roll;
pub mod search;
pub mod subscribe;
pub mod website;
pub use editor::{controls, gallery_body, position_controls, save_controls};
pub use render::paint;
#[cfg(test)]
mod tests;

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Variant {
    #[default]
    Metric,
    Newspaper,
    Rolling,
    Comments,
    Subscribe,
    CompactNotification,
    PhoneNotification,
    Search,
    Follow,
    Facebook,
    Website,
    History,
    Clippings,
    NewspaperHighlight,
    Money,
    Demographics,
    PhoneChat,
    SocialProfile,
    Intro,
}
impl Variant {
    pub fn label(self) -> &'static str {
        match self {
            Self::Intro => "Opening intro",
            Self::SocialProfile => "Social profile",
            Self::PhoneChat => "Phone Chat",
            Self::Demographics => "Demographics",
            Self::Money => "Money Rain",
            Self::NewspaperHighlight => "Newspaper Highlight",
            Self::Clippings => "Consecutive newspapers",
            Self::History => "History timeline",
            Self::Website => "Website button",
            Self::Facebook => "Facebook page follow",
            Self::Follow => "TikTok follow",
            Self::Search => "Google search box",
            Self::Metric => "Dark metric card",
            Self::Newspaper => "Newspaper push-in",
            Self::Rolling => "Rolling counter",
            Self::Comments => "Comment pop-up",
            Self::Subscribe => "Subscribe card",
            Self::CompactNotification => "Compact iOS notification",
            Self::PhoneNotification => "Phone notification",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Block {
    pub scale: f32,
    pub x: f32,
    pub y: f32,
}
impl Default for Block {
    fn default() -> Self {
        Self {
            scale: 1.,
            x: 0.,
            y: 0.,
        }
    }
}
impl Block {
    fn clean(&mut self) {
        for (v, min, max, fallback) in [
            (&mut self.scale, 0.2, 3., 1.),
            (&mut self.x, -50., 50., 0.),
            (&mut self.y, -50., 50., 0.),
        ] {
            *v = if v.is_finite() {
                v.clamp(min, max)
            } else {
                fallback
            };
        }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Metric {
    pub brand: String,
    pub label: String,
    pub tagline: String,
    pub target: String,
    pub unit: String,
    pub prefix: String,
    pub first_year: String,
    pub last_year: String,
    pub event: String,
    pub description: String,
    pub stamp: String,
    pub caption: String,
    pub source: String,
    pub accent: [u8; 3],
    pub value_block: Block,
    pub tagline_block: Block,
    pub event_block: Block,
}
impl Default for Metric {
    fn default() -> Self {
        Self {
            brand: "FIELD NOTES".into(),
            label: "MOBILITY SURVEY".into(),
            tagline: "Weekend rail journeys".into(),
            target: "4.2".into(),
            unit: "M".into(),
            prefix: String::new(),
            first_year: "2016".into(),
            last_year: "2026".into(),
            event: "New service".into(),
            description: "The coast line opens\nWeekend trains now reach the harbour.".into(),
            stamp: "4.2M".into(),
            caption: "journeys this year".into(),
            source: "Source | illustrative data".into(),
            accent: [255, 90, 31],
            value_block: Default::default(),
            tagline_block: Default::default(),
            event_block: Default::default(),
        }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Paper {
    pub name: String,
    pub date: String,
    pub edition: String,
    pub section: String,
    pub headline: String,
    pub byline: String,
    pub body: String,
    pub phrase: String,
    pub accent: [u8; 3],
    pub headline_block: Block,
    pub body_block: Block,
}
impl Default for Paper {
    fn default() -> Self {
        Self {
        name:"The City Ledger".into(), date:"Saturday, June 6".into(), edition:"Harbour edition".into(),
        section:"TRANSPORT".into(), headline:"The first train back to the harbour".into(), byline:"Mara Ellis | June 6 | 2 min read".into(),
        body:"At nine on Saturday morning the station clock started again. For the first time in years, passengers could ride all the way to the water. The old ticket window opened onto a platform full of families.".into(),
        phrase:"ride all the way to the water".into(), accent:[242,239,42], headline_block:Default::default(), body_block:Default::default(),
    }
    }
}
#[derive(Default, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Scene {
    pub variant: Variant,
    pub metric: Metric,
    pub paper: Paper,
    pub roll: roll::Roll,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comments: Option<comments::Comments>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subscribe: Option<subscribe::Card>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notification: Option<notification::Notice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub search: Option<search::SearchBox>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follow: Option<follow::Follow>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub facebook: Option<facebook::Page>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub website: Option<website::Button>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub history: Option<history::History>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clippings: Option<clippings::Clippings>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub newspaper_highlight: Option<newspaper_highlight::Highlight>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub money: Option<money::Money>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub demographics: Option<demographics::Demographics>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phone_chat: Option<phone_chat::Chat>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<profiles::Profile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub intro: Option<intro::Intro>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset_position: Option<[f32; 2]>,
    /// templates without their own placement: share of the frame they draw into, percent (none = 100)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<f32>,
    /// the same templates: width as a multiple of their natural width at that size (none = 1)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stretch: Option<f32>,
}
/// A card's horizontal design coordinate once it is `extra` design units wider: parts left of
/// `band` stay, parts right of it move with the right edge, and the band (the text) grows.
pub fn stretch_x(x: f32, band: [f32; 2], extra: f32) -> f32 {
    let [a, b] = band;
    if x <= a {
        x
    } else if x >= b {
        x + extra
    } else {
        a + (x - a) * (b - a + extra) / (b - a)
    }
}

/// Widest a frame template may stretch: the drag, load cleaning and drawing share this limit.
pub const MAX_STRETCH: f32 = 5.0;

/// The frame a template without its own placement draws into: `size` percent of `frame`,
/// placed so the template's position stays where it was.
pub fn sized_frame(frame: egui::Rect, pos: [f32; 2], size: Option<f32>, stretch: Option<f32>) -> egui::Rect {
    let k = size.unwrap_or(100.0).clamp(1.0, 100.0) / 100.0;
    let center = frame.lerp_inside(pos);
    let size = frame.size() * k * egui::vec2(stretch.unwrap_or(1.0).clamp(0.2, MAX_STRETCH), 1.0);
    egui::Rect::from_min_size(center - egui::vec2(pos[0] * size.x, pos[1] * size.y), size)
}

impl Scene {
    pub fn money_rain(&self) -> Option<&money::Money> {
        self.money
            .as_ref()
            .filter(|_| self.variant == Variant::Money)
    }

    pub fn is_newspaper_montage(&self) -> bool {
        matches!(
            self.variant,
            Variant::Clippings | Variant::NewspaperHighlight
        )
    }

    /// Whether side handles can stretch this template wider: the frame templates and the cards
    /// with a text band between fixed parts. Phones, round avatars and full scenes keep their shape.
    pub fn stretches(&self) -> bool {
        match self.variant {
            Variant::Subscribe
            | Variant::Facebook
            | Variant::Website
            | Variant::Search
            | Variant::CompactNotification
            | Variant::SocialProfile
            | Variant::Demographics => true,
            Variant::Money => false,
            _ => self.placement().is_none(),
        }
    }

    /// The current width stretch, from the card's placement or the frame template's own field.
    pub fn stretch(&self) -> f32 {
        match self.placement() {
            Some((tracks, _)) => tracks.stretch,
            None => self.stretch,
        }
        .unwrap_or(1.0)
    }

    pub fn placement_tracks(&self) -> Option<&crate::keyframes::TransformTracks> {
        self.placement().map(|(tracks, _)| tracks)
    }
    /// Placement tracks and the base size (percent of the frame) they animate.
    pub fn placement(&self) -> Option<(&crate::keyframes::TransformTracks, f32)> {
        match self.variant {
            Variant::Intro => self.intro.as_ref().map(|n| (&n.tracks, n.width)),
            Variant::SocialProfile => self.profile.as_ref().map(|n| (&n.tracks, n.width)),
            Variant::PhoneChat => self.phone_chat.as_ref().map(|n| (&n.tracks, n.width)),
            Variant::Demographics => self.demographics.as_ref().map(|n| (&n.tracks, n.width)),
            Variant::NewspaperHighlight => self.newspaper_highlight.as_ref().map(|n| (&n.tracks, n.scene_size)),
            Variant::Clippings => self.clippings.as_ref().map(|n| (&n.tracks, n.scene_size)),
            Variant::Website => self.website.as_ref().map(|b| (&b.tracks, b.width)),
            Variant::Facebook => self.facebook.as_ref().map(|f| (&f.tracks, f.width)),
            Variant::Follow => self.follow.as_ref().map(|f| (&f.tracks, f.width)),
            Variant::Search => self.search.as_ref().map(|s| (&s.tracks, s.width)),
            Variant::Subscribe => self.subscribe.as_ref().map(|c| (&c.tracks, c.width)),
            Variant::CompactNotification | Variant::PhoneNotification => {
                self.notification.as_ref().map(|n| (&n.tracks, n.width))
            }
            _ => None,
        }
    }
    pub fn placement_mut(&mut self) -> Option<(&mut crate::keyframes::TransformTracks, &mut f32)> {
        match self.variant {
            Variant::Intro => self.intro.as_mut().map(|n| (&mut n.tracks, &mut n.width)),
            Variant::SocialProfile => self.profile.as_mut().map(|n| (&mut n.tracks, &mut n.width)),
            Variant::PhoneChat => self
                .phone_chat
                .as_mut()
                .map(|n| (&mut n.tracks, &mut n.width)),
            Variant::Demographics => self
                .demographics
                .as_mut()
                .map(|n| (&mut n.tracks, &mut n.width)),
            Variant::NewspaperHighlight => self
                .newspaper_highlight
                .as_mut()
                .map(|n| (&mut n.tracks, &mut n.scene_size)),
            Variant::Clippings => self
                .clippings
                .as_mut()
                .map(|n| (&mut n.tracks, &mut n.scene_size)),
            Variant::Website => self.website.as_mut().map(|b| (&mut b.tracks, &mut b.width)),
            Variant::Facebook => self
                .facebook
                .as_mut()
                .map(|f| (&mut f.tracks, &mut f.width)),
            Variant::Follow => self.follow.as_mut().map(|f| (&mut f.tracks, &mut f.width)),
            Variant::Search => self.search.as_mut().map(|s| (&mut s.tracks, &mut s.width)),
            Variant::Subscribe => self
                .subscribe
                .as_mut()
                .map(|c| (&mut c.tracks, &mut c.width)),
            Variant::CompactNotification | Variant::PhoneNotification => self
                .notification
                .as_mut()
                .map(|n| (&mut n.tracks, &mut n.width)),
            _ => None,
        }
    }
    pub fn subscription(&self) -> Option<&subscribe::Card> {
        self.subscribe
            .as_ref()
            .filter(|_| self.variant == Variant::Subscribe)
    }
    pub fn label(&self) -> &'static str {
        if self.variant == Variant::Intro {
            return self
                .intro
                .as_ref()
                .map_or("Opening intro", |i| i.style.label());
        }
        if self.variant == Variant::SocialProfile {
            return self
                .profile
                .as_ref()
                .map_or("Social profile", |p| p.platform.label());
        }
        if self.variant == Variant::Comments {
            return self
                .comments
                .as_ref()
                .map_or("Comment pop-up", |c| c.platform.title());
        }
        if self.variant != Variant::Rolling {
            return self.variant.label();
        }
        match self.roll.kind {
            roll::Kind::Number => "Rolling number",
            roll::Kind::Weekday => "Rolling weekday",
            roll::Kind::Month => "Rolling month",
        }
    }
    pub fn layer(mut self) -> crate::project::Layer {
        let end = if let Some(intro) = self
            .intro
            .as_ref()
            .filter(|_| self.variant == Variant::Intro)
        {
            intro.style.duration()
        } else if self.variant == Variant::Rolling {
            3.
        } else if matches!(
            self.variant,
            Variant::Comments
                | Variant::Subscribe
                | Variant::CompactNotification
                | Variant::PhoneNotification
                | Variant::Search
                | Variant::Follow
                | Variant::Facebook
                | Variant::Website
                | Variant::History
                | Variant::Clippings
                | Variant::NewspaperHighlight
                | Variant::Money
                | Variant::Demographics
                | Variant::PhoneChat
                | Variant::SocialProfile
        ) {
            4.
        } else {
            5.
        };
        let pos = self.preset_position.take().unwrap_or([0.5, 0.5]);
        crate::project::Layer::Template {
            content: Box::new(self),
            pos,
            start: 0.,
            end,
        }
    }
    pub fn accent(&self) -> [u8; 3] {
        match self.variant {
            Variant::Intro => self.intro.as_ref().map_or([114, 194, 245], |i| i.accent),
            Variant::SocialProfile => self.profile.as_ref().map_or([59, 130, 246], |p| p.primary),
            Variant::PhoneChat => self
                .phone_chat
                .as_ref()
                .map_or([0, 122, 255], |c| c.outgoing),
            Variant::Demographics => [114, 201, 237],
            Variant::Money => self.money.as_ref().map_or([94, 161, 112], |m| m.accent()),
            Variant::NewspaperHighlight => self
                .newspaper_highlight
                .as_ref()
                .map_or([243, 215, 89], |n| [n.marker[0], n.marker[1], n.marker[2]]),
            Variant::Clippings => self.clippings.as_ref().map_or([255, 214, 61], |n| {
                [n.highlight[0], n.highlight[1], n.highlight[2]]
            }),
            Variant::History => [204, 159, 64],
            Variant::Website => self.website.as_ref().map_or([211, 173, 58], |b| b.color),
            Variant::Facebook => self
                .facebook
                .as_ref()
                .map_or([8, 102, 255], |f| f.message_color),
            Variant::Follow => self.follow.as_ref().map_or([254, 44, 85], |f| f.badge),
            Variant::Search => self.search.as_ref().map_or([255; 3], |s| s.word_color),
            Variant::Metric => self.metric.accent,
            Variant::Newspaper => self.paper.accent,
            Variant::Rolling => self.roll.color,
            Variant::Comments => [80, 156, 201],
            Variant::CompactNotification | Variant::PhoneNotification => {
                self.notification.as_ref().map_or([52, 199, 89], |n| n.icon)
            }
            Variant::Subscribe => self.subscription().map_or([230, 33, 23], |c| c.button),
        }
    }
    pub fn clean(&mut self) {
        self.roll.clean();
        self.stretch = self
            .stretch
            .filter(|s| s.is_finite())
            .map(|s| s.clamp(0.2, MAX_STRETCH));
        if self.variant == Variant::Intro {
            self.intro.get_or_insert_with(Default::default);
        }
        if let Some(intro) = &mut self.intro {
            intro.clean();
        }
        if self.variant == Variant::SocialProfile {
            self.profile.get_or_insert_with(Default::default);
        }
        if let Some(profile) = &mut self.profile {
            profile.clean();
        }
        if self.variant == Variant::PhoneChat {
            self.phone_chat.get_or_insert_with(Default::default);
        }
        if let Some(c) = &mut self.phone_chat {
            c.clean();
        }
        if self.variant == Variant::Demographics {
            self.demographics.get_or_insert_with(Default::default);
        }
        if let Some(d) = &mut self.demographics {
            d.clean();
        }
        if self.variant == Variant::Money {
            self.money.get_or_insert_with(Default::default);
        }
        if let Some(m) = &mut self.money {
            m.clean();
        }
        if self.variant == Variant::NewspaperHighlight {
            self.newspaper_highlight
                .get_or_insert_with(Default::default);
        }
        if let Some(n) = &mut self.newspaper_highlight {
            n.clean();
        }
        if self.variant == Variant::Clippings {
            self.clippings.get_or_insert_with(Default::default);
        }
        if let Some(clippings) = &mut self.clippings {
            clippings.clean();
        }
        if self.variant == Variant::History {
            self.history.get_or_insert_with(Default::default);
        }
        if let Some(history) = &mut self.history {
            history.clean();
        }
        if self.variant == Variant::Website {
            self.website.get_or_insert_with(Default::default);
        }
        if let Some(button) = &mut self.website {
            button.clean();
        }
        if self.variant == Variant::Facebook {
            self.facebook.get_or_insert_with(Default::default);
        }
        if let Some(page) = &mut self.facebook {
            page.clean();
        }
        if self.variant == Variant::Follow {
            self.follow.get_or_insert_with(Default::default);
        }
        if let Some(f) = &mut self.follow {
            f.clean();
        }
        if self.variant == Variant::Search {
            self.search.get_or_insert_with(Default::default);
        }
        if let Some(s) = &mut self.search {
            clean_placement(&mut s.tracks, &mut s.width, 70.);
        }
        if matches!(
            self.variant,
            Variant::CompactNotification | Variant::PhoneNotification
        ) {
            self.notification
                .get_or_insert_with(|| notification::Notice::for_variant(self.variant));
        }
        if let Some(n) = &mut self.notification {
            n.clean();
        }
        if self.variant == Variant::Subscribe {
            self.subscribe.get_or_insert_with(Default::default);
        }
        if let Some(c) = &mut self.subscribe {
            c.clean();
        }
        self.preset_position = self
            .preset_position
            .filter(|p| p.iter().all(|x| x.is_finite()))
            .map(|p| {
                let range = if self.variant == Variant::Intro {
                    intro::POSITION
                } else {
                    0.0..=1.0
                };
                p.map(|x| x.clamp(*range.start(), *range.end()))
            });
        if self.variant == Variant::Comments {
            self.comments.get_or_insert_with(Default::default);
        }
        if let Some(c) = &mut self.comments {
            c.clean();
        }
        for b in [
            &mut self.metric.value_block,
            &mut self.metric.tagline_block,
            &mut self.metric.event_block,
            &mut self.paper.headline_block,
            &mut self.paper.body_block,
        ] {
            b.clean();
        }
    }
}

fn count(source: &str, phase: f32) -> String {
    let raw = source.trim();
    let fraction = phase.clamp(0., 1.);
    let decimal = raw.contains(',');
    let normalized = raw.replace(',', ".");
    if fraction == 1.
        || !normalized
            .trim_start_matches(['+', '-'])
            .chars()
            .all(|c| c.is_ascii_digit() || c == '.')
    {
        return source.into();
    }
    let Ok(n) = normalized.parse::<f64>() else {
        return source.into();
    };
    let precision = normalized.split_once('.').map_or(0, |(_, s)| s.len());
    if !fraction.is_finite() || !n.is_finite() || precision > 15 {
        return source.into();
    }
    let value = n * f64::from(fraction);
    let value = if value == 0. { 0. } else { value };
    let mut label = if raw.starts_with('+') {
        format!("{value:+.precision$}")
    } else {
        format!("{value:.precision$}")
    };
    if decimal {
        label = label.replace('.', ",");
    }
    label
}

#[derive(Default)]
pub struct Library {
    dir: Option<PathBuf>,
    pub items: Vec<(String, Scene)>,
    pub name: String,
    pub message: String,
}
impl Library {
    const LIMIT: u64 = 32 * 1024 * 1024;

    /// An empty library that saves into `dir`; `open` fills it on a worker at start-up.
    pub fn at(dir: PathBuf) -> Self {
        Self {
            dir: Some(dir),
            ..Default::default()
        }
    }

    /// Takes the templates `loaded` on a worker, keeping any saved here while it ran.
    pub fn merge(&mut self, loaded: Library) {
        if !loaded.message.is_empty() {
            self.message = loaded.message;
        }
        for (name, scene) in loaded.items {
            if !self.items.iter().any(|(n, _)| *n == name) {
                self.items.push((name, scene));
            }
        }
        self.items.sort_by(|a, b| a.0.cmp(&b.0));
    }

    pub fn open(dir: PathBuf) -> io::Result<Self> {
        let mut library = Self {
            dir: Some(dir.clone()),
            ..Default::default()
        };
        let files = match fs::read_dir(dir) {
            Ok(xs) => xs,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(library),
            Err(e) => return Err(e),
        };
        for entry in files {
            let path = entry?.path();
            if path.extension().is_none_or(|ext| ext != "json") {
                continue;
            }
            let mut bytes = Vec::new();
            let loaded = fs::File::open(&path)
                .and_then(|file| file.take(Self::LIMIT + 1).read_to_end(&mut bytes));
            if loaded.is_ok()
                && bytes.len() as u64 <= Self::LIMIT
                && let Ok((name, mut scene)) = serde_json::from_slice::<(String, Scene)>(&bytes)
            {
                scene.clean();
                library.items.push((name, scene));
            } else {
                library.message = format!("Could not load template {}", path.display());
            }
        }
        library.items.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(library)
    }
    pub fn save(&mut self, name: &str, scene: &Scene) -> io::Result<()> {
        let name = name.trim();
        if name.is_empty() {
            return Err(io::Error::other("Enter a template name"));
        }
        let dir = self
            .dir
            .as_ref()
            .ok_or_else(|| io::Error::other("Local template folder unavailable"))?;
        fs::create_dir_all(dir)?;
        let digest: String = Sha256::digest(name.as_bytes())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let dest = dir.join(format!("{digest}.json"));
        let mut temp = tempfile::NamedTempFile::new_in(dir)?;
        let mut snapshot = scene.clone();
        if let Some(video) = snapshot.history.as_mut().and_then(|h| h.video.as_mut()) {
            video.asset_ref = None;
        }
        serde_json::to_writer(temp.as_file_mut(), &(name, &snapshot))?;
        if temp.as_file().metadata()?.len() > Self::LIMIT {
            return Err(io::Error::other("Template exceeds the 32 MiB preset limit"));
        }
        temp.as_file().sync_all()?;
        temp.persist_noclobber(dest).map_err(|e| {
            if e.error.kind() == io::ErrorKind::AlreadyExists {
                io::Error::other("A template with this name already exists")
            } else {
                e.error
            }
        })?;
        self.items.push((name.into(), snapshot));
        self.items.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(())
    }
}

fn load_template_photo(path: &std::path::Path, max_px: u32) -> anyhow::Result<std::sync::Arc<str>> {
    const MAX_BYTES: u64 = 32 * 1024 * 1024;
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)?;
    anyhow::ensure!(bytes.len() as u64 <= MAX_BYTES, "Image file exceeds 32 MiB");
    Ok(crate::import::png_base64(&bytes, max_px)?.into())
}

fn clean_template_photo(photo: &mut Option<std::sync::Arc<str>>, max_px: u32, max_bytes: usize) {
    use base64::Engine as _;
    if let Some(encoded) = photo {
        *photo = (encoded.len() <= max_bytes)
            .then(|| {
                base64::engine::general_purpose::STANDARD
                    .decode(&**encoded)
                    .ok()
            })
            .flatten()
            .and_then(|bytes| crate::import::png_base64(&bytes, max_px).ok())
            .map(Into::into);
    }
}

pub fn retimes_intact(layer: &crate::project::Layer, meta: &crate::project::LayerMeta) -> bool {
    meta.animation_span.is_none()
        && matches!(layer,crate::project::Layer::Template{content,..} if content.placement_tracks().is_some() || content.variant == Variant::History)
}

fn clean_placement(tracks: &mut crate::keyframes::TransformTracks, width: &mut f32, fallback: f32) {
    tracks.normalize_ranges([12., 100.], [0., 1.]);
    for track in [&mut tracks.x, &mut tracks.y, &mut tracks.size] {
        track.keys.retain(|k| (0.0..=1.).contains(&k.time));
    }
    *width = if width.is_finite() {
        width.clamp(12., 100.)
    } else {
        fallback
    };
    // cards only grow, and never past the frame
    tracks.stretch = tracks
        .stretch
        .filter(|s| s.is_finite())
        .map(|s| s.clamp(1., (100. / *width).max(1.)));
}
