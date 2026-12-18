use super::*;
use fission_core::authoring::lower_widget;
use fission_core::event::{PointerButton, PointerId, PointerKind, MOD_SHIFT};
use fission_core::input::TextEditingConvention;
use fission_core::internal::{build_layout_tree, BuildCtx};
use fission_core::ui::{Column, GestureDetector, TextInput, WidgetIdExt};
use fission_core::{ActionEnvelope, ActionId, Env, Runtime, TextEditSource, View};
use fission_layout::{LayoutEngine, LayoutSize, LayoutSnapshot};
use portable_pty::{ChildKiller, ExitStatus};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

// Exercise the real render-node handler, session writer and emulator
// encoding without an OS terminal, shell process or clipboard/display.
#[derive(Clone, Debug)]
struct UnusedPty;

impl MasterPty for UnusedPty {
    fn resize(&self, _: PtySize) -> anyhow::Result<()> {
        unreachable!("keyboard input must not resize the PTY");
    }

    fn get_size(&self) -> anyhow::Result<PtySize> {
        unreachable!("keyboard input must not query PTY geometry");
    }

    fn try_clone_reader(&self) -> anyhow::Result<Box<dyn Read + Send>> {
        unreachable!("keyboard input must not read the PTY");
    }

    fn take_writer(&self) -> anyhow::Result<Box<dyn Write + Send>> {
        unreachable!("use the session's recording writer");
    }

    #[cfg(unix)]
    fn process_group_leader(&self) -> Option<i32> {
        None
    }

    #[cfg(unix)]
    fn as_raw_fd(&self) -> Option<std::os::fd::RawFd> {
        None
    }

    #[cfg(unix)]
    fn tty_name(&self) -> Option<PathBuf> {
        None
    }
}

impl ChildKiller for UnusedPty {
    fn kill(&mut self) -> std::io::Result<()> {
        Ok(())
    }

    fn clone_killer(&self) -> Box<dyn ChildKiller + Send + Sync> {
        Box::new(self.clone())
    }
}

impl Child for UnusedPty {
    fn try_wait(&mut self) -> std::io::Result<Option<ExitStatus>> {
        Ok(Some(ExitStatus::with_exit_code(0)))
    }

    fn wait(&mut self) -> std::io::Result<ExitStatus> {
        Ok(ExitStatus::with_exit_code(0))
    }

    fn process_id(&self) -> Option<u32> {
        None
    }

    #[cfg(windows)]
    fn as_raw_handle(&self) -> Option<std::os::windows::io::RawHandle> {
        None
    }
}

struct RecordingWriter(Sender<Vec<u8>>);

