//! Original built-in sound effects. Versioned clip references resolve without a project-side asset directory.

mod browser;
mod catalogue;
mod synth;

pub use browser::{Action, Browser};
pub use catalogue::SOUNDS;

use crate::project::AudioClip;
use anyhow::{Context, Result, anyhow};
use std::{
    io::{BufWriter, Read, Write},
    path::{Path, PathBuf},
};

pub const RATE: u32 = 48_000;
const PREFIX: &str = "omv-sfx:v1/";
const HEADER_LEN: u64 = 44;

#[derive(Clone, Copy)]
pub struct Sound {
    pub id: &'static str,
    pub name: &'static str,
    pub category: &'static str,
    tags: &'static str,
    milliseconds: u32,
    voice: synth::Voice,
}

pub fn is_reference(reference: &str) -> bool {
    reference.starts_with(PREFIX)
}

pub fn resolve(reference: &str) -> Result<PathBuf> {
    let sound = reference
        .strip_prefix(PREFIX)
        .and_then(|id| SOUNDS.iter().find(|sound| sound.id == id))
        .ok_or_else(|| anyhow!("Unknown built-in sound effect: {reference}"))?;
    sound.materialize(&cache_dir())
}

pub fn cache_dir() -> PathBuf {
    let dir = dirs::cache_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("openmapvideo/sound-library/v1");
    // Windows on ARM can run both builds under one profile. Synth rounding
    // can differ by one PCM unit, so never reuse the other build's samples.
    #[cfg(windows)]
    let dir = dir.join(std::env::consts::ARCH);
    dir
}

fn search(query: &str, category: Option<&str>) -> impl Iterator<Item = &'static Sound> {
    let words: Vec<_> = query.split_whitespace().map(str::to_lowercase).collect();
    SOUNDS.iter().filter(move |sound| {
        category.is_none_or(|category| sound.category == category)
            && (words.is_empty() || {
                let haystack =
                    format!("{} {} {}", sound.name, sound.category, sound.tags).to_lowercase();
                words.iter().all(|word| haystack.contains(word))
            })
    })
}

impl Sound {
    pub fn seconds(self) -> f32 {
        self.milliseconds as f32 / 1000.
    }

    fn frames(self) -> usize {
        (self.milliseconds * (RATE / 1000)) as usize
    }

    pub fn samples(self) -> impl Iterator<Item = [i16; 2]> {
        let mut processor = synth::Processor::new(self.voice, self.frames());
        (0..self.frames()).map(move |frame| processor.sample(frame))
    }

    pub fn clip(self, dir: &Path, start: f32, track: usize) -> Result<AudioClip> {
        Ok(AudioClip {
            path: self.materialize(dir)?,
            asset_ref: Some(format!("{PREFIX}{}", self.id)),
            start,
            volume: 1.,
            length: self.seconds(),
            speed: 1.,
            name: self.name.into(),
            trim: 0.,
            used: 0.,
            fade_in: 0.,
            fade_out: 0.,
            track,
        })
    }

    fn materialize(self, dir: &Path) -> Result<PathBuf> {
        let path = dir.join(format!("{}.wav", self.id));
        let bytes = self.frames() as u32 * 4;
        let header = wav_header(bytes);
        let complete = || {
            let mut existing_header = [0; HEADER_LEN as usize];
            std::fs::File::open(&path).is_ok_and(|mut file| {
                file.metadata().is_ok_and(|m| m.len() == HEADER_LEN + u64::from(bytes))
                    && file.read_exact(&mut existing_header).is_ok()
                    && existing_header == header
            })
        };
        if complete() {
            return Ok(path);
        }

        std::fs::create_dir_all(dir).context("Creating the sound library cache")?;
        let temporary = tempfile::NamedTempFile::new_in(dir)?;
        {
            let mut wav = BufWriter::new(temporary.as_file());
            wav.write_all(&header)?;
            for [left, right] in self.samples() {
                wav.write_all(&left.to_le_bytes())?;
                wav.write_all(&right.to_le_bytes())?;
            }
            wav.flush()?;
        }
        // Windows can refuse replacement while another writer holds the
        // published file. Accept that writer's result only after validation.
        if let Err(error) = temporary.persist(&path)
            && !complete()
        {
            return Err(error).context("Publishing the generated sound");
        }
        Ok(path)
    }
}

