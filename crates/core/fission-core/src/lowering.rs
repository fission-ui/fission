use crate::env::{Env, RuntimeState};
use fission_ir::{
    op::decode_inline_widget_marker, CompositeStyle, CoreIR, GridPlacement, LayoutOp, Op, PaintOp,
    WidgetId,
};
use fission_layout::{LayoutInputNode, LayoutSnapshot, TextMeasurer};
use std::collections::HashSet;
use std::sync::Arc;

mod recovery;
pub use recovery::LoweringError;

pub struct LoweringContext<'a> {
    pub(crate) env: &'a Env,
    pub(crate) runtime_state: &'a RuntimeState,
    pub(crate) ir: CoreIR,
    pub(crate) measurer: Option<&'a Arc<dyn TextMeasurer>>,
    pub(crate) layout: Option<&'a LayoutSnapshot>,
    id_stack: Vec<(WidgetId, u32)>,
    form_field_stack: Vec<FormFieldContext>,
    text_input_scroll_dependencies: HashSet<WidgetId>,
    global_seq: u32,
    error: Option<LoweringError>,
}

/// Form-field state made available while the retained control subtree lowers.
///
/// Relationship identifiers are still attached to the resolved semantic node
/// after lowering. This smaller context exists so the control can choose its
/// required and invalid visual recipe during that same lowering pass.
#[derive(Clone, Debug, Default)]
pub(crate) struct FormFieldContext {
    pub required: bool,
    pub invalid_message: Option<String>,
}

impl<'a> LoweringContext<'a> {
    pub fn new(
        env: &'a Env,
        runtime_state: &'a RuntimeState,
        measurer: Option<&'a Arc<dyn TextMeasurer>>,
        layout: Option<&'a LayoutSnapshot>,
    ) -> Self {
        let mut ir = CoreIR::new();
        ir.layout_direction = env.layout_direction;
        Self {
            env,
            runtime_state,
            ir,
            measurer,
            layout,
            id_stack: Vec::new(),
            form_field_stack: Vec::new(),
            text_input_scroll_dependencies: HashSet::new(),
            global_seq: 0,
            error: None,
        }
    }

