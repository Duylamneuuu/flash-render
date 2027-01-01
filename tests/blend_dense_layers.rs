use flash_render::blend::{blend, composite_row_mode_clipped, multiply, over, BlendMode};
use std::time::Instant;

const WIDTH: usize = 256;
const LAYERS: usize = 128;
const REPETITIONS: usize = 20;

fn scale_opacity(alpha: u8, opacity: u8) -> u8 {
    ((u16::from(alpha) * u16::from(opacity) + 127) / 255) as u8
}

fn reference_over_preoptimization(src: [u8; 4], dst: [u8; 4]) -> [u8; 4] {
    let src_alpha = u32::from(src[3]);
    let dst_alpha = u32::from(dst[3]);
    let alpha_numerator = src_alpha * 255 + dst_alpha * (255 - src_alpha);
    if alpha_numerator == 0 {
        return [0, 0, 0, 0];
    }
    let alpha = ((alpha_numerator + 127) / 255) as u8;
    let mut out = [0, 0, 0, alpha];
    for channel in 0..3 {
        let color_numerator = u32::from(src[channel]) * src_alpha * 255
            + u32::from(dst[channel]) * dst_alpha * (255 - src_alpha);
        out[channel] = ((color_numerator + alpha_numerator / 2) / alpha_numerator) as u8;
    }
    out
}

fn reference_multiply_preoptimization(src: [u8; 4], dst: [u8; 4]) -> [u8; 4] {
    let src_alpha = u32::from(src[3]);
    let dst_alpha = u32::from(dst[3]);
    let alpha_numerator = src_alpha * 255 + dst_alpha * (255 - src_alpha);
    if alpha_numerator == 0 {
        return [0, 0, 0, 0];
    }
    let alpha = ((alpha_numerator + 127) / 255) as u8;
    let denominator = u64::from(alpha_numerator) * 255;
    let mut out = [0, 0, 0, alpha];
    for channel in 0..3 {
        let s = u64::from(src[channel]);
        let d = u64::from(dst[channel]);
        let sa = u64::from(src_alpha);
        let da = u64::from(dst_alpha);
        let color_numerator =
            sa * da * s * d + sa * (255 - da) * s * 255 + da * (255 - sa) * d * 255;
        out[channel] = ((color_numerator + denominator / 2) / denominator) as u8;
    }
    out
}

fn reference_blend_preoptimization(mode: BlendMode, src: [u8; 4], dst: [u8; 4]) -> [u8; 4] {
    match mode {
        BlendMode::SourceOver => reference_over_preoptimization(src, dst),
        BlendMode::Multiply => reference_multiply_preoptimization(src, dst),
    }
}

fn dense_source(layer: usize) -> Vec<u8> {
    let mut row = Vec::with_capacity(WIDTH * 4);
    for x in 0..WIDTH {
        let alpha = [37, 83, 129, 173, 219, 241][(x * 5 + layer * 3) % 6];
        row.extend_from_slice(&[
            ((x * 31 + layer * 17) % 251) as u8,
            ((x * 19 + layer * 29) % 239) as u8,
            ((x * 13 + layer * 41) % 223) as u8,
            alpha,
        ]);
    }
    row
}

fn dense_inputs() -> (Vec<u8>, Vec<Vec<u8>>) {
    let mut destination = Vec::with_capacity(WIDTH * 4);
    for x in 0..WIDTH {
        destination.extend_from_slice(&[
            ((x * 11 + 7) % 256) as u8,
            ((x * 23 + 19) % 256) as u8,
            ((x * 37 + 31) % 256) as u8,
            255,
        ]);
    }
    let layers = (0..LAYERS).map(dense_source).collect();
    (destination, layers)
}

fn composite_dense_production(mode: BlendMode, initial: &[u8], layers: &[Vec<u8>]) -> Vec<u8> {
    let mut destination = initial.to_vec();
    for layer in layers {
        composite_row_mode_clipped(&mut destination, 0, layer, 255, mode).unwrap();
    }
    destination
}

