use crate::*;
use pastey::paste;
use pretty_assertions::{assert_eq};

//////////// SERDE TESTS ////////////

macro_rules! unwrap_with_chain {
    ($result:expr) => {
        match $result {
            Ok(v) => v,
            Err(e) => {
                let mut msg = format!("{}", e);
                let mut source = std::error::Error::source(&e);
                while let Some(err) = source {
                    msg.push_str(&format!("\n -> {}", err));
                    source = std::error::Error::source(err);
                }
                panic!("{}", msg)
            }
        }
    };
}

macro_rules! unwrap_decode {
    ($encoded:expr) => {
        match serde_plain::from_str($encoded) {
            Ok(v) => v,
            Err(_) => {
                // Serde failed, now use decode_date to get the full error chain
                unwrap_with_chain!(decode_date($encoded))
            }
        }
    };
}

macro_rules! serde_tests {
    ($name:ident, $encoded:expr, $value:expr) => {
        paste! {
            #[test]
            fn [<$name _decode>]() {
                let decoded: DateRepr = unwrap_decode!($encoded);
                assert_eq!($value, decoded); // assert the DateRepr is equivalent with what we expect
            }

            #[test]
            fn [<$name _deserialize>]() {
                let decoded: DateRepr = unwrap_decode!($encoded);
                let re_encoded = unwrap_with_chain!(decoded.encode());
                assert_eq!($encoded, re_encoded); // assert the DateRepr re-encoded is equivalent to what was passed in
            }

            #[test]
            fn [<$name _encode>]() {
                let encoded2 = unwrap_with_chain!(serde_plain::to_string(&$value));
                assert_eq!($encoded, encoded2); // ensure the produced DateRepr is equivalent with what we expect
            }

            #[test]
            fn [<$name _serialize>]() {
                let encoded2 = unwrap_with_chain!(serde_plain::to_string(&$value));
                let decoded: DateRepr = unwrap_decode!(&encoded2);
                assert_eq!($value, decoded); // ensure the DateRepr re-decoded is equivalent to what we passed in
            }
        }
    };
}

#[test]
fn test_simple_date_macro() {
    let d = simple_date!(
        2024,
        month = 1,
        day = 1,
        hour = 1,
        minute = 1,
        second = 1,
        timezone = tz!(+1:01),
        approximate
    );
    assert_eq!(
        d,
        DateRepr::Simple(SimpleDate {
            year: 2024,
            month: Some(1),
            day: Some(1),
            hour: Some(1),
            minute: Some(1),
            second: Some(1),
            timezone: TimeZone::Offset {
                hours: 1,
                minutes: 1
            },
            approximate: true
        })
    );
}

#[test]
fn test_duration_macro() {
    let d = duration!(
        years = 1,
        months = 1,
        days = 1,
        hours = 1,
        minutes = 1,
        seconds = 1
    );
    assert_eq!(
        d,
        Duration {
            years: Some(1),
            months: Some(1),
            days: Some(1),
            hours: Some(1),
            minutes: Some(1),
            seconds: Some(1)
        }
    );
}

//// SIMPLE DATES ////

serde_tests!(test_simple_year, "+2024", simple_date!(2024));

serde_tests!(test_simple_ym, "+2024-01", simple_date!(2024, month = 1));

serde_tests!(
    test_simple_ymd,
    "+2024-01-01",
    simple_date!(2024, month = 1, day = 1)
);

serde_tests!(
    test_simple_ymdh,
    "+2024-01-01T01",
    simple_date!(2024, month = 1, day = 1, hour = 1)
);

serde_tests!(
    test_simple_ymdhm,
    "+2024-01-01T01:01",
    simple_date!(2024, month = 1, day = 1, hour = 1, minute = 1)
);

serde_tests!(
    test_simple_ymdhms,
    "+2024-01-01T01:01:01",
    simple_date!(2024, month = 1, day = 1, hour = 1, minute = 1, second = 1)
);

serde_tests!(
    test_simple_ymdhms_approximate,
    "A+2024-01-01T01:01:01",
    simple_date!(
        2024,
        month = 1,
        day = 1,
        hour = 1,
        minute = 1,
        second = 1,
        approximate
    )
);

serde_tests!(
    test_simple_timezone_utc,
    "+2024-01-01T01Z",
    simple_date!(2024, month = 1, day = 1, hour = 1, timezone = tz!(utc))
);

serde_tests!(
    test_simple_timezone_local,
    "+2024-01-01T01",
    simple_date!(2024, month = 1, day = 1, hour = 1, timezone = tz!(local))
);

