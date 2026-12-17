//! Translations: the English `msgid`s are in the code and the manifest; `locales/<language>.po`
//! holds the translations. `tabby-plugin i18n` finds the texts and updates the files.

use tabby_plugin::prelude::*;

#[derive(Default)]
pub struct I18nExample;

#[tabby_plugin::plugin]
impl Plugin for I18nExample {
    fn run_command(&'static self, id: &str, args: Args, _context: CommandContext) -> Result<(), String> {
        match id {
            "greet" => {
                let name = if args.is_empty() { t!("World") } else { args.0.clone() };
                log::info(t!("Hello, {name}!", name = name));
                // ICU plural: the translator writes the plural forms of the language.
                log::info(t!("{count, plural, one {# greeting} other {# greetings}}", count = 3));
                // The same text may differ by context.
                log::info(t!(context: "moment", "Morning"));
                Ok(())
            }
            other => Err(format!("unknown command {other}")),
        }
    }
}
