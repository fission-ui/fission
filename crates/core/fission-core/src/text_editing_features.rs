//! Additive editing models for editors that need more than one caret or a
//! collapsed source range.
//!
//! These types deliberately keep the document in its original UTF-8 text.
//! A fold is a projection for presentation; it never replaces or deletes the
//! source text. Offsets accepted by this module are UTF-8 byte offsets and
//! selection/fold boundaries must also be Unicode grapheme boundaries.

use crate::text_editing::{TextAffinity, TextOffsetError, TextPosition, TextRange, TextSelection};
use serde::{Deserialize, Deserializer, Serialize};
use std::{error::Error, fmt};

/// A document-ordered set of directional selections and carets.
///
/// The `primary` selection is the one used for singular platform concepts
/// such as the native IME composition range and the native accessibility text
/// selection. Other ranges remain available to the editor for rendering and
/// grouped editing.
///
/// [`TextSelectionSet::new`] canonicalizes the input into document order.
/// Strictly overlapping ranges are coalesced, as are duplicate carets. Ranges
/// that only touch at a boundary remain separate. A caret exactly at either
/// endpoint of a non-empty selection also remains separate; it is an
/// independent insertion point, not part of the selected text. Grouped edits
/// should be applied in descending source-offset order, with a non-empty edit
/// before a zero-width insertion at the same start offset. When coalescing a
/// group containing the primary selection, its direction and
/// affinity are retained while its bounds expand to cover the group. A group
/// without the primary keeps the first member's direction. If a primary caret
/// is coalesced with a non-collapsed range, the resulting selection is forward
/// directed.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize)]
pub struct TextSelectionSet {
    selections: Vec<TextSelection>,
    primary: usize,
}

impl TextSelectionSet {
    /// Validates and canonicalizes directional selections for `text`.
    pub fn new(
        text: &str,
        selections: impl Into<Vec<TextSelection>>,
        primary: usize,
    ) -> Result<Self, TextEditingFeatureError> {
        let selections = selections.into();
        if selections.is_empty() {
            return Err(TextEditingFeatureError::EmptySelectionSet);
        }
        if primary >= selections.len() {
            return Err(TextEditingFeatureError::InvalidPrimary {
                primary,
                selection_count: selections.len(),
            });
        }

        for selection in &selections {
            validate_grapheme_boundary(text, selection.base.utf8_offset())?;
            validate_grapheme_boundary(text, selection.extent.utf8_offset())?;
        }

        Ok(Self::canonicalize(selections, primary))
    }

    /// Creates a set containing one caret at the end of `text`.
    pub fn caret_at_end(text: &str) -> Self {
        Self {
            selections: vec![TextSelection::collapsed(TextPosition::at_end(text))],
            primary: 0,
        }
    }

    /// Returns the canonical selections in document order.
    pub fn selections(&self) -> &[TextSelection] {
        &self.selections
    }

    /// Returns the document-order index of the primary selection.
    pub const fn primary_index(&self) -> usize {
        self.primary
    }

    /// Returns the primary directional selection.
    pub fn primary(&self) -> TextSelection {
        self.selections[self.primary]
    }

    /// Returns selection indices in a safe order for applying their edits to
    /// the original source offsets without rebasing later ranges.
    ///
    /// Edits are ordered by descending start offset, then descending end
    /// offset. At an equal start, a selected range therefore applies before a
    /// caret insertion at that boundary. This preserves independent boundary
    /// carets and makes adjacent ranges safe for a grouped transaction.
    pub fn edit_indices_descending(&self) -> Vec<usize> {
        let mut indices = (0..self.selections.len()).collect::<Vec<_>>();
        indices.sort_by_key(|index| {
            let range = self.selections[*index].range();
            (
                std::cmp::Reverse(range.start),
                std::cmp::Reverse(range.end),
                *index,
            )
        });
        indices
    }

    /// Revalidates all offsets against a new document value.
    ///
    /// This checks the UTF-8 bounds, grapheme boundaries, primary index, and
    /// canonical ordering/overlap rules. Call it when loading a deserialized
    /// set, because deserialization has no document value against which to
    /// validate offsets.
    pub fn validate(&self, text: &str) -> Result<(), TextEditingFeatureError> {
        if self.selections.is_empty() {
            return Err(TextEditingFeatureError::EmptySelectionSet);
        }
        if self.primary >= self.selections.len() {
            return Err(TextEditingFeatureError::InvalidPrimary {
                primary: self.primary,
                selection_count: self.selections.len(),
            });
        }
        let mut previous_range: Option<TextRange> = None;
        for selection in &self.selections {
            validate_grapheme_boundary(text, selection.base.utf8_offset())?;
            validate_grapheme_boundary(text, selection.extent.utf8_offset())?;
            let range = selection.range();
            if let Some(previous) = previous_range {
                let out_of_order = range.start < previous.start
                    || (range.start == previous.start && range.end < previous.end);
                if out_of_order || selections_overlap(previous, range) {
                    return Err(TextEditingFeatureError::NonCanonicalSelectionSet);
                }
            }
            previous_range = Some(range);
        }
        Ok(())
    }

