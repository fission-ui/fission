use fission_core::env::ImeHandler;
use fission_ir::semantics::{
    TextCapitalization, TextFieldValidationState, TextInputAction, TextInputType,
};
use fission_ir::Semantics;
use fission_render::LayoutRect;
use raw_window_handle::{HasDisplayHandle, RawDisplayHandle};
use std::sync::{Arc, Mutex};
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::window::{ImePurpose, Window};

pub(crate) fn text_edit_command_from_ime_state(
    state: &winit::event::ImeTextState,
) -> Result<fission_core::TextEditCommand, &'static str> {
    let base = fission_core::TextPosition::from_utf16(&state.text, state.selection_start)
        .map_err(|_| "selection start is not a UTF-16 boundary")?;
    let extent = fission_core::TextPosition::from_utf16(&state.text, state.selection_end)
        .map_err(|_| "selection end is not a UTF-16 boundary")?;
    let composing = state
        .composing
        .map(|(start, end)| {
            let start = fission_core::TextPosition::from_utf16(&state.text, start)
                .map_err(|_| "composing start is not a UTF-16 boundary")?;
            let end = fission_core::TextPosition::from_utf16(&state.text, end)
                .map_err(|_| "composing end is not a UTF-16 boundary")?;
            Ok::<_, &'static str>(fission_core::TextRange::from_positions(start, end))
        })
        .transpose()?;

    Ok(fission_core::TextEditCommand::SetValue {
        value: fission_core::TextEditingValue {
            text: state.text.clone(),
            selection: fission_core::TextSelection {
                base,
                extent,
                affinity: fission_core::TextAffinity::Downstream,
            },
            composing,
        },
        source: fission_core::TextEditSource::Ime,
        phase: if state.composing.is_some() {
            fission_core::TextValuePhase::CompositionUpdated
        } else {
            fission_core::TextValuePhase::Committed
        },
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct TextInputConfig {
    pub name: Option<String>,
    pub autofill_group: Option<String>,
    pub text_input_type: TextInputType,
    pub multiline: bool,
    pub text_input_action: TextInputAction,
    pub text_capitalization: TextCapitalization,
    pub read_only: bool,
    pub disabled: bool,
    pub autocorrect: bool,
    pub enable_suggestions: bool,
    pub spell_check: bool,
    pub smart_dashes: bool,
    pub smart_quotes: bool,
    pub autofill_hints: Vec<String>,
    pub ime_purpose: ImePurpose,
    pub accessibility_label: Option<String>,
    /// Stable semantic owner of a custom text surface projected into the Web DOM.
    pub web_text_owner_id: Option<String>,
    pub required: bool,
    pub validation_state: TextFieldValidationState,
    pub validation_message: Option<String>,
}

impl TextInputConfig {
    pub(crate) fn from_semantics(semantics: &Semantics) -> Self {
        Self {
            name: semantics.text_field_name.clone(),
            autofill_group: semantics.autofill_group.clone(),
            text_input_type: semantics.text_input_type,
            multiline: semantics.multiline,
            text_input_action: semantics.text_input_action,
            text_capitalization: semantics.text_capitalization,
            read_only: semantics.read_only,
            disabled: semantics.disabled,
            autocorrect: semantics.autocorrect,
            enable_suggestions: semantics.enable_suggestions,
            spell_check: semantics.spell_check,
            smart_dashes: semantics.smart_dashes,
            smart_quotes: semantics.smart_quotes,
            autofill_hints: semantics.autofill_hints.clone(),
            ime_purpose: ime_purpose_for_semantics(semantics),
            accessibility_label: semantics.label.clone(),
            web_text_owner_id: None,
            required: semantics.required,
            validation_state: semantics.validation_state,
            validation_message: semantics.validation_message.clone(),
        }
    }

    fn allows_platform_editing(&self) -> bool {
        !self.read_only && !self.disabled
    }
}

fn ime_purpose_for_semantics(semantics: &Semantics) -> ImePurpose {
    let password_like_hint = semantics.autofill_hints.iter().any(|hint| {
        hint.trim()
            .chars()
            .filter_map(|ch| match ch {
                '-' | '_' => None,
                _ => Some(ch.to_ascii_lowercase()),
            })
            .collect::<String>()
            .contains("password")
    });
    if semantics.masked || password_like_hint {
        ImePurpose::Password
    } else {
        ImePurpose::Normal
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct ImeCursorArea {
    position: PhysicalPosition<f64>,
    size: PhysicalSize<u32>,
    scale_factor: f64,
}

impl ImeCursorArea {
    fn new(rect: LayoutRect, scale_factor: f64) -> Self {
        Self {
            position: PhysicalPosition::new(rect.x() as f64, rect.y() as f64),
            size: PhysicalSize::new(rect.width() as u32, rect.height() as u32),
            scale_factor,
        }
    }
}

#[derive(Default)]
struct ImeCursorAreaCache(Option<ImeCursorArea>);

impl ImeCursorAreaCache {
    fn update(&mut self, rect: LayoutRect, scale_factor: f64) -> Option<ImeCursorArea> {
        let area = ImeCursorArea::new(rect, scale_factor);
        if self.0 == Some(area) {
            return None;
        }
        self.0 = Some(area);
        Some(area)
    }

    fn clear(&mut self) {
        self.0 = None;
    }
}

#[derive(Default)]
struct ImeHandlerState {
    window: Option<Arc<Window>>,
    #[cfg(target_os = "android")]
    android_host: Option<Arc<crate::android_text_input::AndroidTextHost>>,
    #[cfg(target_os = "android")]
    android_editing: crate::android_text_input::EditingState,
    text_input_config: Option<TextInputConfig>,
    ime_allowed_requested: bool,
    cursor_area: ImeCursorAreaCache,
    #[cfg(target_os = "macos")]
    mac_view_id: Option<usize>,
    /// What the application asked the browser to keep, read from the window
    /// before any text field took focus.
    #[cfg(target_arch = "wasm32")]
    app_browser_defaults: Option<winit::platform::web::BrowserDefaults>,
}

#[cfg(any(target_arch = "wasm32", target_os = "android", target_os = "ios"))]
impl ImeHandlerState {
    fn publish_editing_value(&mut self, editing: winit::event::ImeTextState) {
        let Some(window) = self.window.as_ref() else {
            return;
        };
        #[cfg(target_os = "android")]
        if !effective_ime_allowed(self.ime_allowed_requested, self.text_input_config.as_ref())
            || !self.android_editing.should_publish(&editing)
        {
            return;
        }
        window.set_ime_state(editing);
    }
}

#[derive(Default)]
pub struct DesktopImeHandler {
    state: Mutex<ImeHandlerState>,
}

impl DesktopImeHandler {
    #[cfg(target_os = "android")]
    pub(crate) fn set_android_window(
        &self,
        window: Arc<Window>,
        app: &android_activity::AndroidApp,
    ) {
        let mut state = self.state.lock().expect("ime handler lock poisoned");
        state.android_host = Some(crate::android_text_input::AndroidTextHost::new(app));
        state.window = Some(window);
        sync_text_input_config(&mut state);
    }

    #[cfg(target_os = "android")]
    pub(crate) fn observe_android_state(&self, value: &winit::event::ImeTextState) {
        let mut state = self.state.lock().expect("ime handler lock poisoned");
        if state.android_host.is_some()
            && effective_ime_allowed(
                state.ime_allowed_requested,
                state.text_input_config.as_ref(),
            )
        {
            state.android_editing.observe(value);
        }
    }

    pub fn set_window(&self, window: Option<Arc<Window>>) {
        let mut state = self.state.lock().expect("ime handler lock poisoned");
        #[cfg(target_os = "android")]
        {
            state.android_host = None;
        }
        state.window = window;
        #[cfg(target_arch = "wasm32")]
        {
            state.app_browser_defaults = None;
        }
        sync_text_input_config(&mut state);
        #[cfg(target_arch = "wasm32")]
        if let Some(window) = state.window.as_ref() {
            sync_web_text_owner(window, None);
        }
    }

    pub fn set_text_input_config(&self, config: Option<TextInputConfig>) {
        let mut state = self.state.lock().expect("ime handler lock poisoned");
        if state.text_input_config != config {
            state.text_input_config = config;
            sync_text_input_config(&mut state);
        }
        #[cfg(target_arch = "wasm32")]
        if let Some(window) = state.window.as_ref() {
            sync_web_text_owner(
                window,
                web_text_owner_id(
                    state.text_input_config.as_ref(),
                    state.ime_allowed_requested,
                    true,
                ),
            );
        }
    }
}

impl Drop for DesktopImeHandler {
    fn drop(&mut self) {
        #[cfg(target_os = "macos")]
        if let Ok(mut state) = self.state.lock() {
            macos::clear_text_input_traits(state.mac_view_id.take());
        }
    }
}

impl ImeHandler for DesktopImeHandler {
    fn set_ime_allowed(&self, allowed: bool) {
        let mut state = self.state.lock().expect("ime handler lock poisoned");
        if state.ime_allowed_requested == allowed {
            return;
        }
        state.ime_allowed_requested = allowed;
        sync_text_input_config(&mut state);
        #[cfg(target_arch = "wasm32")]
        if let Some(window) = state.window.as_ref() {
            // Focus changes invalidate the old owner. The next refreshed
            // focused config will publish the new owner if one is active.
            sync_web_text_owner(window, None);
        }
    }

    fn set_ime_cursor_area(&self, rect: LayoutRect) {
        let mut state = self.state.lock().expect("ime handler lock poisoned");
        if !effective_ime_allowed(
            state.ime_allowed_requested,
            state.text_input_config.as_ref(),
        ) {
            return;
        }
        if let Some(window) = state.window.clone() {
            // On Wayland, sending a cursor area commits text-input state. The
            // compositor can acknowledge it with an empty preedit, which causes
            // another runtime IME sync. Do not feed that acknowledgement back
            // into another identical commit.
            let area = if matches!(
                window.display_handle().map(|handle| handle.as_raw()),
                Ok(RawDisplayHandle::Wayland(_))
            ) {
                state.cursor_area.update(rect, window.scale_factor())
            } else {
                Some(ImeCursorArea::new(rect, window.scale_factor()))
            };
            let Some(area) = area else {
                return;
            };
            window.set_ime_cursor_area(area.position, area.size);
            #[cfg(target_os = "android")]
            if let Some(host) = state.android_host.as_ref() {
                host.update_cursor_area(rect, window.scale_factor() as f32);
            }
        }
    }

    fn set_editing_value(&self, value: &fission_core::TextEditingValue) {
        #[cfg(any(target_arch = "wasm32", target_os = "android", target_os = "ios"))]
        {
            let Ok(base) = value.selection.base.utf16_offset(&value.text) else {
                return;
            };
            let Ok(extent) = value.selection.extent.utf16_offset(&value.text) else {
                return;
            };
            let composing = value.composing.and_then(|range| {
                Some((
                    range.start.utf16_offset(&value.text).ok()?,
                    range.end.utf16_offset(&value.text).ok()?,
                ))
            });
            let mut state = self.state.lock().expect("ime handler lock poisoned");
            state.publish_editing_value(winit::event::ImeTextState {
                text: value.text.clone(),
                selection_start: base,
                selection_end: extent,
                composing,
            });
        }
        #[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
        let _ = value;
    }
}

/// Prevent browser DOM editing while a Fission field has focus, while retaining
/// the browser-level command shortcuts the application opted into.
#[cfg(target_arch = "wasm32")]
fn sync_browser_keyboard(state: &mut ImeHandlerState) {
    use winit::platform::web::{BrowserDefaults, WindowExtWebSys};

    let editing = effective_ime_allowed(
        state.ime_allowed_requested,
        state.text_input_config.as_ref(),
    );
    let Some(window) = state.window.as_ref() else {
        return;
    };
    let app = *state
        .app_browser_defaults
        .get_or_insert_with(|| window.browser_defaults());
    let wanted = match editing && app.contains(BrowserDefaults::KEYBOARD) {
        true => without_keyboard_editing(app),
        false => app,
    };
    if window.browser_defaults() != wanted {
        window.set_browser_defaults(wanted);
    }
}

/// `defaults` with browser text editing and focus traversal disabled, but its
/// browser command shortcuts retained.
#[cfg(target_arch = "wasm32")]
fn without_keyboard_editing(
    defaults: winit::platform::web::BrowserDefaults,
) -> winit::platform::web::BrowserDefaults {
    use winit::platform::web::BrowserDefaults;
    let mut kept = [
        BrowserDefaults::POINTER,
        BrowserDefaults::TOUCH,
        BrowserDefaults::WHEEL,
        BrowserDefaults::CONTEXT_MENU,
        BrowserDefaults::CLIPBOARD,
    ]
    .into_iter()
    .filter(|flag| defaults.contains(*flag))
    .fold(BrowserDefaults::NONE, |kept, flag| kept | flag);
    if defaults.contains(BrowserDefaults::KEYBOARD) {
        kept |= BrowserDefaults::KEYBOARD_SHORTCUTS;
    }
    kept
}

fn sync_text_input_config(state: &mut ImeHandlerState) {
    // Re-enabling IME or changing input traits can reset platform state. The
    // next cursor sync must publish even if the new field uses the same area.
    state.cursor_area.clear();
    #[cfg(target_os = "android")]
    state.android_editing.clear();
    #[cfg(target_arch = "wasm32")]
    sync_browser_keyboard(state);
    if let Some(window) = state.window.as_ref() {
        let ime_allowed = effective_ime_allowed(
            state.ime_allowed_requested,
            state.text_input_config.as_ref(),
        );
        #[cfg(not(target_os = "android"))]
        window.set_ime_allowed(ime_allowed);
        let config = active_platform_config(state.text_input_config.as_ref());
        apply_text_input_config(
            window,
            config,
            #[cfg(target_os = "macos")]
            &mut state.mac_view_id,
        );
        #[cfg(target_os = "android")]
        {
            // GameActivity restarts input when showing the keyboard. Send the
            // field's EditorInfo first so a switch cannot reuse the last field's traits.
            window.set_ime_allowed(ime_allowed);
            if let Some(host) = state.android_host.as_ref() {
                let hints = config
                    .map(|config| config.autofill_hints.as_slice())
                    .unwrap_or_default();
                host.configure_autofill(hints, ime_allowed);
            }
        }
    } else {
        #[cfg(target_os = "macos")]
        macos::clear_text_input_traits(state.mac_view_id.take());
    }
}

#[cfg(any(target_arch = "wasm32", test))]
fn web_text_owner_id(
    config: Option<&TextInputConfig>,
    ime_allowed: bool,
    focused_config_refreshed: bool,
) -> Option<&str> {
    if !ime_allowed || !focused_config_refreshed {
        return None;
    }
    config
        .filter(|config| config.allows_platform_editing())
        .and_then(|config| config.web_text_owner_id.as_deref())
}

#[cfg(target_arch = "wasm32")]
fn sync_web_text_owner(window: &Window, owner_id: Option<&str>) {
    use winit::platform::web::WindowExtWebSys;

    let Some(document) = window.canvas().and_then(|canvas| canvas.owner_document()) else {
        return;
    };

    let mut marked = false;
    if let Some(owner_id) = owner_id {
        if let Some(active_element) = document.active_element() {
            if matches!(active_element.tag_name().as_str(), "TEXTAREA" | "INPUT")
                && active_element
                    .set_attribute("data-fission-text-owner", owner_id)
                    .is_ok()
            {
                marked = true;
            }
        }
    }

    if !marked {
        for selector in [
            "textarea[data-fission-text-owner]",
            "input[data-fission-text-owner]",
        ] {
            if let Ok(Some(element)) = document.query_selector(selector) {
                let _ = element.remove_attribute("data-fission-text-owner");
            }
        }
    }
}

fn effective_ime_allowed(requested: bool, config: Option<&TextInputConfig>) -> bool {
    requested
        && config
            .map(TextInputConfig::allows_platform_editing)
            .unwrap_or(true)
}

fn active_platform_config(config: Option<&TextInputConfig>) -> Option<&TextInputConfig> {
    config.filter(|config| config.allows_platform_editing())
}

fn apply_text_input_config(
    window: &Window,
    config: Option<&TextInputConfig>,
    #[cfg(target_os = "macos")] mac_view_id: &mut Option<usize>,
) {
    window.set_ime_purpose(config.map(|config| config.ime_purpose).unwrap_or_default());
    #[cfg(target_arch = "wasm32")]
    if let Some(config) = config {
        window.set_web_ime_configuration(web_ime_configuration(config));
        #[cfg(debug_assertions)]
        diagnose_web_unsupported(config);
    }
    #[cfg(any(target_os = "android", target_os = "ios"))]
    if let Some(config) = config {
        window.set_ime_configuration(mobile_ime_configuration(config));
        #[cfg(all(debug_assertions, target_os = "android"))]
        diagnose_android_unsupported(config);
        #[cfg(all(debug_assertions, target_os = "ios"))]
        diagnose_ios_unsupported(config);
    }
    #[cfg(target_os = "macos")]
    {
        macos::apply_text_input_traits(window, config, mac_view_id);
        #[cfg(debug_assertions)]
        if let Some(config) = config {
            diagnose_macos_unsupported(config);
        }
    }
    #[cfg(all(
        debug_assertions,
        not(target_arch = "wasm32"),
        not(any(target_os = "macos", target_os = "android", target_os = "ios"))
    ))]
    if let Some(config) = config {
        diagnose_unsupported_text_input_config(config);
    }
}

#[cfg(all(
    debug_assertions,
    not(target_arch = "wasm32"),
    not(any(target_os = "macos", target_os = "android", target_os = "ios"))
))]
fn diagnose_unsupported_text_input_config(config: &TextInputConfig) {
    report_unsupported(
        "keyboard_type",
        config.text_input_type != TextInputType::Text,
    );
    report_unsupported(
        "text_input_action",
        config.text_input_action != TextInputAction::Done,
    );
    report_unsupported(
        "text_capitalization",
        config.text_capitalization != TextCapitalization::None,
    );
    report_unsupported("autocorrect=false", !config.autocorrect);
    report_unsupported("enable_suggestions=false", !config.enable_suggestions);
    report_unsupported("spell_check=false", !config.spell_check);
    report_unsupported("smart_dashes=false", !config.smart_dashes);
    report_unsupported("smart_quotes=false", !config.smart_quotes);
    report_unsupported("autofill_hints", !config.autofill_hints.is_empty());
}

