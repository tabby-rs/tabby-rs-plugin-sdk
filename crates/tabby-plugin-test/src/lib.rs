//! The mock host of the Tabby RS plugin SDK: runs a plugin's logic with `cargo test`, no
//! application needed.
//!
//! [`Harness`] makes the plugin instance and calls its exports as the host would (checking that
//! the plugin exports them and that `plugin.toml` declares the events), over a [`TestHost`]:
//! every host interface in memory, with sessions, settings, secrets, the clipboard, files and
//! virtual time to set up, and what the plugin did to look at. Requests the host answers by
//! itself (secrets, the clipboard, timers, files, opening sessions …) are answered when the
//! harness settles, after each call; the others (HTTP fetches, `terminal::run` jobs, process
//! output …) wait for the test to deliver their events.
//!
//! ```ignore
//! let h = Harness::<MyPlugin>::new();
//! let session = h.host().add_session(SessionInfo::new(0, "bash"));
//! h.host().set_clipboard("hello");
//! h.run_command_in("paste-upper", "", h.context(session)).unwrap();
//! assert_eq!(h.host().typed(session), "HELLO");
//! ```

use std::cell::{Ref, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::marker::PhantomData;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use serde_json::{Map, Value};
use tabby_plugin::app::{Platform, Theme};
use tabby_plugin::events::{ConfigEvent, RequestEvent, ServerEvent, SessionEvent, SshEvent, TerminalEvent};
use tabby_plugin::files::{DirEntry, FileOutput, FileStat, Location};
use tabby_plugin::host::Host;
use tabby_plugin::http_server::{EndpointStatus, HttpRequestHead};
use tabby_plugin::i18n::Arg;
use tabby_plugin::log::Level;
use tabby_plugin::net::HttpRequest;
use tabby_plugin::panel::PanelEvent;
use tabby_plugin::process::ProcessSpec;
use tabby_plugin::profiles::ProfileChange;
use tabby_plugin::serial::{PortInfo, SerialOptions};
use tabby_plugin::session_types::OpenRequest;
use tabby_plugin::sessions::{JobInfo, OpenOptions, OpenState, Place, SessionInfo};
use tabby_plugin::ssh::Forward;
use tabby_plugin::streams::{StreamChannel, StreamEnd};
use tabby_plugin::strings::{FileKind, OpenReason, Os, PlaceKind, SessionKind, ShellState};
use tabby_plugin::terminal::{CommandRecord, Direction, JobChunk, JobFinished, Lines, TermSize};
use tabby_plugin::ui::{Args, CommandCall, CommandContext, OpenedFile};
use tabby_plugin::view::View;
use tabby_plugin::{Error, ErrorCode, PanelInstance, Plugin, RequestId, Result, SessionId, StreamId, dispatch};
use tabby_plugin_manifest::message::{self, Message};
use tabby_plugin_manifest::{LOCALES_DIR, MANIFEST_FILE, PanelPlace, catalog, po};

pub use tabby_plugin;
pub use tabby_plugin_manifest::Manifest;

/// The host's limits (`plugin-api.md` 12.4): notifications a second, panel instances, the size
/// of a secret and of a file `ui::open_file` reads, and the secrets of a plugin.
pub const MAX_NOTIFICATIONS: u32 = 5;
pub const MAX_PANELS: usize = 16;
pub const MAX_SECRET: usize = 64 << 10;
pub const MAX_OPENED_FILE: usize = 8 << 20;
pub const MAX_SECRETS: usize = 256;
/// Output the host keeps of a job, finished jobs a plugin keeps, and background sessions a plugin
/// may have (`plugin-api.md` 4.3, 5.5).
pub const MAX_JOB_OUTPUT: usize = 1 << 20;
pub const MAX_FINISHED_JOBS: usize = 16;
pub const MAX_BACKGROUND_SESSIONS: usize = 16;
/// Streams a plugin may have open at once (`plugin-api.md` 12.4).
pub const MAX_STREAMS: usize = 16;

/// A job of `terminal::run`: its session and command, the output kept (from offset `start`),
/// whether it still runs.
#[derive(Debug, Clone, Default)]
struct JobRecord {
    session: SessionId,
    command: String,
    kept: String,
    start: u64,
    running: bool,
}

/// A secret key is `[a-z0-9._-]`, at most 64.
fn secret_key(key: &str) -> Result<()> {
    let valid = !key.is_empty() && key.len() <= 64 && key.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-'));
    if valid { Ok(()) } else { Err(Error::new(ErrorCode::Invalid, format!("invalid secret key `{key}`"))) }
}

/// A notification the plugin showed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notification {
    pub title: String,
    pub body: String,
    pub on_click: Option<CommandCall>,
}

/// A process, SSH command, TCP connection or serial port the plugin opened.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StreamRecord {
    /// `process`, `ssh`, `net` or `serial`.
    pub kind: &'static str,
    /// The program, `host:port` or port.
    pub target: String,
    pub spec: Option<ProcessSpec>,
    /// What the plugin wrote to it.
    pub written: Vec<u8>,
    pub input_closed: bool,
    pub closed: bool,
    pub size: Option<(u32, u32)>,
    /// The session it was piped to.
    pub piped_to: Option<SessionId>,
    /// Its end was delivered ([`Harness::stream_end`]).
    pub ended: bool,
    /// Writes fail with `full` ([`TestHost::set_stream_full`]).
    pub full: bool,
}

impl StreamRecord {
    /// Still counted among the plugin's [`MAX_STREAMS`].
    fn is_open(&self) -> bool {
        !self.closed && !self.ended && self.piped_to.is_none()
    }
}

/// A response the plugin gave to a request of one of its HTTP endpoints.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Response {
    pub status: Option<u16>,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub finished: bool,
}

impl Response {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body).expect("the response body is JSON")
    }
}

/// What the output of a plugin's session (`session-out`) shows.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SessionOutput {
    pub data: Vec<u8>,
    pub title: Option<String>,
    /// `Some` once ended: the message.
    pub ended: Option<Option<String>>,
    pub restore: Option<String>,
}

impl SessionOutput {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.data).into_owned()
    }
}

#[derive(Debug, Clone, Copy)]
struct Timer {
    due: u64,
    every: Option<u32>,
}

#[derive(Default)]
struct State {
    calls: Vec<String>,
    failures: Vec<(String, Error)>,
    queue: VecDeque<RequestEvent>,
    next_id: u32,
    now: u64,
    timers: BTreeMap<RequestId, Timer>,

    version: String,
    platform: Option<Platform>,
    language: String,
    utc_offset: i32,
    focused: bool,
    theme: Option<Theme>,
    keep_alive: bool,

    settings: Map<String, Value>,
    secrets: BTreeMap<String, String>,

    notifications: Vec<Notification>,
    /// When the current second of notifications began and how many were shown in it.
    notified: (u64, u32),
    /// Whether the plugin handles a user action (a command, a panel event).
    user_action: bool,
    status_texts: BTreeMap<String, String>,
    toolbar_buttons: BTreeMap<String, (Option<String>, bool)>,
    clipboard: String,
    file_to_open: Option<OpenedFile>,
    saved_files: Vec<(String, Vec<u8>, bool)>,
    opened_urls: Vec<String>,

    panels_opened: Vec<(String, String)>,
    /// The open panel instances and their panels.
    open_panels: BTreeMap<PanelInstance, String>,
    panels_closed: Vec<PanelInstance>,
    panels_invalidated: Vec<PanelInstance>,
    panel_titles: BTreeMap<PanelInstance, String>,

    next_session: SessionId,
    sessions: BTreeMap<SessionId, SessionInfo>,
    screens: HashMap<SessionId, Vec<String>>,
    selections: HashMap<SessionId, String>,
    command_records: HashMap<SessionId, Vec<CommandRecord>>,
    observed: BTreeSet<SessionId>,
    integrated: BTreeSet<SessionId>,
    written: Vec<(SessionId, Vec<u8>)>,
    emitted: Vec<(SessionId, Direction, Vec<u8>)>,
    jobs: BTreeMap<RequestId, JobRecord>,
    /// The finished jobs, oldest first.
    finished_jobs: VecDeque<RequestId>,
    jobs_cancelled: Vec<RequestId>,
    bracketed_paste: BTreeSet<SessionId>,
    opened: Vec<(RequestId, OpenOptions)>,
    picked_profile: Option<String>,
    attention: BTreeMap<SessionId, bool>,
    color_schemes: BTreeMap<SessionId, Option<String>>,

    profiles: Vec<Value>,
    profile_groups: Vec<Value>,
    provider_changes: u32,
    /// Secret fields written with `profiles::apply`: profile id, field, value.
    profile_secrets: Vec<(String, String, String)>,

    session_output: BTreeMap<SessionId, SessionOutput>,
    session_pending: BTreeMap<SessionId, usize>,

    streams: BTreeMap<StreamId, StreamRecord>,
    forwards: BTreeMap<SessionId, Vec<Forward>>,
    serial_ports: Vec<PortInfo>,
    files: BTreeMap<(String, String), Vec<u8>>,
    folders: BTreeSet<(String, String)>,
    fetches: BTreeMap<RequestId, HttpRequest>,
    cancelled: Vec<RequestId>,
    responses: BTreeMap<RequestId, Response>,
    http_full: BTreeSet<RequestId>,
    http_disconnected: BTreeSet<RequestId>,
    endpoints: BTreeMap<String, EndpointStatus>,

    logs: Vec<(Level, String)>,
    subscriptions: BTreeSet<String>,
    translations: HashMap<String, Vec<po::Entry>>,
}

/// The mock host: the plugin's view of the application, in memory. Set it up with the `set_*`
/// and `add_*` methods; look at what the plugin did with the others.
pub struct TestHost {
    manifest: Option<Manifest>,
    dir: Option<PathBuf>,
    state: RefCell<State>,
}

fn location_key(at: &Location) -> String {
    match at {
        Location::Local => "local".into(),
        Location::Sftp(session) => format!("sftp:{session}"),
    }
}

fn parent(path: &str) -> String {
    match path.trim_end_matches('/').rsplit_once('/') {
        Some(("", _)) => "/".into(),
        Some((parent, _)) => parent.into(),
        None => String::new(),
    }
}

impl TestHost {
    /// A host for the plugin of `manifest` (whose folder, with the translations, is `dir`): it
    /// refuses calls the capabilities do not allow and starts the settings at their defaults.
    pub fn new(manifest: Option<Manifest>, dir: Option<&Path>) -> Self {
        let mut state = State {
            version: "1.0.0".into(),
            language: "en-US".into(),
            focused: true,
            next_id: 1,
            next_session: 1,
            ..State::default()
        };
        if let Some(manifest) = &manifest {
            for s in &manifest.contributes.settings {
                if let (Some(default), true) = (&s.default, s.kind.in_settings()) {
                    state.settings.insert(s.key.clone(), serde_json::to_value(default).expect("TOML values are JSON"));
                }
            }
            // Declared endpoints start not listening, as on the real host until the user enables
            // one; `set_endpoint_status` makes one listen.
            for endpoint in &manifest.contributes.http_endpoints {
                let status = EndpointStatus {
                    listening: false,
                    addresses: Vec::new(),
                    port: endpoint.default_port,
                    error: None,
                };
                state.endpoints.insert(endpoint.id.clone(), status);
            }
        }
        state.translations.insert("en-US".into(), read_translations(dir, "en-US"));
        TestHost { manifest, dir: dir.map(Path::to_path_buf), state: RefCell::new(state) }
    }

    pub fn manifest(&self) -> Option<&Manifest> {
        self.manifest.as_ref()
    }

