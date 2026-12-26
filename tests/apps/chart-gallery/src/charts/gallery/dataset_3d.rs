use super::GalleryBuildExt;
use crate::state::GalleryState;
use fission::charts::{Axis, BarSeries, Chart, DataValue, Dataset, Encode, Legend, LineSeries};
use fission::core::op::Color;
use fission::core::ViewHandle;
use fission::prelude::*;
use fission::three_d::{Point3D, Primitive3D, Scene3D};

pub(super) mod scenarios;

fission_component! {
    pub(super) Dataset3dChart<GalleryState> {
        chart: usize,
        scale: f32,
    }

    view(selection, _state, cx) {} => (|| -> Widget {
        let chart = selection.chart;
        let s = selection.scale;

        match chart {
            0 => dataset_demo(cx.view, s).in_gallery().into(),
            1 => scene3d_demo().in_gallery().into(),
            2 => bar3d_scene(s).in_gallery().into(),
            3 => scatter3d_scene(s).in_gallery().into(),
            4 => surface3d_scene(s).in_gallery().into(),
            5 => line3d_scene(s).in_gallery().into(),
            6 => point_cloud_scene(s).in_gallery().into(),
            7 => globe_scene(s).in_gallery().into(),
            8 => graph3d_scene(s).in_gallery().into(),
            9 => terrain_scene(s).in_gallery().into(),
            _ => unreachable!("chart catalog and 3D/dataset builder are out of sync"),
        }
    })()
}

pub(crate) fn dataset_demo(view: ViewHandle<GalleryState>, s: f32) -> Chart {
    Chart::new()
        .title("Dataset Engine: Encoded Line & Bar")
        .dataset(
            Dataset::new()
                .dimensions(vec![
                    "product".into(),
                    "2015".into(),
                    "2016".into(),
                    "2017".into(),
                ])
                .source(vec![
                    vec![
                        DataValue::String("Matcha Latte".into()),
                        DataValue::Number(43.3 * s),
                        DataValue::Number(85.8 * s),
                        DataValue::Number(93.7 * s),
                    ],
                    vec![
                        DataValue::String("Milk Tea".into()),
                        DataValue::Number(83.1 * s),
                        DataValue::Number(73.4 * s),
                        DataValue::Number(55.1 * s),
                    ],
                    vec![
                        DataValue::String("Cheese Cocoa".into()),
                        DataValue::Number(86.4 * s),
                        DataValue::Number(65.2 * s),
                        DataValue::Number(82.5 * s),
                    ],
                    vec![
                        DataValue::String("Walnut Brownie".into()),
                        DataValue::Number(72.4 * s),
                        DataValue::Number(53.9 * s),
                        DataValue::Number(39.1 * s),
                    ],
                ]),
        )
        .x_axis(Axis::category(vec![
            "Matcha Latte",
            "Milk Tea",
            "Cheese Cocoa",
            "Walnut Brownie",
        ]))
        .y_axis(Axis::value())
        .legend(Legend::top_right())
        .series(vec![
            BarSeries::new("2015")
                .encode(Encode::new().x("product").y("2015"))
                .color(Color {
                    r: 84,
                    g: 112,
                    b: 198,
                    a: 255,
                })
                .into(),
            BarSeries::new("2016")
                .encode(Encode::new().x("product").y("2016"))
                .color(Color {
                    r: 145,
                    g: 204,
                    b: 117,
                    a: 255,
                })
                .into(),
            LineSeries::new("2017")
                .encode(Encode::new().x("product").y("2017"))
                .color(Color {
                    r: 250,
                    g: 204,
                    b: 20,
                    a: 255,
                })
                .smooth(view.state().smooth)
                .into(),
        ])
}

pub(crate) fn scene3d_demo() -> Scene3D {
    Scene3D::new()
        .add_primitive(Primitive3D::Cube {
            center: Point3D::new(-1.0, 0.0, 0.0),
            size: 1.8,
            color: Color::RED,
        })
        .add_primitive(Primitive3D::Sphere {
            center: Point3D::new(1.2, 0.15, 0.0),
            radius: 0.9,
            color: Color::BLUE,
        })
}

pub(crate) fn bar3d_scene(s: f32) -> Scene3D {
    let values = [1.0, 2.4, 1.8, 3.2, 2.8, 1.4, 2.2, 3.6, 2.0];
    values
        .iter()
        .enumerate()
        .fold(Scene3D::new(), |scene, (idx, value)| {
            let col = (idx % 3) as f32;
            let row = (idx / 3) as f32;
            let height = value * s;
            scene.add_primitive(cuboid(
                Point3D::new(col * 1.35 - 1.35, height / 2.0 - 1.2, row * 1.35 - 1.35),
                0.52,
                height.max(0.25),
                0.52,
                Color {
                    r: 84,
                    g: 112,
                    b: 198,
                    a: 255,
                },
            ))
        })
}

