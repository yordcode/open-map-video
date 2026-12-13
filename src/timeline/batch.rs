//! Timeline selection and group edits. Layer membership follows the persistent layer IDs.

use super::{Selection, rename_copy, set_span, span, split_audio, split_layer};
use crate::project::{AudioClip, Layer, LayerMeta, Project};
use crate::tracking::{LayerId, Track};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Item {
    Layer(LayerId),
    Audio(usize),
}

impl Item {
    fn from_selection(project: &Project, selection: Selection) -> Option<Self> {
        match selection {
            Selection::Layer(index) => project.meta.get(index).map(|meta| Self::Layer(meta.id)),
            Selection::Audio(index) if index < project.audio.len() => Some(Self::Audio(index)),
            _ => None,
        }
    }

    fn selection(self, project: &Project) -> Option<Selection> {
        match self {
            Self::Layer(id) => project
                .meta
                .iter()
                .position(|meta| meta.id == id)
                .map(Selection::Layer),
            Self::Audio(index) => (index < project.audio.len()).then_some(Selection::Audio(index)),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct Batch {
    items: HashSet<Item>,
    anchor: Option<Item>,
}

impl Batch {
    pub fn single(project: &Project, selection: Selection) -> Self {
        let anchor = Item::from_selection(project, selection);
        Self {
            items: anchor.into_iter().collect(),
            anchor,
        }
    }

    pub fn clear(&mut self) {
        self.items.clear();
        self.anchor = None;
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn contains(&self, project: &Project, selection: Selection) -> bool {
        Item::from_selection(project, selection).is_some_and(|item| self.items.contains(&item))
    }

    pub fn reconcile(&mut self, project: &Project, selection: &mut Selection) {
        if *selection != Selection::Batch {
            self.clear();
            return;
        }
        self.items.retain(|item| item.selection(project).is_some());
        if self.items.len() <= 1 {
            *selection = self
                .items
                .iter()
                .next()
                .and_then(|item| item.selection(project))
                .unwrap_or(Selection::None);
            self.clear();
        }
    }

    pub fn select_all(&mut self, project: &mut Project, selection: &mut Selection) {
        project.ensure_ids();
        self.items = project
            .meta
            .iter()
            .map(|m| Item::Layer(m.id))
            .chain((0..project.audio.len()).map(Item::Audio))
            .collect();
        self.anchor = Item::from_selection(project, *selection);
        *selection = Selection::Batch;
        self.reconcile(project, selection);
    }

    pub(super) fn select_box(
        &mut self,
        project: &mut Project,
        selection: &mut Selection,
        clips: Vec<Selection>,
        additive: bool,
    ) {
        project.ensure_ids();
        if !additive {
            self.clear();
        } else if *selection != Selection::Batch {
            *self = Self::single(project, *selection);
        }
        let clips = clips
            .into_iter()
            .filter_map(|clip| Item::from_selection(project, clip));
        self.items.extend(clips);
        *selection = Selection::Batch;
        self.reconcile(project, selection);
    }

    pub fn pick(
        &mut self,
        project: &mut Project,
        selection: &mut Selection,
        clicked: Selection,
        toggle: bool,
        range: bool,
    ) {
        if !toggle && !range {
            *selection = clicked;
            self.clear();
            return;
        }
        project.ensure_ids();
        let Some(item) = Item::from_selection(project, clicked) else {
            return;
        };
        if *selection != Selection::Batch {
            self.items = Item::from_selection(project, *selection)
                .into_iter()
                .collect();
            self.anchor = Item::from_selection(project, *selection);
        }
        let previous = self.anchor.and_then(|anchor| anchor.selection(project));
        if range && let (Some(Selection::Layer(from)), Selection::Layer(to)) = (previous, clicked) {
            self.items.extend(
                project.meta[from.min(to)..=from.max(to)]
                    .iter()
                    .map(|m| Item::Layer(m.id)),
            );
        } else if range
            && let (Some(Selection::Audio(from)), Selection::Audio(to)) = (previous, clicked)
        {
            let mut order: Vec<_> = (0..project.audio.len()).collect();
            order.sort_by(|&a, &b| {
                let (a, b) = (&project.audio[a], &project.audio[b]);
                a.track
                    .cmp(&b.track)
                    .then_with(|| a.start.total_cmp(&b.start))
            });
            let in_range = |index| order.iter().position(|&i| i == index).unwrap();
            let (a, b) = (in_range(from), in_range(to));
            self.items
                .extend(order[a.min(b)..=a.max(b)].iter().copied().map(Item::Audio));
        } else {
            if range || !self.items.remove(&item) {
                self.items.insert(item);
            }
            self.anchor = Some(item);
        }
        *selection = Selection::Batch;
        self.reconcile(project, selection);
    }

    fn layers(&self, project: &Project) -> Vec<usize> {
        project
            .meta
            .iter()
            .enumerate()
            .filter(|(_, m)| self.items.contains(&Item::Layer(m.id)))
            .map(|(i, _)| i)
            .collect()
    }

    fn audio(&self, project: &Project) -> Vec<usize> {
        (0..project.audio.len())
            .filter(|i| self.items.contains(&Item::Audio(*i)))
            .collect()
    }

    fn editable_layers(&self, project: &Project) -> Vec<usize> {
        self.layers(project)
            .into_iter()
            .filter(|&i| !project.locked(i))
            .collect()
    }

    /// Abort the transaction if a selected source still has followers outside the deletion.
    pub fn delete(&self, project: &mut Project) -> Result<(), ()> {
        let layers = self.editable_layers(project);
        let removed: HashSet<_> = layers.iter().copied().collect();
        if layers.iter().any(|&index| {
            crate::tracking::followers(project, project.meta[index].id)
                .into_iter()
                .any(|follower| !removed.contains(&follower))
        }) {
            return Err(());
        }
        for index in layers.into_iter().rev() {
            project.remove_layer(index);
        }
        for index in self.audio(project).into_iter().rev() {
            project.audio.remove(index);
        }
        project.compact_tracks();
        Ok(())
    }

    pub fn split(&mut self, project: &mut Project, time: f32) {
        for index in self.editable_layers(project).into_iter().rev() {
            if split_layer(project, index, time) {
                self.items.insert(Item::Layer(project.meta[index + 1].id));
            }
        }
        // Inserting next to an audio clip shifts indices. Rebuild audio selection from the old order.
        let selected_audio = self.audio(project);
        if selected_audio.is_empty() {
            return;
        }
        self.items.retain(|item| matches!(item, Item::Layer(_)));
        self.anchor = self.anchor.filter(|item| matches!(item, Item::Layer(_)));
        let original = std::mem::take(&mut project.audio);
        for (index, clip) in original.into_iter().enumerate() {
            let selected = selected_audio.binary_search(&index).is_ok();
            if selected {
                let next = project.audio.len();
                self.items.insert(Item::Audio(next));
                if let Some((a, b)) = split_audio(&clip, time) {
                    self.items.insert(Item::Audio(next + 1));
                    project.audio.extend([a, b]);
                    continue;
                }
            }
            project.audio.push(clip);
        }
    }

    pub fn movement(
        &self,
        project: &Project,
        lead: Selection,
        raw: f32,
        playhead: f32,
        scale: f32,
        snapping: bool,
    ) -> f32 {
        let start = match lead {
            Selection::Layer(i) => span(&project.layers[i], project.duration).0,
            Selection::Audio(i) => project.audio[i].start,
            _ => return raw,
        };
        let targets = [0., playhead, project.duration]
            .into_iter()
            .chain(project.stops.iter().map(|stop| stop.t))
            .chain(project.flags.iter().copied())
            .chain(
                project
                    .layers
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| !self.contains(project, Selection::Layer(*i)))
                    .flat_map(|(_, layer)| {
                        let (a, b) = span(layer, project.duration);
                        [a, b]
                    }),
            )
            .chain(
                project
                    .audio
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| !self.contains(project, Selection::Audio(*i)))
                    .flat_map(|(_, clip)| [clip.start, clip.end()]),
            )
            .collect::<Vec<_>>();
        super::snap(start + raw, &targets, scale, snapping) - start
    }

    pub fn move_from(&self, project: &mut Project, original: &Project, delta: f32) {
        let layers = self.editable_layers(original);
        let audio = self.audio(original);
        let times = layers
            .iter()
            .map(|&i| layer_bounds(&original.layers[i], original.duration))
            .chain(
                audio
                    .iter()
                    .map(|&i| (original.audio[i].start, original.audio[i].end())),
            );
        let Some(bounds) = bounds(times) else { return };
        let mut delta = clamp_delta(bounds, delta, original);
        // Stop the group at its nearest stationary neighbour on any selected row.
        if !layers.is_empty() {
            let moving: HashSet<_> = layers.iter().copied().collect();
            for track in super::visual_tracks::Layout::new(original).tracks {
                for pair in track.clips.windows(2) {
                    let (a, b) = (pair[0], pair[1]);
                    let gap = (span(&original.layers[b], original.duration).0
                        - span(&original.layers[a], original.duration).1).max(0.);
                    match (moving.contains(&a), moving.contains(&b)) {
                        (true, false) => delta = delta.min(gap),
                        (false, true) => delta = delta.max(-gap),
                        _ => {}
                    }
                }
            }
        }
        for index in layers {
            let (start, end) = span(&original.layers[index], original.duration);
            set_span(&mut project.layers[index], start + delta, end + delta);
            let mut meta = original.meta(index);
            meta.shift_time(delta);
            *project.meta_mut(index) = meta;
        }
        for index in audio {
            project.audio[index].start = original.audio[index].start + delta;
        }
    }

    pub fn copy(&self, project: &Project) -> Contents {
        let layers: Vec<_> = self
            .editable_layers(project)
            .into_iter()
            .map(|i| (project.layers[i].clone(), project.meta(i)))
            .collect();
        let owners: HashSet<_> = layers.iter().map(|(_, meta)| meta.id).collect();
        let track_ids: HashSet<_> = layers
            .iter()
            .filter_map(|(_, meta)| meta.attachment.as_ref())
            .filter(|binding| {
                std::iter::once(&binding.owner)
                    .chain(&binding.segments)
                    .any(|id| owners.contains(id))
            })
            .flat_map(crate::tracking::Binding::track_ids)
            .collect();
        let tracks = project
            .tracking
            .tracks
            .iter()
            .filter(|track| track_ids.contains(&track.id))
            .cloned()
            .collect();
        Contents {
            layers,
            tracks,
            audio: self
                .audio(project)
                .into_iter()
                .map(|i| project.audio[i].clone())
                .collect(),
        }
    }
}

fn layer_bounds(layer: &Layer, duration: f32) -> (f32, f32) {
    let (start, end) = span(layer, duration);
    (
        start,
        if matches!(layer, Layer::Marker { end: None, .. }) {
            start
        } else {
            end
        },
    )
}

fn bounds(mut spans: impl Iterator<Item = (f32, f32)>) -> Option<(f32, f32)> {
    let first = spans.next()?;
    Some(spans.fold(first, |(start, end), (a, b)| (start.min(a), end.max(b))))
}

fn clamp_delta((start, end): (f32, f32), delta: f32, project: &Project) -> f32 {
    let cap = crate::project::reach(project);
    // A clip can already extend beyond the visible end in an older project. Allow a move toward the timeline.
    let (min, max) = ((-start).min(0.), (cap - end).max(0.));
    delta.clamp(min, max)
}

#[derive(Clone, Debug, Default)]
pub(super) struct Contents {
    layers: Vec<(Layer, LayerMeta)>,
    audio: Vec<AudioClip>,
    tracks: Vec<Track>,
}

impl Contents {
    pub fn audio_clip(project: &Project, index: usize) -> Self {
        Self {
            audio: project.audio.get(index).cloned().into_iter().collect(),
            ..Default::default()
        }
    }

    pub fn is_empty(&self) -> bool {
        self.layers.is_empty() && self.audio.is_empty()
    }

    pub fn paste(
        &self,
        project: &mut Project,
        at: Option<f32>,
        batch: &mut Batch,
        selection: &mut Selection,
    ) {
        let duration = project.duration;
        let spans = self
            .layers
            .iter()
            .map(|(layer, _)| layer_bounds(layer, duration))
            .chain(self.audio.iter().map(|clip| (clip.start, clip.end())));
        let Some(times) = bounds(spans) else {
            return;
        };
        let delta = clamp_delta(times, at.map_or(0.5, |at| at - times.0), project);
        let first_layer = project.layers.len();
        let first_audio = project.audio.len();
        batch.clear();
        project.ensure_ids();

        // Assign every copied layer its new ID before remapping links between the copies.
        for (layer, meta) in &self.layers {
            let (mut layer, mut meta) = (layer.clone(), meta.clone());
            let (start, end) = span(&layer, duration);
            set_span(&mut layer, start + delta, end + delta);
            if at.is_none() {
                rename_copy(&mut layer);
                meta.hidden = false;
            }
            meta.shift_time(delta);
            meta.id = LayerId::default();
            meta.timeline_track = None;
            project.layers.push(layer);
            project.meta.push(meta);
        }
        project.ensure_ids();
        let new_ids: HashMap<_, _> = self
            .layers
            .iter()
            .zip(&project.meta[first_layer..])
            .map(|((_, old), new)| (old.id, new.id))
            .collect();
        let redirect = |id: &mut LayerId| {
            if let Some(&copy) = new_ids.get(id) {
                *id = copy;
            }
        };
        let mut new_tracks = HashMap::new();
        for track in &self.tracks {
            if project.tracking.get(&track.id) != Some(track)
                && let Ok(id) = project.tracking.insert(track.clone())
            {
                new_tracks.insert(track.id.clone(), id);
            }
        }
        for meta in &mut project.meta[first_layer..] {
            batch.items.insert(Item::Layer(meta.id));
            if let Some(binding) = &mut meta.attachment {
                redirect(&mut binding.owner);
                binding.segments.iter_mut().for_each(&redirect);
                if let Some(track) = new_tracks.get(&binding.track) {
                    binding.track = track.clone();
                }
                if let Some(shared) = &mut binding.shared_anchor
                    && let Some(track) = new_tracks.get(&shared.track)
                {
                    shared.track = track.clone();
                }
            }
            if let Some(attachment) = &mut meta.model_attachment
                && let crate::model_attachment::Source::Model {
                    parent, segments, ..
                } = &mut attachment.source
            {
                redirect(parent);
                segments.iter_mut().for_each(&redirect);
            }
        }
        project.validate_attachments();

        for clip in &self.audio {
            let mut clip = clip.clone();
            clip.start += delta;
            if project.audio.iter().any(|other| {
                other.track == clip.track && clip.start < other.end() && clip.end() > other.start
            }) {
                clip.track = project.free_track(clip.start, clip.end());
            }
            project.audio.push(clip);
        }
        batch
            .items
            .extend((first_audio..project.audio.len()).map(Item::Audio));
        *selection = Selection::Batch;
        batch.reconcile(project, selection);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeline::{History, TimelineView};

    fn audio(start: f32) -> AudioClip {
        serde_json::from_value(serde_json::json!({
            "path": "a.wav", "start": start, "volume": 0.75, "length": 6.0,
            "speed": 2.0, "trim": 1.0, "used": 4.0
        }))
        .unwrap()
    }

    fn title(label: &str, start: f32, end: f32) -> Layer {
        let mut layer = Layer::new_title(label.into(), [0.5, 0.5], start);
        set_span(&mut layer, start, end);
        layer
    }

    #[test]
    fn accessibility_action_selects_a_timeline_layer_by_its_full_name() {
        use egui::accesskit::{Action, ActionRequest, Role, Toggled, TreeId};

        let mut project = Project {
            layers: vec![title("Yangon", 0., 5.), title("เส้นทางเชียงใหม่", 1., 4.)],
            ..Default::default()
        };
        project.ensure_ids();
        let original = project.clone();
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut selection = Selection::None;
        let mut view = TimelineView::default();
        let mut history = History::default();
        let mut time = 0.;
        let mut render = |events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    super::super::show(
                        ui,
                        &mut project,
                        &mut time,
                        &mut selection,
                        &mut view,
                        &mut history,
                        crate::app::START,
                        &Default::default(),
                        &Default::default(),
                        &[],
                    );
                },
            );
            output.textures_delta.clear();
            output.platform_output.accesskit_update.unwrap()
        };
        let tree = render(vec![]);
        let (id, row) = tree
            .nodes
            .iter()
            .find(|(_, node)| node.label() == Some("เส้นทางเชียงใหม่") && node.role() == Role::Button)
            .expect("named timeline layer button");
        assert!(row.supports_action(Action::Click));
        assert_eq!(row.toggled(), Some(Toggled::False));
        let updated = render(vec![egui::Event::AccessKitActionRequest(ActionRequest {
            action: Action::Click,
            target_tree: TreeId::ROOT,
            target_node: *id,
            data: None,
        })]);
        let (_, row) = updated.nodes.iter().find(|(node, _)| node == id).unwrap();
        assert_eq!(row.toggled(), Some(Toggled::True));
        assert_eq!(selection, Selection::Layer(1));
        assert_eq!(project, original);
        assert!(history.past.is_empty());
    }

