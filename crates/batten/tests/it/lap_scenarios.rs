//! The lap held to its change scenarios (CLOUD-2982): each case runs the lap's
//! gate over a fixture repository and reads the lap's own closing counts line,
//! `lap ran <s> step(s), <c> case(s), <m> mutant(s); answered <a> step(s), <r> red`.
//!
//! The gate is the fixture's real `batten step graph run lap` over four keyed
//! `[[step]]` rows (`fmt`, `pin`, `test`, `mutants`), so what re-runs is decided
//! by the step keys, never by the harness. Each case asserts its counts are
//! within that scenario's fixture ceiling; the exact line only where the target
//! already holds at this tip (cold and a).
//!
//! The steps are shell commands, so this fixture counts steps; its case and
//! mutant counts are zero until a fixture step runs a journaled suite.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Output;

use crate::common::{self, stderr, stdout};

/// Steps a b lap (the same commit again) may run.
const CEILING_B: u64 = 0;
/// Steps a c lap (one `//` line in `src`) may run: `fmt`, `test` and `mutants`
/// re-key at this tip, since a row is keyed by its inputs' blobs (Q3).
const CEILING_C: u64 = 3;
/// Steps an e lap (one field of the `[[rule]]` row) may run: `fmt` alone keys
/// on the `rule` table.
const CEILING_E: u64 = 1;
/// Steps a p lap (the `engine` line) may run: no row sees the pin at this tip
/// (Q3), so none re-runs.
const CEILING_P: u64 = 0;

/// The a / cold line: every step runs, nothing is answered.
const COLD: &str = "lap ran 4 step(s), 0 case(s), 0 mutant(s); answered 0 step(s), 0 red";

/// The all-zero line a path that ran nothing prints.
const NOTHING: &str = "lap ran 0 step(s), 0 case(s), 0 mutant(s); answered 0 step(s), 0 red";

/// One `[[step]]` row of group `lap`: a green command that reads every file
/// under `inputs`, keyed by `config` (a `batten step config -- <table>` view).
/// It READS them because a pass is answered by what its traced run read
/// (CLOUD-2784): a row that read nothing would hold over every edit.
fn row(id: &str, inputs: &[&str], config: &str, after: &[&str]) -> String {
    let list = |items: &[&str]| {
        items
            .iter()
            .map(|item| format!("\"{item}\""))
            .collect::<Vec<_>>()
            .join(", ")
    };
    format!(
        "[[step]]\nid = \"{id}\"\ngroup = \"lap\"\n\
         run = [\"sh\", \"-c\", \"find {} -type f -exec cat {{}} + >/dev/null\"]\n\
         inputs = [{}]\ntools = [[\"batten\", \"step\", \"config\", \"--\", \"{config}\"]]\n\
         depends_on = [{}]\n\n",
        inputs.join(" "),
        list(inputs),
        list(after)
    )
}

/// The Q3 fixture's rows.
fn rows() -> String {
    [
        row("fmt", &["src"], "rule", &[]),
        row("pin", &["Cargo.toml"], "engine", &[]),
        row("test", &["src", "tests"], "step", &["fmt"]),
        row("mutants", &["src", "tests"], "step", &["test"]),
    ]
    .concat()
}

/// The Q2 fixture's rows: `fmt` and `test` read `src`, `mutants` reads
/// `tests`, `pin` reads `Cargo.toml`.
fn breach_rows() -> String {
    [
        row("fmt", &["src"], "rule", &[]),
        row("pin", &["Cargo.toml"], "engine", &[]),
        row("test", &["src"], "rule", &["fmt"]),
        row("mutants", &["tests"], "rule", &["test"]),
    ]
    .concat()
}

const RULE: &str = "[[rule]]\nid = \"no-todo\"\nkind = \"forbid\"\nglob = \"**/*.md\"\n\
                    pattern = \"TODO\"\nseverity = \"warn\"\nscope = \"tree\"\n\n";

/// A fixture repository: a crate with two functions and four tests, a
/// `batten.toml` carrying `head`, the rule and `rows`, committed on `main`.
fn fixture(name: &str, rows: &str, head: &str) -> PathBuf {
    let dir = common::scratch(&format!("lap-scenarios-{name}")).join("repo");
    common::write(
        &dir,
        "Cargo.toml",
        "[package]\nname = \"fixture\"\nversion = \"0.0.0\"\nedition = \"2024\"\n",
    );
    common::write(
        &dir,
        "src/lib.rs",
        "pub fn f1() -> u8 {\n    1\n}\n\npub fn f2() -> u8 {\n    2\n}\n",
    );
    common::write(
        &dir,
        "tests/t.rs",
        "#[test]\nfn t1() { assert_eq!(fixture::f1(), 1); }\n\
         #[test]\nfn t2() { assert!(fixture::f1() > 0); }\n\
         #[test]\nfn t3() { assert_eq!(fixture::f2(), 2); }\n\
         #[test]\nfn t4() { assert!(fixture::f2() > 1); }\n",
    );
    common::write(&dir, ".gitignore", "target/\n");
    common::write(
        &dir,
        "batten.toml",
        &format!("version = 1\n{head}\n{RULE}{rows}"),
    );
    common::init_repo(&dir);
    common::git_in(&dir, &["checkout", "-qB", "main"]);
    common::git_in(&dir, &["add", "-A"]);
    common::git_in(&dir, &["commit", "-qm", "init"]);
    dir
}

/// Replace `from` with `to` in `path` and commit it.
fn edit(dir: &Path, path: &str, from: &str, to: &str) {
    let full = dir.join(path);
    let text = std::fs::read_to_string(&full).expect("read the fixture file");
    assert!(text.contains(from), "{path} carries {from:?}");
    std::fs::write(&full, text.replacen(from, to, 1)).expect("write the fixture file");
    common::git_in(dir, &["commit", "-qam", "edit"]);
}

/// Put the binary's directory first on `command`'s `PATH`, so the rows'
/// `batten` tools resolve to the engine under test.
fn batten_on_path(command: &mut common::Batten) {
    let bin = Path::new(common::batten_exe())
        .parent()
        .expect("the binary's directory")
        .to_path_buf();
    let inherited = std::env::var_os("PATH").unwrap_or_default();
    let joined =
        std::env::join_paths(std::iter::once(bin).chain(std::env::split_paths(&inherited)))
            .expect("join PATH");
    command.env("PATH", joined);
}

