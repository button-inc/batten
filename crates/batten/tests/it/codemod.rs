//! `codemod`'s contract: a rewrite changes the edited token and nothing else,
//! and a source the parser rejects is could-not-look (CLOUD-1580).
//!
//! # The fixture is built to break a splicer
//!
//! A string literal carrying `.gen()` comes BEFORE the real call, and a doc
//! comment names `gen`. A byte splice at the first textual match lands in the
//! string, so the declared `codemod-splices-bytes` mutation reddens
//! `a_rename_changes_only_the_edited_token`, while a tree edit touches only the
//! call. `gen_range`, a trailing comment on the edited line and mixed tab and
//! 8-space indentation are all there to be left alone.
//
// The obligations CLOUD-1580's Ready block binds. The rows themselves are swept
// from `crates/batten-base/src/codemod.rs`, the file they mutate:

// Panicking on setup failure is the idiomatic way for a test to fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use batten::codemod::{self, CouldNotLook, Edition};

use crate::common;

const SRC: &str = "\
/// Draws a value. The retired API spelled this `gen`.
fn draw(rng: &mut impl Rng) -> u32 {
\tlet note = \"call .gen() here\";
        let span = rng.gen_range(0..10);
\tlet value: u32 = rng.gen(); // the one call to migrate
        value + span + note.len() as u32
}
";

#[test]
fn a_rename_changes_only_the_edited_token() {
    let edited = codemod::rename_method_calls(SRC, Edition::E2021, "gen", "random").unwrap();
    assert_eq!(
        edited,
        SRC.replacen("rng.gen()", "rng.random()", 1),
        "only the method call's own name may change",
    );
    assert!(
        edited.contains("\"call .gen() here\""),
        "the string literal is untouched"
    );
    assert!(
        edited.contains("rng.gen_range(0..10)"),
        "a longer name is not a match"
    );
    assert!(
        edited.contains("spelled this `gen`"),
        "the doc comment is untouched"
    );
    assert!(
        edited.contains("// the one call to migrate"),
        "the trailing comment survives"
    );
}