pub(crate) fn scatter3d_scene(s: f32) -> Scene3D {
    let points = [
        (-1.8, -0.4, -1.4, 0.28),
        (-1.1, 0.8, -0.6, 0.38),
        (-0.2, 0.2, 0.5, 0.32),
        (0.7, 1.2, -0.1, 0.46),
        (1.4, -0.1, 1.2, 0.34),
        (2.0, 0.7, 0.4, 0.42),
    ];
    points
        .iter()
        .fold(Scene3D::new(), |scene, (x, y, z, radius)| {
            scene.add_primitive(Primitive3D::Sphere {
                center: Point3D::new(x * s, y * s, z * s),
                radius: radius * s.max(0.5),
                color: Color {
                    r: 20,
                    g: 184,
                    b: 166,
                    a: 255,
                },
            })
        })
}

pub(crate) fn surface3d_scene(s: f32) -> Scene3D {
    height_field(|x, z| ((x * 1.4).sin() + (z * 1.1).cos()) * 0.35 * s)
}

fn height_field(sample: impl Fn(f32, f32) -> f32) -> Scene3D {
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    let n = 14u32;
    for z in 0..n {
        for x in 0..n {
            let xf = x as f32 / (n - 1) as f32 * 4.0 - 2.0;
            let zf = z as f32 / (n - 1) as f32 * 4.0 - 2.0;
            let y = sample(xf, zf);
            vertices.push(Point3D::new(xf, y, zf));
        }
    }
    for z in 0..(n - 1) {
        for x in 0..(n - 1) {
            let a = z * n + x;
            let b = a + 1;
            let c = a + n;
            let d = c + 1;
            indices.extend_from_slice(&[a, c, b, b, c, d]);
        }
    }
    Scene3D::new().add_primitive(Primitive3D::Mesh {
        vertices,
        indices,
        color: Color {
            r: 59,
            g: 130,
            b: 246,
            a: 255,
        },
    })
}

pub(crate) fn line3d_scene(s: f32) -> Scene3D {
    // Missing samples split the trajectory. Joining the last point before
    // the outage to the first one after it would invent a measurement.
    let readings = (0..15)
        .map(|i| {
            let t = (i as f32 - 7.0) / 7.0;
            if (6..=8).contains(&i) {
                None
            } else {
                Some(Point3D::new(t * 2.0, s * (t + (t * 6.0).sin()), -t))
            }
        })
        .collect::<Vec<_>>();
    let mut scene = Scene3D::new();
    for run in readings
        .split(Option::is_none)
        .filter(|run| !run.is_empty())
    {
        let points = run.iter().flatten().cloned().collect();
        scene.primitives.extend(line_through(points, s).primitives);
    }
    scene
}

pub(crate) fn spiral(s: f32) -> Scene3D {
    let points: Vec<Point3D> = (0..18)
        .map(|idx| {
            let t = idx as f32 / 17.0 * std::f32::consts::TAU * 1.35;
            Point3D::new(
                (t.cos() * 1.6) * s,
                (idx as f32 / 17.0 * 2.8 - 1.4) * s,
                (t.sin() * 1.6) * s,
            )
        })
        .collect();
    line_through(points, s)
}

fn line_through(points: Vec<Point3D>, s: f32) -> Scene3D {
    let mut scene = Scene3D::new();
    for pair in points.windows(2) {
        scene = scene.add_primitive(segment_prism(
            pair[0].clone(),
            pair[1].clone(),
            0.045,
            Color {
                r: 250,
                g: 204,
                b: 21,
                a: 255,
            },
        ));
    }
    points.into_iter().fold(scene, |scene, point| {
        scene.add_primitive(Primitive3D::Sphere {
            center: point,
            radius: 0.16 * s.max(0.6),
            color: Color {
                r: 250,
                g: 204,
                b: 21,
                a: 255,
            },
        })
    })
}

pub(crate) fn point_cloud_scene(s: f32) -> Scene3D {
    cloud_with_count(s, 42)
}

pub(super) fn cloud_with_count(s: f32, count: usize) -> Scene3D {
    (0..count).fold(Scene3D::new(), |scene, idx| {
        let i = idx as f32;
        let x = ((i * 12.9898).sin() * 2.0).clamp(-2.0, 2.0);
        let y = ((i * 78.233).cos() * 1.5).clamp(-1.5, 1.5);
        let z = (((i + 4.0) * 37.719).sin() * 2.0).clamp(-2.0, 2.0);
        scene.add_primitive(Primitive3D::Sphere {
            center: Point3D::new(x * s, y * s, z * s),
            radius: 0.09 + (idx % 5) as f32 * 0.018,
            color: Color {
                r: 20,
                g: 184,
                b: 166,
                a: 255,
            },
        })
    })
}

