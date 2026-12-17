//! The terminal: read the screen, take copies of a session's output (`terminal::observe`), write
//! input, and run a command as a job whose output and end arrive as events.

use std::cell::{Cell, RefCell};

use tabby_plugin::prelude::*;
use tabby_plugin::terminal::OutputChunk;

#[derive(Settings, Default)]
struct Config {
    command: String,
}

#[derive(Default)]
pub struct TerminalExample {
    watched: RefCell<Option<SessionId>>,
    running: Cell<bool>,
}

#[tabby_plugin::plugin]
impl Plugin for TerminalExample {
    fn run_command(&'static self, id: &str, _args: Args, context: CommandContext) -> Result<(), String> {
        let session = context.session.ok_or_else(|| t!("No terminal is focused"))?;
        match id {
            "read" => {
                let lines = terminal::read(session, None, 5).map_err(|e| e.message)?;
                log::info(format!("lines {}..{} of {}", lines.first, lines.last, lines.text.join(" | ")));
                Ok(())
            }
            "watch" => {
                let mut watched = self.watched.borrow_mut();
                if watched.as_ref() == Some(&session) {
                    terminal::observe(session, false).map_err(|e| e.message)?;
                    *watched = None;
                    log::info("stopped watching");
                } else {
                    terminal::observe(session, true).map_err(|e| e.message)?;
                    *watched = Some(session);
                    log::info("watching");
                }
                Ok(())
            }
            "run" => {
                if self.running.get() {
                    return Err(t!("A command is already running"));
                }
                let job = terminal::run(session, &Config::load().command).map_err(|e| e.message)?;
                self.running.set(true);
                spawn(async move {
                    let text = job.output.text().await;
                    let finished = job.finished.await;
                    self.running.set(false);
                    log::info(format!("job {:?} exit {:?}", text, finished.exit));
                });
                Ok(())
            }
            other => Err(format!("unknown command {other}")),
        }
    }

    fn on_output(&'static self, session: SessionId, chunks: Vec<OutputChunk>) {
        let bytes: usize = chunks.iter().map(|chunk| chunk.data.len()).sum();
        log::info(format!("output {session} {bytes} bytes"));
    }
}
