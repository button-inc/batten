//! `batten step graph run` (CLOUD-2785): a group's `[[step]]` rows as a
//! dependency graph, over the compiled binary.
//!
//! Each node's command is a script under the fixture's `bin/` that appends its
//! start and end to one log, so what ran, in which order and how many at once
//! is read from the log the children wrote, never from the verb's own report,
//! which each case then checks against it.

use crate::common;
use std::path::PathBuf;
use std::process::Output;

/// A node: logs `start <name>`, holds for `$GRAPH_HOLD` seconds where a case
/// sets it, logs `end <name>`, and exits with `$2` (0 when absent).
///
/// NO HOLD UNLESS ASKED (CLOUD-2904): only a case whose subject is how many
/// nodes run at once needs siblings to overlap, and it sets the hold. Every
/// node once slept 0.3 s, which chained into a second of every case.
const NODE: &str = "#!/bin/sh\necho \"start $1\" >>\"$GRAPH_LOG\"\n[ -n \"$GRAPH_HOLD\" ] && sleep \"$GRAPH_HOLD\"\necho \"end $1\" >>\"$GRAPH_LOG\"\nexit \"${2:-0}\"\n";

/// A slow node: [`NODE`] holding until the case releases it, so a line written
/// when another node ends is plainly read while this one still runs.
///
/// HELD ON AN EVENT, NOT A CLOCK (CLOUD-2904): it reads one line off the
/// case's leash, which [`Graph`] writes once the case has seen what it waits
/// for. It once slept three seconds.
const SLOW: &str = "#!/bin/sh\necho \"start $1\" >>\"$GRAPH_LOG\"\nread _ < \"$GRAPH_LEASH\"\necho \"end $1\" >>\"$GRAPH_LOG\"\nexit 0\n";

struct Graph {
    dir: PathBuf,
    log: PathBuf,
    /// The FIFO a [`SLOW`] node reads its release from, held open read-write
    /// for the graph's life so a node that opens it late never blocks on the
    /// open, and a released line waits for it in the pipe.
    leash: PathBuf,
    held: std::fs::File,
}

impl Graph {
    /// A repository whose step table is `rows` (TOML `[[step]]` tables).
    fn new(name: &str, rows: &str) -> Self {
        let dir = common::scratch(&format!("step-graph-{name}"));
        common::write(&dir, "bin/node", NODE);
        common::write(&dir, "bin/slow", SLOW);
        for script in ["bin/node", "bin/slow"] {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(dir.join(script), std::fs::Permissions::from_mode(0o755))
                .expect("chmod");
        }
        common::write(&dir, ".gitignore", "bin/\ngraph.log\n");
        common::write(&dir, "batten.toml", &format!("version = 1\n\n{rows}"));
        common::init_repo(&dir);
        crate::common::commit_all(&dir, "init");
        let log = dir.join("graph.log");
        let leash = dir.join("leash");
        common::fifo(&leash);
        let held = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&leash)
            .expect("hold the leash open");
        Self {
            dir,
            log,
            leash,
            held,
        }
    }

    /// Let a [`SLOW`] node end, now or whenever it next reads.
    fn release(&self) {
        use std::io::Write as _;
        (&self.held)
            .write_all(b"go\n")
            .expect("release the slow node");
    }

    fn run(&self, args: &[&str]) -> Output {
        self.run_held(args, None)
    }

    /// [`Graph::run`] with every [`NODE`] held `hold` seconds, for the one
    /// subject that needs siblings to overlap.
    fn run_held(&self, args: &[&str], hold: Option<&str>) -> Output {
        // Nothing here waits on a slow node, so it is released up front.
        self.release();
        let mut all = vec!["step", "graph", "run"];
        all.extend_from_slice(args);
        let mut command = common::batten();
        if let Some(hold) = hold {
            command.env("GRAPH_HOLD", hold);
        }
        command
            .args(&all)
            .current_dir(&self.dir)
            .env("GRAPH_LOG", &self.log)
            .env("GRAPH_LEASH", &self.leash)
            .env_remove("CI")
            .env_remove("BATTEN_TASK_PID")
            .streamed_output()
            .expect("run batten")
    }

    /// Run the graph, reading its stderr as it arrives: the events the node log
    /// held when the first line starting `line` arrived, and every line read.
    fn events_when(&self, args: &[&str], line: &str) -> (Option<Vec<String>>, Vec<String>) {
        use std::io::BufRead as _;
        let mut all = vec!["step", "graph", "run"];
        all.extend_from_slice(args);
        // PROCESS-BOUNDARY: the live child is the subject: it is signalled, or watched while it runs
        let mut command = common::spawned_batten();
        command
            .args(&all)
            .current_dir(&self.dir)
            .env("GRAPH_LOG", &self.log)
            .env("GRAPH_LEASH", &self.leash)
            .env_remove("CI")
            .env_remove("BATTEN_TASK_PID")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped());
        let mut child = command.spawn().expect("spawn batten");
        let stderr = child.stderr.take().expect("piped stderr");
        let (mut seen, mut lines) = (None, Vec::new());
        for read in std::io::BufReader::new(stderr).lines() {
            let read = read.expect("read stderr");
            if seen.is_none() && read.starts_with(line) {
                seen = Some(self.events());
                // SEEN, SO THE SLOW NODE MAY END: the reading is taken.
                self.release();
            }
            lines.push(read);
        }
        child.wait().expect("wait for batten");
        (seen, lines)
    }

    fn events(&self) -> Vec<String> {
        batten::fsio::stream::source_text(&self.log)
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    /// The most nodes the log shows running at once.
    fn overlap(&self) -> usize {
        let (mut now, mut most) = (0_usize, 0_usize);
        for event in self.events() {
            if event.starts_with("start ") {
                now += 1;
                most = most.max(now);
            } else {
                now -= 1;
            }
        }
        most
    }

    fn started(&self, name: &str) -> bool {
        self.events()
            .iter()
            .any(|event| event == &format!("start {name}"))
    }
}

