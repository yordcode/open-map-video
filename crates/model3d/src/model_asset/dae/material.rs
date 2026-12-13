use super::{Ids, Xml, child, children, number, reference, required, text};
use crate::model_asset::{
    mesh::{Document, Mesh},
    resource,
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::json;
use std::path::Path;

#[derive(Clone, PartialEq, Eq, Hash)]
pub(super) struct Binding<'a> {
    symbol: &'a str,
    target: &'a str,
    texcoords: Vec<(&'a str, usize)>,
}

pub(super) fn bindings<'a>(instance: Option<Xml<'a, '_>>) -> Result<Vec<Binding<'a>>> {
    let Some(common) = instance
        .and_then(|node| child(node, "bind_material"))
        .and_then(|node| child(node, "technique_common"))
    else {
        return Ok(Vec::new());
    };
    let mut bindings = Vec::new();
    for node in children(common, "instance_material") {
        ensure!(
            bindings.len() < 512,
            "COLLADA material binding budget exceeded"
        );
        let mut texcoords = Vec::new();
        for input in children(node, "bind_vertex_input") {
            if input.attribute("input_semantic") == Some("TEXCOORD") {
                ensure!(
                    texcoords.len() < 16,
                    "COLLADA texture binding budget exceeded"
                );
                texcoords.push((required(input, "semantic")?, number(input, "input_set", 0)?));
            }
        }
        bindings.push(Binding {
            symbol: required(node, "symbol")?,
            target: required(node, "target")?,
            texcoords,
        });
    }
    Ok(bindings)
}

pub(super) struct Style<'a> {
    name: &'a str,
    diffuse: Option<[f32; 4]>,
    emissive: [f32; 3],
    roughness: f32,
    opacity: f32,
    image: Option<&'a str>,
    pub uv_set: Option<usize>,
}

impl Default for Style<'_> {
    fn default() -> Self {
        Self {
            name: "COLLADA material",
            diffuse: None,
            emissive: [0.; 3],
            roughness: 0.85,
            opacity: 1.,
            image: None,
            uv_set: None,
        }
    }
}

