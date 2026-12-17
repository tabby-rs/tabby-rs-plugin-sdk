//! `tabby-plugin registry`: the plugin registry repository, for the index maintainers.
//!
//! - [`check`] checks the registry entries (all, or those changed against a base checkout of the
//!   repository): their fields, the packages they list (downloaded, size and SHA-256 compared,
//!   checked as `tabby-plugin check` does), and against the base, that only versions were added
//!   or yanked; it lists the permissions new versions add and the changes of `official.toml` and
//!   `blocked.toml`, as Markdown
//! - [`index`] downloads every registered package into `<out>/packages/` and writes
//!   `<out>/index.json` (format 2, [`tabby_plugin_manifest::index`])
//!
//! Nothing in the packages is run.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;

use anyhow::{Context, Result, bail};
use tabby_plugin_manifest::Manifest;
use tabby_plugin_manifest::index::{FORMAT, Index, IndexPlugin, Package, package_path};
use tabby_plugin_manifest::registry::{
    BLOCKED_FILE, Blocked, BlockedList, Entry, EntryVersion, OFFICIAL_FILE, Official, Permissions, REGISTRY_DIR,
};

use crate::check::Report;
use crate::download::{Downloader, verify};
use crate::package::Unpacked;

/// A file of the registry: its text and what it parses to.
pub struct Source<T> {
    pub text: String,
    pub parsed: Result<T, String>,
}

impl<T> Source<T> {
    fn new(text: String, parse: impl Fn(&str) -> Result<T, String>) -> Self {
        let parsed = parse(&text);
        Source { text, parsed }
    }
}

/// A checkout of the registry repository.
pub struct Repo {
    /// `registry/<id>.toml`, by the file name without `.toml`.
    pub entries: BTreeMap<String, Source<Entry>>,
    pub official: Option<Source<Official>>,
    pub blocked: Option<Source<BlockedList>>,
}

impl Repo {
    /// Reads the checkout `dir`; without `registry/`, `official.toml` or `blocked.toml` (a
    /// repository before the first plugin) they are empty.
    pub fn read(dir: &Path) -> Result<Self> {
        let folder = dir.join(REGISTRY_DIR);
        let mut entries = BTreeMap::new();
        let files = match std::fs::read_dir(&folder) {
            Ok(files) => files.collect::<Result<Vec<_>, _>>()?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && dir.is_dir() => Vec::new(),
            Err(e) => return Err(e).with_context(|| format!("reading {}", folder.display())),
        };
        for file in files {
            let path = file.path();
            if !path.is_file() || path.extension().is_none_or(|ext| ext != "toml") {
                continue;
            }
            let Some(stem) = path.file_stem().map(|s| s.to_string_lossy().into_owned()) else { continue };
            let text = std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
            entries.insert(stem, Source::new(text, Entry::parse));
        }
        Ok(Repo { entries, official: optional(&dir.join(OFFICIAL_FILE), Official::parse)?, blocked: optional(&dir.join(BLOCKED_FILE), BlockedList::parse)? })
    }

    /// The ids of `official.toml`, when it parses.
    fn official_ids(&self) -> BTreeSet<String> {
        self.official.as_ref().and_then(|s| s.parsed.as_ref().ok()).map(|o| o.ids.iter().cloned().collect()).unwrap_or_default()
    }

    fn blocked_list(&self) -> Vec<Blocked> {
        self.blocked.as_ref().and_then(|s| s.parsed.as_ref().ok()).map(|b| b.blocked.clone()).unwrap_or_default()
    }

    /// The problems of `official.toml` and `blocked.toml`.
    fn list_errors(&self) -> (Vec<String>, Vec<String>) {
        let official = match &self.official {
            None => Vec::new(),
            Some(Source { parsed: Err(e), .. }) => vec![e.clone()],
            Some(Source { parsed: Ok(official), .. }) => {
                let mut errors = official.validate();
                errors.extend(official.ids.iter().filter(|id| !self.entries.contains_key(*id)).map(|id| format!("{id} is not in {REGISTRY_DIR}/")));
                errors
            }
        };
        let blocked = match &self.blocked {
            None => Vec::new(),
            Some(Source { parsed: Err(e), .. }) => vec![e.clone()],
            Some(Source { parsed: Ok(blocked), .. }) => blocked.validate(),
        };
        (official, blocked)
    }
}