/// A schedule-only node of group `g`: `bin/node <id> <code>`, after `after`.
fn node(id: &str, code: u8, after: &[&str]) -> String {
    node_in("g", id, code, after)
}

/// [`node`] in group `group`.
fn node_in(group: &str, id: &str, code: u8, after: &[&str]) -> String {
    let after = after
        .iter()
        .map(|id| format!("\"{id}\""))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "[[step]]\nid = \"{id}\"\ngroup = \"{group}\"\nrun = [\"bin/node\", \"{id}\", \"{code}\"]\ndepends_on = [{after}]\n\n"
    )
}

/// A GROUPED KEYED ROW IS ANSWERED FROM ITS RECEIPT (CLOUD-2974): a second
/// graph run is a hit, so the node starts once.
#[test]
fn a_grouped_keyed_row_is_answered_from_its_receipt() {
    let rows = "[[step]]\nid = \"k\"\ngroup = \"g\"\ninputs = [\".gitignore\"]\n\
                tools = [[\"sh\", \"-c\", \"echo v1\"], [\"batten\", \"step\", \"env\", \"--exclude\", \"GRAPH_LOG\", \"--exclude\", \"TICK\", \"--exclude\", \"FIRST\", \"--exclude\", \"HOLD_TICKS\", \"--\", \"GRAPH_LOG\", \"TICK\", \"FIRST\", \"HOLD_TICKS\"], [\"batten\", \"step\", \"untraced\"]]\n\
                run = [\"bin/node\", \"k\"]\n\n";
    let graph = Graph::new("keyed", rows);
    for _ in 0..2 {
        let out = graph.run(&["g"]);
        assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
    }
    let starts = graph.events().iter().filter(|e| *e == "start k").count();
    assert_eq!(starts, 1, "the second run is answered from the receipt");
}

/// A `${FILES}` ROW WHOSE INPUTS MATCH NOTHING PASSES WITHOUT RUNNING
/// (CLOUD-2974, held question 5): exit 0, never `SKIPPED`, a pass recorded.
#[test]
fn a_files_row_whose_inputs_match_nothing_passes_without_running() {
    let rows = "[[step]]\nid = \"a\"\ngroup = \"g\"\ninputs = [\"*.zzz\"]\n\
                tools = [[\"sh\", \"-c\", \"echo v1\"], [\"batten\", \"step\", \"env\", \"--exclude\", \"GRAPH_LOG\", \"--exclude\", \"TICK\", \"--exclude\", \"FIRST\", \"--exclude\", \"HOLD_TICKS\", \"--\", \"GRAPH_LOG\", \"TICK\", \"FIRST\", \"HOLD_TICKS\"], [\"batten\", \"step\", \"untraced\"]]\n\
                run = [\"sh\", \"-c\", \"touch marker\", \"sh\", \"${FILES}\"]\n\n";
    let graph = Graph::new("nofiles", rows);
    let out = graph.run(&["g"]);
    let stderr = common::stderr(&out);
    assert_eq!(out.status.code(), Some(0), "{stderr}");
    assert!(!graph.dir.join("marker").exists(), "the command never ran");
    assert!(
        stderr
            .lines()
            .any(|line| line.starts_with("step graph: ok g a 0 ") && line.ends_with(" no-files")),
        "{stderr}"
    );
    let passes = crate::unit_store::step_passes(&graph.dir);
    assert_eq!(passes, 1, "{stderr}");
}

/// A [`SLOW`] node of group `group`, depending on nothing.
fn slow_in(group: &str, id: &str) -> String {
    format!(
        "[[step]]\nid = \"{id}\"\ngroup = \"{group}\"\nrun = [\"bin/slow\", \"{id}\"]\ndepends_on = []\n\n"
    )
}

/// The fields of a `step graph: <ok|red> <group> <id> <exit> <secs> <pointer>`
/// line, after `step graph: `, checked for shape: six of them, a code, a
/// decimal second count and a one-token pointer.
fn verdict_fields(line: &str) -> Vec<String> {
    let fields: Vec<String> = line
        .strip_prefix("step graph: ")
        .unwrap_or_default()
        .split(' ')
        .map(str::to_owned)
        .collect();
    assert_eq!(fields.len(), 6, "{line}");
    assert!(fields[3].parse::<i32>().is_ok(), "{line}");
    assert!(fields[4].parse::<f64>().is_ok(), "{line}");
    assert!(!fields[5].is_empty(), "{line}");
    assert_pointer(&fields[5], line);
    fields
}

/// A verdict line's pointer is `-` or comma-joined `<stream>:<handle>` parts,
/// each matching `^(stdout|stderr):\S+$` (CLOUD-2838): capture handles a reader
/// follows, and nothing else `step::logged` could hand over.
fn assert_pointer(pointer: &str, line: &str) {
    if pointer == "-" {
        return;
    }
    for part in pointer.split(',') {
        let shaped = part.split_once(':').is_some_and(|(stream, handle)| {
            matches!(stream, "stdout" | "stderr")
                && !handle.is_empty()
                && !handle.contains(char::is_whitespace)
        });
        assert!(shaped, "pointer part `{part}` is no capture handle: {line}");
    }
}

/// A FINISHED STEP'S VERDICT IS WRITTEN WHEN IT FINISHES (CLOUD-2838), before
/// the next group starts. Group 1 holds a red and a green step; group 2's slow
/// step starts only once group 1 has ended, and still runs (CLOUD-2904). Fails
/// by: no six-field verdict line for either group-1 step, group 2 starting
/// before group 1 ended, or group 2 not running at all. The timing of the line
/// is the sibling case's to show.
#[test]
fn a_red_step_in_an_earlier_group_is_read_before_a_later_group_ends() {
    let rows = [
        node_in("t1", "a", 2, &[]),
        node_in("t1", "b", 0, &[]),
        slow_in("t2", "slow"),
    ]
    .concat();
    let graph = Graph::new("live-groups", &rows);
    let (seen, lines) = graph.events_when(&["t1", "t2"], "step graph: red t1 a ");
    let seen = seen.unwrap_or_else(|| panic!("no red line for a: {lines:#?}"));
    assert!(
        !seen.iter().any(|event| event == "start slow"),
        "group 2 started before group 1 ended: {seen:?}"
    );
    let red = lines
        .iter()
        .find(|line| line.starts_with("step graph: red t1 a "))
        .expect("the red line");
    let fields = verdict_fields(red);
    assert_eq!(fields[..4], ["red", "t1", "a", "2"], "{red}");
    assert_ne!(
        fields[5], "-",
        "exec reports a handle for each stream, so a red node points somewhere: {red}"
    );
    let ok = lines
        .iter()
        .find(|line| line.starts_with("step graph: ok t1 b "))
        .unwrap_or_else(|| panic!("no ok line for b: {lines:#?}"));
    assert_eq!(verdict_fields(ok)[..4], ["ok", "t1", "b", "0"], "{ok}");
    assert!(
        graph.started("slow"),
        "group 2's independent step ran: {lines:#?}"
    );
}

