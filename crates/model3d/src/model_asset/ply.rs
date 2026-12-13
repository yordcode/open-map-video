//! PLY polygon meshes with declared properties and either binary byte order.
use super::{
    mesh::{INDEX_LIMIT, Mesh, VERTEX_LIMIT, encode_single},
    read_limited,
};
use anyhow::{Context, Result, bail, ensure};
use std::{path::Path, str::SplitAsciiWhitespace};

#[derive(Clone, Copy)]
enum Format {
    Ascii,
    LittleEndian,
    BigEndian,
}

#[derive(Clone, Copy)]
enum Scalar {
    I8,
    U8,
    I16,
    U16,
    I32,
    U32,
    F32,
    F64,
}

impl Scalar {
    fn from_name(name: &str) -> Result<Self> {
        Ok(match name {
            "char" | "int8" => Self::I8,
            "uchar" | "uint8" => Self::U8,
            "short" | "int16" => Self::I16,
            "ushort" | "uint16" => Self::U16,
            "int" | "int32" => Self::I32,
            "uint" | "uint32" => Self::U32,
            "float" | "float32" => Self::F32,
            "double" | "float64" => Self::F64,
            _ => bail!("Unsupported PLY scalar {name}"),
        })
    }

    fn integer(self) -> bool {
        !matches!(self, Self::F32 | Self::F64)
    }

    fn color(self, value: f64) -> f32 {
        let range = match self {
            Self::I8 => f64::from(i8::MAX),
            Self::U8 => f64::from(u8::MAX),
            Self::I16 => f64::from(i16::MAX),
            Self::U16 => f64::from(u16::MAX),
            Self::I32 => f64::from(i32::MAX),
            Self::U32 => f64::from(u32::MAX),
            Self::F32 | Self::F64 => 1.,
        };
        (value / range).clamp(0., 1.) as f32
    }
}

enum PropertyType {
    Scalar(Scalar),
    List(Scalar, Scalar),
}

struct Property {
    name: String,
    kind: PropertyType,
}

struct Element {
    name: String,
    count: usize,
    properties: Vec<Property>,
}

impl Element {
    fn scalar(&self, name: &str) -> Option<(usize, Scalar)> {
        self.properties
            .iter()
            .enumerate()
            .find_map(|(i, property)| {
                if property.name == name
                    && let PropertyType::Scalar(kind) = property.kind
                {
                    Some((i, kind))
                } else {
                    None
                }
            })
    }
}

fn header(bytes: &[u8]) -> Result<(Format, Vec<Element>, &[u8])> {
    let mut offset = 0;
    let mut format = None;
    let mut elements = Vec::<Element>::new();
    let mut count_total = 0;
    for row in bytes[..bytes.len().min(64 * 1024)].split_inclusive(|&byte| byte == b'\n') {
        ensure!(row.ends_with(b"\n"), "Truncated or oversized PLY header");
        let line = std::str::from_utf8(row)?
            .trim_end()
            .trim_start_matches('\u{feff}');
        if offset == 0 {
            ensure!(line == "ply", "Missing PLY header");
            offset += row.len();
            continue;
        }
        offset += row.len();
        let mut tokens = line.split_ascii_whitespace();
        match tokens.next() {
            Some("format") => {
                ensure!(format.is_none(), "Duplicate PLY format");
                format = Some(match tokens.next() {
                    Some("ascii") => Format::Ascii,
                    Some("binary_little_endian") => Format::LittleEndian,
                    Some("binary_big_endian") => Format::BigEndian,
                    _ => bail!("Unsupported PLY encoding"),
                });
                ensure!(tokens.next() == Some("1.0"), "Unsupported PLY version");
            }
            Some("element") => {
                let name = tokens.next().context("Missing PLY element name")?;
                ensure!(
                    elements.len() < 64 && elements.iter().all(|element| element.name != name),
                    "Duplicate or excessive PLY elements"
                );
                let count: usize = tokens
                    .next()
                    .context("Missing PLY element count")?
                    .parse()?;
                ensure!(
                    count <= VERTEX_LIMIT && count_total <= INDEX_LIMIT - count,
                    "PLY element budget exceeded"
                );
                count_total += count;
                elements.push(Element {
                    name: name.into(),
                    count,
                    properties: vec![],
                });
            }
            Some("property") => {
                let element = elements
                    .last_mut()
                    .context("PLY property precedes its element")?;
                let scalar = tokens.next().context("Missing PLY property type")?;
                let kind = if scalar == "list" {
                    let length =
                        Scalar::from_name(tokens.next().context("Missing PLY list count type")?)?;
                    ensure!(length.integer(), "PLY list count must be an integer");
                    PropertyType::List(
                        length,
                        Scalar::from_name(tokens.next().context("Missing PLY list item type")?)?,
                    )
                } else {
                    PropertyType::Scalar(Scalar::from_name(scalar)?)
                };
                let name = tokens.next().context("Missing PLY property name")?;
                ensure!(
                    element.properties.len() < 128
                        && element
                            .properties
                            .iter()
                            .all(|property| property.name != name),
                    "Duplicate or excessive PLY properties"
                );
                element.properties.push(Property {
                    name: name.into(),
                    kind,
                });
            }
            Some("end_header") => {
                return Ok((
                    format.context("Missing PLY format")?,
                    elements,
                    &bytes[offset..],
                ));
            }
            None | Some("comment" | "obj_info") => continue,
            _ => bail!("Unsupported PLY header declaration"),
        }
        ensure!(tokens.next().is_none(), "Unexpected PLY header data");
    }
    bail!("Missing PLY end_header")
}

