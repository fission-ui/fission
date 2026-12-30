use fission::core::event::MOD_SHIFT;
use fission::prelude::*;

#[path = "pdf_print_probe.rs"]
mod pdf_print_probe;
use pdf_print_probe::PdfPrintProbe;

#[path = "web_control_probe.rs"]
mod web_control_probe;
use web_control_probe::WebControlProbe;

const CONTENT_MIN_WIDTH: f32 = 240.0;
const CONTENT_MAX_WIDTH: f32 = 420.0;

// The verification field reproduces a one-time-code box: a white tile with a
// wide, letter-spaced font that is deliberately unavailable, so the browser
// test covers fallback metrics. A caption above the tile names it.
const CODE_FIELD_WIDTH: f32 = 360.0;
const CODE_FIELD_HEIGHT: f32 = 66.0;
const CODE_FONT_SIZE: f32 = 42.0;
const CODE_LINE_HEIGHT: f32 = 52.0;
const CODE_LETTER_SPACING: f32 = 22.0;
const CODE_PADDING: [f32; 4] = [9.0, 0.0, 2.0, 0.0];
const VERIFICATION_LABEL: &str = "Verification code";
const STRUCTURED_TEXT_VALUE: &str = "Title 🙂 item li\nnk";

#[derive(Default, Debug, Clone, PartialEq)]
pub struct CounterState {
    pub count: i32,
    slider_value: f32,
    report_period: usize,
    dialog_open: bool,
    pub primary_text: String,
    pub secondary_text: String,
    pub password: String,
    pub verification_code: String,
    pub current_item_activations: usize,
    pub primary_edits: usize,
    pub secondary_edits: usize,
    primary_shortcut: String,
    primary_shortcuts: usize,
    print_pending: bool,
    print_status: Option<String>,
}

impl GlobalState for CounterState {}

#[fission_reducer(Increment)]
fn on_increment(state: &mut CounterState) {
    state.count += 1;
}

#[fission_reducer(ActivateCurrentItem)]
fn activate_current_item(state: &mut CounterState) {
    state.current_item_activations += 1;
}

#[fission_reducer(EditPrimary)]
fn edit_primary(state: &mut CounterState, ctx: &mut ReducerContext<CounterState>) {
    if let Some(change) = ctx.input.text_change() {
        state.primary_text = change.new_text.clone();
        state.primary_edits += 1;
    }
}

#[fission_reducer(InvokePrimaryShortcut)]
fn invoke_primary_shortcut(state: &mut CounterState, shortcut: String) {
    state.primary_shortcut = shortcut;
    state.primary_shortcuts += 1;
}

#[fission_reducer(EditSecondary)]
fn edit_secondary(state: &mut CounterState, ctx: &mut ReducerContext<CounterState>) {
    if let Some(change) = ctx.input.text_change() {
        state.secondary_text = change.new_text.clone();
        state.secondary_edits += 1;
    }
}

#[fission_reducer(EditPassword)]
fn edit_password(state: &mut CounterState, ctx: &mut ReducerContext<CounterState>) {
    if let Some(change) = ctx.input.text_change() {
        state.password = change.new_text.clone();
    }
}

#[fission_reducer(EditVerificationCode)]
fn edit_verification_code(state: &mut CounterState, ctx: &mut ReducerContext<CounterState>) {
    if let Some(change) = ctx.input.text_change() {
        state.verification_code = change.new_text.clone();
    }
}

