//! A lap measured against its own ratchet, and a lap worse than it checked
//! against the real conformance fixtures (CLOUD-3123).
//!
//! THREE PARTS, ONE DIRECTION. Each lap's stages carry probes
//! ([`batten_facts::lap_probe::probes`]); [`metrics`] turns them, with the rates the
//! lap published at its start, into the row's metrics. A committed file per
//! stage, `bench/lap/<stage>`, holds the ratchet. A metric worse than its
//! ratchet TRIGGERS the step; the trigger never refuses a lap. A triggered lap
//! runs the consumer's fixture runner over the `real` cases of its scenario
//! and killed flag and compares counter CLASSES, never values ([`verdict`]).
//!
//! The engine names no test, runner or tool (rule 1): the fixture runner and
//! the cases file are the consumer's, given on the command line.

use crate::fsio::files::FilesAt as _;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

/// The variable the lap publishes its scenario under, for its steps.
pub const SCENARIO_ENV: &str = "BATTEN_LAP_SCENARIO";
/// The variable the lap publishes its rates under: `stage=rho/u` words, in
/// microseconds per reused receipt and per run unit, `-` where unobserved.
pub const RATES_ENV: &str = "BATTEN_LAP_RATES";
/// The variable the lap publishes its change share under: `changed/tracked`.
pub const CHANGE_ENV: &str = "BATTEN_LAP_CHANGE";
/// Where the ratchets live, under the consumer's root.
pub const DIR: &str = "bench/lap";

/// One metric of the row's table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Metric {
    /// Receipt coverage: sealed receipts seen ÷ the stage's cases.
    M1,
    /// Selection loss: receipts dropped as unusable ÷ seen.
    M2,
    /// Starts per held case.
    M3,
    /// Skip cost: seconds per reuse ÷ seconds per run.
    M4,
    /// Stage time over its priced time.
    M5,
    /// Land over bare, cases whose test ran.
    M6r,
    /// Land over bare, cases replayed.
    M6h,
    /// Change share: context, never ratcheted.
    M7,
}

impl Metric {
    /// Every ratcheted metric, in table order.
    pub const RATCHETED: [Self; 7] = [
        Self::M1,
        Self::M2,
        Self::M3,
        Self::M4,
        Self::M5,
        Self::M6r,
        Self::M6h,
    ];

    /// The name the ratchet file carries.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::M1 => "m1",
            Self::M2 => "m2",
            Self::M3 => "m3",
            Self::M4 => "m4",
            Self::M5 => "m5",
            Self::M6r => "m6r",
            Self::M6h => "m6h",
            Self::M7 => "m7",
        }
    }

    fn parse(word: &str) -> Option<Self> {
        Self::RATCHETED
            .into_iter()
            .chain([Self::M7])
            .find(|metric| metric.as_str() == word)
    }

    /// Whether a higher value is better.
    #[must_use]
    pub const fn higher_is_better(self) -> bool {
        matches!(self, Self::M1)
    }

    /// The owner's end point, in thousandths: a ratchet stops tightening
    /// there. `None` where the row names none.
    #[must_use]
    pub const fn target(self) -> Option<u64> {
        match self {
            Self::M1 | Self::M6r => Some(1000),
            Self::M2 | Self::M3 => Some(0),
            Self::M4 | Self::M5 | Self::M6h | Self::M7 => None,
        }
    }

    /// Whether `a` is strictly worse than `b`.
    #[must_use]
    pub const fn worse(self, a: u64, b: u64) -> bool {
        if self.higher_is_better() {
            a < b
        } else {
            a > b
        }
    }
}

/// Re-exported from [`batten_facts::lap_probe`], the leaf both this module and
/// `step` read, so neither reaches the other (`module_closure`).
pub use batten_facts::lap_probe::{Base, Rates};

/// The probes of one stage, by field word.
pub type Probes = BTreeMap<&'static str, u64>;

/// `a ÷ b` in thousandths; `None` where `b` is 0.
fn ratio(a: u64, b: u64) -> Option<u64> {
    (b > 0).then(|| u64::try_from(u128::from(a) * 1000 / u128::from(b)).unwrap_or(u64::MAX))
}