impl<'a> Style<'a> {
    pub(super) fn resolve(
        primitive: Xml<'a, '_>,
        ids: &Ids<'a, '_>,
        bindings: &[Binding<'a>],
    ) -> Result<Self> {
        let Some(symbol) = primitive.attribute("material") else {
            return Ok(Self::default());
        };
        let binding = bindings.iter().find(|binding| binding.symbol == symbol);
        let material = match binding {
            Some(binding) => reference(ids, binding.target, "material")?,
            None => match ids
                .get(symbol)
                .copied()
                .filter(|node| node.has_tag_name("material"))
            {
                Some(material) => material,
                None => return Ok(Self::default()),
            },
        };
        let mut style = Self {
            name: super::name(material),
            ..Self::default()
        };
        let instance =
            child(material, "instance_effect").context("COLLADA material has no effect")?;
        let effect = reference(ids, required(instance, "url")?, "effect")?;
        let Some(profile) = child(effect, "profile_COMMON") else {
            return Ok(style);
        };
        let Some(shader) = child(profile, "technique").and_then(|technique| {
            technique.children().find(|child| {
                matches!(
                    child.tag_name().name(),
                    "constant" | "lambert" | "blinn" | "phong"
                )
            })
        }) else {
            return Ok(style);
        };
        let diffuse = child(shader, "diffuse");
        if let Some(color) = diffuse.and_then(|diffuse| child(diffuse, "color")) {
            style.diffuse = Some(color4(color)?);
        }
        if let Some(color) = child(shader, "emission").and_then(|emission| child(emission, "color"))
        {
            let [r, g, b, _] = color4(color)?;
            style.emissive = [r, g, b];
        }
        if let Some(shininess) = float_property(shader, "shininess")? {
            style.roughness = (2. / (shininess.max(0.) + 2.)).sqrt().clamp(0.15, 1.);
        }
        style.opacity = opacity(shader)?;
        if let Some(texture) = diffuse.and_then(|diffuse| child(diffuse, "texture")) {
            let sampler = required(texture, "texture")?;
            style.image = Some(image_uri(profile, effect, ids, sampler)?);
            style.uv_set = texture.attribute("texcoord").and_then(|semantic| {
                binding.and_then(|binding| {
                    binding
                        .texcoords
                        .iter()
                        .find_map(|&(input, set)| (input == semantic).then_some(set))
                })
            });
        }
        Ok(style)
    }

    pub(super) fn push(self, document: &mut Document, root: &Path, mesh: &Mesh) -> Result<usize> {
        let texture = self.image.filter(|_| !mesh.texcoords.is_empty());
        let base = if texture.is_some() || !mesh.colors.is_empty() {
            1.
        } else {
            0.78
        };
        let [r, g, b, a] = self.diffuse.unwrap_or([base, base, base, 1.]);
        let alpha = a * self.opacity;
        let mut pbr = json!({
            "baseColorFactor":[r,g,b,alpha], "metallicFactor":0., "roughnessFactor":self.roughness,
        });
        let mut transparent = alpha < 1.
            || mesh
                .colors
                .as_chunks::<4>()
                .0
                .iter()
                .any(|rgba| rgba[3] < 1.);
        if let Some(uri) = texture {
            let portable = uri.replace('\\', "/");
            let (index, has_alpha) =
                document.texture(&portable, || resource(&portable, Some(root)))?;
            pbr["baseColorTexture"] = json!({"index":index});
            transparent |= has_alpha;
        }
        let index = document.materials.len();
        document.materials.push(json!({
            "name":self.name, "emissiveFactor":self.emissive, "pbrMetallicRoughness":pbr,
            "doubleSided":true, "alphaMode":if transparent {"BLEND"} else {"OPAQUE"},
        }));
        Ok(index)
    }
}

fn opacity(shader: Xml<'_, '_>) -> Result<f32> {
    let scalar = float_property(shader, "transparency")?
        .unwrap_or(1.)
        .clamp(0., 1.);
    let Some(transparent) = child(shader, "transparent") else {
        return Ok(scalar);
    };
    let Some(color) = child(transparent, "color") else {
        return Ok(scalar);
    };
    let [r, g, b, a] = color4(color)?;
    let luminance = r * 0.2126 + g * 0.7152 + b * 0.0722;
    Ok(match transparent.attribute("opaque").unwrap_or("A_ONE") {
        "A_ONE" => a * scalar,
        "RGB_ONE" => luminance * scalar,
        "A_ZERO" => 1. - a * scalar,
        "RGB_ZERO" => 1. - luminance * scalar,
        _ => bail!("Unknown COLLADA opacity mode"),
    })
}

fn float_property(shader: Xml<'_, '_>, property: &str) -> Result<Option<f32>> {
    child(shader, property)
        .and_then(|property| child(property, "float"))
        .map(|float| finite(text(float)))
        .transpose()
}

fn color4(node: Xml<'_, '_>) -> Result<[f32; 4]> {
    let mut words = text(node).split_ascii_whitespace();
    let mut color = [1.; 4];
    for channel in &mut color[..3] {
        *channel =
            finite(words.next().context("Incomplete COLLADA material color")?)?.clamp(0., 1.);
    }
    if let Some(alpha) = words.next() {
        color[3] = finite(alpha)?.clamp(0., 1.);
    }
    ensure!(
        words.next().is_none(),
        "Too many COLLADA material color values"
    );
    Ok(color)
}

fn finite(raw: &str) -> Result<f32> {
    let value = raw.parse::<f32>()?;
    ensure!(value.is_finite(), "Nonfinite COLLADA material value");
    Ok(value)
}

fn image_uri<'a, 'input>(
    profile: Xml<'a, 'input>,
    effect: Xml<'a, 'input>,
    ids: &Ids<'a, 'input>,
    sampler: &'a str,
) -> Result<&'a str> {
    let parameter = |sid| {
        children(profile, "newparam")
            .chain(children(effect, "newparam"))
            .find(|node| node.attribute("sid") == Some(sid))
    };
    let image_id = match parameter(sampler).and_then(|parameter| child(parameter, "sampler2D")) {
        Some(sampler) => {
            if let Some(image) = child(sampler, "instance_image") {
                required(image, "url")?
            } else {
                let surface = child(sampler, "source").context("COLLADA sampler has no source")?;
                let surface = parameter(text(surface))
                    .and_then(|parameter| child(parameter, "surface"))
                    .and_then(|surface| child(surface, "init_from"))
                    .context("COLLADA sampler surface has no image")?;
                text(surface)
            }
        }
        None => sampler,
    };
    let image_id = image_id.strip_prefix('#').unwrap_or(image_id);
    let image = ids
        .get(image_id)
        .copied()
        .filter(|node| node.has_tag_name("image"))
        .with_context(|| format!("Missing COLLADA image {image_id}"))?;
    let init = child(image, "init_from").context("COLLADA image has no location")?;
    let path = text(child(init, "ref").unwrap_or(init));
    ensure!(!path.is_empty(), "COLLADA image has an empty location");
    Ok(path)
}
