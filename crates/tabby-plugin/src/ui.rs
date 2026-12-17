//! Commands, status bar, toolbar, notifications, dialogs and links.

use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::events::RequestEvent;
use crate::runtime::{Delivered, Key, Next, SlotRef};
use crate::strings::CommandSource;
use crate::{Error, ErrorCode, Result, SessionId, host};
#[cfg_attr(not(target_arch = "wasm32"), allow(unused_imports))]
use crate::host::Host as _;

/// Where a command was run from (`command-context`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandContext {
    pub window: Option<u64>,
    pub tab: Option<u64>,
    /// The focused terminal of the tab.
    pub session: Option<SessionId>,
    /// Text selected in that terminal; only with capability `terminal-read`.
    pub selection: Option<String>,
    pub source: CommandSource,
}

impl Default for CommandContext {
    fn default() -> Self {
        Self { window: None, tab: None, session: None, selection: None, source: CommandSource::Palette }
    }
}

/// The JSON arguments of a command (menu items, toolbar buttons and notifications may give
/// some); empty text when there are none.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Args(pub String);

impl Args {
    pub fn is_empty(&self) -> bool {
        self.0.trim().is_empty()
    }

    /// The arguments as JSON; `null` without any or when they do not parse.
    pub fn value(&self) -> Value {
        serde_json::from_str(&self.0).unwrap_or(Value::Null)
    }

    /// The arguments as `T`.
    pub fn parse<T: DeserializeOwned>(&self) -> std::result::Result<T, String> {
        serde_json::from_str(if self.is_empty() { "null" } else { &self.0 }).map_err(|e| format!("invalid arguments: {e}"))
    }

    /// Arguments of `value` serialized.
    pub fn json(value: &impl serde::Serialize) -> Self {
        Args(serde_json::to_string(value).expect("serializable arguments"))
    }
}

impl From<&str> for Args {
    fn from(json: &str) -> Self {
        Args(json.to_string())
    }
}

/// A command of the plugin with its arguments: what a notification runs when clicked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandCall {
    /// The `id` in `contributes.commands`.
    pub command: String,
    pub args: Args,
}

impl CommandCall {
    pub fn new(command: impl Into<String>) -> Self {
        Self { command: command.into(), args: Args::default() }
    }

    pub fn args(mut self, args: impl Into<Args>) -> Self {
        self.args = args.into();
        self
    }
}

/// Capability `notify`: a desktop notification, at most 5 a second.
pub fn notify(title: &str, body: &str) -> Result<()> {
    host::with(|h| h.ui_notify(title, body, None))
}

/// Capability `notify`: a notification that runs `on_click` when clicked (`source` is
/// [`CommandSource::Notification`]).
pub fn notify_with_action(title: &str, body: &str, on_click: &CommandCall) -> Result<()> {
    host::with(|h| h.ui_notify(title, body, Some(on_click)))
}

/// The text of status bar item `id` of the manifest.
pub fn set_status_text(id: &str, text: &str) -> Result<()> {
    host::with(|h| h.ui_set_status_text(id, text))
}

/// The title (`None`: the manifest's) and enabled state of the toolbar buttons running `command`.
pub fn set_toolbar_button(command: &str, title: Option<&str>, enabled: bool) -> Result<()> {
    host::with(|h| h.ui_set_toolbar_button(command, title, enabled))
}

/// A file the user chose.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenedFile {
    pub name: String,
    pub data: Vec<u8>,
}

/// Asks the user for a file and reads it (at most 8 MiB); [`ErrorCode::Cancelled`] when the
/// user cancels.
pub async fn open_file() -> Result<OpenedFile> {
    let id = host::with(|h| h.ui_open_file())?;
    let pick = |e: &Delivered| match e {
        Delivered::Request(RequestEvent::FileOpened { result, .. }) => Some(result.clone()),
        _ => None,
    };
    result_of(id, pick).await
}

/// Asks the user where to write `data` (with `append`, a file to append to); returns the
/// file's name.
pub async fn save_file(name: &str, data: &[u8], append: bool) -> Result<String> {
    let id = host::with(|h| h.ui_save_file(name, data, append))?;
    let pick = |e: &Delivered| match e {
        Delivered::Request(RequestEvent::FileSaved { result, .. }) => Some(result.clone()),
        _ => None,
    };
    result_of(id, pick).await
}

/// Opens an http or https URL in the browser; only while handling a user action (a command, a
/// menu item, a panel event, a notification click), [`ErrorCode::Denied`] otherwise.
pub fn open_url(url: &str) -> Result<()> {
    host::with(|h| h.ui_open_url(url))
}

/// The result `pick` takes from the events of request `id`.
pub(crate) async fn result_of<T>(id: crate::RequestId, pick: impl FnMut(&Delivered) -> Option<Result<T>> + Unpin) -> Result<T> {
    let slot = SlotRef::open(Key::Request(id));
    Next { slot, pick }.await.unwrap_or_else(|| Err(Error::new(ErrorCode::Failed, "the request ended without a result")))
}

/// The clipboard.
pub mod clipboard {
    use super::*;

    /// Capability `clipboard-read`: the clipboard's text.
    pub async fn read() -> Result<String> {
        let id = host::with(|h| h.ui_clipboard_read())?;
        let pick = |e: &Delivered| match e {
            Delivered::Request(RequestEvent::Clipboard { result, .. }) => Some(result.clone()),
            _ => None,
        };
        result_of(id, pick).await
    }

    /// Capability `clipboard-write`.
    pub fn write(text: &str) -> Result<()> {
        host::with(|h| h.ui_clipboard_write(text))
    }
}