/// One stage's metrics, in thousandths; a metric absent was not measurable.
#[must_use]
pub fn metrics(
    stage: &str,
    probes: &Probes,
    rates: &Rates,
    change: Option<(u64, u64)>,
) -> BTreeMap<Metric, u64> {
    use batten_facts::lap_probe::Field as F;
    let get = |field: F| probes.get(field.as_str()).copied().unwrap_or(0);
    let has = |field: F| probes.contains_key(field.as_str());
    let mut out = BTreeMap::new();
    let mut put = |metric: Metric, value: Option<u64>| {
        if let Some(value) = value {
            out.insert(metric, value);
        }
    };
    if has(F::Seen) {
        // A UNIT STAGE: its receipts are keyed by content, so what selection
        // could see is its availability.
        put(Metric::M1, ratio(get(F::Seen), get(F::Receipts)));
        put(Metric::M2, ratio(get(F::Dropped), get(F::Seen)));
    } else if has(F::Bases) {
        // A WHOLE-STEP STAGE: available where any base held a record.
        put(Metric::M1, Some(if get(F::Bases) > 0 { 1000 } else { 0 }));
    }
    put(Metric::M3, ratio(get(F::HeldStarts), get(F::Held)));
    let (rho, u) = rates.by_stage.get(stage).copied().unwrap_or((None, None));
    if let (Some(rho), Some(u)) = (rho, u) {
        put(Metric::M4, ratio(rho, u));
    }
    let (reused, run) = (
        get(F::Reused),
        get(F::Cases).saturating_add(get(F::Mutants)),
    );
    // NOTHING REUSED AND NOTHING RUN prices 0 on any arm, and `ratio(_, 0)` is
    // `None`, so that case needs no arm of its own.
    let priced = match (reused, run, rho, u) {
        (0, run, _, Some(u)) => Some(u.saturating_mul(run)),
        (reused, 0, Some(rho), _) => Some(rho.saturating_mul(reused)),
        (reused, run, Some(rho), Some(u)) => Some(
            rho.saturating_mul(reused)
                .saturating_add(u.saturating_mul(run)),
        ),
        _ => None,
    };
    if let Some(priced) = priced {
        put(
            Metric::M5,
            ratio(get(F::Millis).saturating_mul(1000), priced),
        );
    }
    put(Metric::M6r, ratio(get(F::RunNext), get(F::RunWrap)));
    put(Metric::M6h, ratio(get(F::HeldNext), get(F::HeldSeal)));
    if let Some((changed, tracked)) = change {
        put(Metric::M7, ratio(changed, tracked));
    }
    out
}

/// Lines changed between two texts: every line of either side not matched,
/// as a multiset, on the other.
#[must_use]
pub fn changed_lines(before: Option<&str>, after: Option<&str>) -> u64 {
    let mut counts: BTreeMap<&str, i64> = BTreeMap::new();
    for line in before.unwrap_or_default().lines() {
        *counts.entry(line).or_default() += 1;
    }
    for line in after.unwrap_or_default().lines() {
        *counts.entry(line).or_default() -= 1;
    }
    counts.values().map(|n| n.unsigned_abs()).sum()
}

/// Parse `changed/tracked` ([`CHANGE_ENV`]).
#[must_use]
pub fn parse_change(text: &str) -> Option<(u64, u64)> {
    let (changed, tracked) = text.trim().split_once('/')?;
    Some((changed.parse().ok()?, tracked.parse().ok()?))
}

/// A stage's ratchet: metric to value, in thousandths.
pub type Ratchet = BTreeMap<Metric, u64>;

/// Parse a ratchet file: `<metric> <value>` lines; anything else is skipped,
/// and `m7` is context, never held.
#[must_use]
pub fn parse_ratchet(text: &str) -> Ratchet {
    text.lines()
        .filter_map(|line| {
            let (metric, value) = line.split_once(' ')?;
            Some((Metric::parse(metric.trim())?, value.trim().parse().ok()?))
        })
        .filter(|(metric, _)| *metric != Metric::M7)
        .collect()
}

