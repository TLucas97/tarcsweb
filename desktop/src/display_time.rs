use gpui::{Context, Window};
use std::{cell::Cell, time::{Duration, Instant, SystemTime, UNIX_EPOCH}};

// Formatters can run inside nested views. Each render collects only its own earliest boundary.
thread_local! { static NEXT: Cell<Option<f64>> = const { Cell::new(None) }; }

pub(crate) fn render<T: 'static, R>(
    window: &mut Window, cx: &mut Context<T>,
    body: impl FnOnce(&mut Window, &mut Context<T>) -> R,
) -> R {
    let previous = NEXT.replace(Some(f64::INFINITY));
    let content = body(window, cx);
    if let Some(at) = NEXT.replace(previous).filter(|at| at.is_finite()) {
        redraw_at(at, window, cx);
    }
    content
}

pub(crate) fn redraw_at(at: f64, window: &mut Window, cx: &mut gpui::App) {
    if let Ok(delay) = Duration::try_from_secs_f64(((at - now()) / 1000.).max(0.))
        && let Some(deadline) = Instant::now().checked_add(delay)
    {
        crate::dock::redraw_at(window, cx, deadline);
    }
}

pub(crate) fn now() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs_f64() * 1000.
}

pub(crate) fn change_at(at: f64) {
    if let Some(next) = NEXT.get() {
        NEXT.set(Some(next.min(at)));
    }
}

pub(crate) fn elapsed(start: f64, now: f64, period: f64) {
    change_at((start + (((now - start).max(0.) / period).floor() + 1.) * period).ceil());
}

pub(crate) fn remaining(end: f64, now: f64, period: f64) {
    if end > now {
        let units = ((end - now) / period).floor();
        change_at(if units == 0. { end.ceil() } else { (end - units * period).floor() + 1. });
    }
}

pub(crate) fn duration_step(ms: f64) -> f64 {
    if ms >= 3_600_000. { 60_000. } else { 1000. }
}

pub(crate) fn run_time(start: f64, end: Option<f64>, now: f64) -> f64 {
    let ms = end.unwrap_or(now) - start;
    if end.is_none() {
        elapsed(start, now, duration_step(ms));
    }
    ms
}
