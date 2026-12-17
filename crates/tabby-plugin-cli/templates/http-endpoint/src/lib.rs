//! An HTTP endpoint: a local API on port 17777 (users can change it). `GET /sessions` lists the
//! sessions, `POST /notify` with `{"title": …, "body": …}` shows a notification; requests are
//! answered by tasks, so a slow client does not hold the plugin up.

use serde::Deserialize;
use serde_json::json;
use tabby_plugin::prelude::*;

#[derive(Default)]
pub struct HelloHttp;

#[derive(Deserialize)]
struct Notify {
    title: String,
    #[serde(default)]
    body: String,
}

const JSON: (&str, &str) = ("content-type", "application/json");

async fn answer(request: &mut IncomingRequest) -> Result<(u16, serde_json::Value), Error> {
    Ok(match (request.method(), request.path()) {
        ("GET", "/sessions") => {
            let list: Vec<_> = sessions::list().iter().map(|s| json!({ "id": s.id, "title": s.title, "cwd": s.cwd })).collect();
            (200, json!(list))
        }
        ("POST", "/notify") => {
            let body = request.body().await?;
            match serde_json::from_slice::<Notify>(&body) {
                Ok(n) => {
                    ui::notify(&n.title, &n.body)?;
                    (200, json!({ "ok": true }))
                }
                Err(e) => (400, json!({ "error": e.to_string() })),
            }
        }
        _ => (404, json!({ "error": "not found" })),
    })
}

#[tabby_plugin::plugin]
impl Plugin for HelloHttp {
    fn start(&'static self) {
        if let Ok(status) = http_server::status("api") {
            log::info(format!("listening on {:?}", status.addresses));
        }
    }

    fn on_http_request(&'static self, mut request: IncomingRequest) {
        spawn(async move {
            let (status, body) = match answer(&mut request).await {
                Ok(answer) => answer,
                Err(e) if request.is_disconnected() => return log::debug(format!("client gone: {e}")),
                Err(e) => (500, json!({ "error": e.to_string() })),
            };
            let _ = request.reply(status, &[JSON], body.to_string()).await;
        });
    }
}
