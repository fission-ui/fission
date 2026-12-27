use crate::{model::*, storefront_env};
use fission::op::FlexWrap;
use fission::prelude::*;
use fission::site::{
    run_browser_island, BrowserIslandApp, BrowserIslandBinding, BrowserIslandDomCommand as Dom,
    BrowserIslandEvent, BROWSER_ISLAND_DOM,
};
use serde::{Deserialize, Serialize};

const REVIEW: &str = "purchase-quote";
const PROVIDER: &str = "purchase-provider";
const QUANTITY: &str = "purchase-quantity";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct PurchaseSeed {
    pub(crate) quantity: u32,
    pub(crate) delivery: Delivery,
    pub(crate) quote: Option<Quote>,
    pub(crate) failed: bool,
}

impl Default for PurchaseSeed {
    fn default() -> Self {
        Self {
            quantity: 1,
            delivery: Delivery::Pickup,
            quote: None,
            failed: false,
        }
    }
}

#[derive(Debug)]
struct PurchaseState {
    quantity: String,
    delivery: Delivery,
    invoice: bool,
    company: String,
    pending: Option<u64>,
    quote: Option<Quote>,
    push_history: bool,
    failed: bool,
    provider_ready: bool,
}

impl GlobalState for PurchaseState {}

impl From<PurchaseSeed> for PurchaseState {
    fn from(seed: PurchaseSeed) -> Self {
        Self {
            quantity: seed.quantity.to_string(),
            delivery: seed.delivery,
            invoice: false,
            company: String::new(),
            pending: None,
            quote: seed.quote,
            push_history: false,
            failed: seed.failed,
            provider_ready: false,
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
enum PurchaseAction {
    Started,
    Quantity,
    Company,
    Invoice,
    Select(Delivery),
    Request,
    Cancel,
    Edit,
    Loaded,
    Failed,
}

impl Action for PurchaseAction {
    fn static_id() -> ActionId {
        ActionId::from_name("example.storefront.purchase")
    }
}

fn command(ctx: &mut ReducerContext<PurchaseState>, command: Dom) {
    ctx.effects
        .capability(BROWSER_ISLAND_DOM, command)
        .dispatch();
}

fn notify_provider(quote: &Quote, ctx: &mut ReducerContext<PurchaseState>) {
    command(
        ctx,
        Dom::NotifyHost {
            target: PROVIDER.into(),
            topic: "quote:ready".into(),
            detail: serde_json::json!({ "total_minor": quote.total_minor }),
        },
    );
}

fn clear_quote(state: &mut PurchaseState, ctx: &mut ReducerContext<PurchaseState>) {
    if let Some(id) = state.pending.take() {
        ctx.effects.cancel(id);
    }
    state.failed = false;
    state.quote = None;
    state.provider_ready = false;
}

fn request_quote(
    state: &mut PurchaseState,
    ctx: &mut ReducerContext<PurchaseState>,
    push_history: bool,
) {
    clear_quote(state, ctx);
    let Some(quantity) = state
        .quantity
        .parse()
        .ok()
        .filter(|qty| (1..=INVENTORY).contains(qty))
    else {
        state.failed = true;
        command(
            ctx,
            Dom::Focus {
                target: QUANTITY.into(),
            },
        );
        return;
    };
    state.push_history = push_history;
    state.pending = Some(
        ctx.effects
            .app(
                QUOTE,
                QuoteRequest {
                    quantity,
                    delivery: state.delivery,
                },
            )
            .on_ok(PurchaseAction::Loaded.into())
            .on_err(PurchaseAction::Failed.into())
            .req_id(),
    );
}

fn on_purchase(
    state: &mut PurchaseState,
    action: PurchaseAction,
    ctx: &mut ReducerContext<PurchaseState>,
) {
    match action {
        PurchaseAction::Started => {
            if let Some(quote) = &state.quote {
                notify_provider(quote, ctx);
            }
        }
        PurchaseAction::Request => request_quote(state, ctx, true),
        PurchaseAction::Cancel => clear_quote(state, ctx),
        PurchaseAction::Edit => {
            clear_quote(state, ctx);
            command(
                ctx,
                Dom::History {
                    url: format!("{PATH}#buy-now"),
                    replace: false,
                },
            );
            command(
                ctx,
                Dom::Focus {
                    target: QUANTITY.into(),
                },
            );
        }
        PurchaseAction::Select(delivery) => {
            if delivery != state.delivery {
                clear_quote(state, ctx);
                state.delivery = delivery;
            }
        }
        PurchaseAction::Invoice => state.invoice = !state.invoice,
        PurchaseAction::Quantity | PurchaseAction::Company => {
            if let Some(change) = ctx.input.text_change() {
                let text = &change.new_text;
                if matches!(action, PurchaseAction::Quantity) {
                    let text = text.to_string();
                    clear_quote(state, ctx);
                    state.quantity = text;
                } else {
                    state.company = text.to_string();
                }
            }
        }
        PurchaseAction::Loaded => {
            if let Some(quote) = ctx.input.job_ok(QUOTE) {
                state.pending = None;
                if state.push_history {
                    command(
                        ctx,
                        Dom::History {
                            url: review_url(&quote.request),
                            replace: false,
                        },
                    );
                }
                notify_provider(&quote, ctx);
                state.quote = Some(quote);
                command(
                    ctx,
                    Dom::Reveal {
                        target: REVIEW.into(),
                        nearest: false,
                    },
                );
                command(
                    ctx,
                    Dom::Focus {
                        target: REVIEW.into(),
                    },
                );
            }
        }
        PurchaseAction::Failed => {
            state.pending = None;
            state.failed = true;
            command(
                ctx,
                Dom::Focus {
                    target: "purchase-error".into(),
                },
            );
        }
    }
}

fn on_browser_event(
    state: &mut PurchaseState,
    event: BrowserIslandEvent,
    ctx: &mut ReducerContext<PurchaseState>,
) {
    if let BrowserIslandEvent::HostMessage { target, topic, .. } = &event {
        if target == PROVIDER && topic == "quote:accepted" && state.quote.is_some() {
            state.provider_ready = true;
        }
        return;
    }
    let BrowserIslandEvent::History { path, query, .. } = event else {
        return;
    };
    if path != PATH {
        return;
    }
    clear_quote(state, ctx);
    let mut review = false;
    for pair in query.trim_start_matches('?').split('&') {
        match pair.split_once('=') {
            Some(("step", "review")) => review = true,
            Some(("quantity", amount)) if amount.parse::<u32>().is_ok() => {
                state.quantity = amount.to_owned()
            }
            Some(("delivery", "courier")) => state.delivery = Delivery::Courier,
            Some(("delivery", "pickup")) => state.delivery = Delivery::Pickup,
            _ => {}
        }
    }
    if review {
        request_quote(state, ctx, false);
    }
}

fn review_url(request: &QuoteRequest) -> String {
    let delivery = if request.delivery == Delivery::Courier {
        "courier"
    } else {
        "pickup"
    };
    format!(
        "{PATH}?step=review&quantity={}&delivery={delivery}#buy-now",
        request.quantity
    )
}

#[derive(Clone)]
struct Purchase;

impl From<Purchase> for Widget {
    fn from(_: Purchase) -> Self {
        let (_, view) = fission::build::current::<PurchaseState>();
        let state = view.state();
        let env = view.env();
        let gap = Some(env.theme.tokens.spacing.m);
        let mut children = Vec::new();
        if let Some(quote) = &state.quote {
            children.extend([
                quote_summary(quote, env),
                SemanticsRegion::new(Spacer::default())
                    .id(WidgetId::explicit(PROVIDER))
                    .identifier(PROVIDER)
                    .into(),
                control(env, "purchase.edit", "purchase-edit", PurchaseAction::Edit),
            ]);
            if state.provider_ready {
                children.push(
                    Text::new(env.tr("purchase.provider"))
                        .semantics_identifier("purchase-provider-ready")
                        .into(),
                );
            }
        } else {
            children.extend([
                TextInput {
                    id: Some(WidgetId::explicit(QUANTITY)),
                    label: Some(env.tr("purchase.quantity").into()),
                    value: state.quantity.clone(),
                    on_input: Some(PurchaseAction::Quantity.into()),
                    ..Default::default()
                }
                .semantics_identifier(QUANTITY)
                .into(),
                Text::new(env.tr("purchase.delivery")).into(),
                Row {
                    gap,
                    wrap: FlexWrap::Wrap,
                    children: vec![
                        delivery_button(
                            state.delivery,
                            Delivery::Pickup,
                            env,
                            "purchase.pickup",
                            "purchase-pickup",
                        ),
                        delivery_button(
                            state.delivery,
                            Delivery::Courier,
                            env,
                            "purchase.courier",
                            "purchase-courier",
                        ),
                    ],
                    ..Default::default()
                }
                .into(),
                Checkbox {
                    checked: state.invoice,
                    on_toggle: Some(PurchaseAction::Invoice.into()),
                    label: Some(env.tr("purchase.invoice").into()),
                    ..Default::default()
                }
                .semantics_identifier("purchase-invoice")
                .into(),
            ]);
            if state.invoice {
                children.push(
                    TextInput {
                        id: Some(WidgetId::explicit("purchase-company")),
                        label: Some(env.tr("purchase.company").into()),
                        value: state.company.clone(),
                        on_input: Some(PurchaseAction::Company.into()),
                        ..Default::default()
                    }
                    .semantics_identifier("purchase-company")
                    .into(),
                );
            }
            if state.pending.is_some() {
                children.extend([
                    SemanticsRegion::new(Text::new(env.tr("purchase.loading")))
                        .role(Role::Status)
                        .identifier("purchase-pending")
                        .into(),
                    control(
                        env,
                        "purchase.cancel",
                        "purchase-cancel",
                        PurchaseAction::Cancel,
                    ),
                ]);
            } else {
                children.push(control(
                    env,
                    "purchase.review",
                    "purchase-review",
                    PurchaseAction::Request,
                ));
            }
            if state.failed {
                children.push(
                    SemanticsRegion::new(Text::new(env.tr("purchase.error")))
                        .role(Role::Alert)
                        .identifier("purchase-error")
                        .site_style(feedback_style()),
                );
            }
        }
        Column {
            children,
            gap,
            ..Default::default()
        }
        .into()
    }
}

fn delivery_button(current: Delivery, value: Delivery, env: &Env, label: &str, id: &str) -> Widget {
    let label = match value {
        Delivery::Courier => format!("{} +{}", env.tr(label), amount(COURIER_FEE)),
        Delivery::Pickup => env.tr(label),
    };
    Button {
        id: Some(WidgetId::explicit(id)),
        child: Some(Text::new(label.clone()).into()),
        semantics: Some(Semantics {
            role: Role::Button,
            label: Some(label),
            current_item: (current == value).then_some(fission::core::CurrentItem::True),
            ..Default::default()
        }),
        variant: if current == value {
            ButtonVariant::Filled
        } else {
            ButtonVariant::Outline
        },
        on_press: Some(PurchaseAction::Select(value).into()),
        size: fission::theme::ComponentSize::Lg,
        ..Default::default()
    }
    .semantics_identifier(id)
    .into()
}

fn control(env: &Env, label: &str, id: &str, action: PurchaseAction) -> Widget {
    Button {
        id: Some(WidgetId::explicit(id)),
        child: Some(Text::new(env.tr(label)).into()),
        on_press: Some(action.into()),
        size: fission::theme::ComponentSize::Lg,
        width_length: Some(Length::percent(100.0)),
        ..Default::default()
    }
    .semantics_identifier(id)
    .into()
}

fn feedback_style() -> SiteStyle {
    SiteStyle {
        focus_outline_offset: Some(Length::rem(0.25)),
        ..Default::default()
    }
}

pub(crate) fn quote_summary(quote: &Quote, env: &Env) -> Widget {
    SemanticsRegion::new(Text::new(format!(
        "{}: {}",
        env.tr("purchase.total"),
        amount(quote.total_minor),
    )))
    .identifier(REVIEW)
    .role(Role::Status)
    .site_style(feedback_style())
}

pub fn purchase_entry(input: &str) -> String {
    run_browser_island(PURCHASE_ID, input, || {
        BrowserIslandApp::new(
            PURCHASE_ID,
            PURCHASE_ID,
            PurchaseState::from(seed::<PurchaseSeed>(input).unwrap_or_default()),
            Purchase,
        )
        .with_env(storefront_env())
        .with_startup_action(PurchaseAction::Started)
        .preserve_browser_host(PROVIDER)
        .with_browser_events([
            BrowserIslandBinding::History,
            BrowserIslandBinding::HostMessage {
                target: PROVIDER.into(),
                topic: "quote:accepted".into(),
            },
        ])
        .with_reducers(|registry| {
            registry.register::<PurchaseAction, _>(reduce_with!(on_purchase));
            registry.register::<BrowserIslandEvent, _>(reduce_with!(on_browser_event));
        })
        .with_async(|registry| {
            registry.register_job(QUOTE, |request, ctx| async move {
                request_json("/demo/quote", Some(request), ctx).await
            })
        })
    })
}
