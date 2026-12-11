use super::*;

pub(super) struct CustomTextProjection {
    /// Ordered by scalar offset, always pointing to AccessKit TextRun nodes.
    pub(super) runs: Vec<NodeId>,
    /// These children can group runs in semantic nodes. They are never used
    /// for selection offsets.
    semantic_children: Option<Vec<NodeId>>,
}

impl CustomTextProjection {
    pub(super) fn children(&self) -> &[NodeId] {
        self.semantic_children.as_deref().unwrap_or(&self.runs)
    }
}

impl TreeUpdateBuilder<'_> {
    pub(super) fn project_custom_text_geometry(
        &mut self,
        node_id: WidgetId,
        semantics: &Semantics,
    ) -> Option<CustomTextProjection> {
        if !semantics.supports_text_editing() || semantics.masked {
            return None;
        }
        let text = semantic_value(self.runtime, node_id, semantics)?;
        let mut current = Some(node_id);
        let (render_owner, render_object) = loop {
            let id = current?;
            if let Some(render_object) = self
                .ir
                .custom_render_objects
                .get(&id)
                .and_then(fission_core::internal::downcast_render_object)
                .cloned()
            {
                break (id, render_object);
            }
            current = self.ir.nodes.get(&id).and_then(|node| node.parent);
        };
        let geometry_owner = if self.layout.get_node_rect(render_owner).is_some() {
            render_owner
        } else {
            crate::semantic_records::layout_target_for_semantic(self.ir, self.layout, node_id)?
        };
        let node_rect = self.layout.get_node_rect(geometry_owner)?;
        let geometry = render_object.accessibility_text_geometry(&text, node_rect)?;
        let semantic_spans = render_object
            .accessibility_text_semantic_spans(&text)
            .filter(|spans| fission_core::public::validate_custom_text_semantic_spans(&text, spans))
            .unwrap_or_default();
        let characters = text.chars().collect::<Vec<_>>();
        if geometry.len() != characters.len()
            || geometry.iter().any(|character| {
                let bounds = character.bounds;
                !bounds.x().is_finite()
                    || !bounds.y().is_finite()
                    || !bounds.width().is_finite()
                    || !bounds.height().is_finite()
                    || bounds.width() < 0.0
                    || bounds.height() < 0.0
            })
            || characters.len() > u32::MAX as usize
        {
            return None;
        }

        if characters.is_empty() {
            let run_widget = WidgetId::derived(node_id.as_u128(), &[0x4354_4745, u32::MAX]);
            let run_id = self.node_id_for(run_widget);
            self.text_run_positions.insert(
                run_id,
                CustomTextRunPosition {
                    owner: node_id,
                    scalar_index: 0,
                },
            );
            let mut run = Node::new(AccessRole::TextRun);
            run.set_value("");
            run.set_character_lengths(Vec::<u8>::new());
            run.set_character_positions(Vec::<f32>::new());
            run.set_character_widths(Vec::<f32>::new());
            run.set_text_direction(AccessTextDirection::LeftToRight);
            let visual_rect = self.visual_rect(geometry_owner)?;
            run.set_bounds(accesskit_rect(visual_rect, self.scale_factor));
            self.nodes.push((run_id, run));
            return Some(CustomTextProjection {
                runs: vec![run_id],
                semantic_children: None,
            });
        }

        let scalar_count = characters.len();
        let mapped_geometry = geometry
            .iter()
            .map(|character| {
                self.runtime.map_custom_render_local_rect(
                    self.ir,
                    self.layout,
                    geometry_owner,
                    character.bounds,
                )
            })
            .collect::<Option<Vec<_>>>()?;
        let visible_geometry = mapped_geometry
            .iter()
            .map(|bounds| {
                self.runtime
                    .clip_custom_render_geometry_rect_or_caret(
                        self.ir,
                        self.layout,
                        geometry_owner,
                        *bounds,
                    )
                    .unwrap_or(*bounds)
            })
            .collect::<Vec<_>>();
        let mapped_custom_geometry = geometry
            .iter()
            .enumerate()
            .map(
                |(index, character)| fission_core::public::CustomTextCharacterGeometry {
                    bounds: visible_geometry[index],
                    direction: character.direction,
                },
            )
            .collect::<Vec<_>>();
        let mut run_ids = Vec::with_capacity(characters.len());
        let mut run_nodes: Vec<(NodeId, Node)> = Vec::with_capacity(characters.len());
        let mut previous_geometry = None;
        for (index, (character, character_geometry)) in characters
            .iter()
            .copied()
            .zip(geometry.iter().copied())
            .enumerate()
        {
            let run_widget = WidgetId::derived(node_id.as_u128(), &[0x4354_4745, index as u32]);
            let run_id = self.node_id_for(run_widget);
            self.text_run_positions.insert(
                run_id,
                CustomTextRunPosition {
                    owner: node_id,
                    scalar_index: index,
                },
            );
            let (direction, advance) = match character_geometry.direction {
                fission_core::public::CustomTextDirection::LeftToRight => (
                    AccessTextDirection::LeftToRight,
                    mapped_geometry[index].width(),
                ),
                fission_core::public::CustomTextDirection::RightToLeft => (
                    AccessTextDirection::RightToLeft,
                    mapped_geometry[index].width(),
                ),
                fission_core::public::CustomTextDirection::TopToBottom => (
                    AccessTextDirection::TopToBottom,
                    mapped_geometry[index].height(),
                ),
                fission_core::public::CustomTextDirection::BottomToTop => (
                    AccessTextDirection::BottomToTop,
                    mapped_geometry[index].height(),
                ),
            };
            let character_geometry = fission_core::public::CustomTextCharacterGeometry {
                bounds: visible_geometry[index],
                direction: character_geometry.direction,
            };
            let mut run = Node::new(AccessRole::TextRun);
            run.set_value(character.to_string());
            run.set_character_lengths([character.len_utf8() as u8]);
            run.set_character_positions([0.0]);
            run.set_character_widths([advance * self.scale_factor as f32]);
            run.set_text_direction(direction);
            run.set_bounds(accesskit_rect(character_geometry.bounds, self.scale_factor));
            if previous_geometry.is_some_and(|previous| {
                custom_text_characters_share_line(previous, character_geometry)
            }) {
                run.set_previous_on_line(run_ids[index - 1]);
                if let Some((_, previous_run)) = run_nodes.last_mut() {
                    previous_run.set_next_on_line(run_id);
                }
            }
            previous_geometry = Some(character_geometry);
            run_nodes.push((run_id, run));
            run_ids.push(run_id);
        }
        self.nodes.extend(run_nodes);
        let semantic_children = (!semantic_spans.is_empty()).then(|| {
            self.custom_text_semantic_children(
                node_id,
                &text,
                scalar_count,
                &mapped_custom_geometry,
                &run_ids,
                &semantic_spans,
            )
        });
        Some(CustomTextProjection {
            runs: run_ids,
            semantic_children,
        })
    }

    fn custom_text_semantic_children(
        &mut self,
        owner: WidgetId,
        text: &str,
        scalar_count: usize,
        geometry: &[fission_core::public::CustomTextCharacterGeometry],
        run_ids: &[NodeId],
        spans: &[fission_core::public::CustomTextSemanticSpan],
    ) -> Vec<NodeId> {
        let mut ids = HashMap::with_capacity(spans.len());
        let mut children: HashMap<Option<WidgetId>, Vec<usize>> = HashMap::new();
        for (index, span) in spans.iter().enumerate() {
            let raw = span.id.as_u128();
            let span_widget = WidgetId::derived(
                owner.as_u128(),
                &[
                    0x4354_5350,
                    raw as u32,
                    (raw >> 32) as u32,
                    (raw >> 64) as u32,
                    (raw >> 96) as u32,
                ],
            );
            ids.insert(span.id, self.node_id_for(span_widget));
            children.entry(span.parent).or_default().push(index);
        }
        for child_indices in children.values_mut() {
            child_indices.sort_by_key(|index| (spans[*index].range.start, spans[*index].range.end));
        }
        let scalar_indices = custom_text_scalar_offsets(text, spans);

        let mut roots = Vec::new();
        append_custom_text_semantic_children(
            self,
            geometry,
            run_ids,
            spans,
            &ids,
            &children,
            &scalar_indices,
            None,
            0,
            scalar_count,
            &mut roots,
        );
        roots
    }

    fn add_custom_text_semantic_node(
        &mut self,
        access_id: NodeId,
        span: &fission_core::public::CustomTextSemanticSpan,
        bounds: LayoutRect,
        children: Vec<NodeId>,
    ) {
        use fission_core::public::CustomTextSemanticRole;

        let role = match span.role {
            CustomTextSemanticRole::Paragraph => AccessRole::Paragraph,
            CustomTextSemanticRole::Heading { .. } => AccessRole::Heading,
            CustomTextSemanticRole::List => AccessRole::List,
            CustomTextSemanticRole::ListItem => AccessRole::ListItem,
            CustomTextSemanticRole::Link => AccessRole::Link,
            CustomTextSemanticRole::Math => AccessRole::Math,
        };
        let mut node = Node::new(role);
        if let Some(identifier) = span.identifier.as_deref() {
            node.set_author_id(identifier);
        }
        if let Some(name) = span.accessible_name.as_deref() {
            node.set_label(name);
        }
        if let CustomTextSemanticRole::Heading { level } = span.role {
            node.set_level(usize::from(level));
        }
        if let Some(hyperlink) = &span.hyperlink {
            node.set_url(hyperlink.href.as_str());
        }
        node.set_bounds(accesskit_rect(bounds, self.scale_factor));
        node.set_children(children);
        self.nodes.push((access_id, node));
    }
}

