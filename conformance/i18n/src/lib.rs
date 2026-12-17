//! Conformance of translations (`plugin-api.md` 11). Case `translate` (command `case`) writes
//! what `t!` gives, with arguments of both kinds and a context, as `seen translate …` lines;
//! `language-changed` writes `seen language-changed <code> <app.language>`.

use tabby_conformance::{case_name, report, seen};
use tabby_plugin::prelude::*;

#[derive(Default)]
pub struct I18n;

#[tabby_plugin::plugin]
impl Plugin for I18n {
    fn run_command(&'static self, _id: &str, args: Args, _context: CommandContext) -> Result<(), String> {
        let case = case_name(&args)?;
        match case.as_str() {
            "translate" => {
                seen(format!("translate plain {}", t!("Hello")));
                seen(format!("translate args {}", t!("Hello {name}, {count} new", name = "Tabby", count = 3)));
                seen(format!("translate context {}", t!(context: "menu", "Open")));
                seen(format!("translate missing {}", t!("Not translated")));
                report(&case, Ok(()));
            }
            "ping" => report(&case, Ok(())),
            other => report(other, Err("unknown case".into())),
        }
        Ok(())
    }

    fn on_language_changed(&'static self, language: &str) {
        seen(format!("language-changed {language} {}", app::language()));
    }
}
