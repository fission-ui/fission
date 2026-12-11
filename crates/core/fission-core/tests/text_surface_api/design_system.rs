use super::*;

#[test]
fn automatic_text_input_height_honors_the_selected_fonts_natural_line_metrics() {
    use fission_layout::TextMeasurer;
    use std::sync::Arc;

    struct FaceMetrics;
    impl TextMeasurer for FaceMetrics {
        fn measure(&self, _: &str, _: f32, _: Option<f32>) -> (f32, f32) {
            (0.0, 0.0)
        }

        fn natural_font_line_height(&self, style: &fission_ir::op::TextStyle) -> Option<f32> {
            (style.font_family.as_deref() == Some("Tall Test Font"))
                .then_some(style.font_size * 2.0)
        }
    }

    fn lower_with_metrics(input: TextInput) -> CoreIR {
        let env = Env::default();
        let state = RuntimeState::default();
        let measurer: Arc<dyn TextMeasurer> = Arc::new(FaceMetrics);
        let mut cx = LoweringContext::new(&env, &state, Some(&measurer), None);
        let root = fission_core::internal::lower_widget(&input.into(), &mut cx);
        cx.set_root(root);
        cx.into_ir()
    }

    fn paint_line_height(ir: &CoreIR) -> Option<f32> {
        paint_ops(ir).find_map(|op| match op {
            PaintOp::DrawRichText { runs, .. } => runs.first()?.style.line_height,
            _ => None,
        })
    }

    let input = TextInput {
        font_family: Some("Tall Test Font".into()),
        font_size: Some(32.0),
        width: Some(377.0),
        value: "Sample entered before the field is focused".into(),
        ..Default::default()
    };
    let automatic = lower_with_metrics(input.clone());
    assert_eq!(paint_line_height(&automatic), Some(64.0));
    assert!(layout_ops(&automatic).any(|op| matches!(
        op,
        LayoutOp::Box { width: Some(377.0), height: Some(height), padding, .. }
            if *height >= 64.0 + padding[2] + padding[3]
    )));

    let explicit_line_height = lower_with_metrics(TextInput {
        line_height: Some(36.0),
        ..input.clone()
    });
    assert_eq!(paint_line_height(&explicit_line_height), Some(36.0));

    let fixed_height = lower_with_metrics(TextInput {
        height: Some(55.0),
        ..input.clone()
    });
    assert!(layout_ops(&fixed_height).any(|op| matches!(
        op,
        LayoutOp::Box {
            width: Some(377.0),
            height: Some(55.0),
            ..
        }
    )));
    assert_ne!(paint_line_height(&fixed_height), Some(64.0));

    let multiline = lower_with_metrics(TextInput {
        multiline: true,
        min_lines: Some(2),
        max_lines: Some(3),
        ..input
    });
    assert!(layout_ops(&multiline).any(|op| matches!(
        op,
        LayoutOp::Box { width: Some(377.0), max_height: Some(height), padding, .. }
            if (*height - (192.0 + padding[2] + padding[3])).abs() < 0.001
    )));
}

#[test]
fn text_line_height_token_uses_the_active_design_system_and_accessibility_scale() {
    use fission_theme::TextLineHeightToken;

    fn lowered_height(text: Text, ratio: f32) -> (f32, f32) {
        let mut env = Env::default();
        env.theme.tokens.typography.line_height_heading = ratio;
        env.text_scaler = TextScaler::linear(2.0);
        let ir = lower_node_with_env(text.max_lines(2).into(), env);
        let height = paint_ops(&ir)
            .find_map(|op| match op {
                PaintOp::DrawRichText { runs, .. } => runs.first()?.style.line_height,
                _ => None,
            })
            .expect("lowered line height");
        let cap = layout_ops(&ir)
            .find_map(|op| match op {
                LayoutOp::Box { max_height, .. } => *max_height,
                _ => None,
            })
            .expect("lowered two-line height cap");
        (height, cap)
    }

    let text = Text::new("Purchase history").size(20.0);
    let tokenized = text.clone().line_height_token(TextLineHeightToken::Heading);
    assert_eq!(lowered_height(tokenized.clone(), 1.5), (60.0, 120.0));
    assert_eq!(lowered_height(tokenized.clone(), 1.25), (50.0, 100.0));
    assert_eq!(
        lowered_height(tokenized.clone().line_height(21.0), 1.5),
        (42.0, 84.0)
    );
    let (fallback, cap) = lowered_height(text, 1.5);
    assert!((fallback - 48.0).abs() < 0.001);
    assert!((cap - 96.0).abs() < 0.001);
    assert_eq!(lowered_height(tokenized, 0.0), (fallback, cap));
}

