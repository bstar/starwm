//! The clock on the bar: how the time and the date read.

use starwm::scheme::playtronics::Config;

const DAYS: [&str; 7] = ["SUN", "MON", "TUE", "WED", "THU", "FRI", "SAT"];
const MONTHS: [&str; 12] = ["JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC"];

/// A moment, as the clock needs it.
#[derive(Clone, Copy)]
pub struct At {
    pub year: i32,
    /// From 0.
    pub month: usize,
    pub day: i32,
    /// From Sunday, 0.
    pub weekday: usize,
    pub hour: i32,
    pub minute: i32,
    pub second: i32,
}

impl At {
    pub fn now() -> At {
        let mut tm: libc::tm = unsafe { std::mem::zeroed() };
        unsafe {
            let t = libc::time(std::ptr::null_mut());
            libc::localtime_r(&t, &mut tm);
        }
        At {
            year: tm.tm_year + 1900,
            month: tm.tm_mon.rem_euclid(12) as usize,
            day: tm.tm_mday,
            weekday: tm.tm_wday.rem_euclid(7) as usize,
            hour: tm.tm_hour,
            minute: tm.tm_min,
            second: tm.tm_sec,
        }
    }

    /// The time: `21:07`, `9:07 PM`, either with seconds.
    pub fn time(&self, hours12: bool, seconds: bool) -> String {
        let seconds = if seconds { format!(":{:02}", self.second) } else { String::new() };
        if hours12 {
            let hour = match self.hour % 12 {
                0 => 12,
                h => h,
            };
            format!("{hour}:{:02}{seconds} {}", self.minute, if self.hour < 12 { "AM" } else { "PM" })
        } else {
            format!("{:02}:{:02}{seconds}", self.hour, self.minute)
        }
    }

    /// The date, in one of the config's ways; nothing for `off`.
    pub fn date(&self, style: &str) -> String {
        match style {
            "off" => String::new(),
            "iso" => format!("{:04}-{:02}-{:02}", self.year, self.month + 1, self.day),
            "us" => format!("{} {} {:02}", DAYS[self.weekday], MONTHS[self.month], self.day),
            _ => format!("{} {:02} {}", DAYS[self.weekday], self.day, MONTHS[self.month]),
        }
    }

    /// The time and the date as the bar shows them.
    pub fn shown(&self, cfg: &Config) -> (String, String) {
        (self.time(cfg.hours12, cfg.seconds), self.date(&cfg.date))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(hour: i32) -> At {
        At { year: 2026, month: 11, day: 8, weekday: 2, hour, minute: 7, second: 5 }
    }

    #[test]
    fn twelve_hours_have_no_zero() {
        assert_eq!(at(0).time(true, false), "12:07 AM");
        assert_eq!(at(9).time(true, false), "9:07 AM");
        assert_eq!(at(12).time(true, false), "12:07 PM");
        assert_eq!(at(21).time(true, true), "9:07:05 PM");
        assert_eq!(at(9).time(false, false), "09:07");
        assert_eq!(at(21).time(false, true), "21:07:05");
    }

    #[test]
    fn the_date_reads_each_way() {
        assert_eq!(at(1).date("day"), "TUE 08 DEC");
        assert_eq!(at(1).date("us"), "TUE DEC 08");
        assert_eq!(at(1).date("iso"), "2026-12-08");
        assert_eq!(at(1).date("off"), "");
    }
}
