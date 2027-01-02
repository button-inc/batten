//! A lap's counted fields as words, and the per-stage probes `land corpus`
//! reads (CLOUD-3123).
//!
//! A LEAF ON PURPOSE: `lap_counts` writes these from inside `step`, and
//! `land corpus` reads them without reaching `step` (`module_closure`), so the
//! vocabulary both share lives below both.

/// The variable a lap's task pid is published under, for its steps.
pub const TASK_PID: &str = "BATTEN_TASK_PID";

/// The grouped family the counts live in, one group per lap task pid.
pub const FAMILY: &str = "step-counts";
/// The environment variable a stage's command reads its step id from.
pub const STEP: &str = crate::unit_store::STEP_ENV;
/// The environment variable a stage's command reads its shard from (`-` for none).
pub const SHARD: &str = "BATTEN_STEP_SHARD";

/// A whole-step stage's bases, as bits of one mask.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Base {
    /// A record at this commit.
    Commit = 1,
    /// A record on one of the branch's own commits.
    Branch = 2,
    /// The branch's last record, keyed to this tree.
    Last = 4,
    /// A record at the merge base or its nearest ancestor.
    MergeBase = 8,
}

impl Base {
    /// The mask of `held`.
    #[must_use]
    pub fn mask(held: &[Self]) -> u64 {
        held.iter().fold(0, |mask, base| mask | *base as u64)
    }
}

/// The rates a lap published at its start, per stage.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Rates {
    /// Microseconds per reused receipt and per run unit.
    pub by_stage: std::collections::BTreeMap<String, (Option<u64>, Option<u64>)>,
}

impl Rates {
    /// The published spelling (`BATTEN_LAP_RATES`).
    #[must_use]
    pub fn line(&self) -> String {
        let word = |rate: Option<u64>| rate.map_or_else(|| "-".to_owned(), |r| r.to_string());
        self.by_stage
            .iter()
            .map(|(stage, (rho, u))| format!("{stage}={}/{}", word(*rho), word(*u)))
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// Parse [`Rates::line`]'s spelling; a word that does not parse is skipped.
    #[must_use]
    pub fn parse(line: &str) -> Self {
        let rate = |word: &str| word.parse::<u64>().ok();
        let by_stage = line
            .split_whitespace()
            .filter_map(|word| {
                let (stage, pair) = word.rsplit_once('=')?;
                let (rho, u) = pair.split_once('/')?;
                Some((stage.to_owned(), (rate(rho), rate(u))))
            })
            .collect();
        Self { by_stage }
    }
}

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
    /// A whole-step stage's bases that held a record, a [`Base`] mask.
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

/// Every stage's counted fields under task `pid`, summed over shards, by
/// stage then field (CLOUD-3123): what `land corpus` reads. A value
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