#[test]
fn text_input_can_replace_only_the_focus_inset_shadows() {
    use fission_theme::{ResolvedComponentStyle, ShadowLayer};

    let id = fission_ir::WidgetId::explicit("text-input-focus-shadow");
    let shadow = |color, inset| ShadowLayer {
        color,
        offset: (0.0, 0.0),
        blur_radius: 3.0,
        spread_radius: 1.0,
        inset,
    };
    let default_inset = shadow(Color::RED, true);
    let focus_inset = shadow(Color::BLACK, true);
    let focus_outer = shadow(Color::WHITE, false);
    let replace_inset = shadow(Color::RED, false);

    let inspect = |focused, focus_inset_shadows| {
        let mut env = Env::default();
        let states = &mut std::sync::Arc::make_mut(&mut env.theme.components)
            .text_input
            .states;
        states.default.shadows = vec![default_inset.clone()];
        states.focus = Some(ResolvedComponentStyle {
            shadows: vec![focus_outer.clone(), focus_inset.clone()],
            ..Default::default()
        });
        let mut runtime = RuntimeState::default();
        if focused {
            runtime.interaction.set_focused(Some(id));
        }
        let mut cx = LoweringContext::new(&env, &runtime, None, None);
        let input = TextInput {
            id: Some(id.into()),
            focus_border_color: Some(Color::RED),
            focus_border_width: Some(2.0),
            focus_inset_shadows,
            ..Default::default()
        };
        let root = fission_core::internal::lower_widget(&input.into(), &mut cx);
        cx.set_root(root);
        let ir = cx.into_ir();
        let shadows: Vec<_> = paint_ops(&ir)
            .filter_map(|op| match op {
                PaintOp::DrawRect {
                    shadow: Some(shadow),
                    ..
                } => Some(shadow.clone()),
                _ => None,
            })
            .collect();
        let has_focus_border = paint_ops(&ir).any(|op| {
            matches!(
                op,
                PaintOp::DrawRect { stroke: Some(stroke), .. }
                    if stroke.fill == Fill::Solid(Color::RED) && stroke.width == 2.0
            )
        });
        (shadows, has_focus_border)
    };
    let (inherited, focus_border) = inspect(true, None);
    assert_eq!(inherited.len(), 2);
    assert!(inherited.contains(&focus_inner_box(&focus_inset)));
    assert!(inherited.contains(&focus_outer.to_box_shadow()));
    assert!(focus_border);

    let (cleared, focus_border) = inspect(true, Some(Vec::new()));
    assert_eq!(cleared, vec![focus_outer.to_box_shadow()]);
    assert!(focus_border);

    let (replaced, focus_border) = inspect(true, Some(vec![replace_inset.clone()]));
    assert_eq!(replaced.len(), 2);
    assert!(replaced.contains(&focus_inner_box(&replace_inset)));
    assert!(replaced.contains(&focus_outer.to_box_shadow()));
    assert!(focus_border);

    let (unfocused, _) = inspect(false, Some(Vec::new()));
    assert_eq!(unfocused, vec![default_inset.to_box_shadow()]);

    fn focus_inner_box(shadow: &ShadowLayer) -> fission_ir::op::BoxShadow {
        let mut shadow = shadow.to_box_shadow();
        shadow.inset = true;
        shadow
    }
}