fn composite_dense_reference(mode: BlendMode, initial: &[u8], layers: &[Vec<u8>]) -> Vec<u8> {
    // This mirrors the pre-optimization row loop, including its per-pixel
    // copies and transparent/opaque branch order, while keeping the arithmetic
    // in independent oracle functions so later production optimizations cannot
    // change the baseline.
    let mut destination = initial.to_vec();
    for layer in layers {
        for x in 0..WIDTH {
            let index = x * 4;
            let mut src = [0; 4];
            src.copy_from_slice(&layer[index..index + 4]);
            src[3] = scale_opacity(src[3], 255);
            if src[3] == 0 {
                let dst = &mut destination[index..index + 4];
                if dst[3] == 0 && (dst[0] != 0 || dst[1] != 0 || dst[2] != 0) {
                    dst.fill(0);
                }
                continue;
            }
            if mode == BlendMode::SourceOver && src[3] == 255 {
                destination[index..index + 4].copy_from_slice(&src);
                continue;
            }
            if destination[index + 3] == 0 {
                destination[index..index + 4].copy_from_slice(&src);
                continue;
            }
            let mut dst = [0; 4];
            dst.copy_from_slice(&destination[index..index + 4]);
            let out = reference_blend_preoptimization(mode, src, dst);
            destination[index..index + 4].copy_from_slice(&out);
        }
    }
    destination
}

fn measure_dense_production(mode: BlendMode) -> u128 {
    let (initial, layers) = dense_inputs();
    let start = Instant::now();
    let mut checksum = 0_u64;
    for _ in 0..REPETITIONS {
        let output = composite_dense_production(mode, &initial, &layers);
        checksum += u64::from(output[0]) + u64::from(output[output.len() - 1]);
    }
    assert!(checksum > 0);
    start.elapsed().as_nanos()
}

fn measure_dense_reference(mode: BlendMode) -> u128 {
    let (initial, layers) = dense_inputs();
    let start = Instant::now();
    let mut checksum = 0_u64;
    for _ in 0..REPETITIONS {
        let output = composite_dense_reference(mode, &initial, &layers);
        checksum += u64::from(output[0]) + u64::from(output[output.len() - 1]);
    }
    assert!(checksum > 0);
    start.elapsed().as_nanos()
}

#[test]
fn dense_overlapping_layers_match_preoptimization_reference() {
    let (initial, layers) = dense_inputs();
    for mode in [BlendMode::SourceOver, BlendMode::Multiply] {
        assert_eq!(
            composite_dense_production(mode, &initial, &layers),
            composite_dense_reference(mode, &initial, &layers),
            "mode {mode:?}"
        );
    }
}

#[test]
fn dense_overlapping_layer_cost_is_reported() {
    for mode in [BlendMode::SourceOver, BlendMode::Multiply] {
        let mut before_samples = Vec::new();
        let mut after_samples = Vec::new();
        for _ in 0..5 {
            before_samples.push(measure_dense_reference(mode));
            after_samples.push(measure_dense_production(mode));
        }
        before_samples.sort_unstable();
        after_samples.sort_unstable();
        let before = before_samples[2];
        let after = after_samples[2];
        eprintln!(
            "dense overlapping layers {mode:?}: before={before}ns after={after}ns pixels={} repetitions={REPETITIONS} median_rounds=5",
            WIDTH * LAYERS
        );
    }
}

#[test]
fn opaque_destination_fast_paths_match_preoptimization_reference_boundaries() {
    let colors = [0, 1, 2, 127, 128, 254, 255];
    for source_alpha in 0..=255_u8 {
        for &source_color in &colors {
            for &destination_color in &colors {
                let src = [
                    source_color,
                    255 - source_color,
                    source_color / 2,
                    source_alpha,
                ];
                let dst = [
                    destination_color,
                    destination_color / 3,
                    255 - destination_color,
                    255,
                ];
                assert_eq!(
                    over(src, dst),
                    reference_over_preoptimization(src, dst),
                    "over sa={source_alpha} sc={source_color} dc={destination_color}"
                );
                assert_eq!(
                    multiply(src, dst),
                    reference_multiply_preoptimization(src, dst),
                    "multiply sa={source_alpha} sc={source_color} dc={destination_color}"
                );
            }
        }
    }
}

#[test]
fn blend_dispatcher_still_matches_mode_functions() {
    let src = [200, 100, 50, 128];
    let dst = [20, 40, 60, 255];
    assert_eq!(blend(BlendMode::SourceOver, src, dst), over(src, dst));
    assert_eq!(blend(BlendMode::Multiply, src, dst), multiply(src, dst));
}