pub(crate) fn globe_scene(s: f32) -> Scene3D {
    use crate::style::{amber, rgb, teal};
    // Locations are latitude and longitude measured from +Z. This keeps
    // them on the sphere and facing the default camera when data scales.
    let mut scene = globe(s);
    for (lat, lon, color) in [
        (12., -5., amber()),
        (48., 51., rgb(240, 65, 72)),
        (-9., 53., teal()),
    ] {
        scene = scene.add_primitive(beacon(s, lat, lon, 0.21, color));
    }
    scene
}

fn globe(s: f32) -> Scene3D {
    Scene3D::new().add_primitive(Primitive3D::Sphere {
        center: Point3D::new(0.0, 0.0, 0.0),
        radius: 1.85 * s.max(0.8),
        color: crate::style::rgb(59, 130, 246),
    })
}

fn beacon(s: f32, latitude: f32, longitude: f32, radius: f32, color: Color) -> Primitive3D {
    let scale = s.max(0.8);
    let centre = 1.89 * scale;
    let (sin_lat, cos_lat) = latitude.to_radians().sin_cos();
    let (sin_lon, cos_lon) = longitude.to_radians().sin_cos();
    Primitive3D::Sphere {
        center: Point3D::new(
            centre * cos_lat * sin_lon,
            centre * sin_lat,
            centre * cos_lat * cos_lon,
        ),
        radius: radius * scale,
        color,
    }
}

pub(crate) fn graph3d_scene(s: f32) -> Scene3D {
    let nodes = [
        (-1.4, -0.2, -0.8, 0.34),
        (0.0, 0.9, 0.0, 0.48),
        (1.4, -0.1, -0.7, 0.32),
        (-0.2, -1.0, 1.0, 0.38),
        (1.0, 0.6, 1.2, 0.26),
    ];
    graph(s, &nodes, &[(0, 1), (1, 2), (1, 3), (2, 4), (3, 4)])
}

fn graph(s: f32, nodes: &[(f32, f32, f32, f32)], links: &[(usize, usize)]) -> Scene3D {
    let points: Vec<Point3D> = nodes
        .iter()
        .map(|(x, y, z, _)| Point3D::new(x * s, y * s, z * s))
        .collect();
    let mut scene = Scene3D::new();
    for &(from, to) in links {
        scene = scene.add_primitive(segment_prism(
            points[from].clone(),
            points[to].clone(),
            0.035,
            Color {
                r: 226,
                g: 232,
                b: 240,
                a: 255,
            },
        ));
    }
    nodes.iter().fold(scene, |scene, (x, y, z, radius)| {
        scene.add_primitive(Primitive3D::Sphere {
            center: Point3D::new(x * s, y * s, z * s),
            radius: radius * s.max(0.7),
            color: Color {
                r: 145,
                g: 204,
                b: 117,
                a: 255,
            },
        })
    })
}

pub(crate) fn terrain_scene(s: f32) -> Scene3D {
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    let n = 8u32;
    for z in 0..n {
        for x in 0..n {
            let xf = x as f32 / (n - 1) as f32 * 4.4 - 2.2;
            let zf = z as f32 / (n - 1) as f32 * 4.4 - 2.2;
            let ridge = (-(xf * xf + zf * zf) * 0.18).exp();
            let y = (ridge * 1.2 + (xf * 1.7).sin() * 0.18 + (zf * 1.2).cos() * 0.16) * s;
            vertices.push(Point3D::new(xf, y - 0.7, zf));
        }
    }
    for z in 0..(n - 1) {
        for x in 0..(n - 1) {
            let a = z * n + x;
            let b = a + 1;
            let c = a + n;
            let d = c + 1;
            indices.extend_from_slice(&[a, c, b, b, c, d]);
        }
    }
    Scene3D::new().add_primitive(Primitive3D::Mesh {
        vertices,
        indices,
        color: Color {
            r: 34,
            g: 197,
            b: 94,
            a: 255,
        },
    })
}

fn cuboid(center: Point3D, width: f32, height: f32, depth: f32, color: Color) -> Primitive3D {
    let hx = width / 2.0;
    let hy = height / 2.0;
    let hz = depth / 2.0;
    let vertices = vec![
        Point3D::new(center.x - hx, center.y - hy, center.z - hz),
        Point3D::new(center.x + hx, center.y - hy, center.z - hz),
        Point3D::new(center.x + hx, center.y + hy, center.z - hz),
        Point3D::new(center.x - hx, center.y + hy, center.z - hz),
        Point3D::new(center.x - hx, center.y - hy, center.z + hz),
        Point3D::new(center.x + hx, center.y - hy, center.z + hz),
        Point3D::new(center.x + hx, center.y + hy, center.z + hz),
        Point3D::new(center.x - hx, center.y + hy, center.z + hz),
    ];
    closed_box(vertices, color)
}