    /// The environment the tree is lowered against: theme, locale, viewport
    /// and layout direction.
    pub fn env(&self) -> &'a Env {
        self.env
    }

    /// Runtime state such as scroll offsets and viewport transforms.
    pub fn runtime_state(&self) -> &'a RuntimeState {
        self.runtime_state
    }

    /// Marks a scroll node whose authored children depend on its live offset.
    ///
    /// Widgets built through [`crate::build::BuildCtxHandle`] normally declare
    /// this dependency during composition. Custom lowering implementations can
    /// call this directly when they create offset-dependent children.
    pub fn mark_scroll_build_dependency(&mut self, node_id: WidgetId) {
        self.ir.scroll_build_dependencies.insert(node_id);
    }

    /// Marks a public TextInput ID whose internal scroll position affects the
    /// authored tree. The TextInput lowering pass resolves this to its private
    /// scroll node and registers the ordinary scroll build dependency.
    pub fn mark_text_input_scroll_dependency(&mut self, input_id: WidgetId) {
        self.text_input_scroll_dependencies.insert(input_id);
    }

    pub(crate) fn take_text_input_scroll_dependency(&mut self, input_id: WidgetId) -> bool {
        self.text_input_scroll_dependencies.remove(&input_id)
    }

    /// Marks a text input as safe for shells to update directly from retained
    /// editing state while coalescing full authored-tree rebuilds during
    /// continuous typing.
    pub(crate) fn mark_coalesced_text_input(&mut self, node_id: WidgetId) {
        self.ir.coalesced_text_inputs.insert(node_id);
    }

    /// The text measurer, when the host supplies one, for widgets that size
    /// themselves around text.
    pub fn measurer(&self) -> Option<&'a Arc<dyn TextMeasurer>> {
        self.measurer
    }

    /// The layout from the previous frame, when the host supplies one.
    pub fn layout(&self) -> Option<&'a LayoutSnapshot> {
        self.layout
    }

    /// The IR lowered so far, for reading back what children emitted.
    ///
    /// Nodes are added through [`IrBuilder`], never by editing this directly,
    /// so every node gets the structural hash diffing relies on.
    /// This is unfinished output: use [`Self::try_into_ir`] or [`Self::into_ir`]
    /// before rendering it so a recorded identity conflict cannot escape.
    pub fn ir(&self) -> &CoreIR {
        &self.ir
    }

    /// Attaches a render object to `node` for the controller or renderer that
    /// reads it.
    pub fn set_render_object(&mut self, node: WidgetId, object: fission_ir::AnyRenderObject) {
        self.ir.custom_render_objects.insert(node, object);
    }

    /// Marks `root` as the root of the lowered tree.
    pub fn set_root(&mut self, root: WidgetId) {
        self.ir.set_root(root);
    }

    /// Finishes lowering, replacing an invalid tree with a non-interactive
    /// diagnostic screen. Conflicting nodes are never overwritten or renamed.
    ///
    /// Hosts which must reject invalid output (for example a static-site build)
    /// should use [`Self::try_into_ir`] instead.
    pub fn into_ir(self) -> CoreIR {
        match self.error {
            Some(error) => {
                use std::io::Write;
                let _ = writeln!(std::io::stderr().lock(), "fission-core: {error}");
                recovery::diagnostic_ir(
                    self.env,
                    self.runtime_state,
                    self.ir.root.unwrap_or_else(WidgetId::app_root),
                )
            }
            None => self.ir,
        }
    }

    /// Finishes lowering without publishing a tree with conflicting identities.
    pub fn try_into_ir(self) -> Result<CoreIR, LoweringError> {
        match self.error {
            Some(error) => Err(error),
            None => Ok(self.ir),
        }
    }

    pub(crate) fn has_identity_error(&self) -> bool {
        self.error.is_some()
    }

    pub(crate) fn record_error_widget_context(&mut self, description: String) {
        if let Some(error) = &mut self.error {
            if error.widget_path.len() < 16 {
                error.widget_path.push(description);
            }
        }
    }

    /// Runs `lower` inside an identity scope rooted at `node_id`, then restores
    /// the surrounding scope.
    ///
    /// Ids allocated inside derive from `node_id`, so they stay stable however
    /// the surrounding tree changes, and siblings lowered after this call keep
    /// the ids they would have had without it. Identity scopes only decide
    /// automatically derived descendant ids; they do not affect layout,
    /// rendering, permissions or event isolation. `lower` may return a
    /// `Result`, and an error returned with `?` still leaves the scope.
    pub fn with_scope<R>(&mut self, node_id: WidgetId, lower: impl FnOnce(&mut Self) -> R) -> R {
        self.push_scope(node_id);
        let result = lower(self);
        self.pop_scope();
        result
    }

    /// Runs `lower` against `env` instead of the surrounding environment, then
    /// restores it.
    ///
    /// Everything else carries through unchanged: the IR lowered so far, identity
    /// scopes, form-field context, runtime state, the measurer and the previous
    /// layout. A subtree built with its own theme, density or locale (a preview
    /// shown in another design system, say) lowers here so the recipe values read
    /// during lowering match the ones it was built with. Layout direction remains
    /// an IR-wide property and must match the surrounding environment. Widgets use
    /// [`EnvScope`](crate::ui::EnvScope).
    pub fn with_env<R>(
        &mut self,
        env: &Env,
        lower: impl FnOnce(&mut LoweringContext<'_>) -> R,
    ) -> R {
        assert_eq!(
            env.layout_direction, self.env.layout_direction,
            "a scoped environment cannot change the IR-wide layout direction"
        );
        let mut scoped = LoweringContext {
            env,
            runtime_state: self.runtime_state,
            ir: std::mem::replace(&mut self.ir, CoreIR::new()),
            measurer: self.measurer,
            layout: self.layout,
            id_stack: std::mem::take(&mut self.id_stack),
            form_field_stack: std::mem::take(&mut self.form_field_stack),
            text_input_scroll_dependencies: std::mem::take(
                &mut self.text_input_scroll_dependencies,
            ),
            global_seq: self.global_seq,
            error: self.error.take(),
        };
        // `lower` is application/widget code and can panic. Restore the parent
        // context before carrying that panic on; otherwise a caller that catches
        // it would keep an empty IR and lose both identity stacks.
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| lower(&mut scoped)));
        self.ir = scoped.ir;
        self.id_stack = scoped.id_stack;
        self.form_field_stack = scoped.form_field_stack;
        self.text_input_scroll_dependencies = scoped.text_input_scroll_dependencies;
        self.global_seq = scoped.global_seq;
        self.error = scoped.error;
        match result {
            Ok(result) => result,
            Err(payload) => std::panic::resume_unwind(payload),
        }
    }

    pub(crate) fn current_identity_scope(&self) -> Option<WidgetId> {
        self.id_stack.last().map(|(root, _)| *root)
    }

    pub fn next_node_id(&mut self) -> WidgetId {
        if let Some((base_id, seq)) = self.id_stack.last_mut() {
            let next_id = WidgetId::derived(base_id.as_u128(), &[*seq]);
            *seq += 1;
            next_id
        } else {
            let next_id = WidgetId::derived(0x1337_C0DE_0000_0000, &[self.global_seq]);
            self.global_seq += 1;
            next_id
        }
    }

    pub(crate) fn next_widget_root(&mut self) -> WidgetId {
        if self.ir.nodes.is_empty() && self.id_stack.is_empty() && self.global_seq == 0 {
            WidgetId::app_root()
        } else {
            self.next_node_id()
        }
    }

    /// Starts an identity scope rooted at `node_id`. Widgets use
    /// [`with_scope`](Self::with_scope), which cannot leave a scope open.
    pub(crate) fn push_scope(&mut self, node_id: WidgetId) {
        self.id_stack.push((node_id, 0));
    }

    /// Ends the identity scope started by the matching [`push_scope`](Self::push_scope).
    pub(crate) fn pop_scope(&mut self) {
        self.id_stack
            .pop()
            .expect("InternalLowering stack underflow");
    }

    pub(crate) fn push_form_field_context(&mut self, context: FormFieldContext) {
        self.form_field_stack.push(context);
    }

    pub(crate) fn pop_form_field_context(&mut self) {
        self.form_field_stack
            .pop()
            .expect("InternalLowering form-field stack underflow");
    }

    pub(crate) fn form_field_context(&self) -> Option<&FormFieldContext> {
        self.form_field_stack.last()
    }

    pub fn widget_node_id(&self, widget_id: WidgetId) -> WidgetId {
        widget_id.into()
    }

    pub(crate) fn insert_node_with_composite(
        &mut self,
        node_id: WidgetId,
        op: Op,
        composite: CompositeStyle,
        children: Vec<WidgetId>,
    ) -> WidgetId {
        use std::hash::{Hash, Hasher};
        if let Some(existing) = self.ir.nodes.get(&node_id) {
            if self.error.is_none() {
                self.error = Some(LoweringError::duplicate(
                    node_id,
                    &existing.op,
                    &op,
                    self.current_identity_scope(),
                ));
            }
            return node_id;
        }
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        op.hash(&mut hasher);
        composite.hash(&mut hasher);

        for child_id in &children {
            if let Some(child) = self.ir.nodes.get(child_id) {
                child.hash.hash(&mut hasher);
            }
            child_id.hash(&mut hasher);
        }

        let hash = hasher.finish();

        self.ir
            .add_node_with_composite(node_id, op, composite, children);

        if let Some(node) = self.ir.nodes.get_mut(&node_id) {
            node.hash = hash;
        }
        node_id
    }
}

