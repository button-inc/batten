//! What one run carries (CLOUD-2904): the filesystem, stores, clock,
//! environment, lap, streams and command script it reads through, where it
//! files its cached parses, and what each module remembers for it.
//!
//! Below every module that reads it, so carrying the run's value is no edge up
//! into the config loader: with it there, every module handed a run joined the
//! loader's cycle.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, OnceLock};

use batten_ambient::clock::Clock;
use batten_ambient::host::HostEnv;
use batten_ambient::stdio::{Console, Streams};
use batten_facts::unit_store::{OnDisk, OpenError, Stores, Units};
use batten_fsio::disk::Disk;
use batten_fsio::files::Files;
use batten_fsio::standing::Standing;

use crate::lap_env::LapEnv;
use crate::low_water::LowWater;
use crate::memos::Memos;
use crate::scripted::{Answered, Runner};

/// ONE RUN'S CONFIGURATION AND WHAT IT REMEMBERS, AS A VALUE (AU26, AU30).
///
/// Held on the instance (Meszaros, "Interacting Tests"; Gjengset, _Rust for
/// Rustaceans_ ch. 6), so each case builds its own with [`ParseCache::at`] and
/// reads its own counts. [`ParseCache::process`] is the binary's default.
///
/// A CLONE IS THE SAME RUN: its configuration is copied and its counts and
/// memos ([`State`]) are shared, so the run's value handed across a blocking
/// thread still counts into, and reads from, the run's own.
#[derive(Debug, Clone)]
pub struct ParseCache {
    /// Where parse entries are filed: `None` resolves the state root per call;
    /// `Some` is a directory one case owns.
    dir: Option<PathBuf>,
    /// Whether `dir` is a directory SHARED by many case processes, where a
    /// parse is filed and keyed by its text alone when no schema sits beside
    /// it. A property of this value, never of the process.
    shares: bool,
    /// The run's filesystem (AU31), `None` being the disk.
    files: Option<Arc<dyn Files>>,
    /// That filesystem read from `cwd`, `None` for a run told no directory.
    stood: Option<Arc<dyn Files>>,
    /// Where the run keeps its unit stores (AU31), `None` being the disk. The
    /// parse cache files its own entries there too, so a case holding an
    /// in-memory set caches no parse on the disk.
    stores: Option<Arc<dyn Stores>>,
    /// The run's clock (AU30), `None` being the host's.
    clock: Option<Clock>,
    /// The run's host environment (AU30).
    env: Option<HostEnv>,
    /// The lap this run is (AU30): its settings where a lap or a step run
    /// states them, `None` outside one.
    lap: Option<LapEnv>,
    /// What the run hands its children beyond its environment (AU30): the pairs
    /// a git hook publishes to the argv it runs in process, or a lap to its
    /// graph.
    published: Vec<(String, String)>,
    /// Where the run writes (AU30): this process's streams, or a collection its
    /// caller reads back.
    streams: Streams,
    /// The lowest free space the run's disk watchers read.
    low_water: LowWater,
    /// Where the mediated call in hand was placed, `None` before one is.
    placed: Option<Arc<Placed>>,
    /// What answers the run's commands in place of a spawn (CLOUD-3135), `None`
    /// spawning each.
    runner: Option<Runner>,
    /// Where the run stands (task 58), `None` being the process's directory.
    cwd: Option<PathBuf>,
    /// The anchor of where the run stands: [`ParseCache::anchored`].
    anchored: Arc<OnceLock<PathBuf>>,
    /// Whether this run is its process's only one: [`ParseCache::owning_process`].
    owns_process: bool,
    /// What this run counts and remembers, shared by every clone of it.
    state: Arc<State>,
}

