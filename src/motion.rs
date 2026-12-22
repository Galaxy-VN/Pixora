//! Eased open/close values for panels that slide in and out, and the shared motion constants.
use std::f32::consts::FRAC_PI_2;
use std::time::{Duration, Instant};

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::{
    AnimationExt as _, App, IntoElement, Pixels, SpringAnimation, SpringConfig, Styled as _,
    Window, radians,
};

/// How long a panel takes to slide fully open or closed.
pub(crate) const REVEAL_DURATION: Duration = Duration::from_millis(180);
/// Critically damped, settles in about 150 ms: chevrons.
pub(crate) const TURN_SPRING: SpringConfig = SpringConfig::new(900.0, 60.0, 1.0);

/// A 0..=1 openness that eases toward `open`/closed with an ease-out cubic.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Reveal {
    from: f32,
    to: f32,
    start: Option<Instant>,
}

impl Reveal {
    pub(crate) fn new(open: bool) -> Self {
        let value = if open { 1.0 } else { 0.0 };
        Self {
            from: value,
            to: value,
            start: None,
        }
    }

    /// Points at `open`; a change mid-slide continues from the current value.
    pub(crate) fn set(&mut self, open: bool) {
        self.set_at(open, Instant::now());
    }

    fn set_at(&mut self, open: bool, now: Instant) {
        let to = if open { 1.0 } else { 0.0 };
        if to == self.to {
            return;
        }
        self.from = self.value_at(now);
        self.to = to;
        self.start = Some(now);
    }

    fn progress(&self, now: Instant) -> f32 {
        self.start.map_or(1.0, |start| {
            (now.saturating_duration_since(start).as_secs_f32() / REVEAL_DURATION.as_secs_f32())
                .min(1.0)
        })
    }

    fn value_at(&self, now: Instant) -> f32 {
        let t = self.progress(now);
        if t >= 1.0 {
            self.to
        } else {
            self.from + (self.to - self.from) * (1.0 - (1.0 - t).powi(3))
        }
    }

    /// Still sliding; false at once with reduced motion.
    pub(crate) fn moving(&self, cx: &App) -> bool {
        !cx.reduce_motion() && self.progress(Instant::now()) < 1.0
    }

    /// This frame's value; requests another frame while sliding. Reduced motion jumps to the end.
    pub(crate) fn sample(&self, window: &mut Window, cx: &App) -> f32 {
        if cx.reduce_motion() {
            return self.to;
        }
        let now = Instant::now();
        if self.progress(now) < 1.0 {
            window.request_animation_frame();
        }
        self.value_at(now)
    }
}

/// A right chevron that turns to point down while `open`. Needs a parent with a stable id.
pub(crate) fn chevron(open: bool, size: Pixels) -> impl IntoElement {
    Icon::new(IconName::ChevronRight).size(size).with_spring(
        "chevron",
        SpringAnimation::new(TURN_SPRING).to(open),
        |icon, phase| icon.rotate(radians(FRAC_PI_2 * phase.0.clamp(0.0, 1.0))),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_starts_settled() {
        let now = Instant::now();
        assert_eq!(Reveal::new(true).value_at(now), 1.0);
        assert_eq!(Reveal::new(false).value_at(now), 0.0);
    }

    #[test]
    fn opens_over_the_duration() {
        let t0 = Instant::now();
        let mut reveal = Reveal::new(false);
        reveal.set_at(true, t0);
        assert_eq!(reveal.value_at(t0), 0.0);
        assert!((reveal.value_at(t0 + Duration::from_millis(90)) - 0.875).abs() < 1e-4);
        assert_eq!(reveal.value_at(t0 + REVEAL_DURATION), 1.0);
        assert_eq!(reveal.value_at(t0 + Duration::from_secs(1)), 1.0);
    }

    #[test]
    fn retarget_continues_from_the_current_value() {
        let t0 = Instant::now();
        let mut reveal = Reveal::new(false);
        reveal.set_at(true, t0);
        reveal.set_at(false, t0 + Duration::from_millis(90));
        assert!((reveal.value_at(t0 + Duration::from_millis(90)) - 0.875).abs() < 1e-4);
        assert_eq!(reveal.value_at(t0 + Duration::from_millis(270)), 0.0);
    }

    #[test]
    fn same_target_does_not_restart() {
        let t0 = Instant::now();
        let mut reveal = Reveal::new(false);
        reveal.set_at(true, t0);
        reveal.set_at(true, t0 + Duration::from_millis(90));
        assert_eq!(reveal.start, Some(t0));
    }
}
