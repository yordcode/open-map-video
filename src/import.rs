//! Map data (GeoJSON, KML, KMZ, Shapefile, CSV, GPX) and image import. Files are untrusted: size-limited and validated.
use crate::geo::LonLat;
use crate::project::{IconKind, Layer, Region};
use anyhow::{Context, bail};
use base64::{Engine, engine::general_purpose::STANDARD};
use eframe::egui;
use geojson::GeoJson;
use image::{ImageFormat, ImageReader, Limits, imageops::FilterType};
use std::io::{Cursor, Read};
use std::path::Path;

const MAX_FILE: u64 = 50 * 1024 * 1024;
const MAX_ICON_FILE: u64 = 10 * 1024 * 1024;
const MAX_ICON_PX: u32 = 4096;
const ICON_PX: u32 = 128;

/// Map data files the Import button accepts (`zip` = a zipped Shapefile).
pub const DATA_EXT: [&str; 8] = ["geojson", "json", "kml", "kmz", "shp", "zip", "csv", "gpx"];
/// Unzipped size limit for KMZ and zipped Shapefiles, so a zip bomb can't fill memory or disk.
const MAX_UNZIPPED: u64 = 200 * 1024 * 1024;
/// More shapes than this is nearly always the wrong file (every road in a country); the timeline can't hold them.
const MAX_FEATURES: usize = 400;
const MAX_PREVIEW_LAYERS: usize = 12_000;
/// Region outlines are simplified to at most this many points so drawing stays fast.
const MAX_RING: usize = 400;

pub(crate) mod selection;

type Fields = Vec<(String, String)>;

/// One source feature can produce several editable layers.
struct Feature {
    name: String,
    geometry: geo_types::Geometry<f64>,
    fields: Fields,
}

fn read_file(path: &Path) -> anyhow::Result<Vec<Feature>> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if !DATA_EXT.contains(&ext.as_str()) {
        bail!("Unsupported file type: .{ext}");
    }
    if std::fs::metadata(path).context("Cannot read file")?.len() > MAX_FILE {
        bail!("File is larger than 50 MB");
    }
    match ext.as_str() {
        "kmz" => from_kml(&kml_in_kmz(path)?),
        "shp" => from_shapefile(path),
        "zip" => from_zipped_shapefile(path),
        _ => {
            let mut text = String::new();
            std::fs::File::open(path)?
                .take(MAX_FILE + 1)
                .read_to_string(&mut text)
                .context("Cannot read file as text")?;
            if text.len() as u64 > MAX_FILE {
                bail!("File is larger than 50 MB");
            }
            parse_features(&ext, &text)
        }
    }
}

fn parse_features(ext: &str, text: &str) -> anyhow::Result<Vec<Feature>> {
    match ext {
        "gpx" => from_gpx(text),
        "geojson" | "json" => from_geojson(text),
        "kml" => from_kml(text),
        "csv" => from_csv(text),
        _ => bail!("Unsupported file type: .{ext}"),
    }
}

#[cfg(test)]
fn import_str(ext: &str, text: &str, duration: f32) -> anyhow::Result<Vec<Layer>> {
    finish(to_layers(parse_features(ext, text)?)?, duration)
}

pub(crate) fn boundary_region(name: &str, geometry: &serde_json::Value) -> anyhow::Result<Region> {
    use serde::Deserialize;
    let geometry = geojson::Geometry::deserialize(geometry).context("Invalid boundary geometry")?;
    let geometry = (&geometry.value)
        .try_into()
        .context("Unsupported GeoJSON geometry")?;
    let mut layers = Vec::new();
    add(name, geometry, &mut layers)?;
    finish(layers, 1.0)?
        .into_iter()
        .find_map(|layer| match layer {
            Layer::Region(region) => Some(region),
            _ => None,
        })
        .context("The matching boundary has no editable polygon.")
}

fn finish(mut layers: Vec<Layer>, duration: f32) -> anyhow::Result<Vec<Layer>> {
    if layers.is_empty() {
        bail!("No points, lines or areas found in the file");
    }
    if layers.len() > MAX_FEATURES {
        bail!(
            "The file has {} shapes; import takes up to {MAX_FEATURES}. Filter or split it first.",
            layers.len()
        );
    }
    for layer in &mut layers {
        apply_duration(layer, duration);
    }
    Ok(layers)
}

fn apply_duration(layer: &mut Layer, duration: f32) {
    match layer {
        Layer::Route { start, end, .. } => (*start, *end) = (0.0, duration * 0.8),
        Layer::Region(region) => (region.start, region.end) = (0.0, duration * 0.8),
        _ => {}
    }
}

/// Best label from a feature's attributes: an exact "name", then common admin-boundary keys
/// (MIMU, HDX, GADM, Thai province sets), then any key containing "name".
fn pick_name(props: &Fields) -> String {
    const KEYS: [&str; 14] = [
        "name",
        "name_en",
        "name_eng",
        "adm3_en",
        "adm2_en",
        "adm1_en",
        "st",
        "ts",
        "dt",
        "state",
        "region",
        "province",
        "prov_namt",
        "name_1",
    ];
    let props: Vec<_> = props
        .iter()
        .map(|(key, value)| (key.to_ascii_lowercase(), value.trim()))
        .filter(|(_, value)| !value.is_empty())
        .collect();
    KEYS.iter()
        .find_map(|k| props.iter().find(|(pk, _)| pk == k))
        .or_else(|| props.iter().find(|(k, _)| k.contains("name")))
        .map(|(_, value)| (*value).to_owned())
        .unwrap_or_default()
}

#[cfg(test)]
fn to_layers(feats: Vec<Feature>) -> anyhow::Result<Vec<Layer>> {
    let mut out = vec![];
    for Feature { name, geometry, .. } in feats {
        add(&name, geometry, &mut out)?;
    }
    Ok(out)
}

