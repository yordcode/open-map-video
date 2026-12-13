//! Generate a portable, nondestructive matte for a still-image overlay.
pub(crate) mod sequence;
#[cfg(target_os = "macos")]
mod vision;
#[cfg(windows)]
mod winml;

use crate::{
    project::{Layer, Project},
    tracking::LayerId,
};
#[cfg(any(target_os = "macos", windows))]
use anyhow::Context;
#[cfg(any(test, target_os = "macos", windows))]
use anyhow::ensure;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use image::{GrayImage, ImageFormat, ImageReader, Limits};
use std::{io::Cursor, sync::Arc, thread::JoinHandle};

const MAX_SIDE: u32 = 1024;
const MAX_ENCODED: usize = 2 * 1024 * 1024;
#[cfg(any(target_os = "macos", windows))]
const MAX_SOURCE: usize = 32 * 1024 * 1024;

pub(crate) fn available() -> bool {
    #[cfg(target_os = "macos")]
    {
        vision::available()
    }
    #[cfg(windows)]
    {
        true
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        false
    }
}

pub(crate) fn read(encoded: &str) -> Option<GrayImage> {
    if encoded.is_empty() || encoded.len() > MAX_ENCODED {
        return None;
    }
    let png = STANDARD.decode(encoded).ok()?;
    let mut reader = ImageReader::with_format(Cursor::new(png), ImageFormat::Png);
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(8 * 1024 * 1024);
    reader.limits(limits);
    reader.decode().ok()?.as_luma8().cloned()
}

#[cfg(any(test, target_os = "macos", windows))]
pub(crate) fn encode(mask: &GrayImage) -> anyhow::Result<Arc<str>> {
    ensure!(
        (1..=MAX_SIDE).contains(&mask.width()) && (1..=MAX_SIDE).contains(&mask.height()),
        "People mask exceeds the image limit"
    );
    ensure!(
        mask.as_raw().iter().any(|&value| value >= 128),
        "No people were detected"
    );
    let mut output = Cursor::new(Vec::new());
    mask.write_to(&mut output, ImageFormat::Png)?;
    let encoded = STANDARD.encode(output.into_inner());
    ensure!(
        encoded.len() <= MAX_ENCODED,
        "People mask exceeds the encoded limit"
    );
    Ok(encoded.into())
}

#[cfg(any(target_os = "macos", windows))]
fn generate(source: &str) -> anyhow::Result<Arc<str>> {
    ensure!(
        available(),
        "People mask generation requires a supported macOS or Windows system"
    );
    ensure!(
        !source.is_empty() && source.len() <= MAX_SOURCE,
        "Overlay image is empty or exceeds the image limit"
    );
    let bytes = STANDARD
        .decode(source)
        .context("Could not read the overlay image")?;
    #[cfg(target_os = "macos")]
    let mask = vision::mask(&bytes, false)?;
    #[cfg(windows)]
    let mask = {
        let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
        let mut limits = Limits::default();
        limits.max_image_width = Some(8192);
        limits.max_image_height = Some(8192);
        limits.max_alloc = Some(128 * 1024 * 1024);
        reader.limits(limits);
        winml::mask(&reader.decode()?.into_rgba8())?
    };
    let mask = mask.context("No people were detected")?;
    encode(&mask)
}

#[cfg(target_os = "macos")]
fn video_alpha(image: &image::RgbaImage) -> anyhow::Result<Option<GrayImage>> {
    use image::{
        ImageEncoder as _,
        codecs::png::{CompressionType, FilterType, PngEncoder},
    };
    let mut bytes = Vec::new();
    // Vision consumes image bytes. Keep this transient encoding fast, with no disk intermediates.
    PngEncoder::new_with_quality(&mut bytes, CompressionType::Fast, FilterType::NoFilter)
        .write_image(
            image.as_raw(),
            image.width(),
            image.height(),
            image::ExtendedColorType::Rgba8,
        )?;
    vision::mask(&bytes, true)
}

#[cfg(windows)]
fn video_alpha(image: &image::RgbaImage) -> anyhow::Result<Option<GrayImage>> {
    winml::mask(image)
}

