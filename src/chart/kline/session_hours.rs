//! Daily session windows (e.g. the US cash session) resolved in the
//! market's local time, so profiles follow daylight-saving changes.

use chrono::{NaiveDate, NaiveDateTime, TimeZone, Utc};
use chrono_tz::Tz;
use data::chart::kline::{SessionHours, SessionTimezone};

fn tz(timezone: SessionTimezone) -> Tz {
    match timezone {
        SessionTimezone::Utc => chrono_tz::UTC,
        SessionTimezone::NewYork => chrono_tz::America::New_York,
        SessionTimezone::Chicago => chrono_tz::America::Chicago,
        SessionTimezone::London => chrono_tz::Europe::London,
        SessionTimezone::Paris => chrono_tz::Europe::Paris,
        SessionTimezone::Mauritius => chrono_tz::Indian::Mauritius,
    }
}

fn local_to_utc_ms(tz: Tz, local: NaiveDateTime) -> Option<u64> {
    let utc = tz.from_local_datetime(&local).earliest()?;
    u64::try_from(utc.timestamp_millis()).ok()
}

fn local_at(date: NaiveDate, minute_of_day: u16) -> Option<NaiveDateTime> {
    let minute = u32::from(minute_of_day % SessionHours::MINUTES_PER_DAY);
    date.and_hms_opt(minute / 60, minute % 60, 0)
}

/// The `[open, close)` window, in UTC milliseconds, of the session that opens
/// on the given local date.
fn window_opening_on(hours: SessionHours, tz: Tz, date: NaiveDate) -> Option<(u64, u64)> {
    let open = local_to_utc_ms(tz, local_at(date, hours.start_minute)?)?;
    let overnight = hours.end_minute % SessionHours::MINUTES_PER_DAY
        <= hours.start_minute % SessionHours::MINUTES_PER_DAY;
    let close_date = if overnight { date.succ_opt()? } else { date };
    // A close inside a DST gap does not exist locally; fall back to the
    // nominal duration from the open.
    let close = local_at(close_date, hours.end_minute)
        .and_then(|local| local_to_utc_ms(tz, local))
        .unwrap_or_else(|| open + u64::from(hours.duration_minutes()) * 60_000);
    Some((open, close))
}

fn local_date(tz: Tz, timestamp_ms: u64) -> Option<NaiveDate> {
    let utc = Utc
        .timestamp_millis_opt(i64::try_from(timestamp_ms).ok()?)
        .single()?;
    Some(utc.with_timezone(&tz).date_naive())
}

/// The session window containing `timestamp_ms`, or `None` outside session.
pub(super) fn window_containing(hours: SessionHours, timestamp_ms: u64) -> Option<(u64, u64)> {
    let tz = tz(hours.timezone);
    let today = local_date(tz, timestamp_ms)?;
    [Some(today), today.pred_opt()]
        .into_iter()
        .flatten()
        .filter_map(|date| window_opening_on(hours, tz, date))
        .find(|&(open, close)| open <= timestamp_ms && timestamp_ms < close)
}

/// The latest session open at or before `timestamp_ms`. Used to extend data
/// requests so the first visible session is complete.
pub(super) fn latest_open_at_or_before(hours: SessionHours, timestamp_ms: u64) -> u64 {
    let tz = tz(hours.timezone);
    let Some(today) = local_date(tz, timestamp_ms) else {
        return timestamp_ms;
    };
    (0..=7)
        .filter_map(|days_back| today.checked_sub_days(chrono::Days::new(days_back)))
        .filter_map(|date| window_opening_on(hours, tz, date))
        .map(|(open, _)| open)
        .find(|&open| open <= timestamp_ms)
        .unwrap_or(timestamp_ms)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utc_ms(y: i32, m: u32, d: u32, h: u32, min: u32) -> u64 {
        Utc.with_ymd_and_hms(y, m, d, h, min, 0)
            .unwrap()
            .timestamp_millis() as u64
    }

    fn us_cash() -> SessionHours {
        SessionHours {
            enabled: true,
            ..SessionHours::default()
        }
    }

    #[test]
    fn us_cash_session_follows_new_york_daylight_saving() {
        // Winter (EST, UTC-5): 09:30–16:00 NY is 14:30–21:00 UTC.
        assert_eq!(
            window_containing(us_cash(), utc_ms(2026, 1, 15, 15, 0)),
            Some((utc_ms(2026, 1, 15, 14, 30), utc_ms(2026, 1, 15, 21, 0)))
        );
        // Summer (EDT, UTC-4): 13:30–20:00 UTC.
        assert_eq!(
            window_containing(us_cash(), utc_ms(2026, 7, 15, 15, 0)),
            Some((utc_ms(2026, 7, 15, 13, 30), utc_ms(2026, 7, 15, 20, 0)))
        );
    }

    #[test]
    fn timestamps_outside_the_session_have_no_window() {
        assert_eq!(
            window_containing(us_cash(), utc_ms(2026, 1, 15, 14, 29)),
            None
        );
        // The close is exclusive.
        assert_eq!(
            window_containing(us_cash(), utc_ms(2026, 1, 15, 21, 0)),
            None
        );
        assert_eq!(
            window_containing(us_cash(), utc_ms(2026, 1, 15, 3, 0)),
            None
        );
    }

    #[test]
    fn overnight_sessions_span_midnight() {
        // 18:00–09:00 London, checked in winter (GMT = UTC).
        let hours = SessionHours {
            enabled: true,
            start_minute: 18 * 60,
            end_minute: 9 * 60,
            timezone: SessionTimezone::London,
        };
        let expected = Some((utc_ms(2026, 1, 15, 18, 0), utc_ms(2026, 1, 16, 9, 0)));
        assert_eq!(
            window_containing(hours, utc_ms(2026, 1, 15, 23, 0)),
            expected
        );
        assert_eq!(
            window_containing(hours, utc_ms(2026, 1, 16, 8, 59)),
            expected
        );
        assert_eq!(window_containing(hours, utc_ms(2026, 1, 16, 12, 0)), None);
    }

    #[test]
    fn latest_open_finds_the_current_or_previous_session() {
        assert_eq!(
            latest_open_at_or_before(us_cash(), utc_ms(2026, 1, 15, 18, 0)),
            utc_ms(2026, 1, 15, 14, 30)
        );
        // Before today's open, the previous day's open is used.
        assert_eq!(
            latest_open_at_or_before(us_cash(), utc_ms(2026, 1, 15, 10, 0)),
            utc_ms(2026, 1, 14, 14, 30)
        );
    }

    #[test]
    fn duration_handles_regular_and_overnight_sessions() {
        assert_eq!(us_cash().duration_minutes(), 390);
        let overnight = SessionHours {
            start_minute: 18 * 60,
            end_minute: 9 * 60,
            ..us_cash()
        };
        assert_eq!(overnight.duration_minutes(), 15 * 60);
    }
}
