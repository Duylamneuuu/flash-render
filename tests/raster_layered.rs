use flash_render::blend;
use flash_render::image::ImageAssetCache;
use flash_render::raster::{render_frame, render_frame_with_assets};
use flash_render::scene::parse;
use png::{BitDepth, ColorType};
use std::fs;
use std::path::PathBuf;

fn pixel(frame: &flash_render::canvas::Frame, x: u32, y: u32) -> [u8; 4] {
    frame.pixel(x, y).unwrap().try_into().unwrap()
}

fn scene(nodes: &str, frames: u32) -> String {
    format!(
        r##"{{
          "version":1,"width":10,"height":6,"fps":24,"frames":{frames},
          "background":"#0000FF","nodes":[{nodes}]
        }}"##
    )
}

#[test]
fn layered_group_clips_occludes_and_honors_positive_time_offset() {
    let input = scene(
        r##"{"id":"back","kind":"rect","x":0,"y":0,"width":10,"height":6,"fill":"#FF0000"},
            {"id":"panel","kind":"group","x":2,"y":1,"width":4,"height":4,"offset":1,"children":[
              {"id":"fill","kind":"rect","x":0,"y":0,"width":6,"height":4,"fill":"#00FF00"},
              {"id":"caption","kind":"text","x":0,"y":1,"text":"H","fill":"#FFFFFF","size":1,"align":"left"}
            ]},
            {"id":"front","kind":"rect","x":4,"y":1,"width":1,"height":4,"fill":"#000000"}"##,
        2,
    );
    let scene = parse(&input).unwrap();

    let inactive = render_frame(&scene, 0).unwrap();
    assert_eq!(pixel(&inactive, 2, 2), [255, 0, 0, 255]);
    assert_eq!(pixel(&inactive, 4, 2), [0, 0, 0, 255]);

    let active = render_frame(&scene, 1).unwrap();
    assert_eq!(pixel(&active, 2, 2), [255, 255, 255, 255]);
    assert_eq!(pixel(&active, 3, 2), [0, 255, 0, 255]);
    assert_eq!(pixel(&active, 4, 2), [0, 0, 0, 255]);
    assert_eq!(pixel(&active, 5, 2), [0, 255, 0, 255]);
    assert_eq!(pixel(&active, 6, 2), [255, 0, 0, 255]);
}

fn project_root(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!(
        "flash-raster-layered-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(root.join("assets")).unwrap();
    root
}

fn sprite_2x1() -> Vec<u8> {
    let mut encoded = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut encoded, 2, 1);
        encoder.set_color(ColorType::Rgba);
        encoder.set_depth(BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer
            .write_image_data(&[255, 0, 0, 128, 0, 0, 255, 0])
            .unwrap();
    }
    encoded
}

#[test]
fn sprites_scale_and_compose_inside_nested_painter_order() {
    let input = scene(
        r##"{"id":"back","kind":"rect","x":0,"y":0,"width":10,"height":6,"fill":"#000000"},
            {"id":"panel","kind":"group","x":1,"y":0,"width":6,"height":4,"children":[
              {"id":"sprite","kind":"image","x":0,"y":1,"width":4,"height":1,"source":"assets/sprite.png"},
              {"id":"cover","kind":"rect","x":0,"y":1,"width":1,"height":1,"fill":"#00FF00"}
            ]}"##,
        1,
    );
    let root = project_root("sprite");
    fs::write(root.join("assets/sprite.png"), sprite_2x1()).unwrap();
    let mut cache = ImageAssetCache::new(&root).unwrap();
    let scene = parse(&input).unwrap();
    let frame = render_frame_with_assets(&scene, 0, &mut cache).unwrap();

    assert_eq!(pixel(&frame, 1, 1), [0, 255, 0, 255]);
    assert_eq!(pixel(&frame, 2, 1), [128, 0, 0, 255]);
    assert_eq!(pixel(&frame, 3, 1), [0, 0, 0, 255]);
    assert_eq!(pixel(&frame, 4, 1), [0, 0, 0, 255]);
    assert_eq!(cache.cached_len(), 1);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn group_opacity_is_applied_once_after_child_occlusion() {
    let input = scene(
        r##"{"id":"back","kind":"rect","x":0,"y":0,"width":10,"height":6,"fill":"#000000"},
            {"id":"isolated","kind":"group","x":0,"y":0,"width":4,"height":2,"opacity":0.5,"children":[
              {"id":"red","kind":"rect","x":0,"y":0,"width":2,"height":1,"fill":"#FF0000"},
              {"id":"blue","kind":"rect","x":1,"y":0,"width":1,"height":1,"fill":"#0000FF80"}
            ]}"##,
        1,
    );
    let scene = parse(&input).unwrap();
    let frame = render_frame(&scene, 0).unwrap();

    assert_eq!(pixel(&frame, 0, 0), [128, 0, 0, 255]);
    let overlapped_child = blend::over([0, 0, 255, 128], [255, 0, 0, 255]);
    let expected = blend::over(
        [
            overlapped_child[0],
            overlapped_child[1],
            overlapped_child[2],
            128,
        ],
        [0, 0, 0, 255],
    );
    assert_eq!(pixel(&frame, 1, 0), expected);
}

#[test]
fn nested_group_time_offsets_compose_before_children_render() {
    let input = scene(
        r##"{"id":"outer","kind":"group","x":1,"y":0,"width":8,"height":4,"offset":2,"children":[
              {"id":"inner","kind":"group","x":1,"y":1,"width":3,"height":2,"offset":1,"children":[
                {"id":"dot","kind":"circle","x":1,"y":1,"radius":1,"fill":"#FFFFFF"}
              ]}
            ]}"##,
        4,
    );
    let scene = parse(&input).unwrap();
    for (index, expected) in [
        (0, [0, 0, 255, 255]),
        (2, [0, 0, 255, 255]),
        (3, [255, 255, 255, 255]),
    ] {
        let frame = render_frame(&scene, index).unwrap();
        assert_eq!(pixel(&frame, 3, 2), expected, "frame {index}");
    }
}

