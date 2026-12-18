# Tabby RS Plugin API 1.1 reference

The interfaces of plugin API 1.1, by area: what each does, its functions, the capability it needs and the rules the host applies. What 1.1 adds to 1.0 is marked "(1.1)"

- A plugin is a WebAssembly component that imports the host interfaces (`tabby:plugin@1.1.0`) and exports the interfaces it implements
- The WIT files in `crates/tabby-plugin-manifest/wit/` are the authoritative signatures; the signatures here are summaries. Conventions for types and errors are in 1.4

## Overview

| Area | Contents | Main interfaces | Capabilities |
|---|---|---|---|
| 1 Plugin package | Manifest, versions, activation and lifecycle, interface conventions | `plugin.toml`, `lifecycle` | — |
| 2 Configuration | Plugin settings, secrets, color schemes and UI themes | `config`, `app` | — |
| 3 Windows and UI | Commands, hotkeys, toolbar, context menus, status bar, panels, notifications and attention, clipboard, file dialogs and links, application state and running in the background | `commands`, `ui`, `panel`, `panels`, `menus`, `app` | `notify`, `clipboard-read`, `clipboard-write`, `background` |
| 4 Tabs and sessions | Queries and events, opening and layout, background sessions, restoring after restart | `sessions` | `sessions` |
| 5 Terminal and shell | Reading, output subscription, writing, shell integration, running commands, middleware | `terminal`, `output-transform`, `input-transform` | `terminal-read`, `terminal-write`, `terminal-transform` |
| 6 Profiles and session types | Profiles and groups, providing profiles, declaring session types, their lifecycle and restoring | `profiles`, `profile-provider`, `session-types`, `session-out` | `profiles`, `profiles-write` |
| 7 Processes, SSH and serial ports | Local processes, SSH exec, SSH port forwards, serial ports, streams | `process`, `ssh`, `serial`, `streams` | `process`, `ssh-exec`, `ssh-forward`, `serial` |
| 8 Files | Local files, SFTP, transfers | `files` | `files`, `sftp` |
| 9 Network | HTTP client, TCP, local HTTP endpoints | `net`, `http-server` | `network`, `http-server` |
| 10 Data and runtime | Data folder, timers, log, async model and events | `timers`, `log`, `events` | `storage` |
| 11 Translations | `.po` files, translation | `i18n`, `app.language` | — |
| 12 Security and resources | Sandbox, permissions, input sources and UI marks, limits | — | — |
| Appendix A | Terminal features (behavior of the host terminal, not functions) | — | — |

## 1 Plugin package

### 1.1 Folder and manifest

```
my-plugin/
├─ plugin.toml          # the manifest
├─ plugin.wasm          # the component; a purely declarative plugin (color schemes, themes, hotkeys only) has none
├─ locales/<language>.po # translations, see 11
└─ icons/, themes/ …    # files the manifest refers to
```

```toml
id = "session-log"                 # [a-z0-9-]; the tabby- prefix is reserved for official plugins; third parties are advised to use <account>-<name>
name = "Session Log"               # not translated
version = "1.0.0"                  # semver
api = "1.0"                        # plugin API version
app = ">=0.3.0"                    # minimum application version
description = "Records terminal output to files"
authors = ["..."]
license = "MIT"
repository = "https://github.com/..."
activate = "on-demand"             # or "startup"
capabilities = ["terminal-read", "storage", "network", "process", "ssh-exec"]
events = ["session-opened", "session-closed"]   # events to receive, see 10.4
observe = "all"                    # see 5.2
network_hosts = ["api.example.com"]  # network targets, see 12.2
process_programs = ["docker"]        # programs process may start, "*" allowed
ssh_programs = ["docker"]            # programs ssh-exec may run, "*" allowed
memory_mib = 64                    # memory limit, default 64, at most 1024
wasm = "plugin.wasm"

[meta]                             # for display, any keys: icon, categories, screenshots, homepage

[[contributes.commands]]           # each contributes table is described in its section
id = "toggle"
title = "Log this terminal"
```

- Unknown top-level fields are errors; `[meta]` takes any key
- The manifest file name is `plugin.toml`
- Ids in `contributes` do not include the plugin id; the host builds the full name: `<plugin id>.<id>` for commands, status bar items and panels, `<plugin id>:<id>` for session types
- `id`, `name`, `version` and `api` are required. `id` is 1-64 characters of `[a-z0-9-]` starting with a letter or digit. `app` is an optional application version requirement, `activate` defaults to `on-demand`, `memory_mib` defaults to 64 and ranges over 1-1024
- `events` declares the broadcasts to receive, `observe` the way of subscribing to output, and `capabilities` with the three target lists limit what calls may reach (see 5.2, 10.4, 12.2)

### 1.2 Versions

- The host loads plugins whose `api` is 1.x up to the API it supports (1.1). Within 1.x, versions only add interfaces and functions and never change existing types, so 1.x components need no rebuild (extension rules in 1.4): a component built for `tabby:plugin@1.0.0` runs on a 1.1 host
- `api` must be the version of the WIT package the component was built with (`tabby-plugin check`); a manifest field added in a later 1.x (such as `section`, 2.1) needs that `api`
- An API the host supports but whose SDK is not released yet (above the released API, `RELEASED_API` of `tabby-plugin-manifest`) runs only in development builds of the application, or with the environment variable `TABBY_PLUGIN_API_UNRELEASED=1`. Otherwise the plugin does not load, Installed saying "needs plugin API <version>, not released in this version", and the plugin index does not offer versions of that API for installing or upgrading. The changes not released yet are listed in `PENDING_CHANGES.md` of the SDK
- On load the host checks `api` and the manifest against the component's actual imports and exports; on a mismatch it refuses to load the plugin and says why under Installed
- A plugin exports only the interfaces it uses; the host looks exports up one by one and does not call missing ones. A component that imports a function returning a `request-id` or `stream-id` without exporting `request-events` is refused

### 1.3 Activation and lifecycle

| When | What happens |
|---|---|
| `activate = "on-demand"` (default) | Instantiated the first time it is needed: a command runs, a panel or session type opens, the plugin's settings page opens, an HTTP endpoint gets its first request, or an event declared in `events` arrives |
| `activate = "startup"` | Instantiated after the application's first frame; plugins declaring `terminal-transform` always start this way (middleware must be in place before sessions start) |
| Before instantiation | The host queues the `observe = "all"` output copies (limit as in 5.2) and delivers them first after instantiation |
| Enable, disable, uninstall, upgrade | Take effect while running, without restarting the application; disabling and uninstalling close the plugin's panels, session type terminals, background sessions and HTTP endpoints |
| Crash (trap, timeout, out of memory) | The instance is dropped; Installed shows "Crashed: <reason>" and offers Restart; session type terminals show why they ended and can reconnect; background sessions stay with their owner, and the restarted instance can use them again |
| Exports `lifecycle.start()`, `stop()` | `start` is called after instantiation; `stop` before disable, uninstall, upgrade and application exit (at most 500 ms, to save state), not after a crash |
| Development folders | Plugins in folders added in the settings are marked Dev, show their log and can be reloaded by hand; after a rebuild they reload right away when their permissions have not grown |

### 1.4 Interface conventions

**Ids**

