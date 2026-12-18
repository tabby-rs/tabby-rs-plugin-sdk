//! `tabby-plugin registry check` and `registry index` against packages served by a local HTTP
//! server, `check <package>`, and the commands' `--help`.

use std::collections::HashMap;
use std::io::{BufRead as _, BufReader, Write as _};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::{Arc, Mutex};

use tabby_plugin_cli::download::Downloader;
use tabby_plugin_cli::package::sha256_hex;
use tabby_plugin_cli::registry;
use tabby_plugin_manifest::index::Index;

/// An HTTP server on 127.0.0.1 serving `files` by path, recording the paths asked for.
struct Server {
    port: u16,
    files: Arc<Mutex<HashMap<String, Vec<u8>>>>,
    requests: Arc<Mutex<Vec<String>>>,
}

impl Server {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let files: Arc<Mutex<HashMap<String, Vec<u8>>>> = Arc::default();
        let requests: Arc<Mutex<Vec<String>>> = Arc::default();
        let (served, asked) = (files.clone(), requests.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut request = String::new();
                reader.read_line(&mut request).unwrap();
                loop {
                    let mut header = String::new();
                    if reader.read_line(&mut header).unwrap() == 0 || header.trim().is_empty() {
                        break;
                    }
                }
                let path = request.split_whitespace().nth(1).unwrap_or_default().to_string();
                asked.lock().unwrap().push(path.clone());
                let body = served.lock().unwrap().get(&path).cloned();
                let (status, body) = match body {
                    Some(body) => ("200 OK", body),
                    None => ("404 Not Found", b"not found".to_vec()),
                };
                let head = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let _ = stream.write_all(head.as_bytes()).and_then(|()| stream.write_all(&body));
            }
        });
        Server { port, files, requests }
    }

    /// Serves `bytes` at `/<name>` and returns its address.
    fn put(&self, name: &str, bytes: &[u8]) -> String {
        self.files.lock().unwrap().insert(format!("/{name}"), bytes.to_vec());
        format!("http://127.0.0.1:{}/{name}", self.port)
    }

    fn requests(&self) -> Vec<String> {
        self.requests.lock().unwrap().clone()
    }
}

fn manifest(id: &str, version: &str, extra: &str) -> String {
    format!("id = \"{id}\"\nname = \"{id} plugin\"\nversion = \"{version}\"\napi = \"1.0\"\ndescription = \"About {id}\"\nauthors = [\"Someone\"]\n{extra}\n")
}

fn package(manifest: &str, files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut builder = tar::Builder::new(flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast()));
    for (name, data) in [("plugin.toml", manifest.as_bytes())].into_iter().chain(files.iter().copied()) {
        let mut header = tar::Header::new_gnu();
        header.set_size(data.len() as u64);
        header.set_mode(0o644);
        header.set_entry_type(tar::EntryType::Regular);
        builder.append_data(&mut header, name, data).unwrap();
    }
    builder.into_inner().unwrap().finish().unwrap()
}

/// A version of a registry entry for `bytes` served at `url`.
struct Version<'a> {
    version: &'a str,
    url: String,
    sha256: String,
    size: usize,
    yanked: bool,
}

impl<'a> Version<'a> {
    fn of(server: &Server, id: &str, version: &'a str, bytes: &[u8]) -> Self {
        let url = server.put(&format!("{id}-{version}.tar.gz"), bytes);
        Version { version, url, sha256: sha256_hex(bytes), size: bytes.len(), yanked: false }
    }
}

fn entry(id: &str, repository: &str, versions: &[&Version]) -> String {
    let mut text = format!("id = \"{id}\"\nrepository = \"{repository}\"\n");
    for v in versions {
        text += &format!(
            "\n[[versions]]\nversion = \"{}\"\nurl = \"{}\"\nsha256 = \"{}\"\nsize = {}\nyanked = {}\n",
            v.version, v.url, v.sha256, v.size, v.yanked
        );
    }
    text
}

/// A registry checkout in a new folder: `registry/<id>.toml` and the other files.
fn repo(dir: &Path, entries: &[(&str, String)], files: &[(&str, &str)]) -> PathBuf {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir.join("registry")).unwrap();
    for (id, text) in entries {
        std::fs::write(dir.join("registry").join(format!("{id}.toml")), text).unwrap();
    }
    for (name, text) in files {
        std::fs::write(dir.join(name), text).unwrap();
    }
    dir.to_path_buf()
}