pub struct IrBuilder {
    node_id: WidgetId,
    op: Op,
    composite: CompositeStyle,
    children: Vec<WidgetId>,
}

impl IrBuilder {
    pub fn new(node_id: WidgetId, op: Op) -> Self {
        Self {
            node_id,
            op,
            composite: CompositeStyle::default(),
            children: Vec::new(),
        }
    }

    pub fn composite(mut self, composite: CompositeStyle) -> Self {
        self.composite = composite;
        self
    }

    pub fn add_child(&mut self, child: WidgetId) {
        self.children.push(child);
    }

    pub fn add_children<I>(&mut self, children: I)
    where
        I: IntoIterator<Item = WidgetId>,
    {
        self.children.extend(children);
    }

    pub fn build(mut self, cx: &mut LoweringContext) -> WidgetId {
        crate::accessible_names::name_from_content(&cx.ir, &mut self.op, &self.children);
        cx.insert_node_with_composite(self.node_id, self.op, self.composite, self.children);
        self.node_id
    }
}

pub fn wrap_zstack_child(cx: &mut LoweringContext, child_id: WidgetId) -> WidgetId {
    let mut item = IrBuilder::new(
        cx.next_node_id(),
        Op::Layout(LayoutOp::GridItem {
            row_start: GridPlacement::Line(1),
            row_end: GridPlacement::Auto,
            col_start: GridPlacement::Line(1),
            col_end: GridPlacement::Auto,
        }),
    );
    item.add_child(child_id);
    item.build(cx)
}

