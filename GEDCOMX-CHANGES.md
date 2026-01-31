* All `Identifier`s are made required (SourceDescription, Agent, Subject).
* `Date`s:
* * Date ranges and recurring dates are said to be made up of simple dates. Thus we can specify not only "approximately betwen March and November" but indeed "between c. March and c. November" or any combination thereof. This has a slight change to the representation as "A" occurs before the dates in question.
* * Recurring dates are revamped. Recurring dates consist of a required anchor, which is either a simple date or a date range, which is the first time a recurring date occurs; a required interval, which is a duration between occurences of an event (obviously in the case of date range both the start and end are advanced by the duration); and an optional count which describes how many times the date was recurred, assuming perpetual if not specified.
* * Both changes have slight differences in serialized representation.
* `Relationship`s:
* * Type is made obligatory. To be seriously stored in a database it must have a type and I cannot imagine any scenario where a relationship is known between two people but not of what nature.
* * An inferred flag is added to support cases where an application is able to infer a relationship absent user interaction.
* `PlaceDescription` is given an `Address`.
* Completely removed `EvidenceReference` unntil and unless its utility can be demonstrated.