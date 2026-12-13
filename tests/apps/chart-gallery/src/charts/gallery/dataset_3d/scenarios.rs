//! The fixtures must differ in what is measured, not just in their headings.
use super::{beacon, cuboid, globe, height_field, line_through, segment_prism, terrain_scene};
use crate::style::{amber, blue, rgb, teal};
use fission::core::op::Color;
use fission::three_d::{Point3D, Primitive3D, Scene3D};

fn point(x: f32, y: f32, z: f32, scale: f32, color: Color) -> Primitive3D {
    Primitive3D::Sphere {
        center: Point3D::new(x * scale, y * scale, z * scale),
        radius: 0.125 * scale.max(0.5),
        color,
    }
}

fn group(scene: Scene3D, center: (f32, f32, f32), s: f32, color: Color) -> Scene3D {
    let (x, y, z) = center;
    (0..15).fold(scene, |scene, i| {
        let t = i as f32 * 2.4;
        scene.add_primitive(point(
            x + 0.48 * t.cos(),
            y + 0.46 * t.sin(),
            z + (i % 5) as f32 * 0.2 - 0.4,
            s,
            color,
        ))
    })
}

pub(crate) fn clusters(s: f32) -> Scene3D {
    let left = group(Scene3D::new(), (-1.25, 0.6, 0.4), s, blue());
    group(left, (1.2, -0.5, -0.6), s, teal())
}

pub(crate) fn outliers(s: f32) -> Scene3D {
    group(Scene3D::new(), (0., 0., 0.), s, teal())
        .add_primitive(point(-1.6, -1.3, 1.0, s, amber()))
        .add_primitive(point(1.7, 1.5, -0.5, s, amber()))
}

pub(crate) fn capacity(s: f32) -> Scene3D {
    // Used and free capacity of four sites. Each pair totals 100%.
    let mut scene = Scene3D::new();
    for (i, used) in [0.23, 0.92, 0.59, 0.76].into_iter().enumerate() {
        let x = i as f32 * 1.15 - 1.725;
        let mut y = -1.35;
        for (fraction, color) in [
            (used, if used > 0.85 { amber() } else { teal() }),
            (1.0 - used, rgb(145, 167, 197)),
        ] {
            let height = 2.7 * s * fraction;
            scene = scene.add_primitive(cuboid(
                Point3D::new(x, y + height / 2., 0.),
                0.68,
                height,
                0.7,
                color,
            ));
            y += height;
        }
    }
    scene
}

// Coordinates belong to the sensor, not its index among *available* samples.
fn sensors(readings: [[Option<u8>; 3]; 3], s: f32) -> Scene3D {
    let mut scene = Scene3D::new();
    for (row, cells) in readings.into_iter().enumerate() {
        for (col, cell) in cells.into_iter().enumerate() {
            let Some(percent) = cell else { continue };
            let height = f32::from(percent) * 0.035 * s;
            let color = if percent >= 85 { amber() } else { teal() };
            scene = scene.add_primitive(cuboid(
                Point3D::new(
                    (col as f32 - 1.) * 1.4,
                    height / 2. - 1.2,
                    (row as f32 - 1.) * 1.4,
                ),
                0.66,
                height,
                0.66,
                color,
            ));
        }
    }
    scene
}

pub(crate) fn grid_with_gaps(s: f32) -> Scene3D {
    sensors(
        [
            [Some(84), Some(91), Some(64)],
            [None, Some(40), None],
            [Some(53), None, Some(32)],
        ],
        s,
    )
}

pub(crate) fn monitoring_grid(s: f32) -> Scene3D {
    sensors(
        [
            [Some(91), Some(87), Some(63)],
            [Some(38), Some(60), Some(55)],
            [Some(29), Some(42), Some(22)],
        ],
        s,
    )
}

pub(crate) fn trajectory(s: f32) -> Scene3D {
    let points = (0..=14)
        .map(|i| {
            let t = i as f32 / 7.0 - 1.0;
            Point3D::new(1.8 * t, (1.15 - 2.2 * t * t) * s, -0.8 * t)
        })
        .collect();
    line_through(points, s)
}

pub(crate) fn response(s: f32) -> Scene3D {
    height_field(|x, z| (2.1 * (-(x * x + z * z)).exp() - 0.6) * s)
}

