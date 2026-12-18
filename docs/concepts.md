# Concepts

A plugin is a WebAssembly component that runs in the Tabby RS sandbox and reaches terminals, sessions, files, the network and the rest through host interfaces. This page covers the manifest, permissions, lifecycle, the async model and events, errors, limits, and how the SDK maps onto the interfaces; signatures and the behavior of each function are in [api.md](api.md)

## Manifest

`plugin.toml` sits at the root of the plugin folder. The host reads it to decide what to load and what the user must confirm. Fields (full description in [api.md](api.md) 1.1):

```toml
id = "my-tool"                  # required: 1-64 chars of [a-z0-9-], starting with a letter or digit; the tabby- prefix is reserved for official plugins
name = "My Tool"                # required: display name, not translated
version = "0.1.0"               # required: semver
api = "1.0"                     # required: plugin API version, 1.x
app = ">=0.2.0"                 # optional: application version requirement (semver)
description = "…"               # optional, translated
authors = ["…"]
license = "MIT"
repository = "https://example.com/my-tool"
activate = "on-demand"          # on-demand (default) or startup
capabilities = ["notify", "terminal-read", "network", "process", "ssh-exec"]       # see Permissions
events = ["session-opened"]     # broadcast events to receive
observe = "all"                 # a copy of every session's output; needs terminal-read
network_hosts = ["api.example.com"]
process_programs = ["git"]
ssh_programs = ["uname"]
memory_mib = 64                 # 1-1024, default 64
wasm = "plugin.wasm"            # the component; a purely declarative plugin (color schemes, themes, hotkeys only) has none

[meta]                          # for display, any keys: icon, categories, screenshots, homepage
homepage = "https://example.com/my-tool"

[[contributes.commands]]
id = "toggle"
title = "Toggle"
```

Rules:

- Unknown fields at the top level and in each `contributes` table are errors; `[meta]` takes any key. `tabby-plugin check` and the host both report a missing field or a wrong type with the parser's message
- `wasm`, `contributes.color_schemes`, `ui_themes`, and toolbar button and panel `icon` are paths relative to the plugin folder and must stay inside it (no `..`)
- The `contributes` entries decide the component's exports: commands need `commands`, panels `panels`, session types `session-types`, HTTP endpoints `server-events`, a toolbar button with `menu = true` needs `menus`. Commands, panels, session types, HTTP endpoints, `events`, `observe` and the `terminal-transform` capability all need `wasm`
- Ids in `contributes` do not include the plugin id; the host builds the full name: `<plugin id>.<id>` for commands, status bar items and panels, `<plugin id>:<id>` for session types. Contributed ids are 1-64 chars of `[a-z0-9._-]` starting with a letter or digit, unique within their kind
- The `command` of a toolbar button, context menu item or status bar item must be in `contributes.commands`; so must a hotkey's `command`, while its `action` is a built-in action; a hotkey has one of the two
- Setting keys follow the same rule as contributed ids and are unique; an `enum` needs `options`, and only an `enum` may have them; `default` must match the type (`color` is `#rrggbb`); `secret`, `folder` and `file` have no default
- Setting types: `string`, `bool`, `number`, `enum`, `secret`, `folder`, `file`, `color`, `list` (a list of strings). The user picks `folder` and `file` values on the settings page; the plugin cannot change them
- Session type fields (`contributes.session_types.fields`) use only the types the profile editor supports: `string`, `bool`, `number`, `enum`, `secret`, `color`; `folder`, `file` and `list` are errors
- `contributes.profiles` needs `profiles-write`; `contributes.http_endpoints` needs `http-server`. A session type's `description` is the key of one of its fields that is not a `secret`; `quick_connect` needs a `description` field of type `string`
- Each `events` entry is a broadcast event the host knows. Some need a capability: `command-started` and `command-finished` need `terminal-read`, `forwards-changed` needs `ssh-forward`, `profiles-changed` needs `profiles`

`api` is `1.N`. Within 1.x, versions only add interfaces and functions, so a component built for an older 1.x runs on a newer 1.x host without a rebuild. `tabby-plugin check` verifies that the major and minor version of the component's Tabby interfaces match the manifest. A component built with the SDK exports only the interfaces of the methods it implements, plus `request-events`

## Permissions

The manifest's `capabilities` declare what the plugin may do, and the host checks every call: a call outside the declared capabilities, or to a target outside `network_hosts`, `process_programs` or `ssh_programs`, returns `denied`. The check does not rely on the SDK

