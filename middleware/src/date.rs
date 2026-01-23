use serde::{Serialize, Deserialize};
use chrono::{DateTime, TimeZone, NaiveDate, NaiveDateTime};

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
    Date(Date<TZ>),
    Duration(Duration),
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct DateRepr<TZ> {
    pub timezone: TZ,
    pub year: Option<i32>,
    pub month: Option<chrono::Month>,
    pub day: Option<u8>,
    pub hour: Option<u8>,
    pub minute: Option<u8>,
    pub second: Option<u8>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct SimpleDate<TZ> {
    pub date: DateRepr<TZ>,
    pub approximate: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct RangeDate<TZ> {
    pub start: Option<SimpleDate<TZ>>,
    pub end: Option<SimpleDate<TZ>>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub enum Date<TZ> {
    Simple(SimpleDate<TZ>),
    /// Ranges are presumed to be inclusive on either end, i.e. `[start, end]`
    Range(RangeDate<TZ>),
    Recurring {
    	/// The date on which the recurrence began.
    	anchor: SimpleDate<TZ>,
    	/// The date on which begins and ends the recurrence (years cannot be represented here).
        pattern: RangeDate<TZ>,
        /// The interval over which the recurrence occurs.
        duration: Duration,
        /// How many times the recurrence occurs.
        count: Option<usize>,
    }
}