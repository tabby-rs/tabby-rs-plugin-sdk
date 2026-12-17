//! Local HTTP endpoints of `contributes.http_endpoints`. Each request
//! reaches [`Plugin::on_http_request`](crate::Plugin::on_http_request) as an [`IncomingRequest`]:
//! read its body, then respond with a status, headers and a body that may stream for long
//! (SSE).

use crate::events::ServerEvent;
use crate::runtime::{Delivered, Key, SlotRef};
use crate::{Error, RequestId, Result, host};
#[cfg_attr(not(target_arch = "wasm32"), allow(unused_imports))]
use crate::host::Host as _;

/// The head of a request to an endpoint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpRequestHead {
    pub request: RequestId,
    /// The `id` in `contributes.http_endpoints`.
    pub endpoint: String,
    pub method: String,
    /// Path and query as sent.
    pub target: String,
    pub headers: Vec<(String, String)>,
    /// `address:port` of the client.
    pub peer: String,
}

/// Whether an endpoint listens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EndpointStatus {
    pub listening: bool,
    pub addresses: Vec<String>,
    pub port: u16,
    /// Why it does not listen.
    pub error: Option<String>,
}

/// Capability `http-server`: the state of endpoint `id`.
pub fn status(endpoint: &str) -> Result<EndpointStatus> {
    host::with(|h| h.http_server_status(endpoint))
}

/// A request to one of the plugin's endpoints.
pub struct IncomingRequest {
    pub head: HttpRequestHead,
    slot: SlotRef,
    body_done: bool,
    disconnected: bool,
}

impl IncomingRequest {
    pub(crate) fn new(head: HttpRequestHead) -> Self {
        let slot = SlotRef::open(Key::Server(head.request));
        IncomingRequest { head, slot, body_done: false, disconnected: false }
    }

    pub fn id(&self) -> RequestId {
        self.head.request
    }

    pub fn method(&self) -> &str {
        &self.head.method
    }

    pub fn target(&self) -> &str {
        &self.head.target
    }

    /// The path of the target, without the query.
    pub fn path(&self) -> &str {
        self.head.target.split('?').next().unwrap_or_default()
    }

    /// The first header named `name` (any case).
    pub fn header(&self, name: &str) -> Option<&str> {
        self.head.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }

    /// The next piece of the request body; `None` after the last, an error when the client
    /// disconnected.
    pub async fn body_chunk(&mut self) -> Option<Result<Vec<u8>>> {
        if self.body_done {
            return None;
        }
        let slot = &self.slot;
        let piece = std::future::poll_fn(|cx| {
            slot.poll_take(cx, |e| match e {
                Delivered::Server(ServerEvent::HttpRequestBody { data, last, .. }) => Some(Ok((data.clone(), *last))),
                Delivered::Server(ServerEvent::HttpDisconnected(_)) => Some(Err(())),
                _ => None,
            })
        })
        .await;
        match piece {
            Some(Ok((data, last))) => {
                self.body_done = last;
                Some(Ok(data))
            }
            Some(Err(())) | None => {
                self.body_done = true;
                self.disconnected = true;
                Some(Err(Error::closed("the client disconnected")))
            }
        }
    }

    /// The whole request body.
    pub async fn body(&mut self) -> Result<Vec<u8>> {
        let mut all = Vec::new();
        while let Some(piece) = self.body_chunk().await {
            all.extend(piece?);
        }
        Ok(all)
    }

    /// Writes the status and headers.
    pub fn respond(&self, status: u16, headers: &[(&str, &str)]) -> Result<()> {
        let headers: Vec<(String, String)> = headers.iter().map(|(n, v)| (n.to_string(), v.to_string())).collect();
        host::with(|h| h.http_server_respond(self.id(), status, &headers))
    }

    /// Writes a piece of the response body without waiting; fails with `full` when 1 MiB waits to
    /// be sent, or `closed` once the client disconnected.
    pub fn try_send(&self, data: impl AsRef<[u8]>) -> Result<()> {
        host::with(|h| h.http_server_body(self.id(), data.as_ref()))
    }

    /// Writes a piece of the response body, waiting while 1 MiB of it waits to be sent; fails
    /// with `closed` once the client disconnected.
    pub async fn send(&self, data: impl AsRef<[u8]>) -> Result<()> {
        let data = data.as_ref();
        let id = self.id();
        crate::runtime::write_when_writable(Key::Server(id), || host::with(|h| h.http_server_body(id, data))).await
    }

    /// Resolves once the client disconnects.
    pub async fn disconnected(&self) {
        if self.is_disconnected() {
            return;
        }
        let slot = &self.slot;
        let _ = std::future::poll_fn(|cx| {
            slot.poll_take(cx, |e| matches!(e, Delivered::Server(ServerEvent::HttpDisconnected(_))).then_some(()))
        })
        .await;
    }

    /// Ends the response.
    pub fn finish(&self) -> Result<()> {
        host::with(|h| h.http_server_finish(self.id()))
    }

    /// A whole response: status, headers, body, end.
    pub async fn reply(&self, status: u16, headers: &[(&str, &str)], body: impl AsRef<[u8]>) -> Result<()> {
        self.respond(status, headers)?;
        let body = body.as_ref();
        if !body.is_empty() {
            self.send(body).await?;
        }
        self.finish()
    }

    /// Whether the client disconnected.
    pub fn is_disconnected(&self) -> bool {
        self.disconnected
            || self.slot.with(|s| s.done || s.events.iter().any(|e| matches!(e, Delivered::Server(ServerEvent::HttpDisconnected(_)))))
    }
}

impl std::fmt::Debug for IncomingRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IncomingRequest").field("head", &self.head).finish_non_exhaustive()
    }
}