fn optional<T>(path: &Path, parse: impl Fn(&str) -> Result<T, String>) -> Result<Option<Source<T>>> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(Source::new(text, parse))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| format!("reading {}", path.display())),
    }
}

/// The Markdown report of [`check`] and its number of errors.
pub struct CheckReport {
    pub markdown: String,
    pub errors: usize,
}

/// Markdown being written, counting the errors.
#[derive(Default)]
struct Markdown {
    text: String,
    errors: usize,
}

impl Markdown {
    fn line(&mut self, line: impl AsRef<str>) {
        self.text.push_str(line.as_ref());
        self.text.push('\n');
    }

    fn error(&mut self, message: impl AsRef<str>) {
        self.errors += 1;
        self.line(format!("- **error**: {}", plain(message.as_ref())));
    }

    fn warning(&mut self, message: impl AsRef<str>) {
        self.line(format!("- warning: {}", plain(message.as_ref())));
    }
}

/// `text` on one line, without HTML.
fn plain(text: &str) -> String {
    text.replace(['\r', '\n'], " ").replace('<', "&lt;")
}

/// `text` as inline code.
fn code(text: &str) -> String {
    format!("`{}`", plain(text).replace('`', "'"))
}

fn codes<'a>(items: impl IntoIterator<Item = &'a String>) -> String {
    items.into_iter().map(|item| code(item)).collect::<Vec<_>>().join(", ")
}

/// A package downloaded, read and checked.
struct Checked {
    manifest: Manifest,
    report: Report,
}

/// Downloads the package of `version` of `entry`, checks it and that its manifest has the entry's
/// id and version.
fn check_package(downloader: &Downloader, entry: &Entry, version: &EntryVersion) -> Result<Checked> {
    let bytes = downloader.package(version)?;
    let package = Unpacked::new(&bytes)?;
    let mut report = package.check()?;
    let manifest = package.project.manifest.clone();
    if manifest.id != entry.id {
        report.errors.push(format!("the package's plugin.toml has id {}, the registry entry {}", manifest.id, entry.id));
    }
    if manifest.version != version.version {
        report.errors.push(format!("the package's plugin.toml has version {}, the registry entry {}", manifest.version, version.version));
    }
    Ok(Checked { manifest, report })
}

