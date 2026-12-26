use super::{
    property_case::{DEMO_HEIGHT, DEMO_WIDTH},
    PropertyCase,
};
use crate::state::AnimationGalleryState;
use crate::style;
use crate::widgets::common::{policy_allows_motion, preview_active};
use fission::motion::{Motion, MotionPropertyId, MotionValue};
use fission::prelude::*;

const PREVIEW_HEIGHT: f32 = 220.0;

fission_component! {
    pub(super) PropertyPreview<AnimationGalleryState> {
        property: PropertyCase,
    }

    view(preview, state, cx) {
        let tokens = &cx.view.env().theme.tokens;
    } => Container(
        if preview_active(state) && policy_allows_motion(state) {
            Motion(
                id: WidgetId::explicit(preview.property.id),
                tracks: preview.property.tracks(),
                clip_to_bounds: preview.property.track.property == MotionPropertyId::Height,
                child: PropertyDemo(preview.property.clone()),
            )
        } else {
            PropertyDemo(preview.property.clone())
        },
    )
        .height(PREVIEW_HEIGHT)
        .padding_all(tokens.spacing.xxl)
        .border(style::border(), 1.0)
        .border_radius(tokens.radii.xl)
        .bg(style::surface_sunken())
}

fission_component! {
    PropertyDemo<AnimationGalleryState> {
        property: PropertyCase,
    }

    view(demo, state, cx) {
        let tokens = &cx.view.env().theme.tokens;
        // The compositor owns transforms and opacity. Layout and paint
        // properties belong to the widget that actually draws the sample.
        let property = &demo.property.track.property;
        let mut width = DEMO_WIDTH;
        let mut height = DEMO_HEIGHT;
        let mut fill = demo.property.color;
        let mut border = fill;
        let mut radius = tokens.radii.xl;
        if preview_active(state) && policy_allows_motion(state) {
            let id = WidgetId::explicit(demo.property.id);
            if demo.property.id == "property.size" {
                width = cx
                    .view
                    .motion_scalar(id, MotionPropertyId::Width)
                    .max(DEMO_WIDTH / 2.0);
            }
            match (property, cx.view.motion_value(id, property.clone())) {
                (MotionPropertyId::Height, MotionValue::Px(v)) => height = v.max(0.0),
                (MotionPropertyId::BackgroundColor, MotionValue::Color(c)) => fill = c,
                (MotionPropertyId::BorderColor, MotionValue::Color(c)) => border = c,
                (MotionPropertyId::CornerRadius, MotionValue::Px(v)) => radius = v,
                _ => {}
            }
        }
        let stroke = if *property == MotionPropertyId::BorderColor {
            tokens.spacing.xs
        } else {
            0.0
        };
    } => Container(
        Text(demo.property.demo_label)
            .size(tokens.typography.body_large_size)
            .color(style::on_primary()),
    )
        .width(width)
        .height(height)
        .padding_all(tokens.spacing.xl)
        .border_radius(radius)
        .border(border, stroke)
        .bg(fill)
}
