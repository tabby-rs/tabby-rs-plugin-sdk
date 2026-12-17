//! Conformance of the settings (`plugin-api.md` 2.1). Cases (command `case`):
//!
//! - `get`: writes the settings as `seen settings <json>`; the typed struct reads the same
//! - `set`: replaces them; secrets and the user's `folder` are kept out of the plugin's hands
//! - `set-invalid`: values TOML cannot hold are refused with `invalid`
//! - `mounts`: the chosen folder is `/folders/folder` (read and written), the chosen file
//!   `/files/file/<name>`
//! - `busy`: writes `seen busy` and keeps the plugin busy for 300 ms
//! - `secrets`: written, read, deleted; keys and sizes checked; `secret-locked`: the user does not
//!   unlock the vault; `secret-limit`: the host keeps no more
//!
//! `settings-changed` writes `seen settings-changed <json>`.

use serde_json::{Value, json};
use tabby_conformance::{Check, case_name, ensure, expect_code, report, run, seen, spawn_case};
use tabby_plugin::prelude::*;

#[derive(Settings, Default)]
struct Config {
    greeting: String,
    count: f64,
    loud: bool,
    mode: String,
    tags: Vec<String>,
}

#[derive(Default)]
pub struct ConfigPlugin;

fn get() -> Check {
    let all = config::settings_json();
    seen(format!("settings {}", Value::Object(all.clone())));
    let typed = Config::load();
    ensure!(all.get("greeting") == Some(&json!(typed.greeting)), "greeting {:?} read as {:?}", all.get("greeting"), typed.greeting);
    ensure!(all.get("count").and_then(Value::as_f64) == Some(typed.count), "count {:?} read as {}", all.get("count"), typed.count);
    ensure!(all.get("loud") == Some(&json!(typed.loud)), "loud {:?} read as {}", all.get("loud"), typed.loud);
    ensure!(all.get("mode") == Some(&json!(typed.mode)), "mode {:?} read as {:?}", all.get("mode"), typed.mode);
    ensure!(all.get("tags") == Some(&json!(typed.tags)), "tags {:?} read as {:?}", all.get("tags"), typed.tags);
    ensure!(!all.contains_key("token"), "the secret is in the settings");
    Ok(())
}

fn set() -> Check {
    let before = config::settings_json();
    let mut values = before.clone();
    values.insert("greeting".into(), json!("own"));
    values.insert("token".into(), json!("leaked"));
    values.insert("folder".into(), json!("/elsewhere"));
    config::set_settings_json(&values).map_err(|e| format!("set-settings: {e}"))?;
    let after = config::settings_json();
    ensure!(after.get("greeting") == Some(&json!("own")), "greeting is {:?}", after.get("greeting"));
    ensure!(!after.contains_key("token"), "the secret went into the settings");
    ensure!(after.get("folder") == before.get("folder"), "folder changed from {:?} to {:?}", before.get("folder"), after.get("folder"));
    // The typed struct writes its fields, keeping the others.
    let mut typed = Config::load();
    typed.count = 7.0;
    typed.save().map_err(|e| format!("save: {e}"))?;
    let saved = config::settings_json();
    ensure!(saved.get("count").and_then(Value::as_f64) == Some(7.0), "count is {:?}", saved.get("count"));
    ensure!(saved.get("greeting") == Some(&json!("own")), "greeting is {:?}", saved.get("greeting"));
    Ok(())
}

fn set_invalid() -> Check {
    let mut values = config::settings_json();
    values.insert("greeting".into(), Value::Null);
    expect_code("set-settings with null", config::set_settings_json(&values), ErrorCode::Invalid)?;
    ensure!(config::settings_json().get("greeting") != Some(&Value::Null), "the null was kept");
    Ok(())
}

fn mounts() -> Check {
    let folder = config::folder("folder").ok_or("no /folders/folder")?;
    let inside = std::fs::read_to_string(folder.join("inside.txt")).map_err(|e| format!("reading the folder: {e}"))?;
    ensure!(inside == "folder", "the folder holds {inside:?}");
    std::fs::write(folder.join("written.txt"), "plugin").map_err(|e| format!("writing the folder: {e}"))?;
    let file = config::file("file").ok_or("no /files/file")?;
    let text = std::fs::read_to_string(&file).map_err(|e| format!("reading the file: {e}"))?;
    ensure!(text == "file", "the file holds {text:?}");
    seen(format!("mounts {} {}", folder.display(), file.display()));
    ensure!(std::fs::read_dir("/folders/missing").is_err(), "a setting without a folder is mounted");
    Ok(())
}

async fn secrets() -> Check {
    ensure!(config::secret("api.token").await.map_err(|e| format!("get: {e}"))?.is_none(), "a secret before any was set");
    config::set_secret("api.token", Some("s1")).await.map_err(|e| format!("set: {e}"))?;
    let read = config::secret("api.token").await.map_err(|e| format!("get: {e}"))?;
    ensure!(read.as_deref() == Some("s1"), "read {read:?}");
    // The secret setting shares the namespace.
    let token = config::secret("token").await.map_err(|e| format!("get token: {e}"))?;
    seen(format!("secret token {token:?}"));
    config::set_secret("api.token", None).await.map_err(|e| format!("delete: {e}"))?;
    ensure!(config::secret("api.token").await.map_err(|e| format!("get: {e}"))?.is_none(), "deleted secret still there");
    expect_code("key with capitals", config::secret("Token").await, ErrorCode::Invalid)?;
    expect_code("key of 65", config::secret(&"k".repeat(65)).await, ErrorCode::Invalid)?;
    expect_code("value over 64 KiB", config::set_secret("big", Some(&"x".repeat((64 << 10) + 1))).await, ErrorCode::Limit)?;
    config::set_secret("big", Some(&"x".repeat(64 << 10))).await.map_err(|e| format!("set 64 KiB: {e}"))?;
    Ok(())
}

#[tabby_plugin::plugin]
impl Plugin for ConfigPlugin {
    fn run_command(&'static self, _id: &str, args: Args, _context: CommandContext) -> Result<(), String> {
        let case = case_name(&args)?;
        match case.as_str() {
            "get" => run(&case, get),
            "set" => run(&case, set),
            "set-invalid" => run(&case, set_invalid),
            "mounts" => run(&case, mounts),
            "busy" => {
                seen("busy");
                let start = std::time::Instant::now();
                while start.elapsed() < std::time::Duration::from_millis(300) {}
                report(&case, Ok(()))
            }
            "secrets" => spawn_case(&case, secrets()),
            "secret-locked" => spawn_case(&case, async { expect_code("locked vault", config::secret("x").await, ErrorCode::Locked) }),
            "secret-limit" => spawn_case(&case, async { expect_code("one more secret", config::set_secret("more", Some("x")).await, ErrorCode::Limit) }),
            "ping" => report(&case, Ok(())),
            other => report(other, Err("unknown case".into())),
        }
        Ok(())
    }

    fn on_settings_changed(&'static self) {
        seen(format!("settings-changed {}", Value::Object(config::settings_json())));
    }
}