serde_tests!(
    test_simple_timezone_offset,
    "+2024-01-01T01+23:59",
    simple_date!(2024, month = 1, day = 1, hour = 1, timezone = tz!(+23:59))
);

serde_tests!(
    test_simple_timezone_negative_offset,
    "+2024-01-01T01-23:59",
    simple_date!(2024, month = 1, day = 1, hour = 1, timezone = tz!(-23:59))
);

serde_tests!(
    test_simple_timezone_zero_offset,
    "+2024-01-01T01+00:00",
    simple_date!(2024, month = 1, day = 1, hour = 1, timezone = tz!(+00:00))
);

// verifications

serde_tests!(
    test_simple_leap_day,
    "+2020-02-29",
    simple_date!(2020, month = 2, day = 29)
);

serde_tests!(
    test_leap_year_2000,
    "+2000-02-29",
    simple_date!(2000, month = 2, day = 29)
);

serde_tests!(
    test_month_30_days,
    "+2024-04-30",
    simple_date!(2024, month = 4, day = 30)
);

//// RANGES ////

serde_tests!(
    test_closed_range_with_year_duration,
    "+2024/P12Y",
    date_range!(start = simple_date!(2024), duration = duration!(years = 12))
);

serde_tests!(
    test_closed_range_with_month_duration,
    "+2024/P1M",
    date_range!(start = simple_date!(2024), duration = duration!(months = 1))
);

serde_tests!(
    test_closed_range_with_day_duration,
    "+2024/P1D",
    date_range!(start = simple_date!(2024), duration = duration!(days = 1))
);

serde_tests!(
    test_closed_range_with_hour_duration,
    "+2024/PT1H",
    date_range!(start = simple_date!(2024), duration = duration!(hours = 1))
);

serde_tests!(
    test_closed_range_with_minute_duration,
    "+2024/PT1M",
    date_range!(
        start = simple_date!(2024),
        duration = duration!(minutes = 1)
    )
);

serde_tests!(
    test_closed_range_with_second_duration,
    "+2024/PT1S",
    date_range!(
        start = simple_date!(2024),
        duration = duration!(seconds = 1)
    )
);

serde_tests!(
    test_open_range_with_start,
    "+2024/",
    date_range!(start = simple_date!(2024))
);

serde_tests!(
    test_open_range_with_end,
    "/+2024",
    date_range!(end = simple_date!(2024))
);

serde_tests!(
    test_closed_range_with_date,
    "+2024/+2025",
    date_range!(start = simple_date!(2024), end = simple_date!(2025))
);

//// RECURRENCES ////

serde_tests!(
    test_simple_recurring_date_no_count,
    "R/+2024/P1Y",
    recurring_date!(anchor = simple_date!(2024), interval = duration!(years = 1))
);

serde_tests!(
    test_simple_recurring_date_with_count,
    "R1/+2024/P1Y",
    recurring_date!(
        count = 1,
        anchor = simple_date!(2024),
        interval = duration!(years = 1)
    )
);

serde_tests!(
    test_range_recurring_date_no_count,
    "R/+2024/+2025/P1Y",
    recurring_date!(
        anchor = date_range!(start = simple_date!(2024), end = simple_date!(2025)),
        interval = duration!(years = 1)
    )
);

serde_tests!(
    test_range_recurring_date_with_count,
    "R1/+2024/+2025/P1Y",
    recurring_date!(
        count = 1,
        anchor = date_range!(start = simple_date!(2024), end = simple_date!(2025)),
        interval = duration!(years = 1)
    )
);

//////////// INVALIDATION TESTS ////////////

macro_rules! serde_invalid_test {
    ($name:ident, $input:expr, $error_variant:pat) => {
        paste! {
            #[test]
            fn [<$name>]() {
                let decoded: Result<DateRepr> = decode_date($input);

                fn check_inner(e: &DateError) -> bool {
                    match e {
                        $error_variant => true,
                        DateError::DateParseError(_, inner)
                        | DateError::DateValidationError(_, inner)
                        | DateError::ClosedDateRangeDurationError(inner)
                        | DateError::RecurrenceAnchorError(inner)
                        | DateError::DateRangeDecodeError(inner)
                        | DateError::RecurrenceIntervalError(inner)
                        	=> check_inner(inner),
                        _ => false,
                    }
                }

                match &decoded {
                    Err(e) if check_inner(e) => { /* ok */ }
                    Err(e) => panic!("Expected error `{}` but got `{:#?}`", stringify!($error_variant), e),
                    Ok(v) => panic!("Expected error `{}` but decoding succeeded: {:#?}", stringify!($error_variant), v),
                }
            }
        }
    };
}

