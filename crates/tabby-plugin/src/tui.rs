//! Helpers for text interfaces in terminals (session types, middleware): ANSI styles, display
//! width and wrapping with the host terminal's widths (unicode-width 0.2), and an input line
//! editor.

use unicode_width::UnicodeWidthChar;

/// A terminal color.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Color {
    Black,
    Red,
    Green,
    Yellow,
    Blue,
    Magenta,
    Cyan,
    White,
    BrightBlack,
    BrightRed,
    BrightGreen,
    BrightYellow,
    BrightBlue,
    BrightMagenta,
    BrightCyan,
    BrightWhite,
    /// One of the 256 colors.
    Indexed(u8),
    Rgb(u8, u8, u8),
}

impl Color {
    /// SGR parameters as foreground (`background` false) or background.
    fn sgr(self, background: bool) -> String {
        let base = if background { 40 } else { 30 };
        let index = |c: Color| match c {
            Color::Black => 0,
            Color::Red => 1,
            Color::Green => 2,
            Color::Yellow => 3,
            Color::Blue => 4,
            Color::Magenta => 5,
            Color::Cyan => 6,
            Color::White => 7,
            Color::BrightBlack => 8,
            Color::BrightRed => 9,
            Color::BrightGreen => 10,
            Color::BrightYellow => 11,
            Color::BrightBlue => 12,
            Color::BrightMagenta => 13,
            Color::BrightCyan => 14,
            Color::BrightWhite => 15,
            Color::Indexed(_) | Color::Rgb(..) => 16,
        };
        match self {
            Color::Indexed(n) => format!("{};5;{n}", base + 8),
            Color::Rgb(r, g, b) => format!("{};2;{r};{g};{b}", base + 8),
            c if index(c) < 8 => (base + index(c)).to_string(),
            c => (base + 60 + index(c) - 8).to_string(),
        }
    }
}

/// A text style written as SGR escape sequences.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Style {
    pub fg: Option<Color>,
    pub bg: Option<Color>,
    pub bold: bool,
    pub dim: bool,
    pub italic: bool,
    pub underline: bool,
    pub reverse: bool,
}

impl Style {
    pub fn new() -> Self {
        Style::default()
    }

    pub fn fg(mut self, color: Color) -> Self {
        self.fg = Some(color);
        self
    }

    pub fn bg(mut self, color: Color) -> Self {
        self.bg = Some(color);
        self
    }

    pub fn bold(mut self) -> Self {
        self.bold = true;
        self
    }

    pub fn dim(mut self) -> Self {
        self.dim = true;
        self
    }

    pub fn italic(mut self) -> Self {
        self.italic = true;
        self
    }

    pub fn underline(mut self) -> Self {
        self.underline = true;
        self
    }

    pub fn reverse(mut self) -> Self {
        self.reverse = true;
        self
    }

    /// The escape sequence turning the style on; empty for the plain style.
    pub fn start(&self) -> String {
        let mut params: Vec<String> = Vec::new();
        for (on, code) in [(self.bold, "1"), (self.dim, "2"), (self.italic, "3"), (self.underline, "4"), (self.reverse, "7")] {
            if on {
                params.push(code.into());
            }
        }
        params.extend(self.fg.map(|c| c.sgr(false)));
        params.extend(self.bg.map(|c| c.sgr(true)));
        if params.is_empty() { String::new() } else { format!("\x1b[{}m", params.join(";")) }
    }

    /// `text` in this style, the attributes reset after it.
    pub fn paint(&self, text: &str) -> String {
        let start = self.start();
        if start.is_empty() { text.to_string() } else { format!("{start}{text}{RESET}") }
    }
}

/// Resets every attribute.
pub const RESET: &str = "\x1b[0m";
/// Clears from the cursor to the end of the line.
pub const CLEAR_LINE_END: &str = "\x1b[K";

