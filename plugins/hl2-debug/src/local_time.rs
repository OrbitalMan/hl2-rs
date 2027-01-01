//! The player's clock on the wall. The standard library knows only the time since 1970, and the
//! system has the rules of the time zone.

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LocalTime {
    pub year: u16,
    pub month: u16,
    pub day: u16,
    pub hour: u16,
    pub minute: u16,
    pub second: u16,
    pub millisecond: u16,
}

impl LocalTime {
    /// From seconds since 1970; `None` where the system does not tell.
    pub fn of(unix: f64) -> Option<Self> {
        let milliseconds = (unix * 1000.) as i64;
        system::local(milliseconds.div_euclid(1000)).map(|time| Self {
            millisecond: milliseconds.rem_euclid(1000) as u16,
            ..time
        })
    }

    /// `31.12.26-23.59.08.042`: a folder's name on every system.
    pub fn name(&self) -> String {
        let Self {
            year,
            month,
            day,
            hour,
            minute,
            second,
            millisecond,
        } = self;
        let year = year % 100;
        format!("{day:02}.{month:02}.{year:02}-{hour:02}.{minute:02}.{second:02}.{millisecond:03}")
    }

    /// `2026-12-31 23:59:08`.
    pub fn text(&self) -> String {
        format!(
            "{}-{:02}-{:02} {:02}:{:02}:{:02}",
            self.year, self.month, self.day, self.hour, self.minute, self.second
        )
    }
}

#[cfg(all(unix, target_pointer_width = "64"))]
mod system {
    use super::LocalTime;
    use std::ffi::{c_char, c_int, c_long};

    /// `struct tm` of macOS and Linux.
    #[repr(C)]
    struct Tm {
        second: c_int,
        minute: c_int,
        hour: c_int,
        day: c_int,
        month: c_int,
        year: c_int,
        weekday: c_int,
        yearday: c_int,
        summer: c_int,
        offset: c_long,
        zone: *const c_char,
    }

    unsafe extern "C" {
        fn localtime_r(time: *const i64, tm: *mut Tm) -> *mut Tm;
    }

    pub fn local(seconds: i64) -> Option<LocalTime> {
        let mut tm = std::mem::MaybeUninit::<Tm>::zeroed();
        // SAFETY: both pointers are valid for the call; an all-zero `Tm` is a valid one.
        let tm = unsafe {
            if localtime_r(&seconds, tm.as_mut_ptr()).is_null() {
                return None;
            }
            tm.assume_init()
        };
        Some(LocalTime {
            year: (tm.year + 1900) as u16,
            month: (tm.month + 1) as u16,
            day: tm.day as u16,
            hour: tm.hour as u16,
            minute: tm.minute as u16,
            second: tm.second as u16,
            millisecond: 0,
        })
    }
}

#[cfg(windows)]
mod system {
    use super::LocalTime;

    /// `FILETIME`: 100 ns since 1601.
    #[repr(C)]
    #[derive(Default)]
    struct FileTime {
        low: u32,
        high: u32,
    }

    /// `SYSTEMTIME`.
    #[repr(C)]
    #[derive(Default)]
    struct SystemTime {
        year: u16,
        month: u16,
        weekday: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        millisecond: u16,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn FileTimeToLocalFileTime(utc: *const FileTime, local: *mut FileTime) -> i32;
        fn FileTimeToSystemTime(time: *const FileTime, parts: *mut SystemTime) -> i32;
    }

    pub fn local(seconds: i64) -> Option<LocalTime> {
        let ticks = u64::try_from(seconds.checked_add(11_644_473_600)?).ok()? * 10_000_000;
        let utc = FileTime {
            low: ticks as u32,
            high: (ticks >> 32) as u32,
        };
        let (mut local, mut parts) = (FileTime::default(), SystemTime::default());
        // SAFETY: all pointers are to values that live through the calls.
        let told = unsafe {
            FileTimeToLocalFileTime(&utc, &mut local) != 0
                && FileTimeToSystemTime(&local, &mut parts) != 0
        };
        told.then_some(LocalTime {
            year: parts.year,
            month: parts.month,
            day: parts.day,
            hour: parts.hour,
            minute: parts.minute,
            second: parts.second,
            millisecond: 0,
        })
    }
}

#[cfg(not(any(all(unix, target_pointer_width = "64"), windows)))]
mod system {
    pub fn local(_: i64) -> Option<super::LocalTime> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::LocalTime;

    #[test]
    fn the_names_sort_by_eye_and_fit_every_file_system() {
        let time = LocalTime {
            year: 2026,
            month: 12,
            day: 31,
            hour: 3,
            minute: 9,
            second: 8,
            millisecond: 42,
        };
        assert_eq!(time.name(), "31.12.26-03.09.08.042");
        assert_eq!(time.text(), "2026-12-31 03:09:08");
    }

    /// No zone is further from UTC than 14 hours, so the day before or after holds everywhere.
    #[cfg(any(unix, windows))]
    #[test]
    fn the_system_tells_the_time_of_its_zone() {
        // 2026-06-15 12:30:45.250 UTC.
        let time = LocalTime::of(1_781_526_645.25).unwrap();
        assert_eq!((time.year, time.month), (2026, 6));
        assert!((14..=16).contains(&time.day), "{time:?}");
        assert_eq!((time.second, time.millisecond), (45, 250));
    }
}
