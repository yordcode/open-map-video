//! Timestamp-driven FFmpeg frames. No frame counter or playback state is used for seeking.
use crate::media_source::Verification;
use crate::person_matte::sequence::Sequence;
use anyhow::{Context, bail};
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
#[derive(Clone, Debug, Deserialize)]
#[serde(default)]
pub struct VideoClip {
    pub path: PathBuf,
    #[serde(skip)]
    pub asset_ref: Option<String>,
    pub asset_id: crate::tracking::AssetId,
    pub fingerprint: Option<crate::media_source::Fingerprint>,
    #[serde(skip)]
    pub(crate) verification: Option<crate::media_source::Verification>,
    #[serde(skip)]
    pub(crate) verification_failed: Option<crate::media_source::SourceKey>,
    pub duration: f32,
    pub trim: f32,
    pub used: f32,
    pub speed: f32,
    pub volume: f32,
    pub muted: bool,
    pub has_audio: bool,
}
// Runtime file proofs never count as project edits or survive serialization.
impl PartialEq for VideoClip {
    fn eq(&self, other: &Self) -> bool {
        (
            &self.path,
            &self.asset_ref,
            &self.asset_id,
            &self.fingerprint,
            self.duration,
            self.trim,
            self.used,
            self.speed,
            self.volume,
            self.muted,
            self.has_audio,
        ) == (
            &other.path,
            &other.asset_ref,
            &other.asset_id,
            &other.fingerprint,
            other.duration,
            other.trim,
            other.used,
            other.speed,
            other.volume,
            other.muted,
            other.has_audio,
        )
    }
}
impl Serialize for VideoClip {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct Saved<'a> {
            path: &'a Path,
            asset_id: &'a crate::tracking::AssetId,
            fingerprint: &'a Option<crate::media_source::Fingerprint>,
            duration: f32,
            trim: f32,
            used: f32,
            speed: f32,
            #[serde(skip_serializing_if = "is_unity")]
            volume: f32,
            muted: bool,
            has_audio: bool,
        }
        Saved {
            path: self
                .asset_ref
                .as_deref()
                .map(Path::new)
                .unwrap_or(&self.path),
            asset_id: &self.asset_id,
            fingerprint: &self.fingerprint,
            duration: self.duration,
            trim: self.trim,
            used: self.used,
            speed: self.speed,
            volume: self.volume,
            muted: self.muted,
            has_audio: self.has_audio,
        }
        .serialize(serializer)
    }
}

fn is_unity(volume: &f32) -> bool {
    *volume == 1.0
}

impl Default for VideoClip {
    fn default() -> Self {
        Self {
            path: PathBuf::new(),
            asset_ref: None,
            asset_id: Default::default(),
            fingerprint: None,
            verification: None,
            verification_failed: None,
            duration: 1.0,
            trim: 0.0,
            used: 0.0,
            speed: 1.0,
            volume: 1.0,
            muted: true,
            has_audio: false,
        }
    }
}
impl VideoClip {
    pub fn estimates_match(&self, expected: Option<&crate::media_source::Fingerprint>) -> bool {
        expected.is_some_and(|expected| {
            self.fingerprint.as_ref() == Some(expected)
                && self.verification.as_ref().is_some_and(|proof| {
                    proof.fingerprint() == expected && proof.is_current(&self.path)
                })
        })
    }
    pub fn needs_verification(&self, expected: &crate::media_source::Fingerprint) -> bool {
        self.fingerprint.as_ref() == Some(expected)
            && !self.estimates_match(Some(expected))
            && self.verification_failed.as_ref()
                != Some(&crate::media_source::SourceKey::new(
                    &self.path,
                    self.fingerprint.clone(),
                ))
    }
    pub fn normalize(&mut self) {
        if let Some(fingerprint) = &mut self.fingerprint
            && !fingerprint.normalize()
        {
            self.fingerprint = None;
        }
        if self.asset_id.0.is_empty() {
            self.asset_id = crate::tracking::AssetId::new();
        }
        self.duration = if self.duration.is_finite() {
            self.duration.clamp(0.001, 86400.0)
        } else {
            1.0
        };
        self.trim = if self.trim.is_finite() {
            self.trim.clamp(0.0, (self.duration - 0.001).max(0.0))
        } else {
            0.0
        };
        self.used = if self.used.is_finite() {
            self.used.clamp(0.0, self.duration - self.trim)
        } else {
            0.0
        };
        self.speed = if self.speed.is_finite() {
            self.speed.clamp(0.25, 4.0)
        } else {
            1.0
        };
        self.volume = if self.volume.is_finite() {
            self.volume.clamp(0.0, 2.0)
        } else {
            1.0
        };
    }
    fn source_len(&self) -> f32 {
        if self.used > 0.0 {
            self.used
        } else {
            self.duration - self.trim
        }
    }
    pub(crate) fn mask_source_range(&self) -> [f32; 2] {
        [
            self.trim,
            (self.trim + self.source_len() - 0.0001).max(self.trim),
        ]
    }

    pub fn play_len(&self) -> f32 {
        self.source_len() / self.speed
    }

