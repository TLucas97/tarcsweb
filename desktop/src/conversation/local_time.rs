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
    let names = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    Some(format!(
        "{} {}",
        names.get(local.month as usize)?,
        local.day
    ))
}

pub(crate) fn weekday_time(milliseconds: f64) -> Option<String> {
    let local = calendar(milliseconds)?;
    let weekday = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"].get(local.weekday as usize)?;
    let hour = (local.hour + 11) % 12 + 1;
    let period = if local.hour < 12 { "AM" } else { "PM" };
    Some(format!("{weekday} {hour}:{:02} {period}", local.minute))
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
