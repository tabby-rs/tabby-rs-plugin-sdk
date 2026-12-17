//! The SDK for Tabby RS plugins (plugin API 1.0).
//!
//! A plugin is a type implementing [`Plugin`], whose `impl` block has `#[tabby_plugin::plugin]`.
//! The trait's methods all have defaults; the attribute exports from the component only the WIT
//! interfaces of the methods written (plus `request-events`, through which the SDK resolves the
//! futures of host requests), and checks them against `plugin.toml`.
//!
//! ```ignore
//! use tabby_plugin::prelude::*;
//!
//! #[derive(Default)]
//! struct Hello;
//!
//! #[tabby_plugin::plugin]
//! impl Plugin for Hello {
//!     fn run_command(&'static self, id: &str, _args: Args, _context: CommandContext) -> Result<(), String> {
//!         match id {
//!             "greet" => {
//!                 spawn(async {
//!                     let text = clipboard::read().await.unwrap_or_default();
//!                     let _ = ui::notify(&t!("Hello"), &text);
//!                 });
//!                 Ok(())
//!             }
//!             other => Err(format!("unknown command {other}")),
//!         }
//!     }
//! }
//! ```
//!
//! - Host functions are grouped by interface: [`app`], [`config`],
//!   [`ui`], [`panel`], [`sessions`], [`terminal`], [`profiles`], [`session_types`], [`process`],
//!   [`ssh`], [`serial`], [`streams`], [`files`], [`net`], [`http_server`], [`timers`], [`log`],
//!   [`events`], [`i18n`].
//! - Requests answered later are `async`: [`spawn`] a task to await them. Calls return as soon as
//!   every task waits; tasks go on when the host delivers what they wait for.
//! - In a component the functions call the WIT imports; on other targets they call the host
//!   provided by `tabby-plugin-test`.

pub mod app;
pub mod config;
pub mod error;
pub mod events;
pub mod files;
#[doc(hidden)]
pub mod host;
pub mod http_server;
pub mod i18n;
pub mod log;
pub mod menu;
pub mod net;
pub mod panel;
pub mod process;
pub mod profiles;
pub mod serial;
pub mod session_types;
pub mod sessions;
pub mod ssh;
pub mod streams;
pub mod strings;
pub mod terminal;
pub mod timers;
pub mod tui;
pub mod ui;
pub mod view;

#[doc(hidden)]
pub mod dispatch;
mod runtime;
#[cfg(target_arch = "wasm32")]
mod wasm;

pub use config::Settings;
pub use error::{Error, ErrorCode, Result};
#[doc(hidden)]
pub use runtime::pending_tasks;
pub use runtime::{spawn, yield_now};
pub use tabby_plugin_macros::{Settings, plugin};
pub use ui::clipboard;

/// A session (terminal or background session), unique while the application runs.
pub type SessionId = u64;
/// A request answered later; one counter per plugin.
pub type RequestId = u32;
/// A process, TCP or serial stream.
pub type StreamId = u32;
/// An open panel.
pub type PanelInstance = u32;

use http_server::IncomingRequest;
use menu::MenuItem;
use panel::PanelEvent;
use profiles::Profile;
use session_types::OpenRequest;
use sessions::SessionInfo;
use strings::{InputSource, MenuLocation, PanelPlace};
use terminal::{CommandRecord, OutputChunk};
use ui::{Args, CommandContext};
use view::View;

