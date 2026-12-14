use crate::authoring::Lower;
use crate::env::{Env, RuntimeState};
use crate::hit_test::find_next_focus_node;
use crate::lowering::LoweringContext;
use crate::ui::Widget;
use crate::{InputEvent, KeyCode, KeyEvent, Runtime};
use fission_core::Op;
use fission_ir::{semantics::Role, Semantics};
use fission_layout::{LayoutSize, LayoutSnapshot};

#[test]
fn test_explicit_focus_order() {
    let env = Env::default();
    let runtime_state = RuntimeState::default();

    // Default order (tree): B1, B2, B3
    // Explicit order: B2(1), B1(2), B3(3)

    fn button_with_focus(index: i32) -> Widget {
        fission_core::authoring::custom_widget(
            format!("Button({})", index),
            FocusButtonInternalLowerer { index },
        )
    }

    #[derive(Debug)]
    struct FocusButtonInternalLowerer {
        index: i32,
    }
    impl fission_core::internal::LowerWidget for FocusButtonInternalLowerer {
        fn lower_dyn(
            &self,
            cx: &mut fission_core::internal::LoweringContext,
        ) -> fission_ir::WidgetId {
            let id = cx.next_node_id();
            let s = Semantics {
                role: Role::Button,
                focusable: true,
                focus_index: Some(self.index),
                text_input_type: fission_ir::semantics::TextInputType::Text,
                text_input_action: fission_ir::semantics::TextInputAction::Done,
                text_capitalization: fission_ir::semantics::TextCapitalization::None,
                max_length: None,
                max_length_enforcement: fission_ir::semantics::MaxLengthEnforcement::Enforced,
                input_formatters: Vec::new(),
                autocorrect: true,
                enable_suggestions: true,
                spell_check: true,
                smart_dashes: true,
                smart_quotes: true,
                autofill_hints: Vec::new(),
                capture_tab: false,
                auto_indent: false,
                ..Default::default()
            };
            fission_core::internal::IrBuilder::new(id, Op::Semantics(s)).build(cx)
        }
        fn stable_key(&self) -> u64 {
            self.index as u64
        }
    }

    let root = crate::ui::widgets::column::Column {
        children: vec![
            button_with_focus(2),
            button_with_focus(1),
            button_with_focus(3),
        ],
        ..Default::default()
    };

    let mut cx = LoweringContext::new(&env, &runtime_state, None, None);
    let root_id = root.lower(&mut cx);
    cx.ir.root = Some(root_id);

    // Identify focusable nodes by their index
    let mut b_index1_id = None;
    let mut b_index2_id = None;
    let mut b_index3_id = None;

    for (id, node) in &cx.ir.nodes {
        if let Op::Semantics(s) = &node.op {
            match s.focus_index {
                Some(1) => b_index1_id = Some(*id),
                Some(2) => b_index2_id = Some(*id),
                Some(3) => b_index3_id = Some(*id),
                _ => {}
            }
        }
    }

    let b_index1_id = b_index1_id.expect("B(1) not found");
    let b_index2_id = b_index2_id.expect("B(2) not found");
    let b_index3_id = b_index3_id.expect("B(3) not found");

    let all_nodes = crate::hit_test::get_all_focusable_nodes(&cx.ir);
    println!("DEBUG: all_focusable_nodes: {:?}", all_nodes);
    println!(
        "DEBUG: B(1): {:?}, B(2): {:?}, B(3): {:?}",
        b_index1_id, b_index2_id, b_index3_id
    );

    // Tab from B(index 1) should go to B(index 2)
    let next = find_next_focus_node(&cx.ir, Some(b_index1_id), false);
    assert_eq!(next, Some(b_index2_id), "Tab from B(1) should go to B(2)");

    // Tab from B(index 2) should go to B(index 3)
    let next = find_next_focus_node(&cx.ir, Some(b_index2_id), false);
    assert_eq!(next, Some(b_index3_id), "Tab from B(2) should go to B(3)");

    // Tab from B(index 3) should cycle back to B(index 1)
    let next = find_next_focus_node(&cx.ir, Some(b_index3_id), false);
    assert_eq!(
        next,
        Some(b_index1_id),
        "Tab from B(3) should cycle to B(1)"
    );
}

