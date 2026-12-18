//! `tabby-plugin check`: the manifest, the component's exports and imports against it, and the
//! translations.

use std::collections::BTreeSet;
use std::path::Path;

use anyhow::Result;
use tabby_plugin_manifest::catalog::{self, CAPABILITIES_WITHOUT_FUNCTIONS};
use tabby_plugin_manifest::Manifest;
use tabby_plugin_manifest::{EventGroup, EventKind};

use crate::component::ComponentInfo;
use crate::i18n;
use crate::project::Project;

/// What a check found: errors make the plugin unusable, warnings are worth a look.
#[derive(Debug, Default)]
pub struct Report {
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
}

pub fn check(project: &Project, wasm: Option<&Path>) -> Result<Report> {
    let mut report = check_manifest(project)?;
    check_component_file(project, wasm, &mut report);
    Ok(report)
}

/// The checks of [`check`] on an unpacked package: the component is the manifest's `wasm` in it,
/// and the translations are checked as [`i18n::check_package`] does (a package has no sources).
pub fn check_package(project: &Project) -> Result<Report> {
    let mut report = manifest_report(project, i18n::check_package(&project.dir, &project.manifest)?);
    let wasm = project.manifest.wasm.as_ref().map(|wasm| project.dir.join(wasm));
    check_component_file(project, wasm.as_deref(), &mut report);
    Ok(report)
}

fn check_component_file(project: &Project, wasm: Option<&Path>, report: &mut Report) {
    let manifest = &project.manifest;
    match project.component(wasm) {
        Ok(Some(path)) => match ComponentInfo::read(&path) {
            Ok(info) => check_component(manifest, &info, report),
            Err(e) => report.errors.push(format!("{e:#}")),
        },
        Ok(None) => {}
        Err(e) => report.errors.push(format!("{e:#}")),
    }
}

/// The manifest's fields, the files it refers to and the translations; the component is not read.
pub fn check_manifest(project: &Project) -> Result<Report> {
    Ok(manifest_report(project, i18n::check(&project.dir, &project.manifest)?))
}

/// The manifest's fields and the files it refers to, with the translations' report.
fn manifest_report(project: &Project, translations: i18n::Report) -> Report {
    let mut report = Report::default();
    let manifest = &project.manifest;
    report.errors.extend(manifest.validate(|field, path| field == "wasm" || project.dir.join(path).is_file()));
    if !manifest.supports_api() {
        let (major, minor) = tabby_plugin_manifest::API_VERSION;
        report.errors.push(format!("needs plugin API {}; this version supports {major}.{minor}", manifest.api));
    }
    report.errors.extend(translations.errors);
    report.warnings.extend(translations.warnings);
    report
}

