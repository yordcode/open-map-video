//! Saved material and rise controls for the two raised region effects.
use crate::project::RegionFx;
use crate::region::{self, Phase};
use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, Vec2, vec2};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
enum Curve {
    #[default]
    Smooth,
    EaseOut,
    EaseInOut,
    Linear,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rise {
    height: f32,
    lean: f32,
    delay: f32,
    seconds: f32,
    curve: Curve,
    #[serde(skip_serializing_if = "is_zero")]
    pub(crate) offset: f32,
}
fn is_zero(value: &f32) -> bool {
    *value == 0.
}

impl Default for Rise {
    fn default() -> Self {
        Self {
            height: 60.,
            lean: 0.,
            delay: 0.,
            seconds: 1.1,
            curve: Curve::Smooth,
            offset: 0.,
        }
    }
}

fn bounded(value: &mut f32, min: f32, max: f32, default: f32) {
    *value = if value.is_finite() {
        value.clamp(min, max)
    } else {
        default
    };
}

impl Rise {
    pub(crate) fn entrance(&self) -> f32 {
        (self.delay + self.seconds - self.offset).max(0.)
    }

    pub(crate) fn timeline(&self, elapsed: f32) -> (f32, f32) {
        let age = elapsed + self.offset - self.delay;
        (age, (age / self.seconds.max(0.05)).clamp(0., 1.))
    }
    fn ease(&self, progress: f32) -> f32 {
        use crate::project::Ease;
        match self.curve {
            Curve::Smooth => progress * progress * (3. - 2. * progress),
            Curve::EaseOut => crate::anim::ease(Ease::Out, progress),
            Curve::EaseInOut => crate::anim::ease(Ease::InOut, progress),
            Curve::Linear => progress,
        }
    }
    fn normalize(&mut self, defaults: &Self) {
        bounded(&mut self.height, 0., 500., defaults.height);
        bounded(&mut self.lean, -75., 75., defaults.lean);
        bounded(&mut self.delay, 0., 60., defaults.delay);
        bounded(&mut self.seconds, 0.05, 30., defaults.seconds);
        if !self.offset.is_finite() || self.offset < 0. {
            self.offset = 0.;
        }
    }
    fn controls(&mut self, ui: &mut egui::Ui, image: bool) {
        use egui::Slider;
        crate::theme::labeled(
            ui,
            if image {
                "Pop-up time (s)"
            } else {
                "Rise time (s)"
            },
            |ui| ui.add(Slider::new(&mut self.seconds, 0.05..=30.)),
        );
        crate::theme::labeled(
            ui,
            if image {
                "Delay before it pops (s)"
            } else {
                "Delay before rising (s)"
            },
            |ui| ui.add(Slider::new(&mut self.delay, 0.0..=60.)),
        );
        crate::theme::labeled(ui, "Height (px)", |ui| {
            ui.add(Slider::new(&mut self.height, 0.0..=500.))
        });
        crate::theme::labeled(ui, "Lean (deg)", |ui| {
            ui.add(Slider::new(&mut self.lean, -75.0..=75.))
        });
    }
    fn curve(&mut self, ui: &mut egui::Ui, image: bool) {
        if crate::inspector::advanced(ui) {
            ui.label(if image { "Pop-up curve" } else { "Rise easing" });
            crate::inspector::named_grid(
                ui,
                &mut self.curve,
                &[
                    (Curve::Smooth, "Smooth"),
                    (Curve::EaseOut, "Ease out"),
                    (Curve::EaseInOut, "Slow at both ends"),
                    (Curve::Linear, "Constant"),
                ],
                |p, r, _, k, t, g, b| crate::inspector::ease_demo(p, r, k, t, g, b),
            );
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OutlineBlock {
    pub(crate) motion: Rise,
    tiers: u32,
    width: f32,
    flare: f32,
    base: [u8; 4],
    top: [u8; 4],
    opacity: f32,
    base_fade: f32,
    top_fill: f32,
    shadow: f32,
    running_light: f32,
    speed: f32,
    trail: f32,
    tier_phase: f32,
}

impl Default for OutlineBlock {
    fn default() -> Self {
        Self {
            motion: Rise::default(),
            tiers: 5,
            width: 1.8,
            flare: 0.04,
            base: [245, 185, 66, 255],
            top: [251, 224, 170, 255],
            opacity: 0.9,
            base_fade: 0.35,
            top_fill: 0.16,
            shadow: 0.4,
            running_light: 1.,
            speed: 1.,
            trail: 0.22,
            tier_phase: 0.,
        }
    }
}
impl OutlineBlock {
    pub(crate) fn normalize(&mut self) {
        let defaults = Self::default();
        self.motion.normalize(&defaults.motion);
        self.tiers = self.tiers.clamp(1, 24);
        bounded(&mut self.width, 0.1, 24., defaults.width);
        bounded(&mut self.flare, -0.8, 1.5, defaults.flare);
        bounded(&mut self.opacity, 0., 1., defaults.opacity);
        bounded(&mut self.base_fade, 0., 1., defaults.base_fade);
        bounded(&mut self.top_fill, 0., 1., defaults.top_fill);
        bounded(&mut self.shadow, 0., 1., defaults.shadow);
        bounded(&mut self.running_light, 0., 2., defaults.running_light);
        bounded(&mut self.speed, -10., 10., defaults.speed);
        bounded(&mut self.trail, 0., 1., defaults.trail);
        bounded(&mut self.tier_phase, -1., 1., defaults.tier_phase);
    }
    pub(crate) fn inspector(&mut self, ui: &mut egui::Ui) {
        use egui::Slider;
        self.motion.controls(ui, false);
        crate::theme::labeled(ui, "Stacked outlines", |ui| {
            ui.add(Slider::new(&mut self.tiers, 1..=24))
        });
        crate::theme::labeled(ui, "Outline width", |ui| {
            ui.add(Slider::new(&mut self.width, 0.1..=24.))
        });
        crate::theme::labeled(ui, "Flare toward the top", |ui| {
            ui.add(Slider::new(&mut self.flare, -0.8..=1.5))
        });
        ui.label("Base colour");
        crate::inspector::colour(ui, "block_base", &mut self.base);
        ui.label("Top colour");
        crate::inspector::colour(ui, "block_top", &mut self.top);
        crate::theme::labeled(ui, "Outline opacity", |ui| {
            ui.add(Slider::new(&mut self.opacity, 0.0..=1.))
        });
        crate::theme::labeled(ui, "Fade outlines at the base", |ui| {
            ui.add(Slider::new(&mut self.base_fade, 0.0..=1.))
        });
        crate::theme::labeled(ui, "Top face fill", |ui| {
            ui.add(Slider::new(&mut self.top_fill, 0.0..=1.))
        });
        crate::theme::labeled(ui, "Contact shadow", |ui| {
            ui.add(Slider::new(&mut self.shadow, 0.0..=1.))
        });
        crate::theme::labeled(ui, "Running light", |ui| {
            ui.add(Slider::new(&mut self.running_light, 0.0..=2.))
        });
        if self.running_light > 0. {
            crate::theme::labeled(ui, "Run speed", |ui| {
                ui.add(Slider::new(&mut self.speed, -10.0..=10.))
            });
            crate::theme::labeled(ui, "Length of the light trail", |ui| {
                ui.add(Slider::new(&mut self.trail, 0.0..=1.))
            });
            crate::theme::labeled(ui, "Tier phase offset", |ui| {
                ui.add(Slider::new(&mut self.tier_phase, -1.0..=1.))
            });
        }
        self.motion.curve(ui, false);
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ImageBlock {
    pub(crate) motion: Rise,
    color: [u8; 4],
    opacity: f32,
    top_fill: f32,
    wall_shade: f32,
    shadow: f32,
    base_outline: bool,
    base_color: [u8; 4],
    base_width: f32,
}
impl Default for ImageBlock {
    fn default() -> Self {
        Self {
            motion: Rise {
                height: 70.,
                seconds: 0.9,
                ..Default::default()
            },
            color: [245, 185, 66, 255],
            opacity: 0.85,
            top_fill: 1.,
            wall_shade: 0.45,
            shadow: 0.35,
            base_outline: true,
            base_color: [255; 4],
            base_width: 2.2,
        }
    }
}
impl ImageBlock {
    pub(crate) fn normalize(&mut self) {
        let defaults = Self::default();
        self.motion.normalize(&defaults.motion);
        bounded(&mut self.opacity, 0., 1., defaults.opacity);
        bounded(&mut self.top_fill, 0., 1., defaults.top_fill);
        bounded(&mut self.wall_shade, 0., 1., defaults.wall_shade);
        bounded(&mut self.shadow, 0., 1., defaults.shadow);
        bounded(&mut self.base_width, 0.1, 24., defaults.base_width);
    }
    pub(crate) fn inspector(&mut self, ui: &mut egui::Ui) {
        use egui::Slider;
        self.motion.controls(ui, true);
        ui.label("Block colour");
        crate::inspector::colour(ui, "image_block", &mut self.color);
        crate::theme::labeled(ui, "Opacity", |ui| {
            ui.add(Slider::new(&mut self.opacity, 0.0..=1.))
        });
        crate::theme::labeled(ui, "Top face (0 = hollow)", |ui| {
            ui.add(Slider::new(&mut self.top_fill, 0.0..=1.))
        });
        crate::theme::labeled(ui, "Walls darker by", |ui| {
            ui.add(Slider::new(&mut self.wall_shade, 0.0..=1.))
        });
        crate::theme::labeled(ui, "Contact shadow", |ui| {
            ui.add(Slider::new(&mut self.shadow, 0.0..=1.))
        });
        ui.checkbox(&mut self.base_outline, "Bright outline at the base");
        if self.base_outline {
            ui.label("Base outline colour");
            crate::inspector::colour(ui, "image_block_base", &mut self.base_color);
            crate::theme::labeled(ui, "Base outline width", |ui| {
                ui.add(Slider::new(&mut self.base_width, 0.1..=24.))
            });
        }
        self.motion.curve(ui, true);
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Style<'a> {
    Outline(&'a OutlineBlock),
    Image(&'a ImageBlock),
}
impl<'a> Style<'a> {
    pub fn of(
        effect: RegionFx,
        controls: &'a crate::region_controls::RegionControls,
    ) -> Option<Self> {
        match effect {
            RegionFx::Block => controls.outline_block.as_deref().map(Self::Outline),
            RegionFx::ImageBlock => controls.image_block.as_deref().map(Self::Image),
            _ => None,
        }
    }
    pub fn rise(self) -> &'a Rise {
        match self {
            Self::Outline(o) => &o.motion,
            Self::Image(o) => &o.motion,
        }
    }
}

pub(crate) struct Frame<'a> {
    pub style: Style<'a>,
    center: Pos2,
    shift: Vec2,
    flare: f32,
    scale: f32,
    near: f32,
    age: f32,
}

fn winding(ring: &[Pos2]) -> f32 {
    let Some(&origin) = ring.first() else {
        return 0.;
    };
    ring.windows(2)
        .map(|edge| (edge[0] - origin).rot90().dot(edge[1] - origin))
        .sum::<f32>()
        .signum()
}

fn distance_to_outline(p: Pos2, ring: &[Pos2]) -> f32 {
    ring.iter()
        .zip(ring.iter().cycle().skip(1))
        .map(|(&a, &b)| {
            let d = b - a;
            let t = ((p - a).dot(d) / d.length_sq().max(f32::EPSILON)).clamp(0., 1.);
            p.distance(a + d * t)
        })
        .fold(f32::INFINITY, f32::min)
}
impl<'a> Frame<'a> {
    pub fn new(
        style: Style<'a>,
        phase: &Phase,
        frame: Rect,
        poly: &[Pos2],
        holes: &[Vec<Pos2>],
        scale: f32,
    ) -> Self {
        let motion = style.rise();
        let progress = motion.ease(phase.enter);
        let lift = motion.height * scale * progress;
        let mut near = 1.;
        let mut flare = 0.;
        if let Style::Outline(outline) = style {
            flare = outline.flare * progress;
            let center = frame.center();
            if region::inside(poly, center)
                && !holes.iter().any(|ring| region::inside(ring, center))
            {
                let closest = holes
                    .iter()
                    .fold(distance_to_outline(center, poly), |d, ring| {
                        d.min(distance_to_outline(center, ring))
                    });
                let ratio = closest / frame.size().length().max(1.);
                near = 1. - ((ratio - 0.35) / 0.25).clamp(0., 1.);
            }
        }
        Self {
            style,
            center: region::centroid(poly),
            shift: vec2(lift * motion.lean.to_radians().tan(), -lift),
            flare,
            scale,
            near,
            age: phase.age,
        }
    }
    fn point(&self, p: Pos2, level: f32) -> Pos2 {
        self.center + (p - self.center) * (1. + self.flare * level) + self.shift * level
    }
    pub fn raise(&self, points: &mut [Pos2]) {
        for p in points {
            *p = self.point(*p, 1.);
        }
    }
    pub fn top(&self) -> ([u8; 4], f32) {
        match self.style {
            Style::Outline(o) => (o.top, o.top_fill * self.near),
            Style::Image(o) => (o.color, o.top_fill * o.opacity),
        }
    }
    pub fn paint_base(
        &self,
        painter: &Painter,
        poly: &[Pos2],
        holes: &[Vec<Pos2>],
        paths: &[Vec<Vec<Pos2>>],
        alpha: f32,
        frac: f32,
    ) {
        let shadow = match self.style {
            Style::Outline(o) => o.shadow * self.near,
            Style::Image(o) => o.shadow,
        };
        if shadow > 0. {
            let (mut points, indices) = region::triangulate_with_holes(poly, holes);
            let offset = vec2(3., 4.) * self.scale;
            points.iter_mut().for_each(|p| *p += offset);
            region::add_mesh(
                painter,
                &points,
                indices,
                Color32::from_black_alpha((shadow * alpha * 255.) as u8),
            );
        }
        match self.style {
            Style::Outline(o) => self.paint_tiers(painter, paths, o, alpha, frac),
            Style::Image(o) => {
                let mut walls = Vec::new();
                if self.shift.length_sq() > 0.01 {
                    for (i, (ring, visible)) in std::iter::once(poly)
                        .chain(holes.iter().map(Vec::as_slice))
                        .zip(paths)
                        .enumerate()
                    {
                        let wind = winding(ring) * if i == 0 { 1. } else { -1. };
                        for path in visible {
                            for edge in path.windows(2) {
                                let [a, b] = [edge[0], edge[1]];
                                if (b - a).rot90().dot(self.shift) * wind > 0. {
                                    walls.push((a, b));
                                }
                            }
                        }
                    }
                    walls.sort_by(|(a, b), (c, d)| (a.y + b.y).total_cmp(&(c.y + d.y)));
                    for (a, b) in walls {
                        let shade = 1. - o.wall_shade * (1. - 0.45 * (b - a).normalized().x.abs());
                        let mut color = o.color;
                        color[..3]
                            .iter_mut()
                            .for_each(|v| *v = (f32::from(*v) * shade) as u8);
                        region::add_mesh(
                            painter,
                            &[a, b, self.point(b, 1.), self.point(a, 1.)],
                            vec![0, 1, 2, 0, 2, 3],
                            crate::scene::rgba(color, alpha * o.opacity),
                        );
                    }
                }
                if o.base_outline {
                    for path in paths.iter().flatten() {
                        region::stroke_path(
                            painter,
                            path,
                            frac,
                            Stroke::new(
                                o.base_width * self.scale,
                                crate::scene::rgba(o.base_color, alpha),
                            ),
                            false,
                            self.scale,
                        );
                    }
                }
            }
        }
    }
    fn paint_tiers(
        &self,
        painter: &Painter,
        paths: &[Vec<Vec<Pos2>>],
        o: &OutlineBlock,
        alpha: f32,
        frac: f32,
    ) {
        let points = paths.iter().flatten().map(Vec::len).sum::<usize>();
        let tiers = if self.shift.length_sq() < 0.01 {
            1
        } else {
            o.tiers.min((240_000 / points.max(1)).max(1) as u32)
        };
        for tier in 0..tiers {
            let level = if tiers == 1 {
                1.
            } else {
                tier as f32 / (tiers - 1) as f32
            };
            let color = std::array::from_fn(|channel| {
                egui::lerp(
                    f32::from(o.base[channel])..=f32::from(o.top[channel]),
                    level,
                ) as u8
            });
            let opacity = o.opacity * (1. - o.base_fade * (1. - level));
            let width = o.width * self.scale;
            for ring in paths {
                let transformed = ring
                    .iter()
                    .map(|path| {
                        path.iter()
                            .map(|&p| self.point(p, level))
                            .collect::<Vec<_>>()
                    })
                    .collect::<Vec<_>>();
                for path in &transformed {
                    region::stroke_path(
                        painter,
                        path,
                        frac,
                        Stroke::new(width, crate::scene::rgba(color, opacity * alpha)),
                        false,
                        self.scale,
                    );
                }
                if o.running_light > 0. && o.trail > 0. && frac >= 1. {
                    let head =
                        (self.age * o.speed * 0.35 + tier as f32 * o.tier_phase).rem_euclid(1.);
                    let paths = transformed
                        .iter()
                        .filter_map(|path| {
                            let length = path
                                .windows(2)
                                .map(|edge| edge[0].distance(edge[1]))
                                .sum::<f32>();
                            (length > 0.).then(|| (length, region::world(path)))
                        })
                        .collect::<Vec<_>>();
                    let total: f32 = paths.iter().map(|(length, _)| *length).sum();
                    let mut offset = 0.;
                    for (length, path) in paths {
                        for (from, to) in [(head - o.trail, head), (head - o.trail + 1., head + 1.)]
                        {
                            let lo = ((from * total - offset) / length).max(0.);
                            let hi = ((to * total - offset) / length).min(1.);
                            if hi > lo {
                                let line = region::arc(&path, f64::from(lo), f64::from(hi));
                                painter.add(Shape::line(
                                    line,
                                    Stroke::new(
                                        width * 1.6,
                                        Color32::from_white_alpha(
                                            ((alpha * o.running_light).min(1.) * 255.) as u8,
                                        ),
                                    ),
                                ));
                            }
                        }
                        offset += length;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::pos2;

    #[test]
    fn solid_block_walls_use_visible_authored_edges_only() {
        let mut region = crate::project::Region::new("Clipped".into(), vec![]);
        region.effect = RegionFx::ImageBlock;
        let settings = ImageBlock {
            shadow: 0.,
            base_outline: false,
            ..Default::default()
        };
        region.controls.image_block = Some(Box::new(settings));
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(600., 600.));
        let poly = [
            pos2(100., 100.),
            pos2(400., 100.),
            pos2(400., 400.),
            pos2(100., 400.),
        ];
        let style = Style::of(region.effect, &region.controls).unwrap();
        let frame = Frame::new(style, &region::phase(&region, 1.5), rect, &poly, &[], 1.);
        let context = egui::Context::default();
        let mut result = context.run_ui(
            egui::RawInput {
                screen_rect: Some(rect),
                ..Default::default()
            },
            |ui| {
                let paths = vec![vec![
                    vec![poly[0], poly[1]],
                    vec![pos2(260., 400.), pos2(150., 400.)],
                ]];
                frame.paint_base(ui.painter(), &poly, &[], &paths, 1., 1.);
            },
        );
        result.textures_delta.clear();
        let meshes = result
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                Shape::Mesh(mesh) => Some(mesh),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(meshes.len(), 1);
        let bounds = meshes[0].calc_bounds();
        assert_eq!(
            (bounds.left(), bounds.right(), bounds.bottom()),
            (150., 260., 400.)
        );
        assert!(bounds.top() <= 330.1);
    }
}
