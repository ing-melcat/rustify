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
        self.speed.abs() >= STOP
    }
}

#[derive(Default)]
pub(crate) struct Touch {
    /// The finger is down and has not moved far enough to tell a tap from a drag.
    pub undecided: bool,
    /// The area and axis the finger scrolls.
    pub pan: Option<(Id, usize)>,
    pub fling: Option<Fling>,
    /// Recent finger positions along the axis, with their time.
    samples: VecDeque<(f64, f32)>,
}

impl Touch {
    /// A new press, or a cancelled one: nothing of the last gesture goes on.
    pub fn reset(&mut self) {
        self.undecided = false;
        self.pan = None;
        self.fling = None;
        self.samples.clear();
    }

    /// Records where the finger is along the scrolled axis.
    pub fn sample(&mut self, time: f64, at: f32) {
        self.samples.push_back((time, at));
        while self.samples.front().is_some_and(|s| time - s.0 > WINDOW) {
            self.samples.pop_front();
        }
    }

    /// The finger lifted while scrolling: fling the area if it was still moving.
    pub fn lift(&mut self) {
        let pan = self.pan.take();
        let (Some((area, axis)), Some(&(t0, a)), Some(&(t1, b))) =
            (pan, self.samples.front(), self.samples.back())
        else {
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
    use crate::context::Id;
    use crate::geometry::vec2;

    #[test]
    fn along_picks_requested_axis() {
        let v = vec2(12.5, -34.0);
        assert_eq!(along(v, 0), 12.5);
        assert_eq!(along(v, 1), -34.0);
    }

    #[test]
    fn fast_flick_starts_fling_and_decays_to_stop() {
        let mut t = Touch::default();
        let area = Id::new("list");
        t.pan = Some((area, 1));
        t.sample(0.00, 0.0);
        t.sample(0.05, -60.0);
        t.lift();

        assert!(t.pan.is_none());
        let mut fling = t.fling.expect("fast flick should start a fling");
        assert_eq!(fling.area, area);
        assert_eq!(fling.axis, 1);
        assert!(fling.moving());

        let mut total = 0.0;
        for _ in 0..240 {
            total += fling.step(1.0 / 60.0);
        }
        assert!(total < -100.0, "fling should advance in flick direction: {total}");
        assert!(!fling.moving(), "fling should decay below STOP");
    }

    #[test]
    fn resting_or_slow_finger_does_not_fling() {
        let mut t = Touch::default();
        t.pan = Some((Id(7), 0));
        t.sample(0.00, 0.0);
        t.sample(0.05, 1.0); // 20 pt/s < START (80 pt/s)
        t.lift();
        assert!(t.fling.is_none());

        // Samples older than WINDOW (0.1s) are evicted when finger rests before lifting.
        let mut rested = Touch::default();
        rested.pan = Some((Id(8), 1));
        rested.sample(0.00, 0.0);
        rested.sample(0.04, -80.0);
        rested.sample(0.25, -80.0);
        rested.lift();
        assert!(rested.fling.is_none());
    }

    #[test]
    fn reset_clears_gesture_state() {
        let mut t = Touch {
            undecided: true,
            pan: Some((Id(3), 1)),
            fling: Some(Fling { area: Id(3), axis: 1, speed: 400.0 }),
            samples: VecDeque::new(),
        };
        t.sample(0.0, 10.0);
        t.reset();
        assert!(!t.undecided && t.pan.is_none() && t.fling.is_none());
    }
}