// Both upright bars and inclined links need six outward-facing sides.
// The first ring runs counter-clockwise looking from the second ring.
fn closed_box(vertices: Vec<Point3D>, color: Color) -> Primitive3D {
    Primitive3D::Mesh {
        vertices,
        indices: vec![
            0, 2, 1, 0, 3, 2, // -Z
            4, 5, 6, 4, 6, 7, // +Z
            1, 6, 5, 1, 2, 6, // +X
            4, 3, 0, 4, 7, 3, // -X
            3, 6, 2, 3, 7, 6, // +Y
            4, 1, 5, 4, 0, 1, // -Y
        ],
        color,
    }
}

fn segment_prism(from: Point3D, to: Point3D, thickness: f32, color: Color) -> Primitive3D {
    let dir = normalize((to.x - from.x, to.y - from.y, to.z - from.z));
    let reference = if dir.1.abs() > 0.92 {
        (1.0, 0.0, 0.0)
    } else {
        (0.0, 1.0, 0.0)
    };
    let side = scale(normalize(cross(dir, reference)), thickness);
    let up = scale(normalize(cross(dir, side)), thickness);
    let corners = [
        add3(&from, add(side, up)),
        add3(&from, add(neg(side), up)),
        add3(&from, add(neg(side), neg(up))),
        add3(&from, add(side, neg(up))),
        add3(&to, add(side, up)),
        add3(&to, add(neg(side), up)),
        add3(&to, add(neg(side), neg(up))),
        add3(&to, add(side, neg(up))),
    ];
    closed_box(corners.to_vec(), color)
}

fn add3(point: &Point3D, offset: (f32, f32, f32)) -> Point3D {
    Point3D::new(point.x + offset.0, point.y + offset.1, point.z + offset.2)
}

fn cross(a: (f32, f32, f32), b: (f32, f32, f32)) -> (f32, f32, f32) {
    (
        a.1 * b.2 - a.2 * b.1,
        a.2 * b.0 - a.0 * b.2,
        a.0 * b.1 - a.1 * b.0,
    )
}

fn normalize(v: (f32, f32, f32)) -> (f32, f32, f32) {
    let len = (v.0 * v.0 + v.1 * v.1 + v.2 * v.2).sqrt().max(f32::EPSILON);
    (v.0 / len, v.1 / len, v.2 / len)
}

fn scale(v: (f32, f32, f32), scale: f32) -> (f32, f32, f32) {
    (v.0 * scale, v.1 * scale, v.2 * scale)
}

fn add(a: (f32, f32, f32), b: (f32, f32, f32)) -> (f32, f32, f32) {
    (a.0 + b.0, a.1 + b.1, a.2 + b.2)
}

fn neg(v: (f32, f32, f32)) -> (f32, f32, f32) {
    (-v.0, -v.1, -v.2)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::style::{amber, blue, teal};

    #[test]
    fn each_bar_and_link_has_twelve_outward_triangles_including_the_ends() {
        let center = Point3D::new(0., 0., 0.);
        for solid in [
            cuboid(center, 1., 3., 2., teal()),
            segment_prism(
                Point3D::new(-1., -2., 0.5),
                Point3D::new(1., 2., -0.5),
                0.05,
                amber(),
            ),
            segment_prism(
                Point3D::new(0., 1., 0.),
                Point3D::new(0., -1., 0.),
                0.05,
                blue(),
            ),
        ] {
            let Primitive3D::Mesh {
                vertices, indices, ..
            } = solid
            else {
                panic!("closed mesh")
            };
            assert_eq!(indices.len(), 36);
            let mut faces = std::collections::BTreeSet::new();
            for tri in indices.chunks_exact(3) {
                let [a, b, c] = [0, 1, 2].map(|i| &vertices[tri[i] as usize]);
                let edge = |p: &Point3D| (p.x - a.x, p.y - a.y, p.z - a.z);
                let n = cross(edge(b), edge(c));
                assert!(
                    n.0 * a.x + n.1 * a.y + n.2 * a.z > 0.,
                    "inward face {tri:?}"
                );
                let mut ids = [tri[0], tri[1], tri[2]];
                ids.sort();
                assert!(faces.insert(ids), "duplicate face {tri:?}");
            }
        }
    }
}
