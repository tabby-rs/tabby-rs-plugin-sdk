//! Events. Broadcast events reach the plugin's handler methods of
//! [`Plugin`](crate::Plugin) (`on_session_opened` and so on) when the manifest declares them in
//! `events`; the results of requests resolve the futures and streams the SDK returns, so a plugin
//! seldom sees [`RequestEvent`] itself (tests deliver them).

use crate::files::FileOutput;
use crate::http_server::HttpRequestHead;
use crate::sessions::{OpenState, SessionInfo};
use crate::ssh::Forward;
use crate::streams::{StreamChannel, StreamEnd};
use crate::terminal::{CommandRecord, JobFinished, OutputChunk};
use crate::ui::OpenedFile;
use crate::{RequestId, Result, SessionId, StreamId};
#[cfg_attr(not(target_arch = "wasm32"), allow(unused_imports))]
use crate::host::Host as _;

/// `config-events`.
#[derive(Debug, Clone, PartialEq)]
pub enum ConfigEvent {
    SettingsChanged,
    ProfilesChanged,
    ThemeChanged,
    /// The new language code.
    LanguageChanged(String),
}

/// `session-events`.
#[derive(Debug, Clone, PartialEq)]
pub enum SessionEvent {
    Opened(SessionInfo),
    Closed(SessionId),
    Focused(SessionId),
    Blurred(SessionId),
    /// Title, connection, cwd, shell state or job changed.
    Changed(SessionInfo),
    Resized { session: SessionId, columns: u32, rows: u32 },
    Bell(SessionId),
}

/// `terminal-events`.
#[derive(Debug, Clone, PartialEq)]
pub enum TerminalEvent {
    /// Raw output of a session observed (`observe`, `terminal::observe`).
    Output { session: SessionId, chunks: Vec<OutputChunk> },
    /// Output left out because more than 1 MiB waited.
    OutputDropped { session: SessionId, bytes: u64 },
    CommandStarted { session: SessionId, command: CommandRecord },
    CommandFinished { session: SessionId, command: CommandRecord },
}

/// `ssh-events`.
#[derive(Debug, Clone, PartialEq)]
pub enum SshEvent {
    ForwardsChanged(SessionId),
}

/// `request-events`: results of the plugin's own requests.
#[derive(Debug, Clone, PartialEq)]
pub enum RequestEvent {
    OpenResult { request: RequestId, state: OpenState },
    ProfilePicked { request: RequestId, profile: Option<String> },
    FileOpened { request: RequestId, result: Result<OpenedFile> },
    /// The file's name.
    FileSaved { request: RequestId, result: Result<String> },
    Clipboard { request: RequestId, result: Result<String> },
    Secret { request: RequestId, result: Result<Option<String>> },
    File { request: RequestId, result: Result<FileOutput> },
    TransferProgress { request: RequestId, done: u64, total: Option<u64> },
    Forward { request: RequestId, result: Result<Forward> },
    HttpHead { request: RequestId, status: u16, headers: Vec<(String, String)> },
    HttpBody { request: RequestId, data: Vec<u8> },
    HttpEnd { request: RequestId, result: Result<()> },
    JobOutput { job: RequestId, text: String, skipped: u64 },
    JobFinished(JobFinished),
    StreamData { stream: StreamId, channel: StreamChannel, data: Vec<u8> },
    StreamEnd { stream: StreamId, end: StreamEnd },
    StreamWritable(StreamId),
    SessionWritable(SessionId),
    SessionOutputClosed(SessionId),
    Timer(RequestId),
}

/// `server-events`: requests to the plugin's HTTP endpoints. The SDK hands each new request to
/// [`Plugin::on_http_request`](crate::Plugin::on_http_request) as an
/// [`IncomingRequest`](crate::http_server::IncomingRequest) and routes the others to it.
#[derive(Debug, Clone, PartialEq)]
pub enum ServerEvent {
    HttpRequest(HttpRequestHead),
    HttpRequestBody { request: RequestId, data: Vec<u8>, last: bool },
    HttpDisconnected(RequestId),
    HttpWritable(RequestId),
}

impl ConfigEvent {
    /// The name declared in the manifest's `events`.
    pub fn kind(&self) -> &'static str {
        match self {
            ConfigEvent::SettingsChanged => "settings-changed",
            ConfigEvent::ProfilesChanged => "profiles-changed",
            ConfigEvent::ThemeChanged => "theme-changed",
            ConfigEvent::LanguageChanged(_) => "language-changed",
        }
    }
}

impl SessionEvent {
    /// The name declared in the manifest's `events`.
    pub fn kind(&self) -> &'static str {
        match self {
            SessionEvent::Opened(_) => "session-opened",
            SessionEvent::Closed(_) => "session-closed",
            SessionEvent::Focused(_) => "session-focused",
            SessionEvent::Blurred(_) => "session-blurred",
            SessionEvent::Changed(_) => "session-changed",
            SessionEvent::Resized { .. } => "session-resized",
            SessionEvent::Bell(_) => "session-bell",
        }
    }
}

impl TerminalEvent {
    /// The name declared in the manifest's `events`; `output` and `output-dropped` are not
    /// declared (`observe`, `terminal::observe`).
    pub fn kind(&self) -> &'static str {
        match self {
            TerminalEvent::Output { .. } => "output",
            TerminalEvent::OutputDropped { .. } => "output-dropped",
            TerminalEvent::CommandStarted { .. } => "command-started",
            TerminalEvent::CommandFinished { .. } => "command-finished",
        }
    }
}

impl SshEvent {
    pub fn kind(&self) -> &'static str {
        match self {
            SshEvent::ForwardsChanged(_) => "forwards-changed",
        }
    }
}

/// Starts receiving broadcast events `kinds` (`session-focused` …), within those the manifest
/// declares.
pub fn subscribe(kinds: &[&str]) -> Result<()> {
    crate::host::with(|h| h.events_subscribe(&strings(kinds)))
}

/// Stops receiving broadcast events `kinds`.
pub fn unsubscribe(kinds: &[&str]) {
    crate::host::with(|h| h.events_unsubscribe(&strings(kinds)))
}

fn strings(kinds: &[&str]) -> Vec<String> {
    kinds.iter().map(|k| k.to_string()).collect()
}
