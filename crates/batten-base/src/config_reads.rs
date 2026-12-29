//! The config parts a run read, recorded as they are read (CLOUD-2784).
//!
//! A step keyed on the whole config misses on any edit to `batten.toml`; one
//! keyed on the parts its run actually consulted misses only when those move.
//! File reads come from the tracer; config reads happen inside this process
//! after one parse, so they are recorded here, by the accessor a consumer reads
//! a part through.
//!
//! CRASH-ONLY: each part is appended to the reads file the moment it is first
//! read, never buffered to exit, so a run killed mid-way still names every part
//! it consulted. A part read twice is written once per run; several processes of
//! one step append to the same file, and the reader takes the union.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use batten_ambient::host::HostEnv;

use crate::fsio::files::Files;

/// The variable naming the file a step's run appends its config reads to. Set
/// by the step engine on a traced miss; unset, nothing is recorded.
pub const VAR: &str = "BATTEN_CONFIG_READS";

/// Where one run records the config parts it reads, carried by every config
/// that run loads (AU30). The default records nothing.
#[derive(Debug, Clone, Default)]
pub struct Reads(Option<Arc<Recorder>>);

/// The reads file, and the parts this run has already written to it.
#[derive(Debug)]
struct Recorder {
    files: Arc<dyn Files>,
    path: PathBuf,
    seen: Mutex<BTreeSet<&'static str>>,
}

/// Two configs are the same config wherever their reads are recorded.
impl PartialEq for Reads {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for Reads {}

impl Reads {
    /// The recorder the run of `env` was handed under [`VAR`], if any, writing
    /// to `files`.
    #[must_use]
    pub fn declared(env: &HostEnv, files: Arc<dyn Files>) -> Self {
        Self(env.var(VAR).map(|path| {
            Arc::new(Recorder {
                files,
                path: PathBuf::from(path),
                seen: Mutex::new(BTreeSet::new()),
            })
        }))
    }

    /// Record that `part` (a top-level config key, as `step config` names it)
    /// was read. Best-effort and never fatal: a reads file that cannot be
    /// written leaves the step keyed on every part, which is the sound
    /// fallback, because the reader treats a missing or partial file as "read
    /// everything".
    pub fn mark(&self, part: &'static str) {
        let Some(recorder) = &self.0 else {
            return;
        };
        let first = recorder.seen.lock().is_ok_and(|mut seen| seen.insert(part));
        if !first {
            return;
        }
        // One line per part, written in one call so concurrent appenders never
        // interleave within a line.
        // UNSYNCED: the step's recorded key commits it, and a lost machine
        // loses the step with it.
        let _ =
            recorder
                .files
                .append_as(&recorder.path, part, crate::fsio::durable::Persist::Atomic);
    }
}

/// The parts a reads file names, or `None` where it is absent: a run that
/// recorded nothing is no evidence that it read nothing.
#[must_use]
pub fn read(files: &dyn Files, path: &Path) -> Option<BTreeSet<String>> {
    crate::fsio::stream::lines_of(files.open(path).ok()?)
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
    use std::path::Path;
    use std::sync::Arc;

    use batten_ambient::host::HostEnv;

    use super::{Reads, VAR, read};
    use crate::fsio::files::Files as _;
    use crate::fsio::memory::Memory;

    #[test]
    fn a_missing_file_is_no_evidence() {
        assert_eq!(read(&Memory::new(), Path::new("/nonexistent/reads")), None);
    }

    #[test]
    fn the_file_is_read_as_a_set() {
        let files = Memory::new();
        let path = Path::new("/reads");
        assert!(files.replace(path, b"step\nrule\nstep\n\n").is_ok());
        assert_eq!(
            read(&files, path).map(|parts| parts.into_iter().collect::<Vec<_>>()),
            Some(vec![String::from("rule"), String::from("step")])
        );
    }

    /// Fails by: a part one run read taken as already written by another run in
    /// the process, whose step then keys on too few parts; or a part a run reads
    /// twice written twice.
    #[test]
    fn each_run_records_its_own_reads_once() {
        let files = Arc::new(Memory::new());
        let recorded = ["/one", "/two"].map(|run| {
            let env = HostEnv::default().set(VAR, run);
            let reads = Reads::declared(&env, files.clone());
            reads.mark("rule");
            reads.clone().mark("rule");
            files.source_text(Path::new(run)).unwrap_or_default()
        });
        assert_eq!(recorded, ["rule\n", "rule\n"]);
    }
}
