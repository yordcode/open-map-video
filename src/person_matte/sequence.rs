//! Portable alpha masks indexed by video presentation time.
use super::read;
use crate::media_source::{Fingerprint, Verification};
use anyhow::{Context, ensure};
use image::{GrayImage, RgbaImage};
use serde::{Deserialize, Serialize};
use std::{
    path::Path,
    sync::{Arc, atomic::AtomicBool},
};

const MAX_FRAMES: usize = 1200;
const MAX_BYTES: usize = 24 * 1024 * 1024;

use crate::{
    project::{Layer, Project},
    tracking::{AssetId, LayerId},
};
use std::{
    path::PathBuf,
    sync::atomic::{AtomicU32, Ordering},
    thread::JoinHandle,
};

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Sequence {
    pub(crate) id: String,
    source: Fingerprint,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    range: Option<[i64; 2]>,
    frames: Vec<Frame>,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Frame {
    micros: i64,
    alpha: Arc<str>,
}

impl Sequence {
    pub(crate) fn valid(&self) -> bool {
        let digest =
            |value: &str| value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit());
        digest(&self.id)
            && digest(&self.source.sha256)
            && (1..=MAX_FRAMES).contains(&self.frames.len())
            && self.range.is_none_or(|[start, end]| {
                (0..=86_400_000_000).contains(&end)
                    && self
                        .frames
                        .first()
                        .is_some_and(|frame| frame.micros == start)
                    && self.frames.last().is_some_and(|frame| frame.micros <= end)
            })
            && self
                .frames
                .iter()
                .all(|frame| frame.micros.unsigned_abs() <= 86_400_000_000)
            && self
                .frames
                .windows(2)
                .all(|pair| pair[0].micros < pair[1].micros)
            && self
                .frames
                .iter()
                .try_fold(0usize, |sum, frame| {
                    sum.checked_add(frame.alpha.len())
                        .filter(|&total| total <= MAX_BYTES)
                })
                .is_some()
    }

    pub(crate) fn verify_source(
        &self,
        path: &Path,
        previous: Option<&Verification>,
        cancel: &AtomicBool,
    ) -> anyhow::Result<Verification> {
        if let Some(previous) =
            previous.filter(|proof| proof.fingerprint() == &self.source && proof.is_current(path))
        {
            return Ok(previous.clone());
        }
        let proof = Verification::read(path, cancel)?;
        ensure!(
            proof.fingerprint() == &self.source,
            "Prepared people masks belong to different video bytes. Prepare them again or turn off the mask."
        );
        Ok(proof)
    }

    pub(crate) fn apply(&self, time: f32, image: &mut RgbaImage) -> anyhow::Result<()> {
        let index = self.index(time);
        let frame = self
            .frames
            .get(index)
            .context("Prepared people masks contain no frames")?;
        let mask = read(&frame.alpha).context("Prepared people mask is invalid")?;
        apply_alpha(image, Some(&mask));
        Ok(())
    }

    pub(crate) fn covers(&self, time: f32) -> bool {
        time.is_finite()
            && self
                .range
                .is_none_or(|[start, end]| (start..=end).contains(&timestamp(time)))
    }

    fn index(&self, time: f32) -> usize {
        let micros = timestamp(time);
        self.frames
            .partition_point(|frame| frame.micros <= micros)
            .saturating_sub(1)
    }

    pub(crate) fn sample_time(&self, time: f32) -> f32 {
        let index = self.index(time);
        self.frames.get(index).map_or(time, |frame| {
            interior_time(
                frame.micros,
                self.frames.get(index + 1).map(|next| next.micros),
                self.range,
            )
        })
    }
}

fn timestamp(time: f32) -> i64 {
    (f64::from(time) * 1_000_000.0).round_ties_even() as i64
}

fn interior_time(micros: i64, next: Option<i64>, range: Option<[i64; 2]>) -> f32 {
    let sample = next
        .map_or_else(
            || range.map_or(micros + 2, |[_, end]| (micros + 2).min(end)),
            |next| micros + (next - micros) / 2,
        )
        .max(0);
    (sample as f64 / 1_000_000.0) as f32
}

pub(super) fn apply_alpha(image: &mut RgbaImage, mask: Option<&GrayImage>) {
    let resized = mask.map(|mask| {
        image::imageops::resize(
            mask,
            image.width(),
            image.height(),
            image::imageops::FilterType::Triangle,
        )
    });
    for (x, y, pixel) in image.enumerate_pixels_mut() {
        let coverage = resized.as_ref().map_or(0, |mask| mask.get_pixel(x, y)[0]);
        pixel[3] = ((u16::from(pixel[3]) * u16::from(coverage) + 127) / 255) as u8;
    }
}

