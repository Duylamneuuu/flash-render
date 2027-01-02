use flash_render::image::ImageAssetCache;
use flash_render::raster::{render_frame, render_frame_with_assets, StaticBackgroundRenderer};
use flash_render::scene::parse;
use png::{BitDepth, ColorType};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

fn scene_json(nodes: &str, frames: u32) -> String {
    format!(
        r##"{{"version":1,"width":10,"height":6,"fps":24,"frames":{frames},"background":"#102030","nodes":[{nodes}]}}"##
    )
}

fn hash(bytes: &[u8]) -> u64 {
    let mut value = 0xcbf2_9ce4_8422_2325u64;
    for byte in bytes {
        value ^= u64::from(*byte);
        value = value.wrapping_mul(0x0000_0100_0000_01b3);
    }
    value
}

fn moving_overlap_scene() -> String {
    scene_json(
        r##"{"id":"base","kind":"rect","x":0,"y":0,"width":10,"height":6,"fill":"#804020"},
            {"id":"panel","kind":"group","x":2,"y":1,"width":5,"height":4,"opacity":0.8,"blend":"multiply","children":[
              {"id":"panel-red","kind":"rect","x":0,"y":0,"width":4,"height":3,"fill":"#FF0000C0"},
              {"id":"panel-blue","kind":"rect","x":2,"y":1,"width":3,"height":2,"fill":"#0000FF80"}
            ]},
            {"id":"moving","kind":"rect","x":0,"y":1,"width":4,"height":2,"fill":"#00FF00E0","keys":{"x":[[0,0],[3,6]]}}"##,
        4,
    )
}

#[test]
fn reuse_matches_disabled_frame_hashes_for_moving_overlapping_nodes() {
    let input = moving_overlap_scene();
    let scene = parse(&input).unwrap();
    let mut reuse = StaticBackgroundRenderer::new(&scene).unwrap();
    assert_eq!(reuse.reused_layer_count(), 2);

    for index in 0..4 {
        let disabled = render_frame(&scene, index).unwrap();
        let reused = reuse.render_frame(&scene, index).unwrap();
        assert_eq!(
            hash(reused.bytes()),
            hash(disabled.bytes()),
            "hash mismatch at frame {index}"
        );
        assert_eq!(
            reused.bytes(),
            disabled.bytes(),
            "byte mismatch at frame {index}"
        );
    }
}

#[test]
fn dynamic_edits_after_the_static_prefix_do_not_invalidate_reuse() {
    let input = moving_overlap_scene();
    let scene = parse(&input).unwrap();
    let mut reuse = StaticBackgroundRenderer::new(&scene).unwrap();
    let changed_dynamic = parse(&input.replace("#00FF00E0", "#FFFF00E0")).unwrap();

    for index in 0..4 {
        assert_eq!(
            reuse.render_frame(&changed_dynamic, index).unwrap().bytes(),
            render_frame(&changed_dynamic, index).unwrap().bytes(),
            "dynamic edit must render correctly at frame {index}"
        );
    }
}

#[test]
fn changed_static_prefix_or_settings_error_instead_of_emitting_stale_pixels() {
    let input = moving_overlap_scene();
    let scene = parse(&input).unwrap();
    let mut reuse = StaticBackgroundRenderer::new(&scene).unwrap();

    let changed_static = parse(&input.replace("#804020", "#804021")).unwrap();
    let err = reuse
        .render_frame(&changed_static, 0)
        .expect_err("changed static fill must invalidate reuse");
    assert!(
        err.contains("cached layer prefix"),
        "unexpected error: {err}"
    );

    let inserted_before_static = parse(&scene_json(
        r##"{"id":"new-bottom","kind":"rect","x":0,"y":0,"width":1,"height":1,"fill":"#FFFFFF"},
            {"id":"base","kind":"rect","x":0,"y":0,"width":10,"height":6,"fill":"#804020"}"##,
        4,
    ))
    .unwrap();
    let err = reuse
        .render_frame(&inserted_before_static, 0)
        .expect_err("insertion inside cached prefix must invalidate reuse");
    assert!(
        err.contains("cached layer prefix"),
        "unexpected error: {err}"
    );

    let changed_settings =
        parse(&moving_overlap_scene().replace("\"frames\":4", "\"frames\":5")).unwrap();
    let err = reuse
        .render_frame(&changed_settings, 0)
        .expect_err("changed scene settings must invalidate reuse");
    assert!(err.contains("scene settings"), "unexpected error: {err}");
}

