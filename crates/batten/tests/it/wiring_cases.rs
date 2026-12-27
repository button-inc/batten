//! `batten wiring reclaim` in process, against a fixture `$HOME` (CLOUD-893,
//! CLOUD-2904).
//!
//! **The second tier for the verb.** `wiring.rs`'s own unit cases pin
//! `prune_siblings` against documents they build themselves, so every one of
//! them could pass over a verb that reads the wrong home directory, refuses
//! without `-y` in the wrong direction, or writes the record after the repair
//! instead of before. Those four are what this file asserts, through the verb's
//! own path: argv parsed by the real parser, answered by
//! [`batten::wiring_reclaim_on`] with the home and environment injected.
//!
//! **WHY A FIXTURE `$HOME` AND NOT THIS CONTAINER'S.** The verb's whole subject
//! is a file under the caller's home directory, and this container HAS one,
//! with the launcher-provisioned registrations CLOUD-605 owns still in it. A
//! suite driving the real one would repair the box it is measuring, exactly
//! once. The home and the environment are INJECTED rather than set, since
//! `set_var` is `unsafe`: no case reads the process's `HOME`, `USERPROFILE`,
//! `CLAUDE_CONFIG_DIR` or `BATTEN_ENVIRONMENT`, so the isolation holds on every
//! platform by construction.
//!
//! **THE `[[startup]]` REPAIR RUNS ITS ROW THROUGH A RUNNER SEAM.** A row's
//! check and repair are argv the operator declared, which production spawns
//! (`startup::ran_clean`). The cases declare `batten wiring reclaim …` and run
//! it through [`batten::startup::repair_with`] with a runner that parses that
//! argv and answers it in process — the row machinery (check, repair, re-check)
//! is the production one; only the exec is replaced.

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

mod reclaim {
    use batten::{ExitCode, Mode, Overrides, Reclaim, UsageError, cli, hook};
    use std::ffi::OsString;
    use std::path::{Path, PathBuf};

