//! The one integration test target (CLOUD-1210).
//!
//! # Why one target rather than 144
//!
//! Cargo autodiscovers a test target per top-level `tests/*.rs`, and rustc
//! relinks the whole dependency closure — gix, regorus, syn, clap, jsonschema,
//! hyper/rustls — into each one. Measured on this container before this change:
//! `target/debug/deps` held **147 extension-less artifacts**, and a rebuild after
//! editing one `src/*.rs` spent roughly **144 targets x ~1.0s at 4-wide ~ 36s of
//! linking** out of 48s total.
//!
//! matklad states the defect and the remedy in *Delete Cargo Integration Tests*:
//! "rustc needs to repeatedly re-link the library crate with each of the
//! integration tests", and the recommended layout for a large codebase is exactly
//! this file plus one module per former file. Cargo's own repository made the
//! same move and measured test compile time down 3x and on-disk artifacts down
//! 5x.
//!
//! # What it does NOT change, said here because the row withdrew two over-claims
//!
//! Nothing a test can observe. nextest runs **each test in a separate process**,
//! so isolation is a property of the runner rather than of the target boundary —
//! `target_consolidation.rs` asserts that rather than resting on the citation.
//! It does not reduce the number of test PROCESSES, and it does not touch the run
//! phase, which is separately measured at 4.01x parallel efficiency on 4 cores.
//! This is a build-time and a bytes change, and nothing else.
//!
//! # Adding a test file
//!
//! Add it HERE, as a `mod` line, never as a new top-level `crates/batten/tests/*.rs`
//! — that would mint a second target and undo this. `policy/test-targets.rego`
//! refuses one, and `rules/toolchain.md`'s retirement shape now lands its
//! tier in this group.

// A TIER THAT EXECUTES A `mise.toml` TASK BODY IS UNIX-ONLY, marked `#[cfg(unix)]`
// on its `mod` line below. Its subject is a POSIX bash program run through
// `common::task_command`, and that program never runs on Windows: the bats suites
// these tiers retired ran in the Linux `bats` job alone. On the `windows` leg,
// native `jq.exe` writes CRLF and receives a mangled `\\`, so the tier judged
// the leg rather than the task (CLOUD-1923, measured on #962 at `771651df`).
// `cfg-gated-test` exempts a case whose subject does not exist off unix, and this
// is that case at module scope rather than per `#[test]`.

// Panicking on setup failure is the idiomatic way for a test to fail loudly, and
// the former per-file allowances are preserved on each module below.
#![allow(clippy::unwrap_used, clippy::expect_used)]

/// Every allocation this binary makes, counted (CLOUD-2022).
///
/// A cost case asserts over a COUNT, never a clock: `stats_alloc::Region` over an
/// in-process call is the same number on every runner, where a wall-clock ratio
/// failed green trees at 8.1x on Windows and 10.4x on macOS. nextest runs each
/// case in its own process, so the process-wide counter belongs to one case.
#[global_allocator]
pub(crate) static ALLOCATOR: &stats_alloc::StatsAlloc<std::alloc::System> =
    &stats_alloc::INSTRUMENTED_SYSTEM;

