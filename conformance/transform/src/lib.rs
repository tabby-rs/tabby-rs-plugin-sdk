//! Conformance of the activation of middleware (`plugin-api.md` 1.3, 5.6): the plugin exports
//! only `output-transform`, and writes `seen start` when it starts.

use tabby_conformance::seen;
use tabby_plugin::prelude::*;

#[derive(Default)]
pub struct Transform;

#[tabby_plugin::plugin]
impl Plugin for Transform {
    fn start(&'static self) {
        seen("start");
    }

    fn transform_output(&'static self, _session: SessionId, data: Vec<u8>) -> Vec<u8> {
        data
    }
}