pub fn build_layout_tree(ir: &CoreIR, _env: &Env) -> Vec<LayoutInputNode> {
    // LayoutGraphState applies incremental updates in input order. CoreIR stores
    // nodes in a randomized HashMap, so iterating that map directly can reorder
    // an otherwise unchanged tree on every rebuild and force a full topology
    // replacement. Stable IDs preserve the same flattened order across builds.
    let mut ordered_ids = ir.nodes.keys().copied().collect::<Vec<_>>();
    ordered_ids.sort_unstable_by_key(|id| id.as_u128());
    build_layout_nodes(ir, ordered_ids)
}

fn layout_node_debug_name(id: WidgetId, op: &Op) -> String {
    let kind = match op {
        Op::Layout(LayoutOp::Box { .. }) => "LayoutBox",
        Op::Layout(LayoutOp::Flex { .. }) => "Flex",
        Op::Layout(LayoutOp::Grid { .. }) => "Grid",
        Op::Layout(LayoutOp::Scroll { .. }) => "Scroll",
        Op::Layout(_) => "Layout",
        Op::Paint(PaintOp::DrawText { .. }) => "DrawText",
        Op::Paint(PaintOp::DrawRichText { .. }) => "DrawRichText",
        Op::Paint(_) => "Paint",
        Op::Semantics(_) => "Semantics",
        Op::Structural(_) => "Structural",
    };
    format!("{id:?} ({kind})")
}

/// Refresh only the layout inputs affected by an IR diff, retaining all other
/// nodes and their rich-text allocations. The returned IDs include direct
/// layout dependencies whose derived input can change when a parent or child
/// changes (inherited box constraints and semantic wrapper sizing).
pub fn update_layout_tree(
    previous_ir: &CoreIR,
    ir: &CoreIR,
    input_nodes: &mut Vec<LayoutInputNode>,
    changed_ids: &HashSet<WidgetId>,
    _env: &Env,
) -> HashSet<WidgetId> {
    let mut affected_ids = changed_ids.clone();
    for changed_id in changed_ids {
        for tree in [previous_ir, ir] {
            let Some(node) = tree.nodes.get(changed_id) else {
                continue;
            };
            if let Some(parent_id) = node.parent {
                if tree
                    .nodes
                    .get(&parent_id)
                    .is_some_and(|parent| matches!(&parent.op, Op::Semantics(_)))
                {
                    affected_ids.insert(parent_id);
                }
            }

            // Removing single-child sizing is a dependency too: the old
            // child may survive unchanged when a second child is inserted.
            if matches!(&node.op, Op::Layout(LayoutOp::Box { .. })) && node.children.len() == 1 {
                affected_ids.insert(node.children[0]);
            }
        }
    }

    let mut rebuilt_ids = affected_ids
        .iter()
        .filter(|id| ir.nodes.contains_key(id))
        .copied()
        .collect::<Vec<_>>();
    rebuilt_ids.sort_unstable_by_key(|id| id.as_u128());
    let mut rebuilt = build_layout_nodes(ir, rebuilt_ids);

    // Both vectors are ordered by stable node ID. Merge them without cloning
    // unchanged LayoutInputNodes, which may contain the document's rich text.
    let previous = std::mem::take(input_nodes);
    let mut previous = previous.into_iter().peekable();
    let mut rebuilt = rebuilt.drain(..).peekable();
    let mut merged = Vec::with_capacity(previous.size_hint().0 + rebuilt.size_hint().0);
    loop {
        match (previous.peek(), rebuilt.peek()) {
            (Some(old), Some(new)) => {
                let old_id = old.id.as_u128();
                let new_id = new.id.as_u128();
                if old_id < new_id {
                    let old = previous.next().expect("peeked layout node");
                    if ir.nodes.contains_key(&old.id) {
                        merged.push(old);
                    }
                } else if old_id == new_id {
                    previous.next();
                    merged.push(rebuilt.next().expect("peeked rebuilt layout node"));
                } else {
                    merged.push(rebuilt.next().expect("peeked rebuilt layout node"));
                }
            }
            (Some(_), None) => {
                let old = previous.next().expect("peeked layout node");
                if ir.nodes.contains_key(&old.id) {
                    merged.push(old);
                }
            }
            (None, Some(_)) => {
                merged.push(rebuilt.next().expect("peeked rebuilt layout node"));
            }
            (None, None) => break,
        }
    }
    *input_nodes = merged;
    affected_ids.retain(|id| ir.nodes.contains_key(id));
    affected_ids
}

