use super::Effect;
use std::{fs, io, path::PathBuf};

#[derive(Default)]
pub struct Favorites {
    dir: Option<PathBuf>,
    items: Vec<Effect>,
    pub(super) error: Option<String>,
}

impl Favorites {
    pub fn open(dir: PathBuf) -> Self {
        let items = Effect::ALL
            .iter()
            .map(|&(effect, _)| effect)
            .filter(|effect| dir.join(effect.filename()).is_file())
            .collect();
        Self {
            dir: Some(dir),
            items,
            error: None,
        }
    }

    pub(super) fn contains(&self, effect: Effect) -> bool {
        self.items.contains(&effect)
    }

    // Separate entries let two editor windows change different favorites independently.
    pub(super) fn set(&mut self, effect: Effect, enabled: bool) -> io::Result<()> {
        if let Some(dir) = &self.dir {
            let file = dir.join(effect.filename());
            if enabled {
                fs::create_dir_all(dir)?;
                fs::OpenOptions::new()
                    .append(true)
                    .create(true)
                    .open(file)?;
            } else if let Err(e) = fs::remove_file(file)
                && e.kind() != io::ErrorKind::NotFound
            {
                return Err(e);
            }
        }
        self.items.retain(|e| *e != effect);
        if enabled {
            self.items.push(effect);
        }
        Ok(())
    }
}

impl Effect {
    fn filename(self) -> &'static str {
        match self {
            Self::Domino => "domino-trigger",
            Self::Gate => "silhouette-gate",
            Self::Polarized => "polarized-reveal",
            Self::Ribbon => "ribbon-wrap",
            Self::PopupPaper => "pop-up-paper",
            Self::Twist => "twist-reveal",
            Self::Weave => "weave-reveal",
            Self::LensPass => "lens-pass",
            Self::Zipper => "zipper-reveal",
            Self::MaterialSweep => "material-sweep",
            Self::Dimension => "dimension-reveal",
            Self::MagneticSnap => "magnetic-snap",
            Self::FilmBurn => "film-burn",
            Self::WaveWarp => "wave-warp",
            Self::LightRays => "light-rays",
            Self::PageTurn => "page-turn",
            Self::SlideBend => "slide-and-bend",
            Self::ColourShards => "colour-shard-assemble",
            Self::ParticleScatter => "particle-scatter",
            Self::GlassShatter => "glass-shatter",
            Self::MagicTrail => "magic-light-trail",
            Self::DamageFixed => "damage-fixed",
            Self::DamageAgeing => "damage-ageing",
            Self::DamageRestore => "damage-restore",
            Self::Registration => "cmyk-registration",
            Self::Anamorphic => "anamorphic-reveal",
            Self::Ink => "ink-flood",
            Self::Saber => "energy-saber",
            Self::Impact => "impact",
            Self::Fade => "fade",
            Self::SlideLeft => "slide-left",
            Self::SlideRight => "slide-right",
            Self::SlideTop => "slide-top",
            Self::Rise => "rise",
            Self::Zoom => "zoom",
            Self::Flip => "flip",
            Self::Glitch => "glitch",
            Self::Hologram => "hologram",
            Self::Wipe => "wipe",
            Self::Curtain => "curtain",
        }
    }
}
