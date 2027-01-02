//! The reclaim census (CLOUD-451): was a LANDING in flight when this container
//! replaced the last one?
//!
//! Retired off `[tasks.reclaim-census]` and `[tasks."session:census"]` under
//! CLOUD-843. A SENSOR AND NOTHING ELSE: it denies, gates and occupies nothing.
//!
//! # Structural, not temporal (CLOUD-491)
//!
//! The last seconds of writes do not survive a measured replacement, so no clock
//! is in the predicate. One `h` when a landing opens (`land_census_window`), an `x`
//! only where it CHOSE to stop — where the landing returns, never where one lap
//! hands its lease back and laps — and the verdict is the kind of the last record
//! written UNDER THE
//! BOOT BEING JUDGED — per transition, never the store's newest line, which
//! re-answered one event forever.
//!
//! # Narrower than CLOUD-451, and said (CLOUD-696)
//!
//! It records only while a landing runs, so a boot that recorded nothing is
//! UNOBSERVED, never idle: idleness reported from a coverage gap is evidence
//! manufactured from silence.
//!
//! # The stores
//!
//! Two journal families under the per-worktree git directory, written through
//! [`crate::journal::append_line_healing`] and read through
//! [`crate::journal::fold_lines`], which drops a torn tail — the value a torn
//! tail would corrupt is exactly the kind this census classifies by. The write
//! drops a torn tail too, before appending, or the next record would be glued to
//! the fragment and the pair fold back as one whole line. The
//! once-per-boot mark sits beside the beats, outside the journal's shards.
//!
//! [`classify`], [`previous`] and [`tally`] are pure functions of the folded
//! lines; everything that touches a file or the clock is in the `run_*` arms.

// ONE SUITE FOR THESE ROWS: each row is judged under the `MUTANT-SUITE` above
// it (CLOUD-2193), and a Rust suite selects the runner rather than a target, so
// the rows whose case lives in `tests/it/reclaim_census.rs` or
// `tests/it/reclaim_report_once.rs` select it by libtest substring under this one.

use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::Result;

use crate::error::UsageError;
use crate::exit::ExitCode;

/// The journal family carrying the beats and the deliberate stops.
pub const BEATS: &str = "reclaim-beats";

/// The journal family carrying every boot this git directory has seen.
pub const BOOTS: &str = "reclaim-boots";

/// The once-per-boot mark, a file beside the beats' journal.
const MARK: &str = "reported";

/// The override for this container's boot time, authoritative when set.
pub const BOOT_TIME_ENV: &str = "BATTEN_BOOT_TIME";

/// Why the boot time could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BootUnreadable {
    /// The override is set and is not a run of ASCII digits (CLOUD-418): a
    /// malformed override is could-not-look, never a silent `/proc/stat` fallback.
    Malformed,
    /// No override, and no `btime` line this process can read.
    Unavailable,
}

/// The override's value as a boot time: digits only, and at least one.
#[must_use]
pub fn parse_override(value: &str) -> Option<String> {
    (!value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit())).then(|| value.to_owned())
}

/// The `btime` field of a `/proc/stat` document.
#[must_use]
pub fn parse_btime(stat: &str) -> Option<String> {
    stat.lines().find_map(btime_of)
}

/// The boot time one `/proc/stat` line holds, if it is the `btime` line.
fn btime_of(line: &str) -> Option<String> {
    let mut fields = line.split_whitespace();
    (fields.next() == Some("btime"))
        .then(|| fields.next())
        .flatten()
        .and_then(parse_override)
}

/// This container's boot time, as the decimal seconds the stores key on.
///
/// `BATTEN_BOOT_TIME` first, and when it is SET it is the answer or the refusal:
/// a suite that cannot vary the boot time cannot exercise a single row of the
/// verdict table, and a malformed one that fell through to `/proc/stat` would
/// hide the typo behind a real reading. Then `/proc/stat`'s `btime`. There is no
/// `uptime` fallback: its output is a local wall-clock string that needs a second
/// program to turn into seconds, and a platform without `/proc/stat` is
/// could-not-look rather than a guess.
///
/// # Errors
///
/// [`BootUnreadable`] as above.
pub fn boot_time(
    cache: &crate::run_cache::ParseCache,
) -> std::result::Result<String, BootUnreadable> {
    boot_time_in(cache, None)
}

