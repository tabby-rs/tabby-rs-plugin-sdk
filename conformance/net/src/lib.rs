//! Conformance of HTTP client (`net.fetch`, `net.cancel`) and `network_hosts` matching
//! (`plugin-api.md` 9.1, 12.2).
//!
//! Cases (command `case`, argument `"<case>"` or `"<case> <arg>"`):
//! - `stream <base_url>`: streaming chunked response, multiple headers, POST echo, 404 status
//! - `redirect <base_url>`: 302 returned without following `Location`
//! - `cancel <base_url>`: cancel before response head and mid-body
//! - `timeout <base_url>`: idle timeout and total timeout
//! - `backpressure <base_url>`: stalls plugin delivery so the 4 MiB host buffer pauses reading,
//!   then resumes and drains a 10 MiB response completely
//! - `star-denied <port>` (with `star.toml`): `*` rejects loopback, private, link-local,
//!   `localhost`, and DNS resolving to non-public IPs
//! - `rules <port>` (with `rules.toml`): exact host, `*.` subdomain, CIDR, explicit `localhost`,
//!   and DNS rebinding to unlisted private/link-local IPs

use std::time::Duration;

use tabby_conformance::{Check, case_name, ensure, expect_all, expect_code, report, seen, spawn_case, unit};
use tabby_plugin::net::{Fetch, HttpRequest};
use tabby_plugin::prelude::*;
use tabby_plugin::streams::StreamEnd;

#[derive(Default)]
pub struct Net;

const LARGE_TOTAL: usize = 16 * 1024 * 1024;

async fn stream_case(base: String) -> Check {
    // 1. Chunked streaming + multi-value headers.
    let mut res = net::fetch(HttpRequest::get(format!("{base}/stream")))
        .await
        .map_err(|e| format!("GET /stream: {e}"))?;
    ensure!(res.status == 200, "GET /stream status: {}", res.status);
    let multi: Vec<&str> = res.headers_all("x-multi").collect();
    ensure!(multi == ["one", "two"], "x-multi headers: {multi:?}");

    let mut received = Vec::new();
    let mut signaled = false;
    while let Some(chunk) = res.body.next().await {
        let bytes = chunk.map_err(|e| format!("stream chunk: {e}"))?;
        received.extend_from_slice(&bytes);
        if !signaled && received.starts_with(b"hello ") {
            signaled = true;
            seen("chunk1");
        }
    }
    ensure!(signaled, "never saw first chunk before end");
    ensure!(received == b"hello world", "stream body: {:?}", String::from_utf8_lossy(&received));

    // 2. POST with custom header and body.
    let res = net::fetch(
        HttpRequest::post(format!("{base}/echo"))
            .header("X-Test", "tabby")
            .body(b"payload-123".to_vec()),
    )
    .await
    .map_err(|e| format!("POST /echo: {e}"))?;
    ensure!(res.status == 200, "POST /echo status: {}", res.status);
    let text = res.body.text().await.map_err(|e| format!("POST /echo body: {e}"))?;
    ensure!(text == "POST|tabby|payload-123", "POST /echo body: {text:?}");

    // 3. Non-2xx status is returned as Ok(Response), not an error.
    let res = net::fetch(HttpRequest::get(format!("{base}/not-found")))
        .await
        .map_err(|e| format!("GET /not-found: {e}"))?;
    ensure!(res.status == 404, "GET /not-found status: {}", res.status);
    let text = res.body.text().await.map_err(|e| format!("GET /not-found body: {e}"))?;
    ensure!(text == "missing", "GET /not-found body: {text:?}");
    Ok(())
}

async fn redirect_case(base: String) -> Check {
    let res = net::fetch(HttpRequest::get(format!("{base}/redirect")))
        .await
        .map_err(|e| format!("GET /redirect: {e}"))?;
    ensure!(res.status == 302, "expected 302, got {}", res.status);
    ensure!(res.header("location") == Some("/target"), "location header: {:?}", res.header("location"));
    let _ = res.body.bytes().await.map_err(|e| format!("redirect body: {e}"))?;
    Ok(())
}