fn work(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("registry").join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn cli(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_tabby-plugin")).args(args).output().unwrap()
}

fn text(output: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr))
}

const REPO: &str = "https://github.com/someone/plugins";

/// A component with nothing in it: a plugin without exports or imports.
fn empty_component() -> Vec<u8> {
    wat::parse_str("(component)").unwrap()
}

#[test]
fn registry_check_reports_changes_and_problems() {
    let server = Server::start();
    let work = work("check");
    let alpha_1 = Version::of(&server, "alpha", "1.0.0", &package(&manifest("alpha", "1.0.0", "capabilities = [\"network\"]\nnetwork_hosts = [\"a.example\"]"), &[]));
    let alpha_2 = Version::of(
        &server,
        "alpha",
        "1.1.0",
        &package(&manifest("alpha", "1.1.0", "capabilities = [\"network\", \"process\"]\nnetwork_hosts = [\"a.example\", \"b.example\"]\nprocess_programs = [\"git\"]"), &[]),
    );
    let simple = |id: &str| Version::of(&server, id, "1.0.0", &package(&manifest(id, "1.0.0", ""), &[]));
    let (beta, gamma, delta) = (simple("beta"), simple("gamma"), simple("delta"));
    let mut gamma_changed = simple("gamma");
    gamma_changed.sha256 = "f".repeat(64);
    let mut epsilon = simple("epsilon");
    epsilon.sha256 = "0".repeat(64);
    let mut zeta = simple("zeta");
    zeta.size += 1;
    let eta = Version::of(&server, "eta", "1.0.0", &package(&manifest("other", "1.0.1", ""), &[]));
    let theta_manifest = manifest("theta", "1.0.0", "wasm = \"plugin.wasm\"\ncapabilities = [\"files\"]");
    let theta = Version::of(&server, "theta", "1.0.0", &package(&theta_manifest, &[("plugin.wasm", &empty_component())]));

    let base = repo(
        &work.join("base"),
        &[
            ("alpha", entry("alpha", REPO, &[&alpha_1])),
            ("beta", entry("beta", REPO, &[&beta])),
            ("gamma", entry("gamma", REPO, &[&gamma])),
            ("delta", entry("delta", REPO, &[&delta])),
            ("iota", entry("iota", REPO, &[&delta])),
        ],
        &[("official.toml", "ids = [\"alpha\"]\n")],
    );
    let head = repo(
        &work.join("head"),
        &[
            ("alpha", entry("alpha", REPO, &[&alpha_1, &alpha_2])),
            ("beta", entry("beta", "https://github.com/someone-else/plugins", &[&beta])),
            ("gamma", entry("gamma", REPO, &[&gamma_changed])),
            ("delta", entry("delta", REPO, &[&delta])),
            ("epsilon", entry("epsilon", REPO, &[&epsilon])),
            ("zeta", entry("zeta", REPO, &[&zeta])),
            ("eta", entry("eta", REPO, &[&eta])),
            ("theta", entry("theta", REPO, &[&theta])),
        ],
        &[("official.toml", "ids = [\"alpha\", \"theta\"]\n"), ("blocked.toml", "[[blocked]]\nid = \"beta\"\nversions = [\"1.0.0\"]\nreason = \"Sends data elsewhere\"\n")],
    );

    let report = registry::check(&head, Some(&base), &Downloader::default()).unwrap();
    let md = &report.markdown;
    println!("{md}");
    let section = |name: &str| {
        let start = md.find(&format!("\n## {name}\n")).unwrap_or_else(|| panic!("no section {name}: {md}"));
        let rest = &md[start + 4..];
        rest[..rest.find("\n## ").unwrap_or(rest.len())].to_string()
    };
    // New permissions of alpha 1.1.0 against 1.0.0.
    let alpha = section("alpha");
    assert!(alpha.contains("new permissions (since 1.0.0):\n  - capabilities: `process`\n  - network_hosts: `b.example`\n  - process_programs: `git`\n"), "{alpha}");
    assert!(!alpha.contains("### alpha 1.0.0"), "only the new version is downloaded: {alpha}");
    assert!(section("beta").contains("repository changed from https://github.com/someone/plugins to https://github.com/someone-else/plugins"));
    assert!(section("gamma").contains("version 1.0.0: sha256 changed"));
    assert!(!md.contains("## delta"), "{md}");
    assert!(section("epsilon").contains("SHA-256 is"), "{}", section("epsilon"));
    assert!(section("zeta").contains("bytes, the registry says size = "), "{}", section("zeta"));
    let eta = section("eta");
    assert!(eta.contains("has id other, the registry entry eta") && eta.contains("has version 1.0.1, the registry entry 1.0.0"), "{eta}");
    let theta_section = section("theta");
    assert!(theta_section.contains("new plugin") && theta_section.contains("new permissions (no earlier version that is not yanked):\n  - capabilities: `files`\n"), "{theta_section}");
    assert!(!theta_section.contains("**error**"), "{theta_section}");
    assert!(section("iota").contains("registry/iota.toml was removed"));
    assert!(section("official.toml").contains("- added: `theta`"));
    assert!(section("blocked.toml").contains("- added: `beta` (1.0.0): Sends data elsewhere"));
    assert_eq!(report.errors, 7, "{md}");
    assert!(md.contains("**7 error(s)**") && md.contains("Against the base: 7 entries changed, 1 unchanged"), "{md}");

    // The command prints the report and fails; a registry without problems passes.
    let output = cli(&["registry", "check", head.to_str().unwrap(), "--base", base.to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(1), "{}", text(&output));
    assert!(String::from_utf8_lossy(&output.stdout).starts_with("# Plugin registry check\n\n**7 error(s)**"));
    let good = repo(&work.join("good"), &[("alpha", entry("alpha", REPO, &[&alpha_1, &alpha_2])), ("theta", entry("theta", REPO, &[&theta]))], &[("official.toml", "ids = [\"theta\"]\n")]);
    let output = cli(&["registry", "check", good.to_str().unwrap()]);
    assert!(output.status.success(), "{}", text(&output));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("No errors") && stdout.contains("### alpha 1.0.0") && stdout.contains("### alpha 1.1.0"), "{stdout}");

    // An unknown official id and a blocked entry without a reason are errors.
    let lists = repo(&work.join("lists"), &[("theta", entry("theta", REPO, &[&theta]))], &[("official.toml", "ids = [\"nope\"]\n"), ("blocked.toml", "[[blocked]]\nid = \"x\"\nreason = \"\"\n")]);
    let report = registry::check(&lists, None, &Downloader::default()).unwrap();
    assert!(report.markdown.contains("nope is not in registry/") && report.markdown.contains("x: reason must not be empty"), "{}", report.markdown);

    // A base without registry/, official.toml and blocked.toml (the repository before its first
    // plugin) is an empty registry; a base folder that does not exist is an error.
    let empty = work.join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    let first = repo(
        &work.join("first"),
        &[("alpha", entry("alpha", REPO, &[&alpha_1, &alpha_2]))],
        &[("official.toml", "ids = [\"alpha\"]\n"), ("blocked.toml", "[[blocked]]\nid = \"old\"\nreason = \"Gone\"\n")],
    );
    let report = registry::check(&first, Some(&empty), &Downloader::default()).unwrap();
    let md = &report.markdown;
    assert_eq!(report.errors, 0, "{md}");
    assert!(md.contains("`registry/alpha.toml`, new plugin") && md.contains("### alpha 1.0.0") && md.contains("### alpha 1.1.0"), "{md}");
    assert!(md.contains("new permissions (since 1.0.0):\n  - capabilities: `process`"), "{md}");
    assert!(md.contains("## official.toml\n\n- added: `alpha`") && md.contains("## blocked.toml\n\n- added: `old` (all versions): Gone"), "{md}");
    assert!(registry::check(&first, Some(&work.join("missing")), &Downloader::default()).is_err());
}

