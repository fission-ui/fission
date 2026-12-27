mod layout_policy;
pub mod op;
pub mod path;
pub mod semantics;
pub mod site_style;
mod stroke;
mod text_style;
pub mod viewport;
pub mod widget_id;

#[cfg(test)]
mod op_tests;

use serde::{Deserialize, Serialize};
use std::any::Any;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

pub use op::{
    AlignItems, BackdropFilter, BlendMode, BorderSides, CompositeScalar, CompositeStyle,
    CornerRadii, EmbedKind, FlexDirection, FlexWrap, FlyoutAlignment, FlyoutOptions,
    FlyoutPlacement, FlyoutWidth, GradientExtend, GridPlacement, GridTrack, ImageBatchInstance,
    ImageSampling, JustifyContent, LayoutDirection, LayoutOp, Op, PaintOp, RichTextCaretSet,
    StructuralOp, TextDisplayBreak, ViewportBoundary, ViewportClip, ViewportMargin,
    ViewportPanAxis, ViewportTransform, ViewportZoomPolicy,
};
pub use semantics::{
    ActionEntry, ActionSet, ActionTrigger, CanvasNodeMoveTarget, CanvasSelectionPolicy,
    CanvasTarget, CanvasTargetKind, CurrentItem, FocusPolicy, FormSelectOption, Hyperlink,
    InputFormatter, KeyAction, KeyBinding, KeyCode, LinkTarget, MaxLengthEnforcement,
    PopoverAction, PopoverTarget, PopupKind, Role, SceneDimension, SceneTarget,
    SelectionRegionSemantics, SemanticOrientation, Semantics, TextCapitalization,
    TextFieldValidationState, TextInputAction, TextInputType, TextWrapMode, MOD_ALT, MOD_CTRL,
    MOD_SHIFT, MOD_SUPER,
};
pub use widget_id::WidgetId;

/// Version of the serialized core IR schema.
///
/// Version 3 adds retained image batches and scene interaction targets.
/// Version 4 adds current-item semantics.
pub const IR_VERSION: u32 = 4;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CoreNode {
    pub id: WidgetId,
    pub op: Op,
    pub composite: CompositeStyle,
    pub children: Vec<WidgetId>,
    pub parent: Option<WidgetId>,
    pub hash: u64,
}

/// A type-erased render object stored alongside IR nodes.
///
/// Downstream crates (e.g. `fission-core`) store concrete trait objects here
/// (typically `Arc<dyn CustomRenderObject>`).  `fission-ir` itself never
/// inspects these values -- it only provides the storage.
pub type AnyRenderObject = Arc<dyn Any + Send + Sync>;

#[derive(Clone, Serialize, Deserialize)]
pub struct CoreIR {
    pub nodes: HashMap<WidgetId, CoreNode>,
    pub root: Option<WidgetId>,
    /// Direction snapshot derived from the application environment.
    ///
    /// Logical widget order remains unchanged; layout and interaction use this
    /// value to resolve physical left/right behavior. The default is omitted so
    /// existing left-to-right serialized IR remains byte-for-byte compatible.
    #[serde(default, skip_serializing_if = "LayoutDirection::is_left_to_right")]
    pub layout_direction: LayoutDirection,
    /// Scroll nodes whose authored subtree depends on the current offset.
    ///
    /// Ordinary scroll containers are composited without rebuilding the widget
    /// tree. Virtualized containers register here so shells rebuild only when
    /// their visible authored children may have changed.
    #[serde(default, skip_serializing_if = "HashSet::is_empty")]
    pub scroll_build_dependencies: HashSet<WidgetId>,
    /// Text inputs whose live edits may update their retained text nodes while
    /// coalescing full authored-tree rebuilds until the input becomes idle.
    ///
    /// This is an explicit opt-in because a text-input action may also update
    /// unrelated application UI. Shells must keep the text node current and
    /// perform a normal tree rebuild after the input-idle interval or before
    /// processing another interaction.
    #[serde(default, skip_serializing_if = "HashSet::is_empty")]
    pub coalesced_text_inputs: HashSet<WidgetId>,
    /// Optional browser host presentation. Kept off CoreNode so ordinary
    /// trees pay no per-node allocation or hashing cost.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub site_styles: HashMap<WidgetId, site_style::SiteStyle>,
    /// Additional caret positions for rich-text editor nodes. The regular
    /// `DrawRichText` caret is the primary caret; this map carries secondary
    /// carets keyed by their DrawRichText node ID. Like other rendering
    /// sidecars, this is in-process metadata and is not serialized.
    #[serde(skip)]
    pub rich_text_caret_sets: HashMap<WidgetId, RichTextCaretSet>,
    /// Per-widget custom render objects. Keyed by the wrapper `WidgetId` created
    /// during lowering of an `InternalRenderNode`. Skipped by serde because the
    /// concrete trait objects are not serialisable.
    #[serde(skip)]
    pub custom_render_objects: HashMap<WidgetId, AnyRenderObject>,
}

impl std::fmt::Debug for CoreIR {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CoreIR")
            .field("nodes", &self.nodes)
            .field("root", &self.root)
            .field("layout_direction", &self.layout_direction)
            .field("scroll_build_dependencies", &self.scroll_build_dependencies)
            .field("coalesced_text_inputs", &self.coalesced_text_inputs)
            .field("site_styles", &self.site_styles)
            .field(
                "rich_text_caret_sets",
                &format!("({} entries)", self.rich_text_caret_sets.len()),
            )
            .field(
                "custom_render_objects",
                &format!("({} entries)", self.custom_render_objects.len()),
            )
            .finish()
    }
}

impl PartialEq for CoreIR {
    fn eq(&self, other: &Self) -> bool {
        // Runtime rendering metadata is intentionally excluded from equality:
        // these sidecars are ephemeral and do not participate in authored IR
        // identity or serialized snapshots.
        self.nodes == other.nodes
            && self.root == other.root
            && self.layout_direction == other.layout_direction
            && self.scroll_build_dependencies == other.scroll_build_dependencies
            && self.coalesced_text_inputs == other.coalesced_text_inputs
            && self.site_styles == other.site_styles
    }
}

impl Default for CoreIR {
    fn default() -> Self {
        Self {
            nodes: HashMap::new(),
            root: None,
            layout_direction: LayoutDirection::default(),
            scroll_build_dependencies: HashSet::new(),
            coalesced_text_inputs: HashSet::new(),
            site_styles: HashMap::new(),
            rich_text_caret_sets: HashMap::new(),
            custom_render_objects: HashMap::new(),
        }
    }
}

impl CoreIR {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_node(&mut self, id: WidgetId, op: Op, children: Vec<WidgetId>) {
        self.add_node_with_composite(id, op, CompositeStyle::default(), children);
    }

    pub fn add_node_with_composite(
        &mut self,
        id: WidgetId,
        op: Op,
        composite: CompositeStyle,
        children: Vec<WidgetId>,
    ) {
        let core_node = CoreNode {
            id,
            op,
            composite,
            children: children.clone(),
            parent: None,
            hash: 0,
        };
        self.nodes.insert(id, core_node);

        for child_id in children {
            if let Some(child_node) = self.nodes.get_mut(&child_id) {
                child_node.parent = Some(id);
            }
        }
    }

    pub fn set_root(&mut self, id: WidgetId) {
        self.root = Some(id);
    }
}
