//! Content identity and background verification for relinking footage.
use crate::tracking::LayerId;
use crate::video::VideoClip;
use anyhow::{Context, bail};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant, SystemTime};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fingerprint {
    pub bytes: u64,
    pub sha256: String,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Stamp {
    bytes: u64,
    modified: Option<SystemTime>,
    created: Option<SystemTime>,
    #[cfg(unix)]
    identity: (u64, u64, i64, i64),
}
impl Stamp {
    fn from(meta: &std::fs::Metadata) -> Self {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        Self {
            bytes: meta.len(),
            modified: meta.modified().ok(),
            created: meta.created().ok(),
            #[cfg(unix)]
            identity: (meta.dev(), meta.ino(), meta.ctime(), meta.ctime_nsec()),
        }
    }
    pub fn matches(&self, path: &Path) -> bool {
        std::fs::metadata(path).is_ok_and(|meta| meta.is_file() && *self == Self::from(&meta))
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SourceKey {
    path: PathBuf,
    fingerprint: Option<Fingerprint>,
    stamp: Option<Stamp>,
}
impl SourceKey {
    pub fn new(path: &Path, fingerprint: Option<Fingerprint>) -> Self {
        Self {
            path: path.into(),
            fingerprint,
            stamp: std::fs::metadata(path)
                .ok()
                .filter(|meta| meta.is_file())
                .map(|meta| Stamp::from(&meta)),
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Verification {
    path: PathBuf,
    fingerprint: Fingerprint,
    stamp: Stamp,
}
impl Verification {
    pub fn read(path: &Path, cancel: &AtomicBool) -> anyhow::Result<Self> {
        let (fingerprint, stamp) = Fingerprint::verified(path, cancel)?;
        Ok(Self::from_checked(path, fingerprint, stamp))
    }
    pub fn from_checked(path: &Path, fingerprint: Fingerprint, stamp: Stamp) -> Self {
        Self {
            path: path.into(),
            fingerprint,
            stamp,
        }
    }
    pub fn fingerprint(&self) -> &Fingerprint {
        &self.fingerprint
    }
    pub fn is_current(&self, path: &Path) -> bool {
        self.path == path && self.stamp.matches(path)
    }
}
impl Fingerprint {
    pub fn normalize(&mut self) -> bool {
        self.sha256.make_ascii_lowercase();
        self.sha256.len() == 64 && self.sha256.bytes().all(|byte| byte.is_ascii_hexdigit())
    }
    pub fn read(path: &Path, cancel: &AtomicBool) -> anyhow::Result<Self> {
        Self::verified(path, cancel).map(|(fingerprint, _)| fingerprint)
    }
    pub(crate) fn verified(path: &Path, cancel: &AtomicBool) -> anyhow::Result<(Self, Stamp)> {
        use sha2::{Digest, Sha256};
        use std::io::Read;
        if cancel.load(Ordering::Relaxed) {
            bail!("Source check cancelled");
        }
        let meta = std::fs::metadata(path)
            .with_context(|| format!("Could not read source {}", path.display()))?;
        if !meta.is_file() {
            bail!("Source must be a regular file");
        }
        let stamp = Stamp::from(&meta);
        let mut file = std::fs::File::open(path)?;
        if Stamp::from(&file.metadata()?) != stamp {
            bail!("Source changed before verification");
        }
        let mut hash = Sha256::new();
        let mut buffer = [0; 65536];
        let mut bytes = 0u64;
        let start = Instant::now();
        loop {
            if cancel.load(Ordering::Relaxed) {
                bail!("Source check cancelled");
            }
            if start.elapsed() > Duration::from_secs(120) {
                bail!("Source check exceeded 120 seconds");
            }
            let count = file.read(&mut buffer)?;
            if count == 0 {
                break;
            }
            hash.update(&buffer[..count]);
            bytes += count as u64;
        }
        if cancel.load(Ordering::Relaxed) {
            bail!("Source check cancelled");
        }
        if bytes != stamp.bytes || Stamp::from(&file.metadata()?) != stamp || !stamp.matches(path) {
            bail!("Source changed during verification");
        }
        let sha256 = hash
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        Ok((Self { bytes, sha256 }, stamp))
    }
}
pub struct VerifiedRelink {
    owner: LayerId,
    snapshot: VideoClip,
    path: PathBuf,
    fingerprint: Fingerprint,
    stamp: Stamp,
    replacement: Option<crate::video::Imported>,
    relocate: bool,
}
impl VerifiedRelink {
    pub fn apply(&self, project: &mut crate::project::Project) -> bool {
        use crate::project::Layer;
        let Some(index) = project.meta.iter().position(|meta| meta.id == self.owner) else {
            return false;
        };
        let Some(video) = project.layers.get(index).and_then(Layer::stored_video) else {
            return false;
        };
        if video.asset_id != self.snapshot.asset_id
            || video.path != self.snapshot.path
            || video.fingerprint != self.snapshot.fingerprint
            || !self.stamp.matches(&self.path)
        {
            return false;
        }
        // Unknown legacy replacement is allowed only while the logical asset remains untracked.
        if self.replacement.is_some()
            && project
                .tracking
                .tracks
                .iter()
                .any(|track| track.asset == self.snapshot.asset_id)
        {
            return false;
        }
        for layer in &project.layers {
            if let Some(video) = layer.stored_video()
                && video.asset_id == self.snapshot.asset_id
                && video
                    .fingerprint
                    .as_ref()
                    .is_some_and(|fingerprint| fingerprint != &self.fingerprint)
            {
                return false;
            }
        }
        if self.relocate && self.replacement.is_none() {
            // Extracted audio references the original video file, so its timing and settings
            // can be carried over when the replacement has the same bytes.
            let paths: std::collections::HashSet<_> = project
                .layers
                .iter()
                .filter_map(Layer::stored_video)
                .filter(|video| video.asset_id == self.snapshot.asset_id)
                .filter(|video| {
                    video.path == self.snapshot.path
                        || video.fingerprint.as_ref() == Some(&self.fingerprint)
                })
                .map(|video| &video.path)
                .collect();
            for clip in &mut project.audio {
                if clip.path != self.path && paths.contains(&clip.path) {
                    clip.path = self.path.clone();
                    clip.asset_ref = None;
                }
            }
        }
        for layer in &mut project.layers {
            if let Some(video) = layer.stored_video_mut()
                && video.asset_id == self.snapshot.asset_id
            {
                if !self.relocate && video.path != self.snapshot.path {
                    continue;
                }
                if self.relocate {
                    video.path = self.path.clone();
                    video.asset_ref = None;
                }
                video.fingerprint = Some(self.fingerprint.clone());
                video.verification = Some(Verification::from_checked(
                    &self.path,
                    self.fingerprint.clone(),
                    self.stamp.clone(),
                ));
                video.verification_failed = None;
                if let Some(replacement) = &self.replacement {
                    video.duration = replacement.clip.duration;
                    video.has_audio = replacement.clip.has_audio;
                    video.normalize();
                    if let Layer::Overlay {
                        png_base64, aspect, ..
                    } = layer
                    {
                        *png_base64 = replacement.poster.as_str().into();
                        *aspect = replacement.aspect;
                    }
                }
            }
        }
        true
    }
}
fn verify_relink(
    owner: LayerId,
    snapshot: VideoClip,
    path: PathBuf,
    require_match: bool,
    cancel: &AtomicBool,
) -> anyhow::Result<VerifiedRelink> {
    let baseline = match &snapshot.fingerprint {
        Some(fingerprint) => Some(fingerprint.clone()),
        None => match Fingerprint::read(&snapshot.path, cancel) {
            Ok(fingerprint) => Some(fingerprint),
            Err(error) => {
                if require_match || snapshot.path.exists() || cancel.load(Ordering::Relaxed) {
                    return Err(error.context("Cannot verify the original footage; restore it or detach and remove its motion tracks before relinking"));
                }
                None
            }
        },
    };
    let (fingerprint, stamp) = Fingerprint::verified(&path, cancel)?;
    if baseline
        .as_ref()
        .is_some_and(|baseline| baseline != &fingerprint)
    {
        bail!(
            "This file differs from the original footage. Relink requires the same bytes; existing motion tracks were kept unchanged"
        );
    }
    let replacement = if baseline.is_none() {
        Some(crate::video::import(&path, cancel)?)
    } else {
        None
    };
    if !stamp.matches(&path) {
        bail!("Relink source changed during verification");
    }
    Ok(VerifiedRelink {
        owner,
        snapshot,
        path,
        fingerprint,
        stamp,
        replacement,
        relocate: true,
    })
}
/// One check per editor. Cancelled checks remain owned until finished, even across project switches.
pub struct RelinkJob {
    cancel: Arc<AtomicBool>,
    verify_only: bool,
    abandoned: bool,
    failure_key: SourceKey,
    work: Option<std::thread::JoinHandle<anyhow::Result<VerifiedRelink>>>,
}
impl RelinkJob {
    pub fn start(owner: LayerId, snapshot: VideoClip, path: PathBuf, require_match: bool) -> Self {
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        Self {
            cancel,
            verify_only: false,
            abandoned: false,
            failure_key: SourceKey::new(&snapshot.path, snapshot.fingerprint.clone()),
            work: Some(std::thread::spawn(move || {
                verify_relink(owner, snapshot, path, require_match, &flag)
            })),
        }
    }
    pub fn verify(owner: LayerId, snapshot: VideoClip) -> Self {
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        let path = snapshot.path.clone();
        Self {
            cancel,
            verify_only: true,
            abandoned: false,
            failure_key: SourceKey::new(&snapshot.path, snapshot.fingerprint.clone()),
            work: Some(std::thread::spawn(move || {
                let mut checked = verify_relink(owner, snapshot, path, true, &flag)?;
                checked.relocate = false;
                Ok(checked)
            })),
        }
    }
    pub fn abandon(&mut self) {
        self.abandoned = true;
        self.cancel();
    }
    pub fn is_abandoned(&self) -> bool {
        self.abandoned
    }
    pub fn is_verification(&self) -> bool {
        self.verify_only
    }
    pub fn failure_key(&self) -> &SourceKey {
        &self.failure_key
    }
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
    pub fn poll(&mut self) -> Option<anyhow::Result<VerifiedRelink>> {
        if !self.work.as_ref().is_some_and(|work| work.is_finished()) {
            return None;
        }
        let result = self
            .work
            .take()?
            .join()
            .unwrap_or_else(|_| Err(anyhow::anyhow!("Source verification worker stopped")));
        Some(if self.cancel.load(Ordering::Relaxed) {
            Err(anyhow::anyhow!("Source check cancelled"))
        } else {
            result
        })
    }
}
impl Drop for RelinkJob {
    fn drop(&mut self) {
        self.cancel();
    }
}

fn required_sources(project: &crate::project::Project) -> anyhow::Result<Vec<&VideoClip>> {
    use crate::project::Layer;
    let mut sources = vec![];
    for (index, meta) in project.meta.iter().enumerate() {
        if project.hidden(index) || index >= project.layers.len() {
            continue;
        }
        let Some(binding) = &meta.attachment else {
            continue;
        };
        let track = project
            .tracking
            .get(&binding.track)
            .context("Missing attached motion track")?;
        if track.samples.is_empty() {
            continue;
        }
        for owner in std::iter::once(&binding.owner).chain(&binding.segments) {
            let index = project
                .meta
                .iter()
                .position(|meta| meta.id == *owner)
                .context("Missing motion source layer")?;
            if project.hidden(index) {
                continue;
            }
            let fingerprint = track.analysis_fingerprint.as_ref().context(
                "Estimated motion has no source digest. Re-analyze or clear estimated samples",
            )?;
            let video = match project.layers.get(index) {
                Some(Layer::Overlay { media, .. }) => media.video.as_ref(),
                _ => None,
            }
            .context("Motion source is not a video")?;
            if video.asset_id != track.asset || video.fingerprint.as_ref() != Some(fingerprint) {
                bail!(
                    "Estimated motion does not match the saved video identity; re-analyze or clear it"
                );
            }
            sources.push(video);
        }
    }
    Ok(sources)
}

pub fn ensure_estimates_current(project: &crate::project::Project) -> anyhow::Result<()> {
    for video in required_sources(project)? {
        if !video.estimates_match(video.fingerprint.as_ref()) {
            bail!(
                "Motion source is unverified or changed. Wait for source verification, retry it, or re-analyze before exporting"
            );
        }
    }
    Ok(())
}
/// Do not publish a frame if the source changed during tile waits or drawing.
pub fn checked_render<T>(
    project: &crate::project::Project,
    render: impl FnOnce() -> anyhow::Result<T>,
) -> anyhow::Result<T> {
    ensure_estimates_current(project)?;
    let result = render()?;
    ensure_estimates_current(project)?;
    Ok(result)
}
/// Export-worker preflight: verify once per asset/path, then install process-local proofs on every copy.
pub fn verify_estimated_sources(
    project: &mut crate::project::Project,
    cancel: &AtomicBool,
) -> anyhow::Result<()> {
    let mut sources = vec![];
    for video in required_sources(project)? {
        let source = (
            video.asset_id.clone(),
            video.path.clone(),
            video.fingerprint.clone().unwrap(),
        );
        if !sources.contains(&source) {
            sources.push(source);
        }
    }
    let mut updates = vec![];
    for (asset, path, fingerprint) in sources {
        if cancel.load(Ordering::Relaxed) {
            bail!("Source check cancelled");
        }
        let existing = project.layers.iter().find_map(|layer| {
            if let crate::project::Layer::Overlay { media, .. } = layer {
                media
                    .video
                    .as_ref()
                    .filter(|video| {
                        video.asset_id == asset
                            && video.path == path
                            && video.estimates_match(Some(&fingerprint))
                    })
                    .and_then(|video| video.verification.clone())
            } else {
                None
            }
        });
        let proof = match existing {
            Some(proof) => proof,
            None => Verification::read(&path, cancel)?,
        };
        if proof.fingerprint() != &fingerprint {
            bail!("Footage content changed; estimated motion cannot be exported");
        }
        updates.push((asset, path, proof));
    }
    for layer in &mut project.layers {
        if let crate::project::Layer::Overlay { media, .. } = layer
            && let Some(video) = &mut media.video
            && let Some((_, _, proof)) = updates
                .iter()
                .find(|(asset, path, _)| *asset == video.asset_id && *path == video.path)
        {
            video.verification = Some(proof.clone());
            video.verification_failed = None;
        }
    }
    ensure_estimates_current(project)
}

// Same-length writes can share one filesystem clock tick on Windows.
#[cfg(test)]
pub(crate) fn replace_test_footage(path: &Path) {
    let changed = std::fs::metadata(path).unwrap().modified().unwrap() + Duration::from_secs(2);
    std::fs::write(path, b"xyz").unwrap();
    std::fs::File::options().write(true).open(path).unwrap().set_modified(changed).unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;
    fn fixture() -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!(
            "omv-source-{}-{}",
            std::process::id(),
            crate::tracking::AssetId::new().0
        ));
        std::fs::create_dir_all(&path).unwrap();
        path
    }
    #[test]
    fn fingerprints_follow_bytes_across_moves_and_reject_changes() {
        let dir = fixture();
        let a = dir.join("a");
        let b = dir.join("b");
        std::fs::write(&a, b"abc").unwrap();
        let fingerprint = Fingerprint::read(&a, &AtomicBool::new(false)).unwrap();
        assert_eq!(fingerprint.bytes, 3);
        assert_eq!(
            fingerprint.sha256,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        std::fs::rename(&a, &b).unwrap();
        assert_eq!(
            Fingerprint::read(&b, &AtomicBool::new(false)).unwrap(),
            fingerprint
        );
        std::fs::write(&b, b"xyz").unwrap();
        assert_ne!(
            Fingerprint::read(&b, &AtomicBool::new(false)).unwrap(),
            fingerprint
        );
        assert!(Fingerprint::read(&b, &AtomicBool::new(true)).is_err());
        assert!(Fingerprint::read(&dir, &AtomicBool::new(false)).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
    fn project(
        path: &std::path::Path,
        fingerprint: Option<Fingerprint>,
    ) -> crate::project::Project {
        use crate::project::{Layer, Project};
        let mut layer = Layer::new_overlay([0.0, 0.0], String::new(), 1.0, "Video".into(), 10.0);
        if let Layer::Overlay { media, .. } = &mut layer {
            media.video = Some(crate::video::VideoClip {
                path: path.into(),
                fingerprint,
                ..Default::default()
            });
        }
        let mut project = Project {
            layers: vec![layer],
            ..Default::default()
        };
        project.ensure_ids();
        crate::timeline::duplicate(&mut project, crate::timeline::Selection::Layer(0));
        project
    }
    #[test]
    fn relink_is_atomic_updates_shared_asset_and_rejects_stale_or_different_footage() {
        use crate::project::{Layer, Region};
        use crate::templates::{Scene, Variant, history::History};
        let dir = fixture();
        let old = dir.join("old");
        let new = dir.join("new");
        std::fs::write(&old, b"footage").unwrap();
        std::fs::write(&new, b"footage").unwrap();
        let fingerprint = Fingerprint::read(&old, &AtomicBool::new(false)).unwrap();
        let mut project = project(&old, Some(fingerprint));
        let snapshot = project.layers[0].stored_video().unwrap().clone();
        let mut region = Region::new(
            "Region video".into(),
            vec![[96., 16.], [97., 16.], [97., 17.]],
        );
        let mut card = crate::region_media::Card::default();
        card.replace(snapshot.clone());
        region.video_card = Some(Box::new(card));
        project.insert_layer(2, Layer::Region(region), Default::default());
        let owner = project.meta(2).id;
        let template = Scene {
            variant: Variant::History,
            history: Some(History {
                video: Some(snapshot.clone()),
                ..Default::default()
            }),
            ..Default::default()
        };
        project.insert_layer(3, template.layer(), Default::default());
        let mut source = snapshot.clone();
        source.has_audio = true;
        source.duration = 4.0;
        source.trim = 0.5;
        source.speed = 1.5;
        source.asset_ref = Some("Video assets/old.mp4".into());
        let extracted = source
            .timeline_audio("River footage", 1., 3., [1., 3.])
            .unwrap();
        let (first, second) = crate::timeline::split_audio(&extracted, 2.).unwrap();
        project.audio.extend([first, second]);
        let mut unrelated = extracted;
        unrelated.path = dir.join("other.wav");
        unrelated.asset_ref = None;
        project.audio.push(unrelated);
        project
            .tracking
            .insert(crate::tracking::Track {
                asset: snapshot.asset_id.clone(),
                corrections: vec![crate::tracking::Sample {
                    time: 1.0,
                    ..Default::default()
                }],
                ..Default::default()
            })
            .unwrap();
        std::fs::remove_file(&old).unwrap();
        let verified = verify_relink(
            owner,
            snapshot.clone(),
            new.clone(),
            true,
            &AtomicBool::new(false),
        )
        .unwrap();
        let mut stale = project.clone();
        stale.layers[2].stored_video_mut().unwrap().path = "other".into();
        let before = stale.clone();
        assert!(!verified.apply(&mut stale));
        assert_eq!(stale, before);
        let before = project.clone();
        assert!(verified.apply(&mut project));
        for layer in &project.layers {
            let video = layer.stored_video().unwrap();
            assert_eq!(video.path, new);
            assert_eq!(video.asset_id, snapshot.asset_id);
        }
        assert_eq!(project.tracking, before.tracking);
        for (mut expected, clip) in before.audio.into_iter().take(2).zip(&project.audio) {
            expected.path = new.clone();
            expected.asset_ref = None;
            assert_eq!(expected, *clip);
        }
        assert_eq!(project.audio[2].path, dir.join("other.wav"));
        std::fs::write(&new, b"DIFFER!").unwrap();
        assert!(verify_relink(owner, snapshot, new, true, &AtomicBool::new(false)).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn changed_candidate_and_cancelled_job_never_publish() {
        let dir = fixture();
        let old = dir.join("old");
        let new = dir.join("new");
        std::fs::write(&old, b"abc").unwrap();
        std::fs::write(&new, b"abc").unwrap();
        let mut project = project(
            &old,
            Some(Fingerprint::read(&old, &AtomicBool::new(false)).unwrap()),
        );
        let owner = project.meta(0).id;
        let crate::project::Layer::Overlay { media, .. } = &project.layers[0] else {
            panic!()
        };
        let snapshot = media.video.as_ref().unwrap().clone();
        let verified = verify_relink(
            owner,
            snapshot.clone(),
            new.clone(),
            true,
            &AtomicBool::new(false),
        )
        .unwrap();
        replace_test_footage(&new);
        let before = project.clone();
        assert!(!verified.apply(&mut project));
        assert_eq!(project, before);
        let mut job = RelinkJob::start(owner, snapshot, new, true);
        job.cancel();
        let start = Instant::now();
        loop {
            if let Some(result) = job.poll() {
                assert!(result.is_err());
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(2));
            std::thread::yield_now();
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    #[ignore = "requires FFmpeg"]
    fn missing_untracked_legacy_source_refreshes_video_metadata() {
        let dir = fixture();
        let new = dir.join("new.mkv");
        assert!(
            std::process::Command::new(crate::export::ffmpeg_path())
                .args([
                    "-v",
                    "error",
                    "-y",
                    "-f",
                    "lavfi",
                    "-protocol_whitelist", "file,pipe,fd", "-i",
                    "color=red:s=120x80:r=5:d=2",
                    "-c:v",
                    "ffv1"
                ])
                .arg(&new)
                .status()
                .unwrap()
                .success()
        );
        let mut project = project(&dir.join("missing"), None);
        let owner = project.meta(0).id;
        let crate::project::Layer::Overlay { media, .. } = &project.layers[0] else {
            panic!()
        };
        let snapshot = media.video.as_ref().unwrap().clone();
        assert!(
            verify_relink(
                owner,
                snapshot.clone(),
                new.clone(),
                true,
                &AtomicBool::new(false)
            )
            .is_err()
        );
        let verified = verify_relink(owner, snapshot, new, false, &AtomicBool::new(false)).unwrap();
        assert!(verified.apply(&mut project));
        for layer in &project.layers {
            let crate::project::Layer::Overlay {
                media,
                aspect,
                png_base64,
                ..
            } = layer
            else {
                panic!()
            };
            let video = media.video.as_ref().unwrap();
            assert!((video.duration - 2.0).abs() < 0.01);
            assert!((aspect - 2.0 / 3.0).abs() < 0.001);
            assert!(!png_base64.is_empty());
            assert!(video.fingerprint.is_some());
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn loaded_estimates_verify_without_rewriting_portable_references() {
        let dir = fixture();
        let file = dir.join("source");
        std::fs::write(&file, b"abc").unwrap();
        let fingerprint = Fingerprint::read(&file, &AtomicBool::new(false)).unwrap();
        let mut project = project(&file, Some(fingerprint.clone()));
        let owner = project.meta(0).id;
        let crate::project::Layer::Overlay { media, .. } = &mut project.layers[0] else {
            panic!()
        };
        let video = media.video.as_mut().unwrap();
        video.asset_ref = Some("assets/source.mkv".into());
        let snapshot = video.clone();
        let track = project
            .tracking
            .insert(crate::tracking::Track {
                asset: snapshot.asset_id.clone(),
                analysis_fingerprint: Some(fingerprint),
                samples: vec![crate::tracking::Sample {
                    confidence: 0.1,
                    ..Default::default()
                }],
                intervals: vec![[0.0, 1.0]],
                ..Default::default()
            })
            .unwrap();
        let binding = crate::tracking::Binding {
            owner,
            track,
            ..Default::default()
        };
        project.meta_mut(1).attachment = Some(binding.clone());
        assert!(ensure_estimates_current(&project).is_err());
        let mut job = RelinkJob::verify(owner, snapshot);
        let before = project.clone();
        let start = Instant::now();
        loop {
            if let Some(result) = job.poll() {
                assert!(result.unwrap().apply(&mut project));
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(2));
            std::thread::yield_now();
        }
        assert_eq!(project, before);
        ensure_estimates_current(&project).unwrap();
        assert!(
            crate::tracking::resolve(&project, &binding, 0.5).is_none(),
            "verified low confidence still hides followers"
        );
        replace_test_footage(&file);
        assert!(ensure_estimates_current(&project).is_err());
        assert!(verify_estimated_sources(&mut project, &AtomicBool::new(false)).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn export_source_preflight_rejects_untagged_analysis_and_checks_saved_digest() {
        let dir = fixture();
        let file = dir.join("source");
        std::fs::write(&file, b"abc").unwrap();
        let fingerprint = Fingerprint::read(&file, &AtomicBool::new(false)).unwrap();
        let mut project = project(&file, Some(fingerprint.clone()));
        let owner = project.meta(0).id;
        let crate::project::Layer::Overlay { media, .. } = &project.layers[0] else {
            panic!()
        };
        let asset = media.video.as_ref().unwrap().asset_id.clone();
        let id = project
            .tracking
            .insert(crate::tracking::Track {
                asset,
                samples: vec![crate::tracking::Sample::default()],
                intervals: vec![[0.0, 1.0]],
                ..Default::default()
            })
            .unwrap();
        project.meta_mut(1).attachment = Some(crate::tracking::Binding {
            owner,
            track: id,
            ..Default::default()
        });
        assert!(verify_estimated_sources(&mut project, &AtomicBool::new(false)).is_err());
        project.tracking.tracks[0].analysis_fingerprint = Some(fingerprint);
        verify_estimated_sources(&mut project, &AtomicBool::new(false)).unwrap();
        ensure_estimates_current(&project).unwrap();
        let mut loaded: crate::project::Project =
            serde_json::from_str(&serde_json::to_string(&project).unwrap()).unwrap();
        assert!(ensure_estimates_current(&loaded).is_err());
        assert!(verify_estimated_sources(&mut loaded, &AtomicBool::new(true)).is_err());
        verify_estimated_sources(&mut loaded, &AtomicBool::new(false)).unwrap();
        ensure_estimates_current(&loaded).unwrap();
        let called = std::cell::Cell::new(false);
        assert!(
            checked_render(&loaded, || {
                called.set(true);
                std::fs::write(&file, b"changed during drawing").unwrap();
                Ok(())
            })
            .is_err()
        );
        assert!(called.get());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn hidden_followers_do_not_require_unused_estimate_sources() {
        let mut project = project(std::path::Path::new("missing"), None);
        let owner = project.meta(0).id;
        let crate::project::Layer::Overlay { media, .. } = &project.layers[0] else {
            panic!()
        };
        let track = project
            .tracking
            .insert(crate::tracking::Track {
                asset: media.video.as_ref().unwrap().asset_id.clone(),
                samples: vec![crate::tracking::Sample::default()],
                ..Default::default()
            })
            .unwrap();
        project.meta_mut(1).attachment = Some(crate::tracking::Binding {
            owner,
            track,
            ..Default::default()
        });
        project.meta_mut(1).hidden = true;
        ensure_estimates_current(&project).unwrap();
        project.meta_mut(1).hidden = false;
        project.meta_mut(0).hidden = true;
        ensure_estimates_current(&project).unwrap();
    }

    #[test]
    fn failed_verification_waits_for_retry_or_file_change_and_abandonment_is_owned() {
        let dir = fixture();
        let file = dir.join("source");
        std::fs::write(&file, b"abc").unwrap();
        let fingerprint = Fingerprint::read(&file, &AtomicBool::new(false)).unwrap();
        let mut video = VideoClip {
            path: file.clone(),
            fingerprint: Some(fingerprint.clone()),
            ..Default::default()
        };
        assert!(video.needs_verification(&fingerprint));
        video.verification_failed = Some(SourceKey::new(&file, Some(fingerprint.clone())));
        assert!(!video.needs_verification(&fingerprint));
        replace_test_footage(&file);
        assert!(video.needs_verification(&fingerprint));
        let mut job = RelinkJob::verify(LayerId(1), video);
        job.abandon();
        assert!(job.is_abandoned());
        let start = Instant::now();
        loop {
            if let Some(result) = job.poll() {
                assert!(result.is_err());
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(2));
            std::thread::yield_now();
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn legacy_relink_builds_baseline_from_original_and_roundtrips() {
        let dir = fixture();
        let old = dir.join("old");
        let new = dir.join("new");
        std::fs::write(&new, b"footage").unwrap();
        let mut project = project(&old, None);
        let owner = project.meta(0).id;
        let crate::project::Layer::Overlay { media, .. } = &project.layers[0] else {
            panic!()
        };
        let snapshot = media.video.as_ref().unwrap().clone();
        assert!(
            verify_relink(
                owner,
                snapshot.clone(),
                new.clone(),
                true,
                &AtomicBool::new(false)
            )
            .is_err()
        );
        std::fs::write(&old, b"footage").unwrap();
        let verified = verify_relink(owner, snapshot, new, true, &AtomicBool::new(false)).unwrap();
        assert!(verified.apply(&mut project));
        let encoded = serde_json::to_string(&project).unwrap();
        let saved: crate::project::Project = serde_json::from_str(&encoded).unwrap();
        assert_eq!(saved, project);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
