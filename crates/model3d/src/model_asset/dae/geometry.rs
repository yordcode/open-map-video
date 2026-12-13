use super::{
    Ids, SCENE_LIMIT, Xml, child, children, local_id,
    material::{Binding, Style},
    morph::Morph,
    number, reference, required, text,
};
use crate::model_asset::mesh::{INDEX_LIMIT, Mesh, VERTEX_LIMIT};
use crate::model_skin::MAX_INFLUENCE_ROWS;
use anyhow::{Context, Result, bail, ensure};
use std::{collections::HashMap, str::FromStr};

const FLOAT_LIMIT: usize = 8_000_000;
const PACKED_INDEX_LIMIT: usize = 8_000_000;
const HOLE_EDGE_PAIR_LIMIT: usize = 16_000_000;

#[derive(Default)]
pub(super) struct Budget {
    vertices: usize,
    indices: usize,
    primitives: usize,
    hole_edge_pairs: usize,
    influence_rows: usize,
    morph_rows: usize,
}

pub(super) fn convert<'a>(
    geometry: Xml<'a, '_>,
    ids: &Ids<'a, '_>,
    bindings: &[Binding<'a>],
    weights: Option<&super::skin::Weights>,
    morph: Option<&Morph<'a, '_>>,
    budget: &mut Budget,
) -> Result<Vec<(Mesh, Style<'a>)>> {
    let Some(mesh) = child(geometry, "mesh") else {
        return Ok(Vec::new());
    };
    let mut sources = HashMap::new();
    let mut floats = 0;
    for source in children(mesh, "source") {
        let Some(accessor) =
            child(source, "technique_common").and_then(|common| child(common, "accessor"))
        else {
            continue;
        };
        let array_uri = required(accessor, "source")?;
        let Some(array) = ids
            .get(local_id(array_uri)?)
            .copied()
            .filter(|node| node.has_tag_name("float_array"))
        else {
            continue;
        };
        let data = parse_list::<f32>(array, FLOAT_LIMIT - floats)?;
        ensure!(
            data.len() == number(array, "count", data.len())?,
            "COLLADA float array count differs from data"
        );
        floats += data.len();
        let source_id = required(source, "id")?;
        sources.insert(source_id, Source::new(accessor, data)?);
    }

    let mut parts = Vec::new();
    for primitive in mesh.children().filter(|node| node.is_element()) {
        let tag = primitive.tag_name().name();
        if !matches!(
            tag,
            "triangles" | "polylist" | "polygons" | "tristrips" | "trifans"
        ) {
            continue;
        }
        let (inputs, width) = read_inputs(primitive, ids, &sources)?;
        let style = Style::resolve(primitive, ids, bindings)?;
        let topology = Topology::read(primitive, width)?;
        if topology.faces.is_empty() {
            continue;
        }
        let mesh = expand(
            inputs,
            style.uv_set,
            width,
            topology,
            weights,
            morph,
            budget,
        )?;
        parts.push((mesh, style));
    }
    Ok(parts)
}

pub(super) struct ShapePoints {
    pub positions: Vec<[f32; 3]>,
    pub normals: Option<Vec<[f32; 3]>>,
}

