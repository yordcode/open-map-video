use super::{Style, smooth};
use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, Vec2, vec2};
use std::{f32::consts::TAU, ops::Range};

pub(super) fn paint(
    painter: &Painter,
    center: Pos2,
    scale: f32,
    phase: f32,
    color: Color32,
    style: Style,
) -> Option<Rect> {
    let mut line = Drawing {
        painter,
        center,
        scale,
        phase,
        color,
        bounds: Rect::NOTHING,
    };
    match style {
        Style::GoldenOrbit => line.orbit(),
        Style::CoralRibbon => line.ribbon(),
        Style::OneLine => line.ridges(),
        Style::Blueprint => line.blueprint(),
        Style::LocationReveal => line.location(),
        Style::RiverFlow => line.river(),
        Style::LeafAndHome => line.leaf(),
        Style::GoldenKey => line.key(),
        Style::CityRise => line.city(),
        Style::HeritageArch => line.arch(),
        _ => unreachable!("logo styles use their own artwork"),
    }
    line.bounds.is_positive().then_some(line.bounds)
}

struct Drawing<'a> {
    painter: &'a Painter,
    center: Pos2,
    scale: f32,
    phase: f32,
    color: Color32,
    bounds: Rect,
}
impl Drawing<'_> {
    fn stroke(&mut self, points: &[Vec2], time: Range<f32>, width: f32, strength: f32) {
        let progress = smooth((self.phase - time.start) / (time.end - time.start));
        if progress <= 0. {
            return;
        }
        let segment = reveal(points, progress);
        let visible: Vec<_> = segment
            .into_iter()
            .map(|point| self.center + point * self.scale)
            .collect();
        let width = width * self.scale;
        let bounds = Rect::from_points(&visible).expand(width * 2.5);
        self.bounds = self.bounds.union(bounds);
        for (weight, alpha) in [(4., 0.08), (2.25, 0.19), (1., 1.)] {
            self.painter.add(Shape::line(
                visible.clone(),
                Stroke::new(width * weight, self.color.gamma_multiply(strength * alpha)),
            ));
        }
        if self.phase < time.end
            && let Some(&head) = visible.last()
        {
            let flash = (std::f32::consts::PI * progress).sin() * strength;
            self.painter
                .circle_filled(head, width * 1.35, self.color.gamma_multiply(flash));
            self.painter
                .circle_filled(head, width * 0.63, Color32::WHITE.gamma_multiply(flash));
        }
    }

    fn orbit(&mut self) {
        let travel = vec2(185., 56.);
        self.stroke(
            &ellipse(Vec2::ZERO, travel, 0.14, 1.14, -0.29),
            0.04..0.68,
            4.2,
            1.,
        );
        self.stroke(
            &ellipse(Vec2::ZERO, vec2(145., 53.), 0.57, 1.57, 0.46),
            0.16..0.72,
            2.3,
            0.68,
        );
        self.stroke(
            &ellipse(Vec2::ZERO, vec2(24., 24.), 0.16, 1.16, 0.),
            0.38..0.74,
            3.2,
            0.94,
        );
        for (x, y, size) in [(-132., -68., 14.), (157., 54., 13.)] {
            let star = vec2(x, y);
            self.stroke(
                &[star - vec2(size, 0.), star + vec2(size, 0.)],
                0.53..0.74,
                2.6,
                0.85,
            );
            self.stroke(
                &[star - vec2(0., size), star + vec2(0., size)],
                0.56..0.74,
                2.6,
                0.85,
            );
        }
    }

    fn ribbon(&mut self) {
        let ribbon = chain(&[
            vec2(-217., 45.),
            vec2(-142., -177.),
            vec2(4., 133.),
            vec2(40., -10.),
            vec2(90., -173.),
            vec2(163., -34.),
            vec2(214., 34.),
        ]);
        for (index, (offset, width, opacity)) in
            [(-16., 2.6, 0.58), (0., 6.1, 1.), (16., 2.8, 0.69)]
                .into_iter()
                .enumerate()
        {
            let drift = index as f32 * 0.045;
            let curve = offset_path(&ribbon, offset);
            self.stroke(&curve, (0.04 + drift)..(0.64 + drift), width, opacity);
        }
    }

    fn ridges(&mut self) {
        let trace = [
            vec2(-230., 59.),
            vec2(-175., 59.),
            vec2(-126., -16.),
            vec2(-88., 26.),
            vec2(-8., -88.),
            vec2(81., 39.),
            vec2(116., -6.),
            vec2(169., 59.),
            vec2(230., 59.),
        ];
        self.stroke(&trace, 0.04..0.68, 5., 1.);
        self.stroke(
            &[vec2(-95., 2.), vec2(-9., 1.), vec2(90., 37.)],
            0.43..0.75,
            2.2,
            0.45,
        );
    }

    fn blueprint(&mut self) {
        let square = [
            vec2(-122., 74.),
            vec2(-122., -35.),
            vec2(-18., -80.),
            vec2(122., -36.),
            vec2(122., 74.),
            vec2(-122., 74.),
        ];
        let inset = [
            vec2(-77., 74.),
            vec2(-77., 21.),
            vec2(-14., 21.),
            vec2(-14., 74.),
        ];
        let window = [
            vec2(23., 9.),
            vec2(85., 9.),
            vec2(85., 46.),
            vec2(23., 46.),
            vec2(23., 9.),
        ];
        self.stroke(&square, 0.06..0.58, 4.6, 1.);
        self.stroke(&inset, 0.27..0.65, 3.2, 0.86);
        self.stroke(&window, 0.35..0.69, 3., 0.86);
        self.stroke(&[vec2(-158., 97.), vec2(158., 97.)], 0.17..0.63, 2.3, 0.61);
        self.stroke(
            &[vec2(-156., -61.), vec2(-156., 96.)],
            0.17..0.64,
            2.3,
            0.61,
        );
        for x in [-122., 122.] {
            self.stroke(
                &[vec2(x - 8., 104.), vec2(x + 8., 90.)],
                0.56..0.72,
                2.9,
                0.85,
            );
        }
    }

    fn location(&mut self) {
        let position = vec2(0., 52.);
        for (radius, opacity, delay) in [(158., 0.6, 0.), (105., 0.79, 0.09)] {
            self.stroke(
                &ellipse(position, vec2(radius, radius * 0.25), 0., 1., 0.),
                (0.06 + delay)..(0.53 + delay),
                2.5,
                opacity,
            );
        }
        let marker = chain(&[
            position,
            vec2(-142., -71.),
            vec2(-55., -122.),
            vec2(0., -122.),
            vec2(55., -122.),
            vec2(142., -71.),
            position,
        ]);
        self.stroke(&marker, 0.15..0.72, 5.1, 1.);
        self.stroke(
            &ellipse(vec2(0., -57.), vec2(24., 24.), 0., 1., 0.),
            0.38..0.74,
            3.6,
            0.92,
        );
    }

    fn river(&mut self) {
        let course = chain(&[
            vec2(211., -66.),
            vec2(141., -132.),
            vec2(87., -109.),
            vec2(54., -57.),
            vec2(21., -5.),
            vec2(-13., 30.),
            vec2(-59., 16.),
            vec2(-107., 2.),
            vec2(-155., 25.),
            vec2(-201., 94.),
        ]);
        for (gap, width, opacity, delay) in [
            (-14., 2.8, 0.58, 0.07),
            (0., 5.8, 1., 0.),
            (14., 2.8, 0.74, 0.12),
        ] {
            self.stroke(
                &offset_path(&course, gap),
                (0.045 + delay)..(0.61 + delay),
                width,
                opacity,
            );
        }
        let tributary = chain(&[
            vec2(-217., -46.),
            vec2(-132., -107.),
            vec2(-52., -22.),
            course[45],
        ]);
        self.stroke(&tributary, 0.33..0.73, 3.1, 0.67);
    }

    fn leaf(&mut self) {
        let outline = [
            vec2(-162., 76.),
            vec2(-162., -10.),
            vec2(-56., -80.),
            vec2(64., -4.),
            vec2(64., 76.),
            vec2(7., 76.),
            vec2(7., 28.),
            vec2(-43., 28.),
            vec2(-43., 76.),
            vec2(-162., 76.),
        ];
        self.stroke(&outline, 0.045..0.65, 4.6, 1.);
        let tip = vec2(179., -96.);
        let stem = vec2(80., 66.);
        let leaf = chain(&[
            stem,
            vec2(31., -39.),
            vec2(109., -86.),
            tip,
            vec2(184., -11.),
            vec2(161., 47.),
            stem,
        ]);
        self.stroke(&leaf, 0.27..0.71, 4.2, 0.93);
        self.stroke(
            &chain(&[stem, vec2(107., 18.), vec2(127., -31.), vec2(157., -61.)]),
            0.43..0.76,
            2.6,
            0.74,
        );
    }

    fn key(&mut self) {
        let bow = vec2(-144., -8.);
        self.stroke(
            &ellipse(bow, vec2(63., 62.), 0., 1., 0.),
            0.055..0.55,
            5.1,
            1.,
        );
        self.stroke(
            &ellipse(bow, vec2(31., 31.), 0.5, 1.5, 0.),
            0.28..0.63,
            3.,
            0.77,
        );
        let shaft = [
            vec2(-80., -25.),
            vec2(158., -25.),
            vec2(177., -7.),
            vec2(158., 17.),
            vec2(136., 17.),
            vec2(136., 52.),
            vec2(100., 52.),
            vec2(100., 17.),
            vec2(67., 17.),
            vec2(67., 64.),
            vec2(28., 64.),
            vec2(28., 17.),
            vec2(-83., 17.),
        ];
        self.stroke(&shaft, 0.28..0.73, 4.7, 1.);
        self.stroke(&[vec2(-64., -5.), vec2(144., -5.)], 0.55..0.74, 2.1, 0.55);
    }

    fn city(&mut self) {
        let skyline = [
            vec2(-201., 84.),
            vec2(-201., 10.),
            vec2(-154., 10.),
            vec2(-154., -23.),
            vec2(-101., -23.),
            vec2(-101., 84.),
            vec2(-66., 84.),
            vec2(-66., -56.),
            vec2(-31., -56.),
            vec2(-31., -86.),
            vec2(14., -86.),
            vec2(14., 84.),
            vec2(46., 84.),
            vec2(46., -10.),
            vec2(114., -10.),
            vec2(114., 84.),
            vec2(142., 84.),
            vec2(142., 22.),
            vec2(200., 22.),
            vec2(200., 84.),
        ];
        self.stroke(&[vec2(-229., 84.), vec2(229., 84.)], 0.035..0.40, 3.5, 0.88);
        self.stroke(&skyline, 0.085..0.71, 4.6, 1.);
        for (x, y, delay) in [
            (-134., 1., 0.35),
            (-40., -32., 0.42),
            (70., 11., 0.53),
            (164., 43., 0.58),
        ] {
            for row in 0..2 {
                let top = vec2(x, y + row as f32 * 21.);
                self.stroke(&[top, top + vec2(19., 0.)], delay..0.76, 2.8, 0.66);
            }
        }
    }

    fn arch(&mut self) {
        let y = 87.;
        for (wide, tall, drift, opacity) in [
            (152., 178., 0., 1.),
            (123., 148., 0.11, 0.71),
            (74., 112., 0.24, 0.86),
        ] {
            let mut vault = vec![vec2(-wide, y), vec2(-wide, 18.)];
            vault.extend(ellipse(vec2(0., 18.), vec2(wide, tall - 70.), 0.5, 1., 0.));
            vault.push(vec2(wide, y));
            self.stroke(&vault, (0.05 + drift)..(0.57 + drift * 0.7), 4.4, opacity);
        }
        self.stroke(&[vec2(-185., y), vec2(185., y)], 0.12..0.67, 3.9, 0.83);
        self.stroke(
            &[vec2(-201., 101.), vec2(201., 101.)],
            0.43..0.76,
            2.2,
            0.63,
        );
        self.stroke(
            &[vec2(-17., -83.), vec2(0., -61.), vec2(17., -83.)],
            0.54..0.77,
            3.4,
            0.92,
        );
    }
}

