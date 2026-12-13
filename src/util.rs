use std::time::Duration;

pub fn millis_from_secs(value: f64) -> u64 {
    Duration::try_from_secs_f64(value).map_or(0, |duration| {
        u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
    })
}
