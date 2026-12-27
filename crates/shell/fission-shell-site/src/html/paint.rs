use super::*;

impl HtmlRenderer<'_> {
    pub(super) fn render_paint(&mut self, node: &CoreNode, paint: &PaintOp) -> Result<String> {
        match paint {
            PaintOp::BackdropFilter {
                filter,
                corner_radius,
                corner_radii,
            } => {
                let functions = filter
                    .flatten()
                    .into_iter()
                    .filter_map(|leaf| match leaf {
                        fission_ir::op::BackdropFilter::Blur(sigma) => {
                            Some(format!("blur({}px)", px(*sigma)))
                        }
                        fission_ir::op::BackdropFilter::Saturate(amount) => {
                            Some(format!("saturate({amount})"))
                        }
                        fission_ir::op::BackdropFilter::Brightness(amount) => {
                            Some(format!("brightness({amount})"))
                        }
                        fission_ir::op::BackdropFilter::Chain(_) => None,
                    })
                    .collect::<Vec<_>>()
                    .join(" ");
                let mut style = vec![
                    format!("backdrop-filter:{functions}"),
                    format!("-webkit-backdrop-filter:{functions}"),
                ];
                match corner_radii {
                    Some(radii) if !radii.is_square() => {
                        style.push(format!(
                            "border-radius:{}px {}px {}px {}px",
                            px(radii.top_left),
                            px(radii.top_right),
                            px(radii.bottom_right),
                            px(radii.bottom_left)
                        ));
                        style.push("overflow:hidden".into());
                    }
                    Some(_) => {}
                    None if *corner_radius > 0.0 => {
                        style.push(format!("border-radius:{}px", px(*corner_radius)));
                        style.push("overflow:hidden".into());
                    }
                    None => {}
                }
                style.push("min-height:1px".into());
                self.render_element(
                    "div",
                    node,
                    "fission-site-node fission-site-backdrop-filter",
                    style,
                )
            }
            PaintOp::DrawRect {
                fill,
                stroke,
                corner_radius,
                shadow,
                corner_radii,
                border_sides,
            } => {
                let mut style = self.draw_rect_style(
                    fill.as_ref(),
                    stroke.as_ref(),
                    *corner_radius,
                    shadow.as_ref(),
                    *corner_radii,
                    border_sides.as_ref(),
                );
                style.push("min-height:1px".to_string());
                self.render_element("div", node, "fission-site-node fission-site-rect", style)
            }
            PaintOp::DrawText {
                text,
                size,
                color,
                underline,
                locale,
                wrap,
                paragraph_style,
                ..
            } => {
                if let Some(targets) = &mut self.text_targets {
                    targets.insert(node.id);
                }
                let mut style = self.text_style(*size, *color, *underline, *wrap);
                if paragraph_needs_text_box(paragraph_style.as_ref()) {
                    style.push("display:block".to_string());
                    style.push("width:100%".to_string());
                }
                push_paragraph_style(&mut style, paragraph_style.as_ref());
                let mut class_name = self.class_name("fission-site-text", style);
                class_name.push_str(&self.site_class(node.id));
                let language = language_attribute(locale.as_deref());
                let direction = direction_attribute(paragraph_style.as_ref());
                Ok(format!(
                    "<span class=\"{}\"{language}{direction} data-fission-node=\"{}\">{}</span>",
                    escape_attr(&class_name),
                    node.id,
                    escape_text(text)
                ))
            }
            PaintOp::DrawRichText {
                runs,
                wrap,
                paragraph_style,
                ..
            } => {
                let mut style = Vec::new();
                if paragraph_needs_text_box(paragraph_style.as_ref()) {
                    style.push("display:block".to_string());
                    style.push("width:100%".to_string());
                } else {
                    style.push("display:inline".to_string());
                }
                style.push(format!(
                    "white-space:{}",
                    if *wrap { "pre-wrap" } else { "pre" }
                ));
                push_paragraph_style(&mut style, paragraph_style.as_ref());
                let annotations = self
                    .rich_text_annotations(node.id)
                    .map(|annotations| annotations.to_vec())
                    .unwrap_or_default();
                if annotations.is_empty()
                    && runs.len() == 1
                    && !runs[0].text.is_empty()
                    && node.children.is_empty()
                {
                    if let Some(targets) = &mut self.text_targets {
                        targets.insert(node.id);
                    }
                }
                let content = self.render_rich_text_runs(node, runs, &annotations)?;
                let mut class_name = self.class_name("fission-site-rich-text", style);
                class_name.push_str(&self.site_class(node.id));
                let direction = direction_attribute(paragraph_style.as_ref());
                Ok(format!(
                    "<span class=\"{}\"{direction} data-fission-node=\"{}\">{content}</span>",
                    escape_attr(&class_name),
                    node.id
                ))
            }
            PaintOp::DrawImage {
                request,
                fit,
                alignment,
            } => {
                let mut class_name = self.class_name(
                    "fission-site-img",
                    vec![
                        "width:100%".to_string(),
                        "height:100%".to_string(),
                        format!("object-fit:{}", image_fit_css(*fit)),
                        format!("object-position:{}", image_alignment_css(*alignment)),
                    ],
                );
                class_name.push_str(&self.site_class(node.id));
                Ok(format!(
                    "<img class=\"{}\" src=\"{}\" alt=\"{}\" data-fission-node=\"{}\">",
                    escape_attr(&class_name),
                    escape_attr(&self.resolve_image_src(&request.source)),
                    escape_attr(request.semantic_label.as_deref().unwrap_or("")),
                    node.id
                ))
            }
            PaintOp::DrawImageBatch { .. } => anyhow::bail!(
                "image batches require an interactive graphical renderer (node {})",
                node.id
            ),
            PaintOp::DrawPath {
                path,
                fill,
                stroke,
                view_box,
            } => Ok(self.render_svg_path(node, path, fill.as_ref(), stroke.as_ref(), *view_box)),
            PaintOp::DrawSvg {
                content,
                fill,
                stroke,
            } => {
                let base = if fill.is_some() || stroke.is_some() {
                    "fission-site-svg fission-site-svg-colored"
                } else {
                    "fission-site-svg"
                };
                let mut class_name =
                    self.class_name(base, self.svg_paint_style(fill.as_ref(), stroke.as_ref()));
                class_name.push_str(&self.site_class(node.id));
                Ok(format!(
                    "<span class=\"{}\" data-fission-node=\"{}\">{}</span>",
                    escape_attr(&class_name),
                    node.id,
                    content
                ))
            }
        }
    }

    pub(super) fn coalesced_paint_style(
        &self,
        node: &CoreNode,
        skip: &mut HashSet<WidgetId>,
    ) -> Result<Vec<String>> {
        let mut style = Vec::new();
        let mut shadows = Vec::new();
        for child_id in &node.children {
            let Some(child) = self.ir.nodes.get(child_id) else {
                continue;
            };
            if !is_coalesced_paint_child(child) {
                continue;
            }
            let Op::Paint(PaintOp::DrawRect {
                fill,
                stroke,
                corner_radius,
                shadow,
                corner_radii,
                border_sides,
            }) = &child.op
            else {
                unreachable!("coalesced site paint children are rectangles");
            };
            if let Some(shadow) = shadow {
                shadows.push(self.box_shadow_css(shadow));
            }
            style.extend(self.draw_rect_style(
                fill.as_ref(),
                stroke.as_ref(),
                *corner_radius,
                None,
                *corner_radii,
                border_sides.as_ref(),
            ));
            skip.insert(*child_id);
        }
        if !shadows.is_empty() {
            style.push(format!("box-shadow:{}", shadows.join(",")));
        }
        Ok(style)
    }

    fn draw_rect_style(
        &self,
        fill: Option<&Fill>,
        stroke: Option<&Stroke>,
        corner_radius: f32,
        shadow: Option<&BoxShadow>,
        corner_radii: Option<CornerRadii>,
        border_sides: Option<&BorderSides>,
    ) -> Vec<String> {
        let mut style = Vec::new();
        if let Some(fill) = fill {
            style.push(format!("background:{}", self.fill_css(fill)));
        }
        // Per-edge strokes take precedence, matching the IR's replacement rule.
        // CSS expresses each edge natively, so nothing is approximated here.
        match border_sides {
            Some(sides) if !sides.is_empty() => match sides.as_uniform() {
                Some(stroke) => style.push(format!(
                    "border:{}px {} {}",
                    px(stroke.width),
                    border_line_style(stroke),
                    self.stroke_css(stroke)
                )),
                None => {
                    for (property, side) in [
                        ("border-top", &sides.top),
                        ("border-right", &sides.right),
                        ("border-bottom", &sides.bottom),
                        ("border-left", &sides.left),
                    ] {
                        if let Some(stroke) = side {
                            style.push(format!(
                                "{property}:{}px {} {}",
                                px(stroke.width),
                                border_line_style(stroke),
                                self.stroke_css(stroke)
                            ));
                        }
                    }
                }
            },
            _ => {
                if let Some(stroke) = stroke {
                    style.push(format!(
                        "border:{}px {} {}",
                        px(stroke.width),
                        border_line_style(stroke),
                        self.stroke_css(stroke)
                    ));
                }
            }
        }
        match corner_radii {
            Some(radii) if !radii.is_uniform() => style.push(format!(
                "border-radius:{}px {}px {}px {}px",
                px(radii.top_left),
                px(radii.top_right),
                px(radii.bottom_right),
                px(radii.bottom_left)
            )),
            Some(radii) if radii.top_left > 0.0 => {
                style.push(format!("border-radius:{}px", px(radii.top_left)))
            }
            Some(_) => {}
            None => {
                if corner_radius > 0.0 {
                    style.push(format!("border-radius:{}px", px(corner_radius)));
                }
            }
        }
        if let Some(shadow) = shadow {
            style.push(format!("box-shadow:{}", self.box_shadow_css(shadow)));
        }
        style
    }

    pub(super) fn box_shadow_css(&self, shadow: &BoxShadow) -> String {
        format!(
            "{}{}px {}px {}px {}px {}",
            if shadow.inset { "inset " } else { "" },
            px(shadow.offset.0),
            px(shadow.offset.1),
            px(shadow.blur_radius),
            px(shadow.spread_radius),
            self.color_css(shadow.color)
        )
    }

    fn text_style(&self, size: f32, color: Color, underline: bool, wrap: bool) -> Vec<String> {
        let mut style = vec![
            format!("font-size:{}px", px(size)),
            format!("color:{}", self.color_css(color)),
            format!("white-space:{}", if wrap { "pre-wrap" } else { "pre" }),
        ];
        if underline {
            style.push("text-decoration:underline".to_string());
        }
        style
    }

    fn render_text_run(&mut self, run: &TextRun) -> String {
        let typography = &run.style.typography;
        let mut style = vec![
            format!("font-size:{}px", px(run.style.font_size)),
            format!("color:{}", self.color_css(run.style.color)),
            format!("font-weight:{}", run.style.font_weight),
            format!("letter-spacing:{}px", px(run.style.letter_spacing)),
            format!("word-spacing:{}px", px(typography.word_spacing)),
        ];
        let decorations = &typography.decoration.lines;
        let mut decoration_lines = Vec::new();
        if run.style.underline || decorations.underline {
            decoration_lines.push("underline");
        }
        if decorations.overline {
            decoration_lines.push("overline");
        }
        if decorations.line_through {
            decoration_lines.push("line-through");
        }
        if !decoration_lines.is_empty() {
            style.push(format!(
                "text-decoration-line:{}",
                decoration_lines.join(" ")
            ));
            style.push(format!(
                "text-decoration-style:{}",
                match typography.decoration.style {
                    fission_ir::op::TextDecorationStyle::Solid => "solid",
                    fission_ir::op::TextDecorationStyle::Double => "double",
                    fission_ir::op::TextDecorationStyle::Dotted => "dotted",
                    fission_ir::op::TextDecorationStyle::Dashed => "dashed",
                    fission_ir::op::TextDecorationStyle::Wavy => "wavy",
                }
            ));
            if let Some(color) = typography.decoration.color {
                style.push(format!("text-decoration-color:{}", self.color_css(color)));
            }
            if let Some(thickness) = typography.decoration.thickness {
                style.push(format!("text-decoration-thickness:{}px", px(thickness)));
            }
        }
        if let Some(family) = &run.style.font_family {
            let mut families = vec![self.font_family_css(family)];
            families.extend(
                typography
                    .font_fallback
                    .iter()
                    .map(|family| self.font_family_css(family)),
            );
            style.push(format!("font-family:{}", families.join(",")));
        } else if !typography.font_fallback.is_empty() {
            style.push(format!(
                "font-family:{}",
                typography
                    .font_fallback
                    .iter()
                    .map(|family| self.font_family_css(family))
                    .collect::<Vec<_>>()
                    .join(",")
            ));
        }
        if let Some(line_height) = run.style.line_height {
            style.push(format!("line-height:{}px", px(line_height)));
        }
        if run.style.font_style == FontStyle::Italic {
            style.push("font-style:italic".to_string());
        }
        if let Some(background) = run.style.background_color {
            style.push(format!("background:{}", self.color_css(background)));
            style.push("border-radius:0.35em".to_string());
            style.push("padding:0.1em 0.3em".to_string());
        }
        if let Some(background) = &typography.background {
            style.push(format!("background:{}", self.fill_css(background)));
        }
        if let Some(foreground) = &typography.foreground {
            style.push(format!("background:{}", self.fill_css(foreground)));
            style.push("background-clip:text".to_string());
            style.push("-webkit-background-clip:text".to_string());
            style.push("color:transparent".to_string());
        }
        if !typography.shadows.is_empty() {
            style.push(format!(
                "text-shadow:{}",
                typography
                    .shadows
                    .iter()
                    .map(|shadow| format!(
                        "{}px {}px {}px {}",
                        px(shadow.offset.0),
                        px(shadow.offset.1),
                        px(shadow.blur_radius),
                        self.color_css(shadow.color)
                    ))
                    .collect::<Vec<_>>()
                    .join(",")
            ));
        }
        if !typography.font_features.is_empty() {
            style.push(format!(
                "font-feature-settings:{}",
                typography
                    .font_features
                    .iter()
                    .map(|feature| format!("'{}' {}", escape_attr(&feature.tag), feature.value))
                    .collect::<Vec<_>>()
                    .join(",")
            ));
        }
        if !typography.font_variations.is_empty() {
            style.push(format!(
                "font-variation-settings:{}",
                typography
                    .font_variations
                    .iter()
                    .map(|variation| format!(
                        "'{}' {}",
                        escape_attr(&variation.axis),
                        px(variation.value)
                    ))
                    .collect::<Vec<_>>()
                    .join(",")
            ));
        }
        if typography.baseline == fission_ir::op::TextBaseline::Ideographic {
            style.push("dominant-baseline:ideographic".to_string());
        }
        if typography.leading_distribution == fission_ir::op::TextLeadingDistribution::Even {
            style.push("text-box-trim:trim-both".to_string());
        }
        style.push(format!(
            "line-break:{}",
            match typography.line_break {
                fission_ir::op::TextLineBreakPolicy::Auto => "auto",
                fission_ir::op::TextLineBreakPolicy::Normal => "normal",
                fission_ir::op::TextLineBreakPolicy::Strict => "strict",
                fission_ir::op::TextLineBreakPolicy::Loose => "loose",
                fission_ir::op::TextLineBreakPolicy::Anywhere => "anywhere",
            }
        ));
        style.push(format!(
            "hyphens:{}",
            match typography.hyphenation {
                fission_ir::op::TextHyphenation::None => "none",
                fission_ir::op::TextHyphenation::Auto => "auto",
            }
        ));
        let class_name = self.class_name("fission-site-text-run", style);
        let language = language_attribute(run.style.locale.as_deref());
        format!(
            "<span class=\"{}\"{language}>{}</span>",
            escape_attr(&class_name),
            escape_text(&run.text)
        )
    }

    fn render_rich_text_runs(
        &mut self,
        node: &CoreNode,
        runs: &[TextRun],
        annotations: &[RichTextAnnotation],
    ) -> Result<String> {
        let mut content = String::new();
        let mut rendered_inline_children = HashSet::new();
        let mut active_annotations: Vec<&RichTextAnnotation> = Vec::new();
        let mut run_start = 0usize;
        for run in runs {
            let run_end = run_start.saturating_add(run.text.len());
            if run.text.is_empty() {
                if let Some(marker) = decode_inline_widget_marker(run.style.font_family.as_deref())
                {
                    // A real inline widget may itself contain an interactive
                    // element. Keep it outside text links rather than nesting
                    // anchors or buttons inside an anchor.
                    for annotation in active_annotations.drain(..).rev() {
                        content.push_str(Self::rich_text_annotation_closing(annotation));
                    }
                    if let Ok(child_index) = usize::try_from(marker.id) {
                        if let Some(child_id) = node.children.get(child_index) {
                            if rendered_inline_children.insert(*child_id) {
                                let child = self.render_node(*child_id)?;
                                if marker.overlay {
                                    let width = px(marker.width.max(0.0));
                                    let height = px(marker.height.max(0.0));
                                    let font_size = px(run.style.font_size);
                                    // A zero-size inline-block is still atomic and creates
                                    // wrapping opportunities. Keep a plain zero-metric
                                    // inline anchor with only out-of-flow content. Its
                                    // bottom edge is the baseline; restore a usable font
                                    // on the positioned subtree instead of inheriting zero.
                                    content.push_str(&format!(
                                        "<span style=\"position:relative;font-size:0;line-height:0;vertical-align:baseline\"><span style=\"position:absolute;left:0;bottom:0;width:{width}px;height:{height}px;font-size:{font_size}px;line-height:normal\">{child}</span></span>"
                                    ));
                                } else {
                                    content.push_str(&child);
                                }
                            }
                        }
                    }
                    run_start = run_end;
                    continue;
                }
            }
            let mut boundaries = vec![run_start, run_end];
            for annotation in annotations {
                let start = annotation.range.start.max(run_start).min(run_end);
                let end = annotation.range.end.max(run_start).min(run_end);
                let relative_start = start.saturating_sub(run_start);
                let relative_end = end.saturating_sub(run_start);
                if start < end && run.text.is_char_boundary(relative_start) {
                    boundaries.push(start);
                }
                if start < end && run.text.is_char_boundary(relative_end) {
                    boundaries.push(end);
                }
            }
            boundaries.sort_unstable();
            boundaries.dedup();

            for bounds in boundaries.windows(2) {
                let segment_start = bounds[0];
                let segment_end = bounds[1];
                if segment_start == segment_end {
                    continue;
                }
                let relative_start = segment_start - run_start;
                let relative_end = segment_end - run_start;
                let mut segment = run.clone();
                segment.text = run.text[relative_start..relative_end].to_string();
                let rendered = self.render_text_run(&segment);
                let mut segment_annotations = annotations
                    .iter()
                    .filter(|annotation| {
                        annotation.range.start <= segment_start
                            && annotation.range.end >= segment_end
                    })
                    .collect::<Vec<_>>();
                segment_annotations.sort_by_key(|annotation| {
                    annotation.range.end.saturating_sub(annotation.range.start)
                });
                // A style change does not create a new link or another Tab
                // stop. Nested annotations select the innermost destination;
                // HTML anchors cannot nest, so resume the outer link afterward.
                let segment_link = segment_annotations
                    .iter()
                    .copied()
                    .find(|annotation| Self::rich_text_annotation_is_link(annotation));
                // Preserve parent semantics outside their child annotations,
                // including when the parent and child cover the same bytes.
                let next_annotations = segment_annotations
                    .iter()
                    .rev()
                    .copied()
                    .filter(|annotation| {
                        if Self::rich_text_annotation_is_link(annotation) {
                            segment_link.is_some_and(|link| std::ptr::eq(link, *annotation))
                        } else {
                            annotation.semantics_label.is_some()
                                || annotation.semantics_identifier.is_some()
                                || annotation.spell_out.unwrap_or(false)
                        }
                    })
                    .collect::<Vec<_>>();
                let common = active_annotations
                    .iter()
                    .zip(&next_annotations)
                    .take_while(|(active, next)| std::ptr::eq(**active, **next))
                    .count();
                for annotation in active_annotations.drain(common..).rev() {
                    content.push_str(Self::rich_text_annotation_closing(annotation));
                }
                for annotation in &next_annotations[common..] {
                    content.push_str(&self.rich_text_annotation_opening(annotation));
                }
                active_annotations = next_annotations;
                content.push_str(&rendered);
            }
            run_start = run_end;
        }
        for annotation in active_annotations.into_iter().rev() {
            content.push_str(Self::rich_text_annotation_closing(annotation));
        }
        for child_id in &node.children {
            // Inline hyperlink semantics exist for retained focus and native
            // accessibility. Their visible content was rendered from the
            // annotation range above; do not append a second empty anchor.
            let generated_link = self.ir.nodes.get(child_id).is_some_and(|child| {
                child.children.is_empty()
                    && matches!(&child.op, Op::Semantics(semantics)
                    if semantics.role == Role::Link
                        && semantics.hyperlink.is_some()
                        && annotations.iter().any(|annotation| {
                            annotation.hyperlink == semantics.hyperlink
                                && annotation.semantics_identifier == semantics.identifier
                        }))
            });
            if generated_link {
                continue;
            }
            if rendered_inline_children.insert(*child_id) {
                content.push_str(&self.render_node(*child_id)?);
            }
        }
        Ok(content)
    }

    fn rich_text_annotation_attrs(&self, annotation: &RichTextAnnotation) -> String {
        let mut attrs = String::new();
        if let Some(label) = annotation.semantics_label.as_deref() {
            attrs.push_str(&format!(" aria-label=\"{}\"", escape_attr(label)));
        }
        if let Some(identifier) = annotation.semantics_identifier.as_deref() {
            attrs.push_str(&format!(
                " data-fission-semantics=\"{}\"",
                escape_attr(identifier)
            ));
        }
        attrs
    }

    fn rich_text_link_opening(&self, annotation: &RichTextAnnotation) -> String {
        let attrs = self.rich_text_annotation_attrs(annotation);
        if let Some(hyperlink) = annotation.hyperlink.as_ref() {
            let (class, link_attrs) =
                self.hyperlink_attrs(hyperlink, annotation.semantics_identifier.as_deref(), true);
            format!("<a class=\"{class}\"{link_attrs}{attrs}>")
        } else {
            let target = annotation
                .semantics_identifier
                .as_deref()
                .and_then(|id| id.strip_prefix("markdown-link:"))
                .expect("link annotations have a destination");
            let link_attrs = self.link_destination_attrs(target);
            format!("<a class=\"fission-site-link fission-site-markdown-link\"{link_attrs}{attrs}>")
        }
    }

    fn rich_text_annotation_is_link(annotation: &RichTextAnnotation) -> bool {
        annotation.hyperlink.is_some()
            || annotation
                .semantics_identifier
                .as_deref()
                .is_some_and(|id| id.starts_with("markdown-link:"))
    }

    fn rich_text_annotation_closing(annotation: &RichTextAnnotation) -> &'static str {
        if Self::rich_text_annotation_is_link(annotation) {
            "</a>"
        } else {
            "</span>"
        }
    }

    fn rich_text_annotation_opening(&self, annotation: &RichTextAnnotation) -> String {
        if Self::rich_text_annotation_is_link(annotation) {
            return self.rich_text_link_opening(annotation);
        }
        let mut attrs = self.rich_text_annotation_attrs(annotation);
        if annotation.spell_out.unwrap_or(false) {
            attrs.push_str(" role=\"text\"");
        }
        format!("<span{attrs}>")
    }

    pub(super) fn fill_css(&self, fill: &Fill) -> String {
        // CSS has no reflect mode, but reflect is exactly a repeat over a stop
        // list mirrored about its midpoint, so it is emulated rather than
        // approximated. The mirrored list spans two periods of the original.
        let (prefix, reflect) = match fill.extend() {
            GradientExtend::Pad => ("", false),
            GradientExtend::Repeat => ("repeating-", false),
            GradientExtend::Reflect => ("repeating-", true),
        };
        let resolved = |stops: &[(f32, Color)]| -> (Vec<(f32, Color)>, f32) {
            if reflect {
                let mut out: Vec<(f32, Color)> = stops.iter().map(|(o, c)| (o * 0.5, *c)).collect();
                out.extend(stops.iter().rev().map(|(o, c)| (1.0 - o * 0.5, *c)));
                (out, 2.0)
            } else {
                (stops.to_vec(), 1.0)
            }
        };
        let stop_list = |stops: &[(f32, Color)], position: &dyn Fn(f32) -> String| {
            stops
                .iter()
                .map(|(offset, color)| format!("{} {}", self.color_css(*color), position(*offset)))
                .collect::<Vec<_>>()
                .join(",")
        };

        match fill {
            Fill::Solid(color) => self.color_css(*color),
            Fill::LinearGradient {
                start, end, stops, ..
            } => {
                let line = CssLinearGradientLine::new(*start, *end);
                let (stops, period) = resolved(stops);
                let stops = stop_list(&stops, &|offset| {
                    format!("{}%", px(line.css_position(offset * period) * 100.0))
                });
                format!(
                    "{prefix}linear-gradient({}deg,{stops})",
                    px(line.angle_degrees)
                )
            }
            Fill::RadialGradient {
                center,
                radius,
                stops,
                ..
            } => {
                // The IR radius is a fraction of the larger side and CSS offers
                // no length that tracks it, so the radius is written as a
                // percentage of each side. That is exact for a square box and
                // stretches into an ellipse otherwise.
                let (stops, period) = resolved(stops);
                let stops = stop_list(&stops, &|offset| {
                    format!("{}%", px(offset * period * 100.0))
                });
                format!(
                    "{prefix}radial-gradient({r}% {r}% at {}% {}%,{stops})",
                    px(center.0 * 100.0),
                    px(center.1 * 100.0),
                    r = px(radius * 100.0),
                )
            }
            Fill::SweepGradient {
                center,
                start_angle,
                end_angle,
                stops,
                ..
            } => {
                let sweep = css_sweep(*start_angle, *end_angle);
                let (stops, period) = resolved(stops);
                let stops = stop_list(&stops, &|offset| {
                    format!("{}deg", px(offset * period * sweep.span_degrees))
                });
                format!(
                    "{prefix}conic-gradient(from {}deg at {}% {}%,{stops})",
                    px(sweep.from_degrees),
                    px(center.0 * 100.0),
                    px(center.1 * 100.0)
                )
            }
        }
    }

    fn stroke_css(&self, stroke: &Stroke) -> String {
        match &stroke.fill {
            Fill::Solid(color) => self.color_css(*color),
            fill => self.fill_css(fill),
        }
    }

    pub(super) fn svg_paint_style(
        &self,
        fill: Option<&Fill>,
        stroke: Option<&Stroke>,
    ) -> Vec<String> {
        let mut style = Vec::new();
        if let Some(fill) = fill {
            style.push(format!("fill:{}", self.fill_css(fill)));
        } else {
            style.push("fill:currentColor".to_string());
        }
        if let Some(stroke) = stroke {
            style.push(format!("stroke:{}", self.stroke_css(stroke)));
            style.push(format!("stroke-width:{}", px(stroke.width)));
            if let Some(dash_array) = stroke.dash_array.as_ref() {
                let values = dash_array
                    .iter()
                    .map(|value| px(*value))
                    .collect::<Vec<_>>()
                    .join(" ");
                style.push(format!("stroke-dasharray:{values}"));
            }
            style.push(format!("stroke-linecap:{}", line_cap_css(stroke.line_cap)));
            style.push(format!(
                "stroke-linejoin:{}",
                line_join_css(stroke.line_join)
            ));
        }
        style
    }

    pub(super) fn color_css(&self, color: Color) -> String {
        self.options
            .css_variables
            .color_var(color)
            .map(|name| format!("var(--fs-color-{name})"))
            .unwrap_or_else(|| raw_color_css(color))
    }

    fn font_family_css(&self, family: &str) -> String {
        self.options
            .css_variables
            .font_var(family)
            .map(|name| format!("var(--fs-font-{name})"))
            .unwrap_or_else(|| family.to_string())
    }
}

