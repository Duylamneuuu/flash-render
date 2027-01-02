use flash_render::raster::render_frame;
use flash_render::scene::{parse, Node};

const BACKGROUND: [u8; 4] = [14, 20, 32, 255];
const SUN: [u8; 4] = [255, 168, 38, 255];

fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf29ce484222325_u64;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

fn pixel(frame: &flash_render::canvas::Frame, x: u32, y: u32) -> [u8; 4] {
    frame.pixel(x, y).unwrap().try_into().unwrap()
}

#[test]
fn demo_first_middle_and_last_frames_match_oracle_pixels_and_hashes() {
    let scene = parse(include_str!("../examples/demo.json")).unwrap();
    let mut oracle = Vec::new();
    flash_render::bootstrap::render(&mut oracle).unwrap();
    let stride = 160 * 90 * 4;

    for (index, expected_x, expected_hash) in [
        (0_u32, 0_u32, 0x96131b09ceb23ba5_u64),
        (12, 75, 0x3b00b6d03c8acba5),
        (23, 144, 0x395d7df78d603ba5),
    ] {
        let frame = render_frame(&scene, index).unwrap();
        assert_eq!((frame.width(), frame.height()), (160, 90));
        assert_eq!(fnv1a64(frame.bytes()), expected_hash, "frame {index}");
        assert_eq!(
            frame.bytes(),
            &oracle[index as usize * stride..(index as usize + 1) * stride],
            "frame {index} must match the bootstrap oracle"
        );

        assert_eq!(pixel(&frame, expected_x, 37), SUN);
        assert_eq!(pixel(&frame, expected_x + 15, 52), SUN);
        if expected_x + 16 < 160 {
            assert_eq!(pixel(&frame, expected_x + 16, 37), BACKGROUND);
        }
        assert_eq!(pixel(&frame, 0, 0), BACKGROUND);
    }
}

#[test]
fn invalid_frame_index_and_malformed_colors_are_errors() {
    let scene = parse(include_str!("../examples/demo.json")).unwrap();
    let err = render_frame(&scene, scene.frames).expect_err("frame index must be bounded");
    assert!(err.contains("frame index"), "{err}");

    let mut bad_background = scene.clone();
    bad_background.background = "0E1420".to_string();
    let err = render_frame(&bad_background, 0).expect_err("background syntax must be validated");
    assert!(err.contains("background"), "{err}");

    let mut bad_fill = scene;
    let mut rect = bad_fill.nodes[0].as_rect().unwrap().clone();
    rect.fill = "#FFA82".to_string();
    bad_fill.nodes[0] = Node::Rect(rect);
    let err = render_frame(&bad_fill, 0).expect_err("fill syntax must be validated");
    assert!(err.contains("nodes[0].fill"), "{err}");
}

#[test]
fn painter_order_composites_transparent_rectangles_source_over() {
    let input = r##"{
      "version":1,"width":4,"height":1,"fps":24,"frames":1,"background":"#FF0000",
      "nodes":[
        {"id":"wash","kind":"rect","x":0,"y":0,"width":4,"height":1,"fill":"#00FF0080"},
        {"id":"cover","kind":"rect","x":2,"y":0,"width":2,"height":1,"fill":"#0000FF"}
      ]
    }"##;
    let scene = parse(input).unwrap();
    let frame = render_frame(&scene, 0).unwrap();
    assert_eq!(pixel(&frame, 0, 0), [127, 128, 0, 255]);
    assert_eq!(pixel(&frame, 1, 0), [127, 128, 0, 255]);
    assert_eq!(pixel(&frame, 2, 0), [0, 0, 255, 255]);
    assert_eq!(pixel(&frame, 3, 0), [0, 0, 255, 255]);
}

#[test]
fn fractional_keyframes_floor_the_exact_interpolated_origin() {
    let input = r##"{
      "version":1,"width":3,"height":1,"fps":24,"frames":7,"background":"#0E1420",
      "nodes":[
        {"id":"moving","kind":"rect","x":0,"y":0,"width":1,"height":1,"fill":"#FFA826",
         "keys":{"x":[[0,-19.9],[6,21.9]]}}
      ]
    }"##;
    let scene = parse(input).unwrap();
    let frame = render_frame(&scene, 3).unwrap();
    assert_eq!(pixel(&frame, 0, 0), BACKGROUND);
    assert_eq!(pixel(&frame, 1, 0), SUN);
    assert_eq!(pixel(&frame, 2, 0), BACKGROUND);
}

#[test]
fn genuinely_subinteger_fractional_origins_remain_on_the_lower_pixel() {
    let input = r##"{
      "version":1,"width":3,"height":1,"fps":24,"frames":7,"background":"#0E1420",
      "nodes":[
        {"id":"moving","kind":"rect","x":0,"y":0,"width":1,"height":1,"fill":"#FFA826",
         "keys":{"x":[[0,0.0],[6,1.9999999998]]}}
      ]
    }"##;
    let scene = parse(input).unwrap();
    let frame = render_frame(&scene, 3).unwrap();
    assert_eq!(pixel(&frame, 0, 0), SUN);
    assert_eq!(pixel(&frame, 1, 0), BACKGROUND);
}