/// `batten land verify` with `$LAND_VERIFY` set to `gate`, `$LAND_VERIFY_RECEIPT`
/// unset (N1), and no forge to reach.
fn verify(dir: &Path, gate: Option<&str>) -> Output {
    let mut command = common::batten();
    batten_on_path(&mut command);
    command
        .args(["land", "verify"])
        .env_remove("LAND_VERIFY_RECEIPT")
        .env_remove("BATTEN_TASK_PID")
        .env_remove("GH_REPO")
        .env_remove("CI")
        .current_dir(dir);
    match gate {
        Some(gate) => command.env("LAND_VERIFY", gate),
        None => command.env_remove("LAND_VERIFY"),
    };
    command.streamed_output().expect("run batten land verify")
}

/// The lap gate's command line: the engine under test running the fixture's
/// `lap` group.
fn lap_gate() -> String {
    format!("{} step graph run lap", common::batten_exe())
}

/// One lap's gate: the fixture's own step graph.
fn lap(dir: &Path) -> Output {
    let gate = lap_gate();
    verify(dir, Some(&gate))
}

/// The lap's closing line.
fn closing(out: &Output) -> String {
    stdout(out)
        .lines()
        .find(|line| line.starts_with("lap ran "))
        .unwrap_or_else(|| panic!("no closing line: {}{}", stdout(out), stderr(out)))
        .to_owned()
}

/// The counts the closing line carries: (steps, cases, mutants, answered, red).
fn counts(out: &Output) -> (u64, u64, u64, u64, u64) {
    let line = closing(out);
    let numbers: Vec<u64> = line
        .split(|c: char| !c.is_ascii_digit())
        .filter(|word| !word.is_empty())
        .map(|word| word.parse().expect("a count"))
        .collect();
    let [steps, cases, mutants, answered, red] = numbers[..] else {
        panic!("five counts: {line}");
    };
    (steps, cases, mutants, answered, red)
}

fn git_dir(dir: &Path) -> PathBuf {
    PathBuf::from(common::git_in(dir, &["rev-parse", "--absolute-git-dir"]).trim())
}

