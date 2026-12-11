//! Sizing for one flex line. Placement and line membership stay with layout.

use crate::{resolve_box_style, BoxConstraints, LayoutInputNode, LayoutSize};
use fission_ir::{LayoutDirection, LayoutOp};

#[derive(Clone, Copy, Default)]
pub(super) struct AxisLimits {
    pub minimum: Option<f32>,
    pub maximum: Option<f32>,
    pub preferred: Option<f32>,
}

impl AxisLimits {
    pub(super) fn clamp(self, size: f32) -> f32 {
        let minimum = self.minimum.unwrap_or(0.0);
        let maximum = self.maximum.unwrap_or(f32::INFINITY).max(minimum);
        size.clamp(minimum, maximum)
    }
}

/// Read declared scalar bounds in the containing box, not in the child's
/// already allocated slot. A percent cap must not be resolved twice against a
/// progressively smaller flex allocation.
pub(super) fn axis_limits(
    node: &LayoutInputNode,
    horizontal: bool,
    containing: BoxConstraints,
    viewport: LayoutSize,
    direction: LayoutDirection,
) -> AxisLimits {
    let resolved;
    let op = if let LayoutOp::StyledBox { style, .. } = &node.op {
        resolved = resolve_box_style(style, containing, viewport, direction);
        &resolved
    } else {
        &node.op
    };
    let (preferred, minimum, maximum) = match op {
        LayoutOp::Box {
            width,
            height,
            min_width,
            max_width,
            min_height,
            max_height,
            ..
        }
        | LayoutOp::Scroll {
            width,
            height,
            min_width,
            max_width,
            min_height,
            max_height,
            ..
        } => {
            if horizontal {
                (*width, *min_width, *max_width)
            } else {
                (*height, *min_height, *max_height)
            }
        }
        _ => return AxisLimits::default(),
    };
    let extent = |value: Option<f32>| value.filter(|v| v.is_finite()).map(|v| v.max(0.0));
    let minimum = extent(minimum);
    AxisLimits {
        minimum,
        maximum: extent(maximum).map(|value| value.max(minimum.unwrap_or(0.0))),
        preferred: extent(preferred),
    }
}

pub(super) fn axis_extent(size: LayoutSize, horizontal: bool) -> f32 {
    if horizontal {
        size.width
    } else {
        size.height
    }
}

pub(super) fn tight_axis(
    mut constraints: BoxConstraints,
    horizontal: bool,
    size: f32,
) -> BoxConstraints {
    if horizontal {
        constraints.min_w = size;
        constraints.max_w = size;
    } else {
        constraints.min_h = size;
        constraints.max_h = size;
    }
    constraints
}

pub(super) fn can_grow(weight: f32) -> bool {
    weight.is_finite() && weight > 0.0
}

pub(super) struct GrowShare {
    weight: f64,
    floor: f64,
    cap: f64,
    assigned: f64,
    frozen: bool,
}

impl GrowShare {
    pub(super) fn new(weight: f32, limits: AxisLimits) -> Self {
        debug_assert!(can_grow(weight));
        Self {
            weight: weight.into(),
            floor: limits.minimum.unwrap_or(0.0).into(),
            cap: limits.maximum.unwrap_or(f32::INFINITY).into(),
            assigned: 0.0,
            frozen: false,
        }
    }

    pub(super) fn extent(&self) -> f32 {
        self.assigned as f32
    }
}

/// Flex growers share space from a zero basis. Freeze only the limits causing
/// the net over/under-allocation, then give remaining siblings their share.
/// A floor that would not bind must not bias the proportions.
pub(super) fn distribute_growth(shares: &mut [GrowShare], available: f32) {
    let mut budget = f64::from(available.max(0.0));
    loop {
        let total_weight: f64 = shares
            .iter()
            .filter(|share| !share.frozen)
            .map(|share| share.weight)
            .sum();
        if total_weight == 0.0 {
            return;
        }

        let scale = budget.max(0.0) / total_weight;
        let mut violation = 0.0;
        for share in shares.iter_mut().filter(|share| !share.frozen) {
            let ideal = share.weight * scale;
            share.assigned = ideal.clamp(share.floor, share.cap);
            violation += share.assigned - ideal;
        }
        if violation == 0.0 {
            return;
        }

        let mut froze = false;
        for share in shares.iter_mut().filter(|share| !share.frozen) {
            let ideal = share.weight * scale;
            if (violation > 0.0 && ideal < share.floor) || (violation < 0.0 && ideal > share.cap) {
                share.frozen = true;
                budget -= share.assigned;
                froze = true;
            }
        }
        if !froze {
            return;
        }
    }
}

/// Shrink by scaled basis, stopping at each item's floor and redistributing
/// any deficit it can't absorb. Entries are (extent, scaled weight, floor).
pub(super) fn distribute_shrink(targets: &mut [(f32, f32, f32)], mut overflow: f32) {
    while overflow > f32::EPSILON {
        let total_weight: f32 = targets
            .iter()
            .filter(|(target, weight, floor)| *weight > 0.0 && *target > *floor)
            .map(|(_, weight, _)| *weight)
            .sum();
        if total_weight <= f32::EPSILON || !total_weight.is_finite() {
            break;
        }

        let mut reduced = 0.0;
        for (target, weight, floor) in targets.iter_mut() {
            if *weight <= 0.0 || *target <= *floor {
                continue;
            }
            let share = overflow * (*weight / total_weight);
            let amount = share.min(*target - *floor);
            *target -= amount;
            reduced += amount;
        }
        if reduced <= f32::EPSILON {
            break;
        }
        overflow = (overflow - reduced).max(0.0);
    }
}
