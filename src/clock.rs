//! Wall-clock words the shell shows: local midnight, a time of day, a day.

pub(crate) fn local_midnight(wall: i64) -> i64 {
    let offset = crate::runtime::local_offset(wall);
    (wall + offset).div_euclid(86_400) * 86_400 - offset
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
    use super::{day_and_second, local_day, local_midnight, second_of_day, time_of_day};

    #[test]
    fn a_time_reads_as_the_clock_on_the_wall_shows_it() {
        let now = local_midnight(1_790_121_600) + 12 * 3_600;
        assert_eq!(time_of_day(now + 3 * 60), "12:03");
        assert_eq!(second_of_day(now + 3 * 60 + 7), "12:03:07");
        assert_eq!(
            day_and_second(now),
            format!("{} 12:00:00", &local_day(now)[5..])
        );
        assert!(local_day(now).starts_with("2026-09-2"));
    }
}