/// A ratchet's file text, byte-stable.
#[must_use]
pub fn ratchet_text(ratchet: &Ratchet) -> String {
    ratchet
        .iter()
        .fold(String::new(), |mut out, (metric, value)| {
            let _ = writeln!(out, "{} {value}", metric.as_str());
            out
        })
}

/// What `--write` commits: the observed value where no ratchet is held, else
/// the held one tightened toward the observed, stopping at the target, and
/// never loosened.
#[must_use]
pub fn tightened(held: Option<&Ratchet>, observed: &BTreeMap<Metric, u64>) -> Ratchet {
    let mut out = held.cloned().unwrap_or_default();
    for metric in Metric::RATCHETED {
        let Some(&seen) = observed.get(&metric) else {
            continue;
        };
        let next = match held.and_then(|held| held.get(&metric)).copied() {
            // THE RATCHET STARTS WHERE THE LAP IS, even past the target.
            None => seen,
            Some(old) => {
                let better = if metric.worse(seen, old) { old } else { seen };
                match metric.target() {
                    Some(target) if !metric.worse(old, target) => old,
                    Some(target) if !metric.worse(better, target) => target,
                    _ => better,
                }
            }
        };
        out.insert(metric, next);
    }
    out
}

/// The metrics `observed` is worse on than `ratchet`: `(metric, held, seen)`.
#[must_use]
pub fn regressed(ratchet: &Ratchet, observed: &BTreeMap<Metric, u64>) -> Vec<(Metric, u64, u64)> {
    ratchet
        .iter()
        .filter_map(|(metric, held)| {
            let seen = *observed.get(metric)?;
            metric.worse(seen, *held).then_some((*metric, *held, seen))
        })
        .collect()
}

/// The metrics `tree` is looser on than `reference`, or drops.
#[must_use]
pub fn loosened(reference: &Ratchet, tree: Option<&Ratchet>) -> Vec<Metric> {
    reference
        .iter()
        .filter(|(metric, held)| {
            tree.and_then(|tree| tree.get(metric))
                .is_none_or(|now| metric.worse(*now, **held))
        })
        .map(|(metric, _)| *metric)
        .collect()
}

/// A counter's class over a side's steps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    /// None of the side's steps.
    Zero,
    /// Some of them.
    Some,
    /// One per step or more.
    All,
}

impl Class {
    /// `n` of a counter over `steps` steps.
    #[must_use]
    pub const fn of(n: u64, steps: u64) -> Self {
        if n == 0 {
            Self::Zero
        } else if n >= steps {
            Self::All
        } else {
            Self::Some
        }
    }
}

/// The counters both sides carry, in order.
pub const COUNTERS: [&str; 5] = ["keys", "diffs", "records", "pushed", "minted"];

/// One side's counters: its steps and each counter.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Side {
    /// Steps the side ran or answered.
    pub steps: u64,
    /// Each of [`COUNTERS`].
    pub counters: BTreeMap<String, u64>,
}

impl Side {
    /// Each counter's class.
    #[must_use]
    pub fn classes(&self) -> Vec<Class> {
        COUNTERS
            .iter()
            .map(|name| Class::of(self.counters.get(*name).copied().unwrap_or(0), self.steps))
            .collect()
    }

    /// The lap's own side: its ledger's probes, summed over stages.
    #[must_use]
    pub fn of_lap(probes: &BTreeMap<String, Probes>) -> Self {
        let mut side = Self {
            steps: u64::try_from(probes.len()).unwrap_or(u64::MAX),
            ..Self::default()
        };
        for name in COUNTERS {
            let n = probes
                .values()
                .map(|stage| stage.get(name).copied().unwrap_or(0))
                .fold(0_u64, u64::saturating_add);
            side.counters.insert(name.to_owned(), n);
        }
        side
    }

    /// A runner's line: `case <id> steps=N keys=N …`, its id and side.
    #[must_use]
    pub fn parse_case(line: &str) -> Option<(String, Self)> {
        let mut words = line.split_whitespace();
        if words.next()? != "case" {
            return None;
        }
        let id = words.next()?.to_owned();
        let mut side = Self::default();
        for word in words {
            let (name, n) = word.split_once('=')?;
            let n: u64 = n.parse().ok()?;
            if name == "steps" {
                side.steps = n;
            } else {
                side.counters.insert(name.to_owned(), n);
            }
        }
        Some((id, side))
    }
}

