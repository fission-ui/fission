use super::*;

mod grid;

impl HtmlRenderer<'_> {
    pub(super) fn render_layout(&mut self, node: &CoreNode, layout: &LayoutOp) -> Result<String> {
        match layout {
            LayoutOp::Box {
                width,
                height,
                min_width,
                max_width,
                min_height,
                max_height,
                padding,
                flex_grow,
                flex_shrink,
                aspect_ratio,
            } => {
                let mut style = vec!["display:block".to_string(), "position:relative".to_string()];
                push_box_constraints(
                    &mut style,
                    *width,
                    *height,
                    *min_width,
                    *max_width,
                    *min_height,
                    *max_height,
                );
                push_padding(&mut style, *padding);
                push_flex_item(&mut style, *flex_grow, *flex_shrink);
                if let Some(aspect_ratio) = aspect_ratio {
                    style.push(format!("aspect-ratio:{aspect_ratio}"));
                }
                self.render_element("div", node, "fission-site-node fission-site-box", style)
            }
            LayoutOp::StyledBox {
                style: box_style,
                flex_grow,
                flex_shrink,
            } => {
                let mut style = vec![
                    "display:block".to_string(),
                    "position:relative".to_string(),
                    "box-sizing:border-box".to_string(),
                ];
                push_length_property(&mut style, "width", box_style.width.as_ref());
                push_length_property(&mut style, "height", box_style.height.as_ref());
                push_length_property(&mut style, "min-width", box_style.min_width.as_ref());
                push_length_property(&mut style, "max-width", box_style.max_width.as_ref());
                push_length_property(&mut style, "min-height", box_style.min_height.as_ref());
                push_length_property(&mut style, "max-height", box_style.max_height.as_ref());
                if let Some(padding) = box_style.padding.as_ref() {
                    style.push(format!(
                        "padding:{} {} {} {}",
                        length_css(&padding[2]),
                        length_css(&padding[1]),
                        length_css(&padding[3]),
                        length_css(&padding[0])
                    ));
                }
                if let Some(margin) = box_style.margin.as_ref() {
                    style.push(format!(
                        "margin:{} {} {} {}",
                        length_css(&margin[2]),
                        length_css(&margin[1]),
                        length_css(&margin[3]),
                        length_css(&margin[0])
                    ));
                }
                if let Some(aspect_ratio) = box_style.aspect_ratio {
                    style.push(format!("aspect-ratio:{}", aspect_ratio.0));
                }
                if box_style.overflow == Overflow::Clip {
                    style.push("overflow:hidden".into());
                }
                match box_style.alignment {
                    fission_ir::op::BoxAlignment::Start => {}
                    alignment => {
                        style.push("display:flex".into());
                        let alignment = match alignment {
                            fission_ir::op::BoxAlignment::Start => "flex-start",
                            fission_ir::op::BoxAlignment::Center => "center",
                            fission_ir::op::BoxAlignment::End => "flex-end",
                            fission_ir::op::BoxAlignment::Stretch => "stretch",
                        };
                        style.push(format!("align-items:{alignment}"));
                        style.push(format!("justify-content:{alignment}"));
                    }
                }
                if let Some(position) = box_style.position.as_ref() {
                    style.push("position:absolute".into());
                    push_length_property(&mut style, "left", position.left.as_ref());
                    push_length_property(&mut style, "top", position.top.as_ref());
                    push_length_property(&mut style, "right", position.right.as_ref());
                    push_length_property(&mut style, "bottom", position.bottom.as_ref());
                }
                if let Some(grid) = box_style.grid {
                    push_grid_placement(&mut style, "grid-row-start", grid.row_start);
                    push_grid_placement(&mut style, "grid-row-end", grid.row_end);
                    push_grid_placement(&mut style, "grid-column-start", grid.col_start);
                    push_grid_placement(&mut style, "grid-column-end", grid.col_end);
                }
                push_flex_item(&mut style, *flex_grow, *flex_shrink);
                let stretches_auto_width_child = box_style.alignment
                    == fission_ir::op::BoxAlignment::Stretch
                    && self.stretches_auto_width_content_child(node);
                let class_name = if stretches_auto_width_child {
                    "fission-site-node fission-site-box fission-site-box-stretch-auto-width"
                } else {
                    "fission-site-node fission-site-box"
                };
                self.render_element("div", node, class_name, style)
            }
            LayoutOp::Flex {
                direction,
                wrap,
                flex_grow,
                flex_shrink,
                padding,
                gap,
                line_gap,
                align_items,
                justify_content,
            } => {
                let (layout_class, style) = flex_layout_style(
                    *direction,
                    *wrap,
                    *flex_grow,
                    *flex_shrink,
                    *padding,
                    *gap,
                    *line_gap,
                    *align_items,
                    *justify_content,
                );
                self.render_element(
                    "div",
                    node,
                    &format!("fission-site-node {layout_class}"),
                    style,
                )
            }
            LayoutOp::Grid { .. } | LayoutOp::ResponsiveGrid { .. } => {
                let (class, style) = self.grid_style(node, layout);
                self.render_element("div", node, &format!("fission-site-node {class}"), style)
            }
            LayoutOp::GridItem {
                row_start,
                row_end,
                col_start,
                col_end,
            } => {
                let mut style = Vec::new();
                push_grid_placement(&mut style, "grid-row-start", *row_start);
                push_grid_placement(&mut style, "grid-row-end", *row_end);
                push_grid_placement(&mut style, "grid-column-start", *col_start);
                push_grid_placement(&mut style, "grid-column-end", *col_end);
                self.render_element(
                    "div",
                    node,
                    "fission-site-node fission-site-grid-item",
                    style,
                )
            }
            LayoutOp::Responsive { query, cases } => {
                self.render_responsive(node, *query, cases, "div")
            }
            LayoutOp::Scroll {
                direction,
                show_scrollbar,
                width,
                height,
                min_width,
                max_width,
                min_height,
                max_height,
                padding,
                flex_grow,
                flex_shrink,
            } => {
                let mut style = vec![
                    "display:flex".to_string(),
                    format!("flex-direction:{}", flex_direction(*direction)),
                    "overflow:auto".to_string(),
                ];
                push_box_constraints(
                    &mut style,
                    *width,
                    *height,
                    *min_width,
                    *max_width,
                    *min_height,
                    *max_height,
                );
                push_padding(&mut style, *padding);
                push_flex_item(&mut style, *flex_grow, *flex_shrink);
                let mut class = String::from("fission-site-node fission-site-scroll");
                if *direction == FlexDirection::Row {
                    class.push_str(" fission-site-scroll-inline");
                }
                if !show_scrollbar {
                    class.push_str(" fission-site-scroll-hidden");
                }
                self.render_element("div", node, &class, style)
            }
            LayoutOp::Embed {
                kind,
                widget_id,
                width,
                height,
            } => self.render_embed(node, kind, *widget_id, *width, *height),
            LayoutOp::AbsoluteFill => self.render_element(
                "div",
                node,
                "fission-site-node fission-site-absolute-fill",
                vec!["position:absolute".to_string(), "inset:0".to_string()],
            ),
            LayoutOp::Positioned {
                left,
                top,
                right,
                bottom,
                width,
                height,
            } => {
                let mut style = vec!["position:absolute".to_string()];
                push_optional_px(&mut style, "left", *left);
                push_optional_px(&mut style, "top", *top);
                push_optional_px(&mut style, "right", *right);
                push_optional_px(&mut style, "bottom", *bottom);
                push_optional_px(&mut style, "width", *width);
                push_optional_px(&mut style, "height", *height);
                self.render_element(
                    "div",
                    node,
                    "fission-site-node fission-site-positioned",
                    style,
                )
            }
            LayoutOp::PositionedLengths {
                left,
                top,
                right,
                bottom,
                width,
                height,
            } => {
                let mut style = vec!["position:absolute".to_string()];
                push_length_property(&mut style, "left", left.as_ref());
                push_length_property(&mut style, "top", top.as_ref());
                push_length_property(&mut style, "right", right.as_ref());
                push_length_property(&mut style, "bottom", bottom.as_ref());
                push_length_property(&mut style, "width", width.as_ref());
                push_length_property(&mut style, "height", height.as_ref());
                self.render_element(
                    "div",
                    node,
                    "fission-site-node fission-site-positioned",
                    style,
                )
            }
            LayoutOp::AnchoredPositioned {
                x,
                y,
                anchor_x,
                anchor_y,
            } => self.render_element(
                "div",
                node,
                "fission-site-node fission-site-anchored-positioned",
                vec![
                    "position:absolute".to_string(),
                    format!("left:{}px", px(*x)),
                    format!("top:{}px", px(*y)),
                    format!(
                        "transform:translate({}%,{}%)",
                        px(-*anchor_x * 100.0),
                        px(-*anchor_y * 100.0)
                    ),
                ],
            ),
            LayoutOp::ZStack => self.render_element(
                "div",
                node,
                "fission-site-node fission-site-zstack",
                vec!["display:grid".to_string(), "position:relative".to_string()],
            ),
            LayoutOp::Align => self.render_element(
                "div",
                node,
                "fission-site-node fission-site-align",
                vec![
                    "display:flex".to_string(),
                    "width:100%".to_string(),
                    "height:100%".to_string(),
                    "align-items:center".to_string(),
                    "justify-content:center".to_string(),
                ],
            ),
            LayoutOp::Aligned {
                horizontal,
                vertical,
            } => self.render_element(
                "div",
                node,
                "fission-site-node fission-site-align",
                vec![
                    "display:flex".to_string(),
                    "width:100%".to_string(),
                    "height:100%".to_string(),
                    format!("align-items:{}", box_alignment_css(*vertical)),
                    format!("justify-content:{}", box_alignment_css(*horizontal)),
                ],
            ),
            LayoutOp::Flyout {
                anchor,
                content,
                options,
            } => {
                let children = self.render_children(&node.children, &HashSet::new())?;
                let class_name = self.class_name(
                    "fission-site-node fission-site-flyout",
                    vec![
                        "position:absolute".to_string(),
                        "z-index:1000".to_string(),
                        "inset:auto".to_string(),
                    ],
                );
                let alignment_target = options
                    .alignment_target
                    .map(|target| target.to_string())
                    .unwrap_or_default();
                Ok(format!(
                    "<div class=\"{}\" data-fission-flyout-anchor=\"{}\" data-fission-flyout-content=\"{}\" data-fission-flyout-alignment=\"{:?}\" data-fission-flyout-placement=\"{:?}\" data-fission-flyout-width=\"{:?}\" data-fission-flyout-gap=\"{}\" data-fission-flyout-alignment-target=\"{}\" data-fission-node=\"{}\">{children}</div>",
                    escape_attr(&class_name),
                    anchor,
                    content,
                    options.alignment,
                    options.placement,
                    options.width,
                    options.gap,
                    escape_attr(&alignment_target),
                    node.id
                ))
            }
            LayoutOp::Spotlight { anchor, padding } => {
                let children = self.render_children(&node.children, &HashSet::new())?;
                let class_name = self.class_name(
                    "fission-site-node fission-site-spotlight",
                    vec![
                        "position:fixed".to_string(),
                        "inset:0".to_string(),
                        "z-index:1000".to_string(),
                        "pointer-events:none".to_string(),
                    ],
                );
                Ok(format!(
                    "<div class=\"{}\" data-fission-spotlight-anchor=\"{}\" data-fission-spotlight-padding=\"{}\" data-fission-node=\"{}\">{children}</div>",
                    escape_attr(&class_name),
                    anchor,
                    padding,
                    node.id
                ))
            }
            LayoutOp::Transform { transform } => self.render_element(
                "div",
                node,
                "fission-site-node fission-site-transform",
                vec![format!("transform:matrix3d({})", matrix3d(transform))],
            ),
            LayoutOp::InteractiveViewport { .. } => {
                bail!("interactive viewports are unavailable in Static site and SSR targets")
            }
            LayoutOp::Clip { path } => {
                let mut style = vec!["overflow:hidden".to_string()];
                if let Some(path) = path {
                    style.push(format!("clip-path:path('{}')", css_string(path)));
                }
                self.render_element("div", node, "fission-site-node fission-site-clip", style)
            }
        }
    }

    fn render_embed(
        &mut self,
        node: &CoreNode,
        kind: &EmbedKind,
        widget_id: WidgetId,
        width: Option<f32>,
        height: Option<f32>,
    ) -> Result<String> {
        let mut style = vec!["display:block".to_string()];
        if let Some(width) = width {
            style.push(format!("width:{}px", px(width)));
        } else {
            style.push("width:100%".to_string());
        }
        if let Some(height) = height {
            style.push(format!("height:{}px", px(height)));
        } else {
            style.push("height:100%".to_string());
        }
        let class_name = self.class_name("fission-site-node fission-site-embed", style);
        match kind {
            EmbedKind::Video => {
                if let Some(video) = self.options.video_registrations.get(&widget_id) {
                    let mut attrs = format!(
                        " class=\"{}\" src=\"{}\" controls playsinline data-fission-video=\"{}\" data-fission-node=\"{}\"",
                        escape_attr(&class_name),
                        escape_attr(&self.resolve_asset_src(&video.source)),
                        widget_id,
                        node.id
                    );
                    if video.autoplay {
                        attrs.push_str(" autoplay muted");
                    }
                    if video.loop_playback {
                        attrs.push_str(" loop");
                    }
                    Ok(format!("<video{attrs}></video>"))
                } else {
                    Ok(self.render_embed_fallback(
                        node,
                        &class_name,
                        "video",
                        "Video embed unavailable during static render",
                    ))
                }
            }
            EmbedKind::Web => {
                if let Some(web) = self.options.web_registrations.get(&widget_id) {
                    let title = self
                        .nearest_ancestor_semantic_label(node)
                        .unwrap_or("Embedded web content");
                    Ok(format!(
                        "<iframe class=\"{}\" src=\"{}\" title=\"{}\" loading=\"lazy\" referrerpolicy=\"strict-origin-when-cross-origin\" data-fission-web-view=\"{}\" data-fission-node=\"{}\"></iframe>",
                        escape_attr(&class_name),
                        escape_attr(&web.url),
                        escape_attr(title),
                        widget_id,
                        node.id
                    ))
                } else {
                    Ok(self.render_embed_fallback(
                        node,
                        &class_name,
                        "web",
                        "Web embed unavailable during static render",
                    ))
                }
            }
            EmbedKind::Custom(_) => Ok(self.render_embed_fallback(
                node,
                &class_name,
                "custom",
                "Custom embedded surface is not available in static HTML",
            )),
        }
    }

    fn nearest_ancestor_semantic_label<'a>(&'a self, node: &'a CoreNode) -> Option<&'a str> {
        let mut parent_id = node.parent;
        while let Some(id) = parent_id {
            let parent = self.ir.nodes.get(&id)?;
            if let Op::Semantics(semantics) = &parent.op {
                if let Some(label) = semantics.label.as_deref() {
                    return Some(label);
                }
            }
            parent_id = parent.parent;
        }
        None
    }

    pub(super) fn has_ancestor_semantic_identifier(&self, node: &CoreNode, expected: &str) -> bool {
        let mut parent_id = node.parent;
        while let Some(id) = parent_id {
            let Some(parent) = self.ir.nodes.get(&id) else {
                return false;
            };
            if let Op::Semantics(semantics) = &parent.op {
                if semantics.identifier.as_deref() == Some(expected) {
                    return true;
                }
            }
            parent_id = parent.parent;
        }
        false
    }

    fn render_embed_fallback(
        &self,
        node: &CoreNode,
        class_name: &str,
        kind: &str,
        message: &str,
    ) -> String {
        format!(
            "<div class=\"{}\" data-fission-embed-kind=\"{}\" data-fission-node=\"{}\">{}</div>",
            escape_attr(class_name),
            escape_attr(kind),
            node.id,
            escape_text(message)
        )
    }

    pub(super) fn render_responsive(
        &mut self,
        node: &CoreNode,
        query: fission_ir::op::ResponsiveQuery,
        cases: &[fission_ir::op::ResponsiveCondition],
        tag: &str,
    ) -> Result<String> {
        let root_class = format!("fission-responsive-{:x}", node.id.as_u128());
        let child_class = format!("{root_class}-branch");
        let fallback_index = cases.len();
        let children = node
            .children
            .iter()
            .enumerate()
            .map(|(index, child)| {
                self.render_node(*child).map(|html| {
                    format!(
                        "<{tag} class=\"{} {}-{}\">{html}</{tag}>",
                        escape_attr(&child_class),
                        escape_attr(&root_class),
                        index
                    )
                })
            })
            .collect::<Result<Vec<_>>>()?
            .join("");
        let mut css = format!(
            ".{child_class}{{display:none}}.{root_class}-{fallback_index}{{display:block}}"
        );
        for (index, condition) in cases.iter().enumerate().rev() {
            let mut terms = Vec::new();
            if let Some(minimum) = condition.min_width {
                terms.push(format!("(min-width:{}px)", px(minimum)));
            }
            if let Some(maximum) = condition.max_width {
                terms.push(format!("(max-width:{}px)", px(maximum - 0.01)));
            }
            let expression = if terms.is_empty() {
                "(min-width:0px)".to_string()
            } else {
                terms.join(" and ")
            };
            let selector = (0..=fallback_index)
                .map(|branch| format!(".{root_class}-{branch}"))
                .collect::<Vec<_>>()
                .join(",");
            let body = format!("{selector}{{display:none}}.{root_class}-{index}{{display:block}}");
            match query {
                fission_ir::op::ResponsiveQuery::Viewport => {
                    css.push_str(&format!("@media {expression}{{{body}}}"));
                }
                fission_ir::op::ResponsiveQuery::Container => {
                    css.push_str(&format!("@container {expression}{{{body}}}"));
                }
            }
        }
        self.styles.raw_rule(root_class.clone(), css);
        let container_style = match query {
            fission_ir::op::ResponsiveQuery::Viewport => "",
            fission_ir::op::ResponsiveQuery::Container => " style=\"container-type:inline-size\"",
        };
        Ok(format!(
            "<{tag} class=\"fission-site-node fission-site-responsive {root_class}\"{container_style} data-fission-node=\"{}\">{children}</{tag}>",
            node.id
        ))
    }
}