/// The same within one group: a fast red sibling is read while a slow sibling
/// still runs, which is where #1276's tier-2 `test-replay` red waited.
#[test]
fn a_red_step_is_read_while_its_slow_sibling_still_runs() {
    let rows = [node("a", 2, &[]), slow_in("g", "slow")].concat();
    let graph = Graph::new("live-siblings", &rows);
    let (seen, lines) = graph.events_when(&["g"], "step graph: red g a ");
    let seen = seen.unwrap_or_else(|| panic!("no red line for a: {lines:#?}"));
    // NOT ENDED IS THE CLAIM (#1276): under load `a` can go red before `slow`
    // has even started, and the red line still did not wait for it.
    assert!(
        !seen.iter().any(|event| event == "end slow"),
        "the red line waited for its sibling to end: {seen:?}"
    );
    assert!(graph.started("slow"), "the slow sibling ran: {lines:#?}");
}

/// A HELD PIPE NEVER REACHES THE POINTER (CLOUD-2838). The node backgrounds a
/// grandchild that keeps its stdout open past exec's drain deadline, so exec
/// writes `… a process still holds the pipe open`, whose last field is `open`.
/// Fails by: `verdict_line` passing `step::logged`'s fields through unfiltered.
#[test]
fn a_held_pipe_never_reaches_the_pointer() {
    let rows = "[[step]]\nid = \"held\"\ngroup = \"g\"\nrun = [\"bin/held\"]\ndepends_on = []\n\n";
    let graph = Graph::new("held-pipe", rows);
    common::write(&graph.dir, "bin/held", "#!/bin/sh\nsleep 12 &\nexit 0\n");
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(
            graph.dir.join("bin/held"),
            std::fs::Permissions::from_mode(0o755),
        )
        .expect("chmod");
    }
    // IN-PROCESS, THE NODE'S OWN CHAIN (CLOUD-2904): exec's dispatch and
    // report over a drain budget this event needs, then the composition the
    // graph applies to that report. It once spawned `step graph run`, whose
    // node waited exec's production ten seconds out.
    let _ = common::scratch_state_root();
    let mut report = Vec::new();
    let code = batten::exec::run_in_within(
        &batten::run_cache::ParseCache::off(),
        &graph.dir,
        &[graph.dir.join("bin/held").display().to_string()],
        &batten::config_model::ExecConfig::DEFAULT,
        std::time::Duration::from_millis(200),
        &mut report,
    )
    .expect("exec returns");
    assert!(
        matches!(code, batten::ExitCode::Success),
        "the node exits 0"
    );
    // THE FIXTURE HOLDS THE PIPE, read from exec's own report rather than
    // from how long the node took.
    let said = String::from_utf8_lossy(&report);
    assert!(
        said.contains("a process still holds the pipe open"),
        "the fixture must hold the pipe past exec's drain deadline: {said}"
    );
    let line = format!(
        "step graph: {}",
        batten::step::node_verdict(
            &batten::run_cache::ParseCache::off(),
            "g",
            "held",
            0,
            0.2,
            &report
        )
    );
    let fields = verdict_fields(&line);
    assert!(!fields[5].contains("open"), "{line}");
}

/// A RED TIER STOPS NO INDEPENDENT LATER STEP (CLOUD-2904): 21 laps of #1276
/// each surfaced one red because a red first tier skipped every later one.
/// Fails by: a later group skipped over an earlier red (the CLOUD-2853 shape
/// this reverses), a later step's pass not recorded, a red in a later tier
/// missing from the closing list, or the run exiting 0 over a red. `t1` holds
/// a red and a green row; `t2` holds a green row and a red one, and `t3` a
/// green one, none depending on anything.
#[test]
fn a_red_tier_stops_no_independent_later_step_and_every_red_is_listed() {
    let rows = [
        node_in("t1", "a", 2, &[]),
        node_in("t1", "a-ok", 0, &[]),
        node_in("t2", "b", 0, &[]),
        node_in("t2", "b-red", 1, &[]),
        node_in("t3", "c", 0, &[]),
    ]
    .concat();
    let graph = Graph::new("tiers", &rows);
    let out = graph.run(&["t1", "t2", "t3"]);
    let stderr = common::stderr(&out);
    assert_eq!(
        out.status.code(),
        Some(2),
        "the worst code, as before: {stderr}"
    );
    for ran in ["a", "a-ok", "b", "b-red", "c"] {
        assert!(graph.started(ran), "{ran} ran: {stderr}");
    }
    let passes = crate::unit_store::step_passes(&graph.dir);
    assert_eq!(passes, 3, "a-ok, b and c each recorded a pass: {stderr}");
    for red in [
        "step graph: red t1 a ran 2",
        "step graph: red t2 b-red ran 1",
    ] {
        assert!(stderr.contains(red), "{red}: {stderr}");
    }
    assert!(
        !stderr.contains("skipped"),
        "nothing depended on a red: {stderr}"
    );
    let closing: Vec<&str> = stderr
        .lines()
        .filter(|line| line.starts_with("step graph: red ") && line.contains(" ran "))
        .collect();
    assert_eq!(
        closing.len(),
        2,
        "one closing line per red, every tier: {stderr}"
    );
}