fission_component! {
    pub CounterApp<CounterState>
    view(_app, _state, cx) {
        let tokens = &cx.view.env().theme.tokens;
    } => Container(
        Scroll(
            id: Some(WidgetId::explicit("web-smoke.scroll")),
            child: Container(
                Column(
                    gap: tokens.spacing.m,
                    children: [
                        SmokeHeader(),
                        CurrentItemButton(),
                        CounterSection(),
                        PrimaryField(),
                        SecondaryField(),
                        PasswordField(),
                        VerificationCodeField(),
                        StructuredTextSample(),
                        PerformanceRows(),
                        ScrolledCounterButton(),
                        PdfPrintProbe(),
                        if option_env!("FISSION_WEB_TEST_CONTROL").is_some() {
                            WebControlProbe()
                        },
                    ],
                ),
            )
                .width_length(Length::clamp(
                    Length::points(CONTENT_MIN_WIDTH),
                    Length::percent(100.0),
                    Length::points(CONTENT_MAX_WIDTH),
                )),
            direction: FlexDirection::Column,
            show_scrollbar: true,
            flex_grow: 1.0_f32,
            semantic_label: Some("Web smoke content".into()),
        ),
    )
        .width_length(Length::vw(100.0))
        .height_length(Length::vh(100.0))
        .padding_lengths(Length::all(Length::points(tokens.spacing.l)))
        .bg(tokens.colors.background)
}

fission_component! {
    CurrentItemButton<CounterState>
    |_button, state, cx| {
        let label = format!(
            "Current section (Activations: {})",
            state.current_item_activations
        );
    } => Button(
        semantics: Some(Semantics {
            role: Role::Button,
            label: Some(label.clone()),
            identifier: Some("web-smoke.current-section".into()),
            focusable: true,
            current_item: Some(CurrentItem::Location),
            ..Semantics::default()
        }),
        on_press: with_reducer!(cx.build, ActivateCurrentItem, activate_current_item),
        child: Text(label),
    )
}

fission_component! {
    StructuredTextSample<CounterState>
    |_sample, _state, cx| {
        let tokens = &cx.view.env().theme.tokens;
    } => Column(
        gap: tokens.spacing.xs,
        children: [
            Text("Structured draft").size(tokens.typography.font_size_sm),
            custom_widget_with_render_object(
                "StructuredTextSample",
                StructuredTextLowerer,
                StructuredTextSurface,
            ),
        ],
    )
}

#[derive(Debug)]
struct StructuredTextLowerer;

impl LowerWidget for StructuredTextLowerer {
    fn lower_dyn(&self, cx: &mut LoweringContext) -> WidgetId {
        let paint = IrBuilder::new(
            cx.next_node_id(),
            Op::Paint(PaintOp::DrawRichText {
                runs: vec![fission::op::TextRun {
                    text: STRUCTURED_TEXT_VALUE.into(),
                    style: fission::op::TextStyle {
                        font_size: 16.0,
                        color: fission::op::Color::BLACK,
                        underline: false,
                        font_family: None,
                        locale: None,
                        font_weight: 400,
                        font_style: fission::op::FontStyle::Normal,
                        line_height: None,
                        letter_spacing: 0.0,
                        background_color: None,
                        typography: Default::default(),
                    },
                }],
                display_breaks: Vec::new(),
                paragraph_styles: Vec::new(),
                wrap: true,
                caret_index: None,
                caret_color: None,
                caret_width: None,
                caret_height: None,
                caret_radius: None,
                paragraph_style: None,
            }),
        )
        .build(cx);
        let mut layout = IrBuilder::new(
            cx.next_node_id(),
            Op::Layout(LayoutOp::Box {
                width: Some(360.0),
                height: Some(40.0),
                min_width: None,
                max_width: None,
                min_height: None,
                max_height: None,
                padding: [0.0; 4],
                flex_grow: 0.0,
                flex_shrink: 0.0,
                aspect_ratio: None,
            }),
        );
        layout.add_child(paint);
        let mut input = IrBuilder::new(
            cx.next_node_id(),
            Op::Semantics(Semantics {
                role: Role::TextInput,
                label: Some("Structured draft".into()),
                identifier: Some("web-smoke.text.structured".into()),
                value: Some(STRUCTURED_TEXT_VALUE.into()),
                text_selection: Some((0, 0)),
                focusable: true,
                text_editable: true,
                multiline: true,
                text_field_name: Some("structured-draft".into()),
                ..Semantics::default()
            }),
        );
        input.add_child(layout.build(cx));
        input.build(cx)
    }

