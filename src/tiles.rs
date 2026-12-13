//! Raster map tiles with a bounded worker queue and an LRU for decoded tiles.

mod disk;

use crate::geo::TileId;
use eframe::egui::ColorImage;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    io::Read,
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{SyncSender, TrySendError, sync_channel},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

const QUEUE_LIMIT: usize = 1024;
const TILE_LIMIT: usize = 1024;
const TILE_BYTES: usize = 160 * 1024 * 1024;
const MAX_TILE_SIDE: u32 = 1024;
const MAX_TILE_RESPONSE: u64 = 8 * 1024 * 1024;
pub(crate) const RETRY_AFTER: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    #[default]
    Bundled,
    Auto,
    Online,
    CacheOnly,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct TileKey {
    pub url: &'static str,
    pub id: TileId,
}

#[derive(Clone)]
pub enum TileState {
    Loading,
    Ready(Arc<ColorImage>),
    Fallback {
        image: Arc<ColorImage>,
        source: TileId,
    },
    Failed,
}

impl TileState {
    fn incomplete(&self) -> bool {
        matches!(self, Self::Fallback { .. } | Self::Failed)
    }
}

struct Entry {
    state: TileState,
    age: Option<u64>,
    bytes: usize,
    retry: Option<Instant>,
}

struct Store {
    tiles: HashMap<TileKey, Entry>,
    settled: BTreeMap<u64, TileKey>,
    visible: HashSet<TileKey>,
    clock: u64,
    bytes: usize,
    byte_limit: usize,
    tile_limit: usize,
    mode: Mode,
}

impl TileKey {
    fn parent(mut self) -> Option<Self> {
        self.id.z = self.id.z.checked_sub(1)?;
        self.id.x >>= 1;
        self.id.y >>= 1;
        Some(self)
    }
}

impl Store {
    fn ancestor(&mut self, mut key: TileKey) -> Option<TileState> {
        while let Some(parent) = key.parent() {
            if let Some(TileState::Ready(image)) = self.tiles.get(&parent).map(|e| &e.state) {
                let image = image.clone();
                self.touch(parent);
                return Some(TileState::Fallback { image, source: parent.id });
            }
            key = parent;
        }
        None
    }

    fn new(mode: Mode) -> Self {
        Self {
            tiles: HashMap::new(),
            settled: BTreeMap::new(),
            visible: HashSet::new(),
            clock: 0,
            bytes: 0,
            byte_limit: TILE_BYTES,
            tile_limit: TILE_LIMIT,
            mode,
        }
    }

    fn remove(&mut self, key: TileKey) {
        if let Some(entry) = self.tiles.remove(&key) {
            if let Some(age) = entry.age {
                self.settled.remove(&age);
            }
            self.bytes -= entry.bytes;
        }
    }

    fn set(&mut self, key: TileKey, state: TileState) {
        self.remove(key);
        let bytes = match &state {
            TileState::Ready(img) | TileState::Fallback { image: img, .. } => {
                img.pixels.len() * std::mem::size_of::<eframe::egui::Color32>()
            }
            _ => 0,
        };
        let retry = (state.incomplete()
            && (matches!(self.mode, Mode::Online | Mode::Auto)
                || (self.mode == Mode::Bundled && streams_in_bundled(key.url))))
            .then(|| Instant::now() + RETRY_AFTER);
        self.tiles.insert(
            key,
            Entry {
                state,
                age: None,
                bytes,
                retry,
            },
        );
        self.bytes += bytes;
        self.touch(key);
        self.trim();
    }

    fn touch(&mut self, key: TileKey) {
        let entry = self.tiles.get_mut(&key).expect("tile is in the store");
        if matches!(entry.state, TileState::Loading) {
            return;
        }
        self.clock += 1;
        if let Some(age) = entry.age.replace(self.clock) {
            self.settled.remove(&age);
        }
        self.settled.insert(self.clock, key);
    }

    fn trim(&mut self) {
        // Keep the working set of the current viewport or render pass intact during transitions.
        if self.bytes <= self.byte_limit && self.settled.len() <= self.tile_limit {
            return;
        }
        let candidates: Vec<_> = self
            .settled
            .values()
            .copied()
            .filter(|key| !self.visible.contains(key))
            .collect();
        for key in candidates {
            if self.bytes <= self.byte_limit && self.settled.len() <= self.tile_limit {
                break;
            }
            self.remove(key);
        }
    }

