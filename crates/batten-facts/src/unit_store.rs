//! ONE EMBEDDED STORE, ONE RECORD SHAPE (CLOUD-2979).
//!
//! Every result the lap reuses — a step's receipt, a mutant's verdict, a
//! reach record, a facts-cache entry — is the same thing: a unit of work with
//! known inputs produced a result that can be reused. So every record is one
//! row of one shape, `(kind, unit id, input digest) → (value, commit written
//! at, sealed, exported)`, in one table per kind of one redb file.
//!
//! The file is opened in `ConcurrencyMode::MultiWriter`: every `batten step
//! run`, hook call and sweep worker is its own process, and they write the same
//! file at once, one write transaction at a time. Every commit is
//! `Durability::Immediate`, the facts table included: a `Durability::None`
//! commit is silently rolled back on the next open after an unclean close, so a
//! killed writer would lose records it had reported as written.
//!
//! The module takes a path and never resolves one, and holds no git and no
//! policy: which rows to keep is `record::prune_landed`'s decision in `batten`,
//! handed in as a predicate over the `commit` column.

use std::path::Path;

use batten_ambient::host::HostEnv;
use batten_fsio::disk::Disk;
use batten_fsio::files::Files as _;

use redb::{
    Builder, ConcurrencyMode, Database, DatabaseError, Durability, ReadableDatabase, ReadableTable,
    TableDefinition,
};

/// Step receipts, passes and the pending slot, keyed `<step id> 0x00 <content key>`.
pub const STEP: &str = "step";
/// A step's answer at a commit: a pointer at a `step` row (CLOUD-2972).
pub const STEP_AT_COMMIT: &str = "step_at_commit";
/// The commit and attribution ledgers.
pub const COMMIT_CHECK: &str = "commit_check";
/// A check's receipt slot, keyed by check, head and base.
pub const CHECK_SLOT: &str = "check_slot";
/// The facts cache: compiled policy, validated config, git roots.
pub const FACTS: &str = "facts";
/// The schema mutant verdict journal.
pub const VERDICT: &str = "verdict";
/// The reach store, one row per case.
pub const REACH: &str = "reach";
/// A reach case's witnessed function digests.
pub const REACH_WITNESS: &str = "reach_witness";
/// The per-case test journal.
pub const TEST_CASE: &str = "test_case";
/// The replay journal, one row per modified test.
pub const REPLAY: &str = "replay";
/// The mutate row record.
pub const MUTATE_ROW: &str = "mutate_row";
/// Each (step, branch) group's recency (CLOUD-2979): key `<step> 0x00
/// <branch>`, value a stamp one above the highest in the table. Retention
/// removes the group with the lowest stamp first; nothing here reads a clock.
pub const GROUP: &str = "group";
/// The environment variable a stage's command reads its step id from, and the
/// step a row's origin records. Here, below both the lap's counters and the
/// record, so neither crate module reaches the other for it.
pub const STEP_ENV: &str = "BATTEN_STEP";
/// The environment variable that makes `batten mutate cargo` the reach seed
/// (CLOUD-2842). Here for the reason [`STEP_ENV`] is: the lap's counters read
/// it (a seed reports under its own name) and must not reach `mutate` for it,
/// which grew startup's module reach from 93 to 96 (#1276, 10 Dec).
pub const SEED_ENV: &str = "BATTEN_REACH_SEED";
/// The pid of the lap whose gate a process runs under (CLOUD-2783), and the
/// store that lap runs over: `land`'s, here so the journal's case code reads
/// them without naming `land` (#1276, 10 Dec: that edge, from a9a2e1e, put
/// `land`'s closure in every module reaching `mutate`, past `module_closure`'s
/// recorded worst of 93).
pub const LAP_PID_ENV: &str = "BATTEN_LAND_LAP";
/// See [`LAP_PID_ENV`].
pub const LAP_STORE_ENV: &str = "BATTEN_LAND_STORE";
/// One measured perf path (CLOUD-2784): key the digest of the base binary's
/// digest, the head binary's digest and the path's id; value the pair's
/// records. A path whose two binaries and id match is not measured again.
pub const PERF: &str = "perf";
/// A branch's claim receipt (CLOUD-1544): key its receipt file's name, value
/// the receipt's text. A row, so the claim crosses containers as every unit
/// does, with no branch-keyed ref to carry it.
pub const CLAIM: &str = "claim";
/// A spent override record (CLOUD-1544): key `<admission>.json`, value the
/// record's JSON. A row, so an override spent in one container reads spent in
/// the next and cannot be spent twice.
pub const OVERRIDE: &str = "override";

/// The value a deleted row holds (CLOUD-1544): deletion as data, so it
/// crosses containers as every row does. A reader treats it as absent.
pub const TOMBSTONE: &[u8] = b"\0tombstone\n";

/// The suffix of a key's burial list: the digest of every body a tombstone
/// under that key has buried, one per line, so a stale copy of a buried body
/// pulled from any slot never revives it, whatever was minted since.
pub const BURIED: &[u8] = b".buried";

/// The tables whose rows can be replaced or deleted after they are written.
/// Every other table's key names exactly one value, so a held key is final,
/// except to a burial list a revocation published (`Units::import_burials`).
pub const MUTABLE: &[&str] = &[CLAIM];

/// Whether `key` is a burial list rather than a row.
#[must_use]
pub fn is_burial_list(key: &[u8]) -> bool {
    key.ends_with(BURIED)
}

/// Whether `value` is a [`TOMBSTONE`].
#[must_use]
pub fn is_tombstone(value: &[u8]) -> bool {
    value == TOMBSTONE
}

/// The burial-list key of `key`.
fn buried_key(key: &[u8]) -> Vec<u8> {
    [key, BURIED].concat()
}

/// A body's line in a burial list.
fn burial(value: &[u8]) -> String {
    blake3::hash(value).to_hex().to_string()
}

/// The lines of a burial list.
fn burials(value: &[u8]) -> std::collections::BTreeSet<String> {
    String::from_utf8_lossy(value)
        .lines()
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Every table. Export and import iterate this, so a listed table needs no
/// other registration.
pub const TABLES: &[&str] = &[
    STEP,
    STEP_AT_COMMIT,
    COMMIT_CHECK,
    CHECK_SLOT,
    FACTS,
    VERDICT,
    REACH,
    REACH_WITNESS,
    TEST_CASE,
    REPLAY,
    MUTATE_ROW,
    GROUP,
    PERF,
    CLAIM,
    OVERRIDE,
];

/// The durability every write transaction commits with. redb already begins a
/// write transaction `Immediate`; it is set again by name so the guarantee is
/// stated where it is relied on, and the kill cases hold it.
const COMMIT_DURABILITY: Durability = Durability::Immediate;

/// The concurrency mode the store opens in. A function, so cargo-mutants'
/// `Default::default()` mutant (redb's default is `ExclusiveWriter`) is the
/// one `two_processes_write_the_store_at_once` kills.
fn concurrency() -> ConcurrencyMode {
    ConcurrencyMode::MultiWriter
}

const SEALED: u8 = 1;
const EXPORTED: u8 = 2;
/// The row carries the step and branch it was written under, after its commit
/// (CLOUD-2979). A row without the bit reads as step `-`, branch `-`, so rows
/// and chunks written before it decode unchanged.
const ORIGIN: u8 = 4;
/// The row carries the engine build and judging tool that minted it, after
/// its origin (CLOUD-1544 V1). A row without the bit reads as [`NO_ORIGIN`].
const MINTER: u8 = 8;

/// The step and branch a row with no recorded origin reads as.
pub const NO_ORIGIN: &str = "-";

/// One stored record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// The record's key within its table.
    pub key: Vec<u8>,
    /// The verdict or value.
    pub value: Vec<u8>,
    /// `HEAD` when the record was written; `-` for the facts table.
    pub commit: String,
    /// Set in the transaction that completes the record.
    pub sealed: bool,
    /// Set once the record is on the shared ref.
    pub exported: bool,
    /// The step the record was written under, or [`NO_ORIGIN`].
    pub step: String,
    /// The branch the record was written on, or [`NO_ORIGIN`].
    pub branch: String,
    /// The engine build and judging tool that minted the record, or
    /// [`NO_ORIGIN`] (CLOUD-1544 V1).
    pub minter: String,
}

/// The rows of one table written at one commit, ready to publish or just pulled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chunk {
    /// The commit every row in the chunk was written at.
    pub commit: String,
    /// The keys the chunk carries, in order.
    pub keys: Vec<Vec<u8>>,
    /// The chunk's encoded rows, as `import` reads them.
    pub bytes: Vec<u8>,
}

/// The store could not be opened.
#[derive(Debug)]
pub enum OpenError {
    /// Another process holds the file in `ExclusiveWriter` mode. Never retried.
    AlreadyOpen,
    /// The file is shorter than the length its last durable commit recorded
    /// (conformance X7): truncated, so whatever it still holds is never read.
    Torn,
    /// Any other open failure.
    Other(String),
}

impl std::fmt::Display for OpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::AlreadyOpen => f.write_str("the unit store is held open by another process"),
            Self::Torn => f.write_str("the unit store is shorter than its last commit left it"),
            Self::Other(why) => write!(f, "the unit store could not be opened: {why}"),
        }
    }
}

impl std::error::Error for OpenError {}

/// A read or write against an open store failed.
#[derive(Debug)]
pub struct StoreError(String);

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "unit store: {}", self.0)
    }
}

impl std::error::Error for StoreError {}

fn fail(why: impl std::fmt::Display) -> StoreError {
    StoreError(why.to_string())
}

/// The line a step receipt names its recorded reads on (CLOUD-3044, B15).
pub const READS_LINE: &str = "reads ";

/// A STEP RECEIPT IS WRITTEN WITH ITS READS OR NOT AT ALL (CLOUD-3044, B15):
/// reads and verdict are one write, so a row of [`STEP`] whose value carries
/// no [`READS_LINE`] is refused before any transaction opens. Only a receipt's
/// address, `(step, key, verdict)` ending `\0pass` or `\0fail`, is judged: the
/// table's other families (a pending key, a slot) are not receipts. Rows pulled
/// from another store ([`Units::import`]) are not judged here: what an older
/// engine published still answers.
fn refuse_unread(table: &str, key: &[u8], value: &[u8]) -> Result<(), StoreError> {
    let receipt = key.ends_with(b"\0pass") || key.ends_with(b"\0fail");
    // A TOMBSTONE IS NO RECEIPT (conformance V2): a revocation buries a
    // receipt by writing a tombstone under its own key, and refusing that for
    // having no reads made every `receipt revoke` of a verdict-addressed
    // receipt fail before it buried anything.
    if table == STEP
        && receipt
        && !is_tombstone(value)
        && !value
            .split(|byte| *byte == b'\n')
            .any(|line| line.starts_with(READS_LINE.as_bytes()))
    {
        return Err(fail("a step receipt with no recorded reads is refused"));
    }
    Ok(())
}

/// The hook a committed write calls (CLOUD-3078): the table and the keys of
/// that ONE write, so a publisher can push writes as they were made, in
/// order, and the same writes always make the same pushes.
///
/// A CLOSURE, NOT A `fn` (18 Dec, AU14): a bare function could only wake
/// whatever publishing scope was in force when the put fired, so a put
/// after its run ended woke the process's and published under the host's
/// own environment. The publisher's wake holds the run it belongs to.
pub type Wake = std::sync::Arc<dyn Fn(&str, &[&[u8]]) + Send + Sync>;

/// An open unit store.
pub struct Units {
    db: Database,
    /// The store's file, whose committed length [`Units::committed`] records.
    path: std::path::PathBuf,
    /// The (step, branch) every `put` of this process stamps its rows with.
    origin: std::sync::Mutex<Option<(String, String)>>,
    /// The engine build and judging tool every `put` of this process stamps.
    minter: std::sync::Mutex<Option<String>>,
    /// The environment of the run that opened it last ([`Units::run_under`]).
    env: std::sync::Mutex<HostEnv>,
    /// The groups [`Units::used`] already stamped in this process.
    used: std::sync::Mutex<std::collections::BTreeSet<(String, String)>>,
    /// Called after every `put` commits (CLOUD-1544): the binary's drainer,
    /// which publishes the row. `import` never calls it; an imported row is
    /// already exported.
    on_put: std::sync::Mutex<Option<Wake>>,
    /// The file's length record. Declared after [`Units::db`], so its drop
    /// re-records the length once the database has closed.
    sidecar: Sidecar,
}

impl std::fmt::Debug for Units {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Units").finish_non_exhaustive()
    }
}

// PROCESS-WIDE: redb refuses a second open of one file in one process
/// Each store this process opened through [`open_shared`], by path.
static SHARED: std::sync::LazyLock<
    std::sync::Mutex<std::collections::BTreeMap<std::path::PathBuf, std::sync::Arc<Units>>>,
> = std::sync::LazyLock::new(Default::default);

/// The store at `path`, opened once per process and shared by every caller
/// after: one file open however many reads a sweep makes, and never a second
/// open of a file this process already holds. A cached store whose file has
/// gone is dropped and opened afresh.
///
/// # Errors
///
/// As [`open`].
///
/// Reached only through [`OnDisk`], the run's disk stores: a caller holding a
/// run opens through its [`Stores`], so a case's in-memory set is never
/// bypassed for the disk.
fn open_shared(path: &Path) -> Result<std::sync::Arc<Units>, OpenError> {
    let mut shared = SHARED
        .lock()
        .map_err(|_| OpenError::Other("the shared store cache is poisoned".to_owned()))?;
    let key = shared_key(path);
    if !path.is_file() {
        shared.remove(&key);
    }
    if let Some(units) = shared.get(&key) {
        return Ok(std::sync::Arc::clone(units));
    }
    let units = std::sync::Arc::new(open(path)?);
    shared.insert(key, std::sync::Arc::clone(&units));
    Ok(units)
}