/// A STEP DECLARED TO CONSUME A RED STEP'S OUTPUT IS SKIPPED AND NAMED
/// (CLOUD-2904), across groups: `t2`'s `d` depends on `t1`'s red `a`, `e` on
/// nothing, and `f` on `t3`'s `g`, a group this lap runs after it. Fails by:
/// `d` started, `e` held back with it, `f` waiting forever or starting, or the
/// closing list not naming the red each skip waited on.
#[test]
fn a_consumer_of_a_red_step_in_an_earlier_group_is_skipped_and_named() {
    let rows = [
        node_in("t1", "a", 2, &[]),
        node_in("t2", "d", 0, &["a"]),
        node_in("t2", "e", 0, &[]),
        node_in("t2", "f", 0, &["g"]),
        node_in("t3", "g", 0, &[]),
    ]
    .concat();
    let graph = Graph::new("consumer", &rows);
    let out = graph.run(&["t1", "t2", "t3"]);
    let stderr = common::stderr(&out);
    assert_eq!(out.status.code(), Some(2), "{stderr}");
    assert!(!graph.started("d"), "d consumes a's output: {stderr}");
    assert!(
        !graph.started("f"),
        "g had not run when f's group did: {stderr}"
    );
    assert!(graph.started("e"), "e is independent: {stderr}");
    assert!(graph.started("g"), "g is independent: {stderr}");
    for line in [
        "step graph: d skipped (a failed)",
        "step graph: f skipped (g not run)",
        "step graph: red t1 a ran 2",
        "step graph: red t2 d skipped (a red)",
        "step graph: red t2 f skipped (g not run)",
    ] {
        assert!(stderr.contains(line), "{line}: {stderr}");
    }
}

/// A TIER STILL REPORTS EVERY RED IT HOLDS (CLOUD-2789, kept by CLOUD-2853).
/// Fails by: a group stopped at its first red, so `y` or `z` never starts, or
/// `t2` held back by the red tier (CLOUD-2904); or a row that ran and exited 1 listed as
/// skipped (the skip code read `1`, a mutant missed at 34c6e4d1f).
#[test]
fn every_red_in_a_tier_is_reported() {
    let rows = [
        node_in("t1", "x", 2, &[]),
        node_in("t1", "y", 3, &[]),
        node_in("t1", "v", 1, &[]),
        node_in("t1", "z", 0, &[]),
        node_in("t2", "w", 0, &[]),
    ]
    .concat();
    let graph = Graph::new("tier-reds", &rows);
    let out = graph.run(&["t1", "t2"]);
    let stderr = common::stderr(&out);
    assert_eq!(out.status.code(), Some(3), "{stderr}");
    for ran in ["x", "y", "v", "z"] {
        assert!(graph.started(ran), "{ran} ran: {stderr}");
    }
    assert!(
        graph.started("w"),
        "w is independent of every red: {stderr}"
    );
    for red in [
        "step graph: red t1 x ran 2",
        "step graph: red t1 y ran 3",
        "step graph: red t1 v ran 1",
    ] {
        assert!(stderr.contains(red), "{red}: {stderr}");
    }
}

#[test]
fn dependants_of_a_failure_are_skipped_and_siblings_run() {
    // `a` passes and `b` follows it; `c` fails, so `d` (after `c`) and `e`
    // (after `d`) never start, while `a`'s branch is untouched.
    let rows = [
        node("a", 0, &[]),
        node("b", 0, &["a"]),
        node("c", 2, &[]),
        node("d", 0, &["c"]),
        node("e", 0, &["d"]),
    ]
    .concat();
    let graph = Graph::new("skip", &rows);
    let out = graph.run(&["g"]);
    let stderr = common::stderr(&out);
    assert_eq!(out.status.code(), Some(2), "{stderr}");
    for ran in ["a", "b", "c"] {
        assert!(graph.started(ran), "{ran} ran: {stderr}");
    }
    for skipped in ["d", "e"] {
        assert!(!graph.started(skipped), "{skipped} never started: {stderr}");
    }
    assert!(
        stderr.contains("step graph: d skipped (c failed)"),
        "{stderr}"
    );
    assert!(
        stderr.contains("step graph: e skipped (d failed)"),
        "{stderr}"
    );
    let events = graph.events();
    let at = |event: &str| events.iter().position(|e| e == event).unwrap();
    assert!(
        at("end a") < at("start b"),
        "a dependency finishes first: {events:?}"
    );
}

#[test]
fn no_more_than_jobs_run_at_once() {
    let rows = ["w", "x", "y", "z"].map(|id| node(id, 0, &[])).concat();
    let graph = Graph::new("jobs", &rows);
    // THE ONE HELD CASE: overlap is its subject, so its nodes must coexist.
    let out = graph.run_held(&["g", "--jobs", "2"], Some("0.3"));
    let stderr = common::stderr(&out);
    assert_eq!(out.status.code(), Some(0), "{stderr}");
    assert_eq!(
        graph.events().len(),
        8,
        "every node ran once: {:?}",
        graph.events()
    );
    assert_eq!(graph.overlap(), 2, "the bound is met and never passed");
    assert!(stderr.contains("step graph: g peak 2 of 2"), "{stderr}");
}

#[test]
fn the_exit_is_the_worst_childs() {
    let rows = [
        node("ok", 0, &[]),
        node("refused", 2, &[]),
        node("broken", 3, &[]),
    ]
    .concat();
    let graph = Graph::new("worst", &rows);
    let out = graph.run(&["g"]);
    assert_eq!(out.status.code(), Some(3), "{}", common::stderr(&out));
    assert!(common::stderr(&out).contains("step graph: refused ran 2"));
}

#[test]
fn a_schedule_only_row_runs_and_records_nothing() {
    let graph = Graph::new("unkeyed", &node("only", 0, &[]));
    let out = graph.run(&["g"]);
    assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
    assert!(graph.started("only"));
    assert!(
        !graph.dir.join(".git/batten-records/step-receipts").exists(),
        "a node with no inputs or tools takes no receipt"
    );
}

