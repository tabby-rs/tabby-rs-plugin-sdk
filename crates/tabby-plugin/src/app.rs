//! The application.

use crate::strings::Os;
use crate::{Result, host};
#[cfg_attr(not(target_arch = "wasm32"), allow(unused_imports))]
use crate::host::Host as _;

/// The system the application runs on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Platform {
    pub os: Os,
    /// `x86_64`, `aarch64`, …
    pub arch: String,
    /// The user's home folder.
    pub home: String,
}

/// The interface theme.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Theme {
    pub dark: bool,
    /// `#rrggbb`.
    pub accent: String,
}

/// The application's version.
pub fn version() -> String {
    host::with(|h| h.app_version())
}

pub fn platform() -> Platform {
    host::with(|h| h.app_platform())
}

/// The interface language code (`en-US`, `zh-CN`, …).
pub fn language() -> String {
    host::with(|h| h.app_language())
}

/// Seconds east of UTC of the local time zone now (the WASI clock is UTC).
pub fn utc_offset() -> i32 {
    host::with(|h| h.app_utc_offset())
}

/// Whether a window of the application is in the foreground.
pub fn focused() -> bool {
    host::with(|h| h.app_focused())
}

pub fn theme() -> Theme {
    host::with(|h| h.app_theme())
}

/// Capability `background`: keeps the application running after its last window closes, while
/// the user allows it in the plugin's settings.
pub fn keep_alive(on: bool) -> Result<()> {
    host::with(|h| h.app_keep_alive(on))
}
