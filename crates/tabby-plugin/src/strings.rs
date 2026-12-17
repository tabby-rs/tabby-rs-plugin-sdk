//! Values the API passes as strings because 1.x may add more: typed here,
//! with `Other` for the ones this SDK does not know.

/// Defines a `#[non_exhaustive]` enum of string values with `Other(String)`, converted from and to
/// its strings (`From<&str>`, [`as_str`](ErrorCode::as_str), `Display`, serde as a string).
#[macro_export]
#[doc(hidden)]
macro_rules! string_enum {
    ($(#[$meta:meta])* $name:ident { $($(#[$vmeta:meta])* $variant:ident = $text:literal),* $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Eq, Hash)]
        #[non_exhaustive]
        pub enum $name {
            $($(#[$vmeta])* $variant,)*
            /// A value this SDK does not know.
            Other(String),
        }

        impl $name {
            /// The value as the API writes it.
            pub fn as_str(&self) -> &str {
                match self {
                    $(Self::$variant => $text,)*
                    Self::Other(text) => text,
                }
            }
        }

        impl From<&str> for $name {
            fn from(text: &str) -> Self {
                match text {
                    $($text => Self::$variant,)*
                    other => Self::Other(other.to_string()),
                }
            }
        }

        impl From<String> for $name {
            fn from(text: String) -> Self {
                Self::from(text.as_str())
            }
        }

        impl ::std::fmt::Display for $name {
            fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
                f.write_str(self.as_str())
            }
        }

        impl $crate::__private::serde::Serialize for $name {
            fn serialize<S: $crate::__private::serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.serialize_str(self.as_str())
            }
        }

        impl<'de> $crate::__private::serde::Deserialize<'de> for $name {
            fn deserialize<D: $crate::__private::serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let text = <String as $crate::__private::serde::Deserialize>::deserialize(deserializer)?;
                Ok(Self::from(text))
            }
        }
    };
}

string_enum! {
    /// Where a command was run from.
    CommandSource {
        Palette = "palette",
        Hotkey = "hotkey",
        Menu = "menu",
        Toolbar = "toolbar",
        StatusBar = "status-bar",
        Notification = "notification",
    }
}

string_enum! {
    /// The shell state of a session.
    ShellState {
        /// At an empty prompt.
        Ready = "ready",
        /// A command runs, or the input line may have text.
        Busy = "busy",
        /// The alternate screen (vim, less, top).
        FullScreen = "full-screen",
        /// No shell integration.
        Unknown = "unknown",
    }
}

string_enum! {
    /// Where input comes from.
    InputSource {
        /// The user's keys and pastes in this pane.
        User = "user",
        /// Broadcast from another pane.
        Broadcast = "broadcast",
        /// Written by a plugin, or input a middleware rewrote.
        Plugin = "plugin",
    }
}

string_enum! {
    /// Why a session type's `open` is called.
    OpenReason {
        New = "new",
        Restored = "restored",
        Reconnected = "reconnected",
    }
}

string_enum! {
    /// Where a panel is.
    PanelPlace {
        /// The window's right side bar.
        Sidebar = "sidebar",
        /// A tab of its own.
        Tab = "tab",
        /// The plugin's settings page.
        Settings = "settings",
    }
}

string_enum! {
    /// What the user did with an element of a panel.
    PanelAction {
        Click = "click",
        Activate = "activate",
        Change = "change",
        Submit = "submit",
        Toggle = "toggle",
        Select = "select",
        Expand = "expand",
        Sort = "sort",
    }
}

string_enum! {
    /// Where `sessions.open` and `move-to` put a session.
    PlaceKind {
        Tab = "tab",
        SplitRight = "split-right",
        SplitLeft = "split-left",
        SplitBottom = "split-bottom",
        SplitTop = "split-top",
        /// No tab: a background session.
        Background = "background",
    }
}

string_enum! {
    /// The kind of an SSH port forward.
    ForwardKind {
        Local = "local",
        Remote = "remote",
        Dynamic = "dynamic",
    }
}

