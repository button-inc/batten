//! The hook's stdin, read streaming (CLOUD-2224).
//!
//! **One pass, memory bounded by the token bound rather than by the payload.**
//! Every byte read is teed into a spool file, so a handler is handed the exact
//! document the host sent (streamed from that file, never re-serialized) and
//! the capture store gets the host's own bytes. The same bytes are parsed by a
//! pull reader ([`struson`]) whose string values are themselves readers, so the
//! one member that can be enormous — a tool result's text — never has to be held
//! whole:
//!
//! * a result string leaf is read in chunks and counted in `o200k` tokens as it
//!   arrives; while the RESULT's running total is within the bound the leaf is
//!   kept, so a result under the bound reaches the model verbatim;
//! * past the bound, what was buffered and everything after it streams to a
//!   leaf file, and the parsed value carries a marker in its place, so nothing
//!   downstream holds the bulk either.
//!
//! Measured before the switch (`examples/hook-read-bench.rs`, recorded on
//! CLOUD-2224): reading a 50 MB payload whole peaked at 150 MiB and 248-284 ms;
//! streamed, 2.4 MiB (the process baseline) and 179-210 ms.

use std::io::{BufReader, Read, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use batten_facts::json::Value;
use struson::reader::{JsonReader, JsonStreamReader, ValueType};

/// The top-level members a host puts a tool's result under — the same alias
/// walk [`crate::hook::decode`] reads `result` through.
pub const RESULT_KEYS: [&str; 3] = ["tool_response", "toolResponse", "tool_result"];

/// The chunk a string leaf is read in, 16 KiB, written as the literal: only the
/// read granularity rides on it, so no case can tell a product from a sum.
const CHUNK: usize = 16_384;

/// A result leaf at or under this many bytes is the result's SHAPE (a path, a
/// count, a mode), never its payload, so it stays in place when a result is
/// bounded (CLOUD-2223, CLOUD-2224).
pub const LEAF_KEEP_BYTES: usize = 256;

/// One result leaf too large to keep: where its text went and what stands in
/// its place in the parsed value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spilled {
    /// The leaf's RFC 6901 pointer within the result.
    pub pointer: String,
    /// The file holding the leaf's whole text.
    pub path: PathBuf,
    /// How many bytes the text is.
    pub bytes: u64,
}

/// What one streamed read produced.
#[derive(Debug)]
pub struct Streamed {
    /// The document, with every spilled leaf replaced by [`marker`] text.
    pub value: Value,
    /// The exact bytes the host sent.
    pub raw: Raw,
    /// The leaves that went to files, in document order.
    pub spilled: Vec<Spilled>,
}

/// The host's bytes as they were read: held while they fit [`RAW_HELD_MAX`],
/// spooled to a file past it.
///
/// HELD, NOT SPOOLED, FOR THE COMMON CALL (2026-11-16). Every hook call made a
/// directory, wrote its payload to a file, read it back and removed both — six
/// file-system operations and a directory removal on a payload of a few hundred
/// bytes. The spool exists so a payload memory must not hold never enters it
/// whole (CLOUD-2224); one under the threshold is held instead, and one over it
/// is spooled exactly as before.
#[derive(Debug)]
pub enum Raw {
    /// The bytes, in memory.
    Held(Vec<u8>),
    /// The file holding the bytes.
    Spooled(PathBuf),
}

impl Raw {
    /// The bytes as text.
    ///
    /// # Errors
    ///
    /// A spool that will not read, or bytes that are not UTF-8.
    pub fn text(&self, files: &dyn crate::fsio::files::Files) -> std::io::Result<String> {
        match self {
            Self::Held(bytes) => String::from_utf8(bytes.clone())
                .map_err(|err| std::io::Error::new(std::io::ErrorKind::InvalidData, err)),
            Self::Spooled(path) => files.source_text(path),
        }
    }

    /// Remove the spool file, where there is one.
    pub fn discard(&self, files: &dyn crate::fsio::files::Files) {
        if let Self::Spooled(path) = self {
            let _ = files.remove_file(path);
        }
    }
}

/// The most of a payload held in memory before it is spooled.
pub const RAW_HELD_MAX: usize = 1024 * 1024;

/// Where the teed bytes go: memory up to [`RAW_HELD_MAX`], then a spool file
/// that starts with what memory held.
struct RawSink<'a> {
    files: &'a dyn crate::fsio::files::Files,
    dir: &'a Path,
    path: PathBuf,
    held: Vec<u8>,
    file: Option<Box<dyn Write + Send>>,
}