/// Where one mediated call was placed (CLOUD-2204, CLOUD-2672): a value the
/// call's run carries ([`ParseCache::for_call`]), so a call in a second
/// repository of one process is never judged by the first one's roots (AU30).
#[derive(Debug, Clone, Default)]
pub struct Placed {
    /// The root the call is judged by, `None` where nothing placed it.
    pub root: Option<PathBuf>,
    /// The root its session's ledger lives under, `None` where it has no home.
    pub home: Option<PathBuf>,
}

/// What one run counts and remembers: one value behind an `Arc`, so every clone
/// of the run shares it, never a copy.
#[derive(Debug, Default)]
struct State {
    /// Whether the on-disk parse cache may answer and be written (CLOUD-2315).
    /// Off unless a caller turns it on, so a library caller and every unit test
    /// write nothing.
    on: AtomicBool,
    /// Every full config load through this value (CLOUD-2095): a counter, never
    /// a clock, read as a delta around one call.
    parses: AtomicUsize,
    /// What each module keeps for this run ([`ParseCache::memo`]).
    memos: Memos,
}

impl ParseCache {
    /// A run whose parse cache is off, filing under the state root once
    /// switched on.
    #[must_use]
    pub fn off() -> Self {
        Self {
            dir: None,
            shares: false,
            files: None,
            stood: None,
            stores: None,
            clock: None,
            env: None,
            lap: None,
            published: Vec::new(),
            streams: Streams::default(),
            low_water: LowWater::default(),
            placed: None,
            runner: None,
            cwd: None,
            anchored: Arc::default(),
            owns_process: false,
            state: Arc::default(),
        }
    }

    /// A case's own run: a fresh in-memory filesystem and unit stores, its
    /// parse cache off, so nothing it writes reaches the disk or another case.
    #[cfg(any(test, feature = "test-util"))]
    #[must_use]
    pub fn in_memory() -> Self {
        Self::off()
            .with_files(Arc::new(batten_fsio::memory::Memory::new()))
            .with_stores(Arc::new(batten_facts::unit_store::InMemory::default()))
    }

