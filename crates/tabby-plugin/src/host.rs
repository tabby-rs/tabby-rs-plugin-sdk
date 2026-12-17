//! The host interfaces as one trait: what the SDK's API calls. In a component it is the WIT
//! imports; on other targets a replaceable implementation, the mock host of `tabby-plugin-test`
//! ([`install`]).
//!
//! Each method is one function of `wit/host.wit` (`app.version` is [`Host::app_version`]) with
//! the SDK's types; requests answered later return their id, their results arrive as
//! [`RequestEvent`](crate::events::RequestEvent)s.

use crate::app::{Platform, Theme};
use crate::files::Location;
use crate::http_server::EndpointStatus;
use crate::i18n::Arg;
use crate::log::Level;
use crate::net::HttpRequest;
use crate::process::ProcessSpec;
use crate::profiles::ProfileChange;
use crate::serial::{PortInfo, SerialOptions};
use crate::sessions::{OpenOptions, Place, SessionInfo};
use crate::ssh::Forward;
use crate::terminal::{CommandRecord, Direction, JobChunk, Lines, TermSize};
use crate::ui::CommandCall;
use crate::{PanelInstance, RequestId, Result, SessionId, StreamId};

#[allow(missing_docs)]
pub trait Host {
    fn app_version(&self) -> String;
    fn app_platform(&self) -> Platform;
    fn app_language(&self) -> String;
    fn app_utc_offset(&self) -> i32;
    fn app_focused(&self) -> bool;
    fn app_theme(&self) -> Theme;
    fn app_keep_alive(&self, on: bool) -> Result<()>;

    fn config_get_settings(&self) -> String;
    fn config_set_settings(&self, json: &str) -> Result<()>;
    fn config_secret_get(&self, key: &str) -> Result<RequestId>;
    fn config_secret_set(&self, key: &str, value: Option<&str>) -> Result<RequestId>;

    fn ui_notify(&self, title: &str, body: &str, on_click: Option<&CommandCall>) -> Result<()>;
    fn ui_set_status_text(&self, id: &str, text: &str) -> Result<()>;
    fn ui_set_toolbar_button(&self, command: &str, title: Option<&str>, enabled: bool) -> Result<()>;
    fn ui_clipboard_read(&self) -> Result<RequestId>;
    fn ui_clipboard_write(&self, text: &str) -> Result<()>;
    fn ui_open_file(&self) -> Result<RequestId>;
    fn ui_save_file(&self, name: &str, data: &[u8], append: bool) -> Result<RequestId>;
    fn ui_open_url(&self, url: &str) -> Result<()>;

    fn panel_open(&self, id: &str, arg: &str) -> Result<PanelInstance>;
    fn panel_close(&self, instance: PanelInstance);
    fn panel_invalidate(&self, instance: PanelInstance) -> Result<()>;
    fn panel_set_title(&self, instance: PanelInstance, title: &str) -> Result<()>;

    fn sessions_list(&self) -> Vec<SessionInfo>;
    fn sessions_get(&self, id: SessionId) -> Result<SessionInfo>;
    fn sessions_open(&self, options: &OpenOptions) -> Result<RequestId>;
    fn sessions_focus(&self, id: SessionId) -> Result<()>;
    fn sessions_show(&self, id: SessionId) -> Result<()>;
    fn sessions_move_to(&self, id: SessionId, place: &Place) -> Result<()>;
    fn sessions_rename(&self, id: SessionId, title: &str) -> Result<()>;
    fn sessions_reconnect(&self, id: SessionId) -> Result<()>;
    fn sessions_close(&self, id: SessionId) -> Result<()>;
    fn sessions_reopen_closed(&self) -> Result<RequestId>;
    fn sessions_pick_profile(&self) -> Result<RequestId>;
    fn sessions_set_attention(&self, id: SessionId, on: bool) -> Result<()>;
    fn sessions_set_color_scheme(&self, id: SessionId, scheme: Option<&str>) -> Result<()>;

    fn terminal_read(&self, id: SessionId, first: Option<u64>, count: u32) -> Result<Lines>;
    fn terminal_selection(&self, id: SessionId) -> Result<Option<String>>;
    fn terminal_size(&self, id: SessionId) -> Result<TermSize>;
    fn terminal_observe(&self, id: SessionId, on: bool) -> Result<()>;
    fn terminal_write(&self, id: SessionId, data: &[u8]) -> Result<()>;
    fn terminal_commands(&self, id: SessionId, count: u32) -> Result<Vec<CommandRecord>>;
    fn terminal_integrate(&self, id: SessionId) -> Result<()>;
    fn terminal_run(&self, id: SessionId, command: &str) -> Result<RequestId>;
    fn terminal_job_read(&self, job: RequestId, offset: u64, max: u32) -> Result<JobChunk>;
    fn terminal_job_release(&self, job: RequestId);
    fn terminal_cancel(&self, job: RequestId) -> Result<()>;
    fn terminal_emit(&self, id: SessionId, direction: Direction, data: &[u8]) -> Result<()>;

    fn profiles_list(&self) -> Result<String>;
    fn profiles_get(&self, id: &str) -> Result<String>;
    fn profiles_apply(&self, changes: &[ProfileChange]) -> Result<Vec<String>>;
    fn profiles_provider_changed(&self) -> Result<()>;

