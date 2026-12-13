use fission::prelude::*;

#[derive(Debug, Default)]
pub struct AppState {
    pub note: String,
    pub heading: String,
    pub embedded: bool,
    pub window_error: bool,
}
impl GlobalState for AppState {}

#[fission_action]
pub struct ControlWindow(pub WindowCommand);
#[fission_action]
pub struct WindowFailed;
impl AppState {
    pub fn word_count(&self) -> usize {
        self.note.split_whitespace().count()
    }
}

pub fn control_window(
    state: &mut AppState,
    action: ControlWindow,
    cx: &mut ReducerContext<AppState>,
) {
    state.window_error = false;
    let failure = cx.effects.bind(WindowFailed, reduce_with!(window_failed));
    cx.effects
        .capability(WINDOW_CONTROL, action.0)
        .on_err(failure)
        .dispatch();
}

fn window_failed(state: &mut AppState, _: WindowFailed, _: &mut ReducerContext<AppState>) {
    state.window_error = true;
}
