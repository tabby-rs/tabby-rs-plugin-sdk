//! Conformance of commands (`plugin-api.md` 3.1), toolbar buttons, menus and the status bar
//! (3.3–3.5), panels (3.6), notifications and attention marks (3.7), the clipboard (3.8), file
//! dialogs and links (3.9), the application state (3.10) and session color schemes (2.3).
//!
//! - command `echo` writes its arguments and context as `seen echo …`
//! - command `fail` returns an error
//! - cases (command `case`):
//!   - `app`: the application state as `seen app …`
//!   - `ui`: status bar, toolbar, notifications, clipboard, links, attention, color schemes
//!   - `notify-limit`: eight notifications at once, all answered `ok` (the host shows five)
//!   - `open-url-later`: a link opened outside a user action is `denied`
//!   - `requests`: clipboard, file dialogs (the host's answers, a cancel, the size limit)
//!   - `request-limit`: the 65th request waiting at a time is refused with `limit`
//!   - `panels`: opening, titles, invalidating, closing; `panel-limit`: at most 16
//!   - `trap`: crashes
//! - panels render a table, write `seen panel-open …`, `seen panel-close …`, `seen render …`
//!   and `seen panel-event …`; a `submit` opens a link (a user action)
//! - menus: `terminal` gets an item running `echo` with arguments, `toolbar-button:case` a
//!   submenu; a row's menu names the row

use std::cell::RefCell;

use tabby_plugin::Result;
use serde_json::json;
use tabby_conformance::{Check, case_name, ensure, expect_code, report, run, seen, spawn_case, unit};
use tabby_plugin::prelude::*;
use tabby_plugin::ui::CommandCall;
use tabby_plugin::view::{Align, Column};

#[derive(Default)]
pub struct Ui;

thread_local! {
    /// Renders per panel instance.
    static RENDERS: RefCell<std::collections::HashMap<PanelInstance, u32>> = RefCell::default();
}

fn app() -> Check {
    let platform = app::platform();
    let theme = app::theme();
    seen(format!(
        "app version={} os={} arch={} home={} language={} utc-offset={} focused={} dark={} accent={}",
        app::version(),
        platform.os,
        platform.arch,
        platform.home,
        app::language(),
        app::utc_offset(),
        app::focused(),
        theme.dark,
        theme.accent,
    ));
    ensure!(!platform.arch.is_empty(), "no arch");
    ensure!(!app::version().is_empty(), "no version");
    Ok(())
}