    pub(crate) fn timeline_audio(
        &self,
        name: &str,
        start: f32,
        end: f32,
        span: [f32; 2],
    ) -> Option<crate::project::AudioClip> {
        let from = span[0].max(start);
        let to = span[1].min(end).min(start + self.play_len());
        if !self.has_audio || to <= from {
            return None;
        }
        Some(crate::project::AudioClip {
            path: self.path.clone(),
            asset_ref: self.asset_ref.clone(),
            start: from,
            volume: self.volume,
            length: self.duration,
            name: format!("{name} audio"),
            trim: self.trim + (from - start) * self.speed,
            used: (to - from) * self.speed,
            speed: self.speed,
            fade_in: 0.0,
            fade_out: 0.0,
            track: 0,
        })
    }
    pub fn source_time(&self, start: f32, time: f32) -> f32 {
        (self.trim + (time - start).max(0.0) * self.speed).min(self.mask_source_range()[1])
    }
    pub(crate) fn scene_time(&self, start: f32, end: f32, source_time: f32) -> Option<f32> {
        let time = start + (source_time - self.trim) / self.speed;
        ((self.trim..self.trim + self.source_len()).contains(&source_time)
            && (start..end).contains(&time))
        .then_some(time)
    }
    pub fn split(&self, elapsed: f32) -> (Self, Self) {
        let used = (elapsed * self.speed).clamp(0.0, self.source_len());
        let mut a = self.clone();
        a.used = used;
        let mut b = self.clone();
        let source_end = self.trim + self.source_len();
        b.trim = (self.trim + used).min((source_end - 0.0001).max(self.trim));
        b.used = (source_end - b.trim).max(0.0001);
        (a, b)
    }
}
/// Capture bounded process output, honouring cancellation/deadline and always reaping children.
fn capture(
    mut command: Command,
    max: usize,
    cancel: &AtomicBool,
) -> anyhow::Result<(Vec<u8>, String)> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("Could not start FFmpeg")?;
    let stdout = child.stdout.take().context("Missing decoder output")?;
    let stderr = child.stderr.take().context("Missing decoder diagnostics")?;
    let (tx, rx) = std::sync::mpsc::channel();
    let reader = std::thread::spawn(move || {
        let mut bytes = vec![];
        let result = stdout.take(max as u64 + 1).read_to_end(&mut bytes);
        let _ = tx.send(result.map(|_| bytes));
    });
    let errors = std::thread::spawn(move || {
        let mut bytes = vec![];
        let _ = stderr.take(65536).read_to_end(&mut bytes);
        String::from_utf8_lossy(&bytes).into_owned()
    });
    let deadline = Instant::now() + Duration::from_secs(30);
    let result = loop {
        if cancel.load(Ordering::Relaxed) {
            break Err(anyhow::anyhow!("Video decoding cancelled"));
        }
        if Instant::now() >= deadline {
            break Err(anyhow::anyhow!("Video decoding timed out"));
        }
        match rx.recv_timeout(Duration::from_millis(20)) {
            Ok(Ok(bytes)) if bytes.len() <= max => break Ok(bytes),
            Ok(Ok(_)) => break Err(anyhow::anyhow!("Video decoder output exceeds limit")),
            Ok(Err(error)) => break Err(error.into()),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                break Err(anyhow::anyhow!("Decoder reader stopped"));
            }
            Err(_) => {}
        }
    };
    if result.is_err() {
        let _ = child.kill();
    }
    // A bounded reader can finish before the process; poll rather than blocking cancellation.
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Err(_) => {
                let _ = child.kill();
                break child.wait().ok();
            }
            Ok(None) => {
                if cancel.load(Ordering::Relaxed) || Instant::now() >= deadline {
                    let _ = child.kill();
                    break child.wait().ok();
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    };
    let _ = reader.join();
    let stderr = errors.join().unwrap_or_default();
    let bytes = result?;
    if cancel.load(Ordering::Relaxed) {
        bail!("Video decoding cancelled");
    }
    if !status.is_some_and(|s| s.success()) {
        bail!("FFmpeg could not decode video: {}", stderr.trim());
    }
    Ok((bytes, stderr))
}
pub fn decode_frame(
    path: &Path,
    time: f32,
    max_side: u32,
    cancel: &AtomicBool,
) -> anyhow::Result<image::RgbaImage> {
    if !time.is_finite() || time < 0.0 {
        bail!("Invalid video timestamp");
    }
    let max_side = max_side.clamp(16, 2048);
    let micros = (f64::from(time) * 1_000_000.0).round_ties_even();
    // Move the requested instant to zero before selecting one frame. Upward rounding
    // holds the latest presentation at or before zero without a high-rate resample.
    let mut command = crate::export::ffmpeg_command(crate::export::ffmpeg_path());
    command.args(["-hide_banner","-loglevel","error","-copyts","-start_at_zero","-noaccurate_seek","-ss",&format!("{time:.6}"),"-protocol_whitelist", "file,pipe,fd", "-i"]).arg(path)
        .args(["-map","0:v:0","-an","-sn","-vf",&format!("tpad=stop_mode=clone:stop=1,settb=AVTB,setpts=PTS-{micros:.0},fps=fps=1:start_time=0:round=up,scale=w='min({max_side},iw)':h='min({max_side},ih)':force_original_aspect_ratio=decrease"),"-frames:v","1","-f","image2pipe","-c:v","pam","-pix_fmt","rgba","-"]);
    let (bytes, _) = capture(command, 32 * 1024 * 1024, cancel)?;
    if bytes.is_empty() {
        bail!("No video frame at {time:.3}s");
    }
    // PAM carries dimensions and straight alpha without requiring a PNG/zlib-enabled FFmpeg.
    let image = image::load_from_memory_with_format(&bytes, image::ImageFormat::Pnm)?.into_rgba8();
    if image.width() > max_side || image.height() > max_side {
        bail!("Decoder exceeded image dimensions");
    }
    Ok(image)
}

