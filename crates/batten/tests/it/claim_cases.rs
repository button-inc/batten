//! `batten claim check` in process, through `ClaimSite` (CLOUD-1121, CLOUD-2697).
//!
//! The pull-time gate's decision table, ported from `tests/claim-check.bats`
//! when CLOUD-1059 made editing a shell rule refusable.
//!
//! **The board's Todo → In Progress transition is publish-side only.** Measured:
//! a commit carrying a key moved nothing; the row went In Progress eight seconds
//! after the pull request was opened and ~105 seconds after that push. So the
//! automation issues a RECEIPT for work already written and structurally cannot
//! act as a claim — at pull time nothing has been pushed, so no key can travel.
//! What that costs, measured rather than hypothesised: CLOUD-49 went In Progress
//! at 04:29:34, a second session started writing it six minutes later, and the
//! result was thrown away. The board carried the claim the whole time.
//!
//! # TWO QUESTIONS, AND CONFLATING THEM IS HOW THE HOLE SHIPPED
//!
//! The competitor rules detect SOMEBODY ELSE and every one reads clear when
//! nobody else is involved, so all three are blind by construction to a sole
//! agent moving too fast. The sequence rules answer the other question — was this
//! story refined before the session implementing it. `--takeover` clears the
//! first set and never the second (CLOUD-816): they shared a counter once, so a
//! flag documented for "the competitor is this branch" also cleared the whole of
//! CLOUD-431.
//!
//! # THE EXIT CODES MOVED, ALL OF THEM, AND IT IS ONE DECISION RATHER THAN 76
//!
//! The shell answered `1` for a refusal and `2` for could-not-look. This verb
//! answers the crate's one table: `2` is the policy verdict everywhere and `1` is
//! a usage error, which is what could-not-look is. Non-negotiable rule 5 admits
//! no per-verb exception. The arms below stay CARRIED because the predicate is
//! identical in every one — the same payloads are refused, the same gaps are
//! gaps — and stating the remapping once here beats burying it in 76 entries.
//!
//! # RETIREMENT LEDGER, PER PATH — what `shell retire partial` reads
//!
// carried: mise-tasks/claim-check.sh crates/batten/src/claim.rs kind:verb crates/batten/src/claim_cases.rs
// carried: tests/claim-check.bats crates/batten/src/claim.rs kind:verb crates/batten/src/claim_cases.rs
//!
//! # RETIREMENT LEDGER — `tests/claim-check.bats`, 76 cases
//!
//! CARRIED — the property survives, proved here against the engine.
//!
// carried: "a Todo issue with nobody on it is pullable" crates/batten/src/claim_cases.rs
// carried: "the pullable message says to claim it, because the automation will not" crates/batten/src/claim_cases.rs
// carried: "an issue already In Progress is not pullable" crates/batten/src/claim_cases.rs
// carried: "In Review and Done are not pullable either" crates/batten/src/claim_cases.rs
// carried: "a Todo issue someone has already assigned is flagged" crates/batten/src/claim_cases.rs
// carried: "a Todo issue with a PR already attached is flagged, with the PR number" crates/batten/src/claim_cases.rs
// carried: "a non-PR attachment is not a claim" crates/batten/src/claim_cases.rs
// carried: "output is pointer-only — the issue id and the rule, never a body" crates/batten/src/claim_cases.rs
// carried: "a set of issues is judged as a set, and one bad apple blocks" crates/batten/src/claim_cases.rs
// carried: "a JSON array is accepted as well as a stream, matching graph-check" crates/batten/src/claim_cases.rs
// carried: "unreadable stdin is exit 2, distinct from a failing check" crates/batten/src/claim_cases.rs
// carried: "empty stdin is exit 2, not a silent pass" crates/batten/src/claim_cases.rs
// carried: "a payload missing status is unreadable rather than assumed Todo" crates/batten/src/claim_cases.rs
// carried: "not-todo, assigned and has-pr are each reachable on a payload with no description" crates/batten/src/claim_cases.rs
// carried: "a bodyless payload nothing else refuses is exit 2 naming description, never a pass" crates/batten/src/claim_cases.rs
// carried: "the pullable path mints a receipt for the current branch" crates/batten/src/claim_cases.rs
// carried: "a NOT-pullable issue mints nothing — the receipt is the claim, not the attempt" crates/batten/src/claim_cases.rs
// carried: "the id list stays line 1 with a clause recorded" crates/batten/src/claim_cases.rs
// carried: "unreadable stdin mints nothing either" crates/batten/src/claim_cases.rs
// carried: "outside a checkout the verdict still stands — the receipt is a side effect" crates/batten/src/claim_cases.rs
// carried: "THE INCIDENT REPLAY: an issue refined inside this session is refused at the claim" crates/batten/src/claim_cases.rs
// carried: "the legitimate path is not prompted, delayed or refused" crates/batten/src/claim_cases.rs
// carried: "a block ready-lint refuses mints no receipt" crates/batten/src/claim_cases.rs
// carried: "the refusal is pointer-only — the rule id, never the block it read" crates/batten/src/claim_cases.rs
// carried: "CLOUD-597 REPLAY: a row whose updatedAt moved but whose BODY did not is pullable" crates/batten/src/claim_cases.rs
// carried: "CLOUD-615 REPLAY: a body rewritten under this clone is refused even when the stamp is NEWER" crates/batten/src/claim_cases.rs
// carried: "a receipt minted the way the engine mints it is accepted" crates/batten/src/claim_cases.rs
// carried: "the baseline refusal is pointer-only — never a line of the body it compared" crates/batten/src/claim_cases.rs
// carried: "a missing session stamp REFUSES rather than passing" crates/batten/src/claim_cases.rs
// carried: "A DELETED READ RECEIPT IS A REFUSAL, never a fall-through to the clock" crates/batten/src/claim_cases.rs
// carried: "the refusal names its remedy, and it is one command over the payload in hand" crates/batten/src/claim_cases.rs
// carried: "a HOLLOW receipt is absence, not a weaker yes" crates/batten/src/claim_cases.rs
// carried: "OUTSIDE a checkout the question stays not-applicable, exactly as the stamp does" crates/batten/src/claim_cases.rs
// carried: "a receipt store this process cannot read is exit 2 — could not look, not absent" crates/batten/src/claim_cases.rs
// carried: "the bypass clears the absent baseline too, and says so in the receipt" crates/batten/src/claim_cases.rs
// carried: "--takeover does NOT clear an absent baseline" crates/batten/src/claim_cases.rs
// carried: "the bypass mints a receipt in BOTH refused cases, and says so" crates/batten/src/claim_cases.rs
// carried: "the receipt records the verdict and the revision it was taken against" crates/batten/src/claim_cases.rs
// carried: "the receipt records the origin/main it was claimed against" crates/batten/src/claim_cases.rs
// carried: "a bypassed claim says so IN the receipt, not only on stderr" crates/batten/src/claim_cases.rs
// carried: "an occupied issue is refused when no takeover is asked for" crates/batten/src/claim_cases.rs
// carried: "THE TAKEOVER: an occupied issue is claimable deliberately, and mints a receipt" crates/batten/src/claim_cases.rs
// carried: "a takeover receipt NAMES the refusals it overrode, never a bare flag" crates/batten/src/claim_cases.rs
// carried: "a clean claim records no takeover line" crates/batten/src/claim_cases.rs
// carried: "a sequence refusal is NOT cleared by --takeover" crates/batten/src/claim_cases.rs
// carried: "the sequence refusal names the bypass, not the takeover" crates/batten/src/claim_cases.rs
// carried: "the bypass DOES clear a sequence refusal, so the two hatches stay distinct" crates/batten/src/claim_cases.rs
// carried: "narrowing the takeover does not break it: a competitor refusal still clears" crates/batten/src/claim_cases.rs
// carried: "the takeover does not silence the refusals — they are still reported" crates/batten/src/claim_cases.rs
// carried: "CLOUD-520 clause a — a MERGED pull request is a predecessor, not a competitor" crates/batten/src/claim_cases.rs
// carried: "CLOUD-520 clause a — the SAME payload without the state still refuses" crates/batten/src/claim_cases.rs
// carried: "CLOUD-520 clause b — a CLOSED unmerged pull request does not refuse either" crates/batten/src/claim_cases.rs
// carried: "CLOUD-520 clause b — the merged BOOLEAN alone is enough, without a state string" crates/batten/src/claim_cases.rs
// carried: "CLOUD-520 clause c — an OPEN pull request still refuses — the rule is not deleted" crates/batten/src/claim_cases.rs
// carried: "CLOUD-520 clause d — a malformed state refuses rather than reading as merged" crates/batten/src/claim_cases.rs
// carried: "CLOUD-520 clause d — the state is read case-insensitively, as the API spells it" crates/batten/src/claim_cases.rs
// carried: "CLOUD-520 clause e — a non-PR attachment carrying a state is still ignored" crates/batten/src/claim_cases.rs
// carried: "CLOUD-520 remedy — the refusal names the remedy, not merely the refusal" crates/batten/src/claim_cases.rs
// carried: "the minted receipt records the branch it was minted for" crates/batten/src/claim_cases.rs
// carried: "A RENAMED BRANCH RECOVERS ITS CLAIM WITH --adopt" crates/batten/src/claim_cases.rs
// carried: "WITHOUT --adopt the rename is still unrecovered — the recovery is opt-in" crates/batten/src/claim_cases.rs
// carried: "the adoption is recorded, never silent" crates/batten/src/claim_cases.rs
// carried: "a receipt whose branch still exists is not adopted" crates/batten/src/claim_cases.rs
// carried: "adopting onto a branch that already has a receipt is refused" crates/batten/src/claim_cases.rs
// carried: "a receipt with no branch line is not adoptable, never grandfathered" crates/batten/src/claim_cases.rs
// carried: "two orphans refuse and name both rather than guessing" crates/batten/src/claim_cases.rs
// carried: "--adopt-from picks one when two orphans are present" crates/batten/src/claim_cases.rs
// carried: "a detached HEAD has no name to adopt onto" crates/batten/src/claim_cases.rs
// carried: "THE TAKEOVER AS A FLAG: reachable where an env-var bypass is classified" crates/batten/src/claim_cases.rs
// carried: "an unknown flag is a usage error, not a silent pull" crates/batten/src/claim_cases.rs
// carried: "--adopt-from with no value is refused, and does not hang" crates/batten/src/claim_cases.rs
// carried: "--adopt-from with an empty value is refused rather than silently defaulted" crates/batten/src/claim_cases.rs
//!
//! SUBSUMED — the plumbing became the engine's, which is what a migration should
//! produce. The base-absence case is here rather than above because this
//! checkout's own ref resolution answers for `origin/main` even where no remote
//! is configured, so the fixture that would discriminate cannot be built from a
//! git repository — the `-` is `claim::mint`'s own default and is unit-tested
//! there, and the compiled tier asserts the weaker property that survives: the
//! line is always present.
//!
// subsumed: "a clone with no origin/main records the base as absent, never as agreement" crates/batten/src/claim.rs kind:verb
// subsumed: "a groomed Weakens clause reaches the receipt as a pointer" crates/batten/src/recorder.rs kind:mechanism
// subsumed: "a body with no Weakens clause records no admission" crates/batten/src/recorder.rs kind:mechanism
//!
//! CHANGED — the two environment variables are GONE rather than ported, and this
//! is the same decision CLOUD-1051 made for the filing gate's pair: a knowable
//! string anyone can spend without articulating anything is not an override, and
//! the flag half already carried the whole decision. `BATTEN_CLAIM_TAKEOVER` and
//! `BATTEN_CLAIM_CHECK_BYPASS` are `--takeover` and `--bypass-sequence`.
//!
// changed: "the flag and the env var record the identical line" crates/batten/src/claim_cases.rs the env var is gone rather than ported, so there is no second spelling for a receipt to record identically and the case describes a pair that no longer exists

