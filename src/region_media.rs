//! Screen-space media cards positioned beside projected regions.
use crate::geo::{View, smooth_closed, to_world};
use crate::project::{Placement, Region};
use crate::video::VideoClip;
use egui::{Pos2, Rect, pos2, vec2};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) enum Side {
    Left,
    #[default]
    Right,
    Above,
    Below,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Layout {
    pub side: Side,
    pub width: f32,
    pub gap: f32,
    pub opacity: f32,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            side: Side::Right,
            width: 0.24,
            gap: 20.,
            opacity: 1.,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Card {
    pub video: VideoClip,
    #[serde(flatten)]
    pub layout: Layout,
    offset: f32,
}

impl Card {
    pub fn normalize(&mut self) {
        self.video.normalize();
        self.video.muted = true;
        self.layout.normalize();
        self.offset = finite(self.offset, 0., -86400., 86400.);
    }

    pub fn advance(&mut self, elapsed: f32) {
        self.offset += elapsed;
    }

    pub fn replace(&mut self, video: VideoClip) {
        self.video = video;
        self.offset = 0.;
        self.normalize();
    }

    pub fn source_time(&self, start: f32, time: f32) -> f32 {
        self.video.source_time(start, time + self.offset)
    }
}

fn finite(value: f32, fallback: f32, min: f32, max: f32) -> f32 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        fallback
    }
}

impl Layout {
    pub fn normalize(&mut self) {
        self.width = finite(self.width, 0.24, 0.08, 0.6);
        self.gap = finite(self.gap, 20., 0., 100.);
        self.opacity = finite(self.opacity, 1., 0., 1.);
    }

    pub fn rect(&self, frame: Rect, anchor: Rect, aspect: f32) -> Option<Rect> {
        let anchor = anchor.intersect(frame);
        if !anchor.is_positive() || !aspect.is_finite() || aspect <= 0. {
            return None;
        }
        let gap = self.gap * frame.height() / 1080.;
        let available = |side| match side {
            Side::Left => anchor.left() - frame.left() - gap,
            Side::Right => frame.right() - anchor.right() - gap,
            Side::Above => anchor.top() - frame.top() - gap,
            Side::Below => frame.bottom() - anchor.bottom() - gap,
        };
        let width_limit = |side| match side {
            Side::Left | Side::Right => available(side).min(frame.height() / aspect),
            Side::Above | Side::Below => (available(side) / aspect).min(frame.width()),
        };
        let wanted = frame.width() * self.width;
        let mut side = self.side;
        if width_limit(side) < wanted {
            let best = [Side::Left, Side::Right, Side::Above, Side::Below]
                .into_iter()
                .max_by(|a, b| width_limit(*a).total_cmp(&width_limit(*b)))?;
            if width_limit(best) > width_limit(side) {
                side = best;
            }
        }
        let width = wanted.min(width_limit(side));
        if width < 1. {
            return None;
        }
        let height = width * aspect;
        let x = (anchor.center().x - width / 2.)
            .clamp(frame.left(), (frame.right() - width).max(frame.left()));
        let y = (anchor.center().y - height / 2.)
            .clamp(frame.top(), (frame.bottom() - height).max(frame.top()));
        let position = match side {
            Side::Left => pos2(anchor.left() - gap - width, y),
            Side::Right => pos2(anchor.right() + gap, y),
            Side::Above => pos2(x, anchor.top() - gap - height),
            Side::Below => pos2(x, anchor.bottom() + gap),
        };
        Some(Rect::from_min_size(position, vec2(width, height)))
    }
}

pub(crate) fn active_video(region: &Region, time: f32) -> Option<&Card> {
    let card = region.video_card.as_deref()?;
    (visible(region, time) && side_photo(region).is_none() && card.layout.opacity > 0.)
        .then_some(card)
}

pub(crate) fn side_photo(region: &Region) -> Option<&Layout> {
    region
        .photo_card
        .as_ref()
        .filter(|_| !region.image.is_empty())
}

pub(crate) fn visible(region: &Region, time: f32) -> bool {
    region.surface.is_none()
        && region.weather_kind().is_none()
        && (region.start..region.end).contains(&time)
}

pub(crate) fn map_bounds(
    region: &Region,
    view: &View,
    frame: Rect,
    globe: Option<&crate::globe_region::GlobeClip<'_>>,
) -> Option<Rect> {
    let bounds = match globe {
        Some(globe) => visible_part(
            frame,
            globe
                .project(region, frame)
                .into_iter()
                .map(|p| Rect::from_points(&p.outer)),
        ),
        None => visible_part(
            frame,
            region
                .polygons()
                .enumerate()
                .filter_map(|(index, (ring, _))| {
                    let ring = if index == 0 {
                        smooth_closed(ring, &region.curve)
                    } else {
                        ring.to_vec()
                    };
                    let points = ring.into_iter().map(to_world).collect::<Vec<_>>();
                    let projected = view
                        .project_connected(&points, None)
                        .into_iter()
                        .map(|p| p.map(|p| Pos2::from(p) + frame.min.to_vec2()))
                        .collect::<Option<Vec<_>>>()?;
                    Some(Rect::from_points(&projected))
                }),
        ),
    }?;
    Some(lift(region, frame, bounds))
}

