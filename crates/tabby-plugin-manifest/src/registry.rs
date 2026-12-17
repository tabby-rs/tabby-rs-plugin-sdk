//! The plugin registry: the repository the plugin index is generated from. Each published plugin
//! has `registry/<id>.toml` ([`Entry`]), with the address, SHA-256 and size of the package of each
//! of its versions; `official.toml` ([`Official`]) lists the official plugins and `blocked.toml`
//! ([`BlockedList`]) the plugins or versions the application must not run. The rest of what the
//! index says about a plugin comes from the packages ([`crate::index`]).
//!
//! ```toml
//! # registry/highlight.toml
//! id = "highlight"
//! repository = "https://github.com/tabby-rs/tabby-rs"
//! [[versions]]
//! version = "1.0.0"
//! url = "https://github.com/tabby-rs/tabby-rs/releases/download/highlight-1.0.0/highlight-1.0.0.tar.gz"
//! sha256 = "<lowercase hex>"
//! size = 12345
//! yanked = false
//! ```

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::{Manifest, valid_plugin_id};

/// Folder of the registry holding the plugins' entries, `<id>.toml`.
pub const REGISTRY_DIR: &str = "registry";
/// The official plugins, [`Official`].
pub const OFFICIAL_FILE: &str = "official.toml";
/// The blocked plugins and versions, [`BlockedList`].
pub const BLOCKED_FILE: &str = "blocked.toml";
/// Largest package the application reads.
pub const MAX_PACKAGE: u64 = 64 << 20;

/// `registry/<id>.toml`: a plugin, the repository it is published from and its versions.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub id: String,
    /// The plugin's source and release repository, bound to the id when it is first registered.
    pub repository: String,
    #[serde(default)]
    pub versions: Vec<EntryVersion>,
}

/// A published version: where its package is and what it must be.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EntryVersion {
    pub version: semver::Version,
    /// The package's address, `https://`.
    pub url: String,
    /// Lowercase hex SHA-256 of the package.
    pub sha256: String,
    /// Package size in bytes.
    pub size: u64,
    /// Withdrawn: listed, but not installed or offered as an upgrade.
    #[serde(default)]
    pub yanked: bool,
}

/// `official.toml`: the plugins the index marks official.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Official {
    #[serde(default)]
    pub ids: Vec<String>,
}

/// `blocked.toml`: `[[blocked]]` entries.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlockedList {
    #[serde(default)]
    pub blocked: Vec<Blocked>,
}

/// A plugin, or some of its versions, the application must not run; also in the index.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Blocked {
    pub id: String,
    /// The blocked versions; all of them without it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub versions: Option<Vec<semver::Version>>,
    pub reason: String,
}

/// What changed in an entry against the entry before the change ([`Entry::compare`]).
#[derive(Debug, Default, PartialEq)]
pub struct Changes {
    /// Changes the registry does not allow: another repository, a removed version, another
    /// address, SHA-256 or size of a published version.
    pub errors: Vec<String>,
    /// The versions that are new.
    pub added: Vec<semver::Version>,
    /// The versions whose `yanked` changed, with the new value.
    pub yanked: Vec<(semver::Version, bool)>,
}

impl Entry {
    pub fn parse(text: &str) -> Result<Self, String> {
        toml::from_str(text).map_err(|e| e.to_string())
    }

    /// The problems of the entry of file `<file_id>.toml`.
    pub fn validate(&self, file_id: &str) -> Vec<String> {
        let mut errors = Vec::new();
        if !valid_plugin_id(&self.id) {
            errors.push(format!("id {:?} must be 1-64 chars of [a-z0-9-] starting with a letter or digit", self.id));
        } else if self.id != file_id {
            errors.push(format!("id {:?} does not match the file name {file_id}.toml", self.id));
        }
        if !https_url(&self.repository) {
            errors.push(format!("repository {:?} must be an https:// address", self.repository));
        }
        if self.versions.is_empty() {
            errors.push("no versions".into());
        }
        let mut seen = BTreeSet::new();
        for v in &self.versions {
            if !seen.insert(&v.version) {
                errors.push(format!("version {} is listed twice", v.version));
            }
            if !download_url(&v.url) {
                errors.push(format!("{}: url {:?} must be an https:// address", v.version, v.url));
            }
            if v.sha256.len() != 64 || !v.sha256.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
                errors.push(format!("{}: sha256 must be 64 lowercase hex digits", v.version));
            }
            if v.size == 0 || v.size > MAX_PACKAGE {
                errors.push(format!("{}: size must be 1 to {} bytes", v.version, MAX_PACKAGE));
            }
        }
        errors
    }

    pub fn version(&self, version: &semver::Version) -> Option<&EntryVersion> {
        self.versions.iter().find(|v| v.version == *version)
    }

    /// The highest version below `version` that is not yanked.
    pub fn previous(&self, version: &semver::Version) -> Option<&EntryVersion> {
        self.versions.iter().filter(|v| !v.yanked && v.version < *version).max_by(|a, b| a.version.cmp(&b.version))
    }

    /// The highest version that is not yanked, else the highest.
    pub fn latest(&self) -> Option<&EntryVersion> {
        let highest = |a: &&EntryVersion, b: &&EntryVersion| a.version.cmp(&b.version);
        self.versions.iter().filter(|v| !v.yanked).max_by(highest).or_else(|| self.versions.iter().max_by(highest))
    }

    /// This entry against `base`, the same plugin's entry before the change: only new versions
    /// and changes of `yanked` are allowed.
    pub fn compare(&self, base: &Entry) -> Changes {
        let mut changes = Changes::default();
        if self.repository != base.repository {
            changes.errors.push(format!("repository changed from {} to {}; it cannot change", base.repository, self.repository));
        }
        for old in &base.versions {
            let Some(new) = self.version(&old.version) else {
                changes.errors.push(format!("version {} was removed; mark it yanked instead", old.version));
                continue;
            };
            for (field, before, after) in [
                ("url", old.url.clone(), new.url.clone()),
                ("sha256", old.sha256.clone(), new.sha256.clone()),
                ("size", old.size.to_string(), new.size.to_string()),
            ] {
                if before != after {
                    changes.errors.push(format!("version {}: {field} changed from {before} to {after}; a published version cannot change", old.version));
                }
            }
            if new.yanked != old.yanked {
                changes.yanked.push((new.version.clone(), new.yanked));
            }
        }
        changes.added = self.versions.iter().filter(|v| base.version(&v.version).is_none()).map(|v| v.version.clone()).collect();
        changes
    }
}

