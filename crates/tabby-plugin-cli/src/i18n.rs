//! Translations (`locales/<language>.po`): the `msgid`s are the English texts of the manifest and
//! of the code, the `msgstr`s ICU MessageFormat.
//!
//! - [`check`] (part of `tabby-plugin check` and `pack`). Errors: a file name that is not a
//!   language code of the application, a line a `.po` file cannot have, gettext plural forms, an
//!   entry without `msgstr`, a `msgid` given twice (with the same `msgctxt`), a `msgstr` that is
//!   not a valid message or has other arguments than its `msgid`. Warnings: texts a language
//!   other than `en-US` does not translate or lacks, entries for texts no longer used.
//! - [`update`] (`tabby-plugin i18n`) adds the missing texts with an empty `msgstr` and `#:` the
//!   places they come from, keeps the translations, and keeps entries no longer used as obsolete
//!   (`#~`).
//! - [`extract`] (`tabby-plugin i18n`) writes `locales/messages.pot` (the template, every text
//!   with an empty `msgstr`) beside the updated `.po` files, and reports the texts each language
//!   misses, does not translate, or no longer uses.
//!
//! The texts: the manifest's description, command and toolbar titles, menu labels, status bar
//! texts, settings' titles, descriptions and options, session types' names and their fields',
//! panel titles, the `section` titles of settings, endpoints and panels (not the plugin name,
//! which is not translated); in the `.rs` files, the string
//! literal of `t!("…")`, `t!(context: "…", "…")` and `msgid!("…")`.

use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::Path;

use anyhow::{Context, Result};
use proc_macro2::{Delimiter, TokenStream, TokenTree};
use tabby_plugin_manifest::message::Message;
use tabby_plugin_manifest::{LANGUAGES, LOCALES_DIR, MANIFEST_FILE, Manifest, SettingDecl, locale_files, po};

/// A text to translate: `msgctxt` and `msgid`.
type Key = (Option<String>, String);

/// The template of the texts, in the plugin's `locales` folder (`tabby-plugin i18n` writes it).
pub const POT_FILE: &str = "messages.pot";

/// The texts of a plugin in the order found, with where they come from.
#[derive(Default)]
pub struct Texts {
    order: Vec<Key>,
    places: HashMap<Key, BTreeSet<String>>,
}

impl Texts {
    fn add(&mut self, ctxt: Option<&str>, id: &str, place: &str) {
        if id.is_empty() {
            return;
        }
        let key = (ctxt.map(str::to_string), id.to_string());
        if !self.places.contains_key(&key) {
            self.order.push(key.clone());
        }
        self.places.entry(key).or_default().insert(place.to_string());
    }

    fn contains(&self, key: &Key) -> bool {
        self.places.contains_key(key)
    }
}

/// The texts of the plugin in `dir`.
pub fn texts(dir: &Path, manifest: &Manifest) -> Result<Texts> {
    let mut texts = Texts::default();
    let place = MANIFEST_FILE;
    let c = &manifest.contributes;
    texts.add(None, &manifest.description, place);
    let settings = |texts: &mut Texts, settings: &[SettingDecl]| {
        for s in settings {
            texts.add(None, &s.title, place);
            if let Some(description) = &s.description {
                texts.add(None, description, place);
            }
            for option in &s.options {
                texts.add(None, option, place);
            }
            if let Some(section) = &s.section {
                texts.add(None, section, place);
            }
        }
    };
    c.commands.iter().for_each(|x| texts.add(None, &x.title, place));
    c.toolbar_buttons.iter().for_each(|x| texts.add(None, &x.title, place));
    c.context_menu.iter().for_each(|x| texts.add(None, &x.label, place));
    c.status_bar.iter().for_each(|x| texts.add(None, &x.text, place));
    settings(&mut texts, &c.settings);
    for kind in &c.session_types {
        texts.add(None, &kind.name, place);
        settings(&mut texts, &kind.fields);
    }
    c.panels.iter().for_each(|x| texts.add(None, &x.title, place));
    c.http_endpoints.iter().filter_map(|x| x.section.as_ref()).for_each(|x| texts.add(None, x, place));
    c.panels.iter().filter_map(|x| x.section.as_ref()).for_each(|x| texts.add(None, x, place));
    let mut files = Vec::new();
    let src = dir.join("src");
    if src.is_dir() {
        source_files(dir, &src, &mut files)?;
    }
    files.sort();
    for file in files {
        let source = fs::read_to_string(dir.join(&file)).with_context(|| format!("reading {}", dir.join(&file).display()))?;
        for (ctxt, id) in literal_texts(&source).with_context(|| format!("scanning {file}"))? {
            texts.add(ctxt.as_deref(), &id, &file);
        }
    }
    Ok(texts)
}

