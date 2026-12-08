use crate::authoring::{LowerWidget, LoweringContext};
use crate::lowering::IrBuilder;
use crate::ui::Widget;
use fission_ir::{Op, StructuralOp, WidgetId};
use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};

/// Paints and lays out a retained subtree without allowing it to receive pointer input.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IgnorePointer {
    pub id: Option<WidgetId>,
    pub child: Widget,
}

impl IgnorePointer {
    pub fn new(child: impl Into<Widget>) -> Self {
        Self {
            id: None,
            child: child.into(),
        }
    }
}

impl Default for IgnorePointer {
    fn default() -> Self {
        Self {
            id: None,
            child: crate::ui::widgets::Spacer::default().into(),
        }
    }
}

impl LowerWidget for IgnorePointer {
    fn lower_dyn(&self, cx: &mut LoweringContext) -> WidgetId {
        let id = self.id.unwrap_or_else(|| cx.next_node_id());
        let child = cx.with_scope(id, |cx| crate::internal::lower_widget(&self.child, cx));

        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        id.hash(&mut hasher);
        child.hash(&mut hasher);
        let stable_hash = hasher.finish();
        let mut builder = IrBuilder::new(
            id,
            Op::Structural(StructuralOp::PointerTransparent { stable_hash }),
        );
        builder.add_child(child);
        builder.build(cx)
    }

    fn widget_id(&self) -> Option<WidgetId> {
        self.id
            .map(|id| WidgetId::derived(id.as_u128(), &[0x1670_0A7E]))
    }

    fn stable_key(&self) -> u64 {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.id.hash(&mut hasher);
        format!("{:?}", self.child).hash(&mut hasher);
        hasher.finish()
    }
}

impl From<IgnorePointer> for Widget {
    fn from(value: IgnorePointer) -> Self {
        crate::authoring::custom_widget("IgnorePointer", value)
    }
}

#[cfg(test)]
mod tests {
    use super::IgnorePointer;

    #[test]
    fn default_ignore_pointer_has_no_explicit_identity() {
        assert!(IgnorePointer::default().id.is_none());
    }
}
