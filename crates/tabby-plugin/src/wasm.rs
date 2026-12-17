//! The component side: the WIT bindings, the host functions through the imports ([`WasmHost`]),
//! and the exports' Guest implementations ([`Exports`]), which convert to the SDK's types and go
//! through [`crate::dispatch`].
//!
//! The bindings are generated for world `plugin` with every export, but the world's `export!`
//! macro is not used: the plugin's `#[tabby_plugin::plugin]` invokes only the per-interface
//! export macros of the interfaces it implements, and embeds the WIT world of those (the
//! component type custom section), so the component exports only them. This crate's own custom
//! section describes the imports only (`pub_export_macro`).

use std::marker::PhantomData;

use crate::app::{Platform, Theme};
use crate::events::{ConfigEvent, RequestEvent, ServerEvent, SessionEvent, SshEvent, TerminalEvent};
use crate::files::{DirEntry, FileOutput, FileStat, Location};
use crate::host::Host;
use crate::http_server::{EndpointStatus, HttpRequestHead};
use crate::i18n::Arg;
use crate::log::Level;
use crate::net::HttpRequest;
use crate::process::ProcessSpec;
use crate::profiles::ProfileChange;
use crate::serial::{PortInfo, SerialOptions};
use crate::session_types::OpenRequest;
use crate::sessions::{JobInfo, OpenOptions, OpenState, OpenTarget, Place, SessionInfo};
use crate::ssh::Forward;
use crate::streams::{StreamChannel, StreamEnd};
use crate::terminal::{CommandRecord, Direction, JobChunk, JobFinished, Lines, OutputChunk, TermSize};
use crate::ui::{CommandCall, CommandContext, OpenedFile};
use crate::{Error, PanelInstance, Plugin, RequestId, Result, SessionId, StreamId, dispatch};

#[doc(hidden)]
pub mod bindings {
    tabby_plugin_macros::guest_bindings!();
}

use bindings::exports::tabby::plugin as ex;
use bindings::tabby::plugin as im;

fn error(e: im::types::Error) -> Error {
    Error::new(e.code, e.message)
}

fn res<T>(r: std::result::Result<T, im::types::Error>) -> Result<T> {
    r.map_err(error)
}

fn context(c: im::types::CommandContext) -> CommandContext {
    CommandContext { window: c.window, tab: c.tab, session: c.session, selection: c.selection, source: c.source.into() }
}

fn session_info(s: im::types::SessionInfo) -> SessionInfo {
    SessionInfo {
        id: s.id,
        key: s.key,
        title: s.title,
        kind: s.kind.into(),
        profile_id: s.profile_id,
        profile_name: s.profile_name,
        host: s.host,
        user: s.user,
        os: s.os,
        cwd: s.cwd,
        cwd_host: s.cwd_host,
        shell: s.shell.into(),
        job: s.job.map(|j| JobInfo { job: j.job, plugin: j.plugin, command: j.command, started_ms: j.started_ms }),
        connected: s.connected,
        focused: s.focused,
        visible: s.visible,
        background_owner: s.background_owner,
        window: s.window,
        tab: s.tab,
        columns: s.columns,
        rows: s.rows,
    }
}

fn command_record(c: im::terminal::CommandRecord) -> CommandRecord {
    CommandRecord {
        id: c.id,
        command: c.command,
        cwd: c.cwd,
        exit: c.exit,
        started_ms: c.started_ms,
        finished_ms: c.finished_ms,
        output_first: c.output_first,
        output_last: c.output_last,
        by: c.by,
    }
}

fn forward_from(f: im::types::Forward) -> Forward {
    Forward { kind: f.kind.into(), bind_host: f.bind_host, bind_port: f.bind_port, target_host: f.target_host, target_port: f.target_port }
}

fn forward_to(f: &Forward) -> im::types::Forward {
    im::types::Forward {
        kind: f.kind.as_str().to_string(),
        bind_host: f.bind_host.clone(),
        bind_port: f.bind_port,
        target_host: f.target_host.clone(),
        target_port: f.target_port,
    }
}

fn file_stat(s: im::types::FileStat) -> FileStat {
    FileStat { kind: s.kind.into(), size: s.size, modified_ms: s.modified_ms, permissions: s.permissions }
}

fn place(p: &Place) -> im::sessions::Place {
    let place = im::sessions::Place::new(p.kind.as_str());
    if let Some(session) = p.next_to {
        place.next_to(session);
    }
    if let Some(ratio) = p.ratio {
        place.ratio(ratio);
    }
    place
}