| Type | Description |
|---|---|
| `session-id` = `u64` | A session, unique while the application runs |
| `request-id` = `u32` | One counter per plugin, shared by every asynchronous request (opening sessions, dialogs, secrets, clipboard, files, HTTP, jobs, timers, `yield-now`); the SDK executor wakes futures by it |
| `stream-id` = `u32` | A process, TCP or serial stream |
| `panel-instance` = `u32` | An open panel |

**Errors**

- Functions that can fail return `result<T, error>`, with `record error { code: string, message: string }`; `message` is meant for people
- General codes:

| Code | Meaning |
|---|---|
| `denied` | No capability, or the target is outside the manifest's lists |
| `not-found` | The session, profile, file, request or other target does not exist |
| `invalid` | An argument is not valid |
| `busy` | The target is in use |
| `closed` | The session, stream or connection has ended |
| `full` | A buffer is full; retry later, a `writable` event follows when there is room |
| `limit` | A resource limit (12.4) |
| `locked` | The vault is locked and the user cancelled unlocking |
| `cancelled` | The user or the plugin cancelled |
| `unavailable` | Not supported here (for example no shell integration, or not on this platform) |
| `failed` | Any other failure; see `message` |

- Some functions return finer codes, listed in their sections: `full-screen`, `no-shell-integration` and `multiline-unsupported` (5.5), `channel-refused` (4.2). The SDK maps codes to a `#[non_exhaustive]` enum with `Other(String)`

**Synchronous and asynchronous**

- Reads of state (`sessions.list`, `terminal.read` and others) return snapshots synchronously
- A synchronous return from a write (`rename`, `focus`, `set-status-text` and others) only means the host accepted it; the outcome shows in the corresponding event
- Calls that wait for IO or the user return a `request-id`, and the result arrives as an event (10.4)

**Extension rules** (how 1.x evolves)

- Arguments a plugin passes that may gain options later are resources with constructors (such as `http-request`, `process-spec`, `open-options`): the constructor takes what is required and methods set the rest; a new option is a new method
- Snapshots the host returns (`session-info`, `command-record`, `file-stat` and others) are records, complete in 1.0; a new field comes as a new function returning a new record (such as `sessions.get-v2`), merged into one struct by the SDK
- Enumerations that may grow are `string`: input sources, shell states, session `kind`, error codes, panel event names
- Structured content a plugin returns to the host (view trees, menu items, profiles) is JSON; the host ignores unknown fields and uses defaults for missing ones
- New events go into new event interfaces (10.4); functions and types of existing exported interfaces stay the same

## 2 Configuration

### 2.1 Plugin settings

| Interface | Purpose | Capability |
|---|---|---|
| `[[contributes.settings]]` | Declares settings: `key`, `title`, `type`, `description`, `default`, `options`, `section` (1.1) | — |
| `config.get-settings() -> string` | Reads the plugin's own settings (a JSON object, with defaults, without secret values) | — |
| `config.set-settings(json) -> result<_, error>` | Replaces the plugin's own settings | — |
| Event `settings-changed` | The user changed the settings on the settings page | — |

- Setting types: `string`, `bool`, `number`, `enum` (`options` lists the values), `secret`, `folder`, `file`, `color` (`#rrggbb`), `list` (a list of strings)
- The host draws the settings page from the declarations, in the Plugins group at the bottom of the settings navigation, sorted by English name. A plugin can add its own content with a `settings` panel (3.6), shown below the declared settings
- `section` (1.1) groups the page under headings. Settings, local HTTP endpoints (9.3) and settings panels (3.6) without a section come first, laid out as without sections; then one heading per section, in the order the sections first appear in the settings (in declaration order), then the HTTP endpoints, then the settings panels. Under its heading a section shows its HTTP endpoints (with the keep-alive switch of 3.10 when the first endpoint is in it), its settings, then its settings panels. The heading is translated like `title` (11). A section must not be empty; it needs `api = "1.1"` or later
- `folder` and `file` are chosen by the user on the settings page; the plugin cannot change them. In WASI a folder is mounted at `/folders/<key>`; for a file setting `/files/<key>` is a folder holding the chosen file under its own name (`/files/<key>/<file name>`). In Rust use `config::folder(key)` and `config::file(key)` for the paths
- Values must be representable in TOML (no null)
- `#[derive(Settings)]` checks that the struct's fields are declared in the manifest and that their types match: `bool` for `bool`, a number type the SDK supports for `number`, `Vec<String>` for `list`, `String` for the other non-secret types; each may be wrapped in `Option`

### 2.2 Secrets

| Interface | Purpose | Capability |
|---|---|---|
| Setting with `type = "secret"` | Entered by the user on the settings page, stored in the vault or the system keyring; the configuration file keeps only a reference | — |
| `config.secret-get(key) -> result<request-id, error>` | Reads one of the plugin's secrets; the result is the `secret` event with `result<option<string>, error>` | — |
| `config.secret-set(key, option<string>) -> result<request-id, error>` | Writes or deletes one of the plugin's secrets (such as a generated token); result as above | — |

- Asynchronous: when the vault is locked the host shows the unlock dialog, and cancelling it returns `locked`; keyring access does not block the plugin
- Secrets are separated by plugin id; a plugin cannot read the secrets of other plugins or of the application
- Keys can be generated at run time: `[a-z0-9._-]`, at most 64 characters. The `key` of a `type = "secret"` setting shares this namespace with `secret-get`
- At most 256 secrets per plugin, each at most 64 KiB

### 2.3 Color schemes and UI themes

| Interface | Purpose | Capability |
|---|---|---|
| `[[contributes.color_schemes]]` `path` | A terminal color scheme file, listed with the color schemes | — |
| `[[contributes.ui_themes]]` `path` | A UI theme file, listed with the themes | — |
| `app.theme() -> theme-info` | The current UI theme: dark or light, accent color | — |
| Event `theme-changed` | The theme changed | — |
| `sessions.set-color-scheme(id, option<string>) -> result<_, error>` | A terminal color scheme for one session (such as red for production hosts); `none` restores the profile's; not saved in the configuration | `sessions` |

- Backup and sync of the application configuration are provided by the host (Settings → Config sync); plugins cannot read or write the application's configuration file

## 3 Windows and UI

The UI a plugin draws appears only at the extension points below, each with a plugin mark drawn by the host; the host offers no confirmation dialog to plugins

### 3.1 Commands

| Interface | Purpose | Capability |
|---|---|---|
| `[[contributes.commands]]` `id`, `title` | Declares a command, listed in the command palette; a plugin's commands come only from its manifest | — |
| Export `commands.run(id, args, ctx) -> result<_, string>` | Runs a command; `args` is JSON (dynamic menu items and notification clicks may carry arguments; direct clicks on toolbar buttons and status bar items give `null`); the error text is shown as a notification | — |
| `command-context` | `window`, `tab`, `session` (the focused terminal), `selection` (the selected text, needs `terminal-read`), `source` (`palette`, `hotkey`, `menu`, `toolbar`, `status-bar`, `notification`) | — |

- Commands run from the command palette, a hotkey, or a direct click on a toolbar button or status bar item get `args = null`; menu items and notification clicks can carry arguments. `command-context.window` is always given when there is a window
- The full command name is `<plugin id>.<id>` (1.1); a set of similar commands (such as "run quick command 1–9") is declared one by one in the manifest