#[cfg(any(target_os = "macos", windows))]
pub(crate) fn presentation_times(
    path: &Path,
    limit: usize,
    range: Option<[i64; 2]>,
    cancel: &AtomicBool,
) -> anyhow::Result<Vec<i64>> {
    let mut command = crate::export::ffmpeg_command(crate::export::ffmpeg_path());
    command.args([
        "-hide_banner",
        "-loglevel",
        "error",
        "-copyts",
        "-start_at_zero",
    ]);
    let mut filter = "settb=AVTB".to_string();
    if let Some([start, end]) = range {
        anyhow::ensure!(
            (0..=end).contains(&start) && end <= 86_400_000_000,
            "Video trim is outside the supported presentation time range"
        );
        command.args(["-noaccurate_seek", "-ss", &format!("{start}us")]);
        filter.push_str(&format!(",select='gt(pts,{start})'"));
    }
    command
        .args(["-protocol_whitelist", "file,pipe,fd", "-protocol_whitelist", "file,pipe,fd", "-i"])
        .arg(path)
        .args(["-map", "0:v:0", "-an", "-sn", "-vf", &filter]);
    if let Some([_, end]) = range {
        command.args(["-to", &format!("{}us", end + 1)]);
    }
    command.args([
        "-fps_mode",
        "passthrough",
        "-enc_time_base",
        "1:1000000",
        "-frames:v",
        &(limit + 1).to_string(),
        "-c:v",
        "rawvideo",
        "-f",
        "framecrc",
        "-",
    ]);
    let (bytes, _) = capture(command, 1024 * 1024, cancel)?;
    let listing = std::str::from_utf8(&bytes)?;
    anyhow::ensure!(
        listing
            .lines()
            .any(|line| line.trim() == "#tb 0: 1/1000000"),
        "Video presentation timebase is unavailable"
    );
    let mut times: Vec<i64> = listing
        .lines()
        .filter(|line| !line.starts_with('#') && !line.is_empty())
        .map(|line| -> anyhow::Result<i64> {
            let time: i64 = line
                .split(',')
                .nth(2)
                .context("Missing video presentation timestamp")?
                .trim()
                .parse()?;
            anyhow::ensure!(
                time.unsigned_abs() <= 86_400_000_000,
                "Video presentation time is out of range"
            );
            Ok(time)
        })
        .collect::<anyhow::Result<_>>()?;
    if let Some([start, end]) = range {
        times.retain(|&time| time <= end);
        // A trim can start between presentations, where the preceding frame is still held.
        times.insert(0, start);
    }
    anyhow::ensure!(
        (1..=limit).contains(&times.len()),
        "Preparing people masks supports up to {limit} source frames"
    );
    anyhow::ensure!(
        times.windows(2).all(|pair| pair[0] < pair[1]),
        "Video presentation timestamps are not strictly increasing"
    );
    Ok(times)
}

/// Include source size/mtime so replacing a file invalidates decoded frames.
pub fn frame_key(path: &Path, time: f32) -> String {
    let stamp = std::fs::metadata(path)
        .ok()
        .map(|m| (m.len(), m.modified().ok()));
    format!("{:?}:{stamp:?}:{}", path, time.to_bits())
}

fn rendered_key(path: &Path, time: f32, people_matte: bool, prepared: Option<&Sequence>) -> String {
    match (people_matte, prepared) {
        (true, Some(sequence)) => format!(
            "people:{}:{}",
            sequence.id,
            frame_key(path, sequence.sample_time(time))
        ),
        (true, None) => format!("people:{}", frame_key(path, time)),
        (false, _) => frame_key(path, time),
    }
}

pub(crate) fn check_export_backend(project: &crate::project::Project) -> anyhow::Result<()> {
    if !crate::person_matte::available()
        && project.layers.iter().enumerate().any(|(i, layer)| {
            let crate::project::Layer::Overlay {
                media, start, end, ..
            } = layer
            else {
                return false;
            };
            media.video_people_matte
                && media.video.as_ref().is_some_and(|video| {
                    let first = video.source_time(*start, start.max(0.0));
                    let last = video.source_time(*start, end.min(project.duration));
                    !media
                        .prepared_people_matte
                        .as_ref()
                        .is_some_and(|sequence| sequence.covers(first) && sequence.covers(last))
                })
                && !project.hidden(i)
                && *end > 0.0
                && *start < *end
                && *start < project.duration
        })
    {
        bail!("{}", crate::person_matte::VIDEO_UNAVAILABLE);
    }
    Ok(())
}

#[derive(Clone)]
struct Request {
    key: String,
    source: String,
    path: PathBuf,
    time: f32,
    people_matte: bool,
    prepared: Option<std::sync::Arc<Sequence>>,
}

type Decoded = (image::RgbaImage, Option<Verification>);

