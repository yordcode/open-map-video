use super::{TileKey, decode, disk_path, tile_bytes};
use eframe::egui::ColorImage;
use std::{
    collections::HashMap,
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, Weak,
        atomic::{AtomicU64, AtomicUsize, Ordering},
    },
    time::SystemTime,
};

const BYTE_LIMIT: u64 = 2 * 1024 * 1024 * 1024;
const SWEEP_INTERVAL_BYTES: u64 = 32 * 1024 * 1024;
const FILE_LIMIT: usize = 50_000;
const FILE_HEADROOM: usize = 2_000;

// Editor and export workers may write to the same directory.
static WRITES: Mutex<()> = Mutex::new(());

pub(super) struct Cache {
    root: PathBuf,
    written: AtomicU64,
    files_written: AtomicUsize,
    ancestors: Mutex<HashMap<TileKey, Weak<ColorImage>>>,
}

impl Cache {
    pub(super) fn new(root: PathBuf) -> Self {
        Self {
            root,
            written: AtomicU64::new(SWEEP_INTERVAL_BYTES),
            files_written: AtomicUsize::new(0),
            ancestors: Mutex::default(),
        }
    }

    pub(super) fn read(&self, key: TileKey) -> Option<ColorImage> {
        let path = disk_path(&self.root, key.url, key.id);
        if !fs::symlink_metadata(&path).ok()?.is_file() {
            return None;
        }
        let mut file = File::options()
            .read(true)
            .write(true)
            .open(&path)
            .or_else(|_| File::open(path))
            .ok()?;
        let image = decode(&tile_bytes(&mut file)?)?;
        let _ = file.set_modified(SystemTime::now());
        Some(image)
    }

    pub(super) fn read_ancestor(&self, key: TileKey) -> Option<Arc<ColorImage>> {
        // a panic elsewhere must not switch tiles off for the session, and disk reads and decoding
        // run without the lock so one slow tile does not hold up the others
        let lock = || self.ancestors.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(image) = lock().get(&key).and_then(Weak::upgrade) {
            return Some(image);
        }
        let image = Arc::new(self.read(key)?);
        let mut ancestors = lock();
        ancestors.retain(|_, cached| cached.strong_count() > 0);
        ancestors.insert(key, Arc::downgrade(&image));
        Some(image)
    }

    pub(super) fn write(&self, key: TileKey, bytes: &[u8]) {
        let _guard = WRITES.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let path = disk_path(&self.root, key.url, key.id);
        let Some(parent) = path.parent() else { return };
        if fs::create_dir_all(parent).is_ok()
            && let Ok(mut file) = tempfile::NamedTempFile::new_in(parent)
            && file.write_all(bytes).is_ok()
            && file.persist(path).is_ok()
        {
            let written = self
                .written
                .fetch_add(bytes.len() as u64, Ordering::Relaxed);
            let files = self.files_written.fetch_add(1, Ordering::Relaxed);
            if written + bytes.len() as u64 >= SWEEP_INTERVAL_BYTES || files + 1 >= FILE_HEADROOM {
                self.sweep_locked();
            }
        }
    }

    pub(super) fn sweep(&self) {
        let _guard = WRITES.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        self.sweep_locked();
    }

    fn sweep_locked(&self) {
        prune(
            &self.root,
            BYTE_LIMIT,
            FILE_LIMIT,
            SWEEP_INTERVAL_BYTES,
            FILE_HEADROOM,
        );
        self.written.store(0, Ordering::Relaxed);
        self.files_written.store(0, Ordering::Relaxed);
    }
}

fn directory_matches(name: &str, depth: usize) -> bool {
    match depth {
        0 => {
            name.len() == 16
                && name
                    .bytes()
                    .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        }
        1 => name
            .parse::<u8>()
            .is_ok_and(|z| z < 32 && name == z.to_string()),
        _ => name.parse::<u32>().is_ok_and(|x| name == x.to_string()),
    }
}

fn tile_file(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|ext| ext.to_str()),
        Some("png" | "jpg" | "webp")
    ) && path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .is_some_and(|y| directory_matches(y, 2))
}

fn collect(dir: &Path, depth: usize, tiles: &mut Vec<(SystemTime, u64, PathBuf)>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if depth < 3 {
            if kind.is_dir()
                && entry
                    .file_name()
                    .to_str()
                    .is_some_and(|name| directory_matches(name, depth))
            {
                collect(&entry.path(), depth + 1, tiles);
            }
        } else if kind.is_file()
            && tile_file(&entry.path())
            && let Ok(metadata) = entry.metadata()
            && let Ok(modified) = metadata.modified()
        {
            tiles.push((modified, metadata.len(), entry.path()));
        }
    }
}

fn prune(
    root: &Path,
    byte_limit: u64,
    file_limit: usize,
    byte_headroom: u64,
    file_headroom: usize,
) {
    if !fs::symlink_metadata(root).is_ok_and(|metadata| metadata.is_dir()) {
        return;
    }
    let mut tiles = Vec::new();
    collect(root, 0, &mut tiles);
    crate::disk_cache::prune(tiles, byte_limit, file_limit, byte_headroom, file_headroom);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geo::TileId;
    use std::time::Duration;

    #[test]
    fn poisoned_ancestor_lock_still_serves_tiles() {
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::new(dir.path().into());
        let key = TileKey { url: "test/{z}/{x}/{y}.png", id: TileId { z: 2, x: 1, y: 1 } };
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbaImage::new(1, 1).write_to(&mut png, image::ImageFormat::Png).unwrap();
        cache.write(key, &png.into_inner());
        std::thread::scope(|scope| {
            let _ = scope
                .spawn(|| {
                    let _held = cache.ancestors.lock().unwrap();
                    panic!("poison the lock");
                })
                .join();
        });
        assert!(cache.ancestors.is_poisoned());
        assert!(cache.read_ancestor(key).is_some());
    }

    #[test]
    fn disk_budget_evicts_old_tiles_and_preserves_other_files() {
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::new(dir.path().into());
        let key = |y| TileKey {
            url: "test/{z}/{x}/{y}.png",
            id: TileId { z: 3, x: 1, y },
        };
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(1, 1, image::Rgba([1, 2, 3, 255]))
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        let png = png.into_inner();
        let now = SystemTime::now();
        let mut paths = Vec::new();
        for y in 0..3 {
            let key = key(y);
            cache.write(key, &png);
            let path = disk_path(dir.path(), key.url, key.id);
            File::options()
                .write(true)
                .open(&path)
                .unwrap()
                .set_modified(now - Duration::from_secs(60 - 10 * u64::from(y)))
                .unwrap();
            paths.push(path);
        }
        assert!(cache.read(key(0)).is_some());
        let unrelated = paths[0].with_file_name("notes.png");
        fs::write(&unrelated, b"notes").unwrap();
        #[cfg(unix)]
        let linked = {
            let link = paths[0].with_file_name("3.png");
            std::os::unix::fs::symlink(&unrelated, &link).unwrap();
            link
        };

        prune(dir.path(), 2 * png.len() as u64, 3, 0, 0);
        assert!(paths[0].exists());
        assert!(!paths[1].exists());
        assert!(paths[2].exists());
        prune(dir.path(), u64::MAX, 1, 0, 0);
        assert!(paths[0].exists());
        assert!(!paths[2].exists());
        assert_eq!(fs::read(unrelated).unwrap(), b"notes");
        #[cfg(unix)]
        assert!(linked.is_symlink());
    }
}