/// The `.rs` files under `dir` (relative to `root`), without build output.
fn source_files(root: &Path, dir: &Path, files: &mut Vec<String>) -> Result<()> {
    for entry in fs::read_dir(dir).with_context(|| format!("reading {}", dir.display()))? {
        let path = entry?.path();
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        if path.is_dir() {
            if !name.starts_with("target") && name != LOCALES_DIR && !name.starts_with('.') {
                source_files(root, &path, files)?;
            }
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            files.push(shown_path(path.strip_prefix(root)?));
        }
    }
    Ok(())
}

/// The texts of `t!(…)` (with `context: "…",` first or not) and `msgid!(…)` with string
/// literals in `source`.
pub fn literal_texts(source: &str) -> Result<Vec<(Option<String>, String)>> {
    fn parse_macro(group: &proc_macro2::Group, translation: bool) -> Option<(Option<String>, String)> {
        let tokens: Vec<_> = group.stream().into_iter().collect();
        let string = |token: &TokenTree| match token {
            TokenTree::Literal(literal) => syn::parse_str::<syn::LitStr>(&literal.to_string()).ok().map(|lit| lit.value()),
            _ => None,
        };
        match tokens.as_slice() {
            [TokenTree::Ident(k), TokenTree::Punct(colon), ctx, TokenTree::Punct(comma), id, ..]
                if translation && k == "context" && colon.as_char() == ':' && comma.as_char() == ',' =>
                Some((Some(string(ctx)?), string(id)?)),
            [id, ..] => Some((None, string(id)?)),
            [] => None,
        }
    }

    fn scan(stream: TokenStream, found: &mut Vec<(Option<String>, String)>) {
        let tokens: Vec<_> = stream.into_iter().collect();
        let mut i = 0;
        while i < tokens.len() {
            match &tokens[i..] {
                // Unit-test modules in a production source file are not translation sources.
                [TokenTree::Punct(hash), TokenTree::Group(attr), TokenTree::Ident(module), TokenTree::Ident(_), body, ..]
                    if hash.as_char() == '#' && attr.delimiter() == Delimiter::Bracket && attr.stream().to_string() == "cfg (test)"
                        && module == "mod" && matches!(body, TokenTree::Group(g) if g.delimiter() == Delimiter::Brace) => {
                    i += 5;
                    continue;
                }
                [TokenTree::Ident(name), TokenTree::Punct(bang), TokenTree::Group(group), ..]
                    if (name == "t" || name == "msgid") && bang.as_char() == '!' => {
                    found.extend(parse_macro(group, name == "t"));
                }
                [TokenTree::Group(group), ..] => scan(group.stream(), found),
                _ => {}
            }
            i += 1;
        }
    }

    let stream = source.parse::<TokenStream>().map_err(|e| anyhow::anyhow!("{e}"))?;
    let mut found = Vec::new();
    scan(stream, &mut found);
    Ok(found)
}

/// What [`check`] found.
#[derive(Default)]
pub struct Report {
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
}

/// Checks the translations of the plugin in `dir`.
pub fn check(dir: &Path, manifest: &Manifest) -> Result<Report> {
    check_translations(dir, manifest, true)
}

/// Checks the translations of the unpacked package in `dir`: a package has no sources, so the
/// texts of the code are not known; entries are not reported unused, and every untranslated one
/// is reported.
pub fn check_package(dir: &Path, manifest: &Manifest) -> Result<Report> {
    check_translations(dir, manifest, false)
}

