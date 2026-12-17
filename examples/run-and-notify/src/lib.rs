//! Runs the command of the settings in the focused terminal (`terminal::run`, which needs shell
//! integration), counts the output lines as they come, shows the elapsed seconds in the status
//! bar, and notifies when the command ends. Three tasks share the job: one reads its output, one
//! ticks the clock, one waits for the end.

use std::cell::Cell;
use std::rc::Rc;

use tabby_plugin::prelude::*;

#[derive(Settings, Default)]
struct Config {
    command: String,
    notify_after: u32,
}

#[derive(Default)]
pub struct RunAndNotify {
    running: Cell<bool>,
}

fn status(text: &str) {
    let _ = ui::set_status_text("job", text);
}

#[tabby_plugin::plugin]
impl Plugin for RunAndNotify {
    fn run_command(&'static self, _id: &str, _args: Args, context: CommandContext) -> Result<(), String> {
        let session = context.session.ok_or_else(|| t!("No terminal is focused"))?;
        if self.running.get() {
            return Err(t!("A command is already running"));
        }
        let config = Config::load();
        let job = terminal::run(session, &config.command).map_err(|e| match e.code {
            ErrorCode::NoShellIntegration => t!("The terminal has no shell integration"),
            _ => e.to_string(),
        })?;
        self.running.set(true);
        let lines = Rc::new(Cell::new(0usize));

        let counted = lines.clone();
        let mut output = job.output;
        spawn(async move {
            while let Some(piece) = output.next().await {
                counted.set(counted.get() + piece.text.matches('\n').count());
            }
        });

        let seconds = Rc::new(Cell::new(0u32));
        let ticked = seconds.clone();
        let command = config.command.clone();
        spawn(async move {
            let Ok(mut clock) = timers::interval(1000) else { return };
            while self.running.get() {
                status(&t!("{command}: {seconds} s", command = command.clone(), seconds = ticked.get()));
                clock.tick().await;
                ticked.set(ticked.get() + 1);
            }
        });

        let Config { command, notify_after } = config;
        spawn(async move {
            let finished = job.finished.await;
            self.running.set(false);
            status("");
            if seconds.get() < notify_after {
                return;
            }
            let title = match finished.exit {
                Some(0) => t!("{command} succeeded", command = command.clone()),
                Some(code) => t!("{command} failed ({code})", command = command.clone(), code = code),
                None => t!("{command} was stopped", command = command.clone()),
            };
            let body = t!("{lines, plural, one {# line} other {# lines}} in {seconds} s", lines = lines.get(), seconds = seconds.get());
            let _ = ui::notify(&title, &body);
        });
        Ok(())
    }
}