/// Fails by: a pass recorded for the node that exited non-zero rather than for
/// the two that exited 0 (`==` for `!=`), which `step cover` would then read.
#[test]
fn a_pass_is_recorded_only_for_a_node_that_exited_zero() {
    let rows = [node("a", 0, &[]), node("b", 0, &[]), node("c", 2, &[])].concat();
    let graph = Graph::new("passes", &rows);
    let out = graph.run(&["g"]);
    assert_eq!(out.status.code(), Some(2), "{}", common::stderr(&out));
    let passes = crate::unit_store::step_passes(&graph.dir);
    assert_eq!(passes, 2, "one pass per node that exited 0");
}

#[test]
fn an_unknown_group_or_jobs_value_is_a_usage_error() {
    let graph = Graph::new("usage", &node("a", 0, &[]));
    assert_eq!(graph.run(&["nope"]).status.code(), Some(1));
    assert_eq!(graph.run(&["g", "--jobs", "0"]).status.code(), Some(1));
    assert_eq!(graph.run(&["g=0"]).status.code(), Some(1));
    assert_eq!(
        graph.run(&["g", "nope"]).status.code(),
        Some(1),
        "every group resolves first"
    );
    assert!(!graph.started("a"), "nothing ran");
}

/// A name that is no group but a row's id runs that row alone (CLOUD-2974): a
/// git hook names the few rows a commit runs, which sit in the lap's group.
///
/// Fails by: the named row refused as an unknown group, or its group's other
/// rows run with it.
#[test]
fn a_row_named_by_id_runs_alone() {
    let rows = format!("{}{}", node("a", 0, &[]), node("b", 0, &[]));
    let graph = Graph::new("by-id", &rows);
    assert_eq!(graph.run(&["b"]).status.code(), Some(0));
    assert!(graph.started("b"), "the named row ran");
    assert!(!graph.started("a"), "its group's other row did not");
}

/// IDS JOINED BY COMMAS ARE ONE PHASE (CLOUD-2974): a git hook names the few
/// rows it runs, and they run together; a row outside the list does not run.
#[test]
fn comma_joined_ids_run_as_one_phase() {
    let rows = format!(
        "{}{}{}",
        node("a", 0, &[]),
        node("b", 0, &[]),
        node("c", 0, &[])
    );
    let graph = Graph::new("by-ids", &rows);
    let output = graph.run(&["a,c"]);
    assert_eq!(output.status.code(), Some(0));
    assert!(
        graph.started("a") && graph.started("c"),
        "both named rows ran"
    );
    assert!(!graph.started("b"), "the unnamed row did not");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("step graph: a,c peak"),
        "one phase: {stderr}"
    );
}

/// THE INDEX COMMIT IS `git write-tree` (CLOUD-2974): with a valid cache-tree
/// for the untouched directory and one staged change in another, the commit
/// `index_commit` writes holds exactly the tree git would write, and HEAD is
/// its parent.
///
/// Fails by: an adopted cache-tree id for a directory the index changed, or a
/// count check that never adopts, which this cannot see but costs time.
#[test]
fn the_index_commit_holds_the_tree_git_would_write() {
    let graph = Graph::new("index-commit", "");
    common::write(&graph.dir, "kept/one.txt", "1\n");
    common::write(&graph.dir, "kept/deep/two.txt", "2\n");
    common::write(&graph.dir, "moved/three.txt", "3\n");
    crate::common::commit_all(&graph.dir, "three files");
    // `write-tree` fills the cache-tree, as a commit leaves it.
    common::git_in(&graph.dir, &["write-tree"]);
    common::write(&graph.dir, "moved/three.txt", "changed\n");
    common::git_in(&graph.dir, &["add", "moved/three.txt"]);
    // FIRST, while `moved/` and the root are invalidated and `kept/` is not.
    let commit = batten::gitwrite::index_commit(
        &batten_ambient::host::HostEnv::default().sealed(),
        &graph.dir,
    )
    .expect("index commit");
    let expected = common::git_in(&graph.dir, &["write-tree"])
        .trim()
        .to_owned();
    let head = crate::common::head(&graph.dir).trim().to_owned();
    let tree = common::git_in(&graph.dir, &["rev-parse", &format!("{commit}^{{tree}}")]);
    assert_eq!(tree.trim(), expected);
    let parent = common::git_in(&graph.dir, &["rev-parse", &format!("{commit}^")]);
    assert_eq!(parent.trim(), head);
}

/// A HOOK'S `${FILES}` IS WHAT THE COMMIT CHANGES (CLOUD-2974): under
/// `--staged`, a row is handed the staged paths its inputs select, never every
/// tracked file, which measured 2,576 ms for a one-file commit.
///
/// Fails by: `--staged` handing no range, so the row reads both files.
#[test]
fn a_staged_files_row_is_handed_only_the_changed_paths() {
    let rows = "[[step]]\nid = \"files\"\ngroup = \"hook\"\ninputs = [\"*.txt\"]\n\
        tools = [[\"sh\", \"-c\", \"echo v1\"], [\"batten\", \"step\", \"env\", \"--exclude\", \"GRAPH_LOG\", \"--exclude\", \"TICK\", \"--exclude\", \"FIRST\", \"--exclude\", \"HOLD_TICKS\", \"--\", \"GRAPH_LOG\", \"TICK\", \"FIRST\", \"HOLD_TICKS\"]]\n\
        run = [\"sh\", \"-c\", \"printf 'file %s\\\\n' \\\"$@\\\" >>\\\"$GRAPH_LOG\\\"\", \"files\", \"${FILES}\"]\n\n";
    let graph = Graph::new("staged-files", rows);
    common::write(&graph.dir, "a.txt", "a\n");
    common::write(&graph.dir, "b.txt", "b\n");
    crate::common::commit_all(&graph.dir, "two files");
    common::write(&graph.dir, "a.txt", "changed\n");
    common::git_in(&graph.dir, &["add", "a.txt"]);
    let out = graph.run(&["--staged", "files"]);
    assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
    let handed: Vec<String> = graph
        .events()
        .into_iter()
        .filter(|line| line.starts_with("file "))
        .collect();
    assert_eq!(handed, vec![String::from("file a.txt")]);
}

