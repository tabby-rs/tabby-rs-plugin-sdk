//! The templates and examples build to wasm32-wasip2 components that export only the interfaces
//! of the methods they implement, import only the host functions they call, and pass `check`;
//! a project made with `tabby-plugin new` builds, checks and packs. The builds use the default
//! toolchain (`cargo` on the PATH).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

use tabby_plugin_cli::check;
use tabby_plugin_cli::component::ComponentInfo;
use tabby_plugin_cli::project::{Project, TARGET};

fn sdk() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap()
}

fn target_dir() -> PathBuf {
    Path::new(env!("CARGO_TARGET_TMPDIR")).join("wasm")
}

/// `cargo build --target wasm32-wasip2 --release` with the default toolchain.
fn build(manifest: &Path, packages: &[&str]) {
    let mut cargo = Command::new("cargo");
    cargo.env("RUSTUP_TOOLCHAIN", "1.95.0").env("CARGO_TARGET_DIR", target_dir());
    cargo.args(["build", "--release", "--target", TARGET, "--manifest-path"]).arg(manifest);
    for package in packages {
        cargo.args(["-p", package]);
    }
    let status = cargo.status().expect("cargo runs");
    assert!(status.success(), "building {packages:?} failed");
}

fn component(crate_name: &str) -> PathBuf {
    target_dir().join(TARGET).join("release").join(format!("{}.wasm", crate_name.replace('-', "_")))
}

fn set(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|s| s.to_string()).collect()
}

#[test]
fn examples_export_what_they_implement() {
    let plugins: &[(&str, &str, &[&str])] = &[
        ("examples/run-and-notify", "run-and-notify", &["commands", "request-events"]),
        ("examples/settings", "example-settings", &["commands", "config-events", "request-events"]),
        ("examples/ui", "example-ui", &["commands", "panels", "request-events"]),
        ("examples/sessions", "example-sessions", &["commands", "request-events", "session-events"]),
        ("examples/terminal", "example-terminal", &["commands", "request-events", "terminal-events"]),
        ("examples/profiles", "example-profiles", &["commands", "lifecycle", "profile-provider", "request-events"]),
        ("examples/session-type", "example-session-type", &["request-events", "session-types"]),
        ("examples/process", "example-process", &["commands", "request-events"]),
        ("examples/files", "example-files", &["commands", "request-events"]),
        ("examples/network", "example-network", &["commands", "request-events", "server-events"]),
        ("examples/data", "example-data", &["commands", "request-events", "session-events"]),
        ("examples/i18n", "example-i18n", &["commands", "request-events"]),
    ];
    let names: Vec<&str> = plugins.iter().map(|(_, name, _)| *name).collect();
    build(&sdk().join("Cargo.toml"), &names);
    for (dir, name, exports) in plugins {
        let wasm = component(name);
        let info = ComponentInfo::read(&wasm).unwrap();
        assert_eq!(info.exports, set(exports), "{name}");
        assert!(info.foreign.is_empty(), "{name}: {:?}", info.foreign);
        let project = Project::open(&sdk().join(dir)).unwrap();
        let report = check::check(&project, Some(&wasm)).unwrap();
        assert!(report.errors.is_empty(), "{name}: {:?}", report.errors);
        assert!(report.warnings.is_empty(), "{name}: {:?}", report.warnings);
    }
}