// Panicking on setup failure is the idiomatic way for a test to fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

/// Where a moved case keeps its files: `/dev/shm` when it is a directory,
/// else the platform temp dir (as `claim::tests::scratch_base`).
fn scratch_base() -> std::path::PathBuf {
    let shm = std::path::Path::new("/dev/shm");
    if shm.is_dir() {
        shm.to_path_buf()
    } else {
        crate::common::outside_tmp()
    }
}

mod claim {
    use anyhow::Result;
    use batten::{
        ClaimMode, ClaimSite, ExitCode, Mode, UsageError, claim_check_on, claim_issues, cli,
        fast_forward,
    };
    use std::path::{Path, PathBuf};

    /// What one invocation answered: the exit code and both channels.
    struct Ran {
        code: i32,
        out: String,
        err: String,
    }

    /// A clone `claim check` runs in, as the [`ClaimSite`] facts it reads: a
    /// checkout on `feature/claim` whose workspace version the §6 arrows read,
    /// with its receipt store on tmpfs.
    struct Clone {
        dir: PathBuf,
        branch: Option<String>,
        log: String,
        base: String,
        live: Vec<String>,
        checkout: bool,
        /// The grammar the readiness rule judges with: [`MINIMAL`] unless a
        /// case is the committed grammar's end-to-end proof.
        grammar: &'static batten::ready::Grammar,
    }

    impl ClaimSite for Clone {
        fn branch_log(&self) -> Option<String> {
            Some(self.log.clone())
        }
        fn branch(&self) -> Result<Option<String>> {
            Ok(self.branch.clone())
        }
        fn branch_exists(&self, name: &str) -> bool {
            self.branch.as_deref() == Some(name) || self.live.iter().any(|live| live == name)
        }
        fn pull_request(&self, _: &str) -> (fast_forward::Lookup, Option<String>) {
            (fast_forward::Lookup::None, None)
        }
        fn receipts(&self) -> Option<PathBuf> {
            self.checkout.then(|| self.store())
        }
        fn base(&self) -> Result<String> {
            Ok(self.base.clone())
        }
        fn root(&self) -> &Path {
            &self.dir
        }
    }

    impl Clone {
        fn new(name: &str) -> Self {
            let dir = super::scratch_base()
                .join(format!("batten-claim-cases-{}", std::process::id()))
                .join(name);
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(
                dir.join("Cargo.toml"),
                "[workspace.package]\nversion = \"0.0.125\"\n\n[workspace.dependencies]\nserde = \"1\"\n",
            )
            .unwrap();
            Self {
                dir,
                branch: Some("feature/claim".to_owned()),
                log: String::new(),
                base: "0123456789abcdef0123456789abcdef01234567".to_owned(),
                live: Vec::new(),
                checkout: true,
                grammar: &MINIMAL,
            }
        }

        /// The out-of-tree receipt store this checkout keys its claims under.
        fn store(&self) -> PathBuf {
            self.dir.join(".git").join("batten-receipts")
        }

        /// Write the session boundary the `SessionStart` hook writes first.
        fn stamp(&self) {
            std::fs::create_dir_all(self.store()).unwrap();
            std::fs::write(self.store().join("session-start"), "").unwrap();
        }

        /// Mint the read receipt **the way the engine mints it**: the git blob id
        /// of the description EXACTLY as the tracker returned it (CLOUD-1121).
        fn read_receipt(&self, id: &str, description: &str) {
            std::fs::create_dir_all(self.store()).unwrap();
            let digest = batten::git::blob_id(description).unwrap();
            std::fs::write(
                self.store().join(format!("issue-read.{id}")),
                format!("issue-read {id} - {digest}\n"),
            )
            .unwrap();
        }

