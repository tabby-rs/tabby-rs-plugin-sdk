//! A session type: a terminal whose session is the plugin. It reads the keys typed with a line
//! editor and answers commands: `help`, `echo <text>`, `wait <ms>`, `exit`. Its options are saved
//! with the tabs (`set_restore`): a restored tab, or one reconnected after the plugin restarted,
//! opens with the same prompt.

use std::cell::RefCell;
use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use tabby_plugin::prelude::*;
use tabby_plugin::session_types::OpenRequest;
use tabby_plugin::strings::OpenReason;
use tabby_plugin::tui::{Color, Edit, LineEditor, Style};

#[derive(Deserialize, Serialize)]
struct Options {
    #[serde(default = "default_prompt")]
    prompt: String,
}

fn default_prompt() -> String {
    "hello> ".into()
}

#[derive(Default)]
pub struct HelloSession {
    editors: RefCell<HashMap<SessionId, LineEditor>>,
}

/// Writes to the session's terminal, line breaks as CR LF; the session is gone when it fails.
fn show(session: SessionId, text: &str) {
    let _ = session_types::output(session, text.replace('\n', "\r\n"));
}

impl HelloSession {
    fn run(&'static self, session: SessionId, line: &str) {
        let (command, rest) = line.trim().split_once(' ').unwrap_or((line.trim(), ""));
        match command {
            "" => {}
            "help" => show(session, &format!("{}\n", t!("Commands: help, echo <text>, wait <ms>, exit"))),
            "echo" => show(session, &format!("{rest}\n")),
            "wait" => {
                let ms = rest.parse().unwrap_or(1000);
                spawn(async move {
                    let _ = timers::sleep(ms).await;
                    show(session, &format!("\r{}\n", t!("waited {ms} ms", ms = ms)));
                    self.prompt(session);
                });
                return;
            }
            "exit" => {
                self.editors.borrow_mut().remove(&session);
                session_types::end(session, Some(&t!("Bye")));
                return;
            }
            other => show(session, &format!("{}\n", Style::new().fg(Color::Red).paint(&t!("unknown command {command}", command = other)))),
        }
        self.prompt(session);
    }

    fn prompt(&self, session: SessionId) {
        if let Some(editor) = self.editors.borrow().get(&session) {
            show(session, &editor.render());
        }
    }
}

#[tabby_plugin::plugin]
impl Plugin for HelloSession {
    fn on_language_changed(&'static self, _language: &str) {
        let title = t!("Hello shell");
        for &session in self.editors.borrow().keys() {
            let _ = session_types::set_title(session, &title);
        }
    }

    fn session_open(&'static self, request: OpenRequest) -> Result<(), String> {
        let options: Options = request.options_as()?;
        let session = request.session;
        let _ = session_types::set_restore(session, &options);
        self.editors.borrow_mut().insert(session, LineEditor::new(options.prompt));
        let _ = session_types::set_title(session, &t!("Hello shell"));
        let greeting = match request.reason {
            OpenReason::Restored => t!("Restored after a restart."),
            OpenReason::Reconnected => t!("Reconnected after the plugin restarted."),
            _ => t!("Type help for the commands."),
        };
        show(session, &format!("{greeting}\n"));
        self.prompt(session);
        Ok(())
    }

    fn session_input(&'static self, session: SessionId, data: Vec<u8>, _source: InputSource) {
        let edits = match self.editors.borrow_mut().get_mut(&session) {
            Some(editor) => editor.feed(&data),
            None => return,
        };
        for edit in edits {
            match edit {
                Edit::Changed => self.prompt(session),
                Edit::Submit(line) => {
                    let echo = self.editors.borrow().get(&session).map(|e| e.submitted(&line));
                    let _ = session_types::output(session, echo.unwrap_or_default());
                    self.run(session, &line);
                }
                Edit::Interrupt => {
                    show(session, "^C\n");
                    self.prompt(session);
                }
                Edit::Eof => self.run(session, "exit"),
            }
        }
    }

    fn session_close(&'static self, session: SessionId) {
        self.editors.borrow_mut().remove(&session);
    }
}