    fn set_visible(&mut self, keys: &[TileKey]) {
        if self.visible.len() != keys.len() || keys.iter().any(|key| !self.visible.contains(key)) {
            self.visible.clear();
            self.visible.extend(keys);
            self.trim();
        }
    }
}

type States = (Mutex<Store>, Condvar);

pub struct TileCache {
    stop: Arc<AtomicBool>,
    states: Arc<States>,
    tx: Option<SyncSender<TileKey>>,
    local_tx: Option<SyncSender<TileKey>>,
    workers: Vec<JoinHandle<()>>,
}

/// The one on-disk tile cache, shared by the editor, export and snapshot caches.
/// Satellite and Streets download even in the bundled atlas mode.
pub(crate) fn streams_in_bundled(url: &str) -> bool {
    use crate::project::MapStyle;
    [MapStyle::Satellite, MapStyle::Streets]
        .iter()
        .any(|style| style.url() == url)
}

pub fn cache_dir() -> PathBuf {
    dirs::cache_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("openmapvideo")
        .join("tiles")
}

pub fn tile_url(template: &str, id: TileId) -> String {
    template
        .replace("{z}", &id.z.to_string())
        .replace("{x}", &id.x.to_string())
        .replace("{y}", &id.y.to_string())
}

pub fn disk_path(dir: &Path, template: &str, id: TileId) -> PathBuf {
    // FNV-1a matches cached tiles created by earlier versions.
    let h = template.bytes().fold(0xcbf29ce484222325u64, |h, b| {
        (h ^ b as u64).wrapping_mul(0x100000001b3)
    });
    let ext = if template.contains(".png") {
        "png"
    } else {
        "jpg"
    };
    dir.join(format!("{h:016x}/{}/{}/{}.{ext}", id.z, id.x, id.y))
}

fn tile_bytes(source: impl Read) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    source
        .take(MAX_TILE_RESPONSE + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() as u64 <= MAX_TILE_RESPONSE).then_some(bytes)
}

fn decode(bytes: &[u8]) -> Option<ColorImage> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    if !matches!(
        reader.format(),
        Some(image::ImageFormat::Png | image::ImageFormat::Jpeg | image::ImageFormat::WebP)
    ) {
        return None;
    }
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_TILE_SIDE);
    limits.max_image_height = Some(MAX_TILE_SIDE);
    limits.max_alloc = Some(16 * 1024 * 1024);
    reader.limits(limits);
    let img = reader.decode().ok()?.to_rgba8();
    Some(ColorImage::from_rgba_unmultiplied(
        [img.width() as usize, img.height() as usize],
        img.as_raw(),
    ))
}

fn load(
    client: Option<&reqwest::blocking::Client>,
    disk: &disk::Cache,
    key: TileKey,
    current_mode: impl FnOnce() -> Mode,
    preview: impl FnOnce(TileKey, Arc<ColorImage>),
    backoff: &Mutex<HashMap<&'static str, Instant>>,
) -> Option<TileState> {
    if key.url.starts_with("bundled:") {
        return crate::regional_atlas::render(key).map(|image| TileState::Ready(Arc::new(image)));
    }
    if let Some(image) = disk.read(key) {
        return Some(TileState::Ready(Arc::new(image)));
    }
    let mode = current_mode();
    if mode == Mode::Bundled && !streams_in_bundled(key.url) {
        return None;
    }
    let ancestor = || {
        let mut source = key;
        while let Some(parent) = source.parent() {
            if let Some(image) = disk.read_ancestor(parent) {
                return Some((parent, image));
            }
            source = parent;
        }
        None
    };
    let progressive = mode == Mode::Auto && key.url == crate::project::MapStyle::Satellite.url();
    let cached = if progressive { ancestor() } else { None };
    if let Some((parent, image)) = &cached {
        preview(*parent, image.clone());
    }
    if mode != Mode::CacheOnly
        && let Some(image) = download(client, disk, key, backoff)
    {
        return Some(TileState::Ready(Arc::new(image)));
    }
    if !matches!(mode, Mode::Auto | Mode::CacheOnly) {
        return None;
    }
    let (parent, image) = if progressive { cached } else { ancestor() }?;
    Some(TileState::Fallback { image, source: parent.id })
}

