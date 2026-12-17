//! `tabby-plugin`: create, build, check, pack and translate Tabby RS plugins; check the plugin
//! registry and generate the index from it.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Result, bail};
use tabby_plugin_cli::{check, download, i18n, new, pack, package, project, registry, sign};

const USAGE: &str = "\
usage: tabby-plugin <command> [<args>]

commands:
  new        create a plugin project from a template
  build      build the component and copy it to the manifest's wasm file
  check      check a plugin folder or package: manifest, component, translations
  pack       check, then write the plugin's package
  i18n       update the translation files
  registry   check the plugin registry, or generate the index from it (index maintainers)
  help       print this help, or a command's: tabby-plugin help <command>

`tabby-plugin <command> --help` prints a command's usage and options.";

const NEW: &str = "\
usage: tabby-plugin new <template> <dir> [--id <id>] [--name <name>] [--sdk <path>]

Creates a plugin project in <dir>, which must be empty or not exist.

arguments:
  <template>     the project template: {templates}
  <dir>          the project folder

options:
  --id <id>      the plugin id and crate name; the folder name by default
  --name <name>  the plugin name shown to users; the id in title case by default
  --sdk <path>   depend on the SDK checkout at <path> instead of crates.io";

const BUILD: &str = "\
usage: tabby-plugin build [<dir>]

Runs `cargo build --target wasm32-wasip2 --release` on the plugin's crate, then copies the
component to the manifest's wasm path when that is another file and its contents differ. Tabby RS
reloads a plugin of a development folder when the file changes.

arguments:
  <dir>   the plugin folder, with plugin.toml and Cargo.toml; the current folder by default";

const CHECK: &str = "\
usage: tabby-plugin check [<dir> | <package.tar.gz>] [--wasm <file>]

Checks the manifest, the component's exports and imports against it, and the translations.
Prints errors and warnings; exits with 1 when there are errors.

arguments:
  <dir>             the plugin folder (with plugin.toml); the current folder by default
  <package.tar.gz>  a package: it is unpacked to a temporary folder and its manifest's wasm
                    file is the component

options:
  --wasm <file>     the component to check; by default the crate's
                    `cargo build --target wasm32-wasip2 --release` output for a folder with a
                    Cargo.toml, else the manifest's wasm file";

const PACK: &str = "\
usage: tabby-plugin pack [<dir>] [--wasm <file>] [--out <dir>]

