//! Editable marker shells and label plates.

use crate::project::{LineStyle, TextAlign, TextStyle};
use crate::scene::{draw_styled, outline, rgba, styled};
use egui::{Align2, Color32, Painter, Pos2, Rect, Shape, Stroke, TextureId, Vec2, pos2, vec2};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
pub enum ShapeKind {
    /// Icon only, no shell. Chosen explicitly in the picker.
    None,
    #[default]
    Circle,
    Rounded,
    Diamond,
    Hexagon,
    Shield,
    Octagon,
    Teardrop,
    /// Warning triangle from `assets/shapes/warning.svg`.
    Warning,
    /// Blob from `assets/shapes/blob.svg`.
    Blob,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
pub enum Finish {
    #[default]
    Solid,
    Inset,
    Glass,
    Metal,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
pub enum Label {
    #[default]
    Text,
    Pill,
    Nameplate,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
pub enum LabelPosition {
    #[default]
    Right,
    Above,
    Left,
    Below,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Style {
    pub shape: ShapeKind,
    pub finish: Finish,
    pub accent: [u8; 4],
    pub ink: [u8; 4],
    pub label: Label,
    pub label_fill: [u8; 4],
    pub label_ink: [u8; 4],
    pub label_position: LabelPosition,
    /// Maximum text width in unanimated marker diameters.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label_width: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label_shadow: Option<bool>,
    /// Outline around the label box: width at 1080p and colour.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label_border: Option<(f32, [u8; 4])>,
    /// How the art sits in the shape, once chosen. Unset on older markers, whose flags and
    /// photos stay bare on the default circle.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub art: Option<Art>,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
pub enum Art {
    /// The whole icon or image shows inside the shape.
    #[default]
    Fit,
    /// The image covers the whole shape, cropped to it; icons grow to the shape's size.
    Fill,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            shape: ShapeKind::Circle,
            finish: Finish::Solid,
            accent: [223, 197, 141, 255],
            ink: [255; 4],
            label: Label::Text,
            label_fill: [21, 30, 43, 235],
            label_ink: [255; 4],
            label_position: LabelPosition::Right,
            label_width: None,
            label_shadow: None,
            label_border: None,
            art: None,
        }
    }
}

/// Unit-circle outline of a bundled SVG shape, parsed once per shape.
fn svg_unit(kind: ShapeKind) -> &'static [[f32; 2]] {
    static CELLS: [std::sync::OnceLock<Vec<[f32; 2]>>; 5] =
        [const { std::sync::OnceLock::new() }; 5];
    let (index, svg) = match kind {
        ShapeKind::Hexagon => (0, include_str!("../assets/shapes/hexagon.svg")),
        ShapeKind::Shield => (1, include_str!("../assets/shapes/shield.svg")),
        ShapeKind::Rounded => (
            2,
            include_str!("../assets/shapes/rounded-square.svg"),
        ),
        ShapeKind::Warning => (3, include_str!("../assets/shapes/warning.svg")),
        ShapeKind::Blob => (4, include_str!("../assets/shapes/blob.svg")),
        _ => return &[],
    };
    CELLS[index].get_or_init(|| svg_outline(svg))
}

/// Flattens the first outline of an SVG into points fitted to the unit circle.
/// shortcut: holes are ignored and only the first subpath is kept; upgrade if a shape with holes is added.
fn svg_outline(svg: &str) -> Vec<[f32; 2]> {
    use resvg::tiny_skia::PathSegment;
    const STEPS: usize = 12;
    fn first_path(group: &resvg::usvg::Group, out: &mut Vec<[f32; 2]>) -> bool {
        for node in group.children() {
            match node {
                resvg::usvg::Node::Group(g) => {
                    if first_path(g, out) {
                        return true;
                    }
                }
                resvg::usvg::Node::Path(path) => {
                    let mut last = [0.0_f32; 2];
                    for segment in path.data().segments() {
                        match segment {
                            PathSegment::MoveTo(p) => {
                                if !out.is_empty() {
                                    return true;
                                }
                                last = [p.x, p.y];
                                out.push(last);
                            }
                            PathSegment::LineTo(p) => {
                                last = [p.x, p.y];
                                out.push(last);
                            }
                            PathSegment::QuadTo(c, p) => {
                                let (p0, c, p1) = (last, [c.x, c.y], [p.x, p.y]);
                                for i in 1..=STEPS {
                                    let t = i as f32 / STEPS as f32;
                                    let u = 1.0 - t;
                                    out.push(std::array::from_fn(|k| {
                                        u * u * p0[k] + 2.0 * u * t * c[k] + t * t * p1[k]
                                    }));
                                }
                                last = p1;
                            }
                            PathSegment::CubicTo(c1, c2, p) => {
                                let (p0, c1, c2, p1) =
                                    (last, [c1.x, c1.y], [c2.x, c2.y], [p.x, p.y]);
                                for i in 1..=STEPS {
                                    let t = i as f32 / STEPS as f32;
                                    let u = 1.0 - t;
                                    out.push(std::array::from_fn(|k| {
                                        u * u * u * p0[k]
                                            + 3.0 * u * u * t * c1[k]
                                            + 3.0 * u * t * t * c2[k]
                                            + t * t * t * p1[k]
                                    }));
                                }
                                last = p1;
                            }
                            PathSegment::Close => {}
                        }
                    }
                    if !out.is_empty() {
                        return true;
                    }
                }
                _ => {}
            }
        }
        false
    }
    let Ok(tree) = resvg::usvg::Tree::from_str(svg, &resvg::usvg::Options::default()) else {
        return Vec::new();
    };
    let mut raw = Vec::new();
    first_path(tree.root(), &mut raw);
    let (mut min, mut max) = ([f32::MAX; 2], [f32::MIN; 2]);
    for p in &raw {
        for k in 0..2 {
            min[k] = min[k].min(p[k]);
            max[k] = max[k].max(p[k]);
        }
    }
    let centre = [(min[0] + max[0]) / 2.0, (min[1] + max[1]) / 2.0];
    let area: f32 = raw
        .iter()
        .zip(raw.iter().cycle().skip(1))
        .map(|(p, q)| p[0] * q[1] - q[0] * p[1])
        .sum();
    if area < 0. {
        raw.reverse();
    }
    let centred: Vec<[f32; 2]> = raw
        .iter()
        .map(|p| [p[0] - centre[0], p[1] - centre[1]])
        .collect();
    // scale so the farthest outline point lands on the unit circle
    let reach = centred
        .iter()
        .map(|p| p[0].hypot(p[1]))
        .fold(f32::EPSILON, f32::max);
    let unit: Vec<[f32; 2]> = centred
        .into_iter()
        .map(|p| [p[0] / reach, p[1] / reach])
        .collect();
    // drop repeated and collinear points so the outline turns strictly one way
    let n = unit.len();
    (0..n)
        .filter(|&i| {
            let (prev, p, next) = (unit[(i + n - 1) % n], unit[i], unit[(i + 1) % n]);
            let (a, b) = (
                [p[0] - prev[0], p[1] - prev[1]],
                [next[0] - p[0], next[1] - p[1]],
            );
            let cross = a[0] * b[1] - a[1] * b[0];
            cross.abs() > 1e-6 && (a[0].hypot(a[1]) > 1e-6)
        })
        .map(|i| unit[i])
        .collect()
}

impl ShapeKind {
    /// The shape a shape-library icon stands for; that icon is drawn as this shell in the marker colour and border.
    pub fn from_library_key(key: &str) -> Option<Self> {
        Some(match key {
            "svg:shape-warning" => Self::Warning,
            "svg:shape-blob" => Self::Blob,
            "svg:shape-hexagon" => Self::Hexagon,
            "svg:shape-shield" => Self::Shield,
            "svg:shape-rounded" => Self::Rounded,
            "svg:shape-moon" => Self::Circle,
            _ => return None,
        })
    }

