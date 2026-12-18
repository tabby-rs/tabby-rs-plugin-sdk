//! `tabby-plugin new <template> <dir>`: a plugin project from one of the SDK's templates.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use tabby_plugin_manifest::{MANIFEST_FILE, Manifest, RELEASED_API, valid_plugin_id};

include!(concat!(env!("OUT_DIR"), "/templates.rs"));

/// The template names.
pub fn names() -> Vec<&'static str> {
    TEMPLATES.iter().map(|(name, _)| *name).collect()
}

/// What a new project is called.
pub struct Names {
    /// The plugin id and crate name, `[a-z0-9-]`.
    pub id: String,
    /// The plugin name shown to users.
    pub name: String,
}

impl Names {
    /// Names from the id: `my-tool` → `My Tool`.
    pub fn from_id(id: &str) -> Self {
        Names { id: id.to_string(), name: id.split('-').map(capitalized).collect::<Vec<_>>().join(" ") }
    }
}

fn capitalized(word: &str) -> String {
    let mut chars = word.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

fn camel(id: &str) -> String {
    id.split('-').map(capitalized).collect()
}

/// The crate name of plugin id `id`: a package name may not start with a digit or be a Rust
/// keyword, while the plugin id may.
fn crate_name(id: &str) -> String {
    let mut name = id.to_string();
    if name.starts_with(|c: char| c.is_ascii_digit()) {
        name = format!("plugin-{name}");
    }
    if is_keyword(&name) {
        name = format!("{name}-plugin");
    }
    name
}

/// The type name of plugin id `id`: a Rust identifier, in camel case.
fn type_name(id: &str) -> String {
    let mut name = camel(id);
    if name.starts_with(|c: char| c.is_ascii_digit()) {
        name = format!("Plugin{name}");
    }
    if is_keyword(&name) {
        name = format!("{name}Plugin");
    }
    name
}

/// Rust keywords, which a package or type name may not be.
fn is_keyword(name: &str) -> bool {
    matches!(
        name,
        "abstract"
            | "as"
            | "async"
            | "await"
            | "become"
            | "box"
            | "break"
            | "const"
            | "continue"
            | "crate"
            | "do"
            | "dyn"
            | "else"
            | "enum"
            | "extern"
            | "false"
            | "final"
            | "fn"
            | "for"
            | "gen"
            | "if"
            | "impl"
            | "in"
            | "let"
            | "loop"
            | "macro"
            | "match"
            | "mod"
            | "move"
            | "mut"
            | "override"
            | "priv"
            | "pub"
            | "ref"
            | "return"
            | "self"
            | "Self"
            | "static"
            | "struct"
            | "super"
            | "trait"
            | "true"
            | "try"
            | "type"
            | "typeof"
            | "unsafe"
            | "unsized"
            | "use"
            | "virtual"
            | "where"
            | "while"
            | "yield"
    )
}

/// Writes a standalone plugin project; `sdk` selects a local SDK instead of registry versions.
pub fn create(template: &str, dir: &Path, names: &Names, sdk: Option<&Path>) -> Result<Vec<PathBuf>> {
    let Some((_, files)) = TEMPLATES.iter().find(|(name, _)| *name == template) else {
        bail!("no template {template:?}; templates: {}", names_list());
    };
    if !valid_plugin_id(&names.id) {
        bail!("the id {:?} must be of [a-z0-9-]", names.id);
    }
    if dir.exists() && dir.read_dir()?.next().is_some() {
        bail!("{} is not empty", dir.display());
    }
    let manifest = files.iter().find(|(path, _)| *path == MANIFEST_FILE).context("the template has no manifest")?.1;
    let original = Manifest::parse(manifest).map_err(anyhow::Error::msg)?;
    let crate_name = crate_name(&names.id);
    let type_name = type_name(&names.id);
    let replacements = [
        (original.id.clone(), names.id.clone()),
        (original.id.replace('-', "_"), crate_name.replace('-', "_")),
        (camel(&original.id), type_name),
    ];
    let sdk = sdk.map(local_sdk).transpose()?;
    std::fs::create_dir_all(dir)?;
    let sdk = sdk.as_deref().map(|sdk| relative_path(&dir.canonicalize()?, sdk)).transpose()?;
    let mut written = Vec::new();
    for (path, text) in files.iter() {
        let mut text = text.to_string();
        for (from, to) in &replacements {
            text = text.replace(from.as_str(), to);
        }
        if *path == MANIFEST_FILE {
            let escaped = toml::Value::String(names.name.clone());
            text = text.replace(&format!("name = {:?}\n", original.name), &format!("name = {escaped}\n"));
            // Registry versions are those of the released API: declare it.
            if sdk.is_none() {
                text = text.replace(&format!("api = {:?}\n", original.api), &format!("api = {:?}\n", released().1));
            }
            Manifest::parse(&text).map_err(anyhow::Error::msg)?;
        } else if *path == "Cargo.toml" {
            // The package name is the crate name, not the plugin id: no leading digit, no keyword.
            text = text.replace(&format!("name = {:?}\n", names.id), &format!("name = {crate_name:?}\n"));
            text = standalone(&text, sdk.as_deref());
        }
        let target = dir.join(path);
        std::fs::create_dir_all(target.parent().context("parent")?)?;
        std::fs::write(&target, text).with_context(|| format!("writing {}", target.display()))?;
        written.push(target);
    }
    Ok(written)
}

fn local_sdk(path: &Path) -> Result<PathBuf> {
    let dir = path.canonicalize().with_context(|| format!("opening SDK folder {}", path.display()))?;
    for name in ["tabby-plugin", "tabby-plugin-test"] {
        if !dir.join("crates").join(name).join("Cargo.toml").is_file() {
            bail!("{} is not an SDK folder: missing crates/{name}/Cargo.toml", path.display());
        }
    }
    Ok(dir)
}

fn relative_path(from: &Path, to: &Path) -> Result<PathBuf> {
    for ancestor in from.ancestors().filter(|p| p.has_root()) {
        if let Ok(rest) = to.strip_prefix(ancestor) {
            let mut relative = PathBuf::new();
            for _ in ancestor.components().count()..from.components().count() {
                relative.push("..");
            }
            relative.push(rest);
            return Ok(relative);
        }
    }
    bail!("the SDK and the project must be on the same volume to use a relative dependency")
}

fn names_list() -> String {
    names().join(", ")
}

/// The SDK version a project without a local SDK depends on and the `api` it declares: those of
/// [`RELEASED_API`], the API whose SDK is published (this SDK's may not be yet).
fn released() -> (String, String) {
    let (major, minor) = RELEASED_API;
    (format!("{major}.{minor}.0"), format!("{major}.{minor}"))
}

/// The template's `Cargo.toml` (a member of the SDK workspace) as a project of its own.
fn standalone(text: &str, sdk: Option<&Path>) -> String {
    let mut out = String::new();
    for line in text.lines() {
        match line.split_once(".workspace = true") {
            Some((name, "")) if name.starts_with("tabby-plugin") => {
                if let Some(sdk) = sdk {
                    let version = env!("CARGO_PKG_VERSION");
                    let path = sdk.join("crates").join(name);
                    let path = toml::Value::String(path.to_string_lossy().replace(std::path::MAIN_SEPARATOR, "/"));
                    out.push_str(&format!("{name} = {{ version = \"{version}\", path = {path} }}\n"));
                } else {
                    out.push_str(&format!("{name} = \"{}\"\n", released().0));
                }
            }
            _ => {
                out.push_str(line);
                out.push('\n');
            }
        }
    }
    out.push_str(
        "\n# Small components.\n[profile.release]\nopt-level = \"s\"\nlto = true\nstrip = true\ncodegen-units = 1\n\n# A project of its own.\n[workspace]\n",
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_template_has_a_manifest_and_a_crate() {
        assert_eq!(names(), ["command", "http-endpoint", "middleware", "panel", "session-type"]);
        for (name, files) in TEMPLATES {
            for needed in ["Cargo.toml", MANIFEST_FILE, "src/lib.rs"] {
                assert!(files.iter().any(|(path, _)| *path == needed), "{name} lacks {needed}");
            }
        }
    }

    #[test]
    fn creates_a_renamed_standalone_project() {
        let dir = std::env::temp_dir().join(format!("tabby-plugin-new-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let written = create("command", &dir, &Names::from_id("my-tool"), None).unwrap();
        assert!(written.contains(&dir.join("src/lib.rs")));
        let manifest = Manifest::read(&dir).unwrap();
        assert_eq!((manifest.id.as_str(), manifest.name.as_str()), ("my-tool", "My Tool"));
        // Registry versions: the released SDK and its API.
        let (version, api) = released();
        assert_eq!(manifest.api, api);
        let cargo = std::fs::read_to_string(dir.join("Cargo.toml")).unwrap();
        assert!(cargo.contains("name = \"my-tool\""), "{cargo}");
        assert!(cargo.contains(&format!("tabby-plugin = {version:?}")), "{cargo}");
        assert!(!cargo.contains("path ="), "{cargo}");
        assert!(cargo.ends_with("[workspace]\n"), "{cargo}");
        let source = std::fs::read_to_string(dir.join("src/lib.rs")).unwrap();
        assert!(source.contains("MyTool"), "{source}");
        assert!(create("command", &dir, &Names::from_id("my-tool"), None).is_err(), "not empty");
        assert!(create("nope", &dir.join("x"), &Names::from_id("x"), None).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn leading_digits_and_keywords_get_buildable_names() {
        let dir = std::env::temp_dir().join(format!("tabby-plugin-names-{}", std::process::id()));
        for (id, crate_name, lib_name, type_name) in [
            ("2fa-tools", "plugin-2fa-tools", "plugin_2fa_tools", "Plugin2faTools"),
            ("self", "self-plugin", "self_plugin", "SelfPlugin"),
        ] {
            let project = dir.join(id);
            let _ = std::fs::remove_dir_all(&project);
            create("command", &project, &Names::from_id(id), None).unwrap();
            // The plugin id stays as asked; the crate and type names are legal Rust.
            assert_eq!(Manifest::read(&project).unwrap().id, id);
            let cargo = std::fs::read_to_string(project.join("Cargo.toml")).unwrap();
            assert!(cargo.contains(&format!("name = {crate_name:?}")), "{cargo}");
            let tests = std::fs::read_to_string(project.join("tests/plugin.rs")).unwrap();
            assert!(tests.contains(&format!("use {lib_name}::")), "{tests}");
            let source = std::fs::read_to_string(project.join("src/lib.rs")).unwrap();
            assert!(source.contains(&format!("pub struct {type_name};")), "{source}");
            assert!(source.contains(&format!("impl Plugin for {type_name}")), "{source}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn validates_sdk_and_escapes_plugin_name() {
        let dir = std::env::temp_dir().join(format!("tabby-plugin-name-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir(&dir).unwrap();
        let project = dir.join("project");
        let names = Names { id: "x".into(), name: "A \"B\"\nNext".into() };
        assert!(create("command", &project, &names, Some(&dir)).is_err());
        assert!(!project.exists());
        for name in ["tabby-plugin", "tabby-plugin-test"] {
            let path = dir.join("crates").join(name);
            std::fs::create_dir_all(&path).unwrap();
            std::fs::write(path.join("Cargo.toml"), "").unwrap();
        }
        create("command", &project, &names, Some(&dir)).unwrap();
        assert_eq!(Manifest::read(&project).unwrap().name, names.name);
        // A local SDK: its version and API.
        let (major, minor) = tabby_plugin_manifest::API_VERSION;
        assert_eq!(Manifest::read(&project).unwrap().api, format!("{major}.{minor}"));
        let cargo = std::fs::read_to_string(project.join("Cargo.toml")).unwrap();
        assert!(cargo.contains("path = \"../crates/tabby-plugin\""), "{cargo}");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
