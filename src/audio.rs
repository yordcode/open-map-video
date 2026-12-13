//! Editor audio preview. ffmpeg decodes each clip once to 48 kHz stereo f32 (so every format export
//! accepts also previews); rodio plays the clips that overlap the playhead while the timeline plays.
use crate::export::{ffmpeg_command, ffmpeg_path};
use crate::project::AudioClip;
use rodio::{ChannelCount, MixerDeviceSink, Player, Sample, SampleRate, Source};
use std::collections::HashMap;
use std::io::Read;
use std::num::NonZero;
use std::path::{Path, PathBuf};
#[cfg(test)]
use std::process::Command;
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

const RATE: u32 = 48_000;
const CH: usize = 2;
/// playhead jumps larger than this (scrub, seek) restart the audio
const RESYNC: f32 = 0.25;

/// Decoded clip: interleaved stereo samples.
pub(crate) type Pcm = Arc<[Sample]>;

enum Decoded {
    Ready(Pcm, Peaks),
    Failed,
}

/// Waveform envelope for the timeline: the loudest sample in each bucket of `secs` seconds.
pub struct Peaks {
    pub max: Vec<f32>,
    pub secs: f32,
}

fn peaks(pcm: &[Sample]) -> Peaks {
    let frames = pcm.len() / CH;
    let per = frames.div_ceil(2000).max(1);
    let max = pcm
        .chunks(per * CH)
        .map(|b| b.iter().fold(0.0f32, |m, s| m.max(s.abs())))
        .collect();
    Peaks {
        max,
        secs: per as f32 / RATE as f32,
    }
}

/// Shared source trim/tempo stage for preview and export. atempo's 0.5..2 range is chained.
pub fn sample_index(seconds: f32) -> usize {
    (seconds.max(0.0) as f64 * RATE as f64).round() as usize
}

pub fn source_filter(clip: &AudioClip) -> String {
    let mut filter = format!(
        "aresample=48000,aformat=sample_fmts=flt:channel_layouts=stereo,atrim=start_sample={}:end_sample={},asetpts=PTS-STARTPTS",
        sample_index(clip.trim),
        sample_index(clip.trim) + sample_index(clip.source_len())
    );
    let mut speed = clip.speed;
    while speed > 2.0 {
        filter.push_str(",atempo=2.000000");
        speed /= 2.0;
    }
    while speed < 0.5 {
        filter.push_str(",atempo=0.500000");
        speed *= 2.0;
    }
    if (speed - 1.0).abs() > f32::EPSILON {
        filter.push_str(&format!(",atempo={speed:.6}"));
    }
    if clip.speed != 1.0 {
        // atempo can add or omit a fraction of a second. Fit the shared PCM to
        // the timeline before applying fades or seeking.
        let len = sample_index(clip.play_len());
        filter.push_str(&format!(",apad=whole_len={len},atrim=end_sample={len}"));
    }
    filter
}

/// Clip envelope and scene delay use the same frame indices as preview.
pub fn output_filter(c: &AudioClip) -> String {
    let len = sample_index(c.play_len());
    let fade_in = sample_index(c.fade_in.min(c.play_len()));
    let fade_out = sample_index(c.fade_out.min(c.play_len()));
    let mut chain = source_filter(c);
    if fade_in > 0 {
        chain += &format!(",afade=t=in:ss=0:ns={fade_in}");
    }
    if fade_out > 0 {
        chain += &format!(
            ",afade=t=out:ss={}:ns={fade_out}",
            len.saturating_sub(fade_out)
        );
    }
    format!(
        "{chain},adelay={}S:all=1,volume={:.6}",
        sample_index(c.start),
        c.volume
    )
}

#[cfg(test)]
fn decode_filtered(path: &Path, filter: Option<&str>) -> Option<Pcm> {
    decode_cancelable(path, filter, &AtomicBool::new(false))
}

