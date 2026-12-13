//! Resolve COLLADA controller instances and copy skeleton-relative joints into glTF.
use super::{
    Importer, Occurrence, Xml, child, children, local_id, morph::Morph, name, reference, required,
    skin::Skin, text,
};
use crate::model_skin::MAX_SKINS;
use anyhow::{Context, Result, ensure};
use serde_json::json;
use std::collections::{HashMap, HashSet, hash_map::Entry};

const LOOKUP_LIMIT: usize = 100_000;

impl Importer<'_, '_, '_> {
    pub(super) fn finish_controllers(&mut self) -> Result<()> {
        if self.controllers.is_empty() {
            return Ok(());
        }
        let occurrences = std::mem::take(&mut self.occurrences);
        let lookup = Lookup::new(&occurrences);
        let mut skins = HashMap::new();
        let mut morphs = HashMap::new();
        let mut morph_rows = 0;
        let mut written = 0;
        for binding in std::mem::take(&mut self.controllers) {
            let instance = binding.instance;
            let controller = reference(&self.ids, required(instance, "url")?, "controller")?;
            let skin: Option<&Skin<'_, '_>> = if child(controller, "skin").is_some() {
                Some(match skins.entry(controller.id()) {
                    Entry::Occupied(entry) => entry.into_mut(),
                    Entry::Vacant(entry) => entry.insert(Skin::read(controller, &self.ids)?),
                })
            } else {
                None
            };
            let source = skin.map_or(controller, |skin| skin.source);
            let morph: Option<&Morph<'_, '_>> = if source.has_tag_name("controller") {
                Some(match morphs.entry(source.id()) {
                    Entry::Occupied(entry) => entry.into_mut(),
                    Entry::Vacant(entry) => {
                        entry.insert(Morph::read(source, &self.ids, &mut morph_rows)?)
                    }
                })
            } else {
                None
            };
            let geometry = morph.map_or(source, |morph| morph.geometry);
            let Some(mesh) = self.mesh(geometry, Some(instance), skin, morph)? else {
                continue;
            };
            let mut node = json!({"name":name(occurrences[binding.owner].source),"mesh":mesh});
            if let Some(skin) = skin {
                ensure!(written < MAX_SKINS, "COLLADA skin count exceeds budget");
                written += 1;
                let mut rig = Rig {
                    lookup: &lookup,
                    attach: binding.attach,
                    nodes: HashMap::new(),
                };
                let resolution = lookup.resolve(instance, binding.owner)?;
                node["skin"] = json!(rig.write_skin(self, skin, resolution)?);
            }
            let node = self.push_node(node, Some(binding.attach))?;
            if let Some(morph) = morph {
                self.morph_animations.register(morph, node);
            }
        }
        Ok(())
    }
}

struct Lookup<'scene, 'a, 'input> {
    occurrences: &'scene [Occurrence<'a, 'input>],
    ids: HashMap<&'a str, Vec<usize>>,
    sids: HashMap<&'a str, Vec<usize>>,
}

impl<'scene, 'a, 'input> Lookup<'scene, 'a, 'input> {
    fn new(occurrences: &'scene [Occurrence<'a, 'input>]) -> Self {
        let mut ids = HashMap::<_, Vec<_>>::new();
        let mut sids = HashMap::<_, Vec<_>>::new();
        for (index, occurrence) in occurrences.iter().enumerate() {
            if let Some(id) = occurrence.source.attribute("id") {
                ids.entry(id).or_default().push(index);
            }
            if let Some(sid) = occurrence.source.attribute("sid") {
                sids.entry(sid).or_default().push(index);
            }
        }
        Self {
            occurrences,
            ids,
            sids,
        }
    }

    fn lineage(&self, node: usize) -> impl Iterator<Item = usize> + Clone + '_ {
        std::iter::successors(Some(node), |&node| self.occurrences[node].parent)
    }

    fn resolve(
        &self,
        instance: Xml<'a, 'input>,
        owner: usize,
    ) -> Result<Resolution<'_, 'scene, 'a, 'input>> {
        let branch: HashMap<_, _> = self
            .lineage(owner)
            .enumerate()
            .map(|(distance, node)| (node, usize::MAX - distance))
            .collect();
        let mut search = 0;
        let roots = children(instance, "skeleton")
            .map(|root| {
                let id = local_id(text(root))?;
                let candidates = self.ids.get(id).with_context(|| {
                    format!("Missing COLLADA skeleton root {id} in selected scene")
                })?;
                search += candidates.len();
                ensure!(
                    search <= LOOKUP_LIMIT,
                    "COLLADA skeleton lookup exceeds budget"
                );
                best(candidates.iter().copied(), |node| {
                    self.branch_score(node, &branch)
                })
                .map_err(|_| anyhow::anyhow!("Ambiguous COLLADA skeleton root {id}"))
            })
            .collect::<Result<HashSet<_>>>()?;
        Ok(Resolution {
            lookup: self,
            roots,
            branch,
            search,
        })
    }

    fn branch_score(&self, node: usize, branch: &HashMap<usize, usize>) -> usize {
        self.lineage(node)
            .find_map(|index| branch.get(&index).copied())
            .unwrap_or(0)
    }
}