    fn canonicalize(selections: Vec<TextSelection>, primary: usize) -> Self {
        let primary_original_index = primary;
        let mut ordered = selections
            .into_iter()
            .enumerate()
            .map(|(index, selection)| (selection.range(), index, selection))
            .collect::<Vec<_>>();
        ordered.sort_by_key(|(range, index, _)| (range.start, range.end, *index));

        let mut normalized: Vec<(TextRange, Vec<(usize, TextSelection)>)> = Vec::new();
        for (range, original_index, selection) in ordered {
            if let Some((current_range, members)) = normalized.last_mut() {
                if selections_overlap(*current_range, range) {
                    *current_range = TextRange::from_positions(
                        current_range.start,
                        current_range.end.max(range.end),
                    );
                    members.push((original_index, selection));
                    continue;
                }
            }
            normalized.push((range, vec![(original_index, selection)]));
        }

        let mut primary = 0;
        let selections = normalized
            .into_iter()
            .enumerate()
            .map(|(normalized_index, (range, members))| {
                let primary_member = members
                    .iter()
                    .find(|(original_index, _)| *original_index == primary_original_index);
                let (_, direction_source) = primary_member.copied().unwrap_or(members[0]);
                if primary_member.is_some() {
                    primary = normalized_index;
                }

                let reversed = direction_source.base > direction_source.extent;
                let (base, extent) = if reversed {
                    (range.end, range.start)
                } else {
                    (range.start, range.end)
                };
                TextSelection {
                    base,
                    extent,
                    affinity: direction_source.affinity,
                }
            })
            .collect();

        Self {
            selections,
            primary,
        }
    }
}

fn selections_overlap(left: TextRange, right: TextRange) -> bool {
    match (left.is_collapsed(), right.is_collapsed()) {
        (true, true) => left.start == right.start,
        (true, false) => left.start > right.start && left.start < right.end,
        (false, true) => right.start > left.start && right.start < left.end,
        (false, false) => right.start < left.end,
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawTextSelectionSet {
    selections: Vec<TextSelection>,
    primary: usize,
}

impl<'de> Deserialize<'de> for TextSelectionSet {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let raw = RawTextSelectionSet::deserialize(deserializer)?;
        if raw.selections.is_empty() {
            return Err(serde::de::Error::custom(
                "a text selection set must not be empty",
            ));
        }
        if raw.primary >= raw.selections.len() {
            return Err(serde::de::Error::custom(format!(
                "primary selection index {} is outside selection count {}",
                raw.primary,
                raw.selections.len()
            )));
        }
        let mut previous: Option<TextRange> = None;
        for selection in &raw.selections {
            let range = selection.range();
            if let Some(previous_range) = previous {
                let out_of_order = range.start < previous_range.start
                    || (range.start == previous_range.start && range.end < previous_range.end);
                if out_of_order || selections_overlap(previous_range, range) {
                    return Err(serde::de::Error::custom(
                        "text selection set must be ordered and non-overlapping",
                    ));
                }
            }
            previous = Some(range);
        }
        Ok(Self {
            selections: raw.selections,
            primary: raw.primary,
        })
    }
}

impl Default for TextSelectionSet {
    fn default() -> Self {
        Self {
            selections: vec![TextSelection::collapsed(TextPosition::START)],
            primary: 0,
        }
    }
}

/// One source range that may be replaced by a display-only fold placeholder.
///
/// `range` is a non-empty half-open range in the unchanged source text. Fold
/// ranges in a projection must have unique identifiers. Nested ranges are
/// allowed; crossing ranges are rejected. Only the outermost collapsed fold is
/// projected when collapsed ranges are nested. Block/line structure is an
/// editor concern; this type accepts any range whose endpoints are grapheme
/// boundaries.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TextFoldRange {
    pub identifier: String,
    pub range: TextRange,
    pub placeholder: String,
    #[serde(default = "default_fold_collapsed")]
    pub collapsed: bool,
}

