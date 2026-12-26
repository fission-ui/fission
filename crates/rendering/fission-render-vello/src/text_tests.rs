use super::*;
use fission_ir::op::{encode_inline_widget_marker, Color, FontStyle, TextStyle};
use fission_layout::TextMeasurer;
use parley::layout::Cursor;

fn measurer() -> VelloTextMeasurer {
    VelloTextMeasurer::new(Arc::new(Mutex::new(FontContext::new())))
}

#[test]
fn styled_links_hit_their_own_painted_clusters() {
    let measurer = measurer();
    let mut runs =
        ["See ", "struct Widget", " or ", "View", "."].map(|part| text_run(part, 14.0, 20.0));
    runs[1].style.color = Color::RED;
    runs[3].style.color = Color::RED;
    let annotations = [4..17, 21..25].map(|range| RichTextAnnotation {
        semantics_identifier: Some(format!("link-{}", range.start)),
        hyperlink: Some(fission_ir::Hyperlink::new(format!("/docs/{}", range.start))),
        range,
        semantics_label: None,
        spell_out: None,
        mouse_cursor: None,
        actions: vec![],
    });
    let paragraph = measurer.resolve_rich_text(&runs, None);
    for (range, expected) in [
        (4..17, Some(&annotations[0])),
        (21..25, Some(&annotations[1])),
        (25..26, None),
    ] {
        let rect = paragraph.selection_rects(range.start, range.end)[0];
        let actual = measurer.resolve_rich_text_annotation_at_point(
            &runs,
            None,
            rect.x() + rect.width() * 0.5,
            rect.y() + rect.height() * 0.5,
            TextParagraphStyle::default(),
            &annotations,
        );
        assert_eq!(actual.as_ref(), expected, "painted bytes {range:?}");
    }
}

#[test]
fn packaged_axis_defaults_follow_the_actual_fallback_face() {
    use fission_ir::op::FontVariation as IrVariation;

    let noto = include_bytes!(
        "../../../core/fission-theme/fonts/Noto_Sans/NotoSans-VariableFont_wdth,wght.ttf"
    );
    let inter =
        include_bytes!("../../../core/fission-theme/fonts/Inter/Inter-VariableFont_opsz,wght.ttf");
    let measurer = VelloTextMeasurer::new_with_default_family(
        Arc::new(Mutex::new(FontContext::new())),
        "Axis Test Noto, Axis Test Inter",
    );
    let register = |family: &str, data: &'static [u8], weight: Option<f32>| {
        let data = Blob::new(Arc::new(data));
        let discovered = FontContext::new()
            .collection
            .register_fonts(data.clone(), None);
        let tag = discovered[0].1[0]
            .axes()
            .iter()
            .find(|axis| axis.tag.to_be_bytes() == *b"wght")
            .unwrap()
            .tag;
        let axes = weight.map(|value| [(tag, value)]);
        measurer.register_font_data(
            data,
            FontInfoOverride {
                family_name: Some(family),
                weight: Some(FontWeight::NORMAL),
                axes: axes.as_ref().map(|settings| settings.as_slice()),
                ..Default::default()
            },
        );
    };
    register("Axis Test Noto", noto, Some(700.0));
    register("Axis Test Inter", inter, None);
    register("Axis Test Inter Pinned", inter, Some(500.0));

    let rich = |value: &str, font: &str, fallback: Option<&str>, weight: Option<f32>| {
        let mut run = text_run(value, 16.0, 20.0);
        run.style.font_family = Some(font.into());
        run.style.font_weight = 400;
        run.style.typography.font_fallback = fallback.into_iter().map(str::to_owned).collect();
        if let Some(value) = weight {
            run.style.typography.font_variations.push(IrVariation {
                axis: "wght".to_string(),
                value,
            });
        }
        let input = VelloTextMeasurer::rich_layout_input_from_ir_runs(&[run]);
        measurer.layout_rich(
            &input.text,
            input.base_size,
            input.base_color,
            &input.styles,
            &[],
            None,
        )
    };
    fn at<B: Brush>(layout: &Layout<B>, byte_index: usize) -> (u64, Vec<i16>) {
        let run = layout
            .lines()
            .flat_map(|line| line.runs())
            .find(|run| run.text_range().contains(&byte_index))
            .expect("real shaped font run");
        (run.font().data.id(), run.normalized_coords().to_vec())
    }

    // Only Inter has the Thai baht sign. A single authored range therefore
    // exercises Parley's actual fallback instead of a family split by Fission.
    let noto_bold = at(&rich("A", "Axis Test Noto", None, Some(700.0)), 0);
    let inter_regular = at(&rich("฿", "Axis Test Inter", None, Some(400.0)), 0);
    let inter_pinned = at(&rich("฿", "Axis Test Inter Pinned", None, Some(500.0)), 0);
    assert_ne!(
        inter_regular.0, inter_pinned.0,
        "registered aliases are distinct"
    );
    assert_ne!(
        inter_regular.1, inter_pinned.1,
        "500 is a different real instance"
    );

    let mixed = rich("A฿", "Axis Test Noto", Some("Axis Test Inter"), None);
    assert_eq!(at(&mixed, 0), noto_bold);
    assert_eq!(at(&mixed, 1), inter_regular);
    let simple = measurer.get_layout("A฿", 16.0, None);
    assert_eq!(at(&simple, 0), noto_bold);
    assert_eq!(at(&simple, 1), inter_regular);

    let mixed_pinned = rich("A฿", "Axis Test Noto", Some("Axis Test Inter Pinned"), None);
    assert_eq!(at(&mixed_pinned, 0), noto_bold);
    assert_eq!(at(&mixed_pinned, 1), inter_pinned);

    let override_both = rich(
        "A฿",
        "Axis Test Noto",
        Some("Axis Test Inter Pinned"),
        Some(400.0),
    );
    assert_eq!(
        at(&override_both, 0),
        at(&rich("A", "Axis Test Noto", None, Some(400.0)), 0)
    );
    assert_eq!(
        at(&override_both, 1),
        at(&rich("฿", "Axis Test Inter Pinned", None, Some(400.0)), 0)
    );
}