impl Request {
    fn decode(
        &self,
        previous: Option<&Verification>,
        cancel: &AtomicBool,
    ) -> anyhow::Result<Decoded> {
        if self.people_matte && self.prepared.is_none() && !crate::person_matte::available() {
            bail!("{}", crate::person_matte::VIDEO_UNAVAILABLE);
        }
        let proof = self
            .prepared
            .as_ref()
            .map(|sequence| sequence.verify_source(&self.path, previous, cancel))
            .transpose()?;
        let time = self
            .prepared
            .as_ref()
            .map_or(self.time, |sequence| sequence.sample_time(self.time));
        let mut image = decode_frame(&self.path, time, 2048, cancel)?;
        if self.people_matte {
            if cancel.load(Ordering::Relaxed) {
                bail!("Video decode cancelled");
            }
            if let Some(sequence) = &self.prepared {
                sequence.apply(self.time, &mut image)?;
                anyhow::ensure!(
                    proof
                        .as_ref()
                        .is_some_and(|proof| proof.is_current(&self.path)),
                    "Video changed while reading the prepared people masks"
                );
            } else {
                crate::person_matte::apply_to_video(&mut image)
                    .context("Could not mask people in video")?;
            }
            if cancel.load(Ordering::Relaxed) {
                bail!("Video decode cancelled");
            }
        }
        Ok((image, proof))
    }
}

fn requests(project: &crate::project::Project, time: f32) -> anyhow::Result<Vec<Request>> {
    let mut out = vec![];
    for (index, layer) in project.layers.iter().enumerate() {
        if project.hidden(index)
            || (project
                .meta
                .get(index)
                .is_some_and(|m| m.model_attachment.is_some())
                && !crate::model_attachment::content_spans(project, index)
                    .iter()
                    .any(|[s, e]| time >= *s && time < *e))
        {
            continue;
        }
        let (start, end) = crate::timeline::span(layer, project.duration);
        if time < start || time > end || (time == end && end < project.duration) {
            continue;
        }
        let video_frame = match layer {
            crate::project::Layer::Region(region) => {
                crate::region_media::active_video(region, time)
                    .map(|card| (&card.video, card.source_time(start, time), false, None))
            }
            crate::project::Layer::Overlay { media, .. } if time < end => {
                media.video.as_ref().map(|v| {
                    (
                        v,
                        v.source_time(start, time),
                        media.video_people_matte,
                        media.prepared_people_matte.as_ref(),
                    )
                })
            }
            crate::project::Layer::Template { content, .. }
                if content.variant == crate::templates::Variant::History =>
            {
                let clock = project
                    .meta
                    .get(index)
                    .and_then(|m| m.animation_span)
                    .unwrap_or([start, end]);
                content
                    .history
                    .as_ref()
                    .and_then(|h| h.active_video().zip(h.video_time(clock[0], time)))
                    .map(|(v, time)| (v, time, false, None))
            }
            _ => None,
        };
        if let Some((video, time, people_matte, prepared)) = video_frame {
            let prepared = prepared.filter(|sequence| people_matte && sequence.covers(time));
            let key = rendered_key(
                &video.path,
                time,
                people_matte,
                prepared.map(std::sync::Arc::as_ref),
            );
            if !out.iter().any(|request: &Request| request.key == key) {
                out.push(Request {
                    key,
                    source: rendered_key(
                        &video.path,
                        0.0,
                        people_matte,
                        prepared.map(std::sync::Arc::as_ref),
                    ),
                    path: video.path.clone(),
                    time,
                    people_matte,
                    prepared: prepared.cloned(),
                });
            }
        }
    }
    if out.len() > 8 {
        bail!("At most eight distinct video frames can be visible at once");
    }
    Ok(out)
}
struct ReadyFrame {
    source: String,
    time: f32,
    image: std::sync::Arc<image::RgbaImage>,
}
struct Job {
    request: Request,
    cancel: std::sync::Arc<AtomicBool>,
    work: std::thread::JoinHandle<anyhow::Result<Decoded>>,
}
/// One active video worker and eight resident <=2048px frame variants per scene context.
#[derive(Default)]
pub struct Cache {
    ready: std::collections::HashMap<String, ReadyFrame>,
    errors: std::collections::HashMap<String, String>,
    proofs: std::collections::HashMap<String, Verification>,
    job: Option<Job>,
    pub error: Option<String>,
    next: usize,
}
impl Cache {
    fn complete(&mut self, request: &Request, (image, proof): Decoded, wanted: &[Request]) {
        if let Some(proof) = proof {
            self.proofs.insert(request.source.clone(), proof);
        }
        self.insert(request, image, wanted);
    }

