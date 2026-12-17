//! The plugin's session types: terminals whose bytes the plugin
//! provides. The host calls [`Plugin::session_open`](crate::Plugin::session_open) and the other
//! `session_*` methods; the plugin writes with [`output`] or [`write`].

use serde_json::Value;

use crate::runtime::Key;
use crate::strings::OpenReason;
use crate::{Result, SessionId, host};
#[cfg_attr(not(target_arch = "wasm32"), allow(unused_imports))]
use crate::host::Host as _;

/// A session of one of the plugin's session types to open.
#[derive(Debug, Clone, PartialEq)]
pub struct OpenRequest {
    pub session: SessionId,
    /// Stable across restarts.
    pub key: String,
    /// The `id` in `contributes.session_types`.
    pub type_id: String,
    /// The profile's fields with defaults and secrets, or what [`set_restore`] saved.
    pub options: Value,
    pub columns: u32,
    pub rows: u32,
    pub reason: OpenReason,
}

impl OpenRequest {
    /// Option `name` as text.
    pub fn option_str(&self, name: &str) -> Option<&str> {
        self.options.get(name)?.as_str()
    }

    /// The options as `T`.
    pub fn options_as<T: serde::de::DeserializeOwned>(&self) -> std::result::Result<T, String> {
        serde_json::from_value(self.options.clone()).map_err(|e| format!("invalid options: {e}"))
    }
}

/// Writes to the session's terminal; fails with `full` while 8 MiB wait unread (see [`write`]).
pub fn output(session: SessionId, data: impl AsRef<[u8]>) -> Result<()> {
    host::with(|h| h.session_out_output(session, data.as_ref()))
}

/// Writes in blocks, waiting while the terminal is full. Returns `closed` if the session ends.
pub async fn write(session: SessionId, data: impl AsRef<[u8]>) -> Result<()> {
    let data = data.as_ref();
    if data.is_empty() {
        return output(session, data);
    }
    for chunk in data.chunks(1 << 20) {
        crate::runtime::write_when_writable(Key::SessionWritable(session), || output(session, chunk)).await?;
    }
    Ok(())
}

/// The tab's title (the plugin mark stays).
pub fn set_title(session: SessionId, title: &str) -> Result<()> {
    host::with(|h| h.session_out_set_title(session, title))
}

/// Ends the session; the terminal shows `message`.
pub fn end(session: SessionId, message: Option<&str>) {
    host::with(|h| h.session_out_end(session, message))
}

/// The options `open` gets when the session is restored or reconnected (as JSON).
pub fn set_restore(session: SessionId, options: &impl serde::Serialize) -> Result<()> {
    let json = serde_json::to_string(options).expect("serializable options");
    host::with(|h| h.session_out_set_restore(session, &json))
}
