//! Tabs and sessions: what runs, opening, focusing, moving and closing.

use std::pin::Pin;
use std::task::{Context, Poll};

use crate::events::RequestEvent;
use crate::runtime::{Delivered, Key, SlotRef};
use crate::strings::{PlaceKind, SessionKind, ShellState};
use crate::{Error, ErrorCode, RequestId, Result, SessionId, host};
#[cfg_attr(not(target_arch = "wasm32"), allow(unused_imports))]
use crate::host::Host as _;

/// The job a plugin runs in a session (`terminal::run`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobInfo {
    pub job: RequestId,
    pub plugin: String,
    pub command: String,
    pub started_ms: u64,
}

/// A snapshot of a session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionInfo {
    pub id: SessionId,
    /// Stable across restarts of the application.
    pub key: String,
    pub title: String,
    pub kind: SessionKind,
    pub profile_id: Option<String>,
    pub profile_name: Option<String>,
    pub host: Option<String>,
    pub user: Option<String>,
    /// Reported by the shell integration.
    pub os: Option<String>,
    /// Reported with OSC 7.
    pub cwd: Option<String>,
    pub cwd_host: Option<String>,
    pub shell: ShellState,
    pub job: Option<JobInfo>,
    pub connected: bool,
    pub focused: bool,
    pub visible: bool,
    /// The plugin owning a background session.
    pub background_owner: Option<String>,
    pub window: Option<u64>,
    pub tab: Option<u64>,
    pub columns: u32,
    pub rows: u32,
}

impl SessionInfo {
    /// A connected local session of 80×24 with shell state `unknown`: a start for tests.
    pub fn new(id: SessionId, title: impl Into<String>) -> Self {
        SessionInfo {
            id,
            key: format!("session-{id}"),
            title: title.into(),
            kind: SessionKind::Local,
            profile_id: None,
            profile_name: None,
            host: None,
            user: None,
            os: None,
            cwd: None,
            cwd_host: None,
            shell: ShellState::Unknown,
            job: None,
            connected: true,
            focused: false,
            visible: true,
            background_owner: None,
            window: Some(1),
            tab: Some(id),
            columns: 80,
            rows: 24,
        }
    }
}

/// Where a session goes.
#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    pub kind: PlaceKind,
    /// The session to split or open the tab next to; the focused one by default.
    pub next_to: Option<SessionId>,
    /// Share of the new pane, 0.1–0.9.
    pub ratio: Option<f32>,
}

impl Place {
    pub fn new(kind: PlaceKind) -> Self {
        Place { kind, next_to: None, ratio: None }
    }

    pub fn tab() -> Self {
        Place::new(PlaceKind::Tab)
    }

    pub fn split_right() -> Self {
        Place::new(PlaceKind::SplitRight)
    }

    pub fn split_left() -> Self {
        Place::new(PlaceKind::SplitLeft)
    }

    pub fn split_bottom() -> Self {
        Place::new(PlaceKind::SplitBottom)
    }

    pub fn split_top() -> Self {
        Place::new(PlaceKind::SplitTop)
    }

    /// No tab: a background session, owned by the plugin.
    pub fn background() -> Self {
        Place::new(PlaceKind::Background)
    }

    pub fn next_to(mut self, session: SessionId) -> Self {
        self.next_to = Some(session);
        self
    }

    pub fn ratio(mut self, ratio: f32) -> Self {
        self.ratio = Some(ratio);
        self
    }
}

/// What [`open`] opens.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum OpenTarget {
    Profile(String),
    /// `user@host:port`.
    QuickConnect(String),
    /// The default local shell, or a local profile.
    LocalShell(Option<String>),
    /// A new shell on the host of a session (SSH: a new channel of its connection).
    ShellOn(SessionId),
    /// A session type of the plugin, with its options as JSON.
    SessionType { type_id: String, options: String },
}

/// What [`open`] opens and how.
#[derive(Debug, Clone, PartialEq)]
pub struct OpenOptions {
    pub target: OpenTarget,
    pub place: Option<Place>,
    pub activate: Option<bool>,
    pub cwd: Option<String>,
}

impl OpenOptions {
    fn new(target: OpenTarget) -> Self {
        OpenOptions { target, place: None, activate: None, cwd: None }
    }

    pub fn profile(id: impl Into<String>) -> Self {
        Self::new(OpenTarget::Profile(id.into()))
    }

    pub fn quick_connect(address: impl Into<String>) -> Self {
        Self::new(OpenTarget::QuickConnect(address.into()))
    }

    pub fn local_shell(profile: Option<&str>) -> Self {
        Self::new(OpenTarget::LocalShell(profile.map(str::to_string)))
    }

    pub fn shell_on(session: SessionId) -> Self {
        Self::new(OpenTarget::ShellOn(session))
    }

    /// Session type `type_id` of this plugin with `options` (serialized to JSON).
    pub fn session_type(type_id: impl Into<String>, options: &impl serde::Serialize) -> Self {
        let options = serde_json::to_string(options).expect("serializable options");
        Self::new(OpenTarget::SessionType { type_id: type_id.into(), options })
    }