fn wav_header(bytes: u32) -> [u8; HEADER_LEN as usize] {
    let mut header =
        *b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x02\0\0\0\0\0\0\0\0\0\x04\0\x10\0data\0\0\0\0";
    header[4..8].copy_from_slice(&(bytes + 36).to_le_bytes());
    header[24..28].copy_from_slice(&RATE.to_le_bytes());
    header[28..32].copy_from_slice(&(RATE * 4).to_le_bytes());
    header[40..44].copy_from_slice(&bytes.to_le_bytes());
    header
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[cfg(windows)]
    #[test]
    fn generated_sounds_use_the_binary_architecture_on_windows() {
        let dir = cache_dir();
        assert!(dir.ends_with(Path::new("v1").join(std::env::consts::ARCH)));
        assert!(is_reference("omv-sfx:v1/long-tail-motor"));
    }

    #[test]
    fn catalogue_has_distinct_bounded_deterministic_stereo_audio() {
        assert_eq!(SOUNDS.len(), 134);
        assert_eq!(catalogue::CATEGORIES.len(), 26);
        let mut ids = HashSet::new();
        let mut digests = HashSet::new();
        for sound in SOUNDS {
            assert!(ids.insert(sound.id), "{}", sound.id);
            assert!(
                catalogue::CATEGORIES.contains(&sound.category),
                "{}",
                sound.id
            );
            assert!(
                sound
                    .id
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b == b'-')
            );
            assert!((80..=3000).contains(&sound.milliseconds));
            let samples: Vec<_> = sound.samples().collect();
            assert_eq!(samples.len(), sound.frames());
            assert_eq!(samples[0], [0; 2]);
            assert_eq!(samples[samples.len() - 1], [0; 2]);
            let peak = samples
                .iter()
                .flatten()
                .map(|sample| sample.unsigned_abs())
                .max()
                .unwrap();
            assert!((500..31_000).contains(&peak), "{}: {peak}", sound.id);
            let hash = samples
                .iter()
                .flatten()
                .fold(0xcbf29ce484222325u64, |hash, sample| {
                    (hash ^ *sample as u16 as u64).wrapping_mul(0x100000001b3)
                });
            assert!(digests.insert(hash), "{}", sound.id);
        }
        let sound = SOUNDS[0];
        assert!(sound.samples().eq(sound.samples()));
        assert!(search("quick map", Some("Transitions")).any(|s| s.id == "map-swipe"));
        assert!(search("quick map", Some("Weather")).next().is_none());
        assert!(search("Thailand rickshaw", Some("Road")).any(|s| s.id == "tuk-tuk-start"));
        assert!(search("Thailand river", Some("Harbor")).any(|s| s.id == "long-tail-motor"));
        assert!(search("Myanmar ပတ္တလား", Some("Chimes")).any(|s| s.id == "pattala-mallets"));
        assert!(search("Thailand ระนาด", Some("Chimes")).any(|s| s.id == "ranat-mallets"));
        for &category in catalogue::CATEGORIES {
            assert!(search("", Some(category)).count() >= 5, "{category}");
        }
    }

    #[test]
    fn concurrent_cache_publication_rebuilds_incomplete_files() {
        let dir = tempfile::tempdir().unwrap();
        let sound = SOUNDS[0];
        let path = dir.path().join(format!("{}.wav", sound.id));
        std::fs::write(&path, b"truncated").unwrap();
        std::thread::scope(|scope| {
            let a = scope.spawn(|| sound.materialize(dir.path()).unwrap());
            let b = scope.spawn(|| sound.materialize(dir.path()).unwrap());
            assert_eq!(a.join().unwrap(), path);
            assert_eq!(b.join().unwrap(), path);
        });
        let bytes = std::fs::read(path).unwrap();
        assert_eq!(&bytes[..44], &wav_header(sound.frames() as u32 * 4));
        assert_eq!(bytes.len(), 44 + sound.frames() * 4);
        for (pcm, [left, right]) in bytes[44..].as_chunks::<4>().0.iter().zip(sound.samples()) {
            assert_eq!(pcm[..2], left.to_le_bytes());
            assert_eq!(pcm[2..], right.to_le_bytes());
        }
    }
}
