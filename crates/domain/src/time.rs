//! Points in time: [`Timestamp`], unix seconds. Most time columns store it as is; the
//! `created_at` and `updated_at` columns Laravel manages go through [`Stamp`].

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sqlx::{Decode, Encode, Postgres, Sqlite, Type, TypeInfo, ValueRef, encode::IsNull, error::BoxDynError};

/// Seconds since the unix epoch, UTC. Stored as `integer`: smaller and faster to compare
/// than text, and the same convention as the toolkit's tables.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, sqlx::Type, Serialize, Deserialize, laravel::Newtype,
)]
#[sqlx(transparent)]
#[serde(transparent)]
pub struct Timestamp(pub i64);

impl Timestamp {
    /// The current time from the system clock.
    pub fn now() -> Self {
        let secs = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        Self(i64::try_from(secs).unwrap_or(i64::MAX))
    }

    /// Unix seconds.
    pub fn secs(self) -> i64 {
        self.0
    }

    /// `self + d`, clamped instead of overflowing.
    #[must_use]
    pub fn plus(self, d: Duration) -> Self {
        Self(self.0.saturating_add(i64::try_from(d.as_secs()).unwrap_or(i64::MAX)))
    }

    /// `2026-11-30T05:45:55Z`: what JSON for the browser carries.
    pub fn to_rfc3339(self) -> String {
        let days = self.0.div_euclid(86_400);
        let secs = self.0.rem_euclid(86_400);
        let (y, m, d) = civil_from_days(days);
        format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", secs / 3600, secs % 3600 / 60, secs % 60)
    }

    /// `self - d`, clamped instead of overflowing.
    #[must_use]
    pub fn minus(self, d: Duration) -> Self {
        Self(self.0.saturating_sub(i64::try_from(d.as_secs()).unwrap_or(i64::MAX)))
    }
}

impl Serialize for Rfc3339 {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.0.to_rfc3339())
    }
}

/// A [`Timestamp`] that serializes as an RFC 3339 string, for page props.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ts_rs::TS)]
#[ts(type = "string", export, export_to = "scalars.ts")]
pub struct Rfc3339(pub Timestamp);

impl From<laravel::time::Timestamp> for Timestamp {
    /// Whole seconds: what a model read from a Laravel-managed column becomes.
    fn from(t: laravel::time::Timestamp) -> Self {
        Self(t.as_second())
    }
}

impl Timestamp {
    /// As Laravel's (Jiff's) timestamp, for a model column; clamped to Jiff's range.
    pub fn to_laravel(self) -> laravel::time::Timestamp {
        let secs = self.0.clamp(laravel::time::Timestamp::MIN.as_second(), laravel::time::Timestamp::MAX.as_second());
        laravel::time::Timestamp::from_second(secs).unwrap_or(laravel::time::Timestamp::UNIX_EPOCH)
    }
}

/// A [`Timestamp`] in a `created_at` or `updated_at` column, stored the way Laravel stores
/// a model's timestamps, so rows written by models and by raw SQL compare and sort alike:
///
/// - SQLite: text, `2026-11-30T05:45:55+00:00` (Laravel's format; it adds `.fff` or
///   `.ffffff` when there's a fraction, which still sorts right: `+` sorts before digits).
/// - Postgres: `timestamp(6) without time zone`, in UTC.
///
/// Bind `Stamp(now)` and read a `Stamp` (then `.0`) in raw SQL; models use Laravel's own
/// timestamp and convert with `Timestamp::from`. Fractions of a second are dropped on read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Stamp(pub Timestamp);

impl From<Stamp> for Timestamp {
    fn from(s: Stamp) -> Self {
        s.0
    }
}