fn process_spec(spec: &ProcessSpec) -> im::process::ProcessSpec {
    let s = im::process::ProcessSpec::new(&spec.program);
    if !spec.args.is_empty() {
        s.args(&spec.args);
    }
    for (name, value) in &spec.env {
        s.env(name, value);
    }
    if let Some(cwd) = &spec.cwd {
        s.cwd(cwd);
    }
    if let Some((columns, rows)) = spec.pty {
        s.pty(columns, rows);
    }
    s
}

fn location(at: &Location) -> im::files::Location {
    match at {
        Location::Local => im::files::Location::local(),
        Location::Sftp(session) => im::files::Location::sftp(*session),
    }
}

/// The host of a component: the WIT imports.
pub(crate) struct WasmHost;

impl Host for WasmHost {
    fn app_version(&self) -> String {
        im::app::version()
    }
    fn app_platform(&self) -> Platform {
        let p = im::app::platform();
        Platform { os: p.os.into(), arch: p.arch, home: p.home }
    }
    fn app_language(&self) -> String {
        im::app::language()
    }
    fn app_utc_offset(&self) -> i32 {
        im::app::utc_offset()
    }
    fn app_focused(&self) -> bool {
        im::app::focused()
    }
    fn app_theme(&self) -> Theme {
        let t = im::app::theme();
        Theme { dark: t.dark, accent: t.accent }
    }
    fn app_keep_alive(&self, on: bool) -> Result<()> {
        res(im::app::keep_alive(on))
    }

    fn config_get_settings(&self) -> String {
        im::config::get_settings()
    }
    fn config_set_settings(&self, json: &str) -> Result<()> {
        res(im::config::set_settings(json))
    }
    fn config_secret_get(&self, key: &str) -> Result<RequestId> {
        res(im::config::secret_get(key))
    }
    fn config_secret_set(&self, key: &str, value: Option<&str>) -> Result<RequestId> {
        res(im::config::secret_set(key, value))
    }

    fn ui_notify(&self, title: &str, body: &str, on_click: Option<&CommandCall>) -> Result<()> {
        // Without arguments: JSON `null`, as the host takes only JSON.
        let args = |a: &crate::ui::Args| if a.is_empty() { "null".to_string() } else { a.0.clone() };
        let on_click = on_click.map(|c| im::types::CommandCall { command: c.command.clone(), args: args(&c.args) });
        res(im::ui::notify(title, body, on_click.as_ref()))
    }
    fn ui_set_status_text(&self, id: &str, text: &str) -> Result<()> {
        res(im::ui::set_status_text(id, text))
    }
    fn ui_set_toolbar_button(&self, command: &str, title: Option<&str>, enabled: bool) -> Result<()> {
        res(im::ui::set_toolbar_button(command, title, enabled))
    }
    fn ui_clipboard_read(&self) -> Result<RequestId> {
        res(im::ui::clipboard_read())
    }
    fn ui_clipboard_write(&self, text: &str) -> Result<()> {
        res(im::ui::clipboard_write(text))
    }
    fn ui_open_file(&self) -> Result<RequestId> {
        res(im::ui::open_file())
    }
    fn ui_save_file(&self, name: &str, data: &[u8], append: bool) -> Result<RequestId> {
        res(im::ui::save_file(name, data, append))
    }
    fn ui_open_url(&self, url: &str) -> Result<()> {
        res(im::ui::open_url(url))
    }

    fn panel_open(&self, id: &str, arg: &str) -> Result<PanelInstance> {
        res(im::panel::open(id, arg))
    }
    fn panel_close(&self, instance: PanelInstance) {
        im::panel::close(instance)
    }
    fn panel_invalidate(&self, instance: PanelInstance) -> Result<()> {
        res(im::panel::invalidate(instance))
    }
    fn panel_set_title(&self, instance: PanelInstance, title: &str) -> Result<()> {
        res(im::panel::set_title(instance, title))
    }

