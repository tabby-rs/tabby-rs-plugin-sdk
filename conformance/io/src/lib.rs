//! Conformance of profiles (`plugin-api.md` 6.1, 6.2), local processes (7.1), SSH exec and
//! forwards (7.2, 7.3), serial ports (7.4), streams (7.5) and files (8). The host's test answers
//! from fakes: programs `cat` (echoes, `greet` says `hi` first, input `quit` ends it), `count`
//! (1 MiB of output), `stall` (takes nothing until the test lets it), `exit3`; SSH session 1 runs
//! `uname` (`Linux`), 2 is closing; serial port `/dev/ttyS0` echoes; SFTP of session 1 in memory, of
//! 2 closed. Cases (command `case`):
//!
//! - `process`: spawn with its arguments, output and end, checks, limit of 16 streams
//! - `stall`: writes until `full` (`seen full`), then once more when writable (`seen writable`)
//! - `ssh`: exec, its checks, a connection closing; forwards
//! - `serial`: ports, open, checks, a port failing to open
//! - `files <folder>`: local files under `<folder>`
//! - `sftp <folder>`: SFTP files and transfers to and from `<folder>`
//! - `cancel`: a transfer dropped before it ends (the test sees it cancelled)
//! - `profiles`: list, get, apply, provider-changed
//!
//! Its session type `piped` joins a `cat greet` process to the session. Events are written as
//! `seen profiles-changed`, `seen forwards-changed <session>`; `profile-provider` lists one
//! profile.

use tabby_conformance::{Check, case_name, ensure, expect_code, report, seen, unit};
use tabby_plugin::files::{self, Location};
use tabby_plugin::prelude::*;
use tabby_plugin::process::{self, ProcessSpec};
use tabby_plugin::profiles::{self, Profile, ProfileChange, ProfileEntry};
use tabby_plugin::serial::{self, SerialOptions};
use tabby_plugin::session_types::OpenRequest;
use tabby_plugin::ssh::{self, Forward};
use tabby_plugin::streams::{ByteStream, StreamEnd};

#[derive(Default)]
pub struct Io;

fn text(data: &[u8]) -> String {
    String::from_utf8_lossy(data).into_owned()
}

async fn process_case() -> Check {
    // Absolute on the host's platform: "/" is not on Windows, "C:\" is not elsewhere.
    let cwd = if app::platform().os == Os::Windows { "C:\\" } else { "/" };
    let spec = ProcessSpec::new("cat").arg("-u").env("FOO", "1").cwd(cwd).pty(80, 24);
    let cat = process::spawn(&spec).map_err(|e| format!("spawn cat: {e}"))?;
    cat.resize(100, 30).map_err(|e| format!("resize: {e}"))?;
    cat.write("hello").await.map_err(|e| format!("write: {e}"))?;
    cat.close_input();
    let output = cat.output().await;
    ensure!(text(&output.stdout) == "hello" && output.end == StreamEnd::Exited(Some(0)), "cat: {output:?}");

    let count = process::spawn(&ProcessSpec::new("count")).map_err(|e| format!("spawn count: {e}"))?.output().await;
    ensure!(count.stdout.len() == 1 << 20 && count.stdout.iter().all(|&b| b == b'.'), "count: {} bytes", count.stdout.len());
    ensure!(count.end == StreamEnd::Exited(Some(0)), "count: {:?}", count.end);

    let mut exited = process::spawn(&ProcessSpec::new("exit3")).map_err(|e| format!("spawn exit3: {e}"))?;
    ensure!(exited.next().await.is_none(), "exit3 wrote");
    ensure!(exited.end() == Some(&StreamEnd::Exited(Some(3))), "exit3: {:?}", exited.end());
    expect_code("write after the end", exited.try_write("x"), ErrorCode::Closed)?;

    expect_code("unlisted", unit(process::spawn(&ProcessSpec::new("sh"))), ErrorCode::Denied)?;
    expect_code("PATH", unit(process::spawn(&ProcessSpec::new("cat").env("PATH", "/x"))), ErrorCode::Denied)?;
    expect_code("relative cwd", unit(process::spawn(&ProcessSpec::new("cat").cwd("tmp"))), ErrorCode::Invalid)?;

    let mut open: Vec<ByteStream> = Vec::new();
    let limited = loop {
        match process::spawn(&ProcessSpec::new("cat")) {
            Ok(stream) => open.push(stream),
            Err(e) => break e,
        }
        ensure!(open.len() <= 16, "more than 16 streams");
    };
    ensure!(open.len() == 16 && limited.code == ErrorCode::Limit, "limit after {}: {limited}", open.len());
    open.pop().unwrap().close();
    let again = process::spawn(&ProcessSpec::new("cat")).map_err(|e| format!("spawn after a close: {e}"))?;
    drop(again);
    drop(open);
    Ok(())
}

