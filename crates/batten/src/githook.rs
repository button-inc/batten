//! Batten as every git hook (CLOUD-2339).
//!
//! `batten wiring gate` links each githooks(5) name to the running binary, so
//! when git runs a hook it runs batten. [`dispatched`] recognises that from
//! argv[0] before the parser sees anything, loads the committed `[hook.git]`
//! table, and passes git's arguments and streams through to the argv declared
//! for that name. [`validate`] holds the table at config load.
//!
//! This retires the authored hook body's four jobs: resolving the runner
//! (`mise exec --` is the row's own argv), the per-commit `--profile '!slow'`
//! (also the row's argv), and the re-entry guard on a live `BATTEN_GATE_PID`,
//! which lives here in the entry point. The fourth, a probe for `doctor`, is
//! `doctor gate`'s stat of the link.

use std::io::Write;
use std::path::{Path, PathBuf};

use crate::exit::ExitCode;
use crate::loader::resolve;
use crate::{exec, git};

/// Run as a git hook: argv[0] is a githooks(5) name (CLOUD-2339).
///
/// Every git hook links to this binary, so the hook IS batten: it loads the
/// committed `[hook.git]` table from the work tree git runs the hook in, and
/// passes git's own arguments and streams through to the argv declared for
/// that name. A name with no row, or a clone with no config, exits 0.
///
/// Before the output mode and the parser, as [`crate::provision::launched`] and
/// [`crate::rustc_wrapped`] are: everything after argv[0] is git's.
///
/// Exit codes stay inside the 0/1/2/3 contract: the child's `0` is `0`, any
/// other child exit is `2` (`hook-command-failed`), a config that will not
/// load is `1`, a child that could not start is `3`. A live `BATTEN_GATE_PID`
/// marker is `2` (`hook-reentry-refused`): the gate re-entered itself, which
/// once hung a commit, and the declared command is not run.
///
/// `None` when argv[0] names no git hook: the binary parses its own arguments.
#[must_use]
pub fn dispatched(
    cache: &crate::config::ParseCache,
    mut args: impl Iterator<Item = std::ffi::OsString>,
) -> Option<Hooked> {
    let invoked = PathBuf::from(args.next()?);
    let name = invoked.file_name()?.to_str()?.to_owned();
    if !crate::config_model::is_git_hook(&name) {
        return None;
    }
    let rest: Vec<String> = args.map(|arg| arg.to_string_lossy().into_owned()).collect();
    Some(run(cache, &name, &rest, &mut crate::exec::stderr()))
}

/// What a git hook leaves the entry point to do.
#[derive(Debug)]
pub enum Hooked {
    /// The hook is answered: exit with this code.
    Exit(ExitCode),
    /// The hook's one declared argv is this engine's own: run it IN THIS
    /// PROCESS (5 Dec), its published pairs already held by
    /// [`crate::exec::publish`]. A second engine start was 2 of an all-hit
    /// pre-push's processes. The entry maps its outcome with [`answer`].
    Run {
        /// The githooks(5) name, for the refusal [`answer`] words.
        name: String,
        /// The argv to parse in place of this process's own, `batten` first.
        argv: Vec<std::ffi::OsString>,
    },
}

/// The hook contract's code for an in-process run's outcome ([`Hooked::Run`]):
/// `0` is `0`, anything else is `2` (`hook-command-failed`), as a spawned
/// command's non-zero exit is in [`run`].
pub fn answer(name: &str, succeeded: bool, err: &mut dyn Write) -> ExitCode {
    if succeeded {
        return ExitCode::Success;
    }
    let _ = writeln!(err, "batten deny hook-command-failed at {name}");
    ExitCode::Violation
}

/// The program word that names this engine in a declared argv.
const ENGINE: &str = "batten";

