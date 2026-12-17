//! The SDK through the mock host: a probe plugin whose command runs one scenario per test, its
//! results logged in the plugin.

use std::cell::RefCell;

use serde_json::json;
use tabby_plugin::prelude::*;
use tabby_plugin::events::RequestEvent;
use tabby_plugin::files::Location;
use tabby_plugin::net::HttpRequest;
use tabby_plugin::process::ProcessSpec;
use tabby_plugin::sessions::{OpenOptions, OpenState, Place};
use tabby_plugin::strings::ShellState;
use tabby_plugin::streams::StreamEnd;
use tabby_plugin::view::View;

use crate::{Harness, TestHost};
use tabby_plugin_manifest::Manifest;

#[derive(Settings, Default)]
#[settings(manifest = "src/tests/plugin.toml")]
struct Config {
    greeting: String,
    max_lines: u32,
}

#[derive(Default)]
struct Probe {
    log: RefCell<Vec<String>>,
    count: RefCell<i64>,
}

impl Probe {
    fn log(&'static self, line: impl Into<String>) {
        self.log.borrow_mut().push(line.into());
    }

    async fn scenario(&'static self, name: &str, session: Option<SessionId>) -> Result<(), Error> {
        match name {
            "secret" => {
                let token = config::secret("token").await?;
                self.log(format!("token {token:?}"));
                config::set_secret("token", Some("new")).await?;
            }
            "clipboard" => {
                let text = clipboard::read().await?;
                self.log(format!("clipboard {text}"));
            }
            "sleep" => {
                timers::sleep(100).await?;
                self.log("slept");
            }
            "interval" => {
                let mut every = timers::interval(10)?;
                for n in 0..3 {
                    every.tick().await;
                    self.log(format!("tick {n}"));
                }
            }
            "yield" => {
                self.log("before");
                yield_now().await;
                self.log("after");
            }
            "fetch" => {
                let response = net::fetch(HttpRequest::get("https://example.com/a").header("accept", "text/plain")).await?;
                self.log(format!("status {}", response.status));
                let mut body = response.body;
                while let Some(piece) = body.next().await {
                    self.log(format!("piece {}", String::from_utf8_lossy(&piece?)));
                }
                self.log("end");
            }
            "fetch-cancel-head" => {
                let req = net::Fetch::start(HttpRequest::post("https://example.com/slow").timeout(5_000, 1_000))?;
                let id = req.id();
                self.log(format!("started {id}"));
                net::cancel(id);
                let err = req.await.err().map(|e| e.code.to_string());
                self.log(format!("head {err:?}"));
            }
            "fetch-cancel-body" => {
                let mut response = net::fetch(HttpRequest::get("https://example.com/stream")).await?;
                let cookies: Vec<&str> = response.headers_all("set-cookie").collect();
                self.log(format!("status {} cookies {}", response.status, cookies.join(",")));
                if let Some(piece) = response.body.next().await {
                    self.log(format!("piece {}", String::from_utf8_lossy(&piece?)));
                }
                response.body.cancel();
                self.log("cancelled");
            }
            "fetch-checks" => {
                let bad_scheme = net::Fetch::start(HttpRequest::get("ftp://example.com/a")).err().map(|e| e.code.to_string());
                let denied_host = net::Fetch::start(HttpRequest::get("https://other.invalid/a")).err().map(|e| e.code.to_string());
                let denied_local = net::Fetch::start(HttpRequest::get("http://127.0.0.1/a")).err().map(|e| e.code.to_string());
                self.log(format!("scheme {bad_scheme:?} host {denied_host:?} local {denied_local:?}"));
            }
            "run" => {
                let job = terminal::run(session.expect("session"), "ls")?;
                let text = job.output.text().await;
                let finished = job.finished.await;
                self.log(format!("job {text:?} exit {:?}", finished.exit));
            }
            "open" => {
                let mut opening = sessions::open(OpenOptions::local_shell(None))?;
                while let Some(state) = opening.next().await {
                    match state {
                        OpenState::Opened(id) => self.log(format!("opened {id}")),
                        other => self.log(format!("{other:?}")),
                    }
                }
            }
            "background" => {
                let mut opening = sessions::open(OpenOptions::local_shell(None).place(Place::background()))?;
                while let Some(state) = opening.next().await {
                    match state {
                        OpenState::Opened(id) => {
                            let info = sessions::get(id)?;
                            self.log(format!("background {id} owner {:?} window {:?}", info.background_owner, info.window));
                        }
                        OpenState::Failed(e) => self.log(format!("background failed {}", e.code)),
                        other => self.log(format!("{other:?}")),
                    }
                }
            }
            "checks-run" => {
                let id = session.expect("session");
                let code = |r: Result<terminal::Job, Error>| r.err().map(|e| e.code.to_string());
                self.log(format!("multiline {:?}", code(terminal::run(id, "a\nb"))));
                self.log(format!("run {:?}", code(terminal::run(id, "ls"))));
            }
            "integrate" => {
                let code = terminal::integrate(session.expect("session")).err().map(|e| e.code.to_string());
                self.log(format!("integrate {code:?}"));
            }
            "job-read" => {
                let job = terminal::run(session.expect("session"), "cat log")?;
                let id = job.id;
                let finished = job.finished.await;
                let first = id.read(0, 4)?;
                let rest = id.read(first.next, 100)?;
                self.log(format!("read {:?} {:?} truncated {}", first.text, rest.text, finished.truncated));
                self.log(format!("cancel {:?}", id.cancel().err().map(|e| e.code.to_string())));
                id.release();
                self.log(format!("released {:?}", id.read(0, 1).err().map(|e| e.code.to_string())));
            }
            "commands" => {
                let records = terminal::commands(session.expect("session"), 2)?;
                self.log(format!("commands {:?}", records.iter().map(|r| r.command.as_str()).collect::<Vec<_>>()));
            }
            "read" => {
                let lines = terminal::read(session.expect("session"), None, 2)?;
                self.log(format!("lines {}-{} {:?}", lines.first, lines.last, lines.text));
            }
            "files" => {
                // Absolute on the test host's platform: "/tmp" is not on Windows.
                let dir = if cfg!(windows) { "C:\\tmp" } else { "/tmp" };
                let file = format!("{dir}/a.txt");
                files::write(Location::Local, &file, b"abc", false).await?;
                files::write(Location::Local, &file, b"def", true).await?;
                let data = files::read(Location::Local, &file, 1, 4).await?;
                self.log(format!("read {}", String::from_utf8_lossy(&data)));
                let names: Vec<String> = files::list(Location::Local, dir).await?.into_iter().map(|e| e.name).collect();
                self.log(format!("list {names:?}"));
                let missing = files::stat(Location::Local, &format!("{dir}/nope")).await;
                self.log(format!("stat {:?}", missing.map_err(|e| e.code)));
                let sftp = files::stat(Location::Sftp(1), "/x").await;
                self.log(format!("sftp {:?}", sftp.map_err(|e| e.code)));
            }
            "process" => {
                let stream = process::spawn(&ProcessSpec::new("echo").arg("hi"))?;
                stream.write("input").await?;
                let output = stream.output().await;
                self.log(format!("stdout {} end {:?}", String::from_utf8_lossy(&output.stdout), output.end));
            }
            "process-checks" => {
                let code = |r: Result<tabby_plugin::streams::ByteStream, Error>| r.map(drop).map_err(|e| e.code.to_string());
                self.log(format!("unlisted {:?}", code(process::spawn(&ProcessSpec::new("rm")))));
                self.log(format!("env {:?}", code(process::spawn(&ProcessSpec::new("echo").env("LD_PRELOAD", "x")))));
                self.log(format!("cwd {:?}", code(process::spawn(&ProcessSpec::new("echo").cwd("rel")))));
                let mut open = Vec::new();
                let limited = loop {
                    match process::spawn(&ProcessSpec::new("echo")) {
                        Ok(stream) => open.push(stream),
                        Err(e) => break e.code.to_string(),
                    }
                };
                self.log(format!("open {} then {limited}", open.len()));
                open.pop();
                self.log(format!("after a close {:?}", code(process::spawn(&ProcessSpec::new("echo")))));
            }
            "write-full" => {
                let stream = process::spawn(&ProcessSpec::new("echo"))?;
                timers::sleep(10).await?;
                self.log(format!("try {:?}", stream.try_write("a").map_err(|e| e.code.to_string())));
                stream.write("b").await?;
                self.log("written");
            }
            "profiles" => {
                use tabby_plugin::profiles::{self, Profile, ProfileChange, ProfileGroup};
                let group = ProfileGroup { id: Some("team".into()), name: "Team".into(), ..Default::default() };
                let db = Profile::new("DB", "ssh").option("host", "db").option("password", "pw");
                let ids = profiles::apply(&[ProfileChange::upsert_group(&group), ProfileChange::upsert(&Profile { group: Some("team".into()), ..db })])?;
                self.log(format!("ids {ids:?}"));
                let mut listed = profiles::list()?;
                let db = listed.profiles.pop().unwrap();
                self.log(format!("source {:?} password {:?}", db.source, db.options.get("password")));
                let renamed = json!({ "id": ids[1], "name": "DB 2", "source": "other" });
                profiles::apply(&[ProfileChange::patch(&renamed)])?;
                let bad = profiles::apply(&[ProfileChange::patch(&json!({ "id": ids[1], "name": "DB 3" })), ProfileChange::upsert(&Profile::new("", "local"))]);
                self.log(format!("bad {:?}", bad.map_err(|e| e.code.to_string())));
                let Ok(profiles::ProfileEntry::Profile(db)) = profiles::get(&ids[1]) else { panic!() };
                self.log(format!("{} {:?} {:?}", db.name, db.source, db.options.get("host")));
            }
            "settings" => {
                let mut config = Config::load();
                self.log(format!("{} {}", config.greeting, config.max_lines));
                config.max_lines = 9;
                config.save()?;
            }
            "translate" => {
                let n = Config::load().max_lines;
                self.log(t!("{count, plural, one {# line} other {# lines}}", count = n));
                self.log(t!(context: "menu", "Open"));
                self.log(t!("Untranslated {name}", name = "x"));
            }
            "notify" => ui::notify("title", "body")?,
            "checks" => {
                let code = |r: Result<(), Error>| r.map_err(|e| e.code.to_string());
                self.log(format!("status {:?}", code(ui::set_status_text("nope", "x"))));
                self.log(format!("toolbar {:?}", code(ui::set_toolbar_button("nope", None, true))));
                self.log(format!("on-click {:?}", code(ui::notify_with_action("t", "b", &ui::CommandCall::new("nope")))));
                self.log(format!("save {:?}", code(ui::save_file("a/b", b"x", false).await.map(drop))));
                self.log(format!("key {:?}", code(config::secret("Token").await.map(drop))));
                self.log(format!("big {:?}", code(config::set_secret("token", Some(&"x".repeat(64 << 10 | 1))).await)));
                self.log(format!("link {:?}", code(ui::open_url("https://example.com"))));
                timers::sleep(10).await?;
                self.log(format!("link later {:?}", code(ui::open_url("https://example.com"))));
            }
            "endpoint-status" => {
                let status = http_server::status("api")?;
                self.log(format!("listening {}, port {}, {:?}", status.listening, status.port, status.addresses));
            }
            "connect" => {
                let mut stream = net::connect("example.com", 443, true)?;
                stream.write(b"ping").await?;
                if let Some(chunk) = stream.next().await {
                    self.log(format!("tcp {}", String::from_utf8_lossy(&chunk.data)));
                }
            }
            "keep-alive-on" => app::keep_alive(true)?,
            "keep-alive-off" => app::keep_alive(false)?,
            other => self.log(format!("unknown {other}")),
        }
        Ok(())
    }
}

