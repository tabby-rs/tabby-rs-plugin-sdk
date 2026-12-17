//! Serial ports.

use crate::streams::ByteStream;
use crate::strings::{FlowControl, Parity};
use crate::{Result, host};
#[cfg_attr(not(target_arch = "wasm32"), allow(unused_imports))]
use crate::host::Host as _;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortInfo {
    pub name: String,
    pub description: Option<String>,
    pub usb_vid: Option<u16>,
    pub usb_pid: Option<u16>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SerialOptions {
    pub baud: u32,
    pub data_bits: u8,
    pub parity: Parity,
    pub stop_bits: u8,
    pub flow: FlowControl,
}

impl SerialOptions {
    /// `baud` with 8 data bits, no parity, 1 stop bit, no flow control.
    pub fn new(baud: u32) -> Self {
        SerialOptions { baud, data_bits: 8, parity: Parity::None, stop_bits: 1, flow: FlowControl::None }
    }
}

/// Capability `serial`.
pub fn list_ports() -> Result<Vec<PortInfo>> {
    host::with(|h| h.serial_list_ports())
}

/// Capability `serial`: opens a port as a stream.
pub fn open(port: &str, options: &SerialOptions) -> Result<ByteStream> {
    host::with(|h| h.serial_open(port, options)).map(ByteStream::new)
}
