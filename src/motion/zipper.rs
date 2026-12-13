//! A moving zipper reveals the artwork through an opening without stretching its texture.
use super::{
    sections::{Direction, Facet, Piece},
    *,
};
use egui::{Color32, Shape, Stroke};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Finish {
    #[default]
    Silver,
    Gold,
    Matte,
    Copper,
}
impl Finish {
    pub(super) const ALL: [(Self, &'static str); 4] = [
        (Self::Silver, "Silver steel"),
        (Self::Gold, "Gold"),
        (Self::Matte, "Matt black"),
        (Self::Copper, "Copper"),
    ];
    fn color(self) -> Color32 {
        match self {
            Self::Silver => Color32::from_rgb(216, 226, 237),
            Self::Gold => Color32::from_rgb(239, 202, 105),
            Self::Matte => Color32::from_rgb(46, 52, 61),
            Self::Copper => Color32::from_rgb(203, 131, 101),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Zipper {
    pub direction: Direction,
    pub tooth: f32,
    pub spread: f32,
    pub hardware: bool,
    pub color: Finish,
}
impl Default for Zipper {
    fn default() -> Self {
        Self {
            direction: Direction::Right,
            tooth: 1.,
            spread: 1.,
            hardware: true,
            color: Finish::Silver,
        }
    }
}
impl Zipper {
    pub(super) fn normalize(&mut self) {
        self.tooth = bounded(self.tooth, 0.35, 2.5, 1.);
        self.spread = bounded(self.spread, 0.35, 2.5, 1.);
    }

    pub(super) fn frame(self, bounds: Rect, time: f32) -> Opening {
        let axis = self.direction.vector();
        let span = bounds.size().dot(axis).abs();
        let half = bounds.size().dot(axis.rot90()).abs() * 0.5;
        Opening {
            settings: self,
            axis,
            origin: bounds.center() - axis * (span * 0.5),
            span,
            half,
            head: time * 1.32,
            time,
        }
    }
}

pub(super) struct Opening {
    settings: Zipper,
    axis: Vec2,
    origin: Pos2,
    span: f32,
    half: f32,
    head: f32,
    time: f32,
}
impl Opening {
    fn width(&self, u: f32) -> f32 {
        let opening = ((self.head - u) / 0.32).clamp(0., 1.);
        self.half * opening.powf(self.settings.spread.recip())
    }
    fn point(&self, u: f32, lateral: f32) -> Pos2 {
        self.origin + self.axis * (self.span * u) + self.axis.rot90() * lateral
    }

    pub(super) fn pieces(&self) -> Vec<Piece> {
        const STEPS: usize = 32;
        let mut pieces = Vec::new();
        let end = self.head.min(1.);
        for i in 0..STEPS {
            let a = end * i as f32 / STEPS as f32;
            let b = end * (i + 1) as f32 / STEPS as f32;
            let wa = self.width(a);
            let wb = self.width(b);
            let points = [
                self.point(a, -wa),
                self.point(a, wa),
                self.point(b, wb),
                self.point(b, -wb),
            ];
            for indices in [[0, 1, 2], [0, 2, 3]] {
                let tri = indices.map(|i| points[i]);
                let x = tri[1] - tri[0];
                let y = tri[2] - tri[0];
                if (x.x * y.y - x.y * y.x).abs() > 1e-6 {
                    pieces.push(Piece::Facet(Facet {
                        source: tri,
                        target: tri,
                        light: [1.; 3],
                    }));
                }
            }
        }
        pieces
    }

    pub(super) fn overlay(&self) -> Vec<Shape> {
        if !self.settings.hardware {
            return vec![];
        }
        let size = (self.half * 0.13 * self.settings.tooth).clamp(1.4, 14.);
        let shade = (1. - self.time).min(0.22) / 0.22;
        let tint = self.settings.color.color().gamma_multiply(shade);
        let thin = Stroke::new((size * 0.30).max(1.), tint);
        let mut shapes = Vec::new();
        let count = ((self.span / (size * 1.5)).ceil() as usize).clamp(1, 96);
        for i in 0..count {
            let u = (i as f32 + 0.5) / count as f32;
            let w = self.width(u);
            if w >= self.half * 0.98 {
                continue;
            }
            if u <= self.head {
                for side in [-1., 1.] {
                    shapes.push(Shape::line_segment(
                        [
                            self.point(u, w * side),
                            self.point(u, (w + size * 0.6).min(self.half) * side),
                        ],
                        thin,
                    ));
                }
            } else {
                shapes.push(Shape::line_segment(
                    [self.point(u, -size * 0.52), self.point(u, size * 0.52)],
                    thin,
                ));
            }
        }
        if self.head < 1. {
            let head = self.point(self.head, 0.);
            let axis = self.axis * size;
            let side = self.axis.rot90() * size * 0.73;
            shapes.push(Shape::convex_polygon(
                vec![
                    head + axis * 0.75,
                    head + side,
                    head - axis * 1.6,
                    head - side,
                ],
                tint,
                Stroke::new(1., Color32::from_black_alpha((110. * shade) as u8)),
            ));
            shapes.push(Shape::circle_filled(
                head - axis * 0.50,
                size * 0.21,
                Color32::from_black_alpha((180. * shade) as u8),
            ));
        }
        shapes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opening_follows_the_slider_and_reverses_with_direction() {
        let bounds = Rect::from_min_size(egui::pos2(10., 20.), egui::vec2(140., 80.));
        let zipper = Zipper::default();
        let early = zipper.frame(bounds, 0.2);
        let late = zipper.frame(bounds, 0.6);
        assert_eq!(early.width(0.5), 0.);
        assert!(late.width(0.5) > 0.);
        assert!(early.width(0.1) < late.width(0.1));
        assert!(late.width(0.1) <= bounds.height() * 0.5);
        let opposite = Zipper {
            direction: Direction::Left,
            ..zipper
        }
        .frame(bounds, 0.2);
        assert_eq!(opposite.origin, bounds.right_center());
        assert!(opposite.point(0.2, 0.).x > early.point(0.2, 0.).x);
        assert!(
            Zipper {
                hardware: false,
                ..zipper
            }
            .frame(bounds, 0.2)
            .overlay()
            .is_empty()
        );
    }
}
