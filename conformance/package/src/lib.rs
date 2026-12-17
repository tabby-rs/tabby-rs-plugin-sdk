//! Conformance of the plugin package (`plugin-api.md` 1.1–1.3, 12.4): `lifecycle` and the
//! commands the host's test runs to crash the plugin. Cases (command `case`):
//!
//! - `ping`: answers; the host's test watches when the plugin starts
//! - `trap`: panics, which traps
//! - `timeout`: runs past the call limit
//! - `memory`: allocates more than `memory_mib`
//! - `busy`: runs 300 ms, while the host's test sends more events than may wait

use std::time::{Duration, Instant};

use tabby_conformance::{case_name, report, seen};
use tabby_plugin::prelude::*;

#[derive(Default)]
pub struct Package;

#[tabby_plugin::plugin]
impl Plugin for Package {
    fn start(&'static self) {
        seen("start");
    }

    fn stop(&'static self) {
        seen("stop");
    }

    fn run_command(&'static self, id: &str, args: Args, _context: CommandContext) -> Result<(), String> {
        if id == "other" {
            seen("other");
            return Ok(());
        }
        let case = case_name(&args)?;
        match case.as_str() {
            "ping" => report(&case, Ok(())),
            "trap" => panic!("conformance trap"),
            "timeout" => {
                let mut n = 0u64;
                loop {
                    n = std::hint::black_box(n.wrapping_add(1));
                }
            }
            "memory" => {
                let big = vec![1u8; 32 << 20];
                report(&case, Err(format!("allocated {} bytes over the limit", std::hint::black_box(big).len())));
            }
            "busy" => {
                let start = Instant::now();
                while start.elapsed() < Duration::from_millis(300) {
                    std::hint::black_box(());
                }
                report(&case, Ok(()));
            }
            other => return Err(format!("unknown case {other}")),
        }
        Ok(())
    }

    fn on_theme_changed(&'static self) {
        seen("theme-changed");
    }
}
