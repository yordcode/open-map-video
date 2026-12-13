use super::{Block, Library, Scene, Variant};
use crate::keyframes::TransformTracks;
use egui::{Slider, Ui};
pub(super) fn text(ui: &mut Ui, label: &str, value: &mut String, multi: bool) {
    let label_id = ui.label(label).id;
    let edit = if multi {
        egui::TextEdit::multiline(value).desired_rows(3)
    } else {
        egui::TextEdit::singleline(value)
    };
    ui.add(edit.desired_width(f32::INFINITY))
        .labelled_by(label_id);
}
pub(super) fn block(ui: &mut Ui, label: &str, block: &mut Block) {
    ui.collapsing(label, |ui| {
        crate::theme::labeled(ui, "Scale", |ui| {
            ui.add(Slider::new(&mut block.scale, 0.2..=3.).step_by(0.05))
        });
        if crate::inspector::advanced(ui) {
            crate::theme::labeled(ui, "X", |ui| {
                ui.add(
                    Slider::new(&mut block.x, -50.0..=50.)
                        .step_by(1.)
                        .suffix("%"),
                )
            });
            crate::theme::labeled(ui, "Y", |ui| {
                ui.add(
                    Slider::new(&mut block.y, -50.0..=50.)
                        .step_by(1.)
                        .suffix("%"),
                )
            });
        }
        if ui.button("Reset transform").clicked() {
            *block = Block::default();
        }
    });
}
pub fn controls(ui: &mut Ui, s: &mut Scene, fonts: &[String], layer_id: u64) {
    if s.variant != Variant::Intro {
        crate::theme::section(ui, "Template style");
        let options = [
            (Variant::Metric, Variant::Metric.label()),
            (Variant::Newspaper, Variant::Newspaper.label()),
            (Variant::Rolling, Variant::Rolling.label()),
            (Variant::Comments, Variant::Comments.label()),
            (Variant::Subscribe, Variant::Subscribe.label()),
            (
                Variant::CompactNotification,
                Variant::CompactNotification.label(),
            ),
            (
                Variant::PhoneNotification,
                Variant::PhoneNotification.label(),
            ),
            (Variant::Search, Variant::Search.label()),
            (Variant::Follow, Variant::Follow.label()),
            (Variant::Facebook, Variant::Facebook.label()),
            (Variant::Website, Variant::Website.label()),
            (Variant::History, Variant::History.label()),
            (Variant::Clippings, Variant::Clippings.label()),
            (
                Variant::NewspaperHighlight,
                Variant::NewspaperHighlight.label(),
            ),
            (Variant::Money, Variant::Money.label()),
            (Variant::Demographics, Variant::Demographics.label()),
            (Variant::PhoneChat, Variant::PhoneChat.label()),
            (Variant::SocialProfile, Variant::SocialProfile.label()),
        ];
        crate::theme::dropdown(ui, "Template style", &mut s.variant, &options);
    }
    match s.variant {
        Variant::Intro => s
            .intro
            .get_or_insert_with(Default::default)
            .controls(ui, layer_id),
        Variant::SocialProfile => s
            .profile
            .get_or_insert_with(Default::default)
            .controls(ui, fonts, layer_id),
        Variant::PhoneChat => s
            .phone_chat
            .get_or_insert_with(Default::default)
            .controls(ui, fonts),
        Variant::Demographics => s
            .demographics
            .get_or_insert_with(Default::default)
            .controls(ui, fonts),
        Variant::Money => s
            .money
            .get_or_insert_with(Default::default)
            .controls(ui, layer_id),
        Variant::NewspaperHighlight => s
            .newspaper_highlight
            .get_or_insert_with(Default::default)
            .controls(ui),
        Variant::Clippings => s
            .clippings
            .get_or_insert_with(Default::default)
            .controls(ui, fonts),
        Variant::History => s
            .history
            .get_or_insert_with(Default::default)
            .controls(ui, layer_id),
        Variant::Website => s
            .website
            .get_or_insert_with(Default::default)
            .controls(ui, fonts),
        Variant::Facebook => s.facebook.get_or_insert_with(Default::default).controls(
            ui,
            fonts,
            ui.scope_id().with(("page-avatar", layer_id)),
        ),
        Variant::Follow => s.follow.get_or_insert_with(Default::default).controls(
            ui,
            fonts,
            ui.scope_id().with(("follow-avatar", layer_id)),
        ),
        Variant::Search => s
            .search
            .get_or_insert_with(Default::default)
            .controls(ui, fonts),
        Variant::CompactNotification | Variant::PhoneNotification => {
            let variant = s.variant;
            s.notification
                .get_or_insert_with(|| super::notification::Notice::for_variant(variant))
                .controls(ui, fonts, variant);
        }
        Variant::Subscribe => s.subscribe.get_or_insert_with(Default::default).controls(
            ui,
            fonts,
            ui.scope_id().with(("subscribe-error", layer_id)),
        ),
        Variant::Comments => s
            .comments
            .get_or_insert_with(Default::default)
            .controls(ui, layer_id),
        Variant::Rolling => s.roll.controls(ui, fonts),
        Variant::Metric => {
            let m = &mut s.metric;
            for (label, value, multi) in [
                ("Brand", &mut m.brand, false),
                ("Top-right label", &mut m.label, false),
                ("Number description", &mut m.tagline, false),
                ("Target", &mut m.target, false),
                ("Unit", &mut m.unit, false),
                ("Prefix", &mut m.prefix, false),
                ("First year", &mut m.first_year, false),
                ("Last year", &mut m.last_year, false),
                ("Event label", &mut m.event, false),
                ("Event description", &mut m.description, true),
                ("Stamp", &mut m.stamp, false),
                ("After stamp", &mut m.caption, false),
                ("Source", &mut m.source, false),
            ] {
                text(ui, label, value, multi);
            }
            ui.horizontal(|ui| {
                ui.label("Accent");
                crate::theme::colour_button_srgb(ui, &mut m.accent);
            });
            block(ui, "Number transform", &mut m.value_block);
            block(ui, "Description transform", &mut m.tagline_block);
            block(ui, "Event transform", &mut m.event_block);
        }
        Variant::Newspaper => {
            let p = &mut s.paper;
            for (label, value, multi) in [
                ("Newspaper", &mut p.name, false),
                ("Date line", &mut p.date, false),
                ("Edition", &mut p.edition, false),
                ("Section", &mut p.section, false),
                ("Headline", &mut p.headline, true),
                ("Byline / date / read time", &mut p.byline, false),
                ("Article body", &mut p.body, true),
                ("Highlight phrase", &mut p.phrase, false),
            ] {
                text(ui, label, value, multi);
            }
            ui.horizontal(|ui| {
                ui.label("Pin colour");
                crate::theme::colour_button_srgb(ui, &mut p.accent);
            });
            block(ui, "Headline transform", &mut p.headline_block);
            block(ui, "Article transform", &mut p.body_block);
        }
    }
}
pub fn save_controls(ui: &mut Ui, s: &Scene, lib: &mut Library, pos: [f32; 2]) {
    ui.separator();
    text(ui, "Preset name", &mut lib.name, false);
    if ui.button("Save as my template").clicked() {
        let mut preset = s.clone();
        preset.preset_position = (pos != [0.5, 0.5]).then_some(pos);
        lib.message = match lib.save(&lib.name.clone(), &preset) {
            Ok(()) => format!("Saved {}", lib.name.trim()),
            Err(e) => e.to_string(),
        };
    }
    if !lib.message.is_empty() {
        ui.label(&lib.message);
    }
}
/// Every built-in motion template as (category, name, scene), in the order the old menu listed them.
pub fn catalog() -> Vec<(&'static str, String, Scene)> {
    let scene = |variant| Scene {
        variant,
        ..Default::default()
    };
    let mut out = Vec::new();
    let mut add = |category: &'static str, name: &str, scene: Scene| {
        out.push((category, name.to_string(), scene))
    };
    for variant in [Variant::Metric, Variant::Newspaper] {
        add("Metric and newspaper", variant.label(), scene(variant));
    }
    for kind in super::roll::Kind::ALL {
        let roll = super::roll::Roll {
            kind,
            ..Default::default()
        };
        add(
            "Rolling counter",
            kind.name(),
            Scene {
                roll,
                ..scene(Variant::Rolling)
            },
        );
    }
    for platform in super::comments::Platform::ALL {
        let comments = Some(super::comments::Comments {
            platform,
            ..Default::default()
        });
        add(
            "Comment pop-up",
            platform.name(),
            Scene {
                comments,
                ..scene(Variant::Comments)
            },
        );
    }
    for style in super::subscribe::Style::ALL {
        let subscribe = Some(super::subscribe::Card::new(style));
        add(
            "Subscribe card",
            style.name(),
            Scene {
                subscribe,
                ..scene(Variant::Subscribe)
            },
        );
    }
    for variant in [Variant::CompactNotification, Variant::PhoneNotification] {
        let notification = Some(super::notification::Notice::for_variant(variant));
        add(
            "Notifications",
            variant.label(),
            Scene {
                notification,
                ..scene(variant)
            },
        );
    }
    add(
        "Search",
        Variant::Search.label(),
        Scene {
            search: Some(Default::default()),
            ..scene(Variant::Search)
        },
    );
    for (show_name, label) in super::follow::STYLES {
        let follow = Some(super::follow::Follow {
            show_name,
            ..Default::default()
        });
        add(
            Variant::Follow.label(),
            label,
            Scene {
                follow,
                ..scene(Variant::Follow)
            },
        );
    }
    for (compact, label) in super::facebook::STYLES {
        let facebook = Some(super::facebook::Page {
            compact,
            ..Default::default()
        });
        add(
            Variant::Facebook.label(),
            label,
            Scene {
                facebook,
                ..scene(Variant::Facebook)
            },
        );
    }
    for style in super::website::Style::ALL {
        let website = Some(super::website::Button::new(style));
        add(
            Variant::Website.label(),
            style.label(),
            Scene {
                website,
                ..scene(Variant::Website)
            },
        );
    }
    for style in super::history::Style::ALL {
        let history = Some(super::history::History {
            style,
            ..Default::default()
        });
        add(
            Variant::History.label(),
            style.label(),
            Scene {
                history,
                ..scene(Variant::History)
            },
        );
    }
    for language in super::clippings::Language::ALL {
        let clippings = Some(super::clippings::Clippings::new(language));
        add(
            Variant::Clippings.label(),
            language.label(),
            Scene {
                clippings,
                ..scene(Variant::Clippings)
            },
        );
    }
    for language in super::clippings::Language::ALL {
        let newspaper_highlight = Some(super::newspaper_highlight::Highlight {
            language,
            ..Default::default()
        });
        let name = super::newspaper_highlight::label(language);
        add(
            Variant::NewspaperHighlight.label(),
            name,
            Scene {
                newspaper_highlight,
                ..scene(Variant::NewspaperHighlight)
            },
        );
    }
    for style in super::money::Style::ALL {
        let money = Some(super::money::Money {
            style,
            ..Default::default()
        });
        add(
            Variant::Money.label(),
            style.label(),
            Scene {
                money,
                ..scene(Variant::Money)
            },
        );
    }
    for style in super::demographics::Style::ALL {
        let demographics = Some(super::demographics::Demographics {
            style,
            ..Default::default()
        });
        add(
            Variant::Demographics.label(),
            style.label(),
            Scene {
                demographics,
                ..scene(Variant::Demographics)
            },
        );
    }
    add(
        "Conversations",
        Variant::PhoneChat.label(),
        Scene {
            phone_chat: Some(Default::default()),
            ..scene(Variant::PhoneChat)
        },
    );
    for platform in super::profiles::Platform::ALL {
        let profile = Some(super::profiles::Profile::new(platform));
        add(
            "Social profiles",
            platform.label(),
            Scene {
                profile,
                ..scene(Variant::SocialProfile)
            },
        );
    }
    out
}

