//! `tabby-plugin pack`: the plugin as the package "Install from file" and the plugin index take,
//! a gzip-compressed tar of the plugin folder's files with `plugin.toml` at its root: the
//! manifest, the files it refers to (the component under its `wasm` name), the translations
//! (`locales/*.po`) and the top-level `LICENSE*`, `LICENCE*`, `COPYING*`, `README*` files.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use sha2::{Digest, Sha256};
use tabby_plugin_manifest::{LOCALES_DIR, MANIFEST_FILE, locale_files};

use crate::project::Project;

/// Largest package the application reads.
pub const MAX_PACKAGE: u64 = 64 << 20;

/// The package's bytes.
pub fn package(project: &Project, wasm: Option<&Path>) -> Result<Vec<u8>> {
    let dir = &project.dir;
    // Path in the package, file on disk.
    let mut files: Vec<(PathBuf, PathBuf)> = vec![(PathBuf::from(MANIFEST_FILE), dir.join(MANIFEST_FILE))];
    for (field, path) in project.manifest.files() {
        let source = if field == "wasm" { project.component(wasm)?.context("component")? } else { dir.join(path) };
        files.push((path.to_path_buf(), source));
    }
    for (_, path) in locale_files(dir) {
        let name = path.file_name().context("locale file name")?;
        files.push((Path::new(LOCALES_DIR).join(name), path.clone()));
    }
    for entry in std::fs::read_dir(dir).with_context(|| format!("reading {}", dir.display()))?.filter_map(Result::ok) {
        let name = entry.file_name().to_string_lossy().to_uppercase();
        let notice = ["LICENSE", "LICENCE", "COPYING", "README"].iter().any(|prefix| name.starts_with(prefix));
        if notice && entry.file_type().is_ok_and(|t| t.is_file()) {
            files.push((PathBuf::from(entry.file_name()), entry.path()));
        }
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));
    files.dedup_by(|a, b| a.0 == b.0);
    let mut builder = tar::Builder::new(flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best()));
    for (name, source) in &files {
        let data = std::fs::read(source).with_context(|| format!("reading {}", source.display()))?;
        let mut header = tar::Header::new_gnu();
        header.set_size(data.len() as u64);
        header.set_mode(0o644);
        header.set_entry_type(tar::EntryType::Regular);
        let name = name.to_string_lossy().replace('\\', "/");
        builder.append_data(&mut header, &name, data.as_slice()).with_context(|| format!("packing {name}"))?;
    }
    Ok(builder.into_inner()?.finish()?)
}

/// Writes `<out>/<id>-<version>.tar.gz`; returns it and its SHA-256.
pub fn pack(project: &Project, wasm: Option<&Path>, out: &Path) -> Result<(PathBuf, String)> {
    let bytes = package(project, wasm)?;
    if bytes.len() as u64 > MAX_PACKAGE {
        bail!("the package is larger than {} MiB", MAX_PACKAGE >> 20);
    }
    std::fs::create_dir_all(out).with_context(|| format!("creating {}", out.display()))?;
    let file = out.join(format!("{}-{}.tar.gz", project.manifest.id, project.manifest.version));
    std::fs::write(&file, &bytes).with_context(|| format!("writing {}", file.display()))?;
    let sha256 = Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
    Ok((file, sha256))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn packs_the_files_of_the_manifest() {
        let dir = std::env::temp_dir().join(format!("tabby-plugin-pack-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("locales")).unwrap();
        std::fs::create_dir_all(dir.join("themes")).unwrap();
        std::fs::write(
            dir.join(MANIFEST_FILE),
            "id = \"demo\"\nname = \"Demo\"\nversion = \"1.2.3\"\napi = \"1.0\"\nwasm = \"plugin.wasm\"\n[[contributes.color_schemes]]\npath = \"themes/dark.toml\"\n",
        )
        .unwrap();
        std::fs::write(dir.join("themes/dark.toml"), "x").unwrap();
        std::fs::write(dir.join("locales/zh-CN.po"), "").unwrap();
        std::fs::write(dir.join("README.md"), "readme").unwrap();
        std::fs::write(dir.join("notes.txt"), "not packed").unwrap();
        let built = dir.join("built.wasm");
        std::fs::write(&built, b"\0asm").unwrap();

        let project = Project::open(&dir).unwrap();
        let (file, sha256) = pack(&project, Some(&built), &dir.join("dist")).unwrap();
        assert_eq!(file, dir.join("dist/demo-1.2.3.tar.gz"));
        assert_eq!(sha256.len(), 64);

        let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(std::fs::File::open(&file).unwrap()));
        let mut entries = Vec::new();
        for entry in archive.entries().unwrap() {
            let mut entry = entry.unwrap();
            let mut data = Vec::new();
            entry.read_to_end(&mut data).unwrap();
            entries.push((entry.path().unwrap().to_string_lossy().into_owned(), data));
        }
        let names: Vec<&str> = entries.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, ["README.md", "locales/zh-CN.po", "plugin.toml", "plugin.wasm", "themes/dark.toml"]);
        assert_eq!(entries[3].1, b"\0asm");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
