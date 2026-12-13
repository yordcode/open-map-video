use super::{Comments, Layout, Person, Platform, mix};
use crate::callout::Photo;
use egui::{
    Color32, FontFamily, FontId, Galley, Painter, Pos2, Rect, Shape, Stroke, Vec2, pos2, vec2,
};
use std::sync::Arc;

struct Card {
    name: Arc<Galley>,
    body: Arc<Galley>,
    size: Vec2,
    avatar: f32,
    body_y: f32,
    text_x: f32,
    unit: f32,
}
fn typeset(
    p: &Painter,
    text: &str,
    size: f32,
    width: f32,
    rows: usize,
    color: Color32,
    bold: bool,
) -> Arc<Galley> {
    let bold_font = FontFamily::Name(crate::fonts::family_key("Arial", 700).into());
    let family = if bold && p.fonts(|f| f.definitions().families.contains_key(&bold_font)) {
        bold_font
    } else {
        FontFamily::Proportional
    };
    let mut job = egui::text::LayoutJob::simple(
        text.to_owned(),
        FontId::new(size, family),
        color,
        width.max(1.),
    );
    job.wrap.max_rows = rows;
    p.layout_job(job)
}
impl Card {
    fn new(p: &Painter, person: &Person, style: &Comments, frame: Rect, area: Rect) -> Self {
        let unit = (frame.width().min(frame.height()) / 395.).max(0.05) * style.font_size;
        let avatar = 29. * unit;
        let text_x = avatar + 18. * unit;
        let max_w = (255. * unit).min(area.width() * 0.95);
        let text_w = (max_w - text_x - 12. * unit).max(1.);
        let author = if style.platform == Platform::TikTok {
            format!("Reply to @{}", person.name.trim_start_matches('@'))
        } else {
            person.name.clone()
        };
        let name = typeset(
            p,
            &author,
            11. * unit,
            text_w - if person.verified { 14. * unit } else { 0. },
            1,
            Color32::from_gray(65),
            true,
        );
        let body = typeset(
            p,
            &person.body,
            14.5 * unit,
            text_w,
            3,
            Color32::from_gray(25),
            false,
        );
        let body_y = 8. * unit + name.size().y;
        let footer = if style.platform == Platform::YouTube {
            14. * unit
        } else {
            0.
        };
        let height = (body_y + body.size().y + footer + 8. * unit).max(avatar + 14. * unit);
        let name_w = name.size().x + if person.verified { 14. * unit } else { 0. };
        let width = (text_x + name_w.max(body.size().x).max(40. * unit) + 10. * unit).min(max_w);
        Self {
            name,
            body,
            size: vec2(width, height),
            avatar,
            body_y,
            text_x,
            unit,
        }
    }
    fn draw(&self, p: &Painter, at: Pos2, person: &Person, platform: Platform, photo: Photo) {
        let u = self.unit;
        let r = Rect::from_min_size(at, self.size);
        let face = Rect::from_min_size(at + vec2(6. * u, 7. * u), Vec2::splat(self.avatar));
        let bubble = if platform == Platform::Facebook {
            Rect::from_min_max(pos2(face.right() + 4. * u, r.top()), r.max)
        } else {
            r
        };
        let (radius, bg) = match platform {
            Platform::TikTok => (9. * u, Color32::WHITE),
            Platform::Facebook => (15. * u, Color32::from_rgb(235, 237, 240)),
            Platform::YouTube => (4. * u, Color32::WHITE),
        };
        p.rect_filled(
            bubble.translate(vec2(0., 1.7 * u)),
            radius,
            Color32::from_black_alpha(65),
        );
        p.rect_filled(bubble, radius, bg);
        if platform == Platform::TikTok {
            let tail = bubble.left_bottom() + vec2(13. * u, -u);
            p.add(Shape::convex_polygon(
                vec![tail, tail + vec2(10. * u, 0.), tail + vec2(-2. * u, 6. * u)],
                bg,
                Stroke::NONE,
            ));
        }
        avatar(p, face, person.seed, photo);
        let name = at + vec2(self.text_x, 5. * u);
        p.galley(name, self.name.clone(), Color32::from_gray(65));
        if person.verified {
            let center = name + vec2(self.name.size().x + 6.5 * u, self.name.size().y * 0.52);
            p.circle_filled(center, 4.6 * u, Color32::from_rgb(38, 145, 215));
            p.add(Shape::line(
                vec![
                    center + vec2(-2.4 * u, 0.),
                    center + vec2(-0.7 * u, 1.7 * u),
                    center + vec2(2.5 * u, -1.7 * u),
                ],
                Stroke::new(u, Color32::WHITE),
            ));
        }
        p.galley(
            at + vec2(self.text_x, self.body_y),
            self.body.clone(),
            Color32::from_gray(25),
        );
        if platform == Platform::YouTube {
            p.text(
                at + vec2(self.text_x, self.body_y + self.body.size().y + 2. * u),
                egui::Align2::LEFT_TOP,
                "Like | Reply",
                FontId::proportional(10. * u),
                Color32::from_gray(90),
            );
        }
    }
}
fn avatar(p: &Painter, r: Rect, seed: u32, photo: Photo) {
    if let Some((id, size)) = photo {
        super::super::render::avatar_image(p, r, id, size);
        return;
    }
    let value = mix(seed);
    let color = |colors: &[[u8; 3]], shift: u32| {
        let [r, g, b] = colors[((value >> shift) as usize) % colors.len()];
        Color32::from_rgb(r, g, b)
    };
    let bg = color(
        &[
            [143, 181, 186],
            [221, 173, 143],
            [167, 161, 192],
            [202, 191, 145],
            [146, 182, 155],
        ],
        0,
    );
    let skin = color(
        &[
            [229, 180, 145],
            [181, 126, 88],
            [125, 78, 57],
            [246, 208, 177],
        ],
        5,
    );
    let hair = color(
        &[[42, 34, 35], [78, 55, 41], [131, 82, 54], [73, 64, 68]],
        11,
    );
    let shirt = color(
        &[[51, 80, 89], [100, 81, 112], [120, 77, 72], [67, 104, 86]],
        18,
    );
    let a = r.width();
    let point = |x, y| r.lerp_inside(vec2(x, y));
    p.circle_filled(r.center(), a / 2., bg);
    p.add(Shape::convex_polygon(
        vec![
            point(0.17, 0.87),
            point(0.29, 0.73),
            point(0.46, 0.67),
            point(0.61, 0.67),
            point(0.76, 0.76),
            point(0.83, 0.87),
            point(0.68, 0.96),
            point(0.50, 1.),
            point(0.32, 0.96),
        ],
        shirt,
        Stroke::NONE,
    ));
    p.circle_filled(point(0.50, 0.46), a * 0.235, hair);
    p.circle_filled(point(0.50, 0.52), a * 0.195, skin);
    p.circle_filled(
        point(if value & 1 == 0 { 0.43 } else { 0.56 }, 0.37),
        a * 0.125,
        hair,
    );
    for x in [0.44, 0.57] {
        p.circle_filled(point(x, 0.51), a * 0.015, hair);
    }
}