fn decode_cancelable(path: &Path, filter: Option<&str>, cancel: &AtomicBool) -> Option<Pcm> {
    let mut command = ffmpeg_command(ffmpeg_path());
    command
        .args(["-hide_banner", "-loglevel", "error", "-protocol_whitelist", "file,pipe,fd", "-i"])
        .arg(path);
    if let Some(filter) = filter {
        command.args(["-af", filter]);
    }
    let mut child = command
        .args(["-f", "f32le", "-ac", "2", "-ar", &RATE.to_string(), "-"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let stdout = child.stdout.take()?;
    let (tx, rx) = channel();
    let reader = std::thread::spawn(move || {
        let mut bytes = vec![];
        let result = stdout.take(256 * 1024 * 1024 + 1).read_to_end(&mut bytes);
        let _ = tx.send(
            result
                .ok()
                .filter(|_| bytes.len() <= 256 * 1024 * 1024)
                .map(|_| bytes),
        );
    });
    let bytes = loop {
        if cancel.load(Ordering::Relaxed) {
            break None;
        }
        match rx.recv_timeout(Duration::from_millis(20)) {
            Ok(bytes) => break bytes,
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break None,
            Err(_) => {}
        }
    };
    // Always reap the process and reader, including cancellation and read failures.
    if bytes.is_none() {
        let _ = child.kill();
    }
    let success = child.wait().ok().is_some_and(|status| status.success());
    let _ = reader.join();
    if !success || cancel.load(Ordering::Relaxed) {
        return None;
    }
    Some(
        bytes?
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes(*b) as Sample)
            .collect(),
    )
}

#[cfg(test)]
pub(crate) fn decode_audition(path: &Path, cancel: &AtomicBool) -> Option<(Pcm, f32)> {
    let pcm = decode_cancelable(path, None, cancel)?;
    let seconds = duration(&pcm);
    Some((pcm, seconds))
}

#[cfg(test)]
pub(crate) fn duration(pcm: &[Sample]) -> f32 {
    (pcm.len() / CH) as f32 / RATE as f32
}

#[cfg(test)]
fn decode(path: &Path) -> Option<Pcm> {
    decode_filtered(path, None)
}

fn rate_key(c: &AudioClip) -> String {
    format!(
        "{:?}",
        (
            &c.path,
            c.trim.to_bits(),
            c.used.to_bits(),
            c.length.to_bits(),
            c.speed.to_bits()
        )
    )
}

#[derive(Clone, PartialEq, Eq)]
enum DecodeKey {
    Original(PathBuf),
    Prepared(String),
}
struct DecodeJob {
    key: DecodeKey,
    cancel: Arc<AtomicBool>,
    work: std::thread::JoinHandle<Option<(Pcm, Peaks)>>,
}
/// Plays `pcm` from interleaved sample `pos`, after `silence` samples of quiet. Shares the decoded data.
struct Clip {
    pcm: Pcm,
    pos: usize,
    silence: usize,
    /// first and one-past-last sample of the used part, and fade lengths, in samples
    first: usize,
    end: usize,
    fade_in: usize,
    fade_out: usize,
}

impl Iterator for Clip {
    type Item = Sample;
    fn next(&mut self) -> Option<Sample> {
        if self.silence > 0 {
            self.silence -= 1;
            return Some(0.0);
        }
        if self.pos >= self.end {
            return None;
        }
        let s = self.pcm.get(self.pos).copied()?;
        let (from_start, to_end) = (
            (self.pos - self.first) / CH * CH,
            (self.end / CH - self.pos / CH) * CH,
        );
        let up = if self.fade_in > 0 {
            (from_start as f32 / self.fade_in as f32).min(1.0)
        } else {
            1.0
        };
        let down = if self.fade_out > 0 {
            (to_end as f32 / self.fade_out as f32).min(1.0)
        } else {
            1.0
        };
        self.pos += 1;
        Some(s * up * down)
    }
}

impl Source for Clip {
    fn current_span_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> ChannelCount {
        NonZero::new(CH as u16).unwrap()
    }
    fn sample_rate(&self) -> SampleRate {
        NonZero::new(RATE).unwrap()
    }
    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

fn clip_source(pcm: Pcm, c: &AudioClip, t: f32) -> Clip {
    let (silence, pos) = offsets(c.start, t);
    let frames = |secs| sample_index(secs) * CH;
    let first = if c.speed == 1.0 { frames(c.trim) } else { 0 };
    let end = (first + frames(c.play_len())).min(pcm.len());
    Clip {
        pcm,
        pos: first + pos,
        silence,
        first,
        end,
        fade_in: frames(c.fade_in.min(c.play_len())),
        fade_out: frames(c.fade_out.min(c.play_len())),
    }
}

/// Where a clip begins when playback starts at `t`: (silence samples first, then the first sample to play).
/// Both are whole stereo frames, so channels never swap.
fn offsets(clip_start: f32, t: f32) -> (usize, usize) {
    let (start, now) = (sample_index(clip_start), sample_index(t));
    if now < start {
        ((start - now) * CH, 0)
    } else {
        (0, (now - start) * CH)
    }
}

/// Playhead and wall clock when the current players started, plus which clips (path, start) they play.
type Started = (f32, Instant, Vec<String>);

#[derive(Default)]
pub struct Preview {
    device: Option<MixerDeviceSink>,
    device_failed: bool,
    decoded: HashMap<PathBuf, Decoded>,
    prepared: HashMap<String, Decoded>,
    job: Option<DecodeJob>,
    desired: Vec<DecodeKey>,
    changed: Option<Instant>,
    players: Vec<Player>,
    cue_player: Option<Player>,
    audition: Option<(&'static str, Player)>,
    cues: crate::motion::sound::Schedule,
    last_playhead: Option<f32>,
    started: Option<Started>,
}

impl Preview {
    /// Called before normal clock advancement, so even a small intentional seek restarts playback.
    pub fn observe_transport(&mut self, playhead: f32) {
        if self
            .last_playhead
            .is_some_and(|previous| sample_index(previous) != sample_index(playhead))
        {
            self.started = None;
        }
    }
    /// Call every frame. Returns true while a decode is still running, so the caller keeps repainting.
    pub fn sync(
        &mut self,
        clips: &[AudioClip],
        cues: crate::motion::sound::Schedule,
        playing: bool,
        playhead: f32,
    ) -> bool {
        let mut requests = Vec::new();
        // Prepared playback takes priority; originals are also decoded for waveforms.
        for c in clips.iter().filter(|c| c.speed != 1.0) {
            requests.push((
                DecodeKey::Prepared(rate_key(c)),
                c.path.clone(),
                Some(source_filter(c)),
            ));
        }
        for c in clips {
            requests.push((DecodeKey::Original(c.path.clone()), c.path.clone(), None));
        }
        let desired: Vec<_> = requests.iter().map(|r| r.0.clone()).collect();
        if self.desired != desired {
            self.desired = desired;
            self.changed = Some(Instant::now());
        }
        if let Some(job) = &self.job
            && !self.desired.contains(&job.key)
        {
            job.cancel.store(true, Ordering::Relaxed);
        }
        if self.job.as_ref().is_some_and(|job| job.work.is_finished()) {
            let job = self.job.take().unwrap();
            let result = job.work.join().ok().flatten();
            if self.desired.contains(&job.key) && !job.cancel.load(Ordering::Relaxed) {
                let value = result.map_or(Decoded::Failed, |(pcm, pk)| Decoded::Ready(pcm, pk));
                match job.key {
                    DecodeKey::Original(path) => {
                        self.decoded.insert(path, value);
                    }
                    DecodeKey::Prepared(key) => {
                        self.prepared.insert(key, value);
                    }
                }
            }
        }
        self.decoded
            .retain(|path, _| clips.iter().any(|c| &c.path == path));
        self.prepared
            .retain(|key, _| clips.iter().any(|c| c.speed != 1.0 && rate_key(c) == *key));
        let pending = requests.into_iter().find(|(key, _, _)| match key {
            DecodeKey::Original(path) => !self.decoded.contains_key(path),
            DecodeKey::Prepared(key) => !self.prepared.contains_key(key),
        });
        let loading = self.job.is_some() || pending.is_some();
        if self.job.is_none()
            && self
                .changed
                .is_none_or(|at| at.elapsed() >= Duration::from_millis(100))
            && let Some((key, path, filter)) = pending
        {
            let cancel = Arc::new(AtomicBool::new(false));
            let worker_cancel = cancel.clone();
            let work = std::thread::spawn(move || {
                decode_cancelable(&path, filter.as_deref(), &worker_cancel).map(|pcm| {
                    let pk = peaks(&pcm);
                    (pcm, pk)
                })
            });
            self.job = Some(DecodeJob { key, cancel, work });
        }
        // Total resident PCM is bounded as well as individual decode output.
        let mut bytes = 0;
        for d in self.decoded.values_mut().chain(self.prepared.values_mut()) {
            if let Decoded::Ready(pcm, _) = d {
                bytes += pcm.len() * std::mem::size_of::<Sample>();
                if bytes > 512 * 1024 * 1024 {
                    *d = Decoded::Failed;
                }
            }
        }
        if !playing {
            self.stop();
            return loading;
        }
        self.stop_audition();
        let ready = |c: &AudioClip| {
            matches!(
                if c.speed == 1.0 {
                    self.decoded.get(&c.path)
                } else {
                    self.prepared.get(&rate_key(c))
                },
                Some(Decoded::Ready(..))
            )
        };
        // restart on play, on a seek, or when the clips (or their decodes) change
        // any change to where or how a clip plays restarts it
        let what: Vec<String> = clips
            .iter()
            .filter(|c| ready(c))
            .map(|c| format!("{:?}", (rate_key(c), c.start, c.fade_in, c.fade_out)))
            .collect();
        let in_sync = self.started.as_ref().is_some_and(|(t0, at, w)| {
            *w == what && (t0 + at.elapsed().as_secs_f32() - playhead).abs() < RESYNC
        });
        if !in_sync || self.cues != cues || self.last_playhead.is_some_and(|t| playhead < t) {
            self.cues = cues;
            self.start(clips, playhead, what);
        }
        self.last_playhead = Some(playhead);
        // volume changes apply live
        for (p, c) in self.players.iter().zip(clips.iter().filter(|c| {
            matches!(
                if c.speed == 1.0 {
                    self.decoded.get(&c.path)
                } else {
                    self.prepared.get(&rate_key(c))
                },
                Some(Decoded::Ready(..))
            )
        })) {
            p.set_volume(c.volume);
        }
        loading
    }

    /// The clip's waveform once its decode finished (`sync` starts the decode).
    pub fn peaks(&self, path: &Path) -> Option<&Peaks> {
        match self.decoded.get(path) {
            Some(Decoded::Ready(_, pk)) => Some(pk),
            _ => None,
        }
    }

    pub fn audition(&mut self, sound: &crate::sound_library::Sound) -> bool {
        let samples: Pcm = sound
            .samples()
            .flatten()
            .map(|sample| f32::from(sample) / 32768.)
            .collect();
        self.audition_pcm(sound.id, samples)
    }

    pub fn audition_pcm(&mut self, id: &'static str, pcm: Pcm) -> bool {
        self.stop();
        self.stop_audition();
        self.device_failed = false;
        self.ensure_device();
        let Some(device) = &self.device else {
            return false;
        };
        let player = Player::connect_new(device.mixer());
        let end = pcm.len();
        player.append(Clip {
            pcm,
            pos: 0,
            silence: 0,
            first: 0,
            end,
            fade_in: 0,
            fade_out: 0,
        });
        self.audition = Some((id, player));
        true
    }

    pub fn auditioning(&self) -> Option<&'static str> {
        self.audition
            .as_ref()
            .filter(|(_, player)| !player.empty())
            .map(|(id, _)| *id)
    }

    pub fn stop_audition(&mut self) {
        if let Some((_, player)) = self.audition.take() {
            player.stop();
        }
    }

    fn ensure_device(&mut self) {
        if self.device.is_none() && !self.device_failed {
            match rodio::DeviceSinkBuilder::open_default_sink() {
                Ok(mut d) => {
                    d.log_on_drop(false);
                    self.device = Some(d);
                }
                Err(_) => self.device_failed = true, // no output device: preview stays silent, export still mixes
            }
        }
    }

    fn start(&mut self, clips: &[AudioClip], t: f32, what: Vec<String>) {
        self.stop();
        self.ensure_device();
        let Some(device) = &self.device else { return };
        let cues = (!self.cues.is_empty()).then(|| self.cues.stream(t));
        for c in clips {
            let Some(Decoded::Ready(pcm, _)) = (if c.speed == 1.0 {
                self.decoded.get(&c.path)
            } else {
                self.prepared.get(&rate_key(c))
            }) else {
                continue;
            };
            let player = Player::connect_new(device.mixer());
            player.set_volume(c.volume);
            player.append(clip_source(pcm.clone(), c, t));
            self.players.push(player);
        }
        if let Some(cues) = cues {
            let player = Player::connect_new(device.mixer());
            player.append(cues);
            self.cue_player = Some(player);
        }
        self.started = Some((t, Instant::now(), what));
    }

    fn stop(&mut self) {
        self.last_playhead = None;
        if let Some(p) = self.cue_player.take() {
            p.stop();
        }
        for p in self.players.drain(..) {
            p.stop();
        }
        self.started = None;
    }
}

impl Drop for Preview {
    fn drop(&mut self) {
        if let Some(job) = self.job.take() {
            job.cancel.store(true, Ordering::Relaxed);
            let _ = job.work.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transport_observes_small_forward_and_backward_user_seeks() {
        let mut preview = Preview::default();
        for next in [1.0, 1.01, 0.99] {
            preview.last_playhead = Some(1.0);
            preview.started = Some((1.0, Instant::now(), vec![]));
            preview.observe_transport(next);
            assert_eq!(preview.started.is_some(), next == 1.0);
        }
    }
    #[test]
    fn rapid_edits_debounce_and_cancel_obsolete_work() {
        let mut preview = Preview::default();
        let mut clip: AudioClip = serde_json::from_value(
            serde_json::json!({"path":"missing.wav","start":0,"volume":1,"length":10,"speed":2}),
        )
        .unwrap();
        for n in 0..100 {
            clip.trim = n as f32 / 1000.0;
            preview.sync(&[clip.clone()], Default::default(), false, 0.0);
            assert!(preview.job.is_none());
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = cancel.clone();
        preview.job = Some(DecodeJob {
            key: DecodeKey::Prepared("obsolete".into()),
            cancel: cancel.clone(),
            work: std::thread::spawn(move || {
                while !worker_cancel.load(Ordering::Relaxed) {
                    std::thread::yield_now();
                }
                None
            }),
        });
        preview.sync(&[clip], Default::default(), false, 0.0);
        assert!(cancel.load(Ordering::Relaxed));
    }

    #[cfg(unix)]
    #[test]
    #[ignore = "requires FFmpeg and mkfifo"]
    fn cancellation_reaps_a_blocked_decoder() {
        let path = std::env::temp_dir().join(format!("omv-decode-fifo-{}", std::process::id()));
        assert!(
            Command::new("mkfifo")
                .arg(&path)
                .status()
                .unwrap()
                .success()
        );
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = cancel.clone();
        let worker_path = path.clone();
        let (tx, rx) = channel();
        let worker = std::thread::spawn(move || {
            let result = decode_cancelable(&worker_path, None, &worker_cancel);
            tx.send(result).unwrap();
        });
        std::thread::sleep(Duration::from_millis(100));
        cancel.store(true, Ordering::Relaxed);
        assert!(rx.recv_timeout(Duration::from_secs(3)).unwrap().is_none());
        worker.join().unwrap();
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    #[ignore = "requires FFmpeg"]
    fn impulse_preview_matches_export_sample_for_sample() {
        use std::io::Write;
        let path = std::env::temp_dir().join(format!("omv-impulse-{}.wav", std::process::id()));
        let mut raw = vec![0.0f32; 256];
        raw[13 * 2] = 1.0;
        raw[23 * 2 + 1] = 1.0;
        let mut child = Command::new(ffmpeg_path())
            .args([
                "-v",
                "error",
                "-y",
                "-f",
                "f32le",
                "-ar",
                "48000",
                "-ac",
                "2",
                "-protocol_whitelist", "file,pipe,fd", "-i",
                "-",
                "-c:a",
                "pcm_f32le",
            ])
            .arg(&path)
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(&raw.iter().flat_map(|s| s.to_le_bytes()).collect::<Vec<_>>())
            .unwrap();
        assert!(child.wait().unwrap().success());
        let clip:AudioClip=serde_json::from_value(serde_json::json!({"path":path,"volume":1,"length":128.0/48000.0,"trim":3.0/48000.0,"used":48.0/48000.0,"start":1.0/24.0,"fade_in":0.01,"fade_out":0.01})).unwrap();
        let preview: Vec<_> = clip_source(decode(&path).unwrap(), &clip, 0.0).collect();
        let output = decode_filtered(&path, Some(&output_filter(&clip))).unwrap();
        assert_eq!(preview.len(), 2048 * 2);
        assert_eq!(preview.len(), output.len());
        for (index, (a, b)) in preview.iter().zip(output.iter()).enumerate() {
            assert!((a - b).abs() < 1e-5, "sample {index}: {a} != {b}");
        }
        assert!(output[2010 * 2] > 0.0);
        assert!(output[2020 * 2 + 1] > 0.0);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn offsets_wait_or_skip_in_whole_frames() {
        assert_eq!(
            offsets(2.0, 0.5),
            (72_000 * 2, 0),
            "1.5 s of silence before a later clip"
        );
        assert_eq!(
            offsets(1.0, 3.0),
            (0, 96_000 * 2),
            "2 s into a clip that already started"
        );
        assert_eq!(offsets(1.0, 1.0), (0, 0));
        let (s, p) = offsets(0.0, 1.0 / 3.0);
        assert_eq!((s % CH, p % CH), (0, 0));
    }

    #[test]
    fn clip_plays_silence_then_samples() {
        let pcm: Pcm = vec![0.1, 0.2, 0.3, 0.4].into();
        let out: Vec<Sample> = Clip {
            pcm: pcm.clone(),
            pos: 2,
            silence: 2,
            first: 0,
            end: 4,
            fade_in: 0,
            fade_out: 0,
        }
        .collect();
        assert_eq!(out, vec![0.0, 0.0, 0.3, 0.4]);
        let cut: Vec<Sample> = Clip {
            pcm: vec![1.0; 8].into(),
            pos: 2,
            silence: 0,
            first: 2,
            end: 6,
            fade_in: 2,
            fade_out: 2,
        }
        .collect();
        assert_eq!(
            cut,
            vec![0.0, 0.0, 1.0, 1.0],
            "trimmed to samples 2..6, faded in and out"
        );
    }

    #[test]
    fn peaks_track_loudness() {
        let mut pcm = vec![0.1 as Sample; RATE as usize * CH];
        pcm.extend(vec![-0.8 as Sample; RATE as usize * CH]);
        let pk = peaks(&pcm);
        assert!(pk.max.len() <= 2000 && (pk.secs * pk.max.len() as f32 - 2.0).abs() < 0.01);
        assert_eq!(
            (pk.max[0], *pk.max.last().unwrap()),
            (0.1, 0.8),
            "quiet first second, loud second"
        );
    }

    #[test]
    #[ignore = "requires FFmpeg"]
    fn retimed_preview_preserves_pitch_and_duration() {
        let path = std::env::temp_dir().join(format!("omv-tempo-{}.wav", std::process::id()));
        assert!(
            Command::new(ffmpeg_path())
                .args([
                    "-v",
                    "error",
                    "-y",
                    "-f",
                    "lavfi",
                    "-protocol_whitelist", "file,pipe,fd", "-i",
                    "sine=frequency=440:duration=4"
                ])
                .arg(&path)
                .status()
                .unwrap()
                .success()
        );
        let clip: AudioClip = serde_json::from_value(serde_json::json!({
            "path": path, "start": 0.125, "volume": 1, "length": 4, "trim": 1,
            "used": 2, "speed": 2, "fade_in": 0.125, "fade_out": 0.125
        }))
        .unwrap();
        let pcm = decode_filtered(&path, Some(&source_filter(&clip))).unwrap();
        assert_eq!(pcm.len(), sample_index(clip.play_len()) * CH);
        let mono: Vec<_> = pcm.iter().step_by(CH).copied().collect();
        let middle = &mono[RATE as usize / 4..RATE as usize * 3 / 4];
        let crossings = middle
            .windows(2)
            .filter(|w| w[0] <= 0.0 && w[1] > 0.0)
            .count();
        assert!(
            (crossings as i32 - 220).abs() <= 2,
            "pitch changed: {crossings} crossings in half a second"
        );
        let exported = decode_filtered(&path, Some(&output_filter(&clip))).unwrap();
        let preview: Vec<_> = clip_source(pcm.clone(), &clip, 0.0).collect();
        assert_eq!(preview.len(), exported.len());
        assert_eq!(
            preview.len(),
            sample_index(clip.start + clip.play_len()) * CH
        );
        for (preview, export) in preview.iter().zip(exported.iter()) {
            assert!((preview - export).abs() < 1e-5, "{preview} != {export}");
        }
        let seek = 0.375;
        let preview: Vec<_> = clip_source(pcm, &clip, seek).collect();
        let exported_tail = &exported[sample_index(seek) * CH..];
        assert_eq!(preview.len(), exported_tail.len());
        assert!(
            preview
                .iter()
                .zip(exported_tail)
                .all(|(preview, export)| (preview - export).abs() < 1e-5)
        );
        std::fs::remove_file(path).unwrap();
    }

    /// Needs ffmpeg: decodes a generated 1 s tone to 48 kHz stereo.
    #[test]
    #[ignore]
    fn decodes_any_format_with_ffmpeg() {
        let tmp = tempfile::tempdir().unwrap();
        let f = tmp.path().join("tone.ogg");
        let ok = Command::new(ffmpeg_path())
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-protocol_whitelist", "file,pipe,fd", "-i",
                "sine=frequency=440:duration=1",
                "-c:a",
                "libopus",
            ])
            .arg(&f)
            .status()
            .unwrap();
        assert!(ok.success());
        let pcm = decode(&f).unwrap();
        assert!(
            (pcm.len() as i64 - (RATE as i64 * 2)).abs() < 4096,
            "{}",
            pcm.len()
        );
        let peak = pcm.iter().fold(0.0 as Sample, |m, s| m.max(s.abs()));
        assert!(peak > 0.05, "tone is audible, peak {peak}");
    }
}
