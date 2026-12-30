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
/// Maximum visual lag kept for tail-follow smoothing during high-frequency bursts.
const TAIL_MAX_LAG_RATIO: f32 = 0.45;
const TAIL_MAX_LAG_MIN_PX: f32 = 120.0;
const TAIL_MAX_LAG_MAX_PX: f32 = 280.0;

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

/// Returns the maximum tail-follow visual lag in pixels for `viewport_height`.
///
/// Larger burst gaps pre-advance above this cap so the view stays near real-time
/// output while still easing the final settle into the bottom edge.
pub fn tail_max_lag_px(viewport_height: f32) -> f32 {
    if viewport_height <= 0.0 {
        TAIL_MAX_LAG_MIN_PX
    } else {
        (viewport_height * TAIL_MAX_LAG_RATIO).clamp(TAIL_MAX_LAG_MIN_PX, TAIL_MAX_LAG_MAX_PX)
    }
}

/// Returns whether clicking Auto-Scroll ON from `gap_px` above the bottom should
/// smoothly ease back instead of snapping immediately.
pub fn should_smooth_return_to_bottom(
    gap_px: f32,
    viewport_height: f32,
    mode: LogScrollMode,
) -> bool {
    mode != LogScrollMode::Instant
        && viewport_height > 0.0
        && gap_px > SETTLE_THRESHOLD_PX
        && gap_px <= viewport_height
}

/// Result of advancing one frame of live-target tail-follow.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TailChaseStep {
    /// Already at the bottom (`gap_px <= 0.0`); no scroll adjustment needed.
    Done,
    /// Advance downward by the given positive pixel delta.
    Advance(f32),
    /// Remaining distance is within the settle threshold (or `Instant` mode); snap to bottom.
    SnapToEnd,
}