    fn state(&self) -> std::cell::RefMut<'_, State> {
        self.state.borrow_mut()
    }

    fn view(&self) -> Ref<'_, State> {
        self.state.borrow()
    }

    fn new_id(&self) -> RequestId {
        let mut s = self.state();
        let id = s.next_id;
        s.next_id += 1;
        id
    }

    fn queue(&self, event: RequestEvent) {
        self.state().queue.push_back(event);
    }

    /// Records the call of `function` (`interface.function`) and fails it when a failure was
    /// injected or the manifest's capabilities do not allow it.
    fn call(&self, function: &str) -> Result<()> {
        let mut s = self.state();
        s.calls.push(function.to_string());
        if let Some(ix) = s.failures.iter().position(|(f, _)| f == function) {
            return Err(s.failures.remove(ix).1);
        }
        if let Some(manifest) = &self.manifest {
            let allowed = catalog::function_capabilities(function);
            if !allowed.is_empty() && !allowed.iter().any(|c| manifest.has_capability(c)) {
                return Err(Error::new(ErrorCode::Denied, format!("{function} needs capability {}", allowed.join(" or "))));
            }
        }
        Ok(())
    }

    /// [`call`](Self::call) for a request: a new id when allowed.
    fn request(&self, function: &str) -> Result<RequestId> {
        self.call(function)?;
        Ok(self.new_id())
    }

    /// The `place` of panel `id` in the manifest: none when the manifest has no such panel.
    fn panel_place(&self, id: &str) -> Option<PanelPlace> {
        self.manifest.as_ref()?.contributes.panels.iter().find(|p| p.id == id).map(|p| p.place)
    }

    /// The panel of an open instance, `not-found` for another.
    fn open_panel(&self, instance: PanelInstance) -> Result<String> {
        self.view().open_panels.get(&instance).cloned().ok_or_else(|| Error::new(ErrorCode::NotFound, format!("no panel instance {instance}")))
    }

    // Set up.

    /// Makes the next call of `function` (`ui.clipboard-read`, `net.fetch` …) fail with `error`.
    pub fn fail_next(&self, function: &str, error: Error) {
        self.state().failures.push((function.to_string(), error));
    }

    /// Adds a session (its `id` replaced with a new one when 0); returns its id.
    pub fn add_session(&self, mut info: SessionInfo) -> SessionId {
        let mut s = self.state();
        if info.id == 0 {
            info.id = s.next_session;
        }
        s.next_session = s.next_session.max(info.id + 1);
        let id = info.id;
        s.sessions.insert(id, info);
        id
    }

    pub fn remove_session(&self, id: SessionId) {
        self.state().sessions.remove(&id);
    }

    pub fn session(&self, id: SessionId) -> Option<SessionInfo> {
        self.view().sessions.get(&id).cloned()
    }

    /// The text lines of a session's terminal (`terminal.read`).
    pub fn set_screen(&self, session: SessionId, lines: &[&str]) {
        self.state().screens.insert(session, lines.iter().map(|l| l.to_string()).collect());
    }

    pub fn set_selection(&self, session: SessionId, text: &str) {
        self.state().selections.insert(session, text.to_string());
    }

    pub fn add_command_record(&self, session: SessionId, record: CommandRecord) {
        self.state().command_records.entry(session).or_default().push(record);
    }

    pub fn set_clipboard(&self, text: &str) {
        self.state().clipboard = text.to_string();
    }

    pub fn clipboard(&self) -> String {
        self.view().clipboard.clone()
    }

    /// The file the next `ui::open_file` gets; none: the user cancels.
    pub fn set_file_to_open(&self, file: Option<OpenedFile>) {
        self.state().file_to_open = file;
    }

    /// The profile the next `sessions::pick_profile` gets.
    pub fn set_picked_profile(&self, profile: Option<&str>) {
        self.state().picked_profile = profile.map(str::to_string);
    }

    pub fn set_setting(&self, key: &str, value: Value) {
        self.state().settings.insert(key.to_string(), value);
    }

    pub fn settings(&self) -> Map<String, Value> {
        self.view().settings.clone()
    }

    pub fn set_secret(&self, key: &str, value: &str) {
        self.state().secrets.insert(key.to_string(), value.to_string());
    }

    pub fn secret(&self, key: &str) -> Option<String> {
        self.view().secrets.get(key).cloned()
    }

    /// The interface language; `t!` texts come from `locales/<language>.po` of the plugin folder.
    pub fn set_language(&self, language: &str) {
        let mut state = self.state();
        state.translations.entry(language.into()).or_insert_with(|| read_translations(self.dir.as_deref(), language));
        state.language = language.into();
    }

    pub fn set_version(&self, version: &str) {
        self.state().version = version.to_string();
    }

    pub fn set_platform(&self, platform: Platform) {
        self.state().platform = Some(platform);
    }

    pub fn set_theme(&self, theme: Theme) {
        self.state().theme = Some(theme);
    }

    pub fn set_focused(&self, focused: bool) {
        self.state().focused = focused;
    }

    /// Profiles of `profiles::list` (JSON objects with `id`, `name`, `type` …).
    pub fn add_profile(&self, profile: Value) {
        self.state().profiles.push(profile);
    }

    pub fn profiles(&self) -> Vec<Value> {
        self.view().profiles.clone()
    }

    /// Groups of `profiles::list` (JSON objects with `id`, `name`, `parent`).
    pub fn add_profile_group(&self, group: Value) {
        self.state().profile_groups.push(group);
    }

    pub fn profile_groups(&self) -> Vec<Value> {
        self.view().profile_groups.clone()
    }

    /// The secret fields `profiles::apply` wrote (profile id, field, value), which reading the
    /// profiles leaves out.
    pub fn profile_secrets(&self) -> Vec<(String, String, String)> {
        self.view().profile_secrets.clone()
    }

    pub fn add_serial_port(&self, port: PortInfo) {
        self.state().serial_ports.push(port);
    }

    pub fn add_forward(&self, session: SessionId, forward: Forward) {
        self.state().forwards.entry(session).or_default().push(forward);
    }

    pub fn forwards(&self, session: SessionId) -> Vec<Forward> {
        self.view().forwards.get(&session).cloned().unwrap_or_default()
    }

    /// A file of `files` at `path`.
    pub fn add_file(&self, at: Location, path: &str, data: impl Into<Vec<u8>>) {
        self.state().files.insert((location_key(&at), path.to_string()), data.into());
    }

    pub fn file(&self, at: Location, path: &str) -> Option<Vec<u8>> {
        self.view().files.get(&(location_key(&at), path.to_string())).cloned()
    }

    pub fn set_endpoint_status(&self, endpoint: &str, status: EndpointStatus) {
        self.state().endpoints.insert(endpoint.to_string(), status);
    }

    // Look at.

    /// The host functions called, in order, as `interface.function`.
    pub fn calls(&self) -> Vec<String> {
        self.view().calls.clone()
    }

    pub fn notifications(&self) -> Vec<Notification> {
        self.view().notifications.clone()
    }

    pub fn status_text(&self, id: &str) -> Option<String> {
        self.view().status_texts.get(id).cloned()
    }

    /// Title and enabled state set for a toolbar button.
    pub fn toolbar_button(&self, command: &str) -> Option<(Option<String>, bool)> {
        self.view().toolbar_buttons.get(command).cloned()
    }

    pub fn saved_files(&self) -> Vec<(String, Vec<u8>, bool)> {
        self.view().saved_files.clone()
    }

    pub fn opened_urls(&self) -> Vec<String> {
        self.view().opened_urls.clone()
    }

    /// Panels the plugin opened: id and argument.
    pub fn panels_opened(&self) -> Vec<(String, String)> {
        self.view().panels_opened.clone()
    }

    pub fn panels_closed(&self) -> Vec<PanelInstance> {
        self.view().panels_closed.clone()
    }

    /// The panels whose redraw the plugin asked for, in order.
    pub fn panels_invalidated(&self) -> Vec<PanelInstance> {
        self.view().panels_invalidated.clone()
    }

    pub fn panel_title(&self, instance: PanelInstance) -> Option<String> {
        self.view().panel_titles.get(&instance).cloned()
    }

    /// The bytes written to a session (`terminal.write`) as text.
    pub fn typed(&self, session: SessionId) -> String {
        let s = self.view();
        let bytes: Vec<u8> = s.written.iter().filter(|(id, _)| *id == session).flat_map(|(_, data)| data.iter().copied()).collect();
        String::from_utf8_lossy(&bytes).into_owned()
    }

    /// What the plugin injected with `terminal.emit`.
    pub fn emitted(&self) -> Vec<(SessionId, Direction, Vec<u8>)> {
        self.view().emitted.clone()
    }

    pub fn is_observed(&self, session: SessionId) -> bool {
        self.view().observed.contains(&session)
    }

    pub fn is_integrated(&self, session: SessionId) -> bool {
        self.view().integrated.contains(&session)
    }

    /// The running jobs started with `terminal::run`: id, session, command.
    pub fn jobs(&self) -> Vec<(RequestId, SessionId, String)> {
        self.view().jobs.iter().filter(|(_, job)| job.running).map(|(id, job)| (*id, job.session, job.command.clone())).collect()
    }

    /// Sets a session's shell state (`terminal::run` needs `ready`).
    pub fn set_shell(&self, session: SessionId, shell: ShellState) {
        if let Some(info) = self.state().sessions.get_mut(&session) {
            info.shell = shell;
        }
    }

    /// Whether the terminal of `session` has bracketed paste on: `terminal::run` takes a command
    /// of several lines only then.
    pub fn set_bracketed_paste(&self, session: SessionId, on: bool) {
        let mut s = self.state();
        if on {
            s.bracketed_paste.insert(session);
        } else {
            s.bracketed_paste.remove(&session);
        }
    }

    pub fn jobs_cancelled(&self) -> Vec<RequestId> {
        self.view().jobs_cancelled.clone()
    }

    /// The `sessions.open` requests: id and options.
    pub fn opened_sessions(&self) -> Vec<(RequestId, OpenOptions)> {
        self.view().opened.clone()
    }

    pub fn attention(&self, session: SessionId) -> Option<bool> {
        self.view().attention.get(&session).copied()
    }

    pub fn color_scheme(&self, session: SessionId) -> Option<Option<String>> {
        self.view().color_schemes.get(&session).cloned()
    }

    /// How many times the plugin said its provided profiles changed.
    pub fn provider_changes(&self) -> u32 {
        self.view().provider_changes
    }

    /// The output of one of the plugin's sessions.
    pub fn session_output(&self, session: SessionId) -> SessionOutput {
        self.view().session_output.get(&session).cloned().unwrap_or_default()
    }

    pub fn streams(&self) -> BTreeMap<StreamId, StreamRecord> {
        self.view().streams.clone()
    }

    pub fn stream(&self, id: StreamId) -> Option<StreamRecord> {
        self.view().streams.get(&id).cloned()
    }

    /// Writes to `stream` fail with `full` while set; [`Harness::stream_writable`] tells the
    /// plugin there is room again.
    pub fn set_stream_full(&self, stream: StreamId, full: bool) {
        if let Some(record) = self.state().streams.get_mut(&stream) {
            record.full = full;
        }
    }

    /// The HTTP requests of `net::fetch` not yet answered by [`Harness::fetch_reply`] and the like.
    pub fn fetches(&self) -> Vec<(RequestId, HttpRequest)> {
        self.view().fetches.iter().map(|(id, r)| (*id, r.clone())).collect()
    }

    /// Requests the plugin cancelled (`net.cancel`, `files.cancel`).
    pub fn cancelled(&self) -> Vec<RequestId> {
        self.view().cancelled.clone()
    }

    /// The plugin's response to an HTTP endpoint request.
    pub fn response(&self, request: RequestId) -> Option<Response> {
        self.view().responses.get(&request).cloned()
    }

    /// Writes to HTTP response `request` fail with `full` while set; [`Harness::http_writable`]
    /// tells the plugin there is room again.
    pub fn set_http_response_full(&self, request: RequestId, full: bool) {
        let mut s = self.state();
        if full {
            s.http_full.insert(request);
        } else {
            s.http_full.remove(&request);
        }
    }

    pub fn logs(&self) -> Vec<(Level, String)> {
        self.view().logs.clone()
    }

    pub fn subscriptions(&self) -> BTreeSet<String> {
        self.view().subscriptions.clone()
    }

    pub fn keep_alive(&self) -> bool {
        self.view().keep_alive
    }

    /// The virtual time in milliseconds.
    pub fn now(&self) -> u64 {
        self.view().now
    }

    fn translation(&self, msgid: &str, context: Option<&str>) -> Option<String> {
        let state = self.view();
        let lookup = |code: &str| {
            state.translations.get(code)?.iter()
                .find(|e| e.id == msgid && e.ctxt.as_deref() == context && !e.text.is_empty())
                .map(|e| e.text.clone())
        };
        lookup(&state.language).or_else(|| lookup("en-US"))
    }
}