async fn cancel_case(base: String) -> Check {
    // 1. Cancel before response head arrives. `/ready` answers once the server read the
    //    `/hang-head` request, so the cancel cannot close it before it reached the server.
    let req = Fetch::start(HttpRequest::get(format!("{base}/hang-head")).timeout(30_000, 30_000))
        .map_err(|e| format!("start hang-head: {e}"))?;
    let id = req.id();
    let ready = net::fetch(HttpRequest::get(format!("{base}/ready")).timeout(30_000, 30_000))
        .await
        .map_err(|e| format!("GET /ready: {e}"))?;
    ensure!(ready.status == 200, "GET /ready status: {}", ready.status);
    let _ = ready.body.bytes().await.map_err(|e| format!("ready body: {e}"))?;
    net::cancel(id);
    expect_code("cancel before head", req.await.map(|_| ()), ErrorCode::Cancelled)?;

    // 2. Cancel mid-body after receiving the first chunk.
    let mut res = net::fetch(HttpRequest::get(format!("{base}/hang-body")).timeout(30_000, 30_000))
        .await
        .map_err(|e| format!("GET /hang-body: {e}"))?;
    ensure!(res.status == 200, "hang-body status: {}", res.status);
    let first = res
        .body
        .next()
        .await
        .ok_or_else(|| "hang-body ended before first chunk".to_string())?
        .map_err(|e| format!("hang-body first chunk: {e}"))?;
    ensure!(first == b"part1", "hang-body first chunk: {first:?}");
    res.body.cancel();
    Ok(())
}

async fn timeout_case(base: String) -> Check {
    // 1. Idle timeout mid-body.
    let mut res = net::fetch(HttpRequest::get(format!("{base}/slow-body")).timeout(10_000, 150))
        .await
        .map_err(|e| format!("GET /slow-body: {e}"))?;
    ensure!(res.status == 200, "slow-body status: {}", res.status);
    let first = res
        .body
        .next()
        .await
        .ok_or_else(|| "slow-body ended early".to_string())?
        .map_err(|e| format!("slow-body first chunk: {e}"))?;
    ensure!(first == b"start", "slow-body first chunk: {first:?}");
    let next = res.body.next().await.ok_or_else(|| "expected idle timeout error, got EOF".to_string())?;
    expect_code("idle timeout", unit(next), ErrorCode::Failed)?;

    // 2. Total timeout while chunks keep arriving faster than idle timeout. The total is long
    //    enough that a loaded machine still processes the response head first: the timer counts
    //    wall-clock time from the start of the transfer, and a 1 s total expired before the head
    //    on a loaded 8-vCPU VM. The server keeps sending for 16 s, so the total fires during the
    //    body.
    let mut res = net::fetch(HttpRequest::get(format!("{base}/trickle")).timeout(10_000, 20_000))
        .await
        .map_err(|e| format!("GET /trickle: {e}"))?;
    let mut saw_err = None;
    while let Some(chunk) = res.body.next().await {
        if let Err(err) = chunk {
            saw_err = Some(err);
            break;
        }
    }
    match saw_err {
        Some(err) if err.code == ErrorCode::Failed => Ok(()),
        other => Err(format!("total timeout: expected Failed, got {other:?}")),
    }
}

fn start_backpressure_case(base: String) {
    let req = match Fetch::start(HttpRequest::get(format!("{base}/large")).timeout(30_000, 5_000)) {
        Ok(req) => req,
        Err(e) => {
            report("backpressure", Err(format!("start /large: {e}")));
            return;
        }
    };
    seen("backpressure-stalled");
    // Hold the plugin worker so zero Work::Http events can be delivered while the host fills its
    // 4 MiB buffer and pauses reading from the server.
    std::thread::sleep(Duration::from_millis(450));
    seen("backpressure-resuming");
    spawn_case("backpressure", async move {
        let mut res = req.await.map_err(|e| format!("GET /large: {e}"))?;
        ensure!(res.status == 200, "GET /large status: {}", res.status);
        let mut total = 0usize;
        while let Some(chunk) = res.body.next().await {
            let bytes = chunk.map_err(|e| format!("GET /large chunk at {total}: {e}"))?;
            for (i, &b) in bytes.iter().enumerate() {
                let expected = ((total + i) & 0xff) as u8;
                ensure!(b == expected, "byte mismatch at {}: got {b}, expected {expected}", total + i);
            }
            total += bytes.len();
        }
        ensure!(total == LARGE_TOTAL, "expected {LARGE_TOTAL} bytes, got {total}");
        Ok(())
    });
}

