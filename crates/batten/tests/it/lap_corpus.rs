//! `land corpus` (CLOUD-3123): per-stage lap metrics held to a committed
//! ratchet; a lap worse than one checked against the real conformance cases.

use crate::common;
use batten::lap_corpus::{self as corpus, Base, Class, Metric, Rates, Side, Verdict};
use batten::lap_counts::{self, Field};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Output;

/// The pid a fixture's probes are written under.
const PID: &str = "424242";

/// One stage's probes, as a lap's steps record them.
fn probes(values: &[&str]) -> BTreeMap<String, corpus::Probes> {
    lap_counts::probes(values.iter().copied())
}

/// A scratch repository whose lap store holds `values` under [`PID`].
fn lap_repo(name: &str, values: &[(&str, Field, u64)]) -> PathBuf {
    let dir = common::scratch_repo(name);
    let git_dir = batten::git::found_store_git_dir(&dir).expect("the fixture's store");
    for (step, field, n) in values {
        lap_counts::write(&git_dir, PID, step, "-", *field, *n);
    }
    dir
}

/// `batten land corpus <args>` in `dir`, as a lap's step: its pid and scenario.
fn corpus_in(dir: &Path, scenario: Option<&str>, args: &[&str]) -> Output {
    let mut command = common::batten();
    command
        .args(["land", "corpus"])
        .args(args)
        .env("BATTEN_TASK_PID", PID)
        .current_dir(dir);
    if let Some(scenario) = scenario {
        command.env(corpus::SCENARIO_ENV, scenario);
    }
    command.streamed_output().expect("run land corpus")
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// A ratchet file for `stage` in `dir`.
fn ratchet(dir: &Path, stage: &str, text: &str) {
    let path = corpus::ratchet_path(dir, stage);
    std::fs::create_dir_all(path.parent().expect("bench/lap")).expect("mkdir");
    std::fs::write(path, text).expect("write the ratchet");
}

/// A side with `steps` steps and the counters in `pairs`.
fn side(steps: u64, pairs: &[(&str, u64)]) -> Side {
    Side {
        steps,
        counters: pairs
            .iter()
            .map(|(name, n)| ((*name).to_owned(), *n))
            .collect(),
    }
}

/// Fails by: M1 read off anything but seen ÷ cases, M2 off anything but
/// dropped ÷ seen, or M7 off anything but changed ÷ tracked lines.
#[test]
fn m1_m2_and_m7_are_computed_from_the_census_and_the_diff() {
    let lap = probes(&[
        "test:cargo 0/2 receipts 6",
        "test:cargo 1/2 receipts 4",
        "test:cargo 0/2 seen 8",
        "test:cargo 0/2 dropped 2",
    ]);
    let seen = corpus::metrics(
        "test:cargo",
        &lap["test:cargo"],
        &Rates::default(),
        Some((3, 100)),
    );
    assert_eq!(seen.get(&Metric::M1), Some(&800), "8 seen of 10 cases");
    assert_eq!(seen.get(&Metric::M2), Some(&250), "2 dropped of 8 seen");
    assert_eq!(seen.get(&Metric::M7), Some(&30), "3 lines of 100");
    assert_eq!(corpus::changed_lines(Some("a\nb\n"), Some("a\nc\n")), 2);
    assert_eq!(corpus::changed_lines(None, Some("a\n")), 1);
    assert_eq!(corpus::parse_change("3/100"), Some((3, 100)));
    // M7 IS CONTEXT: never held, so never a trigger.
    assert!(corpus::parse_ratchet("m7 5\n").is_empty());
}

/// Fails by: a replay of the step's own pass or red counted as a hold, or a
/// selection hold not counted, so M3 reads wrong.
#[test]
fn a_selection_hold_counts_held_and_a_marker_replay_does_not() {
    use batten::mutate::resume::{Replay, replay_source};
    assert_eq!(replay_source(true, false, true), Some(Replay::Marker));
    assert_eq!(replay_source(false, true, true), Some(Replay::Marker));
    assert_eq!(replay_source(false, false, true), Some(Replay::Hold));
    assert_eq!(replay_source(false, false, false), None);
    let lap = probes(&["t - held 4", "t - held_starts 1"]);
    let seen = corpus::metrics("t", &lap["t"], &Rates::default(), None);
    assert_eq!(seen.get(&Metric::M3), Some(&250), "1 start per 4 holds");
}

/// Fails by: M6 read from a report whose replayed times were already
/// rewritten to their sealed ones, which reads M6h as 1 every lap.
#[test]
fn m6_reads_nextest_times_before_they_are_rewritten() {
    use batten::mutate::resume::{bare_times, expect_name};
    let xml = concat!(
        "<testsuites><testsuite name=\"b\">",
        "<testcase name=\"held\" classname=\"b\" time=\"0.003\"/>",
        "<testcase name=\"ran\" classname=\"b\" time=\"0.200\"/>",
        "<testcase name=\"other\" classname=\"b\" time=\"9.000\"/>",
        "</testsuite></testsuites>"
    );
    let replayed: BTreeMap<String, u64> = [(expect_name("held", "b"), 1_500_000)].into();
    let ran: BTreeMap<String, u64> = [(expect_name("ran", "b"), 100_000)].into();
    let (run_next, run_wrap, held_next, held_seal) = bare_times(xml, &replayed, &ran);
    assert_eq!((run_next, run_wrap), (200_000, 100_000));
    assert_eq!((held_next, held_seal), (3_000, 1_500_000));
    let values = [
        format!("t - run_next {run_next}"),
        format!("t - run_wrap {run_wrap}"),
        format!("t - held_next {held_next}"),
        format!("t - held_seal {held_seal}"),
    ];
    let lap = lap_counts::probes(values.iter().map(String::as_str));
    let seen = corpus::metrics("t", &lap["t"], &Rates::default(), None);
    assert_eq!(seen.get(&Metric::M6r), Some(&2000));
    assert_eq!(
        seen.get(&Metric::M6h),
        Some(&2),
        "far below 1: read before rewrite"
    );
    // THE REWRITTEN REPORT reads the sealed time, and M6h would read 1.
    let rewritten = xml.replace("time=\"0.003\"", "time=\"1.500000\"");
    assert_eq!(bare_times(&rewritten, &replayed, &ran).2, 1_500_000);
}

/// Fails by: a whole-step stage's bases not recorded, shards' masks summed
/// rather than joined, or availability read from reuse alone.
#[test]
fn a_whole_step_stage_records_which_bases_held_a_record() {
    let mask = Base::mask(&[Base::Branch, Base::MergeBase]);
    assert_eq!(mask, 10);
    let values = [
        "fmt 0/2 bases 2".to_owned(),
        format!("fmt 1/2 bases {mask}"),
        "fmt - base_answer 2".to_owned(),
        "clippy - bases 0".to_owned(),
    ];
    let lap = lap_counts::probes(values.iter().map(String::as_str));
    assert_eq!(lap["fmt"]["bases"], 10, "joined, never summed");
    assert_eq!(lap["fmt"]["base_answer"], Base::Branch as u64);
    let rates = Rates::default();
    assert_eq!(
        corpus::metrics("fmt", &lap["fmt"], &rates, None).get(&Metric::M1),
        Some(&1000)
    );
    assert_eq!(
        corpus::metrics("clippy", &lap["clippy"], &rates, None).get(&Metric::M1),
        Some(&0),
        "no base held: nothing was available"
    );
}

/// Fails by: a first write that clamps to the target instead of starting
/// where the lap is.
#[test]
fn the_first_write_commits_the_observed_value_even_past_the_target() {
    let dir = lap_repo(
        "corpus-first-write",
        &[
            ("test:cargo", Field::Receipts, 10),
            ("test:cargo", Field::Seen, 8),
            ("test:cargo", Field::Dropped, 2),
        ],
    );
    let out = corpus_in(&dir, None, &["--write"]);
    assert!(out.status.success(), "{}", stdout(&out));
    assert_eq!(stdout(&out), "lap corpus wrote 1 stage(s)\n");
    let written =
        std::fs::read_to_string(corpus::ratchet_path(&dir, "test:cargo")).expect("the ratchet");
    assert_eq!(written, "m1 800\nm2 250\n", "past M1's and M2's targets");
}

/// Fails by: a write that keeps a beaten value, loosens a held one, or
/// tightens past the target.
#[test]
fn write_tightens_a_beaten_value_and_never_loosens_one() {
    let held: corpus::Ratchet = [(Metric::M2, 250), (Metric::M1, 900), (Metric::M6r, 1200)].into();
    let better = corpus::tightened(
        Some(&held),
        &[(Metric::M2, 100), (Metric::M1, 1000), (Metric::M6r, 800)].into(),
    );
    assert_eq!(better[&Metric::M2], 100, "beaten: tightened");
    assert_eq!(better[&Metric::M1], 1000);
    assert_eq!(better[&Metric::M6r], 1000, "stops at the target");
    let worse = corpus::tightened(Some(&held), &[(Metric::M2, 400), (Metric::M1, 700)].into());
    assert_eq!(worse[&Metric::M2], 250, "never loosened");
    assert_eq!(worse[&Metric::M1], 900, "never loosened");
}

/// Fails by: a loosened or dropped ratchet passing without a change to the
/// cases file, or one that does change it refused.
#[test]
fn a_loosened_or_dropped_ratchet_without_a_cases_change_exits_2() {
    let dir = lap_repo("corpus-loosen", &[]);
    common::write(&dir, "cases.toml", "");
    ratchet(&dir, "test:cargo", "m2 100\n");
    ratchet(&dir, "fmt", "m1 1000\n");
    common::git_in(&dir, &["add", "-A"]);
    common::git_in(&dir, &["commit", "-qm", "ratchets"]);
    let base = common::git_in(&dir, &["rev-parse", "HEAD"])
        .trim()
        .to_owned();
    let against = ["--against", base.as_str(), "--cases", "cases.toml"];
    ratchet(&dir, "test:cargo", "m2 200\n");
    common::git_in(&dir, &["commit", "-qam", "loosen"]);
    let loosened = corpus_in(&dir, None, &against);
    assert_eq!(loosened.status.code(), Some(2), "{}", stdout(&loosened));
    assert_eq!(stdout(&loosened), "lap corpus loosened test-cargo m2\n");
    ratchet(&dir, "test:cargo", "m2 100\n");
    common::git_in(&dir, &["rm", "-q", "bench/lap/fmt"]);
    common::git_in(&dir, &["commit", "-qam", "drop"]);
    let dropped = corpus_in(&dir, None, &against);
    assert_eq!(dropped.status.code(), Some(2), "{}", stdout(&dropped));
    common::write(&dir, "cases.toml", "# a case corrected\n");
    common::git_in(&dir, &["commit", "-qam", "cases"]);
    let admitted = corpus_in(&dir, None, &against);
    assert_eq!(admitted.status.code(), Some(0), "{}", stdout(&admitted));
}

/// Fails by: a lap at every ratchet starting the runner, or saying anything
/// but `lap corpus clear`.
#[test]
fn a_lap_at_every_ratchet_is_clear_and_starts_no_process() {
    let dir = lap_repo(
        "corpus-clear",
        &[
            ("test:cargo", Field::Receipts, 10),
            ("test:cargo", Field::Seen, 10),
            ("test:cargo", Field::Dropped, 0),
        ],
    );
    ratchet(&dir, "test:cargo", "m1 1000\nm2 0\n");
    // A RUNNER THAT CANNOT START: started, the step would answer unread.
    let out = corpus_in(&dir, None, &["--", "no-such-runner-cloud-3123"]);
    assert_eq!(out.status.code(), Some(0), "{}", stdout(&out));
    assert_eq!(stdout(&out), "lap corpus clear\n");
}

/// Fails by: a regressed metric not triggering the step, or a trigger that
/// does not name the metric, its ratchet and this lap's value.
#[test]
fn a_metric_worse_than_its_ratchet_runs_the_step() {
    let dir = lap_repo(
        "corpus-trigger",
        &[
            ("test:cargo", Field::Receipts, 10),
            ("test:cargo", Field::Seen, 10),
            ("test:cargo", Field::Dropped, 5),
        ],
    );
    ratchet(&dir, "test:cargo", "m2 0\n");
    common::write(
        &dir,
        "cases.toml",
        "[[case]]\nid = \"X\"\nreal = true\nscenario = \"c\"\n",
    );
    let out = corpus_in(&dir, Some("b"), &["--cases", "cases.toml"]);
    assert_eq!(
        stdout(&out),
        "lap corpus regressed test:cargo m2 0 500\nlap corpus uncovered b killed=false\n"
    );
}

/// Fails by: rates that do not survive their published spelling, or a lap
/// that does not print the scenario it classified.
#[test]
fn the_lap_publishes_its_scenario_and_rates() {
    let best = lap_counts::Best::of([
        "ledger fmt receipts=1 reused=1 run=0 secs=2 target=unset",
        "ledger t receipts=10 reused=0 run=10 secs=20 target=unset",
    ]);
    let rates = best.rates();
    assert_eq!(rates.line(), "fmt=2000000/- t=2000000/2000000");
    assert_eq!(Rates::parse(&rates.line()), rates);
    let lap = probes(&["t - reused 5", "t - cases 5", "t - millis 40000"]);
    let seen = corpus::metrics("t", &lap["t"], &rates, None);
    assert_eq!(seen.get(&Metric::M4), Some(&1000));
    assert_eq!(seen.get(&Metric::M5), Some(&2000), "40 s over 20 s priced");
    // THE LAP SAYS ITS SCENARIO, which conformance checks typed cases against.
    let source = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/lib.rs"))
        .expect("lib.rs");
    assert!(source.contains("\"land: scenario {}\""));
}

/// Fails by: a run started over one that never settled read as fresh, or a
/// settled one read as killed.
#[test]
fn a_stage_resuming_an_unfinished_run_is_killed() {
    use batten::mutate::resume::killed_before;
    let state = common::scratch_repo("corpus-killed");
    assert!(!killed_before(&state), "no run: nothing was killed");
    std::fs::write(state.join("run"), "tree").expect("start a run");
    assert!(killed_before(&state), "started and never settled");
    std::fs::write(state.join("finished"), "").expect("settle it");
    assert!(!killed_before(&state), "settled");
    let lap = probes(&["t - killed 1"]);
    let dir = lap_repo(
        "corpus-killed-lap",
        &[
            ("t", Field::Killed, 1),
            ("t", Field::Held, 1),
            ("t", Field::HeldStarts, 1),
        ],
    );
    ratchet(&dir, "t", "m3 0\n");
    common::write(
        &dir,
        "cases.toml",
        "[[case]]\nid = \"K\"\nreal = true\nscenario = \"b\"\nkilled = true\n",
    );
    assert_eq!(lap["t"]["killed"], 1);
    let out = corpus_in(&dir, Some("b"), &["--cases", "cases.toml"]);
    assert!(
        stdout(&out).ends_with("lap corpus unread runner\n"),
        "the killed case matched, and no runner was named: {}",
        stdout(&out)
    );
}

/// A runner script that writes `line` for every id it is handed and its
/// argv to `args`.
fn runner(dir: &Path, line: &str) -> String {
    let script = dir.join("runner.sh");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\necho \"$@\" > args\nfor id in \"$@\"; do echo \"case $id {line}\" >> \"$BATTEN_CORPUS_OUT\"; done\n"
        ),
    )
    .expect("write the runner");
    script.display().to_string()
}

