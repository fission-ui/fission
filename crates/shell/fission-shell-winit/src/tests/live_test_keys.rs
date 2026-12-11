use crate::{
    fission_key_down_event, live_test_keyboard_text, parse_key_code, winit_named_key_code,
};
use fission_core::event::{InputEvent, KeyCode, KeyEvent};

#[test]
fn live_test_key_text_uses_the_same_conversion_as_native_input() {
    use fission_core::event::{MOD_ALT, MOD_CTRL, MOD_SHIFT, MOD_SUPER};

    for (name, modifiers, expected_text) in [
        ("k", 0, Some("k")),
        ("K", MOD_SHIFT, Some("K")),
        ("7", 0, Some("7")),
        ("é", 0, Some("é")),
        ("中", 0, Some("中")),
        ("😀", 0, Some("😀")),
        ("É", MOD_SHIFT, Some("É")),
        ("é", MOD_CTRL, None),
        ("d", MOD_CTRL, None),
        ("f", MOD_ALT, None),
        ("p", MOD_SUPER, None),
        ("F3", MOD_SHIFT, None),
        ("Enter", 0, None),
        ("Space", 0, None),
    ] {
        let key = parse_key_code(name).expect("fixture key is supported");
        let text = live_test_keyboard_text(&key, name, modifiers);
        assert_eq!(
            fission_key_down_event(key.clone(), modifiers, text),
            match expected_text {
                Some(text) => InputEvent::Keyboard(KeyEvent::DownWithText {
                    key_code: key,
                    modifiers,
                    text: text.into(),
                }),
                None => InputEvent::Keyboard(KeyEvent::Down {
                    key_code: key,
                    modifiers,
                }),
            },
            "{name} with modifiers {modifiers}"
        );
    }
}

#[test]
fn live_test_key_names_accept_one_unicode_scalar_without_normalizing_it() {
    for (name, character) in [("é", 'é'), ("中", '中'), ("😀", '😀')] {
        assert_eq!(parse_key_code(name), Some(KeyCode::Char(character)));
    }
    for name in ["", "ab", "e\u{301}", "🇨🇦"] {
        assert_eq!(parse_key_code(name), None, "{name}");
    }
}

#[test]
fn test_control_shift_key_is_not_misread_as_space() {
    assert_eq!(parse_key_code("Shift"), Some(KeyCode::Shift));
    assert_eq!(parse_key_code("ShiftLeft"), Some(KeyCode::Shift));
    assert_eq!(parse_key_code("ShiftRight"), Some(KeyCode::Shift));
}

#[test]
fn insert_named_key_maps_to_public_insert_code() {
    assert_eq!(
        winit_named_key_code(&winit::keyboard::NamedKey::Insert),
        Some(KeyCode::Insert)
    );
    assert_eq!(parse_key_code("Insert"), Some(KeyCode::Insert));
}

#[test]
fn function_keys_keep_the_same_identity_in_winit_and_live_test() {
    use winit::keyboard::NamedKey;

    for (name, named, key_code) in [
        ("F1", NamedKey::F1, KeyCode::F1),
        ("F2", NamedKey::F2, KeyCode::F2),
        ("F3", NamedKey::F3, KeyCode::F3),
        ("F4", NamedKey::F4, KeyCode::F4),
        ("F5", NamedKey::F5, KeyCode::F5),
        ("F6", NamedKey::F6, KeyCode::F6),
        ("F7", NamedKey::F7, KeyCode::F7),
        ("F8", NamedKey::F8, KeyCode::F8),
        ("F9", NamedKey::F9, KeyCode::F9),
        ("F10", NamedKey::F10, KeyCode::F10),
        ("F11", NamedKey::F11, KeyCode::F11),
        ("F12", NamedKey::F12, KeyCode::F12),
        ("F13", NamedKey::F13, KeyCode::F13),
        ("F14", NamedKey::F14, KeyCode::F14),
        ("F15", NamedKey::F15, KeyCode::F15),
        ("F16", NamedKey::F16, KeyCode::F16),
        ("F17", NamedKey::F17, KeyCode::F17),
        ("F18", NamedKey::F18, KeyCode::F18),
        ("F19", NamedKey::F19, KeyCode::F19),
        ("F20", NamedKey::F20, KeyCode::F20),
        ("F21", NamedKey::F21, KeyCode::F21),
        ("F22", NamedKey::F22, KeyCode::F22),
        ("F23", NamedKey::F23, KeyCode::F23),
        ("F24", NamedKey::F24, KeyCode::F24),
    ] {
        assert_eq!(winit_named_key_code(&named), Some(key_code.clone()));
        assert_eq!(parse_key_code(name), Some(key_code));
    }
    for name in ["F0", "F03", "F+3", "F25"] {
        assert_eq!(parse_key_code(name), None);
    }
    assert_eq!(winit_named_key_code(&NamedKey::F25), None);
}