/// `sources`: whether `dir` has the plugin's sources, the texts they use known.
fn check_translations(dir: &Path, manifest: &Manifest, sources: bool) -> Result<Report> {
    let mut report = Report::default();
    let files = locale_files(dir);
    if files.is_empty() {
        return Ok(report);
    }
    let texts = texts(dir, manifest)?;
    for (code, path) in files {
        let name = shown_path(path.strip_prefix(dir).unwrap_or(&path));
        if !LANGUAGES.iter().any(|l| l.code == code) {
            report.errors.push(format!("{name}: {code} is not a language code of the application"));
            continue;
        }
        let source = fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
        for (line, problem) in syntax_problems(&source) {
            report.errors.push(format!("{name}:{line}: {problem}"));
        }
        for block in po::blocks(&source) {
            let line = block.lines.start + 1;
            if block.plural {
                report.errors.push(format!("{name}:{line}: gettext plural forms (msgid_plural, msgstr[n]) are not supported, use an ICU plural in the msgstr"));
            }
            match (&block.id, &block.text) {
                (None, _) if block.ctxt.is_some() || block.text.is_some() => report.errors.push(format!("{name}:{line}: an entry without msgid")),
                (Some(id), None) if !block.plural => report.errors.push(format!("{name}:{line}: {} has no msgstr", shown(&(block.ctxt.clone(), id.clone())))),
                _ => {}
            }
        }
        let mut seen = BTreeSet::new();
        for entry in po::entries(&source) {
            let key = (entry.ctxt.clone(), entry.id.clone());
            let shown = shown(&key);
            if !seen.insert(key.clone()) {
                report.errors.push(format!("{name}: {shown} is given twice"));
            }
            if !entry.text.is_empty() {
                match (Message::try_parse(&entry.id), Message::try_parse(&entry.text)) {
                    (_, None) => report.errors.push(format!("{name}: the translation of {shown} is not a valid message: {:?}", entry.text)),
                    (Some(id), Some(text)) if id.arg_names() != text.arg_names() => report.errors.push(format!(
                        "{name}: the translation of {shown} has the arguments {:?}, the text {:?}",
                        text.arg_names(),
                        id.arg_names()
                    )),
                    _ => {}
                }
            }
        }
        report.warnings.extend(translation_warnings(&name, &code, &source, &texts, sources));
    }
    Ok(report)
}

/// What a language's `.po` file lacks or no longer uses: texts without a translation, texts not in
/// the plugin any more (only with `sources`; without, every untranslated entry is reported). Newly
/// written files are reported the same way.
fn translation_warnings(name: &str, code: &str, source: &str, texts: &Texts, sources: bool) -> Vec<String> {
    let mut warnings = Vec::new();
    let mut seen = BTreeSet::new();
    for entry in po::entries(source) {
        let key = (entry.ctxt.clone(), entry.id.clone());
        let entry_shown = shown(&key);
        if !seen.insert(key.clone()) {
            continue;
        }
        let used = !sources || texts.contains(&key);
        if entry.text.is_empty() && code != "en-US" && used {
            warnings.push(format!("{name}: {entry_shown} is not translated"));
        }
        if !used {
            warnings.push(format!("{name}: {entry_shown} is not used"));
        }
    }
    if code != "en-US" {
        for key in texts.order.iter().filter(|key| !seen.contains(*key)) {
            warnings.push(format!("{name}: {} is missing", shown(key)));
        }
    }
    warnings
}

fn shown((ctxt, id): &Key) -> String {
    match ctxt {
        Some(ctxt) => format!("{id:?} (msgctxt {ctxt:?})"),
        None => format!("{id:?}"),
    }
}

/// A path in the plugin as diagnostics show it: with `/` on every system, as the `#:` references.
fn shown_path(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// The lines of `source` a `.po` file cannot have: other keywords, unterminated strings.
fn syntax_problems(source: &str) -> Vec<(usize, String)> {
    let mut problems = Vec::new();
    for (ix, line) in source.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let quoted = match line.split_once(char::is_whitespace) {
            Some((keyword, rest)) if !line.starts_with('"') => {
                if !matches!(keyword, "msgctxt" | "msgid" | "msgid_plural" | "msgstr") && !keyword.starts_with("msgstr[") {
                    problems.push((ix + 1, format!("unknown keyword {keyword}")));
                    continue;
                }
                rest.trim()
            }
            _ => line,
        };
        let body = quoted.strip_prefix('"').and_then(|q| q.strip_suffix('"'));
        // The closing quote is not escaped: an even number of backslashes before it.
        let closed = body.is_some_and(|body| (body.len() - body.trim_end_matches('\\').len()) % 2 == 0);
        if !closed {
            problems.push((ix + 1, format!("not a quoted string: {quoted}")));
        }
    }
    problems
}