/// Fails by: the runner handed a case of another scenario or killed flag, a
/// case not marked real, or anything but the case ids.
#[test]
fn a_triggered_lap_passes_only_the_matched_case_ids_to_the_runner() {
    // THE RUNNER IS A `sh` SCRIPT, and Windows has no `sh`.
    if cfg!(windows) {
        return;
    }
    let dir = lap_repo(
        "corpus-ids",
        &[("t", Field::Held, 1), ("t", Field::HeldStarts, 1)],
    );
    ratchet(&dir, "t", "m3 0\n");
    common::write(
        &dir,
        "cases.toml",
        concat!(
            "[[case]]\nid = \"A\"\nreal = true\nscenario = \"b\"\n",
            "[[case]]\nid = \"B\"\nreal = true\nscenario = \"b\"\n",
            "[[case]]\nid = \"C\"\nreal = true\nscenario = \"c\"\n",
            "[[case]]\nid = \"D\"\nreal = true\nscenario = \"b\"\nkilled = true\n",
            "[[case]]\nid = \"E\"\nscenario = \"b\"\n",
        ),
    );
    let script = runner(&dir, "steps=1 keys=0 diffs=0 records=0 pushed=0 minted=0");
    let out = corpus_in(
        &dir,
        Some("b"),
        &["--cases", "cases.toml", "--", "sh", &script],
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("args")).expect("the runner ran"),
        "A B\n"
    );
    assert!(
        stdout(&out).ends_with("lap corpus agrees b killed=false A\n"),
        "{}",
        stdout(&out)
    );
    assert_eq!(out.status.code(), Some(0));
}

