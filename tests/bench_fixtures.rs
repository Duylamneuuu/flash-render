use flash_render::blend::over;
use flash_render::canvas::Frame;
use flash_render::color::parse_hex;
use flash_render::geometry::Rect;
use flash_render::motion::{sample, snap_rect_origin, snap_rect_origin_track};
use flash_render::raster::rectangle_spans;
use flash_render::scene::{parse, RectNode, Scene};

struct Fixture {
    name: &'static str,
    input: &'static str,
    width: u32,
    height: u32,
    fps: u32,
    frames: u32,
    node_count: usize,
    animated_nodes: usize,
}

const FIXTURES: &[Fixture] = &[
    Fixture {
        name: "small",
        input: include_str!("../examples/bench/small.json"),
        width: 64,
        height: 36,
        fps: 12,
        frames: 12,
        node_count: 3,
        animated_nodes: 1,
    },
    Fixture {
        name: "dense",
        input: include_str!("../examples/bench/dense.json"),
        width: 96,
        height: 54,
        fps: 24,
        frames: 24,
        node_count: 24,
        animated_nodes: 6,
    },
    Fixture {
        name: "motion-heavy",
        input: include_str!("../examples/bench/motion-heavy.json"),
        width: 128,
        height: 72,
        fps: 24,
        frames: 48,
        node_count: 10,
        animated_nodes: 10,
    },
];

const fn rgba(hex: u32) -> [u8; 4] {
    [
        ((hex >> 16) & 0xff) as u8,
        ((hex >> 8) & 0xff) as u8,
        (hex & 0xff) as u8,
        255,
    ]
}

const SMALL_PROBES: &[(u32, u32, u32, [u8; 4])] = &[
    (0, 5, 7, rgba(0xFFCC33)),
    (0, 30, 20, rgba(0xA44830)),
    (0, 10, 30, rgba(0x24482A)),
    (0, 5, 20, rgba(0x102030)),
    (5, 25, 7, rgba(0xFFCC33)),
    (5, 10, 7, rgba(0x102030)),
    (11, 49, 7, rgba(0xFFCC33)),
    (11, 30, 20, rgba(0xA44830)),
    (11, 10, 30, rgba(0x24482A)),
];

const DENSE_PROBES: &[(u32, u32, u32, [u8; 4])] = &[
    (0, 3, 3, rgba(0x3A506B)),
    (0, 13, 3, rgba(0x5C6B73)),
    (0, 4, 12, rgba(0x6B4226)),
    (0, 90, 50, rgba(0x081018)),
    (11, 3, 3, rgba(0x3A506B)),
    (11, 13, 3, rgba(0x5C6B73)),
    (11, 4, 12, rgba(0x6B4226)),
    (23, 3, 3, rgba(0x3A506B)),
    (23, 13, 3, rgba(0x5C6B73)),
    (23, 4, 12, rgba(0x6B4226)),
    (23, 90, 50, rgba(0x081018)),
];

const MOTION_HEAVY_PROBES: &[(u32, u32, u32, [u8; 4])] = &[
    (0, 4, 10, rgba(0xD62828)),
    (0, 64, 32, rgba(0x9D4EDD)),
    (0, 122, 4, rgba(0xEDF2F4)),
    (0, 2, 2, rgba(0x050914)),
    (24, 64, 14, rgba(0xD62828)),
    (24, 100, 37, rgba(0x9D4EDD)),
    (24, 61, 20, rgba(0xEDF2F4)),
    (24, 2, 2, rgba(0x050914)),
    (47, 122, 18, rgba(0xD62828)),
    (47, 24, 26, rgba(0x9D4EDD)),
    (47, 4, 36, rgba(0xEDF2F4)),
    (47, 2, 2, rgba(0x050914)),
];

fn integer_dimension(value: f64, node_id: &str, field: &str) -> Result<u32, String> {
    if !value.is_finite() || value < 0.0 || value.fract() != 0.0 || value > f64::from(u32::MAX) {
        return Err(format!(
            "fixture node {node_id} has unsupported non-integer {field} {value}"
        ));
    }
    Ok(value as u32)
}

fn origin(node: &RectNode, property: &str, base: f64, frame: u32) -> Result<i32, String> {
    match node.keys.get(property) {
        Some(keys) => snap_rect_origin_track(keys, frame),
        None => snap_rect_origin(base),
    }
}

fn dimension(node: &RectNode, property: &str, base: f64, frame: u32) -> Result<u32, String> {
    let value = match node.keys.get(property) {
        Some(keys) => sample(keys, frame)?,
        None => base,
    };
    integer_dimension(value, &node.id, property)
}

