use crate::canvas_panel::CanvasPanel;
use crate::state::CanvasExampleState;
use fission::prelude::*;

fission_component! {
    pub(crate) ViewerPanel<CanvasExampleState> {
        compact: bool,
        origin: ViewportTransform,
    }

    view(panel, state, _cx) {
        // Preview the same graph with one camera, not an interactive canvas
        // competing with the viewer for the same drag.
        let graph: Widget = CanvasPanel::new(panel.compact, panel.origin).into();
    } => InteractiveViewer(
        id: WidgetId::explicit(&format!(
            "pipeline.preview.{}.{}",
            panel.compact, state.generation
        )),
        child: IgnorePointer::new(graph),
        min_scale: 0.35,
        max_scale: 4.0,
    )
}