/// What [`extract`] wrote and found: the `.pot` template, then the `.po` files (new ones for
/// `languages` too); warnings for texts a language misses, does not translate, or no longer uses.
#[derive(Debug, Default)]
pub struct ExtractReport {
    pub written: Vec<std::path::PathBuf>,
    pub warnings: Vec<String>,
}

/// `tabby-plugin i18n`: writes `locales/messages.pot` and updates the `.po` files of the plugin in
/// `dir` (and creates those of `languages`).
pub fn extract(dir: &Path, languages: &[String]) -> Result<ExtractReport> {
    if let Some(code) = languages.iter().find(|code| !LANGUAGES.iter().any(|l| l.code == code.as_str())) {
        anyhow::bail!("{code} is not a language code of the application");
    }
    let manifest = Manifest::read(dir).map_err(anyhow::Error::msg)?;
    let texts = texts(dir, &manifest)?;
    let mut report = ExtractReport::default();
    let folder = dir.join(LOCALES_DIR);
    fs::create_dir_all(&folder).with_context(|| format!("creating {}", folder.display()))?;
    let pot = folder.join(POT_FILE);
    fs::write(&pot, template(&manifest, &texts)).with_context(|| format!("writing {}", pot.display()))?;
    report.written.push(pot);
    let mut codes: BTreeSet<String> = locale_files(dir).into_iter().map(|(code, _)| code).collect();
    codes.extend(languages.iter().cloned());
    for code in codes {
        let path = folder.join(format!("{code}.po"));
        let old = if path.is_file() { fs::read_to_string(&path)? } else { String::new() };
        let updated = update(&old, &code, &texts);
        fs::write(&path, &updated).with_context(|| format!("writing {}", path.display()))?;
        let name = shown_path(path.strip_prefix(dir).unwrap_or(&path));
        // Entries the file before had and the plugin no longer uses; the new file keeps them
        // obsolete (`#~`, which the parser ignores), so they are read from the old text.
        report.warnings.extend(translation_warnings(&name, &code, &old, &texts, true).into_iter().filter(|w| w.ends_with("is not used")));
        // What the new file lacks or still leaves untranslated.
        report.warnings.extend(translation_warnings(&name, &code, &updated, &texts, true).into_iter().filter(|w| !w.ends_with("is not used")));
        report.written.push(path);
    }
    Ok(report)
}

/// The `.pot` template: every text of the plugin in its order, with where it comes from and an
/// empty `msgstr`.
pub fn template(manifest: &Manifest, texts: &Texts) -> String {
    let header = format!(
        "msgid \"\"\nmsgstr \"\"\n\"Project-Id-Version: {} {}\\n\"\n\"Language: \\n\"\n\"Content-Type: text/plain; charset=UTF-8\\n\"\n\"X-Generator: tabby-plugin i18n\\n\"",
        manifest.id, manifest.version
    );
    let mut out = vec![header];
    for key in &texts.order {
        let block = Block { comments: Vec::new(), ctxt: key.0.clone(), id: key.1.clone(), text: String::new() };
        let mut lines = vec![format!("#: {}", texts.places[key].iter().cloned().collect::<Vec<_>>().join(" "))];
        lines.extend(entry_lines(&block, ""));
        out.push(lines.join("\n"));
    }
    out.join("\n\n") + "\n"
}

/// An entry of a `.po` file as written: its translator comments (`# `).
struct Block {
    comments: Vec<String>,
    ctxt: Option<String>,
    id: String,
    text: String,
}

