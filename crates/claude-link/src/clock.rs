//! The clock on the wall: local time as Windows knows it, with summer time.

use std::time::Duration;
use windows_sys::Win32::{
    Foundation::{FILETIME, SYSTEMTIME},
    Globalization::{GetTimeFormatEx, TIME_NOSECONDS},
    System::{
        SystemInformation::GetTickCount,
        Time::{
            FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTime,
            TzSpecificLocalTimeToSystemTime,
        },
    },
    UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO},
};

/// From 1601, where Windows begins to count, to 1970, in seconds.
const EPOCH: u64 = 11_644_473_600;
const TICKS: u64 = 10_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Local {
    pub year: u16,
    pub month: u16,
    pub day: u16,
    pub hour: u16,
    pub minute: u16,
    /// 0 is Sunday.
    pub weekday: u16,
}

/// The local time at so many seconds since 1970.
pub fn local(at: u64) -> Option<Local> {
    let ticks = at.checked_add(EPOCH)?.checked_mul(TICKS)?;
    let file = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let (mut utc, mut here) = (empty(), empty());
    // SAFETY: all pointers are to our own values; no time zone means the present one.
    let ok = unsafe {
        FileTimeToSystemTime(&file, &mut utc) != 0
            && SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut here) != 0
    };
    ok.then_some(Local {
        year: here.wYear,
        month: here.wMonth,
        day: here.wDay,
        hour: here.wHour,
        minute: here.wMinute,
        weekday: here.wDayOfWeek,
    })
}

/// The other way round. `None`: there is no such day or time.
pub fn at(time: Local) -> Option<u64> {
    let here = system(time);
    let mut utc = empty();
    let mut file = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
    // SAFETY: as above.
    let ok = unsafe {
        TzSpecificLocalTimeToSystemTime(std::ptr::null(), &here, &mut utc) != 0
            && SystemTimeToFileTime(&utc, &mut file) != 0
    };
    let ticks = u64::from(file.dwHighDateTime) << 32 | u64::from(file.dwLowDateTime);
    ok.then(|| (ticks / TICKS).checked_sub(EPOCH)).flatten()
}

/// Hour and minute as the owner has set it in Windows: `14:30` or `2:30 PM`.
pub fn shown(time: Local) -> String {
    let mut text = [0_u16; 80];
    // SAFETY: the buffer is as long as we say; no names mean the owner's own language and form.
    let len = unsafe {
        GetTimeFormatEx(
            std::ptr::null(),
            TIME_NOSECONDS,
            &system(time),
            std::ptr::null(),
            text.as_mut_ptr(),
            text.len() as i32,
        )
    };
    if len < 2 {
        return format!("{:02}:{:02}", time.hour, time.minute);
    }
    // Some languages have a narrow space there that our fonts don't know.
    String::from_utf16_lossy(&text[..len as usize - 1]).replace(['\u{202f}', '\u{a0}'], " ")
}

/// How long nobody has touched the mouse or the keyboard of this PC, in any program. Not known: no time at all.
pub fn untouched() -> Duration {
    let mut last = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    // SAFETY: the pointer is to our own value, and its size is said in it.
    let now = unsafe { (GetLastInputInfo(&mut last) != 0).then(|| GetTickCount()) };
    // The count begins again after 49 days.
    now.map_or(Duration::ZERO, |now| Duration::from_millis(now.wrapping_sub(last.dwTime).into()))
}

fn system(t: Local) -> SYSTEMTIME {
    SYSTEMTIME { wYear: t.year, wMonth: t.month, wDay: t.day, wHour: t.hour, wMinute: t.minute, ..empty() }
}

fn empty() -> SYSTEMTIME {
    SYSTEMTIME { wYear: 0, wMonth: 0, wDayOfWeek: 0, wDay: 0, wHour: 0, wMinute: 0, wSecond: 0, wMilliseconds: 0 }
}
