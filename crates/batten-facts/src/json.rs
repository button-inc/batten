//! JSON, owned here and nowhere else (CLOUD-3135).
//!
//! The ONE module that names `serde_json`: every other crate spells JSON as
//! `batten_facts::json::…`, and a `serde_json::` path anywhere else is
//! refused by the `json-owner` ratchet. Owning it in one place is what lets
//! the reads become lazy stream parses over `struson` behind the same names,
//! and the `Value` DOM retire a type at a time, until the dependency itself
//! goes.

pub use serde_json::*;
