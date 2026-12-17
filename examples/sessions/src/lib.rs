//! Sessions: read them, act on them, open one in the background (a real terminal no tab shows)
//! and follow their events. Reading sessions needs no capability; opening, renaming and the
//! events need `sessions` and the `events` declarations.

use tabby_plugin::prelude::*;
use tabby_plugin::sessions::{OpenOptions, Place};

#[derive(Default)]
pub struct SessionsExample;

#[tabby_plugin::plugin]
impl Plugin for SessionsExample {
    fn run_command(&'static self, id: &str, _args: Args, context: CommandContext) -> Result<(), String> {
        match id {
            "list" => {
                for session in sessions::list() {
                    log::info(format!(
                        "session {} {:?} {} {:?}",
                        session.id, session.title, session.kind.as_str(), session.background_owner
                    ));
                }
                Ok(())
            }
            "background" => {
                // A background session has a real terminal and shell integration; close it with
                // `sessions::close` or by deactivating the plugin.
                let opening = sessions::open(OpenOptions::local_shell(None).place(Place::background())).map_err(|e| e.message)?;
                spawn(async move {
                    match opening.opened().await {
                        Ok(session) => log::info(format!("background session {session}")),
                        Err(e) => log::warn(format!("background: {e}")),
                    }
                });
                Ok(())
            }
            "rename" => {
                let session = context.session.ok_or_else(|| t!("No terminal is focused"))?;
                sessions::rename(session, &t!("Renamed by the example")).map_err(|e| e.message)
            }
            other => Err(format!("unknown command {other}")),
        }
    }

    fn on_session_opened(&'static self, session: SessionInfo) {
        log::info(format!("opened {} {}", session.id, session.title));
    }

    fn on_session_closed(&'static self, session: SessionId) {
        log::info(format!("closed {session}"));
    }

    fn on_session_changed(&'static self, session: SessionInfo) {
        log::info(format!("changed {} {:?}", session.id, session.title));
    }
}