/// Checks the registry in `dir`: every entry, or with `base` (the repository before the change)
/// the entries that changed. Nothing in the packages is run.
pub fn check(dir: &Path, base: Option<&Path>, downloader: &Downloader) -> Result<CheckReport> {
    let repo = Repo::read(dir)?;
    let base = base.map(Repo::read).transpose()?;
    let mut md = Markdown::default();
    let mut unchanged = 0;
    for (stem, source) in &repo.entries {
        let before = base.as_ref().map(|base| base.entries.get(stem));
        if let Some(Some(before)) = before
            && before.text == source.text
        {
            unchanged += 1;
            continue;
        }
        md.line(format!("\n## {}\n", plain(stem)));
        let status = match before {
            None => "",
            Some(None) => ", new plugin",
            Some(Some(_)) => ", changed",
        };
        md.line(format!("{}{status}\n", code(&format!("{REGISTRY_DIR}/{stem}.toml"))));
        let entry = match &source.parsed {
            Ok(entry) => entry,
            Err(e) => {
                md.error(e);
                continue;
            }
        };
        let errors = entry.validate(stem);
        if !errors.is_empty() {
            errors.iter().for_each(|e| md.error(e));
            continue;
        }
        md.line(format!("- repository: {}", plain(&entry.repository)));
        let before = before.flatten().and_then(|s| s.parsed.as_ref().ok());
        let mut versions: Vec<&EntryVersion> = match before {
            Some(before) => {
                let changes = entry.compare(before);
                changes.errors.iter().for_each(|e| md.error(e));
                for (version, yanked) in &changes.yanked {
                    md.line(format!("- {version}: {}", if *yanked { "yanked" } else { "no longer yanked" }));
                }
                changes.added.iter().filter_map(|v| entry.version(v)).collect()
            }
            None => entry.versions.iter().collect(),
        };
        versions.sort_by(|a, b| a.version.cmp(&b.version));
        if versions.is_empty() {
            md.line("- no new versions");
        }
        let mut manifests: BTreeMap<semver::Version, Manifest> = BTreeMap::new();
        for version in versions {
            md.line(format!("\n### {} {}\n", plain(&entry.id), version.version));
            match check_package(downloader, entry, version) {
                Err(e) => md.error(format!("{e:#}")),
                Ok(checked) => {
                    checked.report.errors.iter().for_each(|e| md.error(e));
                    checked.report.warnings.iter().for_each(|w| md.warning(w));
                    md.line(format!("- package: {} bytes, SHA-256 {}, api {}", version.size, version.sha256, plain(&checked.manifest.api)));
                    manifests.insert(version.version.clone(), checked.manifest);
                }
            }
            if base.is_some()
                && let Some(manifest) = manifests.get(&version.version)
            {
                let previous = entry.previous(&version.version);
                let previous_manifest = match previous {
                    None => None,
                    Some(p) => match manifests.get(&p.version) {
                        Some(m) => Some(m.clone()),
                        None => match downloader.package(p).and_then(|bytes| Unpacked::new(&bytes)) {
                            Ok(package) => Some(package.project.manifest),
                            Err(e) => {
                                md.error(format!("previous version {}: {e:#}", p.version));
                                continue;
                            }
                        },
                    },
                };
                let added = Permissions::of(manifest).added_since(previous_manifest.as_ref().map(Permissions::of).as_ref());
                let since = match previous {
                    Some(p) => format!("since {}", p.version),
                    None => "no earlier version that is not yanked".into(),
                };
                if added.is_empty() {
                    md.line(format!("- new permissions ({since}): none"));
                } else {
                    md.line(format!("- new permissions ({since}):"));
                    for (field, items) in added.lists() {
                        if !items.is_empty() {
                            md.line(format!("  - {field}: {}", codes(items)));
                        }
                    }
                }
                if let Some(p) = previous_manifest {
                    manifests.entry(p.version.clone()).or_insert(p);
                }
            }
        }
    }
    if let Some(base) = &base {
        for stem in base.entries.keys().filter(|stem| !repo.entries.contains_key(*stem)) {
            md.line(format!("\n## {}\n", plain(stem)));
            md.error(format!("{REGISTRY_DIR}/{stem}.toml was removed; yank its versions or block it in {BLOCKED_FILE} instead"));
        }
    }

    let (official_errors, blocked_errors) = repo.list_errors();
    let changed = |now: Option<&str>, before: Option<&str>| base.is_some() && now != before;
    let base_official = base.as_ref().and_then(|b| b.official.as_ref());
    if !official_errors.is_empty() || changed(repo.official.as_ref().map(|s| s.text.as_str()), base_official.map(|s| s.text.as_str())) {
        md.line(format!("\n## {OFFICIAL_FILE}\n"));
        official_errors.iter().for_each(|e| md.error(e));
        if let Some(base) = &base {
            let (now, before) = (repo.official_ids(), base.official_ids());
            let added: Vec<&String> = now.difference(&before).collect();
            let removed: Vec<&String> = before.difference(&now).collect();
            if !added.is_empty() {
                md.line(format!("- added: {}", codes(added)));
            }
            if !removed.is_empty() {
                md.line(format!("- removed: {}", codes(removed)));
            }
        }
    }
    let base_blocked = base.as_ref().and_then(|b| b.blocked.as_ref());
    if !blocked_errors.is_empty() || changed(repo.blocked.as_ref().map(|s| s.text.as_str()), base_blocked.map(|s| s.text.as_str())) {
        md.line(format!("\n## {BLOCKED_FILE}\n"));
        blocked_errors.iter().for_each(|e| md.error(e));
        if let Some(base) = &base {
            let (now, before) = (repo.blocked_list(), base.blocked_list());
            for b in now.iter().filter(|b| !before.contains(b)) {
                md.line(format!("- added: {}", blocked(b)));
            }
            for b in before.iter().filter(|b| !now.contains(b)) {
                md.line(format!("- removed: {}", blocked(b)));
            }
        }
    }

    let mut markdown = String::from("# Plugin registry check\n\n");
    let _ = writeln!(markdown, "{}", if md.errors == 0 { "No errors".to_string() } else { format!("**{} error(s)**", md.errors) });
    if base.is_some() {
        let _ = writeln!(markdown, "\nAgainst the base: {} entries changed, {unchanged} unchanged", repo.entries.len() - unchanged);
    }
    markdown.push_str(&md.text);
    Ok(CheckReport { markdown, errors: md.errors })
}

