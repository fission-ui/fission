use crate::transaction;
use fission::prelude::*;
use fission::sql::SqlRows;

#[derive(Debug, PartialEq)]
pub(crate) struct Project {
    pub id: i64,
    pub name: String,
}

#[derive(Debug, Default, PartialEq)]
pub(crate) enum Status {
    #[default]
    Loading,
    Ready,
    Saving,
    Failed(String),
}

#[derive(Debug, Default)]
pub struct AppState {
    pub(crate) projects: Vec<Project>,
    pub(crate) draft: String,
    pub(crate) status: Status,
}

impl GlobalState for AppState {}

impl AppState {
    pub(crate) fn can_create(&self) -> bool {
        self.status == Status::Ready && !self.draft.trim().is_empty()
    }
}

#[fission_reducer(PrepareDatabase)]
pub fn prepare_database(state: &mut AppState, ctx: &mut ReducerContext<AppState>) {
    state.status = Status::Loading;
    ctx.effects
        .sql()
        .migrate(transaction::schema())
        .on_ok(ActionEnvelope::from(LoadProjects))
        .on_err(ActionEnvelope::from(DatabaseFailed));
}

#[fission_reducer(AddProject)]
pub(crate) fn add_project(state: &mut AppState, ctx: &mut ReducerContext<AppState>) {
    if !state.can_create() {
        return;
    }
    state.status = Status::Saving;
    ctx.effects
        .sql()
        .transaction(transaction::create(state.draft.trim()))
        .on_ok(ActionEnvelope::from(LoadProjects))
        .on_err(ActionEnvelope::from(DatabaseFailed));
}

#[fission_reducer(LoadProjects)]
pub(crate) fn load_projects(state: &mut AppState, ctx: &mut ReducerContext<AppState>) {
    // Clear only once the write committed. If the read fails afterwards,
    // retrying the load must never submit the same project a second time.
    if state.status == Status::Saving {
        state.draft.clear();
    }
    state.status = Status::Loading;
    ctx.effects
        .sql()
        .query(transaction::recent())
        .on_ok(ActionEnvelope::from(ProjectsLoaded))
        .on_err(ActionEnvelope::from(DatabaseFailed));
}

pub(crate) fn decode(rows: &SqlRows) -> Option<Vec<Project>> {
    rows.rows
        .iter()
        .map(|row| {
            Some(Project {
                id: row.get::<i64>("id").ok()?,
                name: row.get::<String>("name").ok()?,
            })
        })
        .collect()
}

#[fission_reducer(ProjectsLoaded)]
pub(crate) fn projects_loaded(state: &mut AppState, ctx: &mut ReducerContext<AppState>) {
    match ctx.input.sql_rows().as_ref().and_then(decode) {
        Some(projects) => {
            state.projects = projects;
            state.status = Status::Ready;
        }
        None => state.status = Status::Failed(String::new()),
    }
}

#[fission_reducer(DatabaseFailed)]
pub(crate) fn database_failed(state: &mut AppState, ctx: &mut ReducerContext<AppState>) {
    state.status = Status::Failed(ctx.input.sql_error().map(|e| e.message).unwrap_or_default());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_keyboard_and_button_submission_require_a_named_project_and_an_idle_store() {
        let mut state = AppState {
            draft: "New project".into(),
            ..AppState::default()
        };
        assert!(!state.can_create());
        state.status = Status::Ready;
        assert!(state.can_create());
        state.status = Status::Saving;
        assert!(!state.can_create());
        state.status = Status::Failed("database unavailable".into());
        assert!(!state.can_create());
        state.status = Status::Ready;
        state.draft = "  ".into();
        assert!(!state.can_create());
    }
}