/// What a triggered lap answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// A matching fixture's classes equal the lap's; its id.
    Agrees(String),
    /// No `real` case has this scenario and killed flag.
    Uncovered,
    /// No matching fixture's classes equal the lap's.
    Misrepresents,
    /// The lap's inputs could not be read; what could not.
    Unread(String),
}

impl Verdict {
    /// The verdict's one pointer line.
    #[must_use]
    pub fn line(&self, scenario: &str, killed: bool) -> String {
        match self {
            Self::Agrees(id) => format!("lap corpus agrees {scenario} killed={killed} {id}"),
            Self::Uncovered => format!("lap corpus uncovered {scenario} killed={killed}"),
            Self::Misrepresents => {
                format!("lap corpus misrepresents {scenario} killed={killed}")
            }
            Self::Unread(what) => format!("lap corpus unread {what}"),
        }
    }

    /// The exit house-style §7 gives it.
    #[must_use]
    pub const fn exit(&self) -> crate::ExitCode {
        match self {
            Self::Agrees(_) => crate::ExitCode::Success,
            Self::Uncovered | Self::Misrepresents => crate::ExitCode::Usage,
            Self::Unread(_) => crate::ExitCode::Internal,
        }
    }
}

/// The verdict over the lap's side and each matched fixture's. Reads only
/// counters: no second, no path, no clock.
#[must_use]
pub fn verdict(lap: &Side, fixtures: &[(String, Side)]) -> Verdict {
    if fixtures.is_empty() {
        return Verdict::Uncovered;
    }
    let want = lap.classes();
    fixtures
        .iter()
        .find(|(_, side)| side.classes() == want)
        .map_or(Verdict::Misrepresents, |(id, _)| {
            Verdict::Agrees(id.clone())
        })
}

/// The `real` cases of a cases file with this scenario and killed flag.
///
/// # Errors
///
/// The file is not TOML.
pub fn matching_cases(text: &str, scenario: &str, killed: bool) -> anyhow::Result<Vec<String>> {
    let doc: toml::Table = toml::from_str(text)?;
    let cases = doc
        .get("case")
        .and_then(toml::Value::as_array)
        .cloned()
        .unwrap_or_default();
    Ok(cases
        .iter()
        .filter_map(toml::Value::as_table)
        .filter(|case| case.get("real").and_then(toml::Value::as_bool) == Some(true))
        .filter(|case| case.get("scenario").and_then(toml::Value::as_str) == Some(scenario))
        .filter(|case| {
            case.get("killed")
                .and_then(toml::Value::as_bool)
                .unwrap_or(false)
                == killed
        })
        .filter_map(|case| {
            case.get("id")
                .and_then(toml::Value::as_str)
                .map(str::to_owned)
        })
        .collect())
}

/// The file a stage's ratchet lives in: its name with `:` spelled `-`, so it
/// is a legal file name on every platform.
#[must_use]
pub fn ratchet_path(root: &Path, stage: &str) -> std::path::PathBuf {
    root.join(DIR).join(stage.replace(':', "-"))
}

/// The variable the fixture runner writes its `case …` lines to a file under.
pub const OUT_ENV: &str = "BATTEN_CORPUS_OUT";
/// The variable the matched case ids are published under too, space-joined,
/// for a runner whose argv cannot carry them.
pub const CASES_ENV: &str = "BATTEN_CORPUS_CASES";

/// The inputs `land corpus` reads, gathered so [`run`] is testable whole.
#[derive(Debug, Clone, Default)]
pub struct Ask<'a> {
    /// Commit this lap's metrics.
    pub write: bool,
    /// The consumer's cases file, relative to the root.
    pub cases: Option<&'a str>,
    /// The trunk reference a ratchet may not loosen against.
    pub against: Option<&'a str>,
    /// The consumer's fixture runner.
    pub runner: &'a [String],
}

