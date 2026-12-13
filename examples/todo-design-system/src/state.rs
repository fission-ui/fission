//! The todo list's state and the reducers that change it.

use fission::prelude::*;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TaskTitle {
    Suggested(&'static str),
    Written(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TodoItem {
    pub(crate) id: usize,
    pub(crate) title: TaskTitle,
    pub(crate) done: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TodoState {
    next_id: usize,
    pub(crate) draft: String,
    pub(crate) items: Vec<TodoItem>,
    pub(crate) theme_mode: DesignMode,
}

impl Default for TodoState {
    fn default() -> Self {
        let items = [
            ("todo.task.coffee", false),
            ("todo.task.ticket", false),
            ("todo.task.sketches", false),
            ("todo.task.basil", true),
        ]
        .into_iter()
        .enumerate()
        .map(|(index, (title, done))| TodoItem {
            id: index + 1,
            title: TaskTitle::Suggested(title),
            done,
        })
        .collect::<Vec<_>>();
        Self {
            next_id: items.len() + 1,
            draft: String::new(),
            items,
            theme_mode: DesignMode::Light,
        }
    }
}

impl GlobalState for TodoState {}

impl TodoState {
    pub(crate) fn completed_count(&self) -> usize {
        self.items.iter().filter(|item| item.done).count()
    }

    /// Adds the draft as a task, without surrounding whitespace. A blank draft
    /// adds nothing.
    pub(crate) fn add_draft(&mut self) {
        let title = self.draft.trim();
        if title.is_empty() {
            return;
        }
        self.items.push(TodoItem {
            id: self.next_id,
            title: TaskTitle::Written(title.to_string()),
            done: false,
        });
        self.next_id += 1;
        self.draft.clear();
    }

    pub(crate) fn toggle(&mut self, id: usize) {
        if let Some(item) = self.items.iter_mut().find(|item| item.id == id) {
            item.done = !item.done;
        }
    }

    pub(crate) fn clear_completed(&mut self) {
        self.items.retain(|item| !item.done);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adding_trims_the_draft_and_clears_it() {
        let mut state = TodoState::default();
        let before = state.items.len();
        state.draft = "  Write docs  ".into();
        state.add_draft();
        assert_eq!(state.items.len(), before + 1);
        assert_eq!(
            state.items.last().map(|item| &item.title),
            Some(&TaskTitle::Written("Write docs".into()))
        );
        assert!(state.draft.is_empty());
    }

    #[test]
    fn a_blank_draft_adds_nothing() {
        let mut state = TodoState::default();
        let before = state.items.clone();
        state.draft = "   ".into();
        state.add_draft();
        assert_eq!(state.items, before);
    }

    #[test]
    fn new_tasks_get_ids_no_existing_task_uses() {
        let mut state = TodoState {
            draft: "One more".into(),
            ..TodoState::default()
        };
        state.add_draft();
        let mut ids: Vec<usize> = state.items.iter().map(|item| item.id).collect();
        ids.dedup();
        assert_eq!(ids.len(), state.items.len());
    }

    #[test]
    fn toggling_then_clearing_removes_only_completed_tasks() {
        let mut state = TodoState::default();
        let second = state.items[1].id;
        state.toggle(second);
        state.clear_completed();
        assert_eq!(state.completed_count(), 0);
        assert_eq!(state.items.len(), 2);
        assert_eq!(state.items[1].id, 3);
    }
}