fn build_layout_nodes(ir: &CoreIR, ordered_ids: Vec<WidgetId>) -> Vec<LayoutInputNode> {
    let mut input_nodes = Vec::with_capacity(ordered_ids.len());

    for id in ordered_ids {
        let Some(node) = ir.nodes.get(&id) else {
            continue;
        };
        let mut rich_text_content: Option<Vec<fission_ir::op::TextRun>> = None;
        let mut display_breaks_content = Vec::new();
        let mut paragraph_styles_content = Vec::new();
        let mut inherited_box = None;
        if let Some(parent_id) = node.parent.as_ref() {
            if let Some(parent) = ir.nodes.get(parent_id) {
                if parent.children.len() == 1 {
                    if let Op::Layout(LayoutOp::Box {
                        width,
                        height,
                        min_width,
                        max_width,
                        min_height,
                        max_height,
                        ..
                    }) = &parent.op
                    {
                        inherited_box = Some((
                            *width,
                            *height,
                            *min_width,
                            *max_width,
                            *min_height,
                            *max_height,
                        ));
                    }
                }
            }
        }

        let mut children_to_visit = node.children.clone();

        let (layout_op_variant, width, height, flex_grow, flex_shrink) = match &node.op {
            Op::Layout(layout_op) => match layout_op {
                LayoutOp::Box {
                    width,
                    height,
                    min_width,
                    max_width,
                    min_height,
                    max_height,
                    padding,
                    flex_grow,
                    flex_shrink,
                    aspect_ratio,
                } => (
                    LayoutOp::Box {
                        width: *width,
                        height: *height,
                        min_width: *min_width,
                        max_width: *max_width,
                        min_height: *min_height,
                        max_height: *max_height,
                        padding: *padding,
                        flex_grow: *flex_grow,
                        flex_shrink: *flex_shrink,
                        aspect_ratio: *aspect_ratio,
                    },
                    *width,
                    *height,
                    *flex_grow,
                    *flex_shrink,
                ),
                LayoutOp::StyledBox {
                    style,
                    flex_grow,
                    flex_shrink,
                } => (
                    LayoutOp::StyledBox {
                        style: style.clone(),
                        flex_grow: *flex_grow,
                        flex_shrink: *flex_shrink,
                    },
                    None,
                    None,
                    *flex_grow,
                    *flex_shrink,
                ),
                LayoutOp::Flex {
                    direction,
                    wrap,
                    flex_grow,
                    flex_shrink,
                    padding,
                    gap,
                    line_gap,
                    align_items,
                    justify_content,
                } => (
                    LayoutOp::Flex {
                        direction: *direction,
                        wrap: *wrap,
                        flex_grow: *flex_grow,
                        flex_shrink: *flex_shrink,
                        padding: *padding,
                        gap: *gap,
                        line_gap: *line_gap,
                        align_items: *align_items,
                        justify_content: *justify_content,
                    },
                    None,
                    None,
                    *flex_grow,
                    *flex_shrink,
                ),
                LayoutOp::Grid {
                    columns,
                    rows,
                    column_gap,
                    row_gap,
                    padding,
                } => (
                    LayoutOp::Grid {
                        columns: columns.clone(),
                        rows: rows.clone(),
                        column_gap: *column_gap,
                        row_gap: *row_gap,
                        padding: *padding,
                    },
                    None,
                    None,
                    0.0,
                    1.0,
                ),
                LayoutOp::GridItem {
                    row_start,
                    row_end,
                    col_start,
                    col_end,
                } => (
                    LayoutOp::GridItem {
                        row_start: *row_start,
                        row_end: *row_end,
                        col_start: *col_start,
                        col_end: *col_end,
                    },
                    None,
                    None,
                    0.0,
                    1.0,
                ),
                LayoutOp::Responsive { query, cases } => (
                    LayoutOp::Responsive {
                        query: *query,
                        cases: cases.clone(),
                    },
                    None,
                    None,
                    0.0,
                    1.0,
                ),
                LayoutOp::Scroll {
                    direction,
                    width,
                    height,
                    min_width,
                    max_width,
                    min_height,
                    max_height,
                    padding,
                    flex_grow,
                    flex_shrink,
                    show_scrollbar,
                } => (
                    LayoutOp::Scroll {
                        direction: *direction,
                        width: *width,
                        height: *height,
                        min_width: *min_width,
                        max_width: *max_width,
                        min_height: *min_height,
                        max_height: *max_height,
                        padding: *padding,
                        flex_grow: *flex_grow,
                        flex_shrink: *flex_shrink,
                        show_scrollbar: *show_scrollbar,
                    },
                    *width,
                    *height,
                    *flex_grow,
                    *flex_shrink,
                ),
                LayoutOp::AbsoluteFill => (LayoutOp::AbsoluteFill, None, None, 1.0, 1.0),
                LayoutOp::Positioned {
                    top,
                    left,
                    bottom,
                    right,
                    width,
                    height,
                } => (
                    LayoutOp::Positioned {
                        top: *top,
                        left: *left,
                        bottom: *bottom,
                        right: *right,
                        width: *width,
                        height: *height,
                    },
                    *width,
                    *height,
                    0.0,
                    0.0,
                ),
                LayoutOp::PositionedLengths {
                    top,
                    left,
                    bottom,
                    right,
                    width,
                    height,
                } => (
                    LayoutOp::PositionedLengths {
                        top: top.clone(),
                        left: left.clone(),
                        bottom: bottom.clone(),
                        right: right.clone(),
                        width: width.clone(),
                        height: height.clone(),
                    },
                    None,
                    None,
                    0.0,
                    0.0,
                ),
                LayoutOp::AnchoredPositioned {
                    x,
                    y,
                    anchor_x,
                    anchor_y,
                } => (
                    LayoutOp::AnchoredPositioned {
                        x: *x,
                        y: *y,
                        anchor_x: *anchor_x,
                        anchor_y: *anchor_y,
                    },
                    None,
                    None,
                    0.0,
                    0.0,
                ),
                LayoutOp::ZStack => (LayoutOp::ZStack, None, None, 1.0, 1.0),
                LayoutOp::Embed {
                    kind,
                    widget_id,
                    width,
                    height,
                } => (
                    LayoutOp::Embed {
                        kind: kind.clone(),
                        widget_id: *widget_id,
                        width: *width,
                        height: *height,
                    },
                    *width,
                    *height,
                    1.0,
                    1.0,
                ),
                LayoutOp::Align => (LayoutOp::Align, None, None, 0.0, 0.0),
                LayoutOp::Aligned {
                    horizontal,
                    vertical,
                } => (
                    LayoutOp::Aligned {
                        horizontal: *horizontal,
                        vertical: *vertical,
                    },
                    None,
                    None,
                    0.0,
                    0.0,
                ),
                LayoutOp::Transform { transform } => (
                    LayoutOp::Transform {
                        transform: *transform,
                    },
                    None,
                    None,
                    0.0,
                    0.0,
                ),
                LayoutOp::InteractiveViewport {
                    initial_transform,
                    controlled_transform,
                    pan_axis,
                    boundary,
                    clip,
                    zoom_policy,
                    min_scale,
                    max_scale,
                    friction,
                    on_interaction_start,
                    on_interaction_update,
                    on_interaction_end,
                } => (
                    LayoutOp::InteractiveViewport {
                        initial_transform: *initial_transform,
                        controlled_transform: *controlled_transform,
                        pan_axis: *pan_axis,
                        boundary: *boundary,
                        clip: *clip,
                        zoom_policy: *zoom_policy,
                        min_scale: *min_scale,
                        max_scale: *max_scale,
                        friction: *friction,
                        on_interaction_start: on_interaction_start.clone(),
                        on_interaction_update: on_interaction_update.clone(),
                        on_interaction_end: on_interaction_end.clone(),
                    },
                    None,
                    None,
                    0.0,
                    0.0,
                ),
                LayoutOp::Flyout {
                    anchor,
                    content,
                    options,
                } => (
                    LayoutOp::Flyout {
                        anchor: *anchor,
                        content: *content,
                        options: *options,
                    },
                    None,
                    None,
                    0.0,
                    0.0,
                ),
                LayoutOp::Spotlight { anchor, padding } => (
                    LayoutOp::Spotlight {
                        anchor: *anchor,
                        padding: *padding,
                    },
                    None,
                    None,
                    0.0,
                    0.0,
                ),
                LayoutOp::Clip { path } => {
                    (LayoutOp::Clip { path: path.clone() }, None, None, 0.0, 0.0)
                }
            },
            Op::Paint(PaintOp::DrawText {
                text,
                size,
                color,
                underline,
                locale,
                wrap: _,
                caret_index: _,
                caret_color: _,
                caret_width: _,
                ..
            }) => {
                let (
                    inherit_width,
                    inherit_height,
                    inherit_min_width,
                    inherit_max_width,
                    inherit_min_height,
                    inherit_max_height,
                ) = inherited_box.unwrap_or((None, None, None, None, None, None));

                rich_text_content = Some(vec![fission_ir::op::TextRun {
                    text: text.clone(),
                    style: fission_ir::op::TextStyle {
                        font_size: *size,
                        color: *color,
                        underline: *underline,
                        font_family: None,
                        locale: locale.clone(),
                        font_weight: 400,
                        font_style: fission_ir::op::FontStyle::Normal,
                        line_height: None,
                        letter_spacing: 0.0,
                        background_color: None,
                        typography: Default::default(),
                    },
                }]);
                children_to_visit.clear(); // Leaf node for layout
                (
                    LayoutOp::Box {
                        width: inherit_width,
                        height: inherit_height,
                        min_width: inherit_min_width,
                        max_width: inherit_max_width,
                        min_height: inherit_min_height,
                        max_height: inherit_max_height,
                        padding: [0.0; 4],
                        flex_grow: 0.0,
                        flex_shrink: 1.0,
                        aspect_ratio: None,
                    },
                    inherit_width,
                    inherit_height,
                    0.0,
                    1.0,
                )
            }
            Op::Paint(PaintOp::DrawRichText {
                runs,
                display_breaks,
                paragraph_styles,
                wrap: _,
                caret_index: _,
                caret_color: _,
                caret_width: _,
                ..
            }) => {
                let (
                    inherit_width,
                    inherit_height,
                    inherit_min_width,
                    inherit_max_width,
                    inherit_min_height,
                    inherit_max_height,
                ) = inherited_box.unwrap_or((None, None, None, None, None, None));

                rich_text_content = Some(runs.clone());
                display_breaks_content = display_breaks.clone();
                paragraph_styles_content = paragraph_styles.clone();
                // The paint node also owns virtual link semantics. They stay in
                // IR and get geometry from the annotation's shaped text range,
                // not from the count/order of concrete embedded widgets.
                let mut inline_indices = runs
                    .iter()
                    .filter(|run| run.text.is_empty())
                    .filter_map(|run| decode_inline_widget_marker(run.style.font_family.as_deref()))
                    .filter_map(|marker| usize::try_from(marker.id).ok())
                    .collect::<Vec<_>>();
                inline_indices.sort_unstable();
                inline_indices.dedup();
                children_to_visit.clear();
                children_to_visit.extend(
                    inline_indices
                        .into_iter()
                        .filter_map(|index| node.children.get(index).copied()),
                );
                (
                    LayoutOp::Box {
                        width: inherit_width,
                        height: inherit_height,
                        min_width: inherit_min_width,
                        max_width: inherit_max_width,
                        min_height: inherit_min_height,
                        max_height: inherit_max_height,
                        padding: [0.0; 4],
                        flex_grow: 0.0,
                        flex_shrink: 1.0,
                        aspect_ratio: None,
                    },
                    inherit_width,
                    inherit_height,
                    0.0,
                    1.0,
                )
            }

            Op::Paint(PaintOp::DrawImage { .. }) => {
                children_to_visit.clear();
                (LayoutOp::AbsoluteFill, None, None, 0.0, 0.0)
            }

            Op::Paint(_) => {
                children_to_visit.clear();
                (LayoutOp::AbsoluteFill, None, None, 0.0, 0.0)
            }

            _ => wrapper_layout(ir, node),
        };

        input_nodes.push(LayoutInputNode {
            id,
            parent_id: node.parent,
            op: layout_op_variant,
            children_ids: children_to_visit,
            debug_name: layout_node_debug_name(node.id, &node.op),
            width,
            height,
            flex_grow,
            flex_shrink,
            rich_text: rich_text_content,
            display_breaks: display_breaks_content,
            paragraph_styles: paragraph_styles_content,
        });
    }

    input_nodes
}