/// Motion templates as a card gallery; saved templates come last under "Saved".
pub fn gallery_body(ui: &mut Ui, lib: &Library) -> Option<Scene> {
    let id = egui::Id::unique("motion_template_gallery");
    let mut filter = crate::gallery::Filter::load(ui.ctx(), id);
    let mut items = catalog();
    items.extend(
        lib.items
            .iter()
            .map(|(name, scene)| ("Saved", name.clone(), scene.clone())),
    );
    let mut categories: Vec<&str> = Vec::new();
    for (category, _, _) in &items {
        if !categories.contains(category) {
            categories.push(category);
        }
    }
    let mut picked = None;
    (|| {
        let changed = crate::gallery::header(ui, &mut filter, "Search templates", &categories);
        let wanted = filter.category.map(|i| categories[i]);
        let shown: Vec<&(&str, String, Scene)> = items
            .iter()
            .filter(|(category, name, _)| {
                wanted.is_none_or(|w| w == *category)
                    && crate::gallery::matches(&filter.query, name, category, "")
            })
            .collect();
        if shown.is_empty() {
            crate::gallery::no_matches(ui, &mut filter);
            return;
        }
        fn card<'a>(item: &'a &(&str, String, Scene)) -> crate::gallery::Card<'a> {
            crate::gallery::Card {
                name: &item.1,
                selected: false,
                enabled: true,
                favorite: None,
            }
        }
        picked = crate::gallery::grid(
            ui,
            "motion_template_grid",
            changed,
            &shown,
            card,
            |painter, stage, item| {
                super::paint(
                    painter,
                    stage,
                    [0.5, 0.5],
                    4.7,
                    [0., 5.],
                    &item.2,
                    &mut |_| None,
                );
            },
        )
        .map(|i| shown[i].2.clone());
    })();
    filter.store(ui.ctx(), id);
    picked
}

