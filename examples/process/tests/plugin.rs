use example_process::ProcessExample;
use tabby_plugin::serial::PortInfo;
use tabby_plugin::sessions::SessionInfo;
use tabby_plugin::streams::StreamEnd;
use tabby_plugin_test::Harness;

fn logged(h: &Harness<ProcessExample>) -> Vec<String> {
    h.host().logs().into_iter().map(|(_, line)| line).collect()
}

fn stream(h: &Harness<ProcessExample>, kind: &str) -> (u32, tabby_plugin_test::StreamRecord) {
    let mut found = h.host().streams().into_iter().filter(|(_, record)| record.kind == kind);
    let (id, record) = found.next().expect("a stream of that kind");
    assert!(found.next().is_none(), "one stream of that kind");
    (id, record)
}

#[test]
fn runs_a_local_program_and_reads_its_output() {
    let h = Harness::<ProcessExample>::new();
    h.run_command("run", "").unwrap();
    let (stream_id, record) = stream(&h, "process");
    assert_eq!(record.target, "cat");
    assert_eq!(record.written, b"hello\n");
    assert!(record.input_closed);
    assert_eq!(record.size, Some((80, 24)));
    h.stream_data(stream_id, "hello\n");
    h.stream_end(stream_id, StreamEnd::Exited(Some(0)));
    assert_eq!(logged(&h), ["cat said \"hello\", exit 0"]);
}

#[test]
fn runs_a_command_on_an_ssh_session() {
    let h = Harness::<ProcessExample>::new();
    let session = h.host().add_session(SessionInfo { kind: tabby_plugin::strings::SessionKind::Ssh, ..SessionInfo::new(0, "ssh") });
    h.run_command_in("ssh", "", h.context(session)).unwrap();
    let (stream_id, record) = stream(&h, "ssh");
    assert_eq!(record.target, format!("{session}:uname"));
    h.stream_data(stream_id, "Linux\n");
    h.stream_end(stream_id, StreamEnd::Exited(Some(0)));
    assert_eq!(logged(&h), [format!("{session}: \"Linux\", exit 0")]);
}

#[test]
fn adds_a_forward_and_removes_it_again() {
    let h = Harness::<ProcessExample>::new();
    let session = h.host().add_session(SessionInfo { kind: tabby_plugin::strings::SessionKind::Ssh, ..SessionInfo::new(0, "ssh") });
    h.run_command_in("forward", "", h.context(session)).unwrap();
    assert!(h.host().forwards(session).is_empty());
    assert_eq!(logged(&h), ["added 127.0.0.1:40000 -> example.com:80; 1 forward(s)"]);
}

#[test]
fn lists_serial_ports_and_opens_one() {
    let h = Harness::<ProcessExample>::new();
    h.host().add_serial_port(PortInfo { name: "ttyUSB0".into(), description: Some("USB serial".into()), usb_vid: None, usb_pid: None });
    h.run_command("ports", "").unwrap();
    assert_eq!(logged(&h), ["1 port(s): ttyUSB0"]);

    h.run_command("serial", "").unwrap();
    let (stream_id, record) = stream(&h, "serial");
    assert_eq!(record.target, "ttyUSB0");
    assert_eq!(record.written, b"AT\r");
    h.stream_data(stream_id, "OK\r\n");
    h.stream_end(stream_id, StreamEnd::Closed);
    assert_eq!(logged(&h)[1], "ttyUSB0: \"OK\", closed");
}