impl RawSink<'_> {
    /// The bytes as they stand: held, or spooled once flushed.
    fn finish(self) -> Result<Raw> {
        match self.file {
            None => Ok(Raw::Held(self.held)),
            Some(mut file) => {
                file.flush()
                    .with_context(|| format!("spool {}", self.path.display()))?;
                Ok(Raw::Spooled(self.path))
            }
        }
    }
}

impl Write for RawSink<'_> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if self.file.is_none() && self.held.len() + buf.len() <= RAW_HELD_MAX {
            self.held.extend_from_slice(buf);
            return Ok(buf.len());
        }
        if self.file.is_none() {
            self.files.create_dir_all(self.dir)?;
            // The host's bytes, teed as they are parsed and read back by this
            // process alone: committed when the parse returns.
            let mut file = self.files.create(&self.path)?;
            file.write_all(&self.held)?;
            self.held = Vec::new();
            self.file = Some(file);
        }
        match self.file.as_mut() {
            Some(file) => file.write(buf),
            None => Ok(0),
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.file.as_mut().map_or(Ok(()), Write::flush)
    }
}

/// The text a spilled leaf's place holds until the caller replaces it with its
/// pointer line — distinct enough that no tool output is mistaken for one.
#[must_use]
pub fn marker(pointer: &str) -> String {
    format!("\u{0}batten-spilled:{pointer}\u{0}")
}

/// The largest spilled leaf [`restore`] reads back, in bytes.
///
/// The recorders that judge a call's response (the board's write record above
/// all) read the tracker's own JSON, which is kilobytes; a leaf past this stays
/// a marker, so the memory bound CLOUD-2224 bought still holds for the bulk.
pub const RESTORE_MAX_BYTES: u64 = 1 << 20;

/// `value` with each spilled leaf at or under [`RESTORE_MAX_BYTES`] put back
/// from its file, for the recorders.
///
/// A recorder reading the marker recorded the call as answering nothing: on
/// #1132 every `save_issue` whose response spilled was written to the board
/// record as `unready`, and the filed-row guard then refused every edit
/// (CLOUD-2224's regression). What reaches the MODEL is still the pointer.
#[must_use]
pub fn restore(files: &dyn crate::fsio::files::Files, value: &Value, spilled: &[Spilled]) -> Value {
    fn put(value: &mut Value, marker: &str, text: &str) {
        match value {
            Value::String(leaf) if leaf == marker => text.clone_into(leaf),
            Value::Array(items) => items.iter_mut().for_each(|item| put(item, marker, text)),
            Value::Object(fields) => fields
                .values_mut()
                .for_each(|field| put(field, marker, text)),
            _ => {}
        }
    }
    let mut restored = value.clone();
    for spill in spilled
        .iter()
        .filter(|spill| spill.bytes <= RESTORE_MAX_BYTES)
    {
        if let Ok(text) = files.source_text(&spill.path) {
            put(&mut restored, &marker(&spill.pointer), &text);
        }
    }
    restored
}

/// Every byte the parser pulls is also written to the sink, which the caller
/// takes back once the parse returns.
struct Tee<'a, 'b, R> {
    inner: R,
    sink: &'b std::cell::RefCell<RawSink<'a>>,
}

impl<R: Read> Read for Tee<'_, '_, R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let read = self.inner.read(buf)?;
        self.sink
            .borrow_mut()
            .write_all(buf.get(..read).unwrap_or_default())?;
        Ok(read)
    }
}

/// The parse state the walk threads through: where spills go, the bound, the
/// running token total of the result, and the counter.
struct Walk<'a, C: FnMut(&str) -> u64> {
    files: &'a dyn crate::fsio::files::Files,
    spill_dir: &'a Path,
    bound: u64,
    counted: u64,
    over: bool,
    count: C,
    spilled: Vec<Spilled>,
    /// The pieces read while the result's BYTES were still within the bound,
    /// not yet counted: see [`Walk::tally`].
    deferred: Vec<String>,
    /// Their byte total.
    deferred_bytes: u64,
    /// Whether counting has begun, after which every piece is counted at once.
    counting: bool,
}

