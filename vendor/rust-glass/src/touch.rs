//! Finger scrolling: tells a tap from a drag, locks a drag to one scroll area
//! and axis, and keeps the area moving after a flick. The
//! [`Context`](crate::Context) finds the areas.

use std::collections::VecDeque;

use crate::context::Id;
use crate::geometry::Vec2;

/// How far a finger moves, in points, before a press becomes a drag.
pub(crate) const SLOP: f32 = 8.0;
/// The speed of a flick is measured over this many seconds before the lift.
const WINDOW: f64 = 0.1;
/// Share of its speed a flick loses per second, as an exponent.
const FRICTION: f32 = 2.5;
/// A flick slower than this, in points per second, does not start.
const START: f32 = 80.0;
/// A fling slower than this stops.
const STOP: f32 = 20.0;
const MAX_SPEED: f32 = 8000.0;

/// An area moving on its own after a flick.
#[derive(Clone, Copy)]
pub(crate) struct Fling {
    pub area: Id,
    pub axis: usize,
    speed: f32,
}

impl Fling {
    /// Returns how far it moves in `dt` seconds, and slows down.
    pub fn step(&mut self, dt: f32) -> f32 {
        let d = self.speed * dt;
        self.speed *= (-dt * FRICTION).exp();
        d
    }

    pub fn moving(&self) -> bool {
        self.speed.abs() > STOP
    }
}

/// The state of the finger that is down, or of the fling it left behind.
#[derive(Default)]
pub(crate) struct Touch {
    /// The finger is down, and has not moved past [`SLOP`] yet.
    pub undecided: bool,
    /// The scroll area and axis (0 for x, 1 for y) the finger drags.
    pub pan: Option<(Id, usize)>,
    pub fling: Option<Fling>,
    /// Recent `(time, position)` samples along the drag axis.
    samples: VecDeque<(f64, f32)>,
}

impl Touch {
    pub fn reset(&mut self) {
        self.undecided = false;
        self.pan = None;
        self.fling = None;
        self.samples.clear();
    }

    pub fn sample(&mut self, time: f64, pos: f32) {
        self.samples.push_back((time, pos));
        while let Some(&(t, _)) = self.samples.front() {
            if time - t > WINDOW && self.samples.len() > 2 {
                self.samples.pop_front();
            } else {
                break;
            }
        }
    }

    /// Starts a fling from the velocity of the drag that just ended.
    pub fn lift(&mut self) {
        let Some((area, axis)) = self.pan.take() else { return };
        let (Some(&(t0, a)), Some(&(t1, b))) = (self.samples.front(), self.samples.back()) else {
            return;
        };
        let dt = (t1 - t0) as f32;
        if dt > 0.004 {
            let speed = ((b - a) / dt).clamp(-MAX_SPEED, MAX_SPEED);
            self.fling = (speed.abs() >= START).then_some(Fling { area, axis, speed });
        }
    }
}

/// The part of `v` along `axis`, 0 for x and 1 for y.
pub(crate) fn along(v: Vec2, axis: usize) -> f32 {
    if axis == 0 { v.x } else { v.y }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::vec2;

    #[test]
    fn along_selects_expected_axis() {
        let v = vec2(12.0, -34.0);
        assert_eq!(along(v, 0), 12.0);
        assert_eq!(along(v, 1), -34.0);
    }

    #[test]
    fn fast_drag_starts_fling_and_decays() {
        let mut t = Touch::default();
        let area = Id::new("list");
        t.pan = Some((area, 1));
        t.sample(1.00, 300.0);
        t.sample(1.02, 260.0);
        t.sample(1.04, 210.0);
        t.lift();
        let mut fling = t.fling.expect("expected a fling after fast drag");
        assert_eq!(fling.area, area);
        assert_eq!(fling.axis, 1);
        assert!(fling.moving());
        let first = fling.step(1.0 / 60.0);
        let second = fling.step(1.0 / 60.0);
        assert!(first < 0.0 && second.abs() < first.abs());
    }

    #[test]
    fn slow_drag_does_not_fling() {
        let mut t = Touch::default();
        t.pan = Some((Id::new("list"), 1));
        t.sample(1.00, 300.0);
        t.sample(1.08, 299.0);
        t.lift();
        assert!(t.fling.is_none());
    }
}
