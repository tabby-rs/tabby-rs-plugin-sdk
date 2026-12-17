//! CLDR cardinal plural categories for the languages of the official language list.

/// The plural category (`zero`, `one`, `two`, `few`, `many` or `other`) of `n` in language
/// `lang` (a code such as `pt-PT`).
pub fn category(lang: &str, n: f64) -> &'static str {
    let n = n.abs();
    // Operands: integer part `i`, visible fraction digits `v`, fraction digits `f` and `f` without
    // trailing zeros `t`, from the number as JavaScript prints it.
    let text = if n.fract() == 0. { format!("{}", n as u64) } else { format!("{n}") };
    let (int, frac) = text.split_once('.').unwrap_or((&text, ""));
    let i: u64 = int.parse().unwrap_or(0);
    let v = frac.len();
    let f: u64 = frac.parse().unwrap_or(0);
    let t: u64 = frac.trim_end_matches('0').parse().unwrap_or(0);
    let language = lang.split(['-', '_']).next().unwrap_or(lang);
    let slavic = |i: u64, v: usize| -> &'static str {
        if v != 0 { return "other"; }
        match (i % 10, i % 100) {
            (1, m) if m != 11 => "one",
            (2..=4, m) if !(12..=14).contains(&m) => "few",
            _ => "many",
        }
    };
    match language {
        "id" | "ja" | "ko" | "zh" => "other",
        "af" | "bg" | "es" | "tr" => if n == 1. { "one" } else { "other" },
        "de" | "en" | "it" | "sv" => if i == 1 && v == 0 { "one" } else { "other" },
        "da" => if n == 1. || (t != 0 && i <= 1) { "one" } else { "other" },
        "fr" => if i <= 1 { "one" } else { "other" },
        "pt" if lang == "pt-PT" => if i == 1 && v == 0 { "one" } else { "other" },
        "pt" => if i <= 1 { "one" } else { "other" },
        "cs" => match (i, v) {
            (1, 0) => "one",
            (2..=4, 0) => "few",
            (_, 0) => "other",
            _ => "many",
        },
        "pl" => match slavic(i, v) {
            "one" if i != 1 => "many",
            category => category,
        },
        "ru" | "uk" => slavic(i, v),
        // Integers by `i`, fractions by `f`; no `many`.
        "hr" | "sr" => match slavic(if v == 0 { i } else { f }, 0) {
            "many" => "other",
            category => category,
        },
        _ => if i == 1 && v == 0 { "one" } else { "other" },
    }
}

#[cfg(test)]
mod tests {
    use super::category;

    #[test]
    fn categories() {
        assert_eq!(category("en-US", 1.), "one");
        assert_eq!(category("en-US", 0.), "other");
        assert_eq!(category("en-US", 1.5), "other");
        assert_eq!(category("fr-FR", 0.), "one");
        assert_eq!(category("fr-FR", 1.5), "one");
        assert_eq!(category("pt-BR", 0.), "one");
        assert_eq!(category("pt-PT", 0.), "other");
        assert_eq!(category("zh-CN", 1.), "other");
        assert_eq!(category("cs-CZ", 3.), "few");
        assert_eq!(category("cs-CZ", 5.), "other");
        assert_eq!(category("cs-CZ", 1.5), "many");
        assert_eq!(category("pl-PL", 1.), "one");
        assert_eq!(category("pl-PL", 22.), "few");
        assert_eq!(category("pl-PL", 21.), "many");
        assert_eq!(category("pl-PL", 12.), "many");
        assert_eq!(category("uk-UA", 101.), "one");
        assert_eq!(category("uk-UA", 111.), "many");
        assert_eq!(category("hr-HR", 21.), "one");
        assert_eq!(category("sr-SP", 24.), "few");
        assert_eq!(category("sr-SP", 25.), "other");
        assert_eq!(category("hr-HR", 1.1), "one");
        assert_eq!(category("da-DK", 0.5), "one");
        assert_eq!(category("da-DK", 2.), "other");
    }
}
