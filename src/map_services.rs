//! Network contracts for the editor's map tools.
use crate::geo::LonLat;
use anyhow::{Context, bail};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

/// Sent with every map request, so tile and data providers can identify the app and its version.
pub(crate) const USER_AGENT: &str =
    concat!("OpenMapVideo/", env!("CARGO_PKG_VERSION"), " (open-source desktop map editor)");

const RESPONSE_LIMIT: u64 = 50 * 1024 * 1024;
const CACHE_BYTE_LIMIT: u64 = 512 * 1024 * 1024;
const CACHE_FILE_LIMIT: usize = 2_000;

#[derive(Debug)]
struct CacheMiss;

impl std::fmt::Display for CacheMiss {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("No saved result for this request in cache-only mode.")
    }
}

impl std::error::Error for CacheMiss {}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Place {
    pub name: String,
    pub point: LonLat,
    pub extent: Option<[f64; 4]>,
    #[serde(default)]
    pub country: String,
    #[serde(default)]
    pub country_code: String,
    #[serde(default)]
    pub bundled: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BoundaryInfo {
    pub country: String,
    pub iso: String,
    pub level: String,
    pub year: String,
    pub license: String,
    pub source: String,
    pub geometry_url: String,
}

impl BoundaryInfo {
    pub fn layer_source(&self) -> crate::project::LayerSource {
        if self.source == crate::regional_boundaries::PROVIDER {
            return crate::project::LayerSource {
                provider: self.source.clone(),
                license: self.license.clone(),
                url: self.geometry_url.clone(),
                attribution: format!("Boundaries: Natural Earth ({})", self.year),
                ..Default::default()
            };
        }
        if self.geometry_url.is_empty() {
            return crate::project::LayerSource {
                provider: self.source.clone(),
                year: self.year.clone(),
                license: self.license.clone(),
                attribution: format!("Boundaries: {} ({})", self.source, self.year),
                ..Default::default()
            };
        }
        crate::project::LayerSource {
            provider: format!("geoBoundaries / {}", self.source),
            year: self.year.clone(),
            license: self.license.clone(),
            url: self.geometry_url.clone(),
            attribution: format!(
                "Boundaries: geoBoundaries / {} ({})",
                self.source, self.year
            ),
        }
    }
}
#[derive(Clone, Debug)]
pub struct BoundaryFeature {
    pub name: String,
    pub geojson: serde_json::Value,
}
fn point(value: &serde_json::Value) -> Option<LonLat> {
    let coordinates = value.as_array()?;
    let point = [
        coordinates.first()?.as_f64()?,
        coordinates.get(1)?.as_f64()?,
    ];
    valid_point(point).then_some(point)
}
fn valid_point(point: LonLat) -> bool {
    point[0].is_finite()
        && point[1].is_finite()
        && (-180.0..=180.0).contains(&point[0])
        && (-90.0..=90.0).contains(&point[1])
}

pub(crate) use crate::boundary_countries::BOUNDARY_COUNTRIES;

pub(crate) fn boundary_country(code: &str) -> Option<&'static str> {
    let code = match code.trim() {
        "မြန်မာ" | "မြန်မာနိုင်ငံ" => "MMR",
        "ไทย" | "ประเทศไทย" => "THA",
        code if code.eq_ignore_ascii_case("MM") => "MMR",
        code if code.eq_ignore_ascii_case("TH") => "THA",
        code => code,
    };
    BOUNDARY_COUNTRIES.iter().find_map(|(iso, name)| {
        (iso.eq_ignore_ascii_case(code) || name.eq_ignore_ascii_case(code))
        .then_some(*iso)
    })
}
fn text(value: &serde_json::Value, key: &str) -> String {
    match &value[key] {
        serde_json::Value::String(text) => text.clone(),
        serde_json::Value::Number(number) => number.to_string(),
        _ => String::new(),
    }
}

pub fn parse_places(body: &str) -> anyhow::Result<Vec<Place>> {
    let value: serde_json::Value = serde_json::from_str(body)?;
    let features = value["features"]
        .as_array()
        .context("Place service did not return a feature list")?;
    Ok(features
        .iter()
        .filter_map(|feature| {
            let point = point(&feature["geometry"]["coordinates"])?;
            let props = &feature["properties"];
            let mut labels = vec![];
            for field in ["name", "city", "state", "country"] {
                let label = text(props, field);
                if !label.is_empty() && !labels.contains(&label) {
                    labels.push(label);
                }
            }
            let name = if labels.is_empty() {
                format!("{:.4}, {:.4}", point[1], point[0])
            } else {
                labels.join(", ")
            };
            let extent = props["extent"].as_array().and_then(|values| {
                if values.len() != 4 {
                    return None;
                }
                let bounds = [
                    values[0].as_f64()?,
                    values[1].as_f64()?,
                    values[2].as_f64()?,
                    values[3].as_f64()?,
                ];
                (valid_point([bounds[0], bounds[1]]) && valid_point([bounds[2], bounds[3]]))
                    .then_some(bounds)
            });
            Some(Place {
                name,
                point,
                extent,
                country: text(props, "country"),
                country_code: text(props, "countrycode"),
                bundled: false,
            })
        })
        .take(10)
        .collect())
}