#[test]
fn first_time_dependent_layer_stops_conservative_static_prefix() {
    let delayed_group = parse(&scene_json(
        r##"{"id":"delayed","kind":"group","x":1,"y":1,"width":4,"height":3,"offset":1,"children":[
              {"id":"still","kind":"rect","x":0,"y":0,"width":3,"height":2,"fill":"#FF0000"}
            ]},
            {"id":"static-after","kind":"rect","x":0,"y":0,"width":2,"height":2,"fill":"#00FF00"}"##,
        2,
    ))
    .unwrap();
    let mut reuse = StaticBackgroundRenderer::new(&delayed_group).unwrap();
    assert_eq!(reuse.reused_layer_count(), 0);
    for index in 0..2 {
        assert_eq!(
            reuse.render_frame(&delayed_group, index).unwrap().bytes(),
            render_frame(&delayed_group, index).unwrap().bytes()
        );
    }

    let nested_keyframe = parse(&scene_json(
        r##"{"id":"outer","kind":"group","x":0,"y":0,"width":6,"height":4,"children":[
              {"id":"child-moving","kind":"rect","x":0,"y":0,"width":2,"height":2,"fill":"#FF0000","keys":{"x":[[0,0],[1,2]]}}
            ]}"##,
        2,
    ))
    .unwrap();
    assert_eq!(
        StaticBackgroundRenderer::new(&nested_keyframe)
            .unwrap()
            .reused_layer_count(),
        0
    );

    let moving_then_static = parse(&scene_json(
        r##"{"id":"moving-first","kind":"rect","x":0,"y":0,"width":2,"height":2,"fill":"#FF0000","keys":{"x":[[0,0],[1,2]]}},
            {"id":"static-after-moving","kind":"rect","x":1,"y":1,"width":2,"height":2,"fill":"#00FF00"}"##,
        2,
    ))
    .unwrap();
    assert_eq!(
        StaticBackgroundRenderer::new(&moving_then_static)
            .unwrap()
            .reused_layer_count(),
        0
    );
}

#[test]
fn skipped_static_images_do_not_become_reuse_inputs() {
    let input = scene_json(
        r##"{"id":"base","kind":"rect","x":0,"y":0,"width":10,"height":6,"fill":"#804020"},
            {"id":"offscreen","kind":"group","x":20,"y":20,"width":2,"height":2,"opacity":1,"children":[
              {"id":"hidden-missing","kind":"image","x":0,"y":0,"width":2,"height":2,"source":"assets/missing-hidden.png"}
            ]},
            {"id":"zero-size-missing","kind":"image","x":1,"y":1,"width":0,"height":2,"source":"assets/missing-zero.png"},
            {"id":"moving","kind":"rect","x":0,"y":1,"width":3,"height":2,"fill":"#00FF00","keys":{"x":[[0,0],[1,2]]}}"##,
        2,
    );
    let scene = parse(&input).unwrap();
    let mut reuse = StaticBackgroundRenderer::new(&scene).unwrap();
    assert_eq!(reuse.reused_layer_count(), 3);
    for index in 0..2 {
        assert_eq!(
            reuse.render_frame(&scene, index).unwrap().bytes(),
            render_frame(&scene, index).unwrap().bytes()
        );
    }
}

