use crate::state::{add_project, AddProject, AppState, Status};
use fission::op::AlignItems;
use fission::prelude::*;

fission_component! {
    pub(crate) Composer<AppState> {
        compact: bool,
    }

    view(form, _state, cx) {
        let tokens = &cx.view.env().theme.tokens;
        let create = cx.build.bind(AddProject, reduce!(add_project));
    } => if form.compact {
        Column(
            gap: tokens.spacing.s,
            children: [
                ProjectName(create.clone()),
                CreateProject(create, form.compact),
            ],
        )
    } else {
        Row(
            gap: tokens.spacing.m,
            align_items: AlignItems::Center,
            children: [
                Container(ProjectName(create.clone())).flex_grow(1.0),
                CreateProject(create, form.compact),
            ],
        )
    }
}

fission_component! {
    ProjectName<AppState> {
        create: ActionEnvelope,
    }

    view(input, state, cx) {} => TextInput(
        key: "project.name",
        size: fission::theme::ComponentSize::Xl,
        height: 48.0,
        placeholder: Some(cx.view.tr("projects.name").into()),
        semantics_identifier: "projects.name".to_string(),
        bind: state.draft,
        enabled: state.status == Status::Ready,
        on_submit: input.create.clone(),
    )
}

fission_component! {
    CreateProject<AppState> {
        create: ActionEnvelope,
        compact: bool,
    }

    view(button, state, cx) {} => Button(
        child: Text(cx.view.tr("projects.create")),
        size: fission::theme::ComponentSize::Xl,
        height: 48.0,
        width_length: button.compact.then_some(Length::percent(100.0)),
        on_press: button.create.clone(),
        disabled: !state.can_create(),
    )
        .semantics_identifier("projects.create")
}