fn render_reference_frame(scene: &Scene, frame: u32) -> Result<Frame, String> {
    if frame >= scene.frames {
        return Err(format!(
            "frame {frame} outside fixture timeline of {} frames",
            scene.frames
        ));
    }
    let mut output = Frame::new(scene.width, scene.height)?;
    let background = parse_hex(&scene.background)?;
    output.fill_rect_clipped(
        Rect {
            x: 0,
            y: 0,
            width: scene.width,
            height: scene.height,
        },
        background,
    );

    for node in &scene.nodes {
        let Some(rect_node) = node.as_rect() else {
            return Err("bench fixtures only contain rectangle nodes".to_string());
        };
        let rect = Rect {
            x: origin(rect_node, "x", rect_node.x, frame)?,
            y: origin(rect_node, "y", rect_node.y, frame)?,
            width: dimension(rect_node, "width", rect_node.width, frame)?,
            height: dimension(rect_node, "height", rect_node.height, frame)?,
        };
        let fill = parse_hex(&rect_node.fill)?;
        for span in rectangle_spans(rect, scene.width, scene.height)? {
            for x in span.x_start..span.x_end {
                let index = (span.y as usize * scene.width as usize + x as usize) * 4;
                let dst = [
                    output.bytes()[index],
                    output.bytes()[index + 1],
                    output.bytes()[index + 2],
                    output.bytes()[index + 3],
                ];
                output.bytes_mut()[index..index + 4].copy_from_slice(&over(fill, dst));
            }
        }
    }
    Ok(output)
}

fn reference_pixel(scene: &Scene, frame: u32, x: u32, y: u32) -> Result<[u8; 4], String> {
    if x >= scene.width || y >= scene.height {
        return Err(format!(
            "probe ({x}, {y}) outside fixture dimensions {}x{}",
            scene.width, scene.height
        ));
    }
    let output = render_reference_frame(scene, frame)?;
    let pixel = output.pixel(x, y).expect("bounds were checked");
    Ok([pixel[0], pixel[1], pixel[2], pixel[3]])
}

#[test]
fn every_fixture_is_a_valid_v1_scene_with_the_intended_shape() {
    for fixture in FIXTURES {
        let scene = parse(fixture.input).unwrap_or_else(|err| {
            panic!(
                "{} fixture must parse as a valid scene: {err}",
                fixture.name
            )
        });
        assert_eq!(
            (scene.width, scene.height, scene.fps, scene.frames),
            (fixture.width, fixture.height, fixture.fps, fixture.frames),
            "{} fixture metadata",
            fixture.name
        );
        assert_eq!(
            scene.nodes.len(),
            fixture.node_count,
            "{} node count",
            fixture.name
        );
        let animated = scene
            .nodes
            .iter()
            .filter(|node| node.as_rect().is_some_and(|rect| !rect.keys.is_empty()))
            .count();
        assert_eq!(
            animated, fixture.animated_nodes,
            "{} animated nodes",
            fixture.name
        );
    }
}

#[test]
fn dense_fixture_has_bounded_overlapping_painter_order_layers() {
    let dense = parse(FIXTURES[1].input).unwrap();
    let mut overlaps = 0;
    for (index, node) in dense.nodes.iter().enumerate() {
        let left = node.as_rect().unwrap();
        for later in dense.nodes.iter().skip(index + 1) {
            let right = later.as_rect().unwrap();
            let x_overlap = (left.x + left.width).min(right.x + right.width) > left.x.max(right.x);
            let y_overlap =
                (left.y + left.height).min(right.y + right.height) > left.y.max(right.y);
            if x_overlap && y_overlap {
                overlaps += 1;
            }
        }
    }
    assert!(
        overlaps >= 30,
        "dense fixture should exercise painter-order overlaps, got {overlaps}"
    );
}

#[test]
fn motion_heavy_fixture_animates_every_node_at_timeline_endpoints() {
    let scene = parse(FIXTURES[2].input).unwrap();
    for node in &scene.nodes {
        let rect = node.as_rect().unwrap();
        assert!(
            rect.keys.values().flatten().any(|(frame, _)| *frame == 0),
            "{} should have an initial keyframe",
            rect.id
        );
        assert!(
            rect.keys
                .values()
                .flatten()
                .any(|(frame, _)| *frame == scene.frames - 1),
            "{} should have a final keyframe",
            rect.id
        );
    }
}

#[test]
fn reference_pixel_probes_match_the_recorded_values() {
    for (fixture, probes) in [
        (&FIXTURES[0], SMALL_PROBES),
        (&FIXTURES[1], DENSE_PROBES),
        (&FIXTURES[2], MOTION_HEAVY_PROBES),
    ] {
        let scene = parse(fixture.input).unwrap();
        for (frame, x, y, expected) in probes {
            assert!(
                *frame < scene.frames && *x < scene.width && *y < scene.height,
                "{} probe ({x}, {y}) at frame {frame} must be inside the fixture",
                fixture.name
            );
            let actual = reference_pixel(&scene, *frame, *x, *y).unwrap();
            assert_eq!(
                actual, *expected,
                "{} probe ({x}, {y}) at frame {frame}",
                fixture.name
            );
        }
    }
}

#[test]
fn reference_probe_rejects_frame_and_coordinate_boundaries() {
    let scene = parse(FIXTURES[0].input).unwrap();
    let err =
        reference_pixel(&scene, scene.frames, 0, 0).expect_err("final-plus-one frame must fail");
    assert!(err.contains("outside fixture timeline"), "{err}");
    let err = reference_pixel(&scene, 0, scene.width, 0).expect_err("x boundary must fail");
    assert!(err.contains("outside fixture dimensions"), "{err}");
    let err = reference_pixel(&scene, 0, 0, scene.height).expect_err("y boundary must fail");
    assert!(err.contains("outside fixture dimensions"), "{err}");
}
