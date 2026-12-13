//! Procedural media backgrounds, evaluated from scene time without external assets.
use egui::{Color32, Pos2, Rect, Stroke, Vec2, pos2, vec2};
use serde::{Deserialize, Serialize};
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Pattern {
    #[default]
    Solid,
    Grid,
    Paper,
    Contours,
    Silk,
    Embers,
    Newspaper,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Background {
    pub map: bool,
    pub pattern: Pattern,
    pub color: [u8; 4],
    pub accent: [u8; 4],
    pub scale: f32,
    pub speed: f32,
    pub seed: u32,
}
impl Default for Background {
    fn default() -> Self {
        Self {
            map: true,
            pattern: Pattern::Solid,
            color: [12, 26, 46, 255],
            accent: [90, 140, 180, 70],
            scale: 1.0,
            speed: 1.0,
            seed: 1,
        }
    }
}
impl Background {
    pub fn normalize(&mut self) {
        self.scale = if self.scale.is_finite() {
            self.scale.clamp(0.25, 4.0)
        } else {
            1.0
        };
        self.speed = if self.speed.is_finite() {
            self.speed.clamp(0.0, 5.0)
        } else {
            1.0
        };
    }
}

struct Preset {
    name: &'static str,
    pattern: Pattern,
    color: [u8; 4],
    accent: [u8; 4],
}

const PRESETS: [Preset; 3] = [
    Preset {
        name: "Blue grid",
        pattern: Pattern::Grid,
        color: [12, 25, 51, 255],
        accent: [80, 174, 237, 155],
    },
    Preset {
        name: "Red grid",
        pattern: Pattern::Grid,
        color: [48, 13, 22, 255],
        accent: [246, 109, 106, 152],
    },
    Preset {
        name: "Newspaper",
        pattern: Pattern::Newspaper,
        color: [228, 216, 187, 255],
        accent: [69, 54, 44, 166],
    },
];

impl Preset {
    fn apply(&self, background: &mut Background) {
        background.pattern = self.pattern;
        background.color = self.color;
        background.accent = self.accent;
    }
}

fn random(index: u32, seed: u32) -> f32 {
    let mut n = index.wrapping_add(seed.wrapping_mul(0x9e3779b9));
    n = (n ^ (n >> 16)).wrapping_mul(0x7feb352d);
    n = (n ^ (n >> 15)).wrapping_mul(0x846ca68b);
    (n ^ (n >> 16)) as f64 as f32 / u32::MAX as f32
}
pub fn paint(painter: &egui::Painter, rect: Rect, b: &Background, time: f32) {
    let painter = painter.with_clip_rect(rect);
    let s = rect.height() / 1080.0;
    let color = crate::scene::rgba(b.color, 1.0);
    let accent = crate::scene::rgba(b.accent, 1.0);
    painter.rect_filled(rect, 0.0, color);
    match b.pattern {
        Pattern::Solid => {}
        Pattern::Grid => {
            let step = (48.0 * s * b.scale).max(2.0);
            for i in 0..=(rect.width() / step).ceil() as u32 {
                let x = rect.left() + i as f32 * step;
                painter.line_segment(
                    [Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())],
                    Stroke::new(s.max(0.5), accent),
                );
            }
            for i in 0..=(rect.height() / step).ceil() as u32 {
                let y = rect.top() + i as f32 * step;
                painter.line_segment(
                    [Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)],
                    Stroke::new(s.max(0.5), accent),
                );
            }
        }
        Pattern::Paper => {
            for i in 0..2400 {
                let x = random(i * 3, b.seed);
                let y = random(i * 3 + 1, b.seed);
                let k = random(i * 3 + 2, b.seed) * 0.3;
                painter.circle_filled(
                    rect.min + rect.size() * Vec2::new(x, y),
                    s * b.scale,
                    accent.gamma_multiply(k),
                );
            }
        }
        Pattern::Contours | Pattern::Silk => {
            let phase = time * b.speed * 0.2;
            let n = (30.0 / b.scale).round() as u32;
            for i in 0..n {
                let pts = (0..=96)
                    .map(|j| {
                        let x = j as f32 / 96.0;
                        let y = i as f32 / n as f32;
                        let wave = if b.pattern == Pattern::Contours {
                            (x * 11.0 + y * 5.0).sin() * 0.04 + (x * 7.0 - y * 8.0).cos() * 0.03
                        } else {
                            (x * 8.0 + y * 4.0 + phase).sin() * 0.12
                        };
                        rect.min + rect.size() * Vec2::new(x, y + wave)
                    })
                    .collect();
                painter.add(egui::Shape::line(
                    pts,
                    Stroke::new(
                        s * (if b.pattern == Pattern::Silk { 8.0 } else { 1.0 }),
                        accent.gamma_multiply(if b.pattern == Pattern::Silk {
                            0.25
                        } else {
                            1.0
                        }),
                    ),
                ));
            }
        }
        Pattern::Embers => {
            for i in 0..160 {
                let phase = (random(i * 4, b.seed)
                    + time * b.speed * (0.03 + random(i * 4 + 1, b.seed) * 0.09))
                    .rem_euclid(1.0);
                let x = random(i * 4 + 2, b.seed) + (phase * 8.0 + i as f32).sin() * 0.015;
                let pos = rect.min + rect.size() * Vec2::new(x, 1.0 - phase);
                painter.circle_filled(
                    pos,
                    (1.0 + random(i * 4 + 3, b.seed) * 4.0) * s * b.scale,
                    accent.gamma_multiply((phase * std::f32::consts::PI).sin()),
                );
            }
        }
        Pattern::Newspaper => newspaper(&painter, rect, accent, b),
    }
}