        /// A claim receipt minted under `branch`, left behind by a rename.
        fn strand(&self, branch: &str) {
            std::fs::create_dir_all(self.store()).unwrap();
            std::fs::write(
                self.store().join(format!("claim.{}", branch.replace('/', "-"))),
                format!(
                    "CLOUD-1\nready-lint pass\nclaimed-at 2026-08-01T00:00:00Z\nbase -\nbranch {branch}\n"
                ),
            )
            .unwrap();
        }

        /// The claim receipt this branch's pull would mint.
        fn claim_receipt(&self) -> Option<String> {
            batten::fsio::stream::source_text(self.store().join("claim.feature-claim")).ok()
        }

        fn check(&self, payload: &batten_facts::json::Value, flags: &[&str]) -> Ran {
            self.run(flags, &payload.to_string())
        }

        /// `batten claim check <flags>` with `stdin`, parsed by the real argv
        /// parser and answered by the verb's own path over this clone.
        fn run(&self, flags: &[&str], stdin: &str) -> Ran {
            // A BARE `claim check` IS ITS DEFAULTS, so the parser is spent only
            // where a flag is: its first build is ~0.6 ms of a 10 ms budget, and
            // every case that passes a flag — the arity slips among them — still
            // goes through the real argv parser.
            let (takeover, bypass_sequence, adopt, adopt_from, json) = if flags.is_empty() {
                (false, false, false, None, false)
            } else {
                let argv: Vec<std::ffi::OsString> = ["batten", "claim", "check"]
                    .iter()
                    .chain(flags)
                    .map(std::ffi::OsString::from)
                    .collect();
                let parsed = match cli::try_parse(
                    &batten_ambient::host::HostEnv::default().sealed(),
                    &cli::Followed::decided(),
                    &argv,
                ) {
                    Ok(parsed) => parsed,
                    Err(refused) => {
                        return Ran {
                            code: ExitCode::Usage.code(),
                            out: String::new(),
                            err: refused.to_string(),
                        };
                    }
                };
                let Some(cli::Command::Claim {
                    command:
                        cli::ClaimCommand::Check {
                            takeover,
                            bypass_sequence,
                            adopt,
                            adopt_from,
                            json,
                            ..
                        },
                }) = parsed.command
                else {
                    panic!("`claim check` parses as itself");
                };
                (takeover, bypass_sequence, adopt, adopt_from, json)
            };
            let request = batten::claim::Request {
                takeover,
                bypass_sequence,
                own_pr: None,
                branch_keys: Vec::new(),
            };
            let (mut out, mut err) = (Vec::new(), Vec::new());
            let answered = claim_check_on(
                &batten::loader::config::ParseCache::off(),
                self,
                self.grammar,
                &columns(),
                &request,
                ClaimMode {
                    adopt,
                    adopt_from: adopt_from.as_deref(),
                    json,
                },
                &mut || claim_issues(stdin),
                Mode::default(),
                &mut out,
                &mut err,
            );
            let code = match answered {
                Ok(code) => code.code(),
                Err(failure) => {
                    err.extend_from_slice(format!("{failure:#}").as_bytes());
                    if failure.downcast_ref::<UsageError>().is_some() {
                        ExitCode::Usage.code()
                    } else {
                        ExitCode::Internal.code()
                    }
                }
            };
            Ran {
                code,
                out: String::from_utf8(out).unwrap(),
                err: String::from_utf8(err).unwrap(),
            }
        }

        fn adopt(&self, flags: &[&str]) -> Ran {
            self.run(flags, "")
        }
    }

    impl Drop for Clone {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    /// The committed grammar, once per process: each row builds on first use,
    /// and a case judging several payloads pays for it once. One case judges
    /// with it end to end ([`a_todo_issue_with_nobody_on_it_is_pullable_and_the_message_says_to_claim_it`]);
    /// the readiness rule's own cases in `ready` cover the rows themselves.
    static GRAMMAR: std::sync::LazyLock<batten::ready::Grammar> = std::sync::LazyLock::new(|| {
        batten::ready::Grammar::resolve_lazily(&crate::common::committed_patterns())
            .expect("the grammar")
    });

    /// EVERY OTHER PULL CASE JUDGES WITH THIS (CLOUD-3122): the committed
    /// table's ids, each a plain expression that reads these cases' three bodies
    /// as the committed row does. A case's process compiled the committed rows a
    /// body reaches on its first lint, which put the pull cases at the 10 ms
    /// edge; these compile in microseconds. The pull DECISION is these cases'
    /// subject, never the grammar's spelling.
    static MINIMAL: std::sync::LazyLock<batten::ready::Grammar> = std::sync::LazyLock::new(|| {
        let rows = [
            ("ready-opener", r"^\*\*Refinement"),
            ("ready-parent-opener", r"^## Refinement gate"),
            ("ready-legacy-opener", r"^\*\*Definition of Ready"),
            ("clause-label", r"^\* \*\*[^*]*\(§[0-9]+\)"),
            ("ready-open-questions", r"open questions blocking ready"),
            ("ready-legacy-clause-notation", r"\(clause [0-9]+\)"),
            ("ready-bump-label", r"Commit / bump \(§6\)"),
            ("ready-commit-type", r"`(ci|feat|fix)`"),
            ("ready-bump-token", r"major|minor|patch|no bump"),
            ("ready-break-denial", r"non-breaking"),
            ("ready-break-qualified", r"non-breaking for"),
            ("ready-gate-intro", r"\[\[rule\]\]"),
            ("ready-gate-intro-line", r"\[\[rule\]\]"),
            ("ready-deny-severity", r"severity = .deny"),
            ("ready-replay-named", r"replay"),
            ("ready-replay-count", r"would-fire"),
            ("ready-defer-verb", r"deferred to"),
            ("ready-closing-verb", r"(closes|fixes):?$"),
            ("ready-closing-negation", r"not$"),
            ("ready-issue-mention-markup", r"</?issue>"),
        ]
        .map(|(id, regex)| batten::pattern::NamedPattern {
            id: id.to_owned(),
            regex: regex.to_owned(),
        });
        // The tracker key is the consumer's, so it is read by id from the
        // committed table and never restated in the core (rule 1).
        let issue_key = crate::common::committed_patterns()
            .into_iter()
            .find(|row| row.id == "ready-issue-key")
            .expect("the committed table declares the issue key");
        let rows: Vec<_> = rows.into_iter().chain([issue_key]).collect();
        batten::ready::Grammar::resolve_lazily(&rows).expect("the minimal grammar")
    });

    /// The committed board's columns.
    fn columns() -> batten::board::Columns {
        batten::board::Columns {
            ready: Some("Todo".to_owned()),
            in_progress: Some("In Progress".to_owned()),
            review: Some("In Review".to_owned()),
            started: vec![
                "In Progress".to_owned(),
                "In Review".to_owned(),
                "Done".to_owned(),
            ],
        }
    }

    /// A body that passes the readiness rule, so the sequence rules decide.
    fn refined_body() -> String {
        "**Refinement — Ready (a summary)**\n\n\
         * **Source of truth (§1).** One authoritative artifact.\n\
         * **Commit / bump (§6).** `ci` → **no bump**.\n"
            .to_owned()
    }

    /// A `get_issue` payload.
    fn issue(id: &str, status: &str) -> batten_facts::json::Value {
        batten_facts::json::json!({
            "id": id,
            "status": status,
            "description": refined_body(),
            "updatedAt": "2026-08-01T00:00:00Z",
        })
    }

    /// A clone whose session stamp and read baseline both agree with the body:
    /// the legitimate path, where only the competitor rules can say anything.
    fn ready_to_pull(name: &str) -> (Clone, batten_facts::json::Value) {
        let clone = Clone::new(name);
        clone.stamp();
        clone.read_receipt("CLOUD-1", &refined_body());
        (clone, issue("CLOUD-1", "Todo"))
    }

    // -----------------------------------------------------------------------
    // Two sessions on one branch (CLOUD-2697).
    // -----------------------------------------------------------------------

