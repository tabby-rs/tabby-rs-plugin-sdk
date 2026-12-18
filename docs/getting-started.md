# Getting started

How to write a Tabby RS plugin for plugin API 1.0: create a project from a template, write the plugin, build, test and check it, run it in Tabby RS from its development folder, translate it and package it

## Requirements

- Rust 1.95, the version the SDK is built with, and the WebAssembly component target:

  ```bash
  rustup target add wasm32-wasip2
  ```

- The `tabby-plugin` command:

  ```bash
  cargo install tabby-plugin-cli --locked
  ```

  It is installed to `$CARGO_HOME/bin` (usually `~/.cargo/bin`); add that folder to `PATH` or run it by its full path. `tabby-plugin help` lists its commands, and `tabby-plugin <command> --help` (or `-h`) prints a command's usage and options

## Create a project

```bash
tabby-plugin new command my-plugin
```

`tabby-plugin new <template> <dir> [--id <id>] [--name <name>] [--sdk <path>]` creates a project in `<dir>`, which must be empty or not exist:

- The plugin id is the folder name, or `--id`; it is also the crate name, prefixed with `plugin-` when it starts with a digit and suffixed with `-plugin` when it is a Rust keyword
- The display name comes from the id (`my-plugin` → `My Plugin`), or `--name`
- The project depends on `tabby-plugin` and `tabby-plugin-test` from crates.io at the SDK version of the last released plugin API (such as `tabby-plugin = "1.0.0"`), and its `api` is that API
- With `--sdk <SDK folder>` the dependencies are those of the local SDK, with a relative `path`, and `api` is the API of that SDK; install the CLI from the same folder with `cargo install --path <SDK folder>/crates/tabby-plugin-cli --locked`

Templates:

| Template | Contents |
|---|---|
| `command` | Commands, a hotkey and a context menu item; reads a setting, reads the clipboard and types into the terminal |
| `panel` | A sidebar panel listing the sessions, with a filter box; focuses a session on activation and redraws on session events |
| `middleware` | Middleware rewriting the output of every terminal; a status bar toggle; the settings-changed event |
| `session-type` | A session type: the plugin is the session, reading input with a line editor and answering commands |
| `http-endpoint` | A local HTTP API, reading the request body and replying from a task |

Project layout:

```
my-plugin/
├─ Cargo.toml        # crate-type = ["cdylib", "rlib"]: cdylib is the component, rlib links into the tests
├─ plugin.toml       # the manifest, see concepts.md
├─ src/lib.rs        # the plugin
├─ tests/plugin.rs   # tests on the mock host
└─ locales/          # translations, <language code>.po
```

The [`examples/`](../examples) folder has one runnable plugin per API area, each with tests on the mock host:

| Example | Area |
|---|---|
| `examples/settings` | Configuration: typed settings, a secret, `settings-changed` |
| `examples/ui` | Windows and UI: commands, notifications, clipboard, status bar, a panel |
| `examples/sessions` | Tabs and sessions: queries, a background session, session events |
| `examples/terminal` | Terminal and shell: reading, output subscription, running a command |
| `examples/run-and-notify` | Running a command in the focused terminal and notifying when it ends |
| `examples/profiles`, `examples/session-type` | Profiles and session types |
| `examples/process`, `examples/files` | Processes, SSH and serial ports; files, including SFTP transfers |
| `examples/network` | HTTP client, TCP, a local HTTP endpoint |
| `examples/data` | Timers, the log, broadcast events, application state |
| `examples/i18n` | Translations |

## Write the plugin

A plugin is a type implementing `tabby_plugin::Plugin`, with `#[tabby_plugin::plugin]` on the `impl` block:

```rust
use tabby_plugin::prelude::*;

#[derive(Default)]
pub struct MyPlugin;

#[tabby_plugin::plugin]
impl Plugin for MyPlugin {
    fn run_command(&'static self, id: &str, _args: Args, context: CommandContext) -> Result<(), String> {
        let session = context.session.ok_or_else(|| t!("No terminal is focused"))?;
        spawn(async move {
            if let Ok(text) = clipboard::read().await {
                let _ = terminal::write(session, text.to_uppercase());
            }
        });
        Ok(())
    }
}
```

