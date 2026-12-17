//! Translations: English `msgid`s in the code, translated by the host from
//! the plugin's `locales/<language>.po` in ICU MessageFormat. `tabby-plugin i18n` finds the texts
//! of [`t!`](crate::t) and [`msgid!`](crate::msgid) and the manifest's.
//!
//! ```ignore
//! let title = t!("Toggle highlighting");
//! let count = t!("{count, plural, one {# rule} other {# rules}}", count = rules.len());
//! let none = t!(context: "background", "Default");
//! const LABELS: [&str; 2] = [msgid!("Red"), msgid!("Blue")]; // translated where shown: translate(LABELS[0], &[], None)
//! ```

use crate::host;
#[cfg_attr(not(target_arch = "wasm32"), allow(unused_imports))]
use crate::host::Host as _;

/// An argument of a message.
#[derive(Debug, Clone, PartialEq)]
pub enum Arg {
    Text(String),
    Number(f64),
}

impl From<&str> for Arg {
    fn from(text: &str) -> Self {
        Arg::Text(text.to_string())
    }
}

impl From<String> for Arg {
    fn from(text: String) -> Self {
        Arg::Text(text)
    }
}

impl From<&String> for Arg {
    fn from(text: &String) -> Self {
        Arg::Text(text.clone())
    }
}

macro_rules! number_arg {
    ($($t:ty),*) => {$(
        impl From<$t> for Arg {
            fn from(n: $t) -> Self {
                Arg::Number(n as f64)
            }
        }
    )*};
}
number_arg!(i8, i16, i32, i64, isize, u8, u16, u32, u64, usize, f32, f64);

/// `msgid` (under `context` when given) in the interface language, with `args`; falls back to
/// `en-US.po`, then to `msgid`.
pub fn translate(msgid: &str, args: &[(&str, Arg)], context: Option<&str>) -> String {
    let args: Vec<(String, Arg)> = args.iter().map(|(name, value)| (name.to_string(), value.clone())).collect();
    host::with(|h| h.i18n_translate(msgid, &args, context))
}

/// Translates a text: `t!("msgid")`, `t!("msgid", name = value, …)`,
/// `t!(context: "ctx", "msgid", …)`. The `msgid` must be a string literal, for `tabby-plugin
/// i18n` to find it.
#[macro_export]
macro_rules! t {
    (context: $context:literal, $msgid:literal $(, $name:ident = $value:expr)* $(,)?) => {
        $crate::i18n::translate($msgid, &[$((stringify!($name), $crate::i18n::Arg::from($value))),*], Some($context))
    };
    ($msgid:literal $(, $name:ident = $value:expr)* $(,)?) => {
        $crate::i18n::translate($msgid, &[$((stringify!($name), $crate::i18n::Arg::from($value))),*], None)
    };
}

/// Marks a text for `tabby-plugin i18n` without translating it: texts kept in tables, translated
/// where shown with [`translate`].
#[macro_export]
macro_rules! msgid {
    ($msgid:literal) => {
        $msgid
    };
}
