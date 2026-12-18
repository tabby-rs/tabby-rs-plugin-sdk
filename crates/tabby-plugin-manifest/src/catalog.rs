//! What the API offers, by name as in `wit/` and `plugin.toml`: the interfaces a plugin may
//! export, the broadcast events and the interface receiving each, and the capability each host
//! function needs.

/// The WIT package of the API.
pub const PACKAGE: &str = "tabby:plugin";
/// The API version of the WIT package.
pub const WIT_VERSION: &str = "1.1.0";

/// The full name of interface `name` of the API: `tabby:plugin/commands@1.1.0`.
pub fn interface_name(name: &str) -> String {
    format!("{PACKAGE}/{name}@{WIT_VERSION}")
}

/// The short name of an interface of the API from its full name (any 1.x version), if it is one.
pub fn short_interface_name(full: &str) -> Option<&str> {
    let rest = full.strip_prefix(PACKAGE)?.strip_prefix('/')?;
    let (name, version) = rest.split_once('@')?;
    version.starts_with("1.").then_some(name)
}

/// The interfaces a plugin may export, in the order of `wit/worlds.wit`.
pub const EXPORTS: &[&str] = &[
    "lifecycle",
    "commands",
    "menus",
    "panels",
    "output-transform",
    "input-transform",
    "profile-provider",
    "session-types",
    "config-events",
    "session-events",
    "terminal-events",
    "ssh-events",
    "request-events",
    "server-events",
];

/// The middleware directions; a plugin with capability `terminal-transform` exports one of them
/// or both, and only the directions exported join the session pipeline.
pub const TRANSFORMS: &[&str] = &["output-transform", "input-transform"];

/// The interfaces the host provides, in the order of `wit/worlds.wit`.
pub const IMPORTS: &[&str] = &[
    "types",
    "app",
    "config",
    "ui",
    "panel",
    "sessions",
    "terminal",
    "profiles",
    "session-out",
    "process",
    "ssh",
    "serial",
    "streams",
    "files",
    "net",
    "http-server",
    "timers",
    "log",
    "events",
    "i18n",
];

/// The events a plugin declares in `events`, with the interface receiving them.
pub const EVENTS: &[(&str, &str)] = &[
    ("settings-changed", "config-events"),
    ("profiles-changed", "config-events"),
    ("theme-changed", "config-events"),
    ("language-changed", "config-events"),
    ("session-opened", "session-events"),
    ("session-closed", "session-events"),
    ("session-focused", "session-events"),
    ("session-blurred", "session-events"),
    ("session-changed", "session-events"),
    ("session-resized", "session-events"),
    ("session-bell", "session-events"),
    ("command-started", "terminal-events"),
    ("command-finished", "terminal-events"),
    ("forwards-changed", "ssh-events"),
];

/// The interface receiving event `kind`, if it is one plugins declare.
pub fn event_interface(kind: &str) -> Option<&'static str> {
    EVENTS.iter().find(|(k, _)| *k == kind).map(|(_, i)| *i)
}

/// The capabilities of the plugin API reference 12.2.
pub const CAPABILITIES: &[&str] = &[
    "notify",
    "clipboard-read",
    "clipboard-write",
    "sessions",
    "profiles",
    "profiles-write",
    "terminal-read",
    "terminal-write",
    "terminal-transform",
    "process",
    "ssh-exec",
    "ssh-forward",
    "serial",
    "files",
    "sftp",
    "network",
    "http-server",
    "storage",
    "background",
];