    fn widget_id(&self) -> Option<WidgetId> {
        Some(WidgetId::explicit("web-smoke.structured-surface"))
    }
}

#[derive(Debug)]
struct StructuredTextSurface;

impl CustomRenderObject for StructuredTextSurface {
    fn accepts_text_input(&self) -> bool {
        true
    }

    fn editing_value(&self) -> Option<TextEditingValue> {
        Some(TextEditingValue::from_text(STRUCTURED_TEXT_VALUE))
    }

    fn text_input_semantics(&self) -> Option<Semantics> {
        Some(Semantics {
            role: Role::TextInput,
            label: Some("Structured draft".into()),
            value: Some(STRUCTURED_TEXT_VALUE.into()),
            text_editable: true,
            focusable: true,
            multiline: true,
            text_field_name: Some("structured-draft".into()),
            ..Semantics::default()
        })
    }

    fn accessibility_text_geometry(
        &self,
        text: &str,
        _node_rect: LayoutRect,
    ) -> Option<Vec<CustomTextCharacterGeometry>> {
        let mut line = 0;
        let mut column = 0;
        Some(
            text.chars()
                .map(|character| {
                    let bounds = if character == '\n' {
                        LayoutRect::new(column as f32 * 8.0, line as f32 * 18.0 + 2.0, 0.0, 16.0)
                    } else {
                        let bounds = LayoutRect::new(
                            column as f32 * 8.0,
                            line as f32 * 18.0 + 2.0,
                            8.0,
                            16.0,
                        );
                        column += 1;
                        bounds
                    };
                    if character == '\n' {
                        line += 1;
                        column = 0;
                    }
                    CustomTextCharacterGeometry {
                        bounds,
                        direction: CustomTextDirection::LeftToRight,
                    }
                })
                .collect(),
        )
    }

    fn accessibility_text_semantic_spans(&self, text: &str) -> Option<Vec<CustomTextSemanticSpan>> {
        let heading_start = text.find("Title")?;
        let list_start = text.find("item li\nnk")?;
        let link_start = text.find("li\nnk")?;
        let paragraph_id = WidgetId::explicit("web-structured-paragraph");
        let list_id = WidgetId::explicit("web-structured-list");
        let item_id = WidgetId::explicit("web-structured-list-item");
        Some(vec![
            CustomTextSemanticSpan {
                id: paragraph_id,
                identifier: None,
                parent: None,
                range: 0..text.len(),
                role: CustomTextSemanticRole::Paragraph,
                accessible_name: None,
                hyperlink: None,
            },
            CustomTextSemanticSpan {
                id: WidgetId::explicit("web-structured-heading"),
                identifier: None,
                parent: Some(paragraph_id),
                range: heading_start..heading_start + "Title".len(),
                role: CustomTextSemanticRole::Heading { level: 2 },
                accessible_name: None,
                hyperlink: None,
            },
            CustomTextSemanticSpan {
                id: list_id,
                identifier: None,
                parent: Some(paragraph_id),
                range: list_start..text.len(),
                role: CustomTextSemanticRole::List,
                accessible_name: None,
                hyperlink: None,
            },
            CustomTextSemanticSpan {
                id: item_id,
                identifier: None,
                parent: Some(list_id),
                range: list_start..text.len(),
                role: CustomTextSemanticRole::ListItem,
                accessible_name: None,
                hyperlink: None,
            },
            CustomTextSemanticSpan {
                id: WidgetId::explicit("web-structured-link"),
                identifier: None,
                parent: Some(item_id),
                range: link_start..text.len(),
                role: CustomTextSemanticRole::Link,
                accessible_name: None,
                hyperlink: Some(Hyperlink::new("https://example.com/section")),
            },
        ])
    }
}