| Capability | Allows |
|---|---|
| `notify` | Notifications |
| `clipboard-read` / `clipboard-write` | Reading / writing the clipboard |
| `sessions` | Opening, focusing and closing sessions, background sessions, tab attention marks, per-session color schemes, the profile picker (reading session info needs no capability) |
| `profiles` / `profiles-write` | Reading / writing profiles and groups, providing profiles |
| `terminal-read` | Reading terminal contents, the selection and command records; subscribing to output |
| `terminal-write` | Typing into sessions, running commands in them, injecting the shell integration |
| `terminal-transform` | Middleware rewriting session output and user input |
| `process` | Starting local programs listed in `process_programs` |
| `ssh-exec` | Running programs listed in `ssh_programs` on connected SSH servers |
| `ssh-forward` | Adding and removing SSH port forwards |
| `serial` | Listing and opening local serial ports |
| `files` | Reading and writing local files (every file the user can access; without it only `/data` and the paths chosen in settings) |
| `sftp` | Reading and writing remote files through connected SSH sessions |
| `network` | HTTP and TCP to `network_hosts` |
| `http-server` | Opening the local HTTP endpoints the manifest declares |
| `storage` | The data folder `/data` |
| `background` | Keeping the application running after its last window closes |

- `network`, `process` and `ssh-exec` each require their list, and each list requires its capability
- Each `network_hosts` entry is a host name (optionally starting with `*.` for subdomains), an IP address or a CIDR range. `*` matches public addresses only; loopback, private and link-local addresses (including `localhost` and `169.254.169.254`) must be listed explicitly. The host checks the resolved IP addresses again, against DNS rebinding
- `process_programs` and `ssh_programs` entries are program names without a folder or absolute paths; `"*"` means any program. The enable confirmation says that the programs run outside the sandbox

Enabling a plugin confirms all its capabilities that need consent at once (in the Enable, Get and Upgrade dialogs). `notify`, `clipboard-write`, `profiles`, `storage` and `background` need no consent; the others are listed. An upgrade or a development folder reload asks only about what was added or widened (a new capability, or a new entry in `network_hosts`, `process_programs` or `ssh_programs`). The acceptance is recorded with the hash of the plugin's files; when a file of the plugin changes, the plugin is disabled until the user confirms again

`tabby-plugin check` compares the capabilities with the host functions the component imports: calling a function whose capability is not declared is an error; declaring a capability the component does not use (and that does not take effect through the manifest or an export) is a warning, which points out permissions broader than needed

## Lifecycle

| When | What happens |
|---|---|
| `activate = "on-demand"` (default) | The instance is created with `Default` the first time it is needed: a command runs, a panel or session type opens, the plugin's settings page opens, an HTTP endpoint gets its first request, or a declared event arrives |
| `activate = "startup"` | Created after the application's first frame; plugins declaring `terminal-transform` always start this way |
| After creation | The export `lifecycle.start()` is called (`Plugin::start` in the SDK) |
| Before disable, uninstall, upgrade or quit | `lifecycle.stop()` is called (`Plugin::stop`), for at most 500 ms, to save state; not called after a crash |
| Crash (trap, out of memory, stopped by the user while not responding) | The instance is dropped; the settings page shows "Crashed: <reason>" with Restart; terminals of the plugin's session types show why they ended; background sessions stay and keep their owner |

- The instance lives from creation on, and methods get `&'static self`; keep state in `Cell` and `RefCell`, and tasks can hold the instance
- Calls are serialized: exports of one plugin never run concurrently. A waiting task yields the instance, so other calls proceed
- Before the instance exists, the host queues the `observe = "all"` output copies (1 MiB per session) and delivers them after creation
- Development folder plugins are enabled the same way. After a rebuild the application sees the changed files and reloads the plugin (`stop`, then a new instance) when it asks for no new permissions; otherwise it disables the plugin and asks for the new ones

## Async model and events

- Reads of state are synchronous snapshots: `sessions::list`, `terminal::read`, `app::version` and others
- A synchronous return from a write only means the host accepted it; the outcome shows in the corresponding event
- Functions that wait for IO or the user return a `request-id`, which the SDK wraps as `async`: `config::secret`, `clipboard::read`, `files::read`, `net::fetch`, `timers::sleep` and others. `await` them in a task started with `spawn`; the exported function returns as soon as every task waits, and tasks continue when their events arrive
- Streamed results also implement `futures_core::Stream`: `Response { status, headers, body }` of `net::fetch` reads the body chunk by chunk, `terminal::run` returns `Job { output, finished }`, `sessions::open` returns the `Opening` stream of states, and processes, TCP and serial ports are `ByteStream`
- Calls have no time limit. Each plugin runs as its own task, so a long computation does not hold up other plugins: every 10 ms of execution the call yields and continues when its turn comes. Waiting WASI calls (sleeping, reading files) yield too. A call that has executed for 10 s without returning, not counting time in host functions, marks the plugin as not responding: the user is notified and can stop it from the settings page, which counts as a crash; the mark goes when the call returns. Events of the same plugin wait while it computes, so split long work with `yield_now().await` to let them in

