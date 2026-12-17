//! Local and SFTP files. Every operation is a request answered later; dropping
//! its future before it is done cancels it.

use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};

use crate::events::RequestEvent;
use crate::runtime::{Delivered, Key, SlotRef};
use crate::strings::FileKind;
use crate::{Error, ErrorCode, RequestId, Result, SessionId, host};
#[cfg_attr(not(target_arch = "wasm32"), allow(unused_imports))]
use crate::host::Host as _;

/// Where the files are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Location {
    /// This computer; capability `files`.
    Local,
    /// The SFTP of a connected SSH session; capability `sftp`.
    Sftp(SessionId),
}

/// A file or folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileStat {
    pub kind: FileKind,
    pub size: u64,
    pub modified_ms: Option<u64>,
    pub permissions: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirEntry {
    pub name: String,
    pub stat: FileStat,
}

/// What a files request produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileOutput {
    Done,
    Stat(FileStat),
    Entries(Vec<DirEntry>),
    Data(Vec<u8>),
}

/// A files request in progress.
pub struct FileRequest {
    id: RequestId,
    slot: SlotRef,
    done: bool,
}

impl FileRequest {
    fn start(id: Result<RequestId>) -> Result<Self> {
        let id = id?;
        Ok(FileRequest { id, slot: SlotRef::open(Key::Request(id)), done: false })
    }

    pub fn id(&self) -> RequestId {
        self.id
    }
}

impl Future for FileRequest {
    type Output = Result<FileOutput>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let polled = self.slot.poll_take(cx, |e| match e {
            Delivered::Request(RequestEvent::File { result, .. }) => Some(result.clone()),
            _ => None,
        });
        match polled {
            Poll::Ready(result) => {
                self.done = true;
                Poll::Ready(result.unwrap_or_else(|| Err(Error::new(ErrorCode::Failed, "the request ended without a result"))))
            }
            Poll::Pending => Poll::Pending,
        }
    }
}

impl Drop for FileRequest {
    fn drop(&mut self) {
        if !self.done {
            host::with(|h| h.files_cancel(self.id));
        }
    }
}

fn unexpected(output: FileOutput) -> Error {
    Error::new(ErrorCode::Failed, format!("unexpected result {output:?}"))
}

/// The entries of folder `path`.
pub async fn list(at: Location, path: &str) -> Result<Vec<DirEntry>> {
    match FileRequest::start(host::with(|h| h.files_list(&at, path)))?.await? {
        FileOutput::Entries(entries) => Ok(entries),
        other => Err(unexpected(other)),
    }
}

pub async fn stat(at: Location, path: &str) -> Result<FileStat> {
    match FileRequest::start(host::with(|h| h.files_stat(&at, path)))?.await? {
        FileOutput::Stat(stat) => Ok(stat),
        other => Err(unexpected(other)),
    }
}

/// At most `max` bytes from `offset`.
pub async fn read(at: Location, path: &str, offset: u64, max: u32) -> Result<Vec<u8>> {
    match FileRequest::start(host::with(|h| h.files_read(&at, path, offset, max)))?.await? {
        FileOutput::Data(data) => Ok(data),
        other => Err(unexpected(other)),
    }
}

/// Writes `data`, or appends it with `append`.
pub async fn write(at: Location, path: &str, data: &[u8], append: bool) -> Result<()> {
    FileRequest::start(host::with(|h| h.files_write(&at, path, data, append)))?.await.map(|_| ())
}

pub async fn mkdir(at: Location, path: &str) -> Result<()> {
    FileRequest::start(host::with(|h| h.files_mkdir(&at, path)))?.await.map(|_| ())
}

pub async fn rename(at: Location, from: &str, to: &str) -> Result<()> {
    FileRequest::start(host::with(|h| h.files_rename(&at, from, to)))?.await.map(|_| ())
}

pub async fn remove(at: Location, path: &str, recursive: bool) -> Result<()> {
    FileRequest::start(host::with(|h| h.files_remove(&at, path, recursive)))?.await.map(|_| ())
}

/// Copies a file between this computer and an SFTP server (capabilities of both ends).
pub fn transfer(from: Location, from_path: &str, to: Location, to_path: &str) -> Result<Transfer> {
    let request = FileRequest::start(host::with(|h| h.files_transfer(&from, from_path, &to, to_path)))?;
    Ok(Transfer { progress: request.slot.clone(), request })
}

/// A transfer: its progress, and the future of its end.
pub struct Transfer {
    progress: SlotRef,
    request: FileRequest,
}

/// Bytes transferred, and the total when known.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    pub done: u64,
    pub total: Option<u64>,
}

impl Transfer {
    /// The next progress report; `None` once the transfer ended (await the transfer for how).
    pub async fn progress(&mut self) -> Option<Progress> {
        let slot = &self.progress;
        std::future::poll_fn(|cx| {
            let found = slot.with(|s| {
                let found = s.take(|e| match e {
                    Delivered::Request(RequestEvent::TransferProgress { done, total, .. }) => Some(Progress { done: *done, total: *total }),
                    _ => None,
                });
                if found.is_none() && !s.done {
                    s.wait(cx.waker());
                }
                (found, s.done)
            });
            match found {
                (Some(progress), _) => Poll::Ready(Some(progress)),
                (None, true) => Poll::Ready(None),
                (None, false) => Poll::Pending,
            }
        })
        .await
    }
}

impl Future for Transfer {
    type Output = Result<()>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Result<()>> {
        Pin::new(&mut self.request).poll(cx).map(|r| r.map(|_| ()))
    }
}
