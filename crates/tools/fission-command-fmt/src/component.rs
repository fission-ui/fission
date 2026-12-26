//! A lossless view of Compose punctuation around the shared parser's Rust
//! fragments. The semantic AST intentionally normalises legacy spellings and
//! ignored bindings; the printer must keep the original spelling, not expand it.
use crate::fragments::Fragments;
use crate::layout::{Doc, Style};
use anyhow::{ensure, Context, Result};
use proc_macro2::{Delimiter, TokenStream, TokenTree};
use std::ops::Range;

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
enum Kind {
    Token,
    Rust,
    Block,
    Comment { trailing: bool, column: usize },
    Attribute,
    Group(Delimiter),
}

struct Part<'a> {
    text: &'a str,
    kind: Kind,
    children: Vec<Part<'a>>,
}

impl<'a> Part<'a> {
    fn leaf(text: &'a str, kind: Kind) -> Self {
        Self {
            text,
            kind,
            children: Vec::new(),
        }
    }

    fn is(&self, token: &str) -> bool {
        self.kind == Kind::Token && self.text == token
    }

    fn comment(&self) -> bool {
        matches!(self.kind, Kind::Comment { .. } | Kind::Attribute)
    }
}

struct Source<'a> {
    text: &'a str,
    fragments: &'a Fragments,
}

impl<'a> Source<'a> {
    fn comment(&self, text: &'a str, start: usize, trailing: bool) -> Part<'a> {
        let column = self.text[..start].rsplit('\n').next().unwrap_or("").len();
        Part::leaf(text, Kind::Comment { trailing, column })
    }

    fn gap(&self, parts: &mut Vec<Part<'a>>, range: Range<usize>) -> Result<()> {
        let start = range.start;
        let gap = self.text.get(range).context("invalid gap in component")?;
        let text = gap.trim();
        if !text.is_empty() {
            ensure!(
                text.starts_with("//") || text.starts_with("/*"),
                "unrecognised component source between tokens"
            );
            let leading = gap.len() - gap.trim_start().len();
            let trailing = !parts.is_empty() && !gap[..leading].contains('\n');
            parts.push(self.comment(text, start + leading, trailing));
        }
        Ok(())
    }

    fn parts(&self, range: Range<usize>, stream: TokenStream) -> Result<Vec<Part<'a>>> {
        let mut parts = Vec::new();
        let mut cursor = range.start;
        let mut tokens = stream.into_iter().peekable();
        while let Some(token) = tokens.next() {
            let span = token.span().byte_range();
            if span.end <= cursor {
                // A captured expression may consume several tokens. Doc comments
                // also lex as two tokens (# and [doc=...]) sharing one span.
                continue;
            }
            ensure!(
                span.start >= cursor && span.end <= range.end,
                "invalid Compose token boundary"
            );
            self.gap(&mut parts, cursor..span.start)?;
            if let Some((end, text, block)) = self.fragments.at(span.start) {
                ensure!(
                    end <= range.end && end >= span.end,
                    "invalid embedded Rust boundary"
                );
                cursor = end;
                parts.push(Part::leaf(
                    text,
                    if block { Kind::Block } else { Kind::Rust },
                ));
                continue;
            }
            cursor = span.end;
            let source = self
                .text
                .get(span.clone())
                .context("invalid component source span")?;
            if source.starts_with("//") || source.starts_with("/*") {
                parts.push(self.comment(source.trim_end(), span.start, false));
                continue;
            }
            if source == "#" {
                if let Some(TokenTree::Group(group)) = tokens.peek() {
                    if group.delimiter() == Delimiter::Bracket {
                        cursor = group.span().byte_range().end;
                        let mut attribute =
                            Part::leaf(&self.text[span.start..cursor], Kind::Attribute);
                        if attribute.text.starts_with("#[local_state(") {
                            let inside = group.span_open().byte_range().end
                                ..group.span_close().byte_range().start;
                            attribute.children = self.parts(inside, group.stream())?;
                        }
                        parts.push(attribute);
                        tokens.next();
                        continue;
                    }
                }
            }
            if let TokenTree::Group(group) = token {
                let inside =
                    group.span_open().byte_range().end..group.span_close().byte_range().start;
                parts.push(Part {
                    text: source,
                    kind: Kind::Group(group.delimiter()),
                    children: self.parts(inside, group.stream())?,
                });
            } else {
                if let Some(TokenTree::Punct(next)) = tokens.peek() {
                    if matches!((source, next.as_char()), (":", ':') | ("=", '>'))
                        && next.span().byte_range().start == cursor
                    {
                        cursor += 1;
                        tokens.next();
                    }
                }
                parts.push(Part::leaf(&self.text[span.start..cursor], Kind::Token));
            }
        }
        self.gap(&mut parts, cursor..range.end)?;
        Ok(parts)
    }
}