    pub(crate) fn points(self, center: Pos2, radius: f32) -> Vec<Pos2> {
        use std::f32::consts::{PI, TAU};
        let radial = |count, phase| {
            (0..count)
                .map(|i| center + Vec2::angled(i as f32 / count as f32 * TAU + phase) * radius)
                .collect()
        };
        match self {
            Self::Circle => radial(48, 0.),
            Self::Diamond => radial(4, 0.),
            Self::Octagon => radial(8, PI / 8.),
            Self::None => Vec::new(),
            Self::Rounded | Self::Hexagon | Self::Shield | Self::Warning | Self::Blob => {
                svg_unit(self)
                    .iter()
                    .map(|&[x, y]| center + vec2(x, y) * radius)
                    .collect()
            }
            Self::Teardrop => [
                [0., -0.92],
                [0.54, -0.73],
                [0.79, -0.31],
                [0.77, 0.18],
                [0.51, 0.53],
                [0., 1.],
                [-0.51, 0.53],
                [-0.77, 0.18],
                [-0.79, -0.31],
                [-0.54, -0.73],
            ]
            .into_iter()
            .map(|[x, y]| center + vec2(x, y) * radius)
            .collect(),
        }
    }

    fn fill(self, painter: &Painter, center: Pos2, radius: f32, fill: Color32) {
        if self == Self::Circle {
            painter.circle_filled(center, radius, fill);
        } else {
            painter.add(Shape::convex_polygon(
                self.points(center, radius),
                fill,
                Stroke::NONE,
            ));
        }
    }
}

impl Style {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn image_framed(self) -> bool {
        match self.shape {
            ShapeKind::None => false,
            ShapeKind::Circle => self.art.is_some() || self.finish != Finish::Solid,
            _ => true,
        }
    }

