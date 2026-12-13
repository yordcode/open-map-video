//! Bundled country, subdivision and district boundaries.
use crate::{
    geo::LonLat,
    map_services::{BOUNDARY_COUNTRIES, BoundaryFeature, BoundaryInfo, boundary_country},
};
use anyhow::Context;
use flate2::read::GzDecoder;
use serde_json::Value;
use std::{collections::HashMap, io::Read, sync::LazyLock};

pub(crate) const PROVIDER: &str = "Natural Earth";
pub(crate) const MAX_LEVEL: u8 = 3;
pub(crate) const SOURCE: &str = "https://www.naturalearthdata.com/downloads/10m-cultural-vectors/";
// Kept so saved layers from earlier builds keep their attribution link.
pub(crate) const MYANMAR_DISTRICTS_SOURCE: &str =
    "https://www.geoboundaries.org/api/current/gbOpen/MMR/ADM2/";
pub(crate) const THAILAND_DISTRICTS_SOURCE: &str =
    "https://www.geoboundaries.org/api/current/gbOpen/THA/ADM2/";
// The country outlines and Myanmar levels are the owner's own map files: see
// docs/licenses/myanmar-boundaries.txt and country-outlines.txt.
const OWN_SOURCE: &str = "Open Map Video";
const OWN_LICENSE: &str = "MIT";

fn decode(bytes: &[u8]) -> Vec<u8> {
    let mut json = Vec::new();
    GzDecoder::new(bytes)
        .read_to_end(&mut json)
        .expect("bundled boundary archive");
    json
}

fn collection(bytes: &[u8]) -> Vec<BoundaryFeature> {
    let collection = serde_json::from_slice(&decode(bytes)).expect("bundled boundary GeoJSON");
    crate::map_services::boundary_features(collection).expect("bundled boundary polygons")
}

static COUNTRIES: LazyLock<HashMap<String, Vec<BoundaryFeature>>> = LazyLock::new(|| {
    let collections: HashMap<String, Value> =
        serde_json::from_slice(&decode(include_bytes!("../assets/regional-countries.json.gz")))
            .expect("bundled countries must be valid GeoJSON");
    collections
        .into_iter()
        .map(|(iso, collection)| {
            let features = crate::map_services::boundary_features(collection)
                .expect("bundled country collections must contain polygon features");
            (iso, features)
        })
        .collect()
});

/// Deepest bundled level: Myanmar to townships, Thailand to districts, others the country outline.
pub(crate) fn max_level(iso: &str) -> u8 {
    match iso {
        "MMR" => 3,
        "THA" => 2,
        _ => 0,
    }
}

fn subdivisions(iso: &str, level: u8) -> &'static [BoundaryFeature] {
    static MMR_1: LazyLock<Vec<BoundaryFeature>> =
        LazyLock::new(|| collection(include_bytes!("../assets/regional-adm1-mmr.geojson.gz")));
    static MMR_2: LazyLock<Vec<BoundaryFeature>> =
        LazyLock::new(|| collection(include_bytes!("../assets/regional-adm2-mmr.geojson.gz")));
    static MMR_3: LazyLock<Vec<BoundaryFeature>> =
        LazyLock::new(|| collection(include_bytes!("../assets/regional-adm3-mmr.geojson.gz")));
    static THA_1: LazyLock<Vec<BoundaryFeature>> = LazyLock::new(|| {
        let collections: HashMap<String, Value> =
            serde_json::from_str(include_str!("../assets/regional-boundaries.json"))
                .expect("bundled provinces must be valid GeoJSON");
        let provinces = collections["THA-1"].clone();
        crate::map_services::boundary_features(provinces).expect("bundled province polygons")
    });
    static THA_2: LazyLock<Vec<BoundaryFeature>> = LazyLock::new(|| {
        collection(include_bytes!("../assets/regional-districts-tha.geojson.gz"))
    });
    match (iso, level) {
        ("MMR", 1) => &MMR_1,
        ("MMR", 2) => &MMR_2,
        ("MMR", 3) => &MMR_3,
        ("THA", 1) => &THA_1,
        ("THA", 2) => &THA_2,
        _ => unreachable!("level is validated before loading bundled boundaries"),
    }
}

pub(crate) fn info(iso: &str, level: u8) -> anyhow::Result<BoundaryInfo> {
    let iso = boundary_country(iso).context("Choose a bundled country.")?;
    let (_, country) = BOUNDARY_COUNTRIES
        .iter()
        .find(|(code, _)| *code == iso)
        .unwrap();
    anyhow::ensure!(
        level <= max_level(iso),
        "No bundled ADM{level} boundaries for {country}"
    );
    let (year, source, license, url) = match (iso, level) {
        ("MMR", 1..) => ("2026", OWN_SOURCE, OWN_LICENSE, ""),
        ("THA", 2) => (
            "2019",
            "Royal Thai Survey Department, OCHA ROAP",
            "CC BY 3.0 IGO",
            THAILAND_DISTRICTS_SOURCE,
        ),
        (_, 0) => ("2026", OWN_SOURCE, OWN_LICENSE, ""),
        _ => ("5.1.2", PROVIDER, "Public domain", SOURCE),
    };
    Ok(BoundaryInfo {
        country: (*country).into(),
        iso: iso.into(),
        level: format!("ADM{level}"),
        year: year.into(),
        license: license.into(),
        source: source.into(),
        geometry_url: url.into(),
    })
}