#[cfg(any(target_os = "macos", windows))]
pub(crate) fn prepare(
    path: &Path,
    source_range: Option<[f32; 2]>,
    cancel: &AtomicBool,
    progress: &std::sync::atomic::AtomicU32,
) -> anyhow::Result<(Arc<Sequence>, Verification)> {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use sha2::{Digest, Sha256};
    use std::{io::Cursor, sync::atomic::Ordering};
    let proof = Verification::read(path, cancel)?;
    let range = source_range.map(|range| range.map(timestamp));
    let times = crate::video::presentation_times(path, MAX_FRAMES, range, cancel)?;
    let mut digest = Sha256::new();
    digest.update(proof.fingerprint().sha256.as_bytes());
    if let Some([start, end]) = range {
        digest.update(start.to_le_bytes());
        digest.update(end.to_le_bytes());
    }
    let mut frames = Vec::with_capacity(times.len());
    let mut bytes = 0;
    for (index, &micros) in times.iter().enumerate() {
        ensure!(
            !cancel.load(Ordering::Relaxed),
            "Preparing people masks cancelled"
        );
        // Sample inside each presentation interval to avoid decoder timestamp rounding at the boundary.
        let sample = interior_time(micros, times.get(index + 1).copied(), range);
        let image = crate::video::decode_frame(path, sample, 2048, cancel)?;
        let mask = super::video_alpha(&image)?.unwrap_or_else(|| GrayImage::new(1, 1));
        let mask = if mask.width().max(mask.height()) > 384 {
            image::DynamicImage::ImageLuma8(mask)
                .resize(384, 384, image::imageops::FilterType::Triangle)
                .into_luma8()
        } else {
            mask
        };
        let mut png = Cursor::new(Vec::new());
        mask.write_to(&mut png, image::ImageFormat::Png)?;
        let alpha = STANDARD.encode(png.into_inner());
        bytes += alpha.len();
        ensure!(
            bytes <= MAX_BYTES,
            "Prepared people masks exceed 24 MiB. Use a shorter source clip."
        );
        digest.update(micros.to_le_bytes());
        digest.update(alpha.as_bytes());
        frames.push(Frame {
            micros,
            alpha: alpha.into(),
        });
        progress.store((100 * (index + 1) / times.len()) as u32, Ordering::Relaxed);
    }
    ensure!(
        proof.is_current(path),
        "Video changed while preparing people masks"
    );
    let sequence = Sequence {
        id: digest
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect(),
        source: proof.fingerprint().clone(),
        range,
        frames,
    };
    Ok((Arc::new(sequence), proof))
}

pub(crate) struct Job {
    pub(crate) id: LayerId,
    asset: AssetId,
    path: PathBuf,
    cancel: Arc<AtomicBool>,
    progress: Arc<AtomicU32>,
    handle: JoinHandle<anyhow::Result<(Arc<Sequence>, Verification)>>,
}

impl Job {
    pub(crate) fn start(id: LayerId, video: &crate::video::VideoClip) -> anyhow::Result<Self> {
        let path = video.path.clone();
        let range = video.mask_source_range();
        let cancel = Arc::new(AtomicBool::new(false));
        let progress = Arc::new(AtomicU32::new(0));
        let (source, flag, count) = (path.clone(), cancel.clone(), progress.clone());
        let handle = std::thread::Builder::new()
            .name("prepare people masks".into())
            .spawn(move || {
                #[cfg(any(target_os = "macos", windows))]
                {
                    prepare(&source, Some(range), &flag, &count)
                }
                #[cfg(not(any(target_os = "macos", windows)))]
                {
                    drop((source, flag, count, range));
                    anyhow::bail!("{}", super::VIDEO_UNAVAILABLE)
                }
            })?;
        Ok(Self {
            id,
            asset: video.asset_id.clone(),
            path,
            cancel,
            progress,
            handle,
        })
    }

    pub(crate) fn pending(&self) -> bool {
        !self.handle.is_finished()
    }

    pub(crate) fn progress(&self) -> u32 {
        self.progress.load(Ordering::Relaxed)
    }