fn grid_tracks(tracks: &[GridTrack]) -> String {
    tracks.iter().map(grid_track).collect::<Vec<_>>().join(" ")
}

fn grid_track(track: &GridTrack) -> String {
    match track {
        GridTrack::Points(value) => format!("{}px", px(*value)),
        GridTrack::RootEm(value) => format!("{}rem", px(*value)),
        GridTrack::Percent(value) => format!("{}%", px(*value)),
        GridTrack::Fr(value) => format!("{}fr", px(*value)),
        GridTrack::Auto => "auto".to_string(),
        GridTrack::MinContent => "min-content".to_string(),
        GridTrack::MaxContent => "max-content".to_string(),
        GridTrack::MinMax(min, max) => format!("minmax({}, {})", grid_track(min), grid_track(max)),
        GridTrack::Repeat { count, tracks } => {
            format!("repeat({count}, {})", grid_tracks(tracks))
        }
        GridTrack::AutoFit(track) => format!("repeat(auto-fit, {})", grid_track(track)),
        GridTrack::AutoFill(track) => format!("repeat(auto-fill, {})", grid_track(track)),
    }
}

impl HtmlRenderer<'_> {
    pub(super) fn transparent_list_layout_style(
        &mut self,
        node: &CoreNode,
        layout: &LayoutOp,
    ) -> Option<(String, Vec<String>)> {
        match layout {
            LayoutOp::Flex {
                direction,
                wrap,
                flex_grow,
                flex_shrink,
                padding,
                gap,
                line_gap,
                align_items,
                justify_content,
            } => {
                let (class, style) = flex_layout_style(
                    *direction,
                    *wrap,
                    *flex_grow,
                    *flex_shrink,
                    *padding,
                    *gap,
                    *line_gap,
                    *align_items,
                    *justify_content,
                );
                Some((class.to_owned(), style))
            }
            LayoutOp::Grid { .. } | LayoutOp::ResponsiveGrid { .. } => {
                Some(self.grid_style(node, layout))
            }
            _ => None,
        }
    }
}