fn read_translations(dir: Option<&Path>, code: &str) -> Vec<po::Entry> {
    dir.and_then(|dir| std::fs::read_to_string(dir.join(LOCALES_DIR).join(format!("{code}.po"))).ok())
        .map(|text| po::entries(&text)).unwrap_or_default()
}

impl Host for TestHost {
    fn app_version(&self) -> String {
        let _ = self.call("app.version");
        self.view().version.clone()
    }
    fn app_platform(&self) -> Platform {
        let _ = self.call("app.platform");
        self.view().platform.clone().unwrap_or(Platform { os: Os::Linux, arch: "x86_64".into(), home: "/home/user".into() })
    }
    fn app_language(&self) -> String {
        let _ = self.call("app.language");
        self.view().language.clone()
    }
    fn app_utc_offset(&self) -> i32 {
        let _ = self.call("app.utc-offset");
        self.view().utc_offset
    }
    fn app_focused(&self) -> bool {
        let _ = self.call("app.focused");
        self.view().focused
    }
    fn app_theme(&self) -> Theme {
        let _ = self.call("app.theme");
        self.view().theme.clone().unwrap_or(Theme { dark: true, accent: "#3b82f6".into() })
    }
    fn app_keep_alive(&self, on: bool) -> Result<()> {
        self.call("app.keep-alive")?;
        self.state().keep_alive = on;
        Ok(())
    }

    fn config_get_settings(&self) -> String {
        let _ = self.call("config.get-settings");
        Value::Object(self.view().settings.clone()).to_string()
    }
    fn config_set_settings(&self, json: &str) -> Result<()> {
        self.call("config.set-settings")?;
        match serde_json::from_str(json) {
            Ok(Value::Object(map)) => {
                self.state().settings = map;
                Ok(())
            }
            _ => Err(Error::new(ErrorCode::Invalid, "settings must be a JSON object")),
        }
    }
    fn config_secret_get(&self, key: &str) -> Result<RequestId> {
        secret_key(key)?;
        let id = self.request("config.secret-get")?;
        let value = self.view().secrets.get(key).cloned();
        self.queue(RequestEvent::Secret { request: id, result: Ok(value) });
        Ok(id)
    }
    /// Values over [`MAX_SECRET`] fail; a new key beyond [`MAX_SECRETS`] is answered with `limit`.
    fn config_secret_set(&self, key: &str, value: Option<&str>) -> Result<RequestId> {
        secret_key(key)?;
        if value.is_some_and(|v| v.len() > MAX_SECRET) {
            return Err(Error::new(ErrorCode::Limit, "a secret holds at most 64 KiB"));
        }
        let id = self.request("config.secret-set")?;
        let result = {
            let mut s = self.state();
            match value {
                Some(_) if !s.secrets.contains_key(key) && s.secrets.len() >= MAX_SECRETS => {
                    Err(Error::new(ErrorCode::Limit, format!("a plugin keeps at most {MAX_SECRETS} secrets")))
                }
                Some(value) => {
                    s.secrets.insert(key.to_string(), value.to_string());
                    Ok(None)
                }
                None => {
                    s.secrets.remove(key);
                    Ok(None)
                }
            }
        };
        self.queue(RequestEvent::Secret { request: id, result });
        Ok(id)
    }

    /// At most [`MAX_NOTIFICATIONS`] a second of virtual time; the others are dropped.
    fn ui_notify(&self, title: &str, body: &str, on_click: Option<&CommandCall>) -> Result<()> {
        self.call("ui.notify")?;
        if let Some(call) = on_click {
            if let Some(manifest) = &self.manifest
                && !manifest.contributes.commands.iter().any(|c| c.id == call.command)
            {
                return Err(Error::new(ErrorCode::NotFound, format!("no command `{}`", call.command)));
            }
            if !call.args.is_empty() && serde_json::from_str::<Value>(&call.args.0).is_err() {
                return Err(Error::new(ErrorCode::Invalid, "the command's args must be JSON"));
            }
        }
        let mut s = self.state();
        if s.now >= s.notified.0 + 1000 {
            s.notified = (s.now, 0);
        }
        s.notified.1 += 1;
        if s.notified.1 <= MAX_NOTIFICATIONS {
            s.notifications.push(Notification { title: title.into(), body: body.into(), on_click: on_click.cloned() });
        }
        Ok(())
    }
    fn ui_set_status_text(&self, id: &str, text: &str) -> Result<()> {
        self.call("ui.set-status-text")?;
        if let Some(manifest) = &self.manifest
            && !manifest.contributes.status_bar.iter().any(|item| item.id == id)
        {
            return Err(Error::new(ErrorCode::NotFound, format!("no status bar item `{id}`")));
        }
        self.state().status_texts.insert(id.into(), text.into());
        Ok(())
    }
    fn ui_set_toolbar_button(&self, command: &str, title: Option<&str>, enabled: bool) -> Result<()> {
        self.call("ui.set-toolbar-button")?;
        if let Some(manifest) = &self.manifest
            && !manifest.contributes.toolbar_buttons.iter().any(|b| b.command == command)
        {
            return Err(Error::new(ErrorCode::NotFound, format!("no toolbar button runs `{command}`")));
        }
        self.state().toolbar_buttons.insert(command.into(), (title.map(str::to_string), enabled));
        Ok(())
    }
    fn ui_clipboard_read(&self) -> Result<RequestId> {
        let id = self.request("ui.clipboard-read")?;
        let text = self.view().clipboard.clone();
        self.queue(RequestEvent::Clipboard { request: id, result: Ok(text) });
        Ok(id)
    }
    fn ui_clipboard_write(&self, text: &str) -> Result<()> {
        self.call("ui.clipboard-write")?;
        self.state().clipboard = text.into();
        Ok(())
    }
    fn ui_open_file(&self) -> Result<RequestId> {
        let id = self.request("ui.open-file")?;
        let file = self.state().file_to_open.take();
        let result = match file {
            None => Err(Error::new(ErrorCode::Cancelled, "cancelled")),
            Some(file) if file.data.len() > MAX_OPENED_FILE => Err(Error::new(ErrorCode::Limit, "the file is larger than 8 MiB")),
            Some(file) => Ok(file),
        };
        self.queue(RequestEvent::FileOpened { request: id, result });
        Ok(id)
    }
    fn ui_save_file(&self, name: &str, data: &[u8], append: bool) -> Result<RequestId> {
        if name.is_empty() || name.contains(['/', '\\', '\0']) || name == "." || name == ".." {
            return Err(Error::new(ErrorCode::Invalid, format!("not a file name: {name}")));
        }
        let id = self.request("ui.save-file")?;
        self.state().saved_files.push((name.into(), data.to_vec(), append));
        self.queue(RequestEvent::FileSaved { request: id, result: Ok(name.into()) });
        Ok(id)
    }
    /// Only while the plugin handles a user action.
    fn ui_open_url(&self, url: &str) -> Result<()> {
        self.call("ui.open-url")?;
        let host = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://")).map(|rest| rest.split(['/', '?', '#']).next().unwrap_or(""));
        if host.is_none_or(str::is_empty) {
            return Err(Error::new(ErrorCode::Invalid, format!("not an http or https URL: {url}")));
        }
        if !self.view().user_action {
            return Err(Error::new(ErrorCode::Denied, "links open only while handling a user action"));
        }
        self.state().opened_urls.push(url.into());
        Ok(())
    }

    /// At most [`MAX_PANELS`] instances; a sidebar or settings panel open already is shown again.
    /// The harness does not call the panel's `open`: [`Harness::panel_open`] does.
    fn panel_open(&self, id: &str, arg: &str) -> Result<PanelInstance> {
        self.call("panel.open")?;
        let place = match (&self.manifest, self.panel_place(id)) {
            (Some(_), None) => return Err(Error::new(ErrorCode::NotFound, format!("no panel `{id}`"))),
            (_, place) => place.unwrap_or(PanelPlace::Tab),
        };
        let arg = if place == PanelPlace::Tab { arg } else { "" };
        if place != PanelPlace::Tab
            && let Some((&instance, _)) = self.view().open_panels.iter().find(|(_, panel)| *panel == id)
        {
            return Ok(instance);
        }
        if self.view().open_panels.len() >= MAX_PANELS {
            return Err(Error::new(ErrorCode::Limit, format!("at most {MAX_PANELS} panels")));
        }
        let instance = self.new_id();
        let mut s = self.state();
        s.panels_opened.push((id.into(), arg.into()));
        s.open_panels.insert(instance, id.into());
        Ok(instance)
    }
    fn panel_close(&self, instance: PanelInstance) {
        let _ = self.call("panel.close");
        let mut s = self.state();
        if s.open_panels.remove(&instance).is_some() {
            s.panels_closed.push(instance);
        }
    }
    fn panel_invalidate(&self, instance: PanelInstance) -> Result<()> {
        self.call("panel.invalidate")?;
        self.open_panel(instance)?;
        self.state().panels_invalidated.push(instance);
        Ok(())
    }
    fn panel_set_title(&self, instance: PanelInstance, title: &str) -> Result<()> {
        self.call("panel.set-title")?;
        let panel = self.open_panel(instance)?;
        if self.panel_place(&panel).is_some_and(|place| place != PanelPlace::Tab) {
            return Err(Error::new(ErrorCode::Invalid, "only tab panels have a title"));
        }
        self.state().panel_titles.insert(instance, title.into());
        Ok(())
    }

