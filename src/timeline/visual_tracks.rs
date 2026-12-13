//! Visual rows determine stacking without changing project layer indices.
use super::span;
use crate::project::Project;
use std::collections::{BTreeMap, HashMap};

#[derive(Clone, Debug)]
pub(super) struct Track {
    pub number: usize,
    pub clips: Vec<usize>,
}

#[derive(Clone, Debug)]
pub(super) struct Layout {
    pub tracks: Vec<Track>,
    pub row_for_clip: Vec<usize>,
}

impl Layout {
    pub fn new(project: &Project) -> Self {
        let spans: Vec<_> = project
            .layers
            .iter()
            .map(|layer| {
                let (start, end) = span(layer, project.duration);
                (start, end.max(start + 0.001))
            })
            .collect();
        let mut by_time: Vec<_> = (0..project.layers.len()).collect();
        by_time.sort_by(|&a, &b| spans[a].0.total_cmp(&spans[b].0).then_with(|| a.cmp(&b)));

        let mut lanes: BTreeMap<usize, Vec<usize>> = project
            .visual_tracks
            .iter()
            .map(|&number| (number, Vec::new()))
            .collect();
        let mut auto = Vec::new();
        for index in by_time {
            let preference = project.meta.get(index).and_then(|meta| meta.timeline_track);
            if let Some(number) = preference {
                let clips = lanes.entry(number).or_default();
                if fits(clips, &spans, spans[index]) {
                    insert(clips, &spans, index);
                    continue;
                }
            }
            auto.push(index);
        }
        for index in auto {
            let number = (0..)
                .find(|number| {
                    lanes
                        .get(number)
                        .is_none_or(|clips| fits(clips, &spans, spans[index]))
                })
                .expect("a free track beyond the occupied tracks");
            insert(lanes.entry(number).or_default(), &spans, index);
        }

        let ranks: HashMap<_, _> = project
            .visual_track_order
            .iter()
            .copied()
            .enumerate()
            .map(|(row, number)| (number, row))
            .collect();
        let mut ordered: Vec<_> = lanes.into_iter().collect();
        ordered
            .sort_by_key(|(number, _)| (ranks.get(number).copied().unwrap_or(usize::MAX), *number));

        let mut row_for_clip = vec![0; spans.len()];
        let tracks = ordered
            .into_iter()
            .enumerate()
            .map(|(row, (number, clips))| {
                for &clip in &clips {
                    row_for_clip[clip] = row;
                }
                Track { number, clips }
            })
            .collect();
        Self {
            tracks,
            row_for_clip,
        }
    }

    /// Keep the current rows, including rows a clip is about to leave empty.
    pub fn remember(&self, project: &mut Project) {
        for track in &self.tracks {
            if !project.visual_tracks.contains(&track.number) {
                project.visual_tracks.push(track.number);
            }
            for &i in &track.clips {
                project.meta[i].timeline_track = Some(track.number);
            }
        }
    }

    pub fn new_track(&self) -> usize {
        self.tracks
            .iter()
            .map(|track| track.number)
            .max()
            .and_then(|number| number.checked_add(1))
            .unwrap_or_else(|| {
                (0..)
                    .find(|number| self.tracks.iter().all(|track| track.number != *number))
                    .expect("an unused track number")
            })
    }

    pub fn reorder(project: &mut Project, from: usize, to: usize) {
        let layout = Self::new(project);
        let mut order: Vec<_> = layout
            .tracks
            .iter()
            .map(|track| track.number)
            .collect();
        if let Some(index) = order.iter().position(|number| *number == from)
            && let Some(target) = order.iter().position(|number| *number == to)
            && index != target
        {
            layout.remember(project);
            let track = order.remove(index);
            order.insert(target, track);
            project.visual_track_order = order;
        }
    }

    pub fn accepts(&self, row: usize, project: &Project, index: usize, range: (f32, f32)) -> bool {
        self.tracks.get(row).is_some_and(|track| {
            track.clips.iter().all(|&other| {
                other == index || !overlaps(span(&project.layers[other], project.duration), range)
            })
        })
    }
}

fn overlaps(a: (f32, f32), b: (f32, f32)) -> bool {
    a.0 < b.1 && b.0 < a.1
}

