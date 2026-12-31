//! Deterministic headless export: frame n renders at t = n / fps through egui + wgpu, piped to ffmpeg.
use crate::anim::blur_times;
use crate::project::{AudioClip, ExportSettings, Format, Project};
use crate::scene::{self, TileTextures};
use crate::tiles::{TileCache, TileKey};
use anyhow::Context as _;
use eframe::egui::{
    self, Color32, ColorImage, Painter, Pos2, Rect, TextureHandle, TextureOptions,
    epaint::ClippedShape,
};
use eframe::egui_wgpu::{self, wgpu};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

mod snapshot;
pub use snapshot::{SnapshotJob, start as start_snapshot};

const TILE_WAIT: Duration = Duration::from_secs(15);
// non-sRGB, like the eframe surface, so egui blends in gamma space and export matches the preview
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
/// how often a tile wait wakes to check for cancel
const CANCEL_POLL: Duration = Duration::from_millis(250);

/// The export stopped because the user cancelled it.
#[derive(Debug)]
pub struct Cancelled;

impl std::fmt::Display for Cancelled {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("Export cancelled")
    }
}

impl std::error::Error for Cancelled {}

/// Bytes per row of a readback buffer: `width * 4` rounded up to wgpu's copy alignment.
pub fn padded_row(width: u32) -> u32 {
    let a = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    (width * 4).div_ceil(a) * a
}

/// Tightly packed RGBA rows from a padded readback.
pub fn unpad(buf: &[u8], width: u32, height: u32) -> Vec<u8> {
    let (row, w) = (padded_row(width) as usize, width as usize * 4);
    let mut out = Vec::with_capacity(w * height as usize);
    for r in buf.chunks(row).take(height as usize) {
        out.extend_from_slice(&r[..w]);
    }
    out
}

/// Audio clips that start inside the video; GIF has no audio track.
fn audible<'a>(s: &ExportSettings, audio: &'a [AudioClip], duration: f32) -> Vec<&'a AudioClip> {
    if s.format == Format::Gif {
        vec![]
    } else {
        audio
            .iter()
            .filter(|c| c.start < duration && c.volume > 0.0)
            .collect()
    }
}

pub(crate) const MP4_ENCODER: &str = if cfg!(target_os = "macos") {
    "h264_videotoolbox"
} else if cfg!(windows) {
    "h264_mf"
} else {
    "libx264"
};

pub fn ffmpeg_args(
    s: &ExportSettings,
    out: &Path,
    audio: &[AudioClip],
    duration: f32,
) -> Vec<String> {
    let [w, h] = s.size();
    let mut a: Vec<String> = [
        "-hide_banner",
        "-loglevel",
        "error",
        "-y",
        "-f",
        "rawvideo",
        "-pix_fmt",
        "rgba",
        "-s",
    ]
    .map(String::from)
    .into();
    a.extend([
        format!("{w}x{h}"),
        "-r".into(),
        s.output_fps().to_string(),
        "-protocol_whitelist".into(), "file,pipe,fd".into(), "-i".into(),
        "-".into(),
    ]);
    let clips = audible(s, audio, duration);
    for c in &clips {
        a.extend(["-protocol_whitelist".into(), "file,pipe,fd".into(), "-i".into(), c.path.to_string_lossy().into_owned()]);
    }
    if !clips.is_empty() {
        // each clip delayed to its start and scaled, then summed without amix's level normalising
        let mut f: Vec<String> = clips
            .iter()
            .enumerate()
            .map(|(k, c)| format!("[{}:a]{}[a{k}]", k + 1, crate::audio::output_filter(c)))
            .collect();
        let ins: String = (0..clips.len()).map(|k| format!("[a{k}]")).collect();
        f.push(format!(
            "{ins}amix=inputs={}:duration=longest:normalize=0[aout]",
            clips.len()
        ));
        a.extend([
            "-filter_complex".into(),
            f.join(";"),
            "-map".into(),
            "0:v".into(),
            "-map".into(),
            "[aout]".into(),
        ]);
        a.extend(
            [
                "-c:a",
                if s.format == Format::WebM {
                    "libopus"
                } else {
                    "aac"
                },
                "-b:a",
                "192k",
            ]
            .map(String::from),
        );
        a.extend(["-t".into(), format!("{duration:.3}")]);
    }
    match s.format {
        // shortcut: single-pass palette buffers every frame in ffmpeg memory (~1.3 GB per 12 s at 720p), switch to two-pass palettegen for long GIFs
        Format::Gif => a.extend([
            "-vf".into(),
            "split[a][b];[a]palettegen[p];[b][p]paletteuse".into(),
        ]),
        Format::WebM => a.extend(
            [
                "-c:v",
                "libvpx-vp9",
                "-crf",
                "30",
                "-b:v",
                "0",
                "-deadline",
                "good",
                "-cpu-used",
                "4",
                "-row-mt",
                "1",
                "-pix_fmt",
                "yuv420p",
            ]
            .map(String::from),
        ),
        Format::Mp4 => {
            let rate = match w.min(h) {
                ..=1080 => "12M",
                1081..=1440 => "24M",
                _ => "40M",
            };
            a.extend(["-c:v", MP4_ENCODER, "-b:v", rate, "-pix_fmt", "yuv420p"].map(String::from));
        }
    }
    a.push(out.to_string_lossy().into_owned());
    a
}

/// "Duration: HH:MM:SS.xx" from ffmpeg's stderr banner.
fn parse_duration(banner: &str) -> Option<f32> {
    let d = banner.split("Duration: ").nth(1)?.split(',').next()?;
    let mut it = d.trim().split(':').map(|x| x.parse::<f32>().ok());
    let (h, m, s) = (it.next()??, it.next()??, it.next()??);
    Some(h * 3600.0 + m * 60.0 + s)
}

/// Checks an audio file with ffmpeg (so any format it reads works) and returns its length in seconds.
pub fn probe_audio(path: &Path) -> anyhow::Result<f32> {
    let out = ffmpeg_command(ffmpeg_path())
        .args(["-hide_banner", "-protocol_whitelist", "file,pipe,fd", "-i"])
        .arg(path)
        .stdin(Stdio::null())
        .output()
        .context("ffmpeg is needed to read audio files")?;
    let banner = String::from_utf8_lossy(&out.stderr);
    if !banner.contains("Audio:") {
        anyhow::bail!("No audio track in that file");
    }
    parse_duration(&banner)
        .filter(|d| *d > 0.0)
        .ok_or_else(|| anyhow::anyhow!("Could not read the audio length"))
}

/// Where ffmpeg may live, in lookup order: next to the exe, then a macOS bundle's Resources.
pub fn ffmpeg_candidates(exe: &Path) -> Vec<PathBuf> {
    let name = if cfg!(windows) {
        "ffmpeg.exe"
    } else {
        "ffmpeg"
    };
    let Some(dir) = exe.parent() else {
        return vec![];
    };
    let mut v = vec![dir.join(name)];
    if cfg!(target_os = "macos") {
        v.push(dir.join("../Resources").join(name));
    }
    v
}

/// Linux installs the editor beside the distribution's /usr/bin/ffmpeg.
/// Only development builds may fall back to PATH.
pub fn ffmpeg_path() -> PathBuf {
    let candidates = std::env::current_exe()
        .map(|e| ffmpeg_candidates(&e))
        .unwrap_or_default();
    if let Some(found) = candidates.iter().find(|p| p.is_file()) {
        return found.clone();
    }
    if cfg!(debug_assertions) {
        return "ffmpeg".into();
    }
    candidates.into_iter().last().unwrap_or_else(|| "ffmpeg".into())
}

pub(crate) fn ffmpeg_command(bin: impl AsRef<std::ffi::OsStr>) -> Command {
    let command = Command::new(bin);
    #[cfg(windows)]
    let command = {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let mut command = command;
        command.creation_flags(CREATE_NO_WINDOW);
        command
    };
    command
}

fn encoder_error_tail(reader: &mut impl Read) -> String {
    const LIMIT: usize = 16 * 1024;
    let mut tail = Vec::with_capacity(LIMIT);
    let mut chunk = [0; 4096];
    loop {
        let count = match reader.read(&mut chunk) {
            Ok(0) => break,
            Ok(count) => count,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        };
        let excess = (tail.len() + count).saturating_sub(LIMIT);
        tail.drain(..excess);
        tail.extend_from_slice(&chunk[..count]);
    }
    let text = String::from_utf8_lossy(&tail);
    text.lines()
        .rev()
        .take(5)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn spawn_ffmpeg(bin: impl AsRef<std::ffi::OsStr>, args: &[String]) -> anyhow::Result<Child> {
    let bin = bin.as_ref();
    ffmpeg_command(bin)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| {
            let message = if cfg!(target_os = "linux")
                && error.kind() == std::io::ErrorKind::NotFound
                && Path::new(bin) == Path::new("/usr/bin/ffmpeg")
            {
                "FFmpeg was not found. Install the ffmpeg package with your system package manager.".into()
            } else if error.kind() == std::io::ErrorKind::NotFound
                && Path::new(bin).components().count() == 1
            {
                "FFmpeg was not found. Restore the bundled encoder or install FFmpeg on PATH."
                    .into()
            } else {
                format!("Could not start FFmpeg at {}", bin.to_string_lossy())
            };
            anyhow::Error::new(error).context(message)
        })
}

/// Headless egui context drawing into an offscreen texture on the app's own device.
struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    target: wgpu::Texture,
    view: wgpu::TextureView,
    // shortcut: one readback buffer, so pipe writes don't overlap the next readback; rotate two if 4K60 export is too slow
    readback: wgpu::Buffer,
    renderer: egui_wgpu::Renderer,
    ctx: egui::Context,
    tex: TileTextures,
    blur: Option<TextureHandle>,
    size: [u32; 2],
}

impl Gpu {
    fn new(rs: &egui_wgpu::RenderState, [w, h]: [u32; 2], project: &Project) -> Self {
        let device = rs.device.clone();
        let target = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("export frame"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("export readback"),
            size: (padded_row(w) * h) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let ctx = egui::Context::default();
        // same fonts as the editor (bundled plus the text boxes' installed fonts), so glyphs match
        ctx.set_fonts(crate::fonts::definitions(&crate::fonts::used(project)));
        Gpu {
            view: target.create_view(&Default::default()),
            renderer: egui_wgpu::Renderer::new(
                &device,
                FORMAT,
                egui_wgpu::RendererOptions::default(),
            ),
            queue: rs.queue.clone(),
            device,
            target,
            readback,
            ctx,
            tex: {
                let mut tex = TileTextures::new();
                tex.model_format = Some(FORMAT);
                #[cfg(test)]
                tex.models.enable_picking(&rs.device, &rs.queue);
                tex
            },
            blur: None,
            size: [w, h],
        }
    }

    /// One egui pass at 1 px per point. Texture uploads go straight to the renderer; frees are returned.
    fn pass(
        &mut self,
        mut f: impl FnMut(&Painter, Rect, &mut TileTextures),
    ) -> (Vec<ClippedShape>, Vec<egui::TextureId>) {
        let rect = Rect::from_min_size(
            Pos2::ZERO,
            egui::vec2(self.size[0] as f32, self.size[1] as f32),
        );
        let input = egui::RawInput {
            screen_rect: Some(rect),
            max_texture_side: Some(8192),
            ..Default::default()
        };
        let tex = &mut self.tex;
        let mut out = self.ctx.run_pass(input, |ctx| {
            f(&ctx.layer_painter(egui::LayerId::background()), rect, tex)
        });
        for (id, deltas) in &out.textures_delta.set {
            for d in deltas {
                self.renderer
                    .update_texture(&self.device, &self.queue, *id, d);
            }
        }
        let free = out.textures_delta.free.iter().copied().collect();
        out.textures_delta.clear();
        (std::mem::take(&mut out.shapes), free)
    }

    /// Paints once only to learn which tiles the frame needs.
    fn probe(
        &mut self,
        mut f: impl FnMut(&Painter, Rect, &mut TileTextures) -> Vec<TileKey>,
    ) -> Vec<TileKey> {
        let mut need = vec![];
        let (_, free) = self.pass(|p, r, t| need = f(p, r, t));
        for id in &free {
            self.renderer.free_texture(id);
        }
        need
    }

    /// Paints, renders and reads back one frame as packed RGBA.
    fn render(
        &mut self,
        f: impl FnMut(&Painter, Rect, &mut TileTextures),
    ) -> anyhow::Result<Vec<u8>> {
        let (shapes, free) = self.pass(f);
        let [w, h] = self.size;
        let prims = self.ctx.tessellate(shapes, 1.0);
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [w, h],
            pixels_per_point: 1.0,
        };
        let mut enc = self.device.create_command_encoder(&Default::default());
        let extra =
            self.renderer
                .update_buffers(&self.device, &self.queue, &mut enc, &prims, &screen);
        {
            let mut pass = enc
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("export"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &self.view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                })
                .forget_lifetime();
            self.renderer.render(&mut pass, &prims, &screen);
        }
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &self.target,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &self.readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded_row(w)),
                    rows_per_image: Some(h),
                },
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit(extra.into_iter().chain([enc.finish()]));
        let slice = self.readback.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .context("GPU poll failed")?;
        rx.recv()
            .context("GPU readback never finished")?
            .context("GPU readback failed")?;
        let px = unpad(
            &slice.get_mapped_range().context("GPU readback range")?,
            w,
            h,
        );
        self.readback.unmap();
        for id in &free {
            self.renderer.free_texture(id);
        }
        Ok(px)
    }
}

/// Waits for `need` until `deadline`, waking every 250 ms to honour cancel. False on timeout.
fn wait_tiles(
    tiles: &TileCache,
    need: &[TileKey],
    deadline: Instant,
    cancel: &AtomicBool,
) -> anyhow::Result<bool> {
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(Cancelled.into());
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if tiles.wait(need, left.min(CANCEL_POLL)) {
            return Ok(!tiles.has_incomplete(need));
        }
        if left <= CANCEL_POLL {
            return Ok(false);
        }
    }
}

/// One frame at time `t`, with `k` motion-blur samples of the map (1 = sharp). False if a tile timed out.
/// All samples of a frame share one 15 s tile deadline.
fn render_frame(
    g: &mut Gpu,
    p: &Project,
    t: f32,
    fps: u32,
    k: u32,
    tiles: &TileCache,
    cancel: &AtomicBool,
) -> anyhow::Result<(Vec<u8>, bool)> {
    crate::media_source::ensure_estimates_current(p)?;
    g.tex.video.ensure(p, t, cancel).map_err(|error| {
        if cancel.load(Ordering::Relaxed) {
            anyhow::Error::new(Cancelled)
        } else {
            error
        }
    })?;
    let deadline = Instant::now() + TILE_WAIT;
    let mut ok = true;
    let mut sharp = |g: &mut Gpu, ts: f32, map_only: bool| {
        let need = if p.background.map {
            g.probe(|pt, rect, tex| scene::paint_map(pt, rect, p, ts, None, tiles, tex))
        } else {
            Vec::new()
        };
        ok &= wait_tiles(tiles, &need, deadline, cancel)?;
        let pixels = crate::media_source::checked_render(p, || {
            g.render(|pt, rect, tex| {
                scene::paint_map(pt, rect, p, ts, None, tiles, tex);
                if !map_only {
                    scene::paint_overlays(pt, rect, p, ts, None, tex);
                }
            })
        })?;
        if let Some(error) = g.tex.render_error.clone().or_else(|| g.tex.models.error()) {
            anyhow::bail!("{error}");
        }
        Ok(pixels)
    };
    if k <= 1 {
        let px = sharp(g, t, false)?;
        return Ok((px, ok));
    }
    // shortcut: CPU accumulation (k readbacks per frame), move to GPU additive blending if 4K Strong is too slow
    let mut acc = vec![0u32; (g.size[0] * g.size[1] * 4) as usize];
    for ts in blur_times(t, fps, k) {
        for (a, b) in acc.iter_mut().zip(sharp(g, ts, true)?) {
            *a += b as u32;
        }
    }
    let avg: Vec<u8> = acc.iter().map(|a| ((a + k / 2) / k) as u8).collect();
    let img = ColorImage::from_rgba_premultiplied([g.size[0] as usize, g.size[1] as usize], &avg);
    match &mut g.blur {
        Some(h) => h.set(img, TextureOptions::NEAREST),
        None => {
            g.blur = Some(
                g.ctx
                    .load_texture("motion blur", img, TextureOptions::NEAREST),
            )
        }
    }
    let id = g.blur.as_ref().expect("set above").id();
    let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
    let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(g.size[0] as f32, g.size[1] as f32));
    let center_terrain = scene::prepare_terrain_depth(rect, p, t, tiles, &mut g.tex);
    if !center_terrain.is_empty() {
        ok &= wait_tiles(tiles, &center_terrain, deadline, cancel)?;
        scene::prepare_terrain_depth(rect, p, t, tiles, &mut g.tex);
    }
    let px = g.render(|pt, r, tex| {
        pt.image(id, r, uv, Color32::WHITE);
        scene::paint_overlays(pt, r, p, t, None, tex);
    })?;
    if let Some(error) = g.tex.render_error.clone().or_else(|| g.tex.models.error()) {
        anyhow::bail!("{error}");
    }
    Ok((px, ok))
}

fn panic_text(p: Box<dyn std::any::Any + Send>) -> String {
    let msg = p
        .downcast_ref::<&str>()
        .map(|s| s.to_string())
        .or_else(|| p.downcast_ref::<String>().cloned());
    format!("export crashed: {}", msg.unwrap_or_default())
}

fn finish_encoder(
    encoder: &mut Child,
    cancel: &AtomicBool,
) -> anyhow::Result<std::process::ExitStatus> {
    loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = encoder.kill();
            encoder.wait().context("Reaping cancelled encoder")?;
            return Err(Cancelled.into());
        }
        if let Some(status) = encoder.try_wait()? {
            return Ok(status);
        }
        std::thread::sleep(CANCEL_POLL);
    }
}

fn supervise_encoder(
    mut encoder: Child,
    frames_done: std::sync::mpsc::Receiver<bool>,
    cancel: &AtomicBool,
) -> anyhow::Result<std::process::ExitStatus> {
    loop {
        if cancel.load(Ordering::Relaxed) {
            return finish_encoder(&mut encoder, cancel);
        }
        match frames_done.recv_timeout(CANCEL_POLL) {
            Ok(true) => return finish_encoder(&mut encoder, cancel),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Ok(false) | Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                let _ = encoder.kill();
                return encoder.wait().context("Reaping failed encoder");
            }
        }
    }
}

pub struct Job {
    pub progress: Arc<AtomicU32>,
    pub total: u32,
    /// Ok = warnings
    pub result: Arc<Mutex<Option<anyhow::Result<Vec<String>>>>>,
    cancel: Arc<AtomicBool>,
}

impl Job {
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// GIF is capped at 30 s (ffmpeg's single-pass palette holds every frame in memory).
pub(crate) fn frame_count(p: &Project) -> u32 {
    let d = if p.export.format == Format::Gif {
        p.duration.min(30.0)
    } else {
        p.duration
    };
    // the epsilon keeps 2.1 s × 30 at 63 frames despite f32 rounding
    (d * p.export.output_fps() as f32 - 1e-3).ceil().max(1.0) as u32
}

pub fn start(project: Project, out: PathBuf, rs: egui_wgpu::RenderState, tiles: TileCache) -> Job {
    let job = Job {
        progress: Arc::default(),
        total: frame_count(&project),
        result: Arc::default(),
        cancel: Arc::default(),
    };
    let (progress, result, cancel) = (job.progress.clone(), job.result.clone(), job.cancel.clone());
    std::thread::spawn(move || {
        // panics while ffmpeg runs are caught inside `run`, which then cleans up; this catches the setup
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            run(&project, &out, &rs, &tiles, &progress, &cancel)
        }));
        let r = r.unwrap_or_else(|e| Err(anyhow::anyhow!(panic_text(e))));
        *result.lock().unwrap() = Some(r);
    });
    job
}

fn verified_project<'a>(
    project: &'a Project,
    cancel: &AtomicBool,
) -> anyhow::Result<std::borrow::Cow<'a, Project>> {
    let mut verified = std::borrow::Cow::Borrowed(project);
    if crate::media_source::ensure_estimates_current(project).is_err() {
        crate::media_source::verify_estimated_sources(verified.to_mut(), cancel).map_err(
            |error| {
                if cancel.load(Ordering::Relaxed) {
                    Cancelled.into()
                } else {
                    error
                }
            },
        )?;
    }
    Ok(verified)
}

fn run(
    p: &Project,
    out: &Path,
    rs: &egui_wgpu::RenderState,
    tiles: &TileCache,
    progress: &AtomicU32,
    cancel: &AtomicBool,
) -> anyhow::Result<Vec<String>> {
    if cancel.load(Ordering::Relaxed) {
        return Err(Cancelled.into());
    }
    let verified = verified_project(p, cancel)?;
    let p = verified.as_ref();
    crate::video::check_export_backend(p)?;
    let fps = p.export.output_fps();
    let mut g = Gpu::new(rs, p.export.size(), p);
    let mut audio = p.playback_audio();
    let stem = if p.export.format == Format::Gif {
        None
    } else {
        crate::motion::sound::Schedule::from_project(p).export_stem(cancel)?
    };
    if let Some((_, clip)) = &stem {
        audio.push(clip.clone());
    }
    let destination = std::path::absolute(out)?;
    let parent = destination
        .parent()
        .context("Export destination has no parent folder")?;
    let suffix = format!(".{}", p.export.format.extension());
    let staged = tempfile::Builder::new()
        .prefix(".omv-export-")
        .suffix(&suffix)
        .tempfile_in(parent)
        .context("Creating temporary video file")?
        .into_temp_path();
    let mut ff = spawn_ffmpeg(
        ffmpeg_path(),
        &ffmpeg_args(
            &p.export,
            &staged,
            &audio,
            frame_count(p) as f32 / p.export.output_fps() as f32,
        ),
    )?;
    let mut stdin = ff.stdin.take().expect("piped stdin");
    let mut stderr = ff.stderr.take().expect("piped stderr");
    // drained on its own thread so a chatty ffmpeg never blocks on a full pipe
    let diagnostics = std::thread::spawn(move || encoder_error_tail(&mut stderr));
    let mut slow = 0;
    let (encoded, status) = std::thread::scope(|scope| {
        let (done, frames_done) = std::sync::mpsc::channel();
        // Killing the encoder closes its reading end even if a frame write is blocked.
        let encoder = scope.spawn(move || supervise_encoder(ff, frames_done, cancel));
        let encoded = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            for n in 0..frame_count(p) {
                if cancel.load(Ordering::Relaxed) {
                    return Err(Cancelled.into());
                }
                let (px, ok) = render_frame(
                    &mut g,
                    p,
                    n as f32 / fps as f32,
                    fps,
                    p.motion_blur.samples(),
                    tiles,
                    cancel,
                )?;
                slow += !ok as u32;
                stdin
                    .write_all(&px)
                    .context("ffmpeg stopped accepting frames")?;
                progress.store(n + 1, Ordering::Relaxed);
            }
            anyhow::Ok(())
        }))
        .unwrap_or_else(|e| Err(anyhow::anyhow!(panic_text(e))));
        drop(stdin);
        let _ = done.send(encoded.is_ok());
        let status = encoder
            .join()
            .unwrap_or_else(|e| Err(anyhow::anyhow!(panic_text(e))));
        (encoded, status)
    });
    let tail = diagnostics.join().unwrap_or_default();
    let failed = match (encoded, status) {
        (_, Err(e)) if e.is::<Cancelled>() => Some(e),
        (Err(e), _) => Some(e),
        (_, Err(e)) => Some(e),
        (_, Ok(s)) if !s.success() => Some(anyhow::anyhow!("ffmpeg exited with {s}")),
        _ => None,
    };
    if let Some(e) = failed {
        return Err(if tail.is_empty() || e.is::<Cancelled>() {
            e
        } else {
            e.context(tail)
        });
    }
    if cancel.load(Ordering::Relaxed) {
        return Err(Cancelled.into());
    }
    std::fs::OpenOptions::new()
        .write(true)
        .open(&staged)?
        .sync_all()
        .context("Flushing encoded video")?;
    if cancel.load(Ordering::Relaxed) {
        return Err(Cancelled.into());
    }
    staged
        .persist(destination)
        .context("Writing encoded video to the destination")?;
    Ok(if slow > 0 {
        vec![format!(
            "Map tiles were missing or shown at lower resolution in {slow} exported frame(s)."
        )]
    } else {
        vec![]
    })
}