    #[test]
    fn range_selection_tracks_reordered_layers() {
        let mut project = Project {
            layers: vec![title("A", 1., 3.), title("B", 1., 3.), title("C", 1., 3.)],
            audio: vec![audio(0.5)],
            ..Default::default()
        };
        let mut batch = Batch::default();
        let mut selection = Selection::Layer(0);
        batch.pick(
            &mut project,
            &mut selection,
            Selection::Layer(2),
            false,
            true,
        );
        assert_eq!(batch.len(), 3);
        batch.pick(
            &mut project,
            &mut selection,
            Selection::Layer(1),
            true,
            false,
        );
        assert_eq!(batch.len(), 2);
        assert_eq!(selection, Selection::Batch);
        project.swap_layers(1, 2);
        assert!(batch.contains(&project, Selection::Layer(1)));
        assert!(!batch.contains(&project, Selection::Layer(2)));
    }

    #[test]
    fn movement_and_split_keep_source_clock_key_times_and_protected_layers() {
        let mut project = Project {
            duration: 8.,
            auto_duration: false,
            layers: vec![title("Move", 1., 4.), title("Lock", 1.5, 7.)],
            audio: vec![audio(2.), audio(6.)],
            ..Default::default()
        };
        project.ensure_ids();
        project.meta_mut(0).animation_span = Some([0.5, 4.5]);
        project.meta_mut(1).locked = true;
        let mut selection = Selection::Layer(0);
        let mut batch = Batch::default();
        batch.pick(
            &mut project,
            &mut selection,
            Selection::Layer(1),
            true,
            false,
        );
        batch.pick(
            &mut project,
            &mut selection,
            Selection::Audio(0),
            true,
            false,
        );
        let original = project.clone();
        batch.move_from(&mut project, &original, 5.);
        assert_eq!(span(&project.layers[0], 8.), (5., 8.));
        assert_eq!(span(&project.layers[1], 8.), (1.5, 7.));
        assert_eq!(project.meta(0).animation_span, Some([4.5, 8.5]));
        assert_eq!(project.audio[0].start, 6.);
        assert_eq!(
            project.audio[0].source_time(7.),
            original.audio[0].source_time(3.)
        );
        batch.split(&mut project, 7.);
        assert_eq!(project.layers.len(), 3);
        assert_eq!(project.audio.len(), 3);
        assert!(batch.contains(&project, Selection::Layer(1)));
        assert!(batch.contains(&project, Selection::Audio(0)));
        assert!(batch.contains(&project, Selection::Audio(1)));
        assert!(!batch.contains(&project, Selection::Audio(2)));
        assert_eq!(project.audio[1].trim, 3.);
        let lock = project.meta(2).id;
        batch.delete(&mut project).unwrap();
        assert_eq!(project.meta[0].id, lock);
        assert_eq!(project.audio.len(), 1);
    }