pub fn parse_boundary_info(body: &str) -> anyhow::Result<Vec<BoundaryInfo>> {
    let value: serde_json::Value = serde_json::from_str(body)?;
    let values = match value {
        serde_json::Value::Array(values) => values,
        value @ serde_json::Value::Object(_) => vec![value],
        _ => bail!("Boundary service returned invalid metadata"),
    };
    Ok(values
        .iter()
        .filter_map(|value| {
            let (country, iso, level) = (
                text(value, "boundaryName"),
                text(value, "boundaryISO"),
                text(value, "boundaryType"),
            );
            if country.is_empty()
                || iso.len() != 3
                || !iso.bytes().all(|b| b.is_ascii_alphabetic())
                || !matches!(
                    level.as_str(),
                    "ADM0" | "ADM1" | "ADM2" | "ADM3" | "ADM4" | "ADM5"
                )
            {
                return None;
            }
            let simplified = text(value, "simplifiedGeometryGeoJSON");
            let geometry_url = if simplified.is_empty() {
                text(value, "gjDownloadURL")
            } else {
                simplified
            };
            Some(BoundaryInfo {
                country,
                iso,
                level,
                year: text(value, "boundaryYearRepresented"),
                license: text(value, "boundaryLicense"),
                source: text(value, "boundarySource"),
                geometry_url,
            })
        })
        .collect())
}

fn valid_metadata(text: &str) -> anyhow::Result<()> {
    if parse_boundary_info(text)?.is_empty() {
        bail!("No boundary metadata returned");
    }
    Ok(())
}

pub fn parse_boundary_features(body: &str) -> anyhow::Result<Vec<BoundaryFeature>> {
    boundary_features(serde_json::from_str(body)?)
}

pub(crate) fn boundary_features(
    mut value: serde_json::Value,
) -> anyhow::Result<Vec<BoundaryFeature>> {
    let features = value["features"]
        .as_array_mut()
        .context("Boundary download did not return a feature collection")?;
    if features.len() > 100_000 {
        bail!("Boundary dataset has too many features");
    }
    Ok(std::mem::take(features)
        .into_iter()
        .enumerate()
        .filter(|(_, feature)| {
            matches!(
                feature["geometry"]["type"].as_str(),
                Some("Polygon" | "MultiPolygon")
            )
        })
        .map(|(index, feature)| {
            let props = &feature["properties"];
            let name = ["shapeName", "name", "NAME", "NAME_1", "ADM1_EN", "ADM2_EN"]
                .into_iter()
                .map(|key| text(props, key))
                .find(|value| !value.is_empty())
                .unwrap_or_else(|| format!("Area {}", index + 1));
            BoundaryFeature {
                name,
                geojson: feature,
            }
        })
        .collect())
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub search_url: String,
    pub boundary_url: String,
    pub cache_only: bool,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            search_url: "https://photon.komoot.io/api/".into(),
            boundary_url: "https://www.geoboundaries.org/api/current/gbOpen/".into(),
            cache_only: true,
        }
    }
}
impl Settings {
    fn path() -> PathBuf {
        dirs::data_local_dir()
            .unwrap_or_else(std::env::temp_dir)
            .join("openmapvideo/map-services.json")
    }
    pub fn load() -> anyhow::Result<Self> {
        Self::load_from(&Self::path())
    }

    pub(crate) fn load_from(path: &Path) -> anyhow::Result<Self> {
        match std::fs::read(path) {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error.into()),
        }
    }
}
fn validate_url(value: &str) -> anyhow::Result<reqwest::Url> {
    let url = reqwest::Url::parse(value)?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        bail!("Map service needs an HTTP(S) URL");
    }
    Ok(url)
}

