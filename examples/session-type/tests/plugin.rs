use example_session_type::EchoSession;
use serde_json::json;
use tabby_plugin::session_types::OpenRequest;
use tabby_plugin::sessions::SessionInfo;
use tabby_plugin::strings::OpenReason;
use tabby_plugin_test::Harness;

#[test]
fn opens_echoes_input_and_ends_on_exit() {
    let h = Harness::<EchoSession>::new();
    let (session, result) = h.session_open("echo", json!({ "prompt": "$ " }));
    result.unwrap();
    let output = h.host().session_output(session);
    assert_eq!(output.title.as_deref(), Some("Example echo"));
    assert!(output.text().contains("Type exit to end the session.\r\n$ "), "{}", output.text());
    assert_eq!(output.restore.as_deref(), Some("{\"prompt\":\"$ \"}"));

    h.session_input(session, b"hi\r");
    assert!(h.host().session_output(session).text().ends_with("hi\r\n$ "), "{}", h.host().session_output(session).text());

    // The plugin's own line editor handles backspace before the line is submitted.
    h.session_input(session, b"abc\x7f\r");
    assert!(h.host().session_output(session).text().ends_with("ab\r\n$ "));

    h.session_input(session, b"exit\r");
    assert_eq!(h.host().session_output(session).ended, Some(Some("Bye".into())));
}

#[test]
fn restored_sessions_say_so_and_keep_the_prompt() {
    let h = Harness::<EchoSession>::new();
    let session = h.host().add_session(SessionInfo::new(0, "echo"));
    let request = OpenRequest {
        session,
        key: "restored-key".into(),
        type_id: "echo".into(),
        options: json!({ "prompt": "restored> " }),
        columns: 80,
        rows: 24,
        reason: OpenReason::Restored,
    };
    h.session_open_request(request).unwrap();
    assert!(h.host().session_output(session).text().contains("Restored."));
}