#[tabby_plugin::plugin(manifest = "src/tests/plugin.toml")]
impl Plugin for Probe {
    fn run_command(&self, _id: &str, args: Args, context: CommandContext) -> Result<(), String> {
        let name = args.0;
        spawn(async move {
            let plugin = Self::instance();
            if let Err(e) = plugin.scenario(&name, context.session).await {
                plugin.log(format!("error {}: {}", e.code, e.message));
            }
        });
        Ok(())
    }

    fn panel_render(&'static self, _instance: PanelInstance) -> View {
        View::column().child(View::text(format!("count {}", self.count.borrow()))).child(View::button("+1").key("inc"))
    }

    fn panel_event(&'static self, instance: PanelInstance, event: PanelEvent) {
        if event.key == "inc" {
            *self.count.borrow_mut() += 1;
            let _ = panel::invalidate(instance);
        }
    }

    fn on_session_opened(&'static self, session: SessionInfo) {
        self.log(format!("session {}", session.title));
    }

    fn on_http_request(&'static self, mut request: IncomingRequest) {
        spawn(async move {
            let body = request.body().await.unwrap_or_default();
            if request.path() == "/stream" {
                let _ = request.respond(200, &[("content-type", "text/event-stream")]);
                if let Err(err) = request.send("chunk-1\n").await {
                    self.log(format!("send-1 err {}", err.code.as_str()));
                    return;
                }
                match request.send("chunk-2\n").await {
                    Ok(()) => {
                        let _ = request.finish();
                        self.log("stream done");
                    }
                    Err(err) => self.log(format!("send-2 err {}", err.code.as_str())),
                }
                return;
            }
            if request.path() == "/wait-disconnect" {
                let _ = request.respond(200, &[("content-type", "text/event-stream")]);
                let _ = request.try_send("ready\n");
                request.disconnected().await;
                self.log(format!("disconnected {}", request.is_disconnected()));
                return;
            }
            let reply = json!({ "path": request.path(), "body": String::from_utf8_lossy(&body) }).to_string();
            let _ = request.reply(200, &[("content-type", "application/json")], reply).await;
        });
    }
}