/// A HOOK JUDGES THE INDEX GIT NAMES (CLOUD-2974): `git commit <paths>` runs
/// its hooks against a temporary index in `$GIT_INDEX_FILE`, and `--staged`
/// hands a row that index's change, not `.git/index`'s.
///
/// Fails by: the index read from `.git/index`, where nothing is staged, so the
/// row is handed no file and passes without running.
#[test]
fn a_staged_run_reads_the_index_git_names() {
    let rows = "[[step]]\nid = \"files\"\ngroup = \"hook\"\ninputs = [\"*.txt\"]\n\
        tools = [[\"sh\", \"-c\", \"echo v1\"], [\"batten\", \"step\", \"env\", \"--exclude\", \"GRAPH_LOG\", \"--exclude\", \"TICK\", \"--exclude\", \"FIRST\", \"--exclude\", \"HOLD_TICKS\", \"--\", \"GRAPH_LOG\", \"TICK\", \"FIRST\", \"HOLD_TICKS\"]]\n\
        run = [\"sh\", \"-c\", \"printf 'file %s\\\\n' \\\"$@\\\" >>\\\"$GRAPH_LOG\\\"\", \"files\", \"${FILES}\"]\n\n";
    let graph = Graph::new("staged-index-file", rows);
    common::write(&graph.dir, "a.txt", "a\n");
    crate::common::commit_all(&graph.dir, "a file");
    common::write(&graph.dir, "a.txt", "changed\n");
    let other = graph.dir.join(".git").join("other-index");
    let with_other = |args: &[&str]| {
        let other = other.to_string_lossy();
        common::git::run_with(&graph.dir, args, &[("GIT_INDEX_FILE", &other)])
            .unwrap_or_else(|why| panic!("{args:?}: {why}"));
    };
    with_other(&["read-tree", "HEAD"]);
    with_other(&["add", "a.txt"]);
    let out = crate::common::in_process()
        .args(["step", "graph", "run", "--staged", "files"])
        .current_dir(&graph.dir)
        .env("GRAPH_LOG", &graph.log)
        .env("GIT_INDEX_FILE", &other)
        .env_remove("CI")
        .env_remove("BATTEN_TASK_PID")
        .streamed_output()
        .expect("run batten");
    assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
    let handed: Vec<String> = graph
        .events()
        .into_iter()
        .filter(|line| line.starts_with("file "))
        .collect();
    assert_eq!(handed, vec![String::from("file a.txt")]);
}

/// A ROW NAMED BY ID RUNS WITHOUT ITS UNNAMED DEPENDENCY (CLOUD-2974): the
/// hook's list is the whole run, so a lap's ordering row neither runs nor
/// holds the named row back.
#[test]
fn a_row_named_by_id_runs_without_its_unnamed_dependency() {
    let rows = format!("{}{}", node("gate", 1, &[]), node("check", 0, &["gate"]));
    let graph = Graph::new("by-id-dep", &rows);
    assert_eq!(graph.run(&["check"]).status.code(), Some(0));
    assert!(graph.started("check"));
    assert!(!graph.started("gate"));
}

/// A HOOK'S APPENDED ARGUMENTS ARE NOT GROUPS (CLOUD-2974): pre-push hands
/// the remote's name and URL after the row list, and `--hook` ignores them.
///
/// Fails by: `origin` read as a group, a usage error before anything runs.
#[test]
fn a_hook_run_ignores_the_arguments_git_appends() {
    let rows = format!("{}{}", node("a", 0, &[]), node("b", 0, &[]));
    let graph = Graph::new("hook-args", &rows);
    let out = graph.run(&["--hook", "a,b", "origin", "https://example.com/r.git"]);
    assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
    assert!(graph.started("a") && graph.started("b"));
}

/// A misspelt id in a comma list is a usage error before anything runs.
#[test]
fn a_comma_list_naming_a_missing_row_runs_nothing() {
    let rows = node("a", 0, &[]);
    let graph = Graph::new("by-ids-missing", &rows);
    assert_eq!(
        graph.run(&["a,nope"]).status.code(),
        Some(1),
        "a usage error"
    );
    assert!(!graph.started("a"));
}

/// `--staged` JUDGES THE INDEX, NEVER THE WORKING TREE (CLOUD-2974): an
/// unstaged byte can neither redden a staged-green check nor green a
/// staged-red one, and the checkout's unstaged bytes survive the run.
#[test]
fn staged_runs_judge_the_index_not_the_working_tree() {
    let rows = "[[step]]\nid = \"probe\"\ngroup = \"hook\"\n\
        run = [\"sh\", \"-c\", \"grep -q good probe.txt\"]\n\n";
    let graph = Graph::new("staged", rows);
    common::write(&graph.dir, "probe.txt", "good\n");
    common::git_in(&graph.dir, &["add", "probe.txt"]);
    common::git_in(&graph.dir, &["commit", "-qm", "probe"]);
    // Staged good, working tree bad.
    common::write(&graph.dir, "probe.txt", "bad\n");
    assert_ne!(
        graph.run(&["probe"]).status.code(),
        Some(0),
        "unstaged run reads the tree"
    );
    assert_eq!(
        graph.run(&["--staged", "probe"]).status.code(),
        Some(0),
        "staged run reads the index"
    );
    assert_eq!(
        batten::fsio::stream::source_text(graph.dir.join("probe.txt")).expect("read"),
        "bad\n",
        "the unstaged byte survived"
    );
    // Staged bad, working tree good.
    common::git_in(&graph.dir, &["add", "probe.txt"]);
    common::write(&graph.dir, "probe.txt", "good\n");
    assert_ne!(
        graph.run(&["--staged", "probe"]).status.code(),
        Some(0),
        "the staged red stands"
    );
    // An untracked file the index lacks is not read either.
    common::git_in(&graph.dir, &["add", "probe.txt"]);
    let rows_extra = "untracked.txt";
    common::write(&graph.dir, rows_extra, "x\n");
    assert_eq!(graph.run(&["--staged", "probe"]).status.code(), Some(0));
}