Events are grouped into export interfaces, and a plugin exports only those it handles:

| Interface | Events | Delivered to |
|---|---|---|
| `config-events` | `settings-changed`, `profiles-changed`, `theme-changed`, `language-changed` | Plugins declaring them in `events` |
| `session-events` | `session-opened`, `session-closed`, `session-focused`, `session-blurred`, `session-changed`, `session-resized`, `session-bell` | Same |
| `terminal-events` | `output`, `output-dropped`, `command-started`, `command-finished` | Through `observe`, `terminal.observe` and `events` |
| `ssh-events` | `forwards-changed` | Plugins declaring it in `events` |
| `request-events` | Results, data and ends of requests and streams (`secret`, `http-body`, `job-finished`, `stream-end`, `timer` and others) | The plugin that made the request |
| `server-events` | `http-request`, `http-request-body`, `http-disconnected`, `http-writable` | The plugin owning the HTTP endpoint |

- Broadcast events go only to plugins declaring them in `events`; at run time `events::subscribe` and `events::unsubscribe` add and remove kinds within the declared ones
- Request results need no declaration and go only to the requester; `observe` and output subscriptions need no `events` entry either
- `#[tabby_plugin::plugin]` checks at compile time: `on_session_opened` without `session-opened` in `events` is an error. `tabby-plugin check` then checks the manifest against the component's exports

## Errors

Functions that can fail return `Error { code, message }`; the SDK maps `code` to `ErrorCode`:

| Code | Meaning |
|---|---|
| `denied` | No capability, or the target is outside the manifest's lists |
| `not-found` | The session, profile, file, request or other target does not exist |
| `invalid` | An argument is not valid |
| `busy` | The target is in use |
| `closed` | The session, stream or connection has ended |
| `full` | A buffer is full; retry later, a `writable` event signals free space |
| `limit` | A resource limit was reached |
| `locked` | The vault is locked and the user cancelled unlocking |
| `cancelled` | The user or the plugin cancelled |
| `unavailable` | Not supported here (for example no shell integration) |
| `failed` | Any other failure; see `message` |

`terminal::run` also returns `full-screen`, `no-shell-integration` and `multiline-unsupported`, and `sessions::open` returns `channel-refused`. Codes added in 1.x arrive as `ErrorCode::Other(String)`; string enums such as session kind, shell state and input source have `Other` too, and code must handle it

`message` is meant for people; on failure a plugin can tell the user with a notification. The `Err(String)` a command returns is shown by the host as a notification

## Limits

The main limits the host enforces (the full table is in [api.md](api.md) 12.4): no time limit per call, but a call executing for 10 s marks the plugin as not responding; memory set by `memory_mib` (at most 1024 MiB); 4096 pending events or 16 MiB per plugin; 5 notifications and 100 log lines a second; 16 panels, each redrawn at most 10 times a second; 16 streams at a time; 64 requests in progress; 64 timers; 16 background sessions; 16 finished jobs kept; 256 secrets. A call over a limit returns `limit`; too many pending events count as a hung plugin

## SDK and interfaces

Implement `Plugin` and put `#[tabby_plugin::plugin]` on the `impl` block; the SDK exports the interfaces of the methods written:

| `Plugin` methods | Export | Manifest |
|---|---|---|
| `start`, `stop` | `lifecycle` | — |
| `run_command` | `commands` | `contributes.commands` |
| `menu_items` | `menus` | — (dynamic menus) |
| `panel_*` | `panels` | `contributes.panels` |
| `transform_output` / `transform_input` | `output-transform` / `input-transform` | capability `terminal-transform` |
| `provide_profiles` | `profile-provider` | capability `profiles-write` |
| `session_*` | `session-types` | `contributes.session_types` |
| `on_settings_changed` and the other config events | `config-events` | `events` |
| `on_session_*` | `session-events` | `events` |
| `on_output`, `on_output_dropped`, `on_command_*` | `terminal-events` | `observe` or `terminal.observe`; `on_command_*` also `events` |
| `on_forwards_changed` | `ssh-events` | `events` |
| `on_http_request` | `server-events` | `contributes.http_endpoints` |

- On the native target there is no host: the functions call the mock host installed by `tabby-plugin-test`. On the wasm target they call the WIT imports, and the component imports only the functions it calls
- Settings use a `#[derive(Settings)]` struct whose fields are manifest keys (`-` and `.` written as `_`); a field missing from the manifest, or of a `secret` setting, is a compile error
- Build view trees with the `view` module and menus with the `menu` module; the `tui` module has ANSI styles, wrapping by display width and line editing
- The [`examples/`](../examples) folder has a complete example per API area, each with tests on the mock host