async fn star_denied_case(port: String) -> Check {
    expect_code("ftp scheme", unit(Fetch::start(HttpRequest::get("ftp://example.com/"))), ErrorCode::Invalid)?;
    expect_all(
        ErrorCode::Denied,
        vec![
            ("127.0.0.1", unit(Fetch::start(HttpRequest::get(format!("http://127.0.0.1:{port}/"))))),
            ("localhost", unit(Fetch::start(HttpRequest::get(format!("http://localhost:{port}/"))))),
            ("sub.localhost", unit(Fetch::start(HttpRequest::get(format!("http://sub.localhost:{port}/"))))),
            ("10.0.0.1", unit(Fetch::start(HttpRequest::get("http://10.0.0.1/")))),
            ("172.16.0.1", unit(Fetch::start(HttpRequest::get("http://172.16.0.1/")))),
            ("192.168.1.1", unit(Fetch::start(HttpRequest::get("http://192.168.1.1/")))),
            ("169.254.169.254", unit(Fetch::start(HttpRequest::get("http://169.254.169.254/latest/meta-data/")))),
            ("::1", unit(Fetch::start(HttpRequest::get(format!("http://[::1]:{port}/"))))),
        ],
    )?;
    // DNS rebinding: hostname allowed by `*`, resolved IP is loopback / private / link-local.
    let rebind = vec![
        (
            "rebind loopback",
            unit(net::fetch(HttpRequest::get(format!("http://rebind-local.example.test:{port}/ping"))).await),
        ),
        (
            "rebind private",
            unit(net::fetch(HttpRequest::get(format!("http://rebind-priv.example.test:{port}/ping"))).await),
        ),
        (
            "rebind metadata",
            unit(net::fetch(HttpRequest::get(format!("http://rebind-meta.example.test:{port}/ping"))).await),
        ),
    ];
    expect_all(ErrorCode::Denied, rebind)
}

async fn rules_case(port: String) -> Check {
    // Allowed targets (each resolves to 127.0.0.1:port in the test backend).
    for url in [
        format!("http://127.0.0.1:{port}/ping"),
        format!("http://localhost:{port}/ping"),
        format!("http://api.example.test:{port}/ping"),
        format!("http://a.sub.example.test:{port}/ping"),
    ] {
        let res = net::fetch(HttpRequest::get(&url))
            .await
            .map_err(|e| format!("allowed {url}: {e}"))?;
        ensure!(res.status == 200, "allowed {url} status: {}", res.status);
        let text = res.body.text().await.map_err(|e| format!("allowed {url} body: {e}"))?;
        ensure!(text == "pong", "allowed {url} body: {text:?}");
    }

    // Denied hosts before DNS lookup.
    expect_all(
        ErrorCode::Denied,
        vec![
            ("apex of wildcard", unit(Fetch::start(HttpRequest::get(format!("http://sub.example.test:{port}/"))))),
            ("unlisted host", unit(Fetch::start(HttpRequest::get("http://other.example.test/")))),
            ("outside /32", unit(Fetch::start(HttpRequest::get(format!("http://127.0.0.2:{port}/"))))),
            ("unlisted private", unit(Fetch::start(HttpRequest::get("http://192.168.1.1/")))),
            ("metadata", unit(Fetch::start(HttpRequest::get("http://169.254.169.254/")))),
        ],
    )?;

    // DNS rebinding: hostname matches `*.sub.example.test`, resolved IP is unlisted private / link-local.
    let rebind = vec![
        (
            "rebind private",
            unit(net::fetch(HttpRequest::get(format!("http://rebind-priv.sub.example.test:{port}/ping"))).await),
        ),
        (
            "rebind metadata",
            unit(net::fetch(HttpRequest::get(format!("http://rebind-meta.sub.example.test:{port}/ping"))).await),
        ),
    ];
    expect_all(ErrorCode::Denied, rebind)
}

async fn connect_echo_case(port_str: String) -> Check {
    let port: u16 = port_str.parse().map_err(|e| format!("port {port_str:?}: {e}"))?;
    expect_code("port 0", unit(net::connect("127.0.0.1", 0, false)), ErrorCode::Invalid)?;

    let mut stream = net::connect("127.0.0.1", port, false).map_err(|e| format!("connect: {e}"))?;
    stream.write(b"hello tcp").await.map_err(|e| format!("write: {e}"))?;
    stream.close_input();

    let mut echoed = Vec::new();
    while let Some(chunk) = stream.next().await {
        echoed.extend_from_slice(&chunk.data);
    }
    ensure!(echoed == b"hello tcp", "echoed: {:?}", String::from_utf8_lossy(&echoed));
    ensure!(matches!(stream.end(), Some(StreamEnd::Closed)), "end: {:?}", stream.end());
    Ok(())
}

