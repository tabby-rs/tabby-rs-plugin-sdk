//! The manifest of a plugin of API 1.x, `plugin.toml`.

use std::collections::{BTreeSet, HashSet};
use std::fmt;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

/// File name of the manifest inside a plugin folder.
pub const MANIFEST_FILE: &str = "plugin.toml";

/// The plugin API this SDK and the host implement, `(major, minor)`: plugins of the same major and
/// a minor not above it load.
pub const API_VERSION: (u64, u64) = (1, 1);

/// The highest plugin API released. A plugin declaring a higher one ([`Manifest::unreleased_api`])
/// loads only in development builds of the host or with `TABBY_PLUGIN_API_UNRELEASED=1`, and the
/// plugin index does not offer it; a release raises it to [`API_VERSION`] (`PENDING_CHANGES.md`).
pub const RELEASED_API: (u64, u64) = (1, 1);

/// The API that first has `section` in `contributes`.
const SECTION_API: (u64, u64) = (1, 1);

/// `memory_mib` without the field, and its largest value.
pub const DEFAULT_MEMORY_MIB: u32 = 64;
pub const MAX_MEMORY_MIB: u32 = 1024;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    /// `[a-z0-9-]`.
    pub id: String,
    /// Not translated.
    pub name: String,
    pub version: semver::Version,
    /// The plugin API (`major.minor`) the plugin was built against.
    pub api: String,
    /// The application versions the plugin runs on, such as `>=0.3.0`.
    #[serde(default)]
    pub app: Option<semver::VersionReq>,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub authors: Vec<String>,
    #[serde(default)]
    pub license: Option<String>,
    #[serde(default)]
    pub repository: Option<String>,
    #[serde(default)]
    pub activate: Activate,
    #[serde(default)]
    pub capabilities: BTreeSet<Capability>,
    /// The broadcast events the plugin receives.
    #[serde(default)]
    pub events: BTreeSet<EventKind>,
    #[serde(default)]
    pub observe: Option<Observe>,
    #[serde(default)]
    pub network_hosts: Vec<String>,
    #[serde(default)]
    pub process_programs: Vec<String>,
    #[serde(default)]
    pub ssh_programs: Vec<String>,
    /// Memory limit in MiB, [`DEFAULT_MEMORY_MIB`] without it, at most [`MAX_MEMORY_MIB`].
    #[serde(default)]
    pub memory_mib: Option<u32>,
    /// The component, relative to the plugin folder; purely declarative plugins have none.
    #[serde(default)]
    pub wasm: Option<PathBuf>,
    /// For display, any keys: `icon`, `categories`, `screenshots`, `homepage`.
    #[serde(default)]
    pub meta: toml::Table,
    #[serde(default)]
    pub contributes: Contributes,
}

/// When the plugin is instantiated.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Activate {
    /// The first time it is needed: a command, a panel, its settings page, a declared event.
    #[default]
    OnDemand,
    /// After the application's first frame.
    Startup,
}

/// `observe`: which sessions' output the plugin gets copies of from their start.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Observe {
    All,
}

/// Capabilities of API 1.x.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Capability {
    Notify,
    ClipboardRead,
    ClipboardWrite,
    Sessions,
    Profiles,
    ProfilesWrite,
    TerminalRead,
    TerminalWrite,
    TerminalTransform,
    Process,
    SshExec,
    SshForward,
    Serial,
    Files,
    Sftp,
    Network,
    HttpServer,
    Storage,
    Background,
}

impl Capability {
    pub fn parse(name: &str) -> Option<Self> {
        toml::Value::String(name.to_owned()).try_into().ok()
    }

    /// Whether enabling a plugin declaring it asks the user for confirmation.
    pub const fn needs_consent(self) -> bool {
        !matches!(self, Self::Notify | Self::ClipboardWrite | Self::Profiles | Self::Storage | Self::Background)
    }
}

impl fmt::Display for Capability {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let value = toml::Value::try_from(self).map_err(|_| fmt::Error)?;
        f.write_str(value.as_str().unwrap_or_default())
    }
}

/// The export interface an event goes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EventGroup {
    Config,
    Session,
    Terminal,
    Ssh,
    Request,
    Server,
}

impl EventGroup {
    /// The interface's name, without package and version.
    pub fn interface(self) -> &'static str {
        match self {
            EventGroup::Config => "config-events",
            EventGroup::Session => "session-events",
            EventGroup::Terminal => "terminal-events",
            EventGroup::Ssh => "ssh-events",
            EventGroup::Request => "request-events",
            EventGroup::Server => "server-events",
        }
    }
}

/// A broadcast event a plugin declares in `events` and subscribes to. The
/// output copies (`output`, `output-dropped`) follow `observe` and `terminal.observe` instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum EventKind {
    SettingsChanged,
    ProfilesChanged,
    ThemeChanged,
    LanguageChanged,
    SessionOpened,
    SessionClosed,
    SessionFocused,
    SessionBlurred,
    SessionChanged,
    SessionResized,
    SessionBell,
    CommandStarted,
    CommandFinished,
    ForwardsChanged,
}

