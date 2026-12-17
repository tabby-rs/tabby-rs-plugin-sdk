//! Panels: opening, closing and redrawing them. What they show comes from
//! [`Plugin::panel_render`](crate::Plugin::panel_render), built with [`crate::view`].

use serde_json::Value;

use crate::{PanelInstance, Result, host};
#[cfg_attr(not(target_arch = "wasm32"), allow(unused_imports))]
use crate::host::Host as _;

pub use crate::strings::{PanelAction, PanelPlace};

/// What the user did with an element of a panel.
#[derive(Debug, Clone, PartialEq)]
pub struct PanelEvent {
    pub action: PanelAction,
    /// The element's key.
    pub key: String,
    /// The value: an input's text (`change`, `submit`), a checkbox's or group's state (`toggle`,
    /// `expand`), the selected key (`select`), `{"column", "descending"}` (`sort`); `null` for
    /// `click` and `activate`.
    pub value: Value,
}

impl PanelEvent {
    pub fn value_str(&self) -> Option<&str> {
        self.value.as_str()
    }

    pub fn value_bool(&self) -> Option<bool> {
        self.value.as_bool()
    }
}

/// Opens panel `id` of the manifest with argument `arg` (JSON, given to `panel_open`): a new tab
/// for each call, the window's sidebar, or the settings section.
pub fn open(id: &str, arg: &str) -> Result<PanelInstance> {
    host::with(|h| h.panel_open(id, arg))
}

pub fn close(instance: PanelInstance) {
    host::with(|h| h.panel_close(instance))
}

/// Asks for `panel_render` again; at most 10 times a second, more are merged.
pub fn invalidate(instance: PanelInstance) -> Result<()> {
    host::with(|h| h.panel_invalidate(instance))
}

/// The title of a panel tab, unless the user renamed it.
pub fn set_title(instance: PanelInstance, title: &str) -> Result<()> {
    host::with(|h| h.panel_set_title(instance, title))
}
