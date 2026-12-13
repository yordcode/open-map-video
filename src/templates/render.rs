use super::{Block, Metric, Paper, Scene, Variant, count};
use egui::{
    Color32, FontFamily, FontId, Galley, Painter, Pos2, Rect, Shape, Stroke, Vec2, pos2, vec2,
};
use std::sync::Arc;

pub(super) fn card_font(p: &Painter, family: &str, weight: u16) -> FontFamily {
    p.fonts(|fonts| {
        [family, "Arial"]
            .into_iter()
            .map(|name| FontFamily::Name(crate::fonts::family_key(name, weight).into()))
            .find(|family| fonts.definitions().families.contains_key(family))
            .unwrap_or(FontFamily::Proportional)
    })
}
struct Layout<'a> {
    p: &'a Painter,
    rect: Rect,
    frame: Rect,
    u: f32,
    family: &'static str,
}
impl Layout<'_> {
    fn point(&self, x: f32, y: f32) -> Pos2 {
        self.rect.lerp_inside(vec2(x, y))
    }
    fn area(&self, x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::from_min_size(self.point(x, y), self.rect.size() * vec2(w, h))
    }
    fn block(&self, area: Rect, b: Block) -> Rect {
        Rect::from_min_size(
            area.min + self.frame.size() * vec2(b.x, b.y) * 0.01,
            area.size() * b.scale,
        )
    }
    fn layout(
        &self,
        text: &str,
        size: f32,
        color: Color32,
        weight: u16,
        area: Rect,
    ) -> Arc<Galley> {
        let fam = FontFamily::Name(crate::fonts::family_key(self.family, weight).into());
        let fam = if self
            .p
            .fonts(|f| f.definitions().families.contains_key(&fam))
        {
            fam
        } else {
            FontFamily::Proportional
        };
        let px = (size * self.u).max(1.);
        let mut job = egui::text::LayoutJob::simple(
            String::new(),
            FontId::new(px, fam.clone()),
            color,
            area.width(),
        );
        job.wrap.max_rows = ((area.height() / (px * 1.05)).floor() as usize).clamp(1, 128);
        job.wrap.break_anywhere = false;
        job.append(
            text,
            0.,
            egui::TextFormat {
                font_id: FontId::new(px, fam),
                color,
                ..Default::default()
            },
        );
        self.p.layout_job(job)
    }
    fn text(&self, area: Rect, text: &str, size: f32, color: Color32, bold: bool) -> f32 {
        if text.is_empty() {
            return 0.;
        }
        let g = self.layout(text, size, color, if bold { 700 } else { 400 }, area);
        let height = g.size().y.min(area.height());
        self.p
            .with_clip_rect(area.intersect(self.rect))
            .galley(area.min, g, color);
        height
    }
    fn rule(&self, y: f32, color: Color32, thickness: f32) {
        self.p.line_segment(
            [self.point(0.06, y), self.point(0.94, y)],
            Stroke::new((self.u * thickness).max(0.5), color),
        );
    }
}
fn rgb(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

pub fn paint(
    p: &Painter,
    frame: Rect,
    pos: [f32; 2],
    time: f32,
    span: [f32; 2],
    s: &Scene,
    photo: &mut dyn FnMut(&str) -> crate::callout::Photo,
) -> (Option<Rect>, Vec<Rect>) {
    let center = frame.lerp_inside(pos);
    let len = (span[1] - span[0]).max(0.001);
    let elapsed = (time - span[0]).clamp(0., len);
    // templates without their own placement draw into a frame scaled by the template size
    let sized = super::sized_frame(frame, pos, s.size, s.stretch);
    let poster = Rect::from_center_size(center, sized.size() * 0.94);
    let panel = p.with_clip_rect(frame.intersect(poster));
    let bounds = match s.variant {
        Variant::Intro => {
            let parts = s.intro.as_ref().map_or_else(Vec::new, |i| {
                i.paint(p, frame, pos, elapsed, len, (None, None))
            });
            return (parts.iter().copied().reduce(Rect::union), parts);
        }
        Variant::SocialProfile => {
            let parts = s.profile.as_ref().map_or_else(Vec::new, |social| {
                let avatar = social.avatar.as_deref().and_then(&mut *photo);
                let cover = if social.platform == super::profiles::Platform::YouTube {
                    social.cover.as_deref().and_then(&mut *photo)
                } else {
                    None
                };
                social.paint(p, frame, pos, elapsed, len, [avatar, cover])
            });
            return (parts.iter().copied().reduce(Rect::union), parts);
        }
        Variant::PhoneChat => s
            .phone_chat
            .as_ref()
            .map_or(Rect::NOTHING, |c| c.paint(p, frame, pos, elapsed, len)),
        Variant::Demographics => {
            let parts = s
                .demographics
                .as_ref()
                .map_or_else(Vec::new, |d| d.paint(p, frame, pos, elapsed, len));
            return (parts.iter().copied().reduce(Rect::union), parts);
        }
        Variant::Money => {
            let parts = s.money_rain().map_or_else(Vec::new, |money| {
                let front = money.face(false).and_then(&mut *photo);
                let back = if money.face(true) == money.face(false) {
                    front
                } else {
                    money.face(true).and_then(&mut *photo)
                };
                money.paint(p, frame, pos, elapsed, [front, back])
            });
            return (parts.iter().copied().reduce(Rect::union), parts);
        }
        Variant::NewspaperHighlight => s
            .newspaper_highlight
            .as_ref()
            .map_or(Rect::NOTHING, |n| n.paint(p, frame, pos, elapsed, len)),
        Variant::Clippings => s
            .clippings
            .as_ref()
            .map_or(Rect::NOTHING, |n| n.paint(p, frame, pos, elapsed, len)),
        Variant::History => Rect::NOTHING,
        Variant::Website => {
            let parts = s
                .website
                .as_ref()
                .map_or_else(Vec::new, |b| b.paint(p, frame, pos, elapsed / len));
            return (parts.iter().copied().reduce(Rect::union), parts);
        }
        Variant::Facebook => {
            let parts = s.facebook.as_ref().map_or_else(Vec::new, |page| {
                page.paint(
                    p,
                    frame,
                    pos,
                    elapsed / len,
                    page.avatar.as_deref().and_then(photo),
                )
            });
            return (parts.iter().copied().reduce(Rect::union), parts);
        }
        Variant::Follow => {
            let parts = s.follow.as_ref().map_or_else(Vec::new, |f| {
                f.paint(
                    p,
                    frame,
                    pos,
                    elapsed / len,
                    f.avatar.as_deref().and_then(photo),
                )
            });
            return (parts.iter().copied().reduce(Rect::union), parts);
        }
        Variant::Search => {
            let parts = s.search.as_ref().map_or_else(Vec::new, |search| {
                search.paint(p, frame, pos, elapsed / len)
            });
            return (parts.iter().copied().reduce(Rect::union), parts);
        }
        Variant::CompactNotification | Variant::PhoneNotification => {
            s.notification.as_ref().map_or(Rect::NOTHING, |n| {
                n.paint(p, frame, pos, elapsed, len, s.variant)
            })
        }
        Variant::Subscribe => s.subscription().map_or(Rect::NOTHING, |c| {
            c.paint(
                p,
                frame,
                pos,
                elapsed / len,
                c.avatar.as_deref().and_then(photo),
            )
        }),
        Variant::Comments => {
            let parts = s.comments.as_ref().map_or_else(Vec::new, |c| {
                super::comments::paint(p, sized, center, elapsed, c, photo)
            });
            let union = parts.iter().copied().reduce(Rect::union);
            return (union, parts);
        }
        Variant::Rolling => s.roll.paint(&panel, sized, center, elapsed, len),
        Variant::Metric => {
            metric(&panel, poster, sized, elapsed / len, &s.metric);
            poster
        }
        Variant::Newspaper => {
            paper(
                &panel,
                poster,
                sized,
                elapsed * (5. / len).max(1.),
                &s.paper,
            );
            poster
        }
    };
    (bounds.is_positive().then_some(bounds), Vec::new())
}

fn metric(p: &Painter, r: Rect, frame: Rect, phase: f32, m: &Metric) {
    let ink = Color32::from_rgb(246, 244, 234);
    let mute = Color32::from_rgb(173, 183, 183);
    let accent = rgb(m.accent);
    let portrait = r.height() > r.width() * 1.15;
    let u = (r.width() / if portrait { 375. } else { 600. }).min(r.height() / 430.);
    let l = Layout {
        p,
        rect: r,
        frame,
        u,
        family: "Arial",
    };
    p.rect_filled(r, 0, Color32::from_rgb(20, 26, 29));
    l.text(l.area(0.06, 0.045, 0.51, 0.075), &m.brand, 16., ink, true);
    l.text(l.area(0.62, 0.045, 0.32, 0.075), &m.label, 14., mute, false);
    l.rule(0.13, mute, 0.7);
    let progress = (phase / 0.87).min(1.);
    let value = format!("{}{}{}", m.prefix, count(&m.target, progress), m.unit);
    l.text(
        l.block(
            l.area(0.06, 0.155, if portrait { 0.88 } else { 0.49 }, 0.20),
            m.value_block,
        ),
        &value,
        62. * m.value_block.scale,
        ink,
        true,
    );
    l.text(
        l.block(
            if portrait {
                l.area(0.06, 0.275, 0.88, 0.075)
            } else {
                l.area(0.06, 0.37, 0.46, 0.10)
            },
            m.tagline_block,
        ),
        &m.tagline,
        21. * m.tagline_block.scale,
        mute,
        false,
    );
    let event_area = l.block(
        if portrait {
            l.area(0.06, 0.355, 0.88, 0.105)
        } else {
            l.area(0.56, 0.17, 0.38, 0.295)
        },
        m.event_block,
    );
    let (first, rest) = m
        .description
        .split_once('\n')
        .unwrap_or((&m.description, ""));
    let bold_h = l.text(event_area, first, 19. * m.event_block.scale, ink, true);
    let rest_top = pos2(
        event_area.left(),
        (event_area.top() + bold_h + 3. * u).min(event_area.bottom()),
    );
    l.text(
        Rect::from_min_max(rest_top, event_area.max),
        rest,
        15. * m.event_block.scale,
        mute,
        false,
    );
    let plot = l.area(0.06, 0.52, 0.88, 0.22);
    let curve = |x: f32| {
        const K: [f32; 11] = [
            0.06, 0.15, 0.12, 0.24, 0.20, 0.31, 0.36, 0.48, 0.65, 0.62, 0.96,
        ];
        let step = x * 10.;
        let idx = (step.floor() as usize).min(9);
        let y = egui::lerp(K[idx]..=K[idx + 1], step - idx as f32);
        plot.lerp_inside(vec2(x, 1. - y))
    };
    for y in [0., 0.5, 1.] {
        p.line_segment(
            [plot.lerp_inside(vec2(0., y)), plot.lerp_inside(vec2(1., y))],
            Stroke::new(u.max(0.5), Color32::from_gray(64)),
        );
    }
    for step in 0..10 {
        let x = step as f32 / 10.;
        if x >= progress {
            break;
        }
        let color = if step >= 6 { accent } else { ink };
        p.line_segment(
            [curve(x), curve(progress.min((step + 1) as f32 / 10.))],
            Stroke::new((3. * u).max(1.), color),
        );
    }
    if progress >= 0.6 {
        p.circle_filled(curve(0.6), 4. * u, accent);
        l.text(
            l.area(0.585, 0.455, 0.35, 0.07),
            &m.event,
            14.,
            accent,
            true,
        );
    }
    l.text(
        l.area(0.06, 0.755, 0.24, 0.07),
        &m.first_year,
        14.,
        mute,
        false,
    );
    l.text(
        l.area(0.82, 0.755, 0.12, 0.07),
        &m.last_year,
        14.,
        mute,
        false,
    );
    l.rule(0.838, mute, 0.7);
    l.text(
        l.area(0.06, 0.865, 0.44, 0.095),
        &m.source,
        13.,
        mute,
        false,
    );
    if phase > 0.85 {
        let f = ((phase - 0.85) / 0.08).min(1.);
        let mut a = l.area(0.53, 0.86, 0.15, 0.095);
        a.set_height(a.height().min(30. * u));
        if !m.stamp.is_empty() {
            p.rect_filled(a, 1., accent.gamma_multiply(f));
            l.text(
                a.shrink(3. * u),
                &m.stamp,
                17.,
                Color32::BLACK.gamma_multiply(f),
                true,
            );
        }
        l.text(
            l.area(0.70, 0.865, 0.24, 0.11),
            &m.caption,
            15.,
            ink.gamma_multiply(f),
            false,
        );
    }
}

// Glyph positions are in character order. A paragraph separator consumes a character
// in the source but has no corresponding glyph; a soft wrap consumes none.
pub(super) fn highlights(g: &Galley, body: &str, phrase: &str, at: Pos2) -> Vec<Rect> {
    if phrase.is_empty() {
        return Vec::new();
    }
    let Some(byte) = body.find(phrase) else {
        return Vec::new();
    };
    let begin = body[..byte].chars().count();
    let end = begin + phrase.chars().count();
    let mut i = 0;
    let mut spans = Vec::new();
    for (row_id, row) in g.rows.iter().enumerate() {
        let mut first = None;
        let mut right = 0.;
        for (column, glyph) in row.glyphs.iter().enumerate() {
            if i >= begin
                && i < end
                && !(g.elided && row_id + 1 == g.rows.len() && column + 1 == row.glyphs.len())
            {
                first.get_or_insert(glyph.pos.x);
                right = glyph.pos.x + glyph.advance_width;
            }
            i += 1;
        }
        if let Some(x) = first {
            let base = at + row.pos.to_vec2();
            spans.push(Rect::from_min_max(
                base + vec2(x, row.size.y * 0.12),
                base + vec2(right, row.size.y * 0.91),
            ));
        }
        i += usize::from(row.ends_with_newline);
        if i >= end {
            break;
        }
    }
    spans
}
fn paper(p: &Painter, bg: Rect, frame: Rect, sec: f32, s: &Paper) {
    p.rect_filled(bg, 0, Color32::from_gray(29));
    let columns = 12;
    let tile = bg.width() / columns as f32;
    let rows = ((bg.height() / tile).ceil() as usize).min(64);
    for row in 0..rows {
        for col in 0..columns {
            let shade = 26 + ((row * 13 + col * 11 + row * col) % 15) as u8;
            let cell = Rect::from_min_size(
                bg.min + vec2(col as f32 * tile, row as f32 * tile),
                Vec2::splat(tile),
            );
            p.rect_filled(cell.shrink(0.5), 0, Color32::from_gray(shade));
        }
    }
    let eased = 1. - (1. - (sec / 0.9).min(1.)).powi(3);
    let drift = (sec - 0.9).max(0.) / (8. + (sec - 0.9).max(0.));
    let scale = 0.64 + 0.36 * eased + 0.06 * drift;
    let center = bg.center()
        + bg.size()
            * vec2(
                0.12 * (1. - eased) - 0.018 * drift,
                0.12 * (1. - eased) - 0.012 * drift,
            );
    let page = Rect::from_center_size(center, bg.size() * vec2(0.85, 0.90) * scale);
    let first = p.add(Shape::Noop);
    p.rect_filled(
        page.translate(Vec2::splat(3. * scale)),
        0,
        Color32::from_black_alpha(100),
    );
    p.rect_filled(page, 0, Color32::from_rgb(247, 242, 225));
    let ink = Color32::from_rgb(35, 32, 28);
    let portrait = page.height() > 1.15 * page.width();
    let u = (page.width() / if portrait { 375. } else { 580. }).min(page.height() / 430.);
    let l = Layout {
        p,
        rect: page,
        frame,
        u,
        family: "Georgia",
    };
    l.text(l.area(0.06, 0.035, 0.88, 0.14), &s.name, 40., ink, true);
    l.rule(0.179, ink, 2.);
    l.text(l.area(0.06, 0.185, 0.45, 0.065), &s.date, 13., ink, false);
    l.text(
        l.area(0.63, 0.185, 0.31, 0.065),
        &s.edition,
        13.,
        ink,
        false,
    );
    l.rule(0.25, ink, 1.);
    l.text(l.area(0.06, 0.27, 0.88, 0.065), &s.section, 14., ink, true);
    l.text(
        l.block(l.area(0.06, 0.34, 0.88, 0.215), s.headline_block),
        &s.headline,
        34. * s.headline_block.scale,
        ink,
        true,
    );
    l.text(l.area(0.06, 0.56, 0.88, 0.07), &s.byline, 14., ink, false);
    l.rule(0.635, ink, 0.65);
    let area = l.block(l.area(0.06, 0.655, 0.88, 0.295), s.body_block);
    let clip = p.with_clip_rect(area.intersect(page));
    let g = l.layout(&s.body, 19. * s.body_block.scale, ink, 400, area);
    if sec > 1.4 {
        let lines = highlights(&g, &s.body, &s.phrase, area.min);
        let mut length = lines.iter().map(Rect::width).sum::<f32>() * ((sec - 1.4) / 0.85).min(1.);
        for mut rect in lines {
            let width = rect.width();
            rect.set_width(length.min(width));
            if length <= 0. {
                break;
            }
            clip.rect_filled(rect, 0, rgb(s.accent));
            length -= width;
        }
    }
    clip.galley(area.min, g, ink);
    let angle = -0.115 + 0.085 * eased + 0.012 * drift;
    let jx = Vec2::angled(angle);
    crate::scene::map_shapes(p, first, center, jx, vec2(-jx.y, jx.x), true);
}

pub(super) fn phone_shell(p: &Painter, r: Rect, shell: Color32, screen: Color32) {
    let scale = r.width() / 360.;
    p.rect_filled(r, 47. * scale, shell);
    p.rect_filled(r.shrink(5. * scale), 42. * scale, screen);
}

pub(super) fn pointer(p: &Painter, pointer: Pos2, u: f32) {
    let cursor = [
        vec2(0., 0.),
        vec2(1., 28.),
        vec2(7., 22.),
        vec2(13., 32.),
        vec2(18., 29.),
        vec2(12., 19.),
        vec2(22., 18.),
    ];
    let pts = cursor
        .into_iter()
        .map(|d| pointer + d * u)
        .collect::<Vec<_>>();
    // The arrow is concave; each fan triangle stays inside its silhouette.
    for [a, b, c] in [[0, 1, 2], [0, 2, 5], [2, 3, 4], [2, 4, 5], [0, 5, 6]] {
        p.add(Shape::convex_polygon(
            vec![pts[a], pts[b], pts[c]],
            Color32::WHITE,
            Stroke::NONE,
        ));
    }
    p.add(Shape::closed_line(
        pts,
        Stroke::new(1.5 * u, Color32::from_gray(27)),
    ));
}

/// egui's rounded rectangle stores its corner radii in bytes. At export sizes
/// above 510 points, a textured disk needs its own vertices to stay circular.
pub(super) fn avatar_image(p: &Painter, rect: Rect, id: egui::TextureId, image_size: Vec2) {
    let radius = rect.width() / 2.;
    let uv = crate::callout::cover(rect.size(), image_size);
    if radius <= 255. {
        p.add(egui::epaint::RectShape::filled(rect, radius, Color32::WHITE).with_texture(id, uv));
        return;
    }
    let mut mesh = egui::Mesh::with_texture(id);
    mesh.vertices.push(egui::epaint::Vertex {
        pos: rect.center(),
        uv: uv.center(),
        color: Color32::WHITE,
    });
    let segments = (radius.sqrt() * 4.).ceil().clamp(64., 384.) as u32;
    for i in 0..segments {
        let direction = Vec2::angled(std::f32::consts::TAU * i as f32 / segments as f32);
        mesh.vertices.push(egui::epaint::Vertex {
            pos: rect.center() + direction * radius,
            uv: uv.center() + direction * uv.size() * 0.5,
            color: Color32::WHITE,
        });
        mesh.add_triangle(0, i + 1, (i + 1) % segments + 1);
    }
    p.add(Shape::mesh(mesh));
}

pub(super) fn smooth(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

pub(super) fn circle_hits(parts: &mut Vec<Rect>, c: Pos2, r: f32) {
    // Horizontal bands keep the area outside the round photo selectable through the layer.
    for row in 0..12 {
        let y0 = (row as f32 / 6. - 1.) * r;
        let y1 = ((row + 1) as f32 / 6. - 1.) * r;
        let half = (r * r - ((y0 + y1) / 2.).powi(2)).max(0.).sqrt();
        parts.push(Rect::from_min_max(c + vec2(-half, y0), c + vec2(half, y1)));
    }
}