fn wrapper_layout(
    ir: &CoreIR,
    node: &fission_ir::CoreNode,
) -> (LayoutOp, Option<f32>, Option<f32>, f32, f32) {
    use fission_ir::op::{BoxAlignment, BoxStyle, Length};

    let (child, scrollable) = match (&node.op, node.children.as_slice()) {
        (Op::Semantics(semantics), [child]) => (
            ir.nodes.get(child).map(|c| &c.op),
            semantics.scrollable_x || semantics.scrollable_y,
        ),
        _ => (None, false),
    };
    // The parent flex line sees the semantic region, not its viewport. Give
    // the region the viewport's allocation and stretch the viewport into it,
    // even when a short list would otherwise size itself to the visible rows.
    if let Some(Op::Layout(LayoutOp::Scroll {
        width: None,
        height: None,
        flex_grow,
        flex_shrink,
        ..
    })) = child
    {
        if scrollable && *flex_grow > 0.0 {
            let style = BoxStyle {
                alignment: BoxAlignment::Stretch,
                min_height: Some(Length::Points(0.0)),
                ..Default::default()
            };
            return (
                LayoutOp::StyledBox {
                    style,
                    flex_grow: *flex_grow,
                    flex_shrink: *flex_shrink,
                },
                None,
                None,
                *flex_grow,
                *flex_shrink,
            );
        }
    }

    // Keep accessible and hit-test bounds within a control's declared width.
    // Heights stay with the wrapper's own layout.
    let (width, min_width, max_width) = match child {
        Some(Op::Layout(LayoutOp::Box {
            width: Some(width),
            min_width,
            max_width,
            ..
        })) => (Some(*width), *min_width, *max_width),
        _ => (None, None, None),
    };
    (
        LayoutOp::Box {
            width,
            height: None,
            min_width,
            max_width,
            min_height: None,
            max_height: None,
            padding: [0.0; 4],
            flex_grow: 0.0,
            flex_shrink: 1.0,
            aspect_ratio: None,
        },
        width,
        None,
        0.0,
        1.0,
    )
}