    fn sessions_list(&self) -> Vec<SessionInfo> {
        im::sessions::list().into_iter().map(session_info).collect()
    }
    fn sessions_get(&self, id: SessionId) -> Result<SessionInfo> {
        res(im::sessions::get(id)).map(session_info)
    }
    fn sessions_open(&self, options: &OpenOptions) -> Result<RequestId> {
        use im::sessions::OpenOptions as O;
        let o = match &options.target {
            OpenTarget::Profile(id) => O::profile(id),
            OpenTarget::QuickConnect(address) => O::quick_connect(address),
            OpenTarget::LocalShell(profile) => O::local_shell(profile.as_deref()),
            OpenTarget::ShellOn(session) => O::shell_on(*session),
            OpenTarget::SessionType { type_id, options } => O::session_type(type_id, options),
        };
        if let Some(p) = &options.place {
            o.place(place(p));
        }
        if let Some(on) = options.activate {
            o.activate(on);
        }
        if let Some(cwd) = &options.cwd {
            o.cwd(cwd);
        }
        res(im::sessions::open(o))
    }
    fn sessions_focus(&self, id: SessionId) -> Result<()> {
        res(im::sessions::focus(id))
    }
    fn sessions_show(&self, id: SessionId) -> Result<()> {
        res(im::sessions::show(id))
    }
    fn sessions_move_to(&self, id: SessionId, p: &Place) -> Result<()> {
        res(im::sessions::move_to(id, place(p)))
    }
    fn sessions_rename(&self, id: SessionId, title: &str) -> Result<()> {
        res(im::sessions::rename(id, title))
    }
    fn sessions_reconnect(&self, id: SessionId) -> Result<()> {
        res(im::sessions::reconnect(id))
    }
    fn sessions_close(&self, id: SessionId) -> Result<()> {
        res(im::sessions::close(id))
    }
    fn sessions_reopen_closed(&self) -> Result<RequestId> {
        res(im::sessions::reopen_closed())
    }
    fn sessions_pick_profile(&self) -> Result<RequestId> {
        res(im::sessions::pick_profile())
    }
    fn sessions_set_attention(&self, id: SessionId, on: bool) -> Result<()> {
        res(im::sessions::set_attention(id, on))
    }
    fn sessions_set_color_scheme(&self, id: SessionId, scheme: Option<&str>) -> Result<()> {
        res(im::sessions::set_color_scheme(id, scheme))
    }

    fn terminal_read(&self, id: SessionId, first: Option<u64>, count: u32) -> Result<Lines> {
        res(im::terminal::read(id, first, count)).map(|l| Lines { first: l.first, last: l.last, oldest: l.oldest, text: l.text })
    }
    fn terminal_selection(&self, id: SessionId) -> Result<Option<String>> {
        res(im::terminal::selection(id))
    }
    fn terminal_size(&self, id: SessionId) -> Result<TermSize> {
        res(im::terminal::size(id)).map(|s| TermSize {
            columns: s.columns,
            rows: s.rows,
            scrollback: s.scrollback,
            alternate_screen: s.alternate_screen,
            cursor_line: s.cursor_line,
            cursor_column: s.cursor_column,
        })
    }
    fn terminal_observe(&self, id: SessionId, on: bool) -> Result<()> {
        res(im::terminal::observe(id, on))
    }
    fn terminal_write(&self, id: SessionId, data: &[u8]) -> Result<()> {
        res(im::terminal::write(id, data))
    }
    fn terminal_commands(&self, id: SessionId, count: u32) -> Result<Vec<CommandRecord>> {
        res(im::terminal::commands(id, count)).map(|c| c.into_iter().map(command_record).collect())
    }
    fn terminal_integrate(&self, id: SessionId) -> Result<()> {
        res(im::terminal::integrate(id))
    }
    fn terminal_run(&self, id: SessionId, command: &str) -> Result<RequestId> {
        res(im::terminal::run(id, command))
    }
    fn terminal_job_read(&self, job: RequestId, offset: u64, max: u32) -> Result<JobChunk> {
        res(im::terminal::job_read(job, offset, max)).map(|c| JobChunk { text: c.text, next: c.next, dropped_before: c.dropped_before })
    }
    fn terminal_job_release(&self, job: RequestId) {
        im::terminal::job_release(job)
    }
    fn terminal_cancel(&self, job: RequestId) -> Result<()> {
        res(im::terminal::cancel(job))
    }
    fn terminal_emit(&self, id: SessionId, direction: Direction, data: &[u8]) -> Result<()> {
        let direction = match direction {
            Direction::ToTerminal => im::types::Direction::ToTerminal,
            Direction::ToSession => im::types::Direction::ToSession,
        };
        res(im::terminal::emit(id, direction, data))
    }

