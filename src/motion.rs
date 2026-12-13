//! Screen-space motion shared by timed graphic layers in the editor and export.
use crate::project::Layer;
use egui::{Painter, Pos2, Rect, Vec2, emath::TSTransform, layers::ShapeIdx};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Effect {
    #[default]
    Fade,
    SlideLeft,
    Rise,
    Zoom,
    Wipe,
    Curtain,
    Impact,
    Ink,
    Saber,
    Registration,
    Anamorphic,
    Domino,
    Gate,
    Polarized,
    Ribbon,
    PopupPaper,
    Twist,
    Weave,
    LensPass,
    Zipper,
    MaterialSweep,
    Dimension,
    MagneticSnap,
    FilmBurn,
    WaveWarp,
    LightRays,
    PageTurn,
    SlideBend,
    ColourShards,
    ParticleScatter,
    GlassShatter,
    MagicTrail,
    DamageFixed,
    DamageAgeing,
    DamageRestore,
    SlideRight,
    SlideTop,
    Flip,
    Glitch,
    Hologram,
}
impl Effect {
    const ALL: [(Self, &'static str); 40] = [
        (Self::Fade, "Fade"),
        (Self::SlideLeft, "Slide from left"),
        (Self::Rise, "Rise"),
        (Self::Zoom, "Zoom"),
        (Self::Wipe, "Wipe from left"),
        (Self::Curtain, "Open from centre"),
        (Self::Impact, "Construction impact"),
        (Self::Ink, "Ink flood"),
        (Self::Saber, "Energy saber"),
        (Self::Registration, "CMYK registration"),
        (Self::Anamorphic, "Anamorphic reveal"),
        (Self::Domino, "Domino trigger"),
        (Self::Gate, "Silhouette gate"),
        (Self::Polarized, "Polarized reveal"),
        (Self::Ribbon, "Ribbon wrap"),
        (Self::PopupPaper, "Pop-up paper"),
        (Self::Twist, "Twist reveal"),
        (Self::Weave, "Weave reveal"),
        (Self::LensPass, "Lens pass"),
        (Self::Zipper, "Zipper reveal"),
        (Self::MaterialSweep, "Material sweep"),
        (Self::Dimension, "Dimension reveal"),
        (Self::MagneticSnap, "Magnetic snap"),
        (Self::FilmBurn, "Film burn"),
        (Self::WaveWarp, "Wave warp"),
        (Self::LightRays, "Light rays"),
        (Self::PageTurn, "Page turn"),
        (Self::SlideBend, "Slide and bend"),
        (Self::ColourShards, "Colour shard assemble"),
        (Self::ParticleScatter, "Particle scatter"),
        (Self::GlassShatter, "Glass shatter"),
        (Self::MagicTrail, "Magic light trail"),
        (Self::DamageFixed, "Damage | Fixed state"),
        (Self::DamageAgeing, "Damage | Ageing"),
        (Self::DamageRestore, "Damage | Restore"),
        (Self::SlideRight, "Slide from right"),
        (Self::SlideTop, "Slide from top"),
        (Self::Flip, "Flip"),
        (Self::Glitch, "Glitch"),
        (Self::Hologram, "Hologram"),
    ];
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Curve {
    Linear,
    In,
    Out,
    #[default]
    InOut,
    Sine,
    Cinematic,
}
impl Curve {
    const ALL: [(Self, &'static str); 6] = [
        (Self::Linear, "Linear"),
        (Self::In, "Ease in"),
        (Self::Out, "Ease out"),
        (Self::InOut, "Ease in-out"),
        (Self::Sine, "Sine"),
        (Self::Cinematic, "Cinematic"),
    ];
    fn sample(self, x: f32) -> f32 {
        use crate::{anim::ease, project::Ease};
        match self {
            Self::Linear => x,
            Self::In => x.powi(3),
            Self::Out => ease(Ease::Out, x),
            Self::InOut => ease(Ease::InOut, x),
            Self::Sine => (1. - (std::f32::consts::PI * x).cos()) * 0.5,
            Self::Cinematic => ease(Ease::Cinematic, x),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Cue {
    pub effect: Effect,
    pub curve: Curve,
    pub duration: f32,
    pub cycles: u8,
    pub impact: impact::Impact,
    #[serde(skip_serializing_if = "is_default")]
    pub ink: reveal::Ink,
    #[serde(skip_serializing_if = "is_default")]
    pub saber: reveal::Saber,
    #[serde(skip_serializing_if = "is_default")]
    pub registration: press::Registration,
    #[serde(skip_serializing_if = "is_default")]
    pub lens: press::Lens,
    #[serde(skip_serializing_if = "is_default")]
    pub flip_axis: press::LensAxis,
    #[serde(skip_serializing_if = "is_default")]
    pub glitch: optics::Glitch,
    #[serde(skip_serializing_if = "is_default")]
    pub hologram: reveal::Hologram,
    #[serde(skip_serializing_if = "is_default")]
    pub domino: sections::Domino,
    #[serde(skip_serializing_if = "is_default")]
    pub gate: sections::Gate,
    #[serde(skip_serializing_if = "is_default")]
    pub polarized: glass::Polarized,
    #[serde(skip_serializing_if = "is_default")]
    pub ribbon: sections::Ribbon,
    #[serde(skip_serializing_if = "is_default")]
    pub paper: paper::Popup,
    #[serde(skip_serializing_if = "is_default")]
    pub twist: paper::Twist,
    #[serde(skip_serializing_if = "is_default")]
    pub weave: optics::Weave,
    #[serde(skip_serializing_if = "is_default")]
    pub lens_pass: optics::LensPass,
    #[serde(skip_serializing_if = "is_default")]
    pub zipper: zipper::Zipper,
    #[serde(skip_serializing_if = "is_default")]
    pub sweep: sweep::Sweep,
    #[serde(skip_serializing_if = "is_default")]
    pub dimension: dimension::Settings,
    #[serde(skip_serializing_if = "is_default")]
    pub snap: snap::Settings,
    #[serde(skip_serializing_if = "is_default")]
    pub burn: burn::Settings,
    #[serde(skip_serializing_if = "is_default")]
    pub wave: sections::Wave,
    #[serde(skip_serializing_if = "is_default")]
    pub rays: rays::Settings,
    #[serde(skip_serializing_if = "is_default")]
    pub page: page::Settings,
    #[serde(skip_serializing_if = "is_default")]
    pub bend: sections::Bend,
    #[serde(skip_serializing_if = "is_default")]
    pub shards: shards::Settings,
    #[serde(skip_serializing_if = "is_default")]
    pub scatter: scatter::Settings,
    #[serde(skip_serializing_if = "is_default")]
    pub shatter: shatter::Settings,
    #[serde(skip_serializing_if = "is_default")]
    pub trail: trail::Direction,
    #[serde(skip_serializing_if = "is_default")]
    pub damage: damage::Settings,
    pub sound: Option<sound::Sound>,
    pub volume: f32,
    /// Insets from the original animation span when applying to an already cut clip.
    pub window: [f32; 2],
    /// Seconds from the original clip start to the start of this cue.
    pub offset: Option<f32>,
}
fn is_default<T: Default + PartialEq>(v: &T) -> bool {
    *v == T::default()
}
pub(super) fn bounded(v: f32, min: f32, max: f32, default: f32) -> f32 {
    if v.is_finite() {
        v.clamp(min, max)
    } else {
        default
    }
}
impl Default for Cue {
    fn default() -> Self {
        Self {
            effect: Effect::Fade,
            curve: Curve::InOut,
            duration: 0.75,
            cycles: 1,
            impact: Default::default(),
            ink: Default::default(),
            saber: Default::default(),
            registration: Default::default(),
            lens: Default::default(),
            flip_axis: Default::default(),
            glitch: Default::default(),
            hologram: Default::default(),
            domino: Default::default(),
            gate: Default::default(),
            polarized: Default::default(),
            ribbon: Default::default(),
            paper: Default::default(),
            twist: Default::default(),
            weave: Default::default(),
            lens_pass: Default::default(),
            zipper: Default::default(),
            sweep: Default::default(),
            dimension: Default::default(),
            snap: Default::default(),
            burn: Default::default(),
            wave: Default::default(),
            rays: Default::default(),
            page: Default::default(),
            bend: Default::default(),
            shards: Default::default(),
            scatter: Default::default(),
            shatter: Default::default(),
            trail: Default::default(),
            damage: Default::default(),
            sound: None,
            volume: 0.8,
            window: [0.; 2],
            offset: None,
        }
    }
}
impl Cue {
    fn select(&mut self, effect: Effect) {
        let default_duration = |effect| match effect {
            Effect::Polarized | Effect::Dimension => 1.6,
            Effect::Ribbon
            | Effect::Twist
            | Effect::Zipper
            | Effect::MagneticSnap
            | Effect::MagicTrail => 1.3,
            Effect::PopupPaper | Effect::MaterialSweep | Effect::FilmBurn | Effect::PageTurn => 1.4,
            Effect::Weave | Effect::WaveWarp | Effect::LightRays | Effect::ParticleScatter => 1.2,
            Effect::LensPass => 1.5,
            Effect::SlideBend | Effect::GlassShatter => 1.,
            Effect::ColourShards => 1.1,
            Effect::DamageFixed => 2.,
            Effect::DamageAgeing | Effect::DamageRestore => 2.4,
            _ => Cue::default().duration,
        };
        if self.effect != effect
            && matches!(
                effect,
                Effect::Polarized
                    | Effect::Ribbon
                    | Effect::PopupPaper
                    | Effect::Twist
                    | Effect::Weave
                    | Effect::LensPass
                    | Effect::Zipper
                    | Effect::MaterialSweep
                    | Effect::Dimension
                    | Effect::MagneticSnap
                    | Effect::FilmBurn
                    | Effect::WaveWarp
                    | Effect::LightRays
                    | Effect::PageTurn
                    | Effect::SlideBend
                    | Effect::ColourShards
                    | Effect::ParticleScatter
                    | Effect::GlassShatter
                    | Effect::MagicTrail
                    | Effect::DamageFixed
                    | Effect::DamageAgeing
                    | Effect::DamageRestore
            )
        {
            if self.duration == default_duration(self.effect) {
                self.duration = default_duration(effect);
            }
            if self.curve == Curve::default() {
                self.curve = Curve::Linear;
            }
        }
        self.effect = effect;
    }
    fn at_edge(&mut self, clock: [f32; 2], span: (f32, f32)) {
        self.window = [(span.0 - clock[0]).max(0.), (clock[1] - span.1).max(0.)];
        self.offset = None;
    }
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Motion {
    pub entrance: Option<Cue>,
    pub exit: Option<Cue>,
}
impl Motion {
    pub fn is_empty(&self) -> bool {
        self.entrance.is_none() && self.exit.is_none()
    }
    pub fn normalize(&mut self) {
        for cue in self.entrance.iter_mut().chain(&mut self.exit) {
            cue.duration = if cue.duration.is_finite() {
                cue.duration.clamp(0.01, 120.)
            } else {
                Cue::default().duration
            };
            cue.domino.normalize();
            cue.glitch.normalize();
            cue.hologram.lines = cue.hologram.lines.clamp(4, 32);
            cue.gate.rim = bounded(cue.gate.rim, 0., 0.5, 0.23);
            cue.polarized.normalize();
            cue.ribbon.normalize();
            cue.paper.normalize();
            cue.twist.normalize();
            cue.weave.normalize();
            cue.lens_pass.normalize();
            cue.zipper.normalize();
            cue.sweep.normalize();
            cue.dimension.normalize();
            cue.snap.normalize();
            cue.burn.normalize();
            cue.wave.normalize();
            cue.rays.normalize();
            cue.page.normalize();
            cue.bend.normalize();
            cue.shards.normalize();
            cue.scatter.normalize();
            cue.shatter.normalize();
            cue.damage.normalize();
            cue.ink.normalize();
            cue.saber.normalize();
            cue.registration.angle = bounded(cue.registration.angle, -180., 180., -22.5);
            cue.registration.spread = bounded(cue.registration.spread, 0., 2., 0.65);
            cue.lens.squeeze = bounded(cue.lens.squeeze, 0., 1., 0.6);
            cue.lens.stretch = bounded(cue.lens.stretch, 0., 2., 0.5);
            cue.cycles = cue.cycles.clamp(1, 32);
            cue.impact.force = if cue.impact.force.is_finite() {
                cue.impact.force.clamp(0.1, 2.)
            } else {
                1.
            };
            cue.volume = if cue.volume.is_finite() {
                cue.volume.clamp(0., 1.)
            } else {
                0.8
            };
            for inset in &mut cue.window {
                if !inset.is_finite() || *inset < 0. {
                    *inset = 0.;
                }
            }
            cue.offset = cue.offset.filter(|x| x.is_finite()).map(|x| x.max(0.));
        }
    }
    pub fn extend_clock(&mut self, original: [f32; 2], expanded: [f32; 2]) {
        for cue in self.entrance.iter_mut().chain(&mut self.exit) {
            let head = original[0] - expanded[0];
            if let Some(offset) = &mut cue.offset {
                *offset += head;
            }
            if cue.window[0] > 0. {
                cue.window[0] += head;
            }
            if cue.window[1] > 0. {
                cue.window[1] += expanded[1] - original[1];
            }
        }
    }
    pub fn eligible(layer: &Layer) -> bool {
        matches!(
            layer,
            Layer::Arrow { .. }
                | Layer::Title { .. }
                | Layer::TextFx { .. }
                | Layer::Template { .. }
                | Layer::Chart { .. }
                | Layer::Callout { .. }
        )
    }
    pub fn for_layer(&self, evaluated: &Layer, duration: f32, time: f32) -> Sample {
        if self.is_empty() {
            return Sample::default();
        }
        let (start, end) = crate::timeline::span(evaluated, duration);
        self.sample([start, end], time)
    }
    fn windows(&self, clock: [f32; 2]) -> [Option<Window<'_>>; 2] {
        let length = (clock[1] - clock[0]).max(0.);
        let edge_duration = self
            .entrance
            .iter()
            .chain(&self.exit)
            .filter(|c| c.offset.is_none() && !(c.effect == Effect::DamageFixed && c.cycles > 1))
            .map(|c| c.duration * f32::from(c.cycles))
            .sum::<f32>();
        let enter_inset = self
            .entrance
            .as_ref()
            .filter(|c| c.offset.is_none())
            .map_or(0., |c| c.window[0]);
        let exit_inset = self
            .exit
            .as_ref()
            .filter(|c| c.offset.is_none())
            .map_or(0., |c| c.window[1]);
        let available = (length - enter_inset - exit_inset).max(0.);
        let fit = if edge_duration > available {
            available / edge_duration
        } else {
            1.
        };
        [(self.entrance.as_ref(), false), (self.exit.as_ref(), true)].map(|(cue, exit)| {
            let cue = cue?;
            let cycles = f32::from(cue.cycles.max(1));
            let duration = cue.duration * cycles * if cue.offset.is_none() { fit } else { 1. };
            let head = cue.window[0].min(length);
            let end = (length - cue.window[1]).clamp(head, length);
            let duration = if cue.effect == Effect::DamageFixed && cue.cycles > 1 {
                end - head
            } else {
                duration.min(end - head)
            };
            let start = cue
                .offset
                .unwrap_or(if exit { end - duration } else { head })
                .clamp(head, end);
            let duration = duration.min(end - start);
            Some(Window {
                cue,
                start: clock[0] + start,
                duration,
                exit,
            })
        })
    }
    pub fn sample(&self, clock: [f32; 2], time: f32) -> Sample {
        let mut s = Sample::default();
        for Window {
            cue,
            start,
            duration,
            exit,
        } in self.windows(clock).into_iter().flatten()
        {
            let cycles = f32::from(cue.cycles.max(1));
            let elapsed = time - start;
            let x = if duration > 0. {
                (elapsed / duration).clamp(0., 1.)
            } else {
                f32::from(elapsed >= 0.)
            };
            let x = if x < 1. { (x * cycles).fract() } else { 1. };
            let eased = cue.curve.sample(x);
            if cue.effect == Effect::Saber {
                let looped = cue.saber.mode == reveal::SaberMode::Loop;
                let retract = match cue.saber.mode {
                    reveal::SaberMode::Auto => exit,
                    reveal::SaberMode::Retract => true,
                    _ => false,
                };
                let phase = if retract { 1. - eased } else { eased };
                if phase > 0. && phase < 1. {
                    s.patterns[usize::from(exit)] = Some(reveal::Pattern::Saber(cue.saber, phase));
                } else if !looped && phase <= 0. {
                    s.alpha = 0.;
                }
                continue;
            }
            if matches!(
                cue.effect,
                Effect::DamageFixed | Effect::DamageAgeing | Effect::DamageRestore
            ) {
                let severity = match cue.effect {
                    Effect::DamageFixed => f32::from(elapsed >= 0. && elapsed < duration),
                    Effect::DamageAgeing => eased,
                    Effect::DamageRestore => 1. - eased,
                    _ => unreachable!(),
                };
                let level = cue.damage.level * severity;
                if level > 0. {
                    s.damage[usize::from(exit)] = Some(damage::Surface {
                        settings: cue.damage,
                        level,
                        time: elapsed.max(0.),
                    });
                }
                continue;
            }
            let visible = if exit { 1. - eased } else { eased };
            if cue.effect == Effect::LightRays
                && (cue.rays.brightness <= 0. || cue.rays.length <= 0.)
            {
                continue;
            }
            if visible <= 0. {
                s.alpha = 0.;
            }
            match cue.effect {
                Effect::Saber
                | Effect::DamageFixed
                | Effect::DamageAgeing
                | Effect::DamageRestore => unreachable!(),
                Effect::Ink => {
                    if visible > 0. && visible < 1. {
                        s.patterns[usize::from(exit)] =
                            Some(reveal::Pattern::Ink(cue.ink, visible));
                    }
                }
                Effect::Registration => {
                    if visible > 0. && visible < 1. {
                        let next = press::Impression::sample(cue.registration, visible);
                        s.press = Some(s.press.map_or(next, |old| old.combine(next)));
                        s.alpha *= (visible * 5.).min(1.);
                    }
                }
                Effect::Anamorphic => s.lens = s.lens * cue.lens.scale(visible),
                Effect::Flip => {
                    if visible > 0. && visible < 1. {
                        s.folds[usize::from(exit)] =
                            Some((FoldStyle::Flip(cue.flip_axis), visible));
                    }
                }
                Effect::Glitch => {
                    if visible > 0. && visible < 1. && cue.glitch.strength > 0. {
                        s.folds[usize::from(exit)] = Some((FoldStyle::Glitch(cue.glitch), visible));
                        s.alpha *= (visible * 4.).min(1.);
                    }
                }
                Effect::Hologram => {
                    if visible > 0. && visible < 1. {
                        s.patterns[usize::from(exit)] =
                            Some(reveal::Pattern::Hologram(cue.hologram, visible));
                    }
                }
                Effect::Gate => {
                    if visible > 0. && visible < 1. {
                        s.patterns[usize::from(exit)] =
                            Some(reveal::Pattern::Gate(cue.gate, visible));
                    }
                }
                Effect::Domino => {
                    if visible > 0. && visible < 1. {
                        s.folds[usize::from(exit)] = Some((FoldStyle::Domino(cue.domino), visible));
                    }
                }
                Effect::Polarized => {
                    if visible > 0. && visible < 1. {
                        let glass = glass::Glass::new(cue.polarized, visible);
                        s.alpha *= glass.opacity();
                        s.glass[usize::from(exit)] = Some(glass);
                    }
                }
                Effect::Ribbon => {
                    if visible > 0. && visible < 1. {
                        s.folds[usize::from(exit)] = Some((FoldStyle::Ribbon(cue.ribbon), visible));
                        s.alpha *= (visible * 6.).min(1.);
                    }
                }
                Effect::PopupPaper => {
                    if visible > 0. && visible < 1. {
                        s.folds[usize::from(exit)] = Some((FoldStyle::Paper(cue.paper), visible));
                        s.alpha *= (visible * 10.).min(1.);
                    }
                }
                Effect::Twist => {
                    if visible > 0. && visible < 1. {
                        s.folds[usize::from(exit)] = Some((FoldStyle::Twist(cue.twist), visible));
                        s.alpha *= (visible * 7.).min(1.);
                    }
                }
                Effect::Weave => {
                    if visible > 0. && visible < 1. {
                        s.folds[usize::from(exit)] = Some((FoldStyle::Weave(cue.weave), visible));
                        s.alpha *= (visible * 8.).min(1.);
                    }
                }
                Effect::LensPass => {
                    if visible > 0. && visible < 1. {
                        s.folds[usize::from(exit)] =
                            Some((FoldStyle::Lens(cue.lens_pass), visible));
                        s.alpha *= (visible * 8.).min(1.);
                    }
                }
                Effect::Zipper => {
                    if visible > 0. && visible < 1. {
                        s.folds[usize::from(exit)] = Some((FoldStyle::Zipper(cue.zipper), visible));
                        s.alpha *= (visible * 10.).min(1.);
                    }
                }
                Effect::MaterialSweep => {
                    if visible > 0. && visible < 1. {
                        s.sweeps[usize::from(exit)] = Some((cue.sweep, visible));
                        s.alpha *= (visible * 9.).min(1.);
                    }
                }
                Effect::Dimension => {
                    if visible > 0. && visible < 1. {
                        s.dimensions[usize::from(exit)] = Some((cue.dimension.clone(), visible));
                        s.alpha *= ((visible - 0.28) / 0.48).clamp(0.001, 1.);
                    }
                }
                Effect::MagneticSnap => {
                    if visible > 0. && visible < 1. {
                        s.snaps[usize::from(exit)] = Some((cue.snap, visible));
                        s.alpha *= (visible * 8.).min(1.);
                    }
                }
                Effect::FilmBurn => {
                    if visible > 0. && visible < 1. {
                        s.patterns[usize::from(exit)] =
                            Some(reveal::Pattern::Burn(cue.burn, eased, exit));
                    }
                }
                Effect::WaveWarp => {
                    if visible > 0. && visible < 1. {
                        s.folds[usize::from(exit)] = Some((FoldStyle::Wave(cue.wave), visible));
                        s.alpha *= (visible * 8.).min(1.);
                    }
                }
                Effect::LightRays => {
                    if visible > 0. && visible < 1. {
                        s.rays[usize::from(exit)] = Some((cue.rays, visible));
                        s.alpha *= (visible * 6.).min(1.);
                    }
                }
                Effect::PageTurn => {
                    if visible > 0. && visible < 1. {
                        s.pages[usize::from(exit)] = Some((cue.page, visible));
                        s.alpha *= (visible * 8.).min(1.);
                    }
                }
                Effect::SlideBend => {
                    if visible > 0. && visible < 1. {
                        let remaining = (1. - visible / 0.62).max(0.);
                        s.displacement -= cue.bend.direction.vector() * (0.68 * remaining.powi(3));
                        s.alpha *= (visible * 8.).min(1.);
                        if cue.bend.bend(visible).abs() > 1e-5 {
                            s.folds[usize::from(exit)] = Some((FoldStyle::Bend(cue.bend), visible));
                        }
                    }
                }
                Effect::ColourShards => {
                    if visible > 0. && visible < 0.92 {
                        s.shards[usize::from(exit)] = Some((cue.shards, visible));
                    }
                }
                Effect::ParticleScatter => {
                    if visible > 0. && visible < 0.96 {
                        s.scatter[usize::from(exit)] = Some((cue.scatter, visible));
                    }
                }
                Effect::GlassShatter => {
                    if visible > 0. && visible < 1. {
                        s.shatter[usize::from(exit)] = Some((cue.shatter, visible));
                    }
                }
                Effect::MagicTrail => {
                    if visible > 0. && visible < 1. {
                        s.trails[usize::from(exit)] = Some((cue.trail, visible));
                    }
                }
                Effect::Impact => cue.impact.apply(&mut s, x, exit, cue.curve),
                Effect::Fade => s.alpha *= visible,
                Effect::SlideLeft => s.displacement.x -= 1. - visible,
                Effect::SlideRight => s.displacement.x += 1. - visible,
                Effect::SlideTop => s.displacement.y -= 1. - visible,
                Effect::Rise => s.displacement.y += 1. - visible,
                Effect::Zoom => s.scale *= 0.2 + 0.8 * visible,
                Effect::Wipe => s.wipe = s.wipe.min(visible),
                Effect::Curtain => s.curtain = s.curtain.min(visible),
            }
        }
        s
    }
}

#[derive(Clone, Copy)]
struct Window<'a> {
    cue: &'a Cue,
    start: f32,
    duration: f32,
    exit: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum FoldStyle {
    Flip(press::LensAxis),
    Glitch(optics::Glitch),
    Domino(sections::Domino),
    Ribbon(sections::Ribbon),
    Paper(paper::Popup),
    Twist(paper::Twist),
    Weave(optics::Weave),
    Lens(optics::LensPass),
    Zipper(zipper::Zipper),
    Wave(sections::Wave),
    Bend(sections::Bend),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Sample {
    alpha: f32,
    displacement: Vec2,
    scale: f32,
    wipe: f32,
    curtain: f32,
    patterns: [Option<reveal::Pattern>; 2],
    bursts: [Option<impact::Burst>; 2],
    impact_lift: f32,
    folds: [Option<(FoldStyle, f32)>; 2],
    glass: [Option<glass::Glass>; 2],
    sweeps: [Option<(sweep::Sweep, f32)>; 2],
    dimensions: [Option<(dimension::Settings, f32)>; 2],
    snaps: [Option<(snap::Settings, f32)>; 2],
    rays: [Option<(rays::Settings, f32)>; 2],
    pages: [Option<(page::Settings, f32)>; 2],
    shards: [Option<(shards::Settings, f32)>; 2],
    scatter: [Option<(scatter::Settings, f32)>; 2],
    shatter: [Option<(shatter::Settings, f32)>; 2],
    trails: [Option<(trail::Direction, f32)>; 2],
    damage: [Option<damage::Surface>; 2],
    press: Option<press::Impression>,
    lens: Vec2,
}
impl Default for Sample {
    fn default() -> Self {
        Self {
            alpha: 1.,
            displacement: Vec2::ZERO,
            scale: 1.,
            wipe: 1.,
            curtain: 1.,
            patterns: [None; 2],
            bursts: [None; 2],
            impact_lift: 0.,
            folds: [None; 2],
            glass: [None; 2],
            sweeps: [None; 2],
            dimensions: [None, None],
            snaps: [None; 2],
            rays: [None; 2],
            pages: [None; 2],
            shards: [None; 2],
            scatter: [None; 2],
            shatter: [None; 2],
            trails: [None; 2],
            damage: [None; 2],
            press: None,
            lens: Vec2::splat(1.),
        }
    }
}

pub enum HitMask {
    Parts(Vec<Rect>),
    Reveal(reveal::Field),
    Impressions([Rect; 5]),
    Fold(sections::Fold),
    Snap(snap::MovingParts),
}
impl HitMask {
    pub fn contains(&self, point: Pos2) -> bool {
        match self {
            Self::Parts(boxes) => boxes.iter().any(|r| r.contains(point)),
            Self::Fold(f) => f.contains(point),
            Self::Snap(f) => f.contains(point),
            Self::Reveal(f) => f.coverage(point) > 0.,
            Self::Impressions(rects) => rects.iter().any(|r| r.contains(point)),
        }
    }
}
/// The box and leader anchor use the same transform and mask as the painted content.
pub struct Hit {
    pub bounds: Option<Rect>,
    pub anchor: Option<Pos2>,
    pub masks: Vec<HitMask>,
    pub failed: bool,
}
impl Sample {
    fn ground_displacement(&self) -> Vec2 {
        self.displacement - Vec2::Y * self.impact_lift
    }
    pub fn needs_photo_maps(&self) -> bool {
        self.alpha > 0.
            && (self.press.is_some()
                || self.patterns.iter().any(Option::is_some)
                || self.glass.iter().any(Option::is_some)
                || self.pages.iter().any(Option::is_some)
                || self.shards.iter().any(Option::is_some)
                || self.shatter.iter().flatten().any(|(s, _)| s.edges)
                || self.needs_edges())
    }
    pub fn needs_edges(&self) -> bool {
        self.alpha > 0.
            && (self.sweeps.iter().any(Option::is_some)
                || self.rays.iter().any(Option::is_some)
                || self.damage.iter().any(Option::is_some))
    }
    pub fn needs_plates(&self) -> bool {
        self.alpha > 0.
            && self
                .press
                .is_some_and(|s| s.source != press::Source::Silhouette)
    }
    pub(crate) fn with_opacity(mut self, opacity: f32) -> Self {
        self.alpha *= opacity;
        self
    }

    pub fn paint(
        &self,
        painter: &Painter,
        viewport: Rect,
        anchor: Option<Pos2>,
        matte: Option<photo::Textures>,
        draw: impl FnOnce(&Painter) -> Option<Rect>,
    ) -> Hit {
        self.paint_parts(painter, viewport, anchor, matte, |p, _| (draw(p), vec![]))
    }
    pub fn paint_parts(
        &self,
        painter: &Painter,
        viewport: Rect,
        anchor: Option<Pos2>,
        matte: Option<photo::Textures>,
        draw: impl FnOnce(&Painter, &mut Vec<photo::Textures>) -> (Option<Rect>, Vec<Rect>),
    ) -> Hit {
        if *self == Self::default() {
            let (bounds, parts) = draw(painter, &mut Vec::new());
            return Hit {
                bounds,
                masks: if parts.is_empty() {
                    vec![]
                } else {
                    vec![HitMask::Parts(parts)]
                },
                failed: false,
                anchor,
            };
        }
        let empty = || Hit {
            bounds: None,
            anchor: None,
            masks: vec![],
            failed: false,
        };
        if self.alpha <= 0. {
            return empty();
        }
        let mut p = painter.clone();
        p.multiply_opacity(self.alpha);
        let first = p.add(egui::Shape::Noop);
        let mut photos = matte.into_iter().collect();
        let (mut hit, mut parts) = draw(&p, &mut photos);
        let mut anchor = anchor;
        let mut impressions = None;
        if self.press.is_some() || self.lens != Vec2::splat(1.) {
            let bounds = p.ctx().graphics_mut(|g| {
                g.entry(p.layer_id())
                    .all_entries()
                    .skip(first.0 + 1)
                    .map(|c| c.transform_after_tessellation * c.shape.visual_bounding_rect())
                    .filter(|r| r.is_finite() && r.is_positive())
                    .fold(Rect::NOTHING, Rect::union)
            });
            if !bounds.is_positive() {
                return empty();
            }
            let projection = press::Projection::new(bounds, self.lens, self.press);
            if !projection.paint(&p, ShapeIdx(first.0 + 1), &photos) {
                return Hit {
                    failed: true,
                    ..empty()
                };
            }
            hit = hit.map(|r| {
                let copies = projection.hit_boxes(r);
                if self.press.is_some() {
                    impressions = Some(copies);
                }
                copies.into_iter().fold(Rect::NOTHING, Rect::union)
            });
            if self.press.is_some() {
                parts = parts
                    .into_iter()
                    .flat_map(|r| projection.hit_boxes(r))
                    .collect();
            } else {
                for r in &mut parts {
                    *r = projection.hit_boxes(*r)[0];
                }
            }
            anchor = anchor.map(|a| projection.point(a));
        }
        let mut floor = None;
        let mut region = None;
        let mut hit = p.ctx().graphics_mut(|g| {
            let list = g.entry(p.layer_id());
            let mut bounds = Rect::NOTHING;
            for c in list.all_entries().skip(first.0 + 1) {
                let b = c.transform_after_tessellation * c.shape.visual_bounding_rect();
                if b.is_finite() && b.is_positive() {
                    bounds = bounds.union(b);
                }
            }
            if !bounds.is_positive() {
                return empty();
            }
            let pivot = bounds.center().to_vec2();
            let transform = TSTransform::new(
                pivot * (1. - self.scale) + self.displacement * viewport.size(),
                self.scale,
            );
            let mut mask = viewport.intersect(p.clip_rect());
            if self.wipe < 1. {
                mask.max.x = mask.max.x.min(
                    (transform * (bounds.left_top() + Vec2::X * bounds.width() * self.wipe)).x,
                );
            }
            if self.curtain < 1. {
                let width = bounds.width() * self.curtain;
                let band = Rect::from_center_size(
                    bounds.center(),
                    egui::vec2(width, bounds.height() + 2.),
                );
                mask = mask.intersect(transform * band);
            }
            for index in first.0 + 1..list.next_idx().0 {
                list.mutate_shape(ShapeIdx(index), |c| {
                    let original = c.clip_rect;
                    c.transform_after_tessellation = transform * c.transform_after_tessellation;
                    c.clip_rect = if original == p.clip_rect() {
                        mask
                    } else {
                        mask.intersect(transform * original)
                    };
                });
            }
            if self.bursts.iter().any(Option::is_some)
                || self
                    .folds
                    .iter()
                    .flatten()
                    .any(|(fold, _)| matches!(fold, FoldStyle::Paper(_)))
            {
                let ground = TSTransform::new(
                    pivot * (1. - self.scale) + self.ground_displacement() * viewport.size(),
                    self.scale,
                );
                floor = Some((ground * bounds, mask));
            }
            region = Some(transform * bounds);
            let mut masks: Vec<_> = impressions
                .map(|copies| HitMask::Impressions(copies.map(|r| (transform * r).intersect(mask))))
                .into_iter()
                .collect();
            if !parts.is_empty() {
                let boxes = parts
                    .into_iter()
                    .map(|r| (transform * r).intersect(mask))
                    .filter(Rect::is_positive)
                    .collect();
                masks.push(HitMask::Parts(boxes));
            }
            Hit {
                masks,
                failed: false,
                bounds: hit
                    .map(|b| (transform * b).intersect(mask))
                    .filter(Rect::is_positive),
                anchor: anchor.map(|a| transform * a).filter(|a| mask.contains(*a)),
            }
        });
        let mut shadows = Vec::new();
        let mut overlays = Vec::new();
        if let Some(bounds) = region {
            for surface in self.damage.into_iter().flatten() {
                if !surface.paint(&p, ShapeIdx(first.0 + 1), bounds, &photos) {
                    return Hit {
                        failed: true,
                        ..empty()
                    };
                }
            }
            for (direction, time) in self.trails.into_iter().flatten() {
                if !trail::paint(
                    direction,
                    time,
                    bounds,
                    &p,
                    ShapeIdx(first.0 + 1),
                    &mut hit,
                    [&mut shadows, &mut overlays],
                ) {
                    return Hit {
                        failed: true,
                        ..empty()
                    };
                }
            }
            for (sweep, time) in self.sweeps.into_iter().flatten() {
                if !sweep.paint(&p, ShapeIdx(first.0 + 1), bounds, time, &photos) {
                    return Hit {
                        bounds: None,
                        anchor: None,
                        failed: true,
                        masks: vec![],
                    };
                }
            }
            for glass in self.glass.into_iter().flatten() {
                if !glass.paint(&p, ShapeIdx(first.0 + 1), bounds, &photos) {
                    return Hit {
                        bounds: None,
                        anchor: None,
                        failed: true,
                        masks: vec![],
                    };
                }
            }
            for pattern in self.patterns.into_iter().flatten() {
                let mut field = reveal::Field::new(pattern, bounds);
                if !field.apply(&p, ShapeIdx(first.0 + 1), &photos) {
                    return Hit {
                        bounds: None,
                        anchor: None,
                        failed: true,
                        masks: vec![],
                    };
                }
                hit.bounds = hit
                    .bounds
                    .map(|r| r.intersect(field.extent))
                    .filter(Rect::is_positive);
                hit.anchor = hit.anchor.filter(|a| field.coverage(*a) > 0.);
                hit.masks.push(HitMask::Reveal(field));
            }
            for (fold, time) in self.folds.into_iter().flatten() {
                let pieces = match fold {
                    FoldStyle::Flip(axis) => optics::flip_pieces(bounds, axis, time),
                    FoldStyle::Glitch(glitch) => glitch.pieces(bounds, time),
                    FoldStyle::Domino(domino) => domino
                        .panels(bounds, time)
                        .into_iter()
                        .map(sections::Piece::Strip)
                        .collect(),
                    FoldStyle::Ribbon(ribbon) => ribbon
                        .panels(bounds, time)
                        .into_iter()
                        .map(sections::Piece::Strip)
                        .collect(),
                    FoldStyle::Paper(paper) => {
                        shadows.extend(paper.shadow(bounds, time));
                        paper.pieces(bounds, time)
                    }
                    FoldStyle::Twist(twist) => twist.pieces(bounds, time),
                    FoldStyle::Weave(weave) => weave.pieces(bounds, time),
                    FoldStyle::Lens(lens) => {
                        let effect = lens.frame(bounds, time);
                        overlays.extend(effect.overlay());
                        effect.pieces(bounds)
                    }
                    FoldStyle::Wave(wave) => wave
                        .panels(bounds, time)
                        .into_iter()
                        .map(sections::Piece::Strip)
                        .collect(),
                    FoldStyle::Bend(bend) => bend
                        .panels(bounds, time)
                        .into_iter()
                        .map(sections::Piece::Strip)
                        .collect(),
                    FoldStyle::Zipper(zipper) => {
                        let opening = zipper.frame(bounds, time);
                        overlays.extend(opening.overlay());
                        opening.pieces()
                    }
                };
                if !sections::apply(
                    &p,
                    ShapeIdx(first.0 + 1),
                    viewport.intersect(p.clip_rect()),
                    pieces,
                    &mut hit,
                ) {
                    return Hit {
                        bounds: None,
                        anchor: None,
                        failed: true,
                        masks: vec![],
                    };
                }
            }
            for (page, time) in self.pages.into_iter().flatten() {
                if !page.paint(&p, ShapeIdx(first.0 + 1), bounds, time, &photos, &mut hit) {
                    return Hit {
                        failed: true,
                        ..empty()
                    };
                }
            }
            for (shards, time) in self.shards.into_iter().flatten() {
                if !shards.paint(&p, ShapeIdx(first.0 + 1), bounds, time, &photos, &mut hit) {
                    return Hit {
                        failed: true,
                        ..empty()
                    };
                }
            }
            for (shatter, time) in self.shatter.into_iter().flatten() {
                if !shatter.paint(&p, ShapeIdx(first.0 + 1), bounds, time, &photos, &mut hit) {
                    return Hit {
                        failed: true,
                        ..empty()
                    };
                }
            }
            for (scatter, time) in self.scatter.into_iter().flatten() {
                if !scatter.paint(
                    &p,
                    ShapeIdx(first.0 + 1),
                    bounds,
                    viewport.height(),
                    time,
                    &mut hit,
                ) {
                    return Hit {
                        failed: true,
                        ..empty()
                    };
                }
            }
            for (snap, time) in self.snaps.into_iter().flatten() {
                if !snap.apply(&p, ShapeIdx(first.0 + 1), bounds, time, &mut hit) {
                    return Hit {
                        bounds: None,
                        anchor: None,
                        failed: true,
                        masks: vec![],
                    };
                }
            }
            if self.rays.iter().any(Option::is_some)
                && !rays::paint(&self.rays, &p, ShapeIdx(first.0 + 1), bounds, &photos)
            {
                return Hit {
                    failed: true,
                    ..empty()
                };
            }
            for (settings, time) in self.dimensions.iter().flatten() {
                settings.paint(painter, viewport, bounds, *time);
            }
        }
        if let Some((bounds, _)) = floor {
            for burst in self.bursts.into_iter().flatten() {
                burst.shapes(&mut shadows, bounds, viewport);
            }
        }
        if !shadows.is_empty() {
            p.with_clip_rect(floor.map_or(p.clip_rect(), |(_, mask)| mask))
                .set(first, egui::Shape::Vec(shadows));
        }
        if !overlays.is_empty() {
            p.add(egui::Shape::Vec(overlays));
        }
        hit
    }
}

pub(crate) mod arrow_hit;
pub mod burn;
pub mod damage;
pub mod dimension;
mod favorites;
pub mod glass;
pub mod impact;
pub mod optics;
pub mod page;
pub mod paper;
pub mod photo;
pub mod press;
pub mod rays;
pub mod reveal;
pub mod scatter;
pub mod sections;
pub mod shards;
pub mod shatter;
pub mod snap;
pub mod sound;
pub mod sweep;
pub mod trail;
pub mod zipper;
pub use favorites::Favorites;
mod editor;
pub use editor::controls;
#[cfg(test)]
mod tests;