impl EventKind {
    pub fn group(self) -> EventGroup {
        use EventKind::*;
        match self {
            SettingsChanged | ProfilesChanged | ThemeChanged | LanguageChanged => EventGroup::Config,
            SessionOpened | SessionClosed | SessionFocused | SessionBlurred | SessionChanged | SessionResized | SessionBell => {
                EventGroup::Session
            }
            CommandStarted | CommandFinished => EventGroup::Terminal,
            ForwardsChanged => EventGroup::Ssh,
        }
    }

    /// The capability needed to receive it.
    pub fn capability(self) -> Option<Capability> {
        match self {
            EventKind::ProfilesChanged => Some(Capability::Profiles),
            EventKind::CommandStarted | EventKind::CommandFinished => Some(Capability::TerminalRead),
            EventKind::ForwardsChanged => Some(Capability::SshForward),
            _ => None,
        }
    }

    /// Reads a kind as written in the manifest (`session-focused`).
    pub fn parse(name: &str) -> Option<Self> {
        toml::Value::String(name.to_owned()).try_into().ok()
    }
}

impl fmt::Display for EventKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let value = toml::Value::try_from(self).map_err(|_| fmt::Error)?;
        f.write_str(value.as_str().unwrap_or_default())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Contributes {
    /// Commands, run through the `commands` export; their full name is `<plugin id>.<id>`.
    #[serde(default)]
    pub commands: Vec<CommandDecl>,
    #[serde(default)]
    pub hotkeys: Vec<HotkeyDecl>,
    /// `command` is a command of the plugin, without the plugin id.
    #[serde(default)]
    pub toolbar_buttons: Vec<ToolbarButton>,
    #[serde(default)]
    pub context_menu: Vec<ContextMenuItem>,
    /// Full name `<plugin id>.<id>`.
    #[serde(default)]
    pub status_bar: Vec<StatusBarItem>,
    /// Full name `<plugin id>.<id>`.
    #[serde(default)]
    pub panels: Vec<PanelDecl>,
    #[serde(default)]
    pub settings: Vec<SettingDecl>,
    #[serde(default)]
    pub color_schemes: Vec<FileRef>,
    #[serde(default)]
    pub ui_themes: Vec<FileRef>,
    /// Capability `profiles-write`.
    #[serde(default)]
    pub profiles: Vec<ProfileTemplate>,
    /// Full name `<plugin id>:<id>`.
    #[serde(default)]
    pub session_types: Vec<SessionTypeDecl>,
    /// Capability `http-server`.
    #[serde(default)]
    pub http_endpoints: Vec<HttpEndpointDecl>,
}

/// A default hotkey: a command of the plugin or a built-in action, one of the two.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HotkeyDecl {
    /// A command of the plugin, without the plugin id.
    #[serde(default)]
    pub command: Option<String>,
    /// A built-in hotkey id (`next-tab`).
    #[serde(default)]
    pub action: Option<String>,
    /// Strokes in Tabby notation (`Ctrl-Shift-K`), each a separate binding.
    pub keys: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SettingKind {
    String,
    Bool,
    Number,
    Enum,
    /// Kept in the vault or the system keyring; not in `config.get-settings`.
    Secret,
    /// A folder the user chooses; the plugin cannot change it.
    Folder,
    /// A file the user chooses; the plugin cannot change it.
    File,
    /// `#rrggbb`.
    Color,
    /// A list of strings.
    List,
}

/// A plugin setting, or a field of a session type's profiles.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SettingDecl {
    pub key: String,
    pub title: String,
    #[serde(rename = "type")]
    pub kind: SettingKind,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub default: Option<toml::Value>,
    #[serde(default)]
    pub options: Vec<String>,
    /// The title of the settings page part it is shown in (API 1.1); only in the plugin settings.
    #[serde(default)]
    pub section: Option<String>,
}

/// A terminal the plugin provides.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionTypeDecl {
    pub id: String,
    pub name: String,
    /// Font Awesome classes.
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub connectable: bool,
    #[serde(default)]
    pub quick_connect: bool,
    /// The key of the field whose value is shown under a profile's name.
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default = "yes")]
    pub profile: bool,
    #[serde(default = "yes")]
    pub restore_content: bool,
    #[serde(default = "yes")]
    pub broadcast: bool,
    #[serde(default = "yes")]
    pub transform: bool,
    #[serde(default)]
    pub fields: Vec<SettingDecl>,
}

fn yes() -> bool {
    true
}

/// A local HTTP endpoint.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HttpEndpointDecl {
    pub id: String,
    pub default_port: u16,
    #[serde(default)]
    pub allowed_origins: Vec<String>,
    /// Largest request head and body, 1 MiB without it.
    #[serde(default)]
    pub max_body: Option<u64>,
    /// The title of the settings page part its controls are shown in (API 1.1).
    #[serde(default)]
    pub section: Option<String>,
}

