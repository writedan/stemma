use crate::*;
use pastey::paste;

impl Default for SimpleDate {
	fn default() -> Self {
		SimpleDate {
			year: 0,
			month: None,
			day: None,
			hour: None,
			minute: None,
			second: None,
			timezone: TimeZone::Local,
			approximate: false
		}
	}
}

//////////// SERDE TESTS ////////////

macro_rules! serde_tests {
    ($name:ident, $encoded:expr, $value:expr) => {
        paste! {
        	#[test]
        	fn [<$name _decode>]() {
        		let decoded: DateRepr = serde_plain::from_str($encoded).unwrap();
                assert_eq!($value, decoded); // assert the DateRepr is equivalent with what we expect
        	}

            #[test]
            fn [<$name _deserialize>]() {
                let decoded: DateRepr = serde_plain::from_str($encoded).unwrap();
                assert_eq!($encoded, decoded.encode().unwrap()); // assert the DateRepr re-encoded is equivalent to what was passed in
            }

            #[test]
            fn [<$name _encode>]() {
            	let encoded2 = serde_plain::to_string(&$value).unwrap();
                assert_eq!($encoded, encoded2); // ensure the produced DateRepr is equivalent with what we expect
            }

            #[test]
            fn [<$name _serialize>]() {
                let encoded2 = serde_plain::to_string(&$value).unwrap();
                let decoded: DateRepr = serde_plain::from_str(&encoded2).unwrap();
                assert_eq!($value, decoded); // ensure the DateRepr re-decoded is equivalent to what we passed in
            }
        }
    };
}

#[test]
fn test_serde_macro() {
	let d = simple_date!(2024, month=1, day=1, hour=1, minute=1, second=1, timezone=tz!(+1:01), approximate);
	assert_eq!(d, DateRepr::Simple(SimpleDate {
		year: 2024,
		month: Some(1),
		day: Some(1),
		hour: Some(1),
		minute: Some(1),
		second: Some(1),
		timezone: TimeZone::Offset { hours: 1, minutes: 1 },
		approximate: true
	}));
}

//// SIMPLE DATES ////

serde_tests!(
    test_simple_year,
    "+2024",
    simple_date!(2024)
);

serde_tests!(
	test_simple_ym,
	"+2024-01",
	simple_date!(2024, month = 1)
);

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
	simple_date!(2024, month = 1, day = 1, hour = 1, minute = 1, second = 1, approximate)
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
	simple_date!(2024, month = 1, day = 1, hour = 1, timezone=tz!(+23:59))
);

serde_tests!(
	test_simple_timezone_negative_offset,
	"+2024-01-01T01-23:59",
	simple_date!(2024, month = 1, day = 1, hour = 1, timezone=tz!(-23:59))
);

serde_tests!(
	test_simple_timezone_zero_offset,
	"+2024-01-01T01+00:00",
	simple_date!(2024, month = 1, day = 1, hour = 1, timezone=tz!(+00:00))
);

//// RANGES ////

//// RECURRENCES ////

//////////// INVALIDATION TESTS ////////////

macro_rules! serde_invalid_test {
    ($name:ident, $input:expr, $error_variant:path) => {
        paste! {
            #[test]
            fn [<$name>]() {
                let decoded: Result<DateRepr> = serde_plain::from_str($input)
                    .map_err(|e| $error_variant(e.to_string()));

                assert!(matches!(decoded, Err($error_variant(_))));
            }
        }
    };
}

serde_invalid_test!(test_invalid_year, "2024", DateError::YearLengthInvalid);
serde_invalid_test!(test_invalid_month, "+2024-1", DateError::MonthLengthInvalid);
serde_invalid_test!(test_invalid_day, "+2024-01-1", DateError::DayLengthInvalid);
serde_invalid_test!(test_invalid_hour, "+2024-01-01T1", DateError::HourLengthInvalid);
serde_invalid_test!(test_invalid_minute, "+2024-01-01T01:1", DateError::MinuteLengthInvalid);
serde_invalid_test!(test_invalid_second, "+2024-01-01T01:01:1", DateError::SecondLengthInvalid);
serde_invalid_test!(test_invalid_tz_hours, "+2024-01-01T01:01:01+1", DateError::TimezoneHoursLengthInvalid);
serde_invalid_test!(test_invalid_tz_minutes, "+2024-01-01T01:01:01+01:1", DateError::TimezoneMinutesLengthInvalid);
serde_invalid_test!(test_invalid_timezone, "+2024-01-01T01:01:01?01:01", DateError::InvalidTimezone);
serde_invalid_test!(test_negatize_zero_offset, "+2024-01-01T01-00:00", DateError::InvalidTimezone);
serde_invalid_test!(test_unexpected_trailing_input, "+2024-01-01T01:23:01+01:09hehehaha", DateError::UnexpectedTrailingInput);