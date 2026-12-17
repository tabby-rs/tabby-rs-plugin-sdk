use hello_panel::HelloPanel;
use serde_json::json;
use tabby_plugin::prelude::*;
use tabby_plugin_test::Harness;

#[test]
fn lists_filters_and_focuses_sessions() {
    let h = Harness::<HelloPanel>::new();
    let panel = h.panel_open("sessions", "sidebar", "");
    assert_eq!(h.panel_render(panel).texts(), ["No sessions"]);

    let mut info = SessionInfo::new(0, "web-1");
    info.cwd = Some("/srv".into());
    let web = h.host().add_session(info.clone());
    h.host().add_session(SessionInfo::new(0, "db-1"));
    h.session_event(SessionEvent::Opened(info));
    assert_eq!(h.host().panels_invalidated(), [panel]);
    let view = h.panel_render(panel);
    assert_eq!(view.texts(), ["web-1", "db-1"]);
    assert_eq!(view.find(&web.to_string()).unwrap().get("description"), Some(&json!("/srv")));

    h.panel_event(panel, PanelEvent { action: PanelAction::Change, key: "filter".into(), value: json!("WEB") });
    assert_eq!(h.panel_render(panel).texts(), ["web-1"]);

    h.panel_event(panel, PanelEvent { action: PanelAction::Activate, key: web.to_string(), value: json!(null) });
    assert!(h.host().calls().contains(&"sessions.focus".to_string()));

    h.advance(100);
    h.panel_close(panel);
    h.session_event(SessionEvent::Closed(web));
    h.advance(100);
    assert_eq!(h.host().panels_invalidated().len(), 2, "closed panels are not redrawn");
}
