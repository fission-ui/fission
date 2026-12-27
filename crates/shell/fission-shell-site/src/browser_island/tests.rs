use super::*;
use fission_core::op::Color;
use fission_core::ui::{SemanticsRegion, Slider, TextInput};
use fission_core::{
    reduce, reduce_with, Action, ActionInput, ActionScope, ActionScopeId, Button,
    ClipboardWriteTextRequest, Column, ReducerContext, StateField, Text,
};
use fission_ir::{semantics::TextInputType, Role};

#[test]
fn async_configuration_keeps_earlier_registrations() {
    let _app = BrowserIslandApp::controller("form", "contact", ())
        .with_async(|registry| {
            registry.register_operation_capability(WRITE_CLIPBOARD_TEXT, |_, _| async { Ok(()) });
        })
        .with_async(|registry| {
            assert!(registry.has_operation_capability(WRITE_CLIPBOARD_TEXT));
        });
}

#[test]
fn drop_subscriptions_require_a_stream_host_and_reject_json_handles() {
    let binding = BrowserIslandBinding::FilesDropped {
        target: "upload".into(),
    };
    let mut app = BrowserIslandApp::controller("uploader", "drop-region", ())
        .with_browser_events([binding.clone()]);
    assert!(app
        .handle(r#"{"type":"boot"}"#)
        .unwrap_err()
        .to_string()
        .contains("with_async"));
    let event = BrowserIslandEvent::FilesDropped {
        target: "upload".into(),
        files: vec![fission_core::PickedFile::default()],
    };
    assert!(!binding.accepts(&event));
    let mut app = app.with_async(|_| {});
    app.handle(r#"{"type":"boot"}"#).unwrap();
    assert_eq!(
        app.handle(&json!({"type":"browser_event","event":event}).to_string())
            .unwrap(),
        empty_bridge_output()
    );
    assert!(!app.receive_drop(&json!({"target":"unknown"})).unwrap());
}

#[test]
fn duplicate_identities_report_a_bridge_error_without_a_dom_replacement() {
    let output = run_browser_island("duplicate-identity-test", r#"{"type":"boot"}"#, || {
        let duplicate = WidgetId::explicit("island.duplicate");
        let widget: Widget = Column {
            children: vec![
                Text {
                    id: Some(duplicate),
                    ..Text::new("First")
                }
                .into(),
                Text {
                    id: Some(duplicate),
                    ..Text::new("Second")
                }
                .into(),
            ],
            ..Default::default()
        }
        .into();
        BrowserIslandApp::new("duplicate-identity-test", "duplicate-mount", (), widget)
    });
    let output: Value = serde_json::from_str(&output).unwrap();
    let messages = output["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0]["type"], "error");
    assert!(messages[0]["message"]
        .as_str()
        .unwrap()
        .contains("duplicate WidgetId"));
    assert!(output["bindings"].as_array().unwrap().is_empty());
}

#[derive(Debug, Default, Clone)]
struct CounterState {
    count: u32,
}
impl GlobalState for CounterState {}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct Increment;
impl fission_core::Action for Increment {
    fn static_id() -> ActionId {
        ActionId::from_name("fission.site.browser-island.increment")
    }
}

fn increment(
    state: &mut CounterState,
    _action: Increment,
    _ctx: &mut ReducerContext<CounterState>,
) {
    state.count += 1;
}

#[derive(Clone)]
struct CounterIsland;

impl From<CounterIsland> for Widget {
    fn from(_component: CounterIsland) -> Widget {
        let (ctx, view) = fission_core::build::current::<CounterState>();
        let action = ctx.bind(Increment, reduce_with!(increment));
        Button {
            child: Some(
                Text::new(format!("{} clicks", view.state().count))
                    .color(Color::BLACK)
                    .into(),
            ),
            on_press: Some(action),
            ..Default::default()
        }
        .into()
    }
}

#[derive(Debug, Clone)]
struct SliderState {
    capacity: f32,
}
impl Default for SliderState {
    fn default() -> Self {
        Self { capacity: 10.0 }
    }
}
impl GlobalState for SliderState {}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct SetCapacity {
    value: f32,
}
impl Action for SetCapacity {
    fn static_id() -> ActionId {
        ActionId::from_name("fission.site.browser-island.set-capacity")
    }
}

fn set_capacity(
    state: &mut SliderState,
    action: SetCapacity,
    _ctx: &mut ReducerContext<SliderState>,
) {
    state.capacity = action.value;
}

#[derive(Clone)]
struct SliderIsland;

impl From<SliderIsland> for Widget {
    fn from(_component: SliderIsland) -> Widget {
        let (ctx, view) = fission_core::build::current::<SliderState>();
        Column {
            children: vec![
                Slider {
                    id: Some(WidgetId::from_u128(910)),
                    value: view.state().capacity,
                    min: 1.0,
                    max: 20.0,
                    step: Some(1.0),
                    on_change: Some(ctx.bind(
                        SetCapacity {
                            value: view.state().capacity,
                        },
                        reduce_with!(set_capacity),
                    )),
                    ..Default::default()
                }
                .into(),
                Text::new(format!("capacity={}", view.state().capacity)).into(),
            ],
            ..Default::default()
        }
        .into()
    }
}

#[derive(Clone)]
struct LocaleIsland;

impl From<LocaleIsland> for Widget {
    fn from(_component: LocaleIsland) -> Widget {
        let (_, view) = fission_core::build::current::<CounterState>();
        Text::new(format!("locale:{}", view.env().locale.0)).into()
    }
}

#[derive(Clone)]
struct RouteLinkIsland;

impl From<RouteLinkIsland> for Widget {
    fn from(_component: RouteLinkIsland) -> Widget {
        SemanticsRegion::new(Text::new("Get started"))
            .identifier("site-link:/get-started/")
            .role(Role::Link)
            .into()
    }
}

#[derive(Debug, Default, Clone)]
struct FieldState {
    field: String,
    value: String,
    observed_node: Option<WidgetId>,
    observed_caret: usize,
    observed_anchor: usize,
    observed_source: TextEditSource,
    observed_phase: fission_core::TextEditPhase,
}
impl GlobalState for FieldState {}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct UpdateField(String);
impl Action for UpdateField {
    fn static_id() -> ActionId {
        ActionId::from_name("fission.site.browser-island.update-field")
    }
}

fn update_field(state: &mut FieldState, action: UpdateField, ctx: &mut ReducerContext<FieldState>) {
    let change = ctx
        .input
        .text_change()
        .expect("browser text edit must carry ActionInput");
    state.field = action.0;
    state.value = change.new_text.clone();
    state.observed_node = Some(change.node_id);
    state.observed_caret = change.new_caret;
    state.observed_anchor = change.new_anchor;
    state.observed_source = change.source;
    state.observed_phase = change.phase;
}

#[derive(Clone)]
struct FieldIsland;

impl From<FieldIsland> for Widget {
    fn from(_component: FieldIsland) -> Widget {
        let (ctx, view) = fission_core::build::current::<FieldState>();
        TextInput {
            id: Some(WidgetId::from_u128(901)),
            value: view.state().value.clone(),
            on_input: Some(ctx.bind(UpdateField("smtp_host".into()), reduce_with!(update_field))),
            ..Default::default()
        }
        .into()
    }
}

#[derive(Clone)]
struct LocalFieldIsland;

fn update_local_field(value: &mut String, _action: UpdateField, ctx: &mut ReducerContext<String>) {
    *value = ctx
        .input
        .text_change()
        .expect("local browser text edit must carry ActionInput")
        .new_text
        .clone();
}

impl From<LocalFieldIsland> for Widget {
    fn from(_component: LocalFieldIsland) -> Widget {
        let (ctx, _) = fission_core::build::current::<()>();
        let value = StateField::new("BrowserIslandField", "value", String::new());
        TextInput {
            id: Some(WidgetId::from_u128(902)),
            value: value.get(),
            on_input: Some(ctx.bind_local(
                UpdateField("smtp_host".into()),
                value,
                reduce!(update_local_field),
            )),
            ..Default::default()
        }
        .into()
    }
}

#[derive(Clone)]
struct NumberFieldIsland;

impl From<NumberFieldIsland> for Widget {
    fn from(_component: NumberFieldIsland) -> Widget {
        let (ctx, view) = fission_core::build::current::<FieldState>();
        TextInput {
            id: Some(WidgetId::from_u128(903)),
            value: view.state().value.clone(),
            keyboard_type: TextInputType::Number,
            on_input: Some(ctx.bind(UpdateField("smtp_port".into()), reduce_with!(update_field))),
            ..Default::default()
        }
        .into()
    }
}

#[derive(Clone)]
struct NonDispatchableFieldIsland {
    read_only: bool,
}

#[derive(Debug, Default, Clone)]
struct ScopedFieldState {
    scope: Option<u128>,
    target: Option<WidgetId>,
    value: String,
}
impl GlobalState for ScopedFieldState {}

fn update_scoped_field(
    state: &mut ScopedFieldState,
    _action: UpdateField,
    ctx: &mut ReducerContext<ScopedFieldState>,
) {
    let ActionInput::ScopedRaw {
        scope_id, target, ..
    } = ctx.input
    else {
        panic!("browser text action must retain its enclosing scope");
    };
    state.scope = Some(*scope_id);
    state.target = Some(*target);
    state.value = ctx.input.text_change().unwrap().new_text.clone();
}

#[derive(Clone)]
struct ScopedFieldIsland;

impl From<ScopedFieldIsland> for Widget {
    fn from(_component: ScopedFieldIsland) -> Widget {
        let (ctx, view) = fission_core::build::current::<ScopedFieldState>();
        ActionScope::new(
            ActionScopeId::from_u128(5150),
            TextInput {
                id: Some(WidgetId::from_u128(905)),
                value: view.state().value.clone(),
                on_input: Some(ctx.bind(
                    UpdateField("scoped".into()),
                    reduce_with!(update_scoped_field),
                )),
                ..Default::default()
            },
        )
        .into()
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct QueueUnsupportedEffect;
impl Action for QueueUnsupportedEffect {
    fn static_id() -> ActionId {
        ActionId::from_name("fission.site.browser-island.queue-unsupported-effect")
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct EffectFinished;
impl Action for EffectFinished {
    fn static_id() -> ActionId {
        ActionId::from_name("fission.site.browser-island.effect-finished")
    }
}

fn effect_finished(
    _state: &mut CounterState,
    _action: EffectFinished,
    _ctx: &mut ReducerContext<CounterState>,
) {
}

fn queue_unsupported_effect(
    _state: &mut CounterState,
    _action: QueueUnsupportedEffect,
    ctx: &mut ReducerContext<CounterState>,
) {
    let on_ok = ctx
        .effects
        .bind(EffectFinished, reduce_with!(effect_finished));
    ctx.effects.cancel(77);
    ctx.effects
        .out
        .last_mut()
        .expect("cancel effect was queued")
        .on_ok = Some(on_ok);
}

#[derive(Clone)]
struct EffectIsland;

impl From<EffectIsland> for Widget {
    fn from(_component: EffectIsland) -> Widget {
        let (ctx, _) = fission_core::build::current::<CounterState>();
        Button {
            on_press: Some(ctx.bind(
                QueueUnsupportedEffect,
                reduce_with!(queue_unsupported_effect),
            )),
            child: Some(Text::new("Queue effect").into()),
            ..Default::default()
        }
        .into()
    }
}

#[derive(Debug, Default, Clone)]
struct ClipboardState {
    status: String,
}
impl GlobalState for ClipboardState {}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct CopyText;
impl Action for CopyText {
    fn static_id() -> ActionId {
        ActionId::from_name("fission.site.browser-island.copy-text")
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct CopyFinished;
impl Action for CopyFinished {
    fn static_id() -> ActionId {
        ActionId::from_name("fission.site.browser-island.copy-finished")
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct CopyFailed;
impl Action for CopyFailed {
    fn static_id() -> ActionId {
        ActionId::from_name("fission.site.browser-island.copy-failed")
    }
}

fn copy_text(
    state: &mut ClipboardState,
    _action: CopyText,
    ctx: &mut ReducerContext<ClipboardState>,
) {
    let on_ok = ctx.effects.bind(CopyFinished, reduce_with!(copy_finished));
    let on_err = ctx.effects.bind(CopyFailed, reduce_with!(copy_failed));
    ctx.effects
        .clipboard()
        .write_text(ClipboardWriteTextRequest {
            text: "licence-key".into(),
        })
        .on_ok(on_ok)
        .on_err(on_err);
    state.status = "Copying".into();
}

fn copy_finished(
    state: &mut ClipboardState,
    _action: CopyFinished,
    ctx: &mut ReducerContext<ClipboardState>,
) {
    assert_eq!(ctx.input.capability_ok(WRITE_CLIPBOARD_TEXT), Some(()));
    state.status = "Copied".into();
}

fn copy_failed(
    state: &mut ClipboardState,
    _action: CopyFailed,
    ctx: &mut ReducerContext<ClipboardState>,
) {
    let error = ctx
        .input
        .capability_error(WRITE_CLIPBOARD_TEXT)
        .expect("clipboard error is typed");
    state.status = format!("Copy failed: {}", error.message);
}

#[derive(Clone)]
struct ClipboardIsland;

impl From<ClipboardIsland> for Widget {
    fn from(_component: ClipboardIsland) -> Widget {
        let (ctx, view) = fission_core::build::current::<ClipboardState>();
        Button {
            id: Some(WidgetId::from_u128(906)),
            on_press: Some(ctx.bind(CopyText, reduce_with!(copy_text))),
            child: Some(Text::new(view.state().status.clone()).into()),
            ..Default::default()
        }
        .into()
    }
}

impl From<NonDispatchableFieldIsland> for Widget {
    fn from(component: NonDispatchableFieldIsland) -> Widget {
        let (ctx, view) = fission_core::build::current::<FieldState>();
        TextInput {
            id: Some(WidgetId::from_u128(904)),
            value: view.state().value.clone(),
            read_only: component.read_only,
            enabled: component.read_only,
            on_input: Some(ctx.bind(UpdateField("blocked".into()), reduce_with!(update_field))),
            ..Default::default()
        }
        .into()
    }
}

#[test]
fn browser_island_runs_reducer_and_rerenders_html() {
    let id = format!("counter-{}", std::process::id());
    let boot = run_browser_island(&id, r#"{"type":"boot"}"#, || {
        BrowserIslandApp::new(&id, "counter-mount", CounterState::default(), CounterIsland)
    });
    assert!(boot.contains("0 clicks"));
    assert!(boot.contains("replace_children_html_by_semantics"));

    let action_id = Increment::static_id().as_u128();
    let payload_hex = test_hex_encode(&Increment.encode());
    let event = format!(
        r#"{{"type":"event","sequence":2,"binding":{{"message":{{"fission_browser_action":true,"action_id":"{action_id}","target_node":"1","payload_hex":"{payload_hex}"}}}}}}"#
    );
    let update = run_browser_island(&id, &event, || {
        BrowserIslandApp::new(&id, "counter-mount", CounterState::default(), CounterIsland)
    });
    assert!(update.contains("1 clicks"));
}

#[test]
fn host_style_changes_refresh_the_button_without_wrapping_it() {
    use crate::{SiteStyle, SiteStyleExt};
    use fission_ir::op::Length;

    #[derive(Clone)]
    struct StyledCounter;
    impl From<StyledCounter> for Widget {
        fn from(_: StyledCounter) -> Widget {
            let (_, view) = fission_core::build::current::<CounterState>();
            CounterIsland.site_style(SiteStyle {
                radius: Some(Length::rem(1.0 + view.state().count as f32)),
                ..Default::default()
            })
        }
    }

    let mut island =
        BrowserIslandApp::new("styled", "mount", CounterState::default(), StyledCounter);
    let first = island.handle(r#"{"type":"boot"}"#).unwrap();
    assert!(first.contains("fission-browser-action fs_rules_"));
    assert!(first.contains("border-radius:1rem"));
    island
        .runtime
        .dispatch(Increment.into(), WidgetId::from_u128(0))
        .unwrap();
    let update = island.handle(r#"{"type":"timer"}"#).unwrap();
    assert!(update.contains("border-radius:2rem"));
    assert!(!update.contains("set_island_text"));
}

#[test]
fn unchanged_frames_skip_html_and_text_only_frames_do_not_resend_css() {
    let mut island = BrowserIslandApp::new("leaf", "mount", CounterState::default(), CounterIsland);
    let first = island.handle(r#"{"type":"boot"}"#).unwrap();
    assert!(first.contains("set_stylesheet"));
    let unchanged = island.handle(r#"{"type":"timer"}"#).unwrap();
    assert!(!unchanged.contains("dom_batch"));
    island
        .runtime
        .dispatch(Increment.into(), WidgetId::from_u128(0))
        .unwrap();
    let update = island.handle(r#"{"type":"timer"}"#).unwrap();
    assert!(
        update.contains("set_island_text"),
        "{}",
        &update[..update.len().min(300)]
    );
    assert!(!update.contains("set_stylesheet"));
    assert!(update.contains("set_island_label"));
    assert!(!update.contains("replace_children_html_by_semantics"));
    assert!(update.len() < first.len() / 2);
    assert!(island
        .handle(r#"{"type":"refresh"}"#)
        .unwrap()
        .contains("set_stylesheet"));
    island.current_route_path = "/different/".into();
    assert!(island
        .handle(r#"{"type":"timer"}"#)
        .unwrap()
        .contains("set_stylesheet"));
}

#[test]
fn ordinary_events_only_build_the_resulting_frame() {
    #[derive(Clone)]
    struct CountBuilds(std::rc::Rc<std::cell::Cell<u32>>);
    impl From<CountBuilds> for Widget {
        fn from(counter: CountBuilds) -> Self {
            counter.0.set(counter.0.get() + 1);
            CounterIsland.into()
        }
    }
    let builds = std::rc::Rc::new(std::cell::Cell::new(0));
    let mut island = BrowserIslandApp::new(
        "counter",
        "mount",
        CounterState::default(),
        CountBuilds(builds.clone()),
    );
    island.handle(r#"{"type":"boot"}"#).unwrap();
    assert_eq!(builds.get(), 1);
    let input = json!({"type":"event","binding":{"message":{
        "fission_browser_action":true, "action_id":Increment::static_id().as_u128().to_string(),
        "target_node":"1", "payload_hex":test_hex_encode(&Increment.encode())
    }}})
    .to_string();
    for count in 1..=3 {
        assert!(island
            .handle(&input)
            .unwrap()
            .contains(&format!("{count} clicks")));
        assert_eq!(builds.get(), count + 1);
    }
}

#[test]
fn render_key_skips_redundant_builds_not_reducers_or_refreshes() {
    #[derive(Clone)]
    struct Pairs(std::rc::Rc<std::cell::Cell<u32>>);
    impl From<Pairs> for Widget {
        fn from(pairs: Pairs) -> Self {
            pairs.0.set(pairs.0.get() + 1);
            let (ctx, view) = fission_core::build::current::<CounterState>();
            Button {
                child: Some(Text::new(format!("{} pairs", view.state().count / 2)).into()),
                on_press: Some(ctx.bind(Increment, reduce_with!(increment))),
                ..Default::default()
            }
            .into()
        }
    }
    let builds = std::rc::Rc::new(std::cell::Cell::new(0));
    let mut island = BrowserIslandApp::new(
        "counter",
        "mount",
        CounterState::default(),
        Pairs(builds.clone()),
    )
    .with_render_key(|state| state.count / 2);
    let event = json!({"type":"event","binding":{"message":{
        "fission_browser_action":true, "action_id":Increment::static_id().as_u128().to_string(),
        "target_node":"1", "payload_hex":test_hex_encode(&Increment.encode())
    }}})
    .to_string();
    assert!(island
        .handle(r#"{"type":"boot"}"#)
        .unwrap()
        .contains("0 pairs"));
    assert_eq!(island.handle(&event).unwrap(), empty_bridge_output());
    assert_eq!(builds.get(), 1);
    assert!(island.handle(&event).unwrap().contains("1 pairs"));
    assert_eq!(builds.get(), 2);
    assert_eq!(island.handle(&event).unwrap(), empty_bridge_output());
    assert!(island
        .handle(r#"{"type":"refresh"}"#)
        .unwrap()
        .contains("1 pairs"));
    assert_eq!(builds.get(), 3);
    assert_eq!(
        island
            .runtime
            .get_global_state::<CounterState>()
            .unwrap()
            .count,
        3
    );
}

#[test]
fn browser_island_native_range_updates_typed_action_and_sibling_content() {
    let id = format!("slider-{}", std::process::id());
    let boot = run_browser_island(&id, r#"{"type":"boot"}"#, || {
        BrowserIslandApp::new(&id, "slider-mount", SliderState::default(), SliderIsland)
            .with_render_key(|_| ())
    });
    assert!(boot.contains("data-fission-browser-range-action"));
    assert!(boot.contains("capacity=10"));

    let event = r#"{"type":"event","sequence":2,"binding":{"event":"input","message":{"fission_browser_range_action":true,"target_node":"910"}},"value":"11.4"}"#;
    let update = run_browser_island(&id, event, || {
        BrowserIslandApp::new(&id, "slider-mount", SliderState::default(), SliderIsland)
    });
    assert!(update.contains("capacity=11"));

    BROWSER_ISLANDS.with(|instances| {
        let instances = instances.borrow();
        let island = instances
            .get(&id)
            .and_then(|entry| entry.downcast_ref::<BrowserIslandApp<SliderState, SliderIsland>>())
            .unwrap();
        assert_eq!(
            island
                .runtime
                .get_global_state::<SliderState>()
                .unwrap()
                .capacity,
            11.0
        );
    });
}

#[test]
fn browser_island_uses_seed_and_state_synchronized_environment() {
    let id = format!("locale-{}", std::process::id());
    let mut env = Env::default();
    env.locale = "es".into();
    let boot = run_browser_island(&id, r#"{"type":"boot"}"#, || {
        BrowserIslandApp::new(&id, "locale-mount", CounterState::default(), LocaleIsland)
            .with_env(env)
            .with_sync_env(|state, env| {
                if state.count == 0 {
                    env.locale = "es-MX".into();
                }
            })
    });

    assert!(boot.contains("locale:es-MX"));
}

#[test]
fn browser_island_resolves_links_from_the_boot_route() {
    let id = format!("route-link-{}", std::process::id());
    let boot = run_browser_island(&id, r#"{"type":"boot","route":"/indexing/json/"}"#, || {
        BrowserIslandApp::new(
            &id,
            "route-link-mount",
            CounterState::default(),
            RouteLinkIsland,
        )
    });

    assert!(boot.contains("href=\\\"../../get-started/\\\""));
}

#[test]
fn browser_island_dispatches_text_with_static_context_and_utf8_selection() {
    let id = format!("field-{}", std::process::id());
    let boot = run_browser_island(&id, r#"{"type":"boot"}"#, || {
        BrowserIslandApp::new(&id, "field-mount", FieldState::default(), FieldIsland)
    });
    assert!(boot.contains("data-fission-browser-text-action"));

    let event = r#"{
        "type":"event",
        "sequence":2,
        "binding":{
            "event":"input",
            "message":{
                "fission_browser_text_action":true,
                "target_node":"901"
            }
        },
        "value":"café",
        "caret":5,
        "anchor":3,
        "input_type":"insertReplacementText"
    }"#;
    let update = run_browser_island(&id, event, || {
        BrowserIslandApp::new(&id, "field-mount", FieldState::default(), FieldIsland)
    });
    assert!(!update.contains("browser island `"));
    assert!(update.contains("value=\\\"café\\\""));

    BROWSER_ISLANDS.with(|instances| {
        let instances = instances.borrow();
        let island = instances
            .get(&id)
            .and_then(|entry| entry.downcast_ref::<BrowserIslandApp<FieldState, FieldIsland>>())
            .unwrap();
        let state = island.runtime.get_global_state::<FieldState>().unwrap();
        assert_eq!(state.field, "smtp_host");
        assert_eq!(state.value, "café");
        assert_eq!(state.observed_node, Some(WidgetId::from_u128(901)));
        assert_eq!(state.observed_caret, 5);
        assert_eq!(state.observed_anchor, 3);
        assert_eq!(state.observed_source, TextEditSource::Autocorrect);
        assert_eq!(state.observed_phase, fission_core::TextEditPhase::Committed);
    });

    let composition_event = r#"{
        "type":"event",
        "sequence":3,
        "binding":{
            "event":"input",
            "message":{
                "fission_browser_text_action":true,
                "target_node":"901"
            }
        },
        "value":"café世",
        "caret":8,
        "anchor":8,
        "input_type":"insertFromComposition"
    }"#;
    let update = run_browser_island(&id, composition_event, || {
        BrowserIslandApp::new(&id, "field-mount", FieldState::default(), FieldIsland)
    });
    assert!(!update.contains("browser island `"));
    BROWSER_ISLANDS.with(|instances| {
        let instances = instances.borrow();
        let island = instances
            .get(&id)
            .and_then(|entry| entry.downcast_ref::<BrowserIslandApp<FieldState, FieldIsland>>())
            .unwrap();
        let state = island.runtime.get_global_state::<FieldState>().unwrap();
        assert_eq!(state.observed_source, TextEditSource::Ime);
        assert_eq!(
            state.observed_phase,
            fission_core::TextEditPhase::CompositionCommitted
        );
    });
}

#[test]
fn browser_island_number_input_dispatches_text_and_selection() {
    let id = format!("field-number-{}", std::process::id());
    let event = r#"{
        "type":"event",
        "binding":{"message":{
            "fission_browser_text_action":true,
            "target_node":"903"
        }},
        "value":"2525",
        "caret":4,
        "anchor":4
    }"#;
    let update = run_browser_island(&id, event, || {
        BrowserIslandApp::new(&id, "field-mount", FieldState::default(), NumberFieldIsland)
    });
    assert!(!update.contains("browser island `"));
    BROWSER_ISLANDS.with(|instances| {
        let instances = instances.borrow();
        let island = instances
            .get(&id)
            .and_then(|entry| {
                entry.downcast_ref::<BrowserIslandApp<FieldState, NumberFieldIsland>>()
            })
            .unwrap();
        let state = island.runtime.get_global_state::<FieldState>().unwrap();
        assert_eq!(state.field, "smtp_port");
        assert_eq!(state.value, "2525");
        assert_eq!(state.observed_caret, 4);
        assert_eq!(state.observed_anchor, 4);
    });
}

#[test]
fn browser_island_rejects_disabled_and_read_only_text_events() {
    for (read_only, expected) in [(true, "read-only"), (false, "disabled")] {
        let id = format!("field-blocked-{read_only}-{}", std::process::id());
        let event = r#"{
            "type":"event",
            "binding":{"message":{
                "fission_browser_text_action":true,
                "target_node":"904"
            }},
            "value":"must-not-dispatch",
            "caret":17,
            "anchor":17
        }"#;
        let output = run_browser_island(&id, event, || {
            BrowserIslandApp::new(
                &id,
                "field-mount",
                FieldState::default(),
                NonDispatchableFieldIsland { read_only },
            )
        });
        assert!(output.contains(expected), "unexpected output: {output}");
    }
}

#[test]
fn browser_island_text_target_validation_requires_text_capability_and_change_action() {
    let target = WidgetId::from_u128(42);
    let generic = Semantics {
        role: Role::Generic,
        ..Default::default()
    };
    assert!(validate_browser_text_target(target, &generic)
        .unwrap_err()
        .to_string()
        .contains("not a text input"));

    let text_without_action = Semantics {
        role: Role::TextInput,
        ..Default::default()
    };
    assert!(validate_browser_text_target(target, &text_without_action)
        .unwrap_err()
        .to_string()
        .contains("has no text-change action"));

    let editable_combobox = Semantics {
        role: Role::ComboBox,
        text_editable: true,
        actions: fission_ir::ActionSet {
            entries: vec![fission_ir::ActionEntry {
                trigger: ActionTrigger::TextChanged,
                action_id: 1,
                payload_data: None,
            }],
        },
        ..Default::default()
    };
    assert!(validate_browser_text_target(target, &editable_combobox).is_ok());

    let noneditable_combobox = Semantics {
        role: Role::ComboBox,
        ..Default::default()
    };
    assert!(validate_browser_text_target(target, &noneditable_combobox)
        .unwrap_err()
        .to_string()
        .contains("not a text input"));
}

#[test]
fn browser_island_rejects_selection_that_splits_utf8() {
    let id = format!("field-invalid-{}", std::process::id());
    let event = r#"{
        "type":"event",
        "binding":{
            "message":{
                "fission_browser_text_action":true,
                "target_node":"901"
            }
        },
        "value":"é",
        "caret":1,
        "anchor":0
    }"#;
    let update = run_browser_island(&id, event, || {
        BrowserIslandApp::new(&id, "field-mount", FieldState::default(), FieldIsland)
    });
    assert!(update.contains("caret is not a UTF-8 boundary"));
}

#[test]
fn browser_island_text_dispatch_preserves_enclosing_action_scope() {
    let id = format!("field-scoped-{}", std::process::id());
    let event = r#"{
        "type":"event",
        "binding":{"message":{
            "fission_browser_text_action":true,
            "target_node":"905"
        }},
        "value":"scoped value",
        "caret":12,
        "anchor":12
    }"#;
    let update = run_browser_island(&id, event, || {
        BrowserIslandApp::new(
            &id,
            "field-mount",
            ScopedFieldState::default(),
            ScopedFieldIsland,
        )
    });
    assert!(!update.contains("browser island `"));
    BROWSER_ISLANDS.with(|instances| {
        let instances = instances.borrow();
        let island = instances
            .get(&id)
            .and_then(|entry| {
                entry.downcast_ref::<BrowserIslandApp<ScopedFieldState, ScopedFieldIsland>>()
            })
            .unwrap();
        let state = island
            .runtime
            .get_global_state::<ScopedFieldState>()
            .unwrap();
        assert_eq!(state.scope, Some(5150));
        assert_eq!(state.target, Some(WidgetId::from_u128(905)));
        assert_eq!(state.value, "scoped value");
    });
}

#[test]
fn browser_island_sequential_text_edits_keep_field_identity() {
    let id = format!("field-sequential-{}", std::process::id());
    let first = r#"{
        "type":"event",
        "binding":{"message":{
            "fission_browser_text_action":true,
            "target_node":"901"
        }},
        "value":"green",
        "caret":5,
        "anchor":5
    }"#;
    let second = r#"{
        "type":"event",
        "binding":{"message":{
            "fission_browser_text_action":true,
            "target_node":"901"
        }},
        "value":"greenmail",
        "caret":9,
        "anchor":9
    }"#;
    let first_output = run_browser_island(&id, first, || {
        BrowserIslandApp::new(&id, "field-mount", FieldState::default(), FieldIsland)
    });
    assert!(!first_output.contains("browser island `"));
    let second_output = run_browser_island(&id, second, || {
        BrowserIslandApp::new(&id, "field-mount", FieldState::default(), FieldIsland)
    });
    assert!(!second_output.contains("browser island `"));

    BROWSER_ISLANDS.with(|instances| {
        let instances = instances.borrow();
        let island = instances
            .get(&id)
            .and_then(|entry| entry.downcast_ref::<BrowserIslandApp<FieldState, FieldIsland>>())
            .unwrap();
        let state = island.runtime.get_global_state::<FieldState>().unwrap();
        assert_eq!(state.field, "smtp_host");
        assert_eq!(state.value, "greenmail");
        assert_eq!(state.observed_caret, 9);
        assert_eq!(state.observed_anchor, 9);
    });
}

#[test]
fn browser_island_text_updates_bind_local_state() {
    let id = format!("field-local-{}", std::process::id());
    let boot = run_browser_island(&id, r#"{"type":"boot"}"#, || {
        BrowserIslandApp::new(&id, "field-mount", (), LocalFieldIsland)
    });
    assert!(boot.contains("data-fission-browser-text-action"));
    let event = r#"{
        "type":"event",
        "binding":{"message":{
            "fission_browser_text_action":true,
            "target_node":"902"
        }},
        "value":"greenmail",
        "caret":9,
        "anchor":9
    }"#;
    let update = run_browser_island(&id, event, || {
        BrowserIslandApp::new(&id, "field-mount", (), LocalFieldIsland)
    });
    assert!(!update.contains("browser island `"));
    assert!(update.contains("value=\\\"greenmail\\\""));
}

#[test]
fn browser_island_rejects_and_discards_effects_and_callbacks() {
    let mut island = BrowserIslandApp::new(
        "effect-island",
        "effect-mount",
        CounterState::default(),
        EffectIsland,
    );
    let action_id = QueueUnsupportedEffect::static_id().as_u128();
    let payload_hex = test_hex_encode(&QueueUnsupportedEffect.encode());
    let event = format!(
        r#"{{"type":"event","binding":{{"message":{{"fission_browser_action":true,"action_id":"{action_id}","target_node":"1","payload_hex":"{payload_hex}"}}}}}}"#
    );

    let first = island.handle(&event).unwrap_err().to_string();
    assert!(first.contains("discarded 2 effect envelope(s) and completion callback(s)"));
    assert_eq!(island.runtime.discard_pending_effects(), 0);

    let second = island.handle(&event).unwrap_err().to_string();
    assert!(second.contains("discarded 2 effect envelope(s) and completion callback(s)"));
    assert_eq!(island.runtime.discard_pending_effects(), 0);
}

#[test]
fn matching_render_keys_still_deliver_effects_and_callbacks() {
    let mut island = BrowserIslandApp::new(
        "clipboard-island",
        "clipboard-mount",
        ClipboardState {
            status: "Copying".into(),
        },
        ClipboardIsland,
    )
    .with_render_key(|state| state.status.clone());
    island.handle(r#"{"type":"boot"}"#).unwrap();
    let event = json!({"type":"event","binding":{"message":{
        "fission_browser_action": true, "action_id": CopyText::static_id().as_u128().to_string(),
        "target_node": "906", "payload_hex": test_hex_encode(&CopyText.encode())
    }}});
    let output: Value = serde_json::from_str(&island.handle(&event.to_string()).unwrap()).unwrap();
    assert_eq!(output["messages"].as_array().unwrap().len(), 1);
    assert_eq!(output["messages"][0]["kind"], "clipboard_write_text");
    let completion = island
        .handle(r#"{"type":"response","request_id":0,"ok":true,"payload":{}}"#)
        .unwrap();
    assert!(completion.contains("Copied"));
}

#[test]
fn browser_island_clipboard_effect_round_trips_through_typed_completion() {
    let mut island = BrowserIslandApp::new(
        "clipboard-island",
        "clipboard-mount",
        ClipboardState::default(),
        ClipboardIsland,
    );
    let action_id = CopyText::static_id().as_u128();
    let payload_hex = test_hex_encode(&CopyText.encode());
    let event = format!(
        r#"{{"type":"event","sequence":4,"binding":{{"message":{{"fission_browser_action":true,"action_id":"{action_id}","target_node":"906","payload_hex":"{payload_hex}"}}}}}}"#
    );

    let request: Value = serde_json::from_str(&island.handle(&event).unwrap()).unwrap();
    assert!(request.to_string().contains("Copying"));
    let request = request["messages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|message| message["type"] == "request")
        .unwrap();
    assert_eq!(request["request_id"], 0);
    assert_eq!(request["kind"], "clipboard_write_text");
    assert_eq!(request["payload"]["text"], "licence-key");

    let completion = island
        .handle(r#"{"type":"response","request_id":0,"ok":true,"payload":{}}"#)
        .unwrap();
    assert!(completion.contains("Copied"));
    assert!(island.pending_capabilities.is_empty());
}

#[test]
fn run_browser_island_preserves_clipboard_completion_across_response() {
    let id = format!("clipboard-wrapper-{}", std::process::id());
    let create = || {
        BrowserIslandApp::new(
            &id,
            "clipboard-mount",
            ClipboardState::default(),
            ClipboardIsland,
        )
    };
    let boot = run_browser_island(&id, r#"{"type":"boot"}"#, create);
    assert!(boot.contains("data-fission-browser-action"));

    let action_id = CopyText::static_id().as_u128();
    let payload_hex = test_hex_encode(&CopyText.encode());
    let event = format!(
        r#"{{"type":"event","sequence":4,"binding":{{"message":{{"fission_browser_action":true,"action_id":"{action_id}","target_node":"906","payload_hex":"{payload_hex}"}}}}}}"#
    );
    let request = run_browser_island(&id, &event, create);
    assert!(request.contains("clipboard_write_text"));
    assert!(request.contains("Copying"));

    let completion = run_browser_island(
        &id,
        r#"{"type":"response","request_id":0,"ok":true,"payload":{}}"#,
        create,
    );
    assert!(completion.contains("Copied"));

    BROWSER_ISLANDS.with(|instances| {
        let instances = instances.borrow();
        let island = instances
            .get(&id)
            .and_then(|entry| {
                entry.downcast_ref::<BrowserIslandApp<ClipboardState, ClipboardIsland>>()
            })
            .unwrap();
        assert_eq!(
            island
                .runtime
                .get_global_state::<ClipboardState>()
                .unwrap()
                .status,
            "Copied"
        );
        assert!(island.pending_capabilities.is_empty());
    });
}

#[test]
fn browser_island_clipboard_failure_dispatches_typed_error() {
    let mut island = BrowserIslandApp::new(
        "clipboard-island",
        "clipboard-mount",
        ClipboardState::default(),
        ClipboardIsland,
    );
    let action_id = CopyText::static_id().as_u128();
    let payload_hex = test_hex_encode(&CopyText.encode());
    let event = format!(
        r#"{{"type":"event","binding":{{"message":{{"fission_browser_action":true,"action_id":"{action_id}","target_node":"906","payload_hex":"{payload_hex}"}}}}}}"#
    );
    island.handle(&event).unwrap();

    let completion = island
        .handle(
            r#"{"type":"response","request_id":0,"ok":false,"payload":null,"error":"permission denied"}"#,
        )
        .unwrap();
    assert!(completion.contains("Copy failed: permission denied"));
    assert!(island.pending_capabilities.is_empty());
}

#[test]
fn browser_island_navigation_requests_reload_the_server_route() {
    assert_eq!(
        browser_navigation_messages(NavigationCommand::Push("/account".into())),
        vec![json!({
            "type": "navigate",
            "url": "/account",
            "mode": "full_document"
        })]
    );
    assert_eq!(
        browser_navigation_messages(NavigationCommand::Replace("/signed-in".into())),
        vec![json!({
            "type": "navigate",
            "url": "/signed-in",
            "mode": "replace_document"
        }),]
    );
}

#[test]
fn scoped_island_updates_env_and_dispatches_route_changes_once() {
    fn route(
        state: &mut CounterState,
        _: fission_core::ShellRouteChanged,
        _: &mut ReducerContext<CounterState>,
    ) {
        state.count += 1;
    }
    let mut island =
        BrowserIslandApp::new("route", "mount", CounterState::default(), CounterIsland)
            .with_render_key(|_| ())
            .with_route_scope("/shop")
            .with_route_handler(reduce_with!(route));
    let boot = island
        .handle(r#"{"type":"boot","route":"/shop?sort=new#offers"}"#)
        .unwrap();
    assert!(boot.contains("1 clicks"));
    assert_eq!(
        island.env.current_route.logical_route(),
        "/shop?sort=new#offers"
    );
    let update = r##"{"type":"route","location":{"pathname":"/shop/42","search":"?tab=photos","hash":"#one"}}"##;
    assert!(island.handle(update).unwrap().contains("2 clicks"));
    island.handle(update).unwrap();
    assert_eq!(
        island.env.current_route.logical_route(),
        "/shop/42?tab=photos#one"
    );
    assert_eq!(
        island
            .runtime
            .get_global_state::<CounterState>()
            .unwrap()
            .count,
        2
    );
}

#[test]
fn controller_dispatches_only_declared_events_without_authoring_a_widget_tree() {
    fn update(
        state: &mut CounterState,
        _: BrowserIslandEvent,
        ctx: &mut ReducerContext<CounterState>,
    ) {
        state.count += 1;
        ctx.effects
            .capability(
                BROWSER_ISLAND_DOM,
                BrowserIslandDomCommand::SetText {
                    target: "total".into(),
                    text: state.count.to_string(),
                },
            )
            .dispatch();
    }
    let mut island = BrowserIslandApp::controller("badge", "shop", CounterState::default())
        .with_browser_events([BrowserIslandBinding::Activate {
            target: "add".into(),
        }])
        .with_reducers(|registry| registry.register::<BrowserIslandEvent, _>(reduce_with!(update)));
    let boot = island.handle(r#"{"type":"boot"}"#).unwrap();
    assert!(boot.contains("island_controller"));
    assert!(!boot.contains("dom_batch"));
    let event = |name| {
        json!({"type":"browser_event","event":{"event":"activate","target":name}}).to_string()
    };
    assert_eq!(
        island.handle(&event("other")).unwrap(),
        empty_bridge_output()
    );
    let output: Value = serde_json::from_str(&island.handle(&event("add")).unwrap()).unwrap();
    assert_eq!(output["messages"].as_array().unwrap().len(), 1);
    assert_eq!(
        output["messages"][0]["payload"],
        json!({"op":"set_text","target":"total","text":"1"})
    );
    assert!(island.rendered_ir.is_none());
}

#[test]
fn shared_state_is_typed_and_only_registered_keys_dispatch() {
    const COUNT: BrowserIslandState<u64> = BrowserIslandState::new("cart.id");
    let mut island =
        BrowserIslandApp::new("badge", "mount", CounterState::default(), CounterIsland)
            .with_shared_state(COUNT, |value| {
                assert!(value.is_none() || value == Some(u64::MAX));
                Increment
            });
    let boot = island.handle(r#"{"type":"boot"}"#).unwrap();
    assert!(boot.contains("cart.id"));
    let send = |island: &mut BrowserIslandApp<CounterState, CounterIsland>, command| {
        let mut msg = serde_json::to_value(command).unwrap();
        msg["type"] = json!("shared_state");
        island.handle(&msg.to_string())
    };
    let other = BrowserIslandState::<u32>::new("other");
    assert_eq!(
        send(&mut island, other.clear()).unwrap(),
        empty_bridge_output()
    );
    assert!(send(&mut island, COUNT.set(&u64::MAX).unwrap())
        .unwrap()
        .contains("1 clicks"));
    assert!(send(&mut island, COUNT.clear())
        .unwrap()
        .contains("2 clicks"));
    let wrong = BrowserIslandState::<bool>::new("cart.id");
    assert!(send(&mut island, wrong.set(&true).unwrap()).is_err());
}

fn test_hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}
