* All `Identifier`s are made required.
* `Date`s:
* * Date ranges and recurring dates are said to be made up of simple dates. Thus we can specify not only "approximately betwen March and November" but indeed "between c. March and c. November" or any combination thereof. This has a slight change to the representation as "A" occurs before the dates in question.
* * Recurring dates are revamped. Recurring dates consist of a required anchor, which is either a simple date or a date range, which is the first time a recurring date occurs; a required interval, which is a duration between occurences of an event (obviously in the case of date range both the start and end are advanced by the duration); and an optional count which describes how many times the date was recurred, assuming perpetual if not specified.
* * Simple dates can either be an instant (2024, 21 March 1900), or an unknown date. Since date ranges and recurring dates are built on simple dates, these too can have unknown sub-components.
* * Serialization is close to the GEDCOM X standard with adjustments to accomodate the above.
* `Person`
* * The `gender` field is removed and instead made a fact of that person. There is nothing more inherent about gender to a person than any other fact, and the fact structure allows the representation of more complex arrangments than the field alone.
* `Subject`
* * `evidence` property is removed.