pub(super) fn shape_points<'a>(
    geometry: Xml<'a, '_>,
    ids: &Ids<'a, '_>,
    rows: &mut usize,
) -> Result<ShapePoints> {
    let vertices = child(geometry, "mesh")
        .and_then(|mesh| child(mesh, "vertices"))
        .context("COLLADA morph target lacks mesh vertices")?;
    let mut read = |semantic| -> Result<Option<Vec<[f32; 3]>>> {
        let Some(input) =
            children(vertices, "input").find(|input| input.attribute("semantic") == Some(semantic))
        else {
            return Ok(None);
        };
        let source = reference(ids, required(input, "source")?, "source")?;
        let accessor = child(source, "technique_common")
            .and_then(|common| child(common, "accessor"))
            .context("Missing COLLADA morph target accessor")?;
        let array = reference(ids, required(accessor, "source")?, "float_array")?;
        let data = parse_list::<f32>(array, FLOAT_LIMIT)?;
        ensure!(
            data.len() == number(array, "count", data.len())?,
            "COLLADA morph target float count differs from data"
        );
        let source = Source::new(accessor, data)?;
        *rows = rows.saturating_add(source.count);
        ensure!(
            source.count <= VERTEX_LIMIT && *rows <= crate::model_morph::MAX_DELTA_ROWS,
            "COLLADA morph control points exceed budget"
        );
        (0..source.count)
            .map(|index| source.sample(index as u32, 3, 0.))
            .collect::<Result<Vec<_>>>()
            .map(Some)
    };
    let positions = read("POSITION")?.context("COLLADA morph target lacks positions")?;
    let normals = read("NORMAL")?;
    ensure!(
        normals
            .as_ref()
            .is_none_or(|normals| normals.len() == positions.len()),
        "COLLADA morph normal and position counts differ"
    );
    Ok(ShapePoints { positions, normals })
}

struct Source {
    data: Vec<f32>,
    offset: usize,
    count: usize,
    stride: usize,
    columns: Vec<usize>,
}

impl Source {
    fn new(accessor: Xml<'_, '_>, data: Vec<f32>) -> Result<Self> {
        let offset = number(accessor, "offset", 0)?;
        let stride = number(accessor, "stride", 1)?;
        let count = number(accessor, "count", 0)?;
        ensure!(
            (1..=32).contains(&stride),
            "Invalid COLLADA accessor stride"
        );
        let params: Vec<_> = children(accessor, "param").take(stride + 1).collect();
        ensure!(
            params.len() <= stride,
            "COLLADA accessor has more params than its stride"
        );
        let columns: Vec<_> = if params.is_empty() {
            (0..stride).collect()
        } else {
            params
                .iter()
                .enumerate()
                .filter_map(|(i, p)| {
                    p.attribute("name")
                        .filter(|name| !name.is_empty())
                        .map(|_| i)
                })
                .collect()
        };
        let required = if count == 0 {
            offset
        } else {
            (count - 1)
                .saturating_mul(stride)
                .saturating_add(offset)
                .saturating_add(columns.last().map_or(0, |index| index + 1))
        };
        ensure!(
            required <= data.len(),
            "COLLADA accessor exceeds its float array"
        );
        Ok(Self {
            data,
            offset,
            count,
            stride,
            columns,
        })
    }

    fn sample<const N: usize>(&self, index: u32, minimum: usize, fill: f32) -> Result<[f32; N]> {
        ensure!(
            (index as usize) < self.count && self.columns.len() >= minimum,
            "COLLADA vertex attribute index or width is invalid"
        );
        let start = self.offset + index as usize * self.stride;
        let mut output = [fill; N];
        for (value, &column) in output.iter_mut().zip(&self.columns) {
            *value = self.data[start + column];
            ensure!(value.is_finite(), "Nonfinite COLLADA vertex attribute");
        }
        Ok(output)
    }
}

#[derive(Clone, Copy)]
struct Input<'s> {
    source: &'s Source,
    offset: usize,
}