#[test]
fn natural_font_metrics_cache_ignores_paint_but_not_font_size_and_axes() {
    let measurer = measurer();
    let mut style = text_run("label", 16.0, 20.0).style;
    let original = measurer.natural_font_line_height(&style);
    assert_eq!(measurer.font_metrics.lock().unwrap().len(), 1);
    style.color = Color::RED;
    style.underline = true;
    style.line_height = Some(999.0);
    style.letter_spacing = 2.0;
    style.typography.decoration.style = fission_ir::op::TextDecorationStyle::Wavy;
    assert_eq!(measurer.natural_font_line_height(&style), original);
    assert_eq!(measurer.font_metrics.lock().unwrap().len(), 1);
    style.font_size = 24.0;
    let _ = measurer.natural_font_line_height(&style);
    style
        .typography
        .font_variations
        .push(fission_ir::op::FontVariation {
            axis: "wght".to_string(),
            value: 700.0,
        });
    let _ = measurer.natural_font_line_height(&style);
    assert_eq!(measurer.font_metrics.lock().unwrap().len(), 3);
}

#[test]
fn typography_key_cache_reuses_repeated_values_without_merging_distinct_styles() {
    let mut cache = HashMap::new();
    let typography = fission_ir::op::TextTypography::default();
    let first = intern_typography_key(&typography, &mut cache);
    let repeated = intern_typography_key(&typography, &mut cache);
    assert_eq!(first, repeated);
    assert!(Arc::ptr_eq(&first.debug, &repeated.debug));

    let distinct_typography = fission_ir::op::TextTypography {
        baseline: fission_ir::op::TextBaseline::Ideographic,
        ..typography
    };
    let distinct = intern_typography_key(&distinct_typography, &mut cache);
    assert_ne!(first, distinct);
}

fn text_run(text: &str, font_size: f32, line_height: f32) -> TextRun {
    TextRun {
        text: text.to_string(),
        style: TextStyle {
            font_size,
            color: Color::BLACK,
            underline: false,
            font_family: None,
            locale: None,
            font_weight: 800,
            font_style: FontStyle::Normal,
            line_height: Some(line_height),
            letter_spacing: 0.0,
            background_color: None,
            typography: Default::default(),
        },
    }
}

