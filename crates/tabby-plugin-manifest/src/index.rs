//! The plugin index `index.json`, format 2, generated from the registry ([`crate::registry`]) and
//! the packages it lists, signed with minisign (`index.json.minisig` beside it).
//!
//! ```json
//! {
//!   "format": 2,
//!   "generated": "2026-12-17T08:00:00Z",
//!   "blocked": [{ "id": "bad-plugin", "versions": ["1.0.0"], "reason": "…" }],
//!   "plugins": [{
//!     "id": "highlight", "name": "Highlight", "description": "…", "authors": ["…"],
//!     "license": "MIT", "homepage": "https://…", "repository": "https://github.com/…",
//!     "official": true,
//!     "translations": { "zh-CN": { "description": "…" } },
//!     "versions": [{
//!       "version": "1.0.0", "api": "1.0", "app": ">=0.3.0",
//!       "url": "packages/highlight/highlight-1.0.0.tar.gz",
//!       "sha256": "…", "size": 12345, "yanked": false, "capabilities": ["terminal-transform"],
//!       "network_hosts": [], "process_programs": [], "ssh_programs": []
//!     }]
//!   }]
//! }
//! ```
//!
//! Every registered version is listed, packages at [`package_path`] relative to the index.
//! `repository` is the registry's; the name, description and other details of a plugin are those
//! of the manifest of its latest version that is not yanked; `translations` holds, by language
//! code, that version's description in the language, from its `locales/<code>.po`. A version's
//! `api`, `app` (left out when the manifest has none), capabilities and hosts are those of its
//! manifest. Readers skip fields they do not know.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::registry::{Blocked, Entry, EntryVersion};
use crate::{LANGUAGES, Manifest};

/// The index format.
pub const FORMAT: u32 = 2;
/// Folder beside the index holding the packages, `<id>/<id>-<version>.tar.gz`.
pub const PACKAGES_DIR: &str = "packages";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Index {
    pub format: u32,
    /// When it was generated, RFC 3339 in UTC (`2026-12-17T08:00:00Z`).
    pub generated: String,
    #[serde(default)]
    pub blocked: Vec<Blocked>,
    pub plugins: Vec<IndexPlugin>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IndexPlugin {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub authors: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub homepage: Option<String>,
    /// The registry's repository of the plugin.
    pub repository: String,
    /// Listed in the registry's `official.toml`.
    #[serde(default)]
    pub official: bool,
    /// The description in other languages, by language code.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub translations: BTreeMap<String, Localized>,
    /// By version, lowest first.
    pub versions: Vec<IndexVersion>,
}

/// A plugin's texts in one language; empty when not translated.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Localized {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IndexVersion {
    pub version: semver::Version,
    /// The manifest's API (`1.0`).
    pub api: String,
    /// The manifest's `app`, the application versions the plugin runs on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<semver::VersionReq>,
    /// The package, relative to the index.
    pub url: String,
    /// Lowercase hex SHA-256 of the package.
    pub sha256: String,
    /// Package size in bytes.
    pub size: u64,
    #[serde(default)]
    pub yanked: bool,
    /// The manifest's capabilities; names a reader does not know are kept as they are.
    #[serde(default)]
    pub capabilities: Vec<String>,
    #[serde(default)]
    pub network_hosts: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub process_programs: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ssh_programs: Vec<String>,
}

/// A registered version with what its package holds.
pub struct Package<'a> {
    pub version: &'a EntryVersion,
    pub manifest: &'a Manifest,
    /// The package's `locales/<code>.po` files, by code.
    pub locales: &'a BTreeMap<String, String>,
}

/// The package of version `version` of plugin `id`, relative to the index.
pub fn package_path(id: &str, version: &semver::Version) -> String {
    format!("{PACKAGES_DIR}/{id}/{id}-{version}.tar.gz")
}

impl IndexPlugin {
    /// The plugin of registry entry `entry`, with the packages of its versions. `None` without
    /// packages.
    pub fn new(entry: &Entry, packages: &[Package], official: bool) -> Option<Self> {
        let latest = entry.latest()?;
        let details = packages.iter().find(|p| p.version.version == latest.version)?;
        let m = details.manifest;
        let mut versions: Vec<IndexVersion> = packages
            .iter()
            .map(|p| IndexVersion {
                version: p.version.version.clone(),
                api: p.manifest.api.clone(),
                app: p.manifest.app.clone(),
                url: package_path(&entry.id, &p.version.version),
                sha256: p.version.sha256.clone(),
                size: p.version.size,
                yanked: p.version.yanked,
                capabilities: p.manifest.capabilities.iter().map(ToString::to_string).collect(),
                network_hosts: p.manifest.network_hosts.clone(),
                process_programs: p.manifest.process_programs.clone(),
                ssh_programs: p.manifest.ssh_programs.clone(),
            })
            .collect();
        versions.sort_by(|a, b| a.version.cmp(&b.version));
        Some(IndexPlugin {
            id: entry.id.clone(),
            name: m.name.clone(),
            description: m.description.clone(),
            authors: m.authors.clone(),
            license: m.license.clone(),
            homepage: m.meta.get("homepage").and_then(|h| h.as_str()).map(str::to_string),
            repository: entry.repository.clone(),
            official,
            translations: descriptions(m, details.locales)
                .into_iter()
                .map(|(code, description)| (code, Localized { description }))
                .collect(),
            versions,
        })
    }
}

