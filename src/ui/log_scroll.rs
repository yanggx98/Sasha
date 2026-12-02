use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

use gpui_kit::*;

use crate::model::LogScrollMode;

/// Tolerance in pixels for considering the log scroll position to be at the bottom.
pub const BOTTOM_EPSILON: Pixels = px(1.);

/// Exponential-decay time constant for `LogScrollMode::Snappy` (~120ms to settle).
const SNAPPY_TAU_SECS: f32 = 0.045;
/// Exponential-decay time constant for `LogScrollMode::Smooth` (~200ms to settle).
const SMOOTH_TAU_SECS: f32 = 0.080;
/// Nominal initial kick duration so the first frame responds immediately on wheel input.
const INITIAL_KICK_DT_SECS: f32 = 0.008;
/// Remaining delta below this threshold is absorbed cleanly to stop animation frames.
const SETTLE_THRESHOLD_PX: f32 = 0.5;
/// Minimum/maximum clamped frame delta for frame-rate independent decay.
const MIN_STEP_DT_SECS: f32 = 1.0 / 240.0;
const MAX_STEP_DT_SECS: f32 = 0.05;

/// Callback invoked when user scrolling pauses or resumes auto-scroll.
pub type AutoScrollCallback = Rc<dyn Fn(&mut Window, &mut App)>;

/// Returns whether the log list is currently scrolled to (or within `BOTTOM_EPSILON` of)
/// the bottom, or has no vertical overflow to scroll.
pub fn is_at_bottom(list_state: &ListState) -> bool {
    let max_scroll_y = list_state.max_offset_for_scrollbar().y.max(px(0.));
    if max_scroll_y <= BOTTOM_EPSILON {
        return true;
    }
    if let Some(at_end) = list_state.is_scrolled_to_end() {
        return at_end;
    }
    let scroll_pos = (-list_state.scroll_px_offset_for_scrollbar().y).clamp(px(0.), max_scroll_y);
    scroll_pos >= max_scroll_y - BOTTOM_EPSILON
}

/// Pure, frame-rate independent exponential-decay smoother for relative scroll deltas.
///
/// Positive values scroll downward (toward newer logs); negative values scroll upward.
#[derive(Debug, Default, Clone)]
pub struct SmoothScrollState {
    pending_px: f32,
}

impl SmoothScrollState {
    /// Returns the decay time constant in seconds, or `None` for instant scrolling.
    pub fn tau_secs(mode: LogScrollMode) -> Option<f32> {
        match mode {
            LogScrollMode::Snappy => Some(SNAPPY_TAU_SECS),
            LogScrollMode::Smooth => Some(SMOOTH_TAU_SECS),
            LogScrollMode::Instant => None,
        }
    }

    #[cfg(test)]
    pub fn pending_px(&self) -> f32 {
        self.pending_px
    }

    pub fn is_active(&self) -> bool {
        self.pending_px.abs() >= SETTLE_THRESHOLD_PX
    }

    pub fn cancel(&mut self) {
        self.pending_px = 0.0;
    }

    /// Feeds a wheel scroll distance (in pixels, positive = down, negative = up).
    ///
    /// Returns the immediate pixel step to apply on the current event frame.
    /// Precision inputs (`precise == true`) and `LogScrollMode::Instant` bypass easing
    /// completely and return `distance_px` directly.
    pub fn push_wheel(&mut self, distance_px: f32, mode: LogScrollMode, precise: bool) -> f32 {
        if distance_px == 0.0 {
            return 0.0;
        }
        if precise || Self::tau_secs(mode).is_none() {
            self.pending_px = 0.0;
            return distance_px;
        }
        let was_idle = !self.is_active();
        // Reversing scroll direction immediately drops opposite-direction inertia.
        if self.pending_px != 0.0 && self.pending_px.signum() != distance_px.signum() {
            self.pending_px = 0.0;
        }
        self.pending_px += distance_px;
        if was_idle {
            self.step_dt(INITIAL_KICK_DT_SECS, mode)
        } else {
            0.0
        }
    }

