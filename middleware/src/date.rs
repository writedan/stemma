use serde::{Serialize, Deserialize};

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Duration {
    pub years: usize,
    pub months: usize,
    pub days: usize,
    pub hours: usize,
    pub minutes: usize,
    pub seconds: usize,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub enum DateOrDuration<TZ> {
    Date(DateRepr<TZ>),
    Duration(Duration),
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct DateRepr<TZ> {
    pub timezone: TZ,
    pub year: Option<i32>,
    pub month: Option<u8>,
    pub day: Option<u8>,
    pub hour: Option<u8>,
    pub minute: Option<u8>,
    pub second: Option<u8>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub enum Date<TZ> {
    Simple {
        date: DateRepr<TZ>,
        approximate: bool,
    },
    /// Ranges are presumed to be inclusive on either end, i.e. `[start, end]`
    Range {
        start: Option<DateRepr<TZ>>,
        end: Option<DateOrDuration<TZ>>,
        approximate: bool,
    },
    Recurring {
        start: DateRepr<TZ>,
        end: Option<DateOrDuration<TZ>>,
        count: Option<usize>,
        approximate: bool
    },
    Seasonal {
    	start: DateRepr<TZ>,
    	end: DateRepr<TZ>,
    	repeat: Duration
    }
}