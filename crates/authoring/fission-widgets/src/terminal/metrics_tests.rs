use super::metrics::CELL_WIDTH_PROBE;
use super::*;
use fission_core::internal::BuildCtx;
use fission_core::{Runtime, View};

struct FixedCellMeasurer;

impl fission_layout::TextMeasurer for FixedCellMeasurer {
    fn measure(&self, _text: &str, _font_size: f32, _available_width: Option<f32>) -> (f32, f32) {
        (9.25, 13.0)
    }

    fn layout_rich_text(
        &self,
        runs: &[TextRun],
        _available_width: Option<f32>,
    ) -> fission_layout::RichTextLayoutInfo {
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].text, CELL_WIDTH_PROBE);
        assert_eq!(runs[0].style.font_size, 13.0);
        assert_eq!(runs[0].style.font_family.as_deref(), Some("Test Mono"));
        fission_layout::RichTextLayoutInfo {
            width: 9.25,
            height: 13.0,
            inline_boxes: Vec::new(),
        }
    }
}

#[cfg(unix)]
#[test]
fn terminal_grid_caret_and_pointer_use_the_measured_monospace_cell_width() {
    let session = TerminalSession::spawn(TerminalLaunchConfig {
        program: Some("sh".into()),
        args: vec!["-c".into(), "sleep 30".into()],
        ..Default::default()
    })
    .expect("spawn test terminal");
    let mut env = fission_core::Env::default();
    env.theme.tokens.typography.font_family_mono = "Test Mono".into();
    env.measurer = Some(Arc::new(FixedCellMeasurer));
    let view = TerminalView::new(session.clone(), 250.0, 100.0)
        .font_size(13.0)
        .line_height(18.0)
        .padding(10.0, 8.0);

    let cell_width = terminal_cell_width(&env, view.font_size);
    assert_eq!(cell_width, 9.25);
    let (cols, rows) = view.grid_size(&env);
    assert_eq!((cols, rows), (24, 4));
    assert_ne!(cols, ((250.0_f32 - 20.0) / (13.0 * 0.6)).floor() as usize);

    let app_state = ();
    let runtime = Runtime::default();
    let build_view = View::new(&app_state, &runtime.runtime_state, &env, None);
    let mut build_ctx = BuildCtx::<()>::new();
    let _widget: Widget =
        fission_core::build::enter(&mut build_ctx, &build_view, || view.clone().into());
    assert_eq!(session.inner.cols.load(Ordering::Relaxed), cols);
    assert_eq!(session.inner.rows.load(Ordering::Relaxed), rows);
    let pty_size = session
        .inner
        .master
        .lock()
        .expect("PTY lock")
        .get_size()
        .expect("PTY grid size");
    assert_eq!(
        (pty_size.cols as usize, pty_size.rows as usize),
        (cols, rows)
    );

    let mut snapshot = session.snapshot();
    snapshot.cursor_x = 4;
    snapshot.cursor_shape = CursorShape::SteadyBar;
    snapshot.cursor_visible = true;
    let node = TerminalRenderNode::new(
        session,
        snapshot,
        view.viewport_width,
        view.viewport_height,
        view.font_size,
        view.line_height,
        cell_width,
        view.padding_x,
        view.padding_y,
        false,
    );
    let cursor = node.local_cursor_rect().expect("visible terminal cursor");
    assert_eq!(cursor.x(), 10.0 + 4.0 * 9.25);
    let point = LayoutPoint::new(cursor.x() + 1.0, 10.0);
    let (_, col, _, _) = node.point_to_cell(point, LayoutRect::new(0.0, 0.0, 250.0, 100.0));
    assert_eq!(col, 4);
}
