//! Read COLLADA morph targets in control-point order.
use super::{
    Ids, Xml,
    accessor::{Accessor, input},
    child, geometry, reference, required,
};
use crate::model_asset::mesh::{Mesh, MorphTarget};
use crate::model_morph::{MAX_DELTA_ROWS, MAX_TARGETS, weight_valid};
use anyhow::{Context, Result, bail, ensure};
use glam::Vec3;
use roxmltree::NodeId;
use std::collections::HashMap;

pub(super) struct Morph<'a, 'input> {
    pub id: NodeId,
    pub geometry: Xml<'a, 'input>,
    pub defaults: Vec<f32>,
    relative: bool,
    source: NodeId,
    array: NodeId,
    layout: [usize; 2],
    shapes: Vec<geometry::ShapePoints>,
}

impl<'a, 'input> Morph<'a, 'input> {
    pub(super) fn read(
        controller: Xml<'a, 'input>,
        ids: &Ids<'a, 'input>,
        rows: &mut usize,
    ) -> Result<Self> {
        let morph = child(controller, "morph").context("Unsupported COLLADA controller")?;
        let geometry = reference(ids, required(morph, "source")?, "geometry")?;
        let relative = match morph.attribute("method").unwrap_or("NORMALIZED") {
            "NORMALIZED" => false,
            "RELATIVE" => true,
            _ => bail!("Unknown COLLADA morph method"),
        };
        let targets = child(morph, "targets").context("COLLADA morph lacks targets")?;
        let (_, shapes) = input(targets, "MORPH_TARGET", ids)?;
        let names = Accessor::read(shapes, ids, 1, MAX_TARGETS)?.names()?;
        let (_, weights) = input(targets, "MORPH_WEIGHT", ids)?;
        let accessor = Accessor::read(weights, ids, 1, MAX_TARGETS)?;
        ensure!(
            accessor.array.has_tag_name("float_array") && names.len() == accessor.count,
            "COLLADA morph targets and weights differ in count"
        );
        let defaults = accessor.values(1, |token| {
            let value: f32 = token.context("Missing COLLADA morph weight")?.parse()?;
            ensure!(weight_valid(value), "Invalid COLLADA morph weight");
            Ok(value)
        })?;
        let shapes = names
            .into_iter()
            .map(|id| {
                let target = ids
                    .get(id.strip_prefix('#').unwrap_or(id))
                    .copied()
                    .filter(|node| node.has_tag_name("geometry"))
                    .context("Missing COLLADA morph target geometry")?;
                geometry::shape_points(target, ids, rows)
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(Self {
            id: controller.id(),
            geometry,
            defaults,
            relative,
            source: weights.id(),
            array: accessor.array.id(),
            layout: [accessor.offset, accessor.stride],
            shapes,
        })
    }

    pub(super) fn targets(&self, positions: usize, normals: bool) -> Result<Vec<MorphTarget>> {
        self.shapes
            .iter()
            .map(|shape| {
                ensure!(
                    shape.positions.len() == positions,
                    "COLLADA morph target positions must match the base control points"
                );
                Ok(MorphTarget {
                    normals: (normals && shape.normals.is_some()).then(Vec::new),
                    ..Default::default()
                })
            })
            .collect()
    }

    pub(super) fn push_deltas(
        &self,
        mesh: &mut Mesh,
        point: usize,
        position: [f32; 3],
        normal: Option<[f32; 3]>,
        rows: &mut usize,
    ) -> Result<()> {
        for (target, shape) in mesh.morph_targets.iter_mut().zip(&self.shapes) {
            *rows += 1 + usize::from(target.normals.is_some());
            ensure!(
                *rows <= MAX_DELTA_ROWS,
                "COLLADA morph deltas exceed budget"
            );
            target
                .positions
                .push(self.delta(shape.positions[point], position));
            if let (Some(output), Some(values), Some(normal)) =
                (&mut target.normals, &shape.normals, normal)
            {
                output.push(self.delta(values[point], normal));
            }
        }
        Ok(())
    }

    fn delta(&self, target: [f32; 3], base: [f32; 3]) -> [f32; 3] {
        if self.relative {
            target
        } else {
            (Vec3::from(target) - Vec3::from(base)).to_array()
        }
    }
}

#[derive(Default)]
pub(super) struct Animations {
    sources: HashMap<NodeId, WeightNodes>,
    arrays: HashMap<NodeId, Vec<ArrayAddress>>,
}

struct ArrayAddress {
    source: NodeId,
    layout: [usize; 2],
}

pub(super) struct WeightNodes {
    pub defaults: Vec<f32>,
    pub nodes: Vec<usize>,
}

impl Animations {
    pub(super) fn register(&mut self, morph: &Morph<'_, '_>, node: usize) {
        let entry = self.arrays.entry(morph.array).or_default();
        if !entry.iter().any(|address| address.source == morph.source) {
            entry.push(ArrayAddress {
                source: morph.source,
                layout: morph.layout,
            });
        }
        self.sources
            .entry(morph.source)
            .or_insert_with(|| WeightNodes {
                defaults: morph.defaults.clone(),
                nodes: Vec::new(),
            })
            .nodes
            .push(node);
    }

    pub(super) fn addresses(
        &self,
        id: NodeId,
        member: &str,
    ) -> Result<Vec<(NodeId, usize, usize)>> {
        let direct = [ArrayAddress {
            source: id,
            layout: [0, 1],
        }];
        let sources = match self.arrays.get(&id) {
            Some(sources) => sources.as_slice(),
            None if self.sources.contains_key(&id) => &direct,
            None => return Ok(Vec::new()),
        };
        let index = if member.is_empty() {
            None
        } else {
            Some(
                member
                    .strip_prefix('(')
                    .and_then(|value| value.strip_suffix(')'))
                    .context("Invalid COLLADA morph weight target")?
                    .parse::<usize>()?,
            )
        };
        let mut targets = Vec::new();
        for address in sources {
            let width = self.sources[&address.source].defaults.len();
            let [offset, stride] = address.layout;
            if let Some(index) = index {
                if let Some(row) = index
                    .checked_sub(offset)
                    .filter(|index| index.is_multiple_of(stride))
                    .map(|index| index / stride)
                    .filter(|&index| index < width)
                {
                    targets.push((address.source, row, 1));
                }
            } else {
                ensure!(
                    address.layout == [0, 1],
                    "COLLADA morph animation requires a packed whole-array target"
                );
                targets.push((address.source, 0, width));
            }
        }
        ensure!(
            !targets.is_empty(),
            "COLLADA animation morph weight index is out of range"
        );
        Ok(targets)
    }

    pub(super) fn source(&self, id: NodeId) -> &WeightNodes {
        &self.sources[&id]
    }
}