#[cfg(any(target_os = "macos", windows))]
pub(crate) fn apply_to_video(image: &mut image::RgbaImage) -> anyhow::Result<()> {
    let mask = video_alpha(image)?;
    sequence::apply_alpha(image, mask.as_ref());
    Ok(())
}

#[cfg(not(any(target_os = "macos", windows)))]
pub(crate) fn apply_to_video(_: &mut image::RgbaImage) -> anyhow::Result<()> {
    anyhow::bail!("{VIDEO_UNAVAILABLE}")
}

pub(crate) const VIDEO_UNAVAILABLE: &str = "This clip needs prepared people masks or on-device segmentation on macOS or Windows. Turn off Mask people in video to use it without the effect.";

#[cfg(not(any(target_os = "macos", windows)))]
fn generate(_: &str) -> anyhow::Result<Arc<str>> {
    anyhow::bail!("People mask generation requires a supported macOS or Windows system")
}

pub(crate) struct Finished {
    id: LayerId,
    source: String,
    mask: Arc<str>,
}

impl Finished {
    pub(crate) fn apply(self, project: &mut Project) -> bool {
        let Some(index) = project.meta.iter().position(|meta| meta.id == self.id) else {
            return false;
        };
        if project.locked(index) {
            return false;
        }
        let Some(Layer::Overlay {
            media, png_base64, ..
        }) = project.layers.get_mut(index)
        else {
            return false;
        };
        if media.video.is_some() || **png_base64 != *self.source {
            return false;
        }
        if media.person_matte.as_ref() != Some(&self.mask) {
            media.person_matte = Some(self.mask);
        }
        true
    }
}

pub(crate) struct Job {
    pub(crate) id: LayerId,
    work: JoinHandle<anyhow::Result<Finished>>,
    cancelled: bool,
}

impl Job {
    pub(crate) fn start(id: LayerId, source: String) -> Self {
        let work = std::thread::spawn(move || {
            let mask = generate(&source)?;
            Ok(Finished { id, source, mask })
        });
        Self {
            id,
            work,
            cancelled: false,
        }
    }

    pub(crate) fn is_finished(&self) -> bool {
        self.work.is_finished()
    }

    pub(crate) fn is_cancelled(&self) -> bool {
        self.cancelled
    }

    pub(crate) fn cancel(&mut self) {
        self.cancelled = true;
    }

    pub(crate) fn finish(self) -> Option<anyhow::Result<Finished>> {
        if self.cancelled {
            return None;
        }
        Some(
            self.work
                .join()
                .unwrap_or_else(|_| Err(anyhow::anyhow!("People mask worker stopped"))),
        )
    }
}

