use crate::state::DocsState;
use fission::prelude::*;

fission_component! {
    pub Calculator<DocsState> {}
    view(_calculator, _state, cx) {} => SemanticsRegion(
        identifier: Some("site-tour-example".into()),
        child: Column(
            children: [
                SemanticsRegion(
                    identifier: Some("site-tour-quote".into()),
                    child: Column(
                        children: [
                            SemanticsRegion(
                                identifier: Some("site-tour-bar".into()),
                                child: Row(
                                    children: [
                                        SemanticsRegion(
                                            identifier: Some("site-tour-appmark".into()),
                                            child: Row(
                                                children: [
                                                    SemanticsRegion(
                                                        identifier: Some("site-tour-tiles".into()),
                                                        child: Some(Container::default().into()),
                                                    ),
                                                    Text("JAM Data Solutions"),
                                                ],
                                            ),
                                        ),
                                        SemanticsRegion(
                                            identifier: Some("site-tour-cap".into()),
                                            child: Text(cx.view.tr("tour.estimator")),
                                        ),
                                    ],
                                ),
                            ),
                            SemanticsRegion(
                                identifier: Some("site-tour-app".into()),
                                child: Column(
                                    children: [
                                        SemanticsRegion(
                                            identifier: Some("site-heading-3:estimate".into()),
                                            child: Text(cx.view.tr("tour.quote")),
                                        ),
                                        SemanticsRegion(
                                            identifier: Some("site-tour-byline".into()),
                                            child: Text(cx.view.tr("tour.base")),
                                        ),
                                        Quantity("pages", 4, key: "pages"),
                                        Quantity("screens", 3, key: "screens"),
                                    ],
                                ),
                            ),
                            SemanticsRegion(
                                identifier: Some("site-tour-amount".into()),
                                child: Row(
                                    children: [
                                        SemanticsRegion(
                                            identifier: Some("site-tour-total-label".into()),
                                            child: Text(cx.view.tr("tour.total")),
                                        ),
                                        SemanticsRegion(
                                            identifier: Some("site-anchor:total".into()),
                                            label: Some(cx.view.tr("tour.total")),
                                            child: Text("£1,020"),
                                        ),
                                    ],
                                ),
                            ),
                            SemanticsRegion(
                                identifier: Some("site-tour-hint".into()),
                                child: Row(
                                    children: [
                                        SemanticsRegion(
                                            identifier: Some("site-anchor:hint".into()),
                                            child: Text(cx.view.tr("tour.hint")),
                                        ),
                                        SemanticsRegion(
                                            identifier: Some("site-client-action:reset".into()),
                                            child: Text(cx.view.tr("tour.reset")),
                                        ),
                                    ],
                                ),
                            ),
                        ],
                    ),
                ),
                SemanticsRegion(
                    identifier: Some("site-anchor:caption".into()),
                    child: Some(
                        Link::to("JAM Data Solutions ↗", "https://jam-data-solutions.com/").into(),
                    ),
                ),
            ],
        ),
    )
}

fission_component! {
    Quantity<DocsState> {
        props {
            field: &'static str,
            initial: u32,
        }
    }

    view(row, _state, cx) {
        let field = row.field;
        let label = cx.view.tr(&format!("tour.{field}"));
        let rate = cx.view.tr(&format!("tour.{field}.rate"));
        let remove = cx.view.tr(&format!("tour.{field}.remove"));
        let add = cx.view.tr(&format!("tour.{field}.add"));
    } => SemanticsRegion(
        identifier: Some(format!("site-tour-item:{field}")),
        child: Row(
            children: [
                SemanticsRegion(
                    identifier: Some("site-tour-name".into()),
                    child: Column(
                        children: [
                            SemanticsRegion(
                                identifier: Some("site-tour-label".into()),
                                child: Text(label.clone()),
                            ),
                            SemanticsRegion(
                                identifier: Some("site-tour-rate".into()),
                                child: Text(rate),
                            ),
                        ],
                    ),
                ),
                SemanticsRegion(
                    identifier: Some("site-tour-stepper".into()),
                    child: Row(
                        children: [
                            SemanticsRegion(
                                identifier: Some(format!("site-client-action:count:{field}:-1")),
                                label: Some(remove),
                                child: Text("−"),
                            ),
                            SemanticsRegion(
                                identifier: Some(format!("site-anchor:{field}")),
                                label: Some(label),
                                child: Text(row.initial.to_string()),
                            ),
                            SemanticsRegion(
                                identifier: Some(format!("site-client-action:count:{field}:1")),
                                label: Some(add),
                                child: Text("+"),
                            ),
                        ],
                    ),
                ),
            ],
        ),
    )
}