    fn insert(&mut self, request: &Request, image: image::RgbaImage, wanted: &[Request]) {
        if self.ready.len() >= 8
            && let Some(key) = self
                .ready
                .keys()
                .find(|key| !wanted.iter().any(|r| r.key == **key))
                .cloned()
        {
            self.ready.remove(&key);
        }
        if self.ready.len() < 8 || self.ready.contains_key(&request.key) {
            self.ready.insert(
                request.key.clone(),
                ReadyFrame {
                    source: request.source.clone(),
                    time: request.time,
                    image: std::sync::Arc::new(image),
                },
            );
        }
    }
    pub fn prepare(&mut self, project: &crate::project::Project, time: f32) -> bool {
        let wanted = match requests(project, time) {
            Ok(w) => w,
            Err(e) => {
                self.error = Some(e.to_string());
                return false;
            }
        };
        self.ready
            .retain(|_, frame| wanted.iter().any(|r| r.source == frame.source));
        self.errors
            .retain(|source, _| wanted.iter().any(|r| &r.source == source));
        self.proofs
            .retain(|source, _| wanted.iter().any(|r| &r.source == source));
        if let Some(job) = &self.job
            && !wanted.iter().any(|r| {
                r.source == job.request.source
                    && (job.request.people_matte || (r.time - job.request.time).abs() < 0.5)
            })
        {
            job.cancel.store(true, Ordering::Relaxed);
        }
        if self.job.as_ref().is_some_and(|job| job.work.is_finished()) {
            let job = self.job.take().unwrap();
            let result = job.work.join();
            if !job.cancel.load(Ordering::Relaxed)
                && wanted.iter().any(|r| r.source == job.request.source)
            {
                match result {
                    Ok(Ok(decoded)) => self.complete(&job.request, decoded, &wanted),
                    Ok(Err(e)) => {
                        self.errors.insert(job.request.source, e.to_string());
                    }
                    Err(_) => {
                        self.errors
                            .insert(job.request.source, "Video decoder worker stopped".into());
                    }
                }
            }
        }
        if self.job.is_none()
            && let Some(request) = wanted
                .iter()
                .cycle()
                .skip(self.next)
                .take(wanted.len())
                .find(|r| !self.ready.contains_key(&r.key) && !self.errors.contains_key(&r.source))
                .cloned()
        {
            self.next = if wanted.is_empty() {
                0
            } else {
                (self.next + 1) % wanted.len()
            };
            let cancel = std::sync::Arc::new(AtomicBool::new(false));
            let flag = cancel.clone();
            let copy = request.clone();
            let proof = self.proofs.get(&request.source).cloned();
            let work = std::thread::spawn(move || copy.decode(proof.as_ref(), &flag));
            self.job = Some(Job {
                request,
                cancel,
                work,
            });
        }
        self.error = self.errors.values().next().cloned();
        self.job.is_some()
    }
    pub fn frame(
        &self,
        path: &Path,
        time: f32,
        people_matte: bool,
        prepared: Option<&Sequence>,
    ) -> Option<(String, std::sync::Arc<image::RgbaImage>)> {
        let prepared = prepared.filter(|sequence| people_matte && sequence.covers(time));
        let key = rendered_key(path, time, people_matte, prepared);
        self.ready
            .get(&key)
            .map(|frame| (key, frame.image.clone()))
            .or_else(|| {
                let source = rendered_key(path, 0.0, people_matte, prepared);
                self.ready
                    .iter()
                    .filter(|(_, frame)| frame.source == source)
                    .min_by(|(_, a), (_, b)| {
                        (a.time - time).abs().total_cmp(&(b.time - time).abs())
                    })
                    .map(|(key, frame)| (key.clone(), frame.image.clone()))
            })
    }
    /// Export never substitutes a stale preview frame. Missing/failed frames fail the export.
    pub fn ensure(
        &mut self,
        project: &crate::project::Project,
        time: f32,
        cancel: &AtomicBool,
    ) -> anyhow::Result<()> {
        if let Some(job) = self.job.take() {
            job.cancel.store(true, Ordering::Relaxed);
            let _ = job.work.join();
        }
        let wanted = requests(project, time)?;
        self.proofs
            .retain(|source, _| wanted.iter().any(|r| &r.source == source));
        self.ready
            .retain(|key, _| wanted.iter().any(|r| &r.key == key));
        for request in &wanted {
            if cancel.load(Ordering::Relaxed) {
                bail!("Video export cancelled");
            }
            if !self.ready.contains_key(&request.key) {
                let decoded = request
                    .decode(self.proofs.get(&request.source), cancel)
                    .with_context(|| {
                        format!("{} at {:.3}s", request.path.display(), request.time)
                    })?;
                self.complete(request, decoded, &wanted);
            }
        }
        self.errors.clear();
        self.error = None;
        Ok(())
    }
}
impl Drop for Cache {
    fn drop(&mut self) {
        if let Some(job) = self.job.take() {
            job.cancel.store(true, Ordering::Relaxed);
            let _ = job.work.join();
        }
    }
}