async fn connect_backpressure_case(port_str: String) -> Check {
    let port: u16 = port_str.parse().map_err(|e| format!("port {port_str:?}: {e}"))?;
    let mut stream = net::connect("127.0.0.1", port, false).map_err(|e| format!("connect: {e}"))?;
    let block = vec![0x5a_u8; 64 * 1024];
    let mut sent = 0usize;
    let mut saw_full = false;
    // Fill the TCP send buffer + 1 MiB host write queue until try_write returns `full`.
    for _ in 0..256 {
        match stream.try_write(&block) {
            Ok(()) => sent += block.len(),
            Err(err) if err.code == ErrorCode::Full => {
                saw_full = true;
                break;
            }
            Err(err) => return Err(format!("try_write after {sent} bytes: {err}")),
        }
    }
    ensure!(saw_full, "expected full after {sent} bytes");
    seen("connect-full");
    // Now `write` must wait for `stream-writable` and finish once the peer drains.
    stream.write(&block).await.map_err(|e| format!("write after full: {e}"))?;
    sent += block.len();
    stream.close_input();
    let mut reply = Vec::new();
    while let Some(chunk) = stream.next().await {
        reply.extend_from_slice(&chunk.data);
    }
    let received: usize = String::from_utf8_lossy(&reply)
        .trim()
        .parse()
        .map_err(|e| format!("peer byte count {reply:?}: {e}"))?;
    ensure!(received == sent, "peer received {received}, plugin sent {sent}");
    Ok(())
}

async fn connect_denied_case(port_str: String) -> Check {
    let port: u16 = port_str.parse().map_err(|e| format!("port {port_str:?}: {e}"))?;
    expect_all(
        ErrorCode::Denied,
        vec![
            ("connect 127.0.0.1", unit(net::connect("127.0.0.1", port, false))),
            ("connect localhost", unit(net::connect("localhost", port, false))),
            ("connect 10.0.0.1", unit(net::connect("10.0.0.1", 80, false))),
            ("connect 169.254.169.254", unit(net::connect("169.254.169.254", 80, false))),
            ("connect ::1", unit(net::connect("::1", port, false))),
        ],
    )?;
    for host in ["rebind-local.example.test", "rebind-priv.example.test", "rebind-meta.example.test"] {
        let mut stream = net::connect(host, port, false).map_err(|e| format!("connect {host}: {e}"))?;
        while stream.next().await.is_some() {}
        match stream.end() {
            Some(StreamEnd::Failed(err)) if err.code == ErrorCode::Denied => {}
            other => return Err(format!("rebind {host}: expected Failed(denied), got {other:?}")),
        }
    }
    Ok(())
}

#[tabby_plugin::plugin]
impl Plugin for Net {
    fn run_command(&'static self, _id: &str, args: Args, _context: CommandContext) -> Result<(), String> {
        let raw = case_name(&args)?;
        let (case, arg) = raw.split_once(' ').map_or((raw.as_str(), ""), |(c, a)| (c, a));
        match case {
            "ping" => report("ping", Ok(())),
            "stream" => spawn_case("stream", stream_case(arg.to_owned())),
            "redirect" => spawn_case("redirect", redirect_case(arg.to_owned())),
            "cancel" => spawn_case("cancel", cancel_case(arg.to_owned())),
            "timeout" => spawn_case("timeout", timeout_case(arg.to_owned())),
            "backpressure" => start_backpressure_case(arg.to_owned()),
            "star-denied" => spawn_case("star-denied", star_denied_case(arg.to_owned())),
            "rules" => spawn_case("rules", rules_case(arg.to_owned())),
            "connect-echo" => spawn_case("connect-echo", connect_echo_case(arg.to_owned())),
            "connect-backpressure" => spawn_case("connect-backpressure", connect_backpressure_case(arg.to_owned())),
            "connect-denied" => spawn_case("connect-denied", connect_denied_case(arg.to_owned())),
            other => report(other, Err("unknown case".into())),
        }
        Ok(())
    }
}