/// Forget the groups every shared store stamped: a lap run in-process starts
/// as a fresh process would, so its first read of a group stamps it recent
/// again (conformance E10, CLOUD-2904).
pub fn forget_uses() {
    if let Ok(shared) = SHARED.lock() {
        for units in shared.values() {
            units.forget_used();
        }
    }
}

/// The key a store is held under: its absolute path. A caller naming it
/// relative (`./.git/…`, a sweep run from its root) from two directories in
/// one process named two stores the same, and the second read the first's
/// records (#1276).
fn shared_key(path: &Path) -> std::path::PathBuf {
    std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf())
}

/// Forget this process's open of the store at `path`, before its file is
/// removed.
pub fn forget_shared(path: &Path) {
    if let Ok(mut shared) = SHARED.lock() {
        shared.remove(&shared_key(path));
    }
}

/// Forget every store this process opened through [`open_shared`], so a
/// process launched after an in-process run opens them afresh.
pub fn forget_all_shared() {
    if let Ok(mut shared) = SHARED.lock() {
        shared.clear();
    }
}

/// WHERE A RUN KEEPS ITS UNIT STORES (CLOUD-2904 AU31): the seam a run
/// carries, set when the run is built and never chosen at run time. Its real
/// implementation is [`OnDisk`]; its double, [`InMemory`], holds each store
/// over redb's own `InMemoryBackend`, so a case judges every store behaviour
/// with no file. A store is named by path in both: a path keys the store, and
/// only the disk ever makes a file at it.
///
/// Why not a redb backend over the run's filesystem: redb's `StorageBackend`
/// writes at an offset into an existing file and sets its length, and the
/// filesystem double (`vfs` 0.13 `MemoryFS`) offers neither, so the seam is
/// one level up, at the store.
pub trait Stores: Send + Sync + std::fmt::Debug {
    /// The store at `path`, made if absent, opened once and shared by every
    /// caller after.
    ///
    /// # Errors
    ///
    /// As [`open`].
    fn open(&self, path: &Path) -> Result<std::sync::Arc<Units>, OpenError>;

    /// Remove the store at `path` with every row it holds; the next
    /// [`Stores::open`] there finds it empty.
    fn remove(&self, path: &Path);

    /// Whether a store is held at `path`, without making one: a reader that
    /// must never create a store asks this before [`Stores::open`].
    fn is_file(&self, path: &Path) -> bool;

    /// The one store a run also keeps its rows in, for other checkouts to read
    /// ([`Published`]); `None` where its rows stay its own.
    fn published(&self) -> Option<std::sync::Arc<Units>> {
        None
    }

    /// The store of the repository at `root` was opened here as `units`, to be
    /// written: a run arms what follows its writes. Nothing does by default.
    fn opened(&self, _root: &Path, _units: &std::sync::Arc<Units>) {}

    /// The environment of the run these stores belong to: what a store's path
    /// and its rows' origin are read under (AU30). The host's own by default.
    fn run_env(&self) -> HostEnv {
        HostEnv::default()
    }

    /// The filesystem of the run these stores belong to: a record still being
    /// written is a directory there before it is a row here (AU31). The disk
    /// by default.
    fn files(&self) -> &dyn batten_fsio::files::Files {
        &Disk
    }
}

/// A run's `stores` with the shared store its rows are also `kept` in, handed
/// down by the entry point that publishes them (AU30): a caller below one, or
/// a case that names none, keeps its rows to itself.
#[derive(Debug)]
pub struct Published<'a> {
    /// The run's own stores.
    pub stores: &'a dyn Stores,
    /// The shared store, where there is one to open.
    pub kept: Option<std::sync::Arc<Units>>,
}

impl Stores for Published<'_> {
    fn open(&self, path: &Path) -> Result<std::sync::Arc<Units>, OpenError> {
        self.stores.open(path)
    }

    fn remove(&self, path: &Path) {
        self.stores.remove(path);
    }

    fn is_file(&self, path: &Path) -> bool {
        self.stores.is_file(path)
    }

    fn published(&self) -> Option<std::sync::Arc<Units>> {
        self.kept.clone()
    }

    fn opened(&self, root: &Path, units: &std::sync::Arc<Units>) {
        self.stores.opened(root, units);
    }

    fn run_env(&self) -> HostEnv {
        self.stores.run_env()
    }

    fn files(&self) -> &dyn batten_fsio::files::Files {
        self.stores.files()
    }
}

/// The unit stores on the disk: one open of each file per process, as redb
/// requires ([`open_shared`]).
#[derive(Debug, Clone, Copy, Default)]
pub struct OnDisk;

impl Stores for OnDisk {
    fn open(&self, path: &Path) -> Result<std::sync::Arc<Units>, OpenError> {
        open_shared(path)
    }

    fn remove(&self, path: &Path) {
        forget_shared(path);
        let _ = Disk.remove_file(path);
        let _ = Disk.remove_file(&length_sidecar(path));
    }

    fn is_file(&self, path: &Path) -> bool {
        Disk.is_file(path)
    }
}

/// The unit stores in memory: one redb `InMemoryBackend` store per path,
/// owned by this value, so two runs share nothing.
#[derive(Debug)]
pub struct InMemory {
    held: std::sync::Mutex<std::collections::BTreeMap<std::path::PathBuf, Held>>,
    /// Whether the volume is full ([`InMemory::set_full`]).
    full: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// The filesystem a record is written on before it is a row
    /// ([`InMemory::over`]).
    files: std::sync::Arc<dyn batten_fsio::files::Files>,
}

impl Default for InMemory {
    fn default() -> Self {
        Self::over(std::sync::Arc::new(Disk))
    }
}

/// One in-memory store: its bytes, and the handle a run holds open on them.
#[derive(Debug)]
struct Held {
    bytes: std::sync::Arc<redb::backends::InMemoryBackend>,
    open: Option<std::sync::Arc<Units>>,
}

impl InMemory {
    /// Stores holding nothing, for a run on `files`.
    #[must_use]
    pub fn over(files: std::sync::Arc<dyn batten_fsio::files::Files>) -> Self {
        Self {
            held: std::sync::Mutex::default(),
            full: std::sync::Arc::default(),
            files,
        }
    }

    /// Whether every later write is refused as a full volume refuses it: what
    /// is already stored still reads.
    pub fn set_full(&self, full: bool) {
        self.full.store(full, std::sync::atomic::Ordering::SeqCst);
    }

    /// Close every handle and keep the bytes, as the end of a process leaves
    /// its files: the next [`Stores::open`] reads what was committed.
    pub fn process_ended(&self) {
        if let Ok(mut held) = self.held.lock() {
            for store in held.values_mut() {
                store.open = None;
            }
        }
    }
}

/// redb's own in-memory backend, its bytes shared with the store's later opens
/// and its writes refused while the volume is full.
#[derive(Debug)]
struct Volume {
    bytes: std::sync::Arc<redb::backends::InMemoryBackend>,
    full: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl Volume {
    fn room(&self) -> Result<(), redb::BackendError> {
        if self.full.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(std::io::Error::from(std::io::ErrorKind::StorageFull).into());
        }
        Ok(())
    }
}

impl redb::StorageBackend for Volume {
    fn len(&self) -> Result<u64, redb::BackendError> {
        self.bytes.len()
    }

    fn read(&self, offset: u64, out: &mut [u8]) -> Result<(), redb::BackendError> {
        self.bytes.read(offset, out)
    }

    fn set_len(&self, len: u64) -> Result<(), redb::BackendError> {
        self.room()?;
        self.bytes.set_len(len)
    }

    fn sync_data(&self) -> Result<(), redb::BackendError> {
        self.bytes.sync_data()
    }

    fn write(&self, offset: u64, data: &[u8]) -> Result<(), redb::BackendError> {
        self.room()?;
        self.bytes.write(offset, data)
    }
}

impl Stores for InMemory {
    fn open(&self, path: &Path) -> Result<std::sync::Arc<Units>, OpenError> {
        let mut held = self
            .held
            .lock()
            .map_err(|_| OpenError::Other("the in-memory stores are poisoned".to_owned()))?;
        let store = held.entry(path.to_path_buf()).or_insert_with(|| Held {
            bytes: std::sync::Arc::default(),
            open: None,
        });
        if let Some(units) = &store.open {
            return Ok(std::sync::Arc::clone(units));
        }
        let units = std::sync::Arc::new(open_over(
            &path.to_string_lossy(),
            Volume {
                bytes: std::sync::Arc::clone(&store.bytes),
                full: std::sync::Arc::clone(&self.full),
            },
        )?);
        store.open = Some(std::sync::Arc::clone(&units));
        Ok(units)
    }

    fn remove(&self, path: &Path) {
        if let Ok(mut held) = self.held.lock() {
            held.remove(path);
        }
    }

    fn is_file(&self, path: &Path) -> bool {
        self.held.lock().is_ok_and(|held| held.contains_key(path))
    }

    fn files(&self) -> &dyn batten_fsio::files::Files {
        &*self.files
    }
}

/// The unit store a reach directory holds for its own case records
/// (CLOUD-2979): one `reach` row per finished case, keyed by the case's
/// directory name, so the directory travels whole with its records.
pub const REACH_FILE: &str = "units.redb";

/// A verdict journal line's row key in the `verdict` table (CLOUD-2979): its
/// key field, or `-` then the mutant's name for a line that has none, so a
/// later verdict for the same key replaces the earlier one, as the last line
/// for a key always won the journal's read.
#[must_use]
pub fn verdict_key(line: &str) -> String {
    let mut fields = line.trim_end_matches('\n').split('\t');
    let key = fields.next().unwrap_or_default();
    if key == "-" {
        let name = fields.nth(1).unwrap_or_default();
        format!("-\t{name}")
    } else {
        key.to_owned()
    }
}

/// A case record's files as one row value: each name then its bytes, each
/// behind its `u32` little-endian length.
#[must_use]
pub fn pack_files(files: &std::collections::BTreeMap<String, Vec<u8>>) -> Vec<u8> {
    let mut bytes = Vec::new();
    for (name, value) in files {
        for part in [name.as_bytes(), value.as_slice()] {
            bytes.extend_from_slice(&u32::try_from(part.len()).unwrap_or(u32::MAX).to_le_bytes());
            bytes.extend_from_slice(part);
        }
    }
    bytes
}

/// [`pack_files`]'s inverse, or `None` for bytes it did not write.
#[must_use]
pub fn unpack_files(mut bytes: &[u8]) -> Option<std::collections::BTreeMap<String, Vec<u8>>> {
    fn take(bytes: &mut &[u8]) -> Option<Vec<u8>> {
        let (len, rest) = bytes.split_first_chunk::<4>()?;
        let len = usize::try_from(u32::from_le_bytes(*len)).ok()?;
        let part = rest.get(..len)?.to_vec();
        *bytes = rest.get(len..)?;
        Some(part)
    }
    let mut files = std::collections::BTreeMap::new();
    while !bytes.is_empty() {
        let name = String::from_utf8(take(&mut bytes)?).ok()?;
        let value = take(&mut bytes)?;
        files.insert(name, value);
    }
    Some(files)
}

/// The bytes [`pack_files`] holds under `name`, borrowed from `bytes`: the
/// files before it are stepped over by length and none is copied. `None` where
/// it holds no such file, or for bytes it did not write.
#[must_use]
pub fn packed_file<'a>(mut bytes: &'a [u8], name: &str) -> Option<&'a [u8]> {
    fn take<'a>(bytes: &mut &'a [u8]) -> Option<&'a [u8]> {
        let (len, rest) = bytes.split_first_chunk::<4>()?;
        let len = usize::try_from(u32::from_le_bytes(*len)).ok()?;
        let part = rest.get(..len)?;
        *bytes = rest.get(len..)?;
        Some(part)
    }
    loop {
        let held = take(&mut bytes)?;
        let value = take(&mut bytes)?;
        if held == name.as_bytes() {
            return Some(value);
        }
    }
}

/// Opens or creates the store at `path`, in `MultiWriter` mode. Never retried:
/// a file another process holds exclusively is `OpenError::AlreadyOpen` at once.
///
/// # Errors
///
/// `OpenError` when the store cannot be opened or created.
pub fn open(path: &Path) -> Result<Units, OpenError> {
    open_in(path, concurrency())
}

/// A unit store held in memory under `name` (CLOUD-2904): every method of a
/// file-backed store, over redb's in-memory backend, so a receipt behaviour is
/// judged in process with no file, no repository and no lap. `name` stands in
/// for the path: it keys [`Units::store_id`], and no file is ever made at it,
/// so no length sidecar is written either.
///
/// # Errors
///
/// [`OpenError::Other`] where the backend will not create a database.
pub fn open_in_memory(name: &str) -> Result<Units, OpenError> {
    open_over(name, redb::backends::InMemoryBackend::new())
}

/// [`open_in_memory`] over `backend`.
fn open_over(name: &str, backend: impl redb::StorageBackend) -> Result<Units, OpenError> {
    let path = std::path::PathBuf::from(format!("memory:{name}"));
    let db = builder(CACHE_BYTES)
        .create_with_backend(backend)
        .map_err(|other| OpenError::Other(other.to_string()))?;
    Ok(Units {
        db,
        path,
        origin: std::sync::Mutex::new(None),
        minter: std::sync::Mutex::new(None),
        env: std::sync::Mutex::default(),
        used: std::sync::Mutex::new(std::collections::BTreeSet::new()),
        on_put: std::sync::Mutex::new(None),
        sidecar: Sidecar(None),
    })
}