pub struct Imported {
    pub clip: VideoClip,
    pub poster: String,
    pub aspect: f32,
}
/// Read packet timing without decoding the whole movie; timestamps are normalized by FFmpeg.
pub fn import(path: &Path, cancel: &AtomicBool) -> anyhow::Result<Imported> {
    let (fingerprint, stamp) = crate::media_source::Fingerprint::verified(path, cancel)?;
    let mut command = crate::export::ffmpeg_command(crate::export::ffmpeg_path());
    command
        .args(["-hide_banner", "-loglevel", "info", "-protocol_whitelist", "file,pipe,fd", "-i"])
        .arg(path)
        .args([
            "-map", "0:v:0", "-an", "-sn", "-c:v", "copy", "-f", "framecrc", "-", "-nostats",
        ]);
    let (packets, info) = capture(command, 32 * 1024 * 1024, cancel)?;
    let packets = String::from_utf8_lossy(&packets);
    let base = packets
        .lines()
        .find_map(|line| line.strip_prefix("#tb 0: "))
        .context("Missing video time base")?;
    let (num, den) = base
        .trim()
        .split_once('/')
        .context("Invalid video time base")?;
    let scale = num.trim().parse::<f64>()? / den.trim().parse::<f64>()?;
    let duration = packets
        .lines()
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| {
            let parts: Vec<_> = line.split(',').map(str::trim).collect();
            Some(
                (parts.get(2)?.parse::<i64>().ok()? + parts.get(3)?.parse::<i64>().ok()?) as f64
                    * scale,
            )
        })
        .fold(0.0, f64::max);
    if duration <= 0.0 {
        bail!("Could not determine video duration");
    }
    let image = decode_frame(path, 0.0, 2048, cancel)?;
    let aspect = image.height() as f32 / image.width() as f32;
    let mut bytes = std::io::Cursor::new(vec![]);
    image.write_to(&mut bytes, image::ImageFormat::Png)?;
    use base64::Engine as _;
    if !stamp.matches(path) {
        bail!("Video changed during import; retry with a stable file");
    }
    Ok(Imported {
        clip: VideoClip {
            path: path.to_path_buf(),
            duration: duration as f32,
            fingerprint: Some(fingerprint.clone()),
            verification: Some(crate::media_source::Verification::from_checked(
                path,
                fingerprint,
                stamp,
            )),
            has_audio: info.contains("Audio:"),
            ..Default::default()
        },
        poster: base64::engine::general_purpose::STANDARD.encode(bytes.into_inner()),
        aspect,
    })
}
pub struct ImportJob {
    cancel: std::sync::Arc<AtomicBool>,
    work: Option<std::thread::JoinHandle<anyhow::Result<Imported>>>,
}
impl ImportJob {
    pub fn start(path: PathBuf) -> Self {
        let cancel = std::sync::Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        Self {
            cancel,
            work: Some(std::thread::spawn(move || import(&path, &flag))),
        }
    }
    pub fn poll(&mut self) -> Option<anyhow::Result<Imported>> {
        if self.work.as_ref().is_some_and(|job| job.is_finished()) {
            Some(
                self.work
                    .take()
                    .unwrap()
                    .join()
                    .unwrap_or_else(|_| Err(anyhow::anyhow!("Video import worker stopped"))),
            )
        } else {
            None
        }
    }
}
impl Drop for ImportJob {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        if let Some(work) = self.work.take() {
            let _ = work.join();
        }
    }
}
#[cfg(test)]
#[path = "video_people_tests.rs"]
mod people_tests;

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    #[test]
    fn splitting_a_frozen_tail_keeps_the_last_source_frame() {
        let clip = VideoClip {
            duration: 10.0,
            trim: 2.0,
            used: 2.0,
            ..Default::default()
        };
        let (_, after) = clip.split(3.0);
        assert!((clip.source_time(0.0, 3.5) - after.source_time(3.0, 3.5)).abs() < 0.0002);
        assert!(after.source_time(3.0, 3.5) < 4.0);
    }

    #[test]
    fn unmuted_video_audio_uses_the_same_trim_rate_and_visibility() {
        let mut layer =
            crate::project::Layer::new_overlay([0.0, 0.0], String::new(), 1.0, "AV".into(), 10.0);
        if let crate::project::Layer::Overlay {
            media, start, end, ..
        } = &mut layer
        {
            *start = 1.0;
            *end = 3.0;
            media.video = Some(VideoClip {
                path: "av.mp4".into(),
                duration: 10.0,
                trim: 2.0,
                used: 6.0,
                speed: 2.0,
                volume: 0.35,
                muted: false,
                has_audio: true,
                ..Default::default()
            });
        }
        let mut project = crate::project::Project {
            layers: vec![layer],
            ..Default::default()
        };
        let clips = project.playback_audio();
        assert_eq!(clips.len(), 1);
        assert_eq!(clips[0].play_len(), 2.0);
        assert_eq!(clips[0].source_time(2.0), 4.0);
        assert_eq!(clips[0].volume, 0.35);
        if let crate::project::Layer::Overlay { media, .. } = &mut project.layers[0] {
            let video = media.video.as_mut().unwrap();
            video.muted = true;
            let extracted = video.timeline_audio("AV", 1., 3., [1., 3.]).unwrap();
            assert_eq!(extracted, clips[0]);
        }
        assert!(project.playback_audio().is_empty());
        let old: VideoClip =
            serde_json::from_str(r#"{"path":"old.mp4","has_audio":true}"#).unwrap();
        assert_eq!(old.volume, 1.0);
        assert!(serde_json::to_value(old).unwrap().get("volume").is_none());
    }

    #[test]
    fn timeline_split_video_keeps_source_time() {
        let mut layer = crate::project::Layer::new_overlay(
            [0.0, 0.0],
            String::new(),
            1.0,
            "Video".into(),
            10.0,
        );
        if let crate::project::Layer::Overlay {
            media, start, end, ..
        } = &mut layer
        {
            *start = 0.0;
            *end = 3.0;
            media.video = Some(VideoClip {
                duration: 10.0,
                trim: 2.0,
                used: 6.0,
                speed: 2.0,
                volume: 1.4,
                ..Default::default()
            });
        }
        let project = crate::project::Project {
            layers: vec![layer],
            ..Default::default()
        };
        let (_, after) = crate::timeline::split(&project, 0, 1.5).unwrap();
        let crate::project::Layer::Overlay { media, start, .. } = after else {
            panic!()
        };
        let after = media.video.unwrap();
        assert_eq!(after.source_time(start, 2.0), 6.0);
        assert_eq!(after.volume, 1.4);
    }
    #[test]
    #[ignore = "requires FFmpeg"]
    fn export_cache_rejects_missing_video_instead_of_stale_image() {
        let mut layer = crate::project::Layer::new_overlay(
            [0.0, 0.0],
            String::new(),
            1.0,
            "Missing".into(),
            1.0,
        );
        if let crate::project::Layer::Overlay { media, .. } = &mut layer {
            media.video = Some(VideoClip {
                path: "/missing/omv-video.mp4".into(),
                ..Default::default()
            });
        }
        let project = crate::project::Project {
            layers: vec![layer],
            ..Default::default()
        };
        let mut cache = Cache::default();
        assert!(
            cache
                .ensure(&project, 0.5, &AtomicBool::new(false))
                .is_err()
        );
    }

    #[test]
    fn video_overlay_roundtrip_and_portable_bundle() {
        let dir = std::env::temp_dir().join(format!("omv-video-bundle-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let source = dir.join("clip.mp4");
        std::fs::write(&source, b"fixture").unwrap();
        let mut layer = crate::project::Layer::new_overlay(
            [0.0, 0.0],
            String::new(),
            1.0,
            "Video".into(),
            10.0,
        );
        if let crate::project::Layer::Overlay { media, .. } = &mut layer {
            media.video = Some(VideoClip {
                path: source,
                duration: 2.0,
                volume: 1.6,
                ..Default::default()
            });
        }
        let project = crate::project::Project {
            layers: vec![layer],
            ..Default::default()
        };
        let destination = dir.join("bundle/project.omv.json");
        crate::assets::bundle(&project, &destination).unwrap();
        let loaded = crate::project::load(&destination).unwrap();
        let crate::project::Layer::Overlay { media, .. } = &loaded.layers[0] else {
            panic!()
        };
        let clip = media.video.as_ref().unwrap();
        assert!(clip.path.exists());
        assert!(clip.asset_ref.is_some());
        assert_eq!(clip.volume, 1.6);
        crate::project::save(&loaded, &destination).unwrap();
        let json = std::fs::read_to_string(&destination).unwrap();
        assert!(!json.contains(&dir.to_string_lossy().to_string()));
        std::fs::rename(dir.join("bundle"), dir.join("moved")).unwrap();
        std::fs::remove_file(dir.join("clip.mp4")).unwrap();
        let moved = dir.join("moved/project.omv.json");
        let loaded = crate::project::load(&moved).unwrap();
        crate::project::save(&loaded, &moved).unwrap();
        std::fs::rename(dir.join("moved"), dir.join("moved-again")).unwrap();
        let loaded = crate::project::load(&dir.join("moved-again/project.omv.json")).unwrap();
        let crate::project::Layer::Overlay { media, .. } = &loaded.layers[0] else {
            panic!()
        };
        let clip = media.video.as_ref().unwrap();
        assert!(clip.path.exists());
        assert_eq!(clip.volume, 1.6);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "requires FFmpeg"]
    fn running_video_decode_can_be_cancelled() {
        let mut command = crate::export::ffmpeg_command(crate::export::ffmpeg_path());
        command.args(["-v", "error", "-re", "-f", "lavfi", "-i", "color=s=32x32:r=1",
                      "-f", "rawvideo", "-"]);
        let flag = std::sync::Arc::new(AtomicBool::new(false));
        let cancel = flag.clone();
        let worker = std::thread::spawn(move || capture(command, 1024 * 1024, &cancel));
        std::thread::sleep(Duration::from_millis(150));
        flag.store(true, Ordering::Relaxed);
        let error = worker.join().unwrap().unwrap_err();
        assert!(error.to_string().contains("cancelled"), "{error}");
    }

    #[cfg(unix)]
    #[test]
    #[ignore = "requires FFmpeg and mkfifo"]
    fn blocked_video_decode_can_be_cancelled() {
        let file = std::env::temp_dir().join(format!("omv-video-fifo-{}", std::process::id()));
        assert!(
            Command::new("mkfifo")
                .arg(&file)
                .status()
                .unwrap()
                .success()
        );
        let flag = std::sync::Arc::new(AtomicBool::new(false));
        let cancel = flag.clone();
        let source = file.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            tx.send(decode_frame(&source, 0.0, 80, &cancel)).unwrap();
        });
        std::thread::sleep(Duration::from_millis(100));
        flag.store(true, Ordering::Relaxed);
        assert!(rx.recv_timeout(Duration::from_secs(3)).unwrap().is_err());
        worker.join().unwrap();
        std::fs::remove_file(file).unwrap();
    }

    #[test]
    #[ignore = "requires FFmpeg with the platform H.264 encoder"]
    fn rotation_metadata_is_applied_before_scaling() {
        let base = std::env::temp_dir().join(format!("omv-rotation-{}.mp4", std::process::id()));
        let rotated = base.with_extension("rotated.mp4");
        assert!(
            Command::new(crate::export::ffmpeg_path())
                .args([
                    "-v",
                    "error",
                    "-y",
                    "-f",
                    "lavfi",
                    "-protocol_whitelist", "file,pipe,fd", "-i",
                    "testsrc2=s=160x100:r=10:d=1",
                    "-c:v",
                    crate::export::MP4_ENCODER,
                ])
                .arg(&base)
                .status()
                .unwrap()
                .success()
        );
        assert!(
            Command::new(crate::export::ffmpeg_path())
                .args(["-v", "error", "-y", "-display_rotation:v:0", "90", "-protocol_whitelist", "file,pipe,fd", "-i"])
                .arg(&base)
                .args(["-c", "copy"])
                .arg(&rotated)
                .status()
                .unwrap()
                .success()
        );
        let imported = import(&rotated, &AtomicBool::new(false)).unwrap();
        assert!(
            (imported.clip.duration - 1.0).abs() < 0.01,
            "H264 reordered duration: {}",
            imported.clip.duration
        );
        let image = decode_frame(&rotated, 0.2, 80, &AtomicBool::new(false)).unwrap();
        assert_eq!(image.dimensions(), (50, 80));
        std::fs::remove_file(base).unwrap();
        std::fs::remove_file(rotated).unwrap();
    }
    #[test]
    fn video_values_normalize_and_source_changes_invalidate_key() {
        let mut clip = VideoClip {
            duration: f32::NAN,
            speed: 0.0,
            trim: 100.0,
            used: -1.0,
            volume: f32::NAN,
            ..Default::default()
        };
        clip.normalize();
        assert_eq!(clip.speed, 0.25);
        assert_eq!(clip.volume, 1.0);
        clip.volume = 100.;
        clip.normalize();
        assert_eq!(clip.volume, 2.0);
        assert!(clip.trim < clip.duration);
        let file = std::env::temp_dir().join(format!("omv-frame-key-{}", std::process::id()));
        std::fs::write(&file, b"a").unwrap();
        let a = frame_key(&file, 0.0);
        std::fs::write(&file, b"bb").unwrap();
        assert_ne!(a, frame_key(&file, 0.0));
        std::fs::remove_file(file).unwrap();
    }

    #[test]
    #[ignore = "requires FFmpeg"]
    fn variable_rate_holds_the_current_frame_before_a_gap() {
        let file = std::env::temp_dir().join(format!("omv-vfr-{}.mkv", std::process::id()));
        assert!(
            Command::new(crate::export::ffmpeg_path())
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
                    "-filter_complex",
                    "[0:v][1:v]concat=n=2:v=1:a=0,select='not(mod(n,5))'[v]",
                    "-map",
                    "[v]",
                    "-fps_mode",
                    "vfr",
                    "-output_ts_offset",
                    "5",
                    "-c:v",
                    "ffv1"
                ])
                .arg(&file)
                .status()
                .unwrap()
                .success()
        );
        for (time, red) in [(0.99, true), (1.01, false), (0.51, true)] {
            let image = decode_frame(&file, time, 160, &AtomicBool::new(false)).unwrap();
            let p = image.get_pixel(10, 10);
            assert_eq!(p[0] > p[2], red, "{time}: {p:?}");
        }
        std::fs::remove_file(file).unwrap();
    }

    #[test]
    fn source_clock_clamps_to_trimmed_interval() {
        let clip = VideoClip {
            path: "clip.mp4".into(),
            duration: 8.0,
            trim: 2.0,
            used: 4.0,
            speed: 2.0,
            ..Default::default()
        };
        assert_eq!(clip.source_time(10.0, 11.0), 4.0);
        assert_eq!(clip.play_len(), 2.0);
        assert_eq!(clip.source_time(10.0, 9.0), 2.0);
        assert!(clip.source_time(10.0, 20.0) < 6.0);
        assert_eq!(clip.scene_time(10.0, 14.0, 4.0), Some(11.0));
        assert_eq!(clip.scene_time(10.0, 14.0, 2.0), Some(10.0));
        assert_eq!(clip.scene_time(10.0, 14.0, 1.99), None);
        assert_eq!(clip.scene_time(10.0, 14.0, 6.0), None);
        assert_eq!(clip.scene_time(10.0, 11.0, 4.0), None);
        assert_eq!(clip.scene_time(10.0, 14.0, f32::NAN), None);
    }
    #[test]
    fn split_preserves_source_clock() {
        let clip = VideoClip {
            duration: 10.0,
            trim: 2.0,
            used: 6.0,
            speed: 2.0,
            ..Default::default()
        };
        let (a, b) = clip.split(1.5);
        assert_eq!(a.used, 3.0);
        assert_eq!(b.trim, 5.0);
        assert_eq!(b.used, 3.0);
        assert_eq!(clip.source_time(0.0, 2.0), b.source_time(1.5, 2.0));
        assert_eq!(a.scene_time(0.0, 1.5, 5.0), None);
        assert_eq!(b.scene_time(1.5, 3.0, 5.0), Some(1.5));
    }
    #[test]
    #[ignore = "requires FFmpeg"]
    fn generated_clip_seeks_backwards_and_obeys_size_limit() {
        let file = std::env::temp_dir().join(format!("omv-video-{}.mkv", std::process::id()));
        assert!(
            Command::new(crate::export::ffmpeg_path())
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
                    "-filter_complex",
                    "[0:v][1:v]concat=n=2:v=1:a=0[v]",
                    "-map",
                    "[v]",
                    "-c:v",
                    "ffv1"
                ])
                .arg(&file)
                .status()
                .unwrap()
                .success()
        );
        let cancel = AtomicBool::new(false);
        let imported = import(&file, &cancel).unwrap();
        assert!(
            (imported.clip.duration - 2.0).abs() < 0.11,
            "duration {}",
            imported.clip.duration
        );
        assert!(!imported.clip.has_audio);
        assert!(!imported.poster.is_empty());
        for (time, red) in [(0.2, true), (1.2, false), (0.2, true)] {
            let image = decode_frame(&file, time, 80, &cancel).unwrap();
            assert!(image.width() <= 80 && image.height() <= 80);
            let p = image.get_pixel(10, 10);
            assert_eq!(p[0] > p[2], red, "{time}: {p:?}");
        }
        std::fs::remove_file(file).unwrap();
    }
}