/// Fails by: the lap's side summed differently from its closing counters, so
/// a fixture lap's two sides could disagree.
#[test]
fn on_a_fixture_lap_the_ledger_sum_equals_the_step_counters() {
    let values = [
        "a 0/2 keys 1",
        "a 1/2 keys 2",
        "a - diffs 1",
        "b - records 3",
        "b - pushed 2",
        "b - minted 1",
    ];
    let side = Side::of_lap(&probes(&values));
    let counts = lap_counts::Counts::sum(values).expect("sums");
    assert_eq!(side.steps, 2);
    assert_eq!(side.counters["keys"], counts.keys);
    assert_eq!(side.counters["diffs"], counts.diffs);
    assert_eq!(side.counters["records"], counts.records);
    assert_eq!(side.counters["pushed"], counts.pushed);
    assert_eq!(side.counters["minted"], 1);
}

/// Fails by: a verdict that reads seconds, so two laps with the same counts
/// and different times answer differently.
#[test]
fn the_verdict_is_the_same_whatever_the_seconds() {
    let fast = Side::of_lap(&probes(&["a - keys 1", "a - millis 10", "a - run_next 5"]));
    let slow = Side::of_lap(&probes(&[
        "a - keys 1",
        "a - millis 90000",
        "a - run_next 900000",
    ]));
    assert_eq!(fast, slow);
    let fixtures = [("F".to_owned(), side(1, &[("keys", 3)]))];
    assert_eq!(
        corpus::verdict(&fast, &fixtures),
        corpus::verdict(&slow, &fixtures)
    );
}