/// The most of one store a process keeps in memory. redb's default is 1 GiB
/// per open store, so a run holding three open held all three whole: 4 GB
/// resident in a mutation sweep's coverage pass. What is evicted is read back
/// from the file, which the kernel caches as memory allows.
const CACHE_BYTES: usize = 64 * 1024 * 1024;

/// How every store is opened: redb's builder, keeping at most `cache` bytes.
fn builder(cache: usize) -> Builder {
    let mut builder = Builder::new();
    builder.set_cache_size(cache);
    builder
}

fn open_in(path: &Path, mode: ConcurrencyMode) -> Result<Units, OpenError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| OpenError::Other(e.to_string()))?;
    }
    // A TORN FILE IS NEVER OPENED (conformance X7): redb opens a truncated
    // file without complaint and answers from what survived, so the length the
    // last durable commit left is compared first. A kill between a commit and
    // its sidecar leaves the sidecar short, never long, so it never false-tears.
    // A SHORT FILE IS ASKED, NEVER TRUSTED (17 Dec, the lap contract at
    // receipt-close): the sidecar is a hint several writer processes race to
    // write after their commits, and redb shrinks its file on commit, so a
    // stale longer length beside an intact file read as torn and the whole
    // store was set aside (94208 bytes against a recorded 143360). A mismatch
    // now opens with redb's own integrity check, which tells a truncated file
    // from a shrunk one; only the check's refusal is torn.
    let suspect = std::fs::metadata(path).is_ok_and(|meta| is_torn(recorded_len(path), meta.len()));
    let mut builder = builder(CACHE_BYTES);
    builder.set_concurrency_mode(mode);
    builder.set_check_integrity_on_open(suspect);
    match builder.create(path) {
        Ok(db) => {
            if suspect {
                // Intact after all: the sidecar was the stale part.
                record_len(path);
            }
            Ok(Units {
                db,
                path: path.to_path_buf(),
                origin: std::sync::Mutex::new(None),
                minter: std::sync::Mutex::new(None),
                env: std::sync::Mutex::default(),
                used: std::sync::Mutex::new(std::collections::BTreeSet::new()),
                on_put: std::sync::Mutex::new(None),
                sidecar: Sidecar(Some(path.to_path_buf())),
            })
        }
        Err(DatabaseError::DatabaseAlreadyOpen) => Err(OpenError::AlreadyOpen),
        Err(_) if suspect => Err(OpenError::Torn),
        Err(other) => Err(OpenError::Other(other.to_string())),
    }
}

/// Whether a store file of `len` bytes is torn: shorter than `recorded`, the
/// length its last durable commit left. A kill between a commit and its
/// sidecar leaves the sidecar short, never long, so an unrecorded or longer
/// file is never torn.
const fn is_torn(recorded: Option<u64>, len: u64) -> bool {
    match recorded {
        Some(recorded) => len < recorded,
        None => false,
    }
}

/// The sidecar holding the store's length after its last durable commit.
#[must_use]
pub fn length_sidecar(path: &Path) -> std::path::PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".len");
    std::path::PathBuf::from(name)
}

/// The length the store's last durable commit recorded, if a sidecar holds one.
fn recorded_len(path: &Path) -> Option<u64> {
    // BOUNDED (S1): the sidecar holds one integer and its line end.
    crate::fsio::stream::whole_text(length_sidecar(path))
        .ok()?
        .trim()
        .parse()
        .ok()
}

fn definition(table: &str) -> TableDefinition<'_, &'static [u8], &'static [u8]> {
    TableDefinition::new(table)
}

/// A stored value: one flags byte, the commit's length as two bytes, the
/// commit, then with [`ORIGIN`] the step and the branch each as two length
/// bytes and the text, then the value.
fn encode(
    value: &[u8],
    commit: &str,
    flags: u8,
    origin: Option<(&str, &str)>,
    minter: Option<&str>,
) -> Vec<u8> {
    let mut out = Vec::with_capacity(3 + commit.len() + value.len());
    out.push(
        flags
            | if origin.is_some() { ORIGIN } else { 0 }
            | if minter.is_some() { MINTER } else { 0 },
    );
    let mut text = |part: &str| {
        let part = part.as_bytes();
        let len = u16::try_from(part.len()).unwrap_or(u16::MAX);
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&part[..usize::from(len)]);
    };
    text(commit);
    if let Some((step, branch)) = origin {
        text(step);
        text(branch);
    }
    if let Some(minter) = minter {
        text(minter);
    }
    out.extend_from_slice(value);
    out
}

/// The `GROUP` key of (step, branch).
fn group_key(step: &str, branch: &str) -> Vec<u8> {
    let mut key = step.as_bytes().to_vec();
    key.push(0);
    key.extend_from_slice(branch.as_bytes());
    key
}

/// The (step, branch) a `GROUP` key names.
fn group_of(key: &[u8]) -> Option<(String, String)> {
    let at = key.iter().position(|byte| *byte == 0)?;
    let (step, branch) = key.split_at(at);
    Some((
        String::from_utf8_lossy(step).into_owned(),
        String::from_utf8_lossy(&branch[1..]).into_owned(),
    ))
}

/// A `GROUP` row's stamp.
fn stamp_of(value: &[u8]) -> Option<u64> {
    Some(u64::from_le_bytes(value.get(..8)?.try_into().ok()?))
}

/// Set (step, branch)'s stamp to one above the highest in `txn`'s `GROUP`
/// table, as a row like any other so it exports and imports.
fn stamp_group(txn: &redb::WriteTransaction, step: &str, branch: &str) -> Result<(), StoreError> {
    let mut handle = txn.open_table(definition(GROUP)).map_err(fail)?;
    let mut highest = 0;
    for entry in handle.iter().map_err(fail)? {
        let (key, value) = entry.map_err(fail)?;
        if let Ok(row) = decode(key.value(), value.value()) {
            highest = highest.max(stamp_of(&row.value).unwrap_or(0));
        }
    }
    let stored = encode(&(highest + 1).to_le_bytes(), NO_ORIGIN, 0, None, None);
    handle
        .insert(group_key(step, branch).as_slice(), stored.as_slice())
        .map_err(fail)?;
    Ok(())
}

/// One length-prefixed text off the front of `rest`.
fn text<'a>(rest: &mut &'a [u8], what: &str) -> Result<&'a [u8], StoreError> {
    let [a, b, tail @ ..] = *rest else {
        return Err(fail(format!(
            "a stored row ends inside its {what}'s length"
        )));
    };
    let len = usize::from(u16::from_le_bytes([*a, *b]));
    if tail.len() < len {
        return Err(fail(format!("a stored row's {what} runs past its end")));
    }
    let (part, after) = tail.split_at(len);
    *rest = after;
    Ok(part)
}

/// A stored row's fields, borrowed from its bytes.
struct Fields<'a> {
    flags: u8,
    commit: &'a [u8],
    step: &'a [u8],
    branch: &'a [u8],
    minter: &'a [u8],
    value: &'a [u8],
}

fn fields(stored: &[u8]) -> Result<Fields<'_>, StoreError> {
    let [flags, rest @ ..] = stored else {
        return Err(fail("a stored row is shorter than its header"));
    };
    let mut rest = rest;
    let commit = text(&mut rest, "commit")?;
    let (step, branch) = if flags & ORIGIN != 0 {
        (text(&mut rest, "step")?, text(&mut rest, "branch")?)
    } else {
        (NO_ORIGIN.as_bytes(), NO_ORIGIN.as_bytes())
    };
    let minter = if flags & MINTER != 0 {
        text(&mut rest, "minter")?
    } else {
        NO_ORIGIN.as_bytes()
    };
    Ok(Fields {
        flags: *flags,
        commit,
        step,
        branch,
        minter,
        value: rest,
    })
}

fn decode(key: &[u8], stored: &[u8]) -> Result<Row, StoreError> {
    let row = fields(stored)?;
    Ok(Row {
        key: key.to_vec(),
        value: row.value.to_vec(),
        commit: String::from_utf8_lossy(row.commit).into_owned(),
        sealed: row.flags & SEALED != 0,
        exported: row.flags & EXPORTED != 0,
        step: String::from_utf8_lossy(row.step).into_owned(),
        branch: String::from_utf8_lossy(row.branch).into_owned(),
        minter: String::from_utf8_lossy(row.minter).into_owned(),
    })
}

/// The engine build a minter names: `abc` of `engine abc tool lint`.
#[must_use]
pub fn minted_by(minter: &str) -> Option<&str> {
    let mut words = minter.split(' ');
    (words.next() == Some("engine"))
        .then(|| words.next())
        .flatten()
}

/// A row's minter to encode: `None` where it has none recorded.
fn minter_of(row: &Row) -> Option<&str> {
    (row.minter != NO_ORIGIN).then_some(row.minter.as_str())
}

/// A row's origin to encode: `None` where it has none recorded.
fn origin_of(row: &Row) -> Option<(&str, &str)> {
    (row.step != NO_ORIGIN || row.branch != NO_ORIGIN)
        .then_some((row.step.as_str(), row.branch.as_str()))
}

impl Units {
    /// The run writing here reads and stops by `env` from now on. A store is
    /// opened once per process, so the last run to open it is the one named.
    pub fn run_under(&self, env: HostEnv) {
        if let Ok(mut held) = self.env.lock() {
            *held = env;
        }
    }

    /// A write's stop points, its rows written and its transaction not yet
    /// committed: `point`, and every write's own count.
    fn stop_uncommitted(&self, point: &str) -> Result<(), StoreError> {
        let env = self.env();
        batten_ambient::stop::at(&env, point);
        batten_ambient::stop::nth(&env, "N1");
        batten_ambient::stop::fail(&env, point).map_err(fail)
    }

