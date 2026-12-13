//! Optional clip timing; absent metadata retains each legacy renderer's timing.
use serde::{Deserialize, Serialize};
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct ClipTiming {
    pub fit: bool,
    pub entrance: f32,
    pub hold: f32,
    pub exit: f32,
    pub animate_out: bool,
}
impl Default for ClipTiming {
    fn default() -> Self {
        Self {
            fit: true,
            entrance: 0.9,
            hold: 2.0,
            exit: 0.4,
            animate_out: true,
        }
    }
}
pub struct Sample {
    pub intro: f32,
    pub alpha: f32,
    pub elapsed: f32,
}
impl ClipTiming {
    pub fn duration(&self, speed: f32) -> f32 {
        ((self.entrance + self.hold + if self.animate_out { self.exit } else { 0.0 }) * speed)
            .max(0.1)
    }
    pub fn normalize(&mut self) {
        let fix = |v: &mut f32, default: f32, max: f32| {
            *v = if v.is_finite() {
                v.clamp(0.0, max)
            } else {
                default
            }
        };
        fix(&mut self.entrance, 0.9, 30.0);
        fix(&mut self.hold, 2.0, 600.0);
        fix(&mut self.exit, 0.4, 30.0);
    }
    pub fn sample(&self, start: f32, end: f32, time: f32, speed: f32) -> Sample {
        let natural = self.duration(1.0);
        let elapsed = if self.fit {
            (time - start) / (end - start).max(0.001) * natural
        } else {
            (time - start) / speed.max(0.01)
        };
        let intro = if self.entrance <= 0.0 {
            1.0
        } else {
            (elapsed / self.entrance).clamp(0.0, 1.0)
        };
        let left = if self.fit {
            natural - elapsed
        } else {
            (end - time) / speed.max(0.01)
        };
        let alpha = if !self.animate_out || self.exit <= 0.0 {
            1.0
        } else {
            (left / self.exit).clamp(0.0, 1.0)
        };
        Sample {
            intro,
            alpha,
            elapsed: elapsed.max(0.0),
        }
    }
}
pub fn extend_clock(clock: Option<[f32; 2]>, old: [f32; 2], new: [f32; 2]) -> [f32; 2] {
    let original = clock.unwrap_or(old);
    [original[0].min(new[0]), original[1].max(new[1])]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fitted_clips_share_normalized_animation() {
        let timing = ClipTiming {
            entrance: 1.0,
            hold: 2.0,
            exit: 1.0,
            ..Default::default()
        };
        assert_eq!(timing.sample(0.0, 4.0, 0.5, 1.0).intro, 0.5);
        assert_eq!(timing.sample(0.0, 8.0, 1.0, 1.0).intro, 0.5);
        assert_eq!(timing.sample(0.0, 8.0, 7.0, 1.0).alpha, 0.5);
    }
    #[test]
    fn disabling_exit_holds_final_state_and_shortens_fit_duration() {
        let timing = ClipTiming {
            entrance: 1.0,
            hold: 2.0,
            exit: 1.0,
            animate_out: false,
            fit: false,
        };
        assert_eq!(timing.duration(2.0), 6.0);
        assert_eq!(timing.sample(0.0, 8.0, 7.9, 2.0).alpha, 1.0);
    }
    #[test]
    fn zero_duration_effects_are_finite() {
        let timing = ClipTiming {
            entrance: 0.0,
            hold: 0.0,
            exit: 0.0,
            ..Default::default()
        };
        let sample = timing.sample(1.0, 1.0, 1.0, 1.0);
        assert!(sample.intro.is_finite() && sample.alpha.is_finite() && sample.elapsed.is_finite());
    }
}