#[test]
fn registry_index_lists_every_version_and_signs() {
    let server = Server::start();
    let work = work("index");
    let mut alpha_1 = Version::of(&server, "alpha", "1.0.0", &package(&manifest("alpha", "1.0.0", "capabilities = [\"network\"]\nnetwork_hosts = [\"a.example\"]"), &[]));
    alpha_1.yanked = true;
    let alpha_2 = Version::of(&server, "alpha", "1.1.0", &package(&manifest("alpha", "1.1.0", "app = \">=0.4.0\"\n[meta]\nhomepage = \"https://alpha.example\""), &[("locales/zh-CN.po", "msgid \"About alpha\"\nmsgstr \"关于 alpha\"\n".as_bytes())]));
    let theta_bytes = package(&manifest("theta", "2.0.0", "process_programs = [\"git\"]\ncapabilities = [\"process\"]"), &[]);
    let theta = Version::of(&server, "theta", "2.0.0", &theta_bytes);
    let dir = repo(
        &work.join("repo"),
        &[("alpha", entry("alpha", REPO, &[&alpha_1, &alpha_2])), ("theta", entry("theta", "https://github.com/t/theta", &[&theta]))],
        &[("official.toml", "ids = [\"theta\"]\n"), ("blocked.toml", "[[blocked]]\nid = \"alpha\"\nversions = [\"1.0.0\"]\nreason = \"Broken\"\n")],
    );
    let key = work.join("key");
    let pair = tabby_plugin_cli::sign::keygen(&key).unwrap();
    let out = work.join("out");
    let run = || {
        let output = cli(&["registry", "index", dir.to_str().unwrap(), "--out", out.to_str().unwrap(), "--key", key.to_str().unwrap(), "--generated", "2026-12-17T16:00:00+08:00"]);
        assert!(output.status.success(), "{}", text(&output));
        text(&output)
    };
    let printed = run();
    assert!(printed.contains("(2 plugins, 3 versions, generated 2026-12-17T08:00:00Z)") && printed.contains(&format!("minisign public key {}", pair.id)), "{printed}");
    assert_eq!(server.requests().len(), 3);

    let json = std::fs::read(out.join("index.json")).unwrap();
    let index: Index = serde_json::from_slice(&json).unwrap();
    assert_eq!((index.format, index.generated.as_str()), (2, "2026-12-17T08:00:00Z"));
    assert_eq!(index.blocked.len(), 1);
    assert_eq!((index.blocked[0].id.as_str(), index.blocked[0].versions.as_ref().unwrap()[0].to_string(), index.blocked[0].reason.as_str()), ("alpha", "1.0.0".into(), "Broken"));
    let ids: Vec<(&str, bool)> = index.plugins.iter().map(|p| (p.id.as_str(), p.official)).collect();
    assert_eq!(ids, [("alpha", false), ("theta", true)]);
    let alpha = &index.plugins[0];
    assert_eq!((alpha.name.as_str(), alpha.homepage.as_deref(), alpha.repository.as_str()), ("alpha plugin", Some("https://alpha.example"), REPO));
    assert_eq!(alpha.translations["zh-CN"].description, "关于 alpha");
    let versions: Vec<(String, &str, bool)> = alpha.versions.iter().map(|v| (v.version.to_string(), v.url.as_str(), v.yanked)).collect();
    assert_eq!(versions, [("1.0.0".into(), "packages/alpha/alpha-1.0.0.tar.gz", true), ("1.1.0".into(), "packages/alpha/alpha-1.1.0.tar.gz", false)]);
    assert_eq!(alpha.versions[0].network_hosts, ["a.example"]);
    let theta_version = &index.plugins[1].versions[0];
    assert_eq!((theta_version.sha256.as_str(), theta_version.size), (theta.sha256.as_str(), theta.size as u64));
    assert_eq!(theta_version.process_programs, ["git"]);
    assert_eq!(std::fs::read(out.join(&theta_version.url)).unwrap(), theta_bytes);
    let raw: serde_json::Value = serde_json::from_slice(&json).unwrap();
    assert_eq!(raw["plugins"][0]["versions"][1]["yanked"], false);
    // The package's plugin.toml `app`, left out for a version without one.
    assert_eq!(raw["plugins"][0]["versions"][1]["app"], ">=0.4.0");
    assert!(raw["plugins"][0]["versions"][0].get("app").is_none());
    assert_eq!(raw["plugins"][1]["official"], true);
    let signature = std::fs::read_to_string(out.join("index.json.minisig")).unwrap();
    assert!(signature.lines().nth(2).unwrap().ends_with("\tfile:index.json\thashed"), "{signature}");

    // Packages already in <out> with the registry's SHA-256 are kept; a damaged one is fetched again.
    std::fs::write(out.join("packages/theta/theta-2.0.0.tar.gz"), b"damaged").unwrap();
    run();
    assert_eq!(server.requests()[3..], ["/theta-2.0.0.tar.gz"]);
    assert_eq!(std::fs::read(out.join(&theta_version.url)).unwrap(), theta_bytes);

    // A package whose manifest is another version is refused, and so is a registry with errors.
    let wrong = Version::of(&server, "theta", "2.0.1", &theta_bytes);
    let bad = repo(&work.join("bad"), &[("theta", entry("theta", REPO, &[&wrong]))], &[]);
    let error = registry::index(&bad, &work.join("bad-out"), "2026-12-17T08:00:00Z", &Downloader::default()).err().unwrap();
    assert!(format!("{error:#}").contains("the package's plugin.toml is theta 2.0.0"), "{error:#}");
    let invalid = repo(&work.join("invalid"), &[("theta", entry("other", REPO, &[&theta]))], &[]);
    let output = cli(&["registry", "index", invalid.to_str().unwrap(), "--out", work.join("invalid-out").to_str().unwrap()]);
    assert!(!output.status.success() && text(&output).contains("does not match the file name theta.toml"), "{}", text(&output));
    let output = cli(&["registry", "index", dir.to_str().unwrap(), "--out", out.to_str().unwrap(), "--generated", "yesterday"]);
    assert!(!output.status.success() && text(&output).contains("not an RFC 3339"), "{}", text(&output));
}

