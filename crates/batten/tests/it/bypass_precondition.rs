//! The retired `BATTEN_HOOK_BYPASS` opens no class, over the registry this
//! repository ships.
//!
//! CLOUD-1357 narrowed the hatch to classes declaring no override route; it is
//! now removed for all of them. `bypass_scrub.rs` proves that over a fixture's
//! one row. This tier proves it over the LIVE root, where the question means
//! something: a class with an override precondition, a class with none, and the
//! protected-path class each still refuse with the variable set.

// Panicking on setup failure is the idiomatic way for a test to fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;

/// A class that declares an `override` route with a precondition, and is raised
/// on the mediated boundary. `batten.toml`'s `branch write unsafe` row.
const PRECONDITIONED: &str = "branch write unsafe";
/// The same, spelled as a command this repository refuses.
const PRECONDITIONED_CALL: &str = "git push --force-with-lease origin main";

/// A class with NO override route, raised on the same boundary by the vendored
/// `trunk-based` preset — the kind CLOUD-1357 left the hatch open for.
const BARE: &str = "trunk push forced";
/// The same, spelled as a command.
const BARE_CALL: &str = "git push --force origin main";

fn payload(command: &str) -> String {
    let encoded = batten_facts::json::to_string(command).expect("a command is encodable");
    format!(
        "{{\"hook_event_name\":\"PreToolUse\",\"tool_name\":\"Bash\",\
         \"tool_input\":{{\"command\":{encoded}}}}}"
    )
}

/// Adjudicate over the compiled binary at the real root, with the hatch set or
/// not, and hand back the exit code and what was written to stderr.
///
/// `common::batten()` scrubs every row-declared hatch, so `hatch` is the only
/// way the retired name is present.
fn adjudicate(command: &str, hatch: bool) -> (Option<i32>, String) {
    // IN-PROCESS (CLOUD-2904). The hatch could only open a class by being
    // read: by a committed row, or by the boundary or decision source. Neither
    // names it, so the decision with it set is the decision without it.
    if hatch {
        // `hook name dead` FORBIDS the name, so its own row names it; that
        // ONE row is dropped and every other byte of the config is held to
        // naming nothing. Another row's pattern or exclude still fails here.
        let mut config: toml::Table =
            toml::from_str(&common::committed_config_text()).expect("batten.toml is TOML");
        if let Some(rows) = config.get_mut("rule").and_then(toml::Value::as_array_mut) {
            rows.retain(|row| {
                row.get("id").and_then(toml::Value::as_str) != Some("hook name dead")
            });
        }
        let rest = toml::to_string(&config).expect("the config re-serialises");
        assert!(
            !rest.contains("BATTEN_HOOK_BYPASS"),
            "a row other than `hook name dead` names the hatch"
        );
        for source in ["crates/batten/src/lib.rs", "crates/batten/src/hook.rs"] {
            let text = batten::fsio::stream::source_text(common::at_root(source))
                .expect("read the source");
            assert!(
                !text.contains("BATTEN_HOOK_BYPASS"),
                "{source} reads the hatch"
            );
        }
    }
    match common::decided(&payload(command)) {
        Some((word, cause)) if word == "deny" || word == "ask" => (Some(2), cause),
        _ => (Some(0), String::new()),
    }
}

/// SHOWN ABLE TO FAIL: against the build before the removal, the bare class
/// exited `0` with the variable set, which is the case CLOUD-1357 left open.
#[test]
fn the_retired_hatch_opens_no_class() {
    // The protected-path arm holds only while the committed set is declared.
    let mut cases = vec![(BARE_CALL, BARE), (PRECONDITIONED_CALL, PRECONDITIONED)];
    if crate::common::committed_protected_declared() {
        cases.push(("rm batten.toml", "path write refused"));
    }
    for (call, class) in cases {
        let (code, cause) = adjudicate(call, true);
        assert_eq!(
            code,
            Some(2),
            "{class} must refuse with the name set\n{cause}"
        );
        assert!(cause.contains(class), "and under its own class\n{cause}");
        let (plain, _) = adjudicate(call, false);
        assert_eq!(plain, Some(2), "and without it: {class}");
    }
}
