//! Gettext `.po` reader for the plugins' translations.

/// An entry of a `.po` file other than the header.
pub struct Entry {
    pub ctxt: Option<String>,
    pub id: String,
    pub text: String,
}

/// The `msgid` → `msgstr` pairs of `source` that the official `flattenMessageFormatTranslation`
/// keeps as translations: entries without `msgctxt` (it only reads the `''` context) and with a
/// non-empty `msgstr` (an empty one falls back to the `msgid`, so it is left out).
pub fn parse(source: &str) -> Vec<(String, String)> {
    entries(source).into_iter().filter(|e| e.ctxt.is_none() && !e.text.is_empty()).map(|e| (e.id, e.text)).collect()
}

/// Every entry of `source` with a non-empty `msgid` and a `msgstr` (the header is left out, and so
/// are gettext plural entries, which the message format translations do not use).
pub fn entries(source: &str) -> Vec<Entry> {
    blocks(source)
        .into_iter()
        .filter(|b| !b.plural)
        .filter_map(|b| match (b.id, b.text) {
            (Some(id), Some(text)) if !id.is_empty() => Some(Entry { ctxt: b.ctxt, id, text }),
            _ => None,
        })
        .collect()
}

/// An entry of a `.po` file as its keywords give it, whether complete or not.
pub struct Block {
    /// The lines (0-based, of `source.lines()`) of its first and after its last keyword or string.
    pub lines: std::ops::Range<usize>,
    pub ctxt: Option<String>,
    pub id: Option<String>,
    pub text: Option<String>,
    /// Has `msgid_plural` or `msgstr[n]`.
    pub plural: bool,
}

/// The entries of `source`, the header included: one starts at a `msgctxt`, or at a `msgid` not
/// after a `msgctxt`, so an entry that lacks a keyword or has others does not change its
/// neighbours. Comments, blank lines and unknown keywords are skipped.
pub fn blocks(source: &str) -> Vec<Block> {
    #[derive(PartialEq)]
    enum Field { None, Ctxt, Id, Str }
    let mut blocks: Vec<Block> = Vec::new();
    let mut field = Field::None;
    for (ix, line) in source.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (keyword, rest) = match line.split_once(char::is_whitespace) {
            Some((keyword, rest)) if !line.starts_with('"') => (keyword, rest.trim()),
            _ => ("", line),
        };
        let starts = match keyword {
            "msgctxt" => true,
            "msgid" => field != Field::Ctxt,
            _ => false,
        };
        if starts || blocks.is_empty() {
            blocks.push(Block { lines: ix..ix, ctxt: None, id: None, text: None, plural: false });
        }
        let block = blocks.last_mut().expect("a block");
        block.lines.end = ix + 1;
        field = match keyword {
            "msgctxt" => Field::Ctxt,
            "msgid" => Field::Id,
            "msgstr" => Field::Str,
            "msgid_plural" => {
                block.plural = true;
                Field::None
            }
            "" => field,
            keyword => {
                block.plural |= keyword.starts_with("msgstr[");
                Field::None
            }
        };
        let target = match field {
            Field::Ctxt => &mut block.ctxt,
            Field::Id => &mut block.id,
            Field::Str => &mut block.text,
            Field::None => continue,
        };
        target.get_or_insert_default().push_str(&unquote(rest));
    }
    blocks
}

/// A `"..."` string with C escapes.
fn unquote(quoted: &str) -> String {
    let inner = quoted.strip_prefix('"').and_then(|s| s.strip_suffix('"')).unwrap_or(quoted);
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entries_escapes_and_skipped_entries() {
        let po = r#"msgid ""
msgstr ""
"Content-Type: text/plain; charset=UTF-8\n"

#: a.ts:1
msgid "\"{command}\" is still running. Close?"
msgstr "\"{command}\" 仍在运行。是否需要关闭？"

msgid "Untranslated"
msgstr ""

msgid ""
"Multi "
"line"
msgstr "Mehr"
"zeilig\\"

msgctxt "[Dynamic] port forwarding"
msgid "id.port-forwarding.dynamic"
msgstr "Dynamisch"

msgid "Tab\tstop"
msgstr "Tab\nstop"
"#;
        assert_eq!(
            parse(po),
            vec![
                ("\"{command}\" is still running. Close?".to_string(), "\"{command}\" 仍在运行。是否需要关闭？".to_string()),
                ("Multi line".to_string(), "Mehrzeilig\\".to_string()),
                ("Tab\tstop".to_string(), "Tab\nstop".to_string()),
            ]
        );
    }

    /// An entry without `msgstr` and a gettext plural entry are left out, their neighbours read
    /// as they are.
    #[test]
    fn incomplete_and_plural_entries() {
        let po = "msgid \"A\"\nmsgid \"B\"\nmsgstr \"Bee\"\nmsgid \"file\"\nmsgid_plural \"files\"\nmsgstr[0] \"Datei\"\nmsgstr[1] \"Dateien\"\nmsgid \"C\"\nmsgstr \"Zeh\"\nmsgctxt \"x\"\nmsgid \"D\"\nmsgstr \"Dee\"\n";
        let entries: Vec<_> = entries(po).into_iter().map(|e| (e.ctxt, e.id, e.text)).collect();
        let expected = [(None, "B", "Bee"), (None, "C", "Zeh"), (Some("x"), "D", "Dee")];
        assert_eq!(entries, expected.map(|(c, id, text)| (c.map(str::to_string), id.to_string(), text.to_string())));
        let blocks = blocks(po);
        assert_eq!(blocks.iter().map(|b| (b.lines.clone(), b.plural, b.text.is_some())).collect::<Vec<_>>(), [(0..1, false, false), (1..3, false, true), (3..7, true, false), (7..9, false, true), (9..12, false, true)]);
    }
}
