//! The child-command seam's answers (CLOUD-3135): a value a run carries, so a
//! case asks the engine what it does with a command's exit and output without
//! building or running the command. A leaf, so the run's cache carries it
//! without depending on the module that spawns.

/// A command's scripted answer: what a case's runner says the command exited
/// with and wrote, standing in for its spawn (CLOUD-3135, the testing trophy).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Answered {
    /// The code the command reports.
    pub exit: i32,
    /// What it wrote to stdout.
    pub stdout: Vec<u8>,
    /// What it wrote to stderr.
    pub stderr: Vec<u8>,
}

/// What a [`Runner`] asks its script: the answer for an argv, `None` to spawn.
type Script = dyn Fn(&[String]) -> Option<Answered> + Send + Sync;

/// What answers a run's commands: one the script answers `None` for still
/// spawns.
#[derive(Clone)]
pub struct Runner(std::sync::Arc<Script>);

impl Runner {
    /// The runner answering each command `script` does.
    #[must_use]
    pub fn new(script: impl Fn(&[String]) -> Option<Answered> + Send + Sync + 'static) -> Self {
        Self(std::sync::Arc::new(script))
    }

    /// The script's answer for `command`, if it has one.
    #[must_use]
    pub fn answer(&self, command: &[String]) -> Option<Answered> {
        (self.0)(command)
    }
}

impl std::fmt::Debug for Runner {
    /// The script is a closure, so it is named rather than printed.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Runner(<script>)")
    }
}
