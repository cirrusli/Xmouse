//! A single physical press. No hooks, window handles, sleeps or system clock reads.
use crate::{config::TriggerButton, gesture::Point};
use std::time::{Duration, Instant};

pub struct Thresholds {
    pub delay_ms: u32,
    pub activation_px: f32,
    pub minimum_px: f32,
}

pub struct Session {
    pub button: TriggerButton,
    pub points: Vec<Point>,
    limits: Thresholds,
    pressed: Instant,
    last_post: Option<Instant>,
    length: f32,
    distance: f32,
    last: Point,
}

#[derive(Debug, PartialEq)]
pub enum Overlay {
    None,
    Begin,
    Extend,
}

#[derive(Debug, PartialEq)]
pub enum Release {
    Click { attempted: bool },
    Cancelled,
    Stroke,
}

impl Session {
    pub fn press(button: TriggerButton, start: Point, now: Instant, limits: Thresholds) -> Self {
        Self {
            button,
            points: vec![start],
            pressed: now,
            limits,
            last_post: None,
            length: 0.0,
            distance: 0.0,
            last: start,
        }
    }

    pub fn move_to(&mut self, point: Point, now: Instant) -> Overlay {
        let distance = |a: Point| ((point.x - a.x).powi(2) + (point.y - a.y).powi(2)).sqrt();
        self.distance = self.distance.max(distance(self.points[0]));
        let segment = distance(self.last);
        if segment >= 1.5 {
            self.length += segment;
            self.last = point;
            if self.points.len() < 2048 {
                self.points.push(point);
            }
        }
        match self.last_post {
            None if now.saturating_duration_since(self.pressed)
                >= Duration::from_millis(self.limits.delay_ms.into())
                && self.distance >= self.limits.activation_px =>
            {
                self.last_post = Some(now);
                Overlay::Begin
            }
            Some(last) if now.saturating_duration_since(last) >= Duration::from_millis(12) => {
                self.last_post = Some(now);
                Overlay::Extend
            }
            _ => Overlay::None,
        }
    }

    pub fn was_gesture(&self) -> bool {
        self.last_post.is_some() || attempted_gesture(self.distance, self.limits.activation_px)
    }

    pub fn release(&self, button: TriggerButton) -> Option<Release> {
        if button != self.button {
            return None;
        }
        Some(
            if !gesture_committed(
                self.length,
                self.distance,
                self.limits.activation_px,
                self.limits.minimum_px,
            ) {
                Release::Click {
                    attempted: attempted_gesture(self.distance, self.limits.activation_px),
                }
            } else if self.last_post.is_some() {
                Release::Stroke
            } else {
                Release::Cancelled
            },
        )
    }
}

pub fn gesture_committed(length: f32, distance: f32, activation: f32, minimum: f32) -> bool {
    length >= minimum && attempted_gesture(distance, activation)
}

pub fn attempted_gesture(distance: f32, activation: f32) -> bool {
    distance >= activation * 1.5
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(button: TriggerButton, now: Instant) -> Session {
        Session::press(
            button,
            Point::new(0., 0.),
            now,
            Thresholds {
                delay_ms: 180,
                activation_px: 12.,
                minimum_px: 28.,
            },
        )
    }

    #[test]
    fn clicks_jitter_and_foreign_releases_do_not_commit() {
        let now = Instant::now();
        for button in [TriggerButton::Right, TriggerButton::X1, TriggerButton::X2] {
            let mut s = press(button, now);
            assert_eq!(s.release(button), Some(Release::Click { attempted: false }));
            let other = if button == TriggerButton::Right {
                TriggerButton::X1
            } else {
                TriggerButton::Right
            };
            assert_eq!(s.release(other), None);
            for x in [6., -6., 6., -6., 6.] {
                assert_eq!(
                    s.move_to(Point::new(x, 0.), now + Duration::from_secs(1)),
                    Overlay::None
                );
            }
            assert_eq!(s.release(button), Some(Release::Click { attempted: false }));
        }
    }

    #[test]
    fn clear_but_short_and_fast_strokes_have_distinct_results() {
        let now = Instant::now();
        let mut s = press(TriggerButton::Right, now);
        s.move_to(Point::new(21., 0.), now);
        assert_eq!(
            s.release(s.button),
            Some(Release::Click { attempted: true })
        );
        s.move_to(Point::new(60., 0.), now + Duration::from_millis(179));
        assert_eq!(s.release(s.button), Some(Release::Cancelled));
    }

    #[test]
    fn activation_preserves_the_first_curve_and_throttles_only_display() {
        let now = Instant::now();
        let mut s = press(TriggerButton::X2, now);
        for (ms, x, y, expected) in [
            (90, 0., 30., Overlay::None),
            (180, 5., 30., Overlay::Begin),
            (191, 10., 30., Overlay::None),
            (192, 20., 30., Overlay::Extend),
        ] {
            assert_eq!(
                s.move_to(Point::new(x, y), now + Duration::from_millis(ms)),
                expected
            );
        }
        assert_eq!(s.points.len(), 5);
        assert_eq!(s.release(s.button), Some(Release::Stroke));
    }
}