    /// CLOUD-2697, the owner's ruling of 2026-12-11: two sessions on one branch
    /// are one claimant. A row the first session moved and was assigned is
    /// pulled by the second WITHOUT `--takeover` once the branch's commits name
    /// it, and a branch whose commits name another row is still refused. Fails
    /// by: the branch log never reaching `branch_keys` in `with_own_pr`, where
    /// the sibling is refused `not-todo` — the refusal that forced `--takeover`.
    #[test]
    fn a_second_session_on_the_branch_claims_a_row_the_first_moved_without_takeover() {
        let (mut clone, _) = ready_to_pull("sibling");
        let mut moved = issue("CLOUD-1", "In Progress");
        moved["assignee"] = batten_facts::json::json!("the shared tracker identity");
        clone.log = "feat: another row's work (CLOUD-2)\n".to_owned();
        let rival = clone.check(&moved, &[]);
        assert_eq!(rival.code, 2, "{}", rival.err);
        assert!(rival.err.contains("not-todo"), "{}", rival.err);
        clone.log = "feat: the first session's work (CLOUD-1)\n".to_owned();
        let sibling = clone.check(&moved, &[]);
        assert_eq!(sibling.code, 0, "{}", sibling.err);
        let receipt = clone.claim_receipt().expect("the sibling mints a receipt");
        assert!(!receipt.contains("takeover"), "{receipt}");
    }

    // -----------------------------------------------------------------------
    // The competitor rules.
    // -----------------------------------------------------------------------

    #[test]
    fn a_todo_issue_with_nobody_on_it_is_pullable_and_the_message_says_to_claim_it() {
        // The message is part of the gate rather than decoration: the tracker's
        // automation fires on the PR event, which is the END of the work, so a
        // reader who takes silence for "it will be claimed for me" has read it
        // wrong.
        // THE ONE CASE ON THE COMMITTED GRAMMAR, end to end (CLOUD-3122): every
        // other pull case judges with [`MINIMAL`].
        let (mut clone, payload) = ready_to_pull("pullable");
        clone.grammar = &GRAMMAR;
        let ran = clone.check(&payload, &[]);
        assert_eq!(ran.code, 0, "{}", ran.err);
        assert!(ran.out.contains("pullable"), "{}", ran.out);
        assert!(ran.out.contains("Todo -> In Progress"), "{}", ran.out);
        assert!(ran.out.contains("automation"), "{}", ran.out);
    }

    #[test]
    fn a_status_that_is_not_todo_is_not_pullable() {
        let (clone, _) = ready_to_pull("not-todo");
        for status in ["In Progress", "In Review", "Done"] {
            let ran = clone.check(&issue("CLOUD-1", status), &[]);
            assert_eq!(ran.code, 2, "{status}");
            assert!(
                ran.err.contains(&format!("not-todo (in {status})")),
                "{}",
                ran.err
            );
        }
    }

    #[test]
    fn a_todo_issue_someone_has_already_assigned_is_flagged() {
        // `assigned` deliberately does NOT say "assigned to someone else",
        // because in this workspace it cannot: every agent authenticates as the
        // same tracker user, so self and other are indistinguishable in the
        // payload.
        let (clone, _) = ready_to_pull("assigned");
        let mut payload = issue("CLOUD-1", "Todo");
        payload["assignee"] = batten_facts::json::json!("someone");
        let ran = clone.check(&payload, &[]);
        assert_eq!(ran.code, 2);
        assert!(ran.err.contains("CLOUD-1 assigned"), "{}", ran.err);
    }

    /// CLOUD-520: whether the `has-pr` rule refuses on one attachment. A MERGED
    /// pull request is evidence that work finished, and refusing on it makes a
    /// row released back to Todo permanently unpullable. ABSENT REFUSES, and
    /// that default is load-bearing: the narrowing can only turn a false
    /// refusal into a pull, never a real competitor into a silent pass. One
    /// case per attachment, so each stays one fast behaviour.
    fn attachment(name: &str, value: &batten_facts::json::Value, refuses: bool, why: &str) {
        let (clone, _) = ready_to_pull(name);
        let mut payload = issue("CLOUD-1", "Todo");
        payload["attachments"] = batten_facts::json::json!([value]);
        let ran = clone.check(&payload, &[]);
        if refuses {
            assert_eq!(ran.code, 2, "{why}");
            assert!(ran.err.contains("has-pr (376)"), "{why}: {}", ran.err);
            // THE REFUSAL NAMES THE REMEDY, and the remedy is the caller's to
            // supply: the tracker's attachment objects carry no state.
            assert!(
                ran.err.contains("\"state\": \"merged\""),
                "{why}: {}",
                ran.err
            );
        } else {
            assert_eq!(ran.code, 0, "{why}\n{}", ran.err);
        }
    }

    const PR: &str = "https://github.com/o/r/pull/376";

    #[test]
    fn a_merged_pull_request_is_a_predecessor() {
        attachment(
            "pr-merged",
            &batten_facts::json::json!({ "url": PR, "state": "merged" }),
            false,
            "a merged pull request is a predecessor",
        );
    }

    #[test]
    fn the_merged_boolean_alone_stands_the_pull_request_rule_down() {
        attachment(
            "pr-merged-bool",
            &batten_facts::json::json!({ "url": PR, "merged": true }),
            false,
            "the merged BOOLEAN alone is enough, without a state string",
        );
    }

    #[test]
    fn a_closed_unmerged_pull_request_is_not_in_flight() {
        attachment(
            "pr-closed",
            &batten_facts::json::json!({ "url": PR, "state": "closed" }),
            false,
            "a closed unmerged pull request is not in flight either",
        );
    }

    #[test]
    fn a_pull_request_state_is_read_case_insensitively() {
        attachment(
            "pr-upper",
            &batten_facts::json::json!({ "url": PR, "state": "MERGED" }),
            false,
            "the state is read case-insensitively, as the API spells it",
        );
    }

    #[test]
    fn a_pull_request_with_no_state_still_refuses() {
        attachment(
            "pr-absent",
            &batten_facts::json::json!({ "url": PR }),
            true,
            "the SAME payload without the state still refuses",
        );
    }

    #[test]
    fn an_open_pull_request_still_refuses() {
        attachment(
            "pr-open",
            &batten_facts::json::json!({ "url": PR, "state": "open" }),
            true,
            "an open pull request still refuses — the rule is not deleted",
        );
    }

    #[test]
    fn a_malformed_pull_request_state_refuses() {
        attachment(
            "pr-nonsense",
            &batten_facts::json::json!({ "url": PR, "state": "nonsense" }),
            true,
            "a malformed state refuses rather than reading as merged",
        );
    }

    #[test]
    fn a_non_pr_attachment_carrying_a_state_is_ignored() {
        attachment(
            "pr-doc",
            &batten_facts::json::json!({ "url": "https://example.com/doc", "state": "open" }),
            false,
            "a non-PR attachment carrying a state is still ignored",
        );
    }

    #[test]
    fn a_set_is_judged_as_a_set_and_one_bad_apple_blocks() {
        let (clone, _) = ready_to_pull("set");
        let mut second = issue("CLOUD-2", "In Progress");
        second["description"] = batten_facts::json::json!(refined_body());
        let payload = batten_facts::json::json!([issue("CLOUD-1", "Todo"), second]);
        let ran = clone.check(&payload, &[]);
        assert_eq!(ran.code, 2);
        assert!(ran.err.contains("CLOUD-2 not-todo"));
        assert!(
            clone.claim_receipt().is_none(),
            "a refused set mints no receipt"
        );
    }

    #[test]
    fn a_bare_object_is_accepted() {
        // The same normalisation the board sweep performs, so a caller can pipe
        // either shape without reshaping what the tracker returned.
        let (clone, _) = ready_to_pull("shapes-object");
        let one = clone.check(&issue("CLOUD-1", "Todo"), &[]);
        assert_eq!(one.code, 0, "{}", one.err);
    }