#[cfg(debug_assertions)]
fn report_unsupported(name: &'static str, configured: bool) {
    use std::collections::HashSet;
    use std::sync::{Mutex, OnceLock};

    static REPORTED: OnceLock<Mutex<HashSet<(&'static str, &'static str)>>> = OnceLock::new();
    if configured
        && REPORTED
            .get_or_init(|| Mutex::new(HashSet::new()))
            .lock()
            .expect("text input diagnostic lock poisoned")
            .insert((std::env::consts::OS, name))
    {
        log::warn!(
            "Fission text input configuration `{name}` is not implemented by the {} shell adapter; the host default remains active",
            std::env::consts::OS
        );
    }
}

#[cfg(all(debug_assertions, target_os = "macos"))]
fn diagnose_macos_unsupported(config: &TextInputConfig) {
    report_unsupported(
        "keyboard_type",
        config.text_input_type != TextInputType::Text,
    );
    report_unsupported(
        "text_input_action",
        config.text_input_action != TextInputAction::Done,
    );
    report_unsupported(
        "text_capitalization",
        config.text_capitalization != TextCapitalization::None,
    );
    report_unsupported("autofill_hints", !config.autofill_hints.is_empty());
}

#[cfg(all(debug_assertions, target_os = "android"))]
fn diagnose_android_unsupported(config: &TextInputConfig) {
    report_unsupported(
        "spell_check=false with suggestions enabled",
        !config.spell_check && config.enable_suggestions,
    );
    report_unsupported("smart_dashes=false", !config.smart_dashes);
    report_unsupported("smart_quotes=false", !config.smart_quotes);
}