### 3.2 Hotkeys

| Interface | Purpose | Capability |
|---|---|---|
| `[[contributes.hotkeys]]` `command` or `action`, `keys` | Default hotkeys: `command` is a command of the plugin, `action` a built-in action (such as `next-tab`), one of the two; the user can change them in the hotkey settings | — |

- On a conflict with an existing application hotkey the application's wins, and the settings page marks the conflict

### 3.3 Toolbar buttons

| Interface | Purpose | Capability |
|---|---|---|
| `[[contributes.toolbar_buttons]]` `command`, `title`, `icon`, `weight`, `menu` | Tab bar buttons; `weight ≤ 0` on the left, `> 0` on the right; with `menu = true` a click opens a menu (3.4) | — |
| `ui.set-toolbar-button(command, title: option<string>, enabled) -> result<_, error>` | Changes the title (`none`: the manifest's) and the enabled state | — |

### 3.4 Context menus

| Interface | Purpose | Capability |
|---|---|---|
| `[[contributes.context_menu]]` `command`, `label`, `context` | Static menu items; `context` is `terminal` or `tab` | — |
| Export `menus.items(location, ctx) -> string` | Dynamic menu items (a JSON array); locations `terminal`, `tab`, `toolbar-button:<command>` | — |
| Menu item | `label`, `command`, `args` (any JSON value, serialized and passed as the `args` of `commands.run`), `check` (`none`, `checkbox`, `radio`), `checked`, `enabled`, `children` (a submenu) | — |

### 3.5 Status bar

| Interface | Purpose | Capability |
|---|---|---|
| `[[contributes.status_bar]]` `id`, `text`, `command`, `alignment` | An item in the status bar at the bottom of the window; a click runs the command | — |
| `ui.set-status-text(id, text) -> result<_, error>` | Changes the text | — |

- The status bar shows only when it has content; the host's own count of background sessions is shown there too (4.3)

### 3.6 Panels

| Interface | Purpose | Capability |
|---|---|---|
| `[[contributes.panels]]` `id`, `title`, `place`, `icon` | Declares a panel; `place`: `sidebar` (right side of the window, one per window), `tab` (a tab of its own, one per open), `settings` (in the plugin's settings page); a `settings` panel can have a `section` (1.1), placed as in 2.1 | — |
| `panel.open(id, arg) -> result<panel-instance, error>` | Opens a panel | — |
| `panel.close(instance)` | Closes it | — |
| `panel.invalidate(instance) -> result<_, error>` | Asks for a redraw, at most 10 times a second, requests in between merged | — |
| `panel.set-title(instance, title) -> result<_, error>` | The title of a tab panel (kept when the user renamed it) | — |
| Exports `panels.open(instance, id, place, arg)`, `close(instance)` | An instance opened, closed | — |
| Export `panels.render(instance) -> string` | Returns the view tree as JSON | — |
| Export `panels.on-event(instance, event)` | Element events: `click`, `activate`, `change`, `submit`, `toggle`, `select`, `expand`, `sort`, with the element `key` and a JSON value | — |
| Export `panels.item-menu(instance, key) -> string` | The context menu of a list item or table row (JSON, as in 3.4) | — |

View tree elements (drawn by the host with the application theme; plugins cannot give color values):

| Element | Properties |
|---|---|
| `column`, `row` | `gap`, `padding`, `align`; `column` also `scroll` |
| `group` | `title`, `expanded` |
| `separator`, `spacer` | — |
| `heading` | `text` |
| `text` | `text`, `tone`, `size`, `bold`, `mono`, `wrap`, `selectable` |
| `badge` | `text`, `tone` |
| `icon` | `name` (a built-in icon) or `file` (an SVG in the package), `tone` |
| `button` | `label`, `icon`, `kind`, `enabled` |
| `input` | `value`, `placeholder`, `password`, `multiline`, `enabled` |
| `checkbox` | `label`, `checked`, `enabled` |
| `select` | `options`, `value`, `enabled` |
| `list` / `item` | `selectable`, `selected` / `title`, `description`, `icon`, `tone`, `badge` |
| `table` / `row` | `columns` (`[{title, width, align, sortable}]`), `sort` (`{column, descending}`), `selectable`, `selected` / `key`, `cells`, `tone` |
| `progress` | `value` (0–1; without it the progress is indeterminate) |
| `sparkline` | `values`, `tone` |

- The view tree is JSON, so 1.x can add elements and properties without the type freeze; the SDK has view tree builders
- At most 16 panel instances per plugin

### 3.7 Notifications and attention

| Interface | Purpose | Capability |
|---|---|---|
| `ui.notify(title, body, on-click: option<command-call>) -> result<_, error>` | Shown inside the window when the application is in the foreground, as a desktop notification otherwise; at most 5 a second, the rest dropped; a click runs a command of the plugin (`source = notification`) | `notify` |
| `sessions.set-attention(session, on) -> result<_, error>` | The attention mark on the tab, cleared when the user focuses the session | `sessions` |

### 3.8 Clipboard

| Interface | Purpose | Capability |
|---|---|---|
| `ui.clipboard-read() -> result<request-id, error>` | Reads text; the result is the `clipboard` event with `result<string, error>` | `clipboard-read` |
| `ui.clipboard-write(text) -> result<_, error>` | Writes text | `clipboard-write` |

### 3.9 File dialogs and links

| Interface | Purpose | Capability |
|---|---|---|
| `ui.open-file() -> result<request-id, error>` | Asks the user for a file and reads it (at most 8 MiB); the result is the `file-opened` event with `result<opened-file, error>` | — |
| `ui.save-file(name, data, append) -> result<request-id, error>` | Asks the user where to write; the result is the `file-saved` event with `result<string, error>` | — |
| `ui.open-url(url) -> result<_, error>` | Opens an http or https link in the system browser | — |

- `open-url` can only be called while handling a user action (command, menu, panel event, notification click); at other times it returns `denied`

### 3.10 Application state and running in the background

| Interface | Purpose | Capability |
|---|---|---|
| `app.version() -> string` | Application version | — |
| `app.platform() -> platform-info` | `os` (`windows`, `macos`, `linux`), `arch`, `home` (the user's home folder) | — |
| `app.language() -> string` | Interface language code | — |
| `app.utc-offset() -> s32` | Seconds of the local time zone east of UTC (the WASI clock is UTC) | — |
| `app.focused() -> bool` | Whether a window of the application is in the foreground | — |
| `app.keep-alive(on) -> result<_, error>` | Asks to keep running after the last window closes | `background` |

- `keep-alive` takes effect only while the user has turned on "Keep running after closing the last window", drawn by the host in the plugin's settings. Closing the last window then leaves the application in the tray on Windows and in the Dock on macOS; on Linux it asks "<plugin> is still running." with Minimize and Quit
- With no window, background sessions keep running; when the plugin opens a session in a tab, the host opens a new window

## 4 Tabs and sessions

A session is a terminal (local, SSH, telnet, serial, a plugin session type) or a background session; its id is unique while the application runs, and its `key` is stable across restarts

### 4.1 Queries and events

| Interface | Purpose | Capability |
|---|---|---|
| `sessions.list() -> list<session-info>` | Every session, including background sessions | — |
| `sessions.get(id) -> result<session-info, error>` | One session | — |
| Events `session-opened`, `session-closed`, `session-focused`, `session-blurred`, `session-changed` (title, connection state, cwd, shell state or job changed), `session-resized`, `session-bell` | Session events, with the session | — |

`session-info`:

| Field | Description |
|---|---|
| `id`, `key` | The id for this run; the key stable across restarts |
| `title` | Tab title |
| `kind` | `local`, `ssh`, `telnet`, `serial`, `<plugin id>:<type id>` |
| `profile-id`, `profile-name` | The profile it was opened from |
| `host`, `user` | From the profile and the connection |
| `os` | Reported by the shell integration, when present |
| `cwd`, `cwd-host` | Current folder and host name reported with OSC 7 |
| `shell` | Shell state (5.4) |
| `job` | The running job: plugin, command, start time (5.5) |
| `connected`, `focused`, `visible` | Connected; has keyboard focus; in the visible area of a window |
| `background-owner` | The plugin owning a background session |
| `window`, `tab`, `columns`, `rows` | Its window and tab; terminal size |

- `title` often contains the running command and `cwd` reveals the folder structure; reading session info needs no capability (12.2)

### 4.2 Opening and layout

| Interface | Purpose | Capability |
|---|---|---|
| `sessions.open(options: open-options) -> result<request-id, error>` | Opens a session; result event below | `sessions` |
| `sessions.focus(id)` | Focuses it: switches to its window, tab and pane and moves the keyboard focus there | `sessions` |
| `sessions.show(id)` | Makes it visible: switches to its tab in its window without raising the window or moving the keyboard focus | `sessions` |
| `sessions.move-to(id, place)` | Moves it within its window to another tab or split position (`next-to` must be in the same window); this is also how a background session goes into a tab (in the window of `next-to`) | `sessions` |
| `sessions.rename(id, title)` | Changes the tab title | `sessions` |
| `sessions.reconnect(id)` | Reconnects | `sessions` |
| `sessions.close(id)` | Closes | `sessions` |
| `sessions.reopen-closed() -> result<request-id, error>` | Reopens the most recently closed tab; result as for `open` | `sessions` |
| `sessions.pick-profile() -> result<request-id, error>` | Opens the host's profile picker; the result is the `profile-picked` event with `option<string>` | `sessions` |

The functions above without a listed result return `result<_, error>`

- `open-options` (resource): constructed with a target; position, cwd and activation can be set
  - Targets: `profile(id)`, `quick-connect("user@host:port")`, `local-shell(option<profile id>)`, `shell-on(session)` (a new shell on that session's host; over SSH a new channel of the same connection), `session-type(type-id, options)` (a session type of this plugin)
  - `place` (resource): `kind` is `tab`, `split-right`, `split-left`, `split-bottom`, `split-top` (named like the hotkey actions) or `background`; `next-to` is the reference session (the focused one by default); `ratio` is the share of the new pane, 0.1–0.9
  - `activate` (default true): with false a new tab opens in the background and a split does not take the keyboard focus
  - `cwd`: for local shells the start folder; over SSH (including `shell-on`) the host runs `cd -- '<cwd>'` once the shell integration is ready, and the session opens as usual if that fails; `session-info.cwd` gives the actual folder
- Result event `open-result(request, state)`: `opened(id)`; `waiting-for-user(id)` (the user handles a host key, password or keyboard-interactive prompt in that session, then `opened` or `failed` follows); `failed(error)`, with code `channel-refused` when the SSH server refuses a new channel
- A request to open in a tab when there is no window opens a new window

### 4.3 Background sessions

- A session opened with `place.kind = background` is a real terminal (a local pty or a new SSH channel), with full terminal state and shell integration, in no tab
- It belongs to the plugin that opened it and to no window (closing windows does not affect it, and it keeps running with no window). It closes when the plugin is disabled or uninstalled and stays when the plugin crashes; an SSH background session ends with its connection
- The status bar shows the number of background sessions; clicking it lists their names, owning plugins, hosts, running commands and durations, where each can be opened (put into a tab) or closed. Once the user opens one it becomes a normal session, which ends when its tab closes
- At most 16 per plugin

### 4.4 Restoring after restart

- Tabs of session types are restored when the application restarts (6.5); whether normal terminal tabs are restored depends on the application settings, without the plugin
- Restored tabs keep their `key`; a plugin finds a session it recorded before the restart by its `key`
- Only the tabs of the startup window are restored

## 5 Terminal and shell

### 5.1 Reading

| Interface | Purpose | Capability |
|---|---|---|
| `terminal.read(id, first: option<u64>, count) -> result<lines, error>` | Reads the screen and scrollback as plain text; without `first`, the last `count` lines | `terminal-read` |
| `terminal.selection(id) -> result<option<string>, error>` | The selected text | `terminal-read` |
| `terminal.size(id) -> result<term-size, error>` | Columns, rows, scrollback lines, whether the alternate screen is on, cursor position (absolute line and column) | — |

- Line numbers are absolute: counted from the start of the session and not renumbered when the scrollback drops its oldest lines. `lines` returns `first`, `last` (inclusive) and `oldest`, the oldest line still readable
- Trailing whitespace is removed; a wide character counts as one character

### 5.2 Output subscription

| Interface | Purpose | Capability |
|---|---|---|
| Manifest `observe = "all"` | Queues output copies of every session from its start, so the beginning of restored tabs is not lost | `terminal-read` |
| `terminal.observe(id, on) -> result<_, error>` | Starts or stops the subscription to one session | `terminal-read` |
| Event `output(id, chunks: list<output-chunk>)` | Copies of session output; `output-chunk { time-ms, data }`, where `time-ms` is the UTC millisecond at which the host read the data from the transport | `terminal-read` |
| Event `output-dropped(id, bytes)` | A backlog over 1 MiB was dropped; reports how much | `terminal-read` |

- Copies are taken from the raw output before the plugins' middleware (so they hold nothing other plugins added) and are delivered in batches asynchronously, without blocking the session
- There is no copy of the input stream

### 5.3 Writing

| Interface | Purpose | Capability |
|---|---|---|
| `terminal.write(id, data) -> result<_, error>` | Input to a session, as if typed; any session | `terminal-write` |

- The input source of written data is `plugin` (12.3): host features triggered by keys (such as filling in the sudo password) do not react to it, and session types receive it with source `plugin`

### 5.4 Shell integration

The host parses OSC 133 (prompt, input start, command start, command end with exit code), OSC 633 (VS Code) and OSC 7 (cwd), and keeps a shell state and command records for each session; the user sees a mark in the left margin for each command (succeeded, failed, running)

| Interface | Purpose | Capability |
|---|---|---|
| `session-info.shell` | `ready`, `busy`, `full-screen`, `unknown` | — |
| `terminal.commands(id, count) -> result<list<command-record>, error>` | The last commands, oldest first: command line, cwd, exit code, start and end time, line range of the output, who ran it (the user, or a plugin id) | `terminal-read` |
| Events `command-started(id, record)`, `command-finished(id, record)` | A command started, ended | `terminal-read` |
| `terminal.integrate(id) -> result<_, error>` | Injects the integration into the current shell (for when it is lost after `sudo -i` or ssh from inside the terminal) | `terminal-write` |

Shell states:

| State | Condition |
|---|---|
| `ready` | At an empty prompt: since the input start mark the host forwarded no input to the session, and during the previous command it forwarded nothing that would become typeahead (typeahead shows on the new input line; Ctrl+C, Ctrl+Z, Ctrl+\, Ctrl+D, focus reports and input to full-screen programs do not count); and the alternate screen is off |
| `busy` | A command is running, or the input line may have content |
| `full-screen` | Alternate screen (vim, less, top and others) |
| `unknown` | No integration (cmd, network devices, not injected or injection failed) |

Injection:

- Local bash, zsh, fish and PowerShell: injected at start (through arguments or environment variables); cmd has no integration
- SSH and WSL: the global setting Settings → SSH → "Inject shell integration automatically" (on by default) and the profile option "Shell integration" (Use global setting / On / Off); supports bash, zsh, fish and PowerShell; telnet and serial are never injected
- Rules of injection by typing: after the shell channel opens, `$SHELL` is read through an exec channel; after 400 ms of output silence an activation line with history protection is typed; the user's keys meanwhile are queued and sent in order afterwards; the echo between the input and the ready mark is hidden, and if no ready mark comes within 8 s the hidden content is shown as is; if the first prompt after injection has no input start mark (such as an rc file that starts tmux), the state becomes `unknown` without retrying
- `integrate` runs whenever the alternate screen is off (including `busy`: after `sudo -i` or ssh from inside the terminal the outer command is still running) and returns `full-screen` on the alternate screen; marks of the inner shell are recorded as a nested level, and the outer state returns when the inner shell exits
- When SSH injection fails (such as a login that starts tmux) `open-options.cwd` is not applied; `session-info.cwd` gives the actual folder

### 5.5 Running commands

| Interface | Purpose | Capability |
|---|---|---|
| `terminal.run(id, command) -> result<request-id, error>` | Runs a command line in the session's shell; returns the job id | `terminal-write` |
| `terminal.job-read(job, offset: u64, max: u32) -> result<job-chunk, error>` | Reads job output from an offset: `text`, `next` (the offset to read from next), `dropped-before` (output before this offset was dropped) | `terminal-write` |
| `terminal.job-release(job)` | Frees the job output the host keeps | `terminal-write` |
| `terminal.cancel(job) -> result<_, error>` | Sends Ctrl+C once to a running job of this plugin | `terminal-write` |
| Event `job-output(job, text, skipped)` | New output, line by line | `terminal-write` |
| Event `job-finished(job, exit, duration-ms, truncated, user-input)` | The job ended | `terminal-write` |

- Runs only when the shell is `ready`; the check and the write are one step. Otherwise it returns an error right away: `busy` (including a job of another plugin running, `session-info.job` tells whose), `full-screen`, `no-shell-integration`, `multiline-unsupported`, `closed`. The host does not run the command elsewhere, and does not send Ctrl+C or clear the input line to make room
- One job per session at a time
- Writing: when the terminal has bracketed paste on, the command is written as a bracketed paste followed by Enter; without it only single-line commands are accepted
- The command runs in the user's own shell: `cd`, `export` and `source` persist, it goes into the shell history, and the user sees the command and its output. Its mark in the left margin names the plugin (hovering shows "Run by <plugin>"), and the scrollbar has a matching mark
- Output: the screen content between command start and end, as plain text (no escape sequences); a line is sent when the cursor leaves it, and the rest when the command ends. The host keeps the last 1 MiB of each job for `job-read`, and `truncated` tells that output was cut. Pending `job-output` events are merged; beyond 1 MiB the earlier part is dropped and counted in `skipped`, and `job-read` has the full kept output
- Job output is kept until `job-release` or until the session closes; each plugin keeps at most 16 finished jobs, releasing the oldest beyond that
- `user-input`: whether the user typed into this terminal during the job (to tell a user's Ctrl+C from the program ending by itself)
- The user can use the terminal as usual while a job runs; whether `cancel` ended the job is told by the following command end mark
- When the end mark arrives before the last lines of output (Git Bash under ConPTY), the job ends at the next prompt and the output until then still belongs to it. Windows' own conhost (when the bundled ConPTY is not used) writes the next prompt's mark before the last line of output, so that line may be missing from the job output

### 5.6 Middleware

| Interface | Purpose | Capability |
|---|---|---|
| Export `output-transform.from-session(id, data) -> list<u8>` | Rewrites session output (before the screen) | `terminal-transform` |
| Export `input-transform.from-terminal(id, data) -> list<u8>` | Rewrites user input (before the session) | `terminal-transform` |
| `terminal.emit(id, direction, data) -> result<_, error>` | Sends data from the plugin's own middleware stage at any time: `to-terminal` toward the screen, `to-session` toward the session | `terminal-transform` |

- Called in batches on the session thread. When waiting for the instance takes over 5 ms or the call over 20 ms, the batch passes unchanged and is counted (a call still running then finishes in the background and its result is dropped; batches meanwhile pass unchanged and are not counted); after 5 such batches in a row the plugin's middleware is turned off and Installed says why
- The two directions are two export interfaces, and only exported directions join the session pipeline; the middleware of several plugins is chained in the order they were enabled
- Input source: `emit(_, to-session, _)` has source `plugin`; when `from-terminal` returns something other than its input, the batch's source becomes `plugin`
- When a session type declares `transform = false` (6.3), other plugins' middleware is not attached to its sessions

## 6 Profiles and session types

### 6.1 Profiles and groups

| Interface | Purpose | Capability |
|---|---|---|
| `profiles.list() -> result<string, error>` | Every profile and group (JSON `{"profiles": [...], "groups": [...]}`): the profiles of the configuration and the built-in ones (local shells and others, with `"builtin": true`, not changeable with `apply`); without secret fields, without the dynamic profiles of `profile-provider` | `profiles` |
| `profiles.get(id) -> result<string, error>` | One profile or group | `profiles` |
| `profiles.apply(changes) -> result<list<string>, error>` | A batch of creations, changes and removals, written to the configuration at once; returns the id of each; a plugin can change and remove only its own profiles and groups | `profiles-write` |
| Event `profiles-changed` | A profile or group changed | `profiles` |

- Removing a group ungroups its profiles and moves its subgroups to its parent group
- The profile schema is part of the API, published with the SDK and separate from the configuration file's internal structure: `id`, `name`, `type`, `group`, `icon`, `color`, `options` (fields per type), `source` (read-only: the id of the plugin that wrote it, empty for profiles the user created); groups have `id`, `name`, `parent`
- Each change is `upsert(json)` or `remove(id)`; `upsert` merges into the existing entry as a JSON merge patch (creating one when there is no `id` or the id is unknown), and the host keeps fields it does not know as they are
- The host validates the batch; when any entry is invalid nothing is written and the reason is returned
- Secret fields can be written but not read back. After `apply` returns, the host stores passwords in the vault or the system keyring (showing the unlock dialog when the vault is locked); when the user cancels or saving fails, a notification tells the user that the profile's password was not saved, and the plugin gets no error
- Changes are saved at once, as when the user edits them in the settings; when the user edits the same profile in the editor at the same time, the later save replaces the whole entry

### 6.2 Providing profiles

| Interface | Purpose | Capability |
|---|---|---|
| `[[contributes.profiles]]` | Static profile templates: `name`, `type`, `options` | `profiles-write` |
| Export `profile-provider.list() -> string` | Dynamic profiles (such as running containers) as a JSON array; not saved; called when the profile list opens, and the list updates in place when the answer arrives | `profiles-write` |
| `profiles.provider-changed() -> result<_, error>` | Asks the host to call `profile-provider.list` again | `profiles-write` |

- Provided profiles can run local commands, so they need the same capability as writing profiles

### 6.3 Declaring session types

A terminal provided by a plugin: users can create profiles for it and open, split and reconnect it like SSH. The host handles the terminal itself (selection, copy, search, scrolling, dropping files, input methods) and the plugin handles the byte stream

```toml
[[contributes.session_types]]
id = "tcp"
name = "TCP"
icon = "fas fa-plug"          # Font Awesome classes
connectable = true            # can disconnect and reconnect
quick_connect = true          # the profile picker accepts a typed connection
description = "host"          # the field whose value is shown under the profile name
profile = true                # users can create profiles of this type; false: only the plugin opens it (sessions.open)
restore_content = true        # false: on restore the host neither saves nor replays the terminal content, and the plugin redraws it
broadcast = true              # false: multi-focus broadcast skips these panes
transform = true              # false: other plugins' middleware is not attached to these sessions

[[contributes.session_types.fields]]   # fields in the profile editor; types string, bool, number, enum, secret, color; secret fields go to the vault or keyring
key = "host"
title = "Host"
type = "string"
```

- `id`, `name`, `icon`, `connectable`, `quick_connect`, `description`, `fields`
- `profile`, `restore_content`, `broadcast`, `transform` (all true by default)
- `description` is the key of a field that is not `secret`; `quick_connect` requires a `description` field of type `string`

### 6.4 Session type lifecycle

| Interface | Purpose |
|---|---|
| Export `session-types.open(req: open-request) -> result<_, string>` | Opens; `open-request`: `session`, `key`, `type-id`, `options` (JSON of the profile fields, with defaults and secret values), `columns`, `rows`, `reason` (`new`, `restored`, `reconnected`); an error is shown in the terminal and ends the session |
| Export `session-types.input(session, data, source)` | Input typed, pasted or from another source; `source`: `user`, `broadcast`, `plugin` |
| Export `session-types.resize(session, columns, rows)` | The terminal size changed |
| Export `session-types.cleared(session)` | The user ran the host's "Clear terminal"; the terminal content is cleared |
| Export `session-types.close(session)` | The user disconnected or closed the tab; for a connected `connectable` type the host first asks "Disconnect from …?" (as for SSH); not called after `session-out.end` |
| `session-out.output(session, data) -> result<_, error>` | Output to the terminal; returns `full` while 8 MiB the terminal has not read are waiting, then the `session-writable(session)` event follows once there is room, or `session-output-closed(session)` if the session ends; a single block over 8 MiB is `invalid` |
| `session-out.set-title(session, title) -> result<_, error>` | Tab title (the plugin mark always stays) |
| `session-out.end(session, message: option<string>)` | Ends the connection; the terminal shows `message` |

- Calls of one plugin are serialized; callbacks of one session keep their order
- `process.pipe` (7.5) connects a child process straight to the terminal, after which input and output no longer go through the plugin

### 6.5 Restoring and reconnecting session types

- The host saves the type id, the options and the `key`; after a restart it calls `open` again with `reason = restored`, and after a crash or when the user reconnects a `connectable` type with `reason = reconnected`
- For `restored` and `reconnected`, `options` is the value of the last `session-out.set-restore(session, options)` (such as the current conversation id), or the profile's when it was never called

## 7 Processes, SSH and serial ports

### 7.1 Local processes

| Interface | Purpose | Capability |
|---|---|---|
| `process.spawn(spec: process-spec) -> result<stream-id, error>` | Starts a program listed in `process_programs` | `process` |
| `process.resize(stream, columns, rows) -> result<_, error>` | Changes the size of the pty, when there is one | `process` |

- `process-spec` (resource): constructed with `program`; methods set `args` (not through a shell), `env` (not `PATH`, `LD_*`, `DYLD_*`, `PATHEXT`, `COMSPEC`), `cwd` and `pty(columns, rows)` (standard error is mixed into the output)
- The program is looked up in `PATH`; the default cwd is the user's home folder; `streams.close` ends the program and its children
- Child processes are not sandboxed, as the enable confirmation says

### 7.2 SSH exec

| Interface | Purpose | Capability |
|---|---|---|
| `ssh.exec(session, spec: process-spec) -> result<stream-id, error>` | Runs a program listed in `ssh_programs` on the server of a connected SSH session, through an exec channel | `ssh-exec` |

- `args` are quoted one by one for the server's login shell (POSIX, fish, csh); `env` and `cwd` cannot be set; when the connection drops the stream ends with `failed`

### 7.3 SSH port forwards

| Interface | Purpose | Capability |
|---|---|---|
| `ssh.forwards(session) -> result<list<forward>, error>` | Every forward on the connection, including those of the profile | `ssh-forward` |
| `ssh.forward-add(session, forward) -> result<request-id, error>` | Adds a forward; the result is the `forward` event with `result<forward, error>`, holding the actual port | `ssh-forward` |
| `ssh.forward-remove(session, forward) -> result<_, error>` | Submits a removal; success only means it was accepted. The outcome shows in the `forwards-changed` event and `ssh.forwards`; a failed remote removal goes to the host log | `ssh-forward` |
| Event `forwards-changed(session)` | The forwards changed (including the user's changes in the UI) | `ssh-forward` |

- `forward`: `kind` (`local`, `remote`, `dynamic`), `bind-host`, `bind-port` (0 picks a free port), `target-host`, `target-port`
- Forwards a plugin adds are not saved in the profile and end with the connection. The Ports dialog lists them with the plugin name as their description and refreshes while open

### 7.4 Serial ports

| Interface | Purpose | Capability |
|---|---|---|
| `serial.list-ports() -> result<list<port-info>, error>` | Local serial ports: name, description, USB VID/PID | `serial` |
| `serial.open(port, options) -> result<stream-id, error>` | Opens a serial port as a stream | `serial` |

- `options`: `baud`, `data-bits`, `parity` (`none`, `odd`, `even`), `stop-bits`, `flow` (`none`, `software`, `hardware`)
- There is no UDP

### 7.5 Streams

| Interface | Purpose |
|---|---|
| `streams.write(stream, data) -> result<_, error>` | Writes to stdin, the socket or the serial port; returns `full` when the buffer is full, then the `stream-writable(stream)` event follows once there is room |
| `streams.close-input(stream)` | Closes the input side |
| `streams.close(stream)` | Closes the stream (ending the process) |
| `process.pipe(stream, session) -> result<_, error>` | Connects the stream to a terminal of this plugin's session types: output to the terminal, user input and size to the stream; the session ends with the stream |
| Events `stream-data(stream, channel, data)`, `stream-end(stream, end)` | Data (`stdout`, `stderr`; sockets and serial ports have only `stdout`); end: `closed`, `exited(option<s32>)` (none when a signal ended the process), `failed(error)` |

- At most 16 streams per plugin at a time
- Fullness is measured at the actual write target (local pipe or pty, SSH channel, serial port, TCP): `full` is returned once 1 MiB handed to the stream is not yet written to the target

## 8 Files

| Interface | Purpose | Capability |
|---|---|---|
| `files.list(at, path)` | Lists a folder | `files` / `sftp` |
| `files.stat(at, path)` | File info: kind, size, modification time, permissions | `files` / `sftp` |
| `files.read(at, path, offset, max)` | Reads from an offset, at most 4 MiB per call | `files` / `sftp` |
| `files.write(at, path, data, append)` | Writes or appends | `files` / `sftp` |
| `files.mkdir`, `rename`, `remove(recursive)` | Creates a folder, renames, removes | `files` / `sftp` |
| `files.transfer(from, from-path, to, to-path)` | Transfers between local and remote, with progress events | The capability of each side |
| `files.cancel(request)` | Cancels | — |
| Events `file(request, result)`, `transfer-progress(request, done, total)` | Result and progress | — |

- `at`: `local` (this computer, capability `files`) or `sftp(session)` (SFTP of a connected SSH session, capability `sftp`)
- All of the above but `cancel` return `result<request-id, error>`, with the result as an event
- `files` means reading and writing every file of the current user, as the enable confirmation says; a plugin without `files` can access only `/data` (10.1) and the paths chosen in its settings (2.1)
- SFTP reuses the session's connection without authenticating again; when the session disconnects, operations in progress end with `closed`

## 9 Network

### 9.1 HTTP client

| Interface | Purpose | Capability |
|---|---|---|
| `net.fetch(req: http-request) -> result<request-id, error>` | Sends a request | `network` |
| `net.cancel(request)` | Cancels it | `network` |
| Events `http-head(request, status, headers)`, `http-body(request, data)`, `http-end(request, result<_, error>)` | The streamed response | `network` |

- `http-request` (resource): constructed with `method` and `url` (http or https, with a host in `network_hosts`); methods set `header`, `body` and `timeout(total-ms, idle-ms)` (total at most 30 minutes)
- Without `timeout` the total is 30 minutes and the idle time between reads 60 seconds; `idle-ms` 0 means no idle limit; a timeout ends the request with `failed`, and the message says which timeout
- Uses `HTTPS_PROXY`, `HTTP_PROXY`, `ALL_PROXY` and `NO_PROXY`, and on Windows the system proxy when none is set. Through a proxy only the host name is checked against `network_hosts` (the proxy resolves it). Redirects are not followed
- At most 4 MiB of undelivered response body per request; beyond that the host pauses reading and resumes once the plugin has consumed it

### 9.2 TCP

| Interface | Purpose | Capability |
|---|---|---|
| `net.connect(host, port, tls) -> result<stream-id, error>` | Opens a TCP connection as a stream (7.5); with `tls`, the certificate is checked against the host name (webpki root certificates) | `network` |

- Direct, not through a proxy; `network_hosts` is checked against the host name and the resolved IP addresses (as in 9.1)

### 9.3 Local HTTP endpoints

| Interface | Purpose | Capability |
|---|---|---|
| `[[contributes.http_endpoints]]` `id`, `default_port`, `allowed_origins`, `max_body`, `section` (1.1) | Declares an endpoint; `section` places its controls on the settings page as in 2.1 | `http-server` |
| Event `http-request(request, endpoint, method, target, headers, peer)` | A request arrived; `target` is the path and query as sent, `peer` the client address (`address:port`) | `http-server` |
| Events `http-request-body(request, data, last)`, `http-disconnected(request)` | Request body chunks; the client disconnected | `http-server` |
| `http-server.respond(request, status, headers) -> result<_, error>` | Writes the response head | `http-server` |
| `http-server.body(request, data) -> result<_, error>` | Writes a response body chunk; can stream for a long time (SSE, Streamable HTTP). The buffer per request is 1 MiB: when full it returns `full`, then the `http-writable(request)` event follows once there is room; after the client disconnected it returns `closed` | `http-server` |
| `http-server.finish(request) -> result<_, error>` | Ends the response | `http-server` |
| `http-server.status(id) -> result<endpoint-status, error>` | Whether it listens, addresses, port, why it does not listen | `http-server` |

- The endpoint listens only after the user turns it on at the top of the plugin's settings page (drawn by the host), where the port, an additional bind address and allowed origins are set too
- By default it listens only on `127.0.0.1`. The user can add one network interface address (`127.0.0.1` keeps listening), and turning that on warns that devices on the same network can connect without TLS
- The host checks every request: the Host header must be `127.0.0.1:<port>`, `localhost:<port>` or a bind address; requests with an Origin pass only when the manifest or the user allows it; the head and body have a size limit (1 MiB by default, `max_body` raises it)
- The host handles HTTP/1.1, chunked encoding and keep-alive; authentication and the protocol are up to the plugin, which gets the `Authorization` header as sent
- At most 32 concurrent connections per endpoint; beyond that the host answers 503
- Each `allowed_origins` entry is `http://` or `https://`, a host and an optional port. A DNS host can start with `*.` for subdomains (such as `https://*.example.com`), which does not match the domain itself. `*` alone allows any origin. `null`, paths, queries, fragments and credentials are not accepted
- The plugin is instantiated when the first request arrives

## 10 Data and runtime

### 10.1 Data folder

| Interface | Purpose | Capability |
|---|---|---|
| WASI `/data` | The plugin's own data folder, read and written with the standard file API | `storage` |

- It is `plugin-data/<id>` in the application's configuration folder; uninstalling asks whether to delete it

### 10.2 Timers

| Interface | Purpose |
|---|---|
| `timers.set(delay-ms, repeat) -> result<request-id, error>` | Sends the `timer(id)` event when due, then every `delay-ms` with `repeat`; at least 10 ms |
| `timers.clear(id)` | Cancels |
| `timers.yield-now() -> request-id` | Yields; `timer(id)` arrives on the next turn of the scheduler. In the SDK it is `yield_now().await`, for splitting long computations |

- At most 64 timers per plugin

### 10.3 Log

| Interface | Purpose |
|---|---|
| `log.write(level, message)` | Writes to the application log, marked with the plugin id; the plugin's entry under Installed shows its last 200 lines |

- At most 100 lines per plugin a second; the rest are counted and reported in one line "omitted N log messages"

### 10.4 Async model and events

- Synchronous and asynchronous calls are described in 1.4; calls into one plugin are serialized
- The SDK's single-threaded executor turns each `request-id` into a future and streamed results into streams: plugin code is written as `async`, waiting releases the instance, and it continues when the event arrives; there is no long-running loop in the plugin
- Events are grouped into export interfaces, each with one `on-event(e)` where `e` is that group's variant; a plugin exports only the interfaces it handles
- Delivery:
  - Broadcast events (configuration, sessions, terminal, forwards) go only to plugins that declare them in the manifest's `events` and export the matching interface; at run time `events.subscribe(kinds)` and `events.unsubscribe(kinds)` add and remove kinds, within those declared
  - Request result events need no declaration and go only to the plugin that made the request
  - `observe` and `terminal.observe` control output copies, with no `events` entry needed
  - `tabby-plugin check` checks `events` against the exported interfaces
- Events added in 1.x go into new event interfaces; the variants of existing interfaces do not change
- Event interfaces:

| Interface | Events | Delivered to |
|---|---|---|
| `config-events` | `settings-changed`, `profiles-changed`, `theme-changed`, `language-changed` | Declaring plugins |
| `session-events` | `session-opened`, `session-closed`, `session-focused`, `session-blurred`, `session-changed`, `session-resized`, `session-bell` | Declaring plugins |
| `terminal-events` | `output`, `output-dropped`, `command-started`, `command-finished` | Declaring plugins (output: see 5.2) |
| `ssh-events` | `forwards-changed` | Declaring plugins |
| `request-events` | `open-result`, `profile-picked`, `file-opened`, `file-saved`, `clipboard`, `secret`, `file`, `transfer-progress`, `forward`, `http-head`, `http-body`, `http-end`, `job-output`, `job-finished`, `stream-data`, `stream-end`, `stream-writable`, `session-writable`, `session-output-closed`, `timer` | The requester |
| `server-events` | `http-request`, `http-request-body`, `http-disconnected`, `http-writable` | The plugin owning the endpoint |

## 11 Translations

| Interface | Purpose |
|---|---|
| `locales/<language>.po` | The plugin's translation files; titles, settings, settings sections and menu texts of the manifest are translated by msgid |
| `i18n.translate(msgid, args, context) -> string` | Translates into the interface language with ICU MessageFormat (`{name}`, plural, select); falls back to `en-US.po`, then to the msgid |
| Event `language-changed` | The interface language changed; the host redraws panels, and text the plugin set (status bar, toolbar, panel titles) must be set again |

- A plugin reads only its own translations; the plugin name is not translated

## 12 Security and resources

### 12.1 Sandbox

- Plugins have no WASI sockets, environment variables or arbitrary file access; they can access only `/data`, the paths chosen in their settings, and local files when they declare `files`. Everything else goes through host interfaces
- Every host interface call checks capabilities and arguments (hosts, programs, paths) on the host side, without relying on the SDK

### 12.2 Permissions

| Capability | Allows | Enable confirmation text |
|---|---|---|
| `notify` | Desktop notifications | — |
| `clipboard-read` / `clipboard-write` | Reading / writing the clipboard | Read: "Can see what you copy" |
| `sessions` | Opening, focusing, showing, moving, renaming, closing and reconnecting sessions; background sessions; tab attention marks; session color schemes; the profile picker (listing sessions and reading session info need no capability) | "Can connect to any host with your profiles and SSH credentials, and close tabs" |
| `profiles` / `profiles-write` | Reading / writing profiles and groups, providing profiles | Write: "Can create profiles that run local commands" |
| `terminal-read` | Reading terminal contents, the selection and command records; subscribing to output | "Can see what every terminal shows" |
| `terminal-write` | Typing into sessions, running commands in them, injecting the shell integration | "Can run commands in your terminals" |
| `terminal-transform` | Rewriting session output and input | "Can change what terminals show and what you type" |
| `process` | Starting local programs listed in `process_programs` | The programs, and "Programs run outside the sandbox"; with a shell, an interpreter or `*`, also "This lets the plugin run any command" |
| `ssh-exec` | Running programs listed in `ssh_programs` on connected SSH servers | Same, for the server |
| `ssh-forward` | Adding and removing port forwards on connected SSH connections | "Can open port forwards on your SSH connections" |
| `serial` | Listing and opening local serial ports | "Can read and write serial devices" |
| `files` | Reading and writing local files | "Can read and write all your files" |
| `sftp` | Reading and writing remote files through the SFTP of connected SSH sessions | "Can read and write the files you can access on servers" |
| `network` | HTTP and TCP, limited to `network_hosts` | The targets; `*` is shown as "any public host" |
| `http-server` | Opening the local HTTP endpoints the manifest declares | "Programs on this computer can connect to its ports" |
| `storage` | The data folder | — |
| `background` | Keeping running after the windows close | — |

- Capabilities are declared in the manifest and confirmed at once on enable; an upgrade asks only about added or widened permissions; when any file of the plugin changes, the plugin is disabled until confirmed again
- `network_hosts`: each entry is a host name (optionally starting with `*.` for subdomains), an IP address or a CIDR range. `*` matches public addresses only; loopback, private and link-local addresses (including `localhost` and `169.254.169.254`) must be listed explicitly. The host checks the resolved IP addresses, against DNS rebinding

### 12.3 Input sources and UI marks

- The host carries the source of input through the whole input pipeline: `user` (keys and pastes of the user in this pane), `broadcast` (forwarded from another pane by multi-focus broadcast), `plugin` (written by a plugin with `terminal.write` or `terminal.emit`, or input rewritten by middleware, see 5.6)
- A session type can accept only `user` (for approvals, for example) and declare `transform = false` to keep other plugins' middleware out; the host's own features triggered by keys respond only to `user`
- Panels, session type panes and their tab headers carry a plugin mark drawn by the host, which plugins cannot change, so a plugin cannot pass itself off as a host dialog or a normal terminal
- `terminal-read` can read any session, including other plugins' session types; content that must stay secret (such as tokens) belongs only in the settings page the host draws

### 12.4 Resource limits

| Item | Limit |
|---|---|
| One call | No time limit: a long call yields to other plugins every 10 ms of execution. When a call has executed for 10 s (not counting time in host functions and time waiting to continue) without returning, the plugin is marked not responding and the user is notified; Installed offers Stop, after which it counts as a crash. The mark goes when the call returns. `lifecycle.stop` has 500 ms; middleware: see 5.6 |
| Memory | Manifest `memory_mib`, default 64, at most 1024 |
| Pending events | 4096 or 16 MiB per plugin; output copies beyond it are dropped as in 5.2, other events beyond it count as a hung plugin, handled as a crash |
| Notifications | 5 a second |
| Log | 100 lines a second |
| Panel instances | 16 |
| Panel redraws | 10 a second |
| Streams (process, TCP, serial) | 16 at a time |
| Requests in progress (HTTP, files, secrets, opening sessions) | 64 at a time |
| Timers | 64 |
| Background sessions | 16 per plugin |
| Finished jobs kept | 16 per plugin, 1 MiB each |
| Secrets | 256 per plugin, 64 KiB each |
| Session type output backlog | 8 MiB |
| Output subscription backlog | 1 MiB per session, dropped and reported beyond it |
| File dialog read | 8 MiB |
| `files.read` | 4 MiB per call |
| HTTP client | 30 minutes per request at most; 4 MiB of undelivered response body |
| HTTP endpoint | Head and body 1 MiB by default; response buffer 1 MiB per request; 32 concurrent connections per endpoint |

## Appendix A Terminal features

Behavior of the host terminal itself, not functions and not bound by the 1.x rules; every program running in Tabby RS (including plugin session types) can use it

| Feature | Description |
|---|---|
| kitty keyboard protocol | All progressive enhancement flags (1, 2, 4, 8, 16); once a program enables them with `CSI > flags u`, Shift+Enter, Ctrl+Enter, Alt combinations, a lone Esc and so on are sent in kitty encoding |
| Synchronized output (DEC 2026) | A program's output within one frame is shown at once, without flicker |
| Command marks | See 5.4, 5.5 |
| Bracketed paste, mouse reporting, OSC 8 hyperlinks, OSC 52, OSC 7, inline images, Sixel | As in other terminals |
| Wide characters | Widths as in unicode-width 0.2, the same version the SDK's terminal UI helpers use |
