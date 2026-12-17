//! A panel: a sidebar listing the open sessions, redrawn when they change; activating one
//! focuses it, the filter box narrows the list.

use std::cell::RefCell;
use std::collections::BTreeSet;

use tabby_plugin::prelude::*;

#[derive(Default)]
pub struct HelloPanel {
    /// The open instances of the panel.
    open: RefCell<BTreeSet<PanelInstance>>,
    filter: RefCell<String>,
}

impl HelloPanel {
    fn redraw(&self) {
        for instance in self.open.borrow().iter() {
            let _ = panel::invalidate(*instance);
        }
    }
}

#[tabby_plugin::plugin]
impl Plugin for HelloPanel {
    fn panel_open(&'static self, instance: PanelInstance, _id: &str, _place: PanelPlace, _arg: Args) {
        self.open.borrow_mut().insert(instance);
    }

    fn panel_close(&'static self, instance: PanelInstance) {
        self.open.borrow_mut().remove(&instance);
    }

    fn panel_render(&'static self, _instance: PanelInstance) -> View {
        let filter = self.filter.borrow().to_lowercase();
        let sessions: Vec<SessionInfo> = sessions::list().into_iter().filter(|s| s.title.to_lowercase().contains(&filter)).collect();
        let mut list = View::list().key("sessions");
        for s in &sessions {
            let mut item = View::item(&s.title).key(s.id.to_string());
            if let Some(cwd) = &s.cwd {
                item = item.description(cwd);
            }
            list = list.child(item);
        }
        View::column()
            .gap(Space::Small)
            .child(View::input(None).key("filter").placeholder(t!("Filter")))
            .child(if sessions.is_empty() { View::text(t!("No sessions")).tone(Tone::Muted) } else { list })
    }

    fn panel_event(&'static self, _instance: PanelInstance, event: PanelEvent) {
        match (&event.action, event.key.as_str()) {
            (PanelAction::Change, "filter") => {
                *self.filter.borrow_mut() = event.value_str().unwrap_or_default().to_string();
                self.redraw();
            }
            (PanelAction::Activate, key) => {
                if let Ok(id) = key.parse() {
                    let _ = sessions::focus(id);
                }
            }
            _ => {}
        }
    }

    fn on_session_opened(&'static self, _session: SessionInfo) {
        self.redraw();
    }

    fn on_session_closed(&'static self, _session: SessionId) {
        self.redraw();
    }

    fn on_session_changed(&'static self, _session: SessionInfo) {
        self.redraw();
    }
}