fn harness() -> Harness<Probe> {
    let manifest = Manifest::parse(include_str!("plugin.toml")).unwrap();
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/tests");
    Harness::with_host(TestHost::new(Some(manifest), Some(&dir)))
}

fn log(_h: &Harness<Probe>) -> Vec<String> {
    tabby_plugin::dispatch::plugin::<Probe>().log.borrow().clone()
}

#[test]
fn exports_only_the_methods_written() {
    assert_eq!(
        Probe::__exports(),
        [
            "tabby:plugin/commands@1.0.0",
            "tabby:plugin/panels@1.0.0",
            "tabby:plugin/request-events@1.0.0",
            "tabby:plugin/server-events@1.0.0",
            "tabby:plugin/session-events@1.0.0",
        ]
    );
    let h = harness();
    assert!(h.exports("commands") && !h.exports("lifecycle") && !h.exports("menus"));
}

#[test]
fn requests_answered_by_the_host() {
    let h = harness();
    h.host().set_secret("token", "abc");
    h.host().set_clipboard("copied");
    h.run_command("run", "secret").unwrap();
    h.run_command("run", "clipboard").unwrap();
    assert_eq!(log(&h), ["token Some(\"abc\")", "clipboard copied"]);
    assert_eq!(h.host().secret("token").as_deref(), Some("new"));
    assert_eq!(tabby_plugin::pending_tasks(), 0);
}

