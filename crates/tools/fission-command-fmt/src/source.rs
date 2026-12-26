//! Find actual component invocations in Rust syntax, never macro-looking
//! strings, documentation, macro_rules! templates, or quoted token streams.
use crate::{component, fragments::Fragments, layout::Style};
use anyhow::{ensure, Context, Result};
use fission_compose_syntax::Component;
use syn::visit::{self, Visit};
use syn::{Attribute, Item, Macro};

#[derive(Default)]
struct Components<'a>(Vec<&'a Macro>);

fn skip(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| {
        let path = attr.path();
        if path.is_ident("rustfmt_skip") {
            return true;
        }
        let mut names = path.segments.iter().map(|s| &s.ident);
        if names.next().is_none_or(|id| id != "rustfmt")
            || names.next().is_none_or(|id| id != "skip")
        {
            return false;
        }
        match names.next() {
            None => true,
            Some(id) if id == "macros" => attr
                .parse_args_with(
                    syn::punctuated::Punctuated::<syn::Path, syn::Token![,]>::parse_terminated,
                )
                .is_ok_and(|paths| {
                    paths.iter().any(|p| {
                        p.segments
                            .last()
                            .is_some_and(|s| s.ident == "fission_component")
                    })
                }),
            _ => false,
        }
    })
}

impl<'ast> Visit<'ast> for Components<'ast> {
    fn visit_item(&mut self, item: &'ast Item) {
        let attrs = match item {
            Item::Macro(item) => &item.attrs,
            Item::Mod(item) => &item.attrs,
            Item::Fn(item) => &item.attrs,
            Item::Const(item) => &item.attrs,
            Item::Static(item) => &item.attrs,
            Item::Impl(item) => &item.attrs,
            Item::Trait(item) => &item.attrs,
            _ => return visit::visit_item(self, item),
        };
        if !skip(attrs) {
            visit::visit_item(self, item);
        }
    }

    fn visit_impl_item_fn(&mut self, method: &'ast syn::ImplItemFn) {
        if !skip(&method.attrs) {
            visit::visit_impl_item_fn(self, method);
        }
    }

    fn visit_stmt_macro(&mut self, stmt: &'ast syn::StmtMacro) {
        if !skip(&stmt.attrs) {
            self.visit_macro(&stmt.mac);
        }
    }

    fn visit_expr_macro(&mut self, expr: &'ast syn::ExprMacro) {
        if !skip(&expr.attrs) {
            self.visit_macro(&expr.mac);
        }
    }

    fn visit_macro(&mut self, mac: &'ast Macro) {
        if mac
            .path
            .segments
            .last()
            .is_some_and(|s| s.ident == "fission_component")
        {
            self.0.push(mac);
        }
    }
}

pub(crate) fn format(
    input: &str,
    style: &Style,
    rustfmt: impl FnOnce(&str) -> Result<String>,
) -> Result<String> {
    if style.skip || !input.contains("fission_component") {
        return Ok(input.to_owned());
    }
    let file = syn::parse_file(input).context("parsing Rust source")?;
    if skip(&file.attrs) {
        return Ok(input.to_owned());
    }
    let mut components = Components::default();
    components.visit_file(&file);
    if components.0.is_empty() {
        return Ok(input.to_owned());
    }

    // syn strips these before lexing. proc_macro2 byte offsets start at the
    // remaining input, not at the BOM or the shebang.
    let offset = usize::from(input.starts_with('\u{feff}')) * '\u{feff}'.len_utf8()
        + file.shebang.as_ref().map_or(0, String::len);
    let src = &input[offset..];
    let mut fragments = Fragments::default();
    for mac in &components.0 {
        let component = mac.parse_body::<Component>().map_err(|error| {
            let at = error.span().start();
            anyhow::anyhow!(
                "fission_component! at {}:{}: {error}",
                at.line,
                at.column + 1
            )
        })?;
        fragments.collect(&component);
    }
    fragments.format(src, style, rustfmt)?;
    let mut result = String::with_capacity(input.len());
    result.push_str(&input[..offset]);
    let mut cursor = 0;
    for mac in components.0 {
        let delimiter = mac.delimiter.span();
        let start = delimiter.open().byte_range().end;
        let end = delimiter.close().byte_range().start;
        ensure!(
            start >= cursor && end >= start && end <= src.len(),
            "invalid component range"
        );
        let line = src[..start].rsplit('\n').next().unwrap_or("");
        let base = &line[..line.len() - line.trim_start_matches([' ', '\t']).len()];
        let body = component::print(src, start..end, mac.tokens.clone(), &fragments, style, base)?;
        syn::parse_str::<Component>(&body).context("formatted component no longer parses")?;
        result.push_str(&src[cursor..start]);
        if src.contains("\r\n") {
            result.push_str(&body.replace("\r\n", "\n").replace('\n', "\r\n"));
        } else {
            result.push_str(&body);
        }
        cursor = end;
    }
    result.push_str(&src[cursor..]);
    Ok(result)
}
