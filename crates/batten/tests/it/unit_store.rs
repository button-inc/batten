//! The unit store end to end (CLOUD-2979): step receipts are rows of one
//! store in the common git dir, kept until the commit they were written at
//! lands, and never evicted by count.

use crate::common;
use crate::step_receipt::Repo;

/// Whether a `step` row is a receipt, keyed `<step> 0x00 <content key>`, and
/// not a per-checkout slot, whose content part names its family and checkout.
pub(crate) fn is_receipt(key: &[u8]) -> bool {
    key.split(|byte| *byte == 0)
        .nth(1)
        .is_some_and(|rest| !rest.contains(&b'@'))
}

/// How many steps hold a pass slot in the repository at `dir`.
pub(crate) fn step_passes(dir: &std::path::Path) -> usize {
    let path = dir.join(".git/batten-records/units.redb");
    let Ok(units) = batten_facts::unit_store::open(&path) else {
        return 0;
    };
    units
        .scan(batten_facts::unit_store::STEP)
        .unwrap()
        .into_iter()
        .filter(|row| {
            row.key
                .split(|byte| *byte == 0)
                .nth(1)
                .is_some_and(|rest| rest.starts_with(b"step-passes#"))
        })
        .count()
}

/// The commits the fixture's `step` table holds records at, sorted.
fn recorded_at(repo: &Repo) -> Vec<String> {
    let path = repo.dir.join(".git/batten-records/units.redb");
    let Ok(units) = batten_facts::unit_store::open(&path) else {
        return Vec::new();
    };
    let mut commits: Vec<String> = units
        .scan(batten_facts::unit_store::STEP)
        .unwrap()
        .into_iter()
        .filter(|row| is_receipt(&row.key))
        .map(|row| row.commit)
        .collect();
    commits.sort();
    commits
}

/// The commit checked out in `dir`.
fn head(dir: &std::path::Path) -> String {
    crate::common::head(dir).trim().to_owned()
}

// RETENTION IS ONE RULE, NEVER A COUNT: thirty-two was the cap, and the
// thirty-third receipt pushed the first out.
#[test]
fn the_thirty_third_receipt_of_a_step_does_not_evict_the_first() {
    let repo = Repo::new("unit-store-33");
    for n in 0..33 {
        repo.stage(&format!("input {n}\n"));
        repo.pass_once();
    }
    assert_eq!(repo.receipts().len(), 33);
    repo.stage("input 0\n");
    assert_eq!(repo.check(&["mystep"]), "hit", "the first receipt stands");
}

// THE STORE IS THE COMMON GIT DIR'S: a lap in a worktree reads what the main
// checkout recorded, where per-worktree receipts made it a miss.
#[test]
fn a_worktree_reads_the_main_checkouts_step_record() {
    let repo = Repo::new("unit-store-worktree");
    repo.pass_once();
    let tree = repo.dir.with_extension("tree");
    let _ = std::fs::remove_dir_all(&tree);
    common::git_in(
        &repo.dir,
        &["worktree", "add", "-q", "--detach", tree.to_str().unwrap()],
    );
    copy_bin(&repo.dir, &tree);
    let linked = Repo { dir: tree };
    assert_eq!(linked.check(&["mystep"]), "hit");
}

/// The fixture's untracked `bin/` stubs, into the worktree at `to`.
fn copy_bin(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to.join("bin")).unwrap();
    for entry in std::fs::read_dir(from.join("bin")).unwrap() {
        let path = entry.unwrap().path();
        std::fs::copy(&path, to.join("bin").join(path.file_name().unwrap())).unwrap();
    }
}

// A LANDED RECORD SURVIVES (CLOUD-2979): "We merge by fast forward so once a
// branch is merged its receipts are valid on main." A step run after the trunk
// takes the record's commit keeps it; only retention by step and branch frees.
#[test]
fn a_landed_record_survives_a_step_run() {
    let repo = Repo::new("unit-store-prune");
    let config = batten::fsio::stream::source_text(repo.dir.join("batten.toml")).unwrap();
    let config = config.replacen(
        "version = 1\n",
        "version = 1\nmust_land_on = \"origin/main\"\n",
        1,
    );
    common::write(&repo.dir, "batten.toml", &config);
    common::git_in(&repo.dir, &["commit", "-qam", "trunk declared"]);
    let recorded = head(&repo.dir);
    repo.pass_once();
    assert_eq!(recorded_at(&repo), vec![recorded.clone()]);
    common::write(&repo.dir, "later.txt", "later\n");
    common::git_in(&repo.dir, &["add", "later.txt"]);
    common::git_in(&repo.dir, &["commit", "-qm", "later"]);
    let tip = head(&repo.dir);
    crate::common::set_ref(&repo.dir, "refs/remotes/origin/main", &tip);
    let out = repo.run_step(&["mystep"], &["ok"], &[]);
    assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
    assert!(
        recorded_at(&repo).contains(&recorded),
        "the landed record survives: {:?}",
        recorded_at(&repo)
    );
}