    #[test]
    fn an_array_is_accepted_as_well_as_a_bare_object() {
        let (clone, _) = ready_to_pull("shapes-array");
        let array = clone.check(&batten_facts::json::json!([issue("CLOUD-1", "Todo")]), &[]);
        assert_eq!(array.code, 0, "{}", array.err);
    }

    // -----------------------------------------------------------------------
    // The entry contract, and CLOUD-526's projection.
    // -----------------------------------------------------------------------

    #[test]
    fn unreadable_and_empty_input_are_could_not_look_and_mint_nothing() {
        let (clone, _) = ready_to_pull("unreadable");
        for input in ["not json", ""] {
            let ran = clone.run(&[], input);
            assert_eq!(ran.code, 1, "{input:?}");
            assert!(
                clone.claim_receipt().is_none(),
                "{input:?} minted a receipt"
            );
        }
    }

    #[test]
    fn a_payload_missing_status_is_unreadable_rather_than_assumed_todo() {
        // The entry contract is what EVERY issue needs: `id` and `status`.
        // Assuming the column is how a rule silently disappears when a field is
        // absent, which is a rule an agent turns off by sending less.
        let (clone, _) = ready_to_pull("no-status");
        let ran = clone.check(&batten_facts::json::json!({ "id": "CLOUD-1" }), &[]);
        assert_eq!(ran.code, 1);
        // Refused for the STATUS, by name: assumed Todo, the bodyless payload
        // still exits 1 for its description, and the exit code alone cannot
        // tell the two apart.
        assert!(ran.err.contains("carries no status"), "{}", ran.err);
        assert!(clone.claim_receipt().is_none());
    }

    #[test]
    fn the_three_competitor_rules_are_reachable_on_a_payload_with_no_body() {
        // CLOUD-526's projection: without the short-circuit an already refused
        // issue falls into the readiness rule, which cannot read a bodyless
        // payload, so the refusal it had already earned is replaced by "could
        // not look".
        let (clone, _) = ready_to_pull("projection");
        let cases = [
            (
                batten_facts::json::json!({ "id": "CLOUD-1", "status": "In Progress" }),
                "not-todo",
            ),
            (
                batten_facts::json::json!({ "id": "CLOUD-1", "status": "Todo", "assignee": "x" }),
                "assigned",
            ),
            (
                batten_facts::json::json!({
                    "id": "CLOUD-1",
                    "status": "Todo",
                    "attachments": [{ "url": "https://github.com/o/r/pull/9" }],
                }),
                "has-pr",
            ),
        ];
        for (payload, rule) in cases {
            let ran = clone.check(&payload, &[]);
            assert_eq!(ran.code, 2, "{rule}");
            assert!(ran.err.contains(rule), "{}", ran.err);
        }
    }

    #[test]
    fn a_bodyless_payload_nothing_else_refuses_is_could_not_look_naming_the_field() {
        // Refused BY NAME rather than through the readiness predicate's own
        // message, which would send the reader to the wrong question.
        let (clone, _) = ready_to_pull("bodyless");
        let ran = clone.check(
            &batten_facts::json::json!({ "id": "CLOUD-1", "status": "Todo" }),
            &[],
        );
        assert_eq!(ran.code, 1);
        assert!(ran.err.contains("description"), "{}", ran.err);
        assert!(clone.claim_receipt().is_none());
    }

    // -----------------------------------------------------------------------
    // The refinement-sequence rules — the forgery-resistant half.
    // -----------------------------------------------------------------------

    #[test]
    fn a_body_rewritten_under_this_clone_is_refused_at_the_claim() {
        // THE INCIDENT REPLAY (CLOUD-431, CLOUD-615): the baseline lives under
        // `$GIT_DIR`, so a restart cannot reset it, and this case is written
        // with the stamp NEWER than the refinement — the shape the clock got
        // wrong.
        let clone = Clone::new("refined");
        clone.read_receipt("CLOUD-1", "the body as this clone first read it");
        clone.stamp();
        let ran = clone.check(&issue("CLOUD-1", "Todo"), &[]);
        assert_eq!(ran.code, 2);
        assert!(ran.err.contains("refined-this-session"), "{}", ran.err);
        // POINTER-ONLY: never a line of the body it compared.
        assert!(!ran.err.contains("Source of truth"), "{}", ran.err);
        assert!(clone.claim_receipt().is_none());
    }

    #[test]
    fn a_row_whose_body_did_not_move_is_pullable_however_the_clock_reads() {
        // CLOUD-597's replay. `updatedAt` moves on ANY write to the row, so the
        // clock refused claims nobody had refined. The baseline asks the
        // question the rule is NAMED for.
        let clone = Clone::new("clock");
        clone.stamp();
        clone.read_receipt("CLOUD-1", &refined_body());
        let mut payload = issue("CLOUD-1", "Todo");
        payload["updatedAt"] = batten_facts::json::json!("2099-01-01T00:00:00Z");
        let ran = clone.check(&payload, &[]);
        assert_eq!(ran.code, 0, "{}", ran.err);
    }

    #[test]
    fn a_missing_session_stamp_refuses_rather_than_passing() {
        // INSIDE a clone the sequence question is answerable and we simply
        // cannot see the answer; a gate that clears what it cannot see is the
        // false green this repository keeps re-meeting.
        let clone = Clone::new("no-stamp");
        clone.read_receipt("CLOUD-1", &refined_body());
        let ran = clone.check(&issue("CLOUD-1", "Todo"), &[]);
        assert_eq!(ran.code, 2);
        assert!(ran.err.contains("no-session-stamp"), "{}", ran.err);
    }

    #[test]
    fn an_absent_or_hollow_read_receipt_is_a_refusal_and_never_a_fall_through() {
        // CLOUD-820. A deleted baseline used to fall through to the clock
        // comparison it replaced. A HOLLOW receipt (`-`) certifies nothing, so
        // it is absence rather than a weaker yes.
        let clone = Clone::new("no-receipt");
        clone.stamp();
        let absent = clone.check(&issue("CLOUD-1", "Todo"), &[]);
        assert_eq!(absent.code, 2);
        assert!(absent.err.contains("no-read-receipt"), "{}", absent.err);
        // THE REFUSAL NAMES ITS REMEDY: one read the agent should have taken.
        assert!(absent.err.contains("read the row"), "{}", absent.err);

        std::fs::write(
            clone.store().join("issue-read.CLOUD-1"),
            "issue-read CLOUD-1 - -\n",
        )
        .unwrap();
        let hollow = clone.check(&issue("CLOUD-1", "Todo"), &[]);
        assert_eq!(hollow.code, 2);
        assert!(hollow.err.contains("no-read-receipt"));
    }

    #[test]
    fn a_receipt_that_exists_and_will_not_read_is_could_not_look_and_not_absence() {
        // COULD NOT LOOK IS ITS OWN ANSWER: a receipt store this process cannot
        // read is not a missing receipt. A path that EXISTS and is not a
        // readable regular FILE is the shape a suite can exercise whether or
        // not the runner is root (CLOUD-249).
        let clone = Clone::new("unreadable-receipt");
        clone.stamp();
        std::fs::create_dir_all(clone.store().join("issue-read.CLOUD-1")).unwrap();
        let ran = clone.check(&issue("CLOUD-1", "Todo"), &[]);
        assert_eq!(ran.code, 1, "{}", ran.err);
        assert!(ran.err.contains("cannot be read"), "{}", ran.err);
    }

