use std::collections::BTreeSet;

use fission::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct CanvasNodeRecord {
    pub id: CanvasNodeId,
    pub stage: Stage,
    pub bounds: LayoutRect,
    pub z_index: i32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CanvasExampleState {
    pub(crate) nodes: Vec<CanvasNodeRecord>,
    pub(crate) selected_nodes: BTreeSet<CanvasNodeId>,
    pub(crate) selected_edges: BTreeSet<CanvasEdgeId>,
    pub(crate) preview: bool,
    // Store the fitted camera alongside the gesture result so a resized viewport can refit.
    pub(crate) camera: Option<(ViewportTransform, ViewportTransform)>,
    pub(crate) generation: u64,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) enum Stage {
    Source,
    Transform,
    Output,
}

impl Stage {
    pub fn key(self) -> &'static str {
        match self {
            Self::Source => "flow.source",
            Self::Transform => "flow.transform",
            Self::Output => "flow.output",
        }
    }

    fn offset(self, compact: bool) -> f32 {
        if compact {
            return 0.0;
        }
        match self {
            Self::Source => -246.0,
            Self::Transform => 0.0,
            Self::Output => 246.0,
        }
    }
}

impl CanvasNodeRecord {
    // Store positions relative to each step's lane, not the current screen.
    // Rotating a phone changes the lanes, never the user's edits.
    pub fn placed(&self, compact: bool) -> LayoutRect {
        let b = self.bounds;
        LayoutRect::new(
            b.x() + self.stage.offset(compact),
            b.y(),
            b.width(),
            b.height(),
        )
    }
}

impl Default for CanvasExampleState {
    fn default() -> Self {
        let nodes = [
            (Stage::Source, -172.0),
            (Stage::Transform, 0.0),
            (Stage::Output, 172.0),
        ]
        .into_iter()
        .map(|(stage, y)| CanvasNodeRecord {
            id: CanvasNodeId::explicit(stage.key()),
            stage,
            bounds: LayoutRect::new(-144.0, y - 46.0, 288.0, 92.0),
            z_index: i32::from(stage == Stage::Transform),
        })
        .collect();

        Self {
            nodes,
            selected_nodes: [CanvasNodeId::explicit(Stage::Transform.key())]
                .into_iter()
                .collect(),
            selected_edges: BTreeSet::new(),
            preview: false,
            camera: None,
            generation: 0,
        }
    }
}

impl GlobalState for CanvasExampleState {}

#[fission_reducer(ResetGraph)]
pub(crate) fn reset_graph(state: &mut CanvasExampleState) {
    *state = CanvasExampleState {
        generation: state.generation.wrapping_add(1),
        ..Default::default()
    };
}

#[fission_reducer(SetPreview)]
pub(crate) fn set_preview(state: &mut CanvasExampleState, preview: bool) {
    state.preview = preview;
}

#[fission_reducer(ChangeCamera, no_eq)]
pub(crate) fn change_camera(
    state: &mut CanvasExampleState,
    fit: ViewportTransform,
    cx: &mut ReducerContext<CanvasExampleState>,
) {
    if let Some(event) = cx.input.viewport_interaction() {
        state.camera = Some((fit, event.transform));
    }
}

#[fission_reducer(EditCanvas)]
pub(crate) fn edit_canvas(
    state: &mut CanvasExampleState,
    compact: bool,
    ctx: &mut ReducerContext<CanvasExampleState>,
) {
    let Some(interaction) = ctx.input.canvas_interaction().cloned() else {
        return;
    };
    if state.preview {
        return;
    }

    match interaction.kind {
        CanvasInteractionKind::SelectNode { node_id }
            if interaction.phase == CanvasInteractionPhase::Activate =>
        {
            let node_id = CanvasNodeId::from_u128(node_id);
            if interaction.selection_policy == CanvasSelectionPolicy::Toggle {
                if !state.selected_nodes.remove(&node_id) {
                    state.selected_nodes.insert(node_id);
                }
            } else {
                state.selected_nodes.clear();
                state.selected_nodes.insert(node_id);
                state.selected_edges.clear();
            }
        }
        CanvasInteractionKind::MoveNode { .. }
            if interaction.phase == CanvasInteractionPhase::Update =>
        {
            for change in &interaction.node_changes {
                update_node_bounds(state, change.node_id, Some(change.after), compact);
            }
        }
        CanvasInteractionKind::ResizeNode { node_id, .. }
            if interaction.phase == CanvasInteractionPhase::Update =>
        {
            update_node_bounds(state, node_id, interaction.bounds_after, compact);
        }
        CanvasInteractionKind::SelectEdge { edge_id }
            if interaction.phase == CanvasInteractionPhase::Activate =>
        {
            state.selected_nodes.clear();
            state.selected_edges.clear();
            state
                .selected_edges
                .insert(CanvasEdgeId::from_u128(edge_id));
        }
        CanvasInteractionKind::Marquee
            if matches!(
                interaction.phase,
                CanvasInteractionPhase::Update | CanvasInteractionPhase::End
            ) =>
        {
            if let Some(marquee) = interaction.marquee {
                state.selected_nodes = state
                    .nodes
                    .iter()
                    .filter(|node| rectangles_intersect(node.placed(compact), marquee))
                    .map(|node| node.id)
                    .collect();
                state.selected_edges.clear();
            }
        }
        _ => {}
    }
}

fn update_node_bounds(
    state: &mut CanvasExampleState,
    node_id: u128,
    bounds: Option<LayoutRect>,
    compact: bool,
) {
    let Some(bounds) = bounds else { return };
    if let Some(node) = state
        .nodes
        .iter_mut()
        .find(|node| node.id == CanvasNodeId::from_u128(node_id))
    {
        node.bounds = LayoutRect::new(
            bounds.x() - node.stage.offset(compact),
            bounds.y(),
            bounds.width().max(228.0),
            bounds.height().max(80.0),
        );
    }
}

fn rectangles_intersect(first: LayoutRect, second: LayoutRect) -> bool {
    first.x() < second.right()
        && first.right() > second.x()
        && first.y() < second.bottom()
        && first.bottom() > second.y()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drags_and_resizes_survive_switching_lanes() {
        let mut state = CanvasExampleState::default();
        let id = state.nodes[0].id.0;
        let compact = LayoutRect::new(-90.0, -180.0, 320.0, 110.0);
        update_node_bounds(&mut state, id, Some(compact), true);
        let wide = state.nodes[0].placed(false);
        assert!(wide.x() < compact.x());
        assert_eq!(wide.width(), 320.0);
        update_node_bounds(&mut state, id, Some(wide), false);
        assert_eq!(state.nodes[0].placed(true), compact);
    }

    #[test]
    fn rectangle_intersection_handles_negative_world_coordinates() {
        let node = LayoutRect::new(-100.0, -50.0, 80.0, 40.0);
        assert!(rectangles_intersect(
            node,
            LayoutRect::new(-40.0, -30.0, 60.0, 60.0)
        ));
        assert!(!rectangles_intersect(
            node,
            LayoutRect::new(10.0, 10.0, 20.0, 20.0)
        ));
    }
}