/// The lap record of `main`.
fn record(dir: &Path) -> Vec<String> {
    std::fs::read_to_string(git_dir(dir).join("batten-receipts").join("lap.main"))
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

fn head(dir: &Path) -> String {
    common::git_in(dir, &["rev-parse", "HEAD"])
        .trim()
        .to_owned()
}

fn green(out: &Output) {
    assert_eq!(out.status.code(), Some(0), "{}{}", stdout(out), stderr(out));
}

/// Fails by: a cold lap that skips a unit or answers one, a second lap that
/// re-runs the census, or a store deleted between laps that still answers.
#[test]
fn a_cold_lap_stores_a_result_for_every_unit() {
    let dir = fixture("cold", &rows(), "");
    let first = lap(&dir);
    green(&first);
    assert_eq!(closing(&first), COLD, "{}", stderr(&first));
    // THE LEDGER (plan G1): the lap writes one row per stage and one lap line
    // into its own record; a cold lap runs every receipt and has no rate yet.
    let ledger = |lines: &[String]| -> Vec<String> {
        lines
            .iter()
            .filter(|line| line.starts_with("ledger "))
            .cloned()
            .collect()
    };
    let after_first = record(&dir);
    let rows = ledger(&after_first);
    assert_eq!(rows.len(), 4, "one row per stage: {after_first:?}");
    assert!(
        rows.iter().all(
            |row| row.contains(" receipts=1 reused=0 run=1 ") && row.ends_with(" target=unset")
        ),
        "{rows:?}"
    );
    assert_eq!(
        after_first
            .iter()
            .filter(|line| line.starts_with("lap head="))
            .count(),
        1,
        "{after_first:?}"
    );
    let second = lap(&dir);
    green(&second);
    // A WARM LAP's answered stages reuse their one receipt, and a stage that
    // ran again is priced from the first lap's run rate.
    let warm = ledger(&record(&dir))[4..].to_vec();
    assert_eq!(warm.len(), 4, "{warm:?}");
    assert!(
        warm.iter().any(|row| row.contains(" reused=1 run=0 ")),
        "{warm:?}"
    );
    let (steps, _, _, answered, _) = counts(&second);
    assert!(steps == CEILING_B, "{}", closing(&second));
    assert!(steps < 4 && answered > 0, "{}", closing(&second));
    // THE MIRROR: with the lap's stores gone, nothing is answered.
    for store in ["batten-receipts", "batten-keyed", "batten-records"] {
        let _ = std::fs::remove_dir_all(git_dir(&dir).join(store));
    }
    let third = lap(&dir);
    green(&third);
    assert_eq!(closing(&third), COLD, "{}", stderr(&third));
}

/// Fails by: the same commit again running any step (N1: the receipt early
/// return is off, so the gate runs and answers from step receipts).
#[test]
fn the_same_commit_again_stays_within_its_ceiling() {
    let dir = fixture("same", &rows(), "");
    green(&lap(&dir));
    let again = lap(&dir);
    green(&again);
    let (steps, _, _, answered, red) = counts(&again);
    assert!(steps == CEILING_B, "{}", closing(&again));
    assert_eq!((answered, red), (4, 0), "{}", closing(&again));
}

/// Fails by: a `//` edit re-running more steps than its ceiling, or none.
#[test]
fn a_comment_edit_stays_within_its_ceiling() {
    let dir = fixture("comment", &rows(), "");
    green(&lap(&dir));
    edit(&dir, "src/lib.rs", "pub fn f2", "// a note\npub fn f2");
    let out = lap(&dir);
    green(&out);
    let (steps, cases, mutants, _, _) = counts(&out);
    assert!(steps <= CEILING_C, "{}", closing(&out));
    assert!(steps > 0, "a re-keyed row ran: {}", closing(&out));
    assert_eq!((cases, mutants), (0, 0), "{}", closing(&out));
}

/// Fails by: a function edit that re-runs a row that does not read `src`, or
/// skips one that does.
#[test]
fn a_function_edit_stays_within_its_ceiling() {
    let dir = fixture("function", &rows(), "");
    green(&lap(&dir));
    edit(&dir, "src/lib.rs", "    1\n", "    1 + 0\n");
    let out = lap(&dir);
    green(&out);
    let (steps, _, _, answered, _) = counts(&out);
    assert_eq!((steps, answered), (3, 1), "{}", closing(&out));
}

/// Fails by: a `[[rule]]` field edit re-running more than `fmt`.
#[test]
fn a_config_table_edit_stays_within_its_ceiling() {
    let dir = fixture("config", &rows(), "");
    green(&lap(&dir));
    edit(
        &dir,
        "batten.toml",
        "severity = \"warn\"",
        "severity = \"deny\"",
    );
    let out = lap(&dir);
    green(&out);
    let (steps, _, _, _, _) = counts(&out);
    assert!(steps <= CEILING_E, "{}", closing(&out));
}

/// Fails by: the pin flip re-running more than `CEILING_P` (Q3; CLOUD-2983
/// tightens it to the exact p line).
#[test]
fn the_pin_flip_stays_within_its_ceiling() {
    // A `source` pin, so no lap fetches a release the fixture cannot reach.
    let (from, to) = ("0".repeat(64), "1".repeat(64));
    let dir = fixture(
        "pin",
        &rows(),
        &format!("engine = {{ source = \"{from}\" }}\n"),
    );
    green(&lap(&dir));
    edit(&dir, "batten.toml", &from, &to);
    let out = lap(&dir);
    green(&out);
    let (steps, _, _, _, _) = counts(&out);
    assert!(steps == CEILING_P, "{}", closing(&out));
}

/// Fails by: a path that returns without the closing line.
#[test]
fn the_closing_line_prints_on_every_exit_path() {
    let dir = fixture("paths", &rows(), "");
    // USAGE: no gate named, so nothing ran.
    let usage = verify(&dir, None);
    assert_eq!(usage.status.code(), Some(1), "{}", stderr(&usage));
    assert_eq!(closing(&usage), NOTHING);
    // CLEAN.
    let clean = lap(&dir);
    green(&clean);
    assert_eq!(closing(&clean), COLD);
    // REFUSED: a gate that exits 1 is a refused verify.
    let red = verify(&dir, Some("false"));
    assert_eq!(red.status.code(), Some(2), "{}", stderr(&red));
    assert!(closing(&red).starts_with("lap ran "), "{}", stdout(&red));
}

/// Fails by: a breach recorded clean, a breach read as a refused verify, or a
/// ceiling at its count that breaches (Q2).
#[test]
fn a_count_over_its_ceiling_is_red() {
    const MESSAGE: &str =
        "::error:: land: lap ceiling c exceeded: ran 2 step(s) against a ceiling of 1";
    for (limit, breached) in [(1, true), (2, false)] {
        let dir = fixture(
            &format!("breach-{limit}"),
            &breach_rows(),
            &format!("\n[lap_ceiling.c]\nsteps = {limit}\n"),
        );
        green(&lap(&dir));
        edit(&dir, "src/lib.rs", "pub fn f2", "// a note\npub fn f2");
        let sha = head(&dir);
        let out = lap(&dir);
        let (said, text, lines) = (stderr(&out), stdout(&out), record(&dir));
        if breached {
            assert_eq!(out.status.code(), Some(2), "{text}{said}");
            assert!(said.contains(MESSAGE), "{said}");
            let at = lines
                .iter()
                .position(|line| line == &format!("verify refused {sha} -"))
                .unwrap_or_else(|| panic!("no refused line: {lines:?}"));
            assert_eq!(
                lines.get(at + 1).map(String::as_str),
                Some("lap ceiling c step 2 1"),
                "{lines:?}"
            );
            assert!(
                !lines.contains(&format!("verify clean {sha} -")),
                "{lines:?}"
            );
            assert!(!text.contains("passed the configured gate"), "{text}");
            assert!(!said.contains("check run red"), "{said}");
            // A RED GATE IS A RED LAP (#1276, 11 Dec): refused before any graph
            // node went red, the lap line read `red=0`.
            let line = lap_line(&dir);
            assert!(
                line.contains(" red=1 ") && line.contains(" verdict=red "),
                "{line}"
            );
        } else {
            assert_eq!(out.status.code(), Some(0), "{text}{said}");
            assert!(!said.contains("lap ceiling"), "{said}");
            assert!(
                lines.contains(&format!("verify clean {sha} -")),
                "{lines:?}"
            );
            assert!(
                !lines.iter().any(|line| line.starts_with("lap ceiling")),
                "{lines:?}"
            );
            let line = lap_line(&dir);
            assert!(
                line.contains(" red=0 ") && line.contains(" verdict=green "),
                "{line}"
            );
        }
    }
}

/// Steps a k lap (the re-run after a lap killed while stage `s` ran) may run,
/// per stage in graph order (Q4). Measured by a held fixture lap at this tip:
/// `test` and `mutants` already re-run only the steps from `s` on; `pin` starts
/// beside `fmt`, so a lap killed in `pin` has recorded neither. CLOUD-2970 and
/// CLOUD-2979 lower each toward its target.
const CEILING_K: [(&str, u64); 4] = [("fmt", 4), ("pin", 4), ("test", 2), ("mutants", 1)];

/// The Q3 rows with the k harness wrapped round every `run` (Q4): the row
/// whose id is `$LAP_K_STAGE` starts a child in a session of its own, writes
/// that child's pid to `$LAP_K_FIFO`, and hangs; every other row is green
/// ([`staged`]).
fn k_rows() -> String {
    staged(
        &rows(),
        "setsid sh -c 'echo $$ > \\\"$LAP_K_FIFO\\\"; exec sleep 600' </dev/null >/dev/null 2>&1 & exec sleep 600",
    )
}

/// A row's `tools = [` opening with `names` declared unkeyed: since C6b a
/// unit sees only the variables its row declares, so a fixture's harness
/// variable an undeclared row reads is unset there, and its hook never fires.
fn declared_env(names: &[&str]) -> String {
    let excluded = names.iter().fold(String::new(), |mut out, name| {
        let _ = write!(out, "\"--exclude\", \"{name}\", ");
        out
    });
    let listed = names
        .iter()
        .map(|name| format!("\"{name}\""))
        .collect::<Vec<_>>()
        .join(", ");
    format!("tools = [[\"batten\", \"step\", \"env\", {excluded}\"--\", {listed}], ")
}

/// `rows` with `hook` run in place of the row whose id is `$LAP_K_STAGE`.
///
/// EACH ROW COMPARES ITS OWN ID, written into its command, and declares
/// `LAP_K_STAGE` and `LAP_K_FIFO` unkeyed (`batten step env --exclude`): since
/// C6b a unit sees only what it declares, and `BATTEN_STEP` is set for none,
/// so a row comparing `$LAP_K_STAGE` with `$BATTEN_STEP` never matched, the
/// stage never stood up, and the case waited on its fifo for good (9 Dec).
fn staged(rows: &str, hook: &str) -> String {
    rows.split_inclusive("\n\n")
        .map(|row| {
            let Some(id) = row
                .strip_prefix("[[step]]\nid = \"")
                .and_then(|rest| rest.split_once('"'))
                .map(|(id, _)| id)
            else {
                return row.to_owned();
            };
            row.replace(
                "run = [\"sh\", \"-c\", \"find",
                &format!(
                    "run = [\"sh\", \"-c\", \"if [ \\\"$LAP_K_STAGE\\\" = {id} ]; then {hook}; fi; find"
                ),
            )
            .replace("tools = [", &declared_env(&["LAP_K_STAGE", "LAP_K_FIFO"]))
        })
        .collect()
}

/// Whether `pid` names a live, unreaped process.
fn alive(pid: &str) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|body| {
        body.rfind(')')
            .and_then(|end| body[end + 1..].split_whitespace().next())
            .is_some_and(|state| state != "Z")
    })
}

