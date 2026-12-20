use super::*;

impl TextInputController {
    pub(super) fn input_wrapper_geometry<'a>(
        ctx: &'a ControllerContext<'_>,
        focused_id: WidgetId,
    ) -> Option<&'a fission_layout::LayoutNodeGeometry> {
        let wrapper_id = ctx.ir.nodes.get(&focused_id)?.children.first().copied()?;
        ctx.layout.get_node_geometry(wrapper_id)
    }

    pub(super) fn text_local_point_from_screen(
        ctx: &ControllerContext<'_>,
        scroll_id: WidgetId,
        scroll_direction: FlexDirection,
        scroll_geom: &fission_layout::LayoutNodeGeometry,
        point: fission_layout::LayoutPoint,
    ) -> fission_layout::LayoutPoint {
        let mut ancestor_scroll_x = 0.0f32;
        let mut ancestor_scroll_y = 0.0f32;
        let mut walk = ctx.ir.nodes.get(&scroll_id).and_then(|node| node.parent);
        while let Some(parent_id) = walk {
            if let Some(parent_node) = ctx.ir.nodes.get(&parent_id) {
                if let Op::Layout(LayoutOp::Scroll { direction, .. }) = &parent_node.op {
                    let offset = ctx.scroll.get_offset(parent_id);
                    match direction {
                        FlexDirection::Row => ancestor_scroll_x += offset,
                        FlexDirection::Column => ancestor_scroll_y += offset,
                    }
                }
                walk = parent_node.parent;
            } else {
                break;
            }
        }

        let own_scroll_offset = ctx.scroll.get_offset(scroll_id);
        let mut local_x = point.x - scroll_geom.rect.origin.x + ancestor_scroll_x;
        let mut local_y = point.y - scroll_geom.rect.origin.y + ancestor_scroll_y;
        match scroll_direction {
            FlexDirection::Row => local_x += own_scroll_offset,
            FlexDirection::Column => local_y += own_scroll_offset,
        }

        fission_layout::LayoutPoint::new(local_x, local_y)
    }

    pub(super) fn line_metric_for_index<'a>(
        line_metrics: &'a [fission_layout::LineMetric],
        caret_index: usize,
    ) -> Option<(usize, &'a fission_layout::LineMetric)> {
        line_metrics
            .iter()
            .enumerate()
            .find(|(_, line)| caret_index >= line.start_index && caret_index <= line.end_index)
            .or_else(|| line_metrics.iter().enumerate().last())
    }

    pub(super) fn local_text_point_for_index(
        measurer: &std::sync::Arc<dyn fission_layout::TextMeasurer>,
        layout: &fission_layout::LayoutSnapshot,
        ir: &fission_ir::CoreIR,
        focused_id: WidgetId,
        text_op_node_id: WidgetId,
        wrapper_geom: &fission_layout::LayoutNodeGeometry,
        scroll_geom: &fission_layout::LayoutNodeGeometry,
        scroll_direction: FlexDirection,
        scroll_offset: f32,
        metric_text: &str,
        metric_index: usize,
    ) -> Option<fission_layout::LayoutPoint> {
        let font_size = Self::extract_font_size(ir, focused_id).unwrap_or(16.0);
        let paragraph = Self::extract_paragraph_style(ir, focused_id).unwrap_or_default();
        let render_width = if scroll_direction == FlexDirection::Column {
            Some(scroll_geom.rect.size.width)
        } else {
            None
        };
        let resolved = Self::resolved_paragraph_for_text(layout, text_op_node_id, metric_text);
        let (caret_x, caret_y, line_height) = if let Some(resolved) = resolved {
            let caret = resolved.caret(metric_index, false)?;
            (caret.position.x, caret.position.y, caret.height.max(1.0))
        } else {
            let (mut caret_x, caret_y) =
                measurer.get_caret_position(metric_text, font_size, render_width, metric_index);
            let line_metrics = measurer.get_line_metrics(metric_text, font_size, render_width);
            let (line_index, line_metric) =
                Self::line_metric_for_index(&line_metrics, metric_index)?;
            let is_last_line = line_index + 1 == line_metrics.len();
            if let Some(width) = render_width {
                caret_x += Self::paragraph_line_x_offset(
                    paragraph,
                    width,
                    line_metric.width,
                    is_last_line,
                );
            }
            (caret_x, caret_y, line_metric.height.max(1.0))
        };

        let visible_x = if scroll_direction == FlexDirection::Row {
            caret_x - scroll_offset
        } else {
            caret_x
        };
        let visible_y = if scroll_direction == FlexDirection::Column {
            caret_y - scroll_offset
        } else {
            caret_y
        };

        let local_x = (scroll_geom.rect.origin.x - wrapper_geom.rect.origin.x) + visible_x;
        let local_y =
            (scroll_geom.rect.origin.y - wrapper_geom.rect.origin.y) + visible_y + line_height;

        Some(fission_layout::LayoutPoint::new(local_x, local_y))
    }

    pub(super) fn clear_text_input_affordances(ctx: &mut ControllerContext, focused_id: WidgetId) {
        if let Some(state) = ctx.text_edit.states.get_mut(&focused_id) {
            state.affordances = Default::default();
        }
    }

    /// Records whether the field is being used by touch, which decides whether selection handles
    /// are shown. Mobile targets always use touch affordances.
    pub(super) fn note_pointer_kind(
        ctx: &mut ControllerContext,
        focused_id: WidgetId,
        kind: crate::event::PointerKind,
    ) {
        let touch = crate::ui::widgets::selection_region::SelectionPlatformStyle::Adaptive
            .uses_touch_affordances(kind);
        ctx.text_edit
            .get_mut_or_default(focused_id)
            .affordances
            .touch_handles = touch;
    }

    pub(super) fn sync_text_input_affordances(
        ctx: &mut ControllerContext,
        focused_id: WidgetId,
        semantics: &Semantics,
        value: &str,
        toolbar_visible: bool,
        toolbar_anchor_override: Option<fission_layout::LayoutPoint>,
    ) {
        let Some(measurer) = ctx.measurer else {
            Self::clear_text_input_affordances(ctx, focused_id);
            return;
        };
        let Some(wrapper_geom) = Self::input_wrapper_geometry(ctx, focused_id).cloned() else {
            Self::clear_text_input_affordances(ctx, focused_id);
            return;
        };
        let Some((scroll_id, text_node_id, scroll_direction)) =
            Self::find_scroll_container_and_text_op(ctx.ir, focused_id)
        else {
            Self::clear_text_input_affordances(ctx, focused_id);
            return;
        };
        let Some(scroll_geom) = ctx.layout.get_node_geometry(scroll_id).cloned() else {
            Self::clear_text_input_affordances(ctx, focused_id);
            return;
        };

        let display_value = Self::display_value_for_metrics(
            ctx,
            focused_id,
            semantics.value.as_deref().unwrap_or(value),
        );
        let source_value = ctx
            .text_edit
            .get(focused_id)
            .map(|state| state.committed_text())
            .unwrap_or_else(|| semantics.value.as_deref().unwrap_or(value).to_owned());
        let metric_text = if semantics.masked {
            Self::mask_text_for_metrics(&display_value)
        } else {
            display_value.clone()
        };
        let (caret, anchor, active_handle) = {
            let state = ctx.text_edit.get_mut_or_default(focused_id);
            (state.caret, state.anchor, state.affordances.active_handle)
        };

        let map_metric_index = |index: usize| {
            let display_index = if semantics.masked {
                index.min(display_value.len())
            } else {
                Self::source_offset_to_display(
                    ctx,
                    focused_id,
                    &source_value,
                    index,
                    crate::TextAffinity::Downstream,
                )
            };
            if semantics.masked {
                Self::masked_byte_offset_from_source(&display_value, &metric_text, display_index)
            } else {
                display_index.min(metric_text.len())
            }
        };

        let scroll_offset = ctx.scroll.get_offset(scroll_id);
        let caret_point = Self::local_text_point_for_index(
            measurer,
            ctx.layout,
            ctx.ir,
            focused_id,
            text_node_id,
            &wrapper_geom,
            &scroll_geom,
            scroll_direction,
            scroll_offset,
            &metric_text,
            map_metric_index(caret),
        );
        let anchor_point = Self::local_text_point_for_index(
            measurer,
            ctx.layout,
            ctx.ir,
            focused_id,
            text_node_id,
            &wrapper_geom,
            &scroll_geom,
            scroll_direction,
            scroll_offset,
            &metric_text,
            map_metric_index(anchor),
        );

        let selection_range = if caret == anchor {
            None
        } else {
            Some((caret.min(anchor), caret.max(anchor)))
        };

        let toolbar_anchor = if let Some(override_point) = toolbar_anchor_override {
            Some(override_point)
        } else {
            match (caret_point, anchor_point, selection_range) {
                (Some(caret_point), Some(anchor_point), Some(_)) => {
                    Some(fission_layout::LayoutPoint::new(
                        (caret_point.x + anchor_point.x) * 0.5,
                        caret_point.y.min(anchor_point.y),
                    ))
                }
                (Some(point), _, None) => Some(point),
                _ => None,
            }
        };

        let state = ctx.text_edit.get_mut_or_default(focused_id);
        state.affordances.toolbar_visible = toolbar_visible;
        state.affordances.toolbar_anchor = toolbar_anchor;
        state.affordances.magnifier_visible = active_handle.is_some();
        state.affordances.magnifier_anchor = match active_handle {
            Some(TextSelectionHandleKind::Caret) => caret_point,
            Some(TextSelectionHandleKind::Start) => anchor_point,
            Some(TextSelectionHandleKind::End) => caret_point,
            None => None,
        };
        if selection_range.is_some() {
            let (start_point, end_point) = if caret <= anchor {
                (caret_point, anchor_point)
            } else {
                (anchor_point, caret_point)
            };
            state.affordances.caret_handle = None;
            state.affordances.selection_start_handle = start_point;
            state.affordances.selection_end_handle = end_point;
        } else {
            state.affordances.caret_handle = caret_point;
            state.affordances.selection_start_handle = None;
            state.affordances.selection_end_handle = None;
        }
    }

    pub(super) fn trim_line_end(value: &str, end: usize) -> usize {
        let end = end.min(value.len());
        if end > 0 && value.as_bytes()[end - 1] == b'\n' {
            end - 1
        } else {
            end
        }
    }

    pub(super) fn current_line_bounds(
        ctx: &ControllerContext,
        focused_id: WidgetId,
        semantics: &Semantics,
        value: &str,
        caret: usize,
    ) -> (usize, usize) {
        let caret = caret.min(value.len());
        let projection = Self::editor_fold_projection(ctx, focused_id, value);
        let display_value = projection
            .as_ref()
            .map(crate::TextFoldProjection::display_text)
            .unwrap_or(value);
        let display_caret = projection
            .as_ref()
            .and_then(|projection| {
                projection
                    .source_to_display(value, caret, crate::TextAffinity::Downstream)
                    .ok()
            })
            .map(|offset| match offset {
                crate::TextFoldDisplayOffset::Display(position)
                | crate::TextFoldDisplayOffset::Source(position) => position.utf8_offset(),
                crate::TextFoldDisplayOffset::Placeholder {
                    source_position, ..
                } => source_position.utf8_offset(),
            })
            .unwrap_or(caret);
        let to_source_bounds = |start: usize, end: usize| {
            if projection.is_some() {
                (
                    Self::display_offset_to_source(
                        ctx,
                        focused_id,
                        value,
                        start,
                        crate::TextAffinity::Upstream,
                    ),
                    Self::display_offset_to_source(
                        ctx,
                        focused_id,
                        value,
                        end,
                        crate::TextAffinity::Downstream,
                    ),
                )
            } else {
                (start, end)
            }
        };
        if semantics.multiline {
            if let Some(measurer) = ctx.measurer {
                if let Some((scroll_id, text_op_node_id, _scroll_direction)) =
                    Self::find_scroll_container_and_text_op(ctx.ir, focused_id)
                {
                    if let Some(scroll_geom) = ctx.layout.get_node_geometry(scroll_id) {
                        if let Some(paragraph) = Self::resolved_paragraph_for_text(
                            ctx.layout,
                            text_op_node_id,
                            display_value,
                        ) {
                            if let Some(line) = paragraph
                                .lines
                                .iter()
                                .find(|line| {
                                    display_caret >= line.start_index
                                        && display_caret <= line.end_index
                                })
                                .or_else(|| paragraph.lines.last())
                            {
                                let start = line.start_index.min(display_value.len());
                                let end = Self::trim_line_end(display_value, line.end_index);
                                let (start, end) = to_source_bounds(start.min(end), end);
                                return (start.min(end), end);
                            }
                        }
                        let font_size = Self::extract_font_size(ctx.ir, focused_id).unwrap_or(16.0);
                        let line_metrics = measurer.get_line_metrics(
                            display_value,
                            font_size,
                            Some(scroll_geom.rect.size.width),
                        );
                        if let Some(line) = line_metrics
                            .iter()
                            .find(|line| {
                                display_caret >= line.start_index && display_caret <= line.end_index
                            })
                            .or_else(|| line_metrics.last())
                        {
                            let start = line.start_index.min(display_value.len());
                            let end = Self::trim_line_end(display_value, line.end_index);
                            let (start, end) = to_source_bounds(start.min(end), end);
                            return (start.min(end), end);
                        }
                    }
                }
            }

            let start = display_value[..display_caret]
                .rfind('\n')
                .map(|pos| pos + 1)
                .unwrap_or(0);
            let end = display_value[display_caret..]
                .find('\n')
                .map(|offset| display_caret + offset)
                .unwrap_or(display_value.len());
            to_source_bounds(start.min(end), end)
        } else {
            to_source_bounds(0, display_value.len())
        }
    }

    pub(super) fn resolve_editing_value(
        ctx: &mut ControllerContext,
        focused_id: WidgetId,
        semantic_value: &str,
    ) -> (String, usize, usize) {
        Self::sync_runtime_state(ctx, focused_id, semantic_value);
        let st = ctx.text_edit.get_mut_or_default(focused_id);
        let value = st.committed_text();
        (value, st.caret, st.anchor)
    }

    pub(super) fn display_value_for_metrics(
        ctx: &mut ControllerContext,
        focused_id: WidgetId,
        semantic_value: &str,
    ) -> String {
        Self::sync_runtime_state(ctx, focused_id, semantic_value);
        let Some(state) = ctx.text_edit.get(focused_id) else {
            return semantic_value.to_owned();
        };
        let (display_text, _) = state.display_text();
        if state.preedit.is_some()
            || state.platform_composing.is_some()
            || !state.editor.folds.iter().any(|fold| fold.collapsed)
        {
            // IME offsets are defined against the unprojected composing value.
            // Keep folds out of the paragraph until composition commits.
            return display_text;
        }

        crate::TextFoldProjection::new(&display_text, &state.editor.folds)
            .map(|projection| projection.display_text().to_owned())
            .unwrap_or(display_text)
    }

    pub(super) fn editor_fold_projection(
        ctx: &ControllerContext<'_>,
        focused_id: WidgetId,
        source: &str,
    ) -> Option<crate::TextFoldProjection> {
        if ctx
            .ir
            .nodes
            .get(&focused_id)
            .is_some_and(|node| matches!(&node.op, Op::Semantics(semantics) if semantics.masked))
        {
            return None;
        }
        let state = ctx.text_edit.get(focused_id)?;
        if state.preedit.is_some() || state.platform_composing.is_some() {
            return None;
        }
        if !state.editor.folds.iter().any(|fold| fold.collapsed) {
            return None;
        }
        crate::TextFoldProjection::new(source, &state.editor.folds).ok()
    }

    pub(super) fn source_offset_to_display(
        ctx: &ControllerContext<'_>,
        focused_id: WidgetId,
        source: &str,
        offset: usize,
        affinity: crate::TextAffinity,
    ) -> usize {
        Self::editor_fold_projection(ctx, focused_id, source)
            .and_then(|projection| projection.source_to_display(source, offset, affinity).ok())
            .and_then(|mapped| match mapped {
                crate::TextFoldDisplayOffset::Display(position)
                | crate::TextFoldDisplayOffset::Source(position) => Some(position.utf8_offset()),
                crate::TextFoldDisplayOffset::Placeholder {
                    source_position, ..
                } => Some(source_position.utf8_offset()),
            })
            .unwrap_or(offset.min(source.len()))
    }

    pub(super) fn display_offset_to_source(
        ctx: &ControllerContext<'_>,
        focused_id: WidgetId,
        source: &str,
        offset: usize,
        affinity: crate::TextAffinity,
    ) -> usize {
        Self::editor_fold_projection(ctx, focused_id, source)
            .and_then(|projection| projection.display_to_source(source, offset, affinity).ok())
            .and_then(|mapped| match mapped {
                crate::TextFoldDisplayOffset::Display(position)
                | crate::TextFoldDisplayOffset::Source(position) => Some(position.utf8_offset()),
                crate::TextFoldDisplayOffset::Placeholder {
                    source_position, ..
                } => Some(source_position.utf8_offset()),
            })
            .unwrap_or(offset.min(source.len()))
    }

    /// Returns a collapsed fold when the pointer lies over one of its shaped
    /// placeholder clusters. This uses glyph geometry rather than the nearest
    /// caret boundary, because a one-grapheme placeholder has only its two
    /// source-side caret stops.
    pub(super) fn folded_placeholder_at_point(
        ctx: &ControllerContext<'_>,
        focused_id: WidgetId,
        source: &str,
        point: fission_layout::LayoutPoint,
    ) -> Option<crate::TextFoldRange> {
        let state = ctx.text_edit.get(focused_id)?;
        let projection = Self::editor_fold_projection(ctx, focused_id, source)?;
        let (_, text_node_id, _) = Self::find_scroll_container_and_text_op(ctx.ir, focused_id)?;
        let paragraph =
            Self::resolved_paragraph_for_text(ctx.layout, text_node_id, projection.display_text())?;

        state
            .editor
            .folds
            .iter()
            .enumerate()
            .find_map(|(fold_index, fold)| {
                if !fold.collapsed {
                    return None;
                }
                let display_range = projection.placeholder_display_range(fold_index)?;
                paragraph
                    .clusters
                    .iter()
                    .any(|cluster| {
                        cluster.start_index < display_range.end
                            && cluster.end_index > display_range.start
                            && cluster.rect.contains(point)
                    })
                    .then(|| fold.clone())
            })
    }

    pub(super) fn mask_text_for_metrics(text: &str) -> String {
        let mut masked = String::new();
        for _ in text.graphemes(true) {
            masked.push('•');
        }
        masked
    }

    pub(super) fn masked_byte_offset_from_source(
        source: &str,
        masked: &str,
        source_byte_offset: usize,
    ) -> usize {
        let clamped = source_byte_offset.min(source.len());
        let grapheme_count = source[..clamped].graphemes(true).count();
        masked
            .grapheme_indices(true)
            .nth(grapheme_count)
            .map(|(idx, _)| idx)
            .unwrap_or(masked.len())
    }

    pub(super) fn source_byte_offset_from_masked(
        source: &str,
        masked: &str,
        masked_byte_offset: usize,
    ) -> usize {
        let clamped = masked_byte_offset.min(masked.len());
        let grapheme_count = masked[..clamped].graphemes(true).count();
        source
            .grapheme_indices(true)
            .nth(grapheme_count)
            .map(|(idx, _)| idx)
            .unwrap_or(source.len())
    }

    pub(super) fn clamp_caret_to_value(value: &str, caret: usize) -> usize {
        if caret > value.len() {
            value.len()
        } else {
            caret
        }
    }

    pub(super) fn prev_grapheme_boundary(value: &str, idx: usize) -> usize {
        let mut last = 0;
        for (pos, _) in value.grapheme_indices(true) {
            if pos >= idx {
                break;
            }
            last = pos;
        }
        last
    }

    pub(super) fn next_grapheme_boundary(value: &str, idx: usize) -> usize {
        for (pos, _) in value.grapheme_indices(true) {
            if pos > idx {
                return pos;
            }
        }
        value.len()
    }

    pub(super) fn prev_word_boundary(value: &str, idx: usize) -> usize {
        let at = idx.min(value.len());
        let segments: Vec<(usize, &str)> = value.split_word_bound_indices().collect();
        for (start, segment) in segments.into_iter().rev() {
            let end = start + segment.len();
            if end > at {
                continue;
            }
            if segment.chars().any(|ch| ch.is_alphanumeric() || ch == '_') {
                return start;
            }
        }
        0
    }

    pub(super) fn next_word_boundary(value: &str, idx: usize) -> usize {
        let at = idx.min(value.len());
        for (start, segment) in value.split_word_bound_indices() {
            let end = start + segment.len();
            if end <= at {
                continue;
            }
            if segment.chars().any(|ch| ch.is_alphanumeric() || ch == '_') {
                return end;
            }
        }
        value.len()
    }

    pub(super) fn find_scroll_container_and_text_op(
        ir: &fission_ir::CoreIR,
        root: WidgetId,
    ) -> Option<(WidgetId, WidgetId, op::FlexDirection)> {
        crate::text_control::text_scroll_nodes(ir, root)
    }

    /// Extract rich text runs from the TextInput's DrawRichText child.
    pub(super) fn extract_rich_runs(
        ir: &fission_ir::CoreIR,
        semantics_id: WidgetId,
    ) -> Option<Vec<fission_ir::op::TextRun>> {
        fn walk(
            ir: &fission_ir::CoreIR,
            node_id: WidgetId,
            depth: usize,
        ) -> Option<Vec<fission_ir::op::TextRun>> {
            if depth > 20 {
                return None;
            }
            let node = ir.nodes.get(&node_id)?;
            match &node.op {
                Op::Paint(fission_ir::PaintOp::DrawRichText { runs, .. }) if !runs.is_empty() => {
                    Some(runs.clone())
                }
                _ => {
                    for child_id in &node.children {
                        if let Some(r) = walk(ir, *child_id, depth + 1) {
                            return Some(r);
                        }
                    }
                    None
                }
            }
        }
        walk(ir, semantics_id, 0)
    }

    /// Extract the font size from the TextInput's DrawRichText or DrawText child.
    pub(super) fn extract_font_size(
        ir: &fission_ir::CoreIR,
        semantics_id: WidgetId,
    ) -> Option<f32> {
        // Walk children of the semantics node to find a text paint op
        fn walk(ir: &fission_ir::CoreIR, node_id: WidgetId, depth: usize) -> Option<f32> {
            if depth > 10 {
                return None;
            }
            let node = ir.nodes.get(&node_id)?;
            match &node.op {
                Op::Paint(fission_ir::PaintOp::DrawText { size, .. }) => Some(*size),
                Op::Paint(fission_ir::PaintOp::DrawRichText { runs, .. }) => {
                    runs.first().map(|r| r.style.font_size)
                }
                _ => {
                    for child_id in &node.children {
                        if let Some(sz) = walk(ir, *child_id, depth + 1) {
                            return Some(sz);
                        }
                    }
                    None
                }
            }
        }
        walk(ir, semantics_id, 0)
    }

    /// Shared hit-test logic for both PointerDown and PointerMove.
    ///
    /// Uses the rich-text layout path when styled runs are available, passing the
    /// same `available_width` that the renderer will use so both sides build (or
    /// look up) the same Parley `Layout`.  This ensures the Y-to-line and X-to-
    /// glyph mapping in hit-testing exactly matches the rendered text.
    pub(super) fn hit_test_text(
        measurer: &std::sync::Arc<dyn fission_layout::TextMeasurer>,
        layout: &fission_layout::LayoutSnapshot,
        ir: &fission_ir::CoreIR,
        focused_id: WidgetId,
        text_op_node_id: WidgetId,
        prefer_plain_text: bool,
        text: &str,
        scroll_geom: &fission_layout::LayoutNodeGeometry,
        local_x: f32,
        local_y: f32,
    ) -> usize {
        let trace_hit_test = std::env::var_os("FISSION_LAYOUT_TRACE").is_some();
        if let Some(paragraph) = Self::resolved_paragraph_for_text(layout, text_op_node_id, text) {
            let caret = paragraph.hit_test(fission_layout::LayoutPoint::new(local_x, local_y));
            if trace_hit_test {
                eprintln!(
                    "[fission-layout] text_input_hit_test node={} text_op={} path=resolved point=({local_x:.1},{local_y:.1}) text_bytes={} caret={caret}",
                    focused_id.as_u128(),
                    text_op_node_id.as_u128(),
                    text.len(),
                );
            }
            return caret;
        }

        let viewport_width = if scroll_geom.rect.size.width > 0.0 {
            Some(scroll_geom.rect.size.width)
        } else {
            None
        };
        let render_width = viewport_width;
        let font_size = Self::extract_font_size(ir, focused_id).unwrap_or(13.0);
        let paragraph = Self::extract_paragraph_style(ir, focused_id).unwrap_or_default();

        if paragraph.text_align != TextAlign::Start {
            let line_metrics = measurer.get_line_metrics(text, font_size, render_width);
            if let (Some(width), Some(line)) = (
                viewport_width,
                Self::line_metric_for_local_y(&line_metrics, local_y),
            ) {
                let aligned_x =
                    local_x - Self::paragraph_line_x_offset(paragraph, width, line.width, false);
                return measurer.hit_test(text, font_size, render_width, aligned_x, local_y);
            }
        }

        if !prefer_plain_text {
            if let Some(runs) = Self::extract_rich_runs(ir, focused_id) {
                let caret = measurer.hit_test_rich(&runs, render_width, local_x, local_y);
                if trace_hit_test {
                    eprintln!(
                        "[fission-layout] text_input_hit_test node={} text_op={} path=rich_fallback point=({local_x:.1},{local_y:.1}) text_bytes={} caret={caret}",
                        focused_id.as_u128(),
                        text_op_node_id.as_u128(),
                        text.len(),
                    );
                }
                return caret;
            }
        }
        let caret = measurer.hit_test(text, font_size, render_width, local_x, local_y);
        if trace_hit_test {
            eprintln!(
                "[fission-layout] text_input_hit_test node={} text_op={} path=plain_fallback point=({local_x:.1},{local_y:.1}) text_bytes={} caret={caret}",
                focused_id.as_u128(),
                text_op_node_id.as_u128(),
                text.len(),
            );
        }
        caret
    }

    /// Returns a retained paragraph only when it describes the complete value
    /// currently being edited. A platform replacement can update the editing
    /// value before the next declarative layout pass; in that case the retained
    /// paragraph is stale and callers must measure the new value directly.
    pub(super) fn resolved_paragraph_for_text<'a>(
        layout: &'a fission_layout::LayoutSnapshot,
        text_op_node_id: WidgetId,
        metric_text: &str,
    ) -> Option<&'a fission_layout::ResolvedParagraphLayout> {
        let paragraph = layout.get_resolved_paragraph(text_op_node_id)?;
        let resolved_end = paragraph.caret_stops.iter().map(|stop| stop.index).max()?;
        (resolved_end == metric_text.len()).then_some(paragraph)
    }

    pub(super) fn caret_from_point_in_text_fallback(
        _value: &str,
        _font_size: f32,
        _viewport_x: f32,
        _viewport_w: f32,
        _content_w: f32,
        _scroll_offset: f32,
        _point_x: f32,
    ) -> usize {
        // Simplified fallback: always return 0 if no proper measurer is available.
        // In a real scenario, this would ideally not be hit in interactive UIs.
        0
    }

    pub(crate) fn ime_cursor_area(
        ctx: &mut ControllerContext,
        text_root: WidgetId,
    ) -> Option<fission_layout::LayoutRect> {
        let node = ctx.ir.nodes.get(&text_root)?;
        let semantics = match &node.op {
            Op::Semantics(semantics) => semantics,
            _ => return None,
        };

        let (scroll_id, text_op_node_id, scroll_direction) =
            Self::find_scroll_container_and_text_op(ctx.ir, text_root)?;
        let scroll_geom = ctx.layout.get_node_geometry(scroll_id)?;
        let viewport_size = scroll_geom.rect.size;
        let font_size = Self::extract_font_size(ctx.ir, text_root).unwrap_or(16.0);
        let display_value = Self::display_value_for_metrics(
            ctx,
            text_root,
            semantics.value.as_deref().unwrap_or(""),
        );
        let source_value = ctx
            .text_edit
            .get(text_root)
            .map(|state| state.committed_text())
            .unwrap_or_else(|| semantics.value.as_deref().unwrap_or("").to_owned());
        let metric_text = if semantics.masked {
            Self::mask_text_for_metrics(&display_value)
        } else {
            display_value.clone()
        };

        // An input event updates the retained editing buffer before the app
        // has rebuilt its semantics and layout. The old paragraph can have
        // the same byte length as the new value, so length-based paragraph
        // validation alone is not enough to make its caret geometry safe.
        // Skip the expensive fallback shaping until the rebuilt model is
        // available; the post-layout hook will publish the current caret area.
        let layout_is_stale_for_edit = ctx.text_edit.get(text_root).is_some_and(|state| {
            state.pending_model_sync
                && semantics.value.as_deref().unwrap_or("") == state.last_model_text
        });
        if layout_is_stale_for_edit {
            return None;
        }

        let caret_idx = ctx
            .text_edit
            .get(text_root)
            .map(|state| {
                state
                    .display_preedit_cursor_range()
                    .map(|(_, end)| end)
                    .unwrap_or(state.caret)
            })
            .unwrap_or(0);
        let display_caret_idx = if ctx
            .text_edit
            .get(text_root)
            .is_some_and(|state| state.preedit.is_some())
        {
            // Legacy preedit cursor indices are already relative to the
            // display string, which includes the temporary composition text.
            caret_idx
        } else {
            Self::source_offset_to_display(
                ctx,
                text_root,
                &source_value,
                caret_idx,
                crate::TextAffinity::Downstream,
            )
        };
        let metric_caret_idx = if semantics.masked {
            Self::masked_byte_offset_from_source(&display_value, &metric_text, display_caret_idx)
        } else {
            display_caret_idx
        };

        let paragraph = Self::extract_paragraph_style(ctx.ir, text_root).unwrap_or_default();
        let render_width = if scroll_direction == op::FlexDirection::Column {
            Some(viewport_size.width)
        } else {
            None
        };
        let (caret_x, caret_y, line_height, line_x) = if let Some(resolved) =
            Self::resolved_paragraph_for_text(ctx.layout, text_op_node_id, &metric_text)
        {
            let caret = resolved.caret(metric_caret_idx, false)?;
            (
                caret.position.x,
                caret.position.y,
                caret.height.max(1.0),
                0.0,
            )
        } else {
            let measurer = ctx.measurer?;
            let (caret_x, caret_y) = measurer.get_caret_position(
                &metric_text,
                font_size,
                render_width,
                metric_caret_idx,
            );
            let line_metrics = measurer.get_line_metrics(&metric_text, font_size, render_width);
            let line = Self::line_metric_for_index(&line_metrics, metric_caret_idx)
                .map(|(_, line)| line)
                .or_else(|| Self::line_metric_for_local_y(&line_metrics, caret_y));
            let line_width = line
                .map(|line| line.width)
                .unwrap_or_else(|| measurer.measure(&metric_text, font_size, render_width).0);
            let line_height = line
                .map(|line| line.height.max(1.0))
                .unwrap_or_else(|| measurer.measure("Tg", font_size, render_width).1.max(1.0));
            let is_last_line = line_metrics
                .last()
                .is_some_and(|last| last.end_index <= metric_caret_idx);
            let line_x = Self::paragraph_line_x_offset(
                paragraph,
                viewport_size.width,
                line_width,
                is_last_line,
            );
            (caret_x, caret_y, line_height, line_x)
        };

        let mut origin_x = scroll_geom.rect.origin.x;
        let mut origin_y = scroll_geom.rect.origin.y;
        let mut walk = ctx.ir.nodes.get(&scroll_id).and_then(|node| node.parent);
        while let Some(parent_id) = walk {
            let Some(parent) = ctx.ir.nodes.get(&parent_id) else {
                break;
            };
            if let Op::Layout(LayoutOp::Scroll { direction, .. }) = &parent.op {
                let offset = ctx.scroll.get_offset(parent_id);
                match direction {
                    FlexDirection::Row => origin_x -= offset,
                    FlexDirection::Column => origin_y -= offset,
                }
            }
            walk = parent.parent;
        }

        let own_offset = ctx.scroll.get_offset(scroll_id);
        let mut x = origin_x + line_x + caret_x;
        let mut y = origin_y + caret_y;
        match scroll_direction {
            op::FlexDirection::Row => x -= own_offset,
            op::FlexDirection::Column => y -= own_offset,
        }

        if !(x.is_finite() && y.is_finite() && line_height.is_finite()) {
            return None;
        }

        let right_limit = origin_x + viewport_size.width - 2.0;
        let bottom_limit = origin_y + viewport_size.height - line_height;
        if right_limit >= origin_x {
            x = x.clamp(origin_x, right_limit);
        }
        if bottom_limit >= origin_y {
            y = y.clamp(origin_y, bottom_limit);
        }

        Some(fission_layout::LayoutRect::new(x, y, 2.0, line_height))
    }

    pub(crate) fn auto_scroll_textinput(ctx: &mut ControllerContext, text_root: WidgetId) -> bool {
        Self::auto_scroll_textinput_with_layout(ctx, text_root, false)
    }

    /// Recomputes caret visibility after the shell has rebuilt and laid out the
    /// current text value. This avoids shaping the whole document from inside
    /// the input callback when the retained paragraph still represents the
    /// pre-edit value.
    pub(crate) fn auto_scroll_textinput_after_layout(
        ctx: &mut ControllerContext,
        text_root: WidgetId,
    ) -> bool {
        Self::auto_scroll_textinput_with_layout(ctx, text_root, true)
    }

    fn auto_scroll_textinput_with_layout(
        ctx: &mut ControllerContext,
        text_root: WidgetId,
        layout_is_current: bool,
    ) -> bool {
        if Self::runtime_config(ctx, text_root)
            .is_some_and(|config| config.scroll_policy == TextScrollPolicy::Never)
        {
            return false;
        }
        let mut changed = false;
        let font_size = Self::extract_font_size(ctx.ir, text_root).unwrap_or(16.0);
        if let Some(measurer) = ctx.measurer {
            if let Some((scroll_id, text_op_node_id, scroll_direction)) =
                Self::find_scroll_container_and_text_op(ctx.ir, text_root)
            {
                if let Some(scroll_geom) = ctx.layout.get_node_geometry(scroll_id) {
                    let viewport_size = scroll_geom.rect.size;
                    // A responsive branch may give the same semantic input a
                    // new WidgetId. The metric lookup below creates a fresh
                    // edit session, so remember whether its lowered selection
                    // must be copied into that session.
                    let had_editing_session = ctx.text_edit.get(text_root).is_some();

                    let (current_text_value, metric_text, masked, scroll_padding) =
                        if let Some(node) = ctx.ir.nodes.get(&text_root) {
                            if let Op::Semantics(sem) = &node.op {
                                let display_value = Self::display_value_for_metrics(
                                    ctx,
                                    text_root,
                                    sem.value.as_deref().unwrap_or(""),
                                );
                                let metric_text = if sem.masked {
                                    Self::mask_text_for_metrics(&display_value)
                                } else {
                                    display_value.clone()
                                };
                                (
                                    display_value,
                                    metric_text,
                                    sem.masked,
                                    sem.scroll_padding.unwrap_or([2.0, 3.0, 2.0, 3.0]),
                                )
                            } else {
                                (String::new(), String::new(), false, [2.0, 3.0, 2.0, 3.0])
                            }
                        } else {
                            (String::new(), String::new(), false, [2.0, 3.0, 2.0, 3.0])
                        };
                    let source_text_value = ctx
                        .text_edit
                        .get(text_root)
                        .map(|state| state.committed_text())
                        .unwrap_or_else(|| current_text_value.clone());
                    let has_local_preedit = ctx
                        .text_edit
                        .get(text_root)
                        .is_some_and(|state| state.preedit.is_some());

                    // Seed a fresh session from the lowered selection before
                    // measuring scroll. This keeps the runtime caret aligned
                    // with TextInput's rendered caret.
                    if !had_editing_session {
                        let selection = ctx.ir.nodes.get(&text_root).and_then(|node| {
                            if let Op::Semantics(semantics) = &node.op {
                                semantics.text_selection
                            } else {
                                None
                            }
                        });
                        if let Some((anchor, caret)) = selection {
                            if let Some(state) = ctx.text_edit.states.get_mut(&text_root) {
                                state.caret = caret.min(source_text_value.len());
                                state.anchor = anchor.min(source_text_value.len());
                            }
                        }
                    }

                    let current_caret_idx = ctx
                        .text_edit
                        .get(text_root)
                        .map(|st| {
                            st.display_preedit_cursor_range()
                                .map(|(_, end)| end)
                                .unwrap_or(st.caret)
                        })
                        .or_else(|| {
                            ctx.ir.nodes.get(&text_root).and_then(|node| {
                                if let Op::Semantics(semantics) = &node.op {
                                    semantics.text_selection.map(|(_, caret)| caret)
                                } else {
                                    None
                                }
                            })
                        })
                        .unwrap_or(source_text_value.len());
                    let metric_caret_idx = if masked {
                        Self::masked_byte_offset_from_source(
                            &current_text_value,
                            &metric_text,
                            current_caret_idx,
                        )
                    } else if has_local_preedit {
                        current_caret_idx
                    } else {
                        Self::source_offset_to_display(
                            ctx,
                            text_root,
                            &source_text_value,
                            current_caret_idx,
                            crate::TextAffinity::Downstream,
                        )
                    };
                    let paragraph =
                        Self::extract_paragraph_style(ctx.ir, text_root).unwrap_or_default();
                    let measurer_width = if scroll_direction == op::FlexDirection::Column {
                        Some(viewport_size.width)
                    } else {
                        None
                    };

                    // A platform replacement or LiveTest FillText can update the
                    // retained editing value before the declarative tree and layout
                    // have been rebuilt. Do not use caret geometry or text width
                    // resolved for the previous value during that interval.
                    let layout_has_current_text = layout_is_current
                        || !ctx
                            .text_edit
                            .get(text_root)
                            .is_some_and(|state| state.pending_model_sync);
                    if !layout_has_current_text {
                        return false;
                    }
                    let resolved = Self::resolved_paragraph_for_text(
                        ctx.layout,
                        text_op_node_id,
                        &metric_text,
                    );
                    let resolved_caret =
                        resolved.and_then(|paragraph| paragraph.caret(metric_caret_idx, false));
                    let (caret_x, caret_y) = resolved_caret
                        .map(|caret| (caret.position.x, caret.position.y))
                        .unwrap_or_else(|| {
                            measurer.get_caret_position(
                                &metric_text,
                                font_size,
                                measurer_width,
                                metric_caret_idx,
                            )
                        });

                    let mut offset = ctx.scroll.get_offset(scroll_id);
                    let previous_offset = offset;

                    if scroll_direction == op::FlexDirection::Row {
                        // Handle horizontal scrolling for single-line text
                        let line_width = resolved
                            .map(|paragraph| {
                                paragraph
                                    .lines
                                    .iter()
                                    .map(|line| line.width)
                                    .fold(0.0f32, f32::max)
                            })
                            .or_else(|| {
                                let lines =
                                    measurer.get_line_metrics(&metric_text, font_size, None);
                                (!lines.is_empty()).then(|| {
                                    lines.iter().map(|line| line.width).fold(0.0f32, f32::max)
                                })
                            })
                            .unwrap_or_else(|| measurer.measure(&metric_text, font_size, None).0);
                        let caret_left = caret_x
                            + if resolved.is_some() {
                                0.0
                            } else {
                                Self::paragraph_line_x_offset(
                                    paragraph,
                                    viewport_size.width,
                                    line_width,
                                    false,
                                )
                            };
                        let caret_width = 2.0f32;
                        let caret_right = caret_left + caret_width;

                        let margin_left = scroll_padding[0].max(0.0);
                        let margin_right = scroll_padding[1].max(0.0);

                        let visible_left = caret_left - offset;
                        let visible_right = caret_right - offset;

                        if visible_right > (viewport_size.width - margin_right) {
                            offset =
                                (caret_right - (viewport_size.width - margin_right)).max(0.0f32);
                        } else if visible_left < margin_left {
                            offset = (caret_left - margin_left).max(0.0f32);
                        }
                        // The snapshot's content width can still describe the old,
                        // short value. Include the current measured line and caret
                        // padding so a replacement at the end can scroll immediately.
                        let measured_content_width = line_width + caret_width + margin_right;
                        let content_w = scroll_geom
                            .content_size
                            .width
                            .max(measured_content_width)
                            .max(viewport_size.width);
                        let max_offset = (content_w - viewport_size.width).max(0.0f32);
                        offset = offset.clamp(0.0f32, max_offset);
                        ctx.scroll.set_offset(scroll_id, offset);
                    } else {
                        // op::FlexDirection::Column
                        // Handle vertical scrolling for multi-line text
                        let caret_top = caret_y;
                        let caret_height = resolved_caret
                            .map(|caret| caret.height.max(1.0))
                            .unwrap_or_else(|| {
                                measurer
                                    .measure("Tg", font_size, Some(viewport_size.width))
                                    .1
                            });
                        let caret_bottom = caret_top + caret_height;

                        let margin_top = scroll_padding[2].max(0.0);
                        let margin_bottom = scroll_padding[3].max(0.0);

                        let visible_top = caret_top - offset;
                        let visible_bottom = caret_bottom - offset;

                        if visible_bottom > (viewport_size.height - margin_bottom) {
                            offset =
                                (caret_bottom - (viewport_size.height - margin_bottom)).max(0.0f32);
                        } else if visible_top < margin_top {
                            offset = (caret_top - margin_top).max(0.0f32);
                        }
                        // A complete platform replacement can arrive before the
                        // declarative rebuild has enlarged layout's content size.
                        // Measure the authoritative value now so caret visibility
                        // does not depend on waiting for a second input event.
                        let measured_content_h = resolved
                            .map(|paragraph| paragraph.size.height)
                            .unwrap_or_else(|| {
                                measurer
                                    .measure(&metric_text, font_size, Some(viewport_size.width))
                                    .1
                            });
                        let content_h = scroll_geom
                            .content_size
                            .height
                            .max(measured_content_h)
                            .max(viewport_size.height);
                        let max_offset = (content_h - viewport_size.height).max(0.0f32);
                        offset = offset.clamp(0.0f32, max_offset);
                        ctx.scroll.set_offset(scroll_id, offset);
                    }
                    changed |= (offset - previous_offset).abs() > 0.001;

                    if scroll_direction == op::FlexDirection::Row {
                        if let Some(ancestor_id) = crate::text_control::scroll_ancestors(
                            ctx.ir,
                            text_root,
                            op::FlexDirection::Column,
                        )
                        .next()
                        {
                            let caret_height = resolved_caret
                                .map(|caret| caret.height.max(1.0))
                                .unwrap_or_else(|| {
                                    let width = ctx
                                        .layout
                                        .get_node_geometry(ancestor_id)
                                        .map(|geometry| geometry.rect.width());
                                    measurer.measure("Tg", font_size, width).1
                                });
                            changed |=
                                crate::text_control::reveal_caret_in_vertical_scroll_ancestors(
                                    ctx.ir,
                                    ctx.layout,
                                    ctx.scroll,
                                    text_op_node_id,
                                    caret_y..caret_y + caret_height,
                                    [scroll_padding[2], scroll_padding[3]],
                                );
                        }
                    }
                }
            }
        }
        changed
    }

    /// Computes a vertical caret target in the visible text projection and
    /// maps it back to the authoritative source offset when folds are active.
    pub(super) fn vertical_navigation_target(
        ctx: &ControllerContext,
        focused_id: WidgetId,
        value: &str,
        caret: usize,
        is_up: bool,
        by_page: bool,
    ) -> Option<usize> {
        let measurer = ctx.measurer?;
        let (text_node_id, viewport) = Self::find_scroll_container_and_text_op(ctx.ir, focused_id)
            .and_then(|(scroll_id, text_node_id, _)| {
                ctx.layout
                    .get_node_geometry(scroll_id)
                    .map(|geometry| (text_node_id, geometry.rect.size))
            })
            .unwrap_or((focused_id, ctx.layout.viewport_size));
        let viewport_width = viewport.width;
        let projection = Self::editor_fold_projection(ctx, focused_id, value);
        let display_value = projection
            .as_ref()
            .map(crate::TextFoldProjection::display_text)
            .unwrap_or(value);
        let display_caret = projection
            .as_ref()
            .and_then(|projection| {
                projection
                    .source_to_display(value, caret, crate::TextAffinity::Downstream)
                    .ok()
            })
            .map(|position| match position {
                crate::TextFoldDisplayOffset::Display(position)
                | crate::TextFoldDisplayOffset::Source(position) => position.utf8_offset(),
                crate::TextFoldDisplayOffset::Placeholder {
                    source_position, ..
                } => source_position.utf8_offset(),
            })
            .unwrap_or(caret.min(display_value.len()));
        let font_size = Self::extract_font_size(ctx.ir, focused_id).unwrap_or(16.0);
        let resolved = Self::resolved_paragraph_for_text(ctx.layout, text_node_id, display_value);
        let current_caret_x = resolved
            .and_then(|paragraph| paragraph.caret(display_caret, false))
            .map(|caret| caret.position.x)
            .unwrap_or_else(|| {
                measurer
                    .get_caret_position(
                        display_value,
                        font_size,
                        Some(viewport_width),
                        display_caret,
                    )
                    .0
            });
        let fallback_lines;
        let line_metrics = if let Some(paragraph) = resolved {
            paragraph.lines.as_slice()
        } else {
            fallback_lines =
                measurer.get_line_metrics(display_value, font_size, Some(viewport_width));
            fallback_lines.as_slice()
        };
        if line_metrics.is_empty() {
            return None;
        }

        let mut current_line_index = 0;
        for (index, line) in line_metrics.iter().enumerate() {
            if display_caret >= line.start_index && display_caret <= line.end_index {
                current_line_index = index;
            }
        }
        let distance = if by_page {
            let line_height = line_metrics[current_line_index].height.max(1.0);
            (viewport.height / line_height).floor().max(1.0) as usize
        } else {
            1
        };
        let target_line_index = if is_up {
            current_line_index.saturating_sub(distance)
        } else {
            current_line_index
                .saturating_add(distance)
                .min(line_metrics.len() - 1)
        };
        let target_line = line_metrics.get(target_line_index)?;
        let target_y = target_line.baseline;
        let mut display_target = resolved
            .map(|paragraph| {
                paragraph.hit_test(fission_layout::LayoutPoint::new(current_caret_x, target_y))
            })
            .unwrap_or_else(|| {
                measurer.hit_test(
                    display_value,
                    font_size,
                    Some(viewport_width),
                    current_caret_x,
                    target_y,
                )
            });
        let target_end = Self::trim_line_end(display_value, target_line.end_index);
        display_target = display_target.clamp(
            target_line.start_index,
            target_end.max(target_line.start_index),
        );

        Some(if projection.is_some() {
            Self::display_offset_to_source(
                ctx,
                focused_id,
                value,
                display_target,
                crate::TextAffinity::Downstream,
            )
        } else {
            display_target
        })
    }

    pub(super) fn handle_vertical_navigation(
        &mut self,
        ctx: &mut ControllerContext,
        focused_id: WidgetId,
        semantics: &Semantics,
        value: &str,
        caret: usize,
        modifiers: u8,
        is_up: bool,
    ) {
        if let Some(measurer) = ctx.measurer {
            let (text_op_node_id, viewport_w) =
                Self::find_scroll_container_and_text_op(ctx.ir, focused_id)
                    .and_then(|(scroll_id, text_op_node_id, _)| {
                        ctx.layout
                            .get_node_geometry(scroll_id)
                            .map(|geometry| (text_op_node_id, geometry.rect.size.width))
                    })
                    .unwrap_or((focused_id, ctx.layout.viewport_size.width));
            let font_size = Self::extract_font_size(ctx.ir, focused_id).unwrap_or(16.0);

            let resolved = Self::resolved_paragraph_for_text(ctx.layout, text_op_node_id, value);
            let current_caret_x = resolved
                .and_then(|paragraph| paragraph.caret(caret, false))
                .map(|caret| caret.position.x)
                .unwrap_or_else(|| {
                    measurer
                        .get_caret_position(value, font_size, Some(viewport_w), caret)
                        .0
                });

            let fallback_lines;
            let line_metrics = if let Some(paragraph) = resolved {
                paragraph.lines.as_slice()
            } else {
                fallback_lines = measurer.get_line_metrics(value, font_size, Some(viewport_w));
                fallback_lines.as_slice()
            };

            let mut current_line_idx = 0;
            for (idx, line) in line_metrics.iter().enumerate() {
                if caret >= line.start_index && caret <= line.end_index {
                    current_line_idx = idx;
                    // Don't break: if the caret sits at the boundary
                    // between two lines (end of line N == start of
                    // line N+1), prefer the later line so empty lines
                    // are reachable.
                }
            }

            let target_line_idx = if is_up {
                current_line_idx.saturating_sub(1)
            } else {
                (current_line_idx + 1).min(line_metrics.len().saturating_sub(1))
            };

            if let Some(target_line) = line_metrics.get(target_line_idx) {
                let target_y = target_line.baseline;

                let mut new_caret_pos = resolved
                    .map(|paragraph| {
                        paragraph
                            .hit_test(fission_layout::LayoutPoint::new(current_caret_x, target_y))
                    })
                    .unwrap_or_else(|| {
                        measurer.hit_test(
                            value,
                            font_size,
                            Some(viewport_w),
                            current_caret_x,
                            target_y,
                        )
                    });

                // Ensure we stay within the target line's bounds.
                // For empty lines (start_index == end_index), this
                // correctly places the cursor at start_index.
                new_caret_pos = new_caret_pos.clamp(
                    target_line.start_index,
                    target_line.end_index.max(target_line.start_index),
                );

                let st = ctx.text_edit.get_mut_or_default(focused_id);
                st.caret = new_caret_pos;
                if !Self::has_shift(modifiers) {
                    st.anchor = new_caret_pos;
                } // If no shift, collapse selection
                let final_anchor = st.anchor;
                Self::auto_scroll_textinput(ctx, focused_id);
                Self::dispatch_cursor_change(
                    ctx,
                    semantics,
                    focused_id,
                    new_caret_pos,
                    final_anchor,
                );
            }
        }
    }

    pub(super) fn handle_page_navigation(
        &mut self,
        ctx: &mut ControllerContext,
        focused_id: WidgetId,
        semantics: &Semantics,
        value: &str,
        caret: usize,
        modifiers: u8,
        is_page_up: bool,
    ) {
        if let Some(measurer) = ctx.measurer {
            if let Some((scroll_id, text_op_node_id, _scroll_direction)) =
                Self::find_scroll_container_and_text_op(ctx.ir, focused_id)
            {
                if let Some(scroll_geom) = ctx.layout.get_node_geometry(scroll_id) {
                    let viewport_w = scroll_geom.rect.size.width;
                    let viewport_h = scroll_geom.rect.size.height.max(1.0);
                    let font_size = Self::extract_font_size(ctx.ir, focused_id).unwrap_or(16.0);
                    let resolved =
                        Self::resolved_paragraph_for_text(ctx.layout, text_op_node_id, value);
                    let current_caret_x = resolved
                        .and_then(|paragraph| paragraph.caret(caret, false))
                        .map(|caret| caret.position.x)
                        .unwrap_or_else(|| {
                            measurer
                                .get_caret_position(value, font_size, Some(viewport_w), caret)
                                .0
                        });
                    let fallback_lines;
                    let line_metrics = if let Some(paragraph) = resolved {
                        paragraph.lines.as_slice()
                    } else {
                        fallback_lines =
                            measurer.get_line_metrics(value, font_size, Some(viewport_w));
                        fallback_lines.as_slice()
                    };

                    if line_metrics.is_empty() {
                        return;
                    }

                    let mut current_line_idx = 0usize;
                    for (idx, line) in line_metrics.iter().enumerate() {
                        if caret >= line.start_index && caret <= line.end_index {
                            current_line_idx = idx;
                        }
                    }

                    let line_height = line_metrics
                        .get(current_line_idx)
                        .map(|line| line.height.max(1.0))
                        .unwrap_or(20.0);
                    let lines_per_page = (viewport_h / line_height).floor().max(1.0) as isize;
                    let delta = if is_page_up {
                        -lines_per_page
                    } else {
                        lines_per_page
                    };
                    let target_line_idx = current_line_idx
                        .saturating_add_signed(delta)
                        .min(line_metrics.len().saturating_sub(1));

                    if let Some(target_line) = line_metrics.get(target_line_idx) {
                        let target_y = target_line.baseline;
                        let mut new_caret_pos = resolved
                            .map(|paragraph| {
                                paragraph.hit_test(fission_layout::LayoutPoint::new(
                                    current_caret_x,
                                    target_y,
                                ))
                            })
                            .unwrap_or_else(|| {
                                measurer.hit_test(
                                    value,
                                    font_size,
                                    Some(viewport_w),
                                    current_caret_x,
                                    target_y,
                                )
                            });
                        let target_end = Self::trim_line_end(
                            value,
                            target_line.end_index.max(target_line.start_index),
                        );
                        new_caret_pos = new_caret_pos.clamp(
                            target_line.start_index,
                            target_end.max(target_line.start_index),
                        );

                        let st = ctx.text_edit.get_mut_or_default(focused_id);
                        st.caret = new_caret_pos;
                        if !Self::has_shift(modifiers) {
                            st.anchor = new_caret_pos;
                        }
                        let final_anchor = st.anchor;
                        Self::auto_scroll_textinput(ctx, focused_id);
                        Self::dispatch_cursor_change(
                            ctx,
                            semantics,
                            focused_id,
                            new_caret_pos,
                            final_anchor,
                        );
                    }
                }
            }
        }
    }

    pub(super) fn extract_paragraph_style(
        ir: &fission_ir::CoreIR,
        semantics_id: WidgetId,
    ) -> Option<TextParagraphStyle> {
        fn walk(
            ir: &fission_ir::CoreIR,
            node_id: WidgetId,
            depth: usize,
        ) -> Option<TextParagraphStyle> {
            if depth > 10 {
                return None;
            }
            let node = ir.nodes.get(&node_id)?;
            match &node.op {
                Op::Paint(fission_ir::PaintOp::DrawText {
                    paragraph_style,
                    caret_width,
                    ..
                }) => paragraph_style.or_else(|| decode_text_paragraph_style(*caret_width)),
                Op::Paint(fission_ir::PaintOp::DrawRichText {
                    paragraph_style,
                    caret_width,
                    ..
                }) => paragraph_style.or_else(|| decode_text_paragraph_style(*caret_width)),
                _ => {
                    for child_id in &node.children {
                        if let Some(style) = walk(ir, *child_id, depth + 1) {
                            return Some(style);
                        }
                    }
                    None
                }
            }
        }
        walk(ir, semantics_id, 0)
    }

    pub(super) fn line_metric_for_local_y<'a>(
        line_metrics: &'a [fission_layout::LineMetric],
        local_y: f32,
    ) -> Option<&'a fission_layout::LineMetric> {
        if line_metrics.is_empty() {
            return None;
        }
        let mut line_top = 0.0f32;
        for (index, line) in line_metrics.iter().enumerate() {
            let line_height = line.height.max(1.0);
            let line_bottom = line_top + line_height;
            if local_y < line_bottom || index + 1 == line_metrics.len() {
                return Some(line);
            }
            line_top = line_bottom;
        }
        line_metrics.last()
    }

    pub(super) fn paragraph_line_x_offset(
        paragraph: TextParagraphStyle,
        bounds_width: f32,
        line_width: f32,
        is_last_line: bool,
    ) -> f32 {
        if bounds_width <= 0.0 {
            return 0.0;
        }

        match paragraph.text_align {
            TextAlign::Start | TextAlign::Left => 0.0,
            TextAlign::Center => (bounds_width - line_width) * 0.5,
            TextAlign::End | TextAlign::Right => bounds_width - line_width,
            TextAlign::Justify if is_last_line => 0.0,
            TextAlign::Justify => 0.0,
        }
    }
}

