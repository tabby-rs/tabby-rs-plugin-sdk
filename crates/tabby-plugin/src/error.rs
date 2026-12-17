//! Errors of the host functions.

use std::fmt;

crate::string_enum! {
    /// What went wrong, the `code` of a WIT `error`. Functions document finer codes than the
    /// general ones (`FullScreen`, `NoShellIntegration`, `MultilineUnsupported`, `ChannelRefused`);
    /// codes added in 1.x arrive as `Other`.
    ErrorCode {
        /// No capability, or the target is not in the manifest's lists.
        Denied = "denied",
        /// The session, profile, file or request does not exist.
        NotFound = "not-found",
        /// An argument is not valid.
        Invalid = "invalid",
        /// The target is busy.
        Busy = "busy",
        /// The session, stream or connection has ended.
        Closed = "closed",
        /// A buffer is full; a `writable` event follows when there is room.
        Full = "full",
        /// A resource limit.
        Limit = "limit",
        /// The vault is locked and the user cancelled unlocking it.
        Locked = "locked",
        /// The user or the plugin cancelled.
        Cancelled = "cancelled",
        /// Not available here (no shell integration, not on this platform).
        Unavailable = "unavailable",
        /// Something else; see the message.
        Failed = "failed",
        /// `terminal.run`: the terminal shows the alternate screen.
        FullScreen = "full-screen",
        /// `terminal.run`: the session has no shell integration.
        NoShellIntegration = "no-shell-integration",
        /// `terminal.run`: the terminal cannot take a command of several lines.
        MultilineUnsupported = "multiline-unsupported",
        /// `sessions.open`: the SSH server refused a new channel.
        ChannelRefused = "channel-refused",
    }
}

/// A failed host call: what went wrong and a message for people.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    pub code: ErrorCode,
    pub message: String,
}

impl Error {
    pub fn new(code: impl Into<ErrorCode>, message: impl Into<String>) -> Self {
        Self { code: code.into(), message: message.into() }
    }

    /// A [`ErrorCode::Closed`] error: what a request whose stream ended early gets.
    pub(crate) fn closed(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::Closed, message)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.message.is_empty() { write!(f, "{}", self.code) } else { write!(f, "{}: {}", self.code, self.message) }
    }
}

impl std::error::Error for Error {}

/// The result of a host call.
pub type Result<T, E = Error> = std::result::Result<T, E>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_map_both_ways() {
        assert_eq!(ErrorCode::from("not-found"), ErrorCode::NotFound);
        assert_eq!(ErrorCode::from("channel-refused").as_str(), "channel-refused");
        let later = ErrorCode::from("quota");
        assert_eq!(later, ErrorCode::Other("quota".into()));
        assert_eq!(later.as_str(), "quota");
        assert_eq!(Error::new("busy", "running").to_string(), "busy: running");
        assert_eq!(Error::new(ErrorCode::Closed, "").to_string(), "closed");
    }
}
