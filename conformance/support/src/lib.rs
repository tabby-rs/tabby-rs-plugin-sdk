//! What the conformance plugins share: how they run cases and report to the host's test.
//!
//! Each plugin declares a command `case`; its arguments are the name of a case as a JSON string.
//! A case ends with one log line the host's test waits for:
//!
//! - `ok <case>`: every check of the plugin passed;
//! - `fail <case>: <why>`: a check failed.
//!
//! Every plugin has the case `ping`, which only answers: the host's test runs it to wait until the
//! plugin took what was sent before.
//!
//! What only the host's test can judge (the context of a command, the values of the host's
//! backend, events received) the plugin writes as `seen <what>` lines.

use std::fmt::{Debug, Display};
use std::future::Future;

use tabby_plugin::Result;
use tabby_plugin::prelude::*;

/// What a check returns: `Err` says why it failed.
pub type Check = std::result::Result<(), String>;

/// Fails the check with a message unless `cond` holds.
#[macro_export]
macro_rules! ensure {
    ($cond:expr, $($why:tt)+) => {
        if !$cond {
            return Err(format!($($why)+));
        }
    };
}

/// Writes the outcome of `case`.
pub fn report(case: &str, outcome: Check) {
    match outcome {
        Ok(()) => log::info(format!("ok {case}")),
        Err(why) => log::error(format!("fail {case}: {why}")),
    }
}

/// Writes an observation for the host's test.
pub fn seen(what: impl Display) {
    log::info(format!("seen {what}"));
}

/// Runs a case to its end now.
pub fn run(case: &str, check: impl FnOnce() -> Check) {
    report(case, check());
}

/// Runs a case that waits for the host; it ends when the future does.
pub fn spawn_case(case: &str, check: impl Future<Output = Check> + 'static) {
    let case = case.to_string();
    spawn(async move { report(&case, check.await) });
}

/// The case named by the arguments of command `case`.
pub fn case_name(args: &Args) -> std::result::Result<String, String> {
    args.parse::<String>()
}

/// `result` failed with `code`.
pub fn expect_code<T: Debug>(what: &str, result: Result<T>, code: ErrorCode) -> Check {
    match result {
        Err(e) if e.code == code => Ok(()),
        other => Err(format!("{what}: expected {code}, got {other:?}")),
    }
}

/// Checks each `(what, result)` failed with `code`; reports all that did not.
pub fn expect_all(code: ErrorCode, results: Vec<(&str, Result<()>)>) -> Check {
    let wrong: Vec<String> = results.into_iter().filter_map(|(what, r)| expect_code(what, r, code.clone()).err()).collect();
    if wrong.is_empty() { Ok(()) } else { Err(wrong.join("; ")) }
}

/// Drops what a call returned, keeping only whether it failed and how.
pub fn unit<T>(result: Result<T>) -> Result<()> {
    result.map(|_| ())
}