pub(crate) fn print(
    source: &str,
    range: Range<usize>,
    stream: TokenStream,
    fragments: &Fragments,
    style: &Style,
    base: &str,
) -> Result<String> {
    let parts = Source {
        text: source,
        fragments,
    }
    .parts(range, stream)?;
    let target_end = parts
        .iter()
        .position(|p| p.is(">"))
        .context("missing component target")?;
    let view = parts
        .iter()
        .enumerate()
        .skip(target_end + 1)
        .find(|(_, p)| p.is("|") || p.is("view"))
        .map(|(i, _)| i)
        .context("missing view header")?;
    let arrow = parts
        .iter()
        .position(|p| p.is("=>"))
        .context("missing component body")?;
    ensure!(arrow >= view, "invalid view header");
    let mut docs = vec![sequence(&parts[..view], ContextKind::Header), Doc::Hard];
    if parts[..view]
        .iter()
        .any(|p| p.kind == Kind::Group(Delimiter::Brace) && !p.children.is_empty())
    {
        docs.push(Doc::Hard);
    }
    docs.push(sequence(&parts[view..=arrow], ContextKind::View));
    docs.push(if parts.get(arrow + 1).is_some_and(Part::comment) {
        Doc::Hard
    } else {
        Doc::text(" ")
    });
    docs.push(sequence(&parts[arrow + 1..], ContextKind::Value));
    let body = Doc::Seq(docs).nest().render(style, base);
    Ok(format!("\n{body}\n{base}"))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ContextKind {
    Header,
    View,
    Fields,
    Value,
}

fn sequence(parts: &[Part<'_>], context: ContextKind) -> Doc {
    let mut docs = Vec::new();
    let mut start = 0;
    for i in 1..parts.len() {
        let prev = &parts[i - 1];
        let next = &parts[i];
        let separator = if prev.comment()
            && prev.text.starts_with("/*")
            && prev.text.ends_with("*/")
            && next.is(",")
        {
            Doc::text("")
        } else if prev.comment() {
            Doc::Hard
        } else if let Kind::Comment { trailing, .. } = next.kind {
            if trailing {
                Doc::text(" ")
            } else {
                Doc::Hard
            }
        } else if next.kind == Kind::Attribute {
            Doc::Hard
        } else if prev.is(",") {
            if context == ContextKind::View {
                Doc::text(" ")
            } else {
                Doc::Line(" ")
            }
        } else if (prev.kind == Kind::Group(Delimiter::Brace)
            || prev.kind == Kind::Block
            || prev.kind == Kind::Rust && prev.text.starts_with('{'))
            && !next.is("else")
            && !next.is(",")
            && !next.is(";")
            && !next.is("=>")
        {
            Doc::Hard
        } else {
            continue;
        };
        docs.push(expression(&parts[start..i], context));
        docs.push(separator);
        if context == ContextKind::Fields && next.is("state") && !prev.comment() {
            docs.push(Doc::Hard);
        }
        start = i;
    }
    docs.push(expression(&parts[start..], context));
    Doc::Seq(docs)
}

fn expression(parts: &[Part<'_>], context: ContextKind) -> Doc {
    let Some(dot) = parts.iter().position(|p| p.is(".")) else {
        return inline(parts, context);
    };
    let mut chain = Vec::new();
    for (i, part) in parts.iter().enumerate().skip(dot) {
        if part.is(".") {
            chain.push(Doc::Line(""));
        }
        chain.push(atom(part, i.checked_sub(1).map(|j| &parts[j]), context));
    }
    Doc::Seq(vec![inline(&parts[..dot], context), Doc::Seq(chain).nest()]).group()
}

fn space(left: &Part<'_>, right: &Part<'_>) -> bool {
    if [":", "::", ",", ";", "<", ">", "|"]
        .iter()
        .any(|token| right.is(token))
        || ["<", "::", "|"].iter().any(|token| left.is(token))
    {
        return false;
    }
    right.kind != Kind::Group(Delimiter::Parenthesis)
}

fn inline(parts: &[Part<'_>], context: ContextKind) -> Doc {
    let mut docs = Vec::new();
    let mut previous = None;
    for part in parts {
        if let Some(left) = previous {
            if space(left, part) || (left.is("|") && part.kind == Kind::Block) || part.is("=>") {
                docs.push(Doc::text(" "));
            }
        }
        docs.push(atom(part, previous, context));
        previous = Some(part);
    }
    Doc::Seq(docs)
}

fn atom(part: &Part<'_>, previous: Option<&Part<'_>>, context: ContextKind) -> Doc {
    let Kind::Group(delim) = part.kind else {
        if part.kind == Kind::Attribute && !part.children.is_empty() {
            return Doc::Seq(vec![
                Doc::text("#["),
                sequence(&part.children, context),
                Doc::text("]"),
            ]);
        }
        if let Kind::Comment { column, .. } = part.kind {
            return Doc::text(
                part.text
                    .lines()
                    .map(|line| {
                        let spaces = line.len() - line.trim_start_matches([' ', '\t']).len();
                        &line[spaces.min(column)..]
                    })
                    .collect::<Vec<_>>()
                    .join("\n"),
            );
        }
        if part.kind == Kind::Block && previous.is_some_and(|p| p.is("reduce")) {
            let body = part
                .text
                .strip_prefix('{')
                .and_then(|s| s.strip_suffix('}'))
                .unwrap_or(part.text)
                .trim();
            if !body.is_empty() && !body.contains('\n') && !body.contains("//") {
                return Doc::Seq(vec![
                    Doc::text("{"),
                    Doc::Seq(vec![Doc::Line(" "), Doc::text(body)]).nest(),
                    Doc::Line(" "),
                    Doc::text("}"),
                ])
                .group();
            }
        }
        return Doc::text(part.text);
    };
    let (open, close) = match delim {
        Delimiter::Brace => ("{", "}"),
        Delimiter::Bracket => ("[", "]"),
        Delimiter::Parenthesis => ("(", ")"),
        Delimiter::None => return Doc::text(part.text),
    };
    let entries = part.children.as_slice();
    if entries.is_empty() {
        return Doc::text(format!("{open}{close}"));
    }
    // Let rustfmt's own block indentation do the work for .hover(Style {
    // ... }) and .size(if ... { ... }) rather than wrapping it twice.
    if let [argument] = entries {
        if delim == Delimiter::Parenthesis
            && argument.kind == Kind::Rust
            && argument.text.contains('\n')
        {
            return Doc::text(format!("({})", argument.text));
        }
    }
    let fields =
        delim == Delimiter::Brace && matches!(context, ContextKind::Header | ContextKind::Fields);
    let sections = fields
        && entries
            .iter()
            .any(|e| e.kind == Kind::Group(Delimiter::Brace));
    let constructor = delim == Delimiter::Parenthesis
        && previous.is_some_and(|p| {
            p.text.chars().next().is_some_and(char::is_uppercase)
                && p.text != "Ok"
                && p.text != "Err"
        });
    let trailing = (fields && !sections || delim == Delimiter::Bracket || constructor)
        && entries.last().is_some_and(|e| !e.is(",") && !e.comment());
    let multiline = delim == Delimiter::Brace
        || delim == Delimiter::Bracket && entries.iter().any(|e| e.is(","))
        || entries.iter().any(Part::comment);
    let boundary = || if multiline { Doc::Hard } else { Doc::Line("") };
    let mut body = vec![
        boundary(),
        sequence(
            entries,
            if fields {
                ContextKind::Fields
            } else {
                ContextKind::Value
            },
        ),
    ];
    if trailing {
        body.push(Doc::Broken(","));
    }
    Doc::Seq(vec![
        Doc::text(open),
        Doc::Seq(body).nest(),
        boundary(),
        Doc::text(close),
    ])
    .group()
}