    fn sessions_list(&self) -> Vec<SessionInfo> {
        let _ = self.call("sessions.list");
        self.view().sessions.values().cloned().collect()
    }
    fn sessions_get(&self, id: SessionId) -> Result<SessionInfo> {
        self.call("sessions.get")?;
        self.session(id).ok_or_else(|| Error::new(ErrorCode::NotFound, format!("no session {id}")))
    }
    /// Opens a new session; one in the background is owned by the plugin, at most
    /// [`MAX_BACKGROUND_SESSIONS`] (then `limit`).
    fn sessions_open(&self, options: &OpenOptions) -> Result<RequestId> {
        let id = self.request("sessions.open")?;
        let background = options.place.as_ref().is_some_and(|place| place.kind == PlaceKind::Background);
        let owner = self.manifest.as_ref().map(|m| m.id.clone()).unwrap_or_default();
        let owned = self.view().sessions.values().filter(|s| s.background_owner.as_deref() == Some(owner.as_str())).count();
        let state = if background && owned >= MAX_BACKGROUND_SESSIONS {
            OpenState::Failed(Error::new(ErrorCode::Limit, format!("a plugin has at most {MAX_BACKGROUND_SESSIONS} background sessions")))
        } else {
            let mut info = SessionInfo::new(0, "Opened");
            if background {
                info.background_owner = Some(owner);
                info.window = None;
                info.tab = None;
                info.visible = false;
            }
            OpenState::Opened(self.add_session(info))
        };
        self.state().opened.push((id, options.clone()));
        self.queue(RequestEvent::OpenResult { request: id, state });
        Ok(id)
    }
    fn sessions_focus(&self, id: SessionId) -> Result<()> {
        self.call("sessions.focus")?;
        self.sessions_get(id).map(|_| ())
    }
    fn sessions_show(&self, id: SessionId) -> Result<()> {
        self.call("sessions.show")?;
        self.sessions_get(id).map(|_| ())
    }
    /// A background session moved into a tab becomes an ordinary one; only background sessions
    /// stay in the background.
    fn sessions_move_to(&self, id: SessionId, place: &Place) -> Result<()> {
        self.call("sessions.move-to")?;
        let mut s = self.state();
        let info = s.sessions.get_mut(&id).ok_or_else(|| Error::new(ErrorCode::NotFound, format!("no session {id}")))?;
        if place.kind == PlaceKind::Background {
            return Err(Error::new(ErrorCode::Invalid, "only sessions opened in the background are background sessions"));
        }
        if info.background_owner.take().is_some() {
            info.window = Some(1);
            info.tab = Some(id);
            info.visible = true;
        }
        Ok(())
    }
    fn sessions_rename(&self, id: SessionId, title: &str) -> Result<()> {
        self.call("sessions.rename")?;
        let mut s = self.state();
        let session = s.sessions.get_mut(&id).ok_or_else(|| Error::new(ErrorCode::NotFound, format!("no session {id}")))?;
        session.title = title.into();
        Ok(())
    }
    fn sessions_reconnect(&self, id: SessionId) -> Result<()> {
        self.call("sessions.reconnect")?;
        self.sessions_get(id).map(|_| ())
    }
    fn sessions_close(&self, id: SessionId) -> Result<()> {
        self.call("sessions.close")?;
        self.state().sessions.remove(&id).map(|_| ()).ok_or_else(|| Error::new(ErrorCode::NotFound, format!("no session {id}")))
    }
    fn sessions_reopen_closed(&self) -> Result<RequestId> {
        let id = self.request("sessions.reopen-closed")?;
        self.queue(RequestEvent::OpenResult { request: id, state: OpenState::Failed(Error::new(ErrorCode::NotFound, "no closed tab")) });
        Ok(id)
    }
    fn sessions_pick_profile(&self) -> Result<RequestId> {
        let id = self.request("sessions.pick-profile")?;
        let profile = self.state().picked_profile.take();
        self.queue(RequestEvent::ProfilePicked { request: id, profile });
        Ok(id)
    }
    fn sessions_set_attention(&self, id: SessionId, on: bool) -> Result<()> {
        self.call("sessions.set-attention")?;
        self.state().attention.insert(id, on);
        Ok(())
    }
    fn sessions_set_color_scheme(&self, id: SessionId, scheme: Option<&str>) -> Result<()> {
        self.call("sessions.set-color-scheme")?;
        self.state().color_schemes.insert(id, scheme.map(str::to_string));
        Ok(())
    }

    /// The lines of [`TestHost::set_screen`], numbered from 0; `last` is the number of the last
    /// line read.
    fn terminal_read(&self, id: SessionId, first: Option<u64>, count: u32) -> Result<Lines> {
        self.call("terminal.read")?;
        let s = self.view();
        let lines = s.screens.get(&id).cloned().unwrap_or_default();
        let total = lines.len() as u64;
        let start = first.unwrap_or_else(|| total.saturating_sub(count as u64)).min(total);
        let end = (start + count as u64).min(total);
        Ok(Lines { first: start, last: end.saturating_sub(1).max(start), oldest: 0, text: lines[start as usize..end as usize].to_vec() })
    }
    fn terminal_selection(&self, id: SessionId) -> Result<Option<String>> {
        self.call("terminal.selection")?;
        Ok(self.view().selections.get(&id).cloned())
    }
    fn terminal_size(&self, id: SessionId) -> Result<TermSize> {
        self.call("terminal.size")?;
        let info = self.sessions_get(id)?;
        Ok(TermSize { columns: info.columns, rows: info.rows, scrollback: 1000, alternate_screen: false, cursor_line: 0, cursor_column: 0 })
    }
    fn terminal_observe(&self, id: SessionId, on: bool) -> Result<()> {
        self.call("terminal.observe")?;
        let mut s = self.state();
        if on {
            s.observed.insert(id);
        } else {
            s.observed.remove(&id);
        }
        Ok(())
    }
    fn terminal_write(&self, id: SessionId, data: &[u8]) -> Result<()> {
        self.call("terminal.write")?;
        self.state().written.push((id, data.to_vec()));
        Ok(())
    }
    /// The last `count` records of [`TestHost::add_command_record`], oldest first.
    fn terminal_commands(&self, id: SessionId, count: u32) -> Result<Vec<CommandRecord>> {
        self.call("terminal.commands")?;
        self.sessions_get(id)?;
        let records = self.view().command_records.get(&id).cloned().unwrap_or_default();
        let skip = records.len().saturating_sub(count as usize);
        Ok(records.into_iter().skip(skip).collect())
    }
    /// Not on the alternate screen (`full-screen`); also while a command runs (the shell inside it).
    fn terminal_integrate(&self, id: SessionId) -> Result<()> {
        self.call("terminal.integrate")?;
        let info = self.sessions_get(id)?;
        if !info.connected {
            return Err(Error::new(ErrorCode::Closed, format!("session {id} is not connected")));
        }
        if info.shell == ShellState::FullScreen {
            return Err(Error::new(ErrorCode::FullScreen, "a full-screen program runs"));
        }
        self.state().integrated.insert(id);
        Ok(())
    }
    /// Checks the session as the host does: connected, no job, `ready`, one line without
    /// [`TestHost::set_bracketed_paste`]; then the session is `busy` with the job until
    /// [`Harness::job_finish`].
    fn terminal_run(&self, id: SessionId, command: &str) -> Result<RequestId> {
        self.call("terminal.run")?;
        let info = self.sessions_get(id)?;
        if !info.connected {
            return Err(Error::new(ErrorCode::Closed, format!("session {id} is not connected")));
        }
        if let Some(job) = &info.job {
            return Err(Error::new(ErrorCode::Busy, format!("a job of {} runs in the session", job.plugin)));
        }
        match info.shell {
            ShellState::Ready => {}
            ShellState::FullScreen => return Err(Error::new(ErrorCode::FullScreen, "a full-screen program runs")),
            ShellState::Unknown => return Err(Error::new(ErrorCode::NoShellIntegration, "the shell does not report its prompts")),
            _ => return Err(Error::new(ErrorCode::Busy, "the shell is not at an empty prompt")),
        }
        if command.contains(['\n', '\r']) && !self.view().bracketed_paste.contains(&id) {
            return Err(Error::new(ErrorCode::MultilineUnsupported, "the terminal takes one line without bracketed paste"));
        }
        let job = self.new_id();
        let plugin = self.manifest.as_ref().map(|m| m.id.clone()).unwrap_or_default();
        let mut s = self.state();
        let now = s.now;
        if let Some(info) = s.sessions.get_mut(&id) {
            info.shell = ShellState::Busy;
            info.job = Some(JobInfo { job, plugin, command: command.into(), started_ms: now });
        }
        s.jobs.insert(job, JobRecord { session: id, command: command.into(), running: true, ..JobRecord::default() });
        Ok(job)
    }
    /// The output [`Harness::job_output`] gave, the last [`MAX_JOB_OUTPUT`] bytes kept.
    fn terminal_job_read(&self, job: RequestId, offset: u64, max: u32) -> Result<JobChunk> {
        self.call("terminal.job-read")?;
        let s = self.view();
        let record = s.jobs.get(&job).ok_or_else(|| Error::new(ErrorCode::NotFound, format!("no job {job}")))?;
        let total = record.start + record.kept.len() as u64;
        let mut from = (offset.clamp(record.start, total) - record.start) as usize;
        while !record.kept.is_char_boundary(from) {
            from += 1;
        }
        let mut end = from.saturating_add(max as usize).min(record.kept.len());
        while !record.kept.is_char_boundary(end) {
            end -= 1;
        }
        if end == from && from < record.kept.len() {
            end += 1;
            while !record.kept.is_char_boundary(end) {
                end += 1;
            }
        }
        Ok(JobChunk { text: record.kept[from..end].to_string(), next: record.start + end as u64, dropped_before: record.start })
    }
    fn terminal_job_release(&self, job: RequestId) {
        let _ = self.call("terminal.job-release");
        let mut s = self.state();
        if s.jobs.get(&job).is_some_and(|j| !j.running) {
            s.jobs.remove(&job);
            s.finished_jobs.retain(|j| *j != job);
        }
    }
    /// Only a running job (else `not-found`).
    fn terminal_cancel(&self, job: RequestId) -> Result<()> {
        self.call("terminal.cancel")?;
        let mut s = self.state();
        if !s.jobs.get(&job).is_some_and(|j| j.running) {
            return Err(Error::new(ErrorCode::NotFound, format!("job {job} is not running")));
        }
        s.jobs_cancelled.push(job);
        Ok(())
    }
    fn terminal_emit(&self, id: SessionId, direction: Direction, data: &[u8]) -> Result<()> {
        self.call("terminal.emit")?;
        self.state().emitted.push((id, direction, data.to_vec()));
        Ok(())
    }