/// Writes until the stream is full, then waits for room.
fn stall() {
    let stream = match process::spawn(&ProcessSpec::new("stall")) {
        Ok(stream) => stream,
        Err(e) => return report("stall", Err(format!("spawn: {e}"))),
    };
    let chunk = vec![b'.'; 64 << 10];
    let mut written = 0;
    loop {
        match stream.try_write(&chunk) {
            Ok(()) => written += chunk.len(),
            Err(e) if e.code == ErrorCode::Full => break,
            Err(e) => return report("stall", Err(format!("write: {e}"))),
        }
        if written > 64 << 20 {
            return report("stall", Err("never full".into()));
        }
    }
    seen("full");
    spawn(async move {
        match stream.write("after").await {
            Ok(()) => seen("writable"),
            Err(e) => seen(format!("write failed: {e}")),
        }
        report("stall", Ok(()));
    });
}

async fn ssh_case() -> Check {
    let output = ssh::exec(1, &ProcessSpec::new("uname").arg("-s")).map_err(|e| format!("exec: {e}"))?.output().await;
    ensure!(text(&output.stdout) == "Linux\n" && output.end == StreamEnd::Exited(Some(0)), "exec: {output:?}");
    let closing = ssh::exec(2, &ProcessSpec::new("uname")).map_err(|e| format!("exec 2: {e}"))?.output().await;
    ensure!(matches!(&closing.end, StreamEnd::Failed(e) if e.code == ErrorCode::Failed), "exec 2: {:?}", closing.end);
    expect_code("exec 9", unit(ssh::exec(9, &ProcessSpec::new("uname"))), ErrorCode::NotFound)?;
    expect_code("exec env", unit(ssh::exec(1, &ProcessSpec::new("uname").env("A", "b"))), ErrorCode::Invalid)?;
    expect_code("exec cwd", unit(ssh::exec(1, &ProcessSpec::new("uname").cwd("/"))), ErrorCode::Invalid)?;
    expect_code("exec unlisted", unit(ssh::exec(1, &ProcessSpec::new("cat"))), ErrorCode::Denied)?;

    ensure!(ssh::forwards(1) == Ok(Vec::new()), "forwards: {:?}", ssh::forwards(1));
    let added = ssh::forward_add(1, &Forward::local(0, "db", 5432)).await.map_err(|e| format!("forward-add: {e}"))?;
    ensure!(added.bind_port == 4321 && added.target_host == "db", "forward-add: {added:?}");
    let listed = ssh::forwards(1).map_err(|e| format!("forwards: {e}"))?;
    ensure!(listed == [added.clone()], "forwards: {listed:?}");
    ssh::forward_remove(1, &added).map_err(|e| format!("forward-remove: {e}"))?;
    expect_code("forward-remove again", ssh::forward_remove(1, &added), ErrorCode::NotFound)?;
    expect_code("forwards 9", ssh::forwards(9), ErrorCode::NotFound)
}

async fn serial_case() -> Check {
    let ports = serial::list_ports().map_err(|e| format!("list-ports: {e}"))?;
    ensure!(ports.len() == 1 && ports[0].name == "/dev/ttyS0", "list-ports: {ports:?}");
    ensure!(ports[0].usb_vid == Some(0x0403) && ports[0].usb_pid == Some(0x6001), "usb ids: {ports:?}");
    let mut port = serial::open("/dev/ttyS0", &SerialOptions::new(115200)).map_err(|e| format!("open: {e}"))?;
    port.write("AT\r").await.map_err(|e| format!("write: {e}"))?;
    let echo = port.next().await.map(|chunk| text(&chunk.data));
    ensure!(echo.as_deref() == Some("AT\r"), "echo: {echo:?}");
    port.close();
    let bad = SerialOptions { data_bits: 9, ..SerialOptions::new(9600) };
    expect_code("data bits 9", unit(serial::open("/dev/ttyS0", &bad)), ErrorCode::Invalid)?;
    let missing = serial::open("/dev/none", &SerialOptions::new(9600)).map_err(|e| format!("open none: {e}"))?.output().await;
    ensure!(matches!(&missing.end, StreamEnd::Failed(_)), "open none: {:?}", missing.end);
    Ok(())
}

