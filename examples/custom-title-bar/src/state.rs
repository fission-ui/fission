use fission::prelude::*;

#[derive(Debug, Default)]
pub struct AppState {
    pub note: String,
    pub heading: String,
    pub embedded: bool,
    pub window_error: bool,
    pub(crate) pending_close: Option<PendingClose>,
    pub(crate) original_heading: String,
    pub(crate) original_note: String,
}
impl GlobalState for AppState {}

#[fission_action]
pub struct ControlWindow(pub WindowCommand);
#[fission_action]
pub struct WindowFailed;
impl AppState {
    pub fn edited(&self) -> bool {
        self.note != self.original_note || self.heading != self.original_heading
    }

    pub fn word_count(&self) -> usize {
        self.note.split_whitespace().count()
    }
}

pub fn control_window(
    state: &mut AppState,
    action: ControlWindow,
    cx: &mut ReducerContext<AppState>,
) {
    if action.0 == WindowCommand::Close && state.edited() {
        state.pending_close.get_or_insert(PendingClose::Button);
        return;
    }
    send_command(state, action.0, cx);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PendingClose {
    Button,
    Native(u64),
}

#[fission_action]
pub(crate) struct ConfirmClose(pub WindowCloseRequestDecision);

pub fn on_close_requested(
    state: &mut AppState,
    request: WindowCloseRequested,
    cx: &mut ReducerContext<AppState>,
) {
    // An OS request can arrive while the custom button's prompt is already
    // open. Keep one prompt, and resolve the native request that now owns it.
    state.pending_close = Some(PendingClose::Native(request.request_id));
    if !state.edited() {
        confirm_close(state, ConfirmClose(WindowCloseRequestDecision::Accept), cx);
    }
}

pub(crate) fn confirm_close(
    state: &mut AppState,
    action: ConfirmClose,
    cx: &mut ReducerContext<AppState>,
) {
    let command = match state.pending_close.take() {
        Some(PendingClose::Native(request_id)) => WindowCommand::ResolveCloseRequest {
            request_id,
            decision: action.0,
        },
        Some(PendingClose::Button) if action.0 == WindowCloseRequestDecision::Accept => {
            WindowCommand::Close
        }
        _ => return,
    };
    send_command(state, command, cx);
}

fn send_command(state: &mut AppState, command: WindowCommand, cx: &mut ReducerContext<AppState>) {
    state.window_error = false;
    let failure = cx.effects.bind(WindowFailed, reduce_with!(window_failed));
    cx.effects
        .capability(WINDOW_CONTROL, command)
        .on_err(failure)
        .dispatch();
}

fn window_failed(state: &mut AppState, _: WindowFailed, _: &mut ReducerContext<AppState>) {
    state.window_error = true;
}