    #[test]
    fn outside_a_checkout_the_question_is_not_applicable_and_the_verdict_still_stands() {
        // The receipt is a side effect of being in a clone, so a run from
        // anywhere else mints nothing for any reader to honour, and a caller
        // inspecting the board from anywhere still deserves the verdict.
        let mut clone = Clone::new("outside");
        clone.checkout = false;
        clone.branch = None;
        std::fs::remove_file(clone.dir.join("Cargo.toml")).unwrap();
        // NO §6 CLAUSE, and that is the shape: the version the arrows depend on
        // is a property of a TREE, read lazily inside the clause.
        let mut payload = issue("CLOUD-1", "Todo");
        payload["description"] = batten_facts::json::json!(
            "**Refinement — Ready**\n\n* **Source of truth (§1).** One artifact.\n"
        );
        let ran = clone.check(&payload, &[]);
        assert_eq!(ran.code, 0, "{}", ran.err);
    }

    #[test]
    fn a_block_the_readiness_rule_refuses_mints_no_receipt() {
        let clone = Clone::new("not-ready");
        clone.stamp();
        let mut payload = issue("CLOUD-1", "Todo");
        payload["description"] = batten_facts::json::json!("No Ready block here at all.\n");
        clone.read_receipt("CLOUD-1", "No Ready block here at all.\n");
        let ran = clone.check(&payload, &[]);
        assert_eq!(ran.code, 2);
        assert!(ran.err.contains("not-ready"), "{}", ran.err);
        // POINTER-ONLY: the rule id, never the block it read.
        assert!(
            !ran.err.contains("No Ready block here at all"),
            "{}",
            ran.err
        );
        assert!(clone.claim_receipt().is_none());
    }

    // -----------------------------------------------------------------------
    // The two hatches, which answer different questions and never collapse.
    // -----------------------------------------------------------------------

    #[test]
    fn a_takeover_clears_a_competitor_refusal_and_records_what_it_overrode() {
        // A takeover rather than a bypass, and the distinction is what it
        // WRITES DOWN: which rules fired for which ids.
        let (clone, _) = ready_to_pull("takeover");
        let mut payload = issue("CLOUD-1", "Todo");
        payload["assignee"] = batten_facts::json::json!("someone");

        let refused = clone.check(&payload, &[]);
        assert_eq!(refused.code, 2);
        assert!(clone.claim_receipt().is_none());

        let taken = clone.check(&payload, &["--takeover"]);
        assert_eq!(taken.code, 0, "{}", taken.err);
        // THE REFUSALS ARE STILL REPORTED: a takeover overrides them, it does
        // not silence them.
        assert!(taken.err.contains("CLOUD-1 assigned"), "{}", taken.err);
        let receipt = clone.claim_receipt().expect("the takeover mints a receipt");
        assert!(
            receipt.contains("takeover 1 refusal(s) overridden"),
            "{receipt}"
        );
        assert!(receipt.contains("CLOUD-1 assigned"), "{receipt}");
    }

    #[test]
    fn a_clean_claim_records_no_takeover_line() {
        // The anti-vacuity half: a receipt that always claimed a takeover would
        // make the case above pass while measuring nothing.
        let (clone, payload) = ready_to_pull("clean");
        let ran = clone.check(&payload, &["--takeover"]);
        assert_eq!(ran.code, 0, "{}", ran.err);
        let receipt = clone.claim_receipt().expect("a receipt");
        assert!(!receipt.contains("takeover"), "{receipt}");
    }

    #[test]
    fn a_sequence_refusal_survives_the_takeover_and_names_the_other_hatch() {
        // CLOUD-816. The two shared a counter once, so `--takeover` also cleared
        // `refined-this-session`. The refusal names the OTHER hatch, because
        // offering the takeover for this is what shipped the hole.
        let clone = Clone::new("sequence");
        clone.stamp();
        clone.read_receipt("CLOUD-1", "a different body entirely");
        let payload = issue("CLOUD-1", "Todo");

        let taken = clone.check(&payload, &["--takeover"]);
        assert_eq!(taken.code, 2, "{}", taken.err);
        assert!(taken.err.contains("refined-this-session"), "{}", taken.err);
        assert!(taken.err.contains("--bypass-sequence"), "{}", taken.err);
        assert!(clone.claim_receipt().is_none());
    }

    /// And the OTHER hatch does clear a sequence refusal, so the two stay
    /// distinct (CLOUD-816).
    #[test]
    fn the_bypass_clears_a_sequence_refusal_and_says_so_in_the_receipt() {
        let clone = Clone::new("sequence-bypass");
        clone.stamp();
        clone.read_receipt("CLOUD-1", "a different body entirely");
        let bypassed = clone.check(&issue("CLOUD-1", "Todo"), &["--bypass-sequence"]);
        assert_eq!(bypassed.code, 0, "{}", bypassed.err);
        let receipt = clone.claim_receipt().expect("the bypass mints a receipt");
        assert!(receipt.contains("bypassed"), "{receipt}");
    }

    #[test]
    fn the_takeover_does_not_clear_an_absent_baseline_and_the_bypass_does() {
        // The narrowing is per KIND rather than per rule, so a sequence refusal
        // reached by a different route behaves identically.
        let clone = Clone::new("absent-baseline");
        clone.stamp();
        let payload = issue("CLOUD-1", "Todo");

        let taken = clone.check(&payload, &["--takeover"]);
        assert_eq!(taken.code, 2);
        assert!(taken.err.contains("no-read-receipt"));
        assert!(clone.claim_receipt().is_none());

        let bypassed = clone.check(&payload, &["--bypass-sequence"]);
        assert_eq!(bypassed.code, 0, "{}", bypassed.err);
        assert!(
            clone
                .claim_receipt()
                .expect("a receipt")
                .contains("bypassed"),
            "a bypassed claim says so IN the receipt, not only on stderr"
        );
    }

    // -----------------------------------------------------------------------
    // The receipt.
    // -----------------------------------------------------------------------

    #[test]
    fn the_receipt_records_the_ids_the_verdict_the_base_and_the_branch() {
        // LINE 1 STAYS THE ID LIST every existing reader parses; everything else
        // is read BY KEY. The base is CLOUD-516's, the branch CLOUD-733's.
        let (clone, payload) = ready_to_pull("receipt");
        let ran = clone.check(&payload, &[]);
        assert_eq!(ran.code, 0, "{}", ran.err);
        let receipt = clone
            .claim_receipt()
            .expect("the pullable path mints a receipt");
        let mut lines = receipt.lines();
        assert_eq!(lines.next(), Some("CLOUD-1"), "line 1 is the id list");
        assert!(receipt.contains("ready-lint pass"), "{receipt}");
        assert!(receipt.contains("claimed-at "), "{receipt}");
        assert!(receipt.contains("branch feature/claim"), "{receipt}");
        // THE BASE LINE IS ALWAYS PRESENT: a commit, or an explicit absence.
        let base = receipt
            .lines()
            .find_map(|line| line.strip_prefix("base "))
            .expect("the receipt records a base");
        assert!(
            base == "-" || base.len() == 40,
            "the base is a commit or an explicit absence, never a guess: {base}"
        );
    }

    #[test]
    fn a_clone_with_an_origin_main_records_the_commit_it_was_claimed_against() {
        let (mut clone, payload) = ready_to_pull("receipt-base");
        let head = "89abcdef0123456789abcdef0123456789abcdef";
        head.clone_into(&mut clone.base);
        let ran = clone.check(&payload, &[]);
        assert_eq!(ran.code, 0, "{}", ran.err);
        let receipt = clone.claim_receipt().expect("a receipt");
        assert!(receipt.contains(&format!("base {head}")), "{receipt}");
    }