fn append_custom_text_semantic_children(
    builder: &mut TreeUpdateBuilder<'_>,
    geometry: &[fission_core::public::CustomTextCharacterGeometry],
    run_ids: &[NodeId],
    spans: &[fission_core::public::CustomTextSemanticSpan],
    ids: &HashMap<WidgetId, NodeId>,
    children: &HashMap<Option<WidgetId>, Vec<usize>>,
    scalar_indices: &HashMap<usize, usize>,
    parent: Option<WidgetId>,
    scalar_start: usize,
    scalar_end: usize,
    output: &mut Vec<NodeId>,
) {
    let mut cursor = scalar_start;
    if let Some(child_indices) = children.get(&parent) {
        for index in child_indices {
            let span = &spans[*index];
            let Some(start) = scalar_indices.get(&span.range.start).copied() else {
                continue;
            };
            let Some(end) = scalar_indices.get(&span.range.end).copied() else {
                continue;
            };
            if start < cursor || end <= start || end > scalar_end {
                continue;
            }
            if cursor < start {
                output.extend(run_ids[cursor..start].iter().copied());
            }
            let Some(bounds) = union_layout_rects(
                &geometry[start..end]
                    .iter()
                    .map(|character| character.bounds)
                    .collect::<Vec<_>>(),
            ) else {
                output.extend(run_ids[start..end].iter().copied());
                cursor = end;
                continue;
            };
            let access_id = ids[&span.id];
            let mut span_children = Vec::new();
            append_custom_text_semantic_children(
                builder,
                geometry,
                run_ids,
                spans,
                ids,
                children,
                scalar_indices,
                Some(span.id),
                start,
                end,
                &mut span_children,
            );
            builder.add_custom_text_semantic_node(access_id, span, bounds, span_children);
            output.push(access_id);
            cursor = end;
        }
    }
    if cursor < scalar_end {
        output.extend(run_ids[cursor..scalar_end].iter().copied());
    }
}

