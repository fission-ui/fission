//! A small group-and-indent printer for the non-Rust parts of Compose.
use anyhow::{ensure, Result};
use proc_macro2::{TokenStream, TokenTree};
use std::collections::BTreeSet;
use unicode_width::UnicodeWidthStr;

#[derive(Debug, Clone, Copy)]
pub(crate) struct Style {
    pub width: usize,
    pub tab_spaces: usize,
    pub hard_tabs: bool,
    pub auto_newlines: bool,
    pub skip: bool,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            width: 100,
            tab_spaces: 4,
            hard_tabs: false,
            auto_newlines: true,
            skip: false,
        }
    }
}

impl Style {
    pub fn parse(config: &str) -> Result<Self> {
        let mut style = Self::default();
        for line in config.lines() {
            let Some((key, value)) = line.split_once(" = ") else {
                continue;
            };
            match key {
                "max_width" => style.width = value.parse()?,
                "tab_spaces" => style.tab_spaces = value.parse()?,
                "hard_tabs" => style.hard_tabs = value.parse()?,
                "newline_style" => style.auto_newlines = value == "\"Auto\"",
                "disable_all_formatting" if value == "true" => style.skip = true,
                "skip_macro_invocations"
                    if value.contains("\"fission_component\"") || value.contains("\"*\"") =>
                {
                    style.skip = true
                }
                _ => {}
            }
        }
        ensure!(style.tab_spaces > 0, "tab_spaces must be nonzero");
        Ok(style)
    }

    pub fn indent(&self) -> String {
        if self.hard_tabs {
            "\t".into()
        } else {
            " ".repeat(self.tab_spaces)
        }
    }
}

pub(crate) enum Doc {
    Text(String),
    Seq(Vec<Doc>),
    Nest(Box<Doc>),
    Group(Box<Doc>),
    /// Space or empty string when the surrounding group fits, newline otherwise.
    Line(&'static str),
    Hard,
    /// Optional trailing punctuation on a broken group.
    Broken(&'static str),
}

impl Doc {
    pub fn text(text: impl Into<String>) -> Self {
        Self::Text(text.into())
    }

    pub fn nest(self) -> Self {
        Self::Nest(Box::new(self))
    }

    pub fn group(self) -> Self {
        Self::Group(Box::new(self))
    }

    fn remaining(&self, budget: usize) -> Option<usize> {
        match self {
            Self::Text(s) if s.contains('\n') => None,
            Self::Text(s) => budget.checked_sub(s.width()),
            Self::Line(flat) => budget.checked_sub(flat.len()),
            Self::Hard => None,
            Self::Broken(_) => Some(budget),
            Self::Seq(parts) => parts
                .iter()
                .try_fold(budget, |left, item| item.remaining(left)),
            Self::Nest(doc) | Self::Group(doc) => doc.remaining(budget),
        }
    }

    pub fn render(&self, style: &Style, base: &str) -> String {
        let mut printer = Printer {
            indent: style.indent(),
            style,
            base,
            out: String::new(),
            column: 0,
            start: true,
        };
        printer.write(self, 0, false);
        printer.out
    }
}

struct Printer<'a> {
    indent: String,
    style: &'a Style,
    base: &'a str,
    out: String,
    column: usize,
    start: bool,
}

impl Printer<'_> {
    fn newline(&mut self) {
        self.out.push('\n');
        self.start = true;
        self.column = 0;
    }

    fn indent_width(&self, depth: usize) -> usize {
        self.base
            .chars()
            .map(|c| if c == '\t' { self.style.tab_spaces } else { 1 })
            .sum::<usize>()
            + depth * self.style.tab_spaces
    }

    fn text(&mut self, text: &str, depth: usize) {
        let protected = literal_lines(text);
        for (index, line) in text.split('\n').enumerate() {
            if index != 0 {
                self.newline();
            }
            if self.start && !line.is_empty() && !protected.contains(&index) {
                self.out.push_str(self.base);
                for _ in 0..depth {
                    self.out.push_str(&self.indent);
                }
                self.column = self.indent_width(depth);
            }
            if !line.is_empty() {
                self.start = false;
                self.out.push_str(line);
                self.column += line.width();
            }
        }
    }

    fn write(&mut self, doc: &Doc, depth: usize, flat: bool) {
        match doc {
            Doc::Text(text) => self.text(text, depth),
            Doc::Seq(parts) => parts.iter().for_each(|part| self.write(part, depth, flat)),
            Doc::Nest(part) => self.write(part, depth + 1, flat),
            Doc::Group(part) => {
                let col = if self.start {
                    self.indent_width(depth)
                } else {
                    self.column
                };
                let fits = flat
                    || part
                        .remaining(self.style.width.saturating_sub(col))
                        .is_some();
                self.write(part, depth, fits);
            }
            Doc::Line(text) if flat => self.text(text, depth),
            Doc::Line(_) | Doc::Hard => self.newline(),
            Doc::Broken(text) if !flat => self.text(text, depth),
            Doc::Broken(_) => {}
        }
    }
}

/// Never add or remove indentation within a multi-line string. This includes
/// raw strings nested in an argument, a closure or a macro like format!().
pub(crate) fn literal_lines(text: &str) -> BTreeSet<usize> {
    fn visit(tokens: TokenStream, lines: &mut BTreeSet<usize>) {
        for token in tokens {
            match token {
                TokenTree::Group(group) => visit(group.stream(), lines),
                TokenTree::Literal(lit) => {
                    let span = lit.span();
                    lines.extend(span.start().line..span.end().line);
                }
                _ => {}
            }
        }
    }
    let mut lines = BTreeSet::new();
    if text.contains('\n') && text.contains('"') {
        if let Ok(tokens) = text.parse::<TokenStream>() {
            visit(tokens, &mut lines);
        }
    }
    lines
}