pub fn paint(
    p: &Painter,
    frame: Rect,
    center: Pos2,
    t: f32,
    s: &Comments,
    photo: &mut dyn FnMut(&str) -> Photo,
) -> Vec<Rect> {
    let base = Rect::from_center_size(center, frame.size());
    let area = Rect::from_min_max(
        base.lerp_inside(vec2(0.035, s.top)),
        base.lerp_inside(vec2(0.965, s.bottom)),
    );
    let clip = area.intersect(frame);
    if !clip.is_positive() {
        return Vec::new();
    }
    let count = s.visible(t);
    let gap = frame.width().min(frame.height()) * 0.019;
    let mut cards = Vec::new();
    let mut height = 0.;
    for i in (0..count).rev() {
        let row = &s.people[i];
        let card = Card::new(p, row, s, frame, area);
        let progress = ((t - s.delay - i as f32 * s.gap) / 0.19).clamp(0., 1.);
        let eased = 1. - (1. - progress).powi(3);
        height += (card.size.y + gap) * eased;
        cards.push((i, card, eased));
        if s.layout == Layout::Stacked && height > area.height() + gap {
            break;
        }
    }
    let mut y = area.top() - (height - gap - area.height()).max(0.);
    let mut parts = Vec::with_capacity(cards.len());
    for (i, card, eased) in cards.into_iter().rev() {
        let mut at = if s.layout == Layout::Stacked {
            let at = pos2(area.left(), y);
            y += (card.size.y + gap) * eased;
            at
        } else {
            // Spread consecutive arrivals vertically before reusing a band.
            let band = [0.0, 0.73, 0.26, 1., 0.50][i % 5];
            let x = ([0.05, 0.84, 0.95, 0.12, 0.28][i % 5]
                + 0.1 * ((mix((i as u32).wrapping_add(17)) >> 8) as f32 / 16777215. - 0.5))
                .clamp(0., 1.);
            let y = if i < 5 {
                band
            } else {
                (band + 0.12 * ((mix(i as u32) >> 8) as f32 / 16777215. - 0.5)).clamp(0., 1.)
            };
            area.min + (area.size() - card.size).max(Vec2::ZERO) * vec2(x, y)
        };
        at.y += (1. - eased) * 9. * card.unit;
        if eased <= 0.001 {
            continue;
        }
        let visible = Rect::from_min_size(at, card.size + vec2(0., 6. * card.unit)).intersect(clip);
        if !visible.is_positive() {
            continue;
        }
        let mut ink = p.with_clip_rect(clip);
        ink.multiply_opacity(eased);
        let row = &s.people[i];
        let texture = row.photo.as_deref().and_then(&mut *photo);
        card.draw(&ink, at, row, s.platform, texture);
        parts.push(visible);
    }
    parts
}
