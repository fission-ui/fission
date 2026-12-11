use fission_ir::op::TextDirection;
use fission_layout::{ParagraphCluster, ResolvedParagraphLayout};

pub(super) fn paragraph_character_geometry(
    paragraph: &ResolvedParagraphLayout,
    text: &str,
    declared_direction: TextDirection,
) -> (Vec<f32>, Vec<f32>) {
    let clusters = &paragraph.clusters;
    let base_rtl = match declared_direction {
        TextDirection::Rtl => true,
        TextDirection::Ltr => false,
        TextDirection::Auto => clusters
            .iter()
            .find(|cluster| cluster.end_index > cluster.start_index)
            .is_some_and(|cluster| cluster.is_rtl),
    };

    // The shaper gives clusters in visual order. A logical-order walk serves
    // disjoint ranges without rescanning all clusters for each scalar. If
    // ranges overlap, keep the first matching cluster in original order.
    let valid_cluster = |cluster: &ParagraphCluster| {
        cluster.start_index < cluster.end_index
            && text.is_char_boundary(cluster.start_index)
            && text.is_char_boundary(cluster.end_index)
    };
    let mut logical_order = clusters
        .iter()
        .enumerate()
        .filter_map(|(index, cluster)| valid_cluster(cluster).then_some(index))
        .collect::<Vec<_>>();
    if !logical_order.is_sorted_by_key(|&index| clusters[index].start_index) {
        logical_order.sort_unstable_by_key(|&index| clusters[index].start_index);
    }
    let disjoint = logical_order
        .windows(2)
        .all(|pair| clusters[pair[0]].end_index <= clusters[pair[1]].start_index);

    let scalar_count = text.chars().count();
    let mut positions = Vec::with_capacity(scalar_count);
    let mut widths = Vec::with_capacity(scalar_count);
    let mut logical_cursor = 0;
    let mut previous_cluster = None;
    let mut width = 0.0;
    let mut ordinal = 0;
    for (byte_index, _) in text.char_indices() {
        let index = if disjoint {
            while logical_order
                .get(logical_cursor)
                .is_some_and(|&index| clusters[index].end_index <= byte_index)
            {
                logical_cursor += 1;
            }
            logical_order
                .get(logical_cursor)
                .copied()
                .filter(|&index| clusters[index].start_index <= byte_index)
        } else {
            clusters.iter().position(|cluster| {
                cluster.start_index <= byte_index
                    && cluster.end_index > byte_index
                    && valid_cluster(cluster)
            })
        };
        let (left, advance) = if let Some(index) = index {
            let cluster = &clusters[index];
            if previous_cluster == Some(index) {
                ordinal += 1;
            } else {
                width = cluster.rect.width()
                    / text[cluster.start_index..cluster.end_index].chars().count() as f32;
                ordinal = text[cluster.start_index..byte_index].chars().count();
            }
            let left = if cluster.is_rtl {
                cluster.rect.right() - (ordinal as f32 + 1.0) * width
            } else {
                cluster.rect.x() + ordinal as f32 * width
            };
            (left, width)
        } else {
            let x = paragraph
                .caret(byte_index, false)
                .map(|caret| caret.position.x)
                .unwrap_or(0.0);
            (x, 0.0)
        };
        previous_cluster = index;
        positions.push(if base_rtl {
            paragraph.size.width - left - advance
        } else {
            left
        });
        widths.push(advance);
    }
    (positions, widths)
}

#[cfg(test)]
mod tests {
    use super::*;
    use fission_layout::{LayoutPoint, LayoutRect, LayoutSize, ParagraphCaretStop};

    fn cluster(
        start_index: usize,
        end_index: usize,
        x: f32,
        width: f32,
        is_rtl: bool,
    ) -> ParagraphCluster {
        ParagraphCluster {
            start_index,
            end_index,
            line_index: 0,
            rect: LayoutRect::new(x, 0.0, width, 16.0),
            is_rtl,
        }
    }

    #[test]
    fn logical_walk_keeps_visual_rtl_positions_and_falls_back_to_caret_for_gaps() {
        let mut paragraph = ResolvedParagraphLayout::empty(Some(100.0));
        paragraph.size = LayoutSize::new(100.0, 16.0);
        paragraph.clusters = vec![
            cluster(1, 7, 40.0, 20.0, true),
            cluster(0, 1, 2.0, 5.0, false),
        ];
        paragraph.caret_stops.push(ParagraphCaretStop {
            index: 7,
            upstream: false,
            position: LayoutPoint::new(70.0, 0.0),
            height: 16.0,
        });

        assert_eq!(
            paragraph_character_geometry(&paragraph, "aé🙂z", TextDirection::Ltr),
            (vec![2.0, 50.0, 40.0, 70.0], vec![5.0, 10.0, 10.0, 0.0])
        );
        assert_eq!(
            paragraph_character_geometry(&paragraph, "aé🙂z", TextDirection::Auto),
            (vec![93.0, 40.0, 50.0, 30.0], vec![5.0, 10.0, 10.0, 0.0])
        );
    }

    #[test]
    fn overlapping_clusters_keep_the_first_match_in_visual_order() {
        let mut paragraph = ResolvedParagraphLayout::empty(None);
        paragraph.clusters = vec![
            cluster(1, 2, 8.0, 15.0, false),
            cluster(0, 3, 20.0, 30.0, false),
            cluster(1, 2, 90.0, 2.0, false),
        ];

        assert_eq!(
            paragraph_character_geometry(&paragraph, "abc", TextDirection::Ltr),
            (vec![20.0, 8.0, 40.0], vec![10.0, 15.0, 10.0])
        );
    }
}
