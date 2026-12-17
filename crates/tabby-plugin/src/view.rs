//! View trees of panels: built with [`View`]'s constructors and attribute
//! methods, sent as JSON. The host draws them with the application's theme; it ignores
//! attributes an element does not have, and disables interactive elements without a unique
//! `key`.
//!
//! ```
//! use tabby_plugin::view::{Space, Tone, View};
//! let view = View::column().gap(Space::Medium).child(View::heading("Rules")).child(
//!     View::list().key("rules").child(View::item("errors").key("rule-0").tone(Tone::Danger)),
//! );
//! assert_eq!(view.to_value()["children"][1]["children"][0]["tone"], "danger");
//! ```

use serde_json::{Map, Value};

/// Spacing: 0, 4, 8 or 16 px.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Space {
    None,
    Small,
    Medium,
    Large,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Start,
    Center,
    End,
}

/// A color of the interface theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Normal,
    Muted,
    Primary,
    Success,
    Warning,
    Danger,
    Info,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextSize {
    Small,
    Normal,
    Large,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonKind {
    Primary,
    Secondary,
    Danger,
    Link,
}

macro_rules! names {
    ($($t:ident { $($v:ident = $s:literal),* })*) => {$(
        impl $t {
            pub fn as_str(self) -> &'static str {
                match self { $($t::$v => $s),* }
            }
        }
    )*};
}

names! {
    Space { None = "none", Small = "small", Medium = "medium", Large = "large" }
    Align { Start = "start", Center = "center", End = "end" }
    Tone { Normal = "normal", Muted = "muted", Primary = "primary", Success = "success", Warning = "warning", Danger = "danger", Info = "info" }
    TextSize { Small = "small", Normal = "normal", Large = "large" }
    ButtonKind { Primary = "primary", Secondary = "secondary", Danger = "danger", Link = "link" }
}

/// A column of a [`View::table`].
#[derive(Debug, Clone, PartialEq)]
pub struct Column {
    title: String,
    width: Option<f32>,
    align: Option<Align>,
    sortable: bool,
}

impl Column {
    pub fn new(title: impl Into<String>) -> Self {
        Self { title: title.into(), width: None, align: None, sortable: false }
    }

    /// Width in pixels; the columns without one share the rest.
    pub fn width(mut self, pixels: f32) -> Self {
        self.width = Some(pixels);
        self
    }

    pub fn align(mut self, align: Align) -> Self {
        self.align = Some(align);
        self
    }

    /// Clicking the title sends a `sort` event with the sort asked for, `{"column": <index>,
    /// "descending": <bool>}`: the other direction for the sorted column, ascending for another.
    pub fn sortable(mut self) -> Self {
        self.sortable = true;
        self
    }

    fn to_json(&self) -> Value {
        let mut m = Map::new();
        m.insert("title".into(), self.title.clone().into());
        if let Some(width) = self.width {
            m.insert("width".into(), width.into());
        }
        if let Some(align) = self.align {
            m.insert("align".into(), align.as_str().into());
        }
        if self.sortable {
            m.insert("sortable".into(), true.into());
        }
        Value::Object(m)
    }
}

/// An element of a view tree with its attributes and children.
#[derive(Debug, Clone, PartialEq)]
pub struct View {
    kind: &'static str,
    attrs: Map<String, Value>,
    children: Vec<View>,
}

impl View {
    fn new(kind: &'static str) -> Self {
        View { kind, attrs: Map::new(), children: Vec::new() }
    }

    fn with(kind: &'static str, name: &str, value: impl Into<Value>) -> Self {
        View::new(kind).attr(name, value)
    }

    /// Children top to bottom; `gap`, `padding`, `align`, `scroll`.
    pub fn column() -> Self {
        View::new("column")
    }

    /// Children left to right; `gap`, `padding`, `align`.
    pub fn row() -> Self {
        View::new("row")
    }

    /// A titled section that folds (interactive: give it a `key`); `expanded`.
    pub fn group(title: impl Into<String>) -> Self {
        View::with("group", "title", title.into())
    }

    pub fn separator() -> Self {
        View::new("separator")
    }

    /// Takes the free space.
    pub fn spacer() -> Self {
        View::new("spacer")
    }

    pub fn heading(text: impl Into<String>) -> Self {
        View::with("heading", "text", text.into())
    }

    /// `tone`, `size`, `bold`, `mono`, `wrap`, `selectable`.
    pub fn text(text: impl Into<String>) -> Self {
        View::with("text", "text", text.into())
    }

    /// `tone`.
    pub fn badge(text: impl Into<String>) -> Self {
        View::with("badge", "text", text.into())
    }

    /// A built-in icon (Font Awesome name); `tone`.
    pub fn icon(name: impl Into<String>) -> Self {
        View::with("icon", "name", name.into())
    }

    /// An SVG file of the plugin package; `tone`.
    pub fn icon_file(path: impl Into<String>) -> Self {
        View::with("icon", "file", path.into())
    }

