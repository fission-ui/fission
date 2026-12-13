use super::*;
use fission::charts::{ChartBrushType, Series};

fn chart(slug: &str) -> Chart {
    let entry = find_chart(slug).unwrap();
    chart_for_kind(entry.kind, entry.title, entry.seed, 1.0)
}

#[test]
fn the_catalogue_exercises_the_named_features() {
    assert_eq!(rolling_average(&[3., 9., 6., 12.]), [3., 6., 6., 9.]);
    let line = chart("line-rolling-average");
    let [Series::Line(raw), Series::Line(average)] = line.series.as_slice() else {
        panic!("expected source and rolling series")
    };
    assert_eq!(average.data, rolling_average(&raw.data));
    assert_ne!(raw.data, average.data);
    let donut = chart("pie-two-level");
    let [Series::Pie(parent), Series::Pie(children)] = donut.series.as_slice() else {
        panic!("expected two rings")
    };
    assert!(parent.inner_radius > 0.0 && parent.inner_radius < children.inner_radius);
    assert_eq!(
        parent.data[0].1,
        children.data[..3].iter().map(|(_, v)| v).sum::<f32>()
    );
    assert!(matches!(
        chart("analytics-treemap-features").series.as_slice(),
        [Series::Treemap(_)]
    ));
    let short = chart("component-data-zoom-short").data_zoom.unwrap();
    let long = chart("component-data-zoom-long").data_zoom.unwrap();
    assert!(short.end_percent - short.start_percent < long.end_percent - long.start_percent);
    assert_eq!(
        chart("component-brush-horizontal")
            .interaction
            .brush
            .unwrap()
            .brush_type,
        ChartBrushType::Horizontal
    );
    assert_eq!(
        chart("interaction-tooltip-axis").tooltip.unwrap().trigger,
        "axis"
    );
    assert_eq!(
        chart("interaction-tooltip-item").tooltip.unwrap().trigger,
        "item"
    );
    let count = |slug| {
        let entry = find_chart(slug).unwrap();
        scene_for_kind(entry.kind, entry.seed, 1.0)
            .unwrap()
            .primitives
            .len()
    };
    assert!(count("point-cloud-dense") > count("point-cloud-sparse"));
}

fn sample(slug: &str) -> Scene3D {
    let entry = find_chart(slug).unwrap();
    scene_for_kind(entry.kind, 0, 1.0).expect("3D catalogue entry")
}

#[test]
fn the_same_scale_cannot_disguise_a_repeated_scatter_or_path() {
    use fission::three_d::Primitive3D;

    let points = |slug| {
        sample(slug)
            .primitives
            .into_iter()
            .filter_map(|p| match p {
                Primitive3D::Sphere { center, .. } => Some(center),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    for (clusters, outliers, line, spiral) in [
        (
            "scatter3d-cluster",
            "scatter3d-outliers",
            "line3d-trajectory",
            "line3d-spiral",
        ),
        (
            "scene3d-scatter-clusters",
            "scene3d-scatter-outliers",
            "scene3d-line-path",
            "scene3d-line-spiral",
        ),
    ] {
        let groups = points(clusters);
        let anomalies = points(outliers);
        assert!(groups.iter().filter(|p| p.x < -0.7).count() >= 10);
        assert!(groups.iter().filter(|p| p.x > 0.7).count() >= 10);
        assert!(anomalies.iter().filter(|p| p.x.abs() < 0.5).count() >= 10);
        assert_eq!(anomalies.iter().filter(|p| p.x.abs() > 1.5).count(), 2);

        let arc = points(line);
        assert!(arc.len() >= 3 && arc.windows(2).all(|p| p[0].x < p[1].x));
        let helix = points(spiral);
        assert!(helix.windows(2).any(|p| p[0].x > p[1].x));
        assert!(helix.windows(2).any(|p| p[0].x < p[1].x));
    }
    assert!(points("globe-coverage").len() > points("globe-markers").len());
    assert_eq!(points("graph3d-topology").len(), 7);
}

#[test]
fn unavailable_measurements_do_not_shift_bars_or_create_a_segment() {
    use fission::three_d::Primitive3D;
    let interrupted = dataset_3d::line3d_scene(1.0);
    let mut segments = 0;
    for primitive in &interrupted.primitives {
        if let Primitive3D::Mesh { vertices, .. } = primitive {
            assert!(
                vertices.iter().all(|v| v.x < 0.) || vertices.iter().all(|v| v.x > 0.),
                "invented a segment across the gap"
            );
            segments += 1;
        }
    }
    assert_eq!(segments, 10, "two runs of six readings");
    assert_eq!(interrupted.primitives.len() - segments, 12);
    let grid = sample("scene3d-bar-grid");
    let mut sites = Vec::new();
    for primitive in grid.primitives {
        let Primitive3D::Mesh { vertices, .. } = primitive else {
            panic!("a grid reading should be a cuboid")
        };
        let centre = |f: fn(&fission::three_d::Point3D) -> f32| {
            (vertices.iter().map(f).sum::<f32>() / vertices.len() as f32 / 1.4).round() as i32
        };
        sites.push((centre(|v| v.x), centre(|v| v.z)));
    }
    sites.sort();
    assert_eq!(sites, [(-1, -1), (-1, 1), (0, -1), (0, 0), (1, -1), (1, 1)]);
    assert_eq!(sample("monitoring-3d-grid").primitives.len(), 9);
}

#[test]
fn funnels_follow_one_cohort_through_the_right_process() {
    for (slug, first, last) in [
        ("funnel-recruiting", "Applied", "Accepted"),
        ("funnel-support-resolution", "Opened", "Confirmed"),
        ("funnel-conversion", "Started", "Placed order"),
        ("analytics-conversion-funnel", "Entry", "Purchased"),
        ("funnel-activation", "Signed up", "Shared a project"),
        ("dynamic-funnel-activation", "Signed up", "Published"),
        ("dynamic-funnel-sales", "Enquiries", "Sale"),
    ] {
        let entry = find_chart(slug).unwrap();
        let data = |sample| {
            let chart = chart_for_kind(entry.kind, entry.title, sample, 1.0);
            let [Series::Funnel(report)] = chart.series.as_slice() else {
                panic!("{slug}")
            };
            report.data.clone()
        };
        let original = data(entry.seed);
        assert_eq!(original.first().unwrap().0, first);
        assert_eq!(original.last().unwrap().0, last);
        assert!(original.windows(2).all(|pair| pair[0].1 >= pair[1].1));
        if slug.starts_with("dynamic-") {
            assert!(entry.live());
            let next = data(entry.seed + 1);
            let through = original.len() - 1;
            assert_eq!(next[..through], original[..through]);
            assert!(next[through].1 > original[through].1);
        }
    }
}

#[test]
fn the_survey_mesh_leaves_a_missing_corner_and_the_field_overlays_readings() {
    use fission::three_d::Primitive3D;
    let patch = sample("mesh-surface");
    let [Primitive3D::Mesh {
        vertices, indices, ..
    }] = patch.primitives.as_slice()
    else {
        panic!("expected a survey mesh")
    };
    assert_eq!((vertices.len(), indices.len()), (8, 18));
    assert!(indices
        .chunks_exact(3)
        .all(|t| !t.contains(&5) || !t.contains(&7)));
    let count_spheres = |slug| {
        sample(slug)
            .primitives
            .into_iter()
            .filter(|p| matches!(p, Primitive3D::Sphere { .. }))
            .count()
    };
    assert_eq!(count_spheres("scene3d-mesh-field"), 9);
    assert_eq!(count_spheres("scene3d-network"), 6);
}