// ---- a lap whose starter is killed ends with it (CLOUD-2955) ---------------
//
// The lap is an inner `step graph run g` under a `sh -c` that an OUTER graph
// runs, so killing the outer one with SIGKILL leaves the inner graph's parent
// alive and its grandparent gone: the shape a killed `mise run verify` leaves
// (CLOUD-2904, "Defect 1"). Group `g` runs `fast`, then `hold`, each through
// `step run`. `hold`'s body opens a FIFO the case reads, so "the body started"
// is a pipe read and "the body is gone" is that pipe's end of file, never a
// clock. Unchecked, the body runs on for ~30 s and then logs `end hold`.

/// `hold`'s body: logs `start hold <pid>`, says so on `$TICK`, checks whether
/// `$FIRST` names a live process, then runs `$HOLD_TICKS` tenths of a second
/// (300 when unset) and logs `end hold`.
const HOLD: &str = "#!/bin/sh\nexec 3>\"$TICK\"\n\
    if [ -n \"$FIRST\" ] && [ -d /proc/$FIRST ] && ! grep -q '^State:.*Z' /proc/$FIRST/status 2>/dev/null; \
    then echo overlap >>\"$GRAPH_LOG\"; fi\n\
    echo \"start hold $$\" >>\"$GRAPH_LOG\"\necho \"$$\" >&3\n\
    i=0\nwhile [ $i -lt \"${HOLD_TICKS:-300}\" ]; do sleep 0.1; i=$((i+1)); done\n\
    echo \"end hold\" >>\"$GRAPH_LOG\"\n";

/// The killed-lap table: `fast` and `hold` (after `fast`) in group `g`, each
/// keyed on `input.txt` and one tool, so the graph runs each through `step run`
/// (CLOUD-2974); group `outer` runs `g`.
const LAP: &str = "[[step]]\nid = \"fast\"\ngroup = \"g\"\ninputs = [\"input.txt\"]\ntools = [[\"sh\", \"-c\", \"echo v1\"], [\"batten\", \"step\", \"env\", \"--exclude\", \"GRAPH_LOG\", \"--exclude\", \"TICK\", \"--exclude\", \"FIRST\", \"--exclude\", \"HOLD_TICKS\", \"--\", \"GRAPH_LOG\", \"TICK\", \"FIRST\", \"HOLD_TICKS\"]]\n\
    run = [\"bin/node\", \"fast\"]\n\n\
    [[step]]\nid = \"hold\"\ngroup = \"g\"\ninputs = [\"input.txt\"]\ntools = [[\"sh\", \"-c\", \"echo v1\"], [\"batten\", \"step\", \"env\", \"--exclude\", \"GRAPH_LOG\", \"--exclude\", \"TICK\", \"--exclude\", \"FIRST\", \"--exclude\", \"HOLD_TICKS\", \"--\", \"GRAPH_LOG\", \"TICK\", \"FIRST\", \"HOLD_TICKS\"]]\ndepends_on = [\"fast\"]\n\
    run = [\"bin/hold\"]\n\n\
    [[step]]\nid = \"lap\"\ngroup = \"outer\"\n\
    run = [\"sh\", \"-c\", \"\\\"$BATTEN_BIN\\\" step graph run g; :\"]\n\n";

/// A lap killed through its starter: the fixture, and the first `hold` body's
/// pid. Returns once that body's FIFO reached end of file, i.e. once no
/// process holds its write end, asserting the body never logged its end.
fn killed_lap(name: &str) -> (Graph, u32) {
    killed_lap_of(name, LAP)
}

/// [`killed_lap`] over `table`, whose `outer` group starts the held body.
fn killed_lap_of(name: &str, table: &str) -> (Graph, u32) {
    use std::io::BufRead as _;
    let graph = Graph::new(name, table);
    common::write(&graph.dir, "bin/hold", HOLD);
    common::write(&graph.dir, "input.txt", "one\n");
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(
            graph.dir.join("bin/hold"),
            std::fs::Permissions::from_mode(0o755),
        )
        .expect("chmod");
    }
    common::git_in(&graph.dir, &["add", "input.txt"]);
    common::git_in(&graph.dir, &["commit", "-qm", "input"]);
    let tick = graph.dir.join("hold.tick");
    crate::common::fifo(&tick);
    // PROCESS-BOUNDARY: the live child is the subject: it is signalled, or watched while it runs
    let mut starter = common::spawned_batten();
    starter
        .args(["step", "graph", "run", "outer"])
        .current_dir(&graph.dir)
        .env("GRAPH_LOG", &graph.log)
        .env("TICK", &tick)
        .env_remove("CI")
        .env_remove("BATTEN_TASK_PID")
        .env_remove("BATTEN_STEP_RECEIPT_BYPASS")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    let mut starter = starter.spawn().expect("spawn the starter");
    let mut ticks = std::io::BufReader::new(std::fs::File::open(&tick).expect("open the FIFO"));
    let mut line = String::new();
    ticks.read_line(&mut line).expect("the body's pid");
    let body: u32 = line.trim().parse().expect("a pid");
    starter.kill().expect("SIGKILL the starter");
    let _ = starter.wait();
    // End of file: every holder of the write end, the body first, is gone.
    let mut rest = String::new();
    let _ = std::io::Read::read_to_string(&mut ticks, &mut rest);
    assert!(
        !graph.events().iter().any(|event| event == "end hold"),
        "the killed lap's body ran on to its end: {:?}",
        graph.events()
    );
    (graph, body)
}

/// `step graph run g` again in the fixture, `$FIRST` naming the killed body.
fn second_lap(graph: &Graph, first: u32) -> Output {
    crate::common::in_process()
        .args(["step", "graph", "run", "g"])
        .current_dir(&graph.dir)
        .env("GRAPH_LOG", &graph.log)
        .env("TICK", "/dev/null")
        .env("HOLD_TICKS", "1")
        .env("FIRST", first.to_string())
        .env_remove("CI")
        .env_remove("BATTEN_TASK_PID")
        .env_remove("BATTEN_STEP_RECEIPT_BYPASS")
        .streamed_output()
        .expect("run the second lap")
}