#[test]
fn default_paragraph_style_matches_unstyled_rich_text_resolution() {
    let measurer = measurer();
    let runs = vec![
        text_run("fn main() {\n    println!(\"hello\");\n}", 16.0, 20.0),
        text_run("", 16.0, 20.0),
    ];
    let width = Some(480.0);

    let direct = measurer.resolve_rich_text(&runs, width);
    let styled = resolution::resolve_styled_paragraph(
        &measurer,
        &runs,
        width,
        fission_ir::op::TextParagraphLayoutStyle::default(),
    );

    assert_eq!(direct, styled);
}

#[test]
fn default_paragraph_style_preserves_rtl_start_alignment() {
    let measurer = measurer();
    let runs = vec![text_run("مرحبا بالعالم ", 16.0, 20.0)];
    let width = Some(480.0);
    let style = fission_ir::op::TextParagraphLayoutStyle::default();
    let expected = resolution::resolve_styled_paragraph(&measurer, &runs, width, style);
    let actual = measurer.resolve_rich_text_with_paragraph_style(&runs, width, style);
    assert_eq!(actual, expected);
    assert!(actual
        .clusters
        .iter()
        .any(|cluster| cluster.rect.x() > 240.0));
}

#[test]
fn positioned_glyph_text_ranges_do_not_repeat_adjacent_style_segments() {
    let measurer = measurer();
    for (first, second) in [("Hello", " world"), ("مرحبا", " بكم")] {
        let mut second_run = text_run(second, 18.0, 24.0);
        second_run.style.color = Color {
            r: 200,
            g: 20,
            b: 10,
            a: 255,
        };
        second_run.style.underline = true;
        let rich = VelloTextMeasurer::rich_layout_input_from_ir_runs(&[
            text_run(first, 18.0, 24.0),
            second_run,
        ]);
        let layout = measurer.layout_rich(
            &rich.text,
            rich.base_size,
            rich.base_color,
            &rich.styles,
            &rich.inline_boxes,
            None,
        );
        let mut covered = Vec::new();
        for line in layout.lines() {
            for item in line.items() {
                if let PositionedLayoutItem::GlyphRun(glyph_run) = item {
                    let range = glyph_run_text_range(&glyph_run).expect("positioned text range");
                    let boundary = first.len();
                    assert!(
                        range.end <= boundary || range.start >= boundary,
                        "one style segment must not include its neighbour: {range:?}"
                    );
                    covered.push(range);
                }
            }
        }
        covered.sort_by_key(|range| range.start);
        assert_eq!(
            covered
                .iter()
                .map(|range| &rich.text[range.clone()])
                .collect::<String>(),
            rich.text
        );
    }
}

#[test]
fn empty_rich_text_run_does_not_create_an_empty_parley_style_range() {
    let measurer = measurer();
    let mut continuation = text_run("", 18.0, 24.0);
    continuation.style.font_weight = 700;

    // Empty continuation runs are valid rich-text input. They carry the
    // active paragraph style even though there are no bytes to style.
    // Keep real text in the paragraph so Parley's style-run analysis runs.
    let (width, height) =
        measurer.measure_rich_text(&[text_run("First", 18.0, 24.0), continuation], None);

    assert!(width.is_finite());
    assert!(height.is_finite());
    assert_eq!(
        (width, height),
        measurer.measure_rich_text(&[text_run("First", 18.0, 24.0)], None),
        "an empty styled run must not affect paragraph geometry"
    );
}

#[test]
fn rich_text_layout_skips_empty_non_inline_runs() {
    let measurer = measurer();
    let mut empty_run = text_run("", 14.0, 20.0);
    empty_run.style.underline = true;
    let runs = [
        text_run("before", 14.0, 20.0),
        empty_run,
        text_run(" after", 14.0, 20.0),
    ];

    let rich = VelloTextMeasurer::rich_layout_input_from_ir_runs(&runs);
    assert_eq!(rich.text, "before after");
    assert_eq!(rich.styles.len(), 2);
    assert!(rich.styles.iter().all(|(range, _)| range.start < range.end));

    let resolved = measurer.resolve_rich_text(&runs, Some(180.0));
    assert!(!resolved.lines.is_empty());
}