fn blocked(b: &Blocked) -> String {
    let versions = match &b.versions {
        Some(versions) => versions.iter().map(ToString::to_string).collect::<Vec<_>>().join(", "),
        None => "all versions".into(),
    };
    format!("{} ({versions}): {}", code(&b.id), plain(&b.reason))
}

/// Downloads every package the registry in `dir` lists into `<out>/packages/<id>/` (a package
/// already there with the registry's SHA-256 is kept) and writes `<out>/index.json`, generated at
/// `generated` (RFC 3339 UTC).
pub fn index(dir: &Path, out: &Path, generated: &str, downloader: &Downloader) -> Result<Index> {
    let repo = Repo::read(dir)?;
    let mut errors = Vec::new();
    for (stem, source) in &repo.entries {
        match &source.parsed {
            Ok(entry) => errors.extend(entry.validate(stem).into_iter().map(|e| format!("{REGISTRY_DIR}/{stem}.toml: {e}"))),
            Err(e) => errors.push(format!("{REGISTRY_DIR}/{stem}.toml: {e}")),
        }
    }
    let (official_errors, blocked_errors) = repo.list_errors();
    errors.extend(official_errors.into_iter().map(|e| format!("{OFFICIAL_FILE}: {e}")));
    errors.extend(blocked_errors.into_iter().map(|e| format!("{BLOCKED_FILE}: {e}")));
    if !errors.is_empty() {
        bail!("the registry has errors:\n{}", errors.join("\n"));
    }
    let official = repo.official_ids();
    let mut plugins = Vec::new();
    for source in repo.entries.values() {
        let entry = source.parsed.as_ref().expect("checked above");
        let mut read = Vec::new();
        for version in &entry.versions {
            let what = format!("{} {}", entry.id, version.version);
            let file = out.join(package_path(&entry.id, &version.version));
            let bytes = match std::fs::read(&file) {
                Ok(bytes) if verify(version, &bytes).is_ok() => bytes,
                _ => {
                    let bytes = downloader.package(version).with_context(|| what.clone())?;
                    std::fs::create_dir_all(file.parent().context("package folder")?)?;
                    std::fs::write(&file, &bytes).with_context(|| format!("writing {}", file.display()))?;
                    bytes
                }
            };
            let package = Unpacked::new(&bytes).with_context(|| what.clone())?;
            let manifest = package.project.manifest.clone();
            if manifest.id != entry.id || manifest.version != version.version {
                bail!("{what}: the package's plugin.toml is {} {}", manifest.id, manifest.version);
            }
            read.push((version, manifest, package.locales().with_context(|| what.clone())?));
        }
        let packages: Vec<Package> = read.iter().map(|(version, manifest, locales)| Package { version, manifest, locales }).collect();
        plugins.extend(IndexPlugin::new(entry, &packages, official.contains(&entry.id)));
    }
    let index = Index { format: FORMAT, generated: generated.to_string(), blocked: repo.blocked_list(), plugins };
    let path = out.join("index.json");
    std::fs::write(&path, serde_json::to_string_pretty(&index)? + "\n").with_context(|| format!("writing {}", path.display()))?;
    Ok(index)
}