/// [`boot_time`], or `scoped` where a caller names the boot it runs under
/// (an in-process case's [`crate::Entry::with_boot_time`]).
///
/// # Errors
///
/// As [`boot_time`].
pub fn boot_time_in(
    cache: &crate::run_cache::ParseCache,
    scoped: Option<&str>,
) -> std::result::Result<String, BootUnreadable> {
    if let Some(value) = scoped {
        return parse_override(value).ok_or(BootUnreadable::Malformed);
    }
    if let Some(value) = cache.env().var(BOOT_TIME_ENV).map(std::ffi::OsString::from) {
        let value = value.to_str().and_then(parse_override);
        return value.ok_or(BootUnreadable::Malformed);
    }
    // STREAMED (S1): `btime` is found line by line and the read stops there.
    crate::fsio::stream::lines("/proc/stat")
        .ok()
        .and_then(|mut lines| lines.find_map(|line| btime_of(&line.ok()?)))
        .ok_or(BootUnreadable::Unavailable)
}

/// What the last record under one boot says about that boot's end.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// Its last record is a beat: a landing was in flight when it went.
    Active(String),
    /// Its last record is a deliberate stop: nothing was in flight.
    Idle(String),
    /// It recorded nothing. Never idle (CLOUD-696).
    Unobserved,
}

/// Classify one boot from the last `h`/`x` record written UNDER it.
///
/// Over the whole store, because the newest line overall may belong to a
/// different container entirely — that was the defect. A record is
/// `<kind> <epoch> <boot> [reason]`; anything else is not a record.
#[must_use]
pub fn classify(beats: &[String], boot: &str) -> Verdict {
    let last = beats.iter().rev().find_map(|line| {
        let mut fields = line.split(' ');
        let kind = fields.next()?;
        let epoch = fields.next()?;
        let under = fields.next()?;
        (matches!(kind, "h" | "x") && under == boot).then_some((kind, epoch))
    });
    match last {
        Some(("h", epoch)) => Verdict::Active(epoch.to_owned()),
        Some((_, epoch)) => Verdict::Idle(epoch.to_owned()),
        None => Verdict::Unobserved,
    }
}

/// The boots a store records, in order: digit lines only.
fn boot_list(boots: &[String]) -> impl Iterator<Item = &str> {
    boots
        .iter()
        .map(String::as_str)
        .filter(|line| parse_override(line).is_some())
}

/// The boot this one replaced: the newest recorded boot that is not `this`.
#[must_use]
pub fn previous<'a>(boots: &'a [String], this: &str) -> Option<&'a str> {
    boot_list(boots).filter(|boot| *boot != this).last()
}

/// Every recorded replacement, by what it interrupted.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Tally {
    /// Consecutive boot pairs.
    pub transitions: usize,
    /// Of those, the ones whose outgoing boot's last record is a beat.
    pub active: usize,
    /// The ones whose outgoing boot stopped on purpose.
    pub idle: usize,
    /// The ones whose outgoing boot recorded nothing.
    pub unobserved: usize,
}

/// Classify every boundary in one pass, so counting cannot accumulate: the same
/// history read twice gives the same answer.
#[must_use]
pub fn tally(boots: &[String], beats: &[String]) -> Tally {
    let list: Vec<&str> = boot_list(boots).collect();
    let mut counted = Tally::default();
    for pair in list.windows(2) {
        counted.transitions += 1;
        match classify(beats, pair[0]) {
            Verdict::Active(_) => counted.active += 1,
            Verdict::Idle(_) => counted.idle += 1,
            Verdict::Unobserved => counted.unobserved += 1,
        }
    }
    counted
}

/// A family's journal directory under `git_dir`.
fn store(git_dir: &Path, family: &str) -> PathBuf {
    crate::record::journal_store(git_dir, family)
}

/// Every whole record of a family, or `None` when its store cannot be read.
fn fold(cache: &crate::run_cache::ParseCache, git_dir: &Path, family: &str) -> Option<Vec<String>> {
    match crate::journal::fold_lines(cache, &store(git_dir, family)) {
        crate::journal::Fold::Nothing => Some(Vec::new()),
        crate::journal::Fold::Records(records) => Some(records),
        crate::journal::Fold::Unreadable(_) => None,
    }
}

