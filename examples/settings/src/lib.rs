//! Configuration: typed settings from `[[contributes.settings]]`, a `secret` setting read and
//! written asynchronously, and `settings-changed` when the user edits the settings page.

use tabby_plugin::prelude::*;

/// The settings declared in `plugin.toml`; keys `-` and `.` are written `_`.
#[derive(Settings, Default)]
struct Config {
    greeting: String,
    count: u32,
    mode: String,
}

#[derive(Default)]
pub struct SettingsExample;

#[tabby_plugin::plugin]
impl Plugin for SettingsExample {
    fn run_command(&'static self, id: &str, _args: Args, _context: CommandContext) -> Result<(), String> {
        match id {
            "show" => {
                let config = Config::load();
                log::info(format!("settings {} {} {}", config.greeting, config.count, config.mode));
                Ok(())
            }
            // Secrets are requests answered later: a task waits for the answer.
            "save-token" => {
                spawn(async {
                    match config::set_secret("token", Some("s3cret")).await {
                        Ok(()) => log::info("token saved"),
                        Err(e) => log::warn(format!("token: {e}")),
                    }
                });
                Ok(())
            }
            "read-token" => {
                spawn(async {
                    match config::secret("token").await {
                        Ok(value) => log::info(format!("token {value:?}")),
                        Err(e) => log::warn(format!("token: {e}")),
                    }
                });
                Ok(())
            }
            other => Err(format!("unknown command {other}")),
        }
    }

    fn on_settings_changed(&'static self) {
        log::info(format!("settings changed {}", Config::load().greeting));
    }
}
