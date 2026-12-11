//! What one land lap ran, counted where it was decided (CLOUD-2982).
//!
//! The gate already talks to its supervising lap under the task pid that
//! `verify_stall` exports, as `step::red_to_supervisor` does. The counts ride
//! the same channel: one grouped `step-counts` record per (step, shard, field)
//! under that pid, so two writers never share an entry, and every value names
//! itself (`<step> <shard> <field> <n>`), so a sum needs no key to read it.
//!
//! No stderr is parsed. The lap sums the group after its gate and prints one
//! closing line; a ceiling reads the same sum.

use std::io::Write;
use std::path::Path;

/// The grouped family the counts live in, one group per lap task pid.
pub const FAMILY: &str = "step-counts";
/// The environment variable a stage's command reads its step id from.
pub const STEP: &str = batten_facts::unit_store::STEP_ENV;
/// The environment variable a stage's command reads its shard from (`-` for none).
pub const SHARD: &str = "BATTEN_STEP_SHARD";

/// One counted field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    /// A step that ran its command.
    Ran,
    /// A step answered from a step receipt.
    Hit,
    /// A step that ended red.
    Red,
    /// Test cases a step ran.
    Cases,
    /// Mutants a step ran.
    Mutants,
    /// Comparisons a step made against a record or the target (CLOUD-3043).
    Diffs,
    /// Keys a step computed because a comparison could not decide.
    Keys,
    /// Step records a step wrote.
    Records,
    /// Unit-store rows a step's process published.
    Pushed,
    /// Milliseconds a stage took, hit, ran or red (the ledger's `secs`).
    Millis,
    /// Receipts a stage holds: 1 for a whole-step stage, its units for a
    /// unit stage (the ledger's baseline `N_s`).
    Receipts,
    /// Of those, the receipts it reused rather than ran.
    Reused,
    /// Sealed receipts selection could see (CLOUD-3123 M1, M2).
    Seen,
    /// Of those, the receipts selection dropped as unusable (M2).
    Dropped,
    /// Cases a selection held (M3's denominator). A replay of a pass or red
    /// the step itself recorded earlier is not a hold.
    Held,
    /// Held cases whose test process was started only to replay (M3).
    HeldStarts,
    /// 1 where the stage started over an unfinished run of itself.
    Killed,
    /// 1 where the stage's selection failed: its counts are no evidence.
    Unread,
    /// Microseconds nextest reported over cases whose test ran (M6r).
    RunNext,
    /// Microseconds the wrapper timed those tests at (M6r).
    RunWrap,
    /// Microseconds nextest reported over replayed cases (M6h), read before
    /// any rewrite.
    HeldNext,
    /// The receipts' recorded run microseconds for those cases (M6h).
    HeldSeal,
    /// A whole-step stage's bases that held a record, a [`crate::lap_corpus::Base`] mask.
    Bases,
    /// The base that answered, its bit; 0 where none did.
    BaseAnswer,
    /// Receipts a step minted.
    Minted,
}