fn add(name: &str, g: geo_types::Geometry<f64>, out: &mut Vec<Layer>) -> anyhow::Result<()> {
    use geo_types::Geometry as G;
    let room = MAX_PREVIEW_LAYERS.saturating_sub(out.len());
    let needed = match &g {
        G::MultiPoint(points) => points.0.len(),
        G::MultiLineString(lines) => lines.0.iter().filter(|line| line.0.len() >= 2).count(),
        _ => 1,
    };
    anyhow::ensure!(
        needed <= room,
        "The file expands to more than {MAX_PREVIEW_LAYERS} layers. Split it before importing."
    );
    let pts = |cs: &[geo_types::Coord<f64>]| {
        cs.iter()
            .map(|c| lonlat(c.x, c.y))
            .collect::<anyhow::Result<Vec<_>>>()
    };
    match g {
        G::Point(p) => out.push(marker(name, lonlat(p.x(), p.y())?)),
        G::MultiPoint(m) => {
            for p in m {
                out.push(marker(name, lonlat(p.x(), p.y())?));
            }
        }
        G::Line(l) => out.push(line(pts(&[l.start, l.end])?)),
        G::LineString(l) if l.0.len() >= 2 => out.push(line(pts(&l.0)?)),
        G::MultiLineString(m) => {
            for l in m.0.iter().filter(|l| l.0.len() >= 2) {
                out.push(line(pts(&l.0)?));
            }
        }
        G::Polygon(p) => polygon_region(name, vec![p], out)?,
        G::MultiPolygon(m) => polygon_region(name, m.0, out)?,
        G::Rect(r) => region(name, &pts(&r.to_polygon().exterior().0)?, out),
        G::Triangle(t) => region(name, &pts(&t.to_polygon().exterior().0)?, out),
        G::GeometryCollection(c) => {
            for g in c {
                add(name, g, out)?;
            }
        }
        G::LineString(_) => {}
    }
    Ok(())
}

fn marker(name: &str, pos: LonLat) -> Layer {
    Layer::new_marker(pos, name.to_string(), [255, 255, 255, 255], 0.0)
}

fn ring_area(cs: &[geo_types::Coord<f64>]) -> f64 {
    cs.windows(2)
        .map(|w| w[0].x * w[1].y - w[1].x * w[0].y)
        .sum::<f64>()
        .abs()
        / 2.0
}

fn clean_ring(ring: &[LonLat]) -> Vec<LonLat> {
    let mut ring = ring.to_vec();
    if ring.len() > 1 && ring.first() == ring.last() {
        ring.pop();
    }
    cap_points(ring, MAX_RING)
}

/// Most points kept from an imported line; a 200k-point track would otherwise redraw every
/// point each frame. 2,000 keeps a country-scale route's shape.
const MAX_LINE: usize = 2000;

/// Simplifies `points` until at most `max` remain; endpoints stay. Very long inputs are first
/// thinned evenly to `20 * max`, and the tolerance starts coarse and tightens, so the cost stays
/// near linear even for dense zigzag GPS tracks.
fn cap_points(points: Vec<LonLat>, max: usize) -> Vec<LonLat> {
    if points.len() <= max {
        return points;
    }
    let step = points.len().div_ceil(20 * max).max(1);
    let mut as_pos: Vec<egui::Pos2> = points
        .iter()
        .step_by(step)
        .map(|p| egui::pos2(p[0] as f32, p[1] as f32))
        .collect();
    let last = points[points.len() - 1];
    if as_pos.last() != Some(&egui::pos2(last[0] as f32, last[1] as f32)) {
        as_pos.push(egui::pos2(last[0] as f32, last[1] as f32));
    }
    let (lo, hi) = as_pos.iter().fold((as_pos[0], as_pos[0]), |(lo, hi), p| (lo.min(*p), hi.max(*p)));
    let mut eps = (hi - lo).length().max(1e-9) / 8.0;
    let mut best = vec![as_pos[0], *as_pos.last().unwrap()];
    for _ in 0..60 {
        let Some(kept) = crate::region::simplify_within(&as_pos, eps, max) else {
            break;
        };
        best = kept;
        eps /= 1.6;
    }
    let mut out: Vec<LonLat> = best.iter().map(|p| [p.x as f64, p.y as f64]).collect();
    // exact endpoints, not their f32 copies
    (out[0], *out.last_mut().unwrap()) = (points[0], last);
    out
}

fn line(points: Vec<LonLat>) -> Layer {
    Layer::new_route(cap_points(points, MAX_LINE), false)
}

fn polygon_region(
    name: &str,
    mut polygons: Vec<geo_types::Polygon<f64>>,
    out: &mut Vec<Layer>,
) -> anyhow::Result<()> {
    let rings: usize = polygons.iter().map(|p| 1 + p.interiors().len()).sum();
    if rings > 400 {
        bail!(
            "This feature has {rings} polygon rings; split it into features of at most 400 rings."
        );
    }
    polygons.sort_by(|a, b| ring_area(&b.exterior().0).total_cmp(&ring_area(&a.exterior().0)));
    let mut parts = vec![];
    for polygon in polygons {
        let ring = |line: &geo_types::LineString<f64>| -> anyhow::Result<Vec<LonLat>> {
            Ok(clean_ring(
                &line
                    .0
                    .iter()
                    .map(|p| lonlat(p.x, p.y))
                    .collect::<anyhow::Result<Vec<_>>>()?,
            ))
        };
        let points = ring(polygon.exterior())?;
        let holes = polygon
            .interiors()
            .iter()
            .map(ring)
            .collect::<anyhow::Result<Vec<_>>>()?
            .into_iter()
            .filter(|h| h.len() >= 3)
            .collect();
        if points.len() >= 3 {
            parts.push(crate::project::PolygonPart { points, holes });
        }
    }
    if parts.is_empty() {
        return Ok(());
    }
    let primary = parts.remove(0);
    let before = out.len();
    region(name, &primary.points, out);
    if let Some(Layer::Region(region)) = out.get_mut(before) {
        region.holes = primary.holes;
        region.parts = parts;
    }
    Ok(())
}

/// Adds a region, simplified to at most MAX_RING points.
fn region(name: &str, ring: &[LonLat], out: &mut Vec<Layer>) {
    let ring = clean_ring(ring);
    if ring.len() < 3 {
        return;
    }
    let k = out.iter().filter(|l| matches!(l, Layer::Region(_))).count();
    let [r, g, b] = crate::project::hue(k);
    let mut region = Region::new(
        if name.is_empty() {
            format!("Area {}", k + 1)
        } else {
            name.to_string()
        },
        ring,
    );
    (region.fill, region.border) = ([r, g, b, 71], [r, g, b, 255]);
    out.push(Layer::Region(region));
}