fn newspaper(painter: &egui::Painter, frame: Rect, ink: Color32, background: &Background) {
    let unit = frame.height() / 1080.;
    let page = frame.shrink(35. * unit);
    if !page.is_positive() {
        return;
    }
    let masthead = page.top() + page.height() * 0.14;
    let footer = page.bottom() - page.height() * 0.06;
    let rule = |y, width, alpha| {
        painter.hline(
            page.x_range(),
            y,
            Stroke::new(width * unit, ink.gamma_multiply(alpha)),
        );
    };
    rule(page.top(), 3., 0.72);
    rule(masthead, 5., 0.75);
    rule(masthead + 8. * unit, 1.5, 0.57);
    rule(footer, 3., 0.58);
    painter.rect_filled(
        Rect::from_center_size(
            pos2(page.center().x, (page.top() + masthead) / 2.),
            vec2(page.width() * 0.61, 29. * unit),
        ),
        0.,
        ink.gamma_multiply(0.47),
    );
    let columns = (page.width() / (page.height() * 0.34))
        .round()
        .clamp(2., 5.) as u32;
    let width = page.width() / columns as f32;
    let gap = 12. * unit;
    let top = masthead + 30. * unit;
    let bottom = footer - 18. * unit;
    let leading = (22. * unit * background.scale.sqrt()).max(1.);
    for column in 0..columns {
        let left = page.left() + width * column as f32;
        let right = left + width - gap;
        let sample = |row| random(column * 257 + row, background.seed);
        let mut y = top;
        painter.rect_filled(
            Rect::from_min_size(
                pos2(left, y),
                vec2((right - left) * (0.75 + 0.25 * sample(0)), 16. * unit),
            ),
            0.,
            ink.gamma_multiply(0.53),
        );
        y += 30. * unit;
        if column % 2 == 0 {
            let block = Rect::from_min_max(pos2(left, y), pos2(right, y + page.height() * 0.22));
            painter.rect_filled(block, 0., ink.gamma_multiply(0.13));
            for row in 0..14 {
                for dot in 0..18 {
                    let center =
                        block.lerp_inside([(dot as f32 + 0.5) / 18., (row as f32 + 0.5) / 14.]);
                    let radius = 1.2 + 3.8 * sample(1 + row * 18 + dot);
                    painter.circle_filled(center, radius * unit, ink.gamma_multiply(0.39));
                }
            }
            y = block.bottom() + leading;
        }
        for row in 0..96 {
            if y >= bottom {
                break;
            }
            let fraction = if row % 6 == 5 {
                0.43
            } else {
                0.82 + 0.17 * sample(row + 1)
            };
            painter.hline(
                left..=left + (right - left) * fraction,
                y,
                Stroke::new(4. * unit, ink.gamma_multiply(0.29 + 0.18 * sample(row + 2))),
            );
            y += leading;
        }
        if column + 1 < columns {
            painter.vline(
                right + gap * 0.5,
                top..=bottom,
                Stroke::new(unit, ink.gamma_multiply(0.34)),
            );
        }
    }
}

