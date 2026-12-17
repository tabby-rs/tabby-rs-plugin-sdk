//! Conformance of sessions (`plugin-api.md` 4.1–4.2), terminal reads and writes (5.1–5.3),
//! middleware (5.6) and session types (6.3–6.5). The host's test answers the session functions
//! from a table: sessions 1 (`one`) and 2 (`two`); others are `not-found`. Cases (command `case`):
//!
//! - `query`: `sessions.list` and `get`
//! - `open`: `sessions.open` with each target, its states, argument checks; `reopen-closed`,
//!   `pick-profile`
//! - `actions`: focus, show, move-to, rename, reconnect, close
//! - `terminal`: read, size, selection, write, observe
//! - `observe-off`, `observe-on`: stop and start the output copies of session 1
//!
//! Events the plugin gets are written as `seen` lines: `opened <id> <key>`, `changed <id>
//! <title> <connected>`, `closed <id>`, `bell <id>`, `output <id> <text>`, `dropped <id>
//! <bytes>`. Its middleware turns output to upper case (and spins 40 ms on `slow`) and input `x`
//! into `y` (and emits `emitted` towards the session on `emit`). Its session type `echo` writes
//! `seen open …`, `input …`, `resize …`, `cleared …`, `close …`, answers input with itself, fills
//! the terminal on `flood` (`seen full`, then `seen writable`), ends on `end`.

use serde_json::json;
use tabby_conformance::{Check, case_name, ensure, expect_code, report, run, seen, spawn_case};
use tabby_plugin::prelude::*;
use tabby_plugin::session_types::OpenRequest;
use tabby_plugin::sessions::{OpenOptions, OpenState, Place};
use tabby_plugin::terminal::{Direction, OutputChunk};

#[derive(Default)]
pub struct Sessions;

fn query() -> Check {
    let ids: Vec<SessionId> = sessions::list().iter().map(|s| s.id).collect();
    ensure!(ids == [1, 2], "list: {ids:?}");
    let one = sessions::get(1).map_err(|e| format!("get 1: {e}"))?;
    ensure!(one.title == "one" && one.key == "key-1", "get 1: {one:?}");
    expect_code("get 99", sessions::get(99), ErrorCode::NotFound)
}

async fn open() -> Check {
    // Every state reaches the plugin: waiting for the user, then opened.
    let options = OpenOptions::local_shell(None).place(Place::split_right().next_to(1).ratio(0.3)).activate(false).cwd("/tmp");
    let mut opening = sessions::open(options).map_err(|e| format!("open local: {e}"))?;
    let first = opening.next().await;
    ensure!(first == Some(OpenState::WaitingForUser(7)), "open local first: {first:?}");
    let second = opening.next().await;
    ensure!(second == Some(OpenState::Opened(7)), "open local then: {second:?}");

    let id = sessions::open(OpenOptions::profile("p1")).map_err(|e| format!("open profile: {e}"))?.opened().await;
    ensure!(id == Ok(7), "open profile: {id:?}");
    let refused = sessions::open(OpenOptions::shell_on(2).place(Place::tab())).map_err(|e| format!("open shell-on: {e}"))?.opened().await;
    expect_code("open shell-on", refused, ErrorCode::ChannelRefused)?;
    let own = OpenOptions::session_type("echo", &json!({ "a": 1 })).place(Place::split_bottom());
    let own = sessions::open(own).map_err(|e| format!("open echo: {e}"))?.opened().await;
    ensure!(own == Ok(7), "open echo: {own:?}");
    let quick = sessions::open(OpenOptions::quick_connect("u@h:22")).map_err(|e| format!("open quick connect: {e}"))?.opened().await;
    ensure!(quick == Ok(7), "open quick connect: {quick:?}");

    expect_code("ratio 0.95", sessions::open(OpenOptions::profile("p1").place(Place::tab().ratio(0.95))).map(|_| ()), ErrorCode::Invalid)?;
    expect_code("type of nobody", sessions::open(OpenOptions::session_type("nope", &json!({}))).map(|_| ()), ErrorCode::NotFound)?;

    let reopened = sessions::reopen_closed().map_err(|e| format!("reopen-closed: {e}"))?.opened().await;
    expect_code("reopen-closed", reopened, ErrorCode::NotFound)?;
    let picked = sessions::pick_profile().await;
    ensure!(picked == Ok(Some("p1".into())), "pick-profile: {picked:?}");
    Ok(())
}

fn actions() -> Check {
    let all = [
        ("focus", sessions::focus(1)),
        ("show", sessions::show(1)),
        ("move-to", sessions::move_to(1, Place::split_bottom().next_to(2).ratio(0.4))),
        ("rename", sessions::rename(1, "renamed")),
        ("reconnect", sessions::reconnect(1)),
        ("close", sessions::close(1)),
    ];
    for (what, result) in all {
        result.map_err(|e| format!("{what}: {e}"))?;
    }
    expect_code("focus 99", sessions::focus(99), ErrorCode::NotFound)?;
    expect_code("move-to ratio", sessions::move_to(1, Place::tab().ratio(2.0)), ErrorCode::Invalid)
}

