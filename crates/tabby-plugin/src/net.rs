//! HTTP client and TCP.

use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};

use crate::events::RequestEvent;
use crate::runtime::{Delivered, Key, SlotRef};
use crate::streams::ByteStream;
use crate::{Error, ErrorCode, RequestId, Result, host};
#[cfg_attr(not(target_arch = "wasm32"), allow(unused_imports))]
use crate::host::Host as _;

/// An HTTP request: method and URL (http or https, its host in `network_hosts`), headers, body
/// and time limits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpRequest {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<Vec<u8>>,
    /// Total and idle milliseconds; the total is at most 30 minutes.
    pub timeout: Option<(u32, u32)>,
}

impl HttpRequest {
    pub fn new(method: impl Into<String>, url: impl Into<String>) -> Self {
        HttpRequest { method: method.into(), url: url.into(), headers: Vec::new(), body: None, timeout: None }
    }

    pub fn get(url: impl Into<String>) -> Self {
        Self::new("GET", url)
    }

    pub fn post(url: impl Into<String>) -> Self {
        Self::new("POST", url)
    }

    pub fn put(url: impl Into<String>) -> Self {
        Self::new("PUT", url)
    }

    pub fn delete(url: impl Into<String>) -> Self {
        Self::new("DELETE", url)
    }

    pub fn patch(url: impl Into<String>) -> Self {
        Self::new("PATCH", url)
    }

    pub fn head(url: impl Into<String>) -> Self {
        Self::new("HEAD", url)
    }

    pub fn header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }

    pub fn body(mut self, body: impl Into<Vec<u8>>) -> Self {
        self.body = Some(body.into());
        self
    }

    /// A JSON body with its `Content-Type`.
    pub fn json(self, value: &impl serde::Serialize) -> Self {
        self.header("Content-Type", "application/json").body(serde_json::to_vec(value).expect("serializable body"))
    }

    pub fn timeout(mut self, total_ms: u32, idle_ms: u32) -> Self {
        self.timeout = Some((total_ms, idle_ms));
        self
    }
}

/// A response: status and headers, with its body to read as it arrives.
pub struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Body,
}

impl Response {
    /// The request id of this response.
    pub fn request_id(&self) -> RequestId {
        self.body.request_id()
    }

    /// The first header named `name` (any case).
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }

    /// All header values named `name` (any case), in the order sent.
    pub fn headers_all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a str> + 'a {
        self.headers.iter().filter(move |(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
}

/// A response body as it arrives; dropping it before the end cancels the request.
pub struct Body {
    request: RequestId,
    slot: SlotRef,
    ended: bool,
}

impl Body {
    /// The request id of this transfer.
    pub fn request_id(&self) -> RequestId {
        self.request
    }

    /// Cancels the transfer now.
    pub fn cancel(mut self) {
        if !self.ended {
            self.ended = true;
            cancel(self.request);
        }
    }

    /// The next piece; `None` at the end, an error when the response broke off.
    pub async fn next(&mut self) -> Option<Result<Vec<u8>>> {
        std::future::poll_fn(|cx| self.poll_piece(cx)).await
    }

    /// The whole body.
    pub async fn bytes(mut self) -> Result<Vec<u8>> {
        let mut all = Vec::new();
        while let Some(piece) = self.next().await {
            all.extend(piece?);
        }
        Ok(all)
    }

    /// The whole body as UTF-8 text (invalid sequences replaced).
    pub async fn text(self) -> Result<String> {
        Ok(String::from_utf8_lossy(&self.bytes().await?).into_owned())
    }

    /// The whole body as JSON.
    pub async fn json<T: serde::de::DeserializeOwned>(self) -> Result<T> {
        let bytes = self.bytes().await?;
        serde_json::from_slice(&bytes).map_err(|e| Error::new(ErrorCode::Invalid, format!("the body is not the JSON expected: {e}")))
    }

    fn poll_piece(&mut self, cx: &mut Context<'_>) -> Poll<Option<Result<Vec<u8>>>> {
        if self.ended {
            return Poll::Ready(None);
        }
        let polled = self.slot.poll_take(cx, |e| match e {
            Delivered::Request(RequestEvent::HttpBody { data, .. }) => Some(Ok(Some(data.clone()))),
            Delivered::Request(RequestEvent::HttpEnd { result, .. }) => Some(result.clone().map(|()| None)),
            _ => None,
        });
        match polled {
            Poll::Ready(Some(Ok(Some(data)))) => Poll::Ready(Some(Ok(data))),
            Poll::Ready(Some(Err(error))) => {
                self.ended = true;
                Poll::Ready(Some(Err(error)))
            }
            Poll::Ready(_) => {
                self.ended = true;
                Poll::Ready(None)
            }
            Poll::Pending => Poll::Pending,
        }
    }
}

impl futures_core::Stream for Body {
    type Item = Result<Vec<u8>>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.poll_piece(cx)
    }
}

impl Drop for Body {
    fn drop(&mut self) {
        if !self.ended {
            host::with(|h| h.net_cancel(self.request));
        }
    }
}

/// An HTTP request waiting for its response head; dropping it before it resolves cancels it.
pub struct Fetch {
    body: Option<Body>,
}

impl Fetch {
    /// Capability `network`: starts `request` immediately so its id can be inspected or cancelled
    /// before awaiting its response head. Redirects are not followed.
    pub fn start(request: HttpRequest) -> Result<Self> {
        let id = host::with(|h| h.net_fetch(&request))?;
        let body = Body { request: id, slot: SlotRef::open(Key::Request(id)), ended: false };
        Ok(Fetch { body: Some(body) })
    }

    /// The request id of this transfer.
    pub fn id(&self) -> RequestId {
        self.body.as_ref().expect("Fetch already resolved").request
    }

    /// Cancels the request now.
    pub fn cancel(mut self) {
        if let Some(body) = self.body.take() {
            body.cancel();
        }
    }
}

impl Future for Fetch {
    type Output = Result<Response>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let polled = {
            let body = self.body.as_ref().expect("Fetch polled after completion");
            body.slot.poll_take(cx, |e| match e {
                Delivered::Request(RequestEvent::HttpHead { status, headers, .. }) => Some(Ok((*status, headers.clone()))),
                Delivered::Request(RequestEvent::HttpEnd { result: Err(error), .. }) => Some(Err(error.clone())),
                _ => None,
            })
        };
        match polled {
            Poll::Ready(Some(Ok((status, headers)))) => {
                let body = self.body.take().expect("Fetch already resolved");
                Poll::Ready(Ok(Response { status, headers, body }))
            }
            Poll::Ready(Some(Err(error))) => {
                if let Some(mut body) = self.body.take() {
                    body.ended = true;
                }
                Poll::Ready(Err(error))
            }
            Poll::Ready(None) => {
                if let Some(mut body) = self.body.take() {
                    body.ended = true;
                }
                Poll::Ready(Err(Error::new(ErrorCode::Failed, "the response ended before its head")))
            }
            Poll::Pending => Poll::Pending,
        }
    }
}

/// Capability `network`: sends `request`, resolving with the response once its head arrived.
/// Redirects are not followed.
pub async fn fetch(request: HttpRequest) -> Result<Response> {
    Fetch::start(request)?.await
}

/// Cancels an in-flight `net::fetch` request by its id.
pub fn cancel(request: RequestId) {
    host::with(|h| h.net_cancel(request));
}

/// Capability `network`: a TCP connection, with TLS checked against `host` when `tls`.
pub fn connect(host: &str, port: u16, tls: bool) -> Result<ByteStream> {
    crate::host::with(|h| h.net_connect(host, port, tls)).map(ByteStream::new)
}