#[test]
fn check_takes_a_package() {
    let work = work("package");
    let good = work.join("good-1.0.0.tar.gz");
    std::fs::write(&good, package(&manifest("good", "1.0.0", "wasm = \"plugin.wasm\""), &[("plugin.wasm", &empty_component())])).unwrap();
    let output = cli(&["check", good.to_str().unwrap()]);
    assert!(output.status.success(), "{}", text(&output));
    assert!(String::from_utf8_lossy(&output.stdout).contains("good 1.0.0: ok"));
    let output = cli(&["check", good.to_str().unwrap(), "--wasm", "x.wasm"]);
    assert!(!output.status.success());

    let bad = work.join("bad.tgz");
    std::fs::write(&bad, package(&manifest("bad", "1.0.0", "wasm = \"plugin.wasm\"\nnetwork_hosts = [\"a.example\"]"), &[])).unwrap();
    let output = cli(&["check", bad.to_str().unwrap()]);
    let printed = text(&output);
    assert_eq!(output.status.code(), Some(1), "{printed}");
    assert!(printed.contains("require the network capability") && printed.contains("plugin.wasm"), "{printed}");
}

#[test]
fn every_command_has_help() {
    for command in ["new", "build", "check", "pack", "i18n", "registry"] {
        for flag in ["--help", "-h"] {
            let output = cli(&[command, flag]);
            assert!(output.status.success(), "{command} {flag}: {}", text(&output));
            let stdout = String::from_utf8_lossy(&output.stdout);
            assert!(stdout.starts_with("usage:") && stdout.contains(&format!("tabby-plugin {command}")), "{command} {flag}: {stdout}");
        }
        let output = cli(&["help", command]);
        assert!(output.status.success() && String::from_utf8_lossy(&output.stdout).contains(&format!("tabby-plugin {command}")));
    }
    let new = String::from_utf8_lossy(&cli(&["new", "--help"]).stdout).into_owned();
    assert!(new.contains("command, http-endpoint, middleware, panel, session-type"), "{new}");
    let registry = String::from_utf8_lossy(&cli(&["registry", "index", "-h"]).stdout).into_owned();
    assert!(registry.contains("--generated <time>"), "{registry}");
    for args in [&["help"][..], &["--help"], &["-h"]] {
        let output = cli(args);
        assert!(output.status.success() && String::from_utf8_lossy(&output.stdout).contains("commands:\n  new"));
    }
    assert!(!cli(&["help", "nope"]).status.success());
    assert!(!cli(&[]).status.success());
}