#[test]
fn affine_group_transform_scales_children_and_clip_together() {
    let input = scene(
        r##"{"id":"back","kind":"rect","x":0,"y":0,"width":10,"height":6,"fill":"#FF0000"},
            {"id":"scaled","kind":"group","x":2,"y":1,"width":1,"height":2,
              "transform":{"a":2,"b":0,"c":0,"d":2,"e":0,"f":0},"children":[
              {"id":"fill","kind":"rect","x":0,"y":0,"width":2,"height":1,"fill":"#00FF00"}
            ]}"##,
        1,
    );
    let scene = parse(&input).unwrap();
    let frame = render_frame(&scene, 0).unwrap();
    assert_eq!(pixel(&frame, 2, 1), [0, 255, 0, 255]);
    assert_eq!(pixel(&frame, 3, 1), [0, 255, 0, 255]);
    assert_eq!(pixel(&frame, 4, 1), [255, 0, 0, 255]);
}

#[test]
fn huge_text_alignment_width_does_not_force_huge_raster_allocation() {
    let input = scene(
        r##"{"id":"caption","kind":"text","x":0,"y":0,"text":"H","fill":"#FFFFFF","size":1,
             "width":1000000,"align":"right"}"##,
        1,
    );
    let scene = parse(&input).unwrap();
    let frame = render_frame(&scene, 0).unwrap();
    assert_eq!(pixel(&frame, 0, 0), [0, 0, 255, 255]);
}

#[test]
fn zero_width_caption_is_omitted_instead_of_aborting() {
    let input = scene(
        r##"{"id":"caption","kind":"text","x":0,"y":0,"text":"H","fill":"#FFFFFF","size":1,
             "width":0,"align":"left"}"##,
        1,
    );
    let scene = parse(&input).unwrap();
    let frame = render_frame(&scene, 0).unwrap();
    assert_eq!(pixel(&frame, 0, 0), [0, 0, 255, 255]);
}

#[test]
fn width_keyframes_apply_without_base_width() {
    let input = r##"{
      "version":1,"width":10,"height":12,"fps":24,"frames":2,"background":"#0000FF",
      "nodes":[
        {"id":"caption","kind":"text","x":0,"y":0,"text":"H H","fill":"#FFFFFF","size":1,
         "align":"left","keys":{"width":[[0,6],[1,18]]}}
      ]
    }"##;
    let scene = parse(input).unwrap();
    let wrapped = render_frame(&scene, 0).unwrap();
    assert_eq!(pixel(&wrapped, 0, 9), [255, 255, 255, 255]);
    let unwrapped = render_frame(&scene, 1).unwrap();
    assert_eq!(pixel(&unwrapped, 0, 9), [0, 0, 255, 255]);
}

fn sprite_4x1() -> Vec<u8> {
    let mut encoded = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut encoded, 4, 1);
        encoder.set_color(ColorType::Rgba);
        encoder.set_depth(BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer
            .write_image_data(&[
                255, 0, 0, 255, // red
                0, 255, 0, 255, // green
                0, 0, 255, 255, // blue
                255, 255, 255, 255, // white
            ])
            .unwrap();
    }
    encoded
}

#[test]
fn oversized_sprite_boxes_are_clipped_without_aborting() {
    let input = scene(
        r##"{"id":"back","kind":"rect","x":0,"y":0,"width":10,"height":6,"fill":"#000000"},
            {"id":"sprite","kind":"image","x":-4999,"y":1,"width":10000,"height":1,
              "source":"assets/sprite.png"}"##,
        1,
    );
    let root = project_root("oversized-sprite");
    fs::write(root.join("assets/sprite.png"), sprite_2x1()).unwrap();
    let mut cache = ImageAssetCache::new(&root).unwrap();
    let scene = parse(&input).unwrap();
    let frame = render_frame_with_assets(&scene, 0, &mut cache).unwrap();
    assert_eq!(pixel(&frame, 0, 1), [128, 0, 0, 255]);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn magnified_sprite_sampling_preserves_source_detail() {
    let input = scene(
        r##"{"id":"zoom","kind":"group","x":0,"y":0,"width":4,"height":4,
              "transform":{"a":4,"b":0,"c":0,"d":4,"e":0,"f":0},"children":[
              {"id":"sprite","kind":"image","x":0,"y":0,"width":1,"height":1,
                "source":"assets/detail.png"}
            ]}"##,
        1,
    );
    let root = project_root("magnified-sprite");
    fs::write(root.join("assets/detail.png"), sprite_4x1()).unwrap();
    let mut cache = ImageAssetCache::new(&root).unwrap();
    let scene = parse(&input).unwrap();
    let frame = render_frame_with_assets(&scene, 0, &mut cache).unwrap();
    assert_eq!(pixel(&frame, 0, 0), [255, 0, 0, 255]);
    assert_eq!(pixel(&frame, 1, 0), [0, 255, 0, 255]);
    assert_eq!(pixel(&frame, 2, 0), [0, 0, 255, 255]);
    assert_eq!(pixel(&frame, 3, 0), [255, 255, 255, 255]);
    let _ = fs::remove_dir_all(root);
}
