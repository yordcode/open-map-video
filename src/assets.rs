//! Portable project copies with sibling, content-addressed audio and video assets.
use crate::project::{self, Project};
use anyhow::Context as _;
use std::io::Read;
use std::path::{Path, PathBuf};

pub fn bundle(project: &Project, destination: &Path) -> anyhow::Result<PathBuf> {
    let destination = std::path::absolute(destination)?;
    let parent = destination
        .parent()
        .context("Project needs a parent directory")?;
    let name = destination
        .file_name()
        .context("Project needs a file name")?
        .to_string_lossy();
    let folder = format!("{name}.assets");
    let asset_dir = parent.join(&folder);
    let mut copy = project.clone();
    // Check every linked file before creating the destination or copying assets.
    for clip in &copy.audio {
        validate_source(&clip.path, "audio")?;
    }
    for video in copy
        .layers
        .iter_mut()
        .filter_map(project::Layer::stored_video_mut)
    {
        validate_source(&video.path, "video")?;
    }
    std::fs::create_dir_all(parent)?;
    for clip in &mut copy.audio {
        std::fs::create_dir_all(&asset_dir)?;
        let path = copy_asset(&clip.path, &asset_dir)?;
        let name = path
            .file_name()
            .context("Asset has no name")?
            .to_string_lossy();
        clip.asset_ref = Some(format!("{folder}/{name}"));
        clip.path = PathBuf::from(clip.asset_ref.as_ref().unwrap());
    }
    for layer in &mut copy.layers {
        if let Some(video) = layer.stored_video_mut() {
            std::fs::create_dir_all(&asset_dir)?;
            let path = copy_asset(&video.path, &asset_dir)?;
            video.asset_ref = Some(format!(
                "{folder}/{}",
                path.file_name()
                    .context("Video asset has no filename")?
                    .to_string_lossy()
            ));
            video.path = video.asset_ref.as_ref().unwrap().into();
        }
    }
    project::save(&copy, &destination)?;
    Ok(destination)
}

fn validate_source(path: &Path, kind: &str) -> anyhow::Result<()> {
    // a bundle copies only media, whatever other file a project file names
    let media = path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        crate::app::AUDIO_EXT
            .iter()
            .chain(&crate::app::VIDEO_EXT)
            .any(|m| m.eq_ignore_ascii_case(e))
    });
    anyhow::ensure!(
        media,
        "The {kind} asset is not an audio or video file: {}",
        path.display()
    );
    let file = std::fs::File::open(path)
        .with_context(|| format!("Could not read {kind} asset {}", path.display()))?;
    anyhow::ensure!(
        file.metadata()?.is_file(),
        "The {kind} asset is not a file: {}",
        path.display()
    );
    Ok(())
}

fn digest(path: &Path) -> anyhow::Result<u64> {
    let mut file = std::fs::File::open(path)?;
    let mut buffer = [0; 65536];
    let mut hash = 0xcbf29ce484222325u64;
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            return Ok(hash);
        }
        for byte in &buffer[..n] {
            hash = (hash ^ *byte as u64).wrapping_mul(0x100000001b3);
        }
    }
}

fn same_content(a: &Path, b: &Path) -> anyhow::Result<bool> {
    if std::fs::metadata(a)?.len() != std::fs::metadata(b)?.len() {
        return Ok(false);
    }
    let (mut a, mut b) = (std::fs::File::open(a)?, std::fs::File::open(b)?);
    let (mut x, mut y) = ([0; 65536], [0; 65536]);
    loop {
        let n = a.read(&mut x)?;
        b.read_exact(&mut y[..n])?;
        if x[..n] != y[..n] {
            return Ok(false);
        }
        if n == 0 {
            return Ok(true);
        }
    }
}

