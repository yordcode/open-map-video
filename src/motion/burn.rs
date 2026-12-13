//! Shared settings and heat profile for the moving film-burn boundary.
use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Origin {
    #[default]
    Left,
    Right,
    Top,
    Bottom,
    Centre,
    Corner,
}
impl Origin {
    pub(super) const ALL: [(Self, &'static str); 6] = [
        (Self::Left, "Left edge"),
        (Self::Right, "Right edge"),
        (Self::Top, "Top edge"),
        (Self::Bottom, "Bottom edge"),
        (Self::Centre, "Outward from centre"),
        (Self::Corner, "Top-left corner"),
    ];
    pub(super) fn axis(self) -> Option<Vec2> {
        match self {
            Self::Left => Some(Vec2::X),
            Self::Right => Some(-Vec2::X),
            Self::Top => Some(Vec2::Y),
            Self::Bottom => Some(-Vec2::Y),
            Self::Centre | Self::Corner => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Flame {
    #[default]
    Real,
    Cyan,
    Green,
    Violet,
}
impl Flame {
    pub(super) const ALL: [(Self, &'static str); 4] = [
        (Self::Real, "Real fire"),
        (Self::Cyan, "Cyan fire"),
        (Self::Green, "Green fire"),
        (Self::Violet, "Violet fire"),
    ];
    pub(super) fn tint(self) -> [u8; 3] {
        match self {
            Self::Real => [255, 108, 22],
            Self::Cyan => [26, 210, 255],
            Self::Green => [104, 241, 38],
            Self::Violet => [192, 70, 255],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub origin: Origin,
    pub raggedness: f32,
    pub width: f32,
    pub brightness: f32,
    pub flame: Flame,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            origin: Origin::Left,
            raggedness: 0.45,
            width: 0.10,
            brightness: 1.,
            flame: Flame::Real,
        }
    }
}
impl Settings {
    pub(super) fn normalize(&mut self) {
        self.raggedness = bounded(self.raggedness, 0., 1., 0.45);
        self.width = bounded(self.width, 0.02, 0.35, 0.10);
        self.brightness = bounded(self.brightness, 0., 2., 1.);
    }
    pub(super) fn front(self, progress: f32) -> f32 {
        // Move the entire ragged, lit band off the art at both ends.
        let reach = self.width + 0.23;
        egui::lerp(-reach..=1. + reach, progress)
    }
    pub(super) fn noise(self, phase: f32) -> f32 {
        self.raggedness
            * (0.070 * (3. * phase + 0.8).sin()
                + 0.035 * (7. * phase + 1.3).sin()
                + 0.021 * (11. * phase - 0.5).sin())
    }
    pub(super) fn bands(self, t: f32, exit: bool) -> [f32; 5] {
        let f = self.front(t);
        if exit {
            [
                f,
                f + self.width * 0.12,
                f + self.width * 0.32,
                f + self.width,
                2.,
            ]
        } else {
            [
                -1.,
                f - self.width,
                f - self.width * 0.32,
                f - self.width * 0.12,
                f,
            ]
        }
    }
    pub(super) fn weights(self, d: f32) -> [f32; 3] {
        let d = d / self.width;
        let coverage = (d / 0.12).clamp(0., 1.);
        let light = ((1. - d) / 0.68).clamp(0., 1.);
        let white = ((0.32 - d) / 0.20).clamp(0., 1.) * self.brightness * 0.58;
        [
            coverage,
            (light * self.brightness - white).clamp(0., 1. - white.min(1.)),
            white.min(1.),
        ]
    }
}