struct Resolution<'lookup, 'scene, 'a, 'input> {
    lookup: &'lookup Lookup<'scene, 'a, 'input>,
    roots: HashSet<usize>,
    branch: HashMap<usize, usize>,
    search: usize,
}

impl Resolution<'_, '_, '_, '_> {
    fn joint(&mut self, key: &str, idref: bool) -> Result<(usize, Option<usize>)> {
        let (path, name) = key.rsplit_once('/').unwrap_or(("", key));
        for candidates in [
            (!idref).then(|| self.lookup.sids.get(name)).flatten(),
            self.lookup.ids.get(name),
        ]
        .into_iter()
        .flatten()
        {
            self.search += candidates.len();
            ensure!(
                self.search <= LOOKUP_LIMIT,
                "COLLADA joint lookup exceeds budget"
            );
            let candidates = candidates.iter().filter_map(|&node| {
                let lineage = self.lookup.lineage(node);
                let root = lineage
                    .clone()
                    .find(|ancestor| self.roots.contains(ancestor));
                if root.is_none() && !self.roots.is_empty() {
                    return None;
                }
                if !path.is_empty() {
                    let mut parents = lineage.skip(1).take_while(|&index| Some(index) != root);
                    let mut parts = path.rsplit('/').peekable();
                    while let Some(part) = parts.next() {
                        let matches = |index: usize| {
                            let source = self.lookup.occurrences[index].source;
                            source.attribute("sid") == Some(part)
                                || source.attribute("id") == Some(part)
                        };
                        if !parents.any(matches)
                            && !(parts.peek().is_none() && root.is_some_and(matches))
                        {
                            return None;
                        }
                    }
                }
                Some((node, root))
            });
            match best(candidates, |(node, _)| {
                self.lookup.branch_score(node, &self.branch)
            }) {
                Ok(joint) => return Ok(joint),
                Err(ambiguous) if ambiguous => anyhow::bail!("Ambiguous COLLADA joint {key}"),
                Err(_) => {}
            }
        }
        anyhow::bail!("Missing COLLADA joint {key} in its skeleton scope")
    }
}

fn best<T: Copy>(
    candidates: impl Iterator<Item = T>,
    score: impl Fn(T) -> usize,
) -> std::result::Result<T, bool> {
    let mut best = None;
    let mut tied = false;
    for candidate in candidates {
        let rank = score(candidate);
        match best {
            Some((_, high)) if high > rank => {}
            Some((_, high)) if high == rank => tied = true,
            _ => {
                best = Some((candidate, rank));
                tied = false;
            }
        }
    }
    if tied {
        Err(true)
    } else {
        best.map(|(candidate, _)| candidate).ok_or(false)
    }
}

struct Rig<'lookup, 'scene, 'a, 'input> {
    lookup: &'lookup Lookup<'scene, 'a, 'input>,
    attach: usize,
    nodes: HashMap<(usize, Option<usize>), usize>,
}

impl<'a, 'input> Rig<'_, '_, 'a, 'input> {
    fn write_skin(
        &mut self,
        importer: &mut Importer<'a, 'input, '_>,
        skin: &Skin<'_, '_>,
        mut resolution: Resolution<'_, '_, '_, '_>,
    ) -> Result<usize> {
        let mut joints = Vec::with_capacity(skin.bind_matrices.len());
        let mut unique = HashSet::new();
        for &joint in &skin.joints {
            let (node, root) = resolution.joint(joint, skin.names_are_ids)?;
            ensure!(unique.insert(node), "Duplicate COLLADA skin joint");
            joints.push(self.copy_joint(importer, node, root)?);
        }
        if skin.has_bind_shape_joint() {
            joints.push(importer.push_node(json!({"name":"Bind shape"}), Some(self.attach))?);
        }
        importer.document.skin(&joints, &skin.bind_matrices)
    }

    fn copy_joint(
        &mut self,
        importer: &mut Importer<'a, 'input, '_>,
        node: usize,
        root: Option<usize>,
    ) -> Result<usize> {
        if let Some(&index) = self.nodes.get(&(node, root)) {
            return Ok(index);
        }
        let occurrence = &self.lookup.occurrences[node];
        // COLLADA transforms each joint relative to the chosen skeleton root, then
        // places the whole skinned mesh at the controller instance.
        let parent = match occurrence.parent.filter(|_| Some(node) != root) {
            Some(parent) => self.copy_joint(importer, parent, root)?,
            None => self.attach,
        };
        let index = if Some(node) == root {
            parent
        } else {
            importer.push_transform_stack(occurrence.source, parent)?
        };
        let index = if index == parent {
            importer.push_node(json!({"name":name(occurrence.source)}), Some(parent))?
        } else {
            index
        };
        self.nodes.insert((node, root), index);
        Ok(index)
    }
}
