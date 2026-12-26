use crate::blog::BlogPost;
use crate::navigation;
use crate::state::DocsState;
use fission::prelude::*;

const SURVEY_RESULTS: u32 = 38;

#[derive(Clone, Debug, PartialEq, Eq)]
struct SurveyRow {
    count: u32,
    description: String,
}

impl SurveyRow {
    fn percent(&self) -> f32 {
        (self.count as f32 * 10_000.0 / SURVEY_RESULTS as f32).round() / 100.0
    }
}

// Keep the post readable as ordinary Markdown. Only its survey list is
// presented as a chart, and an unrecognised block remains ordinary prose.
fn survey_rows(block: &str) -> Option<Vec<SurveyRow>> {
    let rows = block
        .lines()
        .map(|line| {
            let (number, description) = line.strip_prefix("- **")?.split_once("** ")?;
            let count = number.parse().ok()?;
            (count <= SURVEY_RESULTS && !description.trim().is_empty()).then(|| SurveyRow {
                count,
                description: description.to_owned(),
            })
        })
        .collect::<Option<Vec<_>>>()?;
    (!rows.is_empty()).then_some(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chart_uses_the_survey_subset_with_both_answers() {
        let post = include_str!("../../content/blog/2026-12-13-rust-gui-wrap-2026.mdx");
        let mut charts = post.split("\n\n").filter_map(survey_rows);
        let chart = charts.next().expect("chart in the Wrap article");
        assert!(charts.next().is_none());
        let bars = chart
            .iter()
            .map(|row| (row.count, row.percent()))
            .collect::<Vec<_>>();
        assert_eq!(bars, [(24, 63.16), (19, 50.0), (16, 42.11), (12, 31.58)]);
    }

    #[test]
    fn ordinary_or_incomplete_lists_stay_markdown() {
        for block in ["", "- Plain list", "- **39** too many", "- **5** a\n- b"] {
            assert!(survey_rows(block).is_none());
        }
    }
}

fission_component! {
    pub WrapPage<DocsState> {
        props {
            post: BlogPost,
        }
    }

    view(page, _state, _cx) {
        let mut story = page.post.markdown.split("\n## ");
        let introduction = story.next().unwrap_or_default().trim();
        let chapters = story.collect::<Vec<_>>();
    } => SemanticsRegion(
        identifier: Some("site-anchor:wrap-2026".to_string()),
        child: Column(
            children: [
                WrapHeader(page.post.title.clone(), page.post.description.clone()),
                SemanticsRegion(
                    identifier: Some("site-main".to_string()),
                    child: SemanticsRegion(
                        identifier: Some("site-anchor:story".to_string()),
                        child: Column(
                            children: [
                                SemanticsRegion(
                                    identifier: Some("site-section:introduction".to_string()),
                                    child: Some(MarkdownContent::new(introduction).into()),
                                ),
                                for (index, chapter) in chapters.iter().enumerate() {
                                    WrapChapter(
                                        chapter.to_string(),
                                        index + 1,
                                        chapters.len(),
                                        key: chapter.lines().next().unwrap_or_default().to_string(),
                                    )
                                },
                            ],
                        ),
                    ),
                ),
                SemanticsRegion(
                    identifier: Some("site-footer".to_string()),
                    child: SemanticsRegion(
                        identifier: Some("site-wrap-frame".to_string()),
                        child: Some(
                            Link::to("← Build a quote calculator with Fission", navigation::HOME).into(),
                        ),
                    ),
                ),
            ],
        ),
    )
}

fission_component! {
    WrapHeader<DocsState> {
        props {
            title: String,
            description: String,
        }
    }

    view(header, _state, cx) {
        let (subject, edition) = header
            .title
            .split_at(header.title.find("Wrap ").unwrap_or(header.title.len()));
        let heading = RichText::new(vec![RichTextRun::new(subject), RichTextRun::new(edition)]);
    } => SemanticsRegion(
        identifier: Some("site-header".to_string()),
        child: Column(
            children: [
                SemanticsRegion(
                    identifier: Some("site-navigation".to_string()),
                    child: Row(
                        children: [
                            SemanticsRegion(
                                label: Some("Fission home".to_string()),
                                child: Text(cx.view.tr("site.brand")),
                            )
                                .hyperlink(Hyperlink::new(navigation::HOME)),
                            Link::to("← Build the calculator", navigation::HOME),
                        ],
                    ),
                ),
                SemanticsRegion(
                    identifier: Some("site-wrap-hero".to_string()),
                    child: Row(
                        children: [
                            Column(
                                children: [
                                    SemanticsRegion(
                                        identifier: Some("site-wrap-eyebrow".to_string()),
                                        child: Text("Fission · Year in review"),
                                    ),
                                    SemanticsRegion(
                                        identifier: Some(
                                            "site-heading-1:rust-gui-wrap-2026".to_string(),
                                        ),
                                        child: Some(heading.into()),
                                    ),
                                    SemanticsRegion(
                                        identifier: Some("site-wrap-deck".to_string()),
                                        child: Text(header.description.clone()),
                                    ),
                                    Link::to("Read the story ↓", "#story"),
                                ],
                            ),
                            SemanticsRegion(
                                identifier: Some("site-wrap-number".to_string()),
                                child: Column(
                                    children: [
                                        Text("54"),
                                        Text("projects in the 2026 survey"),
                                    ],
                                ),
                            ),
                        ],
                    ),
                ),
            ],
        ),
    )
}

fission_component! {
    WrapChapter<DocsState> {
        props {
            markdown: String,
            number: usize,
            total: usize,
        }
    }

    view(chapter, _state, _cx) {
        let (heading, body) = chapter
            .markdown
            .split_once('\n')
            .unwrap_or((&chapter.markdown, ""));
        let index = format!("{:02} / {:02}", chapter.number, chapter.total);
    } => SemanticsRegion(
        identifier: Some(format!("site-section:chapter-{}", chapter.number)),
        child: Column(
            children: [
                SemanticsRegion(
                    identifier: Some("site-wrap-index".to_string()),
                    child: Text(index),
                ),
                SemanticsRegion(
                    identifier: Some(format!("site-heading-2:wrap-{}", chapter.number)),
                    child: Text(heading.to_string()),
                ),
                for block in body.trim().split("\n\n") {
                    Column(
                        key: block,
                        children: [
                            if let Some(rows) = survey_rows(block) {
                                SurveyChart(rows)
                            } else {
                                SemanticsRegion(
                                    identifier: Some("site-wrap-paragraph".to_string()),
                                    child: Some(MarkdownContent::new(block).into()),
                                )
                            },
                        ],
                    )
                },
            ],
        ),
    )
}

fission_component! {
    SurveyChart<DocsState> {
        props {
            rows: Vec<SurveyRow>,
        }
    }

    view(chart, _state, _cx) {
        let caption = format!("Out of {SURVEY_RESULTS} projects with results in both columns");
        let summary = chart
            .rows
            .iter()
            .map(|row| format!("{} {}", row.count, row.description))
            .collect::<Vec<_>>()
            .join(" ");
    } => SemanticsRegion(
        identifier: Some("wrap-tally".to_string()),
        role: Role::Image,
        label: Some(format!("{caption}: {summary}")),
        child: Column(
            children: [
                Text(caption),
                for row in &chart.rows {
                    Row(
                        key: row.description.clone(),
                        children: [
                            Text(row.count.to_string()),
                            Column(
                                children: [
                                    Text(row.description.clone()),
                                    SemanticsRegion(
                                        identifier: Some("wrap-meter".to_string()),
                                        role: Role::Group,
                                        label: Some(format!("{:.2}%", row.percent())),
                                        child: Some(Container::default()
                                            .width_length(Length::percent(row.percent()))
                                            .into()),
                                    ),
                                ],
                            ),
                        ],
                    )
                },
            ],
        ),
    )
}