impl Field {
    /// The word the record carries.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ran => "ran",
            Self::Hit => "hit",
            Self::Red => "red",
            Self::Diffs => "diffs",
            Self::Keys => "keys",
            Self::Records => "records",
            Self::Pushed => "pushed",
            Self::Cases => "cases",
            Self::Mutants => "mutants",
            Self::Millis => "millis",
            Self::Receipts => "receipts",
            Self::Reused => "reused",
            Self::Seen => "seen",
            Self::Dropped => "dropped",
            Self::Held => "held",
            Self::HeldStarts => "held_starts",
            Self::Killed => "killed",
            Self::Unread => "unread",
            Self::RunNext => "run_next",
            Self::RunWrap => "run_wrap",
            Self::HeldNext => "held_next",
            Self::HeldSeal => "held_seal",
            Self::Bases => "bases",
            Self::BaseAnswer => "base_answer",
            Self::Minted => "minted",
        }
    }

    /// The field a record's word names.
    #[must_use]
    pub fn parse(word: &str) -> Option<Self> {
        Some(match word {
            "ran" => Self::Ran,
            "hit" => Self::Hit,
            "red" => Self::Red,
            "cases" => Self::Cases,
            "mutants" => Self::Mutants,
            "diffs" => Self::Diffs,
            "keys" => Self::Keys,
            "records" => Self::Records,
            "pushed" => Self::Pushed,
            "millis" => Self::Millis,
            "receipts" => Self::Receipts,
            "reused" => Self::Reused,
            "seen" => Self::Seen,
            "dropped" => Self::Dropped,
            "held" => Self::Held,
            "held_starts" => Self::HeldStarts,
            "killed" => Self::Killed,
            "unread" => Self::Unread,
            "run_next" => Self::RunNext,
            "run_wrap" => Self::RunWrap,
            "held_next" => Self::HeldNext,
            "held_seal" => Self::HeldSeal,
            "bases" => Self::Bases,
            "base_answer" => Self::BaseAnswer,
            "minted" => Self::Minted,
            _ => return None,
        })
    }
}

/// The summed counts of one lap.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    /// Steps that ran their command.
    pub steps: u64,
    /// Test cases run.
    pub cases: u64,
    /// Mutants run.
    pub mutants: u64,
    /// Steps answered from a step receipt.
    pub answered: u64,
    /// Steps that ended red.
    pub red: u64,
    /// Comparisons the lap's steps made.
    pub diffs: u64,
    /// Keys the lap's steps computed.
    pub keys: u64,
    /// Step records the lap's steps wrote.
    pub records: u64,
    /// Unit-store rows the lap's steps published.
    pub pushed: u64,
}

impl Counts {
    /// The lap's closing line. Numbers only.
    #[must_use]
    pub fn line(&self) -> String {
        format!(
            "lap ran {} step(s), {} case(s), {} mutant(s); answered {} step(s), {} red",
            self.steps, self.cases, self.mutants, self.answered, self.red
        )
    }

    /// The lap's engine counters (CLOUD-3043), one line, numbers only: what
    /// its steps compared, keyed and recorded, summed. NO `pushed`: the
    /// harness reads it from the store's refs (`ca58dc960`), and an engine
    /// `pushed=0` here would be a claim about the store nothing measured.
    #[must_use]
    pub fn counters_line(&self) -> String {
        format!(
            "step counters diffs={} keys={} records={}",
            self.diffs, self.keys, self.records
        )
    }

    /// Sum self-describing values. `None` when there is nothing to sum or any
    /// value does not parse: counts that could not be read are never zero.
    #[must_use]
    pub fn sum<'a>(values: impl IntoIterator<Item = &'a str>) -> Option<Self> {
        let mut counts = Self::default();
        let mut seen = false;
        for value in values {
            let mut words = value.split_whitespace();
            let (Some(step), Some(_shard), Some(field), Some(n), None) = (
                words.next(),
                words.next(),
                words.next(),
                words.next(),
                words.next(),
            ) else {
                return None;
            };
            let n: u64 = n.parse().ok()?;
            let slot = match Field::parse(field)? {
                Field::Ran => &mut counts.steps,
                Field::Hit => &mut counts.answered,
                // THE GRAPH'S REDS ALONE (10 Dec): it counts each under no
                // step; a step's own `red` is its answered receipt's, for the
                // ledger, and counting both read one red twice.
                Field::Red if step == "-" => &mut counts.red,
                Field::Cases => &mut counts.cases,
                Field::Mutants => &mut counts.mutants,
                Field::Diffs => &mut counts.diffs,
                Field::Keys => &mut counts.keys,
                Field::Records => &mut counts.records,
                Field::Pushed => &mut counts.pushed,
                // PER STAGE ONLY: the lap total is the critical path, never a
                // sum ([`ledger`]), and a lap-wide receipt count mixes kinds.
                // THE CORPUS PROBES ARE PER STAGE TOO (CLOUD-3123), read by
                // [`probes`], never summed into the lap's closing line.
                Field::Red
                | Field::Millis
                | Field::Receipts
                | Field::Reused
                | Field::Seen
                | Field::Dropped
                | Field::Held
                | Field::HeldStarts
                | Field::Killed
                | Field::Unread
                | Field::RunNext
                | Field::RunWrap
                | Field::HeldNext
                | Field::HeldSeal
                | Field::Bases
                | Field::BaseAnswer
                | Field::Minted => continue,
            };
            *slot += n;
            seen = true;
        }
        seen.then_some(counts)
    }
}