fn ellipse(center: Vec2, radius: Vec2, start: f32, end: f32, tilt: f32) -> Vec<Vec2> {
    let steps = ((end - start).abs() * 60.).ceil() as usize;
    let (sine, cosine) = tilt.sin_cos();
    (0..=steps)
        .map(|i| {
            let angle = TAU * egui::lerp(start..=end, i as f32 / steps as f32);
            let (sin, cos) = angle.sin_cos();
            let (x, y) = (cos * radius.x, sin * radius.y);
            center + vec2(cosine * x - sine * y, sine * x + cosine * y)
        })
        .collect()
}

fn chain(controls: &[Vec2]) -> Vec<Vec2> {
    let mut points = vec![controls[0]];
    for curve in controls[1..].as_chunks::<3>().0 {
        let start = *points.last().unwrap();
        for i in 1..=24 {
            let t = i as f32 / 24.;
            let r = 1. - t;
            points.push(
                start * r.powi(3)
                    + curve[0] * (3. * r * r * t)
                    + curve[1] * (3. * r * t * t)
                    + curve[2] * t.powi(3),
            );
        }
    }
    points
}

fn reveal(points: &[Vec2], fraction: f32) -> Vec<Vec2> {
    if fraction >= 1. {
        return points.to_vec();
    }
    let mut remaining = points
        .windows(2)
        .map(|span| (span[1] - span[0]).length())
        .sum::<f32>()
        * fraction;
    let mut visible = vec![points[0]];
    for span in points.windows(2) {
        let distance = (span[1] - span[0]).length();
        if remaining < distance {
            visible.push(span[0] + (span[1] - span[0]) * (remaining / distance));
            break;
        }
        visible.push(span[1]);
        remaining -= distance;
    }
    visible
}

fn offset_path(points: &[Vec2], offset: f32) -> Vec<Vec2> {
    points
        .iter()
        .enumerate()
        .map(|(i, &point)| {
            let before = points[i.saturating_sub(1)];
            let after = points[(i + 1).min(points.len() - 1)];
            let tangent = (after - before).normalized();
            point + vec2(-tangent.y, tangent.x) * offset
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn light_line_reveal_measures_distance_across_uneven_segments() {
        let path = [vec2(0., 0.), vec2(2., 0.), vec2(2., 6.)];
        assert_eq!(reveal(&path, 0.125), [vec2(0., 0.), vec2(1., 0.)]);
        assert_eq!(
            reveal(&path, 0.5),
            [vec2(0., 0.), vec2(2., 0.), vec2(2., 2.)]
        );
        assert_eq!(reveal(&path, 1.), path);
    }
}
