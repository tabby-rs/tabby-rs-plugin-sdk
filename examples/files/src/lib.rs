//! Files: list a folder, read, write, and copy between this computer and an SFTP server, with a
//! transfer's progress. Every operation is a request answered later.

use tabby_plugin::files::{self, Location};
use tabby_plugin::prelude::*;

/// A local path under the home folder: the plugin runs on WASI and cannot tell the host's paths,
/// so they come from the application.
fn local(name: &str) -> String {
    format!("{}/{}", app::platform().home, name)
}

#[derive(Default)]
pub struct FilesExample;

#[tabby_plugin::plugin]
impl Plugin for FilesExample {
    fn run_command(&'static self, id: &str, _args: Args, context: CommandContext) -> Result<(), String> {
        match id {
            "list" => {
                spawn(async move { match files::list(Location::Local, &local("data")).await {
                    Ok(entries) => log::info(format!("{}: {}", entries.len(), entries.iter().map(|e| e.name.as_str()).collect::<Vec<_>>().join(", "))),
                    Err(e) => log::warn(e.message),
                } });
                Ok(())
            }
            "read" => {
                spawn(async move { match files::read(Location::Local, &local("motd"), 0, 1024).await {
                    Ok(data) => log::info(format!("read {:?}", String::from_utf8_lossy(&data))),
                    Err(e) => log::warn(e.message),
                } });
                Ok(())
            }
            "write" => {
                spawn(async move {
                    let data = b"example\n";
                    let path = local("example.txt");
                    if let Err(e) = files::write(Location::Local, &path, data, false).await {
                        log::warn(e.message);
                        return;
                    }
                    match files::stat(Location::Local, &path).await {
                        Ok(stat) => log::info(format!("wrote {} bytes", stat.size)),
                        Err(e) => log::warn(e.message),
                    }
                });
                Ok(())
            }
            "transfer" => {
                let session = context.session.ok_or_else(|| t!("No SSH session is focused"))?;
                // Local files need `files`, the SFTP side `sftp`.
                let mut transfer = files::transfer(Location::Local, &local("example.txt"), Location::Sftp(session), "/remote/example.txt")
                    .map_err(|e| e.message)?;
                spawn(async move {
                    let mut done = 0;
                    while let Some(progress) = transfer.progress().await {
                        done = progress.done;
                    }
                    match transfer.await {
                        Ok(()) => log::info(format!("transferred {done} bytes")),
                        Err(e) => log::warn(format!("transfer: {}", e.message)),
                    }
                });
                Ok(())
            }
            other => Err(format!("unknown command {other}")),
        }
    }
}