    /// Sends `click`; `icon`, `kind`, `enabled`.
    pub fn button(label: impl Into<String>) -> Self {
        View::with("button", "label", label.into())
    }

    /// A text box sending `change` and `submit`; `value` (`None`: the user's text is kept),
    /// `placeholder`, `password`, `multiline`, `enabled`.
    pub fn input(value: Option<&str>) -> Self {
        let view = View::new("input");
        match value {
            Some(value) => view.attr("value", value),
            None => view,
        }
    }

    /// Sends `toggle`; `enabled`.
    pub fn checkbox(label: impl Into<String>, checked: bool) -> Self {
        View::with("checkbox", "label", label.into()).attr("checked", checked)
    }

    /// Options as value and label; sends `change`; `enabled`.
    pub fn select<V: Into<String>, L: Into<String>>(options: impl IntoIterator<Item = (V, L)>, value: Option<&str>) -> Self {
        let options: Vec<Value> = options.into_iter().map(|(v, l)| Value::Array(vec![v.into().into(), l.into().into()])).collect();
        let view = View::with("select", "options", options);
        match value {
            Some(value) => view.attr("value", value),
            None => view,
        }
    }

    /// A list of [`item`](Self::item)s sending `select` and `activate`; `selectable`, `selected`.
    pub fn list() -> Self {
        View::new("list")
    }

    /// An item of a list (with a `key`); `description`, `icon`, `tone`, `badge`.
    pub fn item(title: impl Into<String>) -> Self {
        View::with("item", "title", title.into())
    }

    /// A table of [`table_row`](Self::table_row)s sending `select`, `activate` and `sort`;
    /// `sort`, `selectable`, `selected`.
    pub fn table(columns: impl IntoIterator<Item = Column>) -> Self {
        View::with("table", "columns", columns.into_iter().map(|c| c.to_json()).collect::<Vec<_>>())
    }

    /// A row of a table: its key and the text of each column; `tone`.
    pub fn table_row<C: Into<String>>(key: impl Into<String>, cells: impl IntoIterator<Item = C>) -> Self {
        let cells: Vec<Value> = cells.into_iter().map(|c| Value::String(c.into())).collect();
        View::with("row", "cells", cells).key(key)
    }

    /// A progress bar from 0 to 1; `None` is indeterminate.
    pub fn progress(value: Option<f32>) -> Self {
        let view = View::new("progress");
        match value {
            Some(value) => view.attr("value", value.clamp(0., 1.)),
            None => view,
        }
    }

    /// A small chart of values from 0 to 1; `tone`.
    pub fn sparkline(values: impl IntoIterator<Item = f32>) -> Self {
        View::with("sparkline", "values", values.into_iter().map(|v| v.clamp(0., 1.)).collect::<Vec<_>>())
    }

    /// Sets attribute `name`: for attributes added in 1.x that have no method yet.
    pub fn attr(mut self, name: &str, value: impl Into<Value>) -> Self {
        self.attrs.insert(name.to_string(), value.into());
        self
    }

    /// The key events of an interactive element carry; unique in the tree.
    pub fn key(self, key: impl Into<String>) -> Self {
        self.attr("key", key.into())
    }

    pub fn gap(self, gap: Space) -> Self {
        self.attr("gap", gap.as_str())
    }

    pub fn padding(self, padding: Space) -> Self {
        self.attr("padding", padding.as_str())
    }

    pub fn align(self, align: Align) -> Self {
        self.attr("align", align.as_str())
    }

    pub fn scroll(self) -> Self {
        self.attr("scroll", true)
    }

    /// Takes the free space of the row or column it is in.
    pub fn grow(self) -> Self {
        self.attr("grow", true)
    }

    pub fn expanded(self, expanded: bool) -> Self {
        self.attr("expanded", expanded)
    }

    pub fn tone(self, tone: Tone) -> Self {
        self.attr("tone", tone.as_str())
    }

    pub fn size(self, size: TextSize) -> Self {
        self.attr("size", size.as_str())
    }

    pub fn bold(self) -> Self {
        self.attr("bold", true)
    }

    pub fn mono(self) -> Self {
        self.attr("mono", true)
    }

    pub fn wrap(self) -> Self {
        self.attr("wrap", true)
    }

    pub fn selectable(self) -> Self {
        self.attr("selectable", true)
    }

    pub fn enabled(self, enabled: bool) -> Self {
        self.attr("enabled", enabled)
    }

    /// A button's style.
    pub fn kind(self, kind: ButtonKind) -> Self {
        self.attr("kind", kind.as_str())
    }

    /// A button's or item's icon (Font Awesome name).
    pub fn with_icon(self, icon: impl Into<String>) -> Self {
        self.attr("icon", icon.into())
    }

    pub fn placeholder(self, text: impl Into<String>) -> Self {
        self.attr("placeholder", text.into())
    }

    pub fn password(self) -> Self {
        self.attr("password", true)
    }

    pub fn multiline(self) -> Self {
        self.attr("multiline", true)
    }