#[test]
fn arrow_keys_enter_and_traverse_focus_order_without_prior_focus() {
    let env = Env::default();
    let runtime_state = RuntimeState::default();

    #[derive(Debug)]
    struct FocusButtonInternalLowerer {
        index: i32,
    }

    impl fission_core::internal::LowerWidget for FocusButtonInternalLowerer {
        fn lower_dyn(
            &self,
            cx: &mut fission_core::internal::LoweringContext,
        ) -> fission_ir::WidgetId {
            let id = cx.next_node_id();
            let semantics = Semantics {
                role: Role::Button,
                focusable: true,
                focus_index: Some(self.index),
                ..Default::default()
            };
            fission_core::internal::IrBuilder::new(id, Op::Semantics(semantics)).build(cx)
        }

        fn stable_key(&self) -> u64 {
            self.index as u64
        }
    }

    fn button_with_focus(index: i32) -> Widget {
        fission_core::authoring::custom_widget(
            format!("Button({index})"),
            FocusButtonInternalLowerer { index },
        )
    }

    let root = crate::ui::widgets::column::Column {
        children: vec![
            button_with_focus(1),
            button_with_focus(2),
            button_with_focus(3),
        ],
        ..Default::default()
    };
    let mut cx = LoweringContext::new(&env, &runtime_state, None, None);
    let root_id = root.lower(&mut cx);
    cx.ir.root = Some(root_id);
    let layout = LayoutSnapshot::new(LayoutSize::new(100.0, 50.0));
    let focus_nodes = crate::hit_test::get_all_focusable_nodes(&cx.ir);

    let mut runtime = Runtime::default();
    runtime
        .handle_input(
            InputEvent::Keyboard(KeyEvent::Down {
                key_code: KeyCode::Down,
                modifiers: 0,
            }),
            &cx.ir,
            &layout,
        )
        .unwrap();
    assert_eq!(
        runtime.runtime_state.interaction.focused,
        focus_nodes.first().copied()
    );

    runtime
        .handle_input(
            InputEvent::Keyboard(KeyEvent::Down {
                key_code: KeyCode::Right,
                modifiers: 0,
            }),
            &cx.ir,
            &layout,
        )
        .unwrap();
    assert_eq!(
        runtime.runtime_state.interaction.focused,
        focus_nodes.get(1).copied()
    );

    let mut runtime = Runtime::default();
    runtime
        .handle_input(
            InputEvent::Keyboard(KeyEvent::Down {
                key_code: KeyCode::Up,
                modifiers: 0,
            }),
            &cx.ir,
            &layout,
        )
        .unwrap();
    assert_eq!(
        runtime.runtime_state.interaction.focused,
        focus_nodes.last().copied()
    );

    runtime
        .handle_input(
            InputEvent::Keyboard(KeyEvent::Down {
                key_code: KeyCode::Left,
                modifiers: 0,
            }),
            &cx.ir,
            &layout,
        )
        .unwrap();
    assert_eq!(
        runtime.runtime_state.interaction.focused,
        focus_nodes.get(1).copied()
    );
}

#[test]
fn test_autofocus_assigns_initial_focus() {
    let env = Env::default();
    let runtime_state = RuntimeState::default();

    #[derive(Debug)]
    struct AutofocusTextInput;

    impl fission_core::internal::LowerWidget for AutofocusTextInput {
        fn lower_dyn(
            &self,
            cx: &mut fission_core::internal::LoweringContext,
        ) -> fission_ir::WidgetId {
            let id = cx.next_node_id();
            let semantics = Semantics {
                role: Role::TextInput,
                focusable: true,
                autofocus: true,
                ..Default::default()
            };
            fission_core::internal::IrBuilder::new(id, Op::Semantics(semantics)).build(cx)
        }

        fn stable_key(&self) -> u64 {
            0
        }
    }

    let root = fission_core::authoring::custom_widget("AutofocusTextInput", AutofocusTextInput);

    let mut cx = LoweringContext::new(&env, &runtime_state, None, None);
    let root_id = root.lower(&mut cx);
    cx.ir.root = Some(root_id);
    let layout = LayoutSnapshot::new(LayoutSize::new(100.0, 50.0));

    let text_input_id = cx
        .ir
        .nodes
        .iter()
        .find_map(|(id, node)| match &node.op {
            Op::Semantics(semantics) if semantics.autofocus => Some(*id),
            _ => None,
        })
        .expect("autofocus node");

    let mut runtime = Runtime::default();
    runtime
        .handle_input(
            InputEvent::Keyboard(KeyEvent::Down {
                key_code: KeyCode::Right,
                modifiers: 0,
            }),
            &cx.ir,
            &layout,
        )
        .unwrap();

    assert_eq!(
        runtime.runtime_state.interaction.focused,
        Some(text_input_id)
    );
}