    /// A repository built in process, on `feature/claim` one commit past an
    /// `origin/main`, with a session stamp and a read receipt for the refined
    /// body: the real [`batten::Checkout`] reads it as the binary would.
    fn checkout_repo(name: &str, branch_message: &str) -> PathBuf {
        let dir = super::scratch_base()
            .join(format!("batten-claim-cases-{}", std::process::id()))
            .join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("batten.toml"),
            "version = 1\nmust_land_on = \"origin/main\"\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("Cargo.toml"),
            "[workspace.package]\nversion = \"0.0.125\"\n",
        )
        .unwrap();
        // ONE OPEN, OBJECTS AND REFS WRITTEN DIRECTLY: two `commit_paths`
        // calls (each opening the repository and writing an index) cost this
        // fixture ~4 ms of the 10 ms trophy budget. The branch log walks
        // commits, never the index or the tree's contents.
        let repo = gix::init(&dir).unwrap();
        let tree = repo
            .write_object(gix::objs::Tree::empty())
            .unwrap()
            .detach();
        let commit = |message: &str, parents: Vec<gix::ObjectId>| {
            let who = gix::actor::Signature {
                name: "case".into(),
                email: "case@example.invalid".into(),
                time: gix::date::Time::new(0, 0),
            };
            repo.write_object(gix::objs::Commit {
                tree,
                parents: parents.into(),
                author: who.clone(),
                committer: who,
                encoding: None,
                message: message.into(),
                extra_headers: Vec::new(),
            })
            .unwrap()
            .detach()
        };
        let base = commit("chore: the trunk", Vec::new());
        let tip = commit(branch_message, vec![base]);
        let refs = dir.join(".git/refs");
        std::fs::create_dir_all(refs.join("remotes/origin")).unwrap();
        std::fs::create_dir_all(refs.join("heads/feature")).unwrap();
        std::fs::write(refs.join("remotes/origin/main"), format!("{base}\n")).unwrap();
        std::fs::write(refs.join("heads/feature/claim"), format!("{tip}\n")).unwrap();
        std::fs::write(dir.join(".git/HEAD"), "ref: refs/heads/feature/claim\n").unwrap();
        let store = dir.join(".git").join("batten-receipts");
        batten::claim::stamp_session(&batten::fsio::files::Disk, &store).unwrap();
        let digest = batten::git::blob_id(&refined_body()).unwrap();
        std::fs::write(
            store.join("issue-read.CLOUD-1"),
            format!("issue-read CLOUD-1 - {digest}\n"),
        )
        .unwrap();
        dir
    }

    /// `claim check` over the real [`batten::Checkout`] of `dir`, the forge
    /// answering from an empty fixture (no open pull request, no network).
    fn check_checkout(dir: &Path, payload: &batten_facts::json::Value, flags: &[&str]) -> Ran {
        let forge = dir.join(".git").join("forge-fixture");
        std::fs::create_dir_all(&forge).unwrap();
        let overrides = batten::Overrides::default();
        let fixture = batten::rest::Fixture::at(&forge);
        let cache = batten::loader::config::ParseCache::off();
        let site = batten::Checkout {
            cache: &cache,
            repo: dir,
            authority: dir,
            overrides: &overrides,
            fixture: &fixture,
        };
        let adopt = flags.contains(&"--adopt");
        let text = payload.to_string();
        let request = batten::claim::Request {
            bypass_sequence: flags.contains(&"--bypass-sequence"),
            ..batten::claim::Request::default()
        };
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let answered = {
            claim_check_on(
                &batten::loader::config::ParseCache::off(),
                &site,
                &MINIMAL,
                &columns(),
                &request,
                ClaimMode {
                    adopt,
                    adopt_from: None,
                    json: false,
                },
                &mut || claim_issues(&text),
                Mode::default(),
                &mut out,
                &mut err,
            )
        };
        let code = match answered {
            Ok(code) => code.code(),
            Err(failure) => {
                err.extend_from_slice(format!("{failure:#}").as_bytes());
                if failure.downcast_ref::<UsageError>().is_some() {
                    ExitCode::Usage.code()
                } else {
                    ExitCode::Internal.code()
                }
            }
        };
        Ran {
            code,
            out: String::from_utf8(out).unwrap(),
            err: String::from_utf8(err).unwrap(),
        }
    }

    /// CLOUD-2697 over the BINARY'S OWN SITE: the real checkout reads its
    /// branch's commits since `origin/main`, and a commit naming the row makes
    /// a row a sibling session moved and was assigned this branch's claim — no
    /// takeover — while a branch whose commit names another row is refused.
    /// Fails by: `Checkout::branch_log` not reading the branch (the sibling is
    /// refused `not-todo`), `Checkout::receipts` finding no store, or
    /// `Checkout::base` not resolving (both mint no receipt).
    #[test]
    fn the_checkout_reads_its_own_commits_as_this_branchs_claim() {
        let mut moved = issue("CLOUD-1", "In Progress");
        moved["assignee"] = batten_facts::json::json!("the shared tracker identity");
        let sibling = checkout_repo(
            "checkout-sibling",
            "feat: the first session's work (CLOUD-1)",
        );
        // `--bypass-sequence`: this case is the checkout's BRANCH-LOG read,
        // which the competitor rules consult before any body is; the readiness
        // and sequence rules are the in-memory cases' subject, and a cold lint
        // here would cost the 10 ms budget nothing about this question.
        let pulled = check_checkout(&sibling, &moved, &["--bypass-sequence"]);
        assert_eq!(pulled.code, 0, "{}", pulled.err);
        let receipt = batten::fsio::stream::source_text(
            sibling
                .join(".git")
                .join("batten-receipts")
                .join("claim.feature-claim"),
        )
        .expect("the sibling mints a receipt in the checkout's store");
        assert!(!receipt.contains("takeover"), "{receipt}");
        let base = batten::git::resolve_ref(
            &batten_ambient::host::current().unwrap_or_default(),
            &sibling,
            "refs/remotes/origin/main",
        )
        .unwrap()
        .unwrap();
        assert!(receipt.contains(&format!("base {base}")), "{receipt}");
        std::fs::remove_dir_all(&sibling).unwrap();
    }

    /// The mirror over the real checkout: a branch whose commit names ANOTHER
    /// row is no claimant for this one, and the moved row is refused.
    #[test]
    fn the_checkout_refuses_a_row_its_commits_do_not_name() {
        let mut moved = issue("CLOUD-1", "In Progress");
        moved["assignee"] = batten_facts::json::json!("the shared tracker identity");
        let rival = checkout_repo("checkout-rival", "feat: another row's work (CLOUD-2)");
        let refused = check_checkout(&rival, &moved, &["--bypass-sequence"]);
        assert_eq!(refused.code, 2, "{}", refused.err);
        assert!(refused.err.contains("not-todo"), "{}", refused.err);
        std::fs::remove_dir_all(&rival).unwrap();
    }