/// One stage's ledger row: what it held, reused, ran and cost.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Stage {
    /// Receipts the stage holds (`N_s`); 1 when it reported none (whole step).
    pub receipts: u64,
    /// Receipts reused: a whole-step hit or red answer reuses its one.
    pub reused: u64,
    /// Units run.
    pub run: u64,
    /// Milliseconds, over every shard.
    pub millis: u64,
}

impl Stage {
    /// `ledger <stage> receipts= reused= run= secs= target=`, integers only
    /// (rule 4); `target=unset` where no earlier row priced it.
    #[must_use]
    pub fn line(&self, stage: &str, target: Option<u64>) -> String {
        format!(
            "ledger {stage} receipts={} reused={} run={} secs={} target={}",
            self.receipts,
            self.reused,
            self.run,
            self.millis.div_ceil(1000),
            target.map_or_else(|| "unset".to_owned(), |t| t.to_string())
        )
    }
}

/// Every stage's row from self-describing values, by stage id. A value that
/// does not parse is skipped here, not fatal: one bad row must not blank the
/// ledger the way it blanks [`Counts::sum`]'s lap total.
#[must_use]
pub fn ledger<'a>(
    values: impl IntoIterator<Item = &'a str>,
) -> std::collections::BTreeMap<String, Stage> {
    #[derive(Default)]
    struct Raw {
        answered: u64,
        ran: u64,
        units_run: u64,
        receipts: Option<u64>,
        reused: u64,
        millis: u64,
    }
    let mut raw: std::collections::BTreeMap<String, Raw> = std::collections::BTreeMap::new();
    for value in values {
        let words: Vec<&str> = value.split_whitespace().collect();
        let [step, _shard, field, n] = words[..] else {
            continue;
        };
        let (Some(field), Ok(n)) = (Field::parse(field), n.parse::<u64>()) else {
            continue;
        };
        if step == "-" {
            continue;
        }
        let row = raw.entry(step.to_owned()).or_default();
        match field {
            Field::Millis => row.millis += n,
            Field::Receipts => *row.receipts.get_or_insert(0) += n,
            Field::Reused => row.reused += n,
            Field::Hit | Field::Red => row.answered += n,
            Field::Ran => row.ran += n,
            Field::Cases | Field::Mutants => row.units_run += n,
            Field::Diffs
            | Field::Keys
            | Field::Records
            | Field::Pushed
            | Field::Seen
            | Field::Dropped
            | Field::Held
            | Field::HeldStarts
            | Field::Killed
            | Field::Unread
            | Field::RunNext
            | Field::RunWrap
            | Field::HeldNext
            | Field::HeldSeal
            | Field::Bases
            | Field::BaseAnswer
            | Field::Minted => {}
        }
    }
    raw.into_iter()
        .map(|(step, row)| {
            let stage = match row.receipts {
                // A UNIT STAGE names its units: reuse and runs are per unit.
                Some(receipts) => Stage {
                    receipts,
                    reused: row.reused,
                    run: row.units_run,
                    millis: row.millis,
                },
                // A STAGE THAT NAMED NO UNITS IS ONE WHOLE-STEP RECEIPT: an
                // answer (hit or red) reused it, a run did not.
                None => Stage {
                    receipts: 1,
                    reused: u64::from(row.answered > 0),
                    run: u64::from(row.answered == 0 && row.ran > 0),
                    millis: row.millis,
                },
            };
            (step, stage)
        })
        .collect()
}

