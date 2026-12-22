//! Dates, as 100 ns ticks since year 1 (as .NET counts them), in UTC.

use serde::{de, Deserialize, Deserializer, Serialize, Serializer};
use std::{fmt, str::FromStr};

const PER_SECOND: i64 = 10_000_000;
const PER_DAY: i64 = 86_400 * PER_SECOND;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Date(i64);

// Days since 0001-01-01 and back (Howard Hinnant's algorithms, shifted from 0000-03-01).
fn days(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 306
}

fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 306;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, doy - (153 * mp + 2) / 5 + 1)
}

fn valid_day(y: i64, m: i64, d: i64) -> bool {
    let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
    let last = match m {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => return false,
    };
    (1..=9999).contains(&y) && (1..=last).contains(&d)
}

impl Date {
    /// Midnight of a day.
    pub fn ymd(y: i64, m: i64, d: i64) -> Self {
        Self(days(y, m, d) * PER_DAY)
    }

    pub fn year(self) -> i64 {
        civil(self.0.div_euclid(PER_DAY)).0
    }

    /// The day as written, never converted between time zones.
    pub fn day(self) -> Day {
        Day(self.0.div_euclid(PER_DAY))
    }

    /// Now, from the system clock.
    pub fn now() -> Self {
        let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
        Self(days(1970, 1, 1) * PER_DAY + (since.as_nanos() / 100) as i64)
    }

    pub fn add_days(self, n: i64) -> Self {
        Self(self.0 + n * PER_DAY)
    }
}

/// A calendar day, counted from 0001-01-01 as .NET's DateOnly is.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Day(pub i64);

impl Day {
    /// A real day of the Gregorian calendar, or `None`.
    pub fn new(y: i64, m: i64, d: i64) -> Option<Self> {
        valid_day(y, m, d).then(|| Self(days(y, m, d)))
    }

    pub fn year(self) -> i64 {
        civil(self.0).0
    }

    pub fn add_years(self, n: i64) -> Self {
        let (y, m, d) = civil(self.0);
        Self::new(y + n, m, d).or_else(|| Self::new(y + n, 2, 28)).unwrap_or(self)
    }

    pub fn date(self) -> Date {
        Date(self.0 * PER_DAY)
    }
}

impl fmt::Display for Day {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (y, m, d) = civil(self.0);
        write!(f, "{y:04}-{m:02}-{d:02}")
    }
}

impl fmt::Debug for Day {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self}")
    }
}

impl Serialize for Day {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl FromStr for Date {
    type Err = ();

    /// `yyyy-MM-dd`, optionally with `THH:mm:ss`, a fraction, and `Z` or an offset. Without a zone it is UTC.
    fn from_str(s: &str) -> Result<Self, ()> {
        let num = |a: usize, b: usize| -> Result<i64, ()> {
            let t = s.get(a..b).ok_or(())?;
            if t.bytes().all(|c| c.is_ascii_digit()) { t.parse().map_err(drop) } else { Err(()) }
        };
        let at = |i: usize, c: u8| s.as_bytes().get(i) == Some(&c);
        let (y, m, d) = (num(0, 4)?, num(5, 7)?, num(8, 10)?);
        if !at(4, b'-') || !at(7, b'-') || !valid_day(y, m, d) {
            return Err(());
        }
        let mut ticks = days(y, m, d) * PER_DAY;
        if s.len() == 10 {
            return Ok(Self(ticks));
        }
        let (h, min, sec) = (num(11, 13)?, num(14, 16)?, num(17, 19)?);
        if !at(10, b'T') || !at(13, b':') || !at(16, b':') || h > 23 || min > 59 || sec > 59 {
            return Err(());
        }
        ticks += ((h * 60 + min) * 60 + sec) * PER_SECOND;
        let mut rest = s.get(19..).ok_or(())?;
        if let Some(fraction) = rest.strip_prefix('.') {
            let len = fraction.bytes().take_while(u8::is_ascii_digit).count();
            if len == 0 {
                return Err(());
            }
            ticks += format!("{:0<7}", &fraction[..len])[..7].parse::<i64>().map_err(drop)?;
            rest = &fraction[len..];
        }
        match rest.as_bytes() {
            [] | [b'Z'] => {}
            [sign @ (b'+' | b'-'), _, _, b':', _, _] => {
                let offset = rest[1..3].parse::<u8>().map_err(drop)? as i64 * 60 + rest[4..6].parse::<u8>().map_err(drop)? as i64;
                ticks -= if *sign == b'+' { offset } else { -offset } * 60 * PER_SECOND;
            }
            _ => return Err(()),
        }
        Ok(Self(ticks))
    }
}

impl fmt::Display for Date {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (y, m, d) = civil(self.0.div_euclid(PER_DAY));
        let t = self.0.rem_euclid(PER_DAY);
        let s = t / PER_SECOND;
        write!(f, "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{:07}Z", s / 3600, s / 60 % 60, s % 60, t % PER_SECOND)
    }
}

impl fmt::Debug for Date {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self}")
    }
}

impl Serialize for Date {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Date {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = String::deserialize(d)?;
        text.parse().map_err(|()| de::Error::custom("not a date"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_compares() {
        for s in ["0001-01-01T00:00:00.0000000Z", "2000-02-29T23:59:59.1234567Z", "1900-03-01T00:00:00.0000000Z", "9999-12-31T00:00:00.0000000Z", "2001-03-10T00:00:00.0000000Z"] {
            assert_eq!(s.parse::<Date>().unwrap().to_string(), s);
        }
        assert_eq!("2024-01-01".parse::<Date>(), Ok(Date::ymd(2024, 1, 1)));
        assert_eq!("2024-01-01T01:30:00+02:00".parse::<Date>().unwrap().to_string(), "2023-12-31T23:30:00.0000000Z");
        assert_eq!("2024-01-01T00:00:00.5".parse::<Date>().unwrap().to_string(), "2024-01-01T00:00:00.5000000Z");
        assert_eq!(Date::ymd(2023, 12, 31).add_days(1), Date::ymd(2024, 1, 1));
        assert_eq!(Date::ymd(2024, 2, 29).year(), 2024);
        // The day count agrees with walking the calendar.
        let mut d = Date::ymd(1896, 1, 1);
        for _ in 0..4000 {
            let next = d.add_days(1);
            assert_eq!(next.to_string().parse::<Date>(), Ok(next));
            assert!(next > d && next.to_string() > d.to_string());
            d = next;
        }
        for bad in ["", "2024", "2023-02-29", "2024-13-01", "2024-01-01T", "2024-01-01T25:00:00Z", "2024-01-01T00:00:00.Z", "2024-01-01T00:00:00+x1:00", "2024-01-01 00:00:00", "é024-01-01"] {
            assert!(bad.parse::<Date>().is_err(), "{bad}");
        }
    }
}
