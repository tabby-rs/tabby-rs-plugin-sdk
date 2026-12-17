use example_data::DataExample;
use tabby_plugin::events::SessionEvent;
use tabby_plugin::log::Level;
use tabby_plugin_test::Harness;

fn logged(h: &Harness<DataExample>) -> Vec<String> {
    h.host().logs().into_iter().map(|(_, line)| line).collect()
}

#[test]
fn sleeps_on_a_timer_and_ticks_on_an_interval() {
    let h = Harness::<DataExample>::new();
    h.run_command("sleep", "").unwrap();
    assert!(logged(&h).is_empty());
    h.advance(50);
    assert_eq!(logged(&h), ["slept 50 ms"]);

    h.run_command("ticks", "").unwrap();
    h.advance(99);
    assert_eq!(logged(&h).len(), 1);
    h.advance(1);
    h.advance(200);
    assert_eq!(logged(&h), ["slept 50 ms", "tick", "tick", "tick"]);
}

#[test]
fn yields_to_the_host() {
    let h = Harness::<DataExample>::new();
    h.run_command("yield", "").unwrap();
    assert_eq!(logged(&h), ["before yielding", "after yielding"]);
}

#[test]
fn writes_every_log_level() {
    let h = Harness::<DataExample>::new();
    h.run_command("logs", "").unwrap();
    let levels: Vec<Level> = h.host().logs().into_iter().map(|(level, _)| level).collect();
    assert_eq!(levels, [Level::Trace, Level::Debug, Level::Info, Level::Warn, Level::Error]);
}

#[test]
fn subscribes_to_focus_events() {
    let h = Harness::<DataExample>::new();
    h.run_command("subscribe", "").unwrap();
    assert!(h.host().subscriptions().contains("session-focused"));
    h.session_event(SessionEvent::Focused(7));
    assert_eq!(logged(&h), ["subscribed", "session 7 focused"]);

    h.run_command("subscribe", "").unwrap();
    assert!(!h.host().subscriptions().contains("session-focused"));
    assert_eq!(logged(&h)[2], "unsubscribed");
}

#[test]
fn shows_the_application_state() {
    let h = Harness::<DataExample>::new();
    h.run_command("info", "").unwrap();
    assert_eq!(logged(&h), ["version 1.0.0, language en-US, linux, x86_64, /home/user, dark true, UTC+0", "focused: true"]);
}
