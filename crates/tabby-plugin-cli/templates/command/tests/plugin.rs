use hello_command::HelloCommand;
use tabby_plugin::sessions::SessionInfo;
use tabby_plugin_test::Harness;

#[test]
fn greets_the_focused_session() {
    let h = Harness::<HelloCommand>::new();
    let session = h.host().add_session(SessionInfo::new(0, "build server"));
    h.host().set_setting("greeting", "Hi".into());
    h.run_command_in("greet", "", h.context(session)).unwrap();
    assert_eq!(h.host().notifications()[0].title, "Hi, build server!");
}

#[test]
fn pastes_the_clipboard_in_capitals() {
    let h = Harness::<HelloCommand>::new();
    let session = h.host().add_session(SessionInfo::new(0, "bash"));
    h.host().set_clipboard("ls -la");
    h.run_command_in("paste-upper", "", h.context(session)).unwrap();
    assert_eq!(h.host().typed(session), "LS -LA");
    assert_eq!(h.run_command("paste-upper", ""), Err("No terminal is focused".into()));
}
