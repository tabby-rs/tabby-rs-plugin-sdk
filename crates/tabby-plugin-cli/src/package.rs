//! Reading a package (`tabby-plugin check <package>`, the registry): it is unpacked into a new
//! temporary folder as the application unpacks it, with `plugin.toml` at its root or in its single
//! top-level folder; only files and folders, paths inside the package, at most [`MAX_ENTRIES`]
//! entries and [`MAX_UNPACKED`] bytes. Nothing in it is run.

use std::collections::BTreeMap;
use std::io::Read as _;
use std::path::{Component, Path, PathBuf};

use anyhow::{Context, Result, bail};
use sha2::{Digest, Sha256};
use tabby_plugin_manifest::{MANIFEST_FILE, locale_files};

use crate::check::{self, Report};
use crate::project::Project;

/// Largest total size of the files of an unpacked package.
pub const MAX_UNPACKED: u64 = 256 << 20;
/// Most entries (files and folders) of a package.
pub const MAX_ENTRIES: usize = 10_000;

/// Lowercase hex SHA-256 of `bytes`.
pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// An unpacked package; the files are removed when it is dropped.
pub struct Unpacked {
    _root: tempfile::TempDir,
    pub project: Project,
}

impl Unpacked {
    /// Unpacks the package `bytes` (gzip-compressed tar) and reads its manifest.
    pub fn new(bytes: &[u8]) -> Result<Self> {
        let root = tempfile::Builder::new().prefix("tabby-plugin-").tempdir().context("creating a temporary folder")?;
        unpack(bytes, root.path())?;
        let dir = plugin_dir(root.path())?;
        let project = Project::open(&dir)?;
        Ok(Unpacked { _root: root, project })
    }

    /// The checks of `tabby-plugin check` ([`check::check_package`]), the component being the
    /// manifest's `wasm` in the package.
    pub fn check(&self) -> Result<Report> {
        check::check_package(&self.project)
    }

    /// The `locales/<code>.po` files, by code.
    pub fn locales(&self) -> Result<BTreeMap<String, String>> {
        locale_files(&self.project.dir)
            .into_iter()
            .map(|(code, path)| Ok((code, std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?)))
            .collect()
    }
}

fn unpack(archive: &[u8], dest: &Path) -> Result<()> {
    let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(archive));
    let (mut total, mut count) = (0u64, 0usize);
    for entry in tar.entries().context("not a .tar.gz package")? {
        let mut entry = entry.context("not a .tar.gz package")?;
        count += 1;
        if count > MAX_ENTRIES {
            bail!("the package has more than {MAX_ENTRIES} entries");
        }
        let path = entry.path().context("not a .tar.gz package")?.into_owned();
        if !path.components().all(|c| matches!(c, Component::Normal(_) | Component::CurDir)) {
            bail!("{}: paths must stay inside the package", path.display());
        }
        let kind = entry.header().entry_type();
        let target = dest.join(&path);
        if kind.is_dir() {
            std::fs::create_dir_all(&target).with_context(|| format!("creating {}", target.display()))?;
            continue;
        }
        if !kind.is_file() {
            bail!("{}: only files and folders are allowed", path.display());
        }
        total += entry.size();
        if total > MAX_UNPACKED {
            bail!("the unpacked package is larger than {} MiB", MAX_UNPACKED >> 20);
        }
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
        }
        let mut file = std::fs::File::create(&target).with_context(|| format!("writing {}", target.display()))?;
        let size = entry.size();
        let copied = std::io::copy(&mut (&mut entry).take(size), &mut file).context("not a .tar.gz package")?;
        if copied != size {
            bail!("{}: the package is truncated", path.display());
        }
    }
    Ok(())
}

/// The folder holding `plugin.toml`: `root`, or its only entry when that is a folder.
fn plugin_dir(root: &Path) -> Result<PathBuf> {
    let has_manifest = |dir: &Path| dir.join(MANIFEST_FILE).is_file();
    if has_manifest(root) {
        return Ok(root.to_owned());
    }
    let entries: Vec<PathBuf> = std::fs::read_dir(root)?.filter_map(|e| e.ok().map(|e| e.path())).collect();
    match entries.as_slice() {
        [only] if has_manifest(only) => Ok(only.clone()),
        _ => bail!("the package has no {MANIFEST_FILE} at its root"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tar_gz(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut builder = tar::Builder::new(flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast()));
        for (name, data) in entries {
            let mut header = tar::Header::new_gnu();
            header.set_size(data.len() as u64);
            header.set_mode(0o644);
            header.set_entry_type(tar::EntryType::Regular);
            builder.append_data(&mut header, name, *data).unwrap();
        }
        builder.into_inner().unwrap().finish().unwrap()
    }

    #[test]
    fn reads_packages_as_the_application_does() {
        let manifest = b"id = \"demo\"\nname = \"Demo\"\nversion = \"1.0.0\"\napi = \"1.0\"\ndescription = \"Demo\"\n";
        let package = Unpacked::new(&tar_gz(&[("demo/plugin.toml", manifest), ("demo/locales/zh-CN.po", "msgid \"Demo\"\nmsgstr \"演示\"\n".as_bytes())])).unwrap();
        assert_eq!(package.project.manifest.id, "demo");
        assert_eq!(package.locales().unwrap().keys().collect::<Vec<_>>(), ["zh-CN"]);
        let report = package.check().unwrap();
        assert!(report.errors.is_empty() && report.warnings.is_empty(), "{report:?}");

        // Without the sources, the texts of the code are not known: no entry is unused, every
        // untranslated one is reported; the other checks of the translations stay.
        let po = "msgid \"Demo\"\nmsgstr \"演示\"\n\nmsgid \"From the code\"\nmsgstr \"\"\n\nmsgid \"{n} files\"\nmsgstr \"{count} 个文件\"\n";
        let package = Unpacked::new(&tar_gz(&[("plugin.toml", manifest), ("locales/zh-CN.po", po.as_bytes()), ("locales/de-DE.po", b"")])).unwrap();
        let report = package.check().unwrap();
        assert!(!report.warnings.iter().any(|w| w.contains("is not used")), "{:?}", report.warnings);
        assert!(report.warnings.iter().any(|w| w == "locales/zh-CN.po: \"From the code\" is not translated"), "{:?}", report.warnings);
        assert!(report.warnings.iter().any(|w| w == "locales/de-DE.po: \"Demo\" is missing"), "{:?}", report.warnings);
        assert!(report.errors.iter().any(|e| e.contains("has the arguments")), "{:?}", report.errors);

        // The component the manifest names must be in the package, and be one.
        let with_wasm = b"id = \"demo\"\nname = \"Demo\"\nversion = \"1.0.0\"\napi = \"1.0\"\nwasm = \"plugin.wasm\"\n";
        let package = Unpacked::new(&tar_gz(&[("plugin.toml", with_wasm), ("plugin.wasm", b"\0asm")])).unwrap();
        assert!(package.check().unwrap().errors.iter().any(|e| e.contains("plugin.wasm")));
        assert!(Unpacked::new(&tar_gz(&[("plugin.toml", with_wasm)])).unwrap().check().unwrap().errors[0].contains("plugin.wasm"));

        assert!(Unpacked::new(b"not gzip").is_err());
        let no_manifest = Unpacked::new(&tar_gz(&[("a/plugin.toml", manifest), ("b.txt", b"")])).err().unwrap();
        assert!(no_manifest.to_string().contains("no plugin.toml"), "{no_manifest}");
    }
}