fn flex_layout_style(
    direction: FlexDirection,
    wrap: FlexWrap,
    flex_grow: f32,
    flex_shrink: f32,
    padding: [f32; 4],
    gap: Option<f32>,
    line_gap: Option<f32>,
    align_items: AlignItems,
    justify_content: JustifyContent,
) -> (&'static str, Vec<String>) {
    let mut style = vec![
        "display:flex".to_string(),
        format!("flex-direction:{}", flex_direction(direction)),
        format!("flex-wrap:{}", flex_wrap(wrap)),
        format!("align-items:{}", align_items_css(align_items)),
        format!("justify-content:{}", justify_content_css(justify_content)),
    ];
    if let Some(gap) = gap {
        let main_property = match direction {
            FlexDirection::Row => "column-gap",
            FlexDirection::Column => "row-gap",
        };
        style.push(format!("{main_property}:{}px", px(gap)));
    }
    if let Some(line_gap) = line_gap.or(gap) {
        let line_property = match direction {
            FlexDirection::Row => "row-gap",
            FlexDirection::Column => "column-gap",
        };
        style.push(format!("{line_property}:{}px", px(line_gap)));
    }
    push_padding(&mut style, padding);
    push_flex_item(&mut style, flex_grow, flex_shrink);
    let class_name = match direction {
        FlexDirection::Column => "fission-site-column",
        FlexDirection::Row => "fission-site-row",
    };
    (class_name, style)
}

