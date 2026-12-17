//! Embeds the plugin templates of `templates` for `tabby-plugin new`.

use std::path::{Path, PathBuf};

fn files(root: &Path, dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<_> = std::fs::read_dir(dir).expect("templates folder").filter_map(Result::ok).map(|e| e.path()).collect();
    entries.sort();
    for path in entries {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        if name.starts_with("target") || name.starts_with('.') || name == "Cargo.lock" {
            continue;
        }
        if path.is_dir() {
            files(root, &path, out);
        } else {
            out.push(path.strip_prefix(root).expect("under the template").to_path_buf());
        }
    }
}

fn main() {
    let templates = Path::new(env!("CARGO_MANIFEST_DIR")).join("templates").canonicalize().expect("templates folder");
    println!("cargo:rerun-if-changed={}", templates.display());
    let mut code = String::from("pub const TEMPLATES: &[(&str, &[(&str, &str)])] = &[\n");
    let mut names: Vec<_> = std::fs::read_dir(&templates).expect("templates").filter_map(Result::ok).map(|e| e.path()).filter(|p| p.is_dir()).collect();
    names.sort();
    for dir in names {
        let name = dir.file_name().unwrap().to_string_lossy().into_owned();
        let mut list = Vec::new();
        files(&dir, &dir, &mut list);
        code.push_str(&format!("    ({name:?}, &[\n"));
        for file in list {
            let path = dir.join(&file);
            println!("cargo:rerun-if-changed={}", path.display());
            let shown = if file == Path::new("Cargo.toml.in") { "Cargo.toml".into() } else { file.to_string_lossy().replace('\\', "/") };
            code.push_str(&format!("        ({shown:?}, include_str!({:?})),\n", path.to_string_lossy()));
        }
        code.push_str("    ]),\n");
    }
    code.push_str("];\n");
    let out = Path::new(&std::env::var("OUT_DIR").unwrap()).join("templates.rs");
    std::fs::write(out, code).unwrap();
}