    #[test]
    fn grouped_sources_remap_followers_and_copy_the_track_into_another_project() {
        use crate::tracking::{Binding, Sample};
        let mut owner = Layer::new_overlay([0., 0.], String::new(), 1., "Footage".into(), 10.);
        if let Layer::Overlay { media, .. } = &mut owner {
            media.video = Some(crate::video::VideoClip {
                path: "clip.mp4".into(),
                duration: 8.,
                ..Default::default()
            });
        }
        set_span(&mut owner, 1., 7.);
        let mut project = Project {
            duration: 12.,
            layers: vec![owner, title("Follower", 2., 6.)],
            audio: vec![audio(1.)],
            ..Default::default()
        };
        project.ensure_ids();
        let owner = project.meta(0).id;
        let Layer::Overlay { media, .. } = &project.layers[0] else {
            panic!()
        };
        let track = project
            .tracking
            .insert(Track {
                asset: media.video.as_ref().unwrap().asset_id.clone(),
                corrections: vec![Sample {
                    time: 1.,
                    ..Default::default()
                }],
                ..Default::default()
            })
            .unwrap();
        let shared = project
            .tracking
            .insert(Track {
                id: Default::default(),
                name: "Shared camera".into(),
                ..project.tracking.get(&track).unwrap().clone()
            })
            .unwrap();
        project.meta_mut(1).attachment = Some(Binding {
            owner,
            track: track.clone(),
            shared_anchor: Some(crate::tracking::SharedAnchor {
                anchor_keys: vec![],
                track: shared.clone(),
                offset: [0.1, -0.2],
            }),
            ..Default::default()
        });
        let mut batch = Batch::default();
        let mut selection = Selection::Layer(0);
        batch.pick(
            &mut project,
            &mut selection,
            Selection::Audio(0),
            true,
            false,
        );
        let before = project.clone();
        assert!(batch.delete(&mut project).is_err());
        assert_eq!(project, before);

        batch.select_all(&mut project, &mut selection);
        let contents = batch.copy(&project);
        contents.paste(&mut project, None, &mut batch, &mut selection);
        let copied = project.meta(3).attachment.unwrap();
        assert_eq!(copied.owner, project.meta(2).id);
        assert_ne!(copied.owner, owner);
        assert_eq!(copied.track, track);
        assert_eq!(copied.shared_anchor.as_ref().unwrap().track, shared);
        assert_eq!(crate::tracking::followers(&project, owner), vec![1]);
        assert_eq!(crate::tracking::followers(&project, copied.owner), vec![3]);
        assert_eq!(project.meta(1), before.meta(1));
        assert_ne!(project.audio[0].track, project.audio[1].track);

        let mut other = Project {
            duration: 12.,
            ..Default::default()
        };
        contents.paste(&mut other, Some(4.), &mut batch, &mut selection);
        let binding = other.meta(1).attachment.unwrap();
        assert_eq!(binding.owner, other.meta(0).id);
        assert_eq!(
            other.tracking.get(&binding.track),
            project.tracking.get(&track)
        );
        let shared_copy = binding.shared_anchor.unwrap();
        assert_eq!(shared_copy.offset, [0.1, -0.2]);
        assert_eq!(
            other.tracking.get(&shared_copy.track),
            project.tracking.get(&shared)
        );
        assert_eq!(span(&other.layers[0], 12.), (4., 10.));
        assert_eq!(span(&other.layers[1], 12.), (5., 9.));
        batch.delete(&mut other).unwrap();
        assert!(other.layers.is_empty() && other.audio.is_empty());
    }

