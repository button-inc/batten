//! The config parts a process read, recorded as they are read (CLOUD-2784).
//!
//! A step keyed on the whole config misses on any edit to `batten.toml`; one
//! keyed on the parts its run actually consulted misses only when those move.
//! File reads come from the tracer; config reads happen inside this process
//! after one parse, so they are recorded here, by the accessor a consumer reads
//! a part through.
//!
//! CRASH-ONLY: each part is appended to the reads file the moment it is first
//! read, never buffered to exit, so a run killed mid-way still names every part
//! it consulted. A part read twice is written once per process; several
//! processes of one step append to the same file, and the reader takes the
//! union.

use std::collections::BTreeSet;
use std::io::Write as _;
use std::sync::Mutex;

/// The variable naming the file a step's run appends its config reads to. Set
/// by the step engine on a traced miss; unset, nothing is recorded.
pub const VAR: &str = "BATTEN_CONFIG_READS";

/// The parts this process has already written.
static SEEN: Mutex<BTreeSet<&'static str>> = Mutex::new(BTreeSet::new());

/// Record that `part` (a top-level config key, as `step config` names it) was
/// read. Best-effort and never fatal: a reads file that cannot be written
/// leaves the step keyed on every part, which is the sound fallback, because
/// the reader treats a missing or partial file as "read everything".
pub fn mark(part: &'static str) {
    let Some(path) = batten_ambient::host::var(VAR) else {
        return;
    };
    let Ok(mut seen) = SEEN.lock() else {
        return;
    };
    if !seen.insert(part) {
        return;
    }
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true) // stream: committed by the step's recorded key, read after exit
        .open(path)
    {
        // One line per part, written in one call so concurrent appenders
        // never interleave within a line.
        let _ = file.write_all(format!("{part}\n").as_bytes());
    }
}

/// The parts a reads file names, or `None` where it is absent: a run that
/// recorded nothing is no evidence that it read nothing.
#[must_use]
pub fn read(path: &std::path::Path) -> Option<BTreeSet<String>> {
    let lines = crate::fsio::stream::lines(path).ok()?;
    lines
        .filter_map(|line| match line {
            Ok(line) => {
                let trimmed = line.trim();
                (!trimmed.is_empty()).then(|| Ok(trimmed.to_owned()))
            }
            Err(err) => Some(Err(err)),
        })
        .collect::<std::io::Result<_>>()
        .ok()
}

#[cfg(test)]
mod tests {
    use super::read;

    #[test]
    fn a_missing_file_is_no_evidence() {
        assert_eq!(read(std::path::Path::new("/nonexistent/reads")), None);
    }

    #[test]
    fn the_file_is_read_as_a_set() {
        let dir = crate::scratch::scratch("config-reads-set");
        let path = dir.join("reads");
        assert!(std::fs::write(&path, "step\nrule\nstep\n\n").is_ok());
        assert_eq!(
            read(&path).map(|parts| parts.into_iter().collect::<Vec<_>>()),
            Some(vec![String::from("rule"), String::from("step")])
        );
    }
}