    /// Advances the smoother by `dt_secs` and returns the pixel delta to apply this frame.
    pub fn step_dt(&mut self, dt_secs: f32, mode: LogScrollMode) -> f32 {
        if self.pending_px == 0.0 {
            return 0.0;
        }
        let Some(tau) = Self::tau_secs(mode) else {
            let all = self.pending_px;
            self.pending_px = 0.0;
            return all;
        };
        if self.pending_px.abs() <= SETTLE_THRESHOLD_PX {
            let all = self.pending_px;
            self.pending_px = 0.0;
            return all;
        }
        let dt = dt_secs.clamp(MIN_STEP_DT_SECS, MAX_STEP_DT_SECS);
        let factor = 1.0 - (-dt / tau).exp();
        let mut step = self.pending_px * factor;
        self.pending_px -= step;
        if self.pending_px.abs() < SETTLE_THRESHOLD_PX {
            step += self.pending_px;
            self.pending_px = 0.0;
        }
        step
    }
}

#[derive(Default)]
struct LogScrollInner {
    smoother: SmoothScrollState,
    mode: LogScrollMode,
    last_tick: Option<Instant>,
    frame_scheduled: bool,
    generation: u64,
}

/// Per-tab smooth scroll controller shared between `LogView` and `LogMinimap`.
#[derive(Clone, Default)]
pub struct LogScrollController {
    inner: Rc<RefCell<LogScrollInner>>,
}

impl LogScrollController {
    pub fn new() -> Self {
        Self::default()
    }

    /// Cancels any in-flight scroll inertia (e.g. before dragging the minimap, jumping
    /// to a marker, resetting the list, or snapping to end on auto-scroll).
    pub fn cancel(&self) {
        let mut inner = self.inner.borrow_mut();
        inner.smoother.cancel();
        inner.last_tick = None;
        inner.frame_scheduled = false;
        inner.generation = inner.generation.wrapping_add(1);
    }

    /// Handles a `ScrollEvent` over the log list or minimap.
    ///
    /// Returns `true` when the vertical scroll was consumed (caller should stop propagation).
    #[allow(clippy::too_many_arguments)]
    pub fn handle_scroll_event(
        &self,
        event: &ScrollEvent,
        line_height: Pixels,
        mode: LogScrollMode,
        list_state: &ListState,
        on_pause_auto_scroll: &AutoScrollCallback,
        on_resume_auto_scroll: &AutoScrollCallback,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let max_scroll_y = list_state.max_offset_for_scrollbar().y.max(px(0.));
        if max_scroll_y <= px(0.) {
            return false;
        }
        let delta_y = event.delta.pixel_delta(line_height).y;
        if delta_y == px(0.) {
            return false;
        }
        // GPUI's pixel_delta.y is positive when scrolling up and negative when scrolling down;
        // `ListState::scroll_by` uses the opposite sign (positive = down, negative = up).
        let distance_px: f32 = (-delta_y).into();
        let precise = event.delta.precise();

        if distance_px < 0.0 {
            on_pause_auto_scroll(window, cx);
        }

        if precise || mode == LogScrollMode::Instant {
            self.cancel();
            apply_scroll_step(
                list_state,
                px(distance_px),
                on_pause_auto_scroll,
                on_resume_auto_scroll,
                window,
                cx,
            );
            window.refresh();
            return true;
        }

        let (immediate_step, should_schedule, generation) = {
            let mut inner = self.inner.borrow_mut();
            inner.mode = mode;
            let step = inner.smoother.push_wheel(distance_px, mode, false);
            if inner.smoother.is_active() {
                inner.last_tick = Some(Instant::now());
            } else {
                inner.last_tick = None;
            }
            let schedule = inner.smoother.is_active() && !inner.frame_scheduled;
            if schedule {
                inner.frame_scheduled = true;
            }
            (step, schedule, inner.generation)
        };

        if immediate_step != 0.0 {
            let hit_boundary = apply_scroll_step(
                list_state,
                px(immediate_step),
                on_pause_auto_scroll,
                on_resume_auto_scroll,
                window,
                cx,
            );
            if hit_boundary {
                self.cancel();
            }
            window.refresh();
        }

        if should_schedule {
            let still_active = self.inner.borrow().smoother.is_active();
            if still_active {
                self.schedule_next_frame(
                    generation,
                    list_state.clone(),
                    on_pause_auto_scroll.clone(),
                    on_resume_auto_scroll.clone(),
                    window,
                );
            } else {
                self.inner.borrow_mut().frame_scheduled = false;
            }
        }

        true
    }