    /// Where it goes; a tab next to the focused session by default.
    pub fn place(mut self, place: Place) -> Self {
        self.place = Some(place);
        self
    }

    /// False: opens without moving the keyboard focus (true by default).
    pub fn activate(mut self, on: bool) -> Self {
        self.activate = Some(on);
        self
    }

    /// The working folder; over SSH entered with `cd` once the shell integration is ready.
    pub fn cwd(mut self, path: impl Into<String>) -> Self {
        self.cwd = Some(path.into());
        self
    }
}

/// How opening a session goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenState {
    Opened(SessionId),
    /// The user answers a host key, password or keyboard-interactive prompt in the session;
    /// `Opened` or `Failed` follows.
    WaitingForUser(SessionId),
    Failed(Error),
}

/// The states of a session being opened, a stream ending with `Opened` or `Failed`.
pub struct Opening {
    request: RequestId,
    slot: SlotRef,
}

impl Opening {
    fn new(request: RequestId) -> Self {
        Opening { request, slot: SlotRef::open(Key::Request(request)) }
    }

    /// The request id.
    pub fn request(&self) -> RequestId {
        self.request
    }

    /// The next state; `None` after the last.
    pub async fn next(&mut self) -> Option<OpenState> {
        std::future::poll_fn(|cx| self.poll_state(cx)).await
    }

    /// Waits until the session is open (past any `WaitingForUser`).
    pub async fn opened(mut self) -> Result<SessionId> {
        while let Some(state) = self.next().await {
            match state {
                OpenState::Opened(id) => return Ok(id),
                OpenState::Failed(error) => return Err(error),
                OpenState::WaitingForUser(_) => {}
            }
        }
        Err(Error::new(ErrorCode::Failed, "opening ended without a result"))
    }

    fn poll_state(&self, cx: &mut Context<'_>) -> Poll<Option<OpenState>> {
        self.slot.poll_take(cx, |e| match e {
            Delivered::Request(RequestEvent::OpenResult { state, .. }) => Some(state.clone()),
            _ => None,
        })
    }
}

impl futures_core::Stream for Opening {
    type Item = OpenState;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<OpenState>> {
        self.poll_state(cx)
    }
}

/// Every session, background sessions included.
pub fn list() -> Vec<SessionInfo> {
    host::with(|h| h.sessions_list())
}

pub fn get(id: SessionId) -> Result<SessionInfo> {
    host::with(|h| h.sessions_get(id))
}

/// Capability `sessions`: opens a session; follow it with [`Opening::opened`] or
/// [`Opening::next`].
pub fn open(options: OpenOptions) -> Result<Opening> {
    host::with(|h| h.sessions_open(&options)).map(Opening::new)
}

/// Capability `sessions`: shows the session and moves the keyboard focus to it.
pub fn focus(id: SessionId) -> Result<()> {
    host::with(|h| h.sessions_focus(id))
}

/// Capability `sessions`: selects the session's tab without raising its window or moving the
/// keyboard focus.
pub fn show(id: SessionId) -> Result<()> {
    host::with(|h| h.sessions_show(id))
}

/// Capability `sessions`: moves a session; a background one into a tab or split.
pub fn move_to(id: SessionId, place: Place) -> Result<()> {
    host::with(|h| h.sessions_move_to(id, &place))
}

/// Capability `sessions`.
pub fn rename(id: SessionId, title: &str) -> Result<()> {
    host::with(|h| h.sessions_rename(id, title))
}

/// Capability `sessions`.
pub fn reconnect(id: SessionId) -> Result<()> {
    host::with(|h| h.sessions_reconnect(id))
}

/// Capability `sessions`.
pub fn close(id: SessionId) -> Result<()> {
    host::with(|h| h.sessions_close(id))
}

/// Capability `sessions`: reopens the tab closed last.
pub fn reopen_closed() -> Result<Opening> {
    host::with(|h| h.sessions_reopen_closed()).map(Opening::new)
}

/// Capability `sessions`: the host's profile selector; `None` when the user cancels.
pub async fn pick_profile() -> Result<Option<String>> {
    let id = host::with(|h| h.sessions_pick_profile())?;
    crate::ui::result_of(id, |e: &Delivered| match e {
        Delivered::Request(RequestEvent::ProfilePicked { profile, .. }) => Some(Ok(profile.clone())),
        _ => None,
    })
    .await
}

/// Capability `sessions`: the tab's attention mark, cleared when the user focuses it.
pub fn set_attention(id: SessionId, on: bool) -> Result<()> {
    host::with(|h| h.sessions_set_attention(id, on))
}

/// Capability `sessions`: a color scheme for this session only; `None` restores the profile's.
pub fn set_color_scheme(id: SessionId, scheme: Option<&str>) -> Result<()> {
    host::with(|h| h.sessions_set_color_scheme(id, scheme))
}
