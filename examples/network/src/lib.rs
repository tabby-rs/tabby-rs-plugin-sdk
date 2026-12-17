//! The network: an HTTP request, a TCP connection and a local HTTP endpoint that answers
//! requests the application gets.

use tabby_plugin::http_server::{self, IncomingRequest};
use tabby_plugin::net::{self, HttpRequest};
use tabby_plugin::prelude::*;

#[derive(Default)]
pub struct NetworkExample;

#[tabby_plugin::plugin]
impl Plugin for NetworkExample {
    fn run_command(&'static self, id: &str, _args: Args, _context: CommandContext) -> Result<(), String> {
        match id {
            "fetch" => {
                // The URL's host must be in `network_hosts`; redirects are not followed.
                let request = HttpRequest::get("https://api.example.com/hello").header("Accept", "text/plain");
                spawn(async move { match net::fetch(request).await {
                    Ok(response) => match response.body.text().await {
                        Ok(text) => log::info(format!("{} {:?}", response.status, text)),
                        Err(e) => log::warn(e.message),
                    },
                    Err(e) => log::warn(e.message),
                } });
                Ok(())
            }
            "tcp" => {
                let stream = net::connect("api.example.com", 443, true).map_err(|e| e.message)?;
                spawn(async move {
                    let _ = stream.write("GET / HTTP/1.0\r\nHost: api.example.com\r\n\r\n").await;
                    let output = stream.output().await;
                    log::info(format!("{} bytes, {}", output.stdout.len(), match output.end {
                        tabby_plugin::streams::StreamEnd::Exited(Some(code)) => format!("exit {code}"),
                        tabby_plugin::streams::StreamEnd::Closed => "closed".into(),
                        _ => "failed".into(),
                    }));
                });
                Ok(())
            }
            "status" => {
                let status = http_server::status("status").map_err(|e| e.message)?;
                log::info(format!("listening: {}, port {}", status.listening, status.port));
                Ok(())
            }
            other => Err(format!("unknown command {other}")),
        }
    }

    fn on_http_request(&'static self, mut request: IncomingRequest) {
        // Read the whole body, then answer; `reply` sends the status, body and end.
        spawn(async move {
            let body = request.body().await.unwrap_or_default();
            let text = format!("{} {} ({} bytes)", request.method(), request.target(), body.len());
            if let Err(e) = request.reply(200, &[("Content-Type", "text/plain")], &text).await {
                log::warn(format!("replying: {}", e.message));
            }
        });
    }
}