async fn files_case(dir: &str) -> Check {
    let at = Location::Local;
    let a = format!("{dir}/a.txt");
    files::write(at, &a, b"abc", false).await.map_err(|e| format!("write: {e}"))?;
    files::write(at, &a, b"def", true).await.map_err(|e| format!("append: {e}"))?;
    let data = files::read(at, &a, 1, 4).await.map_err(|e| format!("read: {e}"))?;
    ensure!(data == b"bcde", "read: {:?}", text(&data));
    let past = files::read(at, &a, 100, 4).await.map_err(|e| format!("read past the end: {e}"))?;
    ensure!(past.is_empty(), "read past the end: {past:?}");
    let stat = files::stat(at, &a).await.map_err(|e| format!("stat: {e}"))?;
    ensure!(stat.kind == FileKind::File && stat.size == 6 && stat.modified_ms.is_some(), "stat: {stat:?}");
    files::mkdir(at, &format!("{dir}/sub")).await.map_err(|e| format!("mkdir: {e}"))?;
    files::write(at, &format!("{dir}/sub/x"), b"x", false).await.map_err(|e| format!("write sub/x: {e}"))?;
    let names: Vec<String> = files::list(at, dir).await.map_err(|e| format!("list: {e}"))?.into_iter().map(|e| e.name).collect();
    ensure!(names == ["a.txt", "sub"], "list: {names:?}");
    files::rename(at, &a, &format!("{dir}/b.txt")).await.map_err(|e| format!("rename: {e}"))?;
    expect_code("read the old name", files::read(at, &a, 0, 1).await, ErrorCode::NotFound)?;
    expect_code("relative", files::stat(at, "b.txt").await, ErrorCode::Invalid)?;
    files::transfer(at, &format!("{dir}/b.txt"), at, &format!("{dir}/c.txt")).map_err(|e| format!("transfer: {e}"))?.await.map_err(|e| format!("transfer: {e}"))?;
    let copied = files::read(at, &format!("{dir}/c.txt"), 0, 100).await.map_err(|e| format!("read the copy: {e}"))?;
    ensure!(copied == b"abcdef", "copy: {:?}", text(&copied));
    expect_code("remove a folder", files::remove(at, &format!("{dir}/sub"), false).await, ErrorCode::Failed)?;
    files::remove(at, &format!("{dir}/sub"), true).await.map_err(|e| format!("remove: {e}"))?;
    expect_code("stat removed", files::stat(at, &format!("{dir}/sub")).await, ErrorCode::NotFound)
}

async fn sftp_case(dir: &str) -> Check {
    let at = Location::Sftp(1);
    files::write(at, "/r.txt", b"remote", false).await.map_err(|e| format!("write: {e}"))?;
    let data = files::read(at, "/r.txt", 2, 10).await.map_err(|e| format!("read: {e}"))?;
    ensure!(data == b"mote", "read: {:?}", text(&data));
    let names: Vec<String> = files::list(at, "/").await.map_err(|e| format!("list: {e}"))?.into_iter().map(|e| e.name).collect();
    ensure!(names == ["r.txt"], "list: {names:?}");
    let local = format!("{dir}/up.txt");
    files::write(Location::Local, &local, b"0123456789", false).await.map_err(|e| format!("write local: {e}"))?;
    let mut upload = files::transfer(Location::Local, &local, at, "/up.txt").map_err(|e| format!("upload: {e}"))?;
    let mut reports = Vec::new();
    while let Some(progress) = upload.progress().await {
        reports.push((progress.done, progress.total));
    }
    upload.await.map_err(|e| format!("upload: {e}"))?;
    ensure!(reports == [(5, Some(10)), (10, Some(10))], "upload progress: {reports:?}");
    let uploaded = files::read(at, "/up.txt", 0, 100).await.map_err(|e| format!("read the upload: {e}"))?;
    ensure!(uploaded == b"0123456789", "upload: {:?}", text(&uploaded));
    let down = format!("{dir}/down.txt");
    files::transfer(at, "/r.txt", Location::Local, &down).map_err(|e| format!("download: {e}"))?.await.map_err(|e| format!("download: {e}"))?;
    let downloaded = files::read(Location::Local, &down, 0, 100).await.map_err(|e| format!("read the download: {e}"))?;
    ensure!(downloaded == b"remote", "download: {:?}", text(&downloaded));
    expect_code("sftp to sftp", unit(files::transfer(at, "/r.txt", at, "/s.txt")), ErrorCode::Invalid)?;
    expect_code("closed", files::stat(Location::Sftp(2), "/r.txt").await, ErrorCode::Closed)
}

