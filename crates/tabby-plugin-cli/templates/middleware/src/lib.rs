//! Middleware: rewrites the output of every terminal on its way to the screen, highlighting a
//! word of the settings. The transform runs on the session thread for every chunk: it only does
//! work proportional to the chunk, and keeps nothing waiting.

use std::cell::{Cell, RefCell};

use tabby_plugin::prelude::*;
use tabby_plugin::tui::{Color, Style};

#[derive(Settings, Default)]
struct Config {
    word: String,
}

pub struct HelloMiddleware {
    enabled: Cell<bool>,
    word: RefCell<String>,
}

impl Default for HelloMiddleware {
    fn default() -> Self {
        HelloMiddleware { enabled: Cell::new(true), word: RefCell::new(String::new()) }
    }
}

impl HelloMiddleware {
    fn show_state(&self) {
        let text = if self.enabled.get() { t!("Highlight: on") } else { t!("Highlight: off") };
        let _ = ui::set_status_text("state", &text);
    }
}

#[tabby_plugin::plugin]
impl Plugin for HelloMiddleware {
    fn start(&'static self) {
        self.on_settings_changed();
        self.show_state();
    }

    fn run_command(&'static self, _id: &str, _args: Args, _context: CommandContext) -> Result<(), String> {
        self.enabled.set(!self.enabled.get());
        self.show_state();
        Ok(())
    }

    fn on_language_changed(&'static self, _language: &str) {
        self.show_state();
    }

    fn on_settings_changed(&'static self) {
        *self.word.borrow_mut() = Config::load().word;
    }

    /// Words split between two chunks are not highlighted: matching across chunks would hold
    /// output back.
    fn transform_output(&'static self, _session: SessionId, data: Vec<u8>) -> Vec<u8> {
        let word = self.word.borrow();
        if !self.enabled.get() || word.is_empty() {
            return data;
        }
        let Ok(text) = std::str::from_utf8(&data) else { return data };
        let painted = Style::new().fg(Color::BrightRed).bold().paint(&word);
        text.replace(word.as_str(), &painted).into_bytes()
    }
}