    pub(crate) fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub(crate) fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    fn target_index(&self, project: &Project) -> Option<usize> {
        let index = project.meta.iter().position(|meta| meta.id == self.id)?;
        let Layer::Overlay { media, .. } = project.layers.get(index)? else {
            return None;
        };
        let video = media.video.as_ref()?;
        (!project.locked(index)
            && media.video_people_matte
            && video.asset_id == self.asset
            && video.path == self.path)
            .then_some(index)
    }

    pub(crate) fn cancel_if_stale(&self, project: &Project) -> bool {
        let stale = self.target_index(project).is_none();
        if stale {
            self.cancel();
        }
        stale
    }

    pub(crate) fn finish(self, project: &mut Project) -> anyhow::Result<bool> {
        let Some(index) = self.target_index(project).filter(|_| !self.cancelled()) else {
            return Ok(false);
        };
        let (sequence, proof) = self
            .handle
            .join()
            .map_err(|_| anyhow::anyhow!("People mask worker stopped"))??;
        if !proof.is_current(&self.path) {
            return Ok(false);
        }
        let Layer::Overlay { media, .. } = &mut project.layers[index] else {
            return Ok(false);
        };
        media.prepared_people_matte = Some(sequence);
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Luma, Rgba};

    #[test]
    fn pending_preparation_tracks_stable_identity_and_cancels_stale_targets() {
        let path = PathBuf::from("test-portrait.mkv");
        let asset = AssetId::new();
        let mut layer =
            Layer::new_overlay([100.5, 13.75], String::new(), 1.0, "Portrait".into(), 1.0);
        let Layer::Overlay { media, .. } = &mut layer else {
            unreachable!()
        };
        media.video = Some(crate::video::VideoClip {
            path: path.clone(),
            asset_id: asset.clone(),
            ..Default::default()
        });
        media.video_people_matte = true;
        let mut project = Project {
            layers: vec![layer],
            ..Default::default()
        };
        project.ensure_ids();
        let id = project.meta(0).id;
        let (allow_exit, pending) = std::sync::mpsc::channel();
        let job = Job {
            id,
            asset,
            path,
            cancel: Arc::default(),
            progress: Arc::default(),
            handle: std::thread::spawn(move || {
                let _ = pending.recv();
                anyhow::bail!("test worker has no mask")
            }),
        };
        project.insert_layer(
            0,
            Layer::new_title("Bangkok".into(), [0.5, 0.5], 0.),
            Default::default(),
        );
        assert_eq!(job.target_index(&project), Some(1));
        assert!(!job.cancel_if_stale(&project));
        let Layer::Overlay { media, .. } = &mut project.layers[1] else {
            unreachable!()
        };
        media.video.as_mut().unwrap().asset_id = AssetId::new();
        assert!(job.cancel_if_stale(&project));
        assert!(job.cancelled());
        allow_exit.send(()).unwrap();
        assert!(!job.finish(&mut project).unwrap());
    }

    #[test]
    fn sequence_uses_presentation_intervals_and_rejects_replaced_source() {
        let folder = tempfile::tempdir().unwrap();
        let video = folder.path().join("ภาพ ရန်ကုန်.mkv");
        std::fs::write(&video, b"original").unwrap();
        let cancel = AtomicBool::new(false);
        let source = Fingerprint::read(&video, &cancel).unwrap();
        let frames = [(0, 128), (375_000, 192), (1_250_000, 255)]
            .into_iter()
            .map(|(micros, value)| Frame {
                micros,
                alpha: crate::person_matte::encode(&GrayImage::from_pixel(1, 1, Luma([value])))
                    .unwrap(),
            })
            .collect();
        let mut sequence = Sequence {
            id: "a".repeat(64),
            source,
            range: None,
            frames,
        };
        assert!(sequence.valid());
        let proof = sequence.verify_source(&video, None, &cancel).unwrap();
        for (time, expected) in [(1.8, 200), (0.9, 151), (0.374, 100), (0.375, 151)] {
            let mut pixels = RgbaImage::from_pixel(2, 2, Rgba([4, 5, 6, 200]));
            sequence.apply(time, &mut pixels).unwrap();
            assert_eq!(pixels.get_pixel(0, 0)[3], expected);
        }
        assert_eq!(sequence.sample_time(0.92), sequence.sample_time(0.375));
        assert_ne!(sequence.sample_time(0.374), sequence.sample_time(0.375));
        std::fs::write(&video, b"replacement bytes").unwrap();
        assert!(
            sequence
                .verify_source(&video, Some(&proof), &cancel)
                .is_err()
        );
        sequence.frames.swap(0, 1);
        assert!(!sequence.valid());
    }
}
