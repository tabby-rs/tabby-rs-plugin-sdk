//! Menu items: returned by `menu_items` and `panel_item_menu`, sent as a
//! JSON array.

use serde_json::{Map, Value};

use crate::ui::Args;

/// How an item shows a check mark.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Check {
    None,
    Checkbox,
    Radio,
}

/// A menu item: runs a command of the plugin, or opens its `children` as a submenu.
#[derive(Debug, Clone, PartialEq)]
pub struct MenuItem {
    label: String,
    command: Option<String>,
    args: Args,
    check: Check,
    checked: bool,
    enabled: bool,
    children: Vec<MenuItem>,
}

impl MenuItem {
    /// An item running `command` (an `id` of `contributes.commands`).
    pub fn new(label: impl Into<String>, command: impl Into<String>) -> Self {
        Self { label: label.into(), command: Some(command.into()), args: Args::default(), check: Check::None, checked: false, enabled: true, children: Vec::new() }
    }

    /// A submenu.
    pub fn submenu(label: impl Into<String>, children: impl IntoIterator<Item = MenuItem>) -> Self {
        Self { label: label.into(), command: None, args: Args::default(), check: Check::None, checked: false, enabled: true, children: children.into_iter().collect() }
    }

    /// The command's JSON arguments, sent as a JSON value.
    pub fn args(mut self, args: impl Into<Args>) -> Self {
        self.args = args.into();
        self
    }

    pub fn checkbox(mut self, checked: bool) -> Self {
        self.check = Check::Checkbox;
        self.checked = checked;
        self
    }

    pub fn radio(mut self, checked: bool) -> Self {
        self.check = Check::Radio;
        self.checked = checked;
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn command(&self) -> Option<&str> {
        self.command.as_deref()
    }

    pub fn to_value(&self) -> Value {
        let mut m = Map::new();
        m.insert("label".into(), self.label.clone().into());
        if let Some(command) = &self.command {
            m.insert("command".into(), command.clone().into());
        }
        if !self.args.is_empty() {
            m.insert("args".into(), self.args.value());
        }
        let check = match self.check {
            Check::None => None,
            Check::Checkbox => Some("checkbox"),
            Check::Radio => Some("radio"),
        };
        if let Some(check) = check {
            m.insert("check".into(), check.into());
            m.insert("checked".into(), self.checked.into());
        }
        if !self.enabled {
            m.insert("enabled".into(), false.into());
        }
        if !self.children.is_empty() {
            m.insert("children".into(), Value::Array(self.children.iter().map(MenuItem::to_value).collect()));
        }
        Value::Object(m)
    }
}

/// `items` as the JSON array the host reads.
pub fn to_json(items: &[MenuItem]) -> String {
    Value::Array(items.iter().map(MenuItem::to_value).collect()).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn items_as_json() {
        let items = [
            MenuItem::new("Toggle", "toggle").checkbox(true),
            MenuItem::submenu("Run", [MenuItem::new("First", "run").args("{\"n\":1}").enabled(false)]),
        ];
        let json: Value = serde_json::from_str(&to_json(&items)).unwrap();
        assert_eq!(
            json,
            serde_json::json!([
                {"label": "Toggle", "command": "toggle", "check": "checkbox", "checked": true},
                {"label": "Run", "children": [{"label": "First", "command": "run", "args": {"n": 1}, "enabled": false}]},
            ])
        );
    }
}