fn terminal_case() -> Check {
    let lines = terminal::read(1, None, 2).map_err(|e| format!("read: {e}"))?;
    ensure!(lines.first == 10 && lines.last == 11 && lines.oldest == 5 && lines.text == ["a", "b"], "read: {lines:?}");
    expect_code("read 99", terminal::read(99, None, 1), ErrorCode::NotFound)?;
    let size = terminal::size(1).map_err(|e| format!("size: {e}"))?;
    ensure!(size.columns == 80 && size.rows == 24 && size.alternate_screen && size.cursor_line == 30 && size.cursor_column == 4, "size: {size:?}");
    let selection = terminal::selection(1).map_err(|e| format!("selection: {e}"))?;
    ensure!(selection.as_deref() == Some("selected"), "selection: {selection:?}");
    terminal::write(1, "ls\r").map_err(|e| format!("write: {e}"))?;
    expect_code("write 99", terminal::write(99, "x"), ErrorCode::NotFound)?;
    expect_code("observe 99", terminal::observe(99, true), ErrorCode::NotFound)
}

fn text(data: &[u8]) -> String {
    String::from_utf8_lossy(data).replace('\r', "\\r").replace('\n', "\\n")
}

/// Fills the terminal to its last byte (halving the block on `full`), then writes once more
/// when it has room.
fn flood(session: SessionId) {
    let mut size = 1 << 20;
    while size > 0 {
        match session_types::output(session, &vec![b'.'; size]) {
            Ok(()) => {}
            Err(e) if e.code == ErrorCode::Full => size /= 2,
            Err(e) => return seen(format!("flood failed: {e}")),
        }
    }
    spawn(async move {
        match session_types::write(session, "after").await {
            Ok(()) => seen("writable"),
            Err(e) => seen(format!("write failed: {e}")),
        }
    });
    // The executor polls in spawn order: only signal readiness to the host once the writer
    // has tried to write into the full buffer and registered for the next event.
    spawn(async move { seen(format!("full {session}")); });
}

#[tabby_plugin::plugin]
impl Plugin for Sessions {
    fn stop(&'static self) {
        seen("stop");
    }

    fn run_command(&'static self, _id: &str, args: Args, _context: CommandContext) -> Result<(), String> {
        let case = case_name(&args)?;
        match case.as_str() {
            "query" => run(&case, query),
            "open" => spawn_case(&case, open()),
            "actions" => run(&case, actions),
            "terminal" => run(&case, terminal_case),
            "observe-off" => run(&case, || terminal::observe(1, false).map_err(|e| e.to_string())),
            "observe-on" => run(&case, || terminal::observe(1, true).map_err(|e| e.to_string())),
            "ping" => report(&case, Ok(())),
            other => report(other, Err("unknown case".into())),
        }
        Ok(())
    }

    fn on_session_opened(&'static self, session: SessionInfo) {
        seen(format!("opened {} {}", session.id, session.key));
    }

    fn on_session_changed(&'static self, session: SessionInfo) {
        seen(format!("changed {} {} {}", session.id, session.title, session.connected));
    }

    fn on_session_closed(&'static self, session: SessionId) {
        seen(format!("closed {session}"));
    }

    fn on_session_bell(&'static self, session: SessionId) {
        seen(format!("bell {session}"));
    }

    fn on_output(&'static self, session: SessionId, chunks: Vec<OutputChunk>) {
        let data: Vec<u8> = chunks.iter().flat_map(|c| c.data.iter().copied()).collect();
        if chunks.iter().any(|c| c.time_ms == 0) {
            seen("output without a time");
        }
        seen(format!("output {session} {}", text(&data)));
    }

    fn on_output_dropped(&'static self, session: SessionId, bytes: u64) {
        seen(format!("dropped {session} {bytes}"));
    }

    fn transform_output(&'static self, _session: SessionId, data: Vec<u8>) -> Vec<u8> {
        if data == b"slow" {
            let start = std::time::Instant::now();
            while start.elapsed() < std::time::Duration::from_millis(40) {}
            return data;
        }
        data.to_ascii_uppercase()
    }

    fn transform_input(&'static self, session: SessionId, data: Vec<u8>) -> Vec<u8> {
        if data == b"emit" {
            if let Err(e) = terminal::emit(session, Direction::ToSession, "emitted") {
                seen(format!("emit failed: {e}"));
            }
            return data;
        }
        data.iter().map(|&b| if b == b'x' { b'y' } else { b }).collect()
    }

    fn session_open(&'static self, request: OpenRequest) -> Result<(), String> {
        if request.options.get("fail").is_some() {
            return Err("asked to fail".into());
        }
        let session = request.session;
        seen(format!(
            "open {session} {} {} {} {} {}x{}",
            request.key,
            request.type_id,
            request.reason.as_str(),
            request.options,
            request.columns,
            request.rows
        ));
        session_types::output(session, "ready\r\n").map_err(|e| e.to_string())?;
        session_types::set_title(session, "Echo title").map_err(|e| e.to_string())?;
        session_types::set_restore(session, &json!({ "restored": true })).map_err(|e| e.to_string())?;
        Ok(())
    }

    fn session_input(&'static self, session: SessionId, data: Vec<u8>, source: InputSource) {
        seen(format!("input {session} {} {}", source.as_str(), text(&data)));
        match data.as_slice() {
            b"flood" => flood(session),
            b"end" => session_types::end(session, Some("bye")),
            _ => {
                let _ = session_types::output(session, &data);
            }
        }
    }

    fn session_resize(&'static self, session: SessionId, columns: u32, rows: u32) {
        seen(format!("resize {session} {columns}x{rows}"));
    }

    fn session_cleared(&'static self, session: SessionId) {
        seen(format!("cleared {session}"));
    }

    fn session_close(&'static self, session: SessionId) {
        seen(format!("close {session}"));
    }
}