#[cfg(test)]
mod identity_scope_tests {
    use super::LoweringContext;
    use crate::{Env, RuntimeState, WidgetId};

    #[test]
    fn nested_scopes_restore_the_surrounding_scope_for_later_siblings() {
        let env = Env::default();
        let runtime = RuntimeState::default();
        let root = WidgetId::explicit("scope.root");

        let mut nested = LoweringContext::new(&env, &runtime, None, None);
        let (first, second) = nested.with_scope(root, |cx| {
            let first = cx.next_node_id();
            cx.with_scope(first, |cx| {
                let _ = cx.next_node_id();
                cx.with_scope(WidgetId::explicit("scope.inner"), |cx| {
                    let _ = cx.next_node_id();
                    let _ = cx.next_node_id();
                });
                let _ = cx.next_node_id();
            });
            (first, cx.next_node_id())
        });
        let after_nested = nested.next_node_id();

        let mut flat = LoweringContext::new(&env, &runtime, None, None);
        let (flat_first, flat_second) =
            flat.with_scope(root, |cx| (cx.next_node_id(), cx.next_node_id()));
        let after_flat = flat.next_node_id();

        assert_eq!(first, flat_first);
        assert_eq!(
            second, flat_second,
            "a sibling after nested scopes keeps its id"
        );
        assert_eq!(
            after_nested, after_flat,
            "the outer scope is restored when it ends"
        );
    }

