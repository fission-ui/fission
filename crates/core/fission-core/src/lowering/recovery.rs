use super::LoweringContext;
use crate::Widget;
use fission_ir::{Op, WidgetId};
use std::{collections::HashMap, fmt, io::Write};

mod marker;

/// A widget whose output would conflict with an existing identity.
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
        formatter
            .write_str("); conflicting widget rejected; the original owner keeps its identity")?;
        for widget in &self.widget_path {
            write!(formatter, "\n  while lowering {widget}")?;
        }
        Ok(())
    }
}

impl std::error::Error for LoweringError {}

/// Authoring layers can detect a duplicate before they have a lowering
/// context. Carry the rejection to the same boundary as an IR collision
/// without running the duplicate's state, action or portal registrations.
pub fn rejected_identity(id: WidgetId, kind: &'static str, name: &'static str) -> Widget {
    #[derive(Debug)]
    struct Rejected {
        id: WidgetId,
        kind: &'static str,
        name: &'static str,
    }

    impl crate::authoring::LowerWidget for Rejected {
        fn widget_id(&self) -> Option<WidgetId> {
            Some(self.id)
        }

        fn lower_dyn(&self, cx: &mut LoweringContext<'_>) -> WidgetId {
            cx.recovery.pending = Some(LoweringError {
                node_id: self.id,
                existing_kind: self.kind,
                incoming_kind: self.name,
                scope: cx.current_identity_scope(),
                widget_path: Vec::new(),
            });
            self.id
        }
    }
    crate::authoring::custom_widget(format!("{kind}: {name}"), Rejected { id, kind, name })
}

fn node_kind(op: &Op) -> &'static str {
    match op {
        Op::Layout(_) => "layout",
        Op::Paint(_) => "paint",
        Op::Semantics(_) => "semantics",
        Op::Structural(_) => "structural",
    }
}

/// Only journal identities, never clone a subtree (or re-run its lowerers).
/// Each Widget has a checkpoint into this journal and the list of markers.
#[derive(Default)]
pub(super) struct Recovery {
    pub(super) inserted: Vec<WidgetId>,
    owners: Vec<Option<WidgetId>>,
    pub(super) pending: Option<LoweringError>,
    markers: Vec<Marker>,
    diagnostic_slots: HashMap<WidgetId, u32>,
    text_only: bool,
    diagnostic_attached: bool,
}

struct Marker {
    id: WidgetId,
    error: LoweringError,
    captions: Vec<String>,
}

impl Recovery {
    pub(super) fn first_error(self) -> Option<LoweringError> {
        self.markers.into_iter().next().map(|marker| marker.error)
    }
}

impl LoweringContext<'_> {
    /// Use a text marker instead of a vector icon and graphical flyout on
    /// hosts which cannot draw those primitives.
    pub fn use_text_diagnostics(&mut self) {
        self.recovery.text_only = true;
    }

    pub(crate) fn widget_failed(&self) -> bool {
        self.recovery.pending.is_some()
    }

    pub(super) fn existing_node_kind(&self, id: WidgetId) -> Option<&'static str> {
        if let Some(node) = self.ir.nodes.get(&id) {
            return Some(node_kind(&node.op));
        }
        // Parents usually emit their own root *after* their children. A
        // descendant may not claim that ID while the parent is still open.
        let (_, ancestors) = self.recovery.owners.split_last()?;
        ancestors.contains(&Some(id)).then_some("ancestor")
    }

    #[cold]
    pub(super) fn identity_conflict(
        &mut self,
        node_id: WidgetId,
        existing_kind: &'static str,
        incoming: &Op,
    ) -> WidgetId {
        let error = LoweringError {
            node_id,
            existing_kind,
            incoming_kind: node_kind(incoming),
            scope: self.current_identity_scope(),
            widget_path: Vec::new(),
        };
        if self.recovery.owners.is_empty() {
            // A host can also use IrBuilder directly outside a Widget.
            return self.insert_marker(error);
        }
        self.recovery.pending = Some(error);
        node_id
    }

    pub(crate) fn lower_at_boundary(&mut self, widget: &Widget) -> WidgetId {
        if let Some(error) = &self.recovery.pending {
            // The enclosing lowerer is already being discarded.
            return error.node_id;
        }
        let start = self.recovery.inserted.len();
        let first_marker = self.recovery.markers.len();
        self.recovery.owners.push(widget.declared_id());
        let mut root = widget.lower_inner(self);
        self.recovery.owners.pop();
        if let Some(error) = self.recovery.pending.take() {
            self.rollback(start);
            self.recovery.markers.truncate(first_marker);
            root = self.insert_marker(error);
        }
        for marker in &mut self.recovery.markers[first_marker..] {
            if marker.error.widget_path.len() < 16 {
                let (description, caption) = widget.lowering_error_context(self.env);
                if marker.captions.is_empty()
                    || (marker.captions.len() < 2 && caption != widget.kind_name())
                {
                    marker.captions.push(caption);
                }
                marker.error.widget_path.push(description);
            }
        }
        root
    }

    #[cold]
    fn rollback(&mut self, start: usize) {
        for id in self.recovery.inserted.drain(start..) {
            self.ir.nodes.remove(&id);
            self.ir.custom_render_objects.remove(&id);
            self.ir.rich_text_caret_sets.remove(&id);
            self.ir.coalesced_text_inputs.remove(&id);
            self.ir.scroll_build_dependencies.remove(&id);
        }
    }

    pub(super) fn finish_diagnostics(&mut self) {
        for marker in &self.recovery.markers {
            if !self
                .layout
                .is_some_and(|previous| previous.nodes.contains_key(&marker.id))
            {
                let _ = writeln!(std::io::stderr().lock(), "fission-core: {}", marker.error);
            }
        }
        self.show_hovered_diagnostic();
    }
}