#[cfg(all(debug_assertions, target_os = "ios"))]
fn diagnose_ios_unsupported(config: &TextInputConfig) {
    report_unsupported(
        "enable_suggestions=false with autocorrect enabled",
        !config.enable_suggestions && config.autocorrect,
    );
}

#[cfg(all(debug_assertions, target_arch = "wasm32"))]
fn diagnose_web_unsupported(config: &TextInputConfig) {
    report_unsupported(
        "enable_suggestions=false with autocorrect enabled",
        !config.enable_suggestions && config.autocorrect,
    );
    // Disabling browser autocorrection also disables its smart substitution
    // path. Only diagnose the two finer hints when autocorrection remains on
    // and the browser cannot honor them independently.
    report_unsupported(
        "smart_dashes=false",
        web_smart_hint_needs_advisory(config.autocorrect, config.smart_dashes),
    );
    report_unsupported(
        "smart_quotes=false",
        web_smart_hint_needs_advisory(config.autocorrect, config.smart_quotes),
    );
}

#[cfg(any(target_arch = "wasm32", test))]
fn web_smart_hint_needs_advisory(autocorrect: bool, hint_enabled: bool) -> bool {
    autocorrect && !hint_enabled
}

#[cfg(any(target_os = "android", target_os = "ios", test))]
fn mobile_ime_configuration(config: &TextInputConfig) -> winit::window::ImeConfiguration {
    use winit::window::{ImeAction, ImeCapitalization, ImeConfiguration, ImeInputType};

    let input_type = if config.multiline || config.text_input_type == TextInputType::Multiline {
        ImeInputType::Multiline
    } else {
        match config.text_input_type {
            TextInputType::Text => ImeInputType::Text,
            TextInputType::Multiline => ImeInputType::Multiline,
            TextInputType::Number => ImeInputType::Number,
            TextInputType::EmailAddress => ImeInputType::Email,
            TextInputType::Url => ImeInputType::Url,
            TextInputType::Phone => ImeInputType::Phone,
            TextInputType::Name => ImeInputType::Name,
        }
    };
    let action = match config.text_input_action {
        TextInputAction::Done | TextInputAction::EmergencyCall => ImeAction::Done,
        TextInputAction::Go | TextInputAction::Route | TextInputAction::Join => ImeAction::Go,
        TextInputAction::Search => ImeAction::Search,
        TextInputAction::Send => ImeAction::Send,
        TextInputAction::Next => ImeAction::Next,
        TextInputAction::Previous => ImeAction::Previous,
        TextInputAction::Continue | TextInputAction::Newline => ImeAction::Newline,
    };
    let capitalization = match config.text_capitalization {
        TextCapitalization::None => ImeCapitalization::None,
        TextCapitalization::Characters => ImeCapitalization::Characters,
        TextCapitalization::Words => ImeCapitalization::Words,
        TextCapitalization::Sentences => ImeCapitalization::Sentences,
    };
    ImeConfiguration {
        input_type,
        action,
        capitalization,
        autocorrect: config.autocorrect,
        suggestions: config.enable_suggestions,
        spellcheck: config.spell_check,
        smart_dashes: config.smart_dashes,
        smart_quotes: config.smart_quotes,
        secure: config.ime_purpose == ImePurpose::Password,
        autofill_hints: config.autofill_hints.clone(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg(any(target_arch = "wasm32", test))]
struct WebImeAttributes {
    name: String,
    input_mode: String,
    enter_key_hint: String,
    autocomplete: String,
    autocapitalize: String,
    autocorrect: bool,
    spellcheck: bool,
    secure: bool,
    aria_label: String,
    required: bool,
    invalid: bool,
    aria_description: String,
}

#[cfg(any(target_arch = "wasm32", test))]
fn web_ime_attributes(config: &TextInputConfig) -> WebImeAttributes {
    let input_mode = match config.text_input_type {
        TextInputType::Text | TextInputType::Multiline | TextInputType::Name => "text",
        TextInputType::Number => "decimal",
        TextInputType::EmailAddress => "email",
        TextInputType::Url => "url",
        TextInputType::Phone => "tel",
    };
    let enter_key_hint = match config.text_input_action {
        TextInputAction::Done => "done",
        TextInputAction::Go | TextInputAction::Route => "go",
        TextInputAction::Search => "search",
        TextInputAction::Send | TextInputAction::EmergencyCall => "send",
        TextInputAction::Next => "next",
        TextInputAction::Previous => "previous",
        TextInputAction::Continue | TextInputAction::Join | TextInputAction::Newline => "enter",
    };
    let autocapitalize = match config.text_capitalization {
        TextCapitalization::None => "none",
        TextCapitalization::Characters => "characters",
        TextCapitalization::Words => "words",
        TextCapitalization::Sentences => "sentences",
    };
    let autocomplete = web_autocomplete(config);
    WebImeAttributes {
        name: config.name.clone().unwrap_or_default(),
        input_mode: input_mode.into(),
        enter_key_hint: enter_key_hint.into(),
        autocomplete,
        autocapitalize: autocapitalize.into(),
        autocorrect: config.autocorrect,
        spellcheck: config.spell_check,
        secure: config.ime_purpose == ImePurpose::Password,
        aria_label: config.accessibility_label.clone().unwrap_or_default(),
        required: config.required,
        invalid: config.validation_state == TextFieldValidationState::Invalid,
        aria_description: config.validation_message.clone().unwrap_or_default(),
    }
}

#[cfg(target_arch = "wasm32")]
fn web_ime_configuration(config: &TextInputConfig) -> winit::window::WebImeConfiguration {
    let attributes = web_ime_attributes(config);
    winit::window::WebImeConfiguration {
        name: attributes.name,
        input_mode: attributes.input_mode,
        enter_key_hint: attributes.enter_key_hint,
        autocomplete: attributes.autocomplete,
        autocapitalize: attributes.autocapitalize,
        autocorrect: attributes.autocorrect,
        spellcheck: attributes.spellcheck,
        secure: attributes.secure,
        aria_label: attributes.aria_label,
        required: attributes.required,
        invalid: attributes.invalid,
        aria_description: attributes.aria_description,
    }
}

#[cfg(any(target_arch = "wasm32", test))]
fn web_autocomplete(config: &TextInputConfig) -> String {
    let mut autocomplete = Vec::new();
    if let Some(group) = config.autofill_group.as_deref() {
        let normalized = group
            .chars()
            .map(|ch| {
                if ch.is_ascii_alphanumeric() || ch == '-' {
                    ch
                } else {
                    '-'
                }
            })
            .collect::<String>();
        if !normalized.is_empty() {
            autocomplete.push(format!("section-{normalized}"));
        }
    }
    autocomplete.extend(config.autofill_hints.iter().cloned());
    autocomplete.join(" ")
}

#[cfg(target_os = "macos")]
mod macos {
    use super::TextInputConfig;
    use cocoa::base::{id, nil};
    use objc::runtime::{class_addMethod, object_getClass, Class, Object, Sel};
    use objc::{msg_send, sel, sel_impl};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use std::collections::{HashMap, HashSet};
    use std::sync::{Mutex, OnceLock};
    use winit::window::Window;

    const TRAIT_DEFAULT: isize = 0;
    const TRAIT_NO: isize = 1;
    const TRAIT_YES: isize = 2;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct MacTextInputTraits {
        autocorrection_type: isize,
        spell_checking_type: isize,
        smart_quotes_type: isize,
        smart_dashes_type: isize,
        text_completion_type: isize,
    }

    impl Default for MacTextInputTraits {
        fn default() -> Self {
            Self {
                autocorrection_type: TRAIT_DEFAULT,
                spell_checking_type: TRAIT_DEFAULT,
                smart_quotes_type: TRAIT_DEFAULT,
                smart_dashes_type: TRAIT_DEFAULT,
                text_completion_type: TRAIT_DEFAULT,
            }
        }
    }

    impl From<&TextInputConfig> for MacTextInputTraits {
        fn from(config: &TextInputConfig) -> Self {
            Self {
                autocorrection_type: trait_flag(config.autocorrect),
                spell_checking_type: trait_flag(config.spell_check),
                smart_quotes_type: trait_flag(config.smart_quotes),
                smart_dashes_type: trait_flag(config.smart_dashes),
                text_completion_type: trait_flag(config.enable_suggestions),
            }
        }
    }

    pub(super) fn apply_text_input_traits(
        window: &Window,
        config: Option<&TextInputConfig>,
        active_view_id: &mut Option<usize>,
    ) {
        let Some(view) = ns_view_from_window(window) else {
            clear_text_input_traits(active_view_id.take());
            return;
        };
        ensure_trait_bridge(view);

        let view_id = view as usize;
        if let Some(previous_view_id) = active_view_id.replace(view_id) {
            if previous_view_id != view_id {
                traits_by_view()
                    .lock()
                    .expect("macos text input traits lock poisoned")
                    .remove(&previous_view_id);
            }
        }

        let mut traits = traits_by_view()
            .lock()
            .expect("macos text input traits lock poisoned");
        if let Some(config) = config {
            traits.insert(view_id, MacTextInputTraits::from(config));
        } else {
            traits.remove(&view_id);
        }
        drop(traits);

        unsafe {
            let input_context: id = msg_send![view, inputContext];
            if input_context != nil {
                let _: () = msg_send![input_context, activate];
                let _: () = msg_send![input_context, invalidateCharacterCoordinates];
            }
        }
    }

    pub(super) fn clear_text_input_traits(view_id: Option<usize>) {
        if let Some(view_id) = view_id {
            traits_by_view()
                .lock()
                .expect("macos text input traits lock poisoned")
                .remove(&view_id);
        }
    }

    fn ns_view_from_window(window: &Window) -> Option<id> {
        let handle = window.window_handle().ok()?;
        match handle.as_raw() {
            RawWindowHandle::AppKit(handle) => Some(handle.ns_view.as_ptr() as id),
            _ => None,
        }
    }

    fn ensure_trait_bridge(view: id) {
        // Winit's AppKit view does not expose these optional traits, so we add
        // lightweight getters on its runtime class and back them with our map.
        let class = unsafe { object_getClass(view.cast::<Object>()) as *mut Class };
        let class_id = class as usize;
        let mut installed = installed_classes()
            .lock()
            .expect("macos text input bridge lock poisoned");
        if !installed.insert(class_id) {
            return;
        }

        unsafe {
            let encoding = b"q@:\0".as_ptr().cast();
            let _ = class_addMethod(
                class,
                sel!(autocorrectionType),
                method_imp(autocorrection_type),
                encoding,
            );
            let _ = class_addMethod(
                class,
                sel!(spellCheckingType),
                method_imp(spell_checking_type),
                encoding,
            );
            let _ = class_addMethod(
                class,
                sel!(smartQuotesType),
                method_imp(smart_quotes_type),
                encoding,
            );
            let _ = class_addMethod(
                class,
                sel!(smartDashesType),
                method_imp(smart_dashes_type),
                encoding,
            );
            let _ = class_addMethod(
                class,
                sel!(textCompletionType),
                method_imp(text_completion_type),
                encoding,
            );
        }
    }

    fn traits_by_view() -> &'static Mutex<HashMap<usize, MacTextInputTraits>> {
        static TRAITS: OnceLock<Mutex<HashMap<usize, MacTextInputTraits>>> = OnceLock::new();
        TRAITS.get_or_init(|| Mutex::new(HashMap::new()))
    }

    fn installed_classes() -> &'static Mutex<HashSet<usize>> {
        static INSTALLED: OnceLock<Mutex<HashSet<usize>>> = OnceLock::new();
        INSTALLED.get_or_init(|| Mutex::new(HashSet::new()))
    }

    fn trait_flag(enabled: bool) -> isize {
        if enabled {
            TRAIT_YES
        } else {
            TRAIT_NO
        }
    }

    fn method_imp(func: unsafe extern "C" fn(&Object, Sel) -> isize) -> objc::runtime::Imp {
        unsafe { std::mem::transmute(func) }
    }

    fn traits_for(view: &Object) -> MacTextInputTraits {
        traits_by_view()
            .lock()
            .expect("macos text input traits lock poisoned")
            .get(&(view as *const Object as usize))
            .copied()
            .unwrap_or_default()
    }

    unsafe extern "C" fn autocorrection_type(view: &Object, _: Sel) -> isize {
        traits_for(view).autocorrection_type
    }

    unsafe extern "C" fn spell_checking_type(view: &Object, _: Sel) -> isize {
        traits_for(view).spell_checking_type
    }

    unsafe extern "C" fn smart_quotes_type(view: &Object, _: Sel) -> isize {
        traits_for(view).smart_quotes_type
    }

    unsafe extern "C" fn smart_dashes_type(view: &Object, _: Sel) -> isize {
        traits_for(view).smart_dashes_type
    }

    unsafe extern "C" fn text_completion_type(view: &Object, _: Sel) -> isize {
        traits_for(view).text_completion_type
    }
}