    fn profiles_list(&self) -> Result<String> {
        res(im::profiles::list())
    }
    fn profiles_get(&self, id: &str) -> Result<String> {
        res(im::profiles::get(id))
    }
    fn profiles_apply(&self, changes: &[ProfileChange]) -> Result<Vec<String>> {
        let changes: Vec<im::profiles::ProfileChange> = changes
            .iter()
            .map(|c| match c {
                ProfileChange::Upsert(json) => im::profiles::ProfileChange::Upsert(json.clone()),
                ProfileChange::Remove(id) => im::profiles::ProfileChange::Remove(id.clone()),
            })
            .collect();
        res(im::profiles::apply(&changes))
    }
    fn profiles_provider_changed(&self) -> Result<()> {
        res(im::profiles::provider_changed())
    }

    fn session_out_output(&self, session: SessionId, data: &[u8]) -> Result<()> {
        res(im::session_out::output(session, data))
    }
    fn session_out_set_title(&self, session: SessionId, title: &str) -> Result<()> {
        res(im::session_out::set_title(session, title))
    }
    fn session_out_end(&self, session: SessionId, message: Option<&str>) {
        im::session_out::end(session, message)
    }
    fn session_out_set_restore(&self, session: SessionId, options: &str) -> Result<()> {
        res(im::session_out::set_restore(session, options))
    }

    fn process_spawn(&self, spec: &ProcessSpec) -> Result<StreamId> {
        res(im::process::spawn(process_spec(spec)))
    }
    fn process_resize(&self, stream: StreamId, columns: u32, rows: u32) -> Result<()> {
        res(im::process::resize(stream, columns, rows))
    }
    fn process_pipe(&self, stream: StreamId, session: SessionId) -> Result<()> {
        res(im::process::pipe(stream, session))
    }

    fn ssh_exec(&self, session: SessionId, spec: &ProcessSpec) -> Result<StreamId> {
        res(im::ssh::exec(session, process_spec(spec)))
    }
    fn ssh_forwards(&self, session: SessionId) -> Result<Vec<Forward>> {
        res(im::ssh::forwards(session)).map(|f| f.into_iter().map(forward_from).collect())
    }
    fn ssh_forward_add(&self, session: SessionId, forward: &Forward) -> Result<RequestId> {
        res(im::ssh::forward_add(session, &forward_to(forward)))
    }
    fn ssh_forward_remove(&self, session: SessionId, forward: &Forward) -> Result<()> {
        res(im::ssh::forward_remove(session, &forward_to(forward)))
    }

    fn serial_list_ports(&self) -> Result<Vec<PortInfo>> {
        res(im::serial::list_ports())
            .map(|ports| ports.into_iter().map(|p| PortInfo { name: p.name, description: p.description, usb_vid: p.usb_vid, usb_pid: p.usb_pid }).collect())
    }
    fn serial_open(&self, port: &str, o: &SerialOptions) -> Result<StreamId> {
        let options = im::serial::SerialOptions {
            baud: o.baud,
            data_bits: o.data_bits,
            parity: o.parity.as_str().to_string(),
            stop_bits: o.stop_bits,
            flow: o.flow.as_str().to_string(),
        };
        res(im::serial::open(port, &options))
    }

    fn streams_write(&self, stream: StreamId, data: &[u8]) -> Result<()> {
        res(im::streams::write(stream, data))
    }
    fn streams_close_input(&self, stream: StreamId) {
        im::streams::close_input(stream)
    }
    fn streams_close(&self, stream: StreamId) {
        im::streams::close(stream)
    }

    fn files_list(&self, at: &Location, path: &str) -> Result<RequestId> {
        res(im::files::list(&location(at), path))
    }
    fn files_stat(&self, at: &Location, path: &str) -> Result<RequestId> {
        res(im::files::stat(&location(at), path))
    }
    fn files_read(&self, at: &Location, path: &str, offset: u64, max: u32) -> Result<RequestId> {
        res(im::files::read(&location(at), path, offset, max))
    }
    fn files_write(&self, at: &Location, path: &str, data: &[u8], append: bool) -> Result<RequestId> {
        res(im::files::write(&location(at), path, data, append))
    }
    fn files_mkdir(&self, at: &Location, path: &str) -> Result<RequestId> {
        res(im::files::mkdir(&location(at), path))
    }
    fn files_rename(&self, at: &Location, from: &str, to: &str) -> Result<RequestId> {
        res(im::files::rename(&location(at), from, to))
    }
    fn files_remove(&self, at: &Location, path: &str, recursive: bool) -> Result<RequestId> {
        res(im::files::remove(&location(at), path, recursive))
    }
    fn files_transfer(&self, from: &Location, from_path: &str, to: &Location, to_path: &str) -> Result<RequestId> {
        res(im::files::transfer(&location(from), from_path, &location(to), to_path))
    }
    fn files_cancel(&self, request: RequestId) {
        im::files::cancel(request)
    }

