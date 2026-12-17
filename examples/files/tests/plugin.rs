use example_files::FilesExample;
use tabby_plugin::app::Platform;
use tabby_plugin::files::Location;
use tabby_plugin::sessions::SessionInfo;
use tabby_plugin::strings::Os;
use tabby_plugin_test::Harness;

fn home() -> String {
    std::env::temp_dir().to_string_lossy().into_owned()
}

/// The paths the example uses: under the home folder, `home()` here.
fn local(name: &str) -> String {
    format!("{}/{name}", home())
}

/// The example takes local paths from the application's platform, so the host runs on this
/// test's system, with the home folder in the temporary folder.
fn harness() -> Harness<FilesExample> {
    let h = Harness::<FilesExample>::new();
    let os = if cfg!(windows) {
        Os::Windows
    } else if cfg!(target_os = "macos") {
        Os::Macos
    } else {
        Os::Linux
    };
    h.host().set_platform(Platform { os, arch: std::env::consts::ARCH.into(), home: home() });
    h
}

fn logged(h: &Harness<FilesExample>) -> Vec<String> {
    h.host().logs().into_iter().map(|(_, line)| line).collect()
}

#[test]
fn lists_a_folder_and_reads_a_file() {
    let h = harness();
    h.host().add_file(Location::Local, &local("data/a.txt"), "a");
    h.host().add_file(Location::Local, &local("data/b.txt"), "b");
    h.host().add_file(Location::Local, &local("motd"), "hello\n");
    h.run_command("list", "").unwrap();
    assert_eq!(logged(&h), ["2: a.txt, b.txt"]);

    h.run_command("read", "").unwrap();
    assert_eq!(logged(&h)[1], "read \"hello\\n\"");
}

#[test]
fn writes_a_file_and_reports_its_size() {
    let h = harness();
    h.run_command("write", "").unwrap();
    assert_eq!(h.host().file(Location::Local, &local("example.txt")), Some(b"example\n".to_vec()));
    assert_eq!(logged(&h), ["wrote 8 bytes"]);
}

#[test]
fn transfers_a_file_to_an_sftp_session() {
    let h = harness();
    let session = h.host().add_session(SessionInfo::new(0, "ssh"));
    h.host().add_file(Location::Local, &local("example.txt"), "example\n");
    h.run_command_in("transfer", "", h.context(session)).unwrap();
    assert_eq!(h.host().file(Location::Sftp(session), "/remote/example.txt"), Some(b"example\n".to_vec()));
    assert_eq!(logged(&h), ["transferred 8 bytes"]);
}
