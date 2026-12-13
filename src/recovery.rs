//! Rotating crash recovery, separate from explicit project saves.
use crate::project::{self, Project};
use std::path::{Path, PathBuf};

fn generations(dir: &Path) -> anyhow::Result<Vec<PathBuf>> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(e.into()),
    };
    let mut paths = vec![];
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with("snapshot-")
            && name.ends_with(".omv.json")
            && entry.file_type()?.is_file()
        {
            paths.push(entry.path());
        }
    }
    paths.sort();
    paths.reverse();
    Ok(paths)
}

pub fn write_snapshot(project: &Project, dir: &Path) -> anyhow::Result<PathBuf> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    std::fs::create_dir_all(dir)?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_nanos();
    let path = dir.join(format!(
        "snapshot-{stamp:020}-{}-{:06}.omv.json",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    project::save(project, &path)?;
    // Validate before pruning: a bad snapshot must never displace a good recovery.
    project::load(&path)?;
    // Keep the newest three valid generations; anything older goes unread.
    let mut valid = 0;
    for old in generations(dir)? {
        if valid >= 3 {
            std::fs::remove_file(old)?;
        } else if old == path || project::load(&old).is_ok() {
            valid += 1;
        }
    }
    Ok(path)
}

/// Written on a clean quit; snapshots older than it are kept on disk but no longer offered.
const CLEAN_MARKER: &str = "clean";

// A clean marker and a new snapshot can share a filesystem timestamp.
// Remember exactly which snapshots existed at clean shutdown to break ties.
fn write_clean_marker(dir: &Path) -> anyhow::Result<()> {
    let names = generations(dir)?.into_iter()
        .filter_map(|path| path.file_name()?.to_str().map(str::to_owned))
        .collect::<Vec<_>>();
    std::fs::write(dir.join(CLEAN_MARKER), format!("v1\n{}", names.join("\n")))?;
    Ok(())
}

pub fn latest(dir: &Path) -> anyhow::Result<Option<PathBuf>> {
    let modified = |path: &Path| std::fs::metadata(path).and_then(|meta| meta.modified()).ok();
    let marker = dir.join(CLEAN_MARKER);
    let clean = modified(&marker);
    let names = std::fs::read_to_string(marker).unwrap_or_default();
    Ok(generations(dir)?.into_iter().find(|path| {
        let newer = clean.is_none_or(|clean| modified(path).is_some_and(|time| {
            time > clean || (time == clean && names.starts_with("v1\n")
                && !names.lines().any(|n| path.file_name() == Some(n.as_ref())))
        }));
        newer && project::load(path).is_ok_and(|project| has_content(&project))
    }))
}

/// A project with nothing placed on it is not worth offering, and must not hide older work.
fn has_content(project: &Project) -> bool {
    !(project.layers.is_empty()
        && project.stops.is_empty()
        && project.flags.is_empty()
        && project.audio.is_empty())
}

/// A session owns one writer; polling never waits for disk I/O.
pub struct Session {
    dir: PathBuf,
    observed: Project,
    saved: Project,
    /// The project as last opened or explicitly saved: quitting in this state needs no recovery.
    /// None for a recovered project, which exists nowhere else until it is saved.
    clean: Option<Project>,
    /// Snapshots this session wrote, the only ones it may delete.
    written: Vec<PathBuf>,
    changed_at: std::time::Instant,
    pending: Option<(Project, std::thread::JoinHandle<anyhow::Result<PathBuf>>)>,
}

impl Session {
    pub fn new(dir: PathBuf, project: &Project) -> Self {
        Self {
            dir,
            observed: project.clone(),
            saved: project.clone(),
            clean: Some(project.clone()),
            written: vec![],
            changed_at: std::time::Instant::now(),
            pending: None,
        }
    }

    fn due(&self, now: std::time::Instant) -> bool {
        self.pending.is_none()
            && self.observed != self.saved
            && now.duration_since(self.changed_at).as_secs() >= 5
    }

    fn finish(&mut self) -> anyhow::Result<()> {
        if let Some((project, job)) = self.pending.take() {
            let path = job
                .join()
                .map_err(|_| anyhow::anyhow!("Recovery writer stopped unexpectedly"))??;
            self.written.push(path);
            self.saved = project;
        }
        Ok(())
    }

    pub fn tick(&mut self, project: &Project) -> anyhow::Result<()> {
        let now = std::time::Instant::now();
        if *project != self.observed {
            self.observed = project.clone();
            self.changed_at = now;
        }
        if self
            .pending
            .as_ref()
            .is_some_and(|(_, job)| job.is_finished())
        {
            self.finish()?;
        }
        if self.due(now) {
            self.start_write(project)?;
        }
        Ok(())
    }

    fn start_write(&mut self, project: &Project) -> anyhow::Result<()> {
        let snapshot = project.clone();
        let copy = snapshot.clone();
        let dir = self.dir.clone();
        let job = std::thread::Builder::new()
            .name("project recovery".into())
            .spawn(move || write_snapshot(&copy, &dir))?;
        self.pending = Some((snapshot, job));
        Ok(())
    }

    /// Poll or start a recovery write without waiting for the disk.
    pub fn poll_snapshot(&mut self, project: &Project) -> anyhow::Result<bool> {
        if let Some((_, job)) = &self.pending {
            if !job.is_finished() {
                return Ok(false);
            }
            self.finish()?;
        }
        if *project == self.saved {
            return Ok(true);
        }
        self.start_write(project)?;
        Ok(false)
    }

    /// Flush during shutdown, when the process cannot leave a writer running.
    pub fn flush(&mut self, project: &Project) -> anyhow::Result<()> {
        self.finish()?;
        if self.clean.as_ref() == Some(project) {
            self.discard_written()?;
            std::fs::create_dir_all(&self.dir)?;
            write_clean_marker(&self.dir)?;
        } else if *project != self.saved {
            self.written.push(write_snapshot(project, &self.dir)?);
        }
        self.saved = project.clone();
        self.observed = project.clone();
        Ok(())
    }

    /// The project was saved explicitly: a later quit without edits leaves no recovery behind.
    pub fn mark_clean(&mut self, project: &Project) {
        self.clean = Some(project.clone());
    }

    /// The user chose not to save: forget this session's snapshots so nothing is offered next launch.
    pub fn discard(&mut self, project: &Project) -> anyhow::Result<()> {
        self.finish()?;
        self.discard_written()?;
        std::fs::create_dir_all(&self.dir)?;
        write_clean_marker(&self.dir)?;
        self.saved = project.clone();
        self.observed = project.clone();
        self.clean = Some(project.clone());
        Ok(())
    }

    /// The current project was restored from a snapshot and has not been saved. It is written
    /// again as this session's own snapshot: leaving the previous, clean project wrote the clean
    /// marker, which hides the older snapshot it came from.
    pub fn mark_unsaved(&mut self, project: &Project) -> anyhow::Result<()> {
        self.clean = None;
        self.written.push(write_snapshot(project, &self.dir)?);
        Ok(())
    }

    /// Start tracking another project. Snapshots of the previous one stay unless it was clean.
    pub fn reset(&mut self, project: &Project) {
        if self.clean.as_ref() == Some(&self.saved) {
            let _ = self.discard_written();
        }
        self.written.clear();
        self.observed = project.clone();
        self.saved = project.clone();
        self.clean = Some(project.clone());
    }

    fn discard_written(&mut self) -> std::io::Result<()> {
        for path in self.written.drain(..) {
            match std::fs::remove_file(&path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
                _ => {}
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    struct Temp(PathBuf);
    impl Temp {
        fn new() -> Self {
            let p = std::env::temp_dir().join(format!(
                "omv-recovery-{}-{}",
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

    #[test]
    fn invalid_snapshot_is_not_published() {
        let dir = Temp::new();
        let project = Project { flags: vec![0.0], duration: f32::NAN,
            ..Default::default()
        };
        assert!(write_snapshot(&project, &dir.0).is_err());
        assert!(generations(&dir.0).unwrap().is_empty());
    }

    #[test]
    fn debounce_waits_for_quiet_and_skips_unchanged() {
        use std::time::{Duration, Instant};
        let mut session = Session::new(PathBuf::new(), &Project::default());
        let now = Instant::now();
        session.changed_at = now;
        assert!(!session.due(now + Duration::from_secs(10)));
        session.observed.duration = 8.0;
        assert!(!session.due(now + Duration::from_secs(4)));
        assert!(session.due(now + Duration::from_secs(5)));
    }

    #[test]
    fn recovery_keeps_three_valid_generations() {
        let dir = Temp::new();
        let mut p = Project { flags: vec![0.0], ..Default::default() };
        for n in 1..=5 {
            p.duration = n as f32;
            write_snapshot(&p, &dir.0).unwrap();
        }
        let mut durations: Vec<_> = std::fs::read_dir(&dir.0)
            .unwrap()
            .filter_map(|e| project::load(&e.ok()?.path()).ok())
            .map(|p| p.duration as u32)
            .collect();
        durations.sort();
        assert_eq!(durations, [3, 4, 5]);
        assert_eq!(
            project::load(&latest(&dir.0).unwrap().unwrap())
                .unwrap()
                .duration,
            5.0
        );
    }

    #[test]
    fn truncated_newest_recovers_previous() {
        let dir = Temp::new();
        let first = write_snapshot(&Project { flags: vec![0.0], ..Default::default() }, &dir.0).unwrap();
        let p = Project { flags: vec![0.0], duration: 8.0,
            ..Default::default()
        };
        let newest = write_snapshot(&p, &dir.0).unwrap();
        std::fs::write(newest, "{broken").unwrap();
        assert_eq!(latest(&dir.0).unwrap(), Some(first));
    }

    #[test]
    fn recovery_does_not_replace_explicit_file() {
        let dir = Temp::new();
        let explicit = dir.0.join("work.omv.json");
        project::save(&Project::default(), &explicit).unwrap();
        let original = std::fs::read(&explicit).unwrap();
        let p = Project { flags: vec![0.0], duration: 7.0,
            ..Default::default()
        };
        for _ in 0..5 {
            write_snapshot(&p, &dir.0.join("recovery")).unwrap();
        }
        assert_eq!(std::fs::read(explicit).unwrap(), original);
    }

    #[test]
    fn clean_quit_leaves_no_recovery_but_keeps_older_snapshots() {
        let dir = Temp::new();
        let older = write_snapshot(&Project { flags: vec![0.0], duration: 3.0, ..Default::default() }, &dir.0).unwrap();
        let mut session = Session::new(dir.0.clone(), &Project::default());
        let edited = Project { flags: vec![0.0], duration: 9.0, ..Default::default() };
        session.start_write(&edited).unwrap();
        session.finish().unwrap();
        assert_eq!(generations(&dir.0).unwrap().len(), 2);
        session.mark_clean(&edited);
        session.flush(&edited).unwrap();
        assert_eq!(generations(&dir.0).unwrap(), [older], "only this session's snapshot is deleted");
        assert_eq!(latest(&dir.0).unwrap(), None, "and the older one is no longer offered");
        std::thread::sleep(std::time::Duration::from_millis(20));
        let crash = write_snapshot(&edited, &dir.0).unwrap();
        assert_eq!(latest(&dir.0).unwrap(), Some(crash), "a later crash is offered again");
    }

    #[test]
    fn recovered_project_stays_offered_until_saved() {
        let dir = Temp::new();
        let snapshot = write_snapshot(&Project { flags: vec![0.0], duration: 9.0, ..Default::default() }, &dir.0).unwrap();
        let recovered = project::load(&snapshot).unwrap();
        let mut session = Session::new(dir.0.clone(), &Project::default());
        // the app's order: leaving the clean start-up project writes the clean marker first
        session.flush(&Project::default()).unwrap();
        session.reset(&recovered);
        session.mark_unsaved(&recovered).unwrap();
        session.flush(&recovered).unwrap();
        let clean_time = std::fs::metadata(dir.0.join(CLEAN_MARKER)).unwrap().modified().unwrap();
        for file in generations(&dir.0).unwrap() {
            std::fs::File::options().write(true).open(file).unwrap().set_modified(clean_time).unwrap();
        }
        let offered = latest(&dir.0).unwrap().expect("quitting unchanged must not hide it");
        assert_ne!(offered, snapshot);
        assert_eq!(project::load(&offered).unwrap(), recovered);
    }

    #[test]
    fn discarded_work_is_not_offered_again() {
        let dir = Temp::new();
        let mut session = Session::new(dir.0.clone(), &Project::default());
        let edited = Project { flags: vec![0.0], duration: 9.0, ..Default::default() };
        session.start_write(&edited).unwrap();
        session.discard(&edited).unwrap();
        assert!(generations(&dir.0).unwrap().is_empty());
        assert!(session.poll_snapshot(&edited).unwrap(), "nothing left to preserve");
        assert_eq!(latest(&dir.0).unwrap(), None);
    }

    #[test]
    fn unsaved_quit_keeps_recovery() {
        let dir = Temp::new();
        let mut session = Session::new(dir.0.clone(), &Project::default());
        session.flush(&Project { flags: vec![0.0], duration: 9.0, ..Default::default() }).unwrap();
        let path = latest(&dir.0).unwrap().unwrap();
        assert_eq!(project::load(&path).unwrap().duration, 9.0);
    }

    #[test]
    fn empty_project_snapshot_does_not_hide_older_work() {
        let dir = Temp::new();
        let work = write_snapshot(&Project { flags: vec![2.0], ..Default::default() }, &dir.0).unwrap();
        let restyled = Project { style: project::MapStyle::Satellite, ..Default::default() };
        write_snapshot(&restyled, &dir.0).unwrap();
        assert_eq!(latest(&dir.0).unwrap(), Some(work));
    }

    #[test]
    fn empty_directory_has_no_recovery() {
        let dir = Temp::new();
        assert!(latest(&dir.0.join("not-created")).unwrap().is_none());
    }
}
