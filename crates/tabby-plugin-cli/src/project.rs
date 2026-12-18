//! A plugin project: its folder with `plugin.toml`, and where its built component is.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};
use tabby_plugin_manifest::Manifest;

/// The Rust target plugins are built for.
pub const TARGET: &str = "wasm32-wasip2";

pub struct Project {
    pub dir: PathBuf,
    pub manifest: Manifest,
}

impl Project {
    pub fn open(dir: &Path) -> Result<Self> {
        let manifest = Manifest::read(dir).map_err(anyhow::Error::msg)?;
        Ok(Project { dir: dir.to_path_buf(), manifest })
    }

    /// The component: `wasm` when given, else the release build of the folder's crate
    /// (`<target dir>/wasm32-wasip2/release/<crate>.wasm`) for Cargo projects; otherwise the
    /// manifest's `wasm` file in the folder. `None` for a plugin without `wasm`.
    pub fn component(&self, wasm: Option<&Path>) -> Result<Option<PathBuf>> {
        let Some(declared) = &self.manifest.wasm else {
            if let Some(wasm) = wasm {
                bail!("--wasm {} given, but {} has no wasm", wasm.display(), tabby_plugin_manifest::MANIFEST_FILE);
            }
            return Ok(None);
        };
        if let Some(wasm) = wasm {
            return Ok(Some(wasm.to_path_buf()));
        }
        if self.dir.join("Cargo.toml").is_file() {
            let built = self.built_component()?;
            if built.is_file() {
                return Ok(Some(built));
            }
            bail!("{} is not built: run `cargo build --target {TARGET} --release` in {}", built.display(), self.dir.display());
        }
        let file = self.dir.join(declared);
        if !file.is_file() {
            bail!("{}: no such file", file.display());
        }
        Ok(Some(file))
    }

    /// `tabby-plugin build`: runs `cargo build --target wasm32-wasip2 --release` on the folder's
    /// crate and copies the component to the manifest's `wasm` when that is another file whose
    /// contents differ. Returns the component built and the file it was copied to, if any.
    pub fn build(&self) -> Result<(PathBuf, Option<PathBuf>)> {
        let Some(declared) = &self.manifest.wasm else {
            bail!("{} has no wasm: the plugin has no component to build", tabby_plugin_manifest::MANIFEST_FILE);
        };
        let manifest_path = self.dir.join("Cargo.toml");
        if !manifest_path.is_file() {
            bail!("{} has no Cargo.toml", self.dir.display());
        }
        let status = Command::new(cargo())
            .args(["build", "--target", TARGET, "--release", "--manifest-path"])
            .arg(&manifest_path)
            .status()
            .context("running cargo build")?;
        if !status.success() {
            bail!("cargo build failed");
        }
        let built = self.built_component()?;
        let target = self.dir.join(declared);
        if target.canonicalize().ok() == Some(built.canonicalize()?) {
            return Ok((built, None));
        }
        let bytes = std::fs::read(&built).with_context(|| format!("reading {}", built.display()))?;
        if std::fs::read(&target).ok().as_ref() == Some(&bytes) {
            return Ok((built, None));
        }
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
        }
        std::fs::write(&target, &bytes).with_context(|| format!("writing {}", target.display()))?;
        Ok((built, Some(target)))
    }

    /// Where `cargo build --target wasm32-wasip2 --release` writes the crate's component.
    fn built_component(&self) -> Result<PathBuf> {
        let output = Command::new(cargo())
            .args(["metadata", "--no-deps", "--format-version", "1", "--manifest-path"])
            .arg(self.dir.join("Cargo.toml"))
            .output()
            .context("running cargo metadata")?;
        if !output.status.success() {
            bail!("cargo metadata: {}", String::from_utf8_lossy(&output.stderr).trim());
        }
        let metadata: serde_json::Value = serde_json::from_slice(&output.stdout).context("reading cargo metadata")?;
        let target_dir = metadata["target_directory"].as_str().context("cargo metadata has no target_directory")?;
        let manifest_path = self.dir.join("Cargo.toml").canonicalize()?;
        let package = metadata["packages"]
            .as_array()
            .into_iter()
            .flatten()
            // Both canonical: on Windows `canonicalize` gives a `\\?\` path, cargo a plain one.
            .find(|p| p["manifest_path"].as_str().is_some_and(|m| Path::new(m).canonicalize().is_ok_and(|m| m == manifest_path)))
            .context("the folder's crate is not in cargo metadata")?;
        let name = package["targets"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|t| t["kind"].as_array().is_some_and(|k| k.iter().any(|k| k == "cdylib")))
            .and_then(|t| t["name"].as_str())
            .context("the crate has no cdylib target (crate-type = [\"cdylib\"])")?;
        Ok(Path::new(target_dir).join(TARGET).join("release").join(format!("{}.wasm", name.replace('-', "_"))))
    }
}

/// The cargo of `CARGO` (set when run by cargo), else the one on the `PATH`.
fn cargo() -> String {
    std::env::var("CARGO").unwrap_or_else(|_| "cargo".into())
}