fn insert(clips: &mut Vec<usize>, spans: &[(f32, f32)], index: usize) {
    let at = clips.partition_point(|&other| spans[other].0 <= spans[index].0);
    clips.insert(at, index);
}

fn fits(clips: &[usize], spans: &[(f32, f32)], range: (f32, f32)) -> bool {
    let at = clips.partition_point(|&other| spans[other].0 < range.0);
    clips[..at]
        .last()
        .into_iter()
        .chain(clips.get(at))
        .all(|&other| !overlaps(spans[other], range))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{project::Layer, timeline::set_span};

    #[test]
    fn reordering_then_retiming_keeps_rows_and_empty_source_track() {
        let mut p = Project::default();
        p.layers.push(Layer::new_title("Title".into(), [0.5, 0.5], 0.));
        p.layers.push(Layer::new_overlay([0., 0.], String::new(), 1., "Photo".into(), 100.));
        p.ensure_ids();
        Layout::reorder(&mut p, 1, 0);
        assert_eq!(Layout::new(&p).row_for_clip, [1, 0]);
        set_span(&mut p.layers[1], 0., 1.);
        set_span(&mut p.layers[0], 2., 4.);
        assert_eq!(Layout::new(&p).row_for_clip, [1, 0]);
        p.meta[0].timeline_track = Some(1);
        let saved = serde_json::to_string(&p).unwrap();
        let reopened = Layout::new(&serde_json::from_str(&saved).unwrap());
        assert_eq!(reopened.row_for_clip, [0, 0]);
        assert_eq!(reopened.tracks.len(), 2);
        assert!(reopened.tracks[1].clips.is_empty());
    }

    #[test]
    fn reordering_tracks_preserves_layer_indices() {
        let mut p = Project {
            visual_tracks: vec![0, 1, 2],
            ..Default::default()
        };
        p.layers
            .push(Layer::new_title("Yangon".into(), [0.5, 0.5], 0.));
        p.meta_mut(0).timeline_track = Some(2);
        let original = p.layers.clone();
        Layout::reorder(&mut p, 2, 0);
        assert_eq!(p.visual_track_order, [2, 0, 1]);
        assert_eq!(Layout::new(&p).row_for_clip, [0]);
        assert_eq!(Layout::new(&p).new_track(), 3);
        assert_eq!(p.layers, original);
    }

    #[test]
    fn keeps_empty_tracks_and_restores_them_from_json() {
        let mut project = Project {
            visual_tracks: vec![0, 4],
            ..Default::default()
        };
        let layout = Layout::new(&project);
        assert_eq!(
            layout
                .tracks
                .iter()
                .map(|track| track.number)
                .collect::<Vec<_>>(),
            [0, 4]
        );
        assert!(layout.tracks.iter().all(|track| track.clips.is_empty()));
        assert_eq!(layout.new_track(), 5);

        project
            .layers
            .push(Layer::new_title("Yangon".into(), [0.5, 0.5], 0.));
        project.meta_mut(0).timeline_track = Some(4);
        let copy: Project =
            serde_json::from_str(&serde_json::to_string(&project).unwrap()).unwrap();
        let layout = Layout::new(&copy);
        assert_eq!(layout.row_for_clip, [1]);
        assert!(layout.tracks[0].clips.is_empty());
    }

    #[test]
    fn packs_adjacent_clips_without_changing_layer_order() {
        let mut p = Project::default();
        for (s, e) in [(4., 6.), (0., 4.), (2., 5.), (6., 8.)] {
            let mut layer = Layer::new_title("Clip".into(), [0.5, 0.5], 0.);
            set_span(&mut layer, s, e);
            p.layers.push(layer);
        }
        p.ensure_ids();
        assert_eq!(Layout::new(&p).row_for_clip, vec![0, 0, 1, 0]);
        p.meta_mut(0).timeline_track = Some(3);
        p.meta_mut(2).timeline_track = Some(3);
        let before = p.clone();
        let layout = Layout::new(&p);
        assert_eq!(layout.tracks[layout.row_for_clip[2]].number, 3);
        assert_ne!(layout.row_for_clip[0], layout.row_for_clip[2]);
        assert!(!layout.accepts(layout.row_for_clip[2], &p, 0, (4., 6.)));
        assert_eq!(p, before);
        let copy: Project = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
        assert_eq!(Layout::new(&copy).row_for_clip, layout.row_for_clip);
    }
}