    #[test]
    fn a_scoped_environment_applies_inside_and_the_host_one_returns_after() {
        let host = Env::default();
        let mut scoped = Env::default();
        scoped.viewport_size = fission_layout::LayoutSize::new(123.0, 45.0);
        let runtime = RuntimeState::default();
        let mut cx = LoweringContext::new(&host, &runtime, None, None);
        let mut reference = LoweringContext::new(&host, &runtime, None, None);

        let (inside_width, inside_id) = cx.with_env(&scoped, |cx| {
            (cx.env().viewport_size.width, cx.next_node_id())
        });

        assert_eq!(inside_width, 123.0);
        assert_eq!(
            inside_id,
            reference.next_node_id(),
            "ids continue through the scope"
        );
        assert!(
            std::ptr::eq(cx.env(), &host),
            "the host environment returns"
        );
        assert_eq!(cx.next_node_id(), reference.next_node_id());
    }

    #[test]
    fn a_failed_lowering_still_leaves_its_scope() {
        let env = Env::default();
        let runtime = RuntimeState::default();
        let mut cx = LoweringContext::new(&env, &runtime, None, None);
        let mut reference = LoweringContext::new(&env, &runtime, None, None);

        let failed: Result<WidgetId, &str> =
            cx.with_scope(WidgetId::explicit("scope.fails"), |cx| {
                let _ = cx.next_node_id();
                Err::<(), &str>("lowering failed")?;
                Ok(cx.next_node_id())
            });

        assert!(failed.is_err());
        assert_eq!(cx.next_node_id(), reference.next_node_id());
    }
}