/// The k case's escaped child, held by a pidfd from before the kill so a
/// reused pid is never mistaken for it. Linux only: the case returns before
/// opening one anywhere else, and the helper carries the platform gate rather
/// than the case, so the case compiles on every target.
#[cfg(target_os = "linux")]
struct Escaped(std::os::fd::OwnedFd);

#[cfg(target_os = "linux")]
impl Escaped {
    fn open(raw: i32) -> Self {
        Self(
            rustix::process::pidfd_open(
                rustix::process::Pid::from_raw(raw).expect("a pid"),
                rustix::process::PidfdFlags::empty(),
            )
            .expect("open a pidfd on the escaped child"),
        )
    }

    /// Block until the child has exited.
    fn await_gone(&self) {
        common::await_gone_fd(&self.0);
    }

    /// End the child, then wait for it.
    fn end(&self) {
        let _ = rustix::process::pidfd_send_signal(&self.0, rustix::process::Signal::KILL);
        common::await_gone_fd(&self.0);
    }
}

/// Off Linux the k case returns before it opens an [`Escaped`].
#[cfg(not(target_os = "linux"))]
struct Escaped;

#[cfg(not(target_os = "linux"))]
impl Escaped {
    fn open(_: i32) -> Self {
        unreachable!("the k case returns before this off Linux")
    }

    fn await_gone(&self) {}

    fn end(&self) {}
}

/// Fails by: a killed lap's escaped child outliving the next start on a host
/// that can make a cgroup leaf, a start that names no boundary, or a re-run
/// over its stage's ceiling (Q4). Every wait is an event, never a clock.
#[test]
fn a_lap_killed_at_each_stage_stays_within_its_ceiling() {
    if !cfg!(target_os = "linux") {
        return;
    }
    for (stage, ceiling) in CEILING_K {
        let dir = fixture(&format!("killed-{stage}"), &k_rows(), "");
        let leak = common::scratch(&format!("lap-scenarios-killed-{stage}-fifo")).join("leak");
        let _ = std::fs::remove_file(&leak);
        common::fifo(&leak);
        let gate = lap_gate();
        let mut first = common::batten();
        batten_on_path(&mut first);
        first
            .args(["land", "verify"])
            .env("LAND_VERIFY", &gate)
            .env("LAP_K_STAGE", stage)
            .env("LAP_K_FIFO", &leak)
            .env_remove("LAND_VERIFY_RECEIPT")
            .env_remove("BATTEN_TASK_PID")
            .env_remove("MISE_TASK_PGID_MANAGED")
            .env_remove("GH_REPO")
            .env_remove("CI")
            .current_dir(&dir)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        let mut child = first.spawn().expect("spawn the lap");
        // THE STAGE IS RUNNING: this read blocks until its escaped child writes.
        let pid = std::fs::read_to_string(&leak).expect("read the escaped child's pid");
        let pid = pid.trim().to_owned();
        let raw: i32 = pid.parse().expect("a pid");
        let escaped = Escaped::open(raw);
        child.kill().expect("SIGKILL the lap");
        child.wait().expect("reap the lap");
        let again = lap(&dir);
        green(&again);
        let said = stderr(&again);
        if said.contains("land: boundary cgroup") {
            escaped.await_gone();
            assert!(!alive(&pid), "{stage}: the killed lap's child still runs");
        } else {
            // THE GROUP ARM'S KNOWN GAP: only a cgroup is sure to reach the
            // escaped child, so the case ends any that is left.
            assert!(said.contains("land: boundary group"), "{stage}: {said}");
            if alive(&pid) {
                escaped.end();
            }
        }
        let (steps, cases, mutants, _, red) = counts(&again);
        assert!(steps <= ceiling, "{stage}: {}", closing(&again));
        assert_eq!(
            (cases, mutants, red),
            (0, 0, 0),
            "{stage}: {}",
            closing(&again)
        );
    }
}

