//! The PC's current UTC offset (including daylight saving), for local-day and budget boundaries.

use windows::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};

/// `TIME_ZONE_ID_DAYLIGHT`: daylight saving time is in effect. `TIME_ZONE_ID_INVALID` is `u32::MAX`.
const TIME_ZONE_ID_DAYLIGHT: u32 = 2;
const TIME_ZONE_ID_INVALID: u32 = u32::MAX;

/// Seconds to add to UTC to get local time (positive east of Greenwich, for example +19800 in India).
pub fn local_offset_secs() -> i64 {
    let mut info = TIME_ZONE_INFORMATION::default();
    // SAFETY: `info` is a valid, writable TIME_ZONE_INFORMATION.
    let id = unsafe { GetTimeZoneInformation(&mut info) };
    if id == TIME_ZONE_ID_INVALID {
        return 0;
    }
    offset_from_bias(
        i64::from(info.Bias),
        i64::from(info.DaylightBias),
        id == TIME_ZONE_ID_DAYLIGHT,
    )
}

/// Windows reports minutes *west* of UTC (`UTC = local + bias`), so the offset is the negative.
fn offset_from_bias(bias_min: i64, daylight_bias_min: i64, daylight: bool) -> i64 {
    let total = bias_min + if daylight { daylight_bias_min } else { 0 };
    -total * 60
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bias_is_converted_to_an_east_positive_offset() {
        assert_eq!(offset_from_bias(-330, 0, false), 19_800, "India UTC+5:30");
        assert_eq!(offset_from_bias(0, 0, false), 0, "UTC");
        assert_eq!(
            offset_from_bias(300, 0, false),
            -18_000,
            "US Eastern standard UTC-5"
        );
        assert_eq!(
            offset_from_bias(300, -60, true),
            -14_400,
            "US Eastern daylight UTC-4"
        );
        assert_eq!(
            offset_from_bias(300, -60, false),
            -18_000,
            "daylight bias ignored outside DST"
        );
    }

    #[test]
    fn live_offset_is_a_valid_zone() {
        let o = local_offset_secs();
        assert!(
            (-14 * 3600..=14 * 3600).contains(&o),
            "offset {o} out of range"
        );
        assert_eq!(o % 900, 0, "zones are multiples of 15 minutes");
    }
}