fn from_geojson(text: &str) -> anyhow::Result<Vec<Feature>> {
    let gj: GeoJson = text.parse().context("Not a valid GeoJSON file")?;
    let feats = match gj {
        GeoJson::FeatureCollection(fc) => fc.features,
        GeoJson::Feature(f) => vec![f],
        GeoJson::Geometry(g) => {
            return Ok(vec![Feature {
                name: String::new(),
                fields: vec![],
                geometry: (&g.value)
                    .try_into()
                    .context("Unsupported GeoJSON geometry")?,
            }]);
        }
    };
    let mut out = vec![];
    for f in feats {
        let Some(g) = f.geometry else { continue };
        let fields: Fields = f
            .properties
            .into_iter()
            .flatten()
            .filter_map(|(key, value)| {
                let text = match value {
                    serde_json::Value::String(value) => value,
                    serde_json::Value::Number(value) => value.to_string(),
                    serde_json::Value::Bool(value) => value.to_string(),
                    _ => return None,
                };
                Some((key, text))
            })
            .collect();
        let name = pick_name(&fields);
        out.push(Feature {
            name,
            fields,
            geometry: (&g.value)
                .try_into()
                .context("Unsupported GeoJSON geometry")?,
        });
    }
    Ok(out)
}

/// Deepest element nesting the KML reader is given; real files stay far below it. The reader and
/// `walk` recurse per level, so a hostile file could otherwise overflow the stack.
const MAX_KML_DEPTH: usize = 100;

/// Element nesting depth of an XML document, scanned without parsing. CDATA text that holds `<`
/// can only over-count, which errs toward refusing.
fn xml_depth(text: &str) -> usize {
    let (mut depth, mut deepest) = (0usize, 0usize);
    let mut rest = text;
    while let Some(start) = rest.find('<') {
        rest = &rest[start + 1..];
        let end = rest.find('>').unwrap_or(rest.len());
        let tag = &rest[..end];
        if tag.starts_with('/') {
            depth = depth.saturating_sub(1);
        } else if !tag.starts_with('!') && !tag.starts_with('?') && !tag.ends_with('/') {
            depth += 1;
            deepest = deepest.max(depth);
        }
        rest = &rest[end.min(rest.len())..];
    }
    deepest
}