#[test]
fn a_single_line_measures_its_line_height_not_extra_leading() {
    let measurer = measurer();

    // A roomy line height: the box is exactly the line, so a centred label is centred.
    let (_, roomy) = measurer.measure_rich_text(&[text_run("Medium", 14.0, 20.0)], None);
    assert!(
        (roomy - 20.0).abs() < 0.01,
        "a 20px line measured {roomy}px; half the leading was counted twice"
    );

    // A squeezed line height still covers the glyphs so they are not clipped.
    let squeezed_run = text_run("Medium", 14.0, 10.0);
    let (_, squeezed) = measurer.measure_rich_text(&[squeezed_run], None);
    assert!(
        squeezed > 10.0,
        "glyphs overflowed a squeezed line: {squeezed}px"
    );
}

#[test]
fn rich_text_measurement_height_tracks_wrapped_lines() {
    let measurer = measurer();
    let runs = vec![text_run("Capability-driven field service", 22.0, 28.0)];

    let (_, one_line_height) = measurer.measure_rich_text(&runs, None);
    let (wrapped_width, wrapped_height) = measurer.measure_rich_text(&runs, Some(170.0));

    assert!(wrapped_width <= 170.5);
    assert!(
        wrapped_height > one_line_height * 1.5,
        "wrapped text should report multi-line height; one_line={one_line_height}, wrapped={wrapped_height}"
    );
}

#[test]
fn rich_layout_reuses_shaping_when_only_the_wrap_width_changes() {
    let measurer = measurer();
    let runs = vec![text_run(
        "A field service team keeps each technician's work in one clear timeline.",
        18.0,
        24.0,
    )];
    let rich = VelloTextMeasurer::rich_layout_input_from_ir_runs(&runs);

    let natural = measurer.layout_rich(
        &rich.text,
        rich.base_size,
        rich.base_color,
        &rich.styles,
        &rich.inline_boxes,
        None,
    );
    let shape_key = measurer
        .rich_shape_cache
        .lock()
        .unwrap()
        .keys()
        .next()
        .cloned()
        .expect("unwrapped rich text should be cached");
    let wrapped = measurer.layout_rich(
        &rich.text,
        rich.base_size,
        rich.base_color,
        &rich.styles,
        &rich.inline_boxes,
        Some(200.0),
    );
    let width_first = VelloTextMeasurer::new(Arc::new(Mutex::new(FontContext::new())));
    let independently_wrapped = width_first.layout_rich(
        &rich.text,
        rich.base_size,
        rich.base_color,
        &rich.styles,
        &rich.inline_boxes,
        Some(200.0),
    );

    assert!(wrapped.len() > natural.len());
    assert!(wrapped.width() <= 200.5);
    assert_eq!(wrapped.len(), independently_wrapped.len());
    assert!((wrapped.width() - independently_wrapped.width()).abs() < 0.01);
    assert!((wrapped.height() - independently_wrapped.height()).abs() < 0.01);
    assert_eq!(measurer.rich_shape_cache.lock().unwrap().len(), 1);
    assert_eq!(measurer.rich_cache.lock().unwrap().len(), 2);
    assert!(Arc::ptr_eq(
        &shape_key,
        measurer
            .rich_shape_cache
            .lock()
            .unwrap()
            .keys()
            .next()
            .unwrap()
    ));
}

#[test]
fn bounded_short_text_reports_content_width_instead_of_constraint_width() {
    let measurer = measurer();
    let intrinsic = measurer.measure("JD", 16.0, None).0;
    let bounded = measurer.measure("JD", 16.0, Some(80.0)).0;

    assert!((bounded - intrinsic).abs() < 0.5);
    assert!(bounded < 80.0);
}