/// A plugin. One instance is made with `Default` when the host first calls the plugin; methods
/// can declare `&self`; a spawned task that needs the instance can use [`Plugin::instance`].
/// Each method group is an export of the component
/// (`#[tabby_plugin::plugin]` exports the groups whose methods the `impl` block writes):
///
/// | Methods | Export | Manifest |
/// |---|---|---|
/// | `start`, `stop` | `lifecycle` | — |
/// | `run_command` | `commands` | `contributes.commands` |
/// | `menu_items` | `menus` | — |
/// | `panel_*` | `panels` | `contributes.panels` |
/// | `transform_output` | `output-transform` | capability `terminal-transform` |
/// | `transform_input` | `input-transform` | capability `terminal-transform` |
/// | `provide_profiles` | `profile-provider` | capability `profiles-write` |
/// | `session_*` | `session-types` | `contributes.session_types` |
/// | `on_settings_changed`, `on_profiles_changed`, `on_theme_changed`, `on_language_changed` | `config-events` | `events` |
/// | `on_session_*` | `session-events` | `events` |
/// | `on_output`, `on_output_dropped`, `on_command_started`, `on_command_finished` | `terminal-events` | `observe`, `events` |
/// | `on_forwards_changed` | `ssh-events` | `events` |
/// | `on_http_request` | `server-events` | `contributes.http_endpoints` |
#[allow(unused_variables)]
pub trait Plugin: Default + 'static {
    /// The current plugin instance, for use in tasks spawned by a plugin callback.
    fn instance() -> &'static Self {
        dispatch::plugin::<Self>()
    }

    /// Right after the instance is created.
    fn start(&'static self) {}
    /// Before the plugin is disabled, uninstalled, upgraded or the application quits; at most
    /// 500 ms. Not called after a crash.
    fn stop(&'static self) {}

    /// Runs command `id` of `contributes.commands` (without the plugin id); an error is shown as
    /// a notification.
    fn run_command(&'static self, id: &str, args: Args, context: CommandContext) -> std::result::Result<(), String> {
        Err(format!("unknown command {id}"))
    }

    /// Menu items at `location` (terminal and tab context menus, toolbar buttons with `menu`).
    fn menu_items(&'static self, location: MenuLocation, context: CommandContext) -> Vec<MenuItem> {
        Vec::new()
    }

    /// Panel `id` of `contributes.panels` opened as `instance`; `panel_render` follows.
    fn panel_open(&'static self, instance: PanelInstance, id: &str, place: PanelPlace, arg: Args) {}
    fn panel_close(&'static self, instance: PanelInstance) {}
    /// What the panel shows.
    fn panel_render(&'static self, instance: PanelInstance) -> View {
        View::column()
    }
    fn panel_event(&'static self, instance: PanelInstance, event: PanelEvent) {}
    /// The context menu of a list item or table row.
    fn panel_item_menu(&'static self, instance: PanelInstance, key: &str) -> Vec<MenuItem> {
        Vec::new()
    }

    /// Middleware: rewrites a session's output on its way to the screen (`from-session`).
    /// Called on the session thread: keep it short.
    fn transform_output(&'static self, session: SessionId, data: Vec<u8>) -> Vec<u8> {
        data
    }
    /// Middleware: rewrites input on its way to the session (`from-terminal`).
    fn transform_input(&'static self, session: SessionId, data: Vec<u8>) -> Vec<u8> {
        data
    }

    /// Profiles of the moment (running containers …), not saved; asked for when the profile
    /// list opens and after [`profiles::provider_changed`].
    fn provide_profiles(&'static self) -> Vec<Profile> {
        Vec::new()
    }

    /// Opens a session of one of the plugin's session types; an error is shown in the terminal
    /// and ends the session.
    fn session_open(&'static self, request: OpenRequest) -> std::result::Result<(), String> {
        Err(format!("unknown session type {}", request.type_id))
    }
    fn session_input(&'static self, session: SessionId, data: Vec<u8>, source: InputSource) {}
    fn session_resize(&'static self, session: SessionId, columns: u32, rows: u32) {}
    /// The user cleared the terminal.
    fn session_cleared(&'static self, session: SessionId) {}
    /// The user disconnected or closed the tab.
    fn session_close(&'static self, session: SessionId) {}

    fn on_settings_changed(&'static self) {}
    fn on_profiles_changed(&'static self) {}
    fn on_theme_changed(&'static self) {}
    fn on_language_changed(&'static self, language: &str) {}

    fn on_session_opened(&'static self, session: SessionInfo) {}
    fn on_session_closed(&'static self, session: SessionId) {}
    fn on_session_focused(&'static self, session: SessionId) {}
    fn on_session_blurred(&'static self, session: SessionId) {}
    /// Title, connection, cwd, shell state or job changed.
    fn on_session_changed(&'static self, session: SessionInfo) {}
    fn on_session_resized(&'static self, session: SessionId, columns: u32, rows: u32) {}
    fn on_session_bell(&'static self, session: SessionId) {}

    /// Raw output of an observed session, before the plugins' middleware.
    fn on_output(&'static self, session: SessionId, chunks: Vec<OutputChunk>) {}
    fn on_output_dropped(&'static self, session: SessionId, bytes: u64) {}
    fn on_command_started(&'static self, session: SessionId, command: CommandRecord) {}
    fn on_command_finished(&'static self, session: SessionId, command: CommandRecord) {}

    fn on_forwards_changed(&'static self, session: SessionId) {}

    /// A request to one of the plugin's HTTP endpoints; [`spawn`] a task to read and answer it.
    fn on_http_request(&'static self, request: IncomingRequest) {}

    /// The exports `#[tabby_plugin::plugin]` gave the component, by WIT interface name.
    #[doc(hidden)]
    fn __exports() -> &'static [&'static str] {
        &[]
    }
}

/// What most plugins use.
pub mod prelude {
    pub use crate::events::{ConfigEvent, SessionEvent, TerminalEvent};
    pub use crate::http_server::IncomingRequest;
    pub use crate::menu::MenuItem;
    pub use crate::panel::PanelEvent;
    pub use crate::sessions::SessionInfo;
    pub use crate::strings::*;
    pub use crate::ui::{Args, CommandContext, clipboard};
    pub use crate::view::{Space, Tone, View};
    pub use crate::{
        Error, ErrorCode, PanelInstance, Plugin, RequestId, SessionId, Settings, StreamId, app, config, events, files, http_server, log, msgid,
        net, panel, process, profiles, serial, session_types, sessions, spawn, ssh, streams, t, terminal, timers, tui, ui, view, yield_now,
    };
}

#[doc(hidden)]
pub mod __private {
    pub use serde;
    pub use serde_json;

    #[cfg(target_arch = "wasm32")]
    pub use crate::wasm::{Exports, bindings};
}