/// Every stage's ratchet the tree holds, by stage file name.
#[doc(hidden)]
#[must_use]
pub fn held_ratchets(
    files: &dyn crate::fsio::files::Files,
    root: &Path,
) -> BTreeMap<String, Ratchet> {
    let dir = root.join(DIR);
    files
        .list(&dir)
        .into_iter()
        .flatten()
        .filter_map(|name| {
            let text = files.source_text(&dir.join(&name)).ok()?;
            Some((name, parse_ratchet(&text)))
        })
        .collect()
}

/// The loosenings the tree makes against the reference's ratchets, by file
/// and metric: a metric looser than the reference's, or one the tree drops.
/// Pure: the caller reads both sides.
#[must_use]
pub fn loosenings(
    reference: &BTreeMap<String, Ratchet>,
    tree: &BTreeMap<String, Ratchet>,
) -> Vec<(String, Metric)> {
    reference
        .iter()
        .flat_map(|(file, held)| {
            loosened(held, tree.get(file))
                .into_iter()
                .map(move |metric| (file.clone(), metric))
        })
        .collect()
}

/// What a refused loosening answers: one pointer line per loosening and `2`,
/// unless the same range changes the cases file. `None` where nothing is
/// refused.
///
/// # Errors
///
/// Output cannot be written.
pub fn refuse_loosenings(
    loosenings: &[(String, Metric)],
    cases_changed: bool,
    out: &mut dyn std::io::Write,
) -> anyhow::Result<Option<crate::ExitCode>> {
    if loosenings.is_empty() || cases_changed {
        return Ok(None);
    }
    for (file, metric) in loosenings {
        writeln!(out, "lap corpus loosened {file} {}", metric.as_str())?;
    }
    Ok(Some(crate::ExitCode::Violation))
}

/// The reference `against`'s ratchets, read out of git, by stage file name.
#[doc(hidden)]
#[must_use]
pub fn reference_ratchets(
    env: &batten_ambient::host::HostEnv,
    root: &Path,
    against: &str,
) -> BTreeMap<String, Ratchet> {
    crate::git::list_tree(env, root, against, DIR)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|name| {
            let file = name.rsplit('/').next().unwrap_or(&name).to_owned();
            let text = crate::git::show(env, root, against, &format!("{DIR}/{file}")).ok()?;
            Some((file, parse_ratchet(&text)))
        })
        .collect()
}

/// The paths a range changed, read only when asked.
pub type Changed<'a> = &'a dyn Fn() -> anyhow::Result<std::collections::BTreeSet<String>>;

/// [`refuse_loosenings`] over `reference` and this tree's ratchets
/// ([`held_ratchets`]). `changed` is the range's changed paths.
///
/// # Errors
///
/// The range cannot be read, or output cannot be written.
#[doc(hidden)]
pub fn refused_loosening(
    files: &dyn crate::fsio::files::Files,
    reference: &BTreeMap<String, Ratchet>,
    root: &Path,
    cases: Option<&str>,
    changed: Changed<'_>,
    out: &mut dyn std::io::Write,
) -> anyhow::Result<Option<crate::ExitCode>> {
    let found = loosenings(reference, &held_ratchets(files, root));
    if found.is_empty() {
        return Ok(None);
    }
    // THE RANGE IS READ ONLY WHERE A CASES FILE COULD BE IN IT (lazy
    // evaluation, `rules/rust.md`): with none declared, no change excuses a
    // loosening, and the range answers nothing.
    let cases_changed = match cases {
        Some(cases) => changed()?.contains(cases),
        None => false,
    };
    refuse_loosenings(&found, cases_changed, out)
}

/// What a lap handed its `land corpus` step: its stages' probes, and what it
/// published at its start.
#[derive(Debug, Clone, Default)]
pub struct Lap {
    /// Each stage's probes.
    pub probes: BTreeMap<String, Probes>,
    /// The rates the lap computed once at its start.
    pub rates: Rates,
    /// Its change share, `changed/tracked`.
    pub change: Option<(u64, u64)>,
    /// The scenario it classified; empty where it published none.
    pub scenario: String,
}

