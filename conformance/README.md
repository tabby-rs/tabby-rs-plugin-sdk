# Conformance plugins

Plugins written with the SDK that call the plugin API interface by interface. The integration test `crates/tabby-ext/tests/conformance.rs` of the [Tabby RS repository](https://github.com/tabby-rs/tabby-rs) loads them in a headless host and checks return values, events, permission denials, limits and crash handling, on Linux and Windows

| Folder | Plugin id | Covers ([api.md](../docs/api.md) sections) |
|---|---|---|
| `package/` | `conformance-package` | 1 plugin package: manifest and full names, versions, activation, lifecycle, crashes (trap, timeout, out of memory) and restart; 12.4 pending event limit |
| `config/` | `conformance-config` | 2.1 plugin settings: reading and writing, `settings-changed`, mounts of the chosen folders and files; 2.2 secrets: read, write, delete, key and size checks, `locked`, count limit |
| `ui/` | `conformance-ui` | 2.3 session color schemes; 3.1 commands and `command-context`; 3.3–3.5 toolbar buttons, menus, status bar; 3.6 panels (render, events, item menus, limits, reopening after a crash); 3.7 notification rate limit and attention marks; 3.8 clipboard; 3.9 file dialogs and links; 3.10 application state; 12.4 limit on requests in progress |
| `runtime/` | `conformance-runtime` | 10 data folder, timers and `yield-now`, log and its rate limit, event subscription and delivery; 12.1 sandbox |
| `i18n/` | `conformance-i18n` | 11 translations, `language-changed` |
| `transform/` | `conformance-transform` | 1.3, 5.6 plugins declaring `terminal-transform` start with the application |
| `sessions/` | `conformance-sessions` | 4.1 session queries and events; 4.2 opening (every target, states, argument checks) and layout actions; 5.1–5.3 terminal reading, size, selection, writing, output copies (`observe = "all"`, `terminal.observe`, dropping the backlog); 5.6 middleware rewriting, `emit`, turning off on timeouts; 6.3–6.5 session types (`key` and `reason` of `open`, input sources, `resize`, `cleared`, `close`, `full` and `session-writable`, `set-title`, `set-restore`, `end`) |
| `shell/` | `conformance-shell` | 4.3 opening background sessions; 5.4 `terminal.commands`, `integrate`, `command-started` and `command-finished`; 5.5 the errors of `terminal.run`, job output (`skipped`) and end (`truncated`, `user-input`), `job-read`, `cancel`, `job-release`, 16 finished jobs kept per plugin |
| `io/` | `conformance-io` | 6.1, 6.2 profile `list`, `get`, `apply` (merge patch, whole-batch validation, write-only password fields), `provider-changed`, `profile-provider`; 7.1 local processes (arguments, cwd, env checks, exit codes, the limit of 16 streams); 7.2, 7.3 `ssh.exec` and port forwards; 7.4 serial ports; 7.5 streams (`full` and `stream-writable`, `pipe` into a session type); 8 local and SFTP files, transfer progress and cancellation |
| `net/` | `conformance-net` | 9.1 HTTP client (streamed responses, cancellation, idle and total timeouts, pausing and resuming at 4 MiB of backpressure, no redirects followed); 12.2 `network_hosts` matching (exact names, `*.`, IP, CIDR, `*` public only, DNS rebinding) |
| `server/` | `conformance-server` | 3.10 `app.keep-alive`; 9.3 local HTTP endpoints |
| `capabilities/` | `conformance-capabilities` | 12.2 permission denials (`denied.toml`) and targets outside the manifest's lists |
| `support/` | — | Cases and reporting shared by the plugins (crate `tabby-conformance`) |

## Conventions

- One plugin per folder, laid out like a template project (`Cargo.toml`, `plugin.toml`, `src/lib.rs`) and a member of the SDK workspace. A case that needs another manifest keeps it in the same folder (such as `capabilities/denied.toml`), and the host test swaps it in
- Each plugin declares the command `case`, whose argument is the case name as a JSON string. At its end a case writes one log line `ok <case>` or `fail <case>: <reason>`, which the host test waits for. Cases that wait for the host run in a task and write the line when they finish
- What only the host can judge (command context, application state, events received, setting values) is written as `seen <content>` for the host test to compare
- Every plugin with a `case` command has the case `ping`, which only answers `ok ping`; the host test uses it to wait until the plugin has handled the work sent before
- For a new interface, add cases to the plugin of its area (or a new plugin folder for a new area) and tests to `conformance.rs`

## Build and run

From the root of the Tabby RS repository:

```bash
# Build every plugin and copy each component to its folder as plugin.wasm
crates/tabby-ext/scripts/build-extensions.sh

# Run the conformance tests
cargo test -p tabby-ext --test conformance
```