/// Read one hook payload from `input`, streaming.
///
/// `spool_dir` receives the raw spool and any leaf files; `bound` is the
/// result's `o200k` token bound and `count` the tokenizer, injected so a case
/// can count what it was asked to encode.
///
/// # Errors
///
/// When the input is not one JSON document or a spool file cannot be written:
/// the caller's could-not-look, exactly as an undecodable buffered payload was.
pub fn read(
    files: &dyn crate::fsio::files::Files,
    input: impl Read,
    spool_dir: &Path,
    bound: u64,
    count: impl FnMut(&str) -> u64,
) -> Result<Streamed> {
    // THE SPOOL DIRECTORY IS MADE BY WHAT FIRST NEEDS IT — a payload past the
    // held size, or a leaf past the bound — so a call needing neither touches
    // no file at all.
    let sink = std::cell::RefCell::new(RawSink {
        files,
        dir: spool_dir,
        path: spool_dir.join(format!("payload-{}.json", std::process::id())),
        held: Vec::new(),
        file: None,
    });
    let mut bom = [0_u8; 3];
    let mut input = BufReader::with_capacity(CHUNK, input);
    // A LEADING BOM IS DROPPED, on every host, as `decode` did: Cursor's Windows
    // stdin prefixes one, and it is never meaningful in these payloads.
    let peeked = std::io::BufRead::fill_buf(&mut input)?;
    let skip = usize::from(peeked.starts_with(&[0xEF, 0xBB, 0xBF])) * 3;
    if skip > 0 {
        input.read_exact(&mut bom)?;
    }
    let tee = Tee {
        inner: input,
        sink: &sink,
    };
    let mut json = JsonStreamReader::new(tee);
    let mut walk = Walk {
        files,
        spill_dir: spool_dir,
        bound,
        counted: 0,
        over: false,
        count,
        spilled: Vec::new(),
        deferred: Vec::new(),
        deferred_bytes: 0,
        counting: false,
    };
    let value = walk.document(&mut json)?;
    json.consume_trailing_whitespace()
        .context("the payload is more than one JSON document")?;
    Ok(Streamed {
        value,
        raw: sink.into_inner().finish()?,
        spilled: walk.spilled,
    })
}

