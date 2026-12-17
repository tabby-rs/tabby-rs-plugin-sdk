//! ICU MessageFormat as compiled by the official `ngx-translate-messageformat-compiler`
//! (messageformat 2): `{arg}`, `{arg, plural, ...}` with `offset:`, `=N` and `#`,
//! `{arg, select, ...}`, and ICU apostrophe quoting (`''` is `'`; `'` before `{`, `}` or, in a
//! plural case, `#` quotes up to the next lone `'`).

use crate::plural;
use std::borrow::Cow;

/// A message argument value.
#[derive(Clone, Debug, PartialEq)]
pub enum Arg<'a> {
    Str(Cow<'a, str>),
    Num(f64),
}

impl Arg<'_> {
    fn text(&self) -> Cow<'_, str> {
        match self {
            Arg::Str(s) => Cow::Borrowed(s),
            Arg::Num(n) => Cow::Owned(number(*n)),
        }
    }
}

impl<'a> From<&'a str> for Arg<'a> {
    fn from(s: &'a str) -> Self { Arg::Str(Cow::Borrowed(s)) }
}
impl<'a> From<&'a String> for Arg<'a> {
    fn from(s: &'a String) -> Self { Arg::Str(Cow::Borrowed(s)) }
}
impl From<String> for Arg<'_> {
    fn from(s: String) -> Self { Arg::Str(Cow::Owned(s)) }
}
macro_rules! num_arg {
    ($($t:ty),*) => {$(
        impl From<$t> for Arg<'_> {
            fn from(n: $t) -> Self { Arg::Num(n as f64) }
        }
    )*};
}
num_arg!(i8, i16, i32, i64, isize, u8, u16, u32, u64, usize, f32, f64);

/// JavaScript's `String(number)` for the values messages get: integers without a fraction.
fn number(n: f64) -> String {
    if n.fract() == 0. && n.abs() < 1e21 { format!("{}", n as i64) } else { format!("{n}") }
}

#[derive(Clone, Debug, PartialEq)]
enum Part {
    Text(String),
    Arg(String),
    /// `#`: the value of the innermost plural, less its offset.
    Hash,
    Plural { arg: String, offset: f64, cases: Vec<(PluralKey, Vec<Part>)> },
    Select { arg: String, cases: Vec<(String, Vec<Part>)> },
}

#[derive(Clone, Debug, PartialEq)]
enum PluralKey {
    Exact(f64),
    Category(String),
}

/// A compiled message.
#[derive(Clone, Debug, PartialEq)]
pub struct Message(Vec<Part>);

impl Message {
    /// Compiles `source`; a message that does not parse is shown as written.
    pub fn parse(source: &str) -> Message {
        Message::try_parse(source).unwrap_or_else(|| Message(vec![Part::Text(source.to_string())]))
    }

    /// Compiles `source`; `None` when it does not parse.
    pub fn try_parse(source: &str) -> Option<Message> {
        let mut parser = Parser { chars: source.chars().collect(), pos: 0 };
        match parser.message(false) {
            Some(parts) if parser.pos == parser.chars.len() => Some(Message(parts)),
            _ => None,
        }
    }

    /// The names of the arguments the message uses, plurals and selects included.
    pub fn arg_names(&self) -> std::collections::BTreeSet<String> {
        fn collect(parts: &[Part], names: &mut std::collections::BTreeSet<String>) {
            for part in parts {
                match part {
                    Part::Text(_) | Part::Hash => {}
                    Part::Arg(name) => { names.insert(name.clone()); }
                    Part::Plural { arg, cases, .. } => {
                        names.insert(arg.clone());
                        cases.iter().for_each(|(_, case)| collect(case, names));
                    }
                    Part::Select { arg, cases } => {
                        names.insert(arg.clone());
                        cases.iter().for_each(|(_, case)| collect(case, names));
                    }
                }
            }
        }
        let mut names = std::collections::BTreeSet::new();
        collect(&self.0, &mut names);
        names
    }

    /// The text when the message has no arguments.
    pub fn literal(&self) -> Option<String> {
        match self.0.as_slice() {
            [] => Some(String::new()),
            [Part::Text(text)] => Some(text.clone()),
            _ => None,
        }
    }