Runs the checks of `check`, then writes <out>/<id>-<version>.tar.gz and prints its SHA-256. The
package holds plugin.toml, the files it refers to, locales/*.po and the top-level LICENSE*,
LICENCE*, COPYING* and README* files.

arguments:
  <dir>          the plugin folder; the current folder by default

options:
  --wasm <file>  the component to package, as for `check`
  --out <dir>    where to write the package; dist/ in the plugin folder by default";

const I18N: &str = "\
usage: tabby-plugin i18n [<dir>] [--lang <code>]...

Writes locales/messages.pot with the texts of the manifest and the sources, updates the
locales/*.po files and reports missing, untranslated and unused entries.

arguments:
  <dir>          the plugin folder; the current folder by default

options:
  --lang <code>  also create locales/<code>.po; may be repeated";

const REGISTRY: &str = "\
usage:
  tabby-plugin registry check <registry dir> [--base <registry dir>]
  tabby-plugin registry index <registry dir> --out <dir> [--key <secret key file | ->] [--generated <time>]

For the maintainers of the plugin index: <registry dir> is a checkout of the registry repository
(registry/<id>.toml, official.toml, blocked.toml). Packages are downloaded and checked; nothing in
them is run.

check   checks every registry entry, or with --base the entries changed against that checkout:
        the fields, the packages (size, SHA-256, plugin.toml id and version, the checks of
        `tabby-plugin check`), that a published version and the repository do not change, the
        permissions each new version adds, the changes of official.toml and blocked.toml.
        Prints a Markdown report; exits with 1 when there are errors.

index   downloads the package of every version into <out>/packages/<id>/ (keeping a package
        already there with the registry's SHA-256), writes <out>/index.json and, with --key,
        signs it into <out>/index.json.minisig.

options:
  --base <dir>        the registry before the change, for check
  --out <dir>         where to write the index and the packages
  --key <file | ->    the unencrypted minisign secret key; - reads it from standard input
  --generated <time>  the index's generation time, RFC 3339; the current time by default";

/// The help of `command`.
fn help(command: &str) -> Option<String> {
    Some(match command {
        "new" => NEW.replace("{templates}", &new::names().join(", ")),
        "build" => BUILD.into(),
        "check" => CHECK.into(),
        "pack" => PACK.into(),
        "i18n" => I18N.into(),
        "registry" => REGISTRY.into(),
        "help" => USAGE.into(),
        _ => return None,
    })
}

/// `--name value` options and the other arguments, in order.
struct Args {
    options: Vec<(String, String)>,
    rest: Vec<String>,
}

impl Args {
    fn parse(args: &[String], names: &[&str], usage: &str) -> Result<Self> {
        let mut options = Vec::new();
        let mut rest = Vec::new();
        let mut it = args.iter();
        while let Some(arg) = it.next() {
            if let Some(name) = names.iter().find(|n| **n == arg) {
                let Some(value) = it.next() else { bail!("{name} needs a value") };
                options.push((name.to_string(), value.clone()));
            } else if arg.starts_with("--") {
                bail!("unknown option {arg}\n\n{usage}");
            } else {
                rest.push(arg.clone());
            }
        }
        Ok(Args { options, rest })
    }

    fn get(&self, name: &str) -> Option<&str> {
        self.options.iter().rev().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }

    fn all(&self, name: &str) -> Vec<String> {
        self.options.iter().filter(|(n, _)| n == name).map(|(_, v)| v.clone()).collect()
    }

    /// The plugin folder: the only argument, else the current folder.
    fn dir(&self, usage: &str) -> Result<PathBuf> {
        match self.rest.as_slice() {
            [] => Ok(PathBuf::from(".")),
            [dir] => Ok(PathBuf::from(dir)),
            _ => bail!("one plugin folder at most\n\n{usage}"),
        }
    }
}

fn print_report(errors: &[String], warnings: &[String]) {
    for warning in warnings {
        eprintln!("warning: {warning}");
    }
    for error in errors {
        eprintln!("error: {error}");
    }
}

/// Whether `path` names a package rather than a plugin folder.
fn is_package(path: &Path) -> bool {
    let name = path.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    (name.ends_with(".tar.gz") || name.ends_with(".tgz")) && path.is_file()
}

fn run(args: &[String]) -> Result<()> {
    let Some((command, args)) = args.split_first() else { bail!("{USAGE}") };
    if let Some(text) = help(command)
        && args.iter().any(|a| a == "--help" || a == "-h")
    {
        println!("{text}");
        return Ok(());
    }
    match command.as_str() {
        "new" => {
            let usage = help("new").unwrap_or_default();
            let args = Args::parse(args, &["--id", "--name", "--sdk"], &usage)?;
            let [template, dir] = args.rest.as_slice() else { bail!("{usage}") };
            let dir = Path::new(dir);
            let id = match args.get("--id") {
                Some(id) => id.to_string(),
                None => dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
            };
            let mut names = new::Names::from_id(&id);
            if let Some(name) = args.get("--name") {
                names.name = name.to_string();
            }
            new::create(template, dir, &names, args.get("--sdk").map(Path::new))?;
            println!("created {} ({template}): build with `tabby-plugin build`", dir.display());
            Ok(())
        }
        "build" => {
            let args = Args::parse(args, &[], BUILD)?;
            let project = project::Project::open(&args.dir(BUILD)?)?;
            let (built, copied) = project.build()?;
            match copied {
                Some(target) => println!("{} -> {}", built.display(), target.display()),
                None => println!("{}: up to date", built.display()),
            }
            Ok(())
        }
        "check" => {
            let args = Args::parse(args, &["--wasm"], CHECK)?;
            let dir = args.dir(CHECK)?;
            let (report, id, version) = if is_package(&dir) {
                if args.get("--wasm").is_some() {
                    bail!("--wasm is for a plugin folder; a package's component is the manifest's wasm file in it");
                }
                let package = package::Unpacked::new(&std::fs::read(&dir)?)?;
                let report = package.check()?;
                let manifest = &package.project.manifest;
                (report, manifest.id.clone(), manifest.version.clone())
            } else {
                let project = project::Project::open(&dir)?;
                let report = check::check(&project, args.get("--wasm").map(Path::new))?;
                (report, project.manifest.id, project.manifest.version)
            };
            print_report(&report.errors, &report.warnings);
            if !report.errors.is_empty() {
                bail!("{} error(s)", report.errors.len());
            }
            println!("{id} {version}: ok");
            Ok(())
        }
        "pack" => {
            let args = Args::parse(args, &["--wasm", "--out"], PACK)?;
            let project = project::Project::open(&args.dir(PACK)?)?;
            let wasm = args.get("--wasm").map(Path::new);
            let report = check::check(&project, wasm)?;
            print_report(&report.errors, &report.warnings);
            if !report.errors.is_empty() {
                bail!("{} error(s): not packed", report.errors.len());
            }
            let out = args.get("--out").map_or_else(|| project.dir.join("dist"), PathBuf::from);
            let (file, sha256) = pack::pack(&project, wasm, &out)?;
            println!("{sha256}  {}", file.display());
            Ok(())
        }
        "i18n" => {
            let args = Args::parse(args, &["--lang"], I18N)?;
            let report = i18n::extract(&args.dir(I18N)?, &args.all("--lang"))?;
            print_report(&[], &report.warnings);
            for file in report.written {
                println!("{}", file.display());
            }
            Ok(())
        }
        "registry" => {
            let Some((sub, args)) = args.split_first() else { bail!("{REGISTRY}") };
            let args = Args::parse(args, &["--base", "--out", "--key", "--generated"], REGISTRY)?;
            let [dir] = args.rest.as_slice() else { bail!("one registry folder\n\n{REGISTRY}") };
            let dir = Path::new(dir);
            let downloader = download::Downloader::default();
            match sub.as_str() {
                "check" => {
                    let report = registry::check(dir, args.get("--base").map(Path::new), &downloader)?;
                    print!("{}", report.markdown);
                    if report.errors > 0 {
                        bail!("{} error(s)", report.errors);
                    }
                    Ok(())
                }
                "index" => {
                    let Some(out) = args.get("--out") else { bail!("--out is required\n\n{REGISTRY}") };
                    let out = Path::new(out);
                    let generated = match args.get("--generated") {
                        Some(time) => registry::utc(time)?,
                        None => registry::now_utc(),
                    };
                    // The key is read and checked before the downloads.
                    let secret = args.get("--key").map(sign::read_secret).transpose()?;
                    if let Some(secret) = &secret {
                        sign::public_key_of(secret)?;
                    }
                    std::fs::create_dir_all(out)?;
                    let index = registry::index(dir, out, &generated, &downloader)?;
                    let path = out.join("index.json");
                    let versions: usize = index.plugins.iter().map(|p| p.versions.len()).sum();
                    println!("{} ({} plugins, {versions} versions, generated {generated})", path.display(), index.plugins.len());
                    if let Some(secret) = &secret {
                        let (signature, id) = sign::signature(secret, &std::fs::read(&path)?, "index.json")?;
                        let file = out.join("index.json.minisig");
                        std::fs::write(&file, signature)?;
                        println!("{} (minisign public key {id})", file.display());
                    }
                    Ok(())
                }
                other => bail!("unknown registry command {other}\n\n{REGISTRY}"),
            }
        }
        "help" | "--help" | "-h" => {
            match args.first() {
                Some(command) => match help(command) {
                    Some(text) => println!("{text}"),
                    None => bail!("unknown command {command}\n\n{USAGE}"),
                },
                None => println!("{USAGE}"),
            }
            Ok(())
        }
        other => bail!("unknown command {other}\n\n{USAGE}"),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e:#}");
            ExitCode::FAILURE
        }
    }
}