/// [`dispatched`]'s body, over git's arguments.
fn run(
    cache: &crate::config::ParseCache,
    name: &str,
    rest: &[String],
    err: &mut dyn Write,
) -> Hooked {
    // Not a repository: nothing can be declared for it, so nothing is owed.
    let Ok(root) = git::repo_root(Path::new(".")) else {
        return Hooked::Exit(ExitCode::Success);
    };
    let config = match resolve::resolve(cache, &root, &resolve::Overrides::default()) {
        Ok(config) => config,
        // A NAME THE TABLE DOES NOT DECLARE OWES NOTHING, LOADABLE OR NOT
        // (5 Dec): a rebase across a pin bump checks out a tree pinning the
        // engine it is replacing, and `reference-transaction` refusing there
        // aborted every ref update, the abort included. Only a declared name
        // carries the refusal.
        Err(_) if declared_raw(cache.files(), &root, name) == Some(false) => {
            return Hooked::Exit(ExitCode::Success);
        }
        Err(error) => {
            let _ = writeln!(err, "batten deny hook-config-unloadable at {name}: {error}");
            return Hooked::Exit(ExitCode::Usage);
        }
    };
    let declared = config.hook.as_ref().map_or_default(|hook| hook.git.clone());
    let Some(run) = declared.get(name) else {
        return Hooked::Exit(ExitCode::Success);
    };
    let marker = cache.env().var(GATE_PID);
    if marker.as_deref().is_some_and(crate::task::pid_exists) {
        let _ = writeln!(
            err,
            "batten deny hook-reentry-refused at {name} pid {}",
            marker.as_deref().unwrap_or_default()
        );
        return Hooked::Exit(ExitCode::Violation);
    }
    let mut published = vec![(GATE_PID.to_owned(), std::process::id().to_string())];
    // A PUSH JUDGES WHAT IT PUSHES (CLOUD-2974): the range a row spells is
    // `${BATTEN_LAP_BASE}..HEAD`, the whole branch for a lap; for pre-push it
    // starts at the upstream's tip where the branch has one, so a push of one
    // commit judges one commit, not the 2,117 a lap does (681 ms untraced).
    if name == "pre-push"
        && let Some(tip) = crate::git::upstream_of_head(
            &batten_ambient::host::current().unwrap_or_default(),
            &root,
        )
        .ok()
        .flatten()
        .and_then(|upstream| {
            crate::git::resolve_ref(
                &batten_ambient::host::current().unwrap_or_default(),
                &root,
                &upstream,
            )
            .ok()
            .flatten()
        })
    {
        published.push((crate::exec::LAP_BASE.to_owned(), tip));
    }
    // TEED, AS `step run` IS (CLOUD-2091, CLOUD-2284): stored alone, a failing
    // command's words reached nobody — this line names no handle, and git shows
    // the person committing only what the hook printed.
    // ONE ARGV OF THIS ENGINE'S OWN RUNS HERE (5 Dec): no second start, no
    // second config read. Anything else is spawned as before.
    if let [argv] = run.argvs().as_slice()
        && argv.first().map(String::as_str) == Some(ENGINE)
    {
        exec::publish(published);
        let argv = argv
            .iter()
            .chain(rest)
            .map(std::ffi::OsString::from)
            .collect();
        return Hooked::Run {
            name: name.to_owned(),
            argv,
        };
    }
    let settings = crate::config_model::ExecConfig {
        tee: true,
        ..crate::config_model::ExecConfig::DEFAULT
    };
    // EACH ARGV IN ORDER, THE FIRST FAILURE DENYING (CLOUD-2974).
    for argv in run.argvs() {
        let mut command = argv.to_vec();
        command.extend(rest.iter().cloned());
        match exec::classify_in_env(cache, &root, &command, &[], &settings, &published) {
            Ok((0, ..)) => {}
            Ok(_) => {
                let _ = writeln!(err, "batten deny hook-command-failed at {name}");
                return Hooked::Exit(ExitCode::Violation);
            }
            Err(error) => {
                let _ = writeln!(
                    err,
                    "batten: the {name} hook's command could not run: {error}"
                );
                return Hooked::Exit(ExitCode::Internal);
            }
        }
    }
    Hooked::Exit(ExitCode::Success)
}

/// Whether the committed authority's raw `[hook.git]` table declares `name`,
/// read as TOML alone, with no schema, pin or validator: what a hook can still
/// answer when the config will not resolve. `None` where the file cannot be
/// read or is not TOML, which keeps the refusal.
fn declared_raw(files: &dyn crate::fsio::files::Files, root: &Path, name: &str) -> Option<bool> {
    let text = files
        .source_text(&root.join(crate::config_model::CONFIG_FILE))
        .ok()?;
    let table: toml::Table = toml::from_str(&text).ok()?;
    let git = table
        .get("hook")
        .and_then(toml::Value::as_table)
        .and_then(|hook| hook.get("git"))
        .and_then(toml::Value::as_table);
    Some(git.is_some_and(|git| git.contains_key(name)))
}

/// The re-entry marker a git hook publishes to the command it runs.
const GATE_PID: &str = "BATTEN_GATE_PID";

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::fsio::files::{Files as _, Memory};

    /// Fails by: the raw read reaching the process's disk instead of the run's
    /// filesystem (every answer then `None`), or an undeclared name read as
    /// declared — a rebase across a pin bump then aborts its ref updates.
    #[test]
    fn a_raw_read_answers_declared_undeclared_or_could_not_look() {
        let files = Memory::new();
        let root = Path::new("/repo");
        files.create_dir_all(root).unwrap();
        assert_eq!(declared_raw(&files, root, "pre-push"), None, "no config");
        files
            .replace(
                &root.join(crate::config_model::CONFIG_FILE),
                b"version = 1\n[hook.git.pre-push]\nrun = [\"batten\", \"check\"]\n",
            )
            .unwrap();
        assert_eq!(declared_raw(&files, root, "pre-push"), Some(true));
        assert_eq!(
            declared_raw(&files, root, "reference-transaction"),
            Some(false)
        );
        files
            .replace(&root.join(crate::config_model::CONFIG_FILE), b"not = [toml")
            .unwrap();
        assert_eq!(declared_raw(&files, root, "pre-push"), None, "not TOML");
    }
}