// This pub fn is no longer needed since Controller uses measurer directly in handle_event
// But other parts of code might still call it, so keep it.
pub fn caret_from_point_in_text(
    measurer: Option<&std::sync::Arc<dyn fission_layout::TextMeasurer>>,
    value: &str,
    font_size: f32,
    viewport_x: f32,
    viewport_w: f32,
    content_w: f32,
    scroll_offset: f32,
    point_x: f32,
) -> usize {
    let local_x = (point_x - viewport_x) + scroll_offset;
    if local_x <= 0.0 {
        return 0;
    }
    let max_x = content_w.max(viewport_w);
    if local_x >= max_x {
        return value.len();
    }

    if let Some(measurer) = measurer {
        // This function is for single line mostly. measurer.hit_test is better.
        // Single-line hit-testing should not wrap text to the viewport width.
        measurer.hit_test(value, font_size, None, local_x, 0.0)
    } else {
        TextInputController::caret_from_point_in_text_fallback(
            value,
            font_size,
            viewport_x,
            viewport_w,
            content_w,
            scroll_offset,
            point_x,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_hit_test_finds_text_scroll_after_empty_scroll_with_another_axis() {
        use fission_ir::op::Color;
        use fission_ir::{CoreIR, Op, PaintOp, Semantics, WidgetId};

        let text_input = WidgetId::explicit("test.text-input");
        let text_scroll = WidgetId::explicit("test.text-scroll");
        let text_node = WidgetId::explicit("test.text-node");
        let empty_scroll = WidgetId::explicit("test.empty-scroll");

        let mut ir = CoreIR::default();
        ir.add_node(
            text_node,
            Op::Paint(PaintOp::DrawText {
                text: "editable text".into(),
                size: 16.0,
                color: Color::BLACK,
                underline: false,
                locale: None,
                wrap: false,
                caret_index: None,
                caret_color: None,
                caret_width: None,
                caret_height: None,
                caret_radius: None,
                paragraph_style: None,
            }),
            Vec::new(),
        );
        ir.add_node(
            text_scroll,
            Op::Layout(LayoutOp::Scroll {
                direction: FlexDirection::Row,
                show_scrollbar: false,
                width: None,
                height: None,
                min_width: None,
                max_width: None,
                min_height: None,
                max_height: None,
                padding: [0.0; 4],
                flex_grow: 0.0,
                flex_shrink: 0.0,
            }),
            vec![text_node],
        );
        ir.add_node(
            empty_scroll,
            Op::Layout(LayoutOp::Scroll {
                direction: FlexDirection::Column,
                show_scrollbar: false,
                width: None,
                height: None,
                min_width: None,
                max_width: None,
                min_height: None,
                max_height: None,
                padding: [0.0; 4],
                flex_grow: 0.0,
                flex_shrink: 0.0,
            }),
            Vec::new(),
        );
        // Children are pushed onto a stack, so the final child is visited
        // first. The empty vertical scroll is visited before the real
        // horizontal text viewport, as happens for a multiline no-wrap input.
        ir.add_node(
            text_input,
            Op::Semantics(Semantics::default()),
            vec![text_scroll, empty_scroll],
        );

        assert_eq!(
            TextInputController::find_scroll_container_and_text_op(&ir, text_input),
            Some((text_scroll, text_node, FlexDirection::Row)),
        );
    }
}