/// The process tree a stopped lap's stage stands up, as a build does: the
/// stage shell, a background grandchild (a non-interactive `sh` sets its INT
/// and QUIT to ignored), a child shell with a great-grandchild under it, a
/// stubborn child ignoring every catchable signal, and a child escaped into a
/// session of its own. Each names itself in `pids`, one `<role> <pid>` per
/// line, and hands off through `sync`, so the stage says `ready` only once all
/// stand. Every wait is a fifo, never a clock.
#[cfg(target_os = "linux")]
const TREE: &str = r#"d="${LAP_K_FIFO%/*}"
synced() { while s=; read s < "$d/sync"; r=$?; [ "$r" != 0 ] && [ -z "$s" ]; do :; done; [ "$s" = x ] || { echo "broken $1 handshake: read $r, got '$s'" > "$LAP_K_FIFO"; exit 1; }; }
sleep 600 & echo "grandchild $!" >> "$d/pids"
sh -c 'sleep 600 & echo "great-grandchild $!" >> "$1/pids"; echo x > "$1/sync"; wait' sh "$d" &
echo "child-shell $!" >> "$d/pids"; synced child-shell
sh -c 'trap "" HUP INT QUIT TERM; echo "stubborn $$" >> "$1/pids"; echo x > "$1/sync"; exec sleep 600' sh "$d" &
synced stubborn
setsid sh -c 'echo "escaped $$" >> "$1/pids"; echo x > "$1/sync"; exec sleep 600' sh "$d" </dev/null >/dev/null 2>&1 &
synced escaped
echo "stage $$" >> "$d/pids"
echo ready > "$LAP_K_FIFO"
wait
"#;

/// The Q3 rows with the row whose id is `$LAP_K_STAGE` running [`TREE`] from
/// `tree`; every other row is green.
#[cfg(target_os = "linux")]
fn tree_rows(tree: &Path) -> String {
    // THE PATH IS WRITTEN IN, never `${LAP_K_FIFO%/*}`: batten expands `${…}`
    // in a row's `run` itself and refuses a form it does not know as unset.
    staged(&rows(), &format!("exec sh \\\"{}\\\"", tree.display()))
}

/// How a case stops a running land.
#[cfg(target_os = "linux")]
#[derive(Clone, Copy, Debug)]
enum Stop {
    /// The signal, sent to land itself.
    Land(rustix::process::Signal),
    /// The signal, sent to land's parent shell, which it kills.
    Parent(rustix::process::Signal),
}

/// The stops land must answer itself: `SIGTERM` to land, and its parent
/// killed (a `mise run land` stopped from above). Every forwarded signal and
/// every tree shape is proven where it is implemented, at `batten exec`
/// (`process_group::a_tree_dies_whole_on_*`); this end-to-end case proves only
/// that land's chain is wired to it, and `SIGKILL` that the next lap reaps.
#[cfg(target_os = "linux")]
const STOPS: [Stop; 3] = [
    Stop::Land(rustix::process::Signal::TERM),
    Stop::Land(rustix::process::Signal::KILL),
    Stop::Parent(rustix::process::Signal::KILL),
];

/// The roles [`TREE`] names that live in the stage's process group, and so
/// must be gone when a catchable stop ends land: all but the escaped child.
#[cfg(target_os = "linux")]
const GROUPED: [&str; 5] = [
    "stage",
    "grandchild",
    "child-shell",
    "great-grandchild",
    "stubborn",
];

/// The pid of `parent`'s one child, read from `/proc`: the `land` the shell
/// started, which `; :` keeps the shell from `exec`ing into.
#[cfg(target_os = "linux")]
fn only_child(parent: u32) -> i32 {
    std::fs::read_to_string(format!("/proc/{parent}/task/{parent}/children"))
        .expect("read the shell's children")
        .split_whitespace()
        .next()
        .expect("the shell has started land")
        .parse()
        .expect("a pid")
}

/// Send `signal` to the process `pid`.
#[cfg(target_os = "linux")]
fn send(pid: i32, signal: rustix::process::Signal) {
    rustix::process::kill_process(rustix::process::Pid::from_raw(pid).expect("a pid"), signal)
        .expect("send the signal");
}

/// Where the stop lap's land writes its stderr: beside the case's `leak` FIFO.
#[cfg(target_os = "linux")]
fn land_said(leak: &Path) -> std::path::PathBuf {
    leak.with_file_name("land.stderr")
}

/// Spawn `sh -c 'batten land lap …; :'` over `dir`, the fixture's stage keyed
/// to `leak`: the shell is the parent a [`Stop::Parent`] kills. It returns the
/// running child, never a `Command`, so the spawn's `#[expect]` is on the one
/// function that spawns (`policy/spawn-factory.rego`).
#[cfg(target_os = "linux")]
#[expect(
    clippy::disallowed_types,
    reason = "stays: the parent shell IS the case: a stop is sent to its real pid"
)]
fn spawn_land_lap_shell(dir: &Path, leak: &Path) -> std::process::Child {
    let url = dir.display().to_string();
    common::git_in(dir, &["remote", "add", "origin", &url]);
    let script = format!("{} land lap refs/heads/main; :", common::batten_exe());
    let mut shell = std::process::Command::new("sh");
    shell
        .args(["-c", &script])
        .env("LAND_VERIFY", lap_gate())
        .env("LAND_WORKFLOW", "fast-forward.yml")
        .env_remove("LAND_ENTRY_GATES")
        .env("LAP_K_STAGE", "fmt")
        .env("LAP_K_FIFO", leak)
        .env_remove("LAND_VERIFY_RECEIPT")
        .env_remove("BATTEN_TASK_PID")
        .env_remove("MISE_TASK_PGID_MANAGED")
        .env_remove("GH_REPO")
        .env_remove("CI")
        .current_dir(dir)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        // LAND'S OWN ACCOUNT IS KEPT (CLOUD-3111): a stage torn down before
        // it stood its tree up is read against what land said it did.
        .stderr(std::fs::File::create(land_said(leak)).expect("create land's stderr"));
    let bin = Path::new(common::batten_exe())
        .parent()
        .expect("the binary's directory")
        .to_path_buf();
    let inherited = std::env::var_os("PATH").unwrap_or_default();
    shell.env(
        "PATH",
        std::env::join_paths(std::iter::once(bin).chain(std::env::split_paths(&inherited)))
            .expect("join PATH"),
    );
    shell.spawn().expect("spawn the shell over land")
}