pub fn position_controls(
    fields: (&mut TransformTracks, &mut f32),
    ui: &mut Ui,
    pos: &mut [f32; 2],
    clock: [f32; 2],
    t: f32,
    seek: &mut Option<f32>,
    variant: Variant,
) {
    let (tracks, width) = fields;
    let scale = if variant == Variant::Intro {
        super::intro::SIZE
    } else {
        12.0..=100.
    };
    let movement = if variant == Variant::Intro {
        super::intro::POSITION
    } else {
        0.0..=1.0
    };
    let width_label = match variant {
        Variant::Intro => "Intro size %",
        Variant::Clippings | Variant::NewspaperHighlight => "Scene size %",
        _ => "Width %",
    };
    let phase = super::subscribe::phase(t, clock);
    let mut to = None;
    if crate::inspector::advanced(ui) {
        crate::inspector::property_value(
            ui,
            "Horizontal %",
            &mut pos[0],
            &mut tracks.x,
            phase,
            (movement.clone(), 100., false),
            &mut to,
        );
        crate::inspector::property_value(
            ui,
            "Vertical %",
            &mut pos[1],
            &mut tracks.y,
            phase,
            (movement, 100., false),
            &mut to,
        );
    }
    crate::inspector::property_value(
        ui,
        width_label,
        width,
        &mut tracks.size,
        phase,
        (scale, 1., false),
        &mut to,
    );
    if let Some(to) = to {
        *seek = Some(egui::lerp(clock[0]..=clock[1], to));
    }
}