    fn profiles_list(&self) -> Result<String> {
        self.call("profiles.list")?;
        let s = self.view();
        Ok(serde_json::json!({ "profiles": s.profiles, "groups": s.profile_groups }).to_string())
    }
    fn profiles_get(&self, id: &str) -> Result<String> {
        self.call("profiles.get")?;
        let s = self.view();
        let found = s.profiles.iter().chain(&s.profile_groups).find(|p| p["id"] == id);
        found.map(Value::to_string).ok_or_else(|| Error::new(ErrorCode::NotFound, format!("no profile or group {id}")))
    }
    /// As the host: each upsert a JSON merge patch onto the profile or group of its `id` (`source`
    /// ignored), a new profile's `source` the plugin's id, secret fields (`password` of `ssh`
    /// profiles) kept apart; the whole batch checked first.
    fn profiles_apply(&self, changes: &[ProfileChange]) -> Result<Vec<String>> {
        self.call("profiles.apply")?;
        let plugin = self.manifest.as_ref().map(|m| m.id.clone()).unwrap_or_default();
        let (mut profiles, mut groups) = { let s = self.view(); (s.profiles.clone(), s.profile_groups.clone()) };
        let mut secrets = Vec::new();
        let mut ids = Vec::new();
        for (index, change) in changes.iter().enumerate() {
            let invalid = |message: &str| Error::new(ErrorCode::Invalid, format!("change {index}: {message}"));
            match change {
                ProfileChange::Upsert(json) => {
                    let Ok(Value::Object(mut patch)) = serde_json::from_str::<Value>(json) else { return Err(invalid("a profile change must be a JSON object")) };
                    patch.remove("source");
                    let id = match patch.remove("id") {
                        Some(Value::String(id)) if !id.is_empty() => Some(id),
                        None | Some(Value::String(_)) => None,
                        Some(_) => return Err(invalid("the id must be a string")),
                    };
                    let at = |list: &[Value]| id.as_ref().and_then(|id| list.iter().position(|p| p["id"] == id.as_str()));
                    let (is_profile, mut value) = match (at(&profiles), at(&groups)) {
                        (Some(ix), _) => (true, profiles.remove(ix)),
                        (None, Some(ix)) => (false, groups.remove(ix)),
                        (None, None) => {
                            let new_id = id.clone().unwrap_or_else(|| format!("profile-{}", profiles.len() + groups.len() + 1));
                            let mut value = serde_json::json!({ "id": new_id });
                            if patch.contains_key("type") { value["source"] = Value::String(plugin.clone()); }
                            (patch.contains_key("type"), value)
                        }
                    };
                    let id = value["id"].as_str().unwrap_or_default().to_string();
                    if (is_profile && value["type"] == "ssh") || patch.get("type").is_some_and(|t| t == "ssh") {
                        if let Some(options) = patch.get_mut("options").and_then(Value::as_object_mut)
                            && let Some(password) = options.remove("password")
                        {
                            match password {
                                Value::String(password) => secrets.push((id.clone(), "password".to_string(), password)),
                                Value::Null => {}
                                _ => return Err(invalid("options.password: a secret is a string")),
                            }
                        }
                    }
                    merge_patch(&mut value, &Value::Object(patch));
                    if !value["name"].as_str().is_some_and(|n| !n.trim().is_empty()) {
                        return Err(invalid(if is_profile { "a profile needs a name" } else { "a group needs a name" }));
                    }
                    if is_profile {
                        if !value["type"].is_string() { return Err(invalid("a profile needs a type")); }
                        profiles.push(value);
                    } else {
                        groups.push(value);
                    }
                    ids.push(id);
                }
                ProfileChange::Remove(id) => {
                    let before = profiles.len() + groups.len();
                    profiles.retain(|p| p["id"] != id.as_str());
                    groups.retain(|p| p["id"] != id.as_str());
                    if profiles.len() + groups.len() == before {
                        return Err(Error::new(ErrorCode::NotFound, format!("change {index}: no profile or group {id}")));
                    }
                    // Its profiles are ungrouped.
                    for profile in &mut profiles {
                        if profile["group"] == id.as_str() { profile.as_object_mut().map(|p| p.remove("group")); }
                    }
                    ids.push(id.clone());
                }
            }
        }
        for profile in &profiles {
            if let Some(group) = profile["group"].as_str() && !groups.iter().any(|g| g["id"] == group) {
                return Err(Error::new(ErrorCode::Invalid, format!("profile {}: no group {group}", profile["id"])));
            }
        }
        let mut s = self.state();
        s.profiles = profiles;
        s.profile_groups = groups;
        s.profile_secrets.extend(secrets);
        Ok(ids)
    }
    fn profiles_provider_changed(&self) -> Result<()> {
        self.call("profiles.provider-changed")?;
        self.state().provider_changes += 1;
        Ok(())
    }

    fn session_out_output(&self, session: SessionId, data: &[u8]) -> Result<()> {
        self.call("session-out.output")?;
        self.own_session(session)?;
        let mut s = self.state();
        const MAX: usize = 8 << 20;
        if data.len() > MAX {
            return Err(Error::new(ErrorCode::Invalid, "a session output block must not exceed 8 MiB"));
        }
        let pending = s.session_pending.entry(session).or_default();
        if *pending + data.len() > MAX {
            return Err(Error::new(ErrorCode::Full, "8 MiB of output wait for the terminal"));
        }
        *pending += data.len();
        s.session_output.entry(session).or_default().data.extend_from_slice(data);
        Ok(())
    }
    fn session_out_set_title(&self, session: SessionId, title: &str) -> Result<()> {
        self.call("session-out.set-title")?;
        self.own_session(session)?;
        let mut s = self.state();
        s.session_output.entry(session).or_default().title = Some(title.into());
        s.sessions.get_mut(&session).unwrap().title = title.into();
        Ok(())
    }
    fn session_out_end(&self, session: SessionId, message: Option<&str>) {
        if self.call("session-out.end").is_err() || self.own_session(session).is_err() {
            return;
        }
        self.end_session_output(session, message);
        self.queue(RequestEvent::SessionOutputClosed(session));
    }
    fn session_out_set_restore(&self, session: SessionId, options: &str) -> Result<()> {
        self.call("session-out.set-restore")?;
        serde_json::from_str::<Value>(options).map_err(|_| Error::new(ErrorCode::Invalid, "the options must be JSON"))?;
        self.own_session(session)?;
        self.state().session_output.entry(session).or_default().restore = Some(options.into());
        Ok(())
    }

    fn process_spawn(&self, spec: &ProcessSpec) -> Result<StreamId> {
        self.call("process.spawn")?;
        self.listed(spec, |m| &m.process_programs, "process_programs")?;
        if let Some((name, _)) = spec.env.iter().find(|(name, value)| !allowed_env(name) || value.contains('\0')) {
            return Err(Error::new(ErrorCode::Denied, format!("environment variable `{name}` may not be set")));
        }
        if spec.cwd.as_deref().is_some_and(|cwd| !Path::new(cwd).is_absolute()) {
            return Err(Error::new(ErrorCode::Invalid, "the working folder must be an absolute path"));
        }
        self.open_stream(StreamRecord { kind: "process", target: spec.program.clone(), spec: Some(spec.clone()), size: spec.pty, ..Default::default() })
    }
    fn process_resize(&self, stream: StreamId, columns: u32, rows: u32) -> Result<()> {
        self.call("process.resize")?;
        let mut s = self.state();
        let record = open_record(&mut s.streams, stream)?;
        record.size = Some((columns, rows));
        Ok(())
    }
    fn process_pipe(&self, stream: StreamId, session: SessionId) -> Result<()> {
        self.call("process.pipe")?;
        let mut s = self.state();
        let record = open_record(&mut s.streams, stream)?;
        record.piped_to = Some(session);
        Ok(())
    }

    fn ssh_exec(&self, session: SessionId, spec: &ProcessSpec) -> Result<StreamId> {
        self.call("ssh.exec")?;
        self.listed(spec, |m| &m.ssh_programs, "ssh_programs")?;
        if !spec.env.is_empty() || spec.cwd.is_some() {
            return Err(Error::new(ErrorCode::Invalid, "environment and working folder are for local processes only"));
        }
        self.open_stream(StreamRecord { kind: "ssh", target: format!("{session}:{}", spec.program), spec: Some(spec.clone()), ..Default::default() })
    }
    fn ssh_forwards(&self, session: SessionId) -> Result<Vec<Forward>> {
        self.call("ssh.forwards")?;
        Ok(self.forwards(session))
    }
    /// A forward of port 0 gets a free port (from 40000).
    fn ssh_forward_add(&self, session: SessionId, forward: &Forward) -> Result<RequestId> {
        let id = self.request("ssh.forward-add")?;
        let mut added = forward.clone();
        if added.bind_port == 0 {
            added.bind_port = 40000 + self.view().forwards.values().map(Vec::len).sum::<usize>() as u16;
        }
        self.add_forward(session, added.clone());
        self.queue(RequestEvent::Forward { request: id, result: Ok(added) });
        Ok(id)
    }
    /// The forward of the same kind, bind host and port; `not-found` without one.
    fn ssh_forward_remove(&self, session: SessionId, forward: &Forward) -> Result<()> {
        self.call("ssh.forward-remove")?;
        let mut s = self.state();
        let forwards = s.forwards.entry(session).or_default();
        let same = |f: &Forward| f.kind == forward.kind && f.bind_host == forward.bind_host && f.bind_port == forward.bind_port;
        let ix = forwards.iter().position(same).ok_or_else(|| Error::new(ErrorCode::NotFound, format!("no forward of port {}", forward.bind_port)))?;
        forwards.remove(ix);
        Ok(())
    }

    fn serial_list_ports(&self) -> Result<Vec<PortInfo>> {
        self.call("serial.list-ports")?;
        Ok(self.view().serial_ports.clone())
    }
    fn serial_open(&self, port: &str, options: &SerialOptions) -> Result<StreamId> {
        self.call("serial.open")?;
        if options.baud == 0 || !(5..=8).contains(&options.data_bits) || !(1..=2).contains(&options.stop_bits) {
            return Err(Error::new(ErrorCode::Invalid, "invalid serial options"));
        }
        if port.is_empty() || port.contains('\0') {
            return Err(Error::new(ErrorCode::Invalid, "invalid port name"));
        }
        self.open_stream(StreamRecord { kind: "serial", target: port.into(), ..Default::default() })
    }

    /// `full` while [`TestHost::set_stream_full`] is set.
    fn streams_write(&self, stream: StreamId, data: &[u8]) -> Result<()> {
        self.call("streams.write")?;
        let mut s = self.state();
        let record = open_record(&mut s.streams, stream)?;
        if record.input_closed {
            return Err(Error::new(ErrorCode::Closed, "the stream's input is closed"));
        }
        if record.full {
            return Err(Error::new(ErrorCode::Full, format!("what was written to stream {stream} waits")));
        }
        record.written.extend_from_slice(data);
        Ok(())
    }
    fn streams_close_input(&self, stream: StreamId) {
        let _ = self.call("streams.close-input");
        if let Some(record) = self.state().streams.get_mut(&stream) {
            record.input_closed = true;
        }
    }
    fn streams_close(&self, stream: StreamId) {
        let _ = self.call("streams.close");
        if let Some(record) = self.state().streams.get_mut(&stream) {
            record.closed = true;
        }
    }