pub(crate) fn screen_bounds(region: &Region, frame: Rect) -> Option<Rect> {
    visible_part(
        frame,
        region.polygons().map(|(ring, _)| {
            let points = ring
                .iter()
                .map(|[x, y]| pos2(*x as f32, *y as f32))
                .collect::<Vec<_>>();
            Rect::from_points(&points)
        }),
    )
    .map(|bounds| lift(region, frame, bounds))
}

fn lift(region: &Region, frame: Rect, bounds: Rect) -> Rect {
    if region.placement == Placement::Lifted {
        bounds.translate(vec2(0., -10. * frame.height() / 1080.))
    } else {
        bounds
    }
}

fn visible_part(frame: Rect, bounds: impl Iterator<Item = Rect>) -> Option<Rect> {
    bounds
        .filter(|bounds| bounds.is_finite())
        .map(|bounds| bounds.intersect(frame))
        .filter(Rect::is_positive)
        .max_by(|a, b| a.area().total_cmp(&b.area()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::{Layer, Project};

    #[test]
    fn side_card_fits_in_portrait_and_falls_back_at_the_frame_edge() {
        let frame = Rect::from_min_size(pos2(11., 17.), vec2(200., 400.));
        let center = Rect::from_min_size(pos2(80., 170.), vec2(50., 70.));
        let card = Layout::default();
        let rect = card.rect(frame, center, 2.).unwrap();
        assert!(rect.left() > center.right());
        assert!(frame.contains_rect(rect));
        assert_eq!(rect.height(), 2. * rect.width());

        let right = center.translate(vec2(81., 0.));
        let rect = card.rect(frame, right, 2.).unwrap();
        assert!(!rect.intersects(right));
        assert!(frame.contains_rect(rect));
        assert!(card.rect(frame, frame, 2.).is_none());
    }

    #[test]
    fn existing_video_card_layout_loads_and_side_photo_temporarily_hides_it() {
        let mut region = Region::new("Yangon".into(), vec![[96., 16.], [97., 16.], [97., 17.]]);
        let previous = serde_json::json!({
            "video": {"path": "source.mp4", "duration": 12.},
            "side": "Above", "width": 0.5, "gap": 42., "opacity": 0.75, "offset": 3.
        });
        region.video_card = Some(Box::new(serde_json::from_value(previous).unwrap()));
        let video = active_video(&region, 1.).unwrap().clone();
        assert_eq!(video.layout.side, Side::Above);
        assert_eq!(video.layout.width, 0.5);
        assert_eq!(video.layout.gap, 42.);
        assert_eq!(video.layout.opacity, 0.75);
        assert_eq!(video.source_time(0., 1.), 4.);

        region.image = "embedded photo".into();
        assert!(side_photo(&region).is_none());
        region.photo_card = Some(Layout::default());
        assert!(side_photo(&region).is_some());
        assert!(active_video(&region, 1.).is_none());
        region.photo_card = None;
        assert_eq!(active_video(&region, 1.), Some(&video));
    }

    #[test]
    fn region_video_keeps_source_time_through_split_trim_and_portable_reload() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("source.mp4");
        std::fs::write(&path, "video fixture for asset relocation").unwrap();
        let mut region = Region::new("Yangon".into(), vec![[96., 16.], [97., 16.], [97., 17.]]);
        region.start = 1.;
        region.end = 7.;
        region.video_card = Some(Box::new(Card {
            video: VideoClip {
                path,
                duration: 12.,
                trim: 1.,
                speed: 2.,
                ..Default::default()
            },
            ..Default::default()
        }));
        let mut project = Project {
            layers: vec![Layer::Region(region)],
            ..Default::default()
        };
        let sample = |project: &Project, index, time| {
            let Layer::Region(region) = &project.layers[index] else {
                panic!()
            };
            active_video(region, time)
                .unwrap()
                .source_time(region.start, time)
        };
        let expected = sample(&project, 0, 4.);
        assert_eq!(expected, 7.);
        assert!(crate::timeline::split_layer(&mut project, 0, 3.));
        assert_eq!(sample(&project, 1, 4.), expected);
        assert!(crate::timeline::trim_before(&mut project, 3.5));
        assert_eq!(sample(&project, 0, 0.5), expected);
        let bundle = dir.path().join("bundle");
        let file = crate::assets::bundle(&project, &bundle.join("project.omv")).unwrap();
        let moved = dir.path().join("moved");
        std::fs::rename(bundle, &moved).unwrap();
        let mut loaded = crate::project::load(&moved.join(file.file_name().unwrap())).unwrap();
        assert_eq!(sample(&loaded, 0, 0.5), expected);
        assert!(
            loaded.layers[0]
                .stored_video_mut()
                .unwrap()
                .path
                .starts_with(moved)
        );
    }
}