impl TextFoldRange {
    pub fn new(
        identifier: impl Into<String>,
        range: TextRange,
        placeholder: impl Into<String>,
    ) -> Self {
        Self {
            identifier: identifier.into(),
            range,
            placeholder: placeholder.into(),
            collapsed: true,
        }
    }

    pub fn expanded(mut self) -> Self {
        self.collapsed = false;
        self
    }

    pub fn toggled(mut self) -> Self {
        self.collapsed = !self.collapsed;
        self
    }

    pub fn validate(&self, text: &str) -> Result<(), TextEditingFeatureError> {
        if self.identifier.trim().is_empty() {
            return Err(TextEditingFeatureError::EmptyFoldIdentifier);
        }
        self.range.validate(text)?;
        validate_grapheme_boundary(text, self.range.start.utf8_offset())?;
        validate_grapheme_boundary(text, self.range.end.utf8_offset())?;
        if self.range.is_collapsed() {
            return Err(TextEditingFeatureError::EmptyFold {
                identifier: self.identifier.clone(),
            });
        }
        if self.collapsed && self.placeholder.is_empty() {
            return Err(TextEditingFeatureError::EmptyFoldPlaceholder {
                identifier: self.identifier.clone(),
            });
        }
        Ok(())
    }
}

const fn default_fold_collapsed() -> bool {
    true
}

/// Source/display mapping for a set of collapsed fold ranges.
///
/// The projection never mutates source. Its display string is made by copying
/// visible source spans and substituting each collapsed span with its
/// placeholder. Expanded ranges are retained as ordinary source text.
/// Mapping methods must be given the same source value used to construct the
/// projection; a changed document requires rebuilding the projection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextFoldProjection {
    source_text: String,
    display_text: String,
    segments: Vec<TextFoldSegment>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct TextFoldSegment {
    source: TextRange,
    display_start: usize,
    display_end: usize,
    fold_index: Option<usize>,
}

/// Offset mapping between source and the visible fold projection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextFoldDisplayOffset {
    /// A valid position in the projected display string.
    Display(TextPosition),
    /// A valid position in the original source string.
    Source(TextPosition),
    /// An offset strictly inside a placeholder. `source_position` is the
    /// actual start or end boundary of the hidden source range, selected by
    /// affinity; no synthetic source offset is produced for placeholder
    /// characters. Exact placeholder start/end offsets map to the corresponding
    /// source boundary instead.
    Placeholder {
        fold_index: usize,
        source_range: TextRange,
        source_position: TextPosition,
    },
}