serde_invalid_test!(
    test_invalid_year_length,
    "2024",
    DateError::YearLengthInvalid(_)
);
serde_invalid_test!(
    test_invalid_month_length,
    "+2024-1",
    DateError::MonthLengthInvalid(_)
);
serde_invalid_test!(
    test_invalid_day_length,
    "+2024-01-1",
    DateError::DayLengthInvalid(_)
);
serde_invalid_test!(
    test_invalid_hour_length,
    "+2024-01-01T1",
    DateError::HourLengthInvalid(_)
);
serde_invalid_test!(
    test_invalid_minute_length,
    "+2024-01-01T01:1",
    DateError::MinuteLengthInvalid(_)
);
serde_invalid_test!(
    test_invalid_second_length,
    "+2024-01-01T01:01:1",
    DateError::SecondLengthInvalid(_)
);
serde_invalid_test!(
    test_invalid_tz_hours_length,
    "+2024-01-01T01:01:01+1",
    DateError::TimezoneHoursLengthInvalid(_)
);
serde_invalid_test!(
    test_invalid_tz_minutes_length,
    "+2024-01-01T01:01:01+01:1",
    DateError::TimezoneMinutesLengthInvalid(_)
);
serde_invalid_test!(
    test_invalid_timezone_symbol,
    "+2024-01-01T01:01:01?01:01",
    DateError::InvalidTimezone(_)
);
serde_invalid_test!(
    test_negatize_zero_offset,
    "+2024-01-01T01-00:00",
    DateError::InvalidTimezone(_)
);
serde_invalid_test!(
    test_unexpected_trailing_input,
    "+2024-01-01T01:23:01+01:09hehehaha",
    DateError::UnexpectedTrailingInput(_)
);
serde_invalid_test!(
    test_invalid_duration_date_designator,
    "+2024/P12S",
    DateError::InvalidDateDesignator(_)
);
serde_invalid_test!(
    test_invalid_duration_time_designator,
    "+2024/PT5Y",
    DateError::InvalidTimeDesignator(_)
);
serde_invalid_test!(
    test_invalid_duration_date_designator_empty,
    "+2024/PY",
    DateError::DateDesignatorOnEmptyValue(_)
);
serde_invalid_test!(
    test_invalid_duration_time_designator_empty,
    "+2024/PTS",
    DateError::TimeDesignatorOnEmptyValue(_)
);
serde_invalid_test!(
    test_invalid_empty_duration,
    "+2024/P",
    DateError::EmptyDuration
);
serde_invalid_test!(
    test_invalid_duration_must_start_with_p,
    "R/+2024/+P1Y",
    DateError::DurationMustStartWithP
);
serde_invalid_test!(
    test_invalid_range_too_many_parts,
    "+2024/+2025/+2026",
    DateError::InvalidDateRangeParts(_)
);
serde_invalid_test!(
    test_invalid_empty_date_range,
    "/",
    DateError::EmptyDateRange
);
serde_invalid_test!(
    test_invalid_recurring_date_too_many_parts,
    "R/+2024",
    DateError::InvalidRecurringParts(_)
);
serde_invalid_test!(
    test_invalid_calendar_date_feb_29,
    "+2021-02-29",
    DateError::InvalidCalendarDate(_, _, _)
);
serde_invalid_test!(
    test_invalid_leap_year_1900,
    "+1900-02-29",
    DateError::InvalidCalendarDate(_, _, _)
);
serde_invalid_test!(
    test_invalid_no_year_zero,
    "+0000",
    DateError::YearZeroDoesNotExist
);
serde_invalid_test!(test_invald_month, "+2024-00", DateError::InvalidMonth(_));
serde_invalid_test!(test_invalid_date, "+2025-01-00", DateError::InvalidDay(_));
serde_invalid_test!(
    test_invalid_hour,
    "+2025-01-01T24",
    DateError::InvalidHour(_)
);
serde_invalid_test!(
    test_invalid_minute,
    "+2025-01-01T00:61",
    DateError::InvalidMinute(_)
);
serde_invalid_test!(
    test_invalid_second,
    "+2025-01-01T00:00:61",
    DateError::InvalidSecond(_)
);
serde_invalid_test!(
    test_invalid_tz_hour_offset,
    "+2025-01-01T00:00:00+24:00",
    DateError::InvalidTimezoneHourOffset(_)
);
serde_invalid_test!(
    test_invalid_tz_minute_offset,
    "+2025-01-01T00:00:00+00:61",
    DateError::InvalidTimezoneMinuteOffset(_)
);

//// OTHER ////

// #[test]
// #[no_panic::no_panic]
// fn ensure_no_panic() {
// 	decode_date("+2025");
// }
