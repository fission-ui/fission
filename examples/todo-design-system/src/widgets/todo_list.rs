use super::{EmptyState, TodoRow};
use crate::state::{TaskTitle, TodoState};
use fission::prelude::*;

fission_component! {
    pub(super) TodoList<TodoState>
    |_list, state, cx| {
        let rows = state
            .items
            .iter()
            .map(|item| {
                let title = match &item.title {
                    TaskTitle::Suggested(key) => cx.view.tr(key),
                    TaskTitle::Written(text) => text.clone(),
                };
                (item.id, title, item.done)
            })
            .collect::<Vec<_>>();
    } => if state.items.is_empty() {
        EmptyState()
    } else {
        SemanticsRegion(
            role: Role::Group,
            label: cx.view.tr("todo.list.label"),
            identifier: "todo.list".to_string(),
            child: Column(
                children: [
                    for row in &rows {
                        TodoRow(row.0, row.1.clone(), row.2, key: row.0)
                    },
                ],
            ),
        )
    }
}