#[test]
fn dynamic_error_paths_keep_original_root_indexes() {
    let input = scene_json(
        r##"{"id":"base","kind":"rect","x":0,"y":0,"width":10,"height":6,"fill":"#804020"},
            {"id":"missing-dynamic","kind":"image","x":0,"y":0,"width":2,"height":2,"source":"assets/missing.png","keys":{"x":[[0,0],[1,0]]}}"##,
        2,
    );
    let scene = parse(&input).unwrap();
    let mut reuse = StaticBackgroundRenderer::new(&scene).unwrap();
    let err = reuse
        .render_frame(&scene, 0)
        .expect_err("missing dynamic image must fail");
    assert!(
        err.contains("nodes[1].source"),
        "wrong or missing node path in error: {err}"
    );
}

fn sprite_2x1() -> Vec<u8> {
    let mut encoded = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut encoded, 2, 1);
        encoder.set_color(ColorType::Rgba);
        encoder.set_depth(BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer
            .write_image_data(&[255, 0, 0, 128, 0, 0, 255, 255])
            .unwrap();
    }
    encoded
}

fn encode_replacement_sprite() -> Vec<u8> {
    let mut encoded = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut encoded, 2, 1);
        encoder.set_color(ColorType::Rgba);
        encoder.set_depth(BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer
            .write_image_data(&[0, 255, 0, 128, 255, 0, 0, 255])
            .unwrap();
    }
    encoded
}

static NEXT_ROOT: AtomicU64 = AtomicU64::new(0);