    fn net_fetch(&self, request: &HttpRequest) -> Result<RequestId> {
        let r = im::net::HttpRequest::new(&request.method, &request.url);
        for (name, value) in &request.headers {
            r.header(name, value);
        }
        if let Some(body) = &request.body {
            r.body(body);
        }
        if let Some((total, idle)) = request.timeout {
            r.timeout(total, idle);
        }
        res(im::net::fetch(r))
    }
    fn net_cancel(&self, request: RequestId) {
        im::net::cancel(request)
    }
    fn net_connect(&self, host: &str, port: u16, tls: bool) -> Result<StreamId> {
        res(im::net::connect(host, port, tls))
    }

    fn http_server_respond(&self, request: RequestId, status: u16, headers: &[(String, String)]) -> Result<()> {
        res(im::http_server::respond(request, status, headers))
    }
    fn http_server_body(&self, request: RequestId, data: &[u8]) -> Result<()> {
        res(im::http_server::body(request, data))
    }
    fn http_server_finish(&self, request: RequestId) -> Result<()> {
        res(im::http_server::finish(request))
    }
    fn http_server_status(&self, endpoint: &str) -> Result<EndpointStatus> {
        res(im::http_server::status(endpoint)).map(|s| EndpointStatus { listening: s.listening, addresses: s.addresses, port: s.port, error: s.error })
    }

    fn timers_set(&self, delay_ms: u32, repeat: bool) -> Result<RequestId> {
        res(im::timers::set(delay_ms, repeat))
    }
    fn timers_clear(&self, id: RequestId) {
        im::timers::clear(id)
    }
    fn timers_yield_now(&self) -> RequestId {
        im::timers::yield_now()
    }

    fn log_write(&self, level: Level, message: &str) {
        use im::types::LogLevel as L;
        let level = match level {
            Level::Trace => L::Trace,
            Level::Debug => L::Debug,
            Level::Info => L::Info,
            Level::Warn => L::Warn,
            Level::Error => L::Error,
        };
        im::log::write(level, message)
    }

    fn events_subscribe(&self, kinds: &[String]) -> Result<()> {
        res(im::events::subscribe(kinds))
    }
    fn events_unsubscribe(&self, kinds: &[String]) {
        im::events::unsubscribe(kinds)
    }

    fn i18n_translate(&self, msgid: &str, args: &[(String, Arg)], context: Option<&str>) -> String {
        let args: Vec<(String, im::types::MessageArg)> = args
            .iter()
            .map(|(name, value)| {
                let value = match value {
                    Arg::Text(text) => im::types::MessageArg::Text(text.clone()),
                    Arg::Number(n) => im::types::MessageArg::Number(*n),
                };
                (name.clone(), value)
            })
            .collect();
        im::i18n::translate(msgid, &args, context)
    }
}

/// The exports of plugin `P`: every Guest trait, each forwarding to [`dispatch`].
#[doc(hidden)]
pub struct Exports<P>(PhantomData<P>);

impl<P: Plugin> ex::lifecycle::Guest for Exports<P> {
    fn start() {
        dispatch::start::<P>()
    }
    fn stop() {
        dispatch::stop::<P>()
    }
}

impl<P: Plugin> ex::commands::Guest for Exports<P> {
    fn run(id: String, args: String, c: im::types::CommandContext) -> std::result::Result<(), String> {
        dispatch::run_command::<P>(id, args, context(c))
    }
}

impl<P: Plugin> ex::menus::Guest for Exports<P> {
    fn items(location: String, c: im::types::CommandContext) -> String {
        dispatch::menu_items::<P>(location, context(c))
    }
}