#[test]
fn injected_errors_and_capabilities() {
    let h = harness();
    h.host().fail_next("ui.clipboard-read", Error::new(ErrorCode::Locked, "vault locked"));
    h.run_command("run", "clipboard").unwrap();
    h.run_command("run", "notify").unwrap();
    assert_eq!(log(&h), ["error locked: vault locked"]);
    assert_eq!(h.host().notifications()[0].title, "title");

    // Without the capability the host refuses.
    let manifest = Manifest::parse(&include_str!("plugin.toml").replace("\"notify\", ", "")).unwrap();
    let h = Harness::<Probe>::with_host(TestHost::new(Some(manifest), None));
    h.run_command("run", "notify").unwrap();
    assert_eq!(log(&h), ["error denied: ui.notify needs capability notify"]);
}

#[test]
fn ui_and_secret_checks_match_the_host() {
    let h = harness();
    h.run_command("run", "checks").unwrap();
    h.advance(10);
    assert_eq!(
        log(&h),
        [
            "status Err(\"not-found\")",
            "toolbar Err(\"not-found\")",
            "on-click Err(\"not-found\")",
            "save Err(\"invalid\")",
            "key Err(\"invalid\")",
            "big Err(\"limit\")",
            "link Ok(())",
            "link later Err(\"denied\")",
        ]
    );
    assert_eq!(h.host().opened_urls(), ["https://example.com"]);
    for n in 0..10 {
        h.run_command("run", "notify").unwrap();
        if n == 2 { h.advance(1000); }
    }
    assert_eq!(h.host().notifications().len(), 3 + crate::MAX_NOTIFICATIONS as usize, "five a second");
}

#[test]
fn timers_run_on_virtual_time() {
    let h = harness();
    h.run_command("run", "sleep").unwrap();
    assert_eq!(tabby_plugin::pending_tasks(), 1, "the call returned while the task waits");
    h.advance(99);
    assert!(log(&h).is_empty());
    h.advance(1);
    assert_eq!(log(&h), ["slept"]);
    assert_eq!(h.host().now(), 100);

    h.run_command("run", "interval").unwrap();
    h.advance(25);
    assert_eq!(log(&h)[1..], ["tick 0", "tick 1"]);
    h.advance(100);
    assert_eq!(log(&h)[1..], ["tick 0", "tick 1", "tick 2"]);
    assert_eq!(h.timers(), 0, "the interval was cleared when dropped");

    h.run_command("run", "yield").unwrap();
    assert_eq!(log(&h)[4..], ["before", "after"]);
}

