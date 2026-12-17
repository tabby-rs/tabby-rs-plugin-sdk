use hello_session::HelloSession;
use serde_json::json;
use tabby_plugin::events::ConfigEvent;
use tabby_plugin::session_types::OpenRequest;
use tabby_plugin::strings::OpenReason;
use tabby_plugin::tui::strip_ansi;
use tabby_plugin_test::Harness;

fn screen(h: &Harness<HelloSession>, session: u64) -> String {
    strip_ansi(&h.host().session_output(session).text())
}

#[test]
fn a_session_answers_commands() {
    let h = Harness::<HelloSession>::new();
    let (session, opened) = h.session_open("shell", json!({ "prompt": "$ " }));
    opened.unwrap();
    assert_eq!(h.host().session_output(session).title.as_deref(), Some("Hello shell"));
    assert!(screen(&h, session).ends_with("Type help for the commands.\r\n\r$ "));

    h.host().set_language("zh-CN");
    h.config_event(ConfigEvent::LanguageChanged("zh-CN".into()));
    assert_eq!(h.host().session_output(session).title.as_deref(), Some("问候 Shell"));
    h.host().set_language("en-US");
    h.config_event(ConfigEvent::LanguageChanged("en-US".into()));

    h.session_input(session, "echo hi\r");
    assert!(screen(&h, session).ends_with("\r$ echo hi\r\nhi\r\n\r$ "), "{:?}", screen(&h, session));

    h.session_input(session, "wait 500\r");
    h.advance(499);
    assert!(!screen(&h, session).contains("waited"));
    h.advance(1);
    assert!(screen(&h, session).ends_with("waited 500 ms\r\n\r$ "));

    h.session_input(session, b"exit\r");
    assert_eq!(h.host().session_output(session).ended, Some(Some("Bye".into())));
}

#[test]
fn bad_options_fail_the_open() {
    let h = Harness::<HelloSession>::new();
    let (_, opened) = h.session_open("shell", json!({ "prompt": 5 }));
    assert!(opened.unwrap_err().starts_with("invalid options"));
}

#[test]
fn a_restored_session_opens_with_the_saved_prompt() {
    let h = Harness::<HelloSession>::new();
    let (session, opened) = h.session_open("shell", json!({ "prompt": "% " }));
    opened.unwrap();
    let saved = h.host().session_output(session).restore.expect("restore options");
    let restored = OpenRequest {
        session: session + 1,
        key: "restored".into(),
        type_id: "shell".into(),
        options: serde_json::from_str(&saved).unwrap(),
        columns: 80,
        rows: 24,
        reason: OpenReason::Restored,
    };
    h.session_open_request(restored).unwrap();
    assert!(screen(&h, session + 1).ends_with("Restored after a restart.\r\n\r% "), "{:?}", screen(&h, session + 1));
}
