//! The application log: lines marked with the plugin id, at most 100 a
//! second.

use crate::host;
#[cfg_attr(not(target_arch = "wasm32"), allow(unused_imports))]
use crate::host::Host as _;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Level {
    Trace,
    Debug,
    Info,
    Warn,
    Error,
}

pub fn write(level: Level, message: &str) {
    host::with(|h| h.log_write(level, message))
}

pub fn trace(message: impl AsRef<str>) {
    write(Level::Trace, message.as_ref())
}

pub fn debug(message: impl AsRef<str>) {
    write(Level::Debug, message.as_ref())
}

pub fn info(message: impl AsRef<str>) {
    write(Level::Info, message.as_ref())
}

pub fn warn(message: impl AsRef<str>) {
    write(Level::Warn, message.as_ref())
}

pub fn error(message: impl AsRef<str>) {
    write(Level::Error, message.as_ref())
}