impl Stamp {
    /// Laravel's SQLite text for this time (whole seconds, UTC).
    pub fn to_sqlite(self) -> String {
        let t = self.0.0;
        let (y, m, d) = civil_from_days(t.div_euclid(86_400));
        let s = t.rem_euclid(86_400);
        format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}+00:00", s / 3600, s % 3600 / 60, s % 60)
    }

    /// Read what SQLite holds: Laravel's text (`T` or a space between date and time, optional
    /// seconds and fraction, `Z` or `±hh:mm` or no offset for UTC), or unix seconds.
    pub fn from_sqlite(text: &str) -> Option<Self> {
        let b = text.as_bytes();
        let num = |r: std::ops::Range<usize>| -> Option<i64> {
            let part = b.get(r)?;
            part.iter().all(u8::is_ascii_digit).then(|| part.iter().fold(0, |n, c| n * 10 + i64::from(c - b'0')))
        };
        let (y, m, d) = (num(0..4)?, num(5..7)?, num(8..10)?);
        if b.get(4) != Some(&b'-') || b.get(7) != Some(&b'-') || !matches!(b.get(10), Some(b'T' | b' ')) {
            return None;
        }
        let (h, mi) = (num(11..13)?, num(14..16)?);
        if b.get(13) != Some(&b':') || !(1..=12).contains(&m) || !(1..=31).contains(&d) || h > 23 || mi > 59 {
            return None;
        }
        let mut i = 16;
        let mut sec = 0;
        if b.get(i) == Some(&b':') {
            sec = num(i + 1..i + 3)?;
            i += 3;
            if b.get(i) == Some(&b'.') {
                i += 1;
                let digits = b[i..].iter().take_while(|c| c.is_ascii_digit()).count();
                if digits == 0 {
                    return None;
                }
                i += digits;
            }
        }
        let offset = match b.get(i) {
            None => 0,
            Some(b'Z') if i + 1 == b.len() => 0,
            Some(sign @ (b'+' | b'-')) if i + 6 == b.len() && b[i + 3] == b':' => {
                let o = num(i + 1..i + 3)? * 3600 + num(i + 4..i + 6)? * 60;
                if *sign == b'+' { o } else { -o }
            }
            _ => return None,
        };
        let days = days_from_civil(y, u32::try_from(m).ok()?, u32::try_from(d).ok()?);
        Some(Self(Timestamp(days * 86_400 + h * 3600 + mi * 60 + sec - offset)))
    }

    /// The Postgres value: a UTC date and time without a zone.
    fn to_postgres(self) -> Result<time::PrimitiveDateTime, BoxDynError> {
        let t = time::OffsetDateTime::from_unix_timestamp(self.0.0)?;
        Ok(time::PrimitiveDateTime::new(t.date(), t.time()))
    }
}

impl Type<Sqlite> for Stamp {
    fn type_info() -> <Sqlite as sqlx::Database>::TypeInfo {
        <str as Type<Sqlite>>::type_info()
    }

    fn compatible(ty: &<Sqlite as sqlx::Database>::TypeInfo) -> bool {
        <str as Type<Sqlite>>::compatible(ty) || <i64 as Type<Sqlite>>::compatible(ty)
    }
}

impl<'q> Encode<'q, Sqlite> for Stamp {
    fn encode_by_ref(&self, buf: &mut <Sqlite as sqlx::Database>::ArgumentBuffer) -> Result<IsNull, BoxDynError> {
        <String as Encode<'q, Sqlite>>::encode(self.to_sqlite(), buf)
    }
}

