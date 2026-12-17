//! Processes, SSH and serial ports: start a local program and talk to it, run a program on an
//! SSH session, add and remove port forwards, list serial ports and open one.

use tabby_plugin::prelude::*;
use tabby_plugin::process::{self, ProcessSpec};
use tabby_plugin::serial::{self, SerialOptions};
use tabby_plugin::ssh::{self, Forward};
use tabby_plugin::streams::StreamEnd;

#[derive(Default)]
pub struct ProcessExample;

#[tabby_plugin::plugin]
impl Plugin for ProcessExample {
    fn run_command(&'static self, id: &str, _args: Args, context: CommandContext) -> Result<(), String> {
        match id {
            "run" => {
                // `process_programs` allows starting the program; arguments are not a shell.
                let stream = process::spawn(&ProcessSpec::new("cat").arg("-").pty(80, 24)).map_err(|e| e.message)?;
                spawn(async move {
                    let _ = stream.write("hello\n").await;
                    stream.close_input();
                    let output = stream.output().await;
                    log::info(format!("cat said {:?}, {}", String::from_utf8_lossy(&output.stdout).trim_end(), end(&output.end)));
                });
                Ok(())
            }
            "ssh" => {
                let session = context.session.ok_or_else(|| t!("No SSH session is focused"))?;
                // An SSH exec channel: no environment or working folder.
                let stream = ssh::exec(session, &ProcessSpec::new("uname")).map_err(|e| e.message)?;
                spawn(async move {
                    let output = stream.output().await;
                    log::info(format!("{session}: {:?}, {}", String::from_utf8_lossy(&output.stdout).trim_end(), end(&output.end)));
                });
                Ok(())
            }
            "forward" => {
                let session = context.session.ok_or_else(|| t!("No SSH session is focused"))?;
                spawn(async move {
                    let forward = Forward::local(0, "example.com", 80);
                    match ssh::forward_add(session, &forward).await {
                        Ok(added) => {
                            let count = ssh::forwards(session).map_or(0, |f| f.len());
                            log::info(format!("added {}:{} -> {}:{}; {count} forward(s)", added.bind_host, added.bind_port, added.target_host, added.target_port));
                            if let Err(e) = ssh::forward_remove(session, &added) {
                                log::warn(format!("removing the forward: {}", e.message));
                            }
                        }
                        Err(e) => log::warn(format!("adding the forward: {}", e.message)),
                    }
                });
                Ok(())
            }
            "ports" => {
                let ports = serial::list_ports().map_err(|e| e.message)?;
                log::info(format!("{} port(s): {}", ports.len(), ports.iter().map(|p| p.name.as_str()).collect::<Vec<_>>().join(", ")));
                Ok(())
            }
            "serial" => {
                let stream = serial::open("ttyUSB0", &SerialOptions::new(9600)).map_err(|e| e.message)?;
                stream.try_write("AT\r").map_err(|e| e.message)?;
                spawn(async move {
                    let output = stream.output().await;
                    log::info(format!("ttyUSB0: {:?}, {}", String::from_utf8_lossy(&output.stdout).trim_end(), end(&output.end)));
                });
                Ok(())
            }
            other => Err(format!("unknown command {other}")),
        }
    }
}

fn end(end: &StreamEnd) -> String {
    match end {
        StreamEnd::Closed => "closed".into(),
        StreamEnd::Exited(Some(code)) => format!("exit {code}"),
        StreamEnd::Exited(None) => "exit by signal".into(),
        StreamEnd::Failed(error) => format!("failed: {}", error.message),
    }
}
