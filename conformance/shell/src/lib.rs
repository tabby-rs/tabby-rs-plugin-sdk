//! Conformance of the shell integration (`plugin-api.md` 5.4), running commands (5.5) and
//! background sessions (4.3). The host's test answers from a table: session 1 is `ready`, 2
//! `busy`, 3 `full-screen`, 4 `unknown`, 5 not connected; others are `not-found`. Cases (command
//! `case`):
//!
//! - `checks`: the errors of `run`, `job-read`, `cancel`, `integrate`; `commands` oldest first
//! - `job`: a job on session 1: `cancel` while it runs, its output (`seen output <bytes>
//!   <skipped>`) and end (`seen finished <exit> <truncated> <user-input>`), `job-read` of what
//!   the host kept, `release`
//! - `sixteen`: 17 jobs one after another: the oldest finished one is released
//! - `background`: `sessions.open` in the background
//!
//! The events are written as `seen started <session> <command> <by>` and `seen ended <session>
//! <command> <exit>`.

use tabby_conformance::{Check, case_name, ensure, expect_code, report, run, seen, spawn_case};
use tabby_plugin::prelude::*;
use tabby_plugin::sessions::{OpenOptions, Place};
use tabby_plugin::terminal::{CommandRecord, JobId};

#[derive(Default)]
pub struct Shell;

fn checks() -> Check {
    let run = |session, command: &str| terminal::run(session, command).map(|job| job.id);
    expect_code("run busy", run(2, "ls"), ErrorCode::Busy)?;
    expect_code("run full-screen", run(3, "ls"), ErrorCode::FullScreen)?;
    expect_code("run unknown", run(4, "ls"), ErrorCode::NoShellIntegration)?;
    expect_code("run closed", run(5, "ls"), ErrorCode::Closed)?;
    expect_code("run 99", run(99, "ls"), ErrorCode::NotFound)?;
    expect_code("run lines", run(1, "a\nb"), ErrorCode::MultilineUnsupported)?;
    expect_code("run empty", run(1, "  "), ErrorCode::Invalid)?;
    expect_code("job-read 999", JobId(999).read(0, 10), ErrorCode::NotFound)?;
    expect_code("cancel 999", JobId(999).cancel(), ErrorCode::NotFound)?;
    let commands = terminal::commands(1, 2).map_err(|e| format!("commands: {e}"))?;
    let names: Vec<&str> = commands.iter().map(|c| c.command.as_str()).collect();
    ensure!(names == ["make", "ls"], "commands: {names:?}");
    ensure!(commands[1].by.as_deref() == Some("conformance-shell") && commands[1].exit == Some(2), "commands: {commands:?}");
    expect_code("commands 99", terminal::commands(99, 1), ErrorCode::NotFound)?;
    terminal::integrate(1).map_err(|e| format!("integrate ready: {e}"))?;
    terminal::integrate(2).map_err(|e| format!("integrate busy: {e}"))?;
    terminal::integrate(4).map_err(|e| format!("integrate unknown: {e}"))?;
    expect_code("integrate full-screen", terminal::integrate(3), ErrorCode::FullScreen)?;
    expect_code("integrate closed", terminal::integrate(5), ErrorCode::Closed)
}

async fn job() -> Check {
    let job = terminal::run(1, "make").map_err(|e| format!("run: {e}"))?;
    let id = job.id;
    id.cancel().map_err(|e| format!("cancel: {e}"))?;
    let mut output = job.output;
    while let Some(chunk) = output.next().await {
        seen(format!("output {} {}", chunk.text.len(), chunk.skipped));
    }
    let finished = job.finished.await;
    ensure!(finished.job == id.0, "finished: {finished:?}");
    seen(format!("finished {:?} {} {} {}", finished.exit, finished.truncated, finished.user_input, finished.duration_ms));
    let chunk = id.read(0, 4).map_err(|e| format!("read: {e}"))?;
    ensure!(chunk.dropped_before == 1 << 20 && chunk.next == chunk.dropped_before + 4 && chunk.text == "xxxx", "read: {chunk:?}");
    let end = id.read(u64::MAX, 4).map_err(|e| format!("read at the end: {e}"))?;
    ensure!(end.text.is_empty() && end.next == 2 << 20, "read at the end: {end:?}");
    expect_code("cancel finished", id.cancel(), ErrorCode::NotFound)?;
    id.release();
    expect_code("read released", id.read(0, 4), ErrorCode::NotFound)
}

async fn sixteen() -> Check {
    let mut ids = Vec::new();
    for n in 0..17 {
        let job = terminal::run(1, &format!("job {n}")).map_err(|e| format!("run {n}: {e}"))?;
        ids.push(job.id);
        job.finished.await;
    }
    expect_code("oldest", ids[0].read(0, 1), ErrorCode::NotFound)?;
    for (n, id) in ids.iter().enumerate().skip(1) {
        id.read(0, 1).map_err(|e| format!("job {n} released: {e}"))?;
        id.release();
    }
    Ok(())
}

async fn background() -> Check {
    let opened = sessions::open(OpenOptions::local_shell(None).place(Place::background())).map_err(|e| format!("open: {e}"))?.opened().await;
    ensure!(opened == Ok(8), "open: {opened:?}");
    Ok(())
}

#[tabby_plugin::plugin]
impl Plugin for Shell {
    fn run_command(&'static self, _id: &str, args: Args, _context: CommandContext) -> Result<(), String> {
        let case = case_name(&args)?;
        match case.as_str() {
            "checks" => run(&case, checks),
            "job" => spawn_case(&case, job()),
            "sixteen" => spawn_case(&case, sixteen()),
            "background" => spawn_case(&case, background()),
            "ping" => report(&case, Ok(())),
            other => report(other, Err("unknown case".into())),
        }
        Ok(())
    }

    fn on_command_started(&'static self, session: SessionId, command: CommandRecord) {
        seen(format!("started {session} {} {:?}", command.command, command.by));
    }

    fn on_command_finished(&'static self, session: SessionId, command: CommandRecord) {
        seen(format!("ended {session} {} {:?}", command.command, command.exit));
    }
}