/// The `.po` file `old` of language `code` with the entries of `texts` in their order (the
/// translations kept), then the others as obsolete.
pub fn update(old: &str, code: &str, texts: &Texts) -> String {
    let mut header = None;
    let mut blocks: HashMap<Key, Block> = HashMap::new();
    let mut order = Vec::new();
    // Gettext plural entries, which `check` refuses, kept as they are.
    let mut unsupported = Vec::new();
    let lines: Vec<&str> = old.lines().map(str::trim_end).collect();
    // Obsolete entries come back when their text is used again.
    let live: Vec<&str> = lines.iter().map(|line| line.strip_prefix("#~ ").unwrap_or(line)).collect();
    let mut end = 0;
    for block in po::blocks(&live.join("\n")) {
        let before = &lines[end..block.lines.start];
        let raw = || lines[end..block.lines.end].join("\n").trim().to_string();
        let comments = before.iter().filter(|line| line.starts_with("# ") || **line == "#").map(|line| line.to_string()).collect();
        match (block.id, block.text) {
            _ if block.plural => unsupported.push(raw()),
            (Some(id), _) if id.is_empty() && block.ctxt.is_none() && header.is_none() => header = Some(raw()),
            (Some(id), text) if !id.is_empty() => {
                let key = (block.ctxt.clone(), id.clone());
                order.push(key.clone());
                blocks.insert(key, Block { comments, ctxt: block.ctxt, id, text: text.unwrap_or_default() });
            }
            _ => {}
        }
        end = block.lines.end;
    }
    let header =
        header.unwrap_or_else(|| format!("msgid \"\"\nmsgstr \"\"\n\"Language: {code}\\n\"\n\"Content-Type: text/plain; charset=UTF-8\\n\""));
    let mut out = vec![header];
    for key in &texts.order {
        let block = blocks.remove(key).unwrap_or_else(|| Block { comments: Vec::new(), ctxt: key.0.clone(), id: key.1.clone(), text: String::new() });
        let mut lines = block.comments.clone();
        lines.push(format!("#: {}", texts.places[key].iter().cloned().collect::<Vec<_>>().join(" ")));
        lines.extend(entry_lines(&block, ""));
        out.push(lines.join("\n"));
    }
    for key in order {
        let Some(block) = blocks.remove(&key) else { continue };
        let mut lines = block.comments.clone();
        lines.extend(entry_lines(&block, "#~ "));
        out.push(lines.join("\n"));
    }
    out.extend(unsupported);
    out.join("\n\n") + "\n"
}

fn entry_lines(block: &Block, prefix: &str) -> Vec<String> {
    let mut lines = Vec::new();
    if let Some(ctxt) = &block.ctxt {
        lines.push(format!("{prefix}msgctxt {}", quote(ctxt)));
    }
    lines.push(format!("{prefix}msgid {}", quote(&block.id)));
    lines.push(format!("{prefix}msgstr {}", quote(&block.text)));
    lines
}