#[cfg(test)]
mod tests {
    use super::{
        active_platform_config, effective_ime_allowed, mobile_ime_configuration,
        text_edit_command_from_ime_state, web_autocomplete, web_ime_attributes,
        web_smart_hint_needs_advisory, web_text_owner_id, ImeCursorAreaCache, TextInputConfig,
    };
    use fission_core::{TextEditCommand, TextEditSource};
    use fission_ir::semantics::{TextInputAction, TextInputType};
    use fission_ir::Semantics;
    use winit::window::ImePurpose;

    #[test]
    fn identical_ime_cursor_areas_do_not_republish() {
        let mut cache = ImeCursorAreaCache::default();
        let rect = fission_render::LayoutRect::new(10.0, 20.0, 1.0, 24.0);
        assert!(cache.update(rect, 1.0).is_some());
        for _ in 0..100 {
            assert!(cache.update(rect, 1.0).is_none());
        }
    }

    #[test]
    fn changed_ime_cursor_geometry_and_scale_are_published() {
        let mut cache = ImeCursorAreaCache::default();
        for (rect, scale) in [
            (fission_render::LayoutRect::new(10.0, 20.0, 1.0, 24.0), 1.0),
            (fission_render::LayoutRect::new(11.0, 20.0, 1.0, 24.0), 1.0),
            (fission_render::LayoutRect::new(11.0, 21.0, 1.0, 24.0), 1.0),
            (fission_render::LayoutRect::new(11.0, 21.0, 2.0, 24.0), 1.0),
            (fission_render::LayoutRect::new(11.0, 21.0, 2.0, 25.0), 1.0),
            (fission_render::LayoutRect::new(11.0, 21.0, 2.0, 25.0), 2.0),
        ] {
            assert!(cache.update(rect, scale).is_some());
            assert!(cache.update(rect, scale).is_none());
        }
    }