    fn session_out_output(&self, session: SessionId, data: &[u8]) -> Result<()>;
    fn session_out_set_title(&self, session: SessionId, title: &str) -> Result<()>;
    fn session_out_end(&self, session: SessionId, message: Option<&str>);
    fn session_out_set_restore(&self, session: SessionId, options: &str) -> Result<()>;

    fn process_spawn(&self, spec: &ProcessSpec) -> Result<StreamId>;
    fn process_resize(&self, stream: StreamId, columns: u32, rows: u32) -> Result<()>;
    fn process_pipe(&self, stream: StreamId, session: SessionId) -> Result<()>;

    fn ssh_exec(&self, session: SessionId, spec: &ProcessSpec) -> Result<StreamId>;
    fn ssh_forwards(&self, session: SessionId) -> Result<Vec<Forward>>;
    fn ssh_forward_add(&self, session: SessionId, forward: &Forward) -> Result<RequestId>;
    fn ssh_forward_remove(&self, session: SessionId, forward: &Forward) -> Result<()>;

    fn serial_list_ports(&self) -> Result<Vec<PortInfo>>;
    fn serial_open(&self, port: &str, options: &SerialOptions) -> Result<StreamId>;

    fn streams_write(&self, stream: StreamId, data: &[u8]) -> Result<()>;
    fn streams_close_input(&self, stream: StreamId);
    fn streams_close(&self, stream: StreamId);

    fn files_list(&self, at: &Location, path: &str) -> Result<RequestId>;
    fn files_stat(&self, at: &Location, path: &str) -> Result<RequestId>;
    fn files_read(&self, at: &Location, path: &str, offset: u64, max: u32) -> Result<RequestId>;
    fn files_write(&self, at: &Location, path: &str, data: &[u8], append: bool) -> Result<RequestId>;
    fn files_mkdir(&self, at: &Location, path: &str) -> Result<RequestId>;
    fn files_rename(&self, at: &Location, from: &str, to: &str) -> Result<RequestId>;
    fn files_remove(&self, at: &Location, path: &str, recursive: bool) -> Result<RequestId>;
    fn files_transfer(&self, from: &Location, from_path: &str, to: &Location, to_path: &str) -> Result<RequestId>;
    fn files_cancel(&self, request: RequestId);

    fn net_fetch(&self, request: &HttpRequest) -> Result<RequestId>;
    fn net_cancel(&self, request: RequestId);
    fn net_connect(&self, host: &str, port: u16, tls: bool) -> Result<StreamId>;

    fn http_server_respond(&self, request: RequestId, status: u16, headers: &[(String, String)]) -> Result<()>;
    fn http_server_body(&self, request: RequestId, data: &[u8]) -> Result<()>;
    fn http_server_finish(&self, request: RequestId) -> Result<()>;
    fn http_server_status(&self, endpoint: &str) -> Result<EndpointStatus>;

    fn timers_set(&self, delay_ms: u32, repeat: bool) -> Result<RequestId>;
    fn timers_clear(&self, id: RequestId);
    fn timers_yield_now(&self) -> RequestId;

    fn log_write(&self, level: Level, message: &str);

    fn events_subscribe(&self, kinds: &[String]) -> Result<()>;
    fn events_unsubscribe(&self, kinds: &[String]);

    fn i18n_translate(&self, msgid: &str, args: &[(String, Arg)], context: Option<&str>) -> String;
}

/// Calls the host. In a component the calls are static, so the component imports only the host
/// functions the plugin uses (what `tabby-plugin check` compares with the capabilities).
#[cfg(target_arch = "wasm32")]
pub(crate) fn with<R>(f: impl FnOnce(&crate::wasm::WasmHost) -> R) -> R {
    f(&crate::wasm::WasmHost)
}

/// Like [`with`]; the component always has its host.
#[cfg(target_arch = "wasm32")]
pub(crate) fn try_with<R>(f: impl FnOnce(&crate::wasm::WasmHost) -> R) -> Option<R> {
    Some(f(&crate::wasm::WasmHost))
}

#[cfg(not(target_arch = "wasm32"))]
thread_local! {
    static HOST: std::cell::RefCell<Option<std::rc::Rc<dyn Host>>> = const { std::cell::RefCell::new(None) };
}

/// Makes `host` the host of this thread's plugin (outside a component: tests). Also forgets
/// the tasks, requests and plugin instance of an earlier one.
#[cfg(not(target_arch = "wasm32"))]
pub fn install(host: std::rc::Rc<dyn Host>) {
    crate::runtime::reset();
    crate::dispatch::reset();
    HOST.with(|h| *h.borrow_mut() = Some(host));
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn with<R>(f: impl FnOnce(&dyn Host) -> R) -> R {
    let host = HOST.with(|h| h.borrow().clone()).expect("no host: outside a component, tests install one (tabby-plugin-test)");
    f(&*host)
}

/// Like [`with`], but `None` while the thread's host is gone (a thread ending: dropping the
/// tasks and streams left, which must not call the host).
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn try_with<R>(f: impl FnOnce(&dyn Host) -> R) -> Option<R> {
    let host = HOST.try_with(|h| h.borrow().clone()).ok().flatten()?;
    Some(f(&*host))
}
