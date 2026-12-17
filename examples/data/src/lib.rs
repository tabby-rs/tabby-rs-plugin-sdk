//! Data and running: timers, `yield_now`, the log, broadcast events and what the application
//! tells about itself.

use std::sync::atomic::{AtomicBool, Ordering};

use tabby_plugin::prelude::*;

#[derive(Default)]
pub struct DataExample {
    subscribed: AtomicBool,
}

#[tabby_plugin::plugin]
impl Plugin for DataExample {
    fn run_command(&'static self, id: &str, _args: Args, _context: CommandContext) -> Result<(), String> {
        match id {
            "sleep" => {
                spawn(async move {
                    // Timers run on the plugin's virtual time; the host fires them.
                    match timers::sleep(50).await {
                        Ok(()) => log::info("slept 50 ms"),
                        Err(e) => log::warn(e.message),
                    }
                });
                Ok(())
            }
            "ticks" => {
                let mut interval = timers::interval(100).map_err(|e| e.message)?;
                spawn(async move {
                    for _ in 0..3 {
                        interval.tick().await;
                        log::info("tick");
                    }
                });
                Ok(())
            }
            "yield" => {
                spawn(async move {
                    log::info("before yielding");
                    tabby_plugin::yield_now().await;
                    log::info("after yielding");
                });
                Ok(())
            }
            "logs" => {
                log::trace("trace message");
                log::debug("debug message");
                log::info("info message");
                log::warn("warn message");
                log::error("error message");
                Ok(())
            }
            "subscribe" => {
                if self.subscribed.swap(true, Ordering::Relaxed) {
                    events::unsubscribe(&["session-focused"]);
                    log::info("unsubscribed");
                } else {
                    events::subscribe(&["session-focused"]).map_err(|e| e.message)?;
                    log::info("subscribed");
                }
                Ok(())
            }
            "info" => {
                let platform = app::platform();
                let theme = app::theme();
                log::info(format!(
                    "version {}, language {}, {}, {}, {}, dark {}, UTC{:+}",
                    app::version(),
                    app::language(),
                    platform.os,
                    platform.arch,
                    platform.home,
                    theme.dark,
                    app::utc_offset(),
                ));
                log::info(format!("focused: {}", app::focused()));
                Ok(())
            }
            other => Err(format!("unknown command {other}")),
        }
    }

    fn on_session_focused(&'static self, session: SessionId) {
        log::info(format!("session {session} focused"));
    }
}