    /// A fresh directory `/name` in this run's filesystem, for a case of an
    /// [`Self::in_memory`] run.
    ///
    /// # Panics
    ///
    /// When the directory cannot be made, which an in-memory filesystem never
    /// refuses.
    #[cfg(any(test, feature = "test-util"))]
    #[must_use]
    #[expect(
        clippy::expect_used,
        reason = "a case's own empty filesystem refusing a directory is a broken test"
    )]
    pub fn scratch(&self, name: &str) -> PathBuf {
        let dir = Path::new("/").join(name);
        self.files()
            .create_dir_all(&dir)
            .expect("a fresh in-memory directory");
        dir
    }

    /// This run as the one its process exists for: the binary's own. Only such
    /// a run moves its process into a cgroup or ends it with its starter. Runs
    /// sharing a process never do: one lap's end would kill the children of
    /// every other run in it.
    #[must_use]
    pub fn owning_process(self) -> Self {
        Self {
            owns_process: true,
            ..self
        }
    }

    /// Whether this run may act on its whole process.
    #[must_use]
    pub const fn owns_process(&self) -> bool {
        self.owns_process
    }

    /// The binary's default: one per process.
    ///
    /// Filed under a test harness's shared directory when one was set before
    /// this value is first touched; a value touched earlier files under the
    /// state root, which costs a decode, never a wrong answer.
    #[must_use]
    pub fn process() -> &'static Self {
        static PROCESS: LazyLock<ParseCache> = LazyLock::new(|| {
            crate::testing::shared_policy_cache().map_or_else(ParseCache::off, ParseCache::shared)
        });
        &PROCESS
    }

    /// A parse cache, off until switched on, filing under `dir` as a directory
    /// many case processes share.
    #[must_use]
    pub fn shared(dir: &Path) -> Self {
        Self {
            dir: Some(dir.to_path_buf()),
            shares: true,
            ..Self::off()
        }
    }

    /// A parse cache, off until switched on, filing every entry under `dir`,
    /// which the caller owns: a case's own fixture, shared with no other case.
    #[must_use]
    pub fn filing_under(dir: &Path) -> Self {
        Self {
            dir: Some(dir.to_path_buf()),
            ..Self::off()
        }
    }

    /// [`ParseCache::filing_under`], switched on.
    #[must_use]
    pub fn at(dir: &Path) -> Self {
        let own = Self::filing_under(dir);
        own.switch_on();
        own
    }

    /// One run: configured as this one is, holding none of its memos, counters
    /// or census (AU30). What a run takes where none was handed, so two runs in
    /// one process never read each other's counts.
    #[must_use]
    pub fn for_one_run(&self) -> Self {
        let run = Self {
            low_water: LowWater::default(),
            anchored: Arc::default(),
            state: Arc::default(),
            ..self.clone()
        };
        if self.is_on() {
            run.switch_on();
        }
        run
    }

    /// Answer from, and write to, the on-disk parse cache from now on.
    pub fn switch_on(&self) {
        self.state.on.store(true, Ordering::Relaxed);
    }

    /// Whether the on-disk parse cache is on for this run.
    #[must_use]
    pub fn is_on(&self) -> bool {
        self.state.on.load(Ordering::Relaxed)
    }

    /// The directory this value owns for its parse entries, `None` resolving
    /// the state root per call.
    #[must_use]
    pub fn dir(&self) -> Option<&Path> {
        self.dir.as_deref()
    }

    /// Whether [`ParseCache::dir`] is shared by many case processes.
    #[must_use]
    pub const fn is_shared(&self) -> bool {
        self.shares
    }

    /// How many full config loads went through this value. Monotonic.
    #[must_use]
    pub fn parses(&self) -> usize {
        self.state.parses.load(Ordering::Relaxed)
    }

    /// Count one full config load.
    pub fn count_parse(&self) {
        self.state.parses.fetch_add(1, Ordering::Relaxed);
    }

    /// What the module declaring `T` keeps for this run, made on its first ask
    /// ([`Memos`]): two runs in one process never read each other's, and only
    /// its owner names it, so this file depends on no module that keeps one.
    #[must_use]
    pub fn memo<T: Default + Send + Sync + 'static>(&self) -> &T {
        self.state.memos.of::<T>()
    }

    /// This run reading files through `files` rather than the disk (AU31).
    #[must_use]
    pub fn with_files(mut self, files: Arc<dyn Files>) -> Self {
        self.files = Some(files);
        self.stand();
        self
    }

    /// The run's filesystem: the one handed, else the disk, its relative paths
    /// taken from where the run stands ([`Self::with_cwd`]).
    #[must_use]
    pub fn files(&self) -> &dyn Files {
        self.stood
            .as_deref()
            .or(self.files.as_deref())
            .unwrap_or(&Disk)
    }

    /// The same filesystem as a shared handle, for a value that outlives a
    /// borrow of this one (a store kept across polls).
    #[must_use]
    pub fn shared_files(&self) -> Arc<dyn Files> {
        self.stood
            .clone()
            .or_else(|| self.files.clone())
            .unwrap_or_else(|| Arc::new(Disk))
    }

    /// The filesystem read from the run's directory, for a run told one.
    fn stand(&mut self) {
        self.stood = self.cwd.clone().map(|dir| {
            let beneath = self.files.clone().unwrap_or_else(|| Arc::new(Disk));
            Arc::new(Standing::new(dir, beneath)) as Arc<dyn Files>
        });
    }

    /// This run keeping its unit stores in `stores` rather than on disk (AU31):
    /// an in-memory set in a case, so no case shares a store with another.
    #[must_use]
    pub fn with_stores(mut self, stores: Arc<dyn Stores>) -> Self {
        self.stores = Some(stores);
        self
    }

    /// Where this run keeps its unit stores: the set handed, else the disk,
    /// each opened under this run's environment.
    #[must_use]
    pub const fn stores(&self) -> &dyn Stores {
        self
    }

    /// The set handed, else the disk, before this run's environment is put on
    /// what it opens.
    fn kept(&self) -> &dyn Stores {
        self.stores.as_deref().unwrap_or(&OnDisk)
    }

    /// The same stores as a shared handle, for a value that outlives a borrow
    /// of this one (a sweep's promoter, working beside the run).
    #[must_use]
    pub fn shared_stores(&self) -> Arc<dyn Stores> {
        Arc::new(self.clone())
    }

    /// This run reading time from `clock` rather than the host's (AU30).
    #[must_use]
    pub fn with_clock(mut self, clock: Clock) -> Self {
        self.clock = Some(clock);
        self
    }

    /// The run's clock: the one handed, else the host's.
    #[must_use]
    pub fn clock(&self) -> Clock {
        self.clock.clone().unwrap_or_default()
    }

    /// This run reading the host environment through `env` (AU30).
    #[must_use]
    pub fn with_host_env(mut self, env: HostEnv) -> Self {
        self.env = Some(env);
        self
    }

    /// The run's host environment: the one handed, else the host's own.
    #[must_use]
    pub fn env(&self) -> std::borrow::Cow<'_, HostEnv> {
        self.env.as_ref().map_or_else(
            || std::borrow::Cow::Owned(HostEnv::open()),
            std::borrow::Cow::Borrowed,
        )
    }

    /// This run as the lap `lap` states (AU30).
    #[must_use]
    pub fn with_lap_env(mut self, lap: LapEnv) -> Self {
        self.lap = Some(lap);
        self
    }

    /// The lap this run is, if it is one.
    #[must_use]
    pub const fn lap_env(&self) -> Option<&LapEnv> {
        self.lap.as_ref()
    }

    /// What this run's lap publishes to its gate: none outside a lap.
    #[must_use]
    pub fn lap_published(&self) -> Vec<(String, String)> {
        self.lap
            .as_ref()
            .map_or_else(Vec::new, |lap| lap.published.clone())
    }

    /// The lap setting `name`: the lap's where this run is one and `name` is
    /// one of the lap's, else the run's environment's.
    #[must_use]
    pub fn lap_var(&self, name: &str) -> Option<String> {
        crate::lap_env::var(self.lap.as_ref(), &self.env(), name)
    }

    /// This run handing `pairs` to its children and answering them itself
    /// (AU30), as a spawned engine's environment would hold them: the run's own
    /// environment states each pair, so a reader handed only that environment
    /// (`land::in_this_lap`) answers as it does in a child.
    #[must_use]
    pub fn with_published(mut self, pairs: Vec<(String, String)>) -> Self {
        let env = pairs
            .iter()
            .fold(self.env().into_owned(), |env, (name, value)| {
                env.set(name, value.clone())
            });
        self.env = Some(env);
        self.published = pairs;
        self
    }

    /// What this run publishes, in order.
    #[must_use]
    pub fn published(&self) -> &[(String, String)] {
        &self.published
    }

    /// The value this run publishes for `name`, if any.
    #[must_use]
    pub fn published_var(&self, name: &str) -> Option<String> {
        self.published
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.clone())
    }

    /// This run writing to `streams` (AU30).
    #[must_use]
    pub fn with_streams(mut self, streams: Streams) -> Self {
        self.streams = streams;
        self
    }

    /// Where this run writes.
    #[must_use]
    pub const fn streams(&self) -> &Streams {
        &self.streams
    }

    /// The run's stdout: this process's, or its caller's collection.
    #[must_use]
    pub fn stdout(&self) -> Console {
        self.streams.stdout()
    }

    /// The run's stderr, as [`ParseCache::stdout`].
    #[must_use]
    pub fn stderr(&self) -> Console {
        self.streams.stderr()
    }

    /// This run while it judges the call `placed` describes: the same memos and
    /// counts, reading the call's own roots.
    #[must_use]
    pub fn for_call(&self, placed: Placed) -> Self {
        Self {
            placed: Some(Arc::new(placed)),
            ..self.clone()
        }
    }

    /// Where the call in hand was placed, `None` before one is.
    #[must_use]
    pub fn placed(&self) -> Option<&Placed> {
        self.placed.as_deref()
    }

    /// This run standing in `dir` rather than the process's directory
    /// (CLOUD-2904 task 58): what a relative path is read against, and where its
    /// children start. A relative `dir` is taken from where the run stands now.
    ///
    /// # Errors
    ///
    /// The process's directory cannot be read, for a relative `dir` of a run
    /// that stands in it.
    pub fn with_cwd(mut self, dir: &Path) -> std::io::Result<Self> {
        let dir = if dir.is_absolute() {
            dir.to_path_buf()
        } else {
            self.standing()?.join(dir)
        };
        self.cwd = Some(dir);
        self.anchored = Arc::default();
        self.stand();
        Ok(self)
    }

    /// Where the run stands, as a path a read or a child resolves: `.` where the
    /// run was told nothing.
    #[must_use]
    pub fn cwd(&self) -> &Path {
        self.cwd.as_deref().unwrap_or(Path::new("."))
    }

    /// Where the run stands, in full.
    ///
    /// # Errors
    ///
    /// The process's directory cannot be read, for a run that stands in it.
    pub fn standing(&self) -> std::io::Result<PathBuf> {
        self.cwd.clone().map_or_else(std::env::current_dir, Ok)
    }

    /// The run's anchor, resolved by `resolve` on the first ask and kept for
    /// the run while it stands where it does.
    pub fn anchored(&self, resolve: impl FnOnce() -> PathBuf) -> &Path {
        self.anchored.get_or_init(resolve)
    }

    /// The lowest free space this run's disk watchers read.
    #[must_use]
    pub const fn low_water(&self) -> &LowWater {
        &self.low_water
    }

    /// This run's commands answered by `runner` where it scripts them
    /// (CLOUD-3135), each other one spawned.
    #[must_use]
    pub fn with_runner(mut self, runner: Runner) -> Self {
        self.runner = Some(runner);
        self
    }

    /// The run's scripted answer for `command`, if it has one.
    #[must_use]
    pub fn scripted(&self, command: &[String]) -> Option<Answered> {
        self.runner.as_ref()?.answer(command)
    }
}

