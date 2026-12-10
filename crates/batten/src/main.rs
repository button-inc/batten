//! The `batten` binary: resolve the output mode, parse arguments, run, and
//! translate the outcome into a process exit status. All real logic lives in the
//! library crate.
//!
//! Stderr is written through [`batten::output`] rather than `eprintln!`, which is
//! what lets the §3 ladder exist at all: a `print`-shaped write has no mode to
//! consult, so `--quiet` could only ever be a promise. The lint that used to
//! permit `print_stderr` here is gone with it.

use std::io::{self, Write};
use std::process::ExitCode;

use anyhow::Result;
use batten::output::{self, Mode};

/// mimalloc, not the platform allocator (CLOUD-2315): see the workspace
/// manifest's `mimalloc` row for the measurement. Linux glibc only, as the crate
/// manifest says why.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

fn main() -> ExitCode {
    // BEFORE THE OUTPUT MODE, LET ALONE THE PARSER (CLOUD-1455). When the kernel
    // runs a provisioned tool's launcher it re-enters this binary, and everything
    // after the launcher's path is the tool's argv — so reading `-v` or `--quiet`
    // out of it would answer a flag meant for somebody else's program.
    if let Some(failure) = batten::provision::launched(std::env::args_os()) {
        return report(&failure, Mode::default(), &mut io::stderr());
    }
    // AS CARGO'S `RUSTC_WRAPPER`, for the same reason and before the same
    // parsing (CLOUD-2197): everything after the compiler's path is rustc's.
    if let Some(code) = batten::rustc_wrapped(std::env::args_os()) {
        return code;
    }
    // AS A LOCK-WAIT HELPER (CLOUD-2789): a waiter off Linux re-enters this
    // binary to block on a lock it can end; the argv is the mode and the path.
    if let Some(code) = batten_facts::lock_wait::helped(std::env::args_os()) {
        return code;
    }
    // AND AS ITS WAITER: a held lock off Linux is waited on through such a
    // helper, started by `exec`'s placed spawn. Installed once, here, because
    // only this binary has the helper entry above; a library or a test harness
    // installs none and is refused by name instead of spawning itself.
    let _installed = batten_facts::lock_wait::install(batten::exec::spawn_lock_helper);
    // A STALLED OUTPUT PIPE'S WAIT reaches the lap record through this sink,
    // so `exec` never names the recorder (CLOUD-1544 T9, CLOUD-2821).
    batten::exec::install_output_wait(batten::recorder::record_wait_entry);
    // A STEP REACHES THE SHARED RECEIPT STORE through these, so `step` never
    // names `land` (CLOUD-2821).
    batten::step::install_shared_store(batten::step::SharedStore {
        refresh: batten::land::receipts::refresh,
        join: batten::land::receipts::join,
    });
    // THE JOURNAL REACHES ITS LAP through these, so `mutate` never names
    // `land` (#1276, 10 Dec; `module_closure`).
    batten::mutate::resume::install_lap_calls(batten::mutate::resume::LapCalls {
        in_this_lap: batten::land::in_this_lap,
        export_soon: batten::land::receipts::export_soon,
        export_now: batten::land::receipts::export_now,
        join_if_written: batten::land::receipts::join_if_written,
    });
    // A SCHEMA SWEEP OVER A LISTING FILE (CLOUD-2253), and AS NEXTEST'S
    // `run-wrapper` while the sweep records reach: everything after the marker
    // is the listing, or the case's argv.
    if let Some(code) = batten::mutate::schema::ran(std::env::args_os()) {
        return code;
    }
    if let Some(code) = batten::mutate::schema::recorded(std::env::args_os()) {
        return code;
    }
    // THE WRAPPER EACH CASE OF A JOURNALED STEP RUNS UNDER (CLOUD-2772): the
    // argv is the journal's directory, then the case's.
    if let Some(code) = batten::mutate::resume::wrapped(std::env::args_os()) {
        return code;
    }
    // AS A GIT HOOK (CLOUD-2339): every git hook links to this binary, and
    // everything after a hook name in argv[0] is git's.
    // A HOOK EITHER ANSWERS OR NAMES THIS ENGINE'S OWN ARGV, which then runs
    // here in place of this process's argv (5 Dec): no second engine start.
    let (args, hooked): (Vec<std::ffi::OsString>, Option<String>) =
        match batten::githook::dispatched(std::env::args_os()) {
            Some(batten::githook::Hooked::Exit(code)) => return code.into(),
            Some(batten::githook::Hooked::Run { name, argv }) => (argv, Some(name)),
            None => (std::env::args_os().collect(), None),
        };
    // Resolved before parsing, and from the raw argument list, because a *usage*
    // error must still be reported — and at that point `clap` has refused to
    // produce any parsed value to read the mode from.
    let flags = output::Presentation::from_argv(args.iter().skip(1).cloned());
    // NOT `.lock()`. A held `StderrLock` is not reentrant, and `batten exec` tees a
    // child's streams from worker threads — so holding either lock across the run
    // deadlocks the moment a wrapped command actually writes something. Measured:
    // `batten exec -- sh -c 'echo hi'` hung forever while `exit 0` passed, which is
    // the worst possible way to find out. `Stdout`/`Stderr` lock per write instead,
    // which costs a mutex acquire and removes the footgun.
    let mut err = io::stderr();
    // A bad `BATTEN_LOG_LEVEL` is itself a usage error, reported under the
    // default mode: loud and uncoloured, the reading that cannot hide a message.
    let (mode, resolution) = match output::resolve(&flags) {
        Ok(mode) => (mode, Ok(())),
        Err(failure) => (Mode::default(), Err(failure)),
    };
    if let Err(failure) = resolution {
        return report(&failure, mode, &mut err);
    }
    // PUBLISH ON WRITE, NEVER ON EXIT (CLOUD-1544, CLOUD-2974): every open of
    // the unit store arms the drainer, which pushes in the background while
    // the run works. No exit waits on it: measured 5 Dec, joining cost a
    // receipt hit 2,619 ms against 157 ms with no state repository, on every
    // process, hooks included. A push cut off at exit either landed or did
    // not (a compare-and-swap; a row is marked exported only after it lands),
    // the next start pushes what is left, and the land lap joins at its end
    // and refuses green while anything is unexported.
    let _armed = batten::record::ON_OPEN.set(batten::land::receipts::arm);
    let outcome = real_main(mode, &args, &mut err);
    if let Some(line) = batten::land::receipts::pushed_line() {
        batten::step::counters(&mut err, &line);
    }
    // THE HOOK'S CONTRACT, NOT THE VERB'S: `0`, or `2` (`hook-command-failed`)
    // for a run that decided anything else, as a spawned command's exit was
    // mapped. An internal failure keeps its report and its code.
    if let Some(name) = hooked {
        let ran = match &outcome {
            Ok(_) => true,
            Err(failure) => failure.downcast_ref::<batten::Passthrough>().is_some(),
        };
        if ran {
            let succeeded = matches!(outcome, Ok(batten::ExitCode::Success));
            return batten::githook::answer(&name, succeeded, &mut err).into();
        }
    }
    match outcome {
        Ok(code) => code.into(),
        Err(failure) => report(&failure, mode, &mut err),
    }
}

