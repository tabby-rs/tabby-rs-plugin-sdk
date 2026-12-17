//! The plugin package description shared by the SDK's tools: the manifest `plugin.toml`
//! ([`Manifest`]), the catalog of interfaces, events and capabilities ([`catalog`]), the
//! translations `locales/<language>.po` ([`po`], [`message`], [`LANGUAGES`]), and the plugin
//! registry ([`registry`]) with the index generated from it ([`index`]).
//!
//! Used at build time by `tabby-plugin-macros`, by the mock host of `tabby-plugin-test` and by
//! `tabby-plugin` (the command line tool); plugins do not depend on it.

pub mod catalog;
pub mod index;
mod manifest;
pub mod message;
mod plural;
pub mod po;
pub mod registry;

pub use manifest::*;

/// A language of the application: code (the `.po` file name) and name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Language {
    pub code: &'static str,
    pub name: &'static str,
}

/// The languages of the application, the codes plugins' translations may use.
pub const LANGUAGES: &[Language] = &[
    Language { code: "af-ZA", name: "Afrikaans" },
    Language { code: "id-ID", name: "Bahasa Indonesia" },
    Language { code: "cs-CZ", name: "Čeština" },
    Language { code: "da-DK", name: "Dansk" },
    Language { code: "de-DE", name: "Deutsch" },
    Language { code: "en-GB", name: "English (UK)" },
    Language { code: "en-US", name: "English (US)" },
    Language { code: "es-ES", name: "Español" },
    Language { code: "fr-FR", name: "Français" },
    Language { code: "hr-HR", name: "Hrvatski" },
    Language { code: "it-IT", name: "Italiano" },
    Language { code: "pl-PL", name: "Polski" },
    Language { code: "pt-PT", name: "Português" },
    Language { code: "pt-BR", name: "Português do Brasil" },
    Language { code: "sv-SE", name: "Svenska" },
    Language { code: "tr-TR", name: "Türkçe" },
    Language { code: "bg-BG", name: "Български" },
    Language { code: "ru-RU", name: "Русский" },
    Language { code: "sr-SP", name: "Српски" },
    Language { code: "uk-UA", name: "Українська" },
    Language { code: "ja-JP", name: "日本語" },
    Language { code: "ko-KR", name: "한국어" },
    Language { code: "zh-CN", name: "中文（简体）" },
    Language { code: "zh-TW", name: "中文 (繁體)" },
];

/// Folder of a plugin holding its translations, `<language code>.po` files.
pub const LOCALES_DIR: &str = "locales";

/// The translation files of the plugin folder `dir`: language code (the file name without `.po`)
/// and path, by code; none without a [`LOCALES_DIR`] folder.
pub fn locale_files(dir: &std::path::Path) -> Vec<(String, std::path::PathBuf)> {
    let Ok(entries) = std::fs::read_dir(dir.join(LOCALES_DIR)) else { return Vec::new() };
    let mut files: Vec<(String, std::path::PathBuf)> = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|t| t.is_file()))
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "po"))
        .filter_map(|path| Some((path.file_stem()?.to_str()?.to_owned(), path)))
        .collect();
    files.sort();
    files
}

/// The source of the component interfaces, shared by SDK code generation and validation.
#[doc(hidden)]
pub const WIT: &[(&str, &str)] = &[
    ("types.wit", include_str!("../wit/types.wit")),
    ("host.wit", include_str!("../wit/host.wit")),
    ("events.wit", include_str!("../wit/events.wit")),
    ("exports.wit", include_str!("../wit/exports.wit")),
    ("worlds.wit", include_str!("../wit/worlds.wit")),
];