#[test]
fn a_fetch_streams_its_body() {
    let h = harness();
    h.run_command("run", "fetch").unwrap();
    let fetches = h.host().fetches();
    assert_eq!(fetches.len(), 1);
    let (request, sent) = &fetches[0];
    assert_eq!((sent.method.as_str(), sent.url.as_str()), ("GET", "https://example.com/a"));
    assert_eq!(sent.headers, [("accept".to_string(), "text/plain".to_string())]);

    h.deliver(RequestEvent::HttpHead { request: *request, status: 200, headers: vec![] });
    assert_eq!(log(&h), ["status 200"]);
    h.deliver(RequestEvent::HttpBody { request: *request, data: b"one".to_vec() });
    h.deliver(RequestEvent::HttpBody { request: *request, data: b"two".to_vec() });
    assert_eq!(log(&h), ["status 200", "piece one", "piece two"]);
    h.deliver(RequestEvent::HttpEnd { request: *request, result: Ok(()) });
    assert_eq!(log(&h).last().map(String::as_str), Some("end"));
}

#[test]
fn a_failed_fetch() {
    let h = harness();
    h.run_command("run", "fetch").unwrap();
    let request = h.host().fetches()[0].0;
    h.fetch_fail(request, Error::new(ErrorCode::Unavailable, "offline"));
    assert_eq!(log(&h), ["error unavailable: offline"]);
}

#[test]
fn a_fetch_can_be_cancelled_before_head_and_during_body() {
    let h = harness();
    h.run_command("run", "fetch-cancel-head").unwrap();
    assert!(h.host().fetches().is_empty());
    assert_eq!(h.host().cancelled().len(), 1);
    assert_eq!(log(&h), [format!("started {}", h.host().cancelled()[0]), "head Some(\"cancelled\")".into()]);

    let h = harness();
    h.run_command("run", "fetch-cancel-body").unwrap();
    let request = h.host().fetches()[0].0;
    h.fetch_head(request, 200, &[("Set-Cookie", "a=1"), ("set-cookie", "b=2")]);
    h.fetch_body(request, b"first");
    assert_eq!(log(&h), ["status 200 cookies a=1,b=2", "piece first", "cancelled"]);
    assert_eq!(h.host().cancelled(), [request]);
    assert!(h.host().fetches().is_empty());
}

#[test]
fn fetch_checks_scheme_and_network_hosts() {
    let h = harness();
    h.run_command("run", "fetch-checks").unwrap();
    assert_eq!(log(&h), ["scheme Some(\"invalid\") host Some(\"denied\") local Some(\"denied\")"]);
}

#[test]
fn a_job_in_a_terminal() {
    let h = harness();
    let session = h.host().add_session(SessionInfo::new(0, "bash"));
    h.host().set_shell(session, ShellState::Ready);
    h.run_command_in("run", "run", h.context(session)).unwrap();
    let jobs = h.host().jobs();
    assert_eq!(jobs, [(jobs[0].0, session, "ls".to_string())]);
    let info = h.host().session(session).unwrap();
    assert_eq!((info.shell, info.job.map(|j| j.command)), (ShellState::Busy, Some("ls".to_string())));
    h.job_output(jobs[0].0, "a.txt\n");
    h.job_output(jobs[0].0, "b.txt\n");
    h.job_finish(jobs[0].0, Some(0));
    assert_eq!(log(&h), ["job \"a.txt\\nb.txt\\n\" exit Some(0)"]);
    let info = h.host().session(session).unwrap();
    assert_eq!((info.shell, info.job), (ShellState::Ready, None));
}