    #[test]
    fn ime_cursor_cache_reset_republishes_same_geometry() {
        let mut cache = ImeCursorAreaCache::default();
        let rect = fission_render::LayoutRect::new(10.0, 20.0, 1.0, 24.0);
        assert!(cache.update(rect, 1.0).is_some());
        cache.clear();
        assert!(cache.update(rect, 1.0).is_some());
    }

    #[test]
    fn ime_configuration_changes_reset_cursor_cache() {
        let handler = super::DesktopImeHandler::default();
        let rect = fission_render::LayoutRect::new(10.0, 20.0, 1.0, 24.0);
        let remember_area = || {
            assert!(handler
                .state
                .lock()
                .unwrap()
                .cursor_area
                .update(rect, 1.0)
                .is_some());
        };
        remember_area();
        handler.set_window(None);
        remember_area();
        handler.set_text_input_config(Some(TextInputConfig::default()));
        remember_area();
        fission_core::env::ImeHandler::set_ime_allowed(&handler, true);
        remember_area();
        fission_core::env::ImeHandler::set_ime_allowed(&handler, false);
        remember_area();
    }

    #[test]
    fn text_input_config_copies_runtime_semantics() {
        let semantics = Semantics {
            masked: false,
            text_input_type: TextInputType::EmailAddress,
            text_input_action: TextInputAction::Search,
            read_only: true,
            autocorrect: false,
            enable_suggestions: false,
            spell_check: false,
            smart_dashes: false,
            smart_quotes: true,
            autofill_hints: vec!["email".into()],
            ..Semantics::default()
        };

        let config = TextInputConfig::from_semantics(&semantics);
        assert_eq!(config.text_input_type, TextInputType::EmailAddress);
        assert_eq!(config.text_input_action, TextInputAction::Search);
        assert!(config.read_only);
        assert!(!config.disabled);
        assert!(!config.autocorrect);
        assert!(!config.enable_suggestions);
        assert!(!config.spell_check);
        assert!(!config.smart_dashes);
        assert!(config.smart_quotes);
        assert_eq!(config.autofill_hints, ["email"]);
        assert_eq!(config.ime_purpose, ImePurpose::Normal);
    }

