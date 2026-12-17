use example_ui::UiExample;
use serde_json::Value;
use tabby_plugin::panel::PanelEvent;
use tabby_plugin::strings::PanelAction;
use tabby_plugin_test::Harness;

#[test]
fn notifies_with_a_command_and_runs_it() {
    let h = Harness::<UiExample>::new();
    h.run_command("notify", "").unwrap();
    let note = &h.host().notifications()[0];
    assert_eq!((note.title.as_str(), note.body.as_str()), ("Example", "Click to run a command"));
    let click = note.on_click.clone().unwrap();
    assert_eq!((click.command.as_str(), click.args.0.as_str()), ("clicked", ""));
    h.run_command("clicked", "").unwrap();
    assert!(h.host().logs().iter().any(|(_, line)| line == "clicked 1"));
}

#[test]
fn copies_the_clipboard_in_capitals() {
    let h = Harness::<UiExample>::new();
    h.host().set_clipboard("ls -la");
    h.run_command("copy", "").unwrap();
    assert_eq!(h.host().clipboard(), "LS -LA");
}

#[test]
fn status_links_and_the_panel() {
    let h = Harness::<UiExample>::new();
    h.run_command("status", "").unwrap();
    assert_eq!(h.host().status_text("state").as_deref(), Some("Ready"));
    h.run_command("docs", "").unwrap();
    assert_eq!(h.host().opened_urls(), ["https://example.com/docs"]);

    let instance = h.panel_open("hello", "sidebar", "{}");
    let view = h.panel_render(instance);
    assert_eq!(view.texts()[0], "Example panel");
    let button = Value::Null;
    h.panel_event(instance, PanelEvent { action: PanelAction::Click, key: "go".into(), value: button });
    assert!(h.host().logs().iter().any(|(_, line)| line == "panel button"));
    let menu = h.panel_item_menu(instance, "row-1");
    assert_eq!(menu[0]["label"], "Set the status bar");
    h.panel_close(instance);
}