    fn files_list(&self, at: &Location, path: &str) -> Result<RequestId> {
        let id = self.file_request("files.list", &[(at, path)])?;
        let loc = location_key(at);
        let s = self.view();
        let mut entries: BTreeMap<String, FileStat> = BTreeMap::new();
        for ((l, p), data) in &s.files {
            if *l == loc && parent(p) == path.trim_end_matches('/') {
                entries.insert(p.rsplit('/').next().unwrap_or(p).into(), stat(FileKind::File, data.len() as u64));
            }
        }
        for (l, p) in &s.folders {
            if *l == loc && parent(p) == path.trim_end_matches('/') {
                entries.insert(p.rsplit('/').next().unwrap_or(p).into(), stat(FileKind::Dir, 0));
            }
        }
        drop(s);
        let entries = entries.into_iter().map(|(name, stat)| DirEntry { name, stat }).collect();
        self.queue(RequestEvent::File { request: id, result: Ok(FileOutput::Entries(entries)) });
        Ok(id)
    }
    fn files_stat(&self, at: &Location, path: &str) -> Result<RequestId> {
        let id = self.file_request("files.stat", &[(at, path)])?;
        let key = (location_key(at), path.to_string());
        let result = match (self.view().files.get(&key), self.view().folders.contains(&key)) {
            (Some(data), _) => Ok(FileOutput::Stat(stat(FileKind::File, data.len() as u64))),
            (None, true) => Ok(FileOutput::Stat(stat(FileKind::Dir, 0))),
            _ => Err(Error::new(ErrorCode::NotFound, format!("no {path}"))),
        };
        self.queue(RequestEvent::File { request: id, result });
        Ok(id)
    }
    fn files_read(&self, at: &Location, path: &str, offset: u64, max: u32) -> Result<RequestId> {
        let id = self.file_request("files.read", &[(at, path)])?;
        let result = match self.file(*at, path) {
            Some(data) => {
                let start = (offset as usize).min(data.len());
                let end = (start + max as usize).min(data.len());
                Ok(FileOutput::Data(data[start..end].to_vec()))
            }
            None => Err(Error::new(ErrorCode::NotFound, format!("no {path}"))),
        };
        self.queue(RequestEvent::File { request: id, result });
        Ok(id)
    }
    fn files_write(&self, at: &Location, path: &str, data: &[u8], append: bool) -> Result<RequestId> {
        let id = self.file_request("files.write", &[(at, path)])?;
        let mut s = self.state();
        let file = s.files.entry((location_key(at), path.into())).or_default();
        if !append {
            file.clear();
        }
        file.extend_from_slice(data);
        drop(s);
        self.queue(RequestEvent::File { request: id, result: Ok(FileOutput::Done) });
        Ok(id)
    }
    fn files_mkdir(&self, at: &Location, path: &str) -> Result<RequestId> {
        let id = self.file_request("files.mkdir", &[(at, path)])?;
        self.state().folders.insert((location_key(at), path.trim_end_matches('/').into()));
        self.queue(RequestEvent::File { request: id, result: Ok(FileOutput::Done) });
        Ok(id)
    }
    fn files_rename(&self, at: &Location, from: &str, to: &str) -> Result<RequestId> {
        let id = self.file_request("files.rename", &[(at, from), (at, to)])?;
        let loc = location_key(at);
        let moved = self.state().files.remove(&(loc.clone(), from.into()));
        let result = match moved {
            Some(data) => {
                self.state().files.insert((loc, to.into()), data);
                Ok(FileOutput::Done)
            }
            None => Err(Error::new(ErrorCode::NotFound, format!("no {from}"))),
        };
        self.queue(RequestEvent::File { request: id, result });
        Ok(id)
    }
    fn files_remove(&self, at: &Location, path: &str, recursive: bool) -> Result<RequestId> {
        let id = self.file_request("files.remove", &[(at, path)])?;
        let loc = location_key(at);
        let mut s = self.state();
        let prefix = format!("{}/", path.trim_end_matches('/'));
        let mut found = s.files.remove(&(loc.clone(), path.into())).is_some() | s.folders.remove(&(loc.clone(), path.into()));
        if recursive {
            let before = s.files.len() + s.folders.len();
            s.files.retain(|(l, p), _| !(l == &loc && p.starts_with(&prefix)));
            s.folders.retain(|(l, p)| !(l == &loc && p.starts_with(&prefix)));
            found |= s.files.len() + s.folders.len() != before;
        }
        drop(s);
        let result = if found { Ok(FileOutput::Done) } else { Err(Error::new(ErrorCode::NotFound, format!("no {path}"))) };
        self.queue(RequestEvent::File { request: id, result });
        Ok(id)
    }
    fn files_transfer(&self, from: &Location, from_path: &str, to: &Location, to_path: &str) -> Result<RequestId> {
        let id = self.file_request("files.transfer", &[(from, from_path), (to, to_path)])?;
        let result = match self.file(*from, from_path) {
            Some(data) => {
                let size = data.len() as u64;
                self.add_file(*to, to_path, data);
                self.queue(RequestEvent::TransferProgress { request: id, done: size, total: Some(size) });
                Ok(FileOutput::Done)
            }
            None => Err(Error::new(ErrorCode::NotFound, format!("no {from_path}"))),
        };
        self.queue(RequestEvent::File { request: id, result });
        Ok(id)
    }
    fn files_cancel(&self, request: RequestId) {
        let _ = self.call("files.cancel");
        self.state().cancelled.push(request);
    }

    fn net_fetch(&self, request: &HttpRequest) -> Result<RequestId> {
        let host = parse_http_url_host(&request.url)?;
        if request.method.is_empty() {
            return Err(Error::new(ErrorCode::Invalid, "empty HTTP method"));
        }
        let id = self.request("net.fetch")?;
        if let Some(manifest) = &self.manifest
            && !host_allowed(&manifest.network_hosts, &host)
        {
            return Err(Error::new(ErrorCode::Denied, format!("host `{host}` is not allowed by network_hosts")));
        }
        self.state().fetches.insert(id, request.clone());
        Ok(id)
    }
    fn net_cancel(&self, request: RequestId) {
        let _ = self.call("net.cancel");
        let removed = {
            let mut s = self.state();
            s.cancelled.push(request);
            s.fetches.remove(&request).is_some()
        };
        if removed {
            self.queue(RequestEvent::HttpEnd {
                request,
                result: Err(Error::new(ErrorCode::Cancelled, "the request was cancelled")),
            });
        }
    }
    fn net_connect(&self, host: &str, port: u16, tls: bool) -> Result<StreamId> {
        let id = self.request("net.connect")?;
        let scheme = if tls { "tls" } else { "tcp" };
        self.state().streams.insert(id, StreamRecord { kind: "net", target: format!("{scheme}://{host}:{port}"), ..Default::default() });
        Ok(id)
    }

    fn http_server_respond(&self, request: RequestId, status: u16, headers: &[(String, String)]) -> Result<()> {
        self.call("http-server.respond")?;
        let mut s = self.state();
        if s.http_disconnected.contains(&request) {
            return Err(Error::new(ErrorCode::Closed, "the client disconnected"));
        }
        let response = s.responses.entry(request).or_default();
        if response.status.is_some() {
            return Err(Error::new(ErrorCode::Invalid, "the status was already sent"));
        }
        response.status = Some(status);
        response.headers = headers.to_vec();
        Ok(())
    }
    fn http_server_body(&self, request: RequestId, data: &[u8]) -> Result<()> {
        self.call("http-server.body")?;
        let mut s = self.state();
        if s.http_disconnected.contains(&request) {
            return Err(Error::new(ErrorCode::Closed, "the client disconnected"));
        }
        if s.http_full.contains(&request) {
            return Err(Error::new(ErrorCode::Full, "the response buffer is full"));
        }
        let response = s.responses.entry(request).or_default();
        if response.status.is_none() || response.finished {
            return Err(Error::new(ErrorCode::Invalid, "body before the status or after the end"));
        }
        response.body.extend_from_slice(data);
        Ok(())
    }
    fn http_server_finish(&self, request: RequestId) -> Result<()> {
        self.call("http-server.finish")?;
        let mut s = self.state();
        if s.http_disconnected.contains(&request) {
            return Err(Error::new(ErrorCode::Closed, "the client disconnected"));
        }
        let response = s.responses.entry(request).or_default();
        if response.status.is_none() {
            response.status = Some(200);
        }
        response.finished = true;
        Ok(())
    }
    fn http_server_status(&self, endpoint: &str) -> Result<EndpointStatus> {
        self.call("http-server.status")?;
        self.view().endpoints.get(endpoint).cloned().ok_or_else(|| Error::new(ErrorCode::NotFound, format!("no endpoint {endpoint}")))
    }

    fn timers_set(&self, delay_ms: u32, repeat: bool) -> Result<RequestId> {
        let id = self.request("timers.set")?;
        let mut s = self.state();
        let due = s.now + delay_ms as u64;
        s.timers.insert(id, Timer { due, every: repeat.then_some(delay_ms.max(1)) });
        Ok(id)
    }
    fn timers_clear(&self, id: RequestId) {
        let _ = self.call("timers.clear");
        self.state().timers.remove(&id);
    }
    fn timers_yield_now(&self) -> RequestId {
        let _ = self.call("timers.yield-now");
        let id = self.new_id();
        self.queue(RequestEvent::Timer(id));
        id
    }

    fn log_write(&self, level: Level, message: &str) {
        let _ = self.call("log.write");
        self.state().logs.push((level, message.into()));
    }

    fn events_subscribe(&self, kinds: &[String]) -> Result<()> {
        self.call("events.subscribe")?;
        self.state().subscriptions.extend(kinds.iter().cloned());
        Ok(())
    }
    fn events_unsubscribe(&self, kinds: &[String]) {
        let _ = self.call("events.unsubscribe");
        let mut s = self.state();
        for kind in kinds {
            s.subscriptions.remove(kind);
        }
    }

    fn i18n_translate(&self, msgid: &str, args: &[(String, Arg)], context: Option<&str>) -> String {
        let _ = self.call("i18n.translate");
        let text = self.translation(msgid, context).unwrap_or_else(|| msgid.to_string());
        let language = self.view().language.clone();
        let args: Vec<(&str, message::Arg)> = args
            .iter()
            .map(|(name, value)| {
                let value = match value {
                    Arg::Text(text) => message::Arg::Str(text.as_str().into()),
                    Arg::Number(n) => message::Arg::Num(*n),
                };
                (name.as_str(), value)
            })
            .collect();
        Message::parse(&text).format(&language, &args)
    }
}

fn stat(kind: FileKind, size: u64) -> FileStat {
    FileStat { kind, size, modified_ms: None, permissions: None }
}

/// Environment variables a plugin may not set for a local process.
fn allowed_env(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    !(name.is_empty()
        || name.contains(['=', '\0'])
        || matches!(upper.as_str(), "PATH" | "PATHEXT" | "COMSPEC")
        || upper.starts_with("LD_")
        || upper.starts_with("DYLD_"))
}

/// Stream `stream` while it is open: `closed` once it ended, `not-found` for an unknown one.
fn open_record(streams: &mut BTreeMap<StreamId, StreamRecord>, stream: StreamId) -> Result<&mut StreamRecord> {
    match streams.get_mut(&stream) {
        Some(record) if record.is_open() => Ok(record),
        Some(_) => Err(Error::new(ErrorCode::Closed, format!("stream {stream} ended"))),
        None => Err(Error::new(ErrorCode::NotFound, format!("no stream {stream}"))),
    }
}

/// Merges `patch` onto `target` as a JSON merge patch (RFC 7396).
fn merge_patch(target: &mut Value, patch: &Value) {
    let Value::Object(patch) = patch else {
        *target = patch.clone();
        return;
    };
    if !target.is_object() {
        *target = Value::Object(Map::new());
    }
    let Value::Object(target) = target else { unreachable!() };
    for (key, value) in patch {
        if value.is_null() {
            target.remove(key);
        } else {
            merge_patch(target.entry(key.clone()).or_insert(Value::Null), value);
        }
    }
}

impl TestHost {
    fn own_session(&self, session: SessionId) -> Result<()> {
        let s = self.view();
        let owned = s.sessions.get(&session).is_some_and(|info| {
            matches!(&info.kind, SessionKind::Plugin { plugin, .. } if self.manifest.as_ref().map_or("", |m| m.id.as_str()) == plugin)
        });
        if !owned || s.session_output.get(&session).is_some_and(|record| record.ended.is_some()) {
            return Err(Error::new(ErrorCode::NotFound, format!("session {session} is not one of the plugin's live sessions")));
        }
        Ok(())
    }

    fn end_session_output(&self, session: SessionId, message: Option<&str>) {
        let mut s = self.state();
        s.session_output.entry(session).or_default().ended = Some(message.map(str::to_string));
        s.session_pending.remove(&session);
        if let Some(info) = s.sessions.get_mut(&session) {
            info.connected = false;
        }
    }

    /// A program of the manifest's list `list` (`*` allows any).
    fn listed(&self, spec: &ProcessSpec, list: impl Fn(&Manifest) -> &Vec<String>, name: &str) -> Result<()> {
        match &self.manifest {
            Some(manifest) if !list(manifest).iter().any(|p| p == "*" || *p == spec.program) => {
                Err(Error::new(ErrorCode::Denied, format!("program `{}` is not in {name}", spec.program)))
            }
            _ => Ok(()),
        }
    }

    /// A new stream, at most [`MAX_STREAMS`] open at a time.
    fn open_stream(&self, record: StreamRecord) -> Result<StreamId> {
        if self.view().streams.values().filter(|r| r.is_open()).count() >= MAX_STREAMS {
            return Err(Error::new(ErrorCode::Limit, format!("at most {MAX_STREAMS} streams at a time")));
        }
        let id = self.new_id();
        self.state().streams.insert(id, record);
        Ok(id)
    }