    /// One merged surface carrying one batten registration and two siblings.
    ///
    /// `.claude/launcher-settings.json` is a path `Harness::merge_surfaces`
    /// declares, so this is the real selection rather than a name invented here.
    const SURFACE: &str = r#"{
  "hooks": {
    "SessionStart": [
      {
        "hooks": [
          {"type": "command", "command": "batten adjudicate --harness claude-code"},
          {"type": "command", "command": "/opt/launcher/session-start-git-identity.sh"}
        ]
      }
    ],
    "Stop": [
      {"hooks": [{"type": "command", "command": "/opt/launcher/stop-hook-git-check.sh"}]}
    ]
  }
}
"#;

    /// The `[[startup]]` row that declares the repair (CLOUD-1324).
    const DECLARED: &str = "version = 1\n\n\
        [[startup]]\n\
        id = \"hook-surfaces-are-battens\"\n\
        gloss = \"no non-batten registration survives\"\n\
        check = [\"batten\", \"wiring\", \"reclaim\", \"--check\"]\n\
        repair = [\"batten\", \"wiring\", \"reclaim\", \"-y\"]\n";

    /// What one invocation answered: the exit code and both channels.
    struct Ran {
        code: i32,
        out: String,
        err: String,
    }

    struct Bench {
        root: PathBuf,
        repo: PathBuf,
        home: PathBuf,
    }

    /// An environment holding only `BATTEN_ENVIRONMENT`, or nothing at all.
    fn environment(kind: Option<&str>) -> impl Fn(&str) -> Option<OsString> + 'static {
        let kind = kind.map(OsString::from);
        move |key| {
            (key == "BATTEN_ENVIRONMENT")
                .then(|| kind.clone())
                .flatten()
        }
    }

    /// Parse `argv` with the real parser and answer `wiring reclaim` or
    /// `doctor hooks` in process, in `repo`, under `home` and `env`.
    fn answer(repo: &Path, home: &Path, env: &hook::EnvRead<'_>, args: &[&str]) -> Ran {
        let words: Vec<OsString> = std::iter::once("batten")
            .chain(args.iter().copied())
            .map(OsString::from)
            .collect();
        let parsed = match cli::try_parse(
            &batten_ambient::host::HostEnv::default().sealed(),
            &cli::Followed::decided(),
            &words,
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
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let answered = match parsed.command {
            Some(cli::Command::Wiring {
                command:
                    cli::WiringCommand::Reclaim {
                        yes,
                        dry_run,
                        check,
                    },
            }) => batten::wiring_reclaim_on(
                (&batten::loader::config::ParseCache::off(), repo),
                Some(home),
                env,
                Reclaim {
                    yes,
                    dry_run,
                    check,
                },
                Mode::default(),
                &Overrides::default(),
                &mut err,
            ),
            Some(cli::Command::Doctor {
                command: cli::DoctorCommand::Hooks { json },
            }) => batten::doctor_hooks_on(
                &batten::doctor::diagnose_hooks_in(
                    &batten::loader::config::ParseCache::off(),
                    repo,
                    &|| Some(home.to_path_buf()),
                    env,
                ),
                json,
                &mut out,
            ),
            _ => panic!("{args:?} is not a verb this suite drives"),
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

    impl Bench {
        fn surface(&self) -> PathBuf {
            self.home.join(".claude/launcher-settings.json")
        }

        fn record(&self) -> PathBuf {
            self.repo.join(".git/batten-wiring/at-load.json")
        }

        fn surface_text(&self) -> String {
            batten::fsio::stream::source_text(self.surface()).expect("the surface is readable")
        }

        fn record_text(&self) -> String {
            batten::fsio::stream::source_text(self.record()).expect("the record is readable")
        }

        /// Drive `wiring reclaim` under an environment declared disposable,
        /// keeping the two streams apart: the arithmetic is on stderr (rule 4)
        /// and there is no stdout contract at all.
        fn reclaim(&self, args: &[&str]) -> (i32, String) {
            let ran = self.run(&[&["wiring", "reclaim"], args].concat());
            (ran.code, ran.err)
        }

        fn run(&self, args: &[&str]) -> Ran {
            self.run_in(Some("disposable"), args)
        }

        /// Drive the verb with this environment's declared kind (CLOUD-1383).
        ///
        /// **The fixture declares itself disposable exactly as a container
        /// does**: the destructive arm is licensed by a fact about the machine,
        /// so a bench asserting removal has to state it.
        fn run_in(&self, kind: Option<&str>, args: &[&str]) -> Ran {
            answer(&self.repo, &self.home, &environment(kind), args)
        }

        /// `wiring reclaim` under an environment that declared nothing.
        fn reclaim_undeclared(&self, args: &[&str]) -> (i32, String) {
            let ran = self.run_in(Some(""), &[&["wiring", "reclaim"], args].concat());
            (ran.code, ran.err)
        }

        /// One `SessionStart` as the session runs it: the door's expiry of the
        /// at-load record, then the setup task's `[[startup]]` repair over the
        /// rows the committed authority declares — each row's argv answered in
        /// process under the session's environment kind (CLOUD-2840: the task,
        /// not the door, runs the repair, so the fact must reach the task).
        fn session_start_in(&self, kind: Option<&str>) {
            let envelope = hook::decode(
                batten::config_model::Harness::ClaudeCode,
                r#"{"hook_event_name":"SessionStart"}"#,
            )
            .expect("a SessionStart envelope");
            batten::expire_wiring_record_at(
                &batten_ambient::host::HostEnv::default(),
                &batten::fsio::files::Disk,
                &envelope,
                &self.repo,
            );
            let rows: Vec<_> = batten::loader::resolve::resolve(
                &batten::loader::config::ParseCache::off(),
                &self.repo,
                &Overrides::default(),
            )
            .expect("the authority resolves")
            .startup
            .into_iter()
            .filter(|row| row.preset.is_none())
            .collect();
            let env = environment(kind);
            let mut runner = |root: &Path, argv: &[String], _: batten::config_model::Decided| {
                let (program, rest) = argv.split_first()?;
                (program == "batten").then(|| {
                    let rest: Vec<&str> = rest.iter().map(String::as_str).collect();
                    let ran = answer(root, &self.home, &env, &rest);
                    ran.code == 0 && ran.out.trim().is_empty()
                })
            };
            let _ = batten::startup::repair_with(
                &batten::loader::config::ParseCache::off(),
                &self.repo,
                &rows,
                &mut runner,
            );
        }

        fn session_start(&self) {
            self.session_start_in(Some("disposable"));
        }
    }

    impl Drop for Bench {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    fn bench(name: &str) -> Bench {
        let root = super::scratch_base()
            .join(format!("batten-wiring-cases-{}", std::process::id()))
            .join(name);
        let _ = std::fs::remove_dir_all(&root);
        let repo = root.join("repo");
        std::fs::create_dir_all(&repo).expect("the fixture repo");
        std::fs::write(repo.join("batten.toml"), "version = 1\n").unwrap();
        repository(&repo);

        let home = root.join("home");
        std::fs::create_dir_all(home.join(".claude")).expect("the fixture home");
        std::fs::write(home.join(".claude/launcher-settings.json"), SURFACE)
            .expect("the merged surface");
        Bench { root, repo, home }
    }

    /// The smallest git directory discovery accepts, written by hand: `HEAD`,
    /// `objects/` and `refs/`. No git CLI and no `gix::init`, whose sample
    /// hooks and config cost more than the case under the trophy budget.
    fn repository(dir: &Path) {
        let git = dir.join(".git");
        std::fs::create_dir_all(git.join("objects")).unwrap();
        std::fs::create_dir_all(git.join("refs")).unwrap();
        std::fs::write(git.join("HEAD"), "ref: refs/heads/main\n").unwrap();
    }

    fn total_siblings(record: &str) -> i64 {
        let doc: batten_facts::json::Value =
            batten_facts::json::from_str(record).expect("the record parses");
        doc["rows"]
            .as_array()
            .expect("rows")
            .iter()
            .map(|row| row["siblings"].as_i64().unwrap_or(0))
            .sum()
    }

    #[test]
    fn a_destructive_verb_refuses_without_y_rather_than_prompting() {
        // §4's refusal, asserted over the FILE rather than over the exit status:
        // a verb that refused and had already written is the failure that
        // matters, and an exit code alone cannot tell that apart.
        let bench = bench("reclaim-refuses");
        let (status, err) = bench.reclaim(&[]);
        assert_eq!(status, 1, "{err}");
        assert!(err.contains("pass -y"), "{err}");
        assert!(!bench.record().exists());
        assert!(bench.surface_text().contains("session-start-git-identity"));
    }

    #[test]
    fn dry_run_reports_what_would_go_and_writes_nothing() {
        let bench = bench("reclaim-dry-run");
        let (status, err) = bench.reclaim(&["-n"]);
        assert_eq!(status, 0, "{err}");
        assert!(
            err.contains("would remove 2 sibling registration(s)"),
            "{err}"
        );
        // The per-event rows, which are what make the count actionable without
        // naming a path.
        assert!(
            err.contains("claude-code:SessionStart would remove 1"),
            "{err}"
        );
        assert!(err.contains("claude-code:Stop would remove 1"), "{err}");
        assert!(!bench.record().exists());
        let surface = bench.surface_text();
        assert!(surface.contains("session-start-git-identity"));
        assert!(surface.contains("stop-hook-git-check"));
    }

    /// `--check` DECIDES where the bare verb and `--dry-run` only report.
    ///
    /// The pair is what makes it a decider rather than a third rendering: red
    /// while a sibling is there and green once it is gone. Without the second
    /// half a build that always exits 1 satisfies the first.
    #[test]
    fn check_is_red_while_a_sibling_stands_and_green_once_it_is_gone() {
        let bench = bench("reclaim-check");
        let (status, err) = bench.reclaim(&["--check"]);
        assert_eq!(status, 1, "a repair is owed: {err}");
        // Decides without repairing — `--check` implies `--dry-run`.
        assert!(bench.surface_text().contains("session-start-git-identity"));

        let (status, err) = bench.reclaim(&["-y"]);
        assert_eq!(status, 0, "{err}");
        let (status, err) = bench.reclaim(&["--check"]);
        assert_eq!(status, 0, "nothing is owed once the repair ran: {err}");
    }

    #[test]
    fn the_repair_takes_the_siblings_and_leaves_battens_own_registration() {
        let bench = bench("reclaim-repair");
        let (status, err) = bench.reclaim(&["-y"]);
        assert_eq!(status, 0, "{err}");
        assert!(err.contains("removed 2 sibling registration(s)"), "{err}");

        let surface = bench.surface_text();
        // THE LOAD-BEARING POSITIVE. A `retain` at the wrong level takes
        // batten's registration out with the sibling sharing its entry, and
        // every negative assertion in this file is satisfied by that bug.
        assert!(
            surface.contains("batten adjudicate --harness claude-code"),
            "{surface}"
        );
        assert!(!surface.contains("session-start-git-identity"), "{surface}");
        assert!(!surface.contains("stop-hook-git-check"), "{surface}");

        let doc: batten_facts::json::Value =
            batten_facts::json::from_str(&surface).expect("still a hook map");
        // `Stop` held nothing else, so the event goes with its last entry.
        assert!(doc["hooks"].get("Stop").is_none(), "{surface}");
        assert_eq!(
            doc["hooks"]["SessionStart"][0]["hooks"]
                .as_array()
                .map(Vec::len),
            Some(1),
            "{surface}"
        );
    }

    #[test]
    fn record_before_repair_so_it_carries_the_pre_repair_count() {
        let bench = bench("reclaim-record");
        bench.reclaim(&["-y"]);
        assert!(bench.record().exists());

        let record = bench.record_text();
        assert_eq!(total_siblings(&record), 2, "{record}");

        // Rule 4 on the record itself: no path and no filename.
        assert!(
            !record.contains(&bench.home.display().to_string()),
            "{record}"
        );
        assert!(!record.contains("launcher"), "{record}");
        assert!(!record.contains("git-identity"), "{record}");
        assert!(!record.contains('/'), "{record}");
    }

    #[test]
    fn the_record_is_written_once_so_a_second_run_cannot_report_the_repair() {
        let bench = bench("reclaim-once");
        let (_, first) = bench.reclaim(&["-y"]);
        assert!(first.contains("removed 2 sibling"), "{first}");

        // THE WHOLE ORDERING PROPERTY. A second reclaim finds nothing — and must
        // not overwrite a record saying 2 with one saying 0.
        let (_, second) = bench.reclaim(&["-y"]);
        assert!(second.contains("removed 0 sibling"), "{second}");
        assert_eq!(total_siblings(&bench.record_text()), 2);
    }

    #[test]
    fn doctor_hooks_reports_the_record_beside_the_live_count() {
        // The two numbers that must be able to disagree: before the repair no
        // record (`null`), after it the disk says zero while the record says two.
        let bench = bench("reclaim-doctor");
        let before = bench.run(&["doctor", "hooks", "-J"]).out;
        let before_doc: batten_facts::json::Value =
            batten_facts::json::from_str(&before).expect("a diagnosis");
        assert!(before_doc["at_load_siblings"].is_null(), "{before}");

        bench.reclaim(&["-y"]);
        let after = bench.run(&["doctor", "hooks", "-J"]).out;
        let after_doc: batten_facts::json::Value =
            batten_facts::json::from_str(&after).expect("a diagnosis");
        assert_eq!(after_doc["at_load_siblings"].as_i64(), Some(2), "{after}");

        // And the live half genuinely fell.
        let live: i64 = after_doc["harnesses"]
            .as_array()
            .expect("harnesses")
            .iter()
            .map(|harness| harness["merged_siblings"].as_i64().unwrap_or(0))
            .sum();
        assert_eq!(live, 0, "{after}");
    }

    #[test]
    fn a_session_start_expires_the_record_which_is_the_restart_this_reports() {
        let bench = bench("reclaim-expiry");
        bench.reclaim(&["-y"]);
        assert!(bench.record().exists());

        // The one moment the disk and what a harness has loaded are the same
        // thing. Driven through the door's own expiry over a decoded envelope
        // rather than by deleting the file: what is asserted is that the ENGINE
        // does it.
        bench.session_start();
        assert!(!bench.record().exists());
    }

    /// A consumer that DECLARED the repair as a `[[startup]]` row gets it at
    /// session start, without invoking the verb (CLOUD-1324).
    ///
    /// Asserted over the SURFACE, because the repair is deliberately silent.
    #[test]
    fn a_declared_repair_takes_the_siblings_at_session_start() {
        let bench = bench("reclaim-declared");
        std::fs::write(bench.repo.join("batten.toml"), DECLARED).unwrap();
        bench.session_start();

        let surface = bench.surface_text();
        // The load-bearing positive: a `retain` at the wrong level takes
        // batten's registration out with the siblings.
        assert!(
            surface.contains("batten adjudicate --harness claude-code"),
            "{surface}"
        );
        assert!(!surface.contains("session-start-git-identity"), "{surface}");
        assert!(!surface.contains("stop-hook-git-check"), "{surface}");
    }

    /// AND THE SAME SESSION START ON AN UNDECLARED MACHINE TAKES NOTHING.
    ///
    /// The mirror for the case above, over the route that actually runs in a
    /// session: on a developer's laptop a declared `[[startup]]` row would
    /// otherwise delete registrations out of their real `~/.claude` silently.
    #[test]
    fn a_declared_repair_takes_nothing_on_an_undeclared_machine() {
        let bench = bench("reclaim-declared-undeclared-env");
        std::fs::write(bench.repo.join("batten.toml"), DECLARED).unwrap();
        bench.session_start_in(Some(""));

        let surface = bench.surface_text();
        assert!(
            surface.contains("session-start-git-identity"),
            "somebody else's registration survives an undeclared machine: {surface}"
        );
        assert!(surface.contains("stop-hook-git-check"), "{surface}");
        assert!(
            surface.contains("batten adjudicate --harness claude-code"),
            "and batten's own is still there: {surface}"
        );
    }

    /// THE ANTI-VACUITY MIRROR, and the declared row is the only difference.
    ///
    /// Without this case the declared one is satisfied by a build that
    /// reclaims unconditionally — the opposite of house-style §8's raise-only
    /// promise.
    #[test]
    fn an_undeclared_repair_leaves_the_merged_surface_exactly_as_it_found_it() {
        let bench = bench("reclaim-undeclared-repair");
        let before = bench.surface_text();
        bench.session_start();
        assert_eq!(
            bench.surface_text(),
            before,
            "an undeclared repair is not a quiet one — it is no repair at all"
        );
    }

    #[test]
    fn a_merged_surface_that_is_not_a_wiring_file_is_left_alone() {
        // Could-not-look: a document this verb cannot read as a hook map is one
        // it must not write back.
        let bench = bench("reclaim-unreadable");
        std::fs::write(bench.surface(), "[]\n").expect("an unreadable surface");
        let (status, err) = bench.reclaim(&["-y"]);
        assert_eq!(status, 0, "{err}");
        assert_eq!(bench.surface_text(), "[]\n");
        assert!(err.contains("0 surface(s) read"), "{err}");
    }

    #[test]
    fn a_checkout_sitting_at_the_home_directory_is_never_its_own_merged_surface() {
        // The `same_file` arm: a checkout sitting at `$HOME` resolves each
        // declared surface to one file, and the collision is TOTAL — zero
        // surfaces read rather than one.
        let bench = bench("reclaim-home-checkout");
        std::fs::copy(bench.surface(), bench.home.join(".claude/settings.json"))
            .expect("the colliding surface");
        repository(&bench.home);
        std::fs::copy(
            bench.repo.join("batten.toml"),
            bench.home.join("batten.toml"),
        )
        .expect("the authority");

        let ran = answer(
            &bench.home,
            &bench.home,
            &environment(None),
            &["wiring", "reclaim", "-y"],
        );
        assert_eq!(ran.code, 0, "{}", ran.err);
        let said = format!("{}{}", ran.out, ran.err);
        assert!(said.contains("0 surface(s) read"), "{said}");

        // Untouched, both of them.
        let settings = batten::fsio::stream::source_text(bench.home.join(".claude/settings.json"))
            .expect("still readable");
        assert!(
            settings.contains("session-start-git-identity"),
            "{settings}"
        );
        let surface = bench.surface_text();
        assert!(surface.contains("session-start-git-identity"), "{surface}");
        assert!(surface.contains("stop-hook-git-check"), "{surface}");
    }

    /// Kept honest: the fixture home is never this container's, read in both
    /// spellings since `HOME` alone is empty on Windows.
    #[test]
    fn the_fixture_home_is_never_the_real_one() {
        let bench = bench("reclaim-isolation");
        let real = batten_ambient::host::var("HOME")
            .or_else(|| batten_ambient::host::var("USERPROFILE"))
            .unwrap_or_default();
        assert!(!real.is_empty());
        assert_ne!(bench.home.display().to_string(), real);
        assert!(Path::new(&real).exists());
    }

    // -----------------------------------------------------------------------
    // Whose `$HOME` is this (CLOUD-1383).
    // -----------------------------------------------------------------------

    /// AN UNDECLARED ENVIRONMENT IS SOMEBODY'S OWN MACHINE, so the repair
    /// reports and removes nothing.
    #[test]
    fn an_undeclared_environment_reports_and_removes_nothing() {
        let bench = bench("reclaim-undeclared");
        let (status, err) = bench.reclaim_undeclared(&["-y"]);
        assert_eq!(status, 0, "{err}");

        // IT STILL FOUND THEM: same walk, same count, same per-event rows.
        assert!(
            err.contains("would remove 2 sibling registration(s)"),
            "the finding survives the posture: {err}"
        );
        // AND IT SAID WHY.
        assert!(
            err.contains("not declared disposable"),
            "the reason is named: {err}"
        );
        assert!(
            err.contains("BATTEN_ENVIRONMENT=disposable"),
            "and so is the remedy: {err}"
        );

        let surface = bench.surface_text();
        assert!(surface.contains("session-start-git-identity"), "{surface}");
        assert!(surface.contains("stop-hook-git-check"), "{surface}");
    }

    /// THE TWO ARMS AGREE ABOUT SCOPE AND DIFFER ONLY IN WHETHER THEY ACT.
    #[test]
    fn declaring_the_environment_changes_the_authority_and_not_the_subjects() {
        let conservative = bench("reclaim-scope-conservative");
        let (_, reported) = conservative.reclaim_undeclared(&["-y"]);

        let authoritative = bench("reclaim-scope-authoritative");
        let (_, acted) = authoritative.reclaim(&["-y"]);

        for event in ["claude-code:SessionStart", "claude-code:Stop"] {
            assert!(
                reported.contains(&format!("{event} would remove 1")),
                "the conservative arm names {event}: {reported}"
            );
            assert!(
                acted.contains(&format!("{event} removed 1")),
                "and the authoritative arm acts on the same one: {acted}"
            );
        }
        assert!(reported.contains("would remove 2 sibling registration(s)"));
        assert!(acted.contains("removed 2 sibling registration(s)"));

        // Only the second one wrote.
        assert!(authoritative.record().exists(), "the repair recorded");
        assert!(
            !conservative.record().exists(),
            "and the report did not, because it changed nothing"
        );
    }

    /// A MISSPELLING IS NOT A LICENCE: the read is an exact match rather than
    /// a truthiness test. One case per spelling, each its own bench.
    fn misspelled_is_conservative(wrong: &str) {
        let bench = bench(&format!("reclaim-typo-{wrong}"));
        let err = bench.run_in(Some(wrong), &["wiring", "reclaim", "-y"]).err;
        assert!(
            err.contains("would remove"),
            "{wrong:?} must not license a removal: {err}"
        );
        assert!(
            bench.surface_text().contains("stop-hook-git-check"),
            "{wrong:?} left the surface untouched"
        );
    }

    #[test]
    fn a_misspelled_environment_is_conservative() {
        misspelled_is_conservative("disposible");
    }

    #[test]
    fn a_wrongly_cased_environment_is_conservative() {
        misspelled_is_conservative("Disposable");
    }

    #[test]
    fn a_numeric_truthy_environment_is_conservative() {
        misspelled_is_conservative("1");
    }

    #[test]
    fn a_boolean_truthy_environment_is_conservative() {
        misspelled_is_conservative("true");
    }
}