fission_component! {
    /// Keeps the browser smoke fixture large enough to expose widget-count and
    /// scrolling regressions without introducing application state or animation.
    PerformanceRows<CounterState>
    |_rows, _state, cx| {
        let tokens = &cx.view.env().theme.tokens;
    } => Column(
        gap: tokens.spacing.xs,
        children: [
            for index in 0..120 {
                Text(format!("Scroll qualification row {}", index + 1), key: index)
                    .size(tokens.typography.font_size_sm)
            },
        ],
    )
}

fission_component! {
    /// A real control below the long fixture content. Coordinate-driven tests use
    /// this to qualify hit testing after a compositor-only scroll.
    ScrolledCounterButton<CounterState>
    |_button, state, cx| {} => Button(
        on_press: with_reducer!(cx.build, Increment, on_increment),
        child: Text(format!("Increment after scrolling (Count: {})", state.count,)),
    )
        .semantics_identifier("web-smoke.increment.scrolled")
}

fission_component! {
    SmokeHeader<CounterState>
    |_header, _state, cx| {
        let tokens = &cx.view.env().theme.tokens;
    } => Column(
        gap: tokens.spacing.m,
        children: [
            Text("Fission web smoke")
                .size(tokens.typography.heading_size)
                .color(tokens.colors.text_primary),
            Text("This exercises the shared Fission runtime through the browser shell.")
                .size(tokens.typography.body_large_size)
                .color(tokens.colors.text_secondary),
            Text("文档 🙂")
                .size(tokens.typography.body_large_size)
                .color(tokens.colors.text_primary)
                .semantics_identifier("web-smoke.unicode-fallback"),
        ],
    )
}

fission_component! {
    CounterSection<CounterState>
    |_section, state, cx| {
        let tokens = &cx.view.env().theme.tokens;
    } => Column(
        gap: tokens.spacing.m,
        children: [
            Text(format!("Count: {}", state.count))
                .size(tokens.typography.font_size_xl)
                .color(tokens.colors.primary),
            Button(
                on_press: with_reducer!(cx.build, Increment, on_increment),
                child: Text("Increment"),
            )
                .semantics_identifier("web-smoke.increment"),
        ],
    )
}

fission_component! {
    /// A field followed by a line echoing its value, which the browser test reads.
    EchoedField<CounterState> {
        field: Widget,
        echo: String,
    }

    view(echoed, _state, cx) {} => Column(
        gap: cx.view.env().theme.tokens.spacing.m,
        children: [
            echoed.field,
            Text(echoed.echo),
        ],
    )
}

/// Echo text for a value, reading "(empty)" rather than leaving a bare label.
fn shown(value: &str) -> &str {
    if value.is_empty() {
        "(empty)"
    } else {
        value
    }
}

fission_component! {
    /// Exercises suggestions, spell checking and focus-scoped function shortcuts.
    PrimaryField<CounterState>
    view(_field, state, cx) {
        let tokens = &cx.view.env().theme.tokens;
        let key_actions = [
            (KeyCode::F3, 0, "Insert name"),
            (KeyCode::F3, MOD_SHIFT, "Function arguments"),
            (KeyCode::F4, 0, "Cycle reference"),
        ]
        .into_iter()
        .map(|(key, modifiers, label)| {
            let action = with_reducer!(
                cx.build,
                InvokePrimaryShortcut(label.to_owned()),
                invoke_primary_shortcut
            );
            KeyAction::with_modifiers(key, modifiers, action.id.as_u128()).payload(action.payload)
        })
        .collect();
    } => Column(
        gap: tokens.spacing.m,
        children: [
            EchoedField(
                TextInput(
                    id: WidgetId::explicit("web-smoke.text.primary"),
                    semantics_identifier: "web-smoke.text.primary".to_string(),
                    semantics: Semantics {
                        key_actions,
                        ..Default::default()
                    },
                    name: "primary".to_string(),
                    label: Some("Primary field".into()),
                    placeholder: Some("Type to test spell checking".into()),
                    value: state.primary_text.clone(),
                    on_input: with_reducer!(cx.build, EditPrimary, edit_primary),
                    required: true,
                    autocorrect: true,
                    enable_suggestions: true,
                    spell_check: true,
                ),
                format!(
                    "Primary value: {} (edits: {})",
                    shown(&state.primary_text),
                    state.primary_edits,
                ),
            ),
            if state.primary_shortcuts != 0 {
                Text(format!(
                    "{} (shortcuts: {})",
                    state.primary_shortcut, state.primary_shortcuts
                ))
            },
        ],
    )
}