/// One stop of the matrix: stand [`TREE`] up under a running `land verify`,
/// stop it by `stop`, and assert what it left: nothing in the stage's groups
/// on a catchable stop, and nothing at all once the next lap has run.
#[cfg(target_os = "linux")]
fn stop_a_land(stop: Stop) {
    let label: String = format!("{stop:?}")
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let scratch = common::scratch(&format!("lap-scenarios-stopped-{label}-fifo"));
    let dir = fixture(
        &format!("stopped-{label}"),
        &tree_rows(&scratch.join("tree.sh")),
        "",
    );
    let leak = scratch.join("leak");
    for name in ["leak", "sync", "pids"] {
        let _ = std::fs::remove_file(scratch.join(name));
    }
    common::fifo(&leak);
    common::fifo(&scratch.join("sync"));
    std::fs::write(scratch.join("tree.sh"), TREE).expect("write the stage's tree");
    // `land lap`, NEVER `land verify` (9 Dec): the gate's `step graph run`
    // ends with any ancestor (`exec::end_with_starter`), and `verify` returns
    // on that red, so a verify case passed with land's own parent watch
    // deleted. A lap treats the red as the environment's and laps again,
    // which is the survivor a stopped `mise run land` left.
    let mut parent = spawn_land_lap_shell(&dir, &leak);
    // THE TREE STANDS: this read blocks until the stage says `ready`.
    // A LAND THAT ENDS FIRST FAILS THE CASE, never a hang (`read_hold`).
    let ready = read_hold(&leak, &parent);
    assert_eq!(
        ready.as_deref().map(str::trim),
        Some("ready"),
        "{label}: land ended before its stage stood its tree up; land said:\n{}",
        std::fs::read_to_string(land_said(&leak)).unwrap_or_default()
    );
    let tree: std::collections::BTreeMap<String, (String, Escaped)> =
        std::fs::read_to_string(scratch.join("pids"))
            .expect("read the tree's pids")
            .lines()
            .filter_map(|line| line.split_once(' '))
            .map(|(role, pid)| {
                let pid = pid.trim().to_owned();
                let fd = Escaped::open(pid.parse().expect("a pid"));
                (role.to_owned(), (pid, fd))
            })
            .collect();
    let land = only_child(parent.id());
    let land_fd = Escaped::open(land);
    // THE ESCAPED CHILD IN A LAP CGROUP is land's to end as land ends.
    let (escaped_pid, _) = tree.get("escaped").unwrap_or_else(|| {
        panic!(
            "{label}: the escaped child stood; the tree named {:?}",
            tree.keys().collect::<Vec<_>>()
        )
    });
    let in_lap = std::fs::read_to_string(format!("/proc/{escaped_pid}/cgroup"))
        .is_ok_and(|groups| groups.contains("batten-lap-"));
    let catchable = match stop {
        Stop::Land(signal) => {
            send(land, signal);
            signal != rustix::process::Signal::KILL
        }
        Stop::Parent(signal) => {
            send(i32::try_from(parent.id()).expect("a pid"), signal);
            true
        }
    };
    parent.wait().expect("reap land's parent");
    // LAND ENDS ITSELF on every stop: nothing here signals it twice.
    land_fd.await_gone();
    if catchable && in_lap {
        // NOT AT THE NEXT START (9 Dec): a stopped land's step leaders ran on
        // under init for 88 minutes, writing a trace nobody could sweep.
        assert!(
            !alive(escaped_pid),
            "{label}: land ended and left its escaped child running in its cgroup"
        );
    }
    if catchable {
        for role in GROUPED {
            let (pid, _) = tree.get(role).expect("the role stood");
            assert!(
                !alive(pid),
                "{label}: land ended and left its {role} running"
            );
        }
    }
    // THE NEXT LAP RUNS, whatever the stop left behind.
    let again = lap(&dir);
    green(&again);
    let said = stderr(&again);
    for (role, (_, pid)) in &tree {
        if said.contains("land: boundary cgroup") {
            pid.await_gone();
        } else {
            assert!(
                said.contains("land: boundary group"),
                "{label} {role}: {said}"
            );
            pid.end();
        }
    }
}

/// Fails by: any stop a build host sends leaving land running (no parent
/// watch, a swallowed signal), leaving a descendant of its stage running once
/// it has ended on a catchable stop (a forward that missed a layer, a group
/// that was not escalated past a child ignoring the signal), or leaving the
/// next lap unable to run. `SIGKILL` and the escaped child are reaped by the
/// next lap's boundary.
#[test]
fn every_stop_ends_land_and_its_stage_tree() {
    if !cfg!(target_os = "linux") {
        return;
    }
    #[cfg(target_os = "linux")]
    for stop in STOPS {
        stop_a_land(stop);
    }
}

/// Fails by: a second container whose pulled `verify` receipt does not answer
/// the head, so its gate runs, or a mirror with nothing published that is
/// answered anyway (N1). The state repository is the loopback HTTPS host the
/// receipt cases use: `BATTEN_STATE_REPO` resolves only on origin's
/// `http(s)` host (`land::receipts::remote_for`), never to a `file://` path.
#[test]
fn a_pulled_receipt_answers_a_second_container() {
    use crate::common::StateHome as _;
    use crate::receipt_publish::{
        ORIGIN_PATH, STATE_PATH, https_host, record as mint, state_repo, verb, wired_clone,
        wired_second,
    };

    for published in [true, false] {
        let case = format!("lap-b2-{published}");
        let (origin, state_git) = (state_repo(&format!("{case}-origin")), state_repo(&case));
        let host = https_host(&case, vec![(ORIGIN_PATH, origin), (STATE_PATH, state_git)]);
        let one = wired_clone(&case, &host);
        let config = std::fs::read_to_string(one.join("batten.toml")).expect("the config");
        common::write(
            &one,
            "batten.toml",
            &format!("{config}\n{}", row("fmt", &["src.rs"], "rule", &[])),
        );
        common::git_in(&one, &["commit", "-qam", "a lap step"]);
        let two = wired_second(&case, &one, &host);
        let (state_one, state_two) = (
            common::scratch(&format!("{case}-state-1")).join("state-1"),
            common::scratch(&format!("{case}-state-2")).join("state-2"),
        );
        if published {
            mint(&one, &state_one, "verify");
            let out = verb(&one, &state_one, &host, STATE_PATH, "publish");
            assert_eq!(out.status.code(), Some(0), "{out:?}");
        }
        let pulled = verb(&two, &state_two, &host, STATE_PATH, "pull");
        assert_eq!(pulled.status.code(), Some(0), "{pulled:?}");
        let gate = lap_gate();
        let mut command = common::batten();
        batten_on_path(&mut command);
        command
            .args(["land", "verify"])
            .env("LAND_VERIFY", &gate)
            .env("LAND_VERIFY_RECEIPT", "verify")
            .env(batten::session::STATE_REPO_ENV, STATE_PATH)
            .env("SSL_CERT_FILE", &host.ca)
            .env("NO_PROXY", "127.0.0.1")
            .env("no_proxy", "127.0.0.1")
            .env_remove("BATTEN_TASK_PID")
            .env_remove("GH_REPO")
            .env_remove("CI")
            .current_dir(&two);
        let out = command
            .state_dir(&state_two)
            .streamed_output()
            .expect("run batten land verify");
        green(&out);
        let passed = format!("land: {} passed the configured gate", head(&two));
        if published {
            assert!(
                stdout(&out).contains(&passed),
                "{}{}",
                stdout(&out),
                stderr(&out)
            );
            assert_eq!(closing(&out), NOTHING, "{}", stderr(&out));
        } else {
            let (steps, _, _, _, _) = counts(&out);
            assert!(steps > 0, "the mirror ran its gate: {}", closing(&out));
        }
    }
}

