//! Saved model-parent bindings and physical image/video attachment placement.
use crate::{
    project::{Layer, Project},
    tracking::LayerId,
};
use anyhow::{Context, Result, ensure};
use glam::{DMat4, DVec3};
use openmapvideo_model3d::{
    model_canvas::{AnimationRequest, ModelView},
    model_surface_query::Anchor,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Orientation {
    Fixed,
    #[default]
    Billboard,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Mount {
    #[default]
    Roof,
    Surface(Anchor),
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Source {
    FrozenRegion {
        anchor: [f64; 2],
        plane: [f64; 16],
    },
    Model {
        parent: LayerId,
        #[serde(default)]
        segments: Vec<LayerId>,
        digest: String,
        #[serde(default)]
        mount: Mount,
    },
    Frozen {
        anchor: [f64; 2],
        frame: [f64; 16],
    },
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub orientation: Orientation,
    pub size: [f64; 2],
    /// Tangent, up and outward offsets in physical metres before billboarding.
    pub offset: [f64; 3],
    pub rotation: f64,
    pub opacity: f64,
    pub rotation_keys: crate::model_motion::Track,
    pub opacity_keys: crate::model_motion::Track,
    pub double_sided: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub layout: Option<text::Layout>,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            orientation: Orientation::Billboard,
            size: [40., 20.],
            offset: [0.; 3],
            rotation: 0.,
            opacity: 1.,
            rotation_keys: Default::default(),
            opacity_keys: Default::default(),
            double_sided: true,
            layout: None,
        }
    }
}
impl Settings {
    fn valid(&self) -> bool {
        self.layout.as_ref().is_none_or(|layout| layout.valid())
            && self
                .size
                .iter()
                .all(|v| v.is_finite() && (0.0001..=1e6).contains(v))
            && self.offset.iter().all(|v| v.is_finite() && v.abs() <= 1e6)
            && self.rotation.is_finite()
            && self.rotation.abs() <= 1e12
            && self.opacity.is_finite()
            && (0.0..=1.0).contains(&self.opacity)
            && self.rotation_keys.valid()
            && self.opacity_keys.valid()
            && self
                .rotation_keys
                .keys
                .iter()
                .all(|k| k.value.abs() <= 1e12)
            && self
                .opacity_keys
                .keys
                .iter()
                .all(|k| (0.0..=1.0).contains(&k.value))
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Attachment {
    pub source: Source,
    pub settings: Settings,
}
impl Attachment {
    pub fn contains_parent(&self, id: LayerId) -> bool {
        matches!(&self.source,Source::Model {parent,segments,..} if *parent==id || segments.contains(&id))
    }
    pub fn shift(&mut self, delta: f32) {
        for track in [
            &mut self.settings.rotation_keys,
            &mut self.settings.opacity_keys,
        ] {
            for key in &mut track.keys {
                key.time += delta;
            }
        }
    }
    pub fn link_split(&mut self, owner: LayerId, segment: LayerId) {
        if self.contains_parent(owner)
            && let Source::Model { segments, .. } = &mut self.source
            && !segments.contains(&segment)
        {
            segments.push(segment);
        }
    }
    pub fn remaining_parent(&self, p: &Project, excluded: LayerId) -> bool {
        match &self.source {Source::Model {parent,segments,digest,..}=>std::iter::once(parent).chain(segments).any(|id|*id!=excluded && p.meta.iter().enumerate().any(|(i,m)|m.id==*id && matches!(p.layers.get(i),Some(Layer::Model(model)) if model.asset.digest==*digest))),Source::Frozen {..} | Source::FrozenRegion {..}=>false}
    }
    fn valid(&self) -> bool {
        self.settings.valid()
            && match &self.source {
                Source::Model {
                    parent,
                    segments,
                    digest,
                    mount,
                } => {
                    parent.0 != 0
                        && segments.len() <= 1024
                        && segments.iter().all(|id| id.0 != 0 && id != parent)
                        && {
                            let mut seen = std::collections::HashSet::new();
                            segments.iter().all(|id| seen.insert(*id))
                        }
                        && digest.len() == 64
                        && digest.bytes().all(|c| c.is_ascii_hexdigit())
                        && match mount {
                            Mount::Roof => true,
                            Mount::Surface(a) => {
                                a.weights
                                    .iter()
                                    .all(|v| v.is_finite() && (0.0..=1.).contains(v))
                                    && (a.weights.iter().sum::<f64>() - 1.).abs() < 1e-6
                            }
                        }
                }
                Source::FrozenRegion { anchor, plane } => {
                    anchor.iter().all(|v| v.is_finite())
                        && anchor[1].abs() <= 85.0511
                        && region::valid_plane(DMat4::from_cols_array(plane))
                }
                Source::Frozen { anchor, frame } => {
                    anchor.iter().all(|v| v.is_finite())
                        && anchor[1].abs() <= 85.0511
                        && valid_frame(DMat4::from_cols_array(frame))
                }
            }
    }
}
fn valid_frame(m: DMat4) -> bool {
    m.is_finite()
        && m.to_cols_array().iter().all(|v| v.abs() <= 1e12)
        && m.x_axis.w == 0.
        && m.y_axis.w == 0.
        && m.z_axis.w == 0.
        && m.w_axis.w == 1.
        && [
            m.x_axis.truncate(),
            m.y_axis.truncate(),
            m.z_axis.truncate(),
        ]
        .iter()
        .all(|v| (v.length_squared() - 1.).abs() < 1e-6)
        && m.x_axis.truncate().dot(m.y_axis.truncate()).abs() < 1e-6
        && m.x_axis
            .truncate()
            .cross(m.y_axis.truncate())
            .dot(m.z_axis.truncate())
            > 1. - 1e-6
}
pub struct Evaluated {
    pub anchor: [f64; 2],
    pub plane: DMat4,
    pub opacity: f32,
}
pub(crate) fn animation(
    project: &Project,
    index: usize,
    model: &crate::model3d::Layer,
    view: &ModelView,
    time: f32,
) -> Result<Option<AnimationRequest>> {
    let Some(clips) = view.animation_clips() else {
        return Ok(None);
    };
    let meta = project.meta(index);
    let settings = meta.model_motion.playback;
    let clip = clips
        .get(settings.clip)
        .context("Missing parent animation clip")?;
    Ok(Some(
        settings
            .request(
                time,
                meta.animation_span.map_or(model.start, |s| s[0]),
                clip.duration,
            )
            .map_err(anyhow::Error::msg)?,
    ))
}
/// Resolve saved IDs only. Replacements and missing sources remain explicit failures.
pub(crate) fn parent_at(
    project: &Project,
    attachment: &Attachment,
    time: f32,
    view: &crate::geo::View,
) -> Result<Option<(usize, crate::model3d::Layer, Mount)>> {
    let Source::Model {
        parent,
        segments,
        digest,
        mount,
    } = &attachment.source
    else {
        return Ok(None);
    };
    let mut found = false;
    for id in std::iter::once(parent).chain(segments) {
        let Some(index) = project.meta.iter().position(|m| m.id == *id) else {
            continue;
        };
        let Some(Layer::Model(model)) = project.layers.get(index) else {
            continue;
        };
        ensure!(
            model.asset.digest == *digest,
            "Attachment parent asset changed; reattach explicitly"
        );
        found = true;
        if let Some(model) = crate::model_follow::evaluated(project, index, time, view)
            .map_err(anyhow::Error::msg)?
        {
            return Ok(Some((index, model, *mount)));
        }
    }
    ensure!(
        found,
        "Attachment parent is missing; reattach or restore the parent"
    );
    Ok(None)
}
pub(crate) fn evaluate_with(
    project: &Project,
    index: usize,
    time: f32,
    view: &crate::geo::View,
    mut model_view: impl FnMut(usize, &crate::model3d::Layer) -> Result<Arc<ModelView>>,
) -> Result<Option<Evaluated>> {
    let meta = project
        .meta
        .get(index)
        .context("Missing attachment metadata")?;
    let attachment = meta
        .model_attachment
        .as_ref()
        .context("Layer is not attached to a model")?;
    ensure!(attachment.valid(), "Invalid model attachment settings");
    ensure!(
        meta.attachment.is_none(),
        "A layer cannot follow footage and a model together"
    );
    ensure!(
        project
            .layers
            .get(index)
            .is_some_and(|layer| matches!(layer, Layer::Overlay { .. })
                || text::supported(layer)
                || matches!(layer, Layer::Region(r) if r.surface.is_some())),
        "Unsupported model attachment content"
    );
    ensure!(time.is_finite(), "Invalid attachment time");
    let (start, end) = crate::timeline::span(&project.layers[index], project.duration);
    if project.hidden(index)
        || time < start
        || time > end
        || (time == end && end < project.duration)
    {
        return Ok(None);
    }
    if let Layer::Region(r) = &project.layers[index]
        && let Some(patch) = &r.surface
    {
        let (anchor, plane) = match &attachment.source {
            Source::FrozenRegion { anchor, plane } => (*anchor, DMat4::from_cols_array(plane)),
            Source::Model { .. } => {
                let Some((parent, model, _)) = parent_at(project, attachment, time, view)? else {
                    return Ok(None);
                };
                let resident = model_view(parent, &model)?;
                let request = animation(project, parent, &model, &resident, time)?;
                (
                    model.anchor,
                    patch.plane(&resident, request, model.placement())?,
                )
            }
            Source::Frozen { .. } => {
                anyhow::bail!("Surface region has an incompatible frozen frame")
            }
        };
        return Ok(view.model_to_clip(anchor).map(|_| Evaluated {
            anchor,
            plane,
            opacity: 1.,
        }));
    }
    let (anchor, base) = match &attachment.source {
        Source::FrozenRegion { .. } => anyhow::bail!("Frozen region needs surface geometry"),
        Source::Frozen { anchor, frame } => (*anchor, DMat4::from_cols_array(frame)),
        Source::Model { .. } => {
            let Some((parent, model, mount)) = parent_at(project, attachment, time, view)? else {
                return Ok(None);
            };
            ensure!(
                project.meta(parent).id != meta.id,
                "Attachment cannot parent itself"
            );
            let resident = model_view(parent, &model)?;
            let request = animation(project, parent, &model, &resident, time)?;
            let (point, right, up, normal) = match mount {
                Mount::Roof => {
                    let bounds = resident.sampled_bounds(request)?;
                    (
                        model.up_axis.roof(bounds),
                        model.up_axis.asset_vector(DVec3::X),
                        model.up_axis.asset_vector(DVec3::Y),
                        model.up_axis.asset_vector(DVec3::Z),
                    )
                }
                Mount::Surface(anchor) => {
                    let point = resident.surface_point(&anchor, request)?;
                    (point.position, point.tangent, point.bitangent, point.normal)
                }
            };
            let placement = model.placement();
            let right = placement.transform_vector3(right).normalize();
            let up = placement.transform_vector3(up);
            let up = (up - right * up.dot(right)).normalize();
            let normal = placement
                .inverse()
                .transpose()
                .transform_vector3(normal)
                .normalize();
            let point = placement.transform_point3(point)
                + if matches!(mount, Mount::Surface(_)) {
                    normal * 0.01
                } else {
                    DVec3::ZERO
                };
            (
                model.anchor,
                DMat4::from_cols(
                    right.extend(0.),
                    up.extend(0.),
                    normal.extend(0.),
                    point.extend(1.),
                ),
            )
        }
    };
    ensure!(valid_frame(base), "Invalid attachment physical frame");
    let Some(camera) = view.model_to_clip(anchor) else {
        return Ok(None);
    };
    let settings = &attachment.settings;
    let position = base.w_axis.truncate()
        + base.x_axis.truncate() * settings.offset[0]
        + base.y_axis.truncate() * settings.offset[1]
        + base.z_axis.truncate() * settings.offset[2];
    let (right, up, normal) = if settings.orientation == Orientation::Billboard {
        let c = camera * position.extend(1.);
        ensure!(c.is_finite(), "Invalid attachment projection");
        if c.w <= 0. {
            return Ok(None);
        }
        let ndc = c.truncate() / c.w;
        let inv = camera.inverse();
        let right = (inv.project_point3(ndc + DVec3::X * 0.001) - position).normalize();
        let up = inv.project_point3(ndc + DVec3::Y * 0.001) - position;
        let up = (up - right * up.dot(right)).normalize();
        (right, up, right.cross(up).normalize())
    } else {
        (
            base.x_axis.truncate(),
            base.y_axis.truncate(),
            base.z_axis.truncate(),
        )
    };
    let basis = DMat4::from_cols(
        right.extend(0.),
        up.extend(0.),
        normal.extend(0.),
        position.extend(1.),
    );
    ensure!(valid_frame(basis), "Invalid attachment orientation");
    let rotation = settings
        .rotation_keys
        .sample(time, settings.rotation, true)
        .to_radians();
    let plane = basis
        * DMat4::from_rotation_z(rotation)
        * DMat4::from_scale(DVec3::new(settings.size[0], settings.size[1], 1.));
    ensure!(
        plane.is_finite() && plane.to_cols_array().iter().all(|v| v.abs() <= 1e12),
        "Attachment placement exceeds physical bounds"
    );
    let opacity = settings.opacity_keys.sample(time, settings.opacity, false);
    ensure!((0.0..=1.).contains(&opacity), "Invalid attachment opacity");
    Ok(Some(Evaluated {
        anchor,
        plane,
        opacity: opacity as f32,
    }))
}
/// Content audio follows the same explicit parent visibility intervals, without decoding a model.
pub fn content_spans(project: &Project, index: usize) -> Vec<[f32; 2]> {
    let Some(layer) = project.layers.get(index) else {
        return vec![];
    };
    if project.hidden(index) {
        return vec![];
    }
    let (start, end) = crate::timeline::span(layer, project.duration);
    let Some(attachment) = project
        .meta
        .get(index)
        .and_then(|m| m.model_attachment.as_ref())
    else {
        return vec![[start, end]];
    };
    if !attachment.valid() {
        return vec![];
    }
    let Source::Model {
        parent,
        segments,
        digest,
        ..
    } = &attachment.source
    else {
        return vec![[start, end]];
    };
    let mut spans = vec![];
    for id in std::iter::once(parent).chain(segments) {
        let Some(i) = project.meta.iter().position(|m| m.id == *id) else {
            continue;
        };
        let Some(Layer::Model(model)) = project.layers.get(i) else {
            continue;
        };
        if model.asset.digest != *digest {
            return vec![];
        }
        if project.hidden(i) {
            continue;
        }
        let (s, e) = (start.max(model.start), end.min(model.end));
        if e > s {
            if let Some(binding) = &project.meta[i].attachment {
                spans.extend(crate::tracking::visible_spans(project, binding, [s, e]));
            } else {
                spans.push([s, e]);
            }
        }
    }
    spans.sort_by(|a, b| a[0].total_cmp(&b[0]));
    let mut merged: Vec<[f32; 2]> = vec![];
    for span in spans {
        if let Some(last) = merged.last_mut()
            && span[0] <= last[1]
        {
            last[1] = last[1].max(span[1]);
        } else {
            merged.push(span);
        }
    }
    merged
}
pub fn evaluate(
    project: &Project,
    index: usize,
    time: f32,
    view: &crate::geo::View,
) -> Result<Option<Evaluated>> {
    evaluate_with(project, index, time, view, |_, model| {
        Ok(Arc::new(ModelView::new(Arc::new(model.load_model()?))))
    })
}
pub fn attach(project: &mut Project, index: usize, parent: usize, time: f32) -> Result<()> {
    ensure!(!project.locked(index), "Layer is locked");
    ensure!(index != parent, "A model cannot attach to itself");
    ensure!(
        crate::tracking::followers(project, project.meta(index).id).is_empty(),
        "Detach footage followers before attaching their source to a model"
    );
    ensure!(
        project.meta(index).attachment.is_none(),
        "Detach footage tracking before attaching to a model"
    );
    let layer = project
        .layers
        .get(index)
        .context("Missing attachment layer")?;
    let (ratio, layout) = if let Layer::Overlay { aspect, media, .. } = layer {
        (
            *aspect as f64 * (media.crop[3] - media.crop[1]) as f64
                / (media.crop[2] - media.crop[0]) as f64,
            None,
        )
    } else if text::supported(layer) {
        let layout = text::Styled::default().measure(project, index, time)?;
        let ratio = layout.rect().height() as f64 / layout.rect().width() as f64;
        (ratio, Some(layout))
    } else {
        anyhow::bail!("Select text, a callout, an image or video");
    };
    let Some(Layer::Model(model)) = project.layers.get(parent) else {
        anyhow::bail!("Select a parent model");
    };
    let digest = model.asset.digest.clone();
    ensure!(
        ratio.is_finite() && ratio > 0.,
        "Invalid content aspect ratio"
    );
    project.ensure_ids();
    let id = project.meta(parent).id;
    project.meta_mut(index).model_attachment = Some(Attachment {
        source: Source::Model {
            parent: id,
            segments: vec![],
            digest,
            mount: Mount::Roof,
        },
        settings: Settings {
            size: [40., (40. * ratio).clamp(0.0001, 1e6)],
            layout,
            ..Default::default()
        },
    });
    Ok(())
}
pub fn fit_content(project: &mut Project, index: usize, time: f32) -> Result<()> {
    ensure!(!project.locked(index), "Layer is locked");
    ensure!(
        project.meta(index).model_attachment.is_some(),
        "Layer is not attached to a model"
    );
    let layout = text::Styled::default().measure(project, index, time)?;
    let ratio = layout.rect().height() as f64 / layout.rect().width() as f64;
    let attachment = project.meta_mut(index).model_attachment.as_mut().unwrap();
    attachment.settings.size[1] = (attachment.settings.size[0] * ratio).clamp(0.0001, 1e6);
    attachment.settings.layout = Some(layout);
    Ok(())
}
pub fn detach(
    project: &mut Project,
    index: usize,
    time: f32,
    view: &crate::geo::View,
) -> Result<()> {
    ensure!(!project.locked(index), "Layer is locked");
    let value = evaluate(project, index, time, view)?
        .context("A visible parent and child are required to freeze")?;
    if matches!(project.layers.get(index),Some(Layer::Region(r)) if r.surface.is_some()) {
        project
            .meta_mut(index)
            .model_attachment
            .as_mut()
            .unwrap()
            .source = Source::FrozenRegion {
            anchor: value.anchor,
            plane: value.plane.to_cols_array(),
        };
        return Ok(());
    }
    let right = value.plane.x_axis.truncate();
    let up = value.plane.y_axis.truncate();
    let normal = right.normalize().cross(up.normalize()).normalize();
    let frame = DMat4::from_cols(
        right.normalize().extend(0.),
        up.normalize().extend(0.),
        normal.extend(0.),
        value.plane.w_axis,
    );
    let attachment = project.meta_mut(index).model_attachment.as_mut().unwrap();
    attachment.source = Source::Frozen {
        anchor: value.anchor,
        frame: frame.to_cols_array(),
    };
    attachment.settings.orientation = Orientation::Fixed;
    attachment.settings.size = [right.length(), up.length()];
    attachment.settings.offset = [0.; 3];
    attachment.settings.rotation = 0.;
    attachment.settings.rotation_keys = Default::default();
    Ok(())
}
#[path = "model_attachment_controls.rs"]
mod controls;
#[path = "model_attachment_region.rs"]
pub(crate) mod region;
pub(crate) use controls::{SurfacePick, inspector, pick_surface};
#[path = "model_attachment_content.rs"]
mod content;
#[path = "model_attachment_text.rs"]
mod text;
pub(crate) use content::ContentCache;
#[cfg(test)]
#[path = "model_attachment_tests.rs"]
pub(crate) mod tests;
