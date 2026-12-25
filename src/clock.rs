//! Wall-clock words the shell shows: local midnight, a notice's short age, a time of day.

use ducktape_host::locale::{Tongue, Words};

pub(crate) fn local_midnight(wall: i64) -> i64 {
    let offset = crate::runtime::local_offset(wall);
    (wall + offset).div_euclid(86_400) * 86_400 - offset
}

enum Age {
    Now,
    Minutes(i64),
    Hours(i64),
    Yesterday,
    Days(i64),
}

fn age(at: i64, now: i64) -> Age {
    let seconds = (now - at).max(0);
    match seconds {
        ..60 => Age::Now,
        60..3_600 => Age::Minutes(seconds / 60),
        _ if at >= local_midnight(now) => Age::Hours(seconds / 3_600),
        _ if at >= local_midnight(now) - 86_400 => Age::Yesterday,
        _ => Age::Days(seconds / 86_400),
    }
}

pub(crate) fn compact_notification_age(at: i64, now: i64, t: Tongue) -> Words {
    let counted = |count: i64, english: &str, korean: &str| {
        t.says(format!("{count}{english}"), format!("{count}{korean}"))
    };
    match age(at, now) {
        Age::Now => t.says("now", "방금"),
        Age::Minutes(count) => counted(count, "m", "분"),
        Age::Hours(count) => counted(count, "h", "시간"),
        Age::Yesterday => t.says("Yesterday", "어제"),
        Age::Days(count) => counted(count, "d", "일"),
    }
}

/// [`compact_notification_age`] as it is said aloud: `5m` is read as five metres.
pub(crate) fn spoken_notification_age(at: i64, now: i64, t: Tongue) -> Words {
    let counted = |count: i64, one: &str, korean: &str| {
        let ago = match count {
            1 => format!("1 {one} ago"),
            _ => format!("{count} {one}s ago"),
        };
        t.says(ago, format!("{count}{korean} 전"))
    };
    match age(at, now) {
        Age::Now => t.says("now", "방금"),
        Age::Minutes(count) => counted(count, "minute", "분"),
        Age::Hours(count) => counted(count, "hour", "시간"),
        Age::Yesterday => t.says("Yesterday", "어제"),
        Age::Days(count) => counted(count, "day", "일"),
    }
}

/// Seconds from `now` until the words an age is shown in are due to change.
pub(crate) fn compact_notification_age_stands_for(at: i64, now: i64) -> i64 {
    let seconds = (now - at).max(0);
    let today = local_midnight(now);
    let word = match seconds {
        ..3_600 => 60 - seconds % 60,
        _ if at >= today => 3_600 - seconds % 3_600,
        _ => 86_400 - seconds % 86_400,
    };
    word.min(today + 86_400 - now)
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn time_of_day(wall: i64) -> String {
    let since = wall - local_midnight(wall);
    format!("{:02}:{:02}", since / 3_600, since % 3_600 / 60)
}

pub(crate) fn second_of_day(wall: i64) -> String {
    let since = wall - local_midnight(wall);
    let (hour, minute, second) = (since / 3_600, since % 3_600 / 60, since % 60);
    format!("{hour:02}:{minute:02}:{second:02}")
}

/// `12-21 14:33:19`.
pub(crate) fn day_and_second(wall: i64) -> String {
    let (_, month, day) = local_civil(wall);
    format!("{month:02}-{day:02} {}", second_of_day(wall))
}

/// `2026-12-21`.
pub(crate) fn local_day(wall: i64) -> String {
    let (year, month, day) = local_civil(wall);
    format!("{year}-{month:02}-{day:02}")
}

fn local_civil(wall: i64) -> (i64, i64, i64) {
    let local = wall + crate::runtime::local_offset(wall);
    crate::runtime::civil(u64::try_from(local).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::{
        Tongue, compact_notification_age, compact_notification_age_stands_for, day_and_second,
        local_day, local_midnight, second_of_day, spoken_notification_age, time_of_day,
    };

    #[test]
    fn times_are_said_in_full() {
        let now = local_midnight(1_790_121_600) + 12 * 3_600;
        let ago = |seconds: i64, t| spoken_notification_age(now - seconds, now, t).to_string();
        for (seconds, english, korean) in [
            (5, "now", "방금"),
            (60, "1 minute ago", "1분 전"),
            (14 * 60, "14 minutes ago", "14분 전"),
            (3_600, "1 hour ago", "1시간 전"),
            (2 * 3_600, "2 hours ago", "2시간 전"),
            (20 * 3_600, "Yesterday", "어제"),
            (72 * 3_600, "3 days ago", "3일 전"),
        ] {
            assert_eq!(ago(seconds, Tongue::English), english);
            assert_eq!(ago(seconds, Tongue::Korean), korean);
        }
    }

    #[test]
    fn times_read_short() {
        let now = local_midnight(1_790_121_600) + 12 * 3_600;
        assert_eq!(
            compact_notification_age(now - 5, now, Tongue::English),
            "now"
        );
        assert_eq!(
            compact_notification_age(now - 14 * 60, now, Tongue::English),
            "14m"
        );
        assert_eq!(
            compact_notification_age(now - 2 * 3_600, now, Tongue::English),
            "2h"
        );
        assert_eq!(
            compact_notification_age(now - 20 * 3_600, now, Tongue::English),
            "Yesterday"
        );
        assert_eq!(
            compact_notification_age(now - 4 * 86_400, now, Tongue::English),
            "4d"
        );
        let korean = |ago: i64| compact_notification_age(now - ago, now, Tongue::Korean);
        assert_eq!(korean(5), "방금");
        assert_eq!(korean(14 * 60), "14분");
        assert_eq!(korean(20 * 3_600), "어제");
        assert_eq!(time_of_day(now + 3 * 60), "12:03");
        assert_eq!(second_of_day(now + 3 * 60 + 7), "12:03:07");
        assert_eq!(
            day_and_second(now),
            format!("{} 12:00:00", &local_day(now)[5..])
        );
        assert!(local_day(now).starts_with("2026-09-2"));
    }

    #[test]
    fn an_age_stands_until_its_words_are_due_to_change() {
        let now = local_midnight(1_790_121_600) + 12 * 3_600;
        for (ago, stands) in [
            (5, 55),
            (14 * 60 + 20, 40),
            (2 * 3_600 + 10, 3_590),
            (20 * 3_600, 4 * 3_600),
            (4 * 86_400, 12 * 3_600),
        ] {
            let at = now - ago;
            assert_eq!(
                compact_notification_age_stands_for(at, now),
                stands,
                "{ago}"
            );
            assert_eq!(
                compact_notification_age(at, now, Tongue::English),
                compact_notification_age(at, now + stands - 1, Tongue::English),
                "{ago}: the words changed while they were to stand"
            );
        }
    }
}