/// The full name of a command, status bar item or panel `id` of plugin `plugin`.
pub fn full_name(plugin: &str, id: &str) -> String {
    format!("{plugin}.{id}")
}

/// The full name (profile type) of session type `id` of plugin `plugin`.
pub fn session_type_name(plugin: &str, id: &str) -> String {
    format!("{plugin}:{id}")
}

/// Parses an API version `major.minor`.
pub fn parse_api(api: &str) -> Option<(u64, u64)> {
    let (major, minor) = api.split_once('.')?;
    let number = |s: &str| {
        (!s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
            .then(|| s.parse().ok())
            .flatten()
    };
    Some((number(major)?, number(minor)?))
}

/// A program name without a folder (`docker`, `kubectl.exe`), or an absolute path, Unix
/// (`/usr/bin/top`) or Windows (`C:\Tools\x.exe`), whichever system the manifest is read on.
pub fn valid_program(program: &str) -> bool {
    let absolute = program.starts_with('/')
        || matches!(program.as_bytes(), [drive, b':', b'\\' | b'/', ..] if drive.is_ascii_alphabetic());
    !program.trim().is_empty()
        && !program.contains('\0')
        && (absolute || !program.contains(['/', '\\']))
        && program != "."
        && program != ".."
}

pub fn is_contained(path: &Path) -> bool {
    path.components()
        .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
        && path.components().next().is_some()
}

#[derive(Debug, thiserror::Error)]
pub enum LoadError {
    #[error("{path}: {source}")]
    Io { path: PathBuf, source: std::io::Error },
    #[error("{path}: {message}")]
    Manifest { path: PathBuf, message: String },
}

impl Manifest {
    /// Parses a manifest from TOML text; unknown top-level fields are errors.
    pub fn parse(text: &str) -> Result<Self, String> {
        toml::from_str(text).map_err(|e| e.to_string())
    }

    /// Reads, parses and validates `<dir>/plugin.toml`.
    pub fn load(dir: &Path) -> Result<Self, LoadError> {
        let path = dir.join(MANIFEST_FILE);
        let text = std::fs::read_to_string(&path).map_err(|source| LoadError::Io { path: path.clone(), source })?;
        let invalid = |message: String| LoadError::Manifest { path: path.clone(), message };
        let manifest = Self::parse(&text).map_err(invalid)?;
        let errors = manifest.validate(|_, path| dir.join(path).is_file());
        if !errors.is_empty() {
            return Err(invalid(errors.join("; ")));
        }
        Ok(manifest)
    }

    /// Reads and parses `<dir>/plugin.toml`.
    pub fn read(dir: &Path) -> Result<Self, String> {
        let path = dir.join(MANIFEST_FILE);
        let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        Self::parse(&text).map_err(|e| format!("{}: {e}", path.display()))
    }

    pub fn has_capability(&self, capability: &str) -> bool {
        Capability::parse(capability).is_some_and(|cap| self.capabilities.contains(&cap))
    }

    pub fn has_event(&self, kind: &str) -> bool {
        EventKind::parse(kind).is_some_and(|kind| self.events.contains(&kind))
    }

    /// The full name of the plugin's command (status bar item, panel) `id`.
    pub fn full_name(&self, id: &str) -> String {
        full_name(&self.id, id)
    }

    /// The full name of the plugin's session type `id`.
    pub fn session_type_name(&self, id: &str) -> String {
        session_type_name(&self.id, id)
    }

    /// `activate`, except that plugins with `terminal-transform` start with the application: their
    /// middleware is in place before sessions start.
    pub fn activation(&self) -> Activate {
        if self.capabilities.contains(&Capability::TerminalTransform) { Activate::Startup } else { self.activate }
    }

    pub fn memory_bytes(&self) -> usize {
        (self.memory_mib.unwrap_or(DEFAULT_MEMORY_MIB) as usize) << 20
    }

    /// Whether this host runs plugins of the manifest's `api`: 1.x up to [`API_VERSION`].
    pub fn supports_api(&self) -> bool {
        let (major, minor) = API_VERSION;
        parse_api(&self.api).is_some_and(|(m, n)| m == major && n <= minor)
    }

    /// Whether the manifest's `api` is one this host supports but not released yet: above
    /// [`RELEASED_API`].
    pub fn unreleased_api(&self) -> bool {
        self.supports_api() && parse_api(&self.api).is_some_and(|api| api > RELEASED_API)
    }

    /// Why this host cannot run the plugin: an `api` other than 1.x up to [`API_VERSION`], one
    /// above [`RELEASED_API`] unless `unreleased` (the host allows unreleased APIs), or an `app`
    /// requirement `app_version` does not meet.
    pub fn incompatibility(&self, app_version: &semver::Version, unreleased: bool) -> Option<String> {
        let (major, minor) = if unreleased { API_VERSION } else { RELEASED_API };
        match parse_api(&self.api) {
            Some((m, n)) if m == major && n <= minor => {}
            _ if self.unreleased_api() => return Some(format!("needs plugin API {}, not released in this version", self.api)),
            _ => return Some(format!("needs plugin API {}; this version supports {major}.{minor}", self.api)),
        }
        match &self.app {
            Some(req) if !req.matches(app_version) => Some(format!("needs Tabby RS {req}; this is {app_version}")),
            _ => None,
        }
    }

    /// The files the manifest refers to, relative to the plugin folder, with their field.
    pub fn files(&self) -> Vec<(&'static str, &Path)> {
        let c = &self.contributes;
        let mut files: Vec<(&str, &Path)> = Vec::new();
        files.extend(self.wasm.as_deref().map(|w| ("wasm", w)));
        files.extend(c.color_schemes.iter().map(|f| ("color_schemes", f.path.as_path())));
        files.extend(c.ui_themes.iter().map(|f| ("ui_themes", f.path.as_path())));
        files.extend(c.toolbar_buttons.iter().filter_map(|b| b.icon.as_deref().map(|p| ("toolbar_buttons.icon", p))));
        files.extend(c.panels.iter().filter_map(|p| p.icon.as_deref().map(|i| ("panels.icon", i))));
        files
    }

    /// The export interfaces the manifest needs the component to have (an export a manifest
    /// entry is called through), by short name.
    pub fn required_exports(&self) -> BTreeSet<&'static str> {
        let c = &self.contributes;
        let mut needed = BTreeSet::new();
        if !c.commands.is_empty() {
            needed.insert("commands");
        }
        if c.toolbar_buttons.iter().any(|b| b.menu) {
            needed.insert("menus");
        }
        if !c.panels.is_empty() {
            needed.insert("panels");
        }
        if !c.session_types.is_empty() {
            needed.insert("session-types");
        }
        if !c.http_endpoints.is_empty() {
            needed.insert("server-events");
        }
        if self.observe.is_some() {
            needed.insert("terminal-events");
        }
        needed.extend(self.event_interfaces());
        needed
    }

    /// The broadcast event interfaces the manifest lets the host call.
    pub fn event_interfaces(&self) -> BTreeSet<&'static str> {
        self.events.iter().map(|e| e.group().interface()).collect()
    }

    /// Returns every validation problem, checking referenced files through `file_exists`.
    pub fn validate(&self, file_exists: impl Fn(&str, &Path) -> bool) -> Vec<String> {
        let mut errors = Vec::new();
        let c = &self.contributes;
        let has = |capability| self.capabilities.contains(&capability);

        if !valid_plugin_id(&self.id) {
            errors.push(format!("id {:?} must be 1-64 chars of [a-z0-9-] starting with a letter or digit", self.id));
        }
        if self.name.trim().is_empty() {
            errors.push("name must not be empty".into());
        }
        if parse_api(&self.api).is_none() {
            errors.push(format!("api {:?} must be major.minor, such as \"1.0\"", self.api));
        }
        if let Some(mib) = self.memory_mib
            && !(1..=MAX_MEMORY_MIB).contains(&mib)
        {
            errors.push(format!("memory_mib {mib} must be 1-{MAX_MEMORY_MIB}"));
        }
        for (field, path) in self.files() {
            if !is_contained(path) {
                errors.push(format!("{field}: {} must be a relative path inside the plugin", path.display()));
            } else if !file_exists(field, path) {
                errors.push(format!("{field}: {} does not exist", path.display()));
            }
        }

        if self.wasm.is_none() {
            let needs: [(bool, &str); 7] = [
                (!c.commands.is_empty(), "commands"),
                (!c.panels.is_empty(), "panels"),
                (!c.session_types.is_empty(), "session_types"),
                (!c.http_endpoints.is_empty(), "http_endpoints"),
                (!self.events.is_empty(), "events"),
                (self.observe.is_some(), "observe"),
                (has(Capability::TerminalTransform), "the terminal-transform capability"),
            ];
            for (_, what) in needs.iter().filter(|(needed, _)| *needed) {
                errors.push(format!("{what} require a wasm component"));
            }
        }

        for kind in &self.events {
            if let Some(capability) = kind.capability()
                && !has(capability)
            {
                errors.push(format!("events: {kind} requires the {capability} capability"));
            }
        }
        if self.observe.is_some() && !has(Capability::TerminalRead) {
            errors.push("observe requires the terminal-read capability".into());
        }

        let network = has(Capability::Network);
        if network && self.network_hosts.is_empty() {
            errors.push("the network capability requires network_hosts".into());
        }
        if !network && !self.network_hosts.is_empty() {
            errors.push("network_hosts require the network capability".into());
        }
        for host in self.network_hosts.iter().filter(|h| !valid_host_pattern(h)) {
            errors.push(format!("network_hosts: {host:?} must be a host name (optionally *.), an IP address, a CIDR range or *"));
        }
        for (capability, field, programs) in [
            (Capability::Process, "process_programs", &self.process_programs),
            (Capability::SshExec, "ssh_programs", &self.ssh_programs),
        ] {
            let declared = has(capability);
            if declared && programs.is_empty() {
                errors.push(format!("the {capability} capability requires {field}"));
            }
            if !declared && !programs.is_empty() {
                errors.push(format!("{field} require the {capability} capability"));
            }
            for program in programs.iter().filter(|p| p.as_str() != "*" && !valid_program(p)) {
                errors.push(format!("{field}: {program:?} must be a program name without a folder, an absolute path, or *"));
            }
        }

        let commands: HashSet<&str> = c.commands.iter().map(|cmd| cmd.id.as_str()).collect();
        let mut ids = HashSet::new();
        for cmd in &c.commands {
            if !valid_name(&cmd.id) {
                errors.push(format!("commands: id {:?} must be 1-64 chars of [a-z0-9._-] starting with a letter or digit", cmd.id));
            }
            if cmd.title.trim().is_empty() {
                errors.push(format!("commands.{}: title must not be empty", cmd.id));
            }
            if !ids.insert(cmd.id.as_str()) {
                errors.push(format!("commands: duplicate id {:?}", cmd.id));
            }
        }
        let declared = |field: &str, command: &str, errors: &mut Vec<String>| {
            if !commands.contains(command) {
                errors.push(format!("{field}: {command:?} is not a command of contributes.commands"));
            }
        };
        for hk in &c.hotkeys {
            match (&hk.command, &hk.action) {
                (Some(command), None) => declared("hotkeys.command", command, &mut errors),
                (None, Some(action)) if !action.trim().is_empty() => {}
                (None, Some(_)) => errors.push("hotkeys: action must not be empty".into()),
                _ => errors.push("hotkeys: each needs either command or action".into()),
            }
            if hk.keys.is_empty() || hk.keys.iter().any(|k| k.trim().is_empty()) {
                errors.push("hotkeys: keys must not be empty".into());
            }
        }
        for b in &c.toolbar_buttons {
            declared("toolbar_buttons.command", &b.command, &mut errors);
            if b.title.trim().is_empty() {
                errors.push("toolbar_buttons: title must not be empty".into());
            }
        }
        for m in &c.context_menu {
            declared("context_menu.command", &m.command, &mut errors);
            if m.label.trim().is_empty() {
                errors.push("context_menu: label must not be empty".into());
            }
        }
        let mut status_ids = HashSet::new();
        for s in &c.status_bar {
            if !valid_name(&s.id) {
                errors.push(format!("status_bar: id {:?} must be 1-64 chars of [a-z0-9._-] starting with a letter or digit", s.id));
            }
            if !status_ids.insert(s.id.as_str()) {
                errors.push(format!("status_bar: duplicate id {:?}", s.id));
            }
            if let Some(command) = &s.command {
                declared("status_bar.command", command, &mut errors);
            }
        }
        let mut panel_ids = HashSet::new();
        for p in &c.panels {
            if !valid_name(&p.id) {
                errors.push(format!("panels: id {:?} must be 1-64 chars of [a-z0-9._-] starting with a letter or digit", p.id));
            }
            if p.title.trim().is_empty() {
                errors.push(format!("panels.{}: title must not be empty", p.id));
            }
            if !panel_ids.insert(p.id.as_str()) {
                errors.push(format!("panels: duplicate id {:?}", p.id));
            }
        }
        check_settings("settings", &c.settings, false, &mut errors);
        if !c.profiles.is_empty() && !has(Capability::ProfilesWrite) {
            errors.push("profiles require the profiles-write capability".into());
        }
        for p in &c.profiles {
            if p.name.trim().is_empty() || p.kind.trim().is_empty() {
                errors.push("profiles: name and type must not be empty".into());
            }
        }
        let mut type_ids = HashSet::new();
        for t in &c.session_types {
            if !valid_name(&t.id) {
                errors.push(format!("session_types: id {:?} must be 1-64 chars of [a-z0-9._-] starting with a letter or digit", t.id));
            }
            if !type_ids.insert(t.id.as_str()) {
                errors.push(format!("session_types: duplicate id {:?}", t.id));
            }
            if t.name.trim().is_empty() {
                errors.push(format!("session_types.{}: name must not be empty", t.id));
            }
            let field = |key: &str| t.fields.iter().find(|f| f.key == key);
            match t.description.as_deref() {
                Some(key) if !field(key).is_some_and(|f| f.kind != SettingKind::Secret) => {
                    errors.push(format!("session_types.{}: description {key:?} must be the key of a field that is not secret", t.id))
                }
                Some(key) if t.quick_connect && field(key).is_some_and(|f| f.kind != SettingKind::String) => {
                    errors.push(format!("session_types.{}: quick_connect requires the description field to be a string", t.id))
                }
                None if t.quick_connect => errors.push(format!("session_types.{}: quick_connect requires description", t.id)),
                _ => {}
            }
            check_settings(&format!("session_types.{}.fields", t.id), &t.fields, true, &mut errors);
        }
        if !c.http_endpoints.is_empty() && !has(Capability::HttpServer) {
            errors.push("http_endpoints require the http-server capability".into());
        }
        let mut endpoint_ids = HashSet::new();
        for e in &c.http_endpoints {
            if !valid_name(&e.id) {
                errors.push(format!("http_endpoints: id {:?} must be 1-64 chars of [a-z0-9._-] starting with a letter or digit", e.id));
            }
            if !endpoint_ids.insert(e.id.as_str()) {
                errors.push(format!("http_endpoints: duplicate id {:?}", e.id));
            }
            if e.default_port == 0 {
                errors.push(format!("http_endpoints.{}: default_port must not be 0", e.id));
            }
            if e.max_body == Some(0) {
                errors.push(format!("http_endpoints.{}: max_body must not be 0", e.id));
            }
            for origin in &e.allowed_origins {
                if !valid_origin(origin) {
                    errors.push(format!("http_endpoints.{}: invalid allowed_origins entry {:?}", e.id, origin));
                }
            }
        }
        check_sections(self, &mut errors);
        errors
    }
}