    #[test]
    fn password_autofill_hints_set_password_purpose() {
        let semantics = Semantics {
            autofill_hints: vec!["new-password".into()],
            ..Semantics::default()
        };

        let config = TextInputConfig::from_semantics(&semantics);
        assert_eq!(config.ime_purpose, ImePurpose::Password);
    }

    #[test]
    fn browser_autofill_keeps_section_identity_and_field_hints() {
        let semantics = Semantics {
            text_field_name: Some("email".into()),
            autofill_group: Some("billing address".into()),
            autofill_hints: vec!["email".into()],
            ..Semantics::default()
        };
        let config = TextInputConfig::from_semantics(&semantics);

        assert_eq!(config.name.as_deref(), Some("email"));
        assert_eq!(web_autocomplete(&config), "section-billing-address email");
    }

    #[test]
    fn browser_ime_config_carries_accessible_name_and_input_constraints() {
        let config = TextInputConfig::from_semantics(&Semantics {
            label: Some("Canvas body".into()),
            text_field_name: Some("body".into()),
            text_input_type: TextInputType::EmailAddress,
            text_input_action: TextInputAction::Search,
            multiline: false,
            autocorrect: false,
            spell_check: false,
            ..Semantics::default()
        });

        let browser = web_ime_attributes(&config);
        assert_eq!(browser.aria_label, "Canvas body");
        assert_eq!(browser.name, "body");
        assert_eq!(browser.input_mode, "email");
        assert_eq!(browser.enter_key_hint, "search");
        assert!(!browser.autocorrect);
        assert!(!browser.spellcheck);
    }