/// The fastest rates earlier ledger rows showed, in milliseconds: per stage,
/// per reused receipt (`rho`, from rows that only reused) and per unit run
/// (`u`, from rows that only ran); plus `rho*`, the fastest reuse anywhere.
/// Rates are in thousandths of a millisecond, so no float is needed.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Best {
    rho: std::collections::BTreeMap<String, u64>,
    u: std::collections::BTreeMap<String, u64>,
    rho_star: Option<u64>,
}

impl Best {
    /// Read every `ledger` row in `lines` (a lap record).
    #[must_use]
    pub fn of<'a>(lines: impl IntoIterator<Item = &'a str>) -> Self {
        let mut best = Self::default();
        for line in lines {
            let Some(rest) = line.strip_prefix("ledger ") else {
                continue;
            };
            let mut words = rest.split_whitespace();
            let Some(stage) = words.next() else {
                continue;
            };
            let field = |name: &str| -> Option<u64> {
                rest.split_whitespace()
                    .find_map(|word| word.strip_prefix(name)?.strip_prefix('='))
                    .and_then(|n| n.parse::<u64>().ok())
            };
            let (Some(reused), Some(run), Some(secs)) =
                (field("reused"), field("run"), field("secs"))
            else {
                continue;
            };
            let micros = secs.saturating_mul(1_000_000);
            let lower = |slot: &mut std::collections::BTreeMap<String, u64>, rate: u64| {
                let held = slot.entry(stage.to_owned()).or_insert(rate);
                *held = (*held).min(rate);
            };
            if reused > 0 && run == 0 {
                let rate = micros / reused;
                lower(&mut best.rho, rate);
                best.rho_star = Some(best.rho_star.map_or(rate, |star| star.min(rate)));
            } else if run > 0 && reused == 0 {
                lower(&mut best.u, micros / run);
            }
        }
        best
    }

    /// The rates per stage, published at a lap's start (CLOUD-3123): each
    /// stage's own reuse rate, or the fastest anywhere, and its run rate.
    #[must_use]
    pub fn rates(&self) -> crate::lap_corpus::Rates {
        let stages: std::collections::BTreeSet<&String> =
            self.rho.keys().chain(self.u.keys()).collect();
        crate::lap_corpus::Rates {
            by_stage: stages
                .into_iter()
                .map(|stage| {
                    let rho = self.rho.get(stage).copied().or(self.rho_star);
                    (stage.clone(), (rho, self.u.get(stage).copied()))
                })
                .collect(),
        }
    }

    /// `T_s = ⌈0.85 · (ρ·reused + u·run)⌉` seconds, 15 % under the best seen;
    /// `None` (`unset`) where a rate the row needs was never observed.
    #[must_use]
    pub fn target(&self, stage_id: &str, stage: &Stage) -> Option<u64> {
        let rho = self.rho.get(stage_id).copied().or(self.rho_star);
        let reuse = if stage.reused == 0 {
            Some(0)
        } else {
            rho.map(|r| r.saturating_mul(stage.reused))
        };
        let run = if stage.run == 0 {
            Some(0)
        } else {
            self.u.get(stage_id).map(|u| u.saturating_mul(stage.run))
        };
        let micros = reuse?.saturating_add(run?).saturating_mul(85) / 100;
        Some(micros.div_ceil(1_000_000))
    }
}