    fn schedule_next_frame(
        &self,
        expected_generation: u64,
        list_state: ListState,
        on_pause_auto_scroll: AutoScrollCallback,
        on_resume_auto_scroll: AutoScrollCallback,
        window: &mut Window,
    ) {
        let controller = self.clone();
        window.on_next_frame(move |window, cx| {
            let (step_px, still_active, generation) = {
                let mut inner = controller.inner.borrow_mut();
                if inner.generation != expected_generation {
                    return;
                }
                inner.frame_scheduled = false;
                let now = Instant::now();
                let dt_secs = inner
                    .last_tick
                    .map(|prev| now.saturating_duration_since(prev).as_secs_f32())
                    .unwrap_or(1.0 / 60.0);
                inner.last_tick = Some(now);
                let mode = inner.mode;
                let step = inner.smoother.step_dt(dt_secs, mode);
                let active = inner.smoother.is_active();
                if !active {
                    inner.last_tick = None;
                }
                (step, active, inner.generation)
            };

            if step_px == 0.0 {
                return;
            }

            let hit_boundary = apply_scroll_step(
                &list_state,
                px(step_px),
                &on_pause_auto_scroll,
                &on_resume_auto_scroll,
                window,
                cx,
            );
            window.refresh();

            if hit_boundary {
                controller.cancel();
                return;
            }

            if still_active {
                let should_continue = {
                    let mut inner = controller.inner.borrow_mut();
                    if inner.generation == generation
                        && inner.smoother.is_active()
                        && !inner.frame_scheduled
                    {
                        inner.frame_scheduled = true;
                        true
                    } else {
                        false
                    }
                };
                if should_continue {
                    controller.schedule_next_frame(
                        generation,
                        list_state,
                        on_pause_auto_scroll,
                        on_resume_auto_scroll,
                        window,
                    );
                }
            }
        });
    }
}

/// Applies a relative scroll delta to `list_state` and updates auto-scroll state.
///
/// Returns `true` when the list hit its top or bottom boundary and further inertia
/// in this direction should be cancelled.
fn apply_scroll_step(
    list_state: &ListState,
    distance: Pixels,
    on_pause_auto_scroll: &AutoScrollCallback,
    on_resume_auto_scroll: &AutoScrollCallback,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    if distance == px(0.) {
        return false;
    }

    let max_scroll_y = list_state.max_offset_for_scrollbar().y.max(px(0.));
    let current_pos = (-list_state.scroll_px_offset_for_scrollbar().y).clamp(px(0.), max_scroll_y);
    let before_top = list_state.logical_scroll_top();
    let before_px = list_state.scroll_px_offset_for_scrollbar().y;

    list_state.scroll_by(distance);

    let after_top = list_state.logical_scroll_top();
    let after_px = list_state.scroll_px_offset_for_scrollbar().y;
    let moved = before_top != after_top || (before_px - after_px).abs() > px(0.01);

    if distance < px(0.) {
        if !is_at_bottom(list_state) || after_top.item_ix < before_top.item_ix {
            on_pause_auto_scroll(window, cx);
        }
        // Hit the top edge.
        !moved || (after_top.item_ix == 0 && after_top.offset_in_item <= px(0.5))
    } else {
        let reached_bottom = is_at_bottom(list_state)
            || after_top.item_ix >= list_state.item_count()
            || (max_scroll_y > px(0.) && current_pos + distance >= max_scroll_y - BOTTOM_EPSILON);
        if reached_bottom {
            list_state.scroll_to_end();
            on_resume_auto_scroll(window, cx);
            true
        } else {
            !moved
        }
    }
}

