# Testing

`tabby-plugin-test` is a mock host that runs a plugin's logic on the native target with `cargo test`, without building wasm, starting Tabby RS or WASI

## Basic use

```rust
use my_plugin::MyPlugin;
use tabby_plugin::sessions::SessionInfo;
use tabby_plugin_test::Harness;

#[test]
fn pastes_the_selection_in_capitals() {
    let h = Harness::<MyPlugin>::new();
    let session = h.host().add_session(SessionInfo::new(0, "bash"));
    h.host().set_selection(session, "hello");
    h.run_command_in("paste", "", h.context(session)).unwrap();
    assert_eq!(h.host().typed(session), "HELLO");
}
```

`Harness::<P>::new()` reads `plugin.toml` and `locales/` from the crate root (`CARGO_MANIFEST_DIR`) and creates the plugin instance, calling `start` when the plugin exports `lifecycle`. To prepare the host yourself, set it up first and hand it to the harness:

```rust
use std::path::Path;
use tabby_plugin_test::{Harness, Manifest, TestHost};

let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
let manifest = Manifest::read(dir).unwrap();
let host = TestHost::new(Some(manifest), Some(dir));
let h = Harness::<MyPlugin>::with_host(host);
```

The harness calls the exports as the host does, and checks that:

- The plugin exports the interface called (`h.exports("commands")` tells in advance); an `impl Plugin` without `#[tabby_plugin::plugin]` fails right away
- The manifest declares the events sent; the id given to `run_command` is in `contributes.commands`, the id given to `panel_open` in `contributes.panels`
- Host functions have their capabilities: `TestHost` refuses calls the manifest's `capabilities` do not allow, with `denied`

Use a new harness in each test (the plugin instance belongs to the thread); tests run in parallel by default, each with its own host

## Set up the host

`h.host()` returns the `TestHost`. Setup methods:

| Method | Sets |
|---|---|
| `add_session(SessionInfo::new(0, "bash"))` | Adds a session and returns its id; id 0 gets a new id. Also `remove_session`, `session` |
| `set_screen(session, &["line"])`, `set_selection`, `add_command_record` | Terminal contents, selection, command records |
| `set_shell`, `set_bracketed_paste` | Shell state, bracketed paste |
| `set_clipboard`, `set_file_to_open`, `set_picked_profile` | Clipboard; results of the file dialog and the profile picker |
| `set_setting(key, value)`, `settings`, `set_secret`, `secret` | Settings and secrets; setting defaults come from the manifest |
| `set_language`, `set_version`, `set_platform`, `set_theme`, `set_focused` | Application state |
| `add_profile`, `add_profile_group` | Profiles and groups |
| `add_serial_port`, `add_forward`, `add_file`, `set_endpoint_status` | Serial ports, port forwards, local and SFTP files, HTTP endpoint status |

HTTP endpoints do not listen by default; `set_endpoint_status` sets the listening address and port. The `Location` of `add_file` is `Local` or `Sftp(session)`

## Call exports

| Method | Calls |
|---|---|
| `run_command(id, args)`, `run_command_in(id, args, context)` | A command; `context(session)` makes a command context with a session, `args` is JSON text |
| `menu_items(location, context)` | Menus, returning the parsed JSON; locations are `terminal`, `tab`, `toolbar-button:<command>` |
| `panel_open(id, place, arg)`, `panel_render`, `panel_event`, `panel_item_menu`, `panel_close` | Panels |
| `transform_output(session, data)`, `transform_input` | Middleware, returning the rewritten bytes |
| `provide_profiles()` | Dynamic profiles, returning JSON |
| `session_open(type_id, options)`, `session_open_request`, `session_input`, `session_input_from`, `session_resize`, `session_cleared`, `session_close`, `session_writable` | Session types; see their output with `h.host().session_output(session)` |
| `config_event`, `session_event`, `terminal_event`, `ssh_event` | Broadcast events |
| `http_request(endpoint, method, target, headers, body)` | Injects an accepted request (headers and the whole body) for an endpoint the manifest declares, without checking the listening state, Host, Origin or size. Read the response with `h.host().response(id)` |
| `deliver(RequestEvent)` | Delivers a request result event directly |

After each export call the harness delivers the answers the host gives by itself: secrets, clipboard, files, opened sessions, the profile picker and so on. `settle()` delivers the queued events without moving virtual time

## Asynchronous requests