impl Write for RecordingWriter {
    fn write(&mut self, input: &[u8]) -> std::io::Result<usize> {
        if !input.is_empty() {
            self.0
                .send(input.to_vec())
                .map_err(|error| std::io::Error::new(std::io::ErrorKind::BrokenPipe, error))?;
        }
        Ok(input.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

const WRITER_TIMEOUT: Duration = Duration::from_secs(5);

fn assert_recorded_input(input: &Receiver<Vec<u8>>, observed: &mut Vec<u8>, expected: &[u8]) {
    // The pinned emulator queues key writes on a worker; its flush also
    // enqueues a message and is not a barrier.
    let deadline = Instant::now() + WRITER_TIMEOUT;
    while observed.len() < expected.len() {
        let chunk = input
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .unwrap_or_else(|error| {
                panic!("terminal wrote {observed:?}, expected {expected:?}: {error}")
            });
        observed.extend(chunk);
    }
    assert_eq!(observed.as_slice(), expected);
}

fn assert_no_more_input(terminal: TerminalRenderNode, input: Receiver<Vec<u8>>) {
    // Dropping the terminal closes the emulator's writer queue. Its worker
    // drains the queued messages before dropping the only recording sender.
    drop(terminal);
    match input.recv_timeout(WRITER_TIMEOUT) {
        Err(RecvTimeoutError::Disconnected) => {}
        Err(RecvTimeoutError::Timeout) => panic!("terminal input writer did not shut down"),
        Ok(extra) => panic!("terminal wrote extra input: {extra:?}"),
    }
}

fn terminal_with_recorded_input() -> (TerminalRenderNode, Receiver<Vec<u8>>) {
    let (sender, output) = mpsc::channel();
    let writer: Arc<Mutex<Box<dyn Write + Send>>> =
        Arc::new(Mutex::new(Box::new(RecordingWriter(sender))));
    let model = WezTerminal::new(
        TerminalSize {
            rows: 4,
            cols: 20,
            pixel_width: 0,
            pixel_height: 0,
            dpi: 96,
        },
        Arc::new(FissionTerminalConfig::default()),
        "test",
        "0",
        Box::new(SharedWriter {
            inner: writer.clone(),
        }),
    );
    let session = Arc::new(TerminalSession {
        inner: Arc::new(TerminalSessionInner {
            id: 1,
            terminal: Mutex::new(model),
            master: Mutex::new(Box::new(UnusedPty)),
            child: Mutex::new(Box::new(UnusedPty)),
            writer,
            dirty: AtomicBool::new(false),
            focused: AtomicBool::new(false),
            scrollback_offset: AtomicUsize::new(0),
            cols: AtomicUsize::new(20),
            rows: AtomicUsize::new(4),
            exited: AtomicBool::new(false),
            selection: Mutex::new(None),
            selection_drag_active: AtomicBool::new(false),
        }),
    });
    let render_node = TerminalRenderNode::new(
        session.clone(),
        session.snapshot(),
        240.0,
        125.0,
        DEFAULT_FONT_SIZE,
        DEFAULT_LINE_HEIGHT,
        estimated_cell_width(DEFAULT_FONT_SIZE),
        DEFAULT_PADDING_X,
        DEFAULT_PADDING_Y,
        false,
    );
    (render_node, output)
}

const FIELD: &str = "other-editor";

// Keep the initial 20x4 geometry of the recording PTY. Wrap the real terminal
// in the same kind of secondary-click detector as a docked terminal panel.
fn terminal_panel(
    runtime: &Runtime,
    session: &Arc<TerminalSession>,
) -> (fission_ir::CoreIR, LayoutSnapshot) {
    let env = Env::default();
    let view = View::new(&(), &runtime.runtime_state, &env, None);
    let mut build = BuildCtx::<()>::new();
    let panel: Widget = fission_core::build::enter(&mut build, &view, || {
        let terminal = TerminalView::new(session.clone(), 176.0, 88.0)
            .autofocus(true)
            .id(WidgetId::explicit("terminal-session"));
        let menu = GestureDetector {
            semantics_identifier: Some("session-menu".into()),
            on_secondary_click: Some(ActionEnvelope {
                id: ActionId::from_name("session.menu"),
                payload: Vec::new(),
            }),
            ..GestureDetector::new(terminal)
        };
        let field = TextInput {
            id: Some(WidgetId::explicit(FIELD)),
            ..Default::default()
        };
        Column::default()
            .children(vec![field.into(), menu.into()])
            .into()
    });
    let mut cx = LoweringContext::new(&env, &runtime.runtime_state, None, None);
    let root = lower_widget(&panel, &mut cx);
    cx.set_root(root);
    let tree = build_layout_tree(cx.ir(), &env);
    let mut engine = LayoutEngine::new();
    engine.rebuild(&tree).unwrap();
    let layout = engine
        .compute_layout(&tree, root, LayoutSize::new(260.0, 180.0), &|_| 0.0)
        .unwrap();
    (cx.into_ir(), layout)
}

#[test]
fn terminal_echo_keeps_the_monospace_family_across_style_changes() {
    let (terminal, _output) = terminal_with_recorded_input();
    terminal
        .session
        .inner
        .terminal
        .lock()
        .unwrap()
        .advance_bytes(b"iii\x1b[31mWWW\x1b[0m");
    let (ir, _) = terminal_panel(&Runtime::default(), &terminal.session);
    let family = Env::default()
        .theme
        .tokens
        .typography
        .font_family_mono
        .clone();
    let row = ir
        .nodes
        .values()
        .find_map(|node| match &node.op {
            Op::Paint(PaintOp::DrawRichText { runs, .. })
                if runs.iter().any(|run| run.text.contains("iii")) =>
            {
                Some(runs)
            }
            _ => None,
        })
        .expect("terminal echo row");
    assert!(row.iter().any(|run| run.text.contains("WWW")));
    assert!(row
        .iter()
        .all(|run| run.style.font_family.as_ref() == Some(&family)));
}

#[derive(Default)]
struct TerminalImeProbe {
    allowed: AtomicBool,
    caret: Mutex<Option<LayoutRect>>,
}

impl fission_core::ImeHandler for TerminalImeProbe {
    fn set_ime_allowed(&self, allowed: bool) {
        self.allowed.store(allowed, Ordering::Relaxed);
    }

    fn set_ime_cursor_area(&self, area: LayoutRect) {
        *self.caret.lock().unwrap() = Some(area);
    }
}

#[test]
fn docked_terminal_reports_the_painted_caret_to_the_ime() {
    let (terminal, _output) = terminal_with_recorded_input();
    terminal.session.set_focused(true);
    let ime = Arc::new(TerminalImeProbe::default());
    let mut runtime = Runtime::default().with_ime_handler(ime.clone());
    let (ir, layout) = terminal_panel(&runtime, &terminal.session);
    runtime.reconcile_focus_with_layout(&ir, &layout).unwrap();
    runtime.update_focused_ime_state(&ir, &layout);
    assert!(ime.allowed.load(Ordering::Relaxed));

    let focus = runtime.runtime_state.interaction.focused.unwrap();
    let owner = layout.get_node_rect(focus).unwrap();
    assert!(
        owner.y() > 0.0,
        "the terminal must be below the other input"
    );
    // At the prompt's first cell the cursor starts inside the terminal's
    // padding. The window offset must be applied once, not once per layer.
    let caret = ime.caret.lock().unwrap().expect("IME caret");
    assert_eq!(caret.x(), owner.x() + DEFAULT_PADDING_X);
    assert_eq!(caret.y(), owner.y() + DEFAULT_PADDING_Y);
}

#[test]
fn terminal_click_routes_printable_keys_before_enter_across_rebuilds() {
    let (terminal, output) = terminal_with_recorded_input();
    let mut runtime = Runtime::default();
    runtime.editing_convention = TextEditingConvention::Apple;
    let (ir, layout) = terminal_panel(&runtime, &terminal.session);
    runtime.reconcile_focus_with_layout(&ir, &layout).unwrap();
    let focus = runtime
        .runtime_state
        .interaction
        .focused
        .expect("terminal autofocus");
    assert!(
        matches!(&ir.nodes[&focus].op, Op::Semantics(s) if s.label.as_deref() == Some("Terminal"))
    );
    let field = WidgetId::explicit(FIELD);
    runtime
        .set_focused_widget(&ir, Some(field), TextEditSource::Programmatic)
        .unwrap();
    runtime.reconcile_focus_with_layout(&ir, &layout).unwrap();
    assert_eq!(runtime.runtime_state.interaction.focused, Some(field));

    let rect = layout.get_node_rect(focus).expect("terminal layout");
    let point = LayoutPoint::new(
        rect.x() + rect.width() / 2.0,
        rect.y() + rect.height() / 2.0,
    );
    for event in [
        PointerEvent::Down {
            pointer_id: PointerId::MOUSE,
            kind: PointerKind::Mouse,
            point,
            button: PointerButton::Primary,
            modifiers: 0,
        },
        PointerEvent::Up {
            pointer_id: PointerId::MOUSE,
            kind: PointerKind::Mouse,
            point,
            button: PointerButton::Primary,
            modifiers: 0,
        },
    ] {
        let outcome = runtime
            .handle_input_with_outcome(InputEvent::Pointer(event), &ir, &layout)
            .unwrap();
        assert!(outcome.custom_render_object_handled);
        assert_eq!(runtime.runtime_state.interaction.focused, Some(focus));
    }
    assert!(terminal.session.inner.focused.load(Ordering::Relaxed));

    let mut observed = Vec::new();
    for (event, expected) in [
        (
            InputEvent::Keyboard(KeyEvent::DownWithText {
                key_code: KeyCode::Char('x'),
                modifiers: 0,
                text: "x".into(),
            }),
            "x",
        ),
        (
            InputEvent::Keyboard(KeyEvent::DownWithText {
                key_code: KeyCode::Char('Y'),
                modifiers: MOD_SHIFT,
                text: "Y".into(),
            }),
            "xY",
        ),
        (
            InputEvent::Ime(ImeEvent::Preedit {
                text: "え".into(),
                cursor: None,
            }),
            "xY",
        ),
        (
            InputEvent::Ime(ImeEvent::Commit { text: "絵".into() }),
            "xY絵",
        ),
        (
            InputEvent::Keyboard(KeyEvent::Down {
                key_code: KeyCode::Enter,
                modifiers: 0,
            }),
            "xY絵\r",
        ),
    ] {
        let (ir, layout) = terminal_panel(&runtime, &terminal.session);
        let outcome = runtime
            .handle_input_with_outcome(event.clone(), &ir, &layout)
            .unwrap();
        assert!(
            outcome.custom_render_object_handled,
            "terminal did not consume {event:?}"
        );
        assert!(outcome.handled_text_input.is_none());
        assert_eq!(runtime.runtime_state.interaction.focused, Some(focus));
        assert_recorded_input(&output, &mut observed, expected.as_bytes());
    }
    runtime
        .set_focused_widget(&ir, Some(field), TextEditSource::Pointer)
        .unwrap();
    assert!(!terminal.session.inner.focused.load(Ordering::Relaxed));
    let other_key = runtime
        .handle_input_with_outcome(
            InputEvent::Keyboard(KeyEvent::DownWithText {
                key_code: KeyCode::Char('z'),
                modifiers: 0,
                text: "z".into(),
            }),
            &ir,
            &layout,
        )
        .unwrap();
    assert!(!other_key.custom_render_object_handled);
    assert_eq!(runtime.runtime_state.interaction.focused, Some(field));
    drop(ir);
    assert_no_more_input(terminal, output);
}

#[test]
fn terminal_keeps_bursts_of_produced_text_and_shortcuts_in_order() {
    let (terminal, output) = terminal_with_recorded_input();
    // Shells often enable bracketed paste. Typed text and IME commits must
    // still arrive as keystrokes, without paste framing.
    terminal
        .session
        .inner
        .terminal
        .lock()
        .unwrap()
        .advance_bytes(b"\x1b[?2004h");
    let mut runtime = Runtime::default();
    runtime.editing_convention = TextEditingConvention::Apple;
    let (ir, layout) = terminal_panel(&runtime, &terminal.session);
    runtime.reconcile_focus_with_layout(&ir, &layout).unwrap();
    let key = |ch, modifiers, text: &str| {
        InputEvent::Keyboard(KeyEvent::DownWithText {
            key_code: KeyCode::Char(ch),
            modifiers,
            text: text.into(),
        })
    };

    // A native event loop doesn't wait for the PTY to echo each key. The
    // logical key and platform text can disagree, including on shortcuts.
    for event in [
        key('a', 0, "a"),
        key('e', 0, "e\u{301}"),
        key('b', 0, "b"),
        key('x', 0, "ø"),
        key('b', MOD_ALT, "∫"),
        InputEvent::Ime(ImeEvent::Commit { text: "絵".into() }),
        key('c', MOD_CTRL, "ç"),
        InputEvent::Keyboard(KeyEvent::Down {
            key_code: KeyCode::Enter,
            modifiers: 0,
        }),
    ] {
        let outcome = runtime
            .handle_input_with_outcome(event, &ir, &layout)
            .unwrap();
        assert!(outcome.custom_render_object_handled);
    }

    let expected = concat!("ae\u{301}bø", "\x1b", "b絵", "\x03\r");
    assert_recorded_input(&output, &mut Vec::new(), expected.as_bytes());
    drop(ir);
    assert_no_more_input(terminal, output);
}

#[test]
fn terminal_writes_produced_text_and_ime_once_without_losing_control_keys() {
    let (terminal, output) = terminal_with_recorded_input();
    let id = WidgetId::explicit("keyboard-test-terminal");
    let rect = LayoutRect::new(0.0, 0.0, 240.0, 125.0);
    let mut expected = Vec::new();
    let mut observed = Vec::new();

    for (event, bytes) in [
        (
            InputEvent::Keyboard(KeyEvent::DownWithText {
                key_code: KeyCode::Char('a'),
                modifiers: 0,
                text: "a".into(),
            }),
            b"a".as_slice(),
        ),
        (
            InputEvent::Keyboard(KeyEvent::DownWithText {
                key_code: KeyCode::Char('e'),
                modifiers: 0,
                text: "e\u{301}".into(),
            }),
            "e\u{301}".as_bytes(),
        ),
        (
            InputEvent::Keyboard(KeyEvent::DownWithText {
                key_code: KeyCode::Char('A'),
                modifiers: MOD_SHIFT,
                text: "A".into(),
            }),
            b"A".as_slice(),
        ),
        (
            InputEvent::Ime(ImeEvent::Commit { text: "é".into() }),
            "é".as_bytes(),
        ),
        (
            InputEvent::Keyboard(KeyEvent::DownWithText {
                key_code: KeyCode::Char('c'),
                modifiers: MOD_CTRL,
                text: "c".into(),
            }),
            b"\x03".as_slice(),
        ),
        (
            InputEvent::Keyboard(KeyEvent::DownWithText {
                key_code: KeyCode::Char('k'),
                modifiers: MOD_SUPER,
                text: "κ".into(),
            }),
            b"k".as_slice(),
        ),
        (
            InputEvent::Keyboard(KeyEvent::Down {
                key_code: KeyCode::Enter,
                modifiers: 0,
            }),
            b"\r".as_slice(),
        ),
    ] {
        assert!(terminal.handle_event(id, &event, rect).handled);
        expected.extend_from_slice(bytes);
        assert_recorded_input(&output, &mut observed, &expected);
    }
    let remapped_space = InputEvent::Keyboard(KeyEvent::DownWithText {
        key_code: KeyCode::Space,
        modifiers: 0,
        text: "t".into(),
    });
    assert!(terminal.handle_event(id, &remapped_space, rect).handled);
    expected.push(b't');
    let release = InputEvent::Keyboard(KeyEvent::Up {
        key_code: KeyCode::Char('a'),
        modifiers: 0,
    });
    assert!(!terminal.handle_event(id, &release, rect).handled);
    assert_recorded_input(&output, &mut observed, &expected);
    assert_no_more_input(terminal, output);
}

#[test]
fn matching_produced_key_uses_the_terminal_encoder_in_win32_input_mode() {
    let (terminal, output) = terminal_with_recorded_input();
    {
        let mut model = terminal.session.inner.terminal.lock().unwrap();
        let initial_mode = model.get_keyboard_encoding();
        // DECSET 9001 negotiates Win32 input mode. The pinned encoder falls
        // back to xterm-compatible bytes; its Shift normalization lets this
        // test tell key encoding apart from writing the input string directly.
        model.advance_bytes(b"\x1b[?9001h");
        assert_ne!(model.get_keyboard_encoding(), initial_mode);
    }

    let event = InputEvent::Keyboard(KeyEvent::DownWithText {
        key_code: KeyCode::Char('a'),
        modifiers: MOD_SHIFT,
        text: "a".into(),
    });
    assert!(
        terminal
            .handle_event(
                WidgetId::explicit("terminal-win32-input"),
                &event,
                LayoutRect::new(0.0, 0.0, 240.0, 125.0),
            )
            .handled
    );
    assert_recorded_input(&output, &mut Vec::new(), b"A");
    assert_no_more_input(terminal, output);
}