// PROCESS-WIDE: a function the binary installs once at startup, the same for every run
/// What a run does on each open of a repository's unit store (CLOUD-1544): the
/// publisher's arm, handed the run it arms for, and set once at start so no
/// module below `land` names it.
pub static ON_OPEN: OnceLock<fn(&ParseCache, &Path, &Arc<Units>)> = OnceLock::new();

/// The run's own stores: each opened under the run's environment, so a write in
/// it reads and stops as that run does.
impl Stores for ParseCache {
    fn open(&self, path: &Path) -> Result<Arc<Units>, OpenError> {
        let units = self.kept().open(path)?;
        units.run_under(self.env().into_owned());
        Ok(units)
    }

    fn remove(&self, path: &Path) {
        self.kept().remove(path);
    }

    fn is_file(&self, path: &Path) -> bool {
        self.kept().is_file(path)
    }

    fn published(&self) -> Option<Arc<Units>> {
        self.kept().published()
    }

    fn opened(&self, root: &Path, units: &Arc<Units>) {
        if let Some(arm) = ON_OPEN.get() {
            arm(self, root, units);
        }
    }

    fn run_env(&self) -> HostEnv {
        self.env().into_owned()
    }

    fn files(&self) -> &dyn batten_fsio::files::Files {
        Self::files(self)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::{Arc, HostEnv, ParseCache, Placed};
    use batten_facts::unit_store::InMemory;
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;

    /// Fails by: a new run taking the first one's counts, memos or anchor, or
    /// losing its switch.
    #[test]
    fn a_new_run_is_configured_alike_and_remembers_nothing() {
        let first = ParseCache::at(Path::new("/entries"));
        first.count_parse();
        *first.memo::<Mutex<usize>>().lock().unwrap() = 7;
        assert_eq!(first.anchored(|| PathBuf::from("/a")), Path::new("/a"));

        let second = first.for_one_run();
        assert!(second.is_on());
        assert_eq!(second.dir(), Some(Path::new("/entries")));
        assert_eq!(second.parses(), 0);
        assert_eq!(*second.memo::<Mutex<usize>>().lock().unwrap(), 0);
        assert_eq!(second.anchored(|| PathBuf::from("/b")), Path::new("/b"));
        assert!(!ParseCache::off().for_one_run().is_on());
    }

    /// A RUN STANDS WHERE IT IS TOLD (CLOUD-2904 task 58): two runs of one
    /// process stand in two directories, a clone standing elsewhere resolves its
    /// own anchor while its counts stay the run's, and a run told nothing stands
    /// in the process's directory.
    #[test]
    fn a_run_stands_in_its_own_directory() {
        let here = std::env::current_dir().unwrap();
        let run = ParseCache::off();
        assert!(run.cwd().is_relative(), "a run handed no directory");
        assert_eq!(run.standing().unwrap(), here);
        assert_eq!(run.anchored(|| PathBuf::from("/a")), Path::new("/a"));

        let away = run.clone().with_cwd(Path::new("/away")).unwrap();
        assert_eq!(away.cwd(), Path::new("/away"));
        assert_eq!(away.standing().unwrap(), Path::new("/away"));
        assert_eq!(away.anchored(|| PathBuf::from("/b")), Path::new("/b"));
        assert_eq!(run.anchored(|| PathBuf::from("/c")), Path::new("/a"));
        away.count_parse();
        assert_eq!(run.parses(), 1, "the same run, standing elsewhere");

        let under = away.clone().with_cwd(Path::new("sub")).unwrap();
        assert_eq!(under.cwd(), Path::new("/away/sub"));
        let from_here = run.with_cwd(Path::new("sub")).unwrap();
        assert_eq!(from_here.cwd(), here.join("sub"));
    }

    /// Fails by: a store opened by a run writing under another environment, or
    /// removed, found or shared anywhere but in the set the run was handed.
    #[test]
    fn a_store_is_opened_under_its_runs_environment() {
        let path = Path::new("/state/units.redb");
        let env = HostEnv::default().sealed().set("NAME", "this run");
        let run = ParseCache::off()
            .with_stores(Arc::new(InMemory::default()))
            .with_host_env(env.clone());
        assert!(!run.stores().is_file(path));
        assert_eq!(run.stores().open(path).unwrap().env(), env);
        assert!(run.shared_stores().is_file(path));
        assert!(run.stores().published().is_none());
        run.stores().remove(path);
        assert!(!run.stores().is_file(path));
    }

    /// Fails by: a second call read by the first one's roots, or a call's run
    /// counting apart from the run it belongs to.
    #[test]
    fn each_call_reads_its_own_roots_and_shares_its_runs_counts() {
        let run = ParseCache::off();
        let placed = |root: &str| Placed {
            root: Some(PathBuf::from(root)),
            home: None,
        };
        let (one, two) = (run.for_call(placed("/one")), run.for_call(placed("/two")));
        one.count_parse();
        two.count_parse();
        let root = |call: &ParseCache| call.placed().and_then(|placed| placed.root.clone());
        assert_eq!(root(&one), Some(PathBuf::from("/one")));
        assert_eq!(root(&two), Some(PathBuf::from("/two")));
        assert!(run.placed().is_none());
        assert_eq!(run.parses(), 2);
    }
}