impl Official {
    pub fn parse(text: &str) -> Result<Self, String> {
        toml::from_str(text).map_err(|e| e.to_string())
    }

    pub fn validate(&self) -> Vec<String> {
        let mut errors = Vec::new();
        let mut seen = BTreeSet::new();
        for id in &self.ids {
            if !valid_plugin_id(id) {
                errors.push(format!("{id:?} is not a plugin id"));
            } else if !seen.insert(id) {
                errors.push(format!("{id} is listed twice"));
            }
        }
        errors
    }
}

impl BlockedList {
    pub fn parse(text: &str) -> Result<Self, String> {
        toml::from_str(text).map_err(|e| e.to_string())
    }

    pub fn validate(&self) -> Vec<String> {
        let mut errors = Vec::new();
        for b in &self.blocked {
            if !valid_plugin_id(&b.id) {
                errors.push(format!("{:?} is not a plugin id", b.id));
            }
            if b.reason.trim().is_empty() {
                errors.push(format!("{}: reason must not be empty", b.id));
            }
            if b.versions.as_ref().is_some_and(Vec::is_empty) {
                errors.push(format!("{}: versions is empty; leave it out to block every version", b.id));
            }
        }
        errors
    }
}

/// The permissions a version asks for: its capabilities, hosts and programs.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Permissions {
    pub capabilities: Vec<String>,
    pub network_hosts: Vec<String>,
    pub process_programs: Vec<String>,
    pub ssh_programs: Vec<String>,
}

impl Permissions {
    pub fn of(manifest: &Manifest) -> Self {
        Permissions {
            capabilities: manifest.capabilities.iter().map(ToString::to_string).collect(),
            network_hosts: manifest.network_hosts.clone(),
            process_programs: manifest.process_programs.clone(),
            ssh_programs: manifest.ssh_programs.clone(),
        }
    }