#[test]
fn run_checks_the_shell() {
    let h = harness();
    let session = h.host().add_session(SessionInfo::new(0, "bash"));
    for state in [ShellState::Unknown, ShellState::Busy, ShellState::FullScreen, ShellState::Ready] {
        h.host().set_shell(session, state);
        h.run_command_in("run", "checks-run", h.context(session)).unwrap();
    }
    // With bracketed paste a command of several lines runs; then the session has a job.
    h.job_finish(h.host().jobs()[0].0, None);
    h.host().set_bracketed_paste(session, true);
    h.run_command_in("run", "checks-run", h.context(session)).unwrap();
    assert_eq!(
        log(&h),
        [
            "multiline Some(\"no-shell-integration\")",
            "run Some(\"no-shell-integration\")",
            "multiline Some(\"busy\")",
            "run Some(\"busy\")",
            "multiline Some(\"full-screen\")",
            "run Some(\"full-screen\")",
            "multiline Some(\"multiline-unsupported\")",
            "run None",
            "multiline None",
            "run Some(\"busy\")",
        ]
    );
}

/// `integrate` also while a command runs (the shell inside it); not on the alternate screen.
#[test]
fn integrate_anywhere_but_full_screen() {
    let h = harness();
    let session = h.host().add_session(SessionInfo::new(0, "bash"));
    for state in [ShellState::Unknown, ShellState::Busy, ShellState::FullScreen, ShellState::Ready] {
        h.host().set_shell(session, state);
        h.run_command_in("run", "integrate", h.context(session)).unwrap();
    }
    assert_eq!(log(&h), ["integrate None", "integrate None", "integrate Some(\"full-screen\")", "integrate None"]);
    assert!(h.host().is_integrated(session));
}

#[test]
fn job_output_is_kept_until_released() {
    let h = harness();
    let session = h.host().add_session(SessionInfo::new(0, "bash"));
    h.host().set_shell(session, ShellState::Ready);
    h.run_command_in("run", "job-read", h.context(session)).unwrap();
    let job = h.host().jobs()[0].0;
    h.job_output(job, "one\ntwo\n");
    h.job_finish(job, Some(0));
    assert_eq!(log(&h), ["read \"one\\n\" \"two\\n\" truncated false", "cancel Some(\"not-found\")", "released Some(\"not-found\")"]);
}

#[test]
fn commands_oldest_first() {
    let h = harness();
    let session = h.host().add_session(SessionInfo::new(0, "bash"));
    for (id, command) in ["a", "b", "c"].into_iter().enumerate() {
        h.host().add_command_record(session, terminal::CommandRecord { id: id as u64, command: command.into(), cwd: None, exit: Some(0), started_ms: 0, finished_ms: Some(0), output_first: 0, output_last: Some(0), by: None });
    }
    h.run_command_in("run", "commands", h.context(session)).unwrap();
    assert_eq!(log(&h), ["commands [\"b\", \"c\"]"]);
}

#[test]
fn opening_a_session() {
    let h = harness();
    h.run_command("run", "open").unwrap();
    let opened = h.host().opened_sessions();
    assert_eq!(opened.len(), 1);
    assert_eq!(log(&h), ["opened 1"]);
}

#[test]
fn background_sessions_are_owned() {
    let h = harness();
    for _ in 0..crate::MAX_BACKGROUND_SESSIONS + 1 {
        h.run_command("run", "background").unwrap();
    }
    let lines = log(&h);
    assert!(lines[0].ends_with("owner Some(\"probe\") window None"), "{}", lines[0]);
    assert_eq!(lines[crate::MAX_BACKGROUND_SESSIONS], "background failed limit");
}

#[test]
fn terminal_lines_are_numbered_first_to_last() {
    let h = harness();
    let session = h.host().add_session(SessionInfo::new(0, "bash"));
    h.host().set_screen(session, &["a", "b", "c"]);
    h.run_command_in("run", "read", h.context(session)).unwrap();
    assert_eq!(log(&h), ["lines 1-2 [\"b\", \"c\"]"]);
}

#[test]
fn files_in_memory() {
    let h = harness();
    h.run_command("run", "files").unwrap();
    assert_eq!(log(&h), ["read bcde", "list [\"a.txt\"]", "stat Err(NotFound)", "sftp Err(Denied)"]);
    let dir = if cfg!(windows) { "C:\\tmp" } else { "/tmp" };
    assert_eq!(h.host().file(Location::Local, &format!("{dir}/a.txt")).unwrap(), b"abcdef");
}

#[test]
fn a_process_stream() {
    let h = harness();
    h.run_command("run", "process").unwrap();
    let streams = h.host().streams();
    let (&id, record) = streams.iter().next().unwrap();
    assert_eq!((record.kind, record.target.as_str(), record.written.as_slice()), ("process", "echo", b"input".as_slice()));
    h.stream_data(id, "hi\n");
    h.stream_end(id, StreamEnd::Exited(Some(0)));
    assert_eq!(log(&h), ["stdout hi\n end Exited(Some(0))"]);
}