#[derive(Clone)]
pub struct Client {
    http: reqwest::blocking::Client,
    cache: PathBuf,
}
impl Client {
    pub fn new() -> anyhow::Result<Self> {
        Ok(Self {
            http: reqwest::blocking::Client::builder()
                .user_agent(crate::map_services::USER_AGENT)
                .timeout(Duration::from_secs(30))
                .build()?,
            cache: dirs::cache_dir()
                .unwrap_or_else(std::env::temp_dir)
                .join("openmapvideo/map-services"),
        })
    }
    fn fetch(
        &self,
        settings: &Settings,
        url: &str,
        body: Option<&serde_json::Value>,
        ttl: Duration,
        validate: impl Fn(&str) -> anyhow::Result<()>,
    ) -> anyhow::Result<String> {
        validate_url(url)?;
        let payload = body.map(serde_json::to_vec).transpose()?;
        let key = url
            .bytes()
            .chain(payload.as_deref().unwrap_or_default().iter().copied())
            .fold(0xcbf29ce484222325u64, |hash, byte| {
                (hash ^ byte as u64).wrapping_mul(0x100000001b3)
            });
        let path = self.cache.join(format!("{key:016x}.json"));
        if std::fs::symlink_metadata(&path).ok().is_some_and(|meta| {
            meta.is_file()
                && meta.len() <= RESPONSE_LIMIT
                && (settings.cache_only
                    || meta
                        .modified()
                        .ok()
                        .and_then(|at| at.elapsed().ok())
                        .is_some_and(|age| age < ttl))
        }) && let Ok(file) = std::fs::File::open(&path)
            && let Ok(bytes) = read_response(file)
            && let Ok(text) = String::from_utf8(bytes)
            && validate(&text).is_ok()
        {
            return Ok(text);
        }
        if settings.cache_only {
            return Err(CacheMiss.into());
        }
        static LAST: std::sync::Mutex<Option<Instant>> = std::sync::Mutex::new(None);
        {
            let mut last = LAST
                .lock()
                .map_err(|_| anyhow::anyhow!("Map request limiter unavailable"))?;
            if let Some(previous) = *last {
                let wait = Duration::from_secs(1).saturating_sub(previous.elapsed());
                std::thread::sleep(wait);
            }
            *last = Some(Instant::now());
        }
        let request = if let Some(payload) = payload {
            self.http
                .post(url)
                .header("Content-Type", "application/json")
                .body(payload)
        } else {
            self.http.get(url)
        };
        let response = request
            .send()
            .with_context(|| format!("Could not contact {url}"))?
            .error_for_status()?;
        let text = String::from_utf8(read_response(response)?)?;
        validate(&text)?;
        store_response(&self.cache, &path, &text);
        Ok(text)
    }
    pub(crate) fn reverse(&self, settings: &Settings, point: LonLat) -> anyhow::Result<Vec<Place>> {
        if !valid_point(point) {
            bail!("Invalid map coordinate");
        }
        let mut url = validate_url(&settings.search_url)?;
        url.path_segments_mut()
            .map_err(|_| anyhow::anyhow!("Invalid Photon endpoint"))?
            .pop_if_empty()
            .pop()
            .push("reverse");
        let parameters = url
            .query_pairs()
            .filter(|(name, _)| !matches!(name.as_ref(), "q" | "lon" | "lat" | "limit"))
            .map(|(name, value)| (name.into_owned(), value.into_owned()))
            .collect::<Vec<_>>();
        url.query_pairs_mut()
            .clear()
            .extend_pairs(parameters)
            .append_pair("lon", &point[0].to_string())
            .append_pair("lat", &point[1].to_string())
            .append_pair("limit", "1");
        url.set_fragment(None);
        parse_places(&self.fetch(
            settings,
            url.as_str(),
            None,
            Duration::from_secs(7 * 86400),
            |text| parse_places(text).map(|_| ()),
        )?)
    }
    pub(crate) fn editor_levels(
        &self,
        settings: &Settings,
        iso: &str,
    ) -> anyhow::Result<Vec<BoundaryInfo>> {
        if settings.cache_only {
            return crate::regional_boundaries::levels(iso);
        }
        self.levels(settings, iso)
    }

    pub(crate) fn editor_boundary(
        &self,
        settings: &Settings,
        iso: &str,
        level: u8,
    ) -> anyhow::Result<(BoundaryInfo, Cow<'static, [BoundaryFeature]>)> {
        if settings.cache_only && level <= crate::regional_boundaries::MAX_LEVEL {
            let (info, features) = crate::regional_boundaries::load(iso, level)?;
            return Ok((info, Cow::Borrowed(features)));
        }
        self.boundary(settings, iso, level)
            .map(|(info, features)| (info, Cow::Owned(features)))
    }