fission_component! {
    SecondaryField<CounterState>
    |_field, state, cx| {} => EchoedField(
        TextInput(
            id: WidgetId::explicit("web-smoke.text.secondary"),
            semantics_identifier: "web-smoke.text.secondary".to_string(),
            name: "secondary".to_string(),
            label: Some("Secondary field".into()),
            placeholder: Some("Type anything".into()),
            value: state.secondary_text.clone(),
            on_input: with_reducer!(cx.build, EditSecondary, edit_secondary),
        ),
        format!(
            "Secondary value: {} (edits: {})",
            shown(&state.secondary_text),
            state.secondary_edits,
        ),
    )
}

fission_component! {
    /// Exercises obscured input and password autofill.
    PasswordField<CounterState>
    |_field, state, cx| {} => TextInput(
        id: WidgetId::explicit("web-smoke.text.password"),
        semantics_identifier: "web-smoke.text.password".to_string(),
        name: "password".to_string(),
        label: Some("Password field".into()),
        placeholder: Some("Enter a password".into()),
        value: state.password.clone(),
        on_input: with_reducer!(cx.build, EditPassword, edit_password),
        obscure_text: true,
        autofill_hints: vec!["current-password".into()],
    )
}

fission_component! {
    /// Exercises a borderless, digits-only one-time-code field drawn over its own tile.
    ///
    /// The field has no built-in label (one would shift it off the tile), so a
    /// caption sits above the tile and the same text names the field semantically.
    VerificationCodeField<CounterState>
    |_field, state, cx| {
        let tokens = &cx.view.env().theme.tokens;
        let code = state.verification_code.clone();
    } => EchoedField(
        Column(
            gap: tokens.spacing.xs,
            children: [
                Text(VERIFICATION_LABEL)
                    .size(tokens.typography.label_large_size)
                    .color(tokens.colors.text_primary),
                ZStack(
                    children: [
                        Container(Spacer())
                            .width(CODE_FIELD_WIDTH)
                            .height(CODE_FIELD_HEIGHT)
                            .bg(Color::WHITE),
                        TextInput(
                            id: WidgetId::explicit("web-smoke.text.verification"),
                            semantics_identifier: "web-smoke.text.verification".to_string(),
                            semantics: Semantics {
                                label: Some(VERIFICATION_LABEL.into()),
                                ..Default::default()
                            },
                            // Words, not sample digits, so the hint can't pass for a typed code.
                            placeholder: Some("6-digit code".into()),
                            value: code.clone(),
                            on_input: with_reducer!(cx.build, EditVerificationCode, edit_verification_code),
                            width: CODE_FIELD_WIDTH,
                            height: CODE_FIELD_HEIGHT,
                            padding: CODE_PADDING,
                            borderless: true,
                            font_family: "Unavailable Verification Font".to_string(),
                            font_size: CODE_FONT_SIZE,
                            line_height: CODE_LINE_HEIGHT,
                            letter_spacing: CODE_LETTER_SPACING,
                            text_color: Color::BLACK,
                            show_cursor: false,
                            keyboard_type: TextInputType::Number,
                            input_formatters: vec![InputFormatter::DigitsOnly, InputFormatter::SingleLine],
                            autocorrect: false,
                            enable_suggestions: false,
                            spell_check: false,
                            smart_dashes: false,
                            smart_quotes: false,
                            autofill_hints: vec!["one-time-code".into()],
                        ),
                    ],
                ),
            ],
        ),
        format!("Verification value: {}", shown(&code)),
    )
}