impl Lap {
    /// The lap `lookup` publishes (the process environment, in [`run`]) and
    /// the lap's count store, so the store read and every published variable
    /// are driven in process. Reads no lap history.
    #[must_use]
    pub fn from_vars(
        files: &dyn crate::fsio::files::Files,
        env: &batten_ambient::host::HostEnv,
        root: &Path,
        lookup: &dyn Fn(&str) -> Option<String>,
    ) -> Self {
        let var = |name: &str| lookup(name).filter(|v| !v.trim().is_empty());
        Self {
            probes: var(batten_facts::lap_probe::TASK_PID)
                .zip(crate::git::found_store_git_dir(env, root))
                .map_or_else(Default::default, |(pid, git_dir)| {
                    let entries = crate::record::keyed_group_entries(
                        files,
                        &git_dir,
                        batten_facts::lap_probe::FAMILY,
                        pid.trim(),
                    );
                    batten_facts::lap_probe::probes(entries.iter().map(|(_, value)| value.as_str()))
                }),
            rates: var(RATES_ENV).map_or_else(Rates::default, |line| Rates::parse(&line)),
            change: var(CHANGE_ENV).and_then(|text| parse_change(&text)),
            scenario: var(SCENARIO_ENV).unwrap_or_default(),
        }
    }
}

/// The fixture runner: handed the matched ids, it answers its `case …` lines,
/// or `None` where it could not run.
pub type Fixtures<'a> = &'a dyn Fn(&[String]) -> Option<String>;

/// `batten land corpus` (CLOUD-3123): hold this lap's metrics to their
/// ratchets; a lap worse than one is checked against the real fixtures.
///
/// UNTRIGGERED IT READS ONLY the lap's own probes and the committed ratchets,
/// starts no process and reads no lap history: the rates come from the lap,
/// published once at its start.
///
/// # Errors
///
/// Output cannot be written.
pub fn run(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    ask: &Ask<'_>,
    out: &mut dyn std::io::Write,
) -> anyhow::Result<crate::ExitCode> {
    let lap = Lap::from_vars(cache.files(), &cache.env(), root, &|name| {
        cache.env().var(name)
    });
    run_from(cache, root, ask, &lap, out)
}

/// [`run`] over a handed-in lap: the loosening refusal against
/// [`Ask::against`], read off this tree and the reference, then the lap,
/// with the declared runner as its fixtures where [`runs_fixtures`].
///
/// # Errors
///
/// Output cannot be written, or the reference cannot be read.
pub fn run_from(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    ask: &Ask<'_>,
    lap: &Lap,
    out: &mut dyn std::io::Write,
) -> anyhow::Result<crate::ExitCode> {
    let files = cache.files();
    if let Some(against) = ask.against {
        let changed = || {
            let head = crate::git::head_commit(&cache.env(), root)?;
            crate::git::paths_changed_between(&cache.env(), root, against, &head)
        };
        let reference = reference_ratchets(&cache.env(), root, against);
        if let Some(code) = refused_loosening(files, &reference, root, ask.cases, &changed, out)? {
            return Ok(code);
        }
    }
    let spawned = |ids: &[String]| spawn_runner(cache, root, ask.runner, ids);
    let fixtures: Option<Fixtures<'_>> = runs_fixtures(ask.runner).then_some(&spawned);
    run_lap(files, root, ask, lap, fixtures, out)
}

/// Whether a lap has fixtures to run: a declared runner, never an empty one.
#[must_use]
pub fn runs_fixtures(runner: &[String]) -> bool {
    !runner.is_empty()
}