    /// The environment of the run writing here.
    #[must_use]
    pub fn env(&self) -> HostEnv {
        self.env
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Stamp every row this process puts from now on with `step` and `branch`
    /// (CLOUD-2979): the binary supplies both, since this crate reads neither
    /// git nor the environment. An imported row keeps its own.
    pub fn set_origin(&self, step: &str, branch: &str) {
        if let Ok(mut origin) = self.origin.lock() {
            *origin = Some((step.to_owned(), branch.to_owned()));
        }
    }

    /// Stamp every row this process puts from now on with `minter`, the
    /// engine build and judging tool (CLOUD-1544 V1). An imported row keeps
    /// its own.
    pub fn set_minter(&self, minter: &str) {
        if let Ok(mut held) = self.minter.lock() {
            *held = Some(minter.to_owned());
        }
    }

    /// Record the file's length after a durable commit (conformance X7):
    /// written to a temporary file and renamed over the sidecar, so a reader
    /// sees the old length or the new one, never a torn one. Best-effort: a
    /// sidecar that cannot be written leaves the older, shorter length, which
    /// never makes an intact file read as torn.
    fn committed(&self) {
        self.sidecar.record();
    }

    /// A write transaction, the length sidecar dropped first (17 Dec, the
    /// lap contract at receipt-close): redb shrinks its file on commit, so a
    /// kill after a shrinking commit and before [`Self::committed`] left a
    /// length longer than the intact file, read as torn, and the whole store
    /// was set aside. No sidecar reads as never torn; the next commit writes
    /// it again.
    fn begin_write(&self) -> Result<redb::WriteTransaction, redb::TransactionError> {
        // Best-effort, as the sidecar is: one left in place is the old,
        // pre-commit length, which is what this guards against only when the
        // commit then shrinks the file.
        if let Sidecar(Some(path)) = &self.sidecar {
            let _ = std::fs::remove_file(length_sidecar(path));
        }
        self.db.begin_write()
    }

    fn write<T>(
        &self,
        table: &str,
        body: impl FnOnce(&mut redb::Table<'_, &'static [u8], &'static [u8]>) -> Result<T, StoreError>,
    ) -> Result<T, StoreError> {
        let mut txn = self.begin_write().map_err(fail)?;
        txn.set_durability(COMMIT_DURABILITY).map_err(fail)?;
        let out = {
            let mut handle = txn.open_table(definition(table)).map_err(fail)?;
            body(&mut handle)?
        };
        txn.commit().map_err(fail)?;
        self.committed();
        Ok(out)
    }

    fn rows(&self, table: &str) -> Result<Vec<Row>, StoreError> {
        let txn = self.db.begin_read().map_err(fail)?;
        let handle = match txn.open_table(definition(table)) {
            Ok(handle) => handle,
            Err(redb::TableError::TableDoesNotExist(_)) => return Ok(Vec::new()),
            Err(other) => return Err(fail(other)),
        };
        let mut out = Vec::new();
        for entry in handle.iter().map_err(fail)? {
            let (key, value) = entry.map_err(fail)?;
            out.push(decode(key.value(), value.value())?);
        }
        Ok(out)
    }

    /// This store's identity among the stores sharing one clone: 16 hex of
    /// the BLAKE3 of its file's canonical path. A pull's "already read this
    /// slot" marker is per store (CLOUD-3044 D14, conformance A3b): two stores
    /// in one git directory each pull what the other published.
    #[must_use]
    pub fn store_id(&self) -> String {
        let path = std::fs::canonicalize(&self.path).unwrap_or_else(|_| self.path.clone());
        let hash = blake3::hash(path.as_os_str().as_encoded_bytes());
        hash.to_hex()[..16].to_owned()
    }

    /// One row's value, or `None` when the table has no such key.
    ///
    /// # Errors
    ///
    /// `StoreError` when the underlying store fails.
    pub fn get(&self, table: &str, key: &[u8]) -> Result<Option<Vec<u8>>, StoreError> {
        Ok(self.row(table, key)?.map(|row| row.value))
    }

    /// One whole row, or `None` when the table has no such key.
    ///
    /// # Errors
    ///
    /// `StoreError` when the underlying store fails.
    pub fn row(&self, table: &str, key: &[u8]) -> Result<Option<Row>, StoreError> {
        let txn = self.db.begin_read().map_err(fail)?;
        let handle = match txn.open_table(definition(table)) {
            Ok(handle) => handle,
            Err(redb::TableError::TableDoesNotExist(_)) => return Ok(None),
            Err(other) => return Err(fail(other)),
        };
        match handle.get(key).map_err(fail)? {
            Some(stored) => Ok(Some(decode(key, stored.value())?)),
            None => Ok(None),
        }
    }

    /// Writes one row in one durable transaction, unsealed and unexported.
    ///
    /// # Errors
    ///
    /// `StoreError` when the underlying store fails.
    pub fn put(
        &self,
        table: &str,
        key: &[u8],
        value: &[u8],
        commit: &str,
    ) -> Result<(), StoreError> {
        self.put_flagged(table, key, (value, commit), 0)?;
        // PUBLISHED WHEN WRITTEN (CLOUD-1544): the store wakes the publisher, so
        // no caller can forget and none publishes the whole set at its end.
        let notify = self.on_put.lock().map_err(fail)?.clone();
        if let Some(notify) = notify {
            notify(table, &[key]);
        }
        Ok(())
    }

    /// [`Units::put`] for a row only this checkout can read: written marked
    /// exported in the one transaction, and the publisher is not woken. Marked
    /// by a second commit, a kill between the two left a row that was then
    /// published, and every slot cost two waits for the disk.
    ///
    /// # Errors
    ///
    /// `StoreError` when the underlying store fails.
    pub fn put_unshared(
        &self,
        table: &str,
        key: &[u8],
        value: &[u8],
        commit: &str,
    ) -> Result<(), StoreError> {
        self.put_flagged(table, key, (value, commit), EXPORTED)
    }

    /// The one transaction both puts make, `flags` stored with the row.
    fn put_flagged(
        &self,
        table: &str,
        key: &[u8],
        (value, commit): (&[u8], &str),
        flags: u8,
    ) -> Result<(), StoreError> {
        refuse_unread(table, key, value)?;
        let origin = self.origin.lock().map_err(fail)?.clone();
        let stored = encode(
            value,
            commit,
            flags,
            origin
                .as_ref()
                .map(|(step, branch)| (step.as_str(), branch.as_str())),
            self.minter.lock().map_err(fail)?.as_deref(),
        );
        // THE ROW AND ITS GROUP'S RECENCY IN ONE TRANSACTION (CLOUD-2979): a
        // kill between them can never leave a row its group does not cover.
        let mut txn = self.begin_write().map_err(fail)?;
        txn.set_durability(COMMIT_DURABILITY).map_err(fail)?;
        {
            let mut handle = txn.open_table(definition(table)).map_err(fail)?;
            // A ROW WRITTEN AS IT STANDS IS NO WRITE (conformance A1, A3b): it
            // restamped its group, and the restamped `group` row was the one
            // push every zero-change lap made. Nothing is inserted, stamped or
            // published; the transaction is dropped.
            let unchanged = handle
                .get(key)
                .map_err(fail)?
                .is_some_and(|held| held.value() == stored.as_slice());
            if unchanged {
                return Ok(());
            }
            handle.insert(key, stored.as_slice()).map_err(fail)?;
        }
        if let Some((step, branch)) = &origin {
            stamp_group(&txn, step, branch)?;
        }
        // K3, THE ROW WRITTEN AND NOT COMMITTED (conformance X1–X4, X15): a
        // case holds or fails here; a release build passes straight through.
        self.stop_uncommitted("K3")?;
        txn.commit().map_err(fail)?;
        self.committed();
        Ok(())
    }

    /// [`Units::put`] for many rows in ONE durable transaction: each row is
    /// stored exactly as `put` would store it, the group is stamped once, and
    /// the publisher is woken once.
    ///
    /// **ONE COMMIT, NOT ONE PER ROW (CLOUD-3050).** A commit at
    /// `COMMIT_DURABILITY` syncs the file. A mutate pull wrote each pulled
    /// verdict through `put`, and a stack sample of a cold pull found every
    /// frame in that per-row `sync_data`: one fsync per row, minutes of a
    /// fresh lap before its first step. All rows land or none do, so a kill
    /// mid-batch leaves the store as it was, and a re-pull writes them again.
    ///
    /// # Errors
    ///
    /// `StoreError` when the underlying store fails.
    pub fn put_many(
        &self,
        table: &str,
        rows: &[(&[u8], &[u8])],
        commit: &str,
    ) -> Result<(), StoreError> {
        if rows.is_empty() {
            return Ok(());
        }
        for (key, value) in rows {
            refuse_unread(table, key, value)?;
        }
        let origin = self.origin.lock().map_err(fail)?.clone();
        let tag = origin
            .as_ref()
            .map(|(step, branch)| (step.as_str(), branch.as_str()));
        let minter = self.minter.lock().map_err(fail)?.clone();
        let mut txn = self.begin_write().map_err(fail)?;
        txn.set_durability(COMMIT_DURABILITY).map_err(fail)?;
        {
            let mut handle = txn.open_table(definition(table)).map_err(fail)?;
            for (key, value) in rows {
                let stored = encode(value, commit, 0, tag, minter.as_deref());
                handle.insert(*key, stored.as_slice()).map_err(fail)?;
            }
        }
        if let Some((step, branch)) = &origin {
            stamp_group(&txn, step, branch)?;
        }
        // K13, THE ROWS WRITTEN AND NOT COMMITTED (conformance X1–X4, X15).
        self.stop_uncommitted("K13")?;
        txn.commit().map_err(fail)?;
        self.committed();
        let notify = self.on_put.lock().map_err(fail)?.clone();
        if let Some(notify) = notify {
            let keys: Vec<&[u8]> = rows.iter().map(|(key, _)| *key).collect();
            notify(table, &keys);
        }
        Ok(())
    }

    /// The rows of `table` not yet on the shared store, in key order.
    ///
    /// # Errors
    ///
    /// `StoreError` when the underlying store fails.
    pub fn unexported(&self, table: &str) -> Result<Vec<Row>, StoreError> {
        let txn = self.db.begin_read().map_err(fail)?;
        let handle = match txn.open_table(definition(table)) {
            Ok(handle) => handle,
            Err(redb::TableError::TableDoesNotExist(_)) => return Ok(Vec::new()),
            Err(other) => return Err(fail(other)),
        };
        let mut out = Vec::new();
        for entry in handle.iter().map_err(fail)? {
            let (key, value) = entry.map_err(fail)?;
            // THE FLAGS BYTE FIRST (CLOUD-2904): a store of a million exported
            // receipts decoded every one, four allocations each, on every lap
            // that asked for the few it had not pushed (F4, 7 s a lap). A row
            // too short for its header is decoded, so it fails as it did.
            if value
                .value()
                .first()
                .is_some_and(|flags| flags & EXPORTED != 0)
            {
                continue;
            }
            out.push(decode(key.value(), value.value())?);
        }
        Ok(out)
    }

    /// Call `notify` after every `put` this store commits from now on.
    pub fn on_put(&self, notify: Wake) {
        if let Ok(mut held) = self.on_put.lock() {
            *held = Some(notify);
        }
    }

    /// Mark the (step, branch) group used, once per process (CLOUD-2979): the
    /// first time a process answers from a row of that group, it is the most
    /// recent group; every later call is free, so a thousand reads write once.
    ///
    /// # Errors
    ///
    /// `StoreError` when the underlying store fails.
    pub fn used(&self, step: &str, branch: &str) -> Result<(), StoreError> {
        let group = (step.to_owned(), branch.to_owned());
        if !self.used.lock().map_err(fail)?.insert(group) {
            return Ok(());
        }
        let mut txn = self.begin_write().map_err(fail)?;
        txn.set_durability(COMMIT_DURABILITY).map_err(fail)?;
        stamp_group(&txn, step, branch)?;
        txn.commit().map_err(fail)?;
        self.committed();
        Ok(())
    }

    /// Forget the groups this handle stamped, as a fresh process holds none:
    /// the per-process half of [`Units::used`], so its once-per-process rule
    /// is judged on one in-memory store (CLOUD-2904).
    pub fn forget_used(&self) {
        if let Ok(mut used) = self.used.lock() {
            used.clear();
        }
    }

    /// The bytes the store holds, by redb's own statistic: never the file's
    /// length, which a delete never shrinks (CLOUD-2979).
    ///
    /// # Errors
    ///
    /// `StoreError` when the underlying store fails.
    pub fn stored_bytes(&self) -> Result<u64, StoreError> {
        let txn = self.begin_write().map_err(fail)?;
        let bytes = txn.stats().map_err(fail)?.stored_bytes();
        txn.abort().map_err(fail)?;
        Ok(bytes)
    }

    /// Remove every row of the (step, branch) group from every table, and the
    /// group's own `GROUP` row, in one transaction: a kill leaves the group
    /// whole or gone (CLOUD-2979). `keep` names keys that stay, by table.
    ///
    /// # Errors
    ///
    /// `StoreError` when the underlying store fails.
    pub fn remove_group(
        &self,
        step: &str,
        branch: &str,
        keep: &dyn Fn(&str, &[u8]) -> bool,
    ) -> Result<(), StoreError> {
        let mut doomed: Vec<(&str, Vec<u8>)> = Vec::new();
        for table in TABLES.iter().filter(|table| **table != GROUP) {
            for row in self.rows(table)? {
                if row.step == step && row.branch == branch && !keep(table, &row.key) {
                    doomed.push((table, row.key));
                }
            }
        }
        let mut txn = self.begin_write().map_err(fail)?;
        txn.set_durability(COMMIT_DURABILITY).map_err(fail)?;
        for (table, key) in &doomed {
            let mut handle = txn.open_table(definition(table)).map_err(fail)?;
            handle.remove(key.as_slice()).map_err(fail)?;
        }
        {
            let mut handle = txn.open_table(definition(GROUP)).map_err(fail)?;
            handle
                .remove(group_key(step, branch).as_slice())
                .map_err(fail)?;
        }
        txn.commit().map_err(fail)?;
        self.committed();
        Ok(())
    }

    /// Each group's stamp, by (step, branch).
    ///
    /// # Errors
    ///
    /// `StoreError` when the underlying store fails.
    pub fn groups(&self) -> Result<std::collections::BTreeMap<(String, String), u64>, StoreError> {
        Ok(self
            .rows(GROUP)?
            .into_iter()
            .filter_map(|row| Some((group_of(&row.key)?, stamp_of(&row.value)?)))
            .collect())
    }

    /// What `read` makes of one row's value, lent from the store's own page and
    /// never copied, or `None` when the table has no such key: a reader after
    /// one part of a large value pays for that part.
    ///
    /// # Errors
    ///
    /// `StoreError` when the underlying store fails.
    pub fn read<T>(
        &self,
        table: &str,
        key: &[u8],
        read: impl FnOnce(&[u8]) -> T,
    ) -> Result<Option<T>, StoreError> {
        let txn = self.db.begin_read().map_err(fail)?;
        let handle = match txn.open_table(definition(table)) {
            Ok(handle) => handle,
            Err(redb::TableError::TableDoesNotExist(_)) => return Ok(None),
            Err(other) => return Err(fail(other)),
        };
        match handle.get(key).map_err(fail)? {
            Some(stored) => Ok(Some(read(fields(stored.value())?.value))),
            None => Ok(None),
        }
    }

    /// Every key of a table, in order, no value copied.
    ///
    /// # Errors
    ///
    /// `StoreError` when the underlying store fails.
    pub fn keys(&self, table: &str) -> Result<Vec<Vec<u8>>, StoreError> {
        let txn = self.db.begin_read().map_err(fail)?;
        let handle = match txn.open_table(definition(table)) {
            Ok(handle) => handle,
            Err(redb::TableError::TableDoesNotExist(_)) => return Ok(Vec::new()),
            Err(other) => return Err(fail(other)),
        };
        let mut out = Vec::new();
        for entry in handle.iter().map_err(fail)? {
            out.push(entry.map_err(fail)?.0.value().to_vec());
        }
        Ok(out)
    }

    /// Every row of a table, in key order.
    ///
    /// # Errors
    ///
    /// `StoreError` when the underlying store fails.
    pub fn scan(&self, table: &str) -> Result<Vec<Row>, StoreError> {
        self.rows(table)
    }

    /// Every row of a table whose key starts with `prefix`, in key order: one
    /// range read, so a step's records are listed without the whole table
    /// (CLOUD-3044).
    ///
    /// # Errors
    ///
    /// `StoreError` when the underlying store fails.
    pub fn scan_prefix(&self, table: &str, prefix: &[u8]) -> Result<Vec<Row>, StoreError> {
        let txn = self.db.begin_read().map_err(fail)?;
        let handle = match txn.open_table(definition(table)) {
            Ok(handle) => handle,
            Err(redb::TableError::TableDoesNotExist(_)) => return Ok(Vec::new()),
            Err(other) => return Err(fail(other)),
        };
        let mut out = Vec::new();
        for entry in handle.range(prefix..).map_err(fail)? {
            let (key, value) = entry.map_err(fail)?;
            if !key.value().starts_with(prefix) {
                break;
            }
            out.push(decode(key.value(), value.value())?);
        }
        Ok(out)
    }

    /// Marks these rows sealed, in one transaction. A key with no row is skipped.
    ///
    /// # Errors
    ///
    /// `StoreError` when the underlying store fails.
    pub fn seal(&self, table: &str, keys: &[&[u8]]) -> Result<(), StoreError> {
        self.set_flag(table, keys, SEALED)
    }

    /// Records that these rows are on the shared ref, after a successful swap.
    ///
    /// # Errors
    ///
    /// `StoreError` when the underlying store fails.
    pub fn mark_exported(&self, table: &str, keys: &[&[u8]]) -> Result<(), StoreError> {
        self.set_flag(table, keys, EXPORTED)
    }

    /// [`Units::mark_exported`] for rows whose value is still the one pushed
    /// (CLOUD-3044, conformance F5): a row rewritten while its push was in
    /// flight is a newer row the push never carried, so it stays unexported
    /// and the next drain publishes it. Marked by key alone, a step record
    /// closed during the push of its owed copy was recorded as published and
    /// never was, and a fresh container wrote it again.
    ///
    /// # Errors
    ///
    /// `StoreError` when the underlying store fails.
    pub fn mark_exported_unchanged(
        &self,
        table: &str,
        pushed: &[(&[u8], &[u8])],
    ) -> Result<(), StoreError> {
        self.write(table, |handle| {
            for (key, value) in pushed {
                let stored = match handle.get(*key).map_err(fail)? {
                    Some(stored) => stored.value().to_vec(),
                    None => continue,
                };
                if decode(key, &stored)?.value.as_slice() != *value {
                    continue;
                }
                let mut updated = stored;
                if let Some(flags) = updated.first_mut() {
                    *flags |= EXPORTED;
                }
                handle.insert(*key, updated.as_slice()).map_err(fail)?;
            }
            Ok(())
        })
    }

    fn set_flag(&self, table: &str, keys: &[&[u8]], flag: u8) -> Result<(), StoreError> {
        self.write(table, |handle| {
            for key in keys {
                let stored = match handle.get(*key).map_err(fail)? {
                    Some(stored) => stored.value().to_vec(),
                    None => continue,
                };
                let mut updated = stored;
                if let Some(flags) = updated.first_mut() {
                    *flags |= flag;
                }
                handle.insert(*key, updated.as_slice()).map_err(fail)?;
            }
            Ok(())
        })
    }

    /// Deletes one row. Deleting an absent key is not an error.
    ///
    /// # Errors
    ///
    /// `StoreError` when the underlying store fails.
    pub fn delete(&self, table: &str, key: &[u8]) -> Result<(), StoreError> {
        self.write(table, |handle| {
            handle.remove(key).map_err(fail)?;
            Ok(())
        })
    }

    /// Remove, in one transaction, every row of `table` that engine build
    /// `build` minted (CLOUD-1544 V2): a row whose minter reads
    /// `engine <build> tool …`. A row another build minted, or one with no
    /// minter recorded, stays. How many rows went.
    ///
    /// # Errors
    ///
    /// `StoreError` when the underlying store fails.
    pub fn revoke(&self, table: &str, build: &str) -> Result<usize, StoreError> {
        self.bury_where(table, "-", &|row| minted_by(&row.minter) == Some(build))
    }

    /// Buries every live row of `table` that `step` wrote and whose body
    /// records a failed run (an `exit` field), under `commit`. How many went.
    ///
    /// # Errors
    ///
    /// `StoreError` when the underlying store fails.
    pub fn revoke_failures(
        &self,
        table: &str,
        step: &str,
        commit: &str,
    ) -> Result<usize, StoreError> {
        // THE STEP IS THE KEY'S PREFIX (`<step id> 0x00 <content key>`,
        // CLOUD-2979), never the origin tag, which names the step only where
        // the process exported it and reads `-` everywhere else.
        let prefix = [step.as_bytes(), &[0]].concat();
        self.bury_where(table, commit, &|row| {
            row.key.starts_with(&prefix)
                && std::str::from_utf8(&row.value).is_ok_and(|body| {
                    body.lines()
                        .next()
                        .is_some_and(|first| first.split_whitespace().any(|field| field == "exit"))
                })
        })
    }

    /// Buries each live row of `table` that `doomed` selects (A REVOCATION
    /// THAT DELETES IS UNDONE BY THE NEXT PULL, #1276): the tombstone and its
    /// burial list are published like any put, so the row stays revoked in
    /// every store that pulls them.
    fn bury_where(
        &self,
        table: &str,
        commit: &str,
        doomed: &dyn Fn(&Row) -> bool,
    ) -> Result<usize, StoreError> {
        let keys: Vec<Vec<u8>> = self
            .rows(table)?
            .into_iter()
            .filter(|row| !is_tombstone(&row.value) && !is_burial_list(&row.key) && doomed(row))
            .map(|row| row.key)
            .collect();
        for key in &keys {
            self.bury(table, key, commit)?;
        }
        Ok(keys.len())
    }

    /// Applies a pulled burial list to the key it guards, in a table whose
    /// held keys a pull never replaces: the list is merged, and a held body it
    /// names becomes a tombstone. Whether the store changed.
    ///
    /// # Errors
    ///
    /// `StoreError` when the underlying store fails.
    pub fn import_burials(&self, table: &str, pulled: &Row) -> Result<bool, StoreError> {
        let Some(guarded) = pulled.key.strip_suffix(BURIED) else {
            return Ok(false);
        };
        let mut changed = self.settle(table, pulled)?;
        let lines = self
            .get(table, &pulled.key)?
            .map_or_default(|value| burials(&value));
        if let Some(held) = self.get(table, guarded)?
            && !is_tombstone(&held)
            && lines.contains(&burial(&held))
        {
            self.put(table, guarded, TOMBSTONE, &pulled.commit)?;
            changed = true;
        }
        Ok(changed)
    }

    /// Deletes, in one transaction, every row whose `commit` fails `keep`.
    ///
    /// # Errors
    ///
    /// `StoreError` when the underlying store fails.
    pub fn retain(&self, table: &str, keep: &dyn Fn(&str) -> bool) -> Result<(), StoreError> {
        let doomed: Vec<Vec<u8>> = self
            .rows(table)?
            .into_iter()
            .filter(|row| !keep(&row.commit))
            .map(|row| row.key)
            .collect();
        if doomed.is_empty() {
            return Ok(());
        }
        self.write(table, |handle| {
            for key in &doomed {
                handle.remove(key.as_slice()).map_err(fail)?;
            }
            Ok(())
        })
    }

    /// The rows not yet exported, as one chunk per commit, in commit order.
    ///
    /// # Errors
    ///
    /// `StoreError` when the underlying store fails.
    pub fn export(&self, table: &str) -> Result<Vec<Chunk>, StoreError> {
        let mut by_commit: std::collections::BTreeMap<String, Vec<Row>> =
            std::collections::BTreeMap::default();
        for row in self.unexported(table)? {
            by_commit.entry(row.commit.clone()).or_default().push(row);
        }
        Ok(by_commit
            .into_iter()
            .map(|(commit, rows)| Chunk {
                keys: rows.iter().map(|row| row.key.clone()).collect(),
                bytes: encode_chunk(&rows),
                commit,
            })
            .collect())
    }

    /// Delete `key` as data (CLOUD-1544): its held body joins the key's
    /// burial list and the row becomes a [`TOMBSTONE`], both published like
    /// any put. A key with no live row is left as it is.
    ///
    /// # Errors
    ///
    /// `StoreError` when the underlying store fails.
    pub fn bury(&self, table: &str, key: &[u8], commit: &str) -> Result<(), StoreError> {
        let Some(held) = self.get(table, key)? else {
            return Ok(());
        };
        if is_tombstone(&held) {
            return Ok(());
        }
        let list = buried_key(key);
        let mut lines = self.get(table, &list)?.map_or_default(|v| burials(&v));
        lines.insert(burial(&held));
        let joined: String = lines.iter().fold(String::new(), |mut acc, line| {
            acc.push_str(line);
            acc.push('\n');
            acc
        });
        self.put(table, &list, joined.as_bytes(), commit)?;
        self.put(table, key, TOMBSTONE, commit)
    }

    /// Settle a pulled row of a [`MUTABLE`] table against the held one, and
    /// whether the store changed. No clock decides it, only what was buried:
    ///
    /// - a burial list is the union of both, so a burial is never forgotten;
    /// - a pulled body this store has buried is ignored, so no stale copy in
    ///   any slot revives it;
    /// - a pulled tombstone replaces a held body it buries;
    /// - a pulled body fills an absent key or replaces a tombstone;
    /// - two different live bodies keep the held one.
    ///
    /// Burial lists are settled before the rows they guard when a caller
    /// settles a slot's rows in key order, since `<key>.buried` sorts after
    /// `<key>`: callers settle lists first (see [`is_burial_list`]).
    ///
    /// # Errors
    ///
    /// `StoreError` when the underlying store fails.
    pub fn settle(&self, table: &str, pulled: &Row) -> Result<bool, StoreError> {
        let held = self.row(table, &pulled.key)?;
        if is_burial_list(&pulled.key) {
            let mut lines = burials(&pulled.value);
            let before = held.as_ref().map_or_default(|row| burials(&row.value));
            if before.is_superset(&lines) {
                return Ok(false);
            }
            lines.extend(before);
            let joined: String = lines.iter().fold(String::new(), |mut acc, line| {
                acc.push_str(line);
                acc.push('\n');
                acc
            });
            self.put(table, &pulled.key, joined.as_bytes(), &pulled.commit)?;
            return Ok(true);
        }
        let buried = self
            .get(table, &buried_key(&pulled.key))?
            .map_or_default(|v| burials(&v));
        let take = match held.as_ref().map(|row| row.value.as_slice()) {
            None => is_tombstone(&pulled.value) || !buried.contains(&burial(&pulled.value)),
            Some(held) if held == pulled.value.as_slice() => false,
            Some(held) if is_tombstone(&pulled.value) => buried.contains(&burial(held)),
            Some(held) if is_tombstone(held) => !buried.contains(&burial(&pulled.value)),
            Some(_) => false,
        };
        if take {
            let flags = EXPORTED | if pulled.sealed { SEALED } else { 0 };
            let stored = encode(
                &pulled.value,
                &pulled.commit,
                flags,
                origin_of(pulled),
                minter_of(pulled),
            );
            self.write(table, |handle| {
                handle
                    .insert(pulled.key.as_slice(), stored.as_slice())
                    .map_err(fail)?;
                Ok(())
            })?;
        }
        Ok(take)
    }

    /// Writes a pulled chunk's rows, already marked exported, keeping every
    /// other field. STREAMED: a row's stored bytes differ from the chunk's
    /// only in the flags, so none is decoded into an owned [`Row`]. A chunk
    /// malformed anywhere writes nothing.
    ///
    /// # Errors
    ///
    /// `StoreError` when the chunk is malformed or the underlying store fails.
    pub fn import(&self, table: &str, bytes: &[u8]) -> Result<(), StoreError> {
        self.write(table, |handle| {
            let mut left = bytes;
            let mut stored = Vec::new();
            while let Some((key, row)) = next_row(&mut left)? {
                stored.clear();
                stored.push(fields(row)?.flags | EXPORTED);
                stored.extend_from_slice(row.get(1..).unwrap_or_default());
                handle.insert(key, stored.as_slice()).map_err(fail)?;
            }
            Ok(())
        })
    }
}

/// A chunk is a sequence of `u32 key length, key, u32 stored length, stored`,
/// all little-endian, where `stored` is the row's encoded value.
fn encode_chunk(rows: &[Row]) -> Vec<u8> {
    let mut out = Vec::new();
    for row in rows {
        let flags = if row.sealed { SEALED } else { 0 };
        let stored = encode(
            &row.value,
            &row.commit,
            flags,
            origin_of(row),
            minter_of(row),
        );
        for part in [row.key.as_slice(), stored.as_slice()] {
            let len = u32::try_from(part.len()).unwrap_or(u32::MAX);
            out.extend_from_slice(&len.to_le_bytes());
            out.extend_from_slice(part);
        }
    }
    out
}

/// One row as a chunk of one, the bytes the shared store keeps per row
/// (CLOUD-1544): `import` reads it back.
#[must_use]
pub fn encode_row(row: &Row) -> Vec<u8> {
    encode_chunk(std::slice::from_ref(row))
}

/// One exported row read back: what [`encode_row`] wrote, or `None` where the
/// bytes are not one row (CLOUD-1544's shared retention reads each slot blob).
#[must_use]
pub fn decode_row(bytes: &[u8]) -> Option<Row> {
    let mut rows = decode_chunk(bytes).ok()?;
    (rows.len() == 1).then(|| rows.remove(0))
}

/// A [`GROUP`] row's (step, branch) and its recency stamp.
#[must_use]
pub fn group_stamp(row: &Row) -> Option<((String, String), u64)> {
    Some((group_of(&row.key)?, stamp_of(&row.value)?))
}

/// One row of a chunk, borrowed: its key and its stored bytes.
type Borrowed<'a> = (&'a [u8], &'a [u8]);

/// The next row off the front of `bytes`, or `None` at the chunk's end.
fn next_row<'a>(bytes: &mut &'a [u8]) -> Result<Option<Borrowed<'a>>, StoreError> {
    fn take<'a>(bytes: &mut &'a [u8]) -> Result<&'a [u8], StoreError> {
        let Some((len, rest)) = bytes.split_first_chunk::<4>() else {
            return Err(fail("a chunk ends inside a length"));
        };
        let len = usize::try_from(u32::from_le_bytes(*len)).map_err(fail)?;
        if rest.len() < len {
            return Err(fail("a chunk ends inside a record"));
        }
        let (part, rest) = rest.split_at(len);
        *bytes = rest;
        Ok(part)
    }
    if bytes.is_empty() {
        return Ok(None);
    }
    Ok(Some((take(bytes)?, take(bytes)?)))
}