#[test]
fn processes_are_checked_and_limited() {
    let h = harness();
    h.run_command("run", "process-checks").unwrap();
    let max = crate::MAX_STREAMS;
    assert_eq!(log(&h), [
        "unlisted Err(\"denied\")".to_string(),
        "env Err(\"denied\")".into(),
        "cwd Err(\"invalid\")".into(),
        format!("open {max} then limit"),
        "after a close Ok(())".into(),
    ]);
}

#[test]
fn a_full_stream_is_written_once_writable() {
    let h = harness();
    h.run_command("run", "write-full").unwrap();
    let id = *h.host().streams().keys().next().unwrap();
    h.host().set_stream_full(id, true);
    h.advance(10);
    assert_eq!(log(&h), ["try Err(\"full\")"]);
    h.stream_writable(id);
    assert_eq!(log(&h), ["try Err(\"full\")", "written"]);
    assert_eq!(h.host().stream(id).unwrap().written, b"b");
}

#[test]
fn profiles_merge_and_keep_secrets_apart() {
    let h = harness();
    h.run_command("run", "profiles").unwrap();
    assert_eq!(log(&h), [
        "ids [\"team\", \"profile-2\"]",
        "source Some(\"probe\") password None",
        "bad Err(\"invalid\")",
        "DB 2 Some(\"probe\") Some(String(\"db\"))",
    ]);
    assert_eq!(h.host().profile_secrets(), [("profile-2".to_string(), "password".to_string(), "pw".to_string())]);
}

#[test]
fn typed_settings() {
    let h = harness();
    h.run_command("run", "settings").unwrap();
    assert_eq!(log(&h), ["Hello 3"]);
    assert_eq!(h.host().settings()["max-lines"], json!(9));
    assert_eq!(h.host().settings()["greeting"], json!("Hello"));
}

#[test]
fn translations() {
    let h = harness();
    h.run_command("run", "translate").unwrap();
    h.host().set_language("zh-CN");
    h.run_command("run", "translate").unwrap();
    assert_eq!(log(&h), ["3 lines", "Open", "Untranslated x", "3 行", "打开", "Untranslated x"]);
}

#[test]
fn panels_render_and_handle_events() {
    let h = harness();
    let panel = h.panel_open("counter", "sidebar", "");
    assert_eq!(h.panel_render(panel).texts(), ["count 0", "+1"]);
    h.panel_event(panel, PanelEvent { action: PanelAction::Click, key: "inc".into(), value: serde_json::Value::Null });
    assert_eq!(h.host().panels_invalidated(), [panel]);
    assert_eq!(h.panel_render(panel).texts(), ["count 1", "+1"]);
}

#[test]
fn broadcast_events_reach_the_handlers() {
    let h = harness();
    h.session_event(SessionEvent::Opened(SessionInfo::new(4, "ssh")));
    assert_eq!(log(&h), ["session ssh"]);
}

#[test]
#[should_panic(expected = "does not declare event \"session-closed\"")]
fn undeclared_events_are_refused() {
    let h = harness();
    h.session_event(SessionEvent::Closed(4));
}

#[test]
#[should_panic(expected = "the plugin does not export menus")]
fn calls_of_exports_not_made_are_refused() {
    let h = harness();
    h.menu_items("terminal", h.context(None));
}

#[test]
fn endpoints_start_not_listening() {
    use tabby_plugin::http_server::EndpointStatus;

    let h = harness();
    h.run_command("run", "endpoint-status").unwrap();
    assert_eq!(log(&h), ["listening false, port 7777, []"]);
    // Explicitly listening, as the real host once the user enables the endpoint.
    h.host().set_endpoint_status("api", EndpointStatus { listening: true, addresses: vec!["127.0.0.1:7777".into()], port: 7777, error: None });
    h.run_command("run", "endpoint-status").unwrap();
    assert_eq!(log(&h)[1], "listening true, port 7777, [\"127.0.0.1:7777\"]");
}

#[test]
fn http_endpoint_requests() {
    let h = harness();
    let request = h.http_request("api", "POST", "/echo?x=1", &[("content-type", "text/plain")], b"payload");
    let response = h.host().response(request).unwrap();
    assert_eq!(response.status, Some(200));
    assert!(response.finished);
    assert_eq!(response.json(), json!({ "path": "/echo", "body": "payload" }));
}

