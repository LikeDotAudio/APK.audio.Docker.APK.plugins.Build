// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Docker RFC 3339 timestamps as epoch seconds.

/// Seconds since the epoch of a Docker timestamp (`2026-09-26T05:59:25.797540705Z`).
/// UTC only — Docker never says anything else. `None` for the zero time
/// (`0001-01-01T00:00:00Z`, a container never started) or anything unreadable.
pub(in crate::launcher) fn docker_time_secs(ts: &str) -> Option<u64> {
    let ts = ts.strip_suffix('Z')?;
    let (date, time) = ts.split_once('T')?;
    let mut d = date.splitn(3, '-').map(|x| x.parse::<i64>().ok());
    let (y, m, day) = (d.next()??, d.next()??, d.next()??);
    let mut t = time.split('.').next()?.splitn(3, ':').map(|x| x.parse::<i64>().ok());
    let (hh, mm, ss) = (t.next()??, t.next()??, t.next()??);
    if y < 1970 {
        return None;
    }
    // Howard Hinnant's days_from_civil.
    let y2 = if m <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    u64::try_from(days * 86400 + hh * 3600 + mm * 60 + ss).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn docker_times_read_as_epoch_seconds() {
        assert_eq!(docker_time_secs("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(docker_time_secs("2026-09-26T05:59:25.797540705Z"), Some(1790402365));
        assert_eq!(docker_time_secs("0001-01-01T00:00:00Z"), None);
        assert_eq!(docker_time_secs(""), None);
    }
}