/// `lap head= secs= stages= receipts= reused= red= verdict= free_mb=`: the
/// lap's wall seconds, its reuse over every stage, its reds, what its gate
/// answered (`green`, `red`, `moved` or `stalled`), and the lowest free MiB
/// any disk watcher read during it (plan G2's gate), `unread` where none
/// read the volume.
///
/// THE VERDICT IS THE GATE'S, NOT A COUNT (#1276, 11 Dec): a lap refused before
/// its graph (a link failure in `build:debug`) read `red=0`, and a lap a push
/// cancelled read `verify refused`, so `red=0` meant green, red and cut alike.
#[must_use]
pub fn lap_line(
    head: &str,
    wall: std::time::Duration,
    ledger: &std::collections::BTreeMap<String, Stage>,
    (red, verdict): (u64, &str),
    low_free_mb: Option<u64>,
) -> String {
    let receipts: u64 = ledger.values().map(|stage| stage.receipts).sum();
    let reused: u64 = ledger.values().map(|stage| stage.reused).sum();
    format!(
        "lap head={head} secs={} stages={} receipts={receipts} reused={reused} red={red} verdict={verdict} free_mb={}",
        wall.as_millis().div_ceil(1000),
        ledger.len(),
        low_free_mb.map_or_else(|| String::from("unread"), |free| free.to_string())
    )
}

/// Every stage's counted fields under task `pid`, summed over shards, by
/// stage then field (CLOUD-3123): what [`crate::lap_corpus`] reads. A value
/// that does not parse is skipped, as [`ledger`] skips it.
#[must_use]
pub fn probes<'a>(
    values: impl IntoIterator<Item = &'a str>,
) -> std::collections::BTreeMap<String, std::collections::BTreeMap<&'static str, u64>> {
    let mut out: std::collections::BTreeMap<String, std::collections::BTreeMap<&'static str, u64>> =
        std::collections::BTreeMap::new();
    for value in values {
        let words: Vec<&str> = value.split_whitespace().collect();
        let [step, _shard, field, n] = words[..] else {
            continue;
        };
        let (Some(field), Ok(n)) = (Field::parse(field), n.parse::<u64>()) else {
            continue;
        };
        if step == "-" {
            continue;
        }
        let slot = out
            .entry(step.to_owned())
            .or_default()
            .entry(field.as_str())
            .or_insert(0);
        *slot = if matches!(
            field,
            Field::Bases | Field::BaseAnswer | Field::Killed | Field::Unread
        ) {
            *slot | n
        } else {
            slot.saturating_add(n)
        };
    }
    out
}

/// Every stage's probes under task `pid` ([`probes`]).
#[must_use]
pub fn read_probes(
    git_dir: &Path,
    pid: &str,
) -> std::collections::BTreeMap<String, std::collections::BTreeMap<&'static str, u64>> {
    let entries = crate::record::keyed_group_entries(git_dir, FAMILY, pid.trim());
    probes(entries.iter().map(|(_, value)| value.as_str()))
}

/// Every stage's row under task `pid`.
#[must_use]
pub fn read_ledger(git_dir: &Path, pid: u32) -> std::collections::BTreeMap<String, Stage> {
    let entries = crate::record::keyed_group_entries(git_dir, FAMILY, &pid.to_string());
    ledger(entries.iter().map(|(_, value)| value.as_str()))
}

/// The key, and the value, one writer's entry carries.
fn entry(step: &str, shard: &str, field: Field) -> String {
    format!("{step} {shard} {}", field.as_str())
}

/// Record `n` for one (step, shard, field) under task `pid`, whole.
pub fn write(git_dir: &Path, pid: &str, step: &str, shard: &str, field: Field, n: u64) {
    let key = entry(step, shard, field);
    let _ =
        crate::record::keyed_group_write(git_dir, FAMILY, pid.trim(), &key, &format!("{key} {n}"));
}