/// Invisible overlay over the log list that intercepts wheel scrolling so it
/// uses the configured `LogScrollMode` and updates auto-scroll state.
pub fn log_scroll_layer(
    controller: LogScrollController,
    list_state: ListState,
    line_height: Pixels,
    mode: LogScrollMode,
    on_pause_auto_scroll: AutoScrollCallback,
    on_resume_auto_scroll: AutoScrollCallback,
) -> impl IntoElement {
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |_bounds, hitbox, window, _| {
            let controller = controller.clone();
            let list_state = list_state.clone();
            let on_pause_auto_scroll = on_pause_auto_scroll.clone();
            let on_resume_auto_scroll = on_resume_auto_scroll.clone();
            window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble || !hitbox.should_handle_scroll(window) {
                    return;
                }
                if controller.handle_scroll_event(
                    event,
                    line_height,
                    mode,
                    &list_state,
                    &on_pause_auto_scroll,
                    &on_resume_auto_scroll,
                    window,
                    cx,
                ) {
                    cx.stop_propagation();
                }
            });
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

#[cfg(test)]
mod tests {
    use super::{LogScrollMode, SmoothScrollState};

    #[test]
    fn instant_and_precise_inputs_bypass_easing() {
        let mut s = SmoothScrollState::default();
        assert_eq!(s.push_wheel(60.0, LogScrollMode::Instant, false), 60.0);
        assert!(!s.is_active());

        // Even with existing pending inertia, a precise trackpad event takes over immediately.
        let _ = s.push_wheel(100.0, LogScrollMode::Smooth, false);
        assert!(s.is_active());
        assert_eq!(s.push_wheel(12.5, LogScrollMode::Smooth, true), 12.5);
        assert!(!s.is_active());
    }

    #[test]
    fn snappy_settles_faster_than_smooth_and_conserves_distance() {
        let run = |mode: LogScrollMode| {
            let mut s = SmoothScrollState::default();
            let mut total = s.push_wheel(120.0, mode, false);
            let mut frames = 0;
            while s.is_active() {
                total += s.step_dt(1.0 / 60.0, mode);
                frames += 1;
                assert!(frames < 120, "did not settle in time for {mode:?}");
            }
            (total, frames)
        };

        let (snappy_total, snappy_frames) = run(LogScrollMode::Snappy);
        let (smooth_total, smooth_frames) = run(LogScrollMode::Smooth);

        assert!((snappy_total - 120.0).abs() < 1e-3);
        assert!((smooth_total - 120.0).abs() < 1e-3);
        assert!(
            snappy_frames < smooth_frames,
            "snappy ({snappy_frames}) should settle faster than smooth ({smooth_frames})"
        );
    }

    #[test]
    fn reversing_direction_cancels_opposite_inertia() {
        let mut s = SmoothScrollState::default();
        let _ = s.push_wheel(200.0, LogScrollMode::Smooth, false);
        assert!(s.pending_px() > 100.0);

        // User reverses direction: old positive inertia must be discarded immediately.
        let _ = s.push_wheel(-60.0, LogScrollMode::Smooth, false);
        assert!(s.pending_px() < 0.0);
        assert!(s.pending_px() >= -60.0);
    }

    #[test]
    fn decay_is_frame_rate_independent() {
        // One 60Hz frame (16.67ms) should advance nearly the same distance as two 120Hz frames.
        let mut s60 = SmoothScrollState::default();
        let _ = s60.push_wheel(200.0, LogScrollMode::Smooth, false);
        let d60 = s60.step_dt(1.0 / 60.0, LogScrollMode::Smooth);

        let mut s120 = SmoothScrollState::default();
        let _ = s120.push_wheel(200.0, LogScrollMode::Smooth, false);
        let d120 = s120.step_dt(1.0 / 120.0, LogScrollMode::Smooth)
            + s120.step_dt(1.0 / 120.0, LogScrollMode::Smooth);

        assert!(
            (d60 - d120).abs() < 0.2,
            "60Hz ({d60}) vs 120Hz ({d120}) diverged too much"
        );
    }

    #[test]
    fn cancel_clears_pending_delta() {
        let mut s = SmoothScrollState::default();
        let _ = s.push_wheel(150.0, LogScrollMode::Snappy, false);
        assert!(s.is_active());
        s.cancel();
        assert!(!s.is_active());
        assert_eq!(s.step_dt(1.0 / 60.0, LogScrollMode::Snappy), 0.0);
    }
}