pub(crate) fn risk(s: f32) -> Scene3D {
    // Measurements above the terrain show the three high-risk sites.
    let mut scene = terrain_scene(s);
    for (x, y, z) in [(0.8, 1.3, 1.1), (-0.6, 1.15, 0.2), (-1.6, 0.86, 1.4)] {
        scene = scene.add_primitive(point(x, y * s, z, 1.0, amber()));
    }
    scene
}

pub(crate) fn coverage(s: f32) -> Scene3D {
    let mut scene = globe(s);
    for lat in [-12., 3., 18., 33., 48., 63.] {
        for lon in [-3., 13., 29., 45., 61., 77.] {
            if lat > 0. || lon < 61. {
                scene = scene.add_primitive(beacon(s, lat, lon, 0.097, amber()));
            }
        }
    }
    scene
}

pub(crate) fn topology(s: f32) -> Scene3D {
    // A hub with six spokes instead of the cross-connected graph.
    let center = Point3D::new(0., 0., 0.);
    let mut scene = Scene3D::new().add_primitive(Primitive3D::Sphere {
        center: center.clone(),
        radius: 0.44,
        color: amber(),
    });
    for i in 0..6 {
        let t = i as f32 * std::f32::consts::TAU / 6.0;
        let edge = Point3D::new(1.7 * s * t.cos(), 1.7 * s * t.sin(), 0.55 * (t * 2.0).cos());
        scene = scene
            .add_primitive(segment_prism(center.clone(), edge.clone(), 0.046, amber()))
            .add_primitive(Primitive3D::Sphere {
                center: edge,
                radius: 0.23,
                color: teal(),
            });
    }
    scene
}

pub(crate) fn volume(s: f32) -> Scene3D {
    let mut scene = Scene3D::new();
    for x in -2..=2 {
        for z in -2..=2 {
            for y in -2..=2 {
                let d = x * x + y * y + z * z;
                let color = if d < 3 {
                    amber()
                } else if d < 8 {
                    teal()
                } else {
                    blue()
                };
                scene = scene.add_primitive(point(x as f32, y as f32, z as f32, s * 0.68, color));
            }
        }
    }
    scene
}

pub(crate) fn network(s: f32) -> Scene3D {
    // Two access switches and their clients joined by one backbone link.
    let devices = [
        (-1.0, 0.3, 0.0, 0.36),
        (1.0, 0.3, 0.0, 0.36),
        (-1.6, -0.5, 1.0, 0.23),
        (-1.7, 0.9, -1.0, 0.23),
        (1.65, -0.6, 1.0, 0.23),
        (1.6, 0.85, -1.0, 0.23),
    ];
    super::graph(s, &devices, &[(0, 1), (0, 2), (0, 3), (1, 4), (1, 5)])
}

pub(crate) fn survey_patch(s: f32) -> Scene3D {
    // A survey with an unsampled corner. Include only measured triangles;
    // a regular grid would invent data between the last two stations.
    let vertices = [
        (-2.0, -0.6, -1.6),
        (0.25, 0.4, -1.65),
        (2.0, 0.25, -1.1),
        (-1.85, 0.3, 0.0),
        (-0.1, 1.25, 0.2),
        (2.0, 0.1, 0.55),
        (-1.6, -0.9, 1.5),
        (0.0, -0.55, 1.8),
    ]
    .map(|(x, y, z)| Point3D::new(x, y * s, z))
    .to_vec();
    Scene3D::new().add_primitive(Primitive3D::Mesh {
        vertices,
        indices: vec![0, 3, 1, 1, 3, 4, 1, 4, 2, 2, 4, 5, 3, 6, 4, 4, 6, 7],
        color: teal(),
    })
}

pub(crate) fn radial_wave(s: f32) -> Scene3D {
    height_field(|x, z| (4.8 * x.hypot(z)).cos() * 0.45 * s)
}

pub(crate) fn ridge(s: f32) -> Scene3D {
    height_field(|x, z| (1.5 * (-(x - 0.55 * z).powi(2)).exp() - 0.6) * s)
}

pub(crate) fn sensor_field(s: f32) -> Scene3D {
    let reading = |x: f32, z: f32| (0.24 * x * z + 0.18 * x) * s;
    let mut scene = height_field(reading);
    for x in [-1.6, 0., 1.6] {
        for z in [-1.6, 0., 1.6] {
            scene = scene.add_primitive(point(x, reading(x, z), z, 1.0, amber()));
        }
    }
    scene
}
