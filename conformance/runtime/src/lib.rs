//! Conformance of the data folder, timers, log and events (`plugin-api.md` 10) and the sandbox
//! (12.1). Cases (command `case`):
//!
//! - `data`: writes, reads and lists files in `/data`
//! - `sandbox`: nothing outside `/data` can be read or written
//! - `timer`, `timer-min`, `interval`: one-shot and repeating timers fire in time
//! - `timer-limit`: 64 timers at a time; clearing one frees its place
//! - `yield`: 1.5 s of work in slices with `yield_now` between stays under the call limit
//! - `log-levels`: one message of each level, `level <name>`
//! - `flood`: 150 messages, `flood <n>`
//! - `unsubscribe`, `subscribe`, `subscribe-refused`: change and check the subscriptions
//!
//! Every broadcast event received is written as `seen event <kind> …`.

use std::time::{Duration, Instant};

use tabby_conformance::{Check, case_name, ensure, expect_code, report, run, seen, spawn_case};
use tabby_plugin::prelude::*;

#[derive(Default)]
pub struct Runtime;

fn data() -> Check {
    let err = |what: &str, e: std::io::Error| format!("{what}: {e}");
    std::fs::write("/data/note.txt", "conformance").map_err(|e| err("write", e))?;
    let read = std::fs::read_to_string("/data/note.txt").map_err(|e| err("read", e))?;
    ensure!(read == "conformance", "read back {read:?}");
    std::fs::create_dir_all("/data/sub").map_err(|e| err("mkdir", e))?;
    std::fs::write("/data/sub/inner.txt", "x").map_err(|e| err("write inner", e))?;
    let mut names: Vec<String> = std::fs::read_dir("/data")
        .map_err(|e| err("list", e))?
        .filter_map(|e| e.ok().map(|e| e.file_name().to_string_lossy().into_owned()))
        .collect();
    names.sort();
    ensure!(names == ["note.txt", "sub"], "listed {names:?}");
    Ok(())
}

fn sandbox() -> Check {
    for path in ["/note.txt", "/etc/passwd", "/tmp/conformance", "/data/../outside.txt"] {
        ensure!(std::fs::write(path, "x").is_err(), "wrote {path}");
    }
    for path in ["/etc/passwd", "/data/../plugin.toml"] {
        ensure!(std::fs::read(path).is_err(), "read {path}");
    }
    ensure!(std::env::vars().next().is_none(), "environment variables are visible");
    Ok(())
}

async fn timer() -> Check {
    let start = Instant::now();
    timers::sleep(30).await.map_err(|e| e.to_string())?;
    ensure!(start.elapsed() >= Duration::from_millis(30), "fired after {:?}", start.elapsed());
    Ok(())
}

async fn timer_min() -> Check {
    let start = Instant::now();
    timers::sleep(0).await.map_err(|e| e.to_string())?;
    ensure!(start.elapsed() >= Duration::from_millis(10), "fired after {:?}", start.elapsed());
    Ok(())
}

async fn interval() -> Check {
    let mut ticks = timers::interval(20).map_err(|e| e.to_string())?;
    let start = Instant::now();
    for n in 1..=3u32 {
        ticks.tick().await;
        let elapsed = start.elapsed();
        ensure!(elapsed >= Duration::from_millis(20 * u64::from(n)), "tick {n} after {elapsed:?}");
    }
    Ok(())
}

fn timer_limit() -> Check {
    let mut timers = Vec::new();
    for n in 0..64 {
        timers.push(timers::interval(60_000).map_err(|e| format!("timer {n}: {e}"))?);
    }
    expect_code("the 65th timer", timers::interval(60_000).map(|_| ()), ErrorCode::Limit)?;
    timers.pop();
    let again = timers::interval(60_000).map_err(|e| format!("after clearing one: {e}"))?;
    drop(again);
    Ok(())
}

/// Busy for `ms` milliseconds.
fn work(ms: u64) {
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(ms) {
        std::hint::black_box(());
    }
}

async fn yields() -> Check {
    let start = Instant::now();
    for _ in 0..30 {
        work(50);
        yield_now().await;
    }
    ensure!(start.elapsed() >= Duration::from_millis(1500), "done after {:?}", start.elapsed());
    Ok(())
}

fn log_levels() -> Check {
    log::trace("level trace");
    log::debug("level debug");
    log::info("level info");
    log::warn("level warn");
    log::error("level error");
    Ok(())
}

#[tabby_plugin::plugin]
impl Plugin for Runtime {
    fn run_command(&'static self, _id: &str, args: Args, _context: CommandContext) -> Result<(), String> {
        let case = case_name(&args)?;
        match case.as_str() {
            "data" => run(&case, data),
            "sandbox" => run(&case, sandbox),
            "timer" => spawn_case(&case, timer()),
            "timer-min" => spawn_case(&case, timer_min()),
            "interval" => spawn_case(&case, interval()),
            "timer-limit" => run(&case, timer_limit),
            "yield" => spawn_case(&case, yields()),
            "log-levels" => run(&case, log_levels),
            "flood" => {
                for n in 0..150 {
                    log::info(format!("flood {n}"));
                }
            }
            "unsubscribe" => run(&case, || {
                events::unsubscribe(&["theme-changed", "session-focused"]);
                Ok(())
            }),
            "subscribe" => run(&case, || events::subscribe(&["theme-changed"]).map_err(|e| e.to_string())),
            "subscribe-refused" => run(&case, || {
                // Not in `events`, unknown, and both: nothing is subscribed.
                expect_code("session-bell", events::subscribe(&["session-bell"]), ErrorCode::Denied)?;
                expect_code("sunrise", events::subscribe(&["sunrise"]), ErrorCode::Invalid)?;
                expect_code("session-focused and sunrise", events::subscribe(&["session-focused", "sunrise"]), ErrorCode::Invalid)
            }),
            "ping" => report(&case, Ok(())),
            other => report(other, Err("unknown case".into())),
        }
        Ok(())
    }

    fn on_theme_changed(&'static self) {
        seen("event theme-changed");
    }

    fn on_language_changed(&'static self, language: &str) {
        seen(format!("event language-changed {language}"));
    }

    fn on_session_focused(&'static self, session: SessionId) {
        seen(format!("event session-focused {session}"));
    }

    fn on_session_blurred(&'static self, session: SessionId) {
        seen(format!("event session-blurred {session}"));
    }
}