/// The component's exports against what the manifest makes the host call, its imports against
/// the capabilities.
pub fn check_component(manifest: &Manifest, info: &ComponentInfo, report: &mut Report) {
    let declared = tabby_plugin_manifest::parse_api(&manifest.api);
    for full in &info.interfaces {
        let version = full.rsplit_once('@').and_then(|(_, version)| semver::Version::parse(version).ok());
        if !version.is_some_and(|v| Some((v.major, v.minor)) == declared && v.pre.is_empty()) {
            report.errors.push(format!("the component interface {full} does not match manifest api {}", manifest.api));
        }
    }
    for foreign in &info.foreign {
        report.errors.push(format!("the component has {foreign}, which is not of the plugin API 1.x"));
    }
    for export in &info.exports {
        if !catalog::EXPORTS.contains(&export.as_str()) {
            report.errors.push(format!("the component exports {}, which plugins do not export", catalog::interface_name(export)));
        }
    }
    for needed in manifest.required_exports() {
        if !info.exports.contains(needed) {
            report.errors.push(format!("the manifest needs export {needed} (see `events`, `observe` and `contributes`), the component lacks it"));
        }
    }
    let transforms = catalog::TRANSFORMS.iter().any(|t| info.exports.contains(*t));
    if manifest.has_capability("terminal-transform") && !transforms {
        report.errors.push("capability terminal-transform needs export output-transform or input-transform, the component has neither".into());
    }
    if !info.exports.contains("request-events") {
        let calls: Vec<String> = info.imported_functions().filter(|f| catalog::REQUEST_FUNCTIONS.contains(&f.as_str())).collect();
        if !calls.is_empty() {
            report.errors.push(format!("the component calls {}, which answer through export request-events, but lacks it", calls.join(", ")));
        }
    }
    let c = &manifest.contributes;
    let events = manifest.event_interfaces();
    for export in &info.exports {
        let called = match export.as_str() {
            "commands" => !c.commands.is_empty(),
            "panels" => !c.panels.is_empty(),
            "session-types" => !c.session_types.is_empty(),
            "server-events" => !c.http_endpoints.is_empty(),
            "output-transform" | "input-transform" => manifest.has_capability("terminal-transform"),
            "profile-provider" => manifest.has_capability("profiles-write"),
            "config-events" | "session-events" | "ssh-events" => events.contains(export.as_str()),
            "terminal-events" => {
                manifest.observe.is_some()
                    || manifest.events.iter().any(|e| e.group() == EventGroup::Terminal)
                    || info.imports.get("terminal").is_some_and(|functions| functions.contains("observe"))
            }
            _ => true,
        };
        if !called {
            report.warnings.push(format!("export {export} is never called: the manifest declares nothing it is for"));
        }
    }

    let mut used: BTreeSet<&str> = BTreeSet::new();
    for function in info.imported_functions() {
        let allowed = catalog::function_capabilities(&function);
        if allowed.is_empty() {
            continue;
        }
        used.extend(allowed.iter().copied());
        if !allowed.iter().any(|cap| manifest.has_capability(cap)) {
            report.errors.push(format!("the component calls {function}, which needs capability {}", allowed.join(" or ")));
        }
    }
    if transforms {
        used.insert("terminal-transform");
    }
    if info.exports.contains("profile-provider") || !c.profiles.is_empty() {
        used.insert("profiles-write");
    }
    if manifest.observe.is_some() || manifest.events.iter().any(|e| e.group() == EventGroup::Terminal) {
        used.insert("terminal-read");
    }
    if !c.http_endpoints.is_empty() {
        used.insert("http-server");
    }
    if manifest.events.contains(&EventKind::ForwardsChanged) {
        used.insert("ssh-forward");
    }
    if manifest.events.contains(&EventKind::ProfilesChanged) {
        used.insert("profiles");
    }
    for capability in &manifest.capabilities {
        let capability = capability.to_string();
        if !used.contains(capability.as_str()) && !CAPABILITIES_WITHOUT_FUNCTIONS.contains(&capability.as_str()) {
            report.warnings.push(format!("capability {capability} is declared but the component does not use it"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn check_refuses_manifests_that_the_host_would_not_load() {
        let head = "id = \"example\"\nname = \"Example\"\nversion = \"1.0.0\"\napi = \"1.0\"\n";
        let setting = "[[contributes.settings]]\nkey = \"s\"\n";
        let cases = [
            (head.to_string() + "network_hosts = [\"example.com\"]", "require the network capability"),
            (head.to_string() + "observe = \"all\"\ncapabilities = [\"terminal-read\"]", "observe require a wasm"),
            (head.to_string() + "capabilities = [\"terminal-transform\"]", "terminal-transform capability require a wasm"),
            (head.to_string() + "capabilities = [\"network\"]\nnetwork_hosts = [\"not a host!\"]", "must be a host name"),
            (head.replace("example", "-bad-id"), "starting with a letter or digit"),
            (head.replace("example", &"x".repeat(66)), "1-64 chars"),
            (head.replace("api = \"1.0\"", "api = \"1.5\""), "needs plugin API 1.5"),
            (format!("{head}{setting}title = \"S\"\ntype = \"string\"\noptions = [\"s\"]"), "options are only allowed for enum"),
            (format!("{head}{setting}title = \"S\"\ntype = \"secret\"\ndefault = \"s\""), "Secret has no default"),
            (format!("{head}{setting}title = \"S\"\ntype = \"color\"\ndefault = \"red\""), "does not match type Color"),
            (format!("{head}{setting}title = \" \"\ntype = \"string\""), "title must not be empty"),
            (format!("{head}{setting}title = \"S\"\ntype = \"string\"\nsection = \"Advanced\""), "section needs api 1.1 or later"),
            (head.to_string() + "[[contributes.hotkeys]]\naction = \"next-tab\"\nkeys = [\" \"]", "keys must not be empty"),
            (head.to_string() + "wasm = \"p.wasm\"\n[[contributes.session_types]]\nid = \"s\"\nname = \"S\"\nquick_connect = true", "quick_connect requires description"),
            (head.to_string() + "capabilities = [\"http-server\"]\nwasm = \"p.wasm\"\n[[contributes.http_endpoints]]\nid = \"h\"\ndefault_port = 0\nallowed_origins = [\"*\"]", "default_port must not be 0"),
            (head.to_string() + "capabilities = [\"http-server\"]\nwasm = \"p.wasm\"\n[[contributes.http_endpoints]]\nid = \"h\"\ndefault_port = 1234\nallowed_origins = [\"example.com\"]", "invalid allowed_origins"),
        ];
        for (text, expected) in cases {
            let project = Project { dir: Path::new(".").to_path_buf(), manifest: Manifest::parse(&text).unwrap() };
            let report = check_manifest(&project).unwrap();
            assert!(report.errors.iter().any(|e| e.contains(expected)), "{text}: {:?}", report.errors);
        }
    }

    fn info(exports: &[&str], imports: &[(&str, &[&str])]) -> ComponentInfo {
        ComponentInfo {
            exports: exports.iter().map(|e| e.to_string()).collect(),
            imports: imports.iter().map(|(i, f)| (i.to_string(), f.iter().map(|f| f.to_string()).collect())).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn actual_import_and_export_versions_must_match_the_manifest() {
        let manifest = Manifest::parse("id = \"x\"\nname = \"X\"\nversion = \"0.1.0\"\napi = \"1.0\"").unwrap();
        let bytes = wat::parse_str(r#"(component
            (import "tabby:plugin/log@1.1.0" (instance))
            (instance $life)
            (export "tabby:plugin/lifecycle@1.2.0" (instance $life)))"#).unwrap();
        let info = ComponentInfo::decode(&bytes).unwrap();
        let mut report = Report::default();
        check_component(&manifest, &info, &mut report);
        assert_eq!(report.errors.len(), 2, "{:?}", report.errors);
        for interface in ["tabby:plugin/log@1.1.0", "tabby:plugin/lifecycle@1.2.0"] {
            assert!(report.errors.iter().any(|error| error.contains(interface) && error.contains("manifest api 1.0")));
        }
    }

    #[test]
    fn exports_and_capabilities_against_the_manifest() {
        let manifest = Manifest::parse(
            r#"
            id = "demo"
            name = "Demo"
            version = "0.1.0"
            api = "1.0"
            wasm = "plugin.wasm"
            capabilities = ["notify", "network"]
            network_hosts = ["example.com"]
            events = ["session-opened"]
            [[contributes.commands]]
            id = "go"
            title = "Go"
            "#,
        )
        .unwrap();
        let mut report = Report::default();
        check_component(
            &manifest,
            &info(&["commands", "panels", "request-events"], &[("ui", &["notify", "clipboard-read"]), ("log", &["write"])]),
            &mut report,
        );
        assert_eq!(
            report.errors,
            [
                "the manifest needs export session-events (see `events`, `observe` and `contributes`), the component lacks it",
                "the component calls ui.clipboard-read, which needs capability clipboard-read",
            ]
        );
        assert_eq!(
            report.warnings,
            [
                "export panels is never called: the manifest declares nothing it is for",
                "capability network is declared but the component does not use it",
            ]
        );
    }

    #[test]
    fn requests_need_request_events_and_middleware_a_direction() {
        let manifest = Manifest::parse(
            "id = \"demo\"\nname = \"Demo\"\nversion = \"0.1.0\"\napi = \"1.0\"\nwasm = \"plugin.wasm\"\ncapabilities = [\"terminal-transform\"]\n",
        )
        .unwrap();
        let mut report = Report::default();
        check_component(&manifest, &info(&["lifecycle"], &[("timers", &["set", "clear"]), ("log", &["write"])]), &mut report);
        assert_eq!(
            report.errors,
            [
                "capability terminal-transform needs export output-transform or input-transform, the component has neither",
                "the component calls timers.set, which answer through export request-events, but lacks it",
            ]
        );
        let mut report = Report::default();
        check_component(&manifest, &info(&["input-transform", "request-events"], &[("timers", &["set"])]), &mut report);
        assert!(report.errors.is_empty() && report.warnings.is_empty(), "{report:?}");
    }

    #[test]
    fn exports_outside_the_api_and_unknown_imports_are_errors() {
        let manifest = Manifest::parse("id = \"demo\"\nname = \"Demo\"\nversion = \"0.1.0\"\napi = \"1.0\"\nwasm = \"plugin.wasm\"\n").unwrap();
        let mut component = info(&["commands", "request-events", "decorator"], &[("host", &["shout"])]);
        component.foreign.push("export foo:bar/baz@1.0.0".into());
        let mut report = Report::default();
        check_component(&manifest, &component, &mut report);
        assert_eq!(
            report.errors,
            [
                "the component has export foo:bar/baz@1.0.0, which is not of the plugin API 1.x",
                "the component exports tabby:plugin/decorator@1.1.0, which plugins do not export",
            ]
        );
        // The API interface the manifest needs is missing; an export nothing calls is a warning.
        let manifest = Manifest::parse(
            "id = \"demo\"\nname = \"Demo\"\nversion = \"0.1.0\"\napi = \"1.0\"\nwasm = \"plugin.wasm\"\n[[contributes.commands]]\nid = \"go\"\ntitle = \"Go\"\n",
        )
        .unwrap();
        let mut report = Report::default();
        check_component(&manifest, &info(&["panels"], &[]), &mut report);
        assert_eq!(report.errors, ["the manifest needs export commands (see `events`, `observe` and `contributes`), the component lacks it"]);
        assert_eq!(report.warnings, ["export panels is never called: the manifest declares nothing it is for"]);
    }

    #[test]
    fn terminal_observe_makes_terminal_events_used() {
        let manifest = Manifest::parse(
            "id = \"demo\"\nname = \"Demo\"\nversion = \"0.1.0\"\napi = \"1.0\"\nwasm = \"plugin.wasm\"\ncapabilities = [\"terminal-read\"]\n",
        )
        .unwrap();
        let mut report = Report::default();
        check_component(&manifest, &info(&["terminal-events", "request-events"], &[("terminal", &["observe"])]), &mut report);
        assert!(report.errors.is_empty() && report.warnings.is_empty(), "{report:?}");
        let mut report = Report::default();
        check_component(&manifest, &info(&["terminal-events", "request-events"], &[]), &mut report);
        assert_eq!(
            report.warnings,
            [
                "export terminal-events is never called: the manifest declares nothing it is for",
                "capability terminal-read is declared but the component does not use it",
            ]
        );
    }

    #[test]
    fn files_and_translations_are_checked_in_the_folder() {
        let dir = std::env::temp_dir().join(format!("tabby-plugin-check-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("locales")).unwrap();
        std::fs::write(
            dir.join(tabby_plugin_manifest::MANIFEST_FILE),
            "id = \"demo\"\nname = \"Demo\"\nversion = \"0.1.0\"\napi = \"1.0\"\ndescription = \"Text\"\nwasm = \"plugin.wasm\"\n[[contributes.color_schemes]]\npath = \"themes/missing.toml\"\n",
        )
        .unwrap();
        std::fs::write(dir.join("plugin.wasm"), b"\0asm").unwrap();
        std::fs::write(dir.join("locales/zh-CN.po"), "msgid \"Text\"\nmsgstr \"\"\n\nmsgid \"Gone\"\nmsgstr \"没了\"\n").unwrap();
        let project = Project::open(&dir).unwrap();
        // The component is not read: the check of the manifest and the files needs none.
        let report = check_manifest(&project).unwrap();
        let errors = report.errors.join("\n");
        assert!(errors.contains("color_schemes: themes/missing.toml does not exist"), "{errors}");
        let warnings = report.warnings.join("\n");
        assert!(warnings.contains("\"Text\" is not translated"), "{warnings}");
        assert!(warnings.contains("\"Gone\" is not used"), "{warnings}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// `REQUEST_FUNCTIONS` are the host functions of the WIT returning a `request-id` or a `stream-id`.
    #[test]
    fn request_functions_are_those_of_the_wit() {
        let mut resolve = wit_parser::Resolve::default();
        let mut map = wit_parser::SourceMap::new();
        for (name, text) in tabby_plugin_manifest::WIT {
            map.push_str(name, *text);
        }
        resolve.push_group(map.parse().unwrap()).unwrap();
        let mut found = Vec::new();
        for (_, interface) in &resolve.interfaces {
            let Some(name) = interface.name.as_deref() else { continue };
            for (function, f) in &interface.functions {
                let returns_request = match &f.result {
                    Some(wit_parser::Type::Id(id)) => {
                        let ty = &resolve.types[*id];
                        let answered = |name: Option<&str>| matches!(name, Some("request-id" | "stream-id"));
                        let named = |t: &wit_parser::Type| matches!(t, wit_parser::Type::Id(i) if answered(resolve.types[*i].name.as_deref()));
                        answered(ty.name.as_deref())
                            || matches!(&ty.kind, wit_parser::TypeDefKind::Result(r) if r.ok.as_ref().is_some_and(named))
                    }
                    _ => false,
                };
                if returns_request {
                    found.push(format!("{name}.{function}"));
                }
            }
        }
        found.sort();
        let mut expected: Vec<String> = catalog::REQUEST_FUNCTIONS.iter().map(|f| f.to_string()).collect();
        expected.sort();
        assert_eq!(found, expected);
    }
}
