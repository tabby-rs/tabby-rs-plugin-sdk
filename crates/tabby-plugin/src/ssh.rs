//! SSH exec and port forwards on connected SSH sessions.

use crate::events::RequestEvent;
use crate::process::ProcessSpec;
use crate::runtime::Delivered;
use crate::streams::ByteStream;
use crate::strings::ForwardKind;
use crate::{Result, SessionId, host};
#[cfg_attr(not(target_arch = "wasm32"), allow(unused_imports))]
use crate::host::Host as _;

/// An SSH port forward.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Forward {
    pub kind: ForwardKind,
    pub bind_host: String,
    /// 0 picks a free port; the result has the port bound.
    pub bind_port: u16,
    pub target_host: String,
    pub target_port: u16,
}

impl Forward {
    /// A local forward from `127.0.0.1:<bind_port>` to `target_host:target_port`.
    pub fn local(bind_port: u16, target_host: impl Into<String>, target_port: u16) -> Self {
        Forward { kind: ForwardKind::Local, bind_host: "127.0.0.1".into(), bind_port, target_host: target_host.into(), target_port }
    }
}

/// Capability `ssh-exec`: runs a program of `ssh_programs` on the session's server through an
/// exec channel (no `env`, `cwd`).
pub fn exec(session: SessionId, spec: &ProcessSpec) -> Result<ByteStream> {
    host::with(|h| h.ssh_exec(session, spec)).map(ByteStream::new)
}

/// Capability `ssh-forward`: the connection's forwards, the profile's included.
pub fn forwards(session: SessionId) -> Result<Vec<Forward>> {
    host::with(|h| h.ssh_forwards(session))
}

/// Capability `ssh-forward`: adds a forward until the connection ends; returns it with the port
/// bound.
pub async fn forward_add(session: SessionId, forward: &Forward) -> Result<Forward> {
    let id = host::with(|h| h.ssh_forward_add(session, forward))?;
    crate::ui::result_of(id, |e: &Delivered| match e {
        Delivered::Request(RequestEvent::Forward { result, .. }) => Some(result.clone()),
        _ => None,
    })
    .await
}

/// Capability `ssh-forward`.
pub fn forward_remove(session: SessionId, forward: &Forward) -> Result<()> {
    host::with(|h| h.ssh_forward_remove(session, forward))
}