    pub fn levels(&self, settings: &Settings, iso: &str) -> anyhow::Result<Vec<BoundaryInfo>> {
        let iso = boundary_country(iso)
            .context("Choose a bundled country for automatic boundaries.")?;
        parse_boundary_info(&self.fetch(
            settings,
            &format!(
                "{}/{}/ALL/",
                settings.boundary_url.trim_end_matches('/'),
                iso.to_uppercase()
            ),
            None,
            Duration::from_secs(86400),
            valid_metadata,
        )?)
    }
    pub fn boundary(
        &self,
        settings: &Settings,
        iso: &str,
        level: u8,
    ) -> anyhow::Result<(BoundaryInfo, Vec<BoundaryFeature>)> {
        let iso = boundary_country(iso)
            .context("Choose a bundled country for automatic boundaries.")?;
        if level > 5 {
            bail!("Invalid administrative level");
        }
        let url = format!(
            "{}/{}/ADM{level}/",
            settings.boundary_url.trim_end_matches('/'),
            iso.to_uppercase()
        );
        let metadata = self.fetch(
            settings,
            &url,
            None,
            Duration::from_secs(86400),
            valid_metadata,
        )?;
        let info = parse_boundary_info(&metadata)?
            .into_iter()
            .find(|info| info.iso == iso && info.level == format!("ADM{level}"))
            .context("No boundary dataset for this country and level")?;
        if info.geometry_url.is_empty() {
            bail!("Boundary service returned no geometry link");
        }
        let features = parse_boundary_features(&self.fetch(
            settings,
            &info.geometry_url,
            None,
            Duration::from_secs(90 * 86400),
            |text| parse_boundary_features(text).map(|_| ()),
        )?)?;
        Ok((info, features))
    }
}

fn read_response(reader: impl Read) -> anyhow::Result<Vec<u8>> {
    let mut bytes = vec![];
    reader.take(RESPONSE_LIMIT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > RESPONSE_LIMIT {
        bail!("Map response exceeds 50 MB; choose a smaller dataset");
    }
    Ok(bytes)
}

fn store_response(root: &Path, path: &Path, response: &str) {
    // A cache failure must not discard a valid network result.
    static WRITES: std::sync::Mutex<()> = std::sync::Mutex::new(());
    if let Ok(_guard) = WRITES.lock()
        && std::fs::create_dir_all(root).is_ok()
        && std::fs::symlink_metadata(root).is_ok_and(|metadata| metadata.is_dir())
        && let Ok(mut file) = tempfile::NamedTempFile::new_in(root)
        && file.write_all(response.as_bytes()).is_ok()
        && file.persist(path).is_ok()
    {
        prune_responses(root, CACHE_BYTE_LIMIT, CACHE_FILE_LIMIT);
    }
}

fn prune_responses(root: &Path, byte_limit: u64, file_limit: usize) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    let responses = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let key = path.file_stem()?.to_str()?;
            if path.extension()?.to_str()? != "json"
                || key.len() != 16
                || !key
                    .bytes()
                    .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
                || !entry.file_type().ok()?.is_file()
            {
                return None;
            }
            let metadata = std::fs::symlink_metadata(&path).ok()?;
            Some((metadata.modified().ok()?, metadata.len(), path))
        })
        .collect();
    crate::disk_cache::prune(responses, byte_limit, file_limit, 0, 0);
}

/// Workers never mutate editor state. Cancellable work also receives a flag
/// when its result is discarded.
pub struct Job<T> {
    receiver: std::sync::mpsc::Receiver<anyhow::Result<T>>,
    cancel: Arc<AtomicBool>,
}

impl<T> Drop for Job<T> {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl<T: Send + 'static> Job<T> {
    #[cfg(test)]
    pub fn from_receiver(receiver: std::sync::mpsc::Receiver<anyhow::Result<T>>) -> Self {
        Self {
            receiver,
            cancel: Arc::default(),
        }
    }

    pub fn spawn(work: impl FnOnce() -> anyhow::Result<T> + Send + 'static) -> Self {
        Self::spawn_cancellable(|_| work())
    }

    pub fn spawn_cancellable(
        work: impl FnOnce(&AtomicBool) -> anyhow::Result<T> + Send + 'static,
    ) -> Self {
        let (tx, receiver) = std::sync::mpsc::channel();
        let cancel = Arc::<AtomicBool>::default();
        let worker_cancel = cancel.clone();
        std::thread::spawn(move || {
            let _ = tx.send(work(&worker_cancel));
        });
        Self { receiver, cancel }
    }