    /// A `files` request: `files` functions take capability `files` for local files, `sftp` for
    /// SFTP; paths are not empty, local ones absolute.
    fn file_request(&self, function: &str, locations: &[(&Location, &str)]) -> Result<RequestId> {
        let id = self.request(function)?;
        for (at, path) in locations {
            if path.is_empty() || path.contains('\0') || (**at == Location::Local && !Path::new(path).is_absolute()) {
                return Err(Error::new(ErrorCode::Invalid, format!("invalid path {path:?}")));
            }
        }
        let locations: Vec<&Location> = locations.iter().map(|(at, _)| *at).collect();
        if let Some(manifest) = &self.manifest {
            for at in locations {
                let needed = match at {
                    Location::Local => "files",
                    Location::Sftp(_) => "sftp",
                };
                if !manifest.has_capability(needed) {
                    return Err(Error::new(ErrorCode::Denied, format!("{function} at {} needs capability {needed}", location_key(at))));
                }
            }
        }
        Ok(id)
    }
}

/// Runs plugin `P` over a [`TestHost`]: calls its exports as the host does, then answers the
/// requests the host answers by itself ([`settle`](Self::settle)). One harness per test (the
/// plugin instance belongs to the thread).
pub struct Harness<P: Plugin> {
    host: Rc<TestHost>,
    next_instance: RefCell<PanelInstance>,
    _plugin: PhantomData<fn() -> P>,
}

impl<P: Plugin> Default for Harness<P> {
    fn default() -> Self {
        Self::new()
    }
}

impl<P: Plugin> Harness<P> {
    /// A harness for the plugin of the crate under test, with its `plugin.toml`; starts the
    /// plugin.
    pub fn new() -> Self {
        let dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("run with cargo test"));
        let manifest = Manifest::read(&dir).unwrap_or_else(|e| panic!("{e}"));
        Self::with_host(TestHost::new(Some(manifest), Some(&dir)))
    }

    /// A harness over `host` (made with [`TestHost::new`]); starts the plugin.
    pub fn with_host(host: TestHost) -> Self {
        let host = Rc::new(host);
        tabby_plugin::host::install(host.clone());
        let harness = Harness { host, next_instance: RefCell::new(1), _plugin: PhantomData };
        if harness.exports("lifecycle") {
            dispatch::start::<P>();
        }
        harness.settle();
        harness
    }

    pub fn host(&self) -> &TestHost {
        &self.host
    }

    /// Whether `#[tabby_plugin::plugin]` exported `interface` (`commands`).
    pub fn exports(&self, interface: &str) -> bool {
        P::__exports().contains(&catalog::interface_name(interface).as_str())
    }

    fn expect_export(&self, interface: &str) {
        assert!(
            !P::__exports().is_empty(),
            "the plugin's `impl Plugin` block has no #[tabby_plugin::plugin]: the component would export nothing"
        );
        assert!(self.exports(interface), "the plugin does not export {interface}: the host would not call it");
    }

    fn expect_event(&self, kind: &str) {
        if let Some(manifest) = self.host.manifest() {
            assert!(manifest.has_event(kind), "{MANIFEST_FILE} does not declare event {kind:?} in `events`: the host would not send it");
        }
    }

    /// A command context of `session` (or of none), from the command palette.
    pub fn context(&self, session: impl Into<Option<SessionId>>) -> CommandContext {
        CommandContext { session: session.into(), ..CommandContext::default() }
    }

    /// Delivers the queued answers of the host until none is left.
    pub fn settle(&self) {
        loop {
            let next = self.host.state().queue.pop_front();
            let Some(event) = next else { break };
            dispatch::request_event::<P>(event);
        }
    }

    /// Delivers a request event (what the host sends when a request the test plays answers).
    pub fn deliver(&self, event: RequestEvent) {
        self.expect_export("request-events");
        dispatch::request_event::<P>(event);
        self.settle();
    }

    /// Moves the virtual time `ms` on, firing the timers due in order.
    pub fn advance(&self, ms: u64) {
        let target = self.host.now() + ms;
        loop {
            let due = {
                let s = self.host.view();
                s.timers.iter().filter(|(_, t)| t.due <= target).min_by_key(|(id, t)| (t.due, **id)).map(|(id, t)| (*id, *t))
            };
            let Some((id, timer)) = due else { break };
            {
                let mut s = self.host.state();
                s.now = timer.due;
                match timer.every {
                    Some(every) => s.timers.insert(id, Timer { due: timer.due + every as u64, every: timer.every }),
                    None => s.timers.remove(&id),
                };
            }
            dispatch::request_event::<P>(RequestEvent::Timer(id));
            self.settle();
        }
        self.host.state().now = target;
    }

    /// How many timers are set.
    pub fn timers(&self) -> usize {
        self.host.view().timers.len()
    }

    // Exports.

    pub fn run_command(&self, id: &str, args: &str) -> std::result::Result<(), String> {
        self.run_command_in(id, args, CommandContext::default())
    }

    pub fn run_command_in(&self, id: &str, args: &str, context: CommandContext) -> std::result::Result<(), String> {
        self.expect_export("commands");
        if let Some(manifest) = self.host.manifest() {
            assert!(manifest.contributes.commands.iter().any(|c| c.id == id), "{MANIFEST_FILE} has no command {id:?}");
        }
        self.host.state().user_action = true;
        let result = dispatch::run_command::<P>(id.into(), args.into(), context);
        self.host.state().user_action = false;
        self.settle();
        result
    }

    /// The menu items at `location` (`terminal`, `tab`, `toolbar-button:<command>`) as the host
    /// reads them (JSON).
    pub fn menu_items(&self, location: &str, context: CommandContext) -> Value {
        self.expect_export("menus");
        let json = dispatch::menu_items::<P>(location.into(), context);
        self.settle();
        serde_json::from_str(&json).expect("menu items are JSON")
    }

    /// Opens panel `id` as the host does; returns the instance.
    pub fn panel_open(&self, id: &str, place: &str, arg: &str) -> PanelInstance {
        self.expect_export("panels");
        if let Some(manifest) = self.host.manifest() {
            assert!(manifest.contributes.panels.iter().any(|p| p.id == id), "{MANIFEST_FILE} has no panel {id:?}");
        }
        let instance = {
            let mut next = self.next_instance.borrow_mut();
            *next += 1;
            *next + 1000
        };
        self.host.state().open_panels.insert(instance, id.into());
        dispatch::panel_open::<P>(instance, id.into(), place.into(), arg.into());
        self.settle();
        instance
    }

    /// What the panel shows, read back from the JSON the host gets.
    pub fn panel_render(&self, instance: PanelInstance) -> View {
        self.expect_export("panels");
        let json = dispatch::panel_render::<P>(instance);
        self.settle();
        let value: Value = serde_json::from_str(&json).expect("the view is JSON");
        View::from_value(&value).unwrap_or_else(|| panic!("not a view: {json}"))
    }

    pub fn panel_event(&self, instance: PanelInstance, event: PanelEvent) {
        self.expect_export("panels");
        self.host.state().user_action = true;
        dispatch::panel_event::<P>(instance, event.action.as_str().into(), event.key, event.value.to_string());
        self.host.state().user_action = false;
        self.settle();
    }

    pub fn panel_item_menu(&self, instance: PanelInstance, key: &str) -> Value {
        self.expect_export("panels");
        let json = dispatch::panel_item_menu::<P>(instance, key.into());
        self.settle();
        serde_json::from_str(&json).expect("menu items are JSON")
    }

    pub fn panel_close(&self, instance: PanelInstance) {
        self.expect_export("panels");
        self.host.state().open_panels.remove(&instance);
        dispatch::panel_close::<P>(instance);
        self.settle();
    }

    pub fn transform_output(&self, session: SessionId, data: impl Into<Vec<u8>>) -> Vec<u8> {
        self.expect_export("output-transform");
        let out = dispatch::transform_output::<P>(session, data.into());
        self.settle();
        out
    }

    pub fn transform_input(&self, session: SessionId, data: impl Into<Vec<u8>>) -> Vec<u8> {
        self.expect_export("input-transform");
        let out = dispatch::transform_input::<P>(session, data.into());
        self.settle();
        out
    }

    pub fn provide_profiles(&self) -> Value {
        self.expect_export("profile-provider");
        let json = dispatch::provide_profiles::<P>();
        self.settle();
        serde_json::from_str(&json).expect("profiles are JSON")
    }

    /// Opens a session of the plugin's session type `type_id` with `options` (80×24, a new
    /// session) as the host does: the session is added; returns its id and what `open` returned.
    pub fn session_open(&self, type_id: &str, options: Value) -> (SessionId, std::result::Result<(), String>) {
        let plugin = self.host.manifest().map(|m| m.id.clone()).unwrap_or_default();
        let mut info = SessionInfo::new(0, type_id);
        info.kind = SessionKind::Plugin { plugin, type_id: type_id.into() };
        info.columns = 80;
        info.rows = 24;
        let session = self.host.add_session(info);
        let request = OpenRequest {
            session,
            key: format!("session-{session}"),
            type_id: type_id.into(),
            options,
            columns: 80,
            rows: 24,
            reason: OpenReason::New,
        };
        (session, self.session_open_request(request))
    }

    pub fn session_open_request(&self, request: OpenRequest) -> std::result::Result<(), String> {
        self.expect_export("session-types");
        if let Some(manifest) = self.host.manifest() {
            assert!(manifest.contributes.session_types.iter().any(|t| t.id == request.type_id), "{MANIFEST_FILE} has no session type {:?}", request.type_id);
        }
        let session = request.session;
        let plugin = self.host.manifest().map_or_else(String::new, |m| m.id.clone());
        let mut info = self.host.session(session).unwrap_or_else(|| SessionInfo::new(session, &request.type_id));
        info.kind = SessionKind::Plugin { plugin, type_id: request.type_id.clone() };
        info.columns = request.columns;
        info.rows = request.rows;
        info.connected = true;
        self.host.add_session(info);
        {
            let mut s = self.host.state();
            s.session_output.remove(&session);
            s.session_pending.remove(&session);
        }
        let result = dispatch::session_open::<P>(request);
        if result.is_err() {
            self.host.end_session_output(session, None);
            self.deliver(RequestEvent::SessionOutputClosed(session));
        }
        self.settle();
        result
    }

    /// Keyboard input to one of the plugin's sessions.
    pub fn session_input(&self, session: SessionId, data: impl AsRef<[u8]>) {
        self.session_input_from(session, data, "user");
    }

    /// Input from `source` (`user`, `broadcast`, `plugin`).
    pub fn session_input_from(&self, session: SessionId, data: impl AsRef<[u8]>, source: &str) {
        self.expect_export("session-types");
        dispatch::session_input::<P>(session, data.as_ref().to_vec(), source.into());
        self.settle();
    }

    pub fn session_resize(&self, session: SessionId, columns: u32, rows: u32) {
        self.expect_export("session-types");
        dispatch::session_resize::<P>(session, columns, rows);
        self.settle();
    }

    pub fn session_cleared(&self, session: SessionId) {
        self.expect_export("session-types");
        dispatch::session_cleared::<P>(session);
        self.settle();
    }

    pub fn session_close(&self, session: SessionId) {
        self.expect_export("session-types");
        self.host.end_session_output(session, None);
        self.deliver(RequestEvent::SessionOutputClosed(session));
        dispatch::session_close::<P>(session);
        self.settle();
    }

    /// The host has been told the session is writable again (after `full`).
    pub fn session_writable(&self, session: SessionId) {
        self.host.state().session_pending.remove(&session);
        self.deliver(RequestEvent::SessionWritable(session));
    }

    pub fn config_event(&self, event: ConfigEvent) {
        self.expect_export("config-events");
        self.expect_event(event.kind());
        dispatch::config_event::<P>(event);
        self.settle();
    }

    pub fn session_event(&self, event: SessionEvent) {
        self.expect_export("session-events");
        self.expect_event(event.kind());
        dispatch::session_event::<P>(event);
        self.settle();
    }

    pub fn terminal_event(&self, event: TerminalEvent) {
        self.expect_export("terminal-events");
        match &event {
            TerminalEvent::Output { session, .. } | TerminalEvent::OutputDropped { session, .. } => {
                let observe_all = self.host.manifest().is_some_and(|m| m.observe.is_some());
                assert!(observe_all || self.host.is_observed(*session), "session {session} is not observed: the host would not send its output");
            }
            other => self.expect_event(other.kind()),
        }
        dispatch::terminal_event::<P>(event);
        self.settle();
    }

    pub fn ssh_event(&self, event: SshEvent) {
        self.expect_export("ssh-events");
        self.expect_event(event.kind());
        dispatch::ssh_event::<P>(event);
        self.settle();
    }

    /// A request to the plugin's HTTP endpoint `endpoint`, with its whole body; returns its id.
    /// The plugin's answer is [`TestHost::response`].
    pub fn http_request(&self, endpoint: &str, method: &str, target: &str, headers: &[(&str, &str)], body: &[u8]) -> RequestId {
        self.expect_export("server-events");
        if let Some(manifest) = self.host.manifest() {
            assert!(manifest.contributes.http_endpoints.iter().any(|e| e.id == endpoint), "{MANIFEST_FILE} has no http endpoint {endpoint:?}");
        }
        let request = self.host.new_id();
        let head = HttpRequestHead {
            request,
            endpoint: endpoint.into(),
            method: method.into(),
            target: target.into(),
            headers: headers.iter().map(|(n, v)| (n.to_string(), v.to_string())).collect(),
            peer: "127.0.0.1:50000".into(),
        };
        dispatch::server_event::<P>(ServerEvent::HttpRequest(head));
        self.settle();
        dispatch::server_event::<P>(ServerEvent::HttpRequestBody { request, data: body.to_vec(), last: true });
        self.settle();
        request
    }

    /// A server event as the host sends it (request bodies in pieces, disconnections).
    pub fn server_event(&self, event: ServerEvent) {
        self.expect_export("server-events");
        dispatch::server_event::<P>(event);
        self.settle();
    }

    /// Tells the plugin that the HTTP response buffer of `request` has room again.
    pub fn http_writable(&self, request: RequestId) {
        self.host.set_http_response_full(request, false);
        self.server_event(ServerEvent::HttpWritable(request));
    }

    /// Disconnects the client of HTTP request `request`.
    pub fn http_disconnect(&self, request: RequestId) {
        self.host.state().http_disconnected.insert(request);
        self.server_event(ServerEvent::HttpDisconnected(request));
    }

    // Answers of requests the test plays.

    /// Sends the response head of `net::fetch` request `request`; follow with [`Self::fetch_body`]
    /// and [`Self::fetch_end`] (or [`Self::fetch_fail`]).
    pub fn fetch_head(&self, request: RequestId, status: u16, headers: &[(&str, &str)]) {
        let headers = headers.iter().map(|(n, v)| (n.to_string(), v.to_string())).collect();
        self.deliver(RequestEvent::HttpHead { request, status, headers });
    }

    /// Sends one body chunk of `net::fetch` request `request`.
    pub fn fetch_body(&self, request: RequestId, data: impl AsRef<[u8]>) {
        self.deliver(RequestEvent::HttpBody { request, data: data.as_ref().to_vec() });
    }

    /// Ends `net::fetch` request `request` with `result`.
    pub fn fetch_end(&self, request: RequestId, result: Result<()>) {
        self.host.state().fetches.remove(&request);
        self.deliver(RequestEvent::HttpEnd { request, result });
    }

    /// Answers `net::fetch` request `request` with a whole response.
    pub fn fetch_reply(&self, request: RequestId, status: u16, headers: &[(&str, &str)], body: impl AsRef<[u8]>) {
        self.fetch_head(request, status, headers);
        if !body.as_ref().is_empty() {
            self.fetch_body(request, body);
        }
        self.fetch_end(request, Ok(()));
    }

    /// Fails `net::fetch` request `request`.
    pub fn fetch_fail(&self, request: RequestId, error: Error) {
        self.fetch_end(request, Err(error));
    }

    /// Output of a `terminal::run` job.
    pub fn job_output(&self, job: RequestId, text: &str) {
        {
            let mut s = self.host.state();
            if let Some(record) = s.jobs.get_mut(&job).filter(|j| j.running) {
                record.kept.push_str(text);
                if record.kept.len() > MAX_JOB_OUTPUT {
                    let mut cut = record.kept.len() - MAX_JOB_OUTPUT;
                    while !record.kept.is_char_boundary(cut) {
                        cut += 1;
                    }
                    record.kept.drain(..cut);
                    record.start += cut as u64;
                }
            }
        }
        self.deliver(RequestEvent::JobOutput { job, text: text.into(), skipped: 0 });
    }

    /// The end of a `terminal::run` job, without the user typing meanwhile: the session is
    /// `ready` again; the plugin keeps the job's output until it releases it, at most
    /// [`MAX_FINISHED_JOBS`] finished jobs.
    pub fn job_finish(&self, job: RequestId, exit: Option<i32>) {
        self.job_finish_with(job, exit, false)
    }

    /// [`Harness::job_finish`], with whether the user typed into the terminal while it ran.
    pub fn job_finish_with(&self, job: RequestId, exit: Option<i32>, user_input: bool) {
        let truncated = {
            let mut s = self.host.state();
            let Some(record) = s.jobs.get_mut(&job).filter(|j| j.running) else { return };
            record.running = false;
            let (session, truncated) = (record.session, record.start > 0);
            if let Some(info) = s.sessions.get_mut(&session) {
                info.job = None;
                info.shell = ShellState::Ready;
            }
            s.finished_jobs.push_back(job);
            while s.finished_jobs.len() > MAX_FINISHED_JOBS {
                if let Some(old) = s.finished_jobs.pop_front() {
                    s.jobs.remove(&old);
                }
            }
            truncated
        };
        self.deliver(RequestEvent::JobFinished(JobFinished { job, exit, duration_ms: 0, truncated, user_input }));
    }

    /// Output of a process, SSH command, connection or serial port.
    pub fn stream_data(&self, stream: StreamId, data: impl AsRef<[u8]>) {
        self.deliver(RequestEvent::StreamData { stream, channel: StreamChannel::Stdout, data: data.as_ref().to_vec() });
    }

    pub fn stream_end(&self, stream: StreamId, end: StreamEnd) {
        if let Some(record) = self.host.state().streams.get_mut(&stream) {
            record.ended = true;
        }
        self.deliver(RequestEvent::StreamEnd { stream, end });
    }

    /// The host has room for what the plugin writes to `stream` again (after `full`).
    pub fn stream_writable(&self, stream: StreamId) {
        self.host.set_stream_full(stream, false);
        self.deliver(RequestEvent::StreamWritable(stream));
    }
}