fn decode_chunk(mut bytes: &[u8]) -> Result<Vec<Row>, StoreError> {
    let mut rows = Vec::new();
    while let Some((key, stored)) = next_row(&mut bytes)? {
        rows.push(decode(key, stored)?);
    }
    Ok(rows)
}

/// CLOSING RE-RECORDS THE LENGTH (conformance X7): redb gives trailing free
/// space back when the last handle closes, so a file shorter than its last
/// commit is the normal closed state and the sidecar follows it down.
/// Declared after [`Units::db`], so it drops after the database has closed.
///
/// Holds the store's file, `None` for a store in memory: that one has no file
/// and so no length to keep, and its name is never used as a path (each write
/// once tried to remove `memory:<name>.len` from the working directory).
#[derive(Debug, PartialEq, Eq)]
struct Sidecar(Option<std::path::PathBuf>);

impl Sidecar {
    /// Record the file's length as it stands.
    fn record(&self) {
        if let Self(Some(path)) = self {
            record_len(path);
        }
    }
}

impl Drop for Sidecar {
    fn drop(&mut self) {
        self.record();
    }
}

/// Record the file's length after a durable commit or a close (conformance
/// X7): through `durable::replace_as`, so a reader sees the old length or the
/// new one, never a torn one. `Atomic`, not `Synced`: the sidecar is a hint a
/// crash may lose, never a record. Best-effort.
fn record_len(path: &Path) {
    let Ok(meta) = std::fs::metadata(path) else {
        return;
    };
    let _ = batten_fsio::durable::replace_as(
        length_sidecar(path),
        meta.len().to_string(),
        batten_fsio::durable::Persist::Atomic,
    );
}