/// The Q3 rows, each `run` wrapped so the lap can be held at two points: a
/// row whose id is `$LAP_K_IN` hangs at its start (killed while running), and
/// a row that depends on `$LAP_K_AFTER` hangs at its start (its dependency has
/// recorded, and the row has done nothing). Each hang first writes its pid to
/// `$LAP_K_FIFO`, so the kill is an event.
#[cfg(target_os = "linux")]
fn hold_rows() -> String {
    let hang = "echo $$ > \\\"$LAP_K_FIFO\\\"; exec sleep 600";
    [
        ("fmt", &["src"][..], "rule", &[][..]),
        ("pin", &["Cargo.toml"][..], "engine", &[][..]),
        ("test", &["src", "tests"][..], "step", &["fmt"][..]),
        ("mutants", &["src", "tests"][..], "step", &["test"][..]),
    ]
    .into_iter()
    .map(|(id, inputs, config, after)| {
        let deps: String = after.iter().flat_map(|dep| [" ", dep]).collect();
        row(id, inputs, config, after)
            .replace(
                "run = [\"sh\", \"-c\", \"find",
                &format!(
                    "run = [\"sh\", \"-c\", \"if [ \\\"$LAP_K_IN\\\" = {id} ]; then {hang}; fi; \
                 case '{deps} ' in *\\\" $LAP_K_AFTER \\\"*) {hang};; esac; find"
                ),
            )
            .replace(
                "tools = [",
                &declared_env(&["LAP_K_IN", "LAP_K_AFTER", "LAP_K_FIFO"]),
            )
    })
    .collect()
}

/// Each stage's verdict in a lap's output: `ran` or `hit`, by stage id.
#[cfg(target_os = "linux")]
fn stage_verdicts(out: &Output) -> std::collections::BTreeMap<String, String> {
    format!("{}{}", stdout(out), stderr(out))
        .lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            (words.next()? == "stage").then_some(())?;
            let (id, verdict) = (words.next()?, words.next()?);
            matches!(verdict, "ran" | "hit").then(|| (id.to_owned(), verdict.to_owned()))
        })
        .collect()
}

/// The stages `stage` depends on, transitively, in the Q3 graph.
#[cfg(target_os = "linux")]
fn ancestors(stage: &str) -> &'static [&'static str] {
    match stage {
        "test" => &["fmt"],
        "mutants" => &["fmt", "test"],
        _ => &[],
    }
}

/// **A LAP KILLED WHILE A STEP RUNS RE-RUNS THAT STEP; ONE KILLED JUST AFTER
/// IT RECORDED ANSWERS IT** (CLOUD-2970, the owner's ruling of 3 Dec). For
/// each stage the lap is killed with `SIGKILL` twice over: while the stage runs, and once
/// it has recorded and before anything after it starts. After each re-run: no
/// process of the killed lap; killed-while-running runs again; killed-after-
/// record shows `hit`; every stage it depends on shows `hit`.
///
/// `pin` and `mutants` have no stage after them, so their after-record kill
/// holds the gate itself once the whole graph has recorded.
///
/// Fails by: a pass recorded only at the graph's end, so a kill after a step
/// passed runs it again; or a pass recorded before its step finished, so a
/// kill inside it answers `hit` for work never done.
#[test]
fn a_lap_killed_in_or_after_each_step_reruns_only_what_did_not_record() {
    killed_in_or_after_each_step();
}

/// Off Linux there is no pidfd to hold the killed lap by: nothing to run.
#[cfg(not(target_os = "linux"))]
fn killed_in_or_after_each_step() {}