    /// Formats with `args` and the plural rules of language `lang` (a code such as `de-DE`). An
    /// argument missing from `args` is shown as `{name}`; plurals and selects without it take
    /// their `other` case.
    pub fn format(&self, lang: &str, args: &[(&str, Arg)]) -> String {
        let mut out = String::new();
        format_parts(&self.0, lang, args, None, &mut out);
        out
    }
}

fn find<'a>(args: &'a [(&str, Arg<'a>)], name: &str) -> Option<&'a Arg<'a>> {
    args.iter().find(|(n, _)| *n == name).map(|(_, v)| v)
}

fn format_parts(parts: &[Part], lang: &str, args: &[(&str, Arg)], hash: Option<&str>, out: &mut String) {
    for part in parts {
        match part {
            Part::Text(text) => out.push_str(text),
            Part::Arg(name) => match find(args, name) {
                Some(value) => out.push_str(&value.text()),
                None => {
                    out.push('{');
                    out.push_str(name);
                    out.push('}');
                }
            },
            Part::Hash => out.push_str(hash.unwrap_or("#")),
            Part::Plural { arg, offset, cases } => {
                let value = match find(args, arg) {
                    Some(Arg::Num(n)) => Some(*n),
                    Some(Arg::Str(s)) => s.trim().parse::<f64>().ok(),
                    None => None,
                };
                let case = value.and_then(|n| {
                    cases.iter().find(|(key, _)| *key == PluralKey::Exact(n)).or_else(|| {
                        let category = plural::category(lang, n - offset);
                        cases.iter().find(|(key, _)| matches!(key, PluralKey::Category(c) if c == category))
                    })
                });
                let case = case.or_else(|| cases.iter().find(|(key, _)| matches!(key, PluralKey::Category(c) if c == "other")));
                if let Some((_, case)) = case {
                    let hash = value.map(|n| number(n - offset)).unwrap_or_else(|| format!("{{{arg}}}"));
                    format_parts(case, lang, args, Some(&hash), out);
                }
            }
            Part::Select { arg, cases } => {
                let value = find(args, arg).map(|v| v.text().into_owned());
                let case = value
                    .and_then(|v| cases.iter().find(|(key, _)| *key == v))
                    .or_else(|| cases.iter().find(|(key, _)| key == "other"));
                if let Some((_, case)) = case {
                    format_parts(case, lang, args, hash, out);
                }
            }
        }
    }
}

struct Parser {
    chars: Vec<char>,
    pos: usize,
}

impl Parser {
    fn peek(&self) -> Option<char> { self.chars.get(self.pos).copied() }

    fn skip_ws(&mut self) {
        while self.peek().is_some_and(char::is_whitespace) { self.pos += 1; }
    }

    fn word(&mut self) -> Option<String> {
        self.skip_ws();
        let start = self.pos;
        while self.peek().is_some_and(|c| !c.is_whitespace() && !matches!(c, '{' | '}' | ',' | '#')) { self.pos += 1; }
        (self.pos > start).then(|| self.chars[start..self.pos].iter().collect())
    }

    fn expect(&mut self, c: char) -> Option<()> {
        self.skip_ws();
        (self.peek() == Some(c)).then(|| self.pos += 1)
    }

    /// Text and arguments up to an unmatched `}` or the end; `in_plural` makes `#` the plural value.
    fn message(&mut self, in_plural: bool) -> Option<Vec<Part>> {
        let mut parts = Vec::new();
        let mut text = String::new();
        while let Some(c) = self.peek() {
            match c {
                '}' => break,
                '{' => {
                    if !text.is_empty() { parts.push(Part::Text(std::mem::take(&mut text))); }
                    self.pos += 1;
                    parts.push(self.argument(in_plural)?);
                }
                '#' if in_plural => {
                    if !text.is_empty() { parts.push(Part::Text(std::mem::take(&mut text))); }
                    self.pos += 1;
                    parts.push(Part::Hash);
                }
                '\'' => {
                    self.pos += 1;
                    match self.peek() {
                        Some('\'') => {
                            self.pos += 1;
                            text.push('\'');
                        }
                        Some(next) if matches!(next, '{' | '}') || (next == '#' && in_plural) => {
                            // Quoted up to the next lone apostrophe.
                            while let Some(q) = self.peek() {
                                self.pos += 1;
                                if q == '\'' {
                                    if self.peek() == Some('\'') {
                                        self.pos += 1;
                                        text.push('\'');
                                    } else {
                                        break;
                                    }
                                } else {
                                    text.push(q);
                                }
                            }
                        }
                        _ => text.push('\''),
                    }
                }
                _ => {
                    self.pos += 1;
                    text.push(c);
                }
            }
        }
        if !text.is_empty() { parts.push(Part::Text(text)); }
        Some(parts)
    }

    /// After `{`: `name}`, `name, plural, ...}`, `name, select, ...}` or `name, <type>[, style]}`.
    fn argument(&mut self, in_plural: bool) -> Option<Part> {
        let name = self.word()?;
        self.skip_ws();
        if self.peek() == Some('}') {
            self.pos += 1;
            return Some(Part::Arg(name));
        }
        self.expect(',')?;
        let kind = self.word()?;
        match kind.as_str() {
            "plural" | "select" => {
                self.expect(',')?;
                let plural = kind == "plural";
                let mut offset = 0.;
                let mut plural_cases = Vec::new();
                let mut select_cases = Vec::new();
                loop {
                    self.skip_ws();
                    if self.peek() == Some('}') {
                        self.pos += 1;
                        break;
                    }
                    let key = self.word()?;
                    if plural && let Some(value) = key.strip_prefix("offset:") {
                        offset = if value.is_empty() { self.word()? } else { value.to_string() }.parse().ok()?;
                        continue;
                    }
                    self.expect('{')?;
                    let case = self.message(plural || in_plural)?;
                    self.expect('}')?;
                    if plural {
                        let key = match key.strip_prefix('=') {
                            Some(n) => PluralKey::Exact(n.parse().ok()?),
                            None => PluralKey::Category(key),
                        };
                        plural_cases.push((key, case));
                    } else {
                        select_cases.push((key, case));
                    }
                }
                Some(if plural {
                    if !plural_cases.iter().any(|(key, _)| matches!(key, PluralKey::Category(key) if key == "other")) {
                        return None;
                    }
                    Part::Plural { arg: name, offset, cases: plural_cases }
                } else {
                    if !select_cases.iter().any(|(key, _)| key == "other") {
                        return None;
                    }
                    Part::Select { arg: name, cases: select_cases }
                })
            }
            // Other formatters (number, date, ...) show the value as is.
            _ => {
                let mut depth = 0;
                while let Some(c) = self.peek() {
                    self.pos += 1;
                    match c {
                        '{' => depth += 1,
                        '}' if depth == 0 => return Some(Part::Arg(name)),
                        '}' => depth -= 1,
                        _ => {}
                    }
                }
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fmt(source: &str, lang: &str, args: &[(&str, Arg)]) -> String {
        Message::parse(source).format(lang, args)
    }

    #[test]
    fn plural_and_select_require_other_in_each_branch() {
        for invalid in ["{n, plural, one {# file}}", "{g, select, f {She}}", "{g, select, other {{n, plural, one {# file}}}}"] {
            assert!(Message::try_parse(invalid).is_none());
            assert_eq!(Message::parse(invalid).format("zh-CN", &[("n", Arg::Num(2.))]), invalid);
        }
    }

    #[test]
    fn interpolation() {
        assert_eq!(fmt("{name} copy", "en-US", &[("name", "Local".into())]), "Local copy");
        assert_eq!(fmt("SSH password for {user}@{host}:{port}", "en-US", &[("user", "root".into()), ("host", "h".into()), ("port", 22.into())]), "SSH password for root@h:22");
        assert_eq!(fmt("Tab { number }", "en-US", &[("number", 1.5.into())]), "Tab 1.5");
        // A missing argument stays as written.
        assert_eq!(fmt("Tab {number}", "en-US", &[]), "Tab {number}");
        assert_eq!(Message::parse("Plain").literal().as_deref(), Some("Plain"));
        assert_eq!(Message::parse("Tab {n}").literal(), None);
    }

    #[test]
    fn apostrophes() {
        assert_eq!(fmt("Was gibt's Neues?", "de-DE", &[]), "Was gibt's Neues?");
        assert_eq!(fmt("It''s '{literal}' {x}", "en-US", &[("x", "y".into())]), "It's {literal} y");
        assert_eq!(fmt("'{a''b}'", "en-US", &[]), "{a'b}");
    }

    #[test]
    fn plural() {
        let source = "{count, plural, =0 {no tabs} one {# tab} other {# tabs}}";
        assert_eq!(fmt(source, "en-US", &[("count", 0.into())]), "no tabs");
        assert_eq!(fmt(source, "en-US", &[("count", 1.into())]), "1 tab");
        assert_eq!(fmt(source, "en-US", &[("count", 5.into())]), "5 tabs");
        assert_eq!(fmt(source, "en-US", &[]), "{count} tabs");
        let ru = "{n, plural, one {# вкладка} few {# вкладки} many {# вкладок} other {# вкладки}}";
        assert_eq!(fmt(ru, "ru-RU", &[("n", 1.into())]), "1 вкладка");
        assert_eq!(fmt(ru, "ru-RU", &[("n", 3.into())]), "3 вкладки");
        assert_eq!(fmt(ru, "ru-RU", &[("n", 11.into())]), "11 вкладок");
        assert_eq!(fmt(ru, "ru-RU", &[("n", 21.into())]), "21 вкладка");
        assert_eq!(fmt(ru, "ru-RU", &[("n", 1.5.into())]), "1.5 вкладки");
        // Offset applies to `#` and the category, not to `=N`.
        let offset = "{n, plural, offset:1 =0 {nobody} =1 {{who}} one {{who} and # other} other {{who} and # others}}";
        assert_eq!(fmt(offset, "en-US", &[("n", 1.into()), ("who", "Ann".into())]), "Ann");
        assert_eq!(fmt(offset, "en-US", &[("n", 2.into()), ("who", "Ann".into())]), "Ann and 1 other");
        assert_eq!(fmt(offset, "en-US", &[("n", 4.into()), ("who", "Ann".into())]), "Ann and 3 others");
        assert_eq!(fmt("{n, plural, other {# 个标签}}", "zh-CN", &[("n", 1.into())]), "1 个标签");
        // `#` outside a plural is text.
        assert_eq!(fmt("#1", "en-US", &[]), "#1");
    }

    #[test]
    fn select() {
        let source = "{kind, select, local {Local terminal} ssh {SSH to {host}} other {Other}}";
        assert_eq!(fmt(source, "en-US", &[("kind", "ssh".into()), ("host", "h".into())]), "SSH to h");
        assert_eq!(fmt(source, "en-US", &[("kind", "local".into())]), "Local terminal");
        assert_eq!(fmt(source, "en-US", &[("kind", "serial".into())]), "Other");
        // `#` in a select inside a plural is the plural value.
        let nested = "{n, plural, one {{g, select, f {# Datei} other {# Ding}}} other {# Dateien}}";
        assert_eq!(fmt(nested, "de-DE", &[("n", 1.into()), ("g", "f".into())]), "1 Datei");
        assert_eq!(fmt("{n, number} items", "en-US", &[("n", 3.into())]), "3 items");
    }

    #[test]
    fn invalid_messages_show_as_written() {
        assert_eq!(fmt("Unclosed {name", "en-US", &[("name", "x".into())]), "Unclosed {name");
        assert_eq!(fmt("Stray } brace", "en-US", &[]), "Stray } brace");
        assert!(Message::try_parse("Unclosed {name").is_none());
        assert!(Message::try_parse("Stray } brace").is_none());
    }

    #[test]
    fn argument_names() {
        let names = |source: &str| Message::try_parse(source).unwrap().arg_names().into_iter().collect::<Vec<_>>();
        assert_eq!(names("Plain '{quoted}'"), Vec::<String>::new());
        assert_eq!(names("{n, plural, one {# {kind}} other {{g, select, f {{who}} other {x}}}} at {time, number}"), ["g", "kind", "n", "time", "who"]);
    }
}