pub(crate) fn levels(iso: &str) -> anyhow::Result<Vec<BoundaryInfo>> {
    let iso = boundary_country(iso).context("Choose a bundled country.")?;
    (0..=max_level(iso)).map(|level| info(iso, level)).collect()
}

pub(crate) fn load(
    iso: &str,
    level: u8,
) -> anyhow::Result<(BoundaryInfo, &'static [BoundaryFeature])> {
    let info = info(iso, level)?;
    let features = match level {
        0 => COUNTRIES[&info.iso].as_slice(),
        _ => subdivisions(&info.iso, level),
    };
    Ok((info, features))
}

pub(crate) fn country_at(point: LonLat) -> Option<&'static str> {
    BOUNDARY_COUNTRIES.iter().find_map(|(iso, _)| {
        let (_, features) = load(iso, 0).ok()?;
        crate::boundary_pick::containing_feature(features, point).map(|_| *iso)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map_services::{Client, Settings};

    #[test]
    fn bundled_catalogue_and_map_pick_need_no_service() {
        let settings = Settings {
            cache_only: true,
            search_url: "no service".into(),
            boundary_url: "no service".into(),
        };
        let client = Client::new().unwrap();
        let levels = client.editor_levels(&settings, "THA").unwrap();
        assert_eq!(
            levels
                .iter()
                .map(|info| info.level.as_str())
                .collect::<Vec<_>>(),
            ["ADM0", "ADM1", "ADM2"]
        );
        let (info, provinces) = client.editor_boundary(&settings, "THA", 1).unwrap();
        assert_eq!(provinces.len(), 77);
        let bangkok = [100.52, 13.74];
        let region = crate::boundary_pick::resolve(&client, &settings, bangkok, 1).unwrap();
        assert!(
            region.region.name.contains("Bangkok"),
            "{}",
            region.region.name
        );
        assert_eq!(region.source, info.layer_source());
        assert!(region.detail.contains("ADM1"));
        let yangon = [96.16, 16.79];
        let country = crate::boundary_pick::resolve(&client, &settings, yangon, 0).unwrap();
        assert_eq!(country.region.name, "Myanmar");
        assert!(country.detail.contains("ADM0"));
        assert!(crate::boundary_pick::resolve(&client, &settings, [134., 20.], 1).is_err());
    }

    #[test]
    fn both_district_catalogues_preserve_their_source_in_offline_map_picks() {
        let settings = Settings {
            cache_only: true,
            boundary_url: "no service".into(),
            ..Settings::default()
        };
        let client = Client::new().unwrap();
        for (iso, point, count, license) in [
            ("MMR", [96.16, 16.79], 80, OWN_LICENSE),
            ("THA", [100.52, 13.74], 928, "CC BY 3.0 IGO"),
        ] {
            let (info, features) = load(iso, 2).unwrap();
            let (_, editor_features) = client.editor_boundary(&settings, iso, 2).unwrap();
            assert!(std::ptr::eq(editor_features.as_ref(), features));
            assert_eq!(features.len(), count);
            assert_eq!(info.license, license);
            let located = crate::boundary_pick::resolve(&client, &settings, point, 2).unwrap();
            assert!(located.detail.contains("ADM2"), "{}", located.detail);
            assert_eq!(located.source, info.layer_source());
        }
    }

    #[test]
    fn workshop_maps_cover_every_country_and_myanmar_townships() {
        assert_eq!(BOUNDARY_COUNTRIES.len(), 197);
        assert_eq!(boundary_country("Japan"), Some("JPN"));
        assert_eq!(boundary_country("mm"), Some("MMR"));
        let counts: Vec<usize> = (1..=3).map(|level| load("MMR", level).unwrap().1.len()).collect();
        assert_eq!(counts, [15, 80, 330]);
        assert!(load("JPN", 1).is_err());
        let tokyo = [139.69, 35.69];
        assert_eq!(country_at(tokyo), Some("JPN"));
    }

    #[test]
    fn every_bundled_boundary_imports_as_an_editable_region() {
        for (code, _) in BOUNDARY_COUNTRIES {
            for level in 0..=max_level(code) {
                let (_, features) = load(code, level).unwrap();
                for feature in features {
                    let region =
                        crate::boundary_pick::import_region(feature).unwrap_or_else(|error| {
                            panic!("{code} ADM{level} {}: {error}", feature.name)
                        });
                    assert_eq!(region.name, feature.name);
                }
            }
        }
    }
}