fn copy_asset(source: &Path, dir: &Path) -> anyhow::Result<PathBuf> {
    let hash =
        digest(source).with_context(|| format!("Could not read asset {}", source.display()))?;
    let ext = source.extension().unwrap_or_default().to_string_lossy();
    let mut staged = None;
    for suffix in 0u64.. {
        let path = dir.join(format!("{hash:016x}-{suffix}.{ext}"));
        loop {
            if path.try_exists()? {
                let candidate = staged
                    .as_ref()
                    .map_or(source, tempfile::NamedTempFile::path);
                if same_content(candidate, &path)? {
                    return Ok(path);
                }
                break; // verify bytes even on a hash collision
            }
            let temporary = match staged.take() {
                Some(temporary) => temporary,
                None => {
                    let mut input = std::fs::File::open(source)?;
                    let mut temporary = tempfile::NamedTempFile::new_in(dir)?;
                    std::io::copy(&mut input, &mut temporary)?;
                    temporary.as_file().sync_all()?;
                    anyhow::ensure!(
                        digest(temporary.path())? == hash,
                        "Asset changed while being copied: {}",
                        source.display(),
                    );
                    temporary
                }
            };
            match temporary.persist_noclobber(&path) {
                Ok(_) => return Ok(path),
                Err(error) if error.error.kind() == std::io::ErrorKind::AlreadyExists => {
                    staged = Some(error.file);
                }
                Err(error) => return Err(error.error.into()),
            }
        }
    }
    unreachable!()
}

/// A UNC share or device path (`\\host\share`, `\\?\`, `//host/share` on Windows). Opening one
/// from a project makes Windows connect to that host and can leak the user's NTLM hash.
fn network_path(raw: &str) -> bool {
    raw.starts_with(r"\\") || (cfg!(windows) && raw.starts_with("//"))
}

/// A network path from a project file becomes the same file name beside the project: never
/// contacted, and still found if the user copies the file there; otherwise relinkable as missing.
fn localise(path: &mut std::path::PathBuf, parent: &Path) {
    if network_path(&path.to_string_lossy()) {
        let raw = path.to_string_lossy().replace('\\', "/");
        let name = raw.rsplit('/').find(|s| !s.is_empty()).unwrap_or("missing").to_owned();
        *path = parent.join(name);
    }
}