impl<P: Plugin> ex::panels::Guest for Exports<P> {
    fn open(instance: u32, id: String, place: String, arg: String) {
        dispatch::panel_open::<P>(instance, id, place, arg)
    }
    fn close(instance: u32) {
        dispatch::panel_close::<P>(instance)
    }
    fn render(instance: u32) -> String {
        dispatch::panel_render::<P>(instance)
    }
    fn on_event(instance: u32, event: ex::panels::PanelEvent) {
        dispatch::panel_event::<P>(instance, event.action, event.key, event.value)
    }
    fn item_menu(instance: u32, key: String) -> String {
        dispatch::panel_item_menu::<P>(instance, key)
    }
}

impl<P: Plugin> ex::output_transform::Guest for Exports<P> {
    fn from_session(session: u64, data: Vec<u8>) -> Vec<u8> {
        dispatch::transform_output::<P>(session, data)
    }
}

impl<P: Plugin> ex::input_transform::Guest for Exports<P> {
    fn from_terminal(session: u64, data: Vec<u8>) -> Vec<u8> {
        dispatch::transform_input::<P>(session, data)
    }
}

impl<P: Plugin> ex::profile_provider::Guest for Exports<P> {
    fn list() -> String {
        dispatch::provide_profiles::<P>()
    }
}

impl<P: Plugin> ex::session_types::Guest for Exports<P> {
    fn open(r: ex::session_types::OpenRequest) -> std::result::Result<(), String> {
        let options = serde_json::from_str(&r.options).unwrap_or(serde_json::Value::Null);
        dispatch::session_open::<P>(OpenRequest {
            session: r.session,
            key: r.key,
            type_id: r.type_id,
            options,
            columns: r.columns,
            rows: r.rows,
            reason: r.reason.into(),
        })
    }
    fn input(session: u64, data: Vec<u8>, source: String) {
        dispatch::session_input::<P>(session, data, source)
    }
    fn resize(session: u64, columns: u32, rows: u32) {
        dispatch::session_resize::<P>(session, columns, rows)
    }
    fn cleared(session: u64) {
        dispatch::session_cleared::<P>(session)
    }
    fn close(session: u64) {
        dispatch::session_close::<P>(session)
    }
}

impl<P: Plugin> ex::config_events::Guest for Exports<P> {
    fn on_event(event: ex::config_events::ConfigEvent) {
        use ex::config_events::ConfigEvent as E;
        dispatch::config_event::<P>(match event {
            E::SettingsChanged => ConfigEvent::SettingsChanged,
            E::ProfilesChanged => ConfigEvent::ProfilesChanged,
            E::ThemeChanged => ConfigEvent::ThemeChanged,
            E::LanguageChanged(language) => ConfigEvent::LanguageChanged(language),
        })
    }
}

impl<P: Plugin> ex::session_events::Guest for Exports<P> {
    fn on_event(event: ex::session_events::SessionEvent) {
        use ex::session_events::SessionEvent as E;
        dispatch::session_event::<P>(match event {
            E::Opened(info) => SessionEvent::Opened(session_info(info)),
            E::Closed(id) => SessionEvent::Closed(id),
            E::Focused(id) => SessionEvent::Focused(id),
            E::Blurred(id) => SessionEvent::Blurred(id),
            E::Changed(info) => SessionEvent::Changed(session_info(info)),
            E::Resized(r) => SessionEvent::Resized { session: r.session, columns: r.columns, rows: r.rows },
            E::Bell(id) => SessionEvent::Bell(id),
        })
    }
}

impl<P: Plugin> ex::terminal_events::Guest for Exports<P> {
    fn on_event(event: ex::terminal_events::TerminalEvent) {
        use ex::terminal_events::TerminalEvent as E;
        dispatch::terminal_event::<P>(match event {
            E::Output(o) => TerminalEvent::Output {
                session: o.session,
                chunks: o.chunks.into_iter().map(|c| OutputChunk { time_ms: c.time_ms, data: c.data }).collect(),
            },
            E::OutputDropped(d) => TerminalEvent::OutputDropped { session: d.session, bytes: d.bytes },
            E::CommandStarted(c) => TerminalEvent::CommandStarted { session: c.session, command: command_record(c.command) },
            E::CommandFinished(c) => TerminalEvent::CommandFinished { session: c.session, command: command_record(c.command) },
        })
    }
}

impl<P: Plugin> ex::ssh_events::Guest for Exports<P> {
    fn on_event(event: ex::ssh_events::SshEvent) {
        use ex::ssh_events::SshEvent as E;
        dispatch::ssh_event::<P>(match event {
            E::ForwardsChanged(session) => SshEvent::ForwardsChanged(session),
        })
    }
}