pub(crate) fn inspector(
    ui: &mut egui::Ui,
    job: &mut Option<Job>,
    style: &mut crate::media::MediaStyle,
    source: &str,
    layer: LayerId,
    locked: bool,
) {
    let available = available() && !source.is_empty();
    ui.horizontal_wrapped(|ui| {
        let waiting = job.as_ref().is_some_and(|job| job.id == layer);
        if let Some(job) = job.as_mut().filter(|job| job.id == layer) {
            ui.spinner();
            if job.is_cancelled() {
                ui.weak("Discarding people mask…");
            } else if ui.button("Cancel people mask").clicked() {
                job.cancel();
            }
        } else {
            let label = if style.person_matte.is_some() {
                "Regenerate people mask"
            } else {
                "Mask people"
            };
            if ui
                .add_enabled(
                    available && !locked && job.is_none(),
                    egui::Button::new(label),
                )
                .on_hover_text("Keep people in this still image using on-device segmentation.")
                .on_disabled_hover_text(if available {
                    "Another people mask is running or this layer is locked."
                } else {
                    "Generation requires a still image and a supported macOS or Windows system."
                })
                .clicked()
            {
                *job = Some(Job::start(layer, source.to_owned()));
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(50));
            }
        }
        if style.person_matte.is_some()
            && ui
                .add_enabled(!waiting && !locked, egui::Button::new("Remove people mask"))
                .clicked()
        {
            style.person_matte = None;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::MediaStyle;
    use image::{Luma, Rgba, RgbaImage};

    #[test]
    fn matte_uses_source_coordinates_and_preserves_intrinsic_transparency() {
        let image = RgbaImage::from_pixel(4, 2, Rgba([50, 60, 70, 200]));
        let mask = GrayImage::from_fn(4, 2, |x, _| Luma([[255, 128, 0, 255][x as usize]]));
        let style = MediaStyle {
            crop: [0.25, 0.0, 0.75, 1.0],
            person_matte: Some(encode(&mask).unwrap()),
            ..Default::default()
        };
        let prepared = crate::media::prepare(image.clone(), &style);
        assert_eq!(prepared.dimensions(), (2, 2));
        assert_eq!(prepared.get_pixel(0, 0)[3], 100);
        assert_eq!(prepared.get_pixel(1, 0)[3], 0);

        let mut style = style;
        style.key = Some(crate::media::ColorKey {
            color: [50, 60, 70],
            tolerance: 0.01,
            softness: 0.0,
        });
        assert!(
            crate::media::prepare(image, &style)
                .pixels()
                .all(|pixel| pixel[3] == 0)
        );
        assert!(read("invalid base64").is_none());
        assert!(encode(&GrayImage::new(4, 4)).is_err());
    }

    #[test]
    fn completed_matte_survives_save_without_changing_the_source_and_rejects_stale_edits() {
        let mut png = Cursor::new(Vec::new());
        RgbaImage::from_pixel(4, 4, Rgba([31, 47, 55, 255]))
            .write_to(&mut png, ImageFormat::Png)
            .unwrap();
        let source = STANDARD.encode(png.into_inner());
        let mut project = Project {
            layers: vec![Layer::new_overlay(
                crate::app::START.center,
                source.clone(),
                1.0,
                "Still".into(),
                3.0,
            )],
            ..Default::default()
        };
        project.ensure_ids();
        let id = project.meta(0).id;
        let mask = encode(&GrayImage::from_pixel(4, 4, Luma([160]))).unwrap();
        let result = || Finished {
            id,
            source: source.clone(),
            mask: mask.clone(),
        };
        project.meta_mut(0).locked = true;
        assert!(!result().apply(&mut project));
        project.meta_mut(0).locked = false;
        let mut replaced = project.clone();
        let Layer::Overlay { png_base64, .. } = &mut replaced.layers[0] else {
            unreachable!()
        };
        *png_base64 = Default::default();
        assert!(!result().apply(&mut replaced));
        assert!(result().apply(&mut project));
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ภาพ รန်ကုန်.omv.json");
        crate::project::save(&project, &path).unwrap();
        let saved = crate::project::load(&path).unwrap();
        let Layer::Overlay {
            png_base64, media, ..
        } = &saved.layers[0]
        else {
            unreachable!()
        };
        assert_eq!(media.person_matte.as_deref(), Some(mask.as_ref()));
        let original = image::load_from_memory(&STANDARD.decode(png_base64.as_bytes()).unwrap())
            .unwrap()
            .into_rgba8();
        assert!(original.pixels().all(|pixel| pixel[3] == 255));
        assert!(
            crate::media::prepare(original, media)
                .pixels()
                .all(|pixel| pixel[3] == 160)
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "requires macOS Vision and OMV_PERSON_FIXTURE pointing to a PNG portrait"]
    fn native_vision_generates_a_nontrivial_person_matte() {
        assert!(available());
        let path = std::env::var_os("OMV_PERSON_FIXTURE").expect("PNG portrait fixture");
        let source = STANDARD.encode(std::fs::read(path).unwrap());
        let matte = generate(&source).unwrap();
        let mask = read(&matte).unwrap();
        let foreground = mask.pixels().filter(|p| p[0] >= 224).count();
        let background = mask.pixels().filter(|p| p[0] <= 31).count();
        assert!(foreground > mask.as_raw().len() / 16, "Missing foreground");
        assert!(background > mask.as_raw().len() / 16, "Missing background");
    }
}