fn project_root() -> PathBuf {
    let root = std::env::temp_dir().join(format!(
        "flash-raster-static-reuse-{}-{}",
        std::process::id(),
        NEXT_ROOT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(root.join("assets")).unwrap();
    root
}

#[test]
fn static_image_prefix_uses_assets_once_and_matches_uncached_frames() {
    let input = scene_json(
        r##"{"id":"sprite-back","kind":"image","x":1,"y":1,"width":6,"height":2,"source":"assets/sprite.png"},
            {"id":"moving","kind":"rect","x":0,"y":1,"width":3,"height":1,"fill":"#00FF00C0","keys":{"x":[[0,0],[1,4]]}}"##,
        2,
    );
    let root = project_root();
    fs::write(root.join("assets/sprite.png"), sprite_2x1()).unwrap();
    let mut cache = ImageAssetCache::new(&root).unwrap();
    let scene = parse(&input).unwrap();

    assert!(StaticBackgroundRenderer::new(&scene).is_err());
    let mut reuse = StaticBackgroundRenderer::with_asset_root(&scene, &root).unwrap();
    assert_eq!(reuse.reused_layer_count(), 1);
    for index in 0..2 {
        assert_eq!(
            reuse.render_frame(&scene, index).unwrap().bytes(),
            render_frame_with_assets(&scene, index, &mut cache)
                .unwrap()
                .bytes(),
            "asset frame mismatch at frame {index}"
        );
    }

    fs::write(root.join("assets/sprite.png"), encode_replacement_sprite()).unwrap();
    let err = reuse
        .render_frame(&scene, 0)
        .expect_err("replacing a cached static asset must invalidate reuse");
    assert!(
        err.contains("asset bytes changed"),
        "unexpected error: {err}"
    );

    fs::remove_dir_all(root).unwrap();
}

#[test]
fn static_image_snapshot_uses_current_bytes_instead_of_stale_caller_cache() {
    let input = scene_json(
        r##"{"id":"sprite-back","kind":"image","x":1,"y":1,"width":6,"height":2,"source":"assets/sprite.png"},
            {"id":"sprite-front","kind":"image","x":0,"y":3,"width":4,"height":2,"source":"assets/sprite.png","keys":{"x":[[0,0],[1,1]]}}"##,
        2,
    );
    let root = project_root();
    fs::write(root.join("assets/sprite.png"), sprite_2x1()).unwrap();
    let mut stale_cache = ImageAssetCache::new(&root).unwrap();
    assert_eq!(
        stale_cache
            .decode_png_cached("assets/sprite.png")
            .unwrap()
            .bytes()[..4],
        [255, 0, 0, 128][..]
    );
    fs::write(root.join("assets/sprite.png"), encode_replacement_sprite()).unwrap();

    let scene = parse(&input).unwrap();
    let mut reuse = StaticBackgroundRenderer::with_asset_root(&scene, &root).unwrap();
    let reused = reuse.render_frame(&scene, 0).unwrap();

    let mut current_cache = ImageAssetCache::new(&root).unwrap();
    let current = render_frame_with_assets(&scene, 0, &mut current_cache).unwrap();
    assert_eq!(reused.bytes(), current.bytes());
    let stale = render_frame_with_assets(&scene, 0, &mut stale_cache).unwrap();
    assert_ne!(
        reused.bytes(),
        stale.bytes(),
        "reuse must not silently adopt the caller cache's older asset generation"
    );

    fs::remove_dir_all(root).unwrap();
}

#[test]
fn unrelated_images_are_stable_in_renderer_cache_after_first_decode() {
    let input = scene_json(
        r##"{"id":"sprite-back","kind":"image","x":1,"y":1,"width":4,"height":2,"source":"assets/sprite.png"},
            {"id":"sprite-front","kind":"image","x":0,"y":3,"width":3,"height":2,"source":"assets/sprite.png","keys":{"x":[[0,0],[1,1]]}},
            {"id":"unrelated","kind":"image","x":6,"y":4,"width":2,"height":1,"source":"assets/unrelated.png"}"##,
        2,
    );
    let root = project_root();
    fs::write(root.join("assets/sprite.png"), sprite_2x1()).unwrap();
    fs::write(root.join("assets/unrelated.png"), sprite_2x1()).unwrap();
    fs::write(root.join("assets/sprite.png"), encode_replacement_sprite()).unwrap();

    let scene = parse(&input).unwrap();
    let mut reuse = StaticBackgroundRenderer::with_asset_root(&scene, &root).unwrap();
    let before = reuse.render_frame(&scene, 0).unwrap().bytes().to_vec();
    fs::remove_file(root.join("assets/unrelated.png")).unwrap();
    let after = reuse
        .render_frame(&scene, 0)
        .expect("renderer-cached unrelated image must remain usable after deletion")
        .bytes()
        .to_vec();
    assert_eq!(after, before);

    fs::remove_dir_all(root).unwrap();
}

#[cfg(unix)]
#[test]
fn symlink_alias_to_static_source_uses_current_generation() {
    let input = scene_json(
        r##"{"id":"sprite-back","kind":"image","x":1,"y":1,"width":4,"height":2,"source":"assets/target.png"},
            {"id":"sprite-front","kind":"image","x":0,"y":3,"width":3,"height":2,"source":"assets/target.png","keys":{"x":[[0,0],[1,1]]}},
            {"id":"sprite-alias","kind":"image","x":5,"y":3,"width":3,"height":2,"source":"assets/alias.png"}"##,
        2,
    );
    let root = project_root();
    fs::write(root.join("assets/target.png"), sprite_2x1()).unwrap();
    std::os::unix::fs::symlink("target.png", root.join("assets/alias.png")).unwrap();
    let mut cache = ImageAssetCache::new(&root).unwrap();
    cache
        .decode_png_cached("assets/alias.png")
        .expect("warm alias cache entry");
    fs::write(root.join("assets/target.png"), encode_replacement_sprite()).unwrap();

    let scene = parse(&input).unwrap();
    let mut reuse = StaticBackgroundRenderer::with_asset_root(&scene, &root).unwrap();
    let reused = reuse.render_frame(&scene, 0).unwrap();
    let mut current_cache = ImageAssetCache::new(&root).unwrap();
    let current = render_frame_with_assets(&scene, 0, &mut current_cache).unwrap();
    assert_eq!(
        reused.bytes(),
        current.bytes(),
        "symlink alias must not retain the older cached generation"
    );

    fs::remove_dir_all(root).unwrap();
}

#[test]
fn invalid_frame_indexes_are_rejected_before_reuse() {
    let scene = parse(&moving_overlap_scene()).unwrap();
    let mut reuse = StaticBackgroundRenderer::new(&scene).unwrap();
    let err = reuse
        .render_frame(&scene, 4)
        .expect_err("frame outside the scene must fail");
    assert!(err.contains("frame index"), "unexpected error: {err}");
}