impl<P: Plugin> ex::request_events::Guest for Exports<P> {
    fn on_event(event: ex::request_events::RequestEvent) {
        use ex::request_events::{OpenState as S, RequestEvent as E};
        let event = match event {
            E::OpenResult(r) => RequestEvent::OpenResult {
                request: r.request,
                state: match r.state {
                    S::Opened(id) => OpenState::Opened(id),
                    S::WaitingForUser(id) => OpenState::WaitingForUser(id),
                    S::Failed(e) => OpenState::Failed(error(e)),
                },
            },
            E::ProfilePicked(p) => RequestEvent::ProfilePicked { request: p.request, profile: p.profile },
            E::FileOpened(f) => RequestEvent::FileOpened { request: f.request, result: res(f.result).map(|f| OpenedFile { name: f.name, data: f.data }) },
            E::FileSaved(t) => RequestEvent::FileSaved { request: t.request, result: res(t.result) },
            E::Clipboard(t) => RequestEvent::Clipboard { request: t.request, result: res(t.result) },
            E::Secret(s) => RequestEvent::Secret { request: s.request, result: res(s.result) },
            E::File(f) => {
                use im::types::FileOutput as O;
                let result = res(f.result).map(|o| match o {
                    O::Done => FileOutput::Done,
                    O::Stat(s) => FileOutput::Stat(file_stat(s)),
                    O::Entries(entries) => FileOutput::Entries(entries.into_iter().map(|e| DirEntry { name: e.name, stat: file_stat(e.stat) }).collect()),
                    O::Data(data) => FileOutput::Data(data),
                });
                RequestEvent::File { request: f.request, result }
            }
            E::TransferProgress(p) => RequestEvent::TransferProgress { request: p.request, done: p.done, total: p.total },
            E::Forward(f) => RequestEvent::Forward { request: f.request, result: res(f.result).map(forward_from) },
            E::HttpHead(h) => RequestEvent::HttpHead { request: h.request, status: h.status, headers: h.headers },
            E::HttpBody(b) => RequestEvent::HttpBody { request: b.request, data: b.data },
            E::HttpEnd(e) => RequestEvent::HttpEnd { request: e.request, result: res(e.result) },
            E::JobOutput(o) => RequestEvent::JobOutput { job: o.job, text: o.text, skipped: o.skipped },
            E::JobFinished(f) => RequestEvent::JobFinished(JobFinished {
                job: f.job,
                exit: f.exit,
                duration_ms: f.duration_ms,
                truncated: f.truncated,
                user_input: f.user_input,
            }),
            E::StreamData(d) => RequestEvent::StreamData {
                stream: d.stream,
                channel: match d.channel {
                    im::types::StreamChannel::Stdout => StreamChannel::Stdout,
                    im::types::StreamChannel::Stderr => StreamChannel::Stderr,
                },
                data: d.data,
            },
            E::StreamEnd(e) => RequestEvent::StreamEnd {
                stream: e.stream,
                end: match e.end {
                    im::types::StreamEnd::Closed => StreamEnd::Closed,
                    im::types::StreamEnd::Exited(code) => StreamEnd::Exited(code),
                    im::types::StreamEnd::Failed(e) => StreamEnd::Failed(error(e)),
                },
            },
            E::StreamWritable(stream) => RequestEvent::StreamWritable(stream),
            E::SessionWritable(session) => RequestEvent::SessionWritable(session),
            E::SessionOutputClosed(session) => RequestEvent::SessionOutputClosed(session),
            E::Timer(id) => RequestEvent::Timer(id),
        };
        dispatch::request_event::<P>(event)
    }
}

impl<P: Plugin> ex::server_events::Guest for Exports<P> {
    fn on_event(event: ex::server_events::ServerEvent) {
        use ex::server_events::ServerEvent as E;
        dispatch::server_event::<P>(match event {
            E::HttpRequest(r) => ServerEvent::HttpRequest(HttpRequestHead {
                request: r.request,
                endpoint: r.endpoint,
                method: r.method,
                target: r.target,
                headers: r.headers,
                peer: r.peer,
            }),
            E::HttpRequestBody(b) => ServerEvent::HttpRequestBody { request: b.request, data: b.data, last: b.last },
            E::HttpDisconnected(id) => ServerEvent::HttpDisconnected(id),
            E::HttpWritable(id) => ServerEvent::HttpWritable(id),
        })
    }
}