#[test]
fn first_key_after_autofocus_respects_select_all_on_focus() {
    let env = Env::default();
    let runtime_state = RuntimeState::default();
    let input_id = fission_ir::WidgetId::explicit("autofocus-select-all-input");
    let root = crate::ui::widgets::text_input::TextInput {
        id: Some(input_id),
        value: "previous value".into(),
        autofocus: true,
        select_all_on_focus: true,
        ..Default::default()
    };

    let mut cx = LoweringContext::new(&env, &runtime_state, None, None);
    let root_id = root.lower(&mut cx);
    cx.ir.root = Some(root_id);
    let layout = LayoutSnapshot::new(LayoutSize::new(100.0, 50.0));
    let mut runtime = Runtime::default();

    // The first produced character arrives on the same input turn that
    // autofocus assigns focus. A later frame boundary must not select that
    // character away before the next keystroke.
    for character in ['h', 't'] {
        runtime
            .handle_input(
                InputEvent::Keyboard(KeyEvent::DownWithText {
                    key_code: KeyCode::Char(character),
                    modifiers: 0,
                    text: character.to_string(),
                }),
                &cx.ir,
                &layout,
            )
            .unwrap();
        runtime.post_layout_hook_after_frame(&cx.ir, &layout, false);
    }

    assert_eq!(
        runtime
            .runtime_state
            .text_edit
            .get(input_id)
            .expect("autofocused text input state")
            .committed_text(),
        "ht"
    );
}

#[test]
fn newly_mounted_autofocus_takes_focus_once_and_can_request_it_again_after_removal() {
    use fission_core::internal::{IrBuilder, LowerWidget, LoweringContext};
    use fission_core::ui::widgets::column::Column;
    use fission_ir::{CoreIR, WidgetId};

    #[derive(Debug)]
    struct FocusTarget {
        identifier: &'static str,
        autofocus: bool,
    }

    impl LowerWidget for FocusTarget {
        fn lower_dyn(&self, cx: &mut LoweringContext) -> WidgetId {
            let id = cx.next_node_id();
            let semantics = Semantics {
                role: if self.autofocus {
                    Role::TextInput
                } else {
                    Role::Button
                },
                identifier: Some(self.identifier.into()),
                focusable: true,
                autofocus: self.autofocus,
                ..Default::default()
            };
            IrBuilder::new(id, Op::Semantics(semantics)).build(cx)
        }

        fn stable_key(&self) -> u64 {
            self.identifier.bytes().fold(0_u64, |key, byte| {
                key.wrapping_mul(31).wrapping_add(u64::from(byte))
            })
        }
    }

    fn tree(include_autofocus: bool) -> (CoreIR, WidgetId, Option<WidgetId>) {
        let env = Env::default();
        let runtime_state = RuntimeState::default();
        let mut children = vec![fission_core::authoring::custom_widget(
            "editor-focus-target",
            FocusTarget {
                identifier: "editor.input",
                autofocus: false,
            },
        )];
        if include_autofocus {
            children.push(fission_core::authoring::custom_widget(
                "palette-focus-target",
                FocusTarget {
                    identifier: "palette.input",
                    autofocus: true,
                },
            ));
        }
        let root = Column {
            children,
            ..Default::default()
        };
        let mut cx = LoweringContext::new(&env, &runtime_state, None, None);
        let root_id = root.lower(&mut cx);
        cx.ir.root = Some(root_id);
        let editor = cx
            .ir
            .nodes
            .iter()
            .find_map(|(id, node)| match &node.op {
                Op::Semantics(semantics)
                    if semantics.identifier.as_deref() == Some("editor.input") =>
                {
                    Some(*id)
                }
                _ => None,
            })
            .expect("editor focus target");
        let palette = cx.ir.nodes.iter().find_map(|(id, node)| match &node.op {
            Op::Semantics(semantics)
                if semantics.identifier.as_deref() == Some("palette.input") =>
            {
                Some(*id)
            }
            _ => None,
        });
        (cx.ir, editor, palette)
    }

    let mut runtime = Runtime::default();
    let (editor_ir, editor_input, _) = tree(false);
    runtime
        .set_focused_widget(
            &editor_ir,
            Some(editor_input),
            fission_core::TextEditSource::Programmatic,
        )
        .unwrap();

    let (palette_ir, editor_input, palette_input) = tree(true);
    let palette_input = palette_input.expect("palette autofocus input");
    runtime.reconcile_focus(&palette_ir).unwrap();
    assert_eq!(
        runtime.runtime_state.interaction.focused,
        Some(palette_input)
    );

    runtime
        .set_focused_widget(
            &palette_ir,
            Some(editor_input),
            fission_core::TextEditSource::Programmatic,
        )
        .unwrap();
    runtime.reconcile_focus(&palette_ir).unwrap();
    assert_eq!(
        runtime.runtime_state.interaction.focused,
        Some(editor_input)
    );

    let (closed_ir, editor_input, _) = tree(false);
    runtime.reconcile_focus(&closed_ir).unwrap();
    assert_eq!(
        runtime.runtime_state.interaction.focused,
        Some(editor_input)
    );

    let (reopened_ir, _, palette_input) = tree(true);
    runtime.reconcile_focus(&reopened_ir).unwrap();
    assert_eq!(
        runtime.runtime_state.interaction.focused, palette_input,
        "remounting the autofocus control should request focus again"
    );
}