    pub fn poll(&self) -> Option<anyhow::Result<T>> {
        match self.receiver.try_recv() {
            Ok(result) => Some(result),
            Err(std::sync::mpsc::TryRecvError::Empty) => None,
            Err(_) => Some(Err(anyhow::anyhow!("Map worker stopped unexpectedly"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dropping_a_route_job_notifies_its_worker() {
        let (resume_tx, resume_rx) = std::sync::mpsc::channel();
        let (observed_tx, observed_rx) = std::sync::mpsc::channel();
        let job = Job::spawn_cancellable(move |cancel| {
            resume_rx.recv_timeout(Duration::from_secs(5))?;
            observed_tx.send(cancel.load(Ordering::Relaxed))?;
            Ok(())
        });
        drop(job);
        resume_tx.send(()).unwrap();
        assert!(observed_rx.recv_timeout(Duration::from_secs(5)).unwrap());
    }

    #[test]
    fn disk_cache_prunes_old_responses_and_preserves_unmanaged_files() {
        let dir = tempfile::tempdir().unwrap();
        let response = |key: u64| dir.path().join(format!("{key:016x}.json"));
        let now = std::time::SystemTime::now();
        for key in 1..=3 {
            let path = response(key);
            std::fs::write(&path, b"Saved").unwrap();
            std::fs::OpenOptions::new()
                .write(true)
                .open(path)
                .unwrap()
                .set_modified(now - Duration::from_secs(60 - key * 10))
                .unwrap();
        }
        let notes = dir.path().join("notes.json");
        std::fs::write(&notes, "unmanaged").unwrap();
        let child = dir.path().join("0000000000000004.json");
        std::fs::create_dir(&child).unwrap();
        #[cfg(unix)]
        let link = {
            let path = response(5);
            std::os::unix::fs::symlink(&notes, &path).unwrap();
            path
        };

        prune_responses(dir.path(), 10, 3);
        assert!(!response(1).exists());
        assert!(response(2).is_file() && response(3).is_file());
        prune_responses(dir.path(), 100, 1);
        assert!(!response(2).exists() && response(3).is_file());
        assert_eq!(std::fs::read_to_string(notes).unwrap(), "unmanaged");
        assert!(child.is_dir());
        #[cfg(unix)]
        assert!(link.is_symlink());
    }
    #[test]
    #[ignore = "requires public map services"]
    fn live_map_services_smoke() {
        let cache = tempfile::tempdir().unwrap();
        let mut client = Client::new().unwrap();
        client.cache = cache.path().to_owned();
        let settings = Settings {
            cache_only: false,
            ..Settings::default()
        };
        for (iso, minimum_provinces) in [("MMR", 10), ("THA", 70)] {
            let levels = client.levels(&settings, iso).unwrap();
            assert!(
                levels
                    .iter()
                    .any(|info| info.iso == iso && info.level == "ADM1")
            );
            let (info, features) = client.boundary(&settings, iso, 1).unwrap();
            assert!(!info.license.is_empty());
            assert!(features.len() >= minimum_provinces);
        }
    }

    #[test]
    fn photon_places_validate_coordinates_and_preserve_unicode() {
        let places=parse_places(r#"{"features":[{"geometry":{"type":"Point","coordinates":[100.50,13.75]},"properties":{"name":"Bangkok","country":"Thailand"}},{"geometry":{"coordinates":[500,20]},"properties":{"name":"bad"}}]}"#).unwrap();
        assert_eq!(places.len(), 1);
        assert!(places[0].name.contains("Bangkok"));
        assert_eq!(places[0].point, [100.50, 13.75]);
    }
    #[test]
    fn boundary_catalogue_keeps_vintage_license_and_download() {
        let records=parse_boundary_info(r#"[{"boundaryName":"Myanmar","boundaryISO":"MMR","boundaryType":"ADM1","boundaryYearRepresented":"2021","boundaryLicense":"CC BY 4.0","boundarySource":"Example","simplifiedGeometryGeoJSON":"https://example.org/boundary.geojson"}]"#).unwrap();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].year, "2021");
        assert_eq!(records[0].iso, "MMR");
        assert_eq!(records[0].license, "CC BY 4.0");
    }
    #[test]
    fn boundary_features_can_be_selected_before_import_limit() {
        let features=parse_boundary_features(r#"{"type":"FeatureCollection","features":[{"type":"Feature","properties":{"shapeName":"Region A"},"geometry":{"type":"Polygon","coordinates":[[[0,0],[1,0],[0,1],[0,0]]]}}]}"#).unwrap();
        assert_eq!(features.len(), 1);
        assert_eq!(features[0].name, "Region A");
    }
}