/// Resolve relative references once on load, keeping playback/export independent of the working directory.
pub fn resolve(project: &mut Project, project_file: &Path) -> anyhow::Result<()> {
    let file = std::path::absolute(project_file)?;
    let parent = file.parent().context("Project needs a parent directory")?;
    for clip in &mut project.audio {
        localise(&mut clip.path, parent);
        let raw = clip.path.to_string_lossy();
        if crate::sound_library::is_reference(&raw) {
            let reference = raw.into_owned();
            // An unknown or unwritable sound leaves the clip missing (relinkable), not the project unloadable.
            match crate::sound_library::resolve(&reference) {
                Ok(path) => clip.path = path,
                Err(error) => eprintln!("{error:#}"),
            }
            clip.asset_ref = Some(reference);
            continue;
        }
        let foreign_drive = raw.as_bytes().get(1) == Some(&b':')
            && raw.as_bytes().first().is_some_and(u8::is_ascii_alphabetic);
        if clip.path.is_relative() && !foreign_drive {
            let reference = raw.replace('\\', "/");
            clip.path = parent.join(&reference);
            clip.asset_ref = Some(reference);
        }
    }
    for layer in &mut project.layers {
        if let Some(video) = layer.stored_video_mut() {
            localise(&mut video.path, parent);
            let raw = video.path.to_string_lossy();
            let foreign = raw.as_bytes().get(1) == Some(&b':')
                && raw.as_bytes().first().is_some_and(u8::is_ascii_alphabetic);
            if video.path.is_relative() && !foreign {
                let reference = raw.replace('\\', "/");
                video.path = parent.join(&reference);
                video.asset_ref = Some(reference);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project;
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);

    #[test]
    fn bundles_copy_only_media_files() {
        let tmp = tempfile::tempdir().unwrap();
        let secret = tmp.path().join("id_rsa");
        std::fs::write(&secret, b"key").unwrap();
        let mut p = Project::default();
        p.audio.push(clip(secret));
        let error = bundle(&p, &tmp.path().join("out.omv")).unwrap_err();
        assert!(format!("{error:#}").contains("not an audio or video file"), "{error:#}");
        assert!(!tmp.path().join("out.omv.assets").exists());
    }

    #[test]
    fn network_media_paths_are_never_opened() {
        let parent = Path::new("/projects/trip");
        for raw in [r"\\host\share\a.mp3", r"\\?\UNC\host\share\a.mp3"] {
            let mut path = std::path::PathBuf::from(raw);
            localise(&mut path, parent);
            assert_eq!(path, parent.join("a.mp3"), "{raw}");
        }
        let mut local = std::path::PathBuf::from("/Users/me/a.mp3");
        localise(&mut local, parent);
        assert_eq!(local, Path::new("/Users/me/a.mp3"));
    }
    struct Temp(PathBuf);
    impl Temp {
        fn new() -> Self {
            let p = std::env::temp_dir().join(format!(
                "omv-assets-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir_all(&p).unwrap();
            Self(p)
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn clip(path: PathBuf) -> crate::project::AudioClip {
        serde_json::from_value(serde_json::json!({"path":path,"start":0,"volume":1,"length":2}))
            .unwrap()
    }

    #[test]
    fn portable_bundle_survives_edit_save_and_second_move() {
        let tmp = Temp::new();
        let source = tmp.0.join("audio.wav");
        std::fs::write(&source, b"sound").unwrap();
        let mut project = Project::default();
        project.audio.push(clip(source));
        let destination = tmp.0.join("first/project.omv");
        bundle(&project, &destination).unwrap();
        let mut opened = project::load(&destination).unwrap();
        opened.duration = 9.0;
        project::save(&opened, &destination).unwrap();
        let raw: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&destination).unwrap()).unwrap();
        assert!(!Path::new(raw["audio"][0]["path"].as_str().unwrap()).is_absolute());
        std::fs::rename(tmp.0.join("first"), tmp.0.join("second")).unwrap();
        let moved = project::load(&tmp.0.join("second/project.omv")).unwrap();
        assert_eq!(std::fs::read(&moved.audio[0].path).unwrap(), b"sound");
    }
    #[test]
    fn unknown_builtin_sound_keeps_project_loadable_and_saves_reference_back() {
        let tmp = Temp::new();
        let mut project = Project::default();
        project.audio.push(clip("omv-sfx:v1/not-in-this-build".into()));
        let path = tmp.0.join("project.omv.json");
        project::save(&project, &path).unwrap();
        let opened = project::load(&path).unwrap();
        assert!(!opened.audio[0].path.exists());
        project::save(&opened, &path).unwrap();
        assert!(std::fs::read_to_string(&path).unwrap().contains("omv-sfx:v1/not-in-this-build"));
    }
    #[test]
    fn windows_relative_bundle_reference_loads_on_this_platform() {
        let tmp = Temp::new();
        std::fs::create_dir(tmp.0.join("project.assets")).unwrap();
        std::fs::write(tmp.0.join("project.assets/audio.wav"), b"sound").unwrap();
        let mut project = Project::default();
        project.audio.push(clip("project.assets\\audio.wav".into()));
        let path = tmp.0.join("project.omv.json");
        project::save(&project, &path).unwrap();
        let opened = project::load(&path).unwrap();
        assert_eq!(std::fs::read(&opened.audio[0].path).unwrap(), b"sound");
    }
    #[test]
    fn recovery_and_save_as_use_resolved_audio_paths() {
        let tmp = Temp::new();
        let source = tmp.0.join("audio.wav");
        std::fs::write(&source, b"sound").unwrap();
        let mut project = Project::default();
        project.audio.push(clip(source));
        let destination = tmp.0.join("first/project.omv.json");
        bundle(&project, &destination).unwrap();
        let opened = project::load(&destination).unwrap();
        let recovery = crate::recovery::write_snapshot(&opened, &tmp.0.join("recovery")).unwrap();
        assert_eq!(
            std::fs::read(&project::load(&recovery).unwrap().audio[0].path).unwrap(),
            b"sound"
        );
        std::fs::create_dir(tmp.0.join("elsewhere")).unwrap();
        let other = tmp.0.join("elsewhere/new.omv.json");
        project::save(&opened, &other).unwrap();
        assert_eq!(
            std::fs::read(&project::load(&other).unwrap().audio[0].path).unwrap(),
            b"sound"
        );
    }

    #[test]
    fn bundle_survives_directory_move() {
        let tmp = Temp::new();
        let source = tmp.0.join("source.wav");
        std::fs::write(&source, b"sound").unwrap();
        let mut p = Project::default();
        p.audio.push(clip(source));
        let destination = tmp.0.join("portable/project.omv.json");
        bundle(&p, &destination).unwrap();
        let raw: Project = serde_json::from_slice(&std::fs::read(&destination).unwrap()).unwrap();
        assert!(raw.audio[0].path.is_relative());
        std::fs::rename(tmp.0.join("portable"), tmp.0.join("moved")).unwrap();
        let loaded = project::load(&tmp.0.join("moved/project.omv.json")).unwrap();
        assert_eq!(std::fs::read(&loaded.audio[0].path).unwrap(), b"sound");
    }

    #[test]
    fn duplicate_names_do_not_collide() {
        let tmp = Temp::new();
        let mut p = Project::default();
        for (dir, data) in [("one", b"first".as_slice()), ("two", b"second".as_slice())] {
            std::fs::create_dir(tmp.0.join(dir)).unwrap();
            let path = tmp.0.join(dir).join("sound.wav");
            std::fs::write(&path, data).unwrap();
            p.audio.push(clip(path));
        }
        let destination = tmp.0.join("copy/project.omv.json");
        bundle(&p, &destination).unwrap();
        let loaded = project::load(&destination).unwrap();
        assert_ne!(loaded.audio[0].path, loaded.audio[1].path);
        assert_eq!(std::fs::read(&loaded.audio[0].path).unwrap(), b"first");
        assert_eq!(std::fs::read(&loaded.audio[1].path).unwrap(), b"second");
    }

    #[test]
    fn concurrent_copies_publish_one_complete_asset() {
        let tmp = Temp::new();
        let source = tmp.0.join("shared.wav");
        let assets = tmp.0.join("assets");
        let bytes = vec![42; 1024 * 1024];
        std::fs::write(&source, &bytes).unwrap();
        std::fs::create_dir(&assets).unwrap();
        let gate = std::sync::Barrier::new(4);
        let paths = std::thread::scope(|scope| {
            (0..4)
                .map(|_| {
                    scope.spawn(|| {
                        gate.wait();
                        copy_asset(&source, &assets).unwrap()
                    })
                })
                .collect::<Vec<_>>()
                .into_iter()
                .map(|thread| thread.join().unwrap())
                .collect::<Vec<_>>()
        });
        assert!(paths.iter().all(|path| *path == paths[0]));
        assert_eq!(std::fs::read(&paths[0]).unwrap(), bytes);
        assert_eq!(std::fs::read_dir(assets).unwrap().count(), 1);
    }

    #[test]
    fn missing_asset_reports_original_path() {
        let tmp = Temp::new();
        let mut p = Project::default();
        let missing = tmp.0.join("missing.wav");
        p.audio.push(clip(missing.clone()));
        assert!(
            format!("{:#}", bundle(&p, &tmp.0.join("out.omv.json")).unwrap_err())
                .contains(&missing.display().to_string())
        );
    }

    #[test]
    fn missing_video_stops_bundle_before_copying_audio() {
        let tmp = Temp::new();
        let audio = tmp.0.join("tone.wav");
        std::fs::write(&audio, b"sound").unwrap();
        let missing = tmp.0.join("ရန်ကုန်.mkv");
        let mut project = Project::default();
        project.audio.push(clip(audio));
        let mut layer =
            project::Layer::new_overlay([96.1, 16.8], String::new(), 1., "Footage".into(), 3.);
        let project::Layer::Overlay { media, .. } = &mut layer else {
            unreachable!()
        };
        media.video = Some(crate::video::VideoClip {
            path: missing.clone(),
            ..Default::default()
        });
        project.layers.push(layer);
        let destination = tmp.0.join("portable/scene.omv");
        let error = bundle(&project, &destination).unwrap_err();
        assert!(format!("{error:#}").contains(&missing.display().to_string()));
        assert!(!destination.parent().unwrap().exists());
    }

    #[test]
    fn bundle_failure_leaves_source_unchanged() {
        let tmp = Temp::new();
        let destination = tmp.0.join("existing.omv.json");
        project::save(&Project::default(), &destination).unwrap();
        let bytes = std::fs::read(&destination).unwrap();
        let mut p = Project::default();
        p.audio.push(clip(tmp.0.join("missing.wav")));
        assert!(bundle(&p, &destination).is_err());
        assert_eq!(std::fs::read(destination).unwrap(), bytes);
    }
}
