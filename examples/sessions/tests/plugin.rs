use example_sessions::SessionsExample;
use tabby_plugin::events::SessionEvent;
use tabby_plugin::sessions::SessionInfo;
use tabby_plugin_test::Harness;

fn logged(h: &Harness<SessionsExample>) -> Vec<String> {
    h.host().logs().into_iter().map(|(_, line)| line).collect()
}

#[test]
fn lists_sessions_and_follows_their_events() {
    let h = Harness::<SessionsExample>::new();
    let id = h.host().add_session(SessionInfo::new(0, "bash"));
    h.run_command("list", "").unwrap();
    assert_eq!(logged(&h), [format!("session {id} \"bash\" local None")]);

    let mut info = h.host().session(id).unwrap();
    info.title = "build".into();
    h.session_event(SessionEvent::Changed(info.clone()));
    h.session_event(SessionEvent::Opened(info));
    h.session_event(SessionEvent::Closed(id));
    assert_eq!(
        logged(&h)[1..],
        [format!("changed {id} \"build\""), format!("opened {id} build"), format!("closed {id}")]
    );
}

#[test]
fn opens_a_background_session_and_renames_the_focused_one() {
    let h = Harness::<SessionsExample>::new();
    let focused = h.host().add_session(SessionInfo::new(0, "bash"));
    h.run_command_in("rename", "", h.context(focused)).unwrap();
    assert_eq!(h.host().session(focused).unwrap().title, "Renamed by the example");
    assert_eq!(h.run_command("rename", ""), Err("No terminal is focused".into()));

    h.run_command("background", "").unwrap();
    let opened = h.host().opened_sessions();
    assert_eq!(opened.len(), 1);
    assert_eq!(opened[0].1.place.as_ref().unwrap().kind, tabby_plugin::strings::PlaceKind::Background);
    assert!(logged(&h).iter().any(|line| line.starts_with("background session ")));
}