/// Fails by: values compared rather than classes, or one matching fixture
/// among others not enough.
#[test]
fn a_lap_one_matching_fixture_predicts_agrees() {
    let lap = side(12, &[("keys", 12), ("diffs", 3)]);
    let fixtures = [
        ("F1".to_owned(), side(2, &[("keys", 0)])),
        ("F2".to_owned(), side(2, &[("keys", 2), ("diffs", 1)])),
    ];
    assert_eq!(Class::of(12, 12), Class::All);
    assert_eq!(Class::of(3, 12), Class::Some);
    let verdict = corpus::verdict(&lap, &fixtures);
    assert_eq!(verdict, Verdict::Agrees("F2".to_owned()));
    assert_eq!(verdict.exit() as i32, 0);
}

/// Fails by: a lap no real case covers passing, or answering anything but 1.
#[test]
fn a_lap_no_real_case_covers_is_uncovered_and_exits_1() {
    let cases = "[[case]]\nid = \"A\"\nreal = true\nscenario = \"b\"\n[[case]]\nid = \"B\"\nscenario = \"c\"\n";
    assert_eq!(
        corpus::matching_cases(cases, "c", false).expect("toml"),
        Vec::<String>::new()
    );
    assert_eq!(
        corpus::matching_cases(cases, "b", true).expect("toml"),
        Vec::<String>::new()
    );
    let verdict = corpus::verdict(&side(1, &[]), &[]);
    assert_eq!(verdict, Verdict::Uncovered);
    assert_eq!(verdict.exit() as i32, 1);
    assert_eq!(
        verdict.line("c", false),
        "lap corpus uncovered c killed=false"
    );
}