fn from_kml(text: &str) -> anyhow::Result<Vec<Feature>> {
    if xml_depth(text) > MAX_KML_DEPTH {
        bail!("The KML nests folders too deeply to read");
    }
    let k: kml::Kml<f64> = text
        .parse()
        .map_err(|e| anyhow::anyhow!("Not a valid KML file: {e}"))?;
    fn walk(k: kml::Kml<f64>, out: &mut Vec<Feature>) -> anyhow::Result<()> {
        match k {
            kml::Kml::KmlDocument(d) => d.elements.into_iter().try_for_each(|e| walk(e, out)),
            kml::Kml::Document { elements, .. } => {
                elements.into_iter().try_for_each(|e| walk(e, out))
            }
            kml::Kml::Folder(f) => f.elements.into_iter().try_for_each(|e| walk(e, out)),
            kml::Kml::Placemark(p) => {
                if let Some(g) = p.geometry {
                    let name = p.name.unwrap_or_default();
                    let mut fields = vec![("name".into(), name.clone())];
                    if let Some(description) = p.description {
                        fields.push(("description".into(), description));
                    }
                    for container in p
                        .children
                        .iter()
                        .filter(|element| element.name == "ExtendedData")
                    {
                        for element in &container.children {
                            if element.name == "Data"
                                && let Some(key) = element.attrs.get("name")
                                && let Some(value) = element
                                    .children
                                    .iter()
                                    .find(|child| child.name == "value")
                                    .and_then(|child| child.content.as_ref())
                            {
                                fields.push((key.clone(), value.clone()));
                            }
                            if element.name == "SchemaData" {
                                fields.extend(element.children.iter().filter_map(|data| {
                                    if data.name != "SimpleData" {
                                        return None;
                                    }
                                    Some((data.attrs.get("name")?.clone(), data.content.clone()?))
                                }));
                            }
                        }
                    }
                    out.push(Feature {
                        name,
                        fields,
                        geometry: g
                            .try_into()
                            .map_err(|e| anyhow::anyhow!("Unsupported KML geometry: {e}"))?,
                    });
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }
    let mut out = vec![];
    walk(k, &mut out)?;
    Ok(out)
}

/// The first .kml inside a .kmz, read with a size cap.
fn kml_in_kmz(path: &Path) -> anyhow::Result<String> {
    let mut zip =
        zip::ZipArchive::new(std::fs::File::open(path)?).context("Not a valid KMZ file")?;
    let name = zip
        .file_names()
        .filter_map(Result::ok)
        .find(|n| n.to_lowercase().ends_with(".kml"))
        .map(|n| n.into_owned())
        .context("No .kml inside the KMZ")?;
    let mut text = String::new();
    zip.by_name(&name)?
        .take(MAX_UNZIPPED + 1)
        .read_to_string(&mut text)
        .context("KMZ content is not text")?;
    if text.len() as u64 > MAX_UNZIPPED {
        bail!("KMZ content is larger than 200 MB");
    }
    Ok(text)
}

fn from_shapefile(path: &Path) -> anyhow::Result<Vec<Feature>> {
    let mut r = shapefile::Reader::from_path(path)
        .context("Cannot read the Shapefile (the .shp needs its .shx and .dbf beside it)")?;
    let mut out = vec![];
    for item in r.iter_shapes_and_records() {
        let (shape, record) = item.context("Broken Shapefile record")?;
        if matches!(shape, shapefile::Shape::NullShape) {
            continue;
        }
        use shapefile::dbase::FieldValue as Value;
        let fields: Fields = record
            .into_iter()
            .filter_map(|(key, value)| {
                let text = match value {
                    Value::Character(Some(text)) | Value::Memo(text) => text,
                    Value::Numeric(Some(value)) | Value::Double(value) | Value::Currency(value) => {
                        value.to_string()
                    }
                    Value::Float(Some(value)) => value.to_string(),
                    Value::Integer(value) => value.to_string(),
                    Value::Logical(Some(value)) => value.to_string(),
                    Value::Date(Some(value)) => value.to_string(),
                    _ => return None,
                };
                Some((key, text))
            })
            .collect();
        let name = pick_name(&fields);
        out.push(Feature {
            name,
            fields,
            geometry: geo_types::Geometry::try_from(shape)
                .map_err(|e| anyhow::anyhow!("Unsupported Shapefile shape: {e:?}"))?,
        });
    }
    Ok(out)
}

/// A zipped Shapefile: the .shp, .shx and .dbf are unpacked to a temporary folder, then read.
fn from_zipped_shapefile(path: &Path) -> anyhow::Result<Vec<Feature>> {
    let mut zip =
        zip::ZipArchive::new(std::fs::File::open(path)?).context("Not a valid zip file")?;
    let dir = std::env::temp_dir().join(format!(
        "omv_shp_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir)?;
    let result = (|| {
        let mut total = 0u64;
        let mut shp = None;
        for i in 0..zip.len() {
            let mut f = zip.by_index(i)?;
            // only the bare file name, so entries can't write outside the folder
            let entry = f.name()?.to_string();
            let Some(name) = Path::new(&entry)
                .file_name()
                .map(|n| n.to_string_lossy().to_lowercase())
            else {
                continue;
            };
            if !["shp", "shx", "dbf", "prj", "cpg"]
                .iter()
                .any(|e| name.ends_with(&format!(".{e}")))
                || name.starts_with('.')
            {
                continue;
            }
            let mut buf = vec![];
            (&mut f)
                .take(MAX_UNZIPPED + 1 - total)
                .read_to_end(&mut buf)?;
            total += buf.len() as u64;
            if total > MAX_UNZIPPED {
                bail!("Zip content is larger than 200 MB");
            }
            std::fs::write(dir.join(&name), buf)?;
            if name.ends_with(".shp") && shp.is_none() {
                shp = Some(dir.join(&name));
            }
        }
        from_shapefile(&shp.context("No .shp file inside the zip")?)
    })();
    let _ = std::fs::remove_dir_all(&dir);
    result
}

/// Points from a CSV with latitude and longitude columns; a name/title/label column becomes the marker text.
fn from_csv(text: &str) -> anyhow::Result<Vec<Feature>> {
    let mut r = csv::ReaderBuilder::new()
        .flexible(true)
        .trim(csv::Trim::All)
        .from_reader(text.as_bytes());
    let headers: Vec<String> = r
        .headers()
        .context("Not a valid CSV file")?
        .iter()
        .map(|h| h.trim_start_matches('\u{feff}').to_lowercase())
        .collect();
    let col = |names: &[&str]| headers.iter().position(|h| names.contains(&h.as_str()));
    let (Some(lat), Some(lon)) = (
        col(&["lat", "latitude", "y"]),
        col(&["lon", "lng", "long", "longitude", "x"]),
    ) else {
        bail!("The CSV needs latitude and longitude columns (for example lat and lon)");
    };
    let name = col(&["name", "title", "label", "place"]);
    let mut out = vec![];
    for (row, rec) in r.records().enumerate() {
        let rec = rec.context("Broken CSV row")?;
        let num = |i: usize| {
            rec.get(i)
                .and_then(|v| v.parse::<f64>().ok())
                .with_context(|| format!("Row {}: not a number", row + 2))
        };
        let (y, x) = (num(lat)?, num(lon)?);
        let label = name.and_then(|i| rec.get(i)).unwrap_or("").to_string();
        let fields = headers
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != lat && *i != lon)
            .filter_map(|(i, key)| Some((key.clone(), rec.get(i)?.to_owned())))
            .collect();
        out.push(Feature {
            name: label,
            fields,
            geometry: geo_types::Geometry::Point(geo_types::Point::new(x, y)),
        });
    }
    Ok(out)
}

fn lonlat(lon: f64, lat: f64) -> anyhow::Result<LonLat> {
    if !(lon.abs() <= 180.0 && lat.abs() <= 90.0) {
        bail!("Coordinate out of range: {lon}, {lat}");
    }
    Ok([lon, lat])
}

fn from_gpx(text: &str) -> anyhow::Result<Vec<Feature>> {
    let g = gpx::read(Cursor::new(text)).context("Not a valid GPX file")?;
    let tracks = g.tracks.iter().map(|track| {
        (
            track.name.as_deref(),
            track
                .segments
                .iter()
                .flat_map(|s| &s.points)
                .collect::<Vec<_>>(),
        )
    });
    let routes = g
        .routes
        .iter()
        .map(|route| (route.name.as_deref(), route.points.iter().collect()));
    let mut out = Vec::new();
    for (name, points) in tracks.chain(routes) {
        if points.len() >= 2 {
            let name = name.unwrap_or_default().to_owned();
            out.push(Feature {
                fields: vec![("name".into(), name.clone())],
                name,
                geometry: geo_types::Geometry::LineString(geo_types::LineString::new(
                    points.iter().map(|waypoint| waypoint.point().0).collect(),
                )),
            });
        }
    }
    Ok(out)
}

/// Longest side of an overlay image: it can cover much of the frame, so more than a pop-up card.
pub const OVERLAY_PX: u32 = 2048;

/// Image for an overlay layer: base64 PNG at most OVERLAY_PX, plus its height / width.
pub fn import_overlay(path: &Path) -> anyhow::Result<(String, f32)> {
    if std::fs::metadata(path)
        .context("Cannot read image file")?
        .len()
        > MAX_PHOTO_FILE
    {
        bail!("Image file is larger than 40 MB");
    }
    let b64 = png_base64(
        &std::fs::read(path).context("Cannot read image file")?,
        OVERLAY_PX,
    )?;
    let (w, h) = image::load_from_memory(&STANDARD.decode(&b64)?)?
        .into_rgba8()
        .dimensions();
    Ok((b64, h as f32 / w.max(1) as f32))
}

/// Longest side of a pop-up photo, enough for a card at 4K.
pub const PHOTO_PX: u32 = 1024;
const MAX_PHOTO_FILE: u64 = 40 * 1024 * 1024;

/// Image files accepted for icons and pictures.
pub const IMAGE_EXT: [&str; 5] = ["png", "jpg", "jpeg", "webp", "svg"];

pub fn import_icon(path: &Path) -> anyhow::Result<IconKind> {
    if std::fs::metadata(path)
        .context("Cannot read icon file")?
        .len()
        > MAX_ICON_FILE
    {
        bail!("Icon file is larger than 10 MB");
    }
    icon_from_bytes(&std::fs::read(path).context("Cannot read icon file")?)
}

/// Also used on load: project files are untrusted, so stored icons go through the same limits.
pub fn icon_from_bytes(bytes: &[u8]) -> anyhow::Result<IconKind> {
    Ok(IconKind::Custom {
        png_base64: png_base64(bytes, ICON_PX)?,
    })
}

/// Photo for a pop-up layer, as base64 PNG at most PHOTO_PX on its longest side.
// shortcut: stored inside the project as PNG (a few MB per photo); switch to JPEG or side files if projects get heavy
pub fn import_photo(path: &Path) -> anyhow::Result<String> {
    if std::fs::metadata(path)
        .context("Cannot read image file")?
        .len()
        > MAX_PHOTO_FILE
    {
        bail!("Image file is larger than 40 MB");
    }
    png_base64(
        &std::fs::read(path).context("Cannot read image file")?,
        PHOTO_PX,
    )
}

/// Whether the bytes look like an SVG document (text, starting with an XML or <svg> tag).
fn is_svg(bytes: &[u8]) -> bool {
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(1024)]).to_lowercase();
    let head = head.trim_start_matches('\u{feff}').trim_start();
    (head.starts_with("<?xml") || head.starts_with("<svg") || head.starts_with("<!--"))
        && head.contains("<svg")
}

/// Renders an SVG (vector, so drawn sharp at any size) so its longest side is `px`, as base64 PNG. Text in the SVG is not drawn (no fonts bundled).
fn svg_png_base64(bytes: &[u8], px: u32) -> anyhow::Result<String> {
    use resvg::{tiny_skia, usvg};
    // Embedded data: images still draw; file hrefs are refused so an SVG cannot pull in local files.
    let options = usvg::Options {
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_string: Box::new(|_, _| None),
            ..Default::default()
        },
        ..Default::default()
    };
    let tree = usvg::Tree::from_data(bytes, &options).context("Could not read the SVG")?;
    let size = tree.size();
    let scale = px as f32 / size.width().max(size.height()).max(1.0);
    let (w, h) = (
        (size.width() * scale).ceil().max(1.0) as u32,
        (size.height() * scale).ceil().max(1.0) as u32,
    );
    let mut pixmap = tiny_skia::Pixmap::new(w, h).context("SVG has no size")?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    // tiny-skia stores premultiplied colour; PNG wants it straight
    let img = image::RgbaImage::from_fn(w, h, |x, y| {
        let c = pixmap.pixel(x, y).unwrap().demultiply();
        image::Rgba([c.red(), c.green(), c.blue(), c.alpha()])
    });
    let mut png = Cursor::new(vec![]);
    img.write_to(&mut png, ImageFormat::Png)?;
    Ok(STANDARD.encode(png.into_inner()))
}

/// Largest side an image stored in a project may decode to: the GPU texture limit export uses.
pub const MAX_EMBEDDED_PX: u32 = 8192;

/// Decodes an image stored in a project within MAX_EMBEDDED_PX, so a small file claiming huge
/// dimensions cannot allocate gigabytes on the UI thread. None when unreadable or too large.
pub fn decode_embedded(bytes: &[u8]) -> Option<image::RgbaImage> {
    let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format().ok()?;
    let mut limits = Limits::default();
    (limits.max_image_width, limits.max_image_height) = (Some(MAX_EMBEDDED_PX), Some(MAX_EMBEDDED_PX));
    limits.max_alloc = Some(MAX_EMBEDDED_PX as u64 * MAX_EMBEDDED_PX as u64 * 4);
    reader.limits(limits);
    reader.decode().ok().map(|image| image.into_rgba8())
}

/// Decodes a PNG, JPEG, WebP or SVG within MAX_ICON_PX, scales its longest side down to `max_px`, returns base64 PNG.
pub fn png_base64(bytes: &[u8], max_px: u32) -> anyhow::Result<String> {
    if is_svg(bytes) {
        return svg_png_base64(bytes, max_px);
    }
    // sniff content, not extension (a failed guess would otherwise fall back to it)
    let fmt = image::guess_format(bytes)
        .ok()
        .filter(|f| matches!(f, ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::WebP));
    let Some(fmt) = fmt else {
        bail!("Not a PNG, JPEG, WebP or SVG image")
    };
    let open = || {
        let mut r = ImageReader::with_format(Cursor::new(bytes), fmt);
        let mut lim = Limits::default();
        (lim.max_image_width, lim.max_image_height) = (Some(MAX_ICON_PX), Some(MAX_ICON_PX));
        r.limits(lim);
        r
    };
    let (w, h) = open()
        .into_dimensions()
        .map_err(|_| anyhow::anyhow!("Image is larger than {MAX_ICON_PX} px or unreadable"))?;
    if w > MAX_ICON_PX || h > MAX_ICON_PX {
        bail!("Image is larger than {MAX_ICON_PX} px");
    }
    let mut img = open().decode().context("Could not decode image")?;
    if w.max(h) > max_px {
        img = img.resize(max_px, max_px, FilterType::Lanczos3);
    }
    let mut png = Cursor::new(vec![]);
    img.write_to(&mut png, ImageFormat::Png)?;
    Ok(STANDARD.encode(png.into_inner()))
}

#[cfg(test)]
mod tests {
    fn import(path: &Path, duration: f32) -> anyhow::Result<Vec<Layer>> {
        Ok(selection::Batch::load(path)?
            .into_layers(duration)?
            .into_iter()
            .map(|(layer, _)| layer)
            .collect())
    }

    use super::*;
    use crate::project::{Project, RouteIcon, load, save};

    #[test]
    fn svg_import_does_not_read_local_files_it_names() {
        let dir = tempfile::tempdir().unwrap();
        let secret = dir.path().join("secret.png");
        image::RgbaImage::from_pixel(8, 8, image::Rgba([255, 0, 0, 255])).save(&secret).unwrap();
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="8" height="8"><image width="8" height="8" xlink:href="{}"/></svg>"#,
            secret.display()
        );
        let png = STANDARD.decode(svg_png_base64(svg.as_bytes(), 8).unwrap()).unwrap();
        let drawn = image::load_from_memory(&png).unwrap().to_rgba8();
        assert!(drawn.pixels().all(|p| p[3] == 0), "the local file must not be drawn");
    }
    use image::{Rgba, RgbaImage};
    use std::path::PathBuf;

    const GPX_3PTS: &str = r#"<?xml version="1.0"?><gpx version="1.1" creator="t" xmlns="http://www.topografix.com/GPX/1/1"><trk><trkseg>
<trkpt lat="18.79" lon="98.99"/><trkpt lat="18.68" lon="99.01"/><trkpt lat="18.58" lon="99.01"/></trkseg></trk></gpx>"#;
    const FC_LINE_AND_POINT: &str = r#"{"type":"FeatureCollection","features":[
{"type":"Feature","properties":{},"geometry":{"type":"LineString","coordinates":[[98.99,18.79],[99.01,18.58]]}},
{"type":"Feature","properties":{"name":"Bangkok"},"geometry":{"type":"Point","coordinates":[100.50,13.75]}}]}"#;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("omv_import_{}_{name}", std::process::id()));
        std::fs::create_dir_all(d.parent().unwrap()).unwrap();
        d
    }
    fn write_png(name: &str, w: u32, h: u32) -> PathBuf {
        let p = tmp(name);
        let mut img = RgbaImage::from_pixel(w, h, Rgba([200, 10, 10, 255]));
        for (x, y) in (0..w.min(64)).flat_map(|x| (0..h.min(64)).map(move |y| (x, y))) {
            img.put_pixel(x, y, Rgba([0, 0, 0, 0]));
        }
        img.save(&p).unwrap();
        p
    }
    fn decode_custom(k: IconKind) -> RgbaImage {
        let IconKind::Custom { png_base64 } = k else {
            panic!()
        };
        image::load_from_memory(&STANDARD.decode(png_base64).unwrap())
            .unwrap()
            .to_rgba8()
    }

    /// Myanmar-style admin boundaries: polygons named from an "ST" attribute become coloured regions.
    #[test]
    fn polygon_import_preserves_holes() {
        let layers=import_str("geojson",r#"{"type":"Polygon","coordinates":[[[0,0],[4,0],[4,4],[0,4],[0,0]],[[1,1],[1,3],[3,3],[3,1],[1,1]]]}"#,12.0).unwrap();
        let json = serde_json::to_value(&layers[0]).unwrap();
        assert_eq!(json["holes"].as_array().map(Vec::len), Some(1));
    }
    #[test]
    fn multipolygon_keeps_all_parts_as_one_layer() {
        let layers=import_str("geojson",r#"{"type":"MultiPolygon","coordinates":[[[[0,0],[1,0],[1,1],[0,1],[0,0]]],[[[3,0],[5,0],[5,2],[3,2],[3,0]]]]}"#,12.0).unwrap();
        assert_eq!(layers.len(), 1);
        let json = serde_json::to_value(&layers[0]).unwrap();
        assert_eq!(json["parts"].as_array().map(Vec::len), Some(1));
    }

    #[test]
    fn boundary_import_matches_file_import_for_islands_and_holes() {
        let feature = serde_json::json!({
            "type": "Feature",
            "properties": { "name": "Test district" },
            "geometry": {
                "type": "MultiPolygon",
                "coordinates": [
                    [
                        [[0, 0], [4, 0], [4, 4], [0, 4], [0, 0]],
                        [[1, 1], [1, 3], [3, 3], [3, 1], [1, 1]]
                    ],
                    [[[5, 0], [6, 0], [6, 1], [5, 1], [5, 0]]]
                ]
            }
        });
        let expected = import_str("geojson", &feature.to_string(), 1.0).unwrap();
        let actual = boundary_region("Test district", &feature["geometry"]).unwrap();
        assert!(matches!(&expected[..], [Layer::Region(region)] if *region == actual));
    }

    #[test]
    fn geojson_polygons_become_named_regions() {
        let fc = r#"{"type":"FeatureCollection","features":[
{"type":"Feature","properties":{"ST_PCODE":"MMR001","ST":"Kachin"},"geometry":{"type":"Polygon","coordinates":[[[96,25],[98,25],[98,27],[96,27],[96,25]]]}},
{"type":"Feature","properties":{"ADM1_EN":"Rakhine"},"geometry":{"type":"MultiPolygon","coordinates":[[[[93,20],[93.1,20],[93.1,20.1],[93,20]]],[[[92,18],[95,18],[95,21],[92,21],[92,18]]]]}},
{"type":"Feature","properties":{"name":"Ayeyarwady"},"geometry":{"type":"LineString","coordinates":[[97.4,25.9],[95.9,22.0],[95.2,17.3]]}}]}"#;
        let l = import_str("geojson", fc, 10.0).unwrap();
        let Layer::Region(k) = &l[0] else {
            panic!("{:?}", l[0])
        };
        assert_eq!(
            (k.name.as_str(), k.points.len(), k.end),
            ("Kachin", 4, 8.0),
            "closing point dropped, spans the clip"
        );
        let Layer::Region(r) = &l[1] else { panic!() };
        assert_eq!(r.name, "Rakhine");
        assert!(
            r.points.iter().all(|p| p[0] <= 95.0 && p[0] >= 92.0),
            "the biggest part of a MultiPolygon is kept"
        );
        assert_ne!(
            k.border, r.border,
            "neighbouring regions get different colours"
        );
        assert!(
            matches!(&l[2], Layer::Route { points, .. } if points.len() == 3),
            "rivers become routes"
        );
    }

    #[test]
    fn detailed_outlines_are_simplified() {
        let ring: Vec<String> = (0..=3000)
            .map(|i| {
                let a = i as f64 / 3000.0 * std::f64::consts::TAU;
                format!(
                    "[{},{}]",
                    100.0 + 2.0 * a.cos() + (i % 3) as f64 * 1e-4,
                    15.0 + 2.0 * a.sin()
                )
            })
            .collect();
        let gj = format!(
            r#"{{"type":"Polygon","coordinates":[[{}]]}}"#,
            ring.join(",")
        );
        let Layer::Region(r) = &import_str("geojson", &gj, 10.0).unwrap()[0] else {
            panic!()
        };
        assert!(
            r.points.len() <= MAX_RING && r.points.len() >= 20,
            "{}",
            r.points.len()
        );
    }

    #[test]
    fn embedded_image_claiming_huge_size_is_not_decoded() {
        let mut png = Vec::new();
        image::RgbaImage::new(4, 4)
            .write_to(&mut Cursor::new(&mut png), ImageFormat::Png)
            .unwrap();
        assert_eq!(decode_embedded(&png).map(|i| i.dimensions()), Some((4, 4)));
        // a valid PNG header claiming 11000 x 11000 (IHDR rewritten with a correct CRC)
        png[16..20].copy_from_slice(&11000u32.to_be_bytes());
        png[20..24].copy_from_slice(&11000u32.to_be_bytes());
        let crc = png[12..29].iter().fold(!0u32, |mut c, &b| {
            c ^= b as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 { (c >> 1) ^ 0xEDB8_8320 } else { c >> 1 };
            }
            c
        });
        png[29..33].copy_from_slice(&(!crc).to_be_bytes());
        assert_eq!(
            ImageReader::new(Cursor::new(&png)).with_guessed_format().unwrap().into_dimensions().unwrap(),
            (11000, 11000)
        );
        assert!(decode_embedded(&png).is_none());
    }

    #[test]
    fn long_imported_tracks_are_simplified() {
        // a 200k-point zigzag GPS track along a straight road
        let track: Vec<LonLat> =
            (0..200_000).map(|i| [96.0 + i as f64 * 1e-5, 16.8 + (i % 2) as f64 * 1e-3]).collect();
        let kept = cap_points(track.clone(), MAX_LINE);
        assert!(kept.len() <= MAX_LINE && kept.len() >= 2, "{}", kept.len());
        assert_eq!((kept[0], *kept.last().unwrap()), (track[0], *track.last().unwrap()));
        let short = vec![[96.0, 16.8], [96.1, 16.9]];
        assert_eq!(cap_points(short.clone(), MAX_LINE), short);
    }

    #[test]
    fn deeply_nested_kml_is_refused_before_parsing() {
        let deep = format!(
            "<kml><Document>{}{}</Document></kml>",
            "<Folder>".repeat(200_000),
            "</Folder>".repeat(200_000)
        );
        let Err(error) = from_kml(&deep) else { panic!("deep KML was parsed") };
        let error = error.to_string();
        assert!(error.contains("too deeply"), "{error}");
        assert_eq!(xml_depth("<?xml version=\"1.0\"?><!-- c --><a><b/><c>x</c></a>"), 2);
    }

    #[test]
    fn kml_placemarks_in_folders() {
        let kml = r#"<?xml version="1.0" encoding="UTF-8"?><kml xmlns="http://www.opengis.net/kml/2.2"><Document><Folder><name>Thailand</name>
<Placemark><name>Chiang Mai</name><Polygon><outerBoundaryIs><LinearRing><coordinates>98,18 99.5,18 99.5,19.9 98,19.9 98,18</coordinates></LinearRing></outerBoundaryIs></Polygon></Placemark>
<Placemark><name>Bangkok</name><Point><coordinates>100.5,13.75,0</coordinates></Point></Placemark>
<Placemark><name>Chao Phraya</name><LineString><coordinates>100.1,15.7 100.5,13.6</coordinates></LineString></Placemark>
</Folder></Document></kml>"#;
        let l = import_str("kml", kml, 10.0).unwrap();
        assert!(matches!(&l[0], Layer::Region(r) if r.name == "Chiang Mai"));
        assert!(matches!(&l[1], Layer::Marker { label, .. } if label == "Bangkok"));
        assert!(matches!(&l[2], Layer::Route { .. }));
        // the same document zipped as a KMZ
        let p = tmp("provinces.kmz");
        let mut z = zip::ZipWriter::new(std::fs::File::create(&p).unwrap());
        z.start_file("doc.kml", zip::write::SimpleFileOptions::default())
            .unwrap();
        std::io::Write::write_all(&mut z, kml.as_bytes()).unwrap();
        z.finish().unwrap();
        assert_eq!(import(&p, 10.0).unwrap().len(), 3);
    }

    #[test]
    fn csv_points_with_names() {
        let csv = "\u{feff}Name,Latitude,Longitude\nYangon,16.87,96.20\n\"Mandalay, Upper\",21.97,96.08\n";
        let l = import_str("csv", csv, 10.0).unwrap();
        assert!(
            matches!(&l[1], Layer::Marker { label, pos, .. } if label == "Mandalay, Upper" && pos == &[96.08, 21.97])
        );
        assert!(
            import_str("csv", "a,b\n1,2\n", 10.0)
                .unwrap_err()
                .to_string()
                .contains("latitude and longitude")
        );
        assert!(
            import_str("csv", "lat,lon\n16,abc\n", 10.0)
                .unwrap_err()
                .to_string()
                .contains("Row 2")
        );
    }

    fn write_shapefile(path: &Path, ring: Vec<(f64, f64)>) {
        let table = shapefile::dbase::TableWriterBuilder::new()
            .add_character_field("ST".try_into().unwrap(), 50);
        let mut w = shapefile::Writer::from_path(path, table).unwrap();
        let pts = ring
            .into_iter()
            .map(|(x, y)| shapefile::Point::new(x, y))
            .collect();
        let poly = shapefile::Polygon::new(shapefile::PolygonRing::Outer(pts));
        let mut rec = shapefile::dbase::Record::default();
        rec.insert(
            "ST".into(),
            shapefile::dbase::FieldValue::Character(Some("Shan".into())),
        );
        w.write_shape_and_record(&poly, &rec).unwrap();
    }

    #[test]
    fn shapefile_plain_and_zipped() {
        let shp = tmp("states.shp");
        write_shapefile(
            &shp,
            vec![
                (97.0, 20.0),
                (97.0, 23.0),
                (100.0, 23.0),
                (100.0, 20.0),
                (97.0, 20.0),
            ],
        );
        let l = import(&shp, 10.0).unwrap();
        assert!(matches!(&l[0], Layer::Region(r) if r.name == "Shan" && r.points.len() == 4));
        // zipped inside a folder, as downloads usually are
        let zp = tmp("states.zip");
        let mut z = zip::ZipWriter::new(std::fs::File::create(&zp).unwrap());
        for ext in ["shp", "shx", "dbf"] {
            z.start_file(
                format!("mmr_states/states.{ext}"),
                zip::write::SimpleFileOptions::default(),
            )
            .unwrap();
            std::io::Write::write_all(&mut z, &std::fs::read(shp.with_extension(ext)).unwrap())
                .unwrap();
        }
        z.finish().unwrap();
        assert!(matches!(&import(&zp, 10.0).unwrap()[0], Layer::Region(r) if r.name == "Shan"));
        // UTM metres instead of degrees: a clear message, not "out of range"
        let utm = tmp("utm.shp");
        write_shapefile(
            &utm,
            vec![
                (200000.0, 2200000.0),
                (300000.0, 2200000.0),
                (300000.0, 2300000.0),
                (200000.0, 2200000.0),
            ],
        );
        assert!(
            import(&utm, 10.0)
                .unwrap_err()
                .to_string()
                .contains("WGS 84")
        );
    }

    #[test]
    fn too_many_shapes_rejected() {
        let rows: String = (0..=MAX_FEATURES)
            .map(|i| format!("{},{}\n", 10.0 + i as f64 * 0.01, 100.0))
            .collect();
        assert!(
            import_str("csv", &format!("lat,lon\n{rows}"), 10.0)
                .unwrap_err()
                .to_string()
                .contains("up to")
        );
    }

    #[test]
    fn svg_and_webp_icons() {
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="12"><rect width="24" height="12" fill="#e24b4a"/></svg>"##;
        let img = decode_custom(icon_from_bytes(svg).unwrap());
        assert_eq!(
            img.dimensions(),
            (ICON_PX, ICON_PX / 2),
            "scaled to the icon size, aspect kept"
        );
        assert_eq!(img.get_pixel(10, 10).0, [0xe2, 0x4b, 0x4a, 255]);
        let mut webp = Cursor::new(vec![]);
        RgbaImage::from_pixel(40, 20, Rgba([0, 128, 255, 255]))
            .write_to(&mut webp, ImageFormat::WebP)
            .unwrap();
        assert_eq!(
            decode_custom(icon_from_bytes(webp.get_ref()).unwrap()).dimensions(),
            (40, 20)
        );
        assert!(icon_from_bytes(b"<svg nonsense").is_err());
    }

    #[test]
    fn gpx_track_to_route() {
        let l = import_str("gpx", GPX_3PTS, 10.0).unwrap();
        assert!(
            matches!(&l[0], Layer::Route{points,flight:false,start,end,..} if points.len()==3 && *start==0.0 && *end==8.0)
        );
        assert_eq!(
            match &l[0] {
                Layer::Route { points, .. } => points[0],
                _ => unreachable!(),
            },
            [98.99, 18.79]
        );
    }
    #[test]
    fn geojson_mixed() {
        let l = import_str("geojson", FC_LINE_AND_POINT, 10.0).unwrap();
        assert_eq!(l.len(), 2);
        assert!(
            matches!(&l[1], Layer::Marker{label,appear,..} if label=="Bangkok" && *appear==0.0)
        );
    }
    #[test]
    fn bad_file_errors() {
        assert!(import_str("gpx", "<nope", 10.0).is_err());
        assert!(
            import(Path::new("x.xyz"), 10.0)
                .unwrap_err()
                .to_string()
                .contains("Unsupported file type: .xyz")
        );
        let bad = r#"{"type":"Point","coordinates":[500,0]}"#;
        assert!(import_str("geojson", bad, 10.0).is_err());
    }
    #[test]
    fn oversized_file_rejected() {
        let p = tmp("big.gpx");
        std::fs::File::create(&p)
            .unwrap()
            .set_len(MAX_FILE + 1)
            .unwrap();
        assert!(import(&p, 10.0).unwrap_err().to_string().contains("50 MB"));
    }
    #[test]
    fn icon_downscaled_keeps_alpha() {
        let img = decode_custom(import_icon(&write_png("a.png", 512, 256)).unwrap());
        assert_eq!((img.width(), img.height()), (128, 64));
        assert_eq!(img.get_pixel(0, 0)[3], 0);
    }
    #[test]
    fn icon_small_not_upscaled() {
        assert_eq!(
            decode_custom(import_icon(&write_png("s.png", 32, 32)).unwrap()).width(),
            32
        );
    }
    #[test]
    fn icon_rejects_huge_and_non_images() {
        let e = import_icon(&write_png("huge.png", 5000, 10))
            .unwrap_err()
            .to_string();
        assert!(e.contains("4096"), "{e}");
        let t = tmp("text.png");
        std::fs::write(&t, "hello").unwrap();
        assert!(
            import_icon(&t)
                .unwrap_err()
                .to_string()
                .contains("Not a PNG, JPEG, WebP or SVG")
        );
    }
    #[test]
    fn icon_roundtrips_in_project() {
        let icon = import_icon(&write_png("r.png", 64, 64)).unwrap();
        let mut layer = Layer::new_route(vec![[0.0, 0.0], [1.0, 1.0]], false);
        if let Layer::Route { icon: i, .. } = &mut layer {
            *i = Some(RouteIcon {
                kind: icon.clone(),
                size: 28.0,
                rotate: false,
                place: Default::default(),
                delay: 0.0,
                after_line: false,
                angle: 0.0,
                flip: false,
            });
        }
        let p = Project {
            layers: vec![layer],
            ..Default::default()
        };
        let f = tmp("proj.omv.json");
        save(&p, &f).unwrap();
        let loaded = load(&f).unwrap();
        assert!(matches!(&loaded.layers[0], Layer::Route{icon:Some(i),..} if i.kind==icon));
    }
}