#[test]
fn authored_font_stack_always_ends_with_the_registered_default() {
    let measurer = VelloTextMeasurer::new_with_default_family(
        Arc::new(Mutex::new(FontContext::new())),
        "Fission Default",
    );

    assert_eq!(
        measurer.font_stack_with_default(Some("Inter"), ["Arial", "sans-serif"]),
        "Inter, Arial, sans-serif, Fission Default"
    );
    assert_eq!(
        measurer.font_stack_with_default(Some("Fission Default"), std::iter::empty()),
        "Fission Default"
    );
}

#[test]
fn missing_authored_family_falls_back_instead_of_producing_blank_text() {
    let measurer = measurer();
    let mut run = text_run("123456", 42.0, 52.0);
    run.style.font_family = Some("Definitely Missing Verification Font".into());
    run.style.letter_spacing = 22.0;

    let resolved = measurer.resolve_rich_text(&[run], Some(360.0));

    assert!(!resolved.glyphs.is_empty());
    assert!(resolved.size.width > 0.0);
    assert!(resolved.size.height > 0.0);
}

#[test]
fn resolved_paragraph_owns_wrapping_lines_for_unicode_and_bidi_text() {
    let measurer = measurer();
    let text = "English العربية cafe\u{301} 👩🏽‍💻 עברית";
    let runs = vec![text_run(text, 18.0, 24.0)];

    let resolved = measurer.resolve_rich_text(&runs, Some(120.0));

    assert_eq!(resolved.constraint_width, Some(120.0));
    assert!(resolved.lines.len() > 1);
    assert!(resolved.size.width <= 120.5);
    assert!(!resolved.clusters.is_empty());
    assert!(!resolved.glyphs.is_empty());
    assert!(resolved
        .glyphs
        .iter()
        .all(|glyph| glyph.cluster_index < resolved.clusters.len()));
    assert_eq!(resolved.selection_boxes.len(), resolved.clusters.len());
    assert!(resolved.clusters.iter().any(|cluster| cluster.is_rtl));
    assert!(resolved
        .clusters
        .iter()
        .all(|cluster| text.is_char_boundary(cluster.start_index)
            && text.is_char_boundary(cluster.end_index)));
    assert!(resolved.caret(0, false).is_some());
    assert!(resolved.caret(text.len(), true).is_some());
    let arabic = text.find("العربية").unwrap();
    let arabic_end = arabic + "العربية".len();
    assert!(!resolved.selection_rects(arabic, arabic_end).is_empty());
    let first_cluster = resolved.clusters[0];
    let hit = resolved.hit_test(LayoutPoint::new(
        first_cluster.rect.x() + first_cluster.rect.width() * 0.25,
        first_cluster.rect.y() + first_cluster.rect.height() * 0.5,
    ));
    assert!(text.is_char_boundary(hit));
    for line in &resolved.lines {
        assert!(text.is_char_boundary(line.start_index));
        assert!(text.is_char_boundary(line.end_index));
        assert!(line.start_index <= line.end_index);
        assert!(line.height > 0.0);
    }
}

#[test]
fn fast_rich_text_caret_geometry_matches_parley_for_wrapped_unicode() {
    let measurer = measurer();
    let text = "A paragraph wraps here; cafe\u{301} 👩🏽‍💻\nمرحبا بالعالم; עברית";
    let rich = VelloTextMeasurer::rich_layout_input_from_ir_runs(&[text_run(text, 18.0, 24.0)]);
    let layout = measurer.layout_rich(
        &rich.text,
        rich.base_size,
        rich.base_color,
        &rich.styles,
        &rich.inline_boxes,
        Some(110.0),
    );
    let mut clusters_by_start = HashMap::new();
    let mut clusters_by_end = HashMap::new();
    let mut caret_indices = vec![0, text.len()];
    for line in layout.lines() {
        for run in line.runs() {
            for cluster in run.visual_clusters() {
                let range = cluster.text_range();
                caret_indices.extend([range.start, range.end]);
                let caret_cluster = cache_caret_cluster(&cluster);
                clusters_by_start.insert(range.start, caret_cluster);
                clusters_by_end.insert(range.end, caret_cluster);
            }
        }
    }
    caret_indices.sort_unstable();
    caret_indices.dedup();

    for index in caret_indices {
        for affinity in [Affinity::Downstream, Affinity::Upstream] {
            let actual = cursor_rect_from_clusters(
                &layout,
                index,
                affinity,
                &clusters_by_start,
                &clusters_by_end,
            );
            let expected = Cursor::from_byte_index(&layout, index, affinity).geometry(&layout, 0.0);
            assert!(
                (actual.0 - expected.x0 as f32).abs() < 0.01
                    && (actual.1 - expected.y0 as f32).abs() < 0.01
                    && (actual.2 - expected.y1 as f32).abs() < 0.01,
                "caret geometry differs at byte {index} with {affinity:?}: fast={actual:?}, Parley=({}, {}, {})",
                expected.x0,
                expected.y0,
                expected.y1,
            );
        }
    }
}

