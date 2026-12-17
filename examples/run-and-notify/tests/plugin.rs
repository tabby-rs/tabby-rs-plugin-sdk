use run_and_notify::RunAndNotify;
use tabby_plugin::sessions::SessionInfo;
use tabby_plugin::strings::ShellState;
use tabby_plugin_test::Harness;

#[test]
fn notifies_when_the_command_ends() {
    let h = Harness::<RunAndNotify>::new();
    let session = h.host().add_session(SessionInfo::new(0, "bash"));
    h.host().set_shell(session, ShellState::Ready);
    h.run_command_in("run", "", h.context(session)).unwrap();
    let (job, _, command) = h.host().jobs()[0].clone();
    assert_eq!(command, "make");
    assert_eq!(h.host().status_text("job").as_deref(), Some("make: 0 s"));

    h.job_output(job, "cc a.c\ncc b.c\n");
    h.advance(2000);
    assert_eq!(h.host().status_text("job").as_deref(), Some("make: 2 s"));
    assert_eq!(h.run_command_in("run", "", h.context(session)), Err("A command is already running".into()));

    h.job_output(job, "ld\n");
    h.job_finish(job, Some(2));
    assert_eq!(h.host().status_text("job").as_deref(), Some(""));
    let note = &h.host().notifications()[0];
    assert_eq!((note.title.as_str(), note.body.as_str()), ("make failed (2)", "3 lines in 2 s"));
    h.advance(5000);
    assert_eq!(h.timers(), 0, "the clock stopped");
}

#[test]
fn explains_a_terminal_without_shell_integration() {
    let h = Harness::<RunAndNotify>::new();
    // A new session's shell is `unknown`.
    let session = h.host().add_session(SessionInfo::new(0, "bash"));
    assert_eq!(h.run_command_in("run", "", h.context(session)), Err("The terminal has no shell integration".into()));
}