/// Every live process whose parent is `parent`, read off `/proc`.
fn children_of(parent: u32) -> Vec<u32> {
    std::fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| entry.file_name().to_str()?.parse::<u32>().ok())
        .filter(|pid| {
            batten::fsio::stream::source_text(format!("/proc/{pid}/stat")).is_ok_and(|body| {
                let rest = body.rfind(')').map_or("", |end| &body[end + 1..]);
                let mut fields = rest.split_whitespace();
                let state = fields.next().unwrap_or("Z");
                state != "Z" && fields.next() == Some(parent.to_string().as_str())
            })
        })
        .collect()
}

/// Fails by: the killed lap's body running on to its end (the FIFO stays open
/// until it does), or a child of it left alive once its pipe has closed.
#[test]
fn a_lap_whose_starter_is_killed_leaves_no_live_child() {
    if !cfg!(target_os = "linux") {
        return;
    }
    let (_graph, body) = killed_lap("starter-killed");
    assert!(
        children_of(body).is_empty(),
        "nothing the killed body started is alive"
    );
}

/// Fails by: the second lap's `hold` body starting while the killed lap's is
/// alive (`overlap` in the log), or the killed body running to its end.
#[test]
fn a_lap_after_a_killed_one_overlaps_none_of_its_steps() {
    if !cfg!(target_os = "linux") {
        return;
    }
    let (graph, first) = killed_lap("no-overlap");
    let out = second_lap(&graph, first);
    assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
    let events = graph.events();
    assert!(!events.iter().any(|event| event == "overlap"), "{events:?}");
    assert_eq!(
        events
            .iter()
            .filter(|event| event.starts_with("start hold"))
            .count(),
        2,
        "the second lap ran its own `hold`: {events:?}"
    );
}

/// Fails by: the second lap re-running `fast`, whose receipt the killed lap
/// recorded before it was killed, or the killed body running to its end.
#[test]
fn a_lap_after_a_killed_one_hits_what_the_killed_one_recorded() {
    if !cfg!(target_os = "linux") {
        return;
    }
    let (graph, first) = killed_lap("receipts-kept");
    let out = second_lap(&graph, first);
    assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
    let events = graph.events();
    assert_eq!(
        events.iter().filter(|event| *event == "start fast").count(),
        1,
        "`fast` ran once, in the killed lap, and was hit after: {events:?}"
    );
}

/// The held body under a bare `step run`, no inner graph: the shape of a lap
/// stage `verify:gated`'s fan runs (`dist:lap`, the suite, the mutant tier).
const STAGE: &str = "[[step]]\nid = \"hold\"\ninputs = [\"input.txt\"]\ntools = [[\"sh\", \"-c\", \"echo v1\"], [\"batten\", \"step\", \"env\", \"--exclude\", \"GRAPH_LOG\", \"--exclude\", \"TICK\", \"--exclude\", \"FIRST\", \"--exclude\", \"HOLD_TICKS\", \"--\", \"GRAPH_LOG\", \"TICK\", \"FIRST\", \"HOLD_TICKS\"]]\n\
    run = [\"bin/hold\"]\n\n\
    [[step]]\nid = \"lap\"\ngroup = \"outer\"\n\
    run = [\"sh\", \"-c\", \"\\\"$BATTEN_BIN\\\" step run hold; :\"]\n\n";

/// Fails by: a stage's `step run`, started outside any inner graph, running
/// its body on to the end once the lap that started it gets `SIGKILL` — the
/// `dist:lap` build left compiling after `land` died (CLOUD-2955, loop k).
#[test]
fn a_step_run_whose_starter_is_killed_leaves_no_live_child() {
    if !cfg!(target_os = "linux") {
        return;
    }
    let (_graph, body) = killed_lap_of("stage-killed", STAGE);
    assert!(
        children_of(body).is_empty(),
        "nothing the killed body started is alive"
    );
}

/// Fails by: a stage started by an orphaned fan after its `land` died running
/// its body — the `dist:lap` that `--continue-on-error` launched once the
/// killed lap was gone (CLOUD-2955, loop k's second kill).
#[test]
fn a_step_run_whose_lap_owner_is_gone_starts_nothing() {
    if !cfg!(target_os = "linux") {
        return;
    }
    let graph = Graph::new("owner-gone", STAGE);
    common::write(&graph.dir, "bin/hold", HOLD);
    common::write(&graph.dir, "input.txt", "one\n");
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(
            graph.dir.join("bin/hold"),
            std::fs::Permissions::from_mode(0o755),
        )
        .expect("chmod");
    }
    common::git_in(&graph.dir, &["add", "input.txt"]);
    common::git_in(&graph.dir, &["commit", "-qm", "input"]);
    // NO PROCESS EVER HOLDS THIS PID: Linux's absolute `pid_max` is 2^22, and
    // a pid is always below it.
    let owner: u32 = 1 << 22;
    // PROCESS-BOUNDARY: the subject is the process ending itself
    // (`exec::end_with_starter` exits when the lap's owner is gone), which in
    // this process would end the test harness, not the verb.
    let out = common::spawned_batten()
        .args(["step", "run", "hold"])
        .current_dir(&graph.dir)
        .env("GRAPH_LOG", &graph.log)
        .env("TICK", "/dev/null")
        .env("HOLD_TICKS", "1")
        .env("BATTEN_LAND_LAP", owner.to_string())
        .env_remove("CI")
        .env_remove("BATTEN_TASK_PID")
        .env_remove("BATTEN_STEP_RECEIPT_BYPASS")
        .streamed_output()
        .expect("run the step");
    let events = graph.events();
    assert!(
        !events.iter().any(|event| event.starts_with("start hold")),
        "the body ran under a lap that had ended: {events:?}"
    );
    assert_eq!(out.status.code(), Some(3), "{}", common::stderr(&out));
}