/// `section` of the settings, the endpoints and the settings panels: not empty, only on settings
/// panels, only with an `api` of 1.1 or later.
fn check_sections(manifest: &Manifest, errors: &mut Vec<String>) {
    let c = &manifest.contributes;
    let sections = c
        .settings
        .iter()
        .map(|s| (format!("settings.{}", s.key), &s.section))
        .chain(c.http_endpoints.iter().map(|e| (format!("http_endpoints.{}", e.id), &e.section)))
        .chain(c.panels.iter().map(|p| (format!("panels.{}", p.id), &p.section)))
        .filter_map(|(field, section)| Some((field, section.as_deref()?)));
    let mut any = false;
    for (field, section) in sections {
        any = true;
        if section.trim().is_empty() {
            errors.push(format!("{field}: section must not be empty"));
        }
    }
    for p in c.panels.iter().filter(|p| p.section.is_some() && p.place != PanelPlace::Settings) {
        errors.push(format!("panels.{}: section is only allowed with place = \"settings\"", p.id));
    }
    if any && parse_api(&manifest.api).is_some_and(|api| api < SECTION_API) {
        let (major, minor) = SECTION_API;
        errors.push(format!("section needs api {major}.{minor} or later"));
    }
}

/// A plugin id: 1-64 chars of `[a-z0-9-]` starting with a letter or digit.
pub fn valid_plugin_id(id: &str) -> bool {
    let mut chars = id.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_lowercase() || c.is_ascii_digit())
        && id.len() <= 64
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// A contributed id or setting key: 1-64 chars of `[a-z0-9._-]` starting with a letter or digit.
pub fn valid_name(id: &str) -> bool {
    let mut chars = id.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_lowercase() || c.is_ascii_digit())
        && id.len() <= 64
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-'))
}