pub fn inspector(ui: &mut egui::Ui, b: &mut Background) {
    ui.checkbox(&mut b.map, "Show map");
    if b.map {
        return;
    }
    egui::ComboBox::from_id_salt("media_background")
        .selected_text(format!("{:?}", b.pattern))
        .show_ui(ui, |ui| {
            for p in [
                Pattern::Solid,
                Pattern::Grid,
                Pattern::Paper,
                Pattern::Contours,
                Pattern::Silk,
                Pattern::Embers,
                Pattern::Newspaper,
            ] {
                ui.selectable_value(&mut b.pattern, p, format!("{p:?}"));
            }
        });
    ui.horizontal_wrapped(|ui| {
        for preset in &PRESETS {
            if ui.button(preset.name).clicked() {
                preset.apply(b);
            }
        }
    });
    crate::theme::labeled(ui, "Background", |ui| {
        crate::theme::colour_button_srgba_unmultiplied(ui, &mut b.color)
    });
    crate::theme::labeled(ui, "Pattern colour", |ui| {
        crate::theme::colour_button_srgba_unmultiplied(ui, &mut b.accent)
    });
    crate::theme::labeled(ui, "Pattern scale", |ui| {
        ui.add(egui::Slider::new(&mut b.scale, 0.25..=4.0))
    });
    if matches!(b.pattern, Pattern::Silk | Pattern::Embers) {
        crate::theme::labeled(ui, "Motion speed", |ui| {
            ui.add(egui::Slider::new(&mut b.speed, 0.0..=5.0))
        });
    }
    b.normalize();
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn animated_background_is_repeatable_after_seek() {
        let ctx = egui::Context::default();
        let background = Background {
            map: false,
            pattern: Pattern::Embers,
            ..Default::default()
        };
        let sample = |time| {
            let mut out = ctx.run_ui(Default::default(), |ui| {
                paint(
                    ui.painter(),
                    Rect::from_min_size(Pos2::ZERO, egui::vec2(800.0, 600.0)),
                    &background,
                    time,
                )
            });
            out.textures_delta.clear();
            out.shapes
        };
        let first = sample(1.0);
        assert_ne!(first, sample(2.0));
        assert_eq!(first, sample(1.0));
    }
    #[test]
    fn legacy_projects_keep_the_map() {
        let p: crate::project::Project = serde_json::from_str("{}").unwrap();
        assert!(p.background.map);
        let b = Background {
            map: false,
            pattern: Pattern::Grid,
            ..Default::default()
        };
        let copy: Background = serde_json::from_str(&serde_json::to_string(&b).unwrap()).unwrap();
        assert_eq!(b, copy);
    }

    #[test]
    fn presets_leave_timing_and_scale_and_save_as_editable_backgrounds() {
        let mut background = Background {
            map: false,
            speed: 0.4,
            scale: 1.5,
            seed: 27,
            ..Default::default()
        };
        for preset in &PRESETS {
            preset.apply(&mut background);
            assert_eq!(background.pattern, preset.pattern);
            assert_eq!(background.color, preset.color);
            assert_eq!(background.accent, preset.accent);
            assert_eq!(
                (
                    background.map,
                    background.speed,
                    background.scale,
                    background.seed
                ),
                (false, 0.4, 1.5, 27)
            );
            background.accent[3] = 100;
            let bytes = serde_json::to_vec(&background).unwrap();
            let reopened: Background = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(reopened, background);
        }
        assert_eq!(PRESETS[0].pattern, Pattern::Grid);
        assert_eq!(PRESETS[1].pattern, Pattern::Grid);
        assert_ne!(PRESETS[0].color, PRESETS[1].color);
    }
    #[test]
    fn background_is_independent_of_camera_and_does_not_request_tiles() {
        let mut p = crate::project::Project::default();
        p.background.map = false;
        let ctx = egui::Context::default();
        let tiles = crate::tiles::TileCache::without_workers(std::env::temp_dir());
        let mut textures = crate::scene::TileTextures::new();
        let mut out = ctx.run_ui(Default::default(), |ui| {
            for preset in &PRESETS {
                preset.apply(&mut p.background);
                let needed = crate::scene::paint_map(
                    ui.painter(),
                    egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0)),
                    &p,
                    1.0,
                    None,
                    &tiles,
                    &mut textures,
                );
                assert!(needed.is_empty());
            }
        });
        out.textures_delta.clear();
        assert!(!out.shapes.is_empty());
    }
}
