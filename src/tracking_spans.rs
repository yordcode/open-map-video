//! Timeline intervals in which a tracked model can contribute child audio.
use super::{Binding, Track};
use crate::{
    project::{Layer, Project},
    video::VideoClip,
};

/// Intersect an attachment span with visible, explicitly linked footage clips.
/// An earlier owner wins an overlap, including any gap or rejected motion there.
pub(crate) fn visible_spans(project: &Project, binding: &Binding, span: [f32; 2]) -> Vec<[f32; 2]> {
    let Some(track) = project.tracking.get(&binding.track) else {
        return vec![];
    };
    let mut free = vec![span];
    let mut visible = vec![];
    for owner in std::iter::once(&binding.owner).chain(&binding.segments) {
        if free.is_empty() {
            break;
        }
        let Some(i) = project.meta.iter().position(|m| m.id == *owner) else {
            continue;
        };
        if project.hidden(i) || project.meta[i].model_attachment.is_some() {
            continue;
        }
        let Some(Layer::Overlay {
            media,
            start,
            end,
            aspect,
            ..
        }) = project.layers.get(i)
        else {
            continue;
        };
        let Some(video) = media.video.as_ref().filter(|v| v.asset_id == track.asset) else {
            continue;
        };
        let mut rest = Vec::new();
        for [lo, hi] in free {
            let from = lo.max(*start);
            let to = hi.min(*end);
            if from >= to {
                rest.push([lo, hi]);
                continue;
            }
            if lo < from {
                rest.push([lo, from]);
            }
            if to < hi {
                rest.push([to, hi]);
            }
            let estimated = video.estimates_match(track.analysis_fingerprint.as_ref());
            let coverage = Coverage {
                track,
                aspect: *aspect,
                min: binding.min_confidence,
                estimated,
            };
            coverage.append(video, *start, [from, to], &mut visible);
        }
        free = rest;
    }
    visible
}

struct Coverage<'a> {
    track: &'a Track,
    aspect: f32,
    min: f32,
    estimated: bool,
}
impl Coverage<'_> {
    fn append(
        &self,
        video: &VideoClip,
        start: f32,
        [from, to]: [f32; 2],
        visible: &mut Vec<[f32; 2]>,
    ) {
        let source_start = video.source_time(start, from);
        let source_end = video.source_time(start, to);
        let scene = |t: f32| (start + (t - video.trim) / video.speed).clamp(from, to);
        let confidence = |t: f32| {
            self.track
                .sample_with(t, self.estimated, self.aspect, false)
                .map(|s| s.confidence)
        };
        // After the source's final displayed sample, the decoder holds its last pose.
        if let hold = scene(source_end)
            && hold < to
            && confidence(source_end).is_some_and(|c| c >= self.min)
        {
            visible.push([hold, to]);
        }
        for &[a, b] in &self.track.intervals {
            let confidence = |t| {
                self.track
                    .sample_in_range(t, self.estimated, self.aspect, false, [a, b])
                    .map(|s| s.confidence)
            };
            let lo = a.max(source_start);
            let hi = b.min(source_end);
            if lo >= hi {
                continue;
            }
            if !self.estimated {
                let first = self.track.corrections.partition_point(|k| k.time < a);
                if self
                    .track
                    .corrections
                    .get(first)
                    .is_some_and(|k| k.time <= b)
                {
                    visible.push([scene(lo), scene(hi)]);
                }
                continue;
            }
            let mut knots = vec![lo, hi];
            for keys in [
                self.track.corrections.as_slice(),
                if self.estimated {
                    &self.track.samples
                } else {
                    &[]
                },
            ] {
                let i = keys.partition_point(|s| s.time <= lo);
                knots.extend(keys[i..].iter().take_while(|s| s.time < hi).map(|s| s.time));
            }
            knots.sort_unstable_by(f32::total_cmp);
            knots.dedup();
            for pair in knots.windows(2) {
                let (a, b) = (pair[0], pair[1]);
                let (Some(c), Some(d)) = (confidence(a), confidence(b)) else {
                    continue;
                };
                let crossing = || a + (b - a) * ((self.min - c) / (d - c)).clamp(0., 1.);
                let (first, last) = match (c >= self.min, d >= self.min) {
                    (false, false) => continue,
                    (true, true) => (a, b),
                    (false, true) => (crossing(), b),
                    (true, false) => (a, crossing()),
                };
                let range = [scene(first), scene(last)];
                if range[1] > range[0] {
                    visible.push(range);
                }
            }
        }
    }
}