fn push_paragraph_style(
    style: &mut Vec<String>,
    paragraph: Option<&fission_ir::op::TextParagraphStyle>,
) {
    if let Some(paragraph) = paragraph {
        style.push(format!(
            "text-align:{}",
            text_align_css(paragraph.text_align)
        ));
        if let Some(lines) = paragraph.max_lines {
            style.push("display:-webkit-box".to_string());
            style.push("-webkit-box-orient:vertical".to_string());
            style.push(format!("-webkit-line-clamp:{lines}"));
        }
        match paragraph.overflow {
            TextOverflow::Clip => style.push("overflow:hidden".to_string()),
            TextOverflow::Ellipsis => {
                style.push("overflow:hidden".to_string());
                style.push("text-overflow:ellipsis".to_string());
            }
            TextOverflow::Fade => style.push("overflow:hidden".to_string()),
            TextOverflow::Visible => {}
        }
    }
}

fn language_attribute(locale: Option<&str>) -> String {
    locale
        .filter(|locale| !locale.trim().is_empty())
        .map(|locale| format!(" lang=\"{}\"", escape_attr(locale)))
        .unwrap_or_default()
}

fn direction_attribute(paragraph: Option<&fission_ir::op::TextParagraphStyle>) -> &'static str {
    match paragraph.map(|style| style.text_direction) {
        Some(fission_ir::op::TextDirection::Ltr) => " dir=\"ltr\"",
        Some(fission_ir::op::TextDirection::Rtl) => " dir=\"rtl\"",
        Some(fission_ir::op::TextDirection::Auto) => " dir=\"auto\"",
        None => "",
    }
}

fn paragraph_needs_text_box(paragraph: Option<&fission_ir::op::TextParagraphStyle>) -> bool {
    matches!(
        paragraph.map(|style| style.text_align),
        Some(TextAlign::Center | TextAlign::Right | TextAlign::End | TextAlign::Justify)
    )
}