Some requests need the test to answer for the host: `net.fetch`, `terminal.run` jobs, and process, SSH, TCP and serial streams. Call the command or export first, then find the request or stream in the host state:

```rust
use tabby_plugin::log::Level;

h.run_command("fetch", "").unwrap();
let (request, sent) = h.host().fetches().pop().expect("a fetch");
assert_eq!(sent.url, "https://api.example.com/hello");
h.fetch_reply(request, 200, &[("content-type", "text/plain")], "hello");
assert_eq!(h.host().logs(), [(Level::Info, "200 \"hello\"".to_string())]);
```

| Request | Find it | Answer it |
|---|---|---|
| HTTP client | `fetches()`: `(RequestId, HttpRequest)` | `fetch_reply(request, status, headers, body)`; step by step with `fetch_head`, `fetch_body`, `fetch_end`; failure with `fetch_fail` |
| Job | `jobs()`: `(RequestId, SessionId, command)` | `job_output(job, text)`, `job_finish(job, exit)`, `job_finish_with(job, exit, user_input)` |
| Process, SSH, TCP, serial | `streams()`: `StreamRecord`, with the data written and whether it is closed | `stream_data(stream, data)`, `stream_end(stream, StreamEnd::Closed / Exited(Some(0)) / Failed(e))`, `stream_writable` |
| HTTP endpoint response | `response(request)`: status, headers, body, whether finished | The plugin writes it; `http_writable` and `http_disconnect` simulate backpressure and disconnects, `set_http_response_full` makes the next write return `full` |
| Files, secrets, clipboard, opening sessions | Answered by the host | Set up the inputs, then call the export |

`set_stream_full(stream, true)` makes stream writes return `full`. See cancellations and the effects of writes with `cancelled()`, `streams()`, `typed()` and `logs()`

## Timers and virtual time

`advance(ms)` moves virtual time forward, firing the timers due in order and delivering their events:

```rust
use tabby_plugin::log::Level;

h.run_command("sleep", "").unwrap();
assert!(h.host().logs().is_empty());
h.advance(50);
assert_eq!(h.host().logs(), [(Level::Info, "slept 50 ms".to_string())]);
```

`h.timers()` is the number of timers set and `h.host().now()` the virtual time. `sleep` and `interval` are built on `timers`; `yield_now()` takes no time

## Inspect results

| Method | Returns |
|---|---|
| `typed(session)` | Input the plugin typed into the session |
| `notifications()` | Notification titles, bodies and click commands |
| `status_text(id)`, `toolbar_button(command)` | Status bar and toolbar state |
| `panels_opened()`, `panels_closed()`, `panels_invalidated()`, `panel_title(instance)` | Panels |
| `saved_files()`, `opened_urls()` | Saved files, opened links |
| `logs()` | `(Level, String)` pairs written with `log.write` |
| `calls()` | Host functions called (`interface.function`), for checking that a function was not called |
| `subscriptions()` | The events currently subscribed |
| `attention(session)`, `color_scheme(session)`, `provider_changes()` | Attention mark, session color scheme, number of `provider-changed` calls |
| `keep_alive()` | Whether keep-alive was requested |
| `session_output(session)` | Session type output, title, end and restore options |
| `jobs_cancelled()`, `opened_sessions()`, `profiles()`, `profile_secrets()` | Other host state |

## Errors and limits

- `fail_next("ui.clipboard-read", Error::new(ErrorCode::Locked, "locked"))` makes the next call of that host function fail, to test the plugin's error paths
- A host function without its capability returns `denied`: leave a capability out of the manifest, or remove it for the test, to assert that the plugin handles the error
- The mock host enforces the limits on streams, requests, timers, panels and the like. `panel_render` applies the host's view tree parsing limits; redraw requests are merged by virtual time, and the test calls `panel_render` explicitly to get the view
- A native export call over 500 ms is reported as an error after it returns; this does not interrupt execution as in Wasm, and time spent in mock host functions is not measured or deducted
- Translations: after `set_language("zh-CN")`, `t!` uses `locales/zh-CN.po` from the host's folder; a missing text falls back to `en-US.po`, then to the msgid

The mock host verifies the plugin's logic and its contract with the host interfaces; it does not replace the real host. Component linking, permission confirmation, the UI and terminal behavior are covered by the conformance tests ([`conformance/`](../conformance)) and the application's end-to-end tests