/// Write a failure to stderr and pick its exit code.
///
/// Four destinations, distinguished by type rather than by message, and **none
/// of them gated by the ladder**:
///
/// * A wrapped command's own code is not Batten's answer at all: `batten exec` is
///   transparent, so the code is returned with **no output of Batten's own**.
///   Saying anything here would be Batten narrating a result it did not produce.
///
/// * A mediation deny is a *verdict*: it prints its reason unprefixed, because a
///   hook host hands stderr back to the model as the reason and `batten: ` there
///   reads as a tool crash.
/// * An expected bad-input error (§7) maps to Usage and prints as a clean
///   one-line message. Exit `1` is defined as *fail loud, do not block* — a
///   statement about the invocation, not chatter about it — so `--silent` must
///   not empty it.
/// * An internal failure to *complete* prints its full chain for diagnosis.
///
/// The last two render as ONE CLASSED FINDING (CLOUD-2078): `input parse
/// refused` or the fault's declared class for a usage error, `verb run broken`
/// with the chain as subjects for an internal one, through the same
/// projection every other refusal takes. A message's further lines, and a
/// backtrace `RUST_BACKTRACE` captured, follow the finding as diagnosis.
fn report(failure: &anyhow::Error, mode: Mode, err: &mut dyn Write) -> ExitCode {
    if let Some(passthrough) = failure.downcast_ref::<batten::Passthrough>() {
        return ExitCode::from(passthrough.byte());
    }
    if let Some(denial) = failure.downcast_ref::<batten::Denial>() {
        let _ = output::verdict(err, &denial.to_string());
        return batten::ExitCode::Violation.into();
    }
    // A READER THAT HUNG UP IS NOT A BATTEN FAULT. `batten capture list | head`
    // closes stdout once it has its lines, and the next write fails `EPIPE`.
    // The run did not complete, so the code stays `Internal` — success would
    // claim a verdict it never finished printing — but a finding and a
    // backtrace would diagnose a defect that does not exist.
    if failure.chain().any(|cause| {
        cause
            .downcast_ref::<io::Error>()
            .is_some_and(|error| error.kind() == io::ErrorKind::BrokenPipe)
    }) {
        return batten::ExitCode::Internal.into();
    }
    let code = if failure.downcast_ref::<batten::UsageError>().is_some() {
        batten::ExitCode::Usage
    } else {
        batten::ExitCode::Internal
    };
    let mut text = match batten::refusal::of_failure(failure) {
        Some((refusal, rest)) => {
            let mut text = refusal.render_finding(batten::refusal::Arm::Full);
            if !rest.is_empty() {
                text.push('\n');
                text.push_str(&rest);
            }
            text
        }
        None => failure.to_string(),
    };
    // A BACKTRACE DIAGNOSES BATTEN, so only an internal failure carries one: a
    // usage refusal is about the caller's input, and frames there are noise.
    if code == batten::ExitCode::Internal
        && failure.backtrace().status() == std::backtrace::BacktraceStatus::Captured
    {
        text.push('\n');
        text.push_str(&failure.backtrace().to_string());
    }
    let _ = output::error(mode, err, &text);
    code.into()
}

