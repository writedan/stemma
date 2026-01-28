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
			timezone: None,
			approximate: false
		}
	}
}

macro_rules! simple_date {
    ($year:expr $(, $($tail:tt)* )?) => {{
        let mut date = SimpleDate {
            year: $year,
            ..Default::default()
        };

        simple_date!(@process date $($($tail)*)? );

        DateRepr::Simple(date)
    }};

    (@process $date:ident $field:ident = $val:expr $(, $($rest:tt)* )? ) => {
        simple_date!(@set_field $date $field $val);
        simple_date!(@process $date $($($rest)*)? );
    };

    (@process $date:ident approximate $(, $($rest:tt)* )? ) => {
        $date.approximate = true;
        simple_date!(@process $date $($($rest)*)? );
    };

    (@process $date:ident ) => {};

    (@process $date:ident $tt:tt $($rest:tt)* ) => {
        compile_error!("expected `field = value` or `approximate`");
    };

    (@set_field $date:ident month $val:expr) => {
        $date.month = Some($val as u8);
    };
    (@set_field $date:ident day $val:expr) => {
        $date.day = Some($val as u8);
    };
    (@set_field $date:ident hour $val:expr) => {
        $date.hour = Some($val as u8);
    };
    (@set_field $date:ident minute $val:expr) => {
        $date.minute = Some($val as u8);
    };
    (@set_field $date:ident second $val:expr) => {
        $date.second = Some($val as u8);
    };
    (@set_field $date:ident timezone $val:expr) => {
        $date.timezone = Some($val);
    };

    (@set_field $date:ident $unknown:ident $val:expr) => {
        compile_error!(stringify!(unknown field in simple_date: $unknown));
    };
}

macro_rules! serde_tests {
    ($name:ident, $encoded:expr, $value:expr) => {
        paste! {
            #[test]
            fn [<$name _deserialize>]() {
                let decoded: DateRepr = serde_plain::from_str($encoded).unwrap();
                assert_eq!(decoded, $value);
                assert_eq!(decoded.encode().unwrap(), $encoded);
            }

            #[test]
            fn [<$name _serialize>]() {
                let encoded2 = serde_plain::to_string(&$value).unwrap();
                assert_eq!(encoded2, $encoded);
                let decoded: DateRepr = serde_plain::from_str(&encoded2).unwrap();
                assert_eq!(decoded, $value);
            }
        }
    };
}

macro_rules! tz {
    (local)     => { TimeZone::Local };
    (utc)       => { TimeZone::Utc };
    (Local)     => { TimeZone::Local };
    (UTC)       => { TimeZone::Utc };
    (Z)         => { TimeZone::Utc };

    (+ $hours:literal) => { TimeZone::Offset { hours: $hours, minutes: 0 } };
    (- $hours:literal) => { TimeZone::Offset { hours: -($hours), minutes: 0 } };

    (+ $hours:literal : $minutes:literal) => {
        TimeZone::Offset { hours: $hours, minutes: $minutes }
    };
    (- $hours:literal : $minutes:literal) => {
        TimeZone::Offset { hours: -($hours), minutes: $minutes }
    };

    (Offset { hours: $h:expr, minutes: $m:expr $(,)? }) => {
        TimeZone::Offset { hours: $h, minutes: $m }
    };
}

#[test]
fn test_full_macro() {
	let d = simple_date!(2024, month=1, day=1, hour=1, minute=1, second=1, timezone=tz!(local));
	assert_eq!(d, DateRepr::Simple(SimpleDate {
		year: 2024,
		month: Some(1),
		day: Some(1),
		hour: Some(1),
		minute: Some(1),
		second: Some(1),
		timezone: Some(TimeZone::Local),
		approximate: false
	}));
}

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