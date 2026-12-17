use example_terminal::TerminalExample;
use tabby_plugin::events::TerminalEvent;
use tabby_plugin::sessions::SessionInfo;
use tabby_plugin::strings::ShellState;
use tabby_plugin::terminal::OutputChunk;
use tabby_plugin_test::Harness;

fn logged(h: &Harness<TerminalExample>) -> Vec<String> {
    h.host().logs().into_iter().map(|(_, line)| line).collect()
}

#[test]
fn reads_a_terminal_and_watches_its_output() {
    let h = Harness::<TerminalExample>::new();
    let session = h.host().add_session(SessionInfo::new(0, "bash"));
    h.host().set_screen(session, &["one", "two"]);
    h.run_command_in("read", "", h.context(session)).unwrap();
    assert_eq!(logged(&h), ["lines 0..1 of one | two"]);

    h.run_command_in("watch", "", h.context(session)).unwrap();
    assert!(h.host().is_observed(session));
    h.terminal_event(TerminalEvent::Output {
        session,
        chunks: vec![OutputChunk { time_ms: 1, data: b"hello".to_vec() }],
    });
    assert_eq!(logged(&h)[1], "watching");
    assert_eq!(logged(&h)[2], format!("output {session} 5 bytes"));
    h.run_command_in("watch", "", h.context(session)).unwrap();
    assert!(!h.host().is_observed(session));
}

#[test]
fn runs_a_command_as_a_job() {
    let h = Harness::<TerminalExample>::new();
    let session = h.host().add_session(SessionInfo::new(0, "bash"));
    h.host().set_shell(session, ShellState::Ready);
    h.host().set_setting("command", "ls".into());
    h.run_command_in("run", "", h.context(session)).unwrap();
    let (job, _, command) = h.host().jobs()[0].clone();
    assert_eq!(command, "ls");
    assert_eq!(h.run_command_in("run", "", h.context(session)), Err("A command is already running".into()));
    h.job_output(job, "a.txt\n");
    h.job_finish(job, Some(0));
    assert_eq!(logged(&h), ["job \"a.txt\\n\" exit Some(0)"]);
}
