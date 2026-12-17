//! Reading, writing and running commands in terminals.

use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};

use crate::events::RequestEvent;
use crate::runtime::{Delivered, Key, SlotRef};
use crate::{RequestId, Result, SessionId, host};
#[cfg_attr(not(target_arch = "wasm32"), allow(unused_imports))]
use crate::host::Host as _;

/// Lines of a terminal by absolute line number: counted from the start of the session, not
/// renumbered when the scrollback drops its oldest lines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lines {
    pub first: u64,
    pub last: u64,
    /// The oldest line still readable.
    pub oldest: u64,
    pub text: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TermSize {
    pub columns: u32,
    pub rows: u32,
    pub scrollback: u32,
    pub alternate_screen: bool,
    pub cursor_line: u64,
    pub cursor_column: u32,
}

/// A command of the shell integration's history.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandRecord {
    pub id: u64,
    pub command: String,
    pub cwd: Option<String>,
    pub exit: Option<i32>,
    pub started_ms: u64,
    pub finished_ms: Option<u64>,
    pub output_first: u64,
    pub output_last: Option<u64>,
    /// The plugin that ran it; `None` when the user did.
    pub by: Option<String>,
}

/// Output of a job read by offset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobChunk {
    pub text: String,
    /// The offset to read from next.
    pub next: u64,
    /// Output before this offset was dropped.
    pub dropped_before: u64,
}

/// A piece of a session's output (`terminal-events`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputChunk {
    /// UTC milliseconds when the host read it from the session.
    pub time_ms: u64,
    pub data: Vec<u8>,
}

/// Which way [`emit`] sends data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    /// To the screen.
    ToTerminal,
    /// To the session, as input.
    ToSession,
}

/// Capability `terminal-read`: plain text lines; without `first` the last `count`.
pub fn read(id: SessionId, first: Option<u64>, count: u32) -> Result<Lines> {
    host::with(|h| h.terminal_read(id, first, count))
}

/// Capability `terminal-read`: the selected text.
pub fn selection(id: SessionId) -> Result<Option<String>> {
    host::with(|h| h.terminal_selection(id))
}

pub fn size(id: SessionId) -> Result<TermSize> {
    host::with(|h| h.terminal_size(id))
}

/// Capability `terminal-read`: starts or stops copying the session's output to
/// [`Plugin::on_output`](crate::Plugin::on_output).
pub fn observe(id: SessionId, on: bool) -> Result<()> {
    host::with(|h| h.terminal_observe(id, on))
}

/// Capability `terminal-write`: input, as typed, with source `plugin`.
pub fn write(id: SessionId, data: impl AsRef<[u8]>) -> Result<()> {
    host::with(|h| h.terminal_write(id, data.as_ref()))
}

/// Capability `terminal-read`: the last `count` commands of the shell integration, oldest first
/// (the host keeps 1000 per session).
pub fn commands(id: SessionId, count: u32) -> Result<Vec<CommandRecord>> {
    host::with(|h| h.terminal_commands(id, count))
}

/// Capability `terminal-write`: injects the shell integration into the running shell.
pub fn integrate(id: SessionId) -> Result<()> {
    host::with(|h| h.terminal_integrate(id))
}

/// Capability `terminal-transform`: sends data from the plugin's middleware stage.
pub fn emit(id: SessionId, direction: Direction, data: impl AsRef<[u8]>) -> Result<()> {
    host::with(|h| h.terminal_emit(id, direction, data.as_ref()))
}

/// Capability `terminal-write`: runs `command` in the session's shell when it is ready
///. Fails at once with `busy`, `full-screen`, `no-shell-integration`,
/// `multiline-unsupported` or `closed`.
pub fn run(id: SessionId, command: &str) -> Result<Job> {
    let job = host::with(|h| h.terminal_run(id, command))?;
    let slot = SlotRef::open(Key::Request(job));
    Ok(Job { id: JobId(job), output: JobOutput { slot: slot.clone() }, finished: JobFinish { slot } })
}

/// A command running in a session: its output as it comes and how it ended, read separately
/// (`let Job { output, finished, .. } = job;`).
pub struct Job {
    pub id: JobId,
    pub output: JobOutput,
    pub finished: JobFinish,
}

/// A job's id, for what can be done with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct JobId(pub RequestId);

impl JobId {
    /// The job's output from `offset`, at most `max` bytes; the host keeps the last 1 MiB.
    pub fn read(self, offset: u64, max: u32) -> Result<JobChunk> {
        host::with(|h| h.terminal_job_read(self.0, offset, max))
    }

    /// Sends Ctrl+C once to the job while it runs.
    pub fn cancel(self) -> Result<()> {
        host::with(|h| h.terminal_cancel(self.0))
    }

    /// Frees the output the host keeps for the finished job.
    pub fn release(self) {
        host::with(|h| h.terminal_job_release(self.0))
    }
}

/// New output of a job, line by line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobText {
    pub text: String,
    /// Bytes left out before `text` because events piled up; read them with [`JobId::read`].
    pub skipped: u64,
}

/// How a job ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobFinished {
    pub job: RequestId,
    pub exit: Option<i32>,
    pub duration_ms: u64,
    /// The host kept only the last 1 MiB of the output.
    pub truncated: bool,
    /// The user typed into the terminal while the job ran.
    pub user_input: bool,
}

/// The output of a job as it comes; ends when the job does.
pub struct JobOutput {
    slot: SlotRef,
}

impl JobOutput {
    pub async fn next(&mut self) -> Option<JobText> {
        std::future::poll_fn(|cx| self.poll_text(cx)).await
    }

    /// All output until the job ends.
    pub async fn text(mut self) -> String {
        let mut all = String::new();
        while let Some(chunk) = self.next().await {
            all.push_str(&chunk.text);
        }
        all
    }

    fn poll_text(&self, cx: &mut Context<'_>) -> Poll<Option<JobText>> {
        self.slot.poll_take(cx, |e| match e {
            Delivered::Request(RequestEvent::JobOutput { text, skipped, .. }) => Some(JobText { text: text.clone(), skipped: *skipped }),
            _ => None,
        })
    }
}

impl futures_core::Stream for JobOutput {
    type Item = JobText;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<JobText>> {
        self.poll_text(cx)
    }
}

/// Resolves when the job ends.
pub struct JobFinish {
    slot: SlotRef,
}

impl Future for JobFinish {
    type Output = JobFinished;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<JobFinished> {
        self.slot.with(|slot| {
            let found = slot.take(|e| match e {
                Delivered::Request(RequestEvent::JobFinished(f)) => Some(f.clone()),
                _ => None,
            });
            match found {
                Some(finished) => Poll::Ready(finished),
                None => {
                    slot.wait(cx.waker());
                    Poll::Pending
                }
            }
        })
    }
}