/// [`run`] over a lap's handed-in inputs and fixture runner: no environment,
/// no store, no spawn of its own.
///
/// # Errors
///
/// Output cannot be written, or a ratchet cannot be.
pub fn run_lap(
    files: &dyn crate::fsio::files::Files,
    root: &Path,
    ask: &Ask<'_>,
    lap: &Lap,
    fixtures: Option<Fixtures<'_>>,
    out: &mut dyn std::io::Write,
) -> anyhow::Result<crate::ExitCode> {
    let observed: BTreeMap<&String, BTreeMap<Metric, u64>> = lap
        .probes
        .iter()
        .map(|(stage, probes)| (stage, metrics(stage, probes, &lap.rates, lap.change)))
        .collect();
    if ask.write {
        for (stage, seen) in &observed {
            let path = ratchet_path(root, stage);
            let held = files
                .source_text(&path)
                .ok()
                .map(|text| parse_ratchet(&text));
            if let Some(dir) = path.parent() {
                files.create_dir_all(dir)?;
            }
            let text = ratchet_text(&tightened(held.as_ref(), seen));
            files.replace(&path, text.as_bytes())?;
        }
        writeln!(out, "lap corpus wrote {} stage(s)", observed.len())?;
        return Ok(crate::ExitCode::Success);
    }
    let mut regressions = Vec::new();
    for (stage, seen) in &observed {
        let Ok(text) = files.source_text(&ratchet_path(root, stage)) else {
            continue;
        };
        for (metric, held, now) in regressed(&parse_ratchet(&text), seen) {
            regressions.push(format!(
                "lap corpus regressed {stage} {} {held} {now}",
                metric.as_str()
            ));
        }
    }
    if regressions.is_empty() {
        writeln!(out, "lap corpus clear")?;
        return Ok(crate::ExitCode::Success);
    }
    for line in &regressions {
        writeln!(out, "{line}")?;
    }
    let killed = lap
        .probes
        .values()
        .any(|stage| stage.get("killed").copied().unwrap_or(0) > 0);
    let verdict = triggered(files, root, ask, lap, killed, fixtures);
    writeln!(out, "{}", verdict.line(&lap.scenario, killed))?;
    Ok(verdict.exit())
}

/// The consumer's runner started over `ids`, its `case …` lines read back
/// from [`OUT_ENV`]'s file. `None` where it did not exit 0.
#[must_use]
pub fn spawn_runner(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    runner: &[String],
    ids: &[String],
) -> Option<String> {
    let file = crate::scratch::scratch("lap-corpus").join("cases");
    let mut command = runner.to_vec();
    command.extend(ids.iter().cloned());
    let ran = crate::exec::run_in_env(
        cache,
        root,
        &command,
        &[
            (OUT_ENV.to_owned(), file.to_string_lossy().into_owned()),
            (CASES_ENV.to_owned(), ids.join(" ")),
        ],
    );
    said(cache.files(), &ran, &file)
}

/// What a runner that ran as `ran` said: its lines from `file` when it
/// succeeded, else `None` (CLOUD-3129: the decision apart from the spawn, so a
/// case judges a failed runner without starting one).
#[doc(hidden)]
#[must_use]
pub fn said(
    files: &dyn crate::fsio::files::Files,
    ran: &anyhow::Result<crate::ExitCode>,
    file: &Path,
) -> Option<String> {
    matches!(ran, Ok(crate::ExitCode::Success))
        .then(|| files.source_text_at(file).unwrap_or_default())
}

/// A triggered lap's verdict: unread inputs first, then the fixtures.
fn triggered(
    files: &dyn crate::fsio::files::Files,
    root: &Path,
    ask: &Ask<'_>,
    lap: &Lap,
    killed: bool,
    fixtures: Option<Fixtures<'_>>,
) -> Verdict {
    // COULD NOT LOOK: a failed selection's counts are no evidence.
    if let Some(stage) = lap
        .probes
        .iter()
        .find(|(_, stage)| stage.get("unread").copied().unwrap_or(0) > 0)
        .map(|(stage, _)| stage)
    {
        return Verdict::Unread(stage.clone());
    }
    if lap.scenario.is_empty() {
        return Verdict::Unread(String::from("scenario"));
    }
    let Some(text) = ask
        .cases
        .and_then(|cases| files.source_text(&root.join(cases)).ok())
    else {
        return Verdict::Unread(String::from("cases"));
    };
    let Ok(ids) = matching_cases(&text, &lap.scenario, killed) else {
        return Verdict::Unread(String::from("cases"));
    };
    if ids.is_empty() {
        return Verdict::Uncovered;
    }
    let Some(said) = fixtures.and_then(|fixtures| fixtures(&ids)) else {
        return Verdict::Unread(String::from("runner"));
    };
    let matched: Vec<(String, Side)> = said
        .lines()
        .filter_map(Side::parse_case)
        .filter(|(id, _)| ids.contains(id))
        .collect();
    verdict(&Side::of_lap(&lap.probes), &matched)
}