/// A transfer the test holds, dropped at its first progress report.
async fn cancel_case(dir: &str) -> Check {
    let local = format!("{dir}/hold.txt");
    files::write(Location::Local, &local, b"x", false).await.map_err(|e| format!("write local: {e}"))?;
    let mut transfer = files::transfer(Location::Local, &local, Location::Sftp(1), "/hold").map_err(|e| format!("transfer: {e}"))?;
    let first = transfer.progress().await;
    ensure!(first.is_some(), "no progress");
    drop(transfer);
    Ok(())
}

fn profiles_case() -> Check {
    let list = profiles::list().map_err(|e| format!("list: {e}"))?;
    ensure!(list.profiles.len() == 1 && list.groups.len() == 1, "list: {list:?}");
    let p1 = &list.profiles[0];
    ensure!(p1.id.as_deref() == Some("p1") && p1.kind == "ssh" && p1.extra.get("weight").is_some(), "list: {p1:?}");
    match profiles::get("g1") {
        Ok(ProfileEntry::Group(group)) if group.name == "Team" => {}
        other => return Err(format!("get g1: {other:?}")),
    }
    expect_code("get none", profiles::get("none"), ErrorCode::NotFound)?;
    expect_code("apply a non-object", profiles::apply(&[ProfileChange::Upsert("[1]".into())]), ErrorCode::Invalid)?;
    expect_code("apply an id of a number", profiles::apply(&[ProfileChange::Upsert(r#"{"id": 3}"#.into())]), ErrorCode::Invalid)?;
    let new = Profile::new("Web", "ssh").option("host", "web").option("password", "pw");
    let ids = profiles::apply(&[ProfileChange::upsert(&new), ProfileChange::patch(&serde_json::json!({ "id": "p1", "name": "Renamed" })), ProfileChange::remove("g1")])
        .map_err(|e| format!("apply: {e}"))?;
    ensure!(ids == ["new-1", "p1", "g1"], "apply: {ids:?}");
    profiles::provider_changed().map_err(|e| format!("provider-changed: {e}"))
}

async fn run_case(case: String) {
    let (name, arg) = case.split_once(' ').unwrap_or((case.as_str(), ""));
    let outcome = match name {
        "process" => process_case().await,
        "ssh" => ssh_case().await,
        "serial" => serial_case().await,
        "files" => files_case(arg).await,
        "sftp" => sftp_case(arg).await,
        "cancel" => cancel_case(arg).await,
        "profiles" => profiles_case(),
        _ => Err("unknown case".into()),
    };
    report(&case, outcome);
}

#[tabby_plugin::plugin]
impl Plugin for Io {
    fn run_command(&'static self, _id: &str, args: Args, _context: CommandContext) -> Result<(), String> {
        let case = case_name(&args)?;
        match case.as_str() {
            "ping" => report(&case, Ok(())),
            "stall" => stall(),
            _ => spawn(run_case(case)),
        }
        Ok(())
    }

    fn on_profiles_changed(&'static self) {
        seen("profiles-changed");
    }

    fn on_forwards_changed(&'static self, session: SessionId) {
        seen(format!("forwards-changed {session}"));
    }

    fn provide_profiles(&'static self) -> Vec<Profile> {
        vec![Profile::new("Container", "local").option("command", "sh")]
    }

    /// Joins `cat greet` to the session; its `hi` comes first.
    fn session_open(&'static self, request: OpenRequest) -> Result<(), String> {
        let stream = process::spawn(&ProcessSpec::new("cat").arg("greet")).map_err(|e| e.to_string())?;
        stream.pipe(request.session).map_err(|e| e.to_string())?;
        seen(format!("piped {}", request.session));
        Ok(())
    }
}
