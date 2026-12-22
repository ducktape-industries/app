//! Wall-clock words the shell shows: local midnight, a notice's short age, a time of day.

pub(crate) fn local_midnight(wall: i64) -> i64 {
    let offset = crate::runtime::local_offset(wall);
    (wall + offset).div_euclid(86_400) * 86_400 - offset
}

pub(crate) fn compact_notification_age(at: i64, now: i64) -> String {
    let seconds = (now - at).max(0);
    match seconds {
        ..60 => "now".into(),
        60..3_600 => format!("{}m", seconds / 60),
        _ if at >= local_midnight(now) => format!("{}h", seconds / 3_600),
        _ if at >= local_midnight(now) - 86_400 => "Yesterday".into(),
        _ => format!("{}d", seconds / 86_400),
    }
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
        compact_notification_age, day_and_second, local_day, local_midnight, second_of_day,
        time_of_day,
    };

    #[test]
    fn times_read_short() {
        let now = local_midnight(1_790_121_600) + 12 * 3_600;
        assert_eq!(compact_notification_age(now - 5, now), "now");
        assert_eq!(compact_notification_age(now - 14 * 60, now), "14m");
        assert_eq!(compact_notification_age(now - 2 * 3_600, now), "2h");
        assert_eq!(compact_notification_age(now - 20 * 3_600, now), "Yesterday");
        assert_eq!(compact_notification_age(now - 4 * 86_400, now), "4d");
        assert_eq!(time_of_day(now + 3 * 60), "12:03");
        assert_eq!(second_of_day(now + 3 * 60 + 7), "12:03:07");
        assert_eq!(
            day_and_second(now),
            format!("{} 12:00:00", &local_day(now)[5..])
        );
        assert!(local_day(now).starts_with("2026-09-2"));
    }
}
