use super::*;

impl HtmlRenderer<'_> {
    pub(super) fn register_interaction_motion_styles(&mut self) {
        let declarations = self.options.motion_declarations.clone();
        let mut state_rules: BTreeMap<
            (WidgetId, WidgetId, InteractionPseudo, WidgetId),
            Vec<String>,
        > = BTreeMap::new();
        let mut transitions: BTreeMap<WidgetId, Vec<String>> = BTreeMap::new();

        for declaration in declarations {
            let MotionDeclarationKind::Tracks { tracks } = declaration.kind else {
                continue;
            };
            for track in tracks {
                let Some(interaction_id) = interaction_predicate_id(&track.to) else {
                    continue;
                };
                let paint_target = self
                    .first_styled_box_descendant(interaction_id)
                    .unwrap_or(declaration.id);
                let target = match track.property {
                    MotionPropertyId::Opacity | MotionPropertyId::Scale => declaration.id,
                    _ => paint_target,
                };
                let Some(property) = interaction_css_property(&track.property) else {
                    continue;
                };
                let transition = interaction_transition_css(property, &track.transition);
                let target_transitions = transitions.entry(target).or_default();
                if !target_transitions.contains(&transition) {
                    target_transitions.push(transition);
                }
                for pseudo in [
                    InteractionPseudo::Hover,
                    InteractionPseudo::Focused,
                    InteractionPseudo::Pressed,
                ] {
                    let selected = select_interaction_expr(&track.to, pseudo);
                    let Some(value) = self.interaction_css_value(&track.property, selected) else {
                        continue;
                    };
                    state_rules
                        .entry((declaration.id, interaction_id, pseudo, target))
                        .or_default()
                        .push(format!("{property}:{value}"));
                    if matches!(
                        track.property,
                        MotionPropertyId::BorderColor | MotionPropertyId::BorderWidth
                    ) {
                        let declarations = state_rules
                            .entry((declaration.id, interaction_id, pseudo, target))
                            .or_default();
                        if !declarations
                            .iter()
                            .any(|value| value == "border-style:solid")
                        {
                            declarations.push("border-style:solid".into());
                        }
                    }
                }
            }
        }

        for (target, declarations) in transitions {
            self.styles.raw_rule(
                format!("fission-interaction-transition-{target}"),
                format!(
                    "[data-fission-node=\"{target}\"]{{transition:{}}}",
                    declarations.join(",")
                ),
            );
        }
        for ((motion_id, interaction_id, pseudo, target), declarations) in state_rules {
            let selector = format!(
                "[data-fission-node=\"{motion_id}\"]:has([data-fission-node=\"{interaction_id}\"]{})",
                pseudo.selector()
            );
            let target_selector = if target == motion_id {
                selector
            } else {
                format!("{selector} [data-fission-node=\"{target}\"]")
            };
            let css = format!("{target_selector}{{{}}}", declarations.join(";"));
            self.styles.raw_rule(
                format!("fission-interaction-{motion_id}-{pseudo:?}-{target}"),
                css,
            );
        }
        self.styles.raw_rule(
            "fission-site-reduced-motion-transitions",
            "@media (prefers-reduced-motion:reduce){[data-fission-node]{transition:none!important;}}",
        );
    }

    fn first_styled_box_descendant(&self, root: WidgetId) -> Option<WidgetId> {
        let mut pending = self.ir.nodes.get(&root)?.children.clone();
        while let Some(id) = pending.pop() {
            let node = self.ir.nodes.get(&id)?;
            if matches!(node.op, Op::Layout(LayoutOp::StyledBox { .. })) {
                return Some(id);
            }
            pending.extend(node.children.iter().rev().copied());
        }
        None
    }

    fn interaction_css_value(
        &self,
        property: &MotionPropertyId,
        expression: &MotionExpr,
    ) -> Option<String> {
        match property {
            MotionPropertyId::BackgroundColor | MotionPropertyId::BorderColor => {
                motion_expr_color_value(expression).map(|color| self.color_css(color))
            }
            MotionPropertyId::BackgroundFill => match expression {
                MotionExpr::Value(MotionValue::Fill(fill)) => Some(self.fill_css(fill)),
                _ => None,
            },
            MotionPropertyId::BoxShadows => match expression {
                MotionExpr::Value(MotionValue::Shadows(shadows)) => Some(
                    shadows
                        .iter()
                        .map(|shadow| self.box_shadow_css(shadow))
                        .collect::<Vec<_>>()
                        .join(","),
                ),
                _ => None,
            },
            MotionPropertyId::Opacity | MotionPropertyId::Scale => {
                motion_expr_scalar_value(expression).map(|value| px(value).to_string())
            }
            MotionPropertyId::BorderWidth
            | MotionPropertyId::CornerRadius
            | MotionPropertyId::PaddingLeft
            | MotionPropertyId::PaddingRight
            | MotionPropertyId::PaddingTop
            | MotionPropertyId::PaddingBottom => {
                motion_expr_scalar_value(expression).map(|value| format!("{}px", px(value)))
            }
            _ => None,
        }
    }

    pub(super) fn composite_style(&mut self, node: &CoreNode) -> (Vec<String>, bool) {
        let mut style = Vec::new();
        let mut animations = Vec::new();

        if node.composite.clip_to_bounds {
            style.push("overflow:hidden".to_string());
        }

        if let Some(opacity) = node.composite.opacity.as_ref() {
            style.push(format!("opacity:{}", opacity.base));
            if let Some(request) = self.animation_request(opacity, MotionPropertyId::Opacity) {
                animations.push(self.animation_css(
                    CssAnimationProperty::Opacity,
                    opacity.base,
                    &request,
                    None,
                ));
            }
        }

        let translate_x = node
            .composite
            .translate_x
            .as_ref()
            .map(|v| v.base)
            .unwrap_or(0.0);
        let translate_y = node
            .composite
            .translate_y
            .as_ref()
            .map(|v| v.base)
            .unwrap_or(0.0);
        let scale = node.composite.scale.as_ref().map(|v| v.base).unwrap_or(1.0);
        let rotation = node
            .composite
            .rotation
            .as_ref()
            .map(|v| v.base)
            .unwrap_or(0.0);

        let translate_x_request = node
            .composite
            .translate_x
            .as_ref()
            .and_then(|scalar| self.animation_request(scalar, MotionPropertyId::TranslateX));
        let translate_y_request = node
            .composite
            .translate_y
            .as_ref()
            .and_then(|scalar| self.animation_request(scalar, MotionPropertyId::TranslateY));
        let scale_request = node
            .composite
            .scale
            .as_ref()
            .and_then(|scalar| self.animation_request(scalar, MotionPropertyId::Scale));
        let rotation_request = node
            .composite
            .rotation
            .as_ref()
            .and_then(|scalar| self.animation_request(scalar, MotionPropertyId::Rotation));
        let has_transform_animation = translate_x_request.is_some()
            || translate_y_request.is_some()
            || scale_request.is_some()
            || rotation_request.is_some();

        if has_transform_animation {
            style.push(format!(
                "translate:{}px {}px",
                px(translate_x),
                px(translate_y)
            ));
            style.push(format!("scale:{}", px(scale)));
            style.push(format!("rotate:{}deg", px(rotation)));
        } else if translate_x != 0.0
            || translate_y != 0.0
            || (scale - 1.0).abs() > f32::EPSILON
            || rotation != 0.0
        {
            style.push(format!(
                "transform:translate({}px,{}px) scale({}) rotate({}deg)",
                px(translate_x),
                px(translate_y),
                scale,
                rotation
            ));
        }

        if let Some(request) = translate_x_request {
            animations.push(self.animation_css(
                CssAnimationProperty::TranslateX {
                    other_axis: translate_y,
                },
                translate_x,
                &request,
                None,
            ));
        }
        if let Some(request) = translate_y_request {
            animations.push(self.animation_css(
                CssAnimationProperty::TranslateY {
                    other_axis: translate_x,
                },
                translate_y,
                &request,
                None,
            ));
        }
        if let Some(request) = scale_request {
            animations.push(self.animation_css(CssAnimationProperty::Scale, scale, &request, None));
        }
        if let Some(request) = rotation_request {
            animations.push(self.animation_css(
                CssAnimationProperty::Rotation,
                rotation,
                &request,
                None,
            ));
        }
        if let Some(offset) = node.composite.path_offset.as_ref() {
            self.path_offset_style(offset, &mut style, &mut animations);
        }

        if !animations.is_empty() {
            style.push(format!("animation:{}", animations.join(",")));
            self.register_reduced_motion_rule();
        }

        (style, !animations.is_empty())
    }

    pub(super) fn node_motion_style(&mut self, target: WidgetId) -> (Vec<String>, bool) {
        let mut style = Vec::new();
        let mut animations = Vec::new();

        for (property, css_property) in [
            (MotionPropertyId::Width, CssAnimationProperty::Width),
            (MotionPropertyId::Height, CssAnimationProperty::Height),
            (
                MotionPropertyId::CornerRadius,
                CssAnimationProperty::CornerRadius,
            ),
        ] {
            let Some(track) = self.motion_track_for_target(target, property.clone()) else {
                continue;
            };
            if let Some(final_value) = motion_expr_length_css(&track.to) {
                style.push(format!("{}:{final_value}", css_property.property_name()));
            }
            if let (Some(from), Some(to)) = (
                animation_start_scalar(&track, 0.0),
                motion_expr_scalar_value(&track.to),
            ) {
                animations.push(self.animation_css(css_property, to, &track, Some(from)));
            }
        }

        for (property, css_property) in [
            (
                MotionPropertyId::BackgroundColor,
                CssColorAnimationProperty::BackgroundColor,
            ),
            (
                MotionPropertyId::BorderColor,
                CssColorAnimationProperty::BorderColor,
            ),
            (
                MotionPropertyId::TextColor,
                CssColorAnimationProperty::TextColor,
            ),
        ] {
            let Some(track) = self.motion_track_for_target(target, property.clone()) else {
                continue;
            };
            if let Some(final_color) = motion_expr_color_value(&track.to) {
                style.push(format!(
                    "{}:{}",
                    css_property.property_name(),
                    self.color_css(final_color)
                ));
                let from = animation_start_color(&track).unwrap_or(final_color);
                animations.push(self.color_animation_css(css_property, from, final_color, &track));
            }
        }

        if !animations.is_empty() {
            style.push(format!("animation:{}", animations.join(",")));
            self.register_reduced_motion_rule();
        }

        (style, !animations.is_empty())
    }

    pub(super) fn animation_request(
        &self,
        scalar: &CompositeScalar,
        property: MotionPropertyId,
    ) -> Option<MotionTrack> {
        let target = scalar.motion_target?;
        self.motion_track_for_target(target, property)
    }

    pub(super) fn motion_track_for_target(
        &self,
        target: WidgetId,
        property: MotionPropertyId,
    ) -> Option<MotionTrack> {
        self.options
            .motion_declarations
            .iter()
            .rev()
            .find_map(|declaration| {
                if declaration.id != target {
                    return None;
                }
                match &declaration.kind {
                    MotionDeclarationKind::Tracks { tracks } => tracks
                        .iter()
                        .rev()
                        .find(|track| track.property == property)
                        .cloned(),
                    MotionDeclarationKind::Presence {
                        enter,
                        exit,
                        visible,
                        ..
                    } => {
                        let tracks = if *visible { enter } else { exit };
                        tracks
                            .iter()
                            .rev()
                            .find(|track| track.property == property)
                            .cloned()
                    }
                    MotionDeclarationKind::RippleLayer(_) => None,
                }
            })
    }

    fn animation_css(
        &mut self,
        property: CssAnimationProperty,
        base: f32,
        request: &MotionTrack,
        override_from: Option<f32>,
    ) -> String {
        let from = override_from.unwrap_or_else(|| animation_start_value(request, base));
        let to = motion_expr_scalar(&request.to, base);
        let name = self.register_animation_keyframes(property, from, to, request);
        let (duration_ms, delay_ms, easing, repeat) = transition_css_parts(&request.transition);
        format!(
            "{} {}ms {} {}ms {} normal both",
            name,
            duration_ms,
            easing_css(&easing),
            delay_ms,
            if repeat { "infinite" } else { "1" }
        )
    }

    fn register_animation_keyframes(
        &mut self,
        property: CssAnimationProperty,
        from: f32,
        to: f32,
        request: &MotionTrack,
    ) -> String {
        let (duration_ms, delay_ms, easing, repeat) = transition_css_parts(&request.transition);
        let key = format!(
            "{property:?}:{from:?}:{to:?}:{:?}:{}:{}:{}",
            easing, duration_ms, delay_ms, repeat
        );
        let name = format!("fission_anim_{:016x}", stable_hash(key.as_bytes()));
        let rule = format!(
            "@keyframes {name}{{from{{{}}}to{{{}}}}}\n",
            property.css_declaration(from),
            property.css_declaration(to)
        );
        self.styles.raw_rule(name.clone(), rule);
        name
    }

    fn color_animation_css(
        &mut self,
        property: CssColorAnimationProperty,
        from: Color,
        to: Color,
        request: &MotionTrack,
    ) -> String {
        let name = self.register_color_animation_keyframes(property, from, to, request);
        let (duration_ms, delay_ms, easing, repeat) = transition_css_parts(&request.transition);
        format!(
            "{} {}ms {} {}ms {} normal both",
            name,
            duration_ms,
            easing_css(&easing),
            delay_ms,
            if repeat { "infinite" } else { "1" }
        )
    }

    fn register_color_animation_keyframes(
        &mut self,
        property: CssColorAnimationProperty,
        from: Color,
        to: Color,
        request: &MotionTrack,
    ) -> String {
        let (duration_ms, delay_ms, easing, repeat) = transition_css_parts(&request.transition);
        let key = format!(
            "{property:?}:{from:?}:{to:?}:{:?}:{}:{}:{}",
            easing, duration_ms, delay_ms, repeat
        );
        let name = format!("fission_anim_{:016x}", stable_hash(key.as_bytes()));
        let rule = format!(
            "@keyframes {name}{{from{{{}}}to{{{}}}}}\n",
            property.css_declaration(self, from),
            property.css_declaration(self, to)
        );
        self.styles.raw_rule(name.clone(), rule);
        name
    }
}