#[cfg(test)]
#[expect(
    clippy::expect_used,
    reason = "a fixture that cannot be written is a broken test, not a reachable path"
)]
mod tests {
    /// An in-memory backend counting the reads that reach it.
    #[derive(Debug, Default)]
    struct Counted {
        bytes: redb::backends::InMemoryBackend,
        reads: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    }

    impl redb::StorageBackend for Counted {
        fn len(&self) -> Result<u64, redb::BackendError> {
            self.bytes.len()
        }
        fn read(&self, offset: u64, out: &mut [u8]) -> Result<(), redb::BackendError> {
            self.reads
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            self.bytes.read(offset, out)
        }
        fn set_len(&self, len: u64) -> Result<(), redb::BackendError> {
            self.bytes.set_len(len)
        }
        fn sync_data(&self) -> Result<(), redb::BackendError> {
            self.bytes.sync_data()
        }
        fn write(&self, offset: u64, data: &[u8]) -> Result<(), redb::BackendError> {
            self.bytes.write(offset, data)
        }
    }

    /// How many reads reach the backend in a second scan of 2 MiB of rows,
    /// over a store keeping `cache` bytes.
    fn second_scan_reads(cache: usize) -> usize {
        use redb::{ReadableDatabase as _, ReadableTable as _};
        const ROWS: redb::TableDefinition<u64, &[u8]> = redb::TableDefinition::new("rows");
        let backend = Counted::default();
        let reads = std::sync::Arc::clone(&backend.reads);
        let db = super::builder(cache)
            .create_with_backend(backend)
            .expect("create");
        let write = db.begin_write().expect("begin a write");
        {
            let mut table = write.open_table(ROWS).expect("open to write");
            for row in 0..512 {
                table.insert(row, [7_u8; 4096].as_slice()).expect("insert");
            }
        }
        write.commit().expect("commit");
        let scan = || {
            let read = db.begin_read().expect("begin a read");
            let table = read.open_table(ROWS).expect("open to read");
            assert_eq!(table.iter().expect("scan").count(), 512);
        };
        scan();
        let before = reads.load(std::sync::atomic::Ordering::Relaxed);
        scan();
        reads.load(std::sync::atomic::Ordering::Relaxed) - before
    }

    /// A STORE KEEPS ONLY ITS BOUND IN MEMORY: a scan of more than the bound
    /// reads the backend again, and a scan within it does not.
    ///
    /// Fails by: a store opened with redb's default, which kept every store a
    /// long run opened whole in memory.
    #[test]
    fn a_store_keeps_no_more_than_its_bound_in_memory() {
        assert!(second_scan_reads(128 * 1024) > 0, "past the bound, evicted");
        assert_eq!(second_scan_reads(super::CACHE_BYTES), 0, "within it, kept");
    }

    /// What one script of opens, puts, reads, deletes and removals observes
    /// through `stores` at `path`, in order.
    fn store_transcript(stores: &dyn super::Stores, path: &std::path::Path) -> Vec<String> {
        let mut seen = vec![format!("held before open {}", stores.is_file(path))];
        let units = stores.open(path).expect("open");
        seen.push(format!("held after open {}", stores.is_file(path)));
        units.put(super::STEP, b"a", b"one", "c1").expect("put a");
        units.put(super::STEP, b"b", b"two", "c1").expect("put b");
        units
            .put(super::REACH, b"a", b"other table", "c2")
            .expect("put reach");
        units
            .put(super::STEP, b"a", b"one again", "c3")
            .expect("rewrite a");
        seen.push(format!(
            "{:?}",
            units.get(super::STEP, b"a").expect("get a")
        ));
        seen.push(format!(
            "{:?}",
            units.get(super::STEP, b"z").expect("get absent")
        ));
        seen.push(format!("{:?}", units.scan(super::STEP).expect("scan")));
        units.delete(super::STEP, b"b").expect("delete b");
        let again = stores.open(path).expect("reopen");
        seen.push(format!("shared {}", std::sync::Arc::ptr_eq(&units, &again)));
        seen.push(format!(
            "{:?}",
            again.scan(super::STEP).expect("scan after delete")
        ));
        seen.push(format!(
            "{:?}",
            again.scan(super::REACH).expect("scan reach")
        ));
        drop((units, again));
        stores.remove(path);
        seen.push(format!("held after removal {}", stores.is_file(path)));
        let fresh = stores.open(path).expect("open after removal");
        seen.push(format!(
            "{:?}",
            fresh.scan(super::STEP).expect("scan fresh")
        ));
        seen.push(format!(
            "{:?}",
            fresh.scan(super::REACH).expect("scan fresh reach")
        ));
        fresh
            .put(super::STEP, b"c", b"three", "c4")
            .expect("put after removal");
        seen.push(format!(
            "{:?}",
            fresh.scan(super::STEP).expect("scan refilled")
        ));
        drop(fresh);
        stores.remove(path);
        seen
    }