mod abandon_matrix;
mod acceptance_corpus;
mod acquisition_metric;
mod acquisition_sweep;
mod address_resolve;
mod address_transport;
mod adjudicate_absent;
mod admission;
mod admission_narrowing;
mod admit_ask;
mod advisory_drain;
mod agent_capabilities;
mod agent_facts;
mod agentic_record;
mod ambient_authority;
mod answer_operator;
mod artifacts_write;
mod ask_disposition;
mod assertion_gates;
mod attestation;
mod attribution;
mod attribution_provenance;
mod authority_replay;
mod awk_regex;
mod baseline;
mod bench_tokens;
mod binary_spawn_ratchet;
mod board_check;
#[cfg(unix)]
mod board_payloads;
mod board_receipts;
mod board_record;
mod board_state_claim;
#[cfg(unix)]
mod board_sweep;
mod bot_lane;
mod branch_age;
mod budget_at_call;
mod bundle;
mod bypass_precondition;
mod bypass_scrub;
mod call_arguments;
mod call_background_flag;
mod call_ceiling;
mod canonical_spelling;
mod cap_drift;
mod capture_fidelity;
mod captured_facts;
mod case_select;
mod census_shell;
mod cfg_gated_test;
mod checks_green;
mod checksums;
mod ci_cache_declared;
mod ci_hygiene;
mod ci_parity;
mod ci_signal;
mod ci_slow_needed;
mod ci_suite_lane;
mod ci_suites;
mod ci_tools;
mod claim;
mod claim_carry;
mod claim_cases;
mod claim_order;
mod claim_race;
mod claim_receipt;
mod claim_worktree;
mod claimed_keys;
mod cli;
mod codemod;
mod coderabbit_config;
mod commit;
mod commit_admission;
mod commit_arm_sequencing;
mod commit_claims;
mod commit_meta_facts;
mod commit_receipt;
mod commit_refusal_explain;
mod commit_wiring;
mod common;
mod config_authority_boundary;
mod config_base_ref_reading;
mod config_deprecations;
mod config_edit;
mod config_epoch;
mod config_fault_class;
mod config_forward_compatible;
mod config_in_directory;
mod config_lint;
mod config_provenance;
mod config_schema;
mod config_show;
mod config_skew;
mod config_trust;
#[cfg(unix)]
mod connector_allow;
mod connector_allow_door;
mod connector_bound;
mod connector_not_granted;
mod connector_verbs;
mod container_health;
mod content_address;
mod contract_drift;
mod could_not_look_laundered;
mod could_not_look_tree;
mod cross_check;
mod cross_session;
mod dead_capability;
mod decision_equivalence;
mod decision_record;
mod defects;
mod derived_facts;
mod design_audit;
mod detached_call;
mod dev_profile;
mod dev_tags;
mod digest_major_agreement;
mod disk_seam_ratchet;
mod dispatch_archive;
mod dispatch_tier;
mod dist;
mod doctor;
mod doctor_session;
mod doctor_suggestions;
mod doctor_target;
mod document_facts;
mod document_read_count;
mod done_not_landed;
mod durable_write;
mod egress_fencing;
mod emission_census;
mod enforce_half;
mod enforce_journal;
mod engine_gates;
mod engine_install;
mod engine_pin;
mod engine_update;
mod epoch_rule;
mod evaluator_closure;
mod evaluator_io_probe;
mod exec_lock;
mod exec_streamed;
mod exec_tracked;
mod exit_code_handlers;
mod extension_surfaces;
mod external_facts;
mod extracted_facts;
mod fact_record_keying;
mod facts;
mod fail_on_warning;
mod filed_here;
mod filed_row_review;
mod files_recorded;
#[cfg(unix)]
mod finding_sink;
mod fix_declared;
mod fixture_forks;
mod fixture_repos;
mod forced_push;
mod forge_events;
mod forge_facts;
mod forge_query;
mod forge_read_first;
mod forge_shapes;
mod forge_window;
mod frontmatter_fact;
mod frontmatter_gates;
mod fuzz_corpus;
mod fuzz_lock;
mod gh_guard;
#[cfg(unix)]
mod gh_preflight;
mod git_facts;
mod git_hook;
mod git_preset;
mod git_state_facts;
mod gix_confined;
mod glob_containment;
mod glob_exclusion;
mod guardrail_bypass;
mod handler_dispatch;
mod harness_grant;
mod harness_isolation;
mod harness_wiring;
mod head_push_unread;
mod history_drop;
mod history_facts;
mod history_gate;
mod hk_contract;
mod hk_evidence;
mod hk_fix_selection;
mod hk_observation;
mod hk_plan;
mod hk_selection;
mod hook_compaction;
mod hook_cost;
mod hook_latency;
mod hook_pin_check;
mod hook_profile;
mod hook_skip_local;
mod hook_sources;
mod hook_worktree_root;
mod identity_churn;
mod identity_precedence;
#[cfg(unix)]
mod in_progress_drain;
mod init;
mod install_gate;
mod install_local;
mod install_script;
mod inverted_board_cases;
mod issue_key;
mod judge_kind;
mod junit_wired;
mod land;
mod land_divergence;
mod land_entry_gates;
mod land_entry_publish;
mod land_forge_reads;
mod land_hand_stepping;
mod land_lap;
mod land_propose;
mod land_signal;
mod land_speculation;
mod land_stage_direct;
mod land_tracking;
mod land_verify_advice;
mod landed_check;
mod landing_roster;
mod lap_ceiling;
mod lap_corpus;
mod lap_scenarios;
mod lazy_input_equivalence;
mod lease_health;
mod lease_lifecycle;
mod lease_namespace_premise;
mod lease_precondition;
mod lease_record;
mod lease_world;
mod license_table;
#[cfg(unix)]
mod linear_check;
#[cfg(unix)]
mod lint_deno;
mod lint_rego;
mod locator_index;
mod lock_complete;
mod lock_installable;
mod lock_wait_helper;
mod locked_scopes;
mod macos_link;
#[cfg(unix)]
mod mcp_allow;
#[cfg(unix)]
mod mcp_attach;
mod mcp_contract;
mod mcp_dispatch;
mod mcp_spawn;
mod mcp_timeout_budget;
mod measure_and_edit_routes;
mod mediated_admission;
mod mediated_selectors;
mod mediated_verbs;
mod memories;
mod memory_injection;
mod minted_facts;
mod mise_action_floor;
mod mise_pin_agreement;
mod mise_preset;
mod module_closure;
mod module_map;
mod msrv_pin_agreement;
mod mutant_rows;
mod mutants_cache;
mod mutate;
mod mutate_schema;
mod mutation_declared_case;
mod named_paths;
mod narrow_adoption;
mod nextest_slow;
mod no_doctests;
mod nonverdict;
#[cfg(unix)]
mod ntia;
mod obligations_bound;
mod one_pr;
mod outcome_advice;
mod override_owner;
mod owner_quote;
mod owner_ruling;
mod ratchet_at_call;
mod rest_contract;
mod scheme_follows_judging;
mod tools_outdated;
mod turn_report;
// The decoy is a `#!/bin/sh` script whose permission bits are the mechanism, so
// the subject does not exist off Unix and `PermissionsExt` does not compile
// there — `rules/rust.md`'s stated exception to the `cfg!`-inside-a-case rule,
// and the shape `ntia` above already uses.
mod crate_cut;
mod crate_reach;
#[cfg(unix)]
mod modules_ratchet;
#[cfg(unix)]
mod own_image_spawn;
mod perf_assert;
mod perf_compare;
mod perf_latency;
mod perf_pair;
mod perf_series;
mod permission_events;
mod pin_write;
mod pinned_programs;
mod pipefail_grep;
mod pipeline_shapes;
mod pkl_ca;
mod plan_complete;
mod pointer_only;
mod policy_cache;
mod policy_cache_shared;
mod policy_engine_count;
mod policy_execution;
mod policy_input_narrowing;
mod policy_input_schema;
mod policy_parity;
mod policy_presets;
mod policy_rows;
mod policy_severity;
mod policy_test_suite;
mod policy_tree;
mod policy_walk;
mod policy_whole_set;
mod pr_partition_restated;
#[cfg(unix)]
mod pr_unsubscribed;
mod pr_watch;
mod preapprove;
mod prebuilt_lint;
mod preset_manifest;
mod preset_segments;
mod primitives;
mod privileged_lane;
mod process_group;
mod program_root_declared;
mod program_run_loose;
mod prose_only;
mod prospective_facts;
mod protected_escape;
mod provision;
mod prune_watch;
mod publish_credential;
mod punt_receipt;
mod ratchet;
mod raw_tracker_read;
mod reach_review;
mod ready;
mod ready_deferral;
mod ready_event;
mod ready_routes;
mod rebase;
mod receipt_clean;
mod receipt_conformance;
mod receipt_conformance_traced;
mod receipt_mint_path;
mod receipt_publish;
mod receipt_verified;
mod reclaim_census;
mod reclaim_report_once;
mod record_closes;
mod record_families;
mod record_verdicts;
mod recorder_background;
mod redirect_resolves;
mod reference;
mod reference_coverage;
mod refusal_ceiling;
mod refusal_render_bench;
mod release_assets;
mod release_backfill;
mod release_due;
mod release_hygiene;
mod release_install;
mod release_provision_parity;
mod release_rehearsal;
mod release_settings_gate;
mod release_token_precedence;
mod release_tracking;
mod release_verify;
#[cfg(unix)]
mod released;
mod remedy_authorship;
mod remedy_payload_source;
#[cfg(unix)]
mod render_cli;
mod renovate_carry;
mod repaired_arms;
mod repetition;
mod report_only;
mod result_bound;
mod retirement_doctrine;
mod review_answered;
mod review_dispatched;
mod review_receipt_delta;
mod rule_cost_census;
mod rule_cost_rung;
mod rules_builtin_claims;
mod rules_drift;
mod run_arg_shape;
mod run_shape;
mod run_shape_guard_door;
mod runner_verdict;
mod rust_paths_check;
mod rust_row_references;
mod rustc_wrapper_engine;
#[cfg(unix)]
mod sbom_binary;
mod sbom_inventory;
#[cfg(unix)]
mod sbom_producer;
mod scanner_taxonomy;
mod scratch_hygiene;
mod scratch_names;
mod script_spawn_opaque;
mod secret_redaction;
mod secrets_kind;
mod semver_gate;
mod session_drain;
mod session_ids;
mod session_provisioning;
mod session_reads;
mod session_start;
mod session_watch;
mod setup_never_compiles;
mod shell_authored;
mod shell_banned;
mod shell_retirement;
mod shell_retirement_cost;
mod shell_write_advisory;
mod signing_posture;
mod silent_skip;
mod singleton;
mod singleton_gate;
mod sinks;
mod skill_contract;
mod sleep_ban;
mod snapshots;
#[cfg(unix)]
mod sonar_gate;
mod source_facts;
mod source_scope;
mod spawn_ceilings;
mod spawn_census;
mod spawn_count;
mod spawn_factory;
mod spawn_widening;
mod staged_facts;
mod startup;
mod startup_bootstrap;
mod state_repo_gate;
mod statics_ratchet;
mod step_cover;
mod step_env;
#[cfg(unix)]
mod step_graph;
mod step_journal;
mod step_receipt;
mod stop_posture;
mod stop_watchdog;
mod store_lifecycle;
mod stringly_state_ratchet;
mod stub_portability;
mod submodule;
mod suite_cost_corpus;
mod suite_subjects;
mod surface;
mod sweep_exit_table;
mod symbols;
mod target_consolidation;
mod target_prune;
mod task_callable;
mod task_prose;
mod task_receipt;
mod task_registry;
mod test_cargo_path;
mod test_replay;
mod test_targets;
mod timeout_budget;
mod timeout_drift;
mod todo_promotion;
mod tool_install_locked;
mod tool_selector;
mod tool_verdict_facts;
mod tracked_absent;
#[cfg(unix)]
mod tracker_hygiene;
mod tracker_reading;
mod transcript_corpus;
mod transcript_stop_reason;
mod transcript_tool_result;
mod traversal_chain;
mod truncate_handle;
mod trunk_name;
mod trunk_watch;
mod turn_wake;
mod unit_store;
mod use_graph;
// The whole-tree gates' checks, shared with the `tree-gates` example that runs
// them over this repository (CLOUD-3129 H12); the suites run them over fixtures.
#[path = "../../examples/tree_gates/checks.rs"]
mod tree_checks;
mod vendored_skew;
mod verdict;
mod verdict_registry;
mod verdict_vocabulary;
mod verify_chain;
mod verify_placement;
mod verify_unprovisioned;
mod version_census;
mod walker;
mod wall_clock;
mod wiring_cases;
mod wiring_disarm;
mod wiring_register;
mod word_filters;
mod workflow_shell_census;
mod worktree_hooks;
mod worktree_registration;
mod zero_config;
mod zizmor_split;