impl<C: FnMut(&str) -> u64> Walk<'_, C> {
    /// The top level: an object whose result members are walked as results.
    fn document<R: Read>(&mut self, json: &mut JsonStreamReader<R>) -> Result<Value> {
        if json.peek()? != ValueType::Object {
            return Self::plain(json);
        }
        json.begin_object()?;
        let mut map = batten_facts::json::Map::new();
        while json.has_next()? {
            let name = json.next_name_owned()?;
            let value = if RESULT_KEYS.contains(&name.as_str()) {
                self.result(json, "")?
            } else {
                Self::plain(json)?
            };
            map.insert(name, value);
        }
        json.end_object()?;
        Ok(Value::Object(map))
    }

    /// Any value outside a result, parsed as it is.
    fn plain<R: Read>(json: &mut JsonStreamReader<R>) -> Result<Value> {
        Ok(match json.peek()? {
            ValueType::Object => {
                json.begin_object()?;
                let mut map = batten_facts::json::Map::new();
                while json.has_next()? {
                    let name = json.next_name_owned()?;
                    let value = Self::plain(json)?;
                    map.insert(name, value);
                }
                json.end_object()?;
                Value::Object(map)
            }
            ValueType::Array => {
                json.begin_array()?;
                let mut items = Vec::new();
                while json.has_next()? {
                    items.push(Self::plain(json)?);
                }
                json.end_array()?;
                Value::Array(items)
            }
            ValueType::String => Value::String(json.next_string()?),
            ValueType::Number => {
                let number = json.next_number_as_string()?;
                batten_facts::json::from_str(&number).context("a JSON number")?
            }
            ValueType::Boolean => Value::Bool(json.next_bool()?),
            ValueType::Null => {
                json.next_null()?;
                Value::Null
            }
        })
    }

    /// A value inside a result: containers walked, string leaves streamed.
    fn result<R: Read>(&mut self, json: &mut JsonStreamReader<R>, pointer: &str) -> Result<Value> {
        Ok(match json.peek()? {
            ValueType::Object => {
                json.begin_object()?;
                let mut map = batten_facts::json::Map::new();
                while json.has_next()? {
                    let name = json.next_name_owned()?;
                    let escaped = name.replace('~', "~0").replace('/', "~1");
                    let value = self.result(json, &format!("{pointer}/{escaped}"))?;
                    map.insert(name, value);
                }
                json.end_object()?;
                Value::Object(map)
            }
            ValueType::Array => {
                json.begin_array()?;
                let mut items = Vec::new();
                let mut index = 0usize;
                while json.has_next()? {
                    items.push(self.result(json, &format!("{pointer}/{index}"))?);
                    index += 1;
                }
                json.end_array()?;
                Value::Array(items)
            }
            ValueType::String => self.leaf(json, pointer)?,
            _ => Self::plain(json)?,
        })
    }

    /// Add `piece` to the result's count, and mark the result over the bound
    /// once the count passes it.
    ///
    /// COUNTING WAITS UNTIL THE BYTES COULD MATTER (2026-11-15). A piece never
    /// counts more than its byte length — an `o200k` token is at least one
    /// byte, and the tokenizer's own fallback counts bytes — so while the
    /// result's bytes are within the bound its count is too, and nothing is
    /// decided by counting it. The pieces wait, and the first one that takes
    /// the bytes past the bound counts them all, each as it would have been
    /// counted on arrival: the same total, the same piece at which the result
    /// goes over. A result that never passes the bound in bytes — nearly every
    /// tool result — never builds the tokenizer at all, which was a third of a
    /// `PostToolUse`'s own work.
    fn tally(&mut self, piece: &str) {
        if !self.counting {
            let bytes = self.deferred_bytes + piece.len() as u64;
            if bytes <= self.bound {
                self.deferred_bytes = bytes;
                self.deferred.push(piece.to_owned());
                return;
            }
            self.counting = true;
            for waiting in std::mem::take(&mut self.deferred) {
                self.counted += (self.count)(&waiting);
            }
        }
        self.counted += (self.count)(piece);
        if self.counted > self.bound {
            self.over = true;
        }
    }

    /// One result string, read in chunks: kept while the result is within the
    /// bound, spilled to a file from the chunk that passes it.
    fn leaf<R: Read>(&mut self, json: &mut JsonStreamReader<R>, pointer: &str) -> Result<Value> {
        let mut text = json.next_string_reader()?;
        let mut kept = String::new();
        let mut file: Option<(Box<dyn Write + Send>, PathBuf)> = None;
        let mut bytes: u64 = 0;
        let mut chunk = vec![0_u8; CHUNK];
        let mut carry: Vec<u8> = Vec::new();
        loop {
            let read = text.read(&mut chunk)?;
            if read == 0 {
                break;
            }
            bytes += read as u64;
            if let Some((out, _)) = file.as_mut() {
                out.write_all(chunk.get(..read).unwrap_or_default())?;
                continue;
            }
            // A chunk can end inside a UTF-8 sequence; the remainder carries.
            carry.extend_from_slice(chunk.get(..read).unwrap_or_default());
            let valid = match std::str::from_utf8(&carry) {
                Ok(all) => all.len(),
                Err(cut) => cut.valid_up_to(),
            };
            let piece = std::str::from_utf8(carry.get(..valid).unwrap_or_default())
                .unwrap_or_default()
                .to_owned();
            carry.drain(..valid);
            if !self.over {
                self.tally(&piece);
            }
            kept.push_str(&piece);
            if self.over && kept.len() > LEAF_KEEP_BYTES {
                self.files.create_dir_all(self.spill_dir).with_context(|| {
                    format!("create the hook spool {}", self.spill_dir.display())
                })?;
                let path = self.spill_dir.join(format!(
                    "leaf-{}-{}.txt",
                    std::process::id(),
                    self.spilled.len()
                ));
                // One leaf's bulk, committed by the flush that records it in
                // `Spilled`.
                let mut out = self
                    .files
                    .create(&path)
                    .with_context(|| format!("spill {}", path.display()))?;
                out.write_all(kept.as_bytes())?;
                out.write_all(&carry)?;
                carry.clear();
                kept.clear();
                file = Some((out, path));
            }
        }
        drop(text);
        if let Some((mut out, path)) = file {
            out.flush()?;
            self.spilled.push(Spilled {
                pointer: pointer.to_owned(),
                path,
                bytes,
            });
            return Ok(Value::String(marker(pointer)));
        }
        kept.push_str(&String::from_utf8_lossy(&carry));
        Ok(Value::String(kept))
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use crate::fsio::files::Files as _;

    /// A spool directory's path in a case's own in-memory store.
    fn scratch(name: &str) -> PathBuf {
        PathBuf::from(format!("/batten-stream-{name}"))
    }

    fn payload(text: &str) -> String {
        batten_facts::json::json!({
            "hook_event_name": "PostToolUse",
            "tool_name": "Read",
            "tool_input": {"file_path": "x"},
            "tool_response": {"type": "text", "file": {"content": text, "numLines": 2}},
        })
        .to_string()
    }

    #[test]
    fn a_result_over_the_bound_spills_and_one_under_it_is_kept() {
        let files = crate::fsio::memory::Memory::new();
        let dir = scratch("bound");
        let big = "word ".repeat(40_000);
        let read = super::read(&files, payload(&big).as_bytes(), &dir, 1000, |text| {
            text.split_whitespace().count() as u64
        })
        .expect("reads");
        assert_eq!(read.spilled.len(), 1, "{:?}", read.spilled);
        assert_eq!(read.spilled[0].pointer, "/file/content");
        assert_eq!(
            files.source_text(&read.spilled[0].path).expect("leaf"),
            big,
            "the leaf file holds the whole text"
        );
        assert_eq!(
            read.value["tool_response"]["file"]["content"],
            marker("/file/content")
        );
        assert_eq!(read.value["tool_response"]["file"]["numLines"], 2);

        let small = "word ".repeat(100);
        let kept = super::read(&files, payload(&small).as_bytes(), &dir, 1000, |text| {
            text.split_whitespace().count() as u64
        })
        .expect("reads");
        assert!(kept.spilled.is_empty());
        assert_eq!(
            kept.value["tool_response"]["file"]["content"],
            small.as_str()
        );
    }

    /// Fails by: the pieces read while the bytes were still within the bound
    /// left out of the count once the bytes pass it, so a result over the bound
    /// in TOKENS reads as under it and reaches the model whole.
    #[test]
    fn a_result_over_the_bound_in_bytes_counts_every_piece_it_read() {
        let files = crate::fsio::memory::Memory::new();
        let dir = scratch("deferred");
        // 900 counted units first, within the bound in bytes and so deferred;
        // then a leaf whose first 200 units carry the total past 1000.
        let first = "q".repeat(900);
        let second = format!("{}{}", "q".repeat(200), "x".repeat(50_000));
        let sent = batten_facts::json::json!({
            "hook_event_name": "PostToolUse",
            "tool_name": "Read",
            "tool_input": {"file_path": "x"},
            "tool_response": {"a": first, "b": second},
        })
        .to_string();
        let read = super::read(&files, sent.as_bytes(), &dir, 1000, q_count).expect("reads");
        assert_eq!(
            read.spilled
                .iter()
                .map(|s| s.pointer.as_str())
                .collect::<Vec<_>>(),
            ["/b"],
            "1100 counted against a bound of 1000: over, so the long leaf spills"
        );
        assert_eq!(read.value["tool_response"]["a"], first.as_str());
    }

    #[test]
    fn the_spool_holds_the_exact_bytes_the_host_sent() {
        let files = crate::fsio::memory::Memory::new();
        let dir = scratch("raw");
        let sent = format!("\u{feff}{}", payload("é and \\\"quoted\\\" text"));
        let read = super::read(&files, sent.as_bytes(), &dir, 1000, |text| {
            text.len() as u64
        })
        .expect("reads");
        assert!(
            matches!(read.raw, super::Raw::Held(_)),
            "a small payload is held"
        );
        assert!(!dir.exists(), "and touches no file");
        assert_eq!(
            read.raw.text(&files).expect("raw"),
            sent.trim_start_matches('\u{feff}'),
            "byte for byte, BOM aside"
        );
    }

    /// Past the held size the payload is spooled, and the spool holds every
    /// byte from the first — the held part included.
    #[test]
    fn a_payload_past_the_held_size_is_spooled_whole() {
        let files = crate::fsio::memory::Memory::new();
        let dir = scratch("raw-spooled");
        let sent = payload(&"x".repeat(super::RAW_HELD_MAX));
        let read = super::read(&files, sent.as_bytes(), &dir, u64::MAX, |text| {
            text.len() as u64
        })
        .expect("reads");
        let super::Raw::Spooled(path) = &read.raw else {
            panic!("a payload past the held size is spooled");
        };
        assert_eq!(files.source_text(path).expect("spool"), sent);
        assert_eq!(read.raw.text(&files).expect("raw"), sent);
        assert!(!path.exists(), "the spool reached the disk");
    }

    /// A recorder sees the response the tracker sent, not the marker that
    /// stands in for it on the way to the model; a leaf past the cap stays a
    /// marker (CLOUD-2224's regression, task #31 on #1132).
    #[test]
    fn a_spilled_leaf_is_restored_for_the_recorders_up_to_the_cap() {
        let files = crate::fsio::memory::Memory::new();
        let dir = scratch("restore");
        let big = "word ".repeat(40_000);
        let read = super::read(&files, payload(&big).as_bytes(), &dir, 1000, |text| {
            text.split_whitespace().count() as u64
        })
        .expect("reads");
        let restored = restore(&files, &read.value, &read.spilled);
        assert_eq!(
            restored["tool_response"]["file"]["content"],
            big.as_str(),
            "the recorder reads the whole leaf"
        );
        assert_eq!(
            read.value["tool_response"]["file"]["content"],
            marker("/file/content"),
            "the model-facing value keeps its marker"
        );
        let mut huge = read.spilled.clone();
        huge[0].bytes = RESTORE_MAX_BYTES + 1;
        assert_eq!(
            restore(&files, &read.value, &huge)["tool_response"]["file"]["content"],
            marker("/file/content"),
            "a leaf past the cap is never read back"
        );
    }

    /// Fails by: a marker inside an array left in place, or a string that is not
    /// the marker overwritten with the leaf.
    #[test]
    fn only_the_marker_is_restored_wherever_it_sits() {
        let files = crate::fsio::memory::Memory::new();
        let dir = scratch("restore-array");
        files.create_dir_all(&dir).expect("dir");
        let path = dir.join("leaf.txt");
        files.replace(&path, b"restored").expect("leaf");
        let value = batten_facts::json::json!({"a": [marker("/p"), "kept"]});
        let spilled = [Spilled {
            pointer: "/p".to_owned(),
            path,
            bytes: 8,
        }];
        assert_eq!(
            restore(&files, &value, &spilled),
            batten_facts::json::json!({"a": ["restored", "kept"]})
        );
    }

    /// Fails by: a result array's leaves not streamed, or a spilled leaf filed
    /// under the wrong index or with the wrong length.
    #[test]
    fn a_leaf_inside_a_result_array_spills_under_its_index() {
        let files = crate::fsio::memory::Memory::new();
        let dir = scratch("array");
        let big = "q".repeat(40_000);
        let sent = batten_facts::json::json!({"tool_response": ["small", big]}).to_string();
        let read = super::read(&files, sent.as_bytes(), &dir, 1000, q_count).expect("reads");
        assert_eq!(read.spilled.len(), 1, "{:?}", read.spilled);
        assert_eq!(read.spilled[0].pointer, "/1");
        assert_eq!(read.spilled[0].bytes, 40_000);
        assert_eq!(
            read.value["tool_response"],
            batten_facts::json::json!(["small", marker("/1")])
        );
        assert_eq!(marker("/1"), "\u{0}batten-spilled:/1\u{0}");
    }

    /// Fails by: a leaf of exactly the kept length spilled once the bound is
    /// passed — a leaf that short is kept whole whatever the result's total.
    #[test]
    fn a_leaf_no_longer_than_the_kept_length_is_never_spilled() {
        let files = crate::fsio::memory::Memory::new();
        let dir = scratch("keep");
        let at = "q".repeat(LEAF_KEEP_BYTES);
        let kept = super::read(&files, payload(&at).as_bytes(), &dir, 0, q_count).expect("reads");
        assert!(kept.spilled.is_empty(), "{:?}", kept.spilled);
        let past = "q".repeat(LEAF_KEEP_BYTES + 1);
        let over = super::read(&files, payload(&past).as_bytes(), &dir, 0, q_count).expect("reads");
        assert_eq!(over.spilled.len(), 1);
    }

    /// Fails by: a result whose count reaches the bound exactly treated as past
    /// it — the bound is the most a kept result may count.
    #[test]
    fn a_result_counting_exactly_the_bound_is_kept() {
        let files = crate::fsio::memory::Memory::new();
        let dir = scratch("at-bound");
        let sent = payload(&"q".repeat(40_000));
        let kept = super::read(&files, sent.as_bytes(), &dir, 40_000, q_count).expect("reads");
        assert!(kept.spilled.is_empty(), "{:?}", kept.spilled);
        let over = super::read(&files, sent.as_bytes(), &dir, 39_999, q_count).expect("reads");
        assert_eq!(over.spilled.len(), 1);
    }

    /// A counter that charges one token per `q`, so a fixture's count is its
    /// length in `q`s.
    fn q_count(text: &str) -> u64 {
        u64::try_from(text.matches('q').count()).unwrap_or(u64::MAX)
    }
}
