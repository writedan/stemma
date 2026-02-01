use std::collections::HashMap;

mod pattern;
mod runtime;
mod macros;
#[cfg(feature = "cypher")]
mod cypher;
#[cfg(test)]
mod tests;