/// The manifest's description in each language of the application whose `.po` in `locales`
/// translates it: the language's translation over the `en-US` one.
pub fn descriptions(manifest: &Manifest, locales: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    let lookup = |source: &str| {
        crate::po::entries(source)
            .into_iter()
            .rfind(|e| e.ctxt.is_none() && e.id == manifest.description && !e.text.is_empty())
            .map(|e| e.text)
    };
    let en_us = locales.get("en-US").and_then(|source| lookup(source));
    locales
        .iter()
        .filter(|(code, _)| LANGUAGES.iter().any(|l| l.code == code.as_str()))
        .filter_map(|(code, source)| Some((code.clone(), lookup(source).or_else(|| en_us.clone())?)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugins_from_registry_entries_and_packages() {
        let manifest = |version: &str, extra: &str| {
            Manifest::parse(&format!(
                "id = \"demo\"\nname = \"Demo {version}\"\nversion = \"{version}\"\napi = \"1.0\"\ndescription = \"Does things\"\nauthors = [\"A\"]\nlicense = \"MIT\"\n{extra}\n[meta]\nhomepage = \"https://demo.example\"\n"
            ))
            .unwrap()
        };
        let entry = Entry::parse(&format!(
            "id = \"demo\"\nrepository = \"https://github.com/o/demo\"\n{}{}",
            "[[versions]]\nversion = \"1.1.0\"\nurl = \"https://h/2\"\nsha256 = \"bb\"\nsize = 2\nyanked = true\n",
            "[[versions]]\nversion = \"1.0.0\"\nurl = \"https://h/1\"\nsha256 = \"aa\"\nsize = 1\n",
        ))
        .unwrap();
        let (old, new) = (manifest("1.0.0", "capabilities = [\"network\"]\nnetwork_hosts = [\"a.com\"]"), manifest("1.1.0", "app = \">=0.4.0\"\nprocess_programs = [\"git\"]\ncapabilities = [\"process\"]"));
        let locales = BTreeMap::from([
            ("zh-CN".to_string(), "msgid \"Does things\"\nmsgstr \"做事\"\n".to_string()),
            ("en-US".to_string(), "msgid \"Does things\"\nmsgstr \"Does things well\"\n".to_string()),
            ("de-DE".to_string(), "msgid \"Other\"\nmsgstr \"Andere\"\n".to_string()),
            ("xx-XX".to_string(), "msgid \"Does things\"\nmsgstr \"?\"\n".to_string()),
        ]);
        let packages = [
            Package { version: &entry.versions[0], manifest: &new, locales: &BTreeMap::new() },
            Package { version: &entry.versions[1], manifest: &old, locales: &locales },
        ];
        let plugin = IndexPlugin::new(&entry, &packages, true).unwrap();
        // The details are those of 1.0.0, the latest version not yanked.
        assert_eq!((plugin.name.as_str(), plugin.homepage.as_deref(), plugin.official), ("Demo 1.0.0", Some("https://demo.example"), true));
        assert_eq!(plugin.repository, "https://github.com/o/demo");
        let translations: Vec<(&str, &str)> = plugin.translations.iter().map(|(c, l)| (c.as_str(), l.description.as_str())).collect();
        assert_eq!(translations, [("de-DE", "Does things well"), ("en-US", "Does things well"), ("zh-CN", "做事")]);
        let versions: Vec<(String, &str, bool)> = plugin.versions.iter().map(|v| (v.version.to_string(), v.url.as_str(), v.yanked)).collect();
        assert_eq!(
            versions,
            [
                ("1.0.0".to_string(), "packages/demo/demo-1.0.0.tar.gz", false),
                ("1.1.0".to_string(), "packages/demo/demo-1.1.0.tar.gz", true)
            ]
        );
        assert_eq!((plugin.versions[0].sha256.as_str(), plugin.versions[0].size), ("aa", 1));
        assert_eq!(plugin.versions[1].process_programs, ["git"]);
        assert_eq!((plugin.versions[0].app.as_ref(), plugin.versions[1].app.as_ref().map(ToString::to_string)), (None, Some(">=0.4.0".into())));
        assert_eq!(plugin.versions[0].network_hosts, ["a.com"]);

        let index = Index { format: FORMAT, generated: "2026-12-17T08:00:00Z".into(), blocked: Vec::new(), plugins: vec![plugin] };
        let json = serde_json::to_value(&index).unwrap();
        assert_eq!(json["format"], 2);
        assert_eq!(json["plugins"][0]["official"], true);
        assert_eq!(json["plugins"][0]["versions"][0]["yanked"], false);
        // `app` is written only when the manifest has one.
        assert!(json["plugins"][0]["versions"][0].get("app").is_none());
        assert_eq!(json["plugins"][0]["versions"][1]["app"], ">=0.4.0");
        assert_eq!(serde_json::from_value::<Index>(json).unwrap(), index);
    }

    /// Readers skip the fields they do not know, the way readers before `app` (Tabby RS 0.3.0)
    /// read an index with it; an index without `app` reads as having no requirement.
    #[test]
    fn unknown_fields_are_skipped() {
        let json = r#"{"format": 2, "generated": "2026-12-17T08:00:00Z", "future": 1, "plugins": [
            {"id": "demo", "name": "Demo", "repository": "https://github.com/o/demo", "future": {"a": 1},
             "versions": [
                {"version": "1.0.0", "api": "1.0", "url": "a.tar.gz", "sha256": "aa", "size": 1, "future": [1]},
                {"version": "1.1.0", "api": "1.0", "app": ">=0.4.0", "url": "b.tar.gz", "sha256": "bb", "size": 2}
             ]}
        ]}"#;
        let index: Index = serde_json::from_str(json).unwrap();
        let versions = &index.plugins[0].versions;
        assert!(versions[0].app.is_none());
        assert_eq!(versions[1].app.as_ref().unwrap().to_string(), ">=0.4.0");
    }
}
