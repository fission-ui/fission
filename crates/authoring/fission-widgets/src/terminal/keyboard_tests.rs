use super::*;
use fission_core::event::MOD_SHIFT;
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
        DEFAULT_PADDING_X,
        DEFAULT_PADDING_Y,
        false,
    );
    (render_node, output)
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