#[test]
fn a_new_project_builds_checks_and_packs() {
    let work = Path::new(env!("CARGO_TARGET_TMPDIR")).join("new-project");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();
    let cli = env!("CARGO_BIN_EXE_tabby-plugin");
    for template in tabby_plugin_cli::new::names() {
        let name = format!("my-{template}");
        let dir = work.join(&name);
        let run = |args: &[&str]| {
            let output = Command::new(cli).args(args).current_dir(&dir).output().unwrap();
            let text = format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
            assert!(output.status.success(), "tabby-plugin {args:?}: {text}");
            text
        };
        let output = Command::new(cli).args(["new", template]).arg(&dir).arg("--sdk").arg(sdk()).output().unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));

        build(&dir.join("Cargo.toml"), &[]);
        let wasm = component(&name);
        assert!(wasm.is_file());
        let wasm = wasm.to_string_lossy().into_owned();

        // The project's mock-host tests pass as generated.
        let tested = Command::new("cargo")
            .args(["test", "--manifest-path"])
            .arg(dir.join("Cargo.toml"))
            .env("RUSTUP_TOOLCHAIN", "1.95.0")
            .env("CARGO_TARGET_DIR", target_dir().join("new-project-tests"))
            .output()
            .unwrap();
        assert!(tested.status.success(), "{}", String::from_utf8_lossy(&tested.stderr));

        if template == "panel" {
            run(&["i18n", "--lang", "zh-CN"]);
            let pot = std::fs::read_to_string(dir.join("locales/messages.pot")).unwrap();
            assert!(pot.contains("msgid \"No sessions\""), "{pot}");
            let po = std::fs::read_to_string(dir.join("locales/zh-CN.po")).unwrap();
            assert!(po.contains("msgid \"No sessions\""), "{po}");
            assert!(po.contains("msgid \"A sidebar listing the open sessions\""), "{po}");
        }
        if template == "command" {
            // `build` builds the crate and copies the component to the manifest's wasm, once.
            let build = || {
                let output = Command::new(cli)
                    .arg("build")
                    .current_dir(&dir)
                    .env("RUSTUP_TOOLCHAIN", "1.95.0")
                    .env("CARGO_TARGET_DIR", target_dir())
                    .output()
                    .unwrap();
                assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
                String::from_utf8(output.stdout).unwrap()
            };
            let printed = build();
            assert!(printed.trim_end().ends_with(&format!("-> {}", Path::new(".").join("plugin.wasm").display())), "{printed}");
            assert_eq!(std::fs::read(dir.join("plugin.wasm")).unwrap(), std::fs::read(&wasm).unwrap());
            assert!(build().trim_end().ends_with(": up to date"));
            let checked = run(&["check", "--wasm", "plugin.wasm"]);
            assert!(checked.contains(&format!("{name} 0.1.0: ok")), "{checked}");
        }
        let checked = run(&["check", "--wasm", &wasm]);
        assert!(checked.contains(&format!("{name} 0.1.0: ok")), "{checked}");
        let packed = run(&["pack", "--wasm", &wasm]);
        assert!(packed.contains(&format!("{name}-0.1.0.tar.gz")), "{packed}");
        assert!(dir.join(format!("dist/{name}-0.1.0.tar.gz")).is_file());
        if template == "command" {
            let info = ComponentInfo::read(Path::new(&wasm)).unwrap();
            assert_eq!(info.imports["ui"], set(&["clipboard-read", "notify"]));
            assert_eq!(info.imports["terminal"], set(&["write"]));
            assert!(!info.imports.contains_key("net"));
        }
    }
    std::fs::remove_dir_all(&work).unwrap();
}

#[test]
fn settings_diagnostics_report_the_type_or_manifest_error() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("settings-diagnostics");
    let _ = std::fs::remove_dir_all(&dir);
    let output = Command::new(env!("CARGO_BIN_EXE_tabby-plugin"))
        .args(["new", "middleware"]).arg(&dir).arg("--sdk").arg(sdk()).output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));

    let manifest = dir.join("plugin.toml");
    let contents = std::fs::read_to_string(&manifest).unwrap();
    let check = || {
        let output = Command::new("cargo").args(["check", "--manifest-path"])
            .arg(dir.join("Cargo.toml"))
            .env("RUSTUP_TOOLCHAIN", "1.95.0")
            .env("CARGO_TARGET_DIR", target_dir().join("new-project-tests"))
            .output().unwrap();
        assert!(!output.status.success());
        String::from_utf8(output.stderr).unwrap()
    };

    let wrong_type = contents.replace("type = \"string\"", "type = \"bool\"").replace("default = \"error\"", "default = true");
    assert_ne!(contents, wrong_type);
    std::fs::write(&manifest, wrong_type).unwrap();
    let error = check();
    assert!(error.contains("SettingValueFor<bool>"), "{error}");

    std::fs::write(&manifest, contents.replace("activate =", "activatee =")).unwrap();
    let error = check();
    assert_eq!(error.matches("unknown field `activatee`").count(), 1, "{error}");
    assert!(!error.contains("error[E0599]"), "{error}");
    std::fs::remove_dir_all(dir).unwrap();
}