pub(super) fn avatar_controls(
    ui: &mut Ui,
    avatar: &mut Option<std::sync::Arc<str>>,
    letter: &mut bool,
    err_id: egui::Id,
) {
    ui.horizontal_wrapped(|ui| {
        if ui.button("Choose avatar…").clicked()
            && let Some(path) = rfd::FileDialog::new()
                .add_filter("Avatar", &["png", "jpg", "jpeg", "svg", "webp"])
                .pick_file()
        {
            match super::comments::load_avatar(&path) {
                Ok(photo) => {
                    *avatar = Some(photo);
                    ui.data_mut(|d| d.remove::<String>(err_id));
                }
                Err(e) => {
                    ui.data_mut(|d| d.insert_temp(err_id, e.to_string()));
                }
            }
        }
        if avatar.is_some() && ui.button("Remove avatar").clicked() {
            *avatar = None;
        }
    });
    if let Some(message) = ui.data(|d| d.get_temp::<String>(err_id)) {
        ui.colored_label(ui.visuals().error_fg_color, message);
    }
    if avatar.is_none() {
        ui.horizontal(|ui| {
            ui.selectable_value(letter, false, "Silhouette");
            ui.selectable_value(letter, true, "Letter");
        });
    }
}
pub(super) fn click_sound_controls(
    ui: &mut Ui,
    sound: &mut bool,
    volume: &mut f32,
    percent_step: f64,
) {
    ui.checkbox(sound, "Play click sounds");
    let mut percent = *volume * 100.;
    if crate::theme::labeled(ui, "Volume", |ui| {
        ui.add_enabled(
            *sound,
            egui::Slider::new(&mut percent, 0.0..=100.)
                .step_by(percent_step)
                .suffix("%"),
        )
    })
    .changed()
    {
        *volume = percent / 100.;
    }
}
pub(super) fn swatches(ui: &mut Ui, value: &mut [u8; 3]) {
    crate::inspector::swatch_grid(ui, value, &crate::project::SWATCHES);
}