/// Fails by: `within` ignored, so the chain a case spells for its own fixture
/// collapses with the methods' chain; or a named function's chain kept, a
/// method named in `within` matched only at the top level and not inside an
/// `impl`, or a nested closure inside a named function skipped.
#[test]
fn a_chain_collapses_only_inside_the_functions_named() {
    let source = "\
impl Suite for Real {
    fn list(&self) -> Ran {
        spawn(&current().unwrap_or_else(open), \"list\")
    }
    fn run(&self) -> Ran {
        let go = || spawn(&host::current().unwrap_or_else(open), \"run\");
        go()
    }
}
fn a_case() {
    record(&current().unwrap_or_else(open));
}
fn lister() -> Ran {
    spawn(&current().unwrap_or_else(open), \"list\")
}
";
    let edited = codemod::collapse_chain_within(
        source,
        Edition::E2024,
        ("current", &[], "unwrap_or_else"),
        ("self.env()", &["list", "run"]),
    )
    .unwrap();
    assert_eq!(
        edited,
        source
            .replacen(
                "spawn(&current().unwrap_or_else(open), \"list\")",
                "spawn(&self.env(), \"list\")",
                1
            )
            .replacen(
                "spawn(&host::current().unwrap_or_else(open), \"run\")",
                "spawn(&self.env(), \"run\")",
                1
            )
    );
    assert_eq!(
        codemod::collapse_chain_within(
            &edited,
            Edition::E2024,
            ("current", &[], "unwrap_or_else"),
            ("self.env()", &["list", "run"]),
        )
        .unwrap(),
        edited,
        "a second pass rewrites nothing"
    );
}

/// Fails by: a chain collapsed that calls a method outside the set (`.env`),
/// repeats one, misses one, or starts from another root; an argument's text
/// not carried verbatim; or a chain nested in another's argument edited under
/// the outer one's replacement.
#[test]
fn a_whole_chain_collapses_into_its_template_and_no_other() {
    // THE ROOT IS NEUTRAL (`spawn`), so this source is never a binary-spawn
    // call site the spawn ratchet counts.
    let source = "\
fn f(d: &Path) {
    let a = common::spawn().current_dir(d).args([\"check\", &x]).streamed_output();
    let b = spawn().current_dir(d).env(\"K\", \"v\").args([\"y\"]).streamed_output();
    let c = spawn().current_dir(d).args([\"y\"]).args([\"z\"]).streamed_output();
    let e = spawn().args([\"y\"]).streamed_output();
    let g = other().current_dir(d).args([\"y\"]).streamed_output();
    let h = spawn().current_dir(spawn().current_dir(d).args([\"i\"]).streamed_output()).args([\"o\"]).streamed_output();
}
";
    let edited = codemod::collapse_chain(
        source,
        Edition::E2024,
        ("spawn", &["current_dir", "args"], "streamed_output"),
        "common::run_in_output($current_dir, $args)",
    )
    .unwrap();
    assert_eq!(
        edited,
        source
            .replacen(
                "common::spawn().current_dir(d).args([\"check\", &x]).streamed_output()",
                "common::run_in_output(d, [\"check\", &x])",
                1
            )
            .replacen(
                "spawn().current_dir(spawn().current_dir(d).args([\"i\"]).streamed_output()).args([\"o\"]).streamed_output()",
                "common::run_in_output(spawn().current_dir(d).args([\"i\"]).streamed_output(), [\"o\"])",
                1
            )
    );
}

#[test]
fn invalid_rust_is_could_not_look() {
    let broken = "fn draw(rng: &mut R) -> u32 { rng.gen( }\n";
    let answer = codemod::rename_method_calls(broken, Edition::E2021, "gen", "random");
    assert!(
        matches!(answer, Err(CouldNotLook { errors }) if errors > 0),
        "a source the parser rejects is never rewritten, and never passed through as if it were clean: {answer:?}",
    );
}

/// Fails by: the refusal rendered as nothing, so the reader learns no count.
#[test]
fn could_not_look_renders_its_count_and_never_the_messages() {
    assert_eq!(
        CouldNotLook { errors: 3 }.to_string(),
        "the source does not parse (3 error(s)), so no rewrite was attempted"
    );
}

#[test]
fn the_edition_is_an_input() {
    // `gen` is a keyword in 2024, so the same source is could-not-look there
    // and clean under 2021. That is why the edition has no default.
    assert!(codemod::rename_method_calls(SRC, Edition::E2024, "gen", "random").is_err());
    assert!(codemod::rename_method_calls(SRC, Edition::E2021, "gen", "random").is_ok());
}

#[test]
fn an_absent_method_changes_nothing() {
    let edited = codemod::rename_method_calls(SRC, Edition::E2021, "fill_bytes", "fill").unwrap();
    assert_eq!(edited, SRC);
}

#[test]
fn every_matching_call_is_renamed() {
    let src = "fn f(a: &mut R, b: &mut R) { a.gen(); b.gen(); }\n";
    let edited = codemod::rename_method_calls(src, Edition::E2021, "gen", "random").unwrap();
    assert_eq!(
        edited,
        "fn f(a: &mut R, b: &mut R) { a.random(); b.random(); }\n"
    );
}

/// CLOUD-2692: a call through a named path is redirected, arguments and every
/// other byte kept, while the same name in a `use`, a comment, a string, a
/// longer path or a method call is left alone.
#[test]
fn a_named_call_path_is_redirected_and_nothing_else() {
    const SOURCE: &str = r#"use std::fs::read_to_string;
// fs::read_to_string(a) in a comment
fn f(p: &str) -> String {
    let _s = "fs::read_to_string(x)";
    let _l = fs::read_to_string_lossy(p);
    let _m = reader.read_to_string(&mut buf);
    let a = fs::read_to_string(p).unwrap();
    let b = std::fs::read_to_string( p ).unwrap();
    assert_eq!(std::fs::read_to_string(p).unwrap(), "in a macro");
    assert!(x::fs::read_to_string(p).is_ok(), "fs::read_to_string(y)");
    a + &b
}
"#;
    let edited = codemod::redirect_calls(
        SOURCE,
        Edition::E2021,
        &["fs::read_to_string", "std::fs::read_to_string"],
        "crate::io::read_to_string",
    )
    .unwrap();
    assert!(
        edited.contains("let a = crate::io::read_to_string(p).unwrap();"),
        "{edited}"
    );
    assert!(
        edited.contains("let b = crate::io::read_to_string( p ).unwrap();"),
        "{edited}"
    );
    // Inside a macro's arguments too, and only the path's own bytes change.
    assert!(
        edited.contains("assert_eq!(crate::io::read_to_string(p).unwrap(), \"in a macro\");"),
        "{edited}"
    );
    for kept in [
        "x::fs::read_to_string(p)",
        "\"fs::read_to_string(y)\"",
        "use std::fs::read_to_string;",
        "// fs::read_to_string(a) in a comment",
        "\"fs::read_to_string(x)\"",
        "fs::read_to_string_lossy(p)",
        "reader.read_to_string(&mut buf)",
    ] {
        assert!(edited.contains(kept), "{kept} kept: {edited}");
    }
    // Nothing to redirect is byte-identical.
    let none = "fn g() {}\n";
    assert_eq!(
        codemod::redirect_calls(none, Edition::E2021, &["fs::read"], "crate::io::read").unwrap(),
        none
    );
}

/// A REDIRECT NAMED TO SOME FUNCTIONS moves only the calls inside them, macro
/// arguments included, and leaves the same call in any other function.
///
/// Fails by: `within` ignored (the kept function rewritten), or applied to
/// the call expressions alone (the macro argument in a named one kept).
#[test]
fn a_redirect_within_named_functions_moves_only_theirs() {
    const SOURCE: &str = "fn moved() { let h = host(a); assert!(host(b).ok()); }\n\
                          fn kept() { let h = host(c); }\n";
    let edited =
        codemod::redirect_calls_within(SOURCE, Edition::E2021, (&["host"], "memory"), &["moved"])
            .unwrap();
    assert_eq!(
        edited,
        "fn moved() { let h = memory(a); assert!(memory(b).ok()); }\n\
         fn kept() { let h = host(c); }\n"
    );
}

/// A DISK QUESTION ASKED OF THE SEAM (#1276 AU31): an argument-less
/// `recv.exists()` inside a named function becomes `files.exists(&recv)`, a
/// borrowed receiver passed as written; a call with arguments, a free function
/// of the same name, a string, a comment, a macro's tokens and the same call in
/// another function are kept.
///
/// Fails by: `within` ignored, a call with arguments rewritten, a free
/// function or text matched, or a borrow doubled.
#[test]
fn a_path_question_moves_onto_the_seam_inside_named_functions() {
    const SOURCE: &str = "fn moved(p: &Path) {\n\
                          \x20   let a = p.join(\"x\").exists();\n\
                          \x20   let b = (&p).is_dir();\n\
                          \x20   let c = p.exists_in(q);\n\
                          \x20   let d = set.contains(p);\n\
                          \x20   let e = exists();\n\
                          \x20   let s = \"p.exists()\"; // p.is_file()\n\
                          \x20   assert!(p.is_file());\n\
                          \x20   let f = p.is_file::<X>();\n\
                          }\n\
                          fn kept(p: &Path) { let a = p.exists(); }\n";
    let edited = codemod::method_to_call(
        SOURCE,
        Edition::E2021,
        (&["exists", "is_dir", "is_file"], "files."),
        &["moved"],
    )
    .unwrap();
    assert_eq!(
        edited,
        "fn moved(p: &Path) {\n\
         \x20   let a = files.exists(&p.join(\"x\"));\n\
         \x20   let b = files.is_dir(&p);\n\
         \x20   let c = p.exists_in(q);\n\
         \x20   let d = set.contains(p);\n\
         \x20   let e = exists();\n\
         \x20   let s = \"p.exists()\"; // p.is_file()\n\
         \x20   assert!(p.is_file());\n\
         \x20   let f = p.is_file::<X>();\n\
         }\n\
         fn kept(p: &Path) { let a = p.exists(); }\n"
    );
    assert_eq!(
        codemod::method_to_call(
            &edited,
            Edition::E2021,
            (&["exists", "is_dir"], "files."),
            &["moved"]
        )
        .unwrap(),
        edited,
        "a second run rewrites nothing"
    );
}

/// A DISK QUESTION INSIDE A MACRO (schema 1.29) moves onto the seam as one
/// outside does: the receiver is read back over its whole chain and stops at
/// the operator, comma, keyword or group before it.
///
/// Fails by: a receiver cut short or run past its operand, a negation or a
/// neighbouring argument swallowed, a string or a call with arguments matched,
/// or another function's macro rewritten.
#[test]
fn a_path_question_inside_a_macro_moves_onto_the_seam() {
    let body = |calls: [&str; 9]| {
        format!(
            "fn moved(p: &Path) {{\n    {}\n}}\nfn kept(p: &Path) {{ assert!(p.exists()); }}\n",
            calls.join("\n    ")
        )
    };
    let source = body([
        "assert!(p.exists());",
        "assert!(!root.join(\"p.exists()\").exists(), \"{p}\", p.is_file());",
        "assert!(self.root.at[0].parent()?.is_file() && p.exists());",
        "assert_eq!((a, crate::x::at(p).exists()), (b, !p.is_file()));",
        "assert!((&p).exists() || (*p).exists());",
        "assert!(p.exists(q) || p.exists_in() || exists());",
        "assert!(matches!(p.exists(), true));",
        "assert!(if p.exists() { p.is_file() } else { false });",
        "let s = \"p.exists()\"; // assert!(p.exists())",
    ]);
    let edit = |text: &str| {
        codemod::method_to_call_in_macros(
            text,
            Edition::E2021,
            (&["exists", "is_file"], "files."),
            &["moved"],
        )
        .unwrap()
    };
    let edited = edit(&source);
    assert_eq!(
        edited,
        body([
            "assert!(files.exists(&p));",
            "assert!(!files.exists(&root.join(\"p.exists()\")), \"{p}\", files.is_file(&p));",
            "assert!(files.is_file(&self.root.at[0].parent()?) && files.exists(&p));",
            "assert_eq!((a, files.exists(&crate::x::at(p))), (b, !files.is_file(&p)));",
            "assert!(files.exists(&p) || files.exists(&(*p)));",
            "assert!(p.exists(q) || p.exists_in() || exists());",
            "assert!(matches!(files.exists(&p), true));",
            "assert!(if files.exists(&p) { files.is_file(&p) } else { false });",
            "let s = \"p.exists()\"; // assert!(p.exists())",
        ])
    );
    assert_eq!(edit(&edited), edited, "a second run rewrites nothing");
}

/// A BLOCK'S COPIES BECOME ITS HELPER'S CALL (schema 1.21): a `let` of the
/// named binding whose initializer is the block, inside a listed function, is
/// respelled; the same expression bound to another name, outside the listed
/// functions, as an argument or in a string is kept.
///
/// Fails by: another binding, another function, an argument or a string
/// rewritten, or a copy differing only in whitespace missed.
#[test]
fn a_blocks_copies_become_its_helpers_call() {
    const SOURCE: &str = "fn one(n: u8) -> bool {\n\
                          \x20   let s = \"n.checked_sub(1).is_some()\";\n\
                          \x20   let bare = n\n\
                          \x20       .checked_sub(1).is_some();\n\
                          \x20   let other = n.checked_sub(1).is_some();\n\
                          \x20   keep(n.checked_sub(1).is_some());\n\
                          \x20   bare\n\
                          }\n\
                          fn two(n: u8) -> bool { let bare = n.checked_sub(1).is_some(); bare }\n\
                          fn three(n: u8) -> bool { let bare = n.checked_sub(1).is_some(); bare }\n";
    let edited = codemod::replace_let_initializer(
        SOURCE,
        Edition::E2021,
        ("bare", "n.checked_sub(1).is_some()", "helper(n)"),
        &["one", "two"],
    )
    .unwrap();
    assert_eq!(
        edited,
        "fn one(n: u8) -> bool {\n\
         \x20   let s = \"n.checked_sub(1).is_some()\";\n\
         \x20   let bare = helper(n);\n\
         \x20   let other = n.checked_sub(1).is_some();\n\
         \x20   keep(n.checked_sub(1).is_some());\n\
         \x20   bare\n\
         }\n\
         fn two(n: u8) -> bool { let bare = helper(n); bare }\n\
         fn three(n: u8) -> bool { let bare = n.checked_sub(1).is_some(); bare }\n"
    );
    assert_eq!(
        codemod::replace_let_initializer(
            &edited,
            Edition::E2021,
            ("bare", "n.checked_sub(1).is_some()", "helper(n)"),
            &["one", "two"],
        )
        .unwrap(),
        edited,
        "a second run rewrites nothing"
    );
}

/// A FIELD ACCESS IS ROUTED THROUGH THE HELD VALUE, AND NOTHING ELSE (schema
/// 1.22): `self.parses` and `cache.parses` read through `state`; a method of
/// the same name, a declaration, a struct literal's field, a longer name, a
/// string, a comment, an access already routed and one outside the functions
/// named are kept, and a second run rewrites nothing.
#[test]
fn a_field_access_is_routed_through_the_held_value() {
    const SOURCE: &str = "struct C { parses: u8, state: S }\n\
                          impl C {\n\
                          \x20   fn parses(&self) -> u8 { self.parses }\n\
                          \x20   fn count(&self, cache: &C) -> u8 {\n\
                          \x20       let s = \"self.parses\"; // self.parses\n\
                          \x20       let c = C { parses: 1, state: S };\n\
                          \x20       keep(self.parses_total, self.parses());\n\
                          \x20       self.state.parses + cache.parses\n\
                          \x20   }\n\
                          }\n\
                          fn other(c: &C) -> u8 { c.parses }\n";
    let routed = |text: &str| {
        codemod::route_field_access(
            text,
            Edition::E2021,
            (&["parses"], "state"),
            &["parses", "count"],
        )
        .unwrap()
    };
    let edited = routed(SOURCE);
    assert_eq!(
        edited,
        "struct C { parses: u8, state: S }\n\
         impl C {\n\
         \x20   fn parses(&self) -> u8 { self.state.parses }\n\
         \x20   fn count(&self, cache: &C) -> u8 {\n\
         \x20       let s = \"self.parses\"; // self.parses\n\
         \x20       let c = C { parses: 1, state: S };\n\
         \x20       keep(self.parses_total, self.parses());\n\
         \x20       self.state.parses + cache.state.parses\n\
         \x20   }\n\
         }\n\
         fn other(c: &C) -> u8 { c.parses }\n"
    );
    assert_eq!(routed(&edited), edited, "a second run rewrites nothing");
}

/// AN EXPRESSION IS RESPELLED WHOLE, AND ONLY AS AN EXPRESSION (schema 1.24): at
/// the head of a chain and across a line break; another receiver, a longer
/// field, a call of the same name, a string, a comment and a function outside
/// `within` are kept, inside a macro's arguments as outside them, and a second
/// run rewrites nothing.
#[test]
fn an_expression_is_respelled_wherever_it_is_one() {
    const SOURCE: &str = "fn read(c: &C) -> bool {\n\
                          \x20   let s = \"c.state.on\"; // c.state.on\n\
                          \x20   keep(d.c.state.on, c.state.on_disk, dbg!((c.state . on, 1)));\n\
                          \x20   dbg!(d.c.state.on, c.state.on_disk, c.state.on(), \"c.state.on\");\n\
                          \x20   dbg!(c.state.on.load(), /* c.state.on */ c.state /* why */ .on);\n\
                          \x20   dbg!(K { on: c.state.on, off: a::c.state.on });\n\
                          \x20   c.state\n\
                          \x20       .on.load()\n\
                          }\n\
                          fn other(c: &C) -> u8 { c.state.on }\n";
    let respelled = |text: &str| {
        codemod::respell_expression(text, Edition::E2021, ("c.state.on", "c.is_on()"), &["read"])
            .unwrap()
    };
    let edited = respelled(SOURCE);
    assert_eq!(
        edited,
        "fn read(c: &C) -> bool {\n\
         \x20   let s = \"c.state.on\"; // c.state.on\n\
         \x20   keep(d.c.state.on, c.state.on_disk, dbg!((c.is_on(), 1)));\n\
         \x20   dbg!(d.c.state.on, c.state.on_disk, c.state.on(), \"c.state.on\");\n\
         \x20   dbg!(c.is_on().load(), /* c.state.on */ c.state /* why */ .on);\n\
         \x20   dbg!(K { on: c.is_on(), off: a::c.state.on });\n\
         \x20   c.is_on().load()\n\
         }\n\
         fn other(c: &C) -> u8 { c.state.on }\n"
    );
    assert_eq!(respelled(&edited), edited, "a second run rewrites nothing");
}

/// A NAMED FUNCTION LOSES ITS `const`, AND NOTHING ELSE DOES (schema 1.22): a
/// `const` item, a `const` block, another function's qualifier and a string
/// are kept, and a second run rewrites nothing.
#[test]
fn a_named_function_loses_its_const_qualifier() {
    const SOURCE: &str = "const LIMIT: u8 = 3;\n\
                          impl C {\n\
                          \x20   pub const fn memo(&self) -> &M { &self.state.memo }\n\
                          \x20   pub const fn keep(&self) -> u8 { const { 1 } }\n\
                          \x20   const fn census(&self) -> &R { let s = \"const fn census\"; &self.r }\n\
                          }\n";
    let dropped =
        |text: &str| codemod::drop_const_fn(text, Edition::E2021, &["memo", "census"]).unwrap();
    let edited = dropped(SOURCE);
    assert_eq!(
        edited,
        "const LIMIT: u8 = 3;\n\
         impl C {\n\
         \x20   pub fn memo(&self) -> &M { &self.state.memo }\n\
         \x20   pub const fn keep(&self) -> u8 { const { 1 } }\n\
         \x20   fn census(&self) -> &R { let s = \"const fn census\"; &self.r }\n\
         }\n"
    );
    assert_eq!(dropped(&edited), edited, "a second run rewrites nothing");
}

/// ONE PARSE THREADS EVERY NAME AS ONE PASS PER NAME DID (CLOUD-2904): calls
/// nested inside each other, a definition already taking the parameter (its
/// calls left), a name the source never spells, a call in a macro's tokens and
/// a string naming a call all come out as threading the names one at a time.
///
/// Fails by: a name after the first left unthreaded, a nested call's insert
/// lost to its outer call's, the already-threaded name's calls given a second
/// argument, or the string rewritten.
#[test]
fn one_parse_threads_every_name_as_a_pass_per_name_did() {
    const SOURCE: &str = "fn f(x: u8) -> u8 { x }\n\
                          fn g(x: u8) -> u8 { x }\n\
                          fn h(env: &Env, x: u8) -> u8 { x }\n\
                          fn uses(x: u8) -> u8 {\n\
                          \x20   let s = \"f(g(x))\";\n\
                          \x20   let n = f(g(h(env, x)));\n\
                          \x20   assert_eq!(g(x), f(x));\n\
                          \x20   n\n\
                          }\n";
    let names = ["f", "g", "h", "never_spelled"];
    let spelling = ("env: &Env", "env", "&Env::sealed()");
    let one_parse =
        codemod::add_leading_arguments_among(SOURCE, Edition::E2021, &names, spelling, &[], &names)
            .unwrap();
    let per_name = names.iter().fold(SOURCE.to_owned(), |text, name| {
        codemod::add_leading_argument_among(&text, Edition::E2021, name, spelling, &[], &names)
            .unwrap()
    });
    assert_eq!(one_parse, per_name);
    assert_eq!(
        one_parse,
        "fn f(env: &Env, x: u8) -> u8 { x }\n\
         fn g(env: &Env, x: u8) -> u8 { x }\n\
         fn h(env: &Env, x: u8) -> u8 { x }\n\
         fn uses(x: u8) -> u8 {\n\
         \x20   let s = \"f(g(x))\";\n\
         \x20   let n = f(env, g(env, h(env, x)));\n\
         \x20   assert_eq!(g(env, x), f(env, x));\n\
         \x20   n\n\
         }\n"
    );
}

/// A BARE CALL AFTER AN OBJECT KEY IN A MACRO'S TOKENS IS THREADED
/// (`json!({"k": f(x)})`): a lone `:` separates; only `::` qualifies, so a
/// path's later segment of the same name is still kept.
///
/// Fails by: the keyed call left unthreaded, or `other::f(x)` threaded.
#[test]
fn a_bare_call_after_an_object_key_in_a_macro_is_threaded() {
    const SOURCE: &str = "fn f(x: u8) -> u8 { x }\n\
                          fn g(x: u8) -> String {\n\
                          \x20   json!({\"a\": f(x), \"b\": other::f(x)}).to_string()\n\
                          }\n";
    let edited = codemod::add_leading_argument(
        SOURCE,
        Edition::E2021,
        "f",
        ("env: &Env", "env", "&Env::sealed()"),
    )
    .unwrap();
    assert_eq!(
        edited,
        "fn f(env: &Env, x: u8) -> u8 { x }\n\
         fn g(x: u8) -> String {\n\
         \x20   json!({\"a\": f(env, x), \"b\": other::f(x)}).to_string()\n\
         }\n"
    );
}

/// A METHOD TAKES A RUN'S VALUE (schema 1.20): its definition takes the
/// parameter after `self`, every method call of that name passes the argument
/// first — a test's call the test argument, a call inside a macro's tokens
/// too — and a free function, a path call, a string and a comment of the same
/// name are kept.
///
/// Fails by: the free function given the parameter, the path call or the
/// string rewritten, the macro's call missed, the test call passing `env`, or
/// a second run adding a second argument.
#[test]
fn a_method_takes_the_runs_value_after_self() {
    const SOURCE: &str = "impl Local {\n\
                          \x20   fn holder(&self) -> String { self.mint(\"x\") }\n\
                          \x20   fn mint(&self, at: &str) -> String { at.into() }\n\
                          }\n\
                          fn holder() {}\n\
                          fn uses(local: &Local, env: &Env) {\n\
                          \x20   let a = local.holder();\n\
                          \x20   let b = Local::holder(local);\n\
                          \x20   let c = holder();\n\
                          \x20   let s = \"local.holder()\"; // local.holder()\n\
                          \x20   assert!(!local.holder().is_empty());\n\
                          }\n\
                          #[cfg(test)]\n\
                          mod tests {\n\
                          \x20   #[test]\n\
                          \x20   fn t() { let l = Local; assert_eq!(l.holder(), l.holder()); }\n\
                          }\n";
    let edited = codemod::add_method_argument(
        SOURCE,
        Edition::E2021,
        "holder",
        ("env: &Env", "env", "&Env::sealed()"),
    )
    .unwrap();
    assert_eq!(
        edited,
        "impl Local {\n\
         \x20   fn holder(&self, env: &Env) -> String { self.mint(\"x\") }\n\
         \x20   fn mint(&self, at: &str) -> String { at.into() }\n\
         }\n\
         fn holder() {}\n\
         fn uses(local: &Local, env: &Env) {\n\
         \x20   let a = local.holder(env);\n\
         \x20   let b = Local::holder(local);\n\
         \x20   let c = holder();\n\
         \x20   let s = \"local.holder()\"; // local.holder()\n\
         \x20   assert!(!local.holder(env).is_empty());\n\
         }\n\
         #[cfg(test)]\n\
         mod tests {\n\
         \x20   #[test]\n\
         \x20   fn t() { let l = Local; assert_eq!(l.holder(&Env::sealed()), l.holder(&Env::sealed())); }\n\
         }\n"
    );
    assert_eq!(
        codemod::add_method_argument(
            &edited,
            Edition::E2021,
            "holder",
            ("env: &Env", "env", "&Env::sealed()"),
        )
        .unwrap(),
        edited,
        "a second run rewrites nothing"
    );
}

/// A LEADING ARGUMENT THREADED THROUGH ONE FUNCTION: its definition takes the
/// parameter first, every call passes the argument first, an empty list takes
/// it alone, and a method or another function of the same last name is kept.
/// A `let`-else read used only by `.lines()` moves onto the streamed line
/// iterator; a binding used any other way is left (S1).
///
/// Fails by: a read with another use of its text rewritten, another consumer
/// or a longer path touched, an adapter dropped, a defaulted read folded
/// without the consumer's say-so, or a second run changing anything.
#[test]
fn a_read_whose_one_use_is_a_consumer_folds_into_its_streamed_read() {
    const DIGEST: codemod::Fold<'static> = codemod::Fold {
        read: "crate::fsio::read",
        consumer: "tools::digest",
        to: "tools::digest_file",
        bind: "digested",
        empty_is_default: false,
    };
    const SOURCE: &str = "fn a(p: &Path) -> Option<String> {\n\
        let Ok(bytes) = crate::fsio::read(p.join(\"x\")) else { return None; };\n\
        let key = record_key(&tools::digest(&bytes));\n\
        let Ok(kept) = crate::fsio::read(p) else { return None; };\n\
        let both = (tools::digest(&kept), kept.len());\n\
        let Ok(shown) = crate::fsio::read(p) else { return None; };\n\
        let d = tools::digest(&shown);\n\
        println!(\"{shown:?}\");\n\
        let empty = crate::fsio::read(p).unwrap_or_default();\n\
        let e = tools::digest(&empty);\n\
        let Ok(other) = x::fsio::read(p) else { return None; };\n\
        let o = tools::digest(&other);\n\
        let Ok(hashed) = crate::fsio::read(p) else { return None; };\n\
        let h = sha(&hashed);\n\
        Some(key)\n\
        }\n";
    let once = codemod::fold_read(SOURCE, Edition::E2024, DIGEST).expect("parses");
    assert_eq!(
        once,
        SOURCE
            .replace(
                "let Ok(bytes) = crate::fsio::read(",
                "let Ok(digested) = tools::digest_file("
            )
            .replace("&tools::digest(&bytes)", "&digested")
    );
    let twice = codemod::fold_read(&once, Edition::E2024, DIGEST).expect("parses");
    assert_eq!(twice, once, "a second run rewrites nothing");
}

/// Fails by: an adapter dropped, a defaulted read left whole once the
/// consumer agrees empty text answers its default, or a read with an
/// `or_else` fallback folded (the fallback is a second read).
#[test]
fn a_folded_read_keeps_every_adapter() {
    const PIN: codemod::Fold<'static> = codemod::Fold {
        read: "crate::fsio::read_to_string",
        consumer: "engine::declared",
        to: "engine::declared_file",
        bind: "pin",
        empty_is_default: true,
    };
    const PINS: &str = "fn b(p: &Path) -> Result<Option<Pin>> {\n\
        let ta = crate::fsio::read_to_string(p).ok()?;\n\
        let a = engine::declared(&ta);\n\
        let tb = crate::fsio::read_to_string(p)?;\n\
        let b = engine::declared(&tb);\n\
        let tc = crate::fsio::read_to_string(p).unwrap_or_default();\n\
        let c = engine::declared(&tc);\n\
        let td = crate::fsio::read_to_string(p).or_else(|_| crate::fsio::read_to_string(q)).ok()?;\n\
        let d = engine::declared(&td);\n\
        Ok(a)\n\
        }\n";
    assert_eq!(
        codemod::fold_read(PINS, Edition::E2024, PIN).expect("parses"),
        "fn b(p: &Path) -> Result<Option<Pin>> {\n\
        let pin = engine::declared_file(p).ok()?;\n\
        let a = pin;\n\
        let pin = engine::declared_file(p)?;\n\
        let b = pin;\n\
        let pin = engine::declared_file(p).unwrap_or_default();\n\
        let c = pin;\n\
        let td = crate::fsio::read_to_string(p).or_else(|_| crate::fsio::read_to_string(q)).ok()?;\n\
        let d = engine::declared(&td);\n\
        Ok(a)\n\
        }\n"
    );
}

/// Fails by: a binding with a second use rewritten (it would no longer be a
/// `String`), a non-`let`-else read rewritten, a method named `lines` on
/// something else touched, or a second run changing anything.
#[test]
fn a_lines_only_read_moves_onto_the_line_stream() {
    const READ: &str = "crate::fsio::read_to_string";
    const TO: &str = "crate::fsio::stream::lines";
    const TRIED: &str = "fn c(p: &Path) -> io::Result<()> {\n\
        let text = crate::fsio::read_to_string(p)?;\n\
        for line in text.lines() { use_it(&line); }\n\
        let n = crate::fsio::read_to_string(p)?.lines().count();\n\
        Ok(())\n\
        }\n";
    const ADAPTED: &str = "fn b(p: &Path) -> Option<u8> {\n\
        let n = crate::fsio::read_to_string(p).unwrap().lines().count();\n\
        for line in crate::fsio::read_to_string(p).unwrap_or_default().lines() {}\n\
        let hit = crate::fsio::read_to_string(p).ok()?.lines().any(|l| l == \"x\");\n\
        let kept = crate::fsio::read_to_string(p)?.lines().count();\n\
        let mapped = crate::fsio::read_to_string(p).map_err(wrap)?.lines().count();\n\
        let shown = crate::fsio::read_to_string(p).unwrap();\n\
        let first = shown.lines().next();\n\
        assert!(first.is_some(), \"{shown}\");\n\
        None\n\
        }\n";
    const SOURCE: &str = "fn a(p: &Path) -> Option<u8> {\n\
        let Ok(text) = crate::fsio::read_to_string(p) else { return None; };\n\
        for line in text.lines() {}\n\
        let Ok(kept) = crate::fsio::read_to_string(p) else { return None; };\n\
        let n = kept.lines().count() + kept.len();\n\
        let plain = crate::fsio::read_to_string(p).ok()?;\n\
        for line in plain.lines() {}\n\
        other.lines();\n\
        let Ok(back) = crate::fsio::read_to_string(p) else { return None; };\n\
        for line in back.lines().rev() {}\n\
        let Ok(all) = crate::fsio::read_to_string(p) else { return None; };\n\
        let v: Vec<&str> = all.lines().collect();\n\
        None\n\
        }\n";
    let once = codemod::stream_lines(SOURCE, Edition::E2024, (READ, TO)).expect("parses");
    assert_eq!(
        once,
        "fn a(p: &Path) -> Option<u8> {\n\
        let Ok(text) = crate::fsio::stream::lines(p) else { return None; };\n\
        for line in text.map_while(Result::ok) {}\n\
        let Ok(kept) = crate::fsio::read_to_string(p) else { return None; };\n\
        let n = kept.lines().count() + kept.len();\n\
        let plain = crate::fsio::stream::lines(p).ok()?;\n\
        for line in plain.map_while(Result::ok) {}\n\
        other.lines();\n\
        let Ok(back) = crate::fsio::read_to_string(p) else { return None; };\n\
        for line in back.lines().rev() {}\n\
        let Ok(all) = crate::fsio::read_to_string(p) else { return None; };\n\
        let v: Vec<&str> = all.lines().collect();\n\
        None\n\
        }\n"
    );
    let twice = codemod::stream_lines(&once, Edition::E2024, (READ, TO)).expect("parses");
    assert_eq!(twice, once, "a second run rewrites nothing");
    // Each adapter keeps the error handling it had, per line.
    assert_eq!(
        codemod::stream_lines(ADAPTED, Edition::E2024, (READ, TO)).expect("parses"),
        "fn b(p: &Path) -> Option<u8> {\n\
        let n = crate::fsio::stream::lines(p).unwrap().map(Result::unwrap).count();\n\
        for line in crate::fsio::stream::lines(p).into_iter().flatten().map_while(Result::ok) {}\n\
        let hit = crate::fsio::stream::lines(p).ok()?.map_while(Result::ok).any(|l| l == \"x\");\n\
        let kept = crate::fsio::read_to_string(p)?.lines().count();\n\
        let mapped = crate::fsio::read_to_string(p).map_err(wrap)?.lines().count();\n\
        let shown = crate::fsio::read_to_string(p).unwrap();\n\
        let first = shown.lines().next();\n\
        assert!(first.is_some(), \"{shown}\");\n\
        None\n\
        }\n",
        "a bare `?`, a `map_err` and a binding a macro names again are left"
    );
    // A bare `?` read iterated by a `for` loop keeps every error, per line.
    assert_eq!(
        codemod::stream_lines(TRIED, Edition::E2024, (READ, TO)).expect("parses"),
        "fn c(p: &Path) -> io::Result<()> {\n\
        let text = crate::fsio::stream::lines(p)?;\n\
        for line in text { let line = line?; use_it(&line); }\n\
        let n = crate::fsio::read_to_string(p)?.lines().count();\n\
        Ok(())\n\
        }\n"
    );
}

/// Each whole-file read is classed by what its first consumer does with the
/// text (S1): the streamed form it moves to.
///
/// Fails by: a read counted inside a string, a same-named method counted, an
/// adapter (`?`, `.unwrap()`) hiding the binding, or the first use after the
/// `let` missed.
#[test]
fn a_whole_file_read_is_classed_by_its_consumer() {
    use codemod::ReadUse::{
        Compare, Digest, Edit, Lines, Match, Parse, Passed, Prefix, Returned, Stored, Whole,
    };
    const KEPT: &str = "fn k(p: &Path, q: &Path) -> Option<(String, String)> {\n\
        let raw = fsio::read_to_string(p).or_else(|_| fsio::read_to_string(q)).ok()?;\n\
        for line in raw.lines() {}\n\
        let field = fsio::read_to_string(p).ok().and_then(|text| nth_field(&text, 2));\n\
        sources.push((p.clone(), fsio::read_to_string(p).unwrap()));\n\
        let newest = fsio::read_to_string(p).ok()?;\n\
        let edited = fsio::read_to_string(p).unwrap().replacen(\"a\", \"b\", 1);\n\
        Some((name, newest))\n\
        }\n";
    const BOUND: &str = "fn b(p: &Path) -> Option<u64> {\n\
        let Ok(attrs) = fsio::read_to_string(p) else { return None; };\n\
        for line in attrs.lines() {}\n\
        if let Ok(found) = fsio::read_to_string(p) { found.contains(\"x\"); }\n\
        let n = fsio::read_to_string(p).ok().and_then(|text| text.trim().parse::<u64>().ok());\n\
        let doc = json::from_slice(&fsio::read(p).ok()?).ok()?;\n\
        hasher.update(&fsio::read(p)?);\n\
        let mut torn = fsio::read_to_string(p).unwrap();\n\
        torn.push_str(\"x\");\n\
        n\n\
        }\n\
        fn c(p: &Path) -> Result<Vec<u8>> { fsio::read(p) }\n";
    const SOURCE: &str = "fn a(p: &Path) -> R {\n\
        let text = fsio::read_to_string(p)?;\n\
        for line in text.lines() {}\n\
        let doc: T = toml::from_str(&fsio::read_to_string(p).unwrap())?;\n\
        let head = fsio::read_to_string(p).ok()?;\n\
        if head.starts_with(\"#!\") {}\n\
        let hay = fsio::read_to_string(p).unwrap_or_default();\n\
        let hit = hay.contains(\"x\");\n\
        assert_eq!(fsio::read_to_string(p).unwrap(), \"y\");\n\
        let kept = fsio::read_to_string(p)?;\n\
        out.write_all(kept.as_bytes())?;\n\
        let s = \"fsio::read_to_string(p)\"; r.read_to_string(&mut s);\n\
        }\n";
    let classes: Vec<codemod::ReadUse> =
        codemod::read_uses(SOURCE, Edition::E2024, &["fsio::read_to_string"])
            .into_iter()
            .map(|(_, class)| class)
            .collect();
    assert_eq!(classes, [Lines, Parse, Prefix, Match, Compare, Whole]);
    let bound: Vec<codemod::ReadUse> = codemod::read_uses(
        BOUND,
        Edition::E2024,
        &["fsio::read_to_string", "fsio::read"],
    )
    .into_iter()
    .map(|(_, class)| class)
    .collect();
    assert_eq!(bound, [Lines, Match, Parse, Parse, Digest, Edit, Returned]);
    let kept: Vec<codemod::ReadUse> =
        codemod::read_uses(KEPT, Edition::E2024, &["fsio::read_to_string"])
            .into_iter()
            .map(|(_, class)| class)
            .collect();
    // Two reads in the `or_else` chain, both classed by the chain's consumer.
    assert_eq!(kept, [Lines, Lines, Passed, Stored, Stored, Edit]);
}

/// A threaded parameter joins the tuple parameter after it, the definition
/// and every call alike (AU31: the run's stores beside a function's
/// `(files, fixture)` pair put it over clippy's limit).
///
/// Fails by: a method, another module's function or a call inside a string
/// rewritten; a call passing a tuple held in a binding joined; the tuple's
/// order changed; or a second run joining again.
#[test]
fn a_parameter_joins_the_tuple_after_it() {
    const SOURCE: &str = "fn v(stores: &S, (files, fixture): (&F, &X), out: u8) -> R { g() }\n\
                          fn w() { let note = \"v(s, (f, x), 1)\"; v(s, (f, x), 1); s.v(s, (f, x), 1); other::v(s, (f, x), 1); v(s, pair, 1); }\n";
    const CALLER: &str =
        "fn t() { m::v(&OnDisk, (&files, &fixture), 1); m::v((&OnDisk, &files, &fixture), 1); }\n";
    let once =
        codemod::join_tuple_argument(SOURCE, Edition::E2024, "v", "stores", None).expect("parses");
    assert_eq!(
        once,
        "fn v((stores, files, fixture): (&S, &F, &X), out: u8) -> R { g() }\n\
         fn w() { let note = \"v(s, (f, x), 1)\"; v((s, f, x), 1); s.v(s, (f, x), 1); other::v(s, (f, x), 1); v(s, pair, 1); }\n"
    );
    let twice =
        codemod::join_tuple_argument(&once, Edition::E2024, "v", "stores", None).expect("parses");
    assert_eq!(twice, once, "a second run rewrites nothing");
    assert_eq!(
        codemod::join_tuple_argument(CALLER, Edition::E2024, "m::v", "stores", Some(0))
            .expect("parses"),
        "fn t() { m::v((&OnDisk, &files, &fixture), 1); m::v((&OnDisk, &files, &fixture), 1); }\n",
        "a file without the definition joins at the position it is told"
    );
    assert_eq!(
        codemod::join_tuple_argument(CALLER, Edition::E2024, "m::v", "stores", None)
            .expect("parses"),
        CALLER,
        "without a definition or a position, nothing is joined"
    );
}

/// A call inside a macro's token tree joins the same as a parsed call, as
/// `pair-arguments` and `add-leading-argument` already rewrite there: a recipe
/// chaining the three otherwise leaves a call in `assert!(…)` half-joined,
/// `f(x, (y, z))`, which the compiler refuses (AU30, 21 Dec).
///
/// Fails by: a call in a macro left unjoined, a nested call's commas taken for
/// the outer call's, a method or a string of the same name joined, a call
/// already joined joined again, or a second run rewriting anything.
#[test]
fn a_call_in_a_macro_joins_its_tuple() {
    const SOURCE: &str = "fn v(stores: &S, (files, fixture): (&F, &X), out: u8) -> R { g() }\n\
                          fn w() { assert!(v(s, (f, g(1, 2)), 1)); let all = vec![s.v(s, (f, x), 1), v((s, f, x), 1)]; assert_eq!(1, 1, \"v(s, (f, x), 1)\"); }\n";
    const CALLER: &str =
        "fn t() { assert!(policy::load(&census, (&OnDisk, &Disk), &root).is_err()); }\n";
    let join = |source: &str| {
        codemod::join_tuple_argument(source, Edition::E2024, "v", "stores", None).expect("parses")
    };
    let once = join(SOURCE);
    assert_eq!(
        once,
        "fn v((stores, files, fixture): (&S, &F, &X), out: u8) -> R { g() }\n\
         fn w() { assert!(v((s, f, g(1, 2)), 1)); let all = vec![s.v(s, (f, x), 1), v((s, f, x), 1)]; assert_eq!(1, 1, \"v(s, (f, x), 1)\"); }\n"
    );
    assert_eq!(join(&once), once, "a second run rewrites nothing");
    let at = |source: &str| {
        codemod::join_tuple_argument(source, Edition::E2024, "policy::load", "census", Some(0))
            .expect("parses")
    };
    let joined = at(CALLER);
    assert_eq!(
        joined, "fn t() { assert!(policy::load((&census, &OnDisk, &Disk), &root).is_err()); }\n",
        "a position joins a qualified call in a macro too"
    );
    assert_eq!(at(&joined), joined, "and a second run rewrites nothing");
}

/// Two parameters fold into one tuple, the definition and every bare call
/// alike (task 58: threading `root` puts a verb over clippy's limit).
///
/// Fails by: a method or another module's function of the same name rewritten,
/// an argument dropped or swapped, or a second run folding again.
#[test]
fn two_parameters_fold_into_one_pair() {
    const SOURCE: &str = "fn v(root: &Path, x: u8, overrides: &Overrides, out: &mut O) -> R { g() }\n\
                          fn w() { v(here, 1, &o, out); s.v(here, 1, &o, out); other::v(here, 1, &o, out); }\n";
    let once = codemod::pair_arguments(SOURCE, Edition::E2024, "v", ("root", "overrides"), None)
        .expect("parses");
    assert_eq!(
        once,
        "fn v((root, overrides): (&Path, &Overrides), x: u8, out: &mut O) -> R { g() }\n\
         fn w() { v((here, &o), 1, out); s.v(here, 1, &o, out); other::v(here, 1, &o, out); }\n"
    );
    let twice = codemod::pair_arguments(&once, Edition::E2024, "v", ("root", "overrides"), None)
        .expect("parses");
    assert_eq!(twice, once, "a second run rewrites nothing");
    let threaded = codemod::add_leading_argument(
        &once,
        Edition::E2024,
        "v",
        ("root: &Path", "Path::new(\".\")", "Path::new(\".\")"),
    )
    .expect("parses");
    assert_eq!(
        threaded, once,
        "a pair that binds the name is already threaded"
    );
    let method = "impl S { fn v(&self) -> u8 { 1 } }\nfn w(s: &S) -> u8 { s.v() }\n";
    assert_eq!(
        codemod::add_leading_argument(
            method,
            Edition::E2024,
            "v",
            ("root: &Path", "Path::new(\".\")", "Path::new(\".\")"),
        )
        .expect("parses"),
        method,
        "a method of the same name is another function"
    );
}

/// A test calling `land::verify` holds no definition to read the pair's
/// places from; given them, only the calls the qualified name names fold,
/// once, and `add-leading-argument` reads the folded pair as threaded.
#[test]
fn a_pair_folds_by_position_where_no_definition_is() {
    const CALLER: &str = "fn w() { land::verify(s, here, 1, out); s.verify(s, here, 1); verify(s, here, 1, out); }\n";
    let pair = |source: &str, at| {
        codemod::pair_arguments(source, Edition::E2024, "land::verify", ("s", "root"), at)
            .expect("parses")
    };
    assert_eq!(
        pair(CALLER, None),
        CALLER,
        "without positions a file holding no definition is left"
    );
    let paired = pair(CALLER, Some((0, 1)));
    assert_eq!(
        paired,
        "fn w() { land::verify((s, here), 1, out); s.verify(s, here, 1); verify(s, here, 1, out); }\n",
        "positions fold only the calls the qualified name names"
    );
    assert_eq!(
        pair(&paired, Some((0, 1))),
        paired,
        "a call already holding the pair is left"
    );
    assert_eq!(
        codemod::add_leading_argument(&paired, Edition::E2024, "land::verify", ("s: &S", "s", "s"))
            .expect("parses"),
        paired,
        "a pair leading with the argument is already threaded"
    );
}

/// A call inside a macro's token tree (`vec![…]`, `assert_eq!(…)`) is left as
/// tokens by the parser; it folds the same as a parsed call, by the
/// definition's places or by the positions given, once.
///
/// Fails by: a call in a macro left unfolded (clippy's argument limit then
/// refuses it), a nested call's own commas taken for the outer call's, a
/// method or a string of the same name folded, or a second run folding again.
#[test]
fn a_call_in_a_macro_folds_into_its_pair() {
    const CALLER: &str = "fn w() { let all = vec![land::verify(s, here, 1, out)]; assert!(land::verify(s, here, 1, out)); }\n";
    const SOURCE: &str = "fn v(root: &Path, x: u8, overrides: &Overrides) -> u8 { 1 }\n\
                          fn w() { let all = vec![v(here, g(1, 2), &o), s.v(here, 1, &o)]; assert_eq!(v(here, 1, &o), 1, \"v(a, b, c)\"); }\n";
    let pair = |source: &str| {
        codemod::pair_arguments(source, Edition::E2024, "v", ("root", "overrides"), None)
            .expect("parses")
    };
    let once = pair(SOURCE);
    assert_eq!(
        once,
        "fn v((root, overrides): (&Path, &Overrides), x: u8) -> u8 { 1 }\n\
         fn w() { let all = vec![v((here, &o), g(1, 2)), s.v(here, 1, &o)]; assert_eq!(v((here, &o), 1), 1, \"v(a, b, c)\"); }\n"
    );
    assert_eq!(pair(&once), once, "a second run rewrites nothing");
    let at = |source: &str| {
        codemod::pair_arguments(
            source,
            Edition::E2024,
            "land::verify",
            ("s", "root"),
            Some((0, 1)),
        )
        .expect("parses")
    };
    let paired = at(CALLER);
    assert_eq!(
        paired,
        "fn w() { let all = vec![land::verify((s, here), 1, out)]; assert!(land::verify((s, here), 1, out)); }\n",
        "positions fold a qualified call in a macro too"
    );
    assert_eq!(
        at(&paired),
        paired,
        "a call already holding the pair is left"
    );
}

/// A recipe that threads a qualified function's argument and then respells it
/// where a caller holds a carrier (`files` -> `cache.files()`) rewrites nothing
/// the second time: the respelled argument already passes it.
///
/// Fails by: a second run inserting the argument again before the respelled
/// one (`f(cache.files(), cache.files(), x)`), as `step.rs` measured.
#[test]
fn an_argument_a_later_step_respelled_is_already_threaded() {
    const RECIPE: &str = "requires = \"^1.16\"\nsummary = \"s\"\nedition = \"2024\"\nsteps = [\n\
        { primitive = \"add-leading-argument\", functions = [\"record::f\"], param = \"files: &F\", arg = \"files\", test_arg = \"&Disk\" },\n\
        { primitive = \"respell-leading-argument\", functions = [\"record::f\"], from = [\"files\"], to = \"cache.files()\", within = [\"held\"] },\n]\n";
    const SOURCE: &str =
        "fn held(cache: &C) { record::f(x); }\nfn other(files: &F) { record::f(y); }\n";
    let recipe = batten::codemod_recipe::parse("recipe.toml", RECIPE).unwrap();
    let once = batten::codemod_recipe::apply(&recipe, SOURCE).unwrap();
    assert_eq!(
        once,
        "fn held(cache: &C) { record::f(cache.files(), x); }\nfn other(files: &F) { record::f(files, y); }\n"
    );
    assert_eq!(
        batten::codemod_recipe::apply(&recipe, &once).unwrap(),
        once,
        "a second run rewrites nothing"
    );
}

/// A respell names a call as `add-leading-argument` does: `record::f` is
/// `crate::record::f` too, and another module's `f` is not.
///
/// Fails by: a `crate::`-led call left with the argument a recipe meant to
/// respell, or another path's function of the same name respelled.
#[test]
fn a_respell_names_a_crate_led_call_as_the_thread_does() {
    const SOURCE: &str = "fn held(cache: &C) { crate::record::f(files, x); record::f(files, y); other::f(files, z); }\n";
    let respelled = codemod::respell_leading_argument(
        SOURCE,
        Edition::E2024,
        "record::f",
        (&["files"], "cache.files()", &["held"]),
    )
    .expect("parses");
    assert_eq!(
        respelled,
        "fn held(cache: &C) { crate::record::f(cache.files(), x); record::f(cache.files(), y); other::f(files, z); }\n"
    );
}

/// An argument already present second (a later recipe put another in front),
/// or spelled through a longer path, is already threaded; a call without it,
/// or with a different value, still gains it.
#[test]
fn an_argument_already_present_anywhere_or_by_a_longer_path_is_threaded() {
    const CALLER: &str = "fn w() { land::go(&Disk, &crate::config::Cache::off(), x); land::go(&config::Cache::off(), y); land::go(&Cache::on(), z); land::go(x); }\n";
    let thread = |source: &str| {
        codemod::add_leading_argument(
            source,
            Edition::E2024,
            "land::go",
            (
                "cache: &Cache",
                "&config::Cache::off()",
                "&config::Cache::off()",
            ),
        )
        .expect("parses")
    };
    let threaded = thread(CALLER);
    assert_eq!(
        threaded,
        "fn w() { land::go(&Disk, &crate::config::Cache::off(), x); land::go(&config::Cache::off(), y); land::go(&config::Cache::off(), &Cache::on(), z); land::go(&config::Cache::off(), x); }\n"
    );
    assert_eq!(thread(&threaded), threaded, "a second run rewrites nothing");
}

/// A production call deliberately pointed at the recipe's test argument (the
/// real filesystem, where the run's is not yet carried) already has its
/// argument: a second run leaves it, and a call missing it still gains it.
#[test]
fn a_production_call_passing_the_test_argument_is_already_threaded() {
    const CALLER: &str = "fn w(cache: &C) { claim::token(&Disk, here); claim::token(&files, here); claim::token(here); }\n";
    let thread = |source: &str| {
        codemod::add_leading_argument(
            source,
            Edition::E2024,
            "claim::token",
            ("files: &dyn Files", "cache.files()", "&Disk"),
        )
        .expect("parses")
    };
    let threaded = thread(CALLER);
    assert_eq!(
        threaded,
        "fn w(cache: &C) { claim::token(&Disk, here); claim::token(&files, here); claim::token(cache.files(), here); }\n",
        "the calls passing the test argument or their own double are left; the bare one is threaded"
    );
    assert_eq!(
        thread(&threaded),
        threaded,
        "and a second run rewrites nothing"
    );
}

/// A call in test code inside a helper that is handed the parameter forwards
/// the helper's own, parsed or in a macro's tokens — never the test argument,
/// which would leave the parameter unused and the helper reading a value its
/// caller never gave it — while a bare test case still passes the test
/// argument and production still passes `arg`.
#[test]
fn a_test_helper_handed_the_parameter_forwards_its_own() {
    const SOURCE: &str = "fn p(cache: &C) { dir(git); }\n#[cfg(test)]\nmod tests {\n    fn left(host_env: &HostEnv, git: &Path) { let a = dir(git); assert!(dir(git).exists()); }\n    #[test]\n    fn case() { dir(git); }\n}\n";
    let thread = |source: &str| {
        codemod::add_leading_argument(
            source,
            Edition::E2024,
            "dir",
            ("host_env: &HostEnv", "&cache.env()", "&HostEnv::sealed()"),
        )
        .expect("parses")
    };
    let threaded = thread(SOURCE);
    assert_eq!(
        threaded,
        "fn p(cache: &C) { dir(&cache.env(), git); }\n#[cfg(test)]\nmod tests {\n    fn left(host_env: &HostEnv, git: &Path) { let a = dir(host_env, git); assert!(dir(host_env, git).exists()); }\n    #[test]\n    fn case() { dir(&HostEnv::sealed(), git); }\n}\n",
        "production passes `arg`, the helper its own parameter, the bare case the test argument"
    );
    assert_eq!(
        thread(&threaded),
        threaded,
        "and a second run rewrites nothing"
    );
}

/// The same inside a macro's tokens, where the call is not parsed: a call
/// passing the other spelling or its own double (`&files`) is left, a bare one
/// gains the argument, and a second run rewrites nothing.
#[test]
fn a_call_in_a_macro_passing_its_own_double_is_already_threaded() {
    const IN_MACRO: &str = "#[test]\nfn w() { assert!(claim::token(&files, here)); assert!(claim::token(cache.files(), here)); assert!(claim::token(here)); }\n";
    let thread = |source: &str| {
        codemod::add_leading_argument(
            source,
            Edition::E2024,
            "claim::token",
            ("files: &dyn Files", "cache.files()", "&Disk"),
        )
        .expect("parses")
    };
    let threaded = thread(IN_MACRO);
    assert_eq!(
        threaded,
        "#[test]\nfn w() { assert!(claim::token(&files, here)); assert!(claim::token(cache.files(), here)); assert!(claim::token(&Disk, here)); }\n",
        "the calls passing a double or the other spelling are left; the bare one gains the test argument"
    );
    assert_eq!(
        thread(&threaded),
        threaded,
        "and a second run rewrites nothing"
    );
}

/// A call handing on a struct's field of the parameter's name (`self.cache`,
/// `input.cache`, `&run.cache`) already passes the run's value, so it is left
/// and a second run adds nothing; a field of another name (`self.files`) or a
/// method on the field (`input.cache.files()`) is not the value, and the call
/// gains the argument.
#[test]
fn a_call_handing_on_a_field_of_that_name_is_already_threaded() {
    const FIELDS: &str = "fn w(cache: &C) { piped(self.cache, x); piped(input.cache, x); piped(&run.cache, x); piped(self.files, x); piped(input.cache.files(), x); }\n";
    let thread = |source: &str| {
        codemod::add_leading_argument(
            source,
            Edition::E2024,
            "piped",
            ("cache: &C", "cache", "&C::off()"),
        )
        .expect("parses")
    };
    let threaded = thread(FIELDS);
    assert_eq!(
        threaded,
        "fn w(cache: &C) { piped(self.cache, x); piped(input.cache, x); piped(&run.cache, x); piped(cache, self.files, x); piped(cache, input.cache.files(), x); }\n",
        "a field of the parameter's name is the value; another field or a method on it is not"
    );
    assert_eq!(
        thread(&threaded),
        threaded,
        "and a second run rewrites nothing"
    );
}

/// A qualified call inside a macro's tokens (`matches!(batten::land::verify(..))`)
/// is threaded by its whole path, once; another path's function of the same
/// last name is not.
#[test]
fn a_qualified_call_in_a_macro_is_threaded_once() {
    const IN_MACRO: &str = "fn w() { assert!(matches!(batten::land::verify(here, 1), V)); assert!(other::verify(here)); }\n";
    let thread = |source: &str| {
        codemod::add_leading_argument(
            source,
            Edition::E2024,
            "batten::land::verify",
            ("s: &S", "s", "s"),
        )
        .expect("parses")
    };
    let threaded = thread(IN_MACRO);
    assert_eq!(
        threaded,
        "fn w() { assert!(matches!(batten::land::verify(s, here, 1), V)); assert!(other::verify(here)); }\n"
    );
    assert_eq!(thread(&threaded), threaded, "and only once");
}

/// A local binding of the function's name (`let (_, sweep) = fixture();`) is no
/// call of the function, in code or in a macro's tokens.
#[test]
fn a_local_of_the_same_name_is_not_threaded() {
    const CLOSURE: &str = "fn sweep(r: &P) -> u8 { 1 }\n\
                           fn case() { let (_, sweep) = fixture(); sweep(1); assert_eq!(sweep(2), 3); }\n\
                           fn other() { sweep(&p); }\n";
    assert_eq!(
        codemod::add_leading_argument(CLOSURE, Edition::E2024, "sweep", ("s: &S", "s", "s"))
            .expect("parses"),
        "fn sweep(s: &S, r: &P) -> u8 { 1 }\n\
         fn case() { let (_, sweep) = fixture(); sweep(1); assert_eq!(sweep(2), 3); }\n\
         fn other() { sweep(s, &p); }\n"
    );
}

/// A binding the call cannot see is no shadow (CLOUD-2904): a `let`'s own
/// name in its initializer, an `if let`'s own pattern in its scrutinee, and
/// another closure's parameter, leave the call a call of the function; a
/// parameter of the enclosing function, and the `if let`'s binding in its
/// body, shadow it.
///
/// Fails by: any of the three calls skipped, as a whole-function scan of
/// every binding skipped them and the `if let` scrutinee was skipped in
/// `reclaim.rs` (ring CL2, 26 Dec), or a shadowed call threaded.
#[test]
fn a_binding_out_of_scope_at_the_call_is_no_shadow() {
    const OUT_OF_SCOPE: &str = "fn wire(e: u8) -> W { w(e) }\n\
                                fn own() { let wire = wire(1); }\n\
                                fn other() { let json = |wire: &W| x(wire); json(&wire(2)); }\n\
                                fn param(wire: impl Fn(u8)) { wire(3); }\n\
                                fn cond() { if let (Some(wire), _) = (wire(4), 0) { wire(5); } }\n";
    let threaded =
        codemod::add_leading_argument(OUT_OF_SCOPE, Edition::E2024, "wire", ("f: &F", "f", "f"))
            .expect("parses");
    assert_eq!(
        threaded,
        "fn wire(f: &F, e: u8) -> W { w(e) }\n\
         fn own() { let wire = wire(f, 1); }\n\
         fn other() { let json = |wire: &W| x(wire); json(&wire(f, 2)); }\n\
         fn param(wire: impl Fn(u8)) { wire(3); }\n\
         fn cond() { if let (Some(wire), _) = (wire(f, 4), 0) { wire(5); } }\n"
    );
}

/// A bare name is the file's own function (CLOUD-2904): a same-named function
/// of a nested module, and a bare call of it inside that module, are another
/// item and left; a module that defines no such function still sees the
/// file's (a `tests` module's call is threaded).
///
/// Fails by: `mod local { fn swap }` taking the parameter it never reads, as
/// the `rest-declared-lease` recipe did to `lease.rs`.
#[test]
fn a_nested_modules_same_named_function_is_another_item() {
    const NESTED: &str = "fn swap(r: u8) -> O { o(r) }\n\
                          fn cas() { swap(1); local::swap(2); }\n\
                          mod local { pub(super) fn swap(p: u8) -> O { q(p) } fn inner() { swap(3); } }\n\
                          mod tests { use super::*; fn t() { swap(4); } }\n";
    let threaded =
        codemod::add_leading_argument(NESTED, Edition::E2024, "swap", ("f: &F", "f", "f"))
            .expect("parses");
    assert_eq!(
        threaded,
        "fn swap(f: &F, r: u8) -> O { o(r) }\n\
         fn cas() { swap(f, 1); local::swap(2); }\n\
         mod local { pub(super) fn swap(p: u8) -> O { q(p) } fn inner() { swap(3); } }\n\
         mod tests { use super::*; fn t() { swap(f, 4); } }\n"
    );
}

/// A bare name is the file's free function (CLOUD-2904): an associated
/// function of the same name in an `impl` or a `trait` (`Record::issue`, no
/// `self`) is another item, and a call of it through its type is left.
///
/// Fails by: `impl Record { pub fn issue(binding) }` taking the parameter, as
/// the `override-store-through-the-runs-filesystem` recipe did to
/// `admission.rs`.
#[test]
fn an_associated_function_of_the_same_name_is_another_item() {
    const ASSOC: &str = "fn issue(r: u8) -> O { o(r) }\n\
                         impl Record { pub fn issue(b: u8) -> Self { q(b) } }\n\
                         trait Mint { fn issue(b: u8) -> Self; }\n\
                         fn cas() { issue(1); Record::issue(2); }\n";
    let threaded =
        codemod::add_leading_argument(ASSOC, Edition::E2024, "issue", ("f: &F", "f", "f"))
            .expect("parses");
    assert_eq!(
        threaded,
        "fn issue(f: &F, r: u8) -> O { o(r) }\n\
         impl Record { pub fn issue(b: u8) -> Self { q(b) } }\n\
         trait Mint { fn issue(b: u8) -> Self; }\n\
         fn cas() { issue(f, 1); Record::issue(2); }\n"
    );
}

/// A scope a case installed becomes a value it holds (CLOUD-2904 AU19): a
/// block body is spliced, an expression body kept, a call inside a macro's
/// arguments rewritten, and a qualified call of another function, a call whose
/// second argument takes a parameter, and a method of the same name are left.
/// A second run rewrites nothing.
///
/// Fails by: a block body nested in a second block, a macro argument skipped,
/// or a closure that takes an argument inlined without one.
#[test]
fn a_scope_call_becomes_a_held_value() {
    const SCOPE: (&str, &str) = ("fixture", "rest::Fixture::at");
    const SOURCE: &str = "fn a() { rest::with_fixture(&dir, || { let x = get(1); x }); }\n\
                          fn b() { let y = rest::with_fixture(&d, || read(2)); }\n\
                          fn c() { assert_eq!(rest::with_fixture(&d, || read(3)), None); }\n\
                          fn d() { other::with_fixture(&d, || read(4)); rest::with_fixture(&d, |n| read(n)); s.with_fixture(&d, || 5); }\n\
                          fn e() { assert!(crate::rest::with_fixture(&d, || read(5)).is_ok()); }\n";
    const FROM: &[&str] = &["rest::with_fixture", "crate::rest::with_fixture"];
    let once = codemod::inline_scope_calls(SOURCE, Edition::E2024, FROM, SCOPE).expect("parses");
    assert_eq!(
        once,
        "fn a() { { let fixture = rest::Fixture::at(&dir); let x = get(1); x }; }\n\
         fn b() { let y = { let fixture = rest::Fixture::at(&d); read(2) }; }\n\
         fn c() { assert_eq!({ let fixture = rest::Fixture::at(&d); read(3) }, None); }\n\
         fn d() { other::with_fixture(&d, || read(4)); rest::with_fixture(&d, |n| read(n)); s.with_fixture(&d, || 5); }\n\
         fn e() { assert!({ let fixture = rest::Fixture::at(&d); read(5) }.is_ok()); }\n"
    );
    assert_eq!(
        codemod::inline_scope_calls(&once, Edition::E2024, FROM, SCOPE).expect("parses"),
        once
    );
}

/// A SCOPE NO READER ASKS IS TAKEN OUT (schema 1.25, CLOUD-2904 AU30): a call
/// installing the scope bound as `process` becomes the closure's body, a
/// statement's block its statements, and the binding nothing else reads goes
/// with it. A scope bound under another name, one built in place, a binding
/// read elsewhere, a closure taking an argument and another function's call are
/// kept, and a second run rewrites nothing.
#[test]
fn a_scope_nothing_reads_is_dropped_with_its_binding() {
    const FROM: &[&str] = &["host::with_env"];
    const SOURCE: &str = "fn a() {\n    let run = env(1);\n    let process =\n        env(2);\n    let got = host::with_env(process, || read(&run)).unwrap();\n}\n\
                          fn b() {\n    let process = env(2);\n    host::with_env(process, || {\n        one(\"process\");\n        two();\n    });\n    three();\n}\n\
                          fn c() {\n    let process = env(2);\n    let got = host::with_env(process, || {\n        read(1)\n    });\n    let kept = host::with_env(process.clone(), || {\n        one();\n        read(1)\n    });\n}\n\
                          fn d() {\n    let scope = env(2);\n    host::with_env(scope, || one());\n    host::with_env(env(3), || one());\n    host::with_env(process, |n| read(n));\n    other::with_env(process, || one());\n}\n\
                          fn e() {\n    let process = env(2);\n    seen(&process);\n    host::with_env(process, || a + b).max(1);\n}\n";
    let dropped = |text: &str| {
        codemod::drop_scope_calls(text, Edition::E2024, FROM, &["process"]).expect("parses")
    };
    let once = dropped(SOURCE);
    assert_eq!(
        once,
        "fn a() {\n    let run = env(1);\n    let got = read(&run).unwrap();\n}\n\
         fn b() {\n    one(\"process\");\n        two();\n    three();\n}\n\
         fn c() {\n    let process = env(2);\n    let got = read(1);\n    let kept = host::with_env(process.clone(), || {\n        one();\n        read(1)\n    });\n}\n\
         fn d() {\n    let scope = env(2);\n    host::with_env(scope, || one());\n    host::with_env(env(3), || one());\n    host::with_env(process, |n| read(n));\n    other::with_env(process, || one());\n}\n\
         fn e() {\n    let process = env(2);\n    seen(&process);\n    (a + b).max(1);\n}\n"
    );
    assert_eq!(dropped(&once), once, "a second run rewrites nothing");
}

/// A leading argument threaded in error is taken back out (CLOUD-2904 AU19):
/// the definition's first parameter, a bare call's first argument and one
/// inside a macro go; a method of the same name, a qualified call of another
/// module's function and a comma inside a nested argument are left.
///
/// Only the parameter and arguments the step names go, so a second run, which
/// finds them gone, cuts nothing: an unconditional cut took the real first
/// argument on the re-run.
///
/// Fails by: a method or another module's call cut, a cut ending at a comma
/// inside the first argument's own parentheses, or a re-run that cuts again.
#[test]
fn a_leading_argument_is_dropped_again() {
    const ONLY: &[&str] = &["f", "&g(1, 2)"];
    const SOURCE: &str = "fn short(f: &F, sha: &str) -> S { x(sha) }\n\
                          fn a() { let s = short(f, &sha); assert_eq!(short(&g(1, 2), \"abc\"), \"abc\"); }\n\
                          fn b(x: &X) { x.short(f, 1); other::short(f, 2); short(&sha, 3); }\n";
    let once =
        codemod::drop_leading_argument(SOURCE, Edition::E2024, "short", ONLY).expect("parses");
    assert_eq!(
        once,
        "fn short(sha: &str) -> S { x(sha) }\n\
         fn a() { let s = short(&sha); assert_eq!(short(\"abc\"), \"abc\"); }\n\
         fn b(x: &X) { x.short(f, 1); other::short(f, 2); short(&sha, 3); }\n"
    );
    assert_eq!(
        codemod::drop_leading_argument(&once, Edition::E2024, "short", ONLY).expect("parses"),
        once
    );
}

/// A value passed twice (CLOUD-2904 AU30): a function taking the run's cache
/// and `cache.files()` beside it loses the second, at position `at`. The
/// parameter and argument at `at` go with the comma before them, the last one
/// of a list included; one at `at` whose text is not named, a method of the
/// same name and another module's function are left, and a re-run, which finds
/// the position holding the next argument, cuts nothing.
///
/// Fails by: the first argument cut instead of the one at `at`, a cut leaving
/// a dangling comma, an unnamed argument at `at` cut, or a re-run cutting
/// again.
#[test]
fn an_argument_past_the_first_is_dropped_at_its_position() {
    const ONLY: &[&str] = &["files", "cache.files()"];
    const SOURCE: &str = "fn twice(cache: &C, files: &dyn Files, root: &Path) {}\n\
                          fn last(cache: &C, files: &dyn Files) {}\n\
                          fn a(cache: &C) { twice(cache, cache.files(), root); last(cache, cache.files()); }\n\
                          fn b(cache: &C) { twice(cache, other, root); x.twice(cache, cache.files(), root); m::twice(cache, cache.files(), root); }\n";
    let drop = |source: &str| {
        ["twice", "last"]
            .iter()
            .fold(source.to_owned(), |text, function| {
                codemod::drop_argument_at(&text, Edition::E2024, function, ONLY, 1).expect("parses")
            })
    };
    let once = drop(SOURCE);
    assert_eq!(
        once,
        "fn twice(cache: &C, root: &Path) {}\n\
         fn last(cache: &C) {}\n\
         fn a(cache: &C) { twice(cache, root); last(cache); }\n\
         fn b(cache: &C) { twice(cache, other, root); x.twice(cache, cache.files(), root); m::twice(cache, cache.files(), root); }\n"
    );
    assert_eq!(drop(&once), once);
}

/// A threaded first argument bound once under a short name: each bare call
/// passing one of the named texts passes the name instead. The definition, a
/// method, another module's call and a call passing something else are left,
/// and a second run rewrites nothing.
///
/// Fails by: the definition's parameter respelled, a method or a qualified
/// call of another path rewritten, or whitespace inside the argument making it
/// a different text.
#[test]
fn a_leading_argument_is_respelled_by_its_binding() {
    const FROM: &[&str] = &["(f, root)"];
    const SOURCE: &str = "fn stop((f, root): (&F, &P), b: &str) {}\n\
                          fn a() { stop((f, root), b); stop(( f,root ), c); stop(at, d); }\n\
                          fn b(x: &X) { x.stop((f, root), 1); other::stop((f, root), 2); stop((f, home), 3); }\n";
    let once = codemod::respell_leading_argument(SOURCE, Edition::E2024, "stop", (FROM, "at", &[]))
        .expect("parses");
    assert_eq!(
        once,
        "fn stop((f, root): (&F, &P), b: &str) {}\n\
         fn a() { stop(at, b); stop(at, c); stop(at, d); }\n\
         fn b(x: &X) { x.stop((f, root), 1); other::stop((f, root), 2); stop((f, home), 3); }\n"
    );
    assert_eq!(
        codemod::respell_leading_argument(&once, Edition::E2024, "stop", (FROM, "at", &[]))
            .expect("parses"),
        once
    );
}

/// An argument at a position becomes a borrow at every bare call of the
/// function: a parameter that stopped consuming its value (clippy's
/// `needless_pass_by_value`) takes it by reference, and each call lends it.
///
/// Fails by: a method or another path's function of the same name rewritten,
/// an argument already borrowed borrowed twice, a call too short to reach the
/// position touched, the name inside a string rewritten, or a second run
/// rewriting anything.
#[test]
fn an_argument_at_a_position_becomes_a_borrow() {
    const SOURCE: &str = "fn took(c: &C, out: &mut W, stage: &str, since: Mark) -> Mark { since }\n\
                          fn a() { let at = took(c, o, \"took(c, o, s, at)\", at); took(c, o, s, &at); took(c, o, s, f(at, b)); took(c, o); }\n\
                          fn b(x: &X) { x.took(c, o, s, at); other::took(c, o, s, at); }\n";
    let once =
        codemod::borrow_arguments(SOURCE, Edition::E2024, &["took"], (3, &[])).expect("parses");
    assert_eq!(
        once,
        "fn took(c: &C, out: &mut W, stage: &str, since: Mark) -> Mark { since }\n\
         fn a() { let at = took(c, o, \"took(c, o, s, at)\", &at); took(c, o, s, &at); took(c, o, s, &f(at, b)); took(c, o); }\n\
         fn b(x: &X) { x.took(c, o, s, at); other::took(c, o, s, at); }\n"
    );
    assert_eq!(
        codemod::borrow_arguments(&once, Edition::E2024, &["took"], (3, &[])).expect("parses"),
        once
    );
}

/// A run of leading arguments one value now carries is respelled as that
/// value: a `from` text naming two arguments matches a call whose first two
/// arguments are those texts, and both become `to`; a call whose first two
/// differ, a call passing only one of them, a qualified call of another path
/// and a tuple of the same texts are left, and a second run rewrites nothing.
///
/// Fails by: only the first of the two respelled (the call keeps the second
/// and passes one argument too many), a call with fewer arguments cut, or
/// the tuple taken for the pair.
#[test]
fn a_run_of_leading_arguments_is_respelled_as_one() {
    const FROM: &[&str] = &["cache.stores(), cache.files()"];
    const SOURCE: &str = "fn a() { Policy::from_resolved(cache.stores(), cache.files(), &r);\n    \
                          Policy::from_resolved(cache.stores() , cache.files(), &q);\n    \
                          Policy::from_resolved(cache.stores(), other, &r);\n    \
                          Policy::from_resolved(cache.stores());\n    \
                          Policy::from_resolved((cache.stores(), cache.files()), &r);\n    \
                          Other::from_resolved(cache.stores(), cache.files(), &r); }\n";
    let respelled = |text: &str| {
        codemod::respell_leading_argument(
            text,
            Edition::E2024,
            "Policy::from_resolved",
            (FROM, "cache", &[]),
        )
        .expect("parses")
    };
    let once = respelled(SOURCE);
    assert_eq!(
        once,
        "fn a() { Policy::from_resolved(cache, &r);\n    \
         Policy::from_resolved(cache, &q);\n    \
         Policy::from_resolved(cache.stores(), other, &r);\n    \
         Policy::from_resolved(cache.stores());\n    \
         Policy::from_resolved((cache.stores(), cache.files()), &r);\n    \
         Other::from_resolved(cache.stores(), cache.files(), &r); }\n"
    );
    assert_eq!(respelled(&once), once);
}

/// A call made for its effect hands back a value the case now holds: each
/// statement `stand_up(..);`, and each discarded `let _ = stand_up(..);`,
/// becomes `let forge = stand_up(..);`. A call
/// already bound, one used as a value, a method of the name, another path's
/// call and a call in a macro's tokens are left; a re-run binds nothing.
///
/// Fails by: a bound or nested call bound again (a re-run doubles it), or a
/// method or another module's same-named call bound.
#[test]
fn a_call_statement_binds_its_value() {
    const SOURCE: &str = "fn a() { stand_up(b, |_| {}); let f = stand_up(c); g(stand_up(d)); \
                          x.stand_up(e); other::stand_up(h); m!(stand_up(i)); \
                          let _ = stand_up(j); let _ = other(k); }\n";
    let bound = |text: &str| {
        codemod::bind_calls(text, Edition::E2024, &["stand_up"], "forge").expect("parses")
    };
    let once = bound(SOURCE);
    assert_eq!(
        once,
        "fn a() { let forge = stand_up(b, |_| {}); let f = stand_up(c); g(stand_up(d)); \
         x.stand_up(e); other::stand_up(h); m!(stand_up(i)); \
         let forge = stand_up(j); let _ = other(k); }\n"
    );
    assert_eq!(bound(&once), once);
}

/// A skip off one platform goes with the comment that explained it, once its
/// reason is gone: each statement `if !cfg!(CFG) { return; }` for the named
/// `CFG`, its lines and the comment lines directly above it. Another `cfg`, the
/// same test without its `!`, one with an `else`, a returned value or a second
/// statement, a comment above a blank line, and the spelling inside a macro or
/// a string are left; a re-run removes nothing.
///
/// Fails by: a lookalike dropped, so a case runs where its subject does not
/// exist; a comment about something else dropped; or the skip's own comment
/// left explaining nothing.
#[test]
fn a_platform_skip_is_dropped_with_its_comment() {
    const SOURCE: &str = "fn a_case() {\n    \
                          // Kept: about the case.\n\n    \
                          // Linux only, for its\n    \
                          // key material.\n    \
                          if !cfg!(target_os = \"linux\") {\n        \
                          return;\n    \
                          }\n    \
                          if !cfg!(unix) {\n        return;\n    }\n    \
                          if cfg!(target_os = \"linux\") {\n        return;\n    }\n    \
                          if !cfg!(target_os = \"linux\") { return; } else { f(); }\n    \
                          if !cfg!(target_os = \"linux\") { return g(); }\n    \
                          if !cfg!(target_os = \"linux\") { g(); return; }\n    \
                          m!(if !cfg!(target_os = \"linux\") { return; });\n    \
                          let s = \"if !cfg!(target_os = \\\"linux\\\") { return; }\";\n\
                          }\n\
                          fn another() {\n    \
                          a(); if !cfg!( target_os=\"linux\" ) { return }\n\
                          }\n";
    const DROPPED: &str = "fn a_case() {\n    \
                           // Kept: about the case.\n\n    \
                           if !cfg!(unix) {\n        return;\n    }\n    \
                           if cfg!(target_os = \"linux\") {\n        return;\n    }\n    \
                           if !cfg!(target_os = \"linux\") { return; } else { f(); }\n    \
                           if !cfg!(target_os = \"linux\") { return g(); }\n    \
                           if !cfg!(target_os = \"linux\") { g(); return; }\n    \
                           m!(if !cfg!(target_os = \"linux\") { return; });\n    \
                           let s = \"if !cfg!(target_os = \\\"linux\\\") { return; }\";\n\
                           }\n\
                           fn another() {\n    \
                           a(); \n\
                           }\n";
    let dropped = |text: &str| {
        codemod::drop_cfg_returns(text, Edition::E2024, "target_os = \"linux\"").expect("parses")
    };
    assert_eq!(dropped(SOURCE), DROPPED);
    assert_eq!(dropped(DROPPED), DROPPED);
}

/// A case's clean-up of a disk it no longer touches goes, line and all: each
/// statement `std::fs::remove_dir_all(..);`, and each discarded
/// `let _ = std::fs::remove_dir_all(..);`, inside a named function is removed.
/// A bound call, one used as a value, a method of the name, another path's
/// call, a call in a macro's tokens or a string, a statement sharing its line,
/// and the same statement in a function not named are left; a re-run removes
/// nothing (AU31).
///
/// Fails by: a call whose value is used dropped (the case loses its answer), a
/// lookalike dropped, a function outside `within` touched, a blank line left
/// behind, or a second run removing more.
#[test]
fn a_clean_up_statement_is_dropped_with_its_line() {
    const SOURCE: &str = "fn a_case() {\n    \
                          let _ = std::fs::remove_dir_all(&dir);\n    \
                          std::fs::remove_dir_all(&other).unwrap();\n    \
                          std::fs::remove_dir_all(&gone);\n    \
                          let kept = std::fs::remove_dir_all(&x);\n    \
                          f(std::fs::remove_dir_all(&y));\n    \
                          x.remove_dir_all(&z);\n    \
                          other::remove_dir_all(&w);\n    \
                          m!(std::fs::remove_dir_all(&v));\n    \
                          let s = \"std::fs::remove_dir_all(&u);\";\n    \
                          a(); std::fs::remove_dir_all(&t);\n\
                          }\n\
                          fn not_named() {\n    \
                          let _ = std::fs::remove_dir_all(&dir);\n\
                          }\n";
    let dropped = |text: &str| {
        codemod::drop_call_statements(
            text,
            Edition::E2024,
            &["std::fs::remove_dir_all"],
            &["a_case"],
        )
        .expect("parses")
    };
    let once = dropped(SOURCE);
    assert_eq!(
        once,
        "fn a_case() {\n    \
         std::fs::remove_dir_all(&other).unwrap();\n    \
         let kept = std::fs::remove_dir_all(&x);\n    \
         f(std::fs::remove_dir_all(&y));\n    \
         x.remove_dir_all(&z);\n    \
         other::remove_dir_all(&w);\n    \
         m!(std::fs::remove_dir_all(&v));\n    \
         let s = \"std::fs::remove_dir_all(&u);\";\n    \
         a(); \n\
         }\n\
         fn not_named() {\n    \
         let _ = std::fs::remove_dir_all(&dir);\n\
         }\n"
    );
    assert_eq!(dropped(&once), once);
}

/// A case's own value is bound at its entry, named for it: each named
/// function gains the statement as its first line, at its body's indentation,
/// `$FN` respelled as its name; a function not named, a method of the name in
/// an `impl` and a body already holding the line are left, so a re-run inserts
/// nothing (AU26).
///
/// Fails by: a function outside `within` bound, the method bound, `$FN` left
/// unrespelled (every case would share one directory), the line at the wrong
/// indentation, or a second run inserting it again.
#[test]
fn a_named_functions_entry_binds_a_value_named_for_it() {
    const SOURCE: &str = "mod tests {\n    fn a_case() {\n        run(&cache);\n    }\n    \
                          fn other() {\n        run(1);\n    }\n    \
                          impl S {\n        fn a_case(&self) {\n            run(2);\n        }\n    }\n}\n";
    let bound = |text: &str| {
        codemod::bind_at_entry(
            text,
            Edition::E2024,
            &["a_case"],
            "let cache = at(\"pc-$FN\");",
        )
        .expect("parses")
    };
    let once = bound(SOURCE);
    assert_eq!(
        once,
        "mod tests {\n    fn a_case() {\n        let cache = at(\"pc-a_case\");\n        run(&cache);\n    }\n    \
         fn other() {\n        run(1);\n    }\n    \
         impl S {\n        fn a_case(&self) {\n            run(2);\n        }\n    }\n}\n"
    );
    assert_eq!(bound(&once), once);
}

/// A namesake is not the function a binding means: a function of the name
/// whose body never reads the bound value, or whose parameters already
/// declare it, is left, while the one that reads it unbound is bound (the
/// facts-cache ring bound `cache.stores()` into five namesakes of `case` and
/// `run_config` that hold no cache).
///
/// Fails by: the binding inserted where the value is never read, or over a
/// parameter of the same name.
#[test]
fn a_binding_skips_a_namesake_that_never_reads_it_or_already_holds_it() {
    const SOURCE: &str = "fn case(name: &str) -> String {\n    name.to_owned()\n}\n\
                          fn case(stores: &dyn S, args: &[String]) -> u8 {\n    run(stores, args)\n}\n\
                          fn case(cache: &C, rule: &R) -> bool {\n    let s = \"stores\"; // stores\n    \
                          compile(stores, rule)\n}\n";
    let once = codemod::bind_at_entry(
        SOURCE,
        Edition::E2024,
        &["case"],
        "let stores = cache.stores();",
    )
    .expect("parses");
    assert_eq!(
        once,
        "fn case(name: &str) -> String {\n    name.to_owned()\n}\n\
         fn case(stores: &dyn S, args: &[String]) -> u8 {\n    run(stores, args)\n}\n\
         fn case(cache: &C, rule: &R) -> bool {\n    let stores = cache.stores();\n    \
         let s = \"stores\"; // stores\n    compile(stores, rule)\n}\n"
    );
}

/// A body that binds the name itself holds its own value: a `let` of the name,
/// plainly or inside a tuple pattern, leaves the body unbound, while a body
/// whose `let` only mentions the name on its right side is bound (ring 6
/// bound a parse cache over a test whose `let (reach, seconds, cache, …)`
/// shadowed it, leaving the binding unused and a re-run adding it back).
///
/// Fails by: the binding inserted above a body's own `let` of the name.
#[test]
fn a_binding_skips_a_body_that_binds_the_name_itself() {
    const SOURCE: &str = "fn a_case() {\n    let (reach, cache) = (m(), m());\n    run(&cache);\n}\n\
                          fn b_case() {\n    let cache = m();\n    run(&cache);\n}\n\
                          fn c_case() {\n    let other = cache.get();\n    run(&other);\n}\n";
    let once = codemod::bind_at_entry(
        SOURCE,
        Edition::E2024,
        &["a_case", "b_case", "c_case"],
        "let cache = C::off();",
    )
    .expect("parses");
    assert_eq!(
        once,
        "fn a_case() {\n    let (reach, cache) = (m(), m());\n    run(&cache);\n}\n\
         fn b_case() {\n    let cache = m();\n    run(&cache);\n}\n\
         fn c_case() {\n    let cache = C::off();\n    let other = cache.get();\n    run(&other);\n}\n"
    );
}

/// A body opening with items (`use …;`) gains the binding below them, never
/// above: an item after a statement is clippy's `items_after_statements`.
///
/// Fails by: the binding inserted at the brace, above the `use`.
#[test]
fn a_binding_goes_below_a_bodys_leading_items() {
    const SOURCE: &str =
        "fn a_case() {\n    use crate::x::Y as _;\n    let s = 1;\n    run(&files);\n}\n";
    let once = codemod::bind_at_entry(SOURCE, Edition::E2024, &["a_case"], "let files = M::new();")
        .expect("parses");
    assert_eq!(
        once,
        "fn a_case() {\n    use crate::x::Y as _;\n    let files = M::new();\n    let s = 1;\n    run(&files);\n}\n"
    );
}

/// The binding a respelled argument names exists where it was bound: with
/// `within`, only the calls inside those functions are respelled, a nested
/// call and a call inside an assertion's tokens included, and every other
/// function's call is left; a method of the name in an assertion is left.
///
/// Fails by: a call outside the named function respelled (it would name a
/// binding that is not there), a call inside it left, or a call in a macro
/// skipped (17 of the 23 lease sites sat in `assert_eq!`).
#[test]
fn a_leading_argument_is_respelled_only_within_the_named_functions() {
    const FROM: &[&str] = &["&live()"];
    const SOURCE: &str = "fn one() { let forge = make(); publish(&live(), 1); if x { pull(&live(), 2); } \
                          assert!(pull( &live() , 4).is_ok()); assert_eq!(x.pull(&live(), 5), publish(&other(), 6)); }\n\
                          fn two() { publish(&live(), 3); assert!(pull(&live(), 7)); }\n";
    let respelled = |function: &str, text: &str| {
        codemod::respell_leading_argument(
            text,
            Edition::E2024,
            function,
            (FROM, "&forge", &["one"]),
        )
        .expect("parses")
    };
    let once = respelled("pull", &respelled("publish", SOURCE));
    assert_eq!(
        once,
        "fn one() { let forge = make(); publish(&forge, 1); if x { pull(&forge, 2); } \
         assert!(pull( &forge , 4).is_ok()); assert_eq!(x.pull(&live(), 5), publish(&other(), 6)); }\n\
         fn two() { publish(&live(), 3); assert!(pull(&live(), 7)); }\n"
    );
    assert_eq!(respelled("pull", &respelled("publish", &once)), once);
}

/// The lap's root, passed as a value (task 58): in a function taking `root`,
/// `Path::new(".")` becomes `root`; a function without it, a string spelling
/// it, another path literal and a nested function are left; a second run
/// rewrites nothing.
///
/// Fails by: a text replace (the string and the nested function change), or a
/// function with no `root` handed a name it does not have.
#[test]
fn the_working_directory_becomes_the_callers_root() {
    const HERE: &[&str] = &["Path::new(\".\")", "std::path::Path::new(\".\")"];
    const SOURCE: &str = "fn a(root: &Path) { let r = repo_root(Path::new(\".\")); let s = \"Path::new(\\\".\\\")\"; let t = Path::new(\"..\"); }\n\
                          fn b(root: &WorktreeRoot) { let r = repo_root(Path::new(\".\")); }\n\
                          fn c(root: &Path) { fn inner() { let r = Path::new(\".\"); } let u = f(std::path::Path::new( \".\" )); }\n";
    const CHAIN: &str = "fn d(step: &str) -> R { load(Path::new(\".\"), step) }\nfn run(root: &Path, s: &str) { d(s); }\n";
    const REBOUND: &str = "fn f(root: &Path) {\n    let root = Path::new(\".\");\n    g(root);\n    k(Path::new(\".\"));\n}\nfn h(root: &Path) {\n    let root = root;\n    let root = other(root);\n}\n";
    const SHADOWED: &str = "fn d(root: &Path) { let root = repo_root(Path::new(\".\")); f(Path::new(\".\")); }\n\
                            fn e(root: &Path) { g(|root| Path::new(\".\")); h(Path::new(\".\")); k(|(_, root)| root); }\n";
    let once = codemod::here_to_param(SOURCE, Edition::E2024, "root: &Path", HERE).expect("parses");
    assert_eq!(
        once,
        "fn a(root: &Path) { let r = repo_root(root); let s = \"Path::new(\\\".\\\")\"; let t = Path::new(\"..\"); }\n\
         fn b(root: &WorktreeRoot) { let r = repo_root(Path::new(\".\")); }\n\
         fn c(root: &Path) { fn inner() { let r = Path::new(\".\"); } let u = f(root); }\n"
    );
    let twice = codemod::here_to_param(&once, Edition::E2024, "root: &Path", HERE).expect("parses");
    assert_eq!(twice, once, "a second run rewrites nothing");
    // The chain a recipe runs: thread, then respell; run again, nothing moves.
    let thread = |text: &str| {
        let added = codemod::add_leading_argument(
            text,
            Edition::E2024,
            "d",
            ("root: &Path", "Path::new(\".\")", "Path::new(\".\")"),
        )
        .expect("parses");
        codemod::here_to_param(&added, Edition::E2024, "root: &Path", HERE).expect("parses")
    };
    let first = thread(CHAIN);
    assert_eq!(
        first,
        "fn d(root: &Path, step: &str) -> R { load(root, step) }\nfn run(root: &Path, s: &str) { d(root, s); }\n"
    );
    assert_eq!(thread(&first), first, "a threaded chain is left as it is");
    assert_eq!(
        codemod::here_to_param(REBOUND, Edition::E2024, "root: &Path", HERE).expect("parses"),
        "fn f(root: &Path) {\n    g(root);\n    k(root);\n}\nfn h(root: &Path) {\n    let root = other(root);\n}\n",
        "a rebinding of the parameter to itself goes, with its line"
    );
    assert_eq!(
        codemod::here_to_param(SHADOWED, Edition::E2024, "root: &Path", HERE).expect("parses"),
        "fn d(root: &Path) { let root = repo_root(root); f(Path::new(\".\")); }\n\
         fn e(root: &Path) { g(|root| Path::new(\".\")); h(root); k(|(_, root)| root); }\n",
        "a site sees the parameter unless a rebinding is in scope there"
    );
}

/// A shared borrow of the site, or of the reference parameter itself, goes
/// with it (18 Dec): `&state()` under `run: &State` became `&run`, a needless
/// borrow at every site. `&mut`, a function without the parameter, a string
/// and a rebinding in scope are kept.
#[test]
fn here_to_param_takes_the_shared_borrow_with_a_reference_site() {
    const SOURCE: &str = "fn a(run: &State) { f(&state()); g(&run); h(&mut state()); }\n\
         fn b() { f(&state()); let s = \"&state()\"; }\n\
         fn c(run: &State) { let run = other(); f(&run); }\n";
    let once = codemod::here_to_param(SOURCE, Edition::E2024, "run: &State", &["state()"])
        .expect("parses");
    assert_eq!(
        once,
        "fn a(run: &State) { f(run); g(run); h(&mut run); }\n\
         fn b() { f(&state()); let s = \"&state()\"; }\n\
         fn c(run: &State) { let run = other(); f(&run); }\n"
    );
    assert_eq!(
        codemod::here_to_param(&once, Edition::E2024, "run: &State", &["state()"]).expect("parses"),
        once,
        "converged"
    );
}

///
/// Fails by: the separator missing on a non-empty list, an empty list given a
/// stray `, `, a method call `.lines()` matched by name, or a call in test code
/// passed the caller's value it has no binding for.
#[test]
fn a_leading_argument_reaches_the_definition_and_every_call() {
    const THREAD: (&str, &str, &str) = ("input: &mut Input", "input", "&mut Input::default()");
    const SOURCE: &str = "fn lines() -> String { String::new() }\n\
                          fn picked(name: &str) -> String { lines() + name }\n\
                          fn other() { let n = picked(\"a\"); let m = x.lines(); }\n\
                          fn kept() { let k = step::picked(\"d\"); let s = self::picked(\"e\"); }\n\
                          #[cfg(test)] mod tests { fn t() { let _ = picked(\"b\"); } }\n\
                          #[test] fn u() { assert!(picked(\"c\").is_empty() && x.picked(1)); }\n";
    let edited = codemod::add_leading_argument(SOURCE, Edition::E2021, "lines", THREAD).unwrap();
    assert_eq!(
        edited,
        "fn lines(input: &mut Input) -> String { String::new() }\n\
         fn picked(name: &str) -> String { lines(input) + name }\n\
         fn other() { let n = picked(\"a\"); let m = x.lines(); }\n\
         fn kept() { let k = step::picked(\"d\"); let s = self::picked(\"e\"); }\n\
         #[cfg(test)] mod tests { fn t() { let _ = picked(\"b\"); } }\n\
         #[test] fn u() { assert!(picked(\"c\").is_empty() && x.picked(1)); }\n"
    );
    let edited = codemod::add_leading_argument(&edited, Edition::E2021, "picked", THREAD).unwrap();
    assert_eq!(
        edited,
        "fn lines(input: &mut Input) -> String { String::new() }\n\
         fn picked(input: &mut Input, name: &str) -> String { lines(input) + name }\n\
         fn other() { let n = picked(input, \"a\"); let m = x.lines(); }\n\
         fn kept() { let k = step::picked(\"d\"); let s = self::picked(input, \"e\"); }\n\
         #[cfg(test)] mod tests { fn t() { let _ = picked(&mut Input::default(), \"b\"); } }\n\
         #[test] fn u() { assert!(picked(&mut Input::default(), \"c\").is_empty() && x.picked(1)); }\n"
    );
    // IDEMPOTENT (17 Dec): a second run over its own output changes nothing,
    // where it once added the parameter and every argument again.
    for function in ["lines", "picked"] {
        assert_eq!(
            codemod::add_leading_argument(&edited, Edition::E2021, function, THREAD).unwrap(),
            edited,
            "{function} again"
        );
    }
}

/// A file whose only mention of the trait is in a string, a comment, and an
/// inline module's own `use`: none of them puts it in scope at the top.
const UNIMPORTED: &str = "\
//! Runs git.
#![allow(dead_code)]

use std::process::Command;

// use batten::stream::Streamed as _;
fn run() {
    let note = \"use batten::stream::Streamed as _;\";
    let _ = (note, Command::new(\"git\"));
}

mod inner {
    use batten::stream::Streamed as _;
}
";

const ITEM: &str = "use batten::stream::Streamed as _;";

/// Fails by: the import added inside a string, a comment or an inline module,
/// or anywhere but just before the first top-level `use`, or any other byte
/// changed.
#[test]
fn an_import_lands_before_the_first_top_level_use_and_nowhere_else() {
    let edited = codemod::ensure_use(UNIMPORTED, Edition::E2021, ITEM).unwrap();
    assert_eq!(
        edited,
        UNIMPORTED.replacen(
            "use std::process::Command;",
            "use batten::stream::Streamed as _;\nuse std::process::Command;",
            1
        )
    );
}

/// Fails by: a second copy added to a file that already imports the item, or
/// an import added to a file with no top-level `use` anywhere but before its
/// first item.
#[test]
fn an_import_is_added_once_and_a_file_without_imports_gets_it_first() {
    let once = codemod::ensure_use(UNIMPORTED, Edition::E2021, ITEM).unwrap();
    assert_eq!(
        codemod::ensure_use(&once, Edition::E2021, ITEM).unwrap(),
        once
    );
    let bare = "//! Docs.\n#![allow(dead_code)]\n\nfn run() {}\n";
    assert_eq!(
        codemod::ensure_use(bare, Edition::E2021, ITEM).unwrap(),
        "//! Docs.\n#![allow(dead_code)]\n\nuse batten::stream::Streamed as _;\nfn run() {}\n"
    );
}

/// Fails by: a source the parser rejects rewritten anyway.
/// A whole-line comparison missed every one of these and inserted a second
/// import of the same name, which the compiler rejects (E0252).
#[test]
fn an_import_already_inside_a_group_is_not_added_again() {
    const WANTED: &str = "use std::process::Command;";
    for held in [
        "use std::process::{Command, Output};\nfn run() {}\n",
        "use std::{process::{Command}, fs};\nfn run() {}\n",
        "use std::process::{self, Command};\nfn run() {}\n",
        "use std::process::*;\nfn run() {}\n",
    ] {
        assert_eq!(
            codemod::ensure_use(held, Edition::E2021, WANTED).unwrap(),
            held,
            "{held:?} already imports Command"
        );
    }
    // The alias is part of the leaf: `Write as _` is not `Write`.
    let renamed = "use std::fmt::Write as W;\nfn run() {}\n";
    assert_ne!(
        codemod::ensure_use(renamed, Edition::E2021, "use std::fmt::Write as _;").unwrap(),
        renamed
    );
    // A sibling of the wanted name is not the wanted name.
    let sibling = "use std::process::{Output};\nfn run() {}\n";
    assert!(
        codemod::ensure_use(sibling, Edition::E2021, WANTED)
            .unwrap()
            .starts_with(WANTED)
    );
}

#[test]
fn a_call_import_already_inside_a_group_is_not_added_again() {
    let grouped =
        "use batten::capture::{Streamed as _, other};\nfn run(c: C) { c.streamed_output(); }\n";
    assert_eq!(
        codemod::import_for_calls(
            grouped,
            Edition::E2021,
            "use batten::capture::Streamed as _;",
            "streamed_output"
        )
        .unwrap(),
        grouped
    );
}

#[test]
fn an_import_into_invalid_rust_is_could_not_look() {
    assert!(matches!(
        codemod::ensure_use("fn run( {}\n", Edition::E2021, ITEM),
        Err(CouldNotLook { .. })
    ));
}

/// Calls at the top level, inside a test module that imports its parent, and
/// inside a module with imports of its own; plus a decoy in a string.
const SCOPED: &str = "\
use std::process::Command;

fn run() -> Output {
    let note = \"x.streamed_output()\";
    Command::new(\"git\").streamed_output().unwrap()
}

mod repair {
    use std::path::Path;

    fn again() {
        let _ = Command::new(\"git\").streamed_output();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_here() {
        let _ = Command::new(\"git\").streamed_output();
    }
}
";

/// Fails by: the import put only at the file level (`repair` cannot see it,
/// and a test-only call leaves it unused in the library build), put at the
/// wrong indentation, put in a module with no call, added twice, or put in a
/// `use super::*;` module whose parent holds or receives it.
#[test]
fn an_import_lands_in_every_module_that_calls_and_only_there() {
    let edited =
        codemod::import_for_calls(SCOPED, Edition::E2021, ITEM, "streamed_output").unwrap();
    assert_eq!(
        edited,
        SCOPED
            .replacen(
                "use std::process::Command;",
                "use batten::stream::Streamed as _;\nuse std::process::Command;",
                1
            )
            .replacen(
                "    use std::path::Path;",
                "    use batten::stream::Streamed as _;\n    use std::path::Path;",
                1
            ),
        "a `use super::*;` module takes the file's import, never its own copy"
    );
    // A TRAIT THE GLOB ALREADY BRINGS IS NOT IMPORTED AGAIN (#1276): with the
    // file importing it, `mod tests { use super::*; }` is left alone, where a
    // second import is unused under `-D warnings` and re-added every run.
    let held = "use batten::stream::Streamed as _;\nfn f() { c().streamed_output(); }\n\n#[cfg(test)]\nmod tests {\n    use super::*;\n    #[test]\n    fn t() { c().streamed_output(); }\n}\n";
    assert_eq!(
        codemod::import_for_calls(held, Edition::E2021, ITEM, "streamed_output").unwrap(),
        held,
        "the glob already brings it"
    );
    assert_eq!(
        codemod::import_for_calls(&edited, Edition::E2021, ITEM, "streamed_output").unwrap(),
        edited,
        "once per module"
    );
    let test_only = "use std::process::Command;\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn t() {\n        let _ = Command::new(\"g\").streamed_output();\n    }\n}\n";
    assert_eq!(
        codemod::import_for_calls(test_only, Edition::E2021, ITEM, "streamed_output").unwrap(),
        test_only.replacen(
            "    #[test]",
            "    use batten::stream::Streamed as _;\n    #[test]",
            1
        ),
        "a call only in the test module imports only there"
    );
}

/// One call whose chain set a stream, one whose chain did not, and decoys: a
/// string, a comment, a stream set on a DIFFERENT chain, and a `let` that
/// breaks the chain.
const CHAINED: &str = "\
fn run() {
    let note = \"c.stdout(p).streamed_output()\"; // .stdout(p).streamed_output()
    let set = Command::new(\"a\").arg(\"x\").stdout(p).streamed_output();
    let plain = Command::new(\"b\").arg(\"y\").streamed_output();
    let other = Command::new(\"c\").stdout(p);
    let broken = other.streamed_output();
}
";

/// Fails by: a chain's methods misread (a call rewritten whose chain set no
/// stream, or one that did left alone), the chain's names handed in the wrong
/// order, a decoy rewritten, or any byte beyond the call's name and arguments
/// changed.
#[test]
fn a_call_is_rewritten_by_what_its_own_chain_called() {
    let seen = std::cell::RefCell::new(Vec::new());
    let rewrite = |chain: &[String]| {
        seen.borrow_mut().push(chain.to_vec());
        chain
            .iter()
            .any(|called| called == "stdout")
            .then(|| String::from("kept(Keep::STDOUT)"))
    };
    let edited =
        codemod::rewrite_calls_by_chain(CHAINED, Edition::E2021, "streamed_output", &rewrite)
            .unwrap();
    assert_eq!(
        edited,
        CHAINED.replacen(
            ".stdout(p).streamed_output();\n    let plain",
            ".stdout(p).kept(Keep::STDOUT);\n    let plain",
            1
        )
    );
    assert_eq!(
        *seen.borrow(),
        vec![
            vec![String::from("arg"), String::from("stdout")],
            vec![String::from("arg")],
            Vec::<String>::new(),
        ],
        "each call's own chain, in call order, and nothing across a `let`"
    );
}

/// Fails by: a doc line, a string, or a lint sharing the prefix counted as an
/// escape; a list naming the lint twice counted twice; an `allow`, an inner
/// attribute, or an escape among other lints missed; or another attribute
/// (`cfg`) counted. Built to break a text count: the decoys come first.
#[test]
fn lint_escapes_counts_the_attributes_that_name_the_lint_and_nothing_else() {
    let source = "\
//! Names clippy::disallowed_types in prose.
#![allow(clippy::disallowed_types)]
/// `#[expect(clippy::disallowed_types)]` in a doc line.
const S: &str = \"#[expect(clippy::disallowed_types)]\";
#[expect(clippy::disallowed_types_x)]
fn prefix() {}
#[expect(
    clippy::disallowed_types,
    reason = \"stays: one\"
)]
fn one() {}
#[allow(clippy::pedantic, clippy :: disallowed_types, clippy::disallowed_types)]
fn two() {}
#[cfg(clippy::disallowed_types)]
fn not_an_escape() {}
";
    assert_eq!(
        codemod::lint_escapes(source, Edition::E2024, "clippy::disallowed_types"),
        3,
        "the inner allow, `one` and `two`"
    );
    assert_eq!(
        codemod::lint_escapes(source, Edition::E2024, "clippy::disallowed_types_x"),
        1
    );
}

/// Fails by: an attribute's line counted from zero.
#[test]
fn a_lint_attribute_names_the_line_it_opens_on() {
    let source = "fn a() {}\n\n#[expect(clippy::x, reason = \"r\")]\nfn b() {}\n";
    let lines: Vec<usize> = codemod::lint_attributes(source, Edition::E2024, "clippy::x")
        .iter()
        .map(|attribute| attribute.line)
        .collect();
    assert_eq!(lines, [3]);
}

const DISPATCH: &str = "\
/// The chain's head.
fn scenario(case: &Case) -> Outcome {
    match case.id.as_str() {
        // A0: the first case.
        \"A0\" => first(case),
        \"D3\" | \"D4\" => {
            let inner = match case.id.as_str() {
                \"D3\" => 3,
                _ => 4,
            };
            measure(inner)
        }
        _ => scenario_b(case),
    }
}

fn scenario_b(case: &Case) -> Outcome {
    match case.id.as_str() {
        \"B1\" => second(case), // a trailing note
        \"E1\" => fixed(),
        _ => unbuilt(),
    }
}

/// Not a chunk: a guard makes its arms judgements, not ids.
fn scenario_guarded(case: &Case) -> Outcome {
    match case.id.as_str() {
        id if id.starts_with('Z') => zed(),
        _ => unbuilt(),
    }
}

fn helper() -> &'static str {
    \"\\\"A0\\\" => first(case),\"
}
";

/// Fails by: an arm left behind, a nested match split, a guarded chunk
/// rewritten, or the text inside a string literal taken for an arm.
#[test]
fn a_dispatch_match_becomes_one_function_per_case_and_a_table() {
    let edited =
        codemod::split_dispatch(DISPATCH, Edition::E2024, "scenario", "case_", "CASES").unwrap();
    assert!(
        !edited.contains("fn scenario(case"),
        "the head chunk is gone"
    );
    assert!(!edited.contains("fn scenario_b("), "every chunk is gone");
    assert!(edited.contains(
        "// A0: the first case.\nfn case_a0(case: &Case) -> Outcome {\n    first(case)\n}"
    ));
    assert!(
        edited.contains("fn case_d3(case: &Case) -> Outcome {"),
        "an or-pattern arm takes its first id"
    );
    assert!(
        edited.contains("\"D3\" => 3,"),
        "the nested match is the arm's body, kept whole"
    );
    assert!(edited.contains("fn case_b1(case: &Case) -> Outcome {\n    second(case)\n}"));
    assert!(
        edited.contains("fn case_e1(_case: &Case) -> Outcome {\n    fixed()\n}"),
        "a case that ignores its argument takes it as `_case`"
    );
    assert!(
        edited.contains(
            "const CASES: &[(&str, fn(&Case) -> Outcome)] = &[\n    (\"A0\", case_a0),\n    (\"D3\", case_d3),\n    (\"D4\", case_d3),\n    (\"B1\", case_b1),\n    (\"E1\", case_e1),\n];"
        ),
        "{edited}"
    );
    assert!(
        edited.contains("fn scenario_guarded("),
        "a guarded match is not a chunk"
    );
    assert!(
        edited.contains("\"\\\"A0\\\" => first(case),\""),
        "a string is a string"
    );
    assert_eq!(
        codemod::split_dispatch(&edited, Edition::E2024, "scenario", "case_", "CASES").unwrap(),
        edited,
        "a second run rewrites nothing"
    );
}

/// Fails by: a source that does not parse rewritten anyway.
#[test]
fn a_dispatch_split_over_a_broken_source_could_not_look() {
    assert!(matches!(
        codemod::split_dispatch(
            "fn scenario( {",
            Edition::E2024,
            "scenario",
            "case_",
            "CASES"
        ),
        Err(CouldNotLook { .. })
    ));
}

/// A crate root's identifier is respelled in a path, a `use` and a macro's
/// argument, and kept byte-for-byte in a string, a comment and a longer
/// identifier. Fails by: a text replace (the decoys change), or a path-only
/// rewrite (the macro argument stays).
#[test]
fn an_identifier_token_is_respelled_in_macro_arguments_and_nowhere_else() {
    let source = concat!(
        "use serde_json::Value;\n",
        "// serde_json::from_str in a comment\n",
        "const S: &str = \"serde_json::to_string\";\n",
        "fn f(serde_json_ext: u8) -> u8 { serde_json_ext }\n",
        "fn g() { assert_eq!(serde_json::from_str::<u8>(\"1\").ok(), Some(1)); }\n",
    );
    let out = batten::codemod::rewrite_ident_tokens(
        source,
        batten::codemod::Edition::E2024,
        "serde_json",
        "batten_facts::json",
    )
    .expect("parses");
    assert!(out.contains("use batten_facts::json::Value;"), "{out}");
    assert!(
        out.contains("assert_eq!(batten_facts::json::from_str::<u8>"),
        "{out}"
    );
    assert!(
        out.contains("// serde_json::from_str in a comment"),
        "{out}"
    );
    assert!(out.contains("\"serde_json::to_string\""), "{out}");
    assert!(
        out.contains("serde_json_ext: u8) -> u8 { serde_json_ext }"),
        "{out}"
    );
}

/// A `kill` spawn's head is redirected and its chain kept; another program's
/// spawn, a `kill` in a string and a chain opening with `.arg` are left.
/// Fails by: a text replace (the string changes), or matching on the method
/// alone (the `sleep` spawn changes).
#[test]
fn a_programs_spawn_head_is_redirected_and_its_chain_kept() {
    let source = concat!(
        "fn f(pid: u32) {\n",
        "    let _ = std::process::Command::new(\"kill\").args([\"-9\", &pid.to_string()]).status();\n",
        "    let _ = std::process::Command::new(\"sleep\").args([\"1\"]).status();\n",
        "    let _ = std::process::Command::new(\"kill\").arg(\"-9\").status();\n",
        "    let s = \"Command::new(\\\"kill\\\").args\";\n",
        "}\n",
    );
    let out = batten::codemod::redirect_spawns(
        source,
        batten::codemod::Edition::E2024,
        ("kill", "args"),
        "crate::common::kill",
    )
    .expect("parses");
    assert!(
        out.contains("crate::common::kill([\"-9\", &pid.to_string()]).status()"),
        "{out}"
    );
    assert!(
        out.contains("Command::new(\"sleep\").args([\"1\"])"),
        "{out}"
    );
    assert!(out.contains("Command::new(\"kill\").arg(\"-9\")"), "{out}");
    assert!(out.contains("\"Command::new(\\\"kill\\\").args\""), "{out}");
}

/// A waiver whose owner no longer spells the type goes; one whose owner still
/// does stays, and a reason naming the type does not keep a waiver alive.
#[test]
fn a_waiver_outliving_its_site_is_dropped_and_a_live_one_kept() {
    let source = concat!(
        "#[expect(clippy::disallowed_types, reason = \"spawns a Command\")]\n",
        "fn gone() { let _ = 1; }\n",
        "#[expect(clippy::disallowed_types, reason = \"spawns\")]\n",
        "fn kept() { let _ = std::process::Command::new(\"x\"); }\n",
    );
    let out = batten::codemod::drop_expects_without(
        source,
        batten::codemod::Edition::E2024,
        "clippy::disallowed_types",
        "Command",
    )
    .expect("parses");
    assert!(out.starts_with("fn gone()"), "{out}");
    assert!(out.contains("reason = \"spawns\")]\nfn kept()"), "{out}");
}

/// A path is respelled where the parser built it and inside a macro's
/// unparsed arguments; a longer path, a string and a comment are kept.
/// Fails by: a path-node rewrite (the macro argument stays), or a text
/// replace (the string and the longer name change).
#[test]
fn a_token_path_is_respelled_in_macro_arguments_and_nowhere_else() {
    let source = concat!(
        "fn f() {\n",
        "    let _ = a::host::var(\"X\");\n",
        "    assert!(a::host::var(\"Y\").is_none());\n",
        "    let _ = b::a::host::var(\"Z\");\n",
        "    let _ = a::hostname();\n",
        "    let _ = \"a::host::var\"; // a::host::var\n",
        "}\n",
    );
    let out = batten::codemod::rewrite_token_paths(
        source,
        batten::codemod::Edition::E2024,
        "a::host",
        "z::host",
    )
    .expect("parses");
    assert!(out.contains("let _ = z::host::var(\"X\");"), "{out}");
    assert!(
        out.contains("assert!(z::host::var(\"Y\").is_none());"),
        "{out}"
    );
    assert!(out.contains("b::a::host::var(\"Z\")"), "{out}");
    assert!(out.contains("a::hostname()"), "{out}");
    assert!(out.contains("\"a::host::var\"; // a::host::var"), "{out}");
}

/// The path after a field's or a binding's single `:` is respelled, in items
/// and in macro arguments alike, while a longer path's tail is kept.
/// Fails by: one `:` read as half of a `::`, so a struct's field types stay.
#[test]
fn a_token_path_after_a_single_colon_is_respelled() {
    let source = concat!(
        "struct Held { run: a::host, other: b::a::host }\n",
        "fn f() { m!(run: a::host, other: b::a::host); }\n",
    );
    let out = batten::codemod::rewrite_token_paths(
        source,
        batten::codemod::Edition::E2024,
        "a::host",
        "z::host",
    )
    .expect("parses");
    assert_eq!(
        out,
        concat!(
            "struct Held { run: z::host, other: b::a::host }\n",
            "fn f() { m!(run: z::host, other: b::a::host); }\n",
        )
    );
}

/// A token path rewritten to itself plus a suffix leaves a path already
/// carrying that suffix alone, so a second run rewrites nothing.
/// Fails by: the suffix appended again on every run (`EnvRead<'_><'_>`).
#[test]
fn a_token_path_already_carrying_the_suffix_is_kept() {
    let source = concat!(
        "fn moved(env: &hook::EnvRead) {}\n",
        "fn kept(env: &hook::EnvRead<'_>) {}\n",
    );
    let rewrite = |text: &str| {
        batten::codemod::rewrite_token_paths(
            text,
            batten::codemod::Edition::E2024,
            "hook::EnvRead",
            "hook::EnvRead<'_>",
        )
        .expect("parses")
    };
    let once = rewrite(source);
    assert_eq!(
        once,
        concat!(
            "fn moved(env: &hook::EnvRead<'_>) {}\n",
            "fn kept(env: &hook::EnvRead<'_>) {}\n",
        )
    );
    assert_eq!(rewrite(&once), once);
}

/// A token path rewrite named `within` functions respells only inside them: a
/// case that keeps the disk keeps its spelling, macro arguments included.
#[test]
fn a_token_path_within_named_functions_is_respelled_there_only() {
    let source = concat!(
        "fn moved() {\n",
        "    assert!(a::host::var(\"X\").is_none());\n",
        "}\n",
        "fn kept() {\n",
        "    assert!(a::host::var(\"Y\").is_none());\n",
        "}\n",
        "fn moved_too() { let _ = \"a::host\"; }\n",
    );
    let out = batten::codemod::rewrite_token_paths_within(
        source,
        batten::codemod::Edition::E2024,
        ("a::host", "z::host"),
        &["moved", "moved_too"],
    )
    .expect("parses");
    assert!(out.contains("assert!(z::host::var(\"X\")"), "{out}");
    assert!(out.contains("assert!(a::host::var(\"Y\")"), "{out}");
    assert!(out.contains("\"a::host\""), "{out}");
}

/// C1 (#1276): a `[[codemod]]` row's recipe is dry-run by `doctor`, which names
/// it with its pending file count; once applied, the check passes. In process,
/// over a fixture tree: one file holds the migrated call, one does not, and a
/// file outside the recipe's `roots` holds it and is never counted.
#[test]
fn doctor_names_a_pending_codemod_until_it_is_applied() {
    let root = common::scratch_repo("doctor-codemod-pending");
    common::write(
        &root,
        "batten.toml",
        "version = 1\n\n[[codemod]]\nname = \"draw-sample\"\nfile = \"recipes/draw.toml\"\n",
    );
    common::write(
        &root,
        "recipes/draw.toml",
        "requires = \"^1.2\"\nsummary = \"`draw` becomes `sample`\"\nedition = \"2024\"\n\
         roots = [\"crates/\"]\n\
         steps = [{ primitive = \"rename-method-calls\", from = \"draw\", to = \"sample\" }]\n",
    );
    common::write(
        &root,
        "crates/a/src/lib.rs",
        "fn f(r: R) -> u32 { r.draw() }\n",
    );
    common::write(
        &root,
        "crates/b/src/lib.rs",
        "fn f(r: R) -> u32 { r.sample() }\n",
    );
    common::write(&root, "tools/c.rs", "fn f(r: R) -> u32 { r.draw() }\n");
    common::git_in(&root, &["add", "-A"]);

    let check = batten::doctor::diagnose_codemods(&batten::run_cache::ParseCache::off(), &root);
    assert!(!check.ok, "{check:?}");
    assert_eq!(check.reason, Some("codemod-pending"));
    assert!(format!("{check:?}").contains("draw-sample:1"), "{check:?}");

    let text = batten::fsio::stream::source_text(root.join("recipes/draw.toml")).unwrap();
    let recipe = batten::codemod_recipe::parse("recipes/draw.toml", &text).unwrap();
    let ran = batten::codemod_recipe::run(
        &batten_ambient::host::HostEnv::default(),
        &batten::fsio::disk::Disk,
        &recipe,
        &root,
        true,
    )
    .unwrap();
    assert_eq!(ran.rewritten, 1);
    assert_eq!(
        batten::fsio::stream::source_text(root.join("tools/c.rs")).unwrap(),
        "fn f(r: R) -> u32 { r.draw() }\n",
        "outside `roots`, nothing is rewritten"
    );
    assert!(batten::doctor::diagnose_codemods(&batten::run_cache::ParseCache::off(), &root).ok);
}

/// A ONE-OFF MIGRATION RUNS FROM ITS FILE (#1276): `batten codemod run <path>`
/// applies a recipe no `[[codemod]]` row registers, so a throwaway never
/// enters the authority.
///
/// Fails by: a recipe file refused for want of a row, or the tree left
/// unrewritten.
#[test]
fn an_unregistered_recipe_file_runs_by_its_path() {
    let dir = crate::common::Fixture::new("codemod-run-file")
        .config("version = 1\n")
        .file(
            "one-off.toml",
            "requires = \"^1.2\"\nsummary = \"old becomes new\"\nedition = \"2024\"\n\
             steps = [{ primitive = \"redirect-calls\", from = [\"old\"], to = \"new\" }]\n\
             fixtures = [{ before = \"fn f() { old(); }\\n\", after = \"fn f() { new(); }\\n\" }]\n",
        )
        .file("src/lib.rs", "fn f() { old(); }\n")
        .git()
        .base_commit()
        .build();
    let ran = crate::common::run_in(&dir, &["codemod", "run", "one-off.toml"]);
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    assert!(ran.out.contains("one-off.toml rewrote 1"), "{}", ran.out);
    assert_eq!(
        batten::fsio::stream::source_text(dir.join("src/lib.rs")).unwrap(),
        "fn f() { new(); }\n"
    );
}
