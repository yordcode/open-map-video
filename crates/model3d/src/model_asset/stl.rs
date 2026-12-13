//! ASCII and binary STL triangle meshes.
use super::{
    mesh::{Mesh, VERTEX_LIMIT, encode_single},
    read_limited,
};
use anyhow::{Context, Result, ensure};
use std::path::Path;

pub(super) fn convert(path: &Path) -> Result<Vec<u8>> {
    let bytes = read_limited(path)?;
    let positions = match bytes.get(80..84) {
        Some(count)
            if bytes.len() as u64 == 84 + 50 * u64::from(u32::from_le_bytes(count.try_into()?)) =>
        {
            binary(&bytes[84..])?
        }
        _ => ascii(std::str::from_utf8(&bytes).context("Invalid binary STL length")?)?,
    };
    let name = path
        .file_stem()
        .and_then(|name| name.to_str())
        .unwrap_or("STL mesh");
    encode_single(
        name,
        Mesh {
            positions,
            ..Default::default()
        },
    )
}

fn binary(records: &[u8]) -> Result<Vec<f32>> {
    let (triangles, remainder) = records.as_chunks::<50>();
    ensure!(
        remainder.is_empty() && triangles.len() <= VERTEX_LIMIT / 3,
        "STL triangle budget exceeded"
    );
    let mut positions = Vec::with_capacity(triangles.len() * 9);
    for triangle in triangles {
        for &bytes in triangle[12..48].as_chunks::<4>().0 {
            positions.push(f32::from_le_bytes(bytes));
        }
    }
    Ok(positions)
}

fn ascii(text: &str) -> Result<Vec<f32>> {
    let text = text.trim_start_matches('\u{feff}');
    let mut rows = text.lines().map(str::trim).filter(|row| !row.is_empty());
    let mut positions = Vec::new();
    while let Some(solid) = rows.next() {
        ensure!(
            solid.split_ascii_whitespace().next() == Some("solid"),
            "Expected ASCII STL solid"
        );
        loop {
            let row = rows.next().context("Missing ASCII STL endsolid")?;
            let mut words = row.split_ascii_whitespace();
            let kind = words.next();
            if kind == Some("endsolid") {
                break;
            }
            ensure!(
                kind == Some("facet") && words.next() == Some("normal"),
                "Invalid ASCII STL facet"
            );
            let _ = coordinates(words)?;
            ensure!(
                rows.next()
                    .is_some_and(|row| row.split_ascii_whitespace().eq(["outer", "loop"])),
                "Expected ASCII STL outer loop"
            );
            ensure!(
                positions.len() / 3 + 3 <= VERTEX_LIMIT,
                "STL triangle budget exceeded"
            );
            for _ in 0..3 {
                let mut vertex = rows
                    .next()
                    .context("Missing ASCII STL vertex")?
                    .split_ascii_whitespace();
                ensure!(vertex.next() == Some("vertex"), "Invalid ASCII STL vertex");
                positions.extend(coordinates(vertex)?);
            }
            ensure!(
                rows.next() == Some("endloop") && rows.next() == Some("endfacet"),
                "Invalid ASCII STL facet ending"
            );
        }
    }
    Ok(positions)
}

fn coordinates<'a>(mut words: impl Iterator<Item = &'a str>) -> Result<[f32; 3]> {
    let mut coords = [0.; 3];
    for coordinate in &mut coords {
        *coordinate = words
            .next()
            .context("Missing STL coordinate")?
            .parse()
            .context("Invalid STL coordinate")?;
    }
    ensure!(words.next().is_none(), "Unexpected STL coordinate data");
    Ok(coords)
}
