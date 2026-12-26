//! Keep Rust inside Compose in Rust's own grammar. Ranges refer to the
//! original file, not TokenStream::to_string() (which would discard comments).
use anyhow::{ensure, Context, Result};
use fission_compose_syntax::{Component, Value};
use std::collections::BTreeMap;
use std::fmt::Write;
use std::ops::Range;
use syn::spanned::Spanned;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Block,
    Expression,
    Condition,
    Type,
    Pattern,
}

struct Fragment {
    range: Range<usize>,
    kind: Kind,
    formatted: String,
}

#[derive(Default)]
pub(crate) struct Fragments(BTreeMap<usize, Fragment>);

impl Fragments {
    pub fn collect(&mut self, component: &Component) {
        self.insert(&component.target, Kind::Type);
        if let Some((_, key)) = &component.scope {
            self.expr(key);
        }
        for field in &component.fields {
            self.insert(&field.ty, Kind::Type);
            if let Some(default) = &field.local {
                self.expr(default);
            }
        }
        if let Some(block) = &component.setup {
            self.insert(block, Kind::Block);
        }
        self.value(&component.body);
    }

    fn insert(&mut self, value: &impl Spanned, kind: Kind) {
        let range = value.span().byte_range();
        self.0.insert(
            range.start,
            Fragment {
                range,
                kind,
                formatted: String::new(),
            },
        );
    }

    fn expr(&mut self, expr: &syn::Expr) {
        self.insert(expr, Kind::Expression);
    }

    fn value(&mut self, value: &Value) {
        match value {
            Value::Rust(expr) | Value::Read(expr) | Value::Source(expr) | Value::To(expr) => {
                self.expr(expr)
            }
            Value::ExplicitRust(expr) => self.insert(expr, Kind::Block),
            Value::Reduce(block) => self.insert(block, Kind::Block),
            Value::Call(call) => {
                for arg in &call.args {
                    self.value(&arg.value);
                }
                for modifier in &call.modifiers {
                    for arg in &modifier.args {
                        self.expr(arg);
                    }
                }
            }
            Value::Array(values) => values.iter().for_each(|v| self.value(v)),
            Value::Optional(value) => self.value(value),
            Value::If { cond, yes, no } => {
                self.insert(cond, Kind::Condition);
                self.value(yes);
                if let Some(no) = no {
                    self.value(no);
                }
            }
            Value::For { pat, iter, body } => {
                self.insert(pat, Kind::Pattern);
                self.expr(iter);
                self.value(body);
            }
            Value::Match { expr, arms } => {
                self.expr(expr);
                for (pattern, guard, body) in arms {
                    self.insert(pattern, Kind::Pattern);
                    if let Some(guard) = guard {
                        self.insert(guard, Kind::Condition);
                    }
                    self.value(body);
                }
            }
            Value::Effect(effect) => {
                for arg in &effect.args {
                    self.expr(arg);
                }
                if let Some(block) = &effect.start {
                    self.insert(block, Kind::Block);
                }
                self.insert(&effect.ok_pattern, Kind::Pattern);
                self.insert(&effect.err_pattern, Kind::Pattern);
                self.insert(&effect.ok, Kind::Block);
                self.insert(&effect.err, Kind::Block);
            }
        }
    }

    /// A named item per fragment keeps context (blocks, types and patterns
    /// aren't expressions). Recover every result by parsing the output, never
    /// by matching marker strings that could also occur in user code.
    pub fn format(
        &mut self,
        src: &str,
        style: &crate::layout::Style,
        rustfmt: impl FnOnce(&str) -> Result<String>,
    ) -> Result<()> {
        if self.0.is_empty() {
            return Ok(());
        }
        let mut batch = String::new();
        let indent = style.indent();
        let arm_indent = indent.repeat(2);
        let mut end = 0;
        for (i, part) in self.0.values().enumerate() {
            ensure!(
                part.range.start >= end && !part.range.is_empty(),
                "overlapping Rust fragments"
            );
            end = part.range.end;
            let source = src
                .get(part.range.clone())
                .context("invalid Compose source range")?;
            // rustfmt keeps original whitespace when it cannot wrap a long
            // literal. Move continuation lines into the wrapper's coordinate
            // system first, otherwise that fallback accumulates a new level
            // of indentation on every run.
            let wrapper = match part.kind {
                Kind::Type | Kind::Block => "",
                Kind::Condition | Kind::Expression => &indent,
                Kind::Pattern => &arm_indent,
            };
            let source = reindent(source, line_indent(src, part.range.start), wrapper);
            match part.kind {
                Kind::Block => writeln!(batch, "fn f{i}() {source}"),
                Kind::Expression => writeln!(batch, "fn f{i}() {{ let _ = {source}; }}"),
                // A let-pattern or a let-chain is legal in an if condition
                // but cannot stand alone on the right of an assignment.
                Kind::Condition => writeln!(batch, "fn f{i}() {{ if {source} {{}} }}"),
                Kind::Type => writeln!(batch, "type T{i} = {source};"),
                Kind::Pattern => writeln!(batch, "fn f{i}() {{ match () {{ {source} => (), }} }}"),
            }?;
        }
        let output = rustfmt(&batch)?;
        let parsed = syn::parse_file(&output).context("parsing rustfmt's Compose output")?;
        ensure!(
            parsed.items.len() == self.0.len(),
            "rustfmt changed fragment count"
        );
        for (i, (part, item)) in self.0.values_mut().zip(&parsed.items).enumerate() {
            let span = extract(item, part.kind, i).context("unexpected rustfmt fragment shape")?;
            let range = span.byte_range();
            let text = output
                .get(range.clone())
                .context("invalid rustfmt source range")?;
            part.formatted = reindent(text, line_indent(&output, range.start), "");
        }
        Ok(())
    }

    pub fn at(&self, start: usize) -> Option<(usize, &str, bool)> {
        let part = self.0.get(&start)?;
        Some((part.range.end, &part.formatted, part.kind == Kind::Block))
    }
}

fn extract(item: &syn::Item, kind: Kind, index: usize) -> Option<proc_macro2::Span> {
    match (item, kind) {
        (syn::Item::Type(item), Kind::Type) if item.ident == format!("T{index}") => {
            Some(item.ty.span())
        }
        (syn::Item::Fn(item), _) if item.sig.ident == format!("f{index}") => {
            match (kind, item.block.stmts.as_slice()) {
                (Kind::Block, _) => Some(item.block.span()),
                (Kind::Expression, [syn::Stmt::Local(local)]) => {
                    Some(local.init.as_ref()?.expr.span())
                }
                (Kind::Condition, [syn::Stmt::Expr(syn::Expr::If(expr), _)]) => {
                    Some(expr.cond.span())
                }
                (Kind::Pattern, [syn::Stmt::Expr(syn::Expr::Match(m), _)]) => {
                    Some(m.arms.first()?.pat.span())
                }
                _ => None,
            }
        }
        _ => None,
    }
}

fn line_indent(source: &str, offset: usize) -> &str {
    let prefix = source[..offset].rsplit('\n').next().unwrap_or("");
    &prefix[..prefix.len() - prefix.trim_start_matches([' ', '\t']).len()]
}

fn reindent(text: &str, from: &str, to: &str) -> String {
    if !text.contains('\n') || from == to {
        return text.to_string();
    }
    let protected = crate::layout::literal_lines(text);
    text.split('\n')
        .enumerate()
        .map(|(i, line)| {
            if i == 0 || protected.contains(&i) || line.is_empty() {
                line.to_string()
            } else {
                format!("{to}{}", line.strip_prefix(from).unwrap_or(line))
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}