fn grid_layout_style(
    columns: &[GridTrack],
    rows: &[GridTrack],
    column_gap: Option<f32>,
    row_gap: Option<f32>,
    padding: [f32; 4],
) -> Vec<String> {
    let mut style = vec!["display:grid".to_string()];
    if !columns.is_empty() {
        style.push(format!("grid-template-columns:{}", grid_tracks(columns)));
    }
    if !rows.is_empty() {
        style.push(format!("grid-template-rows:{}", grid_tracks(rows)));
    }
    if let Some(gap) = column_gap {
        style.push(format!("column-gap:{}px", px(gap)));
    }
    if let Some(gap) = row_gap {
        style.push(format!("row-gap:{}px", px(gap)));
    }
    push_padding(&mut style, padding);
    style
}

fn flex_direction(direction: FlexDirection) -> &'static str {
    match direction {
        FlexDirection::Row => "row",
        FlexDirection::Column => "column",
    }
}

fn flex_wrap(wrap: FlexWrap) -> &'static str {
    match wrap {
        FlexWrap::NoWrap => "nowrap",
        FlexWrap::Wrap => "wrap",
        FlexWrap::WrapReverse => "wrap-reverse",
    }
}

fn align_items_css(align: AlignItems) -> &'static str {
    match align {
        AlignItems::Start => "flex-start",
        AlignItems::End => "flex-end",
        AlignItems::Center => "center",
        AlignItems::Stretch => "stretch",
        AlignItems::Baseline => "baseline",
    }
}

fn box_alignment_css(align: fission_ir::op::BoxAlignment) -> &'static str {
    match align {
        fission_ir::op::BoxAlignment::Start => "flex-start",
        fission_ir::op::BoxAlignment::Center => "center",
        fission_ir::op::BoxAlignment::End => "flex-end",
        fission_ir::op::BoxAlignment::Stretch => "stretch",
    }
}

fn justify_content_css(justify: JustifyContent) -> &'static str {
    match justify {
        JustifyContent::Start => "flex-start",
        JustifyContent::End => "flex-end",
        JustifyContent::Center => "center",
        JustifyContent::SpaceBetween => "space-between",
        JustifyContent::SpaceAround => "space-around",
        JustifyContent::SpaceEvenly => "space-evenly",
    }
}