fn ui_functions() -> Check {
    let ok = |what: &str, result: Result<()>| result.map_err(|e| format!("{what}: {e}"));
    ok("notify", ui::notify("Title", "Body"))?;
    ok("notify on-click", ui::notify_with_action("Click", "me", &CommandCall::new("echo").args(r#"{"from":"notification"}"#)))?;
    expect_code("notify unknown command", ui::notify_with_action("x", "y", &CommandCall::new("nope")), ErrorCode::NotFound)?;
    ok("set-status-text", ui::set_status_text("state", "busy"))?;
    expect_code("set-status-text unknown", ui::set_status_text("nope", "x"), ErrorCode::NotFound)?;
    ok("set-toolbar-button", ui::set_toolbar_button("echo", Some("Echoed"), false))?;
    ok("set-toolbar-button default title", ui::set_toolbar_button("case", None, true))?;
    expect_code("set-toolbar-button unknown", ui::set_toolbar_button("nope", None, true), ErrorCode::NotFound)?;
    ok("clipboard-write", clipboard::write("copied"))?;
    ok("open-url in a command", ui::open_url("https://example.com/a"))?;
    expect_code("open-url ftp", ui::open_url("ftp://example.com/"), ErrorCode::Invalid)?;
    ok("set-attention", sessions::set_attention(5, true))?;
    expect_code("set-attention unknown session", sessions::set_attention(99, true), ErrorCode::NotFound)?;
    ok("set-color-scheme", sessions::set_color_scheme(5, Some("Dark")))?;
    ok("set-color-scheme back", sessions::set_color_scheme(5, None))?;
    expect_code("set-color-scheme unknown", sessions::set_color_scheme(5, Some("nope")), ErrorCode::NotFound)?;
    Ok(())
}

fn notify_limit() -> Check {
    for n in 0..8 {
        ui::notify("Flood", &n.to_string()).map_err(|e| format!("notify {n}: {e}"))?;
    }
    Ok(())
}

async fn open_url_later() -> Check {
    timers::sleep(10).await.map_err(|e| format!("sleep: {e}"))?;
    expect_code("open-url in a timer", ui::open_url("https://example.com/b"), ErrorCode::Denied)
}

async fn requests() -> Check {
    let text = clipboard::read().await.map_err(|e| format!("clipboard-read: {e}"))?;
    ensure!(text == "clip", "clipboard-read gave {text:?}");
    let file = ui::open_file().await.map_err(|e| format!("open-file: {e}"))?;
    ensure!(file.name == "a.txt" && file.data == b"abc", "open-file gave {} {:?}", file.name, file.data);
    expect_code("open-file over 8 MiB", ui::open_file().await, ErrorCode::Limit)?;
    let saved = ui::save_file("out.txt", b"data", false).await.map_err(|e| format!("save-file: {e}"))?;
    ensure!(saved == "out.txt", "save-file gave {saved:?}");
    expect_code("save-file cancelled", ui::save_file("cancel.txt", b"x", true).await, ErrorCode::Cancelled)?;
    expect_code("save-file path", unit(ui::save_file("a/b.txt", b"x", false).await), ErrorCode::Invalid)?;
    Ok(())
}

#[cfg(target_arch = "wasm32")]
fn request_limit() -> Check {
    use tabby_plugin::__private::bindings::tabby::plugin as wit;
    for n in 0..64 {
        wit::ui::clipboard_read().map_err(|e| format!("request {n}: {}", e.code))?;
    }
    match wit::ui::clipboard_read() {
        Err(e) if e.code == "limit" => Ok(()),
        other => Err(format!("the 65th request: {:?}", other.map_err(|e| e.code))),
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn request_limit() -> Check {
    Ok(())
}

fn panels() -> Check {
    let tab = panel::open("tab", r#"{"n":1}"#).map_err(|e| format!("open tab: {e}"))?;
    let side = panel::open("side", "ignored").map_err(|e| format!("open side: {e}"))?;
    ensure!(tab != side, "the same instance twice");
    seen(format!("panels tab={tab} side={side}"));
    panel::set_title(tab, "Titled").map_err(|e| format!("set-title: {e}"))?;
    expect_code("set-title of a sidebar panel", panel::set_title(side, "x"), ErrorCode::Invalid)?;
    expect_code("set-title unknown", panel::set_title(999_999, "x"), ErrorCode::NotFound)?;
    expect_code("invalidate unknown", panel::invalidate(999_999), ErrorCode::NotFound)?;
    expect_code("open unknown", unit(panel::open("nope", "")), ErrorCode::NotFound)?;
    for _ in 0..3 {
        panel::invalidate(tab).map_err(|e| format!("invalidate: {e}"))?;
    }
    panel::close(side);
    Ok(())
}

fn panel_limit() -> Check {
    for n in 0..16 {
        panel::open("tab", "null").map_err(|e| format!("panel {n}: {e}"))?;
    }
    expect_code("the 17th panel", unit(panel::open("tab", "null")), ErrorCode::Limit)
}

#[tabby_plugin::plugin]
impl Plugin for Ui {
    fn run_command(&'static self, id: &str, args: Args, context: CommandContext) -> Result<(), String> {
        match id {
            "echo" => {
                seen(format!(
                    "echo args={} window={:?} tab={:?} session={:?} selection={:?} source={}",
                    args.0, context.window, context.tab, context.session, context.selection, context.source
                ));
                Ok(())
            }
            "fail" => Err("failed on purpose".into()),
            _ => {
                let case = case_name(&args)?;
                match case.as_str() {
                    "app" => run(&case, app),
                    "ui" => run(&case, ui_functions),
                    "notify-limit" => run(&case, notify_limit),
                    "open-url-later" => spawn_case(&case, open_url_later()),
                    "requests" => spawn_case(&case, requests()),
                    "request-limit" => run(&case, request_limit),
                    "panels" => run(&case, panels),
                    "panel-limit" => run(&case, panel_limit),
                    "trap" => panic!("conformance trap"),
                    "ping" => report(&case, Ok(())),
                    other => report(other, Err("unknown case".into())),
                }
                Ok(())
            }
        }
    }

    fn menu_items(&'static self, location: MenuLocation, context: CommandContext) -> Vec<MenuItem> {
        seen(format!("menu {} session={:?} selection={:?}", location.as_str(), context.session, context.selection));
        match location {
            MenuLocation::Terminal => vec![
                MenuItem::new("Echo", "echo").args(r#"{"from":"menu"}"#).checkbox(true),
                MenuItem::new("Unknown", "nope"),
            ],
            MenuLocation::ToolbarButton(command) if command == "case" => {
                vec![MenuItem::submenu("Cases", [MenuItem::new("Ping", "case").args(r#""ping""#), MenuItem::new("Off", "echo").enabled(false)])]
            }
            _ => Vec::new(),
        }
    }

    fn panel_open(&'static self, instance: PanelInstance, id: &str, place: PanelPlace, arg: Args) {
        seen(format!("panel-open {instance} {id} {} {}", place.as_str(), arg.0));
    }

    fn panel_close(&'static self, instance: PanelInstance) {
        seen(format!("panel-close {instance}"));
    }

    fn panel_render(&'static self, instance: PanelInstance) -> View {
        let n = RENDERS.with_borrow_mut(|renders| {
            let n = renders.entry(instance).or_default();
            *n += 1;
            *n
        });
        seen(format!("render {instance} {n}"));
        View::column().children([
            View::heading(format!("Render {n}")),
            View::table([Column::new("Host").sortable(), Column::new("Port").width(60.0).align(Align::End)])
                .key("hosts")
                .attr("selectable", true)
                .sort(0, false)
                .children([View::table_row("h1", ["example.com", "22"]), View::table_row("h2", ["example.org", "2222"]).tone(Tone::Warning)]),
            View::input(None).key("name").placeholder("Name"),
        ])
    }

    fn panel_event(&'static self, instance: PanelInstance, event: PanelEvent) {
        seen(format!("panel-event {instance} {} {} {}", event.action.as_str(), event.key, event.value));
        if event.action == PanelAction::Submit {
            let opened = ui::open_url("https://example.com/submitted");
            seen(format!("open-url in a panel event {}", if opened.is_ok() { "ok" } else { "refused" }));
        }
    }

    fn panel_item_menu(&'static self, _instance: PanelInstance, key: &str) -> Vec<MenuItem> {
        vec![MenuItem::new(format!("Echo {key}"), "echo").args(json!({ "row": key }).to_string().as_str())]
    }
}
