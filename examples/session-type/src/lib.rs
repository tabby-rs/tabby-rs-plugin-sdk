//! A session type: a terminal whose bytes the plugin produces. `open` runs when a profile of the
//! type opens (also restored or reconnected); typed input comes back through `session_input`; the
//! plugin writes with `session_types::output` and ends the session with `end`.

use std::cell::RefCell;
use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use tabby_plugin::prelude::*;
use tabby_plugin::session_types::OpenRequest;
use tabby_plugin::strings::OpenReason;

#[derive(Deserialize, Serialize)]
struct Options {
    #[serde(default = "default_prompt")]
    prompt: String,
}

fn default_prompt() -> String {
    "echo> ".into()
}

#[derive(Default)]
pub struct EchoSession {
    prompts: RefCell<HashMap<SessionId, String>>,
    lines: RefCell<HashMap<SessionId, String>>,
}

impl EchoSession {
    fn prompt(&self, session: SessionId) -> String {
        self.prompts.borrow().get(&session).cloned().unwrap_or_else(default_prompt)
    }

    fn show(&self, session: SessionId, text: &str) {
        let _ = session_types::output(session, text.replace('\n', "\r\n"));
    }
}

#[tabby_plugin::plugin]
impl Plugin for EchoSession {
    fn session_open(&'static self, request: OpenRequest) -> Result<(), String> {
        let options: Options = request.options_as()?;
        let session = request.session;
        // What a restored or reconnected session gets instead of the profile's fields.
        let _ = session_types::set_restore(session, &options);
        let _ = session_types::set_title(session, &t!("Example echo"));
        self.prompts.borrow_mut().insert(session, options.prompt.clone());
        let greeting = match request.reason {
            OpenReason::Restored => t!("Restored."),
            OpenReason::Reconnected => t!("Reconnected."),
            _ => t!("Type exit to end the session."),
        };
        self.show(session, &format!("{greeting}\n{}", options.prompt));
        Ok(())
    }

    fn session_input(&'static self, session: SessionId, data: Vec<u8>, _source: InputSource) {
        let text = String::from_utf8_lossy(&data).into_owned();
        for c in text.chars() {
            match c {
                '\r' | '\n' => {
                    let line = self.lines.borrow_mut().remove(&session).unwrap_or_default();
                    if line.trim() == "exit" {
                        self.prompts.borrow_mut().remove(&session);
                        session_types::end(session, Some(&t!("Bye")));
                        return;
                    }
                    self.show(session, &format!("\n{line}\n{}", self.prompt(session)));
                }
                '\u{7f}' | '\u{8}' => {
                    self.lines.borrow_mut().entry(session).or_default().pop();
                    self.show(session, "\u{8} \u{8}");
                }
                c if !c.is_control() => {
                    self.lines.borrow_mut().entry(session).or_default().push(c);
                    self.show(session, &c.to_string());
                }
                _ => {}
            }
        }
    }

    fn session_resize(&'static self, _session: SessionId, _columns: u32, _rows: u32) {}

    fn session_cleared(&'static self, session: SessionId) {
        self.show(session, &self.prompt(session));
    }

    fn session_close(&'static self, session: SessionId) {
        self.prompts.borrow_mut().remove(&session);
        self.lines.borrow_mut().remove(&session);
    }
}