/// RFC 3339 date and time `text` (`2026-12-17T16:00:00+08:00`) in UTC, whole seconds
/// (`2026-12-17T08:00:00Z`).
pub fn utc(text: &str) -> Result<String> {
    let invalid = || anyhow::anyhow!("{text:?} is not an RFC 3339 date and time such as 2026-12-17T08:00:00Z");
    let number = |range: std::ops::Range<usize>| -> Option<i64> {
        let part = text.get(range)?;
        part.bytes().all(|b| b.is_ascii_digit()).then(|| part.parse().ok())?
    };
    let bytes = text.as_bytes();
    if bytes.len() < 20 || bytes[4] != b'-' || bytes[7] != b'-' || !matches!(bytes[10], b'T' | b't') || bytes[13] != b':' || bytes[16] != b':' {
        return Err(invalid());
    }
    let field = |range| number(range).ok_or_else(invalid);
    let (year, month, day) = (field(0..4)?, field(5..7)?, field(8..10)?);
    let (hour, minute, second) = (field(11..13)?, field(14..16)?, field(17..19)?);
    let mut rest = &text[19..];
    if let Some(fraction) = rest.strip_prefix('.') {
        let digits = fraction.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 {
            return Err(invalid());
        }
        rest = &fraction[digits..];
    }
    let offset = match rest {
        "Z" | "z" => 0,
        _ if rest.len() == 6 && rest.as_bytes()[3] == b':' => {
            let sign = match rest.as_bytes()[0] {
                b'+' => 1,
                b'-' => -1,
                _ => return Err(invalid()),
            };
            let (h, m) = (number(text.len() - 5..text.len() - 3), number(text.len() - 2..text.len()));
            let (Some(h), Some(m)) = (h, m) else { return Err(invalid()) };
            if h > 23 || m > 59 {
                return Err(invalid());
            }
            sign * (h * 3600 + m * 60)
        }
        _ => return Err(invalid()),
    };
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let days_in_month = [31, if leap { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    if !(1..=12).contains(&month) || day < 1 || day > days_in_month[month as usize - 1] || hour > 23 || minute > 59 || second > 60 {
        return Err(invalid());
    }
    // A leap second is the last second of its minute.
    let seconds = days_from_civil(year, month, day) * 86_400 + hour * 3600 + minute * 60 + second.min(59) - offset;
    Ok(format_utc(seconds))
}

/// `seconds` since 1970-01-01T00:00:00Z as `YYYY-MM-DDTHH:MM:SSZ`.
pub fn format_utc(seconds: i64) -> String {
    let (days, time) = (seconds.div_euclid(86_400), seconds.rem_euclid(86_400));
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z", time / 3600, time % 3600 / 60, time % 60)
}

/// The current time as `YYYY-MM-DDTHH:MM:SSZ`.
pub fn now_utc() -> String {
    let seconds = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    format_utc(seconds)
}

/// Days since 1970-01-01 of a proleptic Gregorian date (Howard Hinnant's `days_from_civil`).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let day_of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let days = days + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days - era * 146_097;
    let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let mp = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (year_of_era + era * 400 + i64::from(month <= 2), month, day)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc3339_in_utc() {
        assert_eq!(utc("2026-12-17T08:00:00Z").unwrap(), "2026-12-17T08:00:00Z");
        assert_eq!(utc("2026-12-17T16:30:05.123+08:00").unwrap(), "2026-12-17T08:30:05Z");
        assert_eq!(utc("2024-02-29T23:00:00-02:00").unwrap(), "2024-03-01T01:00:00Z");
        assert_eq!(utc("1970-01-01T00:00:00Z").unwrap(), format_utc(0));
        for bad in ["2026-12-17", "2026-12-17 08:00:00Z", "2026-13-01T00:00:00Z", "2025-02-29T00:00:00Z", "2026-12-17T08:00:00", "2026-12-17T08:00:00+0800", "2026-12-17T08:00:00.Z"] {
            assert!(utc(bad).is_err(), "{bad}");
        }
        assert_eq!(format_utc(1_781_683_200), "2026-06-17T08:00:00Z");
        assert_eq!(now_utc().len(), 20);
    }
}