/// The one shard each family is written to.
///
/// ONE, and named rather than derived: the stores already hang off the
/// per-worktree git directory, so a worktree is the only writer either way — and
/// "the last boot recorded" is only a meaningful phrase over one append order.
/// Two shards would fold back sorted by shard name, not by time.
pub const SHARD: &str = "census";

/// Append one record to a family, durably, dropping a torn tail first.
///
/// Through [`crate::journal::append_line_healing`], because the fold's torn-tail
/// protection otherwise holds only until this append: a torn `x … land-stopped`
/// followed by the next container's `h …` would fold back as ONE whole `x` under
/// the old boot, reading an interrupted landing as idle and swallowing the new
/// record. Each family has one sequential writer — the landing's own notes, and
/// the session start's boot record — which is what that path requires.
fn append(
    cache: &crate::run_cache::ParseCache,
    git_dir: &Path,
    family: &str,
    line: &str,
) -> Result<()> {
    crate::journal::append_line_healing(cache, &store(git_dir, family), SHARD, line)
}

/// The per-worktree git directory, or `None` outside a repository.
fn git_dir(cache: &crate::run_cache::ParseCache) -> Option<PathBuf> {
    crate::git::store_git_dir(&cache.env(), cache.cwd()).ok()
}

/// `at`'s seconds since the epoch; `0` before it.
fn epoch_seconds(at: std::time::SystemTime) -> u64 {
    at.duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

/// `record census note <h|x> [reason]`.
///
/// **ALWAYS EXIT 0 once the invocation is well-formed**: it is called from inside
/// the lease's renewal loop, and a census that could abort a landing is worse than
/// the evidence it fails to collect. The reason is OMITTED rather than empty,
/// because a trailing space is a byte difference (rule 5).
///
/// # Errors
///
/// A [`UsageError`] when the kind is neither `h` nor `x`, or the reason is not
/// one word — a reason with a space would fold back as a record with extra
/// fields, and one with a newline as two records.
pub fn run_note(
    cache: &crate::run_cache::ParseCache,
    kind: &str,
    reason: Option<&str>,
) -> Result<ExitCode> {
    run_note_in(cache, None, kind, reason)
}

/// [`run_note`] under `boot` where a caller names it.
///
/// # Errors
///
/// As [`run_note`].
pub fn run_note_in(
    cache: &crate::run_cache::ParseCache,
    boot: Option<&str>,
    kind: &str,
    reason: Option<&str>,
) -> Result<ExitCode> {
    if !matches!(kind, "h" | "x") {
        return Err(UsageError::raise(format!(
            "record census note: the kind is h or x, not {kind:?}"
        )));
    }
    let reason = reason.filter(|reason| !reason.is_empty());
    if reason.is_some_and(|reason| reason.chars().any(char::is_whitespace)) {
        return Err(UsageError::raise(String::from(
            "record census note: the reason is one word",
        )));
    }
    let (Some(git_dir), Ok(boot)) = (git_dir(cache), boot_time_in(cache, boot)) else {
        return Ok(ExitCode::Success);
    };
    let epoch = epoch_seconds(cache.clock().wall());
    let line = match reason {
        Some(reason) => format!("{kind} {epoch} {boot} {reason}"),
        None => format!("{kind} {epoch} {boot}"),
    };
    let _ = append(cache, &git_dir, BEATS, &line);
    Ok(ExitCode::Success)
}

/// Record this boot unless the store's last boot already is it.
///
/// Idempotent by the LAST line rather than by membership: a boot time that
/// recurs after a different one is a genuine new boundary.
fn record_boot(cache: &crate::run_cache::ParseCache, git_dir: &Path, boot: &str) -> Option<()> {
    let boots = fold(cache, git_dir, BOOTS)?;
    if boots.last().map(String::as_str) != Some(boot) {
        append(cache, git_dir, BOOTS, boot).ok()?;
    }
    Some(())
}

/// `record census record-boot`.
///
/// # Errors
///
/// Never: could-not-look is exit 3 on stderr, and a store that cannot be
/// written is exit 0 for [`run_note`]'s reason.
pub fn run_record_boot(
    cache: &crate::run_cache::ParseCache,
    boot: Option<&str>,
    err: &mut dyn Write,
) -> Result<ExitCode> {
    let Ok(boot) = boot_time_in(cache, boot) else {
        writeln!(
            err,
            "batten: record census: cannot read this container's boot time — not recording it"
        )?;
        return Ok(ExitCode::Internal);
    };
    let Some(git_dir) = git_dir(cache) else {
        writeln!(
            err,
            "batten: record census: not a git repository — cannot record this boot"
        )?;
        return Ok(ExitCode::Internal);
    };
    let _ = record_boot(cache, &git_dir, &boot);
    Ok(ExitCode::Success)
}

/// The report for the boundary this container sits on.
enum Reading {
    /// The verdict, the boot it judged, and this boot.
    Judged(Verdict, String, String),
    /// Nothing to judge, with the reason.
    CannotLook(String),
}

fn read_boundary(cache: &crate::run_cache::ParseCache, boot: Option<&str>) -> Reading {
    let Ok(boot) = boot_time_in(cache, boot) else {
        return Reading::CannotLook(String::from(
            "cannot read this container's boot time — cannot say what the last replacement \
             interrupted",
        ));
    };
    let Some(git_dir) = git_dir(cache) else {
        return Reading::CannotLook(String::from(
            "not a git repository — cannot say what the last replacement interrupted",
        ));
    };
    let (Some(boots), Some(beats)) = (fold(cache, &git_dir, BOOTS), fold(cache, &git_dir, BEATS))
    else {
        return Reading::CannotLook(String::from("the census store cannot be read"));
    };
    let Some(prev) = previous(&boots, &boot) else {
        return Reading::CannotLook(format!(
            "no boot predates {boot} — this container's disk carries no evidence either way"
        ));
    };
    Reading::Judged(classify(&beats, prev), prev.to_owned(), boot)
}

/// The line the positive reading prints.
fn in_flight(epoch: &str, prev: &str, boot: &str) -> String {
    format!(
        "record census: A LANDING WAS IN FLIGHT when this container replaced the last one \
         (last beat {epoch} under boot {prev}, now {boot})"
    )
}

/// `record census report [--once]`.
///
/// Without `--once` the reading is FOLDED onto §7 through [`ExitCode::combine`],
/// never copied from the predecessor (CLOUD-843, rule 5: the shell's table
/// inverts `1`/`2`). A landing in flight is the one finding, `2` on stdout. A
/// deliberate stop is nothing to report, `0` on stdout. A boot that recorded
/// nothing is a blind spot, and so is every could-not-look — no boot time, no
/// repository, an unreadable store, no prior boot — `3` on stderr, the code
/// `record-boot` and `tally` give the same causes. The shell answered `0`, `1`
/// and `2` for these, and `1` is §7's usage code, which no reading of a past
/// container can be.
///
/// `--once` is the session-start form (CLOUD-1301), and it absorbs what
/// `[tasks."session:census"]` did around the report. It RECORDS this boot, which
/// is what gives the next container a boundary to judge; the order against the
/// read is immaterial, because [`previous`] excludes this boot whether or not it
/// is recorded yet (`recording_this_boot_does_not_move_the_boot_it_replaced`).
/// The shell's "record before read" guarded a comparison this reading no longer
/// makes, and is not claimed. Only the positive reading speaks, and only once per BOOT:
/// the previous boot is immutable history, so after the first read the verdict is
/// noise. The mark is keyed to the boot, which is what makes it self-clearing on
/// a new container. It prints BEFORE the mark is written, so a mark that cannot be
/// written still reports — suppression is what must fail closed, never the
/// report. Always exit `0`: a verdict about a past container is not a failure of
/// this session.
///
/// # Errors
///
/// When stdout or stderr cannot be written.
pub fn run_report(
    cache: &crate::run_cache::ParseCache,
    boot: Option<&str>,
    once: bool,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<ExitCode> {
    if once {
        return run_report_once(cache, boot, out);
    }
    match read_boundary(cache, boot) {
        Reading::Judged(Verdict::Active(epoch), prev, boot) => {
            writeln!(out, "{}", in_flight(&epoch, &prev, &boot))?;
            Ok(ExitCode::combine(1, 0))
        }
        Reading::Judged(Verdict::Idle(epoch), prev, _) => {
            writeln!(
                out,
                "record census: the last landing stopped on purpose at {epoch} — no landing was \
                 in flight when boot {prev} was replaced"
            )?;
            Ok(ExitCode::combine(0, 0))
        }
        Reading::Judged(Verdict::Unobserved, prev, _) => {
            writeln!(
                err,
                "batten: record census: boot {prev} recorded nothing — UNOBSERVED, not idle; \
                 this sensor only sees landings and none ran there"
            )?;
            Ok(ExitCode::combine(0, 1))
        }
        Reading::CannotLook(why) => {
            writeln!(err, "batten: record census: {why}")?;
            Ok(ExitCode::combine(0, 1))
        }
    }
}

/// Whether the once-per-boot mark says `boot`'s verdict was already read. An
/// absent or unreadable mark says nothing, so the report speaks.
fn marked_for(cache: &crate::run_cache::ParseCache, mark: &Path, boot: &str) -> bool {
    let seen = cache.files().source_text(mark).unwrap_or_default();
    seen.trim_end() == boot
}

fn run_report_once(
    cache: &crate::run_cache::ParseCache,
    boot: Option<&str>,
    out: &mut dyn Write,
) -> Result<ExitCode> {
    if let (Ok(boot), Some(git_dir)) = (boot_time_in(cache, boot), git_dir(cache)) {
        let _ = record_boot(cache, &git_dir, &boot);
    }
    let Reading::Judged(Verdict::Active(epoch), prev, boot) = read_boundary(cache, boot) else {
        return Ok(ExitCode::Success);
    };
    let mark = git_dir(cache).map(|git_dir| store(&git_dir, BEATS).join(MARK));
    if let Some(mark) = &mark
        && marked_for(cache, mark, &boot)
    {
        return Ok(ExitCode::Success);
    }
    writeln!(out, "{}", in_flight(&epoch, &prev, &boot))?;
    let files = cache.files();
    if let Some(mark) = mark
        && let Some(dir) = mark.parent()
        && files.create_dir_all(dir).is_ok()
    {
        let _ = files.replace(&mark, format!("{boot}\n").as_bytes());
    }
    Ok(ExitCode::Success)
}

/// `record census tally`.
///
/// **A disk that records no replacement is a count of zero, and zero is an
/// answer** (exit 0): the predecessor exited 2 there, which under §7 is a
/// verdict about the repository, and a tally renders none. Could-not-look — no
/// git directory, a store that cannot be read — is exit 3.
///
/// # Errors
///
/// When stdout or stderr cannot be written.
pub fn run_tally(
    cache: &crate::run_cache::ParseCache,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<ExitCode> {
    let Some(git_dir) = git_dir(cache) else {
        writeln!(
            err,
            "batten: record census: not a git repository — nothing to tally"
        )?;
        return Ok(ExitCode::Internal);
    };
    let (Some(boots), Some(beats)) = (fold(cache, &git_dir, BOOTS), fold(cache, &git_dir, BEATS))
    else {
        writeln!(
            err,
            "batten: record census: the census store cannot be read"
        )?;
        return Ok(ExitCode::Internal);
    };
    let counted = tally(&boots, &beats);
    writeln!(
        out,
        "record census: {} replacement(s) recorded — {} with a landing in flight, {} idle of \
         landings, {} unobserved",
        counted.transitions, counted.active, counted.idle, counted.unobserved
    )?;
    Ok(ExitCode::Success)
}

/// Dispatch `record census`.
///
/// # Errors
///
/// As the chosen arm.
pub fn run(
    cache: &crate::run_cache::ParseCache,
    command: crate::cli::RecordCensusCommand,
    boot: Option<&str>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<ExitCode> {
    match command {
        crate::cli::RecordCensusCommand::Note { kind, reason } => {
            run_note_in(cache, boot, &kind, reason.as_deref())
        }
        crate::cli::RecordCensusCommand::RecordBoot => run_record_boot(cache, boot, err),
        crate::cli::RecordCensusCommand::Report { once } => run_report(cache, boot, once, out, err),
        crate::cli::RecordCensusCommand::Tally => run_tally(cache, out, err),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    #[cfg(test)]
    fn lines(text: &[&str]) -> Vec<String> {
        text.iter().map(|line| (*line).to_owned()).collect()
    }

    /// THE REPORT'S GIT DIRECTORY IS FOUND UNDER THE RUN'S CEILING (26 Dec,
    /// ring CL2, CLOUD-2904): the store the reclaim report keeps its beats in
    /// is the one the run's own environment finds from the case's directory.
    ///
    /// Fails by: `git_dir` handing git the process slot instead of the
    /// environment it is handed — the fenced run then finds the checkout
    /// above its ceiling and files its beats there.
    #[test]
    fn the_reports_git_directory_is_found_under_the_runs_ceiling() {
        let open = batten_ambient::host::HostEnv::default().sealed();
        let run = |env: batten_ambient::host::HostEnv| {
            crate::run_cache::ParseCache::off().with_host_env(env)
        };
        assert!(
            git_dir(&run(open.clone())).is_some(),
            "the premise: the case runs inside this repository's checkout"
        );
        assert_eq!(
            git_dir(&run(open.clone()).with_cwd(Path::new("/")).unwrap()),
            None,
            "a run standing outside every repository has none"
        );
        let here = std::fs::canonicalize(".").unwrap();
        let fenced = open.set(
            "GIT_CEILING_DIRECTORIES",
            here.parent().unwrap().display().to_string(),
        );
        assert_eq!(
            git_dir(&run(fenced)),
            None,
            "the run's own ceiling fences the repository"
        );
    }

    #[test]
    fn a_beat_under_the_judged_boot_is_active() {
        assert_eq!(
            classify(&lines(&["h 1400 1500"]), "1500"),
            Verdict::Active(String::from("1400"))
        );
    }

    #[test]
    fn a_stop_after_the_beats_is_idle() {
        assert_eq!(
            classify(&lines(&["h 1300 1500", "x 1400 1500 land-stopped"]), "1500"),
            Verdict::Idle(String::from("1400"))
        );
    }

    #[test]
    fn absence_is_unobserved_never_idle() {
        assert_eq!(classify(&[], "1500"), Verdict::Unobserved);
        assert_eq!(
            classify(&lines(&["h 2100 2000"]), "1500"),
            Verdict::Unobserved,
            "records under ANOTHER boot do not answer for this one"
        );
    }

    #[test]
    fn the_newest_line_overall_does_not_answer_for_an_older_boot() {
        // The defect: the store's newest line is real, and belongs elsewhere.
        assert_eq!(
            classify(&lines(&["h 900 1000", "x 1600 2000 land-stopped"]), "1000"),
            Verdict::Active(String::from("900"))
        );
    }

    #[test]
    fn previous_is_the_newest_boot_that_is_not_this_one() {
        let boots = lines(&["1000", "1500", "2000"]);
        assert_eq!(previous(&boots, "2000"), Some("1500"));
        assert_eq!(previous(&lines(&["2000"]), "2000"), None);
        assert_eq!(previous(&lines(&["1000", "junk"]), "2000"), Some("1000"));
    }

    /// Why `report --once` claims no record-before-read ORDER: recording this
    /// boot first or last judges the same predecessor, because `previous`
    /// excludes it either way. What recording buys is the NEXT boundary.
    #[test]
    fn recording_this_boot_does_not_move_the_boot_it_replaced() {
        assert_eq!(
            previous(&lines(&["500"]), "9000"),
            previous(&lines(&["500", "9000"]), "9000")
        );
        assert_eq!(previous(&lines(&["500", "9000"]), "9000"), Some("500"));
    }

    #[test]
    fn tally_classifies_every_boundary() {
        let counted = tally(&lines(&["1000", "1500", "2000"]), &lines(&["h 900 1000"]));
        assert_eq!(
            counted,
            Tally {
                transitions: 2,
                active: 1,
                idle: 0,
                unobserved: 1
            }
        );
        assert_eq!(tally(&lines(&["2000"]), &[]).transitions, 0);
    }

    #[test]
    fn the_boot_override_takes_digits_only() {
        assert_eq!(parse_override("2000"), Some(String::from("2000")));
        assert_eq!(parse_override(""), None);
        assert_eq!(parse_override("nonsense"), None);
        assert_eq!(parse_override("20 00"), None);
    }

    #[test]
    fn btime_is_read_from_its_own_line() {
        assert_eq!(
            parse_btime("cpu 1 2 3\nbtime 1700000000\nprocesses 9\n"),
            Some(String::from("1700000000"))
        );
        assert_eq!(parse_btime("cpu 1 2 3\n"), None);
        assert_eq!(parse_btime("btime x\n"), None);
    }

    #[test]
    fn tally_counts_each_kind_of_boundary_once() {
        let counted = tally(
            &lines(&["1000", "1500", "2000", "2500"]),
            &lines(&["h 900 1000", "x 1400 1500 land-stopped"]),
        );
        assert_eq!(
            counted,
            Tally {
                transitions: 3,
                active: 1,
                idle: 1,
                unobserved: 1
            }
        );
    }

    /// The boot-time override is the RUN'S (CLOUD-2904 AU30): one stated on the
    /// run alone is the boot its stores key on.
    /// Fails by: the override read from the process's environment.
    #[test]
    fn a_boot_time_stated_on_the_run_is_its_boot() {
        let cache = crate::run_cache::ParseCache::off()
            .with_host_env(batten_ambient::host::HostEnv::default().set(BOOT_TIME_ENV, "4242"));
        assert_eq!(boot_time(&cache).ok().as_deref(), Some("4242"));
    }

    /// Fails by: this host's boot time read as nothing, or as anything but
    /// the digits the stores key on — whichever source answers here.
    #[test]
    fn this_hosts_boot_time_is_digits() {
        // Off Linux there is no `/proc/stat`, and the honest answer is
        // could-not-look rather than a guess.
        let boot = boot_time(&crate::run_cache::ParseCache::off());
        if cfg!(target_os = "linux") {
            let boot = boot.expect("a linux host reads its boot time");
            assert!(
                !boot.is_empty() && boot.bytes().all(|byte| byte.is_ascii_digit()),
                "{boot}"
            );
        } else {
            assert!(boot.is_err(), "{boot:?}");
        }
    }

    /// Fails by: a boot not appended where the fold reads it, or appended again
    /// when it is already the last one recorded.
    #[test]
    fn a_boot_is_recorded_once_until_another_follows_it() {
        let cache = held_cache();
        let git_dir = PathBuf::from("/batten-reclaim-case/git");
        cache.files().create_dir_all(&git_dir).unwrap();
        assert_eq!(fold(&cache, &git_dir, BOOTS), Some(Vec::new()));
        assert_eq!(record_boot(&cache, &git_dir, "100"), Some(()));
        assert_eq!(record_boot(&cache, &git_dir, "100"), Some(()));
        assert_eq!(fold(&cache, &git_dir, BOOTS), Some(lines(&["100"])));
        record_boot(&cache, &git_dir, "200").unwrap();
        assert_eq!(fold(&cache, &git_dir, BOOTS), Some(lines(&["100", "200"])));
        assert!(store(&git_dir, BOOTS).starts_with(&git_dir));
    }

    #[test]
    fn the_clock_and_the_checkout_are_read() {
        assert!(
            epoch_seconds(batten_ambient::clock::Clock::host().wall()) > 1_700_000_000,
            "the clock answers"
        );
        assert!(
            git_dir(&crate::run_cache::ParseCache::off()).is_some_and(|dir| dir.is_dir()),
            "a test runs in a checkout"
        );
    }

    /// Fails by: a kind other than `h`/`x`, or a reason of two words, written
    /// rather than refused. Each refusal returns before anything is written.
    #[test]
    fn a_malformed_note_is_refused_before_it_is_written() {
        assert!(run_note(&crate::run_cache::ParseCache::off(), "q", None).is_err());
        assert!(run_note(&crate::run_cache::ParseCache::off(), "h", Some("two words")).is_err());
    }

    #[test]
    fn the_in_flight_line_names_the_beat_and_both_boots() {
        assert_eq!(
            in_flight("1400", "1500", "2000"),
            "record census: A LANDING WAS IN FLIGHT when this container replaced the last one \
             (last beat 1400 under boot 1500, now 2000)"
        );
    }

    #[test]
    fn a_mark_answers_only_for_the_boot_it_names() {
        let cache = held_cache();
        let mark = Path::new("/batten-reclaim-case/mark");
        assert!(
            !marked_for(&cache, mark, "2000"),
            "an absent mark says nothing"
        );
        cache
            .files()
            .create_dir_all(Path::new("/batten-reclaim-case"))
            .unwrap();
        cache.files().replace(mark, b"2000\n").unwrap();
        assert!(marked_for(&cache, mark, "2000"));
        assert!(!marked_for(&cache, mark, "2500"));
    }

    /// The case's parse cache, over a fresh in-memory filesystem (AU31).
    fn held_cache() -> crate::run_cache::ParseCache {
        crate::run_cache::ParseCache::off()
            .with_files(std::sync::Arc::new(crate::fsio::memory::Memory::new()))
    }
}
