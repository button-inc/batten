//! `http.send` does not answer in the evaluator's closure (CLOUD-831).
//!
//! THE DISCRIMINATOR (CLOUD-418): `evaluator-io-record` runs this case with
//! `--features regorus/http` and requires it to FAIL, which shows that the
//! absence `batten`'s `no_evaluator_feature_admits_io` asserts on the shipped
//! build is the feature's absence, not a broken fixture. The control proves the
//! engine denies at all, so a refusal below is attributable.

const CONTROL: &str = r#"
package batten

import rego.v1

deny contains "builtin in the closure" if {
    count([1]) == 1
}
"#;

const REACHES_THE_NETWORK: &str = r#"
package batten

import rego.v1

deny contains "reached the network" if {
    http.send({"method": "get", "url": "http://example.invalid/"})
}
"#;

/// How many denials `rego` produces, or why it could not be evaluated.
fn denials(rego: &str) -> Result<usize, String> {
    let mut engine = regorus::Engine::new();
    engine
        .add_policy("probe.rego".to_owned(), rego.to_owned())
        .map_err(|refused| format!("{refused:#}"))?;
    let answer = engine
        .eval_rule("data.batten.deny".to_owned())
        .map_err(|refused| format!("{refused:#}"))?;
    Ok(answer.as_set().map_or(0, regorus::value::Set::len))
}

#[test]
fn the_network_builtin_does_not_answer() {
    assert_eq!(
        denials(CONTROL),
        Ok(1),
        "the control must deny, or a refusal below is unattributable"
    );
    // THE REFUSAL MUST BE THE BUILTIN'S ABSENCE, not any error: with `http` on,
    // `http.send` resolves and fails on the network instead, which an "any
    // error passes" assertion read as green (the first probe run, 16 Dec).
    let refused = match denials(REACHES_THE_NETWORK) {
        Err(refused) => refused,
        Ok(count) => panic!(
            "a module invoking `http.send` evaluated ({count} denials): `http` is in the closure"
        ),
    };
    assert!(
        refused.contains("could not find function http.send"),
        "`http.send` must be refused as an unknown function, got: {refused}"
    );
}
