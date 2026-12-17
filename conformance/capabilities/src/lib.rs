//! Conformance of capabilities (`plugin-api.md` 12.2) and of the host functions that later
//! batches implement. Cases (command `case`):
//!
//! - `unavailable` (with `plugin.toml`, every capability): each function whose checks pass
//!   returns `unavailable`
//! - `denied-targets` (with `plugin.toml`): programs and environment variables outside the
//!   manifest's lists are `denied`
//! - `denied` (with `denied.toml`, no capability): one function of each capability is `denied`,
//!   and there is no `/data`
//!
//! Functions without a result (`panel.close`, `net.cancel` …) are not checked. The SDK reaches
//! `http-server.respond`, `body` and `finish` only through requests the host hands out, so they
//! are called through the WIT imports directly.

use tabby_conformance::{Check, case_name, expect_all, report, run, spawn_case, unit};
use tabby_plugin::files::Location;
use tabby_plugin::net::HttpRequest;
use tabby_plugin::Result;
use tabby_plugin::prelude::*;
use tabby_plugin::process::ProcessSpec;
use tabby_plugin::terminal::Direction;

#[derive(Default)]
pub struct Capabilities;

/// The synchronous functions of later batches, with arguments their checks accept.
/// All API 1.0 host functions are now implemented.
fn unavailable_now() -> Check {
    expect_all(ErrorCode::Unavailable, Vec::new())
}

/// The requests of later batches, answered with `unavailable` right away.
async fn unavailable_later() -> Check {
    expect_all(ErrorCode::Unavailable, Vec::new())
}

/// Targets outside the manifest's lists.
fn denied_targets() -> Check {
    expect_all(
        ErrorCode::Denied,
        vec![
            ("process.spawn sh", unit(process::spawn(&ProcessSpec::new("sh")))),
            ("process.spawn with PATH", unit(process::spawn(&ProcessSpec::new("git").env("PATH", "/tmp")))),
            ("ssh.exec sh", unit(ssh::exec(1, &ProcessSpec::new("sh")))),
            ("net.fetch unlisted host", unit(net::Fetch::start(HttpRequest::get("https://other.invalid/")))),
            ("net.connect unlisted host", unit(net::connect("other.invalid", 443, false))),
        ],
    )
}

/// One function of each capability, without any declared.
async fn denied() -> Check {
    let mut results = vec![
        ("notify", ui::notify("title", "body")),
        ("clipboard-write", clipboard::write("text")),
        ("sessions", sessions::focus(1)),
        ("profiles", unit(profiles::list())),
        ("profiles-write", profiles::provider_changed()),
        ("terminal-read", unit(terminal::read(1, None, 10))),
        ("terminal-write", terminal::write(1, "x")),
        ("terminal-transform", terminal::emit(1, Direction::ToSession, "x")),
        ("process", unit(process::spawn(&ProcessSpec::new("git")))),
        ("ssh-exec", unit(ssh::exec(1, &ProcessSpec::new("git")))),
        ("ssh-forward", unit(ssh::forwards(1))),
        ("serial", unit(serial::list_ports())),
        ("http-server", unit(http_server::status("api"))),
        ("background", app::keep_alive(true)),
        ("net.connect", unit(net::connect("example.com", 443, false))),
    ];
    results.push(("clipboard-read", unit(clipboard::read().await)));
    results.push(("files", unit(files::list(Location::Local, "/x").await)));
    results.push(("sftp", unit(files::list(Location::Sftp(1), "/x").await)));
    results.push(("network", unit(net::fetch(HttpRequest::get("https://example.com/")).await)));
    expect_all(ErrorCode::Denied, results)?;
    if std::fs::write("/data/x", "x").is_ok() {
        return Err("storage: wrote /data without the capability".into());
    }
    Ok(())
}

#[tabby_plugin::plugin]
impl Plugin for Capabilities {
    fn run_command(&'static self, _id: &str, args: Args, _context: CommandContext) -> Result<(), String> {
        let case = case_name(&args)?;
        match case.as_str() {
            "unavailable" => spawn_case(&case, async {
                let now = unavailable_now();
                let later = unavailable_later().await;
                match (now, later) {
                    (Ok(()), Ok(())) => Ok(()),
                    (now, later) => Err([now.err(), later.err()].into_iter().flatten().collect::<Vec<_>>().join("; ")),
                }
            }),
            "denied-targets" => run(&case, denied_targets),
            "denied" => spawn_case(&case, denied()),
            "ping" => report(&case, Ok(())),
            other => report(other, Err("unknown case".into())),
        }
        Ok(())
    }

    fn panel_render(&'static self, _instance: PanelInstance) -> View {
        View::column()
    }

    fn transform_input(&'static self, _session: SessionId, data: Vec<u8>) -> Vec<u8> {
        data
    }

    fn on_http_request(&'static self, _request: IncomingRequest) {}
}