/// Record `n` for one field to the supervising lap, if a lap supervises this
/// process. The step and shard come from [`STEP`] and [`SHARD`] when the caller
/// names none.
pub fn to_supervisor(step: Option<&str>, field: Field, n: u64) {
    let Some(pid) = std::env::var(crate::step::TASK_PID)
        .ok()
        .filter(|pid| !pid.trim().is_empty())
    else {
        return;
    };
    let step = step.map_or_else(
        || std::env::var(STEP).unwrap_or_else(|_| "-".to_owned()),
        str::to_owned,
    );
    // A REACH SEED REPORTS UNDER ITS OWN NAME (#1276, 10 Dec): it inherits the
    // journaled stage's name, and its cases, mutants and seconds overwrote the
    // stage's row: `ledger test:cargo receipts=105 reused=103 run=2` in 14
    // laps whose stage ran 12809 cases. Conformance F3 reads the seed's
    // counts under the stage's name and fails on any.
    let step = if std::env::var_os(batten_facts::unit_store::SEED_ENV).is_some() {
        format!("{step}:seed")
    } else {
        step
    };
    let shard = std::env::var(SHARD)
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "-".to_owned());
    let Ok(git_dir) = crate::git::store_git_dir(Path::new(".")) else {
        return;
    };
    write(&git_dir, &pid, &step, &shard, field, n);
}

/// The summed counts under task `pid`, or `None` where they could not be read.
#[must_use]
pub fn read(git_dir: &Path, pid: u32) -> Option<Counts> {
    let entries = crate::record::keyed_group_entries(git_dir, FAMILY, &pid.to_string());
    Counts::sum(entries.iter().map(|(_, value)| value.as_str()))
}

/// Remove every count under task `pid`, before its gate runs.
pub fn clear(git_dir: &Path, pid: u32) {
    let group = pid.to_string();
    for (name, _) in crate::record::keyed_group_entries(git_dir, FAMILY, &group) {
        let _ = crate::record::keyed_group_remove(git_dir, FAMILY, &group, &name);
    }
}

/// Print the closing line: the counts read, or all zeros where nothing ran.
pub fn say(counts: Option<Counts>, out: &mut dyn Write) {
    let counts = counts.unwrap_or_default();
    let _ = writeln!(out, "{}", counts.line());
    let _ = writeln!(out, "{}", counts.counters_line());
}

#[cfg(test)]
mod tests {
    use super::{Counts, Field};

    #[test]
    fn values_sum_by_field_and_nothing_to_sum_is_unread() {
        let counts = Counts::sum([
            "fmt - ran 1",
            "test - ran 1",
            "test - cases 2",
            "mutants 3 mutants 5",
            "pin - hit 1",
            // A step's own red is its answered receipt's; the graph's, under
            // no step, is the lap's count.
            "fmt - red 1",
            "- - red 1",
        ])
        .unwrap_or_else(|| panic!("parses"));
        assert_eq!(
            counts,
            Counts {
                steps: 2,
                cases: 2,
                mutants: 5,
                answered: 1,
                red: 1,
                ..Counts::default()
            }
        );
        assert_eq!(Counts::sum([]), None);
    }

    #[test]
    fn an_unparseable_value_makes_the_whole_sum_unread() {
        assert_eq!(Counts::sum(["fmt - ran 1", "fmt - ran"]), None);
        assert_eq!(Counts::sum(["fmt - nope 1"]), None);
        assert_eq!(Counts::sum(["fmt - ran x"]), None);
        assert_eq!(Counts::sum(["fmt - ran 1 extra"]), None);
    }

