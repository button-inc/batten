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
        }
    }

    fn parse(word: &str) -> Option<Self> {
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
            let (Some(_step), Some(_shard), Some(field), Some(n), None) = (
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
                Field::Red => &mut counts.red,
                Field::Cases => &mut counts.cases,
                Field::Mutants => &mut counts.mutants,
                Field::Diffs => &mut counts.diffs,
                Field::Keys => &mut counts.keys,
                Field::Records => &mut counts.records,
                Field::Pushed => &mut counts.pushed,
            };
            *slot += n;
            seen = true;
        }
        seen.then_some(counts)
    }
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
            "fmt - red 1",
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