impl TextFoldProjection {
    pub fn new(source: &str, folds: &[TextFoldRange]) -> Result<Self, TextEditingFeatureError> {
        for fold in folds {
            fold.validate(source)?;
        }

        let mut by_start = folds.iter().enumerate().collect::<Vec<_>>();
        // Longer ranges at a shared start are outer ranges and must be visited
        // before their nested children.
        by_start.sort_by_key(|(index, fold)| {
            (fold.range.start, std::cmp::Reverse(fold.range.end), *index)
        });
        let mut identifiers = std::collections::HashSet::with_capacity(folds.len());
        let mut nesting: Vec<usize> = Vec::new();
        for (_, fold) in &by_start {
            if !identifiers.insert(fold.identifier.as_str()) {
                return Err(TextEditingFeatureError::DuplicateFoldIdentifier {
                    identifier: fold.identifier.clone(),
                });
            }
            let start = fold.range.start.utf8_offset();
            let end = fold.range.end.utf8_offset();
            while nesting
                .last()
                .is_some_and(|parent_end| *parent_end <= start)
            {
                nesting.pop();
            }
            if nesting.last().is_some_and(|parent_end| end > *parent_end) {
                return Err(TextEditingFeatureError::CrossingFolds {
                    identifier: fold.identifier.clone(),
                });
            }
            if end > start {
                nesting.push(end);
            }
        }

        // Keep only collapsed ranges not contained by another collapsed range.
        // With crossing ranges rejected and folds sorted outer-first, only the
        // last retained collapsed range can contain the current range.
        // Expanded ancestors do not suppress a collapsed child.
        let mut collapsed: Vec<(usize, &TextFoldRange)> = Vec::new();
        for (index, fold) in by_start {
            if !fold.collapsed {
                continue;
            }
            let start = fold.range.start.utf8_offset();
            let end = fold.range.end.utf8_offset();
            let is_hidden_by_outer = collapsed.last().is_some_and(|(_, outer)| {
                outer.range.start.utf8_offset() <= start && end <= outer.range.end.utf8_offset()
            });
            if !is_hidden_by_outer {
                collapsed.push((index, fold));
            }
        }

        let mut projection = Self {
            source_text: source.to_owned(),
            display_text: String::with_capacity(source.len()),
            segments: Vec::with_capacity(collapsed.len().saturating_mul(2).saturating_add(1)),
        };
        let mut source_cursor = 0;
        let mut display_cursor = 0;

        for (fold_index, fold) in collapsed {
            let start = fold.range.start.utf8_offset();
            let end = fold.range.end.utf8_offset();
            if source_cursor < start {
                let visible = &source[source_cursor..start];
                projection.display_text.push_str(visible);
                let display_end = display_cursor + visible.len();
                projection.segments.push(TextFoldSegment {
                    source: TextRange::new(source, source_cursor, start)?,
                    display_start: display_cursor,
                    display_end,
                    fold_index: None,
                });
                display_cursor = display_end;
            }
            projection.display_text.push_str(&fold.placeholder);
            let display_end = display_cursor + fold.placeholder.len();
            projection.segments.push(TextFoldSegment {
                source: fold.range,
                display_start: display_cursor,
                display_end,
                fold_index: Some(fold_index),
            });
            display_cursor = display_end;
            source_cursor = end;
        }

        if source_cursor < source.len() {
            let visible = &source[source_cursor..];
            projection.display_text.push_str(visible);
            projection.segments.push(TextFoldSegment {
                source: TextRange::new(source, source_cursor, source.len())?,
                display_start: display_cursor,
                display_end: display_cursor + visible.len(),
                fold_index: None,
            });
        }

        // Every source/display segment boundary is used as a legal caret
        // position. Reject placeholders that would combine with adjacent
        // visible text into a grapheme spanning that boundary.
        for segment in &projection.segments {
            validate_grapheme_boundary(&projection.display_text, segment.display_start)?;
            validate_grapheme_boundary(&projection.display_text, segment.display_end)?;
        }

        Ok(projection)
    }

    pub fn display_text(&self) -> &str {
        &self.display_text
    }

    /// Returns the display-byte range occupied by a visible collapsed fold's
    /// placeholder. Nested folds hidden by an outer collapsed fold have no
    /// display range.
    pub fn placeholder_display_range(&self, fold_index: usize) -> Option<std::ops::Range<usize>> {
        self.segments
            .iter()
            .find(|segment| segment.fold_index == Some(fold_index))
            .map(|segment| segment.display_start..segment.display_end)
    }

    /// Maps a source boundary to display text. A position strictly inside a
    /// collapsed fold maps to its leading edge for `Upstream` affinity or its
    /// trailing edge for `Downstream` affinity.
    pub fn source_to_display(
        &self,
        source: &str,
        source_offset: usize,
        affinity: TextAffinity,
    ) -> Result<TextFoldDisplayOffset, TextEditingFeatureError> {
        if source != self.source_text {
            return Err(TextEditingFeatureError::OffsetOutsideProjection {
                offset: source_offset,
                text_len: self.source_text.len(),
            });
        }
        validate_grapheme_boundary(source, source_offset)?;
        for segment in &self.segments {
            let start = segment.source.start.utf8_offset();
            let end = segment.source.end.utf8_offset();
            if let Some(_fold_index) = segment.fold_index {
                if source_offset > start && source_offset < end {
                    let display_offset = match affinity {
                        TextAffinity::Upstream => segment.display_start,
                        TextAffinity::Downstream => segment.display_end,
                    };
                    return Ok(TextFoldDisplayOffset::Display(TextPosition::from_utf8(
                        &self.display_text,
                        display_offset,
                    )?));
                }
                if source_offset == start {
                    return Ok(TextFoldDisplayOffset::Display(TextPosition::from_utf8(
                        &self.display_text,
                        segment.display_start,
                    )?));
                }
                if source_offset == end {
                    return Ok(TextFoldDisplayOffset::Display(TextPosition::from_utf8(
                        &self.display_text,
                        segment.display_end,
                    )?));
                }
            } else if source_offset >= start && source_offset <= end {
                let display_offset = segment
                    .display_start
                    .checked_add(source_offset - start)
                    .ok_or(TextEditingFeatureError::OffsetOverflow)?;
                return Ok(TextFoldDisplayOffset::Display(TextPosition::from_utf8(
                    &self.display_text,
                    display_offset,
                )?));
            }
        }

        if source_offset == 0 && self.segments.is_empty() {
            return Ok(TextFoldDisplayOffset::Display(TextPosition::START));
        }
        Err(TextEditingFeatureError::OffsetOutsideProjection {
            offset: source_offset,
            text_len: self
                .segments
                .last()
                .map_or(0, |segment| segment.source.end.utf8_offset()),
        })
    }