    #[test]
    fn browser_text_owner_marker_is_limited_to_editable_custom_owner() {
        let custom = TextInputConfig {
            web_text_owner_id: Some("WidgetId(7)".into()),
            ..TextInputConfig::default()
        };
        assert_eq!(
            web_text_owner_id(Some(&custom), true, true),
            Some("WidgetId(7)")
        );
        assert_eq!(web_text_owner_id(Some(&custom), false, true), None);
        assert_eq!(web_text_owner_id(Some(&custom), true, false), None);

        let read_only = TextInputConfig {
            read_only: true,
            ..custom.clone()
        };
        assert_eq!(web_text_owner_id(Some(&read_only), true, true), None);

        let ordinary = TextInputConfig::default();
        assert_eq!(web_text_owner_id(Some(&ordinary), true, true), None);
        assert_eq!(web_text_owner_id(None, true, true), None);
    }

    #[test]
    fn disabled_web_autocorrection_also_satisfies_disabled_smart_hints() {
        assert!(!web_smart_hint_needs_advisory(false, false));
        assert!(!web_smart_hint_needs_advisory(false, true));
        assert!(!web_smart_hint_needs_advisory(true, true));
        assert!(web_smart_hint_needs_advisory(true, false));
    }

    #[test]
    fn platform_editing_is_disabled_for_non_editable_fields() {
        let read_only = TextInputConfig::from_semantics(&Semantics {
            read_only: true,
            ..Semantics::default()
        });
        let disabled = TextInputConfig::from_semantics(&Semantics {
            disabled: true,
            ..Semantics::default()
        });
        let editable = TextInputConfig::from_semantics(&Semantics::default());

        assert!(!read_only.allows_platform_editing());
        assert!(!disabled.allows_platform_editing());
        assert!(editable.allows_platform_editing());

        assert!(!effective_ime_allowed(true, Some(&read_only)));
        assert!(!effective_ime_allowed(true, Some(&disabled)));
        assert!(effective_ime_allowed(true, Some(&editable)));
        assert!(!effective_ime_allowed(false, Some(&editable)));
        assert!(effective_ime_allowed(true, None));

        assert!(active_platform_config(Some(&read_only)).is_none());
        assert!(active_platform_config(Some(&disabled)).is_none());
        assert!(active_platform_config(Some(&editable)).is_some());
    }