    pub fn description(self, text: impl Into<String>) -> Self {
        self.attr("description", text.into())
    }

    /// An item's badge text.
    pub fn with_badge(self, text: impl Into<String>) -> Self {
        self.attr("badge", text.into())
    }

    /// The key of the selected item or row.
    pub fn selected(self, key: impl Into<String>) -> Self {
        self.attr("selected", key.into())
    }

    /// A table's sort: column index and direction.
    pub fn sort(self, column: usize, descending: bool) -> Self {
        self.attr("sort", serde_json::json!({ "column": column, "descending": descending }))
    }

    pub fn child(mut self, child: View) -> Self {
        self.children.push(child);
        self
    }

    pub fn children(mut self, children: impl IntoIterator<Item = View>) -> Self {
        self.children.extend(children);
        self
    }

    /// The element type (`column`, `text`, …).
    pub fn element(&self) -> &str {
        self.kind
    }

    /// The value of attribute `name`.
    pub fn get(&self, name: &str) -> Option<&Value> {
        self.attrs.get(name)
    }

    pub fn child_views(&self) -> &[View] {
        &self.children
    }

    /// The element with key `key` in this tree, depth first.
    pub fn find(&self, key: &str) -> Option<&View> {
        if self.get("key").and_then(Value::as_str) == Some(key) {
            return Some(self);
        }
        self.children.iter().find_map(|c| c.find(key))
    }

    /// The texts of the tree (`text`, `label`, `title` attributes), depth first: what tests look
    /// for.
    pub fn texts(&self) -> Vec<&str> {
        let mut out: Vec<&str> = ["text", "label", "title"].iter().filter_map(|a| self.get(a).and_then(Value::as_str)).collect();
        if let Some(Value::Array(cells)) = self.get("cells") {
            out.extend(cells.iter().filter_map(Value::as_str));
        }
        for child in &self.children {
            out.extend(child.texts());
        }
        out
    }

    pub fn to_value(&self) -> Value {
        let mut m = Map::new();
        m.insert("type".into(), self.kind.into());
        m.extend(self.attrs.iter().map(|(k, v)| (k.clone(), v.clone())));
        if !self.children.is_empty() {
            m.insert("children".into(), Value::Array(self.children.iter().map(View::to_value).collect()));
        }
        Value::Object(m)
    }

    pub fn to_json(&self) -> String {
        self.to_value().to_string()
    }

    /// Reads a view tree from JSON (what tests get back from `render`).
    pub fn from_value(value: &Value) -> Option<View> {
        let object = value.as_object()?;
        let kind = KINDS.iter().copied().find(|k| Some(*k) == object.get("type").and_then(Value::as_str))?;
        let mut view = View::new(kind);
        for (name, value) in object {
            match name.as_str() {
                "type" => {}
                "children" => view.children = value.as_array()?.iter().filter_map(View::from_value).collect(),
                _ => {
                    view.attrs.insert(name.clone(), value.clone());
                }
            }
        }
        Some(view)
    }
}

const KINDS: &[&str] = &[
    "column", "row", "group", "separator", "spacer", "heading", "text", "badge", "icon", "button", "input", "checkbox", "select", "list", "item",
    "table", "progress", "sparkline",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_the_json_the_host_reads() {
        let view = View::column()
            .gap(Space::Small)
            .scroll()
            .child(View::text("Hello").tone(Tone::Muted).mono())
            .child(View::button("Run").key("run").kind(ButtonKind::Primary).enabled(false))
            .child(View::select([("a", "A"), ("b", "B")], Some("b")).key("pick"))
            .child(
                View::table([Column::new("Host").sortable(), Column::new("Port").width(60.).align(Align::End)])
                    .key("hosts")
                    .sort(0, true)
                    .child(View::table_row("h1", ["example.com", "22"]).tone(Tone::Success)),
            )
            .child(View::progress(Some(1.5)));
        let json: Value = serde_json::from_str(&view.to_json()).unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "type": "column", "gap": "small", "scroll": true,
                "children": [
                    {"type": "text", "text": "Hello", "tone": "muted", "mono": true},
                    {"type": "button", "label": "Run", "key": "run", "kind": "primary", "enabled": false},
                    {"type": "select", "options": [["a", "A"], ["b", "B"]], "value": "b", "key": "pick"},
                    {"type": "table", "columns": [{"title": "Host", "sortable": true}, {"title": "Port", "width": 60.0, "align": "end"}],
                     "key": "hosts", "sort": {"column": 0, "descending": true},
                     "children": [{"type": "row", "cells": ["example.com", "22"], "key": "h1", "tone": "success"}]},
                    {"type": "progress", "value": 1.0},
                ]
            })
        );
        let back = View::from_value(&json).unwrap();
        assert_eq!(back.find("run").unwrap().get("label"), Some(&Value::from("Run")));
        assert_eq!(back.texts(), ["Hello", "Run", "example.com", "22"]);
    }
}