    /// Maps a display boundary back to source. Offsets strictly inside a
    /// placeholder resolve to a real hidden-range boundary according to
    /// affinity. Exact placeholder endpoints map to their corresponding source
    /// boundary, including the shared boundary between adjacent folds.
    pub fn display_to_source(
        &self,
        source: &str,
        display_offset: usize,
        affinity: TextAffinity,
    ) -> Result<TextFoldDisplayOffset, TextEditingFeatureError> {
        if source != self.source_text {
            return Err(TextEditingFeatureError::OffsetOutsideProjection {
                offset: display_offset,
                text_len: self.display_text.len(),
            });
        }
        validate_grapheme_boundary(&self.display_text, display_offset)?;
        for segment in &self.segments {
            if let Some(fold_index) = segment.fold_index {
                if display_offset > segment.display_start && display_offset < segment.display_end {
                    let source_position = match affinity {
                        TextAffinity::Upstream => segment.source.start,
                        TextAffinity::Downstream => segment.source.end,
                    };
                    return Ok(TextFoldDisplayOffset::Placeholder {
                        fold_index,
                        source_range: segment.source,
                        source_position,
                    });
                }
                if display_offset == segment.display_end {
                    return Ok(TextFoldDisplayOffset::Source(segment.source.end));
                }
                if display_offset == segment.display_start {
                    return Ok(TextFoldDisplayOffset::Source(segment.source.start));
                }
            } else if display_offset >= segment.display_start
                && display_offset <= segment.display_end
            {
                let source_offset = segment
                    .source
                    .start
                    .utf8_offset()
                    .checked_add(display_offset - segment.display_start)
                    .ok_or(TextEditingFeatureError::OffsetOverflow)?;
                return Ok(TextFoldDisplayOffset::Source(TextPosition::from_utf8(
                    source,
                    source_offset,
                )?));
            }
        }
        if display_offset == 0 && self.segments.is_empty() {
            return Ok(TextFoldDisplayOffset::Source(TextPosition::START));
        }
        Err(TextEditingFeatureError::OffsetOutsideProjection {
            offset: display_offset,
            text_len: self.display_text.len(),
        })
    }
}

/// Errors while validating multi-selection and fold presentation models.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextEditingFeatureError {
    Offset(TextOffsetError),
    EmptySelectionSet,
    InvalidPrimary {
        primary: usize,
        selection_count: usize,
    },
    NonCanonicalSelectionSet,
    NotGraphemeBoundary {
        offset: usize,
    },
    EmptyFoldIdentifier,
    DuplicateFoldIdentifier {
        identifier: String,
    },
    EmptyFold {
        identifier: String,
    },
    EmptyFoldPlaceholder {
        identifier: String,
    },
    CrossingFolds {
        identifier: String,
    },
    OffsetOutsideProjection {
        offset: usize,
        text_len: usize,
    },
    OffsetOverflow,
}

impl From<TextOffsetError> for TextEditingFeatureError {
    fn from(value: TextOffsetError) -> Self {
        Self::Offset(value)
    }
}

impl fmt::Display for TextEditingFeatureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Offset(error) => error.fmt(f),
            Self::EmptySelectionSet => f.write_str("a text selection set must not be empty"),
            Self::InvalidPrimary {
                primary,
                selection_count,
            } => write!(
                f,
                "primary selection index {primary} is outside selection count {selection_count}"
            ),
            Self::NonCanonicalSelectionSet => f.write_str(
                "text selection set is not in document order or contains overlapping ranges",
            ),
            Self::NotGraphemeBoundary { offset } => {
                write!(f, "text offset {offset} is not a Unicode grapheme boundary")
            }
            Self::EmptyFoldIdentifier => f.write_str("a fold identifier must not be empty"),
            Self::DuplicateFoldIdentifier { identifier } => {
                write!(f, "fold identifier `{identifier}` is duplicated")
            }
            Self::EmptyFold { identifier } => {
                write!(f, "fold `{identifier}` must cover a non-empty source range")
            }
            Self::EmptyFoldPlaceholder { identifier } => {
                write!(
                    f,
                    "collapsed fold `{identifier}` needs a visible placeholder"
                )
            }
            Self::CrossingFolds { identifier } => {
                write!(f, "fold `{identifier}` crosses another fold range")
            }
            Self::OffsetOutsideProjection { offset, text_len } => write!(
                f,
                "text offset {offset} is outside projected text length {text_len}"
            ),
            Self::OffsetOverflow => f.write_str("text projection offset overflowed"),
        }
    }
}