/// `Args` from a JSON value, for [`Harness::run_command`] arguments.
pub fn json_args(value: &Value) -> String {
    Args::json(value).0
}

fn parse_http_url_host(url: &str) -> Result<String> {
    let rest = url
        .strip_prefix("http://")
        .or_else(|| url.strip_prefix("https://"))
        .ok_or_else(|| Error::new(ErrorCode::Invalid, format!("not an http or https URL: {url}")))?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host_port = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let raw_host = if let Some(inner) = host_port.strip_prefix('[') {
        inner.split_once(']').map(|(h, _)| h).ok_or_else(|| Error::new(ErrorCode::Invalid, format!("invalid URL: {url}")))?
    } else {
        host_port.split_once(':').map_or(host_port, |(h, _)| h)
    };
    let host = raw_host.trim().strip_suffix('.').unwrap_or(raw_host.trim()).to_ascii_lowercase();
    if host.is_empty() {
        return Err(Error::new(ErrorCode::Invalid, format!("not an http or https URL: {url}")));
    }
    Ok(host)
}

fn host_allowed(patterns: &[String], host: &str) -> bool {
    use std::net::{IpAddr, Ipv4Addr};

    fn canonical(ip: IpAddr) -> IpAddr {
        match ip {
            IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(IpAddr::V6(v6), IpAddr::V4),
            v4 => v4,
        }
    }
    fn public_v4(ip: Ipv4Addr) -> bool {
        let [a, b, c, _] = ip.octets();
        !(a == 0
            || a == 10
            || (a == 100 && (b & 0xc0) == 64)
            || a == 127
            || (a == 169 && b == 254)
            || (a == 172 && (b & 0xf0) == 16)
            || (a == 192 && b == 0 && (c == 0 || c == 2))
            || (a == 192 && b == 168)
            || (a == 198 && (b & 0xfe) == 18)
            || (a == 198 && b == 51 && c == 100)
            || (a == 203 && b == 0 && c == 113)
            || a >= 224)
    }
    fn public_ip(ip: IpAddr) -> bool {
        match canonical(ip) {
            IpAddr::V4(v4) => public_v4(v4),
            IpAddr::V6(v6) => {
                let [s0, s1, s2, s3, s4, s5, s6, s7] = v6.segments();
                if s0 == 0x0064 && s1 == 0xff9b && s2 == 0 && s3 == 0 && s4 == 0 && s5 == 0 {
                    return public_v4(Ipv4Addr::from(((s6 as u32) << 16) | (s7 as u32)));
                }
                if s0 == 0x2002 {
                    return public_v4(Ipv4Addr::from(((s1 as u32) << 16) | (s2 as u32)));
                }
                (s0 & 0xe000) == 0x2000
                    && !(s0 == 0x2001 && (s1 == 0x0db8 || (s1 == 0x0002 && s2 == 0) || s1 == 0 || (s1 & 0xfff0) == 0x0010))
            }
        }
    }

    let ip = host.parse::<IpAddr>().ok().map(canonical);
    let is_localhost = host == "localhost" || host.ends_with(".localhost");
    for raw in patterns {
        let p = raw.trim();
        if p == "*" {
            if let Some(ip) = ip {
                if public_ip(ip) {
                    return true;
                }
            } else if !is_localhost {
                return true;
            }
            continue;
        }
        if let (Some(ip), Some((addr, bits))) = (ip, p.split_once('/')) {
            if let (Ok(net), Ok(prefix)) = (addr.parse::<IpAddr>(), bits.parse::<u8>()) {
                let matched = match (canonical(net), ip) {
                    (IpAddr::V4(n), IpAddr::V4(h)) if prefix <= 32 => {
                        let mask = if prefix == 0 { 0 } else { !0u32 << (32 - prefix) };
                        (u32::from(h) & mask) == (u32::from(n) & mask)
                    }
                    (IpAddr::V6(n), IpAddr::V6(h)) if prefix <= 128 => {
                        let mask = if prefix == 0 { 0 } else { !0u128 << (128 - prefix) };
                        (u128::from(h) & mask) == (u128::from(n) & mask)
                    }
                    _ => false,
                };
                if matched {
                    return true;
                }
            }
            continue;
        }
        if let (Some(ip), Ok(exact)) = (ip, p.parse::<IpAddr>()) {
            if canonical(exact) == ip {
                return true;
            }
            continue;
        }
        if let Some(suffix) = p.strip_prefix("*.") {
            let dot = format!(".{}", suffix.trim_end_matches('.').to_ascii_lowercase());
            if host.len() > dot.len() && host.ends_with(&dot) {
                return true;
            }
            continue;
        }
        if p.trim_end_matches('.').eq_ignore_ascii_case(host) {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests;