/// Clap's own usage error, as the same classed finding (CLOUD-2078): its first
/// line is the subject and the usage hint it prints after follows as diagnosis.
fn report_usage(rendered: &str, mode: Mode, err: &mut dyn Write) {
    let mut lines = rendered.trim().lines();
    let head = lines
        .next()
        .unwrap_or_default()
        .trim_start_matches("error: ")
        .to_owned();
    let subjects = [batten::verdict::artifact(&head)];
    let refusal = batten::refusal::Refusal::engine(
        batten::error::Native::UsageRefused,
        &subjects,
        batten::refusal::Fix::None,
    );
    let mut text = refusal.render_finding(batten::refusal::Arm::Full);
    let rest: Vec<&str> = lines.collect();
    if !rest.is_empty() {
        text.push('\n');
        text.push_str(rest.join("\n").trim_start_matches('\n'));
    }
    let _ = output::error(mode, err, &text);
}

fn real_main(
    mode: Mode,
    args: &[std::ffi::OsString],
    err: &mut dyn Write,
) -> Result<batten::ExitCode> {
    // Not `parse()`: clap's own exit path uses code 2, which under this contract
    // is the policy verdict. Render the message clap already composed, then map
    // the outcome onto the one table — help and version are a successful answer
    // on stdout, everything else is a usage error.
    //
    // Clap's render is *not* ladder-gated, and cannot be: the flags may not have
    // parsed, so suppressing the usage message would leave a bare `1` explaining
    // nothing (`an_unknown_flag_is_a_usage_error_even_under_silent`).
    //
    // THE PIN IS FOLLOWED FIRST, OVER THE RAW ARGV (CLOUD-2840): a stale binary
    // that parsed first refused what only the pinned engine knows. `try_parse`
    // and `run` both take the entry, so neither is reachable without it.
    let entry = match batten::enter(args, err)? {
        batten::Entered::Answered(code) => return Ok(code),
        batten::Entered::Parse(entry) => entry,
    };
    let cli = match batten::cli::try_parse(entry.followed(), args) {
        Ok(cli) => cli,
        Err(failure) => {
            // A HOOK CALL THIS BUILD CANNOT PARSE still goes to the engine its
            // pin resolved, which would have been handed the payload.
            if let Some(code) = entry.unparsed() {
                return code;
            }
            // `--help` and `--version` are an answer on stdout, untouched; a
            // usage error is a classed finding like every other refusal.
            if !failure.use_stderr() {
                let _ = failure.print();
                return Ok(batten::ExitCode::Success);
            }
            report_usage(&failure.render().to_string(), mode, err);
            return Ok(batten::ExitCode::Usage);
        }
    };
    // Nothing emits at `Verbose` or above yet — the ladder is the mechanism, and
    // the messages that will use it belong to the verbs that grow them (G10).
    // This one line proves the gated channel is wired to the resolved mode.
    let _ = output::message(
        mode,
        batten::Verbosity::Verbose,
        err,
        "resolved the output mode; running",
    );
    // stdout is the answer channel. Deliberately unlocked, for the reason given on
    // the stderr handle above; flushed explicitly before exit so buffered output is
    // never dropped.
    let mut out = io::stdout();
    let code = batten::run(cli, entry, mode, &mut out, err)?;
    out.flush()?;
    Ok(code)
}
