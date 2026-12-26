//! JSON, owned here and nowhere else (CLOUD-3135).
//!
//! The ONE module that names `serde_json`: every other crate spells JSON as
//! `batten_facts::json::…`, and a `serde_json::` path anywhere else is
//! refused by the `json-owner` ratchet. Owning it in one place is what lets
//! the reads become lazy stream parses over `struson` behind the same names,
//! and the `Value` DOM retire a type at a time, until the dependency itself
//! goes.

pub use serde_json::*;

/// STREAMED reads (S2): answer a path into a document without building it.
pub mod stream {
    use std::io::Read;
    use struson::reader::{JsonReader as _, JsonStreamReader, ValueType};

    /// The string at `path` (a member name per level) in the JSON document
    /// `source` holds, pulled member by member: every member off the path is
    /// skipped unread, and the read stops at the answer. `None` where the path
    /// is absent, leads through a non-object, or ends on a non-string.
    ///
    /// # Errors
    ///
    /// The source fails a read, or is not well-formed JSON up to the answer.
    pub fn string_at(source: impl Read, path: &[&str]) -> std::io::Result<Option<String>> {
        let mut reader = JsonStreamReader::new(source);
        let io = |err: struson::reader::ReaderError| std::io::Error::other(err.to_string());
        for name in path {
            if reader.peek().map_err(io)? != ValueType::Object {
                return Ok(None);
            }
            reader.begin_object().map_err(io)?;
            let mut found = false;
            while reader.has_next().map_err(io)? {
                if reader.next_name().map_err(io)? == *name {
                    found = true;
                    break;
                }
                reader.skip_value().map_err(io)?;
            }
            if !found {
                return Ok(None);
            }
        }
        if reader.peek().map_err(io)? != ValueType::String {
            return Ok(None);
        }
        reader.next_string().map(Some).map_err(io)
    }

    #[cfg(test)]
    #[allow(clippy::unwrap_used, reason = "test inputs are literals")]
    mod tests {
        use super::string_at;

        /// The streamed path read answers what the DOM answers, for a hit, a
        /// miss, a non-string end, a path through a non-object, and a member
        /// after a large skipped sibling; and it stops at the answer, so bytes
        /// after it (here, malformed ones) are never read.
        ///
        /// Fails by: a sibling's value read instead of skipped, a wrong
        /// member matched, or the whole document parsed (the trailing garbage
        /// would then fail the read).
        #[test]
        fn a_path_read_answers_as_the_document_does_and_stops_there() {
            let doc = br#"{"big":[1,2,{"statusType":"no"}],"row":{"statusType":"canceled","n":3}}"#;
            assert_eq!(
                string_at(&doc[..], &["row", "statusType"])
                    .unwrap()
                    .as_deref(),
                Some("canceled")
            );
            assert_eq!(string_at(&doc[..], &["row", "absent"]).unwrap(), None);
            assert_eq!(string_at(&doc[..], &["row", "n"]).unwrap(), None);
            assert_eq!(string_at(&doc[..], &["big", "statusType"]).unwrap(), None);
            let truncated = br#"{"statusType":"completed", THIS IS NOT JSON"#;
            assert_eq!(
                string_at(&truncated[..], &["statusType"])
                    .unwrap()
                    .as_deref(),
                Some("completed")
            );
        }
    }
}