/// `*`, a host name optionally starting with `*.`, an IP address, or a CIDR range.
fn valid_host_pattern(host: &str) -> bool {
    if host == "*" {
        return true;
    }
    if let Some((address, bits)) = host.split_once('/') {
        return match address.parse::<std::net::IpAddr>() {
            Ok(ip) => bits.parse::<u8>().is_ok_and(|b| b <= if ip.is_ipv4() { 32 } else { 128 }),
            Err(_) => false,
        };
    }
    if host.parse::<std::net::IpAddr>().is_ok() {
        return true;
    }
    let name = host.strip_prefix("*.").unwrap_or(host);
    !name.is_empty()
        && name.split('.').all(|label| !label.is_empty() && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
}

/// Checks settings, or a session type's fields (`fields`), where folders and files are not allowed.
fn check_settings(field: &str, settings: &[SettingDecl], fields: bool, errors: &mut Vec<String>) {
    let mut keys = HashSet::new();
    for s in settings {
        if !valid_name(&s.key) {
            errors.push(format!("{field}: key {:?} must be 1-64 chars of [a-z0-9._-] starting with a letter or digit", s.key));
        }
        if !keys.insert(s.key.as_str()) {
            errors.push(format!("{field}: duplicate key {:?}", s.key));
        }
        if s.title.trim().is_empty() {
            errors.push(format!("{field}.{}: title must not be empty", s.key));
        }
        if fields && matches!(s.kind, SettingKind::Folder | SettingKind::File | SettingKind::List) {
            errors.push(format!("{field}.{}: {:?} is only allowed in the plugin settings", s.key, s.kind));
        } else if let Some(problem) = check_setting(s) {
            errors.push(format!("{field}.{}: {problem}", s.key));
        }
        if fields && s.section.is_some() {
            errors.push(format!("{field}.{}: section is only allowed in the plugin settings", s.key));
        }
    }
}

fn check_setting(s: &SettingDecl) -> Option<String> {
    if s.kind == SettingKind::Enum && s.options.is_empty() {
        return Some("enum requires options".into());
    }
    if s.kind != SettingKind::Enum && !s.options.is_empty() {
        return Some("options are only allowed for enum".into());
    }
    let default = s.default.as_ref()?;
    let ok = match s.kind {
        SettingKind::String => default.is_str(),
        SettingKind::Bool => default.is_bool(),
        SettingKind::Number => default.is_integer() || default.is_float(),
        SettingKind::Enum => default.as_str().is_some_and(|d| s.options.iter().any(|o| o == d)),
        SettingKind::Color => default.as_str().is_some_and(is_color),
        SettingKind::List => default.as_array().is_some_and(|items| items.iter().all(toml::Value::is_str)),
        SettingKind::Secret | SettingKind::Folder | SettingKind::File => return Some(format!("{:?} has no default", s.kind)),
    };
    (!ok).then(|| format!("default {default} does not match type {:?}", s.kind))
}

/// `#rrggbb`.
fn is_color(text: &str) -> bool {
    text.strip_prefix('#').is_some_and(|hex| hex.len() == 6 && hex.chars().all(|c| c.is_ascii_hexdigit()))
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommandDecl {
    pub id: String,
    pub title: String,
}

/// A default hotkey: `command` (of the plugin) or `action` (built in), one of them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolbarButton {
    pub command: String,
    pub title: String,
    #[serde(default)]
    pub icon: Option<PathBuf>,
    #[serde(default)]
    pub weight: i32,
    /// A click opens the menu of `menus.items` at `toolbar-button:<command>`.
    #[serde(default)]
    pub menu: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MenuContext {
    Terminal,
    Tab,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContextMenuItem {
    pub command: String,
    pub label: String,
    pub context: MenuContext,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Alignment {
    #[default]
    Left,
    Right,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StatusBarItem {
    pub id: String,
    pub text: String,
    #[serde(default)]
    pub command: Option<String>,
    #[serde(default)]
    pub alignment: Alignment,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PanelPlace {
    Sidebar,
    Tab,
    Settings,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PanelDecl {
    pub id: String,
    pub title: String,
    pub place: PanelPlace,
    #[serde(default)]
    pub icon: Option<PathBuf>,
    /// The title of the settings page part it is shown in (API 1.1); only with `place = "settings"`.
    #[serde(default)]
    pub section: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileRef {
    pub path: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileTemplate {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub options: toml::Table,
}

impl SettingKind {
    /// Whether a value of this kind is in `config.get-settings` (secrets are not).
    pub fn in_settings(self) -> bool {
        self != SettingKind::Secret
    }

    /// Whether `value` is a valid value of this kind.
    pub fn accepts(self, value: &toml::Value, options: &[String]) -> bool {
        match self {
            SettingKind::Bool => value.is_bool(),
            SettingKind::Number => value.is_integer() || value.is_float(),
            SettingKind::Enum => value.as_str().is_some_and(|v| options.iter().any(|o| o == v)),
            SettingKind::List => value.as_array().is_some_and(|items| items.iter().all(toml::Value::is_str)),
            SettingKind::String | SettingKind::Secret | SettingKind::Folder | SettingKind::File | SettingKind::Color => value.is_str(),
        }
    }
}


/// `*` (any origin), or an HTTP(S) Origin, optionally with `*.` before a DNS host name.
fn valid_origin(origin: &str) -> bool {
    if origin == "*" {
        return true;
    }
    let Some((scheme, authority)) = origin.split_once("://") else { return false };
    if !(scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https"))
        || authority.contains(['/', '\\', '@', '?', '#', '%'])
        || authority.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return false;
    }
    let host_port = authority.strip_prefix("*.").unwrap_or(authority);
    if host_port.is_empty() || host_port.contains('*') || host_port.ends_with(':') {
        return false;
    }
    let Ok(url) = url::Url::parse(&format!("{scheme}://{host_port}")) else { return false };
    match url.host() {
        Some(url::Host::Domain(name)) => valid_host_pattern(name) && !name.contains('*'),
        Some(_) => host_port == authority,
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_mib_ranges_over_1_to_1024() {
        let head = "id = \"p\"\nname = \"P\"\nversion = \"1.0.0\"\napi = \"1.0\"\n";
        let errors = |mib: u32| Manifest::parse(&format!("{head}memory_mib = {mib}\n")).unwrap().validate(|_, _| true);
        for ok in [1, 512, MAX_MEMORY_MIB] {
            assert!(errors(ok).is_empty(), "{ok}: {:?}", errors(ok));
        }
        for bad in [0, 1025] {
            assert_eq!(errors(bad), [format!("memory_mib {bad} must be 1-1024")]);
        }
        assert_eq!(Manifest::parse(&format!("{head}memory_mib = 512\n")).unwrap().memory_bytes(), 512 << 20);
    }

    #[test]
    fn http_endpoint_origins_must_be_complete() {
        for good in ["http://localhost:3000", "https://example.com", "https://*.example.com:8443", "http://[::1]:3000", "*"] {
            assert!(valid_origin(good), "{good}");
        }
        for bad in ["null", "example.com", "*.example.com", "http://*", "http://*.*.example.com", "https://127.*.0.1",
                    "http://*.127.0.0.1", "http://example.com/", "http://example.com?a", "https://example.com#frag",
                    "https://user@example.com", "https://example.com:", "https://example.com:65536"] {
            assert!(!valid_origin(bad), "{bad}");
        }
    }

    #[test]
    fn session_type_fields_reject_list() {
        let fields = |section: &str| {
            format!(
                "id = \"p\"\nname = \"P\"\nversion = \"1.0.0\"\napi = \"1.0\"\nwasm = \"plugin.wasm\"\n\n{section}\nkey = \"targets\"\ntitle = \"Targets\"\ntype = \"list\"\ndefault = [\"example\"]\n"
            )
        };
        let session = Manifest::parse(&fields("[[contributes.session_types]]\nid = \"shell\"\nname = \"Shell\"\n\n[[contributes.session_types.fields]]")).unwrap();
        let errors = session.validate(|_, _| true);
        assert_eq!(errors, ["session_types.shell.fields.targets: List is only allowed in the plugin settings"], "{errors:?}");
        // A list is a plugin setting; only the profile editor's fields keep to its types.
        let setting = Manifest::parse(&fields("[[contributes.settings]]")).unwrap();
        assert!(setting.validate(|_, _| true).is_empty());
    }

    const SECTIONS: &str = r#"
wasm = "plugin.wasm"
capabilities = ["http-server"]

[[contributes.settings]]
key = "a"
title = "A"
type = "bool"
section = "Models"

[[contributes.http_endpoints]]
id = "mcp"
default_port = 4567
section = "MCP"

[[contributes.panels]]
id = "providers"
title = "Providers"
place = "settings"
section = "Models"
"#;

    fn with_api(api: &str, rest: &str) -> Manifest {
        Manifest::parse(&format!("id = \"p\"\nname = \"P\"\nversion = \"1.0.0\"\napi = \"{api}\"\n{rest}")).unwrap()
    }

    #[test]
    fn sections_need_api_1_1() {
        let m = with_api("1.1", SECTIONS);
        assert_eq!(m.validate(|_, _| true), Vec::<String>::new());
        assert_eq!(m.contributes.settings[0].section.as_deref(), Some("Models"));
        assert_eq!(m.contributes.http_endpoints[0].section.as_deref(), Some("MCP"));
        assert_eq!(m.contributes.panels[0].section.as_deref(), Some("Models"));
        assert_eq!(with_api("1.0", SECTIONS).validate(|_, _| true), ["section needs api 1.1 or later"]);
        let bad = SECTIONS.replace("place = \"settings\"", "place = \"sidebar\"").replace("section = \"MCP\"", "section = \" \"");
        assert_eq!(
            with_api("1.1", &bad).validate(|_, _| true),
            ["http_endpoints.mcp: section must not be empty", "panels.providers: section is only allowed with place = \"settings\""]
        );
        let field = "wasm = \"plugin.wasm\"\n[[contributes.session_types]]\nid = \"s\"\nname = \"S\"\n[[contributes.session_types.fields]]\nkey = \"h\"\ntitle = \"H\"\ntype = \"string\"\nsection = \"X\"\n";
        assert_eq!(with_api("1.1", field).validate(|_, _| true), ["session_types.s.fields.h: section is only allowed in the plugin settings"]);
    }

    #[test]
    fn unreleased_api_loads_only_when_allowed() {
        let v = semver::Version::new(0, 2, 0);
        let released = format!("{}.{}", RELEASED_API.0, RELEASED_API.1);
        let latest = format!("{}.{}", API_VERSION.0, API_VERSION.1);
        assert!(!with_api(&released, "").unreleased_api());
        assert_eq!(with_api(&released, "").incompatibility(&v, false), None);
        let m = with_api(&latest, "");
        assert_eq!(m.unreleased_api(), API_VERSION > RELEASED_API);
        assert_eq!(m.incompatibility(&v, true), None);
        if API_VERSION > RELEASED_API {
            assert_eq!(m.incompatibility(&v, false).unwrap(), format!("needs plugin API {latest}, not released in this version"));
        }
        assert!(with_api("1.9", "").incompatibility(&v, true).unwrap().contains(&format!("this version supports {latest}")));
        assert!(!with_api("2.0", "").unreleased_api());
    }
}
