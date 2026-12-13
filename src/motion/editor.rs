use super::*;
use egui::{ComboBox, Ui};

fn choices<T: Copy + PartialEq>(ui: &mut Ui, label: &str, value: &mut T, options: &[(T, &str)]) {
    let selected = options
        .iter()
        .find(|(v, _)| v == value)
        .map_or("", |(_, name)| *name);
    let row_height = ui.spacing().interact_size.y + ui.spacing().item_spacing.y;
    crate::theme::labeled(ui, label, |ui| {
        ComboBox::from_id_salt(label)
            .height((row_height * options.len() as f32 + 8.).min(340.))
            .selected_text(selected)
            .show_ui(ui, |ui| {
                for &(v, name) in options {
                    ui.selectable_value(value, v, name);
                }
            })
            .response
    });
}

pub fn controls(
    ui: &mut Ui,
    project: &mut crate::project::Project,
    index: usize,
    time: f32,
    favorites: &mut Favorites,
) {
    if !Motion::eligible(&project.layers[index]) {
        return;
    }
    let span = crate::timeline::span(&project.layers[index], project.duration);
    let meta = project.meta(index);
    let clock = meta.animation_span.unwrap_or([span.0, span.1]);
    let mut motion = meta.motion.clone();
    egui::CollapsingHeader::new("Motion presets")
        .default_open(!motion.is_empty())
        .id_salt(("layer-motion", meta.id))
        .show(ui, |ui| {
            ui.add_enabled_ui(!meta.locked, |ui| {
                for (exit, name, slot) in [
                    (false, "Entrance preset", &mut motion.entrance),
                    (true, "Exit preset", &mut motion.exit),
                ] {
                    ui.push_id(name, |ui| {
                        let mut enabled = slot.is_some();
                        if ui.checkbox(&mut enabled, name).changed() {
                            *slot = enabled.then(|| {
                                let mut new = Cue::default();
                                new.at_edge(clock, span);
                                new
                            });
                        }
                        let Some(cue) = slot else {
                            return;
                        };
                        let mut presets = Effect::ALL.map(|(effect, enter_name)| {
                            let name = match (effect, exit) {
                                (Effect::SlideLeft, true) => "Slide to left",
                                (Effect::SlideRight, true) => "Slide to right",
                                (Effect::SlideTop, true) => "Slide to top",
                                (Effect::Rise, true) => "Sink",
                                (Effect::Zoom, true) => "Zoom out",
                                (Effect::Wipe, true) => "Wipe toward left",
                                (Effect::Curtain, true) => "Close toward centre",
                                _ => enter_name,
                            };
                            (effect, name)
                        });
                        presets.sort_by_key(|(effect, _)| !favorites.contains(*effect));
                        let mut effect = cue.effect;
                        choices(ui, "Preset", &mut effect, &presets);
                        cue.select(effect);
                        let mut favorite = favorites.contains(cue.effect);
                        if ui
                            .checkbox(&mut favorite, "Favorite")
                            .on_hover_text("Show this preset first in this editor’s preset lists")
                            .changed()
                        {
                            favorites.error = favorites
                                .set(cue.effect, favorite)
                                .err()
                                .map(|e| format!("Could not save favorite: {e}"));
                        }
                        if let Some(error) = &favorites.error {
                            ui.label(error);
                        }

                        if cue.effect == Effect::Impact {
                            choices(
                                ui,
                                "Impact style",
                                &mut cue.impact.style,
                                &impact::Style::ALL,
                            );
                            choices(
                                ui,
                                "Ground material",
                                &mut cue.impact.ground,
                                &impact::Ground::ALL,
                            );
                            crate::theme::labeled(ui, "Impact force", |ui| {
                                ui.add(egui::Slider::new(&mut cue.impact.force, 0.1..=2.))
                            });
                            ui.add(
                                egui::DragValue::new(&mut cue.impact.seed).prefix("Pattern seed "),
                            );
                        }
                        if cue.effect == Effect::Ink {
                            crate::theme::labeled(ui, "Origin X", |ui| {
                                ui.add(egui::Slider::new(&mut cue.ink.origin[0], 0.0..=1.))
                            });
                            crate::theme::labeled(ui, "Origin Y", |ui| {
                                ui.add(egui::Slider::new(&mut cue.ink.origin[1], 0.0..=1.))
                            });
                            crate::theme::labeled(ui, "Edge irregularity", |ui| {
                                ui.add(egui::Slider::new(&mut cue.ink.irregularity, 0.0..=1.))
                            });
                            ui.add(egui::DragValue::new(&mut cue.ink.seed).prefix("Pattern seed "));
                            ui.horizontal(|ui| {
                                ui.label("Ink colour");
                                crate::theme::colour_button_srgb(ui, &mut cue.ink.tint);
                            });
                        }
                        if cue.effect == Effect::Saber {
                            use reveal::SaberMode::*;
                            choices(
                                ui,
                                "Saber mode",
                                &mut cue.saber.mode,
                                &[
                                    (Auto, "Follow entrance or exit"),
                                    (Draw, "Draw"),
                                    (Loop, "Loop"),
                                    (Retract, "Retract"),
                                ],
                            );
                            crate::theme::labeled(ui, "Direction", |ui| {
                                ui.add(
                                    egui::Slider::new(&mut cue.saber.angle, -180.0..=180.)
                                        .suffix("°"),
                                )
                            });
                            crate::theme::labeled(ui, "Blade width", |ui| {
                                ui.add(egui::Slider::new(&mut cue.saber.width, 0.01..=0.30))
                            });
                            ui.horizontal(|ui| {
                                ui.label("Blade colour");
                                crate::theme::colour_button_srgb(ui, &mut cue.saber.tint);
                            });
                        }
                        if cue.effect == Effect::Registration {
                            use press::Source::*;
                            choices(
                                ui,
                                "Plate source",
                                &mut cue.registration.source,
                                &[
                                    (Auto, "Auto"),
                                    (Silhouette, "Artwork alpha"),
                                    (Process, "Process colour"),
                                ],
                            );
                            crate::theme::labeled(ui, "Plate separation", |ui| {
                                ui.add(egui::Slider::new(&mut cue.registration.spread, 0.0..=2.))
                            })
                            .on_hover_text(
                                "Initial offset as a fraction of the graphic’s shorter side",
                            );
                            crate::theme::labeled(ui, "Plate angle", |ui| {
                                ui.add(
                                    egui::Slider::new(&mut cue.registration.angle, -180.0..=180.)
                                        .suffix("°"),
                                )
                            });
                        }
                        if cue.effect == Effect::Anamorphic {
                            use press::LensAxis::*;
                            choices(
                                ui,
                                "Lens axis",
                                &mut cue.lens.axis,
                                &[(Horizontal, "Horizontal"), (Vertical, "Vertical")],
                            );
                            crate::theme::labeled(ui, "Lens stretch", |ui| {
                                ui.add(egui::Slider::new(&mut cue.lens.stretch, 0.0..=2.))
                            });
                            crate::theme::labeled(ui, "Lens squeeze", |ui| {
                                ui.add(egui::Slider::new(&mut cue.lens.squeeze, 0.0..=1.))
                            });
                        }
                        if cue.effect == Effect::Flip {
                            use press::LensAxis::*;
                            choices(
                                ui,
                                "Flip direction",
                                &mut cue.flip_axis,
                                &[(Horizontal, "Left / right"), (Vertical, "Up / down")],
                            );
                        }
                        if cue.effect == Effect::Glitch {
                            crate::theme::labeled(ui, "Strength", |ui| {
                                ui.add(egui::Slider::new(&mut cue.glitch.strength, 0.0..=1.))
                            });
                            crate::theme::labeled(ui, "Bands", |ui| {
                                ui.add(egui::Slider::new(&mut cue.glitch.bands, 2..=24))
                            });
                            crate::theme::labeled(ui, "Seed", |ui| {
                                ui.add(egui::DragValue::new(&mut cue.glitch.seed))
                            });
                        }
                        if cue.effect == Effect::Hologram {
                            crate::theme::labeled(ui, "Scan lines", |ui| {
                                ui.add(egui::Slider::new(&mut cue.hologram.lines, 4..=32))
                            });
                            ui.horizontal(|ui| {
                                ui.label("Tint");
                                crate::theme::colour_button_srgb(ui, &mut cue.hologram.tint);
                            });
                        }
                        if cue.effect == Effect::Domino {
                            choices(
                                ui,
                                "Trigger direction",
                                &mut cue.domino.direction,
                                &sections::Direction::ALL,
                            );
                            crate::theme::labeled(ui, "Sections", |ui| {
                                ui.add(egui::Slider::new(&mut cue.domino.count, 2..=32))
                            });
                            crate::theme::labeled(ui, "Stagger", |ui| {
                                ui.add(egui::Slider::new(&mut cue.domino.stagger, 0.0..=0.95))
                            });
                            crate::theme::labeled(ui, "Tip depth", |ui| {
                                ui.add(egui::Slider::new(&mut cue.domino.depth, 0.0..=1.5))
                            });
                        }
                        if cue.effect == Effect::Gate {
                            use sections::Aperture::*;
                            choices(
                                ui,
                                "Aperture",
                                &mut cue.gate.aperture,
                                &[(Oval, "Oval"), (Diamond, "Diamond"), (Box, "Rectangle")],
                            );
                            choices(
                                ui,
                                "Gate direction",
                                &mut cue.gate.direction,
                                &sections::Direction::ALL,
                            );
                            crate::theme::labeled(ui, "Silhouette width", |ui| {
                                ui.add(egui::Slider::new(&mut cue.gate.rim, 0.0..=0.5))
                            });
                            ui.horizontal(|ui| {
                                ui.label("Silhouette colour");
                                crate::theme::colour_button_srgb(ui, &mut cue.gate.tint);
                            });
                        }
                        if cue.effect == Effect::Polarized {
                            let s = &mut cue.polarized;
                            crate::theme::labeled(ui, "Glass rotation", |ui| {
                                ui.add(egui::Slider::new(&mut s.rotation, 0.25..=3.))
                            });
                            crate::theme::labeled(ui, "Sheen before lock", |ui| {
                                ui.add(egui::Slider::new(&mut s.sheen, 0.0..=1.))
                            });
                            crate::theme::labeled(ui, "Rainbow strength", |ui| {
                                ui.add(egui::Slider::new(&mut s.rainbow, 0.0..=2.))
                            });
                            if crate::inspector::advanced(ui) {
                                egui::CollapsingHeader::new("Advanced").show(ui, |ui| {
                                    ui.checkbox(&mut s.glass, "Show the glass");
                                });
                            }
                        }
                        if cue.effect == Effect::Ribbon {
                            use press::LensAxis::*;
                            let s = &mut cue.ribbon;
                            choices(
                                ui,
                                "Ribbon axis",
                                &mut s.axis,
                                &[(Horizontal, "Horizontal"), (Vertical, "Vertical")],
                            );
                            choices(
                                ui,
                                "Unrolls from",
                                &mut s.reverse,
                                &[(false, "First end"), (true, "Opposite end")],
                            );
                            crate::theme::labeled(ui, "Waves", |ui| {
                                ui.add(egui::Slider::new(&mut s.waves, 0.25..=4.))
                            });
                            crate::theme::labeled(ui, "Curviness", |ui| {
                                ui.add(egui::Slider::new(&mut s.curve, 0.0..=1.5))
                            });
                            crate::theme::labeled(ui, "Fly-in distance", |ui| {
                                ui.add(egui::Slider::new(&mut s.distance, 0.0..=3.))
                            });
                            if crate::inspector::advanced(ui) {
                                egui::CollapsingHeader::new("Advanced").show(ui, |ui| {
                                    crate::theme::labeled(ui, "Ribbon sheen", |ui| {
                                        ui.add(egui::Slider::new(&mut s.sheen, 0.0..=1.5))
                                    });
                                });
                            }
                        }
                        if cue.effect == Effect::PopupPaper {
                            let s = &mut cue.paper;
                            crate::theme::labeled(ui, "Folds", |ui| {
                                ui.add(egui::Slider::new(&mut s.folds, 1..=12))
                            });
                            crate::theme::labeled(ui, "Perspective depth", |ui| {
                                ui.add(egui::Slider::new(&mut s.depth, 0.0..=2.))
                            });
                            crate::theme::labeled(ui, "Shadow strength", |ui| {
                                ui.add(egui::Slider::new(&mut s.shadow, 0.0..=1.))
                            });
                            if crate::inspector::advanced(ui) {
                                egui::CollapsingHeader::new("Advanced").show(ui, |ui| {
                                    ui.checkbox(&mut s.creases, "Show crease lines");
                                });
                            }
                        }
                        if cue.effect == Effect::Twist {
                            use press::LensAxis::*;
                            let s = &mut cue.twist;
                            choices(
                                ui,
                                "Twist axis",
                                &mut s.axis,
                                &[(Horizontal, "Horizontal"), (Vertical, "Vertical")],
                            );
                            choices(
                                ui,
                                "Untwists from",
                                &mut s.reverse,
                                &[(false, "First end"), (true, "Opposite end")],
                            );
                            crate::theme::labeled(ui, "Twist turns", |ui| {
                                ui.add(egui::Slider::new(&mut s.turns, 0.0..=3.))
                            });
                            crate::theme::labeled(ui, "Shrink while twisted", |ui| {
                                ui.add(egui::Slider::new(&mut s.shrink, 0.0..=0.8))
                            });
                            if crate::inspector::advanced(ui) {
                                egui::CollapsingHeader::new("Advanced").show(ui, |ui| {
                                    crate::theme::labeled(ui, "Back-face darkness", |ui| {
                                        ui.add(egui::Slider::new(&mut s.darkness, 0.0..=1.))
                                    });
                                });
                            }
                        }
                        if cue.effect == Effect::Weave {
                            let s = &mut cue.weave;
                            crate::theme::labeled(ui, "Threads", |ui| {
                                ui.add(egui::Slider::new(&mut s.threads, 2..=20))
                            });
                            crate::theme::labeled(ui, "Thread travel", |ui| {
                                ui.add(egui::Slider::new(&mut s.travel, 0.0..=2.))
                            });
                        }
                        if cue.effect == Effect::LensPass {
                            let s = &mut cue.lens_pass;
                            choices(
                                ui,
                                "Lens enters from",
                                &mut s.direction,
                                &sections::Direction::ALL,
                            );
                            crate::theme::labeled(ui, "Magnification", |ui| {
                                ui.add(egui::Slider::new(&mut s.magnification, 1.0..=3.5))
                            });
                            crate::theme::labeled(ui, "Lens size", |ui| {
                                ui.add(egui::Slider::new(&mut s.size, 0.1..=1.2))
                            });
                            if crate::inspector::advanced(ui) {
                                egui::CollapsingHeader::new("Advanced").show(ui, |ui| {
                                    crate::theme::labeled(ui, "Bobbing", |ui| {
                                        ui.add(egui::Slider::new(&mut s.bob, 0.0..=1.))
                                    });
                                    ui.checkbox(&mut s.rim, "Show rim and highlight");
                                });
                            }
                        }
                        if cue.effect == Effect::Zipper {
                            let s = &mut cue.zipper;
                            choices(ui, "Zip from", &mut s.direction, &sections::Direction::ALL);
                            crate::theme::labeled(ui, "Tooth size", |ui| {
                                ui.add(egui::Slider::new(&mut s.tooth, 0.35..=2.5))
                            });
                            crate::theme::labeled(ui, "Edge spread", |ui| {
                                ui.add(egui::Slider::new(&mut s.spread, 0.35..=2.5))
                            });
                            if crate::inspector::advanced(ui) {
                                egui::CollapsingHeader::new("Advanced").show(ui, |ui| {
                                    ui.checkbox(&mut s.hardware, "Show teeth and slider");
                                    choices(ui, "Zip colour", &mut s.color, &zipper::Finish::ALL);
                                });
                            }
                        }
                        if cue.effect == Effect::MaterialSweep {
                            let s = &mut cue.sweep;
                            choices(ui, "Sweep from", &mut s.direction, &sweep::Direction::ALL);
                            choices(ui, "Band material", &mut s.material, &sweep::Material::ALL);
                            crate::theme::labeled(ui, "Band width", |ui| {
                                ui.add(egui::Slider::new(&mut s.width, 0.06..=0.65))
                            });
                            if crate::inspector::advanced(ui) {
                                egui::CollapsingHeader::new("Advanced").show(ui, |ui| {
                                    choices(ui, "Sketch lines", &mut s.sketch, &sweep::Sketch::ALL);
                                });
                            }
                        }
                        if cue.effect == Effect::Dimension {
                            let s = &mut cue.dimension;
                            for (label, value) in [
                                ("Width label", &mut s.width),
                                ("Height label", &mut s.height),
                            ] {
                                ui.horizontal(|ui| {
                                    ui.label(label);
                                    ui.add(
                                        egui::TextEdit::singleline(value)
                                            .char_limit(64)
                                            .hint_text("Automatic"),
                                    );
                                });
                            }
                            choices(
                                ui,
                                "Measure line colour",
                                &mut s.color,
                                &dimension::MeasureColor::ALL,
                            );
                            if crate::inspector::advanced(ui) {
                                egui::CollapsingHeader::new("Advanced").show(ui, |ui| {
                                    crate::theme::labeled(ui, "Label size", |ui| {
                                        ui.add(egui::Slider::new(&mut s.label_size, 0.45..=2.5))
                                    });
                                    ui.checkbox(&mut s.corners, "Show corner points");
                                });
                            }
                        }
                        if cue.effect == Effect::MagneticSnap {
                            let s = &mut cue.snap;
                            crate::theme::labeled(ui, "Offset distance", |ui| {
                                ui.add(egui::Slider::new(&mut s.offset, 0.0..=2.5))
                            });
                            crate::theme::labeled(ui, "Jitter while waiting", |ui| {
                                ui.add(egui::Slider::new(&mut s.jitter, 0.0..=2.5))
                            });
                            if crate::inspector::advanced(ui) {
                                egui::CollapsingHeader::new("Advanced").show(ui, |ui| {
                                    crate::theme::labeled(ui, "Max parts", |ui| {
                                        ui.add(egui::Slider::new(&mut s.max_parts, 1..=64))
                                    });
                                });
                            }
                        }
                        if cue.effect == Effect::FilmBurn {
                            let s = &mut cue.burn;
                            choices(ui, "Burn from", &mut s.origin, &burn::Origin::ALL);
                            crate::theme::labeled(ui, "Raggedness", |ui| {
                                ui.add(egui::Slider::new(&mut s.raggedness, 0.0..=1.))
                            });
                            crate::theme::labeled(ui, "Burn edge width", |ui| {
                                ui.add(egui::Slider::new(&mut s.width, 0.02..=0.35))
                            });
                            if crate::inspector::advanced(ui) {
                                egui::CollapsingHeader::new("Advanced").show(ui, |ui| {
                                    crate::theme::labeled(ui, "Brightness", |ui| {
                                        ui.add(egui::Slider::new(&mut s.brightness, 0.0..=2.))
                                    });
                                    choices(ui, "Flame colour", &mut s.flame, &burn::Flame::ALL);
                                });
                            }
                        }
                        if cue.effect == Effect::WaveWarp {
                            use press::LensAxis::{Horizontal, Vertical};
                            let s = &mut cue.wave;
                            crate::theme::labeled(ui, "Amplitude", |ui| {
                                ui.add(egui::Slider::new(&mut s.amplitude, 0.0..=0.45))
                            });
                            crate::theme::labeled(ui, "Wavelength", |ui| {
                                ui.add(egui::Slider::new(&mut s.wavelength, 0.18..=1.5))
                            });
                            crate::theme::labeled(ui, "Wave speed", |ui| {
                                ui.add(egui::Slider::new(&mut s.speed, 0.0..=3.))
                            });
                            choices(
                                ui,
                                "Travel direction",
                                &mut s.axis,
                                &[(Horizontal, "Horizontal"), (Vertical, "Vertical")],
                            );
                            if crate::inspector::advanced(ui) {
                                egui::CollapsingHeader::new("Advanced").show(ui, |ui| {
                                    crate::theme::labeled(ui, "Wave layers", |ui| {
                                        ui.add(egui::Slider::new(&mut s.layers, 1..=4))
                                    });
                                    choices(ui, "Pin an edge", &mut s.pin, &sections::WavePin::ALL);
                                });
                            }
                        }
                        if cue.effect == Effect::LightRays {
                            let s = &mut cue.rays;
                            crate::theme::labeled(ui, "Brightness", |ui| {
                                ui.add(egui::Slider::new(&mut s.brightness, 0.0..=2.))
                            });
                            crate::theme::labeled(ui, "Ray length", |ui| {
                                ui.add(egui::Slider::new(&mut s.length, 0.0..=1.5))
                            });
                            choices(ui, "Ray spread", &mut s.spread, &rays::Spread::ALL);
                            crate::theme::labeled(ui, "Ray direction (deg)", |ui| {
                                ui.add_enabled(
                                    s.spread == rays::Spread::Directional,
                                    egui::Slider::new(&mut s.direction, -180..=180),
                                )
                            });
                        }
                        if cue.effect == Effect::PageTurn {
                            let s = &mut cue.page;
                            choices(ui, "Turn from", &mut s.origin, &page::Origin::ALL);
                            crate::theme::labeled(ui, "Curve", |ui| {
                                ui.add(egui::Slider::new(&mut s.curve, 0.03..=0.45))
                            });
                            if crate::inspector::advanced(ui) {
                                egui::CollapsingHeader::new("Advanced").show(ui, |ui| {
                                    crate::theme::labeled(ui, "Fold angle (deg)", |ui| {
                                        ui.add(egui::Slider::new(&mut s.angle, -75..=75))
                                    });
                                    crate::theme::labeled(ui, "Shading", |ui| {
                                        ui.add(egui::Slider::new(&mut s.shading, 0.0..=2.))
                                    });
                                    choices(ui, "Back colour", &mut s.back, &page::Back::ALL);
                                });
                            }
                        }
                        if cue.effect == Effect::SlideBend {
                            let s = &mut cue.bend;
                            choices(ui, "Direction", &mut s.direction, &sections::Direction::ALL);
                            crate::theme::labeled(ui, "Strength", |ui| {
                                ui.add(egui::Slider::new(&mut s.strength, 0.0..=2.))
                            });
                        }
                        if cue.effect == Effect::ColourShards {
                            let s = &mut cue.shards;
                            crate::theme::labeled(ui, "Spread", |ui| {
                                ui.add(egui::Slider::new(&mut s.spread, 0.0..=2.5))
                            });
                            if crate::inspector::advanced(ui) {
                                egui::CollapsingHeader::new("Advanced").show(ui, |ui| {
                                    crate::theme::labeled(ui, "Shards", |ui| {
                                        ui.add(egui::Slider::new(&mut s.count, 4..=128))
                                    });
                                });
                            }
                        }
                        if cue.effect == Effect::ParticleScatter {
                            let s = &mut cue.scatter;
                            crate::theme::labeled(ui, "Spread", |ui| {
                                ui.add(egui::Slider::new(&mut s.spread, 0.0..=2.5))
                            });
                            if crate::inspector::advanced(ui) {
                                egui::CollapsingHeader::new("Advanced").show(ui, |ui| {
                                    crate::theme::labeled(ui, "Particle size", |ui| {
                                        ui.add(egui::Slider::new(&mut s.size, 2..=18))
                                    });
                                });
                            }
                        }
                        if cue.effect == Effect::GlassShatter {
                            let s = &mut cue.shatter;
                            crate::theme::labeled(ui, "Spread", |ui| {
                                ui.add(egui::Slider::new(&mut s.spread, 0.0..=2.5))
                            });
                            if crate::inspector::advanced(ui) {
                                egui::CollapsingHeader::new("Advanced").show(ui, |ui| {
                                    crate::theme::labeled(ui, "Shards", |ui| {
                                        ui.add(egui::Slider::new(&mut s.count, 4..=128))
                                    });
                                    ui.checkbox(&mut s.edges, "Show shard edges");
                                });
                            }
                        }
                        if cue.effect == Effect::MagicTrail {
                            choices(
                                ui,
                                "Trail direction",
                                &mut cue.trail,
                                &trail::Direction::ALL,
                            );
                        }
                        if matches!(
                            cue.effect,
                            Effect::DamageFixed | Effect::DamageAgeing | Effect::DamageRestore
                        ) {
                            let s = &mut cue.damage;
                            choices(ui, "Material", &mut s.material, &damage::Material::ALL);
                            crate::theme::labeled(ui, "Damage level", |ui| {
                                ui.add(egui::Slider::new(&mut s.level, 0.0..=1.))
                            });
                            choices(ui, "Starts from", &mut s.origin, &damage::Origin::ALL);
                            choices(ui, "Moss colour", &mut s.palette, &damage::Moss::ALL);
                            for (label, value) in s.strengths() {
                                crate::theme::labeled(ui, label, |ui| {
                                    ui.add(egui::Slider::new(value, 0.0..=2.))
                                });
                            }
                            ui.checkbox(&mut s.crumbs, "Crumbs falling from the edge");
                            if crate::inspector::advanced(ui) {
                                egui::CollapsingHeader::new("Advanced").show(ui, |ui| {
                                    crate::theme::labeled(ui, "Crack width", |ui| {
                                        ui.add(egui::Slider::new(&mut s.crack_width, 0.25..=2.))
                                    });
                                    crate::theme::labeled(ui, "Crack depth", |ui| {
                                        ui.add(egui::Slider::new(&mut s.crack_depth, 0.0..=2.))
                                    });
                                    crate::theme::labeled(ui, "Detail size", |ui| {
                                        ui.add(egui::Slider::new(&mut s.detail, 0.5..=2.))
                                    });
                                    ui.add(
                                        egui::DragValue::new(&mut s.seed)
                                            .prefix("Shuffle the damage pattern "),
                                    );
                                });
                            }
                        }
                        let mut audible = cue.sound.is_some();
                        if ui.checkbox(&mut audible, "Add sound effect").changed() {
                            cue.sound = audible.then_some(sound::Sound::Auto);
                        }
                        if let Some(sound) = &mut cue.sound {
                            choices(ui, "Sound", sound, &sound::Sound::ALL);
                            crate::theme::labeled(ui, "Sound volume", |ui| {
                                ui.add(egui::Slider::new(&mut cue.volume, 0.0..=1.))
                            });
                        }
                        choices(ui, "Timing curve", &mut cue.curve, &Curve::ALL);
                        ui.add(
                            egui::DragValue::new(&mut cue.duration)
                                .range(0.01..=120.)
                                .speed(0.05)
                                .suffix(" s")
                                .prefix("Duration "),
                        );
                        let mut looping = cue.cycles > 1;
                        if ui.checkbox(&mut looping, "Loop preset").changed() {
                            cue.cycles = if looping { 2 } else { 1 };
                        }
                        if looping {
                            ui.add(
                                egui::DragValue::new(&mut cue.cycles)
                                    .range(2..=32)
                                    .prefix("Cycles "),
                            );
                        }
                        ui.horizontal_wrapped(|ui| {
                            let edge = if exit { "Clip end" } else { "Clip start" };
                            let mut at_edge = cue.clone();
                            at_edge.at_edge(clock, span);
                            if ui.selectable_label(*cue == at_edge, edge).clicked() {
                                *cue = at_edge;
                            }
                            if ui
                                .add_enabled(
                                    (span.0..span.1).contains(&time),
                                    egui::Button::new("Start at playhead"),
                                )
                                .clicked()
                            {
                                cue.at_edge(clock, span);
                                cue.offset = Some((time - clock[0]).max(0.));
                            }
                        });
                        if let Some(offset) = cue.offset {
                            ui.label(format!("Starts at {:.2} s", clock[0] + offset));
                        }
                    });
                }
            });
        });
    if motion != meta.motion {
        project.meta_mut(index).motion = motion;
    }
}