    /// The shape the picker shows as chosen: an old image marker on the default circle has none.
    pub fn shown_shape(self, image: bool) -> ShapeKind {
        if image && !self.image_framed() {
            ShapeKind::None
        } else {
            self.shape
        }
    }

    /// Picking a shape records the art option too, so a picked circle frames images.
    pub fn choose(&mut self, shape: ShapeKind) {
        self.shape = shape;
        self.art.get_or_insert_default();
    }

    pub fn fills(self) -> bool {
        self.art == Some(Art::Fill) && self.shape != ShapeKind::None
    }

    pub fn art_scale(self) -> f32 {
        match self.shape {
            ShapeKind::Diamond => 0.78,
            ShapeKind::Shield | ShapeKind::Teardrop => 0.82,
            _ if matches!(self.finish, Finish::Metal | Finish::Inset) => 0.90,
            _ => 1.,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn paint(
        self,
        painter: &Painter,
        center: Pos2,
        r: f32,
        fill: [u8; 4],
        alpha: f32,
        edge: Stroke,
        line: LineStyle,
        scale: f32,
    ) {
        if self.shape == ShapeKind::None {
            return;
        }
        let main = rgba(fill, alpha);
        let accent = rgba(self.accent, alpha);
        match self.finish {
            Finish::Solid => self.shape.fill(painter, center, r, main),
            Finish::Inset => {
                self.shape.fill(painter, center, r, accent);
                self.shape.fill(painter, center, r * 0.82, main);
            }
            Finish::Glass => {
                self.shape
                    .fill(painter, center, r, rgba(fill, alpha * 0.72));
                self.shape.fill(
                    painter,
                    center - vec2(0., r * 0.12),
                    r * 0.75,
                    rgba(self.accent, alpha * 0.22),
                );
            }
            Finish::Metal => {
                self.shape.fill(painter, center, r, accent);
                self.shape
                    .fill(painter, center, r * 0.88, rgba([28, 36, 45, 255], alpha));
                self.shape
                    .fill(painter, center - vec2(0., r * 0.045), r * 0.79, main);
                let rim = self.shape.points(center, r * 0.94);
                painter.add(Shape::closed_line(
                    rim,
                    Stroke::new((r * 0.023).max(0.25), rgba([255; 4], alpha * 0.62)),
                ));
            }
        }
        outline(painter, self.shape.points(center, r), edge, line, scale);
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn normalize_label(&mut self) {
        self.label_width = self
            .label_width
            .filter(|width| width.is_finite())
            .map(|width| width.clamp(1., 6.));
    }

    fn shadow_enabled(self) -> bool {
        self.label_shadow.unwrap_or(self.label == Label::Text)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn paint_label(
        self,
        painter: &Painter,
        marker: Rect,
        marker_width: f32,
        text: &str,
        px: f32,
        text_style: &TextStyle,
        alpha: f32,
        scale: f32,
    ) {
        if text.is_empty() {
            return;
        }
        let (anchor, pos, align) = match self.label_position {
            LabelPosition::Right => (
                Align2::LEFT_CENTER,
                marker.right_center() + vec2(6. * scale, 0.),
                TextAlign::Left,
            ),
            LabelPosition::Above => (
                Align2::CENTER_BOTTOM,
                marker.center_top() - vec2(0., 6. * scale),
                TextAlign::Center,
            ),
            LabelPosition::Left => (
                Align2::RIGHT_CENTER,
                marker.left_center() - vec2(6. * scale, 0.),
                TextAlign::Right,
            ),
            LabelPosition::Below => (
                Align2::CENTER_TOP,
                marker.center_bottom() + vec2(0., 6. * scale),
                TextAlign::Center,
            ),
        };
        let [r, g, b, a] = self.label_ink;
        let ink = Color32::from_rgba_unmultiplied(r, g, b, a).gamma_multiply(alpha);
        let width = self
            .label_width
            .map_or(f32::INFINITY, |width| (width * marker_width).max(1.));
        let style = TextStyle {
            align,
            ..text_style.clone()
        };
        let (galley, bold) = styled(painter, text, px, ink, width, &style, "", scale);

        let framed = self.label != Label::Text;
        let outline = self.label_border.filter(|(width, _)| *width > 0.);
        let padding = if framed || outline.is_some() {
            vec2((px * 0.48).max(6. * scale), (px * 0.25).max(3. * scale))
        } else {
            Vec2::ZERO
        };
        let bounds = anchor.anchor_size(pos, galley.size() + padding * 2.);
        let rounding = if self.label == Label::Pill {
            bounds.height() * 0.5
        } else {
            3. * scale
        };
        if framed {
            painter.rect_filled(bounds, rounding, rgba(self.label_fill, alpha));
            if self.label == Label::Nameplate {
                let stripe =
                    Rect::from_min_max(bounds.min, bounds.left_bottom() + vec2(3. * scale, 0.));
                painter.rect_filled(stripe, 0., rgba(self.accent, alpha));
            }
        }
        if let Some((width, colour)) = outline {
            painter.rect_stroke(
                bounds,
                rounding,
                Stroke::new(width * scale, rgba(colour, alpha)),
                egui::StrokeKind::Inside,
            );
        }
        let origin = bounds.min + padding - galley.rect.min.to_vec2();
        if self.shadow_enabled() {
            draw_styled(
                painter,
                origin + Vec2::splat(px * 0.05),
                galley.clone(),
                bold,
                px,
                Some(Color32::BLACK.gamma_multiply(0.6 * ink.a() as f32 / 255.0)),
            );
        }
        draw_styled(painter, origin, galley, bold, px, None);
    }

    /// Label colour, position, background and border.
    pub(crate) fn label_controls(&mut self, ui: &mut egui::Ui) {
        use crate::inspector::{named_grid, colour};
        ui.label("Label colour");
        colour(ui, "marker_label_ink", &mut self.label_ink);
        ui.label("Label position");
        named_grid(
            ui,
            &mut self.label_position,
            &[
                (LabelPosition::Left, "Left"),
                (LabelPosition::Right, "Right"),
                (LabelPosition::Above, "Top"),
                (LabelPosition::Below, "Bottom"),
            ],
            |p, r, side, _, _, grey, ink| {
                let dir = match side {
                    LabelPosition::Left => vec2(-1., 0.),
                    LabelPosition::Right => vec2(1., 0.),
                    LabelPosition::Above => vec2(0., -1.),
                    LabelPosition::Below => vec2(0., 1.),
                };
                let offset = dir * r.width() * 0.27;
                p.circle_filled(r.center() - offset, r.width() * 0.15, grey);
                p.rect_filled(Rect::from_center_size(r.center() + offset, r.size() * vec2(0.5, 0.2)), 2., ink);
            },
        );
        ui.label("Label background");
        named_grid(
            ui,
            &mut self.label,
            &[
                (Label::Text, "None"),
                (Label::Pill, "Pill"),
                (Label::Nameplate, "Nameplate"),
            ],
            |p, r, label, _, _, _, ink| {
                let plate = Rect::from_center_size(r.center(), r.size() * vec2(1., 0.7));
                if label != Label::Text {
                    let radius = if label == Label::Pill { 9. } else { 1. };
                    p.rect_stroke(plate, radius, (1.2, ink), egui::StrokeKind::Inside);
                    if label == Label::Nameplate {
                        p.vline(plate.left() + 2., plate.y_range(), (2., ink));
                    }
                }
                p.text(r.center(), Align2::CENTER_CENTER, "A", egui::FontId::proportional(r.height() * 0.5), ink);
            },
        );
        if self.label != Label::Text {
            colour(ui, "marker_label_fill", &mut self.label_fill);
        }
        if self.label == Label::Nameplate {
            ui.label("Nameplate stripe");
            colour(ui, "marker_shell_accent", &mut self.accent);
        }
        ui.label("Label border");
        let (mut width, mut border) = self.label_border.unwrap_or((0., [255; 4]));
        crate::theme::labeled(ui, "Width", |ui| {
            ui.add(egui::Slider::new(&mut width, 0.0..=8.0).clamping(egui::SliderClamping::Edits))
        });
        if width > 0. {
            colour(ui, "marker_label_border", &mut border);
        }
        self.label_border = (width > 0.).then_some((width, border));
    }

    /// Wrap width and text shadow, shown under the label's Advanced font settings.
    pub(crate) fn label_advanced_controls(&mut self, ui: &mut egui::Ui) {
        let mut wrap = self.label_width.is_some();
        if ui.checkbox(&mut wrap, "Wrap label").changed() {
            self.label_width = wrap.then_some(2.2);
        }
        if let Some(width) = &mut self.label_width {
            crate::theme::labeled(ui, "Width (pin widths)", |ui| {
                ui.add(egui::Slider::new(width, 1. ..=6.).fixed_decimals(1))
            });
        }
        let mut shadow = self.shadow_enabled();
        if ui.checkbox(&mut shadow, "Text shadow").changed() {
            self.label_shadow = Some(shadow);
        }
    }

    /// Shape grid, then the shape's fill colour while there is a shape.
    pub(crate) fn shape_controls(&mut self, ui: &mut egui::Ui, fill: &mut [u8; 4], image: bool) {
        let shown = self.shown_shape(image);
        use crate::inspector::colour;
        ui.label("Shape");
        let mut selected = shown;
        if crate::inspector::named_grid(
            ui, &mut selected, &[
                (ShapeKind::None, "None"),
                (ShapeKind::Circle, "Circle"),
                (ShapeKind::Rounded, "Rounded square"),
                (ShapeKind::Hexagon, "Hexagon"),
                (ShapeKind::Shield, "Shield"),
                (ShapeKind::Warning, "Warning triangle"),
                (ShapeKind::Blob, "Blob"),
            ],
            |p, r, shape, _, _, _, ink| {
                if shape == ShapeKind::None {
                    p.line_segment([r.left_bottom(), r.right_top()], (1.5, ink));
                } else {
                    p.add(Shape::convex_polygon(shape.points(r.center(), r.width() * 0.48), ink, Stroke::NONE));
                }
            },
        ) {
            self.choose(selected);
        }
        if shown != ShapeKind::None {
            let mut fill_shape = self.fills();
            let tip = if image {
                "Crop the image to cover the whole shape"
            } else {
                "Grow the icon to the shape's size"
            };
            if ui
                .checkbox(&mut fill_shape, "Fill shape")
                .on_hover_text(tip)
                .changed()
            {
                self.art = Some(if fill_shape { Art::Fill } else { Art::Fit });
            }
            ui.label("Shape colour");
            colour(ui, "marker", fill);
        }
        // Inset, Glass and Metal are no longer offered, but older markers keep their accent editable
        if self.finish != Finish::Solid {
            ui.label("Accent");
            colour(ui, "marker_shell_accent", &mut self.accent);
        }
    }

    /// Glyph colour for built-in icons.
    pub(crate) fn icon_colour_controls(&mut self, ui: &mut egui::Ui) {
        ui.label("Icon colour");
        crate::inspector::colour(ui, "marker_icon_ink", &mut self.ink);
    }
}

/// A fan over `points` (star-shaped around `center`) textured so the image covers their bounds,
/// centred and cropped, keeping its aspect ratio.
pub(crate) fn cover_mesh(
    points: &[Pos2],
    center: Pos2,
    texture: TextureId,
    size: [f32; 2],
    tint: Color32,
) -> egui::Mesh {
    let bounds = Rect::from_points(points);
    let scale = (bounds.width() / size[0].max(1.0)).max(bounds.height() / size[1].max(1.0));
    let shown = Rect::from_center_size(bounds.center(), vec2(size[0], size[1]) * scale);
    let uv = |q: Pos2| {
        pos2(
            (q.x - shown.min.x) / shown.width(),
            (q.y - shown.min.y) / shown.height(),
        )
    };
    let mut mesh = egui::Mesh::with_texture(texture);
    mesh.colored_vertex(center, tint);
    mesh.vertices[0].uv = uv(center);
    for &q in points {
        mesh.vertices.push(egui::epaint::Vertex {
            pos: q,
            uv: uv(q),
            color: tint,
        });
    }
    let n = points.len() as u32;
    for i in 0..n {
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % n);
    }
    mesh
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_shapes_wrap_after_six_and_select_the_second_row() {
        use crate::gallery::tests::{center, input};
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut badge = Style::default();
        let mut run = |pointer| {
            let out = crate::theme::test_frame(&ctx, input(pointer), |ui| {
                ui.set_width(320.);
                badge.shape_controls(ui, &mut [255; 4], true);
            });
            out.platform_output.accesskit_update.unwrap()
        };
        let tree = run(None);
        let at = center(&tree, "Blob");
        assert_eq!(center(&tree, "None").y, center(&tree, "Warning triangle").y);
        assert!(at.y > center(&tree, "None").y);
        run(Some((at, true)));
        run(Some((at, false)));
        drop(run);
        assert_eq!(badge.shown_shape(true), ShapeKind::Blob);
    }

    #[test]
    fn picking_circle_frames_an_image_but_old_markers_stay_bare() {
        // markers saved before the art option show flags and photos without a shell
        let old = Style::default();
        assert_eq!(old.shape, ShapeKind::Circle);
        assert!(!old.image_framed());
        assert_eq!(old.shown_shape(true), ShapeKind::None);
        let mut picked = old;
        picked.choose(ShapeKind::Circle);
        assert!(picked.image_framed());
        assert_eq!(picked.shown_shape(true), ShapeKind::Circle);
        picked.choose(ShapeKind::None);
        assert!(!picked.image_framed());
        // the option is only written once chosen
        assert!(!serde_json::to_string(&old).unwrap().contains("art"));
        let json = serde_json::to_string(&picked).unwrap();
        assert_eq!(serde_json::from_str::<Style>(&json).unwrap(), picked);
    }

    #[test]
    fn filled_image_covers_the_shape_without_stretching() {
        let center = pos2(50.0, 50.0);
        let points = ShapeKind::Circle.points(center, 20.0);
        // a 3:2 flag: the circle's height maps to the full image height, its width to the middle 2/3
        let mesh = cover_mesh(
            &points,
            center,
            TextureId::default(),
            [90.0, 60.0],
            Color32::WHITE,
        );
        assert_eq!(mesh.vertices.len(), points.len() + 1);
        assert_eq!(mesh.indices.len(), points.len() * 3);
        let (mut u0, mut u1, mut v0, mut v1) = (1f32, 0f32, 1f32, 0f32);
        for v in &mesh.vertices {
            u0 = u0.min(v.uv.x);
            u1 = u1.max(v.uv.x);
            v0 = v0.min(v.uv.y);
            v1 = v1.max(v.uv.y);
        }
        assert!(
            (v0 - 0.0).abs() < 1e-3 && (v1 - 1.0).abs() < 1e-3,
            "{v0} {v1}"
        );
        assert!(
            (u0 - 1.0 / 6.0).abs() < 1e-3 && (u1 - 5.0 / 6.0).abs() < 1e-3,
            "{u0} {u1}"
        );
    }

    #[test]
    fn label_border_and_new_positions_round_trip_and_stay_optional() {
        let style = Style {
            label_position: LabelPosition::Below,
            label_border: Some((2.0, [1, 2, 3, 255])),
            ..Default::default()
        };
        let json = serde_json::to_string(&style).unwrap();
        assert_eq!(serde_json::from_str::<Style>(&json).unwrap(), style);
        // files saved before the border existed load without one, and default styles do not write it
        let default = serde_json::to_string(&Style::default()).unwrap();
        assert!(!default.contains("label_border"));
        assert_eq!(
            serde_json::from_str::<Style>(&default)
                .unwrap()
                .label_border,
            None
        );
        let left: Style = serde_json::from_str(r#"{"label_position":"Left"}"#).unwrap();
        assert_eq!(left.label_position, LabelPosition::Left);
    }

    #[test]
    fn shape_icons_map_to_their_shells() {
        assert_eq!(
            ShapeKind::from_library_key("svg:shape-warning"),
            Some(ShapeKind::Warning)
        );
        assert_eq!(
            ShapeKind::from_library_key("svg:shape-moon"),
            Some(ShapeKind::Circle)
        );
        assert_eq!(ShapeKind::from_library_key("svg:pagoda"), None);
    }

    #[test]
    fn old_marker_json_keeps_classic_style() {
        use crate::project::Layer;

        let marker = Layer::new_marker([100., 15.], "Name".into(), [100; 4], 0.);
        let value = serde_json::to_value(&marker).unwrap();
        // new markers get the default circle badge, and the round trip keeps it
        let new: Layer = serde_json::from_value(value.clone()).unwrap();
        assert!(matches!(new, Layer::Marker { badge, .. } if badge == Style::default()));
        // a legacy marker without a badge field keeps the classic circle
        let mut legacy = value;
        fn strip(value: &mut serde_json::Value, key: &str) -> bool {
            let Some(object) = value.as_object_mut() else {
                return false;
            };
            if object.remove(key).is_some() {
                return true;
            }
            object.values_mut().any(|child| strip(child, key))
        }
        // default badges are not written, so there may be nothing to strip
        strip(&mut legacy, "badge");
        let old: Layer = serde_json::from_value(legacy).unwrap();
        assert!(matches!(old, Layer::Marker { badge, .. } if badge == Style::default()));
    }

    #[test]
    fn wrapped_nameplate_keeps_hard_breaks_and_centres_above_the_pin() {
        use egui::{Context, RawInput};

        let ctx = Context::default();
        let marker = Rect::from_center_size(Pos2::new(180., 170.), Vec2::splat(44.));
        let text = "Yangon Central Railway Station\nPlatform entrance";
        let render = |style: Style| {
            let mut output = ctx.run_ui(RawInput::default(), |ui| {
                style.paint_label(
                    ui.painter(),
                    marker,
                    marker.width(),
                    text,
                    16.,
                    &TextStyle::default(),
                    1.,
                    1.,
                );
            });
            output.textures_delta.clear();
            output
                .shapes
                .into_iter()
                .find_map(|shape| {
                    if let Shape::Text(text) = shape.shape {
                        Some((
                            text.galley.rows.len(),
                            text.galley.rect.translate(text.pos.to_vec2()),
                        ))
                    } else {
                        None
                    }
                })
                .expect("painted label")
        };

        let old = Style {
            label: Label::Nameplate,
            ..Default::default()
        };
        let (old_lines, old_bounds) = render(old);
        assert_eq!(old_lines, 2);
        assert!(old_bounds.left() > marker.right());

        let (lines, bounds) = render(Style {
            label_position: LabelPosition::Above,
            label_width: Some(2.2),
            ..old
        });
        assert!(lines > old_lines);
        assert!(bounds.width() < old_bounds.width());
        assert!((bounds.center().x - marker.center().x).abs() < 0.1);
        assert!(bounds.bottom() < marker.top());
    }

    #[test]
    fn old_plate_keeps_its_shadow_default_and_width_is_bounded() {
        let mut old: Style = serde_json::from_value(serde_json::json!({"label": "Pill"})).unwrap();
        assert!(!old.shadow_enabled());
        assert_eq!(old.label_width, None);
        assert_eq!(old.label_position, LabelPosition::Right);
        assert!(Style::default().shadow_enabled());
        old.label_shadow = Some(true);
        assert!(old.shadow_enabled());
        for (width, expected) in [
            (0.1, Some(1.)),
            (2.2, Some(2.2)),
            (20., Some(6.)),
            (f32::NAN, None),
        ] {
            old.label_width = Some(width);
            old.normalize_label();
            assert_eq!(old.label_width, expected);
        }
    }

    #[test]
    fn shells_fit_the_existing_marker_pick_radius_and_are_convex() {
        for shell in [
            ShapeKind::Circle,
            ShapeKind::Rounded,
            ShapeKind::Diamond,
            ShapeKind::Hexagon,
            ShapeKind::Shield,
            ShapeKind::Octagon,
            ShapeKind::Teardrop,
        ] {
            let points = shell.points(Pos2::ZERO, 100.);
            for point in &points {
                assert!(point.distance(Pos2::ZERO) <= 100.001);
            }
            for i in 0..points.len() {
                let p = points[i];
                let q = points[(i + 1) % points.len()];
                let r = points[(i + 2) % points.len()];
                let a = q - p;
                let b = r - q;
                assert!(a.x * b.y - a.y * b.x > 0., "{shell:?}");
            }
        }
    }
}
