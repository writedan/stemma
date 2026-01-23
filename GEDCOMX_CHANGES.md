* All `Identifier`s are made required (SourceDescription, Agent, Subject).
* `Date`s:
* * Date ranges only accept a start/end date. The option to provide a start date and a duration is removed.
* * Recurring dates are given an anchor, pattern, and duration. The anchor is the datetime on which a recurring datetime first occurs. The pattern is a date range which repeats. The duration describes the interval between two occurences. Count is retained as the number of time the recurrence occurs; if none is specified its presumed to be perpetual.
* * Date serialization is completely redone as to be lexiographically sortable.