- The host creates the instance with `Default` the first time it calls the plugin and keeps it; methods get `&'static self`, so tasks can hold it. Keep state in `Cell` and `RefCell`
- Every `Plugin` method has a default; write only those you need. Each group of methods is one export interface of the component (the table is in the `Plugin` docs and in [concepts.md](concepts.md)). `#[plugin]` exports only the interfaces of the methods written, plus `request-events`, through which the SDK hands request results to waiting tasks
- `#[plugin]` checks `plugin.toml` at compile time:
  - An export the manifest makes the host call is missing, such as `[[contributes.commands]]` without `run_command`. Events are checked per interface: when `events` lists an event of an interface (such as `session-events`), at least one handler of that interface is required, not one per event
  - A method the host never calls, such as `on_session_closed` without `session-closed` in `events`, or `transform_output` without the `terminal-transform` capability
  - The two middleware directions are two exports: `transform_output` is `output-transform`, `transform_input` is `input-transform`, and only exported directions join the session pipeline; with `terminal-transform` at least one is required
- Host functions are grouped in modules by area: `app`, `config`, `ui`, `panel`, `sessions`, `terminal`, `profiles`, `session_types`, `process`, `ssh`, `serial`, `streams`, `files`, `net`, `http_server`, `timers`, `log`, `events`, `i18n`
- Requests the host answers later are `async` functions (`config::secret`, `clipboard::read`, `timers::sleep`, `net::fetch`, `files::read` and others); `await` them in a task started with `spawn`. An exported function returns as soon as every task is waiting, and a task continues when its result arrives
- Streamed results: `net::fetch` returns `Response { status, headers, body }` with the body read chunk by chunk; `terminal::run` returns `Job { output, finished }`; `sessions::open` returns a stream of states (`Opening::next`, `Opening::opened`); processes, TCP and serial ports are `ByteStream`. These types also implement `futures_core::Stream`
- Split long computations with `yield_now().await` so the host and other tasks can run
- Settings are declared in `[[contributes.settings]]` and read and written through a struct whose field names are the setting keys (`-` and `.` written as `_`). A field missing from the manifest, or of a `secret` setting, is a compile error; read secrets with `config::secret`

  ```rust
  #[derive(Settings, Default)]
  struct Config {
      greeting: String,
      max_lines: u32, // key "max-lines"
  }

  let config = Config::load();
  ```

- Translate text with `t!`: `t!("Hello")`, `t!("{count, plural, one {# file} other {# files}}", count = n)`, `t!(context: "menu", "Open")`. Mark text kept in tables with `msgid!("…")` and translate it for display with `i18n::translate`. The msgid must be a string literal (see [i18n.md](i18n.md))
- Panels return a `View` tree (`view` module); menus return a list of `MenuItem` (`menu` module)
- Session types and middleware can use the `tui` module: ANSI styles, wrapping by display width, and the line editor `LineEditor`
- Errors are `Error { code, message }` with `code` an `ErrorCode`; unknown codes are `ErrorCode::Other`, and string enums have `Other` as well

## Build

```bash
tabby-plugin build [<dir>]
```

`build` runs `cargo build --target wasm32-wasip2 --release` on the project's crate, then copies the component to the manifest's `wasm` file (`plugin.wasm` in the templates). The component is `target/wasm32-wasip2/release/my_plugin.wasm` (`-` in the crate name becomes `_`), located through `cargo metadata`, so `CARGO_TARGET_DIR` and `build.target-dir` are followed. The copy is skipped when `plugin.wasm` already has the same contents, so Tabby RS reloads a development folder only when the component changed

`cargo build --target wasm32-wasip2 --release` alone builds without copying. Pointing `wasm` at the build output also makes the copy unnecessary (Tabby RS reads the file at that path and reloads when a rebuild changes it):

```toml
wasm = "target/wasm32-wasip2/release/my_plugin.wasm"
```

In a project with a `Cargo.toml`, `tabby-plugin check` and `pack` read the release build in the same way. Pass `--wasm <file>` to use another component file

