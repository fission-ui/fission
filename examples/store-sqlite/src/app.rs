use crate::composer::Composer;
use crate::project_row::ProjectRow;
use crate::state::*;
use fission::op::{AlignItems, FlexWrap};
use fission::prelude::*;

const MAX_WIDTH: f32 = 680.0;

fission_component! {
    pub Projects<AppState>
    view(_app, state, cx) {
        let tokens = &cx.view.env().theme.tokens;
        let typography = &tokens.typography;
        let compact = cx.view.viewport_size().width < 520.0;
        let inset = if compact {
            tokens.spacing.m
        } else {
            tokens.spacing.xl
        };
        let retry = cx.build.bind(PrepareDatabase, reduce!(prepare_database));
        cx.build.register::<LoadProjects, _>(reduce!(load_projects));
        cx.build
            .register::<ProjectsLoaded, _>(reduce!(projects_loaded));
        cx.build
            .register::<DatabaseFailed, _>(reduce!(database_failed));
    } => Container(
        Scroll(
            direction: FlexDirection::Column,
            child: Align(
                Container(
                    Column(
                        gap: tokens.spacing.l,
                        children: [
                            Row(
                                gap: tokens.spacing.s,
                                align_items: AlignItems::Center,
                                wrap: FlexWrap::Wrap,
                                children: [
                                    Icon::svg(material::file::folder::outlined())
                                        .size(typography.heading1_size)
                                        .color(tokens.colors.primary),
                                    Text(cx.view.tr("projects.title"))
                                        .family(typography.font_family_serif.clone())
                                        .size(if compact {
                                            typography.heading2_size
                                        } else {
                                            typography.heading1_size
                                        })
                                        .weight(typography.font_weight_bold),
                                    Spacer(flex_grow: 1.0),
                                    if state.status == Status::Ready {
                                        Row(
                                            gap: tokens.spacing.xs,
                                            align_items: AlignItems::Center,
                                            children: [
                                                Icon::svg(material::navigation::check::regular()).color(tokens.colors.success),
                                                Text(cx.view.tr("projects.ready"))
                                                    .size(typography.font_size_sm),
                                            ],
                                        )
                                    },
                                ],
                            ),
                            Composer(compact),
                            if let Status::Failed(reason) = &state.status {
                                Column(
                                    gap: tokens.spacing.s,
                                    children: [
                                        Text(cx.view.tr("projects.failed"))
                                            .color(tokens.colors.error),
                                        Text(reason.clone()).color(tokens.colors.text_secondary),
                                        Button(
                                            child: Text(cx.view.tr("projects.retry")),
                                            on_press: retry,
                                        ),
                                    ],
                                )
                            } else if state.status != Status::Ready {
                                Row(
                                    gap: tokens.spacing.s,
                                    align_items: AlignItems::Center,
                                    children: [
                                        Spinner(
                                            id: WidgetId::explicit("projects.busy"),
                                            label: None,
                                            color: None,
                                            motion: SpinnerMotion::Default,
                                        ),
                                        Text(cx.view.tr(if state.status == Status::Saving {
                                            "projects.saving"
                                        } else {
                                            "projects.loading"
                                        })),
                                    ],
                                )
                            }
                            if !state.projects.is_empty() {
                                Column(
                                    children: [
                                        Container(
                                            Text(cx.view.tr("projects.recent"))
                                                .size(typography.label_large_size)
                                                .weight(typography.font_weight_bold),
                                        )
                                            .padding([0.0, 0.0, tokens.spacing.s, tokens.spacing.s])
                                            .border_bottom(tokens.colors.border, 1.0),
                                        for project in &state.projects {
                                            ProjectRow(
                                                project.id,
                                                project.name.clone(),
                                                key: project.id,
                                            )
                                        },
                                    ],
                                )
                            } else if state.status == Status::Ready {
                                Text(cx.view.tr("projects.empty"))
                                    .color(tokens.colors.text_secondary)
                            },
                        ],
                    ),
                )
                    .width_length(Length::percent(100.0))
                    .max_width(MAX_WIDTH),
            )
                .vertical(fission::op::BoxAlignment::Start),
        ),
    )
        .width_length(Length::percent(100.0))
        .height_length(Length::percent(100.0))
        .padding_all(inset)
        .bg(tokens.colors.background)
}