#[test]
fn http_endpoint_backpressure_and_disconnect() {
    use tabby_plugin::events::ServerEvent;
    use tabby_plugin::http_server::HttpRequestHead;

    let h = harness();
    // Backpressure: buffer full while sending chunk-1, resumes on http_writable.
    let req = h.http_request("api", "GET", "/stream", &[], b"");
    assert_eq!(h.host().response(req).unwrap().text(), "chunk-1\nchunk-2\n");
    assert_eq!(log(&h), ["stream done"]);

    // Disconnect while blocked on full wakes `send` with `closed`.
    let h = harness();
    let req = h.host().new_id();
    h.host().set_http_response_full(req, true);
    h.server_event(ServerEvent::HttpRequest(HttpRequestHead {
        request: req,
        endpoint: "api".into(),
        method: "GET".into(),
        target: "/stream".into(),
        headers: Vec::new(),
        peer: "127.0.0.1:50001".into(),
    }));
    h.server_event(ServerEvent::HttpRequestBody { request: req, data: Vec::new(), last: true });
    assert_eq!(h.host().response(req).unwrap().body, b"");
    h.http_disconnect(req);
    assert_eq!(log(&h), ["send-1 err closed"]);

    // Resuming from full on http_writable.
    let h = harness();
    let req = h.host().new_id();
    h.host().set_http_response_full(req, true);
    h.server_event(ServerEvent::HttpRequest(HttpRequestHead {
        request: req,
        endpoint: "api".into(),
        method: "GET".into(),
        target: "/stream".into(),
        headers: Vec::new(),
        peer: "127.0.0.1:50002".into(),
    }));
    h.server_event(ServerEvent::HttpRequestBody { request: req, data: Vec::new(), last: true });
    assert_eq!(h.host().response(req).unwrap().body, b"");
    h.http_writable(req);
    let response = h.host().response(req).unwrap();
    assert_eq!(response.text(), "chunk-1\nchunk-2\n");
    assert!(response.finished);

    // Waiting for disconnect resolves immediately on http_disconnect.
    let h = harness();
    let req = h.http_request("api", "GET", "/wait-disconnect", &[], b"");
    assert_eq!(h.host().response(req).unwrap().text(), "ready\n");
    assert!(log(&h).is_empty());
    h.http_disconnect(req);
    assert_eq!(log(&h), ["disconnected true"]);
}

#[test]
fn net_connect_and_keep_alive() {
    let h = harness();
    h.run_command("run", "connect").unwrap();
    let id = *h.host().streams().keys().next().expect("connect opened a stream");
    assert_eq!(h.host().stream(id).unwrap().written, b"ping");
    h.stream_data(id, b"pong");
    h.stream_end(id, StreamEnd::Closed);
    assert_eq!(log(&h), ["tcp pong"]);

    assert!(!h.host().keep_alive());
    h.run_command("run", "keep-alive-on").unwrap();
    assert!(h.host().keep_alive());
    h.run_command("run", "keep-alive-off").unwrap();
    assert!(!h.host().keep_alive());
}

#[test]
fn session_output_is_owned_bounded_and_waits_in_chunks() {
    use tabby_plugin::{host::Host as _, session_types};
    let h = harness();
    let mut own = SessionInfo::new(80, "owned");
    own.kind = tabby_plugin::strings::SessionKind::Plugin { plugin: "probe".into(), type_id: "test".into() };
    h.host().add_session(own);
    assert_eq!(session_types::output(81, b"unknown").unwrap_err().code, ErrorCode::NotFound);
    assert_eq!(h.host().session_out_set_restore(80, "{").unwrap_err().code, ErrorCode::Invalid);
    assert_eq!(session_types::output(80, vec![0; (8 << 20) + 1]).unwrap_err().code, ErrorCode::Invalid);
    let result = std::rc::Rc::new(RefCell::new(None));
    let done = result.clone();
    spawn(async move { *done.borrow_mut() = Some(session_types::write(80, vec![0; 9 << 20]).await) });
    h.deliver(RequestEvent::Timer(u32::MAX));
    assert_eq!(h.host().session_output(80).data.len(), 8 << 20);
    assert_eq!(*result.borrow(), None);
    h.session_writable(80);
    assert_eq!(*result.borrow(), Some(Ok(())));
    assert_eq!(h.host().session_output(80).data.len(), 9 << 20);
}