    /// Adoption over the real checkout: a stranded receipt whose branch still
    /// exists is that branch's, not an orphan. Fails by:
    /// `Checkout::branch_exists` reading every branch as gone, which adopts
    /// another live branch's claim.
    #[test]
    fn the_checkout_adopts_no_receipt_whose_branch_still_exists() {
        let dir = checkout_repo("checkout-adopt-live", "feat: work (CLOUD-1)");
        let head = batten::git::resolve_ref(
            &batten_ambient::host::current().unwrap_or_default(),
            &dir,
            "HEAD",
        )
        .unwrap()
        .unwrap();
        batten::gitwrite::set_ref(
            &batten_ambient::host::current().unwrap_or_default(),
            &dir,
            "refs/heads/feature/live",
            &head,
        )
        .unwrap();
        std::fs::write(
            dir.join(".git/batten-receipts/claim.feature-live"),
            "CLOUD-1\nready-lint pass\nclaimed-at 2026-08-01T00:00:00Z\nbase -\nbranch feature/live\n",
        )
        .unwrap();
        let ran = check_checkout(&dir, &batten_facts::json::json!({}), &["--adopt"]);
        assert_eq!(ran.code, 1, "{}", ran.err);
        assert!(ran.err.contains("no orphaned claim receipt"), "{}", ran.err);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The base the binary's own site records is the commit `origin/main`
    /// resolves to (CLOUD-516), read through `claim_base` over a real
    /// repository built in process; and a clone whose trunk does not resolve is
    /// refused rather than given a guessed base. Fails by: `claim_base`
    /// recording another ref, or answering anything over an unresolved trunk.
    #[test]
    fn the_checkout_records_the_commit_origin_main_resolves_to() {
        let dir = super::scratch_base()
            .join(format!("batten-claim-cases-{}", std::process::id()))
            .join("checkout-base");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("batten.toml"),
            "version = 1\nmust_land_on = \"origin/main\"\n",
        )
        .unwrap();
        let overrides = batten::Overrides::default();
        let cache = batten::loader::config::ParseCache::off();
        assert!(
            batten::claim_base(&cache, &dir, &dir, "claim check", &overrides).is_err(),
            "no origin/main resolves, so there is no base to record"
        );
        batten::gitwrite::commit_paths(&dir, &["batten.toml".to_owned()], "chore: the trunk")
            .unwrap();
        let head = batten::git::resolve_ref(
            &batten_ambient::host::current().unwrap_or_default(),
            &dir,
            "HEAD",
        )
        .unwrap()
        .unwrap();
        batten::gitwrite::set_ref(
            &batten_ambient::host::current().unwrap_or_default(),
            &dir,
            "refs/remotes/origin/main",
            &head,
        )
        .unwrap();
        let base = batten::claim_base(&cache, &dir, &dir, "claim check", &overrides).unwrap();
        assert_eq!(base, head);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn no_byte_of_the_body_reaches_the_output_or_the_receipt() {
        // Rule 4, over both channels: the issue id and the rule id, plus a PR
        // number where there is one. Never a body and never a title.
        let clone = Clone::new("pointer-only");
        clone.stamp();
        let secret = "ACME Corporation's production account 0123456789";
        let body = format!("**Refinement — Ready**\n\n* **Source of truth (§1).** {secret}\n");
        clone.read_receipt("CLOUD-1", &body);
        let mut payload = issue("CLOUD-1", "Todo");
        payload["description"] = batten_facts::json::json!(body);
        payload["assignee"] = batten_facts::json::json!("someone");

        let ran = clone.check(&payload, &["--takeover"]);
        assert_eq!(ran.code, 0, "{}", ran.err);
        let emitted = format!(
            "{}{}{}",
            ran.out,
            ran.err,
            clone.claim_receipt().expect("a receipt")
        );
        assert!(
            !emitted.contains(secret),
            "the body reached the output: {emitted}"
        );
        // And it still SAID something.
        assert!(ran.err.contains("CLOUD-1 assigned"));
    }

    // -----------------------------------------------------------------------
    // Adoption: re-keying a stranded receipt after a rename (CLOUD-733).
    // -----------------------------------------------------------------------

    #[test]
    fn a_renamed_branch_recovers_its_claim_and_the_recovery_is_recorded() {
        // A rename destroys the old ref and leaves the receipt on disk.
        // RECORDED, never silent: a recovery indistinguishable from a clean pull
        // is a bypass wearing a better name.
        let clone = Clone::new("adopt");
        clone.strand("feature/old-name");
        let ran = clone.adopt(&["--adopt"]);
        assert_eq!(ran.code, 0, "{}", ran.err);
        assert!(ran.out.contains("feature/old-name"), "{}", ran.out);
        let receipt = clone
            .claim_receipt()
            .expect("the receipt lands on this branch");
        assert!(receipt.contains("branch feature/claim"), "{receipt}");
        assert!(
            receipt.contains("adopted-from feature/old-name"),
            "{receipt}"
        );
        assert_eq!(receipt.lines().next(), Some("CLOUD-1"), "line 1 survives");
        assert!(
            !clone.store().join("claim.feature-old-name").exists(),
            "the stray is moved rather than copied"
        );
    }

    #[test]
    fn without_the_flag_the_rename_stays_unrecovered() {
        // The recovery is OPT-IN: a reader inferring from the receipt alone
        // would adopt a stray from a DELETED branch as readily as a rename.
        let clone = Clone::new("adopt-optin");
        clone.strand("feature/old-name");
        assert!(clone.claim_receipt().is_none());
        // A plain run over a payload judges and mints its own; it never adopts.
        clone.stamp();
        clone.read_receipt("CLOUD-1", &refined_body());
        let ran = clone.check(&issue("CLOUD-1", "Todo"), &[]);
        assert_eq!(ran.code, 0, "{}", ran.err);
        let receipt = clone.claim_receipt().expect("a fresh receipt");
        assert!(!receipt.contains("adopted-from"), "{receipt}");
        assert!(
            clone.store().join("claim.feature-old-name").exists(),
            "the stray is untouched"
        );
    }

    #[test]
    fn a_receipt_whose_branch_still_exists_is_not_adopted() {
        // ORPHAN, not "any other receipt": a receipt belonging to a branch that
        // still exists is that branch's.
        let mut clone = Clone::new("adopt-live");
        clone.live.push("feature/live".to_owned());
        clone.strand("feature/live");
        let ran = clone.adopt(&["--adopt"]);
        assert_eq!(ran.code, 1);
        assert!(ran.err.contains("no orphaned claim receipt"), "{}", ran.err);
    }

    #[test]
    fn a_receipt_recording_no_branch_is_not_adoptable() {
        // Reading "no branch line" as "adopt me" would grandfather in every
        // receipt ever written.
        let clone = Clone::new("adopt-legacy");
        std::fs::create_dir_all(clone.store()).unwrap();
        std::fs::write(clone.store().join("claim.feature-old"), "CLOUD-1\n").unwrap();
        let ran = clone.adopt(&["--adopt"]);
        assert_eq!(ran.code, 1);
        assert!(ran.err.contains("no orphaned claim receipt"));
    }

    #[test]
    fn adopting_over_a_live_claim_is_refused() {
        let clone = Clone::new("adopt-occupied");
        clone.strand("feature/old-name");
        clone.strand("feature/claim");
        let ran = clone.adopt(&["--adopt"]);
        assert_eq!(ran.code, 1);
        assert!(
            ran.err.contains("already carries a claim receipt"),
            "{}",
            ran.err
        );
    }

    #[test]
    fn two_orphans_refuse_and_adopt_from_picks_one() {
        let clone = Clone::new("adopt-two");
        clone.strand("feature/one");
        clone.strand("feature/two");

        let ambiguous = clone.adopt(&["--adopt"]);
        assert_eq!(ambiguous.code, 1);
        assert!(
            ambiguous.err.contains("more than one orphaned receipt"),
            "{}",
            ambiguous.err
        );

        let picked = clone.adopt(&["--adopt-from", "feature/two"]);
        assert_eq!(picked.code, 0, "{}", picked.err);
        let receipt = clone.claim_receipt().expect("a receipt");
        assert!(receipt.contains("adopted-from feature/two"), "{receipt}");
        assert!(
            clone.store().join("claim.feature-one").exists(),
            "the one that was not named is untouched"
        );
    }

    #[test]
    fn a_detached_head_has_no_name_to_adopt_onto() {
        let mut clone = Clone::new("adopt-detached");
        clone.branch = None;
        clone.strand("feature/old-name");
        let ran = clone.adopt(&["--adopt"]);
        assert_eq!(ran.code, 1);
        assert!(ran.err.contains("detached"), "{}", ran.err);
    }

    #[test]
    fn a_flag_arity_slip_is_a_usage_error_and_never_a_silent_pull() {
        // A gate that hangs never reports, so the arity is checked rather than
        // left to a shell `set` line.
        let (clone, _) = ready_to_pull("arity");
        for flags in [
            vec!["--nonsense"],
            vec!["--adopt-from"],
            vec!["--adopt-from", ""],
        ] {
            let ran = clone.adopt(&flags);
            assert_ne!(ran.code, 0, "{flags:?}");
            assert_ne!(ran.code, 2, "{flags:?} must not read as a policy verdict");
            assert!(
                clone.claim_receipt().is_none(),
                "{flags:?} minted a receipt"
            );
        }
    }
}