type Inputs<'a, 's> = HashMap<(&'a str, usize), Input<'s>>;

fn read_inputs<'a, 's>(
    primitive: Xml<'a, '_>,
    ids: &Ids<'a, '_>,
    sources: &'s HashMap<&'a str, Source>,
) -> Result<(Inputs<'a, 's>, usize)> {
    let mut inputs = HashMap::new();
    let mut width = 0;
    let mut expanded = Vec::new();
    for input in children(primitive, "input") {
        let offset = number(input, "offset", 0)?;
        ensure!(offset < 16, "COLLADA input offset exceeds its budget");
        width = width.max(offset + 1);
        if required(input, "semantic")? == "VERTEX" {
            let vertices = reference(ids, required(input, "source")?, "vertices")?;
            for expanded_input in children(vertices, "input") {
                add_input(&mut inputs, sources, expanded_input, offset)?;
            }
        } else {
            expanded.push((input, offset));
        }
    }
    for (input, offset) in expanded {
        add_input(&mut inputs, sources, input, offset)?;
    }
    ensure!(width > 0, "COLLADA primitive has no input streams");
    Ok((inputs, width))
}

fn add_input<'a, 's>(
    inputs: &mut Inputs<'a, 's>,
    sources: &'s HashMap<&'a str, Source>,
    node: Xml<'a, '_>,
    offset: usize,
) -> Result<()> {
    let semantic = required(node, "semantic")?;
    if matches!(semantic, "POSITION" | "NORMAL" | "TEXCOORD" | "COLOR") {
        let id = local_id(required(node, "source")?)?;
        let source = sources
            .get(id)
            .with_context(|| format!("Missing COLLADA float source {id}"))?;
        inputs.insert(
            (semantic, number(node, "set", 0)?),
            Input { source, offset },
        );
    }
    Ok(())
}

#[derive(Default)]
struct Topology {
    packed: Vec<u32>,
    faces: Vec<u32>,
    holes: HashMap<usize, Vec<usize>>,
}

impl Topology {
    fn read(node: Xml<'_, '_>, width: usize) -> Result<Self> {
        let mut shape = Self::default();
        let tag = node.tag_name().name();
        match tag {
            "triangles" | "polylist" => {
                let Some(list) = child(node, "p") else {
                    ensure!(
                        number(node, "count", 0)? == 0,
                        "Missing COLLADA polygon indices"
                    );
                    return Ok(shape);
                };
                shape.packed = parse_list(list, PACKED_INDEX_LIMIT)?;
                if tag == "triangles" {
                    ensure!(
                        shape.packed.len().is_multiple_of(width * 3),
                        "Incomplete COLLADA triangle"
                    );
                    shape.faces.resize(shape.packed.len() / (3 * width), 3);
                } else {
                    let counts = child(node, "vcount").context("Missing COLLADA polygon sizes")?;
                    shape.faces = parse_list(counts, INDEX_LIMIT / 3)?;
                }
                ensure!(
                    number(node, "count", shape.faces.len())? == shape.faces.len(),
                    "COLLADA primitive count differs from data"
                );
            }
            "polygons" => {
                for polygon in node
                    .children()
                    .filter(|child| child.has_tag_name("p") || child.has_tag_name("ph"))
                {
                    shape.read_polygon(polygon, width)?;
                }
                ensure!(
                    number(node, "count", shape.faces.len())? == shape.faces.len(),
                    "COLLADA polygon count differs from data"
                );
            }
            "tristrips" | "trifans" => {
                let mut lists = 0;
                for list in children(node, "p") {
                    let input = parse_list::<u32>(list, PACKED_INDEX_LIMIT)?;
                    ensure!(
                        input.len().is_multiple_of(width) && input.len() / width >= 3,
                        "Invalid COLLADA triangle stream"
                    );
                    let triangles = input.len() / width - 2;
                    ensure!(
                        triangles * 3 * width <= PACKED_INDEX_LIMIT - shape.packed.len(),
                        "COLLADA triangle stream exceeds its budget"
                    );
                    for i in 0..triangles {
                        let corners = if tag == "trifans" {
                            [0, i + 1, i + 2]
                        } else if i.is_multiple_of(2) {
                            [i, i + 1, i + 2]
                        } else {
                            [i + 1, i, i + 2]
                        };
                        for corner in corners {
                            shape
                                .packed
                                .extend_from_slice(&input[corner * width..(corner + 1) * width]);
                        }
                        shape.faces.push(3);
                    }
                    lists += 1;
                }
                ensure!(
                    number(node, "count", lists)? == lists,
                    "COLLADA triangle stream count differs from data"
                );
            }
            _ => bail!("Unsupported COLLADA primitive"),
        }
        let corners = shape.faces.iter().try_fold(0usize, |sum, &face| {
            ensure!((3..=2048).contains(&face), "Invalid COLLADA polygon size");
            Ok::<_, anyhow::Error>(sum + face as usize)
        })?;
        ensure!(
            shape.packed.len() == corners * width,
            "COLLADA face sizes do not match its index stream"
        );
        Ok(shape)
    }

    fn read_polygon(&mut self, polygon: Xml<'_, '_>, width: usize) -> Result<()> {
        ensure!(
            self.faces.len() < INDEX_LIMIT / 3,
            "COLLADA polygon budget exceeded"
        );
        let (outer, holes) = if polygon.has_tag_name("ph") {
            let mut rings = children(polygon, "p");
            let outer = rings
                .next()
                .context("COLLADA polygon with holes lacks its exterior")?;
            ensure!(
                rings.next().is_none(),
                "COLLADA polygon has multiple exteriors"
            );
            let mut holes = children(polygon, "h").peekable();
            ensure!(holes.peek().is_some(), "COLLADA polygon has no hole rings");
            (outer, Some(holes))
        } else {
            (polygon, None)
        };
        let first = self.packed.len();
        self.read_ring(outer, width, first)?;
        if let Some(rings) = holes {
            let mut starts = Vec::new();
            for ring in rings {
                starts.push((self.packed.len() - first) / width);
                self.read_ring(ring, width, first)?;
            }
            self.holes.insert(self.faces.len(), starts);
        }
        self.faces
            .push(((self.packed.len() - first) / width) as u32);
        Ok(())
    }

    fn read_ring(&mut self, ring: Xml<'_, '_>, width: usize, first: usize) -> Result<()> {
        let remaining = (2048 * width - (self.packed.len() - first))
            .min(PACKED_INDEX_LIMIT - self.packed.len());
        let indices = parse_list::<u32>(ring, remaining)?;
        ensure!(
            indices.len().is_multiple_of(width) && indices.len() / width >= 3,
            "Invalid COLLADA polygon ring indices"
        );
        self.packed.extend(indices);
        Ok(())
    }
}

fn expand(
    inputs: Inputs<'_, '_>,
    uv_set: Option<usize>,
    width: usize,
    topology: Topology,
    weights: Option<&super::skin::Weights>,
    morph: Option<&Morph<'_, '_>>,
    budget: &mut Budget,
) -> Result<Mesh> {
    let position =
        preferred(&inputs, "POSITION", Some(0)).context("COLLADA primitive lacks positions")?;
    let normal = preferred(&inputs, "NORMAL", Some(0));
    if let Some(set) = uv_set {
        ensure!(
            inputs.contains_key(&("TEXCOORD", set)),
            "Missing bound COLLADA UV set {set}"
        );
    }
    let uv = preferred(&inputs, "TEXCOORD", uv_set);
    let color = preferred(&inputs, "COLOR", Some(0));
    let mut triangles = 0;
    for (index, &face) in topology.faces.iter().enumerate() {
        let corners = face as usize;
        triangles += corners - 2;
        if let Some(holes) = topology.holes.get(&index) {
            triangles += 2 * holes.len();
            budget.hole_edge_pairs += corners * (corners - 1) / 2;
        }
    }
    budget.primitives += 1;
    ensure!(
        budget.primitives <= SCENE_LIMIT
            && triangles * 3 <= INDEX_LIMIT - budget.indices
            && budget.hole_edge_pairs <= HOLE_EDGE_PAIR_LIMIT,
        "COLLADA mesh budget exceeded"
    );
    budget.indices += triangles * 3;
    let mut mesh = Mesh {
        faces: topology.faces,
        holes: topology.holes,
        ..Default::default()
    };
    if let Some(weights) = weights {
        ensure!(
            weights.len() == position.source.count,
            "COLLADA skin weights must match the position accessor"
        );
        mesh.influences.resize_with(weights.sets, Vec::new);
    }
    if let Some(morph) = morph {
        mesh.morph_targets = morph.targets(position.source.count, normal.is_some())?;
    }
    let mut indexed = HashMap::new();
    for corner in topology.packed.chunks_exact(width) {
        let key = [
            corner[position.offset],
            index(normal, corner),
            index(uv, corner),
            index(color, corner),
        ];
        let vertex = match indexed.entry(key) {
            std::collections::hash_map::Entry::Occupied(entry) => *entry.get(),
            std::collections::hash_map::Entry::Vacant(entry) => {
                budget.vertices += 1;
                ensure!(
                    budget.vertices <= VERTEX_LIMIT,
                    "COLLADA vertex budget exceeded"
                );
                let vertex = (mesh.positions.len() / 3) as u32;
                let point = position.source.sample::<3>(key[0], 3, 0.)?;
                mesh.positions.extend(point);
                if let Some(weights) = weights {
                    budget.influence_rows += weights.sets;
                    ensure!(
                        budget.influence_rows <= MAX_INFLUENCE_ROWS,
                        "COLLADA mesh influence data exceeds budget"
                    );
                    for (set, row) in mesh
                        .influences
                        .iter_mut()
                        .zip(weights.rows(key[0] as usize)?)
                    {
                        set.push(row);
                    }
                }
                let vertex_normal = normal
                    .map(|normal| normal.source.sample::<3>(key[1], 3, 0.))
                    .transpose()?;
                if let Some(value) = vertex_normal {
                    mesh.normals.extend(value);
                }
                if let Some(morph) = morph {
                    morph.push_deltas(
                        &mut mesh,
                        key[0] as usize,
                        point,
                        vertex_normal,
                        &mut budget.morph_rows,
                    )?;
                }
                if let Some(uv) = uv {
                    let [u, v] = uv.source.sample::<2>(key[2], 2, 0.)?;
                    mesh.texcoords.extend([u, 1. - v]);
                }
                if let Some(color) = color {
                    mesh.colors.extend(
                        color
                            .source
                            .sample::<4>(key[3], 3, 1.)?
                            .map(|x| x.clamp(0., 1.)),
                    );
                }
                entry.insert(vertex);
                vertex
            }
        };
        mesh.indices.push(vertex);
    }
    Ok(mesh)
}

fn index(input: Option<Input<'_>>, corner: &[u32]) -> u32 {
    input.map_or(0, |input| corner[input.offset])
}

fn preferred<'s>(inputs: &Inputs<'_, 's>, semantic: &str, set: Option<usize>) -> Option<Input<'s>> {
    set.and_then(|set| inputs.get(&(semantic, set)).copied())
        .or_else(|| {
            inputs
                .iter()
                .filter(|((kind, _), _)| *kind == semantic)
                .min_by_key(|((_, set), _)| *set)
                .map(|(_, &input)| input)
        })
}

fn parse_list<T: FromStr>(node: Xml<'_, '_>, limit: usize) -> Result<Vec<T>> {
    let mut values = Vec::new();
    for token in text(node).split_ascii_whitespace() {
        ensure!(values.len() < limit, "COLLADA data list exceeds its budget");
        values.push(token.parse().ok().context("Invalid COLLADA data value")?);
    }
    Ok(values)
}

#[cfg(test)]
mod tests {
    use super::Topology;

    #[test]
    fn collada_polygons_fans_and_strips_preserve_corner_tuples_and_winding() {
        for (source, faces, packed) in [
            (
                "<triangles count='1'><p>0 0 1 1 2 2</p></triangles>",
                vec![3],
                vec![0, 0, 1, 1, 2, 2],
            ),
            (
                "<polygons count='1'><p>0 0 1 1 2 2 3 3</p></polygons>",
                vec![4],
                vec![0, 0, 1, 1, 2, 2, 3, 3],
            ),
            (
                "<trifans count='1'><p>0 0 1 1 2 2 3 3</p></trifans>",
                vec![3, 3],
                vec![0, 0, 1, 1, 2, 2, 0, 0, 2, 2, 3, 3],
            ),
            (
                "<tristrips count='1'><p>0 0 1 1 2 2 3 3</p></tristrips>",
                vec![3, 3],
                vec![0, 0, 1, 1, 2, 2, 2, 2, 1, 1, 3, 3],
            ),
        ] {
            let xml = roxmltree::Document::parse(source).unwrap();
            let topology = Topology::read(xml.root_element(), 2).unwrap();
            assert_eq!(topology.faces, faces);
            assert_eq!(topology.packed, packed);
        }
    }
}