/// Removes escape sequences (CSI, OSC, other ESC sequences) from `text`.
pub fn strip_ansi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\x1b' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('[') => {
                for c in chars.by_ref() {
                    if ('\x40'..='\x7e').contains(&c) {
                        break;
                    }
                }
            }
            Some(']') => {
                while let Some(c) = chars.next() {
                    if c == '\x07' || (c == '\x1b' && chars.peek() == Some(&'\\')) {
                        if c == '\x1b' {
                            chars.next();
                        }
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// The display width of a character in the terminal: 0 for control characters.
pub fn char_width(c: char) -> usize {
    c.width().unwrap_or(0)
}

/// The display width of `text` in the terminal, escape sequences not counted.
pub fn width(text: &str) -> usize {
    strip_ansi(text).chars().map(char_width).sum()
}

/// `text` (without escape sequences) in lines of at most `columns` display columns: broken at
/// spaces when a word fits on a line, else within the word; wide characters are not split.
/// Line breaks of the text are kept.
pub fn wrap(text: &str, columns: usize) -> Vec<String> {
    let columns = columns.max(1);
    let mut lines = Vec::new();
    for paragraph in text.split('\n') {
        let mut line = String::new();
        let mut line_width = 0;
        for word in split_keeping_spaces(paragraph) {
            let word_width: usize = word.chars().map(char_width).sum();
            if line_width + word_width <= columns {
                line.push_str(word);
                line_width += word_width;
                continue;
            }
            if word.trim().is_empty() {
                // Spaces at a break are dropped.
                lines.push(std::mem::take(&mut line).trim_end().to_string());
                line_width = 0;
                continue;
            }
            if line_width > 0 && word_width <= columns {
                lines.push(std::mem::take(&mut line).trim_end().to_string());
                line.push_str(word);
                line_width = word_width;
                continue;
            }
            for c in word.chars() {
                let w = char_width(c);
                if line_width + w > columns && line_width > 0 {
                    lines.push(std::mem::take(&mut line));
                    line_width = 0;
                }
                line.push(c);
                line_width += w;
            }
        }
        lines.push(line.trim_end().to_string());
    }
    lines
}

/// Words and runs of spaces in order.
fn split_keeping_spaces(text: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0;
    let mut space = None;
    for (i, c) in text.char_indices() {
        let is_space = c == ' ';
        if space.is_some_and(|s| s != is_space) {
            parts.push(&text[start..i]);
            start = i;
        }
        space = Some(is_space);
    }
    if start < text.len() {
        parts.push(&text[start..]);
    }
    parts
}

/// What [`LineEditor::feed`] made of the input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Edit {
    /// The line changed or the cursor moved: redraw with [`LineEditor::render`].
    Changed,
    /// Enter: the line, now added to the history and cleared.
    Submit(String),
    /// Ctrl+C.
    Interrupt,
    /// Ctrl+D on an empty line.
    Eof,
}

/// An input line with cursor movement, deletion and history, fed with the bytes a terminal sends
/// (session types' `input`). Keys: printable text, Backspace, Delete, ←/→, Home/End (also Ctrl+A,
/// Ctrl+E), ↑/↓ for the history, Ctrl+U/Ctrl+K delete to the start/end, Ctrl+W deletes a word,
/// Enter, Ctrl+C, Ctrl+D.
#[derive(Debug, Clone, Default)]
pub struct LineEditor {
    prompt: String,
    line: Vec<char>,
    cursor: usize,
    history: Vec<String>,
    /// Position in the history while browsing it; the line being typed is kept aside.
    browsing: Option<(usize, Vec<char>)>,
    /// An escape sequence split between two inputs.
    pending: Vec<u8>,
}

impl LineEditor {
    pub fn new(prompt: impl Into<String>) -> Self {
        LineEditor { prompt: prompt.into(), ..Default::default() }
    }

    pub fn set_prompt(&mut self, prompt: impl Into<String>) {
        self.prompt = prompt.into();
    }

    pub fn line(&self) -> String {
        self.line.iter().collect()
    }

    /// The cursor's position in characters.
    pub fn cursor(&self) -> usize {
        self.cursor
    }

    pub fn history(&self) -> &[String] {
        &self.history
    }

    /// Replaces the text, the cursor at its end.
    pub fn set_line(&mut self, text: &str) {
        self.line = text.chars().collect();
        self.cursor = self.line.len();
    }

    /// Applies the keys in `input`; returns what happened, in order.
    pub fn feed(&mut self, input: &[u8]) -> Vec<Edit> {
        let mut bytes = std::mem::take(&mut self.pending);
        bytes.extend_from_slice(input);
        let text = String::from_utf8_lossy(&bytes).into_owned();
        let chars: Vec<char> = text.chars().collect();
        let mut edits = Vec::new();
        let mut i = 0;
        while i < chars.len() {
            let c = chars[i];
            i += 1;
            let edit = match c {
                '\r' | '\n' => {
                    // CR LF is one Enter.
                    if c == '\r' && chars.get(i) == Some(&'\n') {
                        i += 1;
                    }
                    Some(self.submit())
                }
                '\x03' => Some(Edit::Interrupt),
                '\x04' if self.line.is_empty() => Some(Edit::Eof),
                '\x04' => self.delete_forward(),
                '\x7f' | '\x08' => self.delete_back(),
                '\x01' => self.move_to(0),
                '\x05' => self.move_to(self.line.len()),
                '\x02' => self.move_to(self.cursor.saturating_sub(1)),
                '\x06' => self.move_to((self.cursor + 1).min(self.line.len())),
                '\x15' => self.kill(0, self.cursor),
                '\x0b' => self.kill(self.cursor, self.line.len()),
                '\x17' => self.delete_word(),
                '\x10' => self.history_step(-1),
                '\x0e' => self.history_step(1),
                '\x1b' => {
                    let rest: String = chars[i..].iter().collect();
                    match escape(&rest) {
                        Escape::Incomplete => {
                            self.pending = format!("\x1b{rest}").into_bytes();
                            break;
                        }
                        Escape::Key(key, len) => {
                            i += len;
                            match key {
                                'A' => self.history_step(-1),
                                'B' => self.history_step(1),
                                'C' => self.move_to((self.cursor + 1).min(self.line.len())),
                                'D' => self.move_to(self.cursor.saturating_sub(1)),
                                'H' => self.move_to(0),
                                'F' => self.move_to(self.line.len()),
                                '~' => self.delete_forward(),
                                _ => None,
                            }
                        }
                        Escape::Other(len) => {
                            i += len;
                            None
                        }
                    }
                }
                c if c >= ' ' => {
                    self.line.insert(self.cursor, c);
                    self.cursor += 1;
                    Some(Edit::Changed)
                }
                _ => None,
            };
            if let Some(edit) = edit
                && !(edit == Edit::Changed && edits.last() == Some(&Edit::Changed))
            {
                edits.push(edit);
            }
        }
        edits
    }

    /// The bytes that redraw the line in place: back to the line's start, prompt and text, the
    /// rest of the line cleared, the cursor put back.
    pub fn render(&self) -> String {
        let after: usize = self.line[self.cursor..].iter().copied().map(char_width).sum();
        let mut out = format!("\r{}{}{CLEAR_LINE_END}", self.prompt, self.line());
        if after > 0 {
            out.push_str(&format!("\x1b[{after}D"));
        }
        out
    }

    /// The bytes that show `line` as entered after [`Edit::Submit`] (the editor is empty by
    /// then): the prompt and the line, then a new line.
    pub fn submitted(&self, line: &str) -> String {
        format!("\r{}{line}{CLEAR_LINE_END}\r\n", self.prompt)
    }

    fn submit(&mut self) -> Edit {
        let line = self.line();
        if !line.trim().is_empty() && self.history.last() != Some(&line) {
            self.history.push(line.clone());
        }
        self.line.clear();
        self.cursor = 0;
        self.browsing = None;
        Edit::Submit(line)
    }

    fn move_to(&mut self, cursor: usize) -> Option<Edit> {
        (cursor != self.cursor).then(|| {
            self.cursor = cursor;
            Edit::Changed
        })
    }

    fn delete_back(&mut self) -> Option<Edit> {
        (self.cursor > 0).then(|| {
            self.cursor -= 1;
            self.line.remove(self.cursor);
            Edit::Changed
        })
    }

    fn delete_forward(&mut self) -> Option<Edit> {
        (self.cursor < self.line.len()).then(|| {
            self.line.remove(self.cursor);
            Edit::Changed
        })
    }

    fn kill(&mut self, from: usize, to: usize) -> Option<Edit> {
        (from < to).then(|| {
            self.line.drain(from..to);
            self.cursor = from;
            Edit::Changed
        })
    }

    fn delete_word(&mut self) -> Option<Edit> {
        let mut start = self.cursor;
        while start > 0 && self.line[start - 1] == ' ' {
            start -= 1;
        }
        while start > 0 && self.line[start - 1] != ' ' {
            start -= 1;
        }
        self.kill(start, self.cursor)
    }

    fn history_step(&mut self, step: isize) -> Option<Edit> {
        if self.history.is_empty() {
            return None;
        }
        let current = self.browsing.as_ref().map_or(self.history.len(), |(ix, _)| *ix);
        let target = current as isize + step;
        if target < 0 || target > self.history.len() as isize {
            return None;
        }
        let target = target as usize;
        if self.browsing.is_none() {
            self.browsing = Some((target, self.line.clone()));
        }
        if target == self.history.len() {
            let (_, typed) = self.browsing.take().expect("browsing");
            self.line = typed;
        } else {
            self.line = self.history[target].chars().collect();
            if let Some((ix, _)) = &mut self.browsing {
                *ix = target;
            }
        }
        self.cursor = self.line.len();
        Some(Edit::Changed)
    }
}

enum Escape {
    Incomplete,
    /// The key (final character of a cursor key, `~` for Delete) and the length after ESC.
    Key(char, usize),
    Other(usize),
}

/// The escape sequence at the start of `rest` (after ESC).
fn escape(rest: &str) -> Escape {
    let chars: Vec<char> = rest.chars().collect();
    match chars.first() {
        None => Escape::Incomplete,
        Some('[') => {
            let end = chars[1..].iter().position(|c| ('\x40'..='\x7e').contains(c));
            let Some(end) = end else { return Escape::Incomplete };
            let params: String = chars[1..1 + end].iter().collect();
            let last = chars[1 + end];
            let len = end + 2;
            match (last, params.as_str()) {
                ('A' | 'B' | 'C' | 'D' | 'H' | 'F', _) => Escape::Key(last, len),
                ('~', "3") => Escape::Key('~', len),
                ('~', "1" | "7") => Escape::Key('H', len),
                ('~', "4" | "8") => Escape::Key('F', len),
                _ => Escape::Other(len),
            }
        }
        Some('O') => match chars.get(1) {
            None => Escape::Incomplete,
            Some(c @ ('A' | 'B' | 'C' | 'D' | 'H' | 'F')) => Escape::Key(*c, 2),
            Some(_) => Escape::Other(2),
        },
        Some(_) => Escape::Other(1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn styles() {
        assert_eq!(Style::new().fg(Color::Red).bold().paint("x"), "\x1b[1;31mx\x1b[0m");
        assert_eq!(Style::new().fg(Color::BrightBlue).bg(Color::Rgb(1, 2, 3)).start(), "\x1b[94;48;2;1;2;3m");
        assert_eq!(Style::new().bg(Color::Indexed(200)).start(), "\x1b[48;5;200m");
        assert_eq!(Style::new().paint("plain"), "plain");
    }

    #[test]
    fn widths_and_wrapping() {
        assert_eq!(width("\x1b[31m中文\x1b[0m ok"), 7);
        assert_eq!(width("\x1b]0;title\x07é"), 1);
        assert_eq!(wrap("hello brave new world", 11), ["hello brave", "new world"]);
        assert_eq!(wrap("abcdefghij", 4), ["abcd", "efgh", "ij"]);
        // A wide character is not split across lines.
        assert_eq!(wrap("ab中文字", 5), ["ab中", "文字"]);
        assert_eq!(wrap("one\ntwo", 10), ["one", "two"]);
        assert_eq!(wrap("", 10), [""]);
    }

    #[test]
    fn editing_a_line() {
        let mut e = LineEditor::new("> ");
        assert_eq!(e.feed(b"helo"), [Edit::Changed]);
        // ←, insert, End.
        assert_eq!(e.feed(b"\x1b[Dl\x1b[F"), [Edit::Changed]);
        assert_eq!(e.line(), "hello");
        assert_eq!(e.feed(b"\x7f\x7f"), [Edit::Changed]);
        assert_eq!(e.feed(b"p!\r"), [Edit::Changed, Edit::Submit("help!".into())]);
        assert_eq!(e.submitted("help!"), "\r> help!\x1b[K\r\n");
        assert_eq!(e.feed("ls 中".as_bytes()), [Edit::Changed]);
        assert_eq!(e.feed(b"\x01"), [Edit::Changed]);
        assert_eq!(e.render(), "\r> ls 中\x1b[K\x1b[5D");
        // Ctrl+K kills to the end; ↑ recalls, ↓ returns to what was typed.
        assert_eq!(e.feed(b"\x0bx"), [Edit::Changed]);
        assert_eq!(e.feed(b"\x1b[A"), [Edit::Changed]);
        assert_eq!(e.line(), "help!");
        assert_eq!(e.feed(b"\x1b[B"), [Edit::Changed]);
        assert_eq!(e.line(), "x");
        // An escape sequence split in two.
        assert!(e.feed(b"\x1b[").is_empty());
        assert_eq!(e.feed(b"D"), [Edit::Changed]);
        assert_eq!(e.cursor(), 0);
        assert_eq!(e.feed(b"\x1b[3~"), [Edit::Changed]);
        assert_eq!(e.line(), "");
        assert_eq!(e.feed(b"a b\x17\x03\x04"), [Edit::Changed, Edit::Interrupt]);
        assert_eq!(e.line(), "a ");
        e.set_line("");
        assert_eq!(e.feed(b"\x04"), [Edit::Eof]);
    }
}