    // CONTRACT: unit_stores
    /// THE IN-MEMORY STORES ANSWER WHAT THE DISK'S DO (CLOUD-2904 AU31): the
    /// same script of opens, puts, a rewrite, reads, a delete, a reopen and a
    /// removal, run against `OnDisk` and `InMemory`, observes the same rows:
    /// a reopen is the same shared store, and a removed store opens empty.
    ///
    /// Fails by: the double keeping a first write over a rewrite, mixing
    /// tables, opening a second store at one path, or keeping rows past a
    /// removal.
    #[test]
    fn the_in_memory_stores_answer_what_the_disk_stores_answer() {
        let root =
            std::env::temp_dir().join(format!("batten-stores-contract-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let path = root.join(super::REACH_FILE);
        let disk = store_transcript(&super::OnDisk, &path);
        let _ = std::fs::remove_dir_all(&root);
        let memory = store_transcript(&super::InMemory::default(), &path);
        assert_eq!(memory, disk, "the in-memory stores answer as the disk's");
        assert!(!path.exists(), "the in-memory stores made no file");
        // THE RECORDED BASE: what redb on the disk answered, committed as
        // `batten_facts__unit_store__tests__the_in_memory_stores_answer_what_the_disk_stores_answer.snap`.
        insta::assert_snapshot!(disk.join("\n"));
    }

    /// Fails by: a full volume taking a write, losing a row it already held,
    /// or refusing writes once there is room again.
    #[test]
    fn a_full_volume_refuses_a_write_and_keeps_what_it_held() {
        use super::Stores as _;
        let stores = super::InMemory::default();
        let path = std::path::Path::new("full/units.redb");
        let put = |key: &[u8]| {
            stores
                .open(path)
                .expect("open")
                .put(super::STEP, key, b"passed", "c")
        };
        let held = |key: &[u8]| {
            stores
                .open(path)
                .expect("open")
                .get(super::STEP, key)
                .expect("get")
        };
        put(b"before").expect("put with room");
        stores.set_full(true);
        assert!(put(b"full").is_err(), "a full volume refuses the write");
        stores.set_full(false);
        stores.process_ended();
        assert_eq!(held(b"before"), Some(b"passed".to_vec()));
        assert_eq!(held(b"full"), None);
        put(b"after").expect("put with room again");
        assert_eq!(held(b"after"), Some(b"passed".to_vec()));
    }

    /// An in-memory store holds what a file store holds (CLOUD-2904): a put
    /// reads back, a rewrite at the key replaces it, and the row waits for
    /// export until marked, with no file made at its name.
    ///
    /// Fails by: a memory store that drops a write, keeps a stale value, or
    /// leaves a file or sidecar behind.
    #[test]
    fn a_memory_store_holds_what_a_file_store_holds() {
        let units = super::open_in_memory("round-trip").expect("open in memory");
        units
            .put(super::STEP_AT_COMMIT, b"k", b"owed 1", "c")
            .expect("put");
        units
            .put(super::STEP_AT_COMMIT, b"k", b"owed 0", "c")
            .expect("rewrite");
        assert_eq!(
            units.get(super::STEP_AT_COMMIT, b"k").expect("get"),
            Some(b"owed 0".to_vec())
        );
        assert_eq!(
            units.unexported(super::STEP_AT_COMMIT).expect("scan").len(),
            1
        );
        units
            .mark_exported(super::STEP_AT_COMMIT, &[b"k"])
            .expect("mark");
        assert!(
            units
                .unexported(super::STEP_AT_COMMIT)
                .expect("scan")
                .is_empty()
        );
        assert!(!std::path::Path::new("memory:round-trip").exists());
        assert!(!super::length_sidecar(std::path::Path::new("memory:round-trip")).exists());
    }

    /// Fails by: a store in memory given a length file, whose removal before
    /// each write then reaches the working directory; or a file store given
    /// none, so a torn file is opened.
    #[test]
    fn only_a_store_in_a_file_keeps_its_length() {
        let held = super::open_in_memory("no-length").expect("open in memory");
        assert_eq!(held.sidecar, super::Sidecar(None));

        let path = crate::scratch::scratch("unit-store-length").join("units.redb");
        let filed = super::open(&path).expect("open the file");
        assert_eq!(filed.sidecar, super::Sidecar(Some(path.clone())));
        filed
            .put(super::STEP_AT_COMMIT, b"key", b"owed 1", "c")
            .expect("put a row");
        assert_eq!(
            super::recorded_len(&path),
            std::fs::metadata(&path).ok().map(|meta| meta.len())
        );
    }

    /// Fails by: a checkout's own row waiting to be published, or waking the
    /// publisher, or a shared one doing neither.
    #[test]
    fn a_row_of_this_checkout_alone_is_never_offered_to_the_publisher() {
        let units = super::open_in_memory("unit-store-unshared").expect("open the store");
        let woken = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let told = std::sync::Arc::clone(&woken);
        units.on_put(std::sync::Arc::new(move |_: &str, keys: &[&[u8]]| {
            if let Ok(mut told) = told.lock() {
                told.extend(keys.iter().map(|key| key.to_vec()));
            }
        }));
        units
            .put_unshared(super::STEP_AT_COMMIT, b"own", b"owed 1", "c")
            .expect("put the checkout's own row");
        assert_eq!(
            units.get(super::STEP_AT_COMMIT, b"own").expect("get"),
            Some(b"owed 1".to_vec())
        );
        assert!(
            units
                .unexported(super::STEP_AT_COMMIT)
                .expect("scan")
                .is_empty()
        );
        units
            .put(super::STEP_AT_COMMIT, b"shared", b"owed 1", "c")
            .expect("put a shared row");
        assert_eq!(
            units.unexported(super::STEP_AT_COMMIT).expect("scan").len(),
            1
        );
        assert_eq!(*woken.lock().expect("the log"), [b"shared".to_vec()]);
    }

    /// Fails by: a row rewritten while its push was in flight marked
    /// exported, or a row still as pushed left unexported.
    #[test]
    fn only_a_row_still_as_pushed_is_marked_exported() {
        let units = super::open_in_memory("unit-store-mark-unchanged").expect("open the store");
        units
            .put(super::STEP_AT_COMMIT, b"k", b"owed 1", "c")
            .expect("put");
        units
            .put(super::STEP_AT_COMMIT, b"k", b"owed 0", "c")
            .expect("rewrite");
        units
            .mark_exported_unchanged(super::STEP_AT_COMMIT, &[(b"k", b"owed 1")])
            .expect("mark");
        assert_eq!(
            units.unexported(super::STEP_AT_COMMIT).expect("scan").len(),
            1
        );
        units
            .mark_exported_unchanged(super::STEP_AT_COMMIT, &[(b"k", b"owed 0")])
            .expect("mark");
        assert!(
            units
                .unexported(super::STEP_AT_COMMIT)
                .expect("scan")
                .is_empty()
        );
    }

    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::process::{Child, Stdio};

    /// Marks a re-executed test binary as a child writer, naming its file.
    const CHILD: &str = "BATTEN_UNIT_STORE_CHILD";

    fn child(case: &str, path: &Path) -> Child {
        let case = format!(
            "{}::{case}",
            module_path!().trim_start_matches("batten_facts::")
        );
        // A REAL PROCESS BOUNDARY, through the one door: the subject is a
        // writer killed mid-write, which only a separate process can be.
        let binary = std::env::current_exe().expect("a unit-store fixture step");
        batten_ambient::process::command(&batten_ambient::process::Program::Engine(binary))
            .args([
                case.as_str(),
                "--exact",
                "--ignored",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(CHILD, path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("a unit-store fixture step")
    }

    fn child_path() -> Option<std::path::PathBuf> {
        batten_ambient::host::var_os(CHILD).map(Into::into)
    }

    fn key(n: usize) -> Vec<u8> {
        format!("k{n:06}").into_bytes()
    }

    #[test]
    fn a_verdict_line_is_keyed_by_its_key_or_its_keyless_name() {
        assert_eq!(verdict_key("k1\tcaught\tm1\n"), "k1");
        assert_eq!(verdict_key("-\thanded\tm2\n"), "-\tm2");
        assert_ne!(
            verdict_key("-\thanded\tm2\n"),
            verdict_key("-\thanded\tm3\n")
        );
    }

    #[test]
    fn a_packed_record_unpacks_to_the_same_files() {
        let files: std::collections::BTreeMap<String, Vec<u8>> = [
            ("case".to_owned(), b"name\tbin".to_vec()),
            ("done".to_owned(), b"0".to_vec()),
            ("empty".to_owned(), Vec::new()),
        ]
        .into_iter()
        .collect();
        assert_eq!(unpack_files(&pack_files(&files)), Some(files));
        assert_eq!(unpack_files(&[1, 0, 0]), None, "a cut length is no record");
    }

    /// Fails by: a file named by another's bytes, one after the first missed,
    /// an empty file read as absent, or a cut record answered.
    #[test]
    fn one_packed_file_is_read_beside_the_others() {
        let files: std::collections::BTreeMap<String, Vec<u8>> = [
            ("case".to_owned(), b"done".to_vec()),
            ("done".to_owned(), b"0".to_vec()),
            ("empty".to_owned(), Vec::new()),
        ]
        .into_iter()
        .collect();
        let bytes = pack_files(&files);
        assert_eq!(packed_file(&bytes, "done"), Some(b"0".as_slice()));
        assert_eq!(packed_file(&bytes, "empty"), Some([].as_slice()));
        assert_eq!(packed_file(&bytes, "0"), None);
        assert_eq!(packed_file(&bytes[..14], "done"), None, "cut short");
    }

    /// Fails by: a value handed over with its header, or a key missing from
    /// the listing or out of order.
    #[test]
    fn a_value_is_lent_and_the_keys_are_listed_alone() {
        let units = open_in_memory("unit-store-lent").expect("open the store");
        assert_eq!(units.keys(STEP).expect("no table yet"), [[0; 0]; 0]);
        assert_eq!(units.read(STEP, b"a", <[u8]>::len).expect("read"), None);
        units.put(STEP, b"b", b"value", "c0").expect("put b");
        units.put(STEP, b"a", b"", "c0").expect("put a");
        assert_eq!(units.keys(STEP).expect("keys"), [b"a", b"b"]);
        assert_eq!(
            units.read(STEP, b"b", <[u8]>::to_vec).expect("read"),
            Some(b"value".to_vec())
        );
        assert_eq!(units.read(STEP, b"c", <[u8]>::len).expect("read"), None);
    }

    /// CLOUD-1544 V1: a row names the engine build and judging tool that
    /// minted it, through export and import, its origin read intact before
    /// it; a row put before any minter was set reads as `-`.
    /// Fails by: the minter dropped on put or on import, or the minter read
    /// as part of the value, or the origin misread around it.
    #[test]
    fn a_row_names_its_minter_through_export_and_import() {
        let units = open_in_memory("unit-store-minter").expect("open the store");
        units.put(STEP, b"bare", b"v0", "c0").expect("put bare");
        units.set_origin("lint", "feature/x");
        units.set_minter("engine abc tool lint");
        units.put(STEP, b"kept", b"v1", "c1").expect("put minted");
        let bare = units.row(STEP, b"bare").expect("read").expect("row");
        assert_eq!(bare.minter, NO_ORIGIN);
        let other = open_in_memory("unit-store-minter-2").expect("open a second store");
        for chunk in units.export(STEP).expect("export") {
            other.import(STEP, &chunk.bytes).expect("import");
        }
        for store in [&units, &other] {
            let kept = store.row(STEP, b"kept").expect("read").expect("row");
            assert_eq!(
                (
                    kept.minter.as_str(),
                    kept.step.as_str(),
                    kept.branch.as_str(),
                    kept.value.as_slice()
                ),
                (
                    "engine abc tool lint",
                    "lint",
                    "feature/x",
                    b"v1".as_slice()
                )
            );
        }
    }

    /// Fails by: a pulled row not marked exported, so it is pushed back; its
    /// seal dropped; the mark toggled off a chunk that carries it already; or
    /// a chunk cut in its second row leaving the first one written.
    #[test]
    fn an_imported_row_is_exported_and_a_cut_chunk_writes_nothing() {
        let row = |key: &[u8], sealed: bool| Row {
            key: key.to_vec(),
            value: b"v".to_vec(),
            commit: "c".to_owned(),
            sealed,
            exported: false,
            step: "lint".to_owned(),
            branch: "feature/x".to_owned(),
            minter: NO_ORIGIN.to_owned(),
        };
        let mut chunk = encode_chunk(&[row(b"open", false), row(b"shut", true)]);
        // The first row's flags follow its key's length, its key and its own.
        chunk[4 + b"open".len() + 4] |= EXPORTED;
        let units = open_in_memory("unit-store-import-flags").expect("open the store");
        assert!(units.import(STEP, &chunk[..chunk.len() - 1]).is_err());
        assert_eq!(units.rows(STEP).expect("rows").len(), 0);
        units.import(STEP, &chunk).expect("import");
        for (key, sealed) in [(b"open", false), (b"shut", true)] {
            assert_eq!(
                units.row(STEP, key).expect("read"),
                Some(Row {
                    exported: true,
                    ..row(key, sealed)
                })
            );
        }
    }

    /// CLOUD-1544 V2: revoking build `b` removes exactly `b`'s rows: a row
    /// another build minted stays, so does one with no minter, and so does a
    /// build whose name only starts with `b`.
    /// Fails by: the build compared as a prefix, the minter's tool read as its
    /// build, or a row with no minter removed.
    #[test]
    fn revoking_a_build_removes_exactly_its_rows() {
        let units = open_in_memory("unit-store-revoke").expect("open the store");
        units.put(STEP, b"none", b"v", "c").expect("put bare");
        for (build, key) in [("b", b"of-b"), ("bb", b"of-x"), ("c", b"of-c")] {
            units.set_minter(&format!("engine {build} tool b"));
            units.put(STEP, key, b"v", "c").expect("put minted");
        }
        assert_eq!(units.revoke(STEP, "b").expect("revoke"), 1);
        let left: Vec<Vec<u8>> = units
            .scan(STEP)
            .expect("scan")
            .into_iter()
            .filter(|row| !is_tombstone(&row.value) && !is_burial_list(&row.key))
            .map(|row| row.key)
            .collect();
        assert_eq!(left, [b"none".to_vec(), b"of-c".to_vec(), b"of-x".to_vec()]);
        assert_eq!(minted_by("engine b tool lint"), Some("b"));
        assert_eq!(minted_by("-"), None);
    }

    /// A REVOCATION REVOKES IN EVERY STORE (#1276): a revoked row crosses as
    /// a tombstone and its burial list, and a store still holding the old body
    /// buries it when the list arrives; the next import of the old body does
    /// not revive it.
    ///
    /// Fails by: `revoke` deleting rather than burying (nothing crosses), or an
    /// imported burial list in an immutable table not applied to its key.
    #[test]
    fn a_revoked_row_stays_revoked_in_a_store_that_pulls_it() {
        let units = open_in_memory("unit-store-revoke-cross").expect("open the store");
        let other = open_in_memory("unit-store-revoke-cross-2").expect("open a second store");
        units.set_origin("lint", "main");
        units.set_minter("engine b tool lint");
        units
            .put(STEP, b"red", b"t 1ms k exit 2\n", "c")
            .expect("put the red");
        for chunk in units.export(STEP).expect("export") {
            other.import(STEP, &chunk.bytes).expect("import the red");
        }
        assert_eq!(units.revoke(STEP, "b").expect("revoke"), 1);
        let list = buried_key(b"red");
        let pulled = units
            .row(STEP, &list)
            .expect("read")
            .expect("the burial list");
        other
            .import_burials(STEP, &pulled)
            .expect("apply the burial list");
        let held = other.get(STEP, b"red").expect("read").expect("a row");
        assert!(
            is_tombstone(&held),
            "the old body is buried in the pulling store"
        );
    }

    /// A STEP'S STORED FAILURES GO, AND ONLY THEY (#1276): pin refusals were
    /// stored as failures, so revoking a step's failures buries each row of
    /// that step whose body records an exit, and leaves its passes and every
    /// other step's rows.
    ///
    /// Fails by: a pass buried, another step's failure buried, or a failure
    /// left live.
    #[test]
    fn revoking_a_steps_failures_buries_exactly_them() {
        let units = open_in_memory("unit-store-revoke-failures").expect("open the store");
        // THE ORIGIN TAG IS NOT THE STEP: a process that exported no step tags
        // `-`, so only the key's `<step> 0x00` prefix names it.
        for (key, body) in [
            (&b"lint\0red"[..], &b"t 1ms k exit 2\n"[..]),
            (b"lint\0pass", b"t 1ms k\nreads declared\n"),
            (b"lint-x\0red", b"t 1ms k exit 2\n"),
            (b"test\0red", b"t 1ms k exit 1\n"),
        ] {
            units.put(STEP, key, body, "c").expect("put");
        }
        assert_eq!(units.revoke_failures(STEP, "lint", "c").expect("revoke"), 1);
        let live = |key: &[u8]| {
            units
                .get(STEP, key)
                .expect("read")
                .is_some_and(|value| !is_tombstone(&value))
        };
        assert_eq!(
            (
                live(b"lint\0red"),
                live(b"lint\0pass"),
                live(b"lint-x\0red"),
                live(b"test\0red")
            ),
            (false, true, true, true)
        );
    }

    /// CLOUD-2979: a row carries the (step, branch) its process set, through
    /// export and import; a row with none reads as `-`, `-`, and so does a
    /// row stored before the flag existed.
    /// Fails by: the origin dropped on put, on export or on import, or an
    /// old row misread past its commit.
    #[test]
    fn a_row_carries_its_step_and_branch_and_an_old_row_reads_as_none() {
        let units = open_in_memory("unit-store-origin").expect("open the store");
        units
            .put(STEP, b"bare", b"v0", "c0")
            .expect("put without an origin");
        units.set_origin("lint", "feature/x");
        units
            .put(STEP, b"kept", b"v1", "c1")
            .expect("put with an origin");
        let rows = units.scan(STEP).expect("scan");
        let row = |key: &[u8]| {
            rows.iter()
                .find(|row| row.key == key)
                .expect("the row")
                .clone()
        };
        assert_eq!(
            (row(b"bare").step.as_str(), row(b"bare").branch.as_str()),
            ("-", "-")
        );
        let kept = row(b"kept");
        assert_eq!(
            (
                kept.step.as_str(),
                kept.branch.as_str(),
                kept.commit.as_str()
            ),
            ("lint", "feature/x", "c1")
        );
        assert_eq!(kept.value, b"v1");
        let other = open_in_memory("unit-store-origin-2").expect("open a second store");
        for chunk in units.export(STEP).expect("export") {
            other.import(STEP, &chunk.bytes).expect("import");
        }
        let moved = other.scan(STEP).expect("scan the copy");
        let carried = moved
            .iter()
            .find(|row| row.key == b"kept")
            .expect("carried");
        assert_eq!(
            (carried.step.as_str(), carried.branch.as_str()),
            ("lint", "feature/x")
        );
        let old = decode(b"k", &[SEALED, 2, 0, b'c', b'9', b'v']).expect("an old row");
        assert_eq!(
            (old.commit.as_str(), old.value.as_slice(), old.step.as_str()),
            ("c9", &b"v"[..], "-")
        );
    }

    /// CLOUD-2979: a put stamps its group, and `used` stamps a group once per
    /// process, each stamp one above the highest; a fresh process may stamp
    /// again.
    /// Fails by: `used` writing nothing, `used` writing on every call, or a
    /// stamp that is not the new highest.
    #[test]
    fn a_group_is_stamped_by_its_put_and_once_per_process_by_use() {
        let units = open_in_memory("unit-store-group").expect("open the store");
        units.set_origin("lint", "a");
        units.put(STEP, b"k", b"v", "c").expect("put");
        let group = |name: (&str, &str), units: &Units| {
            units
                .groups()
                .expect("groups")
                .get(&(name.0.to_owned(), name.1.to_owned()))
                .copied()
        };
        assert_eq!(group(("lint", "a"), &units), Some(1));
        units.used("test", "b").expect("use");
        assert_eq!(group(("test", "b"), &units), Some(2));
        units.used("test", "b").expect("use again");
        assert_eq!(group(("test", "b"), &units), Some(2), "once per process");
        assert_eq!(
            group(("lint", "a"), &units),
            Some(1),
            "another group untouched"
        );
        units.forget_used();
        units.used("test", "b").expect("use in a new process");
        assert_eq!(group(("test", "b"), &units), Some(3), "the new highest");
    }

    #[test]
    fn a_record_committed_before_a_kill_is_read_back_whole() {
        let dir = crate::scratch::scratch(
            "unit-store-a_record_committed_before_a_kill_is_read_back_whole",
        );
        let path = dir.join("units.redb");
        // THE KILL IS A HANDLE NEVER CLOSED (CLOUD-2904): forgotten, so no
        // orderly close and no sidecar write, as a `SIGKILL` leaves it.
        let writer = open(&path).expect("the writer");
        for n in 0..3 {
            writer
                .put(STEP, &key(n), format!("value {n}").as_bytes(), "c0ffee")
                .expect("a committed row");
        }
        std::mem::forget(writer);
        let units = open(&path).expect("a unit-store fixture step");
        for n in 0..3 {
            assert_eq!(
                units
                    .get(STEP, &key(n))
                    .expect("a unit-store fixture step")
                    .as_deref(),
                Some(format!("value {n}").as_bytes()),
                "record {n} reported committed did not read back whole",
            );
        }
    }

    /// A READER OPEN BEFORE ANOTHER PROCESS WRITES SEES WHAT IT COMMITS
    /// (conformance F7): a reach seed opens its record store at carry, and its
    /// in-flight watcher counts the rows each case's recorder — another
    /// process — commits while the suite runs.
    ///
    /// Fails by: a handle that answers from the file as it was when it was
    /// opened, so the watcher counted none of 299 finished records and never
    /// sealed (F7 red, 10 Dec).
    #[test]
    fn a_reader_open_before_another_process_writes_sees_its_commits() {
        let dir = crate::scratch::scratch(
            "unit-store-a_reader_open_before_another_process_writes_sees_its_commits",
        );
        let path = dir.join("units.redb");
        let reader = open(&path).expect("open the reader first");
        assert_eq!(reader.get(STEP, &key(0)).expect("an empty read"), None);
        // THE OTHER WRITER IS A SECOND HANDLE ON THE PATH (CLOUD-2904): the
        // visibility is the store's, not the process boundary's.
        let writer = open(&path).expect("a second handle on the path");
        for n in 0..3 {
            writer
                .put(STEP, &key(n), format!("value {n}").as_bytes(), "c0ffee")
                .expect("a committed row");
        }
        let seen = (0..3)
            .filter(|n| matches!(reader.get(STEP, &key(*n)), Ok(Some(_))))
            .count();
        assert_eq!(seen, 3, "the open reader saw {seen} of 3 committed rows");
    }

    /// A TRUNCATED STORE IS TORN, NEVER OPENED (conformance X7): redb opens a
    /// file cut short and answers from what survived, so the length the last
    /// durable commit recorded refuses it. A store at or past that length opens.
    ///
    /// Fails by: an open that reads a truncated file, as one did before the
    /// length sidecar (measured on #1276: a unit answered from half a store).
    #[test]
    fn a_truncated_store_is_torn_and_an_intact_one_opens() {
        // The decision over lengths alone; the file below is the one case
        // that tears a real store.
        assert!(super::is_torn(Some(100), 50), "shorter than recorded");
        assert!(!super::is_torn(Some(100), 100), "exactly as recorded");
        assert!(!super::is_torn(Some(100), 150), "grown past the record");
        assert!(!super::is_torn(None, 0), "nothing recorded");
        let dir = crate::scratch::scratch("unit-store-a_truncated_store_is_torn");
        let path = dir.join("units.redb");
        {
            let units = open(&path).expect("a fresh store");
            units.put(STEP, b"k", b"v", "c0ffee").expect("a row");
        }
        assert!(open(&path).is_ok(), "an intact store opens");
        let bytes = crate::fsio::stream::source_bytes(&path).expect("the store's bytes");
        std::fs::write(&path, &bytes[..bytes.len() / 2]).expect("tear the store");
        assert!(
            matches!(open(&path), Err(OpenError::Torn)),
            "a store cut to half its committed length is torn"
        );
    }

    #[test]
    fn a_kill_mid_write_leaves_no_partial_record() {
        let dir = crate::scratch::scratch("unit-store-a_kill_mid_write_leaves_no_partial_record");
        let path = dir.join("units.redb");
        // THE KILL LANDS INSIDE A WRITE (CLOUD-2904): a transaction holding
        // half a record is dropped uncommitted, its handle never closed.
        let writer = open(&path).expect("the writer");
        let n = 2;
        for k in 0..n {
            writer
                .put(
                    STEP,
                    &key(k),
                    &[u8::try_from(k).unwrap_or(0); 1024],
                    "c0ffee",
                )
                .expect("a committed row");
        }
        {
            let txn = writer.db.begin_write().expect("a write");
            let mut table = txn.open_table(super::definition(STEP)).expect("the table");
            table
                .insert(key(n).as_slice(), [9_u8; 512].as_slice())
                .expect("half a record");
        }
        std::mem::forget(writer);
        let units = open(&path).expect("a unit-store fixture step");
        let rows = units.scan(STEP).expect("a unit-store fixture step");
        assert_eq!(
            rows.len(),
            n,
            "{} records after {n} reported commits",
            rows.len()
        );
        for row in rows {
            assert_eq!(row.value.len(), 1024, "a partial record read back");
            assert!(
                row.value.iter().all(|b| *b == row.value[0]),
                "a torn record read back"
            );
        }
    }

    #[test]
    fn two_processes_write_the_store_at_once() {
        let dir = crate::scratch::scratch("unit-store-two_processes_write_the_store_at_once");
        let path = dir.join("units.redb");
        // TWO WRITERS ARE TWO HANDLES ON ONE PATH (CLOUD-2904), alternating
        // their commits, each open while the other writes.
        let first = open(&path).expect("the first writer");
        let units = open(&path).expect("a second writer opens the store while the first holds it");
        for n in 0..3 {
            first
                .put(STEP, format!("child {n}").as_bytes(), b"c", "c0ffee")
                .expect("the first writer's row");
            units
                .put(STEP, format!("parent {n}").as_bytes(), b"p", "c0ffee")
                .expect("the second writer's row");
        }
        assert_eq!(
            units.scan(STEP).expect("a unit-store fixture step").len(),
            6
        );
        assert_eq!(
            first.scan(STEP).expect("a unit-store fixture step").len(),
            6
        );
    }

    #[test]
    #[ignore = "child holder for an_exclusively_held_file_is_refused_at_once"]
    fn child_holds_exclusively() {
        let path =
            child_path().expect("run only as a child, with its store path in the environment");
        let _held =
            open_in(&path, ConcurrencyMode::ExclusiveWriter).expect("a unit-store fixture step");
        let mut out = batten_ambient::stdio::stdout();
        writeln!(out, "opened").expect("a unit-store fixture step");
        out.flush().expect("a unit-store fixture step");
        let mut rest = String::new();
        let _ = batten_ambient::stdio::stdin().read_line(&mut rest);
    }

    #[test]
    fn an_exclusively_held_file_is_refused_at_once() {
        let dir = crate::scratch::scratch("unit-store-an_exclusively_held_file_is_refused_at_once");
        let path = dir.join("units.redb");
        let mut holder = child("child_holds_exclusively", &path);
        let mut out = BufReader::new(holder.stdout.take().expect("a unit-store fixture step"));
        let mut line = String::new();
        while !line.contains("opened") {
            line.clear();
            assert_ne!(
                out.read_line(&mut line).expect("a unit-store fixture step"),
                0,
                "the holder never opened the store"
            );
        }
        let refused = open(&path);
        drop(holder.stdin.take());
        holder.wait().expect("a unit-store fixture step");
        assert!(
            matches!(refused, Err(OpenError::AlreadyOpen)),
            "got {refused:?}"
        );
    }

    #[test]
    fn a_facts_entry_written_by_one_process_is_a_hit_in_another() {
        let dir = crate::scratch::scratch(
            "unit-store-a_facts_entry_written_by_one_process_is_a_hit_in_another",
        );
        let path = dir.join("facts.redb");
        // THE OTHER PROCESS IS A HANDLE NEVER CLOSED (CLOUD-2904).
        let writer = open(&path).expect("the writer");
        writer
            .put(FACTS, b"policy", b"compiled", "c0ffee")
            .expect("a facts entry");
        std::mem::forget(writer);
        let units = open(&path).expect("a unit-store fixture step");
        assert_eq!(
            units
                .get(FACTS, b"policy")
                .expect("a unit-store fixture step")
                .as_deref(),
            Some(&b"compiled"[..])
        );
    }

    #[test]
    fn retain_deletes_exactly_the_rows_its_predicate_refuses() {
        let dir = crate::scratch::scratch(
            "unit-store-retain_deletes_exactly_the_rows_its_predicate_refuses",
        );
        let units = open(&dir.join("units.redb")).expect("a unit-store fixture step");
        for commit in ["aaa", "bbb", "ccc"] {
            units
                .put(REACH, commit.as_bytes(), b"v", commit)
                .expect("a unit-store fixture step");
        }
        units
            .retain(REACH, &|commit| commit != "bbb")
            .expect("a unit-store fixture step");
        let left: Vec<String> = units
            .scan(REACH)
            .expect("a unit-store fixture step")
            .into_iter()
            .map(|row| row.commit)
            .collect();
        assert_eq!(left, ["aaa", "ccc"]);
    }

    #[test]
    fn a_sealed_row_reads_back_sealed() {
        let units = open_in_memory("unit-store-a_sealed_row_reads_back_sealed")
            .expect("a unit-store fixture step");
        units
            .put(REACH, b"one", b"v", "c")
            .expect("a unit-store fixture step");
        units
            .put(REACH, b"two", b"v", "c")
            .expect("a unit-store fixture step");
        units
            .seal(REACH, &[b"one"])
            .expect("a unit-store fixture step");
        assert!(
            units
                .row(REACH, b"one")
                .expect("a unit-store fixture step")
                .expect("a unit-store fixture step")
                .sealed
        );
        assert!(
            !units
                .row(REACH, b"two")
                .expect("a unit-store fixture step")
                .expect("a unit-store fixture step")
                .sealed
        );
    }

    #[test]
    fn an_exported_chunk_imports_whole_into_another_store() {
        let one = open_in_memory("exported-chunk-one").expect("a unit-store fixture step");
        one.put(VERDICT, b"a", b"killed", "c1")
            .expect("a unit-store fixture step");
        one.put(VERDICT, b"b", b"survived", "c2")
            .expect("a unit-store fixture step");
        one.seal(VERDICT, &[b"a"])
            .expect("a unit-store fixture step");
        let chunks = one.export(VERDICT).expect("a unit-store fixture step");
        assert_eq!(
            chunks.iter().map(|c| c.commit.as_str()).collect::<Vec<_>>(),
            ["c1", "c2"]
        );
        let keys: Vec<&[u8]> = chunks
            .iter()
            .flat_map(|c| c.keys.iter().map(Vec::as_slice))
            .collect();
        one.mark_exported(VERDICT, &keys)
            .expect("a unit-store fixture step");
        assert!(
            one.export(VERDICT)
                .expect("a unit-store fixture step")
                .is_empty(),
            "an exported row exported twice"
        );

        let two = open_in_memory("exported-chunk-two").expect("a unit-store fixture step");
        for chunk in &chunks {
            two.import(VERDICT, &chunk.bytes)
                .expect("a unit-store fixture step");
        }
        let a = two
            .row(VERDICT, b"a")
            .expect("a unit-store fixture step")
            .expect("a unit-store fixture step");
        assert_eq!(
            (a.value.as_slice(), a.commit.as_str(), a.sealed, a.exported),
            (&b"killed"[..], "c1", true, true)
        );
        assert!(
            two.export(VERDICT)
                .expect("a unit-store fixture step")
                .is_empty(),
            "an imported row exported again"
        );
    }

    /// Wakes counted by [`put_many_stores_rows_exactly_as_put_does`]; no
    /// other case registers this hook.
    static WAKES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

    fn count_wake(_: &str, _: &[&[u8]]) {
        WAKES.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }

    /// CLOUD-3050: `put_many` is `put` for many rows in one transaction.
    /// Fails by: a row stored with another encoding, commit or origin than
    /// `put` gives it; the group stamped once per row; the publisher woken
    /// once per row, or not at all; an empty batch that writes or wakes.
    #[test]
    fn put_many_stores_rows_exactly_as_put_does() {
        let dir = crate::scratch::scratch("unit-store-put-many");
        let rows: [(&[u8], &[u8]); 3] = [(b"a", b"one"), (b"b", b"two"), (b"c", b"three")];

        let single = open(&dir.join("single.redb")).expect("open the put store");
        single.set_origin("lint", "feature/x");
        for (key, value) in rows {
            single.put(VERDICT, key, value, "c1").expect("put");
        }

        let many = open(&dir.join("many.redb")).expect("open the put_many store");
        many.set_origin("lint", "feature/x");
        many.on_put(std::sync::Arc::new(count_wake));
        let before = WAKES.load(std::sync::atomic::Ordering::SeqCst);
        many.put_many(VERDICT, &rows, "c1").expect("put_many");
        assert_eq!(
            WAKES.load(std::sync::atomic::Ordering::SeqCst) - before,
            1,
            "the publisher is woken once for the batch"
        );

        assert_eq!(
            many.scan(VERDICT).expect("scan the batch"),
            single.scan(VERDICT).expect("scan the singles"),
            "each row stored exactly as put stores it"
        );
        let stamp = |units: &Units| {
            units
                .groups()
                .expect("groups")
                .get(&("lint".to_owned(), "feature/x".to_owned()))
                .copied()
        };
        assert_eq!(stamp(&many), Some(1), "the group is stamped once");

        let woken = WAKES.load(std::sync::atomic::Ordering::SeqCst);
        many.put_many(STEP, &[], "c2").expect("an empty batch");
        assert_eq!(
            WAKES.load(std::sync::atomic::Ordering::SeqCst),
            woken,
            "an empty batch wakes no one"
        );
        assert!(many.scan(STEP).expect("scan").is_empty());
        assert_eq!(stamp(&many), Some(1), "an empty batch stamps nothing");
    }

    #[test]
    fn an_unwritten_table_reads_as_empty() {
        let units = open_in_memory("unit-store-an_unwritten_table_reads_as_empty")
            .expect("a unit-store fixture step");
        assert_eq!(
            units.get(REPLAY, b"x").expect("a unit-store fixture step"),
            None
        );
        assert!(
            units
                .scan(REPLAY)
                .expect("a unit-store fixture step")
                .is_empty()
        );
    }
}