    /// THE LEDGER IS PER STAGE (plan G1): a whole-step hit reuses its one
    /// receipt, a whole-step run runs it, a unit stage reports its own units,
    /// shards sum, and the order values arrive in changes nothing.
    ///
    /// Fails by: a unit stage read as one receipt, an answer counted as a run,
    /// shards not summed, or a result that depends on value order.
    #[test]
    fn the_ledger_reads_each_stage_whole_or_by_unit_in_any_order() {
        let values = [
            "fmt - hit 1",
            "fmt - millis 120",
            "clippy - ran 1",
            "clippy - millis 195825",
            "test:cargo 0/2 ran 1",
            "test:cargo 0/2 cases 3",
            "test:cargo 1/2 cases 2",
            "test:cargo 0/2 millis 1500",
            "test:cargo 1/2 millis 2500",
            "test:cargo 0/2 reused 9000",
            "test:cargo 1/2 reused 10699",
            "test:cargo 0/2 receipts 9003",
            "test:cargo 1/2 receipts 10701",
        ];
        let forward = super::ledger(values);
        let backward = super::ledger(values.iter().rev().copied());
        assert_eq!(forward, backward, "order changes nothing");
        assert_eq!(
            forward["fmt"].line("fmt", None),
            "ledger fmt receipts=1 reused=1 run=0 secs=1 target=unset"
        );
        assert_eq!(
            forward["clippy"].line("clippy", Some(3)),
            "ledger clippy receipts=1 reused=0 run=1 secs=196 target=3"
        );
        assert_eq!(
            forward["test:cargo"].line("test:cargo", None),
            "ledger test:cargo receipts=19704 reused=19699 run=5 secs=4 target=unset"
        );
        assert_eq!(
            Counts::sum(values).map(|c| c.steps),
            Some(2),
            "lap total unchanged"
        );
        assert_eq!(
            super::lap_line(
                "abc",
                std::time::Duration::from_millis(61_001),
                &forward,
                (0, "green"),
                Some(11_361)
            ),
            "lap head=abc secs=62 stages=3 receipts=19706 reused=19700 red=0 verdict=green free_mb=11361"
        );
        assert!(
            super::lap_line(
                "abc",
                std::time::Duration::ZERO,
                &forward,
                (0, "green"),
                None
            )
            .ends_with(" free_mb=unread"),
            "no watcher read the volume: unread, never 0"
        );
    }

    /// TARGETS ARE 15 % UNDER THE BEST EVER SEEN (plan, operator 8 Dec): ρ
    /// from rows that only reused, u from rows that only ran, ρ* where a stage
    /// never reused, and `unset` where a rate it needs was never observed.
    ///
    /// Fails by: a mixed row taken as a rate, the worst row kept instead of
    /// the best, ρ* not used, or a target with an unobserved rate.
    #[test]
    fn targets_are_fifteen_percent_under_the_best_rates_seen() {
        let best = super::Best::of([
            "ledger fmt receipts=1 reused=1 run=0 secs=2 target=unset",
            "ledger fmt receipts=1 reused=1 run=0 secs=1 target=unset",
            "ledger t receipts=100 reused=0 run=100 secs=200 target=unset",
            "ledger t receipts=100 reused=50 run=50 secs=1 target=unset",
            "lap head=x secs=9",
        ]);
        let whole = |reused, run| super::Stage {
            receipts: 1,
            reused,
            run,
            millis: 0,
        };
        // fmt: best ρ 1000 ms → ⌈0.85 s⌉ = 1.
        assert_eq!(best.target("fmt", &whole(1, 0)), Some(1));
        // t never only-reused: ρ* (1000 ms/receipt) prices its 90 reused,
        // u = 2000 ms/unit its 10 run: ⌈0.85·(90+20)⌉ = 94.
        let t = super::Stage {
            receipts: 100,
            reused: 90,
            run: 10,
            millis: 0,
        };
        assert_eq!(best.target("t", &t), Some(94));
        // A stage that ran with no observed u is unset.
        assert_eq!(best.target("fmt", &whole(0, 1)), None);
        assert_eq!(super::Best::of([]).target("fmt", &whole(1, 0)), None);
    }

    #[test]
    fn the_closing_line_is_numbers_only() {
        let counts = Counts {
            steps: 4,
            cases: 4,
            mutants: 7,
            answered: 0,
            red: 0,
            ..Counts::default()
        };
        assert_eq!(
            counts.line(),
            "lap ran 4 step(s), 4 case(s), 7 mutant(s); answered 0 step(s), 0 red"
        );
        assert_eq!(Field::Mutants.as_str(), "mutants");
    }
}