#[test]
fn resolved_paragraph_contains_inline_placement_from_the_shaped_layout() {
    let mut marker = text_run("", 16.0, 20.0);
    marker.style.font_family = Some(encode_inline_widget_marker(42, 36.0, 18.0));
    let runs = vec![
        text_run("before ", 16.0, 20.0),
        marker,
        text_run(" after", 16.0, 20.0),
    ];

    let resolved = measurer().resolve_rich_text(&runs, Some(180.0));

    assert_eq!(resolved.inline_boxes.len(), 1);
    assert_eq!(resolved.inline_boxes[0].id, 42);
    assert_eq!(resolved.inline_boxes[0].width, 36.0);
    assert!(resolved.size.height >= 18.0);
}

#[test]
fn inline_overlay_keeps_text_flow_and_anchors_its_real_size_to_the_baseline() {
    let measurer = measurer();
    let before = text_run("before ", 16.0, 20.0);
    let after = text_run("after on a second line when required", 16.0, 20.0);
    let mut marker = text_run("", 16.0, 20.0);
    marker.style.font_family = Some(fission_ir::op::encode_inline_widget_overlay_marker(
        42, 140.0, 58.0,
    ));
    let plain = [before.clone(), after.clone()];
    let overlay = [before, marker, after];
    for width in [None, Some(112.0)] {
        let plain = measurer.resolve_rich_text(&plain, width);
        let resolved = measurer.resolve_rich_text(&overlay, width);
        assert_eq!(resolved.size, plain.size);
        assert_eq!(resolved.lines, plain.lines);
        assert_eq!(resolved.caret_stops, plain.caret_stops);
        assert_eq!(resolved.inline_boxes.len(), 1);
        let item = resolved.inline_boxes[0];
        assert_eq!((item.id, item.width, item.height), (42, 140.0, 58.0));
        assert!(item.x > 0.0);
        assert!((item.y + item.height - resolved.lines[0].baseline).abs() < 0.01);
        let measured = measurer.layout_rich_text(&overlay, width);
        assert_eq!(measured.inline_boxes, resolved.inline_boxes);
    }
}

#[test]
fn inline_overlay_inside_a_word_never_creates_a_break_opportunity() {
    let measurer = measurer();
    let before = text_run("guide inter", 16.0, 20.0);
    let after = text_run("national standard", 16.0, 20.0);
    let marker_index = before.text.len();
    let mut marker = text_run("", 16.0, 20.0);
    marker.style.font_family = Some(fission_ir::op::encode_inline_widget_overlay_marker(
        7, 26.0, 8.0,
    ));
    let width = measurer
        .measure_rich_text(std::slice::from_ref(&before), None)
        .0
        + 1.0;
    let without_overlay = measurer.resolve_rich_text(&[before.clone(), after.clone()], Some(width));
    let runs = [before, marker, after];
    let with_overlay = measurer.resolve_rich_text(&runs, Some(width));

    assert!(without_overlay.lines.len() > 1);
    assert!(without_overlay.lines[0].end_index < marker_index);
    assert_eq!(with_overlay.size, without_overlay.size);
    assert_eq!(with_overlay.lines, without_overlay.lines);
    assert_eq!(with_overlay.glyphs, without_overlay.glyphs);
    assert_eq!(with_overlay.caret_stops, without_overlay.caret_stops);

    let overlay = with_overlay.inline_boxes[0];
    let insertion = without_overlay
        .caret_stops
        .iter()
        .find(|caret| caret.index == marker_index && !caret.upstream)
        .expect("caret inside intact word");
    let line = without_overlay
        .lines
        .iter()
        .find(|line| line.start_index <= marker_index && marker_index < line.end_index)
        .expect("line containing the same unbroken word");
    assert_eq!((overlay.width, overlay.height), (26.0, 8.0));
    assert_eq!(overlay.x, insertion.position.x);
    assert!((overlay.y + overlay.height - line.baseline).abs() < 0.01);
    assert_eq!(
        measurer.layout_rich_text(&runs, Some(width)).inline_boxes,
        with_overlay.inline_boxes
    );
}