enum Data<'a> {
    Ascii(SplitAsciiWhitespace<'a>),
    Binary(&'a [u8], bool),
}

impl Data<'_> {
    fn scalar(&mut self, kind: Scalar) -> Result<f64> {
        match self {
            Self::Ascii(words) => {
                let word = words.next().context("Truncated ASCII PLY data")?;
                Ok(match kind {
                    Scalar::I8 => f64::from(word.parse::<i8>()?),
                    Scalar::U8 => f64::from(word.parse::<u8>()?),
                    Scalar::I16 => f64::from(word.parse::<i16>()?),
                    Scalar::U16 => f64::from(word.parse::<u16>()?),
                    Scalar::I32 => f64::from(word.parse::<i32>()?),
                    Scalar::U32 => f64::from(word.parse::<u32>()?),
                    Scalar::F32 => f64::from(word.parse::<f32>()?),
                    Scalar::F64 => word.parse()?,
                })
            }
            Self::Binary(bytes, little) => {
                fn take<const N: usize>(bytes: &mut &[u8]) -> Result<[u8; N]> {
                    let (value, rest) = bytes
                        .split_first_chunk()
                        .context("Truncated binary PLY data")?;
                    *bytes = rest;
                    Ok(*value)
                }
                macro_rules! endian {
                    ($type:ty) => {{
                        let data = take(bytes)?;
                        f64::from(if *little {
                            <$type>::from_le_bytes(data)
                        } else {
                            <$type>::from_be_bytes(data)
                        })
                    }};
                }
                Ok(match kind {
                    Scalar::I8 => f64::from(i8::from_le_bytes(take(bytes)?)),
                    Scalar::U8 => f64::from(u8::from_le_bytes(take(bytes)?)),
                    Scalar::I16 => endian!(i16),
                    Scalar::U16 => endian!(u16),
                    Scalar::I32 => endian!(i32),
                    Scalar::U32 => endian!(u32),
                    Scalar::F32 => endian!(f32),
                    Scalar::F64 => endian!(f64),
                })
            }
        }
    }

    fn list_count(&mut self, kind: Scalar, max: usize) -> Result<usize> {
        let length = self.scalar(kind)?;
        ensure!(
            length >= 0. && length <= max as f64,
            "PLY list count exceeds its budget"
        );
        Ok(length as usize)
    }

    fn skip(&mut self, kind: &PropertyType) -> Result<()> {
        match *kind {
            PropertyType::Scalar(kind) => {
                self.scalar(kind)?;
            }
            PropertyType::List(count, item) => {
                let count = self.list_count(count, INDEX_LIMIT)?;
                for _ in 0..count {
                    self.scalar(item)?;
                }
            }
        }
        Ok(())
    }
}