fn download(
    client: Option<&reqwest::blocking::Client>,
    disk: &disk::Cache,
    key: TileKey,
    backoff: &Mutex<HashMap<&'static str, Instant>>,
) -> Option<ColorImage> {
    let client = client?;
    // A transport failure should not cost another timeout for each tile of an offline export.
    if backoff.lock().unwrap().get(key.url).is_some_and(|until| *until > Instant::now()) {
        return None;
    }
    let vector_style = crate::water::basemap::Style::from_cache_template(key.url);
    let url = if vector_style.is_some() {
        crate::water::basemap::source_url(client, key.id).ok()?
    } else {
        tile_url(key.url, key.id)
    };
    let response = client.get(url).send().inspect_err(|err| {
        if err.is_connect() || err.is_timeout() {
            backoff.lock().unwrap().insert(key.url, Instant::now() + RETRY_AFTER);
        }
    }).ok()?;
    if response.status() == reqwest::StatusCode::TOO_MANY_REQUESTS {
        let delay = response.headers().get(reqwest::header::RETRY_AFTER)
            .and_then(|v| v.to_str().ok()?.parse::<u32>().ok())
            .map(|secs| Duration::from_secs(secs.into())).unwrap_or(RETRY_AFTER);
        backoff.lock().unwrap().insert(key.url, Instant::now() + delay);
        return None;
    }
    let response = response.error_for_status().ok()?;
    if response
        .content_length()
        .is_some_and(|size| size > MAX_TILE_RESPONSE)
    {
        return None;
    }
    let bytes = tile_bytes(response)?;
    let bytes = if let Some(style) = vector_style {
        let raster = crate::water::basemap::rasterize(style, key.id, &bytes).ok()?;
        let mut png = std::io::Cursor::new(Vec::new());
        raster.write_to(&mut png, image::ImageFormat::Png).ok()?;
        png.into_inner()
    } else {
        bytes
    };
    let image = decode(&bytes)?;
    disk.write(key, &bytes);
    Some(image)
}

impl TileCache {
    #[cfg(test)]
    pub fn without_workers(_cache_dir: PathBuf) -> Self {
        Self {
            stop: Arc::default(),
            states: Arc::new((Mutex::new(Store::new(Mode::Online)), Condvar::new())),
            tx: None,
            local_tx: None,
            workers: vec![],
        }
    }

    #[cfg(test)]
    pub fn insert_ready(&self, key: TileKey, image: Arc<ColorImage>) {
        self.states
            .0
            .lock()
            .unwrap()
            .set(key, TileState::Ready(image));
        self.states.1.notify_all();
    }