// A STORE THAT WILL NOT OPEN NEVER STOPS THE ADVISORY PULL (CLOUD-2997): its
// exit is the one a readable store gives, and no prune is attempted, since no
// record is pruned at landing (CLOUD-2979).
#[test]
fn an_unopenable_store_never_stops_the_advisory_pull() {
    let repo = Repo::new("unit-store-unopenable");
    let store = repo.dir.join(".git/batten-records/units.redb");
    let _ = std::fs::remove_file(&store);
    std::fs::create_dir_all(&store).unwrap();
    let out = repo.batten(&["receipt", "pull", "--advisory"], &[]);
    assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
    let stdout = String::from_utf8_lossy(&out.stdout);
    let skipped = stdout
        .lines()
        .filter(|line| line.starts_with("prune skipped:"))
        .count();
    assert_eq!(skipped, 0, "{stdout}");
}

// AN OLD LAYOUT IS NEVER READ: a receipt left as a file under the retired
// `step-receipts/` directory answers nothing, and the step records its row.
#[test]
fn an_old_directory_layout_is_ignored_and_repopulated() {
    let repo = Repo::new("unit-store-old-layout");
    let old = repo.dir.join(".git/batten-records/step-receipts/group");
    std::fs::create_dir_all(&old).unwrap();
    std::fs::write(old.join("key"), "2026-01-01T00:00:00Z deadbeef\n").unwrap();
    repo.pass_once();
    assert_eq!(repo.receipts().len(), 1, "the row is written");
    assert_eq!(repo.check(&["mystep"]), "hit");
}

// ONE ROW PER FINISHED CASE, NO FILE: after a sweep the reach directory holds
// no case directory and no `witness/` directory, only its store and the
// files the whole record keeps (`tree`, `listed`, `sealed`).
#[test]
fn the_reach_store_writes_no_file_per_case() {
    use batten::mutate::{schema, stable};
    // WHAT THE RECORDER DOES AT EACH CASE'S EXIT, in-process: the case
    // spools into its directory, which [`schema::pack_record`] moves into
    // one row; a witness is kept as a row too ([`stable::keep`]).
    let reach = common::scratch("unit-store-reach").join("reach");
    for case in ["adds", "compares", "triples"] {
        let dir = reach.join(case);
        common::write(&dir, "case", &format!("tests::{case}\tfix"));
        common::write(&dir, "done", "0");
        schema::pack_record(&batten_facts::unit_store::OnDisk, &dir)
            .expect("pack the finished case");
    }
    stable::keep(
        &batten_facts::unit_store::OnDisk,
        &reach,
        &(String::from("tests::adds"), String::from("fix")),
        &[String::from("d0")].into(),
    )
    .expect("keep a witness");
    assert_eq!(
        schema::passed_count(&batten_facts::unit_store::OnDisk, &reach),
        3,
        "the premise: the sweep recorded cases"
    );
    let dirs: Vec<_> = std::fs::read_dir(&reach)
        .unwrap()
        .flatten()
        .filter(|entry| entry.path().is_dir())
        .map(|entry| entry.file_name())
        .collect();
    assert!(
        dirs.is_empty(),
        "no directory per case or witness: {dirs:?}"
    );
}

/// A sweep's verdict journal is kept in the run's unit stores, never in a
/// process-wide store on the disk (AU31): written and read back through an
/// in-memory set, it is whole, and the state directory holds no store file.
/// Fails by: an opener that reaches the disk's store instead of the run's (the
/// in-memory set then reads back nothing, or a file appears).
#[test]
fn a_verdict_journal_lands_only_in_the_runs_stores() {
    let state = std::path::Path::new("/memory/mutate/schema");
    let verdicts = state.join("verdicts");
    let stores = batten_facts::unit_store::InMemory::default();
    batten::mutate::schema::journal(&stores, &verdicts, "k1\tcaught\tm1\nk2\tmissed\tm2\n")
        .expect("the journal is written");
    let text = batten::mutate::schema::journal_text(&stores, &verdicts);
    assert!(
        text.contains("k1\tcaught\tm1\n") && text.contains("k2\tmissed\tm2\n"),
        "both lines read back from the run's stores: {text:?}"
    );
    assert!(
        batten::mutate::schema::journal_text(
            &batten_facts::unit_store::InMemory::default(),
            &verdicts
        )
        .is_empty(),
        "another run's stores hold nothing"
    );
    assert!(!state.exists(), "nothing reached the disk");
}