/// The body of [`a_lap_killed_in_or_after_each_step_reruns_only_what_did_not_record`].
#[cfg(target_os = "linux")]
fn killed_in_or_after_each_step() {
    use batten::capture::StreamedChild as _;
    for stage in ["fmt", "pin", "test", "mutants"] {
        for after in [false, true] {
            let point = if after { "after" } else { "in" };
            let dir = fixture(&format!("held-{point}-{stage}"), &hold_rows(), "");
            let fifo =
                common::scratch(&format!("lap-scenarios-held-{point}-{stage}-fifo")).join("at");
            let _ = std::fs::remove_file(&fifo);
            common::fifo(&fifo);
            let terminal = after && matches!(stage, "pin" | "mutants");
            let gate = dir.join(".git").join("held-gate.sh");
            std::fs::write(
                &gate,
                format!(
                    "#!/bin/sh\n{} step graph run lap || exit $?\n\
                     if [ -n \"$LAP_K_END\" ]; then echo $$ > \"$LAP_K_FIFO\"; exec sleep 600; fi\n",
                    common::batten_exe()
                ),
            )
            .unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt as _;
                std::fs::set_permissions(&gate, std::fs::Permissions::from_mode(0o755)).unwrap();
            }
            let mut first = common::batten();
            batten_on_path(&mut first);
            first
                .args(["land", "verify"])
                .env("LAND_VERIFY", &gate)
                .env("LAP_K_FIFO", &fifo)
                .env("LAP_K_IN", if after { "" } else { stage })
                .env("LAP_K_AFTER", if after && !terminal { stage } else { "-" })
                .env("LAP_K_END", if terminal { "1" } else { "" })
                .env_remove("LAND_VERIFY_RECEIPT")
                .env_remove("BATTEN_TASK_PID")
                .env_remove("MISE_TASK_PGID_MANAGED")
                .env_remove("GH_REPO")
                .env_remove("CI")
                .current_dir(&dir)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null());
            first.stderr(std::process::Stdio::piped());
            let mut child = first.spawn().expect("spawn the lap");
            // THE HOLD IS AN EVENT, AND SO IS THE LAP'S END: a lap that exits
            // before its hold fails the case with what it said, never a hang.
            let Some(pid) = read_hold(&fifo, &child) else {
                let out = child.streamed_wait().expect("the lap's output");
                panic!(
                    "{point} {stage}: the lap ended before its hold\n{}",
                    stderr(&out)
                );
            };
            let pidfd = rustix::process::pidfd_open(
                rustix::process::Pid::from_raw(pid.parse().expect("a pid")).expect("a pid"),
                rustix::process::PidfdFlags::empty(),
            )
            .expect("a pidfd on the held process");
            child.kill().expect("SIGKILL the lap");
            child.wait().expect("reap the lap");
            let again = lap(&dir);
            green(&again);
            let said = stderr(&again);
            if said.contains("land: boundary cgroup") {
                common::await_gone_fd(&pidfd);
                assert!(
                    !alive(&pid),
                    "{point} {stage}: the killed lap's process still runs"
                );
            } else if alive(&pid) {
                // THE GROUP ARM'S KNOWN GAP, as `a_lap_killed_at_each_stage_…`.
                let _ = rustix::process::pidfd_send_signal(&pidfd, rustix::process::Signal::KILL);
                common::await_gone_fd(&pidfd);
            }
            let verdicts = stage_verdicts(&again);
            let want = if after { "hit" } else { "ran" };
            assert_eq!(
                verdicts.get(stage).map(String::as_str),
                Some(want),
                "{point} {stage}: {verdicts:?}\n{said}"
            );
            for earlier in ancestors(stage) {
                assert_eq!(
                    verdicts.get(*earlier).map(String::as_str),
                    Some("hit"),
                    "{point} {stage}: {earlier} recorded before the kill\n{verdicts:?}"
                );
            }
        }
    }
}

/// The pid the held row writes to `fifo`, or `None` when `child` exits first.
/// Waits on both, by `poll`, never a clock.
#[cfg(target_os = "linux")]
fn read_hold(fifo: &Path, child: &std::process::Child) -> Option<String> {
    use rustix::event::{PollFd, PollFlags};
    use std::io::Read as _;
    use std::os::unix::fs::OpenOptionsExt as _;
    let mut reader = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(rustix::fs::OFlags::NONBLOCK.bits().cast_signed())
        .open(fifo)
        .expect("open the hold's FIFO");
    let lap = rustix::process::pidfd_open(
        rustix::process::Pid::from_raw(i32::try_from(child.id()).expect("a pid")).expect("a pid"),
        rustix::process::PidfdFlags::empty(),
    )
    .expect("a pidfd on the lap");
    let mut said = String::new();
    loop {
        let mut chunk = [0_u8; 64];
        match reader.read(&mut chunk) {
            Ok(n) if n > 0 => {
                said.push_str(&String::from_utf8_lossy(&chunk[..n]));
                if said.ends_with('\n') {
                    return Some(said.trim().to_owned());
                }
            }
            _ => {}
        }
        let mut fds = [
            PollFd::new(&reader, PollFlags::IN),
            PollFd::new(&lap, PollFlags::IN),
        ];
        let _ = rustix::event::poll(&mut fds, None);
        if fds[1].revents().contains(PollFlags::IN) && !fds[0].revents().contains(PollFlags::IN) {
            return None;
        }
    }
}

/// One row, `id`, whose command is `run`, a JSON array's body.
fn bare_row(id: &str, run: &str) -> String {
    format!(
        "[[step]]\nid = \"{id}\"\ngroup = \"lap\"\nrun = [{run}]\ninputs = [\"src\"]\n\
         tools = [[\"batten\", \"step\", \"config\", \"--\", \"rule\"]]\n\n"
    )
}

/// The last lap's own line in the record.
fn lap_line(dir: &Path) -> String {
    let lines = record(dir);
    lines
        .iter()
        .rev()
        .find(|line| line.starts_with("lap head="))
        .cloned()
        .unwrap_or_else(|| panic!("no lap line: {lines:?}"))
}

/// THE LAP LINE COUNTS THE GRAPH'S REDS, NOT THE ONES A STEP LIVED TO REPORT
/// (10 Dec, lap on `dfc4445`: `red=4` beside seven reds that ran; the three
/// missing were two steps a stray `SIGTERM` killed and one the trace lint
/// refused). Here the step's command kills the step itself. Fails by: counting
/// only what a step pushes about its own exit.
#[test]
fn a_red_step_that_dies_unreported_is_counted() {
    let dir = fixture(
        "dies-unreported",
        &bare_row("dies", r#""sh", "-c", "kill -KILL $PPID""#),
        "",
    );
    let out = lap(&dir);
    let said = stderr(&out);
    assert!(
        said.lines()
            .any(|line| line.starts_with("step graph: red lap dies ")),
        "the premise: the graph lists it red: {said}"
    );
    let line = lap_line(&dir);
    assert!(line.contains(" red=1 "), "{line}");
}

/// A RED RUN IS A RUN: a row that ran and failed reused nothing. Fails by:
/// folding the failed run into the ledger's answered count (`reused=1 run=0`).
#[test]
fn a_step_that_ran_red_is_ledgered_as_run() {
    let dir = fixture("ran-red", &bare_row("bad", r#""false""#), "");
    let _ = lap(&dir);
    let lines = record(&dir);
    assert!(
        lines
            .iter()
            .any(|line| line.starts_with("ledger bad receipts=1 reused=0 run=1 ")),
        "{lines:?}"
    );
    assert!(lap_line(&dir).contains(" red=1 "), "{lines:?}");
}
