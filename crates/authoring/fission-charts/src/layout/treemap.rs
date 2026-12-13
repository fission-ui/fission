use crate::series::treemap::TreemapNode;
use fission_layout::LayoutRect;

pub struct TreemapLayout;

impl TreemapLayout {
    pub fn squarify(nodes: &[TreemapNode], rect: LayoutRect) -> Vec<(TreemapNode, LayoutRect)> {
        if ![rect.x(), rect.y(), rect.width(), rect.height()]
            .iter()
            .all(|n| n.is_finite())
            || rect.width() <= 0.0
            || rect.height() <= 0.0
        {
            return Vec::new();
        }
        let weighted: Vec<_> = nodes
            .iter()
            .map(|node| (node, f64::from(node.weight())))
            .filter(|(_, weight)| *weight > 0.0)
            .collect();
        let mut remaining: f64 = weighted.iter().map(|(_, weight)| weight).sum();
        let mut result = Vec::with_capacity(weighted.len());
        let (mut x, mut y, mut w, mut h) = (rect.x(), rect.y(), rect.width(), rect.height());
        for (node, weight) in weighted {
            if w <= 0.0 || h <= 0.0 || remaining <= 0.0 {
                break;
            }
            let fraction = (weight / remaining).min(1.0);
            let tile = if w > h {
                let width = (f64::from(w) * fraction) as f32;
                let tile = LayoutRect::new(x, y, width, h);
                x += width;
                w -= width;
                tile
            } else {
                let height = (f64::from(h) * fraction) as f32;
                let tile = LayoutRect::new(x, y, w, height);
                y += height;
                h -= height;
                tile
            };
            remaining -= weight;
            if tile.width() > 0.0 && tile.height() > 0.0 {
                result.push((node.clone(), tile));
            }
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_total_groups_share_the_plot_by_descendant_weight() {
        let leaf = |value| TreemapNode {
            name: "Item".into(),
            value,
            children: vec![],
        };
        let group = |children| TreemapNode {
            name: "Group".into(),
            value: 0.0,
            children,
        };
        let nodes = [
            group(vec![leaf(1.0), group(vec![leaf(2.0), leaf(f32::NAN)])]),
            leaf(-1.0),
            leaf(f32::INFINITY),
            leaf(0.0),
            group(vec![leaf(1.0)]),
        ];
        let layout = TreemapLayout::squarify(&nodes, LayoutRect::new(8.0, 16.0, 200.0, 100.0));
        assert_eq!(layout.len(), 2);
        assert_eq!(layout[0].1.width(), 150.0);
        assert_eq!(layout[1].1.x(), 158.0);
        assert_eq!(layout[1].1.height(), 100.0);
        assert_eq!(layout[1].1.width(), 50.0);
        assert!(TreemapLayout::squarify(&nodes, LayoutRect::new(0.0, 0.0, 0.0, 100.0)).is_empty());
    }

    #[test]
    fn test_treemap_squarify() {
        let nodes = vec![
            TreemapNode {
                name: "A".into(),
                value: 60.0,
                children: vec![],
            },
            TreemapNode {
                name: "B".into(),
                value: 40.0,
                children: vec![],
            },
        ];
        let rect = LayoutRect::new(0.0, 0.0, 100.0, 100.0);
        let layout = TreemapLayout::squarify(&nodes, rect);

        assert_eq!(layout.len(), 2);
        assert_eq!(layout[0].1.width(), 100.0);
        assert_eq!(layout[0].1.height(), 60.0);
    }
}