    #[cfg(test)]
    pub fn insert_failed(&self, key: TileKey) {
        self.states.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).set(key, TileState::Failed);
        self.states.1.notify_all();
    }

    #[cfg(test)]
    pub fn new(cache_dir: PathBuf, on_ready: Box<dyn Fn() + Send + Sync>) -> Self {
        Self::with_mode(cache_dir, on_ready, Mode::Online)
    }

    pub fn with_mode(
        cache_dir: PathBuf,
        on_ready: Box<dyn Fn() + Send + Sync>,
        mode: Mode,
    ) -> Self {
        let client = reqwest::blocking::Client::builder()
            .user_agent(crate::map_services::USER_AGENT)
            .connect_timeout(Duration::from_secs(3))
            .timeout(Duration::from_secs(10))
            .build()
            .inspect_err(|error| eprintln!("Online map tiles are off: {error}"))
            .ok();
        let states = Arc::new((Mutex::new(Store::new(mode)), Condvar::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = sync_channel::<TileKey>(QUEUE_LIMIT);
        let rx = Arc::new(Mutex::new(rx));
        // Keep the atlas available even when every HTTP worker is waiting on a timeout.
        let (local_tx, local_rx) = sync_channel::<TileKey>(QUEUE_LIMIT);
        let local_rx = Arc::new(Mutex::new(local_rx));
        let disk = Arc::new(disk::Cache::new(cache_dir));
        let on_ready: Arc<dyn Fn() + Send + Sync> = Arc::from(on_ready);
        let backoff = Arc::new(Mutex::new(HashMap::new()));
        let workers = (0..5)
            .map(|worker| {
                let backoff = backoff.clone();
                let (rx, states, client, disk, on_ready, stop) = (
                    if worker == 4 { local_rx.clone() } else { rx.clone() },
                    states.clone(),
                    client.clone(),
                    disk.clone(),
                    on_ready.clone(),
                    stop.clone(),
                );
                std::thread::spawn(move || {
                    if worker == 0 && matches!(mode, Mode::Online | Mode::Auto) {
                        disk.sweep();
                    }
                    loop {
                        let key = rx.lock().unwrap_or_else(std::sync::PoisonError::into_inner).recv();
                        let Ok(key) = key else { break };
                        if stop.load(Ordering::Relaxed) {
                            break;
                        }
                        let mut mode = states.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).mode;
                        let loaded = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            load(client.as_ref(), &disk, key, || {
                                mode = states.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).mode;
                                mode
                            }, |parent, image| {
                                let mut store = states.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                                if !store.tiles.contains_key(&parent) {
                                    store.set(parent, TileState::Ready(image));
                                    drop(store);
                                    on_ready();
                                }
                            }, &backoff)
                        }));
                        let mut store = states.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                        match loaded.unwrap_or(None) {
                            Some(state) if !state.incomplete() || store.mode == mode => {
                                store.set(key, state);
                            }
                            None if store.mode == mode => store.set(key, TileState::Failed),
                            _ => store.remove(key),
                        }
                        drop(store);
                        states.1.notify_all();
                        on_ready();
                    }
                })
            })
            .collect();
        TileCache {
            stop,
            states,
            tx: Some(tx),
            local_tx: Some(local_tx),
            workers,
        }
    }

    pub fn mode(&self) -> Mode {
        self.states.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).mode
    }

    #[cfg(test)]
    pub fn set_mode(&self, mode: Mode) {
        let mut store = self.states.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if store.mode == mode {
            return;
        }
        store.mode = mode;
        let incomplete: Vec<_> = store
            .tiles
            .iter()
            .filter_map(|(&key, entry)| entry.state.incomplete().then_some(key))
            .collect();
        for key in incomplete {
            store.remove(key);
        }
        self.states.1.notify_all();
    }

    pub fn set_visible(&self, keys: &[TileKey]) {
        self.states.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).set_visible(keys);
    }

    fn get_locked(&self, store: &mut Store, key: TileKey) -> TileState {
        if let Some(entry) = store.tiles.get(&key)
            && entry.retry.is_none_or(|time| Instant::now() < time)
        {
            let state = entry.state.clone();
            store.touch(key);
            return state;
        }
        let sender = if key.url.starts_with("bundled:") { &self.local_tx } else { &self.tx };
        match sender.as_ref().map(|tx| tx.try_send(key)) {
            Some(Err(TrySendError::Full(_))) => TileState::Loading,
            Some(Err(TrySendError::Disconnected(_))) => {
                store.set(key, TileState::Failed);
                TileState::Failed
            }
            _ => {
                store.set(key, TileState::Loading);
                TileState::Loading
            }
        }
    }

    pub fn get(&self, key: TileKey) -> TileState {
        let mut store = self.states.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let state = self.get_locked(&mut store, key);
        // Only substitute for painting. Export wait() still tracks the exact request.
        if store.mode == Mode::Auto && key.url == crate::project::MapStyle::Satellite.url()
            && matches!(state, TileState::Loading | TileState::Failed)
        {
            return store.ancestor(key).unwrap_or(state);
        }
        state
    }

    pub(crate) fn has_incomplete(&self, keys: &[TileKey]) -> bool {
        let store = self.states.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        keys.iter().any(|key| {
            store
                .tiles
                .get(key)
                .is_some_and(|entry| entry.state.incomplete())
        })
    }

    /// Blocks until every key has settled, retrying scheduling when the worker queue is full.
    pub fn wait(&self, keys: &[TileKey], timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let mut store = self.states.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        store.set_visible(keys);
        loop {
            let mut waiting = false;
            for &key in keys {
                waiting |= matches!(self.get_locked(&mut store, key), TileState::Loading);
            }
            if !waiting {
                return true;
            }
            let Some(left) = deadline.checked_duration_since(Instant::now()) else {
                return false;
            };
            store = self.states.1.wait_timeout(store, left).unwrap().0;
        }
    }
}