fn custom_text_scalar_offsets(
    text: &str,
    spans: &[fission_core::public::CustomTextSemanticSpan],
) -> HashMap<usize, usize> {
    let mut byte_offsets = spans
        .iter()
        .flat_map(|span| [span.range.start, span.range.end])
        .collect::<Vec<_>>();
    byte_offsets.sort_unstable();
    byte_offsets.dedup();

    let mut scalar_offsets = HashMap::with_capacity(byte_offsets.len());
    let mut next_offset = 0;
    let mut scalar_index = 0;
    for (byte_offset, _) in text.char_indices() {
        while byte_offsets.get(next_offset) == Some(&byte_offset) {
            scalar_offsets.insert(byte_offset, scalar_index);
            next_offset += 1;
        }
        scalar_index += 1;
    }
    while byte_offsets.get(next_offset) == Some(&text.len()) {
        scalar_offsets.insert(text.len(), scalar_index);
        next_offset += 1;
    }
    scalar_offsets
}

fn custom_text_characters_share_line(
    left: fission_core::public::CustomTextCharacterGeometry,
    right: fission_core::public::CustomTextCharacterGeometry,
) -> bool {
    use fission_core::public::CustomTextDirection;

    match (left.direction, right.direction) {
        (
            CustomTextDirection::LeftToRight | CustomTextDirection::RightToLeft,
            CustomTextDirection::LeftToRight | CustomTextDirection::RightToLeft,
        ) => {
            left.bounds.y().max(right.bounds.y()) < left.bounds.bottom().min(right.bounds.bottom())
        }
        (
            CustomTextDirection::TopToBottom | CustomTextDirection::BottomToTop,
            CustomTextDirection::TopToBottom | CustomTextDirection::BottomToTop,
        ) => left.bounds.x().max(right.bounds.x()) < left.bounds.right().min(right.bounds.right()),
        _ => false,
    }
}