/// Host functions (`interface.function`) and the capabilities allowing them: any one of them
/// (`files` functions take `files` for local files, `sftp` for SFTP). Functions not listed need
/// none.
pub const FUNCTION_CAPABILITIES: &[(&str, &[&str])] = &[
    ("app.keep-alive", &["background"]),
    ("ui.notify", &["notify"]),
    ("ui.clipboard-read", &["clipboard-read"]),
    ("ui.clipboard-write", &["clipboard-write"]),
    ("sessions.open", &["sessions"]),
    ("sessions.focus", &["sessions"]),
    ("sessions.show", &["sessions"]),
    ("sessions.move-to", &["sessions"]),
    ("sessions.rename", &["sessions"]),
    ("sessions.reconnect", &["sessions"]),
    ("sessions.close", &["sessions"]),
    ("sessions.reopen-closed", &["sessions"]),
    ("sessions.pick-profile", &["sessions"]),
    ("sessions.set-attention", &["sessions"]),
    ("sessions.set-color-scheme", &["sessions"]),
    ("terminal.read", &["terminal-read"]),
    ("terminal.selection", &["terminal-read"]),
    ("terminal.observe", &["terminal-read"]),
    ("terminal.commands", &["terminal-read"]),
    ("terminal.write", &["terminal-write"]),
    ("terminal.integrate", &["terminal-write"]),
    ("terminal.run", &["terminal-write"]),
    ("terminal.job-read", &["terminal-write"]),
    ("terminal.job-release", &["terminal-write"]),
    ("terminal.cancel", &["terminal-write"]),
    ("terminal.emit", &["terminal-transform"]),
    ("profiles.list", &["profiles"]),
    ("profiles.get", &["profiles"]),
    ("profiles.apply", &["profiles-write"]),
    ("profiles.provider-changed", &["profiles-write"]),
    ("process.spawn", &["process"]),
    ("process.resize", &["process"]),
    ("ssh.exec", &["ssh-exec"]),
    ("ssh.forwards", &["ssh-forward"]),
    ("ssh.forward-add", &["ssh-forward"]),
    ("ssh.forward-remove", &["ssh-forward"]),
    ("serial.list-ports", &["serial"]),
    ("serial.open", &["serial"]),
    ("files.list", &["files", "sftp"]),
    ("files.stat", &["files", "sftp"]),
    ("files.read", &["files", "sftp"]),
    ("files.write", &["files", "sftp"]),
    ("files.mkdir", &["files", "sftp"]),
    ("files.rename", &["files", "sftp"]),
    ("files.remove", &["files", "sftp"]),
    ("files.transfer", &["files", "sftp"]),
    ("net.fetch", &["network"]),
    ("net.cancel", &["network"]),
    ("net.connect", &["network"]),
    ("http-server.respond", &["http-server"]),
    ("http-server.body", &["http-server"]),
    ("http-server.finish", &["http-server"]),
    ("http-server.status", &["http-server"]),
];

/// Host functions (`interface.function`) answering with a `request-id` or a `stream-id`: their
/// results, data and ends come to the `request-events` export, which a component importing any of them must have (the plugin API reference
/// 1.2).
pub const REQUEST_FUNCTIONS: &[&str] = &[
    "config.secret-get",
    "config.secret-set",
    "ui.clipboard-read",
    "ui.open-file",
    "ui.save-file",
    "sessions.open",
    "sessions.reopen-closed",
    "sessions.pick-profile",
    "terminal.run",
    "process.spawn",
    "ssh.exec",
    "ssh.forward-add",
    "serial.open",
    "files.list",
    "files.stat",
    "files.read",
    "files.write",
    "files.mkdir",
    "files.rename",
    "files.remove",
    "files.transfer",
    "net.fetch",
    "net.connect",
    "timers.set",
    "timers.yield-now",
];

/// The capabilities allowing host function `function` (`interface.function`); empty when it
/// needs none.
pub fn function_capabilities(function: &str) -> &'static [&'static str] {
    FUNCTION_CAPABILITIES.iter().find(|(f, _)| *f == function).map_or(&[], |(_, c)| c)
}

/// Capabilities that only take effect through the manifest or an export, not through a host
/// function: `storage` (the `/data` folder), `terminal-transform` (the `output-transform` and `input-transform` exports),
/// `profiles-write` (`contributes.profiles`, `profile-provider`), `terminal-read` (`observe`).
pub const CAPABILITIES_WITHOUT_FUNCTIONS: &[&str] = &["storage"];
