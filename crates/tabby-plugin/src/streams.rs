//! Streams of processes, SSH exec channels, TCP connections and serial ports
//!.

use std::pin::Pin;
use std::task::{Context, Poll};

use crate::events::RequestEvent;
use crate::runtime::{Delivered, Key, SlotRef};
use crate::{Error, Result, SessionId, StreamId, host};
#[cfg_attr(not(target_arch = "wasm32"), allow(unused_imports))]
use crate::host::Host as _;

/// Which output data comes from; sockets and serial ports have only `Stdout`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StreamChannel {
    Stdout,
    Stderr,
}

/// How a stream ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamEnd {
    Closed,
    /// The exit code; none when a signal ended the process.
    Exited(Option<i32>),
    Failed(Error),
}

/// Data read from a stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamChunk {
    pub channel: StreamChannel,
    pub data: Vec<u8>,
}

/// What [`ByteStream::output`] collected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Output {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub end: StreamEnd,
}

/// A process, SSH exec channel, TCP connection or serial port. Dropping it closes it (ends the
/// process), unless it was [`pipe`](ByteStream::pipe)d to a session.
pub struct ByteStream {
    id: StreamId,
    slot: SlotRef,
    end: Option<StreamEnd>,
    open: bool,
}

/// Writes to stream `stream`; fails with `full` while its buffer is full (see
/// [`ByteStream::write`]).
pub fn write(stream: StreamId, data: impl AsRef<[u8]>) -> Result<()> {
    host::with(|h| h.streams_write(stream, data.as_ref()))
}

/// Closes stream `stream` (ends the process) without the [`ByteStream`] handle: for a session
/// type whose reading task owns the stream.
pub fn close(stream: StreamId) {
    host::with(|h| h.streams_close(stream));
}

/// Closes the input end of stream `stream`.
pub fn close_input(stream: StreamId) {
    host::with(|h| h.streams_close_input(stream));
}

impl ByteStream {
    pub(crate) fn new(id: StreamId) -> Self {
        ByteStream { id, slot: SlotRef::open(Key::Stream(id)), end: None, open: true }
    }

    pub fn id(&self) -> StreamId {
        self.id
    }

    /// The next data; `None` once the stream ended ([`end`](Self::end) says how).
    pub async fn next(&mut self) -> Option<StreamChunk> {
        std::future::poll_fn(|cx| self.poll_chunk(cx)).await
    }

    /// How the stream ended, once [`next`](Self::next) returned `None`.
    pub fn end(&self) -> Option<&StreamEnd> {
        self.end.as_ref()
    }

    /// Everything until the stream ends.
    pub async fn output(mut self) -> Output {
        let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
        while let Some(chunk) = self.next().await {
            match chunk.channel {
                StreamChannel::Stdout => stdout.extend(chunk.data),
                StreamChannel::Stderr => stderr.extend(chunk.data),
            }
        }
        let end = self.end.clone().unwrap_or(StreamEnd::Closed);
        Output { stdout, stderr, end }
    }

    /// Writes to the process's input, the socket or the port; fails with `full` when the buffer
    /// is (see [`write`](Self::write)).
    pub fn try_write(&self, data: impl AsRef<[u8]>) -> Result<()> {
        host::with(|h| h.streams_write(self.id, data.as_ref()))
    }

    /// Writes, waiting while the buffer is full.
    pub async fn write(&self, data: impl AsRef<[u8]>) -> Result<()> {
        let data = data.as_ref();
        crate::runtime::write_when_writable(Key::Stream(self.id), || self.try_write(data)).await
    }

    /// Closes the input end (end of file for the process).
    pub fn close_input(&self) {
        host::with(|h| h.streams_close_input(self.id))
    }

    /// Changes the pseudo terminal's size of a process started with one.
    pub fn resize(&self, columns: u32, rows: u32) -> Result<()> {
        host::with(|h| h.process_resize(self.id, columns, rows))
    }

    /// Joins the stream to a session of the plugin's session types: output to the terminal,
    /// input and size to the stream; the session ends with the stream.
    pub fn pipe(mut self, session: SessionId) -> Result<()> {
        host::with(|h| h.process_pipe(self.id, session))?;
        self.open = false;
        Ok(())
    }

    /// Closes the stream, ending the process.
    pub fn close(mut self) {
        self.close_now();
    }

    fn close_now(&mut self) {
        if std::mem::take(&mut self.open) {
            crate::host::try_with(|h| h.streams_close(self.id));
        }
    }

    fn poll_chunk(&mut self, cx: &mut Context<'_>) -> Poll<Option<StreamChunk>> {
        let mut end = None;
        let polled = self.slot.poll_take(cx, |e| match e {
            Delivered::Request(RequestEvent::StreamData { channel, data, .. }) => Some(Some(StreamChunk { channel: *channel, data: data.clone() })),
            Delivered::Request(RequestEvent::StreamEnd { end: e, .. }) => {
                end = Some(e.clone());
                Some(None)
            }
            _ => None,
        });
        if let Some(e) = end {
            self.end = Some(e);
            self.open = false;
        }
        match polled {
            Poll::Ready(Some(Some(chunk))) => Poll::Ready(Some(chunk)),
            Poll::Ready(_) => Poll::Ready(None),
            Poll::Pending => Poll::Pending,
        }
    }
}

impl futures_core::Stream for ByteStream {
    type Item = StreamChunk;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<StreamChunk>> {
        self.poll_chunk(cx)
    }
}

impl Drop for ByteStream {
    fn drop(&mut self) {
        self.close_now();
    }
}