## Test

The `Harness` of `tabby-plugin-test` runs the plugin on the native target: it creates the instance, calls the exports as the host does, and checks that the plugin exports the interfaces called and that the manifest declares the events sent. `TestHost` implements the host interfaces in memory: sessions, terminal contents, settings, secrets, clipboard, files, profiles, port forwards and virtual time. What the plugin did (notifications, terminal input, session output, HTTP responses, host functions called and more) can be inspected

```rust
use my_plugin::MyPlugin;
use tabby_plugin::sessions::SessionInfo;
use tabby_plugin_test::Harness;

#[test]
fn pastes_in_capitals() {
    let h = Harness::<MyPlugin>::new();
    let session = h.host().add_session(SessionInfo::new(0, "bash"));
    h.host().set_clipboard("ls");
    h.run_command_in("paste-upper", "", h.context(session)).unwrap();
    assert_eq!(h.host().typed(session), "LS");
}
```

```bash
cargo test
```

Details in [testing.md](testing.md)

## Check

```bash
tabby-plugin check
```

`check` reads the manifest, the built component and the translations of the project folder (the current folder, or the path given); see [concepts.md](concepts.md) and [i18n.md](i18n.md). Given a package instead (`tabby-plugin check my-plugin-1.0.0.tar.gz`), it unpacks it to a temporary folder and checks it the same way, the component being the manifest's `wasm` file in the package. A package has no sources, so its translations get no "is not used" warnings, and every untranslated entry is reported

- Errors: an invalid manifest field or a referenced file that does not exist; a component missing an export the manifest needs (`terminal-transform` needs `output-transform` or `input-transform`), or exporting or importing an interface outside the plugin API; a component calling a host function that answers through `request-events` without exporting `request-events`; a component calling a host function whose capability the manifest does not declare; an invalid `.po` file
- Warnings: an export the manifest declares nothing for; a declared capability the component does not use; missing, untranslated or unused translations

A component imports only the host functions it calls, so the capability check follows its imports. The command prints `<id> <version>: ok` and exits with 0 when there are no errors

## Run in Tabby RS

1. In Tabby RS open Settings → Plugins and click Add development folder. Choose the plugin project's folder, or a folder of several projects (each with its own `plugin.toml`) to add them all
2. The plugin appears under Installed, marked Dev. Until its permissions are accepted it is Disabled; click Enable and confirm them to run it
3. After a code change run `tabby-plugin build` (see [Build](#build)); Tabby RS reloads the plugin when its files change. Without new permissions it reloads right away. With new ones (a new capability, or a new entry in `network_hosts`, `process_programs` or `ssh_programs`) it stops and asks "Plugin … changed: new permissions", and runs again once confirmed
4. The Reload button on the plugin's entry reloads it at any time. The Log section of the entry shows the last 200 lines the plugin wrote with `log::info` and the other `log` functions; the application log has them too, as `<plugin id>: <text>`

The application log is `log.txt` in the configuration folder: `~/.config/tabby-rs/log.txt` on Linux, `%APPDATA%\tabby-rs\log.txt` on Windows

A development plugin takes precedence over an installed plugin with the same id. Removing its folder (Remove under Development folders) loads the installed one again. Development folders are not synced with the configuration

## Translate

```bash
tabby-plugin i18n --lang zh-CN
```

Writes `locales/messages.pot`, updates the `.po` files and creates the ones `--lang` asks for, and reports missing, untranslated and unused entries. Details in [i18n.md](i18n.md)

## Package

```bash
tabby-plugin pack
```

Writes `dist/<id>-<version>.tar.gz` and prints its SHA-256; install it in Tabby RS with Settings → Plugins → Install from file. Details in [packaging.md](packaging.md)

## More

- [concepts.md](concepts.md): manifest, permissions, lifecycle, async model and events, errors
- [testing.md](testing.md): the mock host and how to write tests
- [i18n.md](i18n.md): translation files, the template and checks
- [packaging.md](packaging.md): packaging and installing
- [publish.md](publish.md): publishing to the plugin index
- [api.md](api.md): plugin API 1.1 reference