string_enum! {
    /// What a path is.
    FileKind {
        File = "file",
        Dir = "dir",
        Symlink = "symlink",
        /// Devices, sockets and the like (`other` in the API).
        Special = "other",
    }
}

string_enum! {
    /// The operating system.
    Os {
        Windows = "windows",
        Macos = "macos",
        Linux = "linux",
    }
}

string_enum! {
    Parity {
        None = "none",
        Odd = "odd",
        Even = "even",
    }
}

string_enum! {
    FlowControl {
        None = "none",
        Software = "software",
        Hardware = "hardware",
    }
}

/// What a session is: `kind` of `session-info`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum SessionKind {
    Local,
    Ssh,
    Telnet,
    Serial,
    /// A session type of a plugin: `<plugin id>:<type id>`.
    Plugin { plugin: String, type_id: String },
    Other(String),
}

impl SessionKind {
    pub fn as_str(&self) -> std::borrow::Cow<'_, str> {
        match self {
            SessionKind::Local => "local".into(),
            SessionKind::Ssh => "ssh".into(),
            SessionKind::Telnet => "telnet".into(),
            SessionKind::Serial => "serial".into(),
            SessionKind::Plugin { plugin, type_id } => format!("{plugin}:{type_id}").into(),
            SessionKind::Other(other) => other.as_str().into(),
        }
    }
}

impl From<&str> for SessionKind {
    fn from(text: &str) -> Self {
        match text {
            "local" => SessionKind::Local,
            "ssh" => SessionKind::Ssh,
            "telnet" => SessionKind::Telnet,
            "serial" => SessionKind::Serial,
            other => match other.split_once(':') {
                Some((plugin, type_id)) if !plugin.is_empty() && !type_id.is_empty() => {
                    SessionKind::Plugin { plugin: plugin.into(), type_id: type_id.into() }
                }
                _ => SessionKind::Other(other.into()),
            },
        }
    }
}

impl From<String> for SessionKind {
    fn from(text: String) -> Self {
        Self::from(text.as_str())
    }
}

impl std::fmt::Display for SessionKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.as_str())
    }
}

/// Where a menu opens (`menus.items`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum MenuLocation {
    Terminal,
    Tab,
    /// The menu of a toolbar button with `menu = true`, by its command.
    ToolbarButton(String),
    Other(String),
}

impl MenuLocation {
    pub fn as_str(&self) -> std::borrow::Cow<'_, str> {
        match self {
            MenuLocation::Terminal => "terminal".into(),
            MenuLocation::Tab => "tab".into(),
            MenuLocation::ToolbarButton(command) => format!("toolbar-button:{command}").into(),
            MenuLocation::Other(other) => other.as_str().into(),
        }
    }
}

impl From<&str> for MenuLocation {
    fn from(text: &str) -> Self {
        match text {
            "terminal" => MenuLocation::Terminal,
            "tab" => MenuLocation::Tab,
            other => match other.strip_prefix("toolbar-button:") {
                Some(command) => MenuLocation::ToolbarButton(command.into()),
                None => MenuLocation::Other(other.into()),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn string_values_round_trip() {
        assert_eq!(ShellState::from("full-screen"), ShellState::FullScreen);
        assert_eq!(InputSource::from("robot"), InputSource::Other("robot".into()));
        assert_eq!(FileKind::from("other"), FileKind::Special);
        assert_eq!(serde_json::to_string(&PlaceKind::SplitRight).unwrap(), "\"split-right\"");
        assert_eq!(serde_json::from_str::<Os>("\"haiku\"").unwrap(), Os::Other("haiku".into()));
        assert_eq!(SessionKind::from("tcp-term:tcp"), SessionKind::Plugin { plugin: "tcp-term".into(), type_id: "tcp".into() });
        assert_eq!(SessionKind::from("ssh").as_str(), "ssh");
        assert_eq!(SessionKind::from("mosh"), SessionKind::Other("mosh".into()));
        assert_eq!(MenuLocation::from("toolbar-button:show"), MenuLocation::ToolbarButton("show".into()));
        assert_eq!(MenuLocation::ToolbarButton("show".into()).as_str(), "toolbar-button:show");
    }
}