#[test]
fn newly_mounted_non_sequential_autofocus_takes_focus_without_entering_tab_order() {
    use fission_core::internal::{IrBuilder, LowerWidget, LoweringContext};
    use fission_core::ui::widgets::column::Column;
    use fission_ir::{CoreIR, WidgetId};

    #[derive(Debug)]
    struct FocusTarget {
        identifier: &'static str,
        autofocus: bool,
        sequential_focusable: bool,
    }

    impl LowerWidget for FocusTarget {
        fn lower_dyn(&self, cx: &mut LoweringContext) -> WidgetId {
            let id = cx.next_node_id();
            let semantics = Semantics {
                role: if self.autofocus {
                    Role::Group
                } else {
                    Role::Button
                },
                identifier: Some(self.identifier.into()),
                focusable: true,
                sequential_focusable: self.sequential_focusable,
                autofocus: self.autofocus,
                ..Default::default()
            };
            IrBuilder::new(id, Op::Semantics(semantics)).build(cx)
        }

        fn stable_key(&self) -> u64 {
            self.identifier.bytes().fold(0_u64, |key, byte| {
                key.wrapping_mul(31).wrapping_add(u64::from(byte))
            })
        }
    }

    fn tree(include_region: bool) -> (CoreIR, WidgetId, Option<WidgetId>) {
        let env = Env::default();
        let runtime_state = RuntimeState::default();
        let mut children = vec![fission_core::authoring::custom_widget(
            "editor-toggle",
            FocusTarget {
                identifier: "editor.file.toggle",
                autofocus: false,
                sequential_focusable: true,
            },
        )];
        if include_region {
            children.push(fission_core::authoring::custom_widget(
                "editor-ribbon-region",
                FocusTarget {
                    identifier: "editor.focus_region.ribbon",
                    autofocus: true,
                    sequential_focusable: false,
                },
            ));
        }

        let root = Column {
            children,
            ..Default::default()
        };
        let mut cx = LoweringContext::new(&env, &runtime_state, None, None);
        let root_id = root.lower(&mut cx);
        cx.ir.root = Some(root_id);
        let id_for = |identifier: &str| {
            cx.ir.nodes.iter().find_map(|(id, node)| match &node.op {
                Op::Semantics(semantics) if semantics.identifier.as_deref() == Some(identifier) => {
                    Some(*id)
                }
                _ => None,
            })
        };
        let editor = id_for("editor.file.toggle").expect("editor toggle");
        let region = id_for("editor.focus_region.ribbon");
        (cx.ir, editor, region)
    }

    let mut runtime = Runtime::default();
    let (editor_ir, editor_toggle, _) = tree(false);
    runtime
        .set_focused_widget(
            &editor_ir,
            Some(editor_toggle),
            fission_core::TextEditSource::Programmatic,
        )
        .unwrap();

    let (ribbon_ir, _, ribbon_region) = tree(true);
    let ribbon_region = ribbon_region.expect("autofocus region");
    assert_eq!(
        crate::hit_test::get_all_focusable_nodes(&ribbon_ir),
        vec![editor_toggle],
        "the region must stay out of sequential Tab traversal"
    );
    assert!(
        crate::hit_test::get_all_focusable_semantics_nodes(&ribbon_ir).contains(&ribbon_region)
    );

    runtime.reconcile_focus(&ribbon_ir).unwrap();
    assert_eq!(
        runtime.runtime_state.interaction.focused,
        Some(ribbon_region),
        "a newly mounted autofocus region should receive focus even when it is not tabbable"
    );
}