impl Error for TextEditingFeatureError {}

fn validate_grapheme_boundary(text: &str, offset: usize) -> Result<(), TextEditingFeatureError> {
    let position = TextPosition::from_utf8(text, offset)?;
    if position.is_grapheme_boundary(text) {
        Ok(())
    } else {
        Err(TextEditingFeatureError::NotGraphemeBoundary { offset })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn selection(text: &str, base: usize, extent: usize) -> TextSelection {
        TextSelection::new(text, base, extent, TextAffinity::Downstream).unwrap()
    }

    #[test]
    fn selection_set_sorts_and_preserves_primary_direction_when_coalescing() {
        let text = "abcdefghij";
        let set = TextSelectionSet::new(
            text,
            vec![
                selection(text, 8, 5),
                selection(text, 1, 3),
                selection(text, 2, 6),
            ],
            0,
        )
        .unwrap();

        assert_eq!(set.selections().len(), 1);
        assert_eq!(set.primary_index(), 0);
        assert_eq!(set.primary().base.utf8_offset(), 8);
        assert_eq!(set.primary().extent.utf8_offset(), 1);
    }

    #[test]
    fn selection_set_keeps_adjacent_ranges_and_deduplicates_equal_carets() {
        let text = "abcdef";
        let set = TextSelectionSet::new(
            text,
            vec![
                selection(text, 0, 2),
                selection(text, 2, 4),
                selection(text, 6, 6),
                selection(text, 6, 6),
            ],
            3,
        )
        .unwrap();

        assert_eq!(set.selections().len(), 3);
        assert_eq!(set.primary_index(), 2);
        assert_eq!(set.selections()[0].range().start.utf8_offset(), 0);
        assert_eq!(set.selections()[0].range().end.utf8_offset(), 2);
        assert_eq!(set.selections()[1].range().start.utf8_offset(), 2);
        assert_eq!(set.selections()[1].range().end.utf8_offset(), 4);
        assert_eq!(set.primary().extent.utf8_offset(), 6);
        set.validate(text).unwrap();
    }

    #[test]
    fn boundary_carets_remain_separate_and_grouped_edits_have_stable_order() {
        let text = "abcdef";
        let set = TextSelectionSet::new(
            text,
            vec![
                selection(text, 2, 4),
                selection(text, 2, 2),
                selection(text, 0, 2),
            ],
            1,
        )
        .unwrap();

        assert_eq!(set.selections().len(), 3);
        assert_eq!(
            set.selections()[0].range(),
            TextRange::new(text, 0, 2).unwrap()
        );
        assert_eq!(
            set.selections()[1].range(),
            TextRange::collapsed(TextPosition::from_utf8(text, 2).unwrap())
        );
        assert_eq!(
            set.selections()[2].range(),
            TextRange::new(text, 2, 4).unwrap()
        );
        assert_eq!(set.primary_index(), 1);
        // The non-empty edit at offset 2 is applied before the caret insert at
        // that same start, then the earlier adjacent range is applied.
        assert_eq!(set.edit_indices_descending(), vec![2, 1, 0]);
        set.validate(text).unwrap();
    }

    #[test]
    fn selection_set_deserialization_checks_structure_then_requires_text_validation() {
        let selection = |base, extent| {
            serde_json::json!({
                "base": base,
                "extent": extent,
                "affinity": "Downstream"
            })
        };

        let valid_adjacent = serde_json::json!({
            "selections": [selection(0, 2), selection(2, 4)],
            "primary": 0
        });
        let set = serde_json::from_value::<TextSelectionSet>(valid_adjacent).unwrap();
        set.validate("abcd").unwrap();

        let empty = serde_json::json!({ "selections": [], "primary": 0 });
        assert!(serde_json::from_value::<TextSelectionSet>(empty).is_err());
        let invalid_primary = serde_json::json!({
            "selections": [selection(0, 1)],
            "primary": 1
        });
        assert!(serde_json::from_value::<TextSelectionSet>(invalid_primary).is_err());
        let overlapping = serde_json::json!({
            "selections": [selection(0, 3), selection(2, 4)],
            "primary": 0
        });
        assert!(serde_json::from_value::<TextSelectionSet>(overlapping).is_err());
        let out_of_order = serde_json::json!({
            "selections": [selection(2, 4), selection(0, 2)],
            "primary": 0
        });
        assert!(serde_json::from_value::<TextSelectionSet>(out_of_order).is_err());

        let outside_text = serde_json::json!({
            "selections": [selection(0, 9)],
            "primary": 0
        });
        let set = serde_json::from_value::<TextSelectionSet>(outside_text).unwrap();
        assert!(matches!(
            set.validate("abcd"),
            Err(TextEditingFeatureError::Offset(_))
        ));

        let inside_grapheme = serde_json::json!({
            "selections": [selection(1, 1)],
            "primary": 0
        });
        let set = serde_json::from_value::<TextSelectionSet>(inside_grapheme).unwrap();
        assert_eq!(
            set.validate("a\u{301}b"),
            Err(TextEditingFeatureError::NotGraphemeBoundary { offset: 1 })
        );
    }

    #[test]
    fn selection_set_rejects_offsets_inside_a_grapheme_cluster() {
        let text = "a\u{301}b";
        let error = TextSelectionSet::new(text, vec![selection(text, 1, 1)], 0).unwrap_err();
        assert_eq!(
            error,
            TextEditingFeatureError::NotGraphemeBoundary { offset: 1 }
        );
    }

    #[test]
    fn fold_projection_preserves_source_and_maps_both_sides_of_placeholder() {
        let text = "fn run() {\n  work();\n}\nnext();";
        let hidden_start = text.find("  work").unwrap();
        let hidden_end = text.find("}\n").unwrap();
        let fold = TextFoldRange::new(
            "run-body",
            TextRange::new(text, hidden_start, hidden_end).unwrap(),
            " … ",
        );
        let projection = TextFoldProjection::new(text, &[fold]).unwrap();

        assert_eq!(projection.display_text(), "fn run() {\n … }\nnext();");
        assert_eq!(text, "fn run() {\n  work();\n}\nnext();");
        assert_eq!(
            projection
                .source_to_display(text, hidden_start, TextAffinity::Upstream)
                .unwrap(),
            TextFoldDisplayOffset::Display(
                TextPosition::from_utf8(projection.display_text(), hidden_start).unwrap()
            )
        );
        assert_eq!(
            projection
                .source_to_display(text, hidden_start + 2, TextAffinity::Upstream)
                .unwrap(),
            TextFoldDisplayOffset::Display(
                TextPosition::from_utf8(projection.display_text(), hidden_start,).unwrap()
            )
        );
        assert_eq!(
            projection
                .source_to_display(text, hidden_start + 2, TextAffinity::Downstream)
                .unwrap(),
            TextFoldDisplayOffset::Display(
                TextPosition::from_utf8(
                    projection.display_text(),
                    projection.display_text().find('}').unwrap(),
                )
                .unwrap()
            )
        );
        let placeholder_start = projection.display_text().find(" … ").unwrap();
        assert!(matches!(
            projection
                .display_to_source(text, placeholder_start + 1, TextAffinity::Upstream)
                .unwrap(),
            TextFoldDisplayOffset::Placeholder {
                fold_index: 0,
                source_position,
                source_range,
            } if source_position.utf8_offset() == hidden_start
                && source_range.start.utf8_offset() == hidden_start
                && source_range.end.utf8_offset() == hidden_end
        ));
        assert!(matches!(
            projection
                .display_to_source(text, placeholder_start + 1, TextAffinity::Downstream)
                .unwrap(),
            TextFoldDisplayOffset::Placeholder {
                source_position,
                ..
            } if source_position.utf8_offset() == hidden_end
        ));
        assert_eq!(
            projection
                .display_to_source(
                    text,
                    placeholder_start + " … ".len(),
                    TextAffinity::Downstream,
                )
                .unwrap(),
            TextFoldDisplayOffset::Source(TextPosition::from_utf8(text, hidden_end).unwrap())
        );
        assert_eq!(
            projection
                .display_to_source(text, placeholder_start, TextAffinity::Downstream)
                .unwrap(),
            TextFoldDisplayOffset::Source(TextPosition::from_utf8(text, hidden_start).unwrap())
        );
    }

    #[test]
    fn fold_projection_rejects_a_different_source_with_the_same_length() {
        let source = "abc def";
        let fold = TextFoldRange::new("middle", TextRange::new(source, 1, 6).unwrap(), "…");
        let projection = TextFoldProjection::new(source, &[fold]).unwrap();
        assert!(matches!(
            projection.source_to_display("xyz uvw", 2, TextAffinity::Downstream),
            Err(TextEditingFeatureError::OffsetOutsideProjection { .. })
        ));
        assert!(matches!(
            projection.display_to_source("xyz uvw", 1, TextAffinity::Downstream),
            Err(TextEditingFeatureError::OffsetOutsideProjection { .. })
        ));
        assert_eq!(projection.placeholder_display_range(0), Some(1..4));
    }

    #[test]
    fn projection_rejects_crossing_or_duplicate_fold_ranges() {
        let text = "one two three";
        let first = TextFoldRange::new("first", TextRange::new(text, 0, 7).unwrap(), "…");
        let overlapping = TextFoldRange::new("second", TextRange::new(text, 4, 13).unwrap(), "…");
        assert!(matches!(
            TextFoldProjection::new(text, &[first.clone(), overlapping]),
            Err(TextEditingFeatureError::CrossingFolds { .. })
        ));
        let expanded_crossing = TextFoldRange::new(
            "expanded-crossing",
            TextRange::new(text, 4, 13).unwrap(),
            "…",
        )
        .expanded();
        assert!(matches!(
            TextFoldProjection::new(text, &[first.clone(), expanded_crossing]),
            Err(TextEditingFeatureError::CrossingFolds { .. })
        ));
        let duplicate_id = TextFoldRange::new("first", TextRange::new(text, 8, 13).unwrap(), "…");
        assert!(matches!(
            TextFoldProjection::new(text, &[first, duplicate_id]),
            Err(TextEditingFeatureError::DuplicateFoldIdentifier { .. })
        ));
    }

    #[test]
    fn projection_uses_outermost_collapsed_fold_and_allows_nested_ranges() {
        let text = "abcdefghij";
        let outer = TextFoldRange::new("outer", TextRange::new(text, 1, 9).unwrap(), "OUT");
        let inner = TextFoldRange::new("inner", TextRange::new(text, 3, 6).unwrap(), "IN");

        let nested_collapsed =
            TextFoldProjection::new(text, &[outer.clone(), inner.clone()]).unwrap();
        assert_eq!(nested_collapsed.display_text(), "aOUTj");
        assert!(matches!(
            nested_collapsed
                .display_to_source(text, 2, TextAffinity::Downstream)
                .unwrap(),
            TextFoldDisplayOffset::Placeholder {
                fold_index: 0,
                source_position,
                ..
            } if source_position.utf8_offset() == 9
        ));

        let inner_only = TextFoldProjection::new(text, &[outer.expanded(), inner]).unwrap();
        assert_eq!(inner_only.display_text(), "abcINghij");
        assert!(matches!(
            inner_only
                .display_to_source(text, 4, TextAffinity::Upstream)
                .unwrap(),
            TextFoldDisplayOffset::Placeholder { fold_index: 1, .. }
        ));
    }

    #[test]
    fn projection_rejects_placeholder_edges_inside_a_display_grapheme() {
        let text = "abc";
        let fold = TextFoldRange::new("accent", TextRange::new(text, 1, 2).unwrap(), "\u{301}");
        assert!(matches!(
            TextFoldProjection::new(text, &[fold]),
            Err(TextEditingFeatureError::NotGraphemeBoundary { offset: 1 })
        ));
    }

    #[test]
    fn adjacent_folds_share_one_source_boundary_without_creating_positions() {
        let text = "abcdef";
        let first = TextFoldRange::new("first", TextRange::new(text, 1, 3).unwrap(), "XY");
        let second = TextFoldRange::new("second", TextRange::new(text, 3, 5).unwrap(), "Z");
        let projection = TextFoldProjection::new(text, &[first, second]).unwrap();

        assert_eq!(projection.display_text(), "aXYZf");
        assert_eq!(
            projection
                .source_to_display(text, 3, TextAffinity::Upstream)
                .unwrap(),
            TextFoldDisplayOffset::Display(
                TextPosition::from_utf8(projection.display_text(), 3,).unwrap()
            )
        );
        assert_eq!(
            projection
                .display_to_source(text, 3, TextAffinity::Downstream)
                .unwrap(),
            TextFoldDisplayOffset::Source(TextPosition::from_utf8(text, 3).unwrap())
        );
        assert!(matches!(
            projection
                .display_to_source(text, 2, TextAffinity::Upstream)
                .unwrap(),
            TextFoldDisplayOffset::Placeholder {
                fold_index: 0,
                source_position,
                ..
            } if source_position.utf8_offset() == 1
        ));
    }
}
