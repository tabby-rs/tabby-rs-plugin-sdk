//! Profiles: read them, write one in a single batch, and offer profiles of the moment through
//! `profile-provider` (they are not saved; the host asks again after `provider_changed`).

use tabby_plugin::prelude::*;
use tabby_plugin::profiles::{Profile, ProfileChange};

#[derive(Default)]
pub struct ProfilesExample;

#[tabby_plugin::plugin]
impl Plugin for ProfilesExample {
    fn start(&'static self) {
        let _ = profiles::provider_changed();
    }

    fn run_command(&'static self, id: &str, _args: Args, _context: CommandContext) -> Result<(), String> {
        match id {
            "list" => {
                let all = profiles::list().map_err(|e| e.message)?;
                for profile in all.profiles {
                    log::info(format!("profile {:?} {} {}", profile.id, profile.name, profile.kind));
                }
                Ok(())
            }
            "add" => {
                let profile = Profile::new(t!("Example profile"), "local").option("command", "/bin/sh");
                let ids = profiles::apply(&[ProfileChange::upsert(&profile)]).map_err(|e| e.message)?;
                log::info(format!("added {}", ids.join(",")));
                Ok(())
            }
            other => Err(format!("unknown command {other}")),
        }
    }

    fn provide_profiles(&'static self) -> Vec<Profile> {
        vec![Profile::new(t!("Example dynamic profile"), "local").option("command", "/bin/sh")]
    }
}