fn quote(text: &str) -> String {
    let escaped = text.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n").replace('\t', "\\t");
    format!("\"{escaped}\"")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_texts_of_the_macros() {
        let source = r###"
            let a = t!("Hello");
            let b = t!("{n, plural, one {# file} other {# files}}", n = 2);
            let c = t!(context: "menu", "Open");
            // t!("commented out")
            let d = format!("t!(\"in a string\")");
            const E: &str = msgid!("Red \"dark\"");
            let f = it!("not ours");
            let g = '"'; let h = t!("after a quote char");
            /* nested /* t!("hidden") */ comment */
            let k = t!(context: r#"menu"#, r##"/* "raw" */"##);
            #[cfg(test)] mod tests { fn f() { t!("test only"); } }
        "###;
        assert_eq!(
            literal_texts(source).unwrap(),
            [
                (None, "Hello".to_string()),
                (None, "{n, plural, one {# file} other {# files}}".to_string()),
                (Some("menu".to_string()), "Open".to_string()),
                (None, "Red \"dark\"".to_string()),
                (None, "after a quote char".to_string()),
                (Some("menu".to_string()), "/* \"raw\" */".to_string()),
            ]
        );
    }

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("tabby-plugin-i18n-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("src")).unwrap();
        dir
    }

    const MANIFEST: &str = r#"
        id = "demo"
        name = "Demo"
        version = "0.1.0"
        api = "1.0"
        description = "A demo"
        wasm = "plugin.wasm"
        [[contributes.commands]]
        id = "go"
        title = "Go"
    "#;

    #[test]
    fn updates_and_checks_the_po_files() {
        let dir = scratch("update");
        fs::write(dir.join(MANIFEST_FILE), MANIFEST).unwrap();
        for path in ["tests", "examples"] {
            fs::create_dir_all(dir.join(path)).unwrap();
            fs::write(dir.join(path).join("not_shipped.rs"), r#"t!("Not shipped");"#).unwrap();
        }
        fs::write(dir.join("src/lib.rs"), "fn f() { t!(\"Done: {count}\", count = 1); }").unwrap();
        fs::create_dir_all(dir.join(LOCALES_DIR)).unwrap();
        fs::write(dir.join("locales/zh-CN.po"), "msgid \"\"\nmsgstr \"\"\n\n# kept\nmsgid \"Go\"\nmsgstr \"走\"\n\nmsgid \"Gone\"\nmsgstr \"没了\"\n").unwrap();
        let report = extract(&dir, &["de-DE".to_string()]).unwrap();
        assert_eq!(report.written.len(), 3, "{:?}", report.written);
        let pot = fs::read_to_string(dir.join(LOCALES_DIR).join(POT_FILE)).unwrap();
        assert!(pot.contains("Project-Id-Version: demo 0.1.0"), "{pot}");
        assert!(!pot.contains("Not shipped"));
        assert!(pot.contains("#: plugin.toml\nmsgid \"Go\"\nmsgstr \"\""), "{pot}");
        assert!(pot.contains("#: src/lib.rs\nmsgid \"Done: {count}\"\nmsgstr \"\""), "{pot}");
        assert!(!pot.contains("Gone"), "{pot}");
        // The report names what each language lacks or no longer uses.
        assert!(report.warnings.iter().any(|w| w.contains("zh-CN.po: \"Done: {count}\" is not translated")), "{:?}", report.warnings);
        assert!(report.warnings.iter().any(|w| w.contains("zh-CN.po: \"Gone\" is not used")), "{:?}", report.warnings);
        assert!(report.warnings.iter().any(|w| w.contains("de-DE.po: \"Go\" is not translated")), "{:?}", report.warnings);
        let zh = fs::read_to_string(dir.join("locales/zh-CN.po")).unwrap();
        assert!(zh.contains("# kept\n#: plugin.toml\nmsgid \"Go\"\nmsgstr \"走\""), "{zh}");
        assert!(zh.contains("#: src/lib.rs\nmsgid \"Done: {count}\"\nmsgstr \"\""), "{zh}");
        assert!(zh.contains("#~ msgid \"Gone\"\n#~ msgstr \"没了\""), "{zh}");
        let de = fs::read_to_string(dir.join("locales/de-DE.po")).unwrap();
        assert!(de.starts_with("msgid \"\"\nmsgstr \"\"\n\"Language: de-DE\\n\""), "{de}");

        let manifest = Manifest::read(&dir).unwrap();
        let report = check(&dir, &manifest).unwrap();
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        assert!(report.warnings.iter().any(|w| w.contains("\"Done: {count}\" is not translated")), "{:?}", report.warnings);

        fs::write(dir.join("locales/zh-CN.po"), "msgid \"Done: {count}\"\nmsgstr \"完成：{n}\"\n\nmsgid \"x\"\nmsgid_plural \"xs\"\nmsgstr[0] \"\"\n").unwrap();
        fs::write(dir.join("locales/xx.po"), "").unwrap();
        let report = check(&dir, &manifest).unwrap();
        let errors = report.errors.join("\n");
        assert!(errors.contains("has the arguments {\"n\"}, the text {\"count\"}"), "{errors}");
        assert!(errors.contains("gettext plural forms"), "{errors}");
        assert!(errors.contains("xx is not a language code"), "{errors}");
        assert!(report.warnings.iter().any(|w| w.contains("locales/zh-CN.po: \"Go\" is missing")), "{:?}", report.warnings);
        fs::remove_dir_all(&dir).unwrap();
    }
}
