use super::LoweringContext;
use crate::authoring::Lower;
use crate::ui::{Container, SemanticsRegion, Text, TextContent};
use crate::{Env, RuntimeState};
use fission_ir::{CoreIR, Op, Role, WidgetId};
use std::fmt;

/// A widget tree which cannot safely be published to a renderer.
///
/// The first identity conflict is retained. The incomplete tree is discarded;
/// changing IDs or overwriting nodes would leave state and action targets
/// ambiguous.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoweringError {
    pub node_id: WidgetId,
    pub existing_kind: &'static str,
    pub incoming_kind: &'static str,
    pub scope: Option<WidgetId>,
    /// Offending widget followed by enclosing widgets, nearest first.
    /// Contains identities and control labels, never text-input values.
    pub widget_path: Vec<String>,
}

impl LoweringError {
    pub(super) fn duplicate(
        node_id: WidgetId,
        existing: &Op,
        incoming: &Op,
        scope: Option<WidgetId>,
    ) -> Self {
        Self {
            node_id,
            existing_kind: node_kind(existing),
            incoming_kind: node_kind(incoming),
            scope,
            widget_path: Vec::new(),
        }
    }
}

impl fmt::Display for LoweringError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "duplicate WidgetId {} (existing {}, incoming {}",
            self.node_id, self.existing_kind, self.incoming_kind,
        )?;
        if let Some(scope) = self.scope {
            write!(formatter, ", identity scope {scope}")?;
        }
        formatter.write_str(
            "); widget tree rejected without overwriting nodes or changing their identities",
        )?;
        for widget in &self.widget_path {
            write!(formatter, "\n  while lowering {widget}")?;
        }
        Ok(())
    }
}

impl std::error::Error for LoweringError {}

fn node_kind(op: &Op) -> &'static str {
    match op {
        Op::Layout(_) => "layout",
        Op::Paint(_) => "paint",
        Op::Semantics(_) => "semantics",
        Op::Structural(_) => "structural",
    }
}

pub(super) fn diagnostic_ir(env: &Env, runtime: &RuntimeState, root: WidgetId) -> CoreIR {
    let tokens = &env.theme.tokens;
    let message = Text::new(TextContent::KeyWithFallback {
        key: "fission.error.widget_identity.message".into(),
        fallback: "This screen could not be displayed because it contains conflicting widget \
                   identities. See the application log for details."
            .into(),
    })
    .color(tokens.colors.text_primary);
    let title = TextContent::KeyWithFallback {
        key: "fission.error.widget_identity.title".into(),
        fallback: "Screen could not be displayed".into(),
    }
    .resolve(env);
    let mut diagnostic = SemanticsRegion::new(
        Container::new(message)
            .padding_all(tokens.spacing.m)
            .bg(tokens.colors.background),
    )
    .role(Role::Alert)
    .identifier("fission.lowering-error")
    .label(title);
    diagnostic.id = Some(root);
    let mut context = LoweringContext::new(env, runtime, None, None);
    let root = diagnostic.lower(&mut context);
    context.set_root(root);
    context.ir
}
