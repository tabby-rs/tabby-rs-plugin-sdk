//! Commands: `greet` shows a notification with a setting and the focused session's title,
//! `paste-upper` reads the clipboard (a request answered later) and types it in capitals.

use tabby_plugin::prelude::*;

#[derive(Settings, Default)]
struct Config {
    greeting: String,
}

#[derive(Default)]
pub struct HelloCommand;

#[tabby_plugin::plugin]
impl Plugin for HelloCommand {
    fn run_command(&'static self, id: &str, _args: Args, context: CommandContext) -> Result<(), String> {
        match id {
            "greet" => {
                let config = Config::load();
                let title = match context.session {
                    Some(session) => sessions::get(session).map_err(|e| e.to_string())?.title,
                    None => t!("nobody"),
                };
                ui::notify(&t!("{greeting}, {title}!", greeting = config.greeting, title = title), "").map_err(|e| e.to_string())
            }
            "paste-upper" => {
                let session = context.session.ok_or_else(|| t!("No terminal is focused"))?;
                spawn(async move {
                    match clipboard::read().await {
                        Ok(text) => {
                            if let Err(e) = terminal::write(session, text.to_uppercase()) {
                                log::warn(format!("paste: {e}"));
                            }
                        }
                        Err(e) => log::warn(format!("clipboard: {e}")),
                    }
                });
                Ok(())
            }
            other => Err(format!("unknown command {other}")),
        }
    }
}