#[test]
fn word_spacing_participates_in_measurement_and_cache_identity() {
    let measurer = measurer();
    let base = vec![text_run("one two three", 18.0, 24.0)];
    let mut spaced = base.clone();
    spaced[0].style.typography.word_spacing = 8.0;

    let base_width = measurer.resolve_rich_text(&base, None).size.width;
    let spaced_width = measurer.resolve_rich_text(&spaced, None).size.width;

    assert!(spaced_width > base_width + 10.0);
}

#[test]
fn japanese_word_boundaries_do_not_depend_on_soft_line_breaks() {
    let measurer = measurer();
    let label = measurer.get_layout("日本語", 16.0, None);
    assert!(label.width() > 0.0);

    // Parley also treats line breaks as word boundaries. Suppress the usual
    // breaks between CJK characters so only dictionary boundaries remain.
    let mut run = text_run("こんにちは世界", 16.0, 20.0);
    run.style.typography.line_break = fission_ir::op::TextLineBreakPolicy::Strict;
    let rich = VelloTextMeasurer::rich_layout_input_from_ir_runs(&[run]);
    let layout = measurer.layout_rich(
        &rich.text,
        rich.base_size,
        rich.base_color,
        &rich.styles,
        &rich.inline_boxes,
        None,
    );
    let greeting = Cluster::from_byte_index(&layout, 0).expect("first Japanese cluster");
    let world = greeting.next_logical_word().expect("word after こんにちは");
    assert_eq!(&rich.text[world.text_range().start..], "世界");
}

#[test]
fn declared_line_break_and_hyphenation_policies_change_native_wrapping() {
    let measurer = measurer();
    let normal = text_run("pneumonoultramicroscopicsilicovolcanoconiosis", 16.0, 20.0);
    let mut anywhere = normal.clone();
    anywhere.style.typography.line_break = fission_ir::op::TextLineBreakPolicy::Anywhere;
    anywhere.style.typography.hyphenation = fission_ir::op::TextHyphenation::Auto;

    let normal = measurer.resolve_rich_text(&[normal], Some(72.0));
    let anywhere = measurer.resolve_rich_text(&[anywhere], Some(72.0));

    assert_eq!(normal.lines.len(), 1);
    assert!(anywhere.lines.len() > 1);
    assert!(anywhere.lines.iter().all(|line| line.width <= 72.5));
}

#[test]
fn ideographic_baseline_and_leading_distribution_affect_resolved_geometry() {
    let measurer = measurer();
    let alphabetic = text_run("漢字 baseline", 18.0, 34.0);
    let mut ideographic = alphabetic.clone();
    ideographic.style.typography.baseline = fission_ir::op::TextBaseline::Ideographic;
    ideographic.style.typography.leading_distribution =
        fission_ir::op::TextLeadingDistribution::Even;

    let alphabetic = measurer.resolve_rich_text(&[alphabetic], Some(180.0));
    let ideographic = measurer.resolve_rich_text(&[ideographic], Some(180.0));

    assert_ne!(
        alphabetic.glyphs[0].position.y,
        ideographic.glyphs[0].position.y
    );
    assert_ne!(
        alphabetic.caret(0, false).unwrap().position.y,
        ideographic.caret(0, false).unwrap().position.y
    );
}