impl<'r> Decode<'r, Sqlite> for Stamp {
    fn decode(value: <Sqlite as sqlx::Database>::ValueRef<'r>) -> Result<Self, BoxDynError> {
        if value.type_info().name() == "INTEGER" {
            return Ok(Self(Timestamp(<i64 as Decode<'r, Sqlite>>::decode(value)?)));
        }
        let text = <&str as Decode<'r, Sqlite>>::decode(value)?;
        Self::from_sqlite(text).ok_or_else(|| format!("invalid timestamp: {text:?}").into())
    }
}

impl Type<Postgres> for Stamp {
    fn type_info() -> <Postgres as sqlx::Database>::TypeInfo {
        <time::PrimitiveDateTime as Type<Postgres>>::type_info()
    }

    fn compatible(ty: &<Postgres as sqlx::Database>::TypeInfo) -> bool {
        <time::PrimitiveDateTime as Type<Postgres>>::compatible(ty)
    }
}

impl<'q> Encode<'q, Postgres> for Stamp {
    fn encode_by_ref(&self, buf: &mut <Postgres as sqlx::Database>::ArgumentBuffer) -> Result<IsNull, BoxDynError> {
        <time::PrimitiveDateTime as Encode<'q, Postgres>>::encode(self.to_postgres()?, buf)
    }
}

impl<'r> Decode<'r, Postgres> for Stamp {
    fn decode(value: <Postgres as sqlx::Database>::ValueRef<'r>) -> Result<Self, BoxDynError> {
        let t = <time::PrimitiveDateTime as Decode<'r, Postgres>>::decode(value)?.assume_utc();
        Ok(Self(Timestamp(t.unix_timestamp())))
    }
}

/// (year, month, day), proleptic Gregorian, to days since 1970-01-01. The inverse of
/// [`civil_from_days`].
fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = i64::from(if m > 2 { m - 3 } else { m + 9 });
    let doy = (153 * mp + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Days since 1970-01-01 to (year, month, day), proleptic Gregorian.
/// Howard Hinnant's `civil_from_days`: <https://howardhinnant.github.io/date_algorithms.html>.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = u32::try_from(doy - (153 * mp + 2) / 5 + 1).unwrap_or(1);
    let m = u32::try_from(if mp < 10 { mp + 3 } else { mp - 9 }).unwrap_or(1);
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc3339() {
        assert_eq!(Timestamp(0).to_rfc3339(), "1970-01-01T00:00:00Z");
        assert_eq!(Timestamp(951_782_400).to_rfc3339(), "2000-02-29T00:00:00Z");
        assert_eq!(Timestamp(1_796_017_555).to_rfc3339(), "2026-11-30T05:45:55Z");
        assert_eq!(Timestamp(-1).to_rfc3339(), "1969-12-31T23:59:59Z");
        assert_eq!(serde_json::to_string(&Rfc3339(Timestamp(0))).expect("json"), r#""1970-01-01T00:00:00Z""#);
    }

    #[test]
    fn stamps_in_laravels_sqlite_format() {
        for t in [0, 951_782_400, 1_796_017_555, -1, 4_102_444_800] {
            let s = Stamp(Timestamp(t));
            assert_eq!(Stamp::from_sqlite(&s.to_sqlite()), Some(s), "{}", s.to_sqlite());
        }
        assert_eq!(Stamp(Timestamp(1_796_017_555)).to_sqlite(), "2026-11-30T05:45:55+00:00");
        let at = Some(Stamp(Timestamp(1_796_017_555)));
        // What Laravel writes with a fraction, what SQLite's CURRENT_TIMESTAMP wrote, and offsets.
        assert_eq!(Stamp::from_sqlite("2026-11-30T05:45:55.123456+00:00"), at);
        assert_eq!(Stamp::from_sqlite("2026-11-30 05:45:55"), at);
        assert_eq!(Stamp::from_sqlite("2026-11-30T05:45:55Z"), at);
        assert_eq!(Stamp::from_sqlite("2026-11-30T07:45:55+02:00"), at);
        assert_eq!(Stamp::from_sqlite("2026-11-30T05:45+00:00"), Some(Stamp(Timestamp(1_796_017_500))));
        for bad in ["", "1796017555", "2026-11-30", "2026-13-30T05:45:55+00:00", "2026-11-30T05:45:55+0000", "x"] {
            assert_eq!(Stamp::from_sqlite(bad), None, "{bad}");
        }
        // Text order is time order, fractions included.
        let mut texts = [
            "2026-11-30T05:45:55.5+00:00",
            "2026-11-30T05:45:56+00:00",
            "2026-11-30T05:45:55+00:00",
            "2026-11-30T05:45:55.123+00:00",
        ];
        texts.sort_unstable();
        assert_eq!(texts[0], "2026-11-30T05:45:55+00:00");
        assert_eq!(texts[3], "2026-11-30T05:45:56+00:00");
    }

    #[test]
    fn laravel_timestamps() {
        let t = Timestamp(1_796_017_555);
        assert_eq!(Timestamp::from(t.to_laravel()), t);
        let max = laravel::time::Timestamp::MAX.as_second();
        assert_eq!(Timestamp::from(Timestamp(i64::MAX).to_laravel()), Timestamp(max));
    }

    #[test]
    fn arithmetic_saturates() {
        assert_eq!(Timestamp(10).plus(Duration::from_secs(5)), Timestamp(15));
        assert_eq!(Timestamp(10).minus(Duration::from_secs(15)), Timestamp(-5));
        assert_eq!(Timestamp(i64::MAX).plus(Duration::from_secs(1)), Timestamp(i64::MAX));
        assert!(Timestamp::now() > Timestamp(1_700_000_000));
    }
}