    /// What these permissions have that `previous` does not (all of them without `previous`).
    pub fn added_since(&self, previous: Option<&Permissions>) -> Permissions {
        let added = |new: &[String], old: Option<&[String]>| -> Vec<String> {
            new.iter().filter(|item| !old.is_some_and(|old| old.contains(item))).cloned().collect()
        };
        Permissions {
            capabilities: added(&self.capabilities, previous.map(|p| p.capabilities.as_slice())),
            network_hosts: added(&self.network_hosts, previous.map(|p| p.network_hosts.as_slice())),
            process_programs: added(&self.process_programs, previous.map(|p| p.process_programs.as_slice())),
            ssh_programs: added(&self.ssh_programs, previous.map(|p| p.ssh_programs.as_slice())),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.lists().iter().all(|(_, items)| items.is_empty())
    }

    /// The lists by manifest field name.
    pub fn lists(&self) -> [(&'static str, &[String]); 4] {
        [
            ("capabilities", &self.capabilities),
            ("network_hosts", &self.network_hosts),
            ("process_programs", &self.process_programs),
            ("ssh_programs", &self.ssh_programs),
        ]
    }
}

/// An `https://` address with a host.
fn https_url(text: &str) -> bool {
    url::Url::parse(text).is_ok_and(|url| url.scheme() == "https" && url.host().is_some())
}

/// A package address: `https://`, or `http://` on a loopback address (a local test server).
pub fn download_url(text: &str) -> bool {
    let Ok(url) = url::Url::parse(text) else { return false };
    let loopback = match url.host() {
        Some(url::Host::Domain(domain)) => domain == "localhost",
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    };
    url.host().is_some() && (url.scheme() == "https" || url.scheme() == "http" && loopback)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHA: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    fn entry(versions: &[(&str, &str, u64, bool)]) -> Entry {
        Entry {
            id: "demo".into(),
            repository: "https://github.com/o/demo".into(),
            versions: versions
                .iter()
                .map(|(v, url, size, yanked)| EntryVersion {
                    version: v.parse().unwrap(),
                    url: url.to_string(),
                    sha256: SHA.into(),
                    size: *size,
                    yanked: *yanked,
                })
                .collect(),
        }
    }

    #[test]
    fn entries_parse_and_validate() {
        let text = format!(
            "id = \"demo\"\nrepository = \"https://github.com/o/demo\"\n[[versions]]\nversion = \"1.0.0\"\nurl = \"https://github.com/o/demo/releases/download/v1/demo-1.0.0.tar.gz\"\nsha256 = \"{SHA}\"\nsize = 10\n"
        );
        let parsed = Entry::parse(&text).unwrap();
        assert!(!parsed.versions[0].yanked);
        assert!(parsed.validate("demo").is_empty(), "{:?}", parsed.validate("demo"));
        assert!(Entry::parse(&format!("{text}name = \"x\"\n")).unwrap_err().contains("unknown field"));

        let mut bad = entry(&[("1.0.0", "http://example.com/a.tar.gz", 0, false), ("1.0.0", "https://h/a", 1, false)]);
        bad.repository = "git@github.com:o/demo".into();
        bad.versions[1].sha256 = SHA.to_uppercase();
        let errors = bad.validate("other").join("\n");
        for expected in ["does not match the file name other.toml", "repository", "listed twice", "url \"http://example.com", "size must be", "lowercase hex"] {
            assert!(errors.contains(expected), "{expected}: {errors}");
        }
        assert!(entry(&[]).validate("demo").iter().any(|e| e == "no versions"));
        // A loopback test server may be http.
        assert!(entry(&[("1.0.0", "http://127.0.0.1:8080/a.tar.gz", 1, false)]).validate("demo").is_empty());
    }

    #[test]
    fn only_new_versions_and_yanked_change() {
        let base = entry(&[("1.0.0", "https://h/1", 10, false), ("1.1.0", "https://h/2", 20, false)]);
        let mut new = entry(&[("1.0.0", "https://h/1", 10, true), ("1.1.0", "https://h/2", 20, false), ("1.2.0", "https://h/3", 30, false)]);
        let changes = new.compare(&base);
        assert!(changes.errors.is_empty(), "{:?}", changes.errors);
        assert_eq!(changes.added, ["1.2.0".parse::<semver::Version>().unwrap()]);
        assert_eq!(changes.yanked, [("1.0.0".parse().unwrap(), true)]);
        assert_eq!(new.previous(&"1.2.0".parse().unwrap()).unwrap().version.to_string(), "1.1.0");
        assert_eq!(new.previous(&"1.1.0".parse().unwrap()), None);
        assert_eq!(new.latest().unwrap().version.to_string(), "1.2.0");

        new.repository = "https://github.com/x/demo".into();
        new.versions[1].sha256 = "f".repeat(64);
        new.versions[1].size = 21;
        new.versions.remove(0);
        let errors = new.compare(&base).errors.join("\n");
        for expected in ["repository changed", "1.0.0 was removed", "1.1.0: sha256 changed", "1.1.0: size changed from 20 to 21"] {
            assert!(errors.contains(expected), "{expected}: {errors}");
        }
    }

    #[test]
    fn official_and_blocked() {
        let official = Official::parse("ids = [\"a\", \"B\", \"a\"]").unwrap();
        assert_eq!(official.validate(), ["\"B\" is not a plugin id", "a is listed twice"]);
        let blocked = BlockedList::parse("[[blocked]]\nid = \"a\"\nversions = [\"1.0.0\"]\nreason = \"malware\"\n[[blocked]]\nid = \"b\"\nreason = \" \"\nversions = []\n").unwrap();
        assert_eq!(blocked.blocked[0].versions, Some(vec!["1.0.0".parse().unwrap()]));
        assert_eq!(blocked.validate(), ["b: reason must not be empty", "b: versions is empty; leave it out to block every version"]);
    }

    #[test]
    fn added_permissions() {
        let manifest = |extra: &str| Manifest::parse(&format!("id = \"x\"\nname = \"X\"\nversion = \"1.0.0\"\napi = \"1.0\"\n{extra}")).unwrap();
        let old = Permissions::of(&manifest("capabilities = [\"network\"]\nnetwork_hosts = [\"a.com\"]"));
        let new = Permissions::of(&manifest("capabilities = [\"network\", \"process\"]\nnetwork_hosts = [\"a.com\", \"b.com\"]\nprocess_programs = [\"git\"]"));
        let added = new.added_since(Some(&old));
        assert_eq!(added.capabilities, ["process"]);
        assert_eq!(added.network_hosts, ["b.com"]);
        assert_eq!(added.process_programs, ["git"]);
        assert!(added.ssh_programs.is_empty());
        assert_eq!(new.added_since(None), new);
        assert!(old.added_since(Some(&new)).is_empty());
    }
}