    #[test]
    fn moving_a_group_stops_before_a_neighbour_without_switching_tracks() {
        let mut p = Project {
            layers: vec![title("A", 0., 2.), title("B", 0., 2.), title("Next", 3., 5.)],
            ..Default::default()
        };
        p.ensure_ids();
        crate::timeline::remember_tracks(&mut p);
        let original = p.clone();
        let mut batch = Batch::default();
        let mut selection = Selection::None;
        batch.select_box(&mut p, &mut selection, vec![Selection::Layer(0), Selection::Layer(1)], false);
        batch.move_from(&mut p, &original, 2.);
        assert_eq!(span(&p.layers[0], p.duration), (1., 3.));
        assert_eq!(span(&p.layers[1], p.duration), (1., 3.));
        assert_eq!(crate::timeline::visual_tracks::Layout::new(&p).row_for_clip, [0, 1, 0]);
    }

    #[test]
    fn a_box_selection_moves_layers_and_audio_with_one_undo() {
        let mut project = Project {
            duration: 12.,
            auto_duration: false,
            layers: vec![title("Drag", 1., 4.), title("Alongside", 2., 4.)],
            audio: vec![audio(2.), audio(8.)],
            ..Default::default()
        };
        let ctx = egui::Context::default();
        let mut selection = Selection::None;
        let mut view = TimelineView {
            snap: false,
            ..Default::default()
        };
        let mut history = History::default();
        let mut time = 0.;
        project.ensure_ids();
        let before = project.clone();
        let color = super::super::clip_paint(super::super::layer_color(&project.layers[0]), false, ctx.global_style().visuals.panel_fill).0;
        let mut send = |modifiers, events| {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1250., 470.),
                    )),
                    events: std::iter::once(egui::Event::ModifiersChanged(modifiers))
                        .chain(events)
                        .collect(),
                    ..Default::default()
                },
                |ui| {
                    if ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
                        assert!(view.cancel_marquee(&ctx));
                    }
                    super::super::show(
                        ui,
                        &mut project,
                        &mut time,
                        &mut selection,
                        &mut view,
                        &mut history,
                        crate::app::START,
                        &Default::default(),
                        &Default::default(),
                        &[],
                    );
                },
            );
            out.textures_delta.clear();
            out
        };
        let none = egui::Modifiers::NONE;
        let shift = egui::Modifiers::SHIFT;
        let paint = send(none, vec![]);
        let clip = paint
            .shapes
            .iter()
            .find_map(|clipped| match &clipped.shape {
                egui::Shape::Rect(shape) if shape.fill == color => Some(shape.rect),
                _ => None,
            })
            .expect("layer clip");
        let from = clip.center();
        let to = from + egui::vec2(90., 0.);
        let button = |pos, pressed, modifiers| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers,
        };
        let start = clip.left_top() - egui::vec2(15., 1.);
        let end = clip.right_bottom() + egui::vec2(0., 65.);
        send(shift, vec![egui::Event::PointerMoved(start)]);
        send(shift, vec![button(start, true, shift)]);
        send(shift, vec![egui::Event::PointerMoved(end)]);
        send(shift, vec![button(end, false, shift)]);
        send(none, vec![egui::Event::PointerMoved(from)]);
        send(none, vec![button(from, true, none)]);
        send(none, vec![egui::Event::PointerMoved(to)]);
        send(none, vec![button(to, false, none)]);
        let additive = egui::Modifiers::COMMAND | shift;
        let start = clip.left_top() + egui::vec2(7.0 * 90.0 - 15., 80.);
        let end = start + egui::vec2(45., 15.);
        send(additive, vec![egui::Event::PointerMoved(start)]);
        send(additive, vec![button(start, true, additive)]);
        send(additive, vec![egui::Event::PointerMoved(end)]);
        send(additive, vec![button(end, false, additive)]);
        let start = clip.left_top() - egui::vec2(15., 1.);
        let end = clip.right_bottom() + egui::vec2(0., 65.);
        send(shift, vec![egui::Event::PointerMoved(start)]);
        send(shift, vec![button(start, true, shift)]);
        send(shift, vec![egui::Event::PointerMoved(end)]);
        send(
            shift,
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: shift,
            }],
        );
        send(
            shift,
            vec![egui::Event::PointerMoved(end + egui::vec2(10., 0.))],
        );
        send(shift, vec![button(end, false, shift)]);
        assert_eq!(selection, Selection::Batch);
        assert_eq!(view.batch.len(), 4);
        assert_eq!(span(&project.layers[0], 12.), (2., 5.));
        assert_eq!(span(&project.layers[1], 12.), (3., 5.));
        assert_eq!(project.audio[0].start, 3.);
        assert_eq!(project.audio[1].start, 8.);
        assert_eq!(time, 0.);
        assert_eq!(history.past, vec![before]);
    }

    #[test]
    fn a_plain_drag_on_empty_rows_box_selects_clips() {
        let mut project = Project {
            duration: 12.,
            auto_duration: false,
            layers: vec![title("One", 1., 4.), title("Two", 2., 4.)],
            ..Default::default()
        };
        let ctx = egui::Context::default();
        let mut selection = Selection::None;
        let mut view = TimelineView {
            snap: false,
            ..Default::default()
        };
        let mut history = History::default();
        let mut time = 0.;
        project.ensure_ids();
        let color = super::super::clip_paint(super::super::layer_color(&project.layers[0]), false, ctx.global_style().visuals.panel_fill).0;
        let mut send = |events: Vec<egui::Event>| {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1250., 470.),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    super::super::show(
                        ui,
                        &mut project,
                        &mut time,
                        &mut selection,
                        &mut view,
                        &mut history,
                        crate::app::START,
                        &Default::default(),
                        &Default::default(),
                        &[],
                    );
                },
            );
            out.textures_delta.clear();
            out
        };
        let paint = send(vec![]);
        let clips: Vec<_> = paint
            .shapes
            .iter()
            .filter_map(|c| match &c.shape {
                egui::Shape::Rect(shape) if shape.fill == color => Some(shape.rect),
                _ => None,
            })
            .collect();
        let top = clips.iter().map(|r| r.top()).fold(f32::MAX, f32::min);
        let bottom = clips.iter().map(|r| r.bottom()).fold(f32::MIN, f32::max);
        let left = clips.iter().map(|r| r.left()).fold(f32::MAX, f32::min);
        let none = egui::Modifiers::NONE;
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: none,
        };
        let start = egui::pos2(left - 15., top - 1.);
        let end = egui::pos2(left + 400., bottom + 1.);
        send(vec![egui::Event::PointerMoved(start)]);
        send(vec![button(start, true)]);
        send(vec![egui::Event::PointerMoved(end)]);
        send(vec![button(end, false)]);
        assert_eq!(selection, Selection::Batch);
        assert_eq!(view.batch.len(), 2);
        assert_eq!(time, 0., "a box selection does not scrub");
    }

    #[test]
    fn a_dragged_clip_follows_the_pointer_with_guides() {
        let mut project = Project {
            duration: 12.,
            auto_duration: false,
            layers: vec![title("One", 1., 4.), title("Two", 6., 9.)],
            ..Default::default()
        };
        let ctx = egui::Context::default();
        let mut selection = Selection::None;
        let mut view = TimelineView {
            snap: false,
            ..Default::default()
        };
        let mut history = History::default();
        let mut time = 0.;
        project.ensure_ids();
        let color = super::super::layer_color(&project.layers[0]);
        let mut send = |events: Vec<egui::Event>| {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1250., 470.),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    super::super::show(
                        ui,
                        &mut project,
                        &mut time,
                        &mut selection,
                        &mut view,
                        &mut history,
                        crate::app::START,
                        &Default::default(),
                        &Default::default(),
                        &[],
                    );
                },
            );
            out.textures_delta.clear();
            out
        };
        let paint = send(vec![]);
        let clip = paint
            .shapes
            .iter()
            .find_map(|c| match &c.shape {
                egui::Shape::Rect(shape) if shape.fill == super::super::clip_paint(color, false, ctx.global_style().visuals.panel_fill).0 => {
                    Some(shape.rect)
                }
                _ => None,
            })
            .expect("clip");
        let none = egui::Modifiers::NONE;
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: none,
        };
        let from = clip.center();
        let to = from + egui::vec2(90., 13.);
        send(vec![egui::Event::PointerMoved(from)]);
        send(vec![button(from, true)]);
        send(vec![egui::Event::PointerMoved(from + egui::vec2(10., 0.))]);
        let paint = send(vec![egui::Event::PointerMoved(to)]);
        let rects: Vec<_> = paint
            .shapes
            .iter()
            .filter_map(|c| match &c.shape {
                egui::Shape::Rect(shape) => Some((shape.fill, shape.rect)),
                _ => None,
            })
            .collect();
        let floating = rects
            .iter()
            .find(|(fill, r)| {
                *fill == super::super::clip_paint(color, true, ctx.global_style().visuals.panel_fill).0 && (r.center().y - to.y).abs() < 1.5
            })
            .unwrap_or_else(|| panic!("clip floats at the pointer: {rects:?}"))
            .1;
        let lines: Vec<[egui::Pos2; 2]> = paint
            .shapes
            .iter()
            .filter_map(|c| match &c.shape {
                egui::Shape::LineSegment { points, .. } => Some(*points),
                _ => None,
            })
            .collect();
        assert!(
            lines.iter().any(|[a, b]| (a.x - floating.left()).abs() < 1.
                && (b.x - a.x).abs() < 0.1
                && (b.y - a.y).abs() > clip.height() * 2.),
            "vertical guide at the clip start: {lines:?}"
        );
        assert!(
            lines
                .iter()
                .any(|[a, b]| (a.y - b.y).abs() < 0.1 && (b.x - a.x).abs() > 300.),
            "horizontal guide on the target row: {lines:?}"
        );
        send(vec![button(to, false)]);
        let (s, _) = span(&project.layers[0], 12.);
        assert!((s - 2.).abs() < 0.05, "moved one second: {s}");
    }

    #[test]
    fn group_and_audio_drags_show_guides() {
        let mut project = Project {
            duration: 12.,
            auto_duration: false,
            layers: vec![title("One", 1., 4.), title("Two", 1., 4.)],
            audio: vec![audio(2.)],
            ..Default::default()
        };
        let ctx = egui::Context::default();
        let mut selection = Selection::None;
        let mut view = TimelineView {
            snap: false,
            ..Default::default()
        };
        let mut history = History::default();
        let mut time = 0.;
        project.ensure_ids();
        let layer = super::super::clip_paint(super::super::layer_color(&project.layers[0]), false, ctx.global_style().visuals.panel_fill).0;
        let sound = super::super::clip_paint(super::super::AUDIO_COLOR, false, ctx.global_style().visuals.panel_fill).0;
        let mut send = |modifiers: egui::Modifiers, events: Vec<egui::Event>| {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1250., 470.),
                    )),
                    events: std::iter::once(egui::Event::ModifiersChanged(modifiers))
                        .chain(events)
                        .collect(),
                    ..Default::default()
                },
                |ui| {
                    super::super::show(
                        ui,
                        &mut project,
                        &mut time,
                        &mut selection,
                        &mut view,
                        &mut history,
                        crate::app::START,
                        &Default::default(),
                        &Default::default(),
                        &[],
                    );
                },
            );
            out.textures_delta.clear();
            out
        };
        let none = egui::Modifiers::NONE;
        let button = |pos, pressed, modifiers| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers,
        };
        let paint = send(none, vec![]);
        let rects = |fill| {
            paint
                .shapes
                .iter()
                .filter_map(|c| match &c.shape {
                    egui::Shape::Rect(shape) if shape.fill == fill => Some(shape.rect),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let layers = rects(layer);
        let sound_clip = rects(sound)[0];
        let accent = egui::Visuals::dark().hyperlink_color;
        let vertical_at = |paint: &egui::FullOutput, x: f32| {
            paint.shapes.iter().any(|c| matches!(&c.shape,
            egui::Shape::LineSegment { points: [a, b], stroke } if (stroke.color == accent || stroke.color == egui::Visuals::light().hyperlink_color) && (a.x - x).abs() < 1. && (b.x - a.x).abs() < 0.1 && (b.y - a.y).abs() > 60.))
        };
        let horizontal = |paint: &egui::FullOutput| {
            paint.shapes.iter().any(|c| matches!(&c.shape,
            egui::Shape::LineSegment { points: [a, b], stroke } if (stroke.color == accent || stroke.color == egui::Visuals::light().hyperlink_color) && (a.y - b.y).abs() < 0.1 && (b.x - a.x).abs() > 300.))
        };

        // audio clip alone
        let from = sound_clip.center();
        let to = from + egui::vec2(90., 0.);
        send(none, vec![egui::Event::PointerMoved(from)]);
        send(none, vec![button(from, true, none)]);
        send(
            none,
            vec![egui::Event::PointerMoved(from + egui::vec2(10., 0.))],
        );
        let paint_audio = send(none, vec![egui::Event::PointerMoved(to)]);
        assert!(
            vertical_at(&paint_audio, sound_clip.left() + 90.),
            "audio start guide"
        );
        assert!(horizontal(&paint_audio), "audio row guide");
        send(none, vec![button(to, false, none)]);

        // both layer clips, picked with Command-click, dragged together
        let cmd = egui::Modifiers::COMMAND;
        for r in &layers {
            send(cmd, vec![egui::Event::PointerMoved(r.center())]);
            send(
                cmd,
                vec![
                    button(r.center(), true, cmd),
                    button(r.center(), false, cmd),
                ],
            );
        }
        let from = layers[0].center();
        let to = from + egui::vec2(90., 0.);
        send(none, vec![egui::Event::PointerMoved(from)]);
        send(none, vec![button(from, true, none)]);
        send(
            none,
            vec![egui::Event::PointerMoved(from + egui::vec2(10., 0.))],
        );
        let paint_group = send(none, vec![egui::Event::PointerMoved(to)]);
        assert!(
            vertical_at(&paint_group, layers[0].left() + 90.),
            "group start guide"
        );
        assert!(horizontal(&paint_group), "group row guide");
        send(none, vec![button(to, false, none)]);
        assert_eq!(
            view.batch.len(),
            3,
            "the audio clip stays selected and both layers join it"
        );
    }

    #[test]
    fn audio_rows_are_taller_with_fade_handles_and_a_volume_line() {
        let mut project = Project {
            duration: 12.,
            auto_duration: false,
            layers: vec![title("One", 1., 4.)],
            audio: vec![audio(2.)],
            ..Default::default()
        };
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut selection = Selection::None;
        let mut view = TimelineView {
            snap: false,
            ..Default::default()
        };
        let px_per_s = view.px_per_s;
        let mut history = History::default();
        let mut time = 0.;
        project.ensure_ids();
        let before = project.clone();
        let layer = super::super::clip_paint(super::super::layer_color(&project.layers[0]), false, ctx.global_style().visuals.panel_fill).0;
        let sound = super::super::clip_paint(super::super::AUDIO_COLOR, false, ctx.global_style().visuals.panel_fill).0;
        let mut send = |events: Vec<egui::Event>| {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1250., 600.),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    super::super::show(
                        ui,
                        &mut project,
                        &mut time,
                        &mut selection,
                        &mut view,
                        &mut history,
                        crate::app::START,
                        &Default::default(),
                        &Default::default(),
                        &[],
                    );
                },
            );
            out.textures_delta.clear();
            out
        };
        let paint = send(vec![]);
        let rect = |fill| {
            paint
                .shapes
                .iter()
                .find_map(|c| match &c.shape {
                    egui::Shape::Rect(shape) if shape.fill == fill => Some(shape.rect),
                    _ => None,
                })
                .unwrap()
        };
        let (layer_clip, sound_clip) = (rect(layer), rect(sound));
        assert!(
            sound_clip.height() > layer_clip.height() * 1.8,
            "audio rows are taller: {sound_clip:?} {layer_clip:?}"
        );
        let tree = paint.platform_output.accesskit_update.clone().unwrap();
        let at = |label: &str| {
            tree.nodes
                .iter()
                .find(|(_, n)| n.label() == Some(label))
                .and_then(|(_, n)| n.bounds())
                .map(|b| egui::pos2(((b.x0 + b.x1) / 2.) as f32, ((b.y0 + b.y1) / 2.) as f32))
                .unwrap_or_else(|| panic!("{label} handle"))
        };
        let (fade_in, fade_out, volume) = (at("Fade in"), at("Fade out"), at("Volume"));
        assert!(
            (volume.y - (sound_clip.bottom() - 0.375 * sound_clip.height())).abs() < 2.,
            "volume 75% sits below the middle"
        );
        let none = egui::Modifiers::NONE;
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: none,
        };
        let mut drag = |from: egui::Pos2, by: egui::Vec2| {
            send(vec![egui::Event::PointerMoved(from)]);
            send(vec![button(from, true)]);
            send(vec![egui::Event::PointerMoved(from + by * 0.5)]);
            send(vec![egui::Event::PointerMoved(from + by)]);
            send(vec![button(from + by, false)]);
        };
        drag(fade_in, egui::vec2(px_per_s * 0.5, 0.));
        drag(fade_out, egui::vec2(-px_per_s * 0.25, 0.));
        drag(volume, egui::vec2(0., -sound_clip.height() * 0.375));
        let c = &project.audio[0];
        assert!((c.fade_in - 0.5).abs() < 0.03, "fade in {}", c.fade_in);
        assert!((c.fade_out - 0.25).abs() < 0.03, "fade out {}", c.fade_out);
        assert!((c.volume - 1.5).abs() < 0.03, "volume {}", c.volume);
        assert_eq!((c.start, c.track), (2., 0), "the clip itself did not move");
        assert_eq!(history.past.len(), 3, "one undo step per drag");
        assert_eq!(history.past[0], before);
    }

    #[test]
    fn timeline_shortcuts_copy_cut_paste_and_undo_grouped_and_single_audio() {
        let mut project = Project {
            duration: 12.,
            layers: vec![title("Move", 1., 4.)],
            audio: vec![audio(2.)],
            ..Default::default()
        };
        let ctx = egui::Context::default();
        let mut selection = Selection::None;
        let mut view = TimelineView::default();
        let mut history = History::default();
        let mut time = 6.;
        let send = |key,
                    p: &mut Project,
                    s: &mut Selection,
                    t: &mut f32,
                    v: &mut TimelineView,
                    h: &mut History| {
            let modifiers = egui::Modifiers::COMMAND;
            let event = egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            };
            let release = egui::Event::Key {
                key,
                physical_key: None,
                pressed: false,
                repeat: false,
                modifiers,
            };
            ctx.run_ui(
                egui::RawInput {
                    events: vec![egui::Event::ModifiersChanged(modifiers), event, release],
                    ..Default::default()
                },
                |ui| {
                    let shortcuts = crate::shortcuts::Shortcuts::default();
                    let keys = ui.input_mut(|input| {
                        shortcuts.take(input, crate::shortcuts::Action::timeline)
                    });
                    super::super::show(
                        ui,
                        p,
                        t,
                        s,
                        v,
                        h,
                        crate::app::START,
                        &Default::default(),
                        &shortcuts,
                        &keys,
                    );
                },
            )
            .textures_delta
            .clear();
        };
        send(
            egui::Key::A,
            &mut project,
            &mut selection,
            &mut time,
            &mut view,
            &mut history,
        );
        assert_eq!(selection, Selection::Batch);
        assert_eq!(view.batch_len(), 2);
        assert!(history.past.is_empty());
        send(
            egui::Key::C,
            &mut project,
            &mut selection,
            &mut time,
            &mut view,
            &mut history,
        );
        send(
            egui::Key::V,
            &mut project,
            &mut selection,
            &mut time,
            &mut view,
            &mut history,
        );
        assert_eq!(span(&project.layers[1], 12.), (6., 9.));
        assert_eq!(project.audio[1].start, 7.);
        assert_eq!(history.past.len(), 1);
        send(
            egui::Key::Z,
            &mut project,
            &mut selection,
            &mut time,
            &mut view,
            &mut history,
        );
        assert_eq!(selection, Selection::None);
        assert_eq!((project.layers.len(), project.audio.len()), (1, 1));

        selection = Selection::Audio(0);
        time = 5.;
        for key in [egui::Key::C, egui::Key::V, egui::Key::D] {
            send(
                key,
                &mut project,
                &mut selection,
                &mut time,
                &mut view,
                &mut history,
            );
        }
        assert_eq!(project.layers.len(), 1);
        assert_eq!(project.audio.len(), 3);
        assert_eq!(project.audio[1].start, 5.);
        assert_eq!(project.audio[2].start, 5.5);
        assert_eq!(project.audio[2].speed, project.audio[0].speed);
        assert_ne!(project.audio[2].track, project.audio[1].track);
        assert_eq!(selection, Selection::Audio(2));
        assert_eq!(history.past.len(), 2);

        let before_cut = project.clone();
        send(
            egui::Key::X,
            &mut project,
            &mut selection,
            &mut time,
            &mut view,
            &mut history,
        );
        assert_eq!(selection, Selection::None);
        assert_eq!(project.audio.len(), 2);
        assert_eq!(history.past.last(), Some(&before_cut));
        time = 9.;
        send(
            egui::Key::V,
            &mut project,
            &mut selection,
            &mut time,
            &mut view,
            &mut history,
        );
        assert_eq!(selection, Selection::Audio(2));
        assert_eq!(project.audio[2].start, 9.);
        assert_eq!(project.audio[2].trim, before_cut.audio[2].trim);
        assert_eq!(project.audio[2].speed, before_cut.audio[2].speed);
        for _ in 0..2 {
            send(
                egui::Key::Z,
                &mut project,
                &mut selection,
                &mut time,
                &mut view,
                &mut history,
            );
        }
        assert_eq!(project, before_cut);

        time = 3.;
        for key in [egui::Key::A, egui::Key::X, egui::Key::V] {
            send(
                key,
                &mut project,
                &mut selection,
                &mut time,
                &mut view,
                &mut history,
            );
        }
        assert_eq!(selection, Selection::Batch);
        assert_eq!(project.layers.len(), 1);
        assert_eq!(span(&project.layers[0], 12.), (3., 6.));
        assert_eq!(
            project
                .audio
                .iter()
                .map(|clip| clip.start)
                .collect::<Vec<_>>(),
            [4., 7., 7.5]
        );
    }
}