/// Computes one frame's advance for chasing a live `gap_px` toward the bottom.
pub fn compute_tail_chase_step(
    gap_px: f32,
    dt_secs: f32,
    viewport_height: f32,
    mode: LogScrollMode,
) -> TailChaseStep {
    if gap_px <= 0.0 {
        return TailChaseStep::Done;
    }
    let Some(tau) = SmoothScrollState::tau_secs(mode) else {
        return TailChaseStep::SnapToEnd;
    };
    if gap_px <= SETTLE_THRESHOLD_PX {
        return TailChaseStep::SnapToEnd;
    }

    let max_lag = tail_max_lag_px(viewport_height);
    let pre_advance = (gap_px - max_lag).max(0.0);
    let eased_gap = gap_px - pre_advance;
    let dt = dt_secs.clamp(MIN_STEP_DT_SECS, MAX_STEP_DT_SECS);
    let factor = 1.0 - (-dt / tau).exp();
    let step = pre_advance + eased_gap * factor;

    if gap_px - step <= SETTLE_THRESHOLD_PX {
        TailChaseStep::SnapToEnd
    } else {
        TailChaseStep::Advance(step)
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum ScrollDriver {
    #[default]
    Idle,
    Wheel,
    TailFollow {
        post_layout_probe: bool,
    },
}

#[derive(Default)]
struct LogScrollInner {
    driver: ScrollDriver,
    smoother: SmoothScrollState,
    mode: LogScrollMode,
    tail_mode: LogScrollMode,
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

    /// Cancels any in-flight scroll inertia or tail-follow animation (e.g. before
    /// dragging the minimap, jumping to a marker, resetting the list, or snapping to end).
    pub fn cancel(&self) {
        let mut inner = self.inner.borrow_mut();
        inner.driver = ScrollDriver::Idle;
        inner.smoother.cancel();
        inner.last_tick = None;
        inner.frame_scheduled = false;
        inner.generation = inner.generation.wrapping_add(1);
    }

    /// Cancels only an active tail-follow chase without disturbing manual wheel smoothing.
    pub fn cancel_tail_follow(&self) {
        let mut inner = self.inner.borrow_mut();
        if matches!(inner.driver, ScrollDriver::TailFollow { .. }) {
            inner.driver = ScrollDriver::Idle;
            inner.last_tick = None;
            inner.frame_scheduled = false;
            inner.generation = inner.generation.wrapping_add(1);
        }
    }

    /// Starts or updates live-target tail chasing toward the bottom of `list_state`.
    pub fn follow_tail(&self, list_state: &ListState, mode: LogScrollMode, window: &mut Window) {
        if mode == LogScrollMode::Instant {
            self.cancel();
            list_state.scroll_to_end();
            return;
        }
        let viewport_h = list_state.viewport_bounds().size.height;
        if viewport_h <= px(0.) {
            self.cancel();
            list_state.scroll_to_end();
            return;
        }

        let max_scroll_y = list_state.max_offset_for_scrollbar().y.max(px(0.));
        if max_scroll_y <= BOTTOM_EPSILON {
            let schedule_probe = {
                let mut inner = self.inner.borrow_mut();
                inner.tail_mode = mode;
                if matches!(inner.driver, ScrollDriver::TailFollow { .. }) {
                    if !inner.frame_scheduled {
                        inner.driver = ScrollDriver::TailFollow {
                            post_layout_probe: true,
                        };
                        inner.frame_scheduled = true;
                        Some(inner.generation)
                    } else {
                        None
                    }
                } else {
                    inner.smoother.cancel();
                    inner.generation = inner.generation.wrapping_add(1);
                    inner.driver = ScrollDriver::TailFollow {
                        post_layout_probe: true,
                    };
                    inner.last_tick = None;
                    inner.frame_scheduled = true;
                    Some(inner.generation)
                }
            };
            if let Some(generation) = schedule_probe {
                self.schedule_tail_frame(generation, list_state.clone(), window);
            }
            return;
        }

        let current_y =
            (-list_state.scroll_px_offset_for_scrollbar().y).clamp(px(0.), max_scroll_y);
        let gap_px: f32 = (max_scroll_y - current_y).max(px(0.)).into();
        let viewport_px: f32 = viewport_h.into();

        enum FollowAction {
            None,
            PreAdvanceAndSchedule(f32, Option<u64>),
            StartKick(TailChaseStep, u64),
        }

        let action = {
            let mut inner = self.inner.borrow_mut();
            inner.tail_mode = mode;
            if matches!(inner.driver, ScrollDriver::TailFollow { .. }) {
                inner.driver = ScrollDriver::TailFollow {
                    post_layout_probe: false,
                };
                let max_lag = tail_max_lag_px(viewport_px);
                let pre_advance = (gap_px - max_lag).max(0.0);
                let sched = if !inner.frame_scheduled {
                    inner.frame_scheduled = true;
                    inner.last_tick.get_or_insert_with(Instant::now);
                    Some(inner.generation)
                } else {
                    None
                };
                if pre_advance > 0.0 || sched.is_some() {
                    FollowAction::PreAdvanceAndSchedule(pre_advance, sched)
                } else {
                    FollowAction::None
                }
            } else {
                inner.smoother.cancel();
                inner.generation = inner.generation.wrapping_add(1);
                inner.frame_scheduled = false;
                let step = compute_tail_chase_step(gap_px, INITIAL_KICK_DT_SECS, viewport_px, mode);
                match step {
                    TailChaseStep::Done | TailChaseStep::SnapToEnd => {
                        inner.driver = ScrollDriver::TailFollow {
                            post_layout_probe: true,
                        };
                        inner.last_tick = None;
                        inner.frame_scheduled = true;
                        FollowAction::StartKick(step, inner.generation)
                    }
                    TailChaseStep::Advance(_) => {
                        inner.driver = ScrollDriver::TailFollow {
                            post_layout_probe: false,
                        };
                        inner.last_tick = Some(Instant::now());
                        inner.frame_scheduled = true;
                        FollowAction::StartKick(step, inner.generation)
                    }
                }
            }
        };

        match action {
            FollowAction::None => {}
            FollowAction::PreAdvanceAndSchedule(pre_advance, sched) => {
                if pre_advance > 0.0 {
                    list_state.scroll_by(px(pre_advance));
                }
                if let Some(generation) = sched {
                    self.schedule_tail_frame(generation, list_state.clone(), window);
                }
            }
            FollowAction::StartKick(step, generation) => {
                match step {
                    TailChaseStep::Done => {}
                    TailChaseStep::SnapToEnd => {
                        if gap_px > 0.0 {
                            settle_tail_to_bottom(list_state, px(gap_px));
                        }
                    }
                    TailChaseStep::Advance(delta) => {
                        list_state.scroll_by(px(delta));
                    }
                }
                self.schedule_tail_frame(generation, list_state.clone(), window);
            }
        }
    }

    /// Returns to the bottom when the user manually turns Auto-Scroll back ON.
    ///
    /// Near distances (`<= viewport_height`) ease smoothly; larger jumps snap directly.
    pub fn return_to_bottom(
        &self,
        list_state: &ListState,
        mode: LogScrollMode,
        window: &mut Window,
    ) {
        let viewport_h = list_state.viewport_bounds().size.height;
        let max_scroll_y = list_state.max_offset_for_scrollbar().y.max(px(0.));
        let current_y =
            (-list_state.scroll_px_offset_for_scrollbar().y).clamp(px(0.), max_scroll_y);
        let gap_px: f32 = (max_scroll_y - current_y).max(px(0.)).into();

        if should_smooth_return_to_bottom(gap_px, viewport_h.into(), mode) {
            self.follow_tail(list_state, mode, window);
        } else {
            self.cancel();
            list_state.scroll_to_end();
        }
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
            if matches!(inner.driver, ScrollDriver::TailFollow { .. }) {
                inner.generation = inner.generation.wrapping_add(1);
                inner.frame_scheduled = false;
                inner.last_tick = None;
            }
            inner.driver = ScrollDriver::Wheel;
            inner.mode = mode;
            let step = inner.smoother.push_wheel(distance_px, mode, false);
            if inner.smoother.is_active() {
                inner.last_tick = Some(Instant::now());
            } else {
                inner.last_tick = None;
                inner.driver = ScrollDriver::Idle;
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
                let mut inner = self.inner.borrow_mut();
                inner.frame_scheduled = false;
                if matches!(inner.driver, ScrollDriver::Wheel) {
                    inner.driver = ScrollDriver::Idle;
                }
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
                if inner.generation != expected_generation || inner.driver != ScrollDriver::Wheel {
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
                    inner.driver = ScrollDriver::Idle;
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
                        && inner.driver == ScrollDriver::Wheel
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

    fn schedule_tail_frame(
        &self,
        expected_generation: u64,
        list_state: ListState,
        window: &mut Window,
    ) {
        let controller = self.clone();
        window.on_next_frame(move |window, _cx| {
            let (was_probe, dt_secs, mode) = {
                let mut inner = controller.inner.borrow_mut();
                if inner.generation != expected_generation {
                    return;
                }
                let ScrollDriver::TailFollow { post_layout_probe } = inner.driver else {
                    return;
                };
                inner.frame_scheduled = false;
                let now = Instant::now();
                let dt_secs = inner
                    .last_tick
                    .map(|prev| now.saturating_duration_since(prev).as_secs_f32())
                    .unwrap_or(1.0 / 60.0);
                inner.last_tick = Some(now);
                (post_layout_probe, dt_secs, inner.tail_mode)
            };

            let viewport_h = list_state.viewport_bounds().size.height;
            let max_scroll_y = list_state.max_offset_for_scrollbar().y.max(px(0.));
            if viewport_h <= px(0.) || max_scroll_y <= BOTTOM_EPSILON {
                let mut inner = controller.inner.borrow_mut();
                if inner.generation == expected_generation {
                    inner.driver = ScrollDriver::Idle;
                    inner.last_tick = None;
                }
                return;
            }

            let current_y =
                (-list_state.scroll_px_offset_for_scrollbar().y).clamp(px(0.), max_scroll_y);
            let gap = (max_scroll_y - current_y).max(px(0.));
            let gap_px: f32 = gap.into();
            let step = compute_tail_chase_step(gap_px, dt_secs, viewport_h.into(), mode);

            match step {
                TailChaseStep::Done => {
                    let mut inner = controller.inner.borrow_mut();
                    if inner.generation == expected_generation {
                        inner.driver = ScrollDriver::Idle;
                        inner.last_tick = None;
                    }
                    if !was_probe && !is_at_bottom(&list_state) {
                        settle_tail_to_bottom(&list_state, gap);
                        window.refresh();
                    }
                }
                TailChaseStep::SnapToEnd => {
                    let mut inner = controller.inner.borrow_mut();
                    if inner.generation == expected_generation {
                        inner.driver = ScrollDriver::Idle;
                        inner.last_tick = None;
                    }
                    if !(was_probe && gap_px <= SETTLE_THRESHOLD_PX && is_at_bottom(&list_state)) {
                        settle_tail_to_bottom(&list_state, gap);
                        window.refresh();
                    }
                }
                TailChaseStep::Advance(delta) => {
                    list_state.scroll_by(px(delta));
                    window.refresh();

                    let should_continue = {
                        let mut inner = controller.inner.borrow_mut();
                        if inner.generation == expected_generation
                            && matches!(inner.driver, ScrollDriver::TailFollow { .. })
                            && !inner.frame_scheduled
                        {
                            inner.driver = ScrollDriver::TailFollow {
                                post_layout_probe: false,
                            };
                            inner.frame_scheduled = true;
                            true
                        } else {
                            false
                        }
                    };
                    if should_continue {
                        controller.schedule_tail_frame(expected_generation, list_state, window);
                    }
                }
            }
        });
    }
}

/// Settles tail-follow cleanly onto the bottom edge while keeping `anchor.item_ix < count`
/// so a subsequent same-frame `splice` does not jump ahead before layout.
fn settle_tail_to_bottom(list_state: &ListState, gap: Pixels) {
    list_state.scroll_by(gap + px(0.5));
    if !is_at_bottom(list_state) {
        list_state.scroll_to_end();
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
    use super::{
        LogScrollMode, SmoothScrollState, TailChaseStep, compute_tail_chase_step,
        should_smooth_return_to_bottom, tail_max_lag_px,
    };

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

    #[test]
    fn tail_chase_instant_and_threshold_snap() {
        assert_eq!(
            compute_tail_chase_step(0.0, 1.0 / 60.0, 400.0, LogScrollMode::Snappy),
            TailChaseStep::Done
        );
        assert_eq!(
            compute_tail_chase_step(80.0, 1.0 / 60.0, 400.0, LogScrollMode::Instant),
            TailChaseStep::SnapToEnd
        );
        assert_eq!(
            compute_tail_chase_step(0.5, 1.0 / 60.0, 400.0, LogScrollMode::Smooth),
            TailChaseStep::SnapToEnd
        );
    }

    #[test]
    fn tail_chase_snappy_settles_faster_than_smooth() {
        let simulate = |mode: LogScrollMode| {
            let mut gap = 120.0;
            let mut frames = 0;
            loop {
                frames += 1;
                assert!(frames < 120, "tail chase did not settle for {mode:?}");
                match compute_tail_chase_step(gap, 1.0 / 60.0, 400.0, mode) {
                    TailChaseStep::Done | TailChaseStep::SnapToEnd => break frames,
                    TailChaseStep::Advance(step) => gap -= step,
                }
            }
        };

        let snappy_frames = simulate(LogScrollMode::Snappy);
        let smooth_frames = simulate(LogScrollMode::Smooth);
        assert!(
            snappy_frames < smooth_frames,
            "snappy ({snappy_frames}) should settle faster than smooth ({smooth_frames})"
        );
    }

    #[test]
    fn tail_chase_is_frame_rate_independent() {
        let TailChaseStep::Advance(d60) =
            compute_tail_chase_step(150.0, 1.0 / 60.0, 400.0, LogScrollMode::Smooth)
        else {
            panic!("expected advance for 60Hz");
        };

        let TailChaseStep::Advance(step1) =
            compute_tail_chase_step(150.0, 1.0 / 120.0, 400.0, LogScrollMode::Smooth)
        else {
            panic!("expected first advance for 120Hz");
        };
        let TailChaseStep::Advance(step2) =
            compute_tail_chase_step(150.0 - step1, 1.0 / 120.0, 400.0, LogScrollMode::Smooth)
        else {
            panic!("expected second advance for 120Hz");
        };
        let d120 = step1 + step2;
        assert!(
            (d60 - d120).abs() < 0.2,
            "60Hz ({d60}) vs 120Hz ({d120}) diverged too much"
        );
    }

    #[test]
    fn tail_chase_caps_large_burst_lag_to_viewport_limit() {
        let viewport = 400.0;
        let max_lag = tail_max_lag_px(viewport);
        assert!((max_lag - 180.0).abs() < 1e-3);

        let gap = 2500.0;
        let TailChaseStep::Advance(step) =
            compute_tail_chase_step(gap, 1.0 / 60.0, viewport, LogScrollMode::Snappy)
        else {
            panic!("expected advance on burst");
        };
        let remaining = gap - step;
        assert!(
            remaining < max_lag,
            "remaining gap ({remaining}) should stay below max_lag ({max_lag})"
        );
        assert!(remaining > 0.0);
    }

    #[test]
    fn return_to_bottom_distinguishes_near_far_and_instant() {
        assert!(should_smooth_return_to_bottom(
            200.0,
            400.0,
            LogScrollMode::Snappy
        ));
        assert!(should_smooth_return_to_bottom(
            400.0,
            400.0,
            LogScrollMode::Smooth
        ));
        assert!(!should_smooth_return_to_bottom(
            401.0,
            400.0,
            LogScrollMode::Smooth
        ));
        assert!(!should_smooth_return_to_bottom(
            200.0,
            400.0,
            LogScrollMode::Instant
        ));
        assert!(!should_smooth_return_to_bottom(
            200.0,
            0.0,
            LogScrollMode::Snappy
        ));
    }
}