    #[test]
    fn ime_cursor_updates_follow_effective_editability() {
        let read_only = TextInputConfig::from_semantics(&Semantics {
            read_only: true,
            ..Semantics::default()
        });
        let editable = TextInputConfig::from_semantics(&Semantics::default());

        assert!(!effective_ime_allowed(true, Some(&read_only)));
        assert!(effective_ime_allowed(true, Some(&editable)));
    }

    #[test]
    fn complete_platform_state_converts_utf16_selection_and_composition() {
        let command = text_edit_command_from_ime_state(&winit::event::ImeTextState {
            text: "A🙂世".into(),
            selection_start: 4,
            selection_end: 1,
            composing: Some((1, 3)),
        })
        .expect("valid platform text state");

        let TextEditCommand::SetValue {
            value,
            source,
            phase,
        } = command
        else {
            panic!("platform state must become a complete SetValue command");
        };
        assert_eq!(value.text, "A🙂世");
        assert_eq!(source, TextEditSource::Ime);
        assert_eq!(phase, fission_core::TextValuePhase::CompositionUpdated);
        assert_eq!(value.selection.base.utf16_offset(&value.text).unwrap(), 4);
        assert_eq!(value.selection.extent.utf16_offset(&value.text).unwrap(), 1);
        let composing = value.composing.expect("composition");
        assert_eq!(composing.start.utf16_offset(&value.text).unwrap(), 1);
        assert_eq!(composing.end.utf16_offset(&value.text).unwrap(), 3);
    }

    #[test]
    fn complete_platform_state_rejects_surrogate_splitting_offsets() {
        let result = text_edit_command_from_ime_state(&winit::event::ImeTextState {
            text: "A🙂B".into(),
            selection_start: 2,
            selection_end: 2,
            composing: None,
        });
        assert_eq!(
            result.unwrap_err(),
            "selection start is not a UTF-16 boundary"
        );
    }

    #[test]
    fn mobile_configuration_maps_keyboard_actions_and_secure_autofill() {
        use fission_ir::semantics::TextCapitalization;
        use winit::window::{ImeAction, ImeCapitalization, ImeInputType};

        for (action, expected) in [
            (TextInputAction::Done, ImeAction::Done),
            (TextInputAction::Go, ImeAction::Go),
            (TextInputAction::Search, ImeAction::Search),
            (TextInputAction::Send, ImeAction::Send),
            (TextInputAction::Next, ImeAction::Next),
            (TextInputAction::Previous, ImeAction::Previous),
            (TextInputAction::Newline, ImeAction::Newline),
        ] {
            let config = TextInputConfig {
                text_input_action: action,
                ..TextInputConfig::default()
            };
            assert_eq!(mobile_ime_configuration(&config).action, expected);
        }

        let config = TextInputConfig {
            text_input_type: TextInputType::EmailAddress,
            text_capitalization: TextCapitalization::Words,
            ime_purpose: ImePurpose::Password,
            autofill_hints: vec!["username".into(), "current-password".into()],
            autocorrect: false,
            enable_suggestions: false,
            spell_check: false,
            smart_dashes: false,
            smart_quotes: false,
            ..TextInputConfig::default()
        };
        let mapped = mobile_ime_configuration(&config);
        assert_eq!(mapped.input_type, ImeInputType::Email);
        assert_eq!(mapped.capitalization, ImeCapitalization::Words);
        assert!(mapped.secure);
        assert_eq!(mapped.autofill_hints, config.autofill_hints);
        assert!(!mapped.autocorrect);
        assert!(!mapped.suggestions);
        assert!(!mapped.spellcheck);
        assert!(!mapped.smart_dashes);
        assert!(!mapped.smart_quotes);
    }
}
