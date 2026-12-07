use crate::i18n::{pt_br, tr, trf};
use std::ffi::{c_char, c_int, c_long};

#[repr(C)]
struct CalendarTime {
    second: c_int,
    minute: c_int,
    hour: c_int,
    day: c_int,
    month: c_int,
    year: c_int,
    weekday: c_int,
    yearday: c_int,
    daylight_saving: c_int,
    #[cfg(unix)]
    offset: c_long,
    #[cfg(unix)]
    zone: *const c_char,
}

#[cfg(unix)]
unsafe extern "C" {
    fn localtime_r(time: *const c_long, result: *mut CalendarTime) -> *mut CalendarTime;
}

#[cfg(windows)]
unsafe extern "C" {
    fn _localtime64_s(result: *mut CalendarTime, time: *const i64) -> c_int;
}

pub(crate) fn clock(milliseconds: f64) -> Option<String> {
    let local = calendar(milliseconds)?;
    Some(format!("{:02}:{:02}", local.hour, local.minute))
}

pub(crate) fn month_day(milliseconds: f64) -> Option<String> {
    let local = calendar(milliseconds)?;
    month_day_label(local.month as usize + 1, local.day)
}

pub(super) fn month_day_label(month: usize, day: impl std::fmt::Display) -> Option<String> {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let month = tr(MONTHS.get(month.checked_sub(1)?)?);
    Some(trf("{month} {day}", &[("month", &month), ("day", &day)]))
}

const WEEKDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

pub(crate) fn weekday_time(milliseconds: f64) -> Option<String> {
    let local = calendar(milliseconds)?;
    let weekday = tr(WEEKDAYS.get(local.weekday as usize)?);
    if pt_br() {
        return Some(format!("{weekday}, {:02}:{:02}", local.hour, local.minute));
    }
    let hour = (local.hour + 11) % 12 + 1;
    let period = if local.hour < 12 { "AM" } else { "PM" };
    Some(format!("{weekday} {hour}:{:02} {period}", local.minute))
}

// "Today", "Yesterday" or "Thu, Dec 4" for a chat day separator, as the web's toLocaleDateString.
pub(crate) fn day_label(milliseconds: f64, now: f64) -> Option<String> {
    let day = |ms: f64| calendar(ms).map(|local| (local.year, local.yearday));
    let at = day(milliseconds)?;
    if Some(at) == day(now) {
        Some(tr("Today").into())
    } else if Some(at) == day(now - 86_400_000.) {
        Some(tr("Yesterday").into())
    } else {
        let local = calendar(milliseconds)?;
        let weekday = tr(WEEKDAYS.get(local.weekday as usize)?);
        Some(format!("{weekday}, {}", month_day(milliseconds)?))
    }
}

pub(crate) fn same_day(a: f64, b: f64) -> bool {
    match (calendar(a), calendar(b)) {
        (Some(a), Some(b)) => (a.year, a.yearday) == (b.year, b.yearday),
        _ => false,
    }
}

pub(crate) fn next_midnight(now: i64) -> Option<i64> {
    let local = calendar(now as f64)?;
    let second = now.div_euclid(1000);
    let remaining = 86_400 - i64::from(local.hour * 3600 + local.minute * 60 + local.second);
    let guess = (second + remaining) * 1000;
    if same_day(now as f64, (guess - 1) as f64) && !same_day(now as f64, guess as f64) {
        return Some(guess);
    }
    // A daylight-saving change can make this local day shorter or longer.
    let (mut lo, mut hi) = (second, second + 36 * 3600);
    while hi - lo > 1 {
        let mid = lo + (hi - lo) / 2;
        if same_day(now as f64, (mid * 1000) as f64) { lo = mid; } else { hi = mid; }
    }
    Some(hi * 1000)
}

fn calendar(milliseconds: f64) -> Option<CalendarTime> {
    if !milliseconds.is_finite() {
        return None;
    }
    let seconds = (milliseconds / 1000.).floor() as i64;
    let mut local = std::mem::MaybeUninit::<CalendarTime>::uninit();
    // The C runtime uses the host timezone and writes into this thread's buffer.
    #[cfg(unix)]
    let success =
        unsafe { !localtime_r(&c_long::try_from(seconds).ok()?, local.as_mut_ptr()).is_null() };
    #[cfg(windows)]
    let success = unsafe { _localtime64_s(local.as_mut_ptr(), &seconds) == 0 };
    if !success {
        return None;
    }
    // The runtime initialized the complete struct when it reported success.
    Some(unsafe { local.assume_init() })
}
