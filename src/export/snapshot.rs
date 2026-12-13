//! Background PNG snapshots using the exact export frame renderer.

use super::{Cancelled, Gpu, panic_text, render_frame};
use crate::{project::Project, tiles::TileCache};
use anyhow::Context as _;
use eframe::egui_wgpu::RenderState;
use image::ImageEncoder;
use std::{
    io::{BufWriter, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, TryRecvError},
    },
};

#[derive(Debug)]
pub struct Outcome {
    pub path: PathBuf,
    pub incomplete_tiles: bool,
}

pub struct SnapshotJob {
    cancel: Arc<AtomicBool>,
    result: Receiver<anyhow::Result<Outcome>>,
}

impl SnapshotJob {
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub fn cancelling(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    pub fn poll(&self) -> Option<anyhow::Result<Outcome>> {
        match self.result.try_recv() {
            Ok(result) => Some(result),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                Some(Err(anyhow::anyhow!("Snapshot worker stopped unexpectedly")))
            }
        }
    }
}

impl Drop for SnapshotJob {
    fn drop(&mut self) {
        self.cancel();
    }
}

pub fn start(
    project: Project,
    time: f32,
    out: PathBuf,
    renderer: RenderState,
    make_tiles: impl FnOnce() -> TileCache + Send + 'static,
) -> anyhow::Result<SnapshotJob> {
    let (send, result) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let worker_cancel = cancel.clone();
    std::thread::Builder::new()
        .name("png-snapshot".into())
        .spawn(move || {
            // Keep the cache outside the render closure, so joining network workers cannot delay the result.
            let mut tiles = None;
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                if worker_cancel.load(Ordering::Relaxed) {
                    return Err(Cancelled.into());
                }
                let cache = tiles.insert(make_tiles());
                write(&project, time, &out, &renderer, cache, &worker_cancel).map(
                    |incomplete_tiles| Outcome {
                        path: out,
                        incomplete_tiles,
                    },
                )
            }))
            .unwrap_or_else(|panic| Err(anyhow::anyhow!(panic_text(panic))));
            let _ = send.send(result);
        })
        .context("Starting snapshot worker")?;
    Ok(SnapshotJob { cancel, result })
}

/// Write a sharp snapshot to a sibling temporary file before replacing the destination.
pub(super) fn write(
    project: &Project,
    time: f32,
    out: &Path,
    renderer: &RenderState,
    tiles: &TileCache,
    cancel: &AtomicBool,
) -> anyhow::Result<bool> {
    if cancel.load(Ordering::Relaxed) {
        return Err(Cancelled.into());
    }
    let project = super::verified_project(project, cancel)?;
    let [w, h] = project.export.size();
    let mut gpu = Gpu::new(renderer, [w, h], &project);
    let (pixels, tiles_finished) = render_frame(
        &mut gpu,
        &project,
        time,
        project.export.output_fps(),
        1,
        tiles,
        cancel,
    )?;
    if cancel.load(Ordering::Relaxed) {
        return Err(Cancelled.into());
    }
    let destination = std::path::absolute(out)?;
    let parent = destination
        .parent()
        .context("Snapshot destination has no parent folder")?;
    let mut file = tempfile::NamedTempFile::new_in(parent).context("Creating temporary PNG")?;
    {
        let mut writer = BufWriter::new(file.as_file_mut());
        image::codecs::png::PngEncoder::new(&mut writer)
            .write_image(&pixels, w, h, image::ExtendedColorType::Rgba8)
            .context("Encoding snapshot PNG")?;
        writer.flush()?;
    }
    file.as_file().sync_all()?;
    if cancel.load(Ordering::Relaxed) {
        return Err(Cancelled.into());
    }
    file.persist(destination).context("Writing snapshot PNG")?;
    Ok(!tiles_finished)
}