pub(super) fn convert(path: &Path) -> Result<Vec<u8>> {
    let bytes = read_limited(path)?;
    let (format, elements, payload) = header(&bytes)?;
    let mut data = match format {
        Format::Ascii => Data::Ascii(std::str::from_utf8(payload)?.split_ascii_whitespace()),
        Format::LittleEndian => Data::Binary(payload, true),
        Format::BigEndian => Data::Binary(payload, false),
    };
    let mut mesh = Mesh::default();
    for element in &elements {
        match element.name.as_str() {
            "vertex" => vertices(&mut data, element, &mut mesh)?,
            "face" => faces(&mut data, element, &mut mesh)?,
            _ => {
                for _ in 0..element.count {
                    for property in &element.properties {
                        data.skip(&property.kind)?;
                    }
                }
            }
        }
    }
    let empty = match data {
        Data::Ascii(mut words) => words.next().is_none(),
        Data::Binary(bytes, _) => bytes.is_empty(),
    };
    ensure!(empty, "Unexpected data after PLY elements");
    ensure!(!mesh.indices.is_empty(), "PLY contains no polygon faces");
    let name = path
        .file_stem()
        .and_then(|name| name.to_str())
        .unwrap_or("PLY mesh");
    encode_single(name, mesh)
}

fn vertices(data: &mut Data<'_>, element: &Element, mesh: &mut Mesh) -> Result<()> {
    let lookup = |names: [&str; 3]| {
        let [x, y, z] = names.map(|name| element.scalar(name));
        Some([x?, y?, z?])
    };
    let position = lookup(["x", "y", "z"]).context("PLY vertices require x, y and z")?;
    let normal = lookup(["nx", "ny", "nz"]);
    let rgb = lookup(["red", "green", "blue"]);
    let alpha = element.scalar("alpha");
    let uv = [["u", "v"], ["s", "t"], ["texture_u", "texture_v"]]
        .into_iter()
        .find_map(|[u, v]| Some([element.scalar(u)?, element.scalar(v)?]));
    let mut values = vec![0.; element.properties.len()];
    for _ in 0..element.count {
        for (index, property) in element.properties.iter().enumerate() {
            if let PropertyType::Scalar(kind) = property.kind {
                values[index] = data.scalar(kind)?;
            } else {
                data.skip(&property.kind)?;
            }
        }
        mesh.positions
            .extend(position.map(|(i, _)| values[i] as f32));
        if let Some(normal) = normal {
            mesh.normals.extend(normal.map(|(i, _)| values[i] as f32));
        }
        if let Some(uv) = uv {
            mesh.texcoords.extend(uv.map(|(i, _)| values[i] as f32));
        }
        if let Some(rgb) = rgb {
            mesh.colors.extend(rgb.map(|(i, kind)| {
                let c = kind.color(values[i]);
                if c <= 0.04045 {
                    c / 12.92
                } else {
                    ((c + 0.055) / 1.055).powf(2.4)
                }
            }));
            if let Some((i, kind)) = alpha {
                mesh.colors.push(kind.color(values[i]));
            }
        }
    }
    Ok(())
}

fn faces(data: &mut Data<'_>, element: &Element, mesh: &mut Mesh) -> Result<()> {
    let selected = element
        .properties
        .iter()
        .position(|property| {
            matches!(property.name.as_str(), "vertex_index" | "vertex_indices")
                && matches!(property.kind, PropertyType::List(_, kind) if kind.integer())
        })
        .context("PLY faces require a vertex index list")?;
    let mut generated_indices = 0;
    for _ in 0..element.count {
        for (index, property) in element.properties.iter().enumerate() {
            if index == selected
                && let PropertyType::List(count, item) = property.kind
            {
                let length = data.list_count(count, 2048)?;
                ensure!(length >= 3, "PLY face has fewer than three vertices");
                generated_indices += (length - 2) * 3;
                ensure!(
                    generated_indices <= INDEX_LIMIT,
                    "PLY triangle index budget exceeded"
                );
                mesh.faces.push(length as u32);
                for _ in 0..length {
                    let index = data.scalar(item)?;
                    ensure!(
                        (0. ..VERTEX_LIMIT as f64).contains(&index),
                        "PLY vertex index out of range"
                    );
                    mesh.indices.push(index as u32);
                }
            } else {
                data.skip(&property.kind)?;
            }
        }
    }
    Ok(())
}