impl Drop for TileCache {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.tx = None;
        self.local_tx = None;
        // idle workers exit at once; one mid-request (up to the 10 s timeout) is left to finish
        // on its own rather than holding up quit
        let deadline = std::time::Instant::now() + Duration::from_millis(300);
        while self.workers.iter().any(|w| !w.is_finished()) && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        for worker in self.workers.drain(..) {
            if worker.is_finished() {
                let _ = worker.join();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    const ID: TileId = TileId { z: 3, x: 5, y: 2 };
    const PORT9: &str = "http://127.0.0.1:9/{z}/{x}/{y}.png";

    fn tmp() -> PathBuf {
        static N: AtomicU32 = AtomicU32::new(0);
        let p = std::env::temp_dir().join(format!(
            "omv-tiles-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }
    fn cache(d: &Path) -> TileCache {
        TileCache::new(d.to_path_buf(), Box::new(|| {}))
    }
    fn after_wait(c: &TileCache, k: TileKey) -> TileState {
        assert!(c.wait(&[k], Duration::from_secs(10)));
        c.get(k)
    }
    #[test]
    #[ignore = "live Esri and OpenFreeMap"]
    fn live_map_sources_cache_and_reopen() {
        use crate::project::MapStyle::*;
        let dir = tempfile::tempdir().unwrap();
        let cache = TileCache::with_mode(dir.path().into(), Box::new(|| {}), Mode::Auto);
        let offline = TileCache::with_mode(dir.path().into(), Box::new(|| {}), Mode::CacheOnly);
        for style in [Satellite, Streets, Detailed] {
            let key = TileKey { url: style.url(), id: TileId { z: 5, x: 24, y: 14 } };
            assert!(matches!(after_wait(&cache, key), TileState::Ready(_)), "{style:?}");
            assert!(matches!(after_wait(&offline, key), TileState::Ready(_)), "{style:?}");
        }
    }

    fn write_png(d: &Path, template: &str) {
        let p = disk_path(d, template, ID);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        image::RgbaImage::from_pixel(1, 1, image::Rgba([1, 2, 3, 255]))
            .save(&p)
            .unwrap();
    }

    #[test]
    fn lru_bounds_decoded_bytes_and_protects_the_visible_working_set() {
        let key = |x| TileKey {
            url: "test",
            id: TileId { z: 3, x, y: 0 },
        };
        let image = Arc::new(ColorImage::filled([1, 1], eframe::egui::Color32::WHITE));
        let mut store = Store::new(Mode::Online);
        store.byte_limit = 8;
        store.tile_limit = 2;
        for x in [1, 2] {
            store.set(key(x), TileState::Ready(image.clone()));
        }
        store.touch(key(1));
        store.set(key(3), TileState::Ready(image.clone()));
        assert!(store.tiles.contains_key(&key(1)));
        assert!(!store.tiles.contains_key(&key(2)));
        assert_eq!(store.bytes, 8);

        store.set_visible(&[key(1), key(3), key(4)]);
        store.set(key(4), TileState::Ready(image));
        assert_eq!(store.bytes, 12);
        store.set_visible(&[key(4)]);
        assert!(store.tiles.contains_key(&key(4)));
        assert_eq!(store.bytes, 8);
        assert_eq!(store.settled.len(), 2);
        assert!(
            store
                .tiles
                .values()
                .all(|entry| matches!(entry.state, TileState::Ready(_)))
        );
    }

    #[test]
    fn cache_only_uses_the_nearest_readable_ancestor_until_online() {
        use std::{io::Write, net::TcpListener};
        let dir = tempfile::tempdir().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let url = Box::leak(
            format!(
                "http://{}/{{z}}/{{x}}/{{y}}.png",
                listener.local_addr().unwrap()
            )
            .into_boxed_str(),
        );
        let hit = TileKey { url, id: ID };
        let miss = TileKey {
            url,
            id: TileId { x: ID.x + 1, ..ID },
        };
        let outside = TileKey {
            url,
            id: TileId { x: 1, ..ID },
        };
        let source = TileId { z: 1, x: 1, y: 0 };
        let corrupt_parent = TileId { z: 2, x: 3, y: 1 };
        write_png(dir.path(), url);
        let png = std::fs::read(disk_path(dir.path(), url, ID)).unwrap();
        for (id, bytes) in [(source, png.as_slice()), (corrupt_parent, b"bad image")] {
            let path = disk_path(dir.path(), url, id);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, bytes).unwrap();
        }
        let cache = TileCache::with_mode(dir.path().into(), Box::new(|| {}), Mode::CacheOnly);
        assert!(matches!(after_wait(&cache, hit), TileState::Ready(_)));
        assert!(matches!(after_wait(&cache, outside), TileState::Failed));
        assert!(
            matches!(after_wait(&cache, miss), TileState::Fallback { source: id, .. } if id == source)
        );
        assert!(!disk_path(dir.path(), url, miss.id).exists());
        assert!(cache.has_incomplete(&[miss]));
        assert_eq!(
            listener.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );

        cache.set_mode(Mode::Online);
        let server = std::thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(4);
            let mut socket = loop {
                match listener.accept() {
                    Ok((socket, _)) => break socket,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        assert!(
                            Instant::now() < deadline,
                            "No request after restoring downloads"
                        );
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    Err(error) => panic!("{error}"),
                }
            };
            // Windows inherits nonblocking mode from the listening socket.
            socket.set_nonblocking(false).unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            assert!(socket.read(&mut [0; 2048]).unwrap() > 0);
            write!(socket, "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", png.len()).unwrap();
            socket.write_all(&png).unwrap();
        });
        assert!(matches!(after_wait(&cache, miss), TileState::Ready(_)));
        server.join().unwrap();
        assert!(!cache.has_incomplete(&[hit, miss]));
    }

    #[test]
    fn a_saturated_queue_does_not_record_unscheduled_tiles() {
        let mut cache = TileCache::without_workers(PathBuf::new());
        let (tx, rx) = sync_channel(1);
        cache.tx = Some(tx);
        let first = TileKey { url: PORT9, id: ID };
        let second = TileKey {
            url: PORT9,
            id: TileId { x: ID.x + 1, ..ID },
        };
        assert!(matches!(cache.get(first), TileState::Loading));
        assert!(matches!(cache.get(second), TileState::Loading));
        assert!(!cache.states.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).tiles.contains_key(&second));
        assert_eq!(rx.recv().unwrap(), first);
        assert!(matches!(cache.get(second), TileState::Loading));
        assert_eq!(rx.recv().unwrap(), second);
    }

    #[test]
    fn decodes_at_most_the_tile_size() {
        let pixels = image::RgbaImage::from_pixel(MAX_TILE_SIDE + 1, 1, image::Rgba([0; 4]));
        let mut bytes = std::io::Cursor::new(Vec::new());
        pixels
            .write_to(&mut bytes, image::ImageFormat::Png)
            .unwrap();
        assert!(decode(&bytes.into_inner()).is_none());
    }

    #[test]
    fn satellite_shows_parent_while_waiting_for_detail() {
        let cache = TileCache::without_workers(Default::default());
        cache.set_mode(Mode::Auto);
        let child = TileKey { url: crate::project::MapStyle::Satellite.url(), id: ID };
        let parent = child.parent().unwrap();
        let image = Arc::new(ColorImage::filled([1, 1], egui::Color32::GREEN));
        cache.insert_ready(parent, image.clone());
        assert!(matches!(cache.get(child), TileState::Fallback { source, .. } if source == parent.id));
        assert!(!cache.wait(&[child], Duration::ZERO));
        cache.insert_ready(child, image);
        assert!(matches!(cache.get(child), TileState::Ready(_)));
    }

    #[test]
    fn auto_uses_cached_parent_offline_and_retries_the_exact_tile() {
        let dir = tempfile::tempdir().unwrap();
        write_png(dir.path(), PORT9);
        let cache = TileCache::with_mode(dir.path().into(), Box::new(|| {}), Mode::Auto);
        let child = TileKey { url: PORT9, id: TileId { z: 4, x: 10, y: 4 } };
        assert!(matches!(after_wait(&cache, child), TileState::Fallback { source: ID, .. }));
        let file = disk_path(dir.path(), PORT9, child.id);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::copy(disk_path(dir.path(), PORT9, ID), file).unwrap();
        let mut store = cache.states.0.lock().unwrap();
        let entry = store.tiles.get_mut(&child).unwrap();
        assert!(entry.retry.is_some());
        entry.retry = Some(Instant::now());
        drop(store);
        assert!(matches!(after_wait(&cache, child), TileState::Ready(_)));
    }

    #[test]
    fn url_fill() {
        assert_eq!(tile_url("https://h/{z}/{y}/{x}", ID), "https://h/3/2/5");
    }

    #[test]
    fn disk_path_per_source() {
        let d = Path::new("/c");
        assert_ne!(disk_path(d, "a/{z}", ID), disk_path(d, "b/{z}", ID));
        assert!(
            disk_path(d, "x/{z}.png", ID)
                .to_string_lossy()
                .ends_with("/3/5/2.png")
        );
        assert!(
            disk_path(d, "x/{z}", ID)
                .to_string_lossy()
                .ends_with("/3/5/2.jpg")
        );
    }

    #[test]
    fn unreachable_fails_not_hangs() {
        let d = tmp();
        let c = cache(&d);
        let k = TileKey { url: PORT9, id: ID };
        assert!(matches!(c.get(k), TileState::Loading));
        assert!(c.wait(&[k], Duration::from_secs(10)));
        assert!(matches!(c.get(k), TileState::Failed));
    }

    #[test]
    fn disk_hit_skips_network() {
        let d = tmp();
        write_png(&d, PORT9);
        let c = cache(&d);
        let k = TileKey { url: PORT9, id: ID };
        match after_wait(&c, k) {
            TileState::Ready(i) => assert_eq!(i.size, [1, 1]),
            _ => panic!("not ready"),
        }
    }

    #[test]
    fn styles_cached_separately() {
        let d = tmp();
        let disk = "http://127.0.0.1:9/a/{z}/{x}/{y}.png";
        write_png(&d, disk);
        let c = cache(&d);
        assert!(matches!(
            after_wait(&c, TileKey { url: disk, id: ID }),
            TileState::Ready(_)
        ));
        assert!(matches!(
            after_wait(&c, TileKey { url: PORT9, id: ID }),
            TileState::Failed
        ));
    }

    #[test]
    fn drop_with_big_queue_is_fast() {
        let d = tmp();
        let c = cache(&d);
        for x in 0..200 {
            c.get(TileKey {
                url: PORT9,
                id: TileId { z: 8, x, y: 0 },
            });
        }
        let t = Instant::now();
        drop(c);
        assert!(
            t.elapsed() < Duration::from_secs(1),
            "drop took {:?}",
            t.elapsed()
        );
    }

    #[test]
    fn wait_times_out() {
        // A server that accepts and never answers keeps the tile Loading.
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url: &'static str = Box::leak(
            format!("http://{}/{{z}}/{{x}}/{{y}}.png", l.local_addr().unwrap()).into_boxed_str(),
        );
        let (rel, hold) = std::sync::mpsc::channel::<()>();
        let srv = std::thread::spawn(move || {
            let conn = l.accept();
            let _ = hold.recv();
            drop(conn);
        });
        let d = tmp();
        let c = cache(&d);
        let k = TileKey { url, id: ID };
        assert!(!c.wait(&[k], Duration::from_millis(200)));
        assert!(matches!(c.get(k), TileState::Loading));
        rel.send(()).unwrap();
        srv.join().unwrap();
    }

    #[test]
    fn duplicate_get_queues_once() {
        let d = tmp();
        let n = Arc::new(AtomicU32::new(0));
        let n2 = n.clone();
        let c = TileCache::new(
            d,
            Box::new(move || {
                n2.fetch_add(1, Ordering::SeqCst);
            }),
        );
        let k = TileKey { url: PORT9, id: ID };
        c.get(k);
        c.get(k);
        assert!(c.wait(&[k], Duration::from_secs(10)));
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(n.load(Ordering::SeqCst), 1);
    }
}
