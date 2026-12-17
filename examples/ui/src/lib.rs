//! The interface: a notification whose click runs a command, the clipboard, a status bar item, a
//! link and a small panel. Elements of a panel are drawn by the host in the application theme;
//! plugins give keys and values, not colors.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;

use serde_json::json;
use tabby_plugin::prelude::*;
use tabby_plugin::ui::CommandCall;

#[derive(Default)]
pub struct UiExample {
    open: RefCell<BTreeSet<PanelInstance>>,
    clicks: Cell<u32>,
}

#[tabby_plugin::plugin]
impl Plugin for UiExample {
    fn run_command(&'static self, id: &str, _args: Args, _context: CommandContext) -> Result<(), String> {
        let failed = |e: Error| e.to_string();
        match id {
            "notify" => ui::notify_with_action(&t!("Example"), &t!("Click to run a command"), &CommandCall::new("clicked")).map_err(failed),
            "clicked" => {
                self.clicks.set(self.clicks.get() + 1);
                log::info(format!("clicked {}", self.clicks.get()));
                Ok(())
            }
            "copy" => {
                spawn(async {
                    match clipboard::read().await {
                        Ok(text) => {
                            let _ = clipboard::write(&text.to_uppercase());
                            log::info("copied");
                        }
                        Err(e) => log::warn(format!("clipboard: {e}")),
                    }
                });
                Ok(())
            }
            "docs" => ui::open_url("https://example.com/docs").map_err(failed),
            "status" => ui::set_status_text("state", &t!("Ready")).map_err(failed),
            "panel" => panel::open("hello", "{}").map(|_| ()).map_err(failed),
            other => Err(format!("unknown command {other}")),
        }
    }

    fn panel_open(&'static self, instance: PanelInstance, _id: &str, _place: PanelPlace, _arg: Args) {
        self.open.borrow_mut().insert(instance);
    }

    fn panel_close(&'static self, instance: PanelInstance) {
        self.open.borrow_mut().remove(&instance);
    }

    fn panel_render(&'static self, _instance: PanelInstance) -> View {
        View::column()
            .gap(Space::Small)
            .child(View::heading(t!("Example panel")))
            .child(View::text(t!("The host draws this in the application theme.")).tone(Tone::Muted))
            .child(View::button(t!("Set the status bar")).key("go"))
            .child(View::badge(format!("{} {}", t!("Clicks"), self.clicks.get())))
    }

    fn panel_event(&'static self, _instance: PanelInstance, event: PanelEvent) {
        if event.action == PanelAction::Click && event.key == "go" {
            let _ = ui::set_status_text("state", &t!("Ready"));
            log::info("panel button");
        }
    }

    fn panel_item_menu(&'static self, _instance: PanelInstance, key: &str) -> Vec<MenuItem> {
        vec![MenuItem::new(t!("Set the status bar"), "status").args(Args::json(&json!({ "from": key })))]
    }
}
