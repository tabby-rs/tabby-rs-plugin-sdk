//! Local processes; their streams are [`ByteStream`]s.

use crate::streams::ByteStream;
use crate::{Result, host};
#[cfg_attr(not(target_arch = "wasm32"), allow(unused_imports))]
use crate::host::Host as _;

/// What a process runs: a program of `process_programs` (local) or `ssh_programs` (SSH), its
/// arguments (not through a shell), environment, folder and pseudo terminal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessSpec {
    pub program: String,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub cwd: Option<String>,
    /// Columns and rows of a pseudo terminal; standard error is mixed into the output.
    pub pty: Option<(u32, u32)>,
}

impl ProcessSpec {
    pub fn new(program: impl Into<String>) -> Self {
        ProcessSpec { program: program.into(), args: Vec::new(), env: Vec::new(), cwd: None, pty: None }
    }

    pub fn arg(mut self, arg: impl Into<String>) -> Self {
        self.args.push(arg.into());
        self
    }

    pub fn args<A: Into<String>>(mut self, args: impl IntoIterator<Item = A>) -> Self {
        self.args.extend(args.into_iter().map(Into::into));
        self
    }

    /// Local only; not `PATH`, `LD_*`, `DYLD_*`, `PATHEXT`, `COMSPEC`.
    pub fn env(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.env.push((name.into(), value.into()));
        self
    }

    /// Local only; the home folder by default.
    pub fn cwd(mut self, path: impl Into<String>) -> Self {
        self.cwd = Some(path.into());
        self
    }

    pub fn pty(mut self, columns: u32, rows: u32) -> Self {
        self.pty = Some((columns, rows));
        self
    }
}

/// Capability `process`: starts a program of `process_programs`.
pub fn spawn(spec: &ProcessSpec) -> Result<ByteStream> {
    host::with(|h| h.process_spawn(spec)).map(ByteStream::new)
}
