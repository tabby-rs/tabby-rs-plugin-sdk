//! The export side: the [`Plugin`] instance, and the functions every export call goes through,
//! in a component (the Guest implementations of `wasm.rs`) and in tests (the harness of
//! `tabby-plugin-test`). Each call runs the plugin method, then the tasks it woke.

use std::any::Any;
use std::cell::RefCell;

use crate::events::{ConfigEvent, RequestEvent, ServerEvent, SessionEvent, SshEvent, TerminalEvent};
use crate::http_server::IncomingRequest;
use crate::panel::PanelEvent;
use crate::session_types::OpenRequest;
use crate::strings::{InputSource, MenuLocation, PanelPlace};
use crate::ui::{Args, CommandContext};
use crate::{PanelInstance, Plugin, SessionId, runtime};

thread_local! {
    static INSTANCE: RefCell<Option<&'static dyn Any>> = const { RefCell::new(None) };
}

/// The plugin instance, created with `P::default()` on first use and kept for the life of the
/// component instance.
pub fn plugin<P: Plugin>() -> &'static P {
    if let Some(plugin) = INSTANCE.with(|i| *i.borrow()) {
        return plugin.downcast_ref::<P>().expect("one plugin type per component");
    }
    enter_first();
    let plugin: &'static P = Box::leak(Box::new(P::default()));
    INSTANCE.with(|i| *i.borrow_mut() = Some(plugin));
    plugin
}

/// Forgets the plugin instance (tests starting over; the old one is leaked).
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn reset() {
    INSTANCE.with(|i| *i.borrow_mut() = None);
}

/// Logs panics before the trap, so the host's log says why the plugin crashed.
fn enter_first() {
    #[cfg(target_arch = "wasm32")]
    std::panic::set_hook(Box::new(|info| crate::log::error(format!("panic: {info}"))));
}

/// Runs `f` with the plugin, then the woken tasks.
fn call<P: Plugin, R>(f: impl FnOnce(&'static P) -> R) -> R {
    let result = f(plugin::<P>());
    runtime::run_until_stalled();
    result
}

pub fn start<P: Plugin>() {
    call::<P, _>(|p| p.start())
}

pub fn stop<P: Plugin>() {
    call::<P, _>(|p| p.stop())
}

pub fn run_command<P: Plugin>(id: String, args: String, context: CommandContext) -> Result<(), String> {
    call::<P, _>(|p| p.run_command(&id, Args(args), context))
}

pub fn menu_items<P: Plugin>(location: String, context: CommandContext) -> String {
    call::<P, _>(|p| crate::menu::to_json(&p.menu_items(MenuLocation::from(location.as_str()), context)))
}

pub fn panel_open<P: Plugin>(instance: PanelInstance, id: String, place: String, arg: String) {
    call::<P, _>(|p| p.panel_open(instance, &id, PanelPlace::from(place), Args(arg)))
}

pub fn panel_close<P: Plugin>(instance: PanelInstance) {
    call::<P, _>(|p| p.panel_close(instance))
}

pub fn panel_render<P: Plugin>(instance: PanelInstance) -> String {
    call::<P, _>(|p| p.panel_render(instance).to_json())
}

pub fn panel_event<P: Plugin>(instance: PanelInstance, action: String, key: String, value: String) {
    let value = serde_json::from_str(&value).unwrap_or(serde_json::Value::Null);
    call::<P, _>(|p| p.panel_event(instance, PanelEvent { action: action.into(), key, value }))
}

pub fn panel_item_menu<P: Plugin>(instance: PanelInstance, key: String) -> String {
    call::<P, _>(|p| crate::menu::to_json(&p.panel_item_menu(instance, &key)))
}

pub fn transform_output<P: Plugin>(session: SessionId, data: Vec<u8>) -> Vec<u8> {
    call::<P, _>(|p| p.transform_output(session, data))
}

pub fn transform_input<P: Plugin>(session: SessionId, data: Vec<u8>) -> Vec<u8> {
    call::<P, _>(|p| p.transform_input(session, data))
}

pub fn provide_profiles<P: Plugin>() -> String {
    call::<P, _>(|p| serde_json::to_string(&p.provide_profiles()).expect("profiles serialize"))
}

pub fn session_open<P: Plugin>(request: OpenRequest) -> Result<(), String> {
    call::<P, _>(|p| p.session_open(request))
}

pub fn session_input<P: Plugin>(session: SessionId, data: Vec<u8>, source: String) {
    call::<P, _>(|p| p.session_input(session, data, InputSource::from(source)))
}

pub fn session_resize<P: Plugin>(session: SessionId, columns: u32, rows: u32) {
    call::<P, _>(|p| p.session_resize(session, columns, rows))
}

pub fn session_cleared<P: Plugin>(session: SessionId) {
    call::<P, _>(|p| p.session_cleared(session))
}

pub fn session_close<P: Plugin>(session: SessionId) {
    call::<P, _>(|p| p.session_close(session))
}

pub fn config_event<P: Plugin>(event: ConfigEvent) {
    call::<P, _>(|p| match event {
        ConfigEvent::SettingsChanged => p.on_settings_changed(),
        ConfigEvent::ProfilesChanged => p.on_profiles_changed(),
        ConfigEvent::ThemeChanged => p.on_theme_changed(),
        ConfigEvent::LanguageChanged(language) => p.on_language_changed(&language),
    })
}

pub fn session_event<P: Plugin>(event: SessionEvent) {
    call::<P, _>(|p| match event {
        SessionEvent::Opened(info) => p.on_session_opened(info),
        SessionEvent::Closed(id) => p.on_session_closed(id),
        SessionEvent::Focused(id) => p.on_session_focused(id),
        SessionEvent::Blurred(id) => p.on_session_blurred(id),
        SessionEvent::Changed(info) => p.on_session_changed(info),
        SessionEvent::Resized { session, columns, rows } => p.on_session_resized(session, columns, rows),
        SessionEvent::Bell(id) => p.on_session_bell(id),
    })
}

pub fn terminal_event<P: Plugin>(event: TerminalEvent) {
    call::<P, _>(|p| match event {
        TerminalEvent::Output { session, chunks } => p.on_output(session, chunks),
        TerminalEvent::OutputDropped { session, bytes } => p.on_output_dropped(session, bytes),
        TerminalEvent::CommandStarted { session, command } => p.on_command_started(session, command),
        TerminalEvent::CommandFinished { session, command } => p.on_command_finished(session, command),
    })
}

pub fn ssh_event<P: Plugin>(event: SshEvent) {
    call::<P, _>(|p| match event {
        SshEvent::ForwardsChanged(session) => p.on_forwards_changed(session),
    })
}

/// Request results go to the futures and streams waiting for them, not to the plugin.
pub fn request_event<P: Plugin>(event: RequestEvent) {
    call::<P, _>(|_| runtime::deliver(event))
}

pub fn server_event<P: Plugin>(event: ServerEvent) {
    call::<P, _>(|p| match event {
        ServerEvent::HttpRequest(head) => p.on_http_request(IncomingRequest::new(head)),
        other => runtime::deliver_server(other),
    })
}