#[cfg(test)]
fn snapshot(
    project: &Project,
    time: f32,
    out: &Path,
    renderer: &egui_wgpu::RenderState,
    tiles: &TileCache,
) -> anyhow::Result<()> {
    snapshot::write(project, time, out, renderer, tiles, &AtomicBool::new(false)).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::{Aspect, Format};

    #[cfg(unix)]
    #[test]
    fn cancelling_encoder_finalization_reaps_the_child() {
        let mut encoder = Command::new("/bin/sleep").arg("30").spawn().unwrap();
        let cancel = AtomicBool::new(false);
        let result = std::thread::scope(|scope| {
            scope.spawn(|| {
                std::thread::sleep(Duration::from_millis(50));
                cancel.store(true, Ordering::Relaxed);
            });
            finish_encoder(&mut encoder, &cancel)
        });
        assert!(result.unwrap_err().is::<Cancelled>());
        assert!(!encoder.try_wait().unwrap().unwrap().success());
    }

    #[cfg(unix)]
    #[test]
    fn cancelling_export_releases_a_blocked_frame_write() {
        let mut encoder = Command::new("/bin/sleep")
            .arg("5")
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        let mut stdin = encoder.stdin.take().unwrap();
        let cancel = AtomicBool::new(false);
        let (_done, frames_done) = std::sync::mpsc::channel();
        std::thread::scope(|scope| {
            let supervisor = scope.spawn(|| supervise_encoder(encoder, frames_done, &cancel));
            scope.spawn(|| {
                std::thread::sleep(Duration::from_millis(50));
                cancel.store(true, Ordering::Relaxed);
            });
            assert_eq!(
                stdin
                    .write_all(&vec![0; 2 * 1024 * 1024])
                    .unwrap_err()
                    .kind(),
                std::io::ErrorKind::BrokenPipe
            );
            assert!(supervisor.join().unwrap().unwrap_err().is::<Cancelled>());
        });
    }

    #[test]
    #[ignore = "requires GPU and FFmpeg"]
    fn computed_motion_drives_saved_follower_and_encoded_output() {
        use crate::project::{Layer, LayerMeta};
        let (mut project, dir) = crate::motion_analysis::tests::footage_fixture();
        project.background.map = false;
        if let Layer::Overlay { media, opacity, .. } = &mut project.layers[0] {
            media.screen = true;
            media.width = 1.0;
            media.height = 1.0;
            *opacity = 1.0;
        }
        let mut text = Layer::new_text_fx(&crate::project::TEXT_FX[0], [0.4, 0.5]);
        if let Layer::TextFx {
            text: label,
            size,
            color,
            accent,
            ..
        } = &mut text
        {
            *label = "TRACKED".into();
            *size = 96.0;
            *color = [255, 20, 20, 255];
            *accent = [255, 20, 20, 255];
        }
        project.insert_layer(1, text, LayerMeta::default());
        let owner = project.meta(0).id;
        let track = project.tracking.tracks[0].id.clone();
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(320.0, 240.0));
        let view = crate::geo::View::new(
            &crate::project::Camera {
                center: [0.0, 0.0],
                zoom: 2.0,
                bearing: 0.0,
                pitch: 0.0,
            },
            [320.0, 240.0],
            false,
        );
        assert!(crate::tracking::attach_text(
            &mut project,
            1,
            owner,
            track.clone(),
            0.0,
            &view,
            rect
        ));
        let config = project.tracking.tracks[0]
            .analysis_settings
            .clone()
            .unwrap();
        let mut job = crate::motion_analysis::Job::start(&project, owner, track, config).unwrap();
        let started = Instant::now();
        let result = loop {
            if let Some(result) = job.poll() {
                break result.unwrap();
            }
            assert!(started.elapsed() < Duration::from_secs(30));
            std::thread::sleep(Duration::from_millis(5));
        };
        assert!(result.apply(&mut project));
        let mut loaded: Project =
            serde_json::from_str(&serde_json::to_string(&project).unwrap()).unwrap();
        loaded.export = ExportSettings {
            format: Format::WebM,
            ..es_mp4(160, 10)
        };
        let rs = test_rs();
        let cache = TileCache::without_workers(std::env::temp_dir());
        let output = dir.join("computed.webm");
        let saved = loaded.clone();
        run(
            &loaded,
            &output,
            &rs,
            &cache,
            &AtomicU32::new(0),
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(loaded, saved);
        crate::media_source::verify_estimated_sources(&mut loaded, &AtomicBool::new(false))
            .unwrap();
        let mut expected = loaded.clone();
        expected.meta_mut(1).attachment = None;
        if let Layer::TextFx {
            pos,
            size,
            rotation,
            ..
        } = &mut expected.layers[1]
        {
            *pos = [0.4 + 16.0 / 192.0, 0.5];
            *size = 96.0;
            *rotation = 0.0;
        }
        let mut gpu = Gpu::new(&rs, [320, 240], &loaded);
        let (actual, _) = render_frame(
            &mut gpu,
            &loaded,
            0.8,
            10,
            1,
            &cache,
            &AtomicBool::new(false),
        )
        .unwrap();
        let (baked, _) = render_frame(
            &mut gpu,
            &expected,
            0.8,
            10,
            1,
            &cache,
            &AtomicBool::new(false),
        )
        .unwrap();
        let error: u64 = actual
            .iter()
            .zip(&baked)
            .map(|(a, b)| a.abs_diff(*b) as u64)
            .sum();
        assert!(
            error < actual.len() as u64,
            "computed vs baked mean channel error exceeds 1/255: {error}"
        );
        let size = loaded.export.size();
        if let Layer::TextFx { size: font, .. } = &mut expected.layers[1] {
            *font = 96.0 * (size[0] as f32 / size[1] as f32) / (320.0 / 240.0);
        }
        let mut gpu = Gpu::new(&rs, size, &expected);
        let (baked, _) = render_frame(
            &mut gpu,
            &expected,
            0.8,
            10,
            1,
            &cache,
            &AtomicBool::new(false),
        )
        .unwrap();
        let decoded =
            crate::video::decode_frame(&output, 0.8, 640, &AtomicBool::new(false)).unwrap();
        assert_eq!([decoded.width(), decoded.height()], size);
        let red_center = |pixels: &[u8]| {
            let mut sum = [0.0f64; 3];
            for (i, p) in pixels.as_chunks::<4>().0.iter().enumerate() {
                if p[0] > 120 && p[0] > p[1].saturating_add(50) && p[0] > p[2].saturating_add(50) {
                    sum[0] += (i % size[0] as usize) as f64;
                    sum[1] += (i / size[0] as usize) as f64;
                    sum[2] += 1.0;
                }
            }
            assert!(sum[2] > 20.0, "no red follower text");
            [sum[0] / sum[2], sum[1] / sum[2]]
        };
        let actual = red_center(decoded.as_raw());
        let expected = red_center(&baked);
        assert!(
            (actual[0] - expected[0]).hypot(actual[1] - expected[1]) < 3.0,
            "encoded follower centroid {actual:?} vs known {expected:?}"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    #[ignore = "requires GPU, FFmpeg and OMV_TRACKED_FOOTAGE_PROJECT"]
    fn saved_regional_follower_matches_preview_in_offline_export() {
        let file = std::env::var_os("OMV_TRACKED_FOOTAGE_PROJECT").expect("Set the fixture path");
        let fixture = crate::project::load(&std::path::PathBuf::from(file)).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let name = "เชียงใหม่.omv";
        let bundled = dir.path().join("bundled");
        let moved = dir.path().join("moved");
        crate::assets::bundle(&fixture, &bundled.join(name)).unwrap();
        std::fs::rename(&bundled, &moved).unwrap();

        let mut project = crate::project::load(&moved.join(name)).unwrap();
        let source = project
            .layers
            .iter_mut()
            .find_map(crate::project::Layer::stored_video_mut)
            .unwrap();
        assert!(source.path.starts_with(&moved) && source.path.is_file());
        let cancel = AtomicBool::new(false);
        crate::media_source::verify_estimated_sources(&mut project, &cancel).unwrap();
        project.export = ExportSettings {
            format: Format::WebM,
            ..es_mp4(360, 24)
        };
        let tiles = TileCache::without_workers(dir.path().join("tiles"));
        let rs = test_rs();
        let size = project.export.size();
        let mut gpu = Gpu::new(&rs, size, &project);
        let movie = dir.path().join("เชียงใหม่.webm");
        run(&project, &movie, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();

        let center = |rgba: &[u8]| {
            let mut total = [0.0, 0.0, 0.0];
            for (index, pixel) in rgba.as_chunks::<4>().0.iter().enumerate() {
                if pixel[0] > 135
                    && pixel[2] > 135
                    && pixel[0].saturating_sub(pixel[1]) > 80
                    && pixel[2].saturating_sub(pixel[1]) > 80
                {
                    total[0] += (index % size[0] as usize) as f64;
                    total[1] += (index / size[0] as usize) as f64;
                    total[2] += 1.;
                }
            }
            assert!(
                total[2] > 25.,
                "expected the fixture's magenta tracking label"
            );
            [total[0] / total[2], total[1] / total[2]]
        };
        let positions = [24, 48].map(|frame| {
            let time = frame as f32 / 24.;
            let (preview, _) =
                render_frame(&mut gpu, &project, time, 24, frame, &tiles, &cancel).unwrap();
            let encoded =
                crate::video::decode_frame(&movie, time, size[0].max(size[1]), &cancel).unwrap();
            let [px, py] = center(&preview);
            let [ex, ey] = center(encoded.as_raw());
            assert!(
                (px - ex).hypot(py - ey) < 3.,
                "frame {frame}: preview ({px}, {py}), export ({ex}, {ey})"
            );
            [ex, ey]
        });
        assert!((positions[0][0] - positions[1][0]).hypot(positions[0][1] - positions[1][1]) > 3.);
    }

    #[test]
    #[ignore = "requires GPU and FFmpeg"]
    fn tracked_plain_title_matches_baked_frame() {
        tracked_screen_follower_matches_baked_frame(0);
    }
    #[test]
    #[ignore = "requires GPU and FFmpeg"]
    fn tracked_chart_matches_baked_frame() {
        tracked_screen_follower_matches_baked_frame(1);
    }

    #[test]
    #[ignore = "requires GPU and FFmpeg"]
    fn tracked_callouts_match_baked_frames() {
        tracked_screen_follower_matches_baked_frame(2);
        tracked_screen_follower_matches_baked_frame(3);
    }

    #[test]
    #[ignore = "requires GPU and FFmpeg"]
    fn tracked_arrows_match_baked_frames_in_both_media_passes() {
        for kind in 4..=9 {
            tracked_screen_follower_matches_baked_frame(kind);
        }
    }

    #[test]
    #[ignore = "requires GPU and FFmpeg"]
    fn tracked_markers_match_baked_compositions() {
        tracked_screen_follower_matches_baked_frame(10);
        tracked_screen_follower_matches_baked_frame(11);
    }

    #[test]
    #[ignore = "requires GPU and FFmpeg"]
    fn tracked_routes_match_baked_compositions() {
        for kind in 12..=15 {
            tracked_screen_follower_matches_baked_frame(kind);
        }
    }

    fn tracked_screen_follower_matches_baked_frame(kind: u8) {
        use crate::project::{Layer, LayerMeta};
        use crate::tracking::{Pose, Sample};
        let (mut project, dir) = crate::motion_analysis::tests::footage_fixture();
        project.background.map = false;
        project.insert_layer(
            1,
            if kind == 1 {
                Layer::new_chart([0.3, 0.4], [0.3, 0.3])
            } else {
                Layer::new_title("Plain tracked title".into(), [0.3, 0.4], 0.0)
            },
            LayerMeta::default(),
        );
        if (2..=3).contains(&kind) {
            let preset = if kind == 2 {
                &crate::project::CALLOUTS[0]
            } else {
                crate::project::CALLOUTS
                    .iter()
                    .find(|p| p.style.group() != crate::project::CalloutGroup::Basic)
                    .unwrap()
            };
            project.layers[1] = Layer::new_callout_from(preset, [0.0, 0.0]);
            if let Layer::Callout {
                screen_anchor,
                offset,
                ..
            } = &mut project.layers[1]
            {
                *screen_anchor = Some([0.3, 0.4]);
                *offset = [60.0, -40.0];
            }
        }
        if (4..=9).contains(&kind) {
            project.layers[1] = Layer::new_arrow([0.0, 0.0], [1.0, 1.0]);
            if let Layer::Arrow {
                screen,
                style,
                width,
                color,
                curve,
                float,
                ..
            } = &mut project.layers[1]
            {
                *screen = Some([[0.2, 0.4], [0.4, 0.4]]);
                *width = 18.0;
                *color = [255, 60, 30, 255];
                *curve = 0.2;
                *float = kind.is_multiple_of(2);
                *style = match (kind - 4) / 2 {
                    0 => crate::project::ArrowStyle::Swoosh,
                    1 => crate::project::ArrowStyle::Taper,
                    _ => crate::project::ArrowStyle::Stream,
                };
            }
            if !kind.is_multiple_of(2)
                && let Layer::Overlay { opacity, .. } = &mut project.layers[0]
            {
                *opacity = 0.25;
            }
        }
        if kind >= 10 {
            project.layers[1] =
                Layer::new_marker([0.0, 0.0], "TRACKED".into(), [255, 90, 40, 255], 0.0);
            if let Layer::Marker {
                screen_anchor,
                size,
                label_size,
                anim,
                custom,
                ..
            } = &mut project.layers[1]
            {
                *screen_anchor = Some([0.3, 0.4]);
                *size = 100.0;
                *label_size = 52.0;
                *anim = crate::project::MarkerAnim::Pulse;
                if kind == 11 {
                    let mut png = std::io::Cursor::new(vec![]);
                    let mut image =
                        image::RgbaImage::from_pixel(40, 24, image::Rgba([0, 210, 255, 255]));
                    for y in 0..12 {
                        for x in 0..20 {
                            image.put_pixel(x, y, image::Rgba([255, 30, 90, 255]));
                        }
                    }
                    image::DynamicImage::ImageRgba8(image)
                        .write_to(&mut png, image::ImageFormat::Png)
                        .unwrap();
                    *custom = base64::Engine::encode(
                        &base64::engine::general_purpose::STANDARD,
                        png.into_inner(),
                    );
                }
            }
        }
        if kind >= 12 {
            project.layers[1] = Layer::new_route(vec![[0.0, 0.0], [1.0, 1.0]], false);
            if let Layer::Route {
                screen,
                width,
                color,
                effect,
                effect_dur,
                exit,
                exit_dur,
                end,
                glow,
                start_cap,
                end_cap,
                icon,
                ..
            } = &mut project.layers[1]
            {
                *screen = Some(vec![[0.2, 0.3], [0.3, 0.5], [0.4, 0.3]]);
                *width = 14.0;
                *color = [255, 80, 30, 255];
                *effect = if kind == 13 {
                    crate::project::RouteFx::Flow
                } else {
                    crate::project::RouteFx::DrawOn
                };
                *effect_dur = if kind == 12 { 2.0 } else { 0.1 };
                *end = 1.0;
                *exit_dur = 0.8;
                *exit = match kind {
                    14 => crate::project::RouteExit::Erase,
                    15 => crate::project::RouteExit::Retract,
                    _ => crate::project::RouteExit::None,
                };
                *glow = Some(([255, 160, 20, 255], 0.8));
                start_cap.shape = crate::project::CapShape::Circle;
                end_cap.shape = crate::project::CapShape::Arrow;
                *icon = Some(crate::project::RouteIcon {
                    kind: crate::project::IconKind::Text { text: "R".into() },
                    size: 40.0,
                    rotate: true,
                    place: Default::default(),
                    delay: 0.0,
                    after_line: false,
                    angle: 0.0,
                    flip: false,
                });
            }
        }
        let owner = project.meta(0).id;
        let track = project.tracking.tracks[0].id.clone();
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(320.0, 240.0));
        let view = crate::geo::View::new(
            &crate::project::Camera {
                center: [0.0, 0.0],
                zoom: 2.0,
                bearing: 0.0,
                pitch: 0.0,
            },
            [320.0, 240.0],
            false,
        );
        // Fixture source covers .8 frame width, aspect 4:3, so .1 source-X moves .08 frame-X.
        if let Layer::Overlay { media, .. } = &mut project.layers[0] {
            media.screen = true;
            media.width = 0.8;
            media.height = 0.8;
        }
        project.tracking.tracks[0].corrections = vec![
            Sample {
                time: 0.0,
                pose: Pose {
                    center: [0.4, 0.5],
                    ..Default::default()
                },
                ..Default::default()
            },
            Sample {
                time: 0.8,
                pose: Pose {
                    center: [0.5, 0.5],
                    scale: 1.5,
                    rotation: 30.0,
                },
                ..Default::default()
            },
        ];
        project.tracking.tracks[0].intervals = vec![[0.0, 1.0]];
        assert!(crate::tracking::attach_text(
            &mut project,
            1,
            owner,
            track,
            0.0,
            &view,
            rect
        ));
        // Zero offset isolates the known source-center shift from rotating placement offsets.
        let binding = project.meta_mut(1).attachment.as_mut().unwrap();
        binding.offset = [0.0, 0.0];
        binding.reference = Some(Pose {
            center: [0.42, 0.5],
            scale: 0.8 * (320.0 / 240.0),
            rotation: 0.0,
        });
        if let Layer::Title {
            background,
            outline,
            ..
        } = &mut project.layers[1]
        {
            *background = [20, 80, 160, 255];
            *outline = 2.0;
        }
        let time = if kind == 3 { 0.2 } else { 0.8 };
        if kind == 3
            && let Layer::Callout { anim, .. } = &mut project.layers[1]
        {
            *anim = crate::project::CalloutAnim::Wipe;
        }
        if (4..=9).contains(&kind) {
            project.meta_mut(1).motion.entrance = Some(crate::motion::Cue {
                effect: crate::motion::Effect::Rise,
                duration: 1.,
                curve: crate::motion::Curve::Linear,
                ..Default::default()
            });
        }
        let mut expected = project.clone();
        expected.meta_mut(1).attachment = None;
        if let Layer::Title {
            pos,
            size,
            rotation,
            ..
        } = &mut expected.layers[1]
        {
            *pos = [0.38, 0.4];
            *size = 84.0;
            *rotation = 30.0;
        }
        if let Layer::Chart {
            pos,
            scale,
            rotation,
            ..
        } = &mut expected.layers[1]
        {
            *pos = [0.38, 0.4];
            *scale = 1.5;
            *rotation = 30.0;
        }
        if let Layer::Callout {
            screen_anchor,
            scale,
            rotation,
            ..
        } = &mut expected.layers[1]
        {
            *screen_anchor = Some([0.38, 0.4]);
            *scale = 1.5;
            *rotation = 30.0;
        }
        if kind == 3
            && let Layer::Callout {
                screen_anchor,
                scale,
                rotation,
                ..
            } = &mut expected.layers[1]
        {
            *screen_anchor = Some([0.32, 0.4]);
            *scale = 1.125;
            *rotation = 7.5;
        }
        if let Layer::Route {
            screen,
            scale,
            rotation,
            ..
        } = &mut expected.layers[1]
        {
            *screen = Some(vec![[0.28, 0.3], [0.38, 0.5], [0.48, 0.3]]);
            *scale = 1.5;
            *rotation = 30.0;
        }
        if let Layer::Marker {
            screen_anchor,
            scale,
            rotation,
            size,
            ..
        } = &mut expected.layers[1]
        {
            *screen_anchor = Some([0.38, 0.4]);
            *scale = 1.5;
            *rotation = 40.0;
            *size = 105.0;
            let tracks = &mut project.meta_mut(1).transform;
            for (track, start, end) in [
                (&mut tracks.size, 90.0, 120.0),
                (&mut tracks.rotation, 350.0, 30.0),
            ] {
                for (time, value) in [(0.0, start), (1.6, end)] {
                    track.insert(crate::keyframes::Keyframe {
                        time,
                        value,
                        ease: crate::project::Ease::Linear,
                    });
                }
            }
        }
        if let Layer::Arrow {
            screen,
            scale,
            rotation,
            ..
        } = &mut expected.layers[1]
        {
            *screen = Some([[0.28, 0.4], [0.48, 0.4]]);
            *scale = 1.5;
            *rotation = 30.0;
        }
        if let Layer::Route { width, .. } | Layer::Arrow { width, .. } = &mut expected.layers[1] {
            *width = 14.0;
            let track = &mut project.meta_mut(1).transform.size;
            for (time, value) in [(0.0, 8.0), (1.6, 20.0)] {
                track.insert(crate::keyframes::Keyframe {
                    time,
                    value,
                    ease: crate::project::Ease::Linear,
                });
            }
        }
        let rs = test_rs();
        let cache = TileCache::without_workers(std::env::temp_dir());
        let mut gpu = Gpu::new(&rs, [320, 240], &project);
        let (actual, _) = render_frame(
            &mut gpu,
            &project,
            time,
            10,
            1,
            &cache,
            &AtomicBool::new(false),
        )
        .unwrap();
        let (baked, _) = render_frame(
            &mut gpu,
            &expected,
            time,
            10,
            1,
            &cache,
            &AtomicBool::new(false),
        )
        .unwrap();
        if kind == 13 {
            let mut edited = project.clone();
            let before = crate::frame_route::points(&edited, 1, time, &view, rect).unwrap();
            assert!(crate::frame_route::edit(
                &mut edited,
                1,
                time,
                &view,
                rect,
                crate::frame_route::Edit::Move(0, before[0] + egui::vec2(-25.0, 15.0))
            ));
            let (edited_pixels, _) = render_frame(
                &mut gpu,
                &edited,
                time,
                10,
                1,
                &cache,
                &AtomicBool::new(false),
            )
            .unwrap();
            let difference: u64 = actual
                .iter()
                .zip(&edited_pixels)
                .map(|(a, b)| a.abs_diff(*b) as u64)
                .sum();
            assert!(difference > 1000);
            let mut loaded: Project =
                serde_json::from_str(&serde_json::to_string(&edited).unwrap()).unwrap();
            assert!(crate::timeline::split_layer(&mut loaded, 1, 0.5));
            let (reloaded, _) = render_frame(
                &mut gpu,
                &loaded,
                time,
                10,
                1,
                &cache,
                &AtomicBool::new(false),
            )
            .unwrap();
            let error: u64 = edited_pixels
                .iter()
                .zip(&reloaded)
                .map(|(a, b)| a.abs_diff(*b) as u64)
                .sum();
            assert!(error < edited_pixels.len() as u64);
            image::save_buffer(
                std::env::temp_dir().join("omv_frame_route_edited.png"),
                &edited_pixels,
                320,
                240,
                image::ColorType::Rgba8,
            )
            .unwrap();
        }
        if kind >= 12 {
            let mut split = project.clone();
            assert!(crate::timeline::split_layer(&mut split, 1, 0.5));
            let (after, _) = render_frame(
                &mut gpu,
                &split,
                time,
                10,
                1,
                &cache,
                &AtomicBool::new(false),
            )
            .unwrap();
            let error: u64 = actual
                .iter()
                .zip(&after)
                .map(|(a, b)| a.abs_diff(*b) as u64)
                .sum();
            assert!(
                error < actual.len() as u64,
                "frame route split changes rendered path/clock: {error}"
            );
        }
        let error: u64 = actual
            .iter()
            .zip(&baked)
            .map(|(a, b)| a.abs_diff(*b) as u64)
            .sum();
        assert!(
            error * 100 < actual.len() as u64 * 15,
            "screen follower mean channel error exceeds .15/255: {error}; kind={kind}"
        );
        if (4..=9).contains(&kind) {
            let mut resting = project.clone();
            resting.meta_mut(1).motion = Default::default();
            let (without_motion, _) = render_frame(
                &mut gpu,
                &resting,
                time,
                10,
                1,
                &cache,
                &AtomicBool::new(false),
            )
            .unwrap();
            assert_ne!(
                actual, without_motion,
                "shared motion did not affect an arrow in pass {kind}"
            );
        }
        if kind >= 4 {
            let mut hidden = project.clone();
            hidden.meta_mut(1).hidden = true;
            let (background, _) = render_frame(
                &mut gpu,
                &hidden,
                time,
                10,
                1,
                &cache,
                &AtomicBool::new(false),
            )
            .unwrap();
            let visible: u64 = actual
                .iter()
                .zip(&background)
                .map(|(a, b)| a.abs_diff(*b) as u64)
                .sum();
            assert!(visible > 1000, "follower absent from pass, kind={kind}");
            if (4..=9).contains(&kind) || kind >= 12 {
                let mut fading = project.clone();
                for (time, value) in [(0.7, 1.0), (0.9, 0.0)] {
                    fading
                        .meta_mut(1)
                        .transform
                        .opacity
                        .insert(crate::keyframes::Keyframe {
                            time,
                            value,
                            ease: crate::project::Ease::Linear,
                        });
                }
                let render = |gpu: &mut Gpu, p: &Project, time| {
                    render_frame(gpu, p, time, 10, 1, &cache, &AtomicBool::new(false))
                        .unwrap()
                        .0
                };
                let faded = render(&mut gpu, &fading, time);
                let difference: u64 = faded
                    .iter()
                    .zip(&background)
                    .map(|(a, b)| u64::from(a.abs_diff(*b)))
                    .sum();
                assert!(difference > visible / 4 && difference < visible * 3 / 4);
                assert_eq!(
                    render(&mut gpu, &fading, 0.9),
                    render(&mut gpu, &hidden, 0.9)
                );
            }
        }
        image::save_buffer(
            std::env::temp_dir().join(match kind {
                0 => "omv_tracked_plain_title.png",
                1 => "omv_tracked_chart.png",
                2 => "omv_tracked_callout_basic.png",
                3 => "omv_tracked_callout_library.png",
                4 => "omv_tracked_arrow_above.png",
                10 => "omv_tracked_marker.png",
                11 => "omv_tracked_marker_image.png",
                12 => "omv_tracked_route_draw.png",
                13 => "omv_tracked_route_flow.png",
                14 => "omv_tracked_route_erase.png",
                15 => "omv_tracked_route_retract.png",
                _ => "omv_tracked_arrow_below.png",
            }),
            &actual,
            320,
            240,
            image::ColorType::Rgba8,
        )
        .unwrap();
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    #[ignore = "requires GPU and FFmpeg"]
    fn footage_regions_match_baked_geometry_with_holes_and_outside_mask() {
        use crate::project::{Layer, LayerMeta, Placement, Region, RegionFx};
        use crate::tracking::{Binding, Pose, Sample};
        let (mut project, dir) = crate::motion_analysis::tests::footage_fixture();
        project.background.map = false;
        if let Layer::Overlay { media, opacity, .. } = &mut project.layers[0] {
            media.screen = true;
            media.width = 1.0;
            media.height = 1.0;
            *opacity = 0.25;
        }
        project.tracking.tracks[0].corrections = vec![
            Sample::default(),
            Sample {
                time: 0.8,
                pose: Pose {
                    center: [0.6, 0.5],
                    ..Default::default()
                },
                ..Default::default()
            },
        ];
        project.tracking.tracks[0].intervals = vec![[0.0, 1.0]];
        let mut r = Region::new(
            "Tracked region".into(),
            vec![[0.2, 0.2], [0.6, 0.2], [0.6, 0.6], [0.2, 0.6]],
        );
        r.footage = Some(crate::footage_region::Space::Track);
        r.holes = vec![vec![[0.3, 0.3], [0.4, 0.3], [0.4, 0.4], [0.3, 0.4]]];
        r.fill = [255, 20, 20, 180];
        r.border = [255, 255, 255, 255];
        r.effect = RegionFx::FadeIn;
        r.effect_dur = 0.1;
        let binding = Binding {
            owner: project.meta(0).id,
            track: project.tracking.tracks[0].id.clone(),
            ..Default::default()
        };
        project.insert_layer(
            1,
            Layer::Region(r),
            LayerMeta {
                attachment: Some(binding),
                ..Default::default()
            },
        );
        let project: Project =
            serde_json::from_str(&serde_json::to_string(&project).unwrap()).unwrap();
        let rs = test_rs();
        let cache = TileCache::without_workers(std::env::temp_dir());
        let mut gpu = Gpu::new(&rs, [320, 240], &project);
        for (placement, keyed, time, outside_opacity) in [
            (Placement::Flat, false, 0.8, 0.8),
            (Placement::Only, false, 0.8, 0.8),
            (Placement::Only, false, 0.8, 0.35),
            (Placement::Flat, true, 0.8, 0.8),
            (Placement::Flat, true, 0.4, 0.8),
        ] {
            let mut tracked = project.clone();
            let Layer::Region(r) = &mut tracked.layers[1] else {
                panic!()
            };
            r.placement = placement;
            r.controls.outside_opacity = outside_opacity;
            if keyed {
                let rings = (0..r.ring_names().len())
                    .map(|i| r.ring(i).unwrap().clone())
                    .collect::<Vec<_>>();
                crate::footage_keys::insert(
                    r,
                    crate::footage_keys::Key {
                        time: 0.0,
                        rings: rings.clone(),
                    },
                )
                .unwrap();
                let mut rings = rings;
                for ring in &mut rings {
                    for p in ring {
                        p[0] += 0.1;
                    }
                }
                rings[0][0][0] += 0.05;
                crate::footage_keys::insert(r, crate::footage_keys::Key { time: 0.8, rings })
                    .unwrap();
            }
            let mut expected = tracked.clone();
            expected.meta_mut(1).attachment = None;
            let Layer::Region(r) = &mut expected.layers[1] else {
                panic!()
            };
            r.footage = Some(crate::footage_region::Space::Screen);
            r.vertex_keys.clear();
            for i in 0..r.ring_names().len() {
                for p in r.ring_mut(i).unwrap() {
                    p[0] += 0.1 * time as f64 / 0.8;
                }
            }
            if keyed {
                r.points[0][0] += 0.05 * time as f64 / 0.8;
            }
            if time == 0.4 {
                r.border_width = 8.0;
                for (time, value) in [(0.0, 4.), (0.8, 12.)] {
                    tracked
                        .meta_mut(1)
                        .transform
                        .size
                        .insert(crate::keyframes::Keyframe {
                            time,
                            value,
                            ease: crate::project::Ease::Linear,
                        });
                }
            }
            let (actual, _) = render_frame(
                &mut gpu,
                &tracked,
                time,
                10,
                1,
                &cache,
                &AtomicBool::new(false),
            )
            .unwrap();
            let (baked, _) = render_frame(
                &mut gpu,
                &expected,
                time,
                10,
                1,
                &cache,
                &AtomicBool::new(false),
            )
            .unwrap();
            let error: u64 = actual
                .iter()
                .zip(&baked)
                .map(|(a, b)| a.abs_diff(*b) as u64)
                .sum();
            assert!(
                error < actual.len() as u64,
                "tracked region differs from known baked polygon: {error}"
            );
            let mut hidden = tracked.clone();
            hidden.meta_mut(1).hidden = true;
            let (background, _) = render_frame(
                &mut gpu,
                &hidden,
                time,
                10,
                1,
                &cache,
                &AtomicBool::new(false),
            )
            .unwrap();
            let visible: u64 = actual
                .iter()
                .zip(&background)
                .map(|(a, b)| a.abs_diff(*b) as u64)
                .sum();
            assert!(visible > 10000);
            let mut fading = tracked.clone();
            for (time, value) in [(0.0, 1.0), (0.8, 0.0)] {
                fading
                    .meta_mut(1)
                    .transform
                    .opacity
                    .insert(crate::keyframes::Keyframe {
                        time,
                        value,
                        ease: crate::project::Ease::Linear,
                    });
            }
            let fading: Project =
                serde_json::from_str(&serde_json::to_string(&fading).unwrap()).unwrap();
            let (faded, _) = render_frame(
                &mut gpu,
                &fading,
                time,
                10,
                1,
                &cache,
                &AtomicBool::new(false),
            )
            .unwrap();
            if time == 0.8 {
                assert_eq!(faded, background);
            } else {
                let difference: u64 = faded
                    .iter()
                    .zip(&background)
                    .map(|(a, b)| u64::from(a.abs_diff(*b)))
                    .sum();
                assert!(difference > visible / 4 && difference < visible * 3 / 4);
            }
            if placement == Placement::Flat && time > 0.7 {
                let i = (84 * 320 + 144) * 4;
                assert_eq!(
                    &actual[i..i + 4],
                    &background[i..i + 4],
                    "hole must remain unfilled"
                );
                image::save_buffer(
                    std::env::temp_dir().join("omv_footage_region.png"),
                    &actual,
                    320,
                    240,
                    image::ColorType::Rgba8,
                )
                .unwrap();
            }
            if placement == Placement::Only && outside_opacity < 0.8 {
                let mut legacy = tracked.clone();
                let Layer::Region(r) = &mut legacy.layers[1] else {
                    unreachable!()
                };
                r.controls.outside_opacity = 0.8;
                let (darker, _) = render_frame(
                    &mut gpu,
                    &legacy,
                    time,
                    10,
                    1,
                    &cache,
                    &AtomicBool::new(false),
                )
                .unwrap();
                // The top twenty rows stay outside the tracked polygon.
                let brightness = |pixels: &[u8]| -> u64 {
                    pixels[..320 * 20 * 4]
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .flat_map(|pixel| &pixel[..3])
                        .map(|channel| u64::from(*channel))
                        .sum()
                };
                assert!(brightness(&actual) > brightness(&darker));
                assert!(brightness(&actual) < brightness(&background));
            }
            if keyed && time > 0.7 {
                tracked.export = ExportSettings {
                    format: Format::WebM,
                    ..es_mp4(160, 10)
                };
                let output = dir.join("vertex-corrections.webm");
                run(
                    &tracked,
                    &output,
                    &rs,
                    &cache,
                    &AtomicU32::new(0),
                    &AtomicBool::new(false),
                )
                .unwrap();
                let size = tracked.export.size();
                let mut target = Gpu::new(&rs, size, &expected);
                let (known, _) = render_frame(
                    &mut target,
                    &expected,
                    time,
                    10,
                    1,
                    &cache,
                    &AtomicBool::new(false),
                )
                .unwrap();
                let decoded =
                    crate::video::decode_frame(&output, time, 640, &AtomicBool::new(false))
                        .unwrap();
                assert_eq!([decoded.width(), decoded.height()], size);
                let center = |pixels: &[u8]| {
                    let mut sum = [0.0f64; 3];
                    for (i, p) in pixels.as_chunks::<4>().0.iter().enumerate() {
                        if p[0] > 120
                            && p[0] > p[1].saturating_add(50)
                            && p[0] > p[2].saturating_add(50)
                        {
                            sum[0] += (i % size[0] as usize) as f64;
                            sum[1] += (i / size[0] as usize) as f64;
                            sum[2] += 1.0;
                        }
                    }
                    assert!(sum[2] > 100.0);
                    [sum[0] / sum[2], sum[1] / sum[2]]
                };
                let a = center(decoded.as_raw());
                let b = center(&known);
                assert!(
                    (a[0] - b[0]).hypot(a[1] - b[1]) < 2.5,
                    "encoded corrected-region centroid {a:?} vs {b:?}"
                );
            }
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    #[ignore = "requires GPU"]
    fn marker_end_and_fade_cover_badge_border_label_and_custom_image() {
        use crate::project::Layer;
        let mut project = Project::default();
        project.background.map = false;
        project.layers.clear();
        project.meta.clear();
        let mut marker = Layer::new_marker([0., 0.], "END".into(), [255, 40, 20, 255], 0.);
        if let Layer::Marker {
            screen_anchor,
            size,
            label_size,
            border,
            end,
            fade_out,
            ..
        } = &mut marker
        {
            *screen_anchor = Some([0.3, 0.4]);
            *size = 120.;
            *label_size = 72.;
            *border = 20.;
            *end = Some(2.);
            *fade_out = 1.;
        }
        project.insert_layer(0, marker, Default::default());
        let rs = test_rs();
        let cache = TileCache::without_workers(std::env::temp_dir());
        let mut gpu = Gpu::new(&rs, [320, 240], &project);
        for custom in [false, true] {
            if custom {
                let mut png = std::io::Cursor::new(vec![]);
                image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
                    40,
                    24,
                    image::Rgba([0, 210, 255, 255]),
                ))
                .write_to(&mut png, image::ImageFormat::Png)
                .unwrap();
                if let Layer::Marker { custom, .. } = &mut project.layers[0] {
                    *custom = base64::Engine::encode(
                        &base64::engine::general_purpose::STANDARD,
                        png.into_inner(),
                    );
                }
            }
            let (faded, _) = render_frame(
                &mut gpu,
                &project,
                1.5,
                30,
                1,
                &cache,
                &AtomicBool::new(false),
            )
            .unwrap();
            let mut full = project.clone();
            if let Layer::Marker { fade_out, .. } = &mut full.layers[0] {
                *fade_out = 0.;
            }
            let (opaque, _) =
                render_frame(&mut gpu, &full, 1.5, 30, 1, &cache, &AtomicBool::new(false)).unwrap();
            for (time, value) in [(1.25, 1.0), (1.75, 0.0)] {
                full.meta_mut(0)
                    .transform
                    .opacity
                    .insert(crate::keyframes::Keyframe {
                        time,
                        value,
                        ease: crate::project::Ease::Linear,
                    });
            }
            let (keyed, _) =
                render_frame(&mut gpu, &full, 1.5, 30, 1, &cache, &AtomicBool::new(false)).unwrap();
            assert_eq!(keyed, faded);
            let mut hidden = project.clone();
            hidden.meta_mut(0).hidden = true;
            let (background, _) = render_frame(
                &mut gpu,
                &hidden,
                1.5,
                30,
                1,
                &cache,
                &AtomicBool::new(false),
            )
            .unwrap();
            let render_end = |gpu: &mut Gpu, p: &Project| {
                render_frame(gpu, p, 1.75, 30, 1, &cache, &AtomicBool::new(false))
                    .unwrap()
                    .0
            };
            assert_eq!(render_end(&mut gpu, &full), render_end(&mut gpu, &hidden));
            let mut samples = vec![(96, 96)];
            if !custom {
                samples.push((96, 87));
            }
            for (x, y) in samples {
                let i = (y * 320 + x) * 4;
                assert!(
                    opaque[i..i + 3]
                        .iter()
                        .zip(&background[i..i + 3])
                        .map(|(a, b)| a.abs_diff(*b) as u32)
                        .sum::<u32>()
                        > 30,
                    "sample must hit visible marker artwork"
                );
                for channel in 0..3 {
                    let expected =
                        (opaque[i + channel] as f32 + background[i + channel] as f32) / 2.;
                    assert!(
                        (faded[i + channel] as f32 - expected).abs() < 3.0,
                        "marker alpha at {x},{y}, custom={custom}, channel={channel}"
                    );
                }
            }
            // A half-faded glyph over its half-faded shadow can darken at most 0.15 of the background beyond a flattened half fade.
            let mut labels = 0;
            for y in 80..115 {
                for x in 116..190 {
                    let i = (y * 320 + x) * 4;
                    if opaque[i..i + 3].iter().all(|v| *v > 220) {
                        labels += 1;
                        for channel in 0..3 {
                            let bg = background[i + channel] as f32;
                            let expected = (opaque[i + channel] as f32 + bg) / 2.0;
                            let value = faded[i + channel] as f32;
                            assert!(
                                value >= expected - 0.15 * bg - 2.0 && value <= expected + 2.0,
                                "label {x},{y}, channel={channel}, value={value}"
                            );
                        }
                    }
                }
            }
            assert!(labels > 20);
            if custom {
                let mut pulse = project.clone();
                if let Layer::Marker { anim, .. } = &mut pulse.layers[0] {
                    *anim = crate::project::MarkerAnim::Pulse;
                }
                let (ring, _) = render_frame(
                    &mut gpu,
                    &pulse,
                    1.5,
                    30,
                    1,
                    &cache,
                    &AtomicBool::new(false),
                )
                .unwrap();
                if let Layer::Marker { fade_out, .. } = &mut pulse.layers[0] {
                    *fade_out = 0.;
                }
                let (ring_full, _) = render_frame(
                    &mut gpu,
                    &pulse,
                    1.5,
                    30,
                    1,
                    &cache,
                    &AtomicBool::new(false),
                )
                .unwrap();
                let i = (70 * 320 + 96) * 4;
                assert!(
                    ring_full[i] > background[i] + 10,
                    "sample must hit the outer pulse"
                );
                for channel in 0..3 {
                    let expected =
                        (ring_full[i + channel] as f32 + background[i + channel] as f32) / 2.;
                    assert!((ring[i + channel] as f32 - expected).abs() < 3.0);
                }
            }
            let (ended, _) = render_frame(
                &mut gpu,
                &project,
                2.1,
                30,
                1,
                &cache,
                &AtomicBool::new(false),
            )
            .unwrap();
            assert_eq!(ended, background);
            let mut split = project.clone();
            assert!(crate::timeline::split_layer(&mut split, 0, 1.));
            let split: Project =
                serde_json::from_str(&serde_json::to_string(&split).unwrap()).unwrap();
            let (after, _) = render_frame(
                &mut gpu,
                &split,
                1.5,
                30,
                1,
                &cache,
                &AtomicBool::new(false),
            )
            .unwrap();
            assert_eq!(after, faded);
            image::save_buffer(
                std::env::temp_dir().join(if custom {
                    "omv_marker_custom_fade.png"
                } else {
                    "omv_marker_fade.png"
                }),
                &faded,
                320,
                240,
                image::ColorType::Rgba8,
            )
            .unwrap();
        }
        let mut ui_gpu = Gpu::new(&rs, [360, 1600], &project);
        ui_gpu.ctx.all_styles_mut(|s| s.animation_time = 0.0);
        let mut app = crate::app::App::with_tiles(
            &ui_gpu.ctx,
            TileCache::without_workers(std::env::temp_dir()),
        );
        app.project = project;
        app.sel = crate::timeline::Selection::Layer(0);
        app.map_rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(320., 240.));
        app.canvas_rect = app.map_rect;
        app.canvas_rect = app.map_rect;
        app.playhead = 1.5;
        let before = app.project.clone();
        let pixels = ui_gpu
            .render(|p, rect, _| {
                let mut root = egui::Ui::new(
                    p.ctx().clone(),
                    egui::Id::unique("marker-timing-controls"),
                    egui::UiBuilder::new().max_rect(rect),
                );
                egui::CentralPanel::default()
                    .show(&mut root, |ui| crate::inspector::show(ui, &mut app));
            })
            .unwrap();
        assert_eq!(app.project, before);
        image::save_buffer(
            std::env::temp_dir().join("omv_marker_timing_controls.png"),
            &pixels,
            360,
            1600,
            image::ColorType::Rgba8,
        )
        .unwrap();
    }

    #[test]
    #[ignore = "requires GPU"]
    fn footage_feather_ramps_at_outer_and_hole_edges_and_scales() {
        use crate::project::{Layer, Region, RegionFx};
        let mut project = Project::default();
        project.background.map = false;
        project.layers.clear();
        project.meta.clear();
        let mut r = Region::new(
            "Feather".into(),
            vec![[0.1, 0.1], [0.9, 0.1], [0.9, 0.9], [0.1, 0.9]],
        );
        r.footage = Some(crate::footage_region::Space::Screen);
        r.holes = vec![vec![[0.4, 0.4], [0.6, 0.4], [0.6, 0.6], [0.4, 0.6]]];
        r.fill = [255, 0, 0, 255];
        r.border_width = 0.0;
        r.effect = RegionFx::FadeIn;
        r.effect_dur = 0.1;
        r.footage_feather = 90.0;
        project.insert_layer(0, Layer::Region(r), Default::default());
        let rs = test_rs();
        let cache = TileCache::without_workers(std::env::temp_dir());
        let mut gpu = Gpu::new(&rs, [320, 240], &project);
        let (pixels, _) = render_frame(
            &mut gpu,
            &project,
            0.8,
            10,
            1,
            &cache,
            &AtomicBool::new(false),
        )
        .unwrap();
        let mut hidden = project.clone();
        hidden.meta_mut(0).hidden = true;
        let (background, _) = render_frame(
            &mut gpu,
            &hidden,
            0.8,
            10,
            1,
            &cache,
            &AtomicBool::new(false),
        )
        .unwrap();
        // 90 reference pixels become 20 at 240p. Both an outer edge and a hole edge soften inward.
        for (x, y, d) in [
            (34, 72, 2.5f32),
            (42, 72, 10.5),
            (62, 72, 30.5),
            (125, 120, 2.5),
            (117, 120, 10.5),
            (97, 120, 30.5),
        ] {
            let i = (y * 320 + x) * 4;
            let observed =
                (pixels[i] as f32 - background[i] as f32) / (255. - background[i] as f32);
            assert!(
                (observed - (d / 20.).min(1.)).abs() < 0.08,
                "({x},{y}) alpha {observed}"
            );
        }
        let hole = (120 * 320 + 160) * 4;
        assert_eq!(&pixels[hole..hole + 3], &background[hole..hole + 3]);
        image::save_buffer(
            std::env::temp_dir().join("omv_footage_feather.png"),
            &pixels,
            320,
            240,
            image::ColorType::Rgba8,
        )
        .unwrap();
        let mut large = Gpu::new(&rs, [640, 480], &project);
        let (scaled, _) = render_frame(
            &mut large,
            &project,
            0.8,
            10,
            1,
            &cache,
            &AtomicBool::new(false),
        )
        .unwrap();
        for (x, y) in [(42, 72), (117, 120), (62, 72)] {
            let a = (y * 320 + x) * 4;
            let b = ((y * 2) * 640 + x * 2) * 4;
            assert!((pixels[a] as i32 - scaled[b] as i32).abs() < 6);
        }
        // A solid photo follows the same ramp while the white border keeps full opacity.
        let mut png = std::io::Cursor::new(vec![]);
        image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            8,
            8,
            image::Rgba([0, 0, 255, 255]),
        ))
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
        if let Layer::Region(r) = &mut project.layers[0] {
            r.image = base64::Engine::encode(
                &base64::engine::general_purpose::STANDARD,
                png.into_inner(),
            ).into();
            r.fill = [0, 0, 0, 0];
            r.border = [255; 4];
            r.border_width = 18.0;
        }
        let (photo, _) = render_frame(
            &mut gpu,
            &project,
            0.8,
            10,
            1,
            &cache,
            &AtomicBool::new(false),
        )
        .unwrap();
        assert!(photo[(72 * 320 + 42) * 4 + 2] > background[(72 * 320 + 42) * 4 + 2] + 50);
        assert!(photo[(72 * 320 + 32) * 4] > 200, "border must stay crisp");
        if let Layer::Region(r) = &mut project.layers[0] {
            r.text = "LABEL".into();
            r.text_size = 64.0;
        }
        let (with_label, _) = render_frame(
            &mut gpu,
            &project,
            0.8,
            10,
            1,
            &cache,
            &AtomicBool::new(false),
        )
        .unwrap();
        if let Layer::Region(r) = &mut project.layers[0] {
            r.footage_feather = 0.0;
        }
        let (sharp, _) = render_frame(
            &mut gpu,
            &project,
            0.8,
            10,
            1,
            &cache,
            &AtomicBool::new(false),
        )
        .unwrap();
        let mut label_pixels = 0;
        for y in 90..150 {
            for x in 294..320 {
                let i = (y * 320 + x) * 4;
                assert_eq!(&with_label[i..i + 4], &sharp[i..i + 4]);
                if sharp[i] != background[i] {
                    label_pixels += 1;
                }
            }
        }
        assert!(label_pixels > 20);
        // Feather the visible photo/fill composite once; an opaque blue photo must not reveal red fill at the edge.
        for (photo_alpha, duration, fx) in [
            (255, 0.1, RegionFx::FadeIn),
            (128, 0.1, RegionFx::FadeIn),
            (255, 2.0, RegionFx::FadeIn),
            (128, 2.0, RegionFx::FadeIn),
            (128, 0.1, RegionFx::ImageBlock),
        ] {
            let mut png = std::io::Cursor::new(vec![]);
            image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
                8,
                8,
                image::Rgba([0, 0, 255, photo_alpha]),
            ))
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
            if let Layer::Region(r) = &mut project.layers[0] {
                r.image = base64::Engine::encode(
                    &base64::engine::general_purpose::STANDARD,
                    png.into_inner(),
                ).into();
                r.fill = [255, 0, 0, 180];
                r.border_width = 0.0;
                r.text.clear();
                r.footage_feather = 0.0;
                r.effect_dur = duration;
                r.effect = fx;
                r.controls.block_height = 0.0;
            }
            let (reference, _) = render_frame(
                &mut gpu,
                &project,
                0.8,
                10,
                1,
                &cache,
                &AtomicBool::new(false),
            )
            .unwrap();
            if let Layer::Region(r) = &mut project.layers[0] {
                r.footage_feather = 90.0;
            }
            let (composite, _) = render_frame(
                &mut gpu,
                &project,
                0.8,
                10,
                1,
                &cache,
                &AtomicBool::new(false),
            )
            .unwrap();
            for (x, y, k) in [(42, 72, 0.525f32), (62, 72, 1.0), (117, 120, 0.525)] {
                let i = (y * 320 + x) * 4;
                for channel in 0..3 {
                    let expected = background[i + channel] as f32
                        + (reference[i + channel] as f32 - background[i + channel] as f32) * k;
                    assert!(
                        (composite[i + channel] as f32 - expected).abs() < 5.0,
                        "photo alpha={photo_alpha}, channel={channel}, got {}, expected {expected}",
                        composite[i + channel]
                    );
                }
            }
        }
        let mut many = project.clone();
        let Layer::Region(template) = project.layers[0].clone() else {
            panic!()
        };
        many.layers.clear();
        many.meta.clear();
        for index in 0..10 {
            let mut r = template.clone();
            let left = 0.015 + index as f64 * 0.098;
            r.points = vec![
                [left, 0.1],
                [left + 0.08, 0.1],
                [left + 0.08, 0.9],
                [left, 0.9],
            ];
            r.holes.clear();
            r.effect = RegionFx::FadeIn;
            r.effect_dur = 0.1;
            r.footage_feather = 18.0;
            r.fill = [index * 20, 200 - index * 20, 0, 200];
            many.insert_layer(index as usize, Layer::Region(r), Default::default());
        }
        let (different, _) =
            render_frame(&mut gpu, &many, 0.8, 10, 1, &cache, &AtomicBool::new(false)).unwrap();
        let mut unfeathered = many.clone();
        for layer in &mut unfeathered.layers {
            if let Layer::Region(r) = layer {
                r.footage_feather = 0.0;
            }
        }
        let (original, _) = render_frame(
            &mut gpu,
            &unfeathered,
            0.8,
            10,
            1,
            &cache,
            &AtomicBool::new(false),
        )
        .unwrap();
        for index in 0..10 {
            let x = ((0.055 + index as f32 * 0.098) * 320.0) as usize;
            let i = (72 * 320 + x) * 4;
            for channel in 0..3 {
                assert!(
                    different[i + channel].abs_diff(original[i + channel]) <= 2,
                    "simultaneous region {index}, channel {channel}"
                );
            }
        }
        image::save_buffer(
            std::env::temp_dir().join("omv_feather_photo_composites.png"),
            &different,
            320,
            240,
            image::ColorType::Rgba8,
        )
        .unwrap();
        let mut inactive = project.clone();
        if let Layer::Region(r) = &mut inactive.layers[0] {
            r.image = "invalid photo".into();
            r.start = 2.0;
        }
        assert!(
            render_frame(
                &mut gpu,
                &inactive,
                0.8,
                10,
                1,
                &cache,
                &AtomicBool::new(false)
            )
            .is_ok(),
            "inactive photo must not block export"
        );
        if let Layer::Region(r) = &mut inactive.layers[0] {
            r.start = 0.0;
        }
        assert!(
            render_frame(
                &mut gpu,
                &inactive,
                0.8,
                10,
                1,
                &cache,
                &AtomicBool::new(false)
            )
            .err()
            .unwrap()
            .to_string()
            .contains("photo")
        );
        if let Layer::Region(r) = &mut project.layers[0] {
            r.footage_feather = f32::INFINITY;
        }
        assert!(
            render_frame(
                &mut gpu,
                &project,
                0.8,
                10,
                1,
                &cache,
                &AtomicBool::new(false)
            )
            .err()
            .unwrap()
            .to_string()
            .contains("feather")
        );
    }

    #[test]
    #[ignore = "requires GPU and FFmpeg"]
    fn footage_surface_clip_matches_video_coverage_without_added_border_and_freezes() {
        use crate::project::{Layer, LayerMeta, Region, RegionFx};
        use crate::tracking::{Binding, Sample};
        let (mut project, dir) = crate::motion_analysis::tests::footage_fixture();
        project.background.map = false;
        let path = match &project.layers[0] {
            Layer::Overlay { media, .. } => media.video.as_ref().unwrap().path.clone(),
            _ => unreachable!(),
        };
        assert!(
            Command::new(ffmpeg_path())
                .args([
                    "-v",
                    "error",
                    "-y",
                    "-f",
                    "lavfi",
                    "-protocol_whitelist", "file,pipe,fd", "-i",
                    "color=white:s=192x144:r=10:d=1",
                    "-c:v",
                    "ffv1"
                ])
                .arg(&path)
                .status()
                .unwrap()
                .success()
        );
        if let Layer::Overlay {
            media,
            rotation,
            opacity,
            anim,
            end,
            ..
        } = &mut project.layers[0]
        {
            media.screen = true;
            media.width = 0.55;
            media.height = 0.55;
            media.crop = [0.1, 0.05, 0.9, 0.95];
            media.fit = crate::media::Fit::Contain;
            media.warp.corners = [[0.05, 0.1], [0.9, 0.0], [1.0, 0.9], [0.0, 1.0]];
            *rotation = 17.0;
            *opacity = 1.0;
            *anim = crate::project::OverlayAnim::Fade;
            *end = 2.0;
        }
        project.tracking.tracks[0].corrections = vec![Sample::default()];
        project.tracking.tracks[0].intervals = vec![[0.0, 1.0]];
        let mut r = Region::new(
            "Clipped surface".into(),
            vec![[-1.0, -1.0], [2.0, -1.0], [2.0, 2.0], [-1.0, 2.0]],
        );
        r.footage = Some(crate::footage_region::Space::Track);
        r.fill = [255, 0, 0, 255];
        r.border = [255, 255, 255, 255];
        r.border_width = 15.0;
        r.effect = RegionFx::FadeIn;
        r.effect_dur = 0.1;
        let binding = Binding {
            owner: project.meta(0).id,
            track: project.tracking.tracks[0].id.clone(),
            ..Default::default()
        };
        project.insert_layer(
            1,
            Layer::Region(r),
            LayerMeta {
                attachment: Some(binding),
                ..Default::default()
            },
        );
        let base = project.clone();
        for (fit, map, globe) in [
            (crate::media::Fit::Contain, false, false),
            (crate::media::Fit::Cover, false, false),
            (crate::media::Fit::Stretch, false, false),
            (crate::media::Fit::Stretch, true, false),
            (crate::media::Fit::Stretch, true, true),
        ] {
            let mut project = base.clone();
            project.globe = globe;
            let cam = crate::project::Camera {
                center: [0.0, 0.0],
                zoom: 4.0,
                bearing: 0.0,
                pitch: 0.0,
            };
            project.stops = vec![crate::project::CameraStop {
                t: 0.0,
                hold: 0.0,
                ease: crate::project::Ease::Linear,
                cam,
                style: None,
                labels: None,
                dim: 0.0,
                transition: Default::default(),
                zoom_delay: 0.0,
                zoom_dur: None,
                camera_phase: None,
            }];
            if let Layer::Overlay {
                media,
                center,
                width_km,
                ..
            } = &mut project.layers[0]
            {
                media.fit = fit;
                media.screen = !map;
                *center = [0.0, 0.0];
                *width_km = 4000.0;
            }
            if let Layer::Region(r) = &mut project.layers[1] {
                r.points = vec![[-0.3, -0.3], [1.3, -0.3], [1.3, 1.3], [-0.3, 1.3]];
            }
            let rs = test_rs();
            let cache = TileCache::without_workers(std::env::temp_dir());
            let mut gpu = Gpu::new(&rs, [320, 240], &project);
            let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(320.0, 240.0));
            let view = crate::geo::View::new(&cam, [320.0, 240.0], globe);
            let mut baseline = project.clone();
            baseline.meta_mut(1).hidden = true;
            let (white, _) = render_frame(
                &mut gpu,
                &baseline,
                0.8,
                10,
                1,
                &cache,
                &AtomicBool::new(false),
            )
            .unwrap();
            let (clipped, _) = render_frame(
                &mut gpu,
                &project,
                0.8,
                10,
                1,
                &cache,
                &AtomicBool::new(false),
            )
            .unwrap();
            let is_red = |p: &[u8]| p[0] > 200 && p[1] < 80 && p[2] < 80;
            let mut exterior = 0;
            let mut missed = 0;
            let mut inside = 0;
            for (i, (a, b)) in clipped
                .as_chunks::<4>()
                .0
                .iter()
                .zip(white.as_chunks::<4>().0)
                .enumerate()
            {
                if i / 320 >= 200 {
                    continue;
                }
                let covered = b[0] > 245 && b[1] > 245 && b[2] > 245;
                if covered {
                    inside += 1;
                    if !is_red(a) {
                        missed += 1;
                    }
                } else if is_red(a) {
                    exterior += 1;
                }
            }
            assert!(
                inside > 1000,
                "surface case {fit:?} map={map} globe={globe}: {inside}"
            );
            assert!(
                exterior <= 2,
                "red pixels outside nominal video: {exterior}; map={map} globe={globe}"
            );
            assert!(
                missed <= 2,
                "added border or clip gap: {missed}; map={map} globe={globe}"
            );
            if !map && fit == crate::media::Fit::Contain {
                let mut styled = project.clone();
                let mut png = std::io::Cursor::new(vec![]);
                image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
                    16,
                    16,
                    image::Rgba([0, 80, 255, 255]),
                ))
                .write_to(&mut png, image::ImageFormat::Png)
                .unwrap();
                if let Layer::Region(r) = &mut styled.layers[1] {
                    r.points = vec![[0.2, 0.2], [0.4, 0.2], [0.4, 0.4], [0.2, 0.4]];
                    r.text = "AREA".into();
                    r.border_width = 3.0;
                    r.image = base64::Engine::encode(
                        &base64::engine::general_purpose::STANDARD,
                        png.into_inner(),
                    ).into();
                }
                let (a, _) = render_frame(
                    &mut gpu,
                    &styled,
                    0.8,
                    10,
                    1,
                    &cache,
                    &AtomicBool::new(false),
                )
                .unwrap();
                let mut uncut = styled.clone();
                if let Layer::Region(r) = &mut uncut.layers[1] {
                    r.clip_footage = false;
                }
                let (b, _) = render_frame(
                    &mut gpu,
                    &uncut,
                    0.8,
                    10,
                    1,
                    &cache,
                    &AtomicBool::new(false),
                )
                .unwrap();
                let error: u64 = a.iter().zip(&b).map(|(a, b)| a.abs_diff(*b) as u64).sum();
                assert!(
                    error < a.len() as u64,
                    "image/text attributes changed while clipping: {error}"
                );
                assert!(
                    a.as_chunks::<4>()
                        .0
                        .iter()
                        .filter(|p| p[2] > 200 && p[0] < 80)
                        .count()
                        > 30
                );
                if let Layer::Region(r) = &mut styled.layers[1] {
                    r.text.clear();
                }
                let (no_text, _) = render_frame(
                    &mut gpu,
                    &styled,
                    0.8,
                    10,
                    1,
                    &cache,
                    &AtomicBool::new(false),
                )
                .unwrap();
                assert!(
                    a.iter()
                        .zip(&no_text)
                        .map(|(a, b)| a.abs_diff(*b) as u64)
                        .sum::<u64>()
                        > 100,
                    "expected visible region label"
                );
            }
            let mut spill = project.clone();
            if let Layer::Region(r) = &mut spill.layers[1] {
                r.clip_footage = false;
            }
            let (unclipped, _) = render_frame(
                &mut gpu,
                &spill,
                0.8,
                10,
                1,
                &cache,
                &AtomicBool::new(false),
            )
            .unwrap();
            assert!(
                unclipped
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .filter(|p| is_red(*p))
                    .count()
                    > inside + 1000
            );
            assert!(crate::tracking::detach_text(
                &mut project,
                1,
                0.8,
                &view,
                rect
            ));
            project.remove_layer(0);
            let frozen: Project =
                serde_json::from_str(&serde_json::to_string(&project).unwrap()).unwrap();
            let (after, _) = render_frame(
                &mut gpu,
                &frozen,
                0.8,
                10,
                1,
                &cache,
                &AtomicBool::new(false),
            )
            .unwrap();
            let error: u64 = after
                .iter()
                .zip(&clipped)
                .map(|(a, b)| a.abs_diff(*b) as u64)
                .sum();
            assert!(
                error < after.len() as u64,
                "detach changed clipped appearance: {error}"
            );
            image::save_buffer(
                std::env::temp_dir().join(if map {
                    "omv_surface_clip_map.png"
                } else {
                    "omv_surface_clip_screen.png"
                }),
                &after,
                320,
                240,
                image::ColorType::Rgba8,
            )
            .unwrap();
            let mut invalid = frozen.clone();
            if let Layer::Region(r) = &mut invalid.layers[0] {
                r.footage_bounds = Some(vec![vec![[0.0, 0.0], [1.0, 1.0], [0.0, 1.0], [1.0, 0.0]]]);
            }
            assert!(
                render_frame(
                    &mut gpu,
                    &invalid,
                    0.8,
                    10,
                    1,
                    &cache,
                    &AtomicBool::new(false)
                )
                .unwrap_err()
                .to_string()
                .contains("surface clip")
            );
            render_frame(
                &mut gpu,
                &frozen,
                0.8,
                10,
                3,
                &cache,
                &AtomicBool::new(false),
            )
            .unwrap();
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    #[ignore = "requires GPU"]
    fn footage_region_controls_render_without_project_edits() {
        let (project, rect, _) = crate::footage_region::tests::fixture();
        let rs = test_rs();
        let mut gpu = Gpu::new(&rs, [360, 800], &project);
        let mut app =
            crate::app::App::with_tiles(&gpu.ctx, TileCache::without_workers(std::env::temp_dir()));
        app.project = project;
        app.map_rect = rect;
        app.canvas_rect = app.map_rect;
        app.canvas_rect = app.map_rect;
        app.playhead = 1.0;
        crate::footage_region::capture_key(&mut app.project, 1, 0.0);
        crate::footage_region::edit_vertex(
            &mut app.project,
            1,
            0,
            0,
            1.0,
            &crate::geo::View::new(
                &crate::project::Camera {
                    center: [0.0, 0.0],
                    zoom: 2.0,
                    bearing: 0.0,
                    pitch: 0.0,
                },
                [800.0, 600.0],
                false,
            ),
            rect,
            egui::pos2(320.0, 120.0),
            true,
        );
        crate::footage_region::set_frame_mode(&gpu.ctx, app.project.meta(1).id, true);
        let before = app.project.clone();
        let pixels = gpu
            .render(|p, rect, _| {
                let mut root = egui::Ui::new(
                    p.ctx().clone(),
                    egui::Id::unique("footage-region-controls"),
                    egui::UiBuilder::new().max_rect(rect),
                );
                egui::CentralPanel::default().show(&mut root, |ui| {
                    crate::footage_region::video_controls(ui, &mut app, 0);
                    crate::footage_region::geometry_controls(ui, &mut app, 1);
                });
            })
            .unwrap();
        assert_eq!(app.project, before);
        image::save_buffer(
            std::env::temp_dir().join("omv_footage_region_controls.png"),
            &pixels,
            360,
            800,
            image::ColorType::Rgba8,
        )
        .unwrap();
        gpu.ctx.all_styles_mut(|style| style.animation_time = 0.0);
        let binding = app.project.meta(1).attachment.unwrap();
        app.begin_footage_line(binding);
        app.footage_draw.as_mut().unwrap().points = vec![[0.2, 0.2], [0.4, 0.2]];
        let before = app.project.clone();
        let _ = gpu
            .render(|p, _, _| crate::footage_region::drawing_window(p.ctx(), &mut app))
            .unwrap();
        let pixels = gpu
            .render(|p, _, _| crate::footage_region::drawing_window(p.ctx(), &mut app))
            .unwrap();
        assert_eq!(app.project, before);
        assert_eq!(app.footage_draw.as_ref().unwrap().points.len(), 2);
        assert!(
            pixels
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|p| p[0] > 30 || p[1] > 30 || p[2] > 30)
                .count()
                > 500,
            "drawing window must be visible"
        );
        image::save_buffer(
            std::env::temp_dir().join("omv_footage_line_drawing_controls.png"),
            &pixels,
            360,
            800,
            image::ColorType::Rgba8,
        )
        .unwrap();
    }

    #[test]
    #[ignore = "requires GPU"]
    fn motion_analysis_controls_render_without_editing_project() {
        use crate::project::Layer;
        let mut owner = Layer::new_overlay(
            [0.0, 0.0],
            String::new(),
            0.75,
            "Generated footage".into(),
            10.0,
        );
        let asset = crate::tracking::AssetId::new();
        if let Layer::Overlay { media, .. } = &mut owner {
            media.video = Some(crate::video::VideoClip {
                path: "generated.mkv".into(),
                duration: 1.0,
                asset_id: asset.clone(),
                ..Default::default()
            });
        }
        let mut project = Project {
            layers: vec![owner],
            ..Default::default()
        };
        project.ensure_ids();
        project
            .tracking
            .insert(crate::tracking::Track {
                asset,
                name: "Footage anchor".into(),
                corrections: vec![crate::tracking::Sample::default()],
                ..Default::default()
            })
            .unwrap();
        let rs = test_rs();
        let mut gpu = Gpu::new(&rs, [360, 850], &project);
        let mut app =
            crate::app::App::with_tiles(&gpu.ctx, TileCache::without_workers(std::env::temp_dir()));
        app.project = project;
        for invalid in [false, true] {
            if invalid {
                app.project.tracking.tracks[0].analysis_settings =
                    Some(crate::motion_analysis::Settings {
                        start: 0.7,
                        end: 0.3,
                        fps: 0,
                        ..Default::default()
                    });
            }
            let before = app.project.clone();
            let pixels = gpu
                .render(|p, rect, _| {
                    let mut root = egui::Ui::new(
                        p.ctx().clone(),
                        egui::Id::unique("analysis-inspector-smoke"),
                        egui::UiBuilder::new().max_rect(rect),
                    );
                    egui::CentralPanel::default().show(&mut root, |ui| {
                        crate::motion_analysis::inspector(ui, &mut app, 0)
                    });
                })
                .unwrap();
            assert_eq!(app.project, before);
            if !invalid {
                image::save_buffer(
                    std::env::temp_dir().join("omv_motion_controls.png"),
                    &pixels,
                    360,
                    850,
                    image::ColorType::Rgba8,
                )
                .unwrap();
            }
        }
    }

    #[test]
    #[ignore = "requires GPU and FFmpeg"]
    fn tracked_text_matches_baked_export_frame() {
        use crate::project::Layer;
        use crate::tracking::{AssetId, Binding, Pose, Sample, Track};
        let dir = std::env::temp_dir().join(format!("omv-follow-export-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let source = dir.join("source.mkv");
        assert!(
            Command::new(ffmpeg_path())
                .args([
                    "-v",
                    "error",
                    "-y",
                    "-f",
                    "lavfi",
                    "-protocol_whitelist", "file,pipe,fd", "-i",
                    "color=black:s=160x80:r=5:d=5",
                    "-c:v",
                    "ffv1"
                ])
                .arg(&source)
                .status()
                .unwrap()
                .success()
        );
        let asset = AssetId::new();
        let mut owner = Layer::new_overlay([0.0, 0.0], String::new(), 0.5, "Source".into(), 10.0);
        if let Layer::Overlay { media, opacity, .. } = &mut owner {
            media.screen = true;
            media.width = 0.8;
            media.height = 0.8;
            *opacity = 1.0;
            media.video = Some(crate::video::VideoClip {
                path: source,
                asset_id: asset.clone(),
                duration: 5.0,
                ..Default::default()
            });
        }
        let text = Layer::new_text_fx(&crate::project::TEXT_FX[0], [0.3, 0.4]);
        let mut project = Project {
            layers: vec![owner, text],
            ..Default::default()
        };
        project.background.map = false;
        project.ensure_ids();
        let track = project
            .tracking
            .insert(Track {
                asset,
                corrections: vec![
                    Sample {
                        time: 2.0,
                        pose: Pose {
                            center: [0.2, 0.7],
                            ..Default::default()
                        },
                        ..Default::default()
                    },
                    Sample {
                        time: 4.0,
                        pose: Pose {
                            center: [0.4, 0.7],
                            scale: 2.0,
                            rotation: 90.0,
                        },
                        ..Default::default()
                    },
                ],
                intervals: vec![[0.0, 5.0]],
                ..Default::default()
            })
            .unwrap();
        let owner = project.meta(0).id;
        // For a .8 frame-width source at aspect 2:1: center=(.26,.66), width/frame-height=1.6.
        project.meta_mut(1).attachment = Some(Binding {
            owner,
            track,
            reference: Some(Pose {
                center: [0.26, 0.66],
                scale: 1.6,
                rotation: 0.0,
            }),
            ..Default::default()
        });
        let mut expected = project.clone();
        expected.meta_mut(1).attachment = None;
        if let Layer::TextFx {
            pos,
            size,
            rotation,
            ..
        } = &mut expected.layers[1]
        {
            *pos = [0.46, 0.4];
            *size = 240.0;
            *rotation = 90.0;
        }
        let rs = test_rs();
        let cache = TileCache::without_workers(std::env::temp_dir());
        let mut gpu = Gpu::new(&rs, [320, 160], &project);
        let (actual, _) = render_frame(
            &mut gpu,
            &project,
            4.0,
            24,
            1,
            &cache,
            &AtomicBool::new(false),
        )
        .unwrap();
        let (baked, _) = render_frame(
            &mut gpu,
            &expected,
            4.0,
            24,
            1,
            &cache,
            &AtomicBool::new(false),
        )
        .unwrap();
        let error: u64 = actual
            .iter()
            .zip(&baked)
            .map(|(a, b)| a.abs_diff(*b) as u64)
            .sum();
        assert!(
            actual
                .as_chunks::<4>()
                .0
                .iter()
                .any(|pixel| pixel[0] > 100 && pixel[1] > 100),
            "expected visible text"
        );
        // The finite-difference source tangent yields size239.997 vs exact240; font rasterization
        // quantizes tiny size changes. Require <0.15 average channel error and matching ink bounds.
        assert!(
            error * 100 < actual.len() as u64 * 15,
            "tracked vs known baked frame error: {error}"
        );
        let bounds = |pixels: &[u8]| {
            let mut b = [320usize, 160, 0, 0];
            for (i, p) in pixels.as_chunks::<4>().0.iter().enumerate() {
                if p[0] > 100 && p[1] > 100 {
                    b[0] = b[0].min(i % 320);
                    b[1] = b[1].min(i / 320);
                    b[2] = b[2].max(i % 320);
                    b[3] = b[3].max(i / 320);
                }
            }
            b
        };
        assert!(
            bounds(&actual)
                .into_iter()
                .zip(bounds(&baked))
                .all(|(a, b)| a.abs_diff(b) <= 1)
        );
        image::save_buffer(
            std::env::temp_dir().join("omv_tracked_text.png"),
            &actual,
            320,
            160,
            image::ColorType::Rgba8,
        )
        .unwrap();
        let mut estimated = project.clone();
        let Layer::Overlay { media, .. } = &mut estimated.layers[0] else {
            panic!()
        };
        let video = media.video.as_mut().unwrap();
        let source_path = video.path.clone();
        let fingerprint =
            crate::media_source::Fingerprint::read(&video.path, &AtomicBool::new(false)).unwrap();
        video.fingerprint = Some(fingerprint.clone());
        video.verification = None;
        estimated.tracking.tracks[0].samples = estimated.tracking.tracks[0].corrections.clone();
        estimated.tracking.tracks[0].corrections.clear();
        estimated.tracking.tracks[0].analysis_fingerprint = Some(fingerprint);
        let mut loaded: Project =
            serde_json::from_str(&serde_json::to_string(&estimated).unwrap()).unwrap();
        assert!(
            render_frame(
                &mut gpu,
                &loaded,
                4.0,
                24,
                1,
                &cache,
                &AtomicBool::new(false)
            )
            .is_err()
        );
        loaded.duration = 5.0;
        loaded.export = es_mp4(160, 4);
        run(
            &loaded,
            &dir.join("verified.mp4"),
            &rs,
            &cache,
            &AtomicU32::new(0),
            &AtomicBool::new(false),
        )
        .unwrap();
        assert!(
            crate::media_source::ensure_estimates_current(&loaded).is_err(),
            "export must not persist runtime proofs into its input"
        );
        crate::media_source::verify_estimated_sources(&mut loaded, &AtomicBool::new(false))
            .unwrap();
        let (verified, _) = render_frame(
            &mut gpu,
            &loaded,
            4.0,
            24,
            1,
            &cache,
            &AtomicBool::new(false),
        )
        .unwrap();
        let error: u64 = verified
            .iter()
            .zip(&baked)
            .map(|(a, b)| a.abs_diff(*b) as u64)
            .sum();
        assert!(error * 100 < verified.len() as u64 * 15);
        std::fs::OpenOptions::new()
            .append(true)
            .open(source_path)
            .unwrap()
            .write_all(b"changed")
            .unwrap();
        assert!(
            render_frame(
                &mut gpu,
                &loaded,
                4.0,
                24,
                1,
                &cache,
                &AtomicBool::new(false)
            )
            .is_err(),
            "changed footage must not silently drop exported followers"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    #[ignore = "requires GPU and FFmpeg"]
    fn video_layer_exports_the_correct_timestamp_frames() {
        let dir = std::env::temp_dir().join(format!("omv-video-export-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let source = dir.join("source.mkv");
        let output = dir.join("output.webm");
        assert!(
            Command::new(ffmpeg_path())
                .args([
                    "-v",
                    "error",
                    "-y",
                    "-f",
                    "lavfi",
                    "-protocol_whitelist", "file,pipe,fd", "-i",
                    "color=red:s=160x100:r=10:d=1",
                    "-f",
                    "lavfi",
                    "-protocol_whitelist", "file,pipe,fd", "-i",
                    "color=blue:s=160x100:r=10:d=1",
                    "-f",
                    "lavfi",
                    "-protocol_whitelist", "file,pipe,fd", "-i",
                    "sine=frequency=440:duration=2",
                    "-filter_complex",
                    "[0:v][1:v]concat=n=2:v=1:a=0[v]",
                    "-map",
                    "[v]",
                    "-map",
                    "2:a",
                    "-c:a",
                    "pcm_s16le",
                    "-c:v",
                    "ffv1"
                ])
                .arg(&source)
                .status()
                .unwrap()
                .success()
        );
        let mut layer = crate::project::Layer::new_overlay(
            [0.0, 0.0],
            String::new(),
            0.625,
            "Video".into(),
            10.0,
        );
        if let crate::project::Layer::Overlay {
            media,
            opacity,
            end,
            ..
        } = &mut layer
        {
            *opacity = 1.0;
            *end = 2.0;
            media.screen = true;
            media.width = 1.0;
            media.height = 1.0;
            media.video = Some(crate::video::VideoClip {
                path: source,
                duration: 2.0,
                has_audio: true,
                muted: false,
                ..Default::default()
            });
        }
        let mut project = Project {
            duration: 2.0,
            layers: vec![layer],
            export: ExportSettings {
                format: Format::WebM,
                ..es_mp4(720, 24)
            },
            ..Default::default()
        };
        project.background.map = false;
        let cache = TileCache::without_workers(std::env::temp_dir());
        let rs = test_rs();
        run(
            &project,
            &output,
            &rs,
            &cache,
            &AtomicU32::new(0),
            &AtomicBool::new(false),
        )
        .unwrap();
        for (time, red) in [(0.5, true), (1.25, false), (0.5, true)] {
            let image =
                crate::video::decode_frame(&output, time, 80, &AtomicBool::new(false)).unwrap();
            let pixel = image.get_pixel(image.width() / 2, image.height() / 2);
            assert_eq!(pixel[0] > pixel[2], red, "{time}: {pixel:?}");
        }
        assert!(
            Command::new(ffmpeg_path())
                .args(["-v", "error", "-protocol_whitelist", "file,pipe,fd", "-i"])
                .arg(&output)
                .args(["-map", "0:a:0", "-f", "null", "-"])
                .status()
                .unwrap()
                .success(),
            "video audio missing from export"
        );
        let mut cut = project.clone();
        let crate::project::Layer::Overlay { media, .. } = &mut cut.layers[0] else {
            unreachable!()
        };
        media.video.as_mut().unwrap().volume = 0.25;
        assert!(crate::timeline::split_layer(&mut cut, 0, 0.75));
        let mut gpu = Gpu::new(&rs, [320, 180], &cut);
        for time in [0.74, 0.75, 0.76] {
            let (pixels, _) =
                render_frame(&mut gpu, &cut, time, 24, 1, &cache, &AtomicBool::new(false)).unwrap();
            let pixel = &pixels[(90 * 320 + 160) * 4..][..4];
            assert!(pixel[0] > 200 && pixel[2] < 30, "cut {time}: {pixel:?}");
        }
        let cancel = AtomicBool::new(false);
        let quieter = dir.join("quieter.webm");
        run(&cut, &quieter, &rs, &cache, &AtomicU32::new(0), &cancel).unwrap();
        let (full, _) = crate::audio::decode_audition(&output, &cancel).unwrap();
        let (quiet, _) = crate::audio::decode_audition(&quieter, &cancel).unwrap();
        for (start, end) in [(0.2, 0.6), (1.2, 1.7)] {
            let range = 2 * crate::audio::sample_index(start)..2 * crate::audio::sample_index(end);
            let rms = |samples: &[f32]| {
                (samples.iter().map(|sample| sample * sample).sum::<f32>() / samples.len() as f32)
                    .sqrt()
            };
            let reference = rms(&full[range.clone()]);
            let ratio = rms(&quiet[range]) / reference;
            assert!(
                reference > 0.02 && (ratio - 0.25).abs() < 0.025,
                "audio gain ratio {ratio}"
            );
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    #[ignore = "requires GPU"]
    fn media_fit_and_fill_render_source_without_stretching() {
        use base64::Engine as _;
        let image = image::RgbaImage::from_fn(400, 100, |x, _| {
            image::Rgba(if x < 100 {
                [255, 0, 0, 255]
            } else if x < 300 {
                [0, 255, 0, 255]
            } else {
                [0, 0, 255, 255]
            })
        });
        let mut bytes = std::io::Cursor::new(vec![]);
        image.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
        let mut layer = crate::project::Layer::new_overlay(
            [0.0, 0.0],
            base64::engine::general_purpose::STANDARD.encode(bytes.into_inner()),
            0.25,
            "Fit".into(),
            10.0,
        );
        if let crate::project::Layer::Overlay { media, opacity, .. } = &mut layer {
            media.screen = true;
            media.width = 1.0;
            media.height = 1.0;
            *opacity = 1.0;
        }
        let mut project = Project {
            layers: vec![layer],
            ..Default::default()
        };
        project.background.map = false;
        project.background.color = [0, 0, 0, 255];
        let rs = test_rs();
        let mut gpu = Gpu::new(&rs, [320, 180], &project);
        let cache = TileCache::without_workers(std::env::temp_dir());
        for fit in [
            crate::media::Fit::Contain,
            crate::media::Fit::Cover,
            crate::media::Fit::Stretch,
        ] {
            if let crate::project::Layer::Overlay { media, .. } = &mut project.layers[0] {
                media.fit = fit;
            }
            let (pixels, _) = render_frame(
                &mut gpu,
                &project,
                1.0,
                24,
                1,
                &cache,
                &AtomicBool::new(false),
            )
            .unwrap();
            let at = |x: usize, y: usize| &pixels[(y * 320 + x) * 4..][..4];
            assert!(at(160, 90)[1] > 240);
            match fit {
                crate::media::Fit::Contain => assert!(at(160, 10)[1] < 10),
                crate::media::Fit::Cover => {
                    assert!(at(160, 10)[1] > 240);
                    assert!(at(5, 90)[1] > 240);
                }
                crate::media::Fit::Stretch => assert!(at(5, 90)[0] > 240),
            }
        }
    }

    #[test]
    #[ignore = "requires GPU"]
    fn perspective_warp_texture_matches_known_source_points() {
        use base64::Engine as _;
        let image = image::RgbaImage::from_fn(128, 128, |x, y| {
            image::Rgba([(x * 2) as u8, (y * 2) as u8, 50, 255])
        });
        let mut bytes = std::io::Cursor::new(vec![]);
        image.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
        let mut layer = crate::project::Layer::new_overlay(
            [0.0, 0.0],
            base64::engine::general_purpose::STANDARD.encode(bytes.into_inner()),
            1.0,
            "Perspective".into(),
            10.0,
        );
        if let crate::project::Layer::Overlay { media, opacity, .. } = &mut layer {
            media.screen = true;
            media.width = 0.8;
            media.height = 0.8;
            media.fit = crate::media::Fit::Cover;
            media.warp.corners = [[0.15, 0.1], [0.85, 0.05], [1.0, 0.95], [0.0, 0.8]];
            *opacity = 1.0;
        }
        let mut project = Project {
            layers: vec![layer],
            ..Default::default()
        };
        project.background.map = false;
        let rs = test_rs();
        let mut gpu = Gpu::new(&rs, [320, 180], &project);
        let cache = TileCache::without_workers(std::env::temp_dir());
        let (pixels, _) = render_frame(
            &mut gpu,
            &project,
            1.0,
            24,
            1,
            &cache,
            &AtomicBool::new(false),
        )
        .unwrap();
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(320.0, 180.0));
        let view = crate::geo::View::new(
            &crate::project::Camera {
                center: [0.0, 0.0],
                zoom: 2.0,
                bearing: 0.0,
                pitch: 0.0,
            },
            [320.0, 180.0],
            false,
        );
        for uv in [[0.2, 0.3], [0.5, 0.5], [0.8, 0.7]] {
            let point = scene::media_point(&view, rect, &project.layers[0], uv).unwrap();
            let x = point.x.round() as usize;
            let y = point.y.round() as usize;
            let actual = &pixels[(y * 320 + x) * 4..][..4];
            assert!(
                actual[0].abs_diff((uv[0] * 256.0) as u8) < 6
                    && actual[1].abs_diff((uv[1] * 256.0) as u8) < 6,
                "{uv:?}: {actual:?}"
            );
        }
        image::save_buffer(
            std::env::temp_dir().join("omv_perspective_warp.png"),
            &pixels,
            320,
            180,
            image::ColorType::Rgba8,
        )
        .unwrap();
    }

    fn es_mp4(short_side: u32, fps: u32) -> ExportSettings {
        ExportSettings {
            aspect: Aspect::Landscape,
            short_side,
            fps,
            gif_fps: None,
            format: Format::Mp4,
        }
    }
    fn es_gif() -> ExportSettings {
        ExportSettings {
            format: Format::Gif,
            ..es_mp4(1080, 60)
        }
    }

    #[test]
    fn webm_uses_vp9_and_opus() {
        let format: Format = serde_json::from_str("\"WebM\"").unwrap();
        let settings = ExportSettings {
            format,
            ..es_mp4(720, 24)
        };
        let clip: AudioClip = serde_json::from_value(
            serde_json::json!({"path":"a.wav","start":0,"volume":1,"length":2}),
        )
        .unwrap();
        let args = ffmpeg_args(&settings, Path::new("out.webm"), &[clip], 2.0).join(" ");
        assert!(args.contains("-c:v libvpx-vp9"), "{args}");
        assert!(args.contains("-c:a libopus"), "{args}");
        assert!(!args.contains("-c:a aac") && !args.contains("h264_"));
    }

    #[test]
    fn webm_preserves_frame_size_and_rate() {
        let format: Format = serde_json::from_str("\"WebM\"").unwrap();
        let settings = ExportSettings {
            format,
            ..es_mp4(1440, 60)
        };
        let args = ffmpeg_args(&settings, Path::new("out.webm"), &[], 2.0).join(" ");
        assert!(args.contains("-s 2560x1440 -r 60 -protocol_whitelist file,pipe,fd -i -"), "{args}");
    }

    #[test]
    fn retimed_audio_uses_source_trim_then_tempo() {
        let clip: AudioClip = serde_json::from_value(serde_json::json!({"path":"a.wav","start":1,"volume":1,"length":10,"trim":2,"used":6,"speed":4})).unwrap();
        let args = ffmpeg_args(&es_mp4(720, 30), Path::new("out.mp4"), &[clip], 5.0).join(" ");
        assert!(args.contains("atrim=start_sample=96000:end_sample=384000,asetpts=PTS-STARTPTS,atempo=2.000000,atempo=2.000000"), "{args}");
    }

    #[test]
    fn pad_rows() {
        assert_eq!(padded_row(1920), 7680);
        assert_eq!(padded_row(1080), 4352);
        assert_eq!(padded_row(3840), 15360);
    }
    #[test]
    fn unpad_strips() {
        let (w, h) = (1080, 2);
        let buf = vec![7u8; (padded_row(w) * h) as usize];
        assert_eq!(unpad(&buf, w, h).len(), (w * 4 * h) as usize);
    }
    #[test]
    fn mp4_args() {
        let a = ffmpeg_args(&es_mp4(2160, 60), Path::new("o.mp4"), &[], 0.0).join(" ");
        assert!(a.contains("-f rawvideo -pix_fmt rgba -s 3840x2160 -r 60 -protocol_whitelist file,pipe,fd -i -"));
        assert!(a.contains("-pix_fmt yuv420p") && a.contains("-b:v 40M"));
        #[cfg(target_os = "macos")]
        assert!(a.contains("h264_videotoolbox"));
        #[cfg(windows)]
        assert!(a.contains("h264_mf"));
        #[cfg(target_os = "linux")]
        assert!(a.contains("-c:v libx264"));
    }
    #[test]
    fn mp4_mixes_audio_clips() {
        let c = |path: &str, start, volume| AudioClip {
            asset_ref: None,
            speed: 1.0,
            path: path.into(),
            start,
            volume,
            length: 10.0,
            name: String::new(),
            trim: 0.0,
            used: 0.0,
            fade_in: 0.0,
            fade_out: 0.0,
            track: 0,
        };
        let clips = [
            c("a.mp3", 0.0, 1.0),
            c("b.wav", 2.5, 0.5),
            c("late.m4a", 20.0, 1.0),
        ];
        let a = ffmpeg_args(&es_mp4(1080, 30), Path::new("o.mp4"), &clips, 12.0).join(" ");
        assert!(a.contains("-i - -protocol_whitelist file,pipe,fd -i a.mp3 -protocol_whitelist file,pipe,fd -i b.wav -filter_complex"), "{a}");
        assert!(a.contains("[2:a]aresample=48000,aformat=sample_fmts=flt:channel_layouts=stereo,atrim=start_sample=0:end_sample=480000,asetpts=PTS-STARTPTS,adelay=120000S:all=1,volume=0.500000[a1]") && a.contains("amix=inputs=2"), "{a}");
        let mut faded = clips[0].clone();
        (faded.trim, faded.used, faded.fade_in, faded.fade_out) = (2.0, 5.0, 1.0, 1.5);
        let a = ffmpeg_args(&es_mp4(1080, 30), Path::new("o.mp4"), &[faded], 12.0).join(" ");
        assert!(
            a.contains("atrim=start_sample=96000:end_sample=336000")
                && a.contains("afade=t=in:ss=0:ns=48000")
                && a.contains("afade=t=out:ss=168000:ns=72000"),
            "{a}"
        );
        assert!(
            !a.contains("late.m4a")
                && a.contains("-map 0:v -map [aout]")
                && a.contains("-t 12.000"),
            "{a}"
        );
        assert!(
            !ffmpeg_args(&es_gif(), Path::new("o.gif"), &clips, 12.0)
                .join(" ")
                .contains("a.mp3"),
            "GIF stays silent"
        );
    }

    /// Length of an audio file from ffmpeg's banner.
    #[test]
    fn parses_ffmpeg_duration() {
        assert_eq!(
            parse_duration(
                "  Duration: 00:01:23.45, start: 0.0, bitrate: 128 kb/s\n  Stream #0:0: Audio: mp3"
            ),
            Some(83.45)
        );
        assert_eq!(parse_duration("  Duration: N/A, bitrate: N/A"), None);
    }

    #[test]
    fn gif_args() {
        let a = ffmpeg_args(&es_gif(), Path::new("o.gif"), &[], 0.0).join(" ");
        assert!(a.contains("palettegen") && a.contains("paletteuse"));
    }
    #[test]
    fn ffmpeg_candidate_layouts() {
        #[cfg(target_os = "linux")]
        assert_eq!(
            ffmpeg_candidates(Path::new("/usr/bin/openmapvideo")),
            [PathBuf::from("/usr/bin/ffmpeg")]
        );
        let b = ffmpeg_candidates(Path::new("/A.app/Contents/MacOS/omv"));
        let encoder = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };
        assert_eq!(b[0], Path::new("/A.app/Contents/MacOS").join(encoder));
        #[cfg(target_os = "macos")]
        assert_eq!(b[1], Path::new("/A.app/Contents/MacOS/../Resources/ffmpeg"));
        #[cfg(not(target_os = "macos"))]
        assert_eq!(b.len(), 1);
        assert_eq!(ffmpeg_candidates(Path::new("/x/omv")).len(), b.len());
    }
    #[test]
    fn missing_ffmpeg_errors() {
        let error = spawn_ffmpeg("ffmpeg-does-not-exist", &[]).unwrap_err();
        assert!(error.to_string().contains("Restore the bundled encoder"));
    }
    #[test]
    fn encoder_diagnostics_keep_the_last_lines_with_invalid_utf8() {
        let mut log = vec![b'a'; 80_000];
        log.extend_from_slice(b"\nold line\nline 1\nline 2\nline 3\nline 4\nfinal \xff error\n");
        assert_eq!(
            encoder_error_tail(&mut log.as_slice()),
            "line 1\nline 2\nline 3\nline 4\nfinal � error"
        );
        assert_eq!(encoder_error_tail(&mut &[b'a'; 32_768][..]).len(), 16_384);
    }

    #[test]
    fn gif_caps_fps_at_30() {
        let a = ffmpeg_args(&es_gif(), Path::new("o.gif"), &[], 0.0).join(" ");
        assert!(a.contains("-s 1280x720 -r 30 "));
    }
    #[test]
    fn mp4_bitrates() {
        for (s, b) in [(720, "12M"), (1080, "12M"), (1440, "24M")] {
            assert!(
                ffmpeg_args(&es_mp4(s, 30), Path::new("o.mp4"), &[], 0.0)
                    .join(" ")
                    .contains(&format!("-b:v {b}"))
            );
        }
    }
    #[test]
    fn unpad_keeps_row_order() {
        let w = 3;
        let row = padded_row(w) as usize;
        let mut buf = vec![0u8; row * 2];
        buf[row] = 9;
        let px = unpad(&buf, w, 2);
        assert_eq!(px[(w * 4) as usize], 9);
    }
    #[test]
    fn frame_count_rounds_up() {
        let mut p = Project {
            duration: 3.0,
            ..Default::default()
        };
        assert_eq!(frame_count(&p), 90);
        p.duration = 2.1;
        assert_eq!(frame_count(&p), 63);
        p.export.format = Format::Gif;
        p.export.fps = 60;
        assert_eq!(frame_count(&p), 63);
        p.duration = 120.0;
        assert_eq!(frame_count(&p), 900);
    }
    #[test]
    fn blur_sub_times() {
        assert_eq!(blur_times(1.0, 30, 1), vec![1.0]);
        let v = blur_times(1.0, 30, 4);
        assert_eq!(v.len(), 4);
        assert!(
            (v[0] - (1.0 - 0.25 / 30.0)).abs() < 1e-6 && (v[3] - (1.0 + 0.25 / 30.0)).abs() < 1e-6
        );
    }

    #[test]
    #[ignore = "requires FFmpeg VP9/Opus encoders"]
    fn encodes_webm_with_audio_and_exact_frame_count() {
        let dir = std::env::temp_dir().join(format!("omv-webm-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let tone = dir.join("tone.wav");
        let output = dir.join("test.webm");
        assert!(
            Command::new(ffmpeg_path())
                .args([
                    "-v",
                    "error",
                    "-y",
                    "-f",
                    "lavfi",
                    "-protocol_whitelist", "file,pipe,fd", "-i",
                    "sine=frequency=440:duration=2"
                ])
                .arg(&tone)
                .status()
                .unwrap()
                .success()
        );
        let clip: AudioClip = serde_json::from_value(
            serde_json::json!({"path":tone,"start":0,"volume":1,"length":2}),
        )
        .unwrap();
        let settings = ExportSettings {
            format: Format::WebM,
            ..es_mp4(720, 24)
        };
        let mut child = spawn_ffmpeg(
            ffmpeg_path(),
            &ffmpeg_args(&settings, &output, &[clip], 2.0),
        )
        .unwrap();
        let frame = vec![80u8; 1280 * 720 * 4];
        {
            let mut input = child.stdin.take().unwrap();
            for _ in 0..48 {
                input.write_all(&frame).unwrap();
            }
        }
        let result = child.wait_with_output().unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let decoded = Command::new(ffmpeg_path())
            .args(["-hide_banner", "-protocol_whitelist", "file,pipe,fd", "-i"])
            .arg(&output)
            .args(["-map", "0:v", "-f", "null", "-"])
            .output()
            .unwrap();
        let info = String::from_utf8_lossy(&decoded.stderr);
        assert!(decoded.status.success(), "{info}");
        assert!(
            info.contains("Video: vp9")
                && info.contains("Audio: opus")
                && info.contains("1280x720")
                && info.contains("24 fps"),
            "{info}"
        );
        let count = info
            .rsplit("frame=")
            .next()
            .unwrap()
            .split_whitespace()
            .next()
            .unwrap();
        assert_eq!(count, "48");
        std::fs::remove_dir_all(dir).unwrap();
    }

    // ---- GPU (+ ffmpeg) checks: `cargo test -- --ignored export`
    use eframe::egui::mutex::RwLock;

    fn test_rs() -> egui_wgpu::RenderState {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter =
            pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
                .expect("no GPU adapter");
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
                .expect("device");
        let renderer = Arc::new(RwLock::new(egui_wgpu::Renderer::new(
            &device,
            FORMAT,
            egui_wgpu::RendererOptions::default(),
        )));
        egui_wgpu::RenderState {
            available_adapters: vec![adapter.clone()],
            adapter,
            instance,
            device,
            queue,
            target_format: FORMAT,
            renderer,
        }
    }
    #[test]
    #[ignore = "requires a GPU adapter"]
    fn model_layer_shared_render_roundtrip_instances_and_errors() {
        use crate::project::Layer;
        let rs = test_rs();
        let tiles = TileCache::without_workers(std::env::temp_dir());
        let mut first = crate::model3d::fixture();
        first.anchor = [-0.002, 0.];
        let mut second = first.clone();
        second.anchor = [0.002, 0.];
        second.rotation = [0., 30., 0.];
        let mut project = Project {
            layers: vec![Layer::Model(first), Layer::Model(second)],
            ..Default::default()
        };
        project.background.map = false;
        project.stops = vec![crate::project::CameraStop {
            t: 0.,
            hold: 0.,
            ease: crate::project::Ease::Linear,
            cam: crate::project::Camera {
                center: [0., 0.],
                zoom: 16.,
                pitch: 45.,
                bearing: 0.,
            },
            style: None,
            labels: None,
            dim: 0.,
            transition: Default::default(),
            zoom_delay: 0.,
            zoom_dur: None,
            camera_phase: None,
        }];
        project.ensure_ids();
        let mut gpu = Gpu::new(&rs, [640, 480], &project);
        let cancel = AtomicBool::new(false);
        let mut empty = project.clone();
        empty.layers.clear();
        empty.meta.clear();
        let (background, _) = render_frame(&mut gpu, &empty, 1., 30, 1, &tiles, &cancel).unwrap();
        let mut left = project.clone();
        left.layers.truncate(1);
        left.meta.truncate(1);
        let (a, _) = render_frame(&mut gpu, &left, 1., 30, 1, &tiles, &cancel).unwrap();
        let mut right = project.clone();
        right.layers.remove(0);
        right.meta.remove(0);
        let (b, _) = render_frame(&mut gpu, &right, 1., 30, 1, &tiles, &cancel).unwrap();
        let (both, _) = render_frame(&mut gpu, &project, 1., 30, 1, &tiles, &cancel).unwrap();
        assert!(
            a.as_chunks::<4>()
                .0
                .iter()
                .zip(background.as_chunks::<4>().0.iter())
                .filter(|(a, b)| a != b)
                .count()
                > 100
        );
        assert!(
            b.as_chunks::<4>()
                .0
                .iter()
                .zip(background.as_chunks::<4>().0.iter())
                .filter(|(a, b)| a != b)
                .count()
                > 100
        );
        for (((actual, a), b), bg) in both
            .as_chunks::<4>()
            .0
            .iter()
            .zip(a.as_chunks::<4>().0.iter())
            .zip(b.as_chunks::<4>().0.iter())
            .zip(background.as_chunks::<4>().0.iter())
        {
            assert_eq!(actual, if a != bg { a } else { b });
        }
        let stats = gpu.tex.models.stats();
        assert_eq!(stats, (2, 2));
        let loaded: Project =
            serde_json::from_str(&serde_json::to_string(&project).unwrap()).unwrap();
        let (reloaded, _) = render_frame(&mut gpu, &loaded, 1., 30, 1, &tiles, &cancel).unwrap();
        assert_eq!(both, reloaded);
        assert_eq!(gpu.tex.models.stats(), stats);
        let mut split = loaded.clone();
        assert!(crate::timeline::split_layer(&mut split, 0, 2.));
        for t in [1., 3.] {
            assert_eq!(
                both,
                render_frame(&mut gpu, &split, t, 30, 1, &tiles, &cancel)
                    .unwrap()
                    .0
            );
        }
        let mut moved = project.clone();
        moved.stops[0].cam.bearing = 45.;
        assert_ne!(
            both,
            render_frame(&mut gpu, &moved, 1., 30, 1, &tiles, &cancel)
                .unwrap()
                .0
        );
        assert_eq!(
            background,
            render_frame(&mut gpu, &project, 6., 30, 1, &tiles, &cancel)
                .unwrap()
                .0
        );
        let mut corrupt = project.clone();
        let Layer::Model(m) = &mut corrupt.layers[0] else {
            panic!()
        };
        m.asset.digest = "0".repeat(64);
        assert!(
            render_frame(&mut gpu, &corrupt, 1., 30, 1, &tiles, &cancel)
                .unwrap_err()
                .to_string()
                .contains("digest")
        );
        corrupt.meta_mut(0).hidden = true;
        assert!(render_frame(&mut gpu, &corrupt, 1., 30, 1, &tiles, &cancel).is_ok());
        assert_eq!(
            both,
            render_frame(&mut gpu, &project, 1., 30, 1, &tiles, &cancel)
                .unwrap()
                .0
        );
        image::save_buffer(
            std::env::temp_dir().join("omv_model_layers.png"),
            &both,
            640,
            480,
            image::ColorType::Rgba8,
        )
        .unwrap();
        let mut encoded = project.clone();
        encoded.duration = 0.4;
        encoded.export = ExportSettings {
            format: Format::WebM,
            ..es_mp4(160, 10)
        };
        let output = std::env::temp_dir().join(format!("omv-model-{}.webm", std::process::id()));
        run(&encoded, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
        assert_eq!(count_frames(&output), 4);
        let decoded = crate::video::decode_frame(&output, 0.1, 640, &cancel).unwrap();
        let size = encoded.export.size();
        assert_eq!([decoded.width(), decoded.height()], size);
        let mut video_gpu = Gpu::new(&rs, size, &encoded);
        let expected = render_frame(&mut video_gpu, &encoded, 0.1, 10, 1, &tiles, &cancel)
            .unwrap()
            .0;
        let error: u64 = expected
            .iter()
            .zip(decoded.as_raw())
            .map(|(a, b)| a.abs_diff(*b) as u64)
            .sum();
        assert!((error as f64) / (expected.len() as f64) < 2.);
        assert!(
            decoded
                .pixels()
                .filter(|pixel| pixel[0] > 150 && pixel[1] < 80 && pixel[2] < 80)
                .count()
                > 20
        );
        let mut ui_gpu = Gpu::new(&rs, [360, 1100], &project);
        let mut app = crate::app::App::with_tiles(
            &ui_gpu.ctx,
            TileCache::without_workers(std::env::temp_dir()),
        );
        app.project = project;
        app.sel = crate::timeline::Selection::Layer(0);
        let before = app.project.clone();
        let pixels = ui_gpu
            .render(|p, rect, _| {
                let mut root = egui::Ui::new(
                    p.ctx().clone(),
                    egui::Id::unique("model-controls"),
                    egui::UiBuilder::new().max_rect(rect),
                );
                egui::CentralPanel::default()
                    .show(&mut root, |ui| crate::inspector::show(ui, &mut app));
            })
            .unwrap();
        assert_eq!(app.project, before);
        image::save_buffer(
            std::env::temp_dir().join("omv_model_controls.png"),
            &pixels,
            360,
            1100,
            image::ColorType::Rgba8,
        )
        .unwrap();
    }
    #[test]
    #[ignore = "requires GPU and FFmpeg"]
    fn model_layers_share_depth_independently_of_layer_order() {
        use crate::project::{Camera, CameraStop, Ease, Layer};
        let mut near = crate::model3d::fixture_color([0., 1., 0., 1.]);
        near.elevation = 100.;
        near.rotation = [90., 0., 0.];
        let mut far = crate::model3d::fixture_color([1., 0., 0., 1.]);
        far.rotation = [90., 0., 0.];
        let mut project = Project {
            layers: vec![Layer::Model(near), Layer::Model(far)],
            stops: vec![CameraStop {
                t: 0.,
                hold: 0.,
                ease: Ease::Linear,
                cam: Camera {
                    center: [0., 0.],
                    zoom: 17.,
                    pitch: 0.,
                    bearing: 0.,
                },
                style: None,
                labels: None,
                dim: 0.,
                transition: Default::default(),
                zoom_delay: 0.,
                zoom_dur: None,
                camera_phase: None,
            }],
            ..Default::default()
        };
        project.background.map = false;
        project.ensure_ids();
        let rs = test_rs();
        let tiles = TileCache::without_workers(std::env::temp_dir());
        let cancel = AtomicBool::new(false);
        let mut gpu = Gpu::new(&rs, [640, 480], &project);
        let render = |gpu: &mut Gpu, p: &Project| {
            render_frame(gpu, p, 1., 30, 1, &tiles, &cancel).unwrap().0
        };
        let both = render(&mut gpu, &project);
        let mut reversed = project.clone();
        reversed.layers.reverse();
        reversed.meta.reverse();
        let reversed = render(&mut gpu, &reversed);
        assert!(
            both == reversed,
            "opaque depth must be independent of layer order"
        );
        let mut far_only = project.clone();
        far_only.layers.remove(0);
        far_only.meta.remove(0);
        let far_pixels = render(&mut gpu, &far_only);
        let green = |pixels: &[u8]| {
            pixels
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|p| p[1] > 200 && p[0] < 20)
                .count()
        };
        let red = |pixels: &[u8]| {
            pixels
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|p| p[0] > 200 && p[1] < 20)
                .count()
        };
        assert!(green(&both) > 500);
        assert!(red(&far_pixels) > 500);
        assert_eq!(red(&both), 0, "near triangle covers far triangle");
        let mut behind = project.clone();
        let Layer::Model(near) = &mut behind.layers[0] else {
            panic!()
        };
        near.elevation = -100.;
        let swapped = render(&mut gpu, &behind);
        assert!(red(&swapped) > 500);
        assert_eq!(green(&swapped), 0);
        let loaded: Project =
            serde_json::from_str(&serde_json::to_string(&project).unwrap()).unwrap();
        assert_eq!(both, render(&mut gpu, &loaded));
        let mut overlay = project.clone();
        overlay
            .layers
            .insert(0, Layer::new_title("X".into(), [0.5, 0.58], 0.));
        overlay.meta.insert(0, Default::default());
        overlay.ensure_ids();
        let labeled = render(&mut gpu, &overlay);
        let white_over_green = labeled
            .as_chunks::<4>()
            .0
            .iter()
            .zip(both.as_chunks::<4>().0)
            .filter(|(a, b)| b[1] > 200 && b[0] < 20 && a[0] > 200 && a[1] > 200 && a[2] > 200)
            .count();
        assert!(white_over_green > 5, "2D titles remain above models");
        let mut encoded = project.clone();
        encoded.duration = 0.4;
        encoded.export = ExportSettings {
            format: Format::WebM,
            ..es_mp4(160, 10)
        };
        let output =
            std::env::temp_dir().join(format!("omv-model-depth-{}.webm", std::process::id()));
        run(&encoded, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
        assert_eq!(count_frames(&output), 4);
        let decoded = crate::video::decode_frame(&output, 0.1, 640, &cancel).unwrap();
        assert!(
            decoded
                .pixels()
                .filter(|p| p[1] > 180 && p[0] < 60 && p[2] < 60)
                .count()
                > 20
        );
        assert_eq!(
            decoded
                .pixels()
                .filter(|p| p[0] > 180 && p[1] < 60 && p[2] < 60)
                .count(),
            0
        );
        image::save_buffer(
            std::env::temp_dir().join("omv_model_shared_depth.png"),
            &both,
            640,
            480,
            image::ColorType::Rgba8,
        )
        .unwrap();
    }
    #[test]
    #[ignore = "requires GPU"]
    fn terrain_tiles_occlude_a_model_above_sea_level_in_preview_and_export() {
        use crate::geo::View;
        use crate::project::{Camera, CameraStop, Layer, MapStyle};
        use crate::tiles::TileKey;

        let camera = Camera {
            center: [98.58, 18.59],
            zoom: 12.,
            bearing: 20.,
            pitch: 30.,
        };
        let mut model = crate::model3d::fixture();
        model.anchor = camera.center;
        model.rotation = [90., 0., 0.];
        model.elevation = 1000.;
        model.meters_per_unit = 1500.;
        let project = Project {
            layers: vec![Layer::Model(model)],
            style: MapStyle::Terrain,
            globe: false,
            stops: vec![CameraStop {
                t: 0.,
                hold: 0.,
                ease: crate::project::Ease::Linear,
                cam: camera,
                style: Some(MapStyle::Terrain),
                labels: Some(false),
                dim: 0.,
                transition: Default::default(),
                zoom_delay: 0.,
                zoom_dur: None,
                camera_phase: None,
            }],
            ..Project::default()
        };
        let size = [640, 480];
        let view = View::new(&camera, size.map(|n| n as f32), false);
        let tiles = TileCache::without_workers(Default::default());
        let supply_elevation = |rgb: [u8; 3]| {
            let [r, g, b] = rgb;
            let tile = Arc::new(ColorImage::filled([8, 8], Color32::from_rgb(r, g, b)));
            for id in view.visible_tiles(MapStyle::Terrain.max_zoom()) {
                tiles.insert_ready(
                    TileKey {
                        id,
                        url: MapStyle::Terrain.url(),
                    },
                    tile.clone(),
                );
            }
        };
        let red_pixels = |rgba: &[u8]| {
            rgba.as_chunks::<4>()
                .0
                .iter()
                .filter(|px| px[0] > 200 && px[1] < 20 && px[2] < 20)
                .count()
        };
        let rs = test_rs();
        let mut gpu = Gpu::new(&rs, size, &project);
        let cancel = AtomicBool::new(false);
        let preview = |gpu: &mut Gpu| {
            gpu.render(|pt, rect, tex| {
                scene::paint(pt, rect, &project, 0., None, &tiles, tex);
            })
            .unwrap()
        };
        supply_elevation([128, 0, 0]);
        assert!(red_pixels(&preview(&mut gpu)) > 20);
        supply_elevation([139, 184, 0]);
        let buried = preview(&mut gpu);
        assert!(gpu.tex.scene_depth.has_relief(&view));
        assert_eq!(red_pixels(&buried), 0);
        let (exported, complete) =
            render_frame(&mut gpu, &project, 0., 24, 1, &tiles, &cancel).unwrap();
        assert!(complete);
        assert_eq!(buried, exported);
        let relief_mesh = gpu.tex.models.surface_handle().unwrap();
        let (blurred, complete) =
            render_frame(&mut gpu, &project, 0., 24, 3, &tiles, &cancel).unwrap();
        assert!(complete);
        assert_eq!(red_pixels(&blurred), 0);
        assert!(Arc::ptr_eq(
            &relief_mesh,
            &gpu.tex.models.surface_handle().unwrap()
        ));
    }

    #[test]
    #[ignore = "requires GPU"]
    fn model_geometry_is_occluded_by_map_surface() {
        use crate::project::{Camera, CameraStop, Ease, Layer};
        let mut model = crate::model3d::fixture();
        model.elevation = -300.;
        model.rotation = [90., 0., 0.];
        let mut project = Project {
            layers: vec![Layer::Model(model)],
            stops: vec![CameraStop {
                t: 0.,
                hold: 0.,
                ease: Ease::Linear,
                cam: Camera {
                    center: [0., 0.],
                    zoom: 17.,
                    pitch: 35.,
                    bearing: 20.,
                },
                style: None,
                labels: None,
                dim: 0.,
                transition: Default::default(),
                zoom_delay: 0.,
                zoom_dur: None,
                camera_phase: None,
            }],
            ..Default::default()
        };
        project.ensure_ids();
        let rs = test_rs();
        let tiles = TileCache::without_workers(std::env::temp_dir());
        let mut gpu = Gpu::new(&rs, [640, 480], &project);
        let render = |gpu: &mut Gpu, p: &Project| {
            gpu.render(|pt, r, tex| {
                scene::paint(pt, r, p, 1., None, &tiles, tex);
            })
            .unwrap()
        };
        let mut empty = project.clone();
        empty.layers.clear();
        empty.meta.clear();
        let background = render(&mut gpu, &empty);
        let buried = render(&mut gpu, &project);
        assert!(
            buried == background,
            "below-ground geometry must not show through the map"
        );
        let retained_surface = gpu.tex.models.surface_handle().unwrap();
        let shared_view = crate::geo::View::new(&project.stops[0].cam, [640., 480.], false);
        let weather_surface = gpu
            .tex
            .scene_depth
            .mesh_for_view(&shared_view, || {
                panic!("frame depth should already be cached")
            })
            .unwrap();
        assert!(Arc::ptr_eq(&retained_surface, &weather_surface));
        let identity = gpu.tex.models.surface_identity().unwrap();
        assert!(render(&mut gpu, &project) == buried);
        assert_eq!(gpu.tex.models.surface_identity(), Some(identity));
        assert_eq!(gpu.tex.models.surface_uploads(), 1);
        project.background.map = false;
        let floating = render(&mut gpu, &project);
        assert!(floating != background);
        let red = |p: &[u8]| {
            p.as_chunks::<4>()
                .0
                .iter()
                .filter(|p| p[0] > 200 && p[1] < 20)
                .count()
        };
        assert!(red(&floating) > 100);
        project.background.map = true;
        let Layer::Model(model) = &mut project.layers[0] else {
            panic!()
        };
        model.elevation = 100.;
        let above = render(&mut gpu, &project);
        assert!(red(&above) > 100);
        assert_eq!(gpu.tex.models.surface_uploads(), 1);
        project.stops[0].cam.bearing += 10.;
        let above = render(&mut gpu, &project);
        assert!(red(&above) > 100);
        assert_eq!(gpu.tex.models.surface_uploads(), 2);
        let mut straddling = project.clone();
        let Layer::Model(model) = &mut straddling.layers[0] else {
            panic!()
        };
        model.rotation = [0.; 3];
        model.elevation = -100.;
        let clipped = render(&mut gpu, &straddling);
        straddling.background.map = false;
        let whole = render(&mut gpu, &straddling);
        assert!(
            red(&clipped) > 20 && red(&whole) > red(&clipped) + 20,
            "ground clips the lower half without hiding the upper half"
        );
        image::save_buffer(
            std::env::temp_dir().join("omv_model_ground_clipped.png"),
            &clipped,
            640,
            480,
            image::ColorType::Rgba8,
        )
        .unwrap();
        image::save_buffer(
            std::env::temp_dir().join("omv_model_ground_whole.png"),
            &whole,
            640,
            480,
            image::ColorType::Rgba8,
        )
        .unwrap();
        // Sample interior pixels on both halves of the triangle that crosses the map.
        straddling.background.map = true;
        let camera = straddling.stops[0].cam;
        let view = crate::geo::View::new(&camera, [640., 480.], straddling.globe);
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(640., 480.));
        let mut samples = [0; 2];
        for y in (2..478).step_by(3) {
            for x in (2..638).step_by(3) {
                let painted = |image: &[u8], x: usize, y: usize| {
                    let i = (y * 640 + x) * 4;
                    image[i] > 200 && image[i + 1] < 20 && image[i + 2] < 20
                };
                let visible = painted(&clipped, x, y);
                if samples[visible as usize] >= 8
                    || ![(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)]
                        .into_iter()
                        .all(|(a, b)| painted(&whole, a, b) && painted(&clipped, a, b) == visible)
                {
                    continue;
                }
                let hit = gpu
                    .tex
                    .models
                    .content_at(
                        &straddling,
                        1.,
                        camera,
                        &view,
                        rect,
                        egui::pos2(x as f32 + 0.5, y as f32 + 0.5),
                    )
                    .unwrap();
                assert_eq!(hit, visible.then_some(0), "map depth at ({x},{y})");
                samples[visible as usize] += 1;
            }
        }
        assert_eq!(samples, [8, 8]);
        for zoom in [4., 5.] {
            let mut globe = project.clone();
            globe.globe = true;
            globe.stops[0].cam = Camera {
                center: [179.9, 21.],
                zoom,
                pitch: 40.,
                bearing: 30.,
            };
            let Layer::Model(model) = &mut globe.layers[0] else {
                panic!()
            };
            model.anchor = [179.9, 21.];
            model.meters_per_unit = 300000.;
            model.elevation = -100000.;
            let mut empty = globe.clone();
            empty.layers.clear();
            empty.meta.clear();
            let backdrop = render(&mut gpu, &empty);
            assert!(
                render(&mut gpu, &globe) == backdrop,
                "buried globe/morph model at zoom {zoom}"
            );
            assert!(
                !Arc::ptr_eq(&retained_surface, &gpu.tex.models.surface_handle().unwrap()),
                "new globe camera uses its own surface"
            );
            let Layer::Model(model) = &mut globe.layers[0] else {
                panic!()
            };
            model.elevation = 100000.;
            let visible = render(&mut gpu, &globe);
            assert!(
                red(&visible) > 30,
                "elevated globe/morph model at zoom {zoom}"
            );
            let loaded: Project =
                serde_json::from_str(&serde_json::to_string(&globe).unwrap()).unwrap();
            assert!(visible == render(&mut gpu, &loaded));
        }
        let mut encoded = straddling.clone();
        encoded.background.map = true;
        encoded.labels = false;
        encoded.duration = 0.4;
        encoded.export = ExportSettings {
            format: Format::WebM,
            ..es_mp4(160, 10)
        };
        let size = encoded.export.size();
        let view = crate::geo::View::new(
            &encoded.stops[0].cam,
            [size[0] as f32, size[1] as f32],
            false,
        );
        let tile = Arc::new(egui::ColorImage::filled(
            [2, 2],
            egui::Color32::from_rgb(12, 26, 46),
        ));
        for id in view.visible_tiles(encoded.style.max_zoom()) {
            tiles.insert_ready(
                crate::tiles::TileKey {
                    url: encoded.style.url(),
                    id,
                },
                tile.clone(),
            );
        }
        let output =
            std::env::temp_dir().join(format!("omv-map-depth-{}.webm", std::process::id()));
        run(
            &encoded,
            &output,
            &rs,
            &tiles,
            &AtomicU32::new(0),
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(count_frames(&output), 4);
        let decoded =
            crate::video::decode_frame(&output, 0.1, 640, &AtomicBool::new(false)).unwrap();
        let mut video_gpu = Gpu::new(&rs, size, &encoded);
        let expected = render_frame(
            &mut video_gpu,
            &encoded,
            0.1,
            10,
            1,
            &tiles,
            &AtomicBool::new(false),
        )
        .unwrap()
        .0;
        let error: u64 = expected
            .iter()
            .zip(decoded.as_raw())
            .map(|(a, b)| a.abs_diff(*b) as u64)
            .sum();
        assert!((error as f64) / (expected.len() as f64) < 2.);
        assert!(
            decoded
                .pixels()
                .filter(|p| p[0] > 180 && p[1] < 60 && p[2] < 60)
                .count()
                > 5
        );
        image::save_buffer(
            std::env::temp_dir().join("omv_model_ground.png"),
            &above,
            640,
            480,
            image::ColorType::Rgba8,
        )
        .unwrap();
    }
    #[test]
    #[ignore = "requires GPU"]
    fn model_material_faces_follow_the_map_camera() {
        use crate::project::{Camera, CameraStop, Ease, Layer};
        let single = crate::model3d::fixture_material([1., 0., 0., 1.], false);
        let double = crate::model3d::fixture_material([1., 0., 0., 1.], true);
        let mut project = Project {
            layers: vec![Layer::Model(single)],
            stops: vec![CameraStop {
                t: 0.,
                hold: 0.,
                ease: Ease::Linear,
                cam: Camera {
                    center: [0., 0.],
                    zoom: 17.,
                    pitch: 45.,
                    bearing: 0.,
                },
                style: None,
                labels: None,
                dim: 0.,
                transition: Default::default(),
                zoom_delay: 0.,
                zoom_dur: None,
                camera_phase: None,
            }],
            ..Default::default()
        };
        project.background.map = false;
        project.ensure_ids();
        let rs = test_rs();
        let tiles = TileCache::without_workers(std::env::temp_dir());
        let mut gpu = Gpu::new(&rs, [640, 480], &project);
        let cancel = AtomicBool::new(false);
        let render = |gpu: &mut Gpu, p: &Project| {
            render_frame(gpu, p, 1., 30, 1, &tiles, &cancel).unwrap().0
        };
        let red = |pixels: &[u8]| {
            pixels
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|p| p[0] > 240 && p[1] < 10)
                .count()
        };
        let front = render(&mut gpu, &project);
        assert!(red(&front) > 100);
        project.stops[0].cam.bearing = 180.;
        let back = render(&mut gpu, &project);
        assert_eq!(red(&back), 0);
        project.layers[0] = Layer::Model(double);
        let both = render(&mut gpu, &project);
        assert!(red(&both) > 100);
        let loaded: Project =
            serde_json::from_str(&serde_json::to_string(&project).unwrap()).unwrap();
        assert!(both == render(&mut gpu, &loaded));
        image::save_buffer(
            std::env::temp_dir().join("omv_model_double_sided.png"),
            &both,
            640,
            480,
            image::ColorType::Rgba8,
        )
        .unwrap();
    }
    #[test]
    #[ignore = "requires GPU and FFmpeg"]
    fn textured_model_preview_reload_depth_and_export_agree() {
        use crate::project::{Camera, CameraStop, Ease, Layer};
        let model = crate::model3d::fixture_textured();
        let mut project = Project {
            layers: vec![Layer::Model(model)],
            stops: vec![CameraStop {
                t: 0.,
                hold: 0.,
                ease: Ease::Linear,
                cam: Camera {
                    center: [0., 0.],
                    zoom: 17.,
                    pitch: 45.,
                    bearing: 0.,
                },
                style: None,
                labels: None,
                dim: 0.,
                transition: Default::default(),
                zoom_delay: 0.,
                zoom_dur: None,
                camera_phase: None,
            }],
            ..Default::default()
        };
        project.background.map = false;
        project.ensure_ids();
        let rs = test_rs();
        let tiles = TileCache::without_workers(std::env::temp_dir());
        let cancel = AtomicBool::new(false);
        let mut gpu = Gpu::new(&rs, [640, 480], &project);
        let render = |gpu: &mut Gpu, p: &Project| {
            render_frame(gpu, p, 1., 30, 1, &tiles, &cancel).unwrap().0
        };
        let colors = |pixels: &[u8]| {
            let mut counts = [0; 3];
            for pixel in pixels.as_chunks::<4>().0 {
                for (channel, count) in counts.iter_mut().enumerate() {
                    if pixel[channel] > 120
                        && pixel[channel] > pixel[(channel + 1) % 3].saturating_add(40)
                        && pixel[channel] > pixel[(channel + 2) % 3].saturating_add(40)
                    {
                        *count += 1;
                    }
                }
            }
            counts
        };
        let first = render(&mut gpu, &project);
        assert!(colors(&first).iter().all(|count| *count > 20));
        assert_eq!(gpu.tex.models.stats(), (1, 1));
        assert_eq!(gpu.tex.models.texture_uploads(), 2);
        let path =
            std::env::temp_dir().join(format!("omv-texture-project-{}.json", std::process::id()));
        crate::project::save(&project, &path).unwrap();
        let loaded = crate::project::load(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        assert!(first == render(&mut gpu, &loaded));
        assert_eq!(gpu.tex.models.texture_uploads(), 2);
        let mut moved = project.clone();
        moved.stops[0].cam.bearing = 30.;
        assert!(first != render(&mut gpu, &moved));
        assert_eq!(gpu.tex.models.stats(), (1, 1));
        assert_eq!(gpu.tex.models.texture_uploads(), 2);
        let mut split = project.clone();
        assert!(crate::timeline::split_layer(&mut split, 0, 2.));
        assert!(first == render(&mut gpu, &split));
        let mut buried = project.clone();
        buried.background.map = true;
        let Layer::Model(model) = &mut buried.layers[0] else {
            panic!()
        };
        model.elevation = -400.;
        let mut empty = buried.clone();
        empty.layers.clear();
        empty.meta.clear();
        let ground = gpu
            .render(|pt, r, tex| {
                scene::paint(pt, r, &empty, 1., None, &tiles, tex);
            })
            .unwrap();
        let hidden = gpu
            .render(|pt, r, tex| {
                scene::paint(pt, r, &buried, 1., None, &tiles, tex);
            })
            .unwrap();
        assert!(ground == hidden);
        let mut encoded = project.clone();
        encoded.duration = 0.4;
        encoded.export = ExportSettings {
            format: Format::WebM,
            ..es_mp4(320, 10)
        };
        let output =
            std::env::temp_dir().join(format!("omv-textured-model-{}.webm", std::process::id()));
        run(&encoded, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
        assert_eq!(count_frames(&output), 4);
        let decoded = crate::video::decode_frame(&output, 0.1, 640, &cancel).unwrap();
        let size = encoded.export.size();
        let mut target = Gpu::new(&rs, size, &encoded);
        let expected = render_frame(&mut target, &encoded, 0.1, 10, 1, &tiles, &cancel)
            .unwrap()
            .0;
        let error: u64 = expected
            .iter()
            .zip(decoded.as_raw())
            .map(|(a, b)| a.abs_diff(*b) as u64)
            .sum();
        assert!((error as f64) / (expected.len() as f64) < 2.);
        assert!(colors(decoded.as_raw()).iter().all(|count| *count > 5));
        image::save_buffer(
            std::env::temp_dir().join("omv_textured_model.png"),
            &first,
            640,
            480,
            image::ColorType::Rgba8,
        )
        .unwrap();
    }
    #[test]
    #[ignore = "requires GPU and FFmpeg"]
    fn cutout_models_preserve_holes_through_map_depth_reload_and_export() {
        use crate::project::{Camera, CameraStop, Ease, Layer};
        let model = crate::model3d::fixture_cutout();
        let camera = Camera {
            center: [0., 0.],
            zoom: 17.,
            pitch: 45.,
            bearing: 0.,
        };
        let mut project = Project {
            layers: vec![Layer::Model(model.clone())],
            stops: vec![CameraStop {
                t: 0.,
                hold: 0.,
                ease: Ease::Linear,
                cam: camera,
                style: None,
                labels: None,
                dim: 0.,
                transition: Default::default(),
                zoom_delay: 0.,
                zoom_dur: None,
                camera_phase: None,
            }],
            ..Default::default()
        };
        project.background.map = false;
        project.ensure_ids();
        let rs = test_rs();
        let tiles = TileCache::without_workers(std::env::temp_dir());
        let cancel = AtomicBool::new(false);
        let mut gpu = Gpu::new(&rs, [640, 480], &project);
        let render = |gpu: &mut Gpu, p: &Project| {
            render_frame(gpu, p, 1., 30, 1, &tiles, &cancel).unwrap().0
        };
        let mut empty = project.clone();
        empty.layers.clear();
        empty.meta.clear();
        let background = render(&mut gpu, &empty);
        let pixels = render(&mut gpu, &project);
        let view = crate::geo::View::new(&camera, [640., 480.], false);
        let matrix = model.matrix(&view).unwrap();
        let offset = |u: f64, v: f64| {
            let clip = matrix * glam::DVec3::new(u * 2. - 1., v * 2., 0.).extend(1.);
            let x = ((clip.x / clip.w + 1.) * 320.).floor() as usize;
            let y = ((1. - clip.y / clip.w) * 240.).floor() as usize;
            (y * 640 + x) * 4
        };
        let hole = offset(0.25, 0.25);
        let kept = offset(0.75, 0.25);
        assert_eq!(&pixels[hole..hole + 4], &background[hole..hole + 4]);
        assert!(pixels[kept + 1] > 240);
        let mut rear = crate::model3d::fixture_color([1., 0., 1., 1.]);
        rear.anchor[1] = 0.0001;
        let mut combined = project.clone();
        combined.layers.push(Layer::Model(rear));
        combined.ensure_ids();
        let filled = render(&mut gpu, &combined);
        assert!(filled[hole] > 240 && filled[hole + 2] > 240);
        assert!(filled[kept + 1] > 240);
        // Model IDs at the two pixel centers must match the actual composited colors.
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(640., 480.));
        for (pixel, expected) in [(hole, 1), (kept, 0)] {
            let i = pixel / 4;
            let pointer = egui::pos2((i % 640) as f32 + 0.5, (i / 640) as f32 + 0.5);
            assert_eq!(
                gpu.tex
                    .models
                    .content_at(&combined, 1., camera, &view, rect, pointer)
                    .unwrap(),
                Some(expected)
            );
        }
        let path =
            std::env::temp_dir().join(format!("omv-cutout-project-{}.json", std::process::id()));
        crate::project::save(&project, &path).unwrap();
        let loaded = crate::project::load(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        assert!(pixels == render(&mut gpu, &loaded));
        let mut split = project.clone();
        assert!(crate::timeline::split_layer(&mut split, 0, 2.));
        assert!(pixels == render(&mut gpu, &split));
        let mut ground = project.clone();
        ground.background.map = true;
        let map = gpu
            .render(|pt, r, tex| {
                scene::paint(pt, r, &ground, 1., None, &tiles, tex);
            })
            .unwrap();
        let mut bare = ground.clone();
        bare.layers.clear();
        bare.meta.clear();
        let bare = gpu
            .render(|pt, r, tex| {
                scene::paint(pt, r, &bare, 1., None, &tiles, tex);
            })
            .unwrap();
        assert_eq!(&map[hole..hole + 4], &bare[hole..hole + 4]);
        assert!(map[kept + 1] > 240);
        let mut encoded = project.clone();
        encoded.duration = 0.4;
        encoded.export = ExportSettings {
            format: Format::WebM,
            ..es_mp4(320, 10)
        };
        let output = std::env::temp_dir().join(format!("omv-cutout-{}.webm", std::process::id()));
        run(&encoded, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
        assert_eq!(count_frames(&output), 4);
        let decoded = crate::video::decode_frame(&output, 0.1, 640, &cancel).unwrap();
        let size = encoded.export.size();
        let mut target = Gpu::new(&rs, size, &encoded);
        let expected = render_frame(&mut target, &encoded, 0.1, 10, 1, &tiles, &cancel)
            .unwrap()
            .0;
        let error: u64 = expected
            .iter()
            .zip(decoded.as_raw())
            .map(|(a, b)| a.abs_diff(*b) as u64)
            .sum();
        assert!((error as f64) / (expected.len() as f64) < 2.);
        assert!(decoded.pixels().filter(|p| p[1] > 180 && p[0] < 60).count() > 5);
        let output_view = crate::geo::View::new(&camera, [size[0] as f32, size[1] as f32], false);
        let output_matrix = model.matrix(&output_view).unwrap();
        let point = output_matrix * glam::DVec3::new(-0.5, 0.5, 0.).extend(1.);
        let x = ((point.x / point.w + 1.) * 0.5 * size[0] as f64).floor() as u32;
        let y = ((1. - point.y / point.w) * 0.5 * size[1] as f64).floor() as u32;
        let encoded_hole = decoded.get_pixel(x, y);
        assert!(
            encoded_hole[0] < 40 && encoded_hole[1] < 60 && encoded_hole[2] < 80,
            "encoded cutout hole: {encoded_hole:?}"
        );
        image::save_buffer(
            std::env::temp_dir().join("omv_cutout_model.png"),
            &pixels,
            640,
            480,
            image::ColorType::Rgba8,
        )
        .unwrap();
        image::save_buffer(
            std::env::temp_dir().join("omv_cutout_models_depth.png"),
            &filled,
            640,
            480,
            image::ColorType::Rgba8,
        )
        .unwrap();
    }
    #[test]
    #[ignore = "requires GPU and FFmpeg"]
    fn embedded_model_clocks_reload_cuts_and_encoded_frames_match_baked_nodes() {
        use crate::project::{Camera, CameraStop, Ease, Layer};
        let mut project = Project {
            layers: vec![Layer::Model(crate::model3d::fixture_embedded(None))],
            stops: vec![CameraStop {
                t: 0.,
                hold: 0.,
                ease: Ease::Linear,
                cam: Camera {
                    center: [0., 0.],
                    zoom: 17.,
                    pitch: 45.,
                    bearing: 0.,
                },
                style: None,
                labels: None,
                dim: 0.,
                transition: Default::default(),
                zoom_delay: 0.,
                zoom_dur: None,
                camera_phase: None,
            }],
            ..Default::default()
        };
        project.background.map = false;
        project.ensure_ids();
        let rs = test_rs();
        let tiles = TileCache::without_workers(std::env::temp_dir());
        let cancel = AtomicBool::new(false);
        let mut gpu = Gpu::new(&rs, [640, 480], &project);
        let mut reference = Gpu::new(&rs, [640, 480], &project);
        let render = |gpu: &mut Gpu, p: &Project, time| {
            render_frame(gpu, p, time, 10, 1, &tiles, &cancel)
                .unwrap()
                .0
        };
        let first = render(&mut gpu, &project, 0.2);
        let identity = gpu.tex.models.view_identity(0);
        let second = render(&mut gpu, &project, 1.2);
        assert_ne!(first, second);
        assert_eq!(identity, gpu.tex.models.view_identity(0));
        assert_eq!(gpu.tex.models.stats(), (1, 1));
        assert_eq!(gpu.tex.models.texture_uploads(), 2);
        for (time, clip, source) in [(0.2, 0, 0.2), (1.2, 0, 1.2), (2.2, 0, 0.2)] {
            let actual = render(&mut gpu, &project, time);
            let mut baked = project.clone();
            let Layer::Model(layer) = &mut baked.layers[0] else {
                panic!()
            };
            layer.asset = crate::model3d::fixture_embedded(Some((clip, source))).asset;
            let expected = render(&mut reference, &baked, time);
            assert!(
                actual.iter().zip(expected).all(|(a, b)| a.abs_diff(b) <= 2),
                "clock at {time}"
            );
        }
        let mut changed = project.clone();
        changed.meta[0].model_motion.playback = crate::model_playback::Playback {
            clip: 1,
            speed: 2.,
            offset: 0.1,
            repeat: false,
            ..Default::default()
        };
        let actual = render(&mut gpu, &changed, 0.4);
        let mut baked = changed.clone();
        let Layer::Model(layer) = &mut baked.layers[0] else {
            panic!()
        };
        layer.asset = crate::model3d::fixture_embedded(Some((1, 0.9))).asset;
        assert!(
            actual
                .iter()
                .zip(render(&mut reference, &baked, 0.4))
                .all(|(a, b)| a.abs_diff(b) <= 2)
        );
        changed.meta[0].model_motion.playback.playing = false;
        changed.meta[0].model_motion.playback.offset = 0.5;
        assert_eq!(
            render(&mut gpu, &changed, 0.2),
            render(&mut gpu, &changed, 1.2)
        );
        let mut combined = project.clone();
        combined.meta[0].model_motion.playback.speed = 1.5;
        combined.meta[0].model_motion.playback.offset = 0.2;
        combined.meta[0].model_motion.playback.repeat = false;
        combined.meta[0].model_motion.rotation[1].insert(0., 0., Ease::Linear);
        combined.meta[0].model_motion.rotation[1].insert(2., 40., Ease::Linear);
        combined.meta[0].model_motion.spin.enabled = true;
        combined.meta[0].model_motion.spin.seconds = 12.;
        combined.meta[0].model_motion.path =
            Some(crate::motion_path::Path::new(vec![[-0.0002, 0.], [0.0002, 0.]], 0., 2.).unwrap());
        let mut baked = combined.clone();
        let Layer::Model(layer) = &mut baked.layers[0] else {
            panic!()
        };
        layer.asset = crate::model3d::fixture_embedded(Some((0, 1.7))).asset;
        assert!(
            render(&mut gpu, &combined, 1.)
                .iter()
                .zip(render(&mut reference, &baked, 1.))
                .all(|(a, b)| a.abs_diff(b) <= 2)
        );
        let expected = render(&mut gpu, &project, 1.2);
        let path =
            std::env::temp_dir().join(format!("omv-embedded-project-{}.json", std::process::id()));
        crate::project::save(&project, &path).unwrap();
        let loaded = crate::project::load(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        assert_eq!(expected, render(&mut gpu, &loaded, 1.2));
        let mut split = project.clone();
        assert!(crate::timeline::split_layer(&mut split, 0, 0.5));
        assert_eq!(expected, render(&mut gpu, &split, 1.2));
        let mut trim = project.clone();
        assert!(crate::timeline::trim_before(&mut trim, 0.5));
        assert_eq!(expected, render(&mut gpu, &trim, 0.7));
        let mut invalid = project.clone();
        invalid.meta[0].model_motion.playback.clip = 99;
        assert!(
            render_frame(&mut gpu, &invalid, 1., 10, 1, &tiles, &cancel)
                .unwrap_err()
                .to_string()
                .contains("Missing embedded animation")
        );
        assert_eq!(expected, render(&mut gpu, &project, 1.2));
        project.duration = 2.5;
        project.export = ExportSettings {
            format: Format::WebM,
            ..es_mp4(320, 10)
        };
        let output =
            std::env::temp_dir().join(format!("omv-embedded-model-{}.webm", std::process::id()));
        run(&project, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
        assert_eq!(count_frames(&output), 25);
        let size = project.export.size();
        let mut target = Gpu::new(&rs, size, &project);
        let ink = |bytes: &[u8]| {
            let mut n = 0.;
            let mut x = 0.;
            let mut y = 0.;
            for (i, p) in bytes.as_chunks::<4>().0.iter().enumerate() {
                let row = i / size[0] as usize;
                if row < size[1] as usize - 20 && p[0] > 70 {
                    n += 1.;
                    x += (i % size[0] as usize) as f64;
                    y += row as f64;
                }
            }
            assert!(n > 100.);
            (n, [x / n, y / n])
        };
        for time in [0.2, 1.2, 2.2] {
            let decoded = crate::video::decode_frame(&output, time, 640, &cancel).unwrap();
            let expected = render(&mut target, &project, time);
            let (n, a) = ink(&expected);
            let (m, b) = ink(decoded.as_raw());
            assert!((n - m).abs() / n < 0.1);
            assert!((a[0] - b[0]).abs() < 2. && (a[1] - b[1]).abs() < 2.);
        }
        image::save_buffer(
            std::env::temp_dir().join("omv_embedded_model.png"),
            &second,
            640,
            480,
            image::ColorType::Rgba8,
        )
        .unwrap();
        let mut controls = Gpu::new(&rs, [440, 1400], &project);
        let mut app = crate::app::App::with_tiles(
            &controls.ctx,
            TileCache::without_workers(std::env::temp_dir()),
        );
        app.project = project;
        app.sel = crate::timeline::Selection::Layer(0);
        app.playhead = 1.;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        loop {
            if matches!(
                app.model_clip_state(0),
                crate::model_playback::InfoState::Ready(_)
            ) {
                break;
            }
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let before = app.project.clone();
        let pixels = controls
            .render(|p, rect, _| {
                let mut root = egui::Ui::new(
                    p.ctx().clone(),
                    egui::Id::unique("embedded-model-controls"),
                    egui::UiBuilder::new().max_rect(rect),
                );
                egui::CentralPanel::default()
                    .show(&mut root, |ui| crate::inspector::show(ui, &mut app));
            })
            .unwrap();
        assert_eq!(app.project, before);
        image::save_buffer(
            std::env::temp_dir().join("omv_embedded_model_controls.png"),
            &pixels,
            440,
            1400,
            image::ColorType::Rgba8,
        )
        .unwrap();
    }
    #[test]
    #[ignore = "requires GPU and FFmpeg"]
    fn curved_model_path_edits_match_baked_pose_and_encoded_motion() {
        use crate::project::{Camera, CameraStop, Ease, Layer};
        let mut project = Project {
            layers: vec![Layer::Model(crate::model3d::fixture_normal_map(false))],
            stops: vec![CameraStop {
                t: 0.,
                hold: 0.,
                ease: Ease::Linear,
                cam: Camera {
                    center: [0., 0.],
                    zoom: 17.,
                    pitch: 45.,
                    bearing: 0.,
                },
                style: None,
                labels: None,
                dim: 0.,
                transition: Default::default(),
                zoom_delay: 0.,
                zoom_dur: None,
                camera_phase: None,
            }],
            ..Default::default()
        };
        project.background.map = false;
        project.ensure_ids();
        let mut path =
            crate::motion_path::Path::new(vec![[-0.0005, 0.], [0.0005, 0.]], 0., 2.).unwrap();
        path.curve = vec![[0., 0.0005], [0., -0.0005]];
        project.meta[0].model_motion.path = Some(path);
        assert!(crate::model_path_edit::edit(
            &mut project,
            0,
            1.,
            crate::model_path_edit::Edit::Tangent(0, false, [-0.0005, 0.0008])
        ));
        assert!(crate::model_path_edit::edit(
            &mut project,
            0,
            1.,
            crate::model_path_edit::Edit::Tangent(1, true, [0.0005, 0.0008])
        ));
        let rs = test_rs();
        let tiles = TileCache::without_workers(std::env::temp_dir());
        let cancel = AtomicBool::new(false);
        let mut gpu = Gpu::new(&rs, [640, 480], &project);
        let render = |gpu: &mut Gpu, p: &Project, t| {
            render_frame(gpu, p, t, 10, 1, &tiles, &cancel).unwrap().0
        };
        let first = render(&mut gpu, &project, 1.);
        let mut baked = project.clone();
        baked.meta[0].model_motion.path = None;
        let Layer::Model(model) = &mut baked.layers[0] else {
            panic!()
        };
        let y0 = crate::geo::to_world([0., 0.])[1];
        let y1 = crate::geo::to_world([0., 0.0008])[1];
        model.anchor = crate::geo::to_lonlat([0.5, 0.25 * y0 + 0.75 * y1]);
        assert!(first == render(&mut gpu, &baked, 1.));
        assert!(first != render(&mut gpu, &project, 0.2));
        let loaded: Project =
            serde_json::from_str(&serde_json::to_string(&project).unwrap()).unwrap();
        assert!(first == render(&mut gpu, &loaded, 1.));
        let before = project.clone();
        let guides = gpu
            .render(|p, rect, tex| {
                scene::paint(p, rect, &project, 1., None, &tiles, tex);
                let view = crate::geo::View::new(
                    &project.stops[0].cam,
                    [rect.width(), rect.height()],
                    false,
                );
                crate::model_path_edit::paint(p, &project, 0, 1., &view, rect);
            })
            .unwrap();
        assert_eq!(project, before);
        image::save_buffer(
            std::env::temp_dir().join("omv_curved_model_path.png"),
            &guides,
            640,
            480,
            image::ColorType::Rgba8,
        )
        .unwrap();
        project.duration = 1.5;
        project.export = ExportSettings {
            format: Format::WebM,
            ..es_mp4(320, 10)
        };
        let output =
            std::env::temp_dir().join(format!("omv-curve-model-{}.webm", std::process::id()));
        run(&project, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
        assert_eq!(count_frames(&output), 15);
        let size = project.export.size();
        let mut target = Gpu::new(&rs, size, &project);
        let ink = |bytes: &[u8]| {
            let mut count = 0.;
            let mut x = 0.;
            let mut y = 0.;
            for (i, p) in bytes.as_chunks::<4>().0.iter().enumerate() {
                let row = i / size[0] as usize;
                if row < size[1] as usize - 20 && p[0] > 70 {
                    count += 1.;
                    x += (i % size[0] as usize) as f64;
                    y += row as f64;
                }
            }
            assert!(count > 100., "visible model ink");
            (count, [x / count, y / count])
        };
        for time in [0.2, 1.] {
            let decoded = crate::video::decode_frame(&output, time, 640, &cancel).unwrap();
            let expected = render(&mut target, &project, time);
            let (n, a) = ink(&expected);
            let (m, b) = ink(decoded.as_raw());
            assert!((n - m).abs() / n < 0.1);
            assert!((a[0] - b[0]).abs() < 2. && (a[1] - b[1]).abs() < 2.);
        }
        let mut controls = Gpu::new(&rs, [440, 1400], &project);
        let mut app = crate::app::App::with_tiles(
            &controls.ctx,
            TileCache::without_workers(std::env::temp_dir()),
        );
        app.project = project;
        app.sel = crate::timeline::Selection::Layer(0);
        app.playhead = 1.;
        let before = app.project.clone();
        let pixels = controls
            .render(|p, rect, _| {
                let mut root = egui::Ui::new(
                    p.ctx().clone(),
                    egui::Id::unique("model-curve-controls"),
                    egui::UiBuilder::new().max_rect(rect),
                );
                egui::CentralPanel::default()
                    .show(&mut root, |ui| crate::inspector::show(ui, &mut app));
            })
            .unwrap();
        assert_eq!(app.project, before);
        image::save_buffer(
            std::env::temp_dir().join("omv_model_curve_controls.png"),
            &pixels,
            440,
            1400,
            image::ColorType::Rgba8,
        )
        .unwrap();
    }
    #[test]
    #[ignore = "requires GPU and FFmpeg"]
    fn repeating_model_path_waits_and_restarts_in_encoded_output() {
        use crate::project::{Camera, CameraStop, Ease, Layer};
        let mut model = crate::model3d::fixture_normal_map(false);
        model.rotation[1] = 90.;
        let mut project = Project {
            layers: vec![Layer::Model(model)],
            stops: vec![CameraStop {
                t: 0.,
                hold: 0.,
                ease: Ease::Linear,
                cam: Camera {
                    center: [0., 0.],
                    zoom: 17.,
                    pitch: 45.,
                    bearing: 0.,
                },
                style: None,
                labels: None,
                dim: 0.,
                transition: Default::default(),
                zoom_delay: 0.,
                zoom_dur: None,
                camera_phase: None,
            }],
            ..Default::default()
        };
        project.background.map = false;
        project.ensure_ids();
        project.sun.enabled = true;
        let mut path =
            crate::motion_path::Path::new(vec![[-0.0004, 0.0001], [0.0004, 0.0001]], 0., 2.)
                .unwrap();
        path.speed = 2.;
        path.repeat = true;
        path.wait = 0.5;
        path.auto_rotate = true;
        project.meta[0].model_motion.path = Some(path);
        let rs = test_rs();
        let tiles = TileCache::without_workers(std::env::temp_dir());
        let cancel = AtomicBool::new(false);
        let mut gpu = Gpu::new(&rs, [640, 480], &project);
        let render = |gpu: &mut Gpu, p: &Project, t| {
            render_frame(gpu, p, t, 4, 1, &tiles, &cancel).unwrap().0
        };
        let first = render(&mut gpu, &project, 0.25);
        let identity = gpu.tex.models.view_identity(0);
        for (time, lon) in [
            (0.25, -0.0002),
            (1.25, 0.0004),
            (1.75, -0.0002),
            (2.25, 0.0002),
        ] {
            let actual = render(&mut gpu, &project, time);
            let mut baked = project.clone();
            baked.meta[0].model_motion.path = None;
            let Layer::Model(model) = &mut baked.layers[0] else {
                panic!()
            };
            model.anchor = [lon, 0.0001];
            model.rotation[1] = 0.;
            assert_eq!(
                actual,
                render(&mut gpu, &baked, time),
                "repeat pose at {time}"
            );
        }
        assert_eq!(identity, gpu.tex.models.view_identity(0));
        assert_eq!(first, render(&mut gpu, &project, 1.75));
        let mut split = project.clone();
        assert!(crate::timeline::split_layer(&mut split, 0, 1.5));
        assert_eq!(first, render(&mut gpu, &split, 1.75));
        project.duration = 2.5;
        project.export = ExportSettings {
            format: Format::WebM,
            ..es_mp4(320, 4)
        };
        let output =
            std::env::temp_dir().join(format!("omv-repeat-model-{}.webm", std::process::id()));
        run(&project, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
        assert_eq!(count_frames(&output), 10);
        let mut target = Gpu::new(&rs, project.export.size(), &project);
        for time in [0.25, 1.25, 1.75, 2.25] {
            let decoded = crate::video::decode_frame(&output, time, 640, &cancel).unwrap();
            let expected = render(&mut target, &project, time);
            let error: u64 = expected
                .iter()
                .zip(decoded.as_raw())
                .map(|(a, b)| a.abs_diff(*b) as u64)
                .sum();
            assert!(
                (error as f64) / (expected.len() as f64) < 3.,
                "repeat encoded at {time}"
            );
        }
    }
    #[test]
    #[ignore = "requires GPU and FFmpeg"]
    fn model_path_matches_static_pose_and_encoded_motion() {
        use crate::project::{Camera, CameraStop, Ease, Layer};
        let mut project = Project {
            layers: vec![Layer::Model(crate::model3d::fixture_normal_map(false))],
            stops: vec![CameraStop {
                t: 0.,
                hold: 0.,
                ease: Ease::Linear,
                cam: Camera {
                    center: [0., 0.],
                    zoom: 17.,
                    pitch: 45.,
                    bearing: 0.,
                },
                style: None,
                labels: None,
                dim: 0.,
                transition: Default::default(),
                zoom_delay: 0.,
                zoom_dur: None,
                camera_phase: None,
            }],
            ..Default::default()
        };
        project.background.map = false;
        project.ensure_ids();
        project.sun.enabled = true;
        let Layer::Model(model) = &mut project.layers[0] else {
            panic!()
        };
        model.rotation[1] = 90.;
        let mut path =
            crate::motion_path::Path::new(vec![[-0.0004, 0.0001], [0.0004, 0.0001]], 0., 2.)
                .unwrap();
        path.auto_rotate = true;
        project.meta[0].model_motion.path = Some(path);
        let rs = test_rs();
        let tiles = TileCache::without_workers(std::env::temp_dir());
        let cancel = AtomicBool::new(false);
        let mut gpu = Gpu::new(&rs, [640, 480], &project);
        let render = |gpu: &mut Gpu, p: &Project, t| {
            render_frame(gpu, p, t, 10, 1, &tiles, &cancel).unwrap().0
        };
        let first = render(&mut gpu, &project, 1.);
        let mut empty = project.clone();
        empty.layers.clear();
        empty.meta.clear();
        let background = render(&mut gpu, &empty, 1.);
        assert!(
            first
                .as_chunks::<4>()
                .0
                .iter()
                .zip(background.as_chunks::<4>().0)
                .filter(|(a, b)| a != b)
                .count()
                > 100,
            "path fixture must visibly render"
        );
        let first = render(&mut gpu, &project, 1.);
        let identity = gpu.tex.models.view_identity(0);
        let mut baked = project.clone();
        baked.meta[0].model_motion.path = None;
        let Layer::Model(model) = &mut baked.layers[0] else {
            panic!()
        };
        model.anchor = [0., 0.0001];
        model.rotation[1] = 0.;
        assert!(first == render(&mut gpu, &baked, 1.));
        assert!(first != render(&mut gpu, &project, 0.2));
        assert_eq!(identity, gpu.tex.models.view_identity(0));
        let mut split = project.clone();
        assert!(crate::timeline::split_layer(&mut split, 0, 0.5));
        assert!(first == render(&mut gpu, &split, 1.));
        let mut trim = project.clone();
        assert!(crate::timeline::trim_before(&mut trim, 0.5));
        assert!(first == render(&mut gpu, &trim, 0.5));
        let loaded: Project =
            serde_json::from_str(&serde_json::to_string(&project).unwrap()).unwrap();
        assert!(first == render(&mut gpu, &loaded, 1.));
        let mut frozen = project.clone();
        assert!(crate::model_motion::freeze_path(&mut frozen, 0, 1.));
        assert!(first == render(&mut gpu, &frozen, 0.2));
        project.duration = 1.5;
        project.export = ExportSettings {
            format: Format::WebM,
            ..es_mp4(320, 10)
        };
        let output =
            std::env::temp_dir().join(format!("omv-path-model-{}.webm", std::process::id()));
        run(&project, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
        assert_eq!(count_frames(&output), 15);
        let mut target = Gpu::new(&rs, project.export.size(), &project);
        for time in [0.2, 1.] {
            let decoded = crate::video::decode_frame(&output, time, 640, &cancel).unwrap();
            let expected = render(&mut target, &project, time);
            let error: u64 = expected
                .iter()
                .zip(decoded.as_raw())
                .map(|(a, b)| a.abs_diff(*b) as u64)
                .sum();
            assert!((error as f64) / (expected.len() as f64) < 3.);
        }
        image::save_buffer(
            std::env::temp_dir().join("omv_path_model.png"),
            &first,
            640,
            480,
            image::ColorType::Rgba8,
        )
        .unwrap();
        let mut controls = Gpu::new(&rs, [440, 1400], &project);
        let mut app = crate::app::App::with_tiles(
            &controls.ctx,
            TileCache::without_workers(std::env::temp_dir()),
        );
        app.project = project;
        app.sel = crate::timeline::Selection::Layer(0);
        app.playhead = 1.;
        let before = app.project.clone();
        let pixels = controls
            .render(|p, rect, _| {
                let mut root = egui::Ui::new(
                    p.ctx().clone(),
                    egui::Id::unique("model-path-controls"),
                    egui::UiBuilder::new().max_rect(rect),
                );
                egui::CentralPanel::default()
                    .show(&mut root, |ui| crate::inspector::show(ui, &mut app));
            })
            .unwrap();
        assert_eq!(app.project, before);
        image::save_buffer(
            std::env::temp_dir().join("omv_model_path_controls.png"),
            &pixels,
            440,
            1400,
            image::ColorType::Rgba8,
        )
        .unwrap();
    }
    #[test]
    #[ignore = "requires GPU and FFmpeg"]
    fn animated_model_matches_baked_pose_reload_and_encoded_motion() {
        use crate::project::{Camera, CameraStop, Ease, Layer};
        let mut project = Project {
            layers: vec![Layer::Model(crate::model3d::fixture_normal_map(false))],
            stops: vec![CameraStop {
                t: 0.,
                hold: 0.,
                ease: Ease::Linear,
                cam: Camera {
                    center: [0., 0.],
                    zoom: 17.,
                    pitch: 45.,
                    bearing: 0.,
                },
                style: None,
                labels: None,
                dim: 0.,
                transition: Default::default(),
                zoom_delay: 0.,
                zoom_dur: None,
                camera_phase: None,
            }],
            sun: crate::model3d::Sun {
                shadow_stretch: 1.,
                enabled: true,
                shading: crate::model3d::Shading::MetallicRoughness,
                azimuth: 90.,
                elevation: 30.,
                strength: 2.,
                ambient: 0.15,
            },
            ..Default::default()
        };
        project.background.map = false;
        project.ensure_ids();
        let motion = &mut project.meta[0].model_motion;
        for (track, a, b) in [
            (&mut motion.longitude, -0.0002, 0.0006),
            (&mut motion.latitude, 0., 0.0002),
            (&mut motion.elevation, 0., 60.),
            (&mut motion.scale, 90., 150.),
            (&mut motion.brightness, 0.4, 0.8),
        ] {
            track.insert(0., a, Ease::Linear);
            track.insert(2., b, Ease::Linear);
        }
        for (axis, a, b) in [(0, 0., 30.), (1, 340., 20.), (2, 0., 20.)] {
            motion.rotation[axis].insert(0., a, Ease::Linear);
            motion.rotation[axis].insert(2., b, Ease::Linear);
        }
        motion.spin.enabled = true;
        motion.spin.seconds = 8.;
        let rs = test_rs();
        let tiles = TileCache::without_workers(std::env::temp_dir());
        let cancel = AtomicBool::new(false);
        let mut gpu = Gpu::new(&rs, [640, 480], &project);
        let render = |gpu: &mut Gpu, p: &Project, t| {
            render_frame(gpu, p, t, 30, 1, &tiles, &cancel).unwrap().0
        };
        let first = render(&mut gpu, &project, 1.);
        let identity = gpu.tex.models.view_identity(0);
        assert!(identity.is_some());
        let mut baked = project.clone();
        baked.meta[0].model_motion = Default::default();
        let Layer::Model(model) = &mut baked.layers[0] else {
            panic!()
        };
        model.anchor = [0.0002, 0.0001];
        model.elevation = 30.;
        model.meters_per_unit = 120.;
        model.rotation = [15., 45., 10.];
        model.brightness = 0.6;
        let expected = render(&mut gpu, &baked, 1.);
        assert!(
            first
                .iter()
                .zip(&expected)
                .all(|(a, b)| a.abs_diff(*b) <= 1),
            "animated transform and sun must match baked pose"
        );
        assert!(first != render(&mut gpu, &project, 0.25));
        assert_eq!(identity, gpu.tex.models.view_identity(0));
        assert_eq!(gpu.tex.models.texture_uploads(), 2);
        let path =
            std::env::temp_dir().join(format!("omv-motion-project-{}.json", std::process::id()));
        crate::project::save(&project, &path).unwrap();
        let loaded = crate::project::load(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        assert!(first == render(&mut gpu, &loaded, 1.));
        let mut split = project.clone();
        assert!(crate::timeline::split_layer(&mut split, 0, 0.5));
        assert!(first == render(&mut gpu, &split, 1.));
        project.duration = 1.5;
        project.export = ExportSettings {
            format: Format::WebM,
            ..es_mp4(320, 10)
        };
        let output =
            std::env::temp_dir().join(format!("omv-motion-model-{}.webm", std::process::id()));
        run(&project, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
        assert_eq!(count_frames(&output), 15);
        let size = project.export.size();
        let mut target = Gpu::new(&rs, size, &project);
        for time in [0.2, 1.] {
            let decoded = crate::video::decode_frame(&output, time, 640, &cancel).unwrap();
            let expected = render_frame(&mut target, &project, time, 10, 1, &tiles, &cancel)
                .unwrap()
                .0;
            let error: u64 = expected
                .iter()
                .zip(decoded.as_raw())
                .map(|(a, b)| a.abs_diff(*b) as u64)
                .sum();
            assert!(
                (error as f64) / (expected.len() as f64) < 3.,
                "encoded motion at {time}"
            );
        }
        image::save_buffer(
            std::env::temp_dir().join("omv_animated_model.png"),
            &first,
            640,
            480,
            image::ColorType::Rgba8,
        )
        .unwrap();
        let mut controls = Gpu::new(&rs, [440, 1200], &project);
        controls.ctx.all_styles_mut(|s| s.animation_time = 0.0);
        let mut app = crate::app::App::with_tiles(
            &controls.ctx,
            TileCache::without_workers(std::env::temp_dir()),
        );
        app.project = project;
        app.sel = crate::timeline::Selection::Layer(0);
        app.playhead = 1.;
        let before = app.project.clone();
        let pixels = controls
            .render(|p, rect, _| {
                let mut root = egui::Ui::new(
                    p.ctx().clone(),
                    egui::Id::unique("model-motion-controls"),
                    egui::UiBuilder::new().max_rect(rect),
                );
                egui::CentralPanel::default()
                    .show(&mut root, |ui| crate::inspector::show(ui, &mut app));
            })
            .unwrap();
        assert_eq!(app.project, before);
        image::save_buffer(
            std::env::temp_dir().join("omv_model_motion_controls.png"),
            &pixels,
            440,
            1200,
            image::ColorType::Rgba8,
        )
        .unwrap();
    }
    #[test]
    #[ignore = "requires GPU and FFmpeg"]
    fn normal_mapped_model_matches_baked_normals_reload_and_encoded_output() {
        use crate::project::{Camera, CameraStop, Ease, Layer};
        let model = crate::model3d::fixture_normal_map(false);
        let camera = Camera {
            center: [0., 0.],
            zoom: 17.,
            pitch: 45.,
            bearing: 0.,
        };
        let mut project = Project {
            layers: vec![Layer::Model(model.clone())],
            stops: vec![CameraStop {
                t: 0.,
                hold: 0.,
                ease: Ease::Linear,
                cam: camera,
                style: None,
                labels: None,
                dim: 0.,
                transition: Default::default(),
                zoom_delay: 0.,
                zoom_dur: None,
                camera_phase: None,
            }],
            sun: crate::model3d::Sun {
                shadow_stretch: 1.,
                enabled: true,
                shading: crate::model3d::Shading::MetallicRoughness,
                azimuth: 90.,
                elevation: 0.,
                strength: 2.,
                ambient: 0.03,
            },
            ..Default::default()
        };
        project.background.map = false;
        project.ensure_ids();
        let rs = test_rs();
        let tiles = TileCache::without_workers(std::env::temp_dir());
        let cancel = AtomicBool::new(false);
        let mut gpu = Gpu::new(&rs, [640, 480], &project);
        let render = |gpu: &mut Gpu, p: &Project| {
            render_frame(gpu, p, 1., 30, 1, &tiles, &cancel).unwrap().0
        };
        let first = render(&mut gpu, &project);
        let identity = gpu.tex.models.view_identity(0);
        assert_eq!(gpu.tex.models.texture_uploads(), 2);
        assert!(first == render(&mut gpu, &project));
        let path =
            std::env::temp_dir().join(format!("omv-normal-project-{}.json", std::process::id()));
        crate::project::save(&project, &path).unwrap();
        let loaded = crate::project::load(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        assert!(first == render(&mut gpu, &loaded));
        assert_eq!(identity, gpu.tex.models.view_identity(0));
        let mut moved = project.clone();
        moved.stops[0].cam.bearing = 25.;
        assert!(first != render(&mut gpu, &moved));
        assert_eq!(identity, gpu.tex.models.view_identity(0));
        assert_eq!(gpu.tex.models.texture_uploads(), 2);
        let mut diffuse = project.clone();
        diffuse.sun.shading = crate::model3d::Shading::Diffuse;
        let plain = render(&mut gpu, &diffuse);
        assert!(
            first
                .iter()
                .zip(&plain)
                .filter(|(a, b)| a.abs_diff(**b) > 40)
                .count()
                > 100
        );
        let mut baked = project.clone();
        baked.layers[0] = Layer::Model(crate::model3d::fixture_normal_map(true));
        let expected = render(&mut gpu, &baked);
        assert!(
            first
                .iter()
                .zip(&expected)
                .all(|(a, b)| a.abs_diff(*b) <= 3)
        );
        project.duration = 0.4;
        project.export = ExportSettings {
            format: Format::WebM,
            ..es_mp4(320, 10)
        };
        let output =
            std::env::temp_dir().join(format!("omv-normal-model-{}.webm", std::process::id()));
        run(&project, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
        assert_eq!(count_frames(&output), 4);
        let decoded = crate::video::decode_frame(&output, 0.1, 640, &cancel).unwrap();
        let size = project.export.size();
        let mut target = Gpu::new(&rs, size, &project);
        let expected = render_frame(&mut target, &project, 0.1, 10, 1, &tiles, &cancel)
            .unwrap()
            .0;
        let error: u64 = expected
            .iter()
            .zip(decoded.as_raw())
            .map(|(a, b)| a.abs_diff(*b) as u64)
            .sum();
        assert!((error as f64) / (expected.len() as f64) < 2.);
        let view = crate::geo::View::new(&camera, [size[0] as f32, size[1] as f32], false);
        let clip = model.matrix(&view).unwrap() * glam::DVec3::new(0., 0.65, 0.).extend(1.);
        let x = ((clip.x / clip.w + 1.) * size[0] as f64 / 2.).floor() as usize;
        let y = ((1. - clip.y / clip.w) * size[1] as f64 / 2.).floor() as usize;
        let offset = (y * size[0] as usize + x) * 4;
        assert!(expected[offset] > 70);
        assert!(
            expected[offset..offset + 3]
                .iter()
                .zip(&decoded.as_raw()[offset..offset + 3])
                .all(|(a, b)| a.abs_diff(*b) < 24)
        );
        image::save_buffer(
            std::env::temp_dir().join("omv_normal_mapped_model.png"),
            &first,
            640,
            480,
            image::ColorType::Rgba8,
        )
        .unwrap();
    }
    #[test]
    #[ignore = "requires GPU and FFmpeg"]
    fn mapped_model_materials_match_baked_factors_reload_and_encoded_pixels() {
        use crate::project::{Camera, CameraStop, Ease, Layer};
        let model = crate::model3d::fixture_material_maps(false);
        let camera = Camera {
            center: [0., 0.],
            zoom: 17.,
            pitch: 45.,
            bearing: 0.,
        };
        let mut project = Project {
            layers: vec![Layer::Model(model.clone())],
            stops: vec![CameraStop {
                t: 0.,
                hold: 0.,
                ease: Ease::Linear,
                cam: camera,
                style: None,
                labels: None,
                dim: 0.,
                transition: Default::default(),
                zoom_delay: 0.,
                zoom_dur: None,
                camera_phase: None,
            }],
            sun: crate::model3d::Sun {
                shadow_stretch: 1.,
                enabled: true,
                shading: crate::model3d::Shading::MetallicRoughness,
                azimuth: 180.,
                elevation: 0.,
                strength: 1.,
                ambient: 0.3,
            },
            ..Default::default()
        };
        project.background.map = false;
        project.ensure_ids();
        let rs = test_rs();
        let tiles = TileCache::without_workers(std::env::temp_dir());
        let cancel = AtomicBool::new(false);
        let mut gpu = Gpu::new(&rs, [640, 480], &project);
        let render = |gpu: &mut Gpu, p: &Project| {
            render_frame(gpu, p, 1., 30, 1, &tiles, &cancel).unwrap().0
        };
        let first = render(&mut gpu, &project);
        let identity = gpu.tex.models.view_identity(0);
        assert_eq!(gpu.tex.models.texture_uploads(), 3);
        assert!(first == render(&mut gpu, &project));
        assert_eq!(gpu.tex.models.texture_uploads(), 3);
        let path =
            std::env::temp_dir().join(format!("omv-mapped-material-{}.json", std::process::id()));
        crate::project::save(&project, &path).unwrap();
        let loaded = crate::project::load(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        assert!(first == render(&mut gpu, &loaded));
        assert_eq!(identity, gpu.tex.models.view_identity(0));
        let mut moved = project.clone();
        moved.stops[0].cam.bearing = 25.;
        assert!(first != render(&mut gpu, &moved));
        assert_eq!(identity, gpu.tex.models.view_identity(0));
        assert_eq!(gpu.tex.models.texture_uploads(), 3);
        let mut baked = project.clone();
        baked.layers[0] = Layer::Model(crate::model3d::fixture_material_maps(true));
        baked.sun.ambient *= 0.6;
        let reference = render(&mut gpu, &baked);
        // On D3D a handful of dark texels round one extra level after sRGB conversion.
        let errors = first.iter().zip(&reference).map(|(a, b)| a.abs_diff(*b));
        let peak = errors.clone().max().unwrap();
        let outliers = errors.filter(|&delta| delta > 2).count();
        assert!(
            peak <= 3 && outliers <= 2,
            "mapped vs baked material error: peak {peak}, channels over 2: {outliers}"
        );
        project.duration = 0.4;
        project.export = ExportSettings {
            format: Format::WebM,
            ..es_mp4(320, 10)
        };
        let output =
            std::env::temp_dir().join(format!("omv-material-maps-{}.webm", std::process::id()));
        run(&project, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
        assert_eq!(count_frames(&output), 4);
        let decoded = crate::video::decode_frame(&output, 0.1, 640, &cancel).unwrap();
        let size = project.export.size();
        let mut target = Gpu::new(&rs, size, &project);
        let expected = render_frame(&mut target, &project, 0.1, 10, 1, &tiles, &cancel)
            .unwrap()
            .0;
        let error: u64 = expected
            .iter()
            .zip(decoded.as_raw())
            .map(|(a, b)| a.abs_diff(*b) as u64)
            .sum();
        assert!((error as f64) / (expected.len() as f64) < 2.);
        let view = crate::geo::View::new(&camera, [size[0] as f32, size[1] as f32], false);
        let clip = model.matrix(&view).unwrap() * glam::DVec3::new(0., 0.65, 0.).extend(1.);
        let x = ((clip.x / clip.w + 1.) * size[0] as f64 / 2.).floor() as usize;
        let y = ((1. - clip.y / clip.w) * size[1] as f64 / 2.).floor() as usize;
        let offset = (y * size[0] as usize + x) * 4;
        assert!(expected[offset] > 100);
        assert!(
            expected[offset..offset + 3]
                .iter()
                .zip(&decoded.as_raw()[offset..offset + 3])
                .all(|(a, b)| a.abs_diff(*b) < 24)
        );
        image::save_buffer(
            std::env::temp_dir().join("omv_mapped_model.png"),
            &first,
            640,
            480,
            image::ColorType::Rgba8,
        )
        .unwrap();
    }
    #[test]
    #[ignore = "requires GPU and FFmpeg"]
    fn pbr_model_materials_reload_cache_and_encoded_output_agree() {
        use crate::project::{Camera, CameraStop, Ease, Layer};
        let dielectric = crate::model3d::fixture_pbr(0., 0.7, [0.; 3]);
        let mut metal = crate::model3d::fixture_pbr(1., 0.7, [0.; 3]);
        metal.anchor[0] = 0.0015;
        let camera = Camera {
            center: [0., 0.],
            zoom: 17.,
            pitch: 45.,
            bearing: 0.,
        };
        let mut project = Project {
            layers: vec![
                Layer::Model(dielectric.clone()),
                Layer::Model(metal.clone()),
            ],
            stops: vec![CameraStop {
                t: 0.,
                hold: 0.,
                ease: Ease::Linear,
                cam: camera,
                style: None,
                labels: None,
                dim: 0.,
                transition: Default::default(),
                zoom_delay: 0.,
                zoom_dur: None,
                camera_phase: None,
            }],
            sun: crate::model3d::Sun {
                shadow_stretch: 1.,
                enabled: true,
                shading: crate::model3d::Shading::MetallicRoughness,
                azimuth: 180.,
                elevation: 0.,
                strength: 2.,
                ambient: 0.02,
            },
            ..Default::default()
        };
        project.background.map = false;
        project.ensure_ids();
        let rs = test_rs();
        let tiles = TileCache::without_workers(std::env::temp_dir());
        let cancel = AtomicBool::new(false);
        let mut gpu = Gpu::new(&rs, [640, 480], &project);
        let render = |gpu: &mut Gpu, p: &Project| {
            render_frame(gpu, p, 1., 30, 1, &tiles, &cancel).unwrap().0
        };
        let first = render(&mut gpu, &project);
        let identities = [
            gpu.tex.models.view_identity(0),
            gpu.tex.models.view_identity(1),
        ];
        assert!(identities.iter().all(Option::is_some));
        assert_eq!(gpu.tex.models.texture_uploads(), 2);
        project.sun.shading = crate::model3d::Shading::Diffuse;
        let diffuse = render(&mut gpu, &project);
        assert!(
            first
                .iter()
                .zip(&diffuse)
                .filter(|(a, b)| a.abs_diff(**b) > 30)
                .count()
                > 100
        );
        assert_eq!(
            identities,
            [
                gpu.tex.models.view_identity(0),
                gpu.tex.models.view_identity(1)
            ]
        );
        assert_eq!(gpu.tex.models.texture_uploads(), 2);
        project.sun.shading = crate::model3d::Shading::MetallicRoughness;
        assert!(first == render(&mut gpu, &project));
        let path =
            std::env::temp_dir().join(format!("omv-pbr-project-{}.json", std::process::id()));
        crate::project::save(&project, &path).unwrap();
        let loaded = crate::project::load(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        assert_eq!(project, loaded);
        assert!(first == render(&mut gpu, &loaded));
        let mut moved = project.clone();
        moved.stops[0].cam.bearing = 25.;
        assert!(first != render(&mut gpu, &moved));
        assert_eq!(
            identities,
            [
                gpu.tex.models.view_identity(0),
                gpu.tex.models.view_identity(1)
            ]
        );
        let mut blend = project.clone();
        blend.layers = vec![Layer::Model(crate::model3d::fixture_blended([
            0.65, 0.3, 0.08, 0.5,
        ]))];
        blend.meta.truncate(1);
        let pbr_blend = render(&mut gpu, &blend);
        let sorts = gpu.tex.models.blend_sorts();
        let identity = gpu.tex.models.view_identity(0);
        blend.sun.shading = crate::model3d::Shading::Diffuse;
        assert!(pbr_blend != render(&mut gpu, &blend));
        assert_eq!(sorts, gpu.tex.models.blend_sorts());
        assert_eq!(identity, gpu.tex.models.view_identity(0));
        project.duration = 0.4;
        project.export = ExportSettings {
            format: Format::WebM,
            ..es_mp4(320, 10)
        };
        let output = std::env::temp_dir().join(format!("omv-pbr-{}.webm", std::process::id()));
        run(&project, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
        assert_eq!(count_frames(&output), 4);
        let decoded = crate::video::decode_frame(&output, 0.1, 640, &cancel).unwrap();
        let size = project.export.size();
        let mut target = Gpu::new(&rs, size, &project);
        let expected = render_frame(&mut target, &project, 0.1, 10, 1, &tiles, &cancel)
            .unwrap()
            .0;
        let error: u64 = expected
            .iter()
            .zip(decoded.as_raw())
            .map(|(a, b)| a.abs_diff(*b) as u64)
            .sum();
        assert!((error as f64) / (expected.len() as f64) < 2.);
        for model in [&dielectric, &metal] {
            let view = crate::geo::View::new(&camera, [size[0] as f32, size[1] as f32], false);
            let clip = model.matrix(&view).unwrap() * glam::DVec3::new(0., 0.65, 0.).extend(1.);
            let x = ((clip.x / clip.w + 1.) * size[0] as f64 / 2.).floor() as usize;
            let y = ((1. - clip.y / clip.w) * size[1] as f64 / 2.).floor() as usize;
            let offset = (y * size[0] as usize + x) * 4;
            assert!(expected[offset] > 30);
            assert!(
                expected[offset..offset + 3]
                    .iter()
                    .zip(&decoded.as_raw()[offset..offset + 3])
                    .all(|(a, b)| a.abs_diff(*b) < 24)
            );
        }
        image::save_buffer(
            std::env::temp_dir().join("omv_pbr_models.png"),
            &first,
            640,
            480,
            image::ColorType::Rgba8,
        )
        .unwrap();
        let mut controls = Gpu::new(&rs, [380, 1100], &project);
        controls.ctx.all_styles_mut(|s| s.animation_time = 0.);
        let before = project.clone();
        let mut pixels = Vec::new();
        let mut expanded = false;
        for _ in 0..2 {
            pixels = controls
                .render(|p, rect, _| {
                    let mut root = egui::Ui::new(
                        p.ctx().clone(),
                        egui::Id::unique("pbr-controls"),
                        egui::UiBuilder::new().max_rect(rect),
                    );
                    egui::CentralPanel::default().show(&mut root, |ui| {
                        let response = project.sun.inspector(ui);
                        expanded = response.body_response.is_some();
                        let mut state =
                            egui::collapsing_header::CollapsingState::load_with_default_open(
                                ui.ctx(),
                                response.header_response.id,
                                true,
                            );
                        state.set_open(true);
                        state.store(ui.ctx());
                    });
                })
                .unwrap();
        }
        assert!(expanded);
        assert_eq!(project, before);
        image::save_buffer(
            std::env::temp_dir().join("omv_pbr_controls.png"),
            &pixels,
            380,
            1100,
            image::ColorType::Rgba8,
        )
        .unwrap();
    }
    #[test]
    #[ignore = "requires GPU and FFmpeg"]
    fn sun_presets_match_numeric_references_and_encoded_pixels() {
        use crate::{
            model3d::{Preset, Sun},
            project::{Camera, CameraStop, Ease, Layer},
        };
        let camera = Camera {
            center: [0., 0.],
            zoom: 17.,
            pitch: 45.,
            bearing: 0.,
        };
        let model = crate::model3d::fixture_color([0.5, 0.5, 0.5, 1.]);
        let mut project = Project {
            layers: vec![Layer::Model(model.clone())],
            stops: vec![CameraStop {
                t: 0.,
                hold: 0.,
                ease: Ease::Linear,
                cam: camera,
                style: None,
                labels: None,
                dim: 0.,
                transition: Default::default(),
                zoom_delay: 0.,
                zoom_dur: None,
                camera_phase: None,
            }],
            ..Default::default()
        };
        project.background.map = false;
        project.ensure_ids();
        let rs = test_rs();
        let tiles = TileCache::without_workers(std::env::temp_dir());
        let cancel = AtomicBool::new(false);
        let mut gpu = Gpu::new(&rs, [640, 480], &project);
        let mut reference = Gpu::new(&rs, [640, 480], &project);
        let render = |gpu: &mut Gpu, p: &Project| {
            render_frame(gpu, p, 0.1, 10, 1, &tiles, &cancel).unwrap().0
        };
        let probe = |size: [u32; 2]| {
            let view = crate::geo::View::new(&camera, [size[0] as f32, size[1] as f32], false);
            let p = model.matrix(&view).unwrap() * glam::DVec3::new(0., 0.65, 0.).extend(1.);
            (((1. - p.y / p.w) * size[1] as f64 / 2.) as usize * size[0] as usize
                + ((p.x / p.w + 1.) * size[0] as f64 / 2.) as usize)
                * 4
        };
        let initial = render(&mut gpu, &project);
        let identity = gpu.tex.models.view_identity(0);
        let mut previous = initial;
        for (index, (preset, [azimuth, elevation, strength, ambient], dot)) in [
            (Preset::Daylight, [135., 45., 0.75, 0.25], 0.5),
            (Preset::Morning, [90., 20., 1., 0.2], 0.),
            (
                Preset::Midday,
                [180., 75., 0.9, 0.3],
                75_f64.to_radians().cos(),
            ),
            (Preset::Evening, [270., 15., 1., 0.15], 0.),
            (Preset::Soft, [135., 60., 0.25, 0.75], 0.5_f64.sqrt() * 0.5),
        ]
        .into_iter()
        .enumerate()
        {
            project.sun.apply_preset(preset);
            let pixels = render(&mut gpu, &project);
            assert_ne!(pixels, previous);
            previous = pixels.clone();
            let mut numeric = project.clone();
            numeric.sun = Sun {
                enabled: true,
                azimuth,
                elevation,
                strength,
                ambient,
                ..Default::default()
            };
            assert_eq!(pixels, render(&mut reference, &numeric));
            let linear = 0.5 * (ambient as f64 + strength as f64 * dot);
            let expected = if linear <= 0.0031308 {
                12.92 * linear
            } else {
                1.055 * linear.powf(1. / 2.4) - 0.055
            };
            let expected = (expected.clamp(0., 1.) * 255.).round() as u8;
            assert!(
                pixels[probe([640, 480])].abs_diff(expected) <= 2,
                "preset {index} expected {expected}"
            );
            let loaded: Project =
                serde_json::from_str(&serde_json::to_string(&project).unwrap()).unwrap();
            assert_eq!(pixels, render(&mut gpu, &loaded));
            assert_eq!(gpu.tex.models.view_identity(0), identity);
            assert_eq!(gpu.tex.models.stats(), (1, 1));
            assert_eq!(gpu.tex.models.texture_uploads(), 1);
            image::save_buffer(
                std::env::temp_dir().join(format!("omv_sun_preset_{index}.png")),
                &pixels,
                640,
                480,
                image::ColorType::Rgba8,
            )
            .unwrap();
            let mut encoded = project.clone();
            encoded.duration = 0.2;
            encoded.export = ExportSettings {
                format: Format::WebM,
                ..es_mp4(320, 10)
            };
            let output = std::env::temp_dir().join(format!(
                "omv-sun-preset-{}-{index}.webm",
                std::process::id()
            ));
            run(&encoded, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
            assert_eq!(count_frames(&output), 2);
            let decoded = crate::video::decode_frame(&output, 0.1, 640, &cancel).unwrap();
            let mut target = Gpu::new(&rs, encoded.export.size(), &encoded);
            let expected = render(&mut target, &encoded);
            let p = probe(encoded.export.size());
            assert!(decoded.as_raw()[p].abs_diff(expected[p]) < 12);
            let error: u64 = expected
                .iter()
                .zip(decoded.as_raw())
                .map(|(a, b)| a.abs_diff(*b) as u64)
                .sum();
            assert!((error as f64) / (expected.len() as f64) < 2.);
        }
        let mut controls = Gpu::new(&rs, [440, 550], &project);
        controls.ctx.all_styles_mut(|s| s.animation_time = 0.);
        let before = project.clone();
        let mut pixels = Vec::new();
        let mut expanded = false;
        for _ in 0..3 {
            pixels = controls
                .render(|p, r, _| {
                    let mut root = egui::Ui::new(
                        p.ctx().clone(),
                        egui::Id::unique("sun-preset-controls"),
                        egui::UiBuilder::new().max_rect(r),
                    );
                    egui::CentralPanel::default().show(&mut root, |ui| {
                        let response = project.sun.inspector(ui);
                        expanded = response.body_response.is_some();
                        let mut state =
                            egui::collapsing_header::CollapsingState::load_with_default_open(
                                ui.ctx(),
                                response.header_response.id,
                                true,
                            );
                        state.set_open(true);
                        state.store(ui.ctx());
                    });
                })
                .unwrap();
        }
        assert!(expanded);
        assert_eq!(project, before);
        image::save_buffer(
            std::env::temp_dir().join("omv_sun_preset_controls.png"),
            &pixels,
            440,
            550,
            image::ColorType::Rgba8,
        )
        .unwrap();
    }
    #[test]
    #[ignore = "requires GPU and FFmpeg"]
    fn shared_sun_lights_models_without_reuploads_and_matches_encoded_pixels() {
        use crate::project::{Camera, CameraStop, Ease, Layer};
        let model = crate::model3d::fixture_color([0.5, 0.5, 0.5, 1.]);
        let camera = Camera {
            center: [0., 0.],
            zoom: 17.,
            pitch: 45.,
            bearing: 0.,
        };
        let mut project = Project {
            layers: vec![Layer::Model(model.clone())],
            stops: vec![CameraStop {
                t: 0.,
                hold: 0.,
                ease: Ease::Linear,
                cam: camera,
                style: None,
                labels: None,
                dim: 0.,
                transition: Default::default(),
                zoom_delay: 0.,
                zoom_dur: None,
                camera_phase: None,
            }],
            ..Default::default()
        };
        project.background.map = false;
        project.ensure_ids();
        let rs = test_rs();
        let tiles = TileCache::without_workers(std::env::temp_dir());
        let cancel = AtomicBool::new(false);
        let mut gpu = Gpu::new(&rs, [640, 480], &project);
        let render = |gpu: &mut Gpu, p: &Project| {
            render_frame(gpu, p, 1., 30, 1, &tiles, &cancel).unwrap().0
        };
        let offset = |model: &crate::model3d::Layer, size: [u32; 2]| {
            let view = crate::geo::View::new(&camera, [size[0] as f32, size[1] as f32], false);
            let clip = model.matrix(&view).unwrap() * glam::DVec3::new(0., 0.65, 0.).extend(1.);
            let x = ((clip.x / clip.w + 1.) * size[0] as f64 / 2.).floor() as usize;
            let y = ((1. - clip.y / clip.w) * size[1] as f64 / 2.).floor() as usize;
            (y * size[0] as usize + x) * 4
        };
        let probe = offset(&model, [640, 480]);
        let legacy = render(&mut gpu, &project);
        assert!(legacy[probe].abs_diff(188) <= 2);
        project.sun = crate::model3d::Sun {
            enabled: true,
            azimuth: 180.,
            elevation: 0.,
            strength: 0.5,
            ambient: 0.25,
            ..Default::default()
        };
        let lit = render(&mut gpu, &project);
        assert!(lit[probe].abs_diff(165) <= 2, "lit {}", lit[probe]);
        assert_eq!(gpu.tex.models.stats(), (1, 1));
        assert_eq!(gpu.tex.models.texture_uploads(), 1);
        project.sun.azimuth = 0.;
        let dark = render(&mut gpu, &project);
        assert!(dark[probe].abs_diff(99) <= 2);
        project.sun.azimuth = 180.;
        let Layer::Model(layer) = &mut project.layers[0] else {
            panic!()
        };
        layer.brightness = 2.;
        let bright = render(&mut gpu, &project);
        assert!(bright[probe].abs_diff(225) <= 2);
        assert_eq!(gpu.tex.models.stats(), (1, 1));
        let Layer::Model(layer) = &mut project.layers[0] else {
            panic!()
        };
        layer.brightness = 1.;
        let mut second = model.clone();
        second.anchor[0] = 0.0015;
        second.brightness = 0.5;
        project.layers.push(Layer::Model(second.clone()));
        project.ensure_ids();
        let group = render(&mut gpu, &project);
        assert!(group[probe].abs_diff(165) <= 2);
        assert!(group[offset(&second, [640, 480])].abs_diff(120) <= 2);
        let path = std::env::temp_dir().join(format!("omv-sun-{}.json", std::process::id()));
        crate::project::save(&project, &path).unwrap();
        let loaded = crate::project::load(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        assert!(group == render(&mut gpu, &loaded));
        project.layers = vec![Layer::Model(crate::model3d::fixture_blended([
            0.5, 0.5, 0.5, 0.5,
        ]))];
        project.meta.truncate(1);
        let translucent = render(&mut gpu, &project);
        let sorts = gpu.tex.models.blend_sorts();
        project.sun.azimuth = 0.;
        assert!(translucent != render(&mut gpu, &project));
        assert_eq!(sorts, gpu.tex.models.blend_sorts());
        project = loaded;
        project.duration = 0.4;
        project.export = ExportSettings {
            format: Format::WebM,
            ..es_mp4(320, 10)
        };
        let output = std::env::temp_dir().join(format!("omv-sun-{}.webm", std::process::id()));
        run(&project, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
        assert_eq!(count_frames(&output), 4);
        let decoded = crate::video::decode_frame(&output, 0.1, 640, &cancel).unwrap();
        let size = project.export.size();
        let mut target = Gpu::new(&rs, size, &project);
        let expected = render_frame(&mut target, &project, 0.1, 10, 1, &tiles, &cancel)
            .unwrap()
            .0;
        let error: u64 = expected
            .iter()
            .zip(decoded.as_raw())
            .map(|(a, b)| a.abs_diff(*b) as u64)
            .sum();
        assert!((error as f64) / (expected.len() as f64) < 2.);
        for layer in [&model, &second] {
            let p = offset(layer, size);
            assert!(expected[p] > 100);
            assert!(decoded.as_raw()[p].abs_diff(expected[p]) < 20);
        }
        image::save_buffer(
            std::env::temp_dir().join("omv_sun_models.png"),
            &group,
            640,
            480,
            image::ColorType::Rgba8,
        )
        .unwrap();
        let mut invalid = project.clone();
        invalid.sun.strength = f32::NAN;
        assert!(render_frame(&mut target, &invalid, 0.1, 10, 1, &tiles, &cancel).is_err());
        let mut controls = Gpu::new(&rs, [380, 1100], &project);
        controls.ctx.all_styles_mut(|s| s.animation_time = 0.);
        let mut app = crate::app::App::with_tiles(
            &controls.ctx,
            TileCache::without_workers(std::env::temp_dir()),
        );
        app.project = project.clone();
        app.sel = crate::timeline::Selection::Layer(0);
        app.playhead = 1.;
        let before = app.project.clone();
        let mut pixels = Vec::new();
        let mut sun_visible = false;
        for _ in 0..2 {
            pixels = controls
                .render(|p, rect, _| {
                    let mut ui = egui::Ui::new(
                        p.ctx().clone(),
                        egui::Id::unique("sun-model-controls"),
                        egui::UiBuilder::new().max_rect(rect),
                    );
                    egui::CentralPanel::default().show(&mut ui, |ui| {
                        let response = app.project.sun.inspector(ui);
                        sun_visible = response.body_response.is_some();
                        let mut state =
                            egui::collapsing_header::CollapsingState::load_with_default_open(
                                ui.ctx(),
                                response.header_response.id,
                                true,
                            );
                        state.set_open(true);
                        state.store(ui.ctx());
                        ui.separator();
                        crate::inspector::show(ui, &mut app);
                    });
                })
                .unwrap();
        }
        assert!(sun_visible, "sun controls must be expanded for inspection");
        assert_eq!(app.project, before);
        image::save_buffer(
            std::env::temp_dir().join("omv_sun_model_controls.png"),
            &pixels,
            380,
            1100,
            image::ColorType::Rgba8,
        )
        .unwrap();
    }
    #[test]
    #[ignore = "requires GPU and FFmpeg"]
    fn uv_transformed_model_preview_reload_and_encoded_pixels_match_baked_uvs() {
        use crate::project::{Camera, CameraStop, Ease, Layer};
        let transformed = crate::model3d::fixture_texture_transform(false);
        let mut project = Project {
            layers: vec![Layer::Model(transformed)],
            stops: vec![CameraStop {
                t: 0.,
                hold: 0.,
                ease: Ease::Linear,
                cam: Camera {
                    center: [0., 0.],
                    zoom: 17.,
                    pitch: 45.,
                    bearing: 0.,
                },
                style: None,
                labels: None,
                dim: 0.,
                transition: Default::default(),
                zoom_delay: 0.,
                zoom_dur: None,
                camera_phase: None,
            }],
            ..Default::default()
        };
        project.background.map = false;
        project.ensure_ids();
        let rs = test_rs();
        let tiles = TileCache::without_workers(std::env::temp_dir());
        let cancel = AtomicBool::new(false);
        let mut gpu = Gpu::new(&rs, [640, 480], &project);
        let render = |gpu: &mut Gpu, p: &Project| {
            render_frame(gpu, p, 1., 30, 1, &tiles, &cancel).unwrap().0
        };
        let first = render(&mut gpu, &project);
        assert!(first == render(&mut gpu, &project));
        assert_eq!(gpu.tex.models.stats(), (1, 1));
        assert_eq!(gpu.tex.models.texture_uploads(), 2);
        let path = std::env::temp_dir().join(format!("omv-uv-project-{}.json", std::process::id()));
        crate::project::save(&project, &path).unwrap();
        let loaded = crate::project::load(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        assert!(first == render(&mut gpu, &loaded));
        assert_eq!(gpu.tex.models.texture_uploads(), 2);
        let mut baked = project.clone();
        baked.layers[0] = Layer::Model(crate::model3d::fixture_texture_transform(true));
        let reference = render(&mut gpu, &baked);
        assert!(
            first
                .iter()
                .zip(&reference)
                .all(|(a, b)| a.abs_diff(*b) <= 2)
        );
        let mut untransformed = project.clone();
        untransformed.layers[0] = Layer::Model(crate::model3d::fixture_textured());
        let unchanged = render(&mut gpu, &untransformed);
        assert!(
            first
                .iter()
                .zip(&unchanged)
                .filter(|(a, b)| a.abs_diff(**b) > 40)
                .count()
                > 100
        );
        let mut encoded = project.clone();
        encoded.duration = 0.4;
        encoded.export = ExportSettings {
            format: Format::WebM,
            ..es_mp4(320, 10)
        };
        let output = std::env::temp_dir().join(format!("omv-uv-model-{}.webm", std::process::id()));
        run(&encoded, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
        assert_eq!(count_frames(&output), 4);
        let decoded = crate::video::decode_frame(&output, 0.1, 640, &cancel).unwrap();
        let mut target = Gpu::new(&rs, encoded.export.size(), &encoded);
        let expected = render_frame(&mut target, &encoded, 0.1, 10, 1, &tiles, &cancel)
            .unwrap()
            .0;
        let error: u64 = expected
            .iter()
            .zip(decoded.as_raw())
            .map(|(a, b)| a.abs_diff(*b) as u64)
            .sum();
        assert!((error as f64) / (expected.len() as f64) < 2.);
        // An interior texture sample prevents a background-dominated average from hiding a lost model.
        let mut baked_export = encoded.clone();
        baked_export.layers = baked.layers;
        let reference = render_frame(&mut target, &baked_export, 0.1, 10, 1, &tiles, &cancel)
            .unwrap()
            .0;
        let size = encoded.export.size();
        let view = crate::geo::View::new(
            &project.stops[0].cam,
            [size[0] as f32, size[1] as f32],
            false,
        );
        let Layer::Model(model) = &project.layers[0] else {
            panic!()
        };
        let clip = model.matrix(&view).unwrap() * glam::DVec3::new(0., 0.65, 0.).extend(1.);
        let x = ((clip.x / clip.w + 1.) * size[0] as f64 / 2.).floor() as usize;
        let y = ((1. - clip.y / clip.w) * size[1] as f64 / 2.).floor() as usize;
        let offset = (y * size[0] as usize + x) * 4;
        assert!(
            reference[offset..offset + 3]
                .iter()
                .any(|value| *value > 100)
        );
        assert!(
            reference[offset..offset + 3]
                .iter()
                .zip(&decoded.as_raw()[offset..offset + 3])
                .all(|(a, b)| a.abs_diff(*b) < 24)
        );
        image::save_buffer(
            std::env::temp_dir().join("omv_uv_transformed_model.png"),
            &first,
            640,
            480,
            image::ColorType::Rgba8,
        )
        .unwrap();
    }
    #[test]
    #[ignore = "requires GPU and FFmpeg"]
    fn blended_model_layers_order_depth_cache_and_export_agree() {
        use crate::project::{Camera, CameraStop, Ease, Layer};
        let red = crate::model3d::fixture_blended([1., 0., 0., 0.5]);
        let mut green = crate::model3d::fixture_blended([0., 1., 0., 0.5]);
        green.anchor[1] = 0.0001;
        let camera = Camera {
            center: [0., 0.],
            zoom: 17.,
            pitch: 45.,
            bearing: 0.,
        };
        let mut project = Project {
            layers: vec![Layer::Model(red.clone()), Layer::Model(green)],
            stops: vec![CameraStop {
                t: 0.,
                hold: 0.,
                ease: Ease::Linear,
                cam: camera,
                style: None,
                labels: None,
                dim: 0.,
                transition: Default::default(),
                zoom_delay: 0.,
                zoom_dur: None,
                camera_phase: None,
            }],
            ..Default::default()
        };
        project.background.map = false;
        project.ensure_ids();
        let rs = test_rs();
        let tiles = TileCache::without_workers(std::env::temp_dir());
        let cancel = AtomicBool::new(false);
        let mut gpu = Gpu::new(&rs, [640, 480], &project);
        let render = |gpu: &mut Gpu, p: &Project| {
            render_frame(gpu, p, 1., 30, 1, &tiles, &cancel).unwrap().0
        };
        let first = render(&mut gpu, &project);
        assert_eq!(gpu.tex.models.blend_sorts(), 1);
        assert_eq!(gpu.tex.models.stats(), (2, 2));
        assert!(first == render(&mut gpu, &project));
        assert_eq!(gpu.tex.models.blend_sorts(), 1);
        let view = crate::geo::View::new(&camera, [640., 480.], false);
        let clip = red.matrix(&view).unwrap() * glam::DVec3::new(0., 0.5, 0.).extend(1.);
        let x = ((clip.x / clip.w + 1.) * 320.).floor() as usize;
        let y = ((1. - clip.y / clip.w) * 240.).floor() as usize;
        let offset = (y * 640 + x) * 4;
        let sample = &first[offset..offset + 3];
        assert!(
            sample[0] > 150 && sample[1] > 100 && sample[2] < 30,
            "premultiplied model scene over map background: {sample:?}"
        );
        let mut reversed = project.clone();
        reversed.layers.reverse();
        reversed.meta.reverse();
        assert!(first == render(&mut gpu, &reversed));
        let loaded: Project =
            serde_json::from_str(&serde_json::to_string(&project).unwrap()).unwrap();
        assert!(first == render(&mut gpu, &loaded));
        let before = gpu.tex.models.blend_sorts();
        let mut moved = project.clone();
        moved.stops[0].cam.bearing = 180.;
        let flipped = render(&mut gpu, &moved);
        assert!(first != flipped);
        assert!(gpu.tex.models.blend_sorts() > before);
        let back_view = crate::geo::View::new(&moved.stops[0].cam, [640., 480.], false);
        let back_point = red.matrix(&back_view).unwrap() * glam::DVec3::new(0., 0.5, 0.).extend(1.);
        let bx = ((back_point.x / back_point.w + 1.) * 320.).floor() as usize;
        let by = ((1. - back_point.y / back_point.w) * 240.).floor() as usize;
        let back_pixel = &flipped[(by * 640 + bx) * 4..(by * 640 + bx) * 4 + 3];
        assert!(
            back_pixel[1] > back_pixel[0] + 20,
            "camera reversal changes transparent order: {back_pixel:?}"
        );
        let mut blue = crate::model3d::fixture_color([0., 0., 1., 1.]);
        blue.anchor[1] = -0.0001;
        let mut occluded = project.clone();
        occluded.layers.push(Layer::Model(blue));
        occluded.ensure_ids();
        let front = render(&mut gpu, &occluded);
        assert_eq!(&front[offset..offset + 3], &[0, 0, 255]);
        let mut zero = project.clone();
        zero.layers = vec![Layer::Model(crate::model3d::fixture_blended([
            1., 0., 0., 0.,
        ]))];
        zero.meta.truncate(1);
        let invisible = render(&mut gpu, &zero);
        let mut empty = zero.clone();
        empty.layers.clear();
        empty.meta.clear();
        assert!(invisible == render(&mut gpu, &empty));
        let mut buried = project.clone();
        buried.layers.truncate(1);
        buried.meta.truncate(1);
        buried.background.map = true;
        let Layer::Model(model) = &mut buried.layers[0] else {
            panic!()
        };
        model.elevation = -400.;
        let hidden = gpu
            .render(|pt, r, tex| {
                scene::paint(pt, r, &buried, 1., None, &tiles, tex);
            })
            .unwrap();
        let mut bare = buried.clone();
        bare.layers.clear();
        bare.meta.clear();
        assert!(
            hidden
                == gpu
                    .render(|pt, r, tex| {
                        scene::paint(pt, r, &bare, 1., None, &tiles, tex);
                    })
                    .unwrap()
        );
        let mut encoded = project.clone();
        encoded.duration = 0.4;
        encoded.export = ExportSettings {
            format: Format::WebM,
            ..es_mp4(320, 10)
        };
        let output = std::env::temp_dir().join(format!("omv-blended-{}.webm", std::process::id()));
        run(&encoded, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
        assert_eq!(count_frames(&output), 4);
        let decoded = crate::video::decode_frame(&output, 0.1, 640, &cancel).unwrap();
        let size = encoded.export.size();
        let mut target = Gpu::new(&rs, size, &encoded);
        let expected = render_frame(&mut target, &encoded, 0.1, 10, 1, &tiles, &cancel)
            .unwrap()
            .0;
        let error: u64 = expected
            .iter()
            .zip(decoded.as_raw())
            .map(|(a, b)| a.abs_diff(*b) as u64)
            .sum();
        assert!((error as f64) / (expected.len() as f64) < 2.);
        image::save_buffer(
            std::env::temp_dir().join("omv_blended_models.png"),
            &first,
            640,
            480,
            image::ColorType::Rgba8,
        )
        .unwrap();
    }
    fn tiles() -> TileCache {
        TileCache::new(crate::tiles::cache_dir(), Box::new(|| {}))
    }
    fn finish(job: &Job) -> anyhow::Result<Vec<String>> {
        loop {
            if let Some(r) = job.result.lock().unwrap().take() {
                return r;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    fn decoded_rgba(path: &std::path::Path) -> Vec<u8> {
        let out = std::process::Command::new(crate::export::ffmpeg_path())
            .args(["-v", "error", "-protocol_whitelist", "file,pipe,fd", "-i"])
            .arg(path)
            .args(["-f", "rawvideo", "-pix_fmt", "rgba", "-"])
            .output()
            .unwrap();
        assert!(out.status.success());
        out.stdout
    }

    fn count_frames(out: &Path) -> u32 {
        // no ffprobe here: stream-copy to null and read ffmpeg's final frame= count
        let o = Command::new(ffmpeg_path())
            .args(["-hide_banner", "-protocol_whitelist", "file,pipe,fd", "-i"])
            .arg(out)
            .args(["-map", "0:v", "-c", "copy", "-f", "null", "-"])
            .output()
            .unwrap();
        let log = String::from_utf8_lossy(&o.stderr);
        log.rsplit("frame=")
            .next()
            .unwrap()
            .split_whitespace()
            .next()
            .unwrap()
            .parse()
            .unwrap_or_else(|_| panic!("{log}"))
    }
    fn tmp(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("omv-export-{}-{name}", std::process::id()))
    }

    #[test]
    #[ignore]
    fn snapshot_png_at_export_size() {
        let out = tmp("snap.png");
        let mut project = Project::default();
        project.background.map = false;
        snapshot(
            &project,
            1.0,
            &out,
            &test_rs(),
            &TileCache::without_workers(std::env::temp_dir()),
        )
        .unwrap();
        let img = image::open(&out).unwrap();
        assert_eq!((img.width(), img.height()), (1920, 1080));
    }

    fn b64_overlay() -> String {
        let img = image::RgbImage::from_fn(300, 180, |x, y| {
            if (x / 30 + y / 30) % 2 == 0 {
                image::Rgb([240, 200, 60])
            } else {
                image::Rgb([40, 40, 160])
            }
        });
        let mut png = std::io::Cursor::new(vec![]);
        img.write_to(&mut png, image::ImageFormat::Png).unwrap();
        base64::Engine::encode(&base64::engine::general_purpose::STANDARD, png.into_inner())
    }

    #[test]
    #[ignore = "requires GPU"]
    fn popup_opacity_keys_fade_the_card_and_collapsed_pin() {
        use crate::project::{Camera, CameraStop, Ease, Layer};

        let mut project = Project::default();
        project.background.map = false;
        let center = [96.1498, 16.8325];
        project.stops.push(CameraStop {
            t: 0.0,
            hold: 0.0,
            ease: Ease::Linear,
            cam: Camera {
                center,
                zoom: 11.0,
                ..scene::FALLBACK_CAM
            },
            style: None,
            labels: None,
            dim: 0.0,
            transition: Default::default(),
            zoom_delay: 0.0,
            zoom_dur: None,
            camera_phase: None,
        });
        let popup = Layer::new_popup(center, b64_overlay(), "Inya Lake".into());
        project.insert_layer(0, popup, Default::default());
        let rs = test_rs();
        let dir = tempfile::tempdir().unwrap();
        let tiles = TileCache::without_workers(dir.path().join("tiles"));
        let cancel = AtomicBool::new(false);
        let mut gpu = Gpu::new(&rs, [320, 240], &project);
        let frame = |gpu: &mut Gpu, project: &Project, time| {
            render_frame(gpu, project, time, 30, 1, &tiles, &cancel)
                .unwrap()
                .0
        };
        let mut hidden = project.clone();
        hidden.meta_mut(0).hidden = true;
        let blank = frame(&mut gpu, &hidden, 3.0);
        let difference = |pixels: &[u8]| -> u64 {
            pixels
                .iter()
                .zip(&blank)
                .map(|(a, b)| u64::from(a.abs_diff(*b)))
                .sum()
        };
        for collapsed in [false, true] {
            let mut full = project.clone();
            if let Layer::Popup {
                collapsed: value, ..
            } = &mut full.layers[0]
            {
                *value = collapsed;
            }
            let visible = difference(&frame(&mut gpu, &full, 2.0));
            assert!(visible > 1000);
            assert_eq!(gpu.tex.popup_hits.len(), 1);
            assert_eq!(gpu.tex.popup_hits[0].3.is_none(), collapsed);
            for (time, value) in [(1.0, 1.0), (3.0, 0.0)] {
                full.meta_mut(0)
                    .transform
                    .opacity
                    .insert(crate::keyframes::Keyframe {
                        time,
                        value,
                        ease: Ease::Linear,
                    });
            }
            let faded = difference(&frame(&mut gpu, &full, 2.0));
            assert!(
                faded > visible / 4 && faded < visible,
                "collapsed={collapsed}, faded difference={faded}, full difference={visible}"
            );
            assert_eq!(frame(&mut gpu, &full, 3.0), blank);
            assert!(gpu.tex.popup_hits.is_empty());
        }
    }

    /// Manual look: writes omv_popup.png to the temp dir with a pop-up mid-entrance and fully in.
    #[test]
    #[ignore]
    fn snapshot_popup_png() {
        use crate::project::{CameraStop, Ease, Layer};
        let img = image::RgbImage::from_fn(320, 200, |x, y| {
            image::Rgb([(x * 255 / 320) as u8, (y * 255 / 200) as u8, 160])
        });
        let mut png = std::io::Cursor::new(vec![]);
        img.write_to(&mut png, image::ImageFormat::Png).unwrap();
        let b64 =
            base64::Engine::encode(&base64::engine::general_purpose::STANDARD, png.into_inner());
        let cam = crate::project::Camera {
            center: [96.1498, 16.8325],
            zoom: 11.0,
            bearing: 0.0,
            pitch: 0.0,
        };
        let mut p = Project::default();
        p.stops.push(CameraStop {
            t: 0.0,
            hold: 0.0,
            ease: Ease::InOut,
            cam,
            style: None,
            labels: None,
            dim: 0.0,
            transition: Default::default(),
            zoom_delay: 0.0,
            zoom_dur: None,
            camera_phase: None,
        });
        let mut a = Layer::new_popup([96.1498, 16.8325], b64, "Inya Lake".into());
        if let Layer::Popup { caption, end, .. } = &mut a {
            (*caption, *end) = (
                "Inya Lake, Yangon. Walking along the south shore.".into(),
                5.0,
            );
        }
        let mut b = Layer::new_popup([95.83, 16.75], String::new(), "Collapsed".into());
        if let Layer::Popup {
            collapsed,
            pin,
            end,
            ..
        } = &mut b
        {
            (*collapsed, *pin, *end) = (true, crate::project::POPUP_PINS[3].0.into(), 5.0);
        }
        let card = |pos, title: &str, theme| {
            let mut l = Layer::new_popup(pos, String::new(), title.into());
            if let Layer::Popup {
                theme: th,
                end,
                width,
                ..
            } = &mut l
            {
                (*th, *end, *width) = (theme, 5.0, 260.0);
            }
            l
        };
        use crate::project::CardTheme;
        let mut ov = Layer::new_overlay([96.47, 16.65], b64_overlay(), 0.6, "Old map".into(), 25.0);
        if let Layer::Overlay {
            rotation, opacity, ..
        } = &mut ov
        {
            (*rotation, *opacity) = (15.0, 0.7);
        }
        p.layers.insert(0, ov);
        for (k, (lon, glyph)) in [
            (95.82, crate::project::MARKER_ICONS[5].0),
            (95.86, crate::project::MARKER_ICONS[16].0),
            (95.90, ""),
        ]
        .into_iter()
        .enumerate()
        {
            let mut m =
                Layer::new_marker([lon, 16.61], format!("M{k}"), [0x3b, 0x82, 0xf6, 255], 0.0);
            if let Layer::Marker {
                icon,
                border,
                border_style,
                border_color,
                opacity,
                ..
            } = &mut m
            {
                *icon = glyph.into();
                use crate::project::LineStyle::*;
                (*border, *border_style, *border_color, *opacity) = [
                    (3.0, Dashed, [255, 255, 0, 255], 1.0),
                    (3.0, Dotted, [255; 4], 1.0),
                    (2.0, Solid, [255, 255, 255, 120], 0.5),
                ][k];
            }
            p.layers.push(m);
        }
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><circle cx="5" cy="5" r="5" fill="#16a34a"/><path d="M3 5l1.5 1.5L7 3.5" stroke="white" stroke-width="1" fill="none"/></svg>"##;
        let mut m = Layer::new_marker([95.94, 16.61], "SVG".into(), [0; 4], 0.0);
        if let (Layer::Marker { custom, .. }, Ok(crate::project::IconKind::Custom { png_base64 })) =
            (&mut m, crate::import::icon_from_bytes(svg))
        {
            *custom = png_base64;
        }
        p.layers.push(m);
        p.layers.extend([
            a,
            b,
            card([95.86, 17.01], "Dark", CardTheme::Dark),
            card([96.44, 17.01], "Glass", CardTheme::Glass),
            card([96.15, 16.63], "Polaroid", CardTheme::Polaroid),
        ]);
        let out = std::env::temp_dir().join("omv_popup.png");
        snapshot(&p, 1.0, &out, &test_rs(), &tiles()).unwrap();
        let out2 = std::env::temp_dir().join("omv_popup_entering.png");
        snapshot(&p, 0.15, &out2, &test_rs(), &tiles()).unwrap();
    }

    /// Manual look: omv_flat.png, a tilted view with upright and flat markers side by side.
    #[test]
    #[ignore]
    fn snapshot_flat_markers_png() {
        use crate::project::{CameraStop, Ease, Layer};
        let cam = crate::project::Camera {
            center: [96.1, 16.85],
            zoom: 11.0,
            bearing: 30.0,
            pitch: 55.0,
        };
        let mut p = Project::default();
        p.stops.push(CameraStop {
            t: 0.0,
            hold: 0.0,
            ease: Ease::InOut,
            cam,
            style: None,
            labels: None,
            dim: 0.0,
            transition: Default::default(),
            zoom_delay: 0.0,
            zoom_dur: None,
            camera_phase: None,
        });
        for (lon, flat) in [(96.05, false), (96.15, true)] {
            let mut m = Layer::new_marker(
                [lon, 16.85],
                if flat {
                    "Flat".into()
                } else {
                    "Upright".into()
                },
                [0xe2, 0x4b, 0x4a, 255],
                0.0,
            );
            if let Layer::Marker {
                icon,
                size,
                flat: f,
                border_style,
                ..
            } = &mut m
            {
                (*icon, *size, *f, *border_style) = (
                    crate::project::MARKER_ICONS[1].0.into(),
                    70.0,
                    flat,
                    crate::project::LineStyle::Dashed,
                );
            }
            p.layers.push(m);
        }
        snapshot(
            &p,
            1.0,
            &std::env::temp_dir().join("omv_flat.png"),
            &test_rs(),
            &tiles(),
        )
        .unwrap();
    }

    /// Manual look: omv_text.png with text boxes in a system font, an outline, a background and wrapping.
    #[test]
    #[ignore]
    fn snapshot_text_png() {
        use crate::project::{Layer, TextAlign};
        let mut p = Project::default();
        let mut a = Layer::new_title("Ayeyarwady River".into(), [0.5, 0.2], 0.0);
        if let Layer::Title {
            font,
            outline,
            outline_color,
            size,
            color,
            text_style,
            ..
        } = &mut a
        {
            (*font, *outline, *outline_color, *size, *color) = (
                "Georgia".into(),
                4.0,
                [20, 40, 120, 255],
                80.0,
                [255, 230, 120, 255],
            );
            (text_style.weight, text_style.letter) = (700, 8.0);
        }
        let mut b = Layer::new_title(
            "A wrapped caption that runs over several lines inside its box, left aligned".into(),
            [0.3, 0.6],
            0.3,
        );
        if let Layer::Title {
            background,
            align,
            size,
            text_style,
            ..
        } = &mut b
        {
            (*background, *align, *size) = ([0, 0, 0, 150], TextAlign::Left, 36.0);
            (text_style.italic, text_style.word, text_style.line) = (true, 18.0, 1.4);
        }
        let mut c = Layer::new_title("Right aligned\nsecond line".into(), [0.8, 0.6], 0.25);
        if let Layer::Title { align, font, .. } = &mut c {
            (*align, *font) = (TextAlign::Right, "Courier New".into());
        }
        p.layers.extend([a, b, c]);
        snapshot(
            &p,
            2.0,
            &std::env::temp_dir().join("omv_text.png"),
            &test_rs(),
            &tiles(),
        )
        .unwrap();
    }

    /// Manual look: omv_tools.png with charts, callouts and amenity markers.
    #[test]
    #[ignore]
    fn snapshot_tools_png() {
        use crate::project::{CalloutStyle, CameraStop, ChartKind, Ease, Layer};
        let cam = crate::project::Camera {
            center: [96.5, 19.3],
            zoom: 6.2,
            bearing: 0.0,
            pitch: 0.0,
        };
        let mut p = Project::default();
        p.stops.push(CameraStop {
            t: 0.0,
            hold: 0.0,
            ease: Ease::InOut,
            cam,
            style: None,
            labels: None,
            dim: 0.0,
            transition: Default::default(),
            zoom_delay: 0.0,
            zoom_dur: None,
            camera_phase: None,
        });
        for (k, pos) in [
            (ChartKind::GroupedBars, [0.15, 0.25]),
            (ChartKind::Donut, [0.15, 0.72]),
            (ChartKind::MultipleLines, [0.85, 0.25]),
            (ChartKind::ProgressRing, [0.85, 0.72]),
        ] {
            let mut c = Layer::new_chart(pos, [0.26, 0.4]);
            if let Layer::Chart {
                chart_type, title, ..
            } = &mut c
            {
                (*chart_type, *title) = (k, format!("{k:?}"));
            }
            p.layers.push(c);
        }
        for (st, ll, off) in [
            (CalloutStyle::Box, [96.1, 16.8], [-160.0, 80.0]),
            (CalloutStyle::Bubble, [96.1, 21.97], [150.0, -90.0]),
            (CalloutStyle::Tag, [96.0, 19.7], [-200.0, -60.0]),
        ] {
            let mut c = Layer::new_callout_from(&crate::project::CALLOUTS[1], ll);
            if let Layer::Callout {
                style,
                title,
                text,
                offset,
                ..
            } = &mut c
            {
                (*style, *title, *text, *offset) =
                    (st, format!("{st:?}"), "A note about this place".into(), off);
            }
            p.layers.push(c);
        }
        for (k, (key, lon)) in [
            ("svg:tank", 95.0),
            ("svg:dam", 95.6),
            ("svg:jet", 96.6),
            ("\u{E844}", 97.2),
        ]
        .into_iter()
        .enumerate()
        {
            let mut m =
                Layer::new_marker([lon, 18.4], format!("A{k}"), [0x5b, 0x6b, 0x2f, 255], 0.0);
            if let Layer::Marker { icon, size, .. } = &mut m {
                (*icon, *size) = (key.into(), 44.0);
            }
            p.layers.push(m);
        }
        snapshot(
            &p,
            3.0,
            &std::env::temp_dir().join("omv_tools.png"),
            &test_rs(),
            &tiles(),
        )
        .unwrap();
    }

    /// Manual look: omv_curved_area.png, an area from four clicked corners with curve handles.
    #[test]
    #[ignore]
    fn snapshot_curved_area_png() {
        use crate::project::{CameraStop, Ease, Layer, Region};
        let cam = crate::project::Camera {
            center: [96.0, 19.0],
            zoom: 6.0,
            bearing: 0.0,
            pitch: 0.0,
        };
        let mut p = Project::default();
        p.stops.push(CameraStop {
            t: 0.0,
            hold: 0.0,
            ease: Ease::InOut,
            cam,
            style: None,
            labels: None,
            dim: 0.0,
            transition: Default::default(),
            zoom_delay: 0.0,
            zoom_dur: None,
            camera_phase: None,
        });
        let mut r = Region::new(
            "Curved".into(),
            vec![[94.0, 17.5], [98.0, 17.5], [98.0, 20.5], [94.0, 20.5]],
        );
        r.curve = vec![[1.0, -0.8], [0.8, 1.0], [-1.0, 0.8], [0.0, 0.0]];
        r.end = 10.0;
        p.layers.push(Layer::Region(r));
        snapshot(
            &p,
            3.0,
            &std::env::temp_dir().join("omv_curved_area.png"),
            &test_rs(),
            &tiles(),
        )
        .unwrap();
    }

    mod map_blur_preview {
        use super::*;
        include!("map_blur_preview_tests.rs");
    }

    #[test]
    #[ignore]
    fn still_camera_blur_stays_sharp() {
        let p = Project {
            motion_blur: crate::project::MotionBlur::Light,
            ..Default::default()
        };
        let (rs, tiles) = (test_rs(), tiles());
        let mut g = Gpu::new(&rs, [640, 360], &p);
        let no = AtomicBool::new(false);
        let (sharp, _) = render_frame(&mut g, &p, 1.0, 30, 1, &tiles, &no).unwrap();
        let (blur, _) = render_frame(&mut g, &p, 1.0, 30, 4, &tiles, &no).unwrap();
        let worst = sharp
            .iter()
            .zip(&blur)
            .map(|(a, b)| a.abs_diff(*b))
            .max()
            .unwrap();
        assert!(worst <= 2, "blurred still frame differs by {worst}");
    }

    #[test]
    #[ignore]
    fn exports_3s_clip() {
        let out = tmp("clip.mp4");
        let mut p = Project {
            duration: 3.0,
            ..Default::default()
        };
        p.export.short_side = 720;
        p.background.map = false;
        let job = start(
            p,
            out.clone(),
            test_rs(),
            TileCache::without_workers(std::env::temp_dir()),
        );
        let r = finish(&job);
        assert!(r.unwrap().is_empty());
        assert_eq!(job.progress.load(Ordering::Relaxed), 90);
        assert_eq!(count_frames(&out), 90);
    }

    #[test]
    #[ignore]
    fn exports_mp4_with_mixed_audio() {
        // a 2 s tone from ffmpeg's own generator, started 1 s into a 3 s video
        let tone = tmp("tone.wav");
        let ok = Command::new(ffmpeg_path())
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-protocol_whitelist", "file,pipe,fd", "-i",
                "sine=frequency=440:duration=2",
            ])
            .arg(&tone)
            .status()
            .unwrap();
        assert!(ok.success());
        let length = probe_audio(&tone).unwrap();
        assert!((length - 2.0).abs() < 0.05, "{length}");
        let out = tmp("audio.mp4");
        let mut p = Project {
            duration: 3.0,
            ..Default::default()
        };
        p.export.short_side = 720;
        p.background.map = false;
        p.audio.push(AudioClip {
            asset_ref: None,
            speed: 1.0,
            path: tone,
            start: 1.0,
            volume: 0.8,
            length,
            name: String::new(),
            trim: 0.0,
            used: 0.0,
            fade_in: 0.3,
            fade_out: 0.3,
            track: 0,
        });
        let job = start(
            p,
            out.clone(),
            test_rs(),
            TileCache::without_workers(std::env::temp_dir()),
        );
        assert!(finish(&job).unwrap().is_empty());
        assert_eq!(count_frames(&out), 90);
        let banner = Command::new(ffmpeg_path())
            .args(["-hide_banner", "-protocol_whitelist", "file,pipe,fd", "-i"])
            .arg(&out)
            .output()
            .unwrap();
        let banner = String::from_utf8_lossy(&banner.stderr);
        assert!(banner.contains("Audio: aac"), "{banner}");
        let d = parse_duration(&banner).unwrap();
        assert!((d - 3.0).abs() < 0.1, "video stays 3 s, got {d}");
    }

    #[test]
    #[ignore = "requires GPU and FFmpeg"]
    fn retimed_audio_bursts_land_on_the_expected_export_timeline() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("bursts.wav");
        let status = Command::new(ffmpeg_path())
            .args([
                "-v", "error", "-f", "lavfi", "-protocol_whitelist", "file,pipe,fd", "-i",
                "aevalsrc=0.4*sin(2*PI*440*t)*(between(t\\,1.2\\,1.4)+between(t\\,2.4\\,2.6)):s=48000:d=4",
            ])
            .arg(&source)
            .status()
            .unwrap();
        assert!(status.success());
        let mut project = Project {
            duration: 1.5,
            audio: vec![AudioClip {
                path: source,
                asset_ref: None,
                start: 0.25,
                speed: 2.,
                volume: 1.,
                length: 4.,
                name: "Timing bursts".into(),
                trim: 1.,
                used: 2.,
                fade_in: 0.,
                fade_out: 0.,
                track: 0,
            }],
            export: ExportSettings {
                format: Format::WebM,
                ..es_mp4(360, 24)
            },
            ..Default::default()
        };
        project.background.map = false;
        let movie = dir.path().join("retimed.webm");
        run(
            &project,
            &movie,
            &test_rs(),
            &TileCache::without_workers(dir.path().into()),
            &AtomicU32::new(0),
            &AtomicBool::new(false),
        )
        .unwrap();
        let pcm = Command::new(ffmpeg_path())
            .args(["-v", "error", "-protocol_whitelist", "file,pipe,fd", "-i"])
            .arg(&movie)
            .args([
                "-map", "0:a:0", "-ac", "1", "-ar", "48000", "-f", "f32le", "-",
            ])
            .output()
            .unwrap();
        assert!(pcm.status.success());
        let samples: Vec<_> = pcm
            .stdout
            .as_chunks::<4>()
            .0
            .iter()
            .map(|sample| f32::from_le_bytes(*sample))
            .collect();
        let sample = |time: f64| (time * 48_000.).round() as usize;
        let rms = |start: f64, end: f64| {
            let span = &samples[sample(start)..sample(end)];
            (span.iter().map(|value| value * value).sum::<f32>() / span.len() as f32).sqrt()
        };
        // Export applies scene start after source trim and tempo.
        for onset in [0.35, 0.95] {
            assert!(rms(onset - 0.055, onset - 0.02) < 0.015);
            assert!(rms(onset + 0.02, onset + 0.065) > 0.08);
            assert!(rms(onset + 0.14, onset + 0.18) < 0.015);
        }
        assert_eq!(count_frames(&movie), 36);
    }

    #[test]
    #[ignore]
    fn exports_blurred_gif_at_30fps() {
        let out = tmp("clip.gif");
        let mut p = Project {
            duration: 1.0,
            motion_blur: crate::project::MotionBlur::Strong,
            ..Default::default()
        };
        p.export = ExportSettings {
            format: Format::Gif,
            fps: 60,
            ..p.export
        };
        p.background.map = false;
        let job = start(
            p,
            out.clone(),
            test_rs(),
            TileCache::without_workers(std::env::temp_dir()),
        );
        assert!(finish(&job).unwrap().is_empty());
        assert_eq!(count_frames(&out), 30);
    }

    #[test]
    #[ignore = "requires GPU and FFmpeg"]
    fn reopened_project_uses_independent_gif_and_video_frame_rates() {
        let mut project = Project {
            duration: 1.,
            export: ExportSettings {
                format: Format::Gif,
                gif_fps: Some(24),
                ..es_mp4(720, 60)
            },
            ..Default::default()
        };
        project.background.map = false;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("frame-rates.omv");
        crate::project::save(&project, &path).unwrap();
        let mut reopened = crate::project::load(&path).unwrap();
        let rs = test_rs();
        let tiles = TileCache::without_workers(dir.path().join("tiles"));
        let cancel = AtomicBool::new(false);
        for (format, extension, frames) in [(Format::Gif, "gif", 24), (Format::Mp4, "mp4", 60)] {
            reopened.export.select_format(format);
            let output = dir.path().join(format!("frame-rates.{extension}"));
            run(&reopened, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
            assert_eq!(count_frames(&output), frames, "{format:?}");
        }
    }

    #[test]
    #[ignore]
    fn cancel_interrupts_tile_wait() {
        let out = tmp("cancel.mp4");
        let p = Project {
            motion_blur: crate::project::MotionBlur::Strong,
            ..Default::default()
        };
        let t0 = Instant::now();
        // tiles that never arrive: without cancel this frame would wait 15 s
        let job = start(
            p,
            out.clone(),
            test_rs(),
            TileCache::without_workers(tmp("never")),
        );
        std::thread::sleep(Duration::from_millis(300));
        job.cancel();
        let e = finish(&job).unwrap_err();
        assert!(e.is::<Cancelled>(), "{e:#}");
        assert!(t0.elapsed() < Duration::from_secs(2), "{:?}", t0.elapsed());
        assert!(!out.exists());
    }

    #[test]
    #[ignore]
    fn failed_ffmpeg_removes_partial_file() {
        let out = tmp("no-such-dir").join("clip.mp4");
        let job = start(
            Project {
                duration: 0.2,
                ..Default::default()
            },
            out.clone(),
            test_rs(),
            tiles(),
        );
        let r = finish(&job);
        assert!(r.is_err() && !out.exists());
    }
    include!("model_shadow_export_tests.rs");
    include!("model_morph_export_tests.rs");
    include!("model_skin_export_tests.rs");
    include!("model_attachment_export_tests.rs");
    include!("model_follow_export_tests.rs");
    include!("rain_export_tests.rs");
    include!("lightning_export_tests.rs");
    include!("cloud_export_tests.rs");
    include!("tornado_export_tests.rs");
    include!("fire_export_tests.rs");
    include!("water/export_tests.rs");
    include!("motion/export_tests.rs");
    include!("motion/sections_export_tests.rs");
    include!("motion/arrow_export_tests.rs");
    include!("templates/export_tests.rs");
    include!("globe_region_export_tests.rs");
    include!("region_block_export_tests.rs");
    include!("region_burning_export_tests.rs");
    include!("region_aura_export_tests.rs");
    include!("region_neon_export_tests.rs");
    include!("region_sweep_export_tests.rs");
    include!("region_card_export_tests.rs");
    include!("region_ripple_export_tests.rs");
    include!("region_hatch_export_tests.rs");
    include!("region_motes_export_tests.rs");
    include!("region_sparks_export_tests.rs");
    include!("region_fill_export_tests.rs");
    include!("region_extrude_export_tests.rs");
    include!("textfx_warp_export_tests.rs");
    include!("title_counter_export_tests.rs");
    include!("title_animation_export_tests.rs");
    include!("region_media_export_tests.rs");
    include!("region_label_export_tests.rs");
    include!("background_export_tests.rs");
    include!("model_texture_quality_export_tests.rs");
    include!("model_orientation_export_tests.rs");
    include!("model_physical_placement_export_tests.rs");
    include!("media_motion_export_tests.rs");
    include!("text_fill_export_tests.rs");
    include!("text_lighting_export_tests.rs");
    include!("callout_design_export_tests.rs");
    mod marker_exit_export {
        use super::*;
        include!("marker_exit_export_tests.rs");
    }

    mod marker_label_export {
        use super::*;
        include!("marker_label_export_tests.rs");
    }

    mod model_mesh_export {
        use super::*;
        include!("model_mesh_export_tests.rs");
    }

    mod model_obj_export {
        use super::*;
        include!("model_obj_export_tests.rs");
    }

    mod model_fireworks_export {
        use super::*;
        include!("model_fireworks_export_tests.rs");
    }

    mod model_surface_fx_export {
        use super::*;
        include!("model_surface_fx_export_tests.rs");
    }

    include!("marker_path_export_tests.rs");
    include!("marker_badge_export_tests.rs");
    include!("sound_library_export_tests.rs");
    include!("export/snapshot_tests.rs");
    include!("amenity_animation_export_tests.rs");
    include!("map_text_export_tests.rs");
    include!("chart_diagram_export_tests.rs");

    include!("globe_surface_export_tests.rs");
    include!("map_depth_export_tests.rs");
    include!("map_ink_export_tests.rs");
    include!("weather_depth_export_tests.rs");
    include!("model_attachment_text_export_tests.rs");
    include!("region_photo_export_tests.rs");
    include!("region_exit_export_tests.rs");
}