/// Fails by: a lap every matching fixture contradicts agreeing, or answering
/// anything but 1.
#[test]
fn a_lap_every_matching_fixture_contradicts_misrepresents_and_exits_1() {
    // THE OPENING EXAMPLE: a one-line comment edit reran every case.
    let lap = side(1, &[("keys", 1), ("diffs", 1)]);
    let fixtures = [
        ("B22".to_owned(), side(2, &[])),
        ("C1".to_owned(), side(2, &[("diffs", 2)])),
    ];
    let verdict = corpus::verdict(&lap, &fixtures);
    assert_eq!(verdict, Verdict::Misrepresents);
    assert_eq!(verdict.exit() as i32, 1);
}

/// Fails by: a failed selection read as evidence about the fixtures, or an
/// empty one read as could-not-look.
#[test]
fn a_failed_selection_is_unread_exit_3_and_an_empty_one_is_not() {
    let cases = "[[case]]\nid = \"X\"\nreal = true\nscenario = \"c\"\n";
    let failed = lap_repo(
        "corpus-unread",
        &[
            ("t", Field::Unread, 1),
            ("t", Field::Held, 1),
            ("t", Field::HeldStarts, 1),
        ],
    );
    ratchet(&failed, "t", "m3 0\n");
    common::write(&failed, "cases.toml", cases);
    let out = corpus_in(&failed, Some("b"), &["--cases", "cases.toml"]);
    assert_eq!(out.status.code(), Some(3), "{}", stdout(&out));
    assert!(stdout(&out).ends_with("lap corpus unread t\n"));
    let empty = lap_repo(
        "corpus-empty",
        &[
            ("t", Field::Unread, 0),
            ("t", Field::Seen, 0),
            ("t", Field::Held, 1),
            ("t", Field::HeldStarts, 1),
        ],
    );
    ratchet(&empty, "t", "m3 0\n");
    common::write(&empty, "cases.toml", cases);
    let out = corpus_in(&empty, Some("b"), &["--cases", "cases.toml"]);
    assert_eq!(out.status.code(), Some(1), "{}", stdout(&out));
    assert!(stdout(&out).ends_with("lap corpus uncovered b killed=false\n"));
}
