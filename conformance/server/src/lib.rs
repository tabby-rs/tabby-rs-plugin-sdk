//! Conformance of local HTTP endpoints (`http-server`, `server-events`) and `app.keep-alive`
//! (`plugin-api.md` 3.10, 9.3, 12.2).

use serde_json::json;
use tabby_conformance::{Check, case_name, ensure, expect_code, report, run, seen, unit};
use tabby_plugin::prelude::*;

#[derive(Default)]
pub struct Server;

fn keep_alive_case() -> Check {
    app::keep_alive(true).map_err(|e| format!("keep_alive(true): {e}"))?;
    seen("ka-on");
    app::keep_alive(false).map_err(|e| format!("keep_alive(false): {e}"))?;
    seen("ka-off");
    Ok(())
}

fn keep_alive_on_case() -> Check {
    app::keep_alive(true).map_err(|e| format!("keep_alive(true): {e}"))?;
    seen("ka-held");
    Ok(())
}

fn status_case() -> Check {
    let st = http_server::status("api").map_err(|e| format!("status(api): {e}"))?;
    ensure!(st.listening, "expected api listening, got {st:?}");
    ensure!(st.port > 0, "expected bound port > 0, got {st:?}");
    expect_code("unknown endpoint", unit(http_server::status("nope")), ErrorCode::NotFound)?;
    Ok(())
}

#[tabby_plugin::plugin]
impl Plugin for Server {
    fn start(&'static self) {
        seen("started");
    }

    fn run_command(&'static self, _id: &str, args: Args, _context: CommandContext) -> Result<(), String> {
        let case = case_name(&args)?;
        match case.as_str() {
            "ping" => report(&case, Ok(())),
            "keep-alive" => run(&case, keep_alive_case),
            "keep-alive-on" => run(&case, keep_alive_on_case),
            "status" => run(&case, status_case),
            other => report(other, Err("unknown case".into())),
        }
        Ok(())
    }

    fn on_http_request(&'static self, mut request: IncomingRequest) {
        spawn(async move {
            match request.path() {
                "/echo" => {
                    let body = match request.body().await {
                        Ok(b) => b,
                        Err(_) => return,
                    };
                    let reply = json!({
                        "endpoint": request.head.endpoint,
                        "method": request.method(),
                        "target": request.target(),
                        "auth": request.header("authorization"),
                        "origin": request.header("origin"),
                        "peer": request.head.peer,
                        "body": String::from_utf8_lossy(&body),
                    })
                    .to_string();
                    let _ = request.reply(200, &[("content-type", "application/json")], reply).await;
                }
                "/upload" => {
                    if request.target() == "/upload?busy" {
                        let start = std::time::Instant::now();
                        while start.elapsed() < std::time::Duration::from_millis(300) {}
                    }
                    let (mut bytes, mut checksum) = (0, 0_u64);
                    while let Some(chunk) = request.body_chunk().await {
                        let Ok(chunk) = chunk else { return };
                        bytes += chunk.len();
                        for byte in chunk {
                            checksum = checksum.wrapping_mul(31).wrapping_add(u64::from(byte));
                        }
                    }
                    let _ = request.reply(200, &[], format!("{bytes} {checksum}")).await;
                }
                "/status" => {
                    let _ = request.body().await;
                    let st = http_server::status("api").unwrap();
                    let reply = json!({
                        "listening": st.listening,
                        "addresses": st.addresses,
                        "port": st.port,
                        "error": st.error,
                    })
                    .to_string();
                    let _ = request.reply(200, &[("content-type", "application/json")], reply).await;
                }
                "/backpressure" => {
                    let _ = request.body().await;
                    if request.respond(200, &[("content-type", "application/octet-stream")]).is_err() {
                        return;
                    }
                    let block = vec![0x42_u8; 64 * 1024];
                    let mut sent = 0usize;
                    let mut saw_full = false;
                    // Push until OS socket buffers + the 1 MiB host response buffer fill and `try_send` returns `full`.
                    for _ in 0..512 {
                        match request.try_send(&block) {
                            Ok(()) => sent += block.len(),
                            Err(err) if err.code == ErrorCode::Full => {
                                saw_full = true;
                                seen("http-full");
                                if request.send(&block).await.is_err() {
                                    return;
                                }
                                sent += block.len();
                                break;
                            }
                            Err(_) => return,
                        }
                    }
                    if saw_full {
                        seen(format!("http-resumed {sent}"));
                    }
                    let _ = request.finish();
                }
                "/sse" => {
                    let _ = request.body().await;
                    if request.respond(200, &[("content-type", "text/event-stream")]).is_err() {
                        return;
                    }
                    if request.send("data: hello\n\n").await.is_err() {
                        return;
                    }
                    request.disconnected().await;
                    let after = request.try_send("data: after\n\n");
                    if matches!(after, Err(err) if err.code == ErrorCode::Closed) {
                        seen("http-disconnected-closed");
                    }
                }
                "/hold" => {
                    let _ = request.body().await;
                    if request.respond(200, &[("content-type", "text/plain")]).is_err() {
                        return;
                    }
                    if request.send("ready\n").await.is_err() {
                        return;
                    }
                    request.disconnected().await;
                }
                "/trap" => panic!("conformance trap"),
                _ => {
                    let _ = request.body().await;
                    let _ = request.reply(404, &[("content-type", "text/plain")], "not found").await;
                }
            }
        });
    }
}
