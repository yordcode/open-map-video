//! Boundary selection shared by map tools and Auto Video.
use crate::{
    geo::LonLat,
    map_services::{self, BoundaryFeature, Client, Settings},
    project::{LayerSource, Region},
};
use anyhow::{Context, bail};
use serde_json::Value;

#[derive(Clone, Debug)]
pub(crate) struct Located {
    pub region: Region,
    pub source: LayerSource,
    // shown nowhere yet; the boundary tests read it to check which level was picked
    #[cfg_attr(not(test), allow(dead_code))]
    pub detail: String,
}

pub(crate) fn resolve(
    client: &Client,
    settings: &Settings,
    point: LonLat,
    target: u8,
) -> anyhow::Result<Located> {
    if settings.cache_only {
        let iso = crate::regional_boundaries::country_at(point)
            .context("Choose a location inside a bundled country to pick a boundary.")?;
        let mut level = target;
        loop {
            let (info, features) = crate::regional_boundaries::load(iso, level)?;
            if let Some(feature) = containing_feature(features, point) {
                return located(&info, feature);
            }
            anyhow::ensure!(level > 0, "No bundled boundary contains this point.");
            level -= 1;
        }
    }
    let places = client.reverse(settings, point)?;
    let iso = places
        .iter()
        .find_map(|place| map_services::boundary_country(&place.country_code))
        .context("Choose a location inside a bundled country to pick a boundary.")?;
    let levels = client.levels(settings, iso)?;
    let level = levels
        .iter()
        .filter(|info| info.iso.eq_ignore_ascii_case(iso))
        .filter_map(|info| info.level.strip_prefix("ADM")?.parse::<u8>().ok())
        .filter(|level| *level <= target)
        .max()
        .with_context(|| format!("No boundary at ADM{target} or coarser is available in {iso}."))?;
    let (info, features) = client.boundary(settings, iso, level)?;
    if !info.iso.eq_ignore_ascii_case(iso) || info.level != format!("ADM{level}") {
        bail!("Boundary service returned a different country or level.");
    }
    let feature = containing_feature(&features, point).with_context(|| {
        format!(
            "No {} boundary in {} contains this point.",
            info.level, info.country
        )
    })?;
    located(&info, feature)
}

pub(crate) fn located(
    info: &map_services::BoundaryInfo,
    feature: &BoundaryFeature,
) -> anyhow::Result<Located> {
    let region = import_region(feature)?;
    let detail = format!("{} | {} | {}", info.country, info.level, info.source);
    Ok(Located {
        region,
        source: info.layer_source(),
        detail,
    })
}

pub(crate) fn import_region(feature: &BoundaryFeature) -> anyhow::Result<Region> {
    crate::import::boundary_region(&feature.name, &feature.geojson["geometry"])
}

pub(crate) fn containing_feature(
    features: &[BoundaryFeature],
    point: LonLat,
) -> Option<&BoundaryFeature> {
    features
        .iter()
        .filter_map(|feature| {
            let geometry = &feature.geojson["geometry"];
            let coordinates = geometry["coordinates"].as_array()?;
            let area = match geometry["type"].as_str()? {
                "Polygon" => polygon_area(coordinates, point)?,
                "MultiPolygon" => coordinates
                    .iter()
                    .filter_map(|polygon| polygon_area(polygon.as_array()?, point))
                    .min_by(f64::total_cmp)?,
                _ => return None,
            };
            Some((feature, area))
        })
        .min_by(|(a, area_a), (b, area_b)| {
            area_a.total_cmp(area_b).then_with(|| a.name.cmp(&b.name))
        })
        .map(|(feature, _)| feature)
}

fn polygon_area(rings: &[Value], point: LonLat) -> Option<f64> {
    let (outer, holes) = rings.split_first()?;
    let (inside, mut area) = ring(outer.as_array()?, point)?;
    if !inside {
        return None;
    }
    for hole in holes {
        let (inside, hole_area) = ring(hole.as_array()?, point)?;
        if inside {
            return None;
        }
        area -= hole_area;
    }
    (area > 0.).then_some(area)
}

fn coordinate(value: &Value) -> Option<LonLat> {
    let [x, y] = [value.get(0)?.as_f64()?, value.get(1)?.as_f64()?];
    ((-180. ..=180.).contains(&x) && (-90. ..=90.).contains(&y)).then_some([x, y])
}

fn ring(values: &[Value], point: LonLat) -> Option<(bool, f64)> {
    if values.len() < 3 {
        return None;
    }
    let first = coordinate(&values[0])?;
    let longitude_near =
        |lon: f64, reference: f64| reference + (lon - reference + 180.).rem_euclid(360.) - 180.;
    let [qx, qy] = [longitude_near(point[0], first[0]), point[1]];
    let mut last = first;
    let (mut inside, mut edge, mut area) = (false, false, 0.);
    for value in values
        .iter()
        .skip(1)
        .map(coordinate)
        .chain(std::iter::once(Some(first)))
    {
        let [x, y] = value?;
        let [ax, ay] = last;
        let bx = longitude_near(x, ax);
        let dx = bx - ax;
        let dy = y - ay;
        area += (ax - first[0]) * (y - first[1]) - (bx - first[0]) * (ay - first[1]);
        if dx != 0. || dy != 0. {
            let cross = (qx - ax) * dy - (qy - ay) * dx;
            edge |= cross.abs() <= 1e-9 * dx.hypot(dy)
                && (ax.min(bx) - 1e-9..=ax.max(bx) + 1e-9).contains(&qx)
                && (ay.min(y) - 1e-9..=ay.max(y) + 1e-9).contains(&qy);
        }
        if (ay > qy) != (y > qy) && qx < ax + dx * (qy - ay) / dy {
            inside = !inside;
        }
        last = [bx, y];
    }
    (area != 0.).then_some((inside || edge, area.abs() / 2.))
